//! #49: one server panic "`use_i18n` context missing" was seen once in an isolated e2e run. A
//! search found no page path that reads the messages outside their provider (DEC line of
//! #49); this renders every page route signed in and out, in German, many at once, with
//! a third of the browsers leaving after the first chunk (a failing e2e test closes its page
//! mid-stream), and fails when a render panics or a full answer breaks off.

use std::time::Duration;

use axum::body::Body;
use http_body_util::BodyExt;
use server::{Overrides, Server};
use tower::ServiceExt;

fn repo(p: &str) -> String {
    format!("{}/../../../../{p}", env!("CARGO_MANIFEST_DIR"))
}

async fn server() -> Server {
    let db = store_pg::testing::fresh_db_url().await.expect("database");
    let toml = format!(
        "[database]\nurl = \"{db}\"\n[secrets]\nephemeral = true\n[storage]\nbackend = \"memory\"\n[search]\nbackend = \"postgres\"\n\
         [auth]\nsignup = \"open\"\nsecure_cookies = false\n[brand]\ndir = \"{}\"\n",
        repo("config/brand/default")
    );
    let cfg = config::AppConfig::from_sources(&toml, Vec::new()).unwrap();
    Server::build(cfg, config::ServerRole::All, Overrides::default())
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_page_renders_while_browsers_leave_mid_stream() {
    if std::env::var_os("TEST_DATABASE_URL").is_none() {
        return;
    }
    let srv = server().await;
    let options = leptos::prelude::LeptosOptions::builder()
        .output_name("app")
        .build();
    let app = srv.app_router(&options);
    let body = r#"{"username":"anna","display_name":"Anna","password":"correct horse battery"}"#;
    let resp = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/api/v1/auth/sign-up")
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let cookie = resp.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let pages = [
        "/",
        "/library",
        "/people",
        "/history",
        "/stats",
        "/about",
        "/you",
        "/upcoming",
        "/for-you",
        "/lists",
        "/sheets/new",
        "/settings/account",
        "/settings/notifications",
        "/settings/integrations",
        "/settings/sources",
        "/settings/privacy",
        "/settings/imports",
        "/admin",
        "/admin/instance",
        "/admin/sso",
        "/admin/users",
        "/admin/sources",
        "/admin/storage",
        "/admin/notifications",
        "/admin/tasks",
        "/admin/audit",
        "/nope",
        "/sign-in",
        "/items/00000000-0000-0000-0000-000000000000",
        "/people/00000000-0000-0000-0000-000000000000",
        "/lists/00000000-0000-0000-0000-000000000000",
        "/shared/lists/abc",
    ];
    let mut tasks = Vec::new();
    for round in 0..30usize {
        for (i, p) in pages.iter().enumerate() {
            let app = app.clone();
            let cookie = cookie.clone();
            let p = (*p).to_string();
            let mode = (round + i) % 3;
            tasks.push(tokio::spawn(async move {
                let mut req = axum::http::Request::builder()
                    .uri(&p)
                    .header("accept-language", "de");
                if mode != 2 {
                    req = req.header("cookie", &cookie);
                }
                let resp = app.oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
                let mut body = resp.into_body();
                if mode == 0 {
                    // the browser leaves after the first chunk
                    let wait = Duration::from_millis(u64::try_from(round % 25).unwrap_or(0));
                    let _ = tokio::time::timeout(wait, body.frame()).await;
                    drop(body);
                    Ok(())
                } else {
                    body.collect()
                        .await
                        .map(|_| ())
                        .map_err(|e| format!("{p}: {e}"))
                }
            }));
        }
    }
    for t in tasks {
        let answer = t.await.expect("a page render panicked");
        assert!(answer.is_ok(), "a full answer broke off: {answer:?}");
    }
}
