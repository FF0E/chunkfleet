-- How many instances of a component on demand, one whose blueprint is fresh,
-- wait for players. Its instance_count is then the most it runs at once.
ALTER TABLE components ADD COLUMN ready INTEGER NOT NULL DEFAULT 0;
