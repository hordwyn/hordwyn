//! Operations shared by the REST handlers and the web app's server functions (through the
//! server's `web::Backend` implementation): plain async functions over [`ApiState`] that call
//! `app` use-cases and return `contracts` DTOs.

use domain::time::WireTime as _;
use std::collections::{BTreeSet, HashSet};

use app::ports::{AppEvent, SearchQuery};
use catalog_core::refresh::source_known;
use contracts::{
    AttributionDto, CatalogItemDto, CompanionDto, ItemPageDto, LibraryEntryDto, LibraryItemDto,
    ListDto, NewProgressDto, ProgressEventDto, SearchResponseDto, SearchResultsEventDto,
};
use domain::ids::{CompanionId, ItemId, ListId};
use domain::kind::Status;
use domain::library::Rating;
use domain::list::{List, Visibility};
use domain::progress::Progress;
use domain::session::Participant;
use domain::user::Actor;

use crate::error::ApiResult;
use crate::{ApiError, ApiState, dto};

/// Provenance of a field a person set ([`app::USER_PROVENANCE`]).
const USER: &str = app::USER_PROVENANCE;

/// Topic of streamed connector search results.
pub const SEARCH_RESULTS: &str = "search.results";

/// Parse an id from a path or body.
///
/// # Errors
/// `bad_request` if it is not a UUID.
pub fn parse_id<T>(s: &str, wrap: impl FnOnce(uuid::Uuid) -> T) -> ApiResult<T> {
    uuid::Uuid::parse_str(s)
        .map(wrap)
        .map_err(|_| ApiError::bad_request(format!("invalid id `{s}`")))
}

/// The stored item; a refresh it needs is queued and its `entity.updated` reaches the
/// requester (DEC-492).
///
/// # Errors
/// Unknown item.
pub async fn item(s: &ApiState, a: Actor, id: &str) -> ApiResult<CatalogItemDto> {
    let known = |i: &domain::catalog::CatalogItem| source_known(&s.registry, i);
    let item = s
        .app
        .item_detail_where(parse_id(id, ItemId)?, Some(a), &known)
        .await?;
    Ok(dto::item(s, &item).await)
}

/// Item page: item (refresh queued if stale), the viewer's entry, effective history,
/// attribution, tags, progress summary and next step.
///
/// # Errors
/// Unknown item.
pub async fn item_page(s: &ApiState, a: Actor, id: &str) -> ApiResult<ItemPageDto> {
    let item_id = parse_id(id, ItemId)?;
    // the page hears about its item while it is open, also a stub not in the library (DEC-490);
    // before the refresh is queued, so its event cannot come first; best effort (an unknown
    // item fails below)
    let _ = s.app.watch_item(a, item_id).await;
    // a refresh is queued only for an item a source of this instance answers for (B2)
    let known = |i: &domain::catalog::CatalogItem| source_known(&s.registry, i);
    let item = s.app.item_detail_where(item_id, None, &known).await?;
    let entry = s.app.entry(a, item_id).await?;
    // the title in the reader's title language (L5)
    let item = Box::pin(s.app.title_for(a.user_id, item)).await?;
    // the reader of an edition sees its page total and cover (issue #20)
    let (item, edition) = s.app.item_for_reader(item, entry.as_ref()).await?;
    let progress = s.app.history(a, item_id).await?;
    // the row from the entry and history already read (UX1-10)
    let state = match &entry {
        Some(e) => Some(crate::browse::item_state(
            s.app.entry_row(e.clone(), item.clone(), &progress).await?,
        )),
        None => None,
    };
    // an item outside the library has its first step too (OT-4), and the count of whole
    // passes is the page's alone (OT-7). A stored item of a kind this deployment switched
    // off has neither, and still has its page (as before the step was added)
    let kind = s.app.kind(&item.kind).ok();
    let completed = entry
        .as_ref()
        .is_some_and(|e| e.status.value.as_str() == domain::kind::Status::COMPLETED);
    let times = kind
        .as_ref()
        .map_or(0, |k| app::times(completed, k, &item, &progress));
    let times_at = kind
        .as_ref()
        .and_then(|k| app::pass_at(k, &item, &progress))
        .map(|t| t.wire());
    let first = kind.as_ref().filter(|_| entry.is_none()).map(|k| {
        let step = app::first_step(k, &item, &progress);
        crate::browse::next_step(&step, k.group, &item.kind)
    });
    let namespaces: BTreeSet<String> = item
        .external_ids
        .iter()
        .map(|e| e.namespace.clone())
        .chain(item.provenance.values().cloned())
        .collect();
    let sources = sources(s)
        .into_iter()
        .filter(|a| namespaces.contains(&a.connector))
        .collect();
    let episodes = episode_dates(s, a, &item).await?;
    let mut next_step = state.as_ref().map(|x| x.1.clone()).or(first);
    if let Some(step) = next_step.as_mut() {
        step.episode_title = episodes
            .iter()
            .find(|e| Some(e.season) == step.season && Some(e.episode) == step.episode)
            .and_then(|e| e.title.clone());
    }
    // who played, the scores, the winner and the duration of the item's plays (OT-11)
    let plays = s
        .app
        .item_plays(a, &progress)
        .await?
        .iter()
        .map(crate::browse::item_play)
        .collect();
    // every play counted (the "Plays" tab's strip), for a kind that is played
    let played = kind
        .as_ref()
        .is_some_and(|k| k.progress_model == domain::kind::ProgressModel::Sessions);
    let play_totals = if played {
        Some(crate::browse::play_totals(
            s.app.item_play_totals(a, item_id).await?,
        ))
    } else {
        None
    };
    Ok(ItemPageDto {
        item: dto::item_with(s, &item, edition.as_ref()).await,
        entry: entry.as_ref().map(dto::entry),
        progress: progress.iter().map(dto::progress).collect(),
        sources,
        details_editable: may_edit_items(s, a),
        details_sourced: source_known(&s.registry, &item),
        tags: state.as_ref().map(|x| x.2.clone()).unwrap_or_default(),
        summary: state.as_ref().map(|x| x.0.clone()),
        next_step,
        times,
        times_at,
        episode_views: episode_views(&progress),
        episodes,
        plays,
        play_totals,
        can_edit: may_edit_items(s, a),
        page_total_editable: may_edit_items(s, a) && s.app.takes_page_total(&item.kind),
        editions: s.app.takes_editions(&item.kind),
        own_titles: Box::pin(own_title_dtos(s, a, item_id)).await?,
        languages: view_languages(&progress),
        last_language: app::last_view_language(&progress),
        season_names: Box::pin(season_names(s, a, &item)).await?,
    })
}

