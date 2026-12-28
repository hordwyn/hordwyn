//! The podcast sync (#37, DEC-939, DEC-965..969) on synthetic requests in the shape of the
//! gpodder.net API documentation and AntennaPod's uploads, with a fake podcast source in
//! place of Podcast Index. No live calls.

// Scenarios on purpose: each follows one person through several uploads and runs.
#![allow(clippy::too_many_lines)]

mod gpodder_world;

use app::NewCatalogItem;
use domain::catalog::ExternalId;
use domain::kind::{KindId, Status};
use domain::progress::Progress;
use gpodder_world::{FEED, OTHER, body, env, ep, play, podcast, ts};
use integrations::gpodder::{DeviceUpdate, GpodderError, PROCESS_JOB, SubscriptionChanges};
use serde_json::json;

#[tokio::test]
async fn a_device_password_signs_in_and_the_account_password_never_does() {
    let e = env().await;
    let (p, key) = e.g.create_password(e.robin, "  ").await.unwrap();
    assert_eq!(p.name, "AntennaPod");
    // typed loosely on a phone: other case, blanks instead of dashes
    let typed = key.to_uppercase().replace('-', " ");
    let (actor, used) = e.g.check_basic("robin", "Robin", &typed).await.unwrap();
    assert_eq!(actor.user_id, e.robin.user_id);
    assert_eq!(used, p.id);
    for (path, user, pass) in [
        ("robin", "robin", "not-the-password"),
        ("robin", "robin", ""),
        ("sam", "robin", key.as_str()),
        ("robin", "sam", key.as_str()),
        ("nobody", "nobody", key.as_str()),
    ] {
        assert!(
            matches!(
                e.g.check_basic(path, user, pass).await,
                Err(GpodderError::Unauthorized)
            ),
            "{path} {user} {pass}"
        );
    }
    // sam's own password does not open robin's account
    let (_, sams) = e.g.create_password(e.sam, "Tablet").await.unwrap();
    assert!(e.g.check_basic("robin", "robin", &sams).await.is_err());
    // the card lists it with its last use, never the key
    let o = e.g.overview(e.robin).await.unwrap();
    assert_eq!(o.passwords.len(), 1);
    assert!(o.passwords[0].last_used_at.is_some());
}

#[tokio::test]
async fn a_login_session_ends_with_logout_and_with_its_password() {
    let e = env().await;
    let (p, key) = e.g.create_password(e.robin, "Pixel").await.unwrap();
    let (actor, used) = e.g.check_basic("robin", "robin", &key).await.unwrap();
    let cookie = e.g.login(actor, used).await.unwrap();
    assert_eq!(
        e.g.session("robin", &cookie).await.unwrap().user_id,
        e.robin.user_id
    );
    // the docs: a cookie of another user is a bad request
    assert!(matches!(
        e.g.session("sam", &cookie).await,
        Err(GpodderError::BadRequest(_))
    ));
    e.g.logout(&cookie).await.unwrap();
    assert!(matches!(
        e.g.session("robin", &cookie).await,
        Err(GpodderError::Unauthorized)
    ));
    let again = e.g.login(actor, used).await.unwrap();
    e.g.revoke_password(e.robin, p.id).await.unwrap();
    assert!(e.g.session("robin", &again).await.is_err());
    assert!(e.g.check_basic("robin", "robin", &key).await.is_err());
    // sam cannot revoke robin's passwords
    let (p2, _) = e.g.create_password(e.robin, "Pixel").await.unwrap();
    assert!(matches!(
        e.g.revoke_password(e.sam, p2.id).await,
        Err(GpodderError::NotFound)
    ));
    // sessions last 30 days
    let cookie = e.g.login(actor, p2.id).await.unwrap();
    e.t.clock.advance(chrono::Duration::days(31));
    assert!(e.g.session("robin", &cookie).await.is_err());
}

