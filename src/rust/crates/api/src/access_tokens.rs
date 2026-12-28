//! Personal access tokens (#38): a person makes named tokens in Settings > Integrations
//! (with a fresh proof, DEC-191: a token is a credential), sees when each was last used and
//! revokes it. A token is sent as `Authorization: Bearer <value>` on the REST API and acts as
//! its person with the member role, read only (GET and HEAD, and `POST /library/query`,
//! a read) or read and write. It is never taken by admin, account and credential routes
//! ([`REFUSED`]), nor by server functions and pages (they read the session cookie only). An
//! unknown, revoked or expired token, and the token of a disabled account, get the same `401`
//! as a missing session. Each token may make [`RATE_PER_MINUTE`] calls a minute.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use auth::{ACCESS_TOKEN_PREFIX, AccessToken};
use axum::Json;
use axum::extract::{Path, Request, State};
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use contracts::access_tokens::{
    AccessTokenCreatedDto, AccessTokenDto, NewAccessTokenDto, TOKEN_MAX_DAYS, TOKEN_NAME_MAX_CHARS,
    TOKENS_PER_PERSON,
};
use domain::time::WireTime as _;
use domain::user::Actor;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::error::ApiResult;
use crate::extract::{Authed, AuthedToken};
use crate::ops::parse_id;
use crate::{ApiError, ApiState};

/// Calls one token may make per minute.
pub const RATE_PER_MINUTE: u32 = 120;

/// Routes (below `/api/v1`, with what follows them) a token never opens: the admin panel,
/// setup, signing in and out and the account (password, authenticator, sessions, linked
/// identities, settings), the tokens themselves, and the routes that make or show other
/// credentials (source keys, the calendar address, webhook senders, connected servers,
/// device passwords). `GET /auth/me` is the one exception: who the token acts as.
pub const REFUSED: &[&str] = &[
    "/admin",
    "/setup",
    "/auth",
    "/access-tokens",
    "/me/credentials",
    "/calendar-feed",
    "/integrations",
    "/connections",
    "/podcast-sync",
];

/// The person a token acts as, put on the request by [`gate`] for [`Authed`].
#[derive(Debug, Clone, Copy)]
pub struct TokenAuthed(pub Actor);

/// Why a token may not make this call, or `None`.
#[must_use]
pub fn refusal(method: &Method, path: &str, write: bool) -> Option<&'static str> {
    let Some(rest) = path.strip_prefix("/api/v1") else {
        return Some("token_not_allowed");
    };
    // the Library query only reads, though it is sent as POST (its filters are a body)
    let read = matches!(*method, Method::GET | Method::HEAD)
        || (*method == Method::POST && rest == "/library/query");
    if read && rest == "/auth/me" {
        return None;
    }
    let refused = REFUSED.iter().any(|p| {
        rest == *p
            || rest
                .strip_prefix(p)
                .is_some_and(|after| after.starts_with('/') || after.starts_with('.'))
    });
    if refused {
        return Some("token_not_allowed");
    }
    if !read && !write {
        return Some("token_read_only");
    }
    None
}

/// The bearer value of a request, if it is a personal access token.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|v| v.starts_with(ACCESS_TOKEN_PREFIX))
}

/// The middleware's state: the API and the calls per token in the current minute.
pub struct Gate {
    state: ApiState,
    calls: Mutex<HashMap<Uuid, (i64, u32)>>,
}

impl Gate {
    #[must_use]
    pub fn new(state: ApiState) -> Arc<Self> {
        Arc::new(Self {
            state,
            calls: Mutex::new(HashMap::new()),
        })
    }

    /// Count a call of `token` at `now`; `Err(seconds)` until the next minute when it made
    /// [`RATE_PER_MINUTE`] calls in this one.
    fn allow(&self, token: Uuid, now: DateTime<Utc>) -> Result<(), u64> {
        let minute = now.timestamp().div_euclid(60);
        let mut calls = self
            .calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        calls.retain(|_, (m, _)| *m >= minute);
        let slot = calls.entry(token).or_insert((minute, 0));
        if slot.1 >= RATE_PER_MINUTE {
            return Err(u64::try_from(60 - now.timestamp().rem_euclid(60)).unwrap_or(60));
        }
        slot.1 += 1;
        Ok(())
    }
}

