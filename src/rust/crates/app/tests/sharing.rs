//! Sharing with linked people (1.1.0, package C, docs/design/sharing.md): linking both ways
//! (#15), people added to a view afterwards (#13), and the receiver's choice of how sessions
//! arrive, with automatic copies that follow the original and the offer of earlier sessions
//! (#19).

mod common;

use app::{AppError, NewSession};
use domain::companion::Receive;
use domain::ids::{CompanionId, ItemId};
use domain::progress::{Progress, effective};
use domain::session::Participant;
use domain::user::Actor;
use testkit::TestEnv;

struct Pair {
    robin: Actor,
    anna: Actor,
    /// Robin's entry for anna (linked to her).
    anna_entry: CompanionId,
    /// Anna's entry for robin (added when she accepted), if she kept the tick.
    robin_entry: Option<CompanionId>,
}

/// Robin asks anna to accept that his entry "Anna" is her; she accepts, adding robin to her
/// people when `add_back`.
async fn linked(env: &TestEnv, add_back: bool) -> Pair {
    let (_, robin) = common::user(env, "robin").await;
    let (anna_user, anna) = common::user(env, "anna").await;
    let c = env.app.create_companion(robin, "Anna").await.unwrap();
    let req = env
        .app
        .request_link(robin, c.id, anna_user.id)
        .await
        .unwrap();
    env.app
        .accept_link_adding(anna, req.id, add_back)
        .await
        .unwrap();
    let robin_entry = env
        .app
        .companions(anna)
        .await
        .unwrap()
        .into_iter()
        .find(|x| x.linked_user == Some(robin.user_id) && !x.is_self)
        .map(|x| x.id);
    Pair {
        robin,
        anna,
        anna_entry: c.id,
        robin_entry,
    }
}

fn episode(season: u32, episode: u32) -> Progress {
    Progress::Episode { season, episode }
}

/// The social notifications so far (sign-ups announce themselves to admins as well).
fn social(env: &TestEnv) -> Vec<String> {
    env.notifications
        .events()
        .into_iter()
        .filter(|e| e.starts_with("social."))
        .collect()
}

async fn views(env: &TestEnv, who: Actor, item: ItemId) -> Vec<Progress> {
    let all = env.app.progress(who, item).await.unwrap();
    effective(&all)
        .into_iter()
        .map(|e| e.progress.clone())
        .collect()
}

// ------------------------------------------------------------------ #15 linking both ways

#[tokio::test]
async fn accepting_a_link_adds_the_requester_to_the_accepters_people() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let entry = env
        .app
        .companion(p.anna, p.robin_entry.unwrap())
        .await
        .unwrap();
    assert_eq!(entry.name, "ROBIN");
    assert_eq!(entry.linked_user, Some(p.robin.user_id));
    assert_eq!(env.app.one_way_links(p.anna).await.unwrap().len(), 0);
    assert_eq!(env.app.one_way_links(p.robin).await.unwrap().len(), 0);
}

#[tokio::test]
async fn an_unticked_accept_leaves_a_one_way_link_that_can_be_added_later() {
    let env = TestEnv::new();
    let p = linked(&env, false).await;
    assert_eq!(p.robin_entry, None);
    let one_way = env.app.one_way_links(p.anna).await.unwrap();
    assert_eq!(one_way, vec![(p.robin.user_id, "ROBIN".to_string())]);
    let added = env
        .app
        .add_linked_person(p.anna, p.robin.user_id)
        .await
        .unwrap();
    assert_eq!(added.linked_user, Some(p.robin.user_id));
    assert_eq!(env.app.one_way_links(p.anna).await.unwrap().len(), 0);
    // adding twice gives the same entry
    let again = env
        .app
        .add_linked_person(p.anna, p.robin.user_id)
        .await
        .unwrap();
    assert_eq!(again.id, added.id);
    // only accounts linked to the actor can be added this way
    let (_, carl) = common::user(&env, "carl").await;
    assert!(matches!(
        env.app.add_linked_person(p.anna, carl.user_id).await,
        Err(AppError::Forbidden)
    ));
}

// ------------------------------------------------------------------ #13 people afterwards

