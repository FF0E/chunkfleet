-- A closed mode is out of the lobby's menu and Velocity's view, so it takes
-- no new players while its running rounds finish. A removed component waits
-- only until its agents report its instances gone, then goes.
ALTER TABLE components ADD COLUMN closed INTEGER NOT NULL DEFAULT 0;
ALTER TABLE components ADD COLUMN removed INTEGER NOT NULL DEFAULT 0;

-- The number a removed component would have given its next instance, so a
-- component made again under its name never reuses an instance's name.
CREATE TABLE removed_components (
    name VARCHAR(100) NOT NULL PRIMARY KEY,
    next_number INTEGER NOT NULL
);
