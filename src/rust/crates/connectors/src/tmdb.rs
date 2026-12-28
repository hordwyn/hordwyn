//! TMDB (movie, show). Terms and attribution: `docs/connectors/tmdb.md`.

use async_trait::async_trait;
use catalog_core::{
    Attribution, Auth, Capability, Connector, ConnectorError, ConnectorInfo, CredentialSpec, Ctx,
    Details, DetailsRequest, ImageKind, ImageRef, KeySlot, RateLimit, Search, SearchRequest,
    Snapshot,
};
use domain::catalog::{CatalogEpisode, ExternalId, ItemTitle};
use kinds::builtin::{CollectionRef, MovieAttributes, SeasonInfo, ShowAttributes};
use serde::Deserialize;

use crate::util::{date_of, get_json, non_empty, year_of};

pub const ID: &str = "tmdb";
pub const API_KEY_ENV: &str = "SOURCE_TMDB_API_KEY";
pub const DEFAULT_API_BASE: &str = "https://api.themoviedb.org";
pub const DEFAULT_IMAGE_BASE: &str = "https://image.tmdb.org";
/// The API read access token (v4 bearer).
pub const CREDENTIALS: CredentialSpec = CredentialSpec {
    instance_fields: &["api_key"],
    user_fields: &[],
};

pub struct Tmdb {
    info: ConnectorInfo,
    api_base: String,
    image_base: String,
    token: KeySlot,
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

impl Tmdb {
    /// Connector against the real TMDB hosts.
    #[must_use]
    pub fn new(token: Option<String>) -> Self {
        Self::with_base_urls(token, DEFAULT_API_BASE, DEFAULT_IMAGE_BASE)
    }

    /// Connector against other base URLs (fixture server in e2e tests).
    #[must_use]
    pub fn with_base_urls(token: Option<String>, api_base: &str, image_base: &str) -> Self {
        let api_base = api_base.trim_end_matches('/').to_string();
        let image_base = image_base.trim_end_matches('/').to_string();
        let info = ConnectorInfo {
            id: ID.into(),
            name: "TMDB".into(),
            kinds: vec!["movie".into(), "show".into()],
            capabilities: vec![
                Capability::Search,
                Capability::Details,
                Capability::Images,
                Capability::Episodes,
                Capability::Translations,
                Capability::Collections,
                Capability::Recommendations,
            ],
            rate_limit: RateLimit { per_second: 20, burst: 10, max_concurrency: 8 },
            auth: Auth::Bearer { env: API_KEY_ENV.into() },
            attribution: Attribution {
                text: "This product uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB.".into(),
                url: "https://www.themoviedb.org/".into(),
                licence: "TMDB API Terms of Use (non-commercial, attribution required)".into(),
            },
            hosts: vec![host_of(&api_base), host_of(&image_base)],
            cache_ttl_secs: 7 * 24 * 3600,
            contact: catalog_core::ContactUse::None,
        };
        Self {
            info,
            api_base,
            image_base,
            token: KeySlot::new(token),
        }
    }

    fn headers(&self) -> Result<Vec<(String, String)>, ConnectorError> {
        let token = self
            .token
            .get()
            .ok_or_else(|| ConnectorError::MissingCredentials(API_KEY_ENV.into()))?;
        Ok(vec![
            ("Authorization".into(), format!("Bearer {}", token.as_str())),
            ("Accept".into(), "application/json".into()),
        ])
    }

    /// # Errors
    /// A base URL from the configuration that does not parse (UX2-S11).
    fn url(&self, path: &str, query: &[(&str, &str)]) -> Result<String, ConnectorError> {
        let mut u = url::Url::parse(&format!("{}{path}", self.api_base))
            .map_err(|e| ConnectorError::Parse(format!("base url: {e}")))?;
        u.query_pairs_mut().extend_pairs(query);
        Ok(u.to_string())
    }

    fn image(&self, size: &str, path: Option<&str>, kind: ImageKind) -> Option<ImageRef> {
        let p = path.filter(|p| !p.is_empty())?;
        Some(ImageRef {
            kind,
            url: format!("{}/t/p/{size}{p}", self.image_base),
            width: None,
            height: None,
        })
    }

