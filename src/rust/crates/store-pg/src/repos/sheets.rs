//! Score sheets and their versions (#28, migration 0011).

use app::ports::{RepoError, SheetRepo};
use async_trait::async_trait;
use domain::ids::{CampaignId, GameGroupId, ItemId, ScoreSheetId, UserId};
use domain::sheet::{Campaign, ScoreSheet, SheetKind, SheetVersion};

use crate::conv::{corrupt, json, to_json};
use crate::{PgStore, Res, be};

struct SheetRow {
    id: uuid::Uuid,
    item_id: uuid::Uuid,
    owner_id: Option<uuid::Uuid>,
    kind: String,
    name: serde_json::Value,
    default_language: String,
    current_version: i32,
    origin: serde_json::Value,
    #[allow(dead_code)] // always CC0-1.0 (a CHECK of the table)
    licence: String,
    cc0_agreed_at: chrono::DateTime<chrono::Utc>,
    removed_at: Option<chrono::DateTime<chrono::Utc>>,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

struct VersionRow {
    sheet_id: uuid::Uuid,
    version: i32,
    definition: serde_json::Value,
    note: Option<String>,
    used: bool,
    created_by: Option<uuid::Uuid>,
    created_at: chrono::DateTime<chrono::Utc>,
}

fn kind(s: &str) -> Result<SheetKind, RepoError> {
    match s {
        "game" => Ok(SheetKind::Game),
        "campaign" => Ok(SheetKind::Campaign),
        _ => Err(corrupt("sheet kind", s)),
    }
}

const fn kind_str(k: SheetKind) -> &'static str {
    match k {
        SheetKind::Game => "game",
        SheetKind::Campaign => "campaign",
    }
}

fn u(v: i32) -> Result<u32, RepoError> {
    u32::try_from(v).map_err(|_| corrupt("version", &v.to_string()))
}

fn i(v: u32) -> Result<i32, RepoError> {
    i32::try_from(v).map_err(|_| RepoError::Backend(format!("{v} out of range")))
}

fn sheet(r: SheetRow) -> Result<ScoreSheet, RepoError> {
    Ok(ScoreSheet {
        id: ScoreSheetId(r.id),
        item_id: ItemId(r.item_id),
        owner: r.owner_id.map(UserId),
        kind: kind(&r.kind)?,
        name: json("sheet name", r.name)?,
        default_language: r.default_language,
        current_version: u(r.current_version)?,
        origin: json("sheet origin", r.origin)?,
        cc0_agreed_at: r.cc0_agreed_at,
        removed_at: r.removed_at,
        created_at: r.created_at,
        updated_at: r.updated_at,
    })
}

fn version(r: VersionRow) -> Result<SheetVersion, RepoError> {
    Ok(SheetVersion {
        sheet_id: ScoreSheetId(r.sheet_id),
        version: u(r.version)?,
        definition: json("sheet definition", r.definition)?,
        note: r.note,
        used: r.used,
        created_by: r.created_by.map(UserId),
        created_at: r.created_at,
    })
}

async fn write_sheet(
    tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
    s: &ScoreSheet,
) -> Res<()> {
    sqlx::query!(
        "INSERT INTO score_sheets (id, item_id, owner_id, kind, name, default_language,
                                   current_version, origin, cc0_agreed_at, removed_at,
                                   created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
         ON CONFLICT (id) DO UPDATE SET owner_id = EXCLUDED.owner_id, name = EXCLUDED.name,
             default_language = EXCLUDED.default_language,
             current_version = EXCLUDED.current_version, origin = EXCLUDED.origin,
             removed_at = EXCLUDED.removed_at, updated_at = EXCLUDED.updated_at",
        s.id.0,
        s.item_id.0,
        s.owner.map(|o| o.0),
        kind_str(s.kind),
        to_json(&s.name)?,
        s.default_language,
        i(s.current_version)?,
        to_json(&s.origin)?,
        s.cc0_agreed_at,
        s.removed_at,
        s.created_at,
        s.updated_at
    )
    .execute(&mut **tx)
    .await
    .map_err(be)?;
    Ok(())
}

#[async_trait]
impl SheetRepo for PgStore {
    async fn sheet(&self, id: ScoreSheetId) -> Res<Option<ScoreSheet>> {
        sqlx::query_as!(SheetRow, "SELECT * FROM score_sheets WHERE id = $1", id.0)
            .fetch_optional(&self.pool)
            .await
            .map_err(be)?
            .map(sheet)
            .transpose()
    }

