package agent

import (
	"context"
	"encoding/json"
	"fmt"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

func appendFile(t *testing.T, path, s string) {
	t.Helper()
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		t.Fatal(err)
	}
	defer f.Close()
	if _, err := f.WriteString(s); err != nil {
		t.Fatal(err)
	}
}

func TestLogLines(t *testing.T) {
	path := filepath.Join(t.TempDir(), "game-1.log")
	if lines, offset := logLines(path, -1); lines != nil || offset != -1 {
		t.Errorf("a missing log gave %q and offset %d", lines, offset)
	}
	check := func(what string, offset int64, want []string, wantOffset int64) int64 {
		t.Helper()
		lines, next := logLines(path, offset)
		if !slices.Equal(lines, want) || next != wantOffset {
			t.Errorf("%s: %q up to %d, want %q up to %d", what, lines, next, want, wantOffset)
		}
		return next
	}

	// The last lines first, then each new line once, and only whole lines.
	appendFile(t, path, "one\ntwo\nthr")
	offset := check("the start of a watch", -1, []string{"one", "two"}, 8)
	appendFile(t, path, "ee\nfour\n")
	offset = check("new lines", offset, []string{"three", "four"}, 19)
	check("nothing new", offset, nil, 19)

	// A log moved aside at a start is read from its beginning.
	os.WriteFile(path, []byte("new\n"), 0o644)
	check("a new log", offset, []string{"new"}, 4)

	// A long log gives its last lines, without the first one, which is cut.
	var b strings.Builder
	for i := range 1000 {
		fmt.Fprintf(&b, "line %d\n", i)
	}
	os.WriteFile(path, []byte(b.String()), 0o644)
	lines, _ := logLines(path, -1)
	if len(lines) != tailLines || lines[len(lines)-1] != "line 999" {
		t.Errorf("the last lines of a long log: %d lines ending with %q", len(lines), lines[len(lines)-1])
	}

	// A line longer than one read goes in parts.
	os.WriteFile(path, []byte(strings.Repeat("x", maxLogRead+10)), 0o644)
	if lines, offset := logLines(path, 0); len(lines) != 1 || len(lines[0]) != maxLogRead || offset != maxLogRead {
		t.Errorf("a long line: %d lines up to %d", len(lines), offset)
	}
}

// A log watch ends by itself once no command renews it, so lines stop when
// the console page closes.
func TestLogWatch(t *testing.T) {
	defer func(watch, every time.Duration) { logWatch, logEvery = watch, every }(logWatch, logEvery)
	logWatch, logEvery = time.Second, 10*time.Millisecond

	posts := make(chan protocol.Log, 100)
	panel := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var l protocol.Log
		if r.URL.Path != "/v1/agent/log" || json.NewDecoder(r.Body).Decode(&l) != nil {
			t.Errorf("unexpected %s %s", r.Method, r.URL)
		}
		posts <- l
		w.WriteHeader(http.StatusNoContent)
	}))
	defer panel.Close()
	data := t.TempDir()
	path := filepath.Join(data, "instances", "game-1.log")
	os.Mkdir(filepath.Dir(path), 0o700)
	appendFile(t, path, "old\n")
	a := &Agent{cfg: Config{Panel: panel.URL, Data: data}, log: slog.New(slog.DiscardHandler), client: panel.Client(),
		insts: map[string]*instance{"game-1": {}}, watches: map[string]time.Time{}}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	watch := protocol.Command{Instance: "game-1", Op: "log"}
	expect := func(what string, want protocol.Log) {
		t.Helper()
		select {
		case l := <-posts:
			if l.Instance != want.Instance || l.First != want.First || !slices.Equal(l.Lines, want.Lines) {
				t.Errorf("%s: got %+v, want %+v", what, l, want)
			}
		case <-time.After(2 * time.Second):
			t.Fatalf("%s: no lines arrived", what)
		}
	}

	a.command(ctx, watch)
	expect("the start of a watch", protocol.Log{Instance: "game-1", First: true, Lines: []string{"old"}})
	appendFile(t, path, "new\n")
	expect("a new line", protocol.Log{Instance: "game-1", Lines: []string{"new"}})

	// Another command keeps the watch going past its first end, without the
	// last lines again.
	time.Sleep(600 * time.Millisecond)
	a.command(ctx, watch)
	time.Sleep(600 * time.Millisecond)
	appendFile(t, path, "more\n")
	expect("a line after the watch was renewed", protocol.Log{Instance: "game-1", Lines: []string{"more"}})

	// Without another command the watch ends, and later lines stay home.
	ended := make(chan struct{})
	go func() { a.wg.Wait(); close(ended) }()
	select {
	case <-ended:
	case <-time.After(3 * time.Second):
		t.Fatal("the watch did not end")
	}
	appendFile(t, path, "late\n")
	time.Sleep(100 * time.Millisecond)
	select {
	case l := <-posts:
		t.Errorf("lines after the watch ended: %+v", l)
	default:
	}

	// An instance the machine does not have gets no watch.
	a.command(ctx, protocol.Command{Instance: "other-1", Op: "log"})
	if len(a.watches) != 0 {
		t.Errorf("watches for an unknown instance: %v", a.watches)
	}
}
