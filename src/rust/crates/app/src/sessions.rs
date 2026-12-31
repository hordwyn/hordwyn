use std::collections::HashSet;

use domain::Timestamp;
use domain::ids::{CompanionId, ItemId, SessionId};
use domain::kind::ProgressModel;
use domain::progress::Progress;
use domain::session::{CoopOutcome, Participant, Session};
use domain::user::Actor;

use crate::error::OptionExt;
use crate::ports::AppEvent;
use crate::{App, AppError, AppResult};

/// Input for [`App::log_session`].
#[derive(Debug, Clone, PartialEq)]
pub struct NewSession {
    pub item_id: ItemId,
    pub started_at: Option<Timestamp>,
    pub duration_minutes: Option<u32>,
    pub location: Option<String>,
    pub notes: Option<String>,
    pub participants: Vec<Participant>,
    pub coop_outcome: Option<CoopOutcome>,
    pub incomplete: bool,
    pub client_op_id: Option<uuid::Uuid>,
    /// Logged as this game group of the actor (design.md 6.7).
    pub game_group: Option<domain::ids::GameGroupId>,
    /// What was consumed (issue #19, design Q1): the step of the view the session goes with.
    /// A play names itself; its progress is set by the log.
    pub progress: Option<Progress>,
    /// Scored with a sheet (#28): the server computes the totals and winners again.
    pub sheet: Option<crate::sheets::SheetInput>,
}

impl NewSession {
    #[must_use]
    pub fn new(item_id: ItemId, participants: Vec<Participant>) -> Self {
        Self {
            item_id,
            started_at: None,
            duration_minutes: None,
            location: None,
            notes: None,
            participants,
            coop_outcome: None,
            incomplete: false,
            client_op_id: None,
            game_group: None,
            progress: None,
            sheet: None,
        }
    }
}

/// The id of the session that a view "watched with" people logs for `user` with the client op
/// id `op` of its progress event (OT-22): the session's own op id is derived from the event's,
/// and [`App::log_session`] derives the session id from that and the user. Undo finds the
/// session of a view with it, and `cli sessions orphaned` the ones an Undo left behind.
#[must_use]
pub fn view_session_id(user: domain::ids::UserId, op: uuid::Uuid) -> SessionId {
    session_id_for(user, view_session_op(op))
}

fn view_session_op(op: uuid::Uuid) -> uuid::Uuid {
    let h = blake3::hash(&[op.as_bytes().as_slice(), b"session"].concat());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&h.as_bytes()[..16]);
    uuid::Uuid::from_bytes(bytes)
}

fn session_id_for(user: domain::ids::UserId, op: uuid::Uuid) -> SessionId {
    SessionId(uuid::Uuid::new_v5(&op, user.0.as_bytes()))
}

impl App {
    /// Log a view of `item_id` "watched with" the companions `with`: a session with the
    /// actor and them, then the progress event. The session's id is derived from the event's
    /// client op id ([`view_session_id`]); without one the server picks the op id, so Undo of
    /// the event always finds the session (OT-22). A replay of a view undone since answers
    /// the undone event and stores no session.
    ///
    /// # Errors
    /// As [`App::check_progress`], [`App::log_session`] and [`App::log_progress`].
    pub async fn log_view_with(
        &self,
        actor: Actor,
        item_id: ItemId,
        progress: Progress,
        occurred_at: Option<Timestamp>,
        client_op_id: Option<uuid::Uuid>,
        with: Vec<CompanionId>,
    ) -> AppResult<domain::progress::ProgressEvent> {
        self.log_view_with_in(
            actor,
            item_id,
            (progress, occurred_at, client_op_id),
            with,
            None,
        )
        .await
    }

