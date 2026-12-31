//! #43: the backfill of sessions from before 1.1.0 (step, view, copy origin).

// one scenario on purpose: every kind of old session side by side
#![allow(clippy::too_many_lines)]

mod common;

use app::{BackfillGap, NewSession};
use domain::ids::SessionId;
use domain::progress::Progress;
use domain::session::{Participant, Session};
use testkit::TestEnv;

/// The session as 1.0 left it: no step, no view, no origin.
async fn as_in_1_0(env: &TestEnv, id: SessionId) -> Session {
    let mut s = env.app.repos.sessions.get(id).await.unwrap().unwrap();
    s.progress = None;
    s.event_id = None;
    s.copied_from = None;
    s.copy_kept = false;
    env.app.repos.sessions.update(&s).await.unwrap();
    s
}

async fn stored(env: &TestEnv, id: SessionId) -> Session {
    env.app.repos.sessions.get(id).await.unwrap().unwrap()
}

fn copy_id(original: SessionId, copier: domain::ids::UserId) -> SessionId {
    SessionId(uuid::Uuid::new_v5(&original.0, copier.0.as_bytes()))
}

#[tokio::test]
async fn old_sessions_get_their_step_view_and_origin_exactly_and_once() {
    let env = TestEnv::new();
    let (_, alice) = common::user(&env, "alice").await;
    let (bob_user, bob) = common::user(&env, "bob").await;
    let anna = env.app.create_companion(alice, "Anna").await.unwrap();
    let movie = common::item(&env.app, "movie", "Coco").await;
    let book = common::item(&env.app, "book", "Dune").await;
    let game = common::item(&env.app, "board_game", "Azul").await;

    // a view of a movie and a page of a book "watched with" Anna
    let op_movie = uuid::Uuid::from_u128(0xa1);
    let movie_view = env
        .app
        .log_view_with(
            alice,
            movie.id,
            Progress::Finished,
            None,
            Some(op_movie),
            vec![anna.id],
        )
        .await
        .unwrap();
    let movie_session = as_in_1_0(&env, app::view_session_id(alice.user_id, op_movie)).await;
    let op_book = uuid::Uuid::from_u128(0xa2);
    let page = Progress::Paged {
        page: Some(40),
        chapter: None,
        volume: None,
        edition: None,
    };
    let book_view = env
        .app
        .log_view_with(
            alice,
            book.id,
            page.clone(),
            None,
            Some(op_book),
            vec![anna.id],
        )
        .await
        .unwrap();
    let book_session = as_in_1_0(&env, app::view_session_id(alice.user_id, op_book)).await;

    // a play
    let play = env
        .app
        .log_session(
            alice,
            NewSession::new(game.id, vec![Participant::new(anna.id)]),
        )
        .await
        .unwrap();
    let play_event = play.event_id.unwrap();
    let play = as_in_1_0(&env, play.id).await;

    // a session an undo before 1.0.1 left behind
    let op_undone = uuid::Uuid::from_u128(0xa3);
    let undone = env
        .app
        .log_view_with(
            alice,
            movie.id,
            Progress::Finished,
            None,
            Some(op_undone),
            vec![anna.id],
        )
        .await
        .unwrap();
    let orphan_id = app::view_session_id(alice.user_id, op_undone);
    let orphan = stored(&env, orphan_id).await;
    env.app.undo_progress(alice, undone.id).await.unwrap();
    env.app.repos.sessions.insert(&orphan).await.unwrap();
    let orphan = as_in_1_0(&env, orphan_id).await;

    // a session logged by hand without a view
    let by_hand = env
        .app
        .log_session(
            alice,
            NewSession::new(movie.id, vec![Participant::new(anna.id)]),
        )
        .await
        .unwrap();

    // bob's "Copy to my log" of 1.0: the play (with its play event, the copy id as op id),
    // the movie (a finish) and the book (no event)
    let mut copies = Vec::new();
    for (original, progress) in [
        (
            &play,
            Some(Progress::Session {
                session_id: copy_id(play.id, bob.user_id),
            }),
        ),
        (&movie_session, Some(Progress::Finished)),
        (&book_session, None),
    ] {
        let copy = Session {
            id: copy_id(original.id, bob.user_id),
            owner: bob.user_id,
            item_id: original.item_id,
            started_at: original.started_at,
            duration_minutes: None,
            location: None,
            notes: None,
            participants: vec![Participant::new(bob_user.self_companion)],
            coop_outcome: None,
            incomplete: false,
            game_group_id: None,
            progress: None,
            event_id: None,
            copied_from: None,
            copy_kept: false,
            sheet: None,
        };
        env.app.repos.sessions.insert(&copy).await.unwrap();
        let event = match progress {
            Some(p) => Some(
                env.app
                    .log_progress(bob, copy.item_id, p, Some(copy.started_at), Some(copy.id.0))
                    .await
                    .unwrap(),
            ),
            None => None,
        };
        copies.push((copy, event));
    }

    // the dry run finds everything and writes nothing
    let dry = env.app.backfill_sessions(false).await.unwrap();
    let ids = |v: &[(Session, domain::ids::EventId)]| {
        let mut v: Vec<_> = v.iter().map(|(s, e)| (s.id, *e)).collect();
        v.sort_by_key(|x| x.0.0);
        v
    };
    let mut views = vec![
        (movie_session.id, movie_view.id),
        (book_session.id, book_view.id),
        (copies[1].0.id, copies[1].1.as_ref().unwrap().id),
    ];
    views.sort_by_key(|x| x.0.0);
    assert_eq!(ids(&dry.views), views);
    let mut plays = vec![
        (play.id, play_event),
        (copies[0].0.id, copies[0].1.as_ref().unwrap().id),
    ];
    plays.sort_by_key(|x| x.0.0);
    assert_eq!(ids(&dry.plays), plays);
    let mut origins: Vec<_> = dry.copies.iter().map(|(c, o)| (c.id, *o)).collect();
    origins.sort_by_key(|x| x.0.0);
    let mut want: Vec<_> = vec![
        (copies[0].0.id, play.id),
        (copies[1].0.id, movie_session.id),
        (copies[2].0.id, book_session.id),
    ];
    want.sort_by_key(|x| x.0.0);
    assert_eq!(origins, want);
    let mut gaps: Vec<_> = dry.gaps.iter().map(|(s, g)| (s.id, *g)).collect();
    gaps.sort_by_key(|x| x.0.0);
    let mut want = vec![
        (orphan.id, BackfillGap::UndoneView),
        (by_hand.id, BackfillGap::NoView),
        (copies[2].0.id, BackfillGap::CopyWithoutView),
    ];
    want.sort_by_key(|x| x.0.0);
    assert_eq!(gaps, want);
    assert_eq!(dry.changed(), 6);
    assert_eq!(
        stored(&env, movie_session.id).await,
        movie_session,
        "a dry run"
    );
    assert_eq!(stored(&env, copies[0].0.id).await, copies[0].0, "a dry run");

    // the apply fills exactly those
    let applied = env.app.backfill_sessions(true).await.unwrap();
    assert_eq!(applied.changed(), 6);
    let s = stored(&env, movie_session.id).await;
    assert_eq!(s.progress, Some(Progress::Finished));
    assert_eq!(s.event_id, Some(movie_view.id));
    assert_eq!(s.copied_from, None);
    let s = stored(&env, book_session.id).await;
    assert_eq!(s.progress, Some(page));
    assert_eq!(s.event_id, Some(book_view.id));
    let s = stored(&env, play.id).await;
    assert_eq!(
        s.progress,
        Some(Progress::Session {
            session_id: play.id
        })
    );
    assert_eq!(s.event_id, Some(play_event));
    let s = stored(&env, copies[1].0.id).await;
    assert_eq!(s.copied_from, Some(movie_session.id));
    assert!(s.copy_kept);
    assert_eq!(s.progress, Some(Progress::Finished));
    let s = stored(&env, copies[2].0.id).await;
    assert_eq!(s.copied_from, Some(book_session.id));
    assert!(s.copy_kept);
    assert_eq!(
        s.progress, None,
        "never guessed: bob logged no view of the book"
    );
    assert_eq!(stored(&env, orphan.id).await, orphan);
    assert_eq!(stored(&env, by_hand.id).await, by_hand);

    // a second run changes nothing and still names the gaps
    let again = env.app.backfill_sessions(true).await.unwrap();
    assert_eq!(again.changed(), 0);
    assert_eq!(again.gaps.len(), 3);
}

#[tokio::test]
async fn sessions_of_1_1_are_left_alone() {
    let env = TestEnv::new();
    let (_, alice) = common::user(&env, "alice").await;
    let anna = env.app.create_companion(alice, "Anna").await.unwrap();
    let movie = common::item(&env.app, "movie", "Up").await;
    env.app
        .log_view_with(
            alice,
            movie.id,
            Progress::Finished,
            None,
            Some(uuid::Uuid::from_u128(0xb1)),
            vec![anna.id],
        )
        .await
        .unwrap();
    let r = env.app.backfill_sessions(true).await.unwrap();
    assert_eq!(r.changed(), 0);
    assert_eq!(r.gaps, vec![]);
}
