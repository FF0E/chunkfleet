package agent

import (
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"maps"
	"net"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// defaultAddress is where an instance listens when the panel names no
// address, as a panel from before M1c does.
const defaultAddress = "127.0.0.1"

// values are what placeholders are filled with: the instance's settings, which
// the panel already merged with the blueprint's defaults and the network's
// values, and the instance's own facts. A fact wins over a setting of the same
// name, since it is what the instance really has. {{java}} comes later, and
// only for a blueprint that uses it, since it may mean a long download.
func values(in protocol.Instance, bp protocol.Blueprint) (map[string]string, error) {
	heap := in.Memory - bp.JavaOverhead
	if heap < 1 {
		return nil, fmt.Errorf("its memory of %d MB leaves no heap beside the blueprint's Java overhead of %d MB", in.Memory, bp.JavaOverhead)
	}
	address := in.Address
	if address == "" {
		address = defaultAddress
	}
	v := map[string]string{}
	maps.Copy(v, in.Settings)
	port := strconv.Itoa(in.Port)
	maps.Copy(v, map[string]string{
		"instance":  in.Name,
		"component": in.Component,
		"port":      port,
		"address":   address,
		"bind":      net.JoinHostPort(address, port),
		"memory":    strconv.Itoa(in.Memory),
		"heap":      strconv.Itoa(heap),
	})
	return v, nil
}

// fill replaces each {{name}} in s with its value. A name without a value is
// an error rather than left in place, so a typo or a missing setting never
// reaches a server's files unnoticed. Filled values are not read again, so a
// value may hold braces.
func fill(s string, values map[string]string) (string, error) {
	var missing []string
	out := protocol.Placeholder.ReplaceAllStringFunc(s, func(m string) string {
		v, ok := values[m[2:len(m)-2]]
		if !ok {
			missing = append(missing, m)
		}
		return v
	})
	if len(missing) > 0 {
		slices.Sort(missing)
		return "", fmt.Errorf("no value for %s", strings.Join(slices.Compact(missing), ", "))
	}
	return out, nil
}

// commandLine splits the start line at spaces, then fills each word, so a
// value never adds or splits arguments, and no shell ever reads it. A word
// that fills to nothing drops out, so a setting can hold an optional flag.
func commandLine(start string, values map[string]string) ([]string, error) {
	var args []string
	for _, word := range strings.Fields(start) {
		arg, err := fill(word, values)
		if err != nil {
			return nil, fmt.Errorf("start line: %w", err)
		}
		if arg != "" {
			args = append(args, arg)
		}
	}
	if len(args) == 0 {
		return nil, errors.New("the start line is empty")
	}
	return args, nil
}

// environment fills the blueprint's environment variables, in a fixed order.
func environment(env, values map[string]string) ([]string, error) {
	var list []string
	for _, name := range slices.Sorted(maps.Keys(env)) {
		v, err := fill(env[name], values)
		if err != nil {
			return nil, fmt.Errorf("environment variable %s: %w", name, err)
		}
		list = append(list, name+"="+v)
	}
	return list, nil
}

// install puts a blueprint's files into the instance folder dir. Downloads,
// and blueprint files that are not text, become symbolic links to the cache,
// so every instance shares one read only copy that stays the agent's: a
// server can read it but never change it, and handing the folder to the
// server's user (systemd mode) changes only the links, never the cached
// files, as a hard link would. Text files get their placeholders filled and
// are written afresh at every start. Files that an older blueprint version
// placed and this one lacks are removed; everything else, such as worlds and
// plugin data, stays. The list of placed files is kept in the file record.
//
// The agent may run as root while the server owns its folder, so every step
// goes through os.Root, which keeps it inside the folder, and place never
// follows a symbolic link.
func install(ctx context.Context, c *cache, dir, record string, bp protocol.Blueprint, values map[string]string) error {
	if !bp.Kept {
		// A fresh instance starts from a new copy every time.
		if err := os.RemoveAll(dir); err != nil {
			return err
		}
	}
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return err
	}
	root, err := os.OpenRoot(dir)
	if err != nil {
		return err
	}
	defer root.Close()
	link := func(src string) func(name string) error {
		return func(name string) error { return root.Symlink(src, name) }
	}
	var placed []string
	for _, f := range bp.Downloads {
		src, err := c.download(ctx, f.SHA256, f.URL)
		if err != nil {
			return fmt.Errorf("download %s: %w", f.Path, err)
		}
		if err := executable(src, f); err != nil {
			return err
		}
		if err := place(root, f.Path, link(src)); err != nil {
			return err
		}
		placed = append(placed, f.Path)
	}
	for _, f := range bp.Files {
		src, err := c.blueprintFile(ctx, f.SHA256)
		if err != nil {
			return fmt.Errorf("blueprint file %s: %w", f.Path, err)
		}
		put := link(src)
		text, err := isText(src)
		if err != nil {
			return err
		}
		if text {
			data, err := os.ReadFile(src)
			if err != nil {
				return err
			}
			filled, err := fill(string(data), values)
			if err != nil {
				return fmt.Errorf("file %s: %w", f.Path, err)
			}
			// Writable, since servers rewrite their own config files.
			mode := fs.FileMode(0o644)
			if f.Executable {
				mode = 0o755
			}
			put = func(name string) error { return writeNew(root, name, []byte(filled), mode) }
		} else if err := executable(src, f); err != nil {
			return err
		}
		if err := place(root, f.Path, put); err != nil {
			return err
		}
		placed = append(placed, f.Path)
	}
	old, _ := os.ReadFile(record)
	for _, p := range strings.Split(string(old), "\n") {
		if p != "" && localPath(p) && !slices.Contains(placed, p) {
			root.Remove(filepath.FromSlash(p))
		}
	}
	return writeAtomic(record, []byte(strings.Join(placed, "\n")+"\n"))
}

