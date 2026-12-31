//! In-memory implementation of every repository port.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use app::ports::{
    CatalogRepo, CompanionRepo, EditionRepo, EntryPage, HistoryWindow, HitPage, InviteRepo,
    LibraryCursor, LibraryFilter, LibraryHit, LibraryRepo, LibrarySort, LinkRequestRepo, ListRepo,
    ProgressRepo, RepoError, RepoResult, ReviewRepo, SessionRepo, SortValue, UserRepo,
};
use async_trait::async_trait;
use domain::catalog::{CatalogItem, EpisodeSeason, ExternalId};
use domain::companion::{Companion, Invite, LinkRequest, RequestState, ShareOffer};
use domain::edition::Edition;
use domain::game_group::GameGroup;
use domain::goal::Goal;
use domain::ids::{
    CompanionId, EditionId, EntryId, EventId, GameGroupId, GoalId, InviteId, ItemId, LinkRequestId,
    ListId, ReviewId, SessionId, UserId,
};
use domain::kind::{KindId, Status};
use domain::library::LibraryEntry;
use domain::list::{List, Visibility};
use domain::progress::ProgressEvent;
use domain::review::Review;
use domain::session::Session;
use domain::user::User;

#[derive(Default)]
pub struct State {
    pub score_sheets: HashMap<domain::ids::ScoreSheetId, domain::sheet::ScoreSheet>,
    pub campaigns: HashMap<domain::ids::CampaignId, domain::sheet::Campaign>,
    pub sheet_versions:
        std::collections::BTreeMap<(domain::ids::ScoreSheetId, u32), domain::sheet::SheetVersion>,
    pub users: HashMap<UserId, User>,
    pub companions: HashMap<CompanionId, Companion>,
    pub link_requests: HashMap<LinkRequestId, LinkRequest>,
    pub invites: HashMap<InviteId, Invite>,
    pub catalog: HashMap<ItemId, CatalogItem>,
    pub editions: HashMap<EditionId, Edition>,
    pub library: HashMap<EntryId, LibraryEntry>,
    pub progress: Vec<ProgressEvent>,
    pub reviews: HashMap<ReviewId, Review>,
    pub lists: HashMap<ListId, List>,
    pub sessions: HashMap<SessionId, Session>,
    pub tags: HashMap<EntryId, Vec<String>>,
    pub goals: HashMap<GoalId, Goal>,
    pub game_groups: HashMap<GameGroupId, GameGroup>,
    /// Fetched seasons per item, by season number (WP4-7).
    pub episodes: HashMap<ItemId, std::collections::BTreeMap<u32, EpisodeSeason>>,
    /// Other titles per item: (source, title).
    pub item_titles: HashMap<ItemId, Vec<(String, domain::catalog::ItemTitle)>>,
    pub user_titles: Vec<domain::catalog::UserTitle>,
    /// The episode-name sweep: when it last picked a show and the picks in a row that did not
    /// settle it (R3-02 part 2).
    pub episode_sweeps: HashMap<ItemId, (domain::Timestamp, u32)>,
    /// When each item's connector data was obtained (catalog retention, DEC-453).
    pub provider_data_at: HashMap<ItemId, domain::Timestamp>,
    /// Purged items and from when they may be fetched again (UX4-9).
    pub expired_at: HashMap<ItemId, domain::Timestamp>,
    /// Open item pages and until when they hear about their item (DEC-490).
    pub item_watchers: HashMap<(ItemId, UserId), domain::Timestamp>,
    /// Open offers of earlier sessions (design Q7 of sharing), by receiver and sharer.
    pub share_offers: HashMap<(UserId, UserId), ShareOffer>,
    /// Session ids whose next insert or delete fails once (tests of a half-done step).
    pub fail_session_once: std::collections::HashSet<SessionId>,
    /// Single reads of a session and of one item's history, counted (statement budgets).
    pub single_reads: usize,
    /// Stored suggestions per person (package H).
    pub suggestions: HashMap<UserId, Vec<app::ports::Suggestion>>,
    /// "Not interested", per person and item, with when.
    pub dismissals: HashMap<(UserId, ItemId), domain::Timestamp>,
    /// Calendar feed address hashes per person, with when they were made.
    pub calendar_feeds: HashMap<UserId, (String, domain::Timestamp)>,
    /// The release dates the notice job saw last.
    pub release_seen: HashMap<ItemId, chrono::NaiveDate>,
}

#[derive(Default)]
pub struct MemStore {
    state: Mutex<State>,
}

impl MemStore {
    /// Number of catalog items (tests).
    #[must_use]
    pub fn catalog_len(&self) -> usize {
        self.state().catalog.len()
    }

    /// Direct access for assertions.
    ///
    /// # Panics
    /// If the lock is poisoned.
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("lock")
    }
}

#[async_trait]
impl UserRepo for MemStore {
    async fn insert_with_self(&self, user: &User, self_companion: &Companion) -> RepoResult<()> {
        let mut s = self.state();
        if s.users.values().any(|u| u.username == user.username) {
            return Err(RepoError::Duplicate("username is taken".into()));
        }
        s.users.insert(user.id, user.clone());
        s.companions
            .insert(self_companion.id, self_companion.clone());
        Ok(())
    }

    async fn get(&self, id: UserId) -> RepoResult<Option<User>> {
        Ok(self.state().users.get(&id).cloned())
    }

    async fn by_username(&self, username: &str) -> RepoResult<Option<User>> {
        Ok(self
            .state()
            .users
            .values()
            .find(|u| u.username == username)
            .cloned())
    }

    async fn count(&self) -> RepoResult<u64> {
        Ok(self.state().users.len() as u64)
    }

    async fn list(&self) -> RepoResult<Vec<User>> {
        let mut v: Vec<User> = self.state().users.values().cloned().collect();
        v.sort_by_key(|u| (u.created_at, u.id.0));
        Ok(v)
    }

    async fn update(&self, user: &User) -> RepoResult<()> {
        self.state().users.insert(user.id, user.clone());
        Ok(())
    }

    async fn delete(&self, id: UserId) -> RepoResult<()> {
        let mut s = self.state();
        s.users.remove(&id);
        s.companions.retain(|_, c| c.owner != id);
        s.library.retain(|_, e| e.user_id != id);
        s.progress.retain(|e| e.user_id != id);
        s.reviews.retain(|_, r| r.user_id != id);
        s.goals.retain(|_, g| g.user_id != id);
        s.item_watchers.retain(|(_, u), _| *u != id);
        s.game_groups.retain(|_, g| g.owner != id);
        s.lists.retain(|_, l| l.owner != id);
        s.suggestions.remove(&id);
        s.dismissals.retain(|(u, _), _| *u != id);
        s.calendar_feeds.remove(&id);
        s.sessions.retain(|_, x| x.owner != id);
        s.link_requests.retain(|_, r| r.from != id && r.to != id);
        s.share_offers.retain(|(r, x), _| *r != id && *x != id);
        Ok(())
    }

    async fn goals(&self, user: UserId) -> RepoResult<Vec<Goal>> {
        Ok(self
            .state()
            .goals
            .values()
            .filter(|g| g.user_id == user)
            .cloned()
            .collect())
    }

    async fn goal(&self, id: GoalId) -> RepoResult<Option<Goal>> {
        Ok(self.state().goals.get(&id).cloned())
    }

    async fn upsert_goal(&self, goal: &Goal) -> RepoResult<()> {
        let mut s = self.state();
        if s.goals
            .values()
            .any(|g| g.id != goal.id && g.same_slot(goal))
        {
            return Err(RepoError::Duplicate("goal".into()));
        }
        s.goals.insert(goal.id, goal.clone());
        Ok(())
    }

    async fn delete_goal(&self, id: GoalId) -> RepoResult<()> {
        self.state().goals.remove(&id);
        Ok(())
    }

    async fn share_offers(&self, receiver: UserId) -> RepoResult<Vec<ShareOffer>> {
        let mut v: Vec<ShareOffer> = self
            .state()
            .share_offers
            .values()
            .filter(|o| o.receiver == receiver)
            .cloned()
            .collect();
        v.sort_by_key(|o| (o.created_at, o.sharer.0));
        Ok(v)
    }

    async fn put_share_offer(&self, offer: &ShareOffer) -> RepoResult<()> {
        self.state()
            .share_offers
            .insert((offer.receiver, offer.sharer), offer.clone());
        Ok(())
    }

