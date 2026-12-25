# Decisions where the design is silent

The design (`DESIGN.md`) asks that every choice it leaves open is made simply and written down. This is that list. It grows as the work goes on.

## The repository

| Choice | Decision |
|---|---|
| Layout | `crates/` holds the Rust workspace: `messages`, `agent`, `core` (package `core-server`, binary `core`, since a crate may not be called `core`) and `lobby`. `bridge/` is the Java project, `web/` the panel's pages, `scripts/` the build and install scripts, `tools/` test tools, `examples/messages/` one example of every message. |
| The name | The file `NAME` holds `chunkfleet`. Rust reads it at build time (`messages::NAME`), and every folder, service, user, the panel's title and the menu channel derive from it. Internal names (crates, the Java package `bridge`, the plugin id `bridge`, the `BRIDGE_*` variables) do not contain it, so a rename is one edit of `NAME` and a rebuild. |
| Lobby plugin in the workspace | It builds only for `wasm32-wasip2`, so it is left out of `default-members`; a plain `cargo build` or `cargo test` skips it. |
| TLS | rustls with ring, not aws-lc-rs, which needs cmake and a C toolchain and would complicate the static builds. The agent installs ring as rustls's provider. |
| Static builds | `cargo zigbuild` for `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`. The agent is a single static file of about 3.5 MB. |
| Bridge build | Maven (it is installed; Gradle is not), Java release 25, Velocity API 4.4.1 and Gson as provided dependencies, so the jar bundles nothing. |
| Form of the code | Rust is formatted by rustfmt and the panel's pages by Prettier, both with lines of at most 120, like the comments. clippy runs with every warning as an error. `rust-toolchain.toml` names the Rust everything is built with, so GitHub and a developer's machine agree. |
| Checks before a build | GitHub runs the formatters' checks, clippy, every Rust test and shellcheck before it builds; the bridge's tests and the pages' checks run while they are built. A push that fails publishes nothing. |
| A test with a database | `crates/core/tests/api.rs` starts the core against a real PostgreSQL and walks through the panel's API and the agents' link, from the first sign in to the last removal. It runs where `TEST_DATABASE` names a database, as on GitHub, and is skipped elsewhere. No server program is fetched in it. |
| Rules that two parts check | The reading of placeholders and the two rules for file names lie in the messages crate, since the core checks them at upload and the agent again before it writes. |
| For whoever works on it | `CLAUDE.md` at the top holds where things are, the checks to run and the rules of the code. |

## Publishing

