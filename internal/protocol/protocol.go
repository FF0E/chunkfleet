// Package protocol holds the JSON messages between the panel and its agents,
// sent under /v1/agent/, the messages between an agent and the base inside
// each of its servers, on the agent's local API, and the blueprint manifest
// that the panel and the agents read. Within v1 there are only additions, so
// a receiver ignores fields it does not know, and an older agent keeps
// working with a newer panel.
package protocol

import (
	"bytes"
	"regexp"
	"time"
)

// The desired states of an instance, which agents also report.
const (
	Running = "running"
	Stopped = "stopped"
	Deleted = "deleted"
)

// The other states an agent reports; see InstanceStatus.
const (
	Starting = "starting"
	Stopping = "stopping"
	Crashed  = "crashed"
	Failed   = "failed"
	Moving   = "moving"
)

// Watch is the answer to GET /v1/agent/watch?gen=N&views=V. The panel answers
// at once when the machine's desired state is not gen N, its views are not
// version V, or commands are waiting. Otherwise it holds the request for
// about 25 s and answers 204 No Content, and the agent asks again at once.
type Watch struct {
	// Desired is set when the machine's desired state changed. It is
	// complete: it replaces everything the agent had.
	Desired  *Desired  `json:"desired,omitempty"`
	Commands []Command `json:"commands,omitempty"`
	// Views is set when the views the machine's servers read changed. It is
	// complete too. An agent that sends no views parameter never gets it.
	Views *Views `json:"views,omitempty"`
}

// Views are what the panel tells the servers that route players
// (architecture, section 5.3), made from what should run, what the agents
// report and the proxy's address settings. A machine gets only those its
// servers read: Registry where the proxy runs, Menu where a lobby runs. The
// agent keeps the last ones on disk, so a server that starts while the panel
// is away still gets them, and hands each to the base of the server whose
// role reads it (see LocalWatch).
type Views struct {
	// Version names the content, so the agent can say what it has: it sends
	// it back as ?views= on its next watch. Empty when there are no views.
	Version  string    `json:"version"`
	Registry *Registry `json:"registry,omitempty"`
	Menu     *Menu     `json:"menu,omitempty"`
}

// Registry is the registry view, for the proxy: every component that takes
// players, with each running instance's address and whether it is joinable.
type Registry struct {
	Components []RegistryComponent `json:"components"` // by name
}

// RegistryComponent is a component whose blueprint has the role lobby or
// mode. It is listed while it exists, also while none of its instances runs.
type RegistryComponent struct {
	Name string `json:"name"`
	Role string `json:"role"` // lobby or mode
	// State is MenuOpen, MenuStarting, MenuFull or MenuOffline, as in the
	// menu view, so the proxy knows whether players may wait for the
	// component to start an instance.
	State     string             `json:"state"`
	Instances []RegistryInstance `json:"instances"` // the running ones, by number
}

// RegistryInstance is a running instance of a component that takes players.
type RegistryInstance struct {
	Name     string `json:"name"`
	Address  string `json:"address"`  // what the proxy dials: host and port, such as 127.0.0.1:30067
	Joinable bool   `json:"joinable"` // it takes players now, by its base's last status
}

// Menu is the menu view, for the lobby: the game modes players can pick.
type Menu struct {
	Modes []MenuMode `json:"modes"` // by order, then name
}

// MenuMode is a component whose blueprint has the role mode.
type MenuMode struct {
	Name    string `json:"name"`    // the component, which the proxy knows as a server name
	Label   string `json:"label"`   // its setting menu-label, or else its name
	Icon    string `json:"icon"`    // its setting menu-icon, an item such as grass_block; empty for none
	Order   int    `json:"order"`   // its setting menu-order, or else 0
	State   string `json:"state"`   // MenuOpen, MenuStarting, MenuFull or MenuOffline
	Players int    `json:"players"` // on its running instances, by their bases
}

// The states of a component in the views, from its instances: open when one
// takes players, starting when one is on its way, full when one runs but none
// takes players, offline when none runs or starts. A mode on demand below its
// most is open while none of its instances runs or starts, since the panel
// starts one for players who wait for it.
const (
	MenuOpen     = "open"
	MenuStarting = "starting"
	MenuFull     = "full"
	MenuOffline  = "offline"
)

