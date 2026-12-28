//! The podcast sync over HTTP (#37, DEC-939, DEC-965..968): AntennaPod's calls in the shape
//! of the gpodder.net API documentation (recorded by hand, synthetic), a Podcast Index
//! stand-in on 127.0.0.1 (wiremock, answers shaped like its API docs), the card's REST
//! routes, the throttle and the rate limit, and maintenance mode.

// One scenario per test on purpose: the steps share a server and a stand-in.
#![allow(clippy::too_many_lines)]

use base64::Engine as _;
use serde_json::{Value, json};
use server::{Overrides, Server};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::support;

const FEED: &str = "https://feeds.example.org/night-signals.xml";

fn repo(p: &str) -> String {
    format!("{}/../../../../{p}", env!("CARGO_MANIFEST_DIR"))
}

struct T {
    srv: Server,
    app: axum::Router,
    _pi: MockServer,
}

struct Resp {
    status: u16,
    body: Value,
    headers: axum::http::HeaderMap,
}

fn basic(user: &str, pass: &str) -> String {
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"))
    )
}

impl T {
    async fn new() -> Option<Self> {
        let db = store_pg::testing::fresh_db_url().await?;
        let pi = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/podcasts/byfeedurl"))
            .and(query_param("url", FEED))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "true", "query": {"url": FEED}, "description": "Found matching feeds.",
                "feed": {"id": 920_666, "title": "Night Signals", "url": FEED,
                    "author": "Robin Example", "language": "en", "episodeCount": 2}})))
            .mount(&pi)
            .await;
        Mock::given(method("GET"))
            .and(path("/podcasts/byfeedurl"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "true", "feed": [], "description": "No feeds match this url."})))
            .mount(&pi)
            .await;
        Mock::given(method("GET"))
            .and(path("/episodes/byfeedid"))
            .and(query_param("id", "920666"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "status": "true", "count": 2, "items": [
                    {"id": 2, "title": "Static", "guid": "ns-2", "datePublished": 1_794_117_600,
                     "enclosureUrl": "https://media.example.org/ns/2.mp3", "duration": 1800,
                     "episode": null, "season": 0, "feedId": 920_666},
                    {"id": 1, "title": "The first signal", "guid": "ns-1",
                     "datePublished": 1_793_512_800,
                     "enclosureUrl": "https://media.example.org/ns/1.mp3", "duration": 1800,
                     "episode": null, "season": 0, "feedId": 920_666}]})))
            .mount(&pi)
            .await;
        let toml = format!(
            "[database]\nurl = \"{db}\"\n[secrets]\nephemeral = true\n[storage]\nbackend = \"memory\"\n[search]\nbackend = \"postgres\"\n\
             [auth]\nsignup = \"open\"\nsecure_cookies = false\n[brand]\ndir = \"{}\"\n\
             [connectors.podcastindex]\nbase_url = \"{}\"\napi_key = \"key:secret\"\n",
            repo("config/brand/default"),
            pi.uri()
        );
        let cfg = config::AppConfig::from_sources(&toml, Vec::new()).unwrap();
        let srv = Server::build(cfg, config::ServerRole::All, Overrides::default())
            .await
            .unwrap();
        let options = leptos::prelude::LeptosOptions::builder()
            .output_name("app")
            .build();
        let app = srv.app_router(&options);
        Some(Self { srv, app, _pi: pi })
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
            headers,
        }
    }

    async fn rest(&self, m: &str, uri: &str, cookie: &str, body: Option<Value>) -> Resp {
        self.send(m, &format!("/api/v1{uri}"), &[("cookie", cookie)], body)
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

    async fn user(&self, name: &str) -> domain::ids::UserId {
        self.srv
            .app
            .user_by_username(name)
            .await
            .unwrap()
            .unwrap()
            .id
    }

    fn sync(&self) -> &integrations::gpodder::Gpodder {
        &self.srv.api.podcast_sync.as_ref().unwrap().sync
    }
}

