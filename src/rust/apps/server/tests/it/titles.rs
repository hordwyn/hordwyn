//! Titles per reader over HTTP (L5, review X-2, DEC-953..957): each person reads a show in
//! their title language on the item page, in the library and its A to Z order, in the History
//! feed and in the palette; other titles, season names and own titles find it (#12).
#![allow(clippy::too_many_lines)]

use std::sync::Arc;

use serde_json::{Value, json};
use server::{Overrides, Server};

use crate::support;

fn repo(p: &str) -> String {
    format!("{}/../../../../{p}", env!("CARGO_MANIFEST_DIR"))
}

async fn server() -> Option<(Server, axum::Router)> {
    let db = store_pg::testing::fresh_db_url().await?;
    let toml = format!(
        "[database]\nurl = \"{db}\"\n[secrets]\nephemeral = true\n[storage]\nbackend = \"memory\"\n[search]\nbackend = \"postgres\"\n\
         [auth]\nsignup = \"open\"\nsecure_cookies = false\n[brand]\ndir = \"{}\"\n",
        repo("config/brand/default")
    );
    let cfg = config::AppConfig::from_sources(&toml, Vec::new()).unwrap();
    let http = Arc::new(testkit::fakes::ReplayHttp::default());
    let srv = Server::build(
        cfg,
        config::ServerRole::All,
        Overrides {
            registry: None,
            http: Some(http),
            search: None,
        },
    )
    .await
    .unwrap();
    let options = leptos::prelude::LeptosOptions::builder()
        .output_name("app")
        .build();
    let app = srv.app_router(&options);
    Some((srv, app))
}

struct Resp {
    status: u16,
    body: Value,
    text: String,
    cookie: Option<String>,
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
        .header("accept-language", "en")
        .header("content-type", "application/json");
    if let Some(c) = cookie {
        req = req.header("cookie", c);
    }
    let body = body.map_or_else(String::new, |b| b.to_string());
    let resp = support::send(app, req.body(axum::body::Body::from(body)).unwrap()).await;
    let status = resp.status().as_u16();
    let cookie = resp
        .headers()
        .get("set-cookie")
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_string());
    let bytes = resp.into_body();
    Resp {
        status,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        text: String::from_utf8_lossy(&bytes).into_owned(),
        cookie,
    }
}

async fn sign_up(app: &axum::Router, name: &str) -> String {
    let body = json!({"username": name, "display_name": name, "password": "correct horse battery"});
    call(app, "POST", "/api/v1/auth/sign-up", None, Some(body))
        .await
        .cookie
        .expect("sign-up")
}

