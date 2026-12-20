package panel

import (
	"cmp"
	"context"
	"database/sql"
	"errors"
	"fmt"
	"math"
	"net/http"
	"slices"
	"strings"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

type instanceRef struct {
	name, machine string
	port          int
}

// liveInstances lists a component's instances that are not deleted, by number.
// Within one component a shorter name has a smaller number, so smp-2 comes
// before smp-10.
func liveInstances(ctx context.Context, tx *sql.Tx, component string) ([]instanceRef, error) {
	return rowsOf(ctx, tx, func(rows *sql.Rows, i *instanceRef) error {
		return rows.Scan(&i.name, &i.machine, &i.port)
	}, `SELECT name, machine, port FROM instances WHERE component = ? AND desired <> ? ORDER BY LENGTH(name), name`, component, protocol.Deleted)
}

// scale makes or deletes instances until the component has as many live ones
// as it should; surplus instances go from the highest number down. A
// component on demand only loses those above its most here, since its
// instances come and go with the players (onDemand).
func scale(ctx context.Context, tx *sql.Tx, touch func(string), c *component, mod protocol.Module, fixed int, free map[string]int) error {
	live, err := liveInstances(ctx, tx, c.Name)
	if err != nil {
		return err
	}
	for ; len(live) > c.Instances; live = live[:len(live)-1] {
		last := live[len(live)-1]
		if _, err := tx.ExecContext(ctx, `UPDATE instances SET desired = ?, move_to = '', gen = gen + 1 WHERE name = ?`, protocol.Deleted, last.name); err != nil {
			return err
		}
		touch(last.machine)
	}
	for n := len(live); mod.Kept && n < c.Instances; n++ {
		if err := addInstance(ctx, tx, touch, c, fixed, free); err != nil {
			return err
		}
	}
	return nil
}

// addInstance makes the component's next instance, with a number never used
// before and the fixed port, or else a free one, on the machine placement
// picks. Its memory counts against that machine in free, so the next new
// instance weighs it.
func addInstance(ctx context.Context, tx *sql.Tx, touch func(string), c *component, fixed int, free map[string]int) error {
	machine, err := pickMachine(ctx, tx, c.Machines, free)
	if err != nil {
		return err
	}
	name := fmt.Sprintf("%s-%d", c.Name, c.next)
	port := fixed
	if port == 0 {
		if port, err = freePort(ctx, tx, machine); err != nil {
			return err
		}
	} else if err := portFree(ctx, tx, machine, port, name); err != nil {
		return err
	}
	c.next++
	if _, err := tx.ExecContext(ctx, `INSERT INTO instances (name, component, machine, port, desired) VALUES (?, ?, ?, ?, ?)`,
		name, c.Name, machine, port, protocol.Running); err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, `UPDATE components SET next_number = ? WHERE name = ?`, c.next, c.Name); err != nil {
		return err
	}
	if f, ok := free[machine]; ok {
		free[machine] = f - c.Memory
	}
	touch(machine)
	return nil
}

// pickMachine chooses where a new instance goes: of the allowed machines that
// take new instances, the one with the most free memory, by free; a machine
// missing from free, as one that is offline, comes after those in it, and of
// those the one with the fewest instances first.
func pickMachine(ctx context.Context, tx *sql.Tx, allowed []string, free map[string]int) (string, error) {
	names, err := rowsOf(ctx, tx, scanOne[string], `SELECT m.name FROM machines m LEFT JOIN instances i ON i.machine = m.name AND i.desired <> ?
		WHERE m.takes_new = 1 GROUP BY m.name ORDER BY COUNT(i.name), m.name`, protocol.Deleted)
	if err != nil {
		return "", err
	}
	names = slices.DeleteFunc(names, func(name string) bool { return len(allowed) > 0 && !slices.Contains(allowed, name) })
	if len(names) == 0 {
		return "", errorf(http.StatusConflict, "no machine can take a new instance; add one, or allow one that takes new instances")
	}
	memory := func(name string) int {
		if f, ok := free[name]; ok {
			return f
		}
		return math.MinInt
	}
	slices.SortStableFunc(names, func(x, y string) int { return cmp.Compare(memory(y), memory(x)) })
	return names[0], nil
}

// freeMemory is the memory each online machine's agent last reported free,
// in MB, by machine, for placement.
func (s *Server) freeMemory() map[string]int {
	s.mu.Lock()
	defer s.mu.Unlock()
	free := map[string]int{}
	for name, l := range s.live {
		if online, _ := s.onlineLocked(name); online && l.reported {
			free[name] = l.report.Metrics.MemoryFree
		}
	}
	return free
}