    async fn drop_share_offer(&self, receiver: UserId, sharer: UserId) -> RepoResult<()> {
        self.state().share_offers.remove(&(receiver, sharer));
        Ok(())
    }
}

#[async_trait]
impl CompanionRepo for MemStore {
    async fn insert(&self, c: &Companion) -> RepoResult<()> {
        self.state().companions.insert(c.id, c.clone());
        Ok(())
    }

    async fn get(&self, id: CompanionId) -> RepoResult<Option<Companion>> {
        Ok(self.state().companions.get(&id).cloned())
    }

    async fn get_many(&self, ids: &[CompanionId]) -> RepoResult<Vec<Companion>> {
        let s = self.state();
        Ok(ids
            .iter()
            .filter_map(|i| s.companions.get(i).cloned())
            .collect())
    }

    async fn update(&self, c: &Companion) -> RepoResult<()> {
        self.state().companions.insert(c.id, c.clone());
        Ok(())
    }

    async fn update_many(&self, cs: &[Companion]) -> RepoResult<()> {
        let mut s = self.state();
        for c in cs {
            s.companions.insert(c.id, c.clone());
        }
        Ok(())
    }

    async fn delete(&self, id: CompanionId) -> RepoResult<()> {
        self.state().companions.remove(&id);
        Ok(())
    }

    async fn by_owner(&self, owner: UserId) -> RepoResult<Vec<Companion>> {
        Ok(self
            .state()
            .companions
            .values()
            .filter(|c| c.owner == owner)
            .cloned()
            .collect())
    }

    async fn linked_to(&self, user: UserId) -> RepoResult<Vec<Companion>> {
        Ok(self
            .state()
            .companions
            .values()
            .filter(|c| c.linked_user == Some(user))
            .cloned()
            .collect())
    }

    async fn game_groups(&self, owner: UserId) -> RepoResult<Vec<GameGroup>> {
        Ok(self
            .state()
            .game_groups
            .values()
            .filter(|g| g.owner == owner)
            .cloned()
            .collect())
    }

    async fn game_group(&self, id: GameGroupId) -> RepoResult<Option<GameGroup>> {
        Ok(self.state().game_groups.get(&id).cloned())
    }

    async fn upsert_game_group(&self, g: &GameGroup) -> RepoResult<()> {
        self.state().game_groups.insert(g.id, g.clone());
        Ok(())
    }
}

#[async_trait]
impl LinkRequestRepo for MemStore {
    async fn insert(&self, r: &LinkRequest) -> RepoResult<()> {
        self.state().link_requests.insert(r.id, r.clone());
        Ok(())
    }

    async fn get(&self, id: LinkRequestId) -> RepoResult<Option<LinkRequest>> {
        Ok(self.state().link_requests.get(&id).cloned())
    }

    async fn update(&self, r: &LinkRequest) -> RepoResult<()> {
        self.state().link_requests.insert(r.id, r.clone());
        Ok(())
    }

    async fn pending_for(&self, user: UserId) -> RepoResult<Vec<LinkRequest>> {
        Ok(self
            .state()
            .link_requests
            .values()
            .filter(|r| r.to == user && r.state == RequestState::Pending)
            .cloned()
            .collect())
    }

    async fn pending_from(&self, user: UserId) -> RepoResult<Vec<LinkRequest>> {
        let mut out: Vec<LinkRequest> = self
            .state()
            .link_requests
            .values()
            .filter(|r| r.from == user && r.state == RequestState::Pending)
            .cloned()
            .collect();
        out.sort_by_key(|r| (r.created_at, r.id.0));
        Ok(out)
    }
}

#[async_trait]
impl InviteRepo for MemStore {
    async fn insert(&self, i: &Invite) -> RepoResult<()> {
        self.state().invites.insert(i.id, i.clone());
        Ok(())
    }

    async fn get(&self, id: InviteId) -> RepoResult<Option<Invite>> {
        Ok(self.state().invites.get(&id).cloned())
    }

    async fn by_token_hash(&self, hash: &str) -> RepoResult<Option<Invite>> {
        Ok(self
            .state()
            .invites
            .values()
            .find(|i| i.token_hash == hash)
            .cloned())
    }

    async fn update(&self, i: &Invite) -> RepoResult<()> {
        self.state().invites.insert(i.id, i.clone());
        Ok(())
    }
}

#[async_trait]
impl CatalogRepo for MemStore {
    async fn upsert(&self, item: &CatalogItem) -> RepoResult<()> {
        let mut s = self.state();
        // same rule as Postgres: a new row is stamped now, a changed `fetched_at` restamps
        let previous = s.catalog.get(&item.id).map(|i| i.fetched_at);
        match (previous, item.fetched_at) {
            (None, f) => {
                s.provider_data_at
                    .insert(item.id, f.unwrap_or_else(chrono::Utc::now));
            }
            (Some(old), Some(f)) if old != Some(f) => {
                s.provider_data_at.insert(item.id, f);
            }
            _ => {}
        }
        // a fetch ends the expiry of a purged item (UX4-9); not any write of a titled item:
        // a purged item keeps a title a person set (v1-manual)
        if item.fetched_at.is_some() {
            s.expired_at.remove(&item.id);
        }
        // data written to a purged item is stamped again
        if !item.title.is_empty() {
            s.provider_data_at
                .entry(item.id)
                .or_insert_with(|| item.fetched_at.unwrap_or_else(chrono::Utc::now));
        }
        s.catalog.insert(item.id, item.clone());
        Ok(())
    }

    async fn insert_new(
        &self,
        item: &CatalogItem,
        obtained_at: domain::Timestamp,
    ) -> RepoResult<Option<ItemId>> {
        let mut s = self.state();
        if let Some(owner) = s.catalog.values().find(|i| {
            i.kind == item.kind && i.external_ids.iter().any(|e| item.external_ids.contains(e))
        }) {
            return Ok(Some(owner.id));
        }
        s.catalog.insert(item.id, item.clone());
        s.provider_data_at
            .insert(item.id, item.fetched_at.unwrap_or(obtained_at));
        Ok(None)
    }

    async fn provider_data_before(
        &self,
        namespaces: &[String],
        before: domain::Timestamp,
        limit: u32,
    ) -> RepoResult<Vec<(ItemId, domain::Timestamp)>> {
        let s = self.state();
        let mut out: Vec<(ItemId, domain::Timestamp)> = s
            .provider_data_at
            .iter()
            .filter(|(id, at)| {
                **at < before
                    && s.catalog.get(id).is_some_and(|i| {
                        i.external_ids
                            .iter()
                            .any(|e| namespaces.contains(&e.namespace))
                    })
            })
            .map(|(id, at)| (*id, *at))
            .collect();
        out.sort_by_key(|(id, at)| (*at, id.0));
        out.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(out)
    }

