//! Package H over HTTP (#29, #30, #39; DEC-959..): numbered lists with each reader's
//! progress, the checklist, saved copies compared with their original, list files, a film
//! series from TMDB, Coming up on Home and its page, the calendar feed without a session,
//! the release notices of the day (one per show and day, twice safe), and suggestions that
//! a job fetches with ids only.
#![allow(clippy::too_many_lines)]

use std::sync::Arc;

use app::NewCatalogItem;
use domain::catalog::ExternalId;
use domain::kind::KindId;
use domain::user::Actor;
use serde_json::{Value, json};
use server::{Overrides, Server};

use crate::support;

fn repo(p: &str) -> String {
    format!("{}/../../../../{p}", env!("CARGO_MANIFEST_DIR"))
}

/// The body of a connector fixture.
fn fixture(name: &str) -> Vec<u8> {
    let text = std::fs::read_to_string(repo(&format!(
        "src/rust/crates/connectors/fixtures/tmdb/{name}"
    )))
    .unwrap();
    let f: Value = serde_json::from_str(&text).unwrap();
    serde_json::to_vec(&f["body"]).unwrap()
}

async fn server() -> Option<(Server, axum::Router, Arc<testkit::fakes::ReplayHttp>)> {
    let db = store_pg::testing::fresh_db_url().await?;
    let toml = format!(
        "[database]\nurl = \"{db}\"\n[secrets]\nephemeral = true\n[storage]\nbackend = \"memory\"\n[search]\nbackend = \"postgres\"\n\
         [auth]\nsignup = \"open\"\nsecure_cookies = false\n[brand]\ndir = \"{}\"\n",
        repo("config/brand/default")
    );
    let cfg = config::AppConfig::from_sources(&toml, Vec::new()).unwrap();
    let http = Arc::new(testkit::fakes::ReplayHttp::default());
    let mut registry = catalog_core::Registry::default();
    registry.register(Arc::new(connectors::tmdb::Tmdb::new(Some("test".into()))));
    let srv = Server::build(
        cfg,
        config::ServerRole::All,
        Overrides {
            registry: Some(registry),
            http: Some(http.clone()),
            search: None,
        },
    )
    .await
    .unwrap();
    let options = leptos::prelude::LeptosOptions::builder()
        .output_name("app")
        .build();
    let app = srv.app_router(&options);
    Some((srv, app, http))
}

struct Resp {
    status: u16,
    body: Value,
    text: String,
    headers: axum::http::HeaderMap,
}

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    body: Option<Value>,
) -> Resp {
    let mut req = axum::http::Request::builder()
        .method(method)
        .uri(uri)
        .header("accept-language", "en");
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    if let Some(c) = cookie {
        req = req.header("cookie", c);
    }
    let body = body.map_or_else(String::new, |b| b.to_string());
    let resp = support::send(app, req.body(axum::body::Body::from(body)).unwrap()).await;
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let bytes = resp.into_body();
    Resp {
        status,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        text: String::from_utf8_lossy(&bytes).into_owned(),
        headers,
    }
}

async fn sign_up(srv: &Server, app: &axum::Router, name: &str) -> (String, Actor) {
    let body = json!({"username": name, "display_name": name, "password": "correct horse battery"});
    let req = axum::http::Request::builder()
        .method("POST")
        .uri("/api/v1/auth/sign-up")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();
    let resp = support::send(app, req).await;
    let cookie = resp
        .headers()
        .get("set-cookie")
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_string())
        .expect("sign-up");
    let user = srv
        .app
        .repos
        .users
        .by_username(name)
        .await
        .unwrap()
        .unwrap();
    (
        cookie,
        Actor {
            user_id: user.id,
            role: user.role,
        },
    )
}

