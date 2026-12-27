//! `TheTVDB` (shows), API v4. Terms and attribution: `docs/connectors/tvdb.md`.
//!
//! Auth: `POST /v4/login` with the API key (and optional subscriber PIN) returns a bearer
//! token valid for one month; it is cached per PIN (keyed by its blake3 digest) and renewed
//! after 25 days. The PIN is the
//! requesting member's own (`Ctx::user_key`, the user-supported model of design.md 4.1)
//! when they stored one, else the one in the instance key (`<apikey>:<pin>`), if any.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use catalog_core::{
    Attribution, Auth, Capability, Connector, ConnectorError, ConnectorInfo, CredentialSpec, Ctx,
    Details, DetailsRequest, ImageKind, ImageRef, KeySlot, RateLimit, Search, SearchRequest,
    Snapshot,
};
use domain::catalog::{CatalogEpisode, ExternalId, ItemTitle};
use kinds::builtin::{SeasonInfo, ShowAttributes};
use serde::Deserialize;

use crate::util::{date_of, get_json, non_empty, post_json, year_of};

pub const ID: &str = "tvdb";
/// `<apikey>` or `<apikey>:<pin>`.
pub const API_KEY_ENV: &str = "SOURCE_TVDB_API_KEY";
/// Credential fields (stored as JSON, joined with `:` into the key string).
pub const CREDENTIALS: CredentialSpec = CredentialSpec {
    instance_fields: &["api_key"],
    user_fields: &["pin"],
};
const DEFAULT_API_BASE: &str = "https://api4.thetvdb.com/v4";
const IMAGE_HOST: &str = "artworks.thetvdb.com";
const KIND: &str = "show";

pub struct Tvdb {
    info: ConnectorInfo,
    api_base: String,
    key: KeySlot,
    /// Bearer tokens per PIN, keyed by the blake3 hex digest of the PIN (of `""`: none), so
    /// no PIN is kept as a map key for the life of the process (DEC-286): token, renew
    /// after, key version.
    tokens: Mutex<HashMap<String, (String, Instant, u64)>>,
}

fn host_of(base: &str) -> String {
    url::Url::parse(base)
        .ok()
        .and_then(|u| {
            let host = u.host_str()?.to_string();
            Some(u.port().map_or(host.clone(), |p| format!("{host}:{p}")))
        })
        .unwrap_or_default()
}

impl Tvdb {
    #[must_use]
    pub fn new(key: Option<String>) -> Self {
        Self::with_base_url(key, DEFAULT_API_BASE)
    }

    #[must_use]
    pub fn with_base_url(key: Option<String>, api_base: &str) -> Self {
        let api_base = api_base.trim_end_matches('/').to_string();
        Self {
            info: ConnectorInfo {
                id: ID.into(),
                name: "TheTVDB".into(),
                kinds: vec![KIND.into()],
                capabilities: vec![
                    Capability::Search,
                    Capability::Details,
                    Capability::Images,
                    Capability::Episodes,
                    Capability::Translations,
                ],
                rate_limit: RateLimit {
                    per_second: 5,
                    burst: 5,
                    max_concurrency: 4,
                },
                auth: Auth::Bearer {
                    env: API_KEY_ENV.into(),
                },
                attribution: Attribution {
                    text: "Metadata provided by TheTVDB. Please consider adding missing information or subscribing.".into(),
                    url: "https://thetvdb.com/".into(),
                    licence: "TheTVDB API terms (key per product; attribution with a link required)".into(),
                },
                hosts: vec![host_of(&api_base), IMAGE_HOST.into()],
                cache_ttl_secs: 7 * 24 * 3600,
                contact: catalog_core::ContactUse::None,
            },
            api_base,
            key: KeySlot::new(key),
            tokens: Mutex::new(HashMap::new()),
        }
    }