    async fn purge_provider_data(
        &self,
        id: ItemId,
        at: domain::Timestamp,
    ) -> RepoResult<Option<String>> {
        let mut s = self.state();
        s.provider_data_at.remove(&id);
        s.episodes.remove(&id);
        s.item_titles.remove(&id);
        let Some(item) = s.catalog.get_mut(&id) else {
            return Ok(None);
        };
        // same rule as Postgres: a field a person set stays, with its provenance
        let mine = |field: &str| item.provenance.get(field).is_some_and(|s| s == "user");
        if !mine("title") {
            item.title = String::new();
        }
        if !mine("year") {
            item.year = None;
        }
        if !mine("description") {
            item.description = None;
        }
        if !mine("original_title") {
            item.original_title = None;
        }
        if !mine("cover_url") {
            item.cover_url = None;
        }
        let attributes: serde_json::Map<String, serde_json::Value> = item
            .attributes
            .as_object()
            .map(|all| {
                all.iter()
                    .filter(|(name, _)| mine(&format!("attributes.{name}")))
                    .map(|(name, value)| (name.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default();
        item.attributes = serde_json::Value::Object(attributes);
        item.popularity = None;
        item.provenance.retain(|_, source| source == "user");
        item.state = domain::catalog::EntityState::Stub;
        item.fetched_at = None;
        item.fresh_until = None;
        let cover = item.cover_asset.take();
        s.expired_at.insert(id, at);
        Ok(cover)
    }

    async fn delete_unreferenced(&self, id: ItemId) -> RepoResult<app::ports::Removal> {
        let mut s = self.state();
        let referenced = s.library.values().any(|e| e.item_id == id)
            || s.lists
                .values()
                .any(|l| l.items.iter().any(|i| i.item_id == id))
            || s.sessions.values().any(|x| x.item_id == id)
            || s.progress.iter().any(|x| x.item_id == id)
            || s.reviews.values().any(|x| x.item_id == id)
            || s.dismissals.keys().any(|(_, item)| *item == id);
        if referenced {
            return Ok(app::ports::Removal::Kept);
        }
        let Some(item) = s.catalog.remove(&id) else {
            return Ok(app::ports::Removal::Kept);
        };
        s.provider_data_at.remove(&id);
        s.expired_at.remove(&id);
        s.episodes.remove(&id);
        s.item_watchers.retain(|(item, _), _| *item != id);
        for rows in s.suggestions.values_mut() {
            rows.retain(|r| r.item != id && r.seed != id);
        }
        s.release_seen.remove(&id);
        Ok(app::ports::Removal::Deleted {
            cover_asset: item.cover_asset,
        })
    }

    async fn expired_provider_data(
        &self,
        namespaces: &[String],
        before: domain::Timestamp,
        limit: u32,
    ) -> RepoResult<Vec<ItemId>> {
        let s = self.state();
        let mut out: Vec<(domain::Timestamp, ItemId)> = s
            .expired_at
            .iter()
            .filter(|(id, at)| {
                **at <= before
                    && s.catalog.get(id).is_some_and(|i| {
                        i.external_ids
                            .iter()
                            .any(|e| namespaces.contains(&e.namespace))
                    })
            })
            .map(|(id, at)| (*at, *id))
            .collect();
        out.sort_by_key(|(at, id)| (*at, id.0));
        out.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(out.into_iter().map(|(_, id)| id).collect())
    }

    async fn touch_expired(&self, id: ItemId, at: domain::Timestamp) -> RepoResult<()> {
        if let Some(t) = self.state().expired_at.get_mut(&id) {
            *t = at;
        }
        Ok(())
    }

    async fn get(&self, id: ItemId) -> RepoResult<Option<CatalogItem>> {
        Ok(self.state().catalog.get(&id).cloned())
    }

    async fn by_external_id(
        &self,
        kind: &KindId,
        id: &ExternalId,
    ) -> RepoResult<Option<CatalogItem>> {
        Ok(self
            .state()
            .catalog
            .values()
            .find(|i| &i.kind == kind && i.external_ids.contains(id))
            .cloned())
    }

    async fn get_many(&self, ids: &[ItemId]) -> RepoResult<Vec<CatalogItem>> {
        let s = self.state();
        Ok(ids
            .iter()
            .filter_map(|i| s.catalog.get(i).cloned())
            .collect())
    }

    async fn unfetched_items(&self, kind: Option<&KindId>) -> RepoResult<Vec<ItemId>> {
        let s = self.state();
        let mut ids: Vec<ItemId> = s
            .catalog
            .values()
            .filter(|i| {
                kind.is_none_or(|k| &i.kind == k)
                    && (i.state == domain::catalog::EntityState::Failed
                        || (i.fetched_at.is_none()
                            && s.library.values().any(|e| e.item_id == i.id)))
            })
            .map(|i| i.id)
            .collect();
        ids.sort_by_key(|i| i.0);
        Ok(ids)
    }

    async fn library_items_from(&self, namespace: &str) -> RepoResult<Vec<ItemId>> {
        let s = self.state();
        let mut items: Vec<&CatalogItem> = s
            .catalog
            .values()
            .filter(|i| {
                i.external_ids.iter().any(|e| e.namespace == namespace)
                    && s.library.values().any(|e| e.item_id == i.id)
            })
            .collect();
        items.sort_by(|a, b| (&a.title, a.id.0).cmp(&(&b.title, b.id.0)));
        Ok(items.into_iter().map(|i| i.id).collect())
    }

    async fn items_without_namespace(
        &self,
        kind: &KindId,
        namespace: &str,
    ) -> RepoResult<Vec<ItemId>> {
        let s = self.state();
        let mut items: Vec<&CatalogItem> = s
            .catalog
            .values()
            .filter(|i| &i.kind == kind && i.external_ids.iter().all(|e| e.namespace != namespace))
            .collect();
        items.sort_by(|a, b| (&a.title, a.id.0).cmp(&(&b.title, b.id.0)));
        Ok(items.into_iter().map(|i| i.id).collect())
    }

    async fn titled(&self, kind: &KindId, title: &str, limit: u32) -> RepoResult<Vec<CatalogItem>> {
        let wanted = title.trim().to_lowercase();
        let s = self.state();
        let mut out: Vec<CatalogItem> = s
            .catalog
            .values()
            .filter(|i| &i.kind == kind && i.title.trim().to_lowercase() == wanted)
            .cloned()
            .collect();
        out.sort_by_key(|i| i.id.0);
        out.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        Ok(out)
    }

    async fn episode_seasons(&self, item: ItemId) -> RepoResult<Vec<EpisodeSeason>> {
        Ok(self
            .state()
            .episodes
            .get(&item)
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default())
    }

    async fn put_episode_seasons(&self, item: ItemId, seasons: &[EpisodeSeason]) -> RepoResult<()> {
        let mut s = self.state();
        let m = s.episodes.entry(item).or_default();
        for season in seasons {
            m.insert(season.season, season.clone());
        }
        Ok(())
    }

    async fn episode_names_due(
        &self,
        languages: &[String],
        before: domain::Timestamp,
        now: domain::Timestamp,
        limit: u32,
    ) -> RepoResult<Vec<ItemId>> {
        let mut s = self.state();
        let mut due: Vec<(domain::Timestamp, ItemId)> = s
            .episodes
            .iter()
            .filter(|(id, _)| s.library.values().any(|e| e.item_id == **id))
            // podcast episodes come from their feed (#37), never from the season job
            .filter(|(id, _)| {
                s.catalog
                    .get(*id)
                    .is_none_or(|c| c.kind.as_str() != "podcast")
            })
            .filter(|(id, _)| {
                s.episode_sweeps.get(*id).is_none_or(|(at, misses)| {
                    *at + chrono::Duration::hours(app::sweep_pause_hours(*misses)) <= now
                })
            })
            .filter(|(_, seasons)| {
                seasons.values().any(|season| {
                    season.fetched_at < before
                        || season.titles_fetched.values().any(|at| *at < before)
                        || season
                            .episodes
                            .iter()
                            .any(|e| languages.iter().any(|l| !e.titles.contains_key(l)))
                        || languages.iter().any(|l| !season.names.contains_key(l))
                })
            })
            .filter_map(|(id, seasons)| Some((seasons.values().map(|x| x.fetched_at).min()?, *id)))
            .collect();
        due.sort_by_key(|(at, id)| (*at, id.0));
        let picked: Vec<ItemId> = due
            .into_iter()
            .take(usize::try_from(limit).unwrap_or(usize::MAX))
            .map(|(_, id)| id)
            .collect();
        for id in &picked {
            let sweep = s.episode_sweeps.entry(*id).or_insert((now, 0));
            *sweep = (now, sweep.1 + 1);
        }
        Ok(picked)
    }

    async fn episodes_settled(&self, item: ItemId) -> RepoResult<()> {
        self.state().episode_sweeps.remove(&item);
        Ok(())
    }

    async fn set_cover_asset_if_none(&self, item: ItemId, asset: &str) -> RepoResult<bool> {
        let mut s = self.state();
        match s.catalog.get_mut(&item) {
            Some(i) if i.cover_asset.is_none() => {
                i.cover_asset = Some(asset.to_string());
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn episode_titles(
        &self,
        keys: &[(ItemId, u32, u32)],
    ) -> RepoResult<Vec<app::ports::EpisodeTitleRow>> {
        let s = self.state();
        let mut out = Vec::new();
        for (item, season, number) in keys {
            let original = s
                .catalog
                .get(item)
                .and_then(|i| i.attributes.get("original_language"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_string);
            let Some(ep) = s
                .episodes
                .get(item)
                .and_then(|m| m.get(season))
                .and_then(|x| x.episodes.iter().find(|e| e.number == *number))
            else {
                continue;
            };
            for (language, title) in ep.titles.iter().filter(|(_, t)| !t.is_empty()) {
                out.push(app::ports::EpisodeTitleRow {
                    item: *item,
                    season: *season,
                    number: *number,
                    language: language.clone(),
                    title: title.clone(),
                    original_language: original.clone(),
                });
            }
        }
        Ok(out)
    }

    async fn audience(
        &self,
        id: ItemId,
        now: domain::Timestamp,
    ) -> RepoResult<app::ports::ItemAudience> {
        let s = self.state();
        let lists = || {
            s.lists
                .values()
                .filter(|l| l.items.iter().any(|i| i.item_id == id))
        };
        if lists().any(|l| l.visibility == Visibility::Instance) {
            return Ok(app::ports::ItemAudience::Everyone);
        }
        let mut users: std::collections::BTreeSet<uuid::Uuid> =
            lists().map(|l| l.owner.0).collect();
        users.extend(
            s.library
                .values()
                .filter(|e| e.item_id == id)
                .map(|e| e.user_id.0),
        );
        users.extend(
            s.progress
                .iter()
                .filter(|e| e.item_id == id)
                .map(|e| e.user_id.0),
        );
        users.extend(
            s.reviews
                .values()
                .filter(|r| r.item_id == id)
                .map(|r| r.user_id.0),
        );
        for x in s.sessions.values().filter(|x| x.item_id == id) {
            users.insert(x.owner.0);
            if s.users.get(&x.owner).is_some_and(|u| u.share_sessions) {
                users.extend(
                    x.participants
                        .iter()
                        .filter_map(|p| s.companions.get(&p.companion_id)?.linked_user)
                        .map(|u| u.0),
                );
            }
        }
        users.extend(
            s.item_watchers
                .iter()
                .filter(|((item, _), until)| *item == id && **until > now)
                .map(|((_, u), _)| u.0),
        );
        Ok(app::ports::ItemAudience::Users(
            users.into_iter().map(UserId).collect(),
        ))
    }

    async fn watch(
        &self,
        id: ItemId,
        user: UserId,
        until: domain::Timestamp,
        now: domain::Timestamp,
    ) -> RepoResult<()> {
        let mut s = self.state();
        s.item_watchers
            .retain(|(_, u), end| *u != user || *end >= now);
        s.item_watchers.insert((id, user), until);
        Ok(())
    }

    async fn item_titles(
        &self,
        ids: &[ItemId],
    ) -> RepoResult<Vec<(ItemId, domain::catalog::ItemTitle)>> {
        let s = self.state();
        Ok(ids
            .iter()
            .flat_map(|id| {
                s.item_titles
                    .get(id)
                    .into_iter()
                    .flatten()
                    .map(move |(_, t)| (*id, t.clone()))
            })
            .collect())
    }

    async fn put_item_titles(
        &self,
        item: ItemId,
        source: &str,
        titles: &[domain::catalog::ItemTitle],
        _at: domain::Timestamp,
    ) -> RepoResult<()> {
        let mut s = self.state();
        if !s.catalog.contains_key(&item) {
            return Ok(());
        }
        let rows = s.item_titles.entry(item).or_default();
        rows.retain(|(src, _)| src != source);
        for t in titles {
            if !rows.iter().any(|(src, x)| src == source && x == t) {
                rows.push((source.to_string(), t.clone()));
            }
        }
        Ok(())
    }

    async fn user_titles(
        &self,
        user: UserId,
        items: Option<&[ItemId]>,
    ) -> RepoResult<Vec<domain::catalog::UserTitle>> {
        let mut out: Vec<_> = self
            .state()
            .user_titles
            .iter()
            .filter(|t| t.user_id == user && items.is_none_or(|i| i.contains(&t.item_id)))
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            (a.item_id, a.created_at, &a.title).cmp(&(b.item_id, b.created_at, &b.title))
        });
        Ok(out)
    }

    async fn add_user_title(&self, t: &domain::catalog::UserTitle) -> RepoResult<bool> {
        let mut s = self.state();
        if s.user_titles
            .iter()
            .any(|x| x.user_id == t.user_id && x.item_id == t.item_id && x.title == t.title)
        {
            return Ok(false);
        }
        s.user_titles.push(t.clone());
        Ok(true)
    }

    async fn remove_user_title(&self, user: UserId, item: ItemId, title: &str) -> RepoResult<bool> {
        let mut s = self.state();
        let before = s.user_titles.len();
        s.user_titles
            .retain(|x| !(x.user_id == user && x.item_id == item && x.title == title));
        Ok(s.user_titles.len() < before)
    }
}

#[async_trait]
impl LibraryRepo for MemStore {
    async fn get(&self, user: UserId, item: ItemId) -> RepoResult<Option<LibraryEntry>> {
        Ok(self
            .state()
            .library
            .values()
            .find(|e| e.user_id == user && e.item_id == item)
            .cloned())
    }

    async fn get_by_id(&self, id: EntryId) -> RepoResult<Option<LibraryEntry>> {
        Ok(self.state().library.get(&id).cloned())
    }

    async fn entries_for(&self, user: UserId, items: &[ItemId]) -> RepoResult<Vec<LibraryEntry>> {
        Ok(self
            .state()
            .library
            .values()
            .filter(|e| e.user_id == user && items.contains(&e.item_id))
            .cloned()
            .collect())
    }

    async fn upsert(&self, entry: &LibraryEntry) -> RepoResult<()> {
        let mut s = self.state();
        s.library.retain(|_, e| {
            !(e.user_id == entry.user_id && e.item_id == entry.item_id) || e.id == entry.id
        });
        s.library.insert(entry.id, entry.clone());
        Ok(())
    }

    async fn any_for_item(&self, item: ItemId) -> RepoResult<bool> {
        Ok(self.state().library.values().any(|e| e.item_id == item))
    }

    async fn query(&self, user: UserId, f: &LibraryFilter) -> RepoResult<HitPage> {
        let s = self.state();
        let mut hits: Vec<(SortValue, LibraryHit)> = s
            .library
            .values()
            .filter(|e| e.user_id == user && s.hit_matches(e, f))
            .map(|e| {
                let last = s
                    .effective_for(user, e.item_id)
                    .iter()
                    .map(|x| x.occurred_at)
                    .max()
                    .map_or(e.added_at, |t| t.max(e.added_at));
                let hit = LibraryHit {
                    entry: e.clone(),
                    last_activity: last,
                };
                (sort_key(&s, &hit, f.sort), hit)
            })
            .collect();
        let total = hits.len() as u64;
        hits.sort_by(|(a, x), (b, y)| order(a, x.entry.id, b, y.entry.id, f.descending));
        let after: Vec<(SortValue, LibraryHit)> = hits
            .into_iter()
            .filter(|(k, h)| {
                f.after
                    .as_ref()
                    .is_none_or(|c| order(k, h.entry.id, &c.key, c.id, f.descending).is_gt())
            })
            .take(f.limit as usize + 1)
            .collect();
        let more = after.len() > f.limit as usize;
        let page: Vec<(SortValue, LibraryHit)> = after.into_iter().take(f.limit as usize).collect();
        let next = page.last().filter(|_| more).map(|(k, h)| LibraryCursor {
            sort: f.sort,
            descending: f.descending,
            key: k.clone(),
            id: h.entry.id,
        });
        Ok(HitPage {
            hits: page.into_iter().map(|(_, h)| h).collect(),
            total,
            next,
        })
    }

    async fn write_many(&self, writes: &[(LibraryEntry, Option<Vec<String>>)]) -> RepoResult<()> {
        for (e, tags) in writes {
            LibraryRepo::upsert(self, e).await?;
            let id = LibraryRepo::get(self, e.user_id, e.item_id)
                .await?
                .map_or(e.id, |x| x.id);
            if let Some(t) = tags {
                self.state().tags.insert(id, t.clone());
            }
        }
        Ok(())
    }

    async fn remove_many(&self, user: UserId, ids: &[EntryId]) -> RepoResult<u64> {
        let mut s = self.state();
        let mut n = 0;
        for id in ids {
            if s.library.get(id).is_some_and(|e| e.user_id == user) {
                s.library.remove(id);
                s.tags.remove(id);
                n += 1;
            }
        }
        Ok(n)
    }

    async fn counts(&self, user: UserId) -> RepoResult<Vec<(KindId, Status, u64)>> {
        let mut m: HashMap<(KindId, Status), u64> = HashMap::new();
        for e in self.state().library.values().filter(|e| e.user_id == user) {
            *m.entry((e.kind.clone(), e.status.value.clone()))
                .or_default() += 1;
        }
        Ok(m.into_iter().map(|((k, s), n)| (k, s, n)).collect())
    }

    async fn tags_of(&self, entries: &[EntryId]) -> RepoResult<Vec<(EntryId, String)>> {
        let s = self.state();
        let mut out: Vec<(EntryId, String)> = entries
            .iter()
            .flat_map(|e| {
                s.tags
                    .get(e)
                    .into_iter()
                    .flatten()
                    .map(move |t| (*e, t.clone()))
            })
            .collect();
        out.sort_by_key(|(e, t)| (*e, domain::tag::tag_key(t)));
        Ok(out)
    }

    async fn set_tags(&self, entry: &LibraryEntry, tags: &[String]) -> RepoResult<()> {
        self.state().tags.insert(entry.id, tags.to_vec());
        Ok(())
    }

    async fn tag_counts(&self, user: UserId) -> RepoResult<Vec<(String, u64)>> {
        let s = self.state();
        let mut m: std::collections::BTreeMap<String, (String, u64)> =
            std::collections::BTreeMap::new();
        // the form on the earliest added entry names the tag
        let mut mine: Vec<&LibraryEntry> =
            s.library.values().filter(|e| e.user_id == user).collect();
        mine.sort_by_key(|e| (e.added_at, e.id));
        for e in mine {
            {
                for t in s.tags.get(&e.id).into_iter().flatten() {
                    m.entry(domain::tag::tag_key(t))
                        .or_insert_with(|| (t.clone(), 0))
                        .1 += 1;
                }
            }
        }
        Ok(m.into_values().filter(|(_, n)| *n > 0).collect())
    }

    async fn rename_tag(&self, user: UserId, from_key: &str, to: &str) -> RepoResult<u64> {
        let mut s = self.state();
        let mine: Vec<EntryId> = s
            .library
            .values()
            .filter(|e| e.user_id == user)
            .map(|e| e.id)
            .collect();
        let to_key = domain::tag::tag_key(to);
        let mut changed = 0;
        for id in mine {
            if let Some(tags) = s.tags.get_mut(&id)
                && tags.iter().any(|t| domain::tag::tag_key(t) == from_key)
            {
                tags.retain(|t| {
                    let k = domain::tag::tag_key(t);
                    k != from_key && k != to_key
                });
                tags.push(to.to_string());
                tags.sort_by_key(|t| domain::tag::tag_key(t));
                changed += 1;
            }
        }
        Ok(changed)
    }

    async fn next_in_series(
        &self,
        user: UserId,
        kinds: &[KindId],
        limit: u32,
    ) -> RepoResult<Vec<ItemId>> {
        let s = self.state();
        let series = |e: &LibraryEntry| {
            s.catalog
                .get(&e.item_id)
                .and_then(app::series_of)
                .filter(|_| e.user_id == user && kinds.contains(&e.kind))
        };
        let mut best: HashMap<String, f64> = HashMap::new();
        for e in s.library.values() {
            if e.status.value == Status::completed()
                && let Some((name, pos)) = series(e)
            {
                let b = best.entry(name).or_insert(pos);
                *b = b.max(pos);
            }
        }
        let mut hits: Vec<&LibraryEntry> = s
            .library
            .values()
            .filter(|e| e.status.value == Status::planned())
            .filter(|e| {
                series(e).is_some_and(|(name, pos)| {
                    best.get(&name).is_some_and(|b| *b < pos && pos <= *b + 1.0)
                })
            })
            .collect();
        hits.sort_by_key(|e| std::cmp::Reverse((e.added_at, e.id.0)));
        Ok(hits
            .into_iter()
            .take(limit as usize)
            .map(|e| e.item_id)
            .collect())
    }

    async fn by_user(&self, user: UserId) -> RepoResult<Vec<LibraryEntry>> {
        let mut v: Vec<_> = self
            .state()
            .library
            .values()
            .filter(|e| e.user_id == user)
            .cloned()
            .collect();
        v.sort_by_key(|e| e.added_at);
        Ok(v)
    }

    async fn page(
        &self,
        user: UserId,
        after: Option<(domain::Timestamp, EntryId)>,
        limit: u32,
    ) -> RepoResult<EntryPage> {
        let mut v = LibraryRepo::by_user(self, user).await?;
        v.sort_by_key(|e| std::cmp::Reverse((e.added_at, e.id.0)));
        let total = v.len() as u64;
        let mut entries: Vec<LibraryEntry> = v
            .into_iter()
            .filter(|e| after.is_none_or(|(at, id)| (e.added_at, e.id) < (at, id)))
            .take(limit as usize + 1)
            .collect();
        let more = entries.len() > limit as usize;
        entries.truncate(limit as usize);
        Ok(EntryPage {
            entries,
            total,
            more,
        })
    }
}

#[async_trait]
impl ProgressRepo for MemStore {
    async fn append(&self, e: &ProgressEvent) -> RepoResult<ProgressEvent> {
        let mut s = self.state();
        if let Some(op) = e.client_op_id
            && let Some(existing) = s
                .progress
                .iter()
                .find(|x| x.user_id == e.user_id && x.client_op_id == Some(op))
        {
            return Ok(existing.clone());
        }
        s.progress.push(e.clone());
        Ok(e.clone())
    }

    async fn for_item(&self, user: UserId, item: ItemId) -> RepoResult<Vec<ProgressEvent>> {
        self.state().single_reads += 1;
        let mut v: Vec<_> = self
            .state()
            .progress
            .iter()
            .filter(|e| e.user_id == user && e.item_id == item)
            .cloned()
            .collect();
        v.sort_by_key(|e| e.occurred_at);
        Ok(v)
    }

    async fn get(&self, id: EventId) -> RepoResult<Option<ProgressEvent>> {
        Ok(self.state().progress.iter().find(|e| e.id == id).cloned())
    }

    async fn by_user(&self, user: UserId) -> RepoResult<Vec<ProgressEvent>> {
        let mut v: Vec<_> = self
            .state()
            .progress
            .iter()
            .filter(|e| e.user_id == user)
            .cloned()
            .collect();
        v.sort_by_key(|e| (e.occurred_at, e.id));
        Ok(v)
    }

    async fn month_amounts(&self, user: UserId, zone: &str) -> RepoResult<Vec<app::MonthAmounts>> {
        let zone = app::time_zone::parse_zone(zone).unwrap_or_else(app::time_zone::Tz::utc);
        let events = ProgressRepo::by_user(self, user).await?;
        let s = self.state();
        let durations: HashMap<SessionId, u64> = s
            .sessions
            .values()
            .filter(|x| x.owner == user)
            .map(|x| (x.id, u64::from(x.duration_minutes.unwrap_or(0))))
            .collect();
        let entries: Vec<LibraryEntry> = s
            .library
            .values()
            .filter(|e| e.user_id == user)
            .cloned()
            .collect();
        Ok(app::month_amounts(
            &s.catalog, &events, &entries, &durations, &zone,
        ))
    }

    async fn window_amounts(
        &self,
        user: UserId,
        from: domain::Timestamp,
        to: domain::Timestamp,
    ) -> RepoResult<Vec<app::KindAmounts>> {
        let events = ProgressRepo::by_user(self, user).await?;
        let s = self.state();
        let durations: HashMap<SessionId, u64> = s
            .sessions
            .values()
            .filter(|x| x.owner == user)
            .map(|x| (x.id, u64::from(x.duration_minutes.unwrap_or(0))))
            .collect();
        let entries: Vec<LibraryEntry> = s
            .library
            .values()
            .filter(|e| e.user_id == user)
            .cloned()
            .collect();
        Ok(app::window_amounts(
            &s.catalog, &events, &entries, &durations, from, to,
        ))
    }

    async fn language_counts(&self, user: UserId) -> RepoResult<Vec<(Option<String>, u64, u64)>> {
        let s = self.state();
        let mine: Vec<ProgressEvent> = s
            .progress
            .iter()
            .filter(|e| e.user_id == user)
            .cloned()
            .collect();
        let mut per: std::collections::BTreeMap<(bool, Option<String>), (u64, u64)> =
            std::collections::BTreeMap::new();
        for e in domain::progress::effective(&mine) {
            let slot = per
                .entry((e.language.is_none(), e.language.clone()))
                .or_default();
            match e.progress {
                domain::progress::Progress::Episode { .. } => slot.0 += 1,
                domain::progress::Progress::Finished => slot.1 += 1,
                _ => {}
            }
        }
        Ok(per
            .into_iter()
            .filter(|(_, (a, b))| a + b > 0)
            .map(|((_, l), (a, b))| (l, a, b))
            .collect())
    }

    async fn for_items(&self, user: UserId, items: &[ItemId]) -> RepoResult<Vec<ProgressEvent>> {
        let mut v = ProgressRepo::by_user(self, user).await?;
        v.retain(|e| items.contains(&e.item_id));
        Ok(v)
    }

    async fn recent(&self, user: UserId, w: &HistoryWindow) -> RepoResult<Vec<ProgressEvent>> {
        let all = ProgressRepo::by_user(self, user).await?;
        let s = self.state();
        let mut v: Vec<ProgressEvent> = domain::progress::effective(&all)
            .into_iter()
            .filter(|e| w.before.is_none_or(|b| (e.occurred_at, e.id.0) < b))
            .filter(|e| w.since.is_none_or(|t| e.occurred_at >= t))
            .filter(|e| {
                w.kinds.is_empty()
                    || s.catalog
                        .get(&e.item_id)
                        .is_some_and(|i| w.kinds.contains(&i.kind))
            })
            .cloned()
            .collect();
        v.sort_by_key(|e| std::cmp::Reverse((e.occurred_at, e.id.0)));
        v.truncate(w.limit as usize);
        Ok(v)
    }
}

#[async_trait]
impl ReviewRepo for MemStore {
    async fn upsert(&self, r: &Review) -> RepoResult<()> {
        self.state().reviews.insert(r.id, r.clone());
        Ok(())
    }

    async fn get(&self, user: UserId, item: ItemId) -> RepoResult<Option<Review>> {
        Ok(self
            .state()
            .reviews
            .values()
            .find(|r| r.user_id == user && r.item_id == item)
            .cloned())
    }

    async fn delete(&self, id: ReviewId) -> RepoResult<()> {
        self.state().reviews.remove(&id);
        Ok(())
    }

    async fn for_item(&self, item: ItemId) -> RepoResult<Vec<Review>> {
        Ok(self
            .state()
            .reviews
            .values()
            .filter(|r| r.item_id == item)
            .cloned()
            .collect())
    }
}

#[async_trait]
impl ListRepo for MemStore {
    async fn insert(&self, l: &List) -> RepoResult<()> {
        self.state().lists.insert(l.id, l.clone());
        Ok(())
    }

    async fn get(&self, id: ListId) -> RepoResult<Option<List>> {
        Ok(self.state().lists.get(&id).cloned())
    }

    async fn update(&self, l: &List) -> RepoResult<()> {
        self.state().lists.insert(l.id, l.clone());
        Ok(())
    }

    async fn delete(&self, id: ListId) -> RepoResult<()> {
        self.state().lists.remove(&id);
        Ok(())
    }

    async fn by_owner(&self, owner: UserId) -> RepoResult<Vec<List>> {
        Ok(self
            .state()
            .lists
            .values()
            .filter(|l| l.owner == owner)
            .cloned()
            .collect())
    }

    async fn by_share_token(&self, token: &str) -> RepoResult<Option<List>> {
        Ok(self
            .state()
            .lists
            .values()
            .find(|l| matches!(&l.visibility, Visibility::Link { token: t } if t == token))
            .cloned())
    }

    async fn instance_visible(&self) -> RepoResult<Vec<List>> {
        Ok(self
            .state()
            .lists
            .values()
            .filter(|l| l.visibility == Visibility::Instance)
            .cloned()
            .collect())
    }
}

#[async_trait]
impl SessionRepo for MemStore {
    async fn insert(&self, s: &Session) -> RepoResult<()> {
        if self.state().fail_session_once.remove(&s.id) {
            return Err(RepoError::Backend("injected failure".into()));
        }
        self.state().sessions.insert(s.id, s.clone());
        Ok(())
    }

    async fn get(&self, id: SessionId) -> RepoResult<Option<Session>> {
        self.state().single_reads += 1;
        Ok(self.state().sessions.get(&id).cloned())
    }

    async fn get_many(&self, ids: &[SessionId]) -> RepoResult<Vec<Session>> {
        let s = self.state();
        Ok(ids
            .iter()
            .filter_map(|id| s.sessions.get(id).cloned())
            .collect())
    }

    async fn update(&self, s: &Session) -> RepoResult<()> {
        self.state().sessions.insert(s.id, s.clone());
        Ok(())
    }

    async fn delete(&self, id: SessionId) -> RepoResult<()> {
        if self.state().fail_session_once.remove(&id) {
            return Err(RepoError::Backend("injected failure".into()));
        }
        self.state().sessions.remove(&id);
        Ok(())
    }

    async fn by_event(&self, event: domain::ids::EventId) -> RepoResult<Option<Session>> {
        Ok(self
            .state()
            .sessions
            .values()
            .find(|s| s.event_id == Some(event))
            .cloned())
    }

    async fn copies_of(&self, original: SessionId) -> RepoResult<Vec<Session>> {
        Ok(self
            .state()
            .sessions
            .values()
            .filter(|s| s.copied_from == Some(original))
            .cloned()
            .collect())
    }

    async fn by_owner(&self, owner: UserId) -> RepoResult<Vec<Session>> {
        Ok(self
            .state()
            .sessions
            .values()
            .filter(|s| s.owner == owner)
            .cloned()
            .collect())
    }

    async fn with_participants(&self, companions: &[CompanionId]) -> RepoResult<Vec<Session>> {
        Ok(self
            .state()
            .sessions
            .values()
            .filter(|s| {
                s.participants
                    .iter()
                    .any(|p| companions.contains(&p.companion_id))
            })
            .cloned()
            .collect())
    }

    async fn by_owner_window(&self, owner: UserId, w: &HistoryWindow) -> RepoResult<Vec<Session>> {
        let all = SessionRepo::by_owner(self, owner).await?;
        Ok(self.session_window(all, w))
    }

    async fn with_participants_window(
        &self,
        companions: &[CompanionId],
        w: &HistoryWindow,
    ) -> RepoResult<Vec<Session>> {
        let all = self.with_participants(companions).await?;
        Ok(self.session_window(all, w))
    }
}

#[async_trait]
impl EditionRepo for MemStore {
    async fn release_id(&self, edition: EditionId, id: &ExternalId) -> RepoResult<()> {
        if let Some(e) = self.state().editions.get_mut(&edition) {
            e.external_ids.retain(|x| x != id);
        }
        Ok(())
    }

    async fn get(&self, id: EditionId) -> RepoResult<Option<Edition>> {
        Ok(self.state().editions.get(&id).cloned())
    }

    async fn get_many(&self, ids: &[EditionId]) -> RepoResult<Vec<Edition>> {
        let s = self.state();
        Ok(ids
            .iter()
            .filter_map(|i| s.editions.get(i).cloned())
            .collect())
    }

    async fn by_external_id(&self, id: &ExternalId) -> RepoResult<Option<Edition>> {
        Ok(self
            .state()
            .editions
            .values()
            .find(|e| e.external_ids.contains(id))
            .cloned())
    }

    async fn for_item(&self, item: ItemId) -> RepoResult<Vec<Edition>> {
        let mut out: Vec<Edition> = self
            .state()
            .editions
            .values()
            .filter(|e| e.item_id == item)
            .cloned()
            .collect();
        out.sort_by_key(|e| e.id);
        Ok(out)
    }

    async fn insert_new(&self, edition: &Edition) -> RepoResult<Option<EditionId>> {
        let mut s = self.state();
        if let Some(owner) = s.editions.values().find(|e| {
            e.external_ids
                .iter()
                .any(|x| edition.external_ids.contains(x))
        }) {
            return Ok(Some(owner.id));
        }
        s.editions.insert(edition.id, edition.clone());
        Ok(None)
    }

    async fn update(&self, edition: &Edition) -> RepoResult<()> {
        let mut s = self.state();
        let taken: Vec<ExternalId> = s
            .editions
            .values()
            .filter(|e| e.id != edition.id)
            .flat_map(|e| e.external_ids.iter().cloned())
            .collect();
        let Some(stored) = s.editions.get_mut(&edition.id) else {
            return Ok(());
        };
        let mut ids = stored.external_ids.clone();
        for x in &edition.external_ids {
            if !ids.contains(x) && !taken.contains(x) {
                ids.push(x.clone());
            }
        }
        *stored = Edition {
            external_ids: ids,
            ..edition.clone()
        };
        Ok(())
    }
}

impl MemStore {
    /// `sessions` in the window `w`, newest first by `(started_at, id)`.
    fn session_window(&self, sessions: Vec<Session>, w: &HistoryWindow) -> Vec<Session> {
        let s = self.state();
        let mut v: Vec<Session> = sessions
            .into_iter()
            .filter(|x| w.before.is_none_or(|b| (x.started_at, x.id.0) < b))
            .filter(|x| w.since.is_none_or(|t| x.started_at >= t))
            .filter(|x| {
                w.kinds.is_empty()
                    || s.catalog
                        .get(&x.item_id)
                        .is_some_and(|i| w.kinds.contains(&i.kind))
            })
            .collect();
        v.sort_by_key(|x| std::cmp::Reverse((x.started_at, x.id.0)));
        v.truncate(w.limit as usize);
        v
    }
}

// ---------------------------------------------------------------- library queries

fn facet_matches(item: &CatalogItem, attr: &str, value: &str) -> bool {
    let text = |v: &serde_json::Value| match v {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    match item.attributes.get(attr) {
        Some(serde_json::Value::Array(a)) => a.iter().any(|v| text(v) == value),
        Some(v) => text(v) == value,
        None => false,
    }
}

impl State {
    fn effective_for(&self, user: UserId, item: ItemId) -> Vec<&ProgressEvent> {
        let all: Vec<ProgressEvent> = self
            .progress
            .iter()
            .filter(|e| e.user_id == user && e.item_id == item)
            .cloned()
            .collect();
        let live: std::collections::HashSet<_> = domain::progress::effective(&all)
            .into_iter()
            .map(|e| e.id)
            .collect();
        self.progress
            .iter()
            .filter(|e| live.contains(&e.id))
            .collect()
    }

    fn hit_matches(&self, e: &LibraryEntry, f: &LibraryFilter) -> bool {
        let tags: Vec<String> = self
            .tags
            .get(&e.id)
            .map(|t| t.iter().map(|x| domain::tag::tag_key(x)).collect())
            .unwrap_or_default();
        let item = self.catalog.get(&e.item_id);
        (f.kinds.is_empty() || f.kinds.contains(&e.kind))
            && (f.statuses.is_empty() || f.statuses.contains(&e.status.value))
            && f.tags.iter().all(|t| tags.contains(t))
            && f.facets
                .iter()
                .all(|(k, v)| item.is_some_and(|i| facet_matches(i, k, v)))
            && f.items.as_ref().is_none_or(|ids| ids.contains(&e.item_id))
    }
}

fn sort_key(s: &State, h: &LibraryHit, sort: LibrarySort) -> SortValue {
    let item = s.catalog.get(&h.entry.item_id);
    match sort {
        LibrarySort::LastActivity => SortValue::Time(h.last_activity),
        LibrarySort::Added => SortValue::Time(h.entry.added_at),
        LibrarySort::Year => SortValue::Int(item.and_then(|i| i.year).map(i64::from)),
        LibrarySort::Rating => SortValue::Int(h.entry.rating.value.map(|r| i64::from(r.value()))),
        LibrarySort::Plays => SortValue::Int(Some(
            i64::try_from(
                s.effective_for(h.entry.user_id, h.entry.item_id)
                    .iter()
                    .filter(|e| matches!(e.progress, domain::progress::Progress::Session { .. }))
                    .count(),
            )
            .unwrap_or(i64::MAX),
        )),
        LibrarySort::Title => {
            SortValue::Text(item.map_or_else(String::new, |i| i.title.to_lowercase()))
        }
    }
}

/// The library order: keys in the chosen direction, then the entry id in the same direction;
/// a missing number (no year, no rating) sorts last in both directions.
fn order(
    a: &SortValue,
    a_id: EntryId,
    b: &SortValue,
    b_id: EntryId,
    descending: bool,
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let dir = |o: Ordering| if descending { o.reverse() } else { o };
    let keys = match (a, b) {
        (SortValue::Int(None), SortValue::Int(Some(_))) => return Ordering::Greater,
        (SortValue::Int(Some(_)), SortValue::Int(None)) => return Ordering::Less,
        (SortValue::Int(x), SortValue::Int(y)) => x.cmp(y),
        (SortValue::Text(x), SortValue::Text(y)) => x.cmp(y),
        (SortValue::Time(x), SortValue::Time(y)) => x.cmp(y),
        _ => Ordering::Equal,
    };
    dir(keys.then_with(|| a_id.cmp(&b_id)))
}

/// A date attribute of an item (`release_date`, else `published`).
fn release_date_of(item: &CatalogItem) -> Option<chrono::NaiveDate> {
    ["release_date", "published"].iter().find_map(|k| {
        item.attributes
            .get(*k)
            .and_then(|v| v.as_str())
            .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
    })
}

impl State {
    /// `(item, library status)` of what `user` tracks (see [`app::ports::PlanRepo`]).
    fn tracked(&self, user: UserId) -> Vec<(ItemId, Option<Status>)> {
        let mut out: Vec<(ItemId, Option<Status>)> = self
            .library
            .values()
            .filter(|e| e.user_id == user && e.status.value.as_str() != Status::DROPPED)
            .map(|e| (e.item_id, Some(e.status.value.clone())))
            .collect();
        for l in self.lists.values().filter(|l| l.owner == user) {
            for i in &l.items {
                let in_library = self
                    .library
                    .values()
                    .any(|e| e.user_id == user && e.item_id == i.item_id);
                if !in_library && !out.iter().any(|(id, _)| *id == i.item_id) {
                    out.push((i.item_id, None));
                }
            }
        }
        out
    }

    fn tracked_by_anybody(&self, item: ItemId) -> bool {
        self.library
            .values()
            .any(|e| e.item_id == item && e.status.value.as_str() != Status::DROPPED)
            || self
                .lists
                .values()
                .any(|l| l.items.iter().any(|i| i.item_id == item))
    }
}

#[async_trait]
impl app::ports::PlanRepo for MemStore {
    async fn releases(
        &self,
        user: UserId,
        from: chrono::NaiveDate,
        to: chrono::NaiveDate,
    ) -> RepoResult<Vec<app::ports::ReleaseRow>> {
        use app::ports::{ReleaseRow, ReleaseWhat};
        let s = self.state();
        let within = |d: chrono::NaiveDate| d >= from && d <= to;
        let mut out = Vec::new();
        for (item_id, status) in s.tracked(user) {
            let Some(item) = s.catalog.get(&item_id) else {
                continue;
            };
            let seasons = s.episodes.get(&item_id);
            for season in seasons.into_iter().flat_map(|m| m.values()) {
                for e in &season.episodes {
                    if let Some(d) = e.air_date.filter(|d| within(*d)) {
                        out.push(ReleaseRow {
                            item: item_id,
                            date: d,
                            what: ReleaseWhat::Episode {
                                season: e.season,
                                number: e.number,
                            },
                            status: status.clone(),
                        });
                    }
                }
            }
            if let Some(list) = item.attributes.get("seasons").and_then(|v| v.as_array()) {
                for x in list {
                    let number = x
                        .get("number")
                        .and_then(serde_json::Value::as_u64)
                        .and_then(|n| u32::try_from(n).ok());
                    let date = x
                        .get("air_date")
                        .and_then(|v| v.as_str())
                        .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
                    let (Some(number), Some(date)) = (number, date) else {
                        continue;
                    };
                    let dated = seasons
                        .and_then(|m| m.get(&number))
                        .is_some_and(|x| x.episodes.iter().any(|e| e.air_date.is_some()));
                    if within(date) && !dated {
                        out.push(ReleaseRow {
                            item: item_id,
                            date,
                            what: ReleaseWhat::Season { season: number },
                            status: status.clone(),
                        });
                    }
                }
            }
            if let Some(d) = release_date_of(item).filter(|d| within(*d)) {
                out.push(ReleaseRow {
                    item: item_id,
                    date: d,
                    what: ReleaseWhat::Item,
                    status: status.clone(),
                });
            }
        }
        out.sort_by_key(|r| (r.date, r.item, r.what));
        Ok(out)
    }

    async fn dates_to_refresh(
        &self,
        today: chrono::NaiveDate,
        fetched_before: domain::Timestamp,
        limit: u32,
    ) -> RepoResult<Vec<ItemId>> {
        let s = self.state();
        let mut due: Vec<&CatalogItem> = s
            .catalog
            .values()
            .filter(|c| c.fetched_at.is_none_or(|f| f < fetched_before))
            .filter(|c| !c.external_ids.is_empty() && s.tracked_by_anybody(c.id))
            .filter(|c| match c.kind.as_str() {
                "show" => c
                    .attributes
                    .get("airing_status")
                    .and_then(|v| v.as_str())
                    .is_some_and(|a| !matches!(a, "ended" | "canceled" | "cancelled")),
                "movie" => c
                    .attributes
                    .get("release_date")
                    .and_then(|v| v.as_str())
                    .is_none_or(|d| d >= today.format("%Y-%m-%d").to_string().as_str()),
                _ => false,
            })
            .collect();
        due.sort_by_key(|c| (c.fetched_at, c.id));
        Ok(due.into_iter().take(limit as usize).map(|c| c.id).collect())
    }

    async fn users_tracking(&self, item: ItemId) -> RepoResult<Vec<UserId>> {
        let s = self.state();
        let mut users: Vec<UserId> = s
            .users
            .keys()
            .copied()
            .filter(|u| s.tracked(*u).iter().any(|(i, _)| *i == item))
            .collect();
        users.sort();
        Ok(users)
    }

    async fn moved_release_dates(
        &self,
    ) -> RepoResult<Vec<(ItemId, chrono::NaiveDate, chrono::NaiveDate)>> {
        let s = self.state();
        let mut out: Vec<_> = s
            .release_seen
            .iter()
            .filter_map(|(id, seen)| {
                let now = s
                    .catalog
                    .get(id)?
                    .attributes
                    .get("release_date")?
                    .as_str()
                    .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())?;
                (now != *seen).then_some((*id, *seen, now))
            })
            .collect();
        out.sort();
        Ok(out)
    }

    async fn see_release_dates(
        &self,
        today: chrono::NaiveDate,
        _at: domain::Timestamp,
    ) -> RepoResult<u64> {
        let mut s = self.state();
        let dated: Vec<(ItemId, chrono::NaiveDate)> = s
            .catalog
            .values()
            .filter_map(|c| {
                let d = c
                    .attributes
                    .get("release_date")?
                    .as_str()
                    .and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())?;
                (d >= today && s.tracked_by_anybody(c.id)).then_some((c.id, d))
            })
            .collect();
        let mut written = 0;
        for (id, d) in dated {
            if s.release_seen.insert(id, d) != Some(d) {
                written += 1;
            }
        }
        s.release_seen
            .retain(|_, d| *d >= today - chrono::Duration::days(30));
        Ok(written)
    }

    async fn put_suggestions(
        &self,
        user: UserId,
        rows: &[app::ports::Suggestion],
    ) -> RepoResult<()> {
        let mut kept: Vec<app::ports::Suggestion> = Vec::new();
        for r in rows {
            if !kept.iter().any(|k| k.item == r.item) {
                kept.push(r.clone());
            }
        }
        self.state().suggestions.insert(user, kept);
        Ok(())
    }

    async fn suggestions(&self, user: UserId) -> RepoResult<Vec<app::ports::Suggestion>> {
        let mut rows = self
            .state()
            .suggestions
            .get(&user)
            .cloned()
            .unwrap_or_default();
        rows.sort_by_key(|r| (r.rank, r.item));
        Ok(rows)
    }

    async fn set_dismissed(
        &self,
        user: UserId,
        item: ItemId,
        dismissed: bool,
        at: domain::Timestamp,
    ) -> RepoResult<()> {
        let mut s = self.state();
        if dismissed {
            s.dismissals.entry((user, item)).or_insert(at);
        } else {
            s.dismissals.remove(&(user, item));
        }
        Ok(())
    }

    async fn dismissed(&self, user: UserId) -> RepoResult<Vec<ItemId>> {
        let s = self.state();
        let mut rows: Vec<(domain::Timestamp, ItemId)> = s
            .dismissals
            .iter()
            .filter(|((u, _), _)| *u == user)
            .map(|((_, i), at)| (*at, *i))
            .collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        Ok(rows.into_iter().map(|(_, i)| i).collect())
    }

    async fn set_calendar_feed(
        &self,
        user: UserId,
        token_hash: Option<&str>,
        at: domain::Timestamp,
    ) -> RepoResult<()> {
        let mut s = self.state();
        match token_hash {
            Some(h) => {
                s.calendar_feeds.insert(user, (h.to_string(), at));
            }
            None => {
                s.calendar_feeds.remove(&user);
            }
        }
        Ok(())
    }

    async fn calendar_feed_user(&self, token_hash: &str) -> RepoResult<Option<UserId>> {
        Ok(self
            .state()
            .calendar_feeds
            .iter()
            .find(|(_, (h, _))| h == token_hash)
            .map(|(u, _)| *u))
    }

    async fn calendar_feed_since(&self, user: UserId) -> RepoResult<Option<domain::Timestamp>> {
        Ok(self.state().calendar_feeds.get(&user).map(|(_, at)| *at))
    }
}

#[async_trait]
impl app::ports::SheetRepo for MemStore {
    async fn sheet(
        &self,
        id: domain::ids::ScoreSheetId,
    ) -> RepoResult<Option<domain::sheet::ScoreSheet>> {
        Ok(self.state().score_sheets.get(&id).cloned())
    }

    async fn sheets_of_item(&self, item: ItemId) -> RepoResult<Vec<domain::sheet::ScoreSheet>> {
        let mut v: Vec<_> = self
            .state()
            .score_sheets
            .values()
            .filter(|s| s.item_id == item)
            .cloned()
            .collect();
        v.sort_by_key(|s| (s.created_at, s.id));
        Ok(v)
    }

    async fn version(
        &self,
        id: domain::ids::ScoreSheetId,
        version: u32,
    ) -> RepoResult<Option<domain::sheet::SheetVersion>> {
        Ok(self.state().sheet_versions.get(&(id, version)).cloned())
    }

    async fn versions(
        &self,
        id: domain::ids::ScoreSheetId,
    ) -> RepoResult<Vec<domain::sheet::SheetVersion>> {
        Ok(self
            .state()
            .sheet_versions
            .range((id, 0)..=(id, u32::MAX))
            .map(|(_, v)| v.clone())
            .collect())
    }

    async fn put(
        &self,
        sheet: &domain::sheet::ScoreSheet,
        version: &domain::sheet::SheetVersion,
    ) -> RepoResult<()> {
        let mut s = self.state();
        let key = (version.sheet_id, version.version);
        if s.sheet_versions.get(&key).is_some_and(|v| v.used) {
            return Err(RepoError::Duplicate("the version is used".into()));
        }
        s.score_sheets.insert(sheet.id, sheet.clone());
        s.sheet_versions.insert(key, version.clone());
        Ok(())
    }

    async fn update_sheet(&self, sheet: &domain::sheet::ScoreSheet) -> RepoResult<()> {
        self.state().score_sheets.insert(sheet.id, sheet.clone());
        Ok(())
    }

    async fn mark_used(&self, id: domain::ids::ScoreSheetId, version: u32) -> RepoResult<()> {
        if let Some(v) = self.state().sheet_versions.get_mut(&(id, version)) {
            v.used = true;
        }
        Ok(())
    }

    async fn campaign(
        &self,
        id: domain::ids::CampaignId,
    ) -> RepoResult<Option<domain::sheet::Campaign>> {
        Ok(self.state().campaigns.get(&id).cloned())
    }

    async fn campaigns_of(&self, owner: UserId) -> RepoResult<Vec<domain::sheet::Campaign>> {
        let mut v: Vec<_> = self
            .state()
            .campaigns
            .values()
            .filter(|c| c.owner == owner)
            .cloned()
            .collect();
        v.sort_by_key(|c| (c.created_at, c.id));
        Ok(v)
    }

    async fn put_campaign(&self, c: &domain::sheet::Campaign) -> RepoResult<()> {
        self.state().campaigns.insert(c.id, c.clone());
        Ok(())
    }

    async fn delete_campaign(&self, id: domain::ids::CampaignId) -> RepoResult<()> {
        self.state().campaigns.remove(&id);
        Ok(())
    }
}
