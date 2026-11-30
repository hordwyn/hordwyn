//! Editions of a book (issue #20): the edition line of an item, the picker's list and what
//! a reader picks.

use serde::{Deserialize, Serialize};
#[cfg(feature = "openapi")]
use utoipa::ToSchema;

use crate::{ExternalIdDto, LibraryEntryDto};

/// One edition of a book: a stored one (`id`), or one a source lists (`source_id`), or both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct EditionDto {
    /// The stored edition's id; absent for one only a source lists so far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The edition's id at its source (`openlibrary` `OL...M`): send it back to pick it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<ExternalIdDto>,
    /// The edition's own title (a translation may differ from the work).
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub subtitle: Option<String>,
    /// Free text ("Collector's Edition").
    #[serde(default)]
    pub edition_name: Option<String>,
    /// `hardcover`, `paperback`, `ebook`, `audio`, `other` or `unknown`.
    pub format: String,
    #[serde(default)]
    pub publishers: Vec<String>,
    /// The publication date as the source wrote it.
    #[serde(default)]
    pub published: Option<String>,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub pages: Option<u32>,
    /// Where `pages` came from: `pagination` (the last numbered page), `number_of_pages`, or
    /// `user` (a person set it).
    #[serde(default)]
    pub pages_from: Option<String>,
    /// ISO 639-2 code (`eng`).
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub isbn13: Option<String>,
    #[serde(default)]
    pub cover_url: Option<String>,
}

/// The editions of a work a reader can pick (`GET /items/{id}/editions`): readable
/// editions only (an audiobook is its own kind), newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct EditionListDto {
    pub editions: Vec<EditionDto>,
    /// The source that listed them (`openlibrary`); absent when none of this instance does.
    #[serde(default)]
    pub source: Option<String>,
    /// The source could not be asked (the stored editions are listed all the same).
    #[serde(default)]
    pub error: Option<String>,
}

/// An edition a person enters ("Enter by hand").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct ManualEditionDto {
    /// `hardcover`, `paperback`, `ebook` or `other`.
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub publisher: Option<String>,
    #[serde(default)]
    pub year: Option<i32>,
    /// 1 to 100000.
    #[serde(default)]
    pub pages: Option<u32>,
    /// ISBN-10 or ISBN-13, hyphens allowed; checked by its check digit.
    #[serde(default)]
    pub isbn: Option<String>,
}

/// `PUT /library/{item}/edition`: at most one of `edition`, `source_id` and `manual`; none
/// of them is "No specific edition".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct SetEditionDto {
    /// A stored edition (`EditionDto::id`).
    #[serde(default)]
    pub edition: Option<String>,
    /// An edition from the list (`EditionDto::source_id`).
    #[serde(default)]
    pub source_id: Option<ExternalIdDto>,
    #[serde(default)]
    pub manual: Option<ManualEditionDto>,
    /// Go on from this page in the new edition ("Continue on page N"); it is logged in that
    /// edition and counts no pages read.
    #[serde(default)]
    pub continue_page: Option<u32>,
}

/// The entry with its edition after a change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(ToSchema))]
pub struct EntryEditionDto {
    pub entry: LibraryEntryDto,
    #[serde(default)]
    pub edition: Option<EditionDto>,
}
