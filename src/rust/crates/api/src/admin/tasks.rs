//! The task executor (#34, `docs/design/task-executor.md`, DEC-925): Admin > Tasks starts a
//! run of one of the six repair commands as a job (`jobs::tasks`), shows its progress and
//! cancels it. A dry run is free and runs in maintenance mode too; an apply needs a fresh
//! proof (DEC-191), a finished dry run of the same task and arguments at most 24 hours old,
//! and no maintenance mode. One run at a time on the instance, panel and `cli` alike.

use std::collections::BTreeMap;

use axum::http::StatusCode;
use contracts::admin::{
    TaskApplyDto, TaskArgsDto, TaskCancelDto, TaskDto, TaskFollowUpsDto, TaskMatchDto, TaskRunDto,
    TasksPageDto,
};
use domain::user::Actor;
use jobs::PgQueue;
use jobs::tasks::{NewRun, RunActor, StartError, Task, TaskArgs, TaskRun, WAITING_SECS};
use serde_json::json;
use uuid::Uuid;

use super::{AdminApi, Caller, admin, audit, fresh, invalid, parse_uuid, require_admin, ts};
use crate::{ApiError, ApiState, error::ApiResult};

/// Runs on the page.
const RECENT: i64 = 20;
/// Matches in the "What was changed" list.
const MATCHES: i64 = 200;

fn queue(a: &AdminApi) -> ApiResult<&PgQueue> {
    a.queue.as_ref().ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "tasks need the job queue",
        )
    })
}

fn qe(e: &jobs::QueueError) -> ApiError {
    tracing::error!(error = %e, "task runs");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "internal error",
    )
}

fn task_of(id: &str) -> ApiResult<Task> {
    Task::from_id(id).ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_FOUND,
            "unknown_task",
            format!("no task `{id}`"),
        )
    })
}

/// The `cli` command of a task.
fn command(t: Task) -> &'static str {
    match t {
        Task::RefreshFailed => "cli refresh-failed [--kind <kind>] [--apply]",
        Task::RefreshSource => "cli refresh-source <source> [--apply]",
        Task::MatchBooks => "cli match-books [--apply]",
        Task::MatchEditions => "cli editions match [--apply]",
        Task::OrphanedSessions => "cli sessions orphaned [--apply]",
        Task::Reindex => "cli reindex [--clear]",
        Task::BackfillSessions => "cli sessions backfill [--apply]",
    }
}

fn args_dto(a: &TaskArgs) -> TaskArgsDto {
    TaskArgsDto {
        kind: a.kind.clone(),
        source: a.source.clone(),
        clear: a.clear,
    }
}

fn args_of(a: TaskArgsDto) -> TaskArgs {
    TaskArgs {
        kind: a.kind,
        source: a.source,
        clear: a.clear,
    }
}

fn counts(r: &TaskRun) -> BTreeMap<String, u64> {
    r.result
        .as_ref()
        .and_then(|v| v.get("counts"))
        .and_then(|c| serde_json::from_value(c.clone()).ok())
        .unwrap_or_default()
}

fn u(n: Option<i32>) -> Option<u64> {
    n.and_then(|v| u64::try_from(v).ok())
}

fn dto(s: &ApiState, r: &TaskRun, log: bool) -> TaskRunDto {
    let now = s.app.clock.now();
    let task = Task::from_id(&r.task);
    let destructive = task.is_some_and(|t| t.destructive(&r.args));
    let can_apply = task.is_some_and(|t| PgQueue::dry_run_valid(r, t, &r.args, now));
    TaskRunDto {
        id: r.id.to_string(),
        task: r.task.clone(),
        args: args_dto(&r.args),
        apply: r.apply,
        dry_run_of: r.dry_run_of.map(|d| d.to_string()),
        state: r.state.id().into(),
        actor_kind: r.actor_kind.clone(),
        actor_name: r.actor_name.clone(),
        phase: r.phase.clone(),
        done: u(r.done_count),
        total: u(r.total_count),
        log: if log { r.log.clone() } else { Vec::new() },
        counts: counts(r),
        report: r
            .result
            .as_ref()
            .and_then(|v| v.get("report"))
            .and_then(|v| v.as_str())
            .map(str::to_string),
        error: r.error.clone(),
        cancel_requested: r.cancel_requested,
        cancelled_by: r.cancelled_by.clone(),
        created_at: ts(r.created_at),
        started_at: r.started_at.map(ts),
        finished_at: r.finished_at.map(ts),
        follow_ups: TaskFollowUpsDto::default(),
        waiting_for_worker: r.state == jobs::tasks::RunState::Queued
            && (now - r.created_at).num_seconds() >= WAITING_SECS,
        can_apply,
        destructive,
    }
}

