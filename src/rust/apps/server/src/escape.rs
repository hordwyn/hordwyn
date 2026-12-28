//! Shell-only escape hatches (addendum-1 3.3, DEC-283), used by the `cli` binary: they need
//! shell access to the server's configuration, not a browser session. Each writes an audit
//! row with actor `cli`. They open the database directly (no web server, no worker) and never
//! generate a secrets key.

use std::sync::Arc;

use anyhow::{Context, bail};
use app::App;
use app::ports::{Notification, SecretRows};
use auth::admin::{ActorKind, AdminStore, AuditEntry};
use auth::admin_pg::PgAdminStore;
use auth::secrets::{KeyRing, KeySource, LiveKeys};
use config::AppConfig;
use domain::user::{Role, User};
use serde_json::{Value, json};

/// Notifications are not sent from the shell.
struct Silent;

#[async_trait::async_trait]
impl app::ports::Notifications for Silent {
    async fn emit(&self, _n: Notification) {}
}

/// The application as a shell command uses it: the database and the job queue of the server,
/// every built-in kind, events that reach nobody (no browser is connected to this process)
/// and no notifications.
pub(crate) fn shell_app(pool: &sqlx::PgPool) -> App {
    App {
        repos: crate::pg_repos(pool),
        kinds: Arc::new(kinds::Registry::with_builtins()),
        clock: Arc::new(crate::infra::SystemClock::default()),
        ids: Arc::new(crate::infra::SystemIds),
        events: Arc::new(realtime::Bus::local()),
        jobs: Arc::new(jobs::PgQueue::new(pool.clone())),
        notifications: Arc::new(Silent),
        instance_language: app::InstanceLanguage::default(),
    }
}

/// One session `cli sessions orphaned` finds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrphanedSession {
    /// The owner's user name (the shell prints it; the panel does not, #34).
    pub owner: String,
    pub started_at: chrono::DateTime<chrono::Utc>,
    pub title: String,
}

/// The sessions of views "watched with" whose view was undone before 1.0.1 (Undo left them
/// behind, OT-22, #1); with `apply` they are deleted. Nothing else is touched.
///
/// # Errors
/// Database errors.
pub async fn orphaned_session_rows(
    pool: &sqlx::PgPool,
    apply: bool,
) -> anyhow::Result<Vec<OrphanedSession>> {
    let app = shell_app(pool);
    let found = app
        .orphaned_view_sessions(apply)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut out = Vec::new();
    for s in &found {
        let owner = app
            .user(s.owner)
            .await
            .map_or_else(|_| s.owner.0.to_string(), |u| u.username);
        let title = app
            .catalog_item(s.item_id)
            .await
            .map_or_else(|_| s.item_id.0.to_string(), |i| i.title);
        out.push(OrphanedSession {
            owner,
            started_at: s.started_at,
            title,
        });
    }
    Ok(out)
}

/// The last line of `cli sessions orphaned`.
#[must_use]
pub fn orphaned_summary(n: usize, apply: bool) -> String {
    format!(
        "{n} session(s) left behind by an undone view{}",
        match (apply, n == 0) {
            (_, true) => "; nothing to do",
            (true, false) => ", deleted",
            (false, false) => "; nothing was changed, --apply deletes them",
        }
    )
}

/// `cli sessions orphaned [--apply]` (OT-22, #1): [`orphaned_session_rows`] as lines
/// `owner  started  title`.
///
/// # Errors
/// Database errors.
pub async fn orphaned_sessions(pool: &sqlx::PgPool, apply: bool) -> anyhow::Result<String> {
    Ok(orphaned_sessions_text(
        &orphaned_session_rows(pool, apply).await?,
        apply,
    ))
}

/// The lines `cli sessions orphaned` prints for `found`.
#[must_use]
pub fn orphaned_sessions_text(found: &[OrphanedSession], apply: bool) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for s in found {
        let _ = writeln!(
            out,
            "  {}  {}  {}",
            s.owner,
            s.started_at.to_rfc3339(),
            s.title
        );
    }
    out.push_str(&orphaned_summary(found.len(), apply));
    out
}

