//! Connected servers in Settings > Integrations (package F, #36, #42): `GET /connections` and
//! the answers of its REST routes.

use serde::{Deserialize, Serialize};
#[cfg(feature = "openapi")]
use utoipa::ToSchema;

/// One connected server and its waiting list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct ConnectionDto {
    pub id: String,
    /// `audiobookshelf` or `jellyfin`.
    pub kind: String,
    pub base_url: String,
    /// Jellyfin: the user whose history is read.
    pub remote_user: Option<String>,
    /// `active`, `paused` or `refused` (the server refused the key).
    pub state: String,
    pub created_at: String,
    pub last_sync_at: Option<String>,
    pub next_sync_at: Option<String>,
    /// A problem code of the last sync (`unreachable`, `key_refused`, `server_error`, ...);
    /// never text the server sent.
    pub last_error: Option<String>,
    /// Steps the last sync recorded.
    pub last_recorded: u32,
    pub last_title: Option<String>,
    /// The dry run of "Bring in your history", once started.
    pub history_import: Option<String>,
    /// Polled every 15 minutes (Audiobookshelf).
    pub polled: bool,
    pub linked: u32,
    pub ignored: u32,
    pub waiting: Vec<WaitingDto>,
}

/// A remote item without a match, as its server described it (shown to its owner only).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct WaitingDto {
    /// The server's id of the item: the `source_id` of the waiting-list routes.
    pub remote_id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    /// A position or finish is kept for it (recorded when it is matched).
    pub pending: bool,
}

/// The answer of `POST /connections`: the connection and what the test read found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct ConnectionCreatedDto {
    pub connection: ConnectionDto,
    /// Audiobookshelf: libraries the user sees.
    pub libraries: u32,
    /// Audiobookshelf: books in progress; Jellyfin: played movies and episodes.
    pub in_progress: u32,
    /// Audiobookshelf: finished books.
    pub finished: u32,
}
