package panel

import (
	"encoding/json"
	"fmt"
	"net/http"
	"strings"
	"testing"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

const testLobby = `
name = "lobby"
version = "1.0.0"
platform = "pumpkin"
role = "lobby"
kept = true
memory = 256
start = "./pumpkin"
`

// viewsWatch sends the agent's watch with the gen and the views it has.
func (p *testPanel) viewsWatch(token string, gen int64, views string) (int, protocol.Watch, time.Duration) {
	start := time.Now()
	status, out := p.call("GET", fmt.Sprintf("/v1/agent/watch?gen=%d&views=%s", gen, views), token, nil)
	var w protocol.Watch
	if status == http.StatusOK {
		if err := json.Unmarshal(out, &w); err != nil {
			p.t.Error(err)
		}
	}
	return status, w, time.Since(start)
}

// views returns the machine's views as a new agent gets them.
func (p *testPanel) views(token string) protocol.Views {
	p.t.Helper()
	status, w, _ := p.viewsWatch(token, 0, "")
	if status != http.StatusOK {
		p.t.Fatalf("watch: status %d", status)
	}
	if w.Views == nil {
		return protocol.Views{}
	}
	return *w.Views
}

func (p *testPanel) report(token string, ins ...protocol.InstanceStatus) {
	p.t.Helper()
	p.must(204, "POST", "/v1/agent/report", token, protocol.Report{Facts: protocol.Facts{Addresses: []string{"192.168.1.2"}}, Instances: ins}, nil)
}

func running(name string, base *protocol.BaseStatus) protocol.InstanceStatus {
	return protocol.InstanceStatus{Name: name, State: protocol.Running, Base: base}
}

// registry is a registry view in short: each component with its instances,
// each as name@address, with a + when joinable.
func registry(v protocol.Views) string {
	if v.Registry == nil {
		return "none"
	}
	var parts []string
	for _, c := range v.Registry.Components {
		var ins []string
		for _, i := range c.Instances {
			s := i.Name + "@" + i.Address
			if i.Joinable {
				s += "+"
			}
			ins = append(ins, s)
		}
		parts = append(parts, fmt.Sprintf("%s(%s)[%s]", c.Name, c.Role, strings.Join(ins, " ")))
	}
	return strings.Join(parts, " ")
}

func TestViews(t *testing.T) {
	p := newTestPanel(t)
	p.s.hold = 600 * time.Millisecond
	main := p.setup() // the machine main with game-1 and game-2 of the mode game
	p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, testProxy, nil), nil)
	p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, testLobby, nil), nil)
	var other machineView
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "other"}, &other)

	// A machine that runs neither the proxy nor a lobby reads no views.
	if v := p.views(main); v.Version != "" || v.Registry != nil || v.Menu != nil {
		t.Errorf("views without a proxy or a lobby: %+v", v)
	}
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "velocity", "blueprint": "proxy", "version": "1.0.0", "machines": []string{"main"}}, nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "lobby", "blueprint": "lobby", "version": "1.0.0", "machines": []string{"main"}, "port": 30070}, nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "arena", "blueprint": "game", "version": "1.0.0", "instances": 0,
		"settings": map[string]string{"menu-label": "Arena", "menu-icon": "iron_sword", "menu-order": "-1"}}, nil)
	if v := p.views(other.Token); v.Version != "" {
		t.Errorf("views for a machine without the proxy or a lobby: %+v", v)
	}

	// Before main reports, its instances count as running and joinable, so a
	// panel restart changes nothing for the proxy; the proxy itself is no
	// backend.
	v := p.views(main)
	if got, want := registry(v), "arena(mode)[] game(mode)[game-1@127.0.0.1:30066+ game-2@127.0.0.1:30067+] lobby(lobby)[lobby-1@127.0.0.1:30070+]"; got != want {
		t.Errorf("registry before a report:\n got %s\nwant %s", got, want)
	}
	if v.Menu == nil || len(v.Menu.Modes) != 2 {
		t.Fatalf("menu before a report: %+v", v.Menu)
	}
	arena, game := v.Menu.Modes[0], v.Menu.Modes[1]
	if arena != (protocol.MenuMode{Name: "arena", Label: "Arena", Icon: "iron_sword", Order: -1, State: protocol.MenuOffline}) ||
		game != (protocol.MenuMode{Name: "game", Label: "game", State: protocol.MenuOpen}) {
		t.Errorf("menu before a report: %+v", v.Menu.Modes)
	}

	// The reports decide: a running instance is listed, joinable by its
	// base's last status; one that starts is not, nor is one that stopped.
	p.report(main, running("game-1", &protocol.BaseStatus{Ready: true, Players: 3}), protocol.InstanceStatus{Name: "game-2", State: protocol.Starting},
		running("lobby-1", &protocol.BaseStatus{Ready: true, Joinable: true, Players: 1}), running("velocity-1", nil))
	v = p.views(main)
	if got, want := registry(v), "arena(mode)[] game(mode)[game-1@127.0.0.1:30066] lobby(lobby)[lobby-1@127.0.0.1:30070+]"; got != want {
		t.Errorf("registry after a report:\n got %s\nwant %s", got, want)
	}
	if g := v.Menu.Modes[1]; g.State != protocol.MenuStarting || g.Players != 3 {
		t.Errorf("game while game-1 is full and game-2 starts: %+v", g)
	}
	version := v.Version
	if p.views(main).Version != version {
		t.Error("the same views got another version")
	}

	// A held watch answers once the views change, and not for a report that
	// changes nothing they read.
	gen := p.desired(main).Gen
	held := func() chan protocol.Watch {
		c := make(chan protocol.Watch, 1)
		go func() {
			status, w, took := p.viewsWatch(main, gen, version)
			if status == http.StatusOK && took > p.s.hold-100*time.Millisecond {
				t.Errorf("a held watch answered after %v", took)
			}
			c <- w
		}()
		time.Sleep(100 * time.Millisecond)
		return c
	}
	c := held()
	p.must(204, "POST", "/v1/agent/report", main, protocol.Report{Facts: protocol.Facts{Addresses: []string{"192.168.1.2"}}, Metrics: protocol.Metrics{Load: 2},
		Instances: []protocol.InstanceStatus{{Name: "game-1", State: protocol.Running, CPU: 50, Base: &protocol.BaseStatus{Ready: true, Players: 3}},
			{Name: "game-2", State: protocol.Starting}, running("lobby-1", &protocol.BaseStatus{Ready: true, Joinable: true, Players: 1}), running("velocity-1", nil)}}, nil)
	if w := <-c; w.Views != nil {
		t.Errorf("a report of new metrics alone brought views: %+v", w.Views)
	}
	c = held()
	p.report(main, running("game-1", &protocol.BaseStatus{Ready: true, Players: 3}), running("game-2", &protocol.BaseStatus{Ready: true, Joinable: true}),
		running("lobby-1", &protocol.BaseStatus{Ready: true, Joinable: true, Players: 1}), running("velocity-1", nil))
	w := <-c
	if w.Views == nil || registry(*w.Views) != "arena(mode)[] game(mode)[game-1@127.0.0.1:30066 game-2@127.0.0.1:30067+] lobby(lobby)[lobby-1@127.0.0.1:30070+]" ||
		w.Views.Menu.Modes[1].State != protocol.MenuOpen || w.Views.Menu.Modes[1].Players != 3 {
		t.Fatalf("held watch when game-2 became joinable: %+v", w.Views)
	}
	version = w.Views.Version

	// A change in the database answers too: a new mode appears at once, and
	// its menu entry follows its settings. Its instance starts until its
	// agent reports it.
	c = held()
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "bedwars", "blueprint": "game", "version": "1.0.0", "machines": []string{"main"},
		"settings": map[string]string{"menu-order": "-1"}}, nil)
	w = <-c
	if w.Views == nil || len(w.Views.Menu.Modes) != 3 || w.Views.Menu.Modes[1].Name != "bedwars" || w.Views.Menu.Modes[1].State != protocol.MenuStarting {
		t.Fatalf("held watch when bedwars came: %+v", w.Views)
	}
	if status, _ := p.call("PATCH", "/v1/components/bedwars", p.admin, map[string]any{"settings": map[string]string{"menu-order": "first"}}); status != http.StatusBadRequest {
		t.Errorf("a menu-order that is no number: status %d, want 400", status)
	}

	// A stop takes an instance out once its agent reports it stopping, and a
	// machine that went silent keeps its instances listed.
	p.must(200, "POST", "/v1/instances/game-1/stop", p.admin, nil, nil)
	p.report(main, protocol.InstanceStatus{Name: "game-1", State: protocol.Stopping}, running("game-2", &protocol.BaseStatus{Ready: true, Joinable: true}),
		running("lobby-1", &protocol.BaseStatus{Ready: true, Joinable: true, Players: 1}), running("velocity-1", nil))
	if got := registry(p.views(main)); !strings.Contains(got, "game(mode)[game-2@127.0.0.1:30067+]") {
		t.Errorf("registry after game-1 stopped: %s", got)
	}
	p.s.offline = time.Millisecond
	time.Sleep(10 * time.Millisecond)
	if got := registry(p.views(main)); !strings.Contains(got, "game(mode)[game-2@127.0.0.1:30067+]") {
		t.Errorf("registry while main is silent: %s", got)
	}

	// An agent that sends no views parameter never gets views, rather than
	// at once again and again.
	if status, w, took := p.watch(main, p.desired(main).Gen); status != http.StatusNoContent || w.Views != nil || took < p.s.hold {
		t.Errorf("a watch without the views parameter: status %d after %v, views %+v", status, took, w.Views)
	}
}

