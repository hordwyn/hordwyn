//! Numbered lists, optional items, saved copies and list files (#29, DEC-951 T1..T4).

use std::collections::HashSet;

use domain::catalog::CatalogItem;
use domain::ids::{ItemId, ListId};
use domain::kind::{KindId, Status};
use domain::list::{
    LIST_FILE_FORMAT, LIST_FILE_VERSION, List, ListDiff, ListFile, ListFileItem, ListItem,
    ListOrigin, ListProgress, UnresolvedItem, Visibility, parse_file_id, validate_list_name,
};
use domain::user::Actor;

use crate::error::OptionExt;
use crate::{App, AppError, AppResult};

/// A list to create in one go (a copy, a film series, an imported file).
#[derive(Debug, Clone)]
pub struct NewList {
    pub name: String,
    pub description: Option<String>,
    pub numbered: bool,
    pub origin: Option<ListOrigin>,
    /// `(item, note, optional)` in order; an item given twice is kept once.
    pub items: Vec<(ItemId, Option<String>, bool)>,
    pub unresolved: Vec<UnresolvedItem>,
}

/// How a saved copy stands against its original (review H-1): read when the copy is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginCompare {
    pub original: ListId,
    pub original_name: String,
    pub diff: ListDiff,
}

/// "Next in order" (T7): the next part of a numbered list the person started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextInOrder {
    pub list_id: ListId,
    pub list_name: String,
    pub item: ItemId,
}

impl App {
    /// Create a list with its items at once, owned by the actor (private).
    ///
    /// # Errors
    /// An invalid name or an unknown item.
    pub async fn create_list_with(&self, actor: Actor, new: NewList) -> AppResult<List> {
        validate_list_name(&new.name)?;
        let now = self.now();
        let mut list = List {
            id: ListId(self.uuid()),
            owner: actor.user_id,
            name: new.name.trim().to_string(),
            description: new.description.filter(|d| !d.trim().is_empty()),
            visibility: Visibility::Private,
            items: Vec::new(),
            numbered: new.numbered,
            origin: new.origin,
            unresolved: new.unresolved,
            created_at: now,
            updated_at: now,
        };
        let ids: Vec<ItemId> = new.items.iter().map(|(id, _, _)| *id).collect();
        let known: HashSet<ItemId> = self
            .repos
            .catalog
            .get_many(&ids)
            .await?
            .into_iter()
            .map(|i| i.id)
            .collect();
        for (item_id, note, optional) in new.items {
            if !known.contains(&item_id) {
                return Err(AppError::NotFound("item"));
            }
            list.add(ListItem {
                item_id,
                note,
                added_at: now,
                optional,
            });
        }
        self.save_list(list).await
    }

    /// Mark a list numbered (a watch, reading or play order) or plain.
    ///
    /// # Errors
    /// Unknown list or not the owner.
    pub async fn set_list_numbered(
        &self,
        actor: Actor,
        id: ListId,
        numbered: bool,
    ) -> AppResult<List> {
        let mut list = self.owned_list(actor, id).await?;
        if list.numbered == numbered {
            return Ok(list);
        }
        list.numbered = numbered;
        self.save_list(list).await
    }

    /// Mark an item of a list optional or not (T2).
    ///
    /// # Errors
    /// Unknown list, not the owner, or the item is not on the list.
    pub async fn set_list_item_optional(
        &self,
        actor: Actor,
        id: ListId,
        item: ItemId,
        optional: bool,
    ) -> AppResult<List> {
        let mut list = self.owned_list(actor, id).await?;
        if list.set_optional(item, optional)? {
            self.save_list(list).await
        } else {
            Ok(list)
        }
    }

