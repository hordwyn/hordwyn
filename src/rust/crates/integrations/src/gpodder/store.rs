//! Storage port of the podcast sync, with an in-memory adapter for tests.

use std::collections::HashMap;
use std::sync::Mutex;

use app::ports::PortError;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use domain::ids::{ItemId, UserId};
use uuid::Uuid;

use super::protocol::{EpisodeKey, KeyCandidate, assign_numbers};
use super::{ActionState, Device, DevicePassword, FeedRow, FeedState, StoredAction};

#[async_trait]
pub trait GpodderStore: Send + Sync {
    /// Store a device password by the hash of its key.
    async fn insert_password(&self, p: &DevicePassword, hash: &str) -> Result<(), PortError>;
    async fn passwords(&self, user: UserId) -> Result<Vec<DevicePassword>, PortError>;
    /// Remove one of `user`'s passwords and the sessions made with it; `false` when there is
    /// no such password.
    async fn delete_password(&self, user: UserId, id: Uuid) -> Result<bool, PortError>;
    async fn password_by_hash(&self, hash: &str) -> Result<Option<DevicePassword>, PortError>;
    async fn touch_password(&self, id: Uuid, at: DateTime<Utc>) -> Result<(), PortError>;

    async fn insert_session(
        &self,
        hash: &str,
        user: UserId,
        password: Uuid,
        expires: DateTime<Utc>,
    ) -> Result<(), PortError>;
    /// The user of an unexpired session.
    async fn session(&self, hash: &str, now: DateTime<Utc>) -> Result<Option<UserId>, PortError>;
    async fn delete_session(&self, hash: &str) -> Result<(), PortError>;

    async fn devices(&self, user: UserId) -> Result<Vec<Device>, PortError>;
    /// Create a device, or change the caption and type sent (`None` keeps them).
    async fn put_device(
        &self,
        user: UserId,
        id: &str,
        caption: Option<&str>,
        kind: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<(), PortError>;

    /// Subscribe to `add`, unsubscribe from `remove`, stamped `ts`; new feeds start unlinked.
    async fn change_subscriptions(
        &self,
        user: UserId,
        add: &[String],
        remove: &[String],
        ts: i64,
        now: DateTime<Utc>,
    ) -> Result<(), PortError>;
    /// Feeds changed at or after `since`, with whether they are subscribed.
    async fn subscription_changes(
        &self,
        user: UserId,
        since: i64,
    ) -> Result<Vec<(String, bool)>, PortError>;
    async fn feeds(&self, user: UserId) -> Result<Vec<FeedRow>, PortError>;
    /// Note feeds that episode actions name (unsubscribed, unlinked) when they are new.
    async fn ensure_feeds(
        &self,
        user: UserId,
        urls: &[String],
        now: DateTime<Utc>,
    ) -> Result<(), PortError>;
    async fn set_feed(
        &self,
        user: UserId,
        url: &str,
        state: FeedState,
        item: Option<ItemId>,
        now: DateTime<Utc>,
    ) -> Result<(), PortError>;
    async fn set_planned(&self, user: UserId, url: &str) -> Result<(), PortError>;

    /// Store actions; one equal to a stored one (same feed, episode, action, time and
    /// position) is left out. Returns how many were new.
    async fn insert_actions(&self, actions: &[StoredAction]) -> Result<u32, PortError>;
    /// Actions uploaded at or after `since`, oldest first.
    async fn actions_since(&self, user: UserId, since: i64)
    -> Result<Vec<StoredAction>, PortError>;
    /// Actions still to handle (new or waiting), by their time.
    async fn open_actions(&self, user: UserId, limit: u32) -> Result<Vec<StoredAction>, PortError>;
    async fn set_action(
        &self,
        id: Uuid,
        state: ActionState,
        episode: Option<(ItemId, u32, u32)>,
    ) -> Result<(), PortError>;
    /// Set waiting actions of a feed back to new (its feed was matched).
    async fn reopen_actions(&self, user: UserId, feed: &str) -> Result<(), PortError>;

    /// The podcast a feed address was found as (shared by every person).
    async fn feed_item(&self, url: &str) -> Result<Option<ItemId>, PortError>;
    async fn put_feed_item(&self, url: &str, item: ItemId) -> Result<(), PortError>;
    async fn episodes_fetched(&self, item: ItemId) -> Result<Option<DateTime<Utc>>, PortError>;
    async fn set_episodes_fetched(&self, item: ItemId, at: DateTime<Utc>) -> Result<(), PortError>;
    async fn episode_keys(&self, item: ItemId) -> Result<Vec<EpisodeKey>, PortError>;
    /// Give the new candidates their numbers ([`assign_numbers`]) atomically per item, so
    /// two runs never give one number twice. Returns every key of the item.
    async fn add_episode_keys(
        &self,
        item: ItemId,
        candidates: &[KeyCandidate],
    ) -> Result<Vec<EpisodeKey>, PortError>;
}

#[derive(Default)]
struct Mem {
    passwords: HashMap<Uuid, (DevicePassword, String)>,
    sessions: HashMap<String, (UserId, Uuid, DateTime<Utc>)>,
    devices: HashMap<(UserId, String), Device>,
    feeds: HashMap<(UserId, String), FeedRow>,
    actions: Vec<StoredAction>,
    feed_items: HashMap<String, ItemId>,
    fetched: HashMap<ItemId, DateTime<Utc>>,
    keys: HashMap<ItemId, Vec<EpisodeKey>>,
}

#[derive(Default)]
pub struct MemGpodderStore(Mutex<Mem>);

impl MemGpodderStore {
    fn with<T>(&self, f: impl FnOnce(&mut Mem) -> T) -> T {
        f(&mut self.0.lock().expect("gpodder store"))
    }
}

fn same(a: &StoredAction, b: &StoredAction) -> bool {
    a.user == b.user
        && a.feed_url == b.feed_url
        && a.episode_url == b.episode_url
        && a.action == b.action
        && a.at == b.at
        && a.position == b.position
}

#[async_trait]
impl GpodderStore for MemGpodderStore {
    async fn insert_password(&self, p: &DevicePassword, hash: &str) -> Result<(), PortError> {
        self.with(|m| {
            if m.passwords.values().any(|(_, h)| h == hash) {
                return Err(PortError("password exists".into()));
            }
            m.passwords.insert(p.id, (p.clone(), hash.to_string()));
            Ok(())
        })
    }

