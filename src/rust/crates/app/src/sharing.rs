//! Sharing with linked people (1.1.0, package C, docs/design/sharing.md): how a session
//! reaches the linked people in it (#19). The receiver decides per linked person (Q4): an
//! automatic copy with the full step (Q5), a shared row to copy by hand, or nothing. An
//! automatic copy follows an undo or delete of its original until the receiver changes it
//! (Q6); the sessions from before a link are offered once (Q7); every automatic copy is
//! announced with an Undo (Q8).

use std::collections::HashSet;

use domain::Timestamp;
use domain::catalog::CatalogItem;
use domain::companion::{Companion, Receive, ShareOffer};
use domain::ids::{CompanionId, SessionId, UserId};
use domain::kind::ProgressModel;
use domain::progress::{Progress, ProgressEvent};
use domain::session::{Participant, Session};
use domain::user::{Actor, User};

use crate::error::OptionExt;
use crate::ports::{Audience, Notification, Subject};
use crate::{App, AppError, AppResult};

/// An open offer of earlier sessions (design Q7), as the receiver sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct ShareOfferView {
    pub sharer: UserId,
    /// The sharer's display name.
    pub name: String,
    pub created_at: Timestamp,
    /// The sessions that can still be copied, newest first.
    pub sessions: Vec<Session>,
}

const fn actor_of(u: &User) -> Actor {
    Actor {
        user_id: u.id,
        role: u.role,
    }
}

/// How far apart two logs of the same step may be to be one evening (DEC-913): a household
/// logs at the start or the end of a movie or an evening of episodes, minutes to hours apart.
pub(crate) const JOIN_SECS: i64 = 3 * 3600;

/// How often one session can be copied again by hand after an undo of the copy.
const MAX_CLAIMS: u32 = 64;

/// Whether `a` and `b` are the same step of an item (a page in any edition).
fn same_step(a: &Progress, b: &Progress) -> bool {
    match (a, b) {
        (Progress::Finished, Progress::Finished) => true,
        (Progress::Episode { .. }, Progress::Episode { .. })
        | (Progress::Position { .. }, Progress::Position { .. }) => a == b,
        (
            Progress::Paged {
                page: p1,
                chapter: c1,
                volume: v1,
                ..
            },
            Progress::Paged {
                page: p2,
                chapter: c2,
                volume: v2,
                ..
            },
        ) => (p1, c1, v1) == (p2, c2, v2),
        _ => false,
    }
}

impl App {
    /// How `receiver` gets the sessions `sharer` logs with them: the choice on their entry for
    /// the sharer, else their default (Settings > Privacy).
    ///
    /// # Errors
    /// Unknown receiver, storage errors.
    pub async fn receive_choice(&self, receiver: UserId, sharer: UserId) -> AppResult<Receive> {
        let own = self.linked_entry(receiver, sharer).await?;
        Ok(match own.and_then(|c| c.receive) {
            Some(r) => r,
            None => self.user(receiver).await?.receive_default,
        })
    }

    /// The active entry in `owner`'s People that is linked to `user`, if any.
    pub(crate) async fn linked_entry(
        &self,
        owner: UserId,
        user: UserId,
    ) -> AppResult<Option<Companion>> {
        Ok(self
            .repos
            .companions
            .by_owner(owner)
            .await?
            .into_iter()
            .filter(|c| c.linked_user == Some(user) && !c.is_self && c.is_active())
            .min_by_key(|c| c.created_at))
    }

