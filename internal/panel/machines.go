package panel

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"slices"
	"strings"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

type machineView struct {
	Name     string          `json:"name"`
	PortMin  int             `json:"port_min"`
	PortMax  int             `json:"port_max"`
	TakesNew bool            `json:"takes_new"`
	Gen      int64           `json:"gen"`
	Online   bool            `json:"online"`
	LastSeen *time.Time      `json:"last_seen,omitempty"`
	Facts    json.RawMessage `json:"facts"`
	// Address is where Velocity dials the machine's servers that take
	// players (architecture, section 5.3), empty while it has none.
	Address string `json:"address,omitempty"`
	// Metrics are from the agent's last report, while the machine is online.
	Metrics *protocol.Metrics `json:"metrics,omitempty"`
	// Token is set only in the answer that adds the machine. The panel keeps
	// just its hash, so it can never show it again.
	Token string `json:"token,omitempty"`
}

func (s *Server) addMachine(w http.ResponseWriter, r *http.Request) {
	var in struct {
		Name    string `json:"name"`
		PortMin int    `json:"port_min"`
		PortMax int    `json:"port_max"`
	}
	if !readJSON(w, r, &in) {
		return
	}
	m, err := s.newMachine(r.Context(), in.Name, in.PortMin, in.PortMax)
	if err != nil {
		s.answer(w, err)
		return
	}
	writeJSON(w, http.StatusCreated, m)
}

// The ports a new machine gives its instances unless the admin picks others,
// 30066 and up as before the panel.
const defaultPortMin, defaultPortMax = 30066, 30999

// newMachine adds a machine and returns it with its token, which the panel
// can show only this once. Ports left at 0 take the default range.
func (s *Server) newMachine(ctx context.Context, name string, portMin, portMax int) (machineView, error) {
	if portMin == 0 {
		portMin = defaultPortMin
	}
	if portMax == 0 {
		portMax = defaultPortMax
	}
	if !validName(name) {
		return machineView{}, errorf(http.StatusBadRequest, "name must be lowercase words joined by hyphens, at most 32 characters")
	}
	if portMin < 1 || portMax > 65535 || portMin > portMax {
		return machineView{}, errorf(http.StatusBadRequest, "port_min and port_max must lie within 1 to 65535, port_min first")
	}
	token := newToken()
	hash, _ := tokenHash(token)
	err := s.change(ctx, func(tx *sql.Tx, _ func(string)) error {
		n, err := count(ctx, tx, `SELECT COUNT(*) FROM machines WHERE name = ?`, name)
		if err != nil {
			return err
		}
		if n > 0 {
			return errorf(http.StatusConflict, "machine %s exists", name)
		}
		_, err = tx.ExecContext(ctx, `INSERT INTO machines (name, token_hash, port_min, port_max, facts) VALUES (?, ?, ?, ?, '{}')`,
			name, hash, portMin, portMax)
		return err
	})
	if err != nil {
		return machineView{}, err
	}
	return machineView{Name: name, PortMin: portMin, PortMax: portMax, TakesNew: true, Gen: 1, Facts: json.RawMessage("{}"), Token: token}, nil
}

// AddMachine adds a machine with the default ports straight to the database
// and returns its token, for chunkfleet add-machine, with which the install
// script sets up the agent on the panel's own machine. A running panel finds
// the machine there when its agent first asks.
func AddMachine(db *sql.DB, name string) (string, error) {
	if !validName(name) {
		return "", errors.New("a machine's name must be lowercase words joined by hyphens, at most 32 characters")
	}
	var n int
	if err := db.QueryRow(`SELECT COUNT(*) FROM machines WHERE name = ?`, name).Scan(&n); err != nil {
		return "", err
	}
	if n > 0 {
		return "", fmt.Errorf("the panel already has a machine named %s", name)
	}
	token := newToken()
	hash, _ := tokenHash(token)
	_, err := db.Exec(`INSERT INTO machines (name, token_hash, port_min, port_max, facts) VALUES (?, ?, ?, ?, '{}')`,
		name, hash, defaultPortMin, defaultPortMax)
	return token, err
}

