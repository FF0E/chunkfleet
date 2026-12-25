# Chunkfleet's design

Written on 20 December 2026 and last revised on 24 December 2026. It folds in every decision made so far and is the document to build from.

## For whoever builds on this

Read this document in full before writing code. Stage one of section 12 is built. `DECISIONS.md` records every choice this design left open, and `OPEN-POINTS.md` what the tests showed, including where they changed small parts of this design. `TESTING.md` is the list of checks on a real machine.

Ground rules:

1. Section 1 and the section "Where the parts may run" are settled with the owner. Do not reopen them. If one of them turns out to be impossible, stop and tell the owner instead of working around it.
2. Build in the order of section 12, and finish stage one before starting stage two. Stage one is done when the checks listed in section 12 pass.
3. Section 13 lists what is deliberately left out. Do not build those things, and do not add anything else this document does not ask for.
4. Where this document is silent, choose the simplest thing that fits and write the choice down in the repository. That covers exact message fields, table columns, routes, file names, folders on the core's machine and port numbers. Do not ask the owner about such details.
5. The nine open points at the end of section 12 were tried while stage one was built. `OPEN-POINTS.md` has the results.
6. Tests that need a real account, the Cloudflare tunnel or a second machine are run by the owner on a real machine. Prepare them so that they are easy to run, and always say plainly what has been run and what has not.

The project's name is kept in one place, the file `NAME` at the top of the repository, so that it can be changed with a single edit.

The owner still has to provide three things for the tests on a real machine: a machine with a current Debian or Ubuntu, a Cloudflare account with a domain, and a Minecraft account.

## Where the parts may run

Every part may run on a different server, and those servers may have nothing in common but the public internet. The panel can be on one server, PostgreSQL can be a hosted service, Velocity can be on another server, and the game servers on others. Only Velocity and the game servers need a direct connection to each other, for player traffic.

One rule makes this work: every part dials out to a single address, the core's, and the core never has to reach anything. Agents and bridges use the core's public address behind Cloudflare. Nothing on a node has to accept a connection for management.

The owner accepts the price. While Cloudflare or the core cannot be reached, no new instance is created and no statistics are stored. Players stay connected, keep playing, and can still move between the servers that exist.

When everything runs on one machine, the node uses the loopback address for the core, and nothing depends on Cloudflare except the owner's browser.

## 1. Requirements and settled decisions

The goal is a medium to large Minecraft network with a lobby, SMP servers and later minigames, behind one Velocity proxy. Servers can run on Paper, Folia, Fabric, Forge, NeoForge or Pumpkin. Instances are created and removed automatically. Adding a machine means pasting one command, and adding a game means uploading one file. It must run on a single machine and spread to more machines without a redesign. It is for the owner's own network, and it has to stay simple enough to finish.

| Topic | Decision |
|---|---|
| Containers | None. Instances are plain processes started through systemd. |
| Control | One central core with a web panel. One agent on every node. |
| Languages | Rust for the core and the agent. Java for the bridge in Velocity and Paper. The Pumpkin lobby plugin is Rust as well. |
| Database | PostgreSQL only. MariaDB or Redis is added only on the day a specific third party plugin requires it, and then it serves that plugin alone. |
| Messaging between servers | No Redis. Every bridge keeps one WebSocket to the core. |
| Instance identity | A UUID, used everywhere. |
| Modules | Each kind of server is a module, an uploaded zip that acts as its blueprint. Server software and Java come from shared pools. |
| Isolation | One memory limit per instance. The agent runs as root. Every server runs as a Linux user of its own, inside systemd's fences, so that no server can read what belongs to another. |
| Cloudflare | In front of the core's public address, for the browser and for agents and bridges. Player traffic never goes through it. |
| Player traffic | A direct connection between Velocity and the game servers, provided by the owner. |
| Placement | Every part may run on a different public server. One machine for everything is the simplest case, not an assumption. |
| Panel users | The owner only. No accounts or roles. |
| Delivery | Everything is built before the network goes live. |
| First content | A vanilla SMP offered on four server programs: Paper, Folia, Fabric and Pumpkin. The lobby runs on Pumpkin. Minigames come second. |
| Minecraft version | One version for every server on the network, always the newest one possible. Today that is 26.3. |
| Operating system | Linux with systemd, on 64 bit x86 or ARM. A current Debian or Ubuntu is assumed. |

## 2. The parts

| Part | Written in | Runs on | Job |
|---|---|---|---|
| Core | Rust | Any server | Web panel, store, scheduler, link to the agents, link to the bridges, stored game data |
| Agent | Rust | Every node | Makes the node match what the core asks for: files, Java, instances |
| Bridge | Java | Velocity always. A game server only when it has something to report about a game. | Connects a server to the core, routes players inside Velocity, and offers a small interface to game code |
| PostgreSQL | | Anywhere, including a hosted service | Everything that must survive a restart |
| Velocity | | One node | The only public entry point for players |

The core is one program and one process. Inside, the panel side and the game side are separate parts with a narrow interface between them, so they can be split into two processes later if that is ever needed.

```
MANAGEMENT AND DATA (every arrow dials out to the core's address:
                     through Cloudflare, or loopback on the same machine)

  Browser ──────────────► core
  Agents  ──────────────► core       a call every two seconds
  Bridges ──────────────► core       one WebSocket each
                            │
                        PostgreSQL ◄──── LuckPerms connects directly

PLAYERS (a direct connection, never through Cloudflare)

  Players ──► Velocity ──► instances on any node
```

On a single machine all of these run side by side and every address is 127.0.0.1.

The owner manages three things, and the panel has one page for each. A node is a machine that can run servers. A module is something to run on them, such as a game, an SMP or Velocity, and comes as a zip. An instance is one running copy of a module on a node, and it is always created by the system.

## 3. Core

### Pages

| Page | What it does |
|---|---|
| Nodes | Shows the install command for a new node. Sets each node's memory budget, game address, port range and the core address it uses, and says for each what connects to it. Shows whether it is online, what the machine uses, and the command that updates an agent of another build. The modules a node accepts come with the scheduler of stage two. |
| Modules | The inventory. Upload a zip or import one or several from their addresses. Each module has a page of its own with its settings, its versions, the node it runs on, the switch that turns it on and off, and whether it is the lobby. A module that came from an address can look there for a new version. |
| Instances | The page the panel opens on. Lists what runs, under its node when there are several, with state, ticks a second, players, memory and age, and below it what happened lately: crashes, memory kills, and why past instances ended. While nothing runs, it shows the steps from an empty panel to a network. Each instance has a page of its own with its players, its controls and its log, also while its server is off. The page says where the server is reached: players reach Velocity at its machine's address, and Velocity reaches every other server at its node's game address. |
| Settings | What holds for the whole network. A list of every connection with the address it really uses, and whether it is direct or leads through Cloudflare. The address for machines, the forwarding secret, and the values every module can use. |

Section 5 describes settings and controls. The panel draws both from what a module says about itself.

Every page also shows notices. A notice is a problem that is true right now, such as a server Velocity cannot reach, a world that is slow or frozen, a refused login, a silent node, a disk that is nearly full, or a module that keeps failing to start. Notices are worked out from the current state, so each one disappears by itself when its problem is gone. Each leads to the page of the server, module or node it is about.

### Addresses and login

The core listens on loopback, and a Cloudflare Tunnel publishes it under a public name, so the server it runs on needs no open port. The owner's browser uses that name, and so do agents and bridges on other machines. A second name for machines is needed only when the first sits behind Cloudflare Access, which machines cannot pass; it is entered on the Settings page as the address for machines. An agent signs in with its node token, and a bridge with a token that belongs to its one instance.