#[tokio::test]
async fn people_join_a_logged_view_without_a_second_view() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let show = common::item(&env.app, "show", "Dark").await;
    let ben = env.app.create_companion(robin, "Ben").await.unwrap();
    let carl = env.app.create_companion(robin, "Carl").await.unwrap();
    let e = env
        .app
        .log_progress(robin, show.id, episode(1, 2), None, None)
        .await
        .unwrap();
    let s = env
        .app
        .add_people_to_view(robin, e.id, vec![ben.id])
        .await
        .unwrap();
    assert_eq!(s.progress, Some(episode(1, 2)));
    assert_eq!(s.event_id, Some(e.id));
    assert_eq!(s.started_at, e.occurred_at);
    assert_eq!(s.participants.len(), 2, "robin and ben");
    // more people join the same session; nobody twice, no view counted twice
    let s2 = env
        .app
        .add_people_to_view(robin, e.id, vec![ben.id, carl.id])
        .await
        .unwrap();
    assert_eq!(s2.id, s.id);
    assert_eq!(s2.participants.len(), 3);
    assert_eq!(views(&env, robin, show.id).await, vec![episode(1, 2)]);
    assert_eq!(env.app.my_sessions(robin).await.unwrap().len(), 1);
    // undo of the view takes its session with it
    env.app.undo_progress(robin, e.id).await.unwrap();
    assert_eq!(env.app.my_sessions(robin).await.unwrap().len(), 0);
}

#[tokio::test]
async fn people_join_a_view_logged_with_people_and_only_own_views() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let (_, eve) = common::user(&env, "eve").await;
    let movie = common::item(&env.app, "movie", "Heat").await;
    let ben = env.app.create_companion(robin, "Ben").await.unwrap();
    let carl = env.app.create_companion(robin, "Carl").await.unwrap();
    let e = env
        .app
        .log_view_with(
            robin,
            movie.id,
            Progress::Finished,
            None,
            None,
            vec![ben.id],
        )
        .await
        .unwrap();
    let s = env
        .app
        .add_people_to_view(robin, e.id, vec![carl.id])
        .await
        .unwrap();
    assert_eq!(s.participants.len(), 3);
    assert_eq!(env.app.my_sessions(robin).await.unwrap().len(), 1);
    assert!(env.app.add_people_to_view(eve, e.id, vec![]).await.is_err());
}

// ------------------------------------------------------------------ #19 automatic copies

#[tokio::test]
async fn a_show_episode_arrives_in_the_receivers_log_with_the_episode() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let show = common::item(&env.app, "show", "The Wire").await;
    // anna watched S1 E5 on another evening: the copy is a further view
    env.app
        .log_progress(p.anna, show.id, episode(1, 5), None, None)
        .await
        .unwrap();
    env.clock.advance(chrono::Duration::days(1));
    let e = env
        .app
        .log_view_with(
            p.robin,
            show.id,
            episode(1, 5),
            None,
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    assert_eq!(
        views(&env, p.anna, show.id).await,
        vec![episode(1, 5), episode(1, 5)]
    );
    let hers = env.app.my_sessions(p.anna).await.unwrap();
    assert_eq!(hers.len(), 1);
    let copy = &hers[0];
    let original = env
        .app
        .repos
        .sessions
        .by_event(e.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(copy.copied_from, Some(original.id));
    assert!(!copy.copy_kept);
    assert_eq!(copy.progress, Some(episode(1, 5)));
    assert_eq!(copy.started_at, e.occurred_at);
    let anna = env.app.user(p.anna.user_id).await.unwrap();
    let ids: Vec<_> = copy.participants.iter().map(|x| x.companion_id).collect();
    assert_eq!(ids, vec![anna.self_companion, p.robin_entry.unwrap()]);
    // announced with an undo, and not shown again as a shared row
    let n = env.notifications.all();
    let copied: Vec<_> = n
        .iter()
        .filter(|n| n.event == "social.session_copied")
        .collect();
    assert_eq!(copied.len(), 1);
    assert_eq!(copied[0].dedupe_key, format!("copy:{}", copy.id.0));
    assert_eq!(env.app.shared_sessions(p.anna).await.unwrap().len(), 0);
    // the copy names robin's entry, but it never travels back to robin
    assert_eq!(env.app.my_sessions(p.robin).await.unwrap().len(), 1);
    assert_eq!(views(&env, p.robin, show.id).await, vec![episode(1, 5)]);
    assert_eq!(env.app.shared_sessions(p.robin).await.unwrap().len(), 0);
}

#[tokio::test]
async fn a_play_arrives_with_the_receivers_own_score() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let game = common::item(&env.app, "board_game", "Azul").await;
    let mut theirs = Participant::new(p.anna_entry);
    theirs.score = Some(61.0);
    theirs.winner = true;
    env.app
        .log_session(p.robin, NewSession::new(game.id, vec![theirs]))
        .await
        .unwrap();
    let hers = env.app.my_sessions(p.anna).await.unwrap();
    assert_eq!(hers.len(), 1);
    assert_eq!(hers[0].participants[0].score, Some(61.0));
    assert!(hers[0].participants[0].winner);
    assert_eq!(
        views(&env, p.anna, game.id).await,
        vec![Progress::Session {
            session_id: hers[0].id
        }]
    );
}

