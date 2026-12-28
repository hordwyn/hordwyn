//! The task executor (#34, `docs/design/task-executor.md`, DEC-925): the six repair
//! commands behind one interface, run by the worker for Admin > Tasks (job kinds
//! `admin.task.dry_run` and `admin.task.apply`) and by `cli` in its own process. Both write
//! the run record (`admin_task_runs`, through [`jobs::PgQueue`]) and the audit rows
//! `task.started`, `task.finished` and `task.cancelled`.
//!
//! What a run records for the panel holds catalog titles and counts, never a member's user
//! name (review T-4): the shell's text keeps the names, as before.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Context;
use async_trait::async_trait;
use auth::admin::{ActorKind, AdminStore, AuditEntry};
use config::AppConfig;
use jobs::tasks::{NewRun, RunActor, RunState, StartError, Task, TaskArgs, TaskRun};
use jobs::{Handler, Job, PgQueue};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::book_stubs::{Catalog, MatchOutcome, Steps, match_text, refresh_text};

/// Where a run reports while it works.
#[async_trait]
pub trait Progress: Send + Sync {
    /// What it does now ("searching", "queueing"), shown where no total is known.
    async fn phase(&self, phase: &str);
    /// `done` of `total`; answers `false` when the run was asked to stop.
    async fn counts(&self, done: usize, total: usize) -> bool;
    /// Lines for the run's log (titles may appear, member names never).
    async fn log(&self, lines: Vec<String>);
    /// Was the run asked to stop?
    async fn cancelled(&self) -> bool;
}

/// What a run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The counts the CLI prints, by name. `confirm` is the number an admin types to apply a
    /// destructive task (design Q6).
    pub counts: BTreeMap<String, u64>,
    /// The summary for the panel (no member names).
    pub report: String,
    /// What the shell prints (with member names, as before).
    pub shell: String,
    /// Stopped by a cancel before the end.
    pub cancelled: bool,
}

impl Outcome {
    /// The stored result.
    #[must_use]
    pub fn result(&self) -> Value {
        json!({ "counts": self.counts, "report": self.report })
    }
}

/// What the tasks run on: the catalog commands' parts, the database and the configuration
/// (the search index of `reindex`).
pub struct TaskEnv {
    pub catalog: Catalog,
    pub pool: sqlx::PgPool,
    pub config: AppConfig,
}

impl TaskEnv {
    /// For the shell: open everything from the configuration.
    ///
    /// # Errors
    /// See [`Catalog::open`].
    pub async fn open(cfg: &AppConfig) -> anyhow::Result<Self> {
        let catalog = Catalog::open(cfg).await?;
        let pool = store_pg::connect(&cfg.database.url, 2)
            .await
            .context("connect to the database")?;
        Ok(Self {
            catalog,
            pool,
            config: cfg.clone(),
        })
    }
}

fn n(v: usize) -> u64 {
    u64::try_from(v).unwrap_or(u64::MAX)
}

/// The text's lines but the last (the log), and the last (the summary).
fn split(text: &str) -> (Vec<String>, String) {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let last = lines.pop().unwrap_or_default();
    (lines, last)
}

/// [`Steps`] of a run's [`Progress`].
struct Stepper<'a>(&'a dyn Progress);

#[async_trait]
impl Steps for Stepper<'_> {
    async fn step(&self, done: usize, total: usize) -> bool {
        self.0.counts(done, total).await
    }
}

