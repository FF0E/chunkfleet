package panel

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"maps"
	"slices"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// Modes on demand (architecture, section 9). A component whose
// module is fresh runs on demand: its instances come and go with the
// players. The panel keeps its ready count of instances waiting for players,
// starts one more while players wait in Velocity for the mode, never runs
// more than its instance count at once, deletes an instance once its round
// is done or it crashed, since a fresh instance never starts again, and stops
// the idle ones beyond the ready count.

const (
	// demandShown is how long Velocity's demand for a mode counts after its
	// last event. Velocity repeats it every 5 s while players wait, and says
	// 0 once none does.
	demandShown = 15 * time.Second
	// onDemandEvery is how often the panel looks at the modes on demand
	// without news, for the waits that end by themselves.
	onDemandEvery = 5 * time.Second
	// donePhase is the phase a base reports once its round is over.
	donePhase = "done"
)

// demand is how many players wait for a mode, by Velocity's last demand
// event, and when it came.
type demand struct {
	players int
	at      time.Time
}

// runOnDemand looks after the modes on demand until the panel stops: at once
// when something changed, and every onDemandEvery.
func (s *Server) runOnDemand() {
	tick := time.NewTicker(onDemandEvery)
	defer tick.Stop()
	for {
		select {
		case <-s.stop:
			return
		case <-s.onDemandNews:
		case <-tick.C:
		}
		if err := s.onDemand(context.Background()); err != nil {
			s.log.Error("modes on demand", "err", err)
		}
	}
}

// pokeOnDemand asks runOnDemand to look again.
func (s *Server) pokeOnDemand() {
	select {
	case s.onDemandNews <- struct{}{}:
	default:
	}
}

// plan is what onDemand does: the instances to delete, and how many to start
// for each component.
type plan struct {
	gone  []goner
	start map[string]int
}

type goner struct{ name, machine, why string }

// errNothingDone ends a look that could change nothing, so it rolls back and
// wakes no watch, nor itself, which would look again at once, over and over.
var errNothingDone = errors.New("nothing done")

// onDemand deletes and starts instances of the modes on demand as planned.
// The plan is made once without a transaction, so a look that finds nothing
// to do writes nothing and wakes no watch, and again inside one.
func (s *Server) onDemand(ctx context.Context) error {
	if p, err := s.planOnDemand(ctx, s.db); err != nil || (len(p.gone) == 0 && len(p.start) == 0) {
		return err
	}
	free := s.freeMemory()
	err := s.change(ctx, func(tx *sql.Tx, touch func(string)) error {
		p, err := s.planOnDemand(ctx, tx)
		if err != nil {
			return err
		}
		done := len(p.gone)
		for _, g := range p.gone {
			if _, err := tx.ExecContext(ctx, `UPDATE instances SET desired = ?, gen = gen + 1 WHERE name = ?`, protocol.Deleted, g.name); err != nil {
				return err
			}
			touch(g.machine)
			s.log.Info("deleting an instance on demand", "instance", g.name, "why", g.why)
		}
		for _, name := range slices.Sorted(maps.Keys(p.start)) {
			c, err := loadComponent(ctx, tx, name)
			if err != nil {
				return err
			}
			mod, err := loadModule(ctx, tx, c.Module, c.Version)
			if err != nil {
				return err
			}
			for range p.start[name] {
				// A component that has no machine or port to go to is left
				// out, and tried again at the next look.
				var he *httpError
				if err := addInstance(ctx, tx, touch, &c, fixedPort(c, mod), free); errors.As(err, &he) {
					s.log.Warn("cannot start an instance on demand", "component", name, "err", err)
					break
				} else if err != nil {
					return err
				}
				done++
				s.log.Info("starting an instance on demand", "instance", fmt.Sprintf("%s-%d", name, c.next-1))
			}
		}
		if done == 0 {
			return errNothingDone
		}
		return nil
	})
	if errors.Is(err, errNothingDone) {
		return nil
	}
	return err
}

