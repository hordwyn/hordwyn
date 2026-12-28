//! Episodes of episodic items (WP4-7): which seasons a refresh asks a connector for, storing
//! what it answered, and the background job that does it. Kept per episode: the number, the
//! air date, the runtime and the name per language (issue #10, DEC-887); no overviews.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use domain::Timestamp;
use domain::catalog::{CatalogEpisode, EpisodeSeason};
use domain::ids::ItemId;
use domain::kind::ProgressModel;

use crate::ports::{Lane, NewJob};
use crate::{App, AppResult};

/// Job that fetches the episodes of one item, queued on the background lane by the detail
/// refresh and by [`App::episode_names_due`]'s sweep.
pub const EPISODES_JOB: &str = "catalog.episodes";

/// A stored copy of a season (dates or names) older than this is fetched again: TMDB allows
/// six months of caching (DEC-887, design Q2).
pub const EPISODES_MAX_AGE_DAYS: i64 = 150;

/// The first pause of the episode-name sweep for a show whose fetch left a season due.
pub const SWEEP_PAUSE_HOURS: i64 = 6;
/// The longest pause (30 days): a show that cannot be fetched is asked about once a month.
pub const SWEEP_PAUSE_MAX_HOURS: i64 = 720;

/// How long the episode-name sweep leaves a show alone after picking it, by the picks in a
/// row that did not settle it (R3-02 part 2): 6 hours, doubling, at most 30 days; none for a
/// show without misses.
#[must_use]
pub fn sweep_pause_hours(misses: u32) -> i64 {
    if misses == 0 {
        return 0;
    }
    (SWEEP_PAUSE_HOURS << (misses.min(8) - 1)).min(SWEEP_PAUSE_MAX_HOURS)
}

/// One regular season as the item's `seasons` attribute describes it; a fetch is keyed by it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeasonKey {
    pub number: u32,
    pub episode_count: u32,
    pub air_date: Option<NaiveDate>,
}

/// What a connector answered for one season.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeasonFetch {
    pub key: SeasonKey,
    pub connector: String,
    pub episodes: Vec<CatalogEpisode>,
    /// The languages the names were asked in: an episode without a name in one of them is
    /// stored with an empty one (asked, none), the names of other languages stay as stored.
    pub languages: Vec<String>,
    /// The languages in use when the fetch was made (`None`: not known): names of a language
    /// that is neither asked nor in use are dropped, so their old time does not keep the
    /// season due for ever (R3-02).
    pub wanted: Option<Vec<String>>,
    /// The season's name per asked language (#12 B); a language asked without a name is
    /// stored empty, names of the other languages in use stay.
    pub names: BTreeMap<String, String>,
}

/// The regular seasons (specials, season 0, left out) of an item's attributes, in order.
#[must_use]
pub fn season_keys(attributes: &serde_json::Value) -> Vec<SeasonKey> {
    let u32_of = |v: &serde_json::Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
    let mut keys: Vec<SeasonKey> = attributes
        .get("seasons")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some(SeasonKey {
                number: u32_of(s.get("number")?)?,
                episode_count: s.get("episode_count").and_then(u32_of).unwrap_or(0),
                air_date: s
                    .get("air_date")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()),
            })
        })
        .filter(|k| k.number > 0)
        .collect();
    keys.sort_by_key(|k| k.number);
    keys.dedup_by_key(|k| k.number);
    keys
}

