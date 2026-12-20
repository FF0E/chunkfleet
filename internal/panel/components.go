package panel

import (
	"cmp"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"maps"
	"net"
	"net/http"
	"regexp"
	"slices"
	"strconv"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

var numberRe = regexp.MustCompile(`-[0-9]+$`)

// validComponentName also refuses a name that ends in a number, such as
// "bedwars-2": it could clash with an instance of "bedwars", and both kinds of
// name become server names in Velocity.
func validComponentName(s string) bool { return validName(s) && !numberRe.MatchString(s) }

type component struct {
	Name      string   `json:"name"`
	Module    string   `json:"module"`
	Version   string   `json:"version"`
	Memory    int      `json:"memory"` // MB
	CPUWeight int      `json:"cpu_weight"`
	Machines  []string `json:"machines"`  // where its instances may go; empty for anywhere
	Instances int      `json:"instances"` // how many instances it runs; on demand, the most at once
	// Ready is how many instances of a component on demand, one whose
	// module is fresh, wait for players; always 0 for a kept one.
	Ready int `json:"ready"`
	// Port pins the port of its instances; 0 takes the lowest free port of
	// the machine's range. A proxy's port comes from its bind setting.
	Port int `json:"port"`
	// Settings are the component's own values, which win over the
	// module's defaults. Answers show secret ones masked.
	Settings map[string]string `json:"settings"`
	// Closed is a mode out of the lobby's menu and Velocity's view, which
	// takes no new players: on demand, only its instances whose round runs
	// stay, until the round ends.
	Closed bool `json:"closed"`
	// Removed is a component on its way out, which goes once its agents
	// report its instances gone.
	Removed bool `json:"removed"`
	next    int  // the number of its next instance
}

// componentChange holds what the admin may change on a component. A field
// left out stays as it is, and so does every setting left out: only the
// settings named change. An empty value or null clears one, so the network's
// value or the module's default applies again, and the mask keeps a secret.
type componentChange struct {
	Version   *string            `json:"version"`
	Memory    *int               `json:"memory"`
	CPUWeight *int               `json:"cpu_weight"`
	Machines  *[]string          `json:"machines"`
	Instances *int               `json:"instances"`
	Ready     *int               `json:"ready"`
	Port      *int               `json:"port"`
	Settings  *map[string]string `json:"settings"`
	Closed    *bool              `json:"closed"`
}

// apply checks the change and makes it on c, and returns the module
// version c then uses. c gets its own settings map, so the caller's copy of
// the old settings stays as it was.
func (ch componentChange) apply(ctx context.Context, tx *sql.Tx, c *component) (protocol.Module, error) {
	if ch.Version != nil {
		c.Version = *ch.Version
	}
	if ch.Memory != nil {
		c.Memory = *ch.Memory
	}
	if ch.CPUWeight != nil {
		c.CPUWeight = *ch.CPUWeight
	}
	if ch.Machines != nil {
		c.Machines = *ch.Machines
	}
	if ch.Instances != nil {
		c.Instances = *ch.Instances
	}
	if ch.Ready != nil {
		c.Ready = *ch.Ready
	}
	if ch.Port != nil {
		c.Port = *ch.Port
	}
	if ch.Closed != nil {
		c.Closed = *ch.Closed
	}
	settings := maps.Clone(c.Settings)
	if settings == nil {
		settings = map[string]string{}
	}
	if ch.Settings != nil {
		// JSON's null arrives as an empty value.
		for name, v := range *ch.Settings {
			switch v {
			case mask:
				// Answers show secrets masked, so a form that sends back
				// every setting as it got it leaves the secrets alone.
			case "":
				delete(settings, name)
			default:
				settings[name] = v
			}
		}
	}
	c.Settings = settings
	if c.Machines == nil {
		c.Machines = []string{}
	}
	switch {
	case c.Memory <= 0:
		return protocol.Module{}, errorf(http.StatusBadRequest, "memory must be above 0 MB")
	case c.CPUWeight < 1 || c.CPUWeight > 10000:
		return protocol.Module{}, errorf(http.StatusBadRequest, "cpu_weight must be 1 to 10000, as in systemd")
	case c.Instances < 0:
		return protocol.Module{}, errorf(http.StatusBadRequest, "instances cannot be below 0")
	case c.Ready < 0 || c.Ready > c.Instances:
		return protocol.Module{}, errorf(http.StatusBadRequest, "ready must be 0 to instances, the most a component on demand runs at once")
	case c.Port < 0 || c.Port > 65535:
		return protocol.Module{}, errorf(http.StatusBadRequest, "port must be 1 to 65535, or 0 for a free port of the machine's range")
	}
	for _, m := range c.Machines {
		n, err := count(ctx, tx, `SELECT COUNT(*) FROM machines WHERE name = ?`, m)
		if err != nil {
			return protocol.Module{}, err
		}
		if n == 0 {
			return protocol.Module{}, errorf(http.StatusBadRequest, "no machine %q", m)
		}
	}
	for name := range c.Settings {
		if !validSetting(name) {
			return protocol.Module{}, errorf(http.StatusBadRequest, "setting %q: names are lowercase words joined by hyphens", name)
		}
	}
	if v, ok := c.Settings[menuOrder]; ok {
		if _, err := strconv.Atoi(v); err != nil {
			return protocol.Module{}, errorf(http.StatusBadRequest, "%s must be a whole number, which places the mode in the lobby's menu", menuOrder)
		}
	}
	mod, err := loadModule(ctx, tx, c.Module, c.Version)
	if err != nil {
		return mod, err
	}
	if mod.Kept && c.Ready != 0 {
		return mod, errorf(http.StatusBadRequest, "ready is for a component on demand, whose module is fresh (kept = false); this one runs all its instances")
	}
	if c.Closed && mod.Role != "mode" {
		return mod, errorf(http.StatusBadRequest, "only a mode closes, since players land in a lobby and come through the proxy; a %s can be removed", mod.Role)
	}
	if mod.Role == "proxy" {
		// One proxy, so the network has one forwarding secret.
		other, err := proxyName(ctx, tx)
		if err != nil {
			return mod, err
		}
		if other != "" && other != c.Name {
			return mod, errorf(http.StatusConflict, "the network has a proxy already, %s; a second proxy comes later", other)
		}
		// The panel makes the forwarding secret, and a new one when the
		// admin clears it.
		if c.Settings[forwardingSecret] == "" {
			c.Settings[forwardingSecret] = newSecret()
		}
		if c.Port != 0 {
			return mod, errorf(http.StatusBadRequest, "a proxy takes its port from its bind setting, so it cannot pin one")
		}
		if _, _, err := bind(*c, mod); err != nil {
			return mod, err
		}
		if err := checkAddressSettings(*c, mod); err != nil {
			return mod, err
		}
	}
	return mod, nil
}

// bind returns the address and port a proxy listens on: its bind setting,
// where players connect. The public port never comes from the range of
// ports for backends.
func bind(c component, mod protocol.Module) (string, int, error) {
	v, ok := c.Settings["bind"]
	if !ok {
		v = mod.Settings["bind"].Default
	}
	host, p, err := net.SplitHostPort(v)
	port, perr := strconv.Atoi(p)
	if err != nil || perr != nil || host == "" || port < 1 || port > 65535 {
		return "", 0, errorf(http.StatusBadRequest, "a proxy's bind setting must be the address and port players connect to, such as 0.0.0.0:25565")
	}
	return host, port, nil
}

// fixedPort returns the port every instance of the component listens on: a
// proxy's from its bind setting, or the port the component pins. 0 means
// each instance takes a free port of its machine's range.
func fixedPort(c component, mod protocol.Module) int {
	if mod.Role == "proxy" {
		_, port, _ := bind(c, mod) // checked by apply
		return port
	}
	return c.Port
}

func (s *Server) addComponent(w http.ResponseWriter, r *http.Request) {
	var in struct {
		Name   string `json:"name"`
		Module string `json:"module"`
		componentChange
	}
	if !readJSON(w, r, &in) {
		return
	}
	c, mod, err := s.newComponent(r.Context(), in.Name, in.Module, in.componentChange)
	if err != nil {
		s.answer(w, err)
		return
	}
	writeJSON(w, http.StatusCreated, masked(c, mod))
}

// newComponent creates a component with its instances. The change holds its
// version, which it needs, and anything else that differs from the defaults.
func (s *Server) newComponent(ctx context.Context, name, moduleName string, ch componentChange) (c component, mod protocol.Module, err error) {
	if !validComponentName(name) {
		return c, mod, errorf(http.StatusBadRequest, "name must be lowercase words joined by hyphens, at most 32 characters, not ending in a number")
	}
	if ch.Version == nil {
		return c, mod, errorf(http.StatusBadRequest, "version is missing")
	}
	free := s.freeMemory()
	err = s.change(ctx, func(tx *sql.Tx, touch func(string)) error {
		n, err := count(ctx, tx, `SELECT COUNT(*) FROM components WHERE name = ?`, name)
		if err != nil {
			return err
		}
		if n > 0 {
			return errorf(http.StatusConflict, "component %s exists, or is on its way out until its instances are gone", name)
		}
		next := 1
		err = tx.QueryRowContext(ctx, `SELECT next_number FROM removed_components WHERE name = ?`, name).Scan(&next)
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return err
		}
		// The module's memory is the default.
		if mod, err = loadModule(ctx, tx, moduleName, *ch.Version); err != nil {
			return err
		}
		before, err := proxySecret(ctx, tx)
		if err != nil {
			return err
		}
		c = component{Name: name, Module: moduleName, Memory: mod.Memory, CPUWeight: 100, Instances: 1, next: next}
		if mod, err = ch.apply(ctx, tx, &c); err != nil {
			return err
		}
		// A component on demand keeps one instance ready unless it says
		// otherwise, so its players need not wait while one starts.
		if ch.Ready == nil && !mod.Kept && c.Instances > 0 {
			c.Ready = 1
		}
		machines, _ := json.Marshal(c.Machines)
		settings, _ := json.Marshal(c.Settings)
		_, err = tx.ExecContext(ctx, `INSERT INTO components (name, module, version, memory, cpu_weight, allowed_machines, instance_count, ready, port, settings, closed, next_number)
			VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`, c.Name, c.Module, c.Version, c.Memory, c.CPUWeight, string(machines), c.Instances, c.Ready, c.Port, string(settings), c.Closed, c.next)
		if err != nil {
			return err
		}
		if err := scale(ctx, tx, touch, &c, mod, fixedPort(c, mod), free); err != nil {
			return err
		}
		return secretChanged(ctx, tx, touch, before)
	})
	return c, mod, err
}

