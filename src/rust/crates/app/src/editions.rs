//! Book editions (issue #20, docs/design/book-editions.md): an edition is a shared record
//! linked to its work item; a library entry may name the one its reader holds. With an
//! edition the entry reads that edition's page total and cover (the work keeps its title and
//! year), "Change" corrects the edition's pages, and a change of edition while reading may
//! carry the position over (that step reads no pages, `domain::progress::ProgressSummary`).

use std::collections::BTreeMap;

use domain::DomainError;
use domain::catalog::{CatalogItem, ExternalId};
use domain::edition::{Edition, EditionFormat, MAX_EDITION_PAGES, isbn13, pages_from};
use domain::ids::{EditionId, ItemId};
use domain::kind::KindId;
use domain::library::LibraryEntry;
use domain::progress::Progress;
use domain::user::Actor;

use crate::catalog::USER_PROVENANCE;
use crate::error::OptionExt;
use crate::{App, AppError, AppResult};

/// The kinds whose entries take an edition. An audiobook is its own kind (Q3).
pub const EDITION_KINDS: [&str; 1] = ["book"];
/// Namespace of an ISBN-13 of an edition (the same as an item's, `isbn`).
pub const ISBN: &str = "isbn";
/// Longest free text of an edition typed by hand (publisher, date).
pub const MAX_EDITION_TEXT: usize = 200;

/// The fields of an edition, `provenance` key per field.
const FIELDS: [&str; 10] = [
    "title",
    "subtitle",
    "edition_name",
    "format",
    "publishers",
    "published",
    "year",
    "pages",
    "language",
    "cover_url",
];

/// An edition as a source describes it (from a connector's `EditionSnapshot`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewEdition {
    /// The source (connector id); every field it gives is marked as its.
    pub source: String,
    pub external_ids: Vec<ExternalId>,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub edition_name: Option<String>,
    pub format: Option<EditionFormat>,
    pub format_text: Option<String>,
    pub publishers: Vec<String>,
    pub published: Option<String>,
    pub year: Option<i32>,
    pub pages: Option<u32>,
    pub pages_from: Option<String>,
    pub language: Option<String>,
    pub cover_url: Option<String>,
}

/// An edition a person enters because no source lists it ("Enter by hand", Q12).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ManualEdition {
    pub format: Option<EditionFormat>,
    pub publisher: Option<String>,
    pub year: Option<i32>,
    pub pages: Option<u32>,
    /// ISBN-10 or ISBN-13, hyphens allowed; checked by its check digit.
    pub isbn: Option<String>,
}

/// What the entry's edition becomes ([`App::set_edition`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditionChoice {
    /// "No specific edition": the work's page total again.
    None,
    /// A stored edition.
    Stored(EditionId),
    /// An edition a source listed (stored now, or found by one of its ids).
    Source(Box<NewEdition>),
    /// Entered by hand.
    Manual(ManualEdition),
}

fn trimmed(s: Option<String>, field: &'static str) -> AppResult<Option<String>> {
    let Some(s) = s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if s.chars().count() > MAX_EDITION_TEXT || s.chars().any(char::is_control) {
        return Err(
            DomainError::invalid(field, format!("1 to {MAX_EDITION_TEXT} characters")).into(),
        );
    }
    Ok(Some(s))
}

fn check_pages(pages: u32) -> AppResult<u32> {
    if (1..=MAX_EDITION_PAGES).contains(&pages) {
        Ok(pages)
    } else {
        Err(DomainError::invalid("pages", "1 to 100000 pages").into())
    }
}

/// `item` as the reader of `edition` sees it: the edition's page total (with where it came
/// from as the provenance of `attributes.page_count`, so it is no estimate) and its cover;
/// title, year and everything else stay the work's (Q9, Q10).
#[must_use]
pub fn for_reader(mut item: CatalogItem, edition: Option<&Edition>) -> CatalogItem {
    let Some(e) = edition else {
        return item;
    };
    if let Some(pages) = e.pages
        && let Some(map) = item.attributes.as_object_mut()
    {
        map.insert("page_count".into(), pages.into());
        item.provenance.insert(
            "attributes.page_count".into(),
            e.pages_from
                .clone()
                .unwrap_or_else(|| pages_from::USER.into()),
        );
    }
    if let Some(url) = &e.cover_url {
        item.cover_url = Some(url.clone());
        item.cover_asset.clone_from(&e.cover_asset);
    }
    item
}

