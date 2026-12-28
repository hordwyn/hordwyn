//! The Podcast sync card in Settings > Integrations (#37, DEC-965): what to enter in
//! AntennaPod, device passwords (shown once, audited, revocable), the devices, and what
//! waits ("Find it" and "Ignore" for feeds, "Ignore" for episodes). The sync itself is
//! [`crate::gpodder`].

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use contracts::podcast_sync::{
    DevicePasswordCreatedDto, DevicePasswordDto, PodcastSyncDto, SyncDeviceDto, WaitingEpisodeDto,
};
use domain::ids::ItemId;
use domain::time::WireTime as _;
use domain::user::Actor;
use integrations::gpodder::{DevicePassword, Gpodder, GpodderError};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::error::ApiResult;
use crate::extract::Authed;
use crate::ops::parse_id;
use crate::{ApiError, ApiState};

fn api(s: &ApiState) -> ApiResult<&Gpodder> {
    s.podcast_sync
        .as_deref()
        .map(|p| p.sync.as_ref())
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "unavailable",
                "podcast sync is not enabled",
            )
        })
}

impl From<GpodderError> for ApiError {
    fn from(e: GpodderError) -> Self {
        match e {
            GpodderError::Unauthorized => Self::unauthorized(),
            GpodderError::BadRequest(m) => Self::bad_request(m),
            GpodderError::NotFound => Self::new(StatusCode::NOT_FOUND, "not_found", "not found"),
            GpodderError::Invalid { field, message } => {
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, "invalid", message).with_field(field)
            }
            GpodderError::Conflict { code, message } => {
                Self::new(StatusCode::CONFLICT, code, message)
            }
            GpodderError::Source(why) => {
                tracing::warn!(error = %why, "podcast source");
                Self::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "source_unavailable",
                    "the podcast source could not be asked; try again later",
                )
            }
            GpodderError::App(e) => e.into(),
            GpodderError::Port(e) => e.into(),
        }
    }
}

fn password_dto(p: &DevicePassword) -> DevicePasswordDto {
    DevicePasswordDto {
        id: p.id.to_string(),
        name: p.name.clone(),
        created_at: p.created_at.wire(),
        last_used_at: p.last_used_at.map(|t| t.wire()),
    }
}

/// What a person enters in AntennaPod as the server address: the public address.
fn server(s: &ApiState) -> String {
    s.public_url.trim_end_matches('/').to_string()
}

/// The card: what to enter in AntennaPod, passwords, devices and what waits.
///
/// # Errors
/// Not enabled, storage errors.
pub async fn overview(s: &ApiState, a: Actor) -> ApiResult<PodcastSyncDto> {
    let o = api(s)?.overview(a).await?;
    let user = s.app.user(a.user_id).await?;
    Ok(PodcastSyncDto {
        server: server(s),
        username: user.username,
        passwords: o.passwords.iter().map(password_dto).collect(),
        devices: o
            .devices
            .into_iter()
            .map(|d| SyncDeviceDto {
                id: d.id,
                caption: d.caption,
                kind: d.kind,
                updated_at: d.updated_at.wire(),
            })
            .collect(),
        subscribed: o.subscribed,
        linked: o.linked,
        logged: o.logged,
        waiting_feeds: o.waiting_feeds,
        waiting_episodes: o
            .waiting_episodes
            .into_iter()
            .map(|w| WaitingEpisodeDto {
                feed_url: w.feed_url,
                episode_url: w.episode_url,
                item_id: w.item_id.map(|i| i.0.to_string()),
            })
            .collect(),
    })
}

/// The routes, merged into `/api/v1`.
pub(crate) fn routes() -> OpenApiRouter<ApiState> {
    OpenApiRouter::new()
        .routes(routes!(get_podcast_sync))
        .routes(routes!(create_password))
        .routes(routes!(revoke_password))
        .routes(routes!(match_feed))
        .routes(routes!(ignore_feed))
        .routes(routes!(ignore_episode))
}

#[utoipa::path(get, path = "/podcast-sync", tag = "integrations",
    responses((status = 200, body = PodcastSyncDto)))]
async fn get_podcast_sync(
    State(s): State<ApiState>,
    Authed(a): Authed,
) -> ApiResult<Json<PodcastSyncDto>> {
    Ok(Json(overview(&s, a).await?))
}

#[derive(Deserialize, ToSchema)]
struct NewPassword {
    /// A name for the device, e.g. `Pixel`; default `AntennaPod`.
    #[serde(default)]
    name: String,
}

/// Make a device password; it is in this answer only (audited as
/// `gpodder.password_created`).
#[utoipa::path(post, path = "/podcast-sync/passwords", tag = "integrations",
    request_body = NewPassword, responses((status = 201, body = DevicePasswordCreatedDto)))]
async fn create_password(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Json(b): Json<NewPassword>,
) -> ApiResult<(StatusCode, Json<DevicePasswordCreatedDto>)> {
    let (p, key) = api(&s)?.create_password(a, &b.name).await?;
    crate::admin::audit(
        &s,
        Some(a),
        "gpodder.password_created",
        Some(("gpodder_password", p.id.to_string())),
        serde_json::json!({"name": p.name}),
    )
    .await;
    let user = s.app.user(a.user_id).await?;
    Ok((
        StatusCode::CREATED,
        Json(DevicePasswordCreatedDto {
            password: password_dto(&p),
            key,
            server: server(&s),
            username: user.username,
        }),
    ))
}

/// Revoke a device password; its app is signed out (audited as `gpodder.password_revoked`).
#[utoipa::path(delete, path = "/podcast-sync/passwords/{id}", tag = "integrations",
    params(("id" = String, Path)), responses((status = 204)))]
async fn revoke_password(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let id = parse_id(&id, |u| u)?;
    api(&s)?.revoke_password(a, id).await?;
    crate::admin::audit(
        &s,
        Some(a),
        "gpodder.password_revoked",
        Some(("gpodder_password", id.to_string())),
        serde_json::json!({}),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
struct WaitingBody {
    /// The feed address (feeds) or the media address (episodes).
    source_id: String,
    /// "Find it": the podcast it is.
    #[serde(default)]
    item_id: Option<String>,
}

/// "Find it": the podcast a waiting feed is (for this person only).
#[utoipa::path(post, path = "/podcast-sync/feeds/match", tag = "integrations",
    request_body = WaitingBody, responses((status = 204)))]
async fn match_feed(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Json(b): Json<WaitingBody>,
) -> ApiResult<StatusCode> {
    let item = b
        .item_id
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("item_id is missing"))?;
    api(&s)?
        .match_feed(a, &b.source_id, parse_id(item, ItemId)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// "Ignore" a waiting feed.
#[utoipa::path(post, path = "/podcast-sync/feeds/ignore", tag = "integrations",
    request_body = WaitingBody, responses((status = 204)))]
async fn ignore_feed(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Json(b): Json<WaitingBody>,
) -> ApiResult<StatusCode> {
    api(&s)?.ignore_feed(a, &b.source_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// "Ignore" a played episode the feed does not list.
#[utoipa::path(post, path = "/podcast-sync/episodes/ignore", tag = "integrations",
    request_body = WaitingBody, responses((status = 204)))]
async fn ignore_episode(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Json(b): Json<WaitingBody>,
) -> ApiResult<StatusCode> {
    api(&s)?.ignore_episode(a, &b.source_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
