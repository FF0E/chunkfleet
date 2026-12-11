package panel

import (
	"archive/zip"
	"bufio"
	"cmp"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"maps"
	"math"
	"net"
	"net/http"
	"os"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/FF0E/chunkfleet/internal/module"
	"github.com/FF0E/chunkfleet/internal/protocol"
)

var (
	numberRe = regexp.MustCompile(`-[0-9]+$`)
	sha256Re = regexp.MustCompile(`^[0-9a-f]{64}$`)

	// Machines, components and settings follow the modules' rules for names.
	validName, validSetting = module.ValidName, module.ValidSetting
)

// validComponentName also refuses a name that ends in a number, such as
// "bedwars-2": it could clash with an instance of "bedwars", and both kinds of
// name become server names in Velocity.
func validComponentName(s string) bool { return validName(s) && !numberRe.MatchString(s) }

// querier is a database or a transaction.
type querier interface {
	QueryContext(ctx context.Context, query string, args ...any) (*sql.Rows, error)
	QueryRowContext(ctx context.Context, query string, args ...any) *sql.Row
}

// rowsOf runs a query and returns its rows, each read by scan.
func rowsOf[T any](ctx context.Context, q querier, scan func(*sql.Rows, *T) error, query string, args ...any) ([]T, error) {
	rows, err := q.QueryContext(ctx, query, args...)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	list := []T{}
	for rows.Next() {
		var v T
		if err := scan(rows, &v); err != nil {
			return nil, err
		}
		list = append(list, v)
	}
	return list, rows.Err()
}

func scanOne[T any](rows *sql.Rows, v *T) error { return rows.Scan(v) }

func count(ctx context.Context, q querier, query string, args ...any) (int, error) {
	var n int
	err := q.QueryRowContext(ctx, query, args...).Scan(&n)
	return n, err
}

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
		}, `SELECT i.name, i.component, i.desired, i.archive, b.kept FROM instances i JOIN components c ON c.name = i.component
			JOIN modules b ON b.name = c.module AND b.version = c.version WHERE i.machine = ?`, name)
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

type moduleView struct {
	Name     string `json:"name"`
	Version  string `json:"version"`
	Role     string `json:"role"`
	Platform string `json:"platform"`
	Kept     bool   `json:"kept"`
}

func (s *Server) addModule(w http.ResponseWriter, r *http.Request) {
	in := bufio.NewReader(http.MaxBytesReader(w, r.Body, maxFile))
	var zipped io.Reader = in
	// A zip starts with PK, so a body that starts as a JSON object names the
	// zip's link instead, such as a GitHub release's.
	if first, _ := in.Peek(1); len(first) == 1 && first[0] == '{' {
		var link struct {
			URL string `json:"url"`
		}
		dec := json.NewDecoder(in)
		dec.DisallowUnknownFields()
		if err := dec.Decode(&link); err != nil {
			writeError(w, http.StatusBadRequest, "bad request body: "+err.Error())
			return
		}
		body, err := fetchModule(r.Context(), strings.TrimSpace(link.URL))
		if err != nil {
			s.answer(w, err)
			return
		}
		defer body.Close()
		zipped = http.MaxBytesReader(nil, body, maxFile)
	}
	mod, added, err := s.importModule(r.Context(), zipped)
	if err != nil {
		s.answer(w, err)
		return
	}
	status := http.StatusOK
	if added {
		status = http.StatusCreated
	}
	writeJSON(w, status, mod)
}

// fetchModule downloads a module zip from its link, following redirects, as
// a GitHub release's links take.
func fetchModule(ctx context.Context, link string) (io.ReadCloser, error) {
	if err := checkURL(link); err != nil {
		return nil, errorf(http.StatusBadRequest, "url %v", err)
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, link, nil)
	if err != nil {
		return nil, errorf(http.StatusBadRequest, "url: %v", err)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return nil, errorf(http.StatusBadGateway, "downloading the zip: %v", err)
	}
	if resp.StatusCode != http.StatusOK {
		resp.Body.Close()
		return nil, errorf(http.StatusBadGateway, "the link answered %s", resp.Status)
	}
	return resp.Body, nil
}

