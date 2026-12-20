package panel

import (
	"context"
	"crypto/subtle"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"net/netip"
	"strings"
	"sync"
	"time"

	"github.com/FF0E/chunkfleet/internal/module"
	"github.com/FF0E/chunkfleet/internal/protocol"
)

// Server is the panel's HTTP side: the admin API under /v1/, the agent API
// under /v1/agent/, and the web app. Desired state lives in the database;
// what agents report lives only in memory and returns with their next
// requests after a restart.
type Server struct {
	db      *sql.DB
	files   fileStore
	mux     *http.ServeMux
	cop     *http.CrossOriginProtection
	log     *slog.Logger
	started time.Time

	// Timings from the architecture (section 5.1); tests shorten them.
	hold       time.Duration // how long a watch waits for news
	offline    time.Duration // the silence after which a machine counts as offline
	silent     time.Duration // the silence after which a machine gets a notice
	commandTTL time.Duration // how long a command waits for its agent
	logRenew   time.Duration // how often an open console page renews its agent's log watch
	idleStop   time.Duration // how long an instance on demand beyond the ready count waits without players before it goes

	mu       sync.Mutex
	live     map[string]*live       // by machine name
	consoles map[string]*consoleLog // by instance name
	lastCmd  int64
	stop     chan struct{}
	// viewsChanged is closed and replaced whenever something the views read
	// may have changed, to wake the held watches of the machines that read
	// views. viewsGen counts those changes, and built holds the views as made
	// after change builtGen, until the next one (views.go).
	viewsChanged chan struct{}
	viewsGen     uint64
	built        *built
	builtGen     uint64
	// The modes on demand (demand.go): Velocity's demand for each, and when
	// each last had a spare, by component; since when each instance has had
	// no players, by instance; and news that makes runOnDemand look again.
	demand       map[string]demand
	spareSeen    map[string]time.Time
	idle         map[string]time.Time
	onDemandNews chan struct{}
}

// live is what the panel knows of a machine only in memory.
type live struct {
	changed  chan struct{} // closed and replaced whenever the machine has news
	answered bool          // a desired state went out since the panel started
	reported bool          // a report came since the panel started
	lastSeen time.Time
	// plain is the public address the agent's last request came from over
	// plain HTTP, and empty when it came over TLS or from a private address.
	plain    string
	report   protocol.Report
	facts    string // the facts last written to the database
	commands []queued
	// problems are the open problems the bases' events raised, by source,
	// kind and target, such as Velocity failing to connect to smp-1.
	problems map[string]protocol.Event
}

type queued struct {
	cmd     protocol.Command
	expires time.Time
}

// New makes the panel's API on an open database, with module files kept in
// the folder files.
func New(db *sql.DB, files string, log *slog.Logger) *Server {
	s := &Server{
		db:           db,
		files:        fileStore{files},
		cop:          http.NewCrossOriginProtection(),
		log:          log,
		started:      time.Now(),
		hold:         25 * time.Second,
		offline:      30 * time.Second,
		silent:       60 * time.Second,
		commandTTL:   10 * time.Second,
		logRenew:     10 * time.Second,
		idleStop:     time.Minute,
		live:         map[string]*live{},
		consoles:     map[string]*consoleLog{},
		stop:         make(chan struct{}),
		viewsChanged: make(chan struct{}),
		demand:       map[string]demand{},
		spareSeen:    map[string]time.Time{},
		idle:         map[string]time.Time{},
		onDemandNews: make(chan struct{}, 1),
	}
	m := http.NewServeMux()
	m.HandleFunc("POST /v1/session", s.sameOrigin(s.startSession))
	m.HandleFunc("DELETE /v1/session", s.sameOrigin(s.endSession))
	m.HandleFunc("GET /v1/machines", s.admin(s.listMachines))
	m.HandleFunc("POST /v1/machines", s.admin(s.addMachine))
	m.HandleFunc("DELETE /v1/machines/{name}", s.admin(s.deleteMachine))
	m.HandleFunc("GET /v1/modules", s.admin(s.listModules))
	m.HandleFunc("POST /v1/modules", s.admin(s.addModule))
	m.HandleFunc("POST /v1/files", s.admin(s.addFile))
	m.HandleFunc("GET /v1/settings", s.admin(s.getSettings))
	m.HandleFunc("PATCH /v1/settings", s.admin(s.changeSettings))
	m.HandleFunc("GET /v1/settings/newest-jdk", s.admin(s.newestJDK))
	m.HandleFunc("GET /v1/components", s.admin(s.listComponents))
	m.HandleFunc("POST /v1/components", s.admin(s.addComponent))
	m.HandleFunc("GET /v1/components/{name}", s.admin(s.getComponent))
	m.HandleFunc("PATCH /v1/components/{name}", s.admin(s.changeComponent))
	m.HandleFunc("DELETE /v1/components/{name}", s.admin(s.deleteComponent))
	m.HandleFunc("GET /v1/notices", s.admin(s.listNotices))
	m.HandleFunc("GET /v1/instances", s.admin(s.listInstances))
	m.HandleFunc("POST /v1/instances/{name}/start", s.admin(s.actOn(startAction)))
	m.HandleFunc("POST /v1/instances/{name}/stop", s.admin(s.actOn(stopAction)))
	m.HandleFunc("POST /v1/instances/{name}/restart", s.admin(s.actOn(restartAction)))
	m.HandleFunc("GET /v1/instances/{name}/log", s.admin(s.instanceLog))
	m.HandleFunc("POST /v1/instances/{name}/commands", s.admin(s.sendCommand))
	m.HandleFunc("POST /v1/instances/{name}/move", s.admin(s.moveInstance))
	m.HandleFunc("GET /v1/agent/watch", s.agent(s.watch))
	m.HandleFunc("POST /v1/agent/report", s.agent(s.report))
	m.HandleFunc("GET /v1/agent/files/{sha256}", s.agent(s.getFile))
	m.HandleFunc("POST /v1/agent/log", s.agent(s.agentLog))
	m.HandleFunc("POST /v1/agent/upload/{name}", s.agent(s.upload))

	// The web app's files and pages, which the app fills from the API.
	m.Handle("GET /", appHandler())
	s.mux = m
	go s.runOnDemand()
	return s
}

