package panel

import (
	"net/http"
	"slices"
	"testing"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

func TestConsole(t *testing.T) {
	p := newTestPanel(t)
	p.s.hold = 200 * time.Millisecond
	p.s.logRenew = 400 * time.Millisecond
	machine := p.setup()
	gen := p.desired(machine).Gen
	asked := func() bool { // whether a log command for game-1 waits for the agent
		t.Helper()
		_, w, _ := p.watch(machine, gen)
		return len(w.Commands) == 1 && w.Commands[0].Op == "log" && w.Commands[0].Instance == "game-1"
	}
	post := func(token string, l protocol.Log) int {
		status, _ := p.call("POST", "/v1/agent/log", token, l)
		return status
	}
	lines := func(after string) logView {
		t.Helper()
		var v logView
		p.must(200, "GET", "/v1/instances/game-1/log?after="+after, p.admin, nil, &v)
		return v
	}

	// Asking for the lines asks the instance's agent for them.
	if v := lines(""); len(v.Lines) != 0 || v.Next != 0 {
		t.Errorf("the lines before any came: %+v", v)
	}
	if !asked() {
		t.Error("asking for the lines sent the agent no log command")
	}

	// The first lines of a watch replace what the caller shows, as they came;
	// then new lines add to it.
	if status := post(machine, protocol.Log{Instance: "game-1", First: true, Lines: []string{"\x1b[32mone\x1b[0m", "two"}}); status != 204 {
		t.Fatalf("posting lines: status %d", status)
	}
	if v := lines("0"); !v.Reset || !slices.Equal(v.Lines, []string{"\x1b[32mone\x1b[0m", "two"}) || v.Next != 2 {
		t.Errorf("the first lines: %+v", v)
	}
	post(machine, protocol.Log{Instance: "game-1", Lines: []string{"three"}})
	if v := lines("2"); v.Reset || !slices.Equal(v.Lines, []string{"three"}) || v.Next != 3 {
		t.Errorf("a new line: %+v", v)
	}
	if v := lines("3"); v.Reset || len(v.Lines) != 0 || v.Next != 3 {
		t.Errorf("no new lines: %+v", v)
	}

	// A caller that keeps asking renews the agent's watch now and then, not
	// at every question.
	if asked() {
		t.Error("a log command went out again before its renewal was due")
	}
	time.Sleep(p.s.logRenew)
	lines("3")
	if !asked() {
		t.Error("no log command renewed the watch")
	}

	// A new watch begins with the log's last lines again, which replace the
	// caller's instead of repeating them.
	post(machine, protocol.Log{Instance: "game-1", First: true, Lines: []string{"three", "four"}})
	if v := lines("3"); !v.Reset || !slices.Equal(v.Lines, []string{"three", "four"}) {
		t.Errorf("a new watch: %+v", v)
	}

	// The panel keeps the newest lines only, and only the instance's own
	// machine may send them.
	post(machine, protocol.Log{Instance: "game-1", Lines: make([]string, maxLogLines+10)})
	if v := lines("0"); len(v.Lines) != maxLogLines {
		t.Errorf("%d lines kept, want %d", len(v.Lines), maxLogLines)
	}
	var other machineView
	p.must(201, "POST", "/v1/machines", p.admin, map[string]any{"name": "other"}, &other)
	if status := post(other.Token, protocol.Log{Instance: "game-1", Lines: []string{"forged"}}); status != http.StatusNotFound {
		t.Errorf("lines from another machine: status %d, want 404", status)
	}

	// A console line is one line.
	for _, line := range []string{"", "say a\nop me"} {
		if status, _ := p.call("POST", "/v1/instances/game-1/commands", p.admin, map[string]string{"op": "console", "line": line}); status != http.StatusBadRequest {
			t.Errorf("the console line %q: status %d, want 400", line, status)
		}
	}
}
