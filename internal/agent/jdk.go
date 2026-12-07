package agent

import (
	"archive/tar"
	"compress/gzip"
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"strings"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// usesJava reports whether a blueprint starts with {{java}}, the only reason
// to fetch the network's JDK. Pumpkin needs none.
func usesJava(bp protocol.Blueprint) bool {
	if strings.Contains(bp.Start, "{{java}}") {
		return true
	}
	for _, v := range bp.Env {
		if strings.Contains(v, "{{java}}") {
			return true
		}
	}
	return false
}

// jdk returns the java program of the JDK that the panel pins in its global
// settings. The agent fetches the .tar.gz once, unpacks it into its
// cache, and keeps only the unpacked copy, which every Java instance on the
// machine shares.
func (c *cache) jdk(ctx context.Context, url, sum string) (string, error) {
	if url == "" || sum == "" {
		return "", errors.New("the start line needs {{java}}, but the panel names no JDK: set jdk-url and jdk-sha256 in its global settings")
	}
	if !sha256Re.MatchString(sum) {
		return "", fmt.Errorf("the JDK's SHA-256 %q is not 64 hexadecimal digits", sum)
	}
	dir := filepath.Join(c.dir, sum+".jdk")
	// The whole way from the check to the unpacking is one step, so an
	// instance that starts beside another waits for the unpacked copy rather
	// than fetching the tarball again once the other has removed it.
	c.jdkMu.Lock()
	defer c.jdkMu.Unlock()
	if java, ok := findJava(dir); ok {
		return java, nil
	}
	tarball, err := c.download(ctx, sum, url)
	if err != nil {
		return "", fmt.Errorf("the JDK: %w", err)
	}
	tmp, err := os.MkdirTemp(c.dir, partPrefix+"*")
	if err != nil {
		return "", err
	}
	defer os.RemoveAll(tmp) // finds nothing once the folder has its name
	// Open to all, like the rest of the JDK, for servers that run as their
	// own users (systemd mode).
	if err := os.Chmod(tmp, 0o755); err != nil {
		return "", err
	}
	if err := unpack(tarball, tmp); err != nil {
		return "", fmt.Errorf("the JDK from %s: %w", url, err)
	}
	if _, ok := findJava(tmp); !ok {
		return "", fmt.Errorf("the JDK from %s holds no bin/java", url)
	}
	if err := os.Rename(tmp, dir); err != nil {
		return "", err
	}
	os.Remove(tarball) // the unpacked copy is all that is needed from now on
	java, _ := findJava(dir)
	return java, nil
}

// findJava finds bin/java in an unpacked JDK: at its top, or inside its one
// top folder, as in the tarballs of jdk.java.net (jdk-27.0.1.1/bin/java). The
// path is absolute, since instances start in their own folders.
func findJava(dir string) (string, bool) {
	candidates := []string{filepath.Join(dir, "bin", "java")}
	if entries, err := os.ReadDir(dir); err == nil && len(entries) == 1 && entries[0].IsDir() {
		candidates = append(candidates, filepath.Join(dir, entries[0].Name(), "bin", "java"))
	}
	for _, p := range candidates {
		if info, err := os.Stat(p); err == nil && info.Mode().IsRegular() && info.Mode()&0o111 != 0 {
			abs, err := filepath.Abs(p)
			return abs, err == nil
		}
	}
	return "", false
}

// unpack unpacks a .tar.gz into the empty folder dir. Nothing may land
// outside dir: entries must have relative paths, nothing is written through a
// symbolic link, and links may point only within the archive, as the JDK's
// legal notices do (../java.base/LICENSE). Files come out read only, so no
// instance can change what all of them share.
func unpack(tarball, dir string) error {
	f, err := os.Open(tarball)
	if err != nil {
		return err
	}
	defer f.Close()
	gz, err := gzip.NewReader(f)
	if err != nil {
		return fmt.Errorf("not a .tar.gz archive: %w", err)
	}
	tr := tar.NewReader(gz)
	for {
		h, err := tr.Next()
		if err == io.EOF {
			return nil
		} else if err != nil {
			return err
		}
		name := filepath.FromSlash(h.Name)
		if !filepath.IsLocal(name) {
			return fmt.Errorf("%q points outside the archive", h.Name)
		}
		if err := noLinkOnTheWay(dir, name); err != nil {
			return err
		}
		path := filepath.Join(dir, name)
		switch h.Typeflag {
		case tar.TypeDir:
			err = os.MkdirAll(path, 0o755)
		case tar.TypeReg:
			err = writeFile(path, tr, fs.FileMode(h.Mode)&0o555|0o444)
		case tar.TypeSymlink:
			target := filepath.FromSlash(h.Linkname)
			if filepath.IsAbs(target) || !filepath.IsLocal(filepath.Join(filepath.Dir(name), target)) {
				return fmt.Errorf("the link %q points outside the archive", h.Name)
			}
			if err = os.MkdirAll(filepath.Dir(path), 0o755); err == nil {
				err = os.Symlink(target, path)
			}
		case tar.TypeXGlobalHeader:
			// only metadata
		default:
			return fmt.Errorf("%q is of a kind the agent does not unpack", h.Name)
		}
		if err != nil {
			return err
		}
	}
}

// noLinkOnTheWay refuses a path inside dir that passes through a symbolic
// link, since a link to a folder could carry a write anywhere.
func noLinkOnTheWay(dir, name string) error {
	p := dir
	for _, part := range strings.Split(filepath.Dir(name), string(filepath.Separator)) {
		if part == "." {
			continue
		}
		p = filepath.Join(p, part)
		info, err := os.Lstat(p)
		if errors.Is(err, fs.ErrNotExist) {
			return nil // the rest of the way is made new
		} else if err != nil {
			return err
		}
		if info.Mode()&fs.ModeSymlink != 0 {
			return fmt.Errorf("%q lies behind a symbolic link", name)
		}
	}
	return nil
}

// writeFile writes a new file. O_EXCL refuses a path that exists, so an entry
// can never write through a link an earlier entry made.
func writeFile(path string, r io.Reader, perm fs.FileMode) error {
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		return err
	}
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
	if err != nil {
		return err
	}
	_, err = io.Copy(f, r)
	if cerr := f.Close(); err == nil {
		err = cerr
	}
	if err != nil {
		return err
	}
	return os.Chmod(path, perm)
}
