package agent

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"net/http"
	"net/http/httptest"
	"os"
	"strings"
	"sync"
	"testing"
)

func hash(s string) string {
	sum := sha256.Sum256([]byte(s))
	return hex.EncodeToString(sum[:])
}

func TestCache(t *testing.T) {
	files := map[string]string{
		"/paper.jar":                      "hello",
		"/v1/agent/files/" + hash("motd"): "motd",
	}
	var mu sync.Mutex
	requests := map[string]int{}
	tokens := map[string]string{}
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		requests[r.URL.Path]++
		tokens[r.URL.Path] = r.Header.Get("Authorization")
		mu.Unlock()
		body, ok := files[r.URL.Path]
		if !ok {
			http.NotFound(w, r)
			return
		}
		w.Write([]byte(body))
	}))
	defer srv.Close()
	c := &cache{dir: t.TempDir(), client: srv.Client(), panel: srv.URL, token: "machine-token"}
	ctx := context.Background()

	// A file that matches its hash is kept read only, and fetched only once.
	path, err := c.download(ctx, hash("hello"), srv.URL+"/paper.jar")
	if err != nil {
		t.Fatal(err)
	}
	if data, _ := os.ReadFile(path); string(data) != "hello" {
		t.Errorf("cached file holds %q", data)
	}
	if info, err := os.Stat(path); err != nil || info.Mode().Perm()&0o222 != 0 {
		t.Errorf("cached file: %v, mode %v; want it read only", err, info.Mode())
	}
	_, err = c.download(ctx, hash("hello"), srv.URL+"/paper.jar")
	mu.Lock()
	if err != nil || requests["/paper.jar"] != 1 {
		t.Errorf("second get: %v after %d requests, want no new request", err, requests["/paper.jar"])
	}
	mu.Unlock()

	// A file that does not match its pinned hash is refused and leaves nothing behind.
	if _, err := c.download(ctx, hash("other"), srv.URL+"/paper.jar"); err == nil || !strings.Contains(err.Error(), "not the pinned") {
		t.Errorf("mismatch: %v, want a refusal", err)
	}
	if entries, _ := os.ReadDir(c.dir); len(entries) != 1 {
		t.Errorf("after the mismatch the cache holds %d files, want only the good one", len(entries))
	}

	// Blueprint files come from the panel with the machine token, which a vendor never sees.
	if path, err := c.blueprintFile(ctx, hash("motd")); err != nil {
		t.Error(err)
	} else if data, _ := os.ReadFile(path); string(data) != "motd" {
		t.Errorf("blueprint file holds %q", data)
	}
	mu.Lock()
	if tokens["/paper.jar"] != "" || tokens["/v1/agent/files/"+hash("motd")] != "Bearer machine-token" {
		t.Errorf("tokens sent: %q, want none to the vendor and the machine token to the panel", tokens)
	}
	mu.Unlock()

	if _, err := c.download(ctx, hash("gone"), srv.URL+"/gone.jar"); err == nil || !strings.Contains(err.Error(), "404") {
		t.Errorf("missing file: %v, want the vendor's 404", err)
	}
	if _, err := c.download(ctx, "../../etc/passwd", srv.URL); err == nil {
		t.Error("a hash that is a path was accepted")
	}
}
