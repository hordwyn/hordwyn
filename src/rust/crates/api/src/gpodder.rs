//! The gPodder sync API for AntennaPod (#37, DEC-939, DEC-965): the subset of the
//! gpodder.net API version 2 under `/api/2`, outside the versioned REST API because the
//! paths are the protocol's. Written from the public API documentation only (DEC-169).
//!
//! - Every call names the user in its path and signs in with HTTP Basic (the user name and a
//!   device password, never the account password) or the `sessionid` cookie of the login
//!   call. Wrong credentials are counted like sign-ins (SEC-5) and answered `401` with a
//!   Basic challenge; a disabled account is refused like a wrong password.
//! - Each person has [`RATE_PER_MINUTE`] calls a minute (`429` with `Retry-After` beyond).
//! - Maintenance mode refuses the writes (`503`, `Retry-After`) like every other write;
//!   login and logout stay open (`server::maintenance`).
//! - Errors are plain text with the status code the docs give (`400`, `401`, `404`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine as _;
use chrono::{DateTime, Utc};
use domain::ids::UserId;
use domain::user::Actor;
use integrations::gpodder::protocol::json_segment;
use integrations::gpodder::{DeviceUpdate, Gpodder, GpodderError, SubscriptionChanges};
use serde::Deserialize;
use uuid::Uuid;

use crate::ApiState;

/// Where the protocol lives (the reverse proxy must pass it, operations docs).
pub const PREFIX: &str = "/api/2";
/// The cookie of the login call (the docs' name).
pub const SESSION_COOKIE: &str = "sessionid";
/// Largest body of an upload (thousands of episode actions on a first sync).
pub const BODY_LIMIT: usize = 4 * 1024 * 1024;
/// Calls one person may make per minute.
pub const RATE_PER_MINUTE: u32 = 120;

/// The podcast sync with its per-person rate limit.
pub struct PodcastSync {
    pub sync: Arc<Gpodder>,
    calls: Mutex<HashMap<UserId, (i64, u32)>>,
}

impl PodcastSync {
    #[must_use]
    pub fn new(sync: Arc<Gpodder>) -> Self {
        Self {
            sync,
            calls: Mutex::new(HashMap::new()),
        }
    }

    /// Count a call of `user` at `now`; `Err(seconds)` until the next minute when the
    /// person made [`RATE_PER_MINUTE`] calls in this one.
    fn allow(&self, user: UserId, now: DateTime<Utc>) -> Result<(), u64> {
        let minute = now.timestamp().div_euclid(60);
        let mut calls = self
            .calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        calls.retain(|_, (m, _)| *m >= minute);
        let slot = calls.entry(user).or_insert((minute, 0));
        if slot.1 >= RATE_PER_MINUTE {
            return Err(u64::try_from(60 - now.timestamp().rem_euclid(60)).unwrap_or(60));
        }
        slot.1 += 1;
        Ok(())
    }
}

/// A refused call, answered as the docs do: a status and a short plain text.
pub enum Refused {
    Status(StatusCode, String),
    Unauthorized,
    Wait(u64),
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        match self {
            Self::Status(code, text) => (code, text).into_response(),
            Self::Unauthorized => {
                let mut r = (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
                r.headers_mut().insert(
                    header::WWW_AUTHENTICATE,
                    HeaderValue::from_static("Basic realm=\"gpodder\", charset=\"UTF-8\""),
                );
                r
            }
            Self::Wait(secs) => {
                let mut r = (StatusCode::TOO_MANY_REQUESTS, "too many requests").into_response();
                r.headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from(secs.max(1)));
                r
            }
        }
    }
}

