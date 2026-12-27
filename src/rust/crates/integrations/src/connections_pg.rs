//! Postgres adapter of [`ConnectionStore`] (store-pg migration
//! `0006_integration_connections.sql`), and the key column for the secrets registry.

use app::ports::{
    PortError, RepoError, RepoResult, RewrapBatch, SecretCipher, SecretRows, SecretSlot,
};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use domain::ids::{ItemId, UserId};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use crate::connections::{
    CONNECTION_PURPOSE, Connection, ConnectionKind, ConnectionState, ConnectionStore, Link,
    LinkState, SyncOutcome,
};

#[allow(clippy::needless_pass_by_value)]
fn pe(e: sqlx::Error) -> PortError {
    PortError(format!("connections db: {e}"))
}

#[allow(clippy::needless_pass_by_value)]
fn re(e: sqlx::Error) -> RepoError {
    RepoError::Backend(format!("connections db: {e}"))
}

#[derive(Clone)]
pub struct PgConnectionStore {
    pool: PgPool,
}

impl PgConnectionStore {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

struct Row {
    id: Uuid,
    user_id: Uuid,
    kind: String,
    base_url: String,
    remote_user: Option<String>,
    state: String,
    cursor: Value,
    next_sync_at: Option<DateTime<Utc>>,
    failures: i32,
    last_sync_at: Option<DateTime<Utc>>,
    last_error: Option<String>,
    last_recorded: i32,
    last_title: Option<String>,
    history_import: Option<Uuid>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl Row {
    fn into_connection(self) -> Option<Connection> {
        Some(Connection {
            id: self.id,
            user: UserId(self.user_id),
            kind: ConnectionKind::parse(&self.kind).ok()?,
            base_url: self.base_url,
            remote_user: self.remote_user,
            state: ConnectionState::parse(&self.state),
            cursor: self.cursor,
            next_sync_at: self.next_sync_at,
            failures: u32::try_from(self.failures).unwrap_or(0),
            last_sync_at: self.last_sync_at,
            last_error: self.last_error,
            last_recorded: u32::try_from(self.last_recorded).unwrap_or(0),
            last_title: self.last_title,
            history_import: self.history_import,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

struct LinkRow {
    connection_id: Uuid,
    remote_id: String,
    state: String,
    item_id: Option<Uuid>,
    remote: Value,
    last: Value,
    updated_at: DateTime<Utc>,
}

impl From<LinkRow> for Link {
    fn from(r: LinkRow) -> Self {
        Self {
            connection_id: r.connection_id,
            remote_id: r.remote_id,
            state: LinkState::parse(&r.state),
            item_id: r.item_id.map(ItemId),
            remote: r.remote,
            last: r.last,
            updated_at: r.updated_at,
        }
    }
}

#[async_trait]
impl ConnectionStore for PgConnectionStore {
    async fn insert(&self, c: &Connection, secret: &[u8]) -> Result<(), PortError> {
        sqlx::query!(
            "INSERT INTO integration_connections (id, user_id, kind, base_url, remote_user,
                 secret, state, cursor, next_sync_at, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
            c.id,
            c.user.0,
            c.kind.as_str(),
            c.base_url,
            c.remote_user,
            secret,
            c.state.as_str(),
            c.cursor,
            c.next_sync_at,
            c.created_at,
            c.updated_at
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn get(&self, id: Uuid) -> Result<Option<Connection>, PortError> {
        Ok(sqlx::query_as!(
            Row,
            "SELECT id, user_id, kind, base_url, remote_user, state, cursor, next_sync_at,
                    failures, last_sync_at, last_error, last_recorded, last_title,
                    history_import, created_at, updated_at
             FROM integration_connections WHERE id = $1",
            id
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(pe)?
        .and_then(Row::into_connection))
    }

    async fn by_user(&self, user: UserId) -> Result<Vec<Connection>, PortError> {
        Ok(sqlx::query_as!(
            Row,
            "SELECT id, user_id, kind, base_url, remote_user, state, cursor, next_sync_at,
                    failures, last_sync_at, last_error, last_recorded, last_title,
                    history_import, created_at, updated_at
             FROM integration_connections WHERE user_id = $1 ORDER BY created_at, id",
            user.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(pe)?
        .into_iter()
        .filter_map(Row::into_connection)
        .collect())
    }

    async fn secret(&self, id: Uuid) -> Result<Option<Vec<u8>>, PortError> {
        sqlx::query_scalar!(
            "SELECT secret FROM integration_connections WHERE id = $1",
            id
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(pe)
    }

    async fn delete(&self, id: Uuid) -> Result<(), PortError> {
        sqlx::query!("DELETE FROM integration_connections WHERE id = $1", id)
            .execute(&self.pool)
            .await
            .map_err(pe)?;
        Ok(())
    }

    async fn set_state(
        &self,
        id: Uuid,
        state: ConnectionState,
        next: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<(), PortError> {
        sqlx::query!(
            "UPDATE integration_connections SET state = $2, updated_at = $4,
                 next_sync_at = COALESCE($3, next_sync_at),
                 failures = CASE WHEN $3::timestamptz IS NULL THEN failures ELSE 0 END
             WHERE id = $1",
            id,
            state.as_str(),
            next,
            now
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn due(
        &self,
        kind: &str,
        now: DateTime<Utc>,
        limit: u32,
    ) -> Result<Vec<Uuid>, PortError> {
        sqlx::query_scalar!(
            "SELECT id FROM integration_connections
             WHERE state = 'active' AND kind = $1 AND next_sync_at <= $2
             ORDER BY next_sync_at LIMIT $3",
            kind,
            now,
            i64::from(limit)
        )
        .fetch_all(&self.pool)
        .await
        .map_err(pe)
    }

    async fn claim_sync(
        &self,
        id: Uuid,
        token: Uuid,
        now: DateTime<Utc>,
        stale_before: DateTime<Utc>,
    ) -> Result<bool, PortError> {
        let done = sqlx::query!(
            "UPDATE integration_connections SET sync_token = $2, sync_claimed_at = $3
             WHERE id = $1 AND (sync_token IS NULL OR sync_claimed_at < $4)",
            id,
            token,
            now,
            stale_before
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(done.rows_affected() == 1)
    }

    async fn finish_sync(&self, id: Uuid, token: Uuid, o: &SyncOutcome) -> Result<bool, PortError> {
        let done = sqlx::query!(
            "UPDATE integration_connections SET sync_token = NULL, sync_claimed_at = NULL,
                 cursor = COALESCE($3, cursor), last_sync_at = $4, last_error = $5,
                 failures = $6, next_sync_at = $7, state = COALESCE($8, state),
                 last_recorded = $9, last_title = COALESCE($10, last_title), updated_at = $4
             WHERE id = $1 AND sync_token = $2",
            id,
            token,
            o.cursor,
            o.at,
            o.error.as_ref().map(crate::connections::Problem::code),
            i32::try_from(o.failures).unwrap_or(i32::MAX),
            o.next,
            o.state.map(ConnectionState::as_str),
            i32::try_from(o.recorded).unwrap_or(i32::MAX),
            o.title
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(done.rows_affected() == 1)
    }

    async fn set_history(&self, id: Uuid, import: Uuid) -> Result<(), PortError> {
        sqlx::query!(
            "UPDATE integration_connections SET history_import = $2 WHERE id = $1",
            id,
            import
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn link(&self, connection: Uuid, remote: &str) -> Result<Option<Link>, PortError> {
        Ok(sqlx::query_as!(
            LinkRow,
            "SELECT connection_id, remote_id, state, item_id, remote, last, updated_at
             FROM integration_links WHERE connection_id = $1 AND remote_id = $2",
            connection,
            remote
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(pe)?
        .map(Link::from))
    }

    async fn links(&self, connection: Uuid) -> Result<Vec<Link>, PortError> {
        Ok(sqlx::query_as!(
            LinkRow,
            "SELECT connection_id, remote_id, state, item_id, remote, last, updated_at
             FROM integration_links WHERE connection_id = $1 ORDER BY remote_id",
            connection
        )
        .fetch_all(&self.pool)
        .await
        .map_err(pe)?
        .into_iter()
        .map(Link::from)
        .collect())
    }

    async fn put_link(&self, l: &Link) -> Result<(), PortError> {
        sqlx::query!(
            "INSERT INTO integration_links (connection_id, remote_id, state, item_id, remote,
                 last, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (connection_id, remote_id) DO UPDATE SET state = EXCLUDED.state,
                 item_id = EXCLUDED.item_id, remote = EXCLUDED.remote, last = EXCLUDED.last,
                 updated_at = EXCLUDED.updated_at",
            l.connection_id,
            l.remote_id,
            l.state.as_str(),
            l.item_id.map(|i| i.0),
            l.remote,
            l.last,
            l.updated_at
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }
}

fn slot(row: &str) -> SecretSlot<'_> {
    SecretSlot {
        purpose: CONNECTION_PURPOSE,
        row,
        field: "key",
    }
}

/// The connection keys for the re-wrap job and `cli secrets status` (UX3-1). Keys are always
/// sealed when they are written, so there is nothing in plain text to seal.
#[async_trait]
impl SecretRows for PgConnectionStore {
    fn purpose(&self) -> &'static str {
        CONNECTION_PURPOSE
    }

    async fn seal_plaintext(&self, _cipher: &dyn SecretCipher) -> RepoResult<u64> {
        Ok(0)
    }

    async fn version_counts(&self) -> RepoResult<Vec<(u16, u64)>> {
        let rows = sqlx::query!(
            r#"SELECT (get_byte(secret, 1) * 256 + get_byte(secret, 2))::int AS "v!",
                      COUNT(*) AS "n!"
               FROM integration_connections WHERE length(secret) >= 3
               GROUP BY 1 ORDER BY 1"#
        )
        .fetch_all(&self.pool)
        .await
        .map_err(re)?;
        Ok(rows
            .into_iter()
            .filter_map(|r| Some((u16::try_from(r.v).ok()?, u64::try_from(r.n).ok()?)))
            .collect())
    }

    async fn rewrap_batch(
        &self,
        cipher: &dyn SecretCipher,
        active: u16,
        after: Option<Uuid>,
        limit: u32,
    ) -> RepoResult<RewrapBatch> {
        let rows = sqlx::query!(
            r#"SELECT id, secret FROM integration_connections
               WHERE ($3::uuid IS NULL OR id > $3)
                 AND CASE WHEN length(secret) >= 3
                     THEN get_byte(secret, 1) * 256 + get_byte(secret, 2) <> $1
                     ELSE false END
               ORDER BY id LIMIT $2"#,
            i32::from(active),
            i64::from(limit),
            after
        )
        .fetch_all(&self.pool)
        .await
        .map_err(re)?;
        let last = rows.last().map(|r| r.id);
        let (mut done, mut locked) = (0, 0);
        for r in rows {
            let row = r.id.to_string();
            match cipher.rewrap(slot(&row), &r.secret) {
                Ok(Some(new)) => {
                    done += sqlx::query!(
                        "UPDATE integration_connections SET secret = $3
                         WHERE id = $1 AND secret = $2",
                        r.id,
                        r.secret,
                        new
                    )
                    .execute(&self.pool)
                    .await
                    .map_err(re)?
                    .rows_affected();
                }
                Ok(None) => {}
                Err(_) => locked += 1,
            }
        }
        Ok(RewrapBatch {
            rewrapped: done,
            locked,
            last,
        })
    }
}