// planOnDemand decides, for each component on demand, which of its instances
// go and how many start, from the database and the agents' last reports, and
// notes since when each instance has had no players.
func (s *Server) planOnDemand(ctx context.Context, q querier) (plan, error) {
	type comp struct {
		name        string
		ready, most int
		closed      bool
	}
	// A removed component's instances are all deleted already, and it starts none.
	comps, err := rowsOf(ctx, q, func(rows *sql.Rows, c *comp) error { return rows.Scan(&c.name, &c.ready, &c.most, &c.closed) },
		`SELECT c.name, c.ready, c.instance_count, c.closed FROM components c JOIN modules ON modules.name = c.module AND modules.version = c.version
		WHERE modules.kept = 0 AND c.removed = 0 ORDER BY c.name`)
	if err != nil || len(comps) == 0 {
		return plan{}, err
	}
	insts, err := rowsOf(ctx, q, func(rows *sql.Rows, b *backend) error {
		return rows.Scan(&b.name, &b.component, &b.machine, &b.desired)
	}, `SELECT i.name, i.component, i.machine, i.desired FROM instances i JOIN components c ON c.name = i.component
		JOIN modules ON modules.name = c.module AND modules.version = c.version
		WHERE modules.kept = 0 AND i.desired <> ? ORDER BY LENGTH(i.name), i.name`, protocol.Deleted)
	if err != nil {
		return plan{}, err
	}
	p := plan{start: map[string]int{}}
	now := time.Now()
	idle := map[string]time.Time{}
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, c := range comps {
		var live, spares int // spares: ready, or on their way
		var extras []backend // idle long enough to stop beyond the ready count, oldest first
		for _, i := range insts {
			if i.component != c.name {
				continue
			}
			live++
			if i.desired != protocol.Running {
				continue // stopped by the admin, which only counts towards the most
			}
			st, known := s.reportedLocked(i)
			switch {
			case !known: // on its way, or on a machine not heard from since the panel started
				spares++
			case st.State == protocol.Crashed:
				p.gone = append(p.gone, goner{i.name, i.machine, "it crashed, and a fresh instance never starts again"})
				live--
			case st.Base != nil && st.Base.Phase == donePhase:
				p.gone = append(p.gone, goner{i.name, i.machine, "its round is done"})
				live--
			case c.closed && !roundRuns(st):
				p.gone = append(p.gone, goner{i.name, i.machine, "its mode is closed, and no round runs there"})
				live--
			case st.State != protocol.Running || st.Base == nil || !st.Base.Ready:
				spares++
			case st.Base.Joinable && st.Base.Players == 0 && !st.Base.NotResponding:
				spares++
				since, ok := s.idle[i.name]
				if !ok {
					since = now
				}
				idle[i.name] = since
				if now.Sub(since) >= s.idleStop {
					extras = append(extras, i)
				}
			}
		}
		// Players who waited while the mode had a spare went there, so
		// only a demand newer than its last spare asks for another, which
		// Velocity's next demand, within 5 s, brings if players still wait.
		// With Velocity and the mode on two machines, the report that the
		// spare took them can reach the panel before Velocity's report that
		// none waits, which would otherwise start one instance too many.
		wanted := c.ready
		if d := s.demand[c.name]; d.players > 0 && now.Sub(d.at) < demandShown && d.at.After(s.spareSeen[c.name]) {
			wanted = max(wanted, 1)
		}
		if c.closed {
			wanted = 0
		}
		if spares > 0 {
			s.spareSeen[c.name] = now
		}
		if n := min(wanted-spares, c.most-live); n > 0 {
			p.start[c.name] = n
		}
		for k := len(extras) - 1; k >= 0 && spares > wanted; k-- { // the newest first, as scale does
			p.gone = append(p.gone, goner{extras[k].name, extras[k].machine, "it waited without players beyond the ready count"})
			spares--
		}
	}
	s.idle = idle
	return p, nil
}

// roundRuns reports whether a round runs on an instance: it has players and
// takes no new ones, which a mode's base reports once its round starts. A
// closed mode keeps only these, and its players in a waiting room go to the
// lobby.
func roundRuns(st protocol.InstanceStatus) bool {
	return st.State == protocol.Running && st.Base != nil && st.Base.Ready && !st.Base.Joinable && st.Base.Players > 0
}

// reportedLocked returns an instance's state in its machine's last report,
// and whether the report holds it. s.mu must be held.
func (s *Server) reportedLocked(b backend) (protocol.InstanceStatus, bool) {
	l := s.live[b.machine]
	if l == nil || !l.reported {
		return protocol.InstanceStatus{}, false
	}
	k := slices.IndexFunc(l.report.Instances, func(st protocol.InstanceStatus) bool { return st.Name == b.name })
	if k < 0 {
		return protocol.InstanceStatus{}, false
	}
	return l.report.Instances[k], true
}
