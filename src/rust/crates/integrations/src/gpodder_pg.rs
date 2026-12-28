//! Postgres adapter of [`GpodderStore`] (store-pg migration `0009_podcast_sync.sql`).

use app::ports::PortError;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use domain::ids::{ItemId, UserId};
use sqlx::PgPool;
use uuid::Uuid;

use crate::gpodder::protocol::{EpisodeKey, KeyCandidate, assign_numbers};
use crate::gpodder::{
    ActionState, Device, DevicePassword, FeedRow, FeedState, GpodderStore, StoredAction,
};

#[allow(clippy::needless_pass_by_value)]
fn pe(e: sqlx::Error) -> PortError {
    PortError(format!("podcast sync db: {e}"))
}

fn int(n: u32) -> Result<i32, PortError> {
    i32::try_from(n).map_err(|_| PortError("number out of range".into()))
}

fn uint(n: i32) -> u32 {
    u32::try_from(n).unwrap_or(0)
}

fn secs(n: Option<i64>) -> Option<i32> {
    n.map(|v| i32::try_from(v).unwrap_or(i32::MAX))
}

#[derive(Clone)]
pub struct PgGpodderStore {
    pool: PgPool,
}

impl PgGpodderStore {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

struct PasswordRow {
    id: Uuid,
    user_id: Uuid,
    name: String,
    created_at: DateTime<Utc>,
    last_used_at: Option<DateTime<Utc>>,
}

impl From<PasswordRow> for DevicePassword {
    fn from(r: PasswordRow) -> Self {
        Self {
            id: r.id,
            user: UserId(r.user_id),
            name: r.name,
            created_at: r.created_at,
            last_used_at: r.last_used_at,
        }
    }
}

struct FeedDb {
    feed_url: String,
    subscribed: bool,
    changed: Option<i64>,
    link_state: String,
    item_id: Option<Uuid>,
    planned: bool,
    updated_at: DateTime<Utc>,
}

impl From<FeedDb> for FeedRow {
    fn from(r: FeedDb) -> Self {
        Self {
            feed_url: r.feed_url,
            subscribed: r.subscribed,
            changed: r.changed,
            state: FeedState::parse(&r.link_state),
            item_id: r.item_id.map(ItemId),
            planned: r.planned,
            updated_at: r.updated_at,
        }
    }
}

struct ActionDb {
    id: Uuid,
    user_id: Uuid,
    feed_url: String,
    episode_url: String,
    guid: Option<String>,
    device_id: Option<String>,
    action: String,
    at: DateTime<Utc>,
    started: Option<i32>,
    position: Option<i32>,
    total: Option<i32>,
    uploaded: i64,
    state: String,
    item_id: Option<Uuid>,
    season: Option<i32>,
    number: Option<i32>,
}

impl From<ActionDb> for StoredAction {
    fn from(r: ActionDb) -> Self {
        let episode = match (r.item_id, r.season, r.number) {
            (Some(i), Some(s), Some(n)) => Some((ItemId(i), uint(s), uint(n))),
            _ => None,
        };
        Self {
            id: r.id,
            user: UserId(r.user_id),
            feed_url: r.feed_url,
            episode_url: r.episode_url,
            guid: r.guid,
            device: r.device_id,
            action: r.action,
            at: r.at,
            started: r.started.map(i64::from),
            position: r.position.map(i64::from),
            total: r.total.map(i64::from),
            uploaded: r.uploaded,
            state: ActionState::parse(&r.state),
            episode,
        }
    }
}

#[async_trait]
impl GpodderStore for PgGpodderStore {
    async fn insert_password(&self, p: &DevicePassword, hash: &str) -> Result<(), PortError> {
        sqlx::query!(
            "INSERT INTO gpodder_passwords (id, user_id, name, password_hash, created_at)
             VALUES ($1, $2, $3, $4, $5)",
            p.id,
            p.user.0,
            p.name,
            hash,
            p.created_at
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn passwords(&self, user: UserId) -> Result<Vec<DevicePassword>, PortError> {
        Ok(sqlx::query_as!(
            PasswordRow,
            "SELECT id, user_id, name, created_at, last_used_at FROM gpodder_passwords
             WHERE user_id = $1 ORDER BY created_at, id",
            user.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(pe)?
        .into_iter()
        .map(DevicePassword::from)
        .collect())
    }

    async fn delete_password(&self, user: UserId, id: Uuid) -> Result<bool, PortError> {
        // the sessions made with it go with it (ON DELETE CASCADE)
        let done = sqlx::query!(
            "DELETE FROM gpodder_passwords WHERE id = $1 AND user_id = $2",
            id,
            user.0
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(done.rows_affected() == 1)
    }

    async fn password_by_hash(&self, hash: &str) -> Result<Option<DevicePassword>, PortError> {
        Ok(sqlx::query_as!(
            PasswordRow,
            "SELECT id, user_id, name, created_at, last_used_at FROM gpodder_passwords
             WHERE password_hash = $1",
            hash
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(pe)?
        .map(DevicePassword::from))
    }

    async fn touch_password(&self, id: Uuid, at: DateTime<Utc>) -> Result<(), PortError> {
        sqlx::query!(
            "UPDATE gpodder_passwords SET last_used_at = $2 WHERE id = $1",
            id,
            at
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn insert_session(
        &self,
        hash: &str,
        user: UserId,
        password: Uuid,
        expires: DateTime<Utc>,
    ) -> Result<(), PortError> {
        // ended sessions of the person go with a new one
        sqlx::query!(
            "WITH ended AS (DELETE FROM gpodder_sessions WHERE user_id = $2 AND expires_at < now())
             INSERT INTO gpodder_sessions (session_hash, user_id, password_id, expires_at)
             VALUES ($1, $2, $3, $4)",
            hash,
            user.0,
            password,
            expires
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn session(&self, hash: &str, now: DateTime<Utc>) -> Result<Option<UserId>, PortError> {
        Ok(sqlx::query_scalar!(
            "SELECT user_id FROM gpodder_sessions WHERE session_hash = $1 AND expires_at > $2",
            hash,
            now
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(pe)?
        .map(UserId))
    }

    async fn delete_session(&self, hash: &str) -> Result<(), PortError> {
        sqlx::query!("DELETE FROM gpodder_sessions WHERE session_hash = $1", hash)
            .execute(&self.pool)
            .await
            .map_err(pe)?;
        Ok(())
    }

    async fn devices(&self, user: UserId) -> Result<Vec<Device>, PortError> {
        Ok(sqlx::query!(
            "SELECT device_id, caption, device_type, updated_at FROM gpodder_devices
             WHERE user_id = $1 ORDER BY device_id",
            user.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(pe)?
        .into_iter()
        .map(|r| Device {
            id: r.device_id,
            caption: r.caption,
            kind: r.device_type,
            updated_at: r.updated_at,
        })
        .collect())
    }

    async fn put_device(
        &self,
        user: UserId,
        id: &str,
        caption: Option<&str>,
        kind: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<(), PortError> {
        sqlx::query!(
            "INSERT INTO gpodder_devices (user_id, device_id, caption, device_type, updated_at)
             VALUES ($1, $2, COALESCE($3, ''), COALESCE($4, 'other'), $5)
             ON CONFLICT (user_id, device_id) DO UPDATE SET
                 caption = COALESCE($3, gpodder_devices.caption),
                 device_type = COALESCE($4, gpodder_devices.device_type),
                 updated_at = $5",
            user.0,
            id,
            caption,
            kind,
            now
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn change_subscriptions(
        &self,
        user: UserId,
        add: &[String],
        remove: &[String],
        ts: i64,
        now: DateTime<Utc>,
    ) -> Result<(), PortError> {
        let mut tx = self.pool.begin().await.map_err(pe)?;
        for (list, on) in [(add, true), (remove, false)] {
            sqlx::query!(
                "INSERT INTO gpodder_feeds (user_id, feed_url, subscribed, changed, updated_at)
                 SELECT $1, u, $3, $4, $5 FROM UNNEST($2::text[]) AS t (u)
                 ON CONFLICT (user_id, feed_url) DO UPDATE SET subscribed = EXCLUDED.subscribed,
                     changed = EXCLUDED.changed, updated_at = EXCLUDED.updated_at",
                user.0,
                list,
                on,
                ts,
                now
            )
            .execute(&mut *tx)
            .await
            .map_err(pe)?;
        }
        tx.commit().await.map_err(pe)
    }

    async fn subscription_changes(
        &self,
        user: UserId,
        since: i64,
    ) -> Result<Vec<(String, bool)>, PortError> {
        Ok(sqlx::query!(
            "SELECT feed_url, subscribed FROM gpodder_feeds
             WHERE user_id = $1 AND changed >= $2 ORDER BY feed_url",
            user.0,
            since
        )
        .fetch_all(&self.pool)
        .await
        .map_err(pe)?
        .into_iter()
        .map(|r| (r.feed_url, r.subscribed))
        .collect())
    }

    async fn feeds(&self, user: UserId) -> Result<Vec<FeedRow>, PortError> {
        Ok(sqlx::query_as!(
            FeedDb,
            "SELECT feed_url, subscribed, changed, link_state, item_id, planned, updated_at
             FROM gpodder_feeds WHERE user_id = $1 ORDER BY feed_url",
            user.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(pe)?
        .into_iter()
        .map(FeedRow::from)
        .collect())
    }

    async fn ensure_feeds(
        &self,
        user: UserId,
        urls: &[String],
        now: DateTime<Utc>,
    ) -> Result<(), PortError> {
        sqlx::query!(
            "INSERT INTO gpodder_feeds (user_id, feed_url, updated_at)
             SELECT $1, u, $3 FROM UNNEST($2::text[]) AS t (u)
             ON CONFLICT (user_id, feed_url) DO NOTHING",
            user.0,
            urls,
            now
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn set_feed(
        &self,
        user: UserId,
        url: &str,
        state: FeedState,
        item: Option<ItemId>,
        now: DateTime<Utc>,
    ) -> Result<(), PortError> {
        sqlx::query!(
            "INSERT INTO gpodder_feeds (user_id, feed_url, link_state, item_id, updated_at)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (user_id, feed_url) DO UPDATE SET link_state = $3, item_id = $4,
                 updated_at = $5",
            user.0,
            url,
            state.as_str(),
            item.map(|i| i.0),
            now
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn set_planned(&self, user: UserId, url: &str) -> Result<(), PortError> {
        sqlx::query!(
            "UPDATE gpodder_feeds SET planned = true WHERE user_id = $1 AND feed_url = $2",
            user.0,
            url
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn insert_actions(&self, actions: &[StoredAction]) -> Result<u32, PortError> {
        let mut n = 0_u32;
        let mut tx = self.pool.begin().await.map_err(pe)?;
        for a in actions {
            let done = sqlx::query!(
                "INSERT INTO gpodder_actions (id, user_id, feed_url, episode_url, guid, device_id,
                     action, at, started, position, total, uploaded, state)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
                 ON CONFLICT DO NOTHING",
                a.id,
                a.user.0,
                a.feed_url,
                a.episode_url,
                a.guid,
                a.device,
                a.action,
                a.at,
                secs(a.started),
                secs(a.position),
                secs(a.total),
                a.uploaded,
                a.state.as_str()
            )
            .execute(&mut *tx)
            .await
            .map_err(pe)?;
            if done.rows_affected() == 1 {
                n += 1;
            }
        }
        tx.commit().await.map_err(pe)?;
        Ok(n)
    }

    async fn actions_since(
        &self,
        user: UserId,
        since: i64,
    ) -> Result<Vec<StoredAction>, PortError> {
        Ok(sqlx::query_as!(
            ActionDb,
            "SELECT id, user_id, feed_url, episode_url, guid, device_id, action, at, started,
                    position, total, uploaded, state, item_id, season, number
             FROM gpodder_actions WHERE user_id = $1 AND uploaded >= $2
             ORDER BY uploaded, at, id",
            user.0,
            since
        )
        .fetch_all(&self.pool)
        .await
        .map_err(pe)?
        .into_iter()
        .map(StoredAction::from)
        .collect())
    }

    async fn open_actions(&self, user: UserId, limit: u32) -> Result<Vec<StoredAction>, PortError> {
        Ok(sqlx::query_as!(
            ActionDb,
            "SELECT id, user_id, feed_url, episode_url, guid, device_id, action, at, started,
                    position, total, uploaded, state, item_id, season, number
             FROM gpodder_actions
             WHERE user_id = $1 AND state IN ('new', 'waiting_feed', 'waiting_episode')
             ORDER BY at, id LIMIT $2",
            user.0,
            i64::from(limit)
        )
        .fetch_all(&self.pool)
        .await
        .map_err(pe)?
        .into_iter()
        .map(StoredAction::from)
        .collect())
    }

    async fn set_action(
        &self,
        id: Uuid,
        state: ActionState,
        episode: Option<(ItemId, u32, u32)>,
    ) -> Result<(), PortError> {
        let (item, season, number) = match episode {
            Some((i, s, n)) => (Some(i.0), Some(int(s)?), Some(int(n)?)),
            None => (None, None, None),
        };
        sqlx::query!(
            "UPDATE gpodder_actions SET state = $2,
                 item_id = COALESCE($3, item_id), season = COALESCE($4, season),
                 number = COALESCE($5, number)
             WHERE id = $1",
            id,
            state.as_str(),
            item,
            season,
            number
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn reopen_actions(&self, user: UserId, feed: &str) -> Result<(), PortError> {
        sqlx::query!(
            "UPDATE gpodder_actions SET state = 'new'
             WHERE user_id = $1 AND feed_url = $2
               AND state IN ('waiting_feed', 'waiting_episode')",
            user.0,
            feed
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn feed_item(&self, url: &str) -> Result<Option<ItemId>, PortError> {
        Ok(
            sqlx::query_scalar!("SELECT item_id FROM podcast_feeds WHERE feed_url = $1", url)
                .fetch_optional(&self.pool)
                .await
                .map_err(pe)?
                .map(ItemId),
        )
    }

    async fn put_feed_item(&self, url: &str, item: ItemId) -> Result<(), PortError> {
        // a podcast keeps the first address it was found by; another address of it is
        // looked up again (and found as the same item)
        sqlx::query!(
            "INSERT INTO podcast_feeds (item_id, feed_url) VALUES ($1, $2)
             ON CONFLICT (item_id) DO UPDATE SET feed_url = $2
                 WHERE podcast_feeds.feed_url IS NULL
                   AND NOT EXISTS (SELECT 1 FROM podcast_feeds f WHERE f.feed_url = $2)",
            item.0,
            url
        )
        .execute(&self.pool)
        .await
        .map(|_| ())
        .or_else(|e| match &e {
            // the address is another podcast's already (two lookups at once)
            sqlx::Error::Database(d) if d.is_unique_violation() => Ok(()),
            _ => Err(pe(e)),
        })
    }

    async fn episodes_fetched(&self, item: ItemId) -> Result<Option<DateTime<Utc>>, PortError> {
        Ok(sqlx::query_scalar!(
            "SELECT episodes_fetched_at FROM podcast_feeds WHERE item_id = $1",
            item.0
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(pe)?
        .flatten())
    }

    async fn set_episodes_fetched(&self, item: ItemId, at: DateTime<Utc>) -> Result<(), PortError> {
        sqlx::query!(
            "INSERT INTO podcast_feeds (item_id, episodes_fetched_at) VALUES ($1, $2)
             ON CONFLICT (item_id) DO UPDATE SET episodes_fetched_at = $2",
            item.0,
            at
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn episode_keys(&self, item: ItemId) -> Result<Vec<EpisodeKey>, PortError> {
        Ok(sqlx::query!(
            "SELECT season, number, media_url, guid FROM podcast_episode_keys
             WHERE item_id = $1 ORDER BY season, number",
            item.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(pe)?
        .into_iter()
        .map(|r| EpisodeKey {
            season: uint(r.season),
            number: uint(r.number),
            media_url: r.media_url,
            guid: r.guid,
        })
        .collect())
    }

    async fn add_episode_keys(
        &self,
        item: ItemId,
        candidates: &[KeyCandidate],
    ) -> Result<Vec<EpisodeKey>, PortError> {
        let mut tx = self.pool.begin().await.map_err(pe)?;
        // one run at a time gives the podcast's numbers (#32): the second waits here and
        // then sees the first one's keys
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended('podcast_episode_keys:' || $1::text, 0))",
            item.0.to_string()
        )
        .execute(&mut *tx)
        .await
        .map_err(pe)?;
        let existing: Vec<EpisodeKey> = sqlx::query!(
            "SELECT season, number, media_url, guid FROM podcast_episode_keys
             WHERE item_id = $1 ORDER BY season, number",
            item.0
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(pe)?
        .into_iter()
        .map(|r| EpisodeKey {
            season: uint(r.season),
            number: uint(r.number),
            media_url: r.media_url,
            guid: r.guid,
        })
        .collect();
        let added = assign_numbers(&existing, candidates);
        let (mut seasons, mut numbers, mut urls, mut guids) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for k in &added {
            seasons.push(int(k.season)?);
            numbers.push(int(k.number)?);
            urls.push(k.media_url.clone());
            guids.push(k.guid.clone());
        }
        sqlx::query!(
            "INSERT INTO podcast_episode_keys (item_id, season, number, media_url, guid)
             SELECT $1, s, n, u, g
             FROM UNNEST($2::integer[], $3::integer[], $4::text[], $5::text[]) AS t (s, n, u, g)",
            item.0,
            &seasons,
            &numbers,
            &urls,
            &guids as &[Option<String>]
        )
        .execute(&mut *tx)
        .await
        .map_err(pe)?;
        tx.commit().await.map_err(pe)?;
        let mut all = existing;
        all.extend(added);
        Ok(all)
    }
}