/// Run `task` with `args`: a dry run, or with `apply` the change; follow-up jobs name
/// `run`. Checks for a cancel between batches.
///
/// # Errors
/// Missing arguments, a switched-off source, storage errors.
// one arm per task, each the command it was in `cli`
#[allow(clippy::too_many_lines)]
pub async fn run_task(
    env: &TaskEnv,
    task: Task,
    args: &TaskArgs,
    apply: bool,
    run: Option<Uuid>,
    p: &dyn Progress,
) -> anyhow::Result<Outcome> {
    let args = task.normalise(args);
    let mut out = Outcome::default();
    match task {
        Task::RefreshFailed => {
            p.phase(if apply { "refreshing" } else { "counting" }).await;
            let r = env
                .catalog
                .refresh_failed_run(args.kind.as_deref(), apply, run)
                .await?;
            out.counts
                .insert("books_from_open_library".into(), n(r.filled.len()));
            out.counts.insert("queued".into(), n(r.queued.len()));
            out.counts
                .insert("failed_batches".into(), n(r.failed.len()));
            out.counts.insert("without_source".into(), n(r.unknown));
            let text = refresh_text(&r);
            let (lines, summary) = split(&text);
            p.log(lines).await;
            out.report = summary;
            out.shell = text;
        }
        Task::RefreshSource => {
            let source = args
                .source
                .clone()
                .context("refresh_source needs a source")?;
            p.phase(if apply { "queueing" } else { "counting" }).await;
            let (items, text) = env.catalog.refresh_source_run(&source, apply, run).await?;
            out.counts.insert("items".into(), n(items.len()));
            let (lines, summary) = split(&text);
            p.log(lines).await;
            out.report = summary;
            out.shell = text;
        }
        Task::MatchBooks => {
            p.phase("searching").await;
            let rows = env
                .catalog
                .match_books_with(apply, Some(&Stepper(p)))
                .await?;
            let matched = rows
                .iter()
                .filter(|r| matches!(r.outcome, MatchOutcome::Matched { .. }))
                .count();
            out.counts.insert("books".into(), n(rows.len()));
            out.counts.insert("matched".into(), n(matched));
            out.counts
                .insert("unmatched".into(), n(rows.len() - matched));
            let text = match_text(&rows, apply);
            let (lines, summary) = split(&text);
            p.log(lines).await;
            p.counts(rows.len(), rows.len()).await;
            out.report = summary;
            out.shell = text;
        }
        Task::MatchEditions => {
            p.phase("asking for editions").await;
            let rows = env.catalog.match_editions_rows(apply).await?;
            let found = rows.iter().filter(|r| r.edition.is_some()).count();
            out.counts.insert("entries".into(), n(rows.len()));
            out.counts.insert("with_edition".into(), n(found));
            out.counts.insert("without".into(), n(rows.len() - found));
            // the panel's lines name the book and the ISBN, not the member (T-4)
            let lines = rows
                .iter()
                .map(|r| match (&r.edition, &r.reason) {
                    (Some(e), _) => format!("{} (ISBN {}): {e}", r.title, r.isbn),
                    (None, Some(why)) => format!("{} (ISBN {}): {why}", r.title, r.isbn),
                    (None, None) => format!("{} (ISBN {})", r.title, r.isbn),
                })
                .collect();
            p.log(lines).await;
            let text = crate::editions_match::editions_text(&rows, apply);
            out.report = split(&text).1;
            out.shell = text;
        }
        Task::OrphanedSessions => {
            p.phase(if apply { "deleting" } else { "counting" }).await;
            let rows = crate::escape::orphaned_session_rows(&env.pool, apply).await?;
            out.counts.insert("sessions".into(), n(rows.len()));
            out.counts.insert("confirm".into(), n(rows.len()));
            let lines = rows
                .iter()
                .map(|s| format!("{}  {}", s.started_at.to_rfc3339(), s.title))
                .collect();
            p.log(lines).await;
            out.report = crate::escape::orphaned_summary(rows.len(), apply);
            out.shell = crate::escape::orphaned_sessions_text(&rows, apply);
        }
        Task::BackfillSessions => {
            p.phase(if apply { "filling" } else { "counting" }).await;
            let r = crate::escape::session_backfill_rows(&env.pool, apply).await?;
            for (k, v) in &r.counts {
                out.counts.insert(k.clone(), n(*v));
            }
            let lines = r
                .rows
                .iter()
                .map(|s| format!("{}  {}  {}", s.what, s.started_at.to_rfc3339(), s.title))
                .collect();
            p.log(lines).await;
            out.report = crate::escape::backfill_summary(&r, apply);
            out.shell = crate::escape::backfill_text(&r, apply);
        }
        Task::Reindex => {
            let documents = count_documents(&env.pool).await?;
            if apply {
                if args.clear {
                    p.phase("emptying the indexes").await;
                    open_index(&env.config, &env.pool, true).await?;
                    p.log(vec!["search indexes cleared".into()]).await;
                }
                p.phase("queueing").await;
                let queued = search::indexer::Indexer::enqueue_all(&env.pool).await?;
                out.counts.insert("documents".into(), queued);
                out.report =
                    format!("queued {queued} documents; the worker's indexer picks them up");
            } else {
                out.counts.insert("documents".into(), documents);
                out.report = format!(
                    "{documents} documents would be queued for the search indexer{}; nothing \
                     was changed",
                    if args.clear {
                        ", after emptying the indexes"
                    } else {
                        ""
                    }
                );
            }
            if args.clear {
                out.counts.insert("confirm".into(), documents);
            }
            out.shell.clone_from(&out.report);
        }
    }
    out.cancelled = p.cancelled().await;
    Ok(out)
}