// Desired is everything the panel wants on one machine.
type Desired struct {
	// Gen changes with every change on this machine. The agent sends it back
	// as ?gen= on its next watch. Gen 0 asks for the full state at once.
	Gen       int64      `json:"gen"`
	Instances []Instance `json:"instances"`
	// Blueprints holds the manifest of each blueprint the instances use,
	// keyed by "name@version".
	Blueprints map[string]Blueprint `json:"blueprints"`
}

// Instance is one instance as the panel wants it.
type Instance struct {
	Name      string `json:"name"`
	Component string `json:"component"`
	Blueprint string `json:"blueprint"` // name@version, a key of Desired.Blueprints
	Port      int    `json:"port"`
	// Address is where the instance listens: 127.0.0.1, or for the proxy
	// the address of its bind setting. An older panel leaves it empty,
	// which means 127.0.0.1.
	Address   string `json:"address,omitempty"`
	Memory    int    `json:"memory"` // MB
	CPUWeight int    `json:"cpu_weight"`
	// Settings are the blueprint's defaults, overlaid with the network's
	// values (the global settings and the proxy's forwarding secret), then
	// with the component's own values, so the agent needs nothing else to
	// fill placeholders.
	Settings map[string]string `json:"settings"`
	// Desired is running, stopped or deleted. An instance stays in the list
	// as deleted until its agent reports it gone.
	Desired string `json:"desired"`
	// Restart rises with each restart the admin asks for. The agent restarts
	// the instance once whenever it is higher than the last one it acted on,
	// so a repeated answer never restarts twice.
	Restart int64 `json:"restart"`
	// Gen rises with every change to this instance, and the agent reports the
	// gen it acted on.
	Gen int64 `json:"gen"`
	// Upload asks the agent to stop the instance and send its folder to the
	// panel, as a tar archive with POST /v1/agent/upload/<name>, because the
	// admin moves it to another machine; the panel then takes it off this
	// machine's desired state.
	Upload bool `json:"upload,omitempty"`
	// Archive is the SHA-256 of the folder an instance brought along when it
	// moved here, which the agent fetches from GET /v1/agent/files/<sha256>
	// and unpacks in place of the instance's folder before its first start
	// on this machine, and never again. Empty once it ran here, and for an
	// instance that never moved.
	Archive string `json:"archive,omitempty"`
}

// Command is a one time command for an instance. It reaches the agent at most
// once, and expires after 10 s if no watch picks it up, so a machine that comes
// back never runs stale console lines.
//
// The ops: console passes Line to the server's base, which runs it as a
// console command (see LocalWatch); kill ends the server at once; log asks the
// agent to send the instance's log lines for the next 30 s (see Log), and the
// panel repeats it while a console page is open.
type Command struct {
	ID       int64  `json:"id"`
	Instance string `json:"instance"`
	Op       string `json:"op"`             // console, kill or log
	Line     string `json:"line,omitempty"` // console only
}

// Log is the body of POST /v1/agent/log: lines of an instance's log, which the
// agent sends after a log command, about twice a second while there are new
// ones. The first message of a watch carries the log's last lines, so a quiet
// server's console is not empty, and marks itself First, since those lines may
// repeat what the panel already holds.
type Log struct {
	Instance string   `json:"instance"`
	First    bool     `json:"first,omitempty"`
	Lines    []string `json:"lines"`
}

// Report is the body of POST /v1/agent/report. It is always complete: the
// panel replaces the machine's last report with it. Agents send one when they
// start, after every change but at most once a second, and every 10 s.
type Report struct {
	Facts     Facts            `json:"facts"`
	Instances []InstanceStatus `json:"instances"`
	Metrics   Metrics          `json:"metrics"`
	// Events are the bases' events since the last report that reached the
	// panel, oldest first; the agent keeps at most 100 and drops the oldest.
	Events []Event `json:"events,omitempty"`
}

// Facts describe the machine and its agent.
type Facts struct {
	Hostname  string   `json:"hostname"`
	OS        string   `json:"os"`
	Arch      string   `json:"arch"`
	CPUs      int      `json:"cpus"`
	Memory    int      `json:"memory"` // MB
	Addresses []string `json:"addresses"`
	Version   string   `json:"version"` // the agent's
	Mode      string   `json:"mode"`    // plain or systemd
}

