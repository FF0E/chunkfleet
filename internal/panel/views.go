package panel

import (
	"cmp"
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/netip"
	"slices"
	"strconv"
	"strings"
	"unicode"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// The views (architecture, section 5.3). The panel combines what should run
// (the database), what runs (the agents' reports) and the proxy's address
// settings into the registry view, for the machine that runs the proxy, and
// the menu view, for the machines that run a lobby. A machine's watch brings
// its agent the views its servers read whenever they change, and the agent
// hands each to the base of the server whose role reads it.

// Settings of the proxy's component that decide the address Velocity dials
// for the backends on each machine.
const (
	// backendNetwork is the network, such as 10.0.0.0/16, in which each
	// machine's agent reported the address Velocity uses for that machine.
	backendNetwork = "backend-network"
	// backendAddresses fixes the address of machines, as pairs such as
	// "games-2=10.0.0.7 games-3=games-3.internal".
	backendAddresses = "backend-addresses"
)

// Settings of a mode's component that make its entry in the menu view.
const (
	menuLabel = "menu-label"
	menuIcon  = "menu-icon"
	menuOrder = "menu-order"
)

// takesPlayers reports whether the instances of a module with this role
// take players: the proxy routes players to them, and they listen where the
// proxy dials them.
func takesPlayers(role string) bool { return role == "lobby" || role == "mode" }

// addressing decides the address Velocity dials for the backends on each
// machine (architecture, section 5.3).
type addressing struct {
	proxy    string              // the proxy's component; "" without one
	machine  string              // the machine that runs the proxy; "" while none does
	network  netip.Prefix        // the proxy's backend network; not valid when unset
	fixed    map[string]string   // the proxy's fixed addresses, by machine
	reported map[string][]string // each machine's addresses, as its agent last reported them
}

// loadAddressing reads what decides the backends' addresses.
func loadAddressing(ctx context.Context, q querier) (addressing, error) {
	a := addressing{reported: map[string][]string{}}
	type row struct{ name, facts string }
	rows, err := rowsOf(ctx, q, func(rows *sql.Rows, r *row) error { return rows.Scan(&r.name, &r.facts) },
		`SELECT name, facts FROM machines`)
	if err != nil {
		return a, err
	}
	for _, r := range rows {
		var f protocol.Facts
		if err := json.Unmarshal([]byte(r.facts), &f); err != nil {
			return a, err
		}
		a.reported[r.name] = f.Addresses
	}
	if a.proxy, err = proxyName(ctx, q); err != nil || a.proxy == "" {
		return a, err
	}
	c, err := loadComponent(ctx, q, a.proxy)
	if err != nil {
		return a, err
	}
	mod, err := loadModule(ctx, q, c.Module, c.Version)
	if err != nil {
		return a, err
	}
	// Both were checked when the proxy changed.
	if p, err := netip.ParsePrefix(settingOf(c, mod, backendNetwork)); err == nil {
		a.network = p.Masked()
	}
	a.fixed, _ = parseAddresses(settingOf(c, mod, backendAddresses))
	err = q.QueryRowContext(ctx, `SELECT machine FROM instances WHERE component = ? AND desired <> ? ORDER BY LENGTH(name), name LIMIT 1`,
		a.proxy, protocol.Deleted).Scan(&a.machine)
	if errors.Is(err, sql.ErrNoRows) {
		err = nil
	}
	return a, err
}

// address returns the address Velocity dials for the backends on a machine,
// or "" when the machine has none: 127.0.0.1 on the proxy's own machine; on
// any other, the fixed address the proxy's settings give it, or
// else the first address its agent reported inside the backend network.
func (a addressing) address(machine string) string {
	switch {
	case a.machine != "" && machine == a.machine:
		return localAddress
	case a.fixed[machine] != "":
		return a.fixed[machine]
	case a.network.IsValid():
		for _, s := range a.reported[machine] {
			if ip, err := netip.ParseAddr(s); err == nil && a.network.Contains(ip.Unmap()) {
				return ip.Unmap().String()
			}
		}
	}
	return ""
}

// listen returns the address the backends on a machine listen on, so only
// Velocity reaches them: the one it dials when that is an IP address,
// every interface for a host name, which a server cannot listen on, and
// 127.0.0.1 while there is none.
func (a addressing) listen(machine string) string {
	addr := a.address(machine)
	if addr == "" {
		return localAddress
	}
	if _, err := netip.ParseAddr(addr); err != nil {
		return "0.0.0.0"
	}
	return addr
}

// parseAddresses reads the proxy's fixed addresses: pairs of a machine and
// its address, an IP address or a host name without a port, separated by
// spaces or commas, such as "games-2=10.0.0.7, games-3=games-3.internal".
func parseAddresses(v string) (map[string]string, error) {
	fixed := map[string]string{}
	for _, pair := range strings.FieldsFunc(v, func(r rune) bool { return r == ',' || unicode.IsSpace(r) }) {
		machine, addr, _ := strings.Cut(pair, "=")
		if !validName(machine) || (net.ParseIP(addr) == nil && !hostRe.MatchString(addr)) {
			return nil, fmt.Errorf("%q is not a machine's name with its address, such as games-2=10.0.0.7", pair)
		}
		fixed[machine] = addr
	}
	return fixed, nil
}

// checkAddressSettings refuses address settings of a proxy that the panel
// could not read.
func checkAddressSettings(c component, mod protocol.Module) error {
	if v := settingOf(c, mod, backendNetwork); v != "" {
		if _, err := netip.ParsePrefix(v); err != nil {
			return errorf(http.StatusBadRequest, "%s must be a network such as 10.0.0.0/16", backendNetwork)
		}
	}
	if _, err := parseAddresses(settingOf(c, mod, backendAddresses)); err != nil {
		return errorf(http.StatusBadRequest, "%s: %v", backendAddresses, err)
	}
	return nil
}

// settingOf returns a component's own value of a setting, or else its
// module's default.
func settingOf(c component, mod protocol.Module, name string) string {
	if v, ok := c.Settings[name]; ok {
		return v
	}
	return mod.Settings[name].Default
}

// readdress raises the gens of the backends on every machine whose listen
// address differs from the one before, as a new backend network or new facts
// from an agent can make it, so their agents hear of it and a restart moves
// them there.
func readdress(ctx context.Context, tx *sql.Tx, before addressing, touch func(string)) error {
	after, err := loadAddressing(ctx, tx)
	if err != nil {
		return err
	}
	for m := range after.reported { // every machine
		if before.listen(m) == after.listen(m) {
			continue
		}
		res, err := tx.ExecContext(ctx, `UPDATE instances SET gen = gen + 1 WHERE machine = ? AND desired <> ? AND component IN
			(SELECT c.name FROM components c JOIN modules ON modules.name = c.module AND modules.version = c.version WHERE modules.role IN ('lobby', 'mode'))`,
			m, protocol.Deleted)
		if err != nil {
			return err
		}
		if n, err := res.RowsAffected(); err != nil {
			return err
		} else if n > 0 {
			touch(m)
		}
	}
	return nil
}

// backendMachines lists the machines that hold an instance of a component
// that takes players, by name.
func backendMachines(ctx context.Context, q querier) ([]string, error) {
	return rowsOf(ctx, q, scanOne[string], `SELECT DISTINCT i.machine FROM instances i
		JOIN components c ON c.name = i.component JOIN modules ON modules.name = c.module AND modules.version = c.version
		WHERE i.desired <> ? AND modules.role IN ('lobby', 'mode') ORDER BY i.machine`, protocol.Deleted)
}

// backend is an instance of a component that takes players, as the views
// read it from the database.
type backend struct {
	name, component, machine, desired string
	port                              int
}

// seen is what the views make of a backend from its machine's reports.
type seen struct {
	up       bool // it runs, so the registry lists it
	joinable bool // it takes players now
	ready    bool // it could take players, by its base
	starting bool // it is on its way
	players  int
}

// seenLocked reads a backend's state in its machine's last report, also once
// the machine has gone silent, since losing contact never takes an instance
// out of the registry (architecture, section 5.4). One whose machine has not
// reported since the panel started counts as running and joinable while it
// should run, so a panel restart changes nothing for the proxy. s.mu must be
// held.
func (s *Server) seenLocked(b backend) seen {
	l := s.live[b.machine]
	if l == nil || !l.reported {
		if b.desired == protocol.Running {
			return seen{up: true, joinable: true, ready: true}
		}
		return seen{}
	}
	k := slices.IndexFunc(l.report.Instances, func(st protocol.InstanceStatus) bool { return st.Name == b.name })
	if k < 0 {
		return seen{starting: b.desired == protocol.Running} // its agent has not taken it yet
	}
	st := l.report.Instances[k]
	switch st.State {
	case protocol.Running:
		v := seen{up: true}
		if st.Base != nil {
			v.ready, v.players = st.Base.Ready, st.Base.Players
			v.joinable = st.Base.Joinable && !st.Base.NotResponding
		}
		return v
	case protocol.Starting:
		return seen{starting: true}
	}
	return seen{}
}

// built is the views as the panel last made them. They are the same for
// every machine, and each machine gets those its servers read.
type built struct {
	registry                     *protocol.Registry
	menu                         *protocol.Menu
	registryVersion, menuVersion string
	// The machines whose servers read each view: those that run the proxy,
	// and those that run a lobby.
	proxies, lobbies map[string]bool
}

// views returns the views the servers on a machine read: the registry view
// where the proxy runs, the menu view where a lobby runs, and none for a
// machine that runs neither. The panel makes them once after each change,
// for the watches of every machine.
func (s *Server) views(ctx context.Context, machine string) (protocol.Views, error) {
	s.mu.Lock()
	gen, b := s.viewsGen, s.built
	if s.builtGen != gen {
		b = nil
	}
	s.mu.Unlock()
	if b == nil {
		var err error
		if b, err = s.buildViews(ctx); err != nil {
			return protocol.Views{}, err
		}
		// Read after gen, they hold every change up to it, so they serve
		// until the next one.
		s.mu.Lock()
		if gen >= s.builtGen {
			s.built, s.builtGen = b, gen
		}
		s.mu.Unlock()
	}
	var v protocol.Views
	if b.proxies[machine] {
		v.Registry, v.Version = b.registry, b.registryVersion
	}
	if b.lobbies[machine] {
		v.Menu = b.menu
		v.Version += b.menuVersion
	}
	return v, nil
}

// buildViews makes both views from the database and the agents' last reports.
func (s *Server) buildViews(ctx context.Context) (*built, error) {
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return nil, err
	}
	defer tx.Rollback()
	type comp struct {
		name, role string
		onDemand   bool              // its module is fresh
		most       int               // its instance count: on demand, the most at once
		settings   map[string]string // the menu entry's, from its own values or else its module's defaults
		hidden     bool              // closed or removed, so out of both views: no player is sent to it
	}
	comps, err := rowsOf(ctx, tx, func(rows *sql.Rows, c *comp) error {
		var settings, manifest string
		var kept bool
		if err := rows.Scan(&c.name, &c.role, &kept, &c.most, &settings, &manifest, &c.hidden); err != nil {
			return err
		}
		c.onDemand = !kept
		if c.role != "mode" {
			return nil
		}
		// Only the defaults of the manifest, which may list many files.
		var own map[string]string
		var mod struct {
			Settings map[string]struct {
				Default string `json:"default"`
			} `json:"settings"`
		}
		if err := json.Unmarshal([]byte(settings), &own); err != nil {
			return err
		}
		if err := json.Unmarshal([]byte(manifest), &mod); err != nil {
			return err
		}
		c.settings = map[string]string{}
		for _, name := range []string{menuLabel, menuIcon, menuOrder} {
			v, ok := own[name]
			if !ok {
				v = mod.Settings[name].Default
			}
			c.settings[name] = v
		}
		return nil
	}, `SELECT c.name, modules.role, modules.kept, c.instance_count, c.settings, modules.manifest, c.closed = 1 OR c.removed = 1 FROM components c
		JOIN modules ON modules.name = c.module AND modules.version = c.version ORDER BY c.name`)
	if err != nil {
		return nil, err
	}
	insts, err := rowsOf(ctx, tx, func(rows *sql.Rows, b *backend) error {
		return rows.Scan(&b.name, &b.component, &b.machine, &b.port, &b.desired)
	}, `SELECT name, component, machine, port, desired FROM instances ORDER BY component, LENGTH(name), name`)
	if err != nil {
		return nil, err
	}
	addr, err := loadAddressing(ctx, tx)
	if err != nil {
		return nil, err
	}
	tx.Rollback()

	b := &built{
		registry: &protocol.Registry{Components: []protocol.RegistryComponent{}},
		menu:     &protocol.Menu{Modes: []protocol.MenuMode{}},
		proxies:  map[string]bool{},
		lobbies:  map[string]bool{},
	}
	roles := map[string]string{}
	for _, c := range comps {
		roles[c.name] = c.role
	}
	// A backend on a machine without an address is out of both views, since
	// Velocity cannot reach it; a notice says so.
	address := map[string]string{}
	for _, i := range insts {
		if _, ok := address[i.machine]; !ok {
			address[i.machine] = addr.address(i.machine)
		}
	}
	of := map[string][]backend{} // each component's instances, by number
	states := map[string]seen{}
	s.mu.Lock()
	for _, i := range insts {
		of[i.component] = append(of[i.component], i)
		if i.desired != protocol.Deleted {
			switch roles[i.component] {
			case "proxy":
				b.proxies[i.machine] = true
			case "lobby":
				b.lobbies[i.machine] = true
			}
		}
		if takesPlayers(roles[i.component]) && address[i.machine] != "" {
			states[i.name] = s.seenLocked(i)
		}
	}
	s.mu.Unlock()
	for _, c := range comps {
		// Velocity drops a server that leaves the view, but its players
		// stay there until they leave or it ends.
		if !takesPlayers(c.role) || c.hidden {
			continue
		}
		rc := protocol.RegistryComponent{Name: c.name, Role: c.role, Instances: []protocol.RegistryInstance{}}
		var open, starting, up bool
		var players, live int
		for _, i := range of[c.name] {
			if i.desired != protocol.Deleted {
				live++
			}
			st := states[i.name]
			players += st.players
			open = open || (st.up && st.joinable)
			starting = starting || st.starting || (st.up && !st.ready)
			up = up || st.up
			if st.up {
				rc.Instances = append(rc.Instances, protocol.RegistryInstance{Name: i.name,
					Address: net.JoinHostPort(address[i.machine], strconv.Itoa(i.port)), Joinable: st.joinable})
			}
		}
		rc.State = componentState(open, starting, up, c.onDemand && live < c.most)
		b.registry.Components = append(b.registry.Components, rc)
		if c.role == "mode" {
			m := protocol.MenuMode{Name: c.name, Label: cmp.Or(c.settings[menuLabel], c.name), Icon: c.settings[menuIcon],
				State: rc.State, Players: players}
			m.Order, _ = strconv.Atoi(c.settings[menuOrder]) // checked when the component changed
			b.menu.Modes = append(b.menu.Modes, m)
		}
	}
	// Stable, so modes of the same order stay in the order of their names.
	slices.SortStableFunc(b.menu.Modes, func(x, y protocol.MenuMode) int { return cmp.Compare(x.Order, y.Order) })
	b.registryVersion, b.menuVersion = viewVersion(b.registry), viewVersion(b.menu)
	return b, nil
}