/// One session `cli sessions backfill` fills or leaves without a step (#43).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackfilledSession {
    /// The owner's user name (the shell prints it; the panel does not, #34).
    pub owner: String,
    pub started_at: chrono::DateTime<chrono::Utc>,
    pub title: String,
    /// `view`, `play`, `copy` or the reason of a gap ([`app::BackfillGap::as_str`]).
    pub what: &'static str,
}

/// What `cli sessions backfill` found: the counts by name and one line per session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionBackfillRows {
    /// `views`, `plays`, `copies`, `undone_view`, `copy_without_view`, `no_view`.
    pub counts: std::collections::BTreeMap<String, usize>,
    pub rows: Vec<BackfilledSession>,
}

/// The step, the view and the copy origin of sessions from before 1.1.0
/// ([`app::App::backfill_sessions`], #43); with `apply` they are written.
///
/// # Errors
/// Database errors.
pub async fn session_backfill_rows(
    pool: &sqlx::PgPool,
    apply: bool,
) -> anyhow::Result<SessionBackfillRows> {
    let app = shell_app(pool);
    let found = app
        .backfill_sessions(apply)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut out = SessionBackfillRows::default();
    for key in [
        "views",
        "plays",
        "copies",
        "undone_view",
        "copy_without_view",
        "no_view",
    ] {
        out.counts.insert(key.into(), 0);
    }
    let mut all: Vec<(&domain::session::Session, &'static str, &'static str)> = Vec::new();
    all.extend(found.views.iter().map(|(s, _)| (s, "view", "views")));
    all.extend(found.plays.iter().map(|(s, _)| (s, "play", "plays")));
    all.extend(found.copies.iter().map(|(s, _)| (s, "copy", "copies")));
    all.extend(found.gaps.iter().map(|(s, g)| (s, g.as_str(), g.as_str())));
    let mut names = std::collections::HashMap::new();
    let mut titles = std::collections::HashMap::new();
    for (s, _, _) in &all {
        if let std::collections::hash_map::Entry::Vacant(v) = names.entry(s.owner) {
            v.insert(
                app.user(s.owner)
                    .await
                    .map_or_else(|_| s.owner.0.to_string(), |u| u.username),
            );
        }
        if let std::collections::hash_map::Entry::Vacant(v) = titles.entry(s.item_id) {
            v.insert(
                app.catalog_item(s.item_id)
                    .await
                    .map_or_else(|_| s.item_id.0.to_string(), |i| i.title),
            );
        }
    }
    for (s, what, key) in all {
        *out.counts.entry(key.into()).or_default() += 1;
        out.rows.push(BackfilledSession {
            owner: names[&s.owner].clone(),
            started_at: s.started_at,
            title: titles[&s.item_id].clone(),
            what,
        });
    }
    Ok(out)
}

/// The last line of `cli sessions backfill`.
#[must_use]
pub fn backfill_summary(r: &SessionBackfillRows, apply: bool) -> String {
    let c = |k: &str| r.counts.get(k).copied().unwrap_or(0);
    let filled = c("views") + c("plays") + c("copies");
    let gaps = c("undone_view") + c("copy_without_view") + c("no_view");
    format!(
        "{} view session(s) {} their step, {} play(s) their event, {} 1.0 cop(ies) their \
         origin; {gaps} session(s) stay without a step ({} of an undone view: cli sessions \
         orphaned deletes them, {} copies of a view the copier did not log, {} without a \
         view){}",
        c("views"),
        if apply { "got" } else { "would get" },
        c("plays"),
        c("copies"),
        c("undone_view"),
        c("copy_without_view"),
        c("no_view"),
        match (apply, filled == 0) {
            (_, true) => "; nothing to fill",
            (true, false) => "",
            (false, false) => "; nothing was changed, --apply writes them",
        }
    )
}

/// The lines `cli sessions backfill` prints: `what  owner  started  title`, then the
/// summary.
#[must_use]
pub fn backfill_text(r: &SessionBackfillRows, apply: bool) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for s in &r.rows {
        let _ = writeln!(
            out,
            "  {:<18} {}  {}  {}",
            s.what,
            s.owner,
            s.started_at.to_rfc3339(),
            s.title
        );
    }
    out.push_str(&backfill_summary(r, apply));
    out
}

