// Package agent is the Chunkfleet agent: it runs one machine's instances as the
// panel wants them, and reports on them (architecture, sections 5.1 and 7).
// In systemd mode each instance is a systemd unit with its own user, limits
// and sandboxing (unit.go); in plain mode, for development and machines
// without systemd, it is the agent's own child process.
package agent

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"log/slog"
	"math"
	"math/rand/v2"
	"net"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"runtime"
	"runtime/debug"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// Timings of the agent's talk with the panel (architecture, section 5.1).
const (
	watchTimeout  = 60 * time.Second // above the panel's hold of about 25 s, and within the 60 s nginx allows
	reportTimeout = 10 * time.Second
	reportEvery   = 10 * time.Second
	maxRetry      = 60 * time.Second
)

// nameRe is the panel's rule for names. An instance's name becomes a folder
// name, so the agent checks it too.
var nameRe = regexp.MustCompile(`^[a-z][a-z0-9]*(-[a-z0-9]+)*$`)

// Version is the agent's build, as its reports show it on the Machines
// page: the release, which the program sets for a release build, or else the
// git commit Go stamps into it, with "+dirty" for changes not yet committed.
// Go leaves the module version at "(devel)", since the module sits in a
// folder of the repository.
var Version = func() string {
	info, ok := debug.ReadBuildInfo()
	if !ok {
		return "unknown"
	}
	v, dirty := info.Main.Version, ""
	for _, s := range info.Settings {
		switch {
		case s.Key == "vcs.revision":
			v = s.Value[:min(12, len(s.Value))]
		case s.Key == "vcs.modified" && s.Value == "true":
			dirty = "+dirty"
		}
	}
	return v + dirty
}()

// Agent runs one machine's instances.
type Agent struct {
	cfg     Config
	log     *slog.Logger
	client  *http.Client
	cache   *cache
	systemd bool // systemd mode, rather than plain mode

	mu      sync.Mutex
	insts   map[string]*instance // by name
	watches map[string]time.Time // when each instance's log watch ends, by name
	events  []protocol.Event     // from the bases, waiting for the panel
	dropped int64                // events dropped so far, the oldest first
	views   protocol.Views       // the last the panel sent, which the bases of the proxy and the lobby read
	wg      sync.WaitGroup       // the instances, the log watches and the report loop

	localURL string // the local API's address, which servers get as AGENT_URL

	changed   chan struct{} // an instance changed, so a report is due
	reachable chan struct{} // a report got through after failing, so the watch need not wait out its retry
}

// Run runs the agent until ctx ends. In plain mode it then stops every
// instance, since those live only as long as their agent; in systemd mode
// the units carry on, and the next agent adopts them.
func Run(ctx context.Context, cfg Config, log *slog.Logger) error {
	return newAgent(cfg, log).run(ctx, cfg.LocalAPI)
}

// run is Run with the local API on listen, which tests choose.
func (a *Agent) run(ctx context.Context, listen string) error {
	cfg, log := a.cfg, a.log
	log.Info("agent starting", "panel", cfg.Panel, "data", cfg.Data, "mode", a.mode())
	// The data folder holds secrets, in the saved desired state and in
	// instances/, which only the agent's user may read. Others may pass
	// through it to the cache, which holds nothing secret, so servers that
	// run as their own users can read the JDK and the downloads there.
	for _, d := range []struct {
		path string
		mode fs.FileMode
	}{{cfg.Data, 0o711}, {a.cache.dir, 0o711}, {filepath.Join(cfg.Data, "instances"), 0o700}} {
		if err := os.MkdirAll(d.path, d.mode); err != nil {
			return err
		}
		if err := os.Chmod(d.path, d.mode); err != nil {
			return err
		}
	}
	if a.systemd {
		// systemd keeps the folders of units with dynamic users below this
		// folder, which only root may enter (unit.go).
		if err := os.MkdirAll("/var/lib/private", 0o700); err != nil {
			return err
		}
		for dir := filepath.Dir(cfg.Data); dir != filepath.Dir(dir); dir = filepath.Dir(dir) {
			if info, err := os.Stat(dir); err == nil && info.Mode()&0o001 == 0 {
				log.Warn("servers cannot reach the JDK and the files in the cache, since this folder lets no other user pass: allow it (chmod o+x) or use the default data folder", "folder", dir)
			}
		}
	}
	a.cache.clearParts()
	ln, err := a.listenLocal(listen)
	if err != nil {
		return err
	}
	// The saved views first, so a proxy or lobby that starts while the panel
	// is away gets its view with its first watch, before it takes players.
	var views protocol.Views
	if _, err := loadSaved(a.viewsPath(), &views); err != nil {
		log.Warn("cannot read the saved views; waiting for the panel", "err", err)
	}
	a.views = views
	var d protocol.Desired
	if ok, err := loadSaved(a.desiredPath(), &d); err != nil {
		log.Warn("cannot read the saved desired state; waiting for the panel", "err", err)
	} else if ok {
		log.Info("starting from the saved desired state until the panel answers", "instances", len(d.Instances))
		a.apply(ctx, &d, true)
	}
	a.serveLocal(ctx, ln)
	a.wg.Add(1)
	go a.reportLoop(ctx)
	a.watchLoop(ctx)
	a.wg.Wait()
	return nil
}

