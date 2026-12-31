//! DTOs shared between server and clients (web app, Tauri, scripts). Plain serde data,
//! wasm-safe, no domain internals. With feature `openapi` they also describe themselves for
//! the REST API's OpenAPI document.
#![deny(unsafe_code)]

pub mod access_tokens;
pub mod admin;
pub mod auth;
pub mod browse;
pub mod connections;
pub mod editions;
pub mod goals;
pub mod imports;
pub mod locale;
pub mod planning;
pub mod podcast_sync;
pub mod sharing;
pub mod sheets;
pub mod usage;

pub use browse::*;
pub use editions::*;
pub use goals::*;
pub use planning::*;
pub use sharing::*;
pub use sheets::*;

use serde::{Deserialize, Serialize};

#[cfg(feature = "openapi")]
use utoipa::ToSchema;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct UserDto {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub email: Option<String>,
    /// `admin` or `member`.
    pub role: String,
    pub self_companion: String,
    /// Privacy: linked participants see the sessions this user logs.
    #[serde(default)]
    pub share_sessions: bool,
    /// Chosen language (`en`, `de`); `null` follows the browser, then the brand default.
    #[serde(default)]
    pub locale: Option<String>,
    /// IANA time zone; `null` follows the instance default, then UTC (DEC-239).
    #[serde(default)]
    pub time_zone: Option<String>,
    /// The language titles and names are shown in (ISO 639-1, issue #10); `null` follows
    /// `locale`, then the instance language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_language: Option<String>,
    /// How sessions of linked people arrive unless chosen per person (`auto`, `ask`,
    /// `hide`; issue #19).
    #[serde(default = "auto_word")]
    pub receive_default: String,
}

fn auto_word() -> String {
    "auto".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ExternalIdDto {
    pub namespace: String,
    pub value: String,
}

/// Placeholder data for an image that is not loaded yet (D-7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ImageDto {
    /// URL to use in `src` (our `/assets/...` path or the provider URL as a fallback).
    pub url: String,
    /// `srcset`-ready variants, empty when only the fallback exists.
    pub variants: Vec<ImageVariantDto>,
    /// Base64 thumbhash for an instant blurred placeholder.
    pub thumbhash: Option<String>,
    /// `#rrggbb`.
    pub dominant_color: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ImageVariantDto {
    pub url: String,
    pub width: u32,
    pub mime: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct CatalogItemDto {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
    pub description: Option<String>,
    pub cover: Option<ImageDto>,
    pub external_ids: Vec<ExternalIdDto>,
    /// Kind-specific attributes, validated against the kind's JSON Schema.
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub attributes: serde_json::Value,
    /// `stub`, `partial`, `full` or `failed` (D-6.1). Not `full` means a refresh may follow
    /// as an `entity.updated` event.
    pub state: String,
    /// Connector that supplied each field.
    pub provenance: std::collections::BTreeMap<String, String>,
    /// The edition this item is about for the viewer (issue #20): the one their entry names
    /// (the page total and cover above are then that edition's), or the edition an ISBN
    /// search found (adding the row sets it). Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<EditionDto>,
}

/// An item a person enters by hand (`POST /items`, v1-manual): something no source knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct NewItemDto {
    /// An enabled kind.
    pub kind: String,
    /// 1 to 500 characters after trimming.
    pub title: String,
    /// 1 to the current year plus 5.
    #[serde(default)]
    pub year: Option<i32>,
    /// Address of a picture: `https` only, up to 2000 characters, no user info. Every
    /// browser that shows the item loads it from there; the server never fetches it. On a
    /// hosted instance only an admin may set one.
    #[serde(default)]
    pub cover_url: Option<String>,
    /// Add the item although items of the kind with this title exist (409 `conflict` on the
    /// field `title` otherwise, naming them): a second one is the person's choice.
    #[serde(default)]
    pub allow_duplicate: bool,
}

/// The details a person may correct on an item no source answers for (`PATCH /items/{id}`).
/// The three fields are sent together; a field whose value changes is marked as set by a
/// person and survives later refreshes. `year` absent or null: none. `cover_url` absent or
/// null: an address a person set is removed; a cover from a source stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ItemDetailsDto {
    pub title: String,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct LibraryEntryDto {
    pub id: String,
    pub item_id: String,
    pub kind: String,
    pub status: String,
    /// 0..=100.
    pub rating: Option<u8>,
    pub notes: Option<String>,
    pub added_at: String,
    /// The edition the reader holds (`EditionDto::id`, issue #20); absent: the work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<String>,
    /// Earlier times that were never logged (issue #14, 0 to 999): added to the shown count,
    /// never to stats, goals or the history.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub earlier_passes: u32,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Body of `PUT /library/{item_id}/earlier-passes` (issue #14): 0 to 999.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct EarlierPassesDto {
    pub earlier_passes: u32,
}

/// How often one episode was seen, when more than once (issue #11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct EpisodeViewsDto {
    pub season: u32,
    pub episode: u32,
    pub views: u32,
}