#[tokio::test]
async fn a_view_dated_before_the_receivers_rewatch_run_still_arrives() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let show = common::item(&env.app, "show", "Lost").await;
    let earlier = env.clock.now_for_tests();
    env.app
        .log_progress(p.anna, show.id, episode(1, 1), None, None)
        .await
        .unwrap();
    env.app
        .set_status(
            p.anna,
            show.id,
            domain::kind::Status::new(domain::kind::Status::COMPLETED),
            None,
        )
        .await
        .unwrap();
    env.clock.advance(chrono::Duration::hours(2));
    env.app
        .log_progress(p.anna, show.id, Progress::Rewatch, None, None)
        .await
        .unwrap();
    // robin logs a view of an evening before anna's run started
    env.app
        .log_view_with(
            p.robin,
            show.id,
            episode(1, 3),
            Some(earlier + chrono::Duration::minutes(30)),
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    assert!(views(&env, p.anna, show.id).await.contains(&episode(1, 3)));
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 1);
}

#[tokio::test]
async fn ask_me_shows_a_shared_row_and_dont_show_hides_everything() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let movie = common::item(&env.app, "movie", "Coco").await;
    let entry = p.robin_entry.unwrap();
    env.app
        .set_receive(p.anna, entry, Some(Receive::Ask))
        .await
        .unwrap();
    assert_eq!(
        env.app
            .receive_choice(p.anna.user_id, p.robin.user_id)
            .await
            .unwrap(),
        Receive::Ask
    );
    env.app
        .log_view_with(
            p.robin,
            movie.id,
            Progress::Finished,
            None,
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 0);
    assert_eq!(env.app.shared_sessions(p.anna).await.unwrap().len(), 1);
    assert_eq!(
        social(&env),
        vec![
            "social.link_request",
            "social.link_accepted",
            "social.session_shared"
        ]
    );

    env.app
        .set_receive(p.anna, entry, Some(Receive::Hide))
        .await
        .unwrap();
    env.app
        .log_view_with(
            p.robin,
            movie.id,
            Progress::Finished,
            None,
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    assert_eq!(env.app.shared_sessions(p.anna).await.unwrap().len(), 0);
    let q = app::ActivityQuery {
        shared_only: true,
        ..Default::default()
    };
    assert_eq!(
        env.app.activity_feed(p.anna, q).await.unwrap().rows.len(),
        0
    );
    assert_eq!(social(&env).len(), 3, "nothing announced");
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 0);
}

#[tokio::test]
async fn the_default_of_privacy_applies_without_a_choice_per_person() {
    let env = TestEnv::new();
    let p = linked(&env, false).await;
    let movie = common::item(&env.app, "movie", "Up").await;
    env.app
        .set_receive_default(p.anna, Receive::Ask)
        .await
        .unwrap();
    env.app
        .log_view_with(
            p.robin,
            movie.id,
            Progress::Finished,
            None,
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 0);
    assert_eq!(env.app.shared_sessions(p.anna).await.unwrap().len(), 1);
}

#[tokio::test]
async fn nothing_reaches_the_receiver_when_the_sharer_does_not_share() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let movie = common::item(&env.app, "movie", "Alien").await;
    env.app.set_privacy(p.robin, false).await.unwrap();
    env.app
        .log_view_with(
            p.robin,
            movie.id,
            Progress::Finished,
            None,
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 0);
    assert_eq!(views(&env, p.anna, movie.id).await.len(), 0);
    assert_eq!(social(&env).len(), 2, "only the link");
    // switching sharing on later copies nothing by itself; the offer asks first
    env.app.set_privacy(p.robin, true).await.unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 0);
    let offers = env.app.share_offers(p.anna).await.unwrap();
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].sessions.len(), 1);
}

#[tokio::test]
async fn undo_by_the_sharer_removes_an_untouched_copy_and_keeps_a_changed_one() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let show = common::item(&env.app, "show", "Fargo").await;
    let e = env
        .app
        .log_view_with(
            p.robin,
            show.id,
            episode(1, 1),
            None,
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 1);
    env.app.undo_progress(p.robin, e.id).await.unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 0);
    assert_eq!(views(&env, p.anna, show.id).await.len(), 0);

    // anna changes the next copy (adds ben to it): it is hers now
    let ben = env.app.create_companion(p.anna, "Ben").await.unwrap();
    let e2 = env
        .app
        .log_view_with(
            p.robin,
            show.id,
            episode(1, 2),
            None,
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    let copy = env.app.my_sessions(p.anna).await.unwrap().remove(0);
    let changed = env
        .app
        .add_people_to_view(p.anna, copy.event_id.unwrap(), vec![ben.id])
        .await
        .unwrap();
    assert!(changed.copy_kept);
    env.app.undo_progress(p.robin, e2.id).await.unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 1);
    assert_eq!(views(&env, p.anna, show.id).await, vec![episode(1, 2)]);
}

