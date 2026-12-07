package agent

import (
	"context"
	"crypto/subtle"
	"encoding/json"
	"fmt"
	"maps"
	"net"
	"net/http"
	"os"
	"reflect"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// The local API (architecture, section 5.2): the base inside each server
// holds GET /v1/watch open to hear its settings, console lines and a drain
// request, and posts its status and events. It listens on a loopback
// address only, 127.0.0.1 unless the agent's settings file names another.
// Each server gets the API's address and a token of its own in its
// environment at every start, and the token alone tells the agent which
// instance asks, so one instance can never act for another.

// localListen is where the local API listens unless the agent's settings
// file names another loopback address (Config.LocalAPI): just below the
// default range of instance ports, 30066 and up. It stays the same across
// agent restarts, since units that keep running hold it in their environment.
const localListen = "127.0.0.1:30065"

// Timings of the local API; tests shorten them.
var (
	// localHold is how long a watch waits for news: half of the 30 s a base
	// gives a watch, so a busy machine keeps 15 s of margin. With 25 s, the
	// 5 s left caused occasional retries on a loaded machine.
	localHold    = 15 * time.Second
	silence      = 30 * time.Second // a base this long silent after a status is not responding
	drainTimeout = 30 * time.Second // the longest a stop waits for players to leave
	consoleTTL   = 10 * time.Second // how long a console line waits for a watch, as on the panel
)

const (
	maxLocalBody = 4 << 10 // a status or an event, so a report stays well within the panel's limit
	maxEvents    = 100     // waiting for the panel; beyond, the oldest go
)

// link is an instance's side of the local API while its server runs: what
// its base reads, and what it last said. It lives under the agent's lock.
type link struct {
	token    string
	role     string // the server's blueprint's role, which says the view it reads
	gen      int64  // rises with every change of settings, drain or the view it reads
	answered bool   // a watch had an answer in this run of the server
	settings map[string]string
	drain    bool
	console  []protocol.Command // lines waiting for a watch
	changed  chan struct{}      // closed and replaced at every change, to wake held watches
	status   *protocol.BaseStatus
	statusAt time.Time
	silent   *time.Timer // asks for a report once the base has been silent too long
}

func newLink(token, role string, settings map[string]string) *link {
	if settings == nil {
		settings = map[string]string{}
	}
	return &link{token: token, role: role, gen: 1, settings: settings, changed: make(chan struct{})}
}

// view is the part of the views that a server with this role reads: the
// registry view for the proxy, the menu view for a lobby, nothing for others.
func view(v protocol.Views, role string) any {
	switch role {
	case "proxy":
		return v.Registry
	case "lobby":
		return v.Menu
	}
	return nil
}

// setViews keeps the views the panel sent, and wakes the held watches of the
// servers whose view changed.
func (a *Agent) setViews(v protocol.Views) {
	a.mu.Lock()
	defer a.mu.Unlock()
	old := a.views
	a.views = v
	for _, i := range a.insts {
		if l := i.link; l != nil && !reflect.DeepEqual(view(old, l.role), view(v, l.role)) {
			l.gen++
			l.wake()
		}
	}
}

// wake answers the held watches, which then look for news.
func (l *link) wake() {
	close(l.changed)
	l.changed = make(chan struct{})
}

// listenLocal opens the local API's port. The API serves only once
// serveLocal runs, after the agent has adopted the units that run from before
// it, so their bases never hear that their tokens are unknown.
func (a *Agent) listenLocal(addr string) (net.Listener, error) {
	ln, err := net.Listen("tcp", addr)
	if err != nil {
		return nil, fmt.Errorf("the local API for the servers cannot listen on %s: %w", addr, err)
	}
	a.localURL = "http://" + ln.Addr().String()
	return ln, nil
}

// serveLocal serves the local API until ctx ends.
func (a *Agent) serveLocal(ctx context.Context, ln net.Listener) {
	m := http.NewServeMux()
	m.HandleFunc("GET /v1/watch", a.local(a.localWatch))
	m.HandleFunc("POST /v1/status", a.local(a.localStatus))
	m.HandleFunc("POST /v1/events", a.local(a.localEvent))
	srv := &http.Server{Handler: m, ReadHeaderTimeout: 10 * time.Second}
	go srv.Serve(ln)
	go func() {
		<-ctx.Done()
		srv.Close() // held watches end with their connections, and bases try again later
	}()
}

// local lets a request through only with the token of a server that runs,
// and tells the handler whose it is.
func (a *Agent) local(h func(http.ResponseWriter, *http.Request, *instance, string)) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		scheme, token, _ := strings.Cut(r.Header.Get("Authorization"), " ")
		token = strings.TrimSpace(token)
		var found *instance
		if strings.EqualFold(scheme, "Bearer") && token != "" {
			a.mu.Lock()
			for _, i := range a.insts {
				if i.link != nil && subtle.ConstantTimeCompare([]byte(i.link.token), []byte(token)) == 1 {
					found = i
				}
			}
			a.mu.Unlock()
		}
		if found == nil {
			localError(w, http.StatusUnauthorized, "wrong or missing instance token")
			return
		}
		h(w, r, found, token)
	}
}

