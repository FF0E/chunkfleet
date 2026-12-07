package panel

import (
	"archive/zip"
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"maps"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/FF0E/chunkfleet/internal/blueprint"
	"github.com/FF0E/chunkfleet/internal/protocol"
)

// testPanel is a panel on a fresh database, served over HTTP.
type testPanel struct {
	t     *testing.T
	s     *Server
	url   string
	admin string
}

func newTestPanel(t *testing.T) *testPanel {
	t.Helper()
	db, err := OpenDB("sqlite:" + filepath.Join(t.TempDir(), "panel.db"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { db.Close() })
	admin, err := EnsureAdminToken(db)
	if err != nil {
		t.Fatal(err)
	}
	return serveTestPanel(t, New(db, t.TempDir(), slog.New(slog.DiscardHandler)), admin)
}

func serveTestPanel(t *testing.T, s *Server, admin string) *testPanel {
	ts := httptest.NewServer(s)
	t.Cleanup(func() { s.Stop(); ts.Close() })
	return &testPanel{t: t, s: s, url: ts.URL, admin: admin}
}

// call sends a request and returns the answer's status and body. It may run
// outside the test's goroutine, so it reports errors without stopping the test.
func (p *testPanel) call(method, path, token string, body any) (int, []byte) {
	var rd io.Reader
	if raw, ok := body.([]byte); ok {
		rd = bytes.NewReader(raw) // a zip, as it is
	} else if body != nil {
		b, err := json.Marshal(body)
		if err != nil {
			p.t.Error(err)
			return 0, nil
		}
		rd = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, p.url+path, rd)
	if err != nil {
		p.t.Error(err)
		return 0, nil
	}
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		p.t.Error(err)
		return 0, nil
	}
	defer resp.Body.Close()
	out, _ := io.ReadAll(resp.Body)
	return resp.StatusCode, out
}

// must sends a request that has to answer with the status want, and decodes
// the answer into v unless v is nil.
func (p *testPanel) must(want int, method, path, token string, body, v any) {
	p.t.Helper()
	status, out := p.call(method, path, token, body)
	if status != want {
		p.t.Fatalf("%s %s: status %d, want %d: %s", method, path, status, want, out)
	}
	if v != nil {
		if err := json.Unmarshal(out, v); err != nil {
			p.t.Fatalf("%s %s: %v", method, path, err)
		}
	}
}

const testBlueprint = `
name = "game"
version = "1.0.0"
platform = "paper"
role = "mode"
kept = true
memory = 2048
java-overhead = 400
start = "{{java}} -Xmx{{heap}}M -jar paper.jar --nogui"

[[download]]
path = "paper.jar"
url = "https://example.com/paper.jar"
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[settings]
motd = { default = "A game" }
max-players = { default = 20 }
`

// packZip packs a component folder made of a blueprint.toml and the files
// given, by their paths under files/.
func packZip(t *testing.T, def string, files map[string]string) []byte {
	t.Helper()
	dir := t.TempDir()
	files = maps.Clone(files)
	if files == nil {
		files = map[string]string{}
	}
	for p, content := range files {
		path := filepath.Join(dir, "files", filepath.FromSlash(p))
		os.MkdirAll(filepath.Dir(path), 0o755)
		if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.WriteFile(filepath.Join(dir, blueprint.File), []byte(def), 0o644); err != nil {
		t.Fatal(err)
	}
	var buf bytes.Buffer
	if _, err := blueprint.Pack(dir, &buf); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

// setup adds the machine main, the blueprint game@1.0.0 and the component game
// with two instances, and returns the machine's token.
func (p *testPanel) setup() string {
	p.t.Helper()
	var m machineView
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "main"}, &m)
	p.must(201, "POST", "/v1/blueprints", p.admin, packZip(p.t, testBlueprint, nil), nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "game", "blueprint": "game", "version": "1.0.0",
		"instances": 2, "settings": map[string]string{"motd": "Hello"}}, nil)
	return m.Token
}

// watch sends the agent's GET and returns the answer and how long it took.
func (p *testPanel) watch(token string, gen int64) (int, protocol.Watch, time.Duration) {
	start := time.Now()
	status, out := p.call("GET", fmt.Sprintf("/v1/agent/watch?gen=%d", gen), token, nil)
	var w protocol.Watch
	if status == http.StatusOK {
		if err := json.Unmarshal(out, &w); err != nil {
			p.t.Error(err)
		}
	}
	return status, w, time.Since(start)
}

// desired returns the machine's desired state. Gen 0 always answers at once.
func (p *testPanel) desired(token string) *protocol.Desired {
	p.t.Helper()
	status, w, _ := p.watch(token, 0)
	if status != http.StatusOK || w.Desired == nil {
		p.t.Fatalf("watch: status %d without a desired state", status)
	}
	return w.Desired
}

func instance(t *testing.T, d *protocol.Desired, name string) protocol.Instance {
	t.Helper()
	for _, in := range d.Instances {
		if in.Name == name {
			return in
		}
	}
	t.Fatalf("no instance %s in %+v", name, d.Instances)
	return protocol.Instance{}
}

