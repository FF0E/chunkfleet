package blueprint

import (
	"archive/zip"
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"io"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

var (
	shaA = strings.Repeat("a", 64)
	shaB = strings.Repeat("b", 64)
)

var valid = `
name = "smp"
version = "1.2.3"
platform = "paper"
role = "mode"
kept = true
memory = 4546
java-overhead = 450
start = "{{java}} -Xmx{{heap}}M -jar paper.jar --nogui"

[env]
EXTRA_FLAGS = "{{motd}}"

[[download]]
path = "paper.jar"
url = "https://example.com/paper.jar"
sha256 = "` + strings.Repeat("a", 64) + `"

[[download]]
path = "pumpkin"
url = "https://example.com/pumpkin"
sha256 = "` + strings.Repeat("b", 64) + `"
executable = true

[settings]
motd = { default = "Hello", label = "Message of the day" }
max-players = { default = 20 }
online = { default = true }
db-password = { secret = true }
`

// load reads a blueprint.toml without files, as Pack and Read would.
func load(def string) (protocol.Blueprint, error) {
	d, err := parse([]byte(def))
	if err != nil {
		return protocol.Blueprint{}, err
	}
	bp := d.manifest(nil, nil)
	return bp, check(bp)
}

func TestParse(t *testing.T) {
	bp, err := load(valid)
	if err != nil {
		t.Fatal(err)
	}
	want := protocol.Blueprint{
		Name: "smp", Version: "1.2.3", Platform: "paper", Role: "mode", Kept: true, Memory: 4546, JavaOverhead: 450,
		Start: "{{java}} -Xmx{{heap}}M -jar paper.jar --nogui",
		Env:   map[string]string{"EXTRA_FLAGS": "{{motd}}"},
		Downloads: []protocol.File{
			{Path: "paper.jar", URL: "https://example.com/paper.jar", SHA256: shaA},
			{Path: "pumpkin", URL: "https://example.com/pumpkin", SHA256: shaB, Executable: true},
		},
		// The environment uses motd, so it applies at the next start; the
		// others reach a running server's base live.
		Settings: map[string]protocol.Setting{
			"motd":        {Default: "Hello", Label: "Message of the day", Restart: true},
			"max-players": {Default: "20"},
			"online":      {Default: "true"},
			"db-password": {Secret: true},
		},
	}
	if !reflect.DeepEqual(bp, want) {
		t.Errorf("manifest\n%+v\nwant\n%+v", bp, want)
	}

	for _, c := range []struct{ old, new, err string }{
		{`memory = 4546`, "memory = 4546\nmemroy = 1", "memroy"},
		{`kept = true`, ``, "kept is missing"},
		{`kept = true`, `kept = "yes"`, "kept"},
		{`role = "mode"`, `role = "game"`, "role must be"},
		{`version = "1.2.3"`, `version = "1.2"`, "version must be"},
		{`name = "smp"`, `name = "SMP"`, "name must be"},
		{`platform = "paper"`, `platform = ""`, "platform must be"},
		{`memory = 4546`, `memory = 0`, "memory must be"},
		{`java-overhead = 450`, `java-overhead = 4546`, "java-overhead"},
		{`start = "{{java}} -Xmx{{heap}}M -jar paper.jar --nogui"`, `start = ""`, "start is missing"},
		{`path = "pumpkin"`, `path = "paper.jar"`, "appears twice"},
		{`path = "pumpkin"`, `path = "../pumpkin"`, "must be relative"},
		{`path = "pumpkin"`, `path = "/srv/pumpkin"`, "must be relative"},
		{`sha256 = "` + shaB + `"`, `sha256 = "` + strings.ToUpper(shaB) + `"`, "sha256 must be"},
		{`url = "https://example.com/pumpkin"`, `url = "ftp://example.com/pumpkin"`, "url must be"},
		{`online = { default = true }`, `Online_Mode = { default = true }`, "setting \"Online_Mode\""},
		{`online = { default = true }`, `online = { default = 1.5 }`, "default must be"},
		{`online = { default = true }`, `online = { default = [1, 2] }`, "default must be"},
		{`EXTRA_FLAGS =`, `"EXTRA-FLAGS" =`, "environment variable"},
		// Placeholders decide when a setting applies, never a key.
		{`max-players = { default = 20 }`, `max-players = { default = 20, restart = true }`, "restart"},
	} {
		if !strings.Contains(valid, c.old) {
			t.Fatalf("the test blueprint lacks %q", c.old)
		}
		_, err := load(strings.Replace(valid, c.old, c.new, 1))
		if err == nil || !strings.Contains(err.Error(), c.err) {
			t.Errorf("with %q: %v, want an error about %q", c.new, err, c.err)
		}
	}
}

// component writes a component folder from a map of relative paths to contents.
func component(t *testing.T, files map[string]string) string {
	t.Helper()
	dir := t.TempDir()
	for p, content := range files {
		path := filepath.Join(dir, filepath.FromSlash(p))
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	return dir
}

// store keeps what Read hands to put, by SHA-256.
type store map[string]string

func (s store) put(r io.Reader) (string, error) {
	data, err := io.ReadAll(r)
	if err != nil {
		return "", err
	}
	sum := sha256.Sum256(data)
	s[hex.EncodeToString(sum[:])] = string(data)
	return hex.EncodeToString(sum[:]), nil
}

func pack(t *testing.T, dir string) ([]byte, protocol.Blueprint, error) {
	t.Helper()
	var buf bytes.Buffer
	bp, err := Pack(dir, &buf)
	return buf.Bytes(), bp, err
}

func read(t *testing.T, data []byte, s store) (protocol.Blueprint, error) {
	t.Helper()
	zr, err := zip.NewReader(bytes.NewReader(data), int64(len(data)))
	if err != nil {
		t.Fatal(err)
	}
	return Read(zr, s.put)
}

// zipOf makes a zip with the given entries in order.
func zipOf(t *testing.T, entries ...string) []byte {
	t.Helper()
	var buf bytes.Buffer
	zw := zip.NewWriter(&buf)
	for i := 0; i < len(entries); i += 2 {
		f, err := zw.Create(entries[i])
		if err != nil {
			t.Fatal(err)
		}
		f.Write([]byte(entries[i+1]))
	}
	if err := zw.Close(); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func TestPackAndRead(t *testing.T) {
	def := strings.Replace(valid, "[env]", `[[build]]
path = "plugins/lobby.wasm"
from = "target/release/lobby.wasm"

[env]`, 1)
	files := map[string]string{
		File:                        def,
		"files/server.properties":   "server-port={{port}}\n",
		"files/plugins/x/conf.yml":  "secret: '{{db-password}}'\n",
		"target/release/lobby.wasm": "\x00asm binary {{max-players}}",
	}
	dir := component(t, files)
	data, packed, err := pack(t, dir)
	if err != nil {
		t.Fatal(err)
	}
	s := store{}
	bp, err := read(t, data, s)
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(bp, packed) {
		t.Errorf("read back\n%+v\nwant what pack made\n%+v", bp, packed)
	}
	// A text file uses db-password and the environment motd, so both wait for
	// a start; the agent places the binary file as it is, so its braces count
	// for nothing.
	for name, restart := range map[string]bool{"db-password": true, "motd": true, "max-players": false, "online": false} {
		if bp.Settings[name].Restart != restart {
			t.Errorf("setting %s: restart %v, want %v", name, bp.Settings[name].Restart, restart)
		}
	}
	var paths []string
	for _, f := range bp.Files {
		paths = append(paths, f.Path)
		want := files["files/"+f.Path]
		if f.Path == "plugins/lobby.wasm" {
			want = files["target/release/lobby.wasm"]
		}
		if s[f.SHA256] != want {
			t.Errorf("%s holds %q, want %q", f.Path, s[f.SHA256], want)
		}
	}
	if want := []string{"plugins/lobby.wasm", "plugins/x/conf.yml", "server.properties"}; !reflect.DeepEqual(paths, want) {
		t.Errorf("packed files %q, want %q", paths, want)
	}
	if again, _, _ := pack(t, dir); !bytes.Equal(again, data) {
		t.Error("packing the same folder twice gave different zips")
	}

	// A folder pack must refuse.
	for _, c := range []struct {
		name  string
		edit  func(dir string)
		error string
	}{
		{"missing build output", func(d string) { os.Remove(filepath.Join(d, "target/release/lobby.wasm")) }, "build it first"},
		{"build clashes with a file", func(d string) {
			os.MkdirAll(filepath.Join(d, "files/plugins"), 0o755)
			os.WriteFile(filepath.Join(d, "files/plugins/lobby.wasm"), []byte("old"), 0o644)
		}, "files/ holds a file at that path too"},
		{"symbolic link", func(d string) { os.Symlink("/etc/passwd", filepath.Join(d, "files/passwd")) }, "not a plain file"},
		{"broken blueprint.toml", func(d string) { os.WriteFile(filepath.Join(d, File), []byte("name = "), 0o644) }, File},
	} {
		d := component(t, files)
		c.edit(d)
		if _, _, err := pack(t, d); err == nil || !strings.Contains(err.Error(), c.error) {
			t.Errorf("%s: %v, want an error about %q", c.name, err, c.error)
		}
	}

	// A zip the panel must refuse.
	const small = "name = \"s\"\nversion = \"1.0.0\"\nplatform = \"paper\"\nrole = \"mode\"\nkept = false\nmemory = 512\nstart = \"./run\"\n"
	for _, c := range []struct {
		name    string
		entries []string
		error   string
	}{
		{"no blueprint.toml", []string{"files/a", "a"}, "holds no"},
		{"two blueprint.toml", []string{File, small, File, small}, "appears twice"},
		{"a path out of files/", []string{File, small, "files/../evil", "x"}, "must be relative"},
		{"an absolute path", []string{File, small, "files//etc/passwd", "x"}, "must be relative"},
		{"a file twice", []string{File, small, "files/a", "1", "files/a", "2"}, "appears twice"},
		{"something else", []string{File, small, "README.md", "x"}, "does not belong"},
		{"a broken definition", []string{File, "kept = 1"}, File},
	} {
		if _, err := read(t, zipOf(t, c.entries...), store{}); err == nil || !strings.Contains(err.Error(), c.error) {
			t.Errorf("%s: %v, want an error about %q", c.name, err, c.error)
		}
	}
	// Folder entries are fine.
	if _, err := read(t, zipOf(t, File, small, "files/", "", "files/a/", "", "files/a/b", "b"), store{}); err != nil {
		t.Errorf("a zip with folder entries: %v", err)
	}

	// The files together may not exceed the limit, however small the zip.
	defer func(old int64) { maxTotal = old }(maxTotal)
	maxTotal = 10
	if _, err := read(t, zipOf(t, File, small, "files/a", "12345", "files/b", "12345"), store{}); err != nil {
		t.Errorf("files of exactly the limit: %v", err)
	}
	if _, err := read(t, zipOf(t, File, small, "files/a", "12345", "files/b", "123456"), store{}); err == nil || !strings.Contains(err.Error(), "more than") {
		t.Errorf("files above the limit: %v", err)
	}
}
