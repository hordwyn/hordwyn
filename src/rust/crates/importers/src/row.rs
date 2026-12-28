//! One imported library entry, the common shape every format parses into. It is also the
//! item record of our own export format (`generic`), versioned and published as JSON Schema.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Current version of the generic format: the one the export writes and the newest one the
/// import reads (version 1 files read as before; #40, DEC-973).
pub const GENERIC_VERSION: u32 = 2;
/// `format` value of the generic format's header line.
pub const GENERIC_FORMAT: &str = "library-export";

/// First line of a generic JSON Lines file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Header {
    /// Always `library-export`.
    pub format: String,
    /// Format version: 1, or 2 since 1.2.0 (the complete personal archive).
    pub version: u32,
}

/// A progress event of an entry (watched, read, played...).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HistoryEntry {
    /// RFC 3339 timestamp or `YYYY-MM-DD`.
    pub date: String,
    /// Progress in the tagged form of the API, e.g. `{"type": "finished"}`; default finished.
    #[serde(default)]
    #[schemars(with = "Option<serde_json::Value>")]
    pub progress: Option<serde_json::Value>,
    /// Stable id of the event in the source (optional): re-importing a newer file of the
    /// same source keys the event by it instead of its position in the row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
}

/// One library entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportRow {
    /// Stable id of the row in the source; re-importing the same source id updates instead
    /// of duplicating.
    pub source_id: String,
    /// Media kind id (`movie`, `book`, ...).
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub year: Option<i32>,
    /// Provider ids, e.g. `{"tmdb": "550", "imdb": "tt0137523"}`; used to match the catalog.
    #[serde(default)]
    pub external_ids: std::collections::BTreeMap<String, String>,
    /// Status id of the kind (`planned`, `in_progress`, `completed`, ...).
    #[serde(default)]
    pub status: Option<String>,
    /// 0..=100.
    #[serde(default)]
    pub rating: Option<u8>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
    /// Names of the user's lists the entry belongs to (optional, added in version 1
    /// without a version bump: older files have none); missing lists are created.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lists: Vec<String>,
    /// Address of the picture a person typed for an item entered by hand (optional, added
    /// in version 1 without a version bump): `https` only. The export writes it for such an
    /// address only, never a source's. The import takes it for a new item without external
    /// ids when the importing person may set one (everybody on a home instance, admins on a
    /// hosted one); otherwise, or when the address is not valid, the row is imported without
    /// it and a row warning says why. Browsers load the picture, the server never fetches it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    /// The edition of a book the entry names (optional, added in version 1 without a version
    /// bump, issue #20; a 1.0 build refuses a row that has one). The import finds it by its
    /// ids (`openlibrary`, `isbn13`) or creates it from the other fields, and sets it on the
    /// entry; paged history entries naming its `id` are read in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<RowEdition>,
    /// Earlier times that were never logged (optional, 0 to 999, issue #14; added in version 1
    /// without a version bump, a 1.0 build refuses a row that has it): added to the shown
    /// count, never to stats, goals or the history.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[schemars(range(max = 999))]
    pub earlier_passes: u32,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// The edition of a book on an export row (issue #20).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RowEdition {
    /// The edition's id on the exporting instance: the `edition` of the row's paged history
    /// entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Open Library edition id (`OL...M`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub openlibrary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isbn13: Option<String>,
    /// `hardcover`, `paperback`, `ebook`, `other` or `unknown`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
    /// The edition's own title, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// Why a row was not imported (per-row report).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowError {
    /// 1-based line or record number in the source file.
    pub line: u64,
    pub source_id: Option<String>,
    pub message: String,
}

/// JSON Schema of an [`ImportRow`] (published in the docs).
#[must_use]
pub fn row_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(ImportRow)).unwrap_or_default()
}