/// The languages of the viewer's views (#22), most views first, then by code.
fn view_languages(progress: &[domain::progress::ProgressEvent]) -> Vec<String> {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for e in progress {
        if let Some(l) = &e.language {
            *counts.entry(l.clone()).or_default() += 1;
        }
    }
    let mut out: Vec<(String, usize)> = counts.into_iter().collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out.into_iter().map(|(l, _)| l).collect()
}

/// The named seasons of an item (#12 B), each in the viewer's title language, else the
/// original language, else any.
async fn season_names(
    s: &ApiState,
    a: Actor,
    item: &domain::catalog::CatalogItem,
) -> ApiResult<Vec<(u32, String)>> {
    let languages = s
        .app
        .name_languages(a.user_id, s.registry.language().as_deref(), item)
        .await?;
    let refs: Vec<&str> = languages.clone();
    Ok(s.app
        .repos
        .catalog
        .episode_seasons(item.id)
        .await
        .map_err(app::AppError::from)?
        .iter()
        .filter_map(|x| {
            let name = x
                .name_in(&refs)
                .or_else(|| x.names.values().map(|n| n.trim()).find(|n| !n.is_empty()))?;
            Some((x.season, name.to_string()))
        })
        .collect())
}

/// The item's episodes with their release dates and names, each name in the viewer's title
/// language, else the original one (issue #10).
async fn episode_dates(
    s: &ApiState,
    a: Actor,
    item: &domain::catalog::CatalogItem,
) -> ApiResult<Vec<contracts::EpisodeDateDto>> {
    let languages = s
        .app
        .name_languages(a.user_id, s.registry.language().as_deref(), item)
        .await?;
    Ok(s.app
        .catalog_episodes(item.id)
        .await?
        .into_iter()
        .map(|e| contracts::EpisodeDateDto {
            season: e.season,
            episode: e.number,
            air_date: e.air_date.map(|d| d.format("%Y-%m-%d").to_string()),
            title: e.title_in(&languages).map(str::to_string),
        })
        .collect())
}

/// The episodes seen more than once, with their views (issue #11).
fn episode_views(progress: &[domain::progress::ProgressEvent]) -> Vec<contracts::EpisodeViewsDto> {
    app::episode_view_counts(progress)
        .into_iter()
        .filter(|(_, views)| *views > 1)
        .map(|((season, episode), views)| contracts::EpisodeViewsDto {
            season,
            episode,
            views,
        })
        .collect()
}

/// May the actor correct data of a shared catalog item (the page total of a book)? Everybody
/// on a home instance; on a hosted one only admins, because the item is everybody's.
#[must_use]
pub fn may_edit_items(s: &ApiState, a: Actor) -> bool {
    a.is_admin() || !s.admin.as_ref().is_some_and(crate::admin::AdminApi::hosted)
}

/// Set the page total of a paged item; the value is marked as set by a person, so a refresh
/// from the source keeps it.
///
/// # Errors
/// `forbidden` for a member of a hosted instance; unknown item; a kind without pages; a
/// total outside 1 to 100000.
pub async fn set_page_count(
    s: &ApiState,
    a: Actor,
    item_id: &str,
    pages: u32,
) -> ApiResult<contracts::CatalogItemDto> {
    if !may_edit_items(s, a) {
        return Err(app::AppError::Forbidden.into());
    }
    let id = parse_id(item_id, ItemId)?;
    // a reader of an edition corrects that edition's pages, not the work's (issue #20, Q6)
    let entry = s.app.entry(a, id).await?;
    if let Some(edition) = entry.as_ref().and_then(|e| e.edition) {
        s.app.set_edition_pages(edition, pages).await?;
        let (item, edition) = s
            .app
            .item_for_reader(s.app.catalog_item(id).await?, entry.as_ref())
            .await?;
        return Ok(dto::item_with(s, &item, edition.as_ref()).await);
    }
    let item = s.app.set_item_page_count(id, pages).await?;
    Ok(dto::item(s, &item).await)
}

