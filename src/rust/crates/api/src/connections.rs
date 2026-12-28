//! Connected servers (package F: #36 Audiobookshelf, #42 Jellyfin; DEC-940..943): the
//! person's own servers in Settings > Integrations, their waiting lists and "Bring in your
//! history". A problem with a server is answered with its category as the code (422,
//! `address_private` names the host the operator would list in the message), never with
//! text the server sent (review F-6).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use contracts::connections::{ConnectionCreatedDto, ConnectionDto, WaitingDto};
use domain::ids::ItemId;
use domain::time::WireTime as _;
use domain::user::Actor;
use integrations::connections::{
    ConnectionError, ConnectionView, Connections, NewConnection, Problem,
};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::error::ApiResult;
use crate::extract::Authed;
use crate::ops::parse_id;
use crate::{ApiError, ApiState};

fn api(s: &ApiState) -> ApiResult<&Connections> {
    s.connections.as_deref().ok_or_else(|| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "connected servers are not enabled",
        )
    })
}

impl From<ConnectionError> for ApiError {
    fn from(e: ConnectionError) -> Self {
        match e {
            ConnectionError::Problem(p) => {
                let field = match p {
                    Problem::KeyRefused | Problem::SecretLocked => "key",
                    Problem::UserUnknown => "user",
                    _ => "base_url",
                };
                let message = p.host().map_or_else(|| p.to_string(), String::from);
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, p.code(), message).with_field(field)
            }
            ConnectionError::Invalid { field, message } => {
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", message).with_field(field)
            }
            ConnectionError::NotFound => {
                Self::new(StatusCode::NOT_FOUND, "not_found", "connection not found")
            }
            ConnectionError::Conflict { code, message } => {
                Self::new(StatusCode::CONFLICT, code, message)
            }
            ConnectionError::App(e) => e.into(),
            ConnectionError::Port(e) => e.into(),
            ConnectionError::Import(e) => crate::ops::import_error(e),
        }
    }
}

fn dto(v: ConnectionView) -> ConnectionDto {
    let c = v.connection;
    ConnectionDto {
        id: c.id.to_string(),
        kind: c.kind.as_str().into(),
        base_url: c.base_url,
        remote_user: c.remote_user,
        state: c.state.as_str().into(),
        created_at: c.created_at.wire(),
        last_sync_at: c.last_sync_at.map(|t| t.wire()),
        next_sync_at: c.next_sync_at.map(|t| t.wire()),
        last_error: c.last_error,
        last_recorded: c.last_recorded,
        last_title: c.last_title,
        history_import: c.history_import.map(|i| i.to_string()),
        polled: c.kind.polled(),
        linked: v.linked,
        ignored: v.ignored,
        waiting: v
            .waiting
            .iter()
            .map(|l| {
                let b = l.book();
                WaitingDto {
                    remote_id: l.remote_id.clone(),
                    title: b.title,
                    authors: b.authors,
                    year: b.year,
                    pending: l.memo().pending.is_some(),
                }
            })
            .collect(),
    }
}

/// The person's connected servers with their waiting lists.
///
/// # Errors
/// Not enabled, storage errors.
pub async fn list(s: &ApiState, a: Actor) -> ApiResult<Vec<ConnectionDto>> {
    Ok(api(s)?.list(a).await?.into_iter().map(dto).collect())
}

async fn one(s: &ApiState, a: Actor, id: uuid::Uuid) -> ApiResult<ConnectionDto> {
    api(s)?
        .list(a)
        .await?
        .into_iter()
        .find(|v| v.connection.id == id)
        .map(dto)
        .ok_or_else(|| ApiError::from(ConnectionError::NotFound))
}

/// The routes, merged into `/api/v1`.
pub(crate) fn routes() -> OpenApiRouter<ApiState> {
    OpenApiRouter::new()
        .routes(routes!(get_connections, create_connection))
        .routes(routes!(delete_connection))
        .routes(routes!(pause_connection))
        .routes(routes!(sync_connection))
        .routes(routes!(connection_history))
        .routes(routes!(waiting_match))
        .routes(routes!(waiting_add))
        .routes(routes!(waiting_ignore))
        .merge(crate::podcast_sync::routes())
}

#[utoipa::path(get, path = "/connections", tag = "integrations",
    responses((status = 200, body = Vec<ConnectionDto>)))]
async fn get_connections(
    State(s): State<ApiState>,
    Authed(a): Authed,
) -> ApiResult<Json<Vec<ConnectionDto>>> {
    Ok(Json(list(&s, a).await?))
}

#[derive(Deserialize, ToSchema)]
struct NewConnectionBody {
    /// `audiobookshelf` or `jellyfin`.
    kind: String,
    /// The server's address, for example `https://abs.example.org`.
    base_url: String,
    /// An API key: Audiobookshelf, made by its admin for your user; Jellyfin, an API key of
    /// the server. Stored encrypted, never shown again.
    key: String,
    /// Jellyfin: your user name there.
    #[serde(default)]
    user: Option<String>,
}

