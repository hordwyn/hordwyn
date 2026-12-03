//! Catalog items: one generic shape for every kind, kind-specific data in `attributes` (D-5.1).

use serde::{Deserialize, Serialize};

use crate::Timestamp;
use crate::ids::ItemId;
use crate::kind::KindId;

/// Link to a record in another system, e.g. `("tmdb", "603")`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ExternalId {
    pub namespace: String,
    pub value: String,
}

impl ExternalId {
    pub fn new(namespace: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            value: value.into(),
        }
    }
}

/// How complete our copy of the provider data is (D-6 stale-while-revalidate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityState {
    Stub,
    Partial,
    Full,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogItem {
    pub id: ItemId,
    pub kind: KindId,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<i32>,
    pub description: Option<String>,
    /// Id of the cover asset (assets crate), once the image has been registered.
    pub cover_asset: Option<String>,
    /// Provider URL of the cover, used until (or instead of) a stored asset (D-7 redirect).
    pub cover_url: Option<String>,
    pub external_ids: Vec<ExternalId>,
    /// Kind-specific data, validated against the kind's attributes schema on write.
    pub attributes: serde_json::Value,
    /// Which connector supplied each field (`title`, `attributes.genres`, ...), D-6.7.
    pub provenance: std::collections::BTreeMap<String, String>,
    pub state: EntityState,
    pub fetched_at: Option<Timestamp>,
    pub fresh_until: Option<Timestamp>,
    /// How well known the item is at its source (TMDB: the number of ratings, `vote_count`),
    /// when a source says so. Only a tie-break of the search order among titles the title
    /// rules do not tell apart; values of different sources are not comparable (DEC-611).
    #[serde(default)]
    pub popularity: Option<f64>,
}

/// One episode of a show (WP4-7): number, air date, runtime and its names per language
/// (issue #10, DEC-887); no overviews.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEpisode {
    pub season: u32,
    pub number: u32,
    pub air_date: Option<chrono::NaiveDate>,
    pub runtime_minutes: Option<u32>,
    /// The episode's name per language it was asked in (ISO 639-1: `en`, `de`, `ru`); an
    /// empty name: the source had none in that language.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub titles: std::collections::BTreeMap<String, String>,
}

impl CatalogEpisode {
    /// The episode without names.
    #[must_use]
    pub fn new(
        season: u32,
        number: u32,
        air_date: Option<chrono::NaiveDate>,
        runtime_minutes: Option<u32>,
    ) -> Self {
        Self {
            season,
            number,
            air_date,
            runtime_minutes,
            titles: std::collections::BTreeMap::new(),
        }
    }

    /// The name to show: the first language of `languages` with a name (the viewer's, then
    /// the show's original language), else `None` ("Episode N").
    #[must_use]
    pub fn title_in(&self, languages: &[&str]) -> Option<&str> {
        languages.iter().find_map(|l| {
            self.titles
                .get(*l)
                .map(|t| t.trim())
                .filter(|t| !t.is_empty())
        })
    }
}

/// What was fetched for one season, keyed by the season data it was fetched for (the
/// refresh skips a season whose `episode_count` and `air_date` are unchanged).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodeSeason {
    pub season: u32,
    /// The connector the episodes came from.
    pub connector: String,
    pub episode_count: u32,
    pub air_date: Option<chrono::NaiveDate>,
    pub fetched_at: Timestamp,
    /// In episode order.
    pub episodes: Vec<CatalogEpisode>,
    /// When the names of each language were fetched for this season (the oldest of its
    /// episodes): a copy older than five months is fetched again (TMDB allows six, DEC-887).
    #[serde(default)]
    pub titles_fetched: std::collections::BTreeMap<String, Timestamp>,
}

impl CatalogItem {
    /// The title is gone with the rest of the source's data (catalog retention, UX4-9): show a
    /// neutral placeholder instead; the item is fetched again once its source can answer.
    #[must_use]
    pub fn title_unavailable(&self) -> bool {
        self.title.is_empty()
    }

    /// True if the item should be refreshed in the background at `now`.
    #[must_use]
    pub fn needs_refresh(&self, now: Timestamp) -> bool {
        match self.state {
            // a failed refresh sets `fresh_until` to its retry time; until then, do not retry
            // (otherwise every page view queues a refresh that fails again, DEC-114)
            EntityState::Stub | EntityState::Partial | EntityState::Full => {
                self.fresh_until.is_none_or(|t| t <= now)
            }
            EntityState::Failed => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone, Utc};

    fn item(state: EntityState, fresh_until: Option<Timestamp>) -> CatalogItem {
        CatalogItem {
            id: crate::ids::ItemId(uuid::Uuid::nil()),
            kind: crate::kind::KindId::new("movie").unwrap(),
            title: "x".into(),
            original_title: None,
            year: None,
            description: None,
            cover_asset: None,
            cover_url: None,
            external_ids: vec![],
            attributes: serde_json::Value::Null,
            provenance: std::collections::BTreeMap::new(),
            state,
            fetched_at: None,
            fresh_until,
            popularity: None,
        }
    }

    #[test]
    fn refresh_waits_for_the_retry_time_after_a_failure() {
        let now = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let later = Some(now + Duration::hours(1));
        assert!(item(EntityState::Partial, None).needs_refresh(now));
        assert!(
            !item(EntityState::Partial, later).needs_refresh(now),
            "retry pending"
        );
        assert!(item(EntityState::Partial, later).needs_refresh(now + Duration::hours(2)));
        assert!(item(EntityState::Stub, None).needs_refresh(now));
        assert!(!item(EntityState::Full, later).needs_refresh(now));
        assert!(!item(EntityState::Failed, None).needs_refresh(now));
    }
}