    /// [`App::log_view_with`] with the language of the view (#22, [`App::log_progress_in`]).
    ///
    /// # Errors
    /// As [`App::log_view_with`].
    pub async fn log_view_with_in(
        &self,
        actor: Actor,
        item_id: ItemId,
        (progress, occurred_at, client_op_id): (Progress, Option<Timestamp>, Option<uuid::Uuid>),
        with: Vec<CompanionId>,
        language: Option<String>,
    ) -> AppResult<domain::progress::ProgressEvent> {
        let op = client_op_id.unwrap_or_else(|| self.uuid());
        if client_op_id.is_some()
            && let Some(e) = self
                .repos
                .progress
                .for_item(actor.user_id, item_id)
                .await?
                .into_iter()
                .find(|e| e.client_op_id == Some(op))
            && self.is_undone(actor, &e).await?
        {
            return Ok(e);
        }
        // the session is logged first: not for a view the log would refuse (a date before
        // the start of a running rewatch run, DEC-591)
        self.check_progress(actor, item_id, &progress, occurred_at, Some(op))
            .await?;
        let me = self.user(actor.user_id).await?;
        let mut participants = vec![Participant::new(me.self_companion)];
        participants.extend(with.into_iter().map(Participant::new));
        let mut session = NewSession::new(item_id, participants);
        session.started_at = occurred_at;
        session.progress = Some(progress.clone());
        // idempotency key of the session, derived from the event's (replays are no-ops)
        session.client_op_id = Some(view_session_op(op));
        let mut session = self.log_session(actor, session).await?;
        let event = self
            .log_progress_in(
                actor,
                item_id,
                (progress, occurred_at, Some(op)),
                None,
                language,
            )
            .await?;
        // the session knows its view (Q1): it was written before the event existed
        if session.event_id != Some(event.id) {
            session.event_id = Some(event.id);
            self.repos.sessions.update(&session).await?;
        }
        Ok(event)
    }

    /// The sessions of views "watched with" whose view was undone, which an Undo before
    /// 1.0.1 left behind (OT-22): per account, each session whose id is the
    /// [`view_session_id`] of an undone event of its owner for its item. With `apply` they
    /// are deleted (as Undo deletes them now). Plays are never among them (their Undo has
    /// always deleted the session).
    ///
    /// # Errors
    /// Store errors.
    pub async fn orphaned_view_sessions(&self, apply: bool) -> AppResult<Vec<Session>> {
        let mut found = Vec::new();
        for user in self.repos.users.list().await? {
            let events = self.repos.progress.by_user(user.id).await?;
            let undone: HashSet<domain::ids::EventId> = events
                .iter()
                .filter_map(|e| match e.progress {
                    Progress::Undo { event_id } => Some(event_id),
                    _ => None,
                })
                .collect();
            let gone: HashSet<(SessionId, ItemId)> = events
                .iter()
                .filter(|e| undone.contains(&e.id))
                .filter(|e| !matches!(e.progress, Progress::Session { .. }))
                .filter_map(|e| Some((view_session_id(user.id, e.client_op_id?), e.item_id)))
                .collect();
            if gone.is_empty() {
                continue;
            }
            for s in self.repos.sessions.by_owner(user.id).await? {
                if gone.contains(&(s.id, s.item_id)) {
                    found.push(s);
                }
            }
        }
        if apply {
            for s in &found {
                self.repos.sessions.delete(s.id).await?;
                self.publish_session(s).await?;
            }
        }
        Ok(found)
    }

    /// Log a session (play, gaming session, "watched with"). Participants must be active
    /// companions of the actor. For kinds with the `Sessions` progress model a progress event
    /// is appended as well.
    ///
    /// # Errors
    /// Unknown item, foreign or merged companions, duplicate participants.
    pub async fn log_session(&self, actor: Actor, new: NewSession) -> AppResult<Session> {
        Ok(self.log_session_event(actor, new).await?.0)
    }

