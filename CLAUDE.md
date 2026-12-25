# Working on Chunkfleet

Chunkfleet runs a Minecraft network for its owner: a core with a web panel, an agent on every machine, a bridge inside Velocity, and a lobby plugin. `README.md` says what each part does, `docs/DESIGN.md` is the design to build from, and `docs/DECISIONS.md` records every choice the design left open. Read the design before changing how parts work together.

## Where things are

| Folder | What |
|---|---|
| `crates/messages` | Message formats and the few rules that the core and the agent must read alike |
| `crates/agent` | The agent. `agent/` holds its loop, one file for each job |
| `crates/core` | The core. `api/` is the panel's API, one file for each subject; `inventory.rs` is the one place that reads modules from the database |
| `crates/lobby` | The Pumpkin lobby's plugin, built for `wasm32-wasip2` |
| `bridge/` | The Java plugin in Velocity |
| `web/` | The panel's pages: React Router as a single page app, shadcn components on Base UI, TanStack Query |
| `scripts/` | The build script and both install scripts |
| `examples/messages/` | One example of every message, which the Rust and the Java tests both read |
| `tools/test-client/` | A real Minecraft client driven from the shell |

The modules themselves (Velocity, the lobby, the SMPs) live in the repository `chunkfleet-modules`.

## Checks to run before a change is done

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`cargo test` skips the core's API test unless `TEST_DATABASE` names a PostgreSQL database it may empty, such as `postgres://test:test@127.0.0.1/test`. Set it whenever the core's API or database code changed.

```bash
(cd bridge && mvn -q -B package)
(cd web && npm run typecheck && npm run lint && npm run format:check)
shellcheck scripts/*.sh tools/test-client/*.sh
```

GitHub runs all of these on every push to `main`, then builds and replaces the release `test`. A push that fails a check publishes nothing. `scripts/build.sh` builds everything into `dist/`.

## Rules of this code

* **Plain words.** Comments, messages for the owner and documents use short sentences and common words, and say why, not what. The owner is not a programmer.
* **One name for one thing.** What Chunkfleet runs is a module, a machine is a node, a running copy is an instance. A server is what an instance is to a person.
* **The panel knows no module by name.** Settings and controls are described by the core (`fields.rs`, `settings.rs`, `controls.rs`) and drawn by the pages.
* **The core never commands.** It hands each agent the complete list, and the agent makes its node match. A restart is a number in the list, not a message.
* **Nothing for later.** Code, API routes and database columns that only a later stage can use are not built ahead. Message fields that the design names for stage two are the exception.
* **No translation layers.** The network always runs the newest version of every part. When a format changes, change every part and say what must restart.
* **Messages change in three places:** `crates/messages`, `bridge/src/main/java/bridge/core/Messages.java`, and the example in `examples/messages/`. Raise the link's `PROTOCOL` when an older part could misread the new form.
* **Database changes are new files** in `crates/core/src/migrations/`, added to the list in `db.rs`. A file that was published is never edited.
* **The restart fingerprint** in `crates/agent/src/agent/mod.rs` (`identity`) must not change by accident: every running server would ask for a restart. Its test pins the value.
* **Root writes nowhere a server can.** Everything inside an instance's folder is done by the agent's helper as the server's own user. Each server has one (`crates/agent/src/users.rs`).
* **Install scripts stay plain.** Every step is one of the system's own commands, with its own output and its own error. No options, no check that the command itself makes, and no handling of what a person can read from the error.
* **A description says what the thing does.** A text in the panel names who uses the thing, what it connects to, and what follows from a change. For an address it says whether the way is direct or leads through Cloudflare.
* **Documents follow the code.** A change of behaviour changes `docs/DESIGN.md` or `docs/DECISIONS.md` in the same commit.
* Lines are at most 120 wide in every language. Rust is formatted by rustfmt, the pages by Prettier.

## After a change to the lobby plugin

`scripts/build.sh` writes `dist/lobby.wasm`. The lobby module carries that file, so copy it to `lobby/plugins/lobby.wasm` in `chunkfleet-modules` and push there as well.

## Trying the whole system

`docs/TESTING.md` lists the checks on a real machine. Without one, the agent needs systemd: it starts every server as a transient unit.
