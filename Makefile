# make builds the panel with its web app, the agent, Base.jar and the two systemd units into dist/, and make check
# runs the tests and checks. make web, panel, agent or base builds one part.

.PHONY: all web panel agent base check clean

all: panel agent base
	cp cmd/chunkfleet/chunkfleet.service cmd/chunkfleet-agent/chunkfleet-agent.service dist/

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

check: web/node_modules
	go vet ./...
	go test ./...
	cd web && npm run typecheck && npm run lint
	cd base/java && ./gradlew --no-daemon check
	cd base/rust && cargo build --release --locked && cargo test --target x86_64-unknown-linux-gnu

clean:
	rm -rf dist web/build base/java/*/build base/rust/target