    /// Log a play of a kind with the `Sessions` progress model and answer the session with
    /// its progress event (the item page offers Undo on it).
    ///
    /// # Errors
    /// As [`Self::log_session`]; a kind with another progress model is a model mismatch.
    pub async fn log_play(
        &self,
        actor: Actor,
        new: NewSession,
    ) -> AppResult<(Session, domain::progress::ProgressEvent)> {
        let item = self.catalog_item(new.item_id).await?;
        let model = self.kind(&item.kind)?.progress_model;
        if model != ProgressModel::Sessions {
            return Err(domain::DomainError::ProgressModelMismatch {
                model: model.as_str().into(),
                got: ProgressModel::Sessions.as_str().into(),
            }
            .into());
        }
        let (session, event) = self.log_session_event(actor, new).await?;
        let event = event.ok_or(AppError::NotFound("progress event"))?;
        Ok((session, event))
    }

    async fn log_session_event(
        &self,
        actor: Actor,
        new: NewSession,
    ) -> AppResult<(Session, Option<domain::progress::ProgressEvent>)> {
        let item = self.catalog_item(new.item_id).await?;
        let kind = self.kind(&item.kind)?;
        self.check_participants(actor, &new.participants).await?;
        if let Some(g) = new.game_group {
            self.own_game_group(actor, g).await?;
        }
        let mut new = new;
        let sheet = match new.sheet.take() {
            Some(input) if kind.progress_model == ProgressModel::Sessions => Some(
                self.apply_sheet(
                    new.item_id,
                    &input,
                    &mut new.participants,
                    &mut new.coop_outcome,
                )
                .await?,
            ),
            Some(_) => return Err(AppError::Conflict("only plays take a score sheet".into())),
            None => None,
        };
        let op = new.client_op_id;
        // the client op id is the idempotency key of the whole command: a replay names the
        // same session (UX1-3); the user id keeps the ids of two users apart
        let id = op.map_or_else(
            || SessionId(self.uuid()),
            |o| session_id_for(actor.user_id, o),
        );
        let session = Session {
            id,
            owner: actor.user_id,
            item_id: new.item_id,
            started_at: new.started_at.unwrap_or_else(|| self.now()),
            duration_minutes: new.duration_minutes,
            location: new.location,
            notes: new.notes,
            participants: new.participants,
            coop_outcome: new.coop_outcome,
            incomplete: new.incomplete,
            game_group_id: new.game_group,
            progress: if kind.progress_model == ProgressModel::Sessions {
                Some(Progress::Session { session_id: id })
            } else {
                new.progress
            },
            event_id: None,
            copied_from: None,
            copy_kept: false,
            sheet,
        };
        session.validate()?;
        let plays = kind.progress_model == ProgressModel::Sessions;
        let play_event = |s: &Session| {
            self.log_progress(
                actor,
                s.item_id,
                Progress::Session { session_id: s.id },
                Some(s.started_at),
                op,
            )
        };
        if op.is_some()
            && let Some(existing) = self.repos.sessions.get(id).await?
            && existing.owner == actor.user_id
        {
            let event = if plays {
                Some(play_event(&existing).await?)
            } else {
                None
            };
            // a replay delivers to the linked people a failure missed (R3-04); a copy made
            // already is not made again
            self.deliver_session(&existing, &item, None).await?;
            return Ok((existing, event));
        }
        let mut session = session;
        let event = if plays {
            // the event first: a replay of a play undone since (its session deleted) answers
            // the undone event and stores nothing
            let e = play_event(&session).await?;
            if op.is_some() && self.is_undone(actor, &e).await? {
                return Ok((session, Some(e)));
            }
            session.event_id = Some(e.id);
            Some(e)
        } else {
            self.add_to_library(actor, session.item_id, None).await?;
            None
        };
        self.repos.sessions.insert(&session).await?;
        self.publish_session(&session).await?;
        self.deliver_session(&session, &item, None).await?;
        Ok((session, event))
    }

