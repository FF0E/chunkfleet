package panel

import (
	"net/http"
	"strings"
)

// The web app signs in with the admin token, which the panel keeps in a
// cookie that page scripts cannot read (HttpOnly) and that other sites'
// requests do not carry (SameSite=Lax): no accounts and no sessions.
// The admin API takes the cookie as it takes the Authorization header, and
// checks it at every request, so a new admin token signs every browser out.
// SameSite counts every port of a host as the same site, so a request that
// carries the cookie must also pass Go's cross origin protection, which
// refuses writes that another origin's page sends.

// cookieName names the cookie that holds the admin token.
const cookieName = "chunkfleet-token"

// startSession answers POST /v1/session: it checks the admin token as the API
// does, and keeps it in a cookie until the browser closes. Behind TLS, which
// the panel learns from the connection or from a proxy's X-Forwarded-Proto,
// the cookie never travels over plain HTTP, since it holds the admin token
// itself.
func (s *Server) startSession(w http.ResponseWriter, r *http.Request) {
	var in struct {
		Token string `json:"token"`
	}
	if !readJSON(w, r, &in) {
		return
	}
	token := strings.TrimSpace(in.Token)
	ok, err := s.isAdmin(r.Context(), token)
	if err != nil {
		s.fail(w, err)
		return
	}
	if !ok {
		writeError(w, http.StatusUnauthorized, "that is not the admin token")
		return
	}
	http.SetCookie(w, &http.Cookie{Name: cookieName, Value: token, Path: "/", HttpOnly: true, SameSite: http.SameSiteLaxMode,
		Secure: r.TLS != nil || r.Header.Get("X-Forwarded-Proto") == "https"})
	w.WriteHeader(http.StatusNoContent)
}

// endSession answers DELETE /v1/session by clearing the cookie.
func (s *Server) endSession(w http.ResponseWriter, r *http.Request) {
	http.SetCookie(w, &http.Cookie{Name: cookieName, Path: "/", MaxAge: -1, HttpOnly: true, SameSite: http.SameSiteLaxMode})
	w.WriteHeader(http.StatusNoContent)
}

// sameOrigin lets a request through only if no other origin's page sent it.
func (s *Server) sameOrigin(h http.HandlerFunc) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if s.cop.Check(r) != nil {
			writeError(w, http.StatusForbidden, "the request came from another site's page")
			return
		}
		h(w, r)
	}
}