#[tokio::test]
async fn deleting_a_play_removes_the_automatic_copy_but_not_one_copied_by_hand() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let game = common::item(&env.app, "board_game", "Root").await;
    let s = env
        .app
        .log_session(
            p.robin,
            NewSession::new(game.id, vec![Participant::new(p.anna_entry)]),
        )
        .await
        .unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 1);
    env.app.delete_session(p.robin, s.id).await.unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 0);
    assert_eq!(views(&env, p.anna, game.id).await.len(), 0);

    // "Ask me": a copy by hand stays
    env.app
        .set_receive(p.anna, p.robin_entry.unwrap(), Some(Receive::Ask))
        .await
        .unwrap();
    let s2 = env
        .app
        .log_session(
            p.robin,
            NewSession::new(game.id, vec![Participant::new(p.anna_entry)]),
        )
        .await
        .unwrap();
    let copy = env.app.claim_session(p.anna, s2.id).await.unwrap();
    assert!(copy.copy_kept);
    env.app.delete_session(p.robin, s2.id).await.unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_claim_of_an_automatic_copy_keeps_it() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let movie = common::item(&env.app, "movie", "Jaws").await;
    let e = env
        .app
        .log_view_with(
            p.robin,
            movie.id,
            Progress::Finished,
            None,
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    let s = env
        .app
        .repos
        .sessions
        .by_event(e.id)
        .await
        .unwrap()
        .unwrap();
    let copy = env.app.claim_session(p.anna, s.id).await.unwrap();
    assert!(copy.copy_kept);
    assert_eq!(views(&env, p.anna, movie.id).await.len(), 1);
    env.app.undo_progress(p.robin, e.id).await.unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 1);
}

#[tokio::test]
async fn the_receivers_undo_is_not_undone_by_a_later_change() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let movie = common::item(&env.app, "movie", "Ran").await;
    let e = env
        .app
        .log_view_with(
            p.robin,
            movie.id,
            Progress::Finished,
            None,
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    let copy = env.app.my_sessions(p.anna).await.unwrap().remove(0);
    env.app.undo_copy(p.anna, copy.id).await.unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 0);
    assert_eq!(views(&env, p.anna, movie.id).await.len(), 0);
    // undo again: nothing left to do
    env.app.undo_copy(p.anna, copy.id).await.unwrap();
    // robin adds ben to the view afterwards: anna's copy does not come back
    let ben = env.app.create_companion(p.robin, "Ben").await.unwrap();
    env.app
        .add_people_to_view(p.robin, e.id, vec![ben.id])
        .await
        .unwrap();
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 0);
    // the shared row is there again, and a copy by hand still works
    let shared = env.app.shared_sessions(p.anna).await.unwrap();
    assert_eq!(shared.len(), 1);
    let mine = env.app.claim_session(p.anna, shared[0].id).await.unwrap();
    assert!(mine.copy_kept);
    assert_eq!(
        views(&env, p.anna, movie.id).await,
        vec![Progress::Finished]
    );
    // only the receiver undoes her copies
    assert!(env.app.undo_copy(p.robin, mine.id).await.is_err());
}

#[tokio::test]
async fn a_person_added_to_a_view_afterwards_gets_it_automatically() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let show = common::item(&env.app, "show", "Twin Peaks").await;
    let e = env
        .app
        .log_progress(p.robin, show.id, episode(2, 1), None, None)
        .await
        .unwrap();
    env.app
        .add_people_to_view(p.robin, e.id, vec![p.anna_entry])
        .await
        .unwrap();
    assert_eq!(views(&env, p.anna, show.id).await, vec![episode(2, 1)]);
    // adding the same person again sends nothing twice
    env.app
        .add_people_to_view(p.robin, e.id, vec![p.anna_entry])
        .await
        .unwrap();
    assert_eq!(views(&env, p.anna, show.id).await, vec![episode(2, 1)]);
}

// ------------------------------------------------------------------ Q9 browser language

#[tokio::test]
async fn the_browser_language_becomes_the_title_language_once() {
    let env = TestEnv::new();
    let (robin, actor) = common::user(&env, "robin").await;
    assert_eq!(robin.content_language, None);
    let set = env
        .app
        .adopt_title_language(robin.id, Some("ru-RU,ru;q=0.9,en;q=0.8"))
        .await
        .unwrap();
    assert_eq!(set, Some("ru"));
    let u = env.app.user(robin.id).await.unwrap();
    assert_eq!(u.content_language.as_deref(), Some("ru"));
    assert_eq!(u.locale, None, "the app language stays automatic");
    // a chosen language stays
    env.app
        .set_content_language(actor, Some("de"))
        .await
        .unwrap();
    assert_eq!(
        env.app
            .adopt_title_language(robin.id, Some("fr"))
            .await
            .unwrap(),
        None
    );
    let u = env.app.user(robin.id).await.unwrap();
    assert_eq!(u.content_language.as_deref(), Some("de"));
    // nothing offered, nothing set
    let (ben, _) = common::user(&env, "ben").await;
    assert_eq!(
        env.app
            .adopt_title_language(ben.id, Some("xx"))
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        env.app.adopt_title_language(ben.id, None).await.unwrap(),
        None
    );
}