impl From<GpodderError> for Refused {
    fn from(e: GpodderError) -> Self {
        match e {
            GpodderError::Unauthorized => Self::Unauthorized,
            GpodderError::BadRequest(m) | GpodderError::Invalid { message: m, .. } => {
                Self::Status(StatusCode::BAD_REQUEST, m)
            }
            GpodderError::NotFound => Self::Status(StatusCode::NOT_FOUND, "not found".into()),
            GpodderError::Conflict { message, .. } => Self::Status(StatusCode::CONFLICT, message),
            other => {
                // the detail goes to the log, the app gets the generic text (SEC-9)
                tracing::error!(error = %other, "podcast sync");
                Self::Status(StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
            }
        }
    }
}

type Answer = Result<Response, Refused>;

fn sync(s: &ApiState) -> Result<&PodcastSync, Refused> {
    s.podcast_sync.as_deref().ok_or(Refused::Status(
        StatusCode::NOT_FOUND,
        "podcast sync is not enabled".into(),
    ))
}

/// The user name and password of an HTTP Basic header.
fn basic(headers: &HeaderMap) -> Option<(String, String)> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, rest) = v.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let raw = base64::engine::general_purpose::STANDARD
        .decode(rest.trim())
        .ok()?;
    let text = String::from_utf8(raw).ok()?;
    let (user, pass) = text.split_once(':')?;
    Some((user.to_string(), pass.to_string()))
}

/// The `sessionid` cookie.
fn session_cookie(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|c| c.trim().split_once('='))
        .find(|(k, _)| *k == SESSION_COOKIE)
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// Who calls: HTTP Basic first, else the session cookie; the password used, for a login.
async fn person(
    s: &ApiState,
    headers: &HeaderMap,
    path_user: &str,
) -> Result<(Actor, Option<Uuid>), Refused> {
    let p = sync(s)?;
    let (actor, password) = if let Some((user, pass)) = basic(headers) {
        let account = user.trim().to_lowercase();
        let checked = s
            .auth
            .throttled(&account, async {
                match p.sync.check_basic(path_user, &user, &pass).await {
                    Ok(v) => Some(Ok(v)),
                    Err(GpodderError::Unauthorized) => None,
                    Err(e) => Some(Err(e)),
                }
            })
            .await;
        match checked {
            Ok(Ok((actor, id))) => (actor, Some(id)),
            Ok(Err(e)) => return Err(e.into()),
            Err(e) => {
                return Err(match e.retry_after_secs() {
                    Some(secs) => Refused::Wait(secs),
                    None => Refused::Unauthorized,
                });
            }
        }
    } else if let Some(cookie) = session_cookie(headers) {
        (p.sync.session(path_user, &cookie).await?, None)
    } else {
        return Err(Refused::Unauthorized);
    };
    if s.auth
        .store()
        .is_disabled(actor.user_id)
        .await
        .unwrap_or(true)
    {
        return Err(Refused::Unauthorized);
    }
    p.allow(actor.user_id, s.app.clock.now())
        .map_err(Refused::Wait)?;
    Ok((actor, password))
}

fn json(v: &impl serde::Serialize) -> Response {
    (
        [(header::CONTENT_TYPE, "application/json")],
        serde_json::to_string(v).unwrap_or_default(),
    )
        .into_response()
}

fn segment(file: &str) -> Result<&str, Refused> {
    json_segment(file).ok_or(Refused::Status(
        StatusCode::NOT_FOUND,
        "only the .json format is served".into(),
    ))
}

// ---------------------------------------------------------------- auth

