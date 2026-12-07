package agent

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"log/slog"
	"maps"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"
	"uuid"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// testBlueprint runs `sleep 600` as its server, so a test plays its base. motd
// is a live setting, size one that applies at the next start.
var testBlueprint = protocol.Blueprint{Name: "game", Version: "1.0.0", Role: "mode", Kept: true, Memory: 64, Start: "sleep 600",
	Settings: map[string]protocol.Setting{"motd": {Default: "Hi"}, "size": {Default: "1", Restart: true}}}

// shorten sets the local API's timings for a test, and puts them back after it.
func shorten(t *testing.T, hold, quiet, drain, console time.Duration) {
	old := []time.Duration{localHold, silence, drainTimeout, consoleTTL}
	t.Cleanup(func() { localHold, silence, drainTimeout, consoleTTL = old[0], old[1], old[2], old[3] })
	localHold, silence, drainTimeout, consoleTTL = hold, quiet, drain, console
}

// newTestAgent is an agent in plain mode, with its local API on a free port
// and the panel at panel, which may be empty when the test sends no reports.
func newTestAgent(t *testing.T, panel string) (*Agent, context.Context) {
	t.Helper()
	if _, err := exec.LookPath("sleep"); err != nil {
		t.Skip("needs sleep to stand in for a server")
	}
	data := t.TempDir()
	a := newAgent(Config{Panel: panel, Data: data}, slog.New(slog.DiscardHandler))
	a.systemd = false
	if err := os.Mkdir(filepath.Join(data, "instances"), 0o700); err != nil {
		t.Fatal(err)
	}
	ln, err := a.listenLocal("127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	a.serveLocal(ctx, ln)
	t.Cleanup(func() { cancel(); a.wg.Wait() })
	return a, ctx
}

// game is the instance game-n as the panel wants it.
func game(n int, gen int64, desired string, settings map[string]string) protocol.Instance {
	return protocol.Instance{Name: fmt.Sprintf("game-%d", n), Component: "game", Blueprint: "game@1.0.0", Port: 30065 + n, Memory: 64,
		Settings: settings, Desired: desired, Gen: gen}
}

func (a *Agent) want(ctx context.Context, gen int64, ins ...protocol.Instance) {
	a.apply(ctx, &protocol.Desired{Gen: gen, Instances: ins, Blueprints: map[string]protocol.Blueprint{"game@1.0.0": testBlueprint}}, false)
}

// waitFor waits until the instance's state is want, and returns its token.
func waitFor(t *testing.T, a *Agent, name, want string, within time.Duration) string {
	t.Helper()
	for end := time.Now().Add(within); ; time.Sleep(10 * time.Millisecond) {
		a.mu.Lock()
		i := a.insts[name]
		state, token := "", ""
		if i != nil {
			state = i.status.State
			if i.link != nil {
				token = i.link.token
			}
		}
		a.mu.Unlock()
		if state == want {
			return token
		}
		if time.Now().After(end) {
			t.Fatalf("%s is %q after %v, want %q", name, state, within, want)
		}
	}
}

// local sends a request to the agent's local API as a base does, and returns
// the answer's status and body.
func local(t *testing.T, a *Agent, method, path, token string, body any) (int, []byte) {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, _ := http.NewRequest(method, a.localURL+path, rd)
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		t.Error(err)
		return 0, nil
	}
	defer resp.Body.Close()
	out, _ := io.ReadAll(resp.Body)
	return resp.StatusCode, out
}

type watched struct {
	status int
	w      protocol.LocalWatch
	took   time.Duration
}

// watch holds a base's GET /v1/watch in the background, and returns its
// answer on the channel.
func watch(t *testing.T, a *Agent, token string, gen int64) chan watched {
	c := make(chan watched, 1)
	go func() {
		start := time.Now()
		status, out := local(t, a, "GET", fmt.Sprintf("/v1/watch?gen=%d", gen), token, nil)
		var w protocol.LocalWatch
		if status == http.StatusOK {
			json.Unmarshal(out, &w)
		}
		c <- watched{status, w, time.Since(start)}
	}()
	time.Sleep(50 * time.Millisecond) // until it is surely held
	return c
}

func (a *Agent) base(name string) (*protocol.BaseStatus, int64) {
	for _, st := range a.snapshot(map[string]sample{}).Instances {
		if st.Name == name {
			return st.Base, st.Gen
		}
	}
	return nil, 0
}

