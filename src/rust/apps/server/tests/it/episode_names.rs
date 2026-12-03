//! Episode names over HTTP (issue #10, DEC-887): each person reads the names in their own
//! "Language for titles and names" (else the original language), on the item page, in the
//! next step of a library row and in the History feed; a language not offered is refused.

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

/// A show with two episodes whose names are stored in English (its original language) and,
/// for the first one, German.
async fn show(srv: &Server) -> String {
    let item = srv
        .app
        .find_or_create_catalog_item(app::NewCatalogItem {
            kind: domain::kind::KindId::new("show").unwrap(),
            title: "Harbour Watch".into(),
            original_title: None,
            year: Some(2020),
            description: None,
            external_ids: vec![domain::catalog::ExternalId::new("test", "harbour-watch")],
            attributes: json!({"seasons": [{"number": 1, "episode_count": 2}],
                               "original_language": "en"}),
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap();
    let key = srv
        .app
        .seasons_to_fetch(item.id, &[])
        .await
        .unwrap()
        .remove(0);
    let ep = |n: u32, names: &[(&str, &str)]| {
        let mut e = domain::catalog::CatalogEpisode::new(1, n, None, None);
        for (l, t) in names {
            e.titles.insert((*l).into(), (*t).into());
        }
        e
    };
    srv.app
        .store_episodes(
            item.id,
            &[app::SeasonFetch {
                key,
                connector: "tmdb".into(),
                languages: vec!["en".into(), "de".into()],
                episodes: vec![
                    ep(1, &[("en", "The Battle"), ("de", "Die Schlacht")]),
                    ep(2, &[("en", "The Harbour")]),
                ],
            }],
        )
        .await
        .unwrap();
    item.id.0.to_string()
}

fn titles(page: &Value) -> Vec<Value> {
    page["episodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["title"].clone())
        .collect()
}

#[tokio::test]
async fn each_person_reads_episode_names_in_their_language() {
    let Some((srv, app)) = server().await else {
        return;
    };
    let robin = sign_up(&app, "robin").await;
    let anna = sign_up(&app, "anna").await;
    let id = show(&srv).await;

    // a language the sources do not offer is refused; an offered one is kept as ISO 639-1
    let r = call(
        &app,
        "PUT",
        "/api/v1/auth/me/content-language",
        Some(&anna),
        Some(json!({"content_language": "tlh"})),
    )
    .await;
    assert_eq!(r.status, 422, "{}", r.text);
    let r = call(
        &app,
        "PUT",
        "/api/v1/auth/me/content-language",
        Some(&anna),
        Some(json!({"content_language": "deu"})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["content_language"], "de");

    let page = |who: String| {
        let app = app.clone();
        let id = id.clone();
        async move {
            call(
                &app,
                "GET",
                &format!("/api/v1/items/{id}/page"),
                Some(&who),
                None,
            )
            .await
            .body
        }
    };
    // robin reads English (the instance language), anna German, else the original
    assert_eq!(
        titles(&page(robin.clone()).await),
        [json!("The Battle"), json!("The Harbour")]
    );
    assert_eq!(
        titles(&page(anna.clone()).await),
        [json!("Die Schlacht"), json!("The Harbour")]
    );

    // anna watches episode 1: the feed names it, the next step names episode 2
    let r = call(
        &app,
        "POST",
        "/api/v1/library",
        Some(&anna),
        Some(json!({"item_id": id})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let r = call(
        &app,
        "POST",
        &format!("/api/v1/items/{id}/progress"),
        Some(&anna),
        Some(json!({"progress": {"type": "episode", "season": 1, "episode": 1}})),
    )
    .await;
    assert!(r.status < 300, "{}", r.text);
    let feed = call(&app, "GET", "/api/v1/activity", Some(&anna), None)
        .await
        .body;
    assert_eq!(feed["rows"][0]["episode_title"], "Die Schlacht", "{feed}");
    let rows = call(
        &app,
        "POST",
        "/api/v1/library/query",
        Some(&anna),
        Some(json!({})),
    )
    .await
    .body;
    let step = &rows["rows"][0]["next_step"];
    assert_eq!(
        (step["episode"].as_u64(), &step["episode_title"]),
        (Some(2), &json!("The Harbour")),
        "{rows}"
    );
    assert_eq!(
        page(anna.clone()).await["next_step"]["episode_title"],
        "The Harbour"
    );

    // back to the app language: English again
    let r = call(
        &app,
        "PUT",
        "/api/v1/auth/me/content-language",
        Some(&anna),
        Some(json!({"content_language": null})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(titles(&page(anna).await)[0], json!("The Battle"));
}
