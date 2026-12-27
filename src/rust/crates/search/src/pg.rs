//! Postgres fallback adapter: full-text search (`simple` configuration, weighted by field
//! importance) plus `pg_trgm` similarity, in table `search_docs` (store-pg migration
//! `0001_v1_baseline.sql`).

use app::ports::{PortError, SearchDoc, SearchHit, SearchIndex, SearchQuery};
use async_trait::async_trait;
use serde_json::Value;
use sqlx::PgPool;

use crate::{is_private, searchable};

// Takes the error by value so it can be passed to `map_err` directly.
#[allow(clippy::needless_pass_by_value)]
fn pe(e: sqlx::Error) -> PortError {
    PortError(format!("search db: {e}"))
}

#[derive(Clone)]
pub struct PgSearch {
    pool: PgPool,
}

impl PgSearch {
    #[must_use]
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Remove every document of an index (full reindex).
    ///
    /// # Errors
    /// Database errors.
    pub async fn clear(&self, index: &str) -> Result<(), PortError> {
        sqlx::query!("DELETE FROM search_docs WHERE index_name = $1", index)
            .execute(&self.pool)
            .await
            .map_err(pe)?;
        Ok(())
    }
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(text_of).collect::<Vec<_>>().join(" "),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Searchable text per weight class: A = first searchable attribute (title), B = second,
/// C = the rest. A second attribute that only repeats the first (an original title equal to
/// the title) is left out: it doubled the text score of exactly those documents (OT1B-3).
fn weighted(index: &str, fields: &Value) -> [String; 3] {
    let attrs = searchable(index);
    let get = |a: &str| fields.get(a).map(text_of).unwrap_or_default();
    let first = attrs.first().map(|a| get(a)).unwrap_or_default();
    let second = attrs
        .get(1)
        .map(|a| get(a))
        .filter(|s| s.trim().to_lowercase() != first.trim().to_lowercase())
        .unwrap_or_default();
    [
        first,
        second,
        attrs
            .iter()
            .skip(2)
            .map(|a| get(a))
            .collect::<Vec<_>>()
            .join(" "),
    ]
}

#[async_trait]
impl SearchIndex for PgSearch {
    async fn upsert(&self, index: &str, docs: Vec<SearchDoc>) -> Result<(), PortError> {
        let mut tx = self.pool.begin().await.map_err(pe)?;
        for d in docs {
            let [a, b, c] = weighted(index, &d.fields);
            // the other titles and season names are matched as text too (#12), not only as
            // whole words
            let others = ["aka", "seasons"]
                .iter()
                .filter_map(|f| d.fields.get(*f).map(text_of))
                .collect::<Vec<_>>()
                .join(" ");
            let body = format!("{a} {b} {others}");
            sqlx::query!(
                "INSERT INTO search_docs (index_name, id, owner_id, fields, body, tsv)
                 VALUES ($1, $2, $3, $4, $5,
                     setweight(to_tsvector('simple', $6), 'A')
                     || setweight(to_tsvector('simple', $7), 'B')
                     || setweight(to_tsvector('simple', $8), 'C'))
                 ON CONFLICT (index_name, id) DO UPDATE SET owner_id = EXCLUDED.owner_id,
                     fields = EXCLUDED.fields, body = EXCLUDED.body, tsv = EXCLUDED.tsv",
                index,
                d.id,
                d.owner.map(|o| o.0),
                d.fields,
                body.trim(),
                a,
                b,
                c
            )
            .execute(&mut *tx)
            .await
            .map_err(pe)?;
        }
        tx.commit().await.map_err(pe)
    }

    async fn delete(&self, index: &str, ids: Vec<String>) -> Result<(), PortError> {
        sqlx::query!(
            "DELETE FROM search_docs WHERE index_name = $1 AND id = ANY($2)",
            index,
            &ids
        )
        .execute(&self.pool)
        .await
        .map_err(pe)?;
        Ok(())
    }

