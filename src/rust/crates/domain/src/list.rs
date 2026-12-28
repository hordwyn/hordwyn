//! User lists and visibility (D-9 sharing).

use serde::{Deserialize, Serialize};

use crate::DomainError;
use crate::Timestamp;
use crate::ids::{ItemId, ListId, UserId};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Visibility {
    Private,
    /// Visible to every user of this instance.
    Instance,
    /// Visible to anyone who has the link token.
    Link {
        token: String,
    },
}

/// What the share dialog offers (design.md 5.10): the visibility without the link token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisibilityChoice {
    Private,
    Instance,
    Link,
}

impl VisibilityChoice {
    /// `private`, `instance` or `link`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Instance => "instance",
            Self::Link => "link",
        }
    }

    /// # Errors
    /// Anything but `private`, `instance` or `link`.
    pub fn parse(s: &str) -> Result<Self, DomainError> {
        match s {
            "private" => Ok(Self::Private),
            "instance" => Ok(Self::Instance),
            "link" => Ok(Self::Link),
            _ => Err(DomainError::invalid(
                "visibility",
                "visibility must be private, instance or link",
            )),
        }
    }
}

impl Visibility {
    #[must_use]
    pub const fn choice(&self) -> VisibilityChoice {
        match self {
            Self::Private => VisibilityChoice::Private,
            Self::Instance => VisibilityChoice::Instance,
            Self::Link { .. } => VisibilityChoice::Link,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListItem {
    pub item_id: ItemId,
    pub note: Option<String>,
    pub added_at: Timestamp,
    /// An optional part (T2, DEC-951): shown lighter and left unticked when the list is
    /// added to a library.
    #[serde(default)]
    pub optional: bool,
}

/// Where a list came from (T3, T4). `None` on a list: made here by hand.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ListOrigin {
    /// A saved copy of another list; `token` when it was opened by its link.
    List {
        id: ListId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
    },
    /// A film series of TMDB (`belongs_to_collection`).
    TmdbCollection { id: String },
    /// An imported `list-export` file.
    File,
}

/// A row of an imported list file that matched no item: kept with its title until the
/// person finds the item or removes the row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnresolvedItem {
    pub kind: String,
    pub title: String,
    pub year: Option<i32>,
    /// Source ids as the file gave them (`tmdb:120`).
    pub ids: Vec<String>,
    pub note: Option<String>,
    pub optional: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    pub id: ListId,
    pub owner: UserId,
    pub name: String,
    pub description: Option<String>,
    pub visibility: Visibility,
    /// Ordered; position is the index.
    pub items: Vec<ListItem>,
    /// A watch, reading or play order (T1): numbers and each viewer's progress.
    #[serde(default)]
    pub numbered: bool,
    #[serde(default)]
    pub origin: Option<ListOrigin>,
    /// Rows of an imported file still to be matched, in file order.
    #[serde(default)]
    pub unresolved: Vec<UnresolvedItem>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

pub const MAX_LIST_NAME_CHARS: usize = 200;

/// # Errors
/// If the name is blank or too long.
pub fn validate_list_name(name: &str) -> Result<(), DomainError> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > MAX_LIST_NAME_CHARS {
        return Err(DomainError::invalid(
            "name",
            "list name must be 1..=200 characters",
        ));
    }
    Ok(())
}

impl List {
    /// Add an item at the end (no-op if already present). Returns whether it was added.
    pub fn add(&mut self, item: ListItem) -> bool {
        if self.items.iter().any(|i| i.item_id == item.item_id) {
            return false;
        }
        self.items.push(item);
        true
    }

    /// Remove an item. Returns whether it was present.
    pub fn remove(&mut self, item_id: ItemId) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.item_id != item_id);
        before != self.items.len()
    }

    /// Move an item to `to` (clamped to the end).
    ///
    /// # Errors
    /// If the item is not in the list.
    pub fn move_item(&mut self, item_id: ItemId, to: usize) -> Result<(), DomainError> {
        let from = self
            .items
            .iter()
            .position(|i| i.item_id == item_id)
            .ok_or_else(|| DomainError::invalid("item_id", "item is not in the list"))?;
        let it = self.items.remove(from);
        let to = to.min(self.items.len());
        self.items.insert(to, it);
        Ok(())
    }
}

/// A viewer's way through a numbered list (T1): "You: 3 of 7 done, next: ...". Optional
/// items are not counted and never next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListProgress {
    pub done: u32,
    pub total: u32,
    /// The first counted item not done yet.
    pub next: Option<ItemId>,
}

