package agent

import (
	"testing"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

func TestDecide(t *testing.T) {
	now := time.Now()
	later, earlier := now.Add(time.Minute), now.Add(-time.Second)
	wish := func(desired string, restart int64, kept bool) want {
		return want{in: protocol.Instance{Desired: desired, Restart: restart}, bp: protocol.Blueprint{Kept: kept}, hasBP: true}
	}
	running := wish(protocol.Running, 2, true)
	fresh := wish(protocol.Running, 2, false)
	newer := func(w want) want { w.in.Gen = 6; return w } // a gen above that of the last start, 5
	moving := func(w want) want { w.in.Upload = true; return w }
	for _, c := range []struct {
		name string
		w    want
		h    have
		want action
	}{
		{"wanted and not running", running, have{}, start},
		{"wanted and running", running, have{running: true, restart: 2}, wait},
		{"a restart while running", running, have{running: true, restart: 1}, stop},
		{"anything while stopping", running, have{running: true, stopping: true}, wait},
		{"stopped while running", wish(protocol.Stopped, 2, true), have{running: true, restart: 2}, stop},
		{"stopped and not running", wish(protocol.Stopped, 2, true), have{}, wait},
		{"deleted while running", wish(protocol.Deleted, 2, true), have{running: true}, stop},
		{"deleted and stopped", wish(protocol.Deleted, 2, true), have{}, remove},
		{"deleted and removed", wish(protocol.Deleted, 2, true), have{removed: true}, wait},
		{"no longer listed while running", want{absent: true}, have{running: true}, stop},
		{"no longer listed and stopped", want{absent: true}, have{}, wait},
		{"a desired state from a newer panel", wish("paused", 2, true), have{running: true, restart: 2}, wait},
		{"kept, crashed, waiting", running, have{crashed: true, restart: 2, retryAt: later}, wait},
		{"kept, crashed, wait over", running, have{crashed: true, restart: 2, retryAt: earlier}, start},
		{"kept, crashed, then restarted", running, have{crashed: true, restart: 1, retryAt: later}, start},
		{"fresh, crashed", fresh, have{crashed: true, restart: 2, retryAt: earlier}, wait},
		{"fresh, crashed, then restarted", fresh, have{crashed: true, restart: 1, retryAt: later}, start},
		{"fresh, failed to start, wait over", fresh, have{crashed: true, failed: true, restart: 2, retryAt: earlier}, start},
		{"started after a restart", wish(protocol.Running, 3, true), have{restart: 3}, start},
		// A change since the last start skips the wait, so a server that
		// lacked a setting starts once it is saved.
		{"failed to start, waiting, no change", running, have{crashed: true, failed: true, restart: 2, retryAt: later, tried: 5}, wait},
		{"failed to start, waiting, then a change", newer(running), have{crashed: true, failed: true, restart: 2, retryAt: later, tried: 5}, start},
		{"kept, crashed, waiting, then a change", newer(running), have{crashed: true, restart: 2, retryAt: later, tried: 5}, start},
		{"fresh, failed to start, waiting, then a change", newer(fresh), have{crashed: true, failed: true, restart: 2, retryAt: later, tried: 5}, start},
		{"fresh, crashed, then a change", newer(fresh), have{crashed: true, restart: 2, retryAt: earlier, tried: 5}, wait},
		// A move stops the server, sends its folder once, and starts nothing.
		{"moving while running", moving(running), have{running: true, restart: 2}, stop},
		{"moving and stopped", moving(running), have{restart: 2}, upload},
		{"moving, crashed", moving(running), have{crashed: true, restart: 2, retryAt: earlier}, upload},
		{"moving, stopped by the admin", moving(wish(protocol.Stopped, 2, true)), have{}, upload},
		{"moving, a try failed, waiting", moving(running), have{uploadAt: later}, wait},
		{"moving, a try failed, wait over", moving(running), have{uploadAt: earlier}, upload},
		{"moving, folder sent", moving(running), have{uploaded: true}, wait},
		{"moved away, no longer listed", want{absent: true, in: protocol.Instance{Upload: true}}, have{uploaded: true}, wait},
	} {
		if got := decide(c.w, c.h, now); got != c.want {
			t.Errorf("%s: %v, want %v", c.name, got, c.want)
		}
	}
}

func TestBackoff(t *testing.T) {
	for n, want := range map[int]time.Duration{1: time.Second, 2: 2 * time.Second, 3: 4 * time.Second,
		9: 256 * time.Second, 10: maxCrashDelay, 1000: maxCrashDelay} {
		if got := crashDelay(n); got != want {
			t.Errorf("crashDelay(%d) = %v, want %v", n, got, want)
		}
	}
	for n := 1; n <= 100; n++ {
		span := min(time.Second<<min(n-1, 10), maxRetry)
		for range 50 {
			if got := retryWait(n); got < span/2 || got > span {
				t.Fatalf("retryWait(%d) = %v, want between %v and %v", n, got, span/2, span)
			}
		}
	}
}

// A fresh instance from the desired state the agent saved before a restart
// never starts again, also once the panel lists it running, since the panel
// replaces it; a new one starts as usual.
func TestFreshAfterRestart(t *testing.T) {
	a, ctx := newTestAgent(t, "")
	fresh := testBlueprint
	fresh.Kept = false
	d := protocol.Desired{Gen: 1, Instances: []protocol.Instance{game(1, 1, protocol.Running, nil)},
		Blueprints: map[string]protocol.Blueprint{"game@1.0.0": fresh}}
	a.apply(ctx, &d, true)
	waitFor(t, a, "game-1", protocol.Crashed, 5*time.Second)
	d.Instances = append(d.Instances, game(2, 1, protocol.Running, nil))
	a.apply(ctx, &d, false)
	waitFor(t, a, "game-2", protocol.Running, 5*time.Second)
	time.Sleep(200 * time.Millisecond)
	waitFor(t, a, "game-1", protocol.Crashed, 0)
}
