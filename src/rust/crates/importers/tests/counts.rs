#![cfg(feature = "generic")]
//! Issues #11 and #14: a row may carry `earlier_passes` (format version 1, an optional key,
//! 0 to 999) and the import sets it on the entry; a read-again run of a book in the history
//! imports and counts; a CSV file has the optional column too.

use std::sync::Arc;

use app::ports::JobQueue;
use domain::user::{Actor, Role};
use importers::{ImportState, Importer, MemImportStore};
use testkit::TestEnv;
use testkit::fakes::MemBlobs;

const FILE: &str = r#"{"format":"library-export","version":1}
{"source_id":"b1","kind":"book","title":"The Lighthouse Log","year":2019,"status":"completed","earlier_passes":3,"history":[{"date":"2026-02-01T10:00:00Z","progress":{"type":"paged","page":300}},{"date":"2026-03-01T10:00:00Z","progress":{"type":"rewatch"}},{"date":"2026-03-02T10:00:00Z","progress":{"type":"paged","page":300}}]}
{"source_id":"b2","kind":"book","title":"Too Often","year":2001,"status":"completed","earlier_passes":1000}
"#;

const CSV: &str = "source_id,kind,title,year,status,rating,notes,external_ids,finished_dates,lists,cover_url,earlier_passes\n\
m1,movie,Harbour Lights,1999,completed,,,,2026-01-01,,,2\n";

#[tokio::test]
async fn earlier_times_and_a_read_again_import() {
    let t = TestEnv::with_kinds(Arc::new(kinds::Registry::with_builtins()));
    let user = t
        .app
        .register_user("ben", "Ben", None, Role::Member)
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
    // the row with 1000 is refused, the other imports
    assert_eq!(r.errors.len(), 1, "{:#?}", r.errors);
    let entries = t.app.library(actor).await.unwrap();
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.earlier_passes, 3);
    let item = t.app.catalog_item(entry.item_id).await.unwrap();
    let kind = t.app.kind(&item.kind).unwrap();
    let history = t.app.history(actor, item.id).await.unwrap();
    // the first read, then a read again that was finished at the last page... without a page
    // total the run reads open: Completed from the file finishes it
    assert_eq!(app::times(true, &kind, &item, &history), 2);

    let r = importer
        .start(actor, "generic-csv", CSV.as_bytes().to_vec(), false)
        .await
        .unwrap();
    let r = importer.run(r.id).await.unwrap();
    assert_eq!(r.errors.len(), 0, "{:?}", r.errors);
    let movie = t
        .app
        .library(actor)
        .await
        .unwrap()
        .into_iter()
        .find(|e| e.item_id != item.id)
        .unwrap();
    assert_eq!(movie.earlier_passes, 2);
}