    async fn headers(&self, ctx: &Ctx) -> Result<Vec<(String, String)>, ConnectorError> {
        let (apikey, instance_pin) = self
            .key
            .get()
            .map(|k| match k.split_once(':') {
                Some((a, p)) => (a.trim().to_string(), Some(p.trim().to_string())),
                None => (k.trim().to_string(), None),
            })
            .ok_or_else(|| ConnectorError::MissingCredentials(API_KEY_ENV.into()))?;
        let pin = ctx
            .user_key
            .as_deref()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .or(instance_pin)
            .filter(|p| !p.is_empty());
        // a keyed derivation, so the map key is no bare hash of a short PIN (UX4-22)
        let slot = blake3::Hash::from(blake3::derive_key(
            "catalog connectors 2026-11-09 tvdb token slot",
            pin.as_deref().unwrap_or_default().as_bytes(),
        ))
        .to_hex()
        .to_string();
        let version = self.key.version();
        let cached = self
            .tokens
            .lock()
            .expect("token lock")
            .get(&slot)
            .cloned()
            .filter(|(_, until, v)| Instant::now() < *until && *v == version);
        let token = if let Some((t, _, _)) = cached {
            t
        } else {
            let mut body = serde_json::json!({ "apikey": apikey });
            if let Some(pin) = pin {
                body["pin"] = pin.into();
            }
            let resp: Envelope<Login> = post_json(
                ctx,
                ID,
                "login",
                &format!("{}/login", self.api_base),
                vec![("Content-Type".into(), "application/json".into())],
                serde_json::to_vec(&body).unwrap_or_default(),
            )
            .await?;
            let t = resp.data.token;
            // tokens are valid for one month; renew well before
            let until = Instant::now() + Duration::from_hours(25 * 24);
            let mut tokens = self.tokens.lock().expect("token lock");
            // a new key version makes every older token useless
            tokens.retain(|_, (_, _, v)| *v == version);
            tokens.insert(slot, (t.clone(), until, version));
            t
        };
        Ok(vec![
            ("Authorization".into(), format!("Bearer {token}")),
            ("Accept".into(), "application/json".into()),
        ])
    }

    /// The keys of the token cache (tests check that no PIN appears in them).
    ///
    /// # Panics
    /// If the token lock is poisoned.
    #[doc(hidden)]
    #[must_use]
    pub fn token_slots(&self) -> Vec<String> {
        self.tokens
            .lock()
            .expect("token lock")
            .keys()
            .cloned()
            .collect()
    }

    /// # Errors
    /// A base URL from the configuration that does not parse (UX2-S11).
    fn url(&self, path: &str, query: &[(&str, &str)]) -> Result<String, ConnectorError> {
        let mut u = url::Url::parse(&format!("{}{path}", self.api_base))
            .map_err(|e| ConnectorError::Parse(format!("base url: {e}")))?;
        if !query.is_empty() {
            u.query_pairs_mut().extend_pairs(query);
        }
        Ok(u.to_string())
    }
}

impl Tvdb {
    /// [`season_counts`] of the whole aired-order episode list, page by page while the
    /// answer names a next page (at most [`MAX_EPISODE_PAGES`]).
    async fn season_counts(&self, ctx: &Ctx, id: u64) -> Result<Vec<SeasonInfo>, ConnectorError> {
        let mut episodes = Vec::new();
        for page in 0..MAX_EPISODE_PAGES {
            let page = page.to_string();
            let url = self.url(
                &format!("/series/{id}/episodes/official"),
                &[("page", &page)],
            )?;
            let headers = self.headers(ctx).await?;
            let r: EpisodesPage = get_json(ctx, ID, "episodes", &url, headers).await?;
            let last = r.data.episodes.is_empty()
                || r.links.and_then(|l| l.next).is_none_or(|n| n.is_null());
            episodes.extend(r.data.episodes);
            if last {
                break;
            }
        }
        Ok(season_counts(&episodes))
    }

