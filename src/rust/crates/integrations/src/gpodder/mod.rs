//! Podcast sync (#37, design integrations-1.2 section 12, DEC-939): the server answers the
//! subset of the gpodder.net API version 2 that AntennaPod's "gpodder.net" provider uses
//! with a custom server address, written from the public API documentation only (DEC-169).
//!
//! - A person signs in with their user name and a **device password** made on the Podcast
//!   sync card (shown once, only its hash is kept, revocable), never the account password.
//! - **Subscriptions** are kept per person (every device of the person sees the same list).
//!   A feed is matched to a podcast item through the podcast source (Podcast Index by feed
//!   address); no match: the feed waits on the card ("Find it", "Ignore"). A subscription
//!   never played becomes Planned when the podcast is not in the library; unsubscribing
//!   changes nothing (DEC-937 ruling 8).
//! - **Episode actions** are stored as they came and answered back to the person's other
//!   devices; only actions that came in through the sync are answered (DEC-968). A `play`
//!   at 90 % or two minutes before the end logs the episode once ([`protocol::listened`]),
//!   dated by the action. Episodes are found by guid or media address among the podcast's
//!   episodes, which are fetched from the feed into the episode tables with numbers given
//!   once (review F-2, DEC-966).
//! - Uploads are stored at once and handled by the job [`PROCESS_JOB`] (safe to run twice:
//!   steps carry op ids, numbers are given under a lock per podcast).

pub mod protocol;
mod store;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use app::ports::{AppEvent, Lane, NewJob, PortError};
use app::{App, AppError, NewCatalogItem};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use domain::catalog::{CatalogEpisode, CatalogItem};
use domain::ids::{ItemId, UserId};
use domain::kind::Status;
use domain::progress::Progress;
use domain::user::Actor;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

pub use protocol::{
    ActionOut, ActionsAnswer, BadRequest, DeviceOut, DeviceUpdate, EpisodeKey, KeyCandidate,
    SubscriptionChanges, SubscriptionDelta, UploadAnswer,
};
pub use store::{GpodderStore, MemGpodderStore};

/// Job kind: handle what a person's devices uploaded (payload `user_id`).
pub const PROCESS_JOB: &str = "gpodder.process";
/// SSE topic after a run, for the person's open Settings > Integrations.
pub const SYNCED_TOPIC: &str = "gpodder.synced";
/// The connector name stored with feed episodes.
pub const FEED_CONNECTOR: &str = "podcastindex";
/// Most device passwords per person.
pub const MAX_PASSWORDS: usize = 10;
/// Most devices per person.
pub const MAX_DEVICES: usize = 50;
/// Days a login session lasts.
pub const SESSION_DAYS: i64 = 30;
/// Hours before a podcast's episodes are fetched again for an unknown episode.
pub const FETCH_EVERY_HOURS: i64 = 6;
/// Feeds matched in one run (the rest follow at the next).
pub const FEEDS_PER_RUN: usize = 100;
/// Actions handled in one run (the rest follow at the next, queued at once).
pub const ACTIONS_PER_RUN: u32 = 1000;

/// A device password (its key is shown once; only its hash is stored).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevicePassword {
    pub id: Uuid,
    pub user: UserId,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

/// A device of a person, as AntennaPod registers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub caption: String,
    pub kind: String,
    pub updated_at: DateTime<Utc>,
}

/// How far a feed is matched to a podcast item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedState {
    /// Not looked up yet (or the source could not be asked).
    New,
    Linked,
    /// The source does not know it: on the card with "Find it" and "Ignore".
    Waiting,
    Ignored,
}

impl FeedState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Linked => "linked",
            Self::Waiting => "waiting",
            Self::Ignored => "ignored",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "linked" => Self::Linked,
            "waiting" => Self::Waiting,
            "ignored" => Self::Ignored,
            _ => Self::New,
        }
    }
}

/// A feed of a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedRow {
    pub feed_url: String,
    pub subscribed: bool,
    /// The sync timestamp of the last subscription change; `None`: only named by actions.
    pub changed: Option<i64>,
    pub state: FeedState,
    pub item_id: Option<ItemId>,
    /// The subscription has been put into the library (or found there) once.
    pub planned: bool,
    pub updated_at: DateTime<Utc>,
}

impl FeedRow {
    #[must_use]
    pub fn new(url: &str, now: DateTime<Utc>) -> Self {
        Self {
            feed_url: url.to_string(),
            subscribed: false,
            changed: None,
            state: FeedState::New,
            item_id: None,
            planned: false,
            updated_at: now,
        }
    }
}