// ------------------------------------------------------------------ #19 earlier sessions

#[tokio::test]
async fn a_late_link_offers_the_earlier_sessions_once() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let (anna_user, anna) = common::user(&env, "anna").await;
    let movie = common::item(&env.app, "movie", "Brazil").await;
    let show = common::item(&env.app, "show", "Ozark").await;
    let entry = env.app.create_companion(robin, "Anna").await.unwrap();
    for item in [movie.id, show.id] {
        let progress = if item == movie.id {
            Progress::Finished
        } else {
            episode(1, 4)
        };
        env.app
            .log_view_with(robin, item, progress, None, None, vec![entry.id])
            .await
            .unwrap();
        env.clock.advance(chrono::Duration::hours(1));
    }
    let req = env
        .app
        .request_link(robin, entry.id, anna_user.id)
        .await
        .unwrap();
    env.app
        .accept_link_adding(anna, req.id, true)
        .await
        .unwrap();
    // nothing is copied before anna answers
    assert_eq!(env.app.my_sessions(anna).await.unwrap().len(), 0);
    let offers = env.app.share_offers(anna).await.unwrap();
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].sharer, robin.user_id);
    assert_eq!(offers[0].name, "ROBIN");
    assert_eq!(offers[0].sessions.len(), 2);
    assert!(social(&env).contains(&"social.share_offer".to_string()));
    // the offer is still there when read again (a reload)
    assert_eq!(env.app.share_offers(anna).await.unwrap().len(), 1);
    // she unticks the movie
    let show_session = offers[0]
        .sessions
        .iter()
        .find(|s| s.item_id == show.id)
        .unwrap()
        .id;
    let copies = env
        .app
        .answer_share_offer(anna, robin.user_id, &[show_session])
        .await
        .unwrap();
    assert_eq!(copies.len(), 1);
    assert!(copies[0].copy_kept, "her answer copies by hand");
    assert_eq!(views(&env, anna, show.id).await, vec![episode(1, 4)]);
    assert_eq!(views(&env, anna, movie.id).await.len(), 0);
    assert_eq!(env.app.share_offers(anna).await.unwrap().len(), 0);
}

#[tokio::test]
async fn switching_to_automatic_offers_what_came_before_and_dismiss_copies_nothing() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let movie = common::item(&env.app, "movie", "Solaris").await;
    let entry = p.robin_entry.unwrap();
    env.app
        .set_receive(p.anna, entry, Some(Receive::Ask))
        .await
        .unwrap();
    env.app
        .log_view_with(
            p.robin,
            movie.id,
            Progress::Finished,
            None,
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    assert_eq!(env.app.share_offers(p.anna).await.unwrap().len(), 0);
    env.app
        .set_receive(p.anna, entry, Some(Receive::Auto))
        .await
        .unwrap();
    let offers = env.app.share_offers(p.anna).await.unwrap();
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].sessions.len(), 1);
    env.app
        .answer_share_offer(p.anna, p.robin.user_id, &[])
        .await
        .unwrap();
    assert_eq!(env.app.share_offers(p.anna).await.unwrap().len(), 0);
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 0);
}

#[tokio::test]
async fn an_accepted_invite_offers_the_inviters_earlier_sessions() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let movie = common::item(&env.app, "movie", "Amelie").await;
    let entry = env.app.create_companion(robin, "Ben").await.unwrap();
    env.app
        .log_view_with(
            robin,
            movie.id,
            Progress::Finished,
            None,
            None,
            vec![entry.id],
        )
        .await
        .unwrap();
    let (_, token) = env
        .app
        .promote_companion(robin, entry.id, None)
        .await
        .unwrap();
    let ben = env.app.accept_invite(&token, "ben", "Ben").await.unwrap();
    let ben = Actor {
        user_id: ben.id,
        role: ben.role,
    };
    let offers = env.app.share_offers(ben).await.unwrap();
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].sessions.len(), 1);
}

// ------------------------------------------------------------------ both logged it (DEC-913)

fn page(p: u32) -> Progress {
    Progress::Paged {
        page: Some(p),
        chapter: None,
        volume: None,
        edition: None,
    }
}

