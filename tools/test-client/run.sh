#!/bin/sh
# Test client: start the 26.3 client (Fabric and Minescript) on a virtual screen and join a server.
# Usage: run.sh NAME HOST:PORT      N=1 run.sh ... starts a second client with its own screen, folder and pipe.
# Java comes from JAVA_HOME, or is java on the PATH: Minecraft 26.3 needs Java 25 or newer.
NAME=$1; SERVER=$2; N=${N:-0}; R=${R:-/tmp/mc}; HERE=$(cd "$(dirname "$0")" && pwd); G=$R/game$N
export DISPLAY=:$((99 + N)) TC_DIR="/tmp/tc$N" XDG_RUNTIME_DIR=/tmp/xdg ALSOFT_DRIVERS=null VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json
UUID=$(python3 -I -c "import hashlib,uuid,sys;h=bytearray(hashlib.md5(('OfflinePlayer:'+sys.argv[1]).encode()).digest());h[6]=h[6]&15|48;h[8]=h[8]&63|128;print(uuid.UUID(bytes=bytes(h)))" "$NAME")
mkdir -p /tmp/xdg; chmod 700 /tmp/xdg; mkdir -p "$G/minescript" "$TC_DIR"
[ -p "$TC_DIR/in" ] || mkfifo "$TC_DIR/in"; : > "$TC_DIR/out"
pgrep -f "Xvfb $DISPLAY " > /dev/null || { Xvfb $DISPLAY -screen 0 854x480x24 > /dev/null 2>&1 & sleep 1; }
cp "$HERE/control.py" "$G/minescript/"; printf '{"dir": "%s", "display": "%s"}' "$TC_DIR" "$DISPLAY" > "$G/minescript/control.json"
printf 'python="/usr/bin/python3"\nautorun[*]=control\n' > "$G/minescript/config.txt"
[ -f "$G/options.txt" ] || printf 'onboardAccessibility:false\nskipMultiplayerWarning:true\njoinedFirstServer:true\ntutorialStep:none\npauseOnLostFocus:false\nrenderDistance:6\nmaxFps:30\nsoundCategory_master:0.0\n' > "$G/options.txt"
cd "$G" && exec "${JAVA_HOME:+$JAVA_HOME/bin/}java" -Xmx2G -XX:StackShadowPages=32 --enable-native-access=ALL-UNNAMED --add-exports java.base/jdk.internal.misc=ALL-UNNAMED \
  -Dorg.lwjgl.system.SharedLibraryExtractPath="$R/natives" -DFabricMcEmu=" net.minecraft.client.main.Main " -Dfabric.addMods="$R/mods" \
  -cp "$(cat "$R/classpath.txt")" net.fabricmc.loader.impl.launch.knot.KnotClient \
  --username "$NAME" --version 26.3 --gameDir "$G" --assetsDir "$R/assets" --assetIndex "$(cat "$R/asset-index.txt")" --uuid "$UUID" \
  --accessToken 0 --versionType release --width 854 --height 480 --quickPlayPath quickplay.json --quickPlayMultiplayer "$SERVER"
