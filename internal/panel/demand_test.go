package panel

import (
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

const testArena = `
name = "arena"
version = "1.0.0"
platform = "pumpkin"
role = "mode"
kept = false
memory = 256
start = "./pumpkin"
`

// instancesNow is every instance in short: name@machine, with its desired
// state when that is not running.
func (p *testPanel) instancesNow() string {
	var list []instanceView
	p.must(200, "GET", "/v1/instances", p.admin, nil, &list)
	var parts []string
	for _, v := range list {
		s := v.Name + "@" + v.Machine
		if v.Desired != protocol.Running {
			s += ":" + v.Desired
		}
		parts = append(parts, s)
	}
	return strings.Join(parts, " ")
}

// waitInstances waits until instancesNow is want.
func (p *testPanel) waitInstances(want string) {
	p.t.Helper()
	var got string
	for end := time.Now().Add(3 * time.Second); time.Now().Before(end); time.Sleep(20 * time.Millisecond) {
		if got = p.instancesNow(); got == want {
			return
		}
	}
	p.t.Fatalf("instances:\n got %s\nwant %s", got, want)
}

func TestOnDemand(t *testing.T) {
	p := newTestPanel(t)
	p.s.idleStop = 300 * time.Millisecond
	var main, big machineView
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "main"}, &main)
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "big"}, &big)
	for _, def := range []string{testProxy, testArena} {
		p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, def, nil), nil)
	}
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "velocity", "blueprint": "proxy", "version": "1.0.0", "machines": []string{"main"},
		"settings": map[string]string{backendNetwork: "10.0.0.0/8"}}, nil)
	if status, out := p.call("POST", "/v1/components", p.admin, map[string]any{"name": "arena", "blueprint": "arena", "version": "1.0.0", "instances": 2, "ready": 3}); status != 400 {
		t.Errorf("ready above instances: status %d: %s", status, out)
	}
	if status, out := p.call("PATCH", "/v1/components/velocity", p.admin, map[string]any{"ready": 1}); status != 400 {
		t.Errorf("ready for a kept component: status %d: %s", status, out)
	}

	// Each machine's reports, complete every time, as an agent sends them.
	type machine struct {
		token string
		free  int
		ins   []protocol.InstanceStatus
	}
	machines := map[string]*machine{"main": {token: main.Token, free: 1000}, "big": {token: big.Token, free: 4000}}
	report := func(name string, events ...protocol.Event) {
		t.Helper()
		m := machines[name]
		p.must(204, "POST", "/v1/agent/report", m.token, protocol.Report{Facts: protocol.Facts{Addresses: []string{"10.0.0.7"}}, Instances: m.ins,
			Metrics: protocol.Metrics{MemoryFree: m.free}, Events: events}, nil)
	}
	set := func(name string, st protocol.InstanceStatus) { // on big, where every arena instance goes
		m := machines["big"]
		m.ins = slices.DeleteFunc(m.ins, func(x protocol.InstanceStatus) bool { return x.Name == name })
		st.Name = name
		m.ins = append(m.ins, st)
		report("big")
	}
	base := func(joinable bool, players int, phase string) *protocol.BaseStatus {
		return &protocol.BaseStatus{Ready: true, Joinable: joinable, Players: players, Phase: phase}
	}
	machines["main"].ins = []protocol.InstanceStatus{running("velocity-1", nil)}
	report("main")
	report("big")
	state := func(want string) {
		t.Helper()
		for _, c := range p.views(main.Token).Registry.Components {
			if c.Name == "arena" && c.State != want {
				t.Errorf("arena's state: %s, want %s", c.State, want)
			}
		}
	}

	// With none ready, nothing runs, yet the mode is open: a player who picks
	// it waits, and Velocity's demand starts an instance on the machine with
	// the most free memory.
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "arena", "blueprint": "arena", "version": "1.0.0", "instances": 2}, nil)
	time.Sleep(100 * time.Millisecond)
	p.waitInstances("velocity-1@main")
	state(protocol.MenuOpen)
	report("main", protocol.Event{Instance: "velocity-1", Kind: demandEvent, Target: "arena", Players: 1})
	p.waitInstances("arena-1@big velocity-1@main")
	state(protocol.MenuStarting)

	// The player arrives and the round starts, and nothing more starts, also
	// when the report that the instance took the player comes before
	// Velocity's report that none waits any more, as it can with the two on
	// different machines.
	set("arena-1", running("", base(true, 0, "")))
	state(protocol.MenuOpen)
	set("arena-1", running("", base(false, 1, "in game")))
	time.Sleep(100 * time.Millisecond)
	p.waitInstances("arena-1@big velocity-1@main")
	report("main", protocol.Event{Instance: "velocity-1", Kind: demandEvent, Target: "arena", Players: 0})

	// One ready: a spare starts, and once it is taken too the mode is full.
	p.must(200, "PATCH", "/v1/components/arena", p.admin, map[string]any{"ready": 1}, nil)
	p.waitInstances("arena-1@big arena-2@big velocity-1@main")
	set("arena-2", running("", base(true, 0, "")))
	state(protocol.MenuOpen)
	set("arena-2", running("", base(false, 2, "in game")))
	time.Sleep(100 * time.Millisecond)
	p.waitInstances("arena-1@big arena-2@big velocity-1@main")
	state(protocol.MenuFull)

	// A round that is done deletes its instance, and a spare takes its place;
	// so does a crash.
	set("arena-1", running("", base(false, 1, donePhase)))
	p.waitInstances("arena-1@big:deleted arena-2@big arena-3@big velocity-1@main")
	set("arena-3", protocol.InstanceStatus{State: protocol.Crashed})
	p.waitInstances("arena-1@big:deleted arena-2@big arena-3@big:deleted arena-4@big velocity-1@main")

	// An idle instance beyond the ready count stops, after idleStop, at the
	// panel's next look.
	set("arena-4", running("", base(true, 0, "")))
	p.must(200, "PATCH", "/v1/components/arena", p.admin, map[string]any{"ready": 0}, nil)
	time.Sleep(100 * time.Millisecond)
	if got := p.instancesNow(); !strings.Contains(got, "arena-4@big ") {
		t.Errorf("arena-4 went before its idle wait: %s", got)
	}
	time.Sleep(p.s.idleStop)
	p.s.pokeOnDemand()
	p.waitInstances("arena-1@big:deleted arena-2@big arena-3@big:deleted arena-4@big:deleted velocity-1@main")
	for _, name := range []string{"arena-1", "arena-3", "arena-4"} {
		set(name, protocol.InstanceStatus{State: protocol.Deleted})
	}
	p.waitInstances("arena-2@big velocity-1@main")
}

// A mode on demand with nowhere to start an instance waits for the next look,
// rather than looking again at once, over and over.
func TestOnDemandNowhere(t *testing.T) {
	p := newTestPanel(t)
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "tiny", "port_min": 30066, "port_max": 30066}, nil)
	for _, def := range []string{testBlueprint, testArena} {
		p.must(201, "POST", "/v1/blueprints", p.admin, packZip(t, def, nil), nil)
	}
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "game", "blueprint": "game", "version": "1.0.0"}, nil)
	p.must(201, "POST", "/v1/components", p.admin, map[string]any{"name": "arena", "blueprint": "arena", "version": "1.0.0", "ready": 1}, nil)
	viewsChanged := func() chan struct{} {
		p.s.mu.Lock()
		defer p.s.mu.Unlock()
		return p.s.viewsChanged
	}
	time.Sleep(200 * time.Millisecond)
	before := viewsChanged()
	time.Sleep(300 * time.Millisecond)
	if viewsChanged() != before {
		t.Error("the panel kept looking at a mode on demand that has nowhere to start an instance")
	}
	if got := p.instancesNow(); got != "game-1@tiny" {
		t.Errorf("instances: %s", got)
	}
}
