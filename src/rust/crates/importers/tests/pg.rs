#![cfg(feature = "generic")]
//! The import runner against Postgres repositories and the Postgres import store: two runs
//! of the same file leave the same rows.

use std::sync::Arc;

use app::ports::JobQueue;
use domain::user::Role;
use importers::pg::PgImportStore;
use importers::{ImportState, Importer};

#[tokio::test]
async fn importing_twice_on_postgres_creates_no_duplicates() {
    let Some(pool) = store_pg::testing::fresh_db().await else {
        return;
    };
    let mut t = testkit::TestEnv::with_kinds(Arc::new(kinds::Registry::with_builtins()));
    let store = Arc::new(store_pg::PgStore::new(pool.clone()));
    t.app.repos = app::Repos {
        users: store.clone(),
        companions: store.clone(),
        link_requests: store.clone(),
        invites: store.clone(),
        catalog: store.clone(),
        editions: store.clone(),
        library: store.clone(),
        progress: store.clone(),
        reviews: store.clone(),
        lists: store.clone(),
        sessions: store.clone(),
        plan: store.clone(),
        sheets: store,
    };
    let user = t
        .app
        .register_user("anna", "Anna", None, Role::Member)
        .await
        .unwrap();
    let actor = domain::user::Actor {
        user_id: user.id,
        role: user.role,
    };
    let importer = Importer::new(
        t.app.clone(),
        Arc::new(PgImportStore::new(pool.clone())),
        Arc::new(testkit::fakes::MemBlobs::default()),
        t.jobs.clone() as Arc<dyn JobQueue>,
    );
    let file = "{\"format\":\"library-export\",\"version\":1}\n\
        {\"source_id\":\"1\",\"kind\":\"movie\",\"title\":\"Heat\",\"history\":[{\"date\":\"2024-05-01\"}]}\n\
        {\"source_id\":\"2\",\"kind\":\"book\",\"title\":\"Dune\",\"status\":\"completed\"}\n";
    let count = |sql: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(sql)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let mut seen = None;
    for _ in 0..2 {
        let r = importer
            .start(actor, "generic-jsonl", file.as_bytes().to_vec(), false)
            .await
            .unwrap();
        let r = importer.run(r.id).await.unwrap();
        assert_eq!((r.state, r.imported), (ImportState::Done, 2));
        assert_eq!(
            importer.status(actor, r.id).await.unwrap().state,
            ImportState::Done
        );
        let now = (
            count("SELECT count(*) FROM library_entries").await,
            count("SELECT count(*) FROM progress_events").await,
            count("SELECT count(*) FROM catalog_items").await,
        );
        assert_eq!(*seen.get_or_insert(now), now);
    }
    assert_eq!(seen, Some((2, 1, 2)));
}

async fn setup() -> Option<(Importer, domain::user::Actor, sqlx::PgPool)> {
    let pool = store_pg::testing::fresh_db().await?;
    let mut t = testkit::TestEnv::with_kinds(Arc::new(kinds::Registry::with_builtins()));
    let store = Arc::new(store_pg::PgStore::new(pool.clone()));
    t.app.repos = app::Repos {
        users: store.clone(),
        companions: store.clone(),
        link_requests: store.clone(),
        invites: store.clone(),
        catalog: store.clone(),
        editions: store.clone(),
        library: store.clone(),
        progress: store.clone(),
        reviews: store.clone(),
        lists: store.clone(),
        sessions: store.clone(),
        plan: store.clone(),
        sheets: store,
    };
    let user = t
        .app
        .register_user("anna", "Anna", None, Role::Member)
        .await
        .unwrap();
    let actor = domain::user::Actor {
        user_id: user.id,
        role: user.role,
    };
    let importer = Importer::new(
        t.app.clone(),
        Arc::new(PgImportStore::new(pool.clone())),
        Arc::new(testkit::fakes::MemBlobs::default()),
        t.jobs.clone() as Arc<dyn JobQueue>,
    );
    Some((importer, actor, pool))
}

/// #32: two runs of one import at the same time (a job whose lease lapsed is claimed again
/// while the first worker still runs). One run holds the import and handles every row; the
/// other is refused or finds it done. Each list exists once and no row fails.
#[tokio::test]
async fn two_runs_of_an_import_at_once_handle_each_row_once() {
    use std::fmt::Write as _;

    let Some((importer, actor, pool)) = setup().await else {
        return;
    };
    let mut file = String::from("{\"format\":\"library-export\",\"version\":1}\n");
    for i in 0..60 {
        writeln!(
            file,
            "{{\"source_id\":\"m{i}\",\"kind\":\"movie\",\"title\":\"Film {i}\",\"lists\":[\"Favourites\",\"To lend\"]}}"
        )
        .unwrap();
    }
    let r = importer
        .start(actor, "generic-jsonl", file.into_bytes(), false)
        .await
        .unwrap();
    let (a, b) = tokio::join!(importer.run(r.id), importer.run(r.id));
    let refused = |x: &Result<importers::ImportRecord, importers::ImportError>| {
        matches!(
            x,
            Err(importers::ImportError::Conflict {
                code: importers::RUN_HELD,
                ..
            })
        )
    };
    assert!(
        a.is_ok() || b.is_ok(),
        "one run holds the import: {a:?} {b:?}"
    );
    for x in [&a, &b] {
        assert!(x.is_ok() || refused(x), "{x:?}");
    }
    let done = importer.status(actor, r.id).await.unwrap();
    assert_eq!(
        (done.state, done.cursor, done.imported, done.errors.len()),
        (ImportState::Done, 60, 60, 0),
        "{:?}",
        done.errors
    );
    assert_eq!(done.run_token, None);
    let count = |sql: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(sql)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(count("SELECT count(*) FROM lists").await, 2);
    assert_eq!(count("SELECT count(*) FROM library_entries").await, 60);
    assert_eq!(count("SELECT count(*) FROM list_items").await, 120);

    // a stale claim is taken over on Postgres too: the old run's save matches nothing
    let two = "{\"format\":\"library-export\",\"version\":1}\n\
        {\"source_id\":\"x1\",\"kind\":\"movie\",\"title\":\"One\"}\n\
        {\"source_id\":\"x2\",\"kind\":\"movie\",\"title\":\"Two\"}\n";
    let r = importer
        .start(actor, "generic-jsonl", two.as_bytes().to_vec(), false)
        .await
        .unwrap();
    let dead = importer.run_rows(r.id, Some(1)).await.unwrap();
    let token = dead.run_token.expect("the stopped run holds the import");
    assert!(refused(&importer.run(r.id).await), "held while fresh");
    sqlx::query("UPDATE imports SET updated_at = updated_at - interval '16 minutes' WHERE id = $1")
        .bind(r.id)
        .execute(&pool)
        .await
        .unwrap();
    let done = importer.run(r.id).await.unwrap();
    assert_eq!((done.state, done.imported), (ImportState::Done, 2));
    assert!(!importer.store().save_run(&dead, token).await.unwrap());
    assert_eq!(
        importer.status(actor, r.id).await.unwrap().state,
        ImportState::Done
    );
}
