# Base

The code inside each server that links it to the agent on its machine ([architecture, section 3](../docs/architecture.md#3-the-parts-and-what-each-owns)). It reports the server's status, hands the server's settings to the server's own plugins live, runs console lines from the panel, and moves the players out before a stop, all through the agent's [local API](../docs/local-api.md), which it finds through `AGENT_URL` and `AGENT_TOKEN` in its environment. A server started without them, outside the panel, runs as if the base were not there. It never wraps the platform's API, so a server's own plugins use Paper's, Velocity's or Pumpkin's API directly. The settings it hands over hold secrets in clear, such as database passwords, so never log them.

| Folder | What it holds |
|---|---|
| `java/core/` | Plain Java for Paper and Velocity: the agent client, with its watch and retries, statuses, events and Velocity's registry view |
| `java/paper/` | The base for Paper and Purpur, which a module's own plugin compiles in, version 0.2.0 |
| `java/velocity/` | The Velocity layer, which a Velocity plugin compiles in |
| `rust/` | The crate `chunkfleet-base` for Pumpkin plugins, version 0.3.0 |

## On Paper and Purpur

A module's own plugin compiles the base in, with `implementation("io.github.ff0e.chunkfleet:base-paper")` in its build, and its jar carries the base and the core, since Paper gives a plugin no class path of its own. The plugin starts the base in its `onEnable` and stops it in its `onDisable`. Only the module's own plugin starts it, so a server keeps one link to its agent. The base uses only the Paper API, so the same plugin runs on Purpur.

- **Status:** ready once the server has loaded; joinable while it is ready, below its player limit, not draining, and joinable by the rules of the module's plugin; the players online; and the phase that plugin sets. It is gathered on the main thread, so a main thread that hangs shows as not responding.
- **Player limit:** when the component has a setting `max-players`, the base sets the server's player limit from it, at the start and live, and the line in `server.properties` no longer counts.
- **Settings:** at its start the base waits up to 5 s for the agent's first answer, which comes at once, so the plugin finds the settings as soon as `Base.start` returns.
- **Console lines** run on the main thread as console commands.
- **Drain:** the server takes no one new and sends every player to the lobby through Velocity, with BungeeCord's `Connect` message for the server name `lobby`, which the proxy's plugin takes for any lobby, whatever its component is called. A player who joins meanwhile goes there too.

The plugin calls the base on the main thread:

```java
private Base base;

@Override
public void onEnable() {
    base = Base.start(this);                                            // links the server to its agent
    String welcome = base.settings().getOrDefault("welcome", "Hello"); // known once start returns
    base.onSettings(settings -> reload(settings));                     // after every change, on the main thread
}

@Override
public void onDisable() {
    base.stop();
}

// Then, from its own handlers and tasks:
base.phase("in game");      // shown on the instances page
base.joinable(false);       // takes no one new
base.send(player, "lobby"); // or a mode's component name
base.done();                // the round is over
```

`done()` sets the phase to `done` and stops taking players; the panel then deletes an instance of a [mode on demand](../docs/architecture.md#9-modes-on-demand), once the drain has moved its players to the lobby.

## On Velocity

The layer reports Velocity's player count and runs console lines as Velocity console commands. When a player's connection to a server fails, it posts a `conn_failed` event with the error a ping of that server gives, pings the server every 10 s, and posts `recovered` once it answers, which clears the panel's notice. A server that kicks a player as the player connects, as for a wrong forwarding secret, gets a `login_refused` event with its message, and `recovered` once a player gets in. Either problem also clears once its server leaves the registry view, as a deleted instance does. The layer passes on the plugin's `demand` events while players wait for a mode. On a drain it reports 0 players at once, since Velocity has nowhere to send them, so the agent stops it without waiting.

It hands the plugin each [registry view](../docs/local-api.md#the-registry-view) for its routing, at the agent's first answer and after every change. At its start it waits up to 5 s for that first answer, which comes at once, so Velocity knows its servers before it opens its port.

## On Pumpkin

A Pumpkin plugin compiles the crate in through a path dependency in its `Cargo.toml`, such as `base = { package = "chunkfleet-base", path = "../../chunkfleet/base/rust" }` in a module's folder of FF0E/chunkfleet-modules, which keeps the name `base` in its code, and lists `base::PERMISSIONS` in its metadata. Its module's `pumpkin.toml` approves those permissions in advance, since Pumpkin started without a terminal, as under the agent, skips a plugin whose permissions nobody approved:

```toml
[plugins.overrides.lobby]
allowed_permissions = ["http.outbound", "sys.env.AGENT_URL", "sys.env.AGENT_TOKEN"]
```

- **It never waits.** Pumpkin's tick waits for a plugin that is busy when players click or use items, and a plugin takes one call at a time, so a plugin waiting for an answer would stall the tick. The base starts each request through `wasi:http`, which Pumpkin's runtime carries on its own threads, and looks at it once a tick from a task of its own, without blocking. Each request has its own time limits, since those of `wasi:http` are 600 s: 1 s to connect, then 30 s for a watch's answer to begin and 5 s for a status's.
- **Status:** as on Paper, gathered inside Pumpkin's tick, so a server whose tick hangs falls silent and shows as not responding.
- **Settings** come with the agent's first answer, a tick or two after the start, since the base never waits for it. A plugin hears them through `on_settings`.
- **The menu view:** on a lobby, `menu()` gives the game modes of the panel's [menu view](../docs/local-api.md#the-menu-view) as the agent last passed them.
- **Console lines** run as console commands.
- **Drain:** a game mode's base takes no one new and sends every player to the lobby through Velocity, as on Paper. The lobby's base, started with `start_lobby`, reports 0 players at once instead, since the lobby has nowhere to send them.

The plugin calls the base from its own handlers and tasks:

```rust
base::start(&context)?;                         // last in on_load; the lobby calls base::start_lobby
let welcome = base::settings().get("welcome").cloned(); // empty until the first answer
base::on_settings(|settings| reload(settings)); // at the first answer and after every change
let modes = base::menu();                       // on a lobby: the game modes, empty until the first answer
base::phase(Some("in game"));                   // shown on the instances page
base::joinable(false);                          // takes no one new
base::send(&player, "lobby");                   // or a mode's component name
base::done();                                   // the round is over
```

## Build and test

`java/` is a Gradle build of its own, with its own wrapper, and its versions in `java/gradle/libs.versions.toml` pin the Paper and Velocity APIs to the builds that the network's servers run. `./gradlew build` there builds the libraries, such as the Paper one in `java/paper/build/libs/`, and runs the core's tests, which put a real HTTP server in place of the agent. Another Gradle build can include this one, as the network's in FF0E/chunkfleet-modules does, and its plugins then name the base by module, `io.github.ff0e.chunkfleet:base-paper` or `io.github.ff0e.chunkfleet:base-velocity`, never by a path. The base keeps its own version, in `java/paper/build.gradle.kts`; a module that packs a newer one takes a new version itself. Plugins that run the base carry the core's classes in their own jar, since neither Paper nor Velocity gives a plugin a class path of its own.

In `rust/`, `cargo build --release --locked` builds the crate on its own, and a plugin's build compiles it in. Its tests run on the machine's own target, since a WebAssembly test needs a runtime: `cargo test --target x86_64-unknown-linux-gnu`. The crate keeps its own version, in `rust/Cargo.toml`, and its `Cargo.lock` holds the same versions as the lockfiles of the plugins that compile it in.