/// `POST /api/2/auth/<user>/login.json` (HTTP Basic: a session cookie; with a valid cookie:
/// it is checked) and `.../logout.json` (the session ends).
async fn auth(
    State(s): State<ApiState>,
    Path((user, call)): Path<(String, String)>,
    headers: HeaderMap,
) -> Answer {
    let p = sync(&s)?;
    match call.as_str() {
        "login.json" => {
            let (actor, password) = person(&s, &headers, &user).await?;
            let Some(password) = password else {
                // a valid cookie: nothing to do
                return Ok(StatusCode::OK.into_response());
            };
            let token = p.sync.login(actor, password).await?;
            let secure = if s.cookie_secure() { "; Secure" } else { "" };
            let cookie = format!(
                "{SESSION_COOKIE}={token}; Path={PREFIX}; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
                integrations::gpodder::SESSION_DAYS * 86_400
            );
            let mut r = StatusCode::OK.into_response();
            if let Ok(v) = HeaderValue::from_str(&cookie) {
                r.headers_mut().append(header::SET_COOKIE, v);
            }
            Ok(r)
        }
        "logout.json" => {
            if let Some(cookie) = session_cookie(&headers) {
                // the docs: a cookie of another user is a bad request
                match p.sync.session(&user, &cookie).await {
                    Err(GpodderError::BadRequest(m)) => {
                        return Err(Refused::Status(StatusCode::BAD_REQUEST, m));
                    }
                    _ => p.sync.logout(&cookie).await?,
                }
            }
            let mut r = StatusCode::OK.into_response();
            let gone = format!("{SESSION_COOKIE}=; Path={PREFIX}; HttpOnly; Max-Age=0");
            if let Ok(v) = HeaderValue::from_str(&gone) {
                r.headers_mut().append(header::SET_COOKIE, v);
            }
            Ok(r)
        }
        _ => Err(Refused::Status(StatusCode::NOT_FOUND, "not found".into())),
    }
}

// ---------------------------------------------------------------- devices

/// `GET /api/2/devices/<user>.json`.
async fn devices(
    State(s): State<ApiState>,
    Path(file): Path<String>,
    headers: HeaderMap,
) -> Answer {
    let user = segment(&file)?;
    let (actor, _) = person(&s, &headers, user).await?;
    Ok(json(&sync(&s)?.sync.devices(actor.user_id).await?))
}

/// `POST /api/2/devices/<user>/<device>.json` with `caption` and `type`.
async fn update_device(
    State(s): State<ApiState>,
    Path((user, file)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Answer {
    let device = segment(&file)?;
    let (actor, _) = person(&s, &headers, &user).await?;
    let update: DeviceUpdate = if body.iter().all(u8::is_ascii_whitespace) {
        DeviceUpdate::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| {
            Refused::Status(StatusCode::BAD_REQUEST, "the body is not a device".into())
        })?
    };
    sync(&s)?
        .sync
        .update_device(actor.user_id, device, update)
        .await?;
    Ok(StatusCode::OK.into_response())
}

// ---------------------------------------------------------------- subscriptions

#[derive(Deserialize)]
struct Since {
    #[serde(default)]
    since: Option<String>,
}

fn since_of(q: Option<&str>) -> Result<i64, Refused> {
    match q.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(0),
        Some(s) => s
            .parse::<i64>()
            .map(|n| n.max(0))
            .map_err(|_| Refused::Status(StatusCode::BAD_REQUEST, "since: a timestamp".into())),
    }
}

/// `GET /api/2/subscriptions/<user>/<device>.json?since=<t>`.
async fn subscriptions(
    State(s): State<ApiState>,
    Path((user, file)): Path<(String, String)>,
    Query(q): Query<Since>,
    headers: HeaderMap,
) -> Answer {
    let device = segment(&file)?;
    let (actor, _) = person(&s, &headers, &user).await?;
    let since = since_of(q.since.as_deref())?;
    Ok(json(
        &sync(&s)?
            .sync
            .subscriptions_since(actor.user_id, device, since)
            .await?,
    ))
}

