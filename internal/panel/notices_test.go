package panel

import (
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// notices returns the texts of the notices of the moment, one per line.
func (p *testPanel) notices() string {
	p.t.Helper()
	var list []notice
	p.must(200, "GET", "/v1/notices", p.admin, nil, &list)
	texts := make([]string, len(list))
	for i, n := range list {
		texts[i] = n.Text
	}
	return strings.Join(texts, "\n")
}

func TestNotices(t *testing.T) {
	p := newTestPanel(t)
	p.s.offline, p.s.silent = 300*time.Millisecond, 600*time.Millisecond
	machine := p.setup()
	report := func(states ...protocol.InstanceStatus) {
		t.Helper()
		p.must(204, "POST", "/v1/agent/report", machine, protocol.Report{Instances: states}, nil)
	}
	crash := &protocol.Crash{Time: time.Now(), Exit: "signal: killed", Count: 1}
	old := &protocol.Crash{Time: time.Now().Add(-crashShown - time.Minute), Exit: "signal: killed", Count: 1}
	crashed := protocol.InstanceStatus{Name: "game-1", State: protocol.Crashed, Crash: crash}
	running := protocol.InstanceStatus{Name: "game-1", State: protocol.Running}

	// A crash and a failed start show.
	report(crashed, protocol.InstanceStatus{Name: "game-2", State: protocol.Failed, Error: "the download did not match its SHA-256"})
	if n := p.notices(); !strings.Contains(n, "game-1 crashed at") || !strings.Contains(n, "signal: killed") || !strings.Contains(n, "game-2 could not start: the download did not match") {
		t.Errorf("notices after a crash and a failed start: %q", n)
	}

	// A failed start's notice clears once the instance runs. A crash's stays
	// for 10 minutes after it, also once the instance runs again, as its
	// agent goes on reporting the crash; while the instance stays crashed, it
	// stays however old the crash.
	report(protocol.InstanceStatus{Name: "game-1", State: protocol.Running, Crash: crash}, protocol.InstanceStatus{Name: "game-2", State: protocol.Running})
	if n := p.notices(); !strings.Contains(n, "game-1 crashed at") || strings.Contains(n, "game-2") {
		t.Errorf("notices once both run again, just after the crash: %q", n)
	}
	report(protocol.InstanceStatus{Name: "game-1", State: protocol.Running, Crash: old})
	if n := p.notices(); n != "" {
		t.Errorf("notices once game-1 runs, 11 minutes after its crash: %q", n)
	}
	report(protocol.InstanceStatus{Name: "game-1", State: protocol.Crashed, Crash: old})
	if n := p.notices(); !strings.Contains(n, "game-1 crashed at") {
		t.Errorf("notices while game-1 stays crashed after an old crash: %q", n)
	}

	// A machine silent for a while gets a notice, and so does one never heard
	// from; the silent machine's last report counts no more.
	report(crashed)
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "spare"}, nil)
	time.Sleep(p.s.silent)
	n := p.notices()
	if !strings.Contains(n, "Machine main has been silent since") || !strings.Contains(n, "Machine spare has not been heard from since the panel started") || strings.Contains(n, "game-1") {
		t.Errorf("notices after a silence: %q", n)
	}
	report(running)
	if n := p.notices(); strings.Contains(n, "main") {
		t.Errorf("notices once main reports again: %q", n)
	}

	// An agent that reaches the panel over plain HTTP from a public address
	// gets a notice, until it comes over TLS, here through a proxy that says
	// so, or from a private address.
	from := func(addr string, headers ...string) string {
		t.Helper()
		req := httptest.NewRequest("POST", "/v1/agent/report", strings.NewReader(`{"instances":[{"name":"game-1","state":"running"}]}`))
		req.RemoteAddr = addr
		req.Header.Set("Authorization", "Bearer "+machine)
		for k := 0; k+1 < len(headers); k += 2 {
			req.Header.Set(headers[k], headers[k+1])
		}
		w := httptest.NewRecorder()
		if p.s.ServeHTTP(w, req); w.Code != http.StatusNoContent {
			t.Errorf("report from %s: status %d", addr, w.Code)
		}
		return p.notices()
	}
	if n := from("[::ffff:203.0.113.9]:4000"); !strings.Contains(n, "Machine main reaches the panel over plain HTTP from the public address 203.0.113.9") {
		t.Errorf("notices after a report over plain HTTP from a public address: %q", n)
	}
	for _, addr := range []string{"203.0.113.9:4000 https", "10.0.0.7:4000", "100.101.1.2:4000", "[fd00::7]:4000", "127.0.0.1:4000"} {
		addr, proto, _ := strings.Cut(addr, " ")
		if n := from(addr, "X-Forwarded-Proto", proto); strings.Contains(n, "plain HTTP") {
			t.Errorf("notices after a report from %s %s: %q", addr, proto, n)
		}
	}
}

