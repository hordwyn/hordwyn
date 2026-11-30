//! `cli editions match [--apply]` (issue #20, design Q14): the migration sets no edition, so
//! an entry of a book that was added through an ISBN (its item holds an `isbn` id) gets the
//! edition of that ISBN here, once the owner runs it after the upgrade. Without `--apply`
//! nothing is written: it lists what it would set, with the page total of the work and who
//! set it (a total a person set stays on the work, nothing is lost).

use std::collections::HashMap;

use app::{App, EditionChoice, NewEdition};
use catalog_core::{Ctx, DetailsRequest, EditionSnapshot, Editions};
use domain::catalog::ExternalId;
use domain::edition::Edition;
use domain::user::Actor;

/// One entry the command looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditionMatch {
    pub user: String,
    pub title: String,
    pub isbn: String,
    /// The edition in one line, when one was found.
    pub edition: Option<String>,
    /// The work's page total and who gave it (`openlibrary`, `user`).
    pub work_pages: Option<(u64, String)>,
    /// Why there is none.
    pub reason: Option<String>,
}

/// An edition in one line, for the command's report.
fn line(e: &Edition) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(n) = &e.edition_name {
        parts.push(n.clone());
    }
    parts.push(e.format.as_str().into());
    match (e.publisher(), e.year) {
        (Some(p), Some(y)) => parts.push(format!("{p} {y}")),
        (Some(p), None) => parts.push(p.into()),
        (None, Some(y)) => parts.push(y.to_string()),
        (None, None) => {}
    }
    if let Some(p) = e.pages {
        parts.push(format!("{p} pages"));
    }
    parts.join(", ")
}

/// What the source says of an ISBN, asked once per ISBN.
type Asked = HashMap<String, Result<Option<EditionSnapshot>, String>>;

/// Every entry of a book without an edition whose item was found by an ISBN: the edition of
/// that ISBN (a stored one, else the source's), set when `apply`.
///
/// # Errors
/// Storage errors. A source that cannot be asked is that entry's reason.
pub async fn match_editions(
    app: &App,
    source: &dyn Editions,
    ctx: &Ctx,
    apply: bool,
) -> anyhow::Result<Vec<EditionMatch>> {
    let mut asked: Asked = HashMap::new();
    let mut out = Vec::new();
    for u in app.repos.users.list().await? {
        let actor = Actor {
            user_id: u.id,
            role: u.role,
        };
        for entry in app.library(actor).await? {
            if entry.edition.is_some() || !app.takes_editions(&entry.kind) {
                continue;
            }
            let item = app.catalog_item(entry.item_id).await?;
            let Some(isbn) = item
                .external_ids
                .iter()
                .find(|x| x.namespace == app::EDITION_ISBN)
                .map(|x| x.value.clone())
            else {
                continue;
            };
            let work_pages = item
                .attributes
                .get("page_count")
                .and_then(serde_json::Value::as_u64)
                .map(|p| {
                    let from = item
                        .provenance
                        .get("attributes.page_count")
                        .cloned()
                        .unwrap_or_default();
                    (p, from)
                });
            let mut row = EditionMatch {
                user: u.username.clone(),
                title: item.title.clone(),
                isbn: isbn.clone(),
                edition: None,
                work_pages,
                reason: None,
            };
            let id = ExternalId::new(app::EDITION_ISBN, isbn.clone());
            let stored = app
                .edition_at_source(&id)
                .await?
                .filter(|e| e.item_id == item.id);
            let edition = if let Some(e) = stored {
                Some(e)
            } else {
                if !asked.contains_key(&isbn) {
                    let req = DetailsRequest {
                        kind: item.kind.to_string(),
                        id: isbn.clone(),
                        language: None,
                    };
                    let got = source.edition(ctx, &req).await.map_err(|e| e.to_string());
                    asked.insert(isbn.clone(), got);
                }
                match &asked[&isbn] {
                    Ok(Some(snap)) if snap.format.readable() => {
                        let new: NewEdition = catalog_core::editions::new_edition(snap);
                        if apply {
                            Some(app.store_edition(item.id, new).await?)
                        } else {
                            Some(preview(item.id, &new))
                        }
                    }
                    Ok(Some(_)) => {
                        row.reason = Some("the ISBN is an audio edition".into());
                        None
                    }
                    Ok(None) => {
                        row.reason = Some("the source holds no edition with it".into());
                        None
                    }
                    Err(e) => {
                        row.reason = Some(format!("the source could not be asked: {e}"));
                        None
                    }
                }
            };
            if let Some(e) = &edition {
                row.edition = Some(line(e));
                if apply {
                    app.set_edition(actor, item.id, EditionChoice::Stored(e.id), None)
                        .await?;
                }
            }
            out.push(row);
        }
    }
    Ok(out)
}

/// What a dry run shows of an edition it would store.
fn preview(item: domain::ids::ItemId, n: &NewEdition) -> Edition {
    Edition {
        id: domain::ids::EditionId(uuid::Uuid::nil()),
        item_id: item,
        external_ids: n.external_ids.clone(),
        title: n.title.clone(),
        subtitle: n.subtitle.clone(),
        edition_name: n.edition_name.clone(),
        format: n.format.unwrap_or(domain::edition::EditionFormat::Unknown),
        format_text: n.format_text.clone(),
        publishers: n.publishers.clone(),
        published: n.published.clone(),
        year: n.year,
        pages: n.pages,
        pages_from: n.pages_from.clone(),
        language: n.language.clone(),
        cover_asset: None,
        cover_url: n.cover_url.clone(),
        provenance: std::collections::BTreeMap::new(),
    }
}