/// Where an uploaded action stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionState {
    New,
    /// Handled; nothing to log (not a play, not far enough, already logged).
    Done,
    /// The episode was logged (or was in the history already).
    Logged,
    WaitingFeed,
    WaitingEpisode,
    Ignored,
}

impl ActionState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Done => "done",
            Self::Logged => "logged",
            Self::WaitingFeed => "waiting_feed",
            Self::WaitingEpisode => "waiting_episode",
            Self::Ignored => "ignored",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "done" => Self::Done,
            "logged" => Self::Logged,
            "waiting_feed" => Self::WaitingFeed,
            "waiting_episode" => Self::WaitingEpisode,
            "ignored" => Self::Ignored,
            _ => Self::New,
        }
    }

    /// Still to handle by a run.
    #[must_use]
    pub const fn open(self) -> bool {
        matches!(self, Self::New | Self::WaitingFeed | Self::WaitingEpisode)
    }
}

/// An episode action as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredAction {
    pub id: Uuid,
    pub user: UserId,
    pub feed_url: String,
    pub episode_url: String,
    pub guid: Option<String>,
    pub device: Option<String>,
    pub action: String,
    pub at: DateTime<Utc>,
    pub started: Option<i64>,
    pub position: Option<i64>,
    pub total: Option<i64>,
    /// The sync timestamp of its upload.
    pub uploaded: i64,
    pub state: ActionState,
    /// The episode it was matched to (item, season, number).
    pub episode: Option<(ItemId, u32, u32)>,
}

/// An episode of a feed as the podcast source answers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedEpisode {
    pub guid: Option<String>,
    pub media_url: String,
    pub title: String,
    pub published: Option<DateTime<Utc>>,
    pub season: Option<u32>,
    pub number: Option<u32>,
    pub duration_secs: Option<u32>,
}

/// Where feeds and their episodes come from (Podcast Index in the server, a fake in tests).
#[async_trait]
pub trait PodcastSource: Send + Sync {
    /// The podcast of a feed address as a new catalog item; `None` when the source knows no
    /// such feed.
    async fn by_feed_url(&self, url: &str) -> Result<Option<NewCatalogItem>, String>;
    /// The episodes of a podcast (the item's own source id, else `feed_url`), in any order.
    async fn episodes(
        &self,
        item: &CatalogItem,
        feed_url: Option<&str>,
    ) -> Result<Vec<FeedEpisode>, String>;
}

#[derive(Debug, Error)]
pub enum GpodderError {
    /// Wrong or missing credentials (401 with a Basic challenge).
    #[error("unauthorized")]
    Unauthorized,
    /// A request the docs answer with 400.
    #[error("{0}")]
    BadRequest(String),
    #[error("not found")]
    NotFound,
    #[error("{field}: {message}")]
    Invalid {
        field: &'static str,
        message: String,
    },
    #[error("{message}")]
    Conflict { code: &'static str, message: String },
    /// The podcast source failed; the job tries again.
    #[error("the podcast source failed: {0}")]
    Source(String),
    #[error(transparent)]
    App(#[from] AppError),
    #[error("podcast sync storage: {0}")]
    Port(#[from] PortError),
}

impl From<BadRequest> for GpodderError {
    fn from(e: BadRequest) -> Self {
        Self::BadRequest(e.0)
    }
}

/// A waiting episode on the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingEpisode {
    pub feed_url: String,
    pub episode_url: String,
    pub item_id: Option<ItemId>,
}

/// The Podcast sync card of a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overview {
    pub passwords: Vec<DevicePassword>,
    pub devices: Vec<Device>,
    pub subscribed: u32,
    pub linked: u32,
    pub waiting_feeds: Vec<String>,
    pub waiting_episodes: Vec<WaitingEpisode>,
    pub logged: u32,
}

/// What one run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcessReport {
    pub linked: u32,
    pub waiting: u32,
    pub logged: u32,
    pub planned: u32,
    /// More open actions are left: the run queued itself again.
    pub more: bool,
}

pub struct Gpodder {
    app: App,
    store: Arc<dyn GpodderStore>,
    source: Arc<dyn PodcastSource>,
}

/// The op id of a logged episode: the person and the episode, so a replay of the action,
/// another action of the same episode or a second run logs it once (DEC-159).
#[must_use]
pub fn op_id(user: UserId, item: ItemId, season: u32, number: u32) -> Uuid {
    Uuid::new_v5(
        &user.0,
        format!("gpodder|{}|{season}|{number}", item.0).as_bytes(),
    )
}

/// The key of a podcast's episodes, as one run knows them.
struct Known {
    keys: Vec<EpisodeKey>,
    fetched: Vec<FeedEpisode>,
}