// freePort finds the lowest port of the machine's range that none of its
// instances holds. Ports only need to be unique per machine.
func freePort(ctx context.Context, tx *sql.Tx, machine string) (int, error) {
	var lo, hi int
	if err := tx.QueryRowContext(ctx, `SELECT port_min, port_max FROM machines WHERE name = ?`, machine).Scan(&lo, &hi); err != nil {
		return 0, err
	}
	used, err := rowsOf(ctx, tx, scanOne[int], `SELECT port FROM instances WHERE machine = ? ORDER BY port`, machine)
	if err != nil {
		return 0, err
	}
	port := lo
	for _, p := range used {
		if p == port {
			port++
		} else if p > port {
			break
		}
	}
	if port > hi {
		return 0, errorf(http.StatusConflict, "machine %s has no free port from %d to %d", machine, lo, hi)
	}
	return port, nil
}

// portFree refuses a port that another instance holds on the machine.
func portFree(ctx context.Context, tx *sql.Tx, machine string, port int, except string) error {
	var holder string
	err := tx.QueryRowContext(ctx, `SELECT name FROM instances WHERE machine = ? AND port = ? AND name <> ?`, machine, port, except).Scan(&holder)
	if errors.Is(err, sql.ErrNoRows) {
		return nil
	} else if err != nil {
		return err
	}
	return errorf(http.StatusConflict, "port %d on machine %s is taken by %s", port, machine, holder)
}

type instanceView struct {
	Name      string `json:"name"`
	Component string `json:"component"`
	Machine   string `json:"machine"`
	Port      int    `json:"port"`
	Desired   string `json:"desired"`
	Restart   int64  `json:"restart"`
	Gen       int64  `json:"gen"`
	// State is what the machine's agent last reported, or unknown while the
	// machine is offline or has not reported the instance. The fields after
	// it come from the same report.
	State       string          `json:"state"`
	ObservedGen int64           `json:"observed_gen"` // the gen the agent acted on
	Error       string          `json:"error,omitempty"`
	Crash       *protocol.Crash `json:"crash,omitempty"`
	CPU         float64         `json:"cpu,omitempty"`
	MemoryUsed  int             `json:"memory_used,omitempty"`
	// Base is the status the server's base last posted to its agent:
	// ready, joinable, players, phase, problems, and whether it went silent.
	Base *protocol.BaseStatus `json:"base,omitempty"`
	// MoveTo is the machine the instance moves to once its agent has sent
	// its folder to the panel (move.go); empty while no move waits.
	MoveTo string `json:"move_to,omitempty"`
	Kept   bool   `json:"kept"` // its module is kept, so it can move with its folder
}

const instanceColumns = `name, component, machine, port, desired, restart, gen, move_to`

func scanInstance(row interface{ Scan(...any) error }, v *instanceView) error {
	return row.Scan(&v.Name, &v.Component, &v.Machine, &v.Port, &v.Desired, &v.Restart, &v.Gen, &v.MoveTo)
}

// observeLocked adds what the instance's own machine reported, so no machine
// can speak for another's instances. s.mu must be held.
func (s *Server) observeLocked(v *instanceView) {
	v.State, v.ObservedGen = "unknown", 0
	if online, _ := s.onlineLocked(v.Machine); !online {
		return
	}
	for _, st := range s.live[v.Machine].report.Instances {
		if st.Name == v.Name {
			v.State, v.ObservedGen = st.State, st.Gen
			v.Error, v.Crash, v.CPU, v.MemoryUsed, v.Base = st.Error, st.Crash, st.CPU, st.MemoryUsed, st.Base
			return
		}
	}
}

func (s *Server) listInstances(w http.ResponseWriter, r *http.Request) {
	list, err := s.instances(r.Context())
	if err != nil {
		s.fail(w, err)
		return
	}
	writeJSON(w, http.StatusOK, list)
}

// instances lists every instance with what its machine last reported.
func (s *Server) instances(ctx context.Context) ([]instanceView, error) {
	list, err := rowsOf(ctx, s.db, func(rows *sql.Rows, v *instanceView) error { return scanInstance(rows, v) },
		`SELECT `+instanceColumns+` FROM instances ORDER BY component, LENGTH(name), name`)
	if err != nil {
		return nil, err
	}
	kept, err := rowsOf(ctx, s.db, scanOne[string], `SELECT c.name FROM components c
		JOIN modules ON modules.name = c.module AND modules.version = c.version WHERE modules.kept = 1`)
	if err != nil {
		return nil, err
	}
	s.mu.Lock()
	for i := range list {
		s.observeLocked(&list[i])
		list[i].Kept = slices.Contains(kept, list[i].Component)
	}
	s.mu.Unlock()
	return list, nil
}

