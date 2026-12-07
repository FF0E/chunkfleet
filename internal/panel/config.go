package panel

import (
	"bytes"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"strings"

	"github.com/pelletier/go-toml/v2"
)

// Config is the panel's bootstrap file. It holds only what the panel needs
// before it can read its database; every other setting lives there.
type Config struct {
	Listen   string `toml:"listen"`
	Database string `toml:"database"`
	Files    string `toml:"files"`
}

const defaultConfig = `# The bootstrap file of the Chunkfleet panel. Every other setting lives in the panel's database.

# Where the panel listens: ":8080" for port 8080 on every address, or "127.0.0.1:8080" for one address.
listen = ":8080"

# The panel's own database: "sqlite:" and a file name, relative to this file.
database = "sqlite:chunkfleet.db"

# The folder where the panel keeps blueprint files, relative to this file.
files = "files"
`

// LoadConfig reads the bootstrap file. With create set, a missing file is
// written with the defaults first, so a first start needs no setup. A relative
// database file or files folder is taken relative to the bootstrap file,
// because a service manager may start the panel in any folder.
func LoadConfig(path string, create bool) (Config, error) {
	data, err := os.ReadFile(path)
	if create && errors.Is(err, fs.ErrNotExist) {
		data = []byte(defaultConfig)
		// The database connection can hold a password once MariaDB is
		// supported, so only the owner may read the file.
		err = os.WriteFile(path, data, 0o600)
	}
	if err != nil {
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
	if c.Listen == "" {
		return Config{}, fmt.Errorf("%s: listen is missing", path)
	}
	driver, file, _ := strings.Cut(c.Database, ":")
	if driver != "sqlite" || file == "" {
		return Config{}, fmt.Errorf("%s: database must be \"sqlite:\" and a file name; MariaDB is not supported yet", path)
	}
	if !filepath.IsAbs(file) {
		c.Database = "sqlite:" + filepath.Join(filepath.Dir(path), file)
	}
	if c.Files == "" {
		c.Files = "files" // bootstrap files from before the file store lack the key
	}
	if !filepath.IsAbs(c.Files) {
		c.Files = filepath.Join(filepath.Dir(path), c.Files)
	}
	return c, nil
}
