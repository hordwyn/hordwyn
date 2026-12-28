//! #34 the task executor on the server (docs/design/task-executor.md, DEC-925): admins
//! only; a dry run is free, an apply needs a fresh proof and a finished dry run of the same
//! task and arguments at most 24 hours old, and the dry run's number for a task that
//! deletes; one run at a time on the instance (panel and `cli`); in maintenance mode dry
//! runs run and applies are refused; cancel; follow-up jobs; audit rows from the panel and
//! the shell; every task applies twice without changing more.

// End-to-end scenarios on purpose: the steps share one server and database.
#![allow(clippy::too_many_lines)]

use crate::support;

use app::NewCatalogItem;
use domain::catalog::ExternalId;
use domain::kind::KindId;
use domain::user::Actor;
use jobs::tasks::{Task, TaskArgs};
use leptos::server_fn::ServerFn;
use serde_json::{Value, json};
use server::{Overrides, Server};

fn repo(p: &str) -> String {
    format!("{}/../../../../{p}", env!("CARGO_MANIFEST_DIR"))
}

fn cfg(db: &str) -> config::AppConfig {
    let toml = format!(
        "[database]\nurl = \"{db}\"\n[secrets]\nephemeral = true\n[storage]\nbackend = \"memory\"\n\
         [search]\nbackend = \"postgres\"\n[brand]\ndir = \"{}\"\n[auth]\nsignup = \"open\"\n\
         secure_cookies = false\n",
        repo("config/brand/default")
    );
    config::AppConfig::from_sources(&toml, Vec::new()).unwrap()
}

struct Resp {
    status: u16,
    body: Value,
    text: String,
    cookie: Option<String>,
}

async fn send(
    app: &axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    content_type: &str,
    body: String,
) -> Resp {
    let mut req = axum::http::Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", content_type)
        .header("accept", "application/json");
    if let Some(c) = cookie {
        req = req.header("cookie", c);
    }
    let resp = support::send(app, req.body(axum::body::Body::from(body)).unwrap()).await;
    let cookie = resp
        .headers()
        .get("set-cookie")
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_string());
    let status = resp.status().as_u16();
    let bytes = resp.into_body();
    Resp {
        status,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        text: String::from_utf8_lossy(&bytes).into_owned(),
        cookie,
    }
}

async fn rest(app: &axum::Router, method: &str, uri: &str, cookie: &str, body: Value) -> Resp {
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    send(
        app,
        method,
        &format!("/api/v1{uri}"),
        Some(cookie),
        "application/json",
        body,
    )
    .await
}

fn account(name: &str) -> Value {
    json!({"username": name, "display_name": name, "password": "correct horse battery"})
}

struct World {
    srv: Server,
    app: axum::Router,
    root: String,
    robin: String,
}