func TestAddresses(t *testing.T) {
	p := newTestPanel(t)
	main := p.setup()
	p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, testProxy, nil), nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "velocity", "blueprint": "proxy", "version": "1.0.0", "machines": []string{"main"}}, nil)
	var games machineView
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "games"}, &games)
	p.must(204, "POST", "/v1/agent/report", games.Token, protocol.Report{Facts: protocol.Facts{Addresses: []string{"10.0.0.7", "192.168.1.5"}}}, nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "smp", "blueprint": "game", "version": "1.0.0", "machines": []string{"games"}}, nil)
	listens := func() protocol.Instance {
		t.Helper()
		return instance(t, p.desired(games.Token), "smp-1")
	}
	noticed := func() bool {
		t.Helper()
		list, err := p.s.notices(t.Context())
		if err != nil {
			t.Fatal(err)
		}
		for _, n := range list {
			if strings.Contains(n.Text, "Machine games has no address Velocity can reach") && strings.Contains(n.Text, "10.0.0.7, 192.168.1.5") {
				return true
			}
		}
		return false
	}
	set := func(settings map[string]string) {
		t.Helper()
		p.must(200, "PATCH", "/v1/components/velocity", p.admin, map[string]any{"settings": settings}, nil)
	}

	// Ports are unique per machine only: smp-1 takes the first port of its
	// own machine's range, which game-1 holds on main.
	in := listens()
	if in.Port != 30066 || in.Address != "127.0.0.1" {
		t.Errorf("smp-1 on a machine without an address listens on %s:%d, want 127.0.0.1:30066", in.Address, in.Port)
	}
	// On Velocity's own machine, backends listen on 127.0.0.1, where it dials them.
	if g := instance(t, p.desired(main), "game-1"); g.Address != "127.0.0.1" {
		t.Errorf("game-1 on Velocity's machine listens on %s", g.Address)
	}
	// A machine without an address stays out of the registry, with a notice
	// that offers its reported addresses.
	if got := registry(p.views(main)); got != "game(mode)[game-1@127.0.0.1:30066+ game-2@127.0.0.1:30067+] smp(mode)[]" {
		t.Errorf("registry with smp-1 on a machine without an address: %s", got)
	}
	if !noticed() {
		t.Error("no notice for a machine without an address")
	}

	// The backend network picks the address its agent reported in it; the
	// instance listens there from its next start, which its new gen shows.
	set(map[string]string{"backend-network": "10.0.0.0/16"})
	if after := listens(); after.Address != "10.0.0.7" || after.Gen != in.Gen+1 {
		t.Errorf("smp-1 after the backend network: %s, gen %d (was %d)", after.Address, after.Gen, in.Gen)
	}
	smp := protocol.Report{Facts: protocol.Facts{Addresses: []string{"10.0.0.7", "192.168.1.5"}},
		Instances: []protocol.InstanceStatus{running("smp-1", &protocol.BaseStatus{Ready: true, Joinable: true})}}
	p.must(204, "POST", "/v1/agent/report", games.Token, smp, nil)
	if got := registry(p.views(main)); !strings.Contains(got, "smp(mode)[smp-1@10.0.0.7:30066+]") {
		t.Errorf("registry with the backend network: %s", got)
	}
	if noticed() {
		t.Error("the notice stays after the machine got an address")
	}
	// New facts from its agent move it.
	in = listens()
	smp.Facts.Addresses = []string{"10.0.3.1"}
	p.must(204, "POST", "/v1/agent/report", games.Token, smp, nil)
	if after := listens(); after.Address != "10.0.3.1" || after.Gen != in.Gen+1 {
		t.Errorf("smp-1 after its machine's address changed: %s, gen %d (was %d)", after.Address, after.Gen, in.Gen)
	}

	// A fixed address wins over the network. A host name is dialled as it
	// is, while the server listens on every interface; Velocity's own machine
	// keeps 127.0.0.1.
	set(map[string]string{"backend-addresses": "games=smp.internal, main=10.0.0.1"})
	if after := listens(); after.Address != "0.0.0.0" {
		t.Errorf("smp-1 with a host name for its machine listens on %s", after.Address)
	}
	if got := registry(p.views(main)); !strings.Contains(got, "smp-1@smp.internal:30066") || !strings.Contains(got, "game-1@127.0.0.1:30066") {
		t.Errorf("registry with fixed addresses: %s", got)
	}
	set(map[string]string{"backend-addresses": "games=10.0.9.9"})
	if after := listens(); after.Address != "10.0.9.9" {
		t.Errorf("smp-1 with a fixed address listens on %s", after.Address)
	}

	// Settings the panel could not read are refused.
	for _, bad := range []map[string]string{
		{"backend-network": "10.0.0.0"}, {"backend-network": "private"},
		{"backend-addresses": "games"}, {"backend-addresses": "Games=10.0.0.7"}, {"backend-addresses": "games=10.0.0.7:30066"},
	} {
		if status, _ := p.call("PATCH", "/v1/components/velocity", p.admin, map[string]any{"settings": bad}); status != http.StatusBadRequest {
			t.Errorf("settings %v: status %d, want 400", bad, status)
		}
	}
}