func newAgent(cfg Config, log *slog.Logger) *Agent {
	client := &http.Client{}
	return &Agent{
		cfg:       cfg,
		log:       log,
		client:    client,
		cache:     &cache{dir: filepath.Join(cfg.Data, "cache"), client: client, panel: cfg.Panel, token: cfg.Token},
		systemd:   systemdMode(),
		insts:     map[string]*instance{},
		watches:   map[string]time.Time{},
		changed:   make(chan struct{}, 1),
		reachable: make(chan struct{}, 1),
	}
}

func (a *Agent) desiredPath() string { return filepath.Join(a.cfg.Data, "desired.json") }
func (a *Agent) viewsPath() string   { return filepath.Join(a.cfg.Data, "views.json") }

// loadSaved reads into v what the agent saved last at path, and reports
// whether there was anything.
func loadSaved(path string, v any) (bool, error) {
	data, err := os.ReadFile(path)
	if errors.Is(err, fs.ErrNotExist) {
		return false, nil
	} else if err != nil {
		return false, err
	}
	return true, json.Unmarshal(data, v)
}

// save writes v at path, for loadSaved after a restart.
func (a *Agent) save(path string, v any) {
	data, err := json.Marshal(v)
	if err == nil {
		err = writeAtomic(path, data)
	}
	if err != nil {
		a.log.Error("cannot save what the panel sent", "file", path, "err", err)
	}
}

// apply makes the instances follow a complete desired state: a new instance
// gets a goroutine, the others hear what the panel wants now, and one the
// panel no longer lists stops and is forgotten, its files left in place.
// saved marks the desired state the agent saved before it restarted, from
// which a fresh instance that no longer runs never starts again.
func (a *Agent) apply(ctx context.Context, d *protocol.Desired, saved bool) {
	a.mu.Lock()
	defer a.mu.Unlock()
	listed := map[string]bool{}
	for _, in := range d.Instances {
		if !nameRe.MatchString(in.Name) {
			a.log.Error("instance name unfit for a folder, skipped", "instance", in.Name)
			continue
		}
		listed[in.Name] = true
		mod, ok := d.Modules[in.Module]
		w := want{in: in, mod: mod, hasModule: ok}
		if i := a.insts[in.Name]; i != nil {
			i.send(w)
			continue
		}
		i := &instance{
			a:     a,
			name:  in.Name,
			base:  filepath.Join(a.cfg.Data, "instances", in.Name),
			log:   a.log.With("instance", in.Name),
			wants: make(chan want, 1),
			cmds:  make(chan protocol.Command, 16),
			poke:  make(chan struct{}, 1),
			want:  w,
		}
		i.dir = i.base
		if a.systemd {
			i.dir = stateDir(in.Name)
			i.adopt(ctx)
		}
		if saved && ok && !mod.Kept && i.proc == nil && in.Desired == protocol.Running {
			// Its round went with the restart of the agent or the machine, so
			// it counts as crashed, which only a restart from the panel
			// starts again; the panel replaces it instead (section 5.4).
			i.crashed, i.restart, i.crashes = true, in.Restart, 1
			i.crash = &protocol.Crash{Time: time.Now().UTC(), Exit: "lost when the agent restarted", Count: 1}
			i.log.Info("a fresh instance does not start again after a restart of the agent; the panel replaces it")
		}
		i.status, i.srv = i.report()
		a.insts[in.Name] = i
		a.wg.Add(1)
		go i.run(ctx)
	}
	for name, i := range a.insts {
		if !listed[name] {
			i.send(want{absent: true})
		}
	}
}

// send hands the instance the panel's newest wish, replacing one not yet
// taken. Only apply calls it, under the agent's lock, so there is always room.
func (i *instance) send(w want) {
	select {
	case <-i.wants:
	default:
	}
	i.wants <- w
}

// command passes a one time command to its instance, or starts a log watch.
func (a *Agent) command(ctx context.Context, c protocol.Command) {
	a.mu.Lock()
	i := a.insts[c.Instance]
	a.mu.Unlock()
	if i == nil {
		a.log.Warn("command for an instance this machine does not have, dropped", "instance", c.Instance, "op", c.Op)
		return
	}
	if c.Op == "log" {
		a.watchLog(ctx, c.Instance)
		return
	}
	select {
	case i.cmds <- c:
	default:
		i.log.Warn("too many commands waiting, dropped", "op", c.Op)
	}
}

