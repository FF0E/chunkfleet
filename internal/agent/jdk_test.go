package agent

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"context"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"
)

// entry is one entry of a test tarball: a folder (name ending in /), a file,
// or a link when link is set.
type entry struct {
	name, body, link string
	mode             int64
}

func tarball(t *testing.T, entries ...entry) []byte {
	t.Helper()
	var buf bytes.Buffer
	gz := gzip.NewWriter(&buf)
	tw := tar.NewWriter(gz)
	for _, e := range entries {
		h := &tar.Header{Name: e.name, Mode: e.mode, Size: int64(len(e.body)), Typeflag: tar.TypeReg}
		switch {
		case e.link != "":
			h.Typeflag, h.Linkname, h.Size = tar.TypeSymlink, e.link, 0
		case strings.HasSuffix(e.name, "/"):
			h.Typeflag, h.Mode = tar.TypeDir, 0o755
		}
		if h.Mode == 0 {
			h.Mode = 0o644
		}
		if err := tw.WriteHeader(h); err != nil {
			t.Fatal(err)
		}
		tw.Write([]byte(e.body))
	}
	tw.Close()
	gz.Close()
	return buf.Bytes()
}

func TestJDK(t *testing.T) {
	good := tarball(t,
		entry{name: "jdk-27/"},
		entry{name: "jdk-27/bin/java", body: "#!/bin/sh\n", mode: 0o755},
		entry{name: "jdk-27/lib/modules", body: "modules", mode: 0o644},
		entry{name: "jdk-27/legal/java.base/LICENSE", body: "GPL"},
		entry{name: "jdk-27/legal/java.sql/LICENSE", link: "../java.base/LICENSE"},
	)
	var mu sync.Mutex
	files := map[string][]byte{"/good.tar.gz": good, "/not.tar.gz": []byte("plain text")}
	requests := 0
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		requests++
		body, ok := files[r.URL.Path]
		mu.Unlock()
		if !ok {
			http.NotFound(w, r)
			return
		}
		w.Write(body)
	}))
	defer srv.Close()
	c := &cache{dir: t.TempDir(), client: srv.Client()}
	ctx := context.Background()

	java, err := c.jdk(ctx, srv.URL+"/good.tar.gz", hash(string(good)))
	if err != nil {
		t.Fatal(err)
	}
	if !filepath.IsAbs(java) || !strings.HasSuffix(java, filepath.Join("jdk-27", "bin", "java")) {
		t.Errorf("java is %q", java)
	}
	home := filepath.Dir(filepath.Dir(java))
	mode := func(p string) os.FileMode {
		info, err := os.Stat(filepath.Join(home, p))
		if err != nil {
			t.Error(err)
			return 0
		}
		return info.Mode().Perm()
	}
	if mode("bin/java") != 0o555 || mode("lib/modules") != 0o444 {
		t.Errorf("modes: java %v, modules %v; want both read only, java executable", mode("bin/java"), mode("lib/modules"))
	}
	if data, err := os.ReadFile(filepath.Join(home, "legal/java.sql/LICENSE")); err != nil || string(data) != "GPL" {
		t.Errorf("the link to a legal notice gives %q, %v", data, err)
	}
	// Only the unpacked copy stays, and the next start needs no download.
	if _, err := os.Stat(filepath.Join(c.dir, hash(string(good)))); err == nil {
		t.Error("the tarball stayed in the cache")
	}
	again, err := c.jdk(ctx, srv.URL+"/good.tar.gz", hash(string(good)))
	if mu.Lock(); err != nil || again != java || requests != 1 {
		t.Errorf("second call: %q, %v after %d requests", again, err, requests)
	}
	mu.Unlock()

	for _, c := range []struct {
		name    string
		entries []entry
		error   string
	}{
		{"a path out of the folder", []entry{{name: "jdk/bin/java", mode: 0o755}, {name: "../escape", body: "x"}}, "outside the archive"},
		{"an absolute path", []entry{{name: "/etc/escape", body: "x"}}, "outside the archive"},
		{"an absolute link", []entry{{name: "jdk/passwd", link: "/etc/passwd"}}, "points outside"},
		{"a link out of the folder", []entry{{name: "jdk/up", link: "../../.."}}, "points outside"},
		{"a write through a link", []entry{{name: "jdk/lib", link: "."}, {name: "jdk/lib/x", body: "x"}}, "behind a symbolic link"},
		{"no java", []entry{{name: "jdk/bin/javac", mode: 0o755}}, "no bin/java"},
	} {
		data := tarball(t, c.entries...)
		mu.Lock()
		files["/bad.tar.gz"] = data
		mu.Unlock()
		dir := t.TempDir()
		bad := &cache{dir: filepath.Join(dir, "cache"), client: srv.Client()}
		os.Mkdir(bad.dir, 0o755)
		_, err := bad.jdk(ctx, srv.URL+"/bad.tar.gz", hash(string(data)))
		if err == nil || !strings.Contains(err.Error(), c.error) {
			t.Errorf("%s: %v, want an error about %q", c.name, err, c.error)
		}
		// Nothing lands beside the cache, and no half unpacked folder stays.
		if entries, _ := os.ReadDir(dir); len(entries) != 1 {
			t.Errorf("%s: %d entries beside the cache", c.name, len(entries))
		}
		if entries, _ := os.ReadDir(bad.dir); len(entries) != 1 {
			t.Errorf("%s: the cache holds %d entries, want only the tarball", c.name, len(entries))
		}
	}

	// Instances that start together fetch the JDK once. A slow answer keeps
	// the others waiting while the first downloads, so none of them fetches
	// it again after the first has unpacked it.
	slow := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		requests++
		mu.Unlock()
		time.Sleep(200 * time.Millisecond)
		w.Write(good)
	}))
	defer slow.Close()
	together := &cache{dir: t.TempDir(), client: slow.Client()}
	mu.Lock()
	requests = 0
	mu.Unlock()
	var wg sync.WaitGroup
	for range 8 {
		wg.Add(1)
		go func() {
			defer wg.Done()
			if _, err := together.jdk(ctx, slow.URL+"/jdk.tar.gz", hash(string(good))); err != nil {
				t.Error(err)
			}
		}()
	}
	wg.Wait()
	if entries, _ := os.ReadDir(together.dir); requests != 1 || len(entries) != 1 {
		t.Errorf("8 instances starting together made %d requests and left %d entries in the cache, want 1 and 1", requests, len(entries))
	}

	if _, err := c.jdk(ctx, srv.URL+"/not.tar.gz", hash("plain text")); err == nil || !strings.Contains(err.Error(), "not a .tar.gz") {
		t.Errorf("a file that is no tarball: %v", err)
	}
	if _, err := c.jdk(ctx, "", ""); err == nil || !strings.Contains(err.Error(), "jdk-url") {
		t.Errorf("no JDK in the settings: %v", err)
	}
}
