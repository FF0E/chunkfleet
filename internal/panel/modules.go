package panel

import (
	"archive/zip"
	"bufio"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"os"
	"strings"

	"github.com/FF0E/chunkfleet/internal/module"
	"github.com/FF0E/chunkfleet/internal/protocol"
)

type moduleView struct {
	Name     string `json:"name"`
	Version  string `json:"version"`
	Role     string `json:"role"`
	Platform string `json:"platform"`
	Kept     bool   `json:"kept"`
}

func (s *Server) addModule(w http.ResponseWriter, r *http.Request) {
	in := bufio.NewReader(http.MaxBytesReader(w, r.Body, maxFile))
	var zipped io.Reader = in
	// A zip starts with PK, so a body that starts as a JSON object names the
	// zip's link instead, such as a GitHub release's.
	if first, _ := in.Peek(1); len(first) == 1 && first[0] == '{' {
		var link struct {
			URL string `json:"url"`
		}
		dec := json.NewDecoder(in)
		dec.DisallowUnknownFields()
		if err := dec.Decode(&link); err != nil {
			writeError(w, http.StatusBadRequest, "bad request body: "+err.Error())
			return
		}
		body, err := fetchModule(r.Context(), strings.TrimSpace(link.URL))
		if err != nil {
			s.answer(w, err)
			return
		}
		defer body.Close()
		zipped = http.MaxBytesReader(nil, body, maxFile)
	}
	mod, added, err := s.importModule(r.Context(), zipped)
	if err != nil {
		s.answer(w, err)
		return
	}
	status := http.StatusOK
	if added {
		status = http.StatusCreated
	}
	writeJSON(w, status, mod)
}

// fetchModule downloads a module zip from its link, following redirects, as
// a GitHub release's links take.
func fetchModule(ctx context.Context, link string) (io.ReadCloser, error) {
	if err := checkURL(link); err != nil {
		return nil, errorf(http.StatusBadRequest, "url %v", err)
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, link, nil)
	if err != nil {
		return nil, errorf(http.StatusBadRequest, "url: %v", err)
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return nil, errorf(http.StatusBadGateway, "downloading the zip: %v", err)
	}
	if resp.StatusCode != http.StatusOK {
		resp.Body.Close()
		return nil, errorf(http.StatusBadGateway, "the link answered %s", resp.Status)
	}
	return resp.Body, nil
}

// importModule imports a module zip, as chunkfleet pack makes it: its
// files go into the file store and its manifest into the database, and added
// tells whether the version is new. Importing the same version again changes
// nothing; other content under a used version is refused, because a module
// never changes once imported.
func (s *Server) importModule(ctx context.Context, zipped io.Reader) (v moduleView, added bool, err error) {
	// A zip is read from its end, so it goes into a file first, which also
	// keeps a large one out of memory.
	if err := os.MkdirAll(s.files.dir, 0o755); err != nil {
		return v, false, err
	}
	tmp, err := os.CreateTemp(s.files.dir, ".zip-*")
	if err != nil {
		return v, false, err
	}
	defer os.Remove(tmp.Name())
	defer tmp.Close()
	size, err := io.Copy(tmp, zipped)
	var tooBig *http.MaxBytesError
	if errors.As(err, &tooBig) {
		return v, false, errorf(http.StatusRequestEntityTooLarge, "a module zip may have at most 1 GiB")
	} else if err != nil {
		return v, false, errorf(http.StatusBadRequest, "reading the zip: %v", err)
	}
	zr, err := zip.NewReader(tmp, size)
	if err != nil {
		return v, false, errorf(http.StatusBadRequest, "not a module zip, as chunkfleet pack makes it: %v", err)
	}
	var storeErr error // the panel's own failure, unlike a broken zip
	mod, err := module.Read(zr, func(rd io.Reader) (string, error) {
		sum, _, _, err := s.files.put(rd)
		storeErr = err
		return sum, err
	})
	if storeErr != nil {
		return v, false, storeErr
	} else if err != nil {
		return v, false, errorf(http.StatusBadRequest, "%v", err)
	}
	manifest, err := json.Marshal(mod) // the same content always gives the same bytes
	if err != nil {
		return v, false, err
	}
	added = true
	err = s.change(ctx, func(tx *sql.Tx, _ func(string)) error {
		var stored string
		err := tx.QueryRowContext(ctx, `SELECT manifest FROM modules WHERE name = ? AND version = ?`, mod.Name, mod.Version).Scan(&stored)
		switch {
		case err == nil && stored == string(manifest):
			added = false
			return nil
		case err == nil:
			return errorf(http.StatusConflict, "module %s@%s exists with other content; a changed module needs a new version", mod.Name, mod.Version)
		case !errors.Is(err, sql.ErrNoRows):
			return err
		}
		_, err = tx.ExecContext(ctx, `INSERT INTO modules (name, version, role, platform, kept, manifest) VALUES (?, ?, ?, ?, ?, ?)`,
			mod.Name, mod.Version, mod.Role, mod.Platform, mod.Kept, string(manifest))
		return err
	})
	if err != nil {
		return v, false, err
	}
	return moduleView{mod.Name, mod.Version, mod.Role, mod.Platform, mod.Kept}, added, nil
}

func (s *Server) listModules(w http.ResponseWriter, r *http.Request) {
	list, err := s.modules(r.Context())
	if err != nil {
		s.fail(w, err)
		return
	}
	writeJSON(w, http.StatusOK, list)
}

func (s *Server) modules(ctx context.Context) ([]moduleView, error) {
	return rowsOf(ctx, s.db, func(rows *sql.Rows, m *moduleView) error {
		return rows.Scan(&m.Name, &m.Version, &m.Role, &m.Platform, &m.Kept)
	}, `SELECT name, version, role, platform, kept FROM modules ORDER BY name, version`)
}

// loadModule reads a stored module version's manifest.
func loadModule(ctx context.Context, q querier, name, version string) (protocol.Module, error) {
	var mod protocol.Module
	var manifest string
	err := q.QueryRowContext(ctx, `SELECT manifest FROM modules WHERE name = ? AND version = ?`, name, version).Scan(&manifest)
	if errors.Is(err, sql.ErrNoRows) {
		return mod, errorf(http.StatusBadRequest, "no module %s@%s; import it first", name, version)
	} else if err != nil {
		return mod, err
	}
	return mod, json.Unmarshal([]byte(manifest), &mod)
}