func (s *Server) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	s.mux.ServeHTTP(w, r)
}

// Stop answers every held watch, so the HTTP server can shut down at once
// instead of waiting out the holds.
func (s *Server) Stop() {
	close(s.stop)
}

// bearer returns the token of an "Authorization: Bearer" header. Tokens never
// travel in the address, because proxies log addresses.
func bearer(r *http.Request) string {
	scheme, token, _ := strings.Cut(r.Header.Get("Authorization"), " ")
	if !strings.EqualFold(scheme, "Bearer") {
		return ""
	}
	return strings.TrimSpace(token)
}

// admin lets a request through only with the admin token: in the
// Authorization header, as scripts send it, or in the cookie that the web
// app's login set (session.go). Browsers add the cookie to requests from other
// sites' pages too, so a request that relies on it must pass the cross origin
// protection; no other site's page can send the header.
func (s *Server) admin(h http.HandlerFunc) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		token := bearer(r)
		if c, err := r.Cookie(cookieName); token == "" && err == nil {
			if s.cop.Check(r) != nil {
				writeError(w, http.StatusForbidden, "the request came from another site's page")
				return
			}
			token = c.Value
		}
		ok, err := s.isAdmin(r.Context(), token)
		if err != nil {
			s.fail(w, err)
			return
		}
		if !ok {
			writeError(w, http.StatusUnauthorized, "wrong or missing admin token")
			return
		}
		h(w, r)
	}
}

// isAdmin reports whether token is the admin token. The hash is read on every
// request, so reset-admin-token takes effect at once, for scripts and browsers
// alike.
func (s *Server) isAdmin(ctx context.Context, token string) (bool, error) {
	hash, ok := tokenHash(token)
	if !ok {
		return false, nil
	}
	var stored string
	err := s.db.QueryRowContext(ctx, `SELECT value FROM settings WHERE name = ?`, adminTokenSetting).Scan(&stored)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		return false, err
	}
	return subtle.ConstantTimeCompare([]byte(hash), []byte(stored)) == 1, nil
}

// agent lets a request through only with a machine token, and tells the
// handler which machine it is. The lookup by hash leaks nothing useful through
// its timing: at most a prefix of a hash, never of the token.
func (s *Server) agent(h func(http.ResponseWriter, *http.Request, string)) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		var machine string
		hash, ok := tokenHash(bearer(r))
		if ok {
			err := s.db.QueryRowContext(r.Context(), `SELECT name FROM machines WHERE token_hash = ?`, hash).Scan(&machine)
			if errors.Is(err, sql.ErrNoRows) {
				ok = false
			} else if err != nil {
				s.fail(w, err)
				return
			}
		}
		if !ok {
			writeError(w, http.StatusUnauthorized, "wrong or missing machine token")
			return
		}
		plain := plainPublic(r)
		s.mu.Lock()
		l := s.liveLocked(machine)
		l.lastSeen, l.plain = time.Now(), plain
		s.mu.Unlock()
		h(w, r, machine)
	}
}

// sharedRange is the range that Tailscale and similar overlay networks use,
// which carry their own encryption.
var sharedRange = netip.MustParsePrefix("100.64.0.0/10")

