//! "Because you rated" (#30 T7, DEC-964): what a source recommends for a person's highest
//! rated movies and shows, fetched by a job and stored, never while a page loads (review
//! H-2). Only the item's id goes to the source, never a rating or the library.

use std::collections::HashSet;
use std::sync::Arc;

use app::ports::{HttpFetch, Lane, Suggestion};
use app::{App, AppError};
use domain::ids::{ItemId, UserId};

use crate::connector::Ctx;
use crate::model::{Capability, DetailsRequest};
use crate::registry::Registry;
use crate::search::new_item;

pub use app::{SUGGEST_JOB, SUGGEST_KINDS as KINDS, SUGGEST_MIN_RATING as MIN_RATING};
/// Seeds per person: their highest rated movies and shows.
pub const MAX_SEEDS: usize = 10;
/// Suggestions kept per seed and per person.
pub const PER_SEED: usize = 6;
pub const MAX_SUGGESTIONS: usize = 30;

/// A title and year to tell the same show from two sources apart (review X-5: a show in
/// the library through `TheTVDB` has no TMDB id).
fn same_work_key(kind: &str, title: &str, year: Option<i32>) -> (String, String, Option<i32>) {
    (kind.to_string(), title.trim().to_lowercase(), year)
}

/// Refresh the stored suggestions of `user`: for each seed (rating of [`MIN_RATING`] or
/// more, a movie or show a recommending source knows, highest first), ask the source and
/// keep what is new to the person: not in their library (by item, or by kind, title and
/// year when the library item came from another source), not dismissed, not suggested for
/// an earlier seed. The recommended titles become catalog items as search results do. A
/// seed the source fails for is skipped. Replaces every stored suggestion of the person;
/// safe to run twice (#32: the second run stores the same rows). Returns how many it kept.
///
/// # Errors
/// Storage errors.
pub async fn refresh_suggestions(
    app: &App,
    registry: &Registry,
    http: Arc<dyn HttpFetch>,
    user: UserId,
) -> Result<usize, AppError> {
    let entries = app.repos.library.by_user(user).await?;
    let ids: Vec<ItemId> = entries.iter().map(|e| e.item_id).collect();
    let items = app.repos.catalog.get_many(&ids).await?;
    let in_library: HashSet<ItemId> = ids.iter().copied().collect();
    let titles: HashSet<_> = items
        .iter()
        .flat_map(|i| {
            [Some(&i.title), i.original_title.as_ref()]
                .into_iter()
                .flatten()
                .map(|t| same_work_key(i.kind.as_str(), t, i.year))
        })
        .collect();
    let dismissed: HashSet<ItemId> = app.repos.plan.dismissed(user).await?.into_iter().collect();
    let mut seeds: Vec<(u8, domain::Timestamp, &domain::catalog::CatalogItem)> = entries
        .iter()
        .filter_map(|e| {
            let rating = e.rating.value.map(domain::library::Rating::value)?;
            let item = items.iter().find(|i| i.id == e.item_id)?;
            (rating >= MIN_RATING && KINDS.contains(&item.kind.as_str()))
                .then_some((rating, e.added_at, item))
        })
        .collect();
    seeds.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let ctx = Ctx::new(http, Lane::BackgroundRefresh);
    let mut kept: Vec<Suggestion> = Vec::new();
    let mut asked = 0;
    for (rating, _, seed) in seeds {
        if asked == MAX_SEEDS || kept.len() >= MAX_SUGGESTIONS {
            break;
        }
        let source = registry
            .for_kind(seed.kind.as_str(), Capability::Recommendations)
            .into_iter()
            .find_map(|c| {
                let ext = seed
                    .external_ids
                    .iter()
                    .find(|e| e.namespace == c.info().id)?;
                Some((c, ext.value.clone()))
            });
        let Some((source, id)) = source else {
            continue;
        };
        let Some(recommend) = source.as_recommendations() else {
            continue;
        };
        asked += 1;
        let req = DetailsRequest {
            kind: seed.kind.to_string(),
            id,
            language: registry.language(),
        };
        let recs = match recommend.recommendations(&ctx, &req).await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(connector = %source.info().id, item = %seed.id, error = %e, "recommendations failed");
                continue;
            }
        };
        let mut from_seed = 0;
        for snap in recs {
            if from_seed == PER_SEED || kept.len() >= MAX_SUGGESTIONS {
                break;
            }
            if titles.contains(&same_work_key(&snap.kind, &snap.title, snap.year)) {
                continue;
            }
            let Some(new) = new_item(&snap) else {
                continue;
            };
            let item = match app.ensure_catalog_item(new).await {
                Ok(i) => i,
                Err(e) => {
                    tracing::warn!(error = %e, "recommended title rejected");
                    continue;
                }
            };
            if item.id == seed.id
                || in_library.contains(&item.id)
                || dismissed.contains(&item.id)
                || kept.iter().any(|k| k.item == item.id)
            {
                continue;
            }
            kept.push(Suggestion {
                item: item.id,
                seed: seed.id,
                seed_rating: rating,
                rank: u32::try_from(kept.len()).unwrap_or(u32::MAX),
                fetched_at: app.clock.now(),
            });
            from_seed += 1;
        }
    }
    app.repos.plan.put_suggestions(user, &kept).await?;
    Ok(kept.len())
}

/// [`SUGGEST_JOB`] for everybody: each person with a rated movie or show (failures of one
/// person are logged, the others go on). Returns the people refreshed.
///
/// # Errors
/// Storage errors listing the people.
pub async fn refresh_all(
    app: &App,
    registry: &Registry,
    http: Arc<dyn HttpFetch>,
) -> Result<usize, AppError> {
    let mut done = 0;
    for u in app.repos.users.list().await? {
        let rated = app
            .repos
            .library
            .by_user(u.id)
            .await?
            .iter()
            .any(|e| e.rating.value.is_some_and(|r| r.value() >= MIN_RATING));
        if !rated {
            continue;
        }
        match refresh_suggestions(app, registry, http.clone(), u.id).await {
            Ok(_) => done += 1,
            Err(e) => tracing::warn!(user = %u.id, error = %e, "suggestions failed"),
        }
    }
    Ok(done)
}
