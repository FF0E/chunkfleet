//go:build linux

package agent

import (
	"bytes"
	"fmt"
	"os"
	"os/exec"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// ownGroup gives the server a process group of its own, so a Ctrl+C meant for
// the agent does not reach it, and a stop reaches every process it started.
// The server gets SIGTERM when the agent dies, because a restarted agent would
// otherwise start a second copy beside it.
func ownGroup(cmd *exec.Cmd) {
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true, Pdeathsig: syscall.SIGTERM}
}

func terminate(p *os.Process) error { return syscall.Kill(-p.Pid, syscall.SIGTERM) }

func kill(p *os.Process) error { return syscall.Kill(-p.Pid, syscall.SIGKILL) }

// clockTicks is the unit of CPU times in /proc: USER_HZ, which is 100 on
// every Linux the agent is built for.
const clockTicks = 100

// processUsage reads a process's CPU time and its resident memory in bytes.
func processUsage(pid int) (cpu time.Duration, rss int64, ok bool) {
	data, err := os.ReadFile(fmt.Sprintf("/proc/%d/stat", pid))
	if err != nil {
		return 0, 0, false
	}
	// The command name, in parentheses, may hold spaces, so the fields are
	// counted from after it, starting at the third.
	end := bytes.LastIndexByte(data, ')')
	if end < 0 {
		return 0, 0, false
	}
	f := strings.Fields(string(data[end+1:]))
	if len(f) < 22 {
		return 0, 0, false
	}
	utime, _ := strconv.ParseUint(f[11], 10, 64)
	stime, _ := strconv.ParseUint(f[12], 10, 64)
	pages, _ := strconv.ParseInt(f[21], 10, 64)
	return time.Duration(utime+stime) * time.Second / clockTicks, pages * int64(os.Getpagesize()), true
}

// machineMetrics reads the machine's load, its free memory, and the free space
// in the agent's data folder.
func machineMetrics(dir string) protocol.Metrics {
	var m protocol.Metrics
	if data, err := os.ReadFile("/proc/loadavg"); err == nil {
		if f := strings.Fields(string(data)); len(f) > 0 {
			m.Load, _ = strconv.ParseFloat(f[0], 64)
		}
	}
	m.MemoryFree = meminfo("MemAvailable")
	var st syscall.Statfs_t
	if syscall.Statfs(dir, &st) == nil {
		m.DiskFree = int(st.Bavail * uint64(st.Bsize) >> 20)
	}
	return m
}

func totalMemory() int { return meminfo("MemTotal") }

// meminfo reads one value of /proc/meminfo, in MB.
func meminfo(key string) int {
	data, err := os.ReadFile("/proc/meminfo")
	if err != nil {
		return 0
	}
	for _, line := range strings.Split(string(data), "\n") {
		if name, value, ok := strings.Cut(line, ":"); ok && name == key {
			kb, _ := strconv.Atoi(strings.TrimSuffix(strings.TrimSpace(value), " kB"))
			return kb >> 10
		}
	}
	return 0
}
