//! Score sheets over HTTP (#28, DEC-979, DEC-981): a sheet made with the CC0 agreement and
//! listed for the game, a co-op play logged with it (the server computes 149 into the
//! scores), the version frozen by the play, the file for its maker only and imported again,
//! a logged play scored afterwards, the stats per category, and the server functions marked
//! for maintenance mode.
#![allow(clippy::too_many_lines)]

use app::NewCatalogItem;
use domain::catalog::ExternalId;
use domain::kind::KindId;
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
    let srv = Server::build(cfg, config::ServerRole::All, Overrides::default())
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
    headers: axum::http::HeaderMap,
}

async fn call(
    app: &axum::Router,
    method: &str,
    uri: &str,
    cookie: &str,
    body: Option<Value>,
) -> Resp {
    let mut req = axum::http::Request::builder()
        .method(method)
        .uri(format!("/api/v1{uri}"))
        .header("cookie", cookie);
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    let body = body.map_or_else(String::new, |b| b.to_string());
    let resp = support::send(app, req.body(axum::body::Body::from(body)).unwrap()).await;
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    Resp {
        status,
        body: serde_json::from_slice(resp.body()).unwrap_or(Value::Null),
        headers,
    }
}

async fn sign_up(app: &axum::Router, name: &str) -> String {
    let body = json!({"username": name, "display_name": name, "password": "correct horse battery"});
    let req = axum::http::Request::builder()
        .method("POST")
        .uri("/api/v1/auth/sign-up")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();
    let resp = support::send(app, req).await;
    resp.headers()
        .get("set-cookie")
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_string())
        .expect("sign-up")
}

fn example() -> Value {
    let text = std::fs::read_to_string(repo(
        "docs/modules/ROOT/attachments/score-sheet-example.json",
    ))
    .unwrap();
    serde_json::from_str(&text).unwrap()
}

fn round() -> Value {
    json!({"table": {
        "goals_red": 30, "goals_yellow": 25, "goals_green": 20, "goals_blue": 13, "goals_grey": 10,
        "flags_red": 12, "flags_yellow": 9, "flags_green": 6, "longest_blue": 14, "longest_grey": 10
    }})
}