func TestTokens(t *testing.T) {
	p := newTestPanel(t)
	machine := p.setup()

	for _, token := range []string{"", "secret", newToken(), machine} {
		if status, _ := p.call("GET", "/v1/machines", token, nil); status != http.StatusUnauthorized {
			t.Errorf("admin API with token %q: status %d, want 401", token, status)
		}
	}
	for _, token := range []string{"", "secret", newToken(), p.admin} {
		if status, _ := p.call("GET", "/v1/agent/watch", token, nil); status != http.StatusUnauthorized {
			t.Errorf("watch with token %q: status %d, want 401", token, status)
		}
		if status, _ := p.call("POST", "/v1/agent/report", token, protocol.Report{}); status != http.StatusUnauthorized {
			t.Errorf("report with token %q: status %d, want 401", token, status)
		}
	}
	p.must(200, "GET", "/v1/machines", p.admin, nil, nil)
	p.must(200, "GET", "/v1/machines", strings.ToUpper(p.admin), nil, nil)
	p.must(204, "POST", "/v1/agent/report", machine, protocol.Report{}, nil)

	// A new admin token works at once, and the old one stops, without a restart.
	fresh, err := ResetAdminToken(p.s.db)
	if err != nil {
		t.Fatal(err)
	}
	if status, _ := p.call("GET", "/v1/machines", p.admin, nil); status != http.StatusUnauthorized {
		t.Errorf("old admin token after a reset: status %d, want 401", status)
	}
	p.must(200, "GET", "/v1/machines", fresh, nil, nil)
}

func TestDesiredState(t *testing.T) {
	p := newTestPanel(t)
	token := p.setup()

	d := p.desired(token)
	one := instance(t, d, "game-1")
	if len(d.Instances) != 2 || one.Port != 30066 || instance(t, d, "game-2").Port != 30067 {
		t.Fatalf("instances %+v, want game-1 on 30066 and game-2 on 30067", d.Instances)
	}
	if one.Desired != protocol.Running || one.Gen != 1 || one.Blueprint != "game@1.0.0" || d.Blueprints[one.Blueprint].Start == "" {
		t.Errorf("game-1 is %+v with blueprints %v", one, d.Blueprints)
	}
	if one.Settings["motd"] != "Hello" || one.Settings["max-players"] != "20" {
		t.Errorf("settings %v, want the component's motd over the blueprint's default, and the default max-players", one.Settings)
	}

	// A change raises the instance's gen and the machine's.
	gen := d.Gen
	var v instanceView
	p.must(200, "POST", "/v1/instances/game-1/stop", p.admin, nil, &v)
	if v.Desired != protocol.Stopped || v.Gen != 2 {
		t.Errorf("after stop: %+v", v)
	}
	if d = p.desired(token); d.Gen == gen || instance(t, d, "game-1").Desired != protocol.Stopped {
		t.Errorf("after stop the machine has gen %d (was %d) and game-1 %+v", d.Gen, gen, instance(t, d, "game-1"))
	}

	// Asking for the state an instance already has changes nothing.
	gen = d.Gen
	p.must(200, "POST", "/v1/instances/game-1/stop", p.admin, nil, &v)
	if d = p.desired(token); v.Gen != 2 || d.Gen != gen {
		t.Errorf("a second stop changed gens: instance %d, machine %d (was %d)", v.Gen, d.Gen, gen)
	}

	// A restart starts a stopped instance and counts once.
	p.must(200, "POST", "/v1/instances/game-1/restart", p.admin, nil, &v)
	if v.Desired != protocol.Running || v.Restart != 1 || v.Gen != 3 {
		t.Errorf("after restart: %+v", v)
	}

	// New settings change every live instance.
	p.must(200, "PATCH", "/v1/components/game", p.admin, map[string]any{"settings": map[string]string{"motd": "Hi"}}, nil)
	d = p.desired(token)
	if g := instance(t, d, "game-1"); g.Gen != 4 || g.Settings["motd"] != "Hi" {
		t.Errorf("after new settings game-1 is %+v", g)
	}
	if g := instance(t, d, "game-2"); g.Gen != 2 {
		t.Errorf("after new settings game-2 has gen %d, want 2", g.Gen)
	}

	// Fewer instances delete the highest number, which stays until its agent
	// reports it gone.
	p.must(200, "PATCH", "/v1/components/game", p.admin, map[string]any{"instances": 1}, nil)
	d = p.desired(token)
	if g := instance(t, d, "game-2"); g.Desired != protocol.Deleted || g.Gen != 3 {
		t.Errorf("after scaling down game-2 is %+v", g)
	}
	if status, _ := p.call("POST", "/v1/instances/game-2/start", p.admin, nil); status != http.StatusConflict {
		t.Errorf("start of a deleted instance: status %d, want 409", status)
	}
	gen = d.Gen
	p.must(204, "POST", "/v1/agent/report", token, protocol.Report{Instances: []protocol.InstanceStatus{
		{Name: "game-1", Gen: 4, State: "running"},
		{Name: "game-2", Gen: 3, State: protocol.Deleted},
	}}, nil)
	if d = p.desired(token); len(d.Instances) != 1 || d.Gen == gen {
		t.Errorf("after the agent reported game-2 gone: gen %d (was %d), instances %+v", d.Gen, gen, d.Instances)
	}
	var list []instanceView
	p.must(200, "GET", "/v1/instances", p.admin, nil, &list)
	if len(list) != 1 || list[0].State != "running" || list[0].ObservedGen != 4 {
		t.Errorf("instances after the report: %+v", list)
	}

	// More instances again take a new number and the freed port.
	p.must(200, "PATCH", "/v1/components/game", p.admin, map[string]any{"instances": 2}, nil)
	if g := instance(t, p.desired(token), "game-3"); g.Port != 30067 || g.Gen != 1 {
		t.Errorf("after scaling up game-3 is %+v", g)
	}

	// A blueprint version never changes: the same import again is fine, other
	// content is refused.
	p.must(200, "POST", "/v1/blueprints", p.admin, packZip(t, testBlueprint, nil), nil)
	changed := strings.Replace(testBlueprint, "memory = 2048", "memory = 4096", 1)
	p.must(409, "POST", "/v1/blueprints", p.admin, packZip(t, changed, nil), nil)
}

