//! Book editions in the app (issue #20, docs/design/book-editions.md): an edition stored from
//! a source and refreshed (a person's page total kept), the entry's edition and what it
//! changes for its reader (page total, cover; not title or year), "Continue on page N" and
//! the stats of a change of edition, pages logged in the entry's edition, entering an
//! edition by hand, and what is refused.

mod common;

use app::{EditionChoice, ManualEdition, NewEdition};
use chrono::Duration;
use domain::catalog::{CatalogItem, ExternalId};
use domain::edition::{EditionFormat, pages_from};
use domain::progress::Progress;
use domain::user::Actor;
use serde_json::json;
use testkit::TestEnv;

/// The work of the worked example (A0) with the median of its editions.
async fn work(env: &TestEnv) -> CatalogItem {
    let item = common::item(&env.app, "book", "A Court of Thorns and Roses").await;
    let mut item = env.app.catalog_item(item.id).await.unwrap();
    item.attributes = json!({"page_count": 454});
    item.year = Some(2015);
    item.cover_url = Some("https://covers.example/work.jpg".into());
    item.provenance
        .insert("attributes.page_count".into(), "openlibrary".into());
    app::ports::CatalogRepo::upsert(&*env.store, &item)
        .await
        .unwrap();
    item
}

/// The Collector's Edition as Open Library lists it.
fn collectors() -> NewEdition {
    NewEdition {
        source: "openlibrary".into(),
        external_ids: vec![
            ExternalId::new("openlibrary", "OL28352792M"),
            ExternalId::new("isbn", "9781547604173"),
        ],
        title: Some("A Court of Thorns and Roses".into()),
        edition_name: Some("Collector's Edition".into()),
        format: Some(EditionFormat::Hardcover),
        format_text: Some("hardcover".into()),
        publishers: vec!["Bloomsbury YA".into()],
        published: Some("Nov 05, 2019".into()),
        year: Some(2019),
        pages: Some(433),
        pages_from: Some(pages_from::PAGINATION.into()),
        language: Some("eng".into()),
        cover_url: Some("https://covers.example/10300042-L.jpg".into()),
        ..NewEdition::default()
    }
}

fn page(p: u32) -> Progress {
    Progress::Paged {
        page: Some(p),
        chapter: None,
        volume: None,
        edition: None,
    }
}

async fn read(env: &TestEnv, me: Actor, item: &CatalogItem, p: u32) {
    env.clock.advance(Duration::minutes(10));
    env.app
        .log_progress(me, item.id, page(p), None, None)
        .await
        .unwrap();
}

#[tokio::test]
async fn an_edition_from_a_source_is_stored_once_and_keeps_a_page_total_a_person_set() {
    let env = TestEnv::new();
    let item = work(&env).await;
    let ed = env.app.store_edition(item.id, collectors()).await.unwrap();
    assert_eq!(ed.pages, Some(433));
    assert_eq!(ed.provenance["pages"], "openlibrary");
    // the same edition again (by its ISBN only): the same record
    let again = NewEdition {
        external_ids: vec![ExternalId::new("isbn", "9781547604173")],
        ..collectors()
    };
    assert_eq!(
        env.app.store_edition(item.id, again).await.unwrap().id,
        ed.id
    );
    // a person corrects the pages: a refresh from the source keeps them
    let fixed = env.app.set_edition_pages(ed.id, 432).await.unwrap();
    assert_eq!(fixed.pages_from.as_deref(), Some(pages_from::USER));
    let refreshed = env.app.store_edition(item.id, collectors()).await.unwrap();
    assert_eq!(refreshed.pages, Some(432));
    assert_eq!(refreshed.provenance["pages"], "user");
    assert_eq!(
        refreshed.edition_name.as_deref(),
        Some("Collector's Edition")
    );
    assert_eq!(env.app.stored_editions(item.id).await.unwrap().len(), 1);
    // an edition of this one work only
    let other = common::item(&env.app, "book", "Another book").await;
    let err = env.app.store_edition(other.id, collectors()).await;
    assert!(matches!(err, Err(app::AppError::Conflict(_))), "{err:?}");
    // a movie has no editions
    let movie = common::item(&env.app, "movie", "Heat").await;
    assert!(env.app.store_edition(movie.id, collectors()).await.is_err());
}

