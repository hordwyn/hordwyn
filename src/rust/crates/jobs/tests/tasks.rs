//! The runs of the task executor on Postgres (#34): one active run on the instance, dry
//! runs claimed in maintenance mode, the log cap, follow-up jobs, dead runs and retention.

use std::time::Duration;

use app::ports::{Lane, NewJob};
use jobs::PgQueue;
use jobs::tasks::{
    APPLY_JOB, DRY_RUN_JOB, LOG_MAX, NewRun, RunActor, RunState, StartError, Task, TaskArgs,
};

async fn queue() -> Option<PgQueue> {
    Some(PgQueue::new(store_pg::testing::fresh_db().await?))
}

fn run(task: Task, apply: bool, actor: RunActor) -> NewRun {
    NewRun {
        task,
        args: TaskArgs::default(),
        apply,
        dry_run_of: None,
        actor,
    }
}

/// An admin row for the runs to name (`actor_id` refers to `users`).
async fn insert_user_once(q: &PgQueue) -> uuid::Uuid {
    let found: Option<uuid::Uuid> =
        sqlx::query_scalar("SELECT id FROM users WHERE username = 'root'")
            .fetch_optional(q.pool())
            .await
            .unwrap();
    if let Some(id) = found {
        return id;
    }
    let (id, me) = (uuid::Uuid::now_v7(), uuid::Uuid::now_v7());
    let mut tx = q.pool().begin().await.unwrap();
    sqlx::query(
        "INSERT INTO users (id, username, display_name, role, self_companion, created_at)
         VALUES ($1, 'root', 'root', 'admin', $2, now())",
    )
    .bind(id)
    .bind(me)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO companions (id, owner_id, name, is_self, created_at)
         VALUES ($2, $1, 'root', true, now())",
    )
    .bind(id)
    .bind(me)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    id
}

async fn as_admin(q: &PgQueue, task: Task, apply: bool) -> NewRun {
    let id = insert_user_once(q).await;
    run(
        task,
        apply,
        RunActor::User {
            id,
            name: "root".into(),
        },
    )
}

#[tokio::test]
async fn one_run_is_active_on_the_instance_for_the_panel_and_the_shell() {
    let Some(q) = queue().await else { return };
    let first = q
        .start_task(as_admin(&q, Task::MatchBooks, false).await, true)
        .await
        .unwrap();
    assert_eq!(first.state, RunState::Queued);
    assert!(first.job_id.is_some(), "a panel run queues its job");
    // another task, from the panel or the shell: refused, naming the active run
    for (r, queue_job) in [
        (as_admin(&q, Task::Reindex, false).await, true),
        (run(Task::RefreshFailed, true, RunActor::Cli), false),
    ] {
        match q.start_task(r, queue_job).await {
            Err(StartError::Busy(active)) => {
                assert_eq!(active.id, first.id);
                assert_eq!(active.actor_name.as_deref(), Some("root"));
            }
            other => panic!("expected busy, got {other:?}"),
        }
    }
    // the job a run queues is the one task job: kind by apply, lane user_import
    let job: (String, i16, Option<String>) =
        sqlx::query_as("SELECT kind, lane, dedupe_key FROM jobs WHERE id = $1")
            .bind(first.job_id.unwrap())
            .fetch_one(q.pool())
            .await
            .unwrap();
    assert_eq!(job, (DRY_RUN_JOB.into(), 1, Some("admin.task".into())));
    assert!(
        q.finish_task(first.id, RunState::Done, None, None)
            .await
            .unwrap()
    );
    assert!(
        !q.finish_task(first.id, RunState::Failed, None, Some("late"))
            .await
            .unwrap(),
        "a finished run stays as it ended"
    );
    sqlx::query("UPDATE jobs SET state = 'done'")
        .execute(q.pool())
        .await
        .unwrap();
    let cli = q
        .start_task(run(Task::Reindex, true, RunActor::Cli), false)
        .await
        .unwrap();
    assert_eq!(
        (cli.state, cli.actor_kind.as_str(), cli.job_id),
        (RunState::Running, "cli", None)
    );
    assert!(cli.started_at.is_some());
}

