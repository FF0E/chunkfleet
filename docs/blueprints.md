# Blueprints and settings

A blueprint is one kind of server as a versioned package: a folder with `blueprint.toml`, `files/` with the server's config files exactly as the server gets them, with `{{placeholders}}` where values come from settings, a short `README.md`, and the source of a plugin of its own if it has one. The network's own blueprints in [FF0E/chunkfleet-blueprint](https://github.com/FF0E/chunkfleet-blueprint/tree/main/blueprints) show each role. A component is the admin's use of a blueprint in the panel, with its own settings, and its instances are the servers.

## blueprint.toml

```toml
name = "smp"            # lowercase words joined by hyphens
version = "0.2.0"       # MAJOR.MINOR.PATCH, raised with every change
platform = "paper"      # velocity, paper, purpur or pumpkin
role = "mode"           # proxy, lobby, mode or service
kept = true             # true: each instance keeps its files; false: a fresh copy at every start
memory = 4996           # MB, the default for new components
java-overhead = 900     # MB a Java server needs beyond its heap, its files' cache included, so {{heap}} is memory minus this
start = "{{java}} -Xms{{heap}}M -Xmx{{heap}}M -jar paper.jar --nogui"

[env]                   # environment variables for the server, with placeholders
SOME_VARIABLE = "{{some-setting}}"

[[download]]            # one per third party file
path = "paper.jar"      # where it goes in the instance's folder
url = "https://fill-data.papermc.io/v1/objects/..."
sha256 = "0cea5c31..."
executable = false      # true for a program, such as the Pumpkin binary

[[build]]               # one per output of the blueprint's own build, packed into the zip
path = "plugins/lobby.wasm"
from = "target/wasm32-wasip2/release/lobby.wasm"  # relative to the blueprint's folder

[settings]              # each with a default that a component can change
db-password = { secret = true, label = "Database password", help = "Shown in the panel" }  # no default, so it must be set; shown masked by the panel
round-length = { default = 300 }  # no placeholder uses it, so the server's plugin reads it live through the base
```

- Blueprint, component and setting names are lowercase words joined by hyphens, named by role, never by machine or provider. A component name may not end in `-<number>`, such as `bedwars-2`, since it could clash with an instance name, and both become server names in Velocity.
- Each blueprint follows SemVer and gets a new version whenever what it packs changes: downloads, files, start line or settings. The panel never changes an imported version, and refuses other content under a version it has.
- Unknown keys are refused, so a misspelt one shows at once, and so is a blueprint without `kept`, since a fresh instance loses its folder at every start. A default may be text, a whole number or true or false; it reaches the files as text.
- `chunkfleet pack` makes `<name>-<version>.zip` of the folder, holding `blueprint.toml`, the files and the build outputs; downloads stay an address and a SHA-256, and each agent fetches them from the vendor. Pack refuses symbolic links in `files/` and a missing build output. The panel checks a zip with the same code when it imports it, and puts its files into its store.
- Java servers run the network's JDK, which the start line names as `{{java}}`. A service other than Minecraft, such as MariaDB, gets no blueprint; its runbook says how it runs.

### Live settings

A setting that a placeholder in a text file, the start line or the environment uses applies at the next start, since the agent fills placeholders only at a start. Every other setting the blueprint declares is live: it reaches a running server's base at once through its [watch](local-api.md#the-watch), for the server's plugins to read, and a change of only live settings needs no restart, so the instances page shows no restart mark for it. There is no key for this: `chunkfleet pack` and the panel's import work it out from the files, so a setting that feeds a file can never be live by mistake, and a placeholder added for a live setting makes it a next start setting. In the example, a plugin's config file holds `{{db-password}}`, so a new password waits for a start, while `round-length` reaches the base at once.

## Settings

Every setting lives in the panel's database. An instance gets its settings in three layers, each winning over the one before:

1. the blueprint's defaults;
2. the network's values: the global settings, and the proxy's forwarding secret;
3. the component's own values.

A setting that none of them gives a value, such as a `db-password` without a default, has no value: its placeholder stops the start, the server shows as failed with "no value for {{db-password}}" on the instances page and in a notice, and it starts by itself once the value is saved. An empty default counts as no default.

| Global setting | What it holds |
|---|---|
| `jdk-url` and `jdk-sha256` | The network's JDK: the address of a `.tar.gz` from jdk.java.net and its SHA-256, both or neither. One pin serves every machine, so all machines need the same system and CPU type |
| `db-address` | The game database's host name or IP address, without a port, since LibertyBans takes the port apart |

The panel makes the forwarding secret when the proxy component is created: 26 random capital letters and digits, in the proxy's `forwarding-secret` setting, which every instance gets as `{{forwarding-secret}}`. Clearing it makes a new one, which needs every server restarted. Until the proxy component exists, a server that uses the secret waits with "no value for {{forwarding-secret}}", and starts once it exists. A change to a global setting or to the forwarding secret raises the gen of every instance, so a restart applies it.

Each component that uses the game database has its own user and password as the secret settings `db-user` and `db-password`. The panel only passes them on: the users are made in the database by hand.

A change of a component's settings changes only the settings it names. A value sets one, and an empty value or `null` clears it, so the network's value or the blueprint's default applies again. Settings left out keep their values, passwords included.

**Secrets** are the settings a blueprint marks `secret`, and the forwarding secret. They reach a server through its files or environment at start, and every answer shows them as `********`; sending the mask back keeps the stored value, so a form can return all settings as it got them. Agents get the real values. Settings reach config files as they are, unescaped, so secrets are letters and digits only, as the forwarding secret and the database runbook's passwords are.

## Ports

Each instance has a port of its own, unique on its machine only, since Velocity dials each server at its machine's [address](#addresses). By default it gets the lowest free port of the machine's range, 30066 to 30999 unless the machine was added with another. A component may pin its port with `port`, and its instances then always get that one; a pinned port allows one instance per machine. No component needs one, since Velocity learns every backend's port from the registry view.

The proxy takes its port from its `bind` setting, such as `0.0.0.0:25565`, never from the range, and listens on that setting's address, where players connect. A new pin or bind moves the live instances, which a restart applies.

## Addresses

The panel chooses one address for each machine, where Velocity dials the servers on it that take players, those of the roles `lobby` and `mode` ([architecture, section 5.3](architecture.md#53-the-registry-velocity-and-the-lobby)). Those servers listen only there, so only Velocity reaches them. For a machine, the address is:

1. on Velocity's own machine, 127.0.0.1;
2. on any other, the fixed address that the proxy's setting `backend-addresses` gives the machine, if it gives one;
3. otherwise the first address the machine's agent reported inside the proxy's setting `backend-network`;
4. otherwise none: the machine's servers stay out of the registry and the menu and listen on 127.0.0.1, and a notice names the machine and the addresses its agent reported, until the admin sets one of the two settings.

| Setting of the proxy's component | Example | What it does |
|---|---|---|
| `backend-network` | `10.0.0.0/16` | The network in which each machine's agent reported the address Velocity uses for that machine, as the machines page lists them |
| `backend-addresses` | `games-2=10.0.0.7 games-3=games-3.internal` | A fixed address for each machine named: an IP address or a host name, without a port, in pairs separated by spaces or commas. It wins over the network, but not on Velocity's own machine |

- A server listens on its machine's address when that is an IP address, and on every interface (`0.0.0.0`) when it is a host name, which a server cannot listen on. Its files get it as `{{address}}` and `{{bind}}`.
- With every server on Velocity's machine, neither setting is needed: every address is 127.0.0.1. Before the proxy's component exists, every server listens on 127.0.0.1, with no notice.
- A machine's address can change: through the two settings, through new addresses from its agent, or when Velocity moves to another machine. Each server on that machine then gets a new gen, and the registry gives Velocity the new address at once, where the server listens only after a restart. So restart the servers the instances page marks right after such a change.
- The panel refuses a `backend-network` that is not a network, such as `10.0.0.0` without its length, and `backend-addresses` it cannot read. The proxy listens on its `bind` setting's address, and servers of the role `service` on 127.0.0.1.