Each node has a setting for the core address it uses. By default it is the address for machines, or the panel's own name when none is set. A node on the same machine as the core uses loopback, so a single machine does not depend on Cloudflare: its install script finds the core there, and the node keeps that address by itself. An owner who has a private network to the core can enter that address instead.

The panel always asks for its own admin password, whichever way a request arrived. Cloudflare Access can be added in front as a second layer, but never as the only one. The reason is the single machine case: every Minecraft server on that machine can reach loopback, so a login that is enforced only at Cloudflare could be skipped by any plugin. For the same reason the core runs as its own user, with a configuration file that `mc` cannot read.

Whoever controls the panel controls every node, because the panel decides what the agents run.

### The store

The core keeps one store of files, each saved under the SHA-256 fingerprint of its content.

| Kind | Where it comes from |
|---|---|
| Modules | Zips uploaded in the browser (up to Cloudflare's limit of 100 MB on Free and Pro) or imported from a URL, which the core downloads itself |
| Java | Downloaded by the core from Adoptium, or from Adoptium's releases on GitHub when its service does not answer, for each processor architecture the nodes have |
| Server software | Downloaded by the core from PaperMC's download service (Paper, Folia, Velocity), Fabric's meta service, or Pumpkin's download page |
| Pinned files | Third party plugins and mods that a module names by address and fingerprint. The core downloads them, so the zip itself stays small. |
| Agent and bridge | Shipped inside the core's own release, so their versions can never drift apart |

Agents fetch everything from the core and check the fingerprint. This gives one download path, identical files on every node, and one place that knows how to talk to outside services.

Paper and Folia need one extra step. The file from PaperMC's service is only a launcher. On its first start in a folder it downloads Mojang's server and patches it, which takes time, needs the internet, and would happen again for every disposable instance. The core therefore prepares them once: it runs the launcher in its patch only mode into a folder and stores that folder. Instances start from the prepared folder, read only, with nothing to download and nothing to patch. Velocity and Pumpkin are plain programs and need no preparing. Fabric, Forge and NeoForge servers are persistent in practice, and a persistent server sets itself up once in its own folder on its first start, so they need no preparing either.

When a version of a module is made active, the core resolves the platform version to one exact build and pins it. A module can name that build itself. Otherwise the core takes the newest one, and only among builds marked as stable. Today that matters: Paper 26.4.1 has only alpha builds, and the newest stable line is 26.3. PaperMC's service also states the minimum Java version and the recommended start flags for each version, so the core keeps no table of its own for those.

The core deletes what no module uses any more. The zip of every version stays as long as its module exists, because it may be the only copy, and going back to it must always work. Server programs and Java stay for the active versions only, since the exact build of an older version can be fetched again. While something that an active version needs is still missing, nothing is deleted, so the version before stays at hand.

### The scheduler

Every two seconds the scheduler compares what should exist with what exists and adjusts the list of instances.

For a module with disposable instances it counts those that are ready, are accepting players and have free slots, plus those still starting. If that is below the minimum, and the total is below the maximum, it creates one. The minimum is at least one, because nothing starts an instance on demand. If more than the minimum have been idle for longer than the idle time, it removes one, using the two steps in section 9. For a persistent server that is switched on, it makes sure exactly one instance exists on the node the owner chose.

Placement uses one rule. Among the nodes that are online, accept the module and have enough memory budget left, pick the one with the largest share of its budget still free. There are no weights.

When the active version of such a module changes, the core marks the instances of the old version as closing. Velocity stops sending players to them, and they are removed as they become empty.

A whole module can be closed in the same way. Running matches finish, no new instance starts, and no player is sent to it. Once it is empty it can be removed, and its files leave the nodes.

Six guards keep the scheduler from doing damage:

1. After the core starts, or after many bridges reconnect at once, the scheduler waits until the live list has settled. Otherwise it would see an empty list and start a full set of everything.
2. Each module has a start timeout. An instance that is not ready in time is stopped and counts as a failed start.
3. Only starts that an agent confirmed count as failures. After three in a row, the scheduler retries with a growing delay and the panel shows the error. It never stops trying for good, because that could empty the lobby overnight.
4. Instances that are still starting on a node that has gone silent stop counting toward the minimum after a short grace period.
5. An agent starts at most two instances at the same time, because booting is the most CPU hungry moment in an instance's life.
6. After a cold start, Velocity and the persistent servers come first, then the lobby, then everything else.

The scheduler's decisions are written as plain functions that take the wanted state and the observed state and return actions. They can then be tested with tables of cases, without any server running.

### The link to the agents

Every two seconds each agent calls the core. It sends its report and receives the complete list of what the node should have, if that list has changed, together with any pending request such as "send me the end of this log". The answer to a request goes back with a call of its own, at once.

| Direction | Content |
|---|---|
| Agent to core | Node token, agent version, and the report: files present, instances with state and port, CPU, memory and disk |
| Core to agent | The complete list: files from the store, instances, addresses and secrets. Also pending requests. |

The core never sends a command such as "start this". It hands out the complete list, and the agent compares it with reality and fixes the difference. A plain call every two seconds has no connection to keep alive and nothing to reconnect, and it behaves the same on loopback and through Cloudflare.

The agent states its version in every call. The core gives no list to an agent it does not support, because an old agent that misreads a newer list could remove things it should keep.

Three small rules complete the link. The list carries a restart number for each persistent server. Pressing restart in the panel raises it, and the agent restarts that server once when it sees a higher number, so even a restart is part of the list and not a command. When a call fails, the agent waits a random and growing time before it tries again, so that all nodes do not come back at the same moment after an outage. And if the core refuses an agent's token, the node has been removed in the panel: the agent stops its servers and keeps their folders.

## 4. Agent

### Installing

The panel shows one command for each new node:

```bash
curl -fsSL https://CORE-ADDRESS/install-agent.sh | sudo bash -s -- --token 9f3a51c0
```

The token works once. The script downloads the agent for the node's processor from the core, lets the agent trade the token for the node's own, registers the agent with systemd and starts it. On the core's own machine it uses the core's local address in place of the public one. The node's memory budget is worked out from the machine's memory when the agent first calls. The same command without a token updates the agent of a machine that is a node already.

Both install scripts are short and use the system's own tools, so that a person can read what they do and see a real error where one occurs. The core's script takes no options: it downloads the core, makes its user, installs PostgreSQL with `apt-get` and makes its two databases with `psql`, writes the configuration, registers the core with systemd and shows the admin password. Cloudflare's connector is installed with the command Cloudflare's own dashboard shows.

### Folders on a node

```
/opt/chunkfleet/
  store/        files from the core: modules, Java, server software
  instances/    one folder for each disposable instance, named by its UUID
  persistent/   one folder for each persistent server, named by its UUID
  trash/        removed persistent servers and crashed instances, kept for a while
  agent/        the agent, its token and the last complete list
```

The store belongs to root and is read only for the servers, so no instance can alter a blueprint, a Java version or the server software. A server's folder is open to that server's own user alone.

### Two rules for handling files

A zip is unpacked so that no entry can land outside its own folder, and links inside it are refused. A zip imported from a URL is not trusted just because it arrived through the panel.

Everything inside an instance folder is done as the server's own user, never as root. A server process controls its own folder and could plant a link in it, and a root process that writes there could be steered to any file on the machine. Root does one thing in there: before a start it hands every file to the server's user, step by step from the folder it is in, without following any link.

### One user for each server

Every server runs as a Linux user of its own, named after the first part of its ID as its unit is: the server `3f9a1c2e-…` runs as `mc-3f9a1c2e`. The agent makes the user with `useradd` before the first start, and removes it with `userdel` when the server's folder has left the trash. The folder is open to that user alone. So the system itself keeps a plugin in one server away from the worlds, the settings and the secrets of the others.

systemd adds fences to every unit. A server can write nowhere but in its own folder and in a `/tmp` of its own, it sees no process of another user, it sees nothing of `/home` and `/root`, and it cannot become another user.

Fences alone would not be enough, and this was tried. While all servers shared one user, a fenced server could still read another server's folder and its secrets through `/proc`.

Two things stay shared because every server needs them: the forwarding secret, and the database password of the plugins that use the database. A plugin can therefore still learn those. What it can no longer reach is another server's world, its files, and the tokens that belong to that server alone.

Before each start the agent hands everything in the folder to the server's user. A world that somebody copied in by hand as root therefore works without another step.

### Preparing and starting an instance

1. Make sure the module's zip, its shared layers, the server software and the Java version are in the store.
2. Create the instance folder and copy into it the shared layers and then the module itself. The copy uses reflinks where the file system supports them, which makes it nearly instant.
3. Fill in placeholders in the files the module names.
4. Take a free port from the agent's own table of ports. The agent never tests whether a port is in use, because a server that is still booting has not opened its port yet. The range stays below 32768, where Linux starts handing out ports for outgoing connections.
5. Apply the platform profile: write the network settings and put the bridge in place.
6. Start the server.

The files of a new version are fetched as soon as the list names them. A server that runs is not stopped before they are there, so a restart never waits for a download.

A persistent server is copied only once, when it is created. At every later start the agent fills in the placeholders again and replaces the paths the module marks as managed, such as its plugins' jars. It touches nothing else in the folder. Steps 4 to 6 also happen at every start. A changed database password, a new plugin version or a new bridge therefore reaches an SMP or Velocity at its next restart, and its world is never touched.

```bash
ID=3f9a1c2e-7b4d-4c1e-9a52-0d6e8f1b2a47
PAPER=/opt/chunkfleet/store/software/paper-26.3-277

systemd-run --unit=mc-$ID --uid=mc-3f9a1c2e --gid=mc-3f9a1c2e \
  --working-directory=/opt/chunkfleet/instances/$ID \
  -p MemoryMax=4G -p MemorySwapMax=0 -p SuccessExitStatus=143 \
  -p EnvironmentFile=/opt/chunkfleet/agent/env/$ID.env \
  -p ProtectSystem=strict -p ReadWritePaths=/opt/chunkfleet/instances/$ID -p PrivateTmp=yes \
  -p ProtectProc=invisible -p ProtectHome=yes -p NoNewPrivileges=yes \
  /opt/chunkfleet/store/java/25/bin/java -Xmx3G -DbundlerRepoDir=$PAPER -jar $PAPER/paper.jar --nogui
```

`MemoryMax` is the one necessary limit. The heap is the memory minus a reserve, because Java needs memory beyond its heap. The reserve is a quarter of the memory, at least 512 MB, and at least 640 MB from 2 GB on. A 4 GB instance gets a 3 GB heap and a 1 GB Velocity gets 512 MB. The start flags are the ones PaperMC's service recommends for the version.

An instance can also have a priority and a core limit. The priority, systemd's `CPUWeight`, is its share while the processor is busy and takes nothing away otherwise. The core limit, `CPUQuota`, always holds. A server that reaches it pauses until the current period ends, so the period is 20 ms instead of systemd's 100 ms, which would be two ticks of the game. Both change on a running server within seconds, without a restart.

A module can also state a CPU weight, which becomes one more property. A higher weight for Velocity and the lobby keeps them responsive next to a busy server, and it costs nothing while the machine has CPU to spare.

Settings for the bridge and the forwarding secret travel in an environment file that only root can read; systemd reads it when it starts the unit. They are not put on the command line, because systemd shows a unit's command to every local user.

A persistent server also gets `-p Restart=on-failure -p RestartSec=10 -p StartLimitIntervalSec=600 -p StartLimitBurst=5 -p TimeoutStopSec=300`. Without the first four, systemd's defaults would restart a server that crashes during boot forever. The last one gives a large world time to save before it is killed.

When an instance ends, the agent asks systemd how it ended (a clean stop, a crash, or killed for using too much memory), reports that, and only then clears the unit. A disposable UUID is started exactly once. If the agent finds one that is not running, it has ended, and it is never started again.

Because instances belong to systemd and not to the agent, the agent can crash, restart or be updated without stopping a server.

### A world's tick rate

A Minecraft world moves in ticks, 20 a second while it keeps up. A world that falls behind lags, and one that stops is frozen although its program still runs. The agent measures the ticks a second of every world it can ask and reports them. The panel shows the number, calls a world slow below 15 and frozen below 1, and has a notice for both.

Minecraft's own server answers a call to its management interface from the thread that runs the world, between two ticks. How long an answer takes is therefore how long that thread was busy. The agent keeps one management connection open to each such server and asks twice in a row, once a second. A world that keeps up answers both at once. A world that cannot lets the second call wait for a whole tick: 200 ms mean 5 ticks a second. The value it reports is the average of the last ten seconds.

This works on Paper, Fabric, Forge and NeoForge. Folia has no single thread for its world and answers no management call, Pumpkin answers beside its ticks, and Velocity has no world. They report no tick rate, and so does a server that does not run.

### Platform profiles

A profile is a small table inside the agent that says how one platform is started and what the agent writes into the copy. It is the only place that knows the differences between platforms.

| Platform | Start | Forwarding secret | Other settings the agent writes |
|---|---|---|---|
| Paper and Folia | The prepared folder | Environment (`PAPER_VELOCITY_SECRET`) | `server.properties`: address, port, `online-mode=false`, compression, player limit from the slots, management interface. `eula.txt`. Velocity forwarding switched on in `config/paper-global.yml`. Bridge in `plugins/`, if the module uses one. |
| Fabric | The launcher file | Environment (`FABRIC_PROXY_SECRET`) | `server.properties` and `eula.txt` as above |
| Forge and NeoForge | The start files from the zip, run with the pooled Java, with the heap written to `user_jvm_args.txt` | The Proxy Compatible Forge configuration file | `server.properties` and `eula.txt` as above |
| Pumpkin | One native program, no Java | `pumpkin.toml` | `pumpkin.toml`: address and port, the proxy switch and Velocity forwarding on, Bedrock off, management interface |
| Velocity | The proxy file | Environment (`VELOCITY_FORWARDING_SECRET`) | `velocity.toml`: bind address and modern forwarding. Bridge in `plugins/`. |

Modules therefore contain no network settings and no secrets. The forwarding mods themselves (FabricProxy-Lite, Proxy Compatible Forge) are part of the module or of a shared layer.

The agent controls a game server without any plugin through the Minecraft Server Management Protocol. It is built into the server programs, and the agent opens it on loopback with a secret it creates at each start. It offers a fixed set of actions: a message to everyone, kick, allowlist, bans, operators, settings, game rules, save and stop. It also tells the agent when the server has started. Paper, Folia and Fabric have it because Minecraft itself has had it since 1.21.9, and Pumpkin has it too.

It cannot run a free console command. The older remote console, RCON, can, but Pumpkin removed RCON in October 2026, so it is no longer common to all four. RCON can be added for the Java servers alone if free commands from the panel turn out to be needed. Velocity has neither and receives commands through its bridge.

Every server on the network runs the same Minecraft version, because Velocity passes traffic along without translating between versions. The version to use is the newest one that the chosen server programs support with a stable build, and the network moves to it as soon as there is one. A program that is only for testing, as Folia is now, does not hold it back. Today that is 26.3: Paper and Folia have stable builds for it, FabricProxy-Lite is tagged for it, and Pumpkin's recent builds target it.

Pumpkin deserves a warning. Its own site calls it early development and says that not every vanilla mechanic is in yet. As a lobby that matters little, and its low use of memory and CPU is a real gain there. As an SMP it is a test world, where players will meet missing features. It also cannot run LuckPerms, so ranks do not apply inside a Pumpkin server.

The earlier project recorded traps with Pumpkin, and the profile has to guard against them:

1. A mistake in `pumpkin.toml` makes Pumpkin fall back to its defaults without saying so: port 25565 on every address with the proxy switched off. The agent therefore checks after every start that a server listens exactly where it was told to, and stops it otherwise. This check is cheap and applies to every server program.
2. Bedrock support is on by default and lets players in past Velocity. The profile switches it off.
3. Pumpkin skips a plugin whose permissions nobody has approved, and under systemd there is no terminal to approve them in. They must be approved in the module.
4. An empty forwarding secret refuses every login.
5. Its plugin interface is still early and changes between versions. A plugin must be built for the exact Pumpkin version in use.
6. Version 0.2.2 never frees the memory of a player who left, about 1 MB for each visit to a lobby. A server that reaches its limit is killed and is back after some twelve seconds. Pumpkin has corrected this for Minecraft 26.4, so it ends with the move to that version.

Compression between Velocity and a server is a setting of each node. It is switched off when the two share a machine or a private network, where it only costs CPU, and left on when the connection crosses the internet, where it saves traffic.

### Placeholders

A module can name text files in which the agent fills in placeholders such as `${PG_HOST}` or `${LUCKPERMS_DB_PASSWORD}`. The values are the addresses from the Settings page and the settings the module itself declares, which the owner fills in on the module's page. This is how any plugin's configuration, LuckPerms included, receives its database address and password without the agent knowing anything about that plugin.

Only the named files are treated this way, so a third party file that happens to contain similar text is left alone. If a value is missing, the instance does not start and the panel names the missing setting.

### After a reboot, and while the core is unreachable

systemd forgets these services at a reboot, so the agent has to start them again. The agent keeps the last complete list on disk, readable by root only. When it starts, it waits a short time for the core. If the core does not answer, it starts the persistent servers that were switched on, Velocity included, from the stored list. It never starts disposable instances from the stored list, and it deletes nothing while the core is unreachable.

Without this, a reboot of the Velocity node during a core problem would keep the whole network down.

### Cleaning up

The agent removes store files that the list no longer names, as long as no running instance uses them. It works this out from the list each time and keeps no counters.

A disposable instance's folder is deleted when the instance ends normally. If it crashed or was killed, the folder moves to the trash for a day, because crash reports are needed exactly then.

A persistent server is never deleted because it is missing from the list. A missing entry only stops it. Deleting needs an explicit instruction from the panel, and even then the folder moves to the trash and stays there for a week. A restored database or a fault in the core can therefore never delete a world.

## 5. Modules

A module is a zip with plugins or mods, configuration and maps. One small file at the top describes it.

```toml
# module.toml
name       = "bedwars"
label      = "Bed Wars"         # how the lobby menu shows it
icon       = "red_bed"          # the item that stands for it in the menu
order      = 10                 # its place in the menu
platform   = "paper"            # paper, folia, fabric, forge, neoforge, pumpkin or velocity
version    = "26.3"             # Minecraft's version for the Java servers, the program's own for Velocity and Pumpkin
build      = 277                # the exact build of that version; without it, the newest stable one
memory     = "4G"               # ceiling for one instance, and its cost in a node's budget; the owner can change it
slots      = 16                 # players one instance can take; the owner can change it
persistent = false              # must be stated. false: a fresh copy for every start. true: one folder that is kept.
bridge     = true               # false for a server that only has to be reachable
base       = ["common-paper"]   # optional shared layers, copied first
render     = ["plugins/BedWars/config.yml"]   # optional files in which placeholders are filled in

[settings.TEAM_SIZE]            # a setting of its own, ${TEAM_SIZE} in the files named in render
label   = "Players per team"
default = 4
min     = 1
max     = 8

[[files]]                       # a third party file the core fetches, so it need not be in the zip
path   = "plugins/WorldEdit.jar"
url    = "https://example.com/WorldEdit.jar"
sha256 = "the fingerprint of that file"
```

Optional fields override what is otherwise derived or add to it: `java`, `heap`, `flags`, `start`, `cpu_weight` for the priority, `cpus` for the core limit, `start_timeout`, `menu` for whether the lobby menu shows it, `lobby = true` for a module that is made to be the lobby, `port` for a fixed port, which Velocity needs, `ports` for extra ports such as a voice chat port on UDP, and `managed` for the paths of a persistent server that are replaced at every start. The file name in such a path may have a `*`. `plugins/*.jar` makes the plugins' jars the module's own: at every start the old ones go and the module's come, so a plugin that was updated, renamed or dropped never stays behind, while everything the plugins save in their folders stays.

`build` is a number for Paper, Folia and Velocity, the versions of the loader and the installer for Fabric, such as `0.20.1 2.0.1`, and what follows the plus sign for Pumpkin, such as `26.3-26.60`. With it, the same version of a module always runs the same program, and Git shows when that changed.

The first content needs only persistent servers. Its modules lie in the repository [chunkfleet-modules](https://github.com/FF0E/chunkfleet-modules), one folder each. Two of the description files, without their settings:

```toml
# module.toml of the SMP on Paper
name       = "smp-paper"
label      = "SMP on Paper"
icon       = "grass_block"
order      = 1
platform   = "paper"
version    = "26.3"
build      = 277
memory     = "3G"
slots      = 20
persistent = true
base       = ["common-paper"]    # LuckPerms and its configuration
render     = ["server.properties"]
```

```toml
# module.toml of Velocity
name       = "velocity"
platform   = "velocity"
version    = "4.4.1"
build      = 1
memory     = "1G"
slots      = 500
persistent = true
bridge     = true                # Velocity always carries the bridge
port       = 25565               # the one public port
cpu_weight = 400                 # stays responsive next to busy servers
render     = ["velocity.toml", "plugins/luckperms/config.yml"]
managed    = ["plugins/*.jar", "plugins/bStats/config.txt"]   # everything else the plugins save is never touched
```

The first content consists of six such modules: Velocity, the lobby on Pumpkin, and the SMP on Paper, Folia, Fabric and Pumpkin. A shared layer comes on top for what several of them have in common.

These modules stay as close to the official files as they can. The branch `official` of their repository holds only what the makers publish and what each program writes by itself at its first start, and `main` is that branch with our changes on top. Git therefore shows every line that is ours, and a new official version is merged in like any other change. Plugins and mods lie there as jars. The server programs do not: `version` and `build` name the exact one, and the store shares it between modules. Pumpkin's program alone is larger than GitHub allows for a file, and a prepared Paper or Folia contains Mojang's code, which nobody else may pass on. Few changes are needed, because the platform profile already writes what every network needs.

`persistent` has no default. A module that does not state it is refused, so a forgotten line can never turn an SMP into a disposable server and cost its world.

At upload the core checks that every placeholder in the files named in `render` has a setting or an address behind it.

A module is a blueprint. It is unpacked once on each node and never run in place. Every instance is a fresh copy, and nothing an instance writes ever flows back.

Each upload is a new version of the module, stored under its fingerprint. One version is active, and switching back to an older one is one click. A version that is not active can be removed.

A shared layer is a module that cannot run by itself and is copied before the one that names it. It exists so that plugins every server needs, such as LuckPerms and its configuration, live in one place. Updating the layer updates every module that names it the next time an instance starts. A layer has its own page among the modules, where its settings are filled in once for every module that uses it.

A persistent module, such as an SMP or Velocity itself, uses its zip once to create its folder. After that the folder is the truth. A later version replaces only the files with placeholders and the paths marked as managed, and never anything else, so a world is safe. It has an on and off switch in the panel, so it can be stopped for work on its folder without being started again.

The label, icon and order exist so that the lobby menu can build itself. Adding a module in the panel adds it to the menu, and closing it takes it out.

A module with `bridge = false` runs without the bridge. This is meant for servers that have nothing to report about a game: an SMP on any server program, or the lobby. The core learns the address and port from the agent, Velocity registers the server, checks that it answers before sending anyone, and counts its players itself. Such a server joins the network without any plugin or mod of ours, which avoids writing and maintaining a bridge for Fabric, Forge, NeoForge and Pumpkin. The first content, four SMP servers and a Pumpkin lobby, needs no bridge at all except the one in Velocity.

### Velocity and the lobby are modules too

Velocity and the lobby are modules like any other: a folder in the modules' repository, a zip, a page in the panel, and a node that the owner chooses. Nothing ties either of them to the core's machine. A few things about them are special, and each is handled where it arises.

| What is special | For whom | How it is handled |
|---|---|---|
| The way in for players | Velocity | Its module asks for the fixed port 25565, and the agent lets Velocity listen on every address of its node. Every other server listens on its node's game address only. |
| The bridge | Velocity | `bridge = true`. The agent puts the core's own bridge into the folder at every start, so bridge and core are always of one build. The bridge calls the core at its node's core address. |
| Being reachable for Velocity | Every game server, the lobby included | The game address of its node. The panel warns when that is a local address on another node than Velocity's. |
| One database for all | Velocity and the servers with LuckPerms | The values for all modules hold one address for the whole network, so all of them use the same database wherever they run. The panel warns when that is a local address and a server that uses it runs on another machine than the core's. |
| Being the lobby | One module | A module with `lobby = true` becomes the lobby while the network has none. Any module that runs a game server can be made the lobby on its own page. |
| Starting first | Velocity, then the lobby | The list the core hands an agent has them first, so that players can join as early as possible after a reboot. |
| No place in the lobby menu, a console of its own | Velocity | It is the way to the menu, not an entry in it, and it takes commands through its bridge. |

The core tells Velocity apart by its platform, as it tells Paper from Fabric. There is one Velocity: the core takes the list of players and the reports of one proxy. A network with several proxies would change the game side of the core, not the modules.

The bridge and the lobby's plugin are built with Chunkfleet and not with the modules, because both speak the core's message formats. The core carries the bridge inside, and the lobby module carries the plugin as a file.

### A module describes itself

The panel knows no module by name. A module describes what can be changed about it, its settings, and what can be done with it while it runs, its controls. The panel draws both from that description. A new minigame therefore brings its own page without a change to the panel, and so does a new version of an old one.

Settings and the inputs of controls are made of the same fields. A field has a label, an optional help text and a default, and its kind follows from what the module writes:

| The module writes | The panel shows |
|---|---|
| `options = ["easy", "hard"]` | A choice |
| `default = true` or `default = false` | A switch |
| A number as the default, or `min`, `max` or `step` | A number, checked against its bounds |
| `secret = true` | A field that never shows its value again |
| Anything else | One line of text |

The core checks every value against the same description. A wrong value is refused with the reason and never reaches a configuration file.

**Settings.** Every module has the same standard settings: memory, core limit, priority, player limit, start timeout, and for the lobby menu its name, icon, place and whether it is shown at all. The values in `module.toml` are only their defaults. The module's own settings come on top, and each fills a placeholder in its files. A module that starts fresh servers will also have the size of its pool: how many instances stay ready, how many there may be, and how long one may be idle.

What the owner sets belongs to the module and not to a version of it. It stays when a new version is uploaded, and every setting can go back to the default in the file. A value that a new version no longer allows counts as not set, and the panel says so. The panel's form has a module's own settings in the order its file has them.

The core limit, the priority, the menu entry and the start timeout take effect within seconds. Everything else reaches a server at its next start. The agent remembers what each server started with, so the panel shows when a restart is due, also when a new version was made active.

**Controls.** Every instance has a page with the players who are on it. A control acts on the instance or on one of those players. It may ask for inputs first, it may ask for a yes, and it may answer with a text, as the one that shows a server's allowlist does. The standard controls are the same everywhere: bring players here, message everyone, restart and switch off for the instance, and for a player a message, a move to the lobby or to any other instance, and a kick. The core offers the controls that fit how the server does: only Switch on while it is off, and only Restart and Switch off while it is not ready.

Velocity carries out what is done to players, because it knows where everyone is and works the same for every server program. The owner may move a player to any instance, also to one whose match has started; the server has the last word, and its reason comes back to the panel. What belongs to one server, such as saving its world or its allowlist, goes through the management protocol where the server program has it.

A module's own controls join the same list. They need the bridge on the game server, so they come with it in stage two:

```toml
[controls.start]
label   = "Start the match"
confirm = "It starts with the players who are here."

[controls.kit]
label  = "Give a kit"
player = true                      # in each player's menu
[controls.kit.fields.KIT]          # described like a setting
label   = "Kit"
options = ["archer", "knight"]
```

The core passes such a control to the bridge of the one instance, and the game's code answers it, as section 7 shows. A plugin that somebody else wrote has commands instead of our code. For it a control can name the one console command it stands for, such as `command = "pvp start ${KIT}"`. The panel still cannot run a free command on a game server, because the module fixes the command and the core checks the inputs.

## 6. The game side of the core

### One connection for each bridge

Every bridge keeps one WebSocket open to the core, at the same address its node uses. It signs in with a token that the core created for that one instance and that stops working when the instance ends. The address is public, so one secret shared by every server would be too much to expose, and a token of its own can be withdrawn. When the connection breaks, the bridge waits a random and growing time before it tries again.

| Direction | Message | Content |
|---|---|---|
| Bridge to core | hello | UUID, bridge version, module, address and port, slots |
| Bridge to core | state | State (starting, ready, ending), whether it accepts players, players and free slots. Sent on every change and every few seconds, from the server's own tick. |
| Bridge to core | online | Everyone who is online, and the instance each one is on. Only from Velocity, on connect and then at most once a second after a change. |
| Bridge to core | batch | A numbered batch of counters and records |
| Bridge to core | request | Read or write stored data, publish a message |
| Core to bridge | registry | The full list of live instances and of modules on connect, then every change. Sent to Velocity and to lobbies. |
| Core to bridge | command | Run this console command. Used for Velocity, which has no management interface. |
| Core to bridge | act | Move, message or kick these players. Used for Velocity, which answers with a result. |
| Core to bridge | control | Run a control of the module's own, with its inputs and the player it is about. The game answers with a result. |
| Core to bridge | ack, response, message | Confirmations, answers and forwarded messages |

Each side ignores a message it does not know, so a bridge keeps working with a newer core until its server restarts. The panel says when that is due.

The message formats exist once in Rust and once in Java. The Rust definitions are one small crate that the core, the agent and any Pumpkin plugin share. One folder of example messages, read by the tests on both sides, keeps Rust and Java from drifting apart.

### The live instance list

The core keeps the list of live instances in memory, built from the bridges' messages and the agents' reports. Nothing is stored on disk. After a restart, or after many bridges reconnect at once, the list rebuilds itself within seconds, and until it has settled the core tells Velocity nothing has gone and the scheduler waits.

Silence is not a stop. An instance leaves the list only when something has seen it end: its bridge says goodbye, its agent reports that the process exited, or Velocity reports that it can no longer reach it. An instance that merely goes quiet is marked as unknown. It keeps its last state, Velocity keeps it, and the scheduler still counts it. This matters because the way to the core runs through Cloudflare. Without the rule, one short outage would empty the list, throw players out of healthy servers, and make the scheduler start a second copy of everything.

Velocity is the right witness, because it reaches every server directly. That also covers a node that dies completely. Neither its agent nor its bridges can report anything, but Velocity notices that its servers are gone.

Because the bridge reports from the server's own tick, a server that hangs goes quiet while its connection stays open. The panel shows such a server as stuck, and a disposable instance that stays stuck past a timeout is stopped and replaced.

One part of the program owns this list and the record of which instance holds which player's data. Everything else asks it. That keeps the tricky shared state in one place.

### Routing players

Velocity's bridge decides where a player goes, from its own copy of the live list and its own count of players. The scheduler decides where an instance goes. Neither needs the other at that moment, and moving a player never needs the core.

Every module is registered in Velocity as a server name of its own, such as `bedwars`, that stands for all its instances. When anything connects a player to that name, Velocity's bridge steps in and picks a real one: the fullest that is ready, accepts players and has room. If there is none, it tells the player at once whether the module is full or not running. Because it is the only part that moves players, it always knows how many it has already sent to each instance. A server without a bridge counts as ready as soon as it answers Velocity, and it accepts players for as long as it has room.

Sending a player to a game is therefore the standard connect request that every Minecraft network plugin already knows. It travels from the server to Velocity over the player's own connection, which already exists and is direct. Our bridge uses it, a bought plugin can use it, a server without a bridge can use it, and `/lobby` is nothing more than a connect to the lobby module.

The accepting flag is what keeps players out of running matches. A game switches it off when its match starts. Without it, a match that began with ten of sixteen players would look like the best place for the next player.

The instance has the last word. News that a match has started takes a moment to reach Velocity, so a player can arrive a moment too late. The instance then refuses the join, and Velocity's bridge tries the next instance or returns the player to the lobby.

Velocity's bridge also uses its copy to choose a lobby for a player who joins the network and to send players back to a lobby when their server kicks them or closes. Logging in and moving between servers therefore never wait for the core, and both keep working while the core cannot be reached. The bridge saves its copy to disk and loads it before Velocity opens its port, so even after a restart it can place players at once.

A player may connect to the name of a module, but not straight to one instance unless the system sent them there. Velocity's own `/server` command is open to every player by default and would otherwise let anyone jump into any match.

Velocity's bridge also reports what only it can see: a server it cannot reach, or one that refuses its login. That nearly always means a closed firewall or a wrong forwarding secret, and with servers on different public machines it is the most likely fault of all. The core turns these reports into notices.

The registry message carries the list of modules too, with label, icon, order, state and player totals. Velocity's bridge passes that list on to the lobby as plugin messages, over the connections of the players who are standing there.

The lobby shows the list as a chest menu, the way large public networks do. That is the job of a small plugin of the lobby's own. It opens the chest, and when a player clicks an entry it sends the standard connect request for that module. This plugin belongs to the lobby module and not to the system. It never connects to the core, which keeps it small enough to write for any server program, Pumpkin included. Velocity itself offers only `/lobby`, which takes a player back from anywhere, and has no menu to draw.

The earlier project already has such a lobby for Pumpkin: about two hundred lines that make an empty world, hand out a compass and open a chest with one entry for each game. It can be lifted. Only the way it receives its list has to change. If a Pumpkin plugin turns out to be unable to receive plugin messages, the list reaches the lobby as a small file that the agent keeps up to date in the lobby's folder, and the plugin reads that file.

### Stored game data

The core carries and stores three shapes that know nothing about any particular game.

| Shape | What it is | Example |
|---|---|---|
| Counter | A number per player, per module, per name | bedwars, kills, 153 |
| Record | An event that is only ever added, with a JSON body | a finished match with teams and scores |
| Document | One JSON object per player, per module | chosen kit, quest progress, settings |

A new game needs no change to the database, the bridge or the core. It uses new names.

Counters and records travel in numbered batches. The core stores the last batch number of each instance in the same database transaction as the batch itself. A batch that arrives twice after a reconnect is then recognised and ignored, even across a restart of the core, so nothing is counted twice.

Counters can also be read. A player's counters are loaded when the player joins an instance and kept in memory there, and a top list for a counter can be requested for leaderboards.

Documents are the hardest of the three and are built last. They are loaded before a player's join completes, so game code never waits on the network. When a player switches servers, the new server asks for the document before the old one has saved it. Three rules handle that. The old server always sends a final save when a player leaves, even if nothing changed. The core tracks which instance currently holds each document and makes the new server wait up to a second for that final save. A save that arrives from an instance that no longer holds the document is rejected, so it cannot overwrite newer data.

All of this travels over the bridge's connection to the core. While the core cannot be reached, batches wait in the bridge and are delivered later. A player whose data could not be loaded plays without it, and the bridge refuses to save anything for that visit, so stored data is never overwritten with empty defaults.

## 7. Bridge

The bridge has a core part written in plain Java with no Minecraft code: the connection, the message format and the interface for game code. Thin adapters translate a handful of platform events into calls on it. The Velocity adapter is built first and is the only one the first content needs. The Paper adapter comes with the first minigame. It also has to run on Folia, so it may use only the scheduling calls that Folia accepts. The bridge uses Java's own WebSocket client and the JSON library that every platform already ships, so it bundles nothing.

```java
net.stats().add(player, "kills", 1);       // counter
net.stats().get(player, "kills");          // from the copy loaded when the player joined
net.stats().top("kills", 10);              // answered a moment later, for a leaderboard
net.events().emit("match_end", json);      // record
net.data().get(player);                    // document, from the copy loaded at join
net.data().set(player, json);              // document, saved in the background
net.players().send(player, "bedwars");     // move a player to another module
net.instance().accepting(false);           // the match has started, send nobody else
net.instance().finish();                   // this instance is done
net.controls().on("start", call -> match.start());                                // a control of the module's own
net.controls().on("kit", call -> give(call.player(), call.input("KIT")));
```

A server counts as ready when it has finished loading, unless the module says it will announce readiness itself. On shutdown the bridge sends what is left in its buffer, waits a few seconds for confirmation, and says goodbye.

## 8. Database

PostgreSQL can be installed next to the core or be a hosted service. The core's install script installs it on the core's machine unless the core's configuration already names another. It holds three databases, each with its own user and password; the install script makes `panel` and `luckperms`, and `network` comes with stage two, which is the first to use it. If a hosted service offers only one database, the three become three schemas inside it.

| Database | Holds | Who connects |
|---|---|---|
| `panel` | Nodes, modules and their versions, settings, and a history of instances by UUID with the reason each one ended | The core |
| `network` | Players, counters, records and documents | The core |
| `luckperms` | LuckPerms's own tables | LuckPerms on Velocity and on every server that can run it |

The history of instances is what makes the UUID useful. A log line, a record or a player report that names a UUID can be traced to its module, node, version and lifetime long after the instance is gone. The console output of each instance stays in systemd's journal under the same UUID.

Game code never connects to the database. Plugins with their own database support connect directly, with the address and password they receive through placeholders.

LuckPerms uses PostgreSQL as storage and leaves its messaging service on `auto`. With PostgreSQL storage, `auto` selects LuckPerms's own PostgreSQL messenger, which sends change notices through the database itself, so permissions stay in step everywhere without Redis and without a player having to be online. Its pool is set to three connections for each server.

Connections need a look in both cases, because every server with LuckPerms holds three. PostgreSQL allows 100 by default, which about thirty instances would use up; a larger network raises `max_connections`. With a hosted service, choose a plan that allows that many, and give LuckPerms the service's direct address and not a pooled one, because its change notices do not pass through a connection pooler.

All servers find the database through the same values, so Velocity and every game server use the same one wherever they run. After a first install its address is `127.0.0.1`, which is right while everything is on one machine. The panel warns when a server that uses the address runs on another machine, and the README says how PostgreSQL is opened to a private network.

Where the database sits matters for speed. Every request for stored data passes through the core and then the database, so the two should be close to each other. Every server also talks to the database directly for LuckPerms when a player joins.

The escape hatch: if a plugin needs a database shared between servers and supports only MySQL, a small MariaDB is installed for that plugin alone. If a plugin requires Redis, Redis is installed for that plugin alone. Neither becomes part of this design, and neither holds the network's own data.

## 9. The life of an instance

1. The scheduler decides that a module needs another instance, chooses a node, creates a UUID and adds the instance to that node's list.
2. The agent prepares the folder and starts the server (section 4), then reports the port.
3. The server boots. The bridge connects to the core and says hello, and later reports that it is ready.
4. The core adds the instance to the live list and tells Velocity, which registers it under its UUID.
5. Players are routed to it. When the match starts, the game stops accepting players.
6. The game calls `finish`, or the server stops. The bridge sends its last batch and says goodbye. The core removes the instance and Velocity drops it.
7. The process exits. The agent reports how it ended and deletes the folder. The scheduler records the end and, if the pool is now below its minimum, starts again at step 1.

Removing an idle instance takes two steps so that a player who is just arriving is not thrown out. The scheduler first marks the instance as closing in the live list, and Velocity stops sending players to it. Once it is empty, the scheduler takes it off the node's list, and the agent stops it.

If a server crashes, the agent reports the exit and its cause, Velocity moves the players back to a lobby, and the scheduler replaces the instance.

### A persistent server

The steps above describe a disposable instance. Stage one consists only of persistent servers, and their life is simpler.

1. The owner uploads the module, chooses a node and switches the server on. The core creates one UUID for it, which it keeps for good.
2. The agent creates its folder from the module once and starts it as described in section 4.
3. The agent reports that it runs and on which port. Velocity registers it, checks that it answers, and from then on sends players to it under the name of its module.
4. It keeps running. If it crashes, systemd restarts it. If the owner presses restart, the agent restarts it once. A new version of its module takes effect at the next restart and replaces only the managed paths and the files with placeholders. Until everything that version needs is there, the server stays as it is.
5. Switching it off stops it and leaves its folder alone. Removing it in the panel moves the folder to the trash.

## 10. Network and security

What each part must be able to reach:

| From | To | Why |
|---|---|---|
| Players | Velocity, port 25565 | The only public port for players |
| Velocity | The instance ports on every node | Player traffic, over a direct connection |
| Every agent and every bridge | The core's address | Outgoing only. Through Cloudflare, or loopback on the same machine. |
| Every server with LuckPerms, and Velocity | PostgreSQL | LuckPerms connects directly |
| The core | PostgreSQL | Stored data |
| The browser | The panel, through Cloudflare | Management by the owner |

On one machine all of these are loopback. Between machines only one direct connection is needed, from Velocity to the game servers, and the owner provides it. A WireGuard link is the easy way when the servers share no private network.

### Everything that is sent

| From | To | What is sent | Protocol | Path |
|---|---|---|---|---|
| Browser | Core | Panel pages and uploads | HTTPS | Through Cloudflare |
| Agent | Core | Its report up, the complete list down, files from the store | HTTPS: one call every two seconds, plus downloads | Through Cloudflare, or loopback on the core's machine |
| Bridge in Velocity | Core | The live list and the modules down. Player counts and unreachable servers up. Console commands down. | WebSocket over TLS | The same as the agent |
| Bridge in a minigame server (stage two) | Core | State, statistics and stored player data | WebSocket over TLS | The same as the agent |
| Core | PostgreSQL | Panel data and stored game data | PostgreSQL's own protocol | Direct, encrypted when the database is hosted |
| LuckPerms | PostgreSQL | Permissions and its change notices | PostgreSQL's own protocol | Direct |
| Core | Download services | Java, server software and pinned files | HTTPS | Outgoing |
| Tunnel program on the core's machine | Cloudflare | Everything above that goes through Cloudflare | Cloudflare's tunnel protocol | Outgoing |
| Player | Velocity | The game | Minecraft protocol, encrypted | Public, port 25565 |
| Velocity | Game server | The game, with the player's identity signed by the forwarding secret | Minecraft protocol, not encrypted | Direct |
| Velocity | Game server | A check that the server answers | Minecraft status request | Direct |
| Game server | Velocity | "Move this player to that module" | Plugin message inside the player's connection | Direct |
| Velocity | Lobby | The list of modules for the chest menu | Plugin message inside the player's connection | Direct |
| Agent | systemd | Start and stop a server | Local call | The same machine |
| Agent | Game server | What belongs to one server, such as saving its world or its allowlist | Minecraft Server Management Protocol, with a secret | Loopback only |

Nothing in this table connects to the core from the outside except through its one public address, and neither the agent nor any bridge ever talks to the database.

If instance ports sit on public addresses, they should accept connections from Velocity's address only. The forwarding secret already stops anyone else from logging in, but an open port still answers strangers and invites abuse. The agent can add that one firewall rule itself when the owner switches it on.

Only these protections are built in. Instances listen on the node's game address and never on every address. Backends use Velocity's modern forwarding and reject connections that are not signed with the secret. Every instance runs as a user of its own, cannot read another instance's folder, cannot change the store, and cannot read the core's configuration. The panel always requires its password. Agents and bridges must present their own token. The core listens on loopback only and is reached through the tunnel. Zips are unpacked safely. Everything else about the network between machines is the owner's job.

## 11. What happens when something fails

| If this fails | What players notice | Recovery |
|---|---|---|
| The core, or the way to it (Cloudflare, the tunnel) | They stay on their server and can still move between the servers that exist. No new instances start, and statistics wait. | Nothing is removed while the core hears nothing. Agents and bridges reconnect by themselves and the live list rebuilds. Waiting statistics are delivered, except those of instances that ended in the meantime. The owner accepts this. |
| PostgreSQL | Stored data cannot be read or written. LuckPerms cannot load permissions for players who join. | The core retries. Nothing in memory is discarded until it has been stored. |
| An agent | Nothing. No changes happen on that node. | systemd restarts it and it calls the core again. |
| A node reboots | Its players go back to a lobby. | The agent starts its persistent servers from the stored list, even if the core is unreachable. Disposable instances are replaced, on other nodes if their budget allows. |
| One instance | Its players go back to a lobby. | The scheduler replaces it, and the reason is kept in the history. |
| Velocity | Everyone disconnects. | It is the one part without a spare. Keep it small and change it rarely. |

## 12. Order of construction

Everything is built before the network goes live. The order starts with one thin path through the whole system, because that exposes wrong assumptions on the first day instead of the last. This path is made as real as possible: a real machine, the real Cloudflare tunnel, a real Minecraft account, and a real SMP server.

The first content decides the order. A vanilla SMP on four server programs with a lobby uses only persistent servers, and none of them needs a bridge. Everything that exists only for disposable minigames can therefore wait for the second stage.

Stage one, the SMP network:

1. The thin path. A list file written by hand. The agent starts Velocity and one Paper SMP. Velocity's bridge registers the SMP. A player joins with a real account and plays.
2. The agent in full for persistent servers: the store, safe unpacking, shared layers, the profiles for Velocity, Paper, Folia, Fabric and Pumpkin, placeholders, managed paths, the management interface, and starting from the stored list after a reboot.
3. The core: the store with uploads, URL imports and pinned files, the downloads and the preparing of Paper and Folia, the call from the agents, and notices.
4. Velocity's bridge in full: modules as server names, the choice of a lobby, `/lobby`, passing the list of modules to the lobby, its list on disk, and its reports of servers it cannot reach.
5. The modules: the Pumpkin lobby with its chest menu plugin, the four SMP servers, and the shared layer with LuckPerms for the servers that can run it.
6. The pages, built on the same interface the earlier steps already use: the inventory of modules with their settings, the instances with their players and controls, the nodes and the network's settings.
7. The install scripts, and a full test on one machine that includes pulling the plug: stop the core, stop an agent, reboot, and let a server run out of memory. Then the same with a second node.

Stage two, modules with disposable instances, once the first minigame is chosen:

8. The scheduler with its pools and guards, the version switch, the modules each node accepts, and the closing of a module.
9. The Paper bridge, which also has to run on Folia: hello, state, the accepting flag and a module's own controls.
10. Stored data: counters and records with their reads first, documents last.

Stage one is a complete network by itself. Whether it opens to players before stage two is built is the owner's choice.

Stage one is done when all of this works on a real machine:

1. One command installs the core, and one pasted command adds a node.
2. The modules of the first content can be uploaded and switched on, and their servers start without anything being edited by hand on the node.
3. A player with a real account joins through Velocity, arrives in the Pumpkin lobby, opens the chest menu, reaches each of the four SMP servers, and returns with `/lobby`.
4. Stopping the core changes nothing for players who are online. Rebooting the node brings Velocity, the lobby and the SMP servers back, even while the core is stopped.
5. A world survives a restart, a new version of its module, and being switched off and on.
6. The panel shows the nodes, the modules, the running servers and their notices. A server that was killed for using too much memory shows that reason.
7. All of the above still works with the lobby and the SMP servers on a second node.

Nine things could not be verified here and should be tried first, because the design leans on them:

1. Paper starting from a prepared, read only folder with no internet access. The launcher's source code skips every file that already exists with the right fingerprint, but it could not be run while this design was written.
2. LuckPerms and the bridge on Velocity 4. Velocity 3 lost support on 30 September 2026, and the current line is 4.4.1, which needs Java 25.
3. That a server refuses a status request until it has finished loading. Servers without a bridge rely on this for readiness.
4. That Proxy Compatible Forge supports the Minecraft version chosen for a modded server. Its own page listed support up to 26.2.
5. LuckPerms's PostgreSQL messenger under the real connection limit.
6. Pumpkin behind Velocity 4 with modern forwarding. Pumpkin has a master proxy switch besides the Velocity switch, and a join fails when only one of them is on. Whether its online mode setting must then be on or off is also unclear: the old lobby had it on, and guides say off.
7. That Paper, Folia, Fabric and Pumpkin can all be had for the same Minecraft version on the day the network is set up.
8. The chest menu on Pumpkin. The old lobby plugin already opens one and sends the connect request. What nobody has tried is whether a Pumpkin plugin can receive a plugin message from Velocity. That decides how the list of modules reaches the lobby, so it is the first thing to try.
9. The management protocol on all four server programs: that each accepts the agent on loopback with a secret, and which of the standard actions Pumpkin has.

## 13. Deliberately left out

Weights for placement, accounts and roles, a console in the browser, free console commands through RCON, a file manager, uploads in pieces, bridge adapters for Fabric, Forge and NeoForge, preparing server software for anything but Paper and Folia, starting a module from zero when a player asks for it, graphs, alerts outside the panel, automatic backups, automatic agent updates, moving a world from one node to another, a second Velocity, a bridge for other server software such as Pumpkin, parties and matchmaking beyond "send this player to that module", and several matches inside one instance.

Plugins that every network needs, such as one for bans and mutes on Velocity, are not part of the system either. They belong in a shared layer, and if one needs a database it gets its own next to the other three.

Backups are left out of the system but not out of the plan. Three things cannot be rebuilt and need a regular copy: the PostgreSQL databases, the folders of persistent servers, and the core's store of modules.

## 14. Building it in Rust

Choosing Rust changes no part of the structure. Every link, message, table and stage stays as described. It changes how the core and the agent are built, and the points below follow from it.

The project has one language less. The Pumpkin lobby plugin was Rust from the start, so with Go gone there is Rust for the core, the agent and everything on Pumpkin, Java for the bridge in Velocity and Paper, and the web pages. A bridge for a Pumpkin minigame, if one is ever wanted, would share the message definitions with the core instead of repeating them.

One repository holds a Rust workspace with four members: the core, the agent, the shared messages and the lobby plugin. The Java project for the bridge and the web pages sit beside it.

Each program must stay a single file with nothing to install, because the install command for a node depends on that. In Rust this takes two things: building for the musl targets, once for each processor architecture, and a TLS library written in Rust instead of OpenSSL. A single dependency that pulls in a C library can break the single file. This needs more setup than it would in Go, so it should be the first thing the build is made to do.

The agent stays free of asynchronous code. It is a loop that runs every two seconds and makes a few plain calls. Keeping it that simple makes it easy to write, to review and to trust, which matters most for the one program that runs as root. The core does use an asynchronous runtime, for the web side and for the WebSocket link to the bridges. Its live list lives in one task, and everything else sends that task messages.

Unpacking goes through a directory handle that cannot reach outside its own folder, and links inside a zip are refused before anything is written. The unpacking helper of the common Rust zip library should not be trusted with this by itself. An advisory in 2026 reported that a chain of links could make it write outside the target folder.

Builds are slower than they would be in Go, minutes where Go takes seconds. Small crates and checking without a full build keep that bearable.

The gain is Rust's stricter compiler. It catches mistakes in shared state, and states that some branch forgot to handle, before the program ever runs. That suits code that is largely written with AI assistance.

## Sources

The facts this document relies on most:

* [Paperclip launcher source](https://github.com/PaperMC/Paperclip/blob/main/java17/src/main/java/io/papermc/paperclip/Paperclip.java), with its [download](https://github.com/PaperMC/Paperclip/blob/main/java17/src/main/java/io/papermc/paperclip/DownloadContext.java) and [file handling](https://github.com/PaperMC/Paperclip/blob/main/java17/src/main/java/io/papermc/paperclip/FileEntry.java)
* [PaperMC downloads service](https://docs.papermc.io/misc/downloads-service/) and [Adoptium API cookbook](https://github.com/adoptium/api.adoptium.net/blob/main/docs/cookbook.adoc)
* [LuckPerms messaging factory](https://github.com/LuckPerms/LuckPerms/blob/master/common/src/main/java/me/lucko/luckperms/common/messaging/MessagingFactory.java) and [default configuration](https://github.com/LuckPerms/LuckPerms/blob/master/bukkit/src/main/resources/config.yml)
* [systemd transient unit settings](https://systemd.io/TRANSIENT-SETTINGS/), [systemd-run](https://www.freedesktop.org/software/systemd/man/latest/systemd-run.html) and [systemd.resource-control](https://www.freedesktop.org/software/systemd/man/latest/systemd.resource-control.html)
* [Velocity player information forwarding](https://docs.papermc.io/velocity/player-information-forwarding/), [server compatibility](https://docs.papermc.io/velocity/server-compatibility/) and [built in commands](https://docs.papermc.io/velocity/built-in-commands/)
* [Cloudflare WebSockets](https://developers.cloudflare.com/network/websockets/), [upload limits per plan](https://developers.cloudflare.com/support/troubleshooting/http-status-codes/4xx-client-error/error-413/index.md), [validating the Access token](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/authorization-cookie/validating-json/) and [the outage of 18 November 2025](https://blog.cloudflare.com/18-november-2025-outage/)
* [PostgreSQL connection settings](https://www.postgresql.org/docs/current/runtime-config-connection.html)
* [Static builds with cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild), [the cap-std library for confined file access](https://github.com/bytecodealliance/cap-std) and [the 2026 advisory on the zip library](https://cvereports.com/reports/CVE-2026-115908)
* [Minecraft Server Management Protocol](https://minecraft.wiki/w/Minecraft_Server_Management_Protocol) and [how it differs from RCON](https://space-node.net/blog/minecraft-server-management-protocol-vs-rcon-2026)
* [Pumpkin configuration](https://docs.pumpkinmc.org/config/basic), [Pumpkin proxy settings](https://docs.pumpkinmc.org/config/proxy) and [the removal of RCON from Pumpkin's documentation](https://github.com/Pumpkin-MC/Pumpkin-Docs/pull/167)
