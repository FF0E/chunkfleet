# Architecture

The design of Chunkfleet: the panel, its agents and the servers they run. The reference pages ([panel](panel.md), [agent](agent.md), [blueprints and settings](blueprints.md), [local API](local-api.md)) hold the details.

## At a glance

- One **panel** manages every machine and every server: a web interface, an API, its own small database, and the live list of what runs where.
- Each **machine** runs one **agent**. The agent opens every connection to the panel, over plain HTTP. It posts reports, and asks what is waiting for it with a request the panel holds open until there is news. Machines need no public address.
- Agents run **instances** of **components**: Velocity, the lobby and the game modes, each made from a **blueprint**. Every instance is a systemd unit with its own memory and CPU limits, so no part can harm another.
- Instances talk only to their own agent, through the **base**: a small piece of shared code inside each server.
- The panel tells Velocity and the lobby what runs, through their agents. Players never pass through the panel: while it is down nothing new starts, but everyone keeps playing and joining.
- The entry point (panel, agent, database, Velocity, lobby) fits on one 1 core 1 GB machine with room for Pumpkin games, and the same design spreads over many machines.
- Go builds the panel (`chunkfleet`) and the agent (`chunkfleet-agent`) as two programs from one codebase.

```
                 admin's browser
                       │
                  ┌────┴────┐
                  │  panel  │   pages, API, database, registry
                  └────┬────┘
      HTTP, always opened by the agent: reports go up as POST requests,
      tasks come down as answers to a GET the panel holds open
          ┌────────────┼─────────────┐
       ┌──┴──┐      ┌──┴──┐       ┌──┴──┐
       │agent│      │agent│       │agent│      one per machine
       └──┬──┘      └──┬──┘       └──┬──┘
      Velocity        smp        bedwars-1     instances: one systemd unit each,
      lobby                      bedwars-2     each talking only to its own agent

   players ──> Velocity ──> lobby, smp, bedwars-1 ...   (never through the panel)
```

## 1. Purpose and principles

The admin manages every machine and server of the network in one place and decides what runs where.

| Principle | What it means here |
|---|---|
| One panel, an agent on each machine, talking over HTTP | Agents connect out; only the panel needs an address |
| Everything goes through the agents, Velocity and the lobby included | Velocity is a component like any other, with its backend addresses in its own settings |
| Any mix of parts on one machine or many, none affecting another | Every part is a systemd unit with limits |
| From one 1 core 1 GB machine to thousands of instances and players | Small programs, event driven, nothing on the player's path |
| Minimal: no complicated authentication, backup or recovery | Tokens instead of logins; after a failure, state is simply sent again |
| Velocity, the lobby and the modes are code on a shared base, each built on its own | A new mode starts as a copy of a template |
| All settings in the database, only bootstrap values in a file | The agent writes each server's config files from settings at every start |
| The panel makes no network decisions | Addresses are the admin's choice; the panel suggests and warns |

## 2. Concepts and words

| Word | Meaning |
|---|---|
| Machine | One computer or VM with one agent. |
| Panel | The central program: API, web pages, database, registry. It runs once. |
| Agent | The program on each machine that runs its instances and reports on them. |
| Blueprint | A versioned package that describes one kind of server: downloads, config files, start line, settings. A folder with `blueprint.toml`, and a zip in the panel, such as `smp@1.0.0`. It never changes once imported. |
| Component | The admin's use of a blueprint: its version, setting values, allowed machines, memory and number of instances. Its name never changes. For components that take players, it is also where players are sent, such as `smp`. |
| Instance | One running server of a component on one machine, named `<component>-<n>`, such as `bedwars-3`. Numbers are never reused. |
| Platform | The software an instance runs: Velocity, Paper, Purpur or Pumpkin. |
| Role | What a blueprint is for: `proxy`, `lobby`, `mode` (a game mode) or `service` (takes no players). |
| Kept or fresh | A kept instance keeps its files and restarts in place (Velocity, the lobby, the SMP). A fresh one is a new copy each time, thrown away when it stops, so its component can run on demand (mini games). |
| Setting | A named value of a component, with a default from its blueprint. It reaches config files through `{{placeholders}}` at each start, and the server's own plugins live through the base. |
| Address | What Velocity dials to reach an instance: the address chosen for its machine, plus the instance's port. |
| Registry | The panel's live list of components and their running instances. It goes out as the **registry view** for Velocity and the **menu view** for the lobby. |
| Base | The shared code inside each server that talks to its local agent. |
| Desired state | What the panel wants running on a machine. The agent compares it with what runs and fixes the difference. |
| Notice | A problem shown in the panel, such as a crash or an address Velocity cannot reach, until it clears. |