impl List {
    /// The viewer's progress, given the items they have done.
    #[must_use]
    pub fn progress(&self, done: &std::collections::HashSet<ItemId>) -> ListProgress {
        let counted = self.items.iter().filter(|i| !i.optional);
        let mut p = ListProgress {
            done: 0,
            total: 0,
            next: None,
        };
        for i in counted {
            p.total += 1;
            if done.contains(&i.item_id) {
                p.done += 1;
            } else if p.next.is_none() {
                p.next = Some(i.item_id);
            }
        }
        p
    }

    /// Mark an item optional or not. Returns whether it changed.
    ///
    /// # Errors
    /// If the item is not in the list.
    pub fn set_optional(&mut self, item_id: ItemId, optional: bool) -> Result<bool, DomainError> {
        let it = self
            .items
            .iter_mut()
            .find(|i| i.item_id == item_id)
            .ok_or_else(|| DomainError::invalid("item_id", "item is not in the list"))?;
        let changed = it.optional != optional;
        it.optional = optional;
        Ok(changed)
    }

    /// How this copy differs from `original` (review H-1: compared when read, no log):
    /// the original's items the copy lacks, in the original's order, and the copy's items
    /// the original no longer has, in the copy's order.
    #[must_use]
    pub fn diff_from(&self, original: &Self) -> ListDiff {
        let mine: std::collections::HashSet<ItemId> =
            self.items.iter().map(|i| i.item_id).collect();
        let theirs: std::collections::HashSet<ItemId> =
            original.items.iter().map(|i| i.item_id).collect();
        ListDiff {
            added: original
                .items
                .iter()
                .filter(|i| !mine.contains(&i.item_id))
                .map(|i| i.item_id)
                .collect(),
            removed: self
                .items
                .iter()
                .filter(|i| !theirs.contains(&i.item_id))
                .map(|i| i.item_id)
                .collect(),
        }
    }

    /// Take the ticked differences from `original`: each item of `add` the original has is
    /// put after the nearest item before it in the original that this list has (first when
    /// none), with the original's note and optional mark; each item of `remove` goes.
    /// Returns how many items were added and removed.
    pub fn take_from(
        &mut self,
        original: &Self,
        add: &[ItemId],
        remove: &[ItemId],
        now: Timestamp,
    ) -> (u32, u32) {
        let mut removed = 0;
        for id in remove {
            if self.remove(*id) {
                removed += 1;
            }
        }
        let mut added = 0;
        for (at, it) in original.items.iter().enumerate() {
            if !add.contains(&it.item_id) || self.items.iter().any(|i| i.item_id == it.item_id) {
                continue;
            }
            let before = original.items[..at]
                .iter()
                .rev()
                .find_map(|b| self.items.iter().position(|i| i.item_id == b.item_id));
            let to = before.map_or(0, |p| p + 1);
            self.items.insert(
                to,
                ListItem {
                    item_id: it.item_id,
                    note: it.note.clone(),
                    added_at: now,
                    optional: it.optional,
                },
            );
            added += 1;
        }
        (added, removed)
    }
}

/// [`List::diff_from`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListDiff {
    pub added: Vec<ItemId>,
    pub removed: Vec<ItemId>,
}

impl ListDiff {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
}

/// The `format` value of a list file.
pub const LIST_FILE_FORMAT: &str = "list-export";
/// The version of the list file this build writes and reads.
pub const LIST_FILE_VERSION: u32 = 1;
/// Most items a list file may hold.
pub const MAX_LIST_FILE_ITEMS: usize = 1000;

/// A list as a file (`list-export` version 1, T4): source ids and titles, no source data
/// beyond them, so it can travel between instances. Unknown keys are ignored (review X-3 b:
/// later versions and the hub may add some).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListFile {
    pub format: String,
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub numbered: bool,
    #[serde(default)]
    pub items: Vec<ListFileItem>,
}

/// One item of a [`ListFile`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListFileItem {
    /// `namespace:value`: `tmdb:120`, `openlibrary:OL27448W`, `isbn:9780261103573`.
    #[serde(default)]
    pub ids: Vec<String>,
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default)]
    pub optional: bool,
}