func TestWatchHolds(t *testing.T) {
	p := newTestPanel(t)
	p.s.hold = 600 * time.Millisecond
	p.s.commandTTL = 200 * time.Millisecond
	token := p.setup()
	gen := p.desired(token).Gen

	// Nothing new: an empty answer after the hold.
	if status, _, took := p.watch(token, gen); status != http.StatusNoContent || took < p.s.hold {
		t.Errorf("watch without news: status %d after %v, want 204 after %v", status, took, p.s.hold)
	}

	// held starts a watch and waits until it is surely held.
	type result struct {
		status int
		w      protocol.Watch
		took   time.Duration
	}
	held := func(gen int64) chan result {
		c := make(chan result, 1)
		go func() {
			status, w, took := p.watch(token, gen)
			c <- result{status, w, took}
		}()
		time.Sleep(100 * time.Millisecond)
		return c
	}
	quick := p.s.hold - 100*time.Millisecond

	// A change answers a held watch at once.
	c := held(gen)
	p.must(200, "POST", "/v1/instances/game-1/stop", p.admin, nil, nil)
	r := <-c
	if r.status != http.StatusOK || r.w.Desired == nil || r.w.Desired.Gen == gen || r.took > quick {
		t.Fatalf("watch during a change: status %d after %v, desired %+v", r.status, r.took, r.w.Desired)
	}
	gen = r.w.Desired.Gen

	// So does a command, which comes without a desired state.
	c = held(gen)
	p.must(202, "POST", "/v1/instances/game-1/commands", p.admin, map[string]string{"op": "console", "line": "say hi"}, nil)
	r = <-c
	if r.status != http.StatusOK || r.w.Desired != nil || len(r.w.Commands) != 1 || r.w.Commands[0].Line != "say hi" || r.took > quick {
		t.Errorf("watch during a command: status %d after %v, answer %+v", r.status, r.took, r.w)
	}

	// A command nobody picks up in time expires.
	p.must(202, "POST", "/v1/instances/game-1/commands", p.admin, map[string]string{"op": "kill"}, nil)
	time.Sleep(2 * p.s.commandTTL)
	if status, w, _ := p.watch(token, gen); status != http.StatusNoContent {
		t.Errorf("watch after a command expired: status %d, answer %+v", status, w)
	}

	// After a panel restart the first answer is complete, even for the gen the
	// agent already has.
	s := New(p.s.db, p.s.files.dir, slog.New(slog.DiscardHandler))
	s.hold = p.s.hold
	restarted := serveTestPanel(t, s, p.admin)
	if status, w, took := restarted.watch(token, gen); status != http.StatusOK || w.Desired == nil || took > quick {
		t.Errorf("first watch after a restart: status %d after %v", status, took)
	}
}

func TestFiles(t *testing.T) {
	p := newTestPanel(t)
	machine := p.setup()

	// A file goes in as a raw body and comes back under its SHA-256.
	content := "motd={{motd}}\n"
	req, _ := http.NewRequest("POST", p.url+"/v1/files", strings.NewReader(content))
	req.Header.Set("Authorization", "Bearer "+p.admin)
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Fatal(err)
	}
	var added struct {
		SHA256 string `json:"sha256"`
		Size   int64  `json:"size"`
	}
	json.NewDecoder(resp.Body).Decode(&added)
	resp.Body.Close()
	sum := sha256.Sum256([]byte(content))
	if resp.StatusCode != http.StatusCreated || added.SHA256 != hex.EncodeToString(sum[:]) || added.Size != int64(len(content)) {
		t.Fatalf("adding a file: status %d, answer %+v", resp.StatusCode, added)
	}

	path := "/v1/agent/files/" + added.SHA256
	if status, out := p.call("GET", path, machine, nil); status != http.StatusOK || string(out) != content {
		t.Errorf("fetching the file: status %d, body %q", status, out)
	}
	for _, token := range []string{"", newToken(), p.admin} {
		if status, _ := p.call("GET", path, token, nil); status != http.StatusUnauthorized {
			t.Errorf("fetching with token %q: status %d, want 401", token, status)
		}
	}
	if status, _ := p.call("GET", "/v1/agent/files/"+strings.Repeat("b", 64), machine, nil); status != http.StatusNotFound {
		t.Errorf("fetching a file the store lacks: status %d, want 404", status)
	}
	if status, _ := p.call("POST", "/v1/files", machine, nil); status != http.StatusUnauthorized {
		t.Errorf("adding a file with a machine token: status %d, want 401", status)
	}

}

