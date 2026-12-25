#!/bin/bash
# Installs the core on this machine, or updates it. Run it as root on a current Debian or Ubuntu:
#
#   curl -fsSL RELEASE/install-core.sh | sudo bash
#
# The first time, it
#   1. downloads the core's program to /opt/NAME/core/core,
#   2. makes the user NAME, which the core runs as,
#   3. installs PostgreSQL from the system's packages, with a database for the panel and one for LuckPerms,
#   4. writes the core's configuration to /etc/NAME/core.toml,
#   5. registers the core with systemd and starts it,
#   6. shows the panel's admin password, once.
# It stops at the first command that fails, and that command says why.
#
# Run again, it replaces the program, restarts the core, and updates the agent if this machine is a node
# too. The databases, the configuration and the password stay, and game servers keep running.
#
# The core listens on this machine alone. README.md says how a Cloudflare Tunnel makes the panel reachable,
# and how to use a PostgreSQL that runs somewhere else.
set -eu
NAME="__NAME__"
RELEASE="__RELEASE__"
CONF=/etc/$NAME/core.toml
UNIT=/etc/systemd/system/$NAME-core.service

# Everything is in a function that the last line calls, so that a download of this script that broke off
# half way runs nothing.
main() {
  local first=0 values=()
  [ -f "$UNIT" ] || first=1

  echo "== The core's program"
  install -d "/opt/$NAME/core"
  curl -fsSL "$RELEASE/$NAME-core-$(uname -m)" -o "/opt/$NAME/core/core.new"
  chmod 755 "/opt/$NAME/core/core.new"
  mv "/opt/$NAME/core/core.new" "/opt/$NAME/core/core"

  if ! id -u "$NAME" > /dev/null 2>&1; then
    echo "== The user $NAME, which the core runs as"
    useradd --system --user-group --home-dir "/var/lib/$NAME" --shell /usr/sbin/nologin "$NAME"
  fi
  install -d -o "$NAME" -g "$NAME" -m 750 "/var/lib/$NAME" "/etc/$NAME"

  if [ ! -f "$CONF" ]; then
    echo "== PostgreSQL, with a database for the panel and one for LuckPerms"
    export DEBIAN_FRONTEND=noninteractive
    apt-get update
    apt-get install -y postgresql
    local panel_password luckperms_password
    panel_password=$(openssl rand -hex 16)
    luckperms_password=$(openssl rand -hex 16)
    runuser -u postgres -- psql -v ON_ERROR_STOP=1 <<SQL
CREATE ROLE ${NAME}_panel LOGIN PASSWORD '$panel_password';
CREATE ROLE luckperms LOGIN PASSWORD '$luckperms_password';
CREATE DATABASE panel OWNER ${NAME}_panel;
CREATE DATABASE luckperms OWNER luckperms;
SQL
    echo "== The core's configuration, $CONF"
    cat > "$CONF" <<TOML
# The core's configuration. Everything else is set in the panel.
listen = "127.0.0.1:8740"
data = "/var/lib/$NAME"
database = "postgres://${NAME}_panel:$panel_password@127.0.0.1:5432/panel"
TOML
    # What the modules with LuckPerms need to find their database. The Settings page shows these values.
    values=(--value PG_HOST=127.0.0.1 --value PG_PORT=5432 --value LUCKPERMS_DB=luckperms
      --value LUCKPERMS_DB_USER=luckperms --secret "LUCKPERMS_DB_PASSWORD=$luckperms_password")
  fi
  # The file holds the database's password, so only the core's user may read it.
  chown "$NAME:$NAME" "$CONF"
  chmod 600 "$CONF"

  echo "== The core as a service of systemd"
  cat > "$UNIT" <<SERVICE
[Unit]
Description=$NAME core
After=network-online.target postgresql.service
Wants=network-online.target

[Service]
Type=notify
User=$NAME
ExecStart=/opt/$NAME/core/core serve
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
SERVICE
  systemctl daemon-reload
  systemctl enable "$NAME-core"
  systemctl restart "$NAME-core"

  local listen
  listen=$(sed -n 's/^listen *= *"\(.*\)".*/\1/p' "$CONF")
  if [ -f "/opt/$NAME/agent/config.json" ]; then
    echo "== This machine is a node too: its agent"
    curl -fsSL "http://$listen/install-agent.sh" | bash
  fi

  echo "== The panel's admin password"
  runuser -u "$NAME" -- "/opt/$NAME/core/core" init "${values[@]}"
  echo
  "/opt/$NAME/core/core" version
  if [ "$first" = 1 ]; then
    echo "The core runs and listens on this machine alone, at http://$listen."
    echo "Next, a Cloudflare Tunnel that leads to that address gives the panel a public name: README.md says how."
  fi
}

main