/// `cli reindex --now` (REL-1): index everything the outbox holds in this process and wait,
/// as the worker's indexer would; for an instance without a worker (a staging copy runs
/// `--role=web` so that it sends no notification). Returns the outbox rows handled.
///
/// # Errors
/// Database or search index errors (what was indexed so far stays indexed).
pub async fn index_now(
    pool: &sqlx::PgPool,
    index: Arc<dyn app::ports::SearchIndex>,
) -> anyhow::Result<usize> {
    search::indexer::Indexer::new(shell_app(pool), pool.clone(), index)
        .drain()
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))
}

/// One key version as `cli secrets status` shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyVersionRow {
    pub version: u16,
    pub rows: u64,
    pub loaded: bool,
    pub active: bool,
}

/// `cli secrets status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretsReport {
    /// `file`, `env` or `none` (no key configured).
    pub key_source: String,
    pub key_file: String,
    pub active_version: u16,
    pub versions: Vec<KeyVersionRow>,
    /// Values on a loaded, older version (the nightly job re-encrypts them).
    pub rows_to_rewrap: u64,
    /// Values whose key version is not loaded.
    pub locked_rows: u64,
}

/// The database and stores the escape hatches need.
pub struct Escape {
    app: App,
    auth: auth::Auth,
    admin: PgAdminStore,
    rows: Vec<Arc<dyn SecretRows>>,
    /// The configured keys, if any (`None`: nothing configured; no key is generated).
    ring: Option<Arc<LiveKeys>>,
    source: KeySource,
    key_file: std::path::PathBuf,
    public_url: String,
    pool: sqlx::PgPool,
    /// Where the configuration fixes `auth.sign_in_mode` (variable name or the file) and the
    /// value it fixes; `None` when the stored setting is in force (UX3-2).
    mode_fixed: Option<(String, config::SignInMode)>,
}

fn port(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!("{e}")
}

impl Escape {
    /// Connect with the server's configuration and apply pending migrations.
    ///
    /// # Errors
    /// Unreachable database, a malformed key source.
    pub async fn open(cfg: &AppConfig) -> anyhow::Result<Self> {
        let pool = store_pg::connect(&cfg.database.url, 2)
            .await
            .context("connect to Postgres")?;
        store_pg::migrate(&pool).await.context("migrations")?;
        let opts = crate::admin_wiring::key_options(cfg);
        let (ring, source) = if opts.key_file.exists() {
            (Some(auth::secrets::read_keys(&opts)?), KeySource::File)
        } else if opts.env_keys.is_some() {
            (Some(auth::secrets::read_keys(&opts)?), KeySource::Env)
        } else {
            (None, KeySource::Ephemeral)
        };
        let ring = ring.map(|r| Arc::new(LiveKeys::new(r)));
        // without a configured key nothing can be decrypted; nothing is encrypted here either
        let cipher: Arc<dyn app::ports::SecretCipher> = match &ring {
            Some(r) => r.clone(),
            None => Arc::new(KeyRing::generate().0),
        };
        let app = shell_app(&pool);
        let auth_store = Arc::new(auth::pg::PgAuthStore::new(pool.clone(), cipher.clone()));
        let auth = auth::Auth::new(
            app.clone(),
            auth_store.clone(),
            auth::AuthSettings::default(),
        )
        .with_invites(auth_store);
        let rows = crate::admin_wiring::secret_rows(&pool, &cipher);
        Ok(Self {
            app,
            auth,
            admin: PgAdminStore::new(pool.clone(), cipher),
            rows,
            ring,
            source,
            key_file: opts.key_file,
            public_url: cfg.server.public_url.trim_end_matches('/').to_string(),
            pool,
            mode_fixed: cfg.origin("auth.sign_in_mode").map(|o| {
                let at = match o {
                    config::Origin::Env(v) => v.clone(),
                    config::Origin::File => "the configuration file".to_string(),
                };
                (at, cfg.auth.sign_in_mode)
            }),
        })
    }

    async fn audit(
        &self,
        action: &str,
        target: Option<(&str, String)>,
        detail: Value,
    ) -> anyhow::Result<()> {
        self.admin
            .audit(&Self::entry(action, target, detail))
            .await
            .map_err(|e| {
                anyhow::anyhow!("{action}: done, but the audit row could not be written: {e}")
            })
    }