/// Resolve a personal access token on a REST request: refuse what it may not do, count it,
/// and hand its person to the handlers. Requests without one pass untouched.
pub async fn gate(State(g): State<Arc<Gate>>, mut req: Request, next: Next) -> Response {
    let Some(value) = bearer(req.headers()) else {
        return next.run(req).await;
    };
    let found = match g.state.auth.access_token_actor(value).await {
        Ok(found) => found,
        Err(e) => return ApiError::from(e).into_response(),
    };
    let Some(t) = found else {
        return ApiError::unauthorized().into_response();
    };
    if let Some(code) = refusal(req.method(), req.uri().path(), t.token.write) {
        let message = if code == "token_read_only" {
            "this access token is read only"
        } else {
            "access tokens cannot be used here; sign in"
        };
        return ApiError::new(StatusCode::FORBIDDEN, code, message).into_response();
    }
    if let Err(secs) = g.allow(t.token.id, g.state.app.clock.now()) {
        let mut e = ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_requests",
            format!("at most {RATE_PER_MINUTE} calls a minute per access token"),
        );
        e.retry_after_secs = Some(secs.max(1));
        return e.into_response();
    }
    req.extensions_mut().insert(TokenAuthed(t.actor));
    next.run(req).await
}

fn dto(t: &AccessToken) -> AccessTokenDto {
    AccessTokenDto {
        id: t.id.to_string(),
        name: t.name.clone(),
        hint: t.hint.clone(),
        write: t.write,
        created_at: t.created_at.wire(),
        expires_at: t.expires_at.map(|at| at.wire()),
        last_used_at: t.last_used_at.map(|at| at.wire()),
    }
}

/// The caller's tokens, oldest first (also the server function of the card).
///
/// # Errors
/// Storage errors.
pub async fn list(s: &ApiState, a: Actor) -> ApiResult<Vec<AccessTokenDto>> {
    Ok(s.auth
        .access_tokens(a.user_id)
        .await?
        .iter()
        .map(dto)
        .collect())
}

/// Make a token for the caller; its value is in this answer only (audited as
/// `token.created`, without the value).
///
/// # Errors
/// `reauth_required` without a fresh proof; an empty or long name, an expiry out of
/// range, more than [`TOKENS_PER_PERSON`] tokens.
pub async fn create(
    s: &ApiState,
    session: &str,
    b: NewAccessTokenDto,
) -> ApiResult<AccessTokenCreatedDto> {
    let a = s.auth.require_fresh(session).await?;
    let name = b.name.trim();
    if name.is_empty() || name.chars().count() > TOKEN_NAME_MAX_CHARS {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_token_name",
            format!("a token needs a name of 1 to {TOKEN_NAME_MAX_CHARS} characters"),
        )
        .with_field("name"));
    }
    let expires_at = match b.expires_in_days {
        None => None,
        Some(days) if (1..=TOKEN_MAX_DAYS).contains(&days) => {
            Some(s.app.clock.now() + chrono::Duration::days(i64::from(days)))
        }
        Some(_) => {
            return Err(ApiError::bad_request(format!(
                "a token expires in 1 to {TOKEN_MAX_DAYS} days, or never"
            ))
            .with_field("expires_in_days"));
        }
    };
    if s.auth.access_tokens(a.user_id).await?.len() >= TOKENS_PER_PERSON {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "too_many_tokens",
            format!("at most {TOKENS_PER_PERSON} access tokens; revoke one first"),
        ));
    }
    let (t, value) = s
        .auth
        .create_access_token(a.user_id, name, b.write, expires_at)
        .await?;
    crate::admin::audit(
        s,
        Some(a),
        "token.created",
        Some(("access_token", t.id.to_string())),
        serde_json::json!({
            "name": t.name,
            "write": t.write,
            "expires_at": t.expires_at.map(|at| at.wire()),
        }),
    )
    .await;
    Ok(AccessTokenCreatedDto {
        token: dto(&t),
        value,
    })
}

