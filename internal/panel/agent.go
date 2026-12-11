package panel

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"maps"
	"net/http"
	"slices"
	"strconv"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// localAddress is where Velocity reaches the backends on its own machine,
// and where instances listen that Velocity does not reach.
const localAddress = "127.0.0.1"

// watch answers an agent's GET /v1/agent/watch?gen=N&views=V: at once with the
// machine's desired state if it is not gen N, with its views if they are not
// version V, and with any waiting commands; otherwise it holds the request
// until there is news, or answers 204 No Content after the hold, below the
// 60 s at which nginx gives up.
func (s *Server) watch(w http.ResponseWriter, r *http.Request, machine string) {
	query := r.URL.Query()
	have, _ := strconv.ParseInt(query.Get("gen"), 10, 64)
	// An agent from before the views sends no views parameter. It would
	// never take them, and so get them at once again and again.
	takesViews, haveViews := query.Has("views"), query.Get("views")
	timeout := time.NewTimer(s.hold)
	defer timeout.Stop()
	for {
		// Take the channels before reading the database, so a change that
		// commits after the read still wakes this request.
		s.mu.Lock()
		l := s.liveLocked(machine)
		changed, viewsChanged, first := l.changed, s.viewsChanged, !l.answered
		s.mu.Unlock()

		var answer protocol.Watch
		var gen int64
		err := s.db.QueryRowContext(r.Context(), `SELECT gen FROM machines WHERE name = ?`, machine).Scan(&gen)
		if errors.Is(err, sql.ErrNoRows) { // the admin removed the machine while the request waited
			s.mu.Lock()
			delete(s.live, machine)
			s.mu.Unlock()
			writeError(w, http.StatusUnauthorized, "the machine was removed")
			return
		} else if err != nil {
			s.watchFailed(w, r, err)
			return
		}
		// The first answer after the panel starts is complete whatever the
		// gen, so the agent cannot keep anything from before, such as a gen
		// that a restored database happens to reuse.
		if first || gen != have {
			d, err := s.desired(r.Context(), machine)
			if err != nil {
				s.watchFailed(w, r, err)
				return
			}
			answer.Desired = d
		}
		if takesViews {
			v, err := s.views(r.Context(), machine)
			if err != nil {
				s.watchFailed(w, r, err)
				return
			}
			if v.Version != haveViews {
				answer.Views = &v
			}
			if v.Version == "" {
				viewsChanged = nil // the machine reads no views; a change that gives it some touches it
			}
		} else {
			viewsChanged = nil
		}
		s.mu.Lock()
		for _, q := range pendingLocked(l) {
			answer.Commands = append(answer.Commands, q.cmd)
		}
		l.commands = nil // delivered at most once, never retried
		if answer.Desired != nil {
			l.answered = true
		}
		s.mu.Unlock()
		if answer.Desired != nil || len(answer.Commands) > 0 || answer.Views != nil {
			s.seen(machine)
			writeJSON(w, http.StatusOK, answer)
			return
		}
		select {
		case <-changed:
		case <-viewsChanged:
		case <-timeout.C:
			s.seen(machine)
			w.WriteHeader(http.StatusNoContent)
			return
		case <-s.stop:
			w.WriteHeader(http.StatusNoContent)
			return
		case <-r.Context().Done():
			return // the agent went away
		}
	}
}

func (s *Server) watchFailed(w http.ResponseWriter, r *http.Request, err error) {
	if r.Context().Err() == nil {
		s.fail(w, err)
	}
}