/// The sources `refresh_source` may name: registered and switched on.
fn sources(s: &ApiState) -> Vec<String> {
    s.registry
        .infos()
        .into_iter()
        .map(|i| i.id)
        .filter(|id| s.registry.is_enabled(id))
        .collect()
}

fn kinds(s: &ApiState) -> Vec<String> {
    s.app
        .kinds
        .all()
        .into_iter()
        .map(|k| k.id.to_string())
        .collect()
}

/// The arguments of `task`, checked: a known kind, a source that is switched on.
fn checked(s: &ApiState, task: Task, args: TaskArgsDto) -> ApiResult<TaskArgs> {
    let args = task.normalise(&args_of(args));
    match task {
        Task::RefreshSource => {
            let ok = args.source.as_ref().is_some_and(|x| sources(s).contains(x));
            if !ok {
                return Err(invalid(
                    "invalid_task_args",
                    "name a source of this instance that is switched on",
                ));
            }
        }
        Task::RefreshFailed => {
            if let Some(k) = &args.kind
                && !kinds(s).contains(k)
            {
                return Err(invalid("invalid_task_args", format!("unknown kind `{k}`")));
            }
        }
        _ => {}
    }
    Ok(args)
}

/// Admin > Tasks: every task with its last run, the recent runs, the active one.
///
/// # Errors
/// Not an admin, database errors.
pub async fn page(s: &ApiState, actor: Actor) -> ApiResult<TasksPageDto> {
    require_admin(actor)?;
    let a = admin(s)?;
    let q = queue(a)?;
    q.reap_task_runs().await.map_err(|e| qe(&e))?;
    let last = q.last_task_runs().await.map_err(|e| qe(&e))?;
    let tasks = Task::ALL
        .into_iter()
        .map(|t| TaskDto {
            id: t.id().into(),
            command: command(t).into(),
            last_run: last
                .iter()
                .find(|r| r.task == t.id())
                .map(|r| dto(s, r, false)),
        })
        .collect();
    let runs = q.recent_task_runs(RECENT).await.map_err(|e| qe(&e))?;
    let active = q.active_task_run().await.map_err(|e| qe(&e))?;
    let matches = q.recent_matches(MATCHES).await.map_err(|e| qe(&e))?;
    Ok(TasksPageDto {
        tasks,
        runs: runs.iter().map(|r| dto(s, r, false)).collect(),
        active: active.as_ref().map(|r| dto(s, r, false)),
        maintenance: a.maintenance.is_on(),
        sources: sources(s),
        kinds: kinds(s),
        matches: matches
            .into_iter()
            .map(|m| TaskMatchDto {
                at: ts(m.at),
                title_before: m.title_before,
                year_before: m.year_before,
                source: m.source,
                external_id: m.external_id,
            })
            .collect(),
    })
}

/// One run with its log and the jobs it queued.
///
/// # Errors
/// Not an admin, an unknown run, database errors.
pub async fn run(s: &ApiState, actor: Actor, id: &str) -> ApiResult<TaskRunDto> {
    require_admin(actor)?;
    let q = queue(admin(s)?)?;
    let id = parse_uuid(id, "task run")?;
    q.reap_task_runs().await.map_err(|e| qe(&e))?;
    let r =
        q.task_run(id).await.map_err(|e| qe(&e))?.ok_or_else(|| {
            ApiError::new(StatusCode::NOT_FOUND, "not_found", "task run not found")
        })?;
    let jobs = q.task_follow_ups(id).await.map_err(|e| qe(&e))?;
    let mut out = dto(s, &r, true);
    out.follow_ups = TaskFollowUpsDto {
        queued: jobs.queued,
        running: jobs.running,
        done: jobs.done,
        failed: jobs.failed,
    };
    Ok(out)
}

fn busy(active: &TaskRun) -> ApiError {
    let by = active.actor_name.as_deref().unwrap_or("cli");
    ApiError::new(
        StatusCode::CONFLICT,
        "task_busy",
        format!(
            "the task {} is running, started by {by} at {}",
            active.task,
            ts(active.created_at)
        ),
    )
}