func TestBlueprintImport(t *testing.T) {
	p := newTestPanel(t)
	machine := p.setup()

	// The files of a zip go into the store, where agents fetch them.
	def := strings.Replace(testBlueprint, `version = "1.0.0"`, `version = "1.1.0"`, 1)
	files := map[string]string{"server.properties": "motd={{motd}}\n", "plugins/Base.jar": "PK\x03\x04\x00jar"}
	var v blueprintView
	p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, def, files), &v)
	if v != (blueprintView{"game", "1.1.0", "mode", "paper", true}) {
		t.Errorf("import answered %+v", v)
	}
	p.must(200, "PATCH", "/v1/components/game", p.admin, map[string]any{"version": "1.1.0"}, nil)
	bp := p.desired(machine).Blueprints["game@1.1.0"]
	if len(bp.Files) != 2 || len(bp.Downloads) != 1 || bp.Settings["max-players"].Default != "20" {
		t.Fatalf("manifest %+v", bp)
	}
	for _, f := range bp.Files {
		if status, out := p.call("GET", "/v1/agent/files/"+f.SHA256, machine, nil); status != http.StatusOK || string(out) != files[f.Path] {
			t.Errorf("%s from the store: status %d, %q", f.Path, status, out)
		}
	}

	// A broken zip or blueprint is refused, and so is a used version with
	// other files.
	p.must(400, "POST", "/v1/blueprints", p.admin, []byte("not a zip"), nil)
	var broken bytes.Buffer
	zw := zip.NewWriter(&broken)
	f, _ := zw.Create(blueprint.File)
	f.Write([]byte(strings.Replace(def, `role = "mode"`, `role = "game"`, 1)))
	zw.Close()
	p.must(400, "POST", "/v1/blueprints", p.admin, broken.Bytes(), nil)
	files["server.properties"] = "motd=changed\n"
	p.must(409, "POST", "/v1/blueprints", p.admin, packZip(t, def, files), nil)
	if status, _ := p.call("POST", "/v1/blueprints", machine, packZip(t, def, nil)); status != http.StatusUnauthorized {
		t.Errorf("import with a machine token: status %d, want 401", status)
	}
}

func TestGlobalSettings(t *testing.T) {
	p := newTestPanel(t)
	machine := p.setup()

	var got map[string]string
	p.must(200, "GET", "/v1/settings", p.admin, nil, &got)
	if len(got) != 3 || got["jdk-url"] != "" || got["db-address"] != "" {
		t.Errorf("settings before any were set: %v", got)
	}

	// Values are checked, and the JDK's two values go together.
	for _, bad := range []map[string]string{
		{"jdk-url": "https://example.com/jdk.tar.gz"},
		{"jdk-url": "file:///jdk.tar.gz", "jdk-sha256": strings.Repeat("a", 64)},
		{"jdk-url": "https://example.com/jdk.tar.gz", "jdk-sha256": "abc"},
		{"db-address": "127.0.0.1:3306"},
		{"db-address": "db host"},
		{"admin-token-hash": "x"},
	} {
		if status, out := p.call("PATCH", "/v1/settings", p.admin, bad); status != http.StatusBadRequest {
			t.Errorf("settings %v: status %d, want 400: %s", bad, status, out)
		}
	}

	gen := instance(t, p.desired(machine), "game-1").Gen
	sum := strings.Repeat("ab", 32)
	p.must(200, "PATCH", "/v1/settings", p.admin, map[string]string{
		"jdk-url": "https://example.com/jdk.tar.gz", "jdk-sha256": strings.ToUpper(sum) + "\n", "db-address": "db.internal"}, &got)
	if got["jdk-sha256"] != sum || got["db-address"] != "db.internal" {
		t.Errorf("settings after a change: %v", got)
	}
	p.must(200, "GET", "/v1/settings", p.admin, nil, &got)
	if len(got) != 3 || got["jdk-url"] != "https://example.com/jdk.tar.gz" {
		t.Errorf("settings read back: %v, without the admin token's hash", got)
	}

	// Every instance gets them, and a component's own value wins.
	p.must(200, "PATCH", "/v1/components/game", p.admin, map[string]any{"settings": map[string]string{"db-address": "other"}}, nil)
	d := p.desired(machine)
	one := instance(t, d, "game-1")
	if one.Settings["jdk-sha256"] != sum || one.Settings["db-address"] != "other" || one.Settings["motd"] != "Hello" || one.Gen != gen+2 {
		t.Errorf("game-1 after the global change has gen %d (was %d) and settings %v", one.Gen, gen, one.Settings)
	}

	// The same values again change nothing; removing them reaches every
	// instance, while the component's own value stays.
	p.must(200, "PATCH", "/v1/settings", p.admin, map[string]string{"db-address": "db.internal"}, nil)
	if g := instance(t, p.desired(machine), "game-2"); g.Gen != gen+2 {
		t.Errorf("game-2 after the same values: %+v", g)
	}
	p.must(200, "PATCH", "/v1/settings", p.admin, map[string]string{"db-address": "", "jdk-url": "", "jdk-sha256": ""}, &got)
	g := instance(t, p.desired(machine), "game-2")
	if _, ok := g.Settings["jdk-url"]; ok || g.Gen != gen+3 || g.Settings["db-address"] != "other" || got["jdk-url"] != "" {
		t.Errorf("game-2 after removing the settings: %+v; settings %v", g, got)
	}
}

