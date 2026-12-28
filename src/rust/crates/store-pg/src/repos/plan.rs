//! Coming up, suggestions and the calendar feed (package H, migration 0008).

use app::ports::{PlanRepo, ReleaseRow, ReleaseWhat, Suggestion};
use async_trait::async_trait;
use chrono::NaiveDate;
use domain::Timestamp;
use domain::ids::{ItemId, UserId};
use domain::kind::Status;

use crate::{PgStore, Res, be};

fn u32_of(v: i32) -> u32 {
    u32::try_from(v).unwrap_or(0)
}

#[async_trait]
impl PlanRepo for PgStore {
    async fn releases(&self, user: UserId, from: NaiveDate, to: NaiveDate) -> Res<Vec<ReleaseRow>> {
        // tracked: library entries not Dropped, and items of the person's own lists that are
        // not in their library (review X-10, H-3); a date is a day as the source gave it
        let rows = sqlx::query!(
            r#"WITH tracked AS (
                   SELECT e.item_id, e.status FROM library_entries e
                   WHERE e.user_id = $1 AND e.status <> 'dropped'
                   UNION
                   SELECT li.item_id, NULL::text FROM list_items li JOIN lists l ON l.id = li.list_id
                   WHERE l.owner_id = $1
                     AND NOT EXISTS (SELECT 1 FROM library_entries e
                                     WHERE e.user_id = $1 AND e.item_id = li.item_id)
               ), dated AS (
                   SELECT t.item_id, t.status, 0 AS what, ep.season, ep.number, ep.air_date AS day
                   FROM tracked t JOIN catalog_episodes ep ON ep.item_id = t.item_id
                   WHERE ep.air_date BETWEEN $2 AND $3
                   UNION ALL
                   SELECT t.item_id, t.status, 1, (s ->> 'number')::int, NULL::int,
                          (s ->> 'air_date')::date
                   FROM tracked t JOIN catalog_items c ON c.id = t.item_id
                   CROSS JOIN LATERAL jsonb_array_elements(
                       CASE WHEN jsonb_typeof(c.attributes -> 'seasons') = 'array'
                            THEN c.attributes -> 'seasons' ELSE '[]'::jsonb END) s
                   WHERE s ->> 'air_date' ~ '^\d{4}-\d{2}-\d{2}$'
                     AND (s ->> 'air_date')::date BETWEEN $2 AND $3
                     AND NOT EXISTS (SELECT 1 FROM catalog_episodes ep
                                     WHERE ep.item_id = t.item_id
                                       AND ep.season = (s ->> 'number')::int
                                       AND ep.air_date IS NOT NULL)
                   UNION ALL
                   SELECT t.item_id, t.status, 2, NULL::int, NULL::int, d.v::date
                   FROM tracked t JOIN catalog_items c ON c.id = t.item_id
                   CROSS JOIN LATERAL (SELECT COALESCE(c.attributes ->> 'release_date',
                                                       c.attributes ->> 'published') AS v) d
                   WHERE d.v ~ '^\d{4}-\d{2}-\d{2}$' AND d.v::date BETWEEN $2 AND $3
               )
               SELECT item_id AS "item_id!", status, what AS "what!", season, number, day AS "day!"
               FROM dated ORDER BY day, item_id, what, season, number"#,
            user.0,
            from,
            to
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        Ok(rows
            .into_iter()
            .map(|r| ReleaseRow {
                item: ItemId(r.item_id),
                date: r.day,
                what: match (r.what, r.season, r.number) {
                    (0, Some(s), Some(n)) => ReleaseWhat::Episode {
                        season: u32_of(s),
                        number: u32_of(n),
                    },
                    (1, Some(s), _) => ReleaseWhat::Season { season: u32_of(s) },
                    _ => ReleaseWhat::Item,
                },
                status: r.status.map(Status::new),
            })
            .collect())
    }

