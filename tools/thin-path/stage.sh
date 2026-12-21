#!/bin/bash
# Stages the thin path test: the two packages, the prepared Paper folder, Java, Velocity and the bridge go into
# a store folder under their SHA-256, and the hand written list names them. Usage: stage.sh OUT_DIR
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd); OUT=${1:?OUT_DIR}; STORE=$OUT/store
SMP=6f2c1a90-0b0e-4a3c-9d63-2a7e8b1c0001; VEL=6f2c1a90-0b0e-4a3c-9d63-2a7e8b1c0002
rm -rf "$OUT"; mkdir -p "$STORE" "$OUT/work"
put() { local sha; sha=$(sha256sum "$1" | cut -d' ' -f1); cp "$1" "$STORE/$sha"; echo "$sha"; }
size() { stat -c %s "$STORE/$1"; }
# The bridge's saved registry: the SMP is the lobby here, since the thin path has no lobby yet.
mkdir -p "$OUT/work/velocity" && cp -r "$HERE/velocity/." "$OUT/work/velocity/"
cat > "$OUT/work/velocity/plugins/bridge/registry.json" <<JSON
{"version": 1, "settled": true, "lobby": "smp-paper",
 "modes": [{"name": "smp-paper", "label": "SMP on Paper", "icon": "grass_block", "order": 1, "closing": false, "players": 0}],
 "instances": [{"id": "$SMP", "game_mode": "smp-paper", "address": "127.0.0.1:30000", "slots": 50, "bridge": false, "state": "starting", "accepting": true, "closing": false, "players": 0}]}
JSON
(cd "$OUT/work/velocity" && zip -q -r ../velocity.zip .)
(cd "$HERE/smp-paper" && zip -q -r "$OUT/work/smp-paper.zip" .)
# The prepared Paper folder, with the launcher under its fixed name.
cp -a /root/test/prepared/paper "$OUT/work/paper" && mv "$OUT/work/paper/paper.jar" "$OUT/work/paper/launcher.jar"
tar -czf "$OUT/work/paper.tar.gz" -C "$OUT/work/paper" .
JAVA=$(put /root/dl/jdk25/jdk.tar.gz); PAPER=$(put "$OUT/work/paper.tar.gz"); VJAR=$(put /root/dl/velocity/velocity-4.4.1-1.jar)
BRIDGE=$(put /home/user/bridge/target/bridge.jar); VPKG=$(put "$OUT/work/velocity.zip"); SPKG=$(put "$OUT/work/smp-paper.zip")
FLAGS='["-XX:+UseG1GC", "-XX:+DisableExplicitGC"]'
cat > "$OUT/list.json" <<JSON
{
  "version": 1,
  "node": {"game_address": "127.0.0.1", "port_min": 30000, "port_max": 30999, "compression": false, "core": "http://127.0.0.1:18080"},
  "files": [
    {"sha256": "$JAVA", "size": $(size $JAVA), "kind": "tar_gz"},
    {"sha256": "$PAPER", "size": $(size $PAPER), "kind": "tar_gz"},
    {"sha256": "$VJAR", "size": $(size $VJAR), "kind": "file"},
    {"sha256": "$BRIDGE", "size": $(size $BRIDGE), "kind": "file"},
    {"sha256": "$VPKG", "size": $(size $VPKG), "kind": "zip"},
    {"sha256": "$SPKG", "size": $(size $SPKG), "kind": "zip"}
  ],
  "instances": [
    {"id": "$VEL", "game_mode": "velocity", "platform": "velocity", "persistent": true, "restart": 0, "memory_mb": 1024, "heap_mb": 512,
     "cpu_weight": 400, "java": "$JAVA", "software": "$VJAR", "layers": [], "package": "$VPKG", "files": [], "render": [], "managed": [],
     "values": {}, "flags": $FLAGS, "start": [], "port": 25565, "ports": [], "slots": 500, "forwarding_secret": "thin-path-secret",
     "bridge": {"jar": "$BRIDGE", "token": "no-core-in-the-thin-path"}, "start_timeout": 120},
    {"id": "$SMP", "game_mode": "smp-paper", "platform": "paper", "persistent": true, "restart": 0, "memory_mb": 3072, "heap_mb": 2048,
     "java": "$JAVA", "software": "$PAPER", "layers": [], "package": "$SPKG", "files": [], "render": [], "managed": [],
     "values": {}, "flags": $FLAGS, "start": [], "port": 30000, "ports": [], "slots": 50, "forwarding_secret": "thin-path-secret",
     "start_timeout": 300}
  ],
  "delete": []
}
JSON
echo "staged in $OUT"