// plainPublic returns the address an agent's request came from when it came
// over plain HTTP from a public address, where the machine token, and with
// it the network's secrets, could be read on the way; otherwise "". The panel
// warns about it and never refuses it. A proxy in front of the panel
// that took the request over TLS says so with X-Forwarded-Proto.
func plainPublic(r *http.Request) string {
	if r.TLS != nil || r.Header.Get("X-Forwarded-Proto") == "https" {
		return ""
	}
	from, err := netip.ParseAddrPort(r.RemoteAddr)
	if err != nil {
		return ""
	}
	ip := from.Addr().Unmap()
	if ip.IsLoopback() || ip.IsPrivate() || ip.IsLinkLocalUnicast() || sharedRange.Contains(ip) {
		return ""
	}
	return ip.String()
}

// change runs f in one transaction. f calls touch for every machine whose
// desired state it changed; their gens rise once each, and their held watches
// wake after the commit, as do those of the machines that read views, and the
// modes on demand get another look. A change that moves the address the
// backends on a machine listen on, such as a new backend network, touches
// that machine too.
func (s *Server) change(ctx context.Context, f func(tx *sql.Tx, touch func(machine string)) error) error {
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	before, err := loadAddressing(ctx, tx)
	if err != nil {
		return err
	}
	touched := map[string]bool{}
	touch := func(machine string) { touched[machine] = true }
	if err := f(tx, touch); err != nil {
		return err
	}
	if err := readdress(ctx, tx, before, touch); err != nil {
		return err
	}
	for machine := range touched {
		if _, err := tx.ExecContext(ctx, `UPDATE machines SET gen = gen + 1 WHERE name = ?`, machine); err != nil {
			return err
		}
	}
	if err := tx.Commit(); err != nil {
		return err
	}
	s.mu.Lock()
	for machine := range touched {
		s.wakeLocked(machine)
	}
	s.wakeViewsLocked()
	s.mu.Unlock()
	s.pokeOnDemand()
	return nil
}

// liveLocked returns a machine's state in memory, made on first use. s.mu must be held.
func (s *Server) liveLocked(machine string) *live {
	l := s.live[machine]
	if l == nil {
		l = &live{changed: make(chan struct{}), problems: map[string]protocol.Event{}}
		s.live[machine] = l
	}
	return l
}

// wakeLocked wakes the machine's held watches. s.mu must be held.
func (s *Server) wakeLocked(machine string) {
	l := s.liveLocked(machine)
	close(l.changed)
	l.changed = make(chan struct{})
}

// wakeViewsLocked wakes the held watches of the machines that read views.
// s.mu must be held.
func (s *Server) wakeViewsLocked() {
	s.viewsGen++
	close(s.viewsChanged)
	s.viewsChanged = make(chan struct{})
}

func (s *Server) seen(machine string) {
	s.mu.Lock()
	s.liveLocked(machine).lastSeen = time.Now()
	s.mu.Unlock()
}

// onlineLocked reports whether the machine was heard from recently. A watch
// is answered within the hold of 25 s and the agent asks again at once, so 30 s
// of silence means it is gone (section 5.1). s.mu must be held.
func (s *Server) onlineLocked(machine string) (online bool, lastSeen time.Time) {
	l := s.live[machine]
	if l == nil || l.lastSeen.IsZero() {
		return false, time.Time{}
	}
	return time.Since(l.lastSeen) < s.offline, l.lastSeen
}

// Machines, components and settings follow the modules' rules for names.
var validName, validSetting = module.ValidName, module.ValidSetting

// httpError is an error the caller made, answered with its status.
type httpError struct {
	status int
	msg    string
}

func (e *httpError) Error() string { return e.msg }

func errorf(status int, format string, args ...any) error {
	return &httpError{status, fmt.Sprintf(format, args...)}
}

// answer sends an error: the caller's own with its status, any other as 500.
func (s *Server) answer(w http.ResponseWriter, err error) {
	status, msg := s.problem(err)
	writeError(w, status, msg)
}

func (s *Server) fail(w http.ResponseWriter, err error) {
	s.log.Error("request failed", "err", err)
	writeError(w, http.StatusInternalServerError, "internal error, see the panel's log")
}

// problem turns an error into what the caller sees: its own mistake with its
// status, and any other error as a 500 that leaves the details in the log.
func (s *Server) problem(err error) (int, string) {
	var he *httpError
	if errors.As(err, &he) {
		return he.status, he.msg
	}
	s.log.Error("request failed", "err", err)
	return http.StatusInternalServerError, "internal error, see the panel's log"
}

func writeJSON(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(v)
}

func writeError(w http.ResponseWriter, status int, msg string) {
	writeJSON(w, status, map[string]string{"error": msg})
}

// readJSON decodes an admin request's body. Unknown fields are refused, so a
// misspelt field does not go unnoticed.
func readJSON(w http.ResponseWriter, r *http.Request, v any) bool {
	dec := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20))
	dec.DisallowUnknownFields()
	if err := dec.Decode(v); err != nil {
		writeError(w, http.StatusBadRequest, "bad request body: "+err.Error())
		return false
	}
	return true
}