## 3. The parts and what each owns

| Part | Runs as | Owns |
|---|---|---|
| Panel | one unit | desired state, settings, tokens, blueprint files, the registry |
| Agent | one unit per machine, as root | the machine's instances, its download cache, its last desired state |
| Base | code inside each server | the server's link to its agent |
| Velocity plugin | part of the proxy instance | registering instances, routing players |
| Lobby | an instance of `lobby` | the menu where players pick a mode |
| Game modes | instances of `mode` components | their own rules and game data |
| Game database | MariaDB, its own unit | game data and the public plugins' data |

**Panel.** A JSON API under `/v1/` for agents and scripts, and web pages as a React single page app inside the panel's program, which uses only that API and updates live by asking every second or two ([the panel](panel.md#web-pages)). Its own data is in SQLite, with MariaDB as an option not built yet; only the address it listens on and its database connection sit in a bootstrap file. It stores blueprint files by SHA-256, builds the registry in memory, and never starts a process or carries a player.

**Agent.** It runs as root, because it creates units, but only ever creates sandboxed ones. It keeps a cache of downloads by SHA-256 (the JDK, server jars, the Pumpkin binary), shared read only by all instances; one folder per instance; and the last desired state and views, so the machine carries on while the panel is away. For each instance it fetches the files (third party ones straight from the vendor, checked against their pinned SHA-256), fills the placeholders, starts and watches it, restarts a kept instance after a crash, reports, and serves the local API on 127.0.0.1.

**Base.** It hands the server's own plugins their settings live, reports status (ready, joinable, players, phase), drains players to the lobby before a stop, says "done" after a round, sends players between modes, and runs console lines from the panel. It never wraps the platform's API. Paper and Purpur get one small plugin, `Base.jar`. On Velocity it is part of the Velocity plugin. Pumpkin plugins include a Rust crate that never waits for an answer, because a waiting plugin stalls the tick.

**Velocity plugin.** The base plus registry and routing. It registers each component's name as a server, adds and removes instances, and sends each player to the fullest instance with room (modes) or the emptiest (lobbies). It holds players while a mode starts, provides `/lobby`, fails over to the lobby, and reports failed connections and refused logins.

**Lobby.** An ordinary component with role `lobby` on Pumpkin, built like any mode. Its menu comes from the menu view.

**Game modes.** Components with role `mode`, each its own code on the base, started by copying a template blueprint. The smallest is one plugin class. Each mode's menu entry is a setting of its component.

**Game database.** MariaDB, shared by all game data. It stays outside the panel: Debian's package and unit, a drop in with its limits, and users made by hand. The panel knows only its address and each component's database user and password. It can become a `service` component later.

## 4. The data model

| Table | One row is | Main fields |
|---|---|---|
| machines | a machine and its agent | name, token hash, port range, "takes new instances", the facts its agent last reported (addresses, CPU, memory, versions, mode), saved whenever they change |
| blueprints | one imported blueprint version | name, version, role, platform, kept or fresh, downloads, start line, settings with defaults, files by SHA-256 |
| components | the admin's use of a blueprint | name, blueprint version, memory, CPU weight, allowed machines, instance count (fixed, or on demand with how many stay ready and a maximum), setting values |
| instances | one instance | name, component, machine, port, desired state (running, stopped or deleted), restart counter, `gen` |
| global settings | a value the whole network shares | the network's JDK, the game database's address, the admin token's hash |

```
blueprints 1 ──< components 1 ──< instances >── 1 machines
```

- Velocity's settings (bind address, forwarding secret, backend network, addresses per machine) live in the proxy component, like any component's.
- `gen` rises with every change to an instance, and the agent reports the `gen` it runs. The restart counter makes a repeated restart harmless.
- Only in memory, and rebuilt from reports after a restart: what actually runs, metrics, notices, the registry, and each agent's queue. Of the reports, the panel saves only each machine's facts, so they stay known while the machine is offline.

