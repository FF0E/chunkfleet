package panel

import (
	"slices"
	"testing"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// modes lists the modes in the menu view and the components in the registry
// view that main's proxy and lobby get.
func (p *testPanel) modes(token string) (menu, reg []string) {
	p.t.Helper()
	v := p.views(token)
	for _, m := range v.Menu.Modes {
		menu = append(menu, m.Name)
	}
	for _, c := range v.Registry.Components {
		reg = append(reg, c.Name)
	}
	return menu, reg
}

func TestCloseAndRemove(t *testing.T) {
	p := newTestPanel(t)
	var main machineView
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "main"}, &main)
	for _, def := range []string{testProxy, testLobby, testArena} {
		p.must(201, "POST", "/v1/modules", p.admin, packZip(t, def, nil), nil)
	}
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "velocity", "module": "proxy", "version": "1.0.0"}, nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "lobby", "module": "lobby", "version": "1.0.0"}, nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "arena", "module": "arena", "version": "1.0.0", "instances": 3, "ready": 1}, nil)
	ins := []protocol.InstanceStatus{running("velocity-1", nil), running("lobby-1", &protocol.BaseStatus{Ready: true, Joinable: true})}
	set := func(name string, st protocol.InstanceStatus) {
		t.Helper()
		ins = slices.DeleteFunc(ins, func(x protocol.InstanceStatus) bool { return x.Name == name })
		st.Name = name
		ins = append(ins, st)
		p.report(main.Token, ins...)
	}
	base := func(joinable bool, players int, phase string) *protocol.BaseStatus {
		return &protocol.BaseStatus{Ready: true, Joinable: joinable, Players: players, Phase: phase}
	}
	p.report(main.Token, ins...)
	p.waitInstances("arena-1@main lobby-1@main velocity-1@main")
	// A round runs on arena-1, a player waits on arena-2, and arena-3 is the
	// spare that took arena-2's place.
	set("arena-1", running("", base(false, 2, "in game")))
	p.waitInstances("arena-1@main arena-2@main lobby-1@main velocity-1@main")
	set("arena-2", running("", base(true, 1, "")))
	p.waitInstances("arena-1@main arena-2@main arena-3@main lobby-1@main velocity-1@main")
	set("arena-3", running("", base(true, 0, "")))
	if menu, reg := p.modes(main.Token); !slices.Contains(menu, "arena") || !slices.Contains(reg, "arena") {
		t.Fatalf("before the close: menu %v, registry %v", menu, reg)
	}

	// Closed, the mode leaves both views. The waiting room and the spare go,
	// the waiting player to the lobby, while the round runs on, and nothing
	// new starts, not even for a demand.
	if status, out := p.call("PATCH", "/v1/components/lobby", p.admin, map[string]any{"closed": true}); status != 400 {
		t.Errorf("a closed lobby: status %d: %s", status, out)
	}
	var c component
	p.must(200, "PATCH", "/v1/components/arena", p.admin, map[string]any{"closed": true}, &c)
	if !c.Closed {
		t.Errorf("the answer: %+v", c)
	}
	if menu, reg := p.modes(main.Token); slices.Contains(menu, "arena") || slices.Contains(reg, "arena") {
		t.Errorf("closed: menu %v, registry %v", menu, reg)
	}
	p.waitInstances("arena-1@main arena-2@main:deleted arena-3@main:deleted lobby-1@main velocity-1@main")
	p.must(204, "POST", "/v1/agent/report", main.Token, protocol.Report{Facts: protocol.Facts{Addresses: []string{"192.168.1.2"}}, Instances: ins,
		Events: []protocol.Event{{Instance: "velocity-1", Kind: demandEvent, Target: "arena", Players: 1}}}, nil)
	set("arena-2", protocol.InstanceStatus{State: protocol.Deleted})
	set("arena-3", protocol.InstanceStatus{State: protocol.Deleted})
	time.Sleep(100 * time.Millisecond)
	p.waitInstances("arena-1@main lobby-1@main velocity-1@main")

	// The round ends, and opened again, the mode is back with a spare.
	set("arena-1", running("", base(false, 2, donePhase)))
	p.waitInstances("arena-1@main:deleted lobby-1@main velocity-1@main")
	set("arena-1", protocol.InstanceStatus{State: protocol.Deleted})
	p.must(200, "PATCH", "/v1/components/arena", p.admin, map[string]any{"closed": false}, nil)
	p.waitInstances("arena-4@main lobby-1@main velocity-1@main")
	if menu, _ := p.modes(main.Token); !slices.Contains(menu, "arena") {
		t.Errorf("opened again: menu %v", menu)
	}

	// Removed, its instances go at once, and the component once they are.
	p.must(202, "DELETE", "/v1/components/arena", p.admin, nil, nil)
	p.waitInstances("arena-4@main:deleted lobby-1@main velocity-1@main")
	var d componentDetail
	p.must(200, "GET", "/v1/components/arena", p.admin, nil, &d)
	if !d.Removed {
		t.Errorf("on its way out: %+v", d.component)
	}
	if status, out := p.call("PATCH", "/v1/components/arena", p.admin, map[string]any{"memory": 300}); status != 409 {
		t.Errorf("a change while it goes: status %d: %s", status, out)
	}
	if status, out := p.call("POST", "/v1/components", p.admin, map[string]any{"name": "arena", "module": "arena", "version": "1.0.0"}); status != 409 {
		t.Errorf("the same name while it goes: status %d: %s", status, out)
	}
	set("arena-4", protocol.InstanceStatus{State: protocol.Deleted})
	p.waitInstances("lobby-1@main velocity-1@main")
	p.must(404, "GET", "/v1/components/arena", p.admin, nil, nil)
	if menu, reg := p.modes(main.Token); slices.Contains(menu, "arena") || slices.Contains(reg, "arena") {
		t.Errorf("removed: menu %v, registry %v", menu, reg)
	}

	// Made again, with one instance ready by default, its instances number
	// on from where they were; and with none it goes at once.
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "arena", "module": "arena", "version": "1.0.0"}, &c)
	if c.Ready != 1 {
		t.Errorf("a mode on demand is made with %d ready, want 1", c.Ready)
	}
	p.waitInstances("arena-5@main lobby-1@main velocity-1@main")
	p.must(200, "PATCH", "/v1/components/arena", p.admin, map[string]any{"ready": 0}, nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "spare", "module": "arena", "version": "1.0.0", "ready": 0}, nil)
	p.must(204, "DELETE", "/v1/components/spare", p.admin, nil, nil)
	p.must(404, "GET", "/v1/components/spare", p.admin, nil, nil)
	p.must(404, "DELETE", "/v1/components/spare", p.admin, nil, nil)
}
