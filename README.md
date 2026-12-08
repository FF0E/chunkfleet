# Chunkfleet

Chunkfleet runs a Minecraft network, a Velocity proxy, a lobby and game modes, on one machine or many, from a web panel. The panel (`chunkfleet`) holds what should run on each machine, with every setting, and serves the pages where you manage it. An agent (`chunkfleet-agent`) on each machine runs that machine's servers, each as a systemd unit with its own memory limit, and keeps them running while the panel is away.

Each server comes from a blueprint: a server template, such as the proxy, the lobby or a game mode, which a developer writes and packs as a zip. You upload blueprints to the panel and make a component of each, which is the blueprint with your settings and memory. The servers a component runs are its instances, such as `smp-1`. Our network's blueprints are in [FF0E/chunkfleet-blueprint](https://github.com/FF0E/chunkfleet-blueprint).

## What a machine needs

- Linux on x86-64, booted with systemd, with SSH access as root or as a user with sudo. These steps use Debian 13, and their commands use `sudo`; as root, leave it out.
- `curl`, for the install script: `sudo apt install curl`.
- Memory for its servers. Each component's memory is a setting, with its blueprint's default, and the panel and the agent take about 30 MB together.

Players need only the proxy's port. The panel listens on 127.0.0.1 unless you choose otherwise, and you reach its pages through an SSH tunnel, so it needs no firewall rule.

## Install

The [install script](scripts/install.sh) installs the panel or the agent, starts it and shows where it listens. On the machine that runs the panel, run it twice: for the panel, then, once you have added the machine on the panel, for the agent. A further machine needs only the agent, as under [More machines](#more-machines).

```bash
curl -fsSL https://raw.githubusercontent.com/FF0E/chunkfleet/main/scripts/install.sh | sudo sh
```

It asks:

1. **Panel or agent.**
2. **The program's file:** its direct link, where Enter takes the file from the latest [release](https://github.com/FF0E/chunkfleet/releases), or the path of a file on the machine. Each release carries the panel as `chunkfleet-linux-amd64` and the agent as `chunkfleet-agent-linux-amd64`, so a given version's agent has a link such as `https://github.com/FF0E/chunkfleet/releases/download/v1.2.0/chunkfleet-agent-linux-amd64`.
3. **The folder to install it in,** where Enter takes `/usr/local/bin`. Whatever the file is called, the program is `chunkfleet` or `chunkfleet-agent` there, and its systemd unit runs it from there.
4. **Its settings,** at the first install only, as the next two sections show. An upgrade keeps them.

Arguments answer the questions in the same order, and the script asks those left out, such as `sudo sh install.sh agent FILE` with the script on the machine, or `sudo sh -s panel` in place of `sudo sh` after the pipe.

## Start the panel and log in

Run the install script for the panel. At the first install it asks where the panel listens, an address and port, where Enter takes `127.0.0.1:8080`, which only the machine itself reaches. It then makes the panel's folder with its bootstrap file, makes the admin token and shows it, only this once, and starts the panel. Copy the token and keep it safe, since it opens the panel.

Last, it shows where the panel listens: on every address, such as `0.0.0.0:8080`, the machine's addresses with the port, and on 127.0.0.1 the command for a tunnel to the panel, which you run on your computer:

```bash
ssh -L 8080:127.0.0.1:8080 you@MACHINE
```

Then open http://127.0.0.1:8080 in your browser and log in with the admin token. Notices at the top of every page show problems until they clear.

## Add a machine and start its agent

On the Machines page, add the machine, such as `main`. The panel shows its token once, as a line for the agent's settings file. Copy it, and run the install script on the machine for the agent. At the first install it asks for the panel's address, where Enter takes `http://127.0.0.1:8080`, the panel on the same machine, and for that line, which it does not show as you paste it. Paste it there rather than give it as an argument, which sudo writes to its log. The script writes the agent's settings file, which only root may read, starts the agent, and shows the panel it connects to.

The Machines page now shows the machine online, in systemd mode.

## Run the servers

For our network, continue with its [deploy guide](https://github.com/FF0E/chunkfleet-blueprint/blob/main/README.md#2-the-database) at its database step: it sets up MariaDB, then takes these steps for our servers. Any network takes the same steps on the panel's pages:

1. **Settings:** the network's JDK, which every Java server runs, as the address of a `.tar.gz` from jdk.java.net with its SHA-256, and the game database's address.
2. **Blueprints:** upload the blueprints' zips.
3. **Components:** create one for each server, the proxy's first, since it makes the secret the other servers need. A server whose setting has no value, such as a database password, waits with a notice that names the setting until you save it on the component's page.

Within a few minutes the agent fetches the JDK and the servers' downloads, checks each against its SHA-256, and starts the servers. The Instances page shows them running, each with its console.

## More machines

On each further machine, add the machine and start its agent as above, with the panel's address on the private network between the machines. The panel must listen there too: set `listen` in its bootstrap file to its address on that network, such as `10.0.0.1:8080`, and restart it with `sudo systemctl restart chunkfleet`. Then use that address in place of 127.0.0.1 for your tunnel, and as `panel` in the settings file of the agent on the panel's machine, and restart that agent with `sudo systemctl restart chunkfleet-agent`. The agents' requests carry the network's secrets over plain HTTP, so the panel warns about an agent that reaches it from a public address, unless TLS covers the way, such as nginx in front of the panel with `proxy_set_header X-Forwarded-Proto $scheme;`.

Velocity dials the servers on other machines at the address that the proxy component's setting `backend-network` or `backend-addresses` gives each machine, which belongs on the private network too, since that traffic is unencrypted. Until a machine has such an address, a notice names it.

## Where things are

| Path | What it holds |
|---|---|
| `/usr/local/bin/` | The programs `chunkfleet` and `chunkfleet-agent`, unless you chose another folder at the install |
| `/var/lib/chunkfleet/` | The panel's folder, which only root may read: the bootstrap file `chunkfleet.toml`, the database `chunkfleet.db` with every setting and password, and the blueprint files in `files/` |
| `/etc/chunkfleet-agent.toml` | The agent's settings: `panel`, the panel's address, and `token`, the machine's token |
| `/var/lib/chunkfleet-agent/` | The agent's folder: its downloads, and each server's folder and log in `instances/` |
| `/var/lib/chunkfleet-agent/instances/<instance>.log` | A server's output, such as `smp-1.log` |

The panel and the agent are the units `chunkfleet` and `chunkfleet-agent`, and each server is a unit named after it, such as `chunkfleet-smp-1`. `systemctl status` shows them, and `journalctl -u chunkfleet -u chunkfleet-agent` the panel's and the agent's own output. Start and stop servers on the panel: the agent counts a server stopped with `systemctl` as crashed, and starts a kept one again.

To replace a lost admin token, run `sudo chunkfleet reset-admin-token -config /var/lib/chunkfleet/chunkfleet.toml`, which shows the new one. The old one stops working at once, which logs every browser out.

## Upgrade

- **Chunkfleet:** on each machine, run the install script again for each program it has, with the same folder. It replaces the program and its unit, keeps its settings and restarts it. The servers keep running, and the new agent takes them over.
- **A blueprint:** upload its new version on the Blueprints page, choose it on the component's page, and restart the component's servers on the Instances page, which marks the servers that a restart would change.
- **The JDK:** set the new one on the Settings page, then restart the Java servers.

## Development

To build Chunkfleet from source, run it on your own computer or change it, see [development](docs/development.md).