/// A library row with its catalog item, for grids.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct LibraryItemDto {
    pub entry: LibraryEntryDto,
    pub item: CatalogItemDto,
}

/// One page of the library, most recently added first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct LibraryPageDto {
    pub items: Vec<LibraryItemDto>,
    /// Entries in the whole library.
    pub total: u64,
    /// Pass as `after` for the next page; absent on the last page (keyset paging, DEC-416).
    pub next: Option<String>,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ProgressEventDto {
    pub id: String,
    pub item_id: String,
    pub occurred_at: String,
    /// Progress as a tagged object, see `NewProgressDto`.
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub progress: serde_json::Value,
    /// The status this event moved the entry to (`in_progress` for the first log of a
    /// Planned entry and for a rewatch start, `completed` for a finish and for the episode
    /// that finished a rewatch run); absent when it moved nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The language the view was watched, read or heard in (#22): ISO 639-1, one of the 41
    /// title languages; absent when not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// Body of `POST /items/{id}/progress`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct NewProgressDto {
    /// Progress in the domain's tagged form, e.g. `{"type": "finished"}` or
    /// `{"type": "episode", "season": 1, "episode": 3}`.
    /// `{"type": "rewatch"}` starts a rewatch run of a show that is Completed (the status
    /// becomes In progress, see `RewatchDto`); `{"type": "rewatch_stop"}` ends the run that
    /// is open, unfinished (the status goes back to Completed).
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub progress: serde_json::Value,
    /// RFC 3339; defaults to now.
    pub occurred_at: Option<String>,
    /// Idempotency key (UUID).
    pub client_op_id: Option<String>,
    /// Companion ids this was done with ("watched with"); logged as a session.
    #[serde(default)]
    pub with: Vec<String>,
    /// The language of the view (#22): ISO 639-1 (or any tag of an offered language);
    /// `""` logs it without one; absent: the language of the last view of the item (a page
    /// read in an edition: the edition's language).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// A person's own "also known as" title of an item (#12 C): private to them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct OwnTitleDto {
    pub title: String,
    /// The season it stands for, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct CompanionDto {
    pub id: String,
    pub name: String,
    pub notes: Option<String>,
    pub is_self: bool,
    pub linked_user: Option<String>,
    pub merged_into: Option<String>,
    /// For a linked entry: how that account's sessions reach the caller (`auto`, `ask`,
    /// `hide`); `null` follows the caller's default (issue #19).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receive: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SearchResponseDto {
    /// Correlates the `search.results` events that stream connector results.
    pub search_id: String,
    /// Local results, answered without waiting for any provider.
    pub items: Vec<CatalogItemDto>,
    /// Ids of the local results that are in the searcher's library, in the order of `items`
    /// (OT-3: a client leads with them).
    #[serde(default)]
    pub in_library: Vec<String>,
    /// Connectors queried in the background.
    pub pending: Vec<String>,
    /// Sources that would serve the kinds but were skipped, with the reason (design.md 4.4:
    /// a search never returns an empty list without a reason line).
    #[serde(default)]
    pub skipped: Vec<crate::admin::SkippedSourceDto>,
    /// Kind groups of the query with no working source at all.
    #[serde(default)]
    pub groups_without_source: Vec<String>,
    /// Named seasons of the local results the query names (#12 B: "Indigo League" finds
    /// Pokemon, season 1), or a season the searcher's own title stands for (#12 C);
    /// choosing one opens the item at that season.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seasons: Vec<SeasonHitDto>,
}

