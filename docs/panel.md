# The panel

The panel (`chunkfleet`) holds what should run on every machine and every setting, serves the pages and the API, and makes the views for Velocity and the lobby. It never starts a process or carries a player ([architecture, section 3](architecture.md#3-the-parts-and-what-each-owns)).

## The bootstrap file and the tokens

The bootstrap file holds only what the panel needs before it can read its database: `listen`, the address and port, such as `127.0.0.1:8080`, or `:8080` for every address; `database`, `sqlite:` and a file name; and `files`, the folder for blueprint files. Relative names are taken relative to the file. `chunkfleet serve -config <file>` writes a missing file with the defaults: `:8080`, and `chunkfleet.db` and `files` next to the file.

The admin token opens the admin API and the pages. The first start prints it once, and `chunkfleet reset-admin-token -config <file>` prints a new one, after which the old one stops working at once. Under systemd the panel's output goes to the journal, so the [install guide](install.md#2-start-the-panel) makes the token with `reset-admin-token` before the first start, and the panel then prints none. A machine token, shown once when the admin adds the machine, lets that machine's agent use the agent API. Both are random UUIDs, which the panel keeps only as hashes, and every request carries its token as `Authorization: Bearer <token>`, or from a browser in the [login cookie](#web-pages), never in the address.

## Web pages

The panel serves its pages beside the API as a web app, a React single page app ([web/](../web/README.md)) inside the panel's program with its font, so the pages need nothing from the internet. The app uses only the admin API, so the pages follow the API's rules. It follows the browser's light or dark setting unless the admin picks one, and fits a phone.

| Page | What it shows and does |
|---|---|
| Log in | Takes the admin token |
| Instances | Every instance with its wanted state, the state its agent reports, CPU, memory, a failed start's error and the last crash with its log lines, and buttons to start, stop and restart it, and to move a kept one to the machine the admin picks; all but a start ask first. For a server with a base also its players, whether it is ready and joinable, its phase and its problems, and "not responding" once its base has been silent for 30 s. The table updates every two seconds. A running instance whose settings, memory or blueprint changed since it started is marked, since a restart applies the change; a change of live settings alone is not |
| Console | One instance's output while the page is open, and a field for a console line, as [below](#the-console) |
| Components | The components and a form that creates one. Each component's own page has a settings form built from its blueprint, with its memory and blueprint version, and for a [mode on demand](#modes-on-demand) how many instances are ready and the most |
| Blueprints | The imported blueprint versions and an upload form for a zip |
| Machines | Each machine with its state, facts and metrics, the [address](blueprints.md#addresses) where Velocity dials its servers, a form that adds one and shows its token once, and a button that removes one after asking |
| Settings | The network's settings: the JDK and the game database's address |

- **Login.** The login page sends the admin token to `POST /v1/session`, and the panel keeps it in a cookie that page scripts cannot read (HttpOnly) and that other sites' requests do not carry (SameSite=Lax), so the app never holds it. The panel checks the cookie at every request, as it checks the header, and an answer of 401 sends the app to its login page. The panel keeps no accounts and no sessions: a new admin token logs every browser out within 2 s, and Log out clears the cookie, which otherwise lasts until the browser closes. Whoever copies the cookie holds the admin token. Behind TLS, which the panel sees itself or learns from a proxy's `X-Forwarded-Proto: https`, the cookie travels only over HTTPS; behind nginx, pass the scheme with `proxy_set_header X-Forwarded-Proto $scheme;`. The cookie opens the admin API too, as the header does.
- **No GET request changes anything**, and the panel refuses a write that carries the cookie, or a login, when another origin's page sent it, which SameSite still lets through from another port of the same host.
- **Settings forms.** Each field shows the component's own value, and in grey the value it inherits without one, the network's or the blueprint's default, so an empty field means "inherit". A secret shows as the mask and keeps its value until a new one is typed. The form remembers the values it showed and sends only the fields that differ from them, so a save changes only what was edited. Forms check their fields before they send them, and every change reports how it went.
- **Notices** show at the top of every page until they clear, each with a link to the page with the details; the app asks for them every 2 s. The panel works them out afresh from what it holds, with no table and no email:
  - a machine silent for 60 s, or not heard from in the 60 s since the panel started;
  - a machine whose agent reaches the panel over plain HTTP from a public address, where its token, and with it the network's secrets, could be read on the way, until its requests come over TLS or from a private address. The panel warns and never refuses; a proxy in front of the panel that took a request over TLS says so with `X-Forwarded-Proto: https`, and the range `100.64.0.0/10` of Tailscale and similar networks counts as private;
  - a machine whose servers Velocity cannot reach, for want of an [address](blueprints.md#addresses);
  - an instance that crashed, while it stays down and for 10 minutes after the crash, so a crash notice does not always mean the server is down;
  - an instance that could not start, and a base that is not responding;
  - the problems a base's [events](local-api.md#events) tell: a server Velocity cannot connect to, or one that refused a login, until a `recovered` event or 10 minutes after the last such event. Velocity raises these only when a player's connection fails, so a server that is merely down shows only in its own state.

### The console

Log lines flow only while a console page is open ([architecture, section 5.1](architecture.md#51-agent-and-panel)). The page asks the panel for new lines every second. While it asks, the panel sends the instance's agent the one time command `log` every 10 s, and after each one the agent sends the instance's log lines to the panel for 30 s: first the log's last lines (at most 50, from its last 8 KB), then new lines about twice a second, so the page lags by up to about 1.5 s. When the page closes, the lines stop within 30 s. The panel keeps the newest 500 lines of each instance in memory only, and the page shows as many, without terminal colour codes, following new lines while the reader is at the end; everything stays in the instance's log file on its machine.

The field below the output sends a console line as the one time command `console`: the panel keeps it for 10 s until the agent takes it, and the agent hands it to the server's base with its next [watch](local-api.md#the-watch). The base runs it as a console command, and its output arrives with the log lines, after the agent's own line that names it. A server without the base takes no console lines: the agent drops the line after 10 s and says so in the log.

## Modes on demand

A component whose blueprint is fresh (`kept = false`) runs on demand: its instances come and go with the players, and the panel starts and deletes them by itself. Its `instances` is the most it runs at once, 1 unless the admin sets more, and `ready` is how many wait for players, 0 by default so nothing uses memory unasked. A kept component's `ready` stays 0. The component's page has both as fields.

- **Ready.** The panel keeps `ready` instances waiting for players, counting those still on their way. Once one takes a player, it starts another, within the most.
- **Players who wait.** While the mode may start another instance and none takes players, its state in both [views](local-api.md#the-views) is `open`. A player who picks it waits in Velocity, whose plugin posts a [`demand`](local-api.md#events) event; the panel starts one instance, and Velocity moves the player there as soon as it takes players. A demand counts for 15 s after Velocity's last one, which it repeats every 5 s while players wait, and it says 0 once none does. It counts only when it came after the mode last had a spare, so with Velocity and the mode on two machines, the report that an instance took the waiting players never starts another before Velocity's report that none waits arrives.
- **Full.** Once the mode runs its most and none of its instances takes players, its state is `full`: the lobby's menu shows it, and Velocity tells a player who picks it.
- **Done.** An instance whose base reports the phase `done` is deleted: the agent's [drain](local-api.md#the-drain) moves its players to the lobby, then the instance stops and its folder goes. So is an instance that crashed, since a fresh instance never starts again, also not after a restart of the agent or the machine. Another starts in its place when the ready count asks for one.
- **Idle extras.** An instance beyond the ready count that has had no players for a minute is deleted, the newest first.
- An instance the admin stops stays stopped and counts towards the most. A machine that goes silent changes nothing: its instances count as its agent last reported them.
- The panel looks at once when something changes, such as a report, a demand or a change of the component, and every 5 s, and logs each instance it starts or deletes, with the reason.

**Placement.** Every new instance, kept or on demand, goes to the allowed machine that takes new instances with the most free memory, by its agent's last report. Each new instance counts against its machine, so several made at once spread out. Machines that are not online come last, the one with the fewest instances first.

## Moving an instance

A kept instance, such as the SMP, moves to another machine with its folder: on the instances page with Move and the machine's name, or with `POST /v1/instances/<name>/move` and `{"machine":"games"}`. Machines never talk to each other, so the folder passes through the panel:

1. The instance stops where it is, its base first moving its players to the lobby, and shows as moving. Its agent sends its folder to the panel as a tar archive while it packs it: the folders and files with their modes and times, without symbolic links, which point into the agent's cache or wherever a server chose.
2. The panel keeps the archive in its file store, and gives the instance its new machine and the lowest free port there, or the port its component pins. A port taken there keeps the move waiting, with the reason on the instances page.
3. The new machine's agent fetches the archive, as the only machine that may, since the folder holds the server's secrets too, and unpacks it in place of the instance's folder before the instance's first start there; then it writes the blueprint's files as at every start. Once the instance runs there, the panel drops the archive.

- The folder stays on the old machine, as a deleted kept instance's does, until the admin removes it by hand. A folder the instance left on the new machine when it ran there before stays too, beside the one it brought, as `<name>.replaced-<time>`.
- A move waits while the old machine is away, and the instances page shows it under Wanted. Naming the machine the instance is on calls it off, and so does removing the machine it goes to. An instance that has not run since its last move moves again at once, with the folder the panel still keeps, even when its machine is gone.
- The instance keeps its name, settings and wanted state, and the registry dials it at its new machine's [address](blueprints.md#addresses). Fresh instances never move, since their component starts new ones where there is room, and a component's `machines` limit where its instances may go.

## API

Bodies are JSON unless noted. The agent's messages are defined in [internal/protocol](../internal/protocol/protocol.go).

| Request | Token | What it does |
|---|---|---|
| `POST /v1/session` | none | Checks the admin token in `{"token":"..."}` and keeps it in the [login cookie](#web-pages), or answers 401 |
| `DELETE /v1/session` | none | Clears the login cookie |
| `POST /v1/machines` | admin | Adds a machine (`name`, and `port_min` and `port_max` for its instances, 30066 to 30999 by default) and answers with its token |
| `GET /v1/machines` | admin | Lists the machines, whether each is online, the facts their agents reported, their latest metrics, and as `address` where Velocity dials their servers |
| `DELETE /v1/machines/<name>` | admin | Removes a machine with its instances, which revokes its token: its agent stops its servers and keeps their folders. A kept component's instance count drops by the instances it had there, so none starts elsewhere unasked; a mode on demand starts its instances elsewhere as players need them. Refused while a component's `machines` name the machine |
| `GET /v1/settings` | admin | Lists the global settings, with an empty value for each one not set |
| `PATCH /v1/settings` | admin | Sets the global settings given, such as `{"db-address":"127.0.0.1"}`; an empty value removes one |
| `POST /v1/files` | admin | Stores the request body, as it is, in the file store, and answers with its `sha256` and `size` |
| `POST /v1/blueprints` | admin | Imports a blueprint zip, as `chunkfleet pack` makes it: 201 when new, 200 when the panel has the same version with the same content, 409 when that version holds other content |
| `GET /v1/blueprints` | admin | Lists the blueprint versions |
| `POST /v1/components` | admin | Creates a component (`name`, `blueprint`, `version`, and optionally `memory`, `cpu_weight`, `machines`, `instances`, `ready`, `port` and `settings`) with its instances; a [mode on demand](#modes-on-demand) starts them as players need them |
| `GET /v1/components/<name>` | admin | One component, as in the list, with what its page shows: `on_demand` when its blueprint is fresh, its blueprint's `versions`, and `fields`, one per setting: its `label` and `help`, whether it is `secret`, `declared` by the blueprint and applied only at the next start (`restart`), its own `value`, and the value it has without one (`inherited`), the network's or the blueprint's default, secrets masked |
| `PATCH /v1/components/<name>` | admin | Changes the fields given. In `settings`, only the settings named change: an empty value or `null` clears one, and `********` keeps a secret as it is |
| `GET /v1/components` | admin | Lists the components, with secret settings masked |
| `GET /v1/notices` | admin | Lists the [notices](#web-pages) of the moment, each with its `text` and the `link` of the web app's page with the details |
| `GET /v1/instances` | admin | Lists the instances, with their desired state and what their agent reported: state, gen, start error, last crash, CPU, memory, and as `base` its base's last status; `kept` says its blueprint keeps its files, so it can move |
| `POST /v1/instances/<name>/start`, `/stop` or `/restart` | admin | Sets the instance's desired state |
| `GET /v1/instances/<name>/log?after=<n>` | admin | The instance's log lines after line n, as they came, with `next`, the number to send as `after` next time, and `reset` when they replace the lines shown, as after a new watch of its agent; without `after`, every line the panel keeps. Asking keeps the agent sending lines, as on [the console](#the-console) |
| `POST /v1/instances/<name>/commands` | admin | Queues a one time command: `{"op":"console","line":"..."}`, one line for the server's base, or `{"op":"kill"}` |
| `POST /v1/instances/<name>/move` | admin | Moves a kept instance to the machine `{"machine":"games"}` with its folder, and answers with the instance; the machine it is on calls off a move that waits |
| `GET /v1/agent/watch?gen=<n>&views=<version>` | machine | Answers at once with the machine's desired state if it is not gen n, with the [views](local-api.md#the-views) its servers read if they are not that version, and with waiting commands; otherwise waits up to 25 s and answers 204. The views carry their version, which the agent sends back; an agent that sends no `views` gets none |
| `POST /v1/agent/report` | machine | Takes the agent's complete report: the machine's facts and metrics, the state of each instance with its base's last status, and the bases' events since the last report |
| `GET /v1/agent/files/<sha256>` | machine | Sends a file from the file store; the folder of a moved instance only to the machine it moved to |
| `POST /v1/agent/log` | machine | Takes an instance's log lines for an open console page: `instance`, `lines`, and `first` on the first message of a watch |
| `POST /v1/agent/upload/<name>` | machine | Takes the folder of an instance that moves away from the machine, as a tar archive, and moves the instance |

## The panel's unit

On a machine with systemd the panel runs from [cmd/chunkfleet/chunkfleet.service](../cmd/chunkfleet/chunkfleet.service), as the [install guide](install.md) installs it: as root inside the sandbox of a server's unit (a read only system, hidden homes, devices and processes, no capabilities), and also with only IP and local sockets and the system calls ordinary services make. Its one writable folder is `/var/lib/chunkfleet`, which only root may enter, with the bootstrap file `chunkfleet.toml`, the database and the blueprint files. It restarts 5 s after it ends. Go keeps its memory below 100 MiB (`GOMEMLIMIT`) under a limit of 128 MB, `CPUWeight=10` gives it the least CPU of every part, and with `OOMScoreAdjust=500` it goes before Velocity, the lobby and MariaDB when the whole machine runs out of memory.
