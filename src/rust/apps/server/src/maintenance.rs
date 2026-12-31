//! Maintenance mode at the edge (#23, DEC-929): one middleware answers every write with
//! `503`, `Retry-After` and the code `maintenance` while the flag is on; reads are served.
//!
//! - REST (`/api/v1`): every method but `GET`, `HEAD` and `OPTIONS` is a write, except the
//!   short list in [`rest_access`] (signing in and out, re-authentication, switching
//!   maintenance off, two reads sent as `POST`). The usage beacon is answered and dropped.
//!   The sync push and the watched webhook are writes: the browser's offline queue keeps
//!   its commands on a server error and sends them afterwards; media servers retry.
//! - Server functions (`/_fn/...`, always `POST`): each is marked in [`server_fns`]; a test
//!   fails when a registered function is missing, and a path not in it counts as a write.
//!
//! The task executor's dry runs (#34, task-executor design Q7) read only: their server
//! function and REST route are marked [`Access::Read`] and their job kind is in
//! `jobs::RUNS_IN_MAINTENANCE`; an apply is a write; a cancel stays open.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use axum::extract::{Request, State};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use leptos::server_fn::ServerFn;

use api::admin::maintenance::Flag;

/// What a request does, for maintenance mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Served while maintenance mode is on.
    Read,
    /// Refused while it is on.
    Write,
    /// Writes that stay open: losing them on a rollback signs a person out at most, or they
    /// are the switch itself.
    Open,
}

macro_rules! marked {
    ($($access:ident: [$($f:ty),* $(,)?]),* $(,)?) => {
        vec![$($((<$f as ServerFn>::PATH, Access::$access)),*),*]
    };
}

/// Every server function of the web app and what it does. A new function must be added
/// here (the test `every_server_function_is_marked_read_or_write` fails otherwise).
#[must_use]
pub fn server_fns() -> Vec<(&'static str, Access)> {
    use web::admin_api as ad;
    use web::api as w;
    marked! {
        Read: [
            w::CurrentUser, w::UsernameAvailable, w::Library, w::ItemPage, w::Search,
            w::Companions, w::PeoplePage, w::PersonPage, w::Imports, w::ListsOverview,
            w::ListPage, w::Lists, w::Sources, w::LinkRequests, w::Sessions, w::SharedList,
            w::Integrations, w::Connections, w::PodcastSync, w::AccessTokens, w::Notifications, w::Kinds, w::LibraryCounts, w::LibraryQuery,
            w::ItemEditions, w::Tags, w::ActivityFeed, w::StatsTotals, w::StatsSeries,
            w::Goals, w::StatsCompare, w::GameGroups, w::Home, w::UpcomingPage, w::ForYouPage,
            w::ItemSheets, w::ScoreSheet, w::SheetStats, w::ItemCampaigns, w::Campaign,
            ad::SourceStatus, ad::MyCredentials, ad::ReauthStatus, ad::SetupState,
            ad::AdminOverview, ad::AdminSettings, ad::AdminUsers, ad::AdminInvites,
            ad::AdminSources, ad::StorageJobs, ad::NotificationDefaults, ad::AdminBrand,
            ad::AdminSecurity, ad::AuditLog, ad::SignInPage, ad::MyIdentities, ad::AdminOidc,
            ad::AdminMail, ad::MaintenanceStatus, ad::AdminTasks, ad::TaskRun,
            // a dry run only reads (#34, design Q7)
            ad::StartTaskDryRun,
        ],
        Open: [w::SignIn, ad::Reauth, ad::SetMaintenance, ad::CancelTaskRun],
        Write: [
            w::SignUp, w::AddToLibrary, w::LogProgress, w::LogPlay, w::Rate,
            w::CreateCompanion, w::CreateList, w::AddToList, w::RequestLink, w::AnswerLink,
            w::Unlink, w::Merge, w::Invite, w::Claim, w::SetPrivacy, w::SetLocale,
            w::ShareList, w::CreateIntegration, w::DeleteIntegration, w::MarkRead,
            w::CreateChannel, w::DeleteChannel, w::TestChannel, w::PutSubscription,
            w::DeleteSubscription, w::LibraryBulk, w::LibraryBulkUndo, w::SetEdition,
            w::SetPageCount, w::SetStatus, w::AddTag, w::RemoveTag, w::RenameTag,
            w::SetEntryNote, w::UndoProgress,
            w::SaveSheet, w::CopySheet, w::RemoveSheet, w::ImportSheet, w::ScorePlay,
            w::CreateCampaign, w::ChangeCampaign, w::DeleteCampaign,
            ad::AskAdmin, ad::SetMyCredential, ad::ClearMyCredential, ad::ChangePassword,
            ad::TotpBegin, ad::TotpConfirm, ad::SetupAccount, ad::SetupHosting,
            ad::SetupSources, ad::SetupComplete, ad::UpdateAdminSettings, ad::SetUserRole,
            ad::SetUserDisabled, ad::DeleteUser, ad::ResetUserTotp, ad::UnlinkUserIdentity,
            ad::CreateAdminInvite, ad::RevokeAdminInvite, ad::SetSourceCredential,
            ad::ClearSourceCredential, ad::TestSource, ad::SetSourceLicence, ad::RunEviction,
            ad::FailedJob, ad::RewrapSecrets, ad::ConfirmKeyBackup, ad::ApplyTask,
        ],
    }
}

static SERVER_FNS: LazyLock<HashMap<&'static str, Access>> =
    LazyLock::new(|| server_fns().into_iter().collect());