    /// A session of a complete personal archive (#40, `library-export` version 2). `key` is
    /// the import's idempotency key of the session (derived from the exported session id):
    /// a play's id and its play event come from it, so a second import of the file finds
    /// the session and writes nothing. A view "watched with" people names its imported
    /// event (`view`): the session takes the id Undo of that view looks for
    /// ([`view_session_id`]) and knows its event. Nothing is delivered to linked people and
    /// no copy is made: an import restores the person's own log. Returns whether it was
    /// written.
    ///
    /// # Errors
    /// Unknown item, foreign or merged companions, duplicate participants; a view event of
    /// another person or item.
    pub async fn import_session(
        &self,
        actor: Actor,
        key: uuid::Uuid,
        new: NewSession,
        view: Option<&domain::progress::ProgressEvent>,
        sheet: Option<domain::sheet::SessionSheet>,
    ) -> AppResult<bool> {
        let item = self.catalog_item(new.item_id).await?;
        let plays = self.kind(&item.kind)?.progress_model == ProgressModel::Sessions;
        self.check_participants(actor, &new.participants).await?;
        let view = view.filter(|_| !plays);
        if let Some(e) = view
            && (e.user_id != actor.user_id || e.item_id != new.item_id)
        {
            return Err(AppError::NotFound("progress event"));
        }
        let id = match view.and_then(|e| e.client_op_id) {
            Some(op) => view_session_id(actor.user_id, op),
            None => session_id_for(actor.user_id, key),
        };
        if self.repos.sessions.get(id).await?.is_some() {
            return Ok(false);
        }
        let started_at = new.started_at.unwrap_or_else(|| self.now());
        let mut session = Session {
            id,
            owner: actor.user_id,
            item_id: new.item_id,
            started_at,
            duration_minutes: new.duration_minutes,
            location: new.location,
            notes: new.notes,
            participants: new.participants,
            coop_outcome: new.coop_outcome,
            incomplete: new.incomplete,
            game_group_id: None,
            progress: if plays {
                Some(Progress::Session { session_id: id })
            } else {
                new.progress
            },
            event_id: view.map(|e| e.id),
            copied_from: None,
            copy_kept: false,
            sheet: None,
        };
        // the stored result of the archive, kept as it was (a copy has only its own values)
        if let Some(x) = sheet.filter(|_| plays)
            && self
                .sheet_version_of(session.item_id, x.sheet_id, x.version)
                .await?
        {
            self.repos.sheets.mark_used(x.sheet_id, x.version).await?;
            session.sheet = Some(x);
        }
        session.validate()?;
        if plays {
            let e = self
                .import_progress_in(
                    actor,
                    session.item_id,
                    Progress::Session { session_id: id },
                    Some(started_at),
                    Some(key),
                    None,
                )
                .await?;
            // a play undone since an earlier import of the file stays undone
            if self.is_undone(actor, &e).await? {
                return Ok(false);
            }
            session.event_id = Some(e.id);
        } else {
            self.add_to_library(actor, session.item_id, None).await?;
        }
        self.repos.sessions.insert(&session).await?;
        self.publish(AppEvent::entity_updated(
            "session",
            session.id.0,
            vec![actor.user_id],
        ))
        .await;
        Ok(true)
    }

    async fn is_undone(
        &self,
        actor: Actor,
        e: &domain::progress::ProgressEvent,
    ) -> AppResult<bool> {
        Ok(self
            .repos
            .progress
            .for_item(actor.user_id, e.item_id)
            .await?
            .iter()
            .any(|x| matches!(x.progress, Progress::Undo { event_id } if event_id == e.id)))
    }

    async fn check_participants(&self, actor: Actor, ps: &[Participant]) -> AppResult<()> {
        for p in ps {
            let c = self
                .repos
                .companions
                .get(p.companion_id)
                .await?
                .found("companion")?;
            if c.owner != actor.user_id {
                return Err(AppError::Forbidden);
            }
            c.ensure_active()?;
        }
        Ok(())
    }

