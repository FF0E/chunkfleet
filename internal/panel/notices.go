package panel

import (
	"cmp"
	"context"
	"fmt"
	"net/http"
	"slices"
	"strings"
	"time"

	"github.com/FF0E/chunkfleet/internal/protocol"
)

// listNotices answers GET /v1/notices.
func (s *Server) listNotices(w http.ResponseWriter, r *http.Request) {
	list, err := s.notices(r.Context())
	if err != nil {
		s.fail(w, err)
		return
	}
	writeJSON(w, http.StatusOK, list)
}

// notice is a problem the web app shows on every page until it clears.
type notice struct {
	Text string `json:"text"`
	Link string `json:"link"` // the app's page with the details
}

// crashShown is how long a crash stays among the notices, also once its
// instance runs again: the agent's stable run, after which it forgets the
// crashes before.
const crashShown = 10 * time.Minute

// eventShown is how long a problem an event raised stays among the notices
// after the last such event, unless a recovered event clears it first.
const eventShown = 10 * time.Minute

// notices are the problems of the moment (architecture, sections 4 and 5.4):
// a machine silent for a minute; a machine whose agent reaches the panel over
// plain HTTP from a public address; a machine whose servers Velocity cannot
// reach, for want of an address; instances that crashed, could not start or
// stopped responding; and connections Velocity could not make or logins a
// server refused, as their events tell. They come afresh from what the panel
// holds, so each clears by itself once its cause is gone; a crash's while the
// instance runs again, once the crash is crashShown old.
func (s *Server) notices(ctx context.Context) ([]notice, error) {
	names, err := rowsOf(ctx, s.db, scanOne[string], `SELECT name FROM machines ORDER BY name`)
	if err != nil {
		return nil, err
	}
	addr, err := loadAddressing(ctx, s.db)
	if err != nil {
		return nil, err
	}
	backends, err := backendMachines(ctx, s.db)
	if err != nil {
		return nil, err
	}
	list := []notice{}
	s.mu.Lock()
	defer s.mu.Unlock()
	for _, name := range names {
		var seen time.Time
		if l := s.live[name]; l != nil {
			seen = l.lastSeen
		}
		switch {
		case seen.IsZero() && time.Since(s.started) >= s.silent:
			list = append(list, notice{fmt.Sprintf("Machine %s has not been heard from since the panel started at %s.", name, when(s.started)), "/machines"})
		case !seen.IsZero() && time.Since(seen) >= s.silent:
			list = append(list, notice{fmt.Sprintf("Machine %s has been silent since %s.", name, when(seen)), "/machines"})
		}
		if l := s.live[name]; l != nil && l.plain != "" {
			list = append(list, notice{fmt.Sprintf("Machine %s reaches the panel over plain HTTP from the public address %s, so its token, and with it the network's secrets, "+
				"could be read on the way. Put TLS in front of the panel, with nginx or a tunnel, or let the machine reach it over a private network.", name, l.plain), "/machines"})
		}
		if addr.machine != "" && slices.Contains(backends, name) && addr.address(name) == "" {
			reported := cmp.Or(strings.Join(addr.reported[name], ", "), "none yet")
			list = append(list, notice{fmt.Sprintf("Machine %s has no address Velocity can reach, so its servers stay out of the registry. "+
				"On the component %s, set %s to a network that holds one of the addresses its agent reported (%s), or give the machine a fixed address in %s.",
				name, addr.proxy, backendNetwork, reported, backendAddresses), "/components/" + addr.proxy})
		}
		if online, _ := s.onlineLocked(name); !online {
			continue
		}
		for _, st := range s.live[name].report.Instances {
			switch {
			case st.Crash != nil && (st.State == protocol.Crashed || time.Since(st.Crash.Time) < crashShown):
				list = append(list, notice{fmt.Sprintf("Instance %s crashed at %s: %s.", st.Name, when(st.Crash.Time), st.Crash.Exit), "/instances"})
			case st.State == protocol.Crashed:
				list = append(list, notice{fmt.Sprintf("Instance %s crashed.", st.Name), "/instances"})
			}
			if st.State == protocol.Failed {
				list = append(list, notice{fmt.Sprintf("Instance %s could not start: %s", st.Name, st.Error), "/instances"})
			}
			if st.Base != nil && st.Base.NotResponding {
				list = append(list, notice{fmt.Sprintf("Instance %s is not responding: its base has sent no status for 30 s.", st.Name), "/instances"})
			}
		}
	}
	for _, name := range names {
		l := s.live[name]
		if l == nil {
			continue
		}
		var events []protocol.Event
		for key, ev := range l.problems {
			if time.Since(ev.Time) >= eventShown {
				delete(l.problems, key)
			} else {
				events = append(events, ev)
			}
		}
		slices.SortFunc(events, func(x, y protocol.Event) int {
			return cmp.Or(strings.Compare(x.Instance, y.Instance), strings.Compare(x.Target, y.Target), strings.Compare(x.Kind, y.Kind))
		})
		for _, ev := range events {
			text := fmt.Sprintf("%s refused a login through %s: %s (last at %s).", ev.Target, ev.Instance, ev.Reason, when(ev.Time))
			if ev.Kind == connFailed {
				text = fmt.Sprintf("%s cannot connect to %s at %s: %s (last tried at %s).", ev.Instance, ev.Target, ev.Address, ev.Reason, when(ev.Time))
			}
			list = append(list, notice{text, "/instances"})
		}
	}
	return list, nil
}

// when shows a time in the panel's time zone.
func when(t time.Time) string {
	if t.IsZero() {
		return ""
	}
	return t.Local().Format(time.DateTime)
}
