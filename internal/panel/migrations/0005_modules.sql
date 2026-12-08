-- Blueprints are called modules now: the table of imported versions and each component's column that names one.
ALTER TABLE blueprints RENAME TO modules;
ALTER TABLE components RENAME COLUMN blueprint TO module;