    async fn sheets_of_item(&self, item: ItemId) -> Res<Vec<ScoreSheet>> {
        sqlx::query_as!(
            SheetRow,
            "SELECT * FROM score_sheets WHERE item_id = $1 ORDER BY created_at, id",
            item.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?
        .into_iter()
        .map(sheet)
        .collect()
    }

    async fn version(&self, id: ScoreSheetId, v: u32) -> Res<Option<SheetVersion>> {
        sqlx::query_as!(
            VersionRow,
            "SELECT * FROM score_sheet_versions WHERE sheet_id = $1 AND version = $2",
            id.0,
            i(v)?
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(be)?
        .map(version)
        .transpose()
    }

    async fn versions(&self, id: ScoreSheetId) -> Res<Vec<SheetVersion>> {
        sqlx::query_as!(
            VersionRow,
            "SELECT * FROM score_sheet_versions WHERE sheet_id = $1 ORDER BY version",
            id.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?
        .into_iter()
        .map(version)
        .collect()
    }

    async fn put(&self, s: &ScoreSheet, v: &SheetVersion) -> Res<()> {
        let mut tx = self.begin().await?;
        write_sheet(&mut tx, s).await?;
        let written = sqlx::query!(
            "INSERT INTO score_sheet_versions (sheet_id, version, definition, note, used,
                                               created_by, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (sheet_id, version) DO UPDATE SET definition = EXCLUDED.definition,
                 note = EXCLUDED.note, created_by = EXCLUDED.created_by,
                 created_at = EXCLUDED.created_at
             WHERE NOT score_sheet_versions.used",
            v.sheet_id.0,
            i(v.version)?,
            to_json(&v.definition)?,
            v.note,
            v.used,
            v.created_by.map(|c| c.0),
            v.created_at
        )
        .execute(&mut *tx)
        .await
        .map_err(be)?
        .rows_affected();
        if written == 0 {
            return Err(RepoError::Duplicate("the version is used".into()));
        }
        tx.commit().await.map_err(be)
    }

    async fn update_sheet(&self, s: &ScoreSheet) -> Res<()> {
        let mut tx = self.begin().await?;
        write_sheet(&mut tx, s).await?;
        tx.commit().await.map_err(be)
    }

    async fn mark_used(&self, id: ScoreSheetId, v: u32) -> Res<()> {
        sqlx::query!(
            "UPDATE score_sheet_versions SET used = true WHERE sheet_id = $1 AND version = $2",
            id.0,
            i(v)?
        )
        .execute(&self.pool)
        .await
        .map_err(be)?;
        Ok(())
    }

    async fn campaign(&self, id: CampaignId) -> Res<Option<Campaign>> {
        sqlx::query_as!(CampaignRow, "SELECT * FROM campaigns WHERE id = $1", id.0)
            .fetch_optional(&self.pool)
            .await
            .map_err(be)?
            .map(campaign)
            .transpose()
    }

    async fn campaigns_of(&self, owner: UserId) -> Res<Vec<Campaign>> {
        sqlx::query_as!(
            CampaignRow,
            "SELECT * FROM campaigns WHERE owner_id = $1 ORDER BY created_at, id",
            owner.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?
        .into_iter()
        .map(campaign)
        .collect()
    }

    async fn put_campaign(&self, c: &Campaign) -> Res<()> {
        sqlx::query!(
            "INSERT INTO campaigns (id, owner_id, sheet_id, sheet_version, game_sheet_id,
                                    game_group_id, name, started_on, ended_on, placements, ticked,
                                    created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
             ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name, ended_on = EXCLUDED.ended_on,
                 placements = EXCLUDED.placements, ticked = EXCLUDED.ticked,
                 updated_at = EXCLUDED.updated_at",
            c.id.0,
            c.owner.0,
            c.sheet_id.0,
            i(c.sheet_version)?,
            c.game_sheet_id.0,
            c.game_group_id.0,
            c.name,
            c.started_on,
            c.ended_on,
            to_json(&c.placements)?,
            to_json(&c.ticked)?,
            c.created_at,
            c.updated_at
        )
        .execute(&self.pool)
        .await
        .map_err(be)?;
        Ok(())
    }

    async fn delete_campaign(&self, id: CampaignId) -> Res<()> {
        sqlx::query!("DELETE FROM campaigns WHERE id = $1", id.0)
            .execute(&self.pool)
            .await
            .map_err(be)?;
        Ok(())
    }
}

struct CampaignRow {
    id: uuid::Uuid,
    owner_id: uuid::Uuid,
    sheet_id: uuid::Uuid,
    sheet_version: i32,
    game_sheet_id: uuid::Uuid,
    game_group_id: uuid::Uuid,
    name: String,
    started_on: chrono::NaiveDate,
    ended_on: Option<chrono::NaiveDate>,
    placements: serde_json::Value,
    ticked: serde_json::Value,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

fn campaign(r: CampaignRow) -> Result<Campaign, RepoError> {
    Ok(Campaign {
        id: CampaignId(r.id),
        owner: UserId(r.owner_id),
        sheet_id: ScoreSheetId(r.sheet_id),
        sheet_version: u(r.sheet_version)?,
        game_sheet_id: ScoreSheetId(r.game_sheet_id),
        game_group_id: GameGroupId(r.game_group_id),
        name: r.name,
        started_on: r.started_on,
        ended_on: r.ended_on,
        placements: json("campaign placements", r.placements)?,
        ticked: json("campaign ticks", r.ticked)?,
        created_at: r.created_at,
        updated_at: r.updated_at,
    })
}
