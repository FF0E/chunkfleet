package agent

import (
	"bytes"
	"errors"
	"fmt"
	"io/fs"
	"net"
	"net/netip"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"uuid"

	"github.com/pelletier/go-toml/v2"
)

// Config is the agent's settings file. The token in it is the machine's
// password, so only the agent's user should be able to read the file.
type Config struct {
	Panel string `toml:"panel"` // the panel's address, such as "http://panel.example:8080"
	Token string `toml:"token"` // the machine token the panel showed when the machine was added
	Data  string `toml:"data"`  // the agent's folder: cache, instances, logs and the saved desired state
	// LocalAPI is where the local API for the machine's servers listens,
	// 127.0.0.1:30065 unless the file names another loopback address, as a
	// second agent on the same machine needs, such as in a test.
	LocalAPI string `toml:"local-api"`
}

// DefaultData is the agent's folder unless its settings file names another.
const DefaultData = "/var/lib/chunkfleet-agent"

// LoadConfig reads the agent's settings file. A relative data folder is taken
// relative to the file, because a service manager may start the agent in any
// folder.
func LoadConfig(path string) (Config, error) {
	data, err := os.ReadFile(path)
	if errors.Is(err, fs.ErrNotExist) {
		return Config{}, fmt.Errorf("%s is missing: run Chunkfleet's install script for the agent, which writes it with the panel's address and this machine's token", path)
	} else if err != nil {
		return Config{}, err
	}
	var c Config
	if err := toml.NewDecoder(bytes.NewReader(data)).DisallowUnknownFields().Decode(&c); err != nil {
		// The library's String shows the line that is wrong, or the unknown key.
		var human fmt.Stringer
		if errors.As(err, &human) {
			return Config{}, fmt.Errorf("%s: %v\n%s", path, err, human.String())
		}
		return Config{}, fmt.Errorf("%s: %w", path, err)
	}
	c.Panel = strings.TrimRight(c.Panel, "/")
	if u, err := url.Parse(c.Panel); err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" {
		return Config{}, fmt.Errorf("%s: panel must be the panel's http or https address, such as \"http://panel.example:8080\"", path)
	}
	// A token pasted only in part shows here, rather than as a refusal later.
	if _, err := uuid.Parse(c.Token); err != nil {
		return Config{}, fmt.Errorf("%s: token must be the machine token the panel showed when the machine was added", path)
	}
	if c.LocalAPI == "" {
		c.LocalAPI = localListen
	}
	// Only the machine's own servers may reach it.
	host, _, err := net.SplitHostPort(c.LocalAPI)
	if ip, perr := netip.ParseAddr(host); err != nil || perr != nil || !ip.IsLoopback() {
		return Config{}, fmt.Errorf("%s: local-api must be a loopback address with a port, such as \"127.0.0.2:30065\"", path)
	}
	if c.Data == "" {
		c.Data = DefaultData
	}
	if !filepath.IsAbs(c.Data) {
		c.Data = filepath.Join(filepath.Dir(path), c.Data)
	}
	// Absolute, since the links to the cache in instance folders name it.
	if c.Data, err = filepath.Abs(c.Data); err != nil {
		return Config{}, err
	}
	return c, nil
}