/// Revoke a token of the caller (audited as `token.revoked`).
///
/// # Errors
/// `not_found` when the caller has no such token.
pub async fn revoke(s: &ApiState, a: Actor, id: Uuid) -> ApiResult<()> {
    if !s.auth.revoke_access_token(a.user_id, id).await? {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "no such access token",
        ));
    }
    crate::admin::audit(
        s,
        Some(a),
        "token.revoked",
        Some(("access_token", id.to_string())),
        serde_json::json!({}),
    )
    .await;
    Ok(())
}

/// The routes, merged into `/api/v1`.
pub(crate) fn routes() -> OpenApiRouter<ApiState> {
    OpenApiRouter::new()
        .routes(routes!(get_tokens, create_token))
        .routes(routes!(revoke_token))
}

/// The caller's access tokens (never their values).
#[utoipa::path(get, path = "/access-tokens", tag = "auth",
    responses((status = 200, body = Vec<AccessTokenDto>)))]
async fn get_tokens(
    State(s): State<ApiState>,
    Authed(a): Authed,
) -> ApiResult<Json<Vec<AccessTokenDto>>> {
    Ok(Json(list(&s, a).await?))
}

/// Make an access token (needs a fresh proof); the value is in this answer only.
#[utoipa::path(post, path = "/access-tokens", tag = "auth", request_body = NewAccessTokenDto,
    responses((status = 201, body = AccessTokenCreatedDto), (status = 403, body = contracts::ErrorDto)))]
async fn create_token(
    State(s): State<ApiState>,
    t: AuthedToken,
    Json(b): Json<NewAccessTokenDto>,
) -> ApiResult<(StatusCode, Json<AccessTokenCreatedDto>)> {
    Ok((StatusCode::CREATED, Json(create(&s, &t.token, b).await?)))
}

/// Revoke an access token; it stops working at once.
#[utoipa::path(delete, path = "/access-tokens/{id}", tag = "auth",
    params(("id" = String, Path)), responses((status = 204)))]
async fn revoke_token(
    State(s): State<ApiState>,
    Authed(a): Authed,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    revoke(&s, a, parse_id(&id, |u| u)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_reads_its_persons_data_and_stays_out_of_the_account() {
        let get = Method::GET;
        let post = Method::POST;
        assert_eq!(refusal(&get, "/api/v1/library", false), None);
        assert_eq!(refusal(&get, "/api/v1/auth/me", false), None);
        assert_eq!(refusal(&get, "/api/v1/export", false), None);
        assert_eq!(
            refusal(&post, "/api/v1/lists", false),
            Some("token_read_only")
        );
        assert_eq!(refusal(&post, "/api/v1/lists", true), None);
        assert_eq!(refusal(&post, "/api/v1/library/query", false), None);
        for path in [
            "/api/v1/admin/users",
            "/api/v1/admin/audit.csv",
            "/api/v1/auth/me/locale",
            "/api/v1/auth/sign-out",
            "/api/v1/access-tokens",
            "/api/v1/access-tokens/x",
            "/api/v1/me/credentials/tmdb",
            "/api/v1/calendar-feed",
            "/api/v1/integrations/1/test",
            "/api/v1/connections",
            "/api/v1/podcast-sync/passwords",
            "/api/v1/setup/account",
            "/api/2/devices/robin.json",
        ] {
            assert_eq!(
                refusal(&get, path, true),
                Some("token_not_allowed"),
                "{path}"
            );
        }
        // a prefix of a name is not the name
        assert_eq!(refusal(&get, "/api/v1/administrators", true), None);
    }
}