#[tokio::test]
async fn antennapod_syncs_subscriptions_and_plays_through_a_device_password() {
    let Some(t) = T::new().await else {
        return;
    };
    let robin = t.sign_up("robin").await;
    let sam = t.sign_up("sam").await;
    // the card: what to enter, and a device password shown once
    let r = t
        .rest(
            "POST",
            "/podcast-sync/passwords",
            &robin,
            Some(json!({"name": "Pixel"})),
        )
        .await;
    assert_eq!(r.status, 201, "{}", r.body);
    let key = r.body["key"].as_str().unwrap().to_string();
    assert_eq!(key.len(), 23, "five groups of letters and digits: {key}");
    assert_eq!(r.body["username"], "robin");
    assert!(r.body["server"].as_str().unwrap().starts_with("http"));
    let id = r.body["password"]["id"].as_str().unwrap().to_string();
    let audit: Vec<(String,)> = sqlx::query_as(
        "SELECT action FROM admin_audit WHERE action LIKE 'gpodder.%' ORDER BY at, id",
    )
    .fetch_all(&t.srv.pool)
    .await
    .unwrap();
    assert_eq!(audit, vec![("gpodder.password_created".to_string(),)]);
    let card = t.rest("GET", "/podcast-sync", &robin, None).await;
    assert_eq!(card.status, 200);
    assert_eq!(card.body["passwords"][0]["name"], "Pixel");
    assert!(card.body["passwords"][0].get("key").is_none());

    // AntennaPod: login with HTTP Basic sets the session cookie
    let auth = basic("robin", &key);
    let r = t
        .send(
            "POST",
            "/api/2/auth/robin/login.json",
            &[("authorization", &auth)],
            None,
        )
        .await;
    assert_eq!(r.status, 200);
    let set = r.headers["set-cookie"].to_str().unwrap().to_string();
    assert!(set.starts_with("sessionid="), "{set}");
    assert!(
        set.contains("Path=/api/2") && set.contains("HttpOnly"),
        "{set}"
    );
    let session = set.split(';').next().unwrap().to_string();
    // the account password never works, nor another user's name
    for (who, pass) in [("robin", "correct horse battery"), ("sam", key.as_str())] {
        let r = t
            .send(
                "GET",
                "/api/2/devices/robin.json",
                &[("authorization", &basic(who, pass))],
                None,
            )
            .await;
        assert_eq!(r.status, 401, "{who}");
        assert!(
            r.headers["www-authenticate"]
                .to_str()
                .unwrap()
                .starts_with("Basic")
        );
    }
    // the cookie of robin on sam's path is a bad request (the docs)
    let r = t
        .send(
            "GET",
            "/api/2/devices/sam.json",
            &[("cookie", &session)],
            None,
        )
        .await;
    assert_eq!(r.status, 400);

    // the device AntennaPod registers
    let r = t
        .send(
            "POST",
            "/api/2/devices/robin/antennapod-pixel.json",
            &[("cookie", &session)],
            Some(json!({"caption": "AntennaPod on Pixel", "type": "mobile"})),
        )
        .await;
    assert_eq!(r.status, 200);
    let r = t
        .send(
            "GET",
            "/api/2/devices/robin.json",
            &[("cookie", &session)],
            None,
        )
        .await;
    assert_eq!(
        r.body,
        json!([{"id": "antennapod-pixel", "caption": "AntennaPod on Pixel",
            "type": "mobile", "subscriptions": 0}])
    );

    // subscriptions: one known to Podcast Index, one not
    let r = t
        .send(
            "POST",
            "/api/2/subscriptions/robin/antennapod-pixel.json",
            &[("authorization", &auth)],
            Some(json!({"add": [FEED, "https://feeds.example.org/unknown.xml "], "remove": []})),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let ts = r.body["timestamp"].as_i64().unwrap();
    assert_eq!(
        r.body["update_urls"],
        json!([[
            "https://feeds.example.org/unknown.xml ",
            "https://feeds.example.org/unknown.xml"
        ]])
    );
    let r = t
        .send(
            "GET",
            "/api/2/subscriptions/robin/tablet.json?since=0",
            &[("authorization", &auth)],
            None,
        )
        .await;
    assert_eq!(r.body["add"].as_array().unwrap().len(), 2);
    assert_eq!(r.body["remove"], json!([]));
    assert!(r.body["timestamp"].as_i64().unwrap() >= ts);

    // plays: half an episode, then one to its end (AntennaPod's upload shape)
    let r = t
        .send(
            "POST",
            "/api/2/episodes/robin.json",
            &[("authorization", &auth)],
            Some(json!([
                {"podcast": FEED, "episode": "https://media.example.org/ns/1.mp3",
                 "guid": "ns-1", "device": "antennapod-pixel", "action": "play",
                 "timestamp": "2026-12-27T20:00:00", "started": 0, "position": 900, "total": 1800},
                {"podcast": FEED, "episode": "https://media.example.org/ns/2.mp3",
                 "guid": "ns-2", "device": "antennapod-pixel", "action": "play",
                 "timestamp": "2026-12-27T21:00:00", "started": 0, "position": 1790, "total": 1800}
            ])),
        )
        .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["update_urls"], json!([]));
    let robin_id = t.user("robin").await;
    t.sync().process(robin_id).await.unwrap();

    let card = t.rest("GET", "/podcast-sync", &robin, None).await;
    assert_eq!(card.body["subscribed"], 2);
    assert_eq!(card.body["linked"], 1);
    assert_eq!(card.body["logged"], 1);
    assert_eq!(
        card.body["waiting_feeds"],
        json!(["https://feeds.example.org/unknown.xml"])
    );
    // the podcast is in the library, in progress, with episode 2 (oldest = 1) logged
    let item = sqlx::query_scalar::<_, uuid::Uuid>(
        "SELECT item_id FROM podcast_feeds WHERE feed_url = $1",
    )
    .bind(FEED)
    .fetch_one(&t.srv.pool)
    .await
    .unwrap();
    let progress = t
        .rest("GET", &format!("/items/{item}/progress"), &robin, None)
        .await;
    assert_eq!(progress.status, 200, "{}", progress.body);
    let events = progress.body.as_array().unwrap();
    assert_eq!(events.len(), 1, "{}", progress.body);
    assert_eq!(events[0]["progress"]["season"], 1);
    assert_eq!(events[0]["progress"]["episode"], 2);

    // a second device gets the plays back; aggregated keeps the latest per episode
    let r = t
        .send(
            "GET",
            "/api/2/episodes/robin.json?since=0&aggregated=true",
            &[("authorization", &auth)],
            None,
        )
        .await;
    let actions = r.body["actions"].as_array().unwrap();
    assert_eq!(actions.len(), 2);
    assert!(
        actions
            .iter()
            .any(|a| a["position"] == 1790 && a["timestamp"] == "2026-12-27T21:00:00")
    );
    // privacy: sam's sync sees nothing of robin's
    let r = t
        .rest(
            "POST",
            "/podcast-sync/passwords",
            &sam,
            Some(json!({"name": "Phone"})),
        )
        .await;
    let sams = basic("sam", r.body["key"].as_str().unwrap());
    let r = t
        .send(
            "GET",
            "/api/2/episodes/sam.json?since=0",
            &[("authorization", &sams)],
            None,
        )
        .await;
    assert_eq!(r.body["actions"], json!([]));
    let r = t
        .rest(
            "DELETE",
            &format!("/podcast-sync/passwords/{id}"),
            &sam,
            None,
        )
        .await;
    assert_eq!(r.status, 404);

    // revoking signs AntennaPod out, cookie and Basic alike
    let r = t
        .rest(
            "DELETE",
            &format!("/podcast-sync/passwords/{id}"),
            &robin,
            None,
        )
        .await;
    assert_eq!(r.status, 204);
    for h in [
        ("cookie", session.as_str()),
        ("authorization", auth.as_str()),
    ] {
        let r = t.send("GET", "/api/2/devices/robin.json", &[h], None).await;
        assert_eq!(r.status, 401);
    }
    let audit: Vec<(String,)> =
        sqlx::query_as("SELECT action FROM admin_audit WHERE action = 'gpodder.password_revoked'")
            .fetch_all(&t.srv.pool)
            .await
            .unwrap();
    assert_eq!(audit.len(), 1);
}