// reportSoon asks the report loop for a report.
func (a *Agent) reportSoon() {
	select {
	case a.changed <- struct{}{}:
	default:
	}
}

// watchLoop asks the panel what this machine should run, again and again. The
// panel holds each request until there is news or about 25 s pass. The
// agent saves each desired state and the views, so after a restart it can
// start its instances and give them their views before the panel answers.
func (a *Agent) watchLoop(ctx context.Context) {
	var gen int64 // 0 asks for the complete state, which the first answer after a start is anyway
	a.mu.Lock()
	views := a.views.Version
	a.mu.Unlock()
	fails, refused := 0, false
	for ctx.Err() == nil {
		w, err := a.watch(ctx, gen, views)
		if err != nil {
			if ctx.Err() != nil {
				return
			}
			fails++
			switch {
			case errors.Is(err, errRefused) && !refused:
				// The admin removed the machine, which revoked its token
				// (architecture, section 8): its servers stop and keep
				// their folders, also after a restart of the agent, which
				// keeps asking in case the panel takes the token again.
				refused, gen = true, 0
				a.log.Warn("the panel refuses this machine's token, as after the machine was removed; stopping every server, whose folders stay", "err", err)
				none := &protocol.Desired{Instances: []protocol.Instance{}, Modules: map[string]protocol.Module{}}
				a.save(a.desiredPath(), none)
				a.apply(ctx, none, false)
			case fails == 1:
				a.log.Warn("cannot get the desired state from the panel; the instances carry on, and the agent keeps trying", "err", err)
			}
			select {
			case <-time.After(retryWait(fails)):
			case <-a.reachable:
			case <-ctx.Done():
			}
			continue
		}
		if fails > 0 {
			a.log.Info("the panel answers again")
			fails, refused = 0, false
			a.reportSoon() // a panel that restarted has lost the last report
		}
		// The views first, so a server the desired state starts finds its own.
		if w.Views != nil {
			views = w.Views.Version
			a.save(a.viewsPath(), w.Views)
			a.setViews(*w.Views)
		}
		if w.Desired != nil {
			gen = w.Desired.Gen
			a.save(a.desiredPath(), w.Desired)
			a.apply(ctx, w.Desired, false)
		}
		for _, c := range w.Commands {
			a.command(ctx, c)
		}
	}
}

// watch sends one GET /v1/agent/watch, with the gen of the desired state and
// the version of the views the agent has. An empty answer means nothing
// changed.
func (a *Agent) watch(ctx context.Context, gen int64, views string) (protocol.Watch, error) {
	var w protocol.Watch
	ctx, cancel := context.WithTimeout(ctx, watchTimeout)
	defer cancel()
	resp, err := a.call(ctx, http.MethodGet, fmt.Sprintf("/v1/agent/watch?gen=%d&views=%s", gen, url.QueryEscape(views)), nil)
	if err != nil {
		return w, err
	}
	defer resp.Body.Close()
	switch resp.StatusCode {
	case http.StatusNoContent:
		return w, nil
	case http.StatusOK:
		return w, json.NewDecoder(resp.Body).Decode(&w)
	case http.StatusUnauthorized:
		return w, fmt.Errorf("%w: %w", errRefused, answerError(resp))
	}
	return w, answerError(resp)
}

// errRefused marks the panel's refusal of the machine token.
var errRefused = errors.New("the panel refused the machine token")

// retryWait is the wait before the nth retry in a row to reach the panel: a
// random time between half and all of a span that doubles from 1 s up to
// 60 s, so agents that lost the panel together do not all return at once.
func retryWait(n int) time.Duration {
	d := time.Second
	for ; n > 1 && d < maxRetry; n-- {
		d *= 2
	}
	d = min(d, maxRetry)
	return d/2 + rand.N(d/2+1)
}

// reportLoop sends complete reports: at once, after every change but at most
// once a second, and every 10 s with fresh metrics.
func (a *Agent) reportLoop(ctx context.Context) {
	defer a.wg.Done()
	tick := time.NewTicker(reportEvery)
	defer tick.Stop()
	usage := map[string]sample{}
	failing := false
	for {
		sent := time.Now()
		err := a.report(ctx, usage)
		switch {
		case err != nil && ctx.Err() == nil && !failing:
			a.log.Warn("cannot report to the panel; the agent keeps trying", "err", err)
			failing = true
		case err == nil && failing:
			failing = false
			select {
			case a.reachable <- struct{}{}:
			default:
			}
		}
		select {
		case <-ctx.Done():
			return
		case <-tick.C:
		case <-a.changed:
			select { // the rest of the second gathers more changes into this report
			case <-time.After(time.Until(sent.Add(time.Second))):
			case <-ctx.Done():
				return
			}
		}
	}
}

