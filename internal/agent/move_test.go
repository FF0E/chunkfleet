package agent

import (
	"archive/tar"
	"bytes"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"testing"
	"time"
)

// A moved folder arrives with its folders, files, modes and times, and
// without links; an archive cannot write outside the folder.
func TestPackFolder(t *testing.T) {
	src := t.TempDir()
	stamp := time.Date(2026, 12, 1, 10, 0, 0, 0, time.UTC)
	for p, content := range map[string]string{"world/level.dat": "\x00\x01level", "world/region/r.0.0.mca": "\x00region", "start.sh": "#!/bin/sh\n"} {
		path := filepath.Join(src, filepath.FromSlash(p))
		os.MkdirAll(filepath.Dir(path), 0o755)
		if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
			t.Fatal(err)
		}
		os.Chtimes(path, stamp, stamp)
	}
	os.Chmod(filepath.Join(src, "start.sh"), 0o755)
	os.Mkdir(filepath.Join(src, "empty"), 0o755)
	os.Symlink("/etc/passwd", filepath.Join(src, "paper.jar"))
	os.Symlink("/etc", filepath.Join(src, "plugins"))
	os.Symlink("level.dat", filepath.Join(src, "world", "link"))

	var buf bytes.Buffer
	if err := packFolder(src, &buf); err != nil {
		t.Fatal(err)
	}
	dst := t.TempDir()
	if err := unpackFolder(dst, bytes.NewReader(buf.Bytes())); err != nil {
		t.Fatal(err)
	}
	var got []string
	filepath.WalkDir(dst, func(path string, d fs.DirEntry, err error) error {
		if rel, _ := filepath.Rel(dst, path); rel != "." {
			got = append(got, filepath.ToSlash(rel))
		}
		return err
	})
	want := []string{"empty", "start.sh", "world", "world/level.dat", "world/region", "world/region/r.0.0.mca"}
	if !slices.Equal(got, want) {
		t.Errorf("unpacked %v, want %v", got, want)
	}
	if data, _ := os.ReadFile(filepath.Join(dst, "world", "region", "r.0.0.mca")); string(data) != "\x00region" {
		t.Errorf("r.0.0.mca holds %q", data)
	}
	if info, err := os.Stat(filepath.Join(dst, "start.sh")); err != nil || info.Mode().Perm() != 0o755 || !info.ModTime().Equal(stamp) {
		t.Errorf("start.sh: %v %v", info, err)
	}

	// A folder never made packs as an empty archive.
	buf.Reset()
	if err := packFolder(filepath.Join(src, "missing"), &buf); err != nil || buf.Len() == 0 {
		t.Errorf("packing a missing folder: %d bytes, %v", buf.Len(), err)
	}

	// Entries that leave the folder are refused, and links are skipped.
	for _, hdr := range []*tar.Header{
		{Name: "../evil", Typeflag: tar.TypeReg, Mode: 0o644},
		{Name: "/etc/evil", Typeflag: tar.TypeReg, Mode: 0o644},
		{Name: "a/../../evil", Typeflag: tar.TypeReg, Mode: 0o644},
		{Name: "link", Typeflag: tar.TypeSymlink, Linkname: "/etc"},
	} {
		var bad bytes.Buffer
		tw := tar.NewWriter(&bad)
		tw.WriteHeader(hdr)
		tw.Close()
		into := t.TempDir()
		folder := filepath.Join(into, "folder")
		os.Mkdir(folder, 0o755)
		err := unpackFolder(folder, &bad)
		if (err == nil) != (hdr.Typeflag == tar.TypeSymlink) {
			t.Errorf("%s: error %v", hdr.Name, err)
		}
		for _, p := range []string{filepath.Join(into, "evil"), filepath.Join(folder, "link")} {
			if _, err := os.Lstat(p); err == nil {
				t.Errorf("%s: made %s", hdr.Name, p)
			}
		}
	}
}
