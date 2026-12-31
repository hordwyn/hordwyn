#![cfg(feature = "pg")]
//! The podcast sync on Postgres (migration 0009): the store keeps what the in-memory one
//! keeps, numbers are given once under two runs at once, a replayed upload is stored once,
//! and sessions end with their device password.

mod gpodder_world;

use std::sync::Arc;

use domain::progress::Progress;
use gpodder_world::{FEED, OTHER, body, env_with, play, podcast};
use integrations::gpodder::{GpodderStore, KeyCandidate, SubscriptionChanges};
use integrations::gpodder_pg::PgGpodderStore;
use serde_json::json;

async fn pg() -> Option<(gpodder_world::Env, Arc<PgGpodderStore>)> {
    let pool = store_pg::testing::fresh_db().await?;
    let s = Arc::new(store_pg::PgStore::new(pool.clone()));
    let repos = app::Repos {
        users: s.clone(),
        companions: s.clone(),
        link_requests: s.clone(),
        invites: s.clone(),
        catalog: s.clone(),
        editions: s.clone(),
        library: s.clone(),
        progress: s.clone(),
        reviews: s.clone(),
        lists: s.clone(),
        sessions: s.clone(),
        plan: s.clone(),
        sheets: s,
    };
    let store = Arc::new(PgGpodderStore::new(pool));
    Some((env_with(Some(repos), store.clone()).await, store))
}

#[tokio::test]
async fn the_sync_runs_on_postgres() {
    let Some((e, store)) = pg().await else {
        return;
    };
    let user = e.robin.user_id;
    let (made, key) = e.g.create_password(e.robin, "Pixel").await.unwrap();
    let (actor, password) = e.g.check_basic("robin", "robin", &key).await.unwrap();
    let cookie = e.g.login(actor, password).await.unwrap();
    assert_eq!(e.g.session("robin", &cookie).await.unwrap().user_id, user);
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
    let up =
        e.g.upload_actions(
            user,
            &body(&json!([
                play(1, 1800, "2026-12-27T20:00:00Z"),
                play(2, 600, "2026-12-27T21:00:00Z"),
            ])),
        )
        .await
        .unwrap();
    // a replay of the same upload is stored once
    e.g.upload_actions(user, &body(&json!([play(1, 1800, "2026-12-27T20:00:00Z")])))
        .await
        .unwrap();
    assert_eq!(store.actions_since(user, 0).await.unwrap().len(), 2);
    let (one, two) = tokio::join!(e.g.process(user), e.g.process(user));
    one.unwrap();
    two.unwrap();
    let item = podcast(&e).await;
    let progress = e.t.app.progress(e.robin, item).await.unwrap();
    assert_eq!(progress.len(), 1);
    assert_eq!(
        progress[0].progress,
        Progress::Episode {
            season: 1,
            episode: 1
        }
    );
    let o = e.g.overview(e.robin).await.unwrap();
    assert_eq!((o.subscribed, o.linked, o.logged), (2, 1, 1));
    assert_eq!(o.waiting_feeds, vec![OTHER.to_string()]);
    assert_eq!(o.devices.len(), 1);
    let delta = e.g.subscriptions_since(user, "tablet", 0).await.unwrap();
    assert_eq!(delta.add.len(), 2);
    let back =
        e.g.actions_since(user, up.timestamp, true, None, None)
            .await
            .unwrap();
    assert_eq!(back.actions.len(), 2);
    // the names are in the episode tables, numbered once
    let eps = e.t.app.catalog_episodes(item).await.unwrap();
    assert_eq!(eps.len(), 2);
    assert_eq!(eps[1].title_in(&["en"]), Some("Static"));
    // revoking the password ends its session
    e.g.revoke_password(e.robin, made.id).await.unwrap();
    assert!(e.g.session("robin", &cookie).await.is_err());
}

#[tokio::test]
async fn numbers_are_given_once_by_two_runs_at_once() {
    let Some((e, store)) = pg().await else {
        return;
    };
    let item =
        e.t.app
            .ensure_catalog_item(app::NewCatalogItem {
                kind: domain::kind::KindId::new("podcast").unwrap(),
                title: "Night Signals".into(),
                original_title: None,
                year: None,
                description: None,
                external_ids: vec![domain::catalog::ExternalId::new("podcastindex", "1")],
                attributes: json!({}),
                cover_url: None,
                popularity: None,
            })
            .await
            .unwrap()
            .id;
    let cands: Vec<KeyCandidate> = (1..=30)
        .map(|n| KeyCandidate {
            media_url: format!("https://media.example.org/{n}.mp3"),
            guid: Some(format!("g{n}")),
            season: None,
            number: None,
        })
        .collect();
    let (a, b) = tokio::join!(
        store.add_episode_keys(item, &cands),
        store.add_episode_keys(item, &cands[10..])
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.len().max(b.len()), 30);
    let keys = store.episode_keys(item).await.unwrap();
    assert_eq!(keys.len(), 30);
    let mut numbers: Vec<u32> = keys.iter().map(|k| k.number).collect();
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), 30);
    // the shared lookup keeps the first address a podcast was found by
    store.put_feed_item(FEED, item).await.unwrap();
    store.put_feed_item(OTHER, item).await.unwrap();
    assert_eq!(store.feed_item(FEED).await.unwrap(), Some(item));
    assert_eq!(store.feed_item(OTHER).await.unwrap(), None);
}