    async fn passwords(&self, user: UserId) -> Result<Vec<DevicePassword>, PortError> {
        Ok(self.with(|m| {
            let mut v: Vec<_> = m
                .passwords
                .values()
                .filter(|(p, _)| p.user == user)
                .map(|(p, _)| p.clone())
                .collect();
            v.sort_by_key(|p| (p.created_at, p.id));
            v
        }))
    }

    async fn delete_password(&self, user: UserId, id: Uuid) -> Result<bool, PortError> {
        Ok(self.with(|m| {
            if m.passwords.get(&id).is_none_or(|(p, _)| p.user != user) {
                return false;
            }
            m.passwords.remove(&id);
            m.sessions.retain(|_, (_, pw, _)| *pw != id);
            true
        }))
    }

    async fn password_by_hash(&self, hash: &str) -> Result<Option<DevicePassword>, PortError> {
        Ok(self.with(|m| {
            m.passwords
                .values()
                .find(|(_, h)| h == hash)
                .map(|(p, _)| p.clone())
        }))
    }

    async fn touch_password(&self, id: Uuid, at: DateTime<Utc>) -> Result<(), PortError> {
        self.with(|m| {
            if let Some((p, _)) = m.passwords.get_mut(&id) {
                p.last_used_at = Some(at);
            }
        });
        Ok(())
    }

    async fn insert_session(
        &self,
        hash: &str,
        user: UserId,
        password: Uuid,
        expires: DateTime<Utc>,
    ) -> Result<(), PortError> {
        self.with(|m| {
            m.sessions
                .insert(hash.to_string(), (user, password, expires));
        });
        Ok(())
    }

    async fn session(&self, hash: &str, now: DateTime<Utc>) -> Result<Option<UserId>, PortError> {
        Ok(self.with(|m| {
            m.sessions
                .get(hash)
                .filter(|(_, _, until)| *until > now)
                .map(|(u, _, _)| *u)
        }))
    }

    async fn delete_session(&self, hash: &str) -> Result<(), PortError> {
        self.with(|m| m.sessions.remove(hash));
        Ok(())
    }

    async fn devices(&self, user: UserId) -> Result<Vec<Device>, PortError> {
        Ok(self.with(|m| {
            let mut v: Vec<_> = m
                .devices
                .iter()
                .filter(|((u, _), _)| *u == user)
                .map(|(_, d)| d.clone())
                .collect();
            v.sort_by(|a, b| a.id.cmp(&b.id));
            v
        }))
    }

