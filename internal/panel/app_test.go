package panel

import (
	"net/http"
	"strings"
	"testing"
)

// The app's pages get its index.html, or the page that says the app is
// missing; a path under /v1/ never does.
func TestApp(t *testing.T) {
	p := newTestPanel(t)
	for _, path := range []string{"/", "/instances", "/components/smp", "/login"} {
		resp, body := p.browser("GET", path, "", nil)
		if resp.StatusCode != http.StatusOK || !strings.HasPrefix(resp.Header.Get("Content-Type"), "text/html") || !strings.Contains(body, "Chunkfleet") {
			t.Errorf("%s: status %d, %s", path, resp.StatusCode, resp.Header.Get("Content-Type"))
		}
	}
	for _, path := range []string{"/v1/", "/v1/nothing", "/v1/instances/game-1/nothing"} {
		if resp, body := p.browser("GET", path, "", nil); resp.StatusCode != http.StatusNotFound || !strings.Contains(body, `"error"`) {
			t.Errorf("%s: status %d, %q", path, resp.StatusCode, body)
		}
	}
	if resp, _ := p.browser("POST", "/instances", "", nil); resp.StatusCode != http.StatusMethodNotAllowed {
		t.Errorf("a post to a page: status %d, want 405", resp.StatusCode)
	}
}
