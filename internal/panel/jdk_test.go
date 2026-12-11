package panel

import (
	"fmt"
	"net/http"
	"net/http/httptest"
	"testing"
)

// The newest JDK comes from Foojay's list, with the SHA-256 from the file
// beside the build, as jdk.java.net publishes it.
func TestNewestJDK(t *testing.T) {
	var site *httptest.Server
	mux := http.NewServeMux()
	mux.HandleFunc("/packages", func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Query().Get("distribution") != "oracle_open_jdk" || r.URL.Query().Get("latest") != "overall" {
			http.Error(w, "unexpected query "+r.URL.RawQuery, http.StatusBadRequest)
			return
		}
		fmt.Fprintf(w, `{"result":[{"java_version":"27.0.1.1","links":{"pkg_info_uri":"%s/ids/x"}}]}`, site.URL)
	})
	mux.HandleFunc("/ids/x", func(w http.ResponseWriter, r *http.Request) {
		fmt.Fprintf(w, `{"result":[{"direct_download_uri":"%[1]s/jdk.tar.gz","checksum_uri":"%[1]s/jdk.tar.gz.sha256"}]}`, site.URL)
	})
	mux.HandleFunc("/jdk.tar.gz.sha256", func(w http.ResponseWriter, r *http.Request) {
		fmt.Fprintln(w, "82172B79A4E4A8546E2538C525B63E020F419922A5D30F9873BBB832CE95637B")
	})
	site = httptest.NewServer(mux)
	defer site.Close()
	old := foojay
	foojay = site.URL
	defer func() { foojay = old }()

	p := newTestPanel(t)
	var got map[string]string
	p.must(200, "GET", "/v1/settings/newest-jdk", p.admin, nil, &got)
	if got["version"] != "27.0.1.1" || got["jdk-url"] != site.URL+"/jdk.tar.gz" || got["jdk-sha256"] != "82172b79a4e4a8546e2538c525b63e020f419922a5d30f9873bbb832ce95637b" {
		t.Errorf("got %v", got)
	}
	foojay = site.URL + "/missing"
	if status, out := p.call("GET", "/v1/settings/newest-jdk", p.admin, nil); status != 502 {
		t.Errorf("Foojay away: status %d: %s", status, out)
	}
}
