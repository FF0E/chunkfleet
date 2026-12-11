#!/bin/sh
# Installs, upgrades or uninstalls Chunkfleet's panel and agent on this machine. Run it as root, with the same command
# each time:
#
#   curl -fsSL https://raw.githubusercontent.com/FF0E/chunkfleet/main/scripts/install.sh | sudo sh
#
# It shows what the machine has, then asks by number what to do: the panel, with an agent when the machine runs
# servers too; an agent, for a machine that runs servers for a panel elsewhere; or uninstall. The first argument panel,
# agent or uninstall answers that question, such as sudo sh install.sh agent. After agent, the panel's address and the
# machine's token, as the panel's Machines page shows them in a command, install an agent without any question:
#
#   curl -fsSL https://raw.githubusercontent.com/FF0E/chunkfleet/main/scripts/install.sh | sudo sh -s agent http://10.0.0.1:8080 TOKEN
#
# It downloads each program from Chunkfleet's latest release on GitHub. A first install also asks for the folder and
# the settings, writes the systemd unit and the settings file, starts the program and shows where it listens. An agent on the panel's machine joins that
# panel by itself. An upgrade keeps the folder and the settings and restarts the program. Uninstalling stops the
# program, an agent's servers included, removes its unit and the program, and deletes its data only when told to.
set -eu

if [ "$(id -u)" -ne 0 ]; then
	echo "Run this script as root, such as with sudo." >&2
	exit 1
fi

release=https://github.com/FF0E/chunkfleet/releases/latest/download
panel_conf=/var/lib/chunkfleet/chunkfleet.toml
agent_conf=/etc/chunkfleet-agent.toml
agent_data=/var/lib/chunkfleet-agent

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
# dash skips the EXIT trap when Ctrl+C ends the script, so Ctrl+C makes it exit, which runs the trap.
trap 'exit 130' INT

# The questions read the terminal, not standard input, which is the script itself when it comes through a pipe.

# ask QUESTION DEFAULT [SHOWN] prints the answer, or DEFAULT for an empty one, which the question shows as SHOWN.
ask() {
	printf '%s [%s]: ' "$1" "${3:-$2}" >/dev/tty
	read -r answer </dev/tty
	printf '%s\n' "${answer:-$2}"
}

# need QUESTION prints the answer, asking again until there is one.
need() {
	answer=
	while [ -z "$answer" ]; do
		printf '%s: ' "$1" >/dev/tty
		read -r answer </dev/tty
	done
	printf '%s\n' "$answer"
}

# choose FIRST LAST [DEFAULT] prints a number from FIRST to LAST, asking again until it gets one.
choose() {
	while :; do
		printf 'Choose a number%s: ' "${3:+ [$3]}" >/dev/tty
		read -r answer </dev/tty
		answer=${answer:-${3:-}}
		case $answer in
		'' | *[!0-9]*) ;;
		*) if [ "$answer" -ge "$1" ] && [ "$answer" -le "$2" ]; then break; fi ;;
		esac
		echo "Type a number from $1 to $2." >/dev/tty
	done
	printf '%s\n' "$answer"
}

# confirm QUESTION y|n asks a yes or no question with the given default, and succeeds on yes.
confirm() {
	if [ "$2" = y ]; then hint=Y/n; else hint=y/N; fi
	while :; do
		printf '%s [%s]: ' "$1" "$hint" >/dev/tty
		read -r answer </dev/tty
		case ${answer:-$2} in
		y | Y | yes | Yes) return 0 ;;
		n | N | no | No) return 1 ;;
		esac
	done
}

# setting KEY FILE prints a setting's value from a settings file, written as key = "value".
setting() {
	sed -n "s/^$1 *= *[\"']\([^\"']*\)[\"'].*/\1/p" "$2"
}

# folder PROGRAM prints the folder that the program's unit runs it from, and nothing when it is not installed.
folder() {
	if [ -f "/etc/systemd/system/$1.service" ]; then
		sed -n "s|^ExecStart=\(/.*\)/$1 .*|\1|p" "/etc/systemd/system/$1.service"
	fi
}

