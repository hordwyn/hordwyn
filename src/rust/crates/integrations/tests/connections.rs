//! Connected servers (#36, #42; DEC-940..943) on synthetic answers shaped like the public API
//! documentation of Audiobookshelf and Jellyfin. No live calls: a replaying client answers.

// Scenarios on purpose: each follows one connection through several syncs.
#![allow(clippy::too_many_lines)]

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;

use app::ports::{Audience, JobQueue, SecretCipher, SecretLocked, SecretSlot};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use domain::catalog::ExternalId;
use domain::kind::KindId;
use domain::net::{PrivateAllow, PrivateHosts};
use domain::progress::Progress;
use domain::user::{Actor, Role};
use importers::{Importer, MemImportStore};
use integrations::connections::{
    ConnectionError, ConnectionKind, ConnectionParts, ConnectionState, Connections, LinkState,
    MemConnectionStore, NewConnection, Problem, Resolver,
};
use serde_json::{Value, json};
use testkit::TestEnv;
use testkit::fakes::{MemBlobs, ReplayHttp};

const BASE: &str = "https://abs.example.org";
const KEY: &str = "abs-key-1";

/// Seals by reversing and prefixing the slot's row (tests only).
struct Reversing;

impl SecretCipher for Reversing {
    fn seal(&self, slot: SecretSlot<'_>, plaintext: &[u8]) -> Vec<u8> {
        let mut out = slot.row.as_bytes().to_vec();
        out.push(0);
        out.extend(plaintext.iter().rev());
        out
    }

    fn open(&self, slot: SecretSlot<'_>, blob: &[u8]) -> Result<Vec<u8>, SecretLocked> {
        let row = slot.row.as_bytes();
        if blob.len() <= row.len() || &blob[..row.len()] != row {
            return Err(SecretLocked { version: None });
        }
        Ok(blob[row.len() + 1..].iter().rev().copied().collect())
    }

    fn rewrap(&self, _: SecretSlot<'_>, _: &[u8]) -> Result<Option<Vec<u8>>, SecretLocked> {
        Ok(None)
    }
}