    async fn put_device(
        &self,
        user: UserId,
        id: &str,
        caption: Option<&str>,
        kind: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<(), PortError> {
        self.with(|m| {
            let d = m
                .devices
                .entry((user, id.to_string()))
                .or_insert_with(|| Device {
                    id: id.to_string(),
                    caption: String::new(),
                    kind: "other".into(),
                    updated_at: now,
                });
            if let Some(c) = caption {
                d.caption = c.to_string();
            }
            if let Some(k) = kind {
                d.kind = k.to_string();
            }
            d.updated_at = now;
        });
        Ok(())
    }

    async fn change_subscriptions(
        &self,
        user: UserId,
        add: &[String],
        remove: &[String],
        ts: i64,
        now: DateTime<Utc>,
    ) -> Result<(), PortError> {
        self.with(|m| {
            for (list, on) in [(add, true), (remove, false)] {
                for url in list {
                    let f = m
                        .feeds
                        .entry((user, url.clone()))
                        .or_insert_with(|| FeedRow::new(url, now));
                    f.subscribed = on;
                    f.changed = Some(ts);
                    f.updated_at = now;
                }
            }
        });
        Ok(())
    }

    async fn subscription_changes(
        &self,
        user: UserId,
        since: i64,
    ) -> Result<Vec<(String, bool)>, PortError> {
        Ok(self.with(|m| {
            let mut v: Vec<_> = m
                .feeds
                .iter()
                .filter(|((u, _), f)| *u == user && f.changed.is_some_and(|c| c >= since))
                .map(|((_, url), f)| (url.clone(), f.subscribed))
                .collect();
            v.sort();
            v
        }))
    }

    async fn feeds(&self, user: UserId) -> Result<Vec<FeedRow>, PortError> {
        Ok(self.with(|m| {
            let mut v: Vec<_> = m
                .feeds
                .iter()
                .filter(|((u, _), _)| *u == user)
                .map(|(_, f)| f.clone())
                .collect();
            v.sort_by(|a, b| a.feed_url.cmp(&b.feed_url));
            v
        }))
    }

    async fn ensure_feeds(
        &self,
        user: UserId,
        urls: &[String],
        now: DateTime<Utc>,
    ) -> Result<(), PortError> {
        self.with(|m| {
            for url in urls {
                m.feeds
                    .entry((user, url.clone()))
                    .or_insert_with(|| FeedRow::new(url, now));
            }
        });
        Ok(())
    }

    async fn set_feed(
        &self,
        user: UserId,
        url: &str,
        state: FeedState,
        item: Option<ItemId>,
        now: DateTime<Utc>,
    ) -> Result<(), PortError> {
        self.with(|m| {
            let f = m
                .feeds
                .entry((user, url.to_string()))
                .or_insert_with(|| FeedRow::new(url, now));
            f.state = state;
            f.item_id = item;
            f.updated_at = now;
        });
        Ok(())
    }

    async fn set_planned(&self, user: UserId, url: &str) -> Result<(), PortError> {
        self.with(|m| {
            if let Some(f) = m.feeds.get_mut(&(user, url.to_string())) {
                f.planned = true;
            }
        });
        Ok(())
    }

    async fn insert_actions(&self, actions: &[StoredAction]) -> Result<u32, PortError> {
        Ok(self.with(|m| {
            let mut n = 0;
            for a in actions {
                if m.actions.iter().any(|b| same(a, b)) {
                    continue;
                }
                m.actions.push(a.clone());
                n += 1;
            }
            n
        }))
    }

    async fn actions_since(
        &self,
        user: UserId,
        since: i64,
    ) -> Result<Vec<StoredAction>, PortError> {
        Ok(self.with(|m| {
            let mut v: Vec<_> = m
                .actions
                .iter()
                .filter(|a| a.user == user && a.uploaded >= since)
                .cloned()
                .collect();
            v.sort_by_key(|a| (a.uploaded, a.at, a.id));
            v
        }))
    }

    async fn open_actions(&self, user: UserId, limit: u32) -> Result<Vec<StoredAction>, PortError> {
        Ok(self.with(|m| {
            let mut v: Vec<_> = m
                .actions
                .iter()
                .filter(|a| a.user == user && a.state.open())
                .cloned()
                .collect();
            v.sort_by_key(|a| (a.at, a.id));
            v.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
            v
        }))
    }

    async fn set_action(
        &self,
        id: Uuid,
        state: ActionState,
        episode: Option<(ItemId, u32, u32)>,
    ) -> Result<(), PortError> {
        self.with(|m| {
            if let Some(a) = m.actions.iter_mut().find(|a| a.id == id) {
                a.state = state;
                if episode.is_some() {
                    a.episode = episode;
                }
            }
        });
        Ok(())
    }

    async fn reopen_actions(&self, user: UserId, feed: &str) -> Result<(), PortError> {
        self.with(|m| {
            for a in &mut m.actions {
                if a.user == user
                    && a.feed_url == feed
                    && matches!(
                        a.state,
                        ActionState::WaitingFeed | ActionState::WaitingEpisode
                    )
                {
                    a.state = ActionState::New;
                }
            }
        });
        Ok(())
    }

    async fn feed_item(&self, url: &str) -> Result<Option<ItemId>, PortError> {
        Ok(self.with(|m| m.feed_items.get(url).copied()))
    }

    async fn put_feed_item(&self, url: &str, item: ItemId) -> Result<(), PortError> {
        self.with(|m| m.feed_items.insert(url.to_string(), item));
        Ok(())
    }

    async fn episodes_fetched(&self, item: ItemId) -> Result<Option<DateTime<Utc>>, PortError> {
        Ok(self.with(|m| m.fetched.get(&item).copied()))
    }

    async fn set_episodes_fetched(&self, item: ItemId, at: DateTime<Utc>) -> Result<(), PortError> {
        self.with(|m| m.fetched.insert(item, at));
        Ok(())
    }

    async fn episode_keys(&self, item: ItemId) -> Result<Vec<EpisodeKey>, PortError> {
        Ok(self.with(|m| m.keys.get(&item).cloned().unwrap_or_default()))
    }

    async fn add_episode_keys(
        &self,
        item: ItemId,
        candidates: &[KeyCandidate],
    ) -> Result<Vec<EpisodeKey>, PortError> {
        Ok(self.with(|m| {
            let keys = m.keys.entry(item).or_default();
            let added = assign_numbers(keys, candidates);
            keys.extend(added);
            keys.clone()
        }))
    }
}
