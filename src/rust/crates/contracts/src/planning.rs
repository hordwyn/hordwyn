//! Lists with an order, Coming up, the calendar feed and For you (package H: #29, #30, #39).

use serde::{Deserialize, Serialize};

#[cfg(feature = "openapi")]
use utoipa::ToSchema;

use crate::CatalogItemDto;

/// The reader's way through a numbered list: "You: 3 of 7 done, next: ...".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ListProgressDto {
    pub done: u32,
    /// The items that count (optional ones do not).
    pub total: u32,
    pub next: Option<CatalogItemDto>,
}

/// How a saved copy stands against its original (compared when read).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct OriginCompareDto {
    pub original_id: String,
    pub original_name: String,
    /// Items the original has and the copy does not.
    pub added: Vec<CatalogItemDto>,
    /// Items of the copy the original no longer has.
    pub removed: Vec<CatalogItemDto>,
}

/// A row of an imported list file that matched no item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct UnresolvedRowDto {
    pub kind: String,
    pub title: String,
    pub year: Option<i32>,
    pub ids: Vec<String>,
}

/// Body of `POST /lists/{id}/library` (and of a link-shared list): the ticked items of the
/// checklist. Absent or `null`: every item.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct AddListDto {
    pub item_ids: Option<Vec<String>>,
}

/// Body of `PUT /lists/{id}/items/{item_id}/optional`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct OptionalDto {
    pub optional: bool,
}

/// Body of `POST /lists/{id}/take`: the ticked differences from the original.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
#[serde(default)]
pub struct TakeDto {
    pub add: Vec<String>,
    pub remove: Vec<String>,
}

/// The answer of `POST /lists/{id}/take`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct TakenDto {
    pub added: u32,
    pub removed: u32,
}

/// One row of Coming up: an item's release on a day (episodes of one show on one day are
/// one row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct UpcomingRowDto {
    /// `YYYY-MM-DD`, as the source gives it (a day, no time).
    pub date: String,
    /// In the reader's title language.
    pub item: CatalogItemDto,
    /// `episode`, `season` or `release`.
    pub what: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    /// The last episode of the day when `count` is above 1.
    pub last_episode: Option<u32>,
    pub count: u32,
    pub episode_name: Option<String>,
}

/// `GET /upcoming`: the next 90 days (or `days`), and whether the person has a calendar
/// feed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct UpcomingDto {
    pub rows: Vec<UpcomingRowDto>,
    /// The reader's today, `YYYY-MM-DD`.
    pub today: String,
    /// When the person's feed address was made; absent: no feed.
    pub feed_since: Option<String>,
    /// "New episode" reaches the person's inbox (on unless they turned it off).
    #[serde(default)]
    pub episode_notices: bool,
}

/// Body and answer of `PUT /upcoming/episode-notices`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct EpisodeNoticesDto {
    pub on: bool,
}

/// The answer of `POST /calendar-feed`: the secret address, shown once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct CalendarFeedDto {
    pub url: String,
}

/// "Next in order": the next part of a numbered list the person started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct NextInOrderDto {
    pub list_id: String,
    pub list_name: String,
    pub item: CatalogItemDto,
}

/// "Because you rated Heat 9/10".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SuggestionDto {
    pub item: CatalogItemDto,
    pub seed_id: String,
    pub seed_title: String,
    /// The seed's rating on the 1..10 scale.
    pub seed_rating: u8,
}

/// `GET /for-you`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ForYouDto {
    pub next_in_order: Vec<NextInOrderDto>,
    pub because: Vec<SuggestionDto>,
    /// "Not interested", most recent first (undo on the page).
    pub dismissed: Vec<CatalogItemDto>,
}

/// A row of the "For you" block on Home: a next part or a suggestion, with its reason.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ForYouRowDto {
    pub item: CatalogItemDto,
    /// `next_in_order` or `because`.
    pub reason: String,
    /// The list name (`next_in_order`) or the rated title (`because`).
    pub from: String,
    /// The seed's rating on the 1..10 scale (`because`).
    pub rating: Option<u8>,
}
