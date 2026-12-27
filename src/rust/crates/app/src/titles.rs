//! Titles per reader (L5, review X-2, DEC-953), the instance language (#17, DEC-955) and a
//! person's own "also known as" titles (#12 option C, DEC-956).
//!
//! The rule for every place a title shows: the page is drawn for its viewer, so the title is
//! the viewer's. A show or movie reads in the viewer's title language (their "Language for
//! titles and names", else their app language, else the instance language, DEC-890) when its
//! source has a translation in it, else the stored title (fetched in the instance language).
//! A title a person corrected by hand (provenance `user`, DEC-869) replaces the stored title
//! only: readers of another language still read their translation.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, RwLock};

use domain::catalog::{CatalogItem, ItemTitle, TitleType, USER_TITLE_MAX, UserTitle};
use domain::ids::{ItemId, UserId};
use domain::user::Actor;

use crate::{App, AppError, AppResult};

/// The languages the pages and mails are translated into (the web's locales).
pub const UI_LANGUAGES: &[&str] = &["en", "de"];

/// The instance language (#17): the admin's choice (`instance_settings.language`, one of the
/// 41 title languages), else the brand's `default_locale`. Clones share the value, so a
/// change applies at once to everything holding it (the source registry, the use-cases,
/// notification texts), without a restart (DEC-950 L4, design Q8).
#[derive(Clone, Debug, Default)]
pub struct InstanceLanguage {
    inner: Arc<RwLock<(String, Option<String>)>>,
}

impl InstanceLanguage {
    /// The brand's language, used while no admin choice is set.
    #[must_use]
    pub fn new(brand_default: &str) -> Self {
        Self {
            inner: Arc::new(RwLock::new((brand_default.to_string(), None))),
        }
    }

    /// The language sources are asked in and titles are stored in: the choice, else the
    /// brand's language; `None` when neither is set.
    #[must_use]
    pub fn get(&self) -> Option<String> {
        let g = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.1.clone()
            .or_else(|| (!g.0.is_empty()).then(|| g.0.clone()))
    }

    /// The admin's choice, if any.
    #[must_use]
    pub fn chosen(&self) -> Option<String> {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .1
            .clone()
    }

    /// The brand's language.
    #[must_use]
    pub fn brand_default(&self) -> String {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0
            .clone()
    }

    /// The language page and mail texts fall back to: the instance language when the app is
    /// translated into it, else the brand's language (DEC-950 L4).
    #[must_use]
    pub fn texts(&self) -> String {
        match self.chosen() {
            Some(l) if UI_LANGUAGES.contains(&l.as_str()) => l,
            _ => self.brand_default(),
        }
    }

    /// Set or clear the choice (an offered title language, checked by the caller).
    pub fn set(&self, language: Option<String>) {
        self.inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .1 = language;
    }
}

/// The stored other titles as a source gave them, cleaned: trimmed, a translation only in an
/// offered language (DEC-888), an alternative title not empty, each once, in order.
#[must_use]
pub fn cleaned_titles(titles: &[ItemTitle]) -> Vec<ItemTitle> {
    let mut out: BTreeSet<ItemTitle> = BTreeSet::new();
    for t in titles {
        let title = t.title.trim().to_string();
        let language = if t.language.is_empty() {
            String::new()
        } else {
            match domain::language::content_language(&t.language) {
                Some(l) => l.to_string(),
                None if t.kind == TitleType::Translation => continue,
                None => String::new(),
            }
        };
        if t.kind == TitleType::Alternative && title.is_empty() {
            continue;
        }
        if t.kind == TitleType::Translation && language.is_empty() {
            continue;
        }
        out.insert(ItemTitle {
            kind: t.kind,
            language,
            country: t.country.trim().to_ascii_uppercase(),
            title,
        });
    }
    out.into_iter().collect()
}

/// The titles of an item a search should find it by (#12 A): every non-empty translation and
/// alternative title that is not the stored title or the original title, each once.
#[must_use]
pub fn search_titles(item: &CatalogItem, titles: &[ItemTitle]) -> Vec<String> {
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    let mut out: Vec<String> = Vec::new();
    for t in titles {
        let text = t.title.trim();
        if text.is_empty()
            || same(text, &item.title)
            || item
                .original_title
                .as_deref()
                .is_some_and(|o| same(text, o))
            || out.iter().any(|x| same(x, text))
        {
            continue;
        }
        out.push(text.to_string());
    }
    out
}

