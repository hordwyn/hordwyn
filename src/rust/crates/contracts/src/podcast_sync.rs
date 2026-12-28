//! The Podcast sync card in Settings > Integrations (#37): `GET /podcast-sync` and the
//! answers of its REST routes. The sync itself speaks the gpodder.net API under `/api/2`.

use serde::{Deserialize, Serialize};
#[cfg(feature = "openapi")]
use utoipa::ToSchema;

/// The person's podcast sync.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct PodcastSyncDto {
    /// What to enter in AntennaPod as the server address (the public address).
    pub server: String,
    /// The user name to enter in AntennaPod.
    pub username: String,
    pub passwords: Vec<DevicePasswordDto>,
    pub devices: Vec<SyncDeviceDto>,
    /// Feeds the person is subscribed to, and how many of them are matched to a podcast.
    pub subscribed: u32,
    pub linked: u32,
    /// Episodes logged through the sync.
    pub logged: u32,
    /// Feed addresses no podcast was found for ("Find it", "Ignore").
    pub waiting_feeds: Vec<String>,
    /// Played episodes the feed does not list ("Ignore").
    pub waiting_episodes: Vec<WaitingEpisodeDto>,
}

/// A device password (its key is shown once, at creation).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct DevicePasswordDto {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub last_used_at: Option<String>,
}

/// A device AntennaPod registered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct SyncDeviceDto {
    pub id: String,
    pub caption: String,
    /// `desktop`, `laptop`, `mobile`, `server` or `other`.
    pub kind: String,
    pub updated_at: String,
}

/// A played episode the feed does not list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct WaitingEpisodeDto {
    pub feed_url: String,
    pub episode_url: String,
    /// The podcast of its feed, when matched.
    pub item_id: Option<String>,
}

/// The answer of `POST /podcast-sync/passwords`: the password once, with what to enter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct DevicePasswordCreatedDto {
    pub password: DevicePasswordDto,
    /// The device password itself; never shown again.
    pub key: String,
    pub server: String,
    pub username: String,
}