    fn images(&self, poster: Option<&str>, backdrop: Option<&str>) -> Vec<ImageRef> {
        self.image("w780", poster, ImageKind::Cover)
            .into_iter()
            .chain(self.image("w1280", backdrop, ImageKind::Backdrop))
            .collect()
    }

    /// A search-like row (search, collection parts, recommendations) as a snapshot.
    fn hit_snapshot(&self, kind: &str, h: Hit) -> Snapshot {
        let date = h.release_date.as_deref().or(h.first_air_date.as_deref());
        let attributes = if kind == "movie" {
            to_value(&MovieAttributes {
                release_date: date_of(date),
                original_language: non_empty(h.original_language.clone()),
                ..MovieAttributes::default()
            })
        } else {
            to_value(&ShowAttributes {
                first_air_date: date_of(date),
                original_language: non_empty(h.original_language.clone()),
                ..ShowAttributes::default()
            })
        };
        Snapshot {
            connector: ID.into(),
            kind: kind.to_string(),
            external_ids: vec![ExternalId::new(ID, h.id.to_string())],
            title: h.title.or(h.name).unwrap_or_default(),
            original_title: non_empty(h.original_title.or(h.original_name)),
            year: year_of(date),
            description: non_empty(h.overview),
            attributes,
            images: self.images(h.poster_path.as_deref(), h.backdrop_path.as_deref()),
            complete: false,
            popularity: h.vote_count.map(f64::from),
            edition: None,
            titles: Vec::new(),
        }
    }

    fn tmdb_path(kind: &str) -> Result<&'static str, ConnectorError> {
        match kind {
            "movie" => Ok("movie"),
            "show" => Ok("tv"),
            other => Err(ConnectorError::Unsupported(format!("kind `{other}`"))),
        }
    }
}

#[derive(Deserialize)]
struct Page<T> {
    results: Vec<T>,
}

