//! Lists with an order, Coming up, the calendar feed and For you (package H: #29, #30, #39),
//! shared by the REST handlers and the web app's server functions.

use std::collections::HashSet;

use app::ports::{Lane, ReleaseWhat};
use app::{HOME_DAYS, HOME_ROWS, PAGE_DAYS, UpcomingRow};
use catalog_core::{Capability, Ctx, DetailsRequest};
use contracts::{
    AddListDto, AddedDto, CalendarFeedDto, CatalogItemDto, ForYouDto, ForYouRowDto, ListDto,
    NextInOrderDto, SuggestionDto, TakeDto, TakenDto, UpcomingDto, UpcomingRowDto,
};
use domain::catalog::CatalogItem;
use domain::ids::{ItemId, ListId};
use domain::list::{ListFile, parse_file_id};
use domain::user::Actor;

use crate::error::{ApiError, ApiResult};
use crate::ops::{list_dto, parse_id};
use crate::{ApiState, dto};

/// Rows of a list file the import asks the sources about when no stored item matches.
pub const MAX_IMPORT_LOOKUPS: usize = 50;
/// Rows of the "For you" block on Home.
pub const HOME_FOR_YOU: usize = 3;

fn item_ids(ids: &[String]) -> ApiResult<Vec<ItemId>> {
    ids.iter().map(|i| parse_id(i, ItemId)).collect()
}

/// The item as the reader reads it (DEC-955), as a DTO.
pub(crate) async fn titled_item(s: &ApiState, a: Actor, id: ItemId) -> ApiResult<CatalogItemDto> {
    let item = s
        .app
        .title_for(a.user_id, s.app.catalog_item(id).await?)
        .await?;
    Ok(dto::item(s, &item).await)
}

