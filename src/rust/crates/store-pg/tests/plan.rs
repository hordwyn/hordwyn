//! Package H on Postgres (migration 0008, DEC-959..): numbered lists, optional items, origins
//! and unresolved rows; what comes out for the items a person tracks; the dates the notice
//! job saw; suggestions, dismissals and the calendar feed.

mod common;

use app::ports::{ReleaseWhat, Suggestion};
use app::{SeasonFetch, SeasonKey};
use chrono::NaiveDate;
use domain::catalog::CatalogEpisode;
use domain::list::{ListOrigin, UnresolvedItem, Visibility};

fn day(s: &str) -> NaiveDate {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
}

#[tokio::test]
async fn lists_keep_numbering_optional_marks_origin_and_unresolved_rows() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let (_, me) = common::user(app, "robin").await;
    let a = common::item(app, "movie", "A").await;
    let b = common::item(app, "movie", "B").await;
    let list = app
        .create_list_with(
            me,
            app::NewList {
                name: "Saga".into(),
                description: None,
                numbered: true,
                origin: Some(ListOrigin::TmdbCollection { id: "10".into() }),
                items: vec![(a.id, Some("first".into()), false), (b.id, None, true)],
                unresolved: vec![UnresolvedItem {
                    kind: "movie".into(),
                    title: "Gone".into(),
                    year: Some(2001),
                    ids: vec!["tmdb:999".into()],
                    note: None,
                    optional: true,
                }],
            },
        )
        .await
        .unwrap();
    let read = app.list(me, list.id).await.unwrap();
    assert!(read.numbered);
    assert_eq!(
        read.origin,
        Some(ListOrigin::TmdbCollection { id: "10".into() })
    );
    assert!(!read.items[0].optional && read.items[1].optional);
    assert_eq!(read.items[0].note.as_deref(), Some("first"));
    assert_eq!(read.unresolved, list.unresolved);
    let copy = app.copy_list(me, list.id).await.unwrap();
    let copy = app.list(me, copy.id).await.unwrap();
    assert_eq!(
        copy.origin,
        Some(ListOrigin::List {
            id: list.id,
            token: None
        })
    );
    assert!(copy.unresolved.is_empty(), "a copy takes the items only");
    // deleting the list takes its unresolved rows
    app.delete_list(me, list.id).await.unwrap();
    assert_eq!(
        common::count(&env.store, "SELECT count(*) FROM list_unresolved").await,
        0
    );
}