/// Search result row; movies use `title`/`release_date`, shows `name`/`first_air_date`.
#[derive(Deserialize)]
struct Hit {
    id: u64,
    title: Option<String>,
    name: Option<String>,
    original_title: Option<String>,
    original_name: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    overview: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    original_language: Option<String>,
    /// The number of ratings: how well known the title is (DEC-611).
    vote_count: Option<u32>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct MovieDetails {
    id: u64,
    title: String,
    original_title: Option<String>,
    release_date: Option<String>,
    overview: Option<String>,
    runtime: Option<u32>,
    genres: Vec<Named>,
    original_language: Option<String>,
    imdb_id: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    vote_count: Option<u32>,
    /// The film series (#29 T4); `null` for a film of none.
    #[serde(default)]
    belongs_to_collection: Option<CollectionRefWire>,
    #[serde(default)]
    translations: Option<Translations>,
    #[serde(default)]
    alternative_titles: Option<AlternativeTitles>,
}

#[derive(Deserialize)]
struct CollectionRefWire {
    id: u64,
    name: Option<String>,
}

/// `GET /3/collection/{collection_id}` (Collections > Details): only these fields are read.
#[derive(Deserialize)]
struct CollectionDetails {
    id: u64,
    name: String,
    #[serde(default)]
    parts: Vec<Hit>,
}

#[derive(Deserialize)]
struct Season {
    #[serde(rename = "season_number")]
    number: u32,
    episode_count: u32,
    air_date: Option<String>,
}

/// `GET /3/tv/{series_id}/season/{season_number}` (TV Seasons > Details); only these fields
/// are read (WP4-7, issue #10, docs/connectors/tmdb.md).
#[derive(Deserialize)]
struct SeasonDetails {
    /// The season's name in the asked language (#12 B); "Season 1" when it has none.
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    episodes: Vec<SeasonEpisode>,
}

#[derive(Deserialize)]
struct SeasonEpisode {
    episode_number: u32,
    air_date: Option<String>,
    runtime: Option<u32>,
    /// In the asked `language`; TMDB makes one up ("Episode 5") when it has none.
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct ShowDetails {
    id: u64,
    name: String,
    original_name: Option<String>,
    first_air_date: Option<String>,
    overview: Option<String>,
    genres: Vec<Named>,
    networks: Vec<Named>,
    status: Option<String>,
    seasons: Vec<Season>,
    episode_run_time: Vec<u32>,
    original_language: Option<String>,
    poster_path: Option<String>,
    backdrop_path: Option<String>,
    vote_count: Option<u32>,
    #[serde(default)]
    translations: Option<Translations>,
    #[serde(default)]
    alternative_titles: Option<AlternativeTitles>,
}

/// `translations` appended to the details call (`append_to_response`, L5): every language
/// TMDB has, as language and country; `data.title` (movies) or `data.name` (shows), often
/// empty.
#[derive(Deserialize, Default)]
struct Translations {
    #[serde(default)]
    translations: Vec<Translation>,
}

#[derive(Deserialize)]
struct Translation {
    iso_639_1: Option<String>,
    iso_3166_1: Option<String>,
    #[serde(default)]
    data: TranslationData,
}

#[derive(Deserialize, Default)]
struct TranslationData {
    title: Option<String>,
    name: Option<String>,
}

/// `alternative_titles` appended to the details call (#12 A): `titles` for movies,
/// `results` for shows; a country, no language.
#[derive(Deserialize, Default)]
struct AlternativeTitles {
    #[serde(default)]
    titles: Vec<AlternativeTitle>,
    #[serde(default)]
    results: Vec<AlternativeTitle>,
}

#[derive(Deserialize)]
struct AlternativeTitle {
    iso_3166_1: Option<String>,
    title: Option<String>,
}

/// The other titles of a details answer: translations in the offered languages (an empty
/// one: TMDB has none in that language and country) and the alternative titles.
fn other_titles(
    translations: Option<Translations>,
    alternatives: Option<AlternativeTitles>,
) -> Vec<ItemTitle> {
    let mut out = Vec::new();
    for t in translations.unwrap_or_default().translations {
        let Some(language) = t
            .iso_639_1
            .as_deref()
            .and_then(domain::language::content_language)
        else {
            continue;
        };
        let text = t.data.title.or(t.data.name).unwrap_or_default();
        out.push(ItemTitle::translation(
            language,
            t.iso_3166_1.as_deref().unwrap_or_default(),
            &text,
        ));
    }
    let alternatives = alternatives.unwrap_or_default();
    for a in alternatives.titles.into_iter().chain(alternatives.results) {
        if let Some(title) = non_empty(a.title) {
            out.push(ItemTitle::alternative(
                "",
                a.iso_3166_1.as_deref().unwrap_or_default(),
                &title,
            ));
        }
    }
    out
}

fn snake(s: &str) -> String {
    s.trim().to_ascii_lowercase().replace([' ', '-'], "_")
}

fn to_value<T: serde::Serialize>(v: &T) -> serde_json::Value {
    serde_json::to_value(v).unwrap_or(serde_json::Value::Null)
}

#[async_trait]
impl Search for Tmdb {
    async fn search(
        &self,
        ctx: &Ctx,
        req: &SearchRequest,
    ) -> Result<Vec<Snapshot>, ConnectorError> {
        let path = Self::tmdb_path(&req.kind)?;
        let lang = req.language.as_deref().unwrap_or("en-US");
        let url = self.url(
            &format!("/3/search/{path}"),
            &[
                ("query", req.query.as_str()),
                ("include_adult", "false"),
                ("language", lang),
                ("page", "1"),
            ],
        )?;
        let page: Page<Hit> = get_json(ctx, ID, "search", &url, self.headers()?).await?;
        Ok(page
            .results
            .into_iter()
            .take(req.limit as usize)
            .map(|h| self.hit_snapshot(&req.kind, h))
            .collect())
    }
}

#[async_trait]
impl Details for Tmdb {
    async fn details(&self, ctx: &Ctx, req: &DetailsRequest) -> Result<Snapshot, ConnectorError> {
        let path = Self::tmdb_path(&req.kind)?;
        let lang = req.language.as_deref().unwrap_or("en-US");
        // the other titles ride on the same request (L5, #12 A; 2 of the 20 appends allowed)
        let url = self.url(
            &format!("/3/{path}/{}", req.id),
            &[
                ("language", lang),
                ("append_to_response", "translations,alternative_titles"),
            ],
        )?;
        if req.kind == "movie" {
            let m: MovieDetails = get_json(ctx, ID, "details", &url, self.headers()?).await?;
            let mut external_ids = vec![ExternalId::new(ID, m.id.to_string())];
            external_ids.extend(non_empty(m.imdb_id).map(|i| ExternalId::new("imdb", i)));
            Ok(Snapshot {
                connector: ID.into(),
                kind: req.kind.clone(),
                external_ids,
                year: year_of(m.release_date.as_deref()),
                attributes: to_value(&MovieAttributes {
                    genres: m.genres.into_iter().map(|g| g.name).collect(),
                    runtime_minutes: m.runtime.filter(|r| *r > 0),
                    release_date: date_of(m.release_date.as_deref()),
                    original_language: non_empty(m.original_language),
                    collection: m.belongs_to_collection.map(|c| CollectionRef {
                        id: c.id.to_string(),
                        name: c.name.unwrap_or_default(),
                    }),
                }),
                title: m.title,
                original_title: non_empty(m.original_title),
                description: non_empty(m.overview),
                images: self.images(m.poster_path.as_deref(), m.backdrop_path.as_deref()),
                complete: true,
                popularity: m.vote_count.map(f64::from),
                edition: None,
                titles: other_titles(m.translations, m.alternative_titles),
            })
        } else {
            let s: ShowDetails = get_json(ctx, ID, "details", &url, self.headers()?).await?;
            Ok(Snapshot {
                connector: ID.into(),
                kind: req.kind.clone(),
                external_ids: vec![ExternalId::new(ID, s.id.to_string())],
                year: year_of(s.first_air_date.as_deref()),
                attributes: to_value(&ShowAttributes {
                    genres: s.genres.into_iter().map(|g| g.name).collect(),
                    network: s.networks.into_iter().next().map(|n| n.name),
                    airing_status: s.status.as_deref().map(snake),
                    first_air_date: date_of(s.first_air_date.as_deref()),
                    seasons: s
                        .seasons
                        .into_iter()
                        .map(|x| SeasonInfo {
                            number: x.number,
                            episode_count: x.episode_count,
                            air_date: date_of(x.air_date.as_deref()),
                        })
                        .collect(),
                    episode_runtime_minutes: s.episode_run_time.first().copied(),
                    original_language: non_empty(s.original_language),
                }),
                title: s.name,
                original_title: non_empty(s.original_name),
                description: non_empty(s.overview),
                images: self.images(s.poster_path.as_deref(), s.backdrop_path.as_deref()),
                complete: true,
                popularity: s.vote_count.map(f64::from),
                edition: None,
                titles: other_titles(s.translations, s.alternative_titles),
            })
        }
    }
}

#[async_trait]
impl catalog_core::Images for Tmdb {
    async fn images(
        &self,
        ctx: &Ctx,
        req: &DetailsRequest,
    ) -> Result<Vec<ImageRef>, ConnectorError> {
        Ok(Details::details(self, ctx, req).await?.images)
    }
}

#[async_trait]
impl catalog_core::Episodes for Tmdb {
    async fn season_episodes(
        &self,
        ctx: &Ctx,
        req: &catalog_core::EpisodesRequest,
    ) -> Result<Vec<CatalogEpisode>, ConnectorError> {
        Ok(catalog_core::Episodes::season(self, ctx, req)
            .await?
            .episodes)
    }

