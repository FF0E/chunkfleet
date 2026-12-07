# The local API

The base inside each server talks only to the agent on its machine, through the agent's local API ([architecture, section 5.2](architecture.md#52-instances-and-their-agent)): it holds one request open to hear what it should do, and posts its status and its events. The Java base for Paper, Purpur and Velocity and the Rust crate for Pumpkin in [base/](../base/) are written from this page.

## Address and token

The API listens on `127.0.0.1:30065` over plain HTTP, the same address on every machine, just below the default range of instance ports; a second agent on the same machine takes another loopback address from its settings file's `local-api`. At every start of a server, the agent passes it two environment variables, after the blueprint's own `[env]`, so they win over a variable of the same name:

| Variable | Value |
|---|---|
| `AGENT_URL` | The API's address without a final slash, such as `http://127.0.0.1:30065` |
| `AGENT_TOKEN` | A random UUID, new at every start of the server |

Every request carries the token as `Authorization: Bearer <token>`. The token alone says which instance asks, so a server can only ever act for itself. It works until its server ends, also across a restart of the agent. In plain mode every server runs as the agent's user and can read the others' tokens, so tokens keep servers apart only in systemd mode.

## Requests

| Request | Body | Answer |
|---|---|---|
| `GET /v1/watch?gen=N` | none | 200 with the [watch](#the-watch) as JSON, or 204 with no body after 15 s without news |
| `POST /v1/status` | the [status](#the-status) as JSON, at most 4 KiB | 204 |
| `POST /v1/events` | one [event](#events) as JSON, at most 4 KiB | 204 |

The other answers carry `{"error": "<reason>"}`: 401 when the token is missing, unknown, or belongs to a server that has ended; 400 for a body that is not a JSON object or is too big, a status with `players` below 0, or an event without a `kind`; 404 and 405 for another path or method. Bodies are JSON with UTF-8 text. Within `/v1/` there are only additions: each side ignores fields it does not know, and a base must too.

A base keeps running with its last settings while the agent is away, as during an agent restart. After a failed watch (no connection, a timeout, a 401 or a 5xx answer), it waits a random time between half and all of a span that doubles from 1 s up to 60 s, then asks again with the same `gen`; a watch that succeeds starts the count again. A failed status needs no retry, since the next one follows within 10 s, and a failed event may be dropped, since the events that matter repeat.

## The watch

`GET /v1/watch?gen=N` tells the base what it should do. The base starts with `gen=0` and sends back the `gen` of the last answer it got. The agent answers at once when `N` is not its own gen, when console lines wait, or for the first watch since the server or the agent started. Otherwise it holds the request until something changes, or until 15 s pass and it answers 204. Either way the base asks again at once, so exactly one watch is open at a time. The base gives each watch 1 s to connect, then 30 s for the answer to begin.

```json
{"gen": 7, "settings": {"motd": "Hello", "max-players": "20", "db-address": "127.0.0.1"}, "drain": false, "console": ["list"]}
```

| Field | What it holds |
|---|---|
| `gen` | Rises with every change of `settings`, `drain` or the server's view; send it back as `?gen=` |
| `settings` | All of the instance's settings, always complete, as strings, secrets in clear as in the server's own files. A setting without a value is left out. A live setting changes here while the server runs; every other keeps the value the server started with, until its next start |
| `drain` | `true` asks the base to move its players out, because the agent stops the server soon ([the drain](#the-drain)). Once true, it stays true until the server ends |
| `console` | Lines the admin typed on the console page, oldest first, left out when there are none. The base runs each as a console command. Each line reaches one answer only, and a line no watch takes within 10 s of reaching the agent is dropped. The agent notes each line it hands over or drops in the server's log |
| `registry` | For Velocity's base only: the [registry view](#the-registry-view) |
| `menu` | For the lobby's base only: the [menu view](#the-menu-view) |

## The views

The agent passes the registry view only to the base of a server whose blueprint has the role `proxy`, and the menu view only to one with the role `lobby`. Every 200 answer carries the view complete, as the agent last got it from the panel, and the base takes it in place of the one it had. A change of the view raises `gen`, so it reaches the base within about a second. The agent saves the last views and reads them back before it starts any server, so a Velocity or lobby that starts while the panel is away still gets its view with its first watch, and a base that reads its view before it takes players, as Velocity can in its `ProxyInitializeEvent`, never starts with an empty one. Before the agent first heard from the panel there is no view, and a base keeps working without one.

### The registry view

```json
{"registry": {"components": [
  {"name": "bedwars", "role": "mode", "state": "open", "instances": []},
  {"name": "lobby", "role": "lobby", "state": "open", "instances": [{"name": "lobby-1", "address": "127.0.0.1:30066", "joinable": true}]},
  {"name": "smp", "role": "mode", "state": "full", "instances": [{"name": "smp-1", "address": "127.0.0.1:30067", "joinable": false}]}]}}
```

| Field | What it holds |
|---|---|
| `components` | Every component whose blueprint has the role `lobby` or `mode`, also while none of its instances runs |
| `name` | The component's name, which is the server name players are sent to, such as `lobby`, `smp` or `bedwars` |
| `role` | `lobby` or `mode` |
| `state` | `open`, `starting`, `full` or `offline`, by the rule of the [menu view](#the-menu-view), so Velocity knows whether a player may wait for the component while it starts an instance |
| `instances` | Its running instances, by number; an empty list while none runs |
| `instances[].name` | The instance's name, such as `smp-1`. Numbers are never reused, so a name always means the same instance |
| `instances[].address` | Where Velocity dials it: host and port, such as `127.0.0.1:30067` on Velocity's own machine, or `10.0.0.7:30066` on another |
| `instances[].joinable` | It takes players now: its base's last status says so, and its base has not stopped responding |

- An instance is listed while its agent reports it running, from the start of its process, so Velocity can add it before it is ready, and goes once its agent reports it stopping, stopped, crashed or deleted. A stop reports it stopping as the drain begins, so new players no longer go there.
- Only what an agent reports takes an instance out: a machine that goes silent keeps its instances as they were. After a panel restart, an instance on a machine not heard from yet counts as running and joinable while the admin wants it running, so a restart of the panel changes nothing for Velocity.
- An instance on a machine without an address Velocity can reach is not listed.

### The menu view

```json
{"menu": {"modes": [
  {"name": "bedwars", "label": "Bed Wars", "icon": "red_bed", "order": 1, "state": "starting", "players": 0},
  {"name": "smp", "label": "SMP", "icon": "grass_block", "order": 2, "state": "open", "players": 3}]}}
```

| Field | What it holds |
|---|---|
| `modes` | Every component whose blueprint has the role `mode`, by `order`, then by name |
| `name` | The component's name: the server name a click sends the player to, with BungeeCord's `Connect` message |
| `label` | The component's setting `menu-label`, or else its name |
| `icon` | The component's setting `menu-icon`, an item name such as `grass_block`; empty when it has none |
| `order` | The component's setting `menu-order`, a whole number, which may be negative; 0 when it has none |
| `state` | `open` when one of its instances takes players; else `starting` when one is on its way, starting or running but not ready yet; else `open` for a [mode on demand](architecture.md#9-modes-on-demand) below its most, since the panel starts an instance for players who wait for it; else `full` when one runs but none takes players; else `offline` |
| `players` | The players on its running instances, by their bases' last statuses |

No placeholder uses the three menu settings, so a change needs no restart. The instances count as in the registry view, and `players` changes whenever a player joins or leaves, so the menu changes far more often than the registry: at most about once a second for each machine, as often as its agent reports.

## The status

`POST /v1/status` says how the server is doing. The base posts it every 10 s, and at once when a field changes. Every field may be left out, which means false, 0 or nothing.

```json
{"ready": true, "joinable": true, "players": 3, "phase": "waiting", "problems": ["the database is unreachable"]}
```

| Field | Meaning |
|---|---|
| `ready` | The server has loaded and could take players |
| `joinable` | It takes players now: false while it drains, is full, or runs a round that takes no one new |
| `players` | Players online on it now, 0 or more |
| `phase` | Free text from the mode, such as `waiting` or `in game`. `done` says the round is over: the panel then deletes the instance of a [mode on demand](architecture.md#9-modes-on-demand), after the drain |
| `problems` | What is wrong now, each a short sentence; empty or left out when nothing is |

The agent passes a change to the panel within about a second. The first status of a server's run tells the agent the server has a base: from then on a stop drains it first, and when 30 s pass without a status, three missed posts, the agent reports it as not responding until its next status.

## Events

`POST /v1/events` reports something that happened, which must reach the panel even if more happens soon after. One event per request:

```json
{"kind": "conn_failed", "target": "smp-1", "address": "127.0.0.1:30067", "reason": "Connection refused"}
```

| `kind` | Sent by | Fields | What the panel does |
|---|---|---|---|
| `conn_failed` | Velocity, at every failed connection or ping to a server | `target`: the server's name; `address`: the address it dialled; `reason`: the error | A notice, until a `recovered` event or 10 minutes after the last such event |
| `login_refused` | Velocity, when a server kicks a player as the player connects | `target`, `reason`: the server's message | The same |
| `recovered` | Velocity, once the connection or a login to `target` works again | `of`: the kind that cleared, `target` | Clears the notice of that kind and target that this same instance raised |
| `demand` | Velocity, while players wait for a mode that has no room, every 5 s, and with `players` 0 once none waits | `target`: the component, `players`: how many wait | Counts it for 15 s: a [mode on demand](architecture.md#9-modes-on-demand) starts an instance for them |

The agent adds the instance's name and the time, and passes each event to the panel with its next report. While the panel is away it keeps up to 100 and drops the oldest. The panel logs every event, and ignores kinds it does not know.

## The drain

Before it stops a server for a stop, restart or delete the admin asked for, the agent asks the server's base to move its players out, if the server has a base, one that posted a status in this run:

1. The watch says `"drain": true`, with a new `gen`, so a held watch answers at once.
2. The base stops taking players (`joinable` false) and moves its players out: on Paper or Pumpkin to the lobby, through Velocity. It posts its status as they leave.
3. The agent sends SIGTERM once a status shows `players` 0, or after 30 s, whichever comes first.

A server without a base, or one stopped with Kill, gets SIGTERM at once. When the agent itself stops in plain mode, its servers stop without a drain.

## A base, in short

```
gen = 0
forever:                                   one watch at a time
    GET  $AGENT_URL/v1/watch?gen=<gen>     with the token; wait up to 30 s
    200: settings changed? tell the mode
         registry or menu in it? take it in place of the one the base had
         run each console line as a console command, in order
         drain and not draining yet? stop taking players, move them out
         gen = the answer's gen
    204: nothing
    failure: wait 1 s, doubling up to 60 s, random; keep gen
every 10 s, and at once on a change:
    POST $AGENT_URL/v1/status
```

The same by hand, from a shell that has the server's environment:

```bash
curl -H "Authorization: Bearer $AGENT_TOKEN" "$AGENT_URL/v1/watch?gen=0"
curl -H "Authorization: Bearer $AGENT_TOKEN" -d '{"ready":true,"joinable":true,"players":0}' "$AGENT_URL/v1/status"
curl -H "Authorization: Bearer $AGENT_TOKEN" -d '{"kind":"demand","target":"bedwars","players":2}' "$AGENT_URL/v1/events"
```
