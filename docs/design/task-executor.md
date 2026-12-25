# Design: task executor in the admin panel (1.1.0 design, issue #34)

Status: **agreed by the owner on 2026-12-25 (DEC-925)**, all recommended options. Design only: 1.1.0 ships this document and the
owner's ruling (a DEC line); the build is a later release (recommended: 1.2.0, after #23
maintenance mode and #32, see section 8). Each question has one option marked
**Recommended** and the alternatives. Sources: issue #34, `docs/handoff/v2-notes.md`
(addition 2026-11-20 "task executor in the frontend panel"), the code named in section 0.

## 0. Where we start (code of main, 2026-12-24)

- **Maintenance commands run from the shell only.** `cli` (`apps/cli`) opens the database
  directly, in its own process, with no web server and no worker. Each data command is a dry
  run unless `--apply` is given, and prints a text report:

  | Command | What it does | How the work runs |
  |---|---|---|
  | `refresh-failed [--kind K] [--apply]` | asks the sources again for items that never got their data | books with an Open Library id: one search per 50, in the `cli` process; the rest: `catalog.refresh` jobs for the worker |
  | `refresh-source <source> [--apply]` | asks one source again for every library item with its id (1.0.1) | `catalog.refresh` jobs |
  | `match-books [--apply \| --applied]` | finds the Open Library work of title-only books; `--applied` lists the log (`catalog_match_log`) | in the `cli` process (searches by title) |
  | `editions match [--apply]` | sets the edition of book entries added through an ISBN (1.1.0, DEC-871) | in the `cli` process |
  | `sessions orphaned [--apply]` | deletes sessions an undo before 1.0.1 left behind | one SQL pass in the `cli` process |
  | `reindex [--clear] [--now]` | queues every item, entry and companion for the search indexer; `--clear` empties the indexes first; `--now` indexes in the `cli` process (an instance without a worker) | outbox rows for the worker's indexer |
  | `storage report`, `storage evict` | storage use; eviction now | in the `cli` process |
  | `migrate [--dry-run]` | database migrations (every process also runs them at start) | in the `cli` process |
  | `admin promote`, `admin reset-password`, `admin reset-totp`, `admin disable-sso-only`, `setup reopen` | escape hatches (addendum-1 3.3, DEC-283) | in the `cli` process |
  | `secrets status`, `secrets rotate`, `secrets prune` | key file versions; rotation needs a SIGHUP of every process | in the `cli` process, writes the key file |

- **Audit.** `admin_audit` (actor kind `user`, `system` or `cli`; action; target; `detail`
  jsonb without secret values; client address; request id), kept 365 days (OD-13), shown on
  Admin > Audit log with a filter of 20 actions and a CSV export. The escape hatches write a
  row with actor `cli`. **The maintenance commands above write no audit row today.**
- **Already in the panel:** "Run eviction now" and the storage report (Admin > Storage and
  jobs, audit `eviction.run`), "Re-encrypt now" (Admin > Security, `secrets.rewrapped`),
  retry or discard a failed job (`job.retried`, `job.discarded`), the lane counts and the
  cron list.
- **Gated actions (DEC-191).** `require_fresh` asks for a fresh proof (password, TOTP or an
  OIDC round trip) that slides 15 minutes from the last gated action, capped at 60 minutes
  from the proof. Used for settings changes, role change, disable and delete of a user, and
  the key backup confirmation. Not used for eviction or re-encrypt.
- **Job queue** (`crates/jobs`). Postgres table `jobs`, lanes `interactive` >
  `user_import` > `background_refresh` > `prefetch`, then priority, then `run_at`; a
  `dedupe_key` holds one queued-or-running job per key; a 300 s lease renewed by a heartbeat;
  claims are fenced (DEC-844); retries with backoff, then `dead`. A job has no progress field
  and no cancel. Imports are the precedent for both: the import record carries counts that
  the page shows live, and `imports.cancel_requested` is checked every 25 rows.
- **Process shape.** One web process plus any number of workers (Operations, Roles). An
  instance may run without a worker (staging copies use `reindex --now`).

## 1. Which commands become tasks

**Q1. The set of tasks in the panel.**

- **Recommended: the six data-repair commands**, each with a dry run and an apply:
  `refresh-failed` (with the kind as a choice), `refresh-source` (the source from a list of
  the registered sources), `match-books` (plus a "What was changed" view of
  `catalog_match_log`, the `--applied` list), `editions match`, `sessions orphaned`, and
  `reindex` (dry run: the counts it would queue; apply with or without "empty the indexes
  first"). These are the commands release notes ask for (1.0.1 needed two of them); none of
  them touches secrets or accounts.
- Eviction, the storage report and "Re-encrypt now" stay where they are; the Tasks page
  links to them so an admin finds every maintenance action in one place.
- Alternative A: only `reindex` and `refresh-failed` first (smaller build; the 1.0.1 steps
  `sessions orphaned` and `refresh-source` would stay shell-only).
- Alternative B: every `cli` command, escape hatches included (see Q9 for why not).

## 2. Where a task runs

**Q2. In the web process, in the worker, or in a new process?**

- **Recommended: as a job on the queue** (kind `admin.task`, lane `user_import`, dedupe key
  `admin.task`), run by a worker. The web request only records the run and queues the job,
  so a long `match-books` (one search per book) does not hold a request open, survives a
  closed tab, and runs where the other jobs run. The task code is the code `cli` runs today
  (`server::book_stubs`, `server::editions_match`, `server::escape::orphaned_sessions`,
  the reindex functions), behind one small interface: name, arguments, `dry_run`, `apply`,
  a progress sink and a cancel check. `cli` keeps calling the same code in its own process.
- Lane `user_import`: an admin's bulk work, ahead of background refreshes (which a task
  itself may queue by the hundred), behind interactive work.