impl Known {
    /// The key of an action's episode: by guid, by media address, or by the guid the feed
    /// gives that media address (an episode that moved to another address).
    fn find(&self, a: &StoredAction) -> Option<&EpisodeKey> {
        let by_guid = |g: &str| self.keys.iter().find(|k| k.guid.as_deref() == Some(g));
        a.guid
            .as_deref()
            .and_then(by_guid)
            .or_else(|| self.keys.iter().find(|k| k.media_url == a.episode_url))
            .or_else(|| {
                self.fetched
                    .iter()
                    .find(|e| e.media_url == a.episode_url)
                    .and_then(|e| e.guid.as_deref())
                    .and_then(by_guid)
            })
    }
}

impl Gpodder {
    #[must_use]
    pub fn new(app: App, store: Arc<dyn GpodderStore>, source: Arc<dyn PodcastSource>) -> Self {
        Self { app, store, source }
    }

    fn now(&self) -> DateTime<Utc> {
        self.app.clock.now()
    }

    // ------------------------------------------------------------ the card

    /// Make a device password; returns it and its key (shown once).
    ///
    /// # Errors
    /// A name over 60 characters, too many passwords, storage errors.
    pub async fn create_password(
        &self,
        actor: Actor,
        name: &str,
    ) -> Result<(DevicePassword, String), GpodderError> {
        let name = match name.trim() {
            "" => "AntennaPod",
            n => n,
        };
        if name.chars().count() > 60 {
            return Err(GpodderError::Invalid {
                field: "name",
                message: "at most 60 characters".into(),
            });
        }
        if self.store.passwords(actor.user_id).await?.len() >= MAX_PASSWORDS {
            return Err(GpodderError::Conflict {
                code: "too_many_passwords",
                message: format!("at most {MAX_PASSWORDS} device passwords"),
            });
        }
        let key = protocol::shown_password(&self.app.ids.new_token());
        let p = DevicePassword {
            id: self.app.ids.new_id(),
            user: actor.user_id,
            name: name.to_string(),
            created_at: self.now(),
            last_used_at: None,
        };
        let hash = self.app.ids.hash_token(&protocol::password_key(&key));
        self.store.insert_password(&p, &hash).await?;
        Ok((p, key))
    }

    /// Revoke a device password; its sessions end with it.
    ///
    /// # Errors
    /// Not the caller's password, storage errors.
    pub async fn revoke_password(&self, actor: Actor, id: Uuid) -> Result<(), GpodderError> {
        if self.store.delete_password(actor.user_id, id).await? {
            Ok(())
        } else {
            Err(GpodderError::NotFound)
        }
    }

