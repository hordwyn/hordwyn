-- 1.2.0: the task executor in the admin panel (issue #34, DEC-925, design
-- docs/design/task-executor.md section 8). Additive: a new table and an index on `jobs`.

-- One row per run of a maintenance task, from the panel (a job on the queue) or from `cli`
-- (in the shell's process). Task names are checked by the build, not here, so a later
-- release adds a task without a migration.
CREATE TABLE admin_task_runs (
  id uuid PRIMARY KEY,
  task text NOT NULL,
  -- the arguments as the build normalises them (kind, source, clear)
  args jsonb NOT NULL DEFAULT '{}',
  -- false: a dry run
  apply boolean NOT NULL,
  -- the dry run an apply from the panel was offered after
  dry_run_of uuid REFERENCES admin_task_runs(id) ON DELETE SET NULL,
  state text NOT NULL DEFAULT 'queued'
    CHECK (state IN ('queued', 'running', 'done', 'failed', 'cancelled')),
  actor_kind text NOT NULL CHECK (actor_kind IN ('user', 'cli')),
  actor_id uuid REFERENCES users(id) ON DELETE SET NULL,
  actor_name text,
  -- the `admin.task.*` job of a panel run; NULL for a cli run
  job_id uuid,
  phase text,
  done_count integer,
  total_count integer,
  -- short lines, at most 500; titles may appear, member names and secrets never
  log jsonb NOT NULL DEFAULT '[]',
  -- counts and the text report
  result jsonb,
  error text,
  cancel_requested boolean NOT NULL DEFAULT false,
  cancelled_by text,
  created_at timestamptz NOT NULL DEFAULT now(),
  started_at timestamptz,
  -- the last sign of life: a cli run without one for 15 minutes is taken as dead
  updated_at timestamptz NOT NULL DEFAULT now(),
  finished_at timestamptz
);

-- One active run on the instance, for the panel and cli alike (design Q5).
CREATE UNIQUE INDEX admin_task_runs_one_active ON admin_task_runs ((true))
  WHERE state IN ('queued', 'running');
CREATE INDEX admin_task_runs_recent ON admin_task_runs (created_at DESC);

-- The jobs a run queued (their payload names it): the run page counts them.
CREATE INDEX jobs_task_run ON jobs ((payload->>'task_run')) WHERE payload ? 'task_run';
