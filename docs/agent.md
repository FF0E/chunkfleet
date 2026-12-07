# The agent

The agent (`chunkfleet-agent`) runs one machine's servers as the panel wants them and reports on them. It picks its mode by itself, with no setting:

- **systemd mode,** when it runs as root on a machine that booted with systemd: each instance is a systemd unit with its own user, limits and sandboxing ([architecture, section 7](architecture.md#7-isolation-and-resources)), and keeps running while the agent stops.
- **plain mode** otherwise: each instance is a child process of the agent, runs as the agent's own user, whichever it is, without limits or sandboxing, and stops with the agent. It serves development and machines without systemd.

Reports name the mode, and the panel's machines page shows it.

## The settings file

The agent reads its settings from `chunkfleet-agent.toml` in the folder it starts in, or from the file that `-config` names. The file holds the machine's token, which gives the network's secrets to whoever reads it, so only the agent's user may read it. Unknown keys stop the start, so a misspelt one shows at once.

```toml
# The panel's address.
panel = "http://127.0.0.1:8080"
# This machine's token, which the panel showed once when the machine was added.
token = "<machine token>"
# Where the agent keeps its cache, instances, logs and the last desired state and views. Relative to this file;
# /var/lib/chunkfleet-agent when left out.
data = "agent-data"
# Where the local API for this machine's servers listens: a loopback address and port, 127.0.0.1:30065 when left out.
# local-api = "127.0.0.2:30065"
```

## How it runs servers

- **Watching.** The agent asks the panel what its machine should run with a held GET, and saves each desired state as `desired.json` and the [views](local-api.md#the-views) its servers read as `views.json`. After a restart it starts its instances from those files before the panel answers, so the machine carries on while the panel is away, and a Velocity or lobby that starts then still gets its view. When the panel does not answer, the agent tries again after a random wait that grows from about 1 s to 60 s, and the instances keep running.
- **Reports.** Every report is complete: one when the agent starts, one after each change but at most once a second, and one every 10 s with the machine's load, free memory and free disk, and each server's CPU and memory, in systemd mode from its unit's cgroup without the file cache the kernel can drop at once. Each server's entry carries its base's last status, and the report carries the bases' events since the last report that got through.
- **Starting.** At every start the agent fetches what is missing into its cache, puts the files into the instance's folder with the placeholders filled ([below](#files-and-placeholders)), and runs the start line in that folder, with its output in the instance's log.
- **Changes** to settings, memory or the blueprint version apply at the next start, except a [live setting](blueprints.md#live-settings), which reaches a running server's base at once. A running instance reports the gen it started with, or a newer one that changed only live settings, so a gen below the panel's means a restart would apply a change.
- **Stopping.** A server whose base has posted a status first moves its players out ([the drain](local-api.md#the-drain)). Then, or at once for a server without a base, the agent sends SIGTERM, in systemd mode through `systemctl stop`, and SIGKILL after 5 minutes, since a server killed while it saves can lose its world.
- **Crashes.** A kept instance that ends unasked starts again after 1 s, then 2, 4 and so on up to 5 minutes; 10 minutes without a crash start the count again. The report shows the last crash with the last 50 lines of the log. A fresh instance stays crashed, and the panel replaces it; so does a fresh instance that no longer runs after an agent restart, which shows as "lost when the agent restarted", since its round is lost. A start that fails, such as a download that does not match its hash, is tried again with the same waits, or at once when the panel sends a change, such as a missing setting saved.
- **Commands.** A console line goes to the server's base through its watch, so a server without the base takes none, in either mode. Kill sends SIGKILL at once, without a drain; a kept instance then comes back as after a crash. Log sends the instance's log lines for 30 s, for [the console](panel.md#the-console).
- **Deleting** stops the instance. A fresh instance's folder and log go; a kept instance's folder stays, since it may hold a world that exists nowhere else.
- **Moving.** A kept instance that moves to another machine stops, and its folder goes through the panel to the new machine's agent, which unpacks it before the instance's first start there ([moving an instance](panel.md#moving-an-instance)).
- **A removed machine.** When the panel refuses the machine's token, as once the admin removed the machine, the agent stops every server, with a drain, and keeps their folders. It saves an empty desired state, so a restart starts none of them, and keeps asking, should the panel take the token again.
- **When the agent stops** in plain mode, its servers stop with it, without a drain, and if the agent dies they get SIGTERM, so a restarted agent never runs a second copy beside them. In systemd mode the units carry on, and the next agent adopts them.

## The data folder

The data folder is `/var/lib/chunkfleet-agent` unless the settings file names another. It holds secrets in `desired.json` and `instances/`, which only the agent's user may read. Other users may pass through it (mode 0711) to the cache, which holds nothing secret, so servers that run as their own users can read the JDK and the downloads there, but never write them.

| Path | What it holds |
|---|---|
| `desired.json` | The last desired state from the panel |
| `views.json` | The last [views](local-api.md#the-views) from the panel, which the bases of Velocity and the lobby read |
| `cache/<sha256>` | Downloads and blueprint files, each checked against its SHA-256 on arrival and kept read only |
| `cache/<sha256>.jdk/` | The network's JDK, unpacked once from the tarball with that SHA-256, which then goes |
| `instances/<name>/` | One folder per instance: the server's own files. In systemd mode the folders are elsewhere, as [below](#systemd-mode) |
| `instances/<name>.log` | The server's output, with a line from the agent at each start and end, and for each console line it passes to the base or drops. Above 10 MB it moves to `<name>.log.1` at the next start |
| `instances/<name>.files` | The files the agent put into the folder, so it can remove those a newer blueprint version drops |
| `instances/<name>.archive` | The SHA-256 of the folder the instance brought when it moved here, which the agent unpacked once |
| `instances/<name>.env` | systemd mode: the server's environment, with its token for the local API, which may hold secrets |

## Files and placeholders

- Downloads come from their vendor's address and blueprint files from the panel's store. Both are checked against their SHA-256, and a file that does not match is refused.
- Downloads, and blueprint files that are not text (a zero byte in the first 8,000 bytes, as in every jar), become symbolic links to the cache, shared read only by every instance. Never hard links: handing a folder to its server's user in systemd mode would hand the cached file over too. Only a file the blueprint marks `executable`, such as the Pumpkin binary, gets the executable bits.
- Text files get their placeholders filled and are written afresh at every start, so a hand edit on the machine lasts only until the next start. A value that must differ, as for a test, becomes a blueprint setting.
- The agent may run as root while a server owns its folder, so every write goes through Go's `os.Root`, which keeps it inside the folder, and replaces a symbolic link on its way rather than following it. A link a server planted, say to `/etc/shadow` or to a cached file, is never written through.
- Files the blueprint does not name, such as worlds and plugin data, stay untouched. A fresh instance starts from an empty folder every time.

`{{name}}` in a text file, the start line or an environment variable becomes the instance's setting of that name ([settings](blueprints.md#settings)), or one of these values, which win over a setting of the same name:

| Placeholder | Value |
|---|---|
| `{{instance}}` | The instance's name, such as `smp-1` |
| `{{component}}` | The component's name |
| `{{port}}` | The instance's [port](blueprints.md#ports) |
| `{{address}}` | The address to listen on: for the proxy the address of its bind setting; for a server that takes players, the one where Velocity dials it, or every interface (`0.0.0.0`) when that is a host name ([addresses](blueprints.md#addresses)); for the others 127.0.0.1 |
| `{{bind}}` | Address and port, such as `127.0.0.1:30066` |
| `{{memory}}` | The component's memory in MB |
| `{{heap}}` | The memory minus the blueprint's Java overhead, in MB |
| `{{java}}` | The full path of the network's `java`. The agent fetches the JDK that the global settings `jdk-url` and `jdk-sha256` pin, checks it, and unpacks it into its cache once for all instances; an entry that would land outside the folder, or pass through a symbolic link, stops the unpacking |

A placeholder without a value stops the start with an error, so a typo never reaches a config file. The start line is split at spaces before it is filled, so a value never adds or splits arguments, and no shell runs it: a program in the instance's folder starts as `./name`, and a script as `sh script.sh`. A word that fills to nothing drops out.

## systemd mode

Each instance runs as the transient unit `chunkfleet-<instance>.service`, such as `chunkfleet-smp-1.service`, which the agent starts with `systemd-run` and follows through the unit's cgroup. `systemctl status chunkfleet-smp-1` shows a server, but start and stop servers on the panel: a unit stopped by hand counts as a crash, so a kept instance comes back.

| Unit settings | What they do |
|---|---|
| `DynamicUser=yes` | The server runs as a user of its own, which systemd makes for it |
| `StateDirectory=` | The instance's folder, its only writable folder besides a private `/tmp`. It lives in `/var/lib/private/chunkfleet-agent/instances/<instance>`, which only root may enter, and systemd links it from `/var/lib/chunkfleet-agent/instances/<instance>` |
| `ProtectSystem=strict`, `ProtectHome=yes`, `PrivateTmp=yes`, `PrivateDevices=yes` | The rest of the system is read only, the JDK and the cache included, and home folders are hidden |
| `ProtectProc=invisible` | The server sees no process but its own |
| `NoNewPrivileges=yes`, an empty `CapabilityBoundingSet=`, `RestrictSUIDSGID=yes`, `RestrictNamespaces=yes`, `LockPersonality=yes`, and `ProtectKernelTunables`, `ProtectKernelModules`, `ProtectKernelLogs` and `ProtectControlGroups` | No way to gain privileges or change the kernel |
| `SocketBindAllow=tcp:<port>`, `SocketBindDeny=any` | The server may listen only on its own port |
| `MemoryMax=`, `MemorySwapMax=0` | The component's memory as a hard limit, without swap; the heap stays `{{heap}}`, below it by the blueprint's Java overhead. The limit also counts the cache of the files the server runs from, so the overhead leaves room for those as well as for the JVM's own memory, which grows with the machine's CPUs. A server whose own memory outgrows its limit is killed alone and comes back as after a crash; one that leaves too little room for its files slows down instead, rereading them all the time. The `max` line of `memory.events` in the unit's cgroup counts those rereads and stays near 0 on a healthy server |
| `CPUWeight=`, `OOMScoreAdjust=` | From the blueprint's role: Velocity and the lobby get ten times the component's `cpu_weight` (100 by default) and -500, games their `cpu_weight` and 500. So a busy CPU favours the players' path, and when the whole machine runs out of memory the kernel kills games first |
| `TimeoutStopSec=` | 6 minutes: the agent kills a server that does not stop within 5, and systemd steps in only when no agent is there, as at a shutdown |
| `After=mariadb.service` | With MariaDB on the machine, servers start after it and stop before it |
| `ExecPaths=` | systemd mounts the folder so that nothing in it can run; this lifts that, since Java libraries such as JNA unpack native libraries into the server's home |

- **File owners.** The agent writes the folder as root at each start, then gives the folder itself back to root, so that systemd hands all of it to the unit's user as the unit starts, a world copied in by hand included. systemd 257 keeps such a folder owned by `nobody` on disk and maps it to the unit's user inside, so on the host its files show as `nobody`.
- **The cache** is readable by every server and writable by none. Every folder above the data folder must let others pass, as `/var/lib` does, and the agent warns at its start when one does not, such as a `/srv/chunkfleet` with mode 0700.
- **Environment.** A unit's own settings are visible to every user of the machine, so the agent passes the environment, which may hold secrets and holds the server's token for the local API, in `instances/<instance>.env`, which only root can read. `HOME` is the instance's folder. A start line is visible to every user in both modes, so it never holds secrets.
- **Logs.** systemd appends the server's output to `instances/<instance>.log`, so the console page and crash reports work as in plain mode.
- **Agent restarts and reboots.** An agent that is killed, stopped or upgraded leaves its units running, and the next one adopts them: each unit's description carries the gen and restart counter it started with, and its environment file the token its base uses, so the base carries on. A server that took live settings since its start then shows as changed until its next restart, since the description holds only the gen it started with. Transient units are gone after a reboot; the agent starts the kept instances again from its saved desired state, also while the panel is down, and the panel replaces the fresh ones.

## The agent's unit

On a machine with systemd the agent runs from [cmd/chunkfleet-agent/chunkfleet-agent.service](../cmd/chunkfleet-agent/chunkfleet-agent.service), as the [install guide](install.md) installs it: as root, so it runs in systemd mode, with its settings in `/etc/chunkfleet-agent.toml`, which only root may read. It restarts 5 s after it ends, while its servers keep running. Go keeps its memory below 100 MiB (`GOMEMLIMIT`) under a limit of 128 MB, and `CPUWeight=10` gives it the least CPU of every part. It has no sandboxing, since as root it could do through a server's unit whatever its own unit forbade. `systemctl status chunkfleet-agent` shows it near its limit after downloads, because its cgroup counts their file cache, which the kernel drops as needed; its own memory, a few MB, is the `anon` line of its cgroup's `memory.stat`.