/// What `reindex` queues: every item, entry and companion.
async fn count_documents(pool: &sqlx::PgPool) -> anyhow::Result<u64> {
    let n: i64 = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM catalog_items) + (SELECT COUNT(*) FROM library_entries)
              + (SELECT COUNT(*) FROM companions)",
    )
    .fetch_one(pool)
    .await?;
    Ok(u64::try_from(n).unwrap_or(0))
}

/// The configured search index; `clear` empties its indexes first.
///
/// # Errors
/// An unreachable index, a missing Meilisearch key.
pub async fn open_index(
    cfg: &AppConfig,
    pool: &sqlx::PgPool,
    clear: bool,
) -> anyhow::Result<Arc<dyn app::ports::SearchIndex>> {
    let index: Arc<dyn app::ports::SearchIndex> = match cfg.search.backend {
        config::SearchBackend::Postgres => {
            let pg = search::pg::PgSearch::new(pool.clone());
            if clear {
                for ix in search::INDEXES {
                    pg.clear(ix).await?;
                }
            }
            Arc::new(pg)
        }
        config::SearchBackend::Meilisearch => {
            let key = cfg
                .search
                .meili_master_key
                .as_ref()
                .context("search.meili_master_key is required")?;
            let m = search::meili::MeiliIndex::connect(
                &cfg.search.meili_url,
                key.expose(),
                &cfg.search.index_prefix,
            )
            .await?;
            if clear {
                for ix in search::INDEXES {
                    m.clear(ix).await?;
                }
            }
            Arc::new(m)
        }
    };
    Ok(index)
}

/// [`Progress`] into a run's record.
pub struct RunProgress {
    queue: PgQueue,
    run: Uuid,
    cancel: AtomicBool,
}

impl RunProgress {
    #[must_use]
    pub fn new(queue: PgQueue, run: Uuid) -> Self {
        Self {
            queue,
            run,
            cancel: AtomicBool::new(false),
        }
    }

    async fn write(&self, phase: Option<&str>, counts: Option<(i32, i32)>, lines: &[String]) {
        match self
            .queue
            .task_progress(self.run, phase, counts, lines)
            .await
        {
            Ok(c) => {
                if c {
                    self.cancel.store(true, Ordering::Relaxed);
                }
            }
            Err(e) => tracing::warn!(error = %e, run = %self.run, "task progress not written"),
        }
    }
}

#[async_trait]
impl Progress for RunProgress {
    async fn phase(&self, phase: &str) {
        self.write(Some(phase), None, &[]).await;
    }

    async fn counts(&self, done: usize, total: usize) -> bool {
        let c = (
            i32::try_from(done).unwrap_or(i32::MAX),
            i32::try_from(total).unwrap_or(i32::MAX),
        );
        self.write(None, Some(c), &[]).await;
        !self.cancel.load(Ordering::Relaxed)
    }

    async fn log(&self, lines: Vec<String>) {
        if !lines.is_empty() {
            self.write(None, None, &lines).await;
        }
    }

    async fn cancelled(&self) -> bool {
        self.write(None, None, &[]).await;
        self.cancel.load(Ordering::Relaxed)
    }
}

/// An audit row of `run` (design Q10): actor `user` (the admin who started it) or `cli`;
/// the detail holds counts and arguments, never titles.
#[must_use]
pub fn audit_entry(run: &TaskRun, action: &str, detail: Value) -> AuditEntry {
    let cli = run.actor_kind == "cli";
    AuditEntry {
        id: Uuid::now_v7(),
        at: chrono::Utc::now(),
        actor_id: if cli {
            None
        } else {
            run.actor_id.map(domain::ids::UserId)
        },
        actor_kind: if cli { ActorKind::Cli } else { ActorKind::User },
        actor_name: if cli { None } else { run.actor_name.clone() },
        action: action.into(),
        target_type: Some("task_run".into()),
        target_id: Some(run.id.to_string()),
        detail,
        client_addr: None,
        request_id: None,
    }
}

async fn audit(store: Option<&dyn AdminStore>, run: &TaskRun, action: &str, detail: Value) {
    if let Some(s) = store
        && let Err(e) = s.audit(&audit_entry(run, action, detail)).await
    {
        tracing::error!(error = %e, action, "audit write failed");
    }
}

/// The detail of `task.started`.
#[must_use]
pub fn started_detail(run: &TaskRun) -> Value {
    json!({
        "task": run.task,
        "args": serde_json::to_value(&run.args).unwrap_or(Value::Null),
        "apply": run.apply,
        "dry_run_of": run.dry_run_of,
    })
}