    fn entry(action: &str, target: Option<(&str, String)>, detail: Value) -> AuditEntry {
        AuditEntry {
            id: uuid::Uuid::now_v7(),
            at: chrono::Utc::now(),
            actor_id: None,
            actor_kind: ActorKind::Cli,
            actor_name: None,
            action: action.into(),
            target_type: target.as_ref().map(|(t, _)| (*t).to_string()),
            target_id: target.map(|(_, id)| id),
            detail,
            client_addr: None,
            request_id: None,
        }
    }

    async fn user(&self, username: &str) -> anyhow::Result<User> {
        self.app
            .list_users()
            .await
            .map_err(port)?
            .into_iter()
            .find(|u| u.username == username)
            .with_context(|| format!("no account `{username}`"))
    }

    /// `cli admin promote <username>`: make an account admin (a wiped or lost last admin).
    ///
    /// # Errors
    /// Unknown account, storage errors.
    pub async fn promote(&self, username: &str) -> anyhow::Result<()> {
        let u = self.user(username).await?;
        let from = if u.role == Role::Admin {
            "admin"
        } else {
            "member"
        };
        self.app
            .set_role_unchecked(u.id, Role::Admin)
            .await
            .map_err(port)?;
        let detail = json!({"username": u.username, "from": from, "to": "admin"});
        self.audit("role.changed", Some(("user", u.id.0.to_string())), detail)
            .await
    }

    /// `cli admin reset-password <username>`: a one-time link (1 hour, single use).
    ///
    /// # Errors
    /// Unknown account, storage errors.
    pub async fn reset_password(&self, username: &str) -> anyhow::Result<String> {
        let u = self.user(username).await?;
        let token = self.auth.create_password_reset(u.id).await.map_err(port)?;
        let detail = json!({
            "username": u.username,
            "valid_minutes": auth::PASSWORD_RESET_MINUTES,
        });
        self.audit(
            "password_reset.created",
            Some(("user", u.id.0.to_string())),
            detail,
        )
        .await?;
        Ok(format!("{}/reset-password/{token}", self.public_url))
    }

    /// `cli admin reset-totp <username>`: remove the authenticator and its recovery codes.
    /// Returns whether one was enrolled.
    ///
    /// # Errors
    /// Unknown account, storage errors.
    pub async fn reset_totp(&self, username: &str) -> anyhow::Result<bool> {
        let u = self.user(username).await?;
        let had = self.auth.reset_totp(u.id).await.map_err(port)?;
        let detail = json!({"username": u.username, "was_enrolled": had});
        self.audit("totp.reset", Some(("user", u.id.0.to_string())), detail)
            .await?;
        Ok(had)
    }

    /// `cli admin disable-sso-only`: back to the sign-in page (`auth.sign_in_mode = page`).
    /// Returns whether anything changed.
    ///
    /// # Errors
    /// The configuration sets the mode to `auto` (change it there; the stored setting would
    /// change nothing, UX3-2), storage errors.
    pub async fn disable_sso_only(&self) -> anyhow::Result<bool> {
        match &self.mode_fixed {
            Some((at, config::SignInMode::Auto)) => bail!(
                "auth.sign_in_mode = auto is set by {at}, which wins over the stored setting; \
                 set it to `page` there (or remove it) and restart the server"
            ),
            // the configuration keeps the sign-in page in force whatever is stored
            Some((_, config::SignInMode::Page)) => return Ok(false),
            None => {}
        }
        let mut st = self.admin.settings().await.map_err(port)?;
        let from = st.sign_in_mode.clone().unwrap_or_else(|| "page".into());
        if from == "page" {
            return Ok(false);
        }
        st.sign_in_mode = Some("page".into());
        st.updated_at = Some(chrono::Utc::now());
        let detail = json!({"key": "auth.sign_in_mode", "from": from, "to": "page"});
        let row = Self::entry(
            "setting.changed",
            Some(("setting", "auth.sign_in_mode".into())),
            detail,
        );
        self.admin.put_settings(&st, &[row]).await.map_err(port)?;
        Ok(true)
    }