    /// The receive choice on one of the actor's linked entries; `None` follows the default.
    /// Switching to "Add automatically" offers the sessions from before (Q7).
    ///
    /// # Errors
    /// Not the actor's, not active, or not linked to an account.
    pub async fn set_receive(
        &self,
        actor: Actor,
        id: CompanionId,
        choice: Option<Receive>,
    ) -> AppResult<Companion> {
        let mut c = self.companion(actor, id).await?;
        c.ensure_active()?;
        let Some(sharer) = c.linked_user.filter(|_| !c.is_self) else {
            return Err(AppError::Conflict(
                "only an entry linked to an account receives sessions".into(),
            ));
        };
        let before = self.receive_choice(actor.user_id, sharer).await?;
        c.receive = choice;
        self.repos.companions.update(&c).await?;
        self.publish(crate::ports::AppEvent::entity_updated(
            "companion",
            c.id.0,
            vec![actor.user_id],
        ))
        .await;
        if before != Receive::Auto
            && self.receive_choice(actor.user_id, sharer).await? == Receive::Auto
        {
            self.make_offer(actor.user_id, sharer).await?;
        }
        Ok(c)
    }

    /// The default receive choice (Settings > Privacy). Each linked account it switches to
    /// "Add automatically" has its earlier sessions offered (Q7).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn set_receive_default(&self, actor: Actor, choice: Receive) -> AppResult<User> {
        let sharers = self.sharers_of(actor.user_id).await?;
        let mut before = Vec::with_capacity(sharers.len());
        for s in &sharers {
            before.push(self.receive_choice(actor.user_id, *s).await?);
        }
        let mut user = self.user(actor.user_id).await?;
        user.receive_default = choice;
        self.repos.users.update(&user).await?;
        for (s, was) in sharers.into_iter().zip(before) {
            if was != Receive::Auto && self.receive_choice(actor.user_id, s).await? == Receive::Auto
            {
                self.make_offer(actor.user_id, s).await?;
            }
        }
        Ok(user)
    }

    /// Accounts with an entry linked to `user` (they can log sessions with them).
    async fn sharers_of(&self, user: UserId) -> AppResult<Vec<UserId>> {
        let mut out: Vec<UserId> = Vec::new();
        for c in self.repos.companions.linked_to(user).await? {
            if c.owner != user && c.is_active() && !out.contains(&c.owner) {
                out.push(c.owner);
            }
        }
        Ok(out)
    }

    /// Accounts linked from `sharer`'s People (they can receive sessions from them).
    pub(crate) async fn receivers_of(&self, sharer: UserId) -> AppResult<Vec<UserId>> {
        let mut out: Vec<UserId> = Vec::new();
        for c in self.repos.companions.by_owner(sharer).await? {
            if let Some(u) = c.linked_user
                && u != sharer
                && !c.is_self
                && c.is_active()
                && !out.contains(&u)
            {
                out.push(u);
            }
        }
        Ok(out)
    }

    /// Send a newly logged session (or the people newly added to it, `only`) to the linked
    /// people in it, each the way they chose (Q4). A copy never travels on, and nothing
    /// leaves while the owner keeps sessions private. It never fails its caller: the owner's
    /// log stands whatever happens to a delivery, and a replay of the log delivers what a
    /// failure missed (R3-04).
    pub(crate) async fn deliver_session(
        &self,
        s: &Session,
        item: &CatalogItem,
        only: Option<&HashSet<UserId>>,
    ) -> AppResult<()> {
        if let Err(e) = self.try_deliver(s, item, only).await {
            tracing::warn!(error = %e, session = %s.id.0, "delivery failed");
        }
        Ok(())
    }

    async fn try_deliver(
        &self,
        s: &Session,
        item: &CatalogItem,
        only: Option<&HashSet<UserId>>,
    ) -> AppResult<()> {
        if s.copied_from.is_some() {
            return Ok(());
        }
        let owner = self.user(s.owner).await?;
        if !owner.share_sessions {
            return Ok(());
        }
        let mut receivers: Vec<UserId> = Vec::new();
        for p in &s.participants {
            if let Some(c) = self.repos.companions.get(p.companion_id).await?
                && let Some(u) = c.linked_user
                && u != s.owner
                && !receivers.contains(&u)
                && only.is_none_or(|o| o.contains(&u))
            {
                receivers.push(u);
            }
        }
        let mut ask = Vec::new();
        for u in receivers {
            match self.receive_choice(u, s.owner).await? {
                Receive::Auto => match self.auto_copy(u, s).await {
                    Ok(Some(copy)) => {
                        self.announce_copy(&copy, &owner, item).await;
                    }
                    Ok(None) => {}
                    // the owner's log stands whatever happens to a copy
                    Err(e) => {
                        tracing::warn!(error = %e, session = %s.id.0, "automatic copy failed");
                    }
                },
                Receive::Ask => ask.push(u),
                Receive::Hide => {}
            }
        }
        // one notice per title as its readers read it (L5, review X-2)
        let mut by_title: std::collections::BTreeMap<String, Vec<_>> =
            std::collections::BTreeMap::new();
        for u in ask {
            let title = self
                .reader_titles(u, [item.id])
                .await
                .ok()
                .and_then(|mut t| t.remove(&item.id))
                .unwrap_or_else(|| item.title.clone());
            by_title.entry(title).or_default().push(u);
        }
        for (title, users) in by_title {
            self.notify(
                Notification::new(
                    "social.session_shared",
                    Audience::Users(users),
                    format!("session:{}", s.id.0),
                )
                .arg("owner", owner.display_name.clone())
                .arg("title", title)
                .subject(Subject {
                    kind: Some(item.kind.to_string()),
                    item: Some(item.id),
                    ..Subject::default()
                })
                .link("/history"),
            )
            .await;
        }
        Ok(())
    }

    async fn announce_copy(&self, copy: &Session, owner: &User, item: &CatalogItem) {
        let title = self
            .reader_titles(copy.owner, [item.id])
            .await
            .ok()
            .and_then(|mut t| t.remove(&item.id))
            .unwrap_or_else(|| item.title.clone());
        self.notify(
            Notification::new(
                "social.session_copied",
                Audience::Users(vec![copy.owner]),
                format!("copy:{}", copy.id.0),
            )
            .arg("owner", owner.display_name.clone())
            .arg("title", title)
            .subject(Subject {
                kind: Some(item.kind.to_string()),
                item: Some(item.id),
                ..Subject::default()
            })
            .link("/history"),
        )
        .await;
    }

    /// Whether `user` has a progress event with the client op id `op` for `item` (a copy
    /// made once, perhaps undone since), and whether it was undone.
    async fn op_state(
        &self,
        user: UserId,
        item: domain::ids::ItemId,
        op: uuid::Uuid,
    ) -> AppResult<Option<bool>> {
        let history = self.repos.progress.for_item(user, item).await?;
        let Some(e) = history.iter().find(|e| e.client_op_id == Some(op)) else {
            return Ok(None);
        };
        Ok(Some(history.iter().any(
            |x| matches!(x.progress, Progress::Undo { event_id } if event_id == e.id),
        )))
    }

    /// The client op id of the `n`th step a copy logs: the copy's id first, then one per "Copy
    /// to my log" after an undo.
    fn copy_op(copy: SessionId, n: u32) -> uuid::Uuid {
        match n {
            0 => copy.0,
            1 => uuid::Uuid::new_v5(&copy.0, b"claim"),
            n => uuid::Uuid::new_v5(&copy.0, format!("claim:{n}").as_bytes()),
        }
    }

    /// Whether `op` is a step logged by the copy `copy` (not the receiver's own view that a
    /// copy joined, DEC-913).
    fn is_copy_op(copy: SessionId, op: uuid::Uuid) -> bool {
        (0..MAX_CLAIMS).any(|n| Self::copy_op(copy, n) == op)
    }

    /// The receiver's own live view of the step `p` within [`JOIN_SECS`] of `at` (both logged
    /// the same evening), the nearest one.
    async fn own_view_near(
        &self,
        actor: Actor,
        item: domain::ids::ItemId,
        p: &Progress,
        at: Timestamp,
    ) -> AppResult<Option<ProgressEvent>> {
        let history = self.repos.progress.for_item(actor.user_id, item).await?;
        let mut near: Vec<&ProgressEvent> = domain::progress::effective(&history)
            .into_iter()
            .filter(|e| {
                same_step(&e.progress, p) && (e.occurred_at - at).num_seconds().abs() <= JOIN_SECS
            })
            .collect();
        near.sort_by_key(|e| (e.occurred_at - at).num_seconds().abs());
        // a view the receiver logged, not the step of another copy (a sharer who logs the
        // step twice counts it twice for both)
        for e in near {
            let copy_step = match self.repos.sessions.by_event(e.id).await? {
                Some(s) if s.copied_from.is_some() => {
                    e.client_op_id.is_some_and(|op| Self::is_copy_op(s.id, op))
                }
                _ => false,
            };
            if !copy_step {
                return Ok(Some(e.clone()));
            }
        }
        Ok(None)
    }

    /// The automatic copy of `s` for `receiver`, unless there is one, there was one (the
    /// receiver undid or deleted it: it never comes back by itself), or `s` is a copy of the
    /// receiver's own session.
    async fn auto_copy(&self, receiver: UserId, s: &Session) -> AppResult<Option<Session>> {
        let copy_id = Self::copy_id(s.id, receiver);
        // a copy whose step is logged but whose session is missing (a failure between the
        // two, R3-04) is completed; one the receiver undid never comes back
        if self.repos.sessions.get(copy_id).await?.is_some()
            || self.op_state(receiver, s.item_id, copy_id.0).await? == Some(true)
            || !self
                .copies_of_own(receiver, &[(s.id, s.owner, s.started_at)])
                .await?
                .is_empty()
        {
            return Ok(None);
        }
        let actor = actor_of(&self.user(receiver).await?);
        let copy = self.write_copy(actor, s, false, copy_id.0).await?;
        // the receiver's own view of that evening has a session already: nothing to add
        Ok((copy.id == copy_id).then_some(copy))
    }

    /// Write the actor's copy of `s` (by hand when `kept`): the actor's own entry carries the
    /// score and result of the participant that stood for them, the owner goes along as the
    /// actor's entry for them (DEC-867), and the step is logged for the actor at the time of
    /// the original with the client op id `op` (an episode, a page, a finish, the play; a
    /// session before 1.1.0 without a step logs a finish for a single item and else only adds
    /// the item). The step counts as the actor's own: a view logged on another evening counts
    /// once more, and one dated before a running rewatch run is stored outside the run (like an
    /// import, DEC-591); a page is a page of the actor's edition (DEC-914). When the actor logged the same step within [`JOIN_SECS`] of the
    /// original, the copy joins that view instead of logging another (DEC-913); when that view
    /// has a session already, that session is the answer and no copy is written. Notes,
    /// location and the other people stay with the owner (Q5).
    pub(crate) async fn write_copy(
        &self,
        actor: Actor,
        s: &Session,
        kept: bool,
        op: uuid::Uuid,
    ) -> AppResult<Session> {
        let copy_id = Self::copy_id(s.id, actor.user_id);
        let me = self.user(actor.user_id).await?;
        let mine = self.companion_ids_representing(actor).await?;
        let mut participant = s
            .participants
            .iter()
            .find(|p| mine.contains(&p.companion_id))
            .cloned()
            .found("participant")?;
        let theirs_id = participant.companion_id;
        participant.companion_id = me.self_companion;
        let mut participants = vec![participant];
        let mut renames = vec![(theirs_id, me.self_companion)];
        if let Some(entry) = self.linked_entry(actor.user_id, s.owner).await? {
            let owner_self = self.user(s.owner).await?.self_companion;
            let mut theirs = s
                .participants
                .iter()
                .find(|p| p.companion_id == owner_self)
                .cloned()
                .unwrap_or_else(|| Participant::new(entry.id));
            renames.push((theirs.companion_id, entry.id));
            theirs.companion_id = entry.id;
            participants.push(theirs);
        }
        let kind = self.kind(&self.catalog_item(s.item_id).await?.kind)?;
        let mut progress = match kind.progress_model {
            ProgressModel::Sessions => Some(Progress::Session {
                session_id: copy_id,
            }),
            ProgressModel::Single => Some(s.progress.clone().unwrap_or(Progress::Finished)),
            _ => s.progress.clone(),
        };
        // a page is a page of the receiver's edition, none while their entry names none
        // (DEC-914): pages count between pages of one edition
        if let Some(Progress::Paged { edition, .. }) = progress.as_mut() {
            *edition = self
                .repos
                .library
                .get(actor.user_id, s.item_id)
                .await?
                .and_then(|e| e.edition);
        }
        let mut copy = Session {
            id: copy_id,
            owner: actor.user_id,
            item_id: s.item_id,
            started_at: s.started_at,
            duration_minutes: s.duration_minutes,
            location: None,
            notes: None,
            participants,
            coop_outcome: s.coop_outcome,
            incomplete: s.incomplete,
            // the group is the owner's, not the copier's
            game_group_id: None,
            progress: progress.clone(),
            event_id: None,
            copied_from: Some(s.id),
            copy_kept: kept,
            sheet: s.sheet.as_ref().map(|x| copied_sheet(x, &renames)),
        };
        copy.validate()?;
        if let Some(p) = progress {
            // the receiver logged the same step that evening: the copy joins that view
            if let Some(own) = self
                .own_view_near(actor, s.item_id, &p, s.started_at)
                .await?
            {
                if let Some(theirs) = self.repos.sessions.by_event(own.id).await? {
                    return Ok(theirs);
                }
                copy.progress = Some(own.progress.clone());
                copy.event_id = Some(own.id);
            } else {
                let e = self
                    .copy_progress(actor, s.item_id, p, s.started_at, op)
                    .await?;
                copy.event_id = Some(e.id);
            }
        } else {
            self.add_to_library(actor, s.item_id, None).await?;
        }
        self.repos.sessions.insert(&copy).await?;
        self.publish_session(&copy).await?;
        Ok(copy)
    }

    /// "Copy to my log" ([`App::claim_session`]): the copy by hand, or the automatic copy made
    /// the actor's for good. After an undone automatic copy the step is logged again under a
    /// new client op id.
    pub(crate) async fn claim_copy(&self, actor: Actor, s: &Session) -> AppResult<Session> {
        let copy_id = Self::copy_id(s.id, actor.user_id);
        if let Some(mut existing) = self.repos.sessions.get(copy_id).await? {
            if existing.owner == actor.user_id && !existing.copy_kept {
                existing.copy_kept = true;
                self.repos.sessions.update(&existing).await?;
                self.publish_session(&existing).await?;
            }
            return Ok(existing);
        }
        // the first op id of the series that was never undone (R3-06): a used one answers its
        // stored event, which may be undone
        let history = self
            .repos
            .progress
            .for_item(actor.user_id, s.item_id)
            .await?;
        let undone: HashSet<domain::ids::EventId> = history
            .iter()
            .filter_map(|e| match e.progress {
                Progress::Undo { event_id } => Some(event_id),
                _ => None,
            })
            .collect();
        let op = (0..MAX_CLAIMS)
            .map(|n| Self::copy_op(copy_id, n))
            .find(|op| {
                !history
                    .iter()
                    .any(|e| e.client_op_id == Some(*op) && undone.contains(&e.id))
            })
            .ok_or_else(|| {
                AppError::Conflict("the session was copied and undone too often".into())
            })?;
        self.write_copy(actor, s, true, op).await
    }

    /// The original `s` was undone or deleted: its automatic copies the receivers did not
    /// change go with it (Q6), their steps undone.
    pub(crate) async fn withdraw_copies(&self, s: &Session) -> AppResult<()> {
        for copy in self.repos.sessions.copies_of(s.id).await? {
            if copy.copy_kept || copy.owner == s.owner {
                continue;
            }
            let Some(user) = self.user_opt(copy.owner).await? else {
                continue;
            };
            self.remove_copy(actor_of(&user), &copy).await?;
        }
        Ok(())
    }

    /// Undo the step of a copy (when it is not undone yet) and delete the copy.
    async fn remove_copy(&self, actor: Actor, copy: &Session) -> AppResult<()> {
        if let Some(id) = copy.event_id
            && let Some(e) = self.repos.progress.get(id).await?
            && e.user_id == actor.user_id
            && e.client_op_id
                .is_some_and(|op| Self::is_copy_op(copy.id, op))
        {
            self.append_undo(actor, &e).await?;
        }
        self.repos.sessions.delete(copy.id).await?;
        self.publish_session(copy).await
    }

    /// The receiver takes back a copy of somebody else's session (the Undo of the inbox
    /// notice): its step is undone and the copy deleted, whenever. It does not come back by
    /// itself (a later change of the original sends nothing again); "Copy to my log" can
    /// still copy it by hand. A copy already gone is fine.
    ///
    /// # Errors
    /// Another person's session, or a session that is not a copy.
    pub async fn undo_copy(&self, actor: Actor, id: SessionId) -> AppResult<()> {
        let Some(copy) = self.repos.sessions.get(id).await? else {
            return Ok(());
        };
        if copy.owner != actor.user_id {
            return Err(AppError::NotFound("session"));
        }
        if copy.copied_from.is_none() {
            return Err(AppError::Conflict("the session is not a copy".into()));
        }
        self.remove_copy(actor, &copy).await
    }

    /// Whether the actor's copy `id` of somebody else's session still exists (the inbox
    /// shows its Undo only then).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn copy_exists(&self, actor: Actor, id: SessionId) -> AppResult<bool> {
        Ok(self
            .repos
            .sessions
            .get(id)
            .await?
            .is_some_and(|s| s.owner == actor.user_id && s.copied_from.is_some()))
    }

    /// Offer `receiver` the sessions `sharer` logged with them before (Q7), when they now
    /// arrive automatically and there are any; announced in the inbox.
    pub(crate) async fn make_offer(&self, receiver: UserId, sharer: UserId) -> AppResult<()> {
        if self.receive_choice(receiver, sharer).await? != Receive::Auto {
            return Ok(());
        }
        let Some(owner) = self.user_opt(sharer).await?.filter(|u| u.share_sessions) else {
            return Ok(());
        };
        let now = self.now();
        let found = self.offer_candidates(receiver, sharer, now).await?;
        if found.is_empty() {
            return Ok(());
        }
        self.repos
            .users
            .put_share_offer(&ShareOffer {
                receiver,
                sharer,
                created_at: now,
            })
            .await?;
        self.notify(
            Notification::new(
                "social.share_offer",
                Audience::Users(vec![receiver]),
                format!("offer:{}:{}", sharer.0, now.timestamp_millis()),
            )
            .arg("owner", owner.display_name)
            .arg("count", found.len())
            .link("/people"),
        )
        .await;
        Ok(())
    }

    /// The sessions of `sharer` with `receiver` that started by `before` and that the
    /// receiver could still copy: not copies themselves, not copies of the receiver's own,
    /// never copied by the receiver (an undone copy stays undone). Newest first.
    async fn offer_candidates(
        &self,
        receiver: UserId,
        sharer: UserId,
        before: Timestamp,
    ) -> AppResult<Vec<Session>> {
        let actor = actor_of(&self.user(receiver).await?);
        let ids: Vec<CompanionId> = self
            .companion_ids_representing(actor)
            .await?
            .into_iter()
            .collect();
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let mut found = self.repos.sessions.with_participants(&ids).await?;
        found.retain(|s| s.owner == sharer && s.copied_from.is_none() && s.started_at <= before);
        let keys: Vec<_> = found
            .iter()
            .map(|s| (s.id, s.owner, s.started_at))
            .collect();
        let own = self.copies_of_own(receiver, &keys).await?;
        found.retain(|s| !own.contains(&s.id));
        // the copies and the receiver's steps in one read each, not per session (R3-07)
        let copies: Vec<SessionId> = found
            .iter()
            .map(|s| Self::copy_id(s.id, receiver))
            .collect();
        let made: HashSet<SessionId> = self
            .repos
            .sessions
            .get_many(&copies)
            .await?
            .into_iter()
            .map(|c| c.id)
            .collect();
        let ops: HashSet<uuid::Uuid> = self
            .repos
            .progress
            .by_user(receiver)
            .await?
            .into_iter()
            .filter_map(|e| e.client_op_id)
            .collect();
        let mut out: Vec<Session> = found
            .into_iter()
            .filter(|s| {
                let copy = Self::copy_id(s.id, receiver);
                !made.contains(&copy) && !ops.contains(&copy.0)
            })
            .collect();
        out.sort_by_key(|s| std::cmp::Reverse(s.started_at));
        Ok(out)
    }

    /// Whether `receiver` may get sessions of `sharer` now: the sharer shares them and the
    /// receiver did not choose "Don't show" (DEC-903).
    async fn receives_from(&self, receiver: UserId, sharer: UserId) -> AppResult<bool> {
        Ok(self
            .user_opt(sharer)
            .await?
            .is_some_and(|u| u.share_sessions)
            && self.receive_choice(receiver, sharer).await? != Receive::Hide)
    }

    /// The actor's open offers of earlier sessions (Q7) with what can still be copied; an
    /// offer whose sessions are all gone, or whose sharer stopped sharing, is not shown.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn share_offers(&self, actor: Actor) -> AppResult<Vec<ShareOfferView>> {
        let mut out = Vec::new();
        for o in self.repos.users.share_offers(actor.user_id).await? {
            let Some(sharer) = self.user_opt(o.sharer).await? else {
                continue;
            };
            if !self.receives_from(actor.user_id, o.sharer).await? {
                continue;
            }
            let sessions = self
                .offer_candidates(actor.user_id, o.sharer, o.created_at)
                .await?;
            if sessions.is_empty() {
                continue;
            }
            out.push(ShareOfferView {
                sharer: o.sharer,
                name: sharer.display_name,
                created_at: o.created_at,
                sessions,
            });
        }
        Ok(out)
    }

    /// Answer the offer of `sharer`'s earlier sessions: the ones in `sessions` (of those
    /// offered) are copied by hand, the rest stay as they are; the offer is closed. An empty
    /// list dismisses it. Answering a closed offer copies nothing.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn answer_share_offer(
        &self,
        actor: Actor,
        sharer: UserId,
        sessions: &[SessionId],
    ) -> AppResult<Vec<Session>> {
        let Some(offer) = self
            .repos
            .users
            .share_offers(actor.user_id)
            .await?
            .into_iter()
            .find(|o| o.sharer == sharer)
        else {
            return Ok(vec![]);
        };
        // while the sharer does not share (or the actor hides them) the offer copies nothing
        // and stays for later (R3-01, DEC-903)
        if !self.receives_from(actor.user_id, sharer).await? {
            return Ok(vec![]);
        }
        let mut copies = Vec::new();
        if !sessions.is_empty() {
            let offered = self
                .offer_candidates(actor.user_id, sharer, offer.created_at)
                .await?;
            let chosen: HashSet<SessionId> = sessions.iter().copied().collect();
            for s in offered.iter().filter(|s| chosen.contains(&s.id)) {
                let copy_id = Self::copy_id(s.id, actor.user_id);
                copies.push(self.write_copy(actor, s, true, copy_id.0).await?);
            }
        }
        self.repos
            .users
            .drop_share_offer(actor.user_id, sharer)
            .await?;
        Ok(copies)
    }

    /// Sharing was switched on again: every linked receiver who takes sessions automatically
    /// is offered what was logged meanwhile (nothing is copied without their answer).
    pub(crate) async fn offer_after_sharing_on(&self, sharer: UserId) -> AppResult<()> {
        for r in self.receivers_of(sharer).await? {
            self.make_offer(r, sharer).await?;
        }
        Ok(())
    }

    /// Of `theirs` (sessions others shared with `viewer`), those the viewer sees as shared
    /// rows: none of an owner they chose "Don't show" for, and of an owner whose sessions
    /// arrive automatically none that is in their log already (the copy is the row).
    pub(crate) async fn drop_received(
        &self,
        viewer: UserId,
        theirs: &mut Vec<Session>,
    ) -> AppResult<()> {
        let owners: HashSet<UserId> = theirs.iter().map(|s| s.owner).collect();
        let mut hide = HashSet::new();
        let mut auto = HashSet::new();
        for o in owners {
            match self.receive_choice(viewer, o).await? {
                Receive::Hide => {
                    hide.insert(o);
                }
                Receive::Auto => {
                    auto.insert(o);
                }
                Receive::Ask => {}
            }
        }
        theirs.retain(|s| !hide.contains(&s.owner));
        let ids: Vec<SessionId> = theirs
            .iter()
            .filter(|s| auto.contains(&s.owner))
            .map(|s| Self::copy_id(s.id, viewer))
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        let copied: HashSet<SessionId> = self
            .repos
            .sessions
            .get_many(&ids)
            .await?
            .into_iter()
            .filter(|c| c.owner == viewer)
            .filter_map(|c| c.copied_from)
            .collect();
        theirs.retain(|s| !(auto.contains(&s.owner) && copied.contains(&s.id)));
        Ok(())
    }

    /// The step of a copy, logged for its receiver (see [`App::write_copy`]).
    async fn copy_progress(
        &self,
        actor: Actor,
        item: domain::ids::ItemId,
        progress: Progress,
        at: Timestamp,
        op: uuid::Uuid,
    ) -> AppResult<ProgressEvent> {
        self.log_from(
            actor,
            item,
            (progress, Some(at), Some(op)),
            None,
            (crate::run_rules::Source::Import, Some(String::new())),
        )
        .await
    }
}