/// Connect a server: the address and key are tested with one read (nothing is recorded)
/// before the connection is stored.
#[utoipa::path(post, path = "/connections", tag = "integrations", request_body = NewConnectionBody,
    responses((status = 201, body = ConnectionCreatedDto), (status = 422, body = contracts::ErrorDto)))]
async fn create_connection(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Json(b): Json<NewConnectionBody>,
) -> ApiResult<(StatusCode, Json<ConnectionCreatedDto>)> {
    let (c, found) = api(&s)?
        .create(
            a,
            &NewConnection {
                kind: b.kind,
                base_url: b.base_url,
                key: b.key,
                user: b.user,
            },
        )
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(ConnectionCreatedDto {
            connection: one(&s, a, c.id).await?,
            libraries: found.libraries,
            in_progress: found.in_progress,
            finished: found.finished,
        }),
    ))
}

/// Remove a connection and its key; what it recorded stays.
#[utoipa::path(delete, path = "/connections/{id}", tag = "integrations",
    params(("id" = String, Path)), responses((status = 204)))]
async fn delete_connection(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    api(&s)?.delete(a, parse_id(&id, |u| u)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
struct PauseBody {
    paused: bool,
}

/// Pause or resume polling.
#[utoipa::path(post, path = "/connections/{id}/pause", tag = "integrations",
    params(("id" = String, Path)), request_body = PauseBody,
    responses((status = 200, body = ConnectionDto)))]
async fn pause_connection(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
    Json(b): Json<PauseBody>,
) -> ApiResult<Json<ConnectionDto>> {
    let id = parse_id(&id, |u| u)?;
    api(&s)?.set_paused(a, id, b.paused).await?;
    Ok(Json(one(&s, a, id).await?))
}

/// "Sync now": queue a sync at once.
#[utoipa::path(post, path = "/connections/{id}/sync", tag = "integrations",
    params(("id" = String, Path)), responses((status = 202)))]
async fn sync_connection(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    api(&s)?.sync_now(a, parse_id(&id, |u| u)?).await?;
    Ok(StatusCode::ACCEPTED)
}

/// "Bring in your history": a dry run of the import runner with what the server holds; its
/// preview is on the imports page, where it is run for real.
#[utoipa::path(post, path = "/connections/{id}/history", tag = "integrations",
    params(("id" = String, Path)), responses((status = 202, body = serde_json::Value)))]
async fn connection_history(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<(StatusCode, Json<serde_json::Value>)> {
    let r = api(&s)?.bring_history(a, parse_id(&id, |u| u)?).await?;
    Ok((StatusCode::ACCEPTED, Json(crate::ops::record(&r))))
}

#[derive(Deserialize, ToSchema)]
struct WaitingBody {
    /// The waiting row's `remote_id`.
    source_id: String,
    /// "Find it": the audiobook it is.
    #[serde(default)]
    item_id: Option<String>,
}

/// "Find it": link a waiting row with an audiobook; what was kept for it is recorded.
#[utoipa::path(post, path = "/connections/{id}/waiting/match", tag = "integrations",
    params(("id" = String, Path)), request_body = WaitingBody, responses((status = 204)))]
async fn waiting_match(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
    Json(b): Json<WaitingBody>,
) -> ApiResult<StatusCode> {
    let item = b
        .item_id
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("item_id is missing"))?;
    api(&s)?
        .match_waiting(
            a,
            parse_id(&id, |u| u)?,
            &b.source_id,
            parse_id(item, ItemId)?,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// "Add by hand": an audiobook entered by hand from what the server said, linked to the row
/// (409 when audiobooks of the title exist: find it instead).
#[utoipa::path(post, path = "/connections/{id}/waiting/add", tag = "integrations",
    params(("id" = String, Path)), request_body = WaitingBody,
    responses((status = 200, body = serde_json::Value)))]
async fn waiting_add(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
    Json(b): Json<WaitingBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let item = api(&s)?
        .add_waiting(a, parse_id(&id, |u| u)?, &b.source_id)
        .await?;
    Ok(Json(serde_json::json!({ "item_id": item.0 })))
}

/// "Ignore": never ask again for this item.
#[utoipa::path(post, path = "/connections/{id}/waiting/ignore", tag = "integrations",
    params(("id" = String, Path)), request_body = WaitingBody, responses((status = 204)))]
async fn waiting_ignore(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
    Json(b): Json<WaitingBody>,
) -> ApiResult<StatusCode> {
    api(&s)?
        .ignore_waiting(a, parse_id(&id, |u| u)?, &b.source_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