# version PROGRAM FILE prints the program's version, and nothing for one too old to tell.
version() {
	case $1 in
	chunkfleet) "$2" version 2>/dev/null | sed -n 's/^chunkfleet //p' ;;
	*) "$2" -version 2>/dev/null | sed -n 's/^chunkfleet-agent //p' ;;
	esac
}

# fetch PROGRAM downloads the program from the latest release into the temporary folder, and checks that it is a
# Linux program, since a proxy or a captive portal may answer with a web page instead.
fetch() {
	echo "Downloading $1-linux-amd64 from the latest release."
	curl -fL --progress-bar -o "$tmp/$1" "$release/$1-linux-amd64"
	# A Linux program starts with the four bytes 0x7f E L F.
	if [ "$(head -c 4 "$tmp/$1")" != "$(printf '\177ELF')" ]; then
		echo "The download of $1-linux-amd64 is not a Linux program." >&2
		exit 1
	fi
}

# put PROGRAM FILE FOLDER ARGUMENTS DESCRIPTION installs the program and writes its systemd unit.
put() {
	install -d "$3"
	install -m 755 "$2" "$3/$1"
	cat >"/etc/systemd/system/$1.service" <<EOF
# Written by Chunkfleet's scripts/install.sh, which replaces it at each upgrade.
[Unit]
Description=$5
After=network.target

[Service]
ExecStart=$3/$1 $4
Restart=on-failure
RestartSec=5s

[Install]
WantedBy=multi-user.target
EOF
}

put_panel() { put chunkfleet "$1" "$2" "serve -config $panel_conf" 'Chunkfleet panel'; }
put_agent() { put chunkfleet-agent "$1" "$2" "-config $agent_conf" 'Chunkfleet agent'; }

# upgraded PROGRAM NAME OLD prints what an upgrade did, with the versions it can tell.
upgraded() {
	new=$(version "$1" "$dir/$1")
	echo "Upgraded the $2${3:+ from $3}${new:+ to $new} and restarted it. ${4:-Its settings stay as they were.}"
}

ask_folder() {
	while :; do
		d=$(ask 'Folder to install in' /usr/local/bin)
		case $d in
		/?*) printf '%s\n' "${d%/}" && return ;;
		esac
		# systemd runs the program by this path, and takes only a full one.
		echo "Give the folder as a full path, such as /usr/local/bin." >/dev/tty
	done
}

ask_listen() {
	{
		echo 'Where should the panel listen?'
		echo '  1) 127.0.0.1:8080, only this machine: you open the panel through an SSH tunnel, the safest way'
		echo '  2) 0.0.0.0:8080, every address: other machines and your browser reach it directly'
		echo '  3) Another address and port'
	} >/dev/tty
	case $(choose 1 3 1) in
	1) echo 127.0.0.1:8080 ;;
	2) echo 0.0.0.0:8080 ;;
	3) need 'Address and port, such as 10.0.0.1:8080' ;;
	esac
}

# read_token sets token from the token itself or the line token = "..." that the Machines page shows, which stays
# hidden while it is pasted. It runs in the script's own shell, whose traps turn the echo back on after Ctrl+C.
read_token() {
	stty -echo </dev/tty
	trap 'stty echo </dev/tty; rm -rf "$tmp"' EXIT
	token=
	while [ -z "$token" ]; do
		printf '%s' 'The machine token from the Machines page, hidden as you paste it: ' >/dev/tty
		read -r line </dev/tty
		echo >/dev/tty
		token=$(printf '%s\n' "$line" | grep -o '[0-9a-fA-F]\{8\}-[0-9a-fA-F]\{4\}-[0-9a-fA-F]\{4\}-[0-9a-fA-F]\{4\}-[0-9a-fA-F]\{12\}' | head -n 1) || true
		[ -n "$token" ] || echo 'That is no machine token. Paste the token, or the whole line token = "...".' >/dev/tty
	done
	stty echo </dev/tty
	trap 'rm -rf "$tmp"' EXIT
}

