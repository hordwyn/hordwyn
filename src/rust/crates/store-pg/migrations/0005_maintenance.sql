-- 1.2.0: maintenance (issues #32, #23; DEC-928, DEC-929). Additive: nullable columns.

-- The last day whose usage totals the daily job wrote to the log: a second run of the job
-- claims nothing and writes nothing (#32).
ALTER TABLE instance_settings ADD COLUMN usage_funnel_reported date;

-- Maintenance mode (#23, DEC-929): on while `maintenance_since` is set. Workers claim no job
-- and the cron tick enqueues nothing while it is on; the web process refuses writes. It
-- survives a restart, so a new version starts in maintenance until an admin switches it off.
ALTER TABLE instance_settings
  ADD COLUMN maintenance_since timestamptz,
  ADD COLUMN maintenance_by text,
  ADD COLUMN maintenance_note text
    CHECK (maintenance_note IS NULL OR char_length(maintenance_note) <= 500);
