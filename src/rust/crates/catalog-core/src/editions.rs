//! Editions of books from the sources (issue #20): the edition list of a work for the
//! picker, one edition by an id of it (`cli editions match`), and a connector's edition as
//! the data the app stores.

use std::sync::Arc;

use app::NewEdition;
use app::ports::{HttpFetch, Lane};
use domain::catalog::{CatalogItem, ExternalId};

use crate::connector::Ctx;
use crate::model::{Capability, ConnectorError, DetailsRequest, EditionSnapshot};
use crate::registry::Registry;

/// A connector's edition as the data `App::store_edition` takes.
#[must_use]
pub fn new_edition(s: &EditionSnapshot) -> NewEdition {
    NewEdition {
        source: s.connector.clone(),
        external_ids: s.external_ids.clone(),
        title: s.title.clone(),
        subtitle: s.subtitle.clone(),
        edition_name: s.edition_name.clone(),
        format: Some(s.format),
        format_text: s.format_text.clone(),
        publishers: s.publishers.clone(),
        published: s.published.clone(),
        year: s.year,
        pages: s.pages,
        pages_from: s.pages_from.clone(),
        language: s.language.clone(),
        cover_url: s.cover_url.clone(),
    }
}

/// The editions of `item` from the first enabled source with [`Capability::Editions`] that
/// knows it (an external id in its namespace), with that source's id. `None`: no source of
/// this instance lists editions of it (an item entered by hand, a source switched off).
///
/// # Errors
/// What the source answers (unreachable, rate limited, not found).
pub async fn work_editions(
    registry: &Registry,
    http: Arc<dyn HttpFetch>,
    item: &CatalogItem,
    lane: Lane,
) -> Result<Option<(String, Vec<EditionSnapshot>)>, ConnectorError> {
    let ctx = Ctx::new(http, lane);
    for c in registry.for_kind(item.kind.as_str(), Capability::Editions) {
        let id = c.info().id.clone();
        let (Some(editions), Some(ext)) = (
            c.as_editions(),
            item.external_ids.iter().find(|e| e.namespace == id),
        ) else {
            continue;
        };
        let req = DetailsRequest {
            kind: item.kind.to_string(),
            id: ext.value.clone(),
            language: None,
        };
        return Ok(Some((id, editions.editions(&ctx, &req).await?)));
    }
    Ok(None)
}

/// One edition of a book of `kind` by an id of it: an `isbn` asks every enabled source with
/// [`Capability::Editions`] in turn, a source's own id asks that source. `None` when none
/// holds it.
///
/// # Errors
/// What the last asked source answers when none holds it and one failed.
pub async fn edition_by_id(
    registry: &Registry,
    http: Arc<dyn HttpFetch>,
    kind: &str,
    id: &ExternalId,
    lane: Lane,
) -> Result<Option<EditionSnapshot>, ConnectorError> {
    let ctx = Ctx::new(http, lane);
    let mut failed = None;
    for c in registry.for_kind(kind, Capability::Editions) {
        if id.namespace != "isbn" && id.namespace != c.info().id {
            continue;
        }
        let Some(editions) = c.as_editions() else {
            continue;
        };
        let req = DetailsRequest {
            kind: kind.into(),
            id: id.value.clone(),
            language: None,
        };
        match editions.edition(&ctx, &req).await {
            Ok(Some(e)) => return Ok(Some(e)),
            Ok(None) => {}
            Err(e) => failed = Some(e),
        }
    }
    failed.map_or(Ok(None), Err)
}
