-- Moving a kept instance to another machine with its folder. move_to
-- names the machine it goes to once its agent has sent its folder to the
-- panel, and archive is the SHA-256 of that folder in the panel's file store
-- until the instance first runs on its new machine, whose agent unpacks it
-- before that start. Both are empty otherwise.
ALTER TABLE instances ADD COLUMN move_to VARCHAR(100) NOT NULL DEFAULT '';
ALTER TABLE instances ADD COLUMN archive VARCHAR(64) NOT NULL DEFAULT '';
