#!/bin/sh
# Test client: setup on Ubuntu, run as root. Usage: sh tools/test-client/setup.sh
set -e
R=${R:-/tmp/mc}; HERE=$(cd "$(dirname "$0")" && pwd)
chmod +x "$HERE"/*.sh   # in case a copy dropped the executable bit

# 1. Virtual screen (xvfb) and software Vulkan driver (mesa-vulkan-drivers), from Ubuntu's own archive.
apt-get update -q > /dev/null
apt-get install -y -q xvfb mesa-vulkan-drivers > /dev/null
command -v import > /dev/null || apt-get install -y -q imagemagick > /dev/null   # screen captures; usually present

# 2. Game files from Mojang, Fabric and Modrinth, each checked against its SHA-1.
mkdir -p "$R"
python3 -I "$HERE/prep.py" "$R"
