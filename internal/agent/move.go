package agent

import (
	"archive/tar"
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"
)

// Moving a kept instance to another machine (architecture, section 10):
// the agent of the machine it leaves stops it and sends its folder to the
// panel as a tar archive, and the agent of the machine it goes to unpacks
// that archive in place of the instance's folder before its first start
// there. The folder it leaves stays, as a deleted kept instance's does, for
// the admin to remove by hand.

// sendFolder streams the instance's folder to the panel as it packs it, so a
// big world needs neither memory nor disk for a copy.
func (i *instance) sendFolder(ctx context.Context) error {
	pr, pw := io.Pipe()
	defer pr.Close() // ends the packing when the request ends early
	go func() { pw.CloseWithError(packFolder(i.dir, pw)) }()
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, i.a.cfg.Panel+"/v1/agent/upload/"+i.name, pr)
	if err != nil {
		return err
	}
	req.Header.Set("Authorization", "Bearer "+i.a.cfg.Token)
	req.Header.Set("Content-Type", "application/x-tar")
	resp, err := i.a.client.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusNoContent {
		return answerError(resp)
	}
	return nil
}

// unpack puts the folder that came with a move in place of the instance's
// folder, before the instance's first start on this machine. A marker file
// names the archive it came from, so it happens once. A folder the instance
// left here before, when it ran here earlier, stays beside it as
// <name>.replaced-<time>, since the platform never deletes a world.
func (i *instance) unpack(ctx context.Context, sum string) error {
	marker := i.base + ".archive"
	if sum == "" {
		return nil
	}
	if done, _ := os.ReadFile(marker); string(done) == sum {
		return nil
	}
	src, err := i.a.cache.blueprintFile(ctx, sum) // from the panel's store, checked against its SHA-256
	if err != nil {
		return fmt.Errorf("the folder from the old machine: %w", err)
	}
	f, err := os.Open(src)
	if err != nil {
		return err
	}
	defer f.Close()
	part := i.dir + ".part" // so a try that fails leaves nothing in the folder's place
	if err := os.RemoveAll(part); err != nil {
		return err
	}
	if err := os.MkdirAll(part, 0o755); err != nil {
		return err
	}
	if err := unpackFolder(part, f); err != nil {
		return fmt.Errorf("the folder from the old machine: %w", err)
	}
	if _, err := os.Lstat(i.dir); err == nil {
		old := fmt.Sprintf("%s.replaced-%d", i.dir, time.Now().Unix())
		if err := os.Rename(i.dir, old); err != nil {
			return err
		}
		i.log.Info("the folder the instance left here before stays beside the one it brought", "folder", old)
	}
	if err := os.Rename(part, i.dir); err != nil {
		return err
	}
	if err := writeAtomic(marker, []byte(sum)); err != nil {
		return err
	}
	os.Remove(src) // the folder holds it now
	i.log.Info("unpacked the folder the instance brought from its old machine")
	note(i.base+".log", "unpacked the folder the instance brought from its old machine")
	return nil
}

// packFolder writes the folder dir to w as a tar archive: its folders and
// regular files, with their modes and times. Symbolic links stay behind:
// those the agent made point into its cache, which the new machine fills
// itself, and one a server made could point anywhere, as could anything else
// that is not a plain file. The server is stopped, so nothing changes while
// it packs.
func packFolder(dir string, w io.Writer) error {
	tw := tar.NewWriter(w)
	root, err := os.OpenRoot(dir)
	if errors.Is(err, fs.ErrNotExist) {
		return tw.Close() // a folder never made, before a first start
	} else if err != nil {
		return err
	}
	defer root.Close()
	err = fs.WalkDir(root.FS(), ".", func(p string, d fs.DirEntry, err error) error {
		if err != nil || p == "." {
			return err
		}
		info, err := d.Info()
		if err != nil {
			return err
		}
		hdr := &tar.Header{Name: p, Mode: int64(info.Mode().Perm()), ModTime: info.ModTime()}
		switch {
		case d.IsDir():
			hdr.Typeflag, hdr.Name = tar.TypeDir, p+"/"
			return tw.WriteHeader(hdr)
		case !d.Type().IsRegular():
			return nil
		}
		hdr.Typeflag, hdr.Size = tar.TypeReg, info.Size()
		f, err := root.Open(filepath.FromSlash(p))
		if err != nil {
			return err
		}
		defer f.Close()
		if err := tw.WriteHeader(hdr); err != nil {
			return err
		}
		_, err = io.CopyN(tw, f, info.Size())
		return err
	})
	if err != nil {
		return err
	}
	return tw.Close()
}

// unpackFolder unpacks a tar archive that packFolder made into the folder
// dir. Every write goes through os.Root and refuses an existing path, so no
// entry lands outside the folder or passes through a link; anything but
// folders and regular files is skipped.
func unpackFolder(dir string, r io.Reader) error {
	root, err := os.OpenRoot(dir)
	if err != nil {
		return err
	}
	defer root.Close()
	tr := tar.NewReader(r)
	for {
		hdr, err := tr.Next()
		if err == io.EOF {
			return nil
		} else if err != nil {
			return err
		}
		p := strings.TrimSuffix(hdr.Name, "/")
		if !localPath(p) {
			return fmt.Errorf("%q is not inside the folder", hdr.Name)
		}
		name := filepath.FromSlash(p)
		switch hdr.Typeflag {
		case tar.TypeDir:
			if err := mkdirs(root, name); err != nil {
				return err
			}
		case tar.TypeReg:
			if err := mkdirs(root, filepath.Dir(name)); err != nil {
				return err
			}
			f, err := root.OpenFile(name, os.O_WRONLY|os.O_CREATE|os.O_EXCL, fs.FileMode(hdr.Mode).Perm())
			if err != nil {
				return err
			}
			_, err = io.Copy(f, tr)
			if cerr := f.Close(); err == nil {
				err = cerr
			}
			if err != nil {
				return err
			}
			if err := root.Chtimes(name, hdr.ModTime, hdr.ModTime); err != nil {
				return err
			}
		}
	}
}