/// A season found by its name (#12 B) or by the searcher's own title (#12 C).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SeasonHitDto {
    pub item_id: String,
    pub season: u32,
    /// The season's name in the searcher's title language, else the one that matched.
    pub name: String,
}

/// Payload of a `search.results` event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SearchResultsEventDto {
    pub search_id: String,
    pub connector: String,
    pub items: Vec<CatalogItemDto>,
    pub error: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SignUpDto {
    pub username: String,
    pub display_name: String,
    pub password: String,
    pub email: Option<String>,
    pub invite: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SignInDto {
    pub username: String,
    pub password: String,
    pub totp: Option<String>,
}

// the password, code and invite never print (UX3-26)
impl std::fmt::Debug for SignUpDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignUpDto")
            .field("username", &self.username)
            .field("display_name", &self.display_name)
            .field("password", &"***")
            .field("email", &self.email)
            .field("invite", &self.invite.as_ref().map(|_| "***"))
            .finish()
    }
}

impl std::fmt::Debug for SignInDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignInDto")
            .field("username", &self.username)
            .field("password", &"***")
            .field("totp", &self.totp.as_ref().map(|_| "***"))
            .finish()
    }
}

/// Session token for non-browser clients (browsers get an `HttpOnly` cookie as well).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SessionDto {
    pub token: String,
    pub user: UserDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ErrorDto {
    /// Stable machine-readable code (`not_found`, `forbidden`, `totp_required`, ...).
    pub code: String,
    pub message: String,
    /// Seconds until a throttled caller may try again (`too_many_attempts`); also sent as
    /// the `Retry-After` header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_secs: Option<u64>,
    /// The request field the error is about (`season`, `series.ids`), when the server can
    /// tell; the watched webhook names the offending field of a refused body (R-38).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct AttributionDto {
    pub connector: String,
    pub name: String,
    pub text: String,
    pub url: String,
    pub licence: String,
}

