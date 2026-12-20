package panel

import (
	"cmp"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"io"
	"io/fs"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
)

// maxFile is the largest file the store takes, far above any config file or
// plugin jar, so only a mistaken upload hits it.
const maxFile = 1 << 30

var sha256Re = regexp.MustCompile(`^[0-9a-f]{64}$`)

// fileStore keeps module files in one folder, each named by the SHA-256 of
// its content, so a stored file never changes.
type fileStore struct{ dir string }

func (st fileStore) path(sum string) string { return filepath.Join(st.dir, sum) }

func (st fileStore) has(sum string) bool {
	_, err := os.Stat(st.path(sum))
	return err == nil
}

// put stores a file and returns its SHA-256 and size, and whether it is new.
// The file is written under a temporary name first, so the store never holds
// half a file under a hash.
func (st fileStore) put(r io.Reader) (sum string, size int64, added bool, err error) {
	if err := os.MkdirAll(st.dir, 0o755); err != nil {
		return "", 0, false, err
	}
	tmp, err := os.CreateTemp(st.dir, ".part-*")
	if err != nil {
		return "", 0, false, err
	}
	defer os.Remove(tmp.Name()) // fails harmlessly once the file has its name
	h := sha256.New()
	size, err = io.Copy(io.MultiWriter(tmp, h), r)
	if cerr := tmp.Close(); err == nil {
		err = cerr
	}
	if err != nil {
		return "", 0, false, err
	}
	sum = hex.EncodeToString(h.Sum(nil))
	if st.has(sum) {
		return sum, size, false, nil
	}
	return sum, size, true, os.Rename(tmp.Name(), st.path(sum))
}

// addFile stores the request's body under its SHA-256. A module zip's
// files go into the store the same way.
func (s *Server) addFile(w http.ResponseWriter, r *http.Request) {
	sum, size, added, err := s.files.put(http.MaxBytesReader(w, r.Body, maxFile))
	var tooBig *http.MaxBytesError
	if errors.As(err, &tooBig) {
		writeError(w, http.StatusRequestEntityTooLarge, "a file may have at most 1 GiB")
		return
	} else if err != nil {
		s.fail(w, err)
		return
	}
	status := http.StatusOK
	if added {
		status = http.StatusCreated
	}
	writeJSON(w, status, map[string]any{"sha256": sum, "size": size})
}

// getFile sends an agent a stored file. Any machine may fetch a module
// file, since secrets reach instances through settings, never through
// module files. The folder of a moved instance holds its files, secrets
// among them, so only the machine it moved to may fetch that.
func (s *Server) getFile(w http.ResponseWriter, r *http.Request, machine string) {
	sum := r.PathValue("sha256")
	if !sha256Re.MatchString(sum) {
		writeError(w, http.StatusNotFound, "a file is named by its SHA-256, 64 lowercase hexadecimal digits")
		return
	}
	moved, err := count(r.Context(), s.db, `SELECT COUNT(*) FROM instances WHERE archive = ?`, sum)
	mine, err2 := count(r.Context(), s.db, `SELECT COUNT(*) FROM instances WHERE archive = ? AND machine = ?`, sum, machine)
	if err = cmp.Or(err, err2); err != nil {
		s.fail(w, err)
		return
	}
	if moved > 0 && mine == 0 {
		writeError(w, http.StatusNotFound, "no file "+sum)
		return
	}
	f, err := os.Open(s.files.path(sum))
	if errors.Is(err, fs.ErrNotExist) {
		writeError(w, http.StatusNotFound, "no file "+sum)
		return
	} else if err != nil {
		s.fail(w, err)
		return
	}
	defer f.Close()
	info, err := f.Stat()
	if err != nil {
		s.fail(w, err)
		return
	}
	w.Header().Set("Content-Type", "application/octet-stream")
	http.ServeContent(w, r, "", info.ModTime(), f)
}
