package agent

import (
	"context"
	"fmt"
	"io"
	"log/slog"
	"os"
	"os/exec"
	"strconv"
	"strings"
	"time"
	"uuid"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// Timings and sizes of an instance's life.
const (
	// stopTimeout runs from asking a server to stop to killing it. It is
	// generous, since a server killed while it saves can lose its world, and
	// a slow machine, or the test VM's emulated CPU, saves slowly.
	stopTimeout   = 5 * time.Minute
	stableRun     = 10 * time.Minute // a run this long forgets the crashes before it
	maxCrashDelay = 5 * time.Minute
	tailLines     = 50       // log lines sent with a crash
	tailBytes     = 8 << 10  // read for them, so a report stays small
	maxLog        = 10 << 20 // a bigger log moves aside at the next start
)

// want is what the panel wants of one instance.
type want struct {
	in        protocol.Instance
	mod       protocol.Module
	hasModule bool // the desired state held the instance's module
	absent    bool // the panel no longer lists the instance
}

// action is the next step towards what the panel wants.
type action int

const (
	wait   action = iota // nothing to do until something changes
	start                // prepare the folder and start the process
	stop                 // ask the process to stop
	remove               // clear what a deleted instance leaves
	upload               // send the folder of an instance that moves to the panel
)

// have is what an instance knows of itself when it decides.
type have struct {
	running  bool      // a process runs, perhaps stopping
	stopping bool      // the process was asked to stop
	restart  int64     // the restart counter of the last start
	crashed  bool      // the last run or start went wrong, and nothing started it since
	failed   bool      // that was a start that failed, not a crash
	retryAt  time.Time // when a start after a crash or failure is due
	tried    int64     // the instance gen of the last start
	removed  bool      // a deleted instance's files are gone
	uploaded bool      // the folder of an instance that moves went to the panel
	uploadAt time.Time // when a try to send it after a failed one is due
}

// decide compares what the panel wants with what runs.
func decide(w want, h have, now time.Time) action {
	if h.stopping {
		return wait // until the process is gone
	}
	if w.in.Upload && !w.absent {
		// The instance moves to another machine: it stops here, and its
		// folder goes to the panel once, which then moves it.
		switch {
		case h.running:
			return stop
		case !h.uploaded && !now.Before(h.uploadAt):
			return upload
		}
		return wait
	}
	switch {
	case w.absent || w.in.Desired == protocol.Stopped:
		if h.running {
			return stop
		}
	case w.in.Desired == protocol.Deleted:
		if h.running {
			return stop
		}
		if !h.removed {
			return remove
		}
	case w.in.Desired == protocol.Running:
		if h.running {
			if w.in.Restart > h.restart {
				return stop // and start again once it is gone
			}
			return wait
		}
		// A restart from the admin skips any wait.
		if h.crashed && w.in.Restart <= h.restart {
			// The panel replaces a fresh instance that crashed, so only a
			// restart starts it here again.
			if !w.mod.Kept && !h.failed {
				return wait
			}
			// A change from the panel since the last start, such as a
			// missing setting saved, may cure it, so it skips the wait too.
			if now.Before(h.retryAt) && w.in.Gen <= h.tried {
				return wait
			}
		}
		return start
	}
	return wait
}

// crashDelay is the wait before the nth start in a row after a crash or a
// failed start: 1 s, doubling up to 5 minutes.
func crashDelay(n int) time.Duration {
	d := time.Second
	for ; n > 1 && d < maxCrashDelay; n-- {
		d *= 2
	}
	return min(d, maxCrashDelay)
}

// instance runs one instance in a goroutine of its own: it starts and stops
// the server as the panel wants, and starts a kept instance again after a
// crash. Its fields belong to that goroutine, except status, srv and link,
// which the agent's lock guards.
type instance struct {
	a    *Agent
	name string
	dir  string // the instance folder
	// base names the agent's own files of the instance: base+".log", the
	// server's output; base+".files", the files the agent placed; and in
	// systemd mode base+".env", its environment. In plain mode the folder
	// is base itself.
	base string
	log  *slog.Logger
	// wants holds the panel's newest wish. Only Agent.apply sends, under the
	// agent's lock, and a newer wish replaces one not yet taken.
	wants chan want
	cmds  chan protocol.Command
	poke  chan struct{} // the base posted a status, which may end a drain

	want     want
	proc     *process
	starting bool
	restart  int64  // the restart counter of the last start
	crashed  bool   // the last run or start went wrong, and nothing started it since
	err      string // why the last start failed
	retryAt  time.Time
	tried    int64 // the instance gen of the last start
	crashes  int   // in a row
	crash    *protocol.Crash
	removed  bool
	// A move: whether the folder went to the panel, why the last try
	// failed, when the next is due, and the failed tries in a row.
	uploaded  bool
	uploadErr string
	uploadAt  time.Time
	uploads   int

	status protocol.InstanceStatus // under the agent's lock
	srv    server                  // under the agent's lock; nil while nothing runs
	link   *link                   // under the agent's lock; the local API's side, nil while nothing runs
}

// process is a running server.
type process struct {
	srv server
	// gen is the instance gen the server runs as: the one it started with,
	// or a newer one that changed only settings it takes live.
	gen      int64
	want     want // what it started with; empty for a unit adopted after changes
	started  time.Time
	stopping bool
	// drainUntil is when a stop stops waiting for the players to leave;
	// zero once SIGTERM went, or when the server had no base to ask.
	drainUntil time.Time
	killAt     time.Time   // when a stopping server gets killed; zero once it was
	exited     chan string // how the server ended, such as "exit status 1"
}

// server is a running server as the agent reaches it: a child process in
// plain mode, a systemd unit in systemd mode (see unit.go). Console lines
// reach it through its base, in both modes (local.go).
type server interface {
	terminate() error // asks it to stop with SIGTERM, on which servers save and exit
	kill() error      // ends it at once with SIGKILL
	// usage is its CPU time and memory so far, for reports.
	usage() (cpu time.Duration, memory int64, ok bool)
	String() string // for the agent's log
}

func (i *instance) run(ctx context.Context) {
	defer i.a.wg.Done()
	for {
		i.step(ctx)
		var exited <-chan string
		if i.proc != nil {
			exited = i.proc.exited
		}
		var wake <-chan time.Time
		if at := i.deadline(); !at.IsZero() {
			wake = time.After(time.Until(at))
		}
		select {
		case w := <-i.wants:
			i.take(w)
		case c := <-i.cmds:
			i.command(c)
		case exit := <-exited:
			i.ended(exit)
		case <-i.poke:
		case <-wake:
		case <-ctx.Done():
			i.shutdown()
			return
		}
		if i.want.absent && i.proc == nil && i.leave() {
			return
		}
	}
}

// take keeps the panel's newest wish. A wish to forget the instance keeps the
// rest of the last one, so reports show its gen until it is gone. A running
// server's base gets the live settings at once, and when nothing else changed
// since the start, the server runs as the new gen without a restart.
func (i *instance) take(w want) {
	if w.absent {
		i.want.absent = true
		return
	}
	if !w.in.Upload { // a move that was called off, or none
		i.uploaded, i.uploadErr, i.uploadAt, i.uploads = false, "", time.Time{}, 0
	}
	i.want = w
	if p := i.proc; p != nil {
		if !restartNeeded(p.want, w) {
			p.gen = w.in.Gen
		}
		i.setSettings(liveSettings(p.want, w))
	}
}

// deadline is when the instance must act without news: to stop a server whose
// players take too long to leave, to kill one that takes too long to stop, or
// to start a kept one again after a crash.
func (i *instance) deadline() time.Time {
	if p := i.proc; p != nil {
		if !p.drainUntil.IsZero() {
			return p.drainUntil
		}
		return p.killAt
	}
	if i.want.in.Upload && !i.uploaded && time.Now().Before(i.uploadAt) {
		return i.uploadAt
	}
	if i.crashed && time.Now().Before(i.retryAt) {
		return i.retryAt
	}
	return time.Time{}
}

// step does what the difference between the panel's wish and the process
// calls for, then updates what reports say.
func (i *instance) step(ctx context.Context) {
	if p := i.proc; p != nil && !p.drainUntil.IsZero() {
		if gone := i.drained(); gone || !time.Now().Before(p.drainUntil) {
			if !gone {
				i.log.Warn("players are still on the server after the wait; stopping it anyway", "waited", drainTimeout)
			}
			i.terminate()
		}
	}
	if p := i.proc; p != nil && !p.killAt.IsZero() && !time.Now().Before(p.killAt) {
		i.log.Warn("instance did not stop in time; killing it", "waited", stopTimeout)
		p.srv.kill()
		p.killAt = time.Time{}
	}
	if i.want.absent || i.want.in.Desired != protocol.Running {
		i.crashed, i.err = false, "" // a stop ends a crash loop, so the next start comes at once
	}
	switch decide(i.want, i.current(), time.Now()) {
	case start:
		i.start(ctx)
	case stop:
		i.stop()
	case remove:
		i.remove()
	case upload:
		i.upload(ctx)
	}
	i.publish()
}

func (i *instance) current() have {
	h := have{restart: i.restart, crashed: i.crashed, failed: i.err != "", retryAt: i.retryAt, tried: i.tried, removed: i.removed,
		uploaded: i.uploaded, uploadAt: i.uploadAt}
	if i.proc != nil {
		h.running, h.stopping = true, i.proc.stopping
	}
	return h
}

func (i *instance) start(ctx context.Context) {
	i.starting = true
	i.tried = i.want.in.Gen
	i.publish()
	p, err := i.launch(ctx)
	i.starting = false
	if err != nil {
		if ctx.Err() != nil {
			return // the agent is stopping
		}
		i.crashes++
		i.crashed, i.err = true, err.Error()
		i.retryAt = time.Now().Add(crashDelay(i.crashes))
		i.log.Error("instance could not start", "err", err, "next try in", crashDelay(i.crashes))
		return
	}
	i.proc = p
	i.restart = i.want.in.Restart
	i.crashed, i.err, i.removed = false, "", false
	i.log.Info("instance started", "server", p.srv, "gen", p.gen)
}

// launch prepares the folder and starts the server, with its output in the
// instance's log.
func (i *instance) launch(ctx context.Context) (*process, error) {
	w := i.want
	if !w.hasModule {
		return nil, fmt.Errorf("the panel sent no module %s", w.in.Module)
	}
	vals, err := values(w.in, w.mod)
	if err != nil {
		return nil, err
	}
	if usesJava(w.mod) {
		if vals["java"], err = i.a.cache.jdk(ctx, w.in.Settings["jdk-url"], w.in.Settings["jdk-sha256"]); err != nil {
			return nil, err
		}
	}
	args, err := commandLine(w.mod.Start, vals)
	if err != nil {
		return nil, err
	}
	env, err := environment(w.mod.Env, vals)
	if err != nil {
		return nil, err
	}
	// The local API's address and the server's own token, after the
	// module's variables, so they win over any of the same name.
	token := uuid.NewV4().String()
	env = append(env, "AGENT_URL="+i.a.localURL, "AGENT_TOKEN="+token)
	if err := i.unpack(ctx, w.in.Archive); err != nil {
		return nil, err
	}
	if err := install(ctx, i.a.cache, i.dir, i.base+".files", w.mod, vals); err != nil {
		return nil, err
	}
	if err := ctx.Err(); err != nil {
		return nil, err // no new server while the agent stops
	}
	logPath := i.base + ".log"
	if err := rotateLog(logPath); err != nil {
		return nil, err
	}
	// The module's start line rather than the filled one, which may hold secrets.
	note(logPath, "starting gen %d: %s", w.in.Gen, w.mod.Start)
	p := &process{gen: w.in.Gen, want: w, started: time.Now(), exited: make(chan string, 1)}
	i.attach(token, w.mod.Role, w.in.Settings) // before the start, so the base's first request finds its token
	if i.a.systemd {
		p.srv, err = i.startUnit(ctx, args, env, p.exited)
	} else {
		p.srv, err = i.startChild(args, env, p.exited)
	}
	if err != nil {
		i.detach()
		note(logPath, "could not start: %v", err)
		return nil, err
	}
	return p, nil
}

// startChild starts the server as a child process in its folder (plain
// mode), with its output in the log. Its input is empty, as a unit's is:
// console lines reach it through its base.
func (i *instance) startChild(args, env []string, exited chan<- string) (server, error) {
	logf, err := os.OpenFile(i.base+".log", os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		return nil, err
	}
	defer logf.Close() // the server holds its own copy once started
	cmd := exec.Command(args[0], args[1:]...)
	cmd.Dir = i.dir
	cmd.Env = append(os.Environ(), env...)
	cmd.Stdout, cmd.Stderr = logf, logf
	ownGroup(cmd)
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	go func() {
		exit := "exit status 0"
		if err := cmd.Wait(); err != nil {
			exit = err.Error()
		}
		exited <- exit
	}()
	return &child{cmd: cmd}, nil
}

// child is a server that runs as the agent's child process (plain mode).
type child struct{ cmd *exec.Cmd }

func (c *child) String() string   { return "process " + strconv.Itoa(c.cmd.Process.Pid) }
func (c *child) terminate() error { return terminate(c.cmd.Process) }
func (c *child) kill() error      { return kill(c.cmd.Process) }

func (c *child) usage() (time.Duration, int64, bool) { return processUsage(c.cmd.Process.Pid) }

// ended handles the end of the server: a stop the agent asked for, or a crash.
func (i *instance) ended(exit string) {
	p := i.proc
	i.proc = nil
	i.detach()
	logPath := i.base + ".log"
	tail := lastLines(logPath, tailLines) // before the agent's own line below
	note(logPath, "ended with %s", exit)
	if p.stopping {
		i.log.Info("instance stopped", "exit", exit)
		return
	}
	if time.Since(p.started) >= stableRun {
		i.crashes = 0
	}
	i.crashes++
	i.crashed = true
	i.retryAt = time.Now().Add(crashDelay(i.crashes))
	i.crash = &protocol.Crash{Time: time.Now().UTC(), Exit: exit, Count: i.crashes, Log: tail}
	if i.want.mod.Kept {
		i.log.Warn("instance crashed; it starts again after a wait", "exit", exit, "wait", crashDelay(i.crashes))
	} else {
		i.log.Warn("instance crashed", "exit", exit)
	}
}

// stop begins a stop the panel wants. A server with a base first hears
// through its watch that it should move its players out, and step sends
// SIGTERM once they are gone or drainTimeout has passed; one without a base
// gets SIGTERM at once.
func (i *instance) stop() {
	p := i.proc
	p.stopping = true
	if i.askDrain() && !i.drained() {
		p.drainUntil = time.Now().Add(drainTimeout)
		i.log.Info("asking the server's base to move its players out before it stops", "wait at most", drainTimeout)
		return
	}
	i.terminate()
}

// terminate asks the server to stop with SIGTERM, on which servers save and
// exit. step kills it once stopTimeout has passed.
func (i *instance) terminate() {
	p := i.proc
	p.stopping, p.drainUntil = true, time.Time{}
	p.killAt = time.Now().Add(stopTimeout)
	if err := p.srv.terminate(); err != nil {
		i.log.Warn("cannot ask the server to stop; killing it", "err", err)
		p.srv.kill() // a system without SIGTERM, such as Windows
	}
	i.log.Info("stopping instance")
}

// shutdown runs when the agent stops. A plain mode server is the agent's
// child, so it stops with the agent, without a drain, since every server
// goes; a unit keeps running, and the next agent adopts it.
func (i *instance) shutdown() {
	p := i.proc
	if p == nil || i.a.systemd {
		return
	}
	if !p.stopping || !p.drainUntil.IsZero() {
		i.terminate()
	}
	select {
	case exit := <-p.exited:
		i.ended(exit)
		return
	case <-time.After(time.Until(p.killAt)):
	}
	i.log.Warn("instance did not stop in time; killing it", "waited", stopTimeout)
	p.srv.kill()
	i.ended(<-p.exited)
}

// command runs a one time command from the panel. A console line goes to the
// server's base, never to a shell.
func (i *instance) command(c protocol.Command) {
	p := i.proc
	if p == nil {
		i.log.Warn("command for an instance that does not run, dropped", "op", c.Op)
		return
	}
	switch c.Op {
	case "console":
		i.queueConsole(c)
	case "kill":
		i.log.Info("killing instance on the admin's command")
		p.srv.kill()
	default:
		i.log.Warn("unknown command, dropped", "op", c.Op)
	}
}

// upload sends the folder of an instance that moves to the panel, which then
// takes the instance off this machine. A failed try comes again after a wait
// that grows as a failed start's does.
func (i *instance) upload(ctx context.Context) {
	i.publish() // the state says moving
	if err := i.sendFolder(ctx); err != nil {
		if ctx.Err() != nil {
			return // the agent is stopping
		}
		i.uploads++
		i.uploadErr = "cannot send the folder to the panel: " + err.Error()
		i.uploadAt = time.Now().Add(crashDelay(i.uploads))
		i.log.Error("cannot send the folder of the instance that moves to the panel", "err", err, "next try in", crashDelay(i.uploads))
		return
	}
	i.uploaded, i.uploadErr, i.uploads = true, "", 0
	i.log.Info("sent the folder to the panel, which moves the instance to another machine; the folder stays here", "folder", i.dir)
	note(i.base+".log", "sent the folder to the panel, which moves the instance to another machine")
}

// remove clears what a deleted instance leaves. A fresh instance's folder is a
// throwaway copy and goes with its log; a kept instance's folder stays, since
// it may hold a world that exists nowhere else.
func (i *instance) remove() {
	if i.want.mod.Kept {
		if _, err := os.Stat(i.dir); err == nil {
			i.log.Info("instance deleted; its folder stays", "folder", i.dir)
		}
	} else {
		for _, p := range []string{i.dir, i.base + ".files", i.base + ".log", i.base + ".log.1", i.base + ".env"} {
			if err := os.RemoveAll(p); err != nil {
				i.log.Warn("cannot remove what a deleted instance left", "err", err)
			}
		}
		if i.a.systemd {
			removeStateLink(i.name)
		}
	}
	i.removed = true
}

// publish updates what reports say about the instance, and asks for a report
// when that changed.
func (i *instance) publish() {
	st, srv := i.report()
	a := i.a
	a.mu.Lock()
	changed := st != i.status
	i.status, i.srv = st, srv
	a.mu.Unlock()
	if changed {
		a.reportSoon()
	}
}

// report is what reports say about the instance now, and the server whose
// use of the machine they show.
func (i *instance) report() (protocol.InstanceStatus, server) {
	st := protocol.InstanceStatus{Name: i.name, Gen: i.want.in.Gen, State: i.state(), Error: i.err, Crash: i.crash}
	if st.State == protocol.Moving {
		st.Error = i.uploadErr
	}
	var srv server
	if p := i.proc; p != nil {
		srv = p.srv
		if !p.stopping {
			st.Gen = p.gen
		}
	}
	return st, srv
}

func (i *instance) state() string {
	switch {
	case i.proc != nil && i.proc.stopping:
		return protocol.Stopping
	case i.proc != nil:
		return protocol.Running
	case i.starting:
		return protocol.Starting
	case i.want.in.Upload && !i.want.absent:
		return protocol.Moving
	case i.removed:
		return protocol.Deleted
	case i.crashed && i.err != "":
		return protocol.Failed
	case i.crashed:
		return protocol.Crashed
	}
	return protocol.Stopped
}

// leave takes the instance off the agent's list once the panel no longer lists
// it and nothing runs, unless a newer wish came meanwhile.
func (i *instance) leave() bool {
	a := i.a
	a.mu.Lock()
	select {
	case w := <-i.wants:
		a.mu.Unlock()
		i.take(w)
		return false
	default:
	}
	delete(a.insts, i.name)
	a.mu.Unlock()
	a.reportSoon()
	return true
}

// rotateLog moves an instance's log above 10 MB to <name>.log.1 before a
// start, replacing the one there, so logs stay bounded.
func rotateLog(path string) error {
	if info, err := os.Stat(path); err == nil && info.Size() > maxLog {
		return os.Rename(path, path+".1")
	}
	return nil
}

// note adds one of the agent's own lines to an instance's log.
func note(path, format string, args ...any) {
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		return
	}
	defer f.Close()
	fmt.Fprintf(f, "%s chunkfleet-agent: %s\n", stamp(), fmt.Sprintf(format, args...))
}

// lastLines returns up to n last lines of a file, from its last 8 KB, so a
// crash report stays small.
func lastLines(path string, n int) []string {
	f, err := os.Open(path)
	if err != nil {
		return nil
	}
	defer f.Close()
	size, err := f.Seek(0, io.SeekEnd)
	if err != nil || size == 0 {
		return nil
	}
	from := max(size-tailBytes, 0)
	buf := make([]byte, size-from)
	if _, err := f.ReadAt(buf, from); err != nil && err != io.EOF {
		return nil
	}
	lines := strings.Split(strings.TrimRight(string(buf), "\n"), "\n")
	if from > 0 && len(lines) > 1 {
		lines = lines[1:] // the first line is cut off
	}
	return lines[max(len(lines)-n, 0):]
}

func stamp() string { return time.Now().Format(time.DateTime) }
