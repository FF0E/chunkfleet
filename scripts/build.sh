#!/bin/bash
# Builds a release into dist/: the core for x86 and ARM, each a single static file that carries the
# panel's pages, the agent for both processors and the bridge; the core's install script; and the lobby's
# plugin, which the lobby module in the repository chunkfleet-modules carries. The workflow in .github/workflows
# runs it and publishes the result.
#
# BUILD names the build (a version such as v1.0.0), and RELEASE_URL is where the release's files will be, for
# the install script. Without them the script takes the program that lies next to it.
#
# Needs: Rust with the targets x86_64-unknown-linux-musl, aarch64-unknown-linux-musl and wasm32-wasip2,
# cargo-zigbuild with zig, Java 25 with Maven, and Node.js with npm. See README.md.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
NAME=$(tr -d '[:space:]' < NAME)
mkdir -p dist/embed

TARGETS=(--target x86_64-unknown-linux-musl --target aarch64-unknown-linux-musl)

echo "== the panel's pages, in the background"
LOG=$(mktemp)
(cd web && npm ci --silent && npm run -s typecheck && npm run -s lint && npm run -s format:check && npm run -s build) > "$LOG" 2>&1 &
PAGES=$!

echo "== the bridge"
(cd bridge && mvn -q -B package)
cp bridge/target/bridge.jar dist/embed/bridge.jar

echo "== the agent, x86 and ARM"
cargo zigbuild --release -p agent "${TARGETS[@]}"
for arch in x86_64 aarch64; do cp "target/$arch-unknown-linux-musl/release/agent" "dist/embed/agent-$arch"; done

wait "$PAGES" || { cat "$LOG" >&2; echo "The panel's pages did not build." >&2; exit 1; }
rm "$LOG"

echo "== the core, x86 and ARM, with everything above inside"
cargo zigbuild --release -p core-server "${TARGETS[@]}"
for arch in x86_64 aarch64; do cp "target/$arch-unknown-linux-musl/release/core" "dist/$NAME-core-$arch"; done

echo "== the lobby's plugin"
cargo build --release -p lobby --target wasm32-wasip2
cp target/wasm32-wasip2/release/lobby.wasm dist/lobby.wasm

sed "s|__NAME__|$NAME|; s|__RELEASE__|${RELEASE_URL:-}|" scripts/install-core.sh > dist/install-core.sh
(cd dist && sha256sum "$NAME"-core-* > SHA256SUMS)
echo
echo "Built into dist/:"
ls -l dist
