//! Connected servers (package F, design integrations-1.2, DEC-937): a person connects their
//! own Audiobookshelf (#36) or Jellyfin (#42) server with its address and a key.
//!
//! - The key is stored encrypted with the server's cipher (purpose
//!   [`CONNECTION_PURPOSE`], in the secrets registry), never logged and never shown again.
//! - The address follows the operator's rule for private hosts ([`address`], DEC-776, review
//!   F-6); the client follows no redirect. A test read runs before anything is saved, and its
//!   answer is a category ([`Problem`]) and counts, never text of the remote server.
//! - Audiobookshelf is polled every [`SYNC_EVERY_MINUTES`] minutes by the job [`SYNC_JOB`]
//!   (safe to run twice: a run claims the connection first, DEC-928; paused in maintenance
//!   mode with every other job, DEC-929). Unmatched books wait on the connection's waiting
//!   list ("Find it", "Add by hand", "Ignore"); a book a person adds from there is an item
//!   entered by hand (review F-4).
//! - "Bring in your history" turns what the server holds into a dry run of the import runner
//!   (a preview first, the real run after it, the unmatched rows on the import's list).

pub mod abs;
pub mod address;
pub mod jellyfin;
mod store;

use std::sync::Arc;

use app::ports::{
    AppEvent, Audience, HttpError, HttpFetch, HttpRequest, Lane, NewJob, Notification, PortError,
    SecretCipher, SecretSlot,
};
use app::{App, AppError};
use chrono::{DateTime, Utc};
use domain::catalog::ExternalId;
use domain::ids::{ItemId, UserId};
use domain::kind::{KindId, Status};
use domain::net::PrivateAllow;
use domain::progress::Progress;
use domain::user::Actor;
use importers::{ImportError, ImportRecord, ImportRow, Importer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use uuid::Uuid;

pub use address::{Resolver, SystemResolver};
pub use store::{ConnectionStore, MemConnectionStore};

/// Secrets registry purpose of the connection keys.
pub const CONNECTION_PURPOSE: &str = "integration_connection";
/// SSE topic of a finished sync, for the person's open Settings > Integrations.
pub const SYNCED_TOPIC: &str = "connection.synced";
/// Job kind: sync one connection (payload `connection_id`).
pub const SYNC_JOB: &str = "integrations.sync";
/// Job kind (cron, every minute): queue [`SYNC_JOB`] for every connection that is due.
pub const DUE_JOB: &str = "integrations.sync_due";
/// Minutes between two polls of a connection.
pub const SYNC_EVERY_MINUTES: i64 = 15;
/// Minutes after a claim before another run may take a sync over (longer than a lease).
pub const SYNC_STALE_MINUTES: i64 = 15;
/// Minutes until the next try after 1, 2, 3 and more failures in a row (design Q2).
pub const BACKOFF_MINUTES: [i64; 4] = [1, 5, 15, 60];
/// Most connections per person.
pub const MAX_PER_USER: usize = 10;
/// Most remote items one sync handles (the rest follow at the next one).
pub const MAX_PER_SYNC: usize = 200;
/// Connections queued by one tick of [`DUE_JOB`].
pub const DUE_BATCH: u32 = 100;

/// A kind of server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionKind {
    Audiobookshelf,
    Jellyfin,
}

impl ConnectionKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Audiobookshelf => "audiobookshelf",
            Self::Jellyfin => "jellyfin",
        }
    }

    /// # Errors
    /// An unknown kind.
    pub fn parse(s: &str) -> Result<Self, ConnectionError> {
        match s {
            "audiobookshelf" => Ok(Self::Audiobookshelf),
            "jellyfin" => Ok(Self::Jellyfin),
            _ => Err(ConnectionError::Invalid {
                field: "kind",
                message: "use audiobookshelf or jellyfin".into(),
            }),
        }
    }

    /// The name people know the server by.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Audiobookshelf => "Audiobookshelf",
            Self::Jellyfin => "Jellyfin",
        }
    }

    /// Polled every [`SYNC_EVERY_MINUTES`] (Jellyfin pushes through the watched webhook and
    /// is read once, for its history).
    #[must_use]
    pub const fn polled(self) -> bool {
        matches!(self, Self::Audiobookshelf)
    }

    /// The import format of its history.
    #[must_use]
    pub const fn history_format(self) -> &'static str {
        match self {
            Self::Audiobookshelf => importers::AUDIOBOOKSHELF_FORMAT,
            Self::Jellyfin => importers::JELLYFIN_FORMAT,
        }
    }
}

/// Active (polled), paused by the person, or refused: the server refused the key, so the
/// connection waits until the person connects again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    Active,
    Paused,
    Refused,
}

impl ConnectionState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Refused => "refused",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "paused" => Self::Paused,
            "refused" => Self::Refused,
            _ => Self::Active,
        }
    }
}

/// What went wrong with a connection, as a category (review F-6: the page never shows text
/// the remote server sent).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Problem {
    #[error("not an http or https address")]
    AddressInvalid,
    /// The host is on a private network and not on the operator's list; the entry the
    /// operator would add.
    #[error("{0} is on a private network")]
    AddressPrivate(String),
    #[error("the server cannot be reached")]
    Unreachable,
    #[error("the server answered with a redirect")]
    Redirected,
    #[error("the server refused the key")]
    KeyRefused,
    #[error("the address does not answer like this kind of server")]
    NotServer,
    #[error("the server has no user of this name")]
    UserUnknown,
    #[error("the server had an error")]
    ServerError,
    #[error("the stored key cannot be read")]
    SecretLocked,
}