/// The kinds a search covers: one kind, the enabled kinds of one kind group (the palette's
/// scope segments, design.md 6.4), or every enabled kind.
fn search_kinds(s: &ApiState, kind: Option<String>, group: Option<&str>) -> ApiResult<Vec<String>> {
    if let Some(k) = kind {
        return Ok(vec![k]);
    }
    let Some(g) = group.filter(|g| !g.is_empty() && *g != "all") else {
        return Ok(s.default_kinds.clone());
    };
    let of_group: HashSet<String> = s
        .app
        .kinds
        .all()
        .iter()
        .filter(|d| d.group.as_str() == g)
        .map(|d| d.id.to_string())
        .collect();
    let kinds: Vec<String> = s
        .default_kinds
        .iter()
        .filter(|k| of_group.contains(*k))
        .cloned()
        .collect();
    if kinds.is_empty() {
        return Err(ApiError::bad_request("unknown kind group"));
    }
    Ok(kinds)
}

/// Local results now; connector results follow as `search.results` events. `group` limits
/// the search to one kind group (`all` or none: every enabled kind). `ui_language` is the
/// language the caller's page shows (from the browser), used for the sources when the member
/// left their language on automatic (OT-34, #4); `None`: the instance language.
///
/// # Errors
/// Empty query, unknown kind group.
pub async fn search(
    s: &ApiState,
    a: Actor,
    q: &str,
    kind: Option<String>,
    group: Option<String>,
    ui_language: Option<String>,
) -> ApiResult<SearchResponseDto> {
    let text = q.trim().to_string();
    if text.is_empty() {
        return Err(ApiError::bad_request("empty query"));
    }
    let kinds = search_kinds(s, kind, group.as_deref())?;
    let mut filters = Vec::new();
    if kinds.len() == 1 {
        filters.push(("kind".to_string(), kinds[0].clone()));
    }
    let hits = s
        .search
        .search(SearchQuery {
            index: "catalog".into(),
            text: text.clone(),
            viewer: a.user_id,
            filters,
            limit: 20,
        })
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "local search failed");
            vec![]
        });
    // the hits' items in one read, in the order of the hits (DEC-493); the items the
    // searcher's own titles name lead (#12 C: private, so not in the shared index)
    let own = own_title_hits(s, a, &text).await;
    let mut ids: Vec<ItemId> = own.iter().map(|t| t.item_id).collect();
    ids.dedup();
    for id in hits
        .iter()
        .filter_map(|h| uuid::Uuid::parse_str(&h.id).ok().map(ItemId))
    {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let mut found: std::collections::HashMap<ItemId, domain::catalog::CatalogItem> = s
        .app
        .repos
        .catalog
        .get_many(&ids)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "search hits unreadable");
            vec![]
        })
        .into_iter()
        .map(|i| (i.id, i))
        .collect();
    let mut ordered: Vec<domain::catalog::CatalogItem> =
        ids.iter().filter_map(|id| found.remove(id)).collect();
    // each title as the searcher reads it (L5)
    if let Err(e) = s.app.titles_for(a.user_id, &mut ordered).await {
        tracing::warn!(error = %e, "titles of the search hits unreadable");
    }
    let seasons = season_hits(s, a, &text, &ordered, &own).await;
    let mut items = Vec::with_capacity(ordered.len());
    for item in &ordered {
        items.push(dto::item(s, item).await);
    }
    // the local index filters by one kind only; a group is filtered here
    if group
        .as_deref()
        .is_some_and(|g| !g.is_empty() && g != "all")
    {
        items.retain(|i| kinds.contains(&i.kind));
    }
    let in_library = hits_in_library(s, a, &ids, &items).await;
    let search_id = uuid::Uuid::now_v7().to_string();
    let pending: Vec<String> = s
        .fanout
        .targets(&kinds)
        .into_iter()
        .map(|(c, _)| c)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let (skipped, groups_without_source) = crate::admin::search_reasons(s, a, &kinds);
    // nothing to ask: no credentials read, no task (DEC-493)
    if !pending.is_empty() {
        stream_connector_results(s, a, text, kinds, search_id.clone(), ui_language).await;
    }
    Ok(SearchResponseDto {
        search_id,
        items,
        in_library,
        pending,
        skipped,
        groups_without_source,
        seasons,
    })
}

/// The words of a search text, lower case.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Does `hay` hold every word of `query`?
fn holds_all(hay: &str, query: &[String]) -> bool {
    let hay = hay.to_lowercase();
    !query.is_empty() && query.iter().all(|w| hay.contains(w.as_str()))
}

/// The searcher's own titles (#12 C) that hold every word of the text.
async fn own_title_hits(s: &ApiState, a: Actor, text: &str) -> Vec<domain::catalog::UserTitle> {
    let query = words(text);
    s.app
        .all_own_titles(a)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "own titles unreadable");
            vec![]
        })
        .into_iter()
        .filter(|t| holds_all(&t.title, &query))
        .collect()
}

