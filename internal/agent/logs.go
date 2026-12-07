package agent

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// Log lines go to the panel only while a console page is open (architecture,
// section 5.1): after a log command the agent sends an instance's log lines
// for logWatch, and the panel repeats the command while the page asks.

// Timings of a log watch; tests shorten them.
var (
	logWatch = 30 * time.Second
	logEvery = 500 * time.Millisecond
)

// maxLogRead caps the bytes one message carries, so a burst of output goes in
// parts.
const maxLogRead = 64 << 10

// watchLog starts sending an instance's log lines, or gives a watch that runs
// another logWatch.
func (a *Agent) watchLog(ctx context.Context, name string) {
	a.mu.Lock()
	_, running := a.watches[name]
	a.watches[name] = time.Now().Add(logWatch)
	a.mu.Unlock()
	if !running {
		a.wg.Add(1)
		go a.sendLog(ctx, name)
	}
}

// sendLog sends the log's last lines, then its new lines as they come, until
// the watch runs out. A message that fails is not sent again: the lines only
// serve a console page, and the log file keeps them all.
func (a *Agent) sendLog(ctx context.Context, name string) {
	defer a.wg.Done()
	log := a.log.With("instance", name)
	log.Info("sending log lines to a console page")
	path := filepath.Join(a.cfg.Data, "instances", name+".log")
	tick := time.NewTicker(logEvery)
	defer tick.Stop()
	offset, first := int64(-1), true
	for {
		var lines []string
		lines, offset = logLines(path, offset)
		if first || len(lines) > 0 {
			a.postLog(ctx, protocol.Log{Instance: name, First: first, Lines: lines})
			first = false
		}
		select {
		case <-ctx.Done():
			return
		case <-tick.C:
		}
		a.mu.Lock()
		over := time.Now().After(a.watches[name])
		if over {
			delete(a.watches, name)
		}
		a.mu.Unlock()
		if over {
			log.Info("no console page asks any more; log lines stop")
			return
		}
	}
}

func (a *Agent) postLog(ctx context.Context, l protocol.Log) error {
	body, err := json.Marshal(l)
	if err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(ctx, reportTimeout)
	defer cancel()
	resp, err := a.call(ctx, http.MethodPost, "/v1/agent/log", body)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusNoContent {
		return answerError(resp)
	}
	return nil
}

// logLines returns the complete lines of the log at path after byte offset,
// and the offset after them. An offset below 0 asks for the log's last lines,
// as a crash report shows them. A log shorter than offset was moved aside at a
// start, so it is read again from its beginning.
func logLines(path string, offset int64) ([]string, int64) {
	f, err := os.Open(path)
	if err != nil {
		return nil, offset
	}
	defer f.Close()
	size, err := f.Seek(0, io.SeekEnd)
	if err != nil {
		return nil, offset
	}
	tail := offset < 0
	if tail {
		offset = max(size-tailBytes, 0)
	} else if size < offset {
		offset = 0
	}
	buf := make([]byte, min(size-offset, maxLogRead))
	n, _ := f.ReadAt(buf, offset)
	buf = buf[:n]
	end := bytes.LastIndexByte(buf, '\n') + 1
	if end == 0 && n == maxLogRead {
		end = n // a line longer than a whole read goes in parts
	}
	if end == 0 {
		return nil, offset
	}
	lines := strings.Split(strings.TrimSuffix(string(buf[:end]), "\n"), "\n")
	if tail {
		if offset > 0 {
			lines = lines[1:] // the first line is cut off
		}
		lines = lines[max(len(lines)-tailLines, 0):]
	}
	return lines, offset + int64(end)
}