impl Problem {
    /// Stable code; the page names it (`connections-problem-<code>`).
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::AddressInvalid => "address_invalid",
            Self::AddressPrivate(_) => "address_private",
            Self::Unreachable => "unreachable",
            Self::Redirected => "redirected",
            Self::KeyRefused => "key_refused",
            Self::NotServer => "not_server",
            Self::UserUnknown => "user_unknown",
            Self::ServerError => "server_error",
            Self::SecretLocked => "secret_locked",
        }
    }

    /// The host the operator would list, for [`Problem::AddressPrivate`].
    #[must_use]
    pub fn host(&self) -> Option<&str> {
        match self {
            Self::AddressPrivate(h) => Some(h),
            _ => None,
        }
    }
}

#[derive(Debug, Error)]
pub enum ConnectionError {
    #[error("{0}")]
    Problem(Problem),
    #[error("{field}: {message}")]
    Invalid {
        field: &'static str,
        message: String,
    },
    #[error("not found")]
    NotFound,
    #[error("{message}")]
    Conflict { code: &'static str, message: String },
    #[error(transparent)]
    App(#[from] AppError),
    #[error("connection storage: {0}")]
    Port(#[from] PortError),
    #[error(transparent)]
    Import(#[from] ImportError),
}

impl From<Problem> for ConnectionError {
    fn from(p: Problem) -> Self {
        Self::Problem(p)
    }
}

/// One connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    pub id: Uuid,
    pub user: UserId,
    pub kind: ConnectionKind,
    /// Without a trailing slash.
    pub base_url: String,
    /// Jellyfin: the user whose history is read.
    pub remote_user: Option<String>,
    pub state: ConnectionState,
    pub cursor: Value,
    pub next_sync_at: Option<DateTime<Utc>>,
    pub failures: u32,
    pub last_sync_at: Option<DateTime<Utc>>,
    /// A [`Problem::code`].
    pub last_error: Option<String>,
    pub last_recorded: u32,
    pub last_title: Option<String>,
    pub history_import: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A remote item of a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    Linked,
    Waiting,
    Ignored,
}

impl LinkState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linked => "linked",
            Self::Waiting => "waiting",
            Self::Ignored => "ignored",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "linked" => Self::Linked,
            "ignored" => Self::Ignored,
            _ => Self::Waiting,
        }
    }
}

/// What a link keeps of the remote progress: what was recorded last, and while it waits,
/// the newest progress (applied when it is matched, so nothing is lost; design Q6).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Memo {
    #[serde(default)]
    pub seen: abs::Seen,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<abs::RemoteProgress>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub connection_id: Uuid,
    pub remote_id: String,
    pub state: LinkState,
    pub item_id: Option<ItemId>,
    /// What the server said ([`abs::RemoteBook`]).
    pub remote: Value,
    /// A [`Memo`].
    pub last: Value,
    pub updated_at: DateTime<Utc>,
}

impl Link {
    #[must_use]
    pub fn memo(&self) -> Memo {
        serde_json::from_value(self.last.clone()).unwrap_or_default()
    }

    #[must_use]
    pub fn book(&self) -> abs::RemoteBook {
        serde_json::from_value(self.remote.clone()).unwrap_or_default()
    }
}

/// What one sync leaves on its connection ([`ConnectionStore::finish_sync`]).
#[derive(Debug, Clone, PartialEq)]
pub struct SyncOutcome {
    pub at: DateTime<Utc>,
    /// `None` keeps the cursor.
    pub cursor: Option<Value>,
    pub error: Option<Problem>,
    pub failures: u32,
    pub next: Option<DateTime<Utc>>,
    /// `Some` changes the state (a refused key).
    pub state: Option<ConnectionState>,
    pub recorded: u32,
    /// `None` keeps the title of an earlier sync.
    pub title: Option<String>,
}

impl SyncOutcome {
    /// The outcome on a connection (the in-memory store; the Postgres store writes the same).
    pub fn apply(&self, c: &mut Connection) {
        if let Some(cursor) = &self.cursor {
            c.cursor = cursor.clone();
        }
        c.last_sync_at = Some(self.at);
        c.last_error = self.error.as_ref().map(|p| p.code().to_string());
        c.failures = self.failures;
        c.next_sync_at = self.next;
        if let Some(s) = self.state {
            c.state = s;
        }
        c.last_recorded = self.recorded;
        if self.title.is_some() {
            c.last_title.clone_from(&self.title);
        }
        c.updated_at = self.at;
    }
}

/// What a person types to connect a server.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NewConnection {
    pub kind: String,
    pub base_url: String,
    /// The API key (Audiobookshelf: made by its admin for the person's user; Jellyfin: an
    /// API key of the server).
    pub key: String,
    /// Jellyfin: the person's user name on that server.
    #[serde(default)]
    pub user: Option<String>,
}

/// What the test read found (counts only).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// Audiobookshelf: libraries the user can see.
    pub libraries: u32,
    /// Audiobookshelf: books in progress; Jellyfin: played movies and episodes.
    pub in_progress: u32,
    /// Audiobookshelf: finished books.
    pub finished: u32,
}

/// A connection with its waiting list, as the page shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionView {
    pub connection: Connection,
    pub waiting: Vec<Link>,
    pub ignored: u32,
    pub linked: u32,
}

/// What one sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Another run held the connection, or it is not polled now.
    pub skipped: bool,
    pub recorded: u32,
    pub waiting: u32,
}

/// The parts the connections are built from.
pub struct ConnectionParts {
    pub app: App,
    pub store: Arc<dyn ConnectionStore>,
    pub cipher: Arc<dyn SecretCipher>,
    /// A plain client: no redirects, names checked at connect time (catalog-core `PlainHttp`
    /// with [`ConnectionParts::allow`]).
    pub http: Arc<dyn HttpFetch>,
    /// `outbound.allow_private_hosts` and nothing else (review F-6).
    pub allow: PrivateAllow,
    pub resolver: Arc<dyn Resolver>,
    pub importer: Arc<Importer>,
}

