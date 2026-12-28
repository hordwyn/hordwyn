//! Personal access tokens over HTTP (#38): made with a fresh proof, shown once, kept as a
//! hash, accepted as `Authorization: Bearer` on the REST API for the person's own data only,
//! read only or read and write, never on admin, account or credential routes, never for
//! server functions or pages; revoked, expired, unknown and disabled answer the same 401;
//! rate limited per token; audited.

// One scenario per test on purpose: the steps share a server.
#![allow(clippy::too_many_lines)]

use serde_json::{Value, json};
use server::{Overrides, Server};

use crate::support;

fn repo(p: &str) -> String {
    format!("{}/../../../../{p}", env!("CARGO_MANIFEST_DIR"))
}

struct T {
    srv: Server,
    app: axum::Router,
}

struct Resp {
    status: u16,
    body: Value,
    raw: Vec<u8>,
    headers: axum::http::HeaderMap,
}

impl T {
    async fn new() -> Option<Self> {
        let db = store_pg::testing::fresh_db_url().await?;
        let toml = format!(
            "[database]\nurl = \"{db}\"\n[secrets]\nephemeral = true\n[storage]\nbackend = \"memory\"\n[search]\nbackend = \"postgres\"\n\
             [auth]\nsignup = \"open\"\nsecure_cookies = false\n[brand]\ndir = \"{}\"\n",
            repo("config/brand/default"),
        );
        let cfg = config::AppConfig::from_sources(&toml, Vec::new()).unwrap();
        let srv = Server::build(cfg, config::ServerRole::All, Overrides::default())
            .await
            .unwrap();
        let options = leptos::prelude::LeptosOptions::builder()
            .output_name("app")
            .build();
        let app = srv.app_router(&options);
        Some(Self { srv, app })
    }

