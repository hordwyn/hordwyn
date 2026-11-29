//! Book editions on Postgres (issue #20, migration 0002): an edition with its ids, the claim
//! of an id by one edition, the edition of a library entry, and what a delete takes along.

mod common;

use app::ports::{EditionRepo, LibraryRepo};
use domain::catalog::ExternalId;
use domain::edition::{Edition, EditionFormat, pages_from};
use domain::ids::{EditionId, ItemId};

fn edition(n: u128, item: ItemId, ids: &[(&str, &str)]) -> Edition {
    Edition {
        id: EditionId(uuid::Uuid::from_u128(n)),
        item_id: item,
        external_ids: ids.iter().map(|(s, v)| ExternalId::new(*s, *v)).collect(),
        title: Some("A Court of Thorns and Roses".into()),
        subtitle: None,
        edition_name: Some("Collector's Edition".into()),
        format: EditionFormat::Hardcover,
        format_text: Some("hardcover".into()),
        publishers: vec!["Bloomsbury YA".into()],
        published: Some("Nov 05, 2019".into()),
        year: Some(2019),
        pages: Some(433),
        pages_from: Some(pages_from::PAGINATION.into()),
        language: Some("eng".into()),
        cover_asset: None,
        cover_url: Some("https://covers.example/b/id/10300042-L.jpg".into()),
        provenance: [("pages".to_string(), "openlibrary".to_string())].into(),
    }
}

#[tokio::test]
async fn an_edition_reads_back_with_its_ids_and_one_id_has_one_edition() {
    let Some(env) = common::env().await else {
        return;
    };
    let item = common::item(&env.app, "book", "Thorns").await;
    let ed = edition(
        1,
        item.id,
        &[("openlibrary", "OL28352792M"), ("isbn", "9781547604173")],
    );
    assert_eq!(
        EditionRepo::insert_new(&env.store, &ed).await.unwrap(),
        None
    );
    let mut back = EditionRepo::get(&env.store, ed.id).await.unwrap().unwrap();
    back.external_ids.sort();
    let mut want = ed.clone();
    want.external_ids.sort();
    assert_eq!(back, want);
    let by_isbn = env
        .store
        .by_external_id(&ExternalId::new("isbn", "9781547604173"))
        .await
        .unwrap();
    assert_eq!(by_isbn.map(|e| e.id), Some(ed.id));
    // another edition with one of these ids: nothing written, the owner answered
    let other = edition(2, item.id, &[("isbn", "9781547604173")]);
    assert_eq!(
        EditionRepo::insert_new(&env.store, &other).await.unwrap(),
        Some(ed.id)
    );
    assert_eq!(EditionRepo::get(&env.store, other.id).await.unwrap(), None);
    assert_eq!(
        common::count(&env.store, "SELECT COUNT(*) FROM book_editions").await,
        1
    );
    // an update writes the fields and adds a new id, never takes one away
    let mut changed = ed.clone();
    changed.pages = Some(440);
    changed.pages_from = Some(pages_from::USER.into());
    changed.external_ids = vec![ExternalId::new("isbn", "1547604174")];
    EditionRepo::update(&env.store, &changed).await.unwrap();
    let back = EditionRepo::get(&env.store, ed.id).await.unwrap().unwrap();
    assert_eq!(back.pages, Some(440));
    assert_eq!(back.external_ids.len(), 3);
    assert_eq!(
        EditionRepo::for_item(&env.store, item.id)
            .await
            .unwrap()
            .len(),
        1,
        "the editions of the work"
    );
}

#[tokio::test]
async fn an_entry_keeps_its_edition_and_loses_it_with_the_edition() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let (_, me) = common::user(app, "robin").await;
    let item = common::item(app, "book", "Thorns").await;
    let ed = edition(1, item.id, &[("openlibrary", "OL28352792M")]);
    EditionRepo::insert_new(&env.store, &ed).await.unwrap();
    let mut entry = app.add_to_library(me, item.id, None).await.unwrap();
    assert_eq!(entry.edition, None, "a new entry names no edition");
    entry.edition = Some(ed.id);
    LibraryRepo::upsert(&env.store, &entry).await.unwrap();
    let back = LibraryRepo::get(&env.store, me.user_id, item.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(back.edition, Some(ed.id));
    let page = app
        .library_query(me, app::LibraryQuery::default())
        .await
        .unwrap();
    assert_eq!(page.rows[0].entry.edition, Some(ed.id));
    // the edition goes: the entry stays, without an edition (ON DELETE SET NULL)
    sqlx::query("DELETE FROM book_editions")
        .execute(env.store.pool())
        .await
        .unwrap();
    let back = LibraryRepo::get(&env.store, me.user_id, item.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(back.edition, None);
}