func TestLocalAPI(t *testing.T) {
	shorten(t, 300*time.Millisecond, 300*time.Millisecond, time.Minute, 200*time.Millisecond)
	reports := make(chan protocol.Report, 10)
	panel := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var rep protocol.Report
		json.NewDecoder(r.Body).Decode(&rep)
		reports <- rep
		w.WriteHeader(http.StatusNoContent)
	}))
	defer panel.Close()
	a, ctx := newTestAgent(t, panel.URL)
	settings := map[string]string{"motd": "Hi", "size": "1"}
	a.want(ctx, 1, game(1, 1, protocol.Running, settings), game(2, 1, protocol.Running, settings))
	one, two := waitFor(t, a, "game-1", protocol.Running, 5*time.Second), waitFor(t, a, "game-2", protocol.Running, 5*time.Second)
	if one == "" || two == "" || one == two {
		t.Fatalf("tokens %q and %q", one, two)
	}

	// The token comes in the server's environment, beside the API's address.
	a.mu.Lock()
	pid := a.insts["game-1"].srv.(*child).cmd.Process.Pid
	a.mu.Unlock()
	env, err := os.ReadFile(fmt.Sprintf("/proc/%d/environ", pid))
	if err == nil && (!bytes.Contains(env, []byte("AGENT_TOKEN="+one+"\x00")) || !bytes.Contains(env, []byte("AGENT_URL="+a.localURL+"\x00"))) {
		t.Errorf("game-1's environment lacks its token or the API's address")
	}

	// Without a server's token nothing goes through.
	for _, token := range []string{"", "secret", uuid.NewV4().String(), "Bearer"} {
		for _, path := range []string{"GET /v1/watch", "POST /v1/status", "POST /v1/events"} {
			method, p, _ := strings.Cut(path, " ")
			if status, _ := local(t, a, method, p, token, map[string]any{"kind": "demand"}); status != http.StatusUnauthorized {
				t.Errorf("%s with token %q: status %d, want 401", path, token, status)
			}
		}
	}

	// The first watch answers at once with the server's own settings.
	r := <-watch(t, a, one, 0)
	if r.status != 200 || r.w.Settings["motd"] != "Hi" || r.w.Drain || r.took > 200*time.Millisecond {
		t.Fatalf("first watch: %+v", r)
	}
	gen := r.w.Gen
	if r := <-watch(t, a, one, gen); r.status != http.StatusNoContent || r.took < localHold {
		t.Errorf("a watch without news: status %d after %v, want 204 after %v", r.status, r.took, localHold)
	}

	// A status lands on the instance whose token it carries, never another.
	if status, out := local(t, a, "POST", "/v1/status", one, protocol.BaseStatus{Ready: true, Joinable: true, Players: 2, Phase: "waiting",
		Problems: []string{"no database"}}); status != http.StatusNoContent {
		t.Fatalf("status: %d %s", status, out)
	}
	if b, _ := a.base("game-1"); b == nil || b.Players != 2 || !b.Ready || b.Phase != "waiting" || len(b.Problems) != 1 || b.NotResponding {
		t.Errorf("game-1's base status %+v", b)
	}
	if b, _ := a.base("game-2"); b != nil {
		t.Errorf("game-2 has the base status %+v, which only game-1 posted", b)
	}
	if status, _ := local(t, a, "POST", "/v1/status", one, map[string]int{"players": -1}); status != http.StatusBadRequest {
		t.Errorf("a status with -1 players: %d, want 400", status)
	}

	// A base silent for a while after a status is not responding, until its
	// next status.
	time.Sleep(silence + 100*time.Millisecond)
	if b, _ := a.base("game-1"); b == nil || !b.NotResponding {
		t.Errorf("game-1 after a silence: %+v", b)
	}
	local(t, a, "POST", "/v1/status", one, protocol.BaseStatus{Ready: true, Players: 2})
	if b, _ := a.base("game-1"); b == nil || b.NotResponding {
		t.Errorf("game-1 after its next status: %+v", b)
	}

	// A live setting reaches a held watch at once, and the server runs as the
	// new gen without a restart; game-2's watch hears nothing.
	gen2 := (<-watch(t, a, two, 0)).w.Gen
	held, other := watch(t, a, one, gen), watch(t, a, two, gen2)
	a.want(ctx, 2, game(1, 2, protocol.Running, map[string]string{"motd": "Hello", "size": "1"}), game(2, 1, protocol.Running, settings))
	r = <-held
	if r.status != 200 || r.w.Settings["motd"] != "Hello" || r.w.Gen == gen || r.took > 200*time.Millisecond {
		t.Fatalf("a held watch when a live setting changed: %+v", r)
	}
	gen = r.w.Gen
	if _, g := a.base("game-1"); g != 2 {
		t.Errorf("game-1 reports gen %d after a live change, want 2", g)
	}
	if r := <-other; r.status != http.StatusNoContent {
		t.Errorf("game-2's watch when game-1's setting changed: %+v", r)
	}

	// A setting that applies at the next start stays as the server started,
	// and the server stays at its gen; a live one still changes.
	held = watch(t, a, one, gen)
	a.want(ctx, 3, game(1, 3, protocol.Running, map[string]string{"motd": "Hello", "size": "2"}), game(2, 1, protocol.Running, settings))
	if r := <-held; r.status != http.StatusNoContent {
		t.Errorf("a held watch when only a restart setting changed: %+v", r)
	}
	a.want(ctx, 4, game(1, 4, protocol.Running, map[string]string{"motd": "Hey", "size": "2"}), game(2, 1, protocol.Running, settings))
	r = <-watch(t, a, one, gen)
	if r.status != 200 || r.w.Settings["motd"] != "Hey" || r.w.Settings["size"] != "1" {
		t.Errorf("settings after a restart setting, then a live one: %+v", r)
	}
	gen = r.w.Gen
	if _, g := a.base("game-1"); g != 2 {
		t.Errorf("game-1 reports gen %d with a restart setting pending, want 2", g)
	}

	// A console line reaches a held watch once, and a note in the log shows
	// it went; one that no watch takes is dropped, with a note too.
	held = watch(t, a, one, gen)
	a.command(ctx, protocol.Command{ID: 1, Instance: "game-1", Op: "console", Line: "list"})
	if r := <-held; r.status != 200 || len(r.w.Console) != 1 || r.w.Console[0] != "list" || r.w.Gen != gen {
		t.Errorf("a held watch when a console line came: %+v", r)
	}
	if r := <-watch(t, a, one, gen); r.status != http.StatusNoContent {
		t.Errorf("the next watch repeated the console line: %+v", r)
	}
	a.command(ctx, protocol.Command{ID: 2, Instance: "game-2", Op: "console", Line: "say hi"})
	time.Sleep(consoleTTL + 100*time.Millisecond)
	if r := <-watch(t, a, two, 0); len(r.w.Console) != 0 {
		t.Errorf("a console line older than its expiry arrived: %+v", r)
	}
	log1, _ := os.ReadFile(filepath.Join(a.cfg.Data, "instances", "game-1.log"))
	log2, _ := os.ReadFile(filepath.Join(a.cfg.Data, "instances", "game-2.log"))
	if !strings.Contains(string(log1), "console line for the server's base: list") || !strings.Contains(string(log2), "console line dropped") {
		t.Errorf("logs without the console notes:\n%s\n%s", log1, log2)
	}

	// Events wait for the next report that gets through, with the instance
	// that posted them; beyond 100, the oldest go.
	if status, _ := local(t, a, "POST", "/v1/events", one, protocol.Event{Target: "smp-1"}); status != http.StatusBadRequest {
		t.Errorf("an event without a kind: %d, want 400", status)
	}
	for n := range maxEvents + 5 {
		if status, out := local(t, a, "POST", "/v1/events", one, protocol.Event{Kind: "conn_failed", Target: "smp-1", Instance: "smp-1",
			Reason: fmt.Sprint(n)}); status != http.StatusNoContent {
			t.Fatalf("event: %d %s", status, out)
		}
	}
	if err := a.report(ctx, map[string]sample{}); err != nil {
		t.Fatal(err)
	}
	rep := <-reports
	if len(rep.Events) != maxEvents || rep.Events[0].Reason != "5" || rep.Events[0].Instance != "game-1" || rep.Events[0].Time.IsZero() {
		t.Errorf("events in the report: %d, the first %+v", len(rep.Events), rep.Events[0])
	}
	if err := a.report(ctx, map[string]sample{}); err != nil {
		t.Fatal(err)
	}
	if rep := <-reports; len(rep.Events) != 0 {
		t.Errorf("events sent twice: %d", len(rep.Events))
	}

	// A token stops working once its server ends.
	a.want(ctx, 5, game(1, 4, protocol.Running, map[string]string{"motd": "Hey", "size": "2"}), game(2, 2, protocol.Stopped, settings))
	waitFor(t, a, "game-2", protocol.Stopped, 5*time.Second)
	if status, _ := local(t, a, "GET", "/v1/watch", two, nil); status != http.StatusUnauthorized {
		t.Errorf("the token of a server that ended: %d, want 401", status)
	}
}

