use std::collections::HashMap;

use app::ports::{HistorySpans, HistoryWindow, RepoError, SessionRepo};
use async_trait::async_trait;
use domain::ids::ScoreSheetId;
use domain::ids::{CompanionId, EventId, GameGroupId, ItemId, SessionId, UserId};
use domain::session::{Participant, Session};
use domain::sheet::{SessionSheet, StoredSheetValues};
use sqlx::{Postgres, Transaction};

use crate::conv::{coop, coop_str, json, to_i32, to_json, to_u32};
use crate::tx::{Op, record};
use crate::{PgStore, Res, be};

fn session_sheet(
    id: Option<uuid::Uuid>,
    version: Option<i32>,
    values: Option<serde_json::Value>,
) -> Result<Option<SessionSheet>, RepoError> {
    let (Some(id), Some(version), Some(values)) = (id, to_u32(version)?, values) else {
        return Ok(None);
    };
    let v: StoredSheetValues = json("sheet values", values)?;
    Ok(Some(SessionSheet {
        sheet_id: ScoreSheetId(id),
        version,
        inputs: v.inputs,
        scored: v.scored,
    }))
}

struct SessionRow {
    id: uuid::Uuid,
    owner_id: uuid::Uuid,
    item_id: uuid::Uuid,
    started_at: chrono::DateTime<chrono::Utc>,
    duration_minutes: Option<i32>,
    location: Option<String>,
    notes: Option<String>,
    coop_outcome: Option<String>,
    incomplete: bool,
    game_group_id: Option<uuid::Uuid>,
    progress: Option<serde_json::Value>,
    event_id: Option<uuid::Uuid>,
    copied_from: Option<uuid::Uuid>,
    copy_kept: bool,
    sheet_id: Option<uuid::Uuid>,
    sheet_version: Option<i32>,
    sheet_values: Option<serde_json::Value>,
}

