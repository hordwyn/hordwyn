//! Plain data exchanged with connectors (WIT-compatible: records, enums, strings, lists).

use app::ports::HttpError;
use domain::catalog::ExternalId;
use domain::edition::EditionFormat;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Search,
    Details,
    People,
    Groups,
    Trending,
    Translations,
    Images,
    /// Per-episode release dates of one season (WP4-7).
    Episodes,
    /// The editions of a book's work, and one edition by an id of it (issue #20).
    Editions,
    /// A film series and its parts (TMDB collections, #29 T4).
    Collections,
    /// What the source recommends for one item, asked with its id only (#30 T7).
    Recommendations,
    /// A podcast by its feed address and the episodes of its feed (#37).
    Feeds,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateLimit {
    pub per_second: u32,
    pub burst: u32,
    pub max_concurrency: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Auth {
    None,
    /// Secret read from the named environment variable / config key.
    ApiKey {
        env: String,
    },
    Bearer {
        env: String,
    },
}

/// Shown on detail pages and on the "Data sources" page (D-5.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attribution {
    pub text: String,
    pub url: String,
    pub licence: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorInfo {
    pub id: String,
    pub name: String,
    /// Kind ids served, e.g. `movie`.
    pub kinds: Vec<String>,
    pub capabilities: Vec<Capability>,
    pub rate_limit: RateLimit,
    pub auth: Auth,
    pub attribution: Attribution,
    /// `host`, `host:port` or `*.domain` values the connector may contact
    /// ([`crate::ConnectorPolicy::hosts`]).
    pub hosts: Vec<String>,
    /// Default HTTP cache TTL for responses without `Cache-Control: max-age`.
    pub cache_ttl_secs: u64,
    /// Does the source get the operator contact in the `User-Agent`?
    #[serde(default)]
    pub contact: crate::contact::ContactUse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchRequest {
    pub kind: String,
    pub query: String,
    pub language: Option<String>,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailsRequest {
    pub kind: String,
    /// An id in this connector's namespace.
    pub id: String,
    pub language: Option<String>,
}

/// The episodes of one season of an item (WP4-7), with their names in `language` (#10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodesRequest {
    pub kind: String,
    /// An id in this connector's namespace.
    pub id: String,
    pub season: u32,
    /// The language of the names (ISO 639-1, DEC-887); `None`: dates only, no names.
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageKind {
    Cover,
    Backdrop,
    Person,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageRef {
    pub kind: ImageKind,
    pub url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// What a connector knows about one item. `complete` is false for search results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub connector: String,
    pub kind: String,
    pub external_ids: Vec<ExternalId>,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
    pub description: Option<String>,
    /// Kind attributes (validated by the kind registry before storage).
    pub attributes: serde_json::Value,
    pub images: Vec<ImageRef>,
    pub complete: bool,
    /// How well known the item is at this source, when its answer says so (see
    /// `domain::catalog::CatalogItem::popularity`).
    #[serde(default)]
    pub popularity: Option<f64>,
    /// The edition the answer is about, when the query named one (an ISBN, issue #20): the
    /// item stays the work, the edition comes along.
    #[serde(default)]
    pub edition: Option<EditionSnapshot>,
    /// The item's titles in other languages and its alternative titles, when the details
    /// answer gives them (TMDB `translations`, `alternative_titles`; `TheTVDB` translations and
    /// aliases; L5, #12 A).
    #[serde(default)]
    pub titles: Vec<domain::catalog::ItemTitle>,
}

/// What a connector knows about one edition of a book (issue #20); the app stores it as a
/// `domain::edition::Edition` of the work item when somebody picks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditionSnapshot {
    pub connector: String,
    /// The work it belongs to, in the connector's namespace.
    pub work: Option<String>,
    /// The edition's ids: the source's own (`openlibrary` `OL...M`) and its ISBN-13s.
    pub external_ids: Vec<ExternalId>,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub edition_name: Option<String>,
    pub format: EditionFormat,
    /// The source's words for the format, as given.
    pub format_text: Option<String>,
    pub publishers: Vec<String>,
    pub published: Option<String>,
    pub year: Option<i32>,
    pub pages: Option<u32>,
    /// `pagination` or `number_of_pages` (`domain::edition::pages_from`).
    pub pages_from: Option<String>,
    /// ISO 639-2 code (`eng`).
    pub language: Option<String>,
    pub cover_url: Option<String>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectorError {
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error("upstream answered {status}")]
    Status { status: u16 },
    /// The provider rejected the requesting member's own credential (their `TheTVDB` PIN);
    /// the instance key is not affected (UX2-S2).
    #[error("the provider rejected your own credential for this source (HTTP {status})")]
    UserCredentialRejected { status: u16 },
    #[error("not found")]
    NotFound,
    #[error("missing credentials: {0}")]
    MissingCredentials(String),
    #[error("cannot parse upstream response: {0}")]
    Parse(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
}

/// One season as a source answers it (#12 B): its name in the asked language, when it has
/// one, and its episodes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeasonAnswer {
    pub name: Option<String>,
    pub episodes: Vec<domain::catalog::CatalogEpisode>,
}

/// A film series as a source answers it (TMDB collection details, #29 T4): its name and its
/// parts as search-like snapshots (id, title, release date, poster), in the source's order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollectionAnswer {
    pub id: String,
    pub name: String,
    pub parts: Vec<Snapshot>,
}

/// One episode of a podcast feed as a source lists it (#37): what the podcast sync needs to
/// number it once and find it again (guid, media address), its name, date and length.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedEpisodeSnapshot {
    pub guid: Option<String>,
    pub media_url: String,
    pub title: String,
    /// Unix seconds.
    pub published: Option<i64>,
    /// The feed's own season and episode numbers, when it gives them.
    pub season: Option<u32>,
    pub number: Option<u32>,
    pub duration_secs: Option<u32>,
}
