#!/bin/sh
# Installs or upgrades the panel and the agent from a release archive, chunkfleet-linux-amd64.tar.gz: the programs go
# into /usr/local/bin and their units into /etc/systemd/system, where the units expect them. It reloads systemd but
# starts and restarts nothing. Run it as root. It asks for the archive's link or a local path, where Enter takes the
# latest release, unless the link or path comes as its argument:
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
install -m 755 "$tmp/chunkfleet" "$tmp/chunkfleet-agent" /usr/local/bin/
install -m 644 "$tmp/chunkfleet.service" "$tmp/chunkfleet-agent.service" /etc/systemd/system/
systemctl daemon-reload
echo "Installed chunkfleet and chunkfleet-agent. Nothing was started or restarted."