/// Must the season be asked for again? Yes when nothing is stored for it, when its episode
/// count or air date changed since, when fewer episodes are stored than it has, when one of
/// them has no air date or airs today or later (dates still to come or to be corrected), when
/// an episode has no name in one of `languages` (never asked in it), or when the stored copy
/// or a language's names are older than [`EPISODES_MAX_AGE_DAYS`] (DEC-887).
#[must_use]
pub fn season_needs_fetch(
    key: &SeasonKey,
    stored: Option<&EpisodeSeason>,
    now: Timestamp,
    languages: &[String],
) -> bool {
    let Some(s) = stored else {
        return true;
    };
    let today = now.date_naive();
    let old = now - chrono::Duration::days(EPISODES_MAX_AGE_DAYS);
    s.episode_count != key.episode_count
        || s.air_date != key.air_date
        || s.episodes.len() < key.episode_count as usize
        || s.episodes.is_empty()
        || s.episodes
            .iter()
            .any(|e| e.air_date.is_none_or(|d| d >= today))
        || s.fetched_at < old
        || s.titles_fetched.values().any(|at| *at < old)
        || s.episodes
            .iter()
            .any(|e| languages.iter().any(|l| !e.titles.contains_key(l)))
        // the season's name in a language in use was never asked (before 1.2.0, #12 B)
        || languages.iter().any(|l| !s.names.contains_key(l))
}

/// Episodes as stored: regular numbers only, one per number, in order; names trimmed, the
/// ones a source makes up ("Episode 5") empty.
fn normalised(season: u32, episodes: &[CatalogEpisode]) -> Vec<CatalogEpisode> {
    let mut eps: Vec<CatalogEpisode> = episodes
        .iter()
        .filter(|e| e.number > 0)
        .map(|e| CatalogEpisode {
            season,
            runtime_minutes: e.runtime_minutes.filter(|r| *r > 0),
            titles: e
                .titles
                .iter()
                .map(|(l, t)| {
                    let t = t.trim();
                    let t = if domain::language::placeholder_episode_name(t, e.number) {
                        ""
                    } else {
                        t
                    };
                    (l.clone(), t.to_string())
                })
                .collect(),
            ..e.clone()
        })
        .collect();
    eps.sort_by_key(|e| e.number);
    eps.dedup_by_key(|e| e.number);
    eps
}

/// The show's original language (its `original_language` attribute, when offered): the
/// fallback of a name missing in the viewer's language (DEC-887). A podcast names its
/// language as `language` (the feed's own, #37).
#[must_use]
pub fn original_language(item: &domain::catalog::CatalogItem) -> Option<&'static str> {
    ["original_language", "language"].iter().find_map(|k| {
        item.attributes
            .get(*k)
            .and_then(serde_json::Value::as_str)
            .and_then(domain::language::content_language)
    })
}

/// The languages an item's episode names are asked in: the original language first, then
/// `languages` (the members' title languages), each once.
#[must_use]
pub fn episode_languages(item: &domain::catalog::CatalogItem, languages: &[String]) -> Vec<String> {
    let mut out: Vec<String> = original_language(item)
        .map(str::to_string)
        .into_iter()
        .collect();
    for l in languages {
        if !out.contains(l) {
            out.push(l.clone());
        }
    }
    out
}

/// What a page shows of a season's episodes: dates, runtimes and the names that are not
/// empty.
fn visible(episodes: &[CatalogEpisode]) -> Vec<CatalogEpisode> {
    episodes
        .iter()
        .map(|e| CatalogEpisode {
            titles: e
                .titles
                .iter()
                .filter(|(_, t)| !t.is_empty())
                .map(|(l, t)| (l.clone(), t.clone()))
                .collect(),
            ..e.clone()
        })
        .collect()
}