    /// The aired-order episodes of one season (`?season=N`, one page: a season fits the
    /// first page; the spec documents no paging for this filter).
    async fn season_records(
        &self,
        ctx: &Ctx,
        id: u64,
        season: u32,
    ) -> Result<Vec<EpisodeRecord>, ConnectorError> {
        let season = season.to_string();
        let url = self.url(
            &format!("/series/{id}/episodes/official"),
            &[("page", "0"), ("season", &season)],
        )?;
        let headers = self.headers(ctx).await?;
        let r: Envelope<SeriesEpisodes> = get_json(ctx, ID, "season", &url, headers).await?;
        Ok(r.data.episodes)
    }

    /// The aired-order episodes of one season with their names in `code` (ISO 639-2/T):
    /// `GET /series/{id}/episodes/official/{lang}` has no season filter, so its pages are read
    /// until one lists a later season or none follows (at most [`MAX_EPISODE_PAGES`]). A
    /// series without that translation answers 404: no names (issue #10).
    async fn translated_records(
        &self,
        ctx: &Ctx,
        id: u64,
        season: u32,
        code: &str,
    ) -> Result<Vec<EpisodeRecord>, ConnectorError> {
        let mut episodes = Vec::new();
        for page in 0..MAX_EPISODE_PAGES {
            let page = page.to_string();
            let url = self.url(
                &format!("/series/{id}/episodes/official/{code}"),
                &[("page", &page)],
            )?;
            let headers = self.headers(ctx).await?;
            let r: EpisodesPage = match get_json(ctx, ID, "season-names", &url, headers).await {
                Ok(r) => r,
                // 404 "Series not found", 400 "invalid language": no names in it
                Err(ConnectorError::NotFound | ConnectorError::Status { status: 400 }) => {
                    return Ok(Vec::new());
                }
                Err(e) => return Err(e),
            };
            // the spec (4.9.0) declares the episodes under `data.series`, the sibling list
            // under `data`: read both
            let mut answered = r.data.episodes;
            answered.extend(r.data.series.map(|s| s.episodes).unwrap_or_default());
            let later = answered
                .iter()
                .any(|e| e.season_number.is_some_and(|s| s > season));
            let last =
                answered.is_empty() || r.links.and_then(|l| l.next).is_none_or(|n| n.is_null());
            episodes.extend(
                answered
                    .into_iter()
                    .filter(|e| e.season_number == Some(season)),
            );
            if last || later {
                break;
            }
        }
        Ok(episodes)
    }
}

fn cover(url: Option<String>) -> Vec<ImageRef> {
    non_empty(url)
        .map(|url| ImageRef {
            kind: ImageKind::Cover,
            url,
            width: None,
            height: None,
        })
        .into_iter()
        .collect()
}

#[derive(Deserialize)]
struct Envelope<T> {
    data: T,
}

#[derive(Deserialize)]
struct Login {
    token: String,
}

