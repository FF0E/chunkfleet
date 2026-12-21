# Test client

A real Minecraft 26.3 client for testing the network like a player, driven from the shell: Fabric Loader, Fabric API and Minescript on a virtual screen with software graphics. It runs on Java 25 or newer, from `JAVA_HOME`, or `java` on the `PATH`.

## Setup

Run the setup as root on Ubuntu, from the repository root, in about half a minute. The game files go to `/tmp/mc`, so run it again once `/tmp` was emptied.

```
sh tools/test-client/setup.sh
```

It installs `xvfb`, a virtual screen, and `mesa-vulkan-drivers`, whose software Vulkan draws the game on the CPU, so the client runs without a GPU, where OpenGL fails on Xvfb. Then `prep.py` downloads the client from Mojang, Fabric Loader from Fabric, and Fabric API and Minescript, and checks each file against its SHA-1.

## Use

```
tools/test-client/run.sh PlayerA 127.0.0.1:25565 &                      # start and join the proxy, about 10 s
tools/test-client/tc.sh '{"fn":"player_set_orientation","args":[90,0]}'  # exact yaw and pitch
tools/test-client/tc.sh '{"fn":"player_press_use","args":[true]}'        # hold right click, then send false
tools/test-client/tc.sh '{"fn":"click_slot","args":[4]}'                 # click a slot in the open menu
tools/test-client/tc.sh '{"fn":"screen","args":["/tmp/view.png"]}'       # capture the whole screen
pkill -f KnotClient                                                      # stop all clients
```

`tc.sh` sends one call to `control.py`, which Minescript starts in the client on joining a server, and prints the result. Any function in the [Minescript docs](https://minescript.net/docs) works, plus two helpers: `click_slot(slot, button)` and `screen(path)`, which captures the whole screen, where Minescript's own `screenshot` leaves out the hotbar and menus. For a second client, put `N=1` in front of `run.sh` and `tc.sh`. Each client takes about 2 GB of RAM and one to one and a half CPU cores at 30 FPS.

## Joining a test network

The client logs in offline. On Game modes, set the setting `ONLINE_MODE` of `velocity` to `false` and restart it. Set it back after the test, since offline mode lets anyone join as anyone.

Paper lets the client join but turns its chat off, because the client has no signed profile key, unless the server's `enforce-secure-profile` is false; Velocity's commands, such as `/lobby`, still work. With unsigned chat, Velocity drops a muted player's message instead of disconnecting the player. Online login, skins and signed chat need a real account.

## Versions

Pinned at the top of `prep.py`: Minecraft 26.3, Fabric Loader 0.20.1, Fabric API 0.167.0+26.3 and Minescript 5.0, from Modrinth. For a new Minecraft version, wait until Fabric API and Minescript have builds for it, then change those lines and their hashes.
