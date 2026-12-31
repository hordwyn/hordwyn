//! The complete personal archive of `library-export` version 2 (#40, R2): besides the entry
//! rows, one JSON line per person, goal, list and session, each with a `record` key, and
//! two more keys on an entry row (`tags`, `review`).
//!
//! The version rule (design review round 3 X-3, DEC-973): a file names the version that
//! wrote it; a reader refuses a newer version as a whole ("written by a newer version,
//! upgrade first"). Keys are only ever added inside a version, and from version 2 on a
//! reader ignores keys and record types it does not know, so a newer build may add some
//! without a new version. Version 1 files are read as before (unknown keys are row errors).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The extra keys of an entry row in version 2.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryExtras {
    /// The entry's tags, as written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The person's review of the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<ArchiveReview>,
}

impl EntryExtras {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty() && self.review.is_none()
    }
}

/// A review on an entry row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveReview {
    pub body: String,
    #[serde(default)]
    pub contains_spoilers: bool,
    /// `private` or `instance`; a review shared by link comes back private (a link belongs
    /// to the instance that made it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<String>,
}

/// An entry of the person's People, by name (private to the person who exported it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivePerson {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

/// A yearly goal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveGoal {
    pub year: i32,
    /// `watch`, `read`, `listen`, `play`, `other`; none: every group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// `completions`, `finished`, `episodes`, `pages`, `plays` or `minutes`.
    pub metric: String,
    pub target: u32,
}

/// One item of a list: the fields of a `list-export` item, plus the `source_id` of its
/// entry row when the item is in the library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveListItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    #[serde(flatten)]
    pub item: domain::list::ListFileItem,
}

/// A list of the person, in its order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveList {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub numbered: bool,
    #[serde(default)]
    pub items: Vec<ArchiveListItem>,
}

/// Who took part in a session: a People entry by name, or the person themself.
#[allow(
    clippy::struct_excessive_bools,
    reason = "the flags of a participant, as `domain::session::Participant`"
)]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ArchivePlayer {
    /// The People entry's name; none for the person themself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The person who exported the file.
    #[serde(default, rename = "self", skip_serializing_if = "is_false")]
    pub me: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub winner: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faction: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub starting_player: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub first_play: bool,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_false(b: &bool) -> bool {
    !*b
}

/// A session: a play, or a view "watched with" people.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveSession {
    /// The session's id on the exporting instance: the import keys the session by it, so a
    /// second import of the file adds nothing.
    pub id: String,
    /// The `source_id` of the entry row of its item.
    pub entry: String,
    /// RFC 3339.
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_minutes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub players: Vec<ArchivePlayer>,
    /// `won`, `lost` or `none` for a cooperative game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coop: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub incomplete: bool,
    /// The step of a view "watched with" people, in the tagged form of the history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<serde_json::Value>,
    /// The `event_id` of the history entry of that view on the entry row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// The score sheet of a play (#28, DEC-982): an [`ArchiveSessionSheet`] as JSON; read
    /// leniently (a sheet this build cannot read leaves the session without it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<serde_json::Value>,
}

/// The score sheet of a session (#28): the sheet (an [`ArchiveSheet`] of the file), its
/// version, the values typed and the result stored when it was scored; players are keyed by
/// their position in the session's `players` (`"0"`, `"1"`, ...).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveSessionSheet {
    pub sheet: String,
    pub version: u32,
    pub inputs: serde_json::Value,
    pub scored: serde_json::Value,
}

/// One version of a score sheet: its definition in the `score-sheet` format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveSheetVersion {
    pub version: u32,
    pub definition: serde_json::Value,
}

/// A score sheet the sessions of the archive used (#28): its id on the exporting instance,
/// the entry row of its game, and the versions used. Sheets are public domain (CC0).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveSheet {
    pub id: String,
    pub entry: String,
    pub versions: Vec<ArchiveSheetVersion>,
}

/// One record line of version 2.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
pub enum Record {
    Person(ArchivePerson),
    Goal(ArchiveGoal),
    List(ArchiveList),
    Session(ArchiveSession),
    ScoreSheet(ArchiveSheet),
}

/// What a version 2 file holds besides its entry rows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Archive {
    /// Tags and review per entry row, by `source_id`.
    pub entries: BTreeMap<String, EntryExtras>,
    pub people: Vec<ArchivePerson>,
    pub goals: Vec<ArchiveGoal>,
    pub lists: Vec<ArchiveList>,
    pub sessions: Vec<ArchiveSession>,
    pub sheets: Vec<ArchiveSheet>,
}

impl Archive {
    /// Every People name the file uses (people and players), first spelling of each key,
    /// in file order.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        let players = self
            .sessions
            .iter()
            .flat_map(|s| s.players.iter())
            .filter(|p| !p.me)
            .filter_map(|p| p.name.as_deref());
        for n in self.people.iter().map(|p| p.name.as_str()).chain(players) {
            let n = n.trim();
            if !n.is_empty() && seen.insert(name_key(n)) {
                out.push(n.to_string());
            }
        }
        out
    }
}

