//! #23 maintenance mode on the server: writes are refused with `503`, `Retry-After` and the
//! code `maintenance` (REST, server functions, the sync push, the watched webhook), reads
//! and signing in work, no job is claimed and page views queue no refresh; the flag
//! survives a restart; an admin with a fresh proof and the CLI switch it, each with an
//! audit row.

// One end-to-end scenario on purpose: the steps share one server and database.
#![allow(clippy::too_many_lines)]

use std::collections::BTreeSet;

use crate::support;

use leptos::server_fn::ServerFn;
use serde_json::{Value, json};
use server::escape::MaintenanceCli;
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
    retry_after: Option<String>,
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
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .map(|v| v.to_str().unwrap().to_string())
    };
    let cookie = header("set-cookie").map(|v| v.split(';').next().unwrap().to_string());
    let retry_after = header("retry-after");
    let status = resp.status().as_u16();
    let bytes = resp.into_body();
    Resp {
        status,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        text: String::from_utf8_lossy(&bytes).into_owned(),
        cookie,
        retry_after,
    }
}

async fn rest(
    app: &axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    body: Value,
) -> Resp {
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    send(
        app,
        method,
        &format!("/api/v1{uri}"),
        cookie,
        "application/json",
        body,
    )
    .await
}

async fn server_fn(app: &axum::Router, path: &str, cookie: Option<&str>, body: &str) -> Resp {
    send(
        app,
        "POST",
        path,
        cookie,
        "application/x-www-form-urlencoded",
        body.into(),
    )
    .await
}

fn account(name: &str) -> Value {
    json!({"username": name, "display_name": name, "password": "correct horse battery"})
}

fn assert_refused(r: &Resp, what: &str) {
    assert_eq!(r.status, 503, "{what}: {}", r.text);
    assert_eq!(r.retry_after.as_deref(), Some("300"), "{what}");
}

