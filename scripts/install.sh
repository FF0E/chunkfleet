#!/bin/sh
# Installs or upgrades the panel or the agent. Run it as root. It asks whether to install the panel or the agent, then
# for the direct link to that program's file, where Enter takes the latest release's, or for the path of a file on the
# machine, such as a build of your own in dist/. Then it asks for the folder to install the program in, where Enter
# takes /usr/local/bin. Whatever the file is called, the program is chunkfleet or chunkfleet-agent there, and the
# systemd unit that the script writes into /etc/systemd/system runs it from there. It reloads systemd but starts and
# restarts nothing. Its arguments answer the questions in the same order:
#
#   curl -fsSL https://raw.githubusercontent.com/FF0E/chunkfleet/main/scripts/install.sh | sudo sh
#   sudo sh scripts/install.sh agent dist/chunkfleet-agent-linux-amd64 /usr/local/bin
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
panel)
	prog=chunkfleet
	args="serve -config /var/lib/chunkfleet/chunkfleet.toml"
	;;
agent)
	prog=chunkfleet-agent
	args="-config /etc/chunkfleet-agent.toml"
	;;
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

dir=${3:-}
if [ -z "$dir" ]; then
	printf 'Folder to install the %s in, or Enter for /usr/local/bin:\n> ' "$what" >/dev/tty
	read -r dir </dev/tty
	dir=${dir:-/usr/local/bin}
fi
# The unit runs the program by this path, and systemd takes only a full one.
case $dir in
/*) dir=${dir%/} ;;
*)
	echo "Give the folder as a full path, such as /usr/local/bin." >&2
	exit 1
	;;
esac

cat >"$tmp/$prog.service" <<EOF
# Written by Chunkfleet's scripts/install.sh, which replaces it at each upgrade.
[Unit]
Description=Chunkfleet $what
After=network.target

[Service]
ExecStart=$dir/$prog $args
Restart=on-failure
RestartSec=5s

[Install]
WantedBy=multi-user.target
EOF

install -d "$dir"
install -m 755 "$file" "$dir/$prog"
install -m 644 "$tmp/$prog.service" /etc/systemd/system/
systemctl daemon-reload
echo "Installed the $what as $dir/$prog, with the unit $prog.service. Nothing was started or restarted."