pub(crate) async fn titled_items(
    s: &ApiState,
    a: Actor,
    ids: &[ItemId],
) -> ApiResult<Vec<CatalogItemDto>> {
    let mut items: Vec<CatalogItem> = s
        .app
        .repos
        .catalog
        .get_many(ids)
        .await
        .map_err(app::AppError::from)?;
    s.app.titles_for(a.user_id, &mut items).await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(i) = items.iter().find(|i| i.id == *id) {
            out.push(dto::item(s, i).await);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- lists (#29)

/// "Add to my library" as a checklist: the ticked items (absent: every item) as Planned.
///
/// # Errors
/// Unknown list, not visible, an invalid id or an item not on the list.
pub async fn add_list_to_library(
    s: &ApiState,
    a: Actor,
    id: &str,
    b: Option<AddListDto>,
) -> ApiResult<AddedDto> {
    let only = b
        .and_then(|b| b.item_ids)
        .map(|i| item_ids(&i))
        .transpose()?;
    let (added, already) = s
        .app
        .add_list_to_library(a, parse_id(id, ListId)?, only.as_deref())
        .await?;
    Ok(AddedDto { added, already })
}

/// [`add_list_to_library`] for a link-shared list.
///
/// # Errors
/// Unknown or revoked token, an invalid id or an item not on the list.
pub async fn add_shared_to_library(
    s: &ApiState,
    a: Actor,
    token: &str,
    b: Option<AddListDto>,
) -> ApiResult<AddedDto> {
    let only = b
        .and_then(|b| b.item_ids)
        .map(|i| item_ids(&i))
        .transpose()?;
    let (added, already) = s
        .app
        .add_shared_list_to_library(a, token, only.as_deref())
        .await?;
    Ok(AddedDto { added, already })
}

/// Mark an item of the caller's list optional or not.
///
/// # Errors
/// Not the owner or the item is not on the list.
pub async fn set_optional(
    s: &ApiState,
    a: Actor,
    id: &str,
    item: &str,
    optional: bool,
) -> ApiResult<ListDto> {
    let l = s
        .app
        .set_list_item_optional(a, parse_id(id, ListId)?, parse_id(item, ItemId)?, optional)
        .await?;
    Ok(list_dto(&l))
}

/// "Save to my lists".
///
/// # Errors
/// Unknown list or not visible to the caller.
pub async fn copy_list(s: &ApiState, a: Actor, id: &str) -> ApiResult<ListDto> {
    Ok(list_dto(&s.app.copy_list(a, parse_id(id, ListId)?).await?))
}

/// "Save to my lists" from the page of a link-shared list.
///
/// # Errors
/// Unknown or revoked token.
pub async fn copy_shared_list(s: &ApiState, a: Actor, token: &str) -> ApiResult<ListDto> {
    Ok(list_dto(&s.app.copy_shared_list(a, token).await?))
}

/// Take the ticked differences from the original into the caller's copy.
///
/// # Errors
/// Not the owner, no copy, the original cannot be read, or an invalid id.
pub async fn take(s: &ApiState, a: Actor, id: &str, b: TakeDto) -> ApiResult<TakenDto> {
    let (_, added, removed) = s
        .app
        .take_from_origin(
            a,
            parse_id(id, ListId)?,
            &item_ids(&b.add)?,
            &item_ids(&b.remove)?,
        )
        .await?;
    Ok(TakenDto { added, removed })
}

/// A list the caller may read as a `list-export` file.
///
/// # Errors
/// Unknown list or not visible to the caller.
pub async fn export_list(s: &ApiState, a: Actor, id: &str) -> ApiResult<ListFile> {
    let l = s.app.list(a, parse_id(id, ListId)?).await?;
    Ok(s.app.list_file(&l).await?)
}

/// [`export_list`] for a link-shared list.
///
/// # Errors
/// Unknown or revoked token.
pub async fn export_shared_list(s: &ApiState, token: &str) -> ApiResult<ListFile> {
    let l = s.app.list_by_token(token).await?;
    Ok(s.app.list_file(&l).await?)
}

/// "Import list": rows no stored item matches are first asked of the source their id names
/// (at most [`MAX_IMPORT_LOOKUPS`], details only); what is still unknown stays on the list
/// as unresolved.
///
/// # Errors
/// Not a list file, written by a newer version, or an invalid name.
pub async fn import_list(s: &ApiState, a: Actor, file: ListFile) -> ApiResult<ListDto> {
    file.check().map_err(app::AppError::from)?;
    let registry = s.fanout.registry();
    let mut ctx = Ctx::new(s.fanout.http(), Lane::Interactive);
    ctx.user = Some(a.user_id);
    let mut asked = 0;
    for row in &file.items {
        if asked >= MAX_IMPORT_LOOKUPS {
            break;
        }
        if s.app.item_for_file_row(row).await?.is_some() {
            continue;
        }
        for ext in row.ids.iter().filter_map(|i| parse_file_id(i)) {
            let Some(source) = registry
                .for_kind(&row.kind, Capability::Details)
                .into_iter()
                .find(|c| c.info().id == ext.namespace)
            else {
                continue;
            };
            let Some(details) = source.as_details() else {
                continue;
            };
            asked += 1;
            let req = DetailsRequest {
                kind: row.kind.clone(),
                id: ext.value.clone(),
                language: registry.language(),
            };
            match details.details(&ctx, &req).await {
                Ok(snap) => {
                    if let Some(new) = catalog_core::search::new_item(&snap) {
                        s.app.ensure_catalog_item(new).await?;
                    }
                }
                Err(e) => {
                    tracing::info!(source = %ext.namespace, error = %e, "list file row not found");
                }
            }
            break;
        }
    }
    Ok(list_dto(&s.app.import_list_file(a, &file).await?))
}

/// Remove an unresolved row of an imported list.
///
/// # Errors
/// Not the owner or no such row.
pub async fn remove_unresolved(
    s: &ApiState,
    a: Actor,
    id: &str,
    index: usize,
) -> ApiResult<ListDto> {
    Ok(list_dto(
        &s.app
            .remove_unresolved(a, parse_id(id, ListId)?, index)
            .await?,
    ))
}

/// "Make a list of this series" on a movie of a TMDB collection.
///
/// # Errors
/// Unknown item, a movie of no series, or the source failed (`source_unavailable`, 503).
pub async fn series_list(s: &ApiState, a: Actor, item: &str) -> ApiResult<ListDto> {
    let l = catalog_core::series::list_from_collection(
        &s.app,
        s.fanout.registry(),
        s.fanout.http(),
        a,
        parse_id(item, ItemId)?,
    )
    .await
    .map_err(|e| match e {
        catalog_core::series::SeriesError::App(e) => ApiError::from(e),
        catalog_core::series::SeriesError::Source(why) => {
            tracing::warn!(error = %why, "series list");
            ApiError::new(
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                "source_unavailable",
                "the series could not be fetched; try again later",
            )
        }
    })?;
    Ok(list_dto(&l))
}

// ---------------------------------------------------------------- coming up (#30)

async fn upcoming_row(s: &ApiState, r: &UpcomingRow) -> UpcomingRowDto {
    let (what, season, episode) = match r.what {
        ReleaseWhat::Episode { season, number } => ("episode", Some(season), Some(number)),
        ReleaseWhat::Season { season } => ("season", Some(season), None),
        ReleaseWhat::Item => ("release", None, None),
    };
    UpcomingRowDto {
        date: r.date.format("%Y-%m-%d").to_string(),
        item: dto::item(s, &r.item).await,
        what: what.into(),
        season,
        episode,
        last_episode: r.last_episode,
        count: r.count,
        episode_name: r.episode_name.clone(),
    }
}

/// "Coming up" on Home: the next 7 days, at most 5 rows.
///
/// # Errors
/// Storage errors.
pub async fn coming_up(s: &ApiState, a: Actor) -> ApiResult<Vec<UpcomingRowDto>> {
    let mut out = Vec::new();
    for r in s.app.upcoming(a, HOME_DAYS).await?.iter().take(HOME_ROWS) {
        out.push(upcoming_row(s, r).await);
    }
    Ok(out)
}

/// The Upcoming page: the next `days` (1..=90, default 90).
///
/// # Errors
/// Storage errors.
pub async fn upcoming(s: &ApiState, a: Actor, days: Option<u32>) -> ApiResult<UpcomingDto> {
    let days = days.unwrap_or(PAGE_DAYS).clamp(1, PAGE_DAYS);
    let mut rows = Vec::new();
    for r in &s.app.upcoming(a, days).await? {
        rows.push(upcoming_row(s, r).await);
    }
    let zone = s.app.user_zone(a.user_id).await?;
    Ok(UpcomingDto {
        rows,
        today: zone
            .local(s.app.clock.now())
            .date()
            .format("%Y-%m-%d")
            .to_string(),
        feed_since: s
            .app
            .repos
            .plan
            .calendar_feed_since(a.user_id)
            .await
            .map_err(app::AppError::from)?
            .map(|t| t.to_rfc3339()),
        episode_notices: episode_notices(s, a).await?,
    })
}

/// The public path of a feed address.
#[must_use]
pub fn calendar_path(token: &str) -> String {
    format!("/api/v1/calendar/{token}.ics")
}

/// A new secret feed address for the caller (#39); an earlier one stops working. Only its
/// hash is kept, so the address is shown this once.
///
/// # Errors
/// Storage errors.
pub async fn new_calendar_feed(s: &ApiState, a: Actor) -> ApiResult<CalendarFeedDto> {
    let token = s.app.ids.new_token();
    s.app
        .repos
        .plan
        .set_calendar_feed(
            a.user_id,
            Some(&s.app.ids.hash_token(&token)),
            s.app.clock.now(),
        )
        .await
        .map_err(app::AppError::from)?;
    Ok(CalendarFeedDto {
        url: format!(
            "{}{}",
            s.public_url.trim_end_matches('/'),
            calendar_path(&token)
        ),
    })
}

/// Turn the caller's feed off.
///
/// # Errors
/// Storage errors.
pub async fn delete_calendar_feed(s: &ApiState, a: Actor) -> ApiResult<()> {
    s.app
        .repos
        .plan
        .set_calendar_feed(a.user_id, None, s.app.clock.now())
        .await
        .map_err(app::AppError::from)?;
    Ok(())
}

/// The feed of a secret address: the person's Upcoming items of the next 90 days as
/// iCalendar, no session needed. `None`: no such address.
///
/// # Errors
/// Storage errors.
pub async fn calendar_feed(s: &ApiState, token: &str) -> ApiResult<Option<String>> {
    let token = token.strip_suffix(".ics").unwrap_or(token);
    let Some(user) = s
        .app
        .repos
        .plan
        .calendar_feed_user(&s.app.ids.hash_token(token))
        .await
        .map_err(app::AppError::from)?
    else {
        return Ok(None);
    };
    let actor = Actor {
        user_id: user,
        role: s.app.user(user).await?.role,
    };
    let rows = s.app.upcoming(actor, PAGE_DAYS).await?;
    let product = s
        .naming
        .api_title
        .strip_suffix(" API")
        .unwrap_or(&s.naming.api_title)
        .to_string();
    Ok(Some(crate::ical::calendar(
        &product,
        s.public_url.trim_end_matches('/'),
        &rows,
        s.app.clock.now(),
    )))
}

// ---------------------------------------------------------------- for you (T7)

/// The For you page: "Next in order", "Because you rated" (stored by the job; nothing is
/// asked while the page loads), and what the person said no to.
///
/// # Errors
/// Storage errors.
pub async fn for_you(s: &ApiState, a: Actor) -> ApiResult<ForYouDto> {
    let dismissed: Vec<ItemId> = s
        .app
        .repos
        .plan
        .dismissed(a.user_id)
        .await
        .map_err(app::AppError::from)?;
    let skip: HashSet<ItemId> = dismissed.iter().copied().collect();
    let mut next_in_order = Vec::new();
    for n in s.app.next_in_order(a, &skip).await? {
        next_in_order.push(NextInOrderDto {
            list_id: n.list_id.0.to_string(),
            list_name: n.list_name,
            item: titled_item(s, a, n.item).await?,
        });
    }
    let mut because = Vec::new();
    for g in s.app.suggestions_for(a, &skip).await? {
        because.push(SuggestionDto {
            item: titled_item(s, a, g.item).await?,
            seed_id: g.seed.0.to_string(),
            seed_title: titled_item(s, a, g.seed).await?.title,
            seed_rating: g.seed_rating.div_ceil(10),
        });
    }
    Ok(ForYouDto {
        next_in_order,
        because,
        dismissed: titled_items(s, a, &dismissed).await?,
    })
}

/// The "For you" block on Home: up to [`HOME_FOR_YOU`] rows, "Next in order" first.
///
/// # Errors
/// Storage errors.
pub async fn for_you_rows(s: &ApiState, a: Actor) -> ApiResult<Vec<ForYouRowDto>> {
    let page = for_you(s, a).await?;
    let mut rows: Vec<ForYouRowDto> = page
        .next_in_order
        .into_iter()
        .map(|n| ForYouRowDto {
            item: n.item,
            reason: "next_in_order".into(),
            from: n.list_name,
            rating: None,
        })
        .collect();
    rows.extend(page.because.into_iter().map(|g| ForYouRowDto {
        item: g.item,
        reason: "because".into(),
        from: g.seed_title,
        rating: Some(g.seed_rating),
    }));
    rows.truncate(HOME_FOR_YOU);
    Ok(rows)
}

/// "Not interested" (`true`) or its undo (`false`).
///
/// # Errors
/// An invalid id or storage errors.
pub async fn set_dismissed(s: &ApiState, a: Actor, item: &str, dismissed: bool) -> ApiResult<()> {
    let item = parse_id(item, ItemId)?;
    s.app.catalog_item(item).await?;
    s.app
        .repos
        .plan
        .set_dismissed(a.user_id, item, dismissed, s.app.clock.now())
        .await
        .map_err(app::AppError::from)?;
    Ok(())
}

// ---------------------------------------------------------------- "new episode" on or off

const EPISODE_EVENT: &str = "release.episode";

/// Does "new episode" reach the caller (no own disabled subscription for it, DEC-962)?
///
/// # Errors
/// Storage errors.
pub async fn episode_notices(s: &ApiState, a: Actor) -> ApiResult<bool> {
    let Some(n) = &s.notify else {
        return Ok(true);
    };
    let own = n
        .engine
        .store()
        .subscriptions(a.user_id)
        .await
        .map_err(ApiError::from)?;
    Ok(!own
        .iter()
        .any(|x| !x.enabled && notify::plan::event_matches(&x.event, EPISODE_EVENT)))
}

/// Turn "new episode" off (an own disabled subscription for the event, which also stops its
/// channels) or on again (the own rule is enabled again, or removed when it sent to no
/// channel).
///
/// # Errors
/// Storage errors; 503 without notifications.
pub async fn set_episode_notices(s: &ApiState, a: Actor, on: bool) -> ApiResult<bool> {
    let Some(n) = &s.notify else {
        return Err(ApiError::new(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            "notifications_unavailable",
            "notifications are not available",
        ));
    };
    let store = n.engine.store();
    let own = store
        .subscriptions(a.user_id)
        .await
        .map_err(ApiError::from)?;
    let mine = own.iter().find(|x| x.event == EPISODE_EVENT).cloned();
    match (on, mine) {
        (false, Some(mut x)) => {
            x.enabled = false;
            store.put_subscription(&x).await.map_err(ApiError::from)?;
        }
        (false, None) => {
            let zone = s
                .app
                .user(a.user_id)
                .await?
                .time_zone
                .unwrap_or_else(|| "UTC".into());
            store
                .put_subscription(&notify::model::Subscription {
                    id: s.app.ids.new_id(),
                    user: Some(a.user_id),
                    event: EPISODE_EVENT.into(),
                    filter: notify::model::Filter::default(),
                    targets: notify::model::Targets::Only(Vec::new()),
                    mode: notify::model::DeliveryMode::Immediate,
                    quiet_hours: None,
                    timezone: zone,
                    rate_limit_per_hour: None,
                    enabled: false,
                    locked: false,
                })
                .await
                .map_err(ApiError::from)?;
        }
        (true, Some(x)) if !x.enabled => {
            if matches!(&x.targets, notify::model::Targets::Only(ids) if ids.is_empty()) {
                store
                    .delete_subscription(x.id)
                    .await
                    .map_err(ApiError::from)?;
            } else {
                let mut x = x;
                x.enabled = true;
                store.put_subscription(&x).await.map_err(ApiError::from)?;
            }
        }
        _ => {}
    }
    episode_notices(s, a).await
}
