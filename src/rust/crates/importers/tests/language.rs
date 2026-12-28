#![cfg(feature = "generic")]
//! #22 (DEC-957): the language of a view rides in the progress object of a history entry;
//! the import stores it, an unknown language is dropped, a view without one stays without.

use std::sync::Arc;

use app::ports::JobQueue;
use domain::user::{Actor, Role};
use importers::{ImportState, Importer, MemImportStore};
use testkit::TestEnv;
use testkit::fakes::MemBlobs;

const FILE: &str = r#"{"format":"library-export","version":1}
{"source_id":"m1","kind":"movie","title":"Harbour Lights","year":1999,"status":"completed","history":[{"date":"2026-02-01T10:00:00Z","progress":{"type":"finished","language":"de"}},{"date":"2026-03-01T10:00:00Z","progress":{"type":"finished","language":"tlh"}},{"date":"2026-04-01T10:00:00Z","progress":{"type":"finished"}}]}
"#;

#[tokio::test]
async fn the_language_of_a_view_is_imported() {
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
    let entry = t.app.library(actor).await.unwrap().remove(0);
    let history = t.app.history(actor, entry.item_id).await.unwrap();
    let languages: Vec<Option<&str>> = history.iter().map(|e| e.language.as_deref()).collect();
    assert_eq!(languages, [Some("de"), None, None]);
}