const testProxy = `
name = "proxy"
version = "1.0.0"
platform = "velocity"
role = "proxy"
kept = true
memory = 1194
java-overhead = 170
start = "{{java}} -jar velocity.jar"

[settings]
bind = { default = "0.0.0.0:25565" }
forwarding-secret = { secret = true }
db-password = { secret = true }
motd = { default = "Hi" }
`

func TestForwardingSecret(t *testing.T) {
	p := newTestPanel(t)
	machine := p.setup()
	p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, testProxy, nil), nil)
	if _, ok := instance(t, p.desired(machine), "game-1").Settings[forwardingSecret]; ok {
		t.Error("game-1 has a forwarding secret before there is a proxy")
	}
	gen := instance(t, p.desired(machine), "game-1").Gen

	// The panel makes the secret, and answers show secrets masked.
	var c component
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "velocity", "blueprint": "proxy", "version": "1.0.0",
		"settings": map[string]string{"db-password": "pw", "motd": "Hello"}}, &c)
	if want := map[string]string{forwardingSecret: mask, "db-password": mask, "motd": "Hello"}; !maps.Equal(c.Settings, want) {
		t.Errorf("new proxy's settings %v, want %v", c.Settings, want)
	}
	var list []component
	p.must(200, "GET", "/v1/components", p.admin, nil, &list)
	if len(list) != 2 || list[1].Settings["db-password"] != mask || list[1].Settings[forwardingSecret] != mask {
		t.Errorf("components listed: %+v", list)
	}

	// Every instance gets the same secret: letters and digits, too many to guess.
	d := p.desired(machine)
	secret := instance(t, d, "velocity-1").Settings[forwardingSecret]
	if len(secret) < 26 || strings.Trim(secret, "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567") != "" {
		t.Errorf("forwarding secret %q", secret)
	}
	if g := instance(t, d, "game-1"); g.Settings[forwardingSecret] != secret || g.Gen != gen+1 {
		t.Errorf("game-1 after the proxy came: gen %d (was %d), settings %v", g.Gen, gen, g.Settings)
	}
	if v := instance(t, d, "velocity-1"); v.Settings["db-password"] != "pw" {
		t.Errorf("velocity-1's settings %v", v.Settings)
	}

	// The mask keeps a secret; an empty forwarding secret makes a new one,
	// which reaches every instance.
	p.must(200, "PATCH", "/v1/components/velocity", p.admin, map[string]any{"settings": map[string]string{
		forwardingSecret: mask, "db-password": mask, "motd": "Hey"}}, nil)
	d = p.desired(machine)
	if v := instance(t, d, "velocity-1"); v.Settings[forwardingSecret] != secret || v.Settings["db-password"] != "pw" || v.Settings["motd"] != "Hey" {
		t.Errorf("velocity-1 after the masked values came back: %v", v.Settings)
	}
	if g := instance(t, d, "game-1"); g.Gen != gen+1 {
		t.Errorf("game-1 changed with only the proxy's own settings: gen %d", g.Gen)
	}
	p.must(200, "PATCH", "/v1/components/velocity", p.admin, map[string]any{"settings": map[string]string{"motd": "Ho"}}, nil)
	if v := instance(t, p.desired(machine), "velocity-1"); v.Settings[forwardingSecret] != secret || v.Settings["db-password"] != "pw" {
		t.Errorf("velocity-1 after settings without the secrets: %v; both secrets stay", v.Settings)
	}
	p.must(200, "PATCH", "/v1/components/velocity", p.admin, map[string]any{"settings": map[string]string{forwardingSecret: ""}}, nil)
	d = p.desired(machine)
	fresh := instance(t, d, "velocity-1").Settings[forwardingSecret]
	if g := instance(t, d, "game-2"); fresh == secret || len(fresh) < 26 || g.Settings[forwardingSecret] != fresh || g.Gen != gen+2 {
		t.Errorf("after clearing the secret: new %q (was %q), game-2 %+v", fresh, secret, g)
	}

	// One proxy per network, so there is one secret.
	p.must(409, "POST", "/v1/components", p.admin, map[string]any{"name": "proxy-two", "blueprint": "proxy", "version": "1.0.0"}, nil)
}