#[tokio::test]
async fn a_sheet_is_made_used_frozen_shared_and_counted() {
    let Some((srv, app)) = server().await else {
        return;
    };
    let robin = sign_up(&app, "robin").await;
    let sam = sign_up(&app, "sam").await;
    let game = srv
        .app
        .upsert_catalog_item(NewCatalogItem {
            kind: KindId::new("board_game").unwrap(),
            title: "Tiles".into(),
            original_title: None,
            year: Some(2023),
            description: None,
            external_ids: vec![ExternalId::new("wikidata", "Q4242")],
            attributes: json!({}),
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap()
        .id
        .0
        .to_string();
    let def = example()["sheet"].clone();
    // no CC0 agreement: nothing is made
    let r = call(
        &app,
        "POST",
        "/score-sheets",
        &robin,
        Some(json!({"item_id": game, "definition": def})),
    )
    .await;
    assert_eq!(r.status, 422, "{}", r.body);
    let r = call(
        &app,
        "POST",
        "/score-sheets",
        &robin,
        Some(json!({"item_id": game, "definition": def, "cc0": true})),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.body);
    let id = r.body["summary"]["id"].as_str().unwrap().to_string();
    assert_eq!(r.body["version"], 1);
    assert_eq!(r.body["summary"]["can_change"], true);
    // a cycle is refused with its place
    let mut cyclic = def.clone();
    cyclic["fields"].as_array_mut().unwrap().push(json!(
        {"key": "loop", "label": {"en": "Loop"}, "type": "formula", "scope": "table", "formula": "loop + 1"}));
    let r = call(
        &app,
        "PUT",
        &format!("/score-sheets/{id}"),
        &robin,
        Some(json!({"definition": cyclic})),
    )
    .await;
    assert_eq!(r.status, 422);
    assert!(
        r.body["message"]
            .as_str()
            .unwrap()
            .contains("formula_cycle"),
        "{}",
        r.body
    );
    // shared on the instance: sam sees it, may not change or download it
    let r = call(
        &app,
        "GET",
        &format!("/items/{game}/score-sheets"),
        &sam,
        None,
    )
    .await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    assert_eq!(r.body[0]["can_change"], false);
    assert_eq!(r.body[0]["maker"], "robin");
    let r = call(
        &app,
        "PUT",
        &format!("/score-sheets/{id}"),
        &sam,
        Some(json!({"definition": def})),
    )
    .await;
    assert_eq!(r.status, 403);
    let r = call(&app, "GET", &format!("/score-sheets/{id}/file"), &sam, None).await;
    assert_eq!(r.status, 403);
    // the maker's file: CC0, the game's Wikidata id, a download name
    let r = call(
        &app,
        "GET",
        &format!("/score-sheets/{id}/file"),
        &robin,
        None,
    )
    .await;
    assert_eq!(r.status, 200);
    assert_eq!(r.body["licence"], "CC0-1.0");
    assert_eq!(r.body["game"]["wikidata"], "Q4242");
    assert!(
        r.headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains("score-sheet-example-grid-with-modules.json")
    );
    let file = r.body.clone();
    // a co-op play with the sheet: 149 for everybody, whatever the browser sent
    let me = call(&app, "GET", "/companions", &robin, None).await.body[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = call(
        &app,
        "POST",
        &format!("/items/{game}/plays"),
        &robin,
        Some(json!({
            "players": [{"companion_id": me, "score": 3, "winner": true}],
            "sheet": {"sheet_id": id, "version": 1, "inputs": round()}
        })),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let page = call(&app, "GET", &format!("/items/{game}/page"), &robin, None).await;
    let play = &page.body["plays"][0];
    assert_eq!(play["participants"][0]["score"], 149.0);
    assert_eq!(play["participants"][0]["winner"], false);
    assert_eq!(play["play"]["coop"], "none");
    assert_eq!(play["sheet"]["version"], 1);
    assert_eq!(play["sheet"]["scored"]["table"]["values"]["sum_flags"], 51);
    // the version is frozen: a change is version 2
    let mut renamed = def.clone();
    renamed["name"]["en"] = json!("Renamed");
    let r = call(
        &app,
        "PUT",
        &format!("/score-sheets/{id}"),
        &robin,
        Some(json!({"definition": renamed, "note": "renamed"})),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["version"], 2);
    assert_eq!(r.body["versions"], json!([1, 2]));
    let r = call(
        &app,
        "GET",
        &format!("/score-sheets/{id}?version=1"),
        &robin,
        None,
    )
    .await;
    assert_eq!(r.body["used"], true);
    assert_eq!(
        r.body["definition"]["name"]["en"],
        "Example: grid with modules"
    );
    // values that do not fit are refused
    let r = call(
        &app,
        "POST",
        &format!("/items/{game}/plays"),
        &robin,
        Some(json!({
            "players": [{"companion_id": me}],
            "sheet": {"sheet_id": id, "version": 2, "inputs": {"table": {"goals_red": -1}}}
        })),
    )
    .await;
    assert_eq!(r.status, 422);
    assert!(
        r.body["message"].as_str().unwrap().contains("negative"),
        "{}",
        r.body
    );
    // a plain play scored afterwards (S6)
    let r = call(
        &app,
        "POST",
        &format!("/items/{game}/plays"),
        &robin,
        Some(json!({
            "players": [{"companion_id": me, "score": 200}], "coop": "won"
        })),
    )
    .await;
    assert_eq!(r.status, 200);
    let session = r.body["progress"]["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let mut more = round();
    more["modules"] = json!(["extra_d"]);
    more["table"]["line_length"] = json!(9);
    let r = call(
        &app,
        "POST",
        &format!("/sessions/{session}/sheet"),
        &sam,
        Some(json!({
            "sheet": {"sheet_id": id, "version": 2, "inputs": more}
        })),
    )
    .await;
    assert_eq!(r.status, 403, "only the play's owner");
    let r = call(
        &app,
        "POST",
        &format!("/sessions/{session}/sheet"),
        &robin,
        Some(json!({
            "sheet": {"sheet_id": id, "version": 2, "inputs": more}
        })),
    )
    .await;
    assert_eq!(r.status, 204, "{}", r.body);
    // the stats per category over both plays
    let r = call(
        &app,
        "GET",
        &format!("/items/{game}/score-sheet-stats"),
        &robin,
        None,
    )
    .await;
    let st = &r.body[0];
    assert_eq!(st["plays"], 2);
    assert_eq!(st["best_total"], 156.0);
    assert_eq!(st["average_total"], 152.5);
    let line = st["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["key"] == "line_length")
        .unwrap();
    assert_eq!(
        (line["value"].as_f64(), line["plays"].as_u64()),
        (Some(9.0), Some(1))
    );
    // sam imports the file: his own sheet of the same game, found by its Wikidata id
    let r = call(
        &app,
        "POST",
        "/score-sheets/import",
        &sam,
        Some(json!({"file": file})),
    )
    .await;
    assert_eq!(r.status, 201, "{}", r.body);
    assert_eq!(r.body["summary"]["origin"], "file");
    assert_eq!(r.body["summary"]["can_change"], true);
    assert_eq!(r.body["summary"]["item_id"], game);
    // removed: off the list, still readable
    let r = call(&app, "DELETE", &format!("/score-sheets/{id}"), &robin, None).await;
    assert_eq!(r.body["summary"]["removed"], true);
    let r = call(
        &app,
        "GET",
        &format!("/items/{game}/score-sheets"),
        &robin,
        None,
    )
    .await;
    assert_eq!(
        r.body.as_array().unwrap().len(),
        1,
        "only sam's import is listed"
    );
    let r = call(&app, "GET", &format!("/score-sheets/{id}"), &sam, None).await;
    assert_eq!(r.status, 200);
}

/// Every sheet server function is marked for maintenance mode: reads are served, the
/// changes refused while it is on.
#[test]
fn the_sheet_server_functions_are_marked() {
    let marked = server::maintenance::server_fns();
    for (name, write) in [
        ("item_sheets", false),
        ("score_sheet", false),
        ("sheet_stats", false),
        ("save_sheet", true),
        ("copy_sheet", true),
        ("remove_sheet", true),
        ("import_sheet", true),
        ("score_play", true),
        ("item_campaigns", false),
        ("campaign", false),
        ("create_campaign", true),
        ("change_campaign", true),
        ("delete_campaign", true),
    ] {
        let found = marked
            .iter()
            .find(|(path, _)| path.contains(name))
            .unwrap_or_else(|| panic!("{name} is not marked"));
        assert_eq!(
            found.1 == server::maintenance::Access::Write,
            write,
            "{name}"
        );
    }
}

/// A campaign over HTTP (part 2, DEC-983): started for a group, its state computed from the
/// group's plays, a choice at a fork, refused for another person, deleted.
#[tokio::test]
async fn a_campaign_follows_the_groups_plays() {
    let Some((_srv, app)) = server().await else {
        return;
    };
    let robin = sign_up(&app, "robin").await;
    let sam = sign_up(&app, "sam").await;
    let post = |uri: &'static str, body: Value| {
        let app = app.clone();
        let robin = robin.clone();
        async move { call(&app, "POST", uri, &robin, Some(body)).await }
    };
    let game = post(
        "/items",
        json!({"kind": "board_game", "title": "Tiles", "year": 2023}),
    )
    .await
    .body["id"]
        .as_str()
        .unwrap()
        .to_string();
    let anna = post("/companions", json!({"name": "Anna"})).await.body["id"]
        .as_str()
        .unwrap()
        .to_string();
    let group = post(
        "/game-groups",
        json!({"name": "Weekend", "members": [anna]}),
    )
    .await
    .body["id"]
        .as_str()
        .unwrap()
        .to_string();
    let per_game = post("/score-sheets", json!({"item_id": game, "cc0": true, "definition": {
        "default_language": "en", "name": {"en": "Per game"},
        "result": {"winner": "none", "coop": true},
        "fields": [{"key": "score", "label": {"en": "Points"}, "type": "number", "scope": "table"}]
    }}))
    .await;
    assert_eq!(per_game.status, 201, "{}", per_game.body);
    let per_game = per_game.body["summary"]["id"].as_str().unwrap().to_string();
    let run = post("/score-sheets", json!({"item_id": game, "cc0": true, "definition": {
        "kind": "campaign", "default_language": "en", "name": {"en": "Run"},
        "campaign": {
            "ladder": {"rows": [{"at": 0, "label": {"en": "low"}, "steps": 1},
                                {"at": 140, "label": {"en": "140"}, "steps": 4}]},
            "track": {"start": "s", "stations": [
                {"key": "s", "label": {"en": "S"}}, {"key": "a", "label": {"en": "A"}},
                {"key": "l", "label": {"en": "L"}}, {"key": "r", "label": {"en": "R"}}],
                "paths": [{"from": "s", "to": "a", "steps": 4},
                          {"from": "a", "to": "l", "steps": 1}, {"from": "a", "to": "r", "steps": 1}]}
        }
    }}))
    .await;
    assert_eq!(run.status, 201, "{}", run.body);
    let run = run.body["summary"]["id"].as_str().unwrap().to_string();
    let c = call(
        &app,
        "POST",
        "/campaigns",
        &robin,
        Some(json!({
            "sheet_id": run, "game_sheet_id": per_game, "group_id": group, "name": "Our run",
            "started_on": "2026-01-01"
        })),
    )
    .await;
    assert_eq!(c.status, 201, "{}", c.body);
    let id = c.body["id"].as_str().unwrap().to_string();
    let me = call(&app, "GET", "/companions", &robin, None).await.body[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = call(
        &app,
        "POST",
        &format!("/items/{game}/plays"),
        &robin,
        Some(json!({
            "started_at": "2026-03-01T20:00:00Z", "players": [{"companion_id": me}],
            "game_group_id": group,
            "sheet": {"sheet_id": per_game, "version": 1, "inputs": {"table": {"score": 149}}}
        })),
    )
    .await;
    assert_eq!(r.status, 200, "{}", r.body);
    let v = call(&app, "GET", &format!("/campaigns/{id}"), &robin, None).await;
    assert_eq!(v.body["plays"][0]["number"], 1);
    assert_eq!(v.body["plays"][0]["steps"], 4, "149 lands in the 140 row");
    assert_eq!(v.body["state"]["plays"][0]["open"], 4);
    assert_eq!(v.body["next_number"], 2);
    // a step that is not connected is refused; the four steps reach the station
    let r = call(
        &app,
        "PATCH",
        &format!("/campaigns/{id}"),
        &robin,
        Some(json!({"path": 0, "step": 2})),
    )
    .await;
    assert_eq!(r.status, 422, "{}", r.body);
    for step in 1..=4 {
        let r = call(
            &app,
            "PATCH",
            &format!("/campaigns/{id}"),
            &robin,
            Some(json!({"path": 0, "step": step})),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.body);
    }
    let r = call(&app, "GET", &format!("/campaigns/{id}"), &robin, None).await;
    assert_eq!(r.body["state"]["reached"]["a"], 1);
    assert_eq!(
        r.body["state"]["reachable"].as_array().unwrap().len(),
        2,
        "both branches out of a"
    );
    let r = call(
        &app,
        "PATCH",
        &format!("/campaigns/{id}"),
        &robin,
        Some(json!({"unplace": true})),
    )
    .await;
    assert_eq!(r.body["state"]["plays"][0]["open"], 1);
    let r = call(
        &app,
        "PATCH",
        &format!("/campaigns/{id}"),
        &robin,
        Some(json!({"unplace": true, "path": 0, "step": 1})),
    )
    .await;
    assert_eq!(r.status, 400, "one change at a time");
    let r = call(&app, "GET", &format!("/campaigns/{id}"), &sam, None).await;
    assert_eq!(r.status, 404);
    let r = call(
        &app,
        "GET",
        &format!("/items/{game}/campaigns"),
        &robin,
        None,
    )
    .await;
    assert_eq!(r.body.as_array().unwrap().len(), 1);
    let r = call(&app, "DELETE", &format!("/campaigns/{id}"), &robin, None).await;
    assert_eq!(r.status, 204);
}