// componentState is a component's state in the views: open when one of its
// instances takes players; else starting when one is on its way; else open
// too when it starts one for players who wait, as a mode on demand below its
// most does; else full when one runs; else offline.
func componentState(open, starting, up, starts bool) string {
	switch {
	case open:
		return protocol.MenuOpen
	case starting:
		return protocol.MenuStarting
	case starts:
		return protocol.MenuOpen
	case up:
		return protocol.MenuFull
	}
	return protocol.MenuOffline
}

// viewVersion names a view's content: the start of the SHA-256 of its JSON,
// which is the same for the same content, since every list in it has a fixed
// order.
func viewVersion(view any) string {
	data, _ := json.Marshal(view)
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:8])
}

// sameForViews reports whether two reports of a machine agree on everything
// the views and the modes on demand read of them: each instance's state and
// its base's status, with the phase, which says when a round is done.
func sameForViews(x, y protocol.Report) bool {
	return slices.EqualFunc(x.Instances, y.Instances, func(a, b protocol.InstanceStatus) bool {
		if a.Name != b.Name || a.State != b.State || (a.Base == nil) != (b.Base == nil) {
			return false
		}
		return a.Base == nil || (a.Base.Ready == b.Base.Ready && a.Base.Joinable == b.Base.Joinable &&
			a.Base.Players == b.Base.Players && a.Base.NotResponding == b.Base.NotResponding && a.Base.Phase == b.Base.Phase)
	})
}
