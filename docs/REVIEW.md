# The review of 24 December 2026

Every part of the system was read, every page of the panel was used the way an owner uses it, a network was set up from nothing, and a running one was updated. This file says what that found, what was changed, and what is left for the owner to decide.

## The short answer

**The design holds.** The split into core, agent, bridge and lobby plugin is right, and no part had to move. Nothing was found that could lose a world or let a stranger in.

**Seven faults had been missed.** None was dramatic, but most would have confused an owner in the first week. All are fixed.

**The code lost what it did not need.** Everything that only kept older versions working is gone, and so is what only stage two can use. GitHub now checks the form of the code and runs every test before it publishes anything.

**The panel takes fewer steps.** Seven imports became one, a single node is chosen by itself, and the list of servers fits one phone screen.

**Five things are for the owner to decide.** They stand near the end. Backups and bans matter most.

## What had been missed

| What happened | What happens now |
|---|---|
| The history showed the end of a run again after every restart of the core, so one crash looked like several. | Every end is kept once. The doubled lines are gone. |
| After a reboot, and for every server that was switched off, the panel warned that Velocity could not reach it and pointed at a closed firewall. | The warning shows only for a server that should be running. |
| The page of a server that was switched off showed no state and no log, and every button was grey. It could not be switched on from there. | The page stays useful: it shows the last log and offers Switch on. |
| Adding the first node closed the window with its install command before the command could be copied. The results of the first import vanished the same way. | Both windows stay open. |
| A removed node left its servers behind in the records. A module from it could be switched on and then never started, and its servers' keys to the core kept working. | Removing a node ends its servers. Such a module starts fresh on the node it gets next, and the panel says so before the node is removed. |
| Java came from one service only. That service was down during the test, and a new network could not start a single Java server until it came back. | When the service fails, the core takes the same file and its checksum from the makers' releases on GitHub. |
| On ARM machines whose memory comes in 16 KB pages, a Raspberry Pi 5 for one, the panel would have shown a quarter of the memory a server really uses. | The agent asks the machine for its page size. |

Three smaller things were put right on the way. A new node got a memory budget of 8 GB whatever the machine had, so a small machine could promise more than it owns; the budget is now the machine's memory less 1 GB. Two settings changed together could be saved half; they are saved together or not at all. And the address in a node's install command is now checked before it goes into the script.

## What became simpler

The owner's rule is to always run the newest version of every part. Three things in the code worked against that rule, or waited for something that does not exist yet, and they are gone.

**Names from before 22 December.** The core, the agent, the bridge and the lobby plugin each still spoke the old names next to the new ones, so that old and new programs could talk. Every part now speaks one form. After an update the panel says what must restart.

**A second way to run the agent.** It could read its list from a file instead of from the core. That was a helper for the first days of the build, and nothing used it any more.

**Parts for stage two.** The modules a node accepts and the closing of a module were in the database, the API and the Nodes page, but only the scheduler of stage two can use them. They return with it. Three unused parts of the panel and four of the core were removed as well.

One thing looked defensive and stays: the core reads the modules from the database again every ten seconds for Velocity, although it also does so after every change. That costs next to nothing and repairs a missed change by itself.

## Structure and habits

**Files by job.** The agent's main file had 1,056 lines and held the whole life of a server. It is five files now: looking, talking to the core, acting, and cleaning up, with the loop that joins them. The panel's API had 776 lines in one file and has one file for each subject. Each part of the core that needed the modules asked the database in its own way; now one place asks, once.

**One copy of each rule.** The core and the agent each had their own code for reading `${NAME}` values and for checking file names. Both now use the same code from the messages crate, so they can never disagree. Both install scripts lie in `scripts/`.

**A standard form.** Rust is formatted by rustfmt and the pages by Prettier, with lines of at most 120. Before, 333 lines of Rust were longer. clippy, Rust's checker for likely mistakes, had 12 remarks; they are settled, and any new one stops the build. `rust-toolchain.toml` names the exact Rust, so GitHub and a developer's machine build with the same one.

**Checks that run by themselves.** The 56 Rust tests ran only when somebody remembered to run them. GitHub now runs the format checks, clippy, all 64 tests and a check of the shell scripts before it builds, and publishes nothing when one fails. One of the new tests starts the core against a real database and walks through the API, from the first sign in to the last removal. The first build with the checks took nine and a half minutes, since nothing was stored yet for the new Rust. The next one took four, where a build without checks took two.

**Notes for whoever maintains it.** `CLAUDE.md` at the top says where things are, which checks to run, and the rules of the code.

## The panel

The pages were used as an owner would use them, on a wide screen and on a phone.

**Instances.** The list is flat, uses the names players see, and shows each server's memory against its limit. Six servers fit one phone screen, where the page was about twelve screens long. The history is folded away until asked for.