// Metrics are the machine's basic numbers at the time of a report. They change
// all the time, so they stay out of Facts, which the panel saves.
type Metrics struct {
	Load       float64 `json:"load"`        // the load average over one minute
	MemoryFree int     `json:"memory_free"` // MB available to new processes
	DiskFree   int     `json:"disk_free"`   // MB free where the agent keeps its instances
}

// InstanceStatus is what the agent sees of one of its instances.
type InstanceStatus struct {
	Name string `json:"name"`
	// Gen is the instance gen that the state reflects. For a running process
	// it is the gen the process started with, because changes to settings,
	// memory or the blueprint apply at the next start; a gen below the
	// panel's then means a restart would apply a change. Otherwise it is the
	// newest gen the agent has.
	Gen int64 `json:"gen"`
	// State is one of these:
	//   starting  the agent fetches files and starts the process
	//   running   the process runs
	//   stopping  the agent asked the process to stop and waits for it
	//   stopped   no process runs, as the panel wants
	//   crashed   the process ended without being asked to; a kept instance
	//             starts again after a wait, a fresh one waits for a restart
	//   failed    the process could not start, see Error; the agent tries
	//             again after a wait
	//   moving    the instance moves to another machine, and its folder goes
	//             to the panel; Error says why a try failed, after which the
	//             agent tries again after a wait
	//   deleted   an instance the panel deleted is gone, and the panel then
	//             forgets it
	State string `json:"state"`
	Error string `json:"error,omitempty"` // why the last start, or the last try to send a moving instance's folder, failed
	Crash *Crash `json:"crash,omitempty"` // the last crash since the agent started
	// The process's use of the machine, while it runs.
	CPU        float64 `json:"cpu,omitempty"`         // percent of one core since the last report
	MemoryUsed int     `json:"memory_used,omitempty"` // MB
	// Base is the status the server's base last posted, while the server
	// runs; nil for a server without a base, or before its first status.
	Base *BaseStatus `json:"base,omitempty"`
}

// The agent's local API, on 127.0.0.1, is how the base inside each server
// talks to its agent (architecture, section 5.2). Each server gets the API's
// address and a token of its own in its environment, as AGENT_URL and
// AGENT_TOKEN, and the token alone tells the agent which instance asks, so an
// instance can only ever act for itself. docs/local-api.md describes it.

// LocalWatch is the answer to a base's GET /v1/watch?gen=N. The agent answers
// at once when its gen is not N, when console lines wait, and on the first
// watch of a server's run; otherwise it holds the request until something
// changes or 15 s pass, then answers 204 No Content.
type LocalWatch struct {
	// Gen rises with every change of Settings, Drain or the view the server
	// reads. The base sends it back as ?gen= on its next watch; 0 asks for
	// everything at once.
	Gen int64 `json:"gen"`
	// Settings are all of the instance's settings, always complete. A
	// setting its blueprint declares and no placeholder uses (Setting.Restart
	// false) changes here while the server runs; every other keeps the value
	// the server started with.
	Settings map[string]string `json:"settings"`
	// Drain asks the base to move its players out, because the agent will
	// stop the server once its players reach 0 or 30 s pass. Once true, it
	// stays true until the server ends.
	Drain bool `json:"drain"`
	// Console holds lines the admin typed, to run as console commands, each
	// sent once, in order. A line no watch takes within 10 s is dropped.
	Console []string `json:"console,omitempty"`
	// Registry goes to the base of a server whose blueprint has the role
	// proxy, and Menu to one with the role lobby: each complete in every
	// answer, as the agent last got it from the panel, and left out for
	// other servers and while the agent has none yet.
	Registry *Registry `json:"registry,omitempty"`
	Menu     *Menu     `json:"menu,omitempty"`
}

// BaseStatus is the body of a base's POST /v1/status, which it sends every
// 10 s and at once when something in it changes.
type BaseStatus struct {
	Ready    bool     `json:"ready"`    // the server has loaded and could take players
	Joinable bool     `json:"joinable"` // it takes players now
	Players  int      `json:"players"`  // players online on it
	Phase    string   `json:"phase,omitempty"`
	Problems []string `json:"problems,omitempty"` // what is wrong now, such as "the database is unreachable"
	// NotResponding is set by the agent, never by a base: the base had
	// posted a status in this run of its server, then none for 30 s.
	NotResponding bool `json:"not_responding,omitempty"`
}