func (s *Server) changeComponent(w http.ResponseWriter, r *http.Request) {
	var in componentChange
	if !readJSON(w, r, &in) {
		return
	}
	c, mod, err := s.updateComponent(r.Context(), r.PathValue("name"), in)
	if err != nil {
		s.answer(w, err)
		return
	}
	writeJSON(w, http.StatusOK, masked(c, mod))
}

// updateComponent makes a change to a component, and returns the component
// and its module as they are afterwards.
func (s *Server) updateComponent(ctx context.Context, name string, ch componentChange) (c component, mod protocol.Module, err error) {
	free := s.freeMemory()
	err = s.change(ctx, func(tx *sql.Tx, touch func(string)) error {
		var err error
		if c, err = loadComponent(ctx, tx, name); err != nil {
			return err
		}
		if c.Removed {
			return errorf(http.StatusConflict, "component %s is on its way out, until its instances are gone", name)
		}
		old := c
		before, err := proxySecret(ctx, tx)
		if err != nil {
			return err
		}
		if mod, err = ch.apply(ctx, tx, &c); err != nil {
			return err
		}
		machines, _ := json.Marshal(c.Machines)
		settings, _ := json.Marshal(c.Settings)
		_, err = tx.ExecContext(ctx, `UPDATE components SET version = ?, memory = ?, cpu_weight = ?, allowed_machines = ?, instance_count = ?, ready = ?, port = ?, settings = ?, closed = ?
			WHERE name = ?`, c.Version, c.Memory, c.CPUWeight, string(machines), c.Instances, c.Ready, c.Port, string(settings), c.Closed, c.Name)
		if err != nil {
			return err
		}
		// A new fixed port moves the live instances there. Without one they
		// keep the ports they have.
		fixed := fixedPort(c, mod)
		moved := false
		if fixed != 0 {
			live, err := liveInstances(ctx, tx, c.Name)
			if err != nil {
				return err
			}
			for _, i := range live {
				if i.port == fixed {
					continue
				}
				if err := portFree(ctx, tx, i.machine, fixed, i.name); err != nil {
					return err
				}
				if _, err := tx.ExecContext(ctx, `UPDATE instances SET port = ? WHERE name = ?`, fixed, i.name); err != nil {
					return err
				}
				moved = true
			}
		}
		// These fields are part of every instance's desired state, so each
		// live instance changes with them. The others only matter for new ones.
		if moved || c.Version != old.Version || c.Memory != old.Memory || c.CPUWeight != old.CPUWeight || !maps.Equal(c.Settings, old.Settings) {
			live, err := liveInstances(ctx, tx, c.Name)
			if err != nil {
				return err
			}
			for _, i := range live {
				touch(i.machine)
			}
			if _, err := tx.ExecContext(ctx, `UPDATE instances SET gen = gen + 1 WHERE component = ? AND desired <> ?`, c.Name, protocol.Deleted); err != nil {
				return err
			}
		}
		if err := scale(ctx, tx, touch, &c, mod, fixed, free); err != nil {
			return err
		}
		return secretChanged(ctx, tx, touch, before)
	})
	return c, mod, err
}

