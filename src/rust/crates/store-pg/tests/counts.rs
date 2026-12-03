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
