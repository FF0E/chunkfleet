package agent

import (
	"fmt"
	"slices"
	"testing"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

func TestEnvironmentFile(t *testing.T) {
	got, err := environmentFile([]string{"HOME=/var/lib/x", `ODD=a "b" \c $HOME ` + "`d`", "EMPTY="})
	want := "HOME=\"/var/lib/x\"\nODD=\"a \\\"b\\\" \\\\c \\$HOME \\`d\\`\"\nEMPTY=\"\"\n"
	if err != nil || string(got) != want {
		t.Errorf("environmentFile = %q, %v; want %q", got, err, want)
	}
	if _, err := environmentFile([]string{"A=one\ntwo"}); err == nil {
		t.Error("a value with a line break was accepted")
	}
}

func TestExitText(t *testing.T) {
	for _, c := range []struct {
		st   map[string]string
		want string
	}{
		{map[string]string{"Result": "exit-code", "ExecMainCode": "1", "ExecMainStatus": "1"}, "exit status 1"},
		{map[string]string{"Result": "signal", "ExecMainCode": "2", "ExecMainStatus": "9"}, "signal: killed"},
		{map[string]string{"Result": "oom-kill", "ExecMainCode": "2", "ExecMainStatus": "9"}, "signal: killed (out of memory)"},
		{map[string]string{"Result": "core-dump", "ExecMainCode": "3", "ExecMainStatus": "6"}, "signal: aborted (core dumped)"},
		// A unit that ended cleanly is gone at once, and systemd answers with defaults.
		{map[string]string{"Result": "success", "ExecMainCode": "0", "ExecMainStatus": "0"}, "exit status 0"},
	} {
		if got := exitText(c.st); got != c.want {
			t.Errorf("exitText(%v) = %q, want %q", c.st, got, c.want)
		}
	}
}

// TestUnitDescription checks that an agent can read back the gen and restart
// counter it put in a unit's description, which adoption depends on.
func TestUnitDescription(t *testing.T) {
	var name string
	var gen, restart int64
	_, err := fmt.Sscanf(fmt.Sprintf(unitDescription, "bed-wars-12", 42, 7), unitDescription, &name, &gen, &restart)
	if err != nil || name != "bed-wars-12" || gen != 42 || restart != 7 {
		t.Errorf("read back %q, %d, %d, %v", name, gen, restart, err)
	}
}

func TestUnitWeights(t *testing.T) {
	for _, c := range []struct {
		role   string
		weight int
		want   []string
	}{
		{"proxy", 100, []string{"CPUWeight=1000", "OOMScoreAdjust=-500"}},
		{"lobby", 0, []string{"CPUWeight=1000", "OOMScoreAdjust=-500"}}, // a panel that sends no weight
		{"mode", 100, []string{"CPUWeight=100", "OOMScoreAdjust=500"}},
		{"proxy", 5000, []string{"CPUWeight=10000"}}, // systemd's highest
	} {
		props := unitProperties("/d", "/b", protocol.Instance{Name: "x-1", Port: 30066, Memory: 256, CPUWeight: c.weight}, protocol.Blueprint{Role: c.role})
		for _, p := range append(c.want, "MemoryMax=256M", "SocketBindAllow=tcp:30066") {
			if !slices.Contains(props, p) {
				t.Errorf("%s with weight %d: no %s in %q", c.role, c.weight, p, props)
			}
		}
	}
}
