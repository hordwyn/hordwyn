//! Background refresh of one catalog item (the job behind stale-while-revalidate, D-6.1).

use app::ports::Lane;
use app::{App, AppError, CatalogRefresh};
use domain::ids::ItemId;

use crate::connector::Ctx;
use crate::merge::{FieldPriority, merge};
use crate::model::{Capability, DetailsRequest, EpisodesRequest};
use crate::registry::Registry;

/// Seconds an item stays fresh after a successful refresh.
pub const FRESH_FOR_SECS: i64 = 7 * 24 * 3600;
/// Seconds before a failed refresh is retried.
pub const RETRY_FAILED_SECS: i64 = 3600;

/// Does a source of this instance answer for the item: a registered connector that gives
/// details for the item's kind and in whose namespace the item holds an external id. The
/// connector's key and switch do not matter (a source without its key still owns its
/// items; their refresh fails and is retried as before). Without such a source no refresh
/// is queued or recorded for the item (B2) and its details may be edited by hand
/// (v1-manual, "Edit details").
#[must_use]
pub fn source_known(registry: &Registry, item: &domain::catalog::CatalogItem) -> bool {
    registry.infos().iter().any(|info| {
        info.capabilities.contains(&Capability::Details)
            && info.kinds.iter().any(|k| k == item.kind.as_str())
            && item.external_ids.iter().any(|e| e.namespace == info.id)
    })
}

/// Fetch details from every connector that knows the item (by external id in its
/// namespace), merge, store, publish `entity.updated`. An item no source answers for
/// ([`source_known`]) is left untouched.
///
/// # Errors
/// Unknown item or storage errors. Connector failures are recorded on the item instead.
pub async fn refresh_item(
    app: &App,
    registry: &Registry,
    http: std::sync::Arc<dyn app::ports::HttpFetch>,
    lane: Lane,
    id: ItemId,
) -> Result<(), AppError> {
    let item = app.catalog_item(id).await?;
    if !source_known(registry, &item) {
        // nobody to ask (entered by hand, a title-only stub of an import, ids of sources this
        // instance does not have): the item stays as it is. It used to be marked failed
        // and retried every hour (v1-plan.md 7, B2)
        return Ok(());
    }
    let ctx = Ctx::new(http, lane);
    let mut snapshots = Vec::new();
    let connectors = registry.for_kind(item.kind.as_str(), Capability::Details);
    for c in &connectors {
        let info = c.info();
        let Some(ext) = item.external_ids.iter().find(|e| e.namespace == info.id) else {
            continue;
        };
        let Some(details) = c.as_details() else {
            continue;
        };
        let req = DetailsRequest {
            kind: item.kind.to_string(),
            id: ext.value.clone(),
            // the item is shared by every member: the instance language (WD-2, LB-35)
            language: registry.language(),
        };
        match details.details(&ctx, &req).await {
            Ok(s) => snapshots.push(s),
            Err(e) => {
                tracing::warn!(connector = %info.id, item = %id, error = %e, "details failed");
            }
        }
    }
    let priority = FieldPriority {
        default: connectors.iter().map(|c| c.info().id.clone()).collect(),
        ..FieldPriority::default()
    };
    match merge(&snapshots, &priority) {
        Some(m) => {
            // the titles in other languages and the alternative titles of each source that
            // gives them replace what it gave before (L5, #12 A, review G-2)
            for s in &snapshots {
                let gives_titles = connectors.iter().any(|c| {
                    c.info().id == s.connector
                        && c.info().capabilities.contains(&Capability::Translations)
                });
                if gives_titles {
                    app.store_item_titles(id, &s.connector, &s.titles).await?;
                }
            }
            let item = app
                .apply_catalog_refresh(
                    id,
                    CatalogRefresh {
                        title: m.title,
                        original_title: m.original_title,
                        year: m.year,
                        description: m.description,
                        attributes: m.attributes,
                        external_ids: m.external_ids,
                        cover_url: m.cover_url,
                        provenance: m.provenance,
                        fresh_for_secs: FRESH_FOR_SECS,
                        popularity: m.popularity,
                    },
                )
                .await?;
            // per-episode dates follow on the background lane (WP4-7)
            if episode_source(registry, &item).is_some() {
                let languages = app.title_languages(registry.language().as_deref()).await?;
                app.queue_episode_refresh(id, &languages).await?;
            }
        }
        None => {
            app.mark_catalog_refresh_failed(id, RETRY_FAILED_SECS)
                .await?;
        }
    }
    Ok(())
}

/// The connector that answers for an item's episodes: the one that supplied its season
/// list (provenance `attributes.seasons`), else the first in priority order, as long as it
/// knows the item (an external id in its namespace) and has [`Capability::Episodes`].
fn episode_source(
    registry: &Registry,
    item: &domain::catalog::CatalogItem,
) -> Option<(std::sync::Arc<dyn crate::Connector>, String)> {
    let usable: Vec<_> = registry
        .for_kind(item.kind.as_str(), Capability::Episodes)
        .into_iter()
        .filter_map(|c| {
            let ext = item
                .external_ids
                .iter()
                .find(|e| e.namespace == c.info().id)?
                .value
                .clone();
            Some((c, ext))
        })
        .collect();
    let seasons_from = item.provenance.get("attributes.seasons");
    let pick = usable
        .iter()
        .position(|(c, _)| Some(&c.info().id) == seasons_from)
        .unwrap_or(0);
    usable.into_iter().nth(pick)
}