    /// Read a session owned by the actor or shared with them as a linked participant.
    ///
    /// # Errors
    /// Unknown or not visible.
    pub async fn session(&self, actor: Actor, id: SessionId) -> AppResult<Session> {
        let s = self.repos.sessions.get(id).await?.found("session")?;
        if s.owner == actor.user_id {
            return Ok(s);
        }
        let mine = self.companion_ids_representing(actor).await?;
        if s.participants
            .iter()
            .any(|p| mine.contains(&p.companion_id))
            && self.shares_sessions(s.owner).await?
        {
            Ok(s)
        } else {
            Err(AppError::Forbidden)
        }
    }

    async fn shares_sessions(&self, owner: domain::ids::UserId) -> AppResult<bool> {
        Ok(self
            .repos
            .users
            .get(owner)
            .await?
            .is_some_and(|u| u.share_sessions))
    }

    /// "Copy to my log": a session shared with the actor becomes a session of their own, with
    /// their self-companion carrying the score and result of the participant that stood for
    /// them, and the step it consumed (#19, [`App::write_copy`]). The owner's notes, location
    /// and other participants stay with the owner. The copy has an id derived from the
    /// original, so claiming twice changes nothing; claiming an automatic copy makes it the
    /// actor's for good (it no longer follows the original, design Q6).
    ///
    /// # Errors
    /// Not shared with the actor, or the actor's own session.
    pub async fn claim_session(&self, actor: Actor, id: SessionId) -> AppResult<Session> {
        let s = self.session(actor, id).await?;
        if s.owner == actor.user_id {
            return Err(AppError::Conflict("the session is already yours".into()));
        }
        if !self
            .copies_of_own(actor.user_id, &[(s.id, s.owner, s.started_at)])
            .await?
            .is_empty()
        {
            return Err(AppError::Conflict("the session is a copy of yours".into()));
        }
        self.claim_copy(actor, &s).await
    }

    /// Delete one of the actor's sessions; its automatic copies follow (design Q6).
    ///
    /// # Errors
    /// Not the owner.
    pub async fn delete_session(&self, actor: Actor, id: SessionId) -> AppResult<()> {
        let s = self.repos.sessions.get(id).await?.found("session")?;
        if s.owner != actor.user_id {
            return Err(AppError::Forbidden);
        }
        // the copies first: a failure half way leaves the session for a repeat (R3-03)
        self.withdraw_copies(&s).await?;
        self.repos.sessions.delete(id).await?;
        self.publish_session(&s).await
    }