impl App {
    /// Does an entry of `kind` take an edition ([`EDITION_KINDS`])?
    #[must_use]
    pub fn takes_editions(&self, kind: &KindId) -> bool {
        EDITION_KINDS.contains(&kind.as_str())
    }

    /// # Errors
    /// `NotFound` for an unknown edition.
    pub async fn edition(&self, id: EditionId) -> AppResult<Edition> {
        self.repos.editions.get(id).await?.found("edition")
    }

    /// The stored edition that holds `id` at a source, if any.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn edition_at_source(&self, id: &ExternalId) -> AppResult<Option<Edition>> {
        Ok(self.repos.editions.by_external_id(id).await?)
    }

    /// The stored editions of a work (picked by somebody, entered by hand), by id.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn stored_editions(&self, item: ItemId) -> AppResult<Vec<Edition>> {
        Ok(self.repos.editions.for_item(item).await?)
    }

    /// The edition an entry names, if it names one that exists.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn entry_edition(&self, entry: Option<&LibraryEntry>) -> AppResult<Option<Edition>> {
        match entry.and_then(|e| e.edition) {
            Some(id) => Ok(self.repos.editions.get(id).await?),
            None => Ok(None),
        }
    }

    /// `item` as the actor sees it ([`for_reader`] of their entry's edition), with that
    /// edition.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn item_for_reader(
        &self,
        item: CatalogItem,
        entry: Option<&LibraryEntry>,
    ) -> AppResult<(CatalogItem, Option<Edition>)> {
        let edition = self.entry_edition(entry).await?;
        Ok((for_reader(item, edition.as_ref()), edition))
    }

    /// Store what a source says about an edition of `item`: a new record, or the one that
    /// holds one of its ids, refreshed (a field a person set, `user`, keeps its value; ids
    /// are added). An audio edition is stored like any other (the picker leaves it out).
    ///
    /// # Errors
    /// Unknown item, a kind without editions, an edition of another work (one of its ids
    /// belongs to an edition of another item that a source gave; an id only typed by hand
    /// there is taken from it instead, DEC-918), storage errors.
    pub async fn store_edition(&self, item_id: ItemId, new: NewEdition) -> AppResult<Edition> {
        let item = self.catalog_item(item_id).await?;
        if !self.takes_editions(&item.kind) {
            return Err(DomainError::invalid("edition", "this kind has no editions").into());
        }
        loop {
            let mut found = None;
            for id in &new.external_ids {
                if let Some(e) = self.repos.editions.by_external_id(id).await? {
                    found = Some(e);
                    break;
                }
            }
            let Some(stored) = found else {
                break;
            };
            if stored.item_id == item_id {
                let merged = merge_source(&stored, new);
                self.repos.editions.update(&merged).await?;
                return self.edition(merged.id).await;
            }
            // an id typed by hand (or imported without a source) on another book gives way
            // to what a source answers (R3-11, DEC-918): that edition keeps the rest
            let typed = stored.provenance.values().all(|p| p == USER_PROVENANCE);
            if !typed || new.source == USER_PROVENANCE {
                return Err(AppError::Conflict(
                    "the edition belongs to another book".into(),
                ));
            }
            for id in new
                .external_ids
                .iter()
                .filter(|id| stored.external_ids.contains(id))
            {
                self.repos.editions.release_id(stored.id, id).await?;
            }
        }
        let edition = Edition {
            id: EditionId(self.uuid()),
            item_id,
            ..merge_source(&blank(item_id), new)
        };
        match self.repos.editions.insert_new(&edition).await? {
            None => Ok(edition),
            // another insert claimed an id meanwhile: that edition is the one
            Some(owner) => self.edition(owner).await,
        }
    }

    /// An edition a person enters ("Enter by hand", Q4, Q12): format, publisher, year, pages
    /// and ISBN, every field theirs (`user`). An ISBN another edition of this work holds
    /// answers that edition.
    ///
    /// # Errors
    /// Invalid fields (an ISBN with a wrong check digit, pages outside 1..=100000, a year
    /// outside 1000..=2999), an ISBN of another work's edition, storage errors.
    pub async fn enter_edition(&self, item_id: ItemId, m: ManualEdition) -> AppResult<Edition> {
        let item = self.catalog_item(item_id).await?;
        if !self.takes_editions(&item.kind) {
            return Err(DomainError::invalid("edition", "this kind has no editions").into());
        }
        let isbn = match m.isbn.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(typed) => Some(
                isbn13(typed).ok_or_else(|| DomainError::invalid("isbn", "not a valid ISBN"))?,
            ),
            None => None,
        };
        if let Some(y) = m.year
            && !(1000..=2999).contains(&y)
        {
            return Err(DomainError::invalid("year", "1000 to 2999").into());
        }
        let pages = m.pages.map(check_pages).transpose()?;
        let publisher = trimmed(m.publisher, "publisher")?;
        let format = m.format.unwrap_or(EditionFormat::Unknown);
        if !format.readable() {
            return Err(
                DomainError::invalid("format", "an audiobook is added as an audiobook").into(),
            );
        }
        if let Some(i) = &isbn
            && let Some(e) = self
                .repos
                .editions
                .by_external_id(&ExternalId::new(ISBN, i.clone()))
                .await?
        {
            if e.item_id != item_id {
                return Err(AppError::Conflict(
                    "the ISBN belongs to another book".into(),
                ));
            }
            return Ok(e);
        }
        let mut edition = blank(item_id);
        edition.id = EditionId(self.uuid());
        edition.external_ids = isbn.map(|i| ExternalId::new(ISBN, i)).into_iter().collect();
        edition.format = format;
        edition.publishers = publisher.into_iter().collect();
        edition.year = m.year;
        edition.published = m.year.map(|y| y.to_string());
        edition.pages = pages;
        edition.pages_from = pages.map(|_| pages_from::USER.into());
        edition.provenance = FIELDS
            .iter()
            .map(|f| ((*f).to_string(), USER_PROVENANCE.to_string()))
            .collect();
        match self.repos.editions.insert_new(&edition).await? {
            None => Ok(edition),
            Some(owner) => self.edition(owner).await,
        }
    }

    /// A person corrects the page total of an edition (shared, like the work's, Q6): marked
    /// as theirs (`user`), so a refresh keeps it. Who may do it is the caller's rule.
    ///
    /// # Errors
    /// Unknown edition, a total outside 1..=100000.
    pub async fn set_edition_pages(&self, id: EditionId, pages: u32) -> AppResult<Edition> {
        let mut e = self.edition(id).await?;
        e.pages = Some(check_pages(pages)?);
        e.pages_from = Some(pages_from::USER.into());
        e.provenance.insert("pages".into(), USER_PROVENANCE.into());
        self.repos.editions.update(&e).await?;
        self.publish_item(e.item_id).await;
        Ok(e)
    }

    /// Set (or clear) the edition of the actor's entry of `item_id`, adding the item to the
    /// library if needed (Q8: one edition per entry, changeable). `continue_at`: the page to
    /// go on from in the new edition (Q7, "Continue on page N"), logged as a paged event of
    /// that edition, which reads no pages. Returns the entry and its edition.
    ///
    /// # Errors
    /// Unknown item or edition, a kind without editions, an edition of another work or an
    /// audio edition, a page outside the new edition's total, storage errors.
    pub async fn set_edition(
        &self,
        actor: Actor,
        item_id: ItemId,
        choice: EditionChoice,
        continue_at: Option<u32>,
    ) -> AppResult<(LibraryEntry, Option<Edition>)> {
        let item = self.catalog_item(item_id).await?;
        if !self.takes_editions(&item.kind) {
            return Err(DomainError::invalid("edition", "this kind has no editions").into());
        }
        let edition = match choice {
            EditionChoice::None => None,
            EditionChoice::Stored(id) => Some(self.edition(id).await?),
            EditionChoice::Source(new) => Some(self.store_edition(item_id, *new).await?),
            EditionChoice::Manual(m) => Some(self.enter_edition(item_id, m).await?),
        };
        if let Some(e) = &edition {
            if e.item_id != item_id {
                return Err(DomainError::invalid("edition", "an edition of another book").into());
            }
            if !e.format.readable() {
                return Err(DomainError::invalid(
                    "edition",
                    "an audiobook is added as an audiobook",
                )
                .into());
            }
        }
        if let Some(page) = continue_at {
            let total = edition
                .as_ref()
                .and_then(|e| e.pages)
                .unwrap_or(MAX_EDITION_PAGES);
            if !(1..=total).contains(&page) {
                return Err(DomainError::invalid("page", format!("1 to {total}")).into());
            }
        }
        let mut entry = self.add_to_library(actor, item_id, None).await?;
        let id = edition.as_ref().map(|e| e.id);
        if entry.edition != id {
            entry.edition = id;
            self.save_entry(&entry).await?;
        }
        if let Some(page) = continue_at {
            let progress = Progress::Paged {
                page: Some(page),
                chapter: None,
                volume: None,
                edition: id,
            };
            self.log_progress(actor, item_id, progress, None, None)
                .await?;
            // the log may have moved the status: the entry as it is now
            entry = self.entry(actor, item_id).await?.found("library entry")?;
        }
        Ok((entry, edition))
    }

    /// The edition a paged event of the actor's entry is logged in: the one the event names,
    /// else the entry's (a client that knows nothing of editions logs in the entry's).
    pub(crate) fn stamp_edition(entry: &LibraryEntry, progress: &mut Progress) {
        if let Progress::Paged { edition, .. } = progress
            && edition.is_none()
        {
            *edition = entry.edition;
        }
    }
}

