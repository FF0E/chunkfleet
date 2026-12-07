# Chunkfleet

Chunkfleet runs a Minecraft network of Velocity, a lobby and game modes, on one machine or many. The panel (`chunkfleet`) holds what should run on every machine, with every setting, and serves the web pages and the API. An agent (`chunkfleet-agent`) on each machine runs that machine's servers, each as a systemd unit with its own limits, from blueprints: versioned packages that each describe one kind of server. A small base inside each server links it to its agent, for live settings, status, console lines from the panel, and moving players out before a stop.

The network's own blueprints live in [FF0E/chunkfleet-blueprint](https://github.com/FF0E/chunkfleet-blueprint), which builds on this repository's base and `chunkfleet pack`.

## Requirements

- **Go** 1.21 or newer, which fetches the release that `go.mod` pins by itself.
- **Node.js** 22.22 or newer, only to build the web app.
- **A JDK** 25 or newer, for `Base.jar`, in `JAVA_HOME` or on the `PATH`.
- **Rust** through [rustup](https://rustup.rs), with a C linker (`build-essential` on Debian or Ubuntu), only for the base's Pumpkin crate. rustup installs the compiler and target that `base/rust/rust-toolchain.toml` pins.
- **GNU Make.**

The programs run on Linux. The agent isolates servers on a machine booted with systemd, and runs them as plain child processes elsewhere ([the agent](docs/agent.md)).

## Build and test

```
make
make check
```

`make` builds the web app, then the panel, which carries it, the agent and `Base.jar`, and puts them into `dist/` with the systemd units `chunkfleet.service` and `chunkfleet-agent.service`. `make web`, `make panel`, `make agent` or `make base` builds one part. Without the web app the Go build and the tests still work, and the panel's pages say that the app is missing. `make check` runs `go vet`, the Go tests, the web app's type check and ESLint, the base's Java tests, and the Rust crate's build and tests.

To install the programs on a machine, see the [install guide](docs/install.md). To run them on your own computer, see [development](docs/development.md).

## Releases

Each [release](https://github.com/FF0E/chunkfleet/releases) carries `chunkfleet-linux-amd64.tar.gz`, which `make release` packs into `dist/`: the panel and the agent for x86-64 Linux, without debug data or the build machine's paths, and their units. [scripts/install.sh](scripts/install.sh) installs it on a machine, as in the [install guide](docs/install.md#1-the-programs-and-their-units).

To make a release, push a tag `vX.Y.Z` on a commit of `main`, such as `git tag v1.2.0 && git push origin v1.2.0`, or press Run workflow on the release workflow's page under Actions and give the version; the workflow then makes the tag on the newest commit of `main`. The [release workflow](.github/workflows/release.yml) then builds the archive with `make release` and publishes the release with notes that GitHub generates. It builds every push to `main` the same way, which fills the Go and npm caches that the runs for tags use.

## Layout

| Path | What it holds |
|---|---|
| `cmd/chunkfleet/` | The panel program, which also packs blueprints, and its systemd unit |
| `cmd/chunkfleet-agent/` | The agent program and its systemd unit |
| `internal/protocol/` | The messages between the panel and the agents, those of the agent's local API, and the blueprint manifest |
| `internal/blueprint/` | `blueprint.toml`, and the zips that `chunkfleet pack` makes and the panel imports |
| `internal/panel/` | The panel: bootstrap file, database and migrations, tokens, admin API, agent API, file store, views, and the web app's files |
| `internal/agent/` | The agent: settings file, talk with the panel, download cache, instance folders and processes, and the local API |
| [web/](web/) | The web app: the panel's pages as a React single page app, embedded in the panel |
| [base/](base/) | The base inside each server: `Base.jar` for Paper and Purpur, the Velocity layer, and the crate for Pumpkin plugins |
| [docs/](docs/) | The design and the reference |
| `scripts/` | `install.sh`, which installs a release on a machine |
| `.github/workflows/` | The workflow that builds and publishes releases |

## Docs

- [Architecture](docs/architecture.md): the design, from the concepts and parts to security and deployment shapes.
- [The panel](docs/panel.md): the bootstrap file and tokens, the web pages, notices and console, modes on demand, moving an instance, the API, and the panel's unit.
- [The agent](docs/agent.md): its settings file, how it runs servers in plain and systemd mode, files and placeholders, its data folder, and its unit.
- [Blueprints and settings](docs/blueprints.md): `blueprint.toml`, settings and secrets, ports and addresses.
- [The local API](docs/local-api.md): how the base inside a server talks to its agent, with the views for Velocity and the lobby.
- [The base](base/README.md): how plugins use it on Paper, Velocity and Pumpkin.
- [The web app](web/README.md): its stack, layout and conventions.
- [Install](docs/install.md): the panel and an agent on a Debian 13 machine with systemd, and daily work.
- [Development](docs/development.md): the panel and an agent on your own computer.

## Conventions

- **One Go module:** the programs in `cmd/`, each with its unit file beside it, the web app in `web/`, and everything else in `internal/`, with the messages both programs share in `internal/protocol/`.
- **cgo stays off,** so each program is one static file that runs on any Linux.
- **The standard library comes first,** and an outside module only where it has nothing, such as the pure Go SQLite driver and the TOML parser, pinned exactly in `go.mod` and `go.sum`. `go.mod` keeps the Go tools out of the web app's `node_modules`.
- **The web app** uses only the admin API, and has its own conventions in its [README](web/README.md#conventions).
- **The panel's tables** change only through numbered SQL files in `internal/panel/migrations/`, in plain SQL that SQLite and MariaDB both accept; a change is a new file.
- **Tests** use the standard `testing` package, only where a bug is plausible, and test HTTP handlers through a real server on a temporary database instead of mocks.
- **Code** is formatted with `gofmt`, and comments say why.