**A server's page.** It works while the server is off. The buttons fit what the server does: Switch on when it is off, Restart and Switch off while it starts, everything once it runs. The log follows the server while the page is open, and it arrives faster, since the agent answers a question from the core at once instead of with its next call. The page names the folder of the world. The allowlist can be seen, not only changed.

**Notices.** Each leads to the page of the server, module or node it is about. A command to run on a machine stands beside its notice, ready to copy. Two new ones warn of a disk that runs full, and of a server address that other machines cannot reach.

**Modules.** Several links can be pasted at once and in any order. A module's settings stand in the order its maker wrote them. A module that came from a link can look there for a new version with one button, and a version that is not active can be removed.

**Nodes and Settings.** A node's card offers the machine's own addresses to choose from, shows sizes in GB, and gives the update command when its agent is of another build than the core. On Settings a value can be changed without typing its name again.

## What players see

The lobby's compass is named "Servers (right click)", so a new player knows what to do with it. The menu says "3 playing", "Full, 3 playing" or "Not running right now" for each server. A player who cannot be sent somewhere used to read "No game is free right now" in every case. Now the message names the server as the menu does, and says whether it is full or not running.

## A first setup

A network was set up on an empty machine, with the commands an owner uses. Besides the two faults in the table above, this is what changed for a new owner:

1. The panel opens on the steps to a network, the node first.
2. A node on the core's own machine finds the core by itself. Before, two addresses had to be typed by hand.
3. All seven module links go in at once. Before, they went in one by one, and `common-paper` had to come first.
4. With one node there is nothing to choose: every module takes it.

After the lobby was chosen on Settings, six switches started six servers, and a real Minecraft client joined, went to the SMP on Paper through the menu and came back with `/lobby`.

## What this update asks of a running network

1. **Copy the databases first.** The update changes them, and an older core cannot read them afterwards. `sudo -u postgres pg_dumpall > all.sql` on the core's machine is enough.
2. **Run the update commands** from the README. In the test this took two seconds, and all six servers kept running.
3. **Every server then says once that a restart is due.** Nothing is wrong: the mark behind that message is made in a new way. Restart each server when it suits.
4. **Restart Velocity soon,** so that it takes the new bridge. A Velocity or a lobby that still runs a program from before 22 December must be restarted right away, since nothing speaks the old names any more.
5. **Take the new lobby.** On the lobby module's page press Look for a new version, make it active, and restart the lobby. That brings the new compass and menu.

## What is left for the owner to decide

| What | Why it matters | A way forward |
|---|---|---|
| Backups | Chunkfleet makes none. The README now says what to copy and how, but nothing does it by itself, and a dead disk would take the worlds with it. | Let the agent copy every world to another machine each night. This is worth building before real players build things. |
| Bans | The panel can kick a player from the network and manage a server's allowlist, but it cannot ban anybody from the whole network. The design leaves that to a plugin, and the modules include none. | Put a ban plugin into the Velocity module. Its commands then work from the panel's Run a command. |
| Servers that can read each other | All servers of a machine run as the same user. A bad plugin in one server could read the worlds and the secrets of the others. | systemd can fence every server in. That is a small change in the agent, to be tried with every kind of server. Worth doing before plugins from strangers run. |
| A slow world | The panel says "running" while a world is frozen. Known since 22 December. | Show the tick rate on the server's page. |
| A licence | The public repository has none. By law nobody else may then use or copy the code. | Nothing to do if that is intended. If others should use it, choose one, MIT or GPL for example. |

## The round of 25 December 2026

The owner answered the five open points above and asked for three more things: a look at whether Velocity and the lobby can be modules that run on any machine, install scripts that are short and use the system's own tools, and descriptions in the panel that really inform. This part says what came of each.

### Velocity and the lobby as modules

**They are modules already, and they can run on any node.** Each is a folder in chunkfleet-modules, a zip, and a page in the panel, and the field Node on that page chooses the machine, exactly as for a survival world. Nothing ties either of them to the core's machine. This was tried: Velocity was moved to a second machine, and a real client joined through it and stood in the lobby on the first.

**Little about them is special, and each thing is handled on its own.** Section 5 of the design has the full list. In short:

| What | How it is handled |
|---|---|
| Velocity is the way in for players. | Port 25565 must be open to the internet on its machine. Its module's page says so, and the page of the Velocity server shows that machine's addresses. |
| Velocity carries Chunkfleet's bridge. | The agent adds the bridge at every start, on whatever node Velocity runs. |
| Velocity and the servers with LuckPerms share one database. | All of them take its address from the same values on the Settings page, so they always use the same database. |
| One module is the lobby. | The lobby module now says so itself and becomes the lobby without a step. Any other module can be made the lobby on its own page. |

**One gap was found and closed.** After a first install the database's address is `127.0.0.1`, which is right only on the database's own machine. A Velocity on another machine would have looked for the database on itself, and nothing said so. The panel now warns, naming the server, the node and the value, and the README has the three commands that open PostgreSQL to a private network. In the test the warning went away after those steps, and LuckPerms on three servers was connected over the machine's address.