## 5. Communication

### 5.1 Agent and panel

The agent opens every request, so only the panel needs an address.

- The panel keeps a **queue for each agent**.
- The agent sends a GET with its machine token and gets what is waiting: its desired state if it changed, the views its instances read if they changed, and any **one time commands** (console input, kill, log watching, uploads).
- When nothing waits, the panel holds the request for up to about 25 s, then answers empty, and the agent asks again at once. News arrives the moment it exists, and the hold stays under the 60 s that nginx allows by default.
- Reports go up as POST requests, with the bases' statuses and events: in full when the agent starts, then on change at most once a second, metrics every 10 s, and log lines only while a console page is open.

Rules:

- **Desired state, not orders.** Start, stop and restart are fields of each instance, so a machine that was away catches up with its next answer, and nothing happens twice.
- **The queue stays small.** A newer desired state or view replaces the one waiting. Commands wait in order and expire after 10 s, so a returning machine never runs stale console lines.
- **Nothing gets lost.** A lost answer shows up as an older `gen` in the next report, and the panel queues the desired state again. After either side restarts, the first answer and the first report are complete.
- **Silence** for 30 s marks a machine offline, and a notice follows after 60 s, so short drops make no noise.
- **Retries** wait a random time that grows from 1 s up to 60 s, so agents never return all at once.
- **Versions** live in the path (`/v1/`), and within a version there are only additions. The token travels in a header, never in the address, because proxies log addresses.

### 5.2 Instances and their agent

Each instance talks only to the agent on its machine, over HTTP on 127.0.0.1, in the same shape: a held GET to hear what to do, and POST requests to say what happened.

| Request | From | What |
|---|---|---|
| `GET /v1/watch`, held open | the base | changed settings, console lines, a drain request, the view its role reads |
| `POST /v1/status` | the base, every 10 s and on change | ready, joinable, players, phase, problems |
| `POST /v1/events` | Velocity, or any instance | a failed connection, a refused login, players waiting for a mode |

At every start the agent passes each instance the API's address and a token of its own in its environment. A base that has posted a status and then stays silent for 30 s makes the agent report "not responding". Console lines reach a server only through its base. To stop an instance with a base, the agent asks the base to drain, waits until the players are gone or 30 s pass, then sends SIGTERM, on which Velocity, Pumpkin and Paper save and exit. An instance without a base gets SIGTERM at once. [The local API](local-api.md) describes it in full.

### 5.3 The registry, Velocity and the lobby

The panel combines what should run (its database), what runs and is ready (the reports) and Velocity's address settings into two views:

| View | Goes to | Holds |
|---|---|---|
| Registry view | the machine that runs Velocity | every component that takes players, with each running instance's address and whether it is joinable |
| Menu view | the machine that runs the lobby | each mode's label, icon, order, state (open, starting, full, offline) and player total |

```
panel ──queue──> agent on Velocity's machine ──watch──> Velocity adds and removes instances
      ──queue──> agent on the lobby's machine ──watch──> the lobby redraws its menu
```

Each agent keeps the views on disk, and Velocity loads its view before it opens its port, so even a Velocity restart during a panel outage finds every backend. The panel decides what runs; Velocity decides where each player goes, with its own player counts.

Adding a mode:

1. The admin creates the component `bedwars`. Within about a second Velocity knows the name, and the lobby's menu shows Bed Wars as starting.
2. The panel picks the allowed machine with the most free memory and queues `bedwars-1` for its agent.
3. The instance reports ready and joinable. The registry view gains its address, and the menu shows Bed Wars as open.
4. A player clicks Bed Wars, the lobby sends `Connect bedwars`, and Velocity sends the player to `bedwars-1`.

