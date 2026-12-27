//! Storage port of the connections, with an in-memory adapter for tests.

use std::collections::HashMap;
use std::sync::Mutex;

use app::ports::PortError;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use domain::ids::UserId;
use uuid::Uuid;

use super::{Connection, ConnectionState, Link, SyncOutcome};

#[async_trait]
pub trait ConnectionStore: Send + Sync {
    /// Store a new connection with its sealed key.
    async fn insert(&self, c: &Connection, secret: &[u8]) -> Result<(), PortError>;
    async fn get(&self, id: Uuid) -> Result<Option<Connection>, PortError>;
    async fn by_user(&self, user: UserId) -> Result<Vec<Connection>, PortError>;
    /// The sealed key.
    async fn secret(&self, id: Uuid) -> Result<Option<Vec<u8>>, PortError>;
    async fn delete(&self, id: Uuid) -> Result<(), PortError>;
    /// Pause, resume (`Active`, due at `next`) or mark the key as refused.
    async fn set_state(
        &self,
        id: Uuid,
        state: ConnectionState,
        next: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<(), PortError>;
    /// Active connections of `kind` whose next sync is due at `now`.
    async fn due(&self, kind: &str, now: DateTime<Utc>, limit: u32)
    -> Result<Vec<Uuid>, PortError>;
    /// Claim the sync of `id` for `token` (#32): one conditional update that succeeds only
    /// while no run holds the connection or its holder claimed before `stale_before`.
    async fn claim_sync(
        &self,
        id: Uuid,
        token: Uuid,
        now: DateTime<Utc>,
        stale_before: DateTime<Utc>,
    ) -> Result<bool, PortError>;
    /// Write what the run holding `token` did and release the claim; `false` (nothing
    /// written) when another run took it over.
    async fn finish_sync(
        &self,
        id: Uuid,
        token: Uuid,
        outcome: &SyncOutcome,
    ) -> Result<bool, PortError>;
    /// Remember the dry run of "Bring in your history".
    async fn set_history(&self, id: Uuid, import: Uuid) -> Result<(), PortError>;
    async fn link(&self, connection: Uuid, remote: &str) -> Result<Option<Link>, PortError>;
    async fn links(&self, connection: Uuid) -> Result<Vec<Link>, PortError>;
    /// Insert or replace a link.
    async fn put_link(&self, link: &Link) -> Result<(), PortError>;
}

/// A stored connection: the row, its sealed key and the claim of a sync.
type Stored = (Connection, Vec<u8>, Option<(Uuid, DateTime<Utc>)>);

#[derive(Default)]
pub struct MemConnectionStore {
    rows: Mutex<HashMap<Uuid, Stored>>,
    links: Mutex<HashMap<(Uuid, String), Link>>,
}

#[async_trait]
impl ConnectionStore for MemConnectionStore {
    async fn insert(&self, c: &Connection, secret: &[u8]) -> Result<(), PortError> {
        self.rows
            .lock()
            .expect("rows")
            .insert(c.id, (c.clone(), secret.to_vec(), None));
        Ok(())
    }

    async fn get(&self, id: Uuid) -> Result<Option<Connection>, PortError> {
        Ok(self
            .rows
            .lock()
            .expect("rows")
            .get(&id)
            .map(|r| r.0.clone()))
    }

    async fn by_user(&self, user: UserId) -> Result<Vec<Connection>, PortError> {
        let mut out: Vec<Connection> = self
            .rows
            .lock()
            .expect("rows")
            .values()
            .filter(|r| r.0.user == user)
            .map(|r| r.0.clone())
            .collect();
        out.sort_by_key(|c| (c.created_at, c.id));
        Ok(out)
    }

    async fn secret(&self, id: Uuid) -> Result<Option<Vec<u8>>, PortError> {
        Ok(self
            .rows
            .lock()
            .expect("rows")
            .get(&id)
            .map(|r| r.1.clone()))
    }

    async fn delete(&self, id: Uuid) -> Result<(), PortError> {
        self.rows.lock().expect("rows").remove(&id);
        self.links
            .lock()
            .expect("links")
            .retain(|(c, _), _| *c != id);
        Ok(())
    }

    async fn set_state(
        &self,
        id: Uuid,
        state: ConnectionState,
        next: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<(), PortError> {
        if let Some(r) = self.rows.lock().expect("rows").get_mut(&id) {
            r.0.state = state;
            r.0.updated_at = now;
            if next.is_some() {
                r.0.next_sync_at = next;
                r.0.failures = 0;
            }
        }
        Ok(())
    }

    async fn due(
        &self,
        kind: &str,
        now: DateTime<Utc>,
        limit: u32,
    ) -> Result<Vec<Uuid>, PortError> {
        let mut due: Vec<(DateTime<Utc>, Uuid)> = self
            .rows
            .lock()
            .expect("rows")
            .values()
            .filter(|r| {
                r.0.kind.as_str() == kind
                    && r.0.state == ConnectionState::Active
                    && r.0.next_sync_at.is_some_and(|t| t <= now)
            })
            .map(|r| (r.0.next_sync_at.unwrap_or(now), r.0.id))
            .collect();
        due.sort();
        Ok(due
            .into_iter()
            .take(limit as usize)
            .map(|(_, id)| id)
            .collect())
    }

    async fn claim_sync(
        &self,
        id: Uuid,
        token: Uuid,
        now: DateTime<Utc>,
        stale_before: DateTime<Utc>,
    ) -> Result<bool, PortError> {
        let mut rows = self.rows.lock().expect("rows");
        let Some(r) = rows.get_mut(&id) else {
            return Ok(false);
        };
        if r.2.is_some_and(|(_, at)| at >= stale_before) {
            return Ok(false);
        }
        r.2 = Some((token, now));
        Ok(true)
    }

    async fn finish_sync(
        &self,
        id: Uuid,
        token: Uuid,
        outcome: &SyncOutcome,
    ) -> Result<bool, PortError> {
        let mut rows = self.rows.lock().expect("rows");
        let Some(r) = rows.get_mut(&id) else {
            return Ok(false);
        };
        if r.2.map(|(t, _)| t) != Some(token) {
            return Ok(false);
        }
        r.2 = None;
        outcome.apply(&mut r.0);
        Ok(true)
    }

    async fn set_history(&self, id: Uuid, import: Uuid) -> Result<(), PortError> {
        if let Some(r) = self.rows.lock().expect("rows").get_mut(&id) {
            r.0.history_import = Some(import);
        }
        Ok(())
    }

    async fn link(&self, connection: Uuid, remote: &str) -> Result<Option<Link>, PortError> {
        Ok(self
            .links
            .lock()
            .expect("links")
            .get(&(connection, remote.to_string()))
            .cloned())
    }

    async fn links(&self, connection: Uuid) -> Result<Vec<Link>, PortError> {
        let mut out: Vec<Link> = self
            .links
            .lock()
            .expect("links")
            .values()
            .filter(|l| l.connection_id == connection)
            .cloned()
            .collect();
        out.sort_by(|a, b| a.remote_id.cmp(&b.remote_id));
        Ok(out)
    }

    async fn put_link(&self, link: &Link) -> Result<(), PortError> {
        self.links
            .lock()
            .expect("links")
            .insert((link.connection_id, link.remote_id.clone()), link.clone());
        Ok(())
    }
}