/// Everything the item page shows. Its flags are independent answers to the page (what may
/// be edited, what a source owns), not a state machine.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ItemPageDto {
    pub item: CatalogItemDto,
    /// The viewer's library entry, if the item is in their library.
    pub entry: Option<LibraryEntryDto>,
    /// The effective history (undone events left out), oldest first.
    pub progress: Vec<ProgressEventDto>,
    /// Attribution of the connectors that supplied data for this item.
    pub sources: Vec<AttributionDto>,
    /// "Edit details" is offered (v1-manual): the viewer may change shared items (everybody
    /// on a home instance, admins only on a hosted one). Since 1.1.0 also for an item a
    /// source answers for, see `details_sourced` (#16).
    #[serde(default)]
    pub details_editable: bool,
    /// A source of this instance answers for the item: "Edit details" corrects title and
    /// year only (kept by every refresh), the cover follows the source, and
    /// `DELETE /items/{id}/corrections` gives corrections back to the source (#16).
    #[serde(default)]
    pub details_sourced: bool,
    /// The entry's tags (empty when not in the library).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Progress summary, when the item is in the library.
    #[serde(default)]
    pub summary: Option<ProgressSummaryDto>,
    /// The next step; for an item that is not in the library, what its first log would be
    /// (OT-4: "Mark as watched" next to "Want to watch").
    #[serde(default)]
    pub next_step: Option<NextStepDto>,
    /// How many times the viewer went through the item (OT-7, "Watched 3 times"): finished
    /// events, whole passes over the known episodes of a show, plays of a game; at least 1
    /// for a completed entry.
    #[serde(default)]
    pub times: u32,
    /// RFC 3339: the day of the pass `times` names (the last finish, the last play, the day
    /// the last whole pass or rewatch run of a show was done), not the newest view; absent
    /// when no pass has a day (a completion set by hand).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub times_at: Option<String>,
    /// The episodes seen more than once, with their views (issue #11: "2x" on the row).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub episode_views: Vec<EpisodeViewsDto>,
    /// Release dates of the episodes, for "On release dates" (WP4-7); empty when the item has
    /// none.
    #[serde(default)]
    pub episodes: Vec<EpisodeDateDto>,
    /// The plays behind the `session` events of `progress` (who played, scores, winner,
    /// duration), newest first, at most 50; empty for an item without plays.
    #[serde(default)]
    pub plays: Vec<browse::ItemPlayDto>,
    /// Every play of the item in the viewer's log, counted (the "Plays" tab: plays, time,
    /// win rate); absent for a kind that is not played.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_totals: Option<browse::PlayTotalsDto>,
    /// The viewer may correct data of the shared item (the page total of a book): everybody
    /// on a home instance, admins only on a hosted one.
    #[serde(default)]
    pub can_edit: bool,
    /// The viewer may set or change the page total of this item: `can_edit`, and the kind
    /// holds one (a book, a comic; a manga counts chapters). The page shows "Set page total"
    /// and "Change" only then (review BOOK-5).
    #[serde(default)]
    pub page_total_editable: bool,
    /// The entry takes an edition (a book, issue #20): the page shows the edition line,
    /// "Edition: not set - Choose" without one.
    #[serde(default)]
    pub editions: bool,
    /// The viewer's own "also known as" titles of the item (#12 C), oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own_titles: Vec<OwnTitleDto>,
    /// The languages the viewer watched, read or heard the item in (#22), most views first:
    /// "Watched in German, English".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// The language the next log is filled with (#22): the last view's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_language: Option<String>,
    /// Season names in the viewer's title language, else the original language (#12 B):
    /// `(season, name)`, named seasons only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub season_names: Vec<(u32, String)>,
}

/// When one episode was released (`YYYY-MM-DD`, `None` when the source has no date yet).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct EpisodeDateDto {
    pub season: u32,
    pub episode: u32,
    pub air_date: Option<String>,
    /// The episode's name in the viewer's title language, else in the show's original
    /// language (issue #10); absent: "Episode N".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ListDto {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// `private`, `instance` or `link`.
    pub visibility: String,
    pub item_ids: Vec<String>,
    /// The public page's path; only for the owner of a link-shared list.
    #[serde(default)]
    pub share_path: Option<String>,
}

// ---------------------------------------------------------------- sharing (D-9)

/// A link-shared list as anyone with the link sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SharedListDto {
    pub name: String,
    pub description: Option<String>,
    pub owner_name: String,
    pub items: Vec<CatalogItemDto>,
    #[serde(default)]
    pub numbered: bool,
    /// Per item, whether it is optional (same order as `items`).
    #[serde(default)]
    pub optional: Vec<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ShareLinkDto {
    /// Path of the shared page; sharing again replaces (revokes) the previous link.
    pub path: String,
    pub token: String,
}

/// "This companion is you": a request to link a companion of another user to the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct LinkRequestDto {
    pub id: String,
    pub companion_id: String,
    pub companion_name: String,
    /// Display name of the user who asks.
    pub from_name: String,
}

/// Promotion of a companion to an account: the single-use invite link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct InviteDto {
    pub id: String,
    /// Shown once; only its hash is stored.
    pub token: String,
    /// Sign-up page with the token filled in.
    pub path: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ParticipantDto {
    pub companion_id: String,
    pub name: String,
    /// The participant stands for the caller.
    pub is_me: bool,
    pub score: Option<f64>,
    pub winner: bool,
}