// A change of settings touches only the settings it names, so a password left
// out of a change is not lost.
func TestSettingsChange(t *testing.T) {
	p := newTestPanel(t)
	machine := p.setup() // game's own motd is "Hello"; its blueprint's defaults are "A game" and max-players 20
	p.must(200, "PATCH", "/v1/settings", p.admin, map[string]string{"db-address": "db.internal"}, nil)
	p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, testProxy, nil), nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "velocity", "blueprint": "proxy", "version": "1.0.0",
		"settings": map[string]string{"db-password": "pw"}}, nil)
	settings := func(name string) map[string]string {
		t.Helper()
		return instance(t, p.desired(machine), name).Settings
	}

	// Settings left out keep their values, secret or not.
	p.must(200, "PATCH", "/v1/components/game", p.admin, map[string]any{"settings": map[string]string{"max-players": "30", "db-address": "other"}}, nil)
	if s := settings("game-1"); s["motd"] != "Hello" || s["max-players"] != "30" || s["db-address"] != "other" {
		t.Errorf("game-1 after a change of max-players and db-address: %v", s)
	}
	p.must(200, "PATCH", "/v1/components/velocity", p.admin, map[string]any{"settings": map[string]string{"motd": "Hey"}}, nil)
	if s := settings("velocity-1"); s["db-password"] != "pw" || s["motd"] != "Hey" {
		t.Errorf("velocity-1 after a change of its motd alone: %v", s)
	}

	// An empty value or null clears a setting, so the blueprint's default or
	// the network's value applies again.
	p.must(200, "PATCH", "/v1/components/game", p.admin, map[string]any{"settings": map[string]any{"motd": "", "max-players": nil, "db-address": nil}}, nil)
	if s := settings("game-1"); s["motd"] != "A game" || s["max-players"] != "20" || s["db-address"] != "db.internal" {
		t.Errorf("game-1 after clearing its settings: %v", s)
	}
	var list []component // by name: game, velocity
	p.must(200, "GET", "/v1/components", p.admin, nil, &list)
	if len(list) != 2 || len(list[0].Settings) != 0 {
		t.Fatalf("components after clearing game's settings: %+v", list)
	}

	// A form that sends every setting back as it got it, masks included,
	// changes nothing, so no instance needs a restart.
	gen := instance(t, p.desired(machine), "velocity-1").Gen
	p.must(200, "PATCH", "/v1/components/velocity", p.admin, map[string]any{"settings": list[1].Settings}, nil)
	if v := instance(t, p.desired(machine), "velocity-1"); v.Gen != gen || v.Settings["db-password"] != "pw" || v.Settings["motd"] != "Hey" {
		t.Errorf("velocity-1 after its settings came back as listed: gen %d (was %d), settings %v", v.Gen, gen, v.Settings)
	}
}

// A setting declared without a default has no value until it is set, so its
// placeholder stops the start rather than reaching a server empty, and saving
// it raises the gen, which makes the agent try again at once.
func TestRequiredSetting(t *testing.T) {
	p := newTestPanel(t)
	machine := p.setup()
	p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, testProxy, nil), nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "velocity", "blueprint": "proxy", "version": "1.0.0"}, nil)
	velocity := func() protocol.Instance {
		t.Helper()
		return instance(t, p.desired(machine), "velocity-1")
	}

	v := velocity()
	if pw, ok := v.Settings["db-password"]; ok || v.Settings["motd"] != "Hi" || v.Settings["bind"] != "0.0.0.0:25565" {
		t.Errorf("before the password is set: db-password %q (%v), settings %v", pw, ok, v.Settings)
	}
	p.must(200, "PATCH", "/v1/components/velocity", p.admin, map[string]any{"settings": map[string]string{"db-password": "pw"}}, nil)
	if after := velocity(); after.Settings["db-password"] != "pw" || after.Gen != v.Gen+1 {
		t.Errorf("after the password was saved: gen %d (was %d), settings %v", after.Gen, v.Gen, after.Settings)
	}
	p.must(200, "PATCH", "/v1/components/velocity", p.admin, map[string]any{"settings": map[string]string{"db-password": ""}}, nil)
	if pw, ok := velocity().Settings["db-password"]; ok {
		t.Errorf("a cleared password without a default still reaches the agent as %q", pw)
	}
}

func TestPorts(t *testing.T) {
	p := newTestPanel(t)
	var m machineView
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "main"}, &m)
	p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, testBlueprint, nil), nil)
	p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, testProxy, nil), nil)
	add := func(name, bp string, port int) (int, []byte) {
		return p.call("POST", "/v1/components", p.admin, map[string]any{"name": name, "blueprint": bp, "version": "1.0.0", "port": port})
	}
	port := func(name string) protocol.Instance {
		t.Helper()
		return instance(t, p.desired(m.Token), name)
	}

	// Pinned ports hold whatever the order, and the proxy's port comes from
	// its bind setting, never from the range for backends.
	for _, c := range []struct {
		name, bp string
		port     int
	}{{"smp", "game", 30067}, {"velocity", "proxy", 0}, {"lobby", "game", 30066}, {"extra", "game", 0}} {
		if status, out := add(c.name, c.bp, c.port); status != http.StatusCreated {
			t.Fatalf("adding %s: status %d: %s", c.name, status, out)
		}
	}
	for name, want := range map[string]protocol.Instance{
		"velocity-1": {Port: 25565, Address: "0.0.0.0"},
		"lobby-1":    {Port: 30066, Address: "127.0.0.1"},
		"smp-1":      {Port: 30067, Address: "127.0.0.1"},
		"extra-1":    {Port: 30068, Address: "127.0.0.1"},
	} {
		if in := port(name); in.Port != want.Port || in.Address != want.Address {
			t.Errorf("%s listens on %s:%d, want %s:%d", name, in.Address, in.Port, want.Address, want.Port)
		}
	}

	// A taken port is refused, also for a second instance of a pinned component.
	if status, _ := add("other", "game", 30066); status != http.StatusConflict {
		t.Errorf("a second component on port 30066: status %d, want 409", status)
	}
	if status, _ := p.call("PATCH", "/v1/components/lobby", p.admin, map[string]any{"instances": 2}); status != http.StatusConflict {
		t.Errorf("two instances of lobby on one machine: status %d, want 409", status)
	}

	// A new pin moves the live instance and raises its gen; unpinning leaves it.
	gen := port("lobby-1").Gen
	p.must(200, "PATCH", "/v1/components/lobby", p.admin, map[string]any{"port": 30070}, nil)
	if in := port("lobby-1"); in.Port != 30070 || in.Gen != gen+1 {
		t.Errorf("lobby-1 after its new pin: port %d, gen %d (was %d)", in.Port, in.Gen, gen)
	}
	if status, _ := p.call("PATCH", "/v1/components/lobby", p.admin, map[string]any{"port": 30067}); status != http.StatusConflict {
		t.Errorf("pinning smp's port on lobby: status %d, want 409", status)
	}
	p.must(200, "PATCH", "/v1/components/lobby", p.admin, map[string]any{"port": 0}, nil)
	if in := port("lobby-1"); in.Port != 30070 || in.Gen != gen+1 {
		t.Errorf("lobby-1 after unpinning: port %d, gen %d", in.Port, in.Gen)
	}

	// A proxy cannot pin a port, needs a usable bind, and moves with it.
	if status, _ := p.call("PATCH", "/v1/components/velocity", p.admin, map[string]any{"port": 25565}); status != http.StatusBadRequest {
		t.Errorf("pinning the proxy's port: status %d, want 400", status)
	}
	for _, bad := range []string{"25565", "0.0.0.0:", ":25565", "0.0.0.0:70000", "0.0.0.0:http"} {
		if status, _ := p.call("PATCH", "/v1/components/velocity", p.admin, map[string]any{"settings": map[string]string{"bind": bad}}); status != http.StatusBadRequest {
			t.Errorf("bind %q: status %d, want 400", bad, status)
		}
	}
	p.must(200, "PATCH", "/v1/components/velocity", p.admin, map[string]any{"settings": map[string]string{"bind": "127.0.0.1:25577"}}, nil)
	if in := port("velocity-1"); in.Port != 25577 || in.Address != "127.0.0.1" {
		t.Errorf("velocity-1 after a new bind listens on %s:%d", in.Address, in.Port)
	}
}