/// Seasons of the found shows the text names (#12 B): a season whose name, together with the
/// show's title, holds every word, and whose name holds at least one of them ("Pokemon Indigo
/// League", "Indigo League"); and the seasons the searcher's own matching titles stand for
/// (#12 C). Each is named in the searcher's title language when it has a name in it.
async fn season_hits(
    s: &ApiState,
    a: Actor,
    text: &str,
    items: &[domain::catalog::CatalogItem],
    own: &[domain::catalog::UserTitle],
) -> Vec<contracts::SeasonHitDto> {
    let query = words(text);
    let language = s.app.reader_language(a.user_id).await.ok().flatten();
    let mut out: Vec<contracts::SeasonHitDto> = Vec::new();
    for item in items.iter().take(5) {
        let Ok(seasons) = s.app.repos.catalog.episode_seasons(item.id).await else {
            continue;
        };
        for season in &seasons {
            let matched = season.names.values().find(|n| {
                let n = n.trim();
                !n.is_empty()
                    && words(n).iter().any(|w| query.contains(w))
                    && holds_all(
                        &format!(
                            "{} {} {n}",
                            item.title,
                            item.original_title.as_deref().unwrap_or_default()
                        ),
                        &query,
                    )
            });
            let own_season = own
                .iter()
                .any(|t| t.item_id == item.id && t.season == Some(season.season));
            if matched.is_none() && !own_season {
                continue;
            }
            let shown = language
                .as_deref()
                .and_then(|l| season.name_in(&[l]))
                .or(matched.map(String::as_str))
                .or_else(|| {
                    season
                        .names
                        .values()
                        .find(|n| !n.trim().is_empty())
                        .map(String::as_str)
                })
                .unwrap_or_default();
            out.push(contracts::SeasonHitDto {
                item_id: item.id.0.to_string(),
                season: season.season,
                name: shown.trim().to_string(),
            });
        }
    }
    out
}

/// The ids of the hits the searcher has in the library, in the order of the hits: one read
/// by `(user, items)`, none when nothing was found. A failed read names none (the search
/// still answers).
async fn hits_in_library(
    s: &ApiState,
    a: Actor,
    ids: &[ItemId],
    items: &[contracts::CatalogItemDto],
) -> Vec<String> {
    if items.is_empty() {
        return Vec::new();
    }
    let mine: HashSet<String> = s
        .app
        .repos
        .library
        .entries_for(a.user_id, ids)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "library entries of the search hits unreadable");
            vec![]
        })
        .into_iter()
        .map(|e| e.item_id.0.to_string())
        .collect();
    items
        .iter()
        .filter(|i| mine.contains(&i.id))
        .map(|i| i.id.clone())
        .collect()
}

/// The language a REST client asks for: the primary subtag (two or three letters, lower case)
/// of the `Accept-Language` entry with the highest weight; `None` without a usable one (the
/// instance language then applies). OT-34, #4.
#[must_use]
pub fn accept_language(headers: &axum::http::HeaderMap) -> Option<String> {
    let header = headers
        .get(axum::http::header::ACCEPT_LANGUAGE)?
        .to_str()
        .ok()?;
    let mut best: Option<(f32, String)> = None;
    for part in header.split(',') {
        let mut it = part.trim().split(';');
        let tag = it.next().unwrap_or_default().trim();
        let lang = tag
            .split('-')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let q: f32 = it
            .find_map(|p| p.trim().strip_prefix("q=").and_then(|q| q.parse().ok()))
            .unwrap_or(1.0);
        let usable = (2..=3).contains(&lang.len()) && lang.bytes().all(|b| b.is_ascii_lowercase());
        if usable && q > 0.0 && best.as_ref().is_none_or(|(w, _)| q > *w) {
            best = Some((q, lang));
        }
    }
    best.map(|(_, l)| l)
}

/// Ask the connectors in the background; each one's results go to the searching user as a
/// `search.results` event.
async fn stream_connector_results(
    s: &ApiState,
    a: Actor,
    text: String,
    kinds: Vec<String>,
    sid: String,
    ui_language: Option<String>,
) {
    // the member's own credentials (TheTVDB PIN) go with their search (design.md 4.1)
    // and their title language ("Language for titles and names", L5, amends DEC-858), else
    // the app language they chose; on automatic the language their page shows, else the
    // instance language (`None`; WD-2, LB-35, OT-34). REST `GET /search` answers the same.
    let language = match s.app.user(a.user_id).await {
        Ok(u) => u
            .chosen_content_language()
            .map(String::from)
            .or(u.locale)
            .or(ui_language),
        Err(e) => {
            tracing::warn!(error = %e, "member language unreadable");
            ui_language
        }
    };
    let user_keys = crate::admin::user_keys(s, a).await.with_language(language);
    let state = s.clone();
    tokio::spawn(async move {
        state
            .fanout
            .run_as(&user_keys, &text, &kinds, 20, |r| {
                let state = state.clone();
                let sid = sid.clone();
                async move {
                    let mut dtos = Vec::new();
                    // a stored item reads in the searcher's title language (L5)
                    let mut shown = r.items.clone();
                    if let Err(e) = state.app.titles_for(a.user_id, &mut shown).await {
                        tracing::warn!(error = %e, "titles of the source results unreadable");
                    }
                    for i in &shown {
                        // an ISBN result is that edition (issue #20, Q11)
                        let edition = r
                            .editions
                            .iter()
                            .find(|(id, _)| *id == i.id)
                            .map(|(_, e)| e);
                        dtos.push(dto::item_with(&state, i, edition).await);
                    }
                    let payload = SearchResultsEventDto {
                        search_id: sid,
                        connector: r.connector,
                        items: dtos,
                        error: r.error,
                    };
                    state
                        .publish(AppEvent {
                            topic: SEARCH_RESULTS.into(),
                            entity: None,
                            audience: vec![a.user_id],
                            payload: serde_json::to_value(payload).unwrap_or_default(),
                        })
                        .await;
                }
            })
            .await;
    });
}