# args_conf writes the agent's settings from the panel's address and the machine's token that came as arguments.
args_conf() {
	token=$arg_token
	panel=$arg_panel
	case $panel in
	http://* | https://*) ;;
	*) panel=http://$panel ;;
	esac
	(umask 077 && printf 'panel = "%s"\ntoken = "%s"\n' "$panel" "$token" >"$agent_conf")
}

# panel_url prints the address where an agent on the panel's own machine reaches it.
panel_url() {
	listen=$(setting listen "$panel_conf")
	case ${listen%:*} in
	'' | 0.0.0.0 | '[::]' | 127.*) echo "http://127.0.0.1:${listen##*:}" ;;
	*) echo "http://$listen" ;;
	esac
}

# join_panel writes the agent's settings for the panel on this machine, after adding the machine to it.
join_panel() {
	while :; do
		name=$(ask "This machine's name on the panel" main)
		if out=$("$panel_dir/chunkfleet" add-machine -config "$panel_conf" "$name" 2>&1); then
			break
		fi
		# A name the panel refuses gets asked again; any other error ends the script.
		case $out in
		*"already has a machine named"* | *"machine's name must be"*) echo "$out" >/dev/tty ;;
		*) echo "$out" >&2 && exit 1 ;;
		esac
	done
	(umask 077 && printf 'panel = "%s"\n%s\n' "$(panel_url)" "$(printf '%s\n' "$out" | grep '^token = ')" >"$agent_conf")
}

panel_dir=$(folder chunkfleet)
agent_dir=$(folder chunkfleet-agent)

echo 'Chunkfleet on this machine:'
if [ -n "$panel_dir" ]; then
	v=$(version chunkfleet "$panel_dir/chunkfleet")
	echo "  Panel  ${v:+$v }in $panel_dir, listening on $(setting listen "$panel_conf")"
else
	echo '  Panel  not installed'
fi
if [ -n "$agent_dir" ]; then
	v=$(version chunkfleet-agent "$agent_dir/chunkfleet-agent")
	echo "  Agent  ${v:+$v }in $agent_dir, connecting to $(setting panel "$agent_conf")"
else
	echo '  Agent  not installed'
fi
echo

what=${1:-}
# The panel's address and the machine's token for a new agent, from the command the Machines page shows.
arg_panel=${2:-}
arg_token=${3:-}
# A token pasted only in part stops the script before it changes anything.
if [ "$what" = agent ] && [ -n "$arg_panel" ]; then
	arg_token=$(printf '%s\n' "$arg_token" | grep -o '[0-9a-fA-F]\{8\}-[0-9a-fA-F]\{4\}-[0-9a-fA-F]\{4\}-[0-9a-fA-F]\{4\}-[0-9a-fA-F]\{12\}' | head -n 1) || true
	if [ -z "$arg_token" ]; then
		echo "After the panel's address comes the machine's token, as the Machines page shows it." >&2
		exit 1
	fi
fi
if [ -z "$what" ]; then
	if [ -z "$panel_dir" ]; then
		one='Install the panel'
	elif [ -n "$agent_dir" ]; then
		one='Upgrade the panel and the agent'
	else
		one='Upgrade the panel'
	fi
	if [ -z "$agent_dir" ]; then two='Install an agent'; else two='Upgrade the agent'; fi
	echo 'What do you want to do?'
	echo "  1) $one"
	echo "  2) $two"
	last=2
	if [ -n "$panel_dir$agent_dir" ]; then
		echo '  3) Uninstall'
		last=3
	fi
	echo '  0) Quit'
	case $(choose 0 $last) in
	0) exit 0 ;;
	1) what=panel ;;
	2) what=agent ;;
	3) what=uninstall ;;
	esac
	echo
fi

