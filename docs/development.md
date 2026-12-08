# Development

How to build Chunkfleet, run it on your own computer, and find your way in the code. To install it on a machine, see the [README](../README.md).

## Requirements

- **Go** 1.21 or newer, which fetches the release that `go.mod` pins by itself.
- **Node.js** 22.22 or newer, for the web app.
- **A JDK** 25 or newer, for the base's Java part, in `JAVA_HOME` or on the `PATH`.
- **Rust** through [rustup](https://rustup.rs), with a C linker (`build-essential` on Debian or Ubuntu), for the base's Pumpkin crate. rustup installs the compiler and target that `base/rust/rust-toolchain.toml` pins.
- **GNU Make.**

## Build and test

```
make
make check
```

`make` builds the web app, then the panel, which carries it, and the agent, and puts them into `dist/`; it also builds and tests the base. `make web`, `make panel`, `make agent` or `make base` builds one part. Without the web app the Go build and the tests still work, and the panel's pages say that the app is missing. `make check` runs `go vet`, the Go tests, the web app's type check and ESLint, the base's Java tests, and the Rust crate's build and tests.

## Run it on your computer

Start the panel with a bootstrap file in a folder of your own:

```
mkdir -p /tmp/chunkfleet-dev
dist/chunkfleet serve -config /tmp/chunkfleet-dev/chunkfleet.toml
```

The first start writes the bootstrap file with the defaults, which listen on port 8080 of every address, and prints the admin token once. The pages are at http://localhost:8080, and Ctrl+C stops the panel. To work on the pages themselves, `npm run dev` in `web/` serves them with hot reload at http://localhost:5173, against this panel.

Add a machine on the Machines page, write the agent's settings file, such as `/tmp/chunkfleet-dev/chunkfleet-agent.toml`, and start the agent:

```toml
panel = "http://127.0.0.1:8080"
token = "<the machine's token>"
# The agent's cache, server folders and logs, relative to this file; /var/lib/chunkfleet-agent when left out.
data = "agent-data"
# Where the local API for the machine's servers listens, a loopback address; 127.0.0.1:30065 when left out.
# local-api = "127.0.0.2:30065"
```

```
dist/chunkfleet-agent -config /tmp/chunkfleet-dev/chunkfleet-agent.toml
```

As an ordinary user, or on a machine without systemd such as a container, the agent runs in plain mode: its servers are its child processes, and each one's output is in `agent-data/instances/<instance>.log`. Ctrl+C stops the agent after its servers, and a second Ctrl+C ends it at once. As root on a machine booted with systemd, it runs each server as a unit of its own instead ([isolation](architecture.md#7-isolation-and-resources)).

`chunkfleet pack` makes a module's zip, and `-push` also sends it to the panel, with the admin token in `CHUNKFLEET_TOKEN`, since other users of a machine can see a program's arguments:

```
CHUNKFLEET_TOKEN=$ADMIN_TOKEN dist/chunkfleet pack -o /tmp/chunkfleet-dev -push path/to/module
```

The module format is described where modules are written, in [FF0E/chunkfleet-modules](https://github.com/FF0E/chunkfleet-modules/blob/main/modules/README.md#the-format).

- **A second agent** on the same machine, standing for a second machine in a test, needs its own `data` folder and another `local-api`, such as 127.0.0.2:30065. Give its machine the fixed address 127.0.0.2 in the proxy's `backend-addresses` before its servers start, or they listen on 127.0.0.1 at the first machine's ports.
- **An agent that is gone** while its servers run, as a stopped agent in systemd mode, is played in plain mode by freezing it with `kill -STOP` and waking it with `kill -CONT`.
- **On Debian 13** `/tmp` is in memory and emptied at every reboot, so a lasting data folder goes elsewhere.

## Layout

| Path | What it holds |
|---|---|
| `cmd/chunkfleet/` | The panel program, which also packs modules |
| `cmd/chunkfleet-agent/` | The agent program |
| `internal/protocol/` | The messages between the panel and the agents, those of the agent's local API, and the module manifest |
| `internal/module/` | `module.toml`, and the zips that `chunkfleet pack` makes and the panel imports |
| `internal/panel/` | The panel: bootstrap file, database and migrations, tokens, admin API, agent API, file store, views, and the web app's files |
| `internal/agent/` | The agent: settings file, talk with the panel, download cache, instance folders and processes, and the local API |
| [web/](../web/) | The web app: the panel's pages as a React single page app, embedded in the panel |
| [base/](../base/) | The base that each module's own plugin compiles in: a Java library for Paper, Purpur and Velocity, and a crate for Pumpkin |
| `docs/` | This guide, the [architecture](architecture.md), the [panel's API](api.md) and the [local API](local-api.md) |
| `scripts/` | `install.sh`, which installs, upgrades and uninstalls the panel and the agent on a machine, with their systemd units and first settings |
| `.github/workflows/` | The workflow that builds and publishes releases |

The [web app](../web/README.md) and the [base](../base/README.md) each have a README of their own.

## Conventions

- **One Go module:** the programs in `cmd/`, the web app in `web/`, and everything else in `internal/`, with the messages both programs share in `internal/protocol/`.
- **cgo stays off,** so each program is one static file that runs on any Linux.
- **The standard library comes first,** and an outside module only where it has nothing, such as the pure Go SQLite driver and the TOML parser, pinned exactly in `go.mod` and `go.sum`. `go.mod` keeps the Go tools out of the web app's `node_modules`.
- **The web app** uses only the admin API, and has its own conventions in its [README](../web/README.md#conventions).
- **The panel's tables** change only through numbered SQL files in `internal/panel/migrations/`, in plain SQL that SQLite and MariaDB both accept; a change is a new file.
- **Tests** use the standard `testing` package, only where a bug is plausible, and test HTTP handlers through a real server on a temporary database instead of mocks.
- **Code** is formatted with `gofmt`, and comments say why.

## Releases

Each [release](https://github.com/FF0E/chunkfleet/releases) carries the panel and the agent for x86-64 Linux as two programs, `chunkfleet-linux-amd64` and `chunkfleet-agent-linux-amd64`, without debug data or the build machine's paths, and `make release VERSION=v1.2.0` builds them into `dist/`, with the version that `chunkfleet version` and `chunkfleet-agent -version` show. [scripts/install.sh](../scripts/install.sh) installs them from the latest release, writes their systemd units and, at the first install, their settings, and starts them. Only the script holds the units. To try a build of your own on a machine where Chunkfleet is installed, copy it over the installed program and restart its unit, such as `sudo install chunkfleet-agent-linux-amd64 /usr/local/bin/chunkfleet-agent` and `sudo systemctl restart chunkfleet-agent`.

To make a release, press Run workflow on the [release workflow](../.github/workflows/release.yml)'s page under Actions and give the version, such as `v1.2.0`. The workflow builds the two programs with `make release` from the newest commit of `main`, tags that commit and publishes the release with them and with notes that GitHub generates. It runs only when started this way, and its Go and npm caches carry over from one run to the next.