impl ListFile {
    /// Check what a file says about itself before its items are read.
    ///
    /// # Errors
    /// Not a list file, written by a newer version, without a name or with too many items.
    pub fn check(&self) -> Result<(), DomainError> {
        if self.format != LIST_FILE_FORMAT {
            return Err(DomainError::invalid(
                "format",
                "this is not a list file (format list-export)",
            ));
        }
        if self.version > LIST_FILE_VERSION {
            return Err(DomainError::invalid(
                "version",
                format!(
                    "this list file was written by a newer version (file version {}); upgrade first",
                    self.version
                ),
            ));
        }
        validate_list_name(&self.name)?;
        if self.items.len() > MAX_LIST_FILE_ITEMS {
            return Err(DomainError::invalid(
                "items",
                format!("a list file holds at most {MAX_LIST_FILE_ITEMS} items"),
            ));
        }
        if self.items.iter().any(|i| i.title.trim().is_empty()) {
            return Err(DomainError::invalid("items", "every item needs a title"));
        }
        Ok(())
    }
}

/// `namespace:value` of a list file id; `None` without a colon or with an empty part.
#[must_use]
pub fn parse_file_id(id: &str) -> Option<crate::catalog::ExternalId> {
    let (ns, value) = id.split_once(':')?;
    let (ns, value) = (ns.trim(), value.trim());
    (!ns.is_empty() && !value.is_empty())
        .then(|| crate::catalog::ExternalId::new(ns.to_ascii_lowercase(), value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> ItemId {
        ItemId(uuid::Uuid::from_u128(n))
    }

    fn list(items: &[(u128, bool)]) -> List {
        List {
            id: ListId(uuid::Uuid::from_u128(99)),
            owner: UserId(uuid::Uuid::from_u128(98)),
            name: "L".into(),
            description: None,
            visibility: Visibility::Private,
            items: items
                .iter()
                .map(|(n, optional)| ListItem {
                    item_id: id(*n),
                    note: None,
                    added_at: Timestamp::UNIX_EPOCH,
                    optional: *optional,
                })
                .collect(),
            numbered: true,
            origin: None,
            unresolved: Vec::new(),
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn progress_counts_the_core_items_and_names_the_next() {
        let l = list(&[(1, false), (2, true), (3, false), (4, false)]);
        let done = [id(1), id(2)].into_iter().collect();
        let p = l.progress(&done);
        assert_eq!((p.done, p.total, p.next), (1, 3, Some(id(3))));
        let all = [id(1), id(3), id(4)].into_iter().collect();
        assert_eq!(l.progress(&all).next, None);
    }

    #[test]
    fn a_copy_takes_added_items_in_the_original_order_and_drops_removed_ones() {
        let original = list(&[(1, false), (2, false), (3, true), (4, false)]);
        let mut copy = list(&[(1, false), (4, false), (9, false)]);
        let d = copy.diff_from(&original);
        assert_eq!(d.added, vec![id(2), id(3)]);
        assert_eq!(d.removed, vec![id(9)]);
        let (added, removed) =
            copy.take_from(&original, &d.added, &d.removed, Timestamp::UNIX_EPOCH);
        assert_eq!((added, removed), (2, 1));
        let order: Vec<ItemId> = copy.items.iter().map(|i| i.item_id).collect();
        assert_eq!(order, vec![id(1), id(2), id(3), id(4)]);
        assert!(copy.items[2].optional, "the optional mark comes along");
        assert!(copy.diff_from(&original).is_empty());
    }

    #[test]
    fn an_item_without_a_kept_neighbour_goes_first() {
        let original = list(&[(1, false), (2, false)]);
        let mut copy = list(&[(2, false)]);
        copy.take_from(&original, &[id(1)], &[], Timestamp::UNIX_EPOCH);
        assert_eq!(copy.items[0].item_id, id(1));
    }

    #[test]
    fn list_files_ignore_unknown_keys_and_refuse_newer_versions() {
        let f: ListFile = serde_json::from_str(
            r#"{"format":"list-export","version":1,"name":"LOTR","numbered":true,
                "licence":"CC0-1.0","items":[{"ids":["tmdb:120"],"kind":"movie",
                "title":"The Fellowship of the Ring","year":2001,"extra":1}]}"#,
        )
        .unwrap();
        assert!(f.check().is_ok());
        assert_eq!(f.items[0].ids, vec!["tmdb:120".to_string()]);
        let newer = ListFile {
            version: 2,
            ..f.clone()
        };
        assert!(
            newer
                .check()
                .unwrap_err()
                .to_string()
                .contains("newer version")
        );
        let other = ListFile {
            format: "score-sheet".into(),
            ..f
        };
        assert!(other.check().is_err());
        assert_eq!(
            parse_file_id("TMDB:120"),
            Some(crate::catalog::ExternalId::new("tmdb", "120"))
        );
        assert_eq!(parse_file_id("tmdb:"), None);
    }
}
