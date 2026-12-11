# Chunkfleet

Chunkfleet runs a Minecraft network, a Velocity proxy, a lobby and game modes, on one machine or many, from a web panel. The panel (`chunkfleet`) holds what should run on each machine, with every setting, and serves the pages where you manage it. An agent (`chunkfleet-agent`) on each machine runs that machine's servers, each as a systemd unit with its own memory limit, and keeps them running while the panel is away.

Each server comes from a module: one complete kind of server, such as the proxy, the lobby or a game mode, with its own files, plugin and settings, which a developer writes and packs as a zip. You upload modules to the panel, or import them from their links, and make a component of each, which is the module with your settings and memory. The servers a component runs are its instances, such as `smp-1`. Our network's modules are in [FF0E/chunkfleet-modules](https://github.com/FF0E/chunkfleet-modules).

## What a machine needs

- Linux on x86-64, booted with systemd, with SSH access as root or as a user with sudo. These steps use Debian 13, and their commands use `sudo`; as root, leave it out.
- `curl`, for the install script: `sudo apt install curl`.
- Memory for its servers. Each component's memory is a setting, with its module's default, and the panel and the agent take about 30 MB together.

Players need only the proxy's port. The panel listens on 127.0.0.1 unless you choose otherwise, and you reach its pages through an SSH tunnel, so it needs no firewall rule.

## Install

The [install script](scripts/install.sh) installs, upgrades and uninstalls the panel and the agent. Run it on each machine, with the same command each time:

```bash
curl -fsSL https://raw.githubusercontent.com/FF0E/chunkfleet/main/scripts/install.sh | sudo sh
```

