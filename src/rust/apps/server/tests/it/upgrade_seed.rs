//! The data of the upgrade seed (`crates/store-pg/tests/fixtures/upgrade-seed.sql`, REL-3):
//! a small household instance written through the server's API and use-cases, so that every
//! table an instance holds data in has rows (the store-pg test `the_seed_has_rows_in_every_
//! table` names a table without). The next release applies the seed to this release's schema
//! and migrates it (`cargo xtask upgrade-test`).
//!
//! Ignored: run it with `KEEP_TEST_DB=1` and `--nocapture`, then `cargo xtask upgrade-seed
//! <the printed database URL>` writes the seed file from it (see the seed's header).
//!
//! The values the upgrade test reads back stay the same in every release's seed: alice's
//! rating 80 of "Heat", the note "signed" of a list item, the play of "Azul" won with 61
//! points, the year 2001 of "Heat".

// the three steps read as scripts, one call after the other; splitting them buys nothing
#![allow(clippy::too_many_lines)]

use std::collections::BTreeMap;
use std::sync::Arc;

use domain::ids::ItemId;
use domain::kind::Status;
use domain::list::Visibility;
use domain::progress::Progress;
use domain::session::Participant;
use domain::user::{Actor, Role};
use serde_json::{Value, json};
use server::{Overrides, Server};

fn repo(p: &str) -> String {
    format!("{}/../../../../{p}", env!("CARGO_MANIFEST_DIR"))
}

struct T {
    base: String,
    http: reqwest::Client,
    srv: Server,
    cfg: config::AppConfig,
}

