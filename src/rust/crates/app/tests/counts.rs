//! Counts (issues #11, #14; design Q5, Q6, Q8): a book read again counts once more and its
//! pages count in the stats; an audiobook listened again likewise; earlier times are the
//! entry's own and never reach the stats; each episode has its views.

// one scenario per test, many assertions
#![allow(clippy::too_many_lines)]

mod common;

use app::{NewCatalogItem, SeasonFetch};
use chrono::{TimeZone, Utc};
use domain::catalog::ExternalId;
use domain::kind::{KindId, Status};
use domain::progress::Progress;
use testkit::TestEnv;

fn page(p: u32) -> Progress {
    Progress::Paged {
        page: Some(p),
        chapter: None,
        volume: None,
        edition: None,
    }
}

async fn with_attributes(
    env: &TestEnv,
    kind: &str,
    title: &str,
    attributes: serde_json::Value,
) -> domain::catalog::CatalogItem {
    env.app
        .upsert_catalog_item(NewCatalogItem {
            kind: KindId::new(kind).unwrap(),
            title: title.into(),
            original_title: None,
            year: Some(2001),
            description: None,
            external_ids: vec![ExternalId::new("test", title)],
            attributes,
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_book_read_again_counts_twice_and_its_pages_count() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "robin").await;
    let book = with_attributes(
        &env,
        "book",
        "The Long Shore",
        serde_json::json!({"page_count": 300}),
    )
    .await;
    let kind = env.app.kind(&book.kind).unwrap();
    let day = |d| Utc.with_ymd_and_hms(2026, 1, d, 20, 0, 0).unwrap();
    env.clock.set(day(1));
    env.app
        .log_progress(me, book.id, page(120), None, None)
        .await
        .unwrap();
    env.clock.set(day(2));
    env.app
        .log_progress(me, book.id, page(300), None, None)
        .await
        .unwrap();
    // "Finished" on a first read: the status, by hand
    env.app
        .set_status(me, book.id, Status::new(Status::COMPLETED), None)
        .await
        .unwrap();
    let history = |env: &TestEnv| {
        let app = env.app.clone();
        let id = book.id;
        async move { app.history(me, id).await.unwrap() }
    };
    let h = history(&env).await;
    assert_eq!(app::times(true, &kind, &book, &h), 1);

    // read again: the entry is In progress, the page starts at the beginning
    env.clock.set(day(10));
    let start = env
        .app
        .log_progress(me, book.id, Progress::Rewatch, None, None)
        .await
        .unwrap();
    assert_eq!(
        start.status_change.as_ref().map(|c| c.to.as_str()),
        Some(Status::IN_PROGRESS)
    );
    let entry = env.app.entry(me, book.id).await.unwrap().unwrap();
    assert!(
        entry.completed.is_some(),
        "the first read keeps its completion"
    );
    let h = history(&env).await;
    let summary = domain::progress::ProgressSummary::of(&h);
    assert_eq!((summary.page, summary.pages_read), (None, 300));
    assert_eq!(app::times(false, &kind, &book, &h), 1);
    env.clock.set(day(11));
    env.app
        .log_progress(me, book.id, page(150), None, None)
        .await
        .unwrap();
    // the last page finishes the read again: Completed by the event, counted
    env.clock.set(day(12));
    let last = env
        .app
        .log_progress(me, book.id, page(300), None, None)
        .await
        .unwrap();
    assert_eq!(
        last.status_change.as_ref().map(|c| c.to.as_str()),
        Some(Status::COMPLETED)
    );
    // "Finished" writes Completed after the page: nothing changes
    env.app
        .set_status(me, book.id, Status::new(Status::COMPLETED), None)
        .await
        .unwrap();
    let h = history(&env).await;
    assert_eq!(app::times(true, &kind, &book, &h), 2);
    assert_eq!(app::pass_at(&kind, &book, &h), Some(day(12)));
    assert_eq!(domain::progress::ProgressSummary::of(&h).pages_read, 600);

    // a third time, finished by the status half way: the run ends at the last page
    env.clock.set(day(20));
    env.app
        .log_progress(me, book.id, Progress::Rewatch, None, None)
        .await
        .unwrap();
    env.clock.set(day(21));
    env.app
        .log_progress(me, book.id, page(50), None, None)
        .await
        .unwrap();
    env.clock.set(day(22));
    let entry = env
        .app
        .set_status(me, book.id, Status::new(Status::COMPLETED), None)
        .await
        .unwrap();
    assert_eq!(entry.status.value.as_str(), Status::COMPLETED);
    let h = history(&env).await;
    assert_eq!(app::times(true, &kind, &book, &h), 3);
    assert_eq!(domain::progress::ProgressSummary::of(&h).pages_read, 900);

    // the stats: three completions (the first by hand, two by events), every page read
    let totals = env.app.stats_totals(me).await.unwrap();
    assert_eq!(totals.overall.amounts.completions, 3);
    assert_eq!(totals.overall.amounts.pages, 900);
}

#[tokio::test]
async fn an_audiobook_listened_again_counts_and_a_movie_has_no_run() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "anna").await;
    let audio = with_attributes(
        &env,
        "audiobook",
        "Harbour Voices",
        serde_json::json!({"duration_seconds": 3600}),
    )
    .await;
    let kind = env.app.kind(&audio.kind).unwrap();
    env.app
        .log_progress(
            me,
            audio.id,
            Progress::Position { seconds: 3600 },
            None,
            None,
        )
        .await
        .unwrap();
    env.app
        .set_status(me, audio.id, Status::new(Status::COMPLETED), None)
        .await
        .unwrap();
    env.clock.advance(chrono::Duration::hours(1));
    env.app
        .log_progress(me, audio.id, Progress::Rewatch, None, None)
        .await
        .unwrap();
    env.clock.advance(chrono::Duration::hours(1));
    env.app
        .log_progress(
            me,
            audio.id,
            Progress::Position { seconds: 600 },
            None,
            None,
        )
        .await
        .unwrap();
    env.clock.advance(chrono::Duration::hours(1));
    let end = env
        .app
        .log_progress(
            me,
            audio.id,
            Progress::Position { seconds: 3600 },
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        end.status_change.as_ref().map(|c| c.to.as_str()),
        Some(Status::COMPLETED)
    );
    let h = env.app.history(me, audio.id).await.unwrap();
    assert_eq!(app::times(true, &kind, &audio, &h), 2);
    let totals = env.app.stats_totals(me).await.unwrap();
    assert_eq!(totals.overall.amounts.completions, 2);

    // a movie is watched again by another finish: no run
    let movie = common::item(&env.app, "movie", "Harbour Lights").await;
    env.app
        .log_progress(me, movie.id, Progress::Finished, None, None)
        .await
        .unwrap();
    assert!(
        env.app
            .log_progress(me, movie.id, Progress::Rewatch, None, None)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn earlier_times_are_the_entrys_own_and_never_reach_the_stats() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "ben").await;
    let book = common::item(&env.app, "book", "Old Friends").await;
    env.app
        .set_status(me, book.id, Status::new(Status::COMPLETED), None)
        .await
        .unwrap();
    let before = env.app.stats_totals(me).await.unwrap();
    let entry = env.app.set_earlier_passes(me, book.id, 3).await.unwrap();
    assert_eq!(entry.earlier_passes, 3);
    assert_eq!(
        env.app
            .entry(me, book.id)
            .await
            .unwrap()
            .unwrap()
            .earlier_passes,
        3
    );
    assert!(env.app.set_earlier_passes(me, book.id, 1000).await.is_err());
    assert_eq!(env.app.stats_totals(me).await.unwrap(), before);
    assert_eq!(env.app.history(me, book.id).await.unwrap().len(), 0);
    let entry = env.app.set_earlier_passes(me, book.id, 0).await.unwrap();
    assert_eq!(entry.earlier_passes, 0);
}

#[tokio::test]
async fn each_episode_has_its_views() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "robin").await;
    let show = common::item(&env.app, "show", "Signal Hill").await;
    let ep = |e| Progress::Episode {
        season: 1,
        episode: e,
    };
    for e in [1, 2, 1] {
        env.app
            .log_progress(me, show.id, ep(e), None, None)
            .await
            .unwrap();
        env.clock.advance(chrono::Duration::minutes(1));
    }
    let h = env.app.history(me, show.id).await.unwrap();
    let views = app::episode_view_counts(&h);
    assert_eq!(views.get(&(1, 1)), Some(&2));
    assert_eq!(views.get(&(1, 2)), Some(&1));
    let _ = SeasonFetch::clone;
}