#[must_use]
pub fn sources(s: &ApiState) -> Vec<AttributionDto> {
    s.registry
        .infos()
        .into_iter()
        .map(|i| AttributionDto {
            connector: i.id,
            name: i.name,
            text: i.attribution.text,
            url: i.attribution.url,
            licence: i.attribution.licence,
        })
        .collect()
}

/// One page of the library, most recently added first; `after` is the previous page's
/// `next` (keyset paging, DEC-416). The items are read in one batch.
///
/// # Errors
/// A malformed cursor (`bad_request`); storage errors.
pub async fn library(
    s: &ApiState,
    a: Actor,
    after: Option<&str>,
    limit: u32,
) -> ApiResult<contracts::LibraryPageDto> {
    let after = after.map(crate::browse::parse_cursor).transpose()?;
    let (entries, total, next) = s.app.library_page(a, after.as_ref(), limit).await?;
    let ids: Vec<ItemId> = entries.iter().map(|e| e.item_id).collect();
    let mut read = s
        .app
        .repos
        .catalog
        .get_many(&ids)
        .await
        .map_err(app::AppError::from)?;
    s.app.titles_for(a.user_id, &mut read).await?;
    let items: std::collections::HashMap<ItemId, domain::catalog::CatalogItem> =
        read.into_iter().map(|i| (i.id, i)).collect();
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        let Some(item) = items.get(&e.item_id) else {
            return Err(app::AppError::NotFound("catalog item").into());
        };
        out.push(LibraryItemDto {
            entry: dto::entry(&e),
            item: dto::item(s, item).await,
        });
    }
    Ok(contracts::LibraryPageDto {
        items: out,
        total,
        next: next.as_ref().map(app::ports::LibraryCursor::encode),
        limit: limit.clamp(1, app::App::MAX_PAGE),
    })
}

/// # Errors
/// Unknown item or a status the kind does not allow.
pub async fn add(
    s: &ApiState,
    a: Actor,
    item_id: &str,
    status: Option<String>,
) -> ApiResult<LibraryEntryDto> {
    let id = parse_id(item_id, ItemId)?;
    let e = s.app.add_to_library(a, id, status.map(Status::new)).await?;
    s.pin_cover(id).await;
    Ok(dto::entry(&e))
}

/// # Errors
/// Unknown item or a status the kind does not allow.
pub async fn set_status(
    s: &ApiState,
    a: Actor,
    item_id: &str,
    status: String,
) -> ApiResult<LibraryEntryDto> {
    let e = s
        .app
        .set_status(a, parse_id(item_id, ItemId)?, Status::new(status), None)
        .await?;
    Ok(dto::entry(&e))
}

/// # Errors
/// Rating out of range or unknown item.
pub async fn rate(
    s: &ApiState,
    a: Actor,
    item_id: &str,
    rating: Option<u8>,
) -> ApiResult<LibraryEntryDto> {
    let rating = rating
        .map(Rating::new)
        .transpose()
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let e = s
        .app
        .rate(a, parse_id(item_id, ItemId)?, rating, None)
        .await?;
    Ok(dto::entry(&e))
}

/// # Errors
/// Unknown item.
pub async fn progress(s: &ApiState, a: Actor, item_id: &str) -> ApiResult<Vec<ProgressEventDto>> {
    let events = s.app.progress(a, parse_id(item_id, ItemId)?).await?;
    Ok(events.iter().map(dto::progress).collect())
}

/// Clock skew allowed for a client timestamp ahead of the server (UX1-5).
pub const CLOCK_SKEW_MINUTES: i64 = 5;
/// Longest play: a week.
pub const MAX_PLAY_MINUTES: u32 = 7 * 24 * 60;
/// Longest play location, in characters.
pub const MAX_LOCATION_CHARS: usize = 200;

/// An optional RFC 3339 timestamp from a client: 400 if it does not parse, 422 `invalid` if
/// it lies more than [`CLOCK_SKEW_MINUTES`] after the server clock.
///
/// # Errors
/// As above.
pub(crate) fn client_time(
    s: &ApiState,
    field: &'static str,
    value: Option<&str>,
) -> ApiResult<Option<domain::Timestamp>> {
    let Some(v) = value else {
        return Ok(None);
    };
    let t = chrono::DateTime::parse_from_rfc3339(v)
        .map(|d| d.with_timezone(&chrono::Utc))
        .map_err(|_| ApiError::bad_request(format!("{field} must be RFC 3339")))?;
    if t > s.app.clock.now() + chrono::Duration::minutes(CLOCK_SKEW_MINUTES) {
        return Err(invalid(field, "lies in the future".into()));
    }
    Ok(Some(t))
}

fn invalid(field: &'static str, reason: String) -> ApiError {
    app::AppError::from(domain::DomainError::invalid(field, reason)).into()
}

fn check_len(field: &'static str, value: Option<&String>, max: usize) -> ApiResult<()> {
    if value.is_some_and(|v| v.chars().count() > max) {
        return Err(invalid(field, format!("longer than {max} characters")));
    }
    Ok(())
}

