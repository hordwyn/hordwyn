//! WP4-7: per-episode release dates of a show (`catalog_episodes`): which seasons a refresh
//! asks for, storing them idempotently, and the background job that fetches them.

mod common;

use app::{SeasonFetch, SeasonKey};
use chrono::NaiveDate;
use domain::catalog::CatalogEpisode;
use testkit::TestEnv;

fn day(y: i32, m: u32, d: u32) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(y, m, d)
}

fn ep(season: u32, number: u32, air_date: Option<NaiveDate>) -> CatalogEpisode {
    CatalogEpisode {
        season,
        number,
        air_date,
        runtime_minutes: Some(50),
        titles: std::collections::BTreeMap::default(),
    }
}

async fn show(env: &TestEnv, seasons: serde_json::Value) -> domain::catalog::CatalogItem {
    let mut item = common::item(&env.app, "show", "Harbour Watch").await;
    item.attributes = serde_json::json!({ "seasons": seasons });
    env.store.state().catalog.insert(item.id, item.clone());
    item
}

fn fetch(key: SeasonKey, episodes: Vec<CatalogEpisode>) -> SeasonFetch {
    SeasonFetch {
        key,
        connector: "tmdb".into(),
        languages: Vec::new(),
        wanted: None,
        names: std::collections::BTreeMap::new(),
        episodes,
    }
}

#[tokio::test]
async fn season_keys_come_from_the_regular_seasons() {
    let keys = app::season_keys(&serde_json::json!({"seasons": [
        {"number": 0, "episode_count": 3},
        {"number": 2, "episode_count": 4},
        {"number": 1, "episode_count": 2, "air_date": "2025-03-01"},
    ]}));
    assert_eq!(
        keys,
        vec![
            SeasonKey {
                number: 1,
                episode_count: 2,
                air_date: day(2025, 3, 1)
            },
            SeasonKey {
                number: 2,
                episode_count: 4,
                air_date: None
            },
        ]
    );
    assert_eq!(app::season_keys(&serde_json::json!({})).len(), 0);
}

#[tokio::test]
async fn storing_a_season_is_idempotent_and_skips_it_next_time() {
    let env = TestEnv::new();
    let item = show(
        &env,
        serde_json::json!([
            {"number": 1, "episode_count": 2, "air_date": "2025-03-01"},
            {"number": 2, "episode_count": 2, "air_date": "2025-09-01"},
        ]),
    )
    .await;
    // someone has the show, so a change of it is announced (to them, DEC-490)
    let (_, viewer) = common::user(&env, "alice").await;
    env.app.add_to_library(viewer, item.id, None).await.unwrap();
    let all = env.app.seasons_to_fetch(item.id, &[]).await.unwrap();
    assert_eq!(all.iter().map(|k| k.number).collect::<Vec<_>>(), [1, 2]);

    let s1 = fetch(
        all[0].clone(),
        vec![ep(1, 2, day(2025, 3, 8)), ep(1, 1, day(2025, 3, 1))],
    );
    // season 2: its second episode airs after today (2026-01-01 on the test clock)
    let s2 = fetch(
        all[1].clone(),
        vec![ep(2, 1, day(2025, 9, 1)), ep(2, 2, day(2026, 2, 1))],
    );
    env.events.clear();
    assert_eq!(
        env.app
            .store_episodes(item.id, &[s1.clone(), s2.clone()])
            .await
            .unwrap(),
        2
    );
    assert_eq!(env.events.topics(), vec!["entity.updated".to_string()]);
    let stored = env.app.catalog_episodes(item.id).await.unwrap();
    assert_eq!(
        stored
            .iter()
            .map(|e| (e.season, e.number))
            .collect::<Vec<_>>(),
        [(1, 1), (1, 2), (2, 1), (2, 2)],
        "in order"
    );

    // the same data again changes nothing and announces nothing
    env.events.clear();
    assert_eq!(
        env.app
            .store_episodes(item.id, std::slice::from_ref(&s1))
            .await
            .unwrap(),
        0
    );
    assert_eq!(env.app.catalog_episodes(item.id).await.unwrap(), stored);
    assert_eq!(env.events.topics().len(), 0);

    // season 1 is complete and aired: skipped; season 2 has an episode still to air: asked
    let next = env.app.seasons_to_fetch(item.id, &[]).await.unwrap();
    assert_eq!(next.iter().map(|k| k.number).collect::<Vec<_>>(), [2]);

    // a season whose episode count changed is asked for again, and a fetch replaces it
    let mut grown = all[0].clone();
    grown.episode_count = 3;
    let mut changed = item.clone();
    changed.attributes = serde_json::json!({"seasons": [
        {"number": 1, "episode_count": 3, "air_date": "2025-03-01"},
        {"number": 2, "episode_count": 2, "air_date": "2025-09-01"},
    ]});
    env.store.state().catalog.insert(item.id, changed);
    let next = env.app.seasons_to_fetch(item.id, &[]).await.unwrap();
    assert_eq!(next.iter().map(|k| k.number).collect::<Vec<_>>(), [1, 2]);
    env.app
        .store_episodes(item.id, &[fetch(grown, vec![ep(1, 3, day(2025, 3, 15))])])
        .await
        .unwrap();
    let after = env.app.catalog_episodes(item.id).await.unwrap();
    assert_eq!(
        after
            .iter()
            .map(|e| (e.season, e.number))
            .collect::<Vec<_>>(),
        [(1, 3), (2, 1), (2, 2)],
        "a fetched season replaces what was stored for it"
    );
}

