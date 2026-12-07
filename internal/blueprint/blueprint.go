// Package blueprint reads blueprint.toml, which defines a blueprint in its
// component folder, packs the folder into the zip that the panel imports, and
// reads that zip again. The panel and `chunkfleet pack` share this code, so both
// accept and refuse the same blueprints.
package blueprint

import (
	"bytes"
	"errors"
	"fmt"
	"io/fs"
	"maps"
	"net/url"
	"regexp"
	"slices"
	"strconv"

	"github.com/pelletier/go-toml/v2"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// File is the name of the definition in a component folder and in a zip.
const File = "blueprint.toml"

var (
	// Names are lowercase words joined by hyphens, as docs/blueprints.md says.
	nameRe    = regexp.MustCompile(`^[a-z][a-z0-9]*(-[a-z0-9]+)*$`)
	versionRe = regexp.MustCompile(`^[0-9]+\.[0-9]+\.[0-9]+$`)
	sha256Re  = regexp.MustCompile(`^[0-9a-f]{64}$`)
	envRe     = regexp.MustCompile(`^[A-Za-z_][A-Za-z0-9_]*$`)
	roles     = []string{"proxy", "lobby", "mode", "service"}
)

// ValidName reports whether s may name a blueprint, a component or a machine.
func ValidName(s string) bool { return len(s) <= 32 && nameRe.MatchString(s) }

// ValidSetting reports whether s may name a setting, and with it a placeholder.
func ValidSetting(s string) bool { return len(s) <= 64 && nameRe.MatchString(s) }

// definition is blueprint.toml as written. Builds matter only to pack; the
// panel reads them from the zip and ignores them.
type definition struct {
	Name     string `toml:"name"`
	Version  string `toml:"version"`
	Platform string `toml:"platform"`
	Role     string `toml:"role"`
	// Kept has no default: a fresh instance loses its folder at every start,
	// so a forgotten line must not quietly throw away a world.
	Kept         *bool              `toml:"kept"`
	Memory       int                `toml:"memory"`
	JavaOverhead int                `toml:"java-overhead"`
	Start        string             `toml:"start"`
	Env          map[string]string  `toml:"env"`
	Downloads    []download         `toml:"download"`
	Builds       []build            `toml:"build"`
	Settings     map[string]setting `toml:"settings"`
}

type download struct {
	Path       string `toml:"path"`
	URL        string `toml:"url"`
	SHA256     string `toml:"sha256"`
	Executable bool   `toml:"executable"`
}

// build is one of our own build outputs, packed into the blueprint.
type build struct {
	Path string `toml:"path"` // where it goes in the instance's folder
	From string `toml:"from"` // relative to the component folder
}

// setting has no key for when it applies: manifest works that out from the
// placeholders, so a setting a file uses can never be marked live by mistake.
type setting struct {
	// Default may be written as a string, a whole number or true or false,
	// as in the config files; it reaches them as text.
	Default any    `toml:"default"`
	Label   string `toml:"label"`
	Help    string `toml:"help"`
	Secret  bool   `toml:"secret"`
}

// parse reads blueprint.toml. Unknown keys are refused, so a misspelt one
// does not go unnoticed.
func parse(data []byte) (definition, error) {
	var d definition
	if err := toml.NewDecoder(bytes.NewReader(data)).DisallowUnknownFields().Decode(&d); err != nil {
		// The library's String shows the line that is wrong, or the unknown key.
		var human fmt.Stringer
		if errors.As(err, &human) {
			return d, fmt.Errorf("%s: %v\n%s", File, err, human.String())
		}
		return d, fmt.Errorf("%s: %w", File, err)
	}
	if d.Kept == nil {
		return d, fmt.Errorf("%s: kept is missing: true keeps each instance's files, false starts every instance from a fresh copy", File)
	}
	for name, s := range d.Settings {
		if _, err := text(s.Default); err != nil {
			return d, fmt.Errorf("%s: setting %s: %w", File, name, err)
		}
	}
	return d, nil
}

// text turns a setting's default into the text placeholders get.
func text(v any) (string, error) {
	switch v := v.(type) {
	case nil:
		return "", nil
	case string:
		return v, nil
	case int64:
		return strconv.FormatInt(v, 10), nil
	case bool:
		return strconv.FormatBool(v), nil
	}
	return "", fmt.Errorf("the default must be a string, a whole number, true or false")
}

// manifest makes the manifest the panel stores and agents read, with the
// packed files given and the names of the placeholders their text files use.
// A setting that a placeholder in those files, the start line or the
// environment uses applies at the next start, since the agent fills them only
// at a start; every other reaches a running server's base live.
func (d definition) manifest(files []protocol.File, used map[string]bool) protocol.Blueprint {
	bp := protocol.Blueprint{
		Name: d.Name, Version: d.Version, Platform: d.Platform, Role: d.Role, Kept: *d.Kept,
		Memory: d.Memory, JavaOverhead: d.JavaOverhead, Start: d.Start, Env: d.Env, Files: files,
	}
	for _, dl := range d.Downloads {
		bp.Downloads = append(bp.Downloads, protocol.File{Path: dl.Path, URL: dl.URL, SHA256: dl.SHA256, Executable: dl.Executable})
	}
	used = maps.Clone(used)
	if used == nil {
		used = map[string]bool{}
	}
	placeholders(used, []byte(d.Start))
	for _, v := range d.Env {
		placeholders(used, []byte(v))
	}
	if len(d.Settings) > 0 {
		bp.Settings = map[string]protocol.Setting{}
		for name, s := range d.Settings {
			def, _ := text(s.Default) // checked by parse
			bp.Settings[name] = protocol.Setting{Default: def, Label: s.Label, Help: s.Help, Secret: s.Secret, Restart: used[name]}
		}
	}
	return bp
}

// placeholders adds the name of each placeholder in s to used.
func placeholders(used map[string]bool, s []byte) {
	for _, m := range protocol.Placeholder.FindAllSubmatch(s, -1) {
		used[string(m[1])] = true
	}
}

// check refuses a manifest the agents could not use. File paths are checked
// here as well as on the agent, which writes them into instance folders.
func check(bp protocol.Blueprint) error {
	switch {
	case !ValidName(bp.Name):
		return errors.New("name must be lowercase words joined by hyphens, at most 32 characters")
	case !versionRe.MatchString(bp.Version):
		return errors.New("version must be MAJOR.MINOR.PATCH, such as 1.0.0")
	case !ValidName(bp.Platform):
		return errors.New("platform must be one lowercase word, such as velocity, paper, purpur or pumpkin")
	case !slices.Contains(roles, bp.Role):
		return errors.New("role must be proxy, lobby, mode or service")
	case bp.Memory <= 0:
		return errors.New("memory must be above 0 MB")
	case bp.JavaOverhead < 0 || bp.JavaOverhead >= bp.Memory:
		return errors.New("java-overhead must be at least 0 MB and leave room for a heap within memory")
	case bp.Start == "":
		return errors.New("start is missing")
	}
	paths := map[string]bool{}
	for _, f := range slices.Concat(bp.Downloads, bp.Files) {
		if !fs.ValidPath(f.Path) || f.Path == "." {
			return fmt.Errorf("file path %q must be relative, with forward slashes and no . or .. parts", f.Path)
		}
		if paths[f.Path] {
			return fmt.Errorf("file path %q appears twice", f.Path)
		}
		paths[f.Path] = true
		if !sha256Re.MatchString(f.SHA256) {
			return fmt.Errorf("file %s: sha256 must be 64 lowercase hexadecimal digits", f.Path)
		}
	}
	for _, d := range bp.Downloads {
		if u, err := url.Parse(d.URL); err != nil || (u.Scheme != "https" && u.Scheme != "http") || u.Host == "" {
			return fmt.Errorf("download %s: url must be an http or https address", d.Path)
		}
	}
	for _, name := range slices.Sorted(maps.Keys(bp.Env)) {
		if !envRe.MatchString(name) {
			return fmt.Errorf("environment variable %q: names are letters, digits and underscores", name)
		}
	}
	for _, name := range slices.Sorted(maps.Keys(bp.Settings)) {
		if !ValidSetting(name) {
			return fmt.Errorf("setting %q: names are lowercase words joined by hyphens", name)
		}
	}
	return nil
}
