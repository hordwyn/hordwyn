//! #40, the complete personal archive (`library-export` version 2): tags, reviews, goals,
//! People by name, lists in their order and sessions travel in the export; exported and
//! imported into an empty account they come back the same (names find People entries, and
//! missing ones are created only when the person asks for it, DEC-867); a second import
//! adds nothing; a version 1 file imports as before.

use crate::support;

use serde_json::{Value, json};
use server::{Overrides, Server};

use app::{ItemDetails, NewGoal, NewList, NewSession};
use domain::goal::GoalMetric;
use domain::kind::{KindGroup, KindId, Status};
use domain::list::Visibility;
use domain::progress::Progress;
use domain::session::Participant;
use domain::user::Actor;

fn repo(p: &str) -> String {
    format!("{}/../../../../{p}", env!("CARGO_MANIFEST_DIR"))
}

fn services() -> bool {
    if std::env::var_os("TEST_DATABASE_URL").is_none() {
        assert!(std::env::var_os("REQUIRE_SERVICES").is_none());
        eprintln!("skipping: TEST_DATABASE_URL not set");
        return false;
    }
    true
}

struct T {
    srv: Server,
    app: axum::Router,
}

impl T {
    async fn new() -> Self {
        let db = store_pg::testing::fresh_db_url().await.expect("database");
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
        Self { srv, app }
    }

    async fn raw(
        &self,
        method: &str,
        uri: &str,
        cookie: &str,
        body: axum::body::Body,
        json: bool,
    ) -> axum::http::Response<axum::body::Bytes> {
        let mut req = axum::http::Request::builder()
            .method(method)
            .uri(format!("/api/v1{uri}"))
            .header("cookie", cookie);
        if json {
            req = req.header("content-type", "application/json");
        }
        support::send(&self.app, req.body(body).unwrap()).await
    }

    async fn json(&self, method: &str, uri: &str, cookie: &str) -> (u16, Value) {
        let resp = self
            .raw(method, uri, cookie, axum::body::Body::empty(), false)
            .await;
        let status = resp.status().as_u16();
        (
            status,
            serde_json::from_slice(&resp.into_body()).unwrap_or(Value::Null),
        )
    }

    /// Sign up; the cookie and the actor.
    async fn sign_up(&self, username: &str) -> (String, Actor) {
        let body = json!({"username": username, "display_name": username,
            "password": "correct horse battery"});
        let resp = self
            .raw(
                "POST",
                "/auth/sign-up",
                "",
                axum::body::Body::from(body.to_string()),
                true,
            )
            .await;
        assert_eq!(resp.status(), 201, "sign-up");
        let cookie = resp.headers()["set-cookie"].to_str().unwrap();
        let cookie = cookie.split(';').next().unwrap().to_string();
        let user = self
            .srv
            .api
            .app
            .list_users()
            .await
            .unwrap()
            .into_iter()
            .find(|u| u.username == username)
            .unwrap();
        (
            cookie,
            Actor {
                user_id: user.id,
                role: user.role,
            },
        )
    }

    async fn export(&self, cookie: &str) -> String {
        let resp = self
            .raw("GET", "/export", cookie, axum::body::Body::empty(), false)
            .await;
        assert_eq!(resp.status(), 200);
        String::from_utf8(resp.into_body().to_vec()).unwrap()
    }

    /// Upload as a dry run and run it; the record.
    async fn preview(&self, cookie: &str, file: &str) -> Value {
        let resp = self
            .raw(
                "POST",
                "/imports?format=generic-jsonl&dry_run=true",
                cookie,
                axum::body::Body::from(file.to_string()),
                false,
            )
            .await;
        assert_eq!(resp.status(), 202);
        let v: Value = serde_json::from_slice(&resp.into_body()).unwrap();
        self.run(v["id"].as_str().unwrap(), cookie).await
    }

    /// The real run of a previewed import, with or without "Create the missing people".
    async fn run_for_real(&self, cookie: &str, preview: &Value, create_people: bool) -> Value {
        let id = preview["id"].as_str().unwrap();
        let (s, v) = self
            .json(
                "POST",
                &format!("/imports/{id}/run?create_people={create_people}"),
                cookie,
            )
            .await;
        assert_eq!(s, 202, "{v}");
        self.run(v["id"].as_str().unwrap(), cookie).await
    }