    async fn send(
        &self,
        m: &str,
        uri: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> Resp {
        let mut req = axum::http::Request::builder().method(m).uri(uri);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        let body = body.map_or_else(axum::body::Body::empty, |b| {
            axum::body::Body::from(b.to_string())
        });
        let resp = support::send(&self.app, req.body(body).unwrap()).await;
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        Resp {
            status,
            body: serde_json::from_slice(resp.body()).unwrap_or(Value::Null),
            raw: resp.body().to_vec(),
            headers,
        }
    }

    async fn cookie(&self, m: &str, uri: &str, cookie: &str, body: Option<Value>) -> Resp {
        self.send(m, &format!("/api/v1{uri}"), &[("cookie", cookie)], body)
            .await
    }

    async fn bearer(&self, m: &str, uri: &str, token: &str, body: Option<Value>) -> Resp {
        let auth = format!("Bearer {token}");
        self.send(
            m,
            &format!("/api/v1{uri}"),
            &[("authorization", &auth)],
            body,
        )
        .await
    }

    async fn sign_up(&self, username: &str) -> String {
        let r = self
            .send(
                "POST",
                "/api/v1/auth/sign-up",
                &[],
                Some(json!({"username": username, "display_name": username,
                    "password": "correct horse battery"})),
            )
            .await;
        assert_eq!(r.status, 201);
        r.headers["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string()
    }

    async fn user(&self, name: &str) -> uuid::Uuid {
        self.srv
            .app
            .user_by_username(name)
            .await
            .unwrap()
            .unwrap()
            .id
            .0
    }

    /// A token of the cookie's person; `write`: read and write.
    async fn token(&self, cookie: &str, name: &str, write: bool) -> (String, String) {
        let r = self
            .cookie(
                "POST",
                "/access-tokens",
                cookie,
                Some(json!({"name": name, "write": write})),
            )
            .await;
        assert_eq!(r.status, 201, "{}", r.body);
        (
            r.body["value"].as_str().unwrap().to_string(),
            r.body["token"]["id"].as_str().unwrap().to_string(),
        )
    }

    async fn list_names(&self, token: &str) -> Vec<String> {
        let r = self.bearer("GET", "/lists", token, None).await;
        assert_eq!(r.status, 200, "{}", r.body);
        r.body
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["name"].as_str().unwrap().to_string())
            .collect()
    }
}

#[tokio::test]
async fn a_token_is_made_with_a_fresh_proof_shown_once_and_acts_as_its_person() {
    let Some(t) = T::new().await else {
        return;
    };
    let mut robin = t.sign_up("robin").await;
    let sam = t.sign_up("sam").await;
    let robin_id = t.user("robin").await;

    // a proof older than the window: making a token asks for it again
    sqlx::query(
        "UPDATE auth_sessions SET reauth_at = now() - interval '2 hours', reauth_slide_at = NULL
         WHERE user_id = $1",
    )
    .bind(robin_id)
    .execute(&t.srv.pool)
    .await
    .unwrap();
    let r = t
        .cookie(
            "POST",
            "/access-tokens",
            &robin,
            Some(json!({"name": "Dashboard", "write": false})),
        )
        .await;
    assert_eq!(r.status, 403, "{}", r.body);
    assert_eq!(r.body["code"], "reauth_required");
    let r = t
        .cookie(
            "POST",
            "/auth/reauth",
            &robin,
            Some(json!({"password": "correct horse battery"})),
        )
        .await;
    assert!(r.status < 300, "{} {}", r.status, r.body);
    // the session id is regenerated with the proof
    robin = r.headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();

    // shown once: the answer has the value, the list and the database only a hash
    let r = t
        .cookie(
            "POST",
            "/access-tokens",
            &robin,
            Some(json!({"name": "Dashboard", "write": false})),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.body);
    let read = r.body["value"].as_str().unwrap().to_string();
    assert!(read.starts_with("pat_"), "{read}");
    assert!(read.len() > 40, "{read}");
    assert_eq!(r.body["token"]["name"], "Dashboard");
    assert_eq!(r.body["token"]["write"], false);
    assert!(r.body["token"]["last_used_at"].is_null());
    let read_id = r.body["token"]["id"].as_str().unwrap().to_string();
    let list = t.cookie("GET", "/access-tokens", &robin, None).await;
    assert_eq!(list.status, 200);
    assert_eq!(list.body.as_array().unwrap().len(), 1);
    assert!(
        !String::from_utf8_lossy(&list.raw).contains(&read[4..]),
        "the list never holds the value"
    );
    let stored: Vec<(String,)> = sqlx::query_as("SELECT token_hash FROM access_tokens")
        .fetch_all(&t.srv.pool)
        .await
        .unwrap();
    assert_eq!(stored.len(), 1);
    assert_ne!(stored[0].0, read);
    assert!(!stored[0].0.contains(&read[4..]));
    // an empty name is refused
    let r = t
        .cookie(
            "POST",
            "/access-tokens",
            &robin,
            Some(json!({"name": "  ", "write": false})),
        )
        .await;
    assert_eq!(r.status, 400, "{}", r.body);

    // own data only: robin's token sees robin's lists, not sam's
    let r = t
        .cookie("POST", "/lists", &robin, Some(json!({"name": "Robin's"})))
        .await;
    assert_eq!(r.status, 201);
    let r = t
        .cookie("POST", "/lists", &sam, Some(json!({"name": "Sam's"})))
        .await;
    assert_eq!(r.status, 201);
    assert_eq!(t.list_names(&read).await, vec!["Robin's".to_string()]);
    let me = t.bearer("GET", "/auth/me", &read, None).await;
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(me.body["username"], "robin");

    // last used is recorded
    let list = t.cookie("GET", "/access-tokens", &robin, None).await;
    assert!(!list.body[0]["last_used_at"].is_null(), "{}", list.body);

    // read only: no writes, with its own code
    let r = t
        .bearer("POST", "/lists", &read, Some(json!({"name": "Nope"})))
        .await;
    assert_eq!(r.status, 403, "{}", r.body);
    assert_eq!(r.body["code"], "token_read_only");
    // the Library query is a read sent as POST (the dashboard example of the docs)
    let r = t
        .bearer(
            "POST",
            "/library/query",
            &read,
            Some(json!({"statuses": ["in_progress"], "sort": "last_activity", "limit": 10})),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);

    // read and write: a write goes through, also with a foreign origin (no cookie, no CSRF)
    let (write, write_id) = t.token(&robin, "Script", true).await;
    let auth = format!("Bearer {write}");
    let r = t
        .send(
            "POST",
            "/api/v1/lists",
            &[
                ("authorization", &auth),
                ("origin", "https://elsewhere.example.org"),
                ("sec-fetch-site", "cross-site"),
            ],
            Some(json!({"name": "From a script"})),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.body);

    // never as admin, never on account or credential routes
    sqlx::query("UPDATE users SET role = 'admin' WHERE id = $1")
        .bind(robin_id)
        .execute(&t.srv.pool)
        .await
        .unwrap();
    let r = t.cookie("GET", "/admin/overview", &robin, None).await;
    assert_eq!(r.status, 200, "the session is an admin's: {}", r.body);
    for (m, path) in [
        ("GET", "/admin/overview"),
        ("GET", "/admin/users"),
        ("GET", "/access-tokens"),
        ("POST", "/access-tokens"),
        ("POST", "/auth/sign-out"),
        ("PUT", "/auth/me/locale"),
        ("GET", "/me/credentials"),
        ("POST", "/calendar-feed"),
        ("GET", "/integrations"),
        ("GET", "/podcast-sync"),
    ] {
        let r = t.bearer(m, path, &write, Some(json!({}))).await;
        assert_eq!(r.status, 403, "{m} {path}: {}", r.body);
        assert_eq!(r.body["code"], "token_not_allowed", "{m} {path}");
    }

    // not a session: server functions and pages do not take it
    let auth = format!("Bearer {write}");
    let path = <web::api::CurrentUser as leptos::server_fn::ServerFn>::PATH;
    let form = [
        ("content-type", "application/x-www-form-urlencoded"),
        ("accept", "application/json"),
    ];
    let by_cookie = t
        .send(
            "POST",
            path,
            &[form[0], form[1], ("cookie", robin.as_str())],
            None,
        )
        .await;
    assert!(
        String::from_utf8_lossy(&by_cookie.raw).contains("robin"),
        "the session's answer names robin: {} {}",
        by_cookie.status,
        String::from_utf8_lossy(&by_cookie.raw)
    );
    let by_token = t
        .send(
            "POST",
            path,
            &[form[0], form[1], ("authorization", auth.as_str())],
            None,
        )
        .await;
    assert!(
        !String::from_utf8_lossy(&by_token.raw).contains("robin"),
        "{} {}",
        by_token.status,
        String::from_utf8_lossy(&by_token.raw)
    );

    // revoked, expired, unknown: one answer
    let r = t
        .cookie("DELETE", &format!("/access-tokens/{read_id}"), &robin, None)
        .await;
    assert_eq!(r.status, 204, "{}", r.body);
    let revoked = t.bearer("GET", "/lists", &read, None).await;
    sqlx::query("UPDATE access_tokens SET expires_at = now() - interval '1 minute' WHERE id = $1")
        .bind(uuid::Uuid::parse_str(&write_id).unwrap())
        .execute(&t.srv.pool)
        .await
        .unwrap();
    let expired = t.bearer("GET", "/lists", &write, None).await;
    let unknown = t
        .bearer(
            "GET",
            "/lists",
            "pat_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            None,
        )
        .await;
    for r in [&revoked, &expired, &unknown] {
        assert_eq!(r.status, 401, "{}", r.body);
        assert_eq!(r.raw, unknown.raw, "no difference in the answer");
    }
    // another person cannot revoke robin's token
    let (_, other) = t.token(&robin, "Kept", false).await;
    let r = t
        .cookie("DELETE", &format!("/access-tokens/{other}"), &sam, None)
        .await;
    assert_eq!(r.status, 404, "{}", r.body);

    let audit: Vec<(String,)> = sqlx::query_as(
        "SELECT action FROM admin_audit WHERE action LIKE 'token.%' ORDER BY at, id",
    )
    .fetch_all(&t.srv.pool)
    .await
    .unwrap();
    let audit: Vec<&str> = audit.iter().map(|(a,)| a.as_str()).collect();
    assert_eq!(
        audit,
        vec![
            "token.created",
            "token.created",
            "token.revoked",
            "token.created"
        ]
    );
    let detail: (Value,) = sqlx::query_as(
        "SELECT detail FROM admin_audit WHERE action = 'token.created' ORDER BY at, id LIMIT 1",
    )
    .fetch_one(&t.srv.pool)
    .await
    .unwrap();
    assert!(
        !detail.0.to_string().contains(&read[4..]),
        "no value in the audit row"
    );
}

#[tokio::test]
async fn a_disabled_persons_token_stops_and_each_token_is_rate_limited() {
    let Some(t) = T::new().await else {
        return;
    };
    let robin = t.sign_up("robin").await;
    let (token, _) = t.token(&robin, "Busy", false).await;
    let mut limited = None;
    for i in 0..=api::access_tokens::RATE_PER_MINUTE {
        let r = t.bearer("GET", "/kinds", &token, None).await;
        if r.status == 429 {
            limited = Some((i, r));
            break;
        }
        assert_eq!(r.status, 200, "{}", r.body);
    }
    let (i, r) = limited.expect("the limit answers 429");
    // the minute may roll over once while the calls run
    assert!(i >= api::access_tokens::RATE_PER_MINUTE / 2, "{i}");
    assert!(r.headers.contains_key("retry-after"));
    // another token of the same person has its own count
    let (other, _) = t.token(&robin, "Quiet", false).await;
    assert_eq!(t.bearer("GET", "/kinds", &other, None).await.status, 200);

    // disabled: the token answers as an unknown one
    let id = t.user("robin").await;
    sqlx::query("INSERT INTO user_disabled (user_id, disabled_at) VALUES ($1, now())")
        .bind(id)
        .execute(&t.srv.pool)
        .await
        .unwrap();
    let r = t.bearer("GET", "/lists", &other, None).await;
    assert_eq!(r.status, 401, "{}", r.body);
    // deleted with the account
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(id)
        .execute(&t.srv.pool)
        .await
        .ok();
}

#[tokio::test]
async fn a_token_cannot_write_in_maintenance_mode() {
    let Some(t) = T::new().await else {
        return;
    };
    let robin = t.sign_up("robin").await;
    let (token, _) = t.token(&robin, "Script", true).await;
    t.srv.maintenance_flag().set(Some(jobs::Maintenance {
        since: chrono::Utc::now(),
        by: "cli".into(),
        note: None,
    }));
    let r = t
        .bearer("POST", "/lists", &token, Some(json!({"name": "Later"})))
        .await;
    assert_eq!(r.status, 503, "{}", r.body);
    assert_eq!(r.body["code"], "maintenance");
    assert_eq!(t.bearer("GET", "/lists", &token, None).await.status, 200);
}