case $what in
panel)
	if [ -n "$panel_dir" ]; then
		dir=$panel_dir
		fetch chunkfleet
		if [ -n "$agent_dir" ]; then fetch chunkfleet-agent; fi
		echo
		old=$(version chunkfleet "$dir/chunkfleet")
		put_panel "$tmp/chunkfleet" "$dir"
		if [ -n "$agent_dir" ]; then
			old_agent=$(version chunkfleet-agent "$agent_dir/chunkfleet-agent")
			put_agent "$tmp/chunkfleet-agent" "$agent_dir"
		fi
		systemctl daemon-reload
		systemctl restart chunkfleet
		upgraded chunkfleet panel "$old"
		if [ -n "$agent_dir" ]; then
			systemctl restart chunkfleet-agent
			dir=$agent_dir
			upgraded chunkfleet-agent agent "$old_agent"
			echo 'Its servers keep running, and the new agent takes them over.'
		fi
	else
		with_agent=
		if [ -z "$agent_dir" ] && confirm 'Install an agent here too, so this machine also runs servers?' y; then
			with_agent=1
		fi
		fetch chunkfleet
		if [ -n "$with_agent" ]; then fetch chunkfleet-agent; fi
		dir=$(ask_folder)
		# Settings from an earlier install, which an uninstall keeps, stay as they are.
		admin=
		if [ ! -e "$panel_conf" ]; then
			listen=$(ask_listen)
			install -d -m 700 /var/lib/chunkfleet
			(umask 077 && printf 'listen = "%s"\ndatabase = "sqlite:chunkfleet.db"\nfiles = "files"\n' "$listen" >"$panel_conf")
			put_panel "$tmp/chunkfleet" "$dir"
			# The token comes before the first start, which would otherwise make one and only log it.
			admin=$("$dir/chunkfleet" reset-admin-token -config "$panel_conf" | sed -n 's/^New admin token, shown only this once: //p')
		else
			put_panel "$tmp/chunkfleet" "$dir"
			echo "Kept the panel's settings from an earlier install in $panel_conf."
		fi
		panel_dir=$dir
		if [ -n "$with_agent" ]; then
			if [ ! -e "$agent_conf" ]; then
				join_panel
			else
				echo "Kept the agent's settings from an earlier install in $agent_conf."
			fi
			put_agent "$tmp/chunkfleet-agent" "$dir"
		fi
		echo
		systemctl daemon-reload
		systemctl enable --now chunkfleet
		if [ -n "$with_agent" ]; then
			systemctl enable --now chunkfleet-agent
			echo "Installed the panel and an agent in $dir and started them."
		else
			echo "Installed the panel in $dir and started it. Next, add each machine that runs servers on the Machines"
			echo "page, and run this script there to install its agent."
		fi
		if [ -n "$admin" ]; then
			echo
			echo 'The admin token opens the panel. It is shown only this once, so copy it now:'
			echo "  $admin"
		fi
	fi
	;;
