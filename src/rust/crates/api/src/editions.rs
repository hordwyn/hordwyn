//! Editions of a book (issue #20): the picker's list and the reader's pick, shared by the
//! REST handlers and the web app's server functions.

use app::ports::Lane;
use app::{EditionChoice, ManualEdition};
use catalog_core::EditionSnapshot;
use catalog_core::editions::{new_edition, work_editions};
use contracts::{EditionDto, EditionListDto, EntryEditionDto, ExternalIdDto, SetEditionDto};
use domain::catalog::ExternalId;
use domain::edition::{Edition, EditionFormat};
use domain::ids::{EditionId, ItemId};
use domain::user::Actor;

use crate::error::ApiResult;
use crate::ops::{may_edit_items, parse_id};
use crate::{ApiError, ApiState, dto};

/// An edition a source lists (not stored yet).
fn listed(s: &EditionSnapshot) -> EditionDto {
    EditionDto {
        id: None,
        source_id: s
            .external_ids
            .iter()
            .find(|x| x.namespace == s.connector)
            .map(|x| ExternalIdDto {
                namespace: x.namespace.clone(),
                value: x.value.clone(),
            }),
        title: s.title.clone(),
        subtitle: s.subtitle.clone(),
        edition_name: s.edition_name.clone(),
        format: s.format.as_str().into(),
        publishers: s.publishers.clone(),
        published: s.published.clone(),
        year: s.year,
        pages: s.pages,
        pages_from: s.pages_from.clone(),
        language: s.language.clone(),
        isbn13: s
            .external_ids
            .iter()
            .find(|x| x.namespace == app::EDITION_ISBN)
            .map(|x| x.value.clone()),
        cover_url: s.cover_url.clone(),
    }
}

/// The editions of a book a reader can pick (Q12): the stored ones (picked by somebody,
/// entered by hand) and those its source lists, readable formats only (an audiobook is its
/// own kind, Q3), newest first. The source's list comes through the HTTP cache (a week).
///
/// # Errors
/// Unknown item; a kind without editions. A source that cannot be asked is reported in
/// `error`, with the stored editions listed all the same.
pub async fn item_editions(s: &ApiState, a: Actor, item_id: &str) -> ApiResult<EditionListDto> {
    let _ = a;
    let id = parse_id(item_id, ItemId)?;
    let item = s.app.catalog_item(id).await?;
    if !s.app.takes_editions(&item.kind) {
        return Err(ApiError::bad_request("this kind has no editions"));
    }
    let stored = s.app.stored_editions(id).await?;
    let mut out: Vec<EditionDto> = stored
        .iter()
        .filter(|e| e.format.readable())
        .map(dto::edition)
        .collect();
    let known = |snap: &EditionSnapshot| {
        stored
            .iter()
            .any(|e: &Edition| e.external_ids.iter().any(|x| snap.external_ids.contains(x)))
    };
    let (source, error) = match work_editions(
        s.fanout.registry(),
        s.fanout.http(),
        &item,
        Lane::Interactive,
    )
    .await
    {
        Ok(Some((source, list))) => {
            out.extend(
                list.iter()
                    .filter(|e| e.format.readable() && !known(e))
                    .map(listed),
            );
            (Some(source), None)
        }
        Ok(None) => (None, None),
        Err(e) => {
            tracing::debug!(item = %id, error = %e, "edition list unreadable");
            (None, Some(e.to_string()))
        }
    };
    // newest first, undated last; then by title and id for a stable order
    out.sort_by(|x, y| {
        y.year
            .cmp(&x.year)
            .then_with(|| x.title.cmp(&y.title))
            .then_with(|| x.id.cmp(&y.id))
    });
    Ok(EditionListDto {
        editions: out,
        source,
        error,
    })
}

/// What the body of `PUT /library/{item}/edition` picks.
async fn choice(s: &ApiState, item: ItemId, body: SetEditionDto) -> ApiResult<EditionChoice> {
    let picks = usize::from(body.edition.is_some())
        + usize::from(body.source_id.is_some())
        + usize::from(body.manual.is_some());
    if picks > 1 {
        return Err(ApiError::bad_request(
            "one of edition, source_id and manual at most",
        ));
    }
    if let Some(e) = body.edition {
        return Ok(EditionChoice::Stored(parse_id(&e, EditionId)?));
    }
    if let Some(src) = body.source_id {
        let ext = ExternalId::new(src.namespace, src.value);
        if let Some(stored) = s.app.edition_at_source(&ext).await? {
            return Ok(EditionChoice::Stored(stored.id));
        }
        let work = s.app.catalog_item(item).await?;
        let list = work_editions(
            s.fanout.registry(),
            s.fanout.http(),
            &work,
            Lane::Interactive,
        )
        .await
        .map_err(|e| ApiError::from(app::AppError::Conflict(format!("the source: {e}"))))?;
        let found = list
            .and_then(|(_, l)| l.into_iter().find(|e| e.external_ids.contains(&ext)))
            .ok_or(app::AppError::NotFound("edition"))?;
        return Ok(EditionChoice::Source(Box::new(new_edition(&found))));
    }
    if let Some(m) = body.manual {
        return Ok(EditionChoice::Manual(ManualEdition {
            format: m
                .format
                .as_deref()
                .map(EditionFormat::parse)
                .transpose()
                .map_err(app::AppError::from)?,
            publisher: m.publisher,
            year: m.year,
            pages: m.pages,
            isbn: m.isbn,
        }));
    }
    Ok(EditionChoice::None)
}

/// Set, change or clear the edition of the actor's entry of a book (Q8), adding the book
/// to the library when needed; with `continue_page` the page to go on from in the new
/// edition (Q7).
///
/// # Errors
/// Unknown item or edition, a kind without editions, an audio edition, an edition of
/// another book, a page outside the new edition, a source that cannot be asked.
pub async fn set_edition(
    s: &ApiState,
    a: Actor,
    item_id: &str,
    body: SetEditionDto,
) -> ApiResult<EntryEditionDto> {
    let id = parse_id(item_id, ItemId)?;
    let continue_page = body.continue_page;
    let choice = choice(s, id, body).await?;
    let (entry, edition) = s.app.set_edition(a, id, choice, continue_page).await?;
    s.pin_cover(id).await;
    Ok(EntryEditionDto {
        entry: dto::entry(&entry),
        edition: edition.as_ref().map(dto::edition),
    })
}

/// Correct the page total of a stored edition (shared, like a work's; Q6).
///
/// # Errors
/// `forbidden` for a member of a hosted instance; unknown edition; a total outside 1 to
/// 100000.
pub async fn set_edition_pages(
    s: &ApiState,
    a: Actor,
    edition_id: &str,
    pages: u32,
) -> ApiResult<EditionDto> {
    if !may_edit_items(s, a) {
        return Err(app::AppError::Forbidden.into());
    }
    let e = s
        .app
        .set_edition_pages(parse_id(edition_id, EditionId)?, pages)
        .await?;
    Ok(dto::edition(&e))
}