/// `POST /api/2/subscriptions/<user>/<device>.json` with `add` and `remove`.
async fn upload_subscriptions(
    State(s): State<ApiState>,
    Path((user, file)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Answer {
    let device = segment(&file)?;
    let (actor, _) = person(&s, &headers, &user).await?;
    let changes: SubscriptionChanges = serde_json::from_slice(&body).map_err(|_| {
        Refused::Status(
            StatusCode::BAD_REQUEST,
            "the body is not a subscription change".into(),
        )
    })?;
    Ok(json(
        &sync(&s)?
            .sync
            .upload_subscriptions(actor.user_id, device, changes)
            .await?,
    ))
}

// ---------------------------------------------------------------- episode actions

#[derive(Deserialize)]
struct ActionsQuery {
    #[serde(default)]
    since: Option<String>,
    #[serde(default)]
    aggregated: Option<String>,
    #[serde(default)]
    podcast: Option<String>,
    #[serde(default)]
    device: Option<String>,
}

/// `GET /api/2/episodes/<user>.json?since=<t>&aggregated=true`.
async fn actions(
    State(s): State<ApiState>,
    Path(file): Path<String>,
    Query(q): Query<ActionsQuery>,
    headers: HeaderMap,
) -> Answer {
    let user = segment(&file)?;
    let (actor, _) = person(&s, &headers, user).await?;
    let since = since_of(q.since.as_deref())?;
    let aggregated = q
        .aggregated
        .as_deref()
        .is_some_and(|a| matches!(a.trim(), "true" | "1" | "yes"));
    Ok(json(
        &sync(&s)?
            .sync
            .actions_since(
                actor.user_id,
                since,
                aggregated,
                q.podcast.as_deref(),
                q.device.as_deref(),
            )
            .await?,
    ))
}

/// `POST /api/2/episodes/<user>.json` with a list of actions.
async fn upload_actions(
    State(s): State<ApiState>,
    Path(file): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Answer {
    let user = segment(&file)?;
    let (actor, _) = person(&s, &headers, user).await?;
    Ok(json(
        &sync(&s)?.sync.upload_actions(actor.user_id, &body).await?,
    ))
}

/// The protocol's routes, merged at the root.
pub(crate) fn router(state: ApiState) -> Router {
    Router::new()
        .route(&format!("{PREFIX}/auth/{{user}}/{{call}}"), post(auth))
        .route(&format!("{PREFIX}/devices/{{file}}"), get(devices))
        .route(
            &format!("{PREFIX}/devices/{{user}}/{{file}}"),
            post(update_device),
        )
        .route(
            &format!("{PREFIX}/subscriptions/{{user}}/{{file}}"),
            get(subscriptions).post(upload_subscriptions),
        )
        .route(
            &format!("{PREFIX}/episodes/{{file}}"),
            get(actions).post(upload_actions),
        )
        .layer(axum::extract::DefaultBodyLimit::max(BODY_LIMIT))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_credentials_and_the_session_cookie_are_read() {
        let mut h = HeaderMap::new();
        h.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Basic cm9iaW46YWJjZGUtZmdoaWo="),
        );
        h.insert(
            header::COOKIE,
            HeaderValue::from_static("other=1; sessionid=s3cr3t"),
        );
        assert_eq!(
            basic(&h),
            Some(("robin".to_string(), "abcde-fghij".to_string()))
        );
        assert_eq!(session_cookie(&h).as_deref(), Some("s3cr3t"));
        let mut bearer = HeaderMap::new();
        bearer.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer x"));
        assert_eq!(basic(&bearer), None);
        assert_eq!(session_cookie(&bearer), None);
    }

    #[test]
    fn a_person_has_a_budget_of_calls_per_minute() {
        let p = PodcastSync {
            sync: Arc::new(Gpodder::new(
                testkit::TestEnv::new().app,
                Arc::new(integrations::gpodder::MemGpodderStore::default()),
                Arc::new(NoSource),
            )),
            calls: Mutex::new(HashMap::new()),
        };
        let at: DateTime<Utc> = "2026-12-28T10:00:15Z".parse().unwrap();
        let robin = UserId(Uuid::from_u128(1));
        for _ in 0..RATE_PER_MINUTE {
            assert!(p.allow(robin, at).is_ok());
        }
        assert_eq!(p.allow(robin, at), Err(45));
        assert!(p.allow(UserId(Uuid::from_u128(2)), at).is_ok());
        assert!(p.allow(robin, at + chrono::Duration::seconds(45)).is_ok());
    }

    struct NoSource;

    #[async_trait::async_trait]
    impl integrations::gpodder::PodcastSource for NoSource {
        async fn by_feed_url(&self, _: &str) -> Result<Option<app::NewCatalogItem>, String> {
            Ok(None)
        }

        async fn episodes(
            &self,
            _: &domain::catalog::CatalogItem,
            _: Option<&str>,
        ) -> Result<Vec<integrations::gpodder::FeedEpisode>, String> {
            Ok(Vec::new())
        }
    }
}
