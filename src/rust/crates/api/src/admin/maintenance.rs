//! Maintenance mode (#23, DEC-929): one flag in the database (`instance_settings`) pauses
//! the job claims and the cron tick of every worker (`jobs::PgQueue::claim`); the web
//! process keeps a copy in memory ([`Flag`]) that its middleware reads to refuse writes with
//! `503`. The copy is set at once by a switch in this process and read again from the
//! database every [`POLL_SECS`] (a switch by the CLI or another process).

use domain::time::WireTime as _;
use std::sync::RwLock;

use axum::http::StatusCode;
use contracts::admin::{MaintenanceDto, MaintenanceInputDto};
use domain::user::Actor;
use serde_json::json;

use super::{AdminApi, Caller, admin, audit, fresh, invalid, proof, require_admin};
use crate::{ApiError, ApiState, error::ApiResult};

/// How often the web process reads the flag again.
pub const POLL_SECS: u64 = 5;
/// The `Retry-After` of a refused write, in seconds.
pub const RETRY_AFTER_SECS: u32 = 300;
/// The error code of a write refused in maintenance mode.
pub const CODE: &str = "maintenance";
/// The longest note.
pub const NOTE_MAX: usize = 500;

/// The web process's copy of the maintenance state.
#[derive(Debug, Default)]
pub struct Flag(RwLock<Option<jobs::Maintenance>>);

impl Flag {
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.get().is_some()
    }

    #[must_use]
    pub fn get(&self) -> Option<jobs::Maintenance> {
        self.0
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn set(&self, m: Option<jobs::Maintenance>) {
        *self
            .0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = m;
    }
}

/// The answer to a write while maintenance mode is on: `503`, `Retry-After` and the code
/// [`CODE`].
#[must_use]
pub fn refused() -> axum::response::Response {
    use axum::response::IntoResponse;
    let mut r = ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        CODE,
        "the instance is in maintenance; try again later",
    )
    .into_response();
    r.headers_mut().insert(
        axum::http::header::RETRY_AFTER,
        axum::http::HeaderValue::from(RETRY_AFTER_SECS),
    );
    r
}

/// Read the flag from the database into the copy; whether it is on. Without a queue (an
/// in-memory test setup) it stays as it is.
///
/// # Errors
/// Database errors.
pub async fn refresh(a: &AdminApi) -> Result<bool, jobs::QueueError> {
    if let Some(q) = &a.queue {
        a.maintenance.set(q.maintenance().await?);
    }
    Ok(a.maintenance.is_on())
}

fn queue_error(e: &jobs::QueueError) -> ApiError {
    tracing::error!(error = %e, "maintenance state");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "internal error",
    )
}

async fn dto(a: &AdminApi) -> ApiResult<MaintenanceDto> {
    let m = a.maintenance.get();
    let running_jobs = match (&a.queue, &m) {
        (Some(q), Some(_)) => q.running().await.map_err(|e| queue_error(&e))?,
        _ => 0,
    };
    Ok(match m {
        Some(m) => MaintenanceDto {
            on: true,
            since: Some(m.since.wire()),
            by: Some(m.by),
            note: m.note,
            running_jobs,
        },
        None => MaintenanceDto {
            on: false,
            since: None,
            by: None,
            note: None,
            running_jobs,
        },
    })
}

/// The maintenance state for Admin (read from the database, so a switch by the CLI shows).
///
/// # Errors
/// Not an admin, database errors.
pub async fn status(s: &ApiState, actor: Actor) -> ApiResult<MaintenanceDto> {
    require_admin(actor)?;
    let a = admin(s)?;
    refresh(a).await.map_err(|e| queue_error(&e))?;
    dto(a).await
}

/// The state for the overview's attention row: `None` while off.
pub(crate) async fn overview_row(a: &AdminApi) -> ApiResult<Option<MaintenanceDto>> {
    if a.maintenance.is_on() {
        dto(a).await.map(Some)
    } else {
        Ok(None)
    }
}

/// Switch maintenance mode on or off (gated, DEC-191; audit rows `maintenance.on` and
/// `maintenance.off`). Switching it on while it is on keeps the first switch.
///
/// # Errors
/// Not an admin, `reauth_required`, `invalid_setting` (a note over [`NOTE_MAX`]), database
/// errors.
pub async fn set(
    s: &ApiState,
    c: Caller<'_>,
    input: MaintenanceInputDto,
) -> ApiResult<MaintenanceDto> {
    require_admin(c.actor)?;
    let a = admin(s)?;
    let note = input
        .note
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty());
    if note.as_ref().is_some_and(|n| n.chars().count() > NOTE_MAX) {
        return Err(invalid(
            "invalid_setting",
            format!("the note has at most {NOTE_MAX} characters"),
        ));
    }
    let Some(queue) = &a.queue else {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "not_found",
            "maintenance mode needs the job queue",
        ));
    };
    fresh(s, c).await?;
    let changed = if input.on {
        let by = s.app.user(c.actor.user_id).await?.username;
        queue
            .maintenance_on(&by, note.as_deref(), s.app.clock.now())
            .await
            .map_err(|e| queue_error(&e))?
    } else {
        queue.maintenance_off().await.map_err(|e| queue_error(&e))?
    };
    refresh(a).await.map_err(|e| queue_error(&e))?;
    if changed {
        let action = if input.on {
            "maintenance.on"
        } else {
            "maintenance.off"
        };
        let detail = json!({"note": note, "proof": proof(s, c.token).await});
        audit(s, Some(c.actor), action, None, detail).await;
    }
    dto(a).await
}