// Removing a machine revokes its token, answers its held watch, and takes its
// instances out of the panel, and out of a kept component's count.
func TestRemoveMachine(t *testing.T) {
	p := newTestPanel(t)
	main := p.setup()
	var other machineView
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "other"}, &other)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "solo", "blueprint": "game", "version": "1.0.0", "machines": []string{"other"}}, nil)

	// A component whose machines name it keeps it.
	if status, out := p.call("DELETE", "/v1/machines/other", p.admin, nil); status != http.StatusConflict {
		t.Errorf("removing a machine that solo names: status %d: %s", status, out)
	}
	p.must(200, "PATCH", "/v1/components/solo", p.admin, map[string]any{"machines": []string{}}, nil)
	p.must(200, "POST", "/v1/instances/game-1/move", p.admin, map[string]string{"machine": "other"}, nil)

	gen := p.desired(other.Token).Gen
	held := make(chan int, 1)
	go func() {
		status, _, _ := p.watch(other.Token, gen)
		held <- status
	}()
	time.Sleep(100 * time.Millisecond)
	p.must(204, "DELETE", "/v1/machines/other", p.admin, nil, nil)
	select {
	case status := <-held:
		if status != http.StatusUnauthorized {
			t.Errorf("the removed machine's held watch: status %d, want 401", status)
		}
	case <-time.After(3 * time.Second):
		t.Error("the removed machine's held watch was not answered")
	}
	if status, _, _ := p.watch(other.Token, 0); status != http.StatusUnauthorized {
		t.Errorf("a watch with the removed machine's token: status %d, want 401", status)
	}
	if got := p.instancesNow(); got != "game-1@main game-2@main" {
		t.Errorf("instances: %s", got)
	}
	if instance(t, p.desired(main), "game-1").Upload {
		t.Error("game-1 still moves to the removed machine")
	}
	var comps []component
	p.must(200, "GET", "/v1/components", p.admin, nil, &comps)
	for _, c := range comps {
		if want := map[string]int{"game": 2, "solo": 0}[c.Name]; c.Instances != want {
			t.Errorf("%s runs %d instances, want %d", c.Name, c.Instances, want)
		}
	}
	if status, _ := p.call("DELETE", "/v1/machines/other", p.admin, nil); status != http.StatusNotFound {
		t.Errorf("removing it again: status %d, want 404", status)
	}
}

