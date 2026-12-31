//! Outbox -> index: writes through the Postgres repositories show up in search after the
//! indexer runs, per user, and re-processing is harmless.
#![allow(clippy::too_many_lines)]

use std::sync::Arc;

use app::NewCatalogItem;
use app::ports::{SearchIndex, SearchQuery};
use domain::catalog::ExternalId;
use domain::kind::KindId;
use domain::user::{Actor, Role};
use search::indexer::Indexer;
use search::pg::PgSearch;

fn q(index: &str, text: &str, viewer: Actor) -> SearchQuery {
    SearchQuery {
        index: index.into(),
        text: text.into(),
        viewer: viewer.user_id,
        filters: vec![],
        limit: 10,
    }
}

#[tokio::test]
async fn outbox_rows_become_documents_per_user() {
    let Some(pool) = store_pg::testing::fresh_db().await else {
        return;
    };
    let mut t = testkit::TestEnv::new();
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
    let app = t.app.clone();
    let anna = app
        .register_user("anna", "Anna", None, Role::Admin)
        .await
        .unwrap();
    let ben = app
        .register_user("ben", "Ben", None, Role::Member)
        .await
        .unwrap();
    let (a, b) = (
        Actor {
            user_id: anna.id,
            role: anna.role,
        },
        Actor {
            user_id: ben.id,
            role: ben.role,
        },
    );
    let item = app
        .upsert_catalog_item(NewCatalogItem {
            kind: KindId::new("movie").unwrap(),
            title: "Heat".into(),
            original_title: None,
            year: Some(1995),
            description: Some("bank robbery in Los Angeles".into()),
            external_ids: vec![ExternalId::new("tmdb", "949")],
            attributes: serde_json::json!({}),
            cover_url: None,
            popularity: Some(5400.0),
        })
        .await
        .unwrap();
    app.add_to_library(a, item.id, None).await.unwrap();
    app.set_notes(a, item.id, Some("watched with dad".into()), None)
        .await
        .unwrap();
    app.create_companion(a, "Carla").await.unwrap();

    let index = Arc::new(PgSearch::new(pool.clone()));
    let ix = Indexer::new(app.clone(), pool.clone(), index.clone());
    assert!(ix.drain().await.unwrap() > 0);
    assert_eq!(ix.drain().await.unwrap(), 0, "outbox is empty afterwards");

    let hits = index.search(q("catalog", "robbery", b)).await.unwrap();
    assert_eq!(hits.len(), 1, "catalog is shared");
    assert_eq!(
        hits[0].fields["popularity"], 5400.0,
        "the document carries the source's popularity (OT1B-3)"
    );
    let lib_a = index.search(q("library", "dad", a)).await.unwrap();
    assert_eq!(lib_a.len(), 1);
    assert_eq!(lib_a[0].fields["title"], "Heat");
    assert!(
        index
            .search(q("library", "dad", b))
            .await
            .unwrap()
            .is_empty(),
        "ben never sees anna's notes"
    );
    assert_eq!(
        index.search(q("people", "carla", a)).await.unwrap().len(),
        1
    );
    assert!(
        index
            .search(q("people", "carla", b))
            .await
            .unwrap()
            .is_empty(),
        "companions are private"
    );

    // full reindex: queue everything again, documents stay the same
    assert!(Indexer::enqueue_all(&pool).await.unwrap() >= 4);
    ix.drain().await.unwrap();
    assert_eq!(index.search(q("library", "dad", a)).await.unwrap().len(), 1);
}

/// #12 (DEC-950 L6): a show is found by its title in another language and its alternative
/// titles (A), by a season name (B), and by a person's own title, in their library document
/// only (C).
#[tokio::test]
async fn other_titles_season_names_and_own_titles_are_searchable() {
    let Some(pool) = store_pg::testing::fresh_db().await else {
        return;
    };
    let mut t = testkit::TestEnv::new();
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
    let app = t.app.clone();
    let anna = app
        .register_user("anna", "Anna", None, Role::Member)
        .await
        .unwrap();
    let ben = app
        .register_user("ben", "Ben", None, Role::Member)
        .await
        .unwrap();
    let a = Actor {
        user_id: anna.id,
        role: anna.role,
    };
    let b = Actor {
        user_id: ben.id,
        role: ben.role,
    };
    let show = app
        .upsert_catalog_item(NewCatalogItem {
            kind: KindId::new("show").unwrap(),
            title: "Pocket Monsters".into(),
            original_title: None,
            year: Some(1997),
            description: None,
            external_ids: vec![ExternalId::new("tmdb", "60572")],
            attributes: serde_json::json!({"seasons": [{"number": 1, "episode_count": 1}]}),
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap();
    app.store_item_titles(
        show.id,
        "tmdb",
        &[
            domain::catalog::ItemTitle::translation("de", "DE", "Taschenmonster"),
            domain::catalog::ItemTitle::alternative("", "US", "Pokemon the Series"),
        ],
    )
    .await
    .unwrap();
    app.store_episodes(
        show.id,
        &[app::SeasonFetch {
            key: app::SeasonKey {
                number: 1,
                episode_count: 1,
                air_date: None,
            },
            connector: "tmdb".into(),
            languages: vec!["en".into()],
            wanted: None,
            names: [("en".to_string(), "Indigo League".to_string())]
                .into_iter()
                .collect(),
            episodes: vec![domain::catalog::CatalogEpisode::new(1, 1, None, None)],
        }],
    )
    .await
    .unwrap();
    app.add_to_library(a, show.id, None).await.unwrap();
    app.add_to_library(b, show.id, None).await.unwrap();
    app.add_own_title(a, show.id, "Monster Kids", None)
        .await
        .unwrap();
    let index = Arc::new(PgSearch::new(pool.clone()));
    let ix = Indexer::new(app.clone(), pool.clone(), index.clone());
    ix.drain().await.unwrap();
    for text in ["Taschenmonster", "Pokemon the Series", "Indigo League"] {
        let hits = index.search(q("catalog", text, b)).await.unwrap();
        assert_eq!(hits.len(), 1, "{text}");
        assert_eq!(hits[0].id, show.id.0.to_string());
    }
    assert_eq!(
        index
            .search(q("library", "monster kids", a))
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        index
            .search(q("library", "monster kids", b))
            .await
            .unwrap()
            .is_empty(),
        "an own title is private"
    );
    assert!(
        index
            .search(q("catalog", "monster kids", a))
            .await
            .unwrap()
            .is_empty(),
        "and not in the shared catalog"
    );
}