func loadComponent(ctx context.Context, q querier, name string) (component, error) {
	var c component
	var machines, settings string
	err := q.QueryRowContext(ctx, `SELECT name, module, version, memory, cpu_weight, allowed_machines, instance_count, ready, port, settings, closed, removed, next_number
		FROM components WHERE name = ?`, name).Scan(&c.Name, &c.Module, &c.Version, &c.Memory, &c.CPUWeight, &machines, &c.Instances, &c.Ready, &c.Port, &settings, &c.Closed, &c.Removed, &c.next)
	if errors.Is(err, sql.ErrNoRows) {
		return c, errorf(http.StatusNotFound, "no component %q", name)
	} else if err != nil {
		return c, err
	}
	if err := json.Unmarshal([]byte(machines), &c.Machines); err != nil {
		return c, err
	}
	return c, json.Unmarshal([]byte(settings), &c.Settings)
}

// deleteComponent answers 204 when the component is gone, and 202 with it
// while its instances go.
func (s *Server) deleteComponent(w http.ResponseWriter, r *http.Request) {
	name := r.PathValue("name")
	gone, err := s.removeComponent(r.Context(), name)
	if err != nil {
		s.answer(w, err)
		return
	}
	var d componentDetail
	if !gone {
		d, err = s.componentDetail(r.Context(), name)
		var he *httpError
		if errors.As(err, &he) && he.status == http.StatusNotFound {
			gone = true // its last instance went meanwhile
		} else if err != nil {
			s.fail(w, err)
			return
		}
	}
	if gone {
		w.WriteHeader(http.StatusNoContent)
		return
	}
	writeJSON(w, http.StatusAccepted, d)
}