    /// `cli setup reopen`: the setup wizard answers again (a wiped admin account).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn setup_reopen(&self) -> anyhow::Result<()> {
        let mut st = self.admin.settings().await.map_err(port)?;
        let was = st.setup_completed_at;
        st.setup_completed_at = None;
        st.setup_step = None;
        let row = Self::entry(
            "setup.reopened",
            None,
            json!({"completed_at": was.map(|t| t.to_rfc3339())}),
        );
        self.admin.put_settings(&st, &[row]).await.map_err(port)
    }

    async fn counts(&self) -> anyhow::Result<std::collections::BTreeMap<u16, u64>> {
        let mut rows = std::collections::BTreeMap::new();
        for r in &self.rows {
            for (v, n) in r.version_counts().await.map_err(port)? {
                *rows.entry(v).or_default() += n;
            }
        }
        Ok(rows)
    }

    /// `cli secrets status`: key versions, rows per version, what is locked.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn secrets_status(&self) -> anyhow::Result<SecretsReport> {
        let rows = self.counts().await?;
        let loaded = self.ring.as_ref().map(|r| r.versions()).unwrap_or_default();
        let active = self.ring.as_ref().map_or(0, |r| r.active_version());
        let mut versions: Vec<u16> = loaded.clone();
        versions.extend(rows.keys().copied().filter(|v| !loaded.contains(v)));
        versions.sort_unstable_by(|a, b| b.cmp(a));
        let versions: Vec<KeyVersionRow> = versions
            .into_iter()
            .map(|v| KeyVersionRow {
                version: v,
                rows: rows.get(&v).copied().unwrap_or(0),
                loaded: loaded.contains(&v),
                active: v == active,
            })
            .collect();
        Ok(SecretsReport {
            key_source: match self.source {
                KeySource::File | KeySource::Generated => "file",
                KeySource::Env => "env",
                KeySource::Ephemeral => "none",
            }
            .into(),
            key_file: self.key_file.display().to_string(),
            active_version: active,
            rows_to_rewrap: versions
                .iter()
                .filter(|v| v.loaded && !v.active)
                .map(|v| v.rows)
                .sum(),
            locked_rows: versions.iter().filter(|v| !v.loaded).map(|v| v.rows).sum(),
            versions,
        })
    }

    fn key_file_only(&self) -> anyhow::Result<()> {
        if self.source != KeySource::File {
            bail!(
                "the keys do not come from the key file {} (APP__SECRETS__KEYS or none); \
                 edit that variable instead",
                self.key_file.display()
            );
        }
        Ok(())
    }

    /// `cli secrets rotate`: a new active key version in the key file; the old ones stay
    /// until nothing uses them. The server loads it on SIGHUP or restart.
    ///
    /// # Errors
    /// Keys not from the key file, I/O, storage errors.
    pub async fn secrets_rotate(&self) -> anyhow::Result<u16> {
        self.key_file_only()?;
        let v = auth::secrets::rotate_key_file(&self.key_file)?;
        self.audit("secrets.rotated", None, json!({"key_version": v}))
            .await?;
        Ok(v)
    }

    /// `cli secrets prune`: drop key versions from the key file that no stored value uses.
    ///
    /// # Errors
    /// Keys not from the key file, I/O, storage errors.
    pub async fn secrets_prune(&self) -> anyhow::Result<Vec<u16>> {
        self.key_file_only()?;
        // A process that has not reloaded still seals new values with the previous active
        // version; dropping that one now would lock them at the next restart (UX3-20).
        let active = self.ring.as_ref().map_or(0, |r| r.active_version());
        let seen = self.admin.key_versions().await.map_err(port)?;
        if !seen.iter().any(|(v, _)| *v == active) {
            bail!(
                "no server process has loaded key version {active} yet: send SIGHUP to every \
                 server and worker process (or restart them) first, then prune"
            );
        }
        let in_use: Vec<u16> = self
            .counts()
            .await?
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .map(|(v, _)| v)
            .collect();
        let dropped = auth::secrets::prune_key_file(&self.key_file, &in_use)?;
        self.audit("secrets.pruned", None, json!({"dropped": dropped}))
            .await?;
        Ok(dropped)
    }

    /// The pool (the CLI's other commands).
    #[must_use]
    pub fn pool(&self) -> &sqlx::PgPool {
        &self.pool
    }
}

/// `cli maintenance ...` (#23, DEC-929): the same flag Admin > Instance switches. It
/// connects without migrating: before an upgrade the old version's CLI switches it on.
pub struct MaintenanceCli {
    queue: jobs::PgQueue,
    admin: PgAdminStore,
}