    /// The items of `items` the actor has done: their library entry is Completed.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn done_items(&self, actor: Actor, items: &[ItemId]) -> AppResult<HashSet<ItemId>> {
        Ok(self
            .repos
            .library
            .entries_for(actor.user_id, items)
            .await?
            .into_iter()
            .filter(|e| e.status.value.as_str() == Status::COMPLETED)
            .map(|e| e.item_id)
            .collect())
    }

    /// The actor's progress through a list (T1): "You: 3 of 7 done, next: ...".
    ///
    /// # Errors
    /// Storage errors.
    pub async fn list_progress(&self, actor: Actor, list: &List) -> AppResult<ListProgress> {
        let ids: Vec<ItemId> = list.items.iter().map(|i| i.item_id).collect();
        Ok(list.progress(&self.done_items(actor, &ids).await?))
    }

    /// "Save to my lists" (T3): a private copy owned by the actor that remembers where it
    /// came from. The copy has the name, description, numbering, items, notes and optional
    /// marks of the original as it is now.
    ///
    /// # Errors
    /// Unknown list or not visible to the actor.
    pub async fn copy_list(&self, actor: Actor, id: ListId) -> AppResult<List> {
        let original = self.list(actor, id).await?;
        self.copy_of(actor, &original, None).await
    }

    /// [`App::copy_list`] of a list opened by its link (signed in); the copy keeps the
    /// token, so it can still be compared while the link stands.
    ///
    /// # Errors
    /// Unknown or revoked token.
    pub async fn copy_shared_list(&self, actor: Actor, token: &str) -> AppResult<List> {
        let original = self.list_by_token(token).await?;
        self.copy_of(actor, &original, Some(token.to_string()))
            .await
    }

    async fn copy_of(
        &self,
        actor: Actor,
        original: &List,
        token: Option<String>,
    ) -> AppResult<List> {
        self.create_list_with(
            actor,
            NewList {
                name: original.name.clone(),
                description: original.description.clone(),
                numbered: original.numbered,
                origin: Some(ListOrigin::List {
                    id: original.id,
                    token,
                }),
                items: original
                    .items
                    .iter()
                    .map(|i| (i.item_id, i.note.clone(), i.optional))
                    .collect(),
                unresolved: Vec::new(),
            },
        )
        .await
    }

    /// The original of a saved copy, when its owner may still read it (their own list, one
    /// visible on the instance, or by the link the copy was made from).
    async fn readable_original(&self, actor: Actor, copy: &List) -> AppResult<Option<List>> {
        let Some(ListOrigin::List { id, token }) = &copy.origin else {
            return Ok(None);
        };
        let Some(original) = self.repos.lists.get(*id).await? else {
            return Ok(None);
        };
        let readable = original.owner == actor.user_id
            || original.visibility == Visibility::Instance
            || matches!((&original.visibility, token),
                (Visibility::Link { token: now }, Some(was)) if now == was);
        Ok(readable.then_some(original))
    }

    /// How the actor's copy stands against its original (review H-1); `None` when the list
    /// is no copy or the original cannot be read any more.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn compare_with_origin(
        &self,
        actor: Actor,
        copy: &List,
    ) -> AppResult<Option<OriginCompare>> {
        if copy.owner != actor.user_id {
            return Ok(None);
        }
        Ok(self
            .readable_original(actor, copy)
            .await?
            .map(|original| OriginCompare {
                original: original.id,
                original_name: original.name.clone(),
                diff: copy.diff_from(&original),
            }))
    }

    /// Take the ticked differences from the original into the actor's copy: `add` items the
    /// original has, `remove` items it no longer has. Returns the copy and how many were
    /// added and removed.
    ///
    /// # Errors
    /// Not the owner, no copy, or the original cannot be read.
    pub async fn take_from_origin(
        &self,
        actor: Actor,
        id: ListId,
        add: &[ItemId],
        remove: &[ItemId],
    ) -> AppResult<(List, u32, u32)> {
        let mut copy = self.owned_list(actor, id).await?;
        let original = self
            .readable_original(actor, &copy)
            .await?
            .found("original list")?;
        let diff = copy.diff_from(&original);
        // only what differs can be taken
        let add: Vec<ItemId> = add
            .iter()
            .copied()
            .filter(|a| diff.added.contains(a))
            .collect();
        let remove: Vec<ItemId> = remove
            .iter()
            .copied()
            .filter(|r| diff.removed.contains(r))
            .collect();
        let (added, removed) = copy.take_from(&original, &add, &remove, self.now());
        let copy = if added + removed > 0 {
            self.save_list(copy).await?
        } else {
            copy
        };
        Ok((copy, added, removed))
    }

    /// The list as a `list-export` file (T4): per item its source ids (`namespace:value`),
    /// kind, title (as stored), year, note and optional mark; rows still unresolved come
    /// along as they were read.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn list_file(&self, list: &List) -> AppResult<ListFile> {
        let ids: Vec<ItemId> = list.items.iter().map(|i| i.item_id).collect();
        let items: std::collections::HashMap<ItemId, CatalogItem> = self
            .repos
            .catalog
            .get_many(&ids)
            .await?
            .into_iter()
            .map(|i| (i.id, i))
            .collect();
        let mut out = Vec::with_capacity(list.items.len() + list.unresolved.len());
        for i in &list.items {
            let Some(item) = items.get(&i.item_id) else {
                continue;
            };
            out.push(ListFileItem {
                ids: item
                    .external_ids
                    .iter()
                    .map(|e| format!("{}:{}", e.namespace, e.value))
                    .collect(),
                kind: item.kind.to_string(),
                title: item.title.clone(),
                year: item.year,
                note: i.note.clone(),
                optional: i.optional,
            });
        }
        out.extend(list.unresolved.iter().map(|u| ListFileItem {
            ids: u.ids.clone(),
            kind: u.kind.clone(),
            title: u.title.clone(),
            year: u.year,
            note: u.note.clone(),
            optional: u.optional,
        }));
        Ok(ListFile {
            format: LIST_FILE_FORMAT.into(),
            version: LIST_FILE_VERSION,
            name: list.name.clone(),
            description: list.description.clone(),
            numbered: list.numbered,
            items: out,
        })
    }

    /// The stored item a list file row names: the first of its ids an item of its kind
    /// holds (an `isbn` id matches inside its kind only, review X-5), else the one item of its
    /// kind with its title (and year, when the row has one); none when several have them.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn item_for_file_row(&self, row: &ListFileItem) -> AppResult<Option<CatalogItem>> {
        let Ok(kind) = KindId::new(row.kind.clone()) else {
            return Ok(None);
        };
        for id in &row.ids {
            let Some(ext) = parse_file_id(id) else {
                continue;
            };
            if let Some(item) = self.repos.catalog.by_external_id(&kind, &ext).await? {
                return Ok(Some(item));
            }
        }
        let same: Vec<CatalogItem> = self
            .repos
            .catalog
            .titled(&kind, row.title.trim(), 5)
            .await?
            .into_iter()
            .filter(|i| row.year.is_none() || i.year == row.year)
            .collect();
        Ok(match same.as_slice() {
            [one] => Some(one.clone()),
            _ => None,
        })
    }

    /// "Import list" (T4): a new private list from a `list-export` file. Each row is matched
    /// to a stored item by its ids ([`App::item_for_file_row`]); the caller fetches what the
    /// sources know first. Rows that match nothing stay on the list as unresolved, with
    /// their title, to be found by hand.
    ///
    /// # Errors
    /// Not a list file, written by a newer version, or an invalid name.
    pub async fn import_list_file(&self, actor: Actor, file: &ListFile) -> AppResult<List> {
        file.check()?;
        let mut items = Vec::new();
        let mut unresolved = Vec::new();
        for row in &file.items {
            match self.item_for_file_row(row).await? {
                Some(item) => items.push((item.id, row.note.clone(), row.optional)),
                None => unresolved.push(UnresolvedItem {
                    kind: row.kind.clone(),
                    title: row.title.trim().to_string(),
                    year: row.year,
                    ids: row.ids.clone(),
                    note: row.note.clone(),
                    optional: row.optional,
                }),
            }
        }
        self.create_list_with(
            actor,
            NewList {
                name: file.name.clone(),
                description: file.description.clone(),
                numbered: file.numbered,
                origin: Some(ListOrigin::File),
                items,
                unresolved,
            },
        )
        .await
    }

    /// Remove an unresolved row of an imported list (by its index among them).
    ///
    /// # Errors
    /// Not the owner or no such row.
    pub async fn remove_unresolved(
        &self,
        actor: Actor,
        id: ListId,
        index: usize,
    ) -> AppResult<List> {
        let mut list = self.owned_list(actor, id).await?;
        if index >= list.unresolved.len() {
            return Err(AppError::NotFound("unresolved row"));
        }
        list.unresolved.remove(index);
        self.save_list(list).await
    }

    /// "Next in order" (T7): for each numbered list of the actor that they started (an item
    /// done or in progress), the next counted item they have not done, unless it is in
    /// progress already (Home shows it under Continue) or in `skip`.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn next_in_order(
        &self,
        actor: Actor,
        skip: &HashSet<ItemId>,
    ) -> AppResult<Vec<NextInOrder>> {
        let mut out = Vec::new();
        for list in self.lists(actor).await? {
            if !list.numbered {
                continue;
            }
            let ids: Vec<ItemId> = list.items.iter().map(|i| i.item_id).collect();
            let entries = self.repos.library.entries_for(actor.user_id, &ids).await?;
            let status = |id: ItemId| {
                entries
                    .iter()
                    .find(|e| e.item_id == id)
                    .map(|e| e.status.value.as_str().to_string())
            };
            let started = list.items.iter().any(|i| {
                matches!(
                    status(i.item_id).as_deref(),
                    Some(Status::COMPLETED | Status::IN_PROGRESS)
                )
            });
            if !started {
                continue;
            }
            let next = list
                .items
                .iter()
                .filter(|i| !i.optional)
                .find(|i| status(i.item_id).as_deref() != Some(Status::COMPLETED));
            let Some(next) = next else {
                continue;
            };
            let skipped = matches!(
                status(next.item_id).as_deref(),
                Some(Status::IN_PROGRESS | Status::DROPPED)
            );
            if skipped || skip.contains(&next.item_id) {
                continue;
            }
            if out.iter().any(|n: &NextInOrder| n.item == next.item_id) {
                continue;
            }
            out.push(NextInOrder {
                list_id: list.id,
                list_name: list.name.clone(),
                item: next.item_id,
            });
        }
        Ok(out)
    }

    /// The actor's list made from this TMDB collection, if any (so "Make a list" does not
    /// make a second one).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn collection_list(&self, actor: Actor, collection: &str) -> AppResult<Option<List>> {
        Ok(self.lists(actor).await?.into_iter().find(
            |l| matches!(&l.origin, Some(ListOrigin::TmdbCollection { id }) if id == collection),
        ))
    }
}