/// The season as it is stored after `fetch`: the answer's episodes with a name (maybe empty)
/// in every asked language, and the names of the other languages in use kept from `before`.
fn merged(fetch: &SeasonFetch, before: Option<&EpisodeSeason>, now: Timestamp) -> EpisodeSeason {
    let asked: BTreeSet<&String> = fetch.languages.iter().collect();
    let kept = |l: &String| fetch.wanted.as_ref().is_none_or(|w| w.contains(l));
    let mut episodes = normalised(fetch.key.number, &fetch.episodes);
    let mut titles_fetched: BTreeMap<String, Timestamp> = BTreeMap::new();
    for l in &asked {
        titles_fetched.insert((*l).clone(), now);
    }
    for e in &mut episodes {
        e.titles.retain(|l, _| asked.contains(l));
        for l in &asked {
            e.titles.entry((*l).clone()).or_default();
        }
        let Some(old) = before.and_then(|b| b.episodes.iter().find(|o| o.number == e.number))
        else {
            continue;
        };
        for (l, t) in &old.titles {
            if !asked.contains(l) && kept(l) {
                e.titles.insert(l.clone(), t.clone());
            }
        }
    }
    if let Some(b) = before {
        for (l, at) in &b.titles_fetched {
            if !asked.contains(l) && kept(l) && episodes.iter().any(|e| e.titles.contains_key(l)) {
                titles_fetched.insert(l.clone(), *at);
            }
        }
    }
    // the season's names: every asked language (empty: none, or only "Season N"), the other
    // languages in use kept (#12 B)
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for l in &asked {
        let name = fetch
            .names
            .get(*l)
            .map(|n| n.trim())
            .filter(|n| !domain::language::placeholder_season_name(n, fetch.key.number))
            .unwrap_or_default();
        names.insert((*l).clone(), name.to_string());
    }
    if let Some(b) = before {
        for (l, n) in &b.names {
            if !asked.contains(l) && kept(l) {
                names.insert(l.clone(), n.clone());
            }
        }
    }
    EpisodeSeason {
        season: fetch.key.number,
        connector: fetch.connector.clone(),
        episode_count: fetch.key.episode_count,
        air_date: fetch.key.air_date,
        fetched_at: now,
        episodes,
        titles_fetched,
        names,
    }
}

