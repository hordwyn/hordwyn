//! REST routes of package H (#29, #30, #39): lists with an order, Coming up, the calendar
//! feed and For you. Handlers only call `crate::planning`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, RETRY_AFTER};
use axum::response::{IntoResponse, Response};
use contracts::{
    AddListDto, AddedDto, CalendarFeedDto, EpisodeNoticesDto, ForYouDto, ListDto, OptionalDto,
    TakeDto, TakenDto, UpcomingDto,
};
use domain::list::ListFile;
use serde::Deserialize;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::error::ApiResult;
use crate::planning;
use crate::{ApiState, Authed};

pub(crate) fn routes() -> OpenApiRouter<ApiState> {
    OpenApiRouter::new()
        .routes(routes!(add_list_to_library))
        .routes(routes!(add_shared_to_library))
        .routes(routes!(set_optional))
        .routes(routes!(copy_list))
        .routes(routes!(copy_shared_list))
        .routes(routes!(take))
        .routes(routes!(export_list))
        .routes(routes!(export_shared_list))
        .routes(routes!(import_list))
        .routes(routes!(remove_unresolved))
        .routes(routes!(series_list))
        .routes(routes!(upcoming))
        .routes(routes!(new_calendar_feed, delete_calendar_feed))
        .routes(routes!(calendar_feed))
        .routes(routes!(for_you))
        .routes(routes!(dismiss, undismiss))
        .routes(routes!(set_episode_notices))
}

/// The optional checklist body: none (or blank) means every item.
fn checklist(body: &[u8]) -> ApiResult<Option<AddListDto>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    serde_json::from_slice(body)
        .map(Some)
        .map_err(|e| crate::error::ApiError::bad_request(format!("invalid body: {e}")))
}

/// "Add to my library" as a checklist: the ticked items; no body (or `item_ids: null`):
/// every item. Added items are Planned.
#[utoipa::path(post, path = "/lists/{id}/library", tag = "lists", params(("id" = String, Path)),
    request_body(content = Option<AddListDto>),
    responses((status = 200, body = AddedDto), (status = 422, body = contracts::ErrorDto)))]
async fn add_list_to_library(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult<Json<AddedDto>> {
    Ok(Json(
        planning::add_list_to_library(&s, a, &id, checklist(&body)?).await?,
    ))
}

/// [`add_list_to_library`] from the public page of a link-shared list.
#[utoipa::path(post, path = "/shared/lists/{token}/library", tag = "sharing",
    params(("token" = String, Path)), request_body(content = Option<AddListDto>),
    responses((status = 200, body = AddedDto), (status = 404, body = contracts::ErrorDto)))]
async fn add_shared_to_library(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(token): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult<Json<AddedDto>> {
    Ok(Json(
        planning::add_shared_to_library(&s, a, &token, checklist(&body)?).await?,
    ))
}

/// Mark an item optional (left unticked when the list is added to a library) or not.
#[utoipa::path(put, path = "/lists/{id}/items/{item_id}/optional", tag = "lists",
    params(("id" = String, Path), ("item_id" = String, Path)), request_body = OptionalDto,
    responses((status = 200, body = ListDto)))]
async fn set_optional(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path((id, item)): Path<(String, String)>,
    Json(b): Json<OptionalDto>,
) -> ApiResult<Json<ListDto>> {
    Ok(Json(
        planning::set_optional(&s, a, &id, &item, b.optional).await?,
    ))
}

/// "Save to my lists": a private copy that remembers its origin.
#[utoipa::path(post, path = "/lists/{id}/copy", tag = "lists", params(("id" = String, Path)),
    responses((status = 200, body = ListDto), (status = 403, body = contracts::ErrorDto)))]
async fn copy_list(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<ListDto>> {
    Ok(Json(planning::copy_list(&s, a, &id).await?))
}

/// "Save to my lists" from the page of a link-shared list.
#[utoipa::path(post, path = "/shared/lists/{token}/copy", tag = "sharing",
    params(("token" = String, Path)),
    responses((status = 200, body = ListDto), (status = 404, body = contracts::ErrorDto)))]
async fn copy_shared_list(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(token): Path<String>,
) -> ApiResult<Json<ListDto>> {
    Ok(Json(planning::copy_shared_list(&s, a, &token).await?))
}