/// Anna logs the step herself at 20:00, robin logs it with her at 20:05: the copy joins her
/// view (it shows "with" robin) instead of counting a second one, and robin's undo takes
/// the copy but leaves her own view.
#[tokio::test]
async fn a_step_both_logged_the_same_evening_counts_once() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let show = common::item(&env.app, "show", "Severance").await;
    let movie = common::item(&env.app, "movie", "Arrival").await;
    let book = common::item(&env.app, "book", "Dune").await;
    for (item, step) in [
        (show.id, episode(1, 5)),
        (movie.id, Progress::Finished),
        (book.id, page(120)),
    ] {
        let at = env.clock.now_for_tests() - chrono::Duration::minutes(5);
        let own = env
            .app
            .log_progress(p.anna, item, step.clone(), Some(at), None)
            .await
            .unwrap();
        let before = env.app.library_row(p.anna, item).await.unwrap().summary;
        let e = env
            .app
            .log_view_with(p.robin, item, step.clone(), None, None, vec![p.anna_entry])
            .await
            .unwrap();
        assert_eq!(views(&env, p.anna, item).await, vec![own.progress.clone()]);
        let after = env.app.library_row(p.anna, item).await.unwrap().summary;
        assert_eq!(after, before, "her counts are unchanged ({step:?})");
        let hers: Vec<_> = env
            .app
            .my_sessions(p.anna)
            .await
            .unwrap()
            .into_iter()
            .filter(|s| s.item_id == item)
            .collect();
        assert_eq!(hers.len(), 1, "the copy is there, with robin");
        assert_eq!(hers[0].event_id, Some(own.id), "on her own view");
        assert!(hers[0].copied_from.is_some());
        assert!(
            hers[0]
                .participants
                .iter()
                .any(|x| Some(x.companion_id) == p.robin_entry)
        );
        // robin undoes his log: the copy goes, her own view stays
        env.app.undo_progress(p.robin, e.id).await.unwrap();
        assert_eq!(views(&env, p.anna, item).await, vec![own.progress.clone()]);
        assert!(
            env.app
                .my_sessions(p.anna)
                .await
                .unwrap()
                .iter()
                .all(|s| s.item_id != item)
        );
        env.clock.advance(chrono::Duration::days(1));
    }
}

// ------------------------------------------------------------------ copied pages (DEC-914)

fn hardcover(pages: u32) -> app::EditionChoice {
    app::EditionChoice::Manual(app::ManualEdition {
        format: Some(domain::edition::EditionFormat::Hardcover),
        publisher: None,
        year: None,
        pages: Some(pages),
        isbn: None,
    })
}

async fn pages_read(env: &TestEnv, who: Actor, item: ItemId) -> u64 {
    env.app
        .library_row(who, item)
        .await
        .unwrap()
        .summary
        .pages_read
}

/// Robin reads his own edition; the pages he reads with anna count for her: in no edition
/// while her entry names none, in her edition once it names one.
#[tokio::test]
async fn a_copied_page_counts_in_the_receivers_edition() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let book = common::item(&env.app, "book", "Middlemarch").await;
    env.app
        .set_edition(p.robin, book.id, hardcover(800), None)
        .await
        .unwrap();
    let with_anna = |pg: u32| {
        let env = &env;
        let p = &p;
        async move {
            env.clock.advance(chrono::Duration::hours(4));
            let e = env
                .app
                .log_progress(p.robin, book.id, page(pg), None, None)
                .await
                .unwrap();
            env.app
                .add_people_to_view(p.robin, e.id, vec![p.anna_entry])
                .await
                .unwrap();
        }
    };
    let own = |pg: u32| {
        let env = &env;
        let p = &p;
        async move {
            env.clock.advance(chrono::Duration::hours(4));
            env.app
                .log_progress(p.anna, book.id, page(pg), None, None)
                .await
                .unwrap();
        }
    };
    // her entry names no edition: the copied page has none
    own(50).await;
    with_anna(120).await;
    own(200).await;
    assert_eq!(pages_read(&env, p.anna, book.id).await, 200, "50 + 70 + 80");
    let last_copy = env.app.my_sessions(p.anna).await.unwrap().remove(0);
    assert!(matches!(
        last_copy.progress,
        Some(Progress::Paged { edition: None, .. })
    ));
    // she picks an edition of her own: the next copied page is a page of hers
    let (_, mine) = env
        .app
        .set_edition(p.anna, book.id, hardcover(300), Some(200))
        .await
        .unwrap();
    let mine = mine.unwrap().id;
    with_anna(250).await;
    own(280).await;
    assert_eq!(
        pages_read(&env, p.anna, book.id).await,
        280,
        "+ 0 + 50 + 30"
    );
    let history = env.app.history(p.anna, book.id).await.unwrap();
    let copied = history
        .iter()
        .find(|e| {
            matches!(
                e.progress,
                Progress::Paged {
                    page: Some(250),
                    ..
                }
            )
        })
        .unwrap();
    assert!(matches!(
        copied.progress,
        Progress::Paged { edition: Some(e), .. } if e == mine
    ));
}

