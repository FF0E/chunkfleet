package panel

import (
	"io/fs"
	"net/http"
	"path"
	"strings"

	"github.com/FF0E/chunkfleet/web"
)

// The web app (web/) is one page: the panel sends its files as they
// are, and its index.html for every other path, such as /instances, where the
// app shows the page. A path under /v1/ never gets the app, so a mistyped API
// path answers as the API does. A panel built without the app sends a page
// that says so, and finds no files.
func appHandler() http.Handler {
	files, _ := fs.Sub(web.Files, "build/client")
	index, err := fs.ReadFile(files, "index.html")
	if err != nil {
		index, _ = fs.ReadFile(web.Files, "build-missing.html")
	}
	serve := http.FileServerFS(files)
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if strings.HasPrefix(r.URL.Path, "/v1/") {
			writeError(w, http.StatusNotFound, "no such API path")
			return
		}
		name := strings.TrimPrefix(path.Clean(r.URL.Path), "/")
		if info, err := fs.Stat(files, name); err == nil && !info.IsDir() && name != "index.html" {
			// The build names each asset after its content, so it never changes.
			if strings.HasPrefix(name, "assets/") {
				w.Header().Set("Cache-Control", "public, max-age=31536000, immutable")
			}
			serve.ServeHTTP(w, r)
			return
		}
		if strings.HasPrefix(name, "assets/") {
			// An asset of another build, as asked for by a page opened before
			// the panel's upgrade.
			http.NotFound(w, r)
			return
		}
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.Header().Set("Cache-Control", "no-cache")
		w.Write(index)
	})
}
