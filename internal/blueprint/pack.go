package blueprint

import (
	"archive/zip"
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// packTime is every zip entry's time, so the same folder always packs into
// the same bytes. Zip cannot store times before 1980.
var packTime = time.Date(1980, 1, 1, 0, 0, 0, 0, time.UTC)

// maxTotal bounds the files of one zip together, far above any blueprint, so
// a zip that unpacks into far more than it weighs cannot fill the panel's disk.
// Tests lower it.
var maxTotal int64 = 1 << 30

// Pack packs the component folder dir into a blueprint zip written to w, and
// returns the blueprint's manifest. The zip holds blueprint.toml as it is,
// every file in files/, and each build output at its path. Downloads stay as URL and SHA-256 in blueprint.toml.
func Pack(dir string, w io.Writer) (protocol.Blueprint, error) {
	def, err := os.ReadFile(filepath.Join(dir, File))
	if err != nil {
		return protocol.Blueprint{}, err
	}
	d, err := parse(def)
	if err != nil {
		return protocol.Blueprint{}, err
	}
	contents := map[string][]byte{} // by path in the instance's folder
	root := filepath.Join(dir, "files")
	err = filepath.WalkDir(root, func(p string, e fs.DirEntry, err error) error {
		if err != nil {
			if p == root && errors.Is(err, fs.ErrNotExist) {
				return fs.SkipAll // a blueprint may consist of downloads only
			}
			return err
		}
		if e.IsDir() {
			return nil
		}
		rel, err := filepath.Rel(root, p)
		if err != nil {
			return err
		}
		rel = filepath.ToSlash(rel)
		if !e.Type().IsRegular() {
			return fmt.Errorf("files/%s is not a plain file; pack takes only plain files", rel)
		}
		data, err := os.ReadFile(p)
		contents[rel] = data
		return err
	})
	if err != nil {
		return protocol.Blueprint{}, err
	}
	for _, b := range d.Builds {
		if _, ok := contents[b.Path]; ok {
			return protocol.Blueprint{}, fmt.Errorf("%s: build %s: files/ holds a file at that path too", File, b.Path)
		}
		data, err := os.ReadFile(filepath.Join(dir, filepath.FromSlash(b.From)))
		if errors.Is(err, fs.ErrNotExist) {
			return protocol.Blueprint{}, fmt.Errorf("%s: build %s: %s is missing; build it first", File, b.Path, b.From)
		} else if err != nil {
			return protocol.Blueprint{}, err
		}
		contents[b.Path] = data
	}

	paths := slices.Sorted(maps.Keys(contents))
	var files []protocol.File
	used := map[string]bool{}
	for _, p := range paths {
		sum := sha256.Sum256(contents[p])
		files = append(files, protocol.File{Path: p, SHA256: hex.EncodeToString(sum[:])})
		if protocol.Text(contents[p]) {
			placeholders(used, contents[p])
		}
	}
	bp := d.manifest(files, used)
	if err := check(bp); err != nil {
		return bp, fmt.Errorf("%s: %w", File, err)
	}

	zw := zip.NewWriter(w)
	add := func(name string, data []byte) error {
		f, err := zw.CreateHeader(&zip.FileHeader{Name: name, Method: zip.Deflate, Modified: packTime})
		if err != nil {
			return err
		}
		_, err = f.Write(data)
		return err
	}
	if err := add(File, def); err != nil {
		return bp, err
	}
	for _, p := range paths {
		if err := add("files/"+p, contents[p]); err != nil {
			return bp, err
		}
	}
	return bp, zw.Close()
}

// Read reads a blueprint zip as Pack makes it and returns its checked
// manifest. It calls put for each file in files/, to store it, and put
// returns the SHA-256 of what it stored.
func Read(zr *zip.Reader, put func(io.Reader) (string, error)) (protocol.Blueprint, error) {
	var def *zip.File
	entries := map[string]*zip.File{} // by path in the instance's folder
	for _, f := range zr.File {
		switch {
		case f.Name == File:
			if def != nil {
				return protocol.Blueprint{}, fmt.Errorf("%s appears twice in the zip", File)
			}
			def = f
		case strings.HasSuffix(f.Name, "/"):
			// a folder entry carries nothing
		case strings.HasPrefix(f.Name, "files/"):
			p := strings.TrimPrefix(f.Name, "files/")
			if !fs.ValidPath(p) {
				return protocol.Blueprint{}, fmt.Errorf("%s: a file path must be relative, with forward slashes and no . or .. parts", f.Name)
			}
			if entries[p] != nil {
				return protocol.Blueprint{}, fmt.Errorf("%s appears twice in the zip", f.Name)
			}
			entries[p] = f
		default:
			return protocol.Blueprint{}, fmt.Errorf("%s does not belong in a blueprint zip, which holds %s and files/", f.Name, File)
		}
	}
	if def == nil {
		return protocol.Blueprint{}, fmt.Errorf("the zip holds no %s; make it with chunkfleet pack", File)
	}
	data, err := readAll(def, 1<<20)
	if err != nil {
		return protocol.Blueprint{}, err
	}
	d, err := parse(data)
	if err != nil {
		return protocol.Blueprint{}, err
	}
	budget := maxTotal
	var files []protocol.File
	used := map[string]bool{}
	for _, p := range slices.Sorted(maps.Keys(entries)) {
		rc, err := entries[p].Open()
		if err != nil {
			return protocol.Blueprint{}, fmt.Errorf("files/%s: %w", p, err)
		}
		lr := &io.LimitedReader{R: rc, N: budget + 1}
		var t textFile
		sum, err := put(io.TeeReader(lr, &t))
		rc.Close()
		if err != nil {
			return protocol.Blueprint{}, fmt.Errorf("files/%s: %w", p, err)
		}
		if lr.N == 0 {
			return protocol.Blueprint{}, errors.New("the files in the zip come to more than 1 GiB")
		}
		budget = lr.N - 1
		files = append(files, protocol.File{Path: p, SHA256: sum})
		if !t.binary {
			placeholders(used, t.data.Bytes())
		}
	}
	bp := d.manifest(files, used)
	if err := check(bp); err != nil {
		return bp, fmt.Errorf("%s: %w", File, err)
	}
	return bp, nil
}

// textFile keeps what passes through it, so its placeholders can be found,
// until its first bytes show that it is not a text file.
type textFile struct {
	data   bytes.Buffer
	binary bool
}

func (t *textFile) Write(p []byte) (int, error) {
	if !t.binary {
		t.data.Write(p)
		if !protocol.Text(t.data.Bytes()) {
			t.binary, t.data = true, bytes.Buffer{}
		}
	}
	return len(p), nil
}

// readAll reads a small zip entry, refusing one above limit bytes.
func readAll(f *zip.File, limit int64) ([]byte, error) {
	rc, err := f.Open()
	if err != nil {
		return nil, fmt.Errorf("%s: %w", f.Name, err)
	}
	defer rc.Close()
	data, err := io.ReadAll(io.LimitReader(rc, limit+1))
	if err != nil {
		return nil, fmt.Errorf("%s: %w", f.Name, err)
	}
	if int64(len(data)) > limit {
		return nil, fmt.Errorf("%s is larger than %d bytes", f.Name, limit)
	}
	return data, nil
}