It shows what the machine has and asks by number what to do. On the first machine, choose 1, **Install the panel**, and keep the agent it offers, so the machine runs servers too. The script downloads both programs from the latest [release](https://github.com/FF0E/chunkfleet/releases), then asks for:

1. **The folder to install them in,** where Enter takes `/usr/local/bin`. The programs are `chunkfleet` and `chunkfleet-agent` there, and their systemd units run them from there.
2. **Where the panel listens,** by number: on `127.0.0.1:8080`, the default, which only the machine itself reaches; on port 8080 of every address; or on an address and port you give, such as the machine's address on a private network.
3. **The machine's name** on the panel, where Enter takes `main`.

The script writes the panel's bootstrap file, makes the admin token, adds the machine to the panel and writes the agent's settings with its token, which only root may read. Then it starts both programs and shows the admin token, only this once. Copy it and keep it safe, since it opens the panel.

The first argument `panel`, `agent` or `uninstall` skips the first question, such as `sudo sh install.sh agent` with the script on the machine, or `sudo sh -s agent` in place of `sudo sh` after the pipe.

## Log in

Last, the install script shows where the panel listens: on every address, the machine's addresses with the port, and on 127.0.0.1 the command for a tunnel to the panel, which you run on your computer:

```bash
ssh -L 8080:127.0.0.1:8080 you@MACHINE
```

Then open http://127.0.0.1:8080 in your browser and log in with the admin token. The Machines page shows the machine online, in systemd mode, and notices at the top of every page show problems until they clear.

## Run the servers

For our network, continue with its [deploy guide](https://github.com/FF0E/chunkfleet-modules/blob/main/README.md#2-the-database) at its database step: it sets up MariaDB, then takes these steps for our servers. Any network takes the same steps on the panel's pages:

1. **Settings:** the network's JDK, which every Java server runs, as the address of a `.tar.gz` from jdk.java.net with its SHA-256, which **Fill in the newest JDK** finds for you, and the game database's address.
2. **Modules:** upload the modules' zips, or import each from its link, such as a zip on a GitHub release's page.
3. **Components:** create one for each server, the proxy's first, since it makes the secret the other servers need. A server whose setting has no value, such as a database password, waits with a notice that names the setting until you save it on the component's page.

Within a few minutes the agent fetches the JDK and the servers' downloads, checks each against its SHA-256, and starts the servers. The Instances page shows them running, each with its console.

To take a mode out of the network, close it on its component's page: it leaves the lobby's menu at once and takes no new players, its running rounds finish, and its other servers stop. Open brings it back. Remove then deletes the component, and stops any server it still runs, its players going to the lobby first; the module stays on the Modules page, to be used again.

## More machines

On the Machines page, add the machine, such as `game-1`. The panel shows its token once, in a command that installs the agent. Check the panel's address in it, where the new machine reaches the panel, such as `http://10.0.0.1:8080` on the private network between the machines, then copy the command and run it on the machine. It asks nothing: it downloads the agent, writes its settings file, which only root may read, starts the agent and shows the panel it connects to. Run on a machine whose agent is installed already, as after the machine was added again, it upgrades the agent and gives it the new settings.

The install script works without the command too: run it on the machine and choose 2, **Install an agent**. It asks for the folder, as above, for the panel's address, and for the token, which it does not show as you paste it; the token alone or the whole line works.

The panel must listen on that network too. Choose its address there when you install the panel, or set `listen` in its bootstrap file to it, such as `10.0.0.1:8080`, and restart it with `sudo systemctl restart chunkfleet`. Then use that address in place of 127.0.0.1 for your tunnel, and as `panel` in the settings file of the agent on the panel's machine, and restart that agent with `sudo systemctl restart chunkfleet-agent`. The agents' requests carry the network's secrets over plain HTTP, so the panel warns about an agent that reaches it from a public address, unless TLS covers the way, such as nginx in front of the panel with `proxy_set_header X-Forwarded-Proto $scheme;`.

Velocity dials the servers on other machines at the address that the proxy component's setting `backend-network` or `backend-addresses` gives each machine, which belongs on the private network too, since that traffic is unencrypted. Until a machine has such an address, a notice names it.

## Where things are

| Path | What it holds |
|---|---|
| `/usr/local/bin/` | The programs `chunkfleet` and `chunkfleet-agent`, unless you chose another folder at the install |
| `/var/lib/chunkfleet/` | The panel's folder, which only root may read: the bootstrap file `chunkfleet.toml`, the database `chunkfleet.db` with every setting and password, and the module files in `files/` |
| `/etc/chunkfleet-agent.toml` | The agent's settings: `panel`, the panel's address, and `token`, the machine's token |
| `/var/lib/chunkfleet-agent/` | The agent's folder: its downloads, and each server's folder and log in `instances/` |
| `/var/lib/chunkfleet-agent/instances/<instance>.log` | A server's output, such as `smp-1.log` |

The panel and the agent are the units `chunkfleet` and `chunkfleet-agent`, and each server is a unit named after it, such as `chunkfleet-smp-1`. `systemctl status` shows them, and `journalctl -u chunkfleet -u chunkfleet-agent` the panel's and the agent's own output. Start and stop servers on the panel: the agent counts a server stopped with `systemctl` as crashed, and starts a kept one again.

To replace a lost admin token, run `sudo chunkfleet reset-admin-token -config /var/lib/chunkfleet/chunkfleet.toml`, which shows the new one. The old one stops working at once, which logs every browser out.

## Upgrade

- **Chunkfleet:** run the install script again on each machine. On the panel's machine, 1 upgrades the panel and its agent together, and elsewhere 2 upgrades the agent. It downloads the latest release, keeps the folder and the settings, restarts the programs and shows the versions before and after. The servers keep running, and the new agent takes them over.
- **A module:** upload its new version on the Modules page, choose it on the component's page, and restart the component's servers on the Instances page, which marks the servers that a restart would change.
- **The JDK:** on the Settings page, **Fill in the newest JDK** and save, then restart the Java servers.

## Uninstall

Run the install script and choose 3, **Uninstall**, then the panel, the agent or both. Uninstalling the agent stops the machine's servers, so remove the machine on the Machines page too. The script stops the programs and removes them with their units, and asks before it deletes any data: for the agent, its settings and `/var/lib/chunkfleet-agent`, with every server's files and worlds; for the panel, `/var/lib/chunkfleet`, with its database. A later install uses again whatever it kept.

## Development

To build Chunkfleet from source, run it on your own computer or change it, see [development](docs/development.md).
