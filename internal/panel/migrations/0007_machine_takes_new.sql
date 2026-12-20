-- No part of the panel ever set whether a machine takes new instances, so the
-- column goes.
ALTER TABLE machines DROP COLUMN takes_new;