agent)
	if [ -n "$agent_dir" ]; then
		dir=$agent_dir
		fetch chunkfleet-agent
		echo
		old=$(version chunkfleet-agent "$dir/chunkfleet-agent")
		put_agent "$tmp/chunkfleet-agent" "$dir"
		# New settings from the arguments, as when the machine was added to the panel again with a new token.
		now=
		if [ -n "$arg_panel" ] && [ -z "$panel_dir" ]; then
			args_conf
			now="It now connects to $panel, with the token you gave."
		fi
		systemctl daemon-reload
		systemctl restart chunkfleet-agent
		upgraded chunkfleet-agent agent "$old" "$now"
		echo 'Its servers keep running, and the new agent takes them over.'
	else
		fetch chunkfleet-agent
		# On the panel's machine the agent goes beside the panel and joins it by itself. With the panel's address and
		# the token as arguments, it goes in the usual folder, and those settings replace any kept from before.
		dir=${panel_dir:-${arg_panel:+/usr/local/bin}}
		[ -n "$dir" ] || dir=$(ask_folder)
		if [ -n "$panel_dir" ]; then
			if [ -e "$agent_conf" ]; then
				echo "Kept the agent's settings from an earlier install in $agent_conf."
			else
				join_panel
			fi
		elif [ -n "$arg_panel" ]; then
			args_conf
		elif [ -e "$agent_conf" ]; then
			echo "Kept the agent's settings from an earlier install in $agent_conf."
		else
			panel=$(need "The panel's address, such as http://10.0.0.1:8080")
			case $panel in
			http://* | https://*) ;;
			*) panel=http://$panel ;;
			esac
			read_token
			(umask 077 && printf 'panel = "%s"\ntoken = "%s"\n' "$panel" "$token" >"$agent_conf")
		fi
		put_agent "$tmp/chunkfleet-agent" "$dir"
		echo
		systemctl daemon-reload
		systemctl enable --now chunkfleet-agent
		echo "Installed the agent in $dir and started it."
	fi
	;;
uninstall)
	if [ -n "$panel_dir" ] && [ -n "$agent_dir" ]; then
		echo 'Uninstall what?'
		echo '  1) The panel'
		echo '  2) The agent'
		echo '  3) Both'
		echo '  0) Nothing'
		case $(choose 0 3) in
		0) exit 0 ;;
		1) agent_dir= ;;
		2) panel_dir= ;;
		esac
	elif [ -z "$panel_dir$agent_dir" ]; then
		echo 'Neither the panel nor an agent is installed on this machine.'
		exit 0
	fi
	if [ -n "$agent_dir" ]; then
		if confirm 'Stop and remove the agent, and stop its servers on this machine?' n; then
			# The agent goes first, since it would start a kept server again that stopped without it.
			systemctl disable --now chunkfleet-agent
			for unit in $(systemctl list-units --type=service --all --plain --no-legend 'chunkfleet-*' | awk '{print $1}'); do
				if [ "$unit" != chunkfleet-agent.service ]; then systemctl stop "$unit"; fi
			done
			rm -f /etc/systemd/system/chunkfleet-agent.service "$agent_dir/chunkfleet-agent"
			systemctl daemon-reload
			echo 'Removed the agent and stopped its servers.'
			if [ -z "$panel_dir" ]; then echo 'Remove this machine on the Machines page too.'; fi
			if confirm "Also delete its settings and $agent_data, with every server's files and worlds?" n; then
				rm -rf "$agent_conf" "$agent_data"
				echo 'Deleted them.'
			else
				echo "Kept $agent_conf and $agent_data."
			fi
		fi
	fi
	if [ -n "$panel_dir" ]; then
		if confirm 'Stop and remove the panel?' n; then
			systemctl disable --now chunkfleet
			rm -f /etc/systemd/system/chunkfleet.service "$panel_dir/chunkfleet"
			systemctl daemon-reload
			echo 'Removed the panel. Agents elsewhere keep their servers running, but get no changes.'
			if confirm 'Also delete /var/lib/chunkfleet, with every setting, password and module of the panel?' n; then
				rm -rf /var/lib/chunkfleet
				echo 'Deleted it.'
			else
				echo 'Kept /var/lib/chunkfleet.'
			fi
		fi
	fi
	exit 0
	;;
*)
	echo 'Give panel, agent or uninstall, or nothing to choose from a list.' >&2
	exit 1
	;;
esac

# Last, where the programs listen.
echo
if [ "$what" = agent ] || [ -n "${with_agent:-}" ] || { [ "$what" = panel ] && [ -n "$agent_dir" ]; }; then
	local_api=$(setting local-api "$agent_conf")
	echo "The agent connects to the panel at $(setting panel "$agent_conf")."
	echo "Its local API for this machine's servers listens on ${local_api:-127.0.0.1:30065}."
	[ "$what" = agent ] && exit 0
	echo
fi
listen=$(setting listen "$panel_conf")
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
