//! #32: every background job is safe to run twice. Jobs are at least once (DEC-844): a job
//! runs again when its lease lapses while the first worker still runs, or after a crash.
//! [`RUNS_TWICE`] names, for every job kind a worker handles, the test that runs it twice;
//! a new kind that is not in it fails [`every_job_kind_has_a_runs_twice_test`].

use std::sync::Arc;

use app::NewCatalogItem;
use domain::catalog::ExternalId;
use domain::kind::KindId;
use domain::user::{Actor, Role};
use serde_json::json;
use server::escape::Escape;
use server::{Overrides, Server};

/// Where a job kind is run twice.
enum Proof {
    /// [`the_simple_jobs_run_twice_in_a_row_and_at_once`], with a reason it is safe.
    Here(&'static str),
    /// A test of its own (`crate::path::test`).
    Test(&'static str),
}

/// Every job kind a worker handles, and the test that runs it twice.
const RUNS_TWICE: &[(&str, Proof)] = &[
    (
        "admin.audit_retention",
        Proof::Here("deletes rows past a date: a second run finds none"),
    ),
    (
        "admin.probes",
        Proof::Here("writes the health rows anew: the last run's answer stays"),
    ),
    (
        "admin.task.apply",
        Proof::Test("tasks::every_task_applies_twice"),
    ),
    (
        "admin.task.dry_run",
        Proof::Test("tasks::every_task_applies_twice (a dry run writes only its run record)"),
    ),
    (
        "assets.fetch",
        Proof::Here(
            "content addressed: a second fetch stores the same objects or marks the same failure",
        ),
    ),
    (
        "catalog.dates_refresh",
        Proof::Here("only queues; the queue holds one refresh per item (dedupe key)"),
    ),
    (
        "catalog.episode_names",
        Proof::Here("only queues; the queue holds one job per show (dedupe key)"),
    ),
    (
        "catalog.episodes",
        Proof::Here("replaces the stored seasons with the source's answer"),
    ),
    (
        "catalog.refresh",
        Proof::Test("run_twice::two_refreshes_at_once_pin_the_cover_once"),
    ),
    (
        "catalog.retention",
        Proof::Here("refreshes or purges what is past the age: a second run finds nothing"),
    ),
    (
        "gpodder.process",
        Proof::Test(
            "integrations tests gpodder::two_runs_at_once_log_each_episode_once, gpodder_pg::the_sync_runs_on_postgres (two runs at once), gpodder_pg::numbers_are_given_once_by_two_runs_at_once",
        ),
    ),
    (
        "import.run",
        Proof::Test(
            "importers tests generic::import_run_runs_twice, pg::two_runs_of_an_import_at_once_handle_each_row_once",
        ),
    ),
    (
        "integrations.sync",
        Proof::Test(
            "connections::two_syncs_at_once_record_each_step_once, integrations tests connections::a_second_run_while_one_holds_the_connection_does_nothing",
        ),
    ),
    (
        "integrations.sync_due",
        Proof::Here("only queues; the queue holds one sync per connection (dedupe key)"),
    ),
    (
        "notify.deliver",
        Proof::Test("notify tests engine::two_runs_of_a_delivery_send_it_once (DEC-860)"),
    ),
    (
        "notify.digest",
        Proof::Test("notify tests engine::two_runs_of_a_digest_send_it_once (DEC-860)"),
    ),
    (
        "release.notices",
        Proof::Test(
            "upcoming::coming_up_the_calendar_feed_and_the_notices_of_the_day (two runs at once, one notice)",
        ),
    ),
    (
        "secrets.rewrap",
        Proof::Test("run_twice::rewrap_twice_writes_one_audit_row"),
    ),
    (
        "storage.evict",
        Proof::Here("evicts down to the budget: a second run is under it"),
    ),
    (
        "suggestions.refresh",
        Proof::Test(
            "upcoming::suggestions_are_fetched_by_the_job_and_kept_per_person (a second run stores the same rows)",
        ),
    ),
    (
        "usage.funnel_daily",
        Proof::Test("usage::usage_funnel_daily_runs_twice"),
    ),
];

fn repo(p: &str) -> String {
    format!("{}/../../../../{p}", env!("CARGO_MANIFEST_DIR"))
}

fn toml(db: &str, secrets: &str) -> String {
    format!(
        "[database]\nurl = \"{db}\"\n[secrets]\n{secrets}\n[storage]\nbackend = \"memory\"\n\
         [search]\nbackend = \"postgres\"\n[brand]\ndir = \"{}\"\n[auth]\nsignup = \"open\"\n\
         secure_cookies = false\n",
        repo("config/brand/default")
    )
}

async fn build(cfg: config::AppConfig, http: Arc<testkit::fakes::ReplayHttp>) -> Server {
    Server::build(
        cfg,
        config::ServerRole::All,
        Overrides {
            registry: Some(catalog_core::Registry::default()),
            http: Some(http),
            search: None,
        },
    )
    .await
    .unwrap()
}

async fn start() -> Option<(Server, Arc<testkit::fakes::ReplayHttp>)> {
    let db = store_pg::testing::fresh_db_url().await?;
    let cfg = config::AppConfig::from_sources(&toml(&db, "ephemeral = true"), Vec::new()).unwrap();
    let http = Arc::new(testkit::fakes::ReplayHttp::default());
    Some((build(cfg, http.clone()).await, http))
}

fn job(kind: &str, payload: serde_json::Value) -> jobs::Job {
    jobs::Job {
        id: uuid::Uuid::now_v7(),
        lane: app::ports::Lane::BackgroundRefresh,
        kind: kind.into(),
        payload,
        dedupe_key: None,
        attempts: 1,
        max_attempts: 5,
    }
}

/// Run `kind`'s handler once and then twice at the same time; every run succeeds.
async fn twice(srv: &Server, kind: &str, payload: &serde_json::Value) {
    let handler = srv.worker().handler(kind).unwrap();
    let j = job(kind, payload.clone());
    handler
        .run(&j)
        .await
        .unwrap_or_else(|e| panic!("{kind}: {e}"));
    let (a, b) = tokio::join!(handler.run(&j), handler.run(&j));
    a.unwrap_or_else(|e| panic!("{kind}, two at once: {e}"));
    b.unwrap_or_else(|e| panic!("{kind}, two at once: {e}"));
}

/// A library show (an item in robin's library) with a cover address of a source.
async fn library_item(srv: &Server, cover: &str) -> domain::catalog::CatalogItem {
    let item = srv
        .app
        .upsert_catalog_item(NewCatalogItem {
            kind: KindId::new("movie").unwrap(),
            title: "Film".into(),
            original_title: None,
            year: None,
            description: None,
            external_ids: vec![ExternalId::new("stub", "1")],
            attributes: json!({}),
            cover_url: Some(cover.into()),
            popularity: None,
        })
        .await
        .unwrap();
    let robin = srv
        .app
        .register_user("robin", "Robin", None, Role::Member)
        .await
        .unwrap();
    let actor = Actor {
        user_id: robin.id,
        role: robin.role,
    };
    srv.app.add_to_library(actor, item.id, None).await.unwrap();
    item
}

async fn count(srv: &Server, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&srv.pool).await.unwrap()
}

#[tokio::test]
async fn every_job_kind_has_a_runs_twice_test() {
    let Some((srv, _)) = start().await else {
        return;
    };
    let listed: Vec<&str> = RUNS_TWICE.iter().map(|(kind, _)| *kind).collect();
    let mut sorted = listed.clone();
    sorted.sort_unstable();
    assert_eq!(listed, sorted, "keep the list sorted");
    let kinds = srv.worker().kinds();
    let missing: Vec<&String> = kinds
        .iter()
        .filter(|k| !listed.contains(&k.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "job kinds without a runs-twice test: {missing:?}. Make the job safe to run twice \
         (claim before the effect, DEC-860) and name its test in RUNS_TWICE"
    );
    let gone: Vec<&&str> = listed
        .iter()
        .filter(|k| !kinds.iter().any(|x| x == *k))
        .collect();
    assert!(
        gone.is_empty(),
        "listed but no worker handles them: {gone:?}"
    );
    for (kind, proof) in RUNS_TWICE {
        let (Proof::Here(why) | Proof::Test(why)) = proof;
        assert!(!why.is_empty(), "{kind}");
    }
}

/// The kinds marked [`Proof::Here`]: once, then twice at the same time, on Postgres.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_simple_jobs_run_twice_in_a_row_and_at_once() {
    let Some((srv, http)) = start().await else {
        return;
    };
    let cover = "https://img.example/gone.jpg";
    http.record("GET", cover, 404, Vec::<u8>::new());
    let item = library_item(&srv, cover).await;
    let asset = srv
        .assets
        .register(
            assets::AssetKind::Cover,
            cover,
            "stub",
            assets::FetchPriority::Library,
        )
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO admin_audit (id, at, actor_kind, action) VALUES
         (gen_random_uuid(), now() - interval '400 days', 'system', 'old.row')",
    )
    .execute(&srv.pool)
    .await
    .unwrap();

