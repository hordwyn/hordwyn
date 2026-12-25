//! Maintenance mode (#23): one flag in the database pauses every worker.
//!
//! While `instance_settings.maintenance_since` is set, [`PgQueue::claim`] hands out no job
//! and [`PgQueue::tick_cron`] enqueues nothing, in every process that shares the database,
//! within one poll interval and with no channel between them. Jobs that run already finish.
//! Cron schedules keep their `next_run_at`, so a due occurrence is enqueued once afterwards.

use chrono::{DateTime, Utc};

use crate::{PgQueue, QueueError};

/// Job kinds a worker still claims in maintenance mode. Empty today. This is the hook for
/// the dry runs of the task executor (#34, `docs/design/task-executor.md` Q7): a kind that
/// only reads may be listed here, and nothing else changes in the claim.
pub const RUNS_IN_MAINTENANCE: &[&str] = &[];

/// Who switched maintenance mode on, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Maintenance {
    pub since: DateTime<Utc>,
    /// An admin's user name, or `cli`.
    pub by: String,
    pub note: Option<String>,
}

impl PgQueue {
    /// The maintenance state; `None` while it is off.
    ///
    /// # Errors
    /// Database errors.
    pub async fn maintenance(&self) -> Result<Option<Maintenance>, QueueError> {
        let row = sqlx::query!(
            "SELECT maintenance_since, maintenance_by, maintenance_note
             FROM instance_settings WHERE id AND maintenance_since IS NOT NULL"
        )
        .fetch_optional(self.pool())
        .await?;
        Ok(row.and_then(|r| {
            Some(Maintenance {
                since: r.maintenance_since?,
                by: r.maintenance_by.unwrap_or_default(),
                note: r.maintenance_note,
            })
        }))
    }

    /// Switch maintenance mode on. Returns `false` and changes nothing when it is on
    /// already (the first caller's name, time and note stay).
    ///
    /// # Errors
    /// Database errors.
    pub async fn maintenance_on(
        &self,
        by: &str,
        note: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<bool, QueueError> {
        let done = sqlx::query!(
            "INSERT INTO instance_settings (id, maintenance_since, maintenance_by, maintenance_note)
             VALUES (true, $1, $2, $3)
             ON CONFLICT (id) DO UPDATE SET maintenance_since = EXCLUDED.maintenance_since,
                 maintenance_by = EXCLUDED.maintenance_by,
                 maintenance_note = EXCLUDED.maintenance_note
             WHERE instance_settings.maintenance_since IS NULL",
            now,
            by,
            note
        )
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Switch maintenance mode off. Returns `false` when it was off already.
    ///
    /// # Errors
    /// Database errors.
    pub async fn maintenance_off(&self) -> Result<bool, QueueError> {
        let done = sqlx::query!(
            "UPDATE instance_settings SET maintenance_since = NULL, maintenance_by = NULL,
                 maintenance_note = NULL
             WHERE id AND maintenance_since IS NOT NULL"
        )
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Jobs a worker holds right now (claimed, lease not lapsed): what `cli maintenance on
    /// --wait` waits for.
    ///
    /// # Errors
    /// Database errors.
    pub async fn running(&self) -> Result<u64, QueueError> {
        let n = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "n!" FROM jobs WHERE state = 'running' AND locked_until >= now()"#
        )
        .fetch_one(self.pool())
        .await?;
        Ok(u64::try_from(n).unwrap_or(0))
    }
}
