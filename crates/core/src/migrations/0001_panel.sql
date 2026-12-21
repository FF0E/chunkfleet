-- The panel database: nodes, game modes, package versions, settings, the store's index, and the history of
-- instances by UUID with the reason each one ended. Migration files are only ever added, never edited.

CREATE TABLE settings (
    name  TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Values for placeholders that every package can use, from the Settings page, such as PG_HOST.
CREATE TABLE network_values (
    name   TEXT PRIMARY KEY,
    value  TEXT NOT NULL,
    secret BOOLEAN NOT NULL DEFAULT FALSE
);

CREATE TABLE nodes (
    id             UUID PRIMARY KEY,
    name           TEXT NOT NULL UNIQUE,
    token_hash     TEXT UNIQUE,
    enroll_hash    TEXT UNIQUE,
    enroll_expires TIMESTAMPTZ,
    memory_mb      BIGINT NOT NULL DEFAULT 0,
    game_address   TEXT NOT NULL DEFAULT '127.0.0.1',
    port_min       INTEGER NOT NULL DEFAULT 30000,
    port_max       INTEGER NOT NULL DEFAULT 30999,
    core_url       TEXT NOT NULL DEFAULT '',
    compression    BOOLEAN NOT NULL DEFAULT FALSE,
    arch           TEXT,
    facts          JSONB,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- The store: each file under the SHA-256 of its content.
CREATE TABLE files (
    sha256     TEXT PRIMARY KEY,
    kind       TEXT NOT NULL,
    size       BIGINT NOT NULL,
    origin     TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE game_modes (
    name            TEXT PRIMARY KEY,
    layer           BOOLEAN NOT NULL,
    active          TEXT,
    setting_values  JSONB NOT NULL DEFAULT '{}',
    min_ready       INTEGER NOT NULL DEFAULT 1,
    max_instances   INTEGER NOT NULL DEFAULT 10,
    idle_minutes    INTEGER NOT NULL DEFAULT 10,
    start_timeout   INTEGER NOT NULL DEFAULT 300,
    closing         BOOLEAN NOT NULL DEFAULT FALSE,
    persistent_node UUID REFERENCES nodes (id) ON DELETE SET NULL,
    switched_on     BOOLEAN NOT NULL DEFAULT FALSE,
    restart         BIGINT NOT NULL DEFAULT 0,
    instance        UUID,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Every upload is a new version, stored under its fingerprint. pinned holds the exact build of the server
-- software chosen when the version was first activated.
CREATE TABLE package_versions (
    sha256      TEXT PRIMARY KEY,
    game_mode   TEXT NOT NULL REFERENCES game_modes (name) ON DELETE CASCADE,
    manifest    JSONB NOT NULL,
    origin      TEXT NOT NULL,
    pinned      JSONB,
    uploaded_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Which game modes each node accepts. The Nodes page and the Game modes page edit the same rows.
CREATE TABLE node_modes (
    node      UUID NOT NULL REFERENCES nodes (id) ON DELETE CASCADE,
    game_mode TEXT NOT NULL REFERENCES game_modes (name) ON DELETE CASCADE,
    PRIMARY KEY (node, game_mode)
);

-- Downloaded server software and Java, by a key such as java/25/x86_64 or paper/26.3/277.
CREATE TABLE software (
    key         TEXT PRIMARY KEY,
    sha256      TEXT,
    detail      JSONB NOT NULL DEFAULT '{}',
    error       TEXT,
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- The history of instances. A log line, a record or a player report that names a UUID can be traced to its
-- game mode, node, version and lifetime long after the instance is gone.
CREATE TABLE instances (
    id           UUID PRIMARY KEY,
    game_mode    TEXT NOT NULL,
    node         UUID,
    version      TEXT,
    persistent   BOOLEAN NOT NULL,
    bridge_token TEXT UNIQUE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    ended_at     TIMESTAMPTZ,
    end_reason   TEXT,
    deleted_at   TIMESTAMPTZ
);

-- What happened to an instance: crashes, memory kills, restarts.
CREATE TABLE instance_events (
    id       BIGSERIAL PRIMARY KEY,
    instance UUID NOT NULL,
    at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    kind     TEXT NOT NULL,
    detail   TEXT NOT NULL
);
CREATE INDEX instance_events_by_instance ON instance_events (instance, at DESC);
