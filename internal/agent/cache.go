package agent

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"sync"
	"time"
)

// downloadTimeout bounds one download, generous enough for a JDK on a slow line.
const downloadTimeout = 30 * time.Minute

// partPrefix names files that are still arriving, so a start can clear those
// an interrupted agent left behind.
const partPrefix = ".part-"

var sha256Re = regexp.MustCompile(`^[0-9a-f]{64}$`)

// cache keeps downloads and blueprint files under their SHA-256, one copy per
// machine. A file is checked when it arrives and never changes after, so every
// instance can share it read only.
type cache struct {
	dir    string
	client *http.Client
	panel  string // the panel's address, where blueprint files come from
	token  string // the machine token, sent only to the panel
	// One download at a time: instances that start together often need the
	// same file, such as a server jar or the JDK, and this way it comes once.
	mu sync.Mutex
	// One JDK preparation at a time, from the check to the unpacking, since
	// the tarball goes once unpacked; see jdk.
	jdkMu sync.Mutex
}

// download returns the cached copy of a vendor's file, fetching it from url
// first when the cache lacks it.
func (c *cache) download(ctx context.Context, sum, url string) (string, error) {
	return c.get(ctx, sum, url, "")
}

// blueprintFile returns the cached copy of a file from the panel's store.
func (c *cache) blueprintFile(ctx context.Context, sum string) (string, error) {
	return c.get(ctx, sum, c.panel+"/v1/agent/files/"+sum, c.token)
}

func (c *cache) get(ctx context.Context, sum, url, token string) (string, error) {
	// The hash becomes a file name, so it must be nothing else.
	if !sha256Re.MatchString(sum) {
		return "", fmt.Errorf("%q is not a SHA-256", sum)
	}
	path := filepath.Join(c.dir, sum)
	if _, err := os.Stat(path); err == nil {
		return path, nil
	}
	c.mu.Lock()
	defer c.mu.Unlock()
	if _, err := os.Stat(path); err == nil {
		return path, nil // another instance fetched it while this one waited
	}
	return path, c.fetch(ctx, path, sum, url, token)
}

// fetch downloads url to path and keeps it only if its SHA-256 is sum.
func (c *cache) fetch(ctx context.Context, path, sum, url, token string) error {
	ctx, cancel := context.WithTimeout(ctx, downloadTimeout)
	defer cancel()
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, url, nil)
	if err != nil {
		return err
	}
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	resp, err := c.client.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("%s answered %s", url, resp.Status)
	}
	tmp, err := os.CreateTemp(c.dir, partPrefix+"*")
	if err != nil {
		return err
	}
	defer os.Remove(tmp.Name()) // fails harmlessly once the file has its name
	h := sha256.New()
	_, err = io.Copy(io.MultiWriter(tmp, h), resp.Body)
	if cerr := tmp.Close(); err == nil {
		err = cerr
	}
	if err != nil {
		return fmt.Errorf("%s: %w", url, err)
	}
	if got := hex.EncodeToString(h.Sum(nil)); got != sum {
		return fmt.Errorf("%s has the SHA-256 %s, not the pinned %s", url, got, sum)
	}
	// Read only, so no instance can change what the others share. A file
	// the blueprint marks executable gets its executable bits when placed.
	if err := os.Chmod(tmp.Name(), 0o444); err != nil {
		return err
	}
	return os.Rename(tmp.Name(), path)
}

// clearParts removes downloads and unpacked JDKs that an interrupted agent
// left half done.
func (c *cache) clearParts() {
	parts, _ := filepath.Glob(filepath.Join(c.dir, partPrefix+"*"))
	for _, p := range parts {
		os.RemoveAll(p)
	}
}