fn blank(item_id: ItemId) -> Edition {
    Edition {
        id: EditionId(uuid::Uuid::nil()),
        item_id,
        external_ids: Vec::new(),
        title: None,
        subtitle: None,
        edition_name: None,
        format: EditionFormat::Unknown,
        format_text: None,
        publishers: Vec::new(),
        published: None,
        year: None,
        pages: None,
        pages_from: None,
        language: None,
        cover_asset: None,
        cover_url: None,
        provenance: BTreeMap::new(),
    }
}

/// `stored` with what the source says now: every field a person set (`user`) keeps its
/// value, the others take the source's (also when it gives none); ids are added.
fn merge_source(stored: &Edition, new: NewEdition) -> Edition {
    let mine = |f: &str| stored.provenance.get(f).map(String::as_str) == Some(USER_PROVENANCE);
    let pick =
        |f: &str, old: Option<String>, fresh: Option<String>| if mine(f) { old } else { fresh };
    let mut provenance = stored.provenance.clone();
    for f in FIELDS {
        if !mine(f) {
            provenance.insert(f.to_string(), new.source.clone());
        }
    }
    let mut external_ids = stored.external_ids.clone();
    for id in new.external_ids {
        if !external_ids.contains(&id) {
            external_ids.push(id);
        }
    }
    let (pages, from) = if mine("pages") {
        (stored.pages, stored.pages_from.clone())
    } else {
        (new.pages, new.pages_from)
    };
    Edition {
        id: stored.id,
        item_id: stored.item_id,
        external_ids,
        title: pick("title", stored.title.clone(), new.title),
        subtitle: pick("subtitle", stored.subtitle.clone(), new.subtitle),
        edition_name: pick(
            "edition_name",
            stored.edition_name.clone(),
            new.edition_name,
        ),
        format: if mine("format") {
            stored.format
        } else {
            new.format.unwrap_or(EditionFormat::Unknown)
        },
        format_text: if mine("format") {
            stored.format_text.clone()
        } else {
            new.format_text
        },
        publishers: if mine("publishers") {
            stored.publishers.clone()
        } else {
            new.publishers
        },
        published: pick("published", stored.published.clone(), new.published),
        year: if mine("year") { stored.year } else { new.year },
        pages,
        pages_from: from,
        language: pick("language", stored.language.clone(), new.language),
        cover_asset: if mine("cover_url") {
            stored.cover_asset.clone()
        } else {
            None
        },
        cover_url: pick("cover_url", stored.cover_url.clone(), new.cover_url),
        provenance,
    }
}
