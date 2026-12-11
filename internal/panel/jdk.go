package panel

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"strings"
)

// foojay is the Foojay Disco API, which lists the JDK builds of jdk.java.net
// (its distribution oracle_open_jdk) with their links.
var foojay = "https://api.foojay.io/disco/v3.0"

// newestJDK answers with the newest OpenJDK release from jdk.java.net for
// x86-64 Linux, as the values of the global settings jdk-url and jdk-sha256,
// for the Settings page to fill in. Saving them stays the admin's step.
func (s *Server) newestJDK(w http.ResponseWriter, r *http.Request) {
	version, link, sum, err := findNewestJDK(r.Context())
	if err != nil {
		writeError(w, http.StatusBadGateway, "finding the newest JDK: "+err.Error())
		return
	}
	writeJSON(w, http.StatusOK, map[string]string{"version": version, "jdk-url": link, "jdk-sha256": sum})
}

// findNewestJDK asks Foojay for the newest build, then reads its SHA-256 from
// the file that jdk.java.net publishes beside it.
func findNewestJDK(ctx context.Context) (version, link, sum string, err error) {
	var list struct {
		Result []struct {
			JavaVersion string `json:"java_version"`
			Links       struct {
				Info string `json:"pkg_info_uri"`
			} `json:"links"`
		} `json:"result"`
	}
	err = getJSON(ctx, foojay+"/packages?distribution=oracle_open_jdk&architecture=x64&archive_type=tar.gz&operating_system=linux&package_type=jdk&release_status=ga&latest=overall", &list)
	if err != nil {
		return "", "", "", err
	}
	if len(list.Result) == 0 {
		return "", "", "", fmt.Errorf("Foojay lists no build")
	}
	var info struct {
		Result []struct {
			Download string `json:"direct_download_uri"`
			Checksum string `json:"checksum_uri"`
		} `json:"result"`
	}
	if err := getJSON(ctx, list.Result[0].Links.Info, &info); err != nil {
		return "", "", "", err
	}
	if len(info.Result) == 0 || checkURL(info.Result[0].Download) != nil || checkURL(info.Result[0].Checksum) != nil {
		return "", "", "", fmt.Errorf("Foojay gives no links for OpenJDK %s", list.Result[0].JavaVersion)
	}
	body, err := get(ctx, info.Result[0].Checksum)
	if err != nil {
		return "", "", "", err
	}
	// The file holds the SHA-256 alone, or followed by the file's name.
	fields := strings.Fields(string(body))
	if len(fields) == 0 || !sha256Re.MatchString(strings.ToLower(fields[0])) {
		return "", "", "", fmt.Errorf("%s holds no SHA-256", info.Result[0].Checksum)
	}
	return list.Result[0].JavaVersion, info.Result[0].Download, strings.ToLower(fields[0]), nil
}

func getJSON(ctx context.Context, link string, v any) error {
	body, err := get(ctx, link)
	if err != nil {
		return err
	}
	if err := json.Unmarshal(body, v); err != nil {
		return fmt.Errorf("%s: %w", link, err)
	}
	return nil
}

// get fetches a small answer, at most 1 MiB.
func get(ctx context.Context, link string) ([]byte, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, link, nil)
	if err != nil {
		return nil, err
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return nil, err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return nil, fmt.Errorf("%s answered %s", link, resp.Status)
	}
	return io.ReadAll(io.LimitReader(resp.Body, 1<<20))
}
