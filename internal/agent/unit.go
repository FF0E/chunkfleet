package agent

import (
	"context"
	"fmt"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// systemd mode: each instance runs as a transient systemd unit with its own
// user, limits and sandboxing (architecture, section 7). The agent drives
// systemd with systemd-run and systemctl, and reads each unit's cgroup to see
// whether it still runs and what it uses. Transient units vanish at a reboot,
// after which the agent starts its kept instances again from the saved
// desired state, as after any start.

// stateBase holds the instance folders, relative to /var/lib: each folder is
// its unit's state directory. Since the units run as dynamic users, systemd
// keeps the folders below /var/lib/private, which only root may enter, and
// puts a link to each at /var/lib/chunkfleet-agent/instances/<name>.
const stateBase = "chunkfleet-agent/instances"

// unitDescription carries the gen and the restart counter a unit started
// with, so an agent that restarts can adopt it with both.
const unitDescription = "Chunkfleet instance %s (gen %d, restart %d)"

// systemdMode reports whether the agent runs its instances as systemd units:
// when it runs as root on a machine that booted with systemd. Otherwise it
// runs them as its own child processes (plain mode), as its own user.
func systemdMode() bool {
	info, err := os.Stat("/run/systemd/system") // how systemd itself tells (sd_booted)
	return os.Geteuid() == 0 && err == nil && info.IsDir()
}

func unitName(instance string) string { return "chunkfleet-" + instance + ".service" }

// stateDir is an instance's folder in systemd mode.
func stateDir(instance string) string {
	return filepath.Join("/var/lib/private", filepath.FromSlash(stateBase), instance)
}

// removeStateLink removes the link systemd made to a deleted instance's folder.
func removeStateLink(instance string) {
	link := filepath.Join("/var/lib", filepath.FromSlash(stateBase), instance)
	if info, err := os.Lstat(link); err == nil && info.Mode()&fs.ModeSymlink != 0 {
		os.Remove(link)
	}
}

// roleWeights gives each role a CPU weight factor and an out of memory score.
// Velocity and the lobby, which every player passes through, get ten times a
// game's share of a busy CPU, and when the whole machine runs out of memory
// the kernel kills games first and them last (architecture, section 7).
func roleWeights(role string) (factor, oomScore int) {
	switch role {
	case "proxy", "lobby":
		return 10, -500
	case "mode":
		return 1, 500
	}
	return 1, 0 // service, and roles a newer panel may add
}

// unitProperties are the settings of an instance's unit: its own user, with
// one writable folder and the rest of the system read only, the shared JDK
// and cache included; no sight of other processes and no way to gain
// privileges; only its own port to listen on; its memory as a hard limit
// without swap; and a CPU weight and out of memory order from its role. The
// heap stays the start line's {{heap}}, below the limit by the blueprint's
// Java overhead.
func unitProperties(dir, base string, in protocol.Instance, bp protocol.Blueprint) []string {
	factor, oomScore := roleWeights(bp.Role)
	weight := in.CPUWeight
	if weight < 1 {
		weight = 100 // systemd's default, for a panel that sends none
	}
	return []string{
		"DynamicUser=yes",
		"StateDirectory=" + stateBase + "/" + in.Name,
		"StateDirectoryMode=0700",
		"WorkingDirectory=" + dir,
		// systemd mounts the folder noexec, so the native libraries Java
		// libraries unpack into the server's home, such as JNA's, would not
		// load. That guards nothing, since /tmp allows it anyway.
		"ExecPaths=" + dir,
		"EnvironmentFile=" + base + ".env",
		"StandardOutput=append:" + base + ".log",
		"StandardError=inherit",
		"ProtectSystem=strict",
		"ProtectHome=yes",
		"PrivateTmp=yes",
		"PrivateDevices=yes",
		"ProtectProc=invisible",
		"NoNewPrivileges=yes",
		"CapabilityBoundingSet=",
		"RestrictSUIDSGID=yes",
		"RestrictNamespaces=yes",
		"LockPersonality=yes",
		"ProtectKernelTunables=yes",
		"ProtectKernelModules=yes",
		"ProtectKernelLogs=yes",
		"ProtectControlGroups=yes",
		"SocketBindAllow=tcp:" + strconv.Itoa(in.Port),
		"SocketBindDeny=any",
		"MemoryMax=" + strconv.Itoa(in.Memory) + "M",
		"MemorySwapMax=0",
		"CPUWeight=" + strconv.Itoa(min(weight*factor, 10000)),
		"OOMScoreAdjust=" + strconv.Itoa(oomScore),
		// The agent decides when a stop takes too long. systemd steps in a
		// minute after it would have, when no agent is there, as at a
		// shutdown, and never at its default of 90 s.
		"TimeoutStopSec=" + strconv.Itoa(int((stopTimeout + time.Minute).Seconds())),
		// A Java server that stops on SIGTERM exits with 143.
		"SuccessExitStatus=143",
		// With the game database on this machine, a server starts once
		// MariaDB is up and stops before it goes down, so its plugins never
		// find it gone (seen at a shutdown in the test VM). Elsewhere this
		// does nothing.
		"After=mariadb.service",
	}
}

// startUnit starts the server as a transient unit. The folder goes back to
// root first, so that as the unit starts, systemd hands all of it, with the
// files the agent just wrote, to the unit's dynamic user. The environment goes
// in a file only root can read, since a unit's own settings are visible to
// every user.
func (i *instance) startUnit(ctx context.Context, args, env []string, exited chan<- string) (server, error) {
	w := i.want
	name := unitName(i.name)
	if err := freeUnit(name); err != nil {
		return nil, err
	}
	if err := os.Lchown(i.dir, 0, 0); err != nil {
		return nil, err
	}
	content, err := environmentFile(append([]string{"HOME=" + i.dir}, env...))
	if err != nil {
		return nil, err
	}
	if err := writeAtomic(i.base+".env", content); err != nil {
		return nil, err
	}
	// systemd-run would take a relative program, such as ./pumpkin, from
	// its own folder.
	if strings.Contains(args[0], "/") && !filepath.IsAbs(args[0]) {
		args[0] = filepath.Join(i.dir, args[0])
	}
	cmd := []string{"--unit=" + name, "--description=" + fmt.Sprintf(unitDescription, i.name, w.in.Gen, w.in.Restart),
		"--service-type=exec", "--quiet"}
	for _, p := range unitProperties(i.dir, i.base, w.in, w.bp) {
		cmd = append(cmd, "--property="+p)
	}
	cmd = append(cmd, "--")
	for _, a := range args {
		cmd = append(cmd, strings.ReplaceAll(a, "$", "$$")) // systemd would fill in $NAME from the environment
	}
	if out, err := exec.Command("systemd-run", cmd...).CombinedOutput(); err != nil {
		return nil, fmt.Errorf("systemd-run: %s", output(out, err))
	}
	st, err := show(name, "ControlGroup")
	if err != nil {
		return nil, err
	}
	u := &unit{name: name, cgroup: cgroupDir(st["ControlGroup"])}
	go u.wait(ctx, exited)
	return u, nil
}

// adopt takes over the instance's unit if it runs from before the agent
// started, so an agent that was killed, stopped or upgraded never starts a
// second copy beside it. The unit keeps the token in its environment file, so
// its base carries on. apply calls it under the agent's lock.
func (i *instance) adopt(ctx context.Context) {
	name := unitName(i.name)
	st, err := show(name, "ActiveState", "Description", "ControlGroup")
	if err != nil {
		i.log.Warn("cannot ask systemd about the instance's unit", "err", err)
		return
	}
	if ended(st["ActiveState"]) {
		return
	}
	var instance string
	var gen, restart int64
	if _, err := fmt.Sscanf(st["Description"], unitDescription, &instance, &gen, &restart); err != nil {
		restart = i.want.in.Restart // a unit the agent did not describe: no restart for it
	}
	u := &unit{name: name, cgroup: cgroupDir(st["ControlGroup"])}
	p := &process{srv: u, gen: gen, started: time.Now(), exited: make(chan string, 1)}
	if gen == i.want.in.Gen {
		p.want = i.want // what it started with, since nothing changed since
	}
	if st["ActiveState"] == "deactivating" {
		p.stopping, p.killAt = true, time.Now().Add(stopTimeout)
	}
	if token := envToken(i.base + ".env"); token != "" {
		i.link = newLink(token, i.want.bp.Role, liveSettings(p.want, i.want))
	}
	i.proc, i.restart, i.tried = p, restart, gen
	go u.wait(ctx, p.exited)
	i.log.Info("adopted the running unit", "unit", name, "gen", gen)
}

// unit is a server that runs as a transient systemd unit.
type unit struct {
	name   string // such as chunkfleet-smp-1.service
	cgroup string // its folder in /sys/fs/cgroup, or empty if unknown
}

func (u *unit) String() string { return u.name }

// terminate asks systemd to stop the unit, which sends SIGTERM to its
// processes and waits for them (TimeoutStopSec).
func (u *unit) terminate() error { return systemctl("stop", "--no-block", u.name) }

func (u *unit) kill() error { return systemctl("kill", "--signal=SIGKILL", u.name) }

// wait sends how the unit ended, once it has. It looks at the unit's cgroup
// every second, which costs a file read, and asks systemd only once the
// cgroup is empty or gone. A failed unit is then reset, so systemd forgets it
// and its name is free for the next start.
func (u *unit) wait(ctx context.Context, exited chan<- string) {
	tick := time.NewTicker(time.Second)
	defer tick.Stop()
	for {
		select {
		case <-ctx.Done():
			return // the agent stops, and the unit carries on
		case <-tick.C:
		}
		if u.populated() {
			continue
		}
		st, err := show(u.name, "ActiveState", "Result", "ExecMainCode", "ExecMainStatus")
		if err != nil || !ended(st["ActiveState"]) {
			continue
		}
		if st["ActiveState"] == "failed" {
			systemctl("reset-failed", u.name)
		}
		exited <- exitText(st)
		return
	}
}

// populated reports whether processes of the unit still run.
func (u *unit) populated() bool {
	if u.cgroup == "" {
		return false
	}
	data, err := os.ReadFile(filepath.Join(u.cgroup, "cgroup.events"))
	return err == nil && strings.Contains(string(data), "populated 1")
}

// usage reads the unit's CPU time and memory from its cgroup. The memory
// leaves out the file cache the kernel can drop at once, as docker stats
// does, since the cgroup also counts the world files its server read.
func (u *unit) usage() (time.Duration, int64, bool) {
	usec, ok1 := cgroupValue(filepath.Join(u.cgroup, "cpu.stat"), "usage_usec")
	inactive, ok2 := cgroupValue(filepath.Join(u.cgroup, "memory.stat"), "inactive_file")
	data, err := os.ReadFile(filepath.Join(u.cgroup, "memory.current"))
	current, perr := strconv.ParseInt(strings.TrimSpace(string(data)), 10, 64)
	if u.cgroup == "" || !ok1 || !ok2 || err != nil || perr != nil {
		return 0, 0, false
	}
	return time.Duration(usec) * time.Microsecond, max(current-inactive, 0), true
}

// cgroupValue reads the number of one "key value" line in a cgroup file.
func cgroupValue(path, key string) (int64, bool) {
	data, err := os.ReadFile(path)
	if err != nil {
		return 0, false
	}
	for _, line := range strings.Split(string(data), "\n") {
		if k, v, ok := strings.Cut(line, " "); ok && k == key {
			n, err := strconv.ParseInt(v, 10, 64)
			return n, err == nil
		}
	}
	return 0, false
}

// cgroupDir is the folder of a unit's ControlGroup property.
func cgroupDir(group string) string {
	if group == "" {
		return ""
	}
	return filepath.Join("/sys/fs/cgroup", group)
}

// freeUnit makes sure systemd knows no unit of that name before a start,
// since it refuses a transient unit whose name it still knows. A failed unit
// needs reset-failed, after which systemd forgets it within moments.
func freeUnit(name string) error {
	systemctl("reset-failed", name) // fails harmlessly when systemd does not know it
	for n := 0; ; n++ {
		st, err := show(name, "LoadState", "ActiveState")
		if err != nil {
			return err
		}
		switch {
		case st["LoadState"] == "not-found":
			return nil
		case !ended(st["ActiveState"]):
			return fmt.Errorf("%s runs already", name)
		case n == 50:
			return fmt.Errorf("systemd still knows the unit %s, so it cannot start again", name)
		}
		time.Sleep(100 * time.Millisecond)
	}
}

// ended reports whether a unit in this ActiveState runs no more.
func ended(state string) bool { return state == "inactive" || state == "failed" || state == "" }

// exitText says how a unit's server ended, in the words plain mode uses for a
// child process.
func exitText(st map[string]string) string {
	status, _ := strconv.Atoi(st["ExecMainStatus"])
	text := "exit status " + strconv.Itoa(status)
	switch st["ExecMainCode"] { // how the main process ended, as waitid tells it
	case "2": // CLD_KILLED
		text = "signal: " + syscall.Signal(status).String()
	case "3": // CLD_DUMPED
		text = "signal: " + syscall.Signal(status).String() + " (core dumped)"
	}
	if st["Result"] == "oom-kill" {
		text += " (out of memory)"
	}
	return text
}

// environmentFile writes NAME=value lines the way systemd reads them from an
// EnvironmentFile=: in double quotes, with \, ", ` and $ escaped. A line
// break cannot be passed that way, so it stops the start.
func environmentFile(env []string) ([]byte, error) {
	var b strings.Builder
	for _, kv := range env {
		name, value, _ := strings.Cut(kv, "=")
		if strings.ContainsAny(value, "\r\n") {
			return nil, fmt.Errorf("environment variable %s holds a line break, which systemd cannot pass on", name)
		}
		fmt.Fprintf(&b, "%s=\"%s\"\n", name, envEscaper.Replace(value))
	}
	return []byte(b.String()), nil
}

var envEscaper = strings.NewReplacer(`\`, `\\`, `"`, `\"`, "`", "\\`", `$`, `\$`)

// show reads properties of a unit from systemd.
func show(name string, props ...string) (map[string]string, error) {
	out, err := exec.Command("systemctl", "show", "--property="+strings.Join(props, ","), name).Output()
	if err != nil {
		return nil, fmt.Errorf("systemctl show %s: %w", name, err)
	}
	st := map[string]string{}
	for _, line := range strings.Split(string(out), "\n") {
		if k, v, ok := strings.Cut(line, "="); ok {
			st[k] = v
		}
	}
	return st, nil
}

func systemctl(args ...string) error {
	if out, err := exec.Command("systemctl", args...).CombinedOutput(); err != nil {
		return fmt.Errorf("systemctl %s: %s", args[0], output(out, err))
	}
	return nil
}

// output is what a command said when it failed, or its error if it said
// nothing.
func output(out []byte, err error) string {
	if s := strings.TrimSpace(string(out)); s != "" {
		return s
	}
	return err.Error()
}