impl App {
    /// The languages names are fetched in: every member's title language (their choice, else
    /// their app language, else `instance`, the instance language), sorted (DEC-887).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn title_languages(&self, instance: Option<&str>) -> AppResult<Vec<String>> {
        let set: BTreeSet<String> = self
            .repos
            .users
            .list()
            .await?
            .iter()
            .filter_map(|u| u.title_language(instance))
            .chain(instance.and_then(domain::language::content_language))
            .map(str::to_string)
            .collect();
        Ok(set.into_iter().collect())
    }

    /// The regular seasons of an episodic item that a refresh should ask for
    /// ([`season_needs_fetch`], names in `languages`); empty for other kinds.
    ///
    /// # Errors
    /// Unknown item or storage errors.
    pub async fn seasons_to_fetch(
        &self,
        id: ItemId,
        languages: &[String],
    ) -> AppResult<Vec<SeasonKey>> {
        let item = self.catalog_item(id).await?;
        let episodic = self
            .kinds
            .get(&item.kind)
            .is_some_and(|k| k.progress_model == ProgressModel::Episodic);
        if !episodic {
            return Ok(Vec::new());
        }
        let stored = self.repos.catalog.episode_seasons(id).await?;
        let now = self.now();
        let languages = episode_languages(&item, languages);
        Ok(season_keys(&item.attributes)
            .into_iter()
            .filter(|k| {
                season_needs_fetch(
                    k,
                    stored.iter().find(|s| s.season == k.number),
                    now,
                    &languages,
                )
            })
            .collect())
    }

    /// Store what connectors answered for these seasons (each replaces what was stored for
    /// its season, names of languages not asked stay) and publish `entity.updated` once when
    /// any episode changed. Returns the number of seasons whose episodes changed.
    ///
    /// # Errors
    /// Unknown item or storage errors.
    pub async fn store_episodes(&self, id: ItemId, fetched: &[SeasonFetch]) -> AppResult<usize> {
        self.catalog_item(id).await?;
        let stored = self.repos.catalog.episode_seasons(id).await?;
        let now = self.now();
        let mut changed = 0;
        let seasons: Vec<EpisodeSeason> = fetched
            .iter()
            .map(|f| {
                let before = stored.iter().find(|s| s.season == f.key.number);
                let season = merged(f, before, now);
                // an empty name (asked, none) changes nothing anybody sees: no event for it
                if before.is_none_or(|b| visible(&b.episodes) != visible(&season.episodes)) {
                    changed += 1;
                }
                season
            })
            .collect();
        if seasons.is_empty() {
            return Ok(0);
        }
        self.repos.catalog.put_episode_seasons(id, &seasons).await?;
        if changed > 0 {
            self.publish_item(id).await;
        }
        Ok(changed)
    }

    /// Store podcast episodes from a feed (#37, review F-2): each keeps the number it was
    /// given, a new number is added, a known one gets the answer's date, runtime and names
    /// (names of other languages stay). Nothing stored is removed: a feed that drops old
    /// episodes does not take them from anybody's history. Returns how many episodes were
    /// new or changed.
    ///
    /// # Errors
    /// Unknown item or storage errors.
    pub async fn merge_podcast_episodes(
        &self,
        id: ItemId,
        connector: &str,
        episodes: &[CatalogEpisode],
    ) -> AppResult<usize> {
        self.catalog_item(id).await?;
        let stored = self.repos.catalog.episode_seasons(id).await?;
        let now = self.now();
        let mut by_season: BTreeMap<u32, Vec<&CatalogEpisode>> = BTreeMap::new();
        for e in episodes.iter().filter(|e| e.season > 0 && e.number > 0) {
            by_season.entry(e.season).or_default().push(e);
        }
        let mut changed = 0;
        let mut seasons = Vec::new();
        for (season, incoming) in by_season {
            let before = stored.iter().find(|s| s.season == season);
            let mut eps: BTreeMap<u32, CatalogEpisode> = before
                .map(|s| s.episodes.iter().map(|e| (e.number, e.clone())).collect())
                .unwrap_or_default();
            let mut languages = BTreeSet::new();
            for e in incoming {
                let mut next = eps
                    .get(&e.number)
                    .cloned()
                    .unwrap_or_else(|| CatalogEpisode::new(season, e.number, None, None));
                next.air_date = e.air_date.or(next.air_date);
                next.runtime_minutes = e
                    .runtime_minutes
                    .filter(|r| *r > 0)
                    .or(next.runtime_minutes);
                for (l, t) in &e.titles {
                    languages.insert(l.clone());
                    next.titles.insert(l.clone(), t.trim().to_string());
                }
                if eps.get(&e.number) != Some(&next) {
                    changed += 1;
                }
                eps.insert(e.number, next);
            }
            let mut titles_fetched = before.map(|s| s.titles_fetched.clone()).unwrap_or_default();
            for l in languages {
                titles_fetched.insert(l, now);
            }
            let episodes: Vec<CatalogEpisode> = eps.into_values().collect();
            seasons.push(EpisodeSeason {
                season,
                connector: connector.to_string(),
                episode_count: u32::try_from(episodes.len()).unwrap_or(u32::MAX),
                air_date: episodes.iter().filter_map(|e| e.air_date).min(),
                fetched_at: now,
                episodes,
                titles_fetched,
                names: before.map(|s| s.names.clone()).unwrap_or_default(),
            });
        }
        if seasons.is_empty() {
            return Ok(0);
        }
        self.repos.catalog.put_episode_seasons(id, &seasons).await?;
        if changed > 0 {
            self.publish_item(id).await;
        }
        Ok(changed)
    }

    /// Every stored episode of an item, by season and number.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn catalog_episodes(&self, id: ItemId) -> AppResult<Vec<CatalogEpisode>> {
        Ok(self
            .repos
            .catalog
            .episode_seasons(id)
            .await?
            .into_iter()
            .flat_map(|s| s.episodes)
            .collect())
    }

    /// Queue [`EPISODES_JOB`] for the item on the background lane (deduplicated per item)
    /// when a season needs asking for (names in `languages`). Returns whether a job was
    /// queued.
    ///
    /// # Errors
    /// Unknown item or storage errors. A failing queue is logged and not an error.
    pub async fn queue_episode_refresh(&self, id: ItemId, languages: &[String]) -> AppResult<bool> {
        if self.seasons_to_fetch(id, languages).await?.is_empty() {
            return Ok(false);
        }
        let queued = self
            .jobs
            .enqueue(NewJob {
                lane: Lane::BackgroundRefresh,
                kind: EPISODES_JOB.into(),
                payload: serde_json::json!({ "item_id": id }),
                dedupe_key: Some(format!("{EPISODES_JOB}:{id}")),
                priority: 0,
                run_at: None,
            })
            .await;
        Ok(queued.is_ok())
    }

    /// The sweep of episode names (DEC-887): for at most `limit` library shows whose names in
    /// `languages` are missing or older than [`EPISODES_MAX_AGE_DAYS`], the longest unfetched
    /// first, queue [`EPISODES_JOB`]. Returns the items queued.
    ///
    /// A show the sweep picked and whose fetch then left a season due (its source is off,
    /// lost its key, dropped the show, or a stored season is gone from the item) waits
    /// [`sweep_pause_hours`] before it is picked again, longer each time (R3-02 part 2), so
    /// such shows cannot fill the batch for ever. Safe to run twice (#32): a second run does
    /// not pick the shows the first one picked, and the queue holds one job per show.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn episode_names_due(
        &self,
        languages: &[String],
        limit: u32,
    ) -> AppResult<Vec<ItemId>> {
        let now = self.now();
        let before = now - chrono::Duration::days(EPISODES_MAX_AGE_DAYS);
        let mut queued = Vec::new();
        for id in self
            .repos
            .catalog
            .episode_names_due(languages, before, now, limit)
            .await?
        {
            if self.queue_episode_refresh(id, languages).await? {
                queued.push(id);
            }
        }
        Ok(queued)
    }

    /// A fetch of the show's episodes left nothing due: the sweep's misses are cleared.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn episodes_settled(&self, id: ItemId) -> AppResult<()> {
        Ok(self.repos.catalog.episodes_settled(id).await?)
    }

    /// The names to show of these episodes `(item, season, number)` for `viewer`: in their
    /// title language, else in the show's original language; episodes without either are
    /// left out ("Episode N", DEC-887).
    ///
    /// # Errors
    /// Unknown user or storage errors.
    pub async fn episode_names(
        &self,
        viewer: domain::ids::UserId,
        instance: Option<&str>,
        keys: &[(ItemId, u32, u32)],
    ) -> AppResult<std::collections::HashMap<(ItemId, u32, u32), String>> {
        if keys.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let language = self.user(viewer).await?.title_language(instance);
        let mut found: std::collections::HashMap<(ItemId, u32, u32), (u8, String)> =
            std::collections::HashMap::new();
        for r in self.repos.catalog.episode_titles(keys).await? {
            let original = r
                .original_language
                .as_deref()
                .and_then(domain::language::content_language);
            let rank = if Some(r.language.as_str()) == language {
                0
            } else if Some(r.language.as_str()) == original {
                1
            } else {
                continue;
            };
            let key = (r.item, r.season, r.number);
            if found.get(&key).is_none_or(|(have, _)| rank < *have) {
                found.insert(key, (rank, r.title));
            }
        }
        Ok(found.into_iter().map(|(k, (_, t))| (k, t)).collect())
    }

    /// The viewer's title language and the show's original language, in that order: the
    /// languages an episode name of `item` is looked up in.
    ///
    /// # Errors
    /// Unknown user.
    pub async fn name_languages(
        &self,
        viewer: domain::ids::UserId,
        instance: Option<&str>,
        item: &domain::catalog::CatalogItem,
    ) -> AppResult<Vec<&'static str>> {
        let mine = self.user(viewer).await?.title_language(instance);
        Ok(mine.into_iter().chain(original_language(item)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn at(y: i32, m: u32, d: u32) -> Timestamp {
        chrono::Utc.with_ymd_and_hms(y, m, d, 12, 0, 0).unwrap()
    }

    fn stored(count: u32, air: Option<NaiveDate>, eps: &[Option<NaiveDate>]) -> EpisodeSeason {
        EpisodeSeason {
            season: 1,
            connector: "tmdb".into(),
            episode_count: count,
            air_date: air,
            fetched_at: at(2025, 12, 1),
            episodes: eps
                .iter()
                .zip(1..)
                .map(|(d, n)| CatalogEpisode::new(1, n, *d, None))
                .collect(),
            titles_fetched: BTreeMap::new(),
            names: BTreeMap::new(),
        }
    }

    fn named(mut s: EpisodeSeason, language: &str, fetched: Timestamp) -> EpisodeSeason {
        for e in &mut s.episodes {
            e.titles
                .insert(language.into(), format!("Name {} {language}", e.number));
        }
        s.titles_fetched.insert(language.into(), fetched);
        s.names.entry(language.into()).or_default();
        s
    }

    #[test]
    fn a_season_is_asked_for_only_when_something_can_have_changed() {
        let now = at(2026, 1, 10);
        let air = Some(day(2025, 1, 1));
        let key = SeasonKey {
            number: 1,
            episode_count: 2,
            air_date: air,
        };
        let aired = [Some(day(2025, 1, 1)), Some(day(2025, 1, 8))];
        let check = |s: Option<&EpisodeSeason>| season_needs_fetch(&key, s, now, &[]);
        assert!(check(None));
        assert!(!check(Some(&stored(2, air, &aired))));
        assert!(check(Some(&stored(3, air, &aired))));
        assert!(check(Some(&stored(2, None, &aired))));
        assert!(check(Some(&stored(2, air, &aired[..1]))));
        assert!(check(Some(&stored(2, air, &[aired[0], None]))));
        assert!(check(Some(&stored(
            2,
            air,
            &[aired[0], Some(now.date_naive())]
        ))));
        // a source without episode counts (TheTVDB): unchanged once every episode aired
        let open = SeasonKey {
            episode_count: 0,
            ..key
        };
        assert!(!season_needs_fetch(
            &open,
            Some(&stored(0, air, &aired)),
            now,
            &[]
        ));
        assert!(season_needs_fetch(
            &open,
            Some(&stored(0, air, &[])),
            now,
            &[]
        ));
    }

    /// #12 B: a season stored before 1.2.0 has no name rows; it is asked once more for them.
    #[test]
    fn a_season_without_its_name_in_a_language_in_use_is_asked_again() {
        let now = at(2026, 1, 10);
        let air = Some(day(2025, 1, 1));
        let key = SeasonKey {
            number: 1,
            episode_count: 2,
            air_date: air,
        };
        let aired = [Some(day(2025, 1, 1)), Some(day(2025, 1, 8))];
        let mut en = named(stored(2, air, &aired), "en", at(2025, 12, 1));
        assert!(!season_needs_fetch(
            &key,
            Some(&en),
            now,
            &["en".to_string()]
        ));
        en.names.clear();
        assert!(season_needs_fetch(
            &key,
            Some(&en),
            now,
            &["en".to_string()]
        ));
    }

    #[test]
    fn a_season_is_asked_again_for_a_language_in_use_and_when_its_copy_is_old() {
        let now = at(2026, 1, 10);
        let air = Some(day(2025, 1, 1));
        let key = SeasonKey {
            number: 1,
            episode_count: 2,
            air_date: air,
        };
        let aired = [Some(day(2025, 1, 1)), Some(day(2025, 1, 8))];
        let langs = |l: &[&str]| l.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
        let en = named(stored(2, air, &aired), "en", at(2025, 12, 1));
        assert!(!season_needs_fetch(&key, Some(&en), now, &langs(&["en"])));
        // a member reads German now: the season was never asked in it
        assert!(season_needs_fetch(
            &key,
            Some(&en),
            now,
            &langs(&["en", "de"])
        ));
        // an empty name is an answer (the source has none): not asked again for it
        let mut none = named(en.clone(), "de", at(2025, 12, 1));
        for e in &mut none.episodes {
            e.titles.insert("de".into(), String::new());
        }
        assert!(!season_needs_fetch(
            &key,
            Some(&none),
            now,
            &langs(&["en", "de"])
        ));
        // names older than five months, or the season's own copy
        let old = named(stored(2, air, &aired), "en", at(2025, 8, 1));
        assert!(season_needs_fetch(&key, Some(&old), now, &langs(&["en"])));
        let mut dated = en.clone();
        dated.fetched_at = at(2025, 8, 1);
        assert!(season_needs_fetch(&key, Some(&dated), now, &langs(&["en"])));
        // within five months: not yet
        let recent = named(stored(2, air, &aired), "en", at(2025, 8, 15));
        assert!(!season_needs_fetch(
            &key,
            Some(&recent),
            now,
            &langs(&["en"])
        ));
    }

    #[test]
    fn a_fetch_keeps_the_names_of_languages_it_did_not_ask() {
        let now = at(2026, 1, 10);
        let air = Some(day(2025, 1, 1));
        let before = named(
            named(stored(2, air, &[air, air]), "de", at(2025, 11, 1)),
            "ru",
            at(2025, 10, 1),
        );
        let mut first = CatalogEpisode::new(1, 1, air, None);
        first.titles.insert("en".into(), "  The Battle  ".into());
        first.titles.insert("fr".into(), "Not asked".into());
        let mut second = CatalogEpisode::new(1, 2, air, None);
        second.titles.insert("en".into(), "Episode 2".into());
        let fetch = SeasonFetch {
            key: SeasonKey {
                number: 1,
                episode_count: 2,
                air_date: air,
            },
            connector: "tmdb".into(),
            episodes: vec![second, first],
            languages: vec!["en".into(), "de".into()],
            wanted: None,
            names: std::collections::BTreeMap::new(),
        };
        let season = merged(&fetch, Some(&before), now);
        let names = |n: usize| season.episodes[n].titles.clone();
        assert_eq!(
            names(0),
            BTreeMap::from([
                ("de".to_string(), String::new()),
                ("en".to_string(), "The Battle".to_string()),
                ("ru".to_string(), "Name 1 ru".to_string()),
            ])
        );
        // a made-up name is no name
        assert_eq!(names(1)["en"], "");
        assert_eq!(
            season.titles_fetched,
            BTreeMap::from([
                ("de".to_string(), now),
                ("en".to_string(), now),
                ("ru".to_string(), at(2025, 10, 1)),
            ])
        );
        assert_eq!(
            season.episodes[0].title_in(&["de", "en"]),
            Some("The Battle")
        );
        assert_eq!(season.episodes[1].title_in(&["de", "en"]), None);
    }

    /// R3-02: names of a language nobody reads any more go at the next fetch, so the season
    /// is not due again for ever by their old time.
    #[test]
    fn a_language_out_of_use_does_not_keep_a_season_due() {
        let now = at(2026, 6, 1);
        let air = Some(day(2025, 1, 1));
        let key = SeasonKey {
            number: 1,
            episode_count: 2,
            air_date: air,
        };
        let before = named(
            named(
                named(stored(2, air, &[air, air]), "en", at(2026, 5, 1)),
                "de",
                at(2026, 5, 1),
            ),
            "ru",
            at(2025, 10, 1),
        );
        let in_use = vec!["de".to_string(), "en".to_string()];
        assert!(season_needs_fetch(&key, Some(&before), now, &in_use));
        let mut eps: Vec<CatalogEpisode> = (1..=2)
            .map(|n| CatalogEpisode::new(1, n, air, None))
            .collect();
        for e in &mut eps {
            e.titles.insert("en".into(), format!("Name {}", e.number));
            e.titles.insert("de".into(), format!("Name {}", e.number));
        }
        let fetch = SeasonFetch {
            key: key.clone(),
            connector: "tmdb".into(),
            episodes: eps,
            languages: in_use.clone(),
            wanted: Some(in_use.clone()),
            names: std::collections::BTreeMap::new(),
        };
        let season = merged(&fetch, Some(&before), now);
        assert!(!season.titles_fetched.contains_key("ru"));
        assert!(!season_needs_fetch(&key, Some(&season), now, &in_use));
    }
}