/// Log progress; with `with` (companion ids) a session with those companions and the user's
/// self-companion is logged as well ("watched with"). Replays with the same `client_op_id`
/// are no-ops.
///
/// # Errors
/// Invalid progress, ids or timestamps; unknown item or companions.
pub async fn log_progress(
    s: &ApiState,
    a: Actor,
    item_id: &str,
    b: NewProgressDto,
) -> ApiResult<ProgressEventDto> {
    let item_id = parse_id(item_id, ItemId)?;
    let progress: Progress = serde_json::from_value(b.progress)
        .map_err(|e| ApiError::bad_request(format!("progress: {e}")))?;
    let occurred_at = client_time(s, "occurred_at", b.occurred_at.as_deref())?;
    let op = b.client_op_id.map(|o| parse_id(&o, |u| u)).transpose()?;
    let e = if b.with.is_empty() {
        s.app
            .log_progress_in(a, item_id, (progress, occurred_at, op), None, b.language)
            .await?
    } else {
        let with = b
            .with
            .iter()
            .map(|c| parse_id(c, CompanionId))
            .collect::<ApiResult<Vec<_>>>()?;
        s.app
            .log_view_with_in(a, item_id, (progress, occurred_at, op), with, b.language)
            .await?
    };
    s.pin_cover(item_id).await;
    Ok(dto::progress(&e))
}

/// Log a play (sessions progress model) with players, scores and the winner; answers the
/// play's progress event.
///
/// # Errors
/// Bad ids or timestamp, foreign companions, a kind without plays.
pub async fn log_play(
    s: &ApiState,
    a: Actor,
    item_id: &str,
    b: contracts::NewPlayDto,
) -> ApiResult<ProgressEventDto> {
    let item_id = parse_id(item_id, ItemId)?;
    let mut players = Vec::new();
    for p in &b.players {
        let mut part = Participant::new(parse_id(&p.companion_id, CompanionId)?);
        part.score = p.score;
        part.winner = p.winner;
        players.push(part);
    }
    if players.is_empty() {
        players.push(Participant::new(
            s.app.user(a.user_id).await?.self_companion,
        ));
    }
    let mut play = app::NewSession::new(item_id, players);
    play.started_at = client_time(s, "started_at", b.started_at.as_deref())?;
    if b.duration_minutes.is_some_and(|m| m > MAX_PLAY_MINUTES) {
        return Err(invalid(
            "duration_minutes",
            format!("longer than {MAX_PLAY_MINUTES} minutes"),
        ));
    }
    check_len("location", b.location.as_ref(), MAX_LOCATION_CHARS)?;
    check_len("notes", b.notes.as_ref(), domain::review::MAX_REVIEW_CHARS)?;
    play.duration_minutes = b.duration_minutes;
    play.location = b.location.filter(|l| !l.trim().is_empty());
    play.notes = b.notes.filter(|n| !n.trim().is_empty());
    play.coop_outcome = match b.coop.as_deref() {
        None | Some("") => None,
        Some(word) => Some(
            domain::session::CoopOutcome::parse(word)
                .ok_or_else(|| ApiError::bad_request("coop must be `won`, `lost` or `none`"))?,
        ),
    };
    play.client_op_id = b.client_op_id.map(|o| parse_id(&o, |u| u)).transpose()?;
    play.game_group = b
        .game_group_id
        .as_deref()
        .filter(|g| !g.is_empty())
        .map(|g| parse_id(g, domain::ids::GameGroupId))
        .transpose()?;
    play.sheet = b.sheet.map(crate::sheets::sheet_input).transpose()?;
    let (_, e) = s.app.log_play(a, play).await?;
    s.pin_cover(item_id).await;
    Ok(dto::progress(&e))
}

/// # Errors
/// Storage errors.
pub async fn companions(s: &ApiState, a: Actor) -> ApiResult<Vec<CompanionDto>> {
    Ok(s.app
        .companions(a)
        .await?
        .iter()
        .map(dto::companion)
        .collect())
}

/// # Errors
/// Invalid name.
pub async fn create_companion(s: &ApiState, a: Actor, name: &str) -> ApiResult<CompanionDto> {
    Ok(dto::companion(&s.app.create_companion(a, name).await?))
}

/// A list as its owner sees it (with the public link of a link-shared list).
#[must_use]
pub fn list_dto(l: &List) -> ListDto {
    ListDto {
        id: l.id.0.to_string(),
        name: l.name.clone(),
        description: l.description.clone(),
        visibility: l.visibility.choice().as_str().into(),
        item_ids: l.items.iter().map(|i| i.item_id.0.to_string()).collect(),
        share_path: match &l.visibility {
            Visibility::Link { token } => Some(crate::sharing::shared_list_path(token)),
            _ => None,
        },
    }
}

/// # Errors
/// Storage errors.
pub async fn lists(s: &ApiState, a: Actor) -> ApiResult<Vec<ListDto>> {
    Ok(s.app.lists(a).await?.iter().map(list_dto).collect())
}

/// # Errors
/// Invalid name.
pub async fn create_list(s: &ApiState, a: Actor, name: &str) -> ApiResult<ListDto> {
    let l = s
        .app
        .create_list(a, name, None, Visibility::Private)
        .await?;
    Ok(list_dto(&l))
}

/// # Errors
/// Unknown list or item, or not the owner.
pub async fn add_to_list(
    s: &ApiState,
    a: Actor,
    list_id: &str,
    item_id: &str,
) -> ApiResult<ListDto> {
    let l = s
        .app
        .add_to_list(
            a,
            parse_id(list_id, ListId)?,
            parse_id(item_id, ItemId)?,
            None,
        )
        .await?;
    s.pin_cover(
        l.items
            .last()
            .map_or(ItemId(uuid::Uuid::nil()), |i| i.item_id),
    )
    .await;
    Ok(list_dto(&l))
}

