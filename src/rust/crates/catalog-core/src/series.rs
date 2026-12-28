//! "Make a list of this series" (#29 T4, DEC-960): the film series of a movie (a TMDB
//! collection) as a numbered list of the person's own, in release order.

use std::sync::Arc;

use app::ports::{HttpFetch, Lane, NewJob};
use app::{App, AppError, NewList, REFRESH_JOB};
use domain::DomainError;
use domain::ids::ItemId;
use domain::list::{List, ListOrigin};
use domain::user::Actor;

use crate::connector::Ctx;
use crate::model::{Capability, Snapshot};
use crate::registry::Registry;
use crate::search::new_item;

/// Why a series list was not made.
#[derive(Debug, thiserror::Error)]
pub enum SeriesError {
    #[error(transparent)]
    App(#[from] AppError),
    /// The source failed or could not be asked (the person may try again).
    #[error("the series could not be fetched: {0}")]
    Source(String),
}

impl From<DomainError> for SeriesError {
    fn from(e: DomainError) -> Self {
        Self::App(e.into())
    }
}

/// The release date of a part, as its snapshot gives it.
fn release_date(s: &Snapshot) -> Option<chrono::NaiveDate> {
    s.attributes
        .get("release_date")
        .and_then(|v| v.as_str())
        .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
}

/// Parts in release order; parts without a date go last, in the source's order.
#[must_use]
pub fn release_order(mut parts: Vec<Snapshot>) -> Vec<Snapshot> {
    parts.sort_by_key(|p| (release_date(p).is_none(), release_date(p)));
    parts
}

/// Make the actor's numbered list of the series `item` belongs to: the series is fetched
/// once (an action of the person, never a page load), its parts become catalog items (in no
/// library until somebody adds them; their details follow with a refresh on the background
/// lane, review H-3) and the list holds them in release order, undated parts last. A list
/// the actor made of the same series already is returned as it is.
///
/// # Errors
/// Unknown item, a movie of no series, no source that knows the series, or the source
/// failed.
pub async fn list_from_collection(
    app: &App,
    registry: &Registry,
    http: Arc<dyn HttpFetch>,
    actor: Actor,
    item: ItemId,
) -> Result<List, SeriesError> {
    let item = app.catalog_item(item).await?;
    let collection = item
        .attributes
        .get("collection")
        .and_then(|c| c.get("id"))
        .and_then(|v| v.as_str())
        .map(String::from)
        .ok_or_else(|| DomainError::invalid("item", "this movie belongs to no series"))?;
    if let Some(list) = app.collection_list(actor, &collection).await? {
        return Ok(list);
    }
    let source = registry
        .for_kind(item.kind.as_str(), Capability::Collections)
        .into_iter()
        .find(|c| c.info().id == "tmdb" && item.external_ids.iter().any(|e| e.namespace == "tmdb"))
        .ok_or_else(|| DomainError::invalid("item", "no source answers for this series"))?;
    let Some(series) = source.as_collections() else {
        return Err(DomainError::invalid("item", "no source answers for this series").into());
    };
    let mut ctx = Ctx::new(http, Lane::Interactive);
    ctx.user = Some(actor.user_id);
    let answer = series
        .collection(&ctx, &collection, registry.language())
        .await
        .map_err(|e| SeriesError::Source(e.to_string()))?;
    let mut items = Vec::new();
    for part in release_order(answer.parts) {
        let Some(new) = new_item(&part) else {
            continue;
        };
        let stored = app.ensure_catalog_item(new).await?;
        // the details (release date, runtime, covers) follow; the queue holds one per item
        let _ = app
            .jobs
            .enqueue(NewJob {
                lane: Lane::BackgroundRefresh,
                kind: REFRESH_JOB.into(),
                payload: serde_json::json!({ "item_id": stored.id }),
                dedupe_key: Some(format!("{REFRESH_JOB}:{}", stored.id)),
                priority: 0,
                run_at: None,
            })
            .await;
        items.push((stored.id, None, false));
    }
    Ok(app
        .create_list_with(
            actor,
            NewList {
                name: answer.name,
                description: None,
                numbered: true,
                origin: Some(ListOrigin::TmdbCollection { id: collection }),
                items,
                unresolved: Vec::new(),
            },
        )
        .await?)
}