async fn world() -> Option<World> {
    let db = store_pg::testing::fresh_db_url().await?;
    let srv = Server::build(cfg(&db), config::ServerRole::All, Overrides::default())
        .await
        .unwrap();
    let options = leptos::prelude::LeptosOptions::builder()
        .output_name("app")
        .build();
    let app = srv.app_router(&options);
    let r = send(
        &app,
        "POST",
        "/api/v1/setup/account",
        None,
        "application/json",
        account("root").to_string(),
    )
    .await;
    let root = r.cookie.expect("root signed in");
    let r = send(
        &app,
        "POST",
        "/api/v1/auth/sign-up",
        None,
        "application/json",
        account("robin").to_string(),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let robin = r.cookie.unwrap();
    Some(World {
        srv,
        app,
        root,
        robin,
    })
}

/// Claim the one task job and run it with the worker's handler, as a worker would.
async fn work(srv: &Server) -> jobs::Job {
    let job = srv
        .queue
        .claim(
            &[app::ports::Lane::UserImport],
            std::time::Duration::from_secs(60),
        )
        .await
        .unwrap()
        .expect("a task job is queued");
    srv.worker()
        .handler(&job.kind)
        .expect("the worker runs task jobs")
        .run(&job)
        .await
        .unwrap();
    srv.queue.complete(&job).await.unwrap();
    job
}

async fn audit(srv: &Server) -> Vec<(String, String, Option<String>)> {
    sqlx::query_as(
        "SELECT action, actor_kind, actor_name FROM admin_audit WHERE action LIKE 'task.%'
         ORDER BY at, id",
    )
    .fetch_all(&srv.pool)
    .await
    .unwrap()
}

async fn expire_proof(srv: &Server) {
    sqlx::query(
        "UPDATE auth_sessions SET reauth_at = now() - interval '2 hours', reauth_slide_at = NULL",
    )
    .execute(&srv.pool)
    .await
    .unwrap();
}

async fn reauth(w: &World) -> String {
    let r = rest(
        &w.app,
        "POST",
        "/auth/reauth",
        &w.root,
        json!({"password": "correct horse battery"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    r.cookie.unwrap()
}

#[tokio::test]
async fn a_dry_run_is_free_and_an_apply_needs_a_proof_and_a_fresh_dry_run() {
    let Some(mut w) = world().await else {
        return;
    };
    // members see nothing
    let r = rest(&w.app, "GET", "/admin/tasks", &w.robin, Value::Null).await;
    assert_eq!(r.status, 403, "{}", r.text);
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/reindex/dry-run",
        &w.robin,
        json!({}),
    )
    .await;
    assert_eq!(r.status, 403, "{}", r.text);

    // the page: seven tasks, never run
    let r = rest(&w.app, "GET", "/admin/tasks", &w.root, Value::Null).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let ids: Vec<&str> = r.body["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "refresh_failed",
            "refresh_source",
            "match_books",
            "match_editions",
            "orphaned_sessions",
            "reindex",
            "backfill_sessions"
        ]
    );
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/frobnicate/dry-run",
        &w.root,
        json!({}),
    )
    .await;
    assert_eq!(
        (r.status, r.body["code"].as_str()),
        (404, Some("unknown_task"))
    );
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/refresh_source/dry-run",
        &w.root,
        json!({"source": "nowhere"}),
    )
    .await;
    assert_eq!(
        (r.status, r.body["code"].as_str()),
        (422, Some("invalid_task_args"))
    );

    // a dry run without a fresh proof
    expire_proof(&w.srv).await;
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/reindex/dry-run",
        &w.root,
        json!({"clear": true}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(r.body["state"], "queued");
    let dry = r.body["id"].as_str().unwrap().to_string();
    // one at a time
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/match_books/dry-run",
        &w.root,
        json!({}),
    )
    .await;
    assert_eq!(
        (r.status, r.body["code"].as_str()),
        (409, Some("task_busy"))
    );
    assert!(
        r.text.contains("reindex"),
        "names the active run: {}",
        r.text
    );
    let page = rest(&w.app, "GET", "/admin/tasks", &w.root, Value::Null).await;
    assert_eq!(page.body["active"]["id"], dry);

    let job = work(&w.srv).await;
    assert_eq!(job.kind, jobs::tasks::DRY_RUN_JOB);
    let r = rest(
        &w.app,
        "GET",
        &format!("/admin/tasks/runs/{dry}"),
        &w.root,
        Value::Null,
    )
    .await;
    assert_eq!(r.body["state"], "done", "{}", r.text);
    assert_eq!(r.body["can_apply"], true);
    assert_eq!(r.body["destructive"], true, "reindex with clear");
    let documents = r.body["counts"]["documents"].as_u64().unwrap();
    assert!(documents > 0, "the users' companions at least: {}", r.text);
    assert_eq!(r.body["counts"]["confirm"].as_u64(), Some(documents));
    let outbox = |srv: &Server| {
        let pool = srv.pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM outbox")
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let before = outbox(&w.srv).await;

    // the apply: a fresh proof, the dry run, its number
    let apply = |dry: &str, confirm: Option<u64>| json!({"dry_run_of": dry, "confirm": confirm});
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/reindex/apply",
        &w.root,
        apply(&dry, Some(documents)),
    )
    .await;
    assert_eq!(
        (r.status, r.body["code"].as_str()),
        (403, Some("reauth_required"))
    );
    w.root = reauth(&w).await;
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/reindex/apply",
        &w.root,
        apply(&uuid::Uuid::now_v7().to_string(), Some(documents)),
    )
    .await;
    assert_eq!(
        (r.status, r.body["code"].as_str()),
        (409, Some("dry_run_required"))
    );
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/match_books/apply",
        &w.root,
        apply(&dry, None),
    )
    .await;
    assert_eq!(
        (r.status, r.body["code"].as_str()),
        (409, Some("dry_run_required")),
        "the dry run of another task"
    );
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/reindex/apply",
        &w.root,
        apply(&dry, Some(documents + 1)),
    )
    .await;
    assert_eq!(
        (r.status, r.body["code"].as_str()),
        (422, Some("confirm_mismatch"))
    );
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/reindex/apply",
        &w.root,
        apply(&dry, Some(documents)),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert_eq!(
        (r.body["apply"].as_bool(), r.body["dry_run_of"].as_str()),
        (Some(true), Some(dry.as_str()))
    );
    assert_eq!(r.body["args"]["clear"], true, "the dry run's arguments");
    let applied = r.body["id"].as_str().unwrap().to_string();
    let job = work(&w.srv).await;
    assert_eq!(job.kind, jobs::tasks::APPLY_JOB);
    let r = rest(
        &w.app,
        "GET",
        &format!("/admin/tasks/runs/{applied}"),
        &w.root,
        Value::Null,
    )
    .await;
    assert_eq!(r.body["state"], "done", "{}", r.text);
    assert_eq!(r.body["can_apply"], false, "an apply is no dry run");
    assert!(
        r.body["log"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l == "search indexes cleared"),
        "{}",
        r.text
    );
    assert_eq!(
        outbox(&w.srv).await - before,
        i64::try_from(documents).unwrap()
    );

    // a dry run older than a day offers no apply
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/orphaned_sessions/dry-run",
        &w.root,
        json!({}),
    )
    .await;
    let old = r.body["id"].as_str().unwrap().to_string();
    work(&w.srv).await;
    sqlx::query(
        "UPDATE admin_task_runs SET created_at = now() - interval '25 hours' WHERE id = $1",
    )
    .bind(uuid::Uuid::parse_str(&old).unwrap())
    .execute(&w.srv.pool)
    .await
    .unwrap();
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/orphaned_sessions/apply",
        &w.root,
        apply(&old, Some(0)),
    )
    .await;
    assert_eq!(
        (r.status, r.body["code"].as_str()),
        (409, Some("dry_run_required"))
    );

    // the recent runs and the audit rows (no titles in the details)
    let page = rest(&w.app, "GET", "/admin/tasks", &w.root, Value::Null).await;
    assert_eq!(page.body["runs"].as_array().unwrap().len(), 3);
    assert!(page.body["active"].is_null());
    let reindex = &page.body["tasks"][5]["last_run"];
    assert_eq!(
        (reindex["apply"].as_bool(), reindex["state"].as_str()),
        (Some(true), Some("done"))
    );
    let root = Some("root".to_string());
    assert_eq!(
        audit(&w.srv).await,
        [
            ("task.started".into(), "user".into(), root.clone()),
            ("task.finished".into(), "user".into(), root.clone()),
            ("task.started".into(), "user".into(), root.clone()),
            ("task.finished".into(), "user".into(), root.clone()),
            ("task.started".into(), "user".into(), root.clone()),
            ("task.finished".into(), "user".into(), root),
        ]
    );
}