/// The user's library as rows of the generic format, with the lists each entry is on. The
/// history is the effective one: an undone log and its undo event are not in the file (the
/// import refuses the undo type, review OT2E-8, DEC-593).
async fn export_rows(s: &ApiState, a: Actor) -> ApiResult<Vec<importers::ImportRow>> {
    let lists = s.app.lists(a).await?;
    let mut rows = Vec::new();
    for e in s.app.library(a).await? {
        let item = s.app.catalog_item(e.item_id).await?;
        let history = s
            .app
            .history(a, e.item_id)
            .await?
            .into_iter()
            // a play is written once, as its session record (#40); the import logs it from
            // there, with the session it belongs to
            .filter(|p| !matches!(p.progress, Progress::Session { .. }))
            .map(|p| importers::row::HistoryEntry {
                date: p.occurred_at.wire(),
                // with the language of the view, when set (#22): a 1.1 build reads the
                // progress and passes the key over
                progress: serde_json::to_value(&p.progress).ok().map(|mut v| {
                    if let (Some(l), Some(o)) = (&p.language, v.as_object_mut()) {
                        o.insert("language".into(), serde_json::Value::String(l.clone()));
                    }
                    v
                }),
                // the event's own id (#40): a session of the archive names its view by it,
                // and the import keys the event by it instead of its position (R3-12)
                event_id: Some(p.id.0.to_string()),
            })
            .collect();
        // only an address a person typed: a source's cover comes back from the source
        let cover_url = item
            .cover_url
            .filter(|_| item.provenance.get("cover_url").map(String::as_str) == Some(USER));
        // the edition the entry names, with its ids and what a person reads of it (#20)
        let edition = s
            .app
            .entry_edition(Some(&e))
            .await?
            .map(|ed| importers::RowEdition {
                id: Some(ed.id.0.to_string()),
                openlibrary: ed.external_id("openlibrary").map(String::from),
                isbn13: ed.external_id(app::EDITION_ISBN).map(String::from),
                format: Some(ed.format.as_str().into()),
                publisher: ed.publisher().map(String::from),
                year: ed.year,
                pages: ed.pages,
                title: ed.title.clone(),
            });
        rows.push(importers::ImportRow {
            cover_url,
            edition,
            earlier_passes: u32::from(e.earlier_passes),
            source_id: e.id.0.to_string(),
            kind: e.kind.to_string(),
            title: item.title,
            year: item.year,
            external_ids: item
                .external_ids
                .into_iter()
                .map(|x| (x.namespace, x.value))
                .collect(),
            status: Some(e.status.value.as_str().to_string()),
            rating: e.rating.value.map(Rating::value),
            notes: e.notes.value,
            history,
            lists: lists
                .iter()
                .filter(|l| l.items.iter().any(|i| i.item_id == e.item_id))
                .map(|l| l.name.clone())
                .collect(),
        });
    }
    Ok(rows)
}

/// The user's complete personal archive in the generic format, version 2 (JSON Lines,
/// importable again; #40): the header, the person's People, goals, the entry rows with
/// their tags and review, the lists in their order, and the sessions.
///
/// # Errors
/// Storage errors.
pub async fn export(s: &ApiState, a: Actor) -> ApiResult<String> {
    use importers::archive::Record;
    fn line(out: &mut String, v: &impl serde::Serialize) {
        out.push_str(&serde_json::to_string(v).unwrap_or_default());
        out.push('\n');
    }
    let rows = export_rows(s, a).await?;
    let archive = crate::archive::collect(s, a, &rows).await?;
    let mut out = importers::generic::header_line();
    out.push('\n');
    for p in archive.people {
        line(&mut out, &Record::Person(p));
    }
    for g in archive.goals {
        line(&mut out, &Record::Goal(g));
    }
    for row in rows {
        let mut v = serde_json::to_value(&row).unwrap_or_default();
        if let (Some(e), Some(o)) = (archive.entries.get(&row.source_id), v.as_object_mut())
            && let Ok(serde_json::Value::Object(extra)) = serde_json::to_value(e)
        {
            o.extend(extra);
        }
        line(&mut out, &v);
    }
    for l in archive.lists {
        line(&mut out, &Record::List(l));
    }
    for sheet in archive.sheets {
        line(&mut out, &Record::ScoreSheet(sheet));
    }
    for session in archive.sessions {
        line(&mut out, &Record::Session(session));
    }
    Ok(out)
}

/// The user's library as generic CSV (importable again; keeps finished dates only).
///
/// # Errors
/// Storage errors.
pub async fn export_csv(s: &ApiState, a: Actor) -> ApiResult<String> {
    Ok(importers::generic::csv_text(&export_rows(s, a).await?))
}

fn importer(s: &ApiState) -> ApiResult<&std::sync::Arc<importers::Importer>> {
    s.importer.as_ref().ok_or_else(|| {
        ApiError::new(
            axum::http::StatusCode::NOT_FOUND,
            "not_found",
            "imports are not enabled",
        )
    })
}