struct Table(HashMap<&'static str, IpAddr>);

#[async_trait]
impl Resolver for Table {
    async fn lookup(&self, host: &str, _port: u16) -> Option<Vec<IpAddr>> {
        self.0.get(host).map(|ip| vec![*ip])
    }
}

struct Env {
    t: TestEnv,
    http: Arc<ReplayHttp>,
    store: Arc<MemConnectionStore>,
    importer: Arc<Importer>,
    c: Connections,
    actor: Actor,
}

fn env() -> Env {
    let t = TestEnv::with_kinds(Arc::new(kinds::Registry::with_builtins()));
    let http = Arc::new(ReplayHttp::default());
    let store = Arc::new(MemConnectionStore::default());
    let importer = Arc::new(Importer::new(
        t.app.clone(),
        Arc::new(MemImportStore::default()),
        Arc::new(MemBlobs::default()),
        t.jobs.clone() as Arc<dyn JobQueue>,
    ));
    let c = Connections::new(ConnectionParts {
        app: t.app.clone(),
        store: store.clone(),
        cipher: Arc::new(Reversing),
        http: http.clone(),
        allow: PrivateAllow::new(Arc::new(|| false), PrivateHosts::new(["abs.lan:13378"])),
        resolver: Arc::new(Table(HashMap::from([
            ("abs.example.org", "93.184.215.14".parse().unwrap()),
            ("jf.example.org", "93.184.215.15".parse().unwrap()),
            ("abs.lan", "192.168.1.20".parse().unwrap()),
            ("nas.lan", "192.168.1.21".parse().unwrap()),
        ]))),
        importer: importer.clone(),
    });
    Env {
        t,
        http,
        store,
        importer,
        c,
        actor: Actor {
            user_id: domain::ids::UserId(uuid::Uuid::nil()),
            role: Role::Member,
        },
    }
}

async fn with_user(mut e: Env) -> Env {
    let u =
        e.t.app
            .register_user("robin", "Robin", None, Role::Member)
            .await
            .unwrap();
    e.actor = Actor {
        user_id: u.id,
        role: u.role,
    };
    e
}

fn ms(s: &str) -> i64 {
    s.parse::<DateTime<Utc>>().unwrap().timestamp_millis()
}

fn progress(item: &str, t: f64, finished: bool, last: &str, finished_at: Option<&str>) -> Value {
    json!({"id": item, "libraryItemId": item, "episodeId": null, "duration": 36000.0,
        "progress": t / 36000.0, "currentTime": t, "isFinished": finished,
        "hideFromContinueListening": false, "lastUpdate": ms(last),
        "startedAt": ms("2026-01-01T08:00:00Z"), "finishedAt": finished_at.map(ms)})
}

fn serve_me(http: &ReplayHttp, list: &[Value]) {
    http.record(
        "GET",
        &format!("{BASE}/api/me"),
        200,
        json!({"id": "u1", "username": "robin", "type": "user", "mediaProgress": list}).to_string(),
    );
}

fn serve_book(http: &ReplayHttp, id: &str, title: &str, isbn: Option<&str>, asin: Option<&str>) {
    http.record(
        "GET",
        &format!("{BASE}/api/items/{id}?expanded=1"),
        200,
        json!({"id": id, "mediaType": "book", "media": {
            "metadata": {"title": title, "authors": [{"id": "a1", "name": "Robin Reed"}],
                "narrators": ["Kim"], "publishedYear": "2014", "isbn": isbn, "asin": asin},
            "duration": 36000.0, "audioFiles": [{"ino": "1"}],
            "coverPath": "/metadata/items/x/cover.jpg"}})
        .to_string(),
    );
}

fn serve_libraries(http: &ReplayHttp) {
    http.record(
        "GET",
        &format!("{BASE}/api/libraries"),
        200,
        json!({"libraries": [{"id": "lib1", "name": "Audiobooks", "mediaType": "book"}]})
            .to_string(),
    );
}

fn new_abs() -> NewConnection {
    NewConnection {
        kind: "audiobookshelf".into(),
        base_url: format!("{BASE}/"),
        key: KEY.into(),
        user: None,
    }
}

async fn connected(e: &Env) -> uuid::Uuid {
    serve_me(
        &e.http,
        &[progress(
            "li_old",
            36000.0,
            true,
            "2025-12-01T10:00:00Z",
            Some("2025-12-01T10:00:00Z"),
        )],
    );
    serve_libraries(&e.http);
    let (c, found) = e.c.create(e.actor, &new_abs()).await.unwrap();
    assert_eq!(
        (found.libraries, found.finished, found.in_progress),
        (1, 1, 0)
    );
    // the first sync only notes where the server stands
    e.store
        .set_state(
            c.id,
            ConnectionState::Active,
            Some(e.t.clock.now_for_tests()),
            e.t.clock.now_for_tests(),
        )
        .await
        .unwrap();
    let r = e.c.sync(c.id).await.unwrap();
    assert_eq!(r.recorded, 0);
    assert_eq!(e.t.app.library(e.actor).await.unwrap().len(), 0);
    c.id
}

async fn audiobook(e: &Env, title: &str, isbn: &str) -> domain::ids::ItemId {
    e.t.app
        .find_or_create_catalog_item(app::NewCatalogItem {
            kind: KindId::new("audiobook").unwrap(),
            title: title.into(),
            original_title: None,
            year: None,
            description: None,
            external_ids: vec![ExternalId::new("isbn", isbn)],
            attributes: json!({}),
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap()
        .id
}

use integrations::connections::ConnectionStore as _;

#[tokio::test]
async fn a_connection_is_tested_before_it_is_stored_and_its_key_is_sealed() {
    let e = with_user(env()).await;
    // the key is refused: nothing is stored
    e.http
        .record("GET", &format!("{BASE}/api/me"), 401, "Unauthorized");
    let err = e.c.create(e.actor, &new_abs()).await.unwrap_err();
    assert!(
        matches!(err, ConnectionError::Problem(Problem::KeyRefused)),
        "{err}"
    );
    assert_eq!(e.c.list(e.actor).await.unwrap().len(), 0);
    // an address that answers like something else
    e.http
        .record("GET", &format!("{BASE}/api/me"), 200, "<html>login</html>");
    assert!(matches!(
        e.c.create(e.actor, &new_abs()).await,
        Err(ConnectionError::Problem(Problem::NotServer))
    ));
    // a redirect is not followed (review F-6)
    e.http.record("GET", &format!("{BASE}/api/me"), 302, "");
    assert!(matches!(
        e.c.create(e.actor, &new_abs()).await,
        Err(ConnectionError::Problem(Problem::Redirected))
    ));
    serve_me(&e.http, &[]);
    serve_libraries(&e.http);
    let (c, _) = e.c.create(e.actor, &new_abs()).await.unwrap();
    assert_eq!(c.base_url, BASE);
    assert_eq!(c.kind, ConnectionKind::Audiobookshelf);
    assert!(c.next_sync_at.is_some());
    let sealed = e.store.secret(c.id).await.unwrap().unwrap();
    assert!(
        !String::from_utf8_lossy(&sealed).contains(KEY),
        "never stored in plain text"
    );
    let sent = e.http.requests();
    assert!(sent.iter().all(|r| {
        r.headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer abs-key-1")
    }));
    assert!(sent.iter().all(|r| r.skip_auth_record));
}

/// DEC-776, review F-6: a home-network server only when the operator lists it.
#[tokio::test]
async fn home_network_servers_need_the_operators_list() {
    let e = with_user(env()).await;
    let lan = |url: &str| NewConnection {
        base_url: url.into(),
        ..new_abs()
    };
    let err =
        e.c.create(e.actor, &lan("http://nas.lan:13378"))
            .await
            .unwrap_err();
    match err {
        ConnectionError::Problem(p) => {
            assert_eq!(p.code(), "address_private");
            assert_eq!(p.host(), Some("nas.lan:13378"));
        }
        other => panic!("{other}"),
    }
    assert!(
        e.http.requests().is_empty(),
        "nothing was asked of the host"
    );
    let listed = "http://abs.lan:13378";
    e.http.record(
        "GET",
        &format!("{listed}/api/me"),
        200,
        json!({"mediaProgress": []}).to_string(),
    );
    e.http.record(
        "GET",
        &format!("{listed}/api/libraries"),
        200,
        json!({"libraries": []}).to_string(),
    );
    e.c.create(e.actor, &lan(listed)).await.unwrap();
    assert!(matches!(
        e.c.create(e.actor, &lan("ftp://abs.example.org")).await,
        Err(ConnectionError::Problem(Problem::AddressInvalid))
    ));
}

#[tokio::test]
async fn positions_and_finishes_are_recorded_once_with_the_servers_dates() {
    let e = with_user(env()).await;
    let id = connected(&e).await;
    let item = audiobook(&e, "The Long Way", "9780306406157").await;
    serve_book(&e.http, "li_1", "The Long Way", Some("0-306-40615-2"), None);
    serve_me(
        &e.http,
        &[progress(
            "li_1",
            3600.0,
            false,
            "2026-01-02T10:00:00Z",
            None,
        )],
    );
    let r = e.c.sync(id).await.unwrap();
    assert_eq!(r.recorded, 1);
    // the open Settings page hears that the sync ended
    let synced =
        e.t.events
            .all()
            .into_iter()
            .rfind(|ev| ev.topic == integrations::connections::SYNCED_TOPIC)
            .unwrap();
    assert_eq!(synced.audience, vec![e.actor.user_id]);
    let events = e.t.app.progress(e.actor, item).await.unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].progress, Progress::Position { seconds: 3600 });
    assert_eq!(
        events[0].occurred_at,
        "2026-01-02T10:00:00Z".parse::<DateTime<Utc>>().unwrap()
    );
    // the same state again, and a second run of the job: nothing new
    assert_eq!(e.c.sync(id).await.unwrap().recorded, 0);
    serve_me(
        &e.http,
        &[progress(
            "li_1",
            3630.0,
            false,
            "2026-01-02T10:05:00Z",
            None,
        )],
    );
    assert_eq!(
        e.c.sync(id).await.unwrap().recorded,
        0,
        "half a minute is no move"
    );
    serve_me(
        &e.http,
        &[progress(
            "li_1",
            36000.0,
            true,
            "2026-01-03T10:00:00Z",
            Some("2026-01-03T09:58:00Z"),
        )],
    );
    assert_eq!(e.c.sync(id).await.unwrap().recorded, 1);
    let entry = e.t.app.entry(e.actor, item).await.unwrap().unwrap();
    assert_eq!(entry.status.value.as_str(), "completed");
    let list = e.c.list(e.actor).await.unwrap();
    assert_eq!(list[0].connection.last_recorded, 1);
    assert_eq!(
        list[0].connection.last_title.as_deref(),
        Some("The Long Way")
    );
    assert_eq!(list[0].linked, 1);
    // review F-3: a tap on play after the finish changes nothing ...
    serve_me(
        &e.http,
        &[progress(
            "li_1",
            30.0,
            false,
            "2026-01-04T10:00:00Z",
            Some("2026-01-03T09:58:00Z"),
        )],
    );
    assert_eq!(e.c.sync(id).await.unwrap().recorded, 0);
    assert_eq!(
        e.t.app
            .entry(e.actor, item)
            .await
            .unwrap()
            .unwrap()
            .status
            .value
            .as_str(),
        "completed"
    );
    // ... ten minutes of real listening start "Listen again"
    serve_me(
        &e.http,
        &[progress(
            "li_1",
            900.0,
            false,
            "2026-01-04T11:00:00Z",
            Some("2026-01-03T09:58:00Z"),
        )],
    );
    assert_eq!(e.c.sync(id).await.unwrap().recorded, 1);
    let events = e.t.app.progress(e.actor, item).await.unwrap();
    assert!(events.iter().any(|ev| ev.progress == Progress::Rewatch));
    assert_eq!(
        e.t.app
            .entry(e.actor, item)
            .await
            .unwrap()
            .unwrap()
            .status
            .value
            .as_str(),
        "in_progress"
    );
}

#[tokio::test]
async fn unmatched_books_wait_and_can_be_found_added_or_ignored() {
    let e = with_user(env()).await;
    let id = connected(&e).await;
    serve_book(&e.http, "li_a", "Quiet Harbour", None, Some("B00AAA0001"));
    serve_book(&e.http, "li_b", "Night Ferry", None, None);
    serve_book(&e.http, "li_c", "Radio Plays", None, None);
    serve_me(
        &e.http,
        &[
            progress("li_a", 1200.0, false, "2026-01-02T10:00:00Z", None),
            progress(
                "li_b",
                36000.0,
                true,
                "2026-01-02T11:00:00Z",
                Some("2026-01-02T11:00:00Z"),
            ),
            progress("li_c", 60.0, false, "2026-01-02T12:00:00Z", None),
        ],
    );
    let r = e.c.sync(id).await.unwrap();
    assert_eq!((r.recorded, r.waiting), (0, 3));
    let view = e.c.list(e.actor).await.unwrap().remove(0);
    assert_eq!(view.waiting.len(), 3);
    let book = view.waiting[0].book();
    assert_eq!(book.title, "Quiet Harbour");
    assert_eq!(book.authors, vec!["Robin Reed".to_string()]);
    assert!(
        !view.waiting[0].remote.to_string().contains("cover"),
        "no cover is kept"
    );
    // Find it: the kept position is recorded at once
    let item = audiobook(&e, "Quiet Harbour", "9780306406157").await;
    e.c.match_waiting(e.actor, id, "li_a", item).await.unwrap();
    let events = e.t.app.progress(e.actor, item).await.unwrap();
    assert_eq!(events[0].progress, Progress::Position { seconds: 1200 });
    // an item of another kind is refused
    let movie =
        e.t.app
            .find_or_create_catalog_item(app::NewCatalogItem {
                kind: KindId::new("movie").unwrap(),
                title: "Heat".into(),
                original_title: None,
                year: None,
                description: None,
                external_ids: vec![ExternalId::new("tmdb", "949")],
                attributes: json!({}),
                cover_url: None,
                popularity: None,
            })
            .await
            .unwrap();
    assert!(matches!(
        e.c.match_waiting(e.actor, id, "li_b", movie.id).await,
        Err(ConnectionError::Conflict {
            code: "kind_mismatch",
            ..
        })
    ));
    // Add by hand: an item entered by hand, without the ISBN or ASIN, completed as kept
    let added = e.c.add_waiting(e.actor, id, "li_b").await.unwrap();
    let it = e.t.app.catalog_item(added).await.unwrap();
    assert_eq!(it.title, "Night Ferry");
    assert_eq!(it.year, Some(2014));
    assert!(it.external_ids.is_empty() && it.cover_url.is_none());
    assert_eq!(it.provenance.get("title").map(String::as_str), Some("user"));
    assert_eq!(
        e.t.app
            .entry(e.actor, added)
            .await
            .unwrap()
            .unwrap()
            .status
            .value
            .as_str(),
        "completed"
    );
    // a second "Add by hand" of the same title asks to find it instead
    serve_book(&e.http, "li_d", "Night Ferry", None, None);
    serve_me(
        &e.http,
        &[progress("li_d", 120.0, false, "2026-01-02T13:00:00Z", None)],
    );
    e.c.sync(id).await.unwrap();
    assert!(matches!(
        e.c.add_waiting(e.actor, id, "li_d").await,
        Err(ConnectionError::App(app::AppError::Conflict(_)))
    ));
    // Ignore: never asked again
    e.c.ignore_waiting(e.actor, id, "li_c").await.unwrap();
    serve_me(
        &e.http,
        &[progress("li_c", 600.0, false, "2026-01-03T12:00:00Z", None)],
    );
    e.c.sync(id).await.unwrap();
    let view = e.c.list(e.actor).await.unwrap().remove(0);
    assert_eq!(view.ignored, 1);
    assert!(view.waiting.iter().all(|l| l.remote_id != "li_c"));
    assert!(view.waiting.iter().all(|l| l.state == LinkState::Waiting));
    // someone else's connection is not found
    let other = Actor {
        user_id: domain::ids::UserId(uuid::Uuid::from_u128(9)),
        role: Role::Member,
    };
    assert!(matches!(
        e.c.ignore_waiting(other, id, "li_d").await,
        Err(ConnectionError::NotFound)
    ));
}

#[tokio::test]
async fn a_refused_key_stops_the_polling_and_tells_the_person() {
    let e = with_user(env()).await;
    let id = connected(&e).await;
    e.http.record("GET", &format!("{BASE}/api/me"), 401, "");
    e.c.sync(id).await.unwrap();
    let c = e.store.get(id).await.unwrap().unwrap();
    assert_eq!(c.state, ConnectionState::Refused);
    assert_eq!(c.last_error.as_deref(), Some("key_refused"));
    assert_eq!(c.next_sync_at, None);
    let n =
        e.t.notifications
            .all()
            .into_iter()
            .find(|n| n.event == "integration.connection_refused")
            .unwrap();
    assert_eq!(n.audience, Audience::Users(vec![e.actor.user_id]));
    assert_eq!(n.args["server"], "Audiobookshelf");
    assert!(
        e.c.sync(id).await.unwrap().skipped,
        "a refused connection is not polled"
    );
    assert!(matches!(
        e.c.set_paused(e.actor, id, false).await,
        Err(ConnectionError::Conflict {
            code: "connection_refused",
            ..
        })
    ));
}

#[tokio::test]
async fn a_server_that_is_down_backs_off_and_paused_connections_wait() {
    let e = with_user(env()).await;
    let id = connected(&e).await;
    e.http.record("GET", &format!("{BASE}/api/me"), 503, "");
    e.c.sync(id).await.unwrap();
    let c = e.store.get(id).await.unwrap().unwrap();
    assert_eq!(
        (c.failures, c.last_error.as_deref()),
        (1, Some("server_error"))
    );
    assert_eq!(
        c.next_sync_at,
        Some(e.t.clock.now_for_tests() + chrono::Duration::minutes(1))
    );
    assert_eq!(c.state, ConnectionState::Active);
    e.c.set_paused(e.actor, id, true).await.unwrap();
    e.t.clock.advance(chrono::Duration::hours(1));
    assert_eq!(e.c.queue_due().await.unwrap(), 0);
    e.c.set_paused(e.actor, id, false).await.unwrap();
    assert_eq!(e.c.queue_due().await.unwrap(), 1);
    assert!(
        e.t.jobs
            .jobs()
            .iter()
            .any(|j| j.kind == integrations::connections::SYNC_JOB)
    );
}

/// #32: two runs at once: the second finds the connection claimed and records nothing.
#[tokio::test]
async fn a_second_run_while_one_holds_the_connection_does_nothing() {
    let e = with_user(env()).await;
    let id = connected(&e).await;
    let now = e.t.clock.now_for_tests();
    assert!(
        e.store
            .claim_sync(
                id,
                uuid::Uuid::from_u128(5),
                now,
                now - chrono::Duration::minutes(15)
            )
            .await
            .unwrap()
    );
    assert!(e.c.sync(id).await.unwrap().skipped);
    // a holder that died: taken over after the stale time
    e.t.clock.advance(chrono::Duration::minutes(16));
    assert!(!e.c.sync(id).await.unwrap().skipped);
}

#[tokio::test]
async fn the_history_comes_in_through_a_dry_run_of_the_import_runner() {
    let e = with_user(env()).await;
    let id = connected(&e).await;
    let known = audiobook(&e, "The Long Way", "9780306406157").await;
    serve_book(
        &e.http,
        "li_old",
        "The Long Way",
        Some("9780306406157"),
        None,
    );
    serve_book(&e.http, "li_new", "Unknown Book", None, Some("B00AAA0009"));
    serve_me(
        &e.http,
        &[
            progress(
                "li_old",
                36000.0,
                true,
                "2025-12-01T10:00:00Z",
                Some("2025-12-01T10:00:00Z"),
            ),
            progress("li_new", 600.0, false, "2025-12-02T10:00:00Z", None),
        ],
    );
    let dry = e.c.bring_history(e.actor, id).await.unwrap();
    assert!(dry.dry_run);
    assert_eq!(dry.format, importers::AUDIOBOOKSHELF_FORMAT);
    let dry = e.importer.run(dry.id).await.unwrap();
    assert_eq!(dry.imported, 1);
    assert_eq!(dry.unmatched.len(), 1, "no stub claims the ASIN (F-4)");
    assert!(
        e.t.app.library(e.actor).await.unwrap().is_empty(),
        "a dry run writes nothing"
    );
    let real = e.importer.rerun(e.actor, dry.id).await.unwrap();
    let real = e.importer.run(real.id).await.unwrap();
    assert_eq!(real.imported, 1);
    let entry = e.t.app.entry(e.actor, known).await.unwrap().unwrap();
    assert_eq!(entry.status.value.as_str(), "completed");
    let events = e.t.app.progress(e.actor, known).await.unwrap();
    assert_eq!(
        events[0].occurred_at,
        "2025-12-01T10:00:00Z".parse::<DateTime<Utc>>().unwrap()
    );
    assert_eq!(
        e.store.get(id).await.unwrap().unwrap().history_import,
        Some(dry.id)
    );
    // a match on the import's list links the book for the sync too
    let manual =
        e.t.app
            .create_manual_item(
                KindId::new("audiobook").unwrap(),
                app::ItemDetails {
                    title: "Unknown Book".into(),
                    year: None,
                    cover_url: None,
                },
                false,
            )
            .await
            .unwrap();
    e.importer
        .match_row(e.actor, real.id, "li_new", manual.id)
        .await
        .unwrap();
    serve_me(
        &e.http,
        &[progress(
            "li_new",
            1800.0,
            false,
            "2026-01-05T10:00:00Z",
            None,
        )],
    );
    assert_eq!(e.c.sync(id).await.unwrap().recorded, 1);
    assert_eq!(e.c.list(e.actor).await.unwrap()[0].waiting.len(), 0);
}

#[tokio::test]
async fn jellyfin_needs_its_user_and_brings_in_the_watched_history() {
    let e = with_user(env()).await;
    let base = "https://jf.example.org";
    let new = NewConnection {
        kind: "jellyfin".into(),
        base_url: base.into(),
        key: "jf-key".into(),
        user: Some("Robin".into()),
    };
    assert!(matches!(
        e.c.create(
            e.actor,
            &NewConnection {
                user: None,
                ..new.clone()
            }
        )
        .await,
        Err(ConnectionError::Invalid { field: "user", .. })
    ));
    e.http.record(
        "GET",
        &format!("{base}/Users"),
        200,
        json!([{"Name": "admin", "Id": "u0"}]).to_string(),
    );
    assert!(matches!(
        e.c.create(e.actor, &new).await,
        Err(ConnectionError::Problem(Problem::UserUnknown))
    ));
    e.http.record(
        "GET",
        &format!("{base}/Users"),
        200,
        json!([{"Name": "robin", "Id": "u1"}]).to_string(),
    );
    let path = |start: usize, limit: usize| {
        format!(
            "{base}{}",
            integrations::connections::jellyfin::played_path("u1", start, limit)
        )
    };
    let page = json!({"TotalRecordCount": 2, "Items": [
        {"Id": "m1", "Name": "Heat", "Type": "Movie", "ProductionYear": 1995,
         "ProviderIds": {"Tmdb": "949"}, "UserData": {"Played": true, "LastPlayedDate": "2025-12-01T20:00:00Z"}},
        {"Id": "e1", "Name": "Pilot", "Type": "Episode", "SeriesId": "s1", "SeriesName": "Station",
         "ParentIndexNumber": 1, "IndexNumber": 1,
         "UserData": {"Played": true, "LastPlayedDate": "2025-11-01T20:00:00Z"}}]});
    e.http.record("GET", &path(0, 1), 200, page.to_string());
    e.http.record("GET", &path(0, 200), 200, page.to_string());
    e.http.record(
        "GET",
        &format!("{base}/Items?userId=u1&ids=s1&fields=ProviderIds"),
        200,
        json!({"Items": [{"Id": "s1", "Name": "Station", "Type": "Series", "ProviderIds": {"Tvdb": "2002"}}]}).to_string(),
    );
    let (c, found) = e.c.create(e.actor, &new).await.unwrap();
    assert_eq!(found.in_progress, 2);
    assert_eq!(c.next_sync_at, None, "Jellyfin is not polled");
    assert!(e.http.requests().iter().all(|r| {
        r.headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "MediaBrowser Token=\"jf-key\"")
    }));
    let dry = e.c.bring_history(e.actor, c.id).await.unwrap();
    let dry = e.importer.run(dry.id).await.unwrap();
    assert_eq!(dry.format, importers::JELLYFIN_FORMAT);
    assert_eq!(
        dry.imported, 2,
        "the movie and the show, by their provider ids"
    );
    assert!(matches!(
        e.c.sync_now(e.actor, c.id).await,
        Err(ConnectionError::Conflict {
            code: "not_polled",
            ..
        })
    ));
}
