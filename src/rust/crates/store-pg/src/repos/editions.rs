//! Book editions (issue #20): `book_editions` and the ids they hold at sources,
//! `book_edition_ids`.

use std::collections::HashMap;

use app::ports::{EditionRepo, RepoError};
use async_trait::async_trait;
use domain::catalog::ExternalId;
use domain::edition::{Edition, EditionFormat};
use domain::ids::{EditionId, ItemId};

use crate::conv::{corrupt, json, to_json};
use crate::{PgStore, Res, be};

struct EditionRow {
    id: uuid::Uuid,
    item_id: uuid::Uuid,
    title: Option<String>,
    subtitle: Option<String>,
    edition_name: Option<String>,
    format: String,
    format_text: Option<String>,
    publishers: Vec<String>,
    published: Option<String>,
    year: Option<i32>,
    pages: Option<i32>,
    pages_from: Option<String>,
    language: Option<String>,
    cover_asset: Option<String>,
    cover_url: Option<String>,
    provenance: serde_json::Value,
}

impl EditionRow {
    fn into_edition(self, external_ids: Vec<ExternalId>) -> Result<Edition, RepoError> {
        Ok(Edition {
            id: EditionId(self.id),
            item_id: ItemId(self.item_id),
            external_ids,
            title: self.title,
            subtitle: self.subtitle,
            edition_name: self.edition_name,
            format: EditionFormat::parse(&self.format)
                .map_err(|_| corrupt("edition format", &self.format))?,
            format_text: self.format_text,
            publishers: self.publishers,
            published: self.published,
            year: self.year,
            pages: self
                .pages
                .map(|p| u32::try_from(p).map_err(|_| corrupt("edition pages", &p.to_string())))
                .transpose()?,
            pages_from: self.pages_from,
            language: self.language,
            cover_asset: self.cover_asset,
            cover_url: self.cover_url,
            provenance: json("edition provenance", self.provenance)?,
        })
    }
}

fn pages_column(e: &Edition) -> Res<Option<i32>> {
    e.pages
        .map(|p| i32::try_from(p).map_err(|_| RepoError::Backend(format!("{p} pages"))))
        .transpose()
}

impl PgStore {
    /// The editions of these rows with their ids, in the order of `rows`.
    async fn with_ids(&self, rows: Vec<EditionRow>) -> Res<Vec<Edition>> {
        let ids: Vec<uuid::Uuid> = rows.iter().map(|r| r.id).collect();
        let mut by_edition: HashMap<uuid::Uuid, Vec<ExternalId>> = HashMap::new();
        for r in sqlx::query!(
            "SELECT edition_id, source, value FROM book_edition_ids
             WHERE edition_id = ANY($1) ORDER BY source, value",
            &ids
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?
        {
            by_edition
                .entry(r.edition_id)
                .or_default()
                .push(ExternalId::new(r.source, r.value));
        }
        rows.into_iter()
            .map(|r| {
                let ids = by_edition.remove(&r.id).unwrap_or_default();
                r.into_edition(ids)
            })
            .collect()
    }
}

#[async_trait]
impl EditionRepo for PgStore {
    async fn get(&self, id: EditionId) -> Res<Option<Edition>> {
        Ok(self.get_many(&[id]).await?.pop())
    }

