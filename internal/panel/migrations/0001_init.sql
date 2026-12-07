-- The panel's tables, as in section 4 of the architecture. Plain SQL that
-- SQLite and MariaDB both accept. Names are the keys, since they never change.

-- Values the whole network shares, and the admin token's hash.
CREATE TABLE settings (
    name VARCHAR(100) NOT NULL PRIMARY KEY,
    value TEXT NOT NULL
);

-- A machine and its agent. facts is the JSON its agent last reported. gen
-- changes with every change to what the machine should run.
CREATE TABLE machines (
    name VARCHAR(100) NOT NULL PRIMARY KEY,
    token_hash CHAR(64) NOT NULL UNIQUE,
    port_min INTEGER NOT NULL,
    port_max INTEGER NOT NULL,
    takes_new INTEGER NOT NULL DEFAULT 1,
    facts TEXT NOT NULL,
    gen INTEGER NOT NULL DEFAULT 1
);

-- One imported blueprint version, never changed. manifest is its JSON, and
-- the other columns repeat parts of it for queries.
CREATE TABLE blueprints (
    name VARCHAR(100) NOT NULL,
    version VARCHAR(100) NOT NULL,
    role VARCHAR(20) NOT NULL,
    platform VARCHAR(20) NOT NULL,
    kept INTEGER NOT NULL,
    manifest TEXT NOT NULL,
    PRIMARY KEY (name, version)
);

-- The admin's use of a blueprint. allowed_machines is a JSON list of machine
-- names, empty for every machine, and settings a JSON object of setting
-- values. next_number numbers the next instance, since numbers are never reused.
CREATE TABLE components (
    name VARCHAR(100) NOT NULL PRIMARY KEY,
    blueprint VARCHAR(100) NOT NULL,
    version VARCHAR(100) NOT NULL,
    memory INTEGER NOT NULL,
    cpu_weight INTEGER NOT NULL,
    allowed_machines TEXT NOT NULL,
    instance_count INTEGER NOT NULL,
    settings TEXT NOT NULL,
    next_number INTEGER NOT NULL,
    FOREIGN KEY (blueprint, version) REFERENCES blueprints (name, version)
);

-- One instance. desired is running, stopped or deleted, and a deleted
-- instance stays until its agent reports it gone. gen rises with every change.
CREATE TABLE instances (
    name VARCHAR(100) NOT NULL PRIMARY KEY,
    component VARCHAR(100) NOT NULL,
    machine VARCHAR(100) NOT NULL,
    port INTEGER NOT NULL,
    desired VARCHAR(10) NOT NULL,
    restart INTEGER NOT NULL DEFAULT 0,
    gen INTEGER NOT NULL DEFAULT 1,
    UNIQUE (machine, port),
    FOREIGN KEY (component) REFERENCES components (name),
    FOREIGN KEY (machine) REFERENCES machines (name)
);