**Addresses.** The panel picks one address for each machine: 127.0.0.1 on Velocity's own machine, otherwise a fixed one from Velocity's settings, or the one the machine's agent reported inside the backend network that Velocity's settings name. A machine without a usable address gets a notice offering its reported addresses, and stays out of the registry until the admin picks one. Backends listen only on that address, and their ports come from a range per machine and need only be unique there. Velocity learns every address and port from the registry view, and its own public port is its bind setting. [Addresses](blueprints.md#addresses) and [ports](blueprints.md#ports) give the rules, and [the views](local-api.md#the-views) the fields.

### 5.4 When a part fails

| What fails | Keeps working | Stops | What happens next |
|---|---|---|---|
| Panel | every instance: joining, playing, switching, `/lobby`, failover | new instances, changes, console, pages | agents come back within seconds, and everything is sent again |
| Agent, systemd mode | its instances, which are separate units | that machine's reports | offline after 30 s; systemd restarts the agent, which finds its units |
| Agent, plain mode | other machines | that machine's instances, which are its children | they start again with the agent |
| Reboot while the panel is down | kept instances, started from the agent's saved state | fresh instances | the agent reports when the panel returns |
| Instance crash or hang | everything else | that instance | a crash event with its last log lines, or "not responding"; kept instances restart, fresh ones are replaced |
| Velocity cannot connect to an instance, or is refused | everything else | that instance, for players | a notice names the address or the refusal, and clears itself once it works |
| Velocity restart | other instances | its players are disconnected | its view comes from the agent before its port opens |
| Lobby down | players already in games | new joins, since there is no fallback server | it restarts as a kept instance |
| Game database down | the panel and running games | every login hangs on LuckPerms and LibertyBans | instances list it as a problem until MariaDB is back |

Deleting a kept instance stops it and keeps its folder, so worlds are never deleted by the platform; the admin removes the folder by hand. Losing contact never removes or moves anything: only an observed stop takes an instance out of the registry.

## 6. Data paths

```
control data     instance ──> its agent ──> panel     settings, status, the registry
game data        Paper or Purpur plugin ──> MariaDB    player stats, match results
public plugins   LuckPerms, LibertyBans ──> MariaDB    permissions, bans
```

- **Control data** goes through the agents to the panel.
- **Game data** goes straight from the plugins to the shared game database, never through the panel. The panel stays off the gameplay path and can read the same database for statistics later.
- **Modes share the database.** Each mode keeps its own tables, and shared player data has common tables. The base hands each server the database's address and credentials through its settings.
- **Public plugins** such as LuckPerms and LibertyBans connect directly, with their database settings filled in through placeholders. There is no database proxy in the agent.
- **Pumpkin modes** cannot connect, because Pumpkin plugins have no database driver. Their game data has to go through a bridge on the proxy.
- If machines one day cannot reach the database or each other, a tunnel through the agents, not built yet, would carry database and Minecraft traffic alike.

## 7. Isolation and resources

Every part runs as a systemd unit with limits and sandboxing, with no container runtime. Measured, this costs nothing at run time and a few milliseconds per start, where Docker's layer would take 150 to 185 MB of a 1 GB machine.

- **Units:** the agent starts each instance as a transient unit through systemd, and follows its state from the unit's cgroup and systemd. After a reboot the agent starts the kept instances again. The panel, the agent and MariaDB are ordinary units, MariaDB with a drop in for its limits.
- **Separation:** each instance runs as its own user (`DynamicUser=`) with one writable folder. The rest of the system, including the shared JDK and binaries from the cache, is read only to it. It cannot see other processes, has no privileges to gain, and may bind only its own port.
- **Memory:** one number per component. The agent sets the unit's limit to it, keeps the unit out of swap, and gives a Java server a heap of that number minus its blueprint's overhead, 400 MB for Velocity and 900 MB for Paper. The overhead holds the JVM's own memory, which grows with the machine's CPUs, and the cache of the files the server runs from, which the limit also counts; a Java server whose limit is too small does not die but thrashes. Small machines get no heap pre touch. The panel and the agent cap Go's memory from their own units.
- **CPU:** weights rather than tight caps, because a cap below a server's bursts freezes its ticks. Velocity, the lobby and MariaDB weigh most, the panel and the agent least. When the whole machine runs out of memory, games and the panel go before Velocity, the lobby or the database.

**Plain mode.** The agent can instead run instances as plain child processes: no limits, no sandboxing, and they stop when the agent stops. The panel marks such a machine as not isolated. The instances run as the agent's own user, whichever it is. It serves development, since containers, Windows and macOS have no systemd, and machines without systemd. The agent picks the mode itself: systemd mode when it runs as root on a machine booted with systemd, plain mode otherwise.

**Containers later.** If untrusted modes or a customer ever need containers, Podman with Quadlet can become a third way to run instances behind the same interface.

## 8. Security

Light by design:

| Token | Made by | Kept | Allows |
|---|---|---|---|
| Admin | the panel at its first start, shown once | as a hash in the panel; in the browser, in a cookie page scripts cannot read | everything; a command on the panel's machine replaces it |
| Machine | the panel when the admin adds a machine | in the agent's config file, readable only by the agent's user, and as a hash in the panel | that machine's instances, settings and views only |
| Instance | the agent at each start of the instance | in the instance's environment | its own settings and view, on 127.0.0.1 only |

- Tokens are random UUIDs, too many to guess. The machine token is permanent, with no join token exchange. The panel warns when two agents use one token (not built yet). Removing a machine revokes its token, and its agent stops its instances and keeps their files.
- **TLS** is the user's choice in front of the panel (nginx or a tunnel). The panel warns, never blocks, when an agent's plain HTTP crosses a public address, since the machine token, and with it the forwarding secret and database passwords, could be read on the way.
- **Secrets** are settings marked secret: stored in the panel's database, which only root can read, shown masked, sent only to the machines that run the component, and written into its files or environment at start.
- **The agent** never runs a command from the panel as root; console lines go to the server, not to a shell. Whoever holds the admin token can run code in every instance, so that is the token to guard.
- **Network:** backends listen only on the address Velocity uses for their machine, so on one machine they are unreachable from outside. Across machines, the private network and firewall are the admin's choice.

## 9. Deployment shapes

**One machine, 1 core and 1 GB.** Everything together: the panel, the agent, MariaDB, Velocity, the lobby and Pumpkin games. Measured in a minimal Debian 13 VM with one player in the lobby:

| Part | Memory |
|---|---|
| Debian itself | about 120 MB in that VM, plus 60 MB the kernel keeps; 100 to 200 MB on a stock install |
| MariaDB 11.8 with a 32 MB buffer pool and small Aria and key caches | about 100 MB |
| The panel and the agent | about 30 MB |
| Velocity with LuckPerms and LibertyBans, heap 170 MB, in a unit of 570 MB | about 335 MB |
| The Pumpkin lobby | about 100 MB, 65 MB without players |
| Left for more players, Pumpkin games and file cache | about 290 MB, 390 MB without players |

A Paper game does not fit here, and modes on demand keep 0 instances ready. Every address is 127.0.0.1. Only Velocity's port is public, and the admin reaches the panel through a tunnel or nginx.

**A few machines.** For example:

```
              players :25565
                    │
   machine 1 ───────┴───────  panel, agent, Velocity, lobby, MariaDB
       │       private network
   machine 2                 agent, smp
   machine 3                 agent, mini games on demand
```

Agents reach the panel over the private network. Velocity's backend network setting picks each machine's private address. MariaDB listens on its private address, and the firewall admits only the machines that use it.

**Many machines.** The panel on a small machine of its own, Velocity on its own, lobbies on a few machines, many game machines, and the database on its own. For 5,000 instances on 500 machines, an estimate gives 300 to 700 small messages a second, a few percent of one core, and 40 to 60 MB for the panel. Far beyond that, the first strain would be the registry view, which goes to Velocity's machine in full whenever it changes; sending only the changes is the fix if that ever matters. A second proxy is left for later.

## 10. Left out

- Containers; users and roles, token expiry and certificates; several proxies; tunnels between machines; a panel that survives its own machine failing.
- Backups and restores in the panel, since backups stay per machine; automatic moves when a machine is lost.
- Metric history, log storage and notices by email, which Prometheus, journald and similar tools can cover when wanted.
- Agents that update themselves; MariaDB as a component; the panel creating database users.
- Blueprints built from other blueprints, a catalog, signatures, and a command that makes a mode from a template.
- Placement beyond "the most free memory"; forced hosts, parties, queues and matchmaking; player statistics; Java AOT caches.
- Network systems built on the platform rather than in it, such as a bridge on the proxy for permissions and mutes on Pumpkin servers, and a resource pack at join.