#[tokio::test]
async fn at_most_ten_device_passwords() {
    let e = env().await;
    for i in 0..10 {
        e.g.create_password(e.robin, &format!("Phone {i}"))
            .await
            .unwrap();
    }
    assert!(matches!(
        e.g.create_password(e.robin, "Phone 11").await,
        Err(GpodderError::Conflict {
            code: "too_many_passwords",
            ..
        })
    ));
    assert!(matches!(
        e.g.create_password(e.robin, &"x".repeat(61)).await,
        Err(GpodderError::Invalid { field: "name", .. })
    ));
}

#[tokio::test]
async fn devices_are_created_on_first_use_and_count_the_subscriptions() {
    let e = env().await;
    let user = e.robin.user_id;
    let up =
        e.g.upload_subscriptions(
            user,
            "pixel",
            SubscriptionChanges {
                add: vec![FEED.into(), OTHER.into()],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    assert_eq!(up.timestamp, ts("2026-12-28T10:00:00Z").timestamp());
    e.g.update_device(
        user,
        "pixel",
        DeviceUpdate {
            caption: Some("AntennaPod on Pixel".into()),
            kind: Some("mobile".into()),
        },
    )
    .await
    .unwrap();
    e.g.update_device(user, "tablet", DeviceUpdate::default())
        .await
        .unwrap();
    let devices = e.g.devices(user).await.unwrap();
    let shown: Vec<_> = devices
        .iter()
        .map(|d| {
            (
                d.id.as_str(),
                d.caption.as_str(),
                d.kind.as_str(),
                d.subscriptions,
            )
        })
        .collect();
    assert_eq!(
        shown,
        vec![
            ("pixel", "AntennaPod on Pixel", "mobile", 2),
            ("tablet", "", "other", 2)
        ]
    );
    assert!(matches!(
        e.g.update_device(user, "bad/id", DeviceUpdate::default())
            .await,
        Err(GpodderError::BadRequest(_))
    ));
    assert!(matches!(
        e.g.update_device(
            user,
            "pixel",
            DeviceUpdate {
                caption: None,
                kind: Some("toaster".into())
            }
        )
        .await,
        Err(GpodderError::BadRequest(_))
    ));
    // privacy: sam sees none of it
    assert_eq!(e.g.devices(e.sam.user_id).await.unwrap().len(), 0);
}

#[tokio::test]
async fn subscriptions_sync_between_devices_with_timestamps() {
    let e = env().await;
    let user = e.robin.user_id;
    let first =
        e.g.upload_subscriptions(
            user,
            "pixel",
            SubscriptionChanges {
                add: vec![FEED.into(), format!("{OTHER} ")],
                remove: vec![],
            },
        )
        .await
        .unwrap();
    assert_eq!(
        first.update_urls,
        vec![(format!("{OTHER} "), OTHER.to_string())]
    );
    // the second device starts from 0 and gets the list
    let all = e.g.subscriptions_since(user, "tablet", 0).await.unwrap();
    assert_eq!(all.add, vec![FEED.to_string(), OTHER.to_string()]);
    assert_eq!(all.remove.len(), 0);
    e.t.clock.advance(chrono::Duration::minutes(5));
    e.g.upload_subscriptions(
        user,
        "tablet",
        SubscriptionChanges {
            add: vec![],
            remove: vec![OTHER.into()],
        },
    )
    .await
    .unwrap();
    let delta =
        e.g.subscriptions_since(user, "pixel", all.timestamp + 1)
            .await
            .unwrap();
    assert_eq!(delta.add.len(), 0);
    assert_eq!(delta.remove, vec![OTHER.to_string()]);
    assert!(delta.timestamp > all.timestamp);
    let refused =
        e.g.upload_subscriptions(
            user,
            "pixel",
            SubscriptionChanges {
                add: vec![FEED.into()],
                remove: vec![FEED.into()],
            },
        )
        .await;
    assert!(matches!(refused, Err(GpodderError::BadRequest(_))));
    assert_eq!(
        e.g.subscriptions_since(e.sam.user_id, "pixel", 0)
            .await
            .unwrap()
            .add
            .len(),
        0
    );
}

/// DEC-937 ruling 8: a subscription never played becomes Planned (only when it is not in the
/// library); a feed the source does not know waits; unsubscribing changes nothing.
#[tokio::test]
async fn subscriptions_become_planned_and_unknown_feeds_wait() {
    let e = env().await;
    let user = e.robin.user_id;
    e.g.upload_subscriptions(
        user,
        "pixel",
        SubscriptionChanges {
            add: vec![FEED.into(), OTHER.into()],
            remove: vec![],
        },
    )
    .await
    .unwrap();
    assert!(e.t.jobs.jobs().iter().any(|j| j.kind == PROCESS_JOB));
    let r = e.g.process(user).await.unwrap();
    assert_eq!((r.linked, r.waiting, r.planned, r.logged), (1, 1, 1, 0));
    let item = podcast(&e).await;
    let entry = e.t.app.entry(e.robin, item).await.unwrap().unwrap();
    assert_eq!(entry.status.value.as_str(), Status::PLANNED);
    let o = e.g.overview(e.robin).await.unwrap();
    assert_eq!((o.subscribed, o.linked), (2, 1));
    assert_eq!(o.waiting_feeds, vec![OTHER.to_string()]);
    // unsubscribing changes nothing in the library
    e.g.upload_subscriptions(
        user,
        "pixel",
        SubscriptionChanges {
            add: vec![],
            remove: vec![FEED.into()],
        },
    )
    .await
    .unwrap();
    e.g.process(user).await.unwrap();
    assert!(e.t.app.entry(e.robin, item).await.unwrap().is_some());
    // the person drops it; subscribing again does not plan it again
    e.t.app
        .set_status(e.robin, item, Status::new("dropped"), None)
        .await
        .unwrap();
    e.g.upload_subscriptions(
        user,
        "pixel",
        SubscriptionChanges {
            add: vec![FEED.into()],
            remove: vec![],
        },
    )
    .await
    .unwrap();
    e.g.process(user).await.unwrap();
    let entry = e.t.app.entry(e.robin, item).await.unwrap().unwrap();
    assert_eq!(entry.status.value.as_str(), "dropped");
}

#[tokio::test]
async fn a_podcast_already_in_the_library_keeps_its_status() {
    let e = env().await;
    // sam's subscription stores the podcast; robin has it Completed already
    e.g.upload_subscriptions(
        e.sam.user_id,
        "phone",
        SubscriptionChanges {
            add: vec![FEED.into()],
            remove: vec![],
        },
    )
    .await
    .unwrap();
    e.g.process(e.sam.user_id).await.unwrap();
    let item = podcast(&e).await;
    e.t.app
        .set_status(e.robin, item, Status::completed(), None)
        .await
        .unwrap();
    e.g.upload_subscriptions(
        e.robin.user_id,
        "pixel",
        SubscriptionChanges {
            add: vec![FEED.into()],
            remove: vec![],
        },
    )
    .await
    .unwrap();
    let r = e.g.process(e.robin.user_id).await.unwrap();
    assert_eq!(r.planned, 0);
    let entry = e.t.app.entry(e.robin, item).await.unwrap().unwrap();
    assert_eq!(entry.status.value.as_str(), Status::COMPLETED);
    // the lookup is shared: robin's feed was not asked of the source again
    assert_eq!(r.linked, 1);
}

/// DEC-937 ruling 7 and review F-2: a play at 90 % (or two minutes before the end) logs the
/// episode once, dated by the action; episodes come from the feed with numbers given once
/// and their names; a replayed upload changes nothing.
#[tokio::test]
async fn a_finished_play_logs_the_episode_once() {
    let e = env().await;
    let user = e.robin.user_id;
    // half way: nothing; 95 %: logged
    let up =
        e.g.upload_actions(
            user,
            &body(&json!([
                play(1, 900, "2026-12-27T20:00:00"),
                play(2, 1710, "2026-12-27T21:00:00Z"),
            ])),
        )
        .await
        .unwrap();
    assert_eq!(up.update_urls.len(), 0);
    let r = e.g.process(user).await.unwrap();
    assert_eq!((r.linked, r.logged), (1, 1));
    let item = podcast(&e).await;
    let progress = e.t.app.progress(e.robin, item).await.unwrap();
    assert_eq!(progress.len(), 1);
    assert_eq!(
        progress[0].progress,
        Progress::Episode {
            season: 1,
            episode: 2
        }
    );
    assert_eq!(progress[0].occurred_at, ts("2026-12-27T21:00:00Z"));
    // a played podcast is in progress, not planned
    let entry = e.t.app.entry(e.robin, item).await.unwrap().unwrap();
    assert_eq!(entry.status.value.as_str(), Status::IN_PROGRESS);
    // the episodes are in the episode tables with their names, oldest = 1
    let eps = e.t.app.catalog_episodes(item).await.unwrap();
    let shown: Vec<_> = eps
        .iter()
        .map(|x| {
            (
                x.season,
                x.number,
                x.title_in(&["en"]).unwrap_or_default().to_string(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        vec![
            (1, 1, "The first signal".to_string()),
            (1, 2, "Static".to_string())
        ]
    );
    assert_eq!(eps[0].runtime_minutes, Some(30));
    // the same upload again: stored once, logged once
    e.g.upload_actions(user, &body(&json!([play(2, 1710, "2026-12-27T21:00:00Z")])))
        .await
        .unwrap();
    // a later play of the same episode to its end: still one view
    e.t.clock.advance(chrono::Duration::hours(1));
    e.g.upload_actions(user, &body(&json!([play(2, 1800, "2026-12-28T10:30:00Z")])))
        .await
        .unwrap();
    e.g.process(user).await.unwrap();
    assert_eq!(e.t.app.progress(e.robin, item).await.unwrap().len(), 1);
    assert_eq!(e.g.overview(e.robin).await.unwrap().logged, 1);
}

#[tokio::test]
async fn an_episode_logged_by_hand_is_not_logged_again() {
    let e = env().await;
    let user = e.robin.user_id;
    e.g.upload_subscriptions(
        user,
        "pixel",
        SubscriptionChanges {
            add: vec![FEED.into()],
            remove: vec![],
        },
    )
    .await
    .unwrap();
    e.g.process(user).await.unwrap();
    let item = podcast(&e).await;
    e.t.app
        .import_progress(
            e.robin,
            item,
            Progress::Episode {
                season: 1,
                episode: 1,
            },
            Some(ts("2026-12-01T08:00:00Z")),
            None,
        )
        .await
        .unwrap();
    e.g.upload_actions(user, &body(&json!([play(1, 1800, "2026-12-28T09:00:00Z")])))
        .await
        .unwrap();
    e.g.process(user).await.unwrap();
    assert_eq!(e.t.app.progress(e.robin, item).await.unwrap().len(), 1);
}

#[tokio::test]
async fn numbers_never_move_when_the_feed_changes() {
    let e = env().await;
    let user = e.robin.user_id;
    e.g.upload_actions(user, &body(&json!([play(2, 1800, "2026-12-27T21:00:00Z")])))
        .await
        .unwrap();
    e.g.process(user).await.unwrap();
    let item = podcast(&e).await;
    // the feed now also lists an older episode and a new one
    e.source.feed(
        FEED,
        920_666,
        "Night Signals",
        vec![
            ep(0, "2026-10-01T06:00:00Z", "A pilot"),
            ep(1, "2026-11-01T06:00:00Z", "The first signal"),
            ep(2, "2026-11-08T06:00:00Z", "Static"),
            ep(3, "2026-12-27T06:00:00Z", "Noise floor"),
        ],
    );
    e.t.clock.advance(chrono::Duration::hours(7));
    e.g.upload_actions(user, &body(&json!([play(3, 1800, "2026-12-28T16:00:00Z")])))
        .await
        .unwrap();
    e.g.process(user).await.unwrap();
    let eps: Vec<_> =
        e.t.app
            .catalog_episodes(item)
            .await
            .unwrap()
            .into_iter()
            .map(|x| {
                (
                    x.number,
                    x.title_in(&["en"]).unwrap_or_default().to_string(),
                )
            })
            .collect();
    assert_eq!(
        eps,
        vec![
            (1, "The first signal".to_string()),
            (2, "Static".to_string()),
            (3, "A pilot".to_string()),
            (4, "Noise floor".to_string()),
        ]
    );
    let logged: Vec<_> =
        e.t.app
            .progress(e.robin, item)
            .await
            .unwrap()
            .into_iter()
            .map(|p| p.progress)
            .collect();
    assert_eq!(
        logged,
        vec![
            Progress::Episode {
                season: 1,
                episode: 2
            },
            Progress::Episode {
                season: 1,
                episode: 4
            }
        ]
    );
}

#[tokio::test]
async fn an_unknown_episode_waits_and_can_be_ignored() {
    let e = env().await;
    let user = e.robin.user_id;
    let unknown = json!({"podcast": FEED, "episode": "https://media.example.org/ns/bonus.mp3",
        "action": "play", "timestamp": "2026-12-28T09:00:00", "started": 0, "position": 600,
        "total": 610});
    e.g.upload_actions(user, &body(&json!([unknown])))
        .await
        .unwrap();
    e.g.process(user).await.unwrap();
    assert_eq!(e.source.fetches(), 1);
    let o = e.g.overview(e.robin).await.unwrap();
    assert_eq!(o.waiting_episodes.len(), 1);
    assert_eq!(
        o.waiting_episodes[0].episode_url,
        "https://media.example.org/ns/bonus.mp3"
    );
    // a second run within six hours does not fetch the feed again for it
    e.g.process(user).await.unwrap();
    assert_eq!(e.source.fetches(), 1);
    e.g.ignore_episode(e.robin, "https://media.example.org/ns/bonus.mp3")
        .await
        .unwrap();
    assert_eq!(
        e.g.overview(e.robin).await.unwrap().waiting_episodes.len(),
        0
    );
    assert!(matches!(
        e.g.ignore_episode(e.robin, "https://media.example.org/ns/bonus.mp3")
            .await,
        Err(GpodderError::NotFound)
    ));
}

#[tokio::test]
async fn an_episode_is_found_by_its_guid_when_its_address_moved() {
    let e = env().await;
    let user = e.robin.user_id;
    let moved = json!({"podcast": FEED, "episode": "https://cdn.example.net/x/1.mp3",
        "guid": "ns-1", "action": "play", "timestamp": "2026-12-28T09:00:00",
        "started": 0, "position": 1700, "total": 1800});
    e.g.upload_actions(user, &body(&json!([moved])))
        .await
        .unwrap();
    e.g.process(user).await.unwrap();
    let item = podcast(&e).await;
    assert_eq!(
        e.t.app.progress(e.robin, item).await.unwrap()[0].progress,
        Progress::Episode {
            season: 1,
            episode: 1
        }
    );
}

#[tokio::test]
async fn a_waiting_feed_is_matched_by_hand_and_its_plays_follow() {
    let e = env().await;
    let user = e.robin.user_id;
    e.g.upload_actions(
        user,
        &body(&json!([{"podcast": OTHER, "episode": "https://media.example.org/u/1.mp3",
            "action": "play", "timestamp": "2026-12-28T09:00:00", "position": 1800, "total": 1800}])),
    )
    .await
    .unwrap();
    e.g.process(user).await.unwrap();
    assert_eq!(
        e.g.overview(e.robin).await.unwrap().waiting_feeds,
        vec![OTHER.to_string()]
    );
    // a movie is not a podcast
    let movie =
        e.t.app
            .ensure_catalog_item(NewCatalogItem {
                kind: KindId::new("movie").unwrap(),
                title: "Heat".into(),
                original_title: None,
                year: Some(1995),
                description: None,
                external_ids: vec![ExternalId::new("tmdb", "949")],
                attributes: json!({}),
                cover_url: None,
                popularity: None,
            })
            .await
            .unwrap();
    assert!(matches!(
        e.g.match_feed(e.robin, OTHER, movie.id).await,
        Err(GpodderError::Conflict {
            code: "kind_mismatch",
            ..
        })
    ));
    // the person's own podcast entered by hand: linked, the play waits for its episode
    let own =
        e.t.app
            .add_manual_item(
                KindId::new("podcast").unwrap(),
                app::ItemDetails {
                    title: "Unknown Radio".into(),
                    year: None,
                    cover_url: None,
                },
                false,
                false,
            )
            .await
            .unwrap();
    e.g.match_feed(e.robin, OTHER, own.id).await.unwrap();
    assert!(matches!(
        e.g.match_feed(e.robin, OTHER, own.id).await,
        Err(GpodderError::NotFound)
    ));
    let source = e.source.fetches();
    e.g.process(user).await.unwrap();
    // the source knows no episodes of it (no id): the play waits
    assert_eq!(e.source.fetches(), source + 1);
    let o = e.g.overview(e.robin).await.unwrap();
    assert_eq!(o.waiting_feeds.len(), 0);
    assert_eq!(o.waiting_episodes.len(), 1);
    // sam's lookup of the same address is not decided by robin's match (review F-4)
    e.g.upload_subscriptions(
        e.sam.user_id,
        "phone",
        SubscriptionChanges {
            add: vec![OTHER.into()],
            remove: vec![],
        },
    )
    .await
    .unwrap();
    e.g.process(e.sam.user_id).await.unwrap();
    assert_eq!(
        e.g.overview(e.sam).await.unwrap().waiting_feeds,
        vec![OTHER.to_string()]
    );
}

#[tokio::test]
async fn ignoring_a_waiting_feed_leaves_its_plays_alone() {
    let e = env().await;
    let user = e.robin.user_id;
    e.g.upload_subscriptions(
        user,
        "pixel",
        SubscriptionChanges {
            add: vec![OTHER.into()],
            remove: vec![],
        },
    )
    .await
    .unwrap();
    e.g.process(user).await.unwrap();
    e.g.ignore_feed(e.robin, OTHER).await.unwrap();
    e.g.process(user).await.unwrap();
    let o = e.g.overview(e.robin).await.unwrap();
    assert_eq!(o.waiting_feeds.len(), 0);
    assert!(matches!(
        e.g.ignore_feed(e.sam, OTHER).await,
        Err(GpodderError::NotFound)
    ));
}

/// DEC-968: the second device gets back what the first uploaded, nothing invented from logs
/// made by hand; `aggregated` keeps the latest action per episode.
#[tokio::test]
async fn episode_actions_are_answered_to_the_other_devices() {
    let e = env().await;
    let user = e.robin.user_id;
    let up =
        e.g.upload_actions(
            user,
            &body(&json!([
                play(1, 300, "2026-12-27T20:00:00"),
                play(1, 1200, "2026-12-27T20:30:00"),
                {"podcast": FEED, "episode": "https://media.example.org/ns/2.mp3",
                 "device": "pixel", "action": "download", "timestamp": "2026-12-27T19:00:00"},
            ])),
        )
        .await
        .unwrap();
    let all = e.g.actions_since(user, 0, false, None, None).await.unwrap();
    assert_eq!(all.actions.len(), 3);
    let first = all
        .actions
        .iter()
        .find(|a| a.position == Some(300))
        .unwrap();
    assert_eq!(first.timestamp, "2026-12-27T20:00:00");
    assert_eq!((first.position, first.total), (Some(300), Some(1800)));
    let download = all.actions.iter().find(|a| a.action == "download").unwrap();
    assert_eq!((download.position, download.total), (None, None));
    let latest = e.g.actions_since(user, 0, true, None, None).await.unwrap();
    let mut shown: Vec<_> = latest
        .actions
        .iter()
        .map(|a| (a.episode.as_str(), a.position))
        .collect();
    shown.sort_unstable();
    assert_eq!(
        shown,
        vec![
            ("https://media.example.org/ns/1.mp3", Some(1200)),
            ("https://media.example.org/ns/2.mp3", None)
        ]
    );
    // since the answer's timestamp: nothing new; filters by feed and device
    e.t.clock.advance(chrono::Duration::seconds(30));
    let later =
        e.g.actions_since(user, up.timestamp + 1, false, None, None)
            .await
            .unwrap();
    assert_eq!(later.actions.len(), 0);
    assert_eq!(
        e.g.actions_since(user, 0, false, Some(OTHER), None)
            .await
            .unwrap()
            .actions
            .len(),
        0
    );
    assert_eq!(
        e.g.actions_since(user, 0, false, None, Some("pixel"))
            .await
            .unwrap()
            .actions
            .len(),
        3
    );
    // a log made by hand does not become an action
    e.g.process(user).await.unwrap();
    let item = podcast(&e).await;
    e.t.app
        .import_progress(
            e.robin,
            item,
            Progress::Episode {
                season: 1,
                episode: 2,
            },
            None,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        e.g.actions_since(user, 0, false, None, None)
            .await
            .unwrap()
            .actions
            .len(),
        3
    );
    // privacy: another person sees none of it
    assert_eq!(
        e.g.actions_since(e.sam.user_id, 0, false, None, None)
            .await
            .unwrap()
            .actions
            .len(),
        0
    );
}

#[tokio::test]
async fn a_failing_source_keeps_the_feed_for_the_next_run() {
    let e = env().await;
    let user = e.robin.user_id;
    *e.source.down.lock().unwrap() = true;
    e.g.upload_subscriptions(
        user,
        "pixel",
        SubscriptionChanges {
            add: vec![FEED.into()],
            remove: vec![],
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        e.g.process(user).await,
        Err(GpodderError::Source(_))
    ));
    assert_eq!(e.g.overview(e.robin).await.unwrap().waiting_feeds.len(), 0);
    *e.source.down.lock().unwrap() = false;
    let r = e.g.process(user).await.unwrap();
    assert_eq!((r.linked, r.planned), (1, 1));
}

/// #32: two runs at once log each episode once and give each number once.
#[tokio::test]
async fn two_runs_at_once_log_each_episode_once() {
    let e = env().await;
    let user = e.robin.user_id;
    e.g.upload_actions(
        user,
        &body(&json!([
            play(1, 1800, "2026-12-27T20:00:00Z"),
            play(2, 1800, "2026-12-27T21:00:00Z"),
        ])),
    )
    .await
    .unwrap();
    let (one, two) = tokio::join!(e.g.process(user), e.g.process(user));
    one.unwrap();
    two.unwrap();
    e.g.process(user).await.unwrap();
    let item = podcast(&e).await;
    assert_eq!(e.t.app.progress(e.robin, item).await.unwrap().len(), 2);
    let numbers: Vec<_> =
        e.t.app
            .catalog_episodes(item)
            .await
            .unwrap()
            .iter()
            .map(|x| x.number)
            .collect();
    assert_eq!(numbers, vec![1, 2]);
}

#[tokio::test]
async fn refused_uploads_are_bad_requests() {
    let e = env().await;
    let user = e.robin.user_id;
    for b in [
        b"{}".to_vec(),
        b"not json".to_vec(),
        body(&json!([{"podcast": FEED, "action": "play"}])),
    ] {
        assert!(matches!(
            e.g.upload_actions(user, &b).await,
            Err(GpodderError::BadRequest(_))
        ));
    }
    assert!(matches!(
        e.g.subscriptions_since(user, "../etc", 0).await,
        Err(GpodderError::BadRequest(_))
    ));
}