#[tokio::test]
async fn wrong_passwords_are_throttled_and_calls_are_rate_limited() {
    let Some(t) = T::new().await else {
        return;
    };
    let robin = t.sign_up("robin").await;
    let r = t
        .rest("POST", "/podcast-sync/passwords", &robin, Some(json!({})))
        .await;
    let auth = basic("robin", r.body["key"].as_str().unwrap());
    // guesses: after the free ones the pair waits (SEC-5)
    let mut statuses = Vec::new();
    for _ in 0..6 {
        let r = t
            .send(
                "GET",
                "/api/2/devices/robin.json",
                &[("authorization", &basic("robin", "guess-guess-guess"))],
                None,
            )
            .await;
        statuses.push(r.status);
    }
    assert!(statuses.contains(&429), "{statuses:?}");
    assert!(statuses[..3].iter().all(|s| *s == 401), "{statuses:?}");
    // a person has 120 calls a minute
    let mut last = 0;
    for _ in 0..=api::gpodder::RATE_PER_MINUTE {
        let r = t
            .send(
                "GET",
                "/api/2/devices/robin.json",
                &[("authorization", &auth)],
                None,
            )
            .await;
        last = r.status;
        if last == 429 {
            assert!(r.headers.contains_key("retry-after"));
            break;
        }
    }
    assert_eq!(last, 429);
}

#[tokio::test]
async fn maintenance_mode_refuses_uploads_and_keeps_login_and_reads() {
    let Some(t) = T::new().await else {
        return;
    };
    let robin = t.sign_up("robin").await;
    let r = t
        .rest("POST", "/podcast-sync/passwords", &robin, Some(json!({})))
        .await;
    let auth = basic("robin", r.body["key"].as_str().unwrap());
    t.srv.maintenance_flag().set(Some(jobs::Maintenance {
        since: chrono::Utc::now(),
        by: "cli".into(),
        note: None,
    }));
    let h = [("authorization", auth.as_str())];
    let r = t
        .send("POST", "/api/2/auth/robin/login.json", &h, None)
        .await;
    assert_eq!(r.status, 200);
    let r = t
        .send(
            "POST",
            "/api/2/episodes/robin.json",
            &h,
            Some(
                json!([{"podcast": FEED, "episode": "https://media.example.org/ns/1.mp3",
                "action": "download"}]),
            ),
        )
        .await;
    assert_eq!(r.status, 503);
    assert!(r.headers.contains_key("retry-after"));
    let r = t
        .send(
            "POST",
            "/api/2/subscriptions/robin/pixel.json",
            &h,
            Some(json!({"add": [FEED]})),
        )
        .await;
    assert_eq!(r.status, 503);
    let r = t
        .send("GET", "/api/2/episodes/robin.json?since=0", &h, None)
        .await;
    assert_eq!(r.status, 200);
    t.srv.maintenance_flag().set(None);
}