/// The sheet of a copy (S9, review I-1): the version, the table's values and the receiver's
/// own values, with the result as it was stored (never computed again: the copy lacks the
/// other players). `renames` maps the original's People entries to the copy's, the receiver
/// first.
fn copied_sheet(
    x: &domain::sheet::SessionSheet,
    renames: &[(domain::ids::CompanionId, domain::ids::CompanionId)],
) -> domain::sheet::SessionSheet {
    let key = |c: domain::ids::CompanionId| c.0.to_string();
    let mut inputs = x.inputs.clone();
    inputs.players.clear();
    let mut scored = x.scored.clone();
    scored.players.clear();
    scored.totals.clear();
    scored.winners.clear();
    for (n, (from, to)) in renames.iter().enumerate() {
        let (from, to) = (key(*from), key(*to));
        if n == 0 {
            if let Some(v) = x.inputs.players.get(&from) {
                inputs.players.insert(to.clone(), v.clone());
            }
            if let Some(p) = x.scored.players.get(&from) {
                scored.players.insert(to.clone(), p.clone());
            }
        }
        if let Some(t) = x.scored.totals.get(&from) {
            scored.totals.insert(to.clone(), *t);
        }
        if x.scored.winners.contains(&from) {
            scored.winners.push(to);
        }
    }
    domain::sheet::SessionSheet {
        sheet_id: x.sheet_id,
        version: x.version,
        inputs,
        scored,
    }
}