#[tokio::test]
async fn the_episode_job_is_queued_on_the_background_lane_once() {
    let env = TestEnv::new();
    let item = show(&env, serde_json::json!([{"number": 1, "episode_count": 1}])).await;
    assert!(env.app.queue_episode_refresh(item.id, &[]).await.unwrap());
    let jobs = env.jobs.jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].kind, app::EPISODES_JOB);
    assert_eq!(jobs[0].lane, app::ports::Lane::BackgroundRefresh);
    assert_eq!(
        jobs[0].dedupe_key.as_deref(),
        Some(format!("{}:{}", app::EPISODES_JOB, item.id).as_str())
    );
    // nothing left to ask for: no job
    let key = env
        .app
        .seasons_to_fetch(item.id, &[])
        .await
        .unwrap()
        .remove(0);
    env.app
        .store_episodes(item.id, &[fetch(key, vec![ep(1, 1, day(2025, 1, 1))])])
        .await
        .unwrap();
    assert!(!env.app.queue_episode_refresh(item.id, &[]).await.unwrap());
    // a movie has no seasons
    let movie = common::item(&env.app, "movie", "Harbour Lights").await;
    assert!(!env.app.queue_episode_refresh(movie.id, &[]).await.unwrap());
    assert_eq!(env.jobs.jobs().len(), 1);
}

/// DEC-887: names are fetched in every member's title language (their choice, else their app
/// language, else the instance language) and the show's original language; the sweep queues
/// the library shows whose names in one of them are missing or older than five months.
#[tokio::test]
async fn names_are_asked_in_the_languages_in_use_and_refreshed_within_five_months() {
    let env = TestEnv::new();
    let (mut anna, anna_actor) = common::user(&env, "anna").await;
    let (mut ben, _) = common::user(&env, "ben").await;
    let (_, _robin) = common::user(&env, "robin").await;
    anna.locale = Some("de".into());
    env.store.state().users.insert(anna.id, anna.clone());
    ben.content_language = Some("ru".into());
    ben.locale = Some("en".into());
    env.store.state().users.insert(ben.id, ben.clone());
    let langs = env.app.title_languages(Some("en")).await.unwrap();
    assert_eq!(langs, ["de", "en", "ru"]);

    let mut item = show(&env, serde_json::json!([{"number": 1, "episode_count": 1}])).await;
    item.attributes["original_language"] = serde_json::json!("ja");
    env.store.state().catalog.insert(item.id, item.clone());
    assert_eq!(
        app::episode_languages(&item, &langs),
        ["ja", "de", "en", "ru"]
    );
    let key = env
        .app
        .seasons_to_fetch(item.id, &langs)
        .await
        .unwrap()
        .remove(0);
    let mut named = ep(1, 1, day(2025, 1, 1));
    named.titles.insert("en".into(), "The Battle".into());
    env.app
        .store_episodes(
            item.id,
            &[SeasonFetch {
                languages: vec!["ja".into(), "en".into(), "de".into()],
                ..fetch(key.clone(), vec![named.clone()])
            }],
        )
        .await
        .unwrap();
    // Russian was never asked
    assert_eq!(
        env.app
            .seasons_to_fetch(item.id, &langs)
            .await
            .unwrap()
            .len(),
        1
    );
    // no Russian name: stored as asked, and nothing anybody sees changed (no event)
    env.events.clear();
    let changed = env
        .app
        .store_episodes(
            item.id,
            &[SeasonFetch {
                languages: vec!["ru".into()],
                ..fetch(key, vec![named])
            }],
        )
        .await
        .unwrap();
    assert_eq!((changed, env.events.topics().len()), (0, 0));
    assert_eq!(
        env.app
            .seasons_to_fetch(item.id, &langs)
            .await
            .unwrap()
            .len(),
        0
    );

    // not in a library: the sweep leaves it to the retention sweep
    assert_eq!(
        env.app.episode_names_due(&langs, 10).await.unwrap().len(),
        0
    );
    env.app
        .add_to_library(anna_actor, item.id, None)
        .await
        .unwrap();
    assert_eq!(
        env.app.episode_names_due(&langs, 10).await.unwrap().len(),
        0
    );
    // five months later the copy is due
    env.clock
        .advance(chrono::Duration::days(app::EPISODES_MAX_AGE_DAYS + 1));
    assert_eq!(
        env.app.episode_names_due(&langs, 10).await.unwrap(),
        [item.id]
    );
    assert!(env.jobs.jobs().iter().any(|j| j.kind == app::EPISODES_JOB));
}

