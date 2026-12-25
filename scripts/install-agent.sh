#!/bin/bash
# Makes this machine a node, or updates its agent. Run it as root. The Nodes page of the panel shows the
# command, with a token that works once:
#
#   curl -fsSL CORE/install-agent.sh | sudo bash -s -- --token TOKEN
#
# It downloads the agent from the core to /opt/NAME/agent/agent, lets the agent trade the token for the node's
# own, which it keeps in /opt/NAME/agent/config.json, and registers the agent with systemd.
#
# On a machine that is a node already, the same command without a token replaces the agent's program and
# restarts it. Game servers keep running through both: they belong to systemd, not to the agent.
set -eu
NAME="{{NAME}}"
CORE="{{CORE}}"
TOKEN=""
[ "${1:-}" != --token ] || TOKEN=$2

# Everything is in a function that the last line calls, so that a download of this script that broke off
# half way runs nothing.
main() {
  if [ -z "$TOKEN" ] && [ ! -f "/opt/$NAME/agent/config.json" ]; then
    echo "This machine is no node yet: take the command with its token from the panel's Nodes page." >&2
    exit 1
  fi
  # On the core's own machine the agent talks to the core directly, so that this machine does not depend on
  # the public address and on Cloudflare.
  if [ -f "/etc/$NAME/core.toml" ]; then
    CORE="http://$(sed -n 's/^listen *= *"\(.*\)".*/\1/p' "/etc/$NAME/core.toml")"
  fi

  echo "== The agent's program, from $CORE"
  install -d -m 711 "/opt/$NAME/agent"
  curl -fsSL "$CORE/api/agent/binary/$(uname -m)" -o "/opt/$NAME/agent/agent.new"
  chmod 755 "/opt/$NAME/agent/agent.new"
  mv "/opt/$NAME/agent/agent.new" "/opt/$NAME/agent/agent"

  if [ -n "$TOKEN" ]; then
    echo "== This machine becomes a node"
    # An agent that runs already is stopped first. Its old token ends with the new one, and an agent whose
    # token is refused stops its servers; while no agent runs, they keep running. If the token is not
    # taken, the old agent goes on.
    systemctl stop "$NAME-agent" 2> /dev/null || true
    "/opt/$NAME/agent/agent" enroll --core "$CORE" --token "$TOKEN" || {
      systemctl start "$NAME-agent" 2> /dev/null
      exit 1
    }
  fi

  echo "== The agent as a service of systemd"
  cat > "/etc/systemd/system/$NAME-agent.service" <<SERVICE
[Unit]
Description=$NAME agent
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/opt/$NAME/agent/agent run
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
SERVICE
  systemctl daemon-reload
  systemctl enable "$NAME-agent"
  systemctl restart "$NAME-agent"
  "/opt/$NAME/agent/agent" version
  echo "This machine is a node. The Nodes page shows it as online within a few seconds."
}

main
