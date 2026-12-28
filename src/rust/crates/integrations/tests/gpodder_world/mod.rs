//! What the podcast sync tests share: a fake podcast source in place of Podcast Index, two
//! people and a podcast with two episodes, on the in-memory stores or on Postgres.

#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use app::NewCatalogItem;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use domain::catalog::{CatalogItem, ExternalId};
use domain::ids::ItemId;
use domain::kind::KindId;
use domain::user::{Actor, Role};
use integrations::gpodder::{FeedEpisode, Gpodder, GpodderStore, MemGpodderStore, PodcastSource};
use serde_json::json;
use testkit::TestEnv;

pub const FEED: &str = "https://feeds.example.org/night-signals.xml";
pub const OTHER: &str = "https://feeds.example.org/unknown.xml";

pub fn ts(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

/// A podcast source answering from a table; counts its episode fetches.
#[derive(Default)]
pub struct FakeSource {
    feeds: Mutex<HashMap<String, (u64, String)>>,
    episodes: Mutex<HashMap<u64, Vec<FeedEpisode>>>,
    fetches: Mutex<u32>,
    pub down: Mutex<bool>,
}

impl FakeSource {
    pub fn feed(&self, url: &str, id: u64, title: &str, episodes: Vec<FeedEpisode>) {
        self.feeds
            .lock()
            .unwrap()
            .insert(url.into(), (id, title.into()));
        self.episodes.lock().unwrap().insert(id, episodes);
    }

    pub fn fetches(&self) -> u32 {
        *self.fetches.lock().unwrap()
    }
}

pub fn ep(n: u32, published: &str, title: &str) -> FeedEpisode {
    FeedEpisode {
        guid: Some(format!("ns-{n}")),
        media_url: format!("https://media.example.org/ns/{n}.mp3"),
        title: title.into(),
        published: Some(ts(published)),
        season: None,
        number: None,
        duration_secs: Some(1800),
    }
}

#[async_trait]
impl PodcastSource for FakeSource {
    async fn by_feed_url(&self, url: &str) -> Result<Option<NewCatalogItem>, String> {
        if *self.down.lock().unwrap() {
            return Err("down".into());
        }
        Ok(self
            .feeds
            .lock()
            .unwrap()
            .get(url)
            .map(|(id, title)| NewCatalogItem {
                kind: KindId::new("podcast").unwrap(),
                title: title.clone(),
                original_title: None,
                year: None,
                description: None,
                external_ids: vec![ExternalId::new("podcastindex", id.to_string())],
                attributes: json!({"feed_url": url, "language": "en"}),
                cover_url: None,
                popularity: None,
            }))
    }

    async fn episodes(
        &self,
        item: &CatalogItem,
        _feed_url: Option<&str>,
    ) -> Result<Vec<FeedEpisode>, String> {
        *self.fetches.lock().unwrap() += 1;
        // a podcast without a source id has no episodes there
        let id: u64 = item
            .external_ids
            .iter()
            .find(|x| x.namespace == "podcastindex")
            .and_then(|x| x.value.parse().ok())
            .unwrap_or(0);
        Ok(self
            .episodes
            .lock()
            .unwrap()
            .get(&id)
            .cloned()
            .unwrap_or_default())
    }
}

pub struct Env {
    pub t: TestEnv,
    pub source: Arc<FakeSource>,
    pub g: Gpodder,
    pub robin: Actor,
    pub sam: Actor,
}

/// The in-memory world.
pub async fn env() -> Env {
    env_with(None, Arc::new(MemGpodderStore::default())).await
}

/// The world on other repositories and another sync store (Postgres).
pub async fn env_with(repos: Option<app::Repos>, store: Arc<dyn GpodderStore>) -> Env {
    let mut t = TestEnv::with_kinds(Arc::new(kinds::Registry::with_builtins()));
    if let Some(r) = repos {
        t.app.repos = r;
    }
    t.clock.set(ts("2026-12-28T10:00:00Z"));
    let source = Arc::new(FakeSource::default());
    source.feed(
        FEED,
        920_666,
        "Night Signals",
        vec![
            ep(1, "2026-11-01T06:00:00Z", "The first signal"),
            ep(2, "2026-11-08T06:00:00Z", "Static"),
        ],
    );
    let g = Gpodder::new(t.app.clone(), store, source.clone());
    let mut people = Vec::new();
    for name in ["robin", "sam"] {
        let u = t
            .app
            .register_user(name, name, None, Role::Member)
            .await
            .unwrap();
        people.push(Actor {
            user_id: u.id,
            role: u.role,
        });
    }
    Env {
        t,
        source,
        g,
        robin: people[0],
        sam: people[1],
    }
}

pub fn play(episode: u32, position: i64, at: &str) -> serde_json::Value {
    json!({"podcast": FEED, "episode": format!("https://media.example.org/ns/{episode}.mp3"),
        "device": "pixel", "action": "play", "timestamp": at,
        "started": 0, "position": position, "total": 1800})
}

pub fn body(v: &serde_json::Value) -> Vec<u8> {
    v.to_string().into_bytes()
}

pub async fn podcast(e: &Env) -> ItemId {
    e.t.app
        .repos
        .catalog
        .by_external_id(
            &KindId::new("podcast").unwrap(),
            &ExternalId::new("podcastindex", "920666"),
        )
        .await
        .unwrap()
        .expect("the podcast was stored")
        .id
}