// Before a stop, a server with a base hears through its watch that it should
// move its players out, and stops once they are gone or the wait is over; a
// server without a base stops at once.
func TestDrain(t *testing.T) {
	shorten(t, time.Second, time.Minute, 500*time.Millisecond, time.Second)
	a, ctx := newTestAgent(t, "")
	settings := map[string]string{"motd": "Hi", "size": "1"}
	gen := int64(1)
	run := func(desired string) {
		gen++
		a.want(ctx, gen, game(1, gen, desired, settings))
	}
	run(protocol.Running)
	token := waitFor(t, a, "game-1", protocol.Running, 5*time.Second)
	local(t, a, "POST", "/v1/status", token, protocol.BaseStatus{Ready: true, Players: 2})

	// Players stay on: the stop waits for the timeout.
	r := <-watch(t, a, token, 0)
	held := watch(t, a, token, r.w.Gen)
	start := time.Now()
	run(protocol.Stopped)
	if r := <-held; r.status != 200 || !r.w.Drain {
		t.Errorf("the watch at a stop: %+v", r)
	}
	time.Sleep(300 * time.Millisecond)
	waitFor(t, a, "game-1", protocol.Stopping, 0)
	waitFor(t, a, "game-1", protocol.Stopped, 5*time.Second)
	if took := time.Since(start); took < drainTimeout {
		t.Errorf("a server with players on stopped after %v, before the wait of %v", took, drainTimeout)
	}

	// Players leave: the stop goes on at once.
	drainTimeout = time.Minute
	run(protocol.Running)
	token = waitFor(t, a, "game-1", protocol.Running, 5*time.Second)
	local(t, a, "POST", "/v1/status", token, protocol.BaseStatus{Ready: true, Players: 3})
	run(protocol.Stopped)
	time.Sleep(200 * time.Millisecond)
	waitFor(t, a, "game-1", protocol.Stopping, 0)
	start = time.Now()
	local(t, a, "POST", "/v1/status", token, protocol.BaseStatus{Players: 0})
	waitFor(t, a, "game-1", protocol.Stopped, 5*time.Second)
	if took := time.Since(start); took > time.Second {
		t.Errorf("the stop took %v after the players left", took)
	}

	// Without a base, a stop sends SIGTERM at once.
	run(protocol.Running)
	waitFor(t, a, "game-1", protocol.Running, 5*time.Second)
	start = time.Now()
	run(protocol.Stopped)
	waitFor(t, a, "game-1", protocol.Stopped, 5*time.Second)
	if took := time.Since(start); took > time.Second {
		t.Errorf("a server without a base stopped after %v", took)
	}
}

