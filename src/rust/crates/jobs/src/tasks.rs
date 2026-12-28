//! The runs of the task executor (#34, `docs/design/task-executor.md`, DEC-925): the
//! maintenance tasks an admin starts from Admin > Tasks (a job on the queue) or from `cli`
//! (in the shell's process). One row per run in `admin_task_runs`; one active run on the
//! instance, enforced by a unique index (design Q5).
//!
//! A dry run is the job kind [`DRY_RUN_JOB`], listed in [`crate::RUNS_IN_MAINTENANCE`]: it
//! only reads, so it runs while maintenance mode pauses every other job (design Q7). An
//! apply is [`APPLY_JOB`] and waits like any other job.

use std::fmt;

use app::ports::{Lane, NewJob};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::{PgQueue, QueueError};

/// The job kind of a dry run (claimed in maintenance mode too).
pub const DRY_RUN_JOB: &str = "admin.task.dry_run";
/// The job kind of an apply.
pub const APPLY_JOB: &str = "admin.task.apply";
/// The dedupe key of both: one task job on the queue.
pub const DEDUPE_KEY: &str = "admin.task";
/// The payload key a job queued by a run names it with (the run page counts these jobs).
pub const TASK_RUN_KEY: &str = "task_run";
/// Most log lines a run keeps.
pub const LOG_MAX: usize = 500;
/// How old a dry run may be for the panel to offer its apply.
pub const DRY_RUN_VALID_HOURS: i64 = 24;
/// A cli run without a sign of life for this long is taken as dead.
pub const CLI_STALE_MINUTES: i64 = 15;
/// How long run records are kept (their audit rows are kept 365 days).
pub const KEEP_DAYS: i64 = 90;
/// A queued panel run no worker claimed for this long: the run page says so.
pub const WAITING_SECS: i64 = 60;

/// The tasks of the panel and the matching `cli` commands (design Q1). Escape hatches,
/// migrations and key rotation stay shell-only (Q11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Task {
    /// `cli refresh-failed [--kind K]`
    RefreshFailed,
    /// `cli refresh-source <source>`
    RefreshSource,
    /// `cli match-books`
    MatchBooks,
    /// `cli editions match`
    MatchEditions,
    /// `cli sessions orphaned`
    OrphanedSessions,
    /// `cli reindex [--clear]`
    Reindex,
    /// `cli sessions backfill`: the step, view and copy origin of sessions from before
    /// 1.1.0 (#43)
    BackfillSessions,
}

impl Task {
    /// Every task, in the order of the panel.
    pub const ALL: [Self; 7] = [
        Self::RefreshFailed,
        Self::RefreshSource,
        Self::MatchBooks,
        Self::MatchEditions,
        Self::OrphanedSessions,
        Self::Reindex,
        Self::BackfillSessions,
    ];

    /// The stored and wire name.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::RefreshFailed => "refresh_failed",
            Self::RefreshSource => "refresh_source",
            Self::MatchBooks => "match_books",
            Self::MatchEditions => "match_editions",
            Self::OrphanedSessions => "orphaned_sessions",
            Self::Reindex => "reindex",
            Self::BackfillSessions => "backfill_sessions",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    /// Does its apply delete or empty something (the admin types the dry run's number,
    /// design Q6)? `reindex` only with `clear`.
    #[must_use]
    pub const fn destructive(self, args: &TaskArgs) -> bool {
        match self {
            Self::OrphanedSessions => true,
            Self::Reindex => args.clear,
            _ => false,
        }
    }

    /// `args` with only what this task reads (so equal runs compare equal).
    #[must_use]
    pub fn normalise(self, args: &TaskArgs) -> TaskArgs {
        let mut out = TaskArgs::default();
        match self {
            Self::RefreshFailed => {
                out.kind = args.kind.clone().filter(|k| !k.trim().is_empty());
            }
            Self::RefreshSource => out.source.clone_from(&args.source),
            Self::Reindex => out.clear = args.clear,
            Self::MatchBooks
            | Self::MatchEditions
            | Self::OrphanedSessions
            | Self::BackfillSessions => {}
        }
        out
    }
}

impl fmt::Display for Task {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

/// The arguments of a task (each task reads its own, see [`Task::normalise`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskArgs {
    /// `refresh_failed`: only this kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// `refresh_source`: the source id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// `reindex`: empty the indexes first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear: bool,
}