/// How a name finds a People entry (DEC-973): trimmed, inner spaces collapsed, lower case.
#[must_use]
pub fn name_key(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The keys of an entry row, its history entries and its edition this version knows; a
/// version 2 reader drops the others before it reads a row.
pub const ROW_KEYS: &[&str] = &[
    "source_id",
    "kind",
    "title",
    "year",
    "external_ids",
    "status",
    "rating",
    "notes",
    "history",
    "lists",
    "cover_url",
    "edition",
    "earlier_passes",
];
pub const HISTORY_KEYS: &[&str] = &["date", "progress", "event_id"];
pub const EDITION_KEYS: &[&str] = &[
    "id",
    "openlibrary",
    "isbn13",
    "format",
    "publisher",
    "year",
    "pages",
    "title",
];

/// Split a version 2 entry row: its extras (`tags`, `review`) are taken out, keys this
/// version does not know are dropped, and what is left reads as a version 1 row.
#[must_use]
pub fn split_row(mut v: serde_json::Value) -> (serde_json::Value, EntryExtras) {
    let mut extras = EntryExtras::default();
    if let Some(o) = v.as_object_mut() {
        if let Some(t) = o.remove("tags") {
            extras.tags = serde_json::from_value(t).unwrap_or_default();
        }
        if let Some(r) = o.remove("review") {
            extras.review = serde_json::from_value(r).ok();
        }
        o.retain(|k, _| ROW_KEYS.contains(&k.as_str()));
        if let Some(serde_json::Value::Array(h)) = o.get_mut("history") {
            for e in h.iter_mut().filter_map(serde_json::Value::as_object_mut) {
                e.retain(|k, _| HISTORY_KEYS.contains(&k.as_str()));
            }
        }
        if let Some(serde_json::Value::Object(e)) = o.get_mut("edition") {
            e.retain(|k, _| EDITION_KEYS.contains(&k.as_str()));
        }
    }
    (v, extras)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The key lists follow the published row schema.
    #[test]
    fn the_known_keys_are_the_schema_properties() {
        let schema = crate::row::row_schema();
        let keys = |v: &serde_json::Value| -> Vec<String> {
            let mut k: Vec<String> = v["properties"]
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect();
            k.sort();
            k
        };
        let sorted = |l: &[&str]| -> Vec<String> {
            let mut k: Vec<String> = l.iter().map(ToString::to_string).collect();
            k.sort();
            k
        };
        assert_eq!(keys(&schema), sorted(ROW_KEYS));
        let defs = schema
            .get("$defs")
            .or_else(|| schema.get("definitions"))
            .unwrap();
        assert_eq!(keys(&defs["HistoryEntry"]), sorted(HISTORY_KEYS));
        assert_eq!(keys(&defs["RowEdition"]), sorted(EDITION_KEYS));
    }

    #[test]
    fn names_are_matched_by_a_key_without_case_and_extra_spaces() {
        assert_eq!(name_key("  Anna   Lena "), "anna lena");
        assert_eq!(name_key("ANNA lena"), name_key("anna Lena"));
        let a = Archive {
            people: vec![ArchivePerson {
                name: "Anna".into(),
                notes: None,
            }],
            sessions: vec![ArchiveSession {
                id: "s".into(),
                entry: "e".into(),
                started_at: "2026-01-01T00:00:00Z".into(),
                duration_minutes: None,
                location: None,
                notes: None,
                players: vec![
                    ArchivePlayer {
                        me: true,
                        ..ArchivePlayer::default()
                    },
                    ArchivePlayer {
                        name: Some("anna".into()),
                        ..ArchivePlayer::default()
                    },
                    ArchivePlayer {
                        name: Some("Ben".into()),
                        ..ArchivePlayer::default()
                    },
                ],
                coop: None,
                incomplete: false,
                progress: None,
                event: None,
                sheet: None,
            }],
            ..Archive::default()
        };
        assert_eq!(a.names(), vec!["Anna".to_string(), "Ben".into()]);
    }

    #[test]
    fn a_version_2_row_drops_unknown_keys_and_keeps_its_extras() {
        let v = serde_json::json!({
            "source_id": "1", "kind": "movie", "title": "Heat", "later": 1,
            "tags": ["cosy"], "review": {"body": "Good", "mood": "x"},
            "history": [{"date": "2024-01-01", "where": "home"}],
            "edition": {"isbn13": "9780000000000", "binding": "x"}
        });
        let (row, extras) = split_row(v);
        let row: crate::ImportRow = serde_json::from_value(row).unwrap();
        assert_eq!(row.title, "Heat");
        assert_eq!(row.history.len(), 1);
        assert_eq!(extras.tags, vec!["cosy".to_string()]);
        assert_eq!(extras.review.unwrap().body, "Good");
    }
}
