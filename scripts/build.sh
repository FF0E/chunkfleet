#!/bin/bash
# Builds a release into dist/: the core for x86 and ARM, each a single static file that carries the
# panel's pages, the agent for both processors and the bridge; the packages of the first content; and the
# core's install script. The workflow in .github/workflows runs it and publishes the result.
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

echo "== the bridge"
(cd bridge && mvn -q -B package)
cp bridge/target/bridge.jar dist/embed/bridge.jar

echo "== the agent, x86 and ARM"
for target in x86_64 aarch64; do
  cargo zigbuild -q --release -p agent --target "$target-unknown-linux-musl"
  cp "target/$target-unknown-linux-musl/release/agent" "dist/embed/agent-$target"
done

echo "== the panel's pages"
(cd web && npm ci --silent && npm run -s typecheck && npm run -s lint && npm run -s build)

echo "== the core, x86 and ARM, with everything above inside"
for target in x86_64 aarch64; do
  cargo zigbuild -q --release -p core-server --target "$target-unknown-linux-musl"
  cp "target/$target-unknown-linux-musl/release/core" "dist/$NAME-core-$target"
done

echo "== the packages"
scripts/build-packages.sh

sed "s|__NAME__|$NAME|; s|__RELEASE__|${RELEASE_URL:-}|" scripts/install-core.sh > dist/install-core.sh
(cd dist && sha256sum "$NAME"-core-* > SHA256SUMS)
echo
echo "Built into dist/:"
ls -la dist | grep -v '^total'