    /// "Add people" on a logged view (#13, design Q3): the people join the view's session
    /// (one is made for a view logged alone, with its step and time); no view is logged and
    /// nothing counts twice. Linked people among the new ones get it as they chose (#19).
    /// Adding people to a copy of somebody else's session makes it the actor's for good.
    ///
    /// # Errors
    /// Not the actor's event, not a view (a marker, a play, an undo), an undone view, or
    /// people who are not the actor's active entries.
    pub async fn add_people_to_view(
        &self,
        actor: Actor,
        event_id: domain::ids::EventId,
        with: Vec<CompanionId>,
    ) -> AppResult<Session> {
        let e = self
            .repos
            .progress
            .get(event_id)
            .await?
            .filter(|e| e.user_id == actor.user_id)
            .found("progress event")?;
        if !matches!(
            e.progress,
            Progress::Finished
                | Progress::Episode { .. }
                | Progress::Paged { .. }
                | Progress::Position { .. }
        ) {
            return Err(AppError::Conflict("people join a view only".into()));
        }
        if self.is_undone(actor, &e).await? {
            return Err(AppError::Conflict("the view was undone".into()));
        }
        let new: Vec<Participant> = with.into_iter().map(Participant::new).collect();
        self.check_participants(actor, &new).await?;
        let item = self.catalog_item(e.item_id).await?;
        let derived = e.client_op_id.map_or_else(
            || SessionId(uuid::Uuid::new_v5(&e.id.0, b"people")),
            |op| view_session_id(actor.user_id, op),
        );
        let found = match self.repos.sessions.by_event(e.id).await? {
            Some(s) => Some(s),
            None => self
                .repos
                .sessions
                .get(derived)
                .await?
                .filter(|s| s.owner == actor.user_id && s.item_id == e.item_id),
        };
        let mut session = if let Some(s) = found {
            s
        } else {
            {
                let me = self.user(actor.user_id).await?;
                Session {
                    id: derived,
                    owner: actor.user_id,
                    item_id: e.item_id,
                    started_at: e.occurred_at,
                    duration_minutes: None,
                    location: None,
                    notes: None,
                    participants: vec![Participant::new(me.self_companion)],
                    coop_outcome: None,
                    incomplete: false,
                    game_group_id: None,
                    progress: Some(e.progress.clone()),
                    event_id: Some(e.id),
                    copied_from: None,
                    copy_kept: false,
                    sheet: None,
                }
            }
        };
        let mut added = Vec::new();
        for p in new {
            if !session
                .participants
                .iter()
                .any(|x| x.companion_id == p.companion_id)
            {
                added.push(p.companion_id);
                session.participants.push(p);
            }
        }
        if added.is_empty() && self.repos.sessions.get(session.id).await?.is_some() {
            return Ok(session);
        }
        session.event_id.get_or_insert(e.id);
        if session.progress.is_none() {
            session.progress = Some(e.progress.clone());
        }
        if session.copied_from.is_some() {
            session.copy_kept = true;
        }
        session.validate()?;
        self.repos.sessions.update(&session).await?;
        self.publish_session(&session).await?;
        let mut users = HashSet::new();
        for c in self.repos.companions.get_many(&added).await? {
            users.extend(c.linked_user);
        }
        if !users.is_empty() {
            self.deliver_session(&session, &item, Some(&users)).await?;
        }
        Ok(session)
    }

