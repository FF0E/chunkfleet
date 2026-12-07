package panel

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"net/http"
	"slices"
	"strconv"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// Log lines flow only while a console page is open (architecture, section
// 5.1). The page asks for new lines every second. While it asks, the panel
// sends the instance's agent a log command every logRenew, and the agent sends
// the instance's new log lines for 30 s after each. The panel keeps the newest
// lines of each instance in memory only, as they came, terminal colours and
// all.

// maxLogLines is how many lines the panel keeps per instance.
const maxLogLines = 500

// consoleLog holds an instance's newest log lines. Lines are numbered as they
// arrive, so a page can ask for those after the last one it has.
type consoleLog struct {
	lines   []string
	next    int64     // the number of the next line to arrive
	start   int64     // the number of the first line of the agent's current watch
	renewed time.Time // when the panel last asked the agent for lines
}

// since returns the lines after number after, and the number of the next line.
// reset says the page must replace what it shows with these lines instead of
// adding them: it shows lines from before the agent's current watch, which
// began again with the log's last lines, or from before a panel restart.
func (l *consoleLog) since(after int64) (lines []string, next int64, reset bool) {
	first := l.next - int64(len(l.lines))
	if after <= l.start || after > l.next {
		return slices.Clone(l.lines), l.next, true
	}
	return slices.Clone(l.lines[max(after, first)-first:]), l.next, false
}

// consoleLocked returns the instance's console log, made on first use. s.mu
// must be held.
func (s *Server) consoleLocked(instance string) *consoleLog {
	l := s.consoles[instance]
	if l == nil {
		l = &consoleLog{}
		s.consoles[instance] = l
	}
	return l
}

// watchLocked returns the instance's console log, and asks the machine's agent
// for the instance's lines again once the last request is logRenew old. s.mu
// must be held.
func (s *Server) watchLocked(machine, instance string) *consoleLog {
	l := s.consoleLocked(instance)
	if time.Since(l.renewed) >= s.logRenew {
		s.queueLocked(machine, protocol.Command{Instance: instance, Op: "log"})
		l.renewed = time.Now()
	}
	return l
}

// instanceMachine returns the machine an instance runs on.
func (s *Server) instanceMachine(ctx context.Context, name string) (string, error) {
	var machine string
	err := s.db.QueryRowContext(ctx, `SELECT machine FROM instances WHERE name = ?`, name).Scan(&machine)
	if errors.Is(err, sql.ErrNoRows) {
		return "", errorf(http.StatusNotFound, "no instance %q", name)
	}
	return machine, err
}

// agentLog takes an agent's POST /v1/agent/log.
func (s *Server) agentLog(w http.ResponseWriter, r *http.Request, machine string) {
	var in protocol.Log
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&in); err != nil {
		writeError(w, http.StatusBadRequest, "bad log lines: "+err.Error())
		return
	}
	// Only the instance's own machine may send its lines.
	owner, err := s.instanceMachine(r.Context(), in.Instance)
	if err == nil && owner != machine {
		err = errorf(http.StatusNotFound, "no instance %q on this machine", in.Instance)
	}
	if err != nil {
		s.answer(w, err)
		return
	}
	s.mu.Lock()
	l := s.consoleLocked(in.Instance)
	if in.First {
		l.lines, l.start = nil, l.next
	}
	l.lines = append(l.lines, in.Lines...)
	l.next += int64(len(in.Lines))
	if extra := len(l.lines) - maxLogLines; extra > 0 {
		l.lines = l.lines[extra:]
	}
	s.mu.Unlock()
	w.WriteHeader(http.StatusNoContent)
}

// logView answers GET /v1/instances/<name>/log.
type logView struct {
	Lines []string `json:"lines"`
	Next  int64    `json:"next"`  // the number of the next line, which the caller sends as after next time
	Reset bool     `json:"reset"` // the caller replaces the lines it shows with these, instead of adding them
}

// instanceLog answers GET /v1/instances/<name>/log: the instance's log lines
// after the line number after, or all the panel keeps without it. Asking also
// keeps the agent sending them.
func (s *Server) instanceLog(w http.ResponseWriter, r *http.Request) {
	name := r.PathValue("name")
	machine, err := s.instanceMachine(r.Context(), name)
	if err != nil {
		s.answer(w, err)
		return
	}
	var after int64
	if v := r.URL.Query().Get("after"); v != "" {
		if after, err = strconv.ParseInt(v, 10, 64); err != nil {
			writeError(w, http.StatusBadRequest, "after must be a line number")
			return
		}
	}
	s.mu.Lock()
	lines, next, reset := s.watchLocked(machine, name).since(after)
	s.mu.Unlock()
	if lines == nil {
		lines = []string{}
	}
	writeJSON(w, http.StatusOK, logView{lines, next, reset})
}