async fn item(srv: &Server, kind: &str, title: &str, ext: &str, attributes: Value) -> String {
    srv.app
        .upsert_catalog_item(NewCatalogItem {
            kind: KindId::new(kind).unwrap(),
            title: title.into(),
            original_title: None,
            year: Some(2001),
            description: None,
            external_ids: vec![ExternalId::new("tmdb", ext)],
            attributes,
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap()
        .id
        .0
        .to_string()
}

fn day(offset: i64) -> String {
    (chrono::Utc::now().date_naive() + chrono::Duration::days(offset))
        .format("%Y-%m-%d")
        .to_string()
}

#[tokio::test]
async fn numbered_lists_checklists_copies_and_files() {
    let Some((srv, app, _)) = server().await else {
        return;
    };
    let (robin, robin_a) = sign_up(&srv, &app, "robin").await;
    let (sam, _) = sign_up(&srv, &app, "sam").await;
    let one = item(&srv, "movie", "Part One", "901", json!({})).await;
    let two = item(&srv, "movie", "Part Two", "902", json!({})).await;
    let extra = item(&srv, "movie", "Extra", "903", json!({})).await;
    let list = call(
        &app,
        "POST",
        "/api/v1/lists",
        Some(&robin),
        Some(json!({"name": "Saga"})),
    )
    .await;
    let id = list.body["id"].as_str().unwrap().to_string();
    for i in [&one, &extra, &two] {
        let r = call(
            &app,
            "POST",
            &format!("/api/v1/lists/{id}/items"),
            Some(&robin),
            Some(json!({"item_id": i})),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.text);
    }
    let r = call(
        &app,
        "PATCH",
        &format!("/api/v1/lists/{id}"),
        Some(&robin),
        Some(json!({"numbered": true})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = call(
        &app,
        "PUT",
        &format!("/api/v1/lists/{id}/items/{extra}/optional"),
        Some(&robin),
        Some(json!({"optional": true})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    srv.app
        .set_status(
            robin_a,
            domain::ids::ItemId(uuid::Uuid::parse_str(&one).unwrap()),
            domain::kind::Status::completed(),
            None,
        )
        .await
        .unwrap();
    let page = call(
        &app,
        "GET",
        &format!("/api/v1/lists/{id}"),
        Some(&robin),
        None,
    )
    .await;
    assert_eq!(page.body["numbered"], true);
    assert_eq!(page.body["progress"]["done"], 1);
    assert_eq!(page.body["progress"]["total"], 2);
    assert_eq!(page.body["progress"]["next"]["title"], "Part Two");
    assert_eq!(page.body["items"][1]["optional"], true);
    assert_eq!(page.body["items"][0]["done"], true);

    // others: private until shared; then the checklist and a copy
    assert_eq!(
        call(
            &app,
            "POST",
            &format!("/api/v1/lists/{id}/copy"),
            Some(&sam),
            None
        )
        .await
        .status,
        403
    );
    call(
        &app,
        "PUT",
        &format!("/api/v1/lists/{id}/visibility"),
        Some(&robin),
        Some(json!({"visibility": "instance"})),
    )
    .await;
    let r = call(
        &app,
        "POST",
        &format!("/api/v1/lists/{id}/library"),
        Some(&sam),
        Some(json!({"item_ids": [one]})),
    )
    .await;
    assert_eq!(
        (r.body["added"].as_u64(), r.body["already"].as_u64()),
        (Some(1), Some(0)),
        "{}",
        r.text
    );
    let r = call(
        &app,
        "POST",
        &format!("/api/v1/lists/{id}/library"),
        Some(&sam),
        Some(json!({"item_ids": ["not-an-id"]})),
    )
    .await;
    assert_eq!(r.status, 400, "{}", r.text);
    let r = call(
        &app,
        "POST",
        &format!("/api/v1/lists/{id}/library"),
        Some(&sam),
        None,
    )
    .await;
    assert_eq!(r.body["added"], 2, "no body: every item ({})", r.text);
    let copy = call(
        &app,
        "POST",
        &format!("/api/v1/lists/{id}/copy"),
        Some(&sam),
        None,
    )
    .await;
    assert_eq!(copy.status, 200, "{}", copy.text);
    let copy_id = copy.body["id"].as_str().unwrap().to_string();
    let page = call(
        &app,
        "GET",
        &format!("/api/v1/lists/{copy_id}"),
        Some(&sam),
        None,
    )
    .await;
    assert_eq!(page.body["origin"], "list");
    assert_eq!(page.body["compare"]["added"], json!([]));
    // the original drops Part Two; the copy is offered the removal
    call(
        &app,
        "DELETE",
        &format!("/api/v1/lists/{id}/items/{two}"),
        Some(&robin),
        None,
    )
    .await;
    let page = call(
        &app,
        "GET",
        &format!("/api/v1/lists/{copy_id}"),
        Some(&sam),
        None,
    )
    .await;
    assert_eq!(page.body["compare"]["removed"][0]["title"], "Part Two");
    assert_eq!(page.body["compare"]["original_name"], "Saga");
    let r = call(
        &app,
        "POST",
        &format!("/api/v1/lists/{copy_id}/take"),
        Some(&sam),
        Some(json!({"remove": [two]})),
    )
    .await;
    assert_eq!(
        (r.body["added"].as_u64(), r.body["removed"].as_u64()),
        (Some(0), Some(1)),
        "{}",
        r.text
    );

    // the list file goes out and comes back; an unknown row stays unresolved
    let file = call(
        &app,
        "GET",
        &format!("/api/v1/lists/{id}/export"),
        Some(&sam),
        None,
    )
    .await;
    assert_eq!(file.status, 200);
    assert!(
        file.headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains("list-Saga.json")
    );
    assert_eq!(file.body["format"], "list-export");
    assert_eq!(file.body["items"][0]["ids"], json!(["tmdb:901"]));
    let mut body = file.body.clone();
    body["items"].as_array_mut().unwrap().push(json!({
        "ids": ["somewhere:1"], "kind": "movie", "title": "Lost Film", "year": 1950, "rating": 5
    }));
    body["hub"] = json!({"id": "x"});
    let imported = call(
        &app,
        "POST",
        "/api/v1/lists/import",
        Some(&sam),
        Some(body.clone()),
    )
    .await;
    assert_eq!(imported.status, 200, "{}", imported.text);
    let iid = imported.body["id"].as_str().unwrap().to_string();
    let page = call(
        &app,
        "GET",
        &format!("/api/v1/lists/{iid}"),
        Some(&sam),
        None,
    )
    .await;
    assert_eq!(page.body["origin"], "file");
    assert_eq!(page.body["items"].as_array().unwrap().len(), 2);
    assert_eq!(page.body["unresolved"][0]["title"], "Lost Film");
    let r = call(
        &app,
        "DELETE",
        &format!("/api/v1/lists/{iid}/unresolved/0"),
        Some(&sam),
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    body["version"] = json!(2);
    let r = call(&app, "POST", "/api/v1/lists/import", Some(&sam), Some(body)).await;
    assert_eq!(r.status, 422, "{}", r.text);
    assert!(r.text.contains("newer version"), "{}", r.text);
}

#[tokio::test]
async fn a_film_series_becomes_a_numbered_list_in_release_order() {
    let Some((srv, app, http)) = server().await else {
        return;
    };
    let (robin, _) = sign_up(&srv, &app, "robin").await;
    http.record(
        "GET",
        "https://api.themoviedb.org/3/collection/10?language=en",
        200,
        fixture("collection-10.json"),
    );
    let star = item(
        &srv,
        "movie",
        "Star Wars",
        "11",
        json!({"collection": {"id": "10", "name": "Star Wars Collection"}}),
    )
    .await;
    let lone = item(&srv, "movie", "Lone", "77", json!({})).await;
    let r = call(
        &app,
        "POST",
        &format!("/api/v1/items/{lone}/series-list"),
        Some(&robin),
        None,
    )
    .await;
    assert_eq!(r.status, 422, "{}", r.text);
    let r = call(
        &app,
        "POST",
        &format!("/api/v1/items/{star}/series-list"),
        Some(&robin),
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let id = r.body["id"].as_str().unwrap().to_string();
    let page = call(
        &app,
        "GET",
        &format!("/api/v1/lists/{id}"),
        Some(&robin),
        None,
    )
    .await;
    assert_eq!(page.body["name"], "Star Wars Collection");
    assert_eq!(page.body["numbered"], true);
    assert_eq!(page.body["origin"], "tmdb_collection");
    let titles: Vec<&str> = page.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["item"]["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        vec![
            "Star Wars",
            "The Empire Strikes Back",
            "Star Wars: Untitled"
        ]
    );
    assert_eq!(page.body["items"][2]["unreleased"], true, "no date yet");
    assert_eq!(
        page.body["items"][0]["item"]["id"], star,
        "the stored movie is reused"
    );
    // a second click opens the same list (one request to the source)
    let again = call(
        &app,
        "POST",
        &format!("/api/v1/items/{star}/series-list"),
        Some(&robin),
        None,
    )
    .await;
    assert_eq!(again.body["id"], id);
    let asked = http
        .requests()
        .iter()
        .filter(|r| r.url.contains("/collection/"))
        .count();
    assert_eq!(asked, 1);
    // the parts are tracked through the list: those not out (or without a date) are
    // refreshed (review H-3); the one of 1980 is not
    let parts = srv
        .app
        .repos
        .plan
        .dates_to_refresh(chrono::Utc::now().date_naive(), chrono::Utc::now(), 50)
        .await
        .unwrap();
    assert_eq!(parts.len(), 2, "{parts:?}");
}

#[tokio::test]
async fn coming_up_the_calendar_feed_and_the_notices_of_the_day() {
    let Some((srv, app, _)) = server().await else {
        return;
    };
    let (robin, robin_a) = sign_up(&srv, &app, "robin").await;
    let (sam, sam_a) = sign_up(&srv, &app, "sam").await;
    let show = item(
        &srv,
        "show",
        "Severance",
        "95396",
        json!({"seasons": [{"number": 2, "episode_count": 10}]}),
    )
    .await;
    let show_id = domain::ids::ItemId(uuid::Uuid::parse_str(&show).unwrap());
    let today = chrono::Utc::now().date_naive();
    srv.app
        .store_episodes(
            show_id,
            &[app::SeasonFetch {
                key: app::SeasonKey {
                    number: 2,
                    episode_count: 10,
                    air_date: None,
                },
                connector: "tmdb".into(),
                languages: vec![],
                wanted: None,
                names: std::collections::BTreeMap::new(),
                episodes: (1..=8)
                    .map(|n| domain::catalog::CatalogEpisode::new(2, n, Some(today), None))
                    .chain([domain::catalog::CatalogEpisode::new(
                        2,
                        9,
                        Some(today + chrono::Duration::days(3)),
                        None,
                    )])
                    .collect(),
            }],
        )
        .await
        .unwrap();
    let movie = item(
        &srv,
        "movie",
        "Dune Three",
        "693134",
        json!({"release_date": day(20)}),
    )
    .await;
    srv.app
        .add_to_library(robin_a, show_id, None)
        .await
        .unwrap();
    srv.app
        .add_to_library(
            robin_a,
            domain::ids::ItemId(uuid::Uuid::parse_str(&movie).unwrap()),
            None,
        )
        .await
        .unwrap();
    srv.app
        .set_status(sam_a, show_id, domain::kind::Status::new("dropped"), None)
        .await
        .unwrap();

    let home = call(&app, "GET", "/api/v1/home", Some(&robin), None).await;
    let rows = home.body["coming_up"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0]["count"], 8, "eight episodes of one day are one row");
    assert_eq!(rows[0]["last_episode"], 8);
    assert_eq!(rows[1]["episode"], 9);
    let page = call(&app, "GET", "/api/v1/upcoming", Some(&robin), None).await;
    assert_eq!(page.body["rows"].as_array().unwrap().len(), 3);
    assert_eq!(page.body["rows"][2]["what"], "release");
    assert_eq!(page.body["feed_since"], Value::Null);
    let dropped = call(&app, "GET", "/api/v1/upcoming", Some(&sam), None).await;
    assert_eq!(dropped.body["rows"], json!([]), "Dropped is not tracked");

    // the feed: a secret address, no session, revocable
    let feed = call(&app, "POST", "/api/v1/calendar-feed", Some(&robin), None).await;
    let url = feed.body["url"].as_str().unwrap().to_string();
    let path = url
        .split_once("/api/v1/")
        .map(|(_, p)| format!("/api/v1/{p}"))
        .unwrap();
    assert_eq!(path.rsplit_once('.').map(|(_, x)| x), Some("ics"));
    let ics = call(&app, "GET", &path, None, None).await;
    assert_eq!(ics.status, 200);
    assert!(
        ics.headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/calendar")
    );
    assert!(ics.text.starts_with("BEGIN:VCALENDAR\r\n"), "{}", ics.text);
    assert!(
        ics.text.contains("SUMMARY:Severance S2 E1-8\r\n"),
        "{}",
        ics.text
    );
    assert!(ics.text.contains("SUMMARY:Dune Three\r\n"));
    assert!(
        ics.text
            .contains(&format!("DTSTART;VALUE=DATE:{}", today.format("%Y%m%d")))
    );
    let page = call(&app, "GET", "/api/v1/upcoming", Some(&robin), None).await;
    assert_ne!(page.body["feed_since"], Value::Null);
    let again = call(&app, "POST", "/api/v1/calendar-feed", Some(&robin), None).await;
    assert_ne!(again.body["url"], feed.body["url"]);
    assert_eq!(
        call(&app, "GET", &path, None, None).await.status,
        404,
        "a new address replaces it"
    );
    call(&app, "DELETE", "/api/v1/calendar-feed", Some(&robin), None).await;
    let new_path = again.body["url"]
        .as_str()
        .unwrap()
        .split_once("/api/v1/")
        .map(|(_, p)| format!("/api/v1/{p}"))
        .unwrap();
    assert_eq!(
        call(&app, "GET", &new_path, None, None).await.status,
        404,
        "turned off"
    );

    // kim watches the show too but turned "new episode" off
    let (kim, kim_a) = sign_up(&srv, &app, "kim").await;
    srv.app.add_to_library(kim_a, show_id, None).await.unwrap();
    let page = call(&app, "GET", "/api/v1/upcoming", Some(&kim), None).await;
    assert_eq!(page.body["episode_notices"], true, "on by default");
    let r = call(
        &app,
        "PUT",
        "/api/v1/upcoming/episode-notices",
        Some(&kim),
        Some(json!({"on": false})),
    )
    .await;
    assert_eq!(r.body["on"], false, "{}", r.text);
    // the notices of the day: one per show and day, on by default, twice safe (#32)
    let handler = srv.worker().handler(app::NOTICES_JOB).unwrap();
    let job = jobs::Job {
        id: uuid::Uuid::now_v7(),
        lane: app::ports::Lane::BackgroundRefresh,
        kind: app::NOTICES_JOB.into(),
        payload: json!({}),
        dedupe_key: None,
        attempts: 1,
        max_attempts: 5,
    };
    handler.run(&job).await.unwrap();
    let (a, b) = tokio::join!(handler.run(&job), handler.run(&job));
    a.unwrap();
    b.unwrap();
    let inbox = call(
        &app,
        "GET",
        "/api/v1/notifications/inbox",
        Some(&robin),
        None,
    )
    .await;
    let titles: Vec<&str> = inbox
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["title"].as_str().unwrap())
        .filter(|t| t.contains("Severance"))
        .collect();
    assert_eq!(titles, vec!["8 new episodes of Severance"]);
    let inbox = call(&app, "GET", "/api/v1/notifications/inbox", Some(&sam), None).await;
    assert!(
        !inbox.text.contains("Severance"),
        "dropped: no notice ({})",
        inbox.text
    );
    let inbox = call(&app, "GET", "/api/v1/notifications/inbox", Some(&kim), None).await;
    assert!(
        !inbox.text.contains("Severance"),
        "turned off ({})",
        inbox.text
    );
    let r = call(
        &app,
        "PUT",
        "/api/v1/upcoming/episode-notices",
        Some(&kim),
        Some(json!({"on": true})),
    )
    .await;
    assert_eq!(r.body["on"], true);
}

#[tokio::test]
async fn suggestions_are_fetched_by_the_job_and_kept_per_person() {
    let Some((srv, app, http)) = server().await else {
        return;
    };
    let (robin, robin_a) = sign_up(&srv, &app, "robin").await;
    http.record(
        "GET",
        "https://api.themoviedb.org/3/movie/11/recommendations?language=en&page=1",
        200,
        fixture("movie-11-recommendations.json"),
    );
    let star = item(&srv, "movie", "Star Wars", "11", json!({})).await;
    let star_id = domain::ids::ItemId(uuid::Uuid::parse_str(&star).unwrap());
    // the second recommendation is in the library through another source (review X-5)
    let raiders = srv
        .app
        .upsert_catalog_item(NewCatalogItem {
            kind: KindId::new("movie").unwrap(),
            title: "Raiders of the Lost Ark".into(),
            original_title: None,
            year: Some(1981),
            description: None,
            external_ids: vec![ExternalId::new("other", "r")],
            attributes: json!({}),
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap();
    srv.app
        .add_to_library(robin_a, raiders.id, None)
        .await
        .unwrap();
    let page = call(&app, "GET", "/api/v1/for-you", Some(&robin), None).await;
    assert_eq!(page.body["because"], json!([]));
    assert!(
        http.requests().is_empty(),
        "nothing is asked while the page loads"
    );

    srv.app
        .rate(
            robin_a,
            star_id,
            Some(domain::library::Rating::new(90).unwrap()),
            None,
        )
        .await
        .unwrap();
    let handler = srv.worker().handler(app::SUGGEST_JOB).unwrap();
    let job = jobs::Job {
        id: uuid::Uuid::now_v7(),
        lane: app::ports::Lane::BackgroundRefresh,
        kind: app::SUGGEST_JOB.into(),
        payload: json!({"user_id": robin_a.user_id}),
        dedupe_key: None,
        attempts: 1,
        max_attempts: 5,
    };
    handler.run(&job).await.unwrap();
    let (a, b) = tokio::join!(handler.run(&job), handler.run(&job));
    a.unwrap();
    b.unwrap();
    let page = call(&app, "GET", "/api/v1/for-you", Some(&robin), None).await;
    let because = page.body["because"].as_array().unwrap();
    assert_eq!(because.len(), 1, "{because:?}");
    assert_eq!(because[0]["item"]["title"], "The Empire Strikes Back");
    assert_eq!(because[0]["seed_title"], "Star Wars");
    assert_eq!(because[0]["seed_rating"], 9);
    let sent = http.requests();
    assert!(
        sent.iter()
            .all(|r| !r.url.contains("rating") && r.url.contains("/movie/11/"))
    );
    let home = call(&app, "GET", "/api/v1/home", Some(&robin), None).await;
    assert_eq!(home.body["for_you"][0]["reason"], "because");

    // "Not interested" and its undo
    let empire = because[0]["item"]["id"].as_str().unwrap().to_string();
    let r = call(
        &app,
        "POST",
        &format!("/api/v1/for-you/{empire}/dismissed"),
        Some(&robin),
        None,
    )
    .await;
    assert_eq!(r.status, 204);
    let page = call(&app, "GET", "/api/v1/for-you", Some(&robin), None).await;
    assert_eq!(page.body["because"], json!([]));
    assert_eq!(page.body["dismissed"][0]["id"], empire);
    call(
        &app,
        "DELETE",
        &format!("/api/v1/for-you/{empire}/dismissed"),
        Some(&robin),
        None,
    )
    .await;
    let page = call(&app, "GET", "/api/v1/for-you", Some(&robin), None).await;
    assert_eq!(page.body["because"].as_array().unwrap().len(), 1);
    // "Add as Planned" takes it off the page
    srv.app
        .add_to_library(
            robin_a,
            domain::ids::ItemId(uuid::Uuid::parse_str(&empire).unwrap()),
            None,
        )
        .await
        .unwrap();
    let page = call(&app, "GET", "/api/v1/for-you", Some(&robin), None).await;
    assert_eq!(page.body["because"], json!([]));
}