func localError(w http.ResponseWriter, status int, msg string) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(map[string]string{"error": msg})
}

// localWatch answers a base's GET /v1/watch?gen=N: at once when the gen is
// not N, when console lines wait, or on the first watch of the server's run;
// otherwise once something changes, or with 204 after localHold.
func (a *Agent) localWatch(w http.ResponseWriter, r *http.Request, i *instance, token string) {
	have, _ := strconv.ParseInt(r.URL.Query().Get("gen"), 10, 64)
	timeout := time.NewTimer(localHold)
	defer timeout.Stop()
	for {
		a.mu.Lock()
		l := i.link
		if l == nil || l.token != token { // the server ended meanwhile
			a.mu.Unlock()
			localError(w, http.StatusUnauthorized, "wrong or missing instance token")
			return
		}
		if !l.answered || l.gen != have || len(l.console) > 0 {
			answer := protocol.LocalWatch{Gen: l.gen, Settings: l.settings, Drain: l.drain}
			switch l.role {
			case "proxy":
				answer.Registry = a.views.Registry
			case "lobby":
				answer.Menu = a.views.Menu
			}
			for _, c := range l.console {
				answer.Console = append(answer.Console, c.Line)
			}
			l.answered, l.console = true, nil // console lines go at most once, never again
			body, err := json.Marshal(answer)
			a.mu.Unlock()
			if err != nil {
				localError(w, http.StatusInternalServerError, err.Error())
				return
			}
			for _, line := range answer.Console {
				note(i.base+".log", "console line for the server's base: %s", line)
			}
			w.Header().Set("Content-Type", "application/json")
			w.Write(body)
			return
		}
		changed := l.changed
		a.mu.Unlock()
		select {
		case <-changed:
		case <-timeout.C:
			w.WriteHeader(http.StatusNoContent)
			return
		case <-r.Context().Done():
			return // the base went away, or the agent stops
		}
	}
}

// localStatus takes a base's POST /v1/status. A change goes to the panel
// with the next report, and so does the end of a silence.
func (a *Agent) localStatus(w http.ResponseWriter, r *http.Request, i *instance, token string) {
	var st protocol.BaseStatus
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, maxLocalBody)).Decode(&st); err != nil {
		localError(w, http.StatusBadRequest, "bad status: "+err.Error())
		return
	}
	if st.Players < 0 {
		localError(w, http.StatusBadRequest, "players cannot be below 0")
		return
	}
	st.NotResponding = false // the agent's to say
	a.mu.Lock()
	l := i.link
	if l == nil || l.token != token {
		a.mu.Unlock()
		localError(w, http.StatusUnauthorized, "wrong or missing instance token")
		return
	}
	now := time.Now()
	changed := l.status == nil || now.Sub(l.statusAt) >= silence || !sameStatus(*l.status, st)
	l.status, l.statusAt = &st, now
	if l.silent == nil {
		l.silent = time.AfterFunc(silence, a.reportSoon)
	} else {
		l.silent.Reset(silence)
	}
	a.mu.Unlock()
	select { // a drain may wait for the players to go
	case i.poke <- struct{}{}:
	default:
	}
	if changed {
		a.reportSoon()
	}
	w.WriteHeader(http.StatusNoContent)
}

func sameStatus(x, y protocol.BaseStatus) bool {
	return x.Ready == y.Ready && x.Joinable == y.Joinable && x.Players == y.Players && x.Phase == y.Phase &&
		slices.Equal(x.Problems, y.Problems)
}

// localEvent takes a base's POST /v1/events, for the panel with the next
// report.
func (a *Agent) localEvent(w http.ResponseWriter, r *http.Request, i *instance, _ string) {
	var ev protocol.Event
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, maxLocalBody)).Decode(&ev); err != nil {
		localError(w, http.StatusBadRequest, "bad event: "+err.Error())
		return
	}
	if ev.Kind == "" {
		localError(w, http.StatusBadRequest, "kind is missing")
		return
	}
	ev.Instance, ev.Time = i.name, time.Now().UTC()
	a.mu.Lock()
	if len(a.events) >= maxEvents {
		a.events = a.events[1:]
		if a.dropped++; a.dropped%maxEvents == 1 {
			a.log.Warn("too many events wait for the panel; the oldest go", "dropped so far", a.dropped)
		}
	}
	a.events = append(a.events, ev)
	a.mu.Unlock()
	a.reportSoon()
	w.WriteHeader(http.StatusNoContent)
}

// attach gives the instance a link for a server about to start, so its base
// finds its token from its first request on.
func (i *instance) attach(token, role string, settings map[string]string) {
	i.a.mu.Lock()
	i.link = newLink(token, role, settings)
	i.a.mu.Unlock()
}

