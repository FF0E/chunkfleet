# Testing stage one on a real machine

Section 12 of the design says stage one is done when seven checks pass on a real machine. This is the list for the owner, in order, with what to look for. The build sandbox ran most of them already (see the last section); what it could not do is marked **owner only**.

What is needed: a machine with a current Debian or Ubuntu (4 CPUs and 8 GB hold all modules as they come), a domain on Cloudflare, a Minecraft account, and for check 7 a second machine.

## 1. One command installs the core, one pasted command adds a node

```bash
curl -fsSL https://github.com/FF0E/chunkfleet/releases/download/test/install-core.sh | sudo bash
```

Look for: every step shows what it does, PostgreSQL's packages and the two databases included; the admin password comes last, once; `systemctl status chunkfleet-core` is active.

Then, in Cloudflare's dashboard, make a tunnel, run the connector command it shows on the machine, and give the tunnel the public hostname `panel.example.net` with the service `http://127.0.0.1:8740`. Look for: `https://panel.example.net` shows the sign in page and takes the password. The panel opens on the steps to a network.

Then on Nodes, add `node-1`, copy the command, and run it on the same machine as root. Look for: the node turns Online within seconds, and its card says that it calls the core at `http://127.0.0.1:8740`, directly, and has a memory budget of the machine's memory less 1 GB, both without anything set by hand. Settings lists how the parts connect, with these addresses.

**Owner only:** the Cloudflare Tunnel, and signing in through it.

## 2. The modules start without hand edits

On Modules, choose Import from addresses and paste the seven links from [chunkfleet-modules](https://github.com/FF0E/chunkfleet-modules), all at once. The lobby module becomes the lobby by itself. On each module's page switch it on, Velocity first; with one node there is no node to choose. Look for: within a few minutes (Paper and Folia are prepared once, which takes about a minute each) every server shows Running on Instances, and the notices are gone. Nothing is edited on the node by hand.

## 3. A real account joins and moves around

Connect a Minecraft 26.3 client to the machine's address on port 25565; the page of the Velocity server shows the machine's addresses. Look for: you arrive in the lobby, a small platform in the void, with a compass. Right click the compass: a chest menu shows the four SMPs. Click each: you arrive on that SMP. `/lobby` brings you back each time.

**Owner only:** a real account. Velocity checks accounts with Mojang (`ONLINE_MODE` is true by default); the sandbox used an offline client with it switched off.

## 4. The core can stop; the node can reboot

1. `sudo systemctl stop chunkfleet-core`. Look for: players stay on their server, can still move with the menu and `/lobby`, and new players still join.
2. With the core still stopped, reboot the machine. Look for: after the boot, within about a minute, Velocity, the lobby and the SMPs run again, and players can join and move between them.
3. `sudo systemctl start chunkfleet-core`. Look for: the node turns Online again and the notices clear by themselves.

Also try `sudo systemctl stop chunkfleet-agent`: players notice nothing, and the servers keep running.

## 5. A world survives

On the Paper SMP build something, then:
1. Press Restart on its page. Look for: the log on that page follows the server as it stops and starts, and after it is back, the build is there.
2. Upload a changed `smp-paper.zip` (`./zip.sh smp-paper` in chunkfleet-modules makes one), make it active, and Restart. Look for: the build is there. A new version replaces only the managed paths and the files with placeholders, so change one of those to see it arrive (the LuckPerms layer's configuration, for one); a change elsewhere, such as the motd in `server.properties`, does not reach an existing world, by design.
3. Switch it off, then on, both from the server's own page. Look for: while it is off, the page stays, shows its last log, and offers Switch on. Afterwards the build is there.

## 6. The panel shows what runs, and why something ended

Look for: Nodes shows `node-1` with its use; Modules shows all seven, and each module's page its pinned build; Instances shows every server with its state, players, memory against its limit and age, the worlds on Paper and Fabric also with 20 ticks a second, and on a phone the whole list fits one screen.

For a slow world: let several players fly through new land on the SMP on Fabric, which has the least memory. Look for: its ticks fall below 20, and below 15 its badge reads Slow and a notice says so.

For the memory kill: give a test module a memory limit it cannot keep, such as `memory = "1G"` and `heap = "900M"` in a copy of `smp-paper/module.toml` under a new name, upload it, switch it on. Look for: on Instances its last end reads "Killed for using too much memory", the notices say so, and its history shows `out_of_memory`.

**Owner only:** the memory kill reason. The build sandbox runs an older cgroup layout, where systemd cannot tell a memory kill from any other kill, so there it reads "signal: killed". On a current Debian or Ubuntu (cgroup v2) systemd reports `oom-kill`.

## 7. A second node

On a second machine, add `node-2` on Nodes and run its command there. Move the lobby and two SMPs to `node-2`: switch each off, choose `node-2`, switch it on (each starts a fresh world there; the old world stays on `node-1`). Look for: the panel warns that Velocity cannot reach servers on a local game address, and that a server with LuckPerms looks for the database on its own machine. Follow the README's section on several machines: give `node-2` a game address that the first machine can reach, open its port range for the first machine only, let PostgreSQL listen on the private address, and set `PG_HOST` to it. Look for: the warnings go, and checks 3 to 5 pass again with the servers on `node-2`. Then move Velocity to `node-2` in the same way and join through the second machine.

On either machine, `ls -l /opt/chunkfleet/persistent` shows that every server's folder belongs to a user of its own.

**Owner only:** a second physical machine and the network between the two.

## 8. Settings and controls

1. On the page of `smp-paper` set a core limit and a priority. Look for: the instance's page shows them within seconds, and nobody is disconnected.
2. Change its memory, player limit and difficulty. Look for: the page says that a restart is due, and after it the new values count.
3. With two players online, open the SMP's instance and bring one of them there from the lobby. Then send them back, move them to another SMP, message them and kick them.

## What the build sandbox ran

The sandbox had no systemd of its own, so the tests ran under a systemd booted as PID 1 of its own namespace on the same machine. Recorded results are in `OPEN-POINTS.md`; in short:

| Check | Sandbox result |
|---|---|
| 1 | Passed without Cloudflare: the piped command installed the core with its own PostgreSQL databases, and the panel's command added the node. |
| 2 | Passed: seven modules uploaded through the API, servers switched on, every server ran without hand edits. |
| 3 | Passed with an offline client: lobby, chest menu, all four SMPs, `/lobby`. |
| 4 | Passed: with the core stopped, players moved between servers; after a simulated reboot with the core still stopped, every server came back and a player joined and moved; with an agent stopped, its servers ran on. |
| 5 | Passed: a world survived a restart, a new version of its module, and off and on. |
| 6 | Passed except the memory kill reason, which this sandbox's cgroup layout cannot show. |
| 7 | Passed with a second systemd on the same machine standing in for a second node, under another machine name and behind a stand in for the public address. Velocity moved there too, and a client joined through it. |
| 8 | Passed with two offline clients. |