    async fn run(&self, id: &str, cookie: &str) -> Value {
        let importer = self.srv.api.importer.as_ref().unwrap();
        importer.run(id.parse().unwrap()).await.unwrap();
        let (s, v) = self.json("GET", &format!("/imports/{id}"), cookie).await;
        assert_eq!(s, 200);
        v
    }
}

/// An account with something of every kind the archive holds.
#[allow(
    clippy::too_many_lines,
    reason = "one account with every kind of data the archive holds"
)]
async fn fill(t: &T, a: Actor) {
    let app = &t.srv.api.app;
    let anna = app
        .add_person(a, "Anna", Some("neighbour".into()))
        .await
        .unwrap();
    let ben = app.add_person(a, "Ben", None).await.unwrap();
    app.add_person(a, "Carla", None).await.unwrap();
    let film = app
        .create_manual_item(
            KindId::new("movie").unwrap(),
            ItemDetails {
                title: "Archive Film".into(),
                year: Some(2001),
                cover_url: None,
            },
            false,
        )
        .await
        .unwrap();
    let game = app
        .create_manual_item(
            KindId::new("board_game").unwrap(),
            ItemDetails {
                title: "Archive Game".into(),
                year: Some(2017),
                cover_url: None,
            },
            false,
        )
        .await
        .unwrap();
    let book = app
        .create_manual_item(
            KindId::new("book").unwrap(),
            ItemDetails {
                title: "Archive Book".into(),
                year: None,
                cover_url: None,
            },
            false,
        )
        .await
        .unwrap();
    app.add_to_library(a, book.id, Some(Status::new("planned")))
        .await
        .unwrap();
    // a view "watched with" Anna
    let at = "2026-03-01T20:00:00Z".parse().unwrap();
    app.log_view_with(
        a,
        film.id,
        Progress::Finished,
        Some(at),
        Some(uuid::Uuid::now_v7()),
        vec![anna.id],
    )
    .await
    .unwrap();
    app.add_tag(a, film.id, "cosy").await.unwrap();
    app.add_tag(a, film.id, "With Anna").await.unwrap();
    app.write_review(
        a,
        film.id,
        "A quiet film.",
        true,
        Some(Visibility::Instance),
    )
    .await
    .unwrap();
    // a play with scores
    let mut play = NewSession::new(
        game.id,
        vec![
            Participant {
                score: Some(41.0),
                winner: true,
                ..Participant::new(app.user(a.user_id).await.unwrap().self_companion)
            },
            Participant {
                score: Some(33.5),
                rank: Some(2),
                ..Participant::new(ben.id)
            },
        ],
    );
    play.started_at = Some("2026-03-02T19:00:00Z".parse().unwrap());
    play.duration_minutes = Some(45);
    play.location = Some("Kitchen".into());
    play.notes = Some("close game".into());
    // scored with a score sheet (#28, DEC-982): the archive carries the sheet and its values
    let sheet: domain::sheet::SheetDef = serde_json::from_value(json!({
        "default_language": "en",
        "name": {"en": "Archive sheet"},
        "fields": [{"key": "score", "label": {"en": "Points"}, "type": "number", "stat": "max"}]
    }))
    .unwrap();
    let sheet = app
        .create_sheet(a, game.id, sheet, None, true)
        .await
        .unwrap();
    let me = app.user(a.user_id).await.unwrap().self_companion;
    let mut inputs = domain::sheet::Inputs::default();
    for (who, v) in [(me, "41"), (ben.id, "33.5")] {
        inputs.players.insert(
            who.0.to_string(),
            domain::sheet::Values::from([(
                "score".to_string(),
                domain::sheet::Value::Number(domain::sheet::Num::parse(v).unwrap()),
            )]),
        );
    }
    play.sheet = Some(app::SheetInput {
        sheet_id: sheet.id,
        version: 1,
        inputs,
    });
    app.log_play(a, play).await.unwrap();
    app.set_goal(
        a,
        NewGoal {
            year: 2026,
            group: None,
            metric: GoalMetric::Plays,
            target: 50,
        },
    )
    .await
    .unwrap();
    app.set_goal(
        a,
        NewGoal {
            year: 2026,
            group: Some(KindGroup::Watch),
            metric: GoalMetric::Completions,
            target: 20,
        },
    )
    .await
    .unwrap();
    app.create_list_with(
        a,
        NewList {
            name: "Weekend order".into(),
            description: Some("in this order".into()),
            numbered: true,
            origin: None,
            items: vec![
                (game.id, Some("first".into()), false),
                (film.id, None, true),
                (book.id, None, false),
            ],
            unresolved: Vec::new(),
        },
    )
    .await
    .unwrap();
}

