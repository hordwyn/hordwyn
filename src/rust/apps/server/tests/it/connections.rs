//! Connected servers over HTTP (#36, #42; DEC-940..942): an Audiobookshelf stand-in on
//! 127.0.0.1 (wiremock, answers shaped like its public API documentation) that the operator
//! lists in `outbound.allow_private_hosts`; another local port is refused as a private
//! network. The key is stored encrypted, a sync records what moved once even when two runs
//! start at once, the waiting list answers "Add by hand" and "Ignore", and "Bring in your
//! history" starts a dry run on the imports page.

// One scenario per test on purpose: the steps share a server and a stand-in.
#![allow(clippy::too_many_lines, clippy::many_single_char_names)]

use crate::support;

use serde_json::{Value, json};
use server::{Overrides, Server};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn repo(p: &str) -> String {
    format!("{}/../../../../{p}", env!("CARGO_MANIFEST_DIR"))
}

struct T {
    srv: Server,
    app: axum::Router,
    abs: MockServer,
}

fn ms(s: &str) -> i64 {
    s.parse::<chrono::DateTime<chrono::Utc>>()
        .unwrap()
        .timestamp_millis()
}

fn progress(item: &str, t: f64, last: &str) -> Value {
    json!({"id": item, "libraryItemId": item, "episodeId": null, "duration": 36000.0,
        "currentTime": t, "isFinished": false, "lastUpdate": ms(last), "finishedAt": null})
}

impl T {
    async fn new() -> Option<Self> {
        let db = store_pg::testing::fresh_db_url().await?;
        let abs = MockServer::start().await;
        let toml = format!(
            "[database]\nurl = \"{db}\"\n[secrets]\nephemeral = true\n[storage]\nbackend = \"memory\"\n[search]\nbackend = \"postgres\"\n\
             [auth]\nsignup = \"open\"\nsecure_cookies = false\n[brand]\ndir = \"{}\"\n\
             [outbound]\nallow_private_hosts = [\"127.0.0.1:{}\"]\n",
            repo("config/brand/default"),
            abs.address().port()
        );
        let cfg = config::AppConfig::from_sources(&toml, Vec::new()).unwrap();
        let srv = Server::build(cfg, config::ServerRole::All, Overrides::default())
            .await
            .unwrap();
        let options = leptos::prelude::LeptosOptions::builder()
            .output_name("app")
            .build();
        let app = srv.app_router(&options);
        Some(Self { srv, app, abs })
    }

    async fn call(&self, m: &str, uri: &str, cookie: &str, body: Option<Value>) -> (u16, Value) {
        let mut req = axum::http::Request::builder()
            .method(m)
            .uri(format!("/api/v1{uri}"))
            .header("cookie", cookie);
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        let body = body.map_or_else(axum::body::Body::empty, |b| {
            axum::body::Body::from(b.to_string())
        });
        let resp = support::send(&self.app, req.body(body).unwrap()).await;
        let status = resp.status().as_u16();
        (
            status,
            serde_json::from_slice(&resp.into_body()).unwrap_or(Value::Null),
        )
    }

    async fn sign_up(&self, username: &str) -> String {
        let req = axum::http::Request::builder()
            .method("POST")
            .uri("/api/v1/auth/sign-up")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(
                json!({"username": username, "display_name": username,
                    "password": "correct horse battery"})
                .to_string(),
            ))
            .unwrap();
        let resp = support::send(&self.app, req).await;
        assert_eq!(resp.status(), 201);
        let cookie = resp.headers()["set-cookie"].to_str().unwrap();
        cookie.split(';').next().unwrap().to_string()
    }

    async fn serve(&self, list: &[Value]) {
        self.abs.reset().await;
        Mock::given(method("GET"))
            .and(path("/api/me"))
            .and(header("authorization", "Bearer abs-key"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"id": "u1", "username": "robin", "mediaProgress": list})),
            )
            .mount(&self.abs)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/libraries"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"libraries": [{"id": "l1"}]})),
            )
            .mount(&self.abs)
            .await;
        for (id, title) in [("li_1", "Quiet Harbour"), ("li_2", "Night Ferry")] {
            Mock::given(method("GET"))
                .and(path(format!("/api/items/{id}")))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "id": id, "mediaType": "book", "media": {"metadata": {"title": title,
                        "authorName": "Robin Reed", "publishedYear": "2014"},
                        "duration": 36000.0, "audioFiles": [{"ino": "1"}]}})))
                .mount(&self.abs)
                .await;
        }
    }

    fn connections(&self) -> &integrations::connections::Connections {
        self.srv.api.connections.as_deref().unwrap()
    }
}

