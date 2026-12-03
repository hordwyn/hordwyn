//! Issues #10 and #14 on Postgres (migration 0003): a person's language for titles and names
//! and the earlier times of an entry are stored and read back; earlier times never mark the
//! stats of the entry stale (they never reach stats, goals or the history).

mod common;

use domain::kind::Status;

#[tokio::test]
async fn content_language_and_earlier_times_round_trip_on_postgres() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let (mut robin, actor) = common::user(app, "robin").await;
    assert_eq!(robin.content_language, None);
    robin.content_language = Some("ru".into());
    app.repos.users.update(&robin).await.unwrap();
    let back = app.repos.users.get(robin.id).await.unwrap().unwrap();
    assert_eq!(back.content_language.as_deref(), Some("ru"));

    let book = common::item(app, "book", "A Book Read Before").await;
    let mut entry = app
        .add_to_library(actor, book.id, Some(Status::new(Status::COMPLETED)))
        .await
        .unwrap();
    assert_eq!(entry.earlier_passes, 0);
    let dirty = "SELECT COUNT(*) FROM stats_dirty";
    sqlx::query("DELETE FROM stats_dirty")
        .execute(env.store.pool())
        .await
        .unwrap();
    entry.earlier_passes = 3;
    app.repos.library.upsert(&entry).await.unwrap();
    let back = app
        .repos
        .library
        .get(robin.id, book.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(back.earlier_passes, 3);
    assert_eq!(common::count(&env.store, dirty).await, 0);
    let page = app.repos.library.page(robin.id, None, 10).await.unwrap();
    assert_eq!(page.entries[0].earlier_passes, 3);
    let hits = app
        .repos
        .library
        .query(
            robin.id,
            &app::ports::LibraryFilter {
                limit: 10,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(hits.hits[0].entry.earlier_passes, 3);

    // 0..=999
    let too_many = sqlx::query("UPDATE library_entries SET earlier_passes = 1000")
        .execute(env.store.pool())
        .await;
    assert!(too_many.is_err());
}

/// Issue #11 (DEC-892): a book read again counts its pages from page 0 again, in the cache,
/// the full statement and a window alike, and its finish is one more completion.
#[tokio::test]
async fn a_read_again_counts_its_pages_in_every_statistics_statement() {
    use app::ports::ProgressRepo;
    use chrono::{Duration, TimeZone, Utc};
    use domain::progress::Progress;
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let (_, me) = common::user(app, "anna").await;
    let mut item = common::item(app, "book", "The Long Shore").await;
    item.attributes = serde_json::json!({"page_count": 300});
    app.repos.catalog.upsert(&item).await.unwrap();
    let start = Utc.with_ymd_and_hms(2026, 11, 20, 12, 0, 0).unwrap();
    let at = |h: i64| start + Duration::hours(h);
    let page = |p| Progress::Paged {
        page: Some(p),
        chapter: None,
        volume: None,
        edition: None,
    };
    app.log_progress(me, item.id, page(300), Some(at(0)), None)
        .await
        .unwrap();
    app.set_status(me, item.id, Status::new(Status::COMPLETED), None)
        .await
        .unwrap();
    for (h, p) in [(2, Progress::Rewatch), (3, page(100)), (4, page(300))] {
        app.log_progress(me, item.id, p, Some(at(h)), None)
            .await
            .unwrap();
    }
    let sum = |rows: &[app::MonthAmounts]| {
        (
            rows.iter().map(|m| m.amounts.pages).sum::<u64>(),
            rows.iter().map(|m| m.amounts.completions).sum::<u64>(),
        )
    };
    let cached = ProgressRepo::month_amounts(&env.store, me.user_id, "UTC")
        .await
        .unwrap();
    assert_eq!(sum(&cached), (600, 2), "300, then 100 + 200 again");
    let full = env
        .store
        .month_amounts_full(me.user_id, "UTC")
        .await
        .unwrap();
    assert_eq!(sum(&full), (600, 2));
    let window = ProgressRepo::window_amounts(&env.store, me.user_id, at(-24), at(24))
        .await
        .unwrap();
    assert_eq!(window.iter().map(|k| k.amounts.pages).sum::<u64>(), 600);
}