// A kept instance moves with its folder: its agent sends the folder, the
// instance goes to the new machine with it, and the panel drops it once the
// instance runs there.
func TestMove(t *testing.T) {
	p := newTestPanel(t)
	main := p.setup()
	var games machineView
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "games"}, &games)
	var v instanceView
	p.must(200, "POST", "/v1/instances/game-1/move", p.admin, map[string]string{"machine": "games"}, &v)
	if v.MoveTo != "games" || v.Machine != "main" || !instance(t, p.desired(main), "game-1").Upload {
		t.Errorf("game-1 after the move was asked: %+v", v)
	}
	if status, _ := p.call("POST", "/v1/instances/game-1/move", p.admin, map[string]string{"machine": "nowhere"}); status != http.StatusBadRequest {
		t.Errorf("a move to no machine: status %d, want 400", status)
	}

	// Only the machine the instance leaves sends its folder.
	folder := []byte("a tar archive of game-1's folder")
	sum := sha256.Sum256(folder)
	archive := hex.EncodeToString(sum[:])
	if status, _ := p.call("POST", "/v1/agent/upload/game-1", games.Token, folder); status != http.StatusConflict {
		t.Errorf("the folder from the other machine: status %d, want 409", status)
	}
	p.must(204, "POST", "/v1/agent/upload/game-1", main, folder, nil)
	in := instance(t, p.desired(games.Token), "game-1")
	if in.Archive != archive || in.Port != 30066 || in.Upload {
		t.Errorf("game-1 on games: %+v", in)
	}
	for _, other := range p.desired(main).Instances {
		if other.Name == "game-1" {
			t.Error("game-1 is still on main")
		}
	}
	if status, _ := p.call("GET", "/v1/agent/files/"+archive, main, nil); status != http.StatusNotFound {
		t.Errorf("the moved folder fetched by main: status %d, want 404", status)
	}
	if status, out := p.call("GET", "/v1/agent/files/"+archive, games.Token, nil); status != 200 || !bytes.Equal(out, folder) {
		t.Errorf("the moved folder fetched by games: status %d", status)
	}

	// A move called off sends nothing.
	p.must(200, "POST", "/v1/instances/game-2/move", p.admin, map[string]string{"machine": "games"}, nil)
	var off instanceView
	p.must(200, "POST", "/v1/instances/game-2/move", p.admin, map[string]string{"machine": "main"}, &off)
	if off.MoveTo != "" || instance(t, p.desired(main), "game-2").Upload {
		t.Errorf("game-2 after its move was called off: %+v", off)
	}
	if status, _ := p.call("POST", "/v1/agent/upload/game-2", main, folder); status != http.StatusConflict {
		t.Errorf("the folder of a move called off: status %d, want 409", status)
	}

	// An instance that has not run since its move moves at once, with the
	// folder the panel keeps; once it runs, the panel drops that.
	var back instanceView
	p.must(200, "POST", "/v1/instances/game-1/move", p.admin, map[string]string{"machine": "main"}, &back)
	if in := instance(t, p.desired(main), "game-1"); back.Machine != "main" || in.Archive != archive || in.Upload {
		t.Errorf("game-1 moved back before it ran: %+v", in)
	}
	p.must(204, "POST", "/v1/agent/report", main, protocol.Report{Instances: []protocol.InstanceStatus{{Name: "game-1", State: protocol.Running}}}, nil)
	if in := instance(t, p.desired(main), "game-1"); in.Archive != "" || p.s.files.has(archive) {
		t.Errorf("game-1 runs, yet the panel keeps its folder: %+v", in)
	}
}

// A component's page gets a field for each setting: the component's own
// value, and what applies without one, the network's value or the blueprint's
// default, with secrets only ever masked.
func TestComponentDetail(t *testing.T) {
	p := newTestPanel(t)
	machine := p.setup()
	p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, testProxy, nil), nil)
	p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, `
name = "mode"
version = "1.0.0"
platform = "paper"
role = "mode"
kept = false
memory = 1024
start = "{{java}} -jar paper.jar"

[settings]
forwarding-secret = { secret = true }
db-address = { label = "Database", help = "Where MariaDB is." }
`, nil), nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "velocity", "blueprint": "proxy", "version": "1.0.0",
		"settings": map[string]string{"db-password": "Hunter22", "extra": "x"}}, nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "mode", "blueprint": "mode", "version": "1.0.0"}, nil)
	p.must(200, "PATCH", "/v1/settings", p.admin, map[string]string{"db-address": "db.internal"}, nil)
	secret := instance(t, p.desired(machine), "game-1").Settings[forwardingSecret]
	detail := func(name string) (componentDetail, map[string]settingField) {
		t.Helper()
		status, body := p.call("GET", "/v1/components/"+name, p.admin, nil)
		if status != http.StatusOK || strings.Contains(string(body), secret) || strings.Contains(string(body), "Hunter22") {
			t.Fatalf("component %s: status %d, or a secret in %s", name, status, body)
		}
		var d componentDetail
		if err := json.Unmarshal(body, &d); err != nil {
			t.Fatal(err)
		}
		fields := map[string]settingField{}
		for _, f := range d.Fields {
			fields[f.Name] = f
		}
		return d, fields
	}

	d, f := detail("velocity")
	if d.Memory != 1194 || d.Version != "1.0.0" || !slices.Equal(d.Versions, []string{"1.0.0"}) || d.OnDemand ||
		f["db-password"] != (settingField{Name: "db-password", Label: "db-password", Secret: true, Declared: true, Value: mask}) ||
		f[forwardingSecret].Value != mask || f["motd"].Value != "" || f["motd"].Inherited != "Hi" ||
		f["extra"] != (settingField{Name: "extra", Label: "extra", Value: "x"}) || d.Fields[len(d.Fields)-1].Name != "extra" {
		t.Errorf("velocity's page: %+v", d)
	}
	d, f = detail("mode")
	if !d.OnDemand || f[forwardingSecret].Value != "" || f[forwardingSecret].Inherited != mask ||
		f["db-address"] != (settingField{Name: "db-address", Label: "Database", Help: "Where MariaDB is.", Declared: true, Inherited: "db.internal"}) {
		t.Errorf("mode's page: %+v", d)
	}
	if status, _ := p.call("GET", "/v1/components/nothing", p.admin, nil); status != http.StatusNotFound {
		t.Errorf("a missing component: status %d, want 404", status)
	}
}
