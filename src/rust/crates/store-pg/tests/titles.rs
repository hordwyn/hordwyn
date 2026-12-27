//! Package G on Postgres (migration 0007, DEC-953..): titles per language and alternative
//! titles per source, season names per language, a person's own titles, the language of a
//! view in the progress jsonb.

mod common;

use app::{SeasonFetch, SeasonKey};
use domain::catalog::{CatalogEpisode, ItemTitle};
use domain::progress::Progress;

#[tokio::test]
async fn other_titles_are_replaced_per_source_and_go_with_the_source_data() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let show = common::item(app, "show", "Money Heist").await;
    app.store_item_titles(
        show.id,
        "tmdb",
        &[
            ItemTitle::translation("de", "DE", "Haus des Geldes"),
            ItemTitle::translation("fr", "FR", ""),
            // a language the app does not offer is dropped
            ItemTitle::translation("xx", "XX", "Nothing"),
            ItemTitle::alternative("", "ES", "La casa de papel"),
        ],
    )
    .await
    .unwrap();
    app.store_item_titles(
        show.id,
        "tvdb",
        &[ItemTitle::translation("ru", "", "Bumazhnyi dom")],
    )
    .await
    .unwrap();
    let mut titles = app.item_titles(show.id).await.unwrap();
    titles.sort();
    assert_eq!(titles.len(), 4, "{titles:?}");
    assert!(titles.contains(&ItemTitle::translation("fr", "FR", "")));
    // a refresh of one source replaces what it gave; the other source's rows stay
    app.store_item_titles(
        show.id,
        "tmdb",
        &[ItemTitle::translation("de", "DE", "Haus des Geldes (neu)")],
    )
    .await
    .unwrap();
    let titles = app.item_titles(show.id).await.unwrap();
    assert_eq!(titles.len(), 2, "{titles:?}");
    assert!(titles.iter().any(|t| t.title == "Bumazhnyi dom"));
    assert!(!titles.iter().any(|t| t.title == "Haus des Geldes"));
    // the retention purge takes them with the rest of the source data (review G-2)
    app.repos
        .catalog
        .purge_provider_data(show.id, chrono::Utc::now())
        .await
        .unwrap();
    assert!(app.item_titles(show.id).await.unwrap().is_empty(), "purged");
}

#[tokio::test]
async fn each_person_reads_the_title_in_their_title_language() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    app.instance_language.set(Some("en".into()));
    let show = common::item(app, "show", "Money Heist").await;
    app.store_item_titles(
        show.id,
        "tmdb",
        &[ItemTitle::translation("de", "DE", "Haus des Geldes")],
    )
    .await
    .unwrap();
    let (mut anna, _) = common::user(app, "anna").await;
    anna.content_language = Some("de".into());
    app.repos.users.update(&anna).await.unwrap();
    let (robin, _) = common::user(app, "robin").await;
    let read = app.title_for(anna.id, show.clone()).await.unwrap();
    assert_eq!(read.title, "Haus des Geldes");
    let read = app.title_for(robin.id, show.clone()).await.unwrap();
    assert_eq!(read.title, "Money Heist");
}

#[tokio::test]
async fn season_names_are_stored_per_language_and_a_numbered_season_is_none() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let mut show = common::item(app, "show", "Pocket Monsters").await;
    show.attributes = serde_json::json!({"seasons": [{"number": 1, "episode_count": 1}]});
    app.repos.catalog.upsert(&show).await.unwrap();
    let fetch = SeasonFetch {
        key: SeasonKey {
            number: 1,
            episode_count: 1,
            air_date: None,
        },
        connector: "tmdb".into(),
        languages: vec!["en".into(), "de".into()],
        wanted: None,
        names: [
            ("en".to_string(), "Indigo League".to_string()),
            ("de".to_string(), "Staffel 1".to_string()),
        ]
        .into_iter()
        .collect(),
        episodes: vec![CatalogEpisode::new(1, 1, None, None)],
    };
    app.store_episodes(show.id, &[fetch]).await.unwrap();
    let seasons = app.repos.catalog.episode_seasons(show.id).await.unwrap();
    assert_eq!(
        seasons[0].names.get("en").map(String::as_str),
        Some("Indigo League")
    );
    assert_eq!(seasons[0].names.get("de").map(String::as_str), Some(""));
}

#[tokio::test]
async fn own_titles_are_private_unique_and_removable() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let mut show = common::item(app, "show", "Pocket Monsters").await;
    show.attributes = serde_json::json!({"seasons": [{"number": 1, "episode_count": 1}]});
    app.repos.catalog.upsert(&show).await.unwrap();
    let (_, robin) = common::user(app, "robin").await;
    let (_, anna) = common::user(app, "anna").await;
    let t = app
        .add_own_title(robin, show.id, "  Pokemon   Indigo League ", Some(1))
        .await
        .unwrap();
    assert_eq!(t.title, "Pokemon Indigo League");
    assert_eq!(t.season, Some(1));
    // the same once more: no second row
    app.add_own_title(robin, show.id, "Pokemon Indigo League", Some(1))
        .await
        .unwrap();
    assert_eq!(app.own_titles(robin, show.id).await.unwrap().len(), 1);
    assert!(
        app.own_titles(anna, show.id).await.unwrap().is_empty(),
        "private"
    );
    // a season the show does not have, an empty title
    assert!(
        app.add_own_title(robin, show.id, "x", Some(9))
            .await
            .is_err()
    );
    assert!(
        app.add_own_title(robin, show.id, "   ", None)
            .await
            .is_err()
    );
    assert!(
        app.remove_own_title(robin, show.id, "Pokemon Indigo League")
            .await
            .unwrap()
    );
    assert!(
        app.all_own_titles(robin).await.unwrap().is_empty(),
        "removed"
    );
}

#[tokio::test]
async fn the_language_of_a_view_rides_in_the_progress_and_is_taken_over() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let show = common::item(app, "show", "Pocket Monsters").await;
    let (_, robin) = common::user(app, "robin").await;
    let ep = |n| Progress::Episode {
        season: 1,
        episode: n,
    };
    let first = app
        .log_progress_in(robin, show.id, (ep(1), None, None), None, Some("de".into()))
        .await
        .unwrap();
    assert_eq!(first.language.as_deref(), Some("de"));
    // the next view without a language takes the last one (DEC-950 L1)
    let second = app
        .log_progress(robin, show.id, ep(2), None, None)
        .await
        .unwrap();
    assert_eq!(second.language.as_deref(), Some("de"));
    // an explicit "none" ends it
    let third = app
        .log_progress_in(
            robin,
            show.id,
            (ep(3), None, None),
            None,
            Some(String::new()),
        )
        .await
        .unwrap();
    assert_eq!(third.language, None);
    let history = app.history(robin, show.id).await.unwrap();
    let langs: Vec<Option<&str>> = history.iter().map(|e| e.language.as_deref()).collect();
    assert_eq!(langs, [Some("de"), Some("de"), None]);
    // a language that is not offered is refused
    assert!(
        app.log_progress_in(
            robin,
            show.id,
            (ep(4), None, None),
            None,
            Some("tlh".into())
        )
        .await
        .is_err()
    );
}