#[tokio::test]
async fn a_dry_run_is_claimed_in_maintenance_mode_and_an_apply_waits() {
    let Some(q) = queue().await else { return };
    assert!(
        q.maintenance_on("root", None, chrono::Utc::now())
            .await
            .unwrap()
    );
    let lanes = [Lane::UserImport];
    let lease = Duration::from_secs(60);
    let apply = q
        .start_task(as_admin(&q, Task::Reindex, true).await, true)
        .await
        .unwrap();
    assert!(
        q.claim(&lanes, lease).await.unwrap().is_none(),
        "an apply waits for the end of maintenance"
    );
    q.cancel_task(apply.id, "root").await.unwrap();
    sqlx::query("DELETE FROM jobs")
        .execute(q.pool())
        .await
        .unwrap();
    let dry = q
        .start_task(as_admin(&q, Task::Reindex, false).await, true)
        .await
        .unwrap();
    let job = q
        .claim(&lanes, lease)
        .await
        .unwrap()
        .expect("a dry run runs");
    assert_eq!(job.kind, DRY_RUN_JOB);
    assert_eq!(job.payload["run_id"], dry.id.to_string());
    assert_ne!(APPLY_JOB, DRY_RUN_JOB);
}

#[tokio::test]
async fn progress_keeps_the_first_lines_and_reports_a_cancel() {
    let Some(q) = queue().await else { return };
    let r = q
        .start_task(run(Task::MatchBooks, false, RunActor::Cli), false)
        .await
        .unwrap();
    let lines: Vec<String> = (0..LOG_MAX + 20).map(|i| format!("line {i}")).collect();
    assert!(
        !q.task_progress(r.id, Some("searching"), Some((3, 10)), &lines[..300])
            .await
            .unwrap()
    );
    q.task_progress(r.id, None, None, &lines[300..])
        .await
        .unwrap();
    let got = q.task_run(r.id).await.unwrap().unwrap();
    assert_eq!(got.log.len(), LOG_MAX);
    assert_eq!(got.log[0], "line 0");
    assert_eq!(got.log[LOG_MAX - 1], format!("line {}", LOG_MAX - 1));
    assert_eq!(
        (got.phase.as_deref(), got.done_count, got.total_count),
        (Some("searching"), Some(3), Some(10))
    );
    let c = q.cancel_task(r.id, "root").await.unwrap().unwrap();
    assert_eq!(c.state, RunState::Running, "a running run stops by itself");
    assert!(q.task_progress(r.id, None, None, &[]).await.unwrap());
    q.finish_task(r.id, RunState::Cancelled, None, None)
        .await
        .unwrap();
    assert!(q.cancel_task(r.id, "root").await.unwrap().is_none());
}

#[tokio::test]
async fn a_queued_run_is_cancelled_at_once() {
    let Some(q) = queue().await else { return };
    let r = q
        .start_task(as_admin(&q, Task::MatchBooks, true).await, true)
        .await
        .unwrap();
    let c = q.cancel_task(r.id, "root").await.unwrap().unwrap();
    assert_eq!(c.state, RunState::Cancelled);
    assert_eq!(c.cancelled_by.as_deref(), Some("root"));
    assert!(
        q.begin_task(r.id).await.unwrap().is_none(),
        "its job finds nothing to do"
    );
}

#[tokio::test]
async fn follow_up_jobs_are_counted_and_the_queued_ones_dropped() {
    let Some(q) = queue().await else { return };
    let r = q
        .start_task(run(Task::RefreshSource, true, RunActor::Cli), false)
        .await
        .unwrap();
    for (i, state) in ["queued", "queued", "running", "done", "dead"]
        .iter()
        .enumerate()
    {
        let id = q
            .push(NewJob {
                lane: Lane::BackgroundRefresh,
                kind: "catalog.refresh".into(),
                payload: serde_json::json!({"item_id": i, "task_run": r.id}),
                dedupe_key: None,
                priority: 0,
                run_at: None,
            })
            .await
            .unwrap();
        sqlx::query("UPDATE jobs SET state = $2 WHERE id = $1")
            .bind(id)
            .bind(state)
            .execute(q.pool())
            .await
            .unwrap();
    }
    // a job of nobody's run
    q.push(NewJob {
        lane: Lane::BackgroundRefresh,
        kind: "catalog.refresh".into(),
        payload: serde_json::json!({"item_id": 9}),
        dedupe_key: None,
        priority: 0,
        run_at: None,
    })
    .await
    .unwrap();
    let f = q.task_follow_ups(r.id).await.unwrap();
    assert_eq!((f.queued, f.running, f.done, f.failed), (2, 1, 1, 1));
    assert_eq!(q.drop_task_follow_ups(r.id).await.unwrap(), 2);
    assert_eq!(q.task_follow_ups(r.id).await.unwrap().queued, 0);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE state = 'queued'")
        .fetch_one(q.pool())
        .await
        .unwrap();
    assert_eq!(left, 1, "other jobs stay");
}

