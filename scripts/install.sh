#!/bin/sh
# Installs or upgrades the panel or the agent. It puts the program into /usr/local/bin as chunkfleet or
# chunkfleet-agent, where its systemd unit expects it, whatever the file is called, and writes that unit, one of the
# two below, into /etc/systemd/system. It reloads systemd but starts and restarts nothing. Run it as root. It asks
# whether to install the panel or the agent, then for the direct link to that program's file, where Enter takes the
# latest release's, or for the path of a file on the machine, such as a build of your own in dist/. Its arguments
# answer the questions, panel or agent first, then the link or path:
#
#   curl -fsSL https://raw.githubusercontent.com/FF0E/chunkfleet/main/scripts/install.sh | sudo sh
#   sudo sh scripts/install.sh agent dist/chunkfleet-agent-linux-amd64
set -eu

if [ "$(id -u)" -ne 0 ]; then
	echo "Run this script as root, such as with sudo." >&2
	exit 1
fi

# The questions read the terminal, not standard input, which is the script itself when it comes through a pipe from
# curl.
what=${1:-}
if [ -z "$what" ]; then
	printf 'Install the panel or the agent? Type panel or agent:\n> ' >/dev/tty
	read -r what </dev/tty
fi
case $what in
panel) prog=chunkfleet ;;
agent) prog=chunkfleet-agent ;;
*)
	echo "Choose panel or agent." >&2
	exit 1
	;;
esac

latest=https://github.com/FF0E/chunkfleet/releases/latest/download/$prog-linux-amd64
src=${2:-}
if [ -z "$src" ]; then
	printf "Direct link to the %s's file or a path to it on this machine, or Enter for the latest release's:\n%s\n> " \
		"$what" "$latest" >/dev/tty
	read -r src </dev/tty
	src=${src:-$latest}
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

case $src in
http://* | https://*)
	curl -fL --progress-bar -o "$tmp/$prog" "$src"
	file=$tmp/$prog
	;;
*)
	file=$src
	;;
esac

# A Linux program starts with the four bytes 0x7f E L F, so a link to a web page or a wrong file stops here.
if [ "$(head -c 4 "$file")" != "$(printf '\177ELF')" ]; then
	echo "$src is not a Linux program. Give the direct link to $prog-linux-amd64, or a path to it." >&2
	exit 1
fi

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

install -m 755 "$file" "/usr/local/bin/$prog"
install -m 644 "$tmp/$prog.service" /etc/systemd/system/
systemctl daemon-reload
echo "Installed the $what as /usr/local/bin/$prog, with the unit $prog.service. Nothing was started or restarted."