/// Run a recorded run to its end: progress, result, state and the `task.finished` row.
/// Returns the outcome (`None` when it failed; the error is on the run).
async fn execute(
    env: &TaskEnv,
    queue: &PgQueue,
    store: Option<&dyn AdminStore>,
    run: &TaskRun,
) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let progress = RunProgress::new(queue.clone(), run.id);
    let result = match Task::from_id(&run.task) {
        Some(task) => run_task(env, task, &run.args, run.apply, Some(run.id), &progress).await,
        None => Err(anyhow::anyhow!("this build has no task `{}`", run.task)),
    };
    let secs = started.elapsed().as_secs();
    let (state, outcome, error) = match result {
        Ok(o) if o.cancelled => (RunState::Cancelled, Some(o), None),
        Ok(o) => (RunState::Done, Some(o), None),
        Err(e) => (RunState::Failed, None, Some(format!("{e:#}"))),
    };
    let result = outcome.as_ref().map(Outcome::result);
    match queue
        .finish_task(run.id, state, result, error.as_deref())
        .await
    {
        Ok(true) => {
            let counts = outcome.as_ref().map(|o| json!(o.counts));
            let detail = json!({
                "task": run.task,
                "apply": run.apply,
                "state": state.id(),
                "counts": counts,
                "seconds": secs,
            });
            audit(store, run, "task.finished", detail).await;
        }
        Ok(false) => tracing::warn!(run = %run.id, "the task run had ended meanwhile"),
        Err(e) => tracing::error!(error = %e, run = %run.id, "task run not finished"),
    }
    outcome
}

/// The `admin.task.dry_run` and `admin.task.apply` jobs (design Q2).
///
/// Safe to run twice (#32, design Q8): a run that ended is not run again; a run whose job is
/// claimed a second time (the lease lapsed) starts from the beginning, and every task is
/// safe to apply twice (`run_twice::every_task_applies_twice`).
pub struct TaskJob {
    pub env: Arc<TaskEnv>,
    pub queue: PgQueue,
    pub audit: Option<Arc<dyn AdminStore>>,
}

#[async_trait]
impl Handler for TaskJob {
    async fn run(&self, job: &Job) -> Result<(), String> {
        let id = job
            .payload
            .get("run_id")
            .and_then(Value::as_str)
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or("payload field `run_id` missing or not a UUID")?;
        let Some(run) = self.queue.begin_task(id).await.map_err(|e| e.to_string())? else {
            return Ok(());
        };
        if run.cancel_requested {
            let ended = self
                .queue
                .finish_task(id, RunState::Cancelled, None, None)
                .await
                .map_err(|e| e.to_string())?;
            if ended {
                let detail = json!({"task": run.task, "apply": run.apply, "state": "cancelled"});
                audit(self.audit.as_deref(), &run, "task.finished", detail).await;
            }
            return Ok(());
        }
        execute(&self.env, &self.queue, self.audit.as_deref(), &run).await;
        Ok(())
    }
}

/// What `cli` passes for one of the six commands.
#[derive(Debug, Clone)]
pub struct CliRun {
    pub task: Task,
    pub args: TaskArgs,
    pub apply: bool,
    /// End the active run first (review T-5): audit row `task.forced`.
    pub force: bool,
}

/// Run a task from the shell (`cli`): the run record (actor `cli`), the one-active rule
/// (with `--force` to end a stuck run, audited), the audit rows, and the shell's text.
///
/// # Errors
/// Another run is active (without `force`), the task failed (its run is marked failed).
pub async fn cli_run(env: &TaskEnv, store: &dyn AdminStore, r: CliRun) -> anyhow::Result<String> {
    let queue = PgQueue::new(env.pool.clone());
    if r.force
        && let Some(ended) = queue.force_end_task().await?
    {
        let detail = json!({"task": ended.task, "apply": ended.apply, "ended_run": ended.id});
        let mut forced = ended.clone();
        forced.actor_kind = "cli".into();
        audit(Some(store), &forced, "task.forced", detail).await;
    }
    let new = NewRun {
        task: r.task,
        args: r.args,
        apply: r.apply,
        dry_run_of: None,
        actor: RunActor::Cli,
    };
    let run = match queue.start_task(new, false).await {
        Ok(run) => run,
        Err(StartError::Busy(active)) => anyhow::bail!(
            "{}; wait for it or cancel it on Admin > Tasks (a stuck run: --force ends it, \
             with an audit row)",
            StartError::Busy(active)
        ),
        Err(StartError::Queue(e)) => return Err(e.into()),
    };
    audit(Some(store), &run, "task.started", started_detail(&run)).await;
    if let Some(o) = execute(env, &queue, Some(store), &run).await {
        return Ok(o.shell);
    }
    let failed = queue.task_run(run.id).await?;
    anyhow::bail!(
        "{}",
        failed
            .and_then(|f| f.error)
            .unwrap_or_else(|| "the task failed".into())
    )
}
