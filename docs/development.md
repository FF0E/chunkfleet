# Development

How to run the panel and an agent on your own computer, after `make` built them into `dist/` ([README](../README.md#build-and-test)).

## The panel

Start the panel with a bootstrap file in a folder of your own:

```
mkdir -p /tmp/chunkfleet-dev
dist/chunkfleet serve -config /tmp/chunkfleet-dev/chunkfleet.toml
```

The first start writes the bootstrap file and prints the admin token once ([the panel](panel.md#the-bootstrap-file-and-the-tokens)). The pages are at http://localhost:8080, where the admin token logs you in, and Ctrl+C stops the panel. To work on the pages themselves, `npm run dev` in `web/` serves them with hot reload at http://localhost:5173, against this panel.

## An agent

Adding a machine answers with its token, shown only this once:

```
curl -H "Authorization: Bearer $ADMIN_TOKEN" -d '{"name":"main"}' localhost:8080/v1/machines
```

Write the agent's [settings file](agent.md#the-settings-file), such as `/tmp/chunkfleet-dev/chunkfleet-agent.toml`, with the panel's address `http://127.0.0.1:8080`, the machine's token, and `data = "agent-data"`, then start the agent:

```
dist/chunkfleet-agent -config /tmp/chunkfleet-dev/chunkfleet-agent.toml
```

As an ordinary user, or on a machine without systemd such as a container, the agent runs in [plain mode](agent.md): its servers are its child processes, and each one's output is in `agent-data/instances/<instance>.log`. Ctrl+C stops the agent after its servers, and a second Ctrl+C ends it at once. As root on a machine with systemd it runs in systemd mode instead.

## Blueprints

`chunkfleet pack` makes a blueprint's zip, and `-push` also sends it to the panel, with the admin token in `CHUNKFLEET_TOKEN`, since other users of a machine can see a program's arguments:

```
CHUNKFLEET_TOKEN=$ADMIN_TOKEN dist/chunkfleet pack -o /tmp/chunkfleet-dev -push path/to/blueprint
```

Then create a component of it on the Components page, or with `POST /v1/components` ([the API](panel.md#api)).

## Tips

- **A second agent** on the same machine, standing for a second machine in a test, needs its own `data` folder and another `local-api`, such as 127.0.0.2:30065. Give its machine the fixed address 127.0.0.2 in the proxy's `backend-addresses` before its servers start, or they listen on 127.0.0.1 at the first machine's ports.
- **An agent that is gone** while its servers run, as a stopped agent in systemd mode, is played in plain mode by freezing it with `kill -STOP` and waking it with `kill -CONT`.
- **On Debian 13** `/tmp` is in memory and emptied at every reboot, so a lasting data folder goes elsewhere.