/// Take the ticked differences from the original into the caller's copy.
#[utoipa::path(post, path = "/lists/{id}/take", tag = "lists", params(("id" = String, Path)),
    request_body = TakeDto, responses((status = 200, body = TakenDto)))]
async fn take(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
    Json(b): Json<TakeDto>,
) -> ApiResult<Json<TakenDto>> {
    Ok(Json(planning::take(&s, a, &id, b).await?))
}

fn file_response(file: &ListFile) -> Response {
    let name: String = file
        .name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let disposition = format!(
        "attachment; filename=\"list-{}.json\"",
        name.trim_matches('-')
    );
    (
        [
            (CONTENT_TYPE, "application/json".to_string()),
            (CONTENT_DISPOSITION, disposition),
        ],
        Json(file),
    )
        .into_response()
}

/// A list the caller may read as a `list-export` file (version 1).
#[utoipa::path(get, path = "/lists/{id}/export", tag = "lists", params(("id" = String, Path)),
    responses((status = 200, description = "a list-export file")))]
async fn export_list(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(file_response(&planning::export_list(&s, a, &id).await?))
}

/// A link-shared list as a `list-export` file; no account needed.
#[utoipa::path(get, path = "/shared/lists/{token}/export", tag = "sharing",
    params(("token" = String, Path)),
    responses((status = 200, description = "a list-export file"), (status = 404, body = contracts::ErrorDto)))]
async fn export_shared_list(
    State(s): State<ApiState>,
    Path(token): Path<String>,
) -> ApiResult<Response> {
    Ok(file_response(
        &planning::export_shared_list(&s, &token).await?,
    ))
}

/// "Import list": a new private list from a `list-export` file; rows that match no item
/// stay on it as unresolved.
#[utoipa::path(post, path = "/lists/import", tag = "lists",
    request_body(content = Object, description = "a list-export file"),
    responses((status = 200, body = ListDto), (status = 422, body = contracts::ErrorDto)))]
async fn import_list(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Json(file): Json<ListFile>,
) -> ApiResult<Json<ListDto>> {
    Ok(Json(planning::import_list(&s, a, file).await?))
}

/// Remove an unresolved row of an imported list (its index among them).
#[utoipa::path(delete, path = "/lists/{id}/unresolved/{index}", tag = "lists",
    params(("id" = String, Path), ("index" = u32, Path)),
    responses((status = 200, body = ListDto)))]
async fn remove_unresolved(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path((id, index)): Path<(String, u32)>,
) -> ApiResult<Json<ListDto>> {
    Ok(Json(
        planning::remove_unresolved(&s, a, &id, usize::try_from(index).unwrap_or(usize::MAX))
            .await?,
    ))
}

/// "Make a list of this series": the movie's TMDB collection as a numbered list of the
/// caller's, in release order (an existing one is returned).
#[utoipa::path(post, path = "/items/{id}/series-list", tag = "lists", params(("id" = String, Path)),
    responses((status = 200, body = ListDto), (status = 422, body = contracts::ErrorDto),
        (status = 503, body = contracts::ErrorDto)))]
async fn series_list(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<Json<ListDto>> {
    Ok(Json(planning::series_list(&s, a, &id).await?))
}

#[derive(Deserialize, utoipa::IntoParams)]
struct DaysParams {
    /// 1 to 90 (default 90).
    days: Option<u32>,
}

/// What comes out for the items the caller tracks (library entries not Dropped, items of
/// their own lists), by day; read from stored dates.
#[utoipa::path(get, path = "/upcoming", tag = "upcoming", params(DaysParams),
    responses((status = 200, body = UpcomingDto)))]
async fn upcoming(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Query(p): Query<DaysParams>,
) -> ApiResult<Json<UpcomingDto>> {
    Ok(Json(planning::upcoming(&s, a, p.days).await?))
}

/// A new secret calendar feed address (shown once; an earlier one stops working).
#[utoipa::path(post, path = "/calendar-feed", tag = "upcoming",
    responses((status = 200, body = CalendarFeedDto)))]
async fn new_calendar_feed(
    State(s): State<ApiState>,
    Authed(a): Authed,
) -> ApiResult<Json<CalendarFeedDto>> {
    Ok(Json(planning::new_calendar_feed(&s, a).await?))
}