// report sends one complete report, with the events that wait. Events stay
// until a report with them gets through.
func (a *Agent) report(ctx context.Context, usage map[string]sample) error {
	select { // this report carries every change so far
	case <-a.changed:
	default:
	}
	rep := a.snapshot(usage)
	a.mu.Lock()
	rep.Events = slices.Clone(a.events)
	dropped := a.dropped
	a.mu.Unlock()
	body, err := json.Marshal(rep)
	if err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(ctx, reportTimeout)
	defer cancel()
	resp, err := a.call(ctx, http.MethodPost, "/v1/agent/report", body)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusNoContent {
		return answerError(resp)
	}
	a.mu.Lock()
	// Events dropped meanwhile were the oldest, so the sent ones that remain
	// lead the list.
	if n := len(rep.Events) - int(a.dropped-dropped); n > 0 {
		a.events = a.events[n:]
	}
	a.mu.Unlock()
	return nil
}

func (a *Agent) mode() string {
	if a.systemd {
		return "systemd"
	}
	return "plain"
}

// sample is a server's CPU time at one report, for its CPU use until the next.
type sample struct {
	srv server
	cpu time.Duration
	at  time.Time
}

// snapshot builds a complete report: the machine, and every instance with
// what its server uses. usage keeps each server's CPU time between reports.
func (a *Agent) snapshot(usage map[string]sample) protocol.Report {
	a.mu.Lock()
	list := make([]protocol.InstanceStatus, 0, len(a.insts))
	srvs := make(map[string]server, len(a.insts))
	for _, i := range a.insts {
		st := i.status
		if l := i.link; l != nil && l.status != nil {
			b := *l.status
			b.NotResponding = time.Since(l.statusAt) >= silence
			st.Base = &b
		}
		list = append(list, st)
		srvs[i.name] = i.srv
	}
	a.mu.Unlock()
	slices.SortFunc(list, func(x, y protocol.InstanceStatus) int { return strings.Compare(x.Name, y.Name) })
	now := time.Now()
	for k := range list {
		st := &list[k]
		srv := srvs[st.Name]
		if srv == nil {
			delete(usage, st.Name)
			continue
		}
		cpu, memory, ok := srv.usage()
		if !ok {
			delete(usage, st.Name)
			continue
		}
		st.MemoryUsed = int(memory >> 20)
		if s, ok := usage[st.Name]; ok && s.srv == srv && now.After(s.at) {
			st.CPU = math.Round(float64(cpu-s.cpu)/float64(now.Sub(s.at))*1000) / 10
		}
		usage[st.Name] = sample{srv, cpu, now}
	}
	for name := range usage {
		if _, ok := srvs[name]; !ok {
			delete(usage, name)
		}
	}
	host, _ := os.Hostname()
	facts := protocol.Facts{Hostname: host, OS: runtime.GOOS, Arch: runtime.GOARCH, CPUs: runtime.NumCPU(),
		Memory: totalMemory(), Addresses: addresses(), Version: Version, Mode: a.mode()}
	return protocol.Report{Facts: facts, Instances: list, Metrics: machineMetrics(a.cfg.Data)}
}

// addresses lists the machine's own addresses, for the admin to pick the one
// Velocity uses. Loopback and link local addresses never serve for that.
func addresses() []string {
	list := []string{}
	all, _ := net.InterfaceAddrs()
	for _, addr := range all {
		if ipnet, ok := addr.(*net.IPNet); ok && !ipnet.IP.IsLoopback() && !ipnet.IP.IsLinkLocalUnicast() {
			list = append(list, ipnet.IP.String())
		}
	}
	slices.Sort(list) // a stable order, since the panel saves the facts when they change
	return list
}

// call sends a request to the panel with the machine token.
func (a *Agent) call(ctx context.Context, method, path string, body []byte) (*http.Response, error) {
	var rd io.Reader
	if body != nil {
		rd = bytes.NewReader(body)
	}
	req, err := http.NewRequestWithContext(ctx, method, a.cfg.Panel+path, rd)
	if err != nil {
		return nil, err
	}
	req.Header.Set("Authorization", "Bearer "+a.cfg.Token)
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	return a.client.Do(req)
}

// answerError describes a refusal from the panel with the reason it gave.
func answerError(resp *http.Response) error {
	var e struct {
		Error string `json:"error"`
	}
	json.NewDecoder(io.LimitReader(resp.Body, 4096)).Decode(&e)
	if e.Error == "" {
		e.Error = "no reason given"
	}
	return fmt.Errorf("the panel answered %s: %s", resp.Status, e.Error)
}
