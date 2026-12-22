-- The panel shows the newest instances, out of all there ever were.
CREATE INDEX instances_by_age ON instances (created_at DESC);