func TestLiveSettings(t *testing.T) {
	bp := protocol.Blueprint{Settings: map[string]protocol.Setting{"motd": {}, "label": {}, "max-players": {Restart: true}}}
	start := want{in: protocol.Instance{Memory: 64, Settings: map[string]string{"motd": "Hi", "label": "A", "max-players": "20", "db-address": "db"}},
		bp: bp, hasBP: true}
	with := func(change func(in *protocol.Instance)) want {
		w := start
		w.in.Settings = maps.Clone(start.in.Settings)
		change(&w.in)
		return w
	}
	for _, c := range []struct {
		name    string
		now     want
		restart bool
		live    map[string]string
	}{
		{"nothing changed", start, false, start.in.Settings},
		{"a live setting", with(func(in *protocol.Instance) { in.Settings["motd"] = "Hello" }), false,
			map[string]string{"motd": "Hello", "label": "A", "max-players": "20", "db-address": "db"}},
		{"a live setting cleared", with(func(in *protocol.Instance) { delete(in.Settings, "label") }), false,
			map[string]string{"motd": "Hi", "max-players": "20", "db-address": "db"}},
		{"a restart setting", with(func(in *protocol.Instance) { in.Settings["max-players"] = "30"; in.Settings["motd"] = "Hey" }), true,
			map[string]string{"motd": "Hey", "label": "A", "max-players": "20", "db-address": "db"}},
		{"a setting the blueprint does not declare", with(func(in *protocol.Instance) { in.Settings["db-address"] = "other" }), true, start.in.Settings},
		{"a new undeclared setting", with(func(in *protocol.Instance) { in.Settings["forwarding-secret"] = "X" }), true, start.in.Settings},
		{"memory", with(func(in *protocol.Instance) { in.Memory = 128 }), true, start.in.Settings},
	} {
		if got := restartNeeded(start, c.now); got != c.restart {
			t.Errorf("%s: restartNeeded = %v", c.name, got)
		}
		if got := liveSettings(start, c.now); !maps.Equal(got, c.live) {
			t.Errorf("%s: liveSettings = %v, want %v", c.name, got, c.live)
		}
	}
	// A start the agent does not know needs a restart for any change, and its
	// base gets the panel's settings.
	now := with(func(in *protocol.Instance) { in.Settings["motd"] = "Hello" })
	if !restartNeeded(want{}, now) || !maps.Equal(liveSettings(want{}, now), now.in.Settings) {
		t.Error("an unknown start")
	}
}