async fn start(
    s: &ApiState,
    actor: Actor,
    task: Task,
    args: TaskArgs,
    apply: bool,
    dry_run_of: Option<Uuid>,
) -> ApiResult<TaskRunDto> {
    let q = queue(admin(s)?)?;
    let name = s.app.user(actor.user_id).await?.username;
    let new = NewRun {
        task,
        args,
        apply,
        dry_run_of,
        actor: RunActor::User {
            id: actor.user_id.0,
            name,
        },
    };
    let run = match q.start_task(new, true).await {
        Ok(r) => r,
        Err(StartError::Busy(active)) => return Err(busy(&active)),
        Err(StartError::Queue(e)) => return Err(qe(&e)),
    };
    audit(
        s,
        Some(actor),
        "task.started",
        Some(("task_run", run.id.to_string())),
        json!({
            "task": run.task,
            "args": serde_json::to_value(&run.args).unwrap_or_default(),
            "apply": run.apply,
            "dry_run_of": run.dry_run_of,
        }),
    )
    .await;
    Ok(dto(s, &run, true))
}

/// Start a dry run of `task` (no fresh proof; allowed in maintenance mode, design Q4, Q7).
///
/// # Errors
/// Not an admin, `unknown_task`, `invalid_task_args`, `task_busy`, database errors.
pub async fn dry_run(
    s: &ApiState,
    actor: Actor,
    task: &str,
    args: TaskArgsDto,
) -> ApiResult<TaskRunDto> {
    require_admin(actor)?;
    let task = task_of(task)?;
    let args = checked(s, task, args)?;
    start(s, actor, task, args, false, None).await
}

/// Start the apply of `task` after its dry run (fresh proof, design Q3, Q4, Q6, Q7).
///
/// # Errors
/// Not an admin, `maintenance`, `reauth_required`, `unknown_task`, `dry_run_required` (no
/// finished dry run of this task and arguments younger than 24 hours), `confirm_mismatch`
/// (a destructive task without the dry run's number), `task_busy`, database errors.
pub async fn apply(
    s: &ApiState,
    c: Caller<'_>,
    task: &str,
    input: TaskApplyDto,
) -> ApiResult<TaskRunDto> {
    require_admin(c.actor)?;
    let a = admin(s)?;
    let task = task_of(task)?;
    if a.maintenance.is_on() {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            super::maintenance::CODE,
            "applies wait until maintenance mode is off; dry runs work",
        ));
    }
    fresh(s, c).await?;
    let q = queue(a)?;
    let dry_id = Uuid::parse_str(&input.dry_run_of).ok();
    let dry = match dry_id {
        Some(id) => q.task_run(id).await.map_err(|e| qe(&e))?,
        None => None,
    };
    let now = s.app.clock.now();
    let Some(dry) = dry.filter(|d| PgQueue::dry_run_valid(d, task, &d.args, now)) else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "dry_run_required",
            "an apply needs a finished dry run of the same task, at most 24 hours old",
        ));
    };
    if task.destructive(&dry.args) {
        let expected = counts(&dry).get("confirm").copied().unwrap_or(0);
        if input.confirm != Some(expected) {
            return Err(invalid(
                "confirm_mismatch",
                format!("type the number of the dry run ({expected}) to confirm"),
            ));
        }
    }
    let args = dry.args.clone();
    start(s, c.actor, task, args, true, Some(dry.id)).await
}

/// Cancel a run: one no worker took yet ends at once, a running one stops between batches;
/// `drop_queued` also drops the refreshes it queued that no worker took yet (audit row
/// `task.cancelled`).
///
/// # Errors
/// Not an admin, an unknown or finished run, database errors.
pub async fn cancel(
    s: &ApiState,
    actor: Actor,
    id: &str,
    input: TaskCancelDto,
) -> ApiResult<TaskRunDto> {
    require_admin(actor)?;
    let q = queue(admin(s)?)?;
    let run_id = parse_uuid(id, "task run")?;
    let name = s.app.user(actor.user_id).await?.username;
    let cancelled = q.cancel_task(run_id, &name).await.map_err(|e| qe(&e))?;
    let dropped = if input.drop_queued {
        q.drop_task_follow_ups(run_id).await.map_err(|e| qe(&e))?
    } else {
        0
    };
    match &cancelled {
        Some(r) => {
            let detail = json!({"task": r.task, "apply": r.apply, "dropped_jobs": dropped});
            audit(
                s,
                Some(actor),
                "task.cancelled",
                Some(("task_run", r.id.to_string())),
                detail,
            )
            .await;
        }
        None if dropped > 0 => {
            let detail = json!({"dropped_jobs": dropped});
            audit(
                s,
                Some(actor),
                "task.cancelled",
                Some(("task_run", run_id.to_string())),
                detail,
            )
            .await;
        }
        None => {
            if q.task_run(run_id).await.map_err(|e| qe(&e))?.is_none() {
                return Err(ApiError::new(
                    StatusCode::NOT_FOUND,
                    "not_found",
                    "task run not found",
                ));
            }
        }
    }
    run(s, actor, id).await
}