    async fn season(
        &self,
        ctx: &Ctx,
        req: &catalog_core::EpisodesRequest,
    ) -> Result<catalog_core::SeasonAnswer, ConnectorError> {
        if req.kind != "show" {
            return Err(ConnectorError::Unsupported(format!("kind `{}`", req.kind)));
        }
        // TMDB ids are numbers; anything else must not reach the path
        let id: u64 = req
            .id
            .parse()
            .map_err(|_| ConnectorError::Parse(format!("tmdb id `{}`", req.id)))?;
        let url = self.url(
            &format!("/3/tv/{id}/season/{}", req.season),
            // names in the asked language (ISO 639-1 is a valid TMDB `language`)
            &[("language", req.language.as_deref().unwrap_or("en-US"))],
        )?;
        let s: SeasonDetails = get_json(ctx, ID, "season", &url, self.headers()?).await?;
        let episodes = s
            .episodes
            .into_iter()
            .map(|e| CatalogEpisode {
                season: req.season,
                number: e.episode_number,
                air_date: date_of(e.air_date.as_deref()),
                runtime_minutes: e.runtime.filter(|r| *r > 0),
                titles: req
                    .language
                    .iter()
                    .filter_map(|l| Some((l.clone(), non_empty(e.name.clone())?)))
                    .collect(),
            })
            .collect();
        Ok(catalog_core::SeasonAnswer {
            // only in the asked language: without one TMDB answers English
            name: req.language.as_ref().and_then(|_| non_empty(s.name)),
            episodes,
        })
    }
}

impl Connector for Tmdb {
    fn info(&self) -> &ConnectorInfo {
        &self.info
    }