// executable gives a cached file its executable bits when the blueprint marks
// it a program. Its links in instance folders share them.
func executable(cached string, f protocol.File) error {
	if !f.Executable {
		return nil
	}
	return os.Chmod(cached, 0o555)
}

// place makes the file at the relative path p in the folder with put, after
// removing whatever was there, and after replacing each symbolic link on the
// way with a real folder. So a write never passes through a link, neither
// one to the cache, which would change the copy every instance shares, nor
// one a server planted, say towards /etc/shadow.
func place(root *os.Root, p string, put func(name string) error) error {
	if !localPath(p) {
		return fmt.Errorf("file path %q is not inside the instance's folder", p)
	}
	name := filepath.FromSlash(p)
	if err := mkdirs(root, filepath.Dir(name)); err != nil {
		return err
	}
	if err := root.Remove(name); err != nil && !errors.Is(err, fs.ErrNotExist) {
		return err
	}
	return put(name)
}

// mkdirs makes the folder dir in the root one level at a time, top first,
// and replaces a symbolic link on the way with a real folder.
func mkdirs(root *os.Root, dir string) error {
	if dir == "." {
		return nil
	}
	if err := mkdirs(root, filepath.Dir(dir)); err != nil {
		return err
	}
	info, err := root.Lstat(dir)
	switch {
	case err == nil && info.IsDir():
		return nil
	case err == nil && info.Mode()&fs.ModeSymlink != 0:
		if err := root.Remove(dir); err != nil {
			return err
		}
	case err == nil:
		return fmt.Errorf("%s is a file where the blueprint needs a folder", filepath.ToSlash(dir))
	case !errors.Is(err, fs.ErrNotExist):
		return err
	}
	return root.Mkdir(dir, 0o755)
}

// writeNew writes a new file in the root. O_EXCL refuses a path that exists,
// so the write cannot follow a link that appeared there since place cleared
// the path.
func writeNew(root *os.Root, name string, data []byte, mode fs.FileMode) error {
	f, err := root.OpenFile(name, os.O_WRONLY|os.O_CREATE|os.O_EXCL, mode)
	if err != nil {
		return err
	}
	_, err = f.Write(data)
	if cerr := f.Close(); err == nil {
		err = cerr
	}
	return err
}

// localPath reports whether a blueprint's file path stays inside the instance
// folder. The panel checks this too, but the agent is the one that writes.
func localPath(p string) bool {
	return fs.ValidPath(p) && p != "." && filepath.IsLocal(filepath.FromSlash(p))
}

// isText tells a file whose placeholders get filled from one placed as it is,
// by protocol.Text, as the blueprint's parser does.
func isText(path string) (bool, error) {
	f, err := os.Open(path)
	if err != nil {
		return false, err
	}
	defer f.Close()
	head := make([]byte, 8000)
	n, err := io.ReadFull(f, head)
	if err != nil && err != io.EOF && err != io.ErrUnexpectedEOF {
		return false, err
	}
	return protocol.Text(head[:n]), nil
}

// writeAtomic replaces a file in one step, so a crash never leaves half of it.
// The file is readable only by the agent's user, since it may hold secrets.
func writeAtomic(path string, data []byte) error {
	tmp, err := os.CreateTemp(filepath.Dir(path), ".tmp-*")
	if err != nil {
		return err
	}
	defer os.Remove(tmp.Name()) // fails harmlessly once the file has its name
	_, err = tmp.Write(data)
	if err == nil {
		err = tmp.Sync()
	}
	if cerr := tmp.Close(); err == nil {
		err = cerr
	}
	if err != nil {
		return err
	}
	return os.Rename(tmp.Name(), path)
}