// desired reads everything the panel wants on the machine, in one transaction
// so the gen matches the instances.
func (s *Server) desired(ctx context.Context, machine string) (*protocol.Desired, error) {
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return nil, err
	}
	defer tx.Rollback()
	d := &protocol.Desired{Instances: []protocol.Instance{}, Modules: map[string]protocol.Module{}}
	if err := tx.QueryRowContext(ctx, `SELECT gen FROM machines WHERE name = ?`, machine).Scan(&d.Gen); err != nil {
		return nil, err
	}
	network, err := networkSettings(ctx, tx)
	if err != nil {
		return nil, err
	}
	addr, err := loadAddressing(ctx, tx)
	if err != nil {
		return nil, err
	}
	rows, err := tx.QueryContext(ctx, `SELECT i.name, i.component, i.port, i.desired, i.restart, i.gen, i.move_to, i.archive,
			c.module, c.version, c.memory, c.cpu_weight, c.settings, b.manifest
		FROM instances i
		JOIN components c ON c.name = i.component
		JOIN modules b ON b.name = c.module AND b.version = c.version
		WHERE i.machine = ? ORDER BY i.component, LENGTH(i.name), i.name`, machine)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	for rows.Next() {
		var in protocol.Instance
		var moveTo, name, version, settings, manifest string
		if err := rows.Scan(&in.Name, &in.Component, &in.Port, &in.Desired, &in.Restart, &in.Gen, &moveTo, &in.Archive,
			&name, &version, &in.Memory, &in.CPUWeight, &settings, &manifest); err != nil {
			return nil, err
		}
		in.Upload = moveTo != "" // a deleted instance never moves: scale clears its move_to
		in.Module = name + "@" + version
		mod, ok := d.Modules[in.Module]
		if !ok {
			if err := json.Unmarshal([]byte(manifest), &mod); err != nil {
				return nil, err
			}
			d.Modules[in.Module] = mod
		}
		var values map[string]string
		if err := json.Unmarshal([]byte(settings), &values); err != nil {
			return nil, err
		}
		// The network's values win over the module's defaults, and the
		// component's own values over both, as the admin set them there. A
		// setting without a default has no value until it is set, so a
		// server that needs it, such as one with a database password, does
		// not start without it: its placeholder stops the start.
		in.Settings = map[string]string{}
		for key, setting := range mod.Settings {
			if setting.Default != "" {
				in.Settings[key] = setting.Default
			}
		}
		maps.Copy(in.Settings, network)
		maps.Copy(in.Settings, values)
		// Backends listen only where Velocity dials them; the proxy where
		// players connect.
		switch {
		case takesPlayers(mod.Role):
			in.Address = addr.listen(machine)
		case mod.Role == "proxy":
			in.Address, _, _ = bind(component{Settings: values}, mod) // checked when the component changed
		default:
			in.Address = localAddress
		}
		d.Instances = append(d.Instances, in)
	}
	return d, rows.Err()
}

