//! WP4-7 on Postgres (v1 baseline migration): a season's episodes are stored with what they were
//! fetched for, replaced as a whole, kept idempotent, and go with their item.

mod common;

use app::{SeasonFetch, SeasonKey};
use chrono::NaiveDate;
use domain::catalog::CatalogEpisode;

fn ep(season: u32, number: u32, air: Option<NaiveDate>, runtime: Option<u32>) -> CatalogEpisode {
    CatalogEpisode {
        season,
        number,
        air_date: air,
        runtime_minutes: runtime,
        titles: std::collections::BTreeMap::default(),
    }
}

#[tokio::test]
async fn season_episodes_round_trip_on_postgres() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let mut show = common::item(app, "show", "Harbour Watch").await;
    show.attributes = serde_json::json!({"seasons": [
        {"number": 1, "episode_count": 2, "air_date": "2025-03-01"},
        {"number": 2, "episode_count": 1},
    ]});
    app.repos.catalog.upsert(&show).await.unwrap();
    let keys = app.seasons_to_fetch(show.id, &[]).await.unwrap();
    assert_eq!(keys.iter().map(|k| k.number).collect::<Vec<_>>(), [1, 2]);
    let day = NaiveDate::from_ymd_opt;
    let s1 = SeasonFetch {
        key: keys[0].clone(),
        connector: "tmdb".into(),
        languages: Vec::new(),
        wanted: None,
        names: std::collections::BTreeMap::new(),
        episodes: vec![
            ep(1, 2, day(2025, 3, 8), None),
            ep(1, 1, day(2025, 3, 1), Some(45)),
        ],
    };
    let s2 = SeasonFetch {
        key: keys[1].clone(),
        connector: "tmdb".into(),
        languages: Vec::new(),
        wanted: None,
        names: std::collections::BTreeMap::new(),
        episodes: vec![ep(2, 1, None, Some(50))],
    };
    assert_eq!(
        app.store_episodes(show.id, &[s1.clone(), s2])
            .await
            .unwrap(),
        2
    );
    let stored = app.catalog_episodes(show.id).await.unwrap();
    assert_eq!(
        stored,
        vec![
            ep(1, 1, day(2025, 3, 1), Some(45)),
            ep(1, 2, day(2025, 3, 8), None),
            ep(2, 1, None, Some(50)),
        ]
    );
    let seasons = app.repos.catalog.episode_seasons(show.id).await.unwrap();
    assert_eq!(seasons[0].air_date, day(2025, 3, 1));
    assert_eq!((seasons[0].episode_count, seasons[1].air_date), (2, None));
    // season 1 is complete and aired; season 2 has an episode without a date
    let next: Vec<u32> = app
        .seasons_to_fetch(show.id, &[])
        .await
        .unwrap()
        .iter()
        .map(|k| k.number)
        .collect();
    assert_eq!(next, [2]);

    // the same answer again: nothing changes
    assert_eq!(app.store_episodes(show.id, &[s1]).await.unwrap(), 0);
    assert_eq!(app.catalog_episodes(show.id).await.unwrap(), stored);

    // a new answer replaces the season as a whole
    let fewer = SeasonFetch {
        key: SeasonKey {
            episode_count: 1,
            ..keys[0].clone()
        },
        connector: "tvdb".into(),
        languages: Vec::new(),
        wanted: None,
        names: std::collections::BTreeMap::new(),
        episodes: vec![ep(1, 1, day(2025, 3, 2), None)],
    };
    assert_eq!(app.store_episodes(show.id, &[fewer]).await.unwrap(), 1);
    let after = app.catalog_episodes(show.id).await.unwrap();
    assert_eq!(
        after,
        vec![ep(1, 1, day(2025, 3, 2), None), ep(2, 1, None, Some(50))]
    );
    let seasons = app.repos.catalog.episode_seasons(show.id).await.unwrap();
    assert_eq!(
        (seasons[0].connector.as_str(), seasons[0].episode_count),
        ("tvdb", 1)
    );
}

fn named(mut e: CatalogEpisode, names: &[(&str, &str)]) -> CatalogEpisode {
    for (l, t) in names {
        e.titles.insert((*l).into(), (*t).into());
    }
    e
}

