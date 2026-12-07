#!/bin/sh
# Installs or upgrades the panel and the agent from a release archive, chunkfleet-linux-amd64.tar.gz: the programs go
# into /usr/local/bin, where their systemd units expect them, and the script writes the units, below, into
# /etc/systemd/system. It reloads systemd but starts and restarts nothing. Run it as root. It asks for the archive's
# link or a local path, where Enter takes the latest release, unless the link or path comes as its argument:
#
#   curl -fsSL https://raw.githubusercontent.com/FF0E/chunkfleet/main/scripts/install.sh | sudo sh
#   sudo sh install.sh chunkfleet-linux-amd64.tar.gz
set -eu

latest=https://github.com/FF0E/chunkfleet/releases/latest/download/chunkfleet-linux-amd64.tar.gz

if [ "$(id -u)" -ne 0 ]; then
	echo "Run this script as root, such as with sudo." >&2
	exit 1
fi

if [ $# -gt 0 ]; then
	src=$1
else
	# The terminal, not standard input, which is the script itself when it comes through a pipe from curl.
	printf 'Download link or path of the archive, or Enter for the latest release:\n%s\n> ' "$latest" >/dev/tty
	read -r src </dev/tty
	src=${src:-$latest}
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

case $src in
http://* | https://*)
	curl -fL --progress-bar -o "$tmp/release.tar.gz" "$src"
	archive=$tmp/release.tar.gz
	;;
*)
	archive=$src
	;;
esac

tar -xzf "$archive" -C "$tmp"

cat >"$tmp/chunkfleet.service" <<'EOF'
# The Chunkfleet panel as a systemd unit: /etc/systemd/system/chunkfleet.service, where scripts/install.sh
# installs it.
[Unit]
Description=Chunkfleet panel
After=network.target

[Service]
# Root, inside the sandbox below. The bootstrap file, the database and the blueprint files live in
# /var/lib/chunkfleet, which only root may enter.
StateDirectory=chunkfleet
StateDirectoryMode=0700
ExecStart=/usr/local/bin/chunkfleet serve -config /var/lib/chunkfleet/chunkfleet.toml
Restart=always
RestartSec=5
# Go keeps its memory below GOMEMLIMIT, under the hard limit. The panel weighs least for CPU, and when
# the machine runs out of memory it goes before Velocity, the lobby and MariaDB (architecture, section 7).
Environment=GOMEMLIMIT=100MiB
MemoryMax=128M
CPUWeight=10
OOMScoreAdjust=500
# The rest of the system is read only, homes, devices and other processes are hidden, and there is no
# way to gain privileges or change the kernel.
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
ProtectProc=invisible
NoNewPrivileges=yes
CapabilityBoundingSet=
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
RestrictNamespaces=yes
RestrictSUIDSGID=yes
LockPersonality=yes
MemoryDenyWriteExecute=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectKernelLogs=yes
ProtectControlGroups=yes
SystemCallArchitectures=native
SystemCallFilter=@system-service

[Install]
WantedBy=multi-user.target
EOF

cat >"$tmp/chunkfleet-agent.service" <<'EOF'
# The Chunkfleet agent as a systemd unit: /etc/systemd/system/chunkfleet-agent.service, where
# scripts/install.sh installs it.
[Unit]
Description=Chunkfleet agent
After=network.target

[Service]
# Root, so the agent runs in systemd mode: each server is a unit of its own, with its own user, limits and
# sandboxing, and keeps running when the agent stops; the next agent adopts it. The agent itself is not
# sandboxed, since it could do through a server's unit whatever its own unit forbade. Its data folder is
# /var/lib/chunkfleet-agent.
ExecStart=/usr/local/bin/chunkfleet-agent -config /etc/chunkfleet-agent.toml
Restart=always
RestartSec=5
# Go keeps its memory below GOMEMLIMIT, under the hard limit, and the agent weighs least for CPU
# (architecture, section 7).
Environment=GOMEMLIMIT=100MiB
MemoryMax=128M
CPUWeight=10

[Install]
WantedBy=multi-user.target
EOF

install -m 755 "$tmp/chunkfleet" "$tmp/chunkfleet-agent" /usr/local/bin/
install -m 644 "$tmp/chunkfleet.service" "$tmp/chunkfleet-agent.service" /etc/systemd/system/
systemctl daemon-reload
echo "Installed chunkfleet and chunkfleet-agent. Nothing was started or restarted."