**Two faults came up on the way and are fixed.** A Velocity that was restarted could leave "cannot reach" notices of its earlier run behind for good. And after a change of a node's game address, the panel blamed a firewall where the servers only needed their restart.

**What stays built in.** A network has one Velocity, since the core takes the word of one proxy; several would change the core, not the modules. The bridge and the lobby's plugin are built with Chunkfleet, because they speak its message formats.

### The five open points

| What | Decision | What was done |
|---|---|---|
| Backups | Not for now. | Nothing. The README still says what to copy and how. |
| Bans | A plugin for Velocity, later. | Nothing yet. The panel's kick goes through Chunkfleet's own bridge in Velocity. Minecraft's own server can ban, but such a ban counts on that one server only; a ban for the whole network has to sit in Velocity, which has none of its own. |
| Servers that can read each other | Fence them in. | Every server runs as a Linux user of its own, inside systemd's fences. Fences alone turned out not to be enough: while all servers shared one user, a fenced server still read another's folder and secrets. What every server must know stays shared, which is the forwarding secret and the database password of LuckPerms. |
| A slow world | One measure for every server: its tick rate. | The agent measures the ticks a second of every world on Paper, Fabric, Forge and NeoForge. The panel shows the number in the list and on the server's page, says Slow below 15 and Frozen below 1, and has a notice for both. A server that does not run has no tick rate instead of a number such as -1, and the panel says "Not running". Velocity has no world. Folia and Pumpkin cannot be asked this way, and their pages say so. |
| A licence | Not for now. | Nothing. |

While the fences were tried, one more fault showed: a removed server's folder was never deleted from the trash after its week, because the helper was not allowed into the trash folder. It is now.

### The install

The core's install script takes no options and has 111 lines where it had 193. Every step is one of the system's own commands, shows its own output, and stops the script with its own error: `curl`, `useradd`, `apt-get install postgresql`, `psql`, `systemctl`. The admin password comes last.

What went, and why: the options for the two public names and the tunnel's token, since Cloudflare's dashboard shows the command that installs its connector and one public name is enough; the options for a database elsewhere, since writing three lines of configuration first does the same; the change of PostgreSQL's connection limit; a database that only stage two will use; a checksum that came over the same connection as the program; the search for the first version of Chunkfleet; the checks for root, systemd and the processor, which the commands themselves make; and the loop that waited for the core, since the core now tells systemd when it is ready.

The node's script makes no shared user any more. On a cleared machine both scripts ran through, and six servers ran a minute after the modules were switched on.

### The panel's words

The Settings page begins with a list of every connection of the network: the browser to the panel, the nodes to the core, players to Velocity, Velocity to the servers, and the servers to the database. Each line has the address that is really in use and says whether the way is direct or leads through Cloudflare.

Each address in a node's settings says who uses it, what it connects to, and what is right for this node, such as "Velocity runs on this node, so 127.0.0.1 is right". A server's page says where it is reached. The help of every standard setting says what the setting does and what follows from it.

The setting "Panel address" is gone, since nothing ever read it. The address for machines is now needed only when the panel's own name is locked behind Cloudflare Access.

### What this update asks of a running network

1. **Run the same update commands as before.** The command for the core has no options any more. Servers keep running.
2. **Restart every server once, when it suits.** Only then does it get its own user and its fences. Velocity is marked for a restart anyway, for its new bridge.
3. **Take the new lobby after that.** Its module now says that it is a lobby, which only the new core understands.
4. **The user `mc` is no longer used.** Once every server has been restarted, `sudo userdel mc` removes it.

### What was not tested in this round

A real machine, real accounts, and Cloudflare, whose connector command was not run. The second machine was a second systemd on the same test machine, under another name and behind a stand in for the public address, so the network between two real machines was not tried either. The test machine has Ubuntu 24.04 with systemd 255; Debian was not tried.

## Smaller things that were noted and left

* `VelocityBridge.java` has 580 lines. It is in clear sections and can be split when the minigames add to it.
* The core writes its answers for the panel by hand, and the pages keep a hand written list of what to expect. A mistake between the two shows only in the browser. The new API test covers the core's side.
* The bridge does not know which build it belongs to, so the panel cannot say that a Velocity runs an old one. It says that a restart is due, which leads to the same step.
* The lobby's menu shows the first nine modules. A network with more needs a second row.
* A removed server lies in the node's trash for a week, but the panel has no button to bring it back. Its world can be copied into a new server by hand. Until 25 December 2026 the trash was never emptied either, which was found and fixed then.
* The log of a stopped server shows one line from systemd about a file it could not open. It is harmless.

## What was not tested

A real machine, real Minecraft accounts, and the way through Cloudflare. Everything ran on one test machine, with a real client but without Mojang's sign in. The last check updated the test network with the public command and took the modules from their public links, so what ran last is what is published.