/// What `cli maintenance status` found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaintenanceReport {
    pub state: Option<jobs::Maintenance>,
    /// Jobs a worker still holds.
    pub running: u64,
}

impl MaintenanceReport {
    /// The exit code of `cli maintenance status`: 0 when it is on and no job runs (a backup
    /// may start), 3 when it is on and jobs still run, 1 when it is off.
    #[must_use]
    pub fn exit_code(&self) -> i32 {
        match (&self.state, self.running) {
            (None, _) => 1,
            (Some(_), 0) => 0,
            (Some(_), _) => 3,
        }
    }

    #[must_use]
    pub fn text(&self) -> String {
        match &self.state {
            None => "maintenance mode is off".into(),
            Some(m) => format!(
                "maintenance mode is on since {} (by {}{}); jobs still running: {}",
                m.since.to_rfc3339(),
                m.by,
                m.note
                    .as_deref()
                    .map(|n| format!(", note: {n}"))
                    .unwrap_or_default(),
                self.running
            ),
        }
    }
}

/// How long `--wait` waits after the last job ended: longer than the web process takes to
/// read the flag again plus a write request that passed just before.
pub const MAINTENANCE_GRACE_SECS: u64 = api::admin::maintenance::POLL_SECS * 3;

impl MaintenanceCli {
    /// Connect with the server's configuration (no migration).
    ///
    /// # Errors
    /// Unreachable database.
    pub async fn open(cfg: &AppConfig) -> anyhow::Result<Self> {
        let pool = store_pg::connect(&cfg.database.url, 2)
            .await
            .context("connect to Postgres")?;
        let cipher: Arc<dyn app::ports::SecretCipher> = Arc::new(KeyRing::generate().0);
        Ok(Self {
            queue: jobs::PgQueue::new(pool.clone()),
            admin: PgAdminStore::new(pool, cipher),
        })
    }

    /// # Errors
    /// Database errors (a database without migration 0005: upgrade first).
    pub async fn status(&self) -> anyhow::Result<MaintenanceReport> {
        let state = self.queue.maintenance().await.map_err(port)?;
        let running = self.queue.running().await.map_err(port)?;
        Ok(MaintenanceReport { state, running })
    }

    /// Switch it on (audit row `maintenance.on`); `false` when it was on already.
    ///
    /// # Errors
    /// Database errors.
    pub async fn on(&self, note: Option<&str>) -> anyhow::Result<bool> {
        if note.is_some_and(|n| n.chars().count() > api::admin::maintenance::NOTE_MAX) {
            bail!(
                "the note has at most {} characters",
                api::admin::maintenance::NOTE_MAX
            );
        }
        let on = self
            .queue
            .maintenance_on("cli", note, chrono::Utc::now())
            .await
            .map_err(port)?;
        if on {
            self.audit("maintenance.on", json!({ "note": note }))
                .await?;
        }
        Ok(on)
    }

    /// Switch it off (audit row `maintenance.off`); `false` when it was off already.
    ///
    /// # Errors
    /// Database errors.
    pub async fn off(&self) -> anyhow::Result<bool> {
        let off = self.queue.maintenance_off().await.map_err(port)?;
        if off {
            self.audit("maintenance.off", json!({})).await?;
        }
        Ok(off)
    }

    /// Wait until no job runs, then [`MAINTENANCE_GRACE_SECS`] more; `progress` is told the
    /// running count while it waits.
    ///
    /// # Errors
    /// Database errors, or maintenance mode was switched off meanwhile.
    pub async fn wait(&self, progress: impl Fn(u64)) -> anyhow::Result<()> {
        loop {
            let r = self.status().await?;
            if r.state.is_none() {
                bail!("maintenance mode was switched off while waiting");
            }
            if r.running == 0 {
                break;
            }
            progress(r.running);
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
        tokio::time::sleep(std::time::Duration::from_secs(MAINTENANCE_GRACE_SECS)).await;
        Ok(())
    }

    async fn audit(&self, action: &str, detail: Value) -> anyhow::Result<()> {
        self.admin
            .audit(&Escape::entry(action, None, detail))
            .await
            .map_err(|e| {
                anyhow::anyhow!("{action}: done, but the audit row could not be written: {e}")
            })
    }
}