#[tokio::test]
async fn the_reader_of_an_edition_sees_its_pages_and_cover_and_the_work_title_and_year() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "robin").await;
    let (_, other) = common::user(&env, "sam").await;
    let item = work(&env).await;
    env.app.add_to_library(other, item.id, None).await.unwrap();
    let (entry, ed) = env
        .app
        .set_edition(
            me,
            item.id,
            EditionChoice::Source(Box::new(collectors())),
            None,
        )
        .await
        .unwrap();
    let ed = ed.unwrap();
    assert_eq!(entry.edition, Some(ed.id));
    let row = env.app.library_row(me, item.id).await.unwrap();
    assert_eq!(row.edition.as_ref().map(|e| e.id), Some(ed.id));
    assert_eq!(row.item.attributes["page_count"], 433);
    assert_eq!(
        row.item.provenance["attributes.page_count"], "pagination",
        "no estimate"
    );
    assert_eq!(
        row.item.cover_url.as_deref(),
        Some("https://covers.example/10300042-L.jpg")
    );
    assert_eq!(row.item.title, "A Court of Thorns and Roses");
    assert_eq!(row.item.year, Some(2015), "the first publication stays");
    let app::NextStep::Page { pages, .. } = row.next_step else {
        panic!("{:?}", row.next_step);
    };
    assert_eq!(pages, Some(433));
    // the other reader and the shared item keep the work's
    let theirs = env.app.library_row(other, item.id).await.unwrap();
    assert_eq!(theirs.item.attributes["page_count"], 454);
    assert_eq!(theirs.edition, None);
    let shared = env.app.catalog_item(item.id).await.unwrap();
    assert_eq!(shared.attributes["page_count"], 454);
    // the library page reads the same
    let page = env
        .app
        .library_query(me, app::LibraryQuery::default())
        .await
        .unwrap();
    assert_eq!(page.rows[0].item.attributes["page_count"], 433);
    // "No specific edition": the work's total again
    let (entry, none) = env
        .app
        .set_edition(me, item.id, EditionChoice::None, None)
        .await
        .unwrap();
    assert_eq!((entry.edition, none), (None, None));
    let row = env.app.library_row(me, item.id).await.unwrap();
    assert_eq!(row.item.attributes["page_count"], 454);
}

/// Q7: page 200 of the work, then the Collector's Edition with "Continue on page 300" (the
/// suggestion edited): the carried-over step reads nothing, whether it goes forward or back;
/// pages after it count in the new edition.
#[tokio::test]
async fn a_change_mid_read_carries_the_position_over_and_counts_no_pages() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "robin").await;
    let item = work(&env).await;
    read(&env, me, &item, 200).await;
    env.clock.advance(Duration::minutes(10));
    let (entry, ed) = env
        .app
        .set_edition(
            me,
            item.id,
            EditionChoice::Source(Box::new(collectors())),
            Some(300),
        )
        .await
        .unwrap();
    let ed = ed.unwrap();
    assert_eq!(entry.status.value.as_str(), "in_progress");
    let history = env.app.history(me, item.id).await.unwrap();
    assert_eq!(
        history.last().map(|e| e.progress.clone()),
        Some(Progress::Paged {
            page: Some(300),
            chapter: None,
            volume: None,
            edition: Some(ed.id),
        })
    );
    // a page logged without naming an edition is read in the entry's
    read(&env, me, &item, 340).await;
    let history = env.app.history(me, item.id).await.unwrap();
    assert!(matches!(
        history.last().map(|e| &e.progress),
        Some(Progress::Paged { page: Some(340), edition: Some(e), .. }) if *e == ed.id
    ));
    let row = env.app.library_row(me, item.id).await.unwrap();
    assert_eq!((row.summary.page, row.summary.pages_read), (Some(340), 240));
    let totals = env.app.stats_totals(me).await.unwrap();
    assert_eq!(totals.overall.amounts.pages, 240, "200 + 0 + 40");
    // a page beyond the new edition's total is refused, and nothing changes
    let err = env
        .app
        .set_edition(me, item.id, EditionChoice::Stored(ed.id), Some(434))
        .await;
    assert!(err.is_err());
}

