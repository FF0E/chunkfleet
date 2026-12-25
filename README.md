# Chunkfleet

A self-built system to run a Minecraft network: one Velocity proxy in front, a lobby, and servers on Paper, Folia, Fabric, Forge, NeoForge or Pumpkin, on one machine or many. A web panel controls it. Servers are plain processes under systemd, without containers.

It is under construction. The SMP network, stage one of [the design](docs/DESIGN.md), is built and is being tested; minigames come after it.

| Part | Where | What it does |
|---|---|---|
| Core | `crates/core` | One program with the web panel, the store of files, the link to the agents and the link to the bridges. Listens on loopback; a Cloudflare Tunnel publishes it. |
| Agent | `crates/agent` | One static program on every node. Calls the core every two seconds and makes the node match the list it receives. Starts every server through systemd as a Linux user of its own, so that servers on one machine cannot read each other's files. |
| Messages | `crates/messages` | The message formats the core, the agent and the lobby plugin share. |
| Bridge | `bridge/` | The Java plugin in Velocity: routes players to modules, the lobby, `/lobby`, the lobby menu, and reports to the core. |
| Lobby plugin | `crates/lobby` | The Pumpkin lobby's own plugin: a void platform, a compass and a chest menu of the other modules. |
| Panel pages | `web/` | The React pages the core serves: Instances, Modules, Nodes, Settings. They draw every module's settings and controls from its own description. |
| Modules | [chunkfleet-modules](https://github.com/FF0E/chunkfleet-modules) | A repository of their own: Velocity, the lobby, and the SMP on Paper, Folia, Fabric and Pumpkin. Each is a folder with the official files and few changes. |
| Records | `docs/` | `DESIGN.md`: what is built and why. `DECISIONS.md`: every choice the design left open. `OPEN-POINTS.md`: the design's open points and what the tests showed. `TESTING.md`: the tests on a real machine. `ANALYSIS.md`: what a check of structure and performance found, with numbers. `REVIEW.md`: what the review of the whole system found and changed, and what is left for the owner to decide. `CLAUDE.md` at the top: where things are and the rules of the code, for whoever works on it. |

## Installing

You need a machine with a current Debian or Ubuntu, a domain on Cloudflare, and a Minecraft account.

1. **The core.** Run this on the machine:
   ```bash
   curl -fsSL https://github.com/FF0E/chunkfleet/releases/download/test/install-core.sh | sudo bash
   ```
   It downloads the core, makes the user it runs as, installs PostgreSQL from the system's packages with a database for the panel and one for LuckPerms, registers the core with systemd, and shows the panel's admin password once. Every step shows what it does, and the script stops at the first command that fails. `sudo -u chunkfleet /opt/chunkfleet/core/core reset-password` makes a new password.
2. **A Cloudflare Tunnel.** The core listens on its own machine alone, at `http://127.0.0.1:8740`, and the tunnel gives it a public name without an open port. In Cloudflare's dashboard, under Zero Trust, make a tunnel. Cloudflare shows a command that installs its connector with your token: run it on the core's machine. Then give the tunnel a public hostname, such as `panel.example.net`, with the service `http://127.0.0.1:8740`.
3. **A node.** Open the panel at that name, sign in, open Nodes, add a node, and run the command it shows on the machine that should run servers. The core's own machine can be a node too: there the agent finds the core by itself and talks to it directly, without Cloudflare.
4. **The modules.** [chunkfleet-modules](https://github.com/FF0E/chunkfleet-modules) lists a link for each one. On Modules, choose Import from addresses and paste the links, all at once. Then switch each module on, on its own page, Velocity first. With one node there is nothing else to choose. The lobby module makes itself the lobby.
5. **Players** connect to the machine that runs Velocity, on port 25565. That is the only port that must be open to the internet. The page of the Velocity server shows the address.

The Settings page lists every connection of your network with its real address, and says for each whether it is direct or leads through Cloudflare.

## Several machines

Every part may run on another machine. Each module's page has the node it runs on, Velocity and the lobby included. Three connections then cross machines, and each is direct, never through Cloudflare:

| Connection | What it needs |
|---|---|
| Players to Velocity | Port 25565 open to the internet on Velocity's machine. |
| Velocity to the servers | Each node has a game address, in its settings on the Nodes page. A node on another machine than Velocity's needs an address there that Velocity's machine can reach. The ports 30000 to 30999 need to be open to Velocity's machine only. |
| Servers with LuckPerms to PostgreSQL | An address that every node can reach, see below. |

A private network between the machines is the easy way: WireGuard, or the private network of your provider. The panel warns when a node's game address or the database's address cannot work from where a server runs.

After a first install PostgreSQL listens on its own machine only, and the panel's value `PG_HOST` is `127.0.0.1`. For servers on other machines, let PostgreSQL also listen on the private address of its machine, here `10.0.0.1`, and allow the other machines in, here `10.0.0.0/24`:

```bash
echo "listen_addresses = 'localhost,10.0.0.1'" | sudo tee /etc/postgresql/*/main/conf.d/chunkfleet.conf
```

```bash
echo "host luckperms luckperms 10.0.0.0/24 scram-sha-256" | sudo tee -a /etc/postgresql/*/main/pg_hba.conf
```

```bash
sudo systemctl restart postgresql
```

Then set `PG_HOST` to `10.0.0.1` under Values for all modules on the Settings page, and restart the servers the panel marks. PostgreSQL allows 100 connections, and every server with LuckPerms holds three, so from about thirty such servers on raise `max_connections` in the same file.

Agents and bridges on other machines reach the core through the tunnel, at the panel's own name. If you lock that name behind Cloudflare Access, give the tunnel a second hostname for machines and enter it as the address for machines on the Settings page.

## A PostgreSQL elsewhere

To use a hosted PostgreSQL, write the core's configuration before the first run of the install script, which then leaves PostgreSQL alone:

```bash
sudo mkdir -p /etc/chunkfleet
```

```bash
printf 'listen = "127.0.0.1:8740"\ndata = "/var/lib/chunkfleet"\ndatabase = "postgres://USER:PASSWORD@HOST:5432/panel"\n' | sudo tee /etc/chunkfleet/core.toml
```

After the install, enter where LuckPerms finds its database under Values for all modules on the Settings page: `PG_HOST`, `PG_PORT`, `LUCKPERMS_DB`, `LUCKPERMS_DB_USER` and, as a secret, `LUCKPERMS_DB_PASSWORD`. Give LuckPerms the service's direct address and not a pooled one.

## Updating

On the core's machine, run the install command again. It updates the core, and the agent too if that machine is a node:

```bash
curl -fsSL https://github.com/FF0E/chunkfleet/releases/download/test/install-core.sh | sudo bash
```

On every other node, this updates the agent, with the name of your panel:

```bash
curl -fsSL https://panel.example.net/install-agent.sh | sudo bash
```

Game servers keep running through both, and players stay online. When a server should restart to take something new in, such as a newer bridge in Velocity, the panel says so.

A module that came from a link looks for a new version there: its page has the button. Make the new version active and restart the server; your settings and the world stay. Update Chunkfleet before the modules, since they may use something an older core does not know.

## Backups

Chunkfleet makes no backups. Three things cannot be rebuilt, and each needs a regular copy to another machine:

| What | Where | How |
|---|---|---|
| The databases | PostgreSQL on the core's machine | `sudo -u postgres pg_dumpall > all.sql` |
| The worlds | `/opt/chunkfleet/persistent/` on every node, one folder for each server. A server's page in the panel names its folder. | Copy the folder while its server is switched off, or right after Save the world on its page. |
| The modules | `/var/lib/chunkfleet/store/` on the core's machine | Copy the folder. The modules from chunkfleet-modules can also be imported again. |

A server removed in the panel is not gone at once: its folder lies in `/opt/chunkfleet/trash/` on its node for a week.

## Test builds and releases

Every push to `main` is checked and built, and replaces the release `test`, which the commands above use. A push that fails a check or a test publishes nothing. A test build compiles faster and runs a little slower than a release.

A version is published by hand: on the Actions page run `build` with a version such as `v1.0.0`. It stays, and the same commands then work with `releases/latest/download` in place of `releases/download/test`.

## Building

On Linux with Rust (and the targets `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` and `wasm32-wasip2`), `cargo-zigbuild` with `zig`, Java 25 with Maven, and Node.js with npm:

```bash
scripts/build.sh
```

It puts into `dist/` what a release holds: the core for x86 and ARM, each a single static file that carries the panel's pages, the agent for both processors and the bridge; `install-core.sh`, which downloads the core from the release named in `RELEASE_URL`; and `lobby.wasm`, the lobby's plugin, which the lobby module carries.

For work on a part alone: `cargo test --workspace` for the Rust crates, `mvn package` in `bridge/`, and `npm run typecheck`, `npm run lint` and `npm run dev` in `web/` (the dev server passes `/api` to a core on 127.0.0.1:8740). `CLAUDE.md` lists every check that GitHub runs before it builds, and the rules of the code.

## The first version

Chunkfleet up to 0.2.0 was a different program, written in Go. Its code is in this repository's history, under the tag `v0.2.0`. The two cannot run on the same machine. To uninstall the old one first:

```bash
curl -fsSL https://raw.githubusercontent.com/FF0E/chunkfleet/v0.2.0/scripts/install.sh | sudo sh -s uninstall
```
