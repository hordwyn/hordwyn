-- 1.2.0: maintenance (issues #32, #23; code review round 3, R3-02 part 2; DEC-928..930).
-- Additive: nullable columns and one column with a default.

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

-- The episode-name sweep's last pick of a show and how many picks in a row left a season
-- due (the source is off, lost its key or dropped the show): such a show waits longer each
-- time and no longer keeps the head of the sweep (code review round 3, R3-02 part 2,
-- DEC-930).
ALTER TABLE catalog_items
  ADD COLUMN episodes_checked_at timestamptz,
  ADD COLUMN episodes_misses smallint NOT NULL DEFAULT 0;
