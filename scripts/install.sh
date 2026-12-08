#!/bin/sh
# Installs or upgrades the panel or the agent, and starts it. Run it as root. It asks whether to install the panel or
# the agent, then for the direct link to that program's file, where Enter takes the latest release's, or for the path
# of a file on the machine, such as a build of your own in dist/. Then it asks for the folder to install the program
# in, where Enter takes /usr/local/bin. Whatever the file is called, the program is chunkfleet or chunkfleet-agent
# there, and the systemd unit that the script writes into /etc/systemd/system runs it from there.
#
# At the panel's first install, the script asks where the panel listens, writes its bootstrap file
# /var/lib/chunkfleet/chunkfleet.toml and makes the admin token. At the agent's first install, it asks for the panel's
# address and the machine's token line from the Machines page, and writes the agent's settings file
# /etc/chunkfleet-agent.toml. Then it starts the program. An upgrade keeps that file and restarts the program. Last,
# the script shows where the program listens. Its arguments answer the questions in the same order, and it asks
# those left out:
#
#   curl -fsSL https://raw.githubusercontent.com/FF0E/chunkfleet/main/scripts/install.sh | sudo sh
#   sudo sh scripts/install.sh agent dist/chunkfleet-agent-linux-amd64
#   sudo sh scripts/install.sh panel dist/chunkfleet-linux-amd64 /usr/local/bin 127.0.0.1:8080
set -eu

if [ "$(id -u)" -ne 0 ]; then
	echo "Run this script as root, such as with sudo." >&2
	exit 1
fi

# ask QUESTION DEFAULT prints the answer, or the default for an empty one. The questions read the terminal, not
# standard input, which is the script itself when it comes through a pipe from curl.
ask() {
	printf '%s\n> ' "$1" >/dev/tty
	read -r answer </dev/tty
	printf '%s\n' "${answer:-$2}"
}

# setting KEY FILE prints a setting's value from a settings file, written as key = "value".
setting() {
	sed -n "s/^$1 *= *[\"']\([^\"']*\)[\"'].*/\1/p" "$2"
}

what=${1:-}
if [ -z "$what" ]; then
	what=$(ask 'Install the panel or the agent? Type panel or agent:' '')
fi
case $what in
panel)
	prog=chunkfleet
	conf=/var/lib/chunkfleet/chunkfleet.toml
	args="serve -config $conf"
	;;
agent)
	prog=chunkfleet-agent
	conf=/etc/chunkfleet-agent.toml
	args="-config $conf"
	;;
*)
	echo "Choose panel or agent." >&2
	exit 1
	;;
esac

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# dash skips the EXIT trap when Ctrl+C ends the script, so Ctrl+C makes it exit, which runs the trap.
trap 'exit 130' INT

latest=https://github.com/FF0E/chunkfleet/releases/latest/download/$prog-linux-amd64
src=${2:-}
if [ -z "$src" ]; then
	src=$(ask "Direct link to the $what's file or a path to it on this machine, or Enter for the latest release's:
$latest" "$latest")
fi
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
	dir=$(ask "Folder to install the $what in, or Enter for /usr/local/bin:" /usr/local/bin)
fi
# The unit runs the program by this path, and systemd takes only a full one.
case $dir in
/*) dir=${dir%/} ;;
*)
	echo "Give the folder as a full path, such as /usr/local/bin." >&2
	exit 1
	;;
esac

# The first install asks for the settings, and an upgrade keeps them.
first=
if [ ! -e "$conf" ]; then
	first=1
	if [ "$what" = panel ]; then
		listen=${4:-}
		if [ -z "$listen" ]; then
			listen=$(ask 'Address and port for the panel to listen on, or Enter for 127.0.0.1:8080, which only this machine reaches:' \
				127.0.0.1:8080)
		fi
	else
		panel=${4:-}
		if [ -z "$panel" ]; then
			panel=$(ask "The panel's address, or Enter for http://127.0.0.1:8080, the panel on this machine:" \
				http://127.0.0.1:8080)
		fi
		line=${5:-}
		if [ -z "$line" ]; then
			stty -echo </dev/tty
			trap 'stty echo </dev/tty; rm -rf "$tmp"' EXIT
			printf '%s\n> ' 'The line token = "..." from the Machines page, which stays hidden as you paste it:' >/dev/tty
			read -r line </dev/tty
			stty echo </dev/tty
			trap 'rm -rf "$tmp"' EXIT
			echo >/dev/tty
		fi
		# The line is pasted unseen, and a part of it would only show in the agent's log.
		case $line in
		'token = "'*'"') ;;
		*)
			echo 'Paste the whole line token = "..." that the Machines page shows for this machine.' >&2
			exit 1
			;;
		esac
	fi
fi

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

if [ -z "$first" ]; then
	systemctl restart "$prog"
	echo "Upgraded the $what at $dir/$prog and restarted it. Its settings in $conf stay as they were."
else
	if [ "$what" = panel ]; then
		install -d -m 700 /var/lib/chunkfleet
		(umask 077 && printf 'listen = "%s"\ndatabase = "sqlite:chunkfleet.db"\nfiles = "files"\n' "$listen" >"$conf")
		"$dir/$prog" reset-admin-token -config "$conf"
	else
		(umask 077 && printf 'panel = "%s"\n%s\n' "$panel" "$line" >"$conf")
	fi
	systemctl enable --now "$prog"
	echo "Installed the $what as $dir/$prog and started it. Its settings are in $conf."
fi

echo
if [ "$what" = agent ]; then
	local_api=$(setting local-api "$conf")
	echo "The agent connects to the panel at $(setting panel "$conf")."
	echo "Its local API for this machine's servers listens on ${local_api:-127.0.0.1:30065}."
	exit
fi

listen=$(setting listen "$conf")
port=${listen##*:}
host=${listen%:*}
case $host in
'' | 0.0.0.0 | '[::]')
	echo "The panel listens on port $port of every address of this machine. Open one of these in your browser:"
	for ip in $(hostname -I); do
		case $ip in
		*:*) echo "  http://[$ip]:$port" ;;
		*) echo "  http://$ip:$port" ;;
		esac
	done
	;;
127.* | '[::1]' | localhost)
	echo "The panel listens on $listen, which only this machine reaches. To open it, run this tunnel on your"
	echo "computer, with your login on this machine in place of you@MACHINE:"
	echo "  ssh -L $port:$host:$port you@MACHINE"
	echo "Then open http://127.0.0.1:$port in your browser."
	;;
*)
	echo "The panel listens on $listen. Open http://$listen in your browser."
	;;
esac