// removeComponent removes a component: its instances go, their players to
// the lobby first, and the component itself once its agents report them gone.
// A kept instance's folder stays on its machine, as with any deleted
// instance, and the module stays. It reports whether the component is gone
// already, as one without instances is.
func (s *Server) removeComponent(ctx context.Context, name string) (gone bool, err error) {
	err = s.change(ctx, func(tx *sql.Tx, touch func(string)) error {
		if _, err := loadComponent(ctx, tx, name); err != nil {
			return err
		}
		if _, err := tx.ExecContext(ctx, `UPDATE components SET removed = 1 WHERE name = ?`, name); err != nil {
			return err
		}
		live, err := liveInstances(ctx, tx, name)
		if err != nil {
			return err
		}
		for _, i := range live {
			if _, err := tx.ExecContext(ctx, `UPDATE instances SET desired = ?, move_to = '', gen = gen + 1 WHERE name = ?`, protocol.Deleted, i.name); err != nil {
				return err
			}
			touch(i.machine)
		}
		if err := forgetRemoved(ctx, tx); err != nil {
			return err
		}
		n, err := count(ctx, tx, `SELECT COUNT(*) FROM components WHERE name = ?`, name)
		gone = n == 0
		return err
	})
	if err == nil {
		s.log.Info("component removed", "component", name, "gone", gone)
	}
	return gone, err
}

