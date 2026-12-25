-- 1.2.0: maintenance (issue #32, DEC-928). Additive: nullable columns.

-- The last day whose usage totals the daily job wrote to the log: a second run of the job
-- claims nothing and writes nothing (#32).
ALTER TABLE instance_settings ADD COLUMN usage_funnel_reported date;
