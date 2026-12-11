# The panel's API

The panel answers the web app, scripts and the agents over HTTP under `/v1/`, with JSON bodies unless noted. Every request carries its token as `Authorization: Bearer <token>`, never in the address: the admin token for the admin API, and a machine's token for the agents' API. The agents' messages are defined in [internal/protocol](../internal/protocol/protocol.go).

## Login

`POST /v1/session` with `{"token":"..."}` checks the admin token, or answers 401, and keeps it in a cookie that page scripts cannot read (HttpOnly) and that other sites' requests do not carry (SameSite=Lax), so the web app never holds it. `DELETE /v1/session` clears the cookie, which otherwise lasts until the browser closes. The cookie opens the admin API as the header does, and the panel checks it at every request, so a new admin token logs every browser out within 2 s. Behind TLS, which the panel sees itself or learns from a proxy's `X-Forwarded-Proto: https`, the cookie travels only over HTTPS. No GET request changes anything, and the panel refuses a login, or a write that carries the cookie, when another origin's page sent it.

## The admin API

| Request | What it does |
|---|---|
| `POST /v1/machines` | Adds a machine (`name`, and `port_min` and `port_max` for its instances, 30066 to 30999 by default) and answers with its token |
| `GET /v1/machines` | Lists the machines: whether each is online, the facts and latest metrics its agent reported, and as `address` where Velocity dials its servers |
| `DELETE /v1/machines/<name>` | Removes a machine with its instances, which revokes its token: its agent stops its servers and keeps their folders. A kept component's instance count drops by the instances it had there. Refused while a component's `machines` name the machine |
| `GET /v1/settings` | Lists the global settings, with an empty value for each one not set |
| `PATCH /v1/settings` | Sets the global settings given, such as `{"db-address":"127.0.0.1"}`; an empty value removes one |
| `GET /v1/settings/newest-jdk` | The newest OpenJDK release on jdk.java.net for x86-64 Linux, as the `jdk-url` and `jdk-sha256` to set, with its `version`. The panel asks the [Foojay Disco API](https://github.com/foojayio/discoapi) for it and reads the SHA-256 from the file beside it; 502 when either does not answer |
| `POST /v1/files` | Stores the request body, as it is, in the file store, and answers with its `sha256` and `size` |
| `POST /v1/modules` | Imports a module zip, as `chunkfleet pack` makes it: 201 when new, 200 when the panel has the same version with the same content, 409 when that version holds other content. A JSON body `{"url":"..."}` in place of the zip has the panel download it from that link, following redirects, as a GitHub release's links take |
| `GET /v1/modules` | Lists the module versions |
| `POST /v1/components` | Creates a component (`name`, `module`, `version`, and optionally `memory`, `cpu_weight`, `machines`, `instances`, `ready`, `port`, `settings` and `closed`) with its instances. A component whose module is fresh keeps 1 instance `ready` unless the request gives another number. A name that a removed component had numbers its instances on from where that one stopped |
| `GET /v1/components` | Lists the components, with secret settings masked, `closed` for a mode out of the lobby's menu and Velocity's view, and `removed` for one on its way out |
| `GET /v1/components/<name>` | One component, with what its page shows: its module's `role`, `on_demand` when its module is fresh, its module's `versions`, and `fields`, one per setting, with its `label` and `help`, whether it is `secret`, whether it is `declared` by the module and applied only at the next start (`restart`), its own `value`, and the value it has without one (`inherited`), secrets masked |
| `PATCH /v1/components/<name>` | Changes the fields given. In `settings`, only the settings named change: an empty value or `null` clears one, and `********` keeps a secret as it is. `{"closed":true}` closes a mode and `false` opens it again ([closed modes](architecture.md#9-modes-on-demand)). Refused for a component on its way out |
| `DELETE /v1/components/<name>` | Removes a component: its instances go, their players to the lobby first, and the component once its agents report them gone. Answers 204 when it is gone, and 202 with the component while its instances go. A kept instance's folder stays on its machine, and the module stays |
| `GET /v1/notices` | Lists the notices of the moment, each with its `text` and the `link` of the web app's page with the details |
| `GET /v1/instances` | Lists the instances, with their desired state and what their agent reported: state, gen, start error, last crash, CPU, memory, and as `base` its base's last status; `kept` says its module keeps its files, so it can move |
| `POST /v1/instances/<name>/start`, `/stop` or `/restart` | Sets the instance's desired state |
| `GET /v1/instances/<name>/log?after=<n>` | The instance's log lines after line n, with `next`, the number to send as `after` next time, and `reset` when they replace the lines shown; without `after`, every line the panel keeps. Asking keeps the agent sending lines ([log lines](architecture.md#51-agent-and-panel)) |
| `POST /v1/instances/<name>/commands` | Queues a one time command: `{"op":"console","line":"..."}`, one line for the server's base, or `{"op":"kill"}` |
| `POST /v1/instances/<name>/move` | Moves a kept instance to the machine `{"machine":"games"}` with its folder ([moving](architecture.md#10-moving-an-instance)), and answers with the instance; naming the machine it is on calls off a move that waits |

## The agents' API

| Request | What it does |
|---|---|
| `GET /v1/agent/watch?gen=<n>&views=<version>` | Answers at once with the machine's desired state if it is not gen n, with the views its servers read if they are not that version, and with waiting commands; otherwise waits up to 25 s and answers 204. An agent that sends no `views` gets none |
| `POST /v1/agent/report` | Takes the agent's complete report: the machine's facts and metrics, the state of each instance with its base's last status, and the bases' events since the last report |
| `GET /v1/agent/files/<sha256>` | Sends a file from the file store; the folder of a moved instance only to the machine it moved to |
| `POST /v1/agent/log` | Takes an instance's log lines for an open console page: `instance`, `lines`, and `first` on the first message of a watch |
| `POST /v1/agent/upload/<name>` | Takes the folder of an instance that moves away from the machine, as a tar archive, and moves the instance |