#[tokio::test]
async fn in_maintenance_mode_dry_runs_run_and_applies_are_refused() {
    let Some(mut w) = world().await else {
        return;
    };
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/orphaned_sessions/dry-run",
        &w.root,
        json!({}),
    )
    .await;
    let dry = r.body["id"].as_str().unwrap().to_string();
    work(&w.srv).await;

    w.root = reauth(&w).await;
    let r = rest(
        &w.app,
        "PUT",
        "/admin/maintenance",
        &w.root,
        json!({"on": true}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);

    // a dry run starts and its job is claimed (jobs::RUNS_IN_MAINTENANCE)
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/reindex/dry-run",
        &w.root,
        json!({}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let id = r.body["id"].as_str().unwrap().to_string();
    work(&w.srv).await;
    let r = rest(
        &w.app,
        "GET",
        &format!("/admin/tasks/runs/{id}"),
        &w.root,
        Value::Null,
    )
    .await;
    assert_eq!(r.body["state"], "done", "{}", r.text);
    let page = rest(&w.app, "GET", "/admin/tasks", &w.root, Value::Null).await;
    assert_eq!(page.body["maintenance"], true);

    // the server function of a dry run is served, an apply's is refused
    let body = json!({"task": "reindex", "args": {}}).to_string();
    let r = send(
        &w.app,
        "POST",
        web::admin_api::StartTaskDryRun::PATH,
        Some(&w.root),
        "application/json",
        body,
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    work(&w.srv).await;
    let body = json!({"task": "orphaned_sessions", "input": {"dry_run_of": dry, "confirm": 0}})
        .to_string();
    let r = send(
        &w.app,
        "POST",
        web::admin_api::ApplyTask::PATH,
        Some(&w.root),
        "application/json",
        body,
    )
    .await;
    assert_eq!(r.status, 503, "{}", r.text);
    // REST: refused at the edge, and by the use-case for a caller past it
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/orphaned_sessions/apply",
        &w.root,
        json!({"dry_run_of": dry, "confirm": 0}),
    )
    .await;
    assert_eq!(
        (r.status, r.body["code"].as_str()),
        (503, Some("maintenance"))
    );
    let c = api::admin::Caller {
        actor: Actor {
            user_id: w
                .srv
                .app
                .user_by_username("root")
                .await
                .unwrap()
                .unwrap()
                .id,
            role: domain::user::Role::Admin,
        },
        token: "unused",
    };
    let input = contracts::admin::TaskApplyDto {
        dry_run_of: dry.clone(),
        confirm: Some(0),
    };
    let e = api::admin::tasks::apply(&w.srv.api, c, "orphaned_sessions", input)
        .await
        .unwrap_err();
    assert_eq!(e.code, "maintenance");
    assert_eq!(
        w.srv.queue.active_task_run().await.unwrap(),
        None,
        "no apply was recorded"
    );
}

#[tokio::test]
async fn a_cancel_ends_a_queued_run_and_drops_the_refreshes_it_queued() {
    let Some(mut w) = world().await else {
        return;
    };
    // cancel before a worker took it: cancelled at once, its job finds nothing to do
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/match_books/dry-run",
        &w.root,
        json!({}),
    )
    .await;
    let id = r.body["id"].as_str().unwrap().to_string();
    let r = rest(
        &w.app,
        "POST",
        &format!("/admin/tasks/runs/{id}/cancel"),
        &w.root,
        json!({}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        (r.body["state"].as_str(), r.body["cancelled_by"].as_str()),
        (Some("cancelled"), Some("root"))
    );
    work(&w.srv).await;
    let r = rest(
        &w.app,
        "GET",
        &format!("/admin/tasks/runs/{id}"),
        &w.root,
        Value::Null,
    )
    .await;
    assert_eq!(r.body["state"], "cancelled");

    // the refreshes of a refresh_source apply name the run; the run page counts them
    let page = rest(&w.app, "GET", "/admin/tasks", &w.root, Value::Null).await;
    let Some(source) = page.body["sources"]
        .as_array()
        .unwrap()
        .first()
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        return;
    };
    let item = w
        .srv
        .app
        .upsert_catalog_item(NewCatalogItem {
            kind: KindId::new("book").unwrap(),
            title: "Dune".into(),
            original_title: None,
            year: None,
            description: None,
            external_ids: vec![ExternalId::new(&source, "X1")],
            attributes: json!({}),
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap();
    let robin = w.srv.app.user_by_username("robin").await.unwrap().unwrap();
    let actor = Actor {
        user_id: robin.id,
        role: robin.role,
    };
    w.srv
        .app
        .add_to_library(actor, item.id, None)
        .await
        .unwrap();
    let args = json!({"source": source});
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/refresh_source/dry-run",
        &w.root,
        args,
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let dry = r.body["id"].as_str().unwrap().to_string();
    work(&w.srv).await;
    let r = rest(
        &w.app,
        "GET",
        &format!("/admin/tasks/runs/{dry}"),
        &w.root,
        Value::Null,
    )
    .await;
    assert_eq!(r.body["counts"]["items"], 1, "{}", r.text);
    assert!(
        r.body["log"][0].as_str().unwrap().contains("Dune"),
        "titles may appear: {}",
        r.text
    );
    w.root = reauth(&w).await;
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/refresh_source/apply",
        &w.root,
        json!({"dry_run_of": dry}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let applied = r.body["id"].as_str().unwrap().to_string();
    work(&w.srv).await;
    let r = rest(
        &w.app,
        "GET",
        &format!("/admin/tasks/runs/{applied}"),
        &w.root,
        Value::Null,
    )
    .await;
    assert_eq!(r.body["state"], "done", "{}", r.text);
    assert_eq!(r.body["follow_ups"]["queued"], 1, "{}", r.text);
    let r = rest(
        &w.app,
        "POST",
        &format!("/admin/tasks/runs/{applied}/cancel"),
        &w.root,
        json!({"drop_queued": true}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["state"], "done", "a finished run stays as it ended");
    assert_eq!(r.body["follow_ups"]["queued"], 0, "{}", r.text);
    let cancelled: Vec<String> = audit(&w.srv)
        .await
        .into_iter()
        .map(|(a, _, _)| a)
        .filter(|a| a == "task.cancelled")
        .collect();
    assert_eq!(cancelled.len(), 2);
}

#[tokio::test]
async fn the_shell_records_and_audits_its_runs_and_may_force_a_stuck_one() {
    let Some(w) = world().await else {
        return;
    };
    let cfg = cfg(&w.srv.config.database.url);
    let env = server::tasks::TaskEnv::open(&cfg).await.unwrap();
    let cipher: std::sync::Arc<dyn app::ports::SecretCipher> =
        std::sync::Arc::new(auth::secrets::KeyRing::generate().0);
    let store = auth::admin_pg::PgAdminStore::new(env.pool.clone(), cipher);
    let run = |apply: bool, force: bool| server::tasks::CliRun {
        task: Task::OrphanedSessions,
        args: TaskArgs::default(),
        apply,
        force,
    };
    let text = server::tasks::cli_run(&env, &store, run(false, false))
        .await
        .unwrap();
    assert!(text.contains("nothing to do"), "{text}");
    let last = w.srv.queue.recent_task_runs(1).await.unwrap().remove(0);
    assert_eq!(
        (last.actor_kind.as_str(), last.state, last.job_id),
        ("cli", jobs::tasks::RunState::Done, None)
    );

    // a panel run holds the instance: the shell waits, or ends it with --force
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/reindex/dry-run",
        &w.root,
        json!({}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let e = server::tasks::cli_run(&env, &store, run(true, false))
        .await
        .unwrap_err();
    assert!(
        e.to_string()
            .contains("reindex is running, started by root"),
        "{e}"
    );
    server::tasks::cli_run(&env, &store, run(true, true))
        .await
        .unwrap();
    let r = rest(
        &w.app,
        "GET",
        &format!("/admin/tasks/runs/{}", r.body["id"].as_str().unwrap()),
        &w.root,
        Value::Null,
    )
    .await;
    assert_eq!(r.body["state"], "failed");
    assert!(r.body["error"].as_str().unwrap().contains("--force"));
    let rows: Vec<(String, String)> = audit(&w.srv)
        .await
        .into_iter()
        .map(|(a, k, _)| (a, k))
        .collect();
    let s = |a: &str, k: &str| (a.to_string(), k.to_string());
    assert_eq!(
        rows,
        [
            s("task.started", "cli"),
            s("task.finished", "cli"),
            s("task.started", "user"),
            s("task.forced", "cli"),
            s("task.started", "cli"),
            s("task.finished", "cli"),
        ]
    );
}

/// Progress nobody reads.
struct Quiet;

#[async_trait::async_trait]
impl server::tasks::Progress for Quiet {
    async fn phase(&self, _: &str) {}
    async fn counts(&self, _: usize, _: usize) -> bool {
        true
    }
    async fn log(&self, _: Vec<String>) {}
    async fn cancelled(&self) -> bool {
        false
    }
}

/// Design Q8 (#32): a task job claimed twice does not run a finished run again, and every
/// task this test can run offline applies twice without changing more the second time.
/// `match_books` and `match_editions` look only at books without a work or an edition: see
/// the `book_stubs` tests (a second `match_books` finds nothing to match) and
/// `editions::an_entry_added_through_an_isbn_gets_that_edition`.
#[tokio::test]
async fn every_task_applies_twice() {
    let Some(w) = world().await else {
        return;
    };
    // the job twice
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/orphaned_sessions/dry-run",
        &w.root,
        json!({}),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.text);
    let job = work(&w.srv).await;
    let handler = w.srv.worker().handler(&job.kind).unwrap();
    handler.run(&job).await.unwrap();
    let finished = audit(&w.srv)
        .await
        .into_iter()
        .filter(|(a, _, _)| a == "task.finished")
        .count();
    assert_eq!(finished, 1, "a finished run is not run again");

    // the tasks twice
    let cfg = cfg(&w.srv.config.database.url);
    let env = server::tasks::TaskEnv::open(&cfg).await.unwrap();
    let queued = |pool: sqlx::PgPool| async move {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM jobs WHERE state = 'queued'")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    for task in [
        Task::OrphanedSessions,
        Task::RefreshFailed,
        Task::BackfillSessions,
    ] {
        let first = server::tasks::run_task(&env, task, &TaskArgs::default(), true, None, &Quiet)
            .await
            .unwrap();
        let jobs_after_first = queued(w.srv.pool.clone()).await;
        let second = server::tasks::run_task(&env, task, &TaskArgs::default(), true, None, &Quiet)
            .await
            .unwrap();
        assert_eq!(queued(w.srv.pool.clone()).await, jobs_after_first, "{task}");
        if task == Task::OrphanedSessions {
            assert_eq!(second.counts["sessions"], 0, "{task}: {first:?}");
        }
    }
    // reindex queues the same documents again: the indexer writes the same documents
    let a = server::tasks::run_task(
        &env,
        Task::Reindex,
        &TaskArgs::default(),
        true,
        None,
        &Quiet,
    )
    .await
    .unwrap();
    let b = server::tasks::run_task(
        &env,
        Task::Reindex,
        &TaskArgs::default(),
        true,
        None,
        &Quiet,
    )
    .await
    .unwrap();
    assert_eq!(a.counts["documents"], b.counts["documents"]);
}

/// Runs are kept 90 days (design Q9): the nightly audit retention job deletes older ones.
#[tokio::test]
async fn the_nightly_retention_deletes_runs_after_ninety_days() {
    let Some(w) = world().await else {
        return;
    };
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/reindex/dry-run",
        &w.root,
        json!({}),
    )
    .await;
    let old = uuid::Uuid::parse_str(r.body["id"].as_str().unwrap()).unwrap();
    work(&w.srv).await;
    let r = rest(
        &w.app,
        "POST",
        "/admin/tasks/reindex/dry-run",
        &w.root,
        json!({}),
    )
    .await;
    let new = uuid::Uuid::parse_str(r.body["id"].as_str().unwrap()).unwrap();
    work(&w.srv).await;
    sqlx::query("UPDATE admin_task_runs SET created_at = now() - interval '91 days' WHERE id = $1")
        .bind(old)
        .execute(&w.srv.pool)
        .await
        .unwrap();
    let job = jobs::Job {
        id: uuid::Uuid::now_v7(),
        lane: app::ports::Lane::BackgroundRefresh,
        kind: "admin.audit_retention".into(),
        payload: json!({}),
        dedupe_key: None,
        attempts: 1,
        max_attempts: 5,
    };
    w.srv
        .worker()
        .handler(&job.kind)
        .unwrap()
        .run(&job)
        .await
        .unwrap();
    assert!(w.srv.queue.task_run(old).await.unwrap().is_none());
    assert!(w.srv.queue.task_run(new).await.unwrap().is_some());
}

/// #43 on Postgres: a "watched with" view and a "Copy to my log" copy as 1.0 left them get
/// their step, view and origin from the task; the dry run writes nothing, the second apply
/// changes nothing; the panel's log names no member, the shell's text does.
#[tokio::test]
async fn the_backfill_fills_sessions_from_before_1_1_0() {
    let Some(w) = world().await else {
        return;
    };
    let a = &w.srv.app;
    let alice = a
        .register_user("alice", "Alice", None, domain::user::Role::Member)
        .await
        .unwrap();
    let bob = a
        .register_user("bob", "Bob", None, domain::user::Role::Member)
        .await
        .unwrap();
    let me = Actor {
        user_id: alice.id,
        role: alice.role,
    };
    let anna = a.create_companion(me, "Anna").await.unwrap();
    let movie = a
        .upsert_catalog_item(NewCatalogItem {
            kind: KindId::new("movie").unwrap(),
            title: "Coco".into(),
            original_title: None,
            year: Some(2017),
            description: None,
            external_ids: vec![ExternalId::new("test", "coco")],
            attributes: json!({}),
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap();
    let op = uuid::Uuid::from_u128(0x43);
    let view = a
        .log_view_with(
            me,
            movie.id,
            domain::progress::Progress::Finished,
            None,
            Some(op),
            vec![anna.id],
        )
        .await
        .unwrap();
    let id = app::view_session_id(alice.id, op);
    let mut old = a.repos.sessions.get(id).await.unwrap().unwrap();
    old.progress = None;
    old.event_id = None;
    a.repos.sessions.update(&old).await.unwrap();
    // bob's copy as 1.0 made it: a derived id, no mark
    let mut copy = old.clone();
    copy.id = domain::ids::SessionId(uuid::Uuid::new_v5(&old.id.0, bob.id.0.as_bytes()));
    copy.owner = bob.id;
    copy.participants = vec![domain::session::Participant::new(bob.self_companion)];
    a.repos.sessions.insert(&copy).await.unwrap();

    let cfg = cfg(&w.srv.config.database.url);
    let env = server::tasks::TaskEnv::open(&cfg).await.unwrap();
    let args = TaskArgs::default();
    let dry = server::tasks::run_task(&env, Task::BackfillSessions, &args, false, None, &Quiet)
        .await
        .unwrap();
    assert_eq!(dry.counts["views"], 1, "{dry:?}");
    assert_eq!(dry.counts["copies"], 1, "{dry:?}");
    assert_eq!(dry.counts["copy_without_view"], 1, "{dry:?}");
    assert!(dry.shell.contains("alice"), "{}", dry.shell);
    assert!(!dry.report.contains("alice"), "{}", dry.report);
    assert_eq!(a.repos.sessions.get(id).await.unwrap().unwrap(), old);

    let first = server::tasks::run_task(&env, Task::BackfillSessions, &args, true, None, &Quiet)
        .await
        .unwrap();
    assert_eq!(first.counts["views"], 1);
    let s = a.repos.sessions.get(id).await.unwrap().unwrap();
    assert_eq!(s.event_id, Some(view.id));
    assert_eq!(s.progress, Some(domain::progress::Progress::Finished));
    let c = a.repos.sessions.get(copy.id).await.unwrap().unwrap();
    assert_eq!(c.copied_from, Some(old.id));
    assert!(c.copy_kept);

    let second = server::tasks::run_task(&env, Task::BackfillSessions, &args, true, None, &Quiet)
        .await
        .unwrap();
    assert_eq!(second.counts["views"], 0, "{second:?}");
    assert_eq!(second.counts["copies"], 0, "{second:?}");
    assert_eq!(second.counts["copy_without_view"], 1);
}