    async fn dates_to_refresh(
        &self,
        today: NaiveDate,
        fetched_before: Timestamp,
        limit: u32,
    ) -> Res<Vec<ItemId>> {
        let rows = sqlx::query_scalar!(
            r#"SELECT c.id FROM catalog_items c
               WHERE (c.fetched_at IS NULL OR c.fetched_at < $2)
                 AND EXISTS (SELECT 1 FROM external_ids x WHERE x.item_id = c.id)
                 AND (EXISTS (SELECT 1 FROM library_entries e
                              WHERE e.item_id = c.id AND e.status <> 'dropped')
                      OR EXISTS (SELECT 1 FROM list_items li WHERE li.item_id = c.id))
                 AND ((c.kind = 'show' AND c.attributes ->> 'airing_status' IS NOT NULL
                       AND c.attributes ->> 'airing_status' NOT IN ('ended', 'canceled', 'cancelled'))
                      OR (c.kind = 'movie' AND (c.attributes ->> 'release_date' IS NULL
                                                OR c.attributes ->> 'release_date' >= $1)))
               ORDER BY c.fetched_at NULLS FIRST, c.id LIMIT $3"#,
            today.format("%Y-%m-%d").to_string(),
            fetched_before,
            i64::from(limit)
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        Ok(rows.into_iter().map(ItemId).collect())
    }

    async fn users_tracking(&self, item: ItemId) -> Res<Vec<UserId>> {
        let rows = sqlx::query_scalar!(
            r#"SELECT e.user_id AS "user_id!" FROM library_entries e
               WHERE e.item_id = $1 AND e.status <> 'dropped'
               UNION
               SELECT l.owner_id FROM list_items li JOIN lists l ON l.id = li.list_id
               WHERE li.item_id = $1
                 AND NOT EXISTS (SELECT 1 FROM library_entries e
                                 WHERE e.user_id = l.owner_id AND e.item_id = $1)
               ORDER BY 1"#,
            item.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        Ok(rows.into_iter().map(UserId).collect())
    }

    async fn moved_release_dates(&self) -> Res<Vec<(ItemId, NaiveDate, NaiveDate)>> {
        let rows = sqlx::query!(
            r#"SELECT s.item_id, s.release_date AS seen,
                      (c.attributes ->> 'release_date')::date AS "now!"
               FROM release_dates_seen s JOIN catalog_items c ON c.id = s.item_id
               WHERE c.attributes ->> 'release_date' ~ '^\d{4}-\d{2}-\d{2}$'
                 AND (c.attributes ->> 'release_date')::date <> s.release_date
               ORDER BY s.item_id"#
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        Ok(rows
            .into_iter()
            .map(|r| (ItemId(r.item_id), r.seen, r.now))
            .collect())
    }

    async fn see_release_dates(&self, today: NaiveDate, at: Timestamp) -> Res<u64> {
        let mut tx = self.begin().await?;
        let written = sqlx::query!(
            r#"INSERT INTO release_dates_seen (item_id, release_date, seen_at)
               SELECT c.id, (c.attributes ->> 'release_date')::date, $2 FROM catalog_items c
               WHERE c.attributes ->> 'release_date' ~ '^\d{4}-\d{2}-\d{2}$'
                 AND (c.attributes ->> 'release_date')::date >= $1
                 AND (EXISTS (SELECT 1 FROM library_entries e
                              WHERE e.item_id = c.id AND e.status <> 'dropped')
                      OR EXISTS (SELECT 1 FROM list_items li WHERE li.item_id = c.id))
               ON CONFLICT (item_id) DO UPDATE
                 SET release_date = EXCLUDED.release_date, seen_at = EXCLUDED.seen_at
                 WHERE release_dates_seen.release_date <> EXCLUDED.release_date"#,
            today,
            at
        )
        .execute(&mut *tx)
        .await
        .map_err(be)?
        .rows_affected();
        sqlx::query!(
            "DELETE FROM release_dates_seen WHERE release_date < $1::date - 30",
            today
        )
        .execute(&mut *tx)
        .await
        .map_err(be)?;
        tx.commit().await.map_err(be)?;
        Ok(written)
    }

    async fn put_suggestions(&self, user: UserId, rows: &[Suggestion]) -> Res<()> {
        let mut tx = self.begin().await?;
        sqlx::query!("DELETE FROM suggestions WHERE user_id = $1", user.0)
            .execute(&mut *tx)
            .await
            .map_err(be)?;
        for s in rows {
            sqlx::query!(
                "INSERT INTO suggestions (user_id, item_id, seed_item_id, seed_rating, rank, fetched_at)
                 VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (user_id, item_id) DO NOTHING",
                user.0,
                s.item.0,
                s.seed.0,
                i16::from(s.seed_rating),
                i32::try_from(s.rank).unwrap_or(i32::MAX),
                s.fetched_at
            )
            .execute(&mut *tx)
            .await
            .map_err(be)?;
        }
        tx.commit().await.map_err(be)
    }

    async fn suggestions(&self, user: UserId) -> Res<Vec<Suggestion>> {
        let rows = sqlx::query!(
            "SELECT item_id, seed_item_id, seed_rating, rank, fetched_at FROM suggestions
             WHERE user_id = $1 ORDER BY rank, item_id",
            user.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        Ok(rows
            .into_iter()
            .map(|r| Suggestion {
                item: ItemId(r.item_id),
                seed: ItemId(r.seed_item_id),
                seed_rating: u8::try_from(r.seed_rating).unwrap_or(0),
                rank: u32::try_from(r.rank).unwrap_or(0),
                fetched_at: r.fetched_at,
            })
            .collect())
    }

    async fn set_dismissed(
        &self,
        user: UserId,
        item: ItemId,
        dismissed: bool,
        at: Timestamp,
    ) -> Res<()> {
        if dismissed {
            sqlx::query!(
                "INSERT INTO suggestion_dismissals (user_id, item_id, dismissed_at)
                 VALUES ($1, $2, $3) ON CONFLICT (user_id, item_id) DO NOTHING",
                user.0,
                item.0,
                at
            )
            .execute(&self.pool)
            .await
            .map_err(be)?;
        } else {
            sqlx::query!(
                "DELETE FROM suggestion_dismissals WHERE user_id = $1 AND item_id = $2",
                user.0,
                item.0
            )
            .execute(&self.pool)
            .await
            .map_err(be)?;
        }
        Ok(())
    }

    async fn dismissed(&self, user: UserId) -> Res<Vec<ItemId>> {
        let rows = sqlx::query_scalar!(
            "SELECT item_id FROM suggestion_dismissals WHERE user_id = $1
             ORDER BY dismissed_at DESC, item_id",
            user.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        Ok(rows.into_iter().map(ItemId).collect())
    }

    async fn set_calendar_feed(
        &self,
        user: UserId,
        token_hash: Option<&str>,
        at: Timestamp,
    ) -> Res<()> {
        match token_hash {
            Some(hash) => sqlx::query!(
                "INSERT INTO calendar_feeds (user_id, token_hash, created_at) VALUES ($1, $2, $3)
                 ON CONFLICT (user_id) DO UPDATE
                   SET token_hash = EXCLUDED.token_hash, created_at = EXCLUDED.created_at",
                user.0,
                hash,
                at
            )
            .execute(&self.pool)
            .await
            .map_err(be)?,
            None => sqlx::query!("DELETE FROM calendar_feeds WHERE user_id = $1", user.0)
                .execute(&self.pool)
                .await
                .map_err(be)?,
        };
        Ok(())
    }

    async fn calendar_feed_user(&self, token_hash: &str) -> Res<Option<UserId>> {
        Ok(sqlx::query_scalar!(
            "SELECT user_id FROM calendar_feeds WHERE token_hash = $1",
            token_hash
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(be)?
        .map(UserId))
    }

    async fn calendar_feed_since(&self, user: UserId) -> Res<Option<Timestamp>> {
        sqlx::query_scalar!(
            "SELECT created_at FROM calendar_feeds WHERE user_id = $1",
            user.0
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(be)
    }
}
