-- Every setting of a module lives in setting_values: the standard ones, such as memory and slots, under their names
-- in gamemode.toml, and the package's own under their placeholders' names.
UPDATE game_modes SET setting_values = setting_values || jsonb_build_object('start_timeout', start_timeout::text) WHERE start_timeout <> 300;
ALTER TABLE game_modes DROP COLUMN start_timeout, DROP COLUMN min_ready, DROP COLUMN max_instances, DROP COLUMN idle_minutes;