// ------------------------------------------------------------------ code review round 3

/// R3-01: an offer answered after the sharer switched "Share sessions" off copies nothing,
/// and it is offered again when sharing is on again (DEC-903).
#[tokio::test]
async fn an_offer_answered_after_sharing_was_switched_off_copies_nothing() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let movie = common::item(&env.app, "movie", "Paterson").await;
    let entry = p.robin_entry.unwrap();
    env.app
        .set_receive(p.anna, entry, Some(Receive::Ask))
        .await
        .unwrap();
    env.app
        .log_view_with(
            p.robin,
            movie.id,
            Progress::Finished,
            None,
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    env.app
        .set_receive(p.anna, entry, Some(Receive::Auto))
        .await
        .unwrap();
    let offers = env.app.share_offers(p.anna).await.unwrap();
    let ids: Vec<_> = offers[0].sessions.iter().map(|s| s.id).collect();
    env.app.set_privacy(p.robin, false).await.unwrap();
    let copies = env
        .app
        .answer_share_offer(p.anna, p.robin.user_id, &ids)
        .await
        .unwrap();
    assert_eq!(copies.len(), 0);
    assert_eq!(env.app.my_sessions(p.anna).await.unwrap().len(), 0);
    assert_eq!(views(&env, p.anna, movie.id).await.len(), 0);
    env.app.set_privacy(p.robin, true).await.unwrap();
    assert_eq!(env.app.share_offers(p.anna).await.unwrap().len(), 1);
}

/// R3-06: copy, undo, copy by hand, undo, copy by hand: one live view and one copy.
#[tokio::test]
async fn copying_again_after_two_undos_logs_a_live_step() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let movie = common::item(&env.app, "movie", "Ikiru").await;
    let e = env
        .app
        .log_view_with(
            p.robin,
            movie.id,
            Progress::Finished,
            None,
            None,
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    let original = env
        .app
        .repos
        .sessions
        .by_event(e.id)
        .await
        .unwrap()
        .unwrap();
    let copy = env.app.my_sessions(p.anna).await.unwrap().remove(0);
    env.app.undo_copy(p.anna, copy.id).await.unwrap();
    for _ in 0..2 {
        let mine = env.app.claim_session(p.anna, original.id).await.unwrap();
        assert_eq!(
            views(&env, p.anna, movie.id).await,
            vec![Progress::Finished]
        );
        env.app.undo_copy(p.anna, mine.id).await.unwrap();
        assert_eq!(views(&env, p.anna, movie.id).await.len(), 0);
    }
    let mine = env.app.claim_session(p.anna, original.id).await.unwrap();
    assert_eq!(
        views(&env, p.anna, movie.id).await,
        vec![Progress::Finished]
    );
    let all = env.app.progress(p.anna, movie.id).await.unwrap();
    let live = effective(&all);
    assert_eq!(live.len(), 1);
    assert_eq!(mine.event_id, Some(live[0].id));
}

/// Robin's entry for carl, linked to carl, who accepted (sessions arrive automatically).
async fn link_carl(env: &TestEnv, robin: Actor) -> (Actor, CompanionId) {
    let (carl_user, carl) = common::user(env, "carl").await;
    let c = env.app.create_companion(robin, "Carl").await.unwrap();
    let req = env
        .app
        .request_link(robin, c.id, carl_user.id)
        .await
        .unwrap();
    env.app
        .accept_link_adding(carl, req.id, true)
        .await
        .unwrap();
    (carl, c.id)
}

/// R3-03: the sharer's undo fails half way through the copies; undoing again removes the
/// copies left (and a delete of a play the same).
#[tokio::test]
async fn an_undo_that_failed_half_way_finishes_when_repeated() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let (carl, carl_entry) = link_carl(&env, p.robin).await;
    let movie = common::item(&env.app, "movie", "Stalker").await;
    let e = env
        .app
        .log_view_with(
            p.robin,
            movie.id,
            Progress::Finished,
            None,
            None,
            vec![p.anna_entry, carl_entry],
        )
        .await
        .unwrap();
    // one copy fails once: the first or the second withdrawn
    let copy = env.app.my_sessions(p.anna).await.unwrap().remove(0);
    env.store.state().fail_session_once.insert(copy.id);
    assert!(env.app.undo_progress(p.robin, e.id).await.is_err());
    env.app.undo_progress(p.robin, e.id).await.unwrap();
    for who in [p.anna, carl] {
        assert_eq!(env.app.my_sessions(who).await.unwrap().len(), 0);
        assert_eq!(views(&env, who, movie.id).await.len(), 0);
    }
    assert_eq!(env.app.my_sessions(p.robin).await.unwrap().len(), 0);

    let game = common::item(&env.app, "board_game", "Carcassonne").await;
    let s = env
        .app
        .log_session(
            p.robin,
            NewSession::new(
                game.id,
                vec![Participant::new(p.anna_entry), Participant::new(carl_entry)],
            ),
        )
        .await
        .unwrap();
    // one copy fails once: the first or the second withdrawn
    let copy = env.app.my_sessions(p.anna).await.unwrap().remove(0);
    env.store.state().fail_session_once.insert(copy.id);
    assert!(env.app.delete_session(p.robin, s.id).await.is_err());
    env.app.delete_session(p.robin, s.id).await.unwrap();
    for who in [p.anna, carl] {
        assert_eq!(env.app.my_sessions(who).await.unwrap().len(), 0);
    }
}