// detach ends the link once the server is gone: its token stops working, and
// held watches wake to find that out.
func (i *instance) detach() {
	i.a.mu.Lock()
	if l := i.link; l != nil {
		if l.silent != nil {
			l.silent.Stop()
		}
		close(l.changed)
		i.link = nil
	}
	i.a.mu.Unlock()
}

// setSettings changes the settings the base's watch gives.
func (i *instance) setSettings(settings map[string]string) {
	i.a.mu.Lock()
	if l := i.link; l != nil && !maps.Equal(l.settings, settings) {
		l.settings = settings
		l.gen++
		l.wake()
	}
	i.a.mu.Unlock()
}

// askDrain asks the server's base to move its players out, and reports
// whether the server has a base to ask: one that posted a status in this run.
func (i *instance) askDrain() bool {
	i.a.mu.Lock()
	defer i.a.mu.Unlock()
	l := i.link
	if l == nil || l.status == nil {
		return false
	}
	if !l.drain {
		l.drain = true
		l.gen++
		l.wake()
	}
	return true
}

// drained reports whether a draining server's players are gone, by its
// base's last status.
func (i *instance) drained() bool {
	i.a.mu.Lock()
	defer i.a.mu.Unlock()
	l := i.link
	return l == nil || l.status == nil || l.status.Players == 0
}

// queueConsole hands a console line to the server's base with its next
// watch. A line no watch takes within consoleTTL is dropped, with a note in
// the instance's log, so a console page shows that it went nowhere.
func (i *instance) queueConsole(c protocol.Command) {
	a := i.a
	a.mu.Lock()
	l := i.link
	if l != nil {
		l.console = append(l.console, c)
		l.wake()
	}
	a.mu.Unlock()
	if l == nil {
		i.log.Warn("console line dropped: the server started without a token for the local API, which a restart gives it")
		return
	}
	time.AfterFunc(consoleTTL, func() {
		a.mu.Lock()
		dropped := false
		if l := i.link; l != nil {
			if k := slices.Index(l.console, c); k >= 0 {
				l.console = slices.Delete(l.console, k, k+1)
				dropped = true
			}
		}
		a.mu.Unlock()
		if dropped {
			i.log.Warn("console line dropped: no base took it", "waited", consoleTTL)
			note(i.base+".log", "console line dropped, since no base took it within %s: %s", consoleTTL, c.Line)
		}
	})
}

// live reports whether a running server takes a setting live through its
// base: one its blueprint declares and no placeholder of the blueprint uses
// (Setting.Restart false). Every other setting, the global ones included,
// may be in its files, so it applies at the next start.
func live(bp protocol.Blueprint, name string) bool {
	s, ok := bp.Settings[name]
	return ok && !s.Restart
}

// restartNeeded reports whether a server that started as start differs from
// what the panel wants now in more than live settings, so only a restart
// applies the change. A start the agent does not know, as for a unit it
// adopted after changes, counts as different.
func restartNeeded(start, now want) bool {
	if !start.hasBP || !now.hasBP {
		return true
	}
	x, y := start.in, now.in
	if x.Component != y.Component || x.Blueprint != y.Blueprint || x.Port != y.Port || x.Address != y.Address ||
		x.Memory != y.Memory || x.CPUWeight != y.CPUWeight {
		return true
	}
	for name := range x.Settings {
		if v, ok := y.Settings[name]; (!ok || v != x.Settings[name]) && !live(start.bp, name) {
			return true
		}
	}
	for name := range y.Settings {
		if _, ok := x.Settings[name]; !ok && !live(start.bp, name) {
			return true
		}
	}
	return false
}

// liveSettings are the settings a server that started as start reads through
// its base now: those it started with, with the live ones as the panel wants
// them now. Without a known start, the panel's alone.
func liveSettings(start, now want) map[string]string {
	if !start.hasBP {
		return maps.Clone(now.in.Settings)
	}
	settings := maps.Clone(start.in.Settings)
	if settings == nil {
		settings = map[string]string{}
	}
	for name := range start.bp.Settings {
		if !live(start.bp, name) {
			continue
		}
		if v, ok := now.in.Settings[name]; ok {
			settings[name] = v
		} else {
			delete(settings, name)
		}
	}
	return settings
}

// envToken reads the token a unit got from its environment file, so an
// agent that restarts can adopt the unit with it. The agent writes its own
// variables last, and systemd takes the last of two, so this does too.
func envToken(path string) string {
	data, err := os.ReadFile(path)
	if err != nil {
		return ""
	}
	token := ""
	for _, line := range strings.Split(string(data), "\n") {
		if v, ok := strings.CutPrefix(line, "AGENT_TOKEN="); ok {
			token = strings.Trim(v, `"`)
		}
	}
	return token
}
