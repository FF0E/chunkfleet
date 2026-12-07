package panel

import (
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"strings"
	"testing"
)

// browser sends a request as the web app does: a JSON body when given, the
// admin token's cookie when given, and the headers given as pairs.
func (p *testPanel) browser(method, path, cookie string, body any, headers ...string) (*http.Response, string) {
	p.t.Helper()
	var rd io.Reader
	if body != nil {
		b, err := json.Marshal(body)
		if err != nil {
			p.t.Fatal(err)
		}
		rd = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, p.url+path, rd)
	if err != nil {
		p.t.Fatal(err)
	}
	if cookie != "" {
		req.AddCookie(&http.Cookie{Name: cookieName, Value: cookie})
	}
	for i := 0; i+1 < len(headers); i += 2 {
		req.Header.Set(headers[i], headers[i+1])
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		p.t.Fatal(err)
	}
	defer resp.Body.Close()
	out, _ := io.ReadAll(resp.Body)
	return resp, string(out)
}

func TestSession(t *testing.T) {
	p := newTestPanel(t)
	machine := p.setup()

	// A wrong token, or a machine's, gets no cookie.
	for _, token := range []string{"", "secret", newToken(), machine} {
		if resp, _ := p.browser("POST", "/v1/session", "", map[string]string{"token": token}); resp.StatusCode != http.StatusUnauthorized || len(resp.Cookies()) != 0 {
			t.Errorf("login with %q: status %d, cookies %v", token, resp.StatusCode, resp.Cookies())
		}
	}

	// The admin token gets a cookie that page scripts cannot read and other
	// sites' requests do not carry; behind TLS it never travels over plain HTTP.
	resp, _ := p.browser("POST", "/v1/session", "", map[string]string{"token": p.admin})
	if c := resp.Cookies(); resp.StatusCode != http.StatusNoContent || len(c) != 1 || c[0].Name != cookieName || c[0].Value != p.admin ||
		!c[0].HttpOnly || c[0].SameSite != http.SameSiteLaxMode || c[0].Secure {
		t.Errorf("login: status %d, cookies %+v", resp.StatusCode, c)
	}
	resp, _ = p.browser("POST", "/v1/session", "", map[string]string{"token": p.admin}, "X-Forwarded-Proto", "https")
	if c := resp.Cookies(); len(c) != 1 || !c[0].Secure {
		t.Errorf("login behind TLS: cookies %+v", c)
	}

	// The cookie opens the admin API for the app's own requests.
	if resp, body := p.browser("GET", "/v1/instances", p.admin, nil); resp.StatusCode != http.StatusOK || !strings.Contains(body, "game-1") {
		t.Errorf("instances with the cookie: status %d", resp.StatusCode)
	}
	if resp, _ := p.browser("POST", "/v1/machines", p.admin, map[string]string{"name": "spare"}, "Sec-Fetch-Site", "same-origin"); resp.StatusCode != http.StatusCreated {
		t.Errorf("adding a machine with the cookie: status %d", resp.StatusCode)
	}

	// A write that another site's page sends is refused even with the cookie,
	// and so is a login.
	if resp, _ := p.browser("POST", "/v1/machines", p.admin, map[string]string{"name": "evil"}, "Sec-Fetch-Site", "cross-site"); resp.StatusCode != http.StatusForbidden {
		t.Errorf("a write from another site's page: status %d, want 403", resp.StatusCode)
	}
	if resp, _ := p.browser("POST", "/v1/session", "", map[string]string{"token": p.admin}, "Sec-Fetch-Site", "same-site"); resp.StatusCode != http.StatusForbidden {
		t.Errorf("a login from another origin of the same site: status %d, want 403", resp.StatusCode)
	}
	var list []machineView
	if p.must(200, "GET", "/v1/machines", p.admin, nil, &list); len(list) != 2 {
		t.Errorf("machines after a write from another site's page: %+v", list)
	}

	// A new admin token signs every browser out.
	fresh, err := ResetAdminToken(p.s.db)
	if err != nil {
		t.Fatal(err)
	}
	if resp, _ := p.browser("GET", "/v1/instances", p.admin, nil); resp.StatusCode != http.StatusUnauthorized {
		t.Errorf("the old cookie after a new admin token: status %d, want 401", resp.StatusCode)
	}

	// Logging out clears the cookie.
	resp, _ = p.browser("DELETE", "/v1/session", fresh, nil)
	if c := resp.Cookies(); resp.StatusCode != http.StatusNoContent || len(c) != 1 || c[0].Name != cookieName || c[0].MaxAge >= 0 {
		t.Errorf("logout: status %d, cookies %+v", resp.StatusCode, c)
	}
}