| Choice | Decision |
|---|---|
| One repository for the program | Every part of Chunkfleet lives here, each in its own folder. They share message formats, the name and one build, and the core carries the agent and the bridge inside, so two repositories would have to be released in step. |
| Another for the modules | [chunkfleet-modules](https://github.com/FF0E/chunkfleet-modules), one folder per module. Its two branches keep the official files and our changes apart, and its zips are published a minute after a push, without a build of the program. Modules that only one network needs can live anywhere, private repositories included, because the panel takes any module as an upload or a link. |
| Releases | Every push to `main` builds everything and replaces the release `test`. A version such as `v1.0.0` is published by hand from the Actions page and stays. |
| Test builds | Compiled without link time optimization, which takes well under half the time once the libraries are cached. |
| The install script | Part of each release. It downloads the core from the release it came from. A release has no checksum file any more: it would come over the same HTTPS connection as the program, and `curl` already fails on a download that breaks off. |
| Updating | The install script again. It also updates the agent when the core's machine is a node. On other nodes, the core's `/install-agent.sh` without a token updates the agent. |
| Build names | Every program knows its build, such as `v1.0.0` or `test-1a2b3c4`. The Nodes page shows the build of each agent, and `core version` and `agent version` print it. |
| No runner on a server | This repository is public, so no server runs GitHub's own runner: GitHub advises against that, since a stranger's pull request could run code there. Servers fetch builds, and nothing is pushed to them. |
| The first version | It is uninstalled with its own script before the new one is installed. The install scripts looked for it until 25 December 2026; the README says it now. |
| No licence | None was chosen, so none is stated. Others may read the code but not reuse it. |

## Names and versions

| Choice | Decision |
|---|---|
| One name | What Chunkfleet runs is a module, in the code, the database, the addresses, the messages and the documents (the owner's decision, 22 December 2026). Before, it was also called a game mode or a package. Its description is `module.toml`. |
| No translation between versions | Every part speaks the newest form of every message and file, and nothing reads an older one. This follows from the owner's rule to always run the newest versions, and was decided in the review of 24 December 2026. After an update, the panel says what must restart. The names from before 22 December 2026 are therefore gone everywhere: a Velocity or a lobby that still ran a program from before that day had to be restarted after the update of 24 December. |
| Nothing for later | Code, routes and database columns that only a later stage can use are not built ahead. The modules a node accepts and the closing of a module were taken out again on 24 December 2026: they belong to the scheduler of stage two. Fields of messages that the design names for stage two stay, since changing a message later is the costly part. |
| Always the newest versions | The network moves to the newest Minecraft version, server programs and plugins as soon as it can (the owner's decision, 22 December 2026). Paper decides when that is, with its first stable build. Folia, which is only for testing, does not hold the network back. On that day Minecraft 26.4 was not possible yet: Paper had only alpha builds for it. |

## The agent

| Choice | Decision |
|---|---|
| Store layout | `store/files/<sha256>` for plain files and programs, `store/unpacked/<sha256>/` for archives, which are unpacked once and then read in place. The archive itself is removed after unpacking. |
| Kinds of store file | `file`, `program` (gets mode 755), `zip` (modules) and `tar_gz` (Java, prepared Paper and Folia folders). The list states each file's kind. |
| Folder modes | `store` 755, `instances`, `persistent` and `trash` 711 (a server's user can enter its own folder there and list nothing), `agent` 711 (so that user can run the agent binary as the helper), `agent/env` 700. Every file the agent writes there is 600. An instance folder is owned by its server's user with mode 700. |
| Work as the server's user | The agent runs itself again as the server's own user (`agent helper`) with a job on standard input for every file operation inside an instance folder: copying, filling placeholders, the profile's edits, clearing a folder. Root creates the empty folder, hands the folder's files to the user before a start without following a link, renames the folder into the trash and removes the empty folder at the end. |
| One user for each server | `mc-` and the first eight characters of the server's ID, a system user with a group of the same name and the server's folder as its home, made with `useradd` and removed with `userdel`. A user for all servers together could not keep them apart: tried on 25 December 2026, a server inside systemd's fences still read another's folder and environment through `/proc`. A file with a second name (a hard link) is not handed over, since its other name may lie outside the folder. |
| systemd's fences | `ProtectSystem=strict` with `ReadWritePaths` for the folder, `PrivateTmp`, `ProtectProc=invisible`, `ProtectHome` and `NoNewPrivileges`. Velocity, the Pumpkin lobby and the worlds on Paper, Folia, Fabric and Pumpkin all start and run inside them. A server that ran before this keeps the old shared user until its next restart. |
| Environment files | `agent/env/<uuid>.env`, root only. systemd reads them as root when it starts the unit, so no server ever needs to read them. |
| Unit names | `mc-<uuid>.service`, as the design shows. The description carries the restart number the unit started with, so an agent that restarts adopts running units with it. |
| Ports | One table in `agent/state.json`. An instance takes its game port and, except Velocity, a management port, both from the node's range; extra ports also come from it. A fixed port from the module is used as it is and counts as taken. A persistent server keeps its ports while its folder exists. |
| Readiness | Listening exactly on its address and port, and answering a Minecraft status request there, which a server does only once it has loaded. The management protocol's `server/status` was the first choice, but every method fails on Folia. A server that listens elsewhere is stopped at once; one not ready within the module's start timeout is stopped and counts as a failed start. |
| Crash of a persistent server | systemd restarts it (`Restart=on-failure`). The agent reads the crash's result while the unit waits in `auto-restart` and reports it as the instance's last exit. If systemd gives up, or the server exits by itself, the agent starts it again after a wait that doubles from 1 second to 5 minutes; a run of 10 minutes forgets earlier crashes. |
| Placeholders the agent fills | `PORT`, `ADDRESS` (the game address), `INSTANCE_ID`, `MODULE`, `SLOTS` and `PORT_<NAME>` for each extra port. They win over values of the same name from the list. |
| Prepared Paper and Folia | The launcher is stored in the prepared folder as `launcher.jar`; instances start with `-DbundlerRepoDir=<folder> -jar <folder>/launcher.jar --nogui`. |
| Java flags | `-Xms` and `-Xmx` both set to the heap, then the flags from the list. |
| Java's memory beside the heap | `MALLOC_ARENA_MAX=2` for every Java server. Paper with a heap of 1.5 GB and two players used 443 MB beside its heap without it and 399 MB with it. The reserve is therefore at least 640 MB from 2 GB of memory on, and 512 MB below. |
| Priority and core limit | `CPUWeight` and `CPUQuota`, set at every start and changed on a running server with `systemctl set-property --runtime` when the list changes. The quota's period is 20 ms: in a test with a busy server at its limit, the longest pause was 18 ms, against 58 ms with systemd's 100 ms. |
| When a restart is due | The agent keeps a fingerprint of what each server last started with, leaving out what reaches it while it runs, and reports `stale` when the list says something else. The fingerprint is made of the values alone, each field named in the code, so that renaming a field can never ask for a restart and a new field cannot be forgotten. It also keeps the player limit the server started with, which counts until the restart. |
| A world's tick rate | The agent reports `ticks` for each server whose management interface answers from the world's thread: Paper, Fabric, Forge and NeoForge. Tried on 25 December 2026: with Paper's or Fabric's main thread held, the answer waited exactly as long; Pumpkin answered at once with its ticker held, and Folia answers nothing. The watch keeps one connection open for each server, in a thread of its own, because Paper writes two lines into its log for every new connection. It asks twice in a row every second and reports the average of ten seconds. With ten players who explored, it showed 9 to 20 where the players themselves counted 10 to 20 in their worst seconds: right about how the world does, and a little low while it stumbles. A server that does not run has no value, and not a number such as -1, so that nothing can take it for a rate; the panel says "Not running". The core calls a world slow below 15 and frozen below 1, in one place (`notices::pace`), for the badge and the notice alike. |
| Answers to the core | What the core asks for with one call, such as the end of a log, goes back with a call right after it and not two seconds later. |
| A new version while a server runs | As long as the core still waits for something the new version needs, the list names the server under `hold`, and the agent goes on with what the last list said about it. Then the agent fetches the files at once, and a restart waits until all of them are there. The files the server started with stay until it restarts. |
| Log lines | The journal's machine and program names are left out, since they are the same on every line. systemd's own lines keep their time. |
| Velocity's address | Velocity binds to `0.0.0.0`, since it is the one public entry point. Every other server binds to the node's game address. |
| Trash | `trash/<unix time>-<p or d>-<uuid>`. Persistent servers stay a week, disposable instances a day. The agent looks once a minute, while the core answers, and removes one entry whose time is up: its files as the user that owns them, then the folder, then the user. Until 25 December 2026 the trash folder had mode 700, so the helper could not enter it and nothing was ever removed. |
| Saving its state | Only when something has changed, since each write waits for the disk. |
| Starting without the core | After it starts, the agent waits 15 seconds for the core before it uses the saved list. |

## The bridge

| Choice | Decision |
|---|---|
| Environment | `BRIDGE_CORE_URL`, `BRIDGE_TOKEN`, `BRIDGE_INSTANCE`, `BRIDGE_MODULE`, `BRIDGE_SLOTS`, `BRIDGE_NETWORK`. The WebSocket address is the core URL with `ws` or `wss` and `/api/bridge`. |
| Saved registry | `plugins/bridge/registry.json`, written on every change and loaded in `ProxyInitializeEvent`, before Velocity opens its port. |
| Lobby choice | The emptiest ready lobby instance, so lobbies share the load (as in the earlier project). Every other module takes the fullest. |
| Link version | 3. It was 1 until Velocity reported who is online and not only how many, and 2 until modules had one name. Each side ignores a message it does not know, so an older bridge keeps routing players until Velocity restarts, and a notice says that it should. |
| Who is online | The full list, on connect and then at most once a second after a change. |
| Moves from the panel | A request without Velocity's usual messages, so a refusal comes back with its reason instead of sending the player to another instance. The core waits up to 35 seconds, since Velocity gives a server 30. |
| Counting players | Velocity's own count, plus players the bridge has sent in the last 15 seconds who have not arrived. |
| Direct connects | A connect to an instance's UUID is allowed only within 15 seconds after the bridge itself sent that player there. `/lobby` has the alias `/hub`. |
| Menu updates | The menu's list goes to a player when they reach a lobby, to everyone in a lobby when the registry changes, and every five seconds. Plugin messages on the menu channel from clients are swallowed. |
| What players are told | A player who cannot be sent to a module hears whether it is full or not running, under the name the menu shows. The lobby's compass is named "Servers (right click)", and the menu says "3 playing", "Full, 3 playing" or "Not running right now". |

## The core

| Choice | Decision |
|---|---|
| Configuration | `/etc/<name>/core.toml`, readable by the core's own user only: `listen` (default `127.0.0.1:8740`), `data` (default `/var/lib/<name>`) and `database`, the panel database's address. Everything else lives in the database and on the Settings page. |
| Admin password | As in the earlier project: a random UUID made by `core init` and shown once, stored as a SHA-256 only. `core reset-password` makes a new one and signs every browser out. Scripts may send it as `Authorization: Bearer`. |
| Session | The password itself in an HttpOnly, SameSite=Lax cookie (Secure behind Cloudflare), checked at every request. Writes are refused when the browser says another site sent them (`Sec-Fetch-Site`, else `Origin` against `Host`). |
| Settings | The Settings page holds the address for machines, the forwarding secret and "network values": placeholders every module can use. The install script names the values that tell LuckPerms where its database is (`PG_HOST`, `PG_PORT`, `LUCKPERMS_DB`, `LUCKPERMS_DB_USER` and `LUCKPERMS_DB_PASSWORD`), and `core init` stores whatever it is given with `--value` and `--secret`, so the core knows no plugin by name. A module's own settings win over network values; the agent's values win over both. |
| A module's settings | One description of a field (`fields.rs`) serves settings and the inputs of controls, and the panel draws its forms from it. The standard settings are a list in `settings.rs`: `memory`, `cpus`, `cpu_weight`, `slots`, `menu`, `label`, `icon`, `order` and `start_timeout`. The owner's values lie with the module, under these names or the placeholders' names, and replace the values in `module.toml` wherever the module is used. |
| Controls | A list per instance (`controls.rs`), run through one route that checks the inputs against the same description. |
| Names on an allowlist | The core looks up the account behind a name at Mojang. A server behind Velocity asks nobody and would put a made up ID on its list for a name it has not seen. |
| Agents of another build | A notice and the node's card name every node whose agent is not of the core's build, with the command that updates it, from the address that agent already uses. An agent with another link version gets no list, and its servers stay as they are, but its reports count, so the panel and Velocity keep knowing them. |
| The install scripts | Short, with the system's own tools, and each command shows its own output and its own error. The core's script takes no options. Taken out on 25 December 2026: the options for the two public names and the tunnel's token (Cloudflare's connector is installed with the command Cloudflare's dashboard shows, and the address for machines is set in the panel), the options for a hosted database (the owner writes `core.toml` first, and the script then leaves PostgreSQL alone), the change of PostgreSQL's connection limit, the unused database `network`, the check of a checksum, the look for the first version, the checks for root, systemd and the processor (the commands that need them say so), and the loop that waited for the core. A first try that broke off after the databases were made is not repaired by the script: PostgreSQL says that they exist. |
| Ready for systemd | The core's unit is of the type `notify`, and the core tells systemd when it listens. `systemctl restart` therefore returns when the core answers, or says why it does not, and no script has to wait and ask. |
| The panel's own address | It was a setting that nothing read, and it is gone. One public name is enough: the node's install command takes the address the panel was opened with when no address for machines is set. |
| A lobby by itself | A module may say `lobby = true`. It becomes the lobby when it is added while the network has none. The choice of the lobby moved from the Settings page to each module's own page. |
| An address that means the machine itself | A value for all modules such as `PG_HOST = 127.0.0.1` is right only on one machine. When a server whose files use such a value runs on a node elsewhere, a notice names the server, the node and the value. A node is elsewhere when its agent calls the core on an address that is not a local one and its machine has another name than the core's. Which values a module's files use is read from its zip in the store, once for each version. |
| Whose report a problem is | The core keeps who reported a server as unreachable. A bridge that says hello again starts without the reports of its earlier run and names the ones it still has. Before, a Velocity that had been restarted could leave a report behind that nobody took back. |
| Unreachable after a change of address | Velocity looks for a server at its node's new game address at once, and the server listens there only after a restart. The notice then says that a restart is what is missing, not a firewall. |
| How the parts connect | The Settings page works this list out from what the panel already knows about nodes, modules and settings. It calls an address local when it is the machine's own, private when it lies in a private range, and takes any other for a public name, which leads through Cloudflare. |
| A node on the core's own machine | The agent's install script finds the core's configuration on the machine and enrolls over the core's local address. A node that enrolls that way keeps the address, so one machine never depends on the public one, and nothing has to be set by hand. |
| A node's memory budget | Worked out when its agent first calls: all the machine has but 1 GB, and at least half of it. The owner can change it. |
| The only node | With one node there is nothing to choose: a new module takes it, and so does a module that is switched on without a node. |
| Reading modules | `inventory.rs` asks the database for the modules with their active versions, once, for every part of the core that needs them. |
| A run's end is kept once | The agent reports a server's last end with every call. The core writes it into the history when it is news, and the database refuses a second copy, since after a restart of the core every old end looks like news. |
| Where a notice leads | To the page of the server, the module or the node it is about. A command to run on a machine stands beside its notice, ready to copy. |
| Notices that would mislead | Velocity cannot reach a server that still starts or is switched off, and its report says so. The notice appears only for a server whose agent says it runs, or whose node has gone silent. A low disk on a node is a notice, and so is a game address on loopback on another node than Velocity's. |
| A server that is off | Its page stays: the core answers from the module's node, the agent reads the journal of a stopped server too, and the page offers Switch on. |
| What can be done with a server | The core offers the controls that fit how the server does: Switch on while it is off, Restart and Switch off while it starts or has failed, and everything once it runs. The route refuses anything else. A control may answer with a text, as the one that shows the allowlist does. |
| Versions | A version that is not active can be removed, and its zip leaves the store with the next cleanup. A module that came from an address can ask that address again: a zip that differs becomes a new version, and the owner makes it active. |
| Settings in their module's order | The panel's form has a module's own settings in the order `module.toml` has them. |
| Placeholder check at upload | Every placeholder in a module's files with placeholders must be a setting of the module or of a layer it names, a network value, or one the agent fills. Otherwise the upload is refused and names the placeholder. |
| Layers | `layer = true` in `module.toml`. A layer may have `render`, `managed`, `files` and `settings`; an instance gets the union of its layers' and its module's. A layer must be uploaded before the modules that name it. |
| Version of a list | A fingerprint of the list's content, so the core tracks no changes: the agent receives the list whenever its fingerprint differs from the one it holds. |
| Pinning | At its first activation a version of a module is pinned to one exact build, the one its `build` names or the newest: Paper, Folia and Velocity to PaperMC's newest stable build with its minimum Java and recommended flags; Fabric to the newest stable loader and installer, whose jar the core fingerprints; Pumpkin to a release tag. Java is fetched per architecture as the newest Adoptium runtime of that feature version, once. |
| Preparing | The core runs the Paper or Folia launcher with `-Dpaperclip.patchonly=true` using its own copy of Java, and stores the folder as a gzip tar. |
| Trust for downloads | The core uses the system's certificate store, so an owner's own authorities work; the agent, a static program, carries Mozilla's list. |
| Java from two places | Adoptium's service says which Java is the newest and what its fingerprint is. When it does not answer, the core takes the same file and its checksum from Adoptium's releases on GitHub, whose address for "latest" names the newest release. On 24 December 2026 that service was offline for hours, and a first install would have waited for it. |
| Bridge tokens | Created when a persistent server first switches on, kept in the panel database (like the other secrets there) so lists can carry them, and withdrawn when the server is removed. |
| Changing a persistent server's node | Only while it is switched off. The old folder stays on the old node; the new node starts a fresh world under a new UUID, since moving worlds is left out. |
| Removing a node | Its servers end with it: the history says so, their bridges' tokens stop working, and their modules are switched off. The folders stay on the machine. A module that is switched on again starts a fresh world under a new UUID on the node it gets, as after any change of node. |
| Velocity in the registry | Velocity's own module and instance are not in the registry: they are not servers to send players to. |
| Questions to the database | An agent's call asks each question once for all servers, over one connection, since the database may be on another machine. |
| Cleaning up the store | At least once a minute, and only when nothing an active version needs is missing. The zips of all versions, and the files they name by address, stay as long as their module exists. Server programs and Java stay for the active versions. The rest goes, except files younger than an hour, since an upload is in the store a moment before its version is known. |
| Settling | The registry says "settled" 15 seconds after the core starts; until then bridges remove nothing they know. A live instance becomes unknown after 20 seconds without news. |
| Velocity as the witness | An instance leaves the live list when its agent reports it ended, when its bridge says goodbye, or when it is unknown (its node said nothing for 20 seconds) and Velocity reports it cannot reach it, as when a node dies. Removing a node in the panel drops its instances at once. |
| Memory budget | Persistent servers run where the owner puts them; a notice says when a node's switched on servers need more memory than its budget. Placement by budget belongs to the scheduler of stage two. |
| Install paths | The core: `/opt/<name>/core/core`, configuration `/etc/<name>/core.toml`, data `/var/lib/<name>`, service `<name>-core`, user `<name>`. A node: `/opt/<name>/`, service `<name>-agent`. The core's machine may be a node as well. |
| Firewall rule | Not built. Section 10 says the agent can add one firewall rule for instance ports on public addresses when the owner switches it on, but its list of built in protections leaves that rule out and stage one does not name it, so the network between machines stays the owner's job. |

## Modules

| Choice | Decision |
|---|---|
| Official values | A module keeps the official value of everything that needs no change. The first modules changed more, such as `kick-existing-players` in Velocity or the Nether and the End in the lobby. One of those changes was a mistake: with LuckPerms' `auto-op: true`, a player whom the panel had made an operator lost it again. |
| Usage statistics | Off in Velocity, the lobby, Paper and Folia (the owner's decision, 22 December 2026). Their files are managed, so this reaches servers that already exist. The SMP on Pumpkin still sends them, because its settings file is made on the server. |
| Jars in Git | Plugins and mods lie in their module's folder as jars. The `[[files]]` entries, which let the core download a file, remain for files that are too large or may not be passed on. |
| Pumpkin versions | Pumpkin's download page finds builds through GitHub's release API. A module that names the build, as ours do, is downloaded directly and works without the API. |
| The allowlist | Minecraft 26.3 turns the allowlist on by default, so every SMP states `white-list` in its `server.properties`, from its setting. |
| Settings of the SMPs | Difficulty, allowlist, view and simulation distance and the seed, on Paper, Folia and Fabric. Their `server.properties` is therefore filled in at every start, and the panel is the place to change it. The SMP on Pumpkin has only the standard settings: Pumpkin keeps the world's seed in `pumpkin.toml`, so filling that file in again would break an existing world, and a copy in the module would give every world the same seed. |
| LuckPerms on Fabric | Left out of the first content: LuckPerms has a Fabric build for 26.3 (5.5.85), but its configuration differs from the Bukkit one, so it would need a second layer. The design asks for one LuckPerms layer for the servers that can run it; Paper and Folia share it. |
| Folia | A test module only (the owner's decision, 21 December 2026). Saving, the allowlist and operators are not among its controls, because its management protocol fails, and RCON is not added for it. Moving, messaging and kicking players work, since Velocity does that. This can change if a Folia server is ever maintained for real. |
| Managed paths | The jars in `plugins/` or `mods/`, by pattern, so a jar put on a server by hand is gone after its next start: plugins belong in the module. Folders in `plugins/` stay, such as `plugins/bridge/` with Velocity's saved registry. LuckPerms' configuration is refreshed at every start as a file with placeholders. The lobby manages `pumpkin.toml` and its plugin. |
| Memory of the lobby | 1 GB, and nothing is done about Pumpkin's leak (the owner's decision, 22 December 2026). Pumpkin 0.2.2 keeps about 1 MB for every visit, so this lobby is killed after some 930 visits and is back after about twelve seconds. More memory makes that rarer. Pumpkin's versions for Minecraft 26.4 have it corrected. |
| Memory of the SMPs | 3 GB for 20 players on Paper. Folia and Fabric are for trying out and take 10 players with 1536 MB. `ANALYSIS.md` has the tests behind this. The owner raises both in the panel. |
