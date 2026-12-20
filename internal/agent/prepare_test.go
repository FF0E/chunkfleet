package agent

import (
	"context"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

func TestPlaceholders(t *testing.T) {
	vals := map[string]string{"port": "30066", "motd": "A {{port}} game", "flags": "", "name": "two words"}
	for _, c := range []struct{ in, want, err string }{
		{"server-port={{port}}", "server-port=30066", ""},
		{"{{port}}:{{port}}", "30066:30066", ""},
		{"motd={{motd}}", "motd=A {{port}} game", ""}, // a value is not filled again
		{"generator-settings={} {{ port }} {{Port}} {port} {{}}", "generator-settings={} {{ port }} {{Port}} {port} {{}}", ""},
		{"a={{nope}} b={{gone}} c={{nope}}", "", "no value for {{gone}}, {{nope}}"},
	} {
		got, err := fill(c.in, vals)
		if got != c.want || (err == nil) != (c.err == "") || (err != nil && err.Error() != c.err) {
			t.Errorf("fill(%q) = %q, %v; want %q, %q", c.in, got, err, c.want, c.err)
		}
	}

	args, err := commandLine("java  -Xmx{{port}}M {{flags}} -jar paper.jar --motd {{name}}", vals)
	if want := []string{"java", "-Xmx30066M", "-jar", "paper.jar", "--motd", "two words"}; err != nil || !slices.Equal(args, want) {
		t.Errorf("command line %q, %v; want %q", args, err, want)
	}
	if _, err := commandLine("{{java}} -jar paper.jar", vals); err == nil || !strings.Contains(err.Error(), "{{java}}") {
		t.Errorf("start line with an unknown placeholder: %v", err)
	}
	if _, err := commandLine("{{flags}}", vals); err == nil {
		t.Error("a start line that fills to nothing was accepted")
	}

	// The instance's own facts win over settings of the same name.
	in := protocol.Instance{Name: "smp-1", Component: "smp", Port: 30067, Address: "127.0.0.1", Memory: 2048, Settings: map[string]string{"port": "1", "motd": "Hi"}}
	v, err := values(in, protocol.Module{JavaOverhead: 400})
	if err != nil || v["port"] != "30067" || v["heap"] != "1648" || v["bind"] != "127.0.0.1:30067" || v["motd"] != "Hi" || v["instance"] != "smp-1" {
		t.Errorf("values %v, %v", v, err)
	}
	in.Address = "0.0.0.0"
	if v, _ := values(in, protocol.Module{}); v["address"] != "0.0.0.0" || v["bind"] != "0.0.0.0:30067" {
		t.Errorf("values with the proxy's address: %v", v)
	}
	in.Memory = 400
	if _, err := values(in, protocol.Module{JavaOverhead: 400}); err == nil {
		t.Error("memory without room for a heap was accepted")
	}
}

func TestInstall(t *testing.T) {
	root := t.TempDir()
	c := &cache{dir: filepath.Join(root, "cache")}
	os.MkdirAll(c.dir, 0o755)
	cached := func(content string) string {
		sum := hash(content)
		if err := os.WriteFile(filepath.Join(c.dir, sum), []byte(content), 0o444); err != nil {
			t.Fatal(err)
		}
		return sum
	}
	conf, plugin, jar, program := cached("port={{port}}\n"), cached("PK\x03\x04\x00binary {{port}}"), cached("jar"), cached("\x7fELF\x00")
	dir := filepath.Join(root, "instances", "smp-1")
	read := func(p string) string {
		data, _ := os.ReadFile(filepath.Join(dir, p))
		return string(data)
	}
	// A cached file is placed as a symbolic link to the cache, never as a
	// hard link, which handing the folder to a server's user would hand over.
	sameAsCache := func(p, sum string) bool {
		target, err := os.Readlink(filepath.Join(dir, p))
		return err == nil && target == filepath.Join(c.dir, sum)
	}
	vals := map[string]string{"port": "30067"}
	ctx := context.Background()

	v1 := protocol.Module{Kept: true,
		Downloads: []protocol.File{{Path: "server.jar", URL: "http://unused.invalid/server.jar", SHA256: jar},
			{Path: "pumpkin", URL: "http://unused.invalid/pumpkin", SHA256: program, Executable: true}},
		Files: []protocol.File{{Path: "server.properties", SHA256: conf}, {Path: "plugins/Old.jar", SHA256: plugin}}}
	if err := install(ctx, c, dir, dir+".files", v1, vals); err != nil {
		t.Fatal(err)
	}
	if read("server.properties") != "port=30067\n" || !sameAsCache("server.jar", jar) || !sameAsCache("plugins/Old.jar", plugin) {
		t.Errorf("after the first install: properties %q, jar linked %v, plugin linked %v",
			read("server.properties"), sameAsCache("server.jar", jar), sameAsCache("plugins/Old.jar", plugin))
	}
	// Only a program marked executable gets the executable bits.
	mode := func(p string) os.FileMode {
		info, _ := os.Stat(filepath.Join(dir, p))
		return info.Mode().Perm()
	}
	if mode("pumpkin") != 0o555 || mode("server.jar") != 0o444 {
		t.Errorf("modes: pumpkin %v, server.jar %v; want r-xr-xr-x and r--r--r--", mode("pumpkin"), mode("server.jar"))
	}

	// The server's own files stay, and a newer version's dropped plugin goes.
	os.MkdirAll(filepath.Join(dir, "world"), 0o755)
	os.WriteFile(filepath.Join(dir, "world", "level.dat"), []byte("world"), 0o644)
	v2 := v1
	v2.Files = v1.Files[:1]
	if err := install(ctx, c, dir, dir+".files", v2, vals); err != nil {
		t.Fatal(err)
	}
	if _, err := os.Stat(filepath.Join(dir, "plugins", "Old.jar")); err == nil || read("world/level.dat") != "world" {
		t.Errorf("after the upgrade: Old.jar still there (%v) or the world gone (%q)", err, read("world/level.dat"))
	}

	// A text file in place of a link to the cache must not write through it.
	v3 := v2
	v3.Files = []protocol.File{{Path: "server.jar", SHA256: conf}}
	v3.Downloads = nil
	if err := install(ctx, c, dir, dir+".files", v3, vals); err != nil {
		t.Fatal(err)
	}
	if data, _ := os.ReadFile(filepath.Join(c.dir, jar)); string(data) != "jar" || read("server.jar") != "port=30067\n" {
		t.Errorf("the cached jar holds %q and the instance's server.jar %q", data, read("server.jar"))
	}

	// A fresh instance starts from a new copy.
	v3.Kept = false
	if err := install(ctx, c, dir, dir+".files", v3, vals); err != nil {
		t.Fatal(err)
	}
	if read("world/level.dat") != "" {
		t.Error("a fresh instance kept its old files")
	}

	v3.Files = []protocol.File{{Path: "../escape.txt", SHA256: conf}}
	if err := install(ctx, c, dir, dir+".files", v3, vals); err == nil {
		t.Error("a path out of the instance's folder was accepted")
	}
}

// TestInstallLinks plants symbolic links in an instance folder, as a server
// that owns its folder could, and checks that the agent, which may run as
// root, never writes through them.
func TestInstallLinks(t *testing.T) {
	root := t.TempDir()
	c := &cache{dir: filepath.Join(root, "cache")}
	os.MkdirAll(c.dir, 0o755)
	cached := func(content string) string {
		sum := hash(content)
		if err := os.WriteFile(filepath.Join(c.dir, sum), []byte(content), 0o444); err != nil {
			t.Fatal(err)
		}
		return sum
	}
	conf, jar := cached("port={{port}}\n"), cached("jar")
	outside := filepath.Join(root, "outside")
	os.MkdirAll(outside, 0o755)
	os.WriteFile(filepath.Join(outside, "shadow"), []byte("secret"), 0o600)
	dir := filepath.Join(root, "instances", "smp-1")
	os.MkdirAll(dir, 0o755)
	for link, target := range map[string]string{
		"server.properties": filepath.Join(outside, "shadow"), // a file outside
		"plugins":           outside,                          // a folder outside
		"eula.txt":          filepath.Join(c.dir, jar),        // a cached file
		"old.txt":           filepath.Join(outside, "shadow"), // a file an older version placed
	} {
		if err := os.Symlink(target, filepath.Join(dir, link)); err != nil {
			t.Fatal(err)
		}
	}
	os.WriteFile(dir+".files", []byte("old.txt\n"), 0o600)
	mod := protocol.Module{Kept: true,
		Downloads: []protocol.File{{Path: "plugins/x.jar", URL: "http://unused.invalid/x.jar", SHA256: jar}},
		Files:     []protocol.File{{Path: "server.properties", SHA256: conf}, {Path: "plugins/x/config.yml", SHA256: conf}, {Path: "eula.txt", SHA256: conf}}}
	if err := install(context.Background(), c, dir, dir+".files", mod, map[string]string{"port": "30067"}); err != nil {
		t.Fatal(err)
	}
	if data, _ := os.ReadFile(filepath.Join(outside, "shadow")); string(data) != "secret" {
		t.Errorf("the file outside holds %q", data)
	}
	if entries, _ := os.ReadDir(outside); len(entries) != 1 {
		t.Errorf("the folder outside holds %d entries, want only its own file", len(entries))
	}
	if data, _ := os.ReadFile(filepath.Join(c.dir, jar)); string(data) != "jar" {
		t.Errorf("the cached file holds %q", data)
	}
	for _, p := range []string{"server.properties", "eula.txt", "plugins/x/config.yml"} {
		info, err := os.Lstat(filepath.Join(dir, p))
		data, _ := os.ReadFile(filepath.Join(dir, p))
		if err != nil || !info.Mode().IsRegular() || string(data) != "port=30067\n" {
			t.Errorf("%s: %v, mode %v, content %q; want a new file", p, err, info.Mode(), data)
		}
	}
	if info, err := os.Lstat(filepath.Join(dir, "plugins")); err != nil || !info.IsDir() {
		t.Errorf("plugins: %v; want a real folder in place of the link", err)
	}
	if _, err := os.Lstat(filepath.Join(dir, "old.txt")); err == nil {
		t.Error("the dropped file's link is still there")
	}
}