pub struct Connections {
    app: App,
    store: Arc<dyn ConnectionStore>,
    cipher: Arc<dyn SecretCipher>,
    http: Arc<dyn HttpFetch>,
    allow: PrivateAllow,
    resolver: Arc<dyn Resolver>,
    importer: Arc<Importer>,
}

fn slot(id: &str) -> SecretSlot<'_> {
    SecretSlot {
        purpose: CONNECTION_PURPOSE,
        row: id,
        field: "key",
    }
}

/// The op id of a step the sync records: the connection, the remote item and the server's
/// own time of the step, so a second run (or a second sync of the same state) is a no-op
/// (DEC-159, review F-7).
#[must_use]
pub fn op_id(connection: Uuid, remote: &str, what: &str, at: DateTime<Utc>) -> Uuid {
    Uuid::new_v5(
        &connection,
        format!("abs|{remote}|{what}|{}", at.timestamp_millis()).as_bytes(),
    )
}

/// Minutes until the next try after `failures` failures in a row.
#[must_use]
pub fn backoff(failures: u32) -> i64 {
    let i = usize::try_from(failures.saturating_sub(1)).unwrap_or(usize::MAX);
    BACKOFF_MINUTES[i.min(BACKOFF_MINUTES.len() - 1)]
}

/// The first sync of a new connection: within the next quarter hour, spread by its id so
/// connections do not fire together (design Q2).
fn first_due(id: Uuid, now: DateTime<Utc>) -> DateTime<Utc> {
    let spread = i64::try_from(id.as_u128() % 840).unwrap_or(0) + 60;
    now + chrono::Duration::seconds(spread)
}

/// Kind of the audiobooks the sync records.
const AUDIOBOOK: &str = "audiobook";

impl Connections {
    #[must_use]
    pub fn new(p: ConnectionParts) -> Self {
        Self {
            app: p.app,
            store: p.store,
            cipher: p.cipher,
            http: p.http,
            allow: p.allow,
            resolver: p.resolver,
            importer: p.importer,
        }
    }

    async fn mine(&self, actor: Actor, id: Uuid) -> Result<Connection, ConnectionError> {
        match self.store.get(id).await? {
            Some(c) if c.user == actor.user_id => Ok(c),
            _ => Err(ConnectionError::NotFound),
        }
    }

    /// Connect a server: check the address, read once with the key (nothing is recorded),
    /// then store it, encrypted. The answer says what the read found.
    ///
    /// # Errors
    /// An invalid field, a [`Problem`] of the address or the test read, too many
    /// connections, storage errors.
    pub async fn create(
        &self,
        actor: Actor,
        new: &NewConnection,
    ) -> Result<(Connection, Found), ConnectionError> {
        let kind = ConnectionKind::parse(new.kind.trim())?;
        let url = address::normalize(&new.base_url)?;
        let key = new.key.trim();
        if key.is_empty() || key.chars().count() > 2000 {
            return Err(ConnectionError::Invalid {
                field: "key",
                message: "the key is missing".into(),
            });
        }
        let user = new
            .user
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(String::from);
        if kind == ConnectionKind::Jellyfin && user.is_none() {
            return Err(ConnectionError::Invalid {
                field: "user",
                message: "the user name on the server is missing".into(),
            });
        }
        if self.store.by_user(actor.user_id).await?.len() >= MAX_PER_USER {
            return Err(ConnectionError::Conflict {
                code: "too_many_connections",
                message: format!("at most {MAX_PER_USER} connected servers"),
            });
        }
        address::check(&url, &self.allow, self.resolver.as_ref()).await?;
        let base = url.as_str().trim_end_matches('/').to_string();
        let found = match kind {
            ConnectionKind::Audiobookshelf => self.abs_test(&base, key).await?,
            ConnectionKind::Jellyfin => {
                let (_, played) = self.jellyfin_user(&base, key, user.as_deref()).await?;
                Found {
                    in_progress: played,
                    ..Found::default()
                }
            }
        };
        let now = self.app.clock.now();
        let id = self.app.ids.new_id();
        let c = Connection {
            id,
            user: actor.user_id,
            kind,
            base_url: base,
            remote_user: user,
            state: ConnectionState::Active,
            cursor: serde_json::json!({}),
            next_sync_at: kind.polled().then(|| first_due(id, now)),
            failures: 0,
            last_sync_at: None,
            last_error: None,
            last_recorded: 0,
            last_title: None,
            history_import: None,
            created_at: now,
            updated_at: now,
        };
        let sealed = self.cipher.seal(slot(&id.to_string()), key.as_bytes());
        self.store.insert(&c, &sealed).await?;
        Ok((c, found))
    }