    /// The Podcast sync card: passwords, devices, counts and what waits.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn overview(&self, actor: Actor) -> Result<Overview, GpodderError> {
        let user = actor.user_id;
        let feeds = self.store.feeds(user).await?;
        let count = |f: &dyn Fn(&FeedRow) -> bool| {
            u32::try_from(feeds.iter().filter(|r| f(r)).count()).unwrap_or(u32::MAX)
        };
        let mut waiting_episodes: Vec<WaitingEpisode> = Vec::new();
        for a in self.store.open_actions(user, ACTIONS_PER_RUN).await? {
            if a.state == ActionState::WaitingEpisode
                && !waiting_episodes
                    .iter()
                    .any(|w| w.episode_url == a.episode_url)
            {
                let item = feeds
                    .iter()
                    .find(|f| f.feed_url == a.feed_url)
                    .and_then(|f| f.item_id);
                waiting_episodes.push(WaitingEpisode {
                    feed_url: a.feed_url,
                    episode_url: a.episode_url,
                    item_id: item,
                });
            }
        }
        waiting_episodes.truncate(50);
        let logged = u32::try_from(
            self.store
                .actions_since(user, 0)
                .await?
                .iter()
                .filter(|a| a.state == ActionState::Logged)
                .filter_map(|a| a.episode)
                .collect::<HashSet<_>>()
                .len(),
        )
        .unwrap_or(u32::MAX);
        Ok(Overview {
            passwords: self.store.passwords(user).await?,
            devices: self.store.devices(user).await?,
            subscribed: count(&|f| f.subscribed),
            linked: count(&|f| f.subscribed && f.state == FeedState::Linked),
            waiting_feeds: feeds
                .iter()
                .filter(|f| f.state == FeedState::Waiting)
                .map(|f| f.feed_url.clone())
                .collect(),
            waiting_episodes,
            logged,
        })
    }

    async fn waiting_feed(&self, actor: Actor, url: &str) -> Result<FeedRow, GpodderError> {
        self.store
            .feeds(actor.user_id)
            .await?
            .into_iter()
            .find(|f| f.feed_url == url && f.state == FeedState::Waiting)
            .ok_or(GpodderError::NotFound)
    }

    /// "Find it": link a waiting feed with a podcast the person chose; what waited for it is
    /// handled by the next run (queued at once). The link is the person's own: it never
    /// decides the feed for anybody else (review F-4).
    ///
    /// # Errors
    /// No such waiting feed, an item that is not a podcast (`kind_mismatch`), storage errors.
    pub async fn match_feed(
        &self,
        actor: Actor,
        url: &str,
        item: ItemId,
    ) -> Result<(), GpodderError> {
        let feed = self.waiting_feed(actor, url).await?;
        if self.app.catalog_item(item).await?.kind.as_str() != "podcast" {
            return Err(GpodderError::Conflict {
                code: "kind_mismatch",
                message: "choose a podcast".into(),
            });
        }
        let now = self.now();
        self.store
            .set_feed(
                actor.user_id,
                &feed.feed_url,
                FeedState::Linked,
                Some(item),
                now,
            )
            .await?;
        self.store
            .reopen_actions(actor.user_id, &feed.feed_url)
            .await?;
        self.enqueue(actor.user_id).await
    }

    /// "Ignore": never ask again for this feed; its actions are left alone.
    ///
    /// # Errors
    /// No such waiting feed, storage errors.
    pub async fn ignore_feed(&self, actor: Actor, url: &str) -> Result<(), GpodderError> {
        let feed = self.waiting_feed(actor, url).await?;
        self.store
            .set_feed(
                actor.user_id,
                &feed.feed_url,
                FeedState::Ignored,
                None,
                self.now(),
            )
            .await?;
        self.store
            .reopen_actions(actor.user_id, &feed.feed_url)
            .await?;
        self.enqueue(actor.user_id).await
    }

    /// "Ignore" for an episode the feed does not list: its actions are left alone.
    ///
    /// # Errors
    /// No such waiting episode, storage errors.
    pub async fn ignore_episode(&self, actor: Actor, url: &str) -> Result<(), GpodderError> {
        let mut found = false;
        for a in self
            .store
            .open_actions(actor.user_id, ACTIONS_PER_RUN)
            .await?
        {
            if a.state == ActionState::WaitingEpisode && a.episode_url == url {
                self.store
                    .set_action(a.id, ActionState::Ignored, None)
                    .await?;
                found = true;
            }
        }
        if found {
            Ok(())
        } else {
            Err(GpodderError::NotFound)
        }
    }

    // ------------------------------------------------------------ sign-in

    /// Check HTTP Basic credentials for the user named in the path: the user name (case
    /// apart) and one of the person's device passwords, never the account password. Returns
    /// the person and the password used.
    ///
    /// # Errors
    /// `Unauthorized` for anything that does not fit; storage errors.
    pub async fn check_basic(
        &self,
        path_user: &str,
        user: &str,
        password: &str,
    ) -> Result<(Actor, Uuid), GpodderError> {
        let name = normalize_username(user);
        if name.is_empty() || name != normalize_username(path_user) {
            return Err(GpodderError::Unauthorized);
        }
        let key = protocol::password_key(password);
        if key.is_empty() {
            return Err(GpodderError::Unauthorized);
        }
        let Some(person) = self.app.user_by_username(&name).await? else {
            return Err(GpodderError::Unauthorized);
        };
        let hash = self.app.ids.hash_token(&key);
        let Some(p) = self.store.password_by_hash(&hash).await? else {
            return Err(GpodderError::Unauthorized);
        };
        if p.user != person.id {
            return Err(GpodderError::Unauthorized);
        }
        let now = self.now();
        // at most one write an hour per password
        if p.last_used_at
            .is_none_or(|t| now - t > chrono::Duration::hours(1))
        {
            self.store.touch_password(p.id, now).await?;
        }
        Ok((
            Actor {
                user_id: person.id,
                role: person.role,
            },
            p.id,
        ))
    }

    /// The login call: a session for the `sessionid` cookie; returns its value.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn login(&self, actor: Actor, password: Uuid) -> Result<String, GpodderError> {
        let token = self.app.ids.new_token();
        let until = self.now() + chrono::Duration::days(SESSION_DAYS);
        self.store
            .insert_session(
                &self.app.ids.hash_token(&token),
                actor.user_id,
                password,
                until,
            )
            .await?;
        Ok(token)
    }

    /// The person of a `sessionid` cookie, checked against the user named in the path (the
    /// docs: a cookie of another user is a bad request).
    ///
    /// # Errors
    /// `Unauthorized` for an unknown or expired session, `BadRequest` for another user's.
    pub async fn session(&self, path_user: &str, token: &str) -> Result<Actor, GpodderError> {
        let Some(user) = self
            .store
            .session(&self.app.ids.hash_token(token), self.now())
            .await?
        else {
            return Err(GpodderError::Unauthorized);
        };
        let person = self.app.user(user).await?;
        if person.username != normalize_username(path_user) {
            return Err(GpodderError::BadRequest(
                "the session belongs to another user".into(),
            ));
        }
        Ok(Actor {
            user_id: person.id,
            role: person.role,
        })
    }

    /// The logout call: the session ends.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn logout(&self, token: &str) -> Result<(), GpodderError> {
        Ok(self
            .store
            .delete_session(&self.app.ids.hash_token(token))
            .await?)
    }

    // ------------------------------------------------------------ devices

    /// `GET /api/2/devices/<user>.json`; every device counts the person's subscriptions.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn devices(&self, user: UserId) -> Result<Vec<DeviceOut>, GpodderError> {
        let subscribed = self.subscribed(user).await?;
        Ok(self
            .store
            .devices(user)
            .await?
            .into_iter()
            .map(|d| DeviceOut {
                id: d.id,
                caption: d.caption,
                kind: d.kind,
                subscriptions: subscribed,
            })
            .collect())
    }

    async fn subscribed(&self, user: UserId) -> Result<u32, GpodderError> {
        Ok(u32::try_from(
            self.store
                .feeds(user)
                .await?
                .iter()
                .filter(|f| f.subscribed)
                .count(),
        )
        .unwrap_or(u32::MAX))
    }

    /// Create a device, or change its caption and type.
    ///
    /// # Errors
    /// An invalid device id or type, too many devices, storage errors.
    pub async fn update_device(
        &self,
        user: UserId,
        id: &str,
        update: DeviceUpdate,
    ) -> Result<(), GpodderError> {
        let u = update.checked()?;
        self.device(user, id).await?;
        self.store
            .put_device(
                user,
                id,
                u.caption.as_deref(),
                u.kind.as_deref(),
                self.now(),
            )
            .await?;
        Ok(())
    }

    /// Make sure the device exists (an unknown device is created, the docs).
    async fn device(&self, user: UserId, id: &str) -> Result<(), GpodderError> {
        if !protocol::valid_device_id(id) {
            return Err(GpodderError::BadRequest("invalid device id".into()));
        }
        let devices = self.store.devices(user).await?;
        if devices.iter().any(|d| d.id == id) {
            return Ok(());
        }
        if devices.len() >= MAX_DEVICES {
            return Err(GpodderError::BadRequest(format!(
                "at most {MAX_DEVICES} devices"
            )));
        }
        self.store
            .put_device(user, id, None, None, self.now())
            .await?;
        Ok(())
    }

    // ------------------------------------------------------------ subscriptions

    /// Apply a subscription upload; answers the timestamp and the rewritten addresses.
    ///
    /// # Errors
    /// An invalid device id, a refused upload, storage errors.
    pub async fn upload_subscriptions(
        &self,
        user: UserId,
        device: &str,
        changes: SubscriptionChanges,
    ) -> Result<UploadAnswer, GpodderError> {
        self.device(user, device).await?;
        let clean = protocol::clean_changes(changes)?;
        let now = self.now();
        let ts = now.timestamp();
        self.store
            .change_subscriptions(user, &clean.add, &clean.remove, ts, now)
            .await?;
        if !clean.add.is_empty() {
            self.enqueue(user).await?;
        }
        Ok(UploadAnswer {
            timestamp: ts,
            update_urls: clean.update_urls,
        })
    }

    /// The subscription changes since `since` (the person's list, for every device).
    ///
    /// # Errors
    /// An invalid device id, storage errors.
    pub async fn subscriptions_since(
        &self,
        user: UserId,
        device: &str,
        since: i64,
    ) -> Result<SubscriptionDelta, GpodderError> {
        self.device(user, device).await?;
        let now = self.now();
        let mut out = SubscriptionDelta {
            timestamp: now.timestamp(),
            ..SubscriptionDelta::default()
        };
        for (url, on) in self.store.subscription_changes(user, since).await? {
            if on {
                out.add.push(url);
            } else {
                out.remove.push(url);
            }
        }
        Ok(out)
    }

    // ------------------------------------------------------------ episode actions

    /// Store an upload of episode actions (an equal action stored before is left out) and
    /// queue a run.
    ///
    /// # Errors
    /// A refused upload, storage errors.
    pub async fn upload_actions(
        &self,
        user: UserId,
        body: &[u8],
    ) -> Result<UploadAnswer, GpodderError> {
        let (actions, update_urls) = protocol::parse_actions(body)?;
        let now = self.now();
        let ts = now.timestamp();
        let mut feeds: Vec<String> = Vec::new();
        let mut stored = Vec::with_capacity(actions.len());
        for a in actions {
            if !feeds.contains(&a.podcast) {
                feeds.push(a.podcast.clone());
            }
            if let Some(d) = &a.device {
                self.device(user, d).await?;
            }
            let play = a.action == "play";
            stored.push(StoredAction {
                id: self.app.ids.new_id(),
                user,
                feed_url: a.podcast,
                episode_url: a.episode,
                guid: a.guid,
                device: a.device,
                action: a.action,
                at: a.timestamp.unwrap_or(now),
                started: a.started.filter(|_| play),
                position: a.position.filter(|_| play),
                total: a.total.filter(|_| play),
                uploaded: ts,
                state: ActionState::New,
                episode: None,
            });
        }
        self.store.ensure_feeds(user, &feeds, now).await?;
        if self.store.insert_actions(&stored).await? > 0 {
            self.enqueue(user).await?;
        }
        Ok(UploadAnswer {
            timestamp: ts,
            update_urls,
        })
    }

    /// The actions uploaded at or after `since`, optionally of one feed or device, or only
    /// the latest per episode (`aggregated`). Only what came in through the sync is
    /// answered; logs made by hand are not turned into actions (DEC-968).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn actions_since(
        &self,
        user: UserId,
        since: i64,
        aggregated: bool,
        podcast: Option<&str>,
        device: Option<&str>,
    ) -> Result<ActionsAnswer, GpodderError> {
        let now = self.now();
        let mut list: Vec<StoredAction> = self
            .store
            .actions_since(user, since)
            .await?
            .into_iter()
            .filter(|a| podcast.is_none_or(|p| a.feed_url == p))
            .filter(|a| device.is_none_or(|d| a.device.as_deref() == Some(d)))
            .collect();
        if aggregated {
            let mut latest: HashMap<(String, String), StoredAction> = HashMap::new();
            for a in list {
                let key = (a.feed_url.clone(), a.episode_url.clone());
                match latest.get(&key) {
                    Some(b) if (b.at, b.uploaded) > (a.at, a.uploaded) => {}
                    _ => {
                        latest.insert(key, a);
                    }
                }
            }
            list = latest.into_values().collect();
            list.sort_by_key(|a| (a.uploaded, a.at, a.id));
        }
        Ok(ActionsAnswer {
            actions: list
                .into_iter()
                .map(|a| ActionOut {
                    podcast: a.feed_url,
                    episode: a.episode_url,
                    guid: a.guid,
                    device: a.device,
                    action: a.action,
                    timestamp: protocol::format_time(a.at),
                    started: a.started,
                    position: a.position,
                    total: a.total,
                })
                .collect(),
            timestamp: now.timestamp(),
        })
    }

    // ------------------------------------------------------------ the job

    async fn enqueue(&self, user: UserId) -> Result<(), GpodderError> {
        self.app
            .jobs
            .enqueue(NewJob {
                lane: Lane::BackgroundRefresh,
                kind: PROCESS_JOB.into(),
                payload: serde_json::json!({ "user_id": user.0 }),
                dedupe_key: Some(format!("{PROCESS_JOB}:{}", user.0)),
                priority: 0,
                run_at: None,
            })
            .await?;
        Ok(())
    }

    /// The podcast item of a feed: one found before (by anybody, through the source), else
    /// the source by feed address (a new item is stored and its details refreshed);
    /// `Ok(None)` when the source does not know it.
    async fn resolve(&self, url: &str) -> Result<Option<ItemId>, GpodderError> {
        if let Some(item) = self.store.feed_item(url).await? {
            return Ok(Some(item));
        }
        let Some(new) = self
            .source
            .by_feed_url(url)
            .await
            .map_err(GpodderError::Source)?
        else {
            return Ok(None);
        };
        let item = self.app.ensure_catalog_item(new).await?;
        self.store.put_feed_item(url, item.id).await?;
        let _ = self
            .app
            .jobs
            .enqueue(NewJob {
                lane: Lane::BackgroundRefresh,
                kind: app::REFRESH_JOB.into(),
                payload: serde_json::json!({ "item_id": item.id }),
                dedupe_key: Some(format!("{}:{}", app::REFRESH_JOB, item.id)),
                priority: 0,
                run_at: None,
            })
            .await;
        Ok(Some(item.id))
    }

    /// Fetch a podcast's episodes from its feed: new episodes get their numbers (given once),
    /// names and dates go into the episode tables.
    async fn fetch_episodes(&self, item: ItemId, feed_url: &str) -> Result<Known, GpodderError> {
        let record = self.app.catalog_item(item).await?;
        let mut fetched = self
            .source
            .episodes(&record, Some(feed_url))
            .await
            .map_err(GpodderError::Source)?;
        fetched.retain(|e| !e.media_url.is_empty() || e.guid.is_some());
        // oldest first: a first fetch numbers by publication date
        fetched.sort_by_key(|e| (e.published.is_none(), e.published));
        let candidates: Vec<KeyCandidate> = fetched
            .iter()
            .map(|e| KeyCandidate {
                media_url: e.media_url.clone(),
                guid: e.guid.clone(),
                season: e.season,
                number: e.number,
            })
            .collect();
        let keys = self.store.add_episode_keys(item, &candidates).await?;
        let language = app::original_language(&record).unwrap_or("en");
        let episodes: Vec<CatalogEpisode> = keys
            .iter()
            .filter_map(|k| {
                let e = fetched.iter().find(|e| {
                    e.media_url == k.media_url || (k.guid.is_some() && e.guid == k.guid)
                })?;
                let mut ep = CatalogEpisode::new(
                    k.season,
                    k.number,
                    e.published.map(|p| p.date_naive()),
                    e.duration_secs.map(|s| s.div_ceil(60)).filter(|m| *m > 0),
                );
                ep.titles
                    .insert(language.to_string(), e.title.trim().to_string());
                Some(ep)
            })
            .collect();
        self.app
            .merge_podcast_episodes(item, FEED_CONNECTOR, &episodes)
            .await?;
        self.store.set_episodes_fetched(item, self.now()).await?;
        Ok(Known { keys, fetched })
    }

    /// The job [`PROCESS_JOB`] for one person: match new feeds, handle open actions, put
    /// subscriptions never played into the library as Planned. Safe to run twice: a feed
    /// lookup is stored once, an episode is logged with its op id, numbers are given under
    /// a lock per podcast.
    ///
    /// # Errors
    /// Storage errors; a failing podcast source after the work that did not need it (the
    /// job tries again).
    pub async fn process(&self, user: UserId) -> Result<ProcessReport, GpodderError> {
        let Some(person) = self.app.user_opt(user).await? else {
            return Ok(ProcessReport::default());
        };
        let actor = Actor {
            user_id: person.id,
            role: person.role,
        };
        let mut report = ProcessReport::default();
        let mut feeds: HashMap<String, FeedRow> = self
            .store
            .feeds(user)
            .await?
            .into_iter()
            .map(|f| (f.feed_url.clone(), f))
            .collect();
        let mut source_error = self.resolve_new(user, &mut feeds, &mut report).await?;
        let open = self.store.open_actions(user, ACTIONS_PER_RUN).await?;
        report.more = open.len() >= usize::try_from(ACTIONS_PER_RUN).unwrap_or(usize::MAX);
        let mut known: HashMap<ItemId, Known> = HashMap::new();
        let mut fetched_now: HashSet<ItemId> = HashSet::new();
        for a in open {
            let Some(f) = feeds.get(&a.feed_url) else {
                continue;
            };
            let state = match (f.state, f.item_id) {
                (FeedState::New, _) => continue,
                (FeedState::Ignored, _) => ActionState::Ignored,
                (FeedState::Waiting, _) | (FeedState::Linked, None) => ActionState::WaitingFeed,
                (FeedState::Linked, Some(item)) => {
                    match self
                        .take(actor, item, &a, &mut known, &mut fetched_now)
                        .await
                    {
                        Ok(s) => s,
                        Err(GpodderError::Source(e)) => {
                            source_error = Some(e);
                            ActionState::WaitingEpisode
                        }
                        Err(e) => return Err(e),
                    }
                }
            };
            if state == ActionState::Logged {
                report.logged += 1;
            }
            if state != a.state || state == ActionState::Logged {
                let episode = match state {
                    ActionState::Logged | ActionState::Done => f.item_id.and_then(|item| {
                        known
                            .get(&item)
                            .and_then(|k| k.find(&a))
                            .map(|k| (item, k.season, k.number))
                    }),
                    _ => None,
                };
                self.store.set_action(a.id, state, episode).await?;
            }
        }
        self.plan_subscriptions(actor, &feeds, &mut report).await?;
        if report.more {
            self.enqueue(user).await?;
        }
        self.app
            .events
            .publish(AppEvent {
                topic: SYNCED_TOPIC.into(),
                entity: None,
                audience: vec![user],
                payload: serde_json::json!({}),
            })
            .await;
        match source_error {
            Some(e) => Err(GpodderError::Source(e)),
            None => Ok(report),
        }
    }

    /// Look up the feeds not looked up yet; returns the source's error when it failed (the
    /// rest wait for the next run).
    async fn resolve_new(
        &self,
        user: UserId,
        feeds: &mut HashMap<String, FeedRow>,
        report: &mut ProcessReport,
    ) -> Result<Option<String>, GpodderError> {
        let new: Vec<String> = feeds
            .values()
            .filter(|f| f.state == FeedState::New)
            .map(|f| f.feed_url.clone())
            .take(FEEDS_PER_RUN)
            .collect();
        for url in new {
            let (state, item) = match self.resolve(&url).await {
                Ok(Some(item)) => (FeedState::Linked, Some(item)),
                Ok(None) => (FeedState::Waiting, None),
                Err(GpodderError::Source(e)) => return Ok(Some(e)),
                Err(e) => return Err(e),
            };
            self.store
                .set_feed(user, &url, state, item, self.now())
                .await?;
            if state == FeedState::Linked {
                report.linked += 1;
            } else {
                report.waiting += 1;
            }
            if let Some(f) = feeds.get_mut(&url) {
                f.state = state;
                f.item_id = item;
            }
        }
        Ok(None)
    }

    /// A subscription never played becomes Planned, only when it is not in the library, and
    /// only once (DEC-937 ruling 8).
    async fn plan_subscriptions(
        &self,
        actor: Actor,
        feeds: &HashMap<String, FeedRow>,
        report: &mut ProcessReport,
    ) -> Result<(), GpodderError> {
        for f in feeds.values() {
            let Some(item) = f.item_id else { continue };
            if !f.subscribed || f.planned || f.state != FeedState::Linked {
                continue;
            }
            if self.app.entry(actor, item).await?.is_none() {
                self.app
                    .add_to_library(actor, item, Some(Status::planned()))
                    .await?;
                report.planned += 1;
            }
            self.store.set_planned(actor.user_id, &f.feed_url).await?;
        }
        Ok(())
    }

    /// One open action of a linked feed.
    async fn take(
        &self,
        actor: Actor,
        item: ItemId,
        a: &StoredAction,
        known: &mut HashMap<ItemId, Known>,
        fetched_now: &mut HashSet<ItemId>,
    ) -> Result<ActionState, GpodderError> {
        let (Some(position), Some(total)) = (a.position, a.total) else {
            return Ok(ActionState::Done);
        };
        if a.action != "play" || !protocol::listened(position, total) {
            return Ok(ActionState::Done);
        }
        if let std::collections::hash_map::Entry::Vacant(slot) = known.entry(item) {
            slot.insert(Known {
                keys: self.store.episode_keys(item).await?,
                fetched: Vec::new(),
            });
        }
        let mut key = known
            .get(&item)
            .and_then(|k| k.find(a))
            .map(|k| (k.season, k.number));
        if key.is_none() && !fetched_now.contains(&item) {
            let last = self.store.episodes_fetched(item).await?;
            let stale = last.is_none_or(|t| {
                self.now() - t > chrono::Duration::hours(FETCH_EVERY_HOURS) || a.at > t
            });
            if stale {
                fetched_now.insert(item);
                let k = self.fetch_episodes(item, &a.feed_url).await?;
                known.insert(item, k);
                key = known
                    .get(&item)
                    .and_then(|k| k.find(a))
                    .map(|k| (k.season, k.number));
            }
        }
        let Some((season, number)) = key else {
            return Ok(ActionState::WaitingEpisode);
        };
        // logged once: an episode already in the person's history (by hand or an earlier
        // action) is not logged again (DEC-967)
        let views = app::episode_view_counts(&self.app.progress(actor, item).await?);
        if views.contains_key(&(season, number)) {
            return Ok(ActionState::Logged);
        }
        self.app
            .import_progress(
                actor,
                item,
                Progress::Episode {
                    season,
                    episode: number,
                },
                Some(a.at),
                Some(op_id(actor.user_id, item, season, number)),
            )
            .await?;
        Ok(ActionState::Logged)
    }
}

/// A user name as accounts store it (`contracts::auth::normalize_username`).
fn normalize_username(raw: &str) -> String {
    raw.trim().to_lowercase()
}
