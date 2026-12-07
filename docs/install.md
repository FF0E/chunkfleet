# Install

How to install the panel and an agent on one Debian 13 machine. The panel and the agent are systemd units, and the agent runs each server from its blueprint as a unit of its own, which keeps running while the panel or the agent is stopped ([the agent](agent.md)). The commands use `sudo`; as root, leave it out. To run the programs on your own computer without systemd, see [development](development.md).

## Before you start

- A Debian 13 x86-64 machine with SSH access as root or as a user with sudo, with memory for the servers it will run ([deployment shapes](architecture.md#9-deployment-shapes)).
- `curl` on the machine, for the install script and the API: `sudo apt install curl`.

The panel listens only on 127.0.0.1 here, so it needs no firewall rule, and its pages are reached through an SSH tunnel, as in [daily work](#daily-work).

## 1. The programs and their units

On the machine, run the [install script](../scripts/install.sh):

```bash
curl -fsSL https://raw.githubusercontent.com/FF0E/chunkfleet/main/scripts/install.sh | sudo sh
```

It asks for the link of a release's archive, `chunkfleet-linux-amd64.tar.gz`, where Enter takes the latest [release](https://github.com/FF0E/chunkfleet/releases). It installs the panel `chunkfleet`, which carries its web app, and the agent `chunkfleet-agent` in `/usr/local/bin`, and their units in `/etc/systemd/system`. It reloads systemd but starts nothing. The question also takes the path of an archive on the machine, and `sudo sh -s -- LINK` in place of `sudo sh` above gives the link or path without the question.

To build from source instead, run `make release` on your computer, which packs the same archive into `dist/` ([README](../README.md#releases)). Then, from your computer, in the repository folder:

```bash
scp dist/chunkfleet-linux-amd64.tar.gz scripts/install.sh you@MACHINE:
```

On the machine, in your home folder:

```bash
sudo sh install.sh chunkfleet-linux-amd64.tar.gz
```

## 2. Start the panel

The panel runs as root inside its unit's sandbox ([the panel's unit](panel.md#the-panels-unit)). Its data folder, `/var/lib/chunkfleet`, holds its bootstrap file, its database with every password, and the blueprint files. Make the folder, write the bootstrap file so the panel listens only on 127.0.0.1, make the admin token, and start the panel:

```bash
sudo install -d -m 700 /var/lib/chunkfleet
printf 'listen = "127.0.0.1:8080"\ndatabase = "sqlite:chunkfleet.db"\nfiles = "files"\n' | sudo tee /var/lib/chunkfleet/chunkfleet.toml
sudo chunkfleet reset-admin-token -config /var/lib/chunkfleet/chunkfleet.toml
sudo systemctl enable --now chunkfleet
```

The third line shows the admin token, only this once. Copy it. If it is lost, the same line makes a new one, and the old one stops working at once. `systemctl status chunkfleet` shows the panel running.

The steps below talk to the panel's API with the admin token. They also work on the panel's pages, opened as in [daily work](#daily-work).

```bash
read -rs TOKEN   # paste the admin token, then press Enter
api() { curl -s -H "Authorization: Bearer $TOKEN" "$@"; }
```

## 3. Add the machine and start the agent

```bash
api -d '{"name":"main"}' 127.0.0.1:8080/v1/machines
```

The answer holds the machine's token, shown only this once. Put it in the agent's [settings file](agent.md#the-settings-file), which only root can read, and start the agent:

```bash
read -rs MTOKEN   # paste the machine token, then press Enter
(umask 077; printf 'panel = "http://127.0.0.1:8080"\ntoken = "%s"\n' "$MTOKEN" | sudo tee /etc/chunkfleet-agent.toml >/dev/null)
unset MTOKEN
sudo systemctl enable --now chunkfleet-agent
```

The agent runs as root, so it runs in systemd mode, and keeps its data in `/var/lib/chunkfleet-agent`. `api 127.0.0.1:8080/v1/machines` now shows the machine `"online":true`, with `"mode":"systemd"` among its facts.

## 4. The network

The panel now runs whatever blueprints you give it:

1. **The network's settings:** the JDK that Java servers run, as the address of a `.tar.gz` from jdk.java.net and its SHA-256, and the game database's address ([global settings](blueprints.md#settings)). On the Settings page, or with `api -X PATCH -d '{"jdk-url":"URL","jdk-sha256":"SHA","db-address":"127.0.0.1"}' 127.0.0.1:8080/v1/settings`.
2. **The blueprints:** the zips that `chunkfleet pack` makes. On the Blueprints page, or with `api --data-binary @smp-1.0.0.zip 127.0.0.1:8080/v1/blueprints` for each.
3. **The components:** the proxy's first, since it makes the forwarding secret the other servers need, then one for each server. On the Components page, or with `api -d '{"name":"smp","blueprint":"smp","version":"1.0.0"}' 127.0.0.1:8080/v1/components` ([the API](panel.md#api)). A server whose setting has no value, such as a database password, waits with a notice that names it until the value is saved.

Within a few minutes the agent fetches the JDK and the downloads, checks every SHA-256 and starts the servers, each as its own unit. `api 127.0.0.1:8080/v1/instances` shows each with `"state":"running"`, and `systemctl list-units 'chunkfleet*'` shows the panel, the agent and the servers, such as `chunkfleet-smp-1.service`. Our network's [deploy runbook](https://github.com/FF0E/chunkfleet-blueprint/blob/main/docs/deploy.md) does these steps for its servers.

## Daily work

Daily work happens on the panel's pages. From your computer, open a tunnel to the panel with `ssh -L 8080:127.0.0.1:8080 you@MACHINE`, open http://127.0.0.1:8080 in your browser, and log in with the admin token. [Notices](panel.md#web-pages) at the top of every page show problems until they clear. The API, with `api` from step 2, stays for scripts and for what the pages cannot do.

| What | On the pages | With the API or on the machine |
|---|---|---|
| Stop, start or restart a server | Instances: the buttons in its row | `api -X POST 127.0.0.1:8080/v1/instances/smp-1/stop`, or `start` or `restart` at the end |
| See a server's output | Instances: its name opens its console | `sudo tail -f /var/lib/chunkfleet-agent/instances/smp-1.log` |
| Run a console command | Instances: its name opens its console, with a field below the output | `api -d '{"op":"console","line":"list"}' 127.0.0.1:8080/v1/instances/smp-1/commands` |
| Change a component's setting | Components: open the component, edit the field, save. A setting marked "applies at the next start" needs a restart of its server, which the Instances page marks; a live one, such as the SMP's `max-players`, needs none. An empty field takes the network's value or the blueprint's default, shown in grey | `api -X PATCH -d '{"settings":{"db-password":"NEW"}}' 127.0.0.1:8080/v1/components/smp`, then a restart if the setting applies at the next start |
| Change the network's JDK or database address | Settings | `api -X PATCH` with the settings to `127.0.0.1:8080/v1/settings`, as in step 4 |
| Run a mode on demand | Components: on the page of a component whose blueprint is fresh, set Instances ready and Instances at most | `api -X PATCH -d '{"ready":1,"instances":3}' 127.0.0.1:8080/v1/components/pumpkin-mode` |
| Add a machine | Machines: add it, and copy the token it shows once into the new agent's settings file | As in step 3 |
| Move a kept server, such as the SMP, to another machine with its world | Instances: Move in its row, then the machine's name. Its old folder stays on the old machine until you remove it | `api -d '{"machine":"games"}' 127.0.0.1:8080/v1/instances/smp-1/move` |
| Remove a machine | Machines: Remove in its row. Its servers stop and their folders stay on it; move a kept server off it first to keep using its world | `api -X DELETE 127.0.0.1:8080/v1/machines/games` |
| See how the units do | | `systemctl status chunkfleet chunkfleet-agent chunkfleet-smp-1`, and the panel's and the agent's own output with `journalctl -u chunkfleet -u chunkfleet-agent` |

[The agent](agent.md#how-it-runs-servers) says how the servers behave on a crash, on a reboot, while the panel is away, and when stopped by hand with `systemctl`, which the agent counts as a crash.

## Upgrades

- **A new blueprint version:** upload its zip on the Blueprints page, choose the new version on the component's page, save, and restart its server on the Instances page. With the API: import the zip as in step 4, then `api -X PATCH -d '{"version":"1.0.1"}' 127.0.0.1:8080/v1/components/smp`, then `restart` as above.
- **The network's JDK:** set its new address and SHA-256 on the Settings page or as in step 4, then restart the Java servers.
- **The panel and the agent:** run the install script again as in step 1, then `sudo systemctl restart chunkfleet chunkfleet-agent`. The servers keep running, and the new agent takes them over.
