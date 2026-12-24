#!/bin/bash
# Installs the core on this machine, or updates it, with one command as root. RELEASE is the address of a
# release's files, such as https://github.com/FF0E/chunkfleet/releases/latest/download:
#
#   curl -fsSL RELEASE/install-core.sh | sudo bash -s -- --panel https://panel.example.net \
#        --machines https://machines.example.net --tunnel-token TOKEN
#
# It downloads the core from the same release and checks its fingerprint, makes the core's own user, installs
# PostgreSQL with the three databases (panel, network, luckperms) unless --hosted-db is given, writes the
# core's configuration where only that user can read it, registers the core with systemd, and prints the
# panel's admin password once. With --tunnel-token it also installs Cloudflare's tunnel program, so the
# machine needs no open port.
#
# Run again without options, it updates the core, and the agent too if this machine is a node. It keeps the
# configuration, the databases and the password, and game servers keep running.
#
# When the core's program lies next to this script, as in dist/ after scripts/build.sh, nothing is downloaded.
#
# Options:
#   --panel URL            the public name for the owner's browser
#   --machines URL         the public name for agents and bridges
#   --tunnel-token TOKEN   the token of a Cloudflare Tunnel made in Cloudflare's dashboard
#   --max-servers N        servers expected at most, for PostgreSQL's connection limit (default 60)
#   --hosted-db            use a PostgreSQL elsewhere; then also give:
#     --panel-db URL       postgres://user:password@host:5432/panel for the core
#     --pg-host HOST --pg-port PORT --luckperms-db NAME --luckperms-user USER --luckperms-password PASSWORD
#                          what LuckPerms on the servers uses: the service's direct address, not a pooled one
set -euo pipefail
NAME="__NAME__"
RELEASE="__RELEASE__"
SELF="${BASH_SOURCE[0]:-}"

fail() { echo "$*" >&2; exit 1; }
random() { head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 32; }
as_pg() { su postgres -c "psql -v ON_ERROR_STOP=1 -q $*"; }

# Everything runs from here, called on the last line, so a download that breaks off runs nothing.
main() {
  local PANEL="" MACHINES="" TUNNEL="" MAX=60 HOSTED=0 PANEL_DB="" PG_HOST="127.0.0.1" PG_PORT=5432 LP_DB=luckperms LP_USER="" LP_PASS=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --panel) PANEL="$2"; shift 2 ;;
      --machines) MACHINES="$2"; shift 2 ;;
      --tunnel-token) TUNNEL="$2"; shift 2 ;;
      --max-servers) MAX="$2"; shift 2 ;;
      --hosted-db) HOSTED=1; shift ;;
      --panel-db) PANEL_DB="$2"; shift 2 ;;
      --pg-host) PG_HOST="$2"; shift 2 ;;
      --pg-port) PG_PORT="$2"; shift 2 ;;
      --luckperms-db) LP_DB="$2"; shift 2 ;;
      --luckperms-user) LP_USER="$2"; shift 2 ;;
      --luckperms-password) LP_PASS="$2"; shift 2 ;;
      *) fail "Unknown option $1; see the top of this script." ;;
    esac
  done
  [ "$(id -u)" = 0 ] || fail "Run this as root, with sudo."
  [ -d /run/systemd/system ] || fail "This machine does not run systemd."
  local ARCH
  case "$(uname -m)" in x86_64) ARCH=x86_64 ;; aarch64|arm64) ARCH=aarch64 ;; *) fail "The processor $(uname -m) is not supported." ;; esac
  local ROOT="/opt/$NAME/core" DATA="/var/lib/$NAME" CONF="/etc/$NAME/core.toml" UNITS=/etc/systemd/system

  if [ -f "$UNITS/chunkfleet.service" ] || { [ -f "$UNITS/$NAME-agent.service" ] && ! grep -q "/opt/$NAME/agent/agent" "$UNITS/$NAME-agent.service"; }; then
    fail "This machine still has Chunkfleet's first version. Uninstall it first, with its own script:
  curl -fsSL https://raw.githubusercontent.com/FF0E/chunkfleet/v0.2.0/scripts/install.sh | sudo sh -s uninstall"
  fi

  local PROGRAM="$NAME-core-$ARCH"
  if [ -f "$SELF" ] && [ -f "$(dirname "$SELF")/$PROGRAM" ]; then
    PROGRAM="$(dirname "$SELF")/$PROGRAM"
  else
    [ -n "$RELEASE" ] || fail "$PROGRAM is missing: put the core's program from dist/ next to this script."
    echo "== Downloading the core"
    TMP=$(mktemp -d)
    trap 'rm -rf "$TMP"' EXIT
    curl -fsSL "$RELEASE/$PROGRAM" -o "$TMP/$PROGRAM"
    curl -fsSL "$RELEASE/SHA256SUMS" -o "$TMP/SHA256SUMS"
    (cd "$TMP" && sha256sum --check --ignore-missing --status SHA256SUMS) || fail "The download does not match its fingerprint. If a new build is going out right now, try again in a minute."
    PROGRAM="$TMP/$PROGRAM"
  fi

  echo "== The core's own user and folders"
  id "$NAME" >/dev/null 2>&1 || useradd --system --user-group --home-dir "$DATA" --shell /usr/sbin/nologin "$NAME"
  install -d -m 0755 "/opt/$NAME" "$ROOT"
  install -d -m 0750 -o "$NAME" -g "$NAME" "$DATA"
  install -d -m 0750 -o root -g "$NAME" "/etc/$NAME"
  install -m 0755 "$PROGRAM" "$ROOT/core.new"
  mv -f "$ROOT/core.new" "$ROOT/core"

  local FIRST=0
  if [ ! -f "$CONF" ]; then
    FIRST=1
    if [ "$HOSTED" = 0 ]; then
      echo "== PostgreSQL on this machine"
      if ! command -v psql >/dev/null || ! id postgres >/dev/null 2>&1; then
        export DEBIAN_FRONTEND=noninteractive
        apt-get update -q >/dev/null
        apt-get install -y -q postgresql >/dev/null
      fi
      local PANEL_PASS NETWORK_PASS role user pass db
      PANEL_PASS=$(random); NETWORK_PASS=$(random); LP_PASS=$(random); LP_USER=luckperms
      for role in "${NAME}_panel:$PANEL_PASS:panel" "${NAME}_network:$NETWORK_PASS:network" "luckperms:$LP_PASS:luckperms"; do
        IFS=: read -r user pass db <<< "$role"
        as_pg "-c \"DO \\\$\\\$BEGIN IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = '$user') THEN CREATE ROLE $user LOGIN; END IF; END\\\$\\\$\""
        as_pg "-c \"ALTER ROLE $user PASSWORD '$pass'\""
        [ "$(su postgres -c "psql -tAc \"SELECT 1 FROM pg_database WHERE datname = '$db'\"")" = 1 ] || as_pg "-c \"CREATE DATABASE $db OWNER $user\""
      done
      # Every server with LuckPerms holds three connections; the default of 100 is used up by about thirty.
      as_pg "-c \"ALTER SYSTEM SET max_connections = $((MAX * 3 + 50))\""
      systemctl restart postgresql
      PANEL_DB="postgres://${NAME}_panel:$PANEL_PASS@127.0.0.1:5432/panel"
    else
      [ -n "$PANEL_DB" ] && [ -n "$LP_USER" ] && [ -n "$LP_PASS" ] || fail "With --hosted-db, give --panel-db, --pg-host, --pg-port, --luckperms-db, --luckperms-user and --luckperms-password."
    fi
    echo "== The core's configuration, readable by $NAME only"
    umask 077
    cat > "$CONF" <<CONFIG
