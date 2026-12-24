-- A run's end is kept once. The core used to write it again after each of its own restarts, when the agent
-- reported it anew.
DELETE FROM instance_events a USING instance_events b
 WHERE a.instance = b.instance AND a.at = b.at AND a.kind = b.kind AND a.id > b.id;
DROP INDEX instance_events_by_instance;
CREATE UNIQUE INDEX instance_events_once ON instance_events (instance, at DESC, kind);

-- Which modules a node accepts, and closing a module, matter only to the scheduler of stage two, which brings
-- what it needs. A server runs on the node its module names.
DROP TABLE accepted_modules;
ALTER TABLE modules DROP COLUMN closing;

-- A server ends with its node. Removing a node used to leave its servers behind as if they could still start,
-- with a bridge token that still opened the core.
UPDATE instances i SET ended_at = now(), bridge_token = NULL, end_reason = 'its node was removed'
 WHERE ended_at IS NULL AND NOT EXISTS (SELECT 1 FROM nodes n WHERE n.id = i.node);
UPDATE modules SET switched_on = FALSE, instance = NULL WHERE instance IS NOT NULL AND persistent_node IS NULL;