async fn audit(srv: &Server) -> Vec<(String, String)> {
    sqlx::query_as(
        "SELECT action, actor_kind FROM admin_audit WHERE action LIKE 'maintenance.%' ORDER BY at, id",
    )
    .fetch_all(&srv.pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn maintenance_mode_refuses_writes_and_keeps_reads() {
    let Some(db) = store_pg::testing::fresh_db_url().await else {
        return;
    };
    let srv = Server::build(cfg(&db), config::ServerRole::All, Overrides::default())
        .await
        .unwrap();
    let options = leptos::prelude::LeptosOptions::builder()
        .output_name("app")
        .build();
    let app = srv.app_router(&options);
    let r = rest(&app, "POST", "/setup/account", None, account("root")).await;
    let root = r.cookie.expect("root signed in");
    let r = rest(&app, "POST", "/auth/sign-up", None, account("robin")).await;
    assert_eq!(r.status, 201, "{}", r.text);
    let robin = r.cookie.unwrap();
    let m = Some(robin.as_str());

    // only admins, and only with a fresh proof
    let on = json!({"on": true, "note": "upgrade"});
    let r = rest(&app, "PUT", "/admin/maintenance", m, on.clone()).await;
    assert_eq!(r.status, 403, "{}", r.text);
    sqlx::query(
        "UPDATE auth_sessions SET reauth_at = now() - interval '2 hours', reauth_slide_at = NULL",
    )
    .execute(&srv.pool)
    .await
    .unwrap();
    let r = rest(&app, "PUT", "/admin/maintenance", Some(&root), on.clone()).await;
    assert_eq!(
        (r.status, r.body["code"].as_str()),
        (403, Some("reauth_required"))
    );
    let r = rest(
        &app,
        "POST",
        "/auth/reauth",
        Some(&root),
        json!({"password": "correct horse battery"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let root = r.cookie.unwrap();
    let a = Some(root.as_str());
    let r = rest(&app, "PUT", "/admin/maintenance", a, on).await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        (
            r.body["on"].as_bool(),
            r.body["by"].as_str(),
            r.body["note"].as_str()
        ),
        (Some(true), Some("root"), Some("upgrade"))
    );

    // writes: REST, the sync push, the webhook, a server function
    let r = rest(&app, "POST", "/lists", m, json!({"name": "Later"})).await;
    assert_refused(&r, "REST write");
    assert_eq!(r.body["code"], "maintenance");
    let r = rest(&app, "POST", "/sync/commands", m, json!({"commands": []})).await;
    assert_refused(&r, "sync push");
    let r = rest(&app, "POST", "/hooks/watched", None, json!({})).await;
    assert_refused(&r, "webhook");
    let r = rest(&app, "POST", "/auth/sign-up", None, account("eve")).await;
    assert_refused(&r, "sign-up");
    let r = server_fn(&app, web::api::CreateList::PATH, m, "name=Later").await;
    assert_refused(&r, "server function write");
    assert!(
        r.text.starts_with("ServerError|maintenance"),
        "the browser reads the code: {}",
        r.text
    );
    // the beacon is answered and dropped
    let r = rest(&app, "POST", "/usage/funnel", m, json!({"events": []})).await;
    assert_eq!(r.status, 204, "{}", r.text);

    // reads, signing in and the switch stay open
    let r = rest(&app, "GET", "/library", m, Value::Null).await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = server_fn(&app, web::api::Kinds::PATH, m, "").await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = rest(
        &app,
        "POST",
        "/auth/sign-in",
        None,
        json!({"username": "robin", "password": "correct horse battery"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = rest(&app, "GET", "/admin/overview", a, Value::Null).await;
    assert_eq!(r.body["maintenance"]["on"], true, "{}", r.text);
    let page = send(&app, "GET", "/", m, "text/html", String::new()).await;
    assert!(
        page.text.contains("maintenance-banner"),
        "every page shows the banner"
    );

    // no job is claimed; a page view queues no refresh
    let lanes = [
        app::ports::Lane::Interactive,
        app::ports::Lane::BackgroundRefresh,
    ];
    srv.queue
        .push(app::ports::NewJob {
            lane: app::ports::Lane::BackgroundRefresh,
            kind: "storage.evict".into(),
            payload: json!({}),
            dedupe_key: None,
            priority: 0,
            run_at: None,
        })
        .await
        .unwrap();
    assert!(
        srv.queue
            .claim(&lanes, std::time::Duration::from_secs(60))
            .await
            .unwrap()
            .is_none()
    );
    let refresh = app::ports::NewJob {
        lane: app::ports::Lane::Interactive,
        kind: app::REFRESH_JOB.into(),
        payload: json!({"item_id": uuid::Uuid::now_v7()}),
        dedupe_key: None,
        priority: 0,
        run_at: None,
    };
    assert!(srv.jobs().enqueue(refresh.clone()).await.is_err());

    // a restart keeps it on
    let again = Server::build(cfg(&db), config::ServerRole::All, Overrides::default())
        .await
        .unwrap();
    assert!(
        again.maintenance_flag().is_on(),
        "the new start is in maintenance"
    );

    // off again (the proof expired meanwhile: re-authentication works in maintenance)
    sqlx::query(
        "UPDATE auth_sessions SET reauth_at = now() - interval '2 hours', reauth_slide_at = NULL",
    )
    .execute(&srv.pool)
    .await
    .unwrap();
    let off = json!({"on": false});
    let r = rest(&app, "PUT", "/admin/maintenance", a, off.clone()).await;
    assert_eq!(
        (r.status, r.body["code"].as_str()),
        (403, Some("reauth_required"))
    );
    let r = rest(
        &app,
        "POST",
        "/auth/reauth",
        a,
        json!({"password": "correct horse battery"}),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let root = r.cookie.unwrap();
    let r = rest(&app, "PUT", "/admin/maintenance", Some(&root), off).await;
    assert_eq!(
        (r.status, r.body["on"].as_bool()),
        (200, Some(false)),
        "{}",
        r.text
    );
    let r = rest(&app, "POST", "/lists", m, json!({"name": "Later"})).await;
    assert_eq!(r.status, 201, "{}", r.text);
    assert!(srv.jobs().enqueue(refresh).await.is_ok());
    assert!(
        srv.queue
            .claim(&lanes, std::time::Duration::from_secs(60))
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(
        audit(&srv).await,
        [
            ("maintenance.on".to_string(), "user".to_string()),
            ("maintenance.off".to_string(), "user".to_string())
        ]
    );
}

/// The CLI switches the same flag; the web process reads it on its next poll. `status`
/// exits 0 when it is on and idle, 3 with jobs running, 1 when off.
#[tokio::test]
async fn the_cli_switches_maintenance_and_status_tells_the_upgrade_script() {
    let Some(db) = store_pg::testing::fresh_db_url().await else {
        return;
    };
    let cfg = cfg(&db);
    let srv = Server::build(cfg.clone(), config::ServerRole::All, Overrides::default())
        .await
        .unwrap();
    let cli = MaintenanceCli::open(&cfg).await.unwrap();
    assert_eq!(cli.status().await.unwrap().exit_code(), 1);
    assert!(cli.on(Some("upgrade")).await.unwrap());
    assert!(!cli.on(None).await.unwrap(), "on already");
    let r = cli.status().await.unwrap();
    assert_eq!(
        (r.exit_code(), r.state.as_ref().unwrap().by.as_str()),
        (0, "cli")
    );
    assert!(r.text().contains("upgrade"), "{}", r.text());

    // the web process has not read it yet; its poll does
    assert!(!srv.maintenance_flag().is_on());
    let admin = srv.api.admin.as_ref().unwrap();
    assert!(api::admin::maintenance::refresh(admin).await.unwrap());
    assert!(srv.maintenance_flag().is_on());

    // a job a worker holds (claimed before the switch): status says 3
    sqlx::query(
        "INSERT INTO jobs (id, lane, kind, payload, state, attempts, locked_until)
         VALUES (gen_random_uuid(), 1, 'storage.evict', '{}', 'running', 1, now() + interval '5 minutes')",
    )
    .execute(&srv.pool)
    .await
    .unwrap();
    assert_eq!(cli.status().await.unwrap().exit_code(), 3);
    sqlx::query("UPDATE jobs SET state = 'done'")
        .execute(&srv.pool)
        .await
        .unwrap();
    assert_eq!(cli.status().await.unwrap().exit_code(), 0);

    assert!(cli.off().await.unwrap());
    assert!(!cli.off().await.unwrap(), "off already");
    assert_eq!(cli.status().await.unwrap().exit_code(), 1);
    assert_eq!(
        audit(&srv).await,
        [
            ("maintenance.on".to_string(), "cli".to_string()),
            ("maintenance.off".to_string(), "cli".to_string())
        ]
    );
}

/// Every server function the web app registers is marked read, write or open for
/// maintenance mode (`server::maintenance::server_fns`); a new one fails here until it is.
#[test]
fn every_server_function_is_marked_read_or_write() {
    let marked: BTreeSet<&str> = server::maintenance::server_fns()
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    let registered: BTreeSet<&str> = leptos::server_fn::axum::server_fn_paths()
        .map(|(path, _)| path)
        .collect();
    let missing: Vec<&&str> = registered.difference(&marked).collect();
    assert!(
        missing.is_empty(),
        "server functions not marked for maintenance mode (apps/server/src/maintenance.rs): {missing:?}"
    );
    let gone: Vec<&&str> = marked.difference(&registered).collect();
    assert!(gone.is_empty(), "marked but not registered: {gone:?}");
    assert_eq!(
        marked.len(),
        server::maintenance::server_fns().len(),
        "each function once"
    );
}