# The core's configuration. Everything else is on the panel's Settings page.
listen = "127.0.0.1:8740"
data = "$DATA"
database = "$PANEL_DB"
CONFIG
    chown "$NAME:$NAME" "$CONF"
    chmod 0600 "$CONF"
    umask 022
  fi

  echo "== The core as a systemd service"
  cat > "$UNITS/$NAME-core.service" <<UNIT
[Unit]
Description=$NAME core
After=network-online.target postgresql.service
Wants=network-online.target

[Service]
User=$NAME
Group=$NAME
ExecStart=$ROOT/core serve --config $CONF
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
UNIT
  systemctl daemon-reload

  local INIT=(--config "$CONF")
  [ -z "$PANEL" ] || INIT+=(--panel-url "$PANEL")
  [ -z "$MACHINES" ] || INIT+=(--machines-url "$MACHINES")
  if [ "$FIRST" = 1 ]; then
    INIT+=(--pg-host "$PG_HOST" --pg-port "$PG_PORT" --luckperms-db "$LP_DB" --luckperms-user "$LP_USER" --luckperms-password "$LP_PASS")
  fi
  su -s /bin/sh "$NAME" -c "RUST_LOG=warn $(printf '%q ' "$ROOT/core" init "${INIT[@]}")"
  systemctl enable --quiet "$NAME-core.service"
  systemctl restart "$NAME-core.service"
  local LISTEN i
  LISTEN=$(sed -n 's/^listen *= *"\(.*\)".*/\1/p' "$CONF")
  for i in $(seq 1 30); do
    curl -fs -o /dev/null "http://$LISTEN/install-agent.sh" && break
    [ "$i" -lt 30 ] || fail "The core does not answer. See why with: journalctl -u $NAME-core -n 50"
    sleep 1
  done

  if [ -f "/opt/$NAME/agent/config.json" ]; then
    echo "== This machine's agent"
    curl -fsSL "http://$LISTEN/install-agent.sh" | bash
  fi

  if [ -n "$TUNNEL" ]; then
    echo "== Cloudflare's tunnel program"
    if ! command -v cloudflared >/dev/null; then
      install -d -m 0755 /usr/share/keyrings
      curl -fsSL https://pkg.cloudflare.com/cloudflare-main.gpg -o /usr/share/keyrings/cloudflare-main.gpg
      echo "deb [signed-by=/usr/share/keyrings/cloudflare-main.gpg] https://pkg.cloudflare.com/cloudflared any main" > /etc/apt/sources.list.d/cloudflared.list
      apt-get update -q >/dev/null
      apt-get install -y -q cloudflared >/dev/null
    fi
    cloudflared service install "$TUNNEL" >/dev/null 2>&1 || echo "cloudflared is installed as a service already; its token stays as it was."
  fi

  echo
  "$ROOT/core" version
  echo "The core runs, on $LISTEN only."
  if [ "$FIRST" = 1 ]; then
    if [ -z "$TUNNEL" ]; then
      echo "Publish it with a Cloudflare Tunnel: in Cloudflare's dashboard make a tunnel with two public hostnames,"
      echo "the panel's and the machines', both to http://$LISTEN, then run this script again with --tunnel-token."
    fi
    [ -z "$PANEL" ] || echo "Open $PANEL and sign in with the admin password above."
    [ "$HOSTED" = 1 ] || echo "PostgreSQL listens on this machine only; servers on other machines need a private way to it, such as WireGuard, for LuckPerms."
  fi
}

main "$@"