/// Who started a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunActor {
    /// An admin in the panel.
    User { id: Uuid, name: String },
    /// The shell.
    Cli,
}

/// A run to record.
#[derive(Debug, Clone)]
pub struct NewRun {
    pub task: Task,
    pub args: TaskArgs,
    pub apply: bool,
    pub dry_run_of: Option<Uuid>,
    pub actor: RunActor,
}

/// The state of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl RunState {
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    fn from_id(s: &str) -> Self {
        match s {
            "queued" => Self::Queued,
            "running" => Self::Running,
            "done" => Self::Done,
            "cancelled" => Self::Cancelled,
            _ => Self::Failed,
        }
    }

    #[must_use]
    pub const fn active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
}

/// A recorded run.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskRun {
    pub id: Uuid,
    /// The stored name (a task of a newer build reads back by name).
    pub task: String,
    pub args: TaskArgs,
    pub apply: bool,
    pub dry_run_of: Option<Uuid>,
    pub state: RunState,
    /// `user` or `cli`.
    pub actor_kind: String,
    pub actor_id: Option<Uuid>,
    pub actor_name: Option<String>,
    pub job_id: Option<Uuid>,
    pub phase: Option<String>,
    pub done_count: Option<i32>,
    pub total_count: Option<i32>,
    pub log: Vec<String>,
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
    pub cancel_requested: bool,
    pub cancelled_by: Option<String>,
    pub created_at: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

/// The jobs a run queued, by state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FollowUps {
    pub queued: u64,
    pub running: u64,
    pub done: u64,
    pub failed: u64,
}

