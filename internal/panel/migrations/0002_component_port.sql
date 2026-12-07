-- A component may pin the port of its instances. 0 means the lowest free port
-- of the machine's range.
ALTER TABLE components ADD COLUMN port INTEGER NOT NULL DEFAULT 0;