/// R3-02 part 2: a show whose names stay due (its source is off or dropped it) no longer
/// keeps the head of the sweep: once picked it waits 6 hours, then 12, ..., so the next
/// show gets its turn; a fetch that leaves nothing due clears that.
#[tokio::test]
async fn shows_that_cannot_be_fetched_do_not_starve_the_name_sweep() {
    let env = TestEnv::new();
    let (_, anna) = common::user(&env, "anna").await;
    let langs = vec!["en".to_string()];
    let mut shows = Vec::new();
    for title in ["Harbour Lost", "Harbour Found"] {
        let mut item = common::item(&env.app, "show", title).await;
        item.attributes = serde_json::json!({"seasons": [{"number": 1, "episode_count": 1}]});
        env.store.state().catalog.insert(item.id, item.clone());
        let key = env
            .app
            .seasons_to_fetch(item.id, &langs)
            .await
            .unwrap()
            .remove(0);
        env.app
            .store_episodes(
                item.id,
                &[SeasonFetch {
                    languages: langs.clone(),
                    ..fetch(key, vec![ep(1, 1, day(2025, 1, 1))])
                }],
            )
            .await
            .unwrap();
        env.app.add_to_library(anna, item.id, None).await.unwrap();
        shows.push(item.id);
        // the first show was fetched a day before the second: it is first in the sweep
        env.clock.advance(chrono::Duration::days(1));
    }
    env.clock
        .advance(chrono::Duration::days(app::EPISODES_MAX_AGE_DAYS + 1));
    let hour = chrono::Duration::hours(1);
    // a batch of one: the oldest show; its fetch fails (nothing settles it)
    assert_eq!(
        env.app.episode_names_due(&langs, 1).await.unwrap(),
        [shows[0]]
    );
    env.clock.advance(hour);
    assert_eq!(
        env.app.episode_names_due(&langs, 1).await.unwrap(),
        [shows[1]],
        "the next hour the other show gets its turn"
    );
    env.clock.advance(hour);
    assert_eq!(env.app.episode_names_due(&langs, 1).await.unwrap(), []);
    env.clock.advance(chrono::Duration::hours(4));
    assert_eq!(
        env.app.episode_names_due(&langs, 1).await.unwrap(),
        [shows[0]]
    );
    // still in its 6 hours, but a fetch that left nothing due clears its misses
    env.app.episodes_settled(shows[1]).await.unwrap();
    assert_eq!(
        env.app.episode_names_due(&langs, 1).await.unwrap(),
        [shows[1]]
    );
}

/// #37, review F-2: podcast episodes from a feed keep their numbers; a new one is added, a
/// known one gets the new name, and nothing stored is removed when the feed drops it.
#[tokio::test]
async fn podcast_episodes_are_merged_and_never_removed() {
    let env = TestEnv::new();
    let item = common::item(&env.app, "show", "Night Signals").await;
    let named = |n: u32, title: &str| {
        let mut e = ep(1, n, day(2026, 11, n));
        e.titles.insert("en".into(), title.into());
        e
    };
    let changed = env
        .app
        .merge_podcast_episodes(item.id, "podcastindex", &[named(1, "One"), named(2, "Two")])
        .await
        .unwrap();
    assert_eq!(changed, 2);
    let changed = env
        .app
        .merge_podcast_episodes(
            item.id,
            "podcastindex",
            &[named(2, "Two, again"), named(3, "Three")],
        )
        .await
        .unwrap();
    assert_eq!(changed, 2);
    let eps = env.app.catalog_episodes(item.id).await.unwrap();
    let shown: Vec<_> = eps
        .iter()
        .map(|e| {
            (
                e.number,
                e.title_in(&["en"]).unwrap_or_default().to_string(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        vec![
            (1, "One".to_string()),
            (2, "Two, again".to_string()),
            (3, "Three".to_string())
        ]
    );
    // the same answer again changes nothing
    assert_eq!(
        env.app
            .merge_podcast_episodes(item.id, "podcastindex", &[named(3, "Three")])
            .await
            .unwrap(),
        0
    );
}