    /// The person's connections with their waiting lists.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn list(&self, actor: Actor) -> Result<Vec<ConnectionView>, ConnectionError> {
        let mut out = Vec::new();
        for c in self.store.by_user(actor.user_id).await? {
            let links = self.store.links(c.id).await?;
            let count = |s: LinkState| {
                u32::try_from(links.iter().filter(|l| l.state == s).count()).unwrap_or(u32::MAX)
            };
            let (linked, ignored) = (count(LinkState::Linked), count(LinkState::Ignored));
            out.push(ConnectionView {
                waiting: links
                    .into_iter()
                    .filter(|l| l.state == LinkState::Waiting)
                    .collect(),
                connection: c,
                linked,
                ignored,
            });
        }
        Ok(out)
    }

    /// Pause or resume polling (a resumed connection is due at once; a refused one needs a
    /// new connection).
    ///
    /// # Errors
    /// Not the caller's connection, a refused key (`connection_refused`), storage errors.
    pub async fn set_paused(
        &self,
        actor: Actor,
        id: Uuid,
        paused: bool,
    ) -> Result<Connection, ConnectionError> {
        let c = self.mine(actor, id).await?;
        if c.state == ConnectionState::Refused {
            return Err(ConnectionError::Conflict {
                code: "connection_refused",
                message: "the server refused the key: remove the connection and connect again"
                    .into(),
            });
        }
        let now = self.app.clock.now();
        let (state, next) = if paused {
            (ConnectionState::Paused, None)
        } else {
            (ConnectionState::Active, c.kind.polled().then_some(now))
        };
        self.store.set_state(id, state, next, now).await?;
        self.mine(actor, id).await
    }

    /// Remove a connection and its key. What it recorded stays in the person's history.
    ///
    /// # Errors
    /// Not the caller's connection, storage errors.
    pub async fn delete(&self, actor: Actor, id: Uuid) -> Result<(), ConnectionError> {
        self.mine(actor, id).await?;
        Ok(self.store.delete(id).await?)
    }

    /// "Sync now": queue a sync of the connection at once.
    ///
    /// # Errors
    /// Not the caller's connection, not active (`connection_paused`), not polled, storage
    /// errors.
    pub async fn sync_now(&self, actor: Actor, id: Uuid) -> Result<(), ConnectionError> {
        let c = self.mine(actor, id).await?;
        if !c.kind.polled() {
            return Err(ConnectionError::Conflict {
                code: "not_polled",
                message: "this server is not polled".into(),
            });
        }
        if c.state != ConnectionState::Active {
            return Err(ConnectionError::Conflict {
                code: "connection_paused",
                message: "resume the connection first".into(),
            });
        }
        self.enqueue(id, Lane::Interactive).await
    }

    async fn enqueue(&self, id: Uuid, lane: Lane) -> Result<(), ConnectionError> {
        self.app
            .jobs
            .enqueue(NewJob {
                lane,
                kind: SYNC_JOB.into(),
                payload: serde_json::json!({ "connection_id": id }),
                dedupe_key: Some(format!("{SYNC_JOB}:{id}")),
                priority: 0,
                run_at: None,
            })
            .await?;
        Ok(())
    }

    /// The cron job [`DUE_JOB`]: queue a sync for every connection that is due. Safe to run
    /// twice: the queue holds one sync per connection (dedupe key).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn queue_due(&self) -> Result<usize, ConnectionError> {
        let now = self.app.clock.now();
        let due = self
            .store
            .due(ConnectionKind::Audiobookshelf.as_str(), now, DUE_BATCH)
            .await?;
        for id in &due {
            self.enqueue(*id, Lane::BackgroundRefresh).await?;
        }
        Ok(due.len())
    }

    fn key(&self, c: &Connection, sealed: &[u8]) -> Result<String, Problem> {
        let plain = self
            .cipher
            .open(slot(&c.id.to_string()), sealed)
            .map_err(|_| Problem::SecretLocked)?;
        String::from_utf8(plain).map_err(|_| Problem::SecretLocked)
    }

    async fn sealed_key(&self, c: &Connection) -> Result<String, ConnectionError> {
        let sealed = self
            .store
            .secret(c.id)
            .await?
            .ok_or(Problem::SecretLocked)?;
        Ok(self.key(c, &sealed)?)
    }

    /// One GET of JSON from a person's server.
    async fn get_json(
        &self,
        kind: ConnectionKind,
        url: String,
        headers: Vec<(String, String)>,
        lane: Lane,
    ) -> Result<Value, Problem> {
        let r = self
            .http
            .fetch(HttpRequest {
                connector: kind.as_str().into(),
                op: "connection".into(),
                method: "GET".into(),
                url,
                headers,
                body: None,
                lane,
                skip_auth_record: true,
                user: None,
            })
            .await
            .map_err(|e| match e {
                HttpError::Network(_) => Problem::Unreachable,
                _ => Problem::NotServer,
            })?;
        match r.status {
            200..=299 => serde_json::from_slice(&r.body).map_err(|_| Problem::NotServer),
            300..=399 => Err(Problem::Redirected),
            401 | 403 => Err(Problem::KeyRefused),
            500..=599 => Err(Problem::ServerError),
            _ => Err(Problem::NotServer),
        }
    }

    async fn abs_get(
        &self,
        base: &str,
        key: &str,
        path: &str,
        lane: Lane,
    ) -> Result<Value, Problem> {
        self.get_json(
            ConnectionKind::Audiobookshelf,
            format!("{base}{path}"),
            vec![("Authorization".into(), format!("Bearer {key}"))],
            lane,
        )
        .await
    }

    /// The test read of an Audiobookshelf connection: the user and their libraries.
    async fn abs_test(&self, base: &str, key: &str) -> Result<Found, Problem> {
        let me = self
            .abs_get(base, key, "/api/me", Lane::Interactive)
            .await?;
        if !me.is_object() || me.get("mediaProgress").is_none() {
            return Err(Problem::NotServer);
        }
        let libraries = self
            .abs_get(base, key, "/api/libraries", Lane::Interactive)
            .await?;
        let list = abs::progress_list(&me);
        let count =
            |f: bool| u32::try_from(list.iter().filter(|p| p.finished == f).count()).unwrap_or(0);
        Ok(Found {
            libraries: libraries["libraries"]
                .as_array()
                .map_or(0, |l| u32::try_from(l.len()).unwrap_or(0)),
            in_progress: count(false),
            finished: count(true),
        })
    }

    /// The Jellyfin user id of `name` and how many movies and episodes they played.
    async fn jellyfin_user(
        &self,
        base: &str,
        key: &str,
        name: Option<&str>,
    ) -> Result<(String, u32), Problem> {
        let name = name.ok_or(Problem::UserUnknown)?;
        let users = self
            .get_json(
                ConnectionKind::Jellyfin,
                format!("{base}/Users"),
                jellyfin::headers(key),
                Lane::Interactive,
            )
            .await?;
        let id = jellyfin::user_id(&users, name)?;
        let page = self
            .get_json(
                ConnectionKind::Jellyfin,
                format!("{base}{}", jellyfin::played_path(&id, 0, 1)),
                jellyfin::headers(key),
                Lane::Interactive,
            )
            .await?;
        let total = page["TotalRecordCount"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0);
        Ok((id, total))
    }

    /// The sync job [`SYNC_JOB`] of one connection (Audiobookshelf). A run claims the
    /// connection first; a second run while it works records nothing and ends.
    ///
    /// # Errors
    /// Storage errors (the job is retried).
    pub async fn sync(&self, id: Uuid) -> Result<SyncReport, ConnectionError> {
        let Some(c) = self.store.get(id).await? else {
            return Ok(SyncReport {
                skipped: true,
                ..SyncReport::default()
            });
        };
        if c.state != ConnectionState::Active || !c.kind.polled() {
            return Ok(SyncReport {
                skipped: true,
                ..SyncReport::default()
            });
        }
        let token = Uuid::now_v7();
        let now = self.app.clock.now();
        let stale = now - chrono::Duration::minutes(SYNC_STALE_MINUTES);
        if !self.store.claim_sync(id, token, now, stale).await? {
            return Ok(SyncReport {
                skipped: true,
                ..SyncReport::default()
            });
        }
        let result = self.sync_held(&c).await;
        let at = self.app.clock.now();
        let (outcome, report) = match result {
            Ok((cursor, report, title)) => (
                SyncOutcome {
                    at,
                    cursor: Some(cursor),
                    error: None,
                    failures: 0,
                    next: Some(at + chrono::Duration::minutes(SYNC_EVERY_MINUTES)),
                    state: None,
                    recorded: report.recorded,
                    title,
                },
                Ok(report),
            ),
            Err(ConnectionError::Problem(p)) => {
                let failures = c.failures.saturating_add(1);
                let refused = p == Problem::KeyRefused;
                if refused {
                    self.refused_notice(&c).await;
                }
                (
                    SyncOutcome {
                        at,
                        cursor: None,
                        error: Some(p),
                        failures,
                        next: (!refused).then(|| at + chrono::Duration::minutes(backoff(failures))),
                        state: refused.then_some(ConnectionState::Refused),
                        recorded: 0,
                        title: None,
                    },
                    Ok(SyncReport::default()),
                )
            }
            Err(other) => {
                // ours, not the server's: release the claim and let the job retry
                let failures = c.failures.saturating_add(1);
                (
                    SyncOutcome {
                        at,
                        cursor: None,
                        error: None,
                        failures,
                        next: Some(at + chrono::Duration::minutes(backoff(failures))),
                        state: None,
                        recorded: 0,
                        title: None,
                    },
                    Err(other),
                )
            }
        };
        self.store.finish_sync(id, token, &outcome).await?;
        // the person's open Settings page reads the card again
        self.app
            .events
            .publish(AppEvent {
                topic: SYNCED_TOPIC.into(),
                entity: None,
                audience: vec![c.user],
                payload: serde_json::json!({ "connection_id": id }),
            })
            .await;
        report
    }

    /// "Audiobookshelf refused the key, connect again" (design Q2).
    async fn refused_notice(&self, c: &Connection) {
        self.app
            .notifications
            .emit(
                Notification::new(
                    "integration.connection_refused",
                    Audience::Users(vec![c.user]),
                    format!("connection-refused:{}", c.id),
                )
                .arg("server", c.kind.label())
                .link("/settings/integrations".to_string()),
            )
            .await;
    }

    /// The sync of a claimed connection: the new cursor, the report and the title of the last
    /// recorded item.
    async fn sync_held(
        &self,
        c: &Connection,
    ) -> Result<(Value, SyncReport, Option<String>), ConnectionError> {
        let key = self.sealed_key(c).await?;
        let me = self
            .abs_get(&c.base_url, &key, "/api/me", Lane::BackgroundRefresh)
            .await?;
        if !me.is_object() {
            return Err(Problem::NotServer.into());
        }
        let mut list = abs::progress_list(&me);
        list.sort_by_key(|p| p.last_update);
        let newest = list.iter().map(|p| p.last_update.timestamp_millis()).max();
        let Some(since) = c.cursor["last_update"].as_i64() else {
            // the first sync only notes where the server stands: what is there already comes
            // in through "Bring in your history" with its preview (design Q10)
            let cursor = serde_json::json!({ "last_update": newest.unwrap_or(0) });
            return Ok((cursor, SyncReport::default(), None));
        };
        let user = self.app.user(c.user).await?;
        let actor = Actor {
            user_id: user.id,
            role: user.role,
        };
        let mut report = SyncReport::default();
        let mut title = None;
        let mut cursor = since;
        for remote in list
            .into_iter()
            .filter(|p| p.last_update.timestamp_millis() > since)
            .take(MAX_PER_SYNC)
        {
            match self.take(c, actor, &key, &remote).await? {
                Took::Recorded(t) => {
                    report.recorded += 1;
                    title = Some(t);
                }
                Took::Waiting => report.waiting += 1,
                Took::Nothing => {}
            }
            cursor = cursor.max(remote.last_update.timestamp_millis());
        }
        Ok((serde_json::json!({ "last_update": cursor }), report, title))
    }

    /// One remote progress: through its link, a match by ISBN or ASIN, or onto the waiting
    /// list.
    async fn take(
        &self,
        c: &Connection,
        actor: Actor,
        key: &str,
        remote: &abs::RemoteProgress,
    ) -> Result<Took, ConnectionError> {
        let link = self.store.link(c.id, &remote.item_id).await?;
        match link.as_ref().map(|l| (l.state, l.item_id)) {
            Some((LinkState::Ignored, _)) => return Ok(Took::Nothing),
            Some((LinkState::Linked, Some(item))) => {
                let link = link.clone().unwrap_or_else(|| unreachable!());
                return self.apply(c, actor, item, &link, remote).await;
            }
            _ => {}
        }
        let book = match &link {
            Some(l) if l.state == LinkState::Waiting => l.book(),
            _ => {
                let path = format!("/api/items/{}?expanded=1", urlencode(&remote.item_id));
                match self
                    .abs_get(&c.base_url, key, &path, Lane::BackgroundRefresh)
                    .await
                {
                    Ok(item) => match abs::book(&item) {
                        // podcasts and ebook-only items are not read (DEC-941, DEC-938)
                        Some(b) if b.audio => b,
                        _ => return Ok(Took::Nothing),
                    },
                    // the item is gone from the server: nothing to record
                    Err(Problem::NotServer) => return Ok(Took::Nothing),
                    Err(p) => return Err(p.into()),
                }
            }
        };
        let now = self.app.clock.now();
        if let Some(item) = self.matched(actor, &remote.item_id, &book).await? {
            let linked = Link {
                connection_id: c.id,
                remote_id: remote.item_id.clone(),
                state: LinkState::Linked,
                item_id: Some(item),
                remote: serde_json::to_value(&book).unwrap_or_default(),
                last: link
                    .as_ref()
                    .map_or_else(|| serde_json::json!({}), |l| l.last.clone()),
                updated_at: now,
            };
            self.link_import_row(actor, &remote.item_id, item).await?;
            return self.apply(c, actor, item, &linked, remote).await;
        }
        let mut memo = link.as_ref().map(Link::memo).unwrap_or_default();
        memo.pending = Some(remote.clone());
        self.store
            .put_link(&Link {
                connection_id: c.id,
                remote_id: remote.item_id.clone(),
                state: LinkState::Waiting,
                item_id: None,
                remote: serde_json::to_value(&book).unwrap_or_default(),
                last: serde_json::to_value(&memo).unwrap_or_default(),
                updated_at: now,
            })
            .await?;
        Ok(Took::Waiting)
    }

    /// The catalog item of a remote book: one a person matched before (here or in a history
    /// import), else an audiobook with its ISBN, then its ASIN.
    async fn matched(
        &self,
        actor: Actor,
        remote: &str,
        book: &abs::RemoteBook,
    ) -> Result<Option<ItemId>, ConnectionError> {
        if let Some(item) = self
            .importer
            .store()
            .item_for(actor.user_id.0, importers::AUDIOBOOKSHELF_FORMAT, remote)
            .await?
        {
            return Ok(Some(ItemId(item)));
        }
        let kind = KindId::new(AUDIOBOOK).map_err(AppError::from)?;
        let ids = book
            .isbn13
            .iter()
            .map(|i| ExternalId::new(app::EDITION_ISBN, i.clone()))
            .chain(book.asin.iter().map(|a| ExternalId::new("asin", a.clone())));
        for x in ids {
            if let Some(item) = self
                .app
                .repos
                .catalog
                .by_external_id(&kind, &x)
                .await
                .map_err(AppError::from)?
            {
                return Ok(Some(item.id));
            }
        }
        Ok(None)
    }

    /// The link a history import reads too: a row of the same remote item finds the item.
    async fn link_import_row(
        &self,
        actor: Actor,
        remote: &str,
        item: ItemId,
    ) -> Result<(), ConnectionError> {
        self.importer
            .store()
            .set_item_for(
                actor.user_id.0,
                importers::AUDIOBOOKSHELF_FORMAT,
                remote,
                item.0,
            )
            .await?;
        Ok(())
    }

    /// Record the steps of a remote progress on its item and keep what was seen.
    async fn apply(
        &self,
        c: &Connection,
        actor: Actor,
        item: ItemId,
        link: &Link,
        remote: &abs::RemoteProgress,
    ) -> Result<Took, ConnectionError> {
        let memo = link.memo();
        let completed = self
            .app
            .entry(actor, item)
            .await?
            .is_some_and(|e| e.status.value.as_str() == Status::COMPLETED);
        let (steps, seen) = abs::decide(&memo.seen, remote, completed);
        let recorded = !steps.is_empty();
        for step in steps {
            self.record(c, actor, item, &remote.item_id, &step).await?;
        }
        self.store
            .put_link(&Link {
                state: LinkState::Linked,
                item_id: Some(item),
                last: serde_json::to_value(Memo {
                    seen,
                    pending: None,
                })
                .unwrap_or_default(),
                updated_at: self.app.clock.now(),
                ..link.clone()
            })
            .await?;
        if !recorded {
            return Ok(Took::Nothing);
        }
        let title = self.app.catalog_item(item).await?.title;
        Ok(Took::Recorded(title))
    }

    async fn record(
        &self,
        c: &Connection,
        actor: Actor,
        item: ItemId,
        remote: &str,
        step: &abs::Step,
    ) -> Result<(), ConnectionError> {
        match *step {
            abs::Step::Position { seconds, at } => {
                self.app
                    .import_progress(
                        actor,
                        item,
                        Progress::Position { seconds },
                        Some(at),
                        Some(op_id(c.id, remote, "pos", at)),
                    )
                    .await?;
            }
            abs::Step::Finish { seconds, at } => {
                self.app
                    .import_progress(
                        actor,
                        item,
                        Progress::Position { seconds },
                        Some(at),
                        Some(op_id(c.id, remote, "finish", at)),
                    )
                    .await?;
                let done = self
                    .app
                    .entry(actor, item)
                    .await?
                    .is_some_and(|e| e.status.value.as_str() == Status::COMPLETED);
                if !done {
                    self.app
                        .set_status(actor, item, Status::completed(), None)
                        .await?;
                }
            }
            abs::Step::ListenAgain { at } => {
                match self
                    .app
                    .import_progress(
                        actor,
                        item,
                        Progress::Rewatch,
                        Some(at),
                        Some(op_id(c.id, remote, "again", at)),
                    )
                    .await
                {
                    // the entry is no longer Completed (the person changed it): no run
                    Err(AppError::Conflict(_) | AppError::Domain(_)) | Ok(_) => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok(())
    }

    async fn waiting(
        &self,
        actor: Actor,
        id: Uuid,
        remote: &str,
    ) -> Result<(Connection, Link), ConnectionError> {
        let c = self.mine(actor, id).await?;
        match self.store.link(id, remote).await? {
            Some(l) if l.state == LinkState::Waiting => Ok((c, l)),
            _ => Err(ConnectionError::NotFound),
        }
    }

    /// "Find it": link a waiting row with an audiobook the person chose and record what was
    /// kept for it.
    ///
    /// # Errors
    /// Not the caller's connection or no such waiting row, an item that is not an audiobook
    /// (`kind_mismatch`), app and storage errors.
    pub async fn match_waiting(
        &self,
        actor: Actor,
        id: Uuid,
        remote: &str,
        item: ItemId,
    ) -> Result<(), ConnectionError> {
        let (c, link) = self.waiting(actor, id, remote).await?;
        let catalog = self.app.catalog_item(item).await?;
        if catalog.kind.as_str() != AUDIOBOOK {
            return Err(ConnectionError::Conflict {
                code: "kind_mismatch",
                message: "choose an audiobook".into(),
            });
        }
        self.link_waiting(&c, actor, link, item).await
    }

    /// "Add by hand": an audiobook item entered by hand from what the server said (title and
    /// year; the person corrects it on the item page), linked to the row (review F-4: no
    /// ISBN or ASIN claims a shared record, no cover is taken from the server). Refused with
    /// `Conflict` when audiobooks of this title exist: "Find it" then.
    ///
    /// # Errors
    /// As [`Connections::match_waiting`]; `Conflict` for a title that is there.
    pub async fn add_waiting(
        &self,
        actor: Actor,
        id: Uuid,
        remote: &str,
    ) -> Result<ItemId, ConnectionError> {
        let (c, link) = self.waiting(actor, id, remote).await?;
        let book = link.book();
        let kind = KindId::new(AUDIOBOOK).map_err(AppError::from)?;
        let item = self
            .app
            .add_manual_item(
                kind,
                app::ItemDetails {
                    title: book.title.clone(),
                    year: book.year,
                    cover_url: None,
                },
                false,
                false,
            )
            .await?;
        self.link_waiting(&c, actor, link, item.id).await?;
        Ok(item.id)
    }

    async fn link_waiting(
        &self,
        c: &Connection,
        actor: Actor,
        link: Link,
        item: ItemId,
    ) -> Result<(), ConnectionError> {
        self.link_import_row(actor, &link.remote_id, item).await?;
        let pending = link.memo().pending;
        let linked = Link {
            state: LinkState::Linked,
            item_id: Some(item),
            updated_at: self.app.clock.now(),
            ..link
        };
        self.store.put_link(&linked).await?;
        match pending {
            Some(p) => {
                self.apply(c, actor, item, &linked, &p).await?;
            }
            None => {
                self.app.add_to_library(actor, item, None).await?;
            }
        }
        Ok(())
    }

    /// "Ignore": never ask again for this remote item.
    ///
    /// # Errors
    /// Not the caller's connection or no such waiting row, storage errors.
    pub async fn ignore_waiting(
        &self,
        actor: Actor,
        id: Uuid,
        remote: &str,
    ) -> Result<(), ConnectionError> {
        let (_, link) = self.waiting(actor, id, remote).await?;
        self.store
            .put_link(&Link {
                state: LinkState::Ignored,
                last: serde_json::json!({}),
                updated_at: self.app.clock.now(),
                ..link
            })
            .await?;
        Ok(())
    }

    /// "Bring in your history": read everything the server holds for the person and start a
    /// dry run of the import runner with it (its preview says what would be recorded; the
    /// person then runs it for real on the import page).
    ///
    /// # Errors
    /// Not the caller's connection, a [`Problem`] of the server, import errors.
    pub async fn bring_history(
        &self,
        actor: Actor,
        id: Uuid,
    ) -> Result<ImportRecord, ConnectionError> {
        let c = self.mine(actor, id).await?;
        let key = self.sealed_key(&c).await?;
        let rows = match c.kind {
            ConnectionKind::Audiobookshelf => self.abs_history(&c, &key).await?,
            ConnectionKind::Jellyfin => self.jellyfin_history(&c, &key).await?,
        };
        let mut file = Vec::new();
        for row in rows {
            serde_json::to_writer(&mut file, &row).map_err(|e| PortError(e.to_string()))?;
            file.push(b'\n');
        }
        let r = self
            .importer
            .start(actor, c.kind.history_format(), file, true)
            .await?;
        self.store.set_history(id, r.id).await?;
        Ok(r)
    }

    async fn abs_history(
        &self,
        c: &Connection,
        key: &str,
    ) -> Result<Vec<ImportRow>, ConnectionError> {
        let me = self
            .abs_get(&c.base_url, key, "/api/me", Lane::UserImport)
            .await?;
        let mut rows = Vec::new();
        for p in abs::progress_list(&me) {
            if self
                .store
                .link(c.id, &p.item_id)
                .await?
                .is_some_and(|l| l.state == LinkState::Ignored)
            {
                continue;
            }
            let path = format!("/api/items/{}?expanded=1", urlencode(&p.item_id));
            let item = match self
                .abs_get(&c.base_url, key, &path, Lane::UserImport)
                .await
            {
                Ok(item) => item,
                Err(Problem::NotServer) => continue,
                Err(e) => return Err(e.into()),
            };
            if let Some(b) = abs::book(&item).filter(|b| b.audio) {
                rows.push(abs_row(&p, &b));
            }
        }
        Ok(rows)
    }

    async fn jellyfin_history(
        &self,
        c: &Connection,
        key: &str,
    ) -> Result<Vec<ImportRow>, ConnectionError> {
        let (user, _) = self
            .jellyfin_user(&c.base_url, key, c.remote_user.as_deref())
            .await?;
        let mut items = Vec::new();
        let mut start = 0;
        loop {
            let page = self
                .get_json(
                    ConnectionKind::Jellyfin,
                    format!(
                        "{}{}",
                        c.base_url,
                        jellyfin::played_path(&user, start, jellyfin::PAGE)
                    ),
                    jellyfin::headers(key),
                    Lane::UserImport,
                )
                .await?;
            let got = page["Items"].as_array().cloned().unwrap_or_default();
            let n = got.len();
            items.extend(got);
            start += n;
            let total = page["TotalRecordCount"]
                .as_u64()
                .and_then(|t| usize::try_from(t).ok())
                .unwrap_or(0);
            if n == 0 || start >= total || start >= jellyfin::MAX_ITEMS {
                break;
            }
        }
        let series_ids = jellyfin::series_ids(&items);
        let mut series = Vec::new();
        for chunk in series_ids.chunks(jellyfin::PAGE) {
            let page = self
                .get_json(
                    ConnectionKind::Jellyfin,
                    format!("{}{}", c.base_url, jellyfin::series_path(&user, chunk)),
                    jellyfin::headers(key),
                    Lane::UserImport,
                )
                .await?;
            series.extend(page["Items"].as_array().cloned().unwrap_or_default());
        }
        Ok(jellyfin::rows(&items, &series))
    }
}

/// What one remote progress came to.
enum Took {
    Recorded(String),
    Waiting,
    Nothing,
}

/// A path segment of an id the server gave (its ids are UUIDs; anything else is escaped).
fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The import row of an Audiobookshelf book with its progress: an audiobook, matched by ISBN
/// or ASIN (no stub is made: unmatched rows wait for the person, review F-4), with its finish
/// or its position as history, keyed by the server's own times.
#[must_use]
pub fn abs_row(p: &abs::RemoteProgress, b: &abs::RemoteBook) -> ImportRow {
    let mut ids = std::collections::BTreeMap::new();
    if let Some(i) = &b.isbn13 {
        ids.insert(app::EDITION_ISBN.to_string(), i.clone());
    }
    if let Some(a) = &b.asin {
        ids.insert("asin".to_string(), a.clone());
    }
    let (status, at, seconds, what) = if p.finished {
        let at = p.finished_at.unwrap_or(p.last_update);
        let s = b
            .duration
            .or(p.duration)
            .unwrap_or(p.current_time)
            .max(p.current_time);
        ("completed", at, s, "finish")
    } else {
        ("in_progress", p.last_update, p.current_time, "pos")
    };
    let history = (seconds > 0)
        .then(|| importers::row::HistoryEntry {
            date: at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            progress: Some(serde_json::json!({"type": "position", "seconds": seconds})),
            event_id: Some(format!("{what}:{}", at.timestamp_millis())),
        })
        .into_iter()
        .collect();
    ImportRow {
        source_id: p.item_id.clone(),
        kind: AUDIOBOOK.into(),
        title: b.title.clone(),
        year: b.year,
        external_ids: ids,
        status: Some(status.into()),
        rating: None,
        notes: None,
        history,
        lists: Vec::new(),
        cover_url: None,
        edition: None,
        earlier_passes: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_backoff_grows_and_stops_at_an_hour() {
        assert_eq!(backoff(1), 1);
        assert_eq!(backoff(2), 5);
        assert_eq!(backoff(3), 15);
        assert_eq!(backoff(4), 60);
        assert_eq!(backoff(40), 60);
    }

    #[test]
    fn first_syncs_are_spread_over_the_quarter_hour() {
        let now: DateTime<Utc> = "2026-01-01T10:00:00Z".parse().unwrap();
        for n in 0..50_u128 {
            let due = first_due(Uuid::from_u128(n * 7919), now);
            assert!(due > now && due <= now + chrono::Duration::minutes(15));
        }
    }

    #[test]
    fn op_ids_follow_the_servers_times() {
        let c = Uuid::from_u128(1);
        let t: DateTime<Utc> = "2026-01-01T10:00:00Z".parse().unwrap();
        assert_eq!(op_id(c, "li", "pos", t), op_id(c, "li", "pos", t));
        assert_ne!(op_id(c, "li", "pos", t), op_id(c, "li", "finish", t));
        assert_ne!(
            op_id(c, "li", "pos", t),
            op_id(Uuid::from_u128(2), "li", "pos", t)
        );
    }

    #[test]
    fn ids_are_escaped_in_paths() {
        assert_eq!(urlencode("li_8f2a-1"), "li_8f2a-1");
        assert_eq!(urlencode("../x?y"), "..%2Fx%3Fy");
    }
}
