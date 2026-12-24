# Plan: maintenance for 1.2.0 (package M: #32, #23, #31, #33)

Written 2026-12-24 from the issues, OT-37/38/39 in `docs/handoff/owner-test-2026-11-15.md`,
DEC-844, DEC-851, DEC-860 and the code of main. No owner decisions are expected; where a
choice could be the owner's, it is marked **Recommended default** and the build takes it
unless the owner says otherwise.

## Summary

| Issue | Recommended approach | Migration | Size |
|---|---|---|---|
| #33 CI stalls | diagnose first (lock waits, checkpoints, slow statements in the CI Postgres log), then non-durable Postgres settings for test services | none (CI only) | small |
| #32 run twice | per job, claim before the effect (the DEC-860 pattern); a listing test of every job kind | one column (funnel day) | medium |
| #23 maintenance mode | a flag in `instance_settings`; one middleware refuses writes; the claim query and the cron tick skip while it is on; `cli maintenance on\|off\|status` | three columns | medium |
| #31 chrono | 1.2.0: pin the date rules with tests, chrono-tz to jiff, one helper for the UTC marker; later: chrono to jiff for instants | none | large; split |

Order: #33 (makes every later pipeline trustworthy), #32, #23 (uses the same claim and cron
code as #32), #31 part 1. Each on its own branch, tests first, DEC lines, CHANGELOG under
`[Unreleased]`, as in `docs/handoff/1.2.0-plan.md`. The two migrations are additive and go
into one 1.2.0 migration file if they land together; the upgrade seed and `upgrade-test`
cover them.

---

## #33 One-off CI stalls on the shared runner (OT-39)

**What we know.** Tag pipeline of v1.0.0: `people.spec.ts:152` failed once in `signUp`; the
`sign_up` server function got no answer for 12 s while the server logged a `COMMIT` that
took exactly 10.000 s (sqlx slow statement). Earlier timing failures: DEC-849, DEC-850. The
sign-up path takes no explicit lock; `users_self_companion_fk` is deferrable, so it is
checked at commit. The `e2e` job uses a `postgres:18.6-alpine` service with default
settings; Playwright retries once in CI (`retries: process.env.CI ? 1 : 0`). The runner
shares the production host.

**Approach (recommended): measure, then remove disk flushes from test databases.**

1. Diagnose. Give the Postgres service of `e2e` (and `test`) logging arguments through the
   service `command:` in `.gitlab-ci.yml`: `log_lock_waits=on`, `deadlock_timeout=1s`,
   `log_checkpoints=on`, `log_min_duration_statement=1000`, `log_temp_files=0`. Set
   `CI_DEBUG_SERVICES: "true"` on the job so the service log appears in the job log. Keep
   the existing `nproc` / `meminfo` line and add a `cat /proc/pressure/io` before and after
   the Playwright run (when the kernel offers it), so a slow disk shows up as I/O pressure.
2. Read one or two pipelines. A lock wait names both PIDs and queries; a checkpoint line
   that coincides with the slow `COMMIT` points at the disk. A value of exactly 10 s may
   also be a timer: look for any 10 s setting on the path (pool acquire, Playwright or
   server timeouts) before blaming the disk.
3. Mitigate. If it is the disk (the likely case for a shared host): run the test services
   with `fsync=off`, `synchronous_commit=off`, `full_page_writes=off`. Postgres documents
   these as non-durable settings for data that can be thrown away; a CI database is. A
   `COMMIT` then no longer waits for a WAL flush on the host's disk.
4. If it is a lock: fix the app (a real bug, the same class as DEC-850), with a test.

- Alternative: a runner that does not share the production host. It removes the
  interference for good (and keeps CI load off production), but costs a machine or minutes.
  **Recommended default:** stay on the shared runner with step 3; move only if stalls recur
  after it. The runner is the owner's call if it comes to that.
- Alternative: more Playwright retries. Hides the stall instead of explaining it; not
  recommended.

**Test / proof.** No unit test can reproduce a host stall. Proof is the pipeline log: the
diagnosis settings are in place and three consecutive full pipelines (FULL_CI) pass `e2e`
without a retry, with no lock wait and no statement over 1 s in the service log.

