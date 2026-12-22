-- One name for one thing: a module was called a game mode here, and each upload of it a package.
ALTER TABLE game_modes RENAME TO modules;
ALTER TABLE package_versions RENAME TO module_versions;
ALTER TABLE module_versions RENAME COLUMN game_mode TO module;
ALTER TABLE node_modes RENAME TO accepted_modules;
ALTER TABLE accepted_modules RENAME COLUMN game_mode TO module;
ALTER TABLE instances RENAME COLUMN game_mode TO module;