impl App {
    /// Store what `source` gave as other titles of an item (cleaned, [`cleaned_titles`]),
    /// replacing what it gave before.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn store_item_titles(
        &self,
        id: ItemId,
        source: &str,
        titles: &[ItemTitle],
    ) -> AppResult<()> {
        let titles = cleaned_titles(titles);
        self.repos
            .catalog
            .put_item_titles(id, source, &titles, self.now())
            .await?;
        Ok(())
    }

    /// Every other title stored for an item, empty translations included.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn item_titles(&self, id: ItemId) -> AppResult<Vec<ItemTitle>> {
        Ok(self
            .repos
            .catalog
            .item_titles(&[id])
            .await?
            .into_iter()
            .map(|(_, t)| t)
            .collect())
    }

    /// The title language of a person (DEC-890 with the instance language of this
    /// instance); `None` when none is offered.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn reader_language(&self, user: UserId) -> AppResult<Option<String>> {
        let instance = self.instance_language.get();
        Ok(self
            .repos
            .users
            .get(user)
            .await?
            .and_then(|u| u.title_language(instance.as_deref()).map(str::to_string))
            .or_else(|| {
                instance
                    .as_deref()
                    .and_then(domain::language::content_language)
                    .map(str::to_string)
            }))
    }

    /// The items as `user` reads them: each title in their title language when a source has
    /// a translation in it ([`domain::catalog::translated_title`]), else as stored. The
    /// original title stays. In place, one query for all.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn titles_for(&self, user: UserId, items: &mut [CatalogItem]) -> AppResult<()> {
        if items.is_empty() {
            return Ok(());
        }
        let Some(language) = self.reader_language(user).await? else {
            return Ok(());
        };
        let titles = self
            .translations_in(&language, items.iter().map(|i| i.id))
            .await?;
        for item in items.iter_mut() {
            if let Some(t) = titles.get(&item.id)
                && !item.title_unavailable()
            {
                item.title.clone_from(t);
            }
        }
        Ok(())
    }

    /// One item as `user` reads it ([`App::titles_for`]).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn title_for(&self, user: UserId, item: CatalogItem) -> AppResult<CatalogItem> {
        let mut one = [item];
        self.titles_for(user, &mut one).await?;
        let [item] = one;
        Ok(item)
    }

    /// The title of each of these items in `language`, where a source has one; the stored
    /// title of the others is not included.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn translations_in(
        &self,
        language: &str,
        ids: impl IntoIterator<Item = ItemId>,
    ) -> AppResult<HashMap<ItemId, String>> {
        let ids: Vec<ItemId> = ids
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut per: HashMap<ItemId, Vec<ItemTitle>> = HashMap::new();
        for (id, t) in self.repos.catalog.item_titles(&ids).await? {
            if t.kind == TitleType::Translation && t.language == language {
                per.entry(id).or_default().push(t);
            }
        }
        Ok(per
            .into_iter()
            .filter_map(|(id, ts)| {
                Some((
                    id,
                    domain::catalog::translated_title(&ts, language)?.to_string(),
                ))
            })
            .collect())
    }

    /// The title of each item as `user` reads it, by id (for rows that carry a title of
    /// their own, like history rows and notifications): only the items whose title differs
    /// from the stored one.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn reader_titles(
        &self,
        user: UserId,
        ids: impl IntoIterator<Item = ItemId>,
    ) -> AppResult<HashMap<ItemId, String>> {
        let Some(language) = self.reader_language(user).await? else {
            return Ok(HashMap::new());
        };
        self.translations_in(&language, ids).await
    }

    /// The actor's own titles of an item (#12 C), oldest first.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn own_titles(&self, actor: Actor, item: ItemId) -> AppResult<Vec<UserTitle>> {
        Ok(self
            .repos
            .catalog
            .user_titles(actor.user_id, Some(&[item]))
            .await?)
    }

    /// Every own title of the actor (export, search).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn all_own_titles(&self, actor: Actor) -> AppResult<Vec<UserTitle>> {
        Ok(self.repos.catalog.user_titles(actor.user_id, None).await?)
    }

    /// Add an own "also known as" title to an item (#12 C), optionally for one of its seasons:
    /// private to the actor and searchable for them. Adding one the actor has is a no-op.
    ///
    /// # Errors
    /// Unknown item; an empty or too long title (`invalid`); a season on an item without
    /// seasons or that it does not have.
    pub async fn add_own_title(
        &self,
        actor: Actor,
        item: ItemId,
        title: &str,
        season: Option<u32>,
    ) -> AppResult<UserTitle> {
        let stored = self.catalog_item(item).await?;
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() || title.chars().count() > USER_TITLE_MAX {
            return Err(AppError::Domain(domain::DomainError::invalid(
                "title",
                "an own title has 1 to 200 characters",
            )));
        }
        if let Some(s) = season
            && !crate::season_keys(&stored.attributes)
                .iter()
                .any(|k| k.number == s)
        {
            return Err(AppError::Domain(domain::DomainError::invalid(
                "season",
                "the item has no such season",
            )));
        }
        let t = UserTitle {
            user_id: actor.user_id,
            item_id: item,
            title,
            season,
            created_at: self.now(),
        };
        if !self.repos.catalog.add_user_title(&t).await? {
            // already there: answer the stored one
            if let Some(old) = self
                .own_titles(actor, item)
                .await?
                .into_iter()
                .find(|x| x.title == t.title)
            {
                return Ok(old);
            }
        }
        self.publish(crate::ports::AppEvent::entity_updated(
            "catalog_item",
            item.0,
            vec![actor.user_id],
        ))
        .await;
        Ok(t)
    }

    /// Remove an own title; `false` when the actor had none such.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn remove_own_title(
        &self,
        actor: Actor,
        item: ItemId,
        title: &str,
    ) -> AppResult<bool> {
        let removed = self
            .repos
            .catalog
            .remove_user_title(actor.user_id, item, title)
            .await?;
        if removed {
            self.publish(crate::ports::AppEvent::entity_updated(
                "catalog_item",
                item.0,
                vec![actor.user_id],
            ))
            .await;
        }
        Ok(removed)
    }
}