impl PgStore {
    async fn load_sessions(&self, rows: Vec<SessionRow>) -> Res<Vec<Session>> {
        let ids: Vec<uuid::Uuid> = rows.iter().map(|r| r.id).collect();
        let mut parts: HashMap<uuid::Uuid, Vec<Participant>> = HashMap::new();
        for r in sqlx::query!(
            "SELECT session_id, companion_id, score, winner, rank, team, faction, starting_player, first_play
             FROM session_participants WHERE session_id = ANY($1) ORDER BY session_id, position",
            &ids
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?
        {
            parts.entry(r.session_id).or_default().push(Participant {
                companion_id: CompanionId(r.companion_id),
                score: r.score,
                winner: r.winner,
                rank: to_u32(r.rank)?,
                team: r.team,
                faction: r.faction,
                starting_player: r.starting_player,
                first_play: r.first_play,
            });
        }
        rows.into_iter()
            .map(|r| {
                Ok(Session {
                    id: SessionId(r.id),
                    owner: UserId(r.owner_id),
                    item_id: ItemId(r.item_id),
                    started_at: r.started_at,
                    duration_minutes: to_u32(r.duration_minutes)?,
                    location: r.location,
                    notes: r.notes,
                    participants: parts.remove(&r.id).unwrap_or_default(),
                    coop_outcome: r.coop_outcome.as_deref().map(coop).transpose()?,
                    incomplete: r.incomplete,
                    game_group_id: r.game_group_id.map(GameGroupId),
                    progress: r.progress.map(|p| json("progress", p)).transpose()?,
                    event_id: r.event_id.map(EventId),
                    copied_from: r.copied_from.map(SessionId),
                    copy_kept: r.copy_kept,
                    sheet: session_sheet(r.sheet_id, r.sheet_version, r.sheet_values)?,
                })
            })
            .collect::<Result<_, RepoError>>()
    }

    async fn sessions_where_ids(&self, ids: &[uuid::Uuid]) -> Res<Vec<Session>> {
        let rows = sqlx::query_as!(
            SessionRow,
            "SELECT * FROM sessions WHERE id = ANY($1) ORDER BY started_at DESC, id",
            ids
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        self.load_sessions(rows).await
    }
}

async fn write_session(tx: &mut Transaction<'static, Postgres>, s: &Session) -> Res<()> {
    let progress = s.progress.as_ref().map(to_json).transpose()?;
    let (sheet_id, sheet_version, sheet_values) = match &s.sheet {
        Some(x) => (
            Some(x.sheet_id.0),
            to_i32(Some(x.version))?,
            Some(to_json(&StoredSheetValues {
                inputs: x.inputs.clone(),
                scored: x.scored.clone(),
            })?),
        ),
        None => (None, None, None),
    };
    sqlx::query!(
        "INSERT INTO sessions (id, owner_id, item_id, started_at, duration_minutes, location, notes,
                               coop_outcome, incomplete, game_group_id, progress, event_id,
                               copied_from, copy_kept, sheet_id, sheet_version, sheet_values)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)
         ON CONFLICT (id) DO UPDATE SET item_id = EXCLUDED.item_id, started_at = EXCLUDED.started_at,
             duration_minutes = EXCLUDED.duration_minutes, location = EXCLUDED.location,
             notes = EXCLUDED.notes, coop_outcome = EXCLUDED.coop_outcome,
             incomplete = EXCLUDED.incomplete, game_group_id = EXCLUDED.game_group_id,
             progress = EXCLUDED.progress, event_id = EXCLUDED.event_id,
             copied_from = EXCLUDED.copied_from, copy_kept = EXCLUDED.copy_kept,
             sheet_id = EXCLUDED.sheet_id, sheet_version = EXCLUDED.sheet_version,
             sheet_values = EXCLUDED.sheet_values",
        s.id.0,
        s.owner.0,
        s.item_id.0,
        s.started_at,
        to_i32(s.duration_minutes)?,
        s.location,
        s.notes,
        s.coop_outcome.map(coop_str),
        s.incomplete,
        s.game_group_id.map(|g| g.0),
        progress,
        s.event_id.map(|e| e.0),
        s.copied_from.map(|c| c.0),
        s.copy_kept,
        sheet_id,
        sheet_version,
        sheet_values
    )
    .execute(&mut **tx)
    .await
    .map_err(be)?;
    sqlx::query!(
        "DELETE FROM session_participants WHERE session_id = $1",
        s.id.0
    )
    .execute(&mut **tx)
    .await
    .map_err(be)?;
    for (pos, p) in s.participants.iter().enumerate() {
        let pos =
            i32::try_from(pos).map_err(|_| RepoError::Backend("too many participants".into()))?;
        sqlx::query!(
            "INSERT INTO session_participants (session_id, companion_id, position, score, winner, rank,
                                               team, faction, starting_player, first_play)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
            s.id.0,
            p.companion_id.0,
            pos,
            p.score,
            p.winner,
            to_i32(p.rank)?,
            p.team,
            p.faction,
            p.starting_player,
            p.first_play
        )
        .execute(&mut **tx)
        .await
        .map_err(be)?;
    }
    record(tx, "session", s.id.0, Op::Upsert, &[s.owner]).await
}

#[async_trait]
impl SessionRepo for PgStore {
    async fn insert(&self, s: &Session) -> Res<()> {
        SessionRepo::update(self, s).await
    }

    async fn get(&self, id: SessionId) -> Res<Option<Session>> {
        Ok(self.sessions_where_ids(&[id.0]).await?.pop())
    }

    async fn get_many(&self, ids: &[SessionId]) -> Res<Vec<Session>> {
        let raw: Vec<uuid::Uuid> = ids.iter().map(|id| id.0).collect();
        let mut found = self.sessions_where_ids(&raw).await?;
        // the statement orders by start; the port promises the order asked for
        found.sort_by_key(|s| ids.iter().position(|id| *id == s.id));
        Ok(found)
    }

    async fn update(&self, s: &Session) -> Res<()> {
        let mut tx = self.begin().await?;
        write_session(&mut tx, s).await?;
        tx.commit().await.map_err(be)
    }

