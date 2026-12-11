package panel

import (
	"net/http"
	"net/http/httptest"
	"testing"
)

// A module zip imports from its link, through the redirect a GitHub
// release's link takes, and a link that answers badly says so.
func TestModuleFromLink(t *testing.T) {
	p := newTestPanel(t)
	zip := packZip(t, testArena, nil)
	mux := http.NewServeMux()
	mux.HandleFunc("/download/arena.zip", func(w http.ResponseWriter, r *http.Request) {
		http.Redirect(w, r, "/objects/arena.zip", http.StatusFound)
	})
	mux.HandleFunc("/objects/arena.zip", func(w http.ResponseWriter, r *http.Request) { w.Write(zip) })
	site := httptest.NewServer(mux)
	defer site.Close()

	var mod moduleView
	p.must(201, "POST", "/v1/modules", p.admin, map[string]string{"url": site.URL + "/download/arena.zip"}, &mod)
	if mod.Name != "arena" || mod.Version != "1.0.0" {
		t.Errorf("imported %+v", mod)
	}
	p.must(200, "POST", "/v1/modules", p.admin, map[string]string{"url": site.URL + "/download/arena.zip"}, nil)
	if status, out := p.call("POST", "/v1/modules", p.admin, map[string]string{"url": site.URL + "/missing.zip"}); status != 502 {
		t.Errorf("a missing zip: status %d: %s", status, out)
	}
	if status, out := p.call("POST", "/v1/modules", p.admin, map[string]string{"url": "ftp://example.com/a.zip"}); status != 400 {
		t.Errorf("not http: status %d: %s", status, out)
	}
}