    async fn get_many(&self, ids: &[EditionId]) -> Res<Vec<Edition>> {
        let ids: Vec<uuid::Uuid> = ids.iter().map(|i| i.0).collect();
        let rows = sqlx::query_as!(
            EditionRow,
            "SELECT id, item_id, title, subtitle, edition_name, format, format_text, publishers,
                    published, year, pages, pages_from, language, cover_asset, cover_url, provenance
             FROM book_editions WHERE id = ANY($1) ORDER BY id",
            &ids
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        self.with_ids(rows).await
    }

    async fn by_external_id(&self, id: &ExternalId) -> Res<Option<Edition>> {
        let found = sqlx::query_scalar!(
            "SELECT edition_id FROM book_edition_ids WHERE source = $1 AND value = $2",
            id.namespace,
            id.value
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(be)?;
        match found {
            Some(e) => self.get(EditionId(e)).await,
            None => Ok(None),
        }
    }

    async fn for_item(&self, item: ItemId) -> Res<Vec<Edition>> {
        let rows = sqlx::query_as!(
            EditionRow,
            "SELECT id, item_id, title, subtitle, edition_name, format, format_text, publishers,
                    published, year, pages, pages_from, language, cover_asset, cover_url, provenance
             FROM book_editions WHERE item_id = $1 ORDER BY id",
            item.0
        )
        .fetch_all(&self.pool)
        .await
        .map_err(be)?;
        self.with_ids(rows).await
    }

    async fn insert_new(&self, e: &Edition) -> Res<Option<EditionId>> {
        let mut tx = self.begin().await?;
        sqlx::query!(
            "INSERT INTO book_editions (id, item_id, title, subtitle, edition_name, format,
                                        format_text, publishers, published, year, pages,
                                        pages_from, language, cover_asset, cover_url, provenance)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
            e.id.0,
            e.item_id.0,
            e.title,
            e.subtitle,
            e.edition_name,
            e.format.as_str(),
            e.format_text,
            &e.publishers,
            e.published,
            e.year,
            pages_column(e)?,
            e.pages_from,
            e.language,
            e.cover_asset,
            e.cover_url,
            to_json(&e.provenance)?
        )
        .execute(&mut *tx)
        .await
        .map_err(be)?;
        // one order for every inserter, so two of them never wait on each other's ids
        let mut ids: Vec<&ExternalId> = e.external_ids.iter().collect();
        ids.sort_by(|a, b| (&a.namespace, &a.value).cmp(&(&b.namespace, &b.value)));
        ids.dedup();
        for ext in ids {
            let claimed = sqlx::query_scalar!(
                "INSERT INTO book_edition_ids (edition_id, source, value) VALUES ($1, $2, $3)
                 ON CONFLICT (source, value) DO NOTHING RETURNING edition_id",
                e.id.0,
                ext.namespace,
                ext.value
            )
            .fetch_optional(&mut *tx)
            .await
            .map_err(be)?;
            if claimed.is_none() {
                let owner = sqlx::query_scalar!(
                    "SELECT edition_id FROM book_edition_ids WHERE source = $1 AND value = $2",
                    ext.namespace,
                    ext.value
                )
                .fetch_optional(&mut *tx)
                .await
                .map_err(be)?;
                tx.rollback().await.map_err(be)?;
                return match owner {
                    Some(o) => Ok(Some(EditionId(o))),
                    None => Err(RepoError::Backend(app::ports::CLAIM_RACE.into())),
                };
            }
        }
        tx.commit().await.map_err(be)?;
        Ok(None)
    }

    async fn release_id(&self, edition: EditionId, id: &ExternalId) -> Res<()> {
        sqlx::query!(
            "DELETE FROM book_edition_ids WHERE edition_id = $1 AND source = $2 AND value = $3",
            edition.0,
            id.namespace,
            id.value
        )
        .execute(&self.pool)
        .await
        .map_err(be)?;
        Ok(())
    }

    async fn update(&self, e: &Edition) -> Res<()> {
        let mut tx = self.begin().await?;
        sqlx::query!(
            "UPDATE book_editions SET title = $2, subtitle = $3, edition_name = $4, format = $5,
                    format_text = $6, publishers = $7, published = $8, year = $9, pages = $10,
                    pages_from = $11, language = $12, cover_asset = $13, cover_url = $14,
                    provenance = $15, updated_at = now()
             WHERE id = $1",
            e.id.0,
            e.title,
            e.subtitle,
            e.edition_name,
            e.format.as_str(),
            e.format_text,
            &e.publishers,
            e.published,
            e.year,
            pages_column(e)?,
            e.pages_from,
            e.language,
            e.cover_asset,
            e.cover_url,
            to_json(&e.provenance)?
        )
        .execute(&mut *tx)
        .await
        .map_err(be)?;
        for ext in &e.external_ids {
            sqlx::query!(
                "INSERT INTO book_edition_ids (edition_id, source, value) VALUES ($1, $2, $3)
                 ON CONFLICT (source, value) DO NOTHING",
                e.id.0,
                ext.namespace,
                ext.value
            )
            .execute(&mut *tx)
            .await
            .map_err(be)?;
        }
        tx.commit().await.map_err(be)
    }
}
