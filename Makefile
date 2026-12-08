# make builds the panel with its web app, the agent and Base.jar into dist/, and make check runs the tests and
# checks. make web, panel, agent or base builds one part. make release builds the two programs that a GitHub
# release carries.

.PHONY: all web panel agent base release check clean

all: panel agent base

# npm ci installs exactly the packages in package-lock.json, so it runs again only when that file changes.
web/node_modules: web/package-lock.json
	cd web && npm ci --no-audit --no-fund
	touch $@

web: web/node_modules
	cd web && npm run build

# The panel's program carries the web app, so the app builds first. cgo stays off, so each program is one static
# file that runs on any Linux.
panel: web
	CGO_ENABLED=0 go build -o dist/ ./cmd/chunkfleet

agent:
	CGO_ENABLED=0 go build -o dist/ ./cmd/chunkfleet-agent

# The base's Gradle build also runs its tests. Without a daemon, a build leaves no Gradle process behind.
base:
	cd base/java && ./gradlew --no-daemon build
	mkdir -p dist
	cp base/java/paper/build/libs/Base.jar dist/

# A release carries the panel and the agent for x86-64 Linux, which scripts/install.sh installs. -trimpath leaves this
# machine's paths out of the programs, -s -w their debug data, and -X gives them the release's version, such as
# make release VERSION=v1.2.0. Base.jar stays out, since the blueprints' build makes its own from this repository's
# source.
VERSION ?= dev
release_build = GOOS=linux GOARCH=amd64 CGO_ENABLED=0 go build -trimpath -ldflags "-s -w -X main.version=$(VERSION)"
release: web
	$(release_build) -o dist/chunkfleet-linux-amd64 ./cmd/chunkfleet
	$(release_build) -o dist/chunkfleet-agent-linux-amd64 ./cmd/chunkfleet-agent

check: web/node_modules
	go vet ./...
	go test ./...
	cd web && npm run typecheck && npm run lint
	cd base/java && ./gradlew --no-daemon check
	cd base/rust && cargo build --release --locked && cargo test --target x86_64-unknown-linux-gnu

clean:
	rm -rf dist web/build base/java/*/build base/rust/target
