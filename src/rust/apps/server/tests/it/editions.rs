//! Book editions over HTTP (issue #20): the picker's list from Open Library (replayed
//! fixtures of the worked example), picking an edition, what the reader's item page says,
//! "Change" correcting the edition and not the work, clearing it, and the export carrying it.

// One scenario per test on one server and database; the short names (m: member cookie, r:
// answer) keep the many calls readable.
#![allow(clippy::many_single_char_names)]
// the scenario reads as one script, one call after the other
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
    let http = Arc::new(testkit::fakes::ReplayHttp::from_dir(std::path::Path::new(
        &repo("src/rust/crates/connectors/fixtures/openlibrary"),
    )));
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

/// The work of the worked example with the median of its editions, as a search stores it.
async fn work(srv: &Server) -> String {
    let item = srv
        .app
        .find_or_create_catalog_item(app::NewCatalogItem {
            kind: domain::kind::KindId::new("book").unwrap(),
            title: "A Court of Thorns and Roses".into(),
            original_title: None,
            year: Some(2015),
            description: None,
            external_ids: vec![domain::catalog::ExternalId::new(
                "openlibrary",
                "OL17352669W",
            )],
            attributes: json!({"page_count": 454}),
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap();
    item.id.0.to_string()
}

#[tokio::test]
async fn a_reader_picks_an_edition_and_reads_its_pages() {
    let Some((srv, app)) = server().await else {
        return;
    };
    let m = sign_up(&app, "robin").await;
    let id = work(&srv).await;

    // the picker: readable editions only, newest first, from Open Library
    let r = call(
        &app,
        "GET",
        &format!("/api/v1/items/{id}/editions"),
        Some(&m),
        None,
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["source"], "openlibrary");
    let list = r.body["editions"].as_array().unwrap();
    let ids: Vec<&str> = list
        .iter()
        .map(|e| e["source_id"]["value"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["OL26000002M", "OL28352792M", "OL25424776M", "OL26000003M"],
        "2020, 2019, 2015 (two), the audio CD left out"
    );
    assert_eq!(list[1]["pages"], 433);
    assert_eq!(list[1]["pages_from"], "pagination");
    assert_eq!(list[1]["isbn13"], "9781547604173");

    // not an id
    let r = call(
        &app,
        "GET",
        "/api/v1/items/not-an-id/editions",
        Some(&m),
        None,
    )
    .await;
    assert_eq!(r.status, 400, "{}", r.text);

    // pick the Collector's Edition by its source id: the book joins the library with it
    let pick = json!({"source_id": {"namespace": "openlibrary", "value": "OL28352792M"}});
    let r = call(
        &app,
        "PUT",
        &format!("/api/v1/library/{id}/edition"),
        Some(&m),
        Some(pick),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    let edition = r.body["edition"]["id"].as_str().unwrap().to_string();
    assert_eq!(r.body["entry"]["edition"], edition.as_str());
    assert_eq!(r.body["entry"]["status"], "planned");

    // the reader's page: the edition's pages (no estimate), its line, the work's year
    let page = call(
        &app,
        "GET",
        &format!("/api/v1/items/{id}/page"),
        Some(&m),
        None,
    )
    .await;
    assert_eq!(page.status, 200, "{}", page.text);
    assert_eq!(page.body["editions"], true);
    assert_eq!(page.body["item"]["attributes"]["page_count"], 433);
    assert_eq!(
        page.body["item"]["provenance"]["attributes.page_count"],
        "pagination"
    );
    assert_eq!(page.body["item"]["year"], 2015);
    assert_eq!(
        page.body["item"]["edition"]["edition_name"],
        "Collector's Edition"
    );
    assert_eq!(page.body["next_step"]["pages"], 433);

    // "Change" corrects the edition, the shared work keeps its total
    let r = call(
        &app,
        "PUT",
        &format!("/api/v1/items/{id}/page-count"),
        Some(&m),
        Some(json!({"pages": 432})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["attributes"]["page_count"], 432);
    let shared = srv
        .app
        .catalog_item(domain::ids::ItemId(id.parse().unwrap()))
        .await
        .unwrap();
    assert_eq!(shared.attributes["page_count"], 454);
    let r = call(
        &app,
        "PUT",
        &format!("/api/v1/editions/{edition}/pages"),
        Some(&m),
        Some(json!({"pages": 0})),
    )
    .await;
    assert_eq!(r.status, 422, "{}", r.text);

    // the stored edition is listed once, with its id, and keeps the correction
    let r = call(
        &app,
        "GET",
        &format!("/api/v1/items/{id}/editions"),
        Some(&m),
        None,
    )
    .await;
    let list = r.body["editions"].as_array().unwrap();
    assert_eq!(list.len(), 4);
    let mine: Vec<&Value> = list
        .iter()
        .filter(|e| e["id"] == edition.as_str())
        .collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0]["pages"], 432);

    // two picks at once are refused; none of them is "No specific edition"
    let both = json!({"edition": edition, "source_id": {"namespace": "openlibrary", "value": "OL25424776M"}});
    let r = call(
        &app,
        "PUT",
        &format!("/api/v1/library/{id}/edition"),
        Some(&m),
        Some(both),
    )
    .await;
    assert_eq!(r.status, 400, "{}", r.text);

    // the export carries the edition (format version 1, an optional key)
    let export = call(&app, "GET", "/api/v1/export", Some(&m), None).await;
    assert_eq!(export.status, 200, "{}", export.text);
    let row: Value = serde_json::from_str(export.text.lines().nth(1).unwrap()).unwrap();
    assert_eq!(row["edition"]["openlibrary"], "OL28352792M");
    assert_eq!(row["edition"]["isbn13"], "9781547604173");
    assert_eq!(row["edition"]["pages"], 432);
    assert_eq!(row["edition"]["id"], edition.as_str());

    let r = call(
        &app,
        "PUT",
        &format!("/api/v1/library/{id}/edition"),
        Some(&m),
        Some(json!({})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.body["entry"].get("edition"), None, "no specific edition");
    let page = call(
        &app,
        "GET",
        &format!("/api/v1/items/{id}/page"),
        Some(&m),
        None,
    )
    .await;
    assert_eq!(page.body["item"]["attributes"]["page_count"], 454);
    assert_eq!(page.body["item"].get("edition"), None);
}