**Steps.** (1) diagnosis settings, one commit; (2) read the logs, write the finding as a
DEC; (3) the mitigation or the app fix; (4) after three green runs, drop the noisiest log
settings (keep `log_lock_waits`).

**Risks.** `fsync=off` hides app bugs that only show with slow commits. That class is not
what the e2e suite tests; the `test` job can keep durable settings if wanted. Service
logging makes the job log longer.

**Migration:** none.

---

## #32 Background jobs that are not safe to run twice (OT-37 part 2)

**Where we start.** Jobs are at least once: the claim is fenced (DEC-844), so a stale worker
cannot overwrite a newer claim's state, but its handler is not interrupted. A job runs twice
when its lease (300 s, renewed every 100 s) lapses while the first worker still runs, or
after a crash. Part 1 (notifications, #6) is done: a run claims a delivery before sending
(DEC-860). Left, from DEC-844 and OT-37:

| Job | What happens twice | Where |
|---|---|---|
| `usage.funnel_daily` | the `metrics` log events of yesterday are written again (the purge is harmless) | `crates/api/src/usage.rs` `daily`, handler `UsageDaily` in `apps/server/src/handlers.rs` |
| `secrets.rewrap` | a second `secrets.rewrapped` audit row; with rows left that no loaded key opens ("locked"), every run writes one | handler `Rewrap`; `rewrap_all` in `crates/api/src/admin/mod.rs`; `rewrap_batch` in `crates/auth/src/admin_pg.rs` |
| `import.run` (concurrent) | both runs process every row from the cursor: lists created twice by name, spurious op-id row errors | `crates/importers/src/runner.rs` `run_rows`; `crates/importers/src/pg.rs` `save` |
| `catalog.refresh` (concurrent) | an extra pin of the cover asset, so it is never evicted | handler `Refresh`; `AssetService::pin` in `crates/assets/src/service.rs`; `App::set_cover_asset` |

**Approach (recommended): claim before the effect, per job** (the DEC-860 pattern: one
conditional statement decides which run does the work; a run that claims nothing does
nothing).

1. **`usage.funnel_daily`**: a column `instance_settings.usage_funnel_reported date`. Before
   writing the events of day D, the run claims it:
   `UPDATE instance_settings SET usage_funnel_reported = $D WHERE id AND
   (usage_funnel_reported IS NULL OR usage_funnel_reported < $D) RETURNING`; no row, no
   events. With the marker, the run can also report every unreported day up to yesterday
   (bounded by the 180-day retention), so a day the worker was down is no longer skipped
   (today `tick_cron` advances past missed occurrences and the job only ever looks at
   "yesterday").
   - Alternative: no migration; accept duplicate log lines and let the log reader dedupe by
     day. Pushes the problem to every reader.
2. **`secrets.rewrap`**: no migration. The row updates are already safe
   (`UPDATE ... WHERE id = $1 AND secret = $2`, so each changed row is counted by exactly
   one run). Write the job's audit row only when the run changed rows (`rewrapped > 0`). A
   second run then changes nothing and writes nothing; two concurrent runs write one row
   each whose counts add up to the truth. **Recommended default:** locked rows alone no
   longer write a nightly audit row; they stay visible in the attention block of Admin >
   Security (`admin-health-secrets-locked`, with the count). The admin's "Re-encrypt now"
   keeps its own row as today.
   - Alternative: one row per cron occurrence through a marker (a migration, for a log row).
3. **`import.run`**: a run claim in the import record, no migration (the record is jsonb). The
   run writes a fresh token into the record with one conditional update that succeeds only
   when no other run holds it, or its holder has not saved for 15 minutes (longer than the
   job lease, as `SENDING_STALE_MINUTES` in DEC-860). Every checkpoint save (every 25 rows,
   `CHECKPOINT`) becomes conditional on the token; a save that matches nothing stops the
   run ("another run took over"). The final save clears the token. `ImportStore` gets
   `claim_run` and a conditional save; the in-memory store in `testkit` implements both.
   - Alternative A: columns `run_token`, `run_until` on `imports` (clearer to query; a
     migration).
   - Alternative B: cancel the handler when the heartbeat finds the job lost (named in
     DEC-844). Narrows the window to one heartbeat but does not close it; worth adding
     later as a general improvement, not instead.
4. **`catalog.refresh`**: no migration. Set the cover asset conditionally first
   (`set_cover_asset_if_none(item, asset) -> bool`: one `UPDATE ... WHERE cover_asset IS
   NULL`), and pin only when this run set it. Make `pin` and `unpin` atomic
   (`UPDATE assets SET pins = pins + 1`, and `greatest(pins - 1, 0)`) instead of read, add,
   upsert: today two different items pinning one shared asset at the same time can lose a
   count too.
5. **Every job kind, listed.** A test in `apps/server` lists every registered job kind
   with a one-line reason why it is safe to run twice (`catalog.episodes`,
   `catalog.episode_names`, `catalog.retention`, `assets.fetch`, `storage.evict`,
   `admin.probes`, `admin.audit_retention`, `notify.*`, the four above). A new kind
   that is not in the list fails the test, so the question is asked each time. The DEC-844
   handler list is then closed.

**Tests (written first, each fails on main).**

- Funnel (Postgres, `crates/api` or `apps/server/tests/it`): totals for yesterday; call
  `daily` twice in a row and twice at once (`tokio::join!`); the second (or one of the two)
  reports no flows; a captured `metrics` event count equals the number of flows; a gap of
  two days is reported once each.
- Rewrap (Postgres): rows on an old key version plus one row no loaded key opens; run the
  handler twice: exactly one `secrets.rewrapped` row; with only the locked row: none.
- Import (Postgres and in-memory): run A with `run_rows(id, Some(50))` (the existing crash
  simulation) holding the claim; run B at once is refused; with A's last save moved 16
  minutes back, B takes over and finishes; A's next save is refused and A stops. A file
  with list names, two runs at once: each list exists once, no op-id row errors, imported
  count equals the rows.
- Refresh (Postgres): an item in a library without a cover asset, a stub connector; two
  `Refresh` runs at once: the asset has `pins = 1` and the item has the asset. Twenty
  concurrent `pin` calls on one asset give `pins = 20`.
- The job-kind listing test (step 5).

**Steps.** One commit per job (funnel with its migration column; rewrap; import; refresh with
atomic pins), then the listing test, then the DEC line that closes OT-37 and the DEC-844
list.

**Risks.**

- Funnel: a crash after the claim and before the events loses that day's log events. The
  totals themselves stay in `usage_funnel_daily` for 180 days and Admin > Storage and jobs
  reads them there, so nothing an admin looks at is lost.
- Import: a checkpoint of 25 rows that takes longer than 15 minutes (slow source lookups)
  would let a retry take over while the first run still works; the first stops at its next
  save, and the rows in between are guarded by op ids. Log the checkpoint duration and
  check it on a large import before release.
- Refresh: a crash between setting the cover and pinning it leaves a library cover in the
  cache tier: it can be evicted and is fetched again when shown.
- Rewrap: the audit log no longer shows a nightly row while locked rows remain (see the
  recommended default above).

**Migration:** yes, additive: `ALTER TABLE instance_settings ADD COLUMN
usage_funnel_reported date;` (NULL on upgrade: the first run reports yesterday only, not
180 days of history; the build caps the catch-up when the marker is NULL).

---

## #23 Maintenance mode before an upgrade

**Where we start.** Operations, Upgrade, step 1 takes the backup while the instance keeps
accepting writes, so what is logged between the dump and the switch is in neither if the
admin has to go back (owner note 2026-11-17 in `docs/handoff/v2-notes.md`). The supported
shape is one web process plus any number of workers; workers may run in other containers
and talk to the web process only through Postgres (`LISTEN/NOTIFY` for events). Writes reach
the server through REST (`/api/v1`), server functions (`/_fn/...`, POST, also for reads),
the sync push (`POST /sync/commands`, used by the browser's offline queue, which keeps a
command when the answer is a server error), the watched webhook (`/hooks/watched`) and the
usage beacon. Jobs write too, and page views queue `catalog.refresh` jobs.

**Approach (recommended).**

1. **State in the database**: `instance_settings.maintenance_since timestamptz`,
   `maintenance_by text` (an admin's name or `cli`), `maintenance_note text`. It survives a
   restart, so the new version starts with maintenance still on until the admin checks it
   and switches it off (the owner's "or the new version starts with it on until checked").
2. **Jobs pause in the database, not in each process**: the claim query of `PgQueue::claim`
   gets `AND NOT EXISTS (SELECT 1 FROM instance_settings WHERE maintenance_since IS NOT
   NULL)`, and `tick_cron` returns without enqueueing while it is on (its schedules keep
   their `next_run_at`, so due occurrences run once afterwards). Every worker, in any
   container, stops claiming within one poll interval, with no new channel. Running jobs
   finish.
3. **Writes refused at the edge**: one middleware in `guarded` (`apps/server/src/lib.rs`)
   reads the flag from an in-memory copy kept fresh by `LISTEN/NOTIFY` (a poll every 5 s as
   the fallback) and answers `503` with `Retry-After: 300` and the error code `maintenance`:
   - REST: every method except `GET` and `HEAD`, minus a short allowlist (sign-in, sign-out,
     re-authentication, switching maintenance off).
   - `/sync/commands` and `/hooks/watched`: `503` with `Retry-After` (the offline queue
     keeps the commands and sends them after; media servers retry or log).
   - Server functions: each is classified read or write in one table; writes are refused. A
     test enumerates every registered server function and fails when one is missing from
     the table, so a new write function cannot slip through.
   - The usage beacon is answered and dropped (as when counting is off).
   - Page views do not queue refresh jobs while it is on.
   - Sign-in stays open and session rows may be written: losing them on a rollback only
     signs a person out. "Nothing lost" means nothing a person entered.
4. **People see it**: `ClientConfig` carries the flag; every page shows a banner ("This
   instance is in maintenance; changes are kept in your browser and sent afterwards" for
   the offline-queue actions, "try again later" for the rest). Admin > Overview has an
   attention row while it is on.
5. **Switches**: Admin > Instance gets a gated switch (fresh proof, DEC-191) with an
   optional note; audit rows `maintenance.on` and `maintenance.off`. CLI:
   `cli maintenance on [--note <text>] [--wait]`, `cli maintenance off`,
   `cli maintenance status` (exit code 0 when on and idle, 3 when on with jobs still
   running, 1 when off), so the upgrade steps can be scripted. `--wait` waits until no job
   is running and then a few seconds more, longer than a write request may take.
6. **Docs**: Operations, Upgrade, step 1 becomes `cli maintenance on --wait`, then the dump;
   after the check (step 6), `cli maintenance off`. "Going back" says the same.

**Recommended defaults** (open points of the owner's note, decided here unless the owner
objects): both an admin switch and the CLI; `503` with `Retry-After` for sync clients and
the webhook; the new version starts in maintenance when it was on; the dump step checks
the flag in the docs only (`cli maintenance status` before `pg_dump`), not in a wrapper;
sign-in stays open.

- Alternative A: a configuration value or environment variable read at start. Needs a
  restart to switch and does not reach workers in other containers without one.
- Alternative B: refuse writes in the database (`default_transaction_read_only`). Catches
  every write path, but only for new connections, breaks sign-in and the switch itself,
  and gives people a `500` instead of a clear notice.

**Interplay.** #34 (task executor): applies refused, dry runs allowed while on
(`docs/design/task-executor.md`, Q7). #32: `--wait` relies on running jobs ending; the
claim change in step 2 is in the same function DEC-844 fenced.

**Tests (first).**

- Postgres integration test (`apps/server/tests/it`): switch on; a REST write gets `503`,
  `Retry-After` and code `maintenance`; a `GET` gets `200`; `/sync/commands` and
  `/hooks/watched` get `503`; an admin with a fresh proof switches it off; the audit has
  both rows.
- Jobs (Postgres, `crates/jobs/tests`): with the flag on, a queued job is not claimed and
  `tick_cron` enqueues nothing; switched off, the job runs and the due cron occurrence
  is enqueued once.
- The server-function classification test (every registered function is in the table).
- Restart: build the server twice on one database with the flag on: the second start
  is still in maintenance.
- CLI parsing (`maintenance on --wait`, `status`), and `status` exit codes against
  Postgres.
- Playwright: an admin switches it on; a member sees the banner; a one-click log is kept
  offline and synced after the switch is off.

**Steps.** (1) migration and store; (2) claim and cron pause; (3) middleware with the
allowlist and the server-function table; (4) CLI; (5) admin switch, banner, Overview row,
strings in English and German; (6) Operations and release notes; DEC line.

**Risks.** A write that passed the middleware just before the switch may commit just after
it (`--wait` covers that with its grace). A server function wrongly classified as read
writes during maintenance (the enumeration test makes every classification explicit; a
review checks the table). An admin who forgets to switch it off: the banner and the
Overview row make it visible.

**Migration:** yes, additive: three nullable columns on `instance_settings`.

---

## #31 Move from chrono to jiff or time (OT-38)

**Where we start.**

- chrono 0.4.45 and chrono-tz 0.10.4, both soft-deprecated by their maintainer, accepted in
  `src/rust/deny.toml` until 2027-03-01 (RUSTSEC-2026-0543, RUSTSEC-2026-0555, DEC-851).
- Our crates using chrono (16): `api`, `app`, `assets`, `auth`, `catalog-core`,
  `connectors`, `domain`, `importers`, `integrations`, `jobs`, `kinds`, `notify`,
  `store-pg`, `testkit`, `apps/server`, `apps/cli`. 142 Rust files mention chrono (134 when
  OT-38 was written). `web`, `contracts` and `ui` use none: dates cross the wire as
  strings.
- `domain::Timestamp` is an alias of `chrono::DateTime<chrono::Utc>` (about 190 uses of
  `Timestamp`, 270 of `DateTime<Utc>`, 80 of `NaiveDate`).
- chrono-tz only in `app` (`time_zone.rs`, `activity.rs`, `goals.rs`, `stats.rs`), `notify`
  (`plan.rs`: quiet hours, digest times) and `store-pg` (`repos/stats_cache.rs`).
- Dependencies that bring chrono on their own: `sqlx` 0.9 (we enable its `chrono` feature;
  sqlx-core 0.9.0 offers `chrono` and `time`, no jiff), `openidconnect` 4.1 and `oauth2` 5
  (chrono is not optional in either), `schemars` 1.2 (our `chrono04` feature; it also has a
  `jiff02` feature), `croner` 4.0.3 (default feature `chrono`; it also has a `jiff`
  feature), `serde_with` (through openidconnect).
- jiff 0.2.39 is already in `Cargo.lock` (through the S3 stack, opendal and reqsign); `time`
  0.3 through `meilisearch-sdk`.

**Choice (recommended): jiff.** It is already built, has IANA time zones with an option to
bundle the database (`tzdb-bundle-always`), explicit handling of DST gaps and folds, and
croner and schemars support it. `time` would need another crate for IANA zones.

**Consequence: chrono stays in the build either way** while openidconnect and oauth2 need
it. Removing our own use removes RUSTSEC-2026-0555 (chrono-tz) but not RUSTSEC-2026-0543
(chrono).

**Recommended: split.**

- **1.2.0, part 1** (contained, removes chrono-tz and makes the risky code safe):
  1. Pin the date rules with tests on the current chrono code (list below); they must pass
     unchanged after each later step.
  2. Time zones: chrono-tz to `jiff::tz::TimeZone` in `app` and `notify` (and the two
     references in `store-pg`), with the bundled tz database so results do not depend on
     the zoneinfo files of the container image. Instants stay `chrono::DateTime<Utc>` at the
     edges of these modules; two small conversion helpers in `domain` (`to_jiff`,
     `from_jiff`) bridge them.
  3. croner: the `jiff` feature for `notify::plan::next_digest` (a schedule in the person's
     zone); `jobs::queue::next_run` is UTC and may follow in part 2.
  4. The UTC marker helper (rule 4 below) replaces every `to_rfc3339()` that reaches a
     REST answer, an export or a notification, so part 2 cannot change the wire.
  5. `deny.toml`: drop the chrono-tz entry; keep the chrono entry with the reason "still
     required by openidconnect and oauth2; our own use moves in part 2" and a new review
     date. **Recommended default:** review date 2027-09-01.
- **Part 2, a later release** (1.3.0 or when openidconnect and oauth2 move): `Timestamp` to
  `jiff::Timestamp` crate by crate (`domain` first, then `app`, `catalog-core`,
  `connectors`, `importers`, `notify`, `assets`, `auth`, `api`, `jobs`, the apps). The sqlx
  boundary needs one of: keep sqlx's `chrono` feature and convert in the `store-pg` row
  mapping (recommended: no change to the `query!` macros), switch sqlx to `time` and
  convert, or use a jiff wrapper type for sqlx if one supports sqlx 0.9 (check at the
  time). schemars to `jiff02`.
- Alternative: everything in 1.2.0. About 140 files in one package for no security gain
  (chrono stays in the build), and a large review surface next to four feature packages.

**Rules to pin with tests (step 1).**

1. **DST.** Existing tests in `app/src/activity.rs` cover `first_instant` (Europe/Berlin
   2026-01-01, America/Havana and America/Sao_Paulo 2018-11-04 with a skipped midnight,
   Pacific/Apia 2011-12-30, a skipped day) and `year_bounds` (Australia/Sydney, `i32::MAX`).
   Add the same cases for `goals::day_start` (the earlier instant of an ambiguous midnight,
   the first valid hour of a skipped one), `notify::plan::quiet_until` with the end time in
   a spring gap and in an autumn fold (Europe/Berlin, last Sundays of March and October),
   and `next_digest` for a 02:30 schedule on both DST days, recording today's results as
   the expected values. jiff's default disambiguation may differ from chrono's
   `earliest()` plus the manual stepping: the port keeps the explicit rule, and the tests
   prove it.
2. **Zone names.** `time_zone::parse_zone` accepts a name only when it is spelled exactly
   as the tz database spells it. Pin: a canonical name is accepted, a wrong case is
   refused, and what a link name (an old alias) does today.
3. **Week starts and calendar buckets.** No server code computes weeks today (the only
   weekday logic is in `web/src/history_state.rs`, without chrono). Pin what exists: the
   local month and year buckets of `stats::bucket_of`, `goals::same_day_last_year`
   (February 29 gives February 28) and `first_of_month`. If a week rule is added later, it
   gets its own test then.
4. **UTC markers.** Two spellings are on the wire today: serde of `DateTime<Utc>` writes
   `Z`, `to_rfc3339()` writes `+00:00` (REST DTOs in `api/src/dto.rs`, `ops.rs`,
   `people.rs`, `browse.rs`, `notifications.rs`, `sharing.rs`, `hooks.rs`, `goals.rs`,
   `admin/mod.rs`; `notify/src/deliver.rs`, `channels/http.rs`; `apps/server/src/escape.rs`).
   jiff writes `Z`. The REST API may not change in a minor, so a helper keeps `+00:00`
   where it is today; tests pin both spellings on one DTO each, and the fractional
   seconds of a timestamp with microseconds (Postgres keeps microseconds). Parsing keeps
   accepting both forms (stored jsonb and exports from older versions).
5. **Fixed and calendar durations.** `chrono::Duration::days(n)` on an instant is exactly
   n times 24 hours (retention cut-offs, `SENDING_STALE_MINUTES`, reset links). The port uses
   `jiff::SignedDuration` for those, and a zoned calendar span only where the code means a
   local day. Pin one retention cut-off across a DST change.
6. **Parsing of source dates.** `connectors::util::date_of` (`%Y-%m-%d`), the importers'
   `parse_date`, IGDB's Unix seconds: the existing connector and importer tests stay
   green.

**Tests / proof.** The pinning tests go in first and pass on chrono; part 1 changes no
expected value. `cargo deny` passes without the chrono-tz entry. The full local gate and a
full pipeline.

**Steps (part 1).** (1) pinning tests; (2) `domain` conversion helpers; (3) `app`
time zones; (4) `notify` plan and croner feature; (5) `store-pg` stats cache; (6) UTC
marker helper; (7) drop chrono-tz from the workspace and `deny.toml`; DEC line.

**Risks.** A DST or zone-name difference that the tests do not cover (keep the cases
broad, include southern-hemisphere and skipped-day zones). The bundled tz database ages
with the jiff version (update jiff like any dependency; the image's zoneinfo was not used
before either, as chrono-tz compiles its own). A wire change through a missed
`to_rfc3339()` (rule 4 tests and a grep in review).

**Migration:** none (stored values do not change; `timestamptz` and jsonb strings are read
as before).
