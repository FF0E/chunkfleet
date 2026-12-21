#!/bin/bash
# Zips each folder in packages/ into dist/packages/<name>.zip, with the lobby plugin built for Pumpkin.
#   scripts/build-packages.sh            the packages as they are
#   SMALL=1 scripts/build-packages.sh    test only: every SMP gets 1536M, so a whole network fits on a small machine
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT="$ROOT/dist/packages"
rm -rf "$OUT" && mkdir -p "$OUT"
cargo build --quiet --release -p lobby --target wasm32-wasip2 --manifest-path "$ROOT/Cargo.toml"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
for dir in "$ROOT"/packages/*/; do
  name=$(basename "$dir")
  cp -r "$dir" "$WORK/$name"
  if [ "$name" = lobby ]; then
    mkdir -p "$WORK/$name/plugins"
    cp "$ROOT/target/wasm32-wasip2/release/lobby.wasm" "$WORK/$name/plugins/lobby.wasm"
  fi
  if [ "${SMALL:-}" = 1 ] && [[ "$name" == smp-* ]]; then
    sed -i 's/^memory *= *"[0-9]*[GM]"/memory     = "1536M"/' "$WORK/$name/gamemode.toml"
  fi
  # Fixed dates, so the same folder always zips to the same file and the same fingerprint.
  find "$WORK/$name" -exec touch -d '2026-01-01 00:00:00' {} +
  (cd "$WORK/$name" && find . -type f | LC_ALL=C sort | zip -q -X -@ "$OUT/$name.zip")
  echo "$name.zip  $(sha256sum "$OUT/$name.zip" | cut -c1-16)"
done