/// The usage beacon: answered `204` and dropped while maintenance mode is on.
const BEACON: &str = "/api/v1/usage/funnel";

/// What a REST request does (`path` with the `/api/v1` prefix).
#[must_use]
pub fn rest_access(method: &Method, path: &str) -> Access {
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return Access::Read;
    }
    // the podcast sync (#37): signing its app in and out stays open like signing in; its
    // uploads are writes
    if let Some(call) = path.strip_prefix("/api/2/auth/") {
        return if *method == Method::POST
            && (call.ends_with("/login.json") || call.ends_with("/logout.json"))
        {
            Access::Open
        } else {
            Access::Write
        };
    }
    let Some(rest) = path.strip_prefix("/api/v1") else {
        return Access::Write;
    };
    match (method.as_str(), rest) {
        (
            "POST",
            "/auth/sign-in"
            | "/auth/sign-in/local"
            | "/auth/sign-out"
            | "/auth/logout"
            | "/auth/oidc/backchannel-logout"
            | "/auth/reauth",
        )
        | ("PUT", "/auth/reauth/pending" | "/admin/maintenance") => Access::Open,
        ("POST", "/auth/username-available" | "/library/query") => Access::Read,
        // the task executor (#34, design Q7): a dry run only reads (its run record may be lost
        // on a rollback without harm); a cancel only stops what runs
        ("POST", p) if p.starts_with("/admin/tasks/") && p.ends_with("/dry-run") => Access::Read,
        ("POST", p) if p.starts_with("/admin/tasks/runs/") && p.ends_with("/cancel") => {
            Access::Open
        }
        _ => Access::Write,
    }
}

/// What any request does: server functions by [`server_fns`] (unknown ones are writes).
#[must_use]
pub fn access(method: &Method, path: &str) -> Access {
    if path.starts_with("/_fn/") {
        return SERVER_FNS.get(path).copied().unwrap_or(Access::Write);
    }
    rest_access(method, path)
}

/// The middleware: refuse writes while the flag is on.
pub async fn guard(State(flag): State<Arc<Flag>>, req: Request, next: Next) -> Response {
    if !flag.is_on() {
        return next.run(req).await;
    }
    let path = req.uri().path();
    if *req.method() == Method::POST && path == BEACON {
        return StatusCode::NO_CONTENT.into_response();
    }
    match access(req.method(), path) {
        Access::Read | Access::Open => next.run(req).await,
        Access::Write if path.starts_with("/_fn/") => refused_fn(path),
        Access::Write => api::admin::maintenance::refused(),
    }
}

/// A refused server function, in the error encoding of its client (`ServerError|<code>`):
/// the browser reads the code `maintenance` and keeps a one-click log in its offline queue.
fn refused_fn(path: &str) -> Response {
    use api::admin::maintenance::{CODE, RETRY_AFTER_SECS};
    let body = format!(
        "ServerError|{}",
        web::api::encode_error(CODE, Some(u64::from(RETRY_AFTER_SECS)))
    );
    let mut r = (StatusCode::SERVICE_UNAVAILABLE, body).into_response();
    let h = r.headers_mut();
    h.insert(
        axum::http::header::RETRY_AFTER,
        axum::http::HeaderValue::from(RETRY_AFTER_SECS),
    );
    if let Ok(v) = axum::http::HeaderValue::from_str(path) {
        h.insert("serverfnerror", v);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_writes_are_refused_but_signing_in_and_the_switch() {
        let post = Method::POST;
        assert_eq!(rest_access(&Method::GET, "/api/v1/library"), Access::Read);
        assert_eq!(rest_access(&post, "/api/v1/library"), Access::Write);
        assert_eq!(rest_access(&post, "/api/v1/sync/commands"), Access::Write);
        assert_eq!(rest_access(&post, "/api/v1/hooks/watched"), Access::Write);
        assert_eq!(rest_access(&post, "/api/v1/auth/sign-up"), Access::Write);
        assert_eq!(rest_access(&post, "/api/v1/auth/sign-in"), Access::Open);
        assert_eq!(
            rest_access(&Method::PUT, "/api/v1/admin/maintenance"),
            Access::Open
        );
        assert_eq!(
            rest_access(&Method::DELETE, "/api/v1/admin/maintenance"),
            Access::Write
        );
        assert_eq!(rest_access(&post, "/api/v1/library/query"), Access::Read);
        assert_eq!(rest_access(&post, "/elsewhere"), Access::Write);
        assert_eq!(access(&post, "/_fn/not_a_function"), Access::Write);
        // the podcast sync: login and logout open, uploads refused, reads served
        assert_eq!(
            rest_access(&post, "/api/2/auth/robin/login.json"),
            Access::Open
        );
        assert_eq!(
            rest_access(&post, "/api/2/auth/robin/logout.json"),
            Access::Open
        );
        assert_eq!(
            rest_access(&post, "/api/2/episodes/robin.json"),
            Access::Write
        );
        assert_eq!(
            rest_access(&post, "/api/2/subscriptions/robin/pixel.json"),
            Access::Write
        );
        assert_eq!(
            rest_access(&Method::GET, "/api/2/episodes/robin.json"),
            Access::Read
        );
        // the task executor (#34): dry runs run, applies wait, a cancel stays open
        let t = |p: &str| rest_access(&post, &format!("/api/v1/admin/tasks/{p}"));
        assert_eq!(t("reindex/dry-run"), Access::Read);
        assert_eq!(t("reindex/apply"), Access::Write);
        assert_eq!(t("runs/0190/cancel"), Access::Open);
        assert_eq!(t("runs/0190/dry-run/x"), Access::Write);
    }
}
