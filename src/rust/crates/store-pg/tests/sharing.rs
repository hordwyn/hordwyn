//! Sharing with linked people on Postgres (migration 0004, issues #13, #15, #19): what a
//! session consumed and its view, the origin of a copy, the receive choices and the offers of
//! earlier sessions are stored and read back.

mod common;

use domain::companion::{Receive, ShareOffer};
use domain::progress::Progress;

#[tokio::test]
async fn session_progress_copies_choices_and_offers_round_trip_on_postgres() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let (_, actor) = common::user(app, "robin").await;
    let (anna, _) = common::user(app, "anna").await;
    let show = common::item(app, "show", "A Show Watched Together").await;
    let anna_entry = app.create_companion(actor, "Anna").await.unwrap();
    let view = app
        .log_view_with(
            actor,
            show.id,
            Progress::Episode {
                season: 1,
                episode: 5,
            },
            None,
            None,
            vec![anna_entry.id],
        )
        .await
        .unwrap();

    // the session of the view: its step and its event
    let mut s = app.repos.sessions.by_event(view.id).await.unwrap().unwrap();
    assert_eq!(
        s.progress,
        Some(Progress::Episode {
            season: 1,
            episode: 5
        })
    );
    assert_eq!(s.event_id, Some(view.id));
    assert_eq!(s.copied_from, None);
    assert!(!s.copy_kept);

    // a copy names its original and keeps its mark
    let mut copy = s.clone();
    copy.id = domain::ids::SessionId(uuid::Uuid::from_u128(77));
    copy.owner = anna.id;
    copy.participants = vec![domain::session::Participant::new(anna.self_companion)];
    copy.event_id = None;
    copy.copied_from = Some(s.id);
    copy.copy_kept = true;
    app.repos.sessions.insert(&copy).await.unwrap();
    let copies = app.repos.sessions.copies_of(s.id).await.unwrap();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].copied_from, Some(s.id));
    assert!(copies[0].copy_kept);
    let window = app::ports::HistoryWindow {
        before: None,
        since: None,
        kinds: vec![],
        limit: 10,
    };
    let own = app
        .repos
        .sessions
        .by_owner_window(anna.id, &window)
        .await
        .unwrap();
    assert_eq!(own[0].copied_from, Some(s.id));

    // the event is gone (a deleted account): the session stays, without it
    s.event_id = None;
    app.repos.sessions.update(&s).await.unwrap();
    assert!(
        app.repos
            .sessions
            .by_event(view.id)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn receive_choices_and_offers_round_trip_on_postgres() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let (robin, actor) = common::user(app, "robin").await;
    let (anna, _) = common::user(app, "anna").await;
    let anna_entry = app.create_companion(actor, "Anna").await.unwrap();

    // receive choices: per person and the default
    let mut c = app
        .repos
        .companions
        .get(anna_entry.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(c.receive, None);
    c.receive = Some(Receive::Hide);
    app.repos.companions.update(&c).await.unwrap();
    let back = app.repos.companions.get(c.id).await.unwrap().unwrap();
    assert_eq!(back.receive, Some(Receive::Hide));
    let mut me = app.repos.users.get(robin.id).await.unwrap().unwrap();
    assert_eq!(me.receive_default, Receive::Auto);
    me.receive_default = Receive::Ask;
    app.repos.users.update(&me).await.unwrap();
    let me = app.repos.users.get(robin.id).await.unwrap().unwrap();
    assert_eq!(me.receive_default, Receive::Ask);
    let bad = sqlx::query("UPDATE users SET receive_default = 'maybe'")
        .execute(env.store.pool())
        .await;
    assert!(bad.is_err());

    // offers: made, renewed, dropped
    let offer = ShareOffer {
        receiver: anna.id,
        sharer: robin.id,
        created_at: chrono::DateTime::from_timestamp(1_800_000_000, 0).unwrap(),
    };
    app.repos.users.put_share_offer(&offer).await.unwrap();
    app.repos.users.put_share_offer(&offer).await.unwrap();
    assert_eq!(
        app.repos.users.share_offers(anna.id).await.unwrap(),
        vec![offer]
    );
    assert_eq!(
        app.repos.users.share_offers(robin.id).await.unwrap().len(),
        0
    );
    app.repos
        .users
        .drop_share_offer(anna.id, robin.id)
        .await
        .unwrap();
    assert_eq!(
        app.repos.users.share_offers(anna.id).await.unwrap().len(),
        0
    );
}