/// A logged session (play, "watched with").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct LoggedSessionDto {
    pub id: String,
    pub item_id: String,
    pub item_title: String,
    pub owner_name: String,
    /// Logged by the caller (otherwise shared with them, read-only).
    pub mine: bool,
    pub started_at: String,
    pub participants: Vec<ParticipantDto>,
    /// What was consumed, in the tagged form of a progress event (issue #19); absent for a
    /// session logged before 1.1.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Object>))]
    pub progress: Option<serde_json::Value>,
    /// The progress event the session was logged with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
    /// For a copy of somebody else's session: the original.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied_from: Option<String>,
    /// An automatic copy that still follows its original (it goes when the original is
    /// undone or deleted).
    #[serde(default)]
    pub automatic: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct PrivacyDto {
    /// Linked participants see the sessions you log.
    pub share_sessions: bool,
}

/// A page total a person sets on an item (`PUT /items/{id}/page-count`): 1 to 100000. It
/// replaces the estimate of the source and survives its refreshes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct PageCountDto {
    pub pages: u32,
}

/// The caller's time zone (`PUT /auth/me/time-zone`, DEC-239): an IANA name such as
/// `Europe/Berlin`; `null` goes back to the instance default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct TimeZoneDto {
    pub time_zone: Option<String>,
}

/// Use a one-time reset link (`POST /auth/reset-password`, addendum-1 3.3).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ResetPasswordDto {
    pub token: String,
    pub password: String,
}

impl std::fmt::Debug for ResetPasswordDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ResetPasswordDto { .. }")
    }
}

/// The caller's language (`PUT /auth/me/locale`); `null` goes back to the automatic choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct LocaleDto {
    pub locale: Option<String>,
}

/// The languages a person can read titles and names in (ISO 639-1, issue #10): the list of
/// `domain::language::CONTENT_LANGUAGES`, for the settings page.
pub const CONTENT_LANGUAGES: &[&str] = &[
    "ar", "bg", "bn", "ca", "cs", "da", "de", "el", "en", "es", "et", "fa", "fi", "fr", "he", "hi",
    "hr", "hu", "id", "it", "ja", "ko", "lt", "lv", "ms", "nl", "no", "pl", "pt", "ro", "ru", "sk",
    "sl", "sr", "sv", "ta", "th", "tr", "uk", "vi", "zh",
];

/// Body of `PUT /auth/me/content-language` (issue #10): an ISO 639-1 code of a language the
/// sources offer; `null` follows the app language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ContentLanguageDto {
    pub content_language: Option<String>,
}

// ---------------------------------------------------------------- sync (D-12)