func TestEnvToken(t *testing.T) {
	path := filepath.Join(t.TempDir(), "smp-1.env")
	content, _ := environmentFile([]string{"HOME=/x", "AGENT_TOKEN=from-blueprint", "AGENT_URL=http://127.0.0.1:30065", "AGENT_TOKEN=abc-123"})
	os.WriteFile(path, content, 0o600)
	if got := envToken(path); got != "abc-123" {
		t.Errorf("envToken = %q, want the last one, abc-123", got)
	}
	if got := envToken(path + ".missing"); got != "" {
		t.Errorf("envToken of a missing file = %q", got)
	}
}

var (
	proxyBlueprint = protocol.Blueprint{Name: "proxy", Version: "1.0.0", Role: "proxy", Kept: true, Memory: 64, Start: "sleep 600"}
	lobbyBlueprint = protocol.Blueprint{Name: "lobby", Version: "1.0.0", Role: "lobby", Kept: true, Memory: 64, Start: "sleep 600"}
	proxyInstance  = protocol.Instance{Name: "velocity-1", Component: "velocity", Blueprint: "proxy@1.0.0", Port: 25565, Memory: 64,
		Desired: protocol.Running, Gen: 1}
	testViews = protocol.Views{Version: "v1",
		Registry: &protocol.Registry{Components: []protocol.RegistryComponent{{Name: "lobby", Role: "lobby",
			Instances: []protocol.RegistryInstance{{Name: "lobby-1", Address: "127.0.0.1:30066", Joinable: true}}}}},
		Menu: &protocol.Menu{Modes: []protocol.MenuMode{{Name: "smp", Label: "SMP", Icon: "grass_block", State: protocol.MenuOpen, Players: 2}}}}
)