    async fn delete(&self, id: SessionId) -> Res<()> {
        let mut tx = self.begin().await?;
        let owner = sqlx::query_scalar!(
            "DELETE FROM sessions WHERE id = $1 RETURNING owner_id",
            id.0
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(be)?;
        let users: Vec<UserId> = owner.map(UserId).into_iter().collect();
        record(&mut tx, "session", id.0, Op::Delete, &users).await?;
        tx.commit().await.map_err(be)
    }

    async fn by_owner(&self, owner: UserId) -> Res<Vec<Session>> {
        let rows = sqlx::query_as!(
            SessionRow,
            "SELECT * FROM sessions WHERE owner_id = $1 ORDER BY started_at DESC, id",
            owner.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        self.load_sessions(rows).await
    }

    async fn by_event(&self, event: EventId) -> Res<Option<Session>> {
        let rows = sqlx::query_as!(
            SessionRow,
            "SELECT * FROM sessions WHERE event_id = $1 ORDER BY started_at DESC, id LIMIT 1",
            event.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        Ok(self.load_sessions(rows).await?.pop())
    }

    async fn copies_of(&self, original: SessionId) -> Res<Vec<Session>> {
        let rows = sqlx::query_as!(
            SessionRow,
            "SELECT * FROM sessions WHERE copied_from = $1 ORDER BY started_at DESC, id",
            original.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        self.load_sessions(rows).await
    }

    async fn with_participants(&self, companions: &[CompanionId]) -> Res<Vec<Session>> {
        let cids: Vec<uuid::Uuid> = companions.iter().map(|c| c.0).collect();
        let ids = sqlx::query_scalar!(
            "SELECT DISTINCT session_id FROM session_participants WHERE companion_id = ANY($1)",
            &cids
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        self.sessions_where_ids(&ids).await
    }

    async fn play_totals(
        &self,
        owner: UserId,
        mine: &[CompanionId],
        item: Option<ItemId>,
    ) -> Res<Vec<app::ports::ItemPlayTotals>> {
        let mine: Vec<uuid::Uuid> = mine.iter().map(|c| c.0).collect();
        // one statement per case (review of ot2f): with the item as a plain condition the
        // planner can take the index `sessions_item`; written as `$3 IS NULL OR item_id = $3`
        // a generic plan has to walk every session of the owner
        let rows = match item {
            Some(item) => play_totals_of_item(&self.pool, owner, &mine, item).await,
            None => play_totals_of_owner(&self.pool, owner, &mine).await,
        }
        .map_err(be)?;
        let count = |n: i64| u32::try_from(n).unwrap_or(u32::MAX);
        Ok(rows
            .into_iter()
            .map(|r| app::ports::ItemPlayTotals {
                item_id: ItemId(r.item_id),
                plays: count(r.plays),
                minutes: u64::try_from(r.minutes).unwrap_or(0),
                decided: count(r.decided),
                wins: count(r.wins),
            })
            .collect())
    }

    async fn group_plays(&self, owner: UserId) -> Res<Vec<app::ports::GroupPlays>> {
        let rows = sqlx::query!(
            r#"SELECT DISTINCT ON (s.game_group_id)
                      s.game_group_id AS "group!", s.started_at, s.item_id,
                      COUNT(*) OVER (PARTITION BY s.game_group_id) AS "plays!"
               FROM sessions s
               WHERE s.owner_id = $1 AND s.game_group_id IS NOT NULL
               ORDER BY s.game_group_id, s.started_at DESC, s.id DESC"#,
            owner.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        Ok(rows
            .into_iter()
            .map(|r| app::ports::GroupPlays {
                group: GameGroupId(r.group),
                plays: u32::try_from(r.plays).unwrap_or(u32::MAX),
                last_at: r.started_at,
                last_item: ItemId(r.item_id),
            })
            .collect())
    }

    async fn by_owner_window(&self, owner: UserId, w: &HistoryWindow) -> Res<Vec<Session>> {
        let kinds: Vec<String> = w.kinds.iter().map(|k| k.as_str().to_string()).collect();
        let rows = sqlx::query_as!(
            SessionRow,
            "SELECT s.id, s.owner_id, s.item_id, s.started_at, s.duration_minutes, s.location,
                    s.notes, s.coop_outcome, s.incomplete, s.game_group_id, s.progress,
                    s.event_id, s.copied_from, s.copy_kept, s.sheet_id, s.sheet_version, s.sheet_values
             FROM sessions s JOIN catalog_items c ON c.id = s.item_id
             WHERE s.owner_id = $1
               AND ($2::timestamptz IS NULL OR (s.started_at, s.id) < ($2, $3::uuid))
               AND ($4::timestamptz IS NULL OR s.started_at >= $4)
               AND (cardinality($5::text[]) = 0 OR c.kind = ANY($5))
             ORDER BY s.started_at DESC, s.id DESC
             LIMIT $6",
            owner.0,
            w.before.map(|b| b.0),
            w.before.map_or(uuid::Uuid::nil(), |b| b.1),
            w.since,
            &kinds,
            i64::from(w.limit)
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        self.load_sessions(rows).await
    }

    async fn with_participants_window(
        &self,
        companions: &[CompanionId],
        w: &HistoryWindow,
    ) -> Res<Vec<Session>> {
        let cids: Vec<uuid::Uuid> = companions.iter().map(|c| c.0).collect();
        let kinds: Vec<String> = w.kinds.iter().map(|k| k.as_str().to_string()).collect();
        let rows = sqlx::query_as!(
            SessionRow,
            "SELECT s.id, s.owner_id, s.item_id, s.started_at, s.duration_minutes, s.location,
                    s.notes, s.coop_outcome, s.incomplete, s.game_group_id, s.progress,
                    s.event_id, s.copied_from, s.copy_kept, s.sheet_id, s.sheet_version, s.sheet_values
             FROM sessions s JOIN catalog_items c ON c.id = s.item_id
             WHERE EXISTS (SELECT 1 FROM session_participants p
                           WHERE p.session_id = s.id AND p.companion_id = ANY($1))
               AND ($2::timestamptz IS NULL OR (s.started_at, s.id) < ($2, $3::uuid))
               AND ($4::timestamptz IS NULL OR s.started_at >= $4)
               AND (cardinality($5::text[]) = 0 OR c.kind = ANY($5))
             ORDER BY s.started_at DESC, s.id DESC
             LIMIT $6",
            &cids,
            w.before.map(|b| b.0),
            w.before.map_or(uuid::Uuid::nil(), |b| b.1),
            w.since,
            &kinds,
            i64::from(w.limit)
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        self.load_sessions(rows).await
    }

    async fn by_owner_spans(&self, owner: UserId, w: &HistorySpans) -> Res<Vec<Session>> {
        let (from, to) = span_arrays(w);
        let kinds: Vec<String> = w.kinds.iter().map(|k| k.as_str().to_string()).collect();
        // DEC-494: the span rows first (one range scan of `sessions_owner_recent` per span),
        // as in `recent_spans`
        let rows = sqlx::query_as!(
            SessionRow,
            r#"WITH s AS MATERIALIZED (
                 SELECT s.id, s.owner_id, s.item_id, s.started_at, s.duration_minutes, s.location,
                        s.notes, s.coop_outcome, s.incomplete, s.game_group_id, s.progress,
                        s.event_id, s.copied_from, s.copy_kept, s.sheet_id, s.sheet_version, s.sheet_values
                 FROM unnest($2::timestamptz[], $3::timestamptz[]) AS sp(lo, hi)
                 JOIN sessions s ON s.owner_id = $1
                      AND s.started_at >= sp.lo AND s.started_at < sp.hi)
             SELECT s.id AS "id!", s.owner_id AS "owner_id!", s.item_id AS "item_id!",
                    s.started_at AS "started_at!", s.duration_minutes, s.location, s.notes,
                    s.coop_outcome, s.incomplete AS "incomplete!", s.game_group_id, s.progress,
                    s.event_id, s.copied_from, s.copy_kept AS "copy_kept!", s.sheet_id, s.sheet_version,
                    s.sheet_values
             FROM s
             WHERE cardinality($4::text[]) = 0
                OR (SELECT c.kind FROM catalog_items c WHERE c.id = s.item_id) = ANY($4)
             ORDER BY s.started_at DESC, s.id DESC
             LIMIT $5"#,
            owner.0,
            &from,
            &to,
            &kinds,
            i64::from(w.limit)
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        self.load_sessions(rows).await
    }

    async fn with_participants_spans(
        &self,
        companions: &[CompanionId],
        w: &HistorySpans,
    ) -> Res<Vec<Session>> {
        let cids: Vec<uuid::Uuid> = companions.iter().map(|c| c.0).collect();
        let (from, to) = span_arrays(w);
        let kinds: Vec<String> = w.kinds.iter().map(|k| k.as_str().to_string()).collect();
        let rows = sqlx::query_as!(
            SessionRow,
            "SELECT s.id, s.owner_id, s.item_id, s.started_at, s.duration_minutes, s.location,
                    s.notes, s.coop_outcome, s.incomplete, s.game_group_id, s.progress,
                    s.event_id, s.copied_from, s.copy_kept, s.sheet_id, s.sheet_version, s.sheet_values
             FROM sessions s JOIN catalog_items c ON c.id = s.item_id
             WHERE EXISTS (SELECT 1 FROM session_participants p
                           WHERE p.session_id = s.id AND p.companion_id = ANY($1))
               AND EXISTS (SELECT 1 FROM unnest($2::timestamptz[], $3::timestamptz[]) AS sp(lo, hi)
                           WHERE s.started_at >= sp.lo AND s.started_at < sp.hi)
               AND (cardinality($4::text[]) = 0 OR c.kind = ANY($4))
             ORDER BY s.started_at DESC, s.id DESC
             LIMIT $5",
            &cids,
            &from,
            &to,
            &kinds,
            i64::from(w.limit)
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        self.load_sessions(rows).await
    }
}

/// The span starts and ends as two arrays (for `unnest`).
pub(crate) fn span_arrays(
    w: &HistorySpans,
) -> (
    Vec<chrono::DateTime<chrono::Utc>>,
    Vec<chrono::DateTime<chrono::Utc>>,
) {
    w.spans.iter().copied().unzip()
}

/// A row of the two play totals statements.
struct PlayTotalsRow {
    item_id: uuid::Uuid,
    plays: i64,
    minutes: i64,
    decided: i64,
    wins: i64,
}

/// The plays of every item in an owner's log, per item. The rule of `Session::result_for`:
/// a result needs the person at the table; a co-op outcome decides alone (`none` decides
/// nothing), else a winner mark does. Each lateral subquery is an aggregate without GROUP
/// BY (one row), read by the primary key of `session_participants`.
async fn play_totals_of_owner(
    pool: &sqlx::PgPool,
    owner: UserId,
    mine: &[uuid::Uuid],
) -> Result<Vec<PlayTotalsRow>, sqlx::Error> {
    sqlx::query_as!(
        PlayTotalsRow,
        r#"SELECT s.item_id,
                  COUNT(*) AS "plays!",
                  COALESCE(SUM(s.duration_minutes), 0) AS "minutes!",
                  COUNT(*) FILTER (WHERE me.took AND (
                      s.coop_outcome IN ('won', 'lost')
                      OR (s.coop_outcome IS NULL AND won.anyone))) AS "decided!",
                  COUNT(*) FILTER (WHERE me.took AND (
                      s.coop_outcome = 'won'
                      OR (s.coop_outcome IS NULL AND me.won))) AS "wins!"
           FROM sessions s
           CROSS JOIN LATERAL (
               SELECT COUNT(*) > 0 AS took, COALESCE(bool_or(p.winner), false) AS won
               FROM session_participants p
               WHERE p.session_id = s.id AND p.companion_id = ANY($2)) me
           CROSS JOIN LATERAL (
               SELECT COALESCE(bool_or(p.winner), false) AS anyone
               FROM session_participants p WHERE p.session_id = s.id) won
           WHERE s.owner_id = $1
           GROUP BY s.item_id
           ORDER BY s.item_id"#,
        owner.0,
        mine
    )
    .fetch_all(pool)
    .await
}

/// The same for one item (at most one row): the statement of [`play_totals_of_owner`] with
/// the item as a condition, so the index `sessions_item` serves it.
async fn play_totals_of_item(
    pool: &sqlx::PgPool,
    owner: UserId,
    mine: &[uuid::Uuid],
    item: ItemId,
) -> Result<Vec<PlayTotalsRow>, sqlx::Error> {
    sqlx::query_as!(
        PlayTotalsRow,
        r#"SELECT s.item_id,
                  COUNT(*) AS "plays!",
                  COALESCE(SUM(s.duration_minutes), 0) AS "minutes!",
                  COUNT(*) FILTER (WHERE me.took AND (
                      s.coop_outcome IN ('won', 'lost')
                      OR (s.coop_outcome IS NULL AND won.anyone))) AS "decided!",
                  COUNT(*) FILTER (WHERE me.took AND (
                      s.coop_outcome = 'won'
                      OR (s.coop_outcome IS NULL AND me.won))) AS "wins!"
           FROM sessions s
           CROSS JOIN LATERAL (
               SELECT COUNT(*) > 0 AS took, COALESCE(bool_or(p.winner), false) AS won
               FROM session_participants p
               WHERE p.session_id = s.id AND p.companion_id = ANY($2)) me
           CROSS JOIN LATERAL (
               SELECT COALESCE(bool_or(p.winner), false) AS anyone
               FROM session_participants p WHERE p.session_id = s.id) won
           WHERE s.owner_id = $1 AND s.item_id = $3
           GROUP BY s.item_id"#,
        owner.0,
        mine,
        item.0
    )
    .fetch_all(pool)
    .await
}