impl T {
    async fn call(&self, method: &str, path: &str, token: &str, body: Option<Value>) -> Value {
        let method = reqwest::Method::from_bytes(method.as_bytes()).unwrap();
        let mut req = self
            .http
            .request(method.clone(), format!("{}/api/v1{path}", self.base))
            .bearer_auth(token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let r = req.send().await.unwrap();
        let status = r.status().as_u16();
        let text = r.text().await.unwrap_or_default();
        assert!(status < 300, "{method} {path}: {status} {text}");
        serde_json::from_str(&text).unwrap_or(Value::Null)
    }

    async fn sign_up(&self, name: &str) -> (String, Actor) {
        let v: Value = self
            .http
            .post(format!("{}/api/v1/auth/sign-up", self.base))
            .json(&json!({"username": name, "display_name": name,
                "password": "correct horse battery"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let token = v["token"]
            .as_str()
            .unwrap_or_else(|| panic!("sign-up {name}: {v}"))
            .to_string();
        let me = self.call("GET", "/auth/me", &token, None).await;
        let id: uuid::Uuid = me["id"]
            .as_str()
            .unwrap_or_else(|| panic!("/auth/me: {me}"))
            .parse()
            .unwrap();
        let role = if me["role"] == "admin" {
            Role::Admin
        } else {
            Role::Member
        };
        (
            token,
            Actor {
                user_id: domain::ids::UserId(id),
                role,
            },
        )
    }
}

async fn start(db: &str, dir: &std::path::Path) -> T {
    // a brand of its own: the notification texts in the seed name the instance, and the
    // white-label guard keeps the product name out of the tree
    let brand = dir.join("brand");
    std::fs::create_dir_all(&brand).unwrap();
    std::fs::write(
        brand.join("brand.toml"),
        "name = \"Shelf\"\nshort_name = \"Shelf\"\ndefault_locale = \"en\"\n",
    )
    .unwrap();
    let toml = format!(
        "[database]\nurl = \"{db}\"\n[auth]\nsignup = \"open\"\nsecure_cookies = false\n\
         [secrets]\nkey_file = \"{}\"\n[storage]\nbackend = \"fs\"\nfs_root = \"{}\"\n\
         [search]\nbackend = \"postgres\"\n[usage]\nfunnel = true\n\
         [server]\npublic_url = \"https://shelf.example.org\"\n[brand]\ndir = \"{}\"\n",
        dir.join("secrets.key").display(),
        dir.join("blobs").display(),
        brand.display(),
    );
    let cfg = config::AppConfig::from_sources(&toml, Vec::new()).unwrap();
    let srv = Server::build(
        cfg.clone(),
        config::ServerRole::All,
        Overrides {
            registry: None,
            http: Some(Arc::new(testkit::fakes::ReplayHttp::default())),
            search: None,
        },
    )
    .await
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = srv.base_router();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    T {
        base,
        http: reqwest::Client::new(),
        srv,
        cfg,
    }
}

fn totp_code(secret_base32: &str) -> String {
    let secret = totp_rs::Secret::try_from_base32(secret_base32).unwrap();
    totp_rs::Builder::new()
        .with_secret(secret)
        .with_account_name("root")
        .build()
        .unwrap()
        .generate_current()
        .to_string()
}

async fn item(
    app: &app::App,
    kind: &str,
    title: &str,
    attributes: Value,
) -> domain::catalog::CatalogItem {
    app.upsert_catalog_item(app::NewCatalogItem {
        kind: domain::kind::KindId::new(kind).unwrap(),
        title: title.into(),
        original_title: None,
        year: Some(2001),
        description: Some(format!("{title}, a {kind}")),
        external_ids: vec![domain::catalog::ExternalId::new("test", title)],
        attributes,
        cover_url: None,
        popularity: Some(10.0),
    })
    .await
    .unwrap()
}

/// Accounts and what an admin keeps on the instance: sign-in with a password and an
/// authenticator, an invite, a disabled account, a password reset link, an SSO provider
/// with a linked identity, a data source key, a switch and a licence, settings, a template.
async fn instance(t: &T) -> (String, String, Actor, Actor) {
    let (root, _) = t.sign_up("root").await;
    // the admin hears about sign-ups on a webhook: the sign-ups below leave deliveries
    let hook = t
        .call(
            "POST",
            "/notifications/channels",
            &root,
            Some(json!({"name": "Admin hook",
                "config": {"kind": "webhook", "url": "http://127.0.0.1:9/admin", "secret": ""}})),
        )
        .await;
    t.call(
        "PUT",
        "/notifications/subscriptions",
        &root,
        Some(json!({"event": "admin.signup",
            "targets": {"type": "only", "ids": [hook["id"]]}})),
    )
    .await;
    let (alice, a) = t.sign_up("alice").await;
    let (bob, b) = t.sign_up("bob").await;
    let (_, dave) = t.sign_up("dave").await;

    let enrol = t.call("POST", "/auth/totp", &root, None).await;
    let code = totp_code(enrol["secret_base32"].as_str().unwrap());
    t.call(
        "POST",
        "/auth/totp/confirm",
        &root,
        Some(json!({"code": code})),
    )
    .await;

    t.call(
        "PUT",
        "/admin/sources/tmdb/credential",
        &root,
        Some(json!({"fields": {"api_key": "k-1"}})),
    )
    .await;
    t.call(
        "PUT",
        "/admin/sources/igdb/enabled",
        &root,
        Some(json!({"enabled": false})),
    )
    .await;
    t.call(
        "PUT",
        "/admin/sources/tmdb/licence",
        &root,
        Some(json!({"agreement_on_file": true})),
    )
    .await;
    t.call(
        "PUT",
        "/admin/settings",
        &root,
        Some(
            json!({"values": {"mail.host": "mail.example.org", "mail.port": 587,
            "instance.hosting": "home", "instance.language": "en"}}),
        ),
    )
    .await;
    t.call(
        "POST",
        "/admin/invites",
        &root,
        Some(json!({"email": "new@example.org"})),
    )
    .await;
    t.call(
        "PUT",
        &format!("/admin/users/{}/disabled", dave.user_id),
        &root,
        Some(json!({"disabled": true})),
    )
    .await;
    let provider = t
        .call(
            "POST",
            "/admin/oidc/providers",
            &root,
            Some(json!({"slug": "pocket", "display_name": "Pocket ID",
                "issuer": "https://id.example.org", "client_id": "shelf",
                "client_secret": "s3cret"})),
        )
        .await;
    t.call(
        "PUT",
        "/notifications/templates",
        &root,
        Some(json!({"locale": "de", "key": "admin-signup-title",
            "text": "Hallo { $username }"})),
    )
    .await;
    t.call("POST", "/admin/secrets/backup-confirmed", &root, None)
        .await;
    t.call(
        "PUT",
        "/me/credentials/tvdb",
        &bob,
        Some(json!({"fields": {"pin": "5678"}})),
    )
    .await;

    // an identity of the SSO provider, and the ID token of a sign-in through it
    let admin = t.srv.api.admin.as_ref().unwrap();
    let store = auth::pg::PgAuthStore::new(t.srv.pool.clone(), admin.cipher.clone());
    let provider_id: uuid::Uuid = provider["id"]
        .as_str()
        .or_else(|| provider["provider"]["id"].as_str())
        .unwrap_or_else(|| panic!("provider: {provider}"))
        .parse()
        .unwrap();
    auth::AuthStore::link_identity(
        &store,
        &auth::OidcIdentity {
            id: uuid::Uuid::now_v7(),
            issuer: "https://id.example.org".into(),
            subject: "alice-at-pocket".into(),
            user_id: a.user_id,
            provider_id: Some(provider_id),
            sid: Some("sid-1".into()),
            linked_at: chrono::Utc::now(),
            last_claims_hash: Some("claims".into()),
            last_groups: Some(vec!["family".into()]),
        },
    )
    .await
    .unwrap();
    let token_hash: String =
        sqlx::query_scalar("SELECT token_hash FROM auth_sessions WHERE user_id = $1 LIMIT 1")
            .bind(a.user_id.0)
            .fetch_one(&t.srv.pool)
            .await
            .unwrap();
    auth::AuthStore::set_session_secret(
        &store,
        &token_hash,
        auth::SessionSecret::IdToken,
        Some("eyJhbGciOiJub25lIn0.e30."),
    )
    .await
    .unwrap();
    // a one-time password reset link (the shell escape hatch, audited as `cli`)
    server::escape::Escape::open(&t.cfg)
        .await
        .unwrap()
        .reset_password("bob")
        .await
        .unwrap();
    (alice, bob, a, b)
}

/// 1.1.0 (#20, design Q14): a book read with a page total a person set and no edition, and
/// one read in an edition, the position carried over to it.
async fn editions(app: &app::App, alice: Actor) {
    let page = |p: u32, edition| Progress::Paged {
        page: Some(p),
        chapter: None,
        volume: None,
        edition,
    };
    let earthsea = item(
        app,
        "book",
        "A Wizard of Earthsea",
        json!({"authors": ["Ursula K. Le Guin"], "page_count": 183}),
    )
    .await;
    app.add_to_library(alice, earthsea.id, None).await.unwrap();
    app.set_item_page_count(earthsea.id, 205).await.unwrap();
    app.log_progress(alice, earthsea.id, page(80, None), None, None)
        .await
        .unwrap();
    let thorns = item(
        app,
        "book",
        "A Court of Thorns and Roses",
        json!({"authors": ["Sarah J. Maas"], "page_count": 454}),
    )
    .await;
    app.add_to_library(alice, thorns.id, None).await.unwrap();
    app.log_progress(alice, thorns.id, page(200, None), None, None)
        .await
        .unwrap();
    let collectors = app::NewEdition {
        source: "openlibrary".into(),
        external_ids: vec![
            domain::catalog::ExternalId::new("openlibrary", "OL28352792M"),
            domain::catalog::ExternalId::new("isbn", "9781547604173"),
        ],
        title: Some("A Court of Thorns and Roses".into()),
        edition_name: Some("Collector's Edition".into()),
        format: Some(domain::edition::EditionFormat::Hardcover),
        publishers: vec!["Bloomsbury YA".into()],
        year: Some(2019),
        pages: Some(433),
        pages_from: Some("pagination".into()),
        ..app::NewEdition::default()
    };
    app.set_edition(
        alice,
        thorns.id,
        app::EditionChoice::Source(Box::new(collectors)),
        Some(191),
    )
    .await
    .unwrap();
}

/// The library of the seed of v1.0.0 (the upgrade test reads these values back), and what
/// came after: tags, episodes, a watched show, a goal, a game group, a link request, an
/// invite of a person, a title match.
/// 1.1.0 (#11, #14): bob reads titles in German, alice watched "Heat" twice before she logged
/// it, and read "The Dispossessed" to its end and is reading it again.
async fn counts(app: &app::App, alice: Actor, bob: Actor, (movie, book): (ItemId, ItemId)) {
    app.set_content_language(bob, Some("de")).await.unwrap();
    app.set_earlier_passes(alice, movie, 2).await.unwrap();
    let page = |p: u32| Progress::Paged {
        page: Some(p),
        chapter: None,
        volume: None,
        edition: None,
    };
    app.log_progress(alice, book, page(387), None, None)
        .await
        .unwrap();
    app.set_status(alice, book, Status::new(Status::COMPLETED), None)
        .await
        .unwrap();
    app.log_progress(alice, book, Progress::Rewatch, None, None)
        .await
        .unwrap();
    app.log_progress(alice, book, page(120), None, None)
        .await
        .unwrap();
}

/// 1.1.0 (#13, #15, #19): bob watched "The Wire" S1 E1 with his entry "Alice" before it was
/// linked to her; she accepted his link request, adding him to her people (the earlier view
/// waits as an offer); his S1 E2 with her arrived in her log as an automatic copy with its
/// step. Bob does not show alice's sessions, alice is asked by default.
async fn sharing(app: &app::App, alice: Actor, bob: Actor, show: ItemId) {
    let entry = app.create_companion(bob, "Alice").await.unwrap();
    let episode = |n| Progress::Episode {
        season: 1,
        episode: n,
    };
    app.log_view_with(bob, show, episode(1), None, None, vec![entry.id])
        .await
        .unwrap();
    let req = app
        .request_link(bob, entry.id, alice.user_id)
        .await
        .unwrap();
    app.accept_link_adding(alice, req.id, true).await.unwrap();
    app.log_view_with(bob, show, episode(2), None, None, vec![entry.id])
        .await
        .unwrap();
    app.set_receive(bob, entry.id, Some(domain::companion::Receive::Hide))
        .await
        .unwrap();
    app.set_receive_default(alice, domain::companion::Receive::Ask)
        .await
        .unwrap();
}

async fn library(t: &T, alice: Actor, bob: Actor) {
    let app = &t.srv.app;
    let movie = item(app, "movie", "Heat", json!({"genres": ["crime"]})).await;
    let show = item(
        app,
        "show",
        "The Wire",
        json!({"genres": ["drama"], "seasons": [{"number": 1, "episode_count": 2}]}),
    )
    .await;
    let book = item(
        app,
        "book",
        "The Dispossessed",
        json!({"authors": ["Ursula K. Le Guin"], "page_count": 387}),
    )
    .await;
    let game = item(
        app,
        "board_game",
        "Azul",
        json!({"players_min": 2, "players_max": 4, "mechanics": ["tile placement"]}),
    )
    .await;
    for i in [movie.id, show.id, book.id, game.id] {
        app.add_to_library(alice, i, None).await.unwrap();
    }
    app.add_to_library(bob, movie.id, None).await.unwrap();
    editions(app, alice).await;
    counts(app, alice, bob, (movie.id, book.id)).await;
    app.log_progress(alice, movie.id, Progress::Finished, None, None)
        .await
        .unwrap();
    app.log_progress(bob, movie.id, Progress::Finished, None, None)
        .await
        .unwrap();
    app.rate(
        alice,
        movie.id,
        Some(domain::library::Rating::new(80).unwrap()),
        None,
    )
    .await
    .unwrap();
    app.write_review(alice, movie.id, "Tense.", false, None)
        .await
        .unwrap();
    app.set_notes(alice, movie.id, Some("with dad".into()), None)
        .await
        .unwrap();
    app.add_tag(alice, book.id, "to buy").await.unwrap();
    let list = app
        .create_list(alice, "Owned", None, Visibility::Private)
        .await
        .unwrap();
    app.add_to_list(alice, list.id, game.id, None)
        .await
        .unwrap();
    app.add_to_list(alice, list.id, book.id, Some("signed".into()))
        .await
        .unwrap();
    let me: domain::user::User = app::ports::UserRepo::get(&*app.repos.users, alice.user_id)
        .await
        .unwrap()
        .unwrap();
    let anna = app.create_companion(alice, "Anna").await.unwrap();
    let mut winner = Participant::new(me.self_companion);
    winner.winner = true;
    winner.score = Some(61.0);
    app.log_session(
        alice,
        app::NewSession::new(game.id, vec![winner, Participant::new(anna.id)]),
    )
    .await
    .unwrap();
    let jonas = app.create_companion(alice, "Jonas").await.unwrap();
    app.create_game_group(
        alice,
        app::GameGroupInput {
            name: "Fridays".into(),
            members: vec![anna.id, jonas.id],
        },
    )
    .await
    .unwrap();
    app.set_goal(
        alice,
        app::NewGoal {
            year: 2026,
            group: Some(domain::kind::KindGroup::Watch),
            metric: domain::goal::GoalMetric::Completions,
            target: 12,
        },
    )
    .await
    .unwrap();
    app.store_episodes(
        show.id,
        &[app::SeasonFetch {
            key: app::SeasonKey {
                number: 1,
                episode_count: 2,
                air_date: None,
            },
            connector: "tmdb".into(),
            // 1.1.0 (#10): names per language, the second episode without a German one
            languages: vec!["en".into(), "de".into()],
            wanted: None,
            // 1.2.0 (#12 B): the season's own name, none in German
            names: [
                ("en".to_string(), "The First Watch".to_string()),
                ("de".to_string(), "Staffel 1".to_string()),
            ]
            .into_iter()
            .collect(),
            episodes: (1..=2)
                .map(|n| {
                    let mut titles = std::collections::BTreeMap::new();
                    titles.insert("en".to_string(), format!("Episode name {n}"));
                    if n == 1 {
                        titles.insert("de".to_string(), "Folgenname 1".to_string());
                    }
                    domain::catalog::CatalogEpisode {
                        season: 1,
                        number: n,
                        air_date: None,
                        runtime_minutes: Some(58),
                        titles,
                    }
                })
                .collect(),
        }],
    )
    .await
    .unwrap();
    language(app, alice, show.id).await;
    lists_and_plans(app, alice, bob, (movie.id, game.id)).await;
    app.watch_item(alice, show.id).await.unwrap();
    let ben = app.create_companion(alice, "Bob at work").await.unwrap();
    app.request_link(alice, ben.id, bob.user_id).await.unwrap();
    let carla = app.create_companion(alice, "Carla").await.unwrap();
    app.promote_companion(alice, carla.id, Some("carla@example.org".into()))
        .await
        .unwrap();
    // after alice's own request to bob, which stays pending: accepting bob's adds him
    sharing(app, alice, bob, show.id).await;
    store_pg::PgStore::new(t.srv.pool.clone())
        .log_catalog_match(&book, "openlibrary", "OL1W")
        .await
        .unwrap();
}

/// What a member keeps besides the library: a notification channel and a subscription, an
/// integration, an import, the usage beacon; and what the instance counts and caches on
/// its own (search documents, statistics, job schedules, source counters, probes).
async fn the_rest(t: &T, alice_token: &str, bob_token: &str) {
    let hook = t
        .call(
            "POST",
            "/notifications/channels",
            alice_token,
            Some(json!({"name": "Automation",
                "config": {"kind": "webhook", "url": "http://127.0.0.1:9/in", "secret": ""}})),
        )
        .await;
    let hook_id = hook["id"].as_str().unwrap().to_string();
    let events = t
        .call("GET", "/notifications/events", alice_token, None)
        .await;
    let event = events[0]["id"].as_str().unwrap().to_string();
    t.call(
        "PUT",
        "/notifications/subscriptions",
        alice_token,
        Some(json!({"event": event, "targets": {"type": "only", "ids": [hook_id]}})),
    )
    .await;
    t.call(
        "POST",
        "/integrations",
        alice_token,
        Some(json!({"name": "Home script"})),
    )
    .await;
    connection(t, alice_token).await;
    podcast_sync(t, alice_token).await;
    tasks_and_tokens(t, alice_token).await;
    sheets(t, alice_token).await;
    let bytes = std::fs::read(repo(
        "src/rust/crates/testkit/fixtures/import/legacy/export.json",
    ))
    .unwrap();
    // alice tries an export as a dry run, bob imports his for real (the rows of an import)
    for (token, dry_run) in [(alice_token, true), (bob_token, false)] {
        let r = t
            .http
            .post(format!(
                "{}/api/v1/imports?format=legacy-json&dry_run={dry_run}",
                t.base
            ))
            .bearer_auth(token)
            .body(bytes.clone())
            .send()
            .await
            .unwrap();
        let status = r.status().as_u16();
        let text = r.text().await.unwrap_or_default();
        assert_eq!(status, 202, "{text}");
        let import: Value = serde_json::from_str(&text).unwrap();
        let importer = t.srv.api.importer.as_ref().unwrap();
        importer
            .run(import["id"].as_str().unwrap().parse().unwrap())
            .await
            .unwrap();
    }
    t.call(
        "POST",
        "/usage/funnel",
        alice_token,
        Some(
            json!({"events": [{"flow": "next_step", "outcome": "logged", "taps": "1",
            "time": "lt2s"}]}),
        ),
    )
    .await;
    t.call("GET", "/stats/totals", alice_token, None).await;
    t.call("GET", "/stats/compare", alice_token, None).await;

    // what the worker and the source client keep on their own
    t.srv.schedule_admin_jobs().await;
    server::escape::index_now(&t.srv.pool, t.srv.search.clone())
        .await
        .unwrap();
    let mut hours = BTreeMap::new();
    hours.insert(chrono::Utc::now().timestamp() / 3600, (3_u64, 1_u64));
    let mut deltas = std::collections::HashMap::new();
    deltas.insert(
        "tmdb".to_string(),
        catalog_core::ConnectorStats {
            hours,
            marks: catalog_core::StatsMarks {
                last_ok_at: Some(chrono::Utc::now()),
                ..Default::default()
            },
        },
    );
    catalog_core::StatsStore::add(
        &catalog_core::pg::PgSourceStats::new(t.srv.pool.clone()),
        &deltas,
    )
    .await
    .unwrap();
    catalog_core::pg::PgPace::new(t.srv.pool.clone())
        .reserve("openlibrary", std::time::Duration::from_secs(1))
        .await
        .unwrap();
    let admin = t.srv.api.admin.as_ref().unwrap();
    auth::admin::AdminStore::put_probes(
        &*admin.store,
        &[auth::admin::ProbeRow {
            id: "tmdb".into(),
            status: "ok".into(),
            detail: "200".into(),
            args: BTreeMap::new(),
            checked_at: chrono::Utc::now(),
        }],
    )
    .await
    .unwrap();
    assets::index::ObjectIndex::bump_ops(
        &assets::pg::PgObjectIndex::new(t.srv.pool.clone()),
        chrono::Utc::now().date_naive(),
        assets::index::OpCounts {
            puts: 1,
            gets: 2,
            deletes: 0,
            egress_bytes: 1024,
        },
    )
    .await
    .unwrap();
    // a cover picture of a data source, registered for download
    t.srv
        .assets
        .register(
            assets::AssetKind::Cover,
            "https://image.tmdb.org/t/p/w500/heat.jpg",
            "tmdb",
            assets::FetchPriority::Library,
        )
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "writes the data of the upgrade seed; see the module"]
async fn write_the_upgrade_seed() {
    let Some(db) = store_pg::testing::fresh_db_url().await else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("seed-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let t = start(&db, &dir).await;
    let (alice_token, bob_token, alice, bob) = instance(&t).await;
    library(&t, alice, bob).await;
    the_rest(&t, &alice_token, &bob_token).await;
    let empty: Vec<String> = store_pg::schema::contents(&t.srv.pool)
        .await
        .unwrap()
        .lines()
        .filter(|l| l.split(' ').nth(1) == Some("0"))
        .map(|l| l.split(' ').next().unwrap_or_default().to_string())
        .collect();
    println!("tables without rows: {empty:?}");
    println!("seed database: {db} (kept only with KEEP_TEST_DB=1)");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Alice's connected Audiobookshelf server (1.2.0, migration 0006): its sealed key, a sync
/// cursor, one linked book and one waiting on the list. Written through the store: the seed
/// server has no Audiobookshelf to test the key against.
async fn connection(t: &T, alice_token: &str) {
    use integrations::connections::{
        Connection, ConnectionKind, ConnectionState, ConnectionStore as _, Link, LinkState,
    };
    let me = t.call("GET", "/auth/me", alice_token, None).await;
    let user = domain::ids::UserId(me["id"].as_str().unwrap().parse().unwrap());
    let store = integrations::connections_pg::PgConnectionStore::new(t.srv.pool.clone());
    let now = chrono::Utc::now();
    let id = uuid::Uuid::now_v7();
    let cipher = &t.srv.api.admin.as_ref().unwrap().cipher;
    let row = id.to_string();
    let sealed = cipher.seal(
        app::ports::SecretSlot {
            purpose: integrations::connections::CONNECTION_PURPOSE,
            row: &row,
            field: "key",
        },
        b"abs-seed-key",
    );
    store
        .insert(
            &Connection {
                id,
                user,
                kind: ConnectionKind::Audiobookshelf,
                base_url: "https://abs.example.org".into(),
                remote_user: None,
                state: ConnectionState::Active,
                cursor: json!({"last_update": 1_767_265_200_000_i64}),
                next_sync_at: Some(now),
                failures: 0,
                last_sync_at: None,
                last_error: None,
                last_recorded: 0,
                last_title: None,
                history_import: None,
                created_at: now,
                updated_at: now,
            },
            &sealed,
        )
        .await
        .unwrap();
    for (remote, state) in [
        ("li_seed_1", LinkState::Waiting),
        ("li_seed_2", LinkState::Ignored),
    ] {
        store
            .put_link(&Link {
                connection_id: id,
                remote_id: remote.into(),
                state,
                item_id: None,
                remote: json!({"title": "Quiet Harbour", "authors": ["Robin Reed"], "year": 2014}),
                last: json!({"seen": {}}),
                updated_at: now,
            })
            .await
            .unwrap();
    }
}

/// 1.2.0, package G (migration 0007): the show's titles in other languages and an alternative
/// title (DEC-953), alice's own title for its first season (DEC-956), a view with its
/// language (DEC-957), and the instance language (DEC-958).
async fn language(app: &app::App, alice: Actor, show: ItemId) {
    app.store_item_titles(
        show,
        "tmdb",
        &[
            domain::catalog::ItemTitle::translation("de", "DE", "Die Wire"),
            domain::catalog::ItemTitle::translation("fr", "FR", ""),
            domain::catalog::ItemTitle::alternative("", "US", "The Wire: Baltimore"),
        ],
    )
    .await
    .unwrap();
    app.add_own_title(alice, show, "Baltimore Show", Some(1))
        .await
        .unwrap();
    app.log_progress_in(
        alice,
        show,
        (
            domain::progress::Progress::Episode {
                season: 1,
                episode: 2,
            },
            None,
            None,
        ),
        None,
        Some("de".into()),
    )
    .await
    .unwrap();
}

/// 1.2.0, package H (migration 0008): a numbered list with an optional item, bob's saved copy
/// of it, an imported list with an unresolved row (DEC-959), a list made from a film series
/// (DEC-960), a stored suggestion and a dismissal (DEC-964), alice's calendar feed (DEC-963)
/// and a release date the notice job saw (DEC-962).
async fn lists_and_plans(
    app: &app::App,
    alice: Actor,
    bob: Actor,
    (movie, game): (ItemId, ItemId),
) {
    let saga = app
        .create_list_with(
            alice,
            app::NewList {
                name: "Saga".into(),
                description: Some("in order".into()),
                numbered: true,
                origin: None,
                items: vec![
                    (movie, None, false),
                    (game, Some("side quest".into()), true),
                ],
                unresolved: Vec::new(),
            },
        )
        .await
        .unwrap();
    app.update_list(alice, saga.id, None, None, Some(Visibility::Instance))
        .await
        .unwrap();
    app.copy_list(bob, saga.id).await.unwrap();
    let file = domain::list::ListFile {
        format: domain::list::LIST_FILE_FORMAT.into(),
        version: domain::list::LIST_FILE_VERSION,
        name: "From a friend".into(),
        description: None,
        numbered: false,
        items: vec![
            domain::list::ListFileItem {
                ids: vec!["test:Heat".into()],
                kind: "movie".into(),
                title: "Heat".into(),
                year: Some(2001),
                note: None,
                optional: false,
            },
            domain::list::ListFileItem {
                ids: vec!["tmdb:999999".into()],
                kind: "movie".into(),
                title: "A Lost Film".into(),
                year: Some(1950),
                note: Some("ask grandpa".into()),
                optional: true,
            },
        ],
    };
    app.import_list_file(bob, &file).await.unwrap();
    let dune = item(
        app,
        "movie",
        "Dune Three",
        json!({"release_date": "2030-12-18", "collection": {"id": "726871", "name": "Dune Collection"}}),
    )
    .await;
    app.create_list_with(
        alice,
        app::NewList {
            name: "Dune Collection".into(),
            description: None,
            numbered: true,
            origin: Some(domain::list::ListOrigin::TmdbCollection {
                id: "726871".into(),
            }),
            items: vec![(dune.id, None, false)],
            unresolved: Vec::new(),
        },
    )
    .await
    .unwrap();
    app.add_to_library(alice, dune.id, None).await.unwrap();
    let now = chrono::Utc::now();
    app.repos
        .plan
        .see_release_dates(now.date_naive(), now)
        .await
        .unwrap();
    let ronin = item(app, "movie", "Ronin", json!({})).await;
    let collateral = item(app, "movie", "Collateral", json!({})).await;
    app.repos
        .plan
        .put_suggestions(
            alice.user_id,
            &[app::ports::Suggestion {
                item: ronin.id,
                seed: movie,
                seed_rating: 80,
                rank: 0,
                fetched_at: now,
            }],
        )
        .await
        .unwrap();
    app.repos
        .plan
        .set_dismissed(alice.user_id, collateral.id, true, now)
        .await
        .unwrap();
    app.repos
        .plan
        .set_calendar_feed(
            alice.user_id,
            Some(&app.ids.hash_token("seed-calendar")),
            now,
        )
        .await
        .unwrap();
}

/// Alice's podcast sync (1.2.0, migration 0009, #37): a device password and its login
/// session, AntennaPod's device, two subscriptions (one matched to a podcast, one waiting),
/// episode actions (a listened play logged as an episode, a download), the shared feed
/// lookup and an episode key. The seed server has no Podcast Index: the podcast and its key
/// are written through the store.
async fn podcast_sync(t: &T, alice_token: &str) {
    use integrations::gpodder::{
        DeviceUpdate, FeedState, GpodderStore as _, KeyCandidate, SubscriptionChanges,
    };
    const FEED: &str = "https://feeds.example.org/night-signals.xml";
    let me = t.call("GET", "/auth/me", alice_token, None).await;
    let user = domain::ids::UserId(me["id"].as_str().unwrap().parse().unwrap());
    let person = t.srv.app.user(user).await.unwrap();
    let actor = Actor {
        user_id: user,
        role: person.role,
    };
    let g = &t.srv.api.podcast_sync.as_ref().unwrap().sync;
    let store = integrations::gpodder_pg::PgGpodderStore::new(t.srv.pool.clone());
    let now = chrono::Utc::now();
    let podcast = item(
        &t.srv.app,
        "podcast",
        "Night Signals",
        json!({"feed_url": FEED, "language": "en"}),
    )
    .await;
    store.put_feed_item(FEED, podcast.id).await.unwrap();
    store
        .add_episode_keys(
            podcast.id,
            &[KeyCandidate {
                media_url: "https://media.example.org/ns/1.mp3".into(),
                guid: Some("ns-1".into()),
                season: None,
                number: None,
            }],
        )
        .await
        .unwrap();
    store.set_episodes_fetched(podcast.id, now).await.unwrap();
    let (_, key) = g.create_password(actor, "Pixel").await.unwrap();
    let (signed, password) = g
        .check_basic(&person.username, &person.username, &key)
        .await
        .unwrap();
    g.login(signed, password).await.unwrap();
    g.update_device(
        user,
        "pixel",
        DeviceUpdate {
            caption: Some("AntennaPod on Pixel".into()),
            kind: Some("mobile".into()),
        },
    )
    .await
    .unwrap();
    g.upload_subscriptions(
        user,
        "pixel",
        SubscriptionChanges {
            add: vec![FEED.into(), "https://feeds.example.org/unknown.xml".into()],
            remove: Vec::new(),
        },
    )
    .await
    .unwrap();
    store
        .set_feed(user, FEED, FeedState::Linked, Some(podcast.id), now)
        .await
        .unwrap();
    let actions = json!([
        {"podcast": FEED, "episode": "https://media.example.org/ns/1.mp3", "guid": "ns-1",
         "device": "pixel", "action": "play", "timestamp": "2026-12-27T21:00:00",
         "started": 0, "position": 1790, "total": 1800},
        {"podcast": FEED, "episode": "https://media.example.org/ns/2.mp3",
         "device": "pixel", "action": "download", "timestamp": "2026-12-27T20:00:00"}
    ]);
    g.upload_actions(user, actions.to_string().as_bytes())
        .await
        .unwrap();
    g.process(user).await.unwrap();
}

/// Migration 0010 (1.2.0): a finished dry run of `reindex` from the shell (#34) and alice's
/// read-only access token (#38).
async fn tasks_and_tokens(t: &T, alice_token: &str) {
    use jobs::tasks::{NewRun, RunActor, RunState, Task, TaskArgs};
    let run = t
        .srv
        .queue
        .start_task(
            NewRun {
                task: Task::Reindex,
                args: TaskArgs::default(),
                apply: false,
                dry_run_of: None,
                actor: RunActor::Cli,
            },
            false,
        )
        .await
        .unwrap();
    t.srv
        .queue
        .finish_task(
            run.id,
            RunState::Done,
            Some(json!({"counts": {"documents": 12}, "report": "would queue 12 documents"})),
            None,
        )
        .await
        .unwrap();
    let me = t.call("GET", "/auth/me", alice_token, None).await;
    let user = domain::ids::UserId(me["id"].as_str().unwrap().parse().unwrap());
    t.srv
        .api
        .auth
        .create_access_token(user, "Dashboard", false, None)
        .await
        .unwrap();
}

/// Score sheets and a campaign (1.2.0, migration 0011, #28): the example sheet of the user
/// guide (a co-op grid with modules and a formula) in two versions, the first frozen by a
/// play of "Azul" scored with it; a campaign sheet followed by a game group with that play.
async fn sheets(t: &T, alice_token: &str) {
    let file: Value = serde_json::from_str(
        &std::fs::read_to_string(repo(
            "docs/modules/ROOT/attachments/score-sheet-example.json",
        ))
        .unwrap(),
    )
    .unwrap();
    let library = t.call("GET", "/library?limit=50", alice_token, None).await;
    let game = library["items"]
        .as_array()
        .and_then(|l| l.iter().find(|r| r["item"]["title"] == "Azul"))
        .map(|r| r["item"]["id"].as_str().unwrap().to_string())
        .unwrap();
    let sheet = t
        .call(
            "POST",
            "/score-sheets",
            alice_token,
            Some(
                json!({"item_id": game, "definition": file["sheet"], "cc0": true, "note": "first"}),
            ),
        )
        .await;
    let sheet_id = sheet["summary"]["id"].as_str().unwrap().to_string();
    let anna = t
        .call(
            "POST",
            "/companions",
            alice_token,
            Some(json!({"name": "Sheet Anna"})),
        )
        .await;
    let group = t
        .call(
            "POST",
            "/game-groups",
            alice_token,
            Some(json!({"name": "Sheet table", "members": [anna["id"]]})),
        )
        .await;
    let me = t.call("GET", "/companions", alice_token, None).await;
    let me = me
        .as_array()
        .and_then(|l| l.iter().find(|c| c["is_self"] == true))
        .map(|c| c["id"].clone())
        .unwrap();
    let run = t
        .call(
            "POST",
            "/score-sheets",
            alice_token,
            Some(json!({"item_id": game, "cc0": true, "definition": {
                "kind": "campaign", "default_language": "en", "name": {"en": "Seed run"},
                "campaign": {
                    "ladder": {"rows": [{"at": 0, "label": {"en": "0-99"}, "steps": 1},
                                        {"at": 140, "label": {"en": "140"}, "steps": 4}]},
                    "track": {"start": "s", "stations": [{"key": "s", "label": {"en": "Start"}},
                        {"key": "a", "label": {"en": "First"}, "unlocks": [{"type": "module", "key": "extra_a"}]}],
                        "paths": [{"from": "s", "to": "a", "steps": 3}]},
                    "checklist": [{"key": "g", "label": {"en": "Group"}, "items": [{"key": "i", "label": {"en": "Item"}}]}]
                }
            }})),
        )
        .await;
    let campaign = t
        .call(
            "POST",
            "/campaigns",
            alice_token,
            Some(
                json!({"sheet_id": run["summary"]["id"], "game_sheet_id": sheet_id,
                "group_id": group["id"], "name": "Seed campaign", "started_on": "2026-01-01"}),
            ),
        )
        .await;
    t.call(
        "POST",
        &format!("/items/{game}/plays"),
        alice_token,
        Some(json!({
            "players": [{"companion_id": me}, {"companion_id": anna["id"]}],
            "game_group_id": group["id"],
            "sheet": {"sheet_id": sheet_id, "version": 1, "inputs": {"modules": ["extra_d"],
                "table": {"goals_red": 30, "flags_red": 12, "line_length": 9}}}
        })),
    )
    .await;
    // a change of the used version: version 2
    let mut renamed = file["sheet"].clone();
    renamed["name"]["en"] = json!("Example, renamed");
    t.call(
        "PUT",
        &format!("/score-sheets/{sheet_id}"),
        alice_token,
        Some(json!({"definition": renamed, "note": "renamed"})),
    )
    .await;
    t.call(
        "PATCH",
        &format!("/campaigns/{}", campaign["id"].as_str().unwrap()),
        alice_token,
        Some(json!({"path": 0, "step": 1})),
    )
    .await;
    t.call(
        "PATCH",
        &format!("/campaigns/{}", campaign["id"].as_str().unwrap()),
        alice_token,
        Some(json!({"item": "i", "ticked": true})),
    )
    .await;
}
