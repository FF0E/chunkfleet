package panel

import (
	"context"
	"database/sql"
	"errors"
	"net/http"
	"os"
	"slices"
	"strings"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// Moving a kept instance to another machine with its folder, as
// section 10 of the architecture describes it. The admin names the machine; the
// instance stops where it is, and its agent sends its folder to the panel as
// a tar archive (upload).
// The panel keeps the archive in its file store and gives the instance its
// new machine, a port there, and the archive, which that machine's agent
// unpacks before the instance's first start there. Once the instance runs on
// its new machine, the panel drops the archive. Machines never talk to each
// other, so the folder passes through the panel. A move waits while the old
// machine is away, and the folder it leaves there stays, as a deleted kept
// instance's does, for the admin to remove by hand.

func (s *Server) moveInstance(w http.ResponseWriter, r *http.Request) {
	var in struct {
		Machine string `json:"machine"`
	}
	if !readJSON(w, r, &in) {
		return
	}
	v, err := s.move(r.Context(), r.PathValue("name"), in.Machine)
	if err != nil {
		s.answer(w, err)
		return
	}
	writeJSON(w, http.StatusOK, v)
}

// move moves a kept instance to the machine to, and returns the instance as
// it is afterwards. Named its own machine, it calls off a move that waits for
// the folder. An instance that has not run since it moved has its folder in
// the panel still, so it moves at once, without an upload.
func (s *Server) move(ctx context.Context, name, to string) (instanceView, error) {
	var v instanceView
	err := s.change(ctx, func(tx *sql.Tx, touch func(string)) error {
		var archive string
		err := tx.QueryRowContext(ctx, `SELECT `+instanceColumns+`, archive FROM instances WHERE name = ?`, name).Scan(
			&v.Name, &v.Component, &v.Machine, &v.Port, &v.Desired, &v.Restart, &v.Gen, &v.MoveTo, &archive)
		if errors.Is(err, sql.ErrNoRows) {
			return errorf(http.StatusNotFound, "no instance %q", name)
		} else if err != nil {
			return err
		}
		if v.Desired == protocol.Deleted {
			return errorf(http.StatusConflict, "instance %s is being deleted", v.Name)
		}
		c, err := loadComponent(ctx, tx, v.Component)
		if err != nil {
			return err
		}
		bp, err := loadBlueprint(ctx, tx, c.Blueprint, c.Version)
		if err != nil {
			return err
		}
		if !bp.Kept {
			return errorf(http.StatusBadRequest, "instance %s is a fresh copy at every start, so it never moves; its component starts others where there is room", v.Name)
		}
		if to == v.Machine {
			if v.MoveTo == "" {
				return nil // nothing waits
			}
			v.MoveTo, v.Gen = "", v.Gen+1
			_, err := tx.ExecContext(ctx, `UPDATE instances SET move_to = '', gen = gen + 1 WHERE name = ?`, v.Name)
			touch(v.Machine)
			return err
		}
		if n, err := count(ctx, tx, `SELECT COUNT(*) FROM machines WHERE name = ?`, to); err != nil {
			return err
		} else if n == 0 {
			return errorf(http.StatusBadRequest, "no machine %q", to)
		}
		if len(c.Machines) > 0 && !slices.Contains(c.Machines, to) {
			return errorf(http.StatusConflict, "component %s may run only on the machines %s", c.Name, strings.Join(c.Machines, ", "))
		}
		if archive == "" {
			if port := fixedPort(c, bp); port != 0 {
				if err := portFree(ctx, tx, to, port, v.Name); err != nil {
					return err
				}
			}
			v.MoveTo, v.Gen = to, v.Gen+1
			_, err := tx.ExecContext(ctx, `UPDATE instances SET move_to = ?, gen = gen + 1 WHERE name = ?`, to, v.Name)
			touch(v.Machine)
			return err
		}
		from := v.Machine
		if err := relocate(ctx, tx, &v, c, bp, to, archive); err != nil {
			return err
		}
		touch(from)
		touch(to)
		return nil
	})
	if err != nil {
		return v, err
	}
	s.mu.Lock()
	s.observeLocked(&v)
	s.mu.Unlock()
	return v, nil
}

// relocate gives an instance its new machine, a port there and the archive
// of its folder, which that machine's agent unpacks before the first start.
func relocate(ctx context.Context, tx *sql.Tx, v *instanceView, c component, bp protocol.Blueprint, to, archive string) error {
	port := fixedPort(c, bp)
	var err error
	if port == 0 {
		port, err = freePort(ctx, tx, to)
	} else {
		err = portFree(ctx, tx, to, port, v.Name)
	}
	if err != nil {
		return err
	}
	v.Machine, v.Port, v.MoveTo, v.Gen = to, port, "", v.Gen+1
	_, err = tx.ExecContext(ctx, `UPDATE instances SET machine = ?, port = ?, move_to = '', archive = ?, gen = gen + 1 WHERE name = ?`,
		to, port, archive, v.Name)
	return err
}

// upload takes the folder of an instance that moves, from the agent of the
// machine it leaves, as POST /v1/agent/upload/<instance> with a tar archive,
// and then moves the instance. The folder goes into the file store as it
// arrives, never into memory.
func (s *Server) upload(w http.ResponseWriter, r *http.Request, machine string) {
	ctx, name := r.Context(), r.PathValue("name")
	// Asked before the folder comes, so a stale upload fills no disk.
	var to string
	err := s.db.QueryRowContext(ctx, `SELECT move_to FROM instances WHERE name = ? AND machine = ?`, name, machine).Scan(&to)
	if errors.Is(err, sql.ErrNoRows) || (err == nil && to == "") {
		writeError(w, http.StatusConflict, "no move of "+name+" from this machine waits")
		return
	} else if err != nil {
		s.fail(w, err)
		return
	}
	sum, size, _, err := s.files.put(r.Body)
	if err != nil {
		if ctx.Err() == nil {
			writeError(w, http.StatusBadRequest, "reading the folder: "+err.Error())
		}
		return
	}
	err = s.change(ctx, func(tx *sql.Tx, touch func(string)) error {
		var v instanceView
		err := scanInstance(tx.QueryRowContext(ctx, `SELECT `+instanceColumns+` FROM instances WHERE name = ? AND machine = ?`, name, machine), &v)
		if errors.Is(err, sql.ErrNoRows) || (err == nil && v.MoveTo == "") {
			return errorf(http.StatusConflict, "the move of %s was called off", name)
		} else if err != nil {
			return err
		}
		c, err := loadComponent(ctx, tx, v.Component)
		if err != nil {
			return err
		}
		bp, err := loadBlueprint(ctx, tx, c.Blueprint, c.Version)
		if err != nil {
			return err
		}
		to = v.MoveTo
		if err := relocate(ctx, tx, &v, c, bp, to, sum); err != nil {
			return err
		}
		touch(machine)
		touch(to)
		return nil
	})
	if err != nil {
		s.dropArchive(ctx, sum)
		s.answer(w, err)
		return
	}
	s.log.Info("moved an instance", "instance", name, "from", machine, "to", to, "folder MB", size>>20)
	w.WriteHeader(http.StatusNoContent)
}

// archives returns the folders the panel keeps for the moved instances on a
// machine that have not run there yet, by instance.
func (s *Server) archives(ctx context.Context, machine string) (map[string]string, error) {
	type row struct{ name, archive string }
	rows, err := rowsOf(ctx, s.db, func(rows *sql.Rows, r *row) error { return rows.Scan(&r.name, &r.archive) },
		`SELECT name, archive FROM instances WHERE machine = ? AND archive <> ''`, machine)
	m := map[string]string{}
	for _, r := range rows {
		m[r.name] = r.archive
	}
	return m, err
}

// dropArchive removes a moved folder from the file store once no instance
// needs it.
func (s *Server) dropArchive(ctx context.Context, sum string) {
	if n, err := count(ctx, s.db, `SELECT COUNT(*) FROM instances WHERE archive = ?`, sum); err != nil || n > 0 {
		return
	}
	if err := os.Remove(s.files.path(sum)); err != nil && !errors.Is(err, os.ErrNotExist) {
		s.log.Warn("cannot remove a moved folder from the file store", "file", sum, "err", err)
	}
}