#[tokio::test]
async fn dead_runs_are_taken_as_ended_and_the_shell_may_force() {
    let Some(q) = queue().await else { return };
    // a cli run without a sign of life for 15 minutes
    let cli = q
        .start_task(run(Task::Reindex, true, RunActor::Cli), false)
        .await
        .unwrap();
    sqlx::query("UPDATE admin_task_runs SET updated_at = now() - interval '16 minutes'")
        .execute(q.pool())
        .await
        .unwrap();
    let panel = q
        .start_task(as_admin(&q, Task::MatchBooks, false).await, true)
        .await
        .expect("the dead cli run is not active");
    let old = q.task_run(cli.id).await.unwrap().unwrap();
    assert_eq!(old.state, RunState::Failed);
    assert!(old.error.unwrap().contains("15 minutes"));
    // a panel run whose job ended without finishing it
    sqlx::query("UPDATE jobs SET state = 'dead'")
        .execute(q.pool())
        .await
        .unwrap();
    assert_eq!(q.reap_task_runs().await.unwrap(), 1);
    assert_eq!(
        q.task_run(panel.id).await.unwrap().unwrap().state,
        RunState::Failed
    );
    // the shell ends a live run with --force
    let live = q
        .start_task(as_admin(&q, Task::MatchBooks, false).await, true)
        .await
        .unwrap();
    let ended = q.force_end_task().await.unwrap().unwrap();
    assert_eq!(ended.id, live.id);
    assert!(q.active_task_run().await.unwrap().is_none());
}

#[tokio::test]
async fn an_apply_needs_a_finished_dry_run_of_the_same_task_younger_than_a_day() {
    let Some(q) = queue().await else { return };
    let mut nr = run(Task::Reindex, false, RunActor::Cli);
    nr.args.clear = true;
    let dry = q.start_task(nr, false).await.unwrap();
    let now = chrono::Utc::now();
    let clear = TaskArgs {
        clear: true,
        ..TaskArgs::default()
    };
    assert!(
        !PgQueue::dry_run_valid(&dry, Task::Reindex, &clear, now),
        "running"
    );
    q.finish_task(dry.id, RunState::Done, None, None)
        .await
        .unwrap();
    let dry = q.task_run(dry.id).await.unwrap().unwrap();
    assert!(PgQueue::dry_run_valid(&dry, Task::Reindex, &clear, now));
    assert!(
        !PgQueue::dry_run_valid(&dry, Task::Reindex, &TaskArgs::default(), now),
        "other arguments"
    );
    assert!(!PgQueue::dry_run_valid(&dry, Task::MatchBooks, &clear, now));
    assert!(!PgQueue::dry_run_valid(
        &dry,
        Task::Reindex,
        &clear,
        now + chrono::Duration::hours(25)
    ));
    // arguments a task does not read do not count
    let noisy = TaskArgs {
        clear: true,
        kind: Some("book".into()),
        source: None,
    };
    assert!(PgQueue::dry_run_valid(&dry, Task::Reindex, &noisy, now));
}

#[tokio::test]
async fn runs_are_kept_ninety_days() {
    let Some(q) = queue().await else { return };
    let old = q
        .start_task(run(Task::Reindex, false, RunActor::Cli), false)
        .await
        .unwrap();
    q.finish_task(old.id, RunState::Done, None, None)
        .await
        .unwrap();
    sqlx::query("UPDATE admin_task_runs SET created_at = now() - interval '91 days'")
        .execute(q.pool())
        .await
        .unwrap();
    let new = q
        .start_task(run(Task::Reindex, false, RunActor::Cli), false)
        .await
        .unwrap();
    let before = chrono::Utc::now() - chrono::Duration::days(jobs::tasks::KEEP_DAYS);
    assert_eq!(q.purge_task_runs(before).await.unwrap(), 1);
    assert!(q.task_run(old.id).await.unwrap().is_none());
    assert!(
        q.task_run(new.id).await.unwrap().is_some(),
        "active runs stay"
    );
}