- When no worker claims the job within a minute, the run page says "Waiting for a worker"
  and points to `cli` (an instance without a worker).
- Alternative A: run in the web process on a background task. No queue round trip, but a
  restart loses the run silently and the web process does bulk work.
- Alternative B: lane `background_refresh`. The run would wait behind every queued refresh.

**Q3. Dry run first, then apply: what does apply use?**

- **Recommended: apply recomputes, and the panel only offers it after a dry run of the same
  task with the same arguments, at most 24 hours old.** The confirm dialog shows the dry
  run's counts; the apply result shows what was really done, next to the dry run. This
  keeps one code path with `cli` (whose `--apply` also recomputes).
- Alternative: store the dry run's plan (the list of items and matches) and apply exactly
  that list. What the admin saw is what is applied, but every task needs a stored plan
  format, and a plan goes stale when the data changes in between.

## 3. Who may run tasks

**Q4. Roles and proof.**

- **Recommended: admins only; a dry run needs no fresh proof, an apply does (DEC-191)**,
  like a settings change. A dry run changes nothing (it may call the sources, like opening a
  title does). Members see the usual "admins only" page.
- Break-glass: **none in the panel.** The shell is the break-glass: whoever has shell access
  runs `cli`, which works when the web process is down or no admin can sign in.
- Alternative A: a fresh proof for dry runs too (one more prompt for no safety gain).
- Alternative B: a separate "operator" role (no such role exists; more to explain).

## 4. Safety

**Q5. How many runs at a time?**

- **Recommended: one task run at a time on the instance**, enforced in the database (a
  unique index over the active runs, section 6), for panel and `cli` alike. A second start
  shows "Refresh failed titles is running, started by (admin) at 14:02" with a link to that
  run.
  The jobs a task queues (refreshes) are ordinary jobs and do not count.
- Alternative: one run per task. Two different tasks could then fight over the same books
  (for example `match-books` and `refresh-failed`).

**Q6. Confirmations.**

- **Recommended:** the existing confirm dialog for every apply, with the dry run's numbers
  ("Queue 412 refreshes for TVDB?"). For the two that delete or empty something
  (`sessions orphaned`, `reindex` with "empty the indexes first") the admin types the
  number shown, like a destructive confirm elsewhere.
- Alternative: one plain confirm for all.