pub(crate) fn import_error(e: importers::ImportError) -> ApiError {
    use axum::http::StatusCode;
    match e {
        importers::ImportError::UnknownFormat(f) => {
            ApiError::bad_request(format!("unknown import format `{f}`"))
        }
        importers::ImportError::Unknown(_) => {
            ApiError::new(StatusCode::NOT_FOUND, "not_found", "import not found")
        }
        importers::ImportError::UnknownRow(_) => {
            ApiError::new(StatusCode::NOT_FOUND, "not_found", "no such unmatched row")
        }
        importers::ImportError::Forbidden => {
            ApiError::new(StatusCode::FORBIDDEN, "forbidden", "forbidden")
        }
        importers::ImportError::Conflict { code, message } => {
            ApiError::new(StatusCode::CONFLICT, code, message)
        }
        importers::ImportError::App(a) => a.into(),
        other => {
            let msg = other.to_string();
            if msg.contains("UploadQuota") {
                ApiError::new(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "quota",
                    "upload quota exceeded",
                )
            } else {
                tracing::error!(error = %msg, "import failed");
                ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "internal error",
                )
            }
        }
    }
}

/// The record as the imports page reads it (`contracts::imports::ImportDto`), without the
/// internal storage key of the file and the owner id (UX3-26).
pub(crate) fn record(r: &importers::ImportRecord) -> serde_json::Value {
    let mut v = serde_json::to_value(r).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("source_key");
        o.remove("user_id");
    }
    v
}

/// Queue an import of `bytes` in `format`.
///
/// # Errors
/// Unknown format, quota.
pub async fn start_import(
    s: &ApiState,
    a: Actor,
    format: &str,
    bytes: Vec<u8>,
    (dry_run, create_people): (bool, bool),
) -> ApiResult<serde_json::Value> {
    let r = importer(s)?
        .start_with(a, format, bytes, dry_run, create_people)
        .await
        .map_err(import_error)?;
    Ok(record(&r))
}

/// # Errors
/// Unknown import or not the owner.
pub async fn import_status(s: &ApiState, a: Actor, id: &str) -> ApiResult<serde_json::Value> {
    let id = parse_id(id, |u| u)?;
    let r = importer(s)?.status(a, id).await.map_err(import_error)?;
    Ok(record(&r))
}

/// Imports listed on the imports page.
pub const IMPORTS_LISTED: u32 = 20;

/// The user's imports, newest first (reports, previews and unmatched rows).
///
/// # Errors
/// Storage errors.
pub async fn imports(s: &ApiState, a: Actor) -> ApiResult<Vec<serde_json::Value>> {
    let list = importer(s)?
        .list(a, IMPORTS_LISTED)
        .await
        .map_err(import_error)?;
    Ok(list.iter().map(record).collect())
}

/// Run an import's file again for real (after a dry run, or as a retry).
///
/// # Errors
/// Unknown import or not the owner.
pub async fn rerun_import(
    s: &ApiState,
    a: Actor,
    id: &str,
    create_people: Option<bool>,
) -> ApiResult<serde_json::Value> {
    let id = parse_id(id, |u| u)?;
    let imp = importer(s)?;
    let r = match create_people {
        Some(c) => imp.rerun_with(a, id, c).await,
        // a retry keeps the choice of the import it repeats
        None => imp.rerun(a, id).await,
    }
    .map_err(import_error)?;
    Ok(record(&r))
}

/// Ask a running import to stop at its next checkpoint.
///
/// # Errors
/// Unknown import, not the owner, finished (409 `import_finished`).
pub async fn cancel_import(s: &ApiState, a: Actor, id: &str) -> ApiResult<serde_json::Value> {
    let id = parse_id(id, |u| u)?;
    let r = importer(s)?.cancel(a, id).await.map_err(import_error)?;
    Ok(record(&r))
}

/// Match an unmatched row with a catalog item and import it.
///
/// # Errors
/// Unknown import, row or item; a dry run or another kind (409).
pub async fn match_import_row(
    s: &ApiState,
    a: Actor,
    id: &str,
    source_id: &str,
    item_id: &str,
) -> ApiResult<serde_json::Value> {
    let id = parse_id(id, |u| u)?;
    let item = parse_id(item_id, ItemId)?;
    let r = importer(s)?
        .match_row(a, id, source_id, item)
        .await
        .map_err(import_error)?;
    Ok(record(&r))
}

/// The actor's own titles of an item (#12 C).
async fn own_title_dtos(
    s: &ApiState,
    a: Actor,
    item: ItemId,
) -> ApiResult<Vec<contracts::OwnTitleDto>> {
    Ok(s.app
        .own_titles(a, item)
        .await?
        .into_iter()
        .map(|t| contracts::OwnTitleDto {
            title: t.title,
            season: t.season,
        })
        .collect())
}

/// Add an own "also known as" title (#12 C); answers every own title of the item.
///
/// # Errors
/// Bad id, unknown item, an empty or too long title, a season the item does not have.
pub async fn add_own_title(
    s: &ApiState,
    a: Actor,
    item_id: &str,
    b: contracts::OwnTitleDto,
) -> ApiResult<Vec<contracts::OwnTitleDto>> {
    let id = parse_id(item_id, ItemId)?;
    s.app.add_own_title(a, id, &b.title, b.season).await?;
    own_title_dtos(s, a, id).await
}

/// Remove an own title (#12 C); answers the ones left.
///
/// # Errors
/// Bad id; storage errors.
pub async fn remove_own_title(
    s: &ApiState,
    a: Actor,
    item_id: &str,
    title: &str,
) -> ApiResult<Vec<contracts::OwnTitleDto>> {
    let id = parse_id(item_id, ItemId)?;
    s.app.remove_own_title(a, id, title).await?;
    own_title_dtos(s, a, id).await
}