#[derive(Deserialize)]
struct Hit {
    tvdb_id: Option<String>,
    name: Option<String>,
    overview: Option<String>,
    image_url: Option<String>,
    year: Option<String>,
    first_air_time: Option<String>,
    primary_language: Option<String>,
    network: Option<String>,
    status: Option<String>,
    #[serde(default)]
    genres: Vec<String>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct SeasonType {
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Season {
    number: Option<u32>,
    #[serde(rename = "type")]
    season_type: Option<SeasonType>,
}

#[derive(Deserialize)]
struct RemoteId {
    id: String,
    #[serde(rename = "sourceName")]
    source_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Series {
    id: u64,
    name: String,
    overview: Option<String>,
    image: Option<String>,
    first_aired: Option<String>,
    original_language: Option<String>,
    average_runtime: Option<u32>,
    status: Option<Named>,
    original_network: Option<Named>,
    #[serde(default)]
    genres: Vec<Named>,
    #[serde(default)]
    seasons: Vec<Season>,
    #[serde(default)]
    remote_ids: Vec<RemoteId>,
    /// Other names per language (`Alias`, #12 A).
    #[serde(default)]
    aliases: Vec<Alias>,
    /// With `meta=translations`: the name in every language `TheTVDB` has (L5).
    #[serde(default)]
    translations: Option<SeriesTranslations>,
}

#[derive(Deserialize)]
struct Alias {
    language: Option<String>,
    name: Option<String>,
}

/// `TranslationExtended` of the spec: `nameTranslations` are `Translation` records.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeriesTranslations {
    #[serde(default)]
    name_translations: Vec<NameTranslation>,
}

#[derive(Deserialize)]
struct NameTranslation {
    language: Option<String>,
    name: Option<String>,
}

/// The other titles of an extended record: a translation per offered language (ISO 639-2
/// mapped to the 639-1 code) and the aliases (an alias in a language not offered keeps no
/// language).
fn other_titles(translations: Option<SeriesTranslations>, aliases: Vec<Alias>) -> Vec<ItemTitle> {
    let mut out = Vec::new();
    for t in translations
        .map(|t| t.name_translations)
        .unwrap_or_default()
    {
        let Some(language) = t
            .language
            .as_deref()
            .and_then(domain::language::content_language)
        else {
            continue;
        };
        out.push(ItemTitle::translation(
            language,
            "",
            t.name.as_deref().unwrap_or_default(),
        ));
    }
    for a in aliases {
        if let Some(name) = non_empty(a.name) {
            let language = a
                .language
                .as_deref()
                .and_then(domain::language::content_language)
                .unwrap_or_default();
            out.push(ItemTitle::alternative(language, "", &name));
        }
    }
    out
}

/// `data` of `GET /series/{id}/episodes/{season-type}` (getSeriesEpisodes, v4 spec 4.7.10).
#[derive(Deserialize)]
struct SeriesEpisodes {
    #[serde(default)]
    episodes: Vec<EpisodeRecord>,
    /// The translated list (`getSeriesSeasonEpisodesTranslated`) declares its episodes in
    /// the series record.
    #[serde(default)]
    series: Option<SeriesWithEpisodes>,
}

#[derive(Deserialize)]
struct SeriesWithEpisodes {
    #[serde(default)]
    episodes: Vec<EpisodeRecord>,
}

/// The answer of `GET /series/{id}/episodes/{season-type}`. `links` is not in the spec's
/// schema of this endpoint, but the paged v4 lists carry it: read when present.
#[derive(Deserialize)]
struct EpisodesPage {
    data: SeriesEpisodes,
    #[serde(default)]
    links: Option<Links>,
}

#[derive(Deserialize)]
struct Links {
    next: Option<serde_json::Value>,
}

/// Pages of the series' episode list read for the season counts at most.
const MAX_EPISODE_PAGES: u32 = 10;

/// The aired-order seasons of the series' episode list (OT-27, #3): per season the number of
/// regular episodes (number > 0) and the earliest air date. The extended series record has
/// no counts, so without this every season counted 0 episodes.
fn season_counts(episodes: &[EpisodeRecord]) -> Vec<SeasonInfo> {
    type Season = (BTreeSet<u32>, Option<chrono::NaiveDate>);
    let mut per: BTreeMap<u32, Season> = BTreeMap::new();
    for e in episodes {
        let (Some(season), Some(number)) = (e.season_number, e.number.filter(|n| *n > 0)) else {
            continue;
        };
        let entry = per.entry(season).or_default();
        entry.0.insert(number);
        if let Some(d) = date_of(e.aired.as_deref().and_then(|d| d.get(..10))) {
            entry.1 = Some(entry.1.map_or(d, |x| x.min(d)));
        }
    }
    per.into_iter()
        .map(|(number, (eps, air_date))| SeasonInfo {
            number,
            episode_count: u32::try_from(eps.len()).unwrap_or(u32::MAX),
            air_date,
        })
        .collect()
}

/// The fields of `EpisodeBaseRecord` we keep (WP4-7; the name since issue #10; no overviews).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpisodeRecord {
    number: Option<u32>,
    season_number: Option<u32>,
    aired: Option<String>,
    runtime: Option<u32>,
    /// In the series' original language, or in the asked one on the translated list.
    #[serde(default)]
    name: Option<String>,
}

fn snake(s: &str) -> String {
    s.trim().to_ascii_lowercase().replace([' ', '-'], "_")
}

fn check_kind(kind: &str) -> Result<(), ConnectorError> {
    if kind == KIND {
        Ok(())
    } else {
        Err(ConnectorError::Unsupported(format!("kind `{kind}`")))
    }
}

#[async_trait]
impl Search for Tvdb {
    async fn search(
        &self,
        ctx: &Ctx,
        req: &SearchRequest,
    ) -> Result<Vec<Snapshot>, ConnectorError> {
        check_kind(&req.kind)?;
        let limit = req.limit.clamp(1, 50).to_string();
        let url = self.url(
            "/search",
            &[
                ("query", req.query.as_str()),
                ("type", "series"),
                ("limit", &limit),
            ],
        )?;
        let headers = self.headers(ctx).await?;
        let page: Envelope<Vec<Hit>> = get_json(ctx, ID, "search", &url, headers).await?;
        Ok(page
            .data
            .into_iter()
            .filter_map(|h| {
                let id = h.tvdb_id.clone()?;
                let attributes = ShowAttributes {
                    genres: h.genres.clone(),
                    network: non_empty(h.network.clone()),
                    airing_status: h.status.as_deref().map(snake),
                    first_air_date: date_of(h.first_air_time.as_deref()),
                    original_language: non_empty(h.primary_language.clone()),
                    ..ShowAttributes::default()
                };
                Some(Snapshot {
                    connector: ID.into(),
                    kind: KIND.into(),
                    external_ids: vec![ExternalId::new(ID, id)],
                    title: h.name.unwrap_or_default(),
                    original_title: None,
                    year: h.year.as_deref().and_then(|y| y.parse().ok()),
                    description: non_empty(h.overview),
                    attributes: serde_json::to_value(attributes).unwrap_or_default(),
                    images: cover(h.image_url),
                    complete: false,
                    popularity: None,
                    edition: None,
                    titles: Vec::new(),
                })
            })
            .collect())
    }
}

#[async_trait]
impl Details for Tvdb {
    async fn details(&self, ctx: &Ctx, req: &DetailsRequest) -> Result<Snapshot, ConnectorError> {
        check_kind(&req.kind)?;
        let id: u64 = req
            .id
            .parse()
            .map_err(|_| ConnectorError::Parse(format!("tvdb id `{}`", req.id)))?;
        // the names in every language ride on the same request (L5)
        let url = self.url(
            &format!("/series/{id}/extended"),
            &[("meta", "translations")],
        )?;
        let headers = self.headers(ctx).await?;
        let s: Envelope<Series> = get_json(ctx, ID, "details", &url, headers).await?;
        let s = s.data;
        let titles = other_titles(s.translations, s.aliases);
        let mut external_ids = vec![ExternalId::new(ID, s.id.to_string())];
        for r in &s.remote_ids {
            match r.source_name.as_deref() {
                Some("IMDB") => external_ids.push(ExternalId::new("imdb", r.id.clone())),
                Some("TheMovieDB.com") => external_ids.push(ExternalId::new("tmdb", r.id.clone())),
                _ => {}
            }
        }
        // aired order only; other orderings (DVD, absolute) describe the same episodes
        let mut seasons: Vec<SeasonInfo> = s
            .seasons
            .iter()
            .filter(|x| {
                x.season_type
                    .as_ref()
                    .and_then(|t| t.kind.as_deref())
                    .is_none_or(|t| t == "official")
            })
            .filter_map(|x| x.number)
            .map(|number| SeasonInfo {
                number,
                episode_count: 0,
                air_date: None,
            })
            .collect();
        // counts and first air dates come from the episode list (OT-27, #3); a season only
        // the episode list knows is kept as well
        for counted in self.season_counts(ctx, id).await? {
            match seasons.iter_mut().find(|x| x.number == counted.number) {
                Some(x) => *x = counted,
                None => seasons.push(counted),
            }
        }
        seasons.sort_by_key(|x| x.number);
        seasons.dedup_by_key(|x| x.number);
        let attributes = ShowAttributes {
            genres: s.genres.into_iter().map(|g| g.name).collect(),
            network: s.original_network.map(|n| n.name),
            airing_status: s.status.map(|x| snake(&x.name)),
            first_air_date: date_of(s.first_aired.as_deref()),
            seasons,
            episode_runtime_minutes: s.average_runtime.filter(|r| *r > 0),
            original_language: non_empty(s.original_language),
        };
        Ok(Snapshot {
            connector: ID.into(),
            kind: KIND.into(),
            external_ids,
            year: year_of(s.first_aired.as_deref()),
            title: s.name,
            original_title: None,
            description: non_empty(s.overview),
            attributes: serde_json::to_value(attributes).unwrap_or_default(),
            images: cover(s.image),
            complete: true,
            popularity: None,
            edition: None,
            titles,
        })
    }
}

#[async_trait]
impl catalog_core::Images for Tvdb {
    async fn images(
        &self,
        ctx: &Ctx,
        req: &DetailsRequest,
    ) -> Result<Vec<ImageRef>, ConnectorError> {
        Ok(Details::details(self, ctx, req).await?.images)
    }
}

#[async_trait]
impl catalog_core::Episodes for Tvdb {
    async fn season_episodes(
        &self,
        ctx: &Ctx,
        req: &catalog_core::EpisodesRequest,
    ) -> Result<Vec<CatalogEpisode>, ConnectorError> {
        check_kind(&req.kind)?;
        let id: u64 = req
            .id
            .parse()
            .map_err(|_| ConnectorError::Parse(format!("tvdb id `{}`", req.id)))?;
        let records = match req.language.as_deref() {
            None => self.season_records(ctx, id, req.season).await?,
            Some(language) => {
                let code = domain::language::tvdb_code(language)
                    .ok_or_else(|| ConnectorError::Unsupported(format!("language `{language}`")))?;
                self.translated_records(ctx, id, req.season, code).await?
            }
        };
        Ok(records
            .into_iter()
            .filter(|e| e.season_number == Some(req.season))
            .filter_map(|e| {
                Some(CatalogEpisode {
                    season: req.season,
                    number: e.number.filter(|n| *n > 0)?,
                    // the spec states no format; the first ten characters as YYYY-MM-DD
                    air_date: date_of(e.aired.as_deref().and_then(|d| d.get(..10))),
                    runtime_minutes: e.runtime.filter(|r| *r > 0),
                    titles: req
                        .language
                        .iter()
                        .filter_map(|l| Some((l.clone(), non_empty(e.name.clone())?)))
                        .collect(),
                })
            })
            .collect())
    }
}

impl Connector for Tvdb {
    fn info(&self) -> &ConnectorInfo {
        &self.info
    }

    fn key_slot(&self) -> Option<KeySlot> {
        Some(self.key.clone())
    }

    fn credentials(&self) -> CredentialSpec {
        CREDENTIALS
    }

    fn probe(&self, key: Option<String>) -> Option<std::sync::Arc<dyn Connector>> {
        Some(std::sync::Arc::new(Self::with_base_url(
            key,
            &self.api_base,
        )))
    }

    fn as_search(&self) -> Option<&dyn Search> {
        Some(self)
    }

    fn as_details(&self) -> Option<&dyn Details> {
        Some(self)
    }

    fn as_images(&self) -> Option<&dyn catalog_core::Images> {
        Some(self)
    }

    fn as_episodes(&self) -> Option<&dyn catalog_core::Episodes> {
        Some(self)
    }
}