/// A mutation recorded by an offline client. Mutable fields carry the client's HLC stamp
/// (`{wall_ms:016x}-{counter:08x}-{node:08x}`); the server keeps the newest stamp per field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SyncCommandDto {
    Add {
        item_id: String,
    },
    SetStatus {
        item_id: String,
        status: String,
        hlc: String,
    },
    Rate {
        item_id: String,
        rating: Option<u8>,
        hlc: String,
    },
    SetNotes {
        item_id: String,
        notes: Option<String>,
        hlc: String,
    },
    /// Append-only; idempotent by `op_id`.
    LogProgress {
        item_id: String,
        #[cfg_attr(feature = "openapi", schema(value_type = Object))]
        progress: serde_json::Value,
        occurred_at: Option<String>,
        /// Client stamp for the status the log implies (planned -> in progress, finished ->
        /// completed), from when it was logged offline; without one the server stamps that
        /// status when it applies the log (DEC-434, DEC-455).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hlc: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SyncCommandEnvelope {
    /// Client-generated id (UUID); replaying a command with the same id changes nothing.
    pub op_id: String,
    pub command: SyncCommandDto,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SyncBatchDto {
    pub commands: Vec<SyncCommandEnvelope>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SyncResultDto {
    pub op_id: String,
    pub ok: bool,
    pub error: Option<ErrorDto>,
}

/// A library entry with the stamps a client needs to merge it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SyncEntryDto {
    pub id: String,
    pub item_id: String,
    pub kind: String,
    pub status: String,
    pub status_hlc: String,
    pub rating: Option<u8>,
    pub rating_hlc: String,
    pub notes: Option<String>,
    pub notes_hlc: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SyncChangeDto {
    pub seq: i64,
    pub entity: String,
    pub id: String,
    /// `upsert` or `delete`.
    pub op: String,
    /// Current state for library entries (absent after a delete).
    pub entry: Option<SyncEntryDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SyncChangesDto {
    /// Pass back as `cursor` to continue.
    pub cursor: i64,
    pub changes: Vec<SyncChangeDto>,
    /// More changes are waiting.
    pub more: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dtos_round_trip_as_json() {
        let e = ErrorDto {
            code: "not_found".into(),
            message: "item not found".into(),
            retry_after_secs: None,
            field: None,
        };
        let json = serde_json::to_string(&e).unwrap();
        assert!(
            !json.contains("retry_after_secs"),
            "omitted when unset: {json}"
        );
        let back: ErrorDto = serde_json::from_str(&json).unwrap();
        assert_eq!(back, e);
        let old: ErrorDto = serde_json::from_str(r#"{"code":"x","message":"y"}"#).unwrap();
        assert_eq!(old.retry_after_secs, None);
    }

    /// OT-7: the item page carries how many times the item was watched (read, played);
    /// a page from an older server has none.
    #[test]
    fn the_item_page_times_round_trip_and_default_to_zero() {
        let json = serde_json::json!({
            "item": {
                "id": "i", "kind": "movie", "title": "Harbour", "original_title": null,
                "year": 2021, "description": null, "cover": null, "external_ids": [],
                "attributes": {}, "state": "full", "provenance": {}
            },
            "entry": null, "progress": [], "sources": [], "times": 3
        });
        let page: ItemPageDto = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(page.times, 3);
        let again: ItemPageDto =
            serde_json::from_str(&serde_json::to_string(&page).unwrap()).unwrap();
        assert_eq!(again, page);
        let mut old = json;
        old.as_object_mut().unwrap().remove("times");
        assert_eq!(serde_json::from_value::<ItemPageDto>(old).unwrap().times, 0);
    }

    /// OT-17 (DEC-542): the totals carry the amounts per kind for the time tiles; an
    /// answer of an older server has none.
    #[test]
    fn the_stats_totals_carry_kinds_and_default_to_none() {
        let amounts = serde_json::json!({
            "events": 2, "completions": 1, "finished": 2, "episodes": 0, "pages": 0,
            "plays": 0, "minutes": 170
        });
        let totals = serde_json::json!({
            "group": "all", "entries": 1, "planned": 0, "in_progress": 0, "completed": 1,
            "paused": 0, "dropped": 0, "amounts": amounts
        });
        let json = serde_json::json!({
            "overall": totals, "groups": [],
            "kinds": [{"kind": "movie", "amounts": amounts}]
        });
        let dto: StatsTotalsDto = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(dto.kinds.len(), 1);
        assert_eq!(
            (dto.kinds[0].kind.as_str(), dto.kinds[0].amounts.minutes),
            ("movie", 170)
        );
        // the answer of a server before LB-15 names no undated completions: none
        assert_eq!(dto.undated_completions, 0);
        let mut now = json.clone();
        now["undated_completions"] = 0.into();
        assert_eq!(serde_json::to_value(&dto).unwrap(), now);
        let mut old = json;
        old.as_object_mut().unwrap().remove("kinds");
        let old: StatsTotalsDto = serde_json::from_value(old).unwrap();
        assert_eq!(old.kinds.len(), 0);
    }

    /// UX3-26: input DTOs with a password never print it (a stray `{:?}` in a log line).
    #[test]
    fn password_inputs_hide_the_password_in_debug() {
        let printed = [
            format!(
                "{:?}",
                SignInDto {
                    username: "anna".into(),
                    password: "pw-secret-1".into(),
                    totp: Some("123456".into()),
                }
            ),
            format!(
                "{:?}",
                SignUpDto {
                    username: "anna".into(),
                    display_name: "Anna".into(),
                    password: "pw-secret-1".into(),
                    email: None,
                    invite: Some("inv-secret".into()),
                }
            ),
            format!(
                "{:?}",
                admin::ReauthInputDto {
                    password: "pw-secret-1".into(),
                    totp: Some("123456".into()),
                }
            ),
        ];
        for p in &printed {
            for secret in ["pw-secret-1", "123456", "inv-secret"] {
                assert!(!p.contains(secret), "{p}");
            }
        }
        assert!(printed[0].contains("anna"), "{}", printed[0]);
    }
}

// ---------------------------------------------------------------- notifications (D-17)

/// An event of the notification catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct EventTypeDto {
    /// Stable id, e.g. `release.episode`; subscriptions also accept `release.*` and `*`.
    pub id: String,
    /// `user` or `admin`.
    pub audience: String,
    /// Template arguments.
    pub args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct InboxItemDto {
    pub id: String,
    pub event: String,
    pub title: String,
    pub body: String,
    pub link: Option<String>,
    pub created_at: String,
    /// The day and time of `created_at` in the reader's time zone (DEC-306), for the
    /// inbox grouped by day.
    #[serde(default)]
    pub local_day: String,
    #[serde(default)]
    pub local_time: String,
    pub read: bool,
    /// For a notice of an automatic copy that is still in the reader's log: the copy's
    /// session id, for its Undo (`POST /sessions/{id}/undo-copy`, issue #19).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_copy: Option<String>,
}

/// A notification channel. `config` is tagged by `kind` (`email`, `ntfy`, `gotify`,
/// `discord`, `matrix`, `apprise`, `webhook`, `web_push`); secrets in it are replaced by
/// `********` in answers and kept when sent back unchanged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ChannelDto {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub config: serde_json::Value,
    /// Only in the answer that created a webhook without a secret: the generated signing
    /// secret (Standard Webhooks `whsec_...`). It is not shown again.
    pub secret: Option<String>,
    /// Health from the delivery log (design.md 6.8): the channel's latest delivery.
    #[serde(default)]
    pub health: ChannelHealthDto,
}

/// How a channel is doing, from its latest delivery that was not suppressed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ChannelHealthDto {
    /// `never` (nothing delivered yet), `working` (the latest was sent), `waiting` (the latest
    /// is queued or in a digest), `failing` (the latest failed or is being retried).
    pub state: String,
    /// When: sent for `working`, created for the others; `null` for `never`.
    #[serde(default)]
    pub at: Option<String>,
    /// What the channel answered, as it said it (`failing` only).
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct NewChannelDto {
    pub name: String,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub config: serde_json::Value,
    #[serde(default = "yes")]
    pub enabled: bool,
}

const fn yes() -> bool {
    true
}

fn default_targets() -> serde_json::Value {
    serde_json::json!({ "type": "all" })
}

fn default_mode() -> serde_json::Value {
    serde_json::json!({ "mode": "immediate" })
}

fn utc() -> String {
    "UTC".into()
}

/// A subscription: event pattern + filter + channels + delivery mode + quiet hours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SubscriptionDto {
    /// Omit to create.
    #[serde(default)]
    pub id: Option<String>,
    /// Event id, `group.*` or `*`.
    pub event: String,
    /// `{"kinds": [...], "lists": [...], "items": [...], "companions": [...]}`; empty = any.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub filter: serde_json::Value,
    /// `{"type": "all"}` or `{"type": "only", "ids": [channel ids]}`.
    #[serde(default = "default_targets")]
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub targets: serde_json::Value,
    /// `{"mode": "immediate"}` or `{"mode": "digest", "cron": "0 8 * * *"}`.
    #[serde(default = "default_mode")]
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub mode: serde_json::Value,
    /// `{"start": "22:00:00", "end": "07:00:00"}` in `timezone`.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Object>))]
    pub quiet_hours: Option<serde_json::Value>,
    #[serde(default = "utc")]
    pub timezone: String,
    #[serde(default)]
    pub rate_limit_per_hour: Option<u32>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Instance defaults only: users cannot override it.
    #[serde(default)]
    pub locked: bool,
    /// Set by the server: an admin's instance default.
    #[serde(default)]
    pub instance_default: bool,
}

/// One entry of the delivery log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct DeliveryDto {
    pub id: String,
    pub channel_id: String,
    pub event: String,
    pub title: String,
    /// `queued`, `digest`, `sent`, `failed` or `suppressed`.
    pub state: String,
    pub attempts: u32,
    pub last_error: Option<String>,
    pub due_at: String,
    pub created_at: String,
    /// Day and time of `created_at` in the reader's time zone (DEC-306).
    #[serde(default)]
    pub local_day: String,
    #[serde(default)]
    pub local_time: String,
    pub sent_at: Option<String>,
}

/// Admin override of a notification text (Fluent message id, e.g. `release-episode-title`
/// or `release-episode-email-body`); `text: null` removes the override.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct TemplateOverrideDto {
    pub locale: String,
    pub key: String,
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct WebPushKeyDto {
    /// VAPID public key for `pushManager.subscribe`; `null` when web push is not set up.
    pub public_key: Option<String>,
}

/// Everything the notifications page shows, in one answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct NotificationPageDto {
    pub inbox: Vec<InboxItemDto>,
    pub channels: Vec<ChannelDto>,
    pub subscriptions: Vec<SubscriptionDto>,
    pub events: Vec<EventTypeDto>,
    pub deliveries: Vec<DeliveryDto>,
}