#[tokio::test]
async fn a_connected_audiobookshelf_server_is_polled_and_its_books_wait_for_a_match() {
    let Some(t) = T::new().await else {
        return;
    };
    let robin = t.sign_up("robin").await;
    let base = format!("http://127.0.0.1:{}", t.abs.address().port());
    t.serve(&[]).await;
    // another local port is a private network the operator did not list
    let (s, v) = t
        .call(
            "POST",
            "/connections",
            &robin,
            Some(json!({"kind": "audiobookshelf", "base_url": "http://127.0.0.1:1", "key": "abs-key"})),
        )
        .await;
    assert_eq!(
        (s, v["code"].as_str()),
        (422, Some("address_private")),
        "{v}"
    );
    assert_eq!(v["message"], "127.0.0.1:1");
    // a wrong key is refused before anything is stored
    let (s, v) = t
        .call(
            "POST",
            "/connections",
            &robin,
            Some(json!({"kind": "audiobookshelf", "base_url": base, "key": "wrong"})),
        )
        .await;
    assert_eq!(s, 422, "{v}");
    let (s, v) = t
        .call(
            "POST",
            "/connections",
            &robin,
            Some(json!({"kind": "audiobookshelf", "base_url": base, "key": "abs-key"})),
        )
        .await;
    assert_eq!(s, 201, "{v}");
    assert_eq!(v["libraries"], 1);
    let id: uuid::Uuid = v["connection"]["id"].as_str().unwrap().parse().unwrap();
    // stored encrypted, listed for its owner only
    let secret: Vec<u8> =
        sqlx::query_scalar("SELECT secret FROM integration_connections WHERE id = $1")
            .bind(id)
            .fetch_one(&t.srv.pool)
            .await
            .unwrap();
    assert!(!String::from_utf8_lossy(&secret).contains("abs-key"));
    let kim = t.sign_up("kim").await;
    let (_, list) = t.call("GET", "/connections", &kim, None).await;
    assert_eq!(list.as_array().unwrap().len(), 0);
    // the first sync notes where the server stands; then two books move
    t.connections().sync(id).await.unwrap();
    t.serve(&[
        progress("li_1", 1200.0, "2026-01-02T10:00:00Z"),
        progress("li_2", 600.0, "2026-01-02T11:00:00Z"),
    ])
    .await;
    let (a, b) = tokio::join!(t.connections().sync(id), t.connections().sync(id));
    let (a, b) = (a.unwrap(), b.unwrap());
    // a run that starts while the other holds the claim ends without work; one that starts
    // after it finds nothing new: either way the books are listed once
    assert!(!(a.skipped && b.skipped), "at least one run does the work");
    let (_, list) = t.call("GET", "/connections", &robin, None).await;
    let waiting = list[0]["waiting"].as_array().unwrap().clone();
    assert_eq!(waiting.len(), 2, "{list}");
    assert_eq!(waiting[0]["title"], "Quiet Harbour");
    assert_eq!(waiting[0]["pending"], true);
    // Add by hand records the kept position; Ignore never asks again
    let (s, v) = t
        .call(
            "POST",
            &format!("/connections/{id}/waiting/add"),
            &robin,
            Some(json!({"source_id": "li_1"})),
        )
        .await;
    assert_eq!(s, 200, "{v}");
    let item = v["item_id"].as_str().unwrap().to_string();
    let (s, events) = t
        .call("GET", &format!("/items/{item}/progress"), &robin, None)
        .await;
    assert_eq!(s, 200, "{events}");
    assert_eq!(events.as_array().unwrap().len(), 1, "{events}");
    let (s, _) = t
        .call(
            "POST",
            &format!("/connections/{id}/waiting/ignore"),
            &robin,
            Some(json!({"source_id": "li_2"})),
        )
        .await;
    assert_eq!(s, 204);
    let (_, list) = t.call("GET", "/connections", &robin, None).await;
    assert_eq!(list[0]["waiting"].as_array().unwrap().len(), 0);
    assert_eq!(
        (list[0]["linked"].as_u64(), list[0]["ignored"].as_u64()),
        (Some(1), Some(1))
    );
    // another person cannot touch it
    let (s, _) = t
        .call("POST", &format!("/connections/{id}/sync"), &kim, None)
        .await;
    assert_eq!(s, 404);
    // pause, history, remove
    let (s, v) = t
        .call(
            "POST",
            &format!("/connections/{id}/pause"),
            &robin,
            Some(json!({"paused": true})),
        )
        .await;
    assert_eq!((s, v["state"].as_str()), (200, Some("paused")));
    let (s, v) = t
        .call("POST", &format!("/connections/{id}/history"), &robin, None)
        .await;
    assert_eq!(s, 202, "{v}");
    assert_eq!(v["dry_run"], true);
    assert_eq!(v["format"], "audiobookshelf-json");
    let (s, _) = t
        .call("DELETE", &format!("/connections/{id}"), &robin, None)
        .await;
    assert_eq!(s, 204);
    let (s, events) = t
        .call("GET", &format!("/items/{item}/progress"), &robin, None)
        .await;
    assert_eq!(
        (s, events.as_array().unwrap().len()),
        (200, 1),
        "what it recorded stays"
    );
}