#[tokio::test]
async fn releases_cover_episodes_new_seasons_and_dates_of_tracked_items() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let (_, me) = common::user(app, "robin").await;
    let (_, other) = common::user(app, "sam").await;
    let mut show = common::item(app, "show", "Severance").await;
    show.attributes = serde_json::json!({"seasons": [
        {"number": 1, "episode_count": 2, "air_date": "2026-01-01"},
        {"number": 2, "episode_count": 10, "air_date": "2027-01-10"}
    ]});
    app.repos.catalog.upsert(&show).await.unwrap();
    app.store_episodes(
        show.id,
        &[SeasonFetch {
            key: SeasonKey {
                number: 1,
                episode_count: 2,
                air_date: None,
            },
            connector: "tmdb".into(),
            languages: vec![],
            wanted: None,
            names: std::collections::BTreeMap::new(),
            episodes: vec![
                CatalogEpisode::new(1, 1, Some(day("2027-01-02")), None),
                CatalogEpisode::new(1, 2, Some(day("2027-01-02")), None),
            ],
        }],
    )
    .await
    .unwrap();
    let mut movie = common::item(app, "movie", "Dune Three").await;
    movie.attributes = serde_json::json!({"release_date": "2027-01-05"});
    app.repos.catalog.upsert(&movie).await.unwrap();
    let mut dropped = common::item(app, "movie", "Dropped").await;
    dropped.attributes = serde_json::json!({"release_date": "2027-01-03"});
    app.repos.catalog.upsert(&dropped).await.unwrap();

    app.add_to_library(me, show.id, None).await.unwrap();
    app.set_status(me, dropped.id, domain::kind::Status::new("dropped"), None)
        .await
        .unwrap();
    // the movie only on an own list (review H-3); the dropped one also on it
    let list = app
        .create_list(me, "Next", None, Visibility::Private)
        .await
        .unwrap();
    app.add_to_list(me, list.id, movie.id, None).await.unwrap();
    app.add_to_list(me, list.id, dropped.id, None)
        .await
        .unwrap();

    let rows = app
        .repos
        .plan
        .releases(me.user_id, day("2027-01-01"), day("2027-01-31"))
        .await
        .unwrap();
    let got: Vec<(NaiveDate, ReleaseWhat, Option<&str>)> = rows
        .iter()
        .map(|r| {
            (
                r.date,
                r.what,
                r.status.as_ref().map(domain::kind::Status::as_str),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (
                day("2027-01-02"),
                ReleaseWhat::Episode {
                    season: 1,
                    number: 1
                },
                Some("planned")
            ),
            (
                day("2027-01-02"),
                ReleaseWhat::Episode {
                    season: 1,
                    number: 2
                },
                Some("planned")
            ),
            (day("2027-01-05"), ReleaseWhat::Item, None),
            (
                day("2027-01-10"),
                ReleaseWhat::Season { season: 2 },
                Some("planned")
            ),
        ]
    );
    assert!(
        app.repos
            .plan
            .releases(other.user_id, day("2027-01-01"), day("2027-01-31"))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        app.repos.plan.users_tracking(movie.id).await.unwrap(),
        vec![me.user_id]
    );
    assert!(
        app.repos
            .plan
            .users_tracking(dropped.id)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn moved_release_dates_and_the_weekly_refresh() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let (_, me) = common::user(app, "robin").await;
    let mut movie = common::item(app, "movie", "Later").await;
    movie.attributes = serde_json::json!({"release_date": "2027-03-01"});
    app.repos.catalog.upsert(&movie).await.unwrap();
    let mut ended = common::item(app, "show", "Ended").await;
    ended.attributes = serde_json::json!({"airing_status": "ended"});
    app.repos.catalog.upsert(&ended).await.unwrap();
    let mut airing = common::item(app, "show", "Airing").await;
    airing.attributes = serde_json::json!({"airing_status": "returning_series"});
    app.repos.catalog.upsert(&airing).await.unwrap();
    let mut old = common::item(app, "movie", "Old").await;
    old.attributes = serde_json::json!({"release_date": "1999-03-01"});
    app.repos.catalog.upsert(&old).await.unwrap();
    let now = chrono::Utc::now();
    for i in [&mut movie, &mut ended, &mut airing, &mut old] {
        i.fetched_at = Some(now - chrono::Duration::days(2));
        app.repos.catalog.upsert(i).await.unwrap();
        app.add_to_library(me, i.id, None).await.unwrap();
    }
    let plan = &app.repos.plan;
    let today = day("2027-01-01");
    let mut due = plan
        .dates_to_refresh(today, now - chrono::Duration::days(1), 50)
        .await
        .unwrap();
    due.sort();
    let mut want = vec![movie.id, airing.id];
    want.sort();
    assert_eq!(due, want);
    assert!(
        plan.dates_to_refresh(today, now - chrono::Duration::days(3), 50)
            .await
            .unwrap()
            .is_empty(),
        "fetched since"
    );

    assert!(plan.moved_release_dates().await.unwrap().is_empty());
    assert_eq!(plan.see_release_dates(today, now).await.unwrap(), 1);
    assert_eq!(
        plan.see_release_dates(today, now).await.unwrap(),
        0,
        "twice"
    );
    movie.attributes = serde_json::json!({"release_date": "2027-04-01"});
    app.repos.catalog.upsert(&movie).await.unwrap();
    assert_eq!(
        plan.moved_release_dates().await.unwrap(),
        vec![(movie.id, day("2027-03-01"), day("2027-04-01"))]
    );
    plan.see_release_dates(today, now).await.unwrap();
    assert!(plan.moved_release_dates().await.unwrap().is_empty());
}

#[tokio::test]
async fn suggestions_dismissals_and_the_calendar_feed() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let (_, me) = common::user(app, "robin").await;
    let seed = common::item(app, "movie", "Heat").await;
    let a = common::item(app, "movie", "Ronin").await;
    let b = common::item(app, "movie", "Collateral").await;
    let plan = &app.repos.plan;
    let now = chrono::Utc::now();
    let row = |item, rank| Suggestion {
        item,
        seed: seed.id,
        seed_rating: 90,
        rank,
        fetched_at: now,
    };
    plan.put_suggestions(me.user_id, &[row(b.id, 1), row(a.id, 0), row(a.id, 2)])
        .await
        .unwrap();
    let got: Vec<_> = plan
        .suggestions(me.user_id)
        .await
        .unwrap()
        .into_iter()
        .map(|s| s.item)
        .collect();
    assert_eq!(got, vec![a.id, b.id]);
    plan.put_suggestions(me.user_id, &[row(b.id, 0)])
        .await
        .unwrap();
    assert_eq!(
        plan.suggestions(me.user_id).await.unwrap().len(),
        1,
        "replaced"
    );

    plan.set_dismissed(me.user_id, a.id, true, now)
        .await
        .unwrap();
    plan.set_dismissed(me.user_id, a.id, true, now)
        .await
        .unwrap();
    assert_eq!(plan.dismissed(me.user_id).await.unwrap(), vec![a.id]);
    // catalog retention keeps a dismissed item
    assert!(matches!(
        app.repos.catalog.delete_unreferenced(a.id).await.unwrap(),
        app::ports::Removal::Kept
    ));
    plan.set_dismissed(me.user_id, a.id, false, now)
        .await
        .unwrap();
    assert!(plan.dismissed(me.user_id).await.unwrap().is_empty());

    assert_eq!(plan.calendar_feed_since(me.user_id).await.unwrap(), None);
    plan.set_calendar_feed(me.user_id, Some("h1"), now)
        .await
        .unwrap();
    plan.set_calendar_feed(me.user_id, Some("h2"), now)
        .await
        .unwrap();
    assert_eq!(
        plan.calendar_feed_user("h1").await.unwrap(),
        None,
        "replaced"
    );
    assert_eq!(
        plan.calendar_feed_user("h2").await.unwrap(),
        Some(me.user_id)
    );
    plan.set_calendar_feed(me.user_id, None, now).await.unwrap();
    assert_eq!(plan.calendar_feed_user("h2").await.unwrap(), None);
}