/// R3-04: the copy's session cannot be stored once; a replay of the sharer's log completes
/// it: one view, one copy, one notice.
#[tokio::test]
async fn a_copy_that_failed_half_way_is_completed_by_a_replay() {
    let env = TestEnv::new();
    let p = linked(&env, true).await;
    let movie = common::item(&env.app, "movie", "Tampopo").await;
    // anna's copy fails to be stored once
    let op = uuid::Uuid::from_u128(0x0001_0203_0405_0607_0809_0a0b_0c0d_0e0f);
    let session = app::view_session_id(p.robin.user_id, op);
    let copy_id =
        domain::ids::SessionId(uuid::Uuid::new_v5(&session.0, p.anna.user_id.0.as_bytes()));
    env.store.state().fail_session_once.insert(copy_id);
    let logged = env
        .app
        .log_view_with(
            p.robin,
            movie.id,
            Progress::Finished,
            None,
            Some(op),
            vec![p.anna_entry],
        )
        .await;
    assert!(logged.is_ok(), "the sharer's log stands: {logged:?}");
    // the client replays its log (offline queue, a retry)
    env.app
        .log_view_with(
            p.robin,
            movie.id,
            Progress::Finished,
            None,
            Some(op),
            vec![p.anna_entry],
        )
        .await
        .unwrap();
    assert_eq!(
        views(&env, p.anna, movie.id).await,
        vec![Progress::Finished]
    );
    let hers = env.app.my_sessions(p.anna).await.unwrap();
    assert_eq!(hers.len(), 1);
    assert_eq!(hers[0].id, copy_id);
    let notices = env
        .notifications
        .all()
        .into_iter()
        .filter(|n| {
            n.event == "social.session_copied" && n.dedupe_key == format!("copy:{}", copy_id.0)
        })
        .count();
    assert_eq!(notices, 1);
}

/// R3-05: "Same as the app language" is a choice: the next sign-in with another browser
/// language keeps it (DEC-908 fills only a language never chosen).
#[tokio::test]
async fn same_as_the_app_language_lasts_past_the_next_sign_in() {
    let env = TestEnv::new();
    let (robin, actor) = common::user(&env, "robin").await;
    let u = env.app.set_content_language(actor, None).await.unwrap();
    assert_eq!(u.title_language(Some("de")), Some("de"), "the app language");
    assert_eq!(
        env.app
            .adopt_title_language(robin.id, Some("en-US,en;q=0.9"))
            .await
            .unwrap(),
        None
    );
    let u = env.app.user(robin.id).await.unwrap();
    assert_eq!(u.title_language(Some("de")), Some("de"));
    assert_eq!(u.chosen_content_language(), None);
}

/// R3-07: the offer of many earlier sessions reads them in a few statements, not a few per
/// session.
#[tokio::test]
async fn an_offer_of_many_sessions_reads_them_at_once() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let (anna_user, anna) = common::user(&env, "anna").await;
    let entry = env.app.create_companion(robin, "Anna").await.unwrap();
    for n in 1..=30 {
        let movie = common::item(&env.app, "movie", &format!("Film {n}")).await;
        env.app
            .log_view_with(
                robin,
                movie.id,
                Progress::Finished,
                None,
                None,
                vec![entry.id],
            )
            .await
            .unwrap();
        env.clock.advance(chrono::Duration::hours(4));
    }
    let req = env
        .app
        .request_link(robin, entry.id, anna_user.id)
        .await
        .unwrap();
    env.app
        .accept_link_adding(anna, req.id, true)
        .await
        .unwrap();
    env.store.state().single_reads = 0;
    let offers = env.app.share_offers(anna).await.unwrap();
    assert_eq!(offers[0].sessions.len(), 30);
    let reads = env.store.state().single_reads;
    assert!(reads < 10, "{reads} single reads for 30 offered sessions");
}