    for (kind, proof) in RUNS_TWICE {
        if !matches!(proof, Proof::Here(_)) {
            continue;
        }
        let payload = match *kind {
            "assets.fetch" => json!({"asset_id": asset.id}),
            "catalog.episodes" => json!({"item_id": item.id.0}),
            _ => json!({}),
        };
        twice(&srv, kind, &payload).await;
    }
    assert_eq!(
        count(
            &srv,
            "SELECT count(*) FROM admin_audit WHERE action = 'old.row'"
        )
        .await,
        0
    );
    let fetched: (bool, i32) = sqlx::query_as("SELECT failed, pins FROM assets WHERE id = $1")
        .bind(asset.id)
        .fetch_one(&srv.pool)
        .await
        .unwrap();
    assert_eq!(
        fetched,
        (true, 0),
        "a 404 marks the asset failed, every time alike"
    );
}

/// `catalog.refresh` twice at the same time on a library item without a cover asset: the
/// item gets one asset and the asset one pin, so it can be evicted once the item leaves
/// every library. Pins at the same time all count.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_refreshes_at_once_pin_the_cover_once() {
    let Some((srv, _)) = start().await else {
        return;
    };
    let item = library_item(&srv, "https://img.example/a.jpg").await;
    let handler = srv.worker().handler(app::REFRESH_JOB).unwrap();
    let j = job(app::REFRESH_JOB, json!({"item_id": item.id.0}));
    let (a, b) = tokio::join!(handler.run(&j), handler.run(&j));
    a.unwrap();
    b.unwrap();
    handler.run(&j).await.unwrap();
    let cover = srv.app.catalog_item(item.id).await.unwrap().cover_asset;
    let cover = uuid::Uuid::parse_str(&cover.expect("the item has its cover asset")).unwrap();
    let pins = |id: uuid::Uuid| {
        let pool = srv.pool.clone();
        async move {
            sqlx::query_scalar::<_, i32>("SELECT pins FROM assets WHERE id = $1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(pins(cover).await, 1);
    assert_eq!(count(&srv, "SELECT count(*) FROM assets").await, 1);

    let pins_at_once = (0..20).map(|_| srv.assets.pin(cover));
    for r in futures::future::join_all(pins_at_once).await {
        r.unwrap();
    }
    assert_eq!(pins(cover).await, 21, "twenty pins at once all count");
    let unpins_at_once = (0..25).map(|_| srv.assets.unpin(cover));
    for r in futures::future::join_all(unpins_at_once).await {
        r.unwrap();
    }
    assert_eq!(pins(cover).await, 0, "never below zero");
}

/// `secrets.rewrap` twice: the first run moves the values and writes the audit row, the
/// second finds nothing and writes none. A value no loaded key opens ("locked") writes no
/// row night after night; it stays in the attention block of Admin > Security.
#[tokio::test]
async fn rewrap_twice_writes_one_audit_row() {
    let Some(db) = store_pg::testing::fresh_db_url().await else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("rewrap-{}", uuid::Uuid::now_v7()));
    let key_file = dir.join("secrets.key");
    let secrets = format!("key_file = \"{}\"", key_file.display());
    let cfg = config::AppConfig::from_sources(&toml(&db, &secrets), Vec::new()).unwrap();
    let srv = build(cfg.clone(), Arc::new(testkit::fakes::ReplayHttp::default())).await;
    // a value on key v1, then v2 becomes the active key
    let fields = [("api_key".to_string(), "tmdb-key-value".to_string())].into();
    srv.api
        .admin
        .as_ref()
        .unwrap()
        .store
        .put_credential("tmdb", None, &fields, None, chrono::Utc::now(), None)
        .await
        .unwrap();
    assert_eq!(
        Escape::open(&cfg)
            .await
            .unwrap()
            .secrets_rotate()
            .await
            .unwrap(),
        2
    );
    api::admin::reload_keys(&srv.api).await.unwrap();

    let rows = || {
        count(
            &srv,
            "SELECT count(*) FROM admin_audit WHERE action = 'secrets.rewrapped'",
        )
    };
    let handler = srv.worker().handler("secrets.rewrap").unwrap();
    let j = job("secrets.rewrap", json!({}));
    handler.run(&j).await.unwrap();
    assert_eq!(rows().await, 1);
    handler.run(&j).await.unwrap();
    assert_eq!(rows().await, 1, "nothing left to move: no row");

    // a value on a key version nobody has (99): locked, counted, no audit row
    sqlx::query(
        "INSERT INTO connector_credentials (id, connector_id, scope, secret, created_at)
         VALUES (gen_random_uuid(), 'igdb', 'instance', '\\x01006300000000'::bytea, now())",
    )
    .execute(&srv.pool)
    .await
    .unwrap();
    let r = api::admin::rewrap_all(srv.api.admin.as_ref().unwrap())
        .await
        .unwrap();
    assert_eq!((r.rewrapped, r.locked), (0, 1));
    handler.run(&j).await.unwrap();
    handler.run(&j).await.unwrap();
    assert_eq!(rows().await, 1, "locked values alone write no row");
    std::fs::remove_dir_all(&dir).unwrap();
}
