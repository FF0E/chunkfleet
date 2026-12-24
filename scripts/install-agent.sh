#!/bin/bash
# Adds this machine to the network as a node. The Nodes page shows the command that runs it:
#   curl -fsSL CORE/install-agent.sh | sudo bash -s -- --token TOKEN
# It downloads the agent for this machine's processor from the core, creates the user mc that the
# servers run as, trades the one time token for the node's own, and registers the agent with systemd.
#
# On a machine that is a node already, the same command without a token updates its agent, and its servers
# keep running:
#   curl -fsSL CORE/install-agent.sh | sudo bash
set -euo pipefail
CORE="{{CORE}}"
NAME="{{NAME}}"
TOKEN=""
while [ $# -gt 0 ]; do
  case "$1" in
    --token) TOKEN="$2"; shift 2 ;;
    --core) CORE="$2"; shift 2 ;;
    *) echo "Unknown option $1" >&2; exit 1 ;;
  esac
done
ROOT="/opt/$NAME"
UNIT="/etc/systemd/system/$NAME-agent.service"
[ "$(id -u)" = 0 ] || { echo "Run this as root, with sudo." >&2; exit 1; }
[ -n "$TOKEN" ] || [ -f "$ROOT/agent/config.json" ] || { echo "The --token from the Nodes page is missing." >&2; exit 1; }
[ -d /run/systemd/system ] || { echo "This machine does not run systemd, which the agent needs." >&2; exit 1; }
case "$(uname -m)" in
  x86_64) ARCH=x86_64 ;;
  aarch64|arm64) ARCH=aarch64 ;;
  *) echo "The processor $(uname -m) is not supported." >&2; exit 1 ;;
esac
if [ -f "$UNIT" ] && ! grep -q "$ROOT/agent/agent" "$UNIT"; then
  echo "This machine still has the agent of Chunkfleet's first version. Uninstall it first, with its own script:" >&2
  echo "  curl -fsSL https://raw.githubusercontent.com/FF0E/chunkfleet/v0.2.0/scripts/install.sh | sudo sh -s uninstall" >&2
  exit 1
fi
# On the core's own machine the agent calls the core directly, so that machine does not depend on the public
# address. The core then keeps this node on that address.
LISTEN=$(sed -n 's/^listen *= *"\(.*\)".*/\1/p' "/etc/$NAME/core.toml" 2>/dev/null || true)
if [ -n "$LISTEN" ] && curl -fs -o /dev/null "http://$LISTEN/api/session"; then
  CORE="http://$LISTEN"
fi
id mc >/dev/null 2>&1 || useradd --system --user-group --home-dir /nonexistent --shell /usr/sbin/nologin mc
install -d -m 0755 "$ROOT"
install -d -m 0711 "$ROOT/agent"
curl -fsSL "$CORE/api/agent/binary/$ARCH" -o "$ROOT/agent/agent.new"
chmod 0755 "$ROOT/agent/agent.new"
mv -f "$ROOT/agent/agent.new" "$ROOT/agent/agent"
if [ -n "$TOKEN" ]; then
  # An agent that runs already is stopped first. Its token stops working when the new one is made, and an
  # agent that is refused stops its servers; while no agent runs, they simply keep running.
  systemctl stop "$NAME-agent.service" 2>/dev/null || true
  "$ROOT/agent/agent" enroll --core "$CORE" --token "$TOKEN" || { systemctl start "$NAME-agent.service" 2>/dev/null || true; exit 1; }
fi
cat > "$UNIT" <<UNIT
[Unit]
Description=$NAME agent
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=$ROOT/agent/agent run
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable --quiet "$NAME-agent.service"
systemctl restart "$NAME-agent.service"
"$ROOT/agent/agent" version
echo "This machine is a node. It appears as online on the Nodes page within a few seconds."