func (s *Server) deleteMachine(w http.ResponseWriter, r *http.Request) {
	if err := s.removeMachine(r.Context(), r.PathValue("name")); err != nil {
		s.answer(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// removeMachine removes a machine with its instances, which revokes its
// token, so its agent stops its servers and keeps their folders
// (architecture, section 8). A kept component's instance count drops by the
// instances it had there, so none starts again elsewhere, with an empty
// folder, unless the admin raises it; a mode on demand starts its instances
// elsewhere as players need them. A component whose machines name it keeps
// the machine, since leaving it out could empty the list, which means every
// machine.
func (s *Server) removeMachine(ctx context.Context, name string) error {
	var gone, archives []string
	err := s.change(ctx, func(tx *sql.Tx, touch func(string)) error {
		if n, err := count(ctx, tx, `SELECT COUNT(*) FROM machines WHERE name = ?`, name); err != nil {
			return err
		} else if n == 0 {
			return errorf(http.StatusNotFound, "no machine %q", name)
		}
		names, err := rowsOf(ctx, tx, scanOne[string], `SELECT name FROM components ORDER BY name`)
		if err != nil {
			return err
		}
		for _, n := range names {
			c, err := loadComponent(ctx, tx, n)
			if err != nil {
				return err
			}
			if slices.Contains(c.Machines, name) {
				return errorf(http.StatusConflict, "component %s may run only on the machines %s; take %s out of them first",
					c.Name, strings.Join(c.Machines, ", "), name)
			}
		}
		// A move to the machine is called off, so the instance stays where
		// it is and starts again there.
		movers, err := rowsOf(ctx, tx, scanOne[string], `SELECT machine FROM instances WHERE move_to = ?`, name)
		if err != nil {
			return err
		}
		for _, m := range movers {
			touch(m)
		}
		if _, err := tx.ExecContext(ctx, `UPDATE instances SET move_to = '', gen = gen + 1 WHERE move_to = ?`, name); err != nil {
			return err
		}
		type lost struct {
			name, component, desired, archive string
			kept                              bool
		}
		insts, err := rowsOf(ctx, tx, func(rows *sql.Rows, i *lost) error {
			return rows.Scan(&i.name, &i.component, &i.desired, &i.archive, &i.kept)
		}, `SELECT i.name, i.component, i.desired, i.archive, modules.kept FROM instances i JOIN components c ON c.name = i.component
			JOIN modules ON modules.name = c.module AND modules.version = c.version WHERE i.machine = ?`, name)
		if err != nil {
			return err
		}
		for _, i := range insts {
			gone = append(gone, i.name)
			if i.archive != "" {
				archives = append(archives, i.archive)
			}
			if i.kept && i.desired != protocol.Deleted {
				if _, err := tx.ExecContext(ctx, `UPDATE components SET instance_count = instance_count - 1 WHERE name = ?`, i.component); err != nil {
					return err
				}
			}
		}
		if _, err := tx.ExecContext(ctx, `DELETE FROM instances WHERE machine = ?`, name); err != nil {
			return err
		}
		if err := forgetRemoved(ctx, tx); err != nil {
			return err
		}
		if _, err := tx.ExecContext(ctx, `DELETE FROM machines WHERE name = ?`, name); err != nil {
			return err
		}
		touch(name) // its agent's held watch wakes, and hears that the token is gone
		return nil
	})
	if err != nil {
		return err
	}
	s.mu.Lock()
	delete(s.live, name)
	for _, i := range gone {
		delete(s.consoles, i)
	}
	s.mu.Unlock()
	for _, sum := range archives {
		s.dropArchive(ctx, sum)
	}
	s.log.Info("machine removed", "machine", name, "instances", gone)
	return nil
}

func (s *Server) listMachines(w http.ResponseWriter, r *http.Request) {
	list, err := s.machines(r.Context())
	if err != nil {
		s.fail(w, err)
		return
	}
	writeJSON(w, http.StatusOK, list)
}

// machines lists the machines with what the panel knows of them in memory.
func (s *Server) machines(ctx context.Context) ([]machineView, error) {
	list, err := rowsOf(ctx, s.db, func(rows *sql.Rows, m *machineView) error {
		var facts string
		err := rows.Scan(&m.Name, &m.PortMin, &m.PortMax, &m.TakesNew, &m.Gen, &facts)
		m.Facts = json.RawMessage(facts)
		return err
	}, `SELECT name, port_min, port_max, takes_new, gen, facts FROM machines ORDER BY name`)
	if err != nil {
		return nil, err
	}
	addr, err := loadAddressing(ctx, s.db)
	if err != nil {
		return nil, err
	}
	s.mu.Lock()
	for i := range list {
		list[i].Address = addr.address(list[i].Name)
		online, seen := s.onlineLocked(list[i].Name)
		list[i].Online = online
		if !seen.IsZero() {
			seen = seen.UTC()
			list[i].LastSeen = &seen
		}
		if online {
			m := s.live[list[i].Name].report.Metrics
			list[i].Metrics = &m
		}
	}
	s.mu.Unlock()
	return list, nil
}