// ---------------------------------------------------------------- integrations (M14)

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct IntegrationDto {
    pub id: String,
    pub name: String,
    pub created_at: String,
    /// Last webhook call.
    pub last_seen_at: Option<String>,
    /// Why the last call was refused, if it was.
    pub last_error: Option<String>,
    /// HTTP status of the last call attributed to this sender (200 or 422; a 401 has no
    /// known token and is attributed to nothing).
    #[serde(default)]
    pub last_status: Option<u16>,
    /// The offending field of the last refused call (`episode_title`, `season`).
    #[serde(default)]
    pub last_error_field: Option<String>,
    /// The body of the last call, secrets redacted, at most 4 KiB.
    #[serde(default)]
    pub last_payload: Option<String>,
    /// What the last accepted call recorded.
    #[serde(default)]
    pub last_item: Option<RecordedItemDto>,
}

/// An item a webhook call recorded or matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct RecordedItemDto {
    pub id: String,
    /// As shown: the title, for episodes with `2x04`.
    pub title: String,
}

/// Answer of "Send a test call from here": the sample was valid; nothing was recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct IntegrationTestDto {
    /// Always `true`: a test call records nothing.
    pub test: bool,
    /// The catalog item the sample's ids point to, if it is already known.
    pub matched: Option<RecordedItemDto>,
    /// The title the sample names, as shown.
    pub title: String,
}

/// A new integration with its token, which is shown only here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct IntegrationCreatedDto {
    pub integration: IntegrationDto,
    /// Send as `Authorization: Bearer <token>`.
    pub token: String,
    /// Absolute URL of the watched webhook.
    pub webhook_url: String,
}

/// What a webhook call recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct WatchedRecordedDto {
    pub item_id: String,
    pub event_id: String,
}
