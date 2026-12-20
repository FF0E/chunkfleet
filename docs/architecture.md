# Architecture

How Chunkfleet works: the panel, its agents and the servers they run. The [panel's API](api.md) and the [local API](local-api.md) give the details of its two protocols, and the module format is described where modules are written, in [FF0E/chunkfleet-modules](https://github.com/FF0E/chunkfleet-modules/blob/main/modules/README.md#the-format).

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

## 1. Principles

- Each machine's agent opens every connection to the panel, so only the panel needs an address.
- Every server runs through an agent, Velocity and the lobby included, as a systemd unit with its own limits, so no part harms another.
- Players never pass through the panel: while it is down nothing new starts, but everyone keeps playing and joining.
- Every setting lives in the panel's database, and the agent writes each server's config files from its settings at every start.
- The panel sends desired state, not orders, and after a failure the state is simply sent again.
- Addresses are the admin's choice: the panel suggests and warns, but makes no network decisions.

## 2. Words

| Word | Meaning |
|---|---|
| Module | A versioned package that describes one kind of server, such as `smp@1.0.0`: downloads, config files, start line and settings. It never changes once imported |
| Component | The admin's use of a module: its version, settings, allowed machines, memory and number of instances. Its name, such as `smp`, is also where players are sent |
| Instance | One server of a component on one machine, named `<component>-<n>`, such as `bedwars-3`. Numbers are never reused |
| Role | What a module is for: `proxy`, `lobby`, `mode` (a game mode) or `service` (takes no players) |
| Kept or fresh | A kept instance keeps its files and restarts in place. A fresh one starts from a new copy each time and is thrown away when it stops, so its component can run on demand |
| Registry | The panel's live list of components and their running instances, sent as the registry view to Velocity and the menu view to the lobby |
| Desired state | What the panel wants running on a machine. The agent compares it with what runs and fixes the difference |

## 3. The parts and what each owns

| Part | Runs as | Owns |
|---|---|---|
| Panel | one unit | desired state, settings, tokens, module files, the registry |
| Agent | one unit per machine, as root | the machine's instances, its download cache, its last desired state and views |
| Base | code inside each server | the server's link to its agent |
| Velocity plugin | part of the proxy instance | registering instances, routing players |
| Game database | MariaDB, its own unit, outside the panel | game data and the public plugins' data |

**Panel.** A JSON API for the agents, scripts and the web pages, a React app carried in the panel's program ([web/](../web/README.md)). Its data is in SQLite, with module files stored by SHA-256. It builds the registry in memory and never starts a process or carries a player.

**Agent.** It runs as root, because it creates units, and creates only sandboxed ones. It keeps a cache of downloads, shared read only by every instance, a folder and a log per instance, and the last desired state and views, from which it starts its instances after a restart before the panel answers. For each start it fetches what is missing, third party files straight from their vendor, checks each against its SHA-256, writes the module's files with the settings filled in, and starts the server. A stop first drains the server's players, then sends SIGTERM, and SIGKILL after 5 minutes, since a server killed while it saves can lose its world. A kept instance that crashes starts again after 1 s, doubling up to 5 minutes; a fresh one stays crashed, and the panel replaces it. Changes apply at the next start, except live settings, which reach a running server's base at once.

**Base.** It hands the server's plugins their settings live, reports status, drains players to the lobby before a stop, says when a round is done, and runs console lines from the panel, all through the [local API](local-api.md). Each module's own plugin compiles it in: a Java library on Paper, Purpur and Velocity, and a Rust crate on Pumpkin ([base/](../base/README.md)).

**Velocity plugin.** The base plus routing. It registers each component's name as a server, adds and removes instances from the registry view, and sends each player to the fullest instance with room (modes) or the emptiest (lobbies). The server name `lobby` stands for every lobby, since the bases send their players there before a stop. It holds players while a mode starts, provides `/lobby`, fails over to the lobby, and reports failed connections and refused logins.

## 4. The data model

| Table | One row is | Main fields |
|---|---|---|
| machines | a machine and its agent | name, token hash, port range, the facts its agent last reported |
| modules | one imported module version | name, version, role, platform, kept or fresh, downloads, start line, settings with defaults, files by SHA-256 |
| components | the admin's use of a module | name, module version, memory, CPU weight, allowed machines, instance count, how many stay ready, setting values, closed, removed |
| instances | one instance | name, component, machine, port, desired state (running, stopped or deleted), restart counter, `gen` |
| global settings | a value the whole network shares | the network's JDK, the game database's address, the admin token's hash |

`gen` rises with every change to an instance, and the agent reports the `gen` an instance started with, so a lower one means a restart would apply a change. The restart counter makes a repeated restart harmless. What runs, metrics, notices, the registry and each agent's queue live only in memory, rebuilt from reports after a restart.

## 5. Communication

### 5.1 Agent and panel

The agent's GET fetches what waits for it: its desired state if it changed, the views its servers read if they changed, and one time commands (console lines, kill, log watching). When nothing waits, the panel holds the request for up to 25 s, under the 60 s that nginx allows, then answers empty, and the agent asks again at once. Reports go up as POST requests: in full when the agent starts, then on each change at most once a second, and every 10 s with metrics, with the bases' statuses and events.

- **Nothing happens twice.** Start, stop and restart are fields of each instance, so a machine that was away catches up with its next answer. A lost answer shows up as an older `gen` in the next report, and the panel sends the desired state again.
- **The queue stays small.** A newer desired state or view replaces the one waiting, and commands expire after 10 s, so a returning machine never runs stale console lines.
- **Silence** for 30 s marks a machine offline, and a notice follows after 60 s. Retries wait a random time that grows from 1 s up to 60 s, so agents never return all at once.
- **Log lines** flow only while a console page is open: while it asks, the panel sends the agent the command `log` every 10 s, and the agent sends the instance's log lines for 30 s, first its last 50, then new ones as they come. The panel keeps the newest 500 lines of each instance in memory.

### 5.2 Instances and their agent

Each instance talks only to the agent on its machine, over HTTP on 127.0.0.1, in the same shape: its base holds a GET open to hear what to do, and posts its status and events. The agent passes each instance the API's address and a token of its own at every start, and reports a base that stays silent for 30 s as not responding. [The local API](local-api.md) describes it in full.

### 5.3 The registry, Velocity and the lobby

The panel makes two views from what should run, what runs and the machines' addresses: the registry view, with every component that takes players and its running instances' addresses, for Velocity, and the menu view, with each mode's label, icon, state and players, for the lobby. A closed or removed component is in neither ([closing and removing](#9-modes-on-demand)). The panel makes them once after each change, for every machine whose servers read them. Agents keep the views on disk, so Velocity has its view before it opens its port, also during a panel outage. The panel decides what runs; Velocity decides where each player goes.

**Addresses.** The panel picks one address for each machine, where Velocity dials its servers that take players: 127.0.0.1 on Velocity's own machine; else the fixed address the proxy's setting `backend-addresses` gives it; else the first address its agent reported inside the proxy's setting `backend-network`; else none, and its servers stay out of the views, with a notice. Those servers listen only on that address, or on every interface when it is a host name, so only Velocity reaches them. Their ports come from the machine's range, 30066 to 30999 by default, and need only be unique there.

### 5.4 When a part fails

| What fails | Keeps working | Stops | What happens next |
|---|---|---|---|
| Panel | every server: joining, playing, switching, failover | new instances, changes, console, pages | agents come back within seconds and everything is sent again |
| Agent, systemd mode | its instances, which are separate units | that machine's reports | systemd restarts the agent, which adopts its units |
| Instance crash or hang | everything else | that instance | a crash or "not responding"; kept instances restart, fresh ones are replaced |
| Velocity restart | other instances | its players are disconnected | its view comes from the agent before its port opens |
| Game database down | the panel and running games | every login, which waits on LuckPerms and LibertyBans | servers list it as a problem until it is back |

Notices show while a problem lasts: a silent machine, an agent over plain HTTP from a public address, a machine without an address, an instance that crashed in the last 10 minutes, could not start or stopped responding, and the failed connections and refused logins that bases report. Losing contact never removes or moves anything: only an observed stop takes an instance out of the registry, and deleting a kept instance keeps its folder, so the platform never deletes a world.

## 6. Data paths

Control data goes from each instance through its agent to the panel. Game data goes straight from the plugins to the game database, never through the panel, and public plugins such as LuckPerms and LibertyBans connect with database settings filled in through placeholders. Pumpkin plugins have no database driver.

## 7. Isolation and resources

- **Units.** The agent starts each instance as the transient unit `chunkfleet-<instance>.service` with `systemd-run`. After a reboot, which ends such units, it starts the kept instances again from its saved desired state.
- **Separation.** Each instance runs as a user of its own (`DynamicUser=`) with its folder as its only writable one. It cannot see other processes, has no privileges to gain, and may listen only on its own port. Its environment, with its token, is in a file only root can read. [internal/agent/unit.go](../internal/agent/unit.go) holds every unit setting.
- **Memory.** One number per component, the unit's hard limit, without swap. A Java server's heap is that number minus its module's Java overhead, which holds the JVM's own memory and the cache of the files it runs from, since the limit counts both.
- **CPU.** Weights rather than caps, because a cap below a server's bursts freezes its ticks: Velocity and the lobby get ten times a game's weight. When the machine runs out of memory, the kernel kills games before Velocity, the lobby or MariaDB.
- **The panel and the agent** run as root from the units that [scripts/install.sh](../scripts/install.sh) writes.

**Plain mode.** An agent that is not root on a machine booted with systemd runs instances as its own child processes, as its own user, without limits or sandboxing, and they stop when it stops. It serves development and machines without systemd.

## 8. Security

| Token | Made by | Kept | Allows |
|---|---|---|---|
| Admin | the panel, shown once | as a hash in the panel; in the browser, in a cookie page scripts cannot read | everything |
| Machine | the panel when the admin adds a machine, shown once | in the agent's settings file, and as a hash in the panel | that machine's instances, settings and views |
| Instance | the agent at each start of the instance | in the instance's environment | its own settings and view, on 127.0.0.1 only |

- Tokens are random UUIDs. Removing a machine revokes its token, and its agent stops its instances and keeps their files.
- TLS in front of the panel is the admin's choice. The panel warns, never blocks, when an agent's plain HTTP crosses a public address, since the machine token, and with it the network's secrets, could be read on the way.
- Secret settings are shown masked and sent only to the machines that run the component.
- The agent never runs a command from the panel as root: console lines go to the server's base. As root it writes into folders that servers own, so every write goes through Go's `os.Root`, which never leaves the folder or follows a link a server planted. Whoever holds the admin token can run code in every instance, so that is the token to guard.

## 9. Modes on demand

A component whose module is fresh runs on demand: the panel starts and deletes its instances as players come and go, up to its `instances`, 1 by default, with `ready` of them waiting for players, 1 by default, so its players need not wait while one starts. A `ready` of 0 holds no idle instance, and a player who picks the mode then waits for one.

- Once a ready instance takes a player, the panel starts another, within the most.
- While the mode may start another instance and none takes players, its state in the views is `open`. A player who picks it waits in Velocity, which posts a `demand` event every 5 s while players wait, and the panel starts an instance for them. A demand counts for 15 s, and only when it came after the mode last had a spare, so a late report never starts a second instance.
- Once the mode runs its most and none takes players, its state is `full`.
- An instance whose base reports the phase `done`, or that crashed, is deleted, and one beyond the ready count that has had no players for a minute too.

**Closing and removing.** A closed mode is out of the registry and menu views, so the lobby's menu drops it and Velocity sends no one there, while players on its instances stay until they leave or the instance ends. On demand, it keeps only the instances where a round runs, those with players that take no new ones, until their round is done, and deletes the rest, moving any waiting players to the lobby; a kept mode's instances keep running. Opening it brings it back. A removed component's instances are deleted at once, their players moved to the lobby first, and the component goes once its agents report them gone. Its instances' numbers carry on should a component of the same name come back.

**Placement.** Every new instance, kept or on demand, goes to the allowed machine with the most free memory, by its agent's last report and the instances placed since, so several made at once spread out.

## 10. Moving an instance

A kept instance moves to another machine with its folder, which passes through the panel, since machines never talk to each other. The instance stops, its players first moved to the lobby, and its agent uploads the folder as a tar archive. The panel gives the instance its new machine and a port there, and the new machine's agent, the only one that may fetch the archive, since it holds the server's secrets, unpacks it before the instance's first start there. The old folder stays on the old machine until the admin removes it, and naming the machine the instance is on calls off a move that waits.