// forgetRemoved deletes the removed components whose instances are all
// gone, and keeps the number each would have given its next instance, for a
// component made again under its name.
func forgetRemoved(ctx context.Context, tx *sql.Tx) error {
	type done struct {
		name string
		next int
	}
	list, err := rowsOf(ctx, tx, func(rows *sql.Rows, d *done) error { return rows.Scan(&d.name, &d.next) },
		`SELECT name, next_number FROM components c WHERE removed = 1 AND NOT EXISTS (SELECT 1 FROM instances i WHERE i.component = c.name)`)
	if err != nil {
		return err
	}
	for _, d := range list {
		if _, err := tx.ExecContext(ctx, `REPLACE INTO removed_components (name, next_number) VALUES (?, ?)`, d.name, d.next); err != nil {
			return err
		}
		if _, err := tx.ExecContext(ctx, `DELETE FROM components WHERE name = ?`, d.name); err != nil {
			return err
		}
	}
	return nil
}

func (s *Server) listComponents(w http.ResponseWriter, r *http.Request) {
	list, err := s.components(r.Context())
	if err != nil {
		s.fail(w, err)
		return
	}
	writeJSON(w, http.StatusOK, list)
}

// components lists the components, with secret settings masked.
func (s *Server) components(ctx context.Context) ([]component, error) {
	names, err := rowsOf(ctx, s.db, scanOne[string], `SELECT name FROM components ORDER BY name`)
	if err != nil {
		return nil, err
	}
	list := []component{}
	for _, name := range names {
		c, err := loadComponent(ctx, s.db, name)
		if err != nil {
			return nil, err
		}
		mod, err := loadModule(ctx, s.db, c.Module, c.Version)
		if err != nil {
			return nil, err
		}
		list = append(list, masked(c, mod))
	}
	return list, nil
}

// componentDetail is a component as its page in the web app shows it: with
// whether it runs on demand, its module's versions, and a field for each
// setting.
type componentDetail struct {
	component                // with secrets masked
	Role      string         `json:"role"`      // its module's role; only a mode closes
	OnDemand  bool           `json:"on_demand"` // its module is fresh, so its page sets how many instances are ready and the most
	Versions  []string       `json:"versions"`  // of its module
	Fields    []settingField `json:"fields"`
}

// settingField is one setting as a component's page shows it.
type settingField struct {
	Name     string `json:"name"`
	Label    string `json:"label"`
	Help     string `json:"help"`
	Secret   bool   `json:"secret"`
	Restart  bool   `json:"restart"`  // it applies at the next start; a declared setting without it reaches a running server's base at once
	Declared bool   `json:"declared"` // the module declares it; any other is a value the component holds
	Value    string `json:"value"`    // the component's own value, a secret's masked
	// Inherited is what applies while Value is empty: the network's value or
	// the module's default, a secret's masked.
	Inherited string `json:"inherited"`
}

func (s *Server) getComponent(w http.ResponseWriter, r *http.Request) {
	d, err := s.componentDetail(r.Context(), r.PathValue("name"))
	if err != nil {
		s.answer(w, err)
		return
	}
	writeJSON(w, http.StatusOK, d)
}

// componentDetail returns a component with a field for every setting its
// module declares, then for any other the component holds.
func (s *Server) componentDetail(ctx context.Context, name string) (componentDetail, error) {
	c, err := loadComponent(ctx, s.db, name)
	if err != nil {
		return componentDetail{}, err
	}
	mod, err := loadModule(ctx, s.db, c.Module, c.Version)
	if err != nil {
		return componentDetail{}, err
	}
	network, err := networkSettings(ctx, s.db)
	if err != nil {
		return componentDetail{}, err
	}
	versions, err := rowsOf(ctx, s.db, scanOne[string], `SELECT version FROM modules WHERE name = ? ORDER BY version`, c.Module)
	if err != nil {
		return componentDetail{}, err
	}
	c = masked(c, mod)
	var others []string
	for n := range c.Settings {
		if _, ok := mod.Settings[n]; !ok {
			others = append(others, n)
		}
	}
	slices.Sort(others)
	fields := []settingField{}
	for _, n := range append(slices.Sorted(maps.Keys(mod.Settings)), others...) {
		decl, declared := mod.Settings[n]
		f := settingField{Name: n, Label: cmp.Or(decl.Label, n), Help: decl.Help, Secret: secret(mod, n), Restart: decl.Restart,
			Declared: declared, Value: c.Settings[n], Inherited: decl.Default}
		if v, ok := network[n]; ok {
			f.Inherited = v
		}
		if f.Secret && f.Inherited != "" {
			f.Inherited = mask
		}
		fields = append(fields, f)
	}
	return componentDetail{c, mod.Role, !mod.Kept, versions, fields}, nil
}
