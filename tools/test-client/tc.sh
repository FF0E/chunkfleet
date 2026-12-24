#!/bin/sh
# Test client: send one call to control.py in the client and print the JSON result.
# Usage: tc.sh '{"fn":"player_orientation"}'      N=1 tc.sh ... talks to the second client.
D=/tmp/tc${N:-0}; n=$(wc -l < "$D/out")
printf '%s\n' "$1" | timeout 10 tee "$D/in" > /dev/null || { echo '{"ok": false, "error": "control.py is not running"}'; exit 1; }
i=0; while [ "$(wc -l < "$D/out")" -le "$n" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
tail -n +$((n + 1)) "$D/out"