/// #32: two runs of the sync job at once: the claim lets one work, and the steps it records
/// carry op ids from the server's times, so a later run of the same state adds nothing.
#[tokio::test]
async fn two_syncs_at_once_record_each_step_once() {
    let Some(t) = T::new().await else {
        return;
    };
    let robin = t.sign_up("robin").await;
    let base = format!("http://127.0.0.1:{}", t.abs.address().port());
    t.serve(&[]).await;
    let (_, v) = t
        .call(
            "POST",
            "/connections",
            &robin,
            Some(json!({"kind": "audiobookshelf", "base_url": base, "key": "abs-key"})),
        )
        .await;
    let id: uuid::Uuid = v["connection"]["id"].as_str().unwrap().parse().unwrap();
    t.connections().sync(id).await.unwrap();
    // a book robin matched once is linked through the import map
    t.serve(&[progress("li_1", 1200.0, "2026-01-02T10:00:00Z")])
        .await;
    t.connections().sync(id).await.unwrap();
    let (_, v) = t
        .call(
            "POST",
            &format!("/connections/{id}/waiting/add"),
            &robin,
            Some(json!({"source_id": "li_1"})),
        )
        .await;
    let item = v["item_id"].as_str().unwrap().to_string();
    t.serve(&[progress("li_1", 4800.0, "2026-01-03T10:00:00Z")])
        .await;
    let runs = futures::future::join_all((0..3).map(|_| t.connections().sync(id))).await;
    let worked = runs.iter().filter(|r| !r.as_ref().unwrap().skipped).count();
    assert!(worked >= 1);
    t.connections().sync(id).await.unwrap();
    let n: i64 =
        sqlx::query_scalar("SELECT count(*) FROM progress_events WHERE item_id = $1::uuid")
            .bind(&item)
            .fetch_one(&t.srv.pool)
            .await
            .unwrap();
    assert_eq!(n, 2, "the kept position and the new one, once each");
}