// Each server's base gets the view its role reads, and only that: the proxy
// the registry, a lobby the menu. A change answers the held watches of those
// whose view changed, at once.
func TestViewsToBases(t *testing.T) {
	shorten(t, 400*time.Millisecond, time.Minute, time.Minute, time.Second)
	a, ctx := newTestAgent(t, "")
	a.apply(ctx, &protocol.Desired{Gen: 1, Instances: []protocol.Instance{proxyInstance,
		{Name: "lobby-1", Component: "lobby", Blueprint: "lobby@1.0.0", Port: 30066, Memory: 64, Desired: protocol.Running, Gen: 1},
		game(2, 1, protocol.Running, nil)},
		Blueprints: map[string]protocol.Blueprint{"proxy@1.0.0": proxyBlueprint, "lobby@1.0.0": lobbyBlueprint, "game@1.0.0": testBlueprint}}, false)
	names := []string{"velocity-1", "lobby-1", "game-2"}
	tokens := map[string]string{}
	for _, name := range names {
		tokens[name] = waitFor(t, a, name, protocol.Running, 5*time.Second)
	}
	// Before the panel sent any, there are none.
	if r := <-watch(t, a, tokens["velocity-1"], 0); r.status != 200 || r.w.Registry != nil || r.w.Menu != nil {
		t.Errorf("first watch without views: %+v", r)
	}

	a.setViews(testViews)
	gens := map[string]int64{}
	for _, name := range names {
		r := <-watch(t, a, tokens[name], 0)
		gens[name] = r.w.Gen
		switch name {
		case "velocity-1":
			if r.w.Registry == nil || !reflect.DeepEqual(*r.w.Registry, *testViews.Registry) || r.w.Menu != nil {
				t.Errorf("the proxy's watch: %+v", r.w)
			}
		case "lobby-1":
			if r.w.Menu == nil || !reflect.DeepEqual(*r.w.Menu, *testViews.Menu) || r.w.Registry != nil {
				t.Errorf("the lobby's watch: %+v", r.w)
			}
		default:
			if r.w.Registry != nil || r.w.Menu != nil {
				t.Errorf("a mode's watch: %+v", r.w)
			}
		}
	}

	// The menu changes, and only the lobby hears of it.
	held := map[string]chan watched{}
	for _, name := range names {
		held[name] = watch(t, a, tokens[name], gens[name])
	}
	changed := testViews
	changed.Version, changed.Menu = "v2", &protocol.Menu{Modes: []protocol.MenuMode{{Name: "smp", Label: "SMP", State: protocol.MenuFull, Players: 20}}}
	a.setViews(changed)
	for _, name := range names {
		r := <-held[name]
		if name == "lobby-1" {
			if r.status != 200 || r.w.Gen == gens[name] || r.w.Menu == nil || r.w.Menu.Modes[0].State != protocol.MenuFull || r.took > 300*time.Millisecond {
				t.Errorf("the lobby's held watch when the menu changed: %+v", r)
			}
		} else if r.status != http.StatusNoContent {
			t.Errorf("%s's held watch when only the menu changed: %+v", name, r)
		}
	}
}

// With the panel gone, a restarted agent gives the proxy's base the views it
// saved, with its first watch, before it takes players (architecture,
// section 5.4).
func TestSavedViews(t *testing.T) {
	if _, err := exec.LookPath("sleep"); err != nil {
		t.Skip("needs sleep to stand in for a server")
	}
	data := t.TempDir()
	desired := protocol.Desired{Gen: 1, Instances: []protocol.Instance{proxyInstance}, Blueprints: map[string]protocol.Blueprint{"proxy@1.0.0": proxyBlueprint}}
	asked := make(chan string, 100) // the views each watch says the agent has
	panel := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/v1/agent/watch" {
			w.WriteHeader(http.StatusNoContent) // reports
			return
		}
		have := r.URL.Query().Get("views")
		select {
		case asked <- have:
		default:
		}
		if have != testViews.Version {
			json.NewEncoder(w).Encode(protocol.Watch{Desired: &desired, Views: &testViews})
			return
		}
		select { // held without news
		case <-r.Context().Done():
		case <-time.After(time.Second):
		}
		w.WriteHeader(http.StatusNoContent)
	}))
	start := func() (*Agent, func()) {
		a := newAgent(Config{Panel: panel.URL, Data: data}, slog.New(slog.DiscardHandler))
		a.systemd = false
		ctx, cancel := context.WithCancel(context.Background())
		done := make(chan error, 1)
		go func() { done <- a.run(ctx, "127.0.0.1:0") }()
		return a, func() {
			cancel()
			if err := <-done; err != nil {
				t.Error(err)
			}
		}
	}

	a, stop := start()
	token := waitFor(t, a, "velocity-1", protocol.Running, 5*time.Second)
	if r := <-watch(t, a, token, 0); r.w.Registry == nil || !reflect.DeepEqual(*r.w.Registry, *testViews.Registry) {
		t.Errorf("the proxy's first watch: %+v", r.w)
	}
	if first, next := <-asked, <-asked; first != "" || next != testViews.Version {
		t.Errorf("the agent's watches said it had views %q, then %q", first, next)
	}
	stop()
	panel.Close()

	b, stop := start()
	defer stop()
	token = waitFor(t, b, "velocity-1", protocol.Running, 5*time.Second)
	if r := <-watch(t, b, token, 0); r.status != 200 || r.w.Registry == nil || !reflect.DeepEqual(*r.w.Registry, *testViews.Registry) {
		t.Errorf("the proxy's first watch with the panel gone: %+v", r)
	}
}
