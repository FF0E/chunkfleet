# Structure and performance, checked on 22 December 2026

## The short answer

**The structure is sound.** The two repositories, the parts and their folders are easy to tell apart, and somebody who had never seen the project agreed. The one real weakness was that a module went by three names in the code and the documents. Since then it has one.

**Chunkfleet itself is very light.** With 45 servers on one machine, the core and the agent together use less than 3 percent of one processor core and about 30 MB of memory. 500 players make no difference to them.

**Three serious problems came up.** All three would have thrown players out or slowed the whole system down. Two are fixed. The first one is a fault in Pumpkin itself, which Pumpkin has corrected in its versions for Minecraft 26.4, so it ends when the network moves there:

1. The Pumpkin lobby loses about 1 MB for every visit and is killed after some 930 visits. While it is down, for about twelve seconds, nobody can join.
2. The survival worlds allowed 50 players with 1.5 GB of memory. With 10 players who all explored new land, a world froze after about two minutes.
3. With the database on another machine, the core needed almost a second for something it does every two seconds, with only 7 servers.

## Structure

### What was checked

The layout of both repositories, which part uses which, the size of files and functions, and whether each thing has one name. In addition, a helper without any knowledge of the project had to find the right place for twelve typical changes, such as the size of the lobby's platform, a new setting for every module, or a new version of LuckPerms.

### What is good

* The core, the agent and the lobby plugin share nothing but the message formats, and no part depends on another in a circle. Inside the core, the game side stands alone, as the design wants.
* The program and the modules are apart. A change to a module needs no build of the program, and Git shows what differs from the official files.
* The panel knows no module by name. New settings and controls appear without a change to its pages.
* The newcomer found six of the twelve places at once and the others with a detour, and called the high level structure clear.

### What was tidied up

* `tools/thin-path` is gone. It was a helper for the first day and could only run on the machine it was written on.
* Two texts no longer matched the code: the help for the memory setting and a comment in the lobby plugin.
* A module had three names: the panel said module, the code said package, and the addresses, the database and half of the documents said game mode. Everything says module now, and its description is called `module.toml`.

### What remains

* **Long files.** `crates/agent/src/agent.rs` has about 1,000 lines and holds the whole life of a server. It should be split when the minigames add to it.
* **Folders by ID.** A world lies in `/opt/chunkfleet/persistent/<ID>`. Somebody who looks for it by hand has to look the ID up in the panel first.

Both were taken up in the review of 24 December 2026: the agent's file is now five, one for each job, and a server's page names its folder.

## Performance

### How it was measured

On one machine with 4 cores and 16 GB, with everything on it: core, database, agent, Velocity and all servers. The players were small programs that speak Minecraft's real protocol, join through Velocity, walk or fly, and wait at the edge of the land as a real client does. They shared the processor with the servers, so a real network does a little better than these numbers.

### Results

| Situation | Result |
|---|---|
| 6 servers, nobody online | Core 0.4 % of one core and 22 MB, agent 0.6 % and 6 MB, database 0.5 % |
| 45 servers on one machine | Core 0.2 % and 23 MB, agent 2.3 % and 6 MB, database 0.4 %. All 40 new ones ran after about two minutes. |
| 100 players in the lobby, half of them walking | Exactly 20 ticks a second. Joining took 0.03 seconds. Lobby and Velocity each used less than one core. |
| 200 players in the lobby, a quarter of them walking | Works, but the tick rate begins to vary. This is the limit of one lobby on such a machine. |
| 500 players online | Core 0.1 % and 16 MB, the panel's data in 20 ms, Velocity 651 MB of its 1 GB. One Pumpkin lobby is too slow for all 500. |
| Database 10 ms away | An agent's call took 950 ms with 7 servers. Now it takes 140 ms, with 45 servers. |
| A year of minigames, 200,000 matches | The Instances page would have moved 9 MB every two seconds. Now it is 59 KB in 11 ms. |
| A module of 600 MB | Uploaded in 2.5 seconds. The core and the agent never needed more than 18 MB of memory. |
| The panel in a browser | A page appears within half a second and then keeps the processor 1 % busy. A list of 500 players takes a second, and blocks the browser for 0.3 seconds at every refresh. |
| A server that crashes | Back after about 20 seconds by itself, with a notice in the panel |

### The three serious problems

**The lobby's memory.** In Pumpkin 0.2.2 a player and their connection hold each other, so neither is ever freed. The survival world on Pumpkin loses even more, about 2.5 MB for each visit. Pumpkin has corrected this, but only in versions for Minecraft 26.4, and 0.2.2 is the last one for 26.3. The owner decided to wait for 26.4 and to do nothing special until then. A lobby that has used up its memory is killed and is back after about twelve seconds, and more memory, set in the panel, makes that rarer.

**The memory of survival worlds.** Making new land is the hardest work a Minecraft server does. A player who explores needs far more memory than one who stays at home, because the land around is prepared too.

| Memory | Players who all explore | Result |
|---|---|---|
| 1.5 GB | 10, 20, 25 and 50 | Frozen after one and a half to two minutes. Paper ends such a world after a while, and it starts again. |
| 3 GB | 50 for five minutes | No crash, but slow at the end and nearly full |
| 4 GB | 10 for five minutes | Exactly 20 ticks a second throughout, and the memory levels off |
| 4 GB | 50 for almost three minutes | Short dips to about half speed, then normal again |

The world on Paper now comes with 3 GB for 20 players. Those on Folia and Fabric, which are for trying out, keep 1.5 GB and take 10. Before a world opens to many players at once, its land should be generated in advance.

**The distant database.** The core asked the database several times for each server at every call of an agent. It now asks each question once for all servers.

### Smaller things that were changed

* The agent wrote its state to the disk every two seconds and waited for the disk each time. It now writes only when something has changed.
* The core counted all players once for each server at every message, and Velocity's bridge searched all servers for each player. Both now look them up directly.
* An upload that broke off could leave its half file in the store.
* The core's store only grew, and the file of a removed module stayed on the disk for good. The core now deletes what no module uses any more.
* Making a version active stopped its server when that version needed another build of the server program. The server came back only after the core had fetched the build, half a minute later in the test. It now keeps running until its restart, and the agent fetches everything before that restart instead of during it.

### What to know for later

* **Every version of a module keeps its zip** until the module is removed, so that going back always works. With large maps and many versions this can add up.
* **The panel cannot see a slow world.** It says "running" while a world is frozen, until Velocity reports, after a minute or two, that it cannot reach it. The tick rate on the instance's page would be the most useful addition.
* **A frozen world is slow to restart.** The panel's Restart waits up to five minutes for it to save.
* **Starts are two at a time**, as the design says. On a large machine with many servers this makes a reboot longer than it has to be.
* **PostgreSQL allows 100 connections** by default, which is enough for about 30 servers with LuckPerms.

### What was not tested

A real machine, real players, the way through Cloudflare, several machines at once, plugins, farms and large builds, and minigames, which do not exist yet. Real builds and farms cost a survival world more than walking around in it.
