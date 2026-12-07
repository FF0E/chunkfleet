package panel

import (
	"context"
	"crypto/rand"
	"database/sql"
	"encoding/json"
	"errors"
	"maps"
	"net"
	"net/http"
	"net/url"
	"regexp"
	"slices"
	"strings"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// Global settings are the few values the whole network shares:
// the network's JDK and the game database's address, each with the check of
// its value. They live in the settings table beside the admin token's hash.
// Every instance gets them among its settings, together with the proxy's
// forwarding secret, so each is a placeholder like any setting. The web app
// holds their labels and help.
var globals = map[string]func(string) error{
	"jdk-url":    checkURL,
	"jdk-sha256": checkSHA256,
	"db-address": checkHost,
}

const (
	// forwardingSecret is the proxy's setting that every instance gets.
	forwardingSecret = "forwarding-secret"
	// mask stands for a secret value in API answers.
	mask = "********"
)

var hostRe = regexp.MustCompile(`^[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?(\.[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?)*$`)

func checkURL(v string) error {
	if u, err := url.Parse(v); err != nil || (u.Scheme != "https" && u.Scheme != "http") || u.Host == "" {
		return errors.New("must be an http or https address")
	}
	return nil
}

func checkSHA256(v string) error {
	if !sha256Re.MatchString(v) {
		return errors.New("must be 64 hexadecimal digits")
	}
	return nil
}

// checkHost takes a host name or an IP address without a port, since
// LibertyBans wants the host and the port apart, and MariaDB's port is 3306.
func checkHost(v string) error {
	if net.ParseIP(v) == nil && !hostRe.MatchString(v) {
		return errors.New("must be a host name or an IP address, without a port: MariaDB's standard port 3306 is used")
	}
	return nil
}

// loadGlobals reads the global settings that are set.
func loadGlobals(ctx context.Context, q querier) (map[string]string, error) {
	type row struct{ name, value string }
	rows, err := rowsOf(ctx, q, func(rows *sql.Rows, r *row) error { return rows.Scan(&r.name, &r.value) },
		`SELECT name, value FROM settings`)
	if err != nil {
		return nil, err
	}
	values := map[string]string{}
	for _, r := range rows {
		if _, ok := globals[r.name]; ok { // the table also holds the admin token's hash
			values[r.name] = r.value
		}
	}
	return values, nil
}

// getSettings answers with every global setting, empty when unset, so the
// answer also shows what can be set.
func (s *Server) getSettings(w http.ResponseWriter, r *http.Request) {
	values, err := loadGlobals(r.Context(), s.db)
	if err != nil {
		s.fail(w, err)
		return
	}
	writeJSON(w, http.StatusOK, allGlobals(values))
}

func allGlobals(values map[string]string) map[string]string {
	all := map[string]string{}
	for name := range globals {
		all[name] = values[name]
	}
	return all
}

func (s *Server) changeSettings(w http.ResponseWriter, r *http.Request) {
	var in map[string]string
	if !readJSON(w, r, &in) {
		return
	}
	values, err := s.updateGlobals(r.Context(), in)
	if err != nil {
		s.answer(w, err)
		return
	}
	writeJSON(w, http.StatusOK, values)
}

// updateGlobals sets the global settings given; an empty value removes one.
// It returns every global setting afterwards. A change reaches every
// instance's settings, so every instance's gen rises.
func (s *Server) updateGlobals(ctx context.Context, in map[string]string) (map[string]string, error) {
	in = maps.Clone(in)
	for name, v := range in {
		check, ok := globals[name]
		if !ok {
			return nil, errorf(http.StatusBadRequest, "no global setting %q; there are %s", name, strings.Join(slices.Sorted(maps.Keys(globals)), ", "))
		}
		v = strings.TrimSpace(v) // a pasted value often brings a line end
		if name == "jdk-sha256" {
			v = strings.ToLower(v)
		}
		if v != "" {
			if err := check(v); err != nil {
				return nil, errorf(http.StatusBadRequest, "%s %v", name, err)
			}
		}
		in[name] = v
	}
	var values map[string]string
	err := s.change(ctx, func(tx *sql.Tx, touch func(string)) error {
		old, err := loadGlobals(ctx, tx)
		if err != nil {
			return err
		}
		values = maps.Clone(old)
		for name, v := range in {
			if v == "" {
				delete(values, name)
			} else {
				values[name] = v
			}
		}
		if (values["jdk-url"] == "") != (values["jdk-sha256"] == "") {
			return errorf(http.StatusBadRequest, "jdk-url and jdk-sha256 go together: the JDK's address and the SHA-256 of its file")
		}
		if maps.Equal(old, values) {
			return nil
		}
		for name := range globals {
			if v, ok := values[name]; ok {
				_, err = tx.ExecContext(ctx, `REPLACE INTO settings (name, value) VALUES (?, ?)`, name, v)
			} else {
				_, err = tx.ExecContext(ctx, `DELETE FROM settings WHERE name = ?`, name)
			}
			if err != nil {
				return err
			}
		}
		return touchAll(ctx, tx, touch)
	})
	if err != nil {
		return nil, err
	}
	return allGlobals(values), nil
}

// proxySecret returns the forwarding secret of the network's proxy: the
// component whose blueprint has the role proxy. It is empty while there is no
// proxy.
func proxySecret(ctx context.Context, q querier) (string, error) {
	name, err := proxyName(ctx, q)
	if err != nil || name == "" {
		return "", err
	}
	c, err := loadComponent(ctx, q, name)
	return c.Settings[forwardingSecret], err
}

// proxyName returns the name of the network's proxy component, or "".
func proxyName(ctx context.Context, q querier) (string, error) {
	var name string
	err := q.QueryRowContext(ctx, `SELECT c.name FROM components c JOIN blueprints b ON b.name = c.blueprint AND b.version = c.version
		WHERE b.role = ? ORDER BY c.name LIMIT 1`, "proxy").Scan(&name)
	if errors.Is(err, sql.ErrNoRows) {
		return "", nil
	}
	return name, err
}

// networkSettings are the values every instance gets beside its component's
// settings: the global settings and the proxy's forwarding secret.
func networkSettings(ctx context.Context, q querier) (map[string]string, error) {
	values, err := loadGlobals(ctx, q)
	if err != nil {
		return nil, err
	}
	secret, err := proxySecret(ctx, q)
	if secret != "" {
		values[forwardingSecret] = secret
	}
	return values, err
}

// newSecret makes a forwarding secret of 26 random capital letters and digits:
// only letters and digits, like the secrets Velocity makes, so it fits every
// config file unquoted, and 130 random bits, too many to guess.
func newSecret() string { return rand.Text() }

// touchAll raises the gen of every live instance and touches their machines,
// for a change that reaches the settings of every instance.
func touchAll(ctx context.Context, tx *sql.Tx, touch func(string)) error {
	machines, err := rowsOf(ctx, tx, scanOne[string], `SELECT DISTINCT machine FROM instances WHERE desired <> ?`, protocol.Deleted)
	if err != nil {
		return err
	}
	for _, m := range machines {
		touch(m)
	}
	_, err = tx.ExecContext(ctx, `UPDATE instances SET gen = gen + 1 WHERE desired <> ?`, protocol.Deleted)
	return err
}

// secret reports whether a component's setting is shown masked: the
// blueprint marks it secret, or it is the forwarding secret.
func secret(bp protocol.Blueprint, name string) bool {
	return name == forwardingSecret || bp.Settings[name].Secret
}

// masked returns the component with the value of each secret setting
// replaced by the mask, so API answers never show a secret. An empty value
// stays empty, so a missing password shows.
func masked(c component, bp protocol.Blueprint) component {
	settings := map[string]string{}
	for name, v := range c.Settings {
		if v != "" && secret(bp, name) {
			v = mask
		}
		settings[name] = v
	}
	c.Settings = settings
	return c
}

// loadBlueprint reads a stored blueprint version's manifest.
func loadBlueprint(ctx context.Context, q querier, name, version string) (protocol.Blueprint, error) {
	var bp protocol.Blueprint
	var manifest string
	err := q.QueryRowContext(ctx, `SELECT manifest FROM blueprints WHERE name = ? AND version = ?`, name, version).Scan(&manifest)
	if errors.Is(err, sql.ErrNoRows) {
		return bp, errorf(http.StatusBadRequest, "no blueprint %s@%s; import it first", name, version)
	} else if err != nil {
		return bp, err
	}
	return bp, json.Unmarshal([]byte(manifest), &bp)
}