// report takes an agent's POST /v1/agent/report. Instance states stay in
// memory only, since agents send them again after a panel restart; the
// machine's facts go to the database when they change.
func (s *Server) report(w http.ResponseWriter, r *http.Request, machine string) {
	var rep protocol.Report
	// Unknown fields are ignored here, as a newer agent may send more.
	if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, 1<<20)).Decode(&rep); err != nil {
		writeError(w, http.StatusBadRequest, "bad report: "+err.Error())
		return
	}
	facts, err := json.Marshal(rep.Facts)
	if err != nil {
		s.fail(w, err)
		return
	}
	var own []string // the machine's instances, the only ones its events may speak for
	if len(rep.Events) > 0 {
		if own, err = rowsOf(r.Context(), s.db, scanOne[string], `SELECT name FROM instances WHERE machine = ?`, machine); err != nil {
			s.fail(w, err)
			return
		}
	}
	s.mu.Lock()
	l := s.liveLocked(machine)
	news := false // for the modes on demand
	for _, ev := range rep.Events {
		if slices.Contains(own, ev.Instance) {
			s.eventLocked(l, ev)
			news = news || ev.Kind == demandEvent
		}
	}
	rep.Events = nil
	if !l.reported || !sameForViews(l.report, rep) {
		s.wakeViewsLocked()
		news = true
	}
	l.report, l.reported = rep, true
	newFacts := l.facts != string(facts)
	s.mu.Unlock()
	if news {
		s.pokeOnDemand()
	}

	var gone, runs []string
	for _, in := range rep.Instances {
		switch in.State {
		case protocol.Deleted:
			gone = append(gone, in.Name)
		case protocol.Running:
			runs = append(runs, in.Name)
		}
	}
	// The folders of moved instances, which the panel keeps until each runs
	// on its new machine, whose agent unpacked it before the start (move.go).
	var pending map[string]string
	if len(gone) > 0 || len(runs) > 0 {
		if pending, err = s.archives(r.Context(), machine); err != nil {
			s.fail(w, err)
			return
		}
	}
	var unpacked []string
	for _, name := range runs {
		if pending[name] != "" {
			unpacked = append(unpacked, name)
		}
	}
	if newFacts || len(gone) > 0 || len(unpacked) > 0 {
		var forgotten, cleared []string
		err := s.change(r.Context(), func(tx *sql.Tx, touch func(string)) error {
			if newFacts {
				if _, err := tx.ExecContext(r.Context(), `UPDATE machines SET facts = ? WHERE name = ?`, string(facts), machine); err != nil {
					return err
				}
			}
			// The panel forgets an instance its agent reports gone, but only
			// one that was meant to go and runs on this machine.
			for _, name := range gone {
				res, err := tx.ExecContext(r.Context(), `DELETE FROM instances WHERE name = ? AND machine = ? AND desired = ?`,
					name, machine, protocol.Deleted)
				if err != nil {
					return err
				}
				if n, err := res.RowsAffected(); err != nil {
					return err
				} else if n > 0 {
					touch(machine)
					forgotten = append(forgotten, name)
				}
			}
			// The last instance of a removed component takes it along.
			if len(forgotten) > 0 {
				if err := forgetRemoved(r.Context(), tx); err != nil {
					return err
				}
			}
			for _, name := range unpacked {
				res, err := tx.ExecContext(r.Context(), `UPDATE instances SET archive = '', gen = gen + 1 WHERE name = ? AND machine = ? AND archive = ?`,
					name, machine, pending[name])
				if err != nil {
					return err
				}
				if n, err := res.RowsAffected(); err != nil {
					return err
				} else if n > 0 {
					touch(machine)
					cleared = append(cleared, name)
				}
			}
			return nil
		})
		if err != nil {
			s.answer(w, err)
			return
		}
		s.mu.Lock()
		if newFacts {
			l.facts = string(facts)
		}
		for _, name := range forgotten {
			delete(s.consoles, name)
		}
		s.mu.Unlock()
		for _, name := range append(forgotten, cleared...) {
			if sum := pending[name]; sum != "" {
				s.dropArchive(r.Context(), sum)
			}
		}
	}
	w.WriteHeader(http.StatusNoContent)
}

// The kinds of event that raise a notice (architecture, section 5.4), and
// demand, which starts an instance of a mode on demand for the players who
// wait for it.
const (
	connFailed   = "conn_failed"
	loginRefused = "login_refused"
	recovered    = "recovered"
	demandEvent  = "demand"
)

// eventLocked takes one event from a base, which the panel logs. A failed
// connection or a refused login opens a problem until a recovered event from
// the same instance closes it, or eventShown passes without another. A
// demand counts for demandShown. s.mu must be held.
func (s *Server) eventLocked(l *live, ev protocol.Event) {
	switch ev.Kind {
	case connFailed, loginRefused:
		key := problemKey(ev.Instance, ev.Kind, ev.Target)
		if _, open := l.problems[key]; !open {
			s.log.Info("event", "instance", ev.Instance, "kind", ev.Kind, "target", ev.Target, "address", ev.Address, "reason", ev.Reason)
		}
		l.problems[key] = ev
	case recovered:
		delete(l.problems, problemKey(ev.Instance, ev.Of, ev.Target))
		s.log.Info("event", "instance", ev.Instance, "kind", ev.Kind, "of", ev.Of, "target", ev.Target)
	case demandEvent:
		if s.demand[ev.Target].players != ev.Players {
			s.log.Info("event", "instance", ev.Instance, "kind", ev.Kind, "target", ev.Target, "players", ev.Players)
		}
		s.demand[ev.Target] = demand{ev.Players, time.Now()}
	default: // kinds a newer base sends
		s.log.Info("event", "instance", ev.Instance, "kind", ev.Kind, "target", ev.Target, "players", ev.Players)
	}
}

func problemKey(instance, kind, target string) string {
	return instance + "\x00" + kind + "\x00" + target
}