/// The lines `cli editions match` prints.
#[must_use]
pub fn editions_text(rows: &[EditionMatch], apply: bool) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let mut set = 0;
    for r in rows {
        let pages = r.work_pages.as_ref().map_or(String::new(), |(p, from)| {
            let who = if from == app::USER_PROVENANCE {
                "set by a person, it stays on the work".to_string()
            } else if from.is_empty() {
                "it stays on the work".to_string()
            } else {
                format!("from {from}, it stays on the work")
            };
            format!("; the book's page total {p}, {who}")
        });
        match (&r.edition, &r.reason) {
            (Some(e), _) => {
                set += 1;
                let word = if apply { "set" } else { "would set" };
                let _ = writeln!(
                    out,
                    "{word}  {}: {} -> {e} (ISBN {}{pages})",
                    r.user, r.title, r.isbn
                );
            }
            (None, reason) => {
                let _ = writeln!(
                    out,
                    "no edition  {}: {} (ISBN {}): {}",
                    r.user,
                    r.title,
                    r.isbn,
                    reason.as_deref().unwrap_or("none found")
                );
            }
        }
    }
    let _ = write!(
        out,
        "{set} of {} entries {}",
        rows.len(),
        if apply {
            "have their edition now"
        } else {
            "would get their edition; nothing was changed, run it again with --apply"
        }
    );
    out
}

#[cfg(all(test, feature = "openlibrary"))]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use app::ports::Lane;
    use app::{NewCatalogItem, USER_PROVENANCE};
    use domain::kind::KindId;
    use testkit::{ReplayHttp, TestEnv};

    use super::*;

    /// The worked example (A0, Q14): the owner's book was added through its ISBN and has a
    /// page total a person set; a dry run shows the edition and that total, `--apply` sets
    /// it and keeps the total on the work. A book without an ISBN is left alone.
    #[tokio::test]
    async fn an_entry_added_through_an_isbn_gets_that_edition() {
        let env = TestEnv::with_kinds(Arc::new(kinds::Registry::with_builtins()));
        let http = Arc::new(ReplayHttp::from_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/connectors/fixtures/openlibrary"),
        ));
        let ctx = Ctx::new(http.clone(), Lane::BackgroundRefresh);
        let ol = connectors::openlibrary::OpenLibrary::new();
        let me = env
            .app
            .register_user("robin", "Robin", None, domain::user::Role::Member)
            .await
            .unwrap();
        let actor = Actor {
            user_id: me.id,
            role: me.role,
        };
        let book = |title: &str, ids: Vec<ExternalId>| NewCatalogItem {
            kind: KindId::new("book").unwrap(),
            title: title.into(),
            original_title: None,
            year: Some(2015),
            description: None,
            external_ids: ids,
            attributes: serde_json::json!({}),
            cover_url: None,
            popularity: None,
        };
        let thorns = env
            .app
            .upsert_catalog_item(book(
                "A Court of Thorns and Roses",
                vec![
                    ExternalId::new("openlibrary", "OL17352669W"),
                    ExternalId::new("isbn", "9781547604173"),
                ],
            ))
            .await
            .unwrap();
        env.app.set_item_page_count(thorns.id, 600).await.unwrap();
        let plain = env
            .app
            .upsert_catalog_item(book(
                "Untitled",
                vec![ExternalId::new("openlibrary", "OL1W")],
            ))
            .await
            .unwrap();
        for i in [&thorns, &plain] {
            env.app.add_to_library(actor, i.id, None).await.unwrap();
        }

        let dry = match_editions(&env.app, &ol, &ctx, false).await.unwrap();
        assert_eq!(dry.len(), 1, "only the book with an ISBN");
        let text = editions_text(&dry, false);
        assert!(
            text.contains(
                "would set  robin: A Court of Thorns and Roses -> Collector's Edition, \
                 hardcover, Bloomsbury YA 2019, 433 pages (ISBN 9781547604173; the book's \
                 page total 600, set by a person, it stays on the work)"
            ),
            "{text}"
        );
        assert!(text.ends_with("nothing was changed, run it again with --apply"));
        assert_eq!(
            env.store.state().editions.len(),
            0,
            "a dry run stores nothing"
        );
        assert_eq!(
            env.app
                .entry(actor, thorns.id)
                .await
                .unwrap()
                .unwrap()
                .edition,
            None
        );

        let done = match_editions(&env.app, &ol, &ctx, true).await.unwrap();
        assert!(editions_text(&done, true).starts_with("set  robin"));
        let entry = env.app.entry(actor, thorns.id).await.unwrap().unwrap();
        let ed = env.app.edition(entry.edition.unwrap()).await.unwrap();
        assert_eq!(ed.pages, Some(433));
        let work = env.app.catalog_item(thorns.id).await.unwrap();
        assert_eq!(work.attributes["page_count"], 600);
        assert_eq!(work.provenance["attributes.page_count"], USER_PROVENANCE);
        // a second run finds nothing left to do
        assert_eq!(
            match_editions(&env.app, &ol, &ctx, true)
                .await
                .unwrap()
                .len(),
            0
        );
    }
}