    async fn search(&self, q: SearchQuery) -> Result<Vec<SearchHit>, PortError> {
        crate::check(&q)?;
        let owner = is_private(&q.index).then_some(q.viewer.0);
        // allowlisted keys (checked above) and values as parameters: no SQL is built from input
        let filter = serde_json::Value::Object(
            q.filters
                .iter()
                .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                .collect(),
        );
        let limit = i64::try_from(q.limit.clamp(1, 100)).unwrap_or(20);
        // Words first, typos second (Meilisearch's order of ranking rules: words, typo):
        // documents holding the words or the text come first; only when they do not fill the
        // page are the closest misspellings added (`word_similarity`, so a typo in a long
        // title still matches). The typo scan is skipped (one-time filter) when the page is
        // full; it was the costly part under load (DEC-493). Among the documents holding the
        // words the title decides before the text score (OT-3): the title that is the query,
        // then titles that start with it, then the source's popularity when the document
        // has one (the tie-break between "Harry Potter and the Philosopher's Stone" and a
        // derivative title, DEC-611), then `ts_rank` + `similarity`, which alone ranked by
        // how short the text is and how often it repeats the words. One leading article of
        // the title (en: the, a, an; de: der, die, das, ein, eine) is skipped for both title
        // rules, so "The Avengers" is the title for "avengers" (DEC-612); the title as
        // written is compared too, so "The Thing" is still the title for "the thing". The two
        // `OFFSET 0` keep the lower-cased title and its form without the article computed
        // once per matching row (measured, DEC-611). `popularity` is written by the indexer
        // only, as a number or null.
        let title = searchable(&q.index).first().copied().unwrap_or_default();
        let rows = sqlx::query!(
            r#"WITH exact AS (
                   SELECT id, fields, score, pop,
                          (raw = lower($3) OR bare = lower($3)) AS whole,
                          (starts_with(raw, lower($3)) OR starts_with(bare, lower($3))) AS lead
                   FROM (SELECT id, fields, score, pop, raw,
                                regexp_replace(raw, '^(the|a|an|der|die|das|ein|eine) ', '')
                                    AS bare
                         FROM (SELECT id, fields,
                                      ts_rank(tsv, query) + similarity(body, $3) AS score,
                                      lower(fields ->> $6) AS raw,
                                      (fields ->> 'popularity')::float8 AS pop
                               FROM search_docs, websearch_to_tsquery('simple', $3) AS query
                               WHERE index_name = $1
                                 AND ($2::uuid IS NULL OR owner_id = $2)
                                 AND (SELECT bool_and(fields ->> f.key = f.value)
                                      FROM jsonb_each_text($4::jsonb) AS f) IS NOT FALSE
                                 AND ($3 = '' OR tsv @@ query OR body ILIKE '%' || $3 || '%')
                               OFFSET 0) AS matched
                         OFFSET 0) AS titled
                   ORDER BY whole DESC NULLS LAST, lead DESC NULLS LAST, pop DESC NULLS LAST,
                            score DESC, id
                   LIMIT $5),
               typos AS (
                   SELECT id, fields, word_similarity($3, body) AS score
                   FROM search_docs
                   WHERE (SELECT count(*) FROM exact) < $5
                     AND $3 <> ''
                     AND index_name = $1
                     AND ($2::uuid IS NULL OR owner_id = $2)
                     AND (SELECT bool_and(fields ->> f.key = f.value)
                          FROM jsonb_each_text($4::jsonb) AS f) IS NOT FALSE
                     AND $3 <% body
                     AND id NOT IN (SELECT id FROM exact)
                   ORDER BY score DESC, id
                   LIMIT $5)
               SELECT id AS "id!", fields AS "fields!"
               FROM (SELECT id, fields, 0 AS phase, score, whole, lead, pop FROM exact
                     UNION ALL
                     SELECT id, fields, 1, score, false, false, NULL::float8 FROM typos) AS hits
               ORDER BY phase, whole DESC NULLS LAST, lead DESC NULLS LAST, pop DESC NULLS LAST,
                        score DESC, id
               LIMIT $5"#,
            q.index,
            owner,
            q.text.trim(),
            filter,
            limit,
            title
        )
        .fetch_all(&self.pool)
        .await
        .map_err(pe)?;
        Ok(rows
            .into_iter()
            .map(|r| SearchHit {
                id: r.id,
                fields: r.fields,
            })
            .collect())
    }
}