/// Why a run was not started.
#[derive(Debug)]
pub enum StartError {
    /// Another run is active (design Q5): that run.
    Busy(Box<TaskRun>),
    Queue(QueueError),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy(r) => write!(
                f,
                "the task {} is running, started by {} at {}",
                r.task,
                r.actor_name.as_deref().unwrap_or("cli"),
                r.created_at.to_rfc3339()
            ),
            Self::Queue(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for StartError {}

impl From<sqlx::Error> for StartError {
    fn from(e: sqlx::Error) -> Self {
        Self::Queue(e.into())
    }
}

const COLUMNS: &str = "id, task, args, apply, dry_run_of, state, actor_kind, actor_id, actor_name,
    job_id, phase, done_count, total_count, log, result, error, cancel_requested, cancelled_by,
    created_at, started_at, updated_at, finished_at";

fn run_of(r: &sqlx::postgres::PgRow) -> Result<TaskRun, sqlx::Error> {
    let args: serde_json::Value = r.try_get("args")?;
    let log: serde_json::Value = r.try_get("log")?;
    let state: String = r.try_get("state")?;
    Ok(TaskRun {
        id: r.try_get("id")?,
        task: r.try_get("task")?,
        args: serde_json::from_value(args).unwrap_or_default(),
        apply: r.try_get("apply")?,
        dry_run_of: r.try_get("dry_run_of")?,
        state: RunState::from_id(&state),
        actor_kind: r.try_get("actor_kind")?,
        actor_id: r.try_get("actor_id")?,
        actor_name: r.try_get("actor_name")?,
        job_id: r.try_get("job_id")?,
        phase: r.try_get("phase")?,
        done_count: r.try_get("done_count")?,
        total_count: r.try_get("total_count")?,
        log: serde_json::from_value(log).unwrap_or_default(),
        result: r.try_get("result")?,
        error: r.try_get("error")?,
        cancel_requested: r.try_get("cancel_requested")?,
        cancelled_by: r.try_get("cancelled_by")?,
        created_at: r.try_get("created_at")?,
        started_at: r.try_get("started_at")?,
        updated_at: r.try_get("updated_at")?,
        finished_at: r.try_get("finished_at")?,
    })
}

fn args_json(task: Task, args: &TaskArgs) -> serde_json::Value {
    serde_json::to_value(task.normalise(args)).unwrap_or_else(|_| serde_json::json!({}))
}

impl PgQueue {
    /// Record a run and, for a panel run (`queue_job`), queue its job. A cli run starts
    /// `running` in the caller's process. Stale runs are marked failed first
    /// ([`PgQueue::reap_task_runs`]).
    ///
    /// # Errors
    /// [`StartError::Busy`] with the active run; database errors.
    pub async fn start_task(&self, run: NewRun, queue_job: bool) -> Result<TaskRun, StartError> {
        self.reap_task_runs().await.map_err(StartError::Queue)?;
        let id = Uuid::now_v7();
        let (kind, actor_id, actor_name) = match &run.actor {
            RunActor::User { id, name } => ("user", Some(*id), Some(name.clone())),
            RunActor::Cli => ("cli", None, None),
        };
        let state = if queue_job { "queued" } else { "running" };
        let inserted = sqlx::query(
            "INSERT INTO admin_task_runs (id, task, args, apply, dry_run_of, state, actor_kind,
                 actor_id, actor_name, started_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9,
                     CASE WHEN $6 = 'running' THEN now() END)
             ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(run.task.id())
        .bind(args_json(run.task, &run.args))
        .bind(run.apply)
        .bind(run.dry_run_of)
        .bind(state)
        .bind(kind)
        .bind(actor_id)
        .bind(actor_name)
        .execute(self.pool())
        .await?;
        if inserted.rows_affected() == 0 {
            return match self.active_task_run().await.map_err(StartError::Queue)? {
                Some(r) => Err(StartError::Busy(Box::new(r))),
                // the active run ended between the two statements
                None => Box::pin(self.start_task(run, queue_job)).await,
            };
        }
        if queue_job {
            let pushed = self
                .push(NewJob {
                    lane: Lane::UserImport,
                    kind: if run.apply { APPLY_JOB } else { DRY_RUN_JOB }.into(),
                    payload: serde_json::json!({ "run_id": id }),
                    dedupe_key: Some(DEDUPE_KEY.into()),
                    priority: 0,
                    run_at: None,
                })
                .await;
            match pushed {
                Ok(job) => {
                    sqlx::query("UPDATE admin_task_runs SET job_id = $2 WHERE id = $1")
                        .bind(id)
                        .bind(job)
                        .execute(self.pool())
                        .await?;
                }
                Err(e) => {
                    self.finish_task(id, RunState::Failed, None, Some(&e.to_string()))
                        .await
                        .map_err(StartError::Queue)?;
                    return Err(StartError::Queue(e));
                }
            }
        }
        self.task_run(id)
            .await
            .map_err(StartError::Queue)?
            .ok_or(StartError::Queue(QueueError::Db(sqlx::Error::RowNotFound)))
    }

    /// One run.
    ///
    /// # Errors
    /// Database errors.
    pub async fn task_run(&self, id: Uuid) -> Result<Option<TaskRun>, QueueError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM admin_task_runs WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(self.pool())
        .await?;
        Ok(row.as_ref().map(run_of).transpose()?)
    }

    /// The active run, if any.
    ///
    /// # Errors
    /// Database errors.
    pub async fn active_task_run(&self) -> Result<Option<TaskRun>, QueueError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM admin_task_runs WHERE state IN ('queued', 'running')"
        )))
        .fetch_optional(self.pool())
        .await?;
        Ok(row.as_ref().map(run_of).transpose()?)
    }

    /// The newest runs, newest first.
    ///
    /// # Errors
    /// Database errors.
    pub async fn recent_task_runs(&self, limit: i64) -> Result<Vec<TaskRun>, QueueError> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM admin_task_runs ORDER BY created_at DESC, id DESC LIMIT $1"
        )))
        .bind(limit)
        .fetch_all(self.pool())
        .await?;
        Ok(rows.iter().map(run_of).collect::<Result<_, _>>()?)
    }

    /// The last run of each task (by stored name).
    ///
    /// # Errors
    /// Database errors.
    pub async fn last_task_runs(&self) -> Result<Vec<TaskRun>, QueueError> {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT DISTINCT ON (task) {COLUMNS} FROM admin_task_runs
             ORDER BY task, created_at DESC, id DESC"
        )))
        .fetch_all(self.pool())
        .await?;
        Ok(rows.iter().map(run_of).collect::<Result<_, _>>()?)
    }

    /// Is `run` a finished dry run of `task` with `args`, at most
    /// [`DRY_RUN_VALID_HOURS`] old at `now` (what an apply from the panel needs, design Q3)?
    #[must_use]
    pub fn dry_run_valid(run: &TaskRun, task: Task, args: &TaskArgs, now: DateTime<Utc>) -> bool {
        !run.apply
            && run.state == RunState::Done
            && run.task == task.id()
            && run.args == task.normalise(args)
            && now - run.created_at <= Duration::hours(DRY_RUN_VALID_HOURS)
    }

    /// Take the run (its job was claimed): `running` from `queued`, or again `running` when
    /// its job is claimed a second time (the task restarts, which is safe, design Q8).
    /// `None` when the run is over (cancelled before it started, or finished): nothing to do.
    ///
    /// # Errors
    /// Database errors.
    pub async fn begin_task(&self, id: Uuid) -> Result<Option<TaskRun>, QueueError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE admin_task_runs SET state = 'running', updated_at = now(),
                 started_at = COALESCE(started_at, now())
             WHERE id = $1 AND state IN ('queued', 'running')
             RETURNING {COLUMNS}"
        )))
        .bind(id)
        .fetch_optional(self.pool())
        .await?;
        Ok(row.as_ref().map(run_of).transpose()?)
    }

    /// Progress of an active run: the phase, the counts and new log lines (the log keeps
    /// the first [`LOG_MAX`]); also the run's sign of life. Returns whether a cancel was
    /// asked for.
    ///
    /// # Errors
    /// Database errors.
    pub async fn task_progress(
        &self,
        id: Uuid,
        phase: Option<&str>,
        counts: Option<(i32, i32)>,
        lines: &[String],
    ) -> Result<bool, QueueError> {
        let max = i64::try_from(LOG_MAX).unwrap_or(500);
        let cancel = sqlx::query_scalar::<_, bool>(
            "UPDATE admin_task_runs SET updated_at = now(),
                 phase = COALESCE($2, phase),
                 done_count = COALESCE($3, done_count),
                 total_count = COALESCE($4, total_count),
                 log = CASE WHEN cardinality($5::text[]) = 0 THEN log ELSE (
                     SELECT COALESCE(jsonb_agg(e ORDER BY n), '[]'::jsonb) FROM (
                         SELECT e, n FROM jsonb_array_elements(log || to_jsonb($5::text[]))
                             WITH ORDINALITY AS t(e, n)
                         ORDER BY n LIMIT $6) s) END
             WHERE id = $1
             RETURNING cancel_requested",
        )
        .bind(id)
        .bind(phase)
        .bind(counts.map(|c| c.0))
        .bind(counts.map(|c| c.1))
        .bind(lines)
        .bind(max)
        .fetch_optional(self.pool())
        .await?;
        Ok(cancel.unwrap_or(true))
    }

    /// Ask an active run to stop (between batches, like an import; design Q9). A run no
    /// worker took yet is cancelled at once. Returns the run, `None` when it is not active.
    ///
    /// # Errors
    /// Database errors.
    pub async fn cancel_task(&self, id: Uuid, by: &str) -> Result<Option<TaskRun>, QueueError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE admin_task_runs SET cancel_requested = true, cancelled_by = $2,
                 updated_at = now(),
                 state = CASE WHEN state = 'queued' THEN 'cancelled' ELSE state END,
                 finished_at = CASE WHEN state = 'queued' THEN now() ELSE finished_at END
             WHERE id = $1 AND state IN ('queued', 'running')
             RETURNING {COLUMNS}"
        )))
        .bind(id)
        .bind(by)
        .fetch_optional(self.pool())
        .await?;
        Ok(row.as_ref().map(run_of).transpose()?)
    }

    /// End an active run with `state`, its result and error. Returns `false` when it had
    /// ended already (another claim finished it, or it was reaped).
    ///
    /// # Errors
    /// Database errors.
    pub async fn finish_task(
        &self,
        id: Uuid,
        state: RunState,
        result: Option<serde_json::Value>,
        error: Option<&str>,
    ) -> Result<bool, QueueError> {
        let done = sqlx::query(
            "UPDATE admin_task_runs SET state = $2, result = COALESCE($3, result), error = $4,
                 finished_at = now(), updated_at = now()
             WHERE id = $1 AND state IN ('queued', 'running')",
        )
        .bind(id)
        .bind(state.id())
        .bind(result)
        .bind(error)
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// The jobs `run` queued (payload key [`TASK_RUN_KEY`]), by state.
    ///
    /// # Errors
    /// Database errors.
    pub async fn task_follow_ups(&self, run: Uuid) -> Result<FollowUps, QueueError> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT state, COUNT(*) FROM jobs
             WHERE payload ? 'task_run' AND payload->>'task_run' = $1::text
             GROUP BY state",
        )
        .bind(run.to_string())
        .fetch_all(self.pool())
        .await?;
        let mut f = FollowUps::default();
        for (state, n) in rows {
            let n = u64::try_from(n).unwrap_or(0);
            match state.as_str() {
                "queued" => f.queued = n,
                "running" => f.running = n,
                "done" => f.done = n,
                _ => f.failed += n,
            }
        }
        Ok(f)
    }

    /// Drop the jobs `run` queued that no worker took yet ("Drop the refreshes still
    /// queued" of a cancel). Returns how many.
    ///
    /// # Errors
    /// Database errors.
    pub async fn drop_task_follow_ups(&self, run: Uuid) -> Result<u64, QueueError> {
        let done = sqlx::query(
            "DELETE FROM jobs WHERE payload ? 'task_run' AND payload->>'task_run' = $1::text
                 AND state = 'queued'",
        )
        .bind(run.to_string())
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected())
    }

    /// Mark dead runs failed: a cli run without a sign of life for [`CLI_STALE_MINUTES`],
    /// and a panel run whose job is no longer queued or running (it ended without
    /// finishing the run). Returns how many.
    ///
    /// # Errors
    /// Database errors.
    pub async fn reap_task_runs(&self) -> Result<u64, QueueError> {
        let done = sqlx::query(
            "UPDATE admin_task_runs r SET state = 'failed', finished_at = now(), updated_at = now(),
                 error = CASE WHEN r.actor_kind = 'cli'
                     THEN 'no sign of life from the shell for 15 minutes: taken as ended'
                     ELSE 'the job ended without finishing the run' END
             WHERE r.state IN ('queued', 'running')
               AND ((r.actor_kind = 'cli'
                     AND r.updated_at < now() - make_interval(mins => $1::int))
                    OR (r.job_id IS NOT NULL AND NOT EXISTS (
                        SELECT 1 FROM jobs j WHERE j.id = r.job_id
                            AND j.state IN ('queued', 'running'))))",
        )
        .bind(i32::try_from(CLI_STALE_MINUTES).unwrap_or(15))
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected())
    }

    /// End the active run from the shell (`cli ... --force`, review T-5): it is marked
    /// failed with the reason. Returns it, `None` when nothing was active.
    ///
    /// # Errors
    /// Database errors.
    pub async fn force_end_task(&self) -> Result<Option<TaskRun>, QueueError> {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE admin_task_runs SET state = 'failed', finished_at = now(), updated_at = now(),
                 error = 'ended from the shell (cli --force)'
             WHERE state IN ('queued', 'running')
             RETURNING {COLUMNS}"
        )))
        .fetch_optional(self.pool())
        .await?;
        Ok(row.as_ref().map(run_of).transpose()?)
    }

    /// Delete finished runs created before `before` (retention, [`KEEP_DAYS`]). Returns how
    /// many.
    ///
    /// # Errors
    /// Database errors.
    pub async fn purge_task_runs(&self, before: DateTime<Utc>) -> Result<u64, QueueError> {
        let done = sqlx::query(
            "DELETE FROM admin_task_runs
             WHERE created_at < $1 AND state NOT IN ('queued', 'running')",
        )
        .bind(before)
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected())
    }
}

/// A row of `catalog_match_log`: when, source, id, title and year before.
type MatchRow = (DateTime<Utc>, String, String, Option<String>, Option<i64>);

/// One match `match_books` stored (`catalog_match_log`), for the panel's "What was changed".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMatch {
    pub at: DateTime<Utc>,
    pub source: String,
    pub external_id: String,
    pub title_before: String,
    pub year_before: Option<i32>,
}

impl PgQueue {
    /// The newest `limit` matches `match_books --apply` stored, newest first.
    ///
    /// # Errors
    /// Database errors.
    pub async fn recent_matches(&self, limit: i64) -> Result<Vec<StoredMatch>, QueueError> {
        let rows: Vec<MatchRow> = sqlx::query_as(
            "SELECT matched_at, source, external_id, before->>'title',
                        (before->>'year')::bigint
                 FROM catalog_match_log ORDER BY id DESC LIMIT $1",
        )
        .bind(limit)
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|(at, source, external_id, title, year)| StoredMatch {
                at,
                source,
                external_id,
                title_before: title.unwrap_or_default(),
                year_before: year.and_then(|y| i32::try_from(y).ok()),
            })
            .collect())
    }
}
