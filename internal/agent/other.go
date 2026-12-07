//go:build !linux

package agent

import (
	"os"
	"os/exec"
	"syscall"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// Outside Linux the agent serves development only, so it skips process groups
// and metrics.

func ownGroup(*exec.Cmd) {}

func terminate(p *os.Process) error { return p.Signal(syscall.SIGTERM) }

func kill(p *os.Process) error { return p.Kill() }

func processUsage(int) (time.Duration, int64, bool) { return 0, 0, false }

func machineMetrics(string) protocol.Metrics { return protocol.Metrics{} }

func totalMemory() int { return 0 }