/// The file with everything that differs between accounts taken out: entry, event, session
/// and edition ids (a list item and a session name their row by its title instead), and the
/// order of records of one type.
fn normalised(file: &str) -> Value {
    let lines: Vec<Value> = file
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let titles: std::collections::HashMap<String, String> = lines
        .iter()
        .filter(|v| v.get("record").is_none() && v.get("source_id").is_some())
        .map(|v| {
            (
                v["source_id"].as_str().unwrap().to_string(),
                v["title"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let mut out: Vec<Value> = Vec::new();
    for mut v in lines {
        let o = v.as_object_mut().unwrap();
        if let Some(e) = o.remove("source_id") {
            o.insert("title_of".into(), json!(titles[e.as_str().unwrap()]));
        }
        if let Some(Value::Array(h)) = o.get_mut("history") {
            for e in h.iter_mut() {
                e.as_object_mut().unwrap().remove("event_id");
            }
        }
        if let Some(Value::Object(e)) = o.get_mut("edition") {
            e.remove("id");
        }
        // a sheet restored for another person's item of the same title has an id of its own
        if let Some(Value::Object(sh)) = o.get_mut("sheet") {
            sh.remove("sheet");
        }
        if let Some(e) = o.remove("entry") {
            o.insert("entry".into(), json!(titles[e.as_str().unwrap()]));
        }
        o.remove("id");
        if o.remove("event").is_some() {
            o.insert("event".into(), json!(true));
        }
        if let Some(Value::Array(items)) = o.get_mut("items") {
            for i in items.iter_mut() {
                let i = i.as_object_mut().unwrap();
                if let Some(e) = i.remove("entry") {
                    i.insert("entry".into(), json!(titles[e.as_str().unwrap()]));
                }
            }
        }
        out.push(v);
    }
    out.sort_by_key(ToString::to_string);
    Value::Array(out)
}

#[tokio::test]
async fn the_archive_comes_back_the_same_in_an_empty_account_and_a_second_import_adds_nothing() {
    if !services() {
        return;
    }
    let t = T::new().await;
    let (robin, a) = t.sign_up("robin").await;
    fill(&t, a).await;
    let file = t.export(&robin).await;
    assert!(
        file.starts_with("{\"format\":\"library-export\",\"version\":2}\n"),
        "{file}"
    );
    for record in ["person", "goal", "list", "session", "score_sheet"] {
        assert!(
            file.contains(&format!("\"record\":\"{record}\"")),
            "{record}: {file}"
        );
    }
    assert!(file.contains("\"tags\":["), "{file}");
    assert!(file.contains("A quiet film."), "{file}");

    let (sam, _) = t.sign_up("sam").await;
    let p = t.preview(&sam, &file).await;
    assert_eq!(p["state"], "done", "{p}");
    let ap = &p["preview"]["archive"];
    assert_eq!(ap["sessions"], 2, "{p}");
    assert_eq!(ap["goals"], 2, "{p}");
    assert_eq!(ap["lists"], 1, "{p}");
    assert_eq!(ap["reviews"], 1, "{p}");
    assert_eq!(
        ap["people_missing"],
        json!(["Anna", "Ben", "Carla"]),
        "the preview names who would be created: {p}"
    );
    assert_eq!(
        t.export(&sam).await.lines().count(),
        1,
        "a dry run writes nothing"
    );

    let r = t.run_for_real(&sam, &p, true).await;
    assert_eq!(r["state"], "done", "{r}");
    assert_eq!(r["errors"], json!([]), "{r}");
    assert_eq!(r["archive"]["people_created"], 3, "{r}");
    assert_eq!(r["archive"]["sessions"], 2, "{r}");
    let back = t.export(&sam).await;
    assert_eq!(
        normalised(&back),
        normalised(&file),
        "\n{file}\n---\n{back}"
    );

    // the same file again: everything is found, nothing is added
    let p2 = t.preview(&sam, &file).await;
    assert_eq!(p2["preview"]["archive"]["people_missing"], json!([]));
    let r2 = t.run_for_real(&sam, &p2, true).await;
    assert_eq!(r2["archive"]["people_created"], 0, "{r2}");
    assert_eq!(r2["archive"]["people_matched"], 3, "{r2}");
    assert_eq!(r2["archive"]["sessions"], 0, "{r2}");
    assert_eq!(r2["archive"]["sessions_existing"], 2, "{r2}");
    let again = t.export(&sam).await;
    assert_eq!(normalised(&again), normalised(&file), "\n{again}");
}

/// DEC-867: without the box ticked no People entry is created by name; the names are
/// reported and the sessions keep the participants that were found.
#[tokio::test]
async fn without_the_option_no_person_is_created_and_the_names_are_reported() {
    if !services() {
        return;
    }
    let t = T::new().await;
    let (robin, a) = t.sign_up("robin").await;
    fill(&t, a).await;
    let file = t.export(&robin).await;
    let (kim, kim_actor) = t.sign_up("kim").await;
    // Kim knows an Anna already (another spelling): she is found, not created
    t.srv
        .api
        .app
        .add_person(kim_actor, "  anna ", None)
        .await
        .unwrap();
    let p = t.preview(&kim, &file).await;
    assert_eq!(
        p["preview"]["archive"]["people_missing"],
        json!(["Ben", "Carla"])
    );
    let r = t.run_for_real(&kim, &p, false).await;
    assert_eq!(r["state"], "done", "{r}");
    assert_eq!(r["archive"]["people_created"], 0, "{r}");
    assert_eq!(r["archive"]["people_matched"], 1, "{r}");
    assert_eq!(
        r["archive"]["people_unmatched"],
        json!(["Ben", "Carla"]),
        "{r}"
    );
    assert_eq!(r["archive"]["sessions"], 2, "{r}");
    let people = t.srv.api.app.companions(kim_actor).await.unwrap();
    let names: Vec<&str> = people
        .iter()
        .filter(|c| !c.is_self)
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names, vec!["anna"], "nobody was created");
    let back = t.export(&kim).await;
    let play = back
        .lines()
        .find(|l| l.contains("\"record\":\"session\"") && l.contains("Kitchen"))
        .unwrap();
    let play: Value = serde_json::from_str(play).unwrap();
    assert_eq!(
        play["players"],
        json!([{"self": true, "score": 41.0, "winner": true}]),
        "Ben has no entry: left out, the own score stays"
    );
    let view = back
        .lines()
        .find(|l| l.contains("\"record\":\"session\"") && !l.contains("Kitchen"))
        .unwrap();
    assert!(view.contains("\"name\":\"anna\""), "{view}");
    assert!(
        view.contains("\"event\""),
        "the view session knows its view: {view}"
    );
}

/// A version 1 file (as 1.1 wrote it) imports as before: rows, history, lists; no archive.
#[tokio::test]
async fn a_version_1_file_imports_as_before() {
    if !services() {
        return;
    }
    let t = T::new().await;
    let (robin, _) = t.sign_up("robin").await;
    let file = std::fs::read_to_string(repo(
        "src/rust/crates/testkit/fixtures/import/generic/library-export-v1.jsonl",
    ))
    .unwrap();
    let p = t.preview(&robin, &file).await;
    assert!(p["preview"].get("archive").is_none(), "{p}");
    let r = t.run_for_real(&robin, &p, false).await;
    assert_eq!(r["state"], "done", "{r}");
    assert_eq!(r["errors"], json!([]), "{r}");
    assert_eq!(r["imported"], 3, "{r}");
    assert!(r.get("archive").is_none(), "{r}");
    let back = t.export(&robin).await;
    assert!(back.contains("Fixture Film"), "{back}");
    assert!(back.contains("\"lists\":[\"Fixture picks\"]"), "{back}");
    assert!(back.contains("\"record\":\"list\""), "{back}");
}