**Q7. Maintenance mode (#23).**

- **Recommended:** while maintenance mode is on, applies are refused (they write) and dry
  runs are allowed (they read; their run record is the only write, and it may be lost on a
  rollback without harm). A running task does not block switching maintenance on, but
  `cli maintenance on --wait` waits for it like for any running job, and the Tasks page
  shows the switch state. If #23 is not built first, the task executor ships without this
  rule and adds it with #23.
- Alternative: refuse every task in maintenance mode, dry runs included.

**Q8. What if a task job runs twice?** A job can run twice (DEC-844, #32).

- **Recommended: every task is safe to run twice, proven by a test per task** that runs
  apply twice and checks the second run changes nothing. The six tasks are meant to be
  close to that already (`refresh-failed` and `refresh-source` queue deduped jobs,
  `match-books` and `editions match` look only at books without a work or edition,
  `sessions orphaned` deletes what is still orphaned); the tests confirm it.
- Alternative: a per-task lock with a lease (more code; the one-active rule of Q5 already
  keeps two runs apart except in the lease-lapse case).

## 5. How a run is shown

**Q9. Page, progress, log, result, cancel.**

- **Recommended:**
  - A ninth admin page, **Admin > Tasks**: one row per task with its last run (when, by
    whom, dry run or apply, outcome) and "Dry run". Below: the recent runs (panel and
    `cli`).
  - **A run page**: state (`queued`, `running`, `done`, `failed`, `cancelled`), a progress
    bar where the total is known (books to match, items to queue) else a phase line, a log
    of short lines (capped at 500 lines; titles may appear, secrets never), and the result
    (the counts the CLI prints, plus the text report). Live updates over the existing
    event stream, like import progress, with polling as the fallback.
  - **Follow-up jobs**: a task that queues jobs puts its run id in their payload; the run
    page shows "312 of 412 refreshes done, 3 failed" by counting those jobs.
  - **Cancel**: cooperative, like imports: a flag checked between batches. What is done
    stays done (applies log what they changed: `catalog_match_log` for `match-books`).
    Cancel also offers "Drop the 100 refreshes still queued".
  - **Retention**: run records 90 days (their audit rows 365 days, as all audit rows).
- Alternative A: no run page; the result as a toast and the audit row only. Not enough for
  a run of several minutes.
- Alternative B: a generic "job viewer" for every job kind. Larger, and most jobs have
  nothing to show.

## 6. Audit trail

**Q10. Which rows.**

- **Recommended:** `task.started` (task, arguments, dry run or apply, run id) and
  `task.finished` (state, counts, duration), plus `task.cancelled` with who cancelled.
  Actor `user` from the panel, `cli` from the shell: **`cli` runs of these commands write
  the same rows from now on**, closing today's gap. Details hold counts and arguments, not
  titles (the titles are in the run log). The three actions join the filter list of Admin >
  Audit log.
- Alternative: one row per run, written at the end only (a run that dies leaves no trace).

## 7. What stays shell-only

**Q11.**

- **Recommended, shell only:**
  - `migrate`: every process runs migrations at start; the panel runs the old build, so it
    cannot migrate to a new one.
  - `admin promote`, `admin reset-password`, `admin reset-totp`, `admin disable-sso-only`,
    `setup reopen`: escape hatches for when the panel cannot be reached or no admin can sign
    in (DEC-283). Role change and authenticator reset for a signed-in admin already exist on
    Admin > Users.
  - `secrets rotate`, `secrets prune`: they write the key file and need a SIGHUP of every
    process; the key file is not the web process's to change. `secrets status` stays too
    (Admin > Security already shows the locked rows).
  - `reindex --now` and `storage evict` without a worker: the `cli` path for instances
    without a worker.
  - `maintenance on|off` (#23): an admin switch of its own on the panel, not a task.
- Alternative: also offer `secrets rotate` in the panel (the web process would need write
  access to the key file and a way to signal the workers).

## 8. Migration (draft only, additive; number given at build time)

```sql
-- 000N_admin_task_runs.sql (DRAFT, not in migrations/ until the owner agreed the design)
CREATE TABLE admin_task_runs (
  id uuid PRIMARY KEY,
  task text NOT NULL,                 -- 'refresh_failed', 'refresh_source', 'match_books', ...
  args jsonb NOT NULL DEFAULT '{}',   -- kind, source, clear
  apply boolean NOT NULL,             -- false: dry run
  dry_run_of uuid REFERENCES admin_task_runs(id) ON DELETE SET NULL,
  state text NOT NULL DEFAULT 'queued'
    CHECK (state IN ('queued','running','done','failed','cancelled')),
  actor_kind text NOT NULL CHECK (actor_kind IN ('user','cli')),
  actor_id uuid REFERENCES users(id) ON DELETE SET NULL,
  actor_name text,
  job_id uuid,                        -- the admin.task job (NULL for a cli run)
  phase text,
  done_count int, total_count int,
  log jsonb NOT NULL DEFAULT '[]',    -- short lines, capped at 500
  result jsonb,                       -- counts and the text report
  error text,
  cancel_requested boolean NOT NULL DEFAULT false,
  created_at timestamptz NOT NULL DEFAULT now(),
  started_at timestamptz,
  finished_at timestamptz
);
-- one active run on the instance (Q5)
CREATE UNIQUE INDEX admin_task_runs_one_active ON admin_task_runs ((true))
  WHERE state IN ('queued','running');
CREATE INDEX admin_task_runs_recent ON admin_task_runs (created_at DESC);
```

A run left `running` by a dead worker is taken over when its job's lease lapses (the job is
claimed again and the task restarts from the beginning, which Q8 makes safe). A `cli` run
that dies leaves its row `running`: the next start treats a `cli` row without progress for
15 minutes as dead and marks it `failed`.

## 9. Steps once agreed (test-first, one commit each)

1. Migration and store for `admin_task_runs`; the one-active rule tested on Postgres.
2. The task interface; move the six commands behind it; `cli` uses it and writes run rows
   and audit rows; a run-twice test per task (Q8).
3. The `admin.task` job handler: progress, log, cancel, follow-up job counting.
4. REST and server functions (admin only; fresh proof for apply; one-active refusal with
   its code), OpenAPI.
5. Admin > Tasks and the run page; audit filter entries; English and German strings.
6. Maintenance mode rule (Q7) once #23 is in.
7. Docs: Operations (the panel next to each `cli` command), admin guide, release notes,
   CHANGELOG.

## Owner questions

Short answers are enough; "as recommended" covers all.

1. Tasks in the panel: the six repair commands (refresh failed, refresh one source, match
   books, match editions, orphaned sessions, reindex)? Or fewer to start?
2. Should apply ask for your password again (like changing settings), with dry runs free?
3. One task at a time for the whole instance: fine?
4. Promote, password reset, authenticator reset, SSO switch-off, setup reopen, secret key
   rotation and migrations stay shell-only: agreed?
5. In maintenance mode: dry runs allowed, applies refused?
6. Keep task runs for 90 days?
7. Build it in 1.2.0, after maintenance mode? Or later?