// The bases' statuses show among the instances, a silent base shows as not
// responding, and events open notices that a recovered event or time clears.
func TestBaseStatus(t *testing.T) {
	p := newTestPanel(t)
	machine := p.setup()
	report := func(token string, events []protocol.Event, states ...protocol.InstanceStatus) {
		t.Helper()
		p.must(204, "POST", "/v1/agent/report", token, protocol.Report{Instances: states, Events: events}, nil)
	}
	instances := func() []instanceView {
		t.Helper()
		var list []instanceView
		p.must(200, "GET", "/v1/instances", p.admin, nil, &list)
		return list
	}

	// game-1's base reports; game-2's went silent.
	one := protocol.InstanceStatus{Name: "game-1", Gen: 1, State: protocol.Running,
		Base: &protocol.BaseStatus{Ready: true, Joinable: true, Players: 3, Phase: "waiting", Problems: []string{"no database"}}}
	two := protocol.InstanceStatus{Name: "game-2", Gen: 1, State: protocol.Running, Base: &protocol.BaseStatus{Ready: true, NotResponding: true}}
	report(machine, nil, one, two)
	if list := instances(); list[0].Base == nil || list[0].Base.Players != 3 || list[0].Base.Problems[0] != "no database" || list[1].Base == nil || !list[1].Base.NotResponding {
		t.Errorf("instances with base statuses: %+v", list)
	}
	if n := p.notices(); !strings.Contains(n, "game-2 is not responding") || strings.Contains(n, "game-1") {
		t.Errorf("notices with a silent base: %q", n)
	}

	// Without a base, an instance shows none of it.
	report(machine, nil, protocol.InstanceStatus{Name: "game-1", Gen: 1, State: protocol.Running})
	if list := instances(); list[0].Base != nil {
		t.Errorf("an instance without a base: %+v", list[0])
	}

	// A failed connection and a refused login open notices; an event naming
	// another machine's instance, and demand, do not.
	var other machineView
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "other"}, &other)
	now := time.Now().UTC()
	report(other.Token, []protocol.Event{{Instance: "game-1", Time: now, Kind: connFailed, Target: "game-9", Address: "10.0.0.9:30066", Reason: "forged"}})
	report(machine, []protocol.Event{
		{Instance: "game-1", Time: now, Kind: connFailed, Target: "game-2", Address: "127.0.0.1:30067", Reason: "connection refused"},
		{Instance: "game-1", Time: now, Kind: loginRefused, Target: "game-2", Reason: "Unable to verify player details"},
		{Instance: "game-1", Time: now.Add(-eventShown - time.Minute), Kind: loginRefused, Target: "game-3", Reason: "old"},
		{Instance: "game-1", Time: now, Kind: "demand", Target: "game", Players: 2},
	})
	n := p.notices()
	if !strings.Contains(n, "game-1 cannot connect to game-2 at 127.0.0.1:30067: connection refused") ||
		!strings.Contains(n, "game-2 refused a login through game-1: Unable to verify player details") ||
		strings.Contains(n, "forged") || strings.Contains(n, "old") || strings.Contains(n, "demand") {
		t.Errorf("notices after events: %q", n)
	}

	// A recovered event closes its own problem only.
	report(machine, []protocol.Event{{Instance: "game-1", Time: now, Kind: recovered, Of: connFailed, Target: "game-2"}})
	if n := p.notices(); strings.Contains(n, "cannot connect") || !strings.Contains(n, "refused a login") {
		t.Errorf("notices after the connection recovered: %q", n)
	}
}
