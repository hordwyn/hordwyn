#![cfg(feature = "generic")]
//! Issue #20 (Q13): the export row of a book may carry its `edition` (format version 1, an
//! optional key). The import sets it on the entry, found by its ids or made from its fields,
//! and the paged history that names the file's edition id is read in it here: the step
//! carried over to it still counts no pages. A row without an edition imports as before.

use std::sync::Arc;

use app::ports::JobQueue;
use domain::progress::Progress;
use domain::user::{Actor, Role};
use importers::{ImportState, Importer, MemImportStore};
use testkit::TestEnv;
use testkit::fakes::MemBlobs;

const FILE: &str = r#"{"format":"library-export","version":1}
{"source_id":"b1","kind":"book","title":"A Court of Thorns and Roses","year":2015,"external_ids":{"openlibrary":"OL17352669W"},"status":"in_progress","edition":{"id":"0192f000-0000-7000-8000-000000000001","openlibrary":"OL28352792M","isbn13":"9781547604173","format":"hardcover","publisher":"Bloomsbury YA","year":2019,"pages":433},"history":[{"date":"2026-11-20T10:00:00Z","progress":{"type":"paged","page":200}},{"date":"2026-11-21T10:00:00Z","progress":{"type":"paged","page":191,"edition":"0192f000-0000-7000-8000-000000000001"}},{"date":"2026-11-22T10:00:00Z","progress":{"type":"paged","page":231,"edition":"0192f000-0000-7000-8000-000000000001"}}]}
{"source_id":"b2","kind":"book","title":"Without an edition","year":2001,"status":"planned"}
"#;

#[tokio::test]
async fn an_imported_book_gets_its_edition_and_its_pages_count_in_it() {
    let t = TestEnv::with_kinds(Arc::new(kinds::Registry::with_builtins()));
    let user = t
        .app
        .register_user("anna", "Anna", None, Role::Member)
        .await
        .unwrap();
    let actor = Actor {
        user_id: user.id,
        role: user.role,
    };
    let importer = Importer::new(
        t.app.clone(),
        Arc::new(MemImportStore::default()),
        Arc::new(MemBlobs::default()),
        t.jobs.clone() as Arc<dyn JobQueue>,
    );
    let r = importer
        .start(actor, "generic-jsonl", FILE.as_bytes().to_vec(), false)
        .await
        .unwrap();
    let r = importer.run(r.id).await.unwrap();
    assert_eq!(r.state, ImportState::Done, "{:?}", r.errors);
    assert_eq!(r.errors.len(), 0, "{:?}", r.errors);
    let mut with = None;
    for entry in t.app.library(actor).await.unwrap() {
        let item = t.app.catalog_item(entry.item_id).await.unwrap();
        if item.title == "Without an edition" {
            assert_eq!(entry.edition, None);
        } else {
            with = Some((entry, item));
        }
    }
    let (entry, item) = with.expect("the book with an edition");
    let ed = t
        .app
        .edition(entry.edition.expect("an edition"))
        .await
        .unwrap();
    assert_eq!(ed.external_id("openlibrary"), Some("OL28352792M"));
    assert_eq!(ed.external_id("isbn"), Some("9781547604173"));
    assert_eq!(ed.pages, Some(433));
    assert_eq!(ed.publishers, ["Bloomsbury YA"]);
    // the history's edition id is the file's: here it is the edition just made
    let history = t.app.history(actor, item.id).await.unwrap();
    let editions: Vec<_> = history
        .iter()
        .map(|e| match e.progress {
            Progress::Paged { edition, .. } => edition,
            _ => None,
        })
        .collect();
    assert_eq!(editions, [None, Some(ed.id), Some(ed.id)]);
    // 200 in the work, the carried-over 191 reads nothing, 40 in the edition
    let row = t.app.library_row(actor, item.id).await.unwrap();
    assert_eq!(row.summary.pages_read, 240);
    assert_eq!(row.item.attributes["page_count"], 433);
}