/// `catalog.episodes`: ask the item's episode source for every season that needs it
/// ([`App::seasons_to_fetch`]: new, changed, with episodes still to air, without names in a
/// language in use, or older than five months), once per language the names are asked in
/// (the show's original language and every member's title language, DEC-887), and store the
/// answers. The first answer gives the dates; a language that fails is asked again next time.
/// A season every language fails for is logged and left as it was. Returns the number of
/// seasons whose stored episodes changed.
///
/// Safe to run twice (#32): the stored seasons are replaced by what the source answers, so a
/// second run stores the same rows (or asks nothing, when the first left nothing due).
///
/// # Errors
/// Unknown item or storage errors.
pub async fn refresh_episodes(
    app: &App,
    registry: &Registry,
    http: std::sync::Arc<dyn app::ports::HttpFetch>,
    lane: Lane,
    id: ItemId,
) -> Result<usize, AppError> {
    let item = app.catalog_item(id).await?;
    let Some((connector, ext)) = episode_source(registry, &item) else {
        return Ok(0);
    };
    let Some(source) = connector.as_episodes() else {
        return Ok(0);
    };
    let ctx = Ctx::new(http, lane);
    let mut fetched = Vec::new();
    let members = app.title_languages(registry.language().as_deref()).await?;
    // without any language (no member, no instance or original language): the dates alone
    let languages: Vec<Option<String>> = match app::episode_languages(&item, &members) {
        l if l.is_empty() => vec![None],
        l => l.into_iter().map(Some).collect(),
    };
    // whether this run leaves nothing due: every season asked for was stored, in every
    // language (R3-02 part 2: the sweep then forgets the show's misses)
    let to_fetch = app.seasons_to_fetch(id, &members).await?;
    let mut settled = !to_fetch.is_empty();
    for key in to_fetch {
        let mut answers: Vec<(Option<String>, Vec<domain::catalog::CatalogEpisode>)> = Vec::new();
        let mut names: std::collections::BTreeMap<String, String> =
            std::collections::BTreeMap::new();
        for language in &languages {
            let req = EpisodesRequest {
                kind: item.kind.to_string(),
                id: ext.clone(),
                season: key.number,
                language: language.clone(),
            };
            match source.season(&ctx, &req).await {
                Ok(answer) => {
                    if let (Some(l), Some(name)) = (language, answer.name) {
                        names.insert(l.clone(), name);
                    }
                    answers.push((language.clone(), answer.episodes));
                }
                Err(e) => {
                    tracing::warn!(connector = %connector.info().id, item = %id, season = req.season, language = ?language, error = %e, "season episodes failed");
                }
            }
        }
        // the dates of the first answer with episodes (a source without a translation in a
        // language answers none: asked, no names)
        settled &= answers.len() == languages.len();
        let Some(base) = answers.iter().position(|(_, eps)| !eps.is_empty()) else {
            settled = false;
            continue;
        };
        let mut episodes = answers[base].1.clone();
        for e in &mut episodes {
            for (language, eps) in &answers {
                let name = eps
                    .iter()
                    .find(|x| x.number == e.number)
                    .zip(language.as_ref())
                    .and_then(|(x, l)| Some((l, x.titles.get(l)?)));
                if let Some((language, name)) = name {
                    e.titles.insert(language.clone(), name.clone());
                }
            }
        }
        fetched.push(app::SeasonFetch {
            key,
            connector: connector.info().id.clone(),
            episodes,
            languages: answers.into_iter().filter_map(|(l, _)| l).collect(),
            wanted: Some(languages.iter().flatten().cloned().collect()),
            names,
        });
    }
    let changed = app.store_episodes(id, &fetched).await?;
    if settled {
        app.episodes_settled(id).await?;
    }
    Ok(changed)
}

/// Episode names sweep: library shows whose names are due are queued per run.
pub const EPISODE_NAMES_JOB: &str = "catalog.episode_names";
/// Shows queued per run of [`EPISODE_NAMES_JOB`] (hourly): the background lane and each
/// source's rate limit pace the fetches (DEC-889).
pub const EPISODE_NAMES_BATCH: u32 = 50;

/// [`EPISODE_NAMES_JOB`]: queue `catalog.episodes` for the library shows whose names in a
/// language in use are missing or older than five months (after the upgrade to 1.1.0: every
/// library show, the longest unfetched first). Returns the items queued.
///
/// # Errors
/// Storage errors.
pub async fn queue_due_episode_names(
    app: &App,
    registry: &Registry,
) -> Result<Vec<ItemId>, AppError> {
    let languages = app.title_languages(registry.language().as_deref()).await?;
    app.episode_names_due(&languages, EPISODE_NAMES_BATCH).await
}