#[tokio::test]
async fn an_edition_entered_by_hand_is_the_readers_and_audio_is_refused() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "robin").await;
    let item = work(&env).await;
    let manual = ManualEdition {
        format: Some(EditionFormat::Paperback),
        publisher: Some("  Bloomsbury  ".into()),
        year: Some(2020),
        pages: Some(420),
        isbn: Some("978-1-4088-5786-1".into()),
    };
    let (_, ed) = env
        .app
        .set_edition(me, item.id, EditionChoice::Manual(manual.clone()), None)
        .await
        .unwrap();
    let ed = ed.unwrap();
    assert_eq!(ed.publishers, ["Bloomsbury"]);
    assert_eq!(ed.external_id("isbn"), Some("9781408857861"));
    assert_eq!(
        (ed.pages, ed.pages_from.as_deref()),
        (Some(420), Some("user"))
    );
    assert_eq!(ed.provenance["pages"], "user");
    // the same ISBN by hand again: the same edition
    let again = env
        .app
        .enter_edition(item.id, manual.clone())
        .await
        .unwrap();
    assert_eq!(again.id, ed.id);
    let bad = ManualEdition {
        isbn: Some("978-1-4088-5786-2".into()),
        ..manual.clone()
    };
    assert!(
        env.app.enter_edition(item.id, bad).await.is_err(),
        "check digit"
    );
    let no_pages = ManualEdition {
        pages: Some(0),
        isbn: None,
        ..manual.clone()
    };
    assert!(env.app.enter_edition(item.id, no_pages).await.is_err());
    let audio = ManualEdition {
        format: Some(EditionFormat::Audio),
        isbn: None,
        ..manual
    };
    assert!(env.app.enter_edition(item.id, audio).await.is_err());
    // an audio edition a source listed is stored, but no entry reads it
    let cd = NewEdition {
        external_ids: vec![ExternalId::new("openlibrary", "OL26000001M")],
        format: Some(EditionFormat::Audio),
        pages: None,
        ..collectors()
    };
    let err = env
        .app
        .set_edition(me, item.id, EditionChoice::Source(Box::new(cd)), None)
        .await;
    assert!(err.is_err(), "{err:?}");
    let entry = env.app.entry(me, item.id).await.unwrap().unwrap();
    assert_eq!(entry.edition, Some(ed.id), "unchanged");
}

/// R3-11: an ISBN typed on the wrong book does not block the edition a source answers for
/// the right one: the source wins the ISBN, the hand-entered edition stays without it.
#[tokio::test]
async fn an_isbn_typed_on_the_wrong_book_gives_way_to_the_source() {
    let env = TestEnv::new();
    let (_, me) = common::user(&env, "robin").await;
    let (_, ben) = common::user(&env, "ben").await;
    let wrong = common::item(&env.app, "book", "Some Other Book").await;
    let manual = ManualEdition {
        format: Some(EditionFormat::Hardcover),
        publisher: None,
        year: None,
        pages: Some(300),
        isbn: Some("9781547604173".into()),
    };
    let (_, typed) = env
        .app
        .set_edition(ben, wrong.id, EditionChoice::Manual(manual), None)
        .await
        .unwrap();
    let typed = typed.unwrap();
    let item = work(&env).await;
    let (_, ed) = env
        .app
        .set_edition(
            me,
            item.id,
            EditionChoice::Source(Box::new(collectors())),
            None,
        )
        .await
        .unwrap();
    let ed = ed.unwrap();
    assert_eq!(ed.item_id, item.id);
    assert_eq!(ed.external_id("isbn"), Some("9781547604173"));
    let kept = env.app.edition(typed.id).await.unwrap();
    assert_eq!(kept.item_id, wrong.id);
    assert_eq!(kept.external_id("isbn"), None);
    assert_eq!(kept.pages, Some(300));
    let row = env.app.library_row(ben, wrong.id).await.unwrap();
    assert_eq!(row.entry.edition, Some(typed.id));
}