/// Turn the calendar feed off.
#[utoipa::path(delete, path = "/calendar-feed", tag = "upcoming", responses((status = 204)))]
async fn delete_calendar_feed(
    State(s): State<ApiState>,
    Authed(a): Authed,
) -> ApiResult<StatusCode> {
    planning::delete_calendar_feed(&s, a).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Requests per feed address and per hour, and per hour for addresses that are not known.
const FEED_PER_HOUR: u32 = 60;
const UNKNOWN_FEEDS_PER_HOUR: u32 = 300;

/// A fixed one-hour window per key, in this process.
fn feed_allowed(key: &str, limit: u32) -> Result<(), u64> {
    static WINDOWS: OnceLock<Mutex<HashMap<String, (u32, std::time::Instant)>>> = OnceLock::new();
    let mut w = WINDOWS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = std::time::Instant::now();
    let hour = std::time::Duration::from_secs(3600);
    w.retain(|_, (_, start)| now.duration_since(*start) < hour);
    let slot = w.entry(key.to_string()).or_insert((0, now));
    if slot.0 >= limit {
        return Err(hour
            .saturating_sub(now.duration_since(slot.1))
            .as_secs()
            .max(1));
    }
    slot.0 += 1;
    Ok(())
}

fn too_many(secs: u64) -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(RETRY_AFTER, secs.to_string())],
        "too many requests",
    )
        .into_response()
}

/// The calendar feed of a secret address (#39): the Upcoming items of the next 90 days as
/// iCalendar. No session; rate limited per address.
#[utoipa::path(get, path = "/calendar/{token}", tag = "upcoming", params(("token" = String, Path)),
    responses((status = 200, content_type = "text/calendar", description = "iCalendar"),
        (status = 404), (status = 429)))]
async fn calendar_feed(
    State(s): State<ApiState>,
    Path(token): Path<String>,
) -> ApiResult<Response> {
    let key = s
        .app
        .ids
        .hash_token(token.strip_suffix(".ics").unwrap_or(&token));
    if let Err(secs) = feed_allowed(&key, FEED_PER_HOUR) {
        return Ok(too_many(secs));
    }
    if let Some(body) = planning::calendar_feed(&s, &token).await? {
        return Ok((
            [
                (CONTENT_TYPE, "text/calendar; charset=utf-8"),
                (CACHE_CONTROL, "private, max-age=900"),
            ],
            body,
        )
            .into_response());
    }
    if let Err(secs) = feed_allowed("unknown", UNKNOWN_FEEDS_PER_HOUR) {
        return Ok(too_many(secs));
    }
    Ok(StatusCode::NOT_FOUND.into_response())
}

/// The For you page: "Next in order" and "Because you rated" (stored by a job; nothing is
/// asked while the page loads), and what the caller said no to.
#[utoipa::path(get, path = "/for-you", tag = "upcoming", responses((status = 200, body = ForYouDto)))]
async fn for_you(State(s): State<ApiState>, Authed(a): Authed) -> ApiResult<Json<ForYouDto>> {
    Ok(Json(planning::for_you(&s, a).await?))
}

/// "Not interested": the item is never suggested to the caller again.
#[utoipa::path(post, path = "/for-you/{item_id}/dismissed", tag = "upcoming",
    params(("item_id" = String, Path)), responses((status = 204)))]
async fn dismiss(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(item): Path<String>,
) -> ApiResult<StatusCode> {
    planning::set_dismissed(&s, a, &item, true).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Undo "Not interested".
#[utoipa::path(delete, path = "/for-you/{item_id}/dismissed", tag = "upcoming",
    params(("item_id" = String, Path)), responses((status = 204)))]
async fn undismiss(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(item): Path<String>,
) -> ApiResult<StatusCode> {
    planning::set_dismissed(&s, a, &item, false).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// "New episode" in the caller's inbox: on (the default) or off (DEC-962).
#[utoipa::path(put, path = "/upcoming/episode-notices", tag = "upcoming",
    request_body = EpisodeNoticesDto, responses((status = 200, body = EpisodeNoticesDto)))]
async fn set_episode_notices(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Json(b): Json<EpisodeNoticesDto>,
) -> ApiResult<Json<EpisodeNoticesDto>> {
    Ok(Json(EpisodeNoticesDto {
        on: planning::set_episode_notices(&s, a, b.on).await?,
    }))
}