// The ways the admin sets an instance's desired state.
const (
	startAction   = "start"
	stopAction    = "stop"
	restartAction = "restart"
)

// actOn answers the API's start, stop and restart.
func (s *Server) actOn(action string) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		v, err := s.act(r.Context(), r.PathValue("name"), action)
		if err != nil {
			s.answer(w, err)
			return
		}
		writeJSON(w, http.StatusOK, v)
	}
}

// act starts, stops or restarts an instance, and returns the instance as it
// is afterwards. Asking for the state it already has changes nothing, so its
// gen stays. A restart raises the restart counter, and starts the instance if
// it was stopped.
func (s *Server) act(ctx context.Context, name, action string) (instanceView, error) {
	var v instanceView
	err := s.change(ctx, func(tx *sql.Tx, touch func(string)) error {
		err := scanInstance(tx.QueryRowContext(ctx, `SELECT `+instanceColumns+` FROM instances WHERE name = ?`, name), &v)
		if errors.Is(err, sql.ErrNoRows) {
			return errorf(http.StatusNotFound, "no instance %q", name)
		} else if err != nil {
			return err
		}
		if v.Desired == protocol.Deleted {
			return errorf(http.StatusConflict, "instance %s is being deleted", v.Name)
		}
		if action == restartAction {
			v.Desired, v.Restart, v.Gen = protocol.Running, v.Restart+1, v.Gen+1
			_, err = tx.ExecContext(ctx, `UPDATE instances SET desired = ?, restart = restart + 1, gen = gen + 1 WHERE name = ?`,
				protocol.Running, v.Name)
		} else {
			state := protocol.Running
			if action == stopAction {
				state = protocol.Stopped
			}
			if v.Desired == state {
				return nil
			}
			v.Desired, v.Gen = state, v.Gen+1
			_, err = tx.ExecContext(ctx, `UPDATE instances SET desired = ?, gen = gen + 1 WHERE name = ?`, state, v.Name)
		}
		touch(v.Machine)
		return err
	})
	if err != nil {
		return v, err
	}
	s.mu.Lock()
	s.observeLocked(&v)
	s.mu.Unlock()
	return v, nil
}

// sendCommand queues a one time command for the instance's agent. It answers
// at once with the command's number.
func (s *Server) sendCommand(w http.ResponseWriter, r *http.Request) {
	var in struct {
		Op   string `json:"op"`
		Line string `json:"line"`
	}
	if !readJSON(w, r, &in) {
		return
	}
	id, err := s.command(r.Context(), r.PathValue("name"), in.Op, in.Line)
	if err != nil {
		s.answer(w, err)
		return
	}
	writeJSON(w, http.StatusAccepted, map[string]int64{"id": id})
}

// command queues a one time command for the instance's agent, and returns
// its number. A console line reaches the server's base, which runs it as a
// console command, so it is one line.
func (s *Server) command(ctx context.Context, name, op, line string) (int64, error) {
	switch {
	case op != "console" && op != "kill":
		return 0, errorf(http.StatusBadRequest, "op must be console or kill")
	case (op == "console") != (line != ""):
		return 0, errorf(http.StatusBadRequest, "a console command needs a line, and kill takes none")
	case strings.ContainsAny(line, "\r\n"):
		return 0, errorf(http.StatusBadRequest, "a console line cannot hold a line break")
	}
	machine, err := s.instanceMachine(ctx, name)
	if err != nil {
		return 0, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.queueLocked(machine, protocol.Command{Instance: name, Op: op, Line: line}), nil
}

// queueLocked numbers a one time command, queues it for the machine's agent
// and wakes the agent's held watch. s.mu must be held.
func (s *Server) queueLocked(machine string, cmd protocol.Command) int64 {
	s.lastCmd++
	cmd.ID = s.lastCmd
	l := s.liveLocked(machine)
	l.commands = append(pendingLocked(l), queued{cmd, time.Now().Add(s.commandTTL)})
	s.wakeLocked(machine)
	return cmd.ID
}

// pendingLocked drops the machine's expired commands and returns the others.
// s.mu must be held.
func pendingLocked(l *live) []queued {
	now := time.Now()
	return slices.DeleteFunc(l.commands, func(q queued) bool { return now.After(q.expires) })
}