// Event is the body of a base's POST /v1/events: something that happened
// and must not be merged away like a status. The agent sets Instance and
// Time, and passes the event on in its next report.
type Event struct {
	Instance string    `json:"instance,omitempty"` // the instance that posted it
	Time     time.Time `json:"time"`               // when its agent took it
	// Kind is one of these, and receivers ignore kinds they do not know:
	//   conn_failed    Velocity cannot connect to Target at Address; Reason
	//                  is the error
	//   login_refused  Target refused a player's login through Velocity;
	//                  Reason is its message
	//   recovered      the problem of kind Of with Target is gone
	//   demand         Players players wait for the component Target
	Kind    string `json:"kind"`
	Target  string `json:"target,omitempty"`
	Address string `json:"address,omitempty"`
	Reason  string `json:"reason,omitempty"`
	Players int    `json:"players,omitempty"`
	Of      string `json:"of,omitempty"`
}

// Crash says how an instance ended without being asked to.
type Crash struct {
	Time  time.Time `json:"time"`
	Exit  string    `json:"exit"`  // such as "exit status 1" or "signal: killed"
	Count int       `json:"count"` // crashes in a row; a run of 10 minutes starts the count again
	Log   []string  `json:"log"`   // the last lines of the instance's log
}

// Blueprint is one blueprint version: the manifest made from blueprint.toml.
// The panel never changes it once imported.
type Blueprint struct {
	Name     string `json:"name"`
	Version  string `json:"version"`  // MAJOR.MINOR.PATCH
	Platform string `json:"platform"` // velocity, paper, purpur or pumpkin
	Role     string `json:"role"`     // proxy, lobby, mode or service
	Kept     bool   `json:"kept"`     // false: each instance is a fresh copy
	Memory   int    `json:"memory"`   // MB, the default for new components
	// JavaOverhead is the memory in MB a Java server needs beyond its heap,
	// so {{heap}} is the memory minus this. 0 for Pumpkin.
	JavaOverhead int               `json:"java_overhead,omitempty"`
	Start        string            `json:"start"` // the command line, with placeholders
	Env          map[string]string `json:"env,omitempty"`
	// Downloads come from their vendor's URL, checked against their SHA-256.
	Downloads []File `json:"downloads,omitempty"`
	// Files are packed into the blueprint (files/ and our own builds), and
	// the panel stores them by SHA-256. The agent fills the placeholders of
	// text files and places other files, such as jars, as they are.
	Files    []File             `json:"files,omitempty"`
	Settings map[string]Setting `json:"settings,omitempty"`
}

// File is one file in an instance's folder.
type File struct {
	Path   string `json:"path"`          // relative, with forward slashes
	URL    string `json:"url,omitempty"` // downloads only
	SHA256 string `json:"sha256"`
	// Executable marks a program, such as the Pumpkin binary, which the
	// agent then places with its executable bits set.
	Executable bool `json:"executable,omitempty"`
}

// Setting is one setting a blueprint declares.
type Setting struct {
	Default string `json:"default"`
	Label   string `json:"label,omitempty"`
	Help    string `json:"help,omitempty"`
	Secret  bool   `json:"secret,omitempty"` // shown masked
	// Restart marks a setting that applies only at the next start, because a
	// placeholder in the blueprint's text files, start line or environment
	// uses it, and the agent fills those only at a start. The blueprint's
	// parser works it out; blueprint.toml has no key for it. Without it, a
	// change reaches a running server's base live.
	Restart bool `json:"restart,omitempty"`
}

// Placeholder matches {{name}} in a blueprint's text files, start line and
// environment, with a name like a setting's. Anything else in double braces
// stays as it is.
var Placeholder = regexp.MustCompile(`\{\{([a-z][a-z0-9-]*)\}\}`)

// Text tells a blueprint file whose placeholders get filled from one placed as
// it is, by the file's first bytes, the way git does: a zero byte in the first
// 8,000 bytes means binary, as in every jar, image or program.
func Text(head []byte) bool {
	return bytes.IndexByte(head[:min(len(head), 8000)], 0) < 0
}