    fn key_slot(&self) -> Option<KeySlot> {
        Some(self.token.clone())
    }

    fn credentials(&self) -> CredentialSpec {
        CREDENTIALS
    }

    fn probe(&self, key: Option<String>) -> Option<std::sync::Arc<dyn Connector>> {
        Some(std::sync::Arc::new(Self::with_base_urls(
            key,
            &self.api_base,
            &self.image_base,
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

    fn as_collections(&self) -> Option<&dyn catalog_core::Collections> {
        Some(self)
    }

    fn as_recommendations(&self) -> Option<&dyn catalog_core::Recommendations> {
        Some(self)
    }
}

#[async_trait]
impl catalog_core::Collections for Tmdb {
    async fn collection(
        &self,
        ctx: &Ctx,
        id: &str,
        language: Option<String>,
    ) -> Result<catalog_core::CollectionAnswer, ConnectorError> {
        // TMDB ids are numbers; anything else must not reach the path
        let id: u64 = id
            .parse()
            .map_err(|_| ConnectorError::Parse(format!("tmdb collection id `{id}`")))?;
        let url = self.url(
            &format!("/3/collection/{id}"),
            &[("language", language.as_deref().unwrap_or("en-US"))],
        )?;
        let c: CollectionDetails = get_json(ctx, ID, "collection", &url, self.headers()?).await?;
        Ok(catalog_core::CollectionAnswer {
            id: c.id.to_string(),
            name: c.name,
            parts: c
                .parts
                .into_iter()
                .map(|h| self.hit_snapshot("movie", h))
                .collect(),
        })
    }
}

#[async_trait]
impl catalog_core::Recommendations for Tmdb {
    async fn recommendations(
        &self,
        ctx: &Ctx,
        req: &DetailsRequest,
    ) -> Result<Vec<Snapshot>, ConnectorError> {
        let path = Self::tmdb_path(&req.kind)?;
        let id: u64 = req
            .id
            .parse()
            .map_err(|_| ConnectorError::Parse(format!("tmdb id `{}`", req.id)))?;
        // the item's id only: no rating, no library (T7)
        let url = self.url(
            &format!("/3/{path}/{id}/recommendations"),
            &[
                ("language", req.language.as_deref().unwrap_or("en-US")),
                ("page", "1"),
            ],
        )?;
        let page: Page<Hit> = get_json(ctx, ID, "recommendations", &url, self.headers()?).await?;
        Ok(page
            .results
            .into_iter()
            .map(|h| self.hit_snapshot(&req.kind, h))
            .collect())
    }
}