/// Issue #10 (DEC-887): names are stored per language with when each was fetched; a fetch in
/// some languages keeps the others; a season fetched again replaces its names (the rows go
/// with their episode); the sweep finds library shows with a language missing or old.
// one scenario on purpose: the steps share the stored show
#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn episode_names_per_language_round_trip_on_postgres() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let mut show = common::item(app, "show", "Harbour Watch Names").await;
    show.attributes = serde_json::json!({"seasons": [
        {"number": 1, "episode_count": 2, "air_date": "2025-03-01"},
    ]});
    app.repos.catalog.upsert(&show).await.unwrap();
    let key = app.seasons_to_fetch(show.id, &[]).await.unwrap().remove(0);
    let day = NaiveDate::from_ymd_opt;
    let fetch = |languages: &[&str], episodes: Vec<CatalogEpisode>| SeasonFetch {
        key: key.clone(),
        connector: "tmdb".into(),
        languages: languages.iter().map(|l| (*l).to_string()).collect(),
        wanted: None,
        names: std::collections::BTreeMap::new(),
        episodes,
    };
    let first = fetch(
        &["en", "de"],
        vec![
            named(
                ep(1, 1, day(2025, 3, 1), None),
                &[("en", "The Battle"), ("de", "Die Schlacht")],
            ),
            named(ep(1, 2, day(2025, 3, 8), None), &[("en", "Episode 2")]),
        ],
    );
    assert_eq!(app.store_episodes(show.id, &[first]).await.unwrap(), 1);
    let stored = app.catalog_episodes(show.id).await.unwrap();
    assert_eq!(stored[0].title_in(&["de", "en"]), Some("Die Schlacht"));
    assert_eq!(stored[0].title_in(&["ru", "en"]), Some("The Battle"));
    // asked, none: an empty row, so the language is not asked again
    assert_eq!(stored[1].titles.get("de").map(String::as_str), Some(""));
    assert_eq!(stored[1].titles.get("en").map(String::as_str), Some(""));
    assert_eq!(stored[1].title_in(&["de", "en"]), None);
    assert_eq!(
        common::count(&env.store, "SELECT COUNT(*) FROM catalog_episode_titles").await,
        4
    );

    // a member reads Russian now: only Russian is asked, German and English stay
    let ru = fetch(
        &["ru"],
        vec![
            named(ep(1, 1, day(2025, 3, 1), None), &[("ru", "Bitva")]),
            ep(1, 2, day(2025, 3, 8), None),
        ],
    );
    assert_eq!(app.store_episodes(show.id, &[ru]).await.unwrap(), 1);
    let seasons = app.repos.catalog.episode_seasons(show.id).await.unwrap();
    let names = &seasons[0].episodes[0].titles;
    assert_eq!(
        (
            names["en"].as_str(),
            names["de"].as_str(),
            names["ru"].as_str()
        ),
        ("The Battle", "Die Schlacht", "Bitva")
    );
    assert_eq!(
        seasons[0].titles_fetched.keys().collect::<Vec<_>>(),
        ["de", "en", "ru"]
    );

    // the sweep: only shows in somebody's library
    let langs = |l: &[&str]| l.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    let now = app.clock.now();
    let hours = chrono::Duration::hours;
    // `at`: when the sweep runs (a show it picked waits before it is picked again)
    let due = |languages: Vec<String>, before, at| {
        let catalog = app.repos.catalog.clone();
        async move {
            catalog
                .episode_names_due(&languages, before, at, 10)
                .await
                .unwrap()
        }
    };
    assert_eq!(due(langs(&["fr"]), now, now).await.len(), 0);
    let (_, robin) = common::user(app, "robin").await;
    app.add_to_library(robin, show.id, None).await.unwrap();
    assert_eq!(
        due(
            langs(&["en", "de", "ru"]),
            now - chrono::Duration::days(1),
            now
        )
        .await
        .len(),
        0
    );
    let old = now - chrono::Duration::days(1);
    assert_eq!(due(langs(&["en", "fr"]), old, now).await, [show.id]);
    // R3-02 part 2: the pick is remembered. No fetch settled the show (its source cannot
    // answer), so the sweep leaves it alone for 6 hours, then 12, and so on
    assert_eq!(due(langs(&["en", "fr"]), old, now + hours(5)).await, []);
    assert_eq!(
        due(langs(&["en", "fr"]), old, now + hours(6)).await,
        [show.id]
    );
    assert_eq!(due(langs(&["en", "fr"]), old, now + hours(17)).await, []);
    assert_eq!(
        due(langs(&["en", "fr"]), old, now + hours(18)).await,
        [show.id]
    );
    // a fetch that left nothing due clears the misses: due again at once when it is
    app.repos.catalog.episodes_settled(show.id).await.unwrap();
    // older than the limit
    assert_eq!(
        due(
            langs(&["en"]),
            now + chrono::Duration::days(1),
            now + hours(19)
        )
        .await,
        [show.id]
    );

    // the episode goes: so do its names
    let fewer = fetch(&["en"], vec![ep(1, 1, day(2025, 3, 1), None)]);
    app.store_episodes(show.id, &[fewer]).await.unwrap();
    assert_eq!(
        common::count(
            &env.store,
            "SELECT COUNT(*) FROM catalog_episode_titles WHERE number = 2"
        )
        .await,
        0
    );
}

/// #37: podcast episodes come from their feed through the podcast sync; the episode-name
/// sweep never picks a podcast (its season job has nothing to ask for one).
#[tokio::test]
async fn the_name_sweep_leaves_podcasts_alone() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let item = common::item(app, "show", "Night Signals").await;
    let (_, robin) = common::user(app, "robin").await;
    app.add_to_library(robin, item.id, None).await.unwrap();
    let mut first = ep(1, 1, NaiveDate::from_ymd_opt(2026, 11, 1), None);
    first.titles.insert("en".into(), "The first signal".into());
    app.merge_podcast_episodes(item.id, "podcastindex", &[first])
        .await
        .unwrap();
    let now = app.clock.now();
    let languages = vec!["en".to_string(), "de".to_string()];
    let due = app
        .repos
        .catalog
        .episode_names_due(&languages, now, now, 10)
        .await
        .unwrap();
    assert_eq!(due, [item.id], "a show with a name missing is due");
    sqlx::query("UPDATE catalog_items SET kind = 'podcast', episodes_misses = 0 WHERE id = $1")
        .bind(item.id.0)
        .execute(env.store.pool())
        .await
        .unwrap();
    let due = app
        .repos
        .catalog
        .episode_names_due(&languages, now, now, 10)
        .await
        .unwrap();
    assert_eq!(due.len(), 0);
}