// importModule imports a module zip, as chunkfleet pack makes it: its
// files go into the file store and its manifest into the database, and added
// tells whether the version is new. Importing the same version again changes
// nothing; other content under a used version is refused, because a module
// never changes once imported.
func (s *Server) importModule(ctx context.Context, zipped io.Reader) (v moduleView, added bool, err error) {
	// A zip is read from its end, so it goes into a file first, which also
	// keeps a large one out of memory.
	if err := os.MkdirAll(s.files.dir, 0o755); err != nil {
		return v, false, err
	}
	tmp, err := os.CreateTemp(s.files.dir, ".zip-*")
	if err != nil {
		return v, false, err
	}
	defer os.Remove(tmp.Name())
	defer tmp.Close()
	size, err := io.Copy(tmp, zipped)
	var tooBig *http.MaxBytesError
	if errors.As(err, &tooBig) {
		return v, false, errorf(http.StatusRequestEntityTooLarge, "a module zip may have at most 1 GiB")
	} else if err != nil {
		return v, false, errorf(http.StatusBadRequest, "reading the zip: %v", err)
	}
	zr, err := zip.NewReader(tmp, size)
	if err != nil {
		return v, false, errorf(http.StatusBadRequest, "not a module zip, as chunkfleet pack makes it: %v", err)
	}
	var storeErr error // the panel's own failure, unlike a broken zip
	mod, err := module.Read(zr, func(rd io.Reader) (string, error) {
		sum, _, _, err := s.files.put(rd)
		storeErr = err
		return sum, err
	})
	if storeErr != nil {
		return v, false, storeErr
	} else if err != nil {
		return v, false, errorf(http.StatusBadRequest, "%v", err)
	}
	manifest, err := json.Marshal(mod) // the same content always gives the same bytes
	if err != nil {
		return v, false, err
	}
	added = true
	err = s.change(ctx, func(tx *sql.Tx, _ func(string)) error {
		var stored string
		err := tx.QueryRowContext(ctx, `SELECT manifest FROM modules WHERE name = ? AND version = ?`, mod.Name, mod.Version).Scan(&stored)
		switch {
		case err == nil && stored == string(manifest):
			added = false
			return nil
		case err == nil:
			return errorf(http.StatusConflict, "module %s@%s exists with other content; a changed module needs a new version", mod.Name, mod.Version)
		case !errors.Is(err, sql.ErrNoRows):
			return err
		}
		_, err = tx.ExecContext(ctx, `INSERT INTO modules (name, version, role, platform, kept, manifest) VALUES (?, ?, ?, ?, ?, ?)`,
			mod.Name, mod.Version, mod.Role, mod.Platform, mod.Kept, string(manifest))
		return err
	})
	if err != nil {
		return v, false, err
	}
	return moduleView{mod.Name, mod.Version, mod.Role, mod.Platform, mod.Kept}, added, nil
}

func (s *Server) listModules(w http.ResponseWriter, r *http.Request) {
	list, err := s.modules(r.Context())
	if err != nil {
		s.fail(w, err)
		return
	}
	writeJSON(w, http.StatusOK, list)
}

func (s *Server) modules(ctx context.Context) ([]moduleView, error) {
	return rowsOf(ctx, s.db, func(rows *sql.Rows, b *moduleView) error {
		return rows.Scan(&b.Name, &b.Version, &b.Role, &b.Platform, &b.Kept)
	}, `SELECT name, version, role, platform, kept FROM modules ORDER BY name, version`)
}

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

// secretChanged touches every instance when a change gave the network a new
// forwarding secret, since every instance has it among its settings.
func secretChanged(ctx context.Context, tx *sql.Tx, touch func(string), before string) error {
	after, err := proxySecret(ctx, tx)
	if err != nil || after == before {
		return err
	}
	return touchAll(ctx, tx, touch)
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
		JOIN modules b ON b.name = c.module AND b.version = c.version WHERE b.kept = 1`)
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