/// A show stored with its source's other titles and one named season.
async fn show(srv: &Server, title: &str, ext: &str, de: &str) -> String {
    let item = srv
        .app
        .find_or_create_catalog_item(app::NewCatalogItem {
            kind: domain::kind::KindId::new("show").unwrap(),
            title: title.into(),
            original_title: None,
            year: Some(2017),
            description: None,
            external_ids: vec![domain::catalog::ExternalId::new("test", ext)],
            attributes: json!({"seasons": [{"number": 1, "episode_count": 1}],
                               "original_language": "en"}),
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap();
    srv.app
        .store_item_titles(
            item.id,
            "tmdb",
            &[domain::catalog::ItemTitle::translation("de", "DE", de)],
        )
        .await
        .unwrap();
    let key = srv
        .app
        .seasons_to_fetch(item.id, &[])
        .await
        .unwrap()
        .remove(0);
    srv.app
        .store_episodes(
            item.id,
            &[app::SeasonFetch {
                key,
                connector: "tmdb".into(),
                languages: vec!["en".into()],
                wanted: None,
                names: [("en".to_string(), format!("{title} Origins"))]
                    .into_iter()
                    .collect(),
                episodes: vec![domain::catalog::CatalogEpisode::new(1, 1, None, None)],
            }],
        )
        .await
        .unwrap();
    item.id.0.to_string()
}

fn titles_of(rows: &Value, at: &str) -> Vec<String> {
    rows[at]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["item"]["title"].as_str().unwrap_or_default().to_string())
        .collect()
}

#[tokio::test]
async fn each_person_reads_titles_in_their_language_everywhere() {
    let Some((srv, app)) = server().await else {
        return;
    };
    let robin = sign_up(&app, "robin").await;
    let anna = sign_up(&app, "anna").await;
    let r = call(
        &app,
        "PUT",
        "/api/v1/auth/me/content-language",
        Some(&anna),
        Some(json!({"content_language": "de"})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let heist = show(&srv, "Money Heist", "heist", "Haus des Geldes").await;
    let apple = show(&srv, "Apple Tree", "apple", "Zylinder").await;
    for who in [&robin, &anna] {
        for id in [&heist, &apple] {
            let r = call(
                &app,
                "POST",
                "/api/v1/library",
                Some(who),
                Some(json!({"item_id": id})),
            )
            .await;
            assert_eq!(r.status, 200, "{}", r.text);
        }
    }
    // the item page
    let page = call(
        &app,
        "GET",
        &format!("/api/v1/items/{heist}/page"),
        Some(&anna),
        None,
    )
    .await;
    assert_eq!(
        page.body["item"]["title"], "Haus des Geldes",
        "{}",
        page.text
    );
    let page = call(
        &app,
        "GET",
        &format!("/api/v1/items/{heist}/page"),
        Some(&robin),
        None,
    )
    .await;
    assert_eq!(page.body["item"]["title"], "Money Heist");
    // the library, A to Z by the title each reads
    let az = json!({"sort": "title"});
    let rows = call(
        &app,
        "POST",
        "/api/v1/library/query",
        Some(&robin),
        Some(az.clone()),
    )
    .await
    .body;
    assert_eq!(
        titles_of(&rows, "rows"),
        ["Apple Tree", "Money Heist"],
        "{rows}"
    );
    let rows = call(&app, "POST", "/api/v1/library/query", Some(&anna), Some(az))
        .await
        .body;
    assert_eq!(
        titles_of(&rows, "rows"),
        ["Haus des Geldes", "Zylinder"],
        "{rows}"
    );
    // the History feed
    let r = call(
        &app,
        "POST",
        &format!("/api/v1/items/{heist}/progress"),
        Some(&anna),
        Some(json!({"progress": {"type": "episode", "season": 1, "episode": 1}, "language": "de"})),
    )
    .await;
    assert!(r.status < 300, "{}", r.text);
    assert_eq!(r.body["language"], "de", "{}", r.text);
    let feed = call(&app, "GET", "/api/v1/activity", Some(&anna), None)
        .await
        .body;
    assert_eq!(feed["rows"][0]["title"], "Haus des Geldes", "{feed}");

    // the palette: the other title finds the show, each reads their own title; a season name
    // offers the season (#12 A, B)
    let ix = search::indexer::Indexer::new(srv.app.clone(), srv.pool.clone(), srv.search.clone());
    ix.drain().await.unwrap();
    let found = call(
        &app,
        "GET",
        "/api/v1/search?q=Haus%20des%20Geldes&kind=show",
        Some(&robin),
        None,
    )
    .await
    .body;
    assert_eq!(found["items"][0]["title"], "Money Heist", "{found}");
    let found = call(
        &app,
        "GET",
        "/api/v1/search?q=Money%20Heist&kind=show",
        Some(&anna),
        None,
    )
    .await
    .body;
    assert_eq!(found["items"][0]["title"], "Haus des Geldes", "{found}");
    let found = call(
        &app,
        "GET",
        "/api/v1/search?q=Money%20Heist%20Origins&kind=show",
        Some(&robin),
        None,
    )
    .await
    .body;
    assert_eq!(found["seasons"][0]["item_id"], heist.as_str(), "{found}");
    assert_eq!(found["seasons"][0]["season"], 1);
    assert_eq!(found["seasons"][0]["name"], "Money Heist Origins");

    // an own title finds the show for its maker only (#12 C)
    let r = call(
        &app,
        "POST",
        &format!("/api/v1/items/{apple}/titles"),
        Some(&robin),
        Some(json!({"title": "Orchard Kids", "season": 1})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let found = call(
        &app,
        "GET",
        "/api/v1/search?q=orchard&kind=show",
        Some(&robin),
        None,
    )
    .await
    .body;
    assert_eq!(found["items"][0]["id"], apple.as_str(), "{found}");
    assert_eq!(found["seasons"][0]["season"], 1, "{found}");
    let found = call(
        &app,
        "GET",
        "/api/v1/search?q=orchard&kind=show",
        Some(&anna),
        None,
    )
    .await
    .body;
    assert!(found["items"].as_array().unwrap().is_empty(), "{found}");
    let page = call(
        &app,
        "GET",
        &format!("/api/v1/items/{apple}/page"),
        Some(&robin),
        None,
    )
    .await;
    assert_eq!(
        page.body["own_titles"][0]["title"], "Orchard Kids",
        "{}",
        page.text
    );
    let r = call(
        &app,
        "DELETE",
        &format!("/api/v1/items/{apple}/titles?title=Orchard%20Kids"),
        Some(&robin),
        None,
    )
    .await;
    assert!(r.status < 300, "{}", r.text);
}