    /// Sessions of other users in which the actor participated through a linked companion
    /// (read-only, D-9).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn shared_sessions(&self, actor: Actor) -> AppResult<Vec<Session>> {
        let ids: Vec<CompanionId> = self
            .companion_ids_representing(actor)
            .await?
            .into_iter()
            .collect();
        let mut sessions = self.repos.sessions.with_participants(&ids).await?;
        sessions.retain(|s| s.owner != actor.user_id);
        let mut hidden = HashSet::new();
        for owner in sessions.iter().map(|s| s.owner).collect::<HashSet<_>>() {
            if !self.shares_sessions(owner).await? {
                hidden.insert(owner);
            }
        }
        sessions.retain(|s| !hidden.contains(&s.owner));
        self.drop_copies_of_own(actor.user_id, &mut sessions)
            .await?;
        sessions.sort_by_key(|s| std::cmp::Reverse(s.started_at));
        Ok(sessions)
    }

    /// Sessions the actor logged, newest first.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn my_sessions(&self, actor: Actor) -> AppResult<Vec<Session>> {
        let mut sessions = self.repos.sessions.by_owner(actor.user_id).await?;
        sessions.sort_by_key(|s| std::cmp::Reverse(s.started_at));
        Ok(sessions)
    }

    /// Participant names of a session visible to the actor (the owner's companion names),
    /// each with whether it stands for the actor.
    ///
    /// # Errors
    /// Not visible to the actor.
    pub async fn participant_names(
        &self,
        actor: Actor,
        id: SessionId,
    ) -> AppResult<Vec<(String, bool)>> {
        let s = self.session(actor, id).await?;
        let mut mine = self.companion_ids_representing(actor).await?;
        mine.insert(self.user(actor.user_id).await?.self_companion);
        let mut out = Vec::with_capacity(s.participants.len());
        for p in &s.participants {
            let name = self
                .repos
                .companions
                .get(p.companion_id)
                .await?
                .map_or_else(String::new, |c| c.name);
            out.push((name, mine.contains(&p.companion_id)));
        }
        Ok(out)
    }

    /// The id of `user`'s copy of session `id` ("Copy to my log"): derived, so a claim is
    /// idempotent and a shared row knows it was copied without a stored mark (#35).
    pub(crate) fn copy_id(id: SessionId, user: domain::ids::UserId) -> SessionId {
        SessionId(uuid::Uuid::new_v5(&id.0, user.0.as_bytes()))
    }

    /// Of the sessions `(id, owner, started_at)` others shared with `viewer`, those that are
    /// copies of the viewer's own sessions ("Copy to my log" by someone the viewer played
    /// with, #35): the viewer's own record already says it, so they are not shown as shared.
    /// A copy starts when its original does; one read of the viewer's sessions per instant.
    pub(crate) async fn copies_of_own(
        &self,
        viewer: domain::ids::UserId,
        shared: &[(SessionId, domain::ids::UserId, Timestamp)],
    ) -> AppResult<HashSet<SessionId>> {
        let mut out = HashSet::new();
        let instants: std::collections::BTreeSet<Timestamp> =
            shared.iter().map(|(_, _, at)| *at).collect();
        for at in instants {
            let w = crate::ports::HistoryWindow {
                before: Some((at, uuid::Uuid::max())),
                since: Some(at),
                kinds: vec![],
                limit: 100,
            };
            let own = self.repos.sessions.by_owner_window(viewer, &w).await?;
            for (id, owner, _) in shared.iter().filter(|(_, _, t)| *t == at) {
                if own.iter().any(|o| Self::copy_id(o.id, *owner) == *id) {
                    out.insert(*id);
                }
            }
        }
        Ok(out)
    }

    /// Removes from `theirs` (sessions others shared with `viewer`) the copies of the
    /// viewer's own sessions ([`App::copies_of_own`]).
    pub(crate) async fn drop_copies_of_own(
        &self,
        viewer: domain::ids::UserId,
        theirs: &mut Vec<Session>,
    ) -> AppResult<()> {
        if theirs.is_empty() {
            return Ok(());
        }
        let keys: Vec<_> = theirs
            .iter()
            .map(|s| (s.id, s.owner, s.started_at))
            .collect();
        let copies = self.copies_of_own(viewer, &keys).await?;
        theirs.retain(|s| !copies.contains(&s.id));
        // and what the viewer chose not to see, or has in their log already (#19)
        self.drop_received(viewer, theirs).await
    }

    /// Companions of other users that stand for the actor: linked to them, plus companions
    /// merged into those.
    pub(crate) async fn companion_ids_representing(
        &self,
        actor: Actor,
    ) -> AppResult<HashSet<CompanionId>> {
        let linked = self.repos.companions.linked_to(actor.user_id).await?;
        let mut ids: HashSet<CompanionId> = HashSet::new();
        for c in linked.into_iter().filter(|c| c.owner != actor.user_id) {
            ids.insert(c.id);
            let owned = self.repos.companions.by_owner(c.owner).await?;
            let mut grew = true;
            while grew {
                grew = false;
                for o in &owned {
                    if let Some(t) = o.merged_into
                        && ids.contains(&t)
                        && ids.insert(o.id)
                    {
                        grew = true;
                    }
                }
            }
        }
        Ok(ids)
    }

    pub(crate) async fn publish_session(&self, s: &Session) -> AppResult<()> {
        let mut audience = vec![s.owner];
        // linked participants only hear about it if the owner shares sessions (G2-9)
        let shared = self.shares_sessions(s.owner).await?;
        for p in s.participants.iter().filter(|_| shared) {
            if let Some(c) = self.repos.companions.get(p.companion_id).await?
                && let Some(u) = c.linked_user
                && !audience.contains(&u)
            {
                audience.push(u);
            }
        }
        self.publish(AppEvent::entity_updated("session", s.id.0, audience))
            .await;
        Ok(())
    }
}
