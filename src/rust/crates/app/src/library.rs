use domain::DomainError;
use domain::Timestamp;
use domain::hlc::{Hlc, Lww};
use domain::ids::{EntryId, EventId, ItemId, ReviewId};
use domain::kind::Status;
use domain::library::{HandCompletion, LibraryEntry, Rating};
use domain::list::Visibility;
use domain::progress::{Progress, ProgressEvent, StatusChange, effective};
use domain::review::{Review, validate_review_body};
use domain::user::Actor;

use crate::error::OptionExt;
use crate::ports::{AppEvent, LibraryCursor, LibrarySort, SortValue};
use crate::run_rules::Source;
use crate::{App, AppError, AppResult};

/// How long after logging an event it can still be undone (hours).
pub const UNDO_WINDOW_HOURS: i64 = 24;
/// The most earlier times an entry takes (issue #14, migration 0003).
pub const MAX_EARLIER_PASSES: u16 = 999;

impl App {
    /// Add an item to the actor's library. Returns the existing entry if already present.
    ///
    /// # Errors
    /// Unknown item or a status the kind does not allow.
    pub async fn add_to_library(
        &self,
        actor: Actor,
        item_id: ItemId,
        status: Option<Status>,
    ) -> AppResult<LibraryEntry> {
        let item = self.catalog_item(item_id).await?;
        let kind = self.kind(&item.kind)?;
        if let Some(s) = &status {
            kind.check_status(s)?;
        }
        if let Some(entry) = self.repos.library.get(actor.user_id, item_id).await? {
            return Ok(entry);
        }
        // Defaults carry the smallest stamp, so any real write (also an older offline edit
        // synced later) wins over "not set yet" (DEC-128).
        let unset = Hlc::new(0, 0, 0);
        let status_stamp = if status.is_some() {
            self.stamp(None)
        } else {
            unset
        };
        // added as Completed: finished by a status, on the newest step logged so far (the
        // history of a removed entry stays) or undated
        let completed = match &status {
            Some(s) if s.as_str() == Status::COMPLETED => {
                self.hand_completion(actor, item_id).await?
            }
            _ => None,
        };
        let entry = LibraryEntry {
            id: EntryId(self.uuid()),
            user_id: actor.user_id,
            item_id,
            kind: item.kind,
            status: Lww::new(status.unwrap_or_else(Status::planned), status_stamp),
            rating: Lww::new(None, unset),
            notes: Lww::new(None, unset),
            added_at: self.now(),
            completed,
            edition: None,
            earlier_passes: 0,
        };
        self.save_entry(&entry).await?;
        Ok(entry)
    }

    /// # Errors
    /// Storage errors.
    pub async fn entry(&self, actor: Actor, item_id: ItemId) -> AppResult<Option<LibraryEntry>> {
        Ok(self.repos.library.get(actor.user_id, item_id).await?)
    }

    /// # Errors
    /// Storage errors.
    pub async fn library(&self, actor: Actor) -> AppResult<Vec<LibraryEntry>> {
        Ok(self.repos.library.by_user(actor.user_id).await?)
    }

    /// Largest library page.
    pub const MAX_PAGE: u32 = 500;

    /// One page of the library, most recently added first, with the total count and the
    /// cursor of the next page when more follow (keyset paging, DEC-416). `after` is a
    /// previous page's cursor; `limit` is clamped to 1..=[`App::MAX_PAGE`].
    ///
    /// # Errors
    /// A cursor of another order; storage errors.
    pub async fn library_page(
        &self,
        actor: Actor,
        after: Option<&LibraryCursor>,
        limit: u32,
    ) -> AppResult<(Vec<LibraryEntry>, u64, Option<LibraryCursor>)> {
        let after = match after {
            None => None,
            Some(LibraryCursor {
                sort: LibrarySort::Added,
                descending: true,
                key: SortValue::Time(at),
                id,
            }) => Some((*at, *id)),
            Some(_) => {
                return Err(
                    DomainError::invalid("after", "the cursor belongs to another order").into(),
                );
            }
        };
        let page = self
            .repos
            .library
            .page(actor.user_id, after, limit.clamp(1, Self::MAX_PAGE))
            .await?;
        let next = page
            .entries
            .last()
            .filter(|_| page.more)
            .map(|e| LibraryCursor {
                sort: LibrarySort::Added,
                descending: true,
                key: SortValue::Time(e.added_at),
                id: e.id,
            });
        Ok((page.entries, page.total, next))
    }

    /// Set the status (LWW). Adds the item to the library if needed. A status written here
    /// is one a person or an import chose: Completed makes the entry's completion when no
    /// event made one (on the newest logged step, or undated), any other status takes it
    /// away, and a completion that has its day keeps it ([`LibraryEntry::set_status_by_hand`]).
    ///
    /// # Errors
    /// Unknown item or disallowed status.
    pub async fn set_status(
        &self,
        actor: Actor,
        item_id: ItemId,
        status: Status,
        stamp: Option<Hlc>,
    ) -> AppResult<LibraryEntry> {
        let mut entry = self.add_to_library(actor, item_id, None).await?;
        self.kind(&entry.kind)?.check_status(&status)?;
        // Completed while a read or listen again is running finishes it with an event, so it
        // counts once more (issue #11, DEC-892)
        if status.as_str() == Status::COMPLETED
            && entry.status.value.as_str() == Status::IN_PROGRESS
            && let Some(finished) = self.finish_run(actor, &entry, stamp).await?
        {
            return Ok(finished);
        }
        let dated = if entry.dates_completion(&status) {
            self.hand_completion(actor, item_id).await?
        } else {
            None
        };
        if entry.set_status_by_hand(status, self.stamp(stamp), dated) {
            self.save_entry(&entry).await?;
        }
        Ok(entry)
    }

    /// Finish the running read or listen again of a paged or timed entry (issue #11): one
    /// event at the end (the page total or the duration, else the run's own last page or
    /// position, else the highest one ever logged) that gives Completed back; the entry as it
    /// is then. `None` when no such run is running or no end is known (the status is then
    /// written by hand, as before).
    async fn finish_run(
        &self,
        actor: Actor,
        entry: &LibraryEntry,
        stamp: Option<Hlc>,
    ) -> AppResult<Option<LibraryEntry>> {
        let item = self.catalog_item(entry.item_id).await?;
        let model = self.kind(&item.kind)?.progress_model;
        if !matches!(
            model,
            domain::kind::ProgressModel::Paged | domain::kind::ProgressModel::Timed
        ) {
            return Ok(None);
        }
        let history = self
            .repos
            .progress
            .for_item(actor.user_id, entry.item_id)
            .await?;
        if !crate::next_step::run_open(&history) {
            return Ok(None);
        }
        let (reader, _) = self.item_for_reader(item, Some(entry)).await?;
        let summary = domain::progress::ProgressSummary::of(&history);
        let live = effective(&history);
        let attr = |name: &str| {
            reader
                .attributes
                .get(name)
                .and_then(serde_json::Value::as_u64)
        };
        let progress = if model == domain::kind::ProgressModel::Paged {
            let highest = live
                .iter()
                .filter_map(|e| match e.progress {
                    Progress::Paged { page, .. } => page,
                    _ => None,
                })
                .max();
            let page = attr("page_count")
                .and_then(|p| u32::try_from(p).ok())
                .or(summary.page)
                .or(highest);
            let Some(page) = page else {
                return Ok(None);
            };
            Progress::Paged {
                page: Some(page),
                chapter: None,
                volume: None,
                edition: entry.edition,
            }
        } else {
            let highest = live
                .iter()
                .filter_map(|e| match e.progress {
                    Progress::Position { seconds } => Some(seconds),
                    _ => None,
                })
                .max();
            let Some(seconds) = attr("duration_seconds").or(summary.position).or(highest) else {
                return Ok(None);
            };
            Progress::Position { seconds }
        };
        let now = self.now();
        let mut entry = entry.clone();
        let event = ProgressEvent {
            id: EventId(self.uuid()),
            user_id: actor.user_id,
            item_id: entry.item_id,
            occurred_at: live
                .iter()
                .map(|e| e.occurred_at)
                .max()
                .map_or(now, |t| now.max(t + chrono::Duration::milliseconds(1))),
            progress,
            client_op_id: None,
            recorded_at: now,
            status_change: Some(StatusChange {
                from: entry.status.value.clone(),
                to: Status::completed(),
                stamp: self.stamp(stamp),
                from_stamp: Some(entry.status.stamp),
            }),
            language: None,
        };
        let stored = self.repos.progress.append(&event).await?;
        if let Some(c) = &stored.status_change
            && entry.status.set(c.to.clone(), c.stamp)
        {
            self.save_entry(&entry).await?;
        }
        self.publish(AppEvent::entity_updated(
            "progress_event",
            stored.id.0,
            vec![actor.user_id],
        ))
        .await;
        Ok(Some(entry))
    }

    /// The completion a status write to Completed makes for the actor's entry of `item_id`
    /// right now ([`HandCompletion::from_history`]).
    pub(crate) async fn hand_completion(
        &self,
        actor: Actor,
        item_id: ItemId,
    ) -> AppResult<Option<HandCompletion>> {
        let history = self.repos.progress.for_item(actor.user_id, item_id).await?;
        Ok(HandCompletion::from_history(&effective(&history)))
    }

    /// The times the actor went through the item before they logged it (issue #14, design
    /// Q8): 0 to 999, added to the shown count and never to stats, goals or the history.
    ///
    /// # Errors
    /// `Invalid` above 999; unknown item.
    pub async fn set_earlier_passes(
        &self,
        actor: Actor,
        item_id: ItemId,
        times: u32,
    ) -> AppResult<LibraryEntry> {
        let times = u16::try_from(times)
            .ok()
            .filter(|t| *t <= MAX_EARLIER_PASSES)
            .ok_or_else(|| {
                domain::DomainError::invalid(
                    "earlier_passes",
                    format!("use 0 to {MAX_EARLIER_PASSES}"),
                )
            })?;
        let mut entry = self.add_to_library(actor, item_id, None).await?;
        if entry.earlier_passes != times {
            entry.earlier_passes = times;
            self.save_entry(&entry).await?;
        }
        Ok(entry)
    }

    /// Set or clear the rating (LWW).
    ///
    /// # Errors
    /// Unknown item.
    pub async fn rate(
        &self,
        actor: Actor,
        item_id: ItemId,
        rating: Option<Rating>,
        stamp: Option<Hlc>,
    ) -> AppResult<LibraryEntry> {
        let mut entry = self.add_to_library(actor, item_id, None).await?;
        if entry.rating.set(rating, self.stamp(stamp)) {
            self.save_entry(&entry).await?;
            self.queue_suggestions_after(actor, &entry).await;
        }
        Ok(entry)
    }

    /// Set or clear private notes (LWW).
    ///
    /// # Errors
    /// Unknown item.
    pub async fn set_notes(
        &self,
        actor: Actor,
        item_id: ItemId,
        notes: Option<String>,
        stamp: Option<Hlc>,
    ) -> AppResult<LibraryEntry> {
        let mut entry = self.add_to_library(actor, item_id, None).await?;
        if entry.notes.set(notes, self.stamp(stamp)) {
            self.save_entry(&entry).await?;
        }
        Ok(entry)
    }

    pub(crate) async fn save_entry(&self, entry: &LibraryEntry) -> AppResult<()> {
        self.repos.library.upsert(entry).await?;
        self.publish(AppEvent::entity_updated(
            "library_entry",
            entry.id.0,
            vec![entry.user_id],
        ))
        .await;
        Ok(())
    }

    /// Append a progress event. Idempotent per `client_op_id`. Adds the item to the library
    /// and moves the status as [`domain::rewatch::status_after`] says (Planned to In progress,
    /// `finished` to Completed, a rewatch start from Completed to In progress, the last episode
    /// of a rewatch run back to Completed) unless the user already set a later status. The
    /// status move is stored on the event, so undo can take it back.
    ///
    /// # Errors
    /// Unknown item or progress that does not fit the kind's progress model.
    pub async fn log_progress(
        &self,
        actor: Actor,
        item_id: ItemId,
        progress: Progress,
        occurred_at: Option<Timestamp>,
        client_op_id: Option<uuid::Uuid>,
    ) -> AppResult<ProgressEvent> {
        self.log_progress_stamped(actor, item_id, progress, occurred_at, client_op_id, None)
            .await
    }

    /// [`App::log_progress`] for an import replaying a file: its views are dated in the past
    /// on purpose, so one dated before the start of a running rewatch run is stored (and not
    /// counted in the run) instead of refused (DEC-587 (7), DEC-591).
    ///
    /// # Errors
    /// As [`App::log_progress`].
    pub async fn import_progress(
        &self,
        actor: Actor,
        item_id: ItemId,
        progress: Progress,
        occurred_at: Option<Timestamp>,
        client_op_id: Option<uuid::Uuid>,
    ) -> AppResult<ProgressEvent> {
        let log = (progress, occurred_at, client_op_id);
        self.log_from(
            actor,
            item_id,
            log,
            None,
            (Source::Import, Some(String::new())),
        )
        .await
    }

    /// [`App::import_progress`] with the language the file names for the view (#22); `None`:
    /// none (an import never takes the language of an earlier view).
    ///
    /// # Errors
    /// As [`App::log_progress`]; a language that is not offered.
    pub async fn import_progress_in(
        &self,
        actor: Actor,
        item_id: ItemId,
        progress: Progress,
        occurred_at: Option<Timestamp>,
        client_op_id: Option<uuid::Uuid>,
        language: Option<String>,
    ) -> AppResult<ProgressEvent> {
        let log = (progress, occurred_at, client_op_id);
        let language = Some(language.unwrap_or_default());
        self.log_from(actor, item_id, log, None, (Source::Import, language))
            .await
    }

    /// [`App::log_progress`] with the client's stamp for the status the log implies (an
    /// offline log synced later counts as made when it was queued, so a status set after it,
    /// offline or on another device, wins; DEC-455). `None` stamps it now.
    ///
    /// # Errors
    /// As [`App::log_progress`].
    pub async fn log_progress_stamped(
        &self,
        actor: Actor,
        item_id: ItemId,
        progress: Progress,
        occurred_at: Option<Timestamp>,
        client_op_id: Option<uuid::Uuid>,
        status_hlc: Option<Hlc>,
    ) -> AppResult<ProgressEvent> {
        let log = (progress, occurred_at, client_op_id);
        self.log_from(actor, item_id, log, status_hlc, (Source::Live, None))
            .await
    }

    /// [`App::log_progress_stamped`] with the language of the view (#22, DEC-950 L1): `None`
    /// takes the language of the person's last view of the item that has one (the quick
    /// "Watched" buttons, a client that does not know the field); `Some("")` logs it without
    /// one; else one of the 41 title languages.
    ///
    /// # Errors
    /// As [`App::log_progress`]; a language that is not offered (`invalid`).
    pub async fn log_progress_in(
        &self,
        actor: Actor,
        item_id: ItemId,
        (progress, occurred_at, client_op_id): (Progress, Option<Timestamp>, Option<uuid::Uuid>),
        status_hlc: Option<Hlc>,
        language: Option<String>,
    ) -> AppResult<ProgressEvent> {
        let log = (progress, occurred_at, client_op_id);
        self.log_from(actor, item_id, log, status_hlc, (Source::Live, language))
            .await
    }

    /// Would [`App::log_progress`] take this log as far as a rewatch run is concerned
    /// ([`crate::run_rules`])? Nothing is written. For a caller that writes something else
    /// first (the session of "watched with").
    ///
    /// # Errors
    /// What the log would answer: `Conflict` or `invalid` (`occurred_at`).
    pub async fn check_progress(
        &self,
        actor: Actor,
        item_id: ItemId,
        progress: &Progress,
        occurred_at: Option<Timestamp>,
        client_op_id: Option<uuid::Uuid>,
    ) -> AppResult<()> {
        let item = self.catalog_item(item_id).await?;
        let Some(entry) = self.repos.library.get(actor.user_id, item_id).await? else {
            return crate::run_rules::without_entry(progress);
        };
        let history = self.repos.progress.for_item(actor.user_id, item_id).await?;
        if client_op_id.is_some() && history.iter().any(|e| e.client_op_id == client_op_id) {
            return Ok(());
        }
        let status = &entry.status.value;
        let now = self.now();
        crate::run_rules::occurred_at(
            &item,
            status,
            &history,
            progress,
            occurred_at,
            now,
            Source::Live,
        )
        .map(|_| ())
    }

    /// The log behind [`App::log_progress_stamped`] and [`App::import_progress`]. The rules
    /// of a rewatch run ([`crate::run_rules`]) are checked before anything is written; a
    /// replay of a stored log answers that log whatever they say now.
    pub(crate) async fn log_from(
        &self,
        actor: Actor,
        item_id: ItemId,
        (mut progress, sent, client_op_id): (Progress, Option<Timestamp>, Option<uuid::Uuid>),
        status_hlc: Option<Hlc>,
        (source, language): (Source, Option<String>),
    ) -> AppResult<ProgressEvent> {
        let item = self.catalog_item(item_id).await?;
        let kind = self.kind(&item.kind)?;
        progress.validate_for(kind.progress_model)?;
        let language = view_language(language.as_deref())?;
        let user = actor.user_id;
        let replayed = |history: &[ProgressEvent]| {
            let op = client_op_id?;
            history.iter().find(|e| e.client_op_id == Some(op)).cloned()
        };
        // the history is read only where a run can matter: for a marker, and for an episode
        // on an In progress entry
        let mut history = Vec::new();
        let marker = matches!(progress, Progress::Rewatch | Progress::RewatchStop);
        if marker {
            history = self.repos.progress.for_item(user, item_id).await?;
            if let Some(done) = replayed(&history) {
                return Ok(done);
            }
            // a marker never adds the item: there is no run without an entry
            if self.repos.library.get(user, item_id).await?.is_none() {
                crate::run_rules::without_entry(&progress)?;
            }
        }
        let mut entry = self.add_to_library(actor, item_id, None).await?;
        // a page is read in the entry's edition unless the log names one (issue #20); an
        // import replays the editions its file names, and none where it names none
        if source == Source::Live {
            Self::stamp_edition(&entry, &mut progress);
        }
        let in_progress = entry.status.value.as_str() == Status::IN_PROGRESS;
        let positioned = matches!(
            progress,
            Progress::Episode { .. } | Progress::Paged { .. } | Progress::Position { .. }
        );
        if in_progress && positioned {
            history = self.repos.progress.for_item(user, item_id).await?;
            if let Some(done) = replayed(&history) {
                return Ok(done);
            }
        }
        let now = self.now();
        let status = &entry.status.value;
        let occurred_at =
            crate::run_rules::occurred_at(&item, status, &history, &progress, sent, now, source)?;
        let mut event = ProgressEvent {
            id: EventId(self.uuid()),
            user_id: user,
            item_id,
            occurred_at,
            progress,
            client_op_id,
            recorded_at: now,
            status_change: None,
            language: None,
        };
        event.language = self
            .language_of(user, item_id, language, &event.progress, &history)
            .await?;
        // the episode that makes a running rewatch run whole gives Completed back (DEC-587),
        // and so does the stop marker of an open run (it was refused above without one)
        let closes = match event.progress {
            Progress::RewatchStop => true,
            Progress::Episode { .. } => {
                in_progress && crate::next_step::completes_run(&item, &history, &event)
            }
            // the page or position that reaches the end finishes a read or listen again
            // (issue #11): in the reader's edition
            Progress::Paged { .. } | Progress::Position { .. }
                if in_progress && crate::next_step::run_open(&history) =>
            {
                let (reader, _) = self.item_for_reader(item.clone(), Some(&entry)).await?;
                crate::next_step::reaches_end(&reader, &event.progress)
            }
            _ => false,
        };
        event.status_change =
            domain::rewatch::status_after(&entry.status.value, &event.progress, closes)
                .filter(|to| entry.status.value != *to)
                .map(|to| StatusChange {
                    from: entry.status.value.clone(),
                    to,
                    stamp: self.stamp(status_hlc),
                    from_stamp: Some(entry.status.stamp),
                });
        let stored = self.repos.progress.append(&event).await?;
        if stored.id != event.id {
            return Ok(stored);
        }
        if let Some(c) = &stored.status_change
            && entry.status.set(c.to.clone(), c.stamp)
        {
            self.save_entry(&entry).await?;
        }
        self.publish(AppEvent::entity_updated(
            "progress_event",
            stored.id.0,
            vec![actor.user_id],
        ))
        .await;
        Ok(stored)
    }

    /// Take back one of the actor's recent progress events by appending a compensating
    /// [`Progress::Undo`] event (append-only, D-12). The status move the event caused is
    /// reverted while the entry still carries it; a logged play (`Session`) is removed with
    /// its session. Undoing twice returns the first compensating event.
    ///
    /// # Errors
    /// `NotFound` for someone else's or an unknown event; `Conflict` for an undo event or
    /// one recorded more than [`UNDO_WINDOW_HOURS`] ago.
    pub async fn undo_progress(&self, actor: Actor, id: EventId) -> AppResult<ProgressEvent> {
        let target = self
            .repos
            .progress
            .get(id)
            .await?
            .filter(|e| e.user_id == actor.user_id)
            .found("progress event")?;
        if matches!(target.progress, Progress::Undo { .. }) {
            return Err(AppError::Conflict("an undo cannot be undone".into()));
        }
        let history = self
            .repos
            .progress
            .for_item(actor.user_id, target.item_id)
            .await?;
        if let Some(done) = history
            .iter()
            .find(|e| matches!(e.progress, Progress::Undo { event_id } if event_id == id))
        {
            // a repeat finishes what a failure left (R3-03): the sessions and their copies
            self.undo_sessions(actor, &target).await?;
            return Ok(done.clone());
        }
        let now = self.now();
        if now - target.recorded_at > chrono::Duration::hours(UNDO_WINDOW_HOURS) {
            return Err(AppError::Conflict("the event is too old to undo".into()));
        }
        let stored = self.append_undo(actor, &target).await?;
        self.undo_sessions(actor, &target).await?;
        Ok(stored)
    }

    /// The sessions of the undone event `target` go with it, their automatic copies first, so
    /// a failure half way leaves the session for a repeat of the undo to find (R3-03).
    async fn undo_sessions(&self, actor: Actor, target: &ProgressEvent) -> AppResult<()> {
        let id = target.id;
        // the session of the event goes with it: a logged play, a view "watched with" people
        // (OT-22), a view people joined afterwards (#13) or a copy's step (#19); the automatic
        // copies of it follow (design Q6 of sharing)
        let mut gone: Vec<domain::session::Session> = Vec::new();
        if let Progress::Session { session_id } = target.progress
            && let Some(s) = self.repos.sessions.get(session_id).await?
            && s.owner == actor.user_id
        {
            gone.push(s);
        }
        if !matches!(target.progress, Progress::Session { .. })
            && let Some(op) = target.client_op_id
            && let Some(s) = self
                .repos
                .sessions
                .get(crate::sessions::view_session_id(actor.user_id, op))
                .await?
            && s.owner == actor.user_id
            && s.item_id == target.item_id
        {
            gone.push(s);
        }
        if let Some(s) = self.repos.sessions.by_event(id).await?
            && s.owner == actor.user_id
            && !gone.iter().any(|g| g.id == s.id)
        {
            gone.push(s);
        }
        for s in &gone {
            self.withdraw_copies(s).await?;
            self.repos.sessions.delete(s.id).await?;
            self.publish_session(s).await?;
        }
        Ok(())
    }

    /// The compensating event of `target` with the status move back, written whenever
    /// (the window of [`App::undo_progress`] is the caller's); an event undone already
    /// answers its undo. Sessions are the caller's.
    pub(crate) async fn append_undo(
        &self,
        actor: Actor,
        target: &ProgressEvent,
    ) -> AppResult<ProgressEvent> {
        let id = target.id;
        let history = self
            .repos
            .progress
            .for_item(actor.user_id, target.item_id)
            .await?;
        if let Some(done) = history
            .iter()
            .find(|e| matches!(e.progress, Progress::Undo { event_id } if event_id == id))
        {
            return Ok(done.clone());
        }
        let now = self.now();
        // the move back is stored on the undo event, like every move (DEC-588)
        let revert = self.status_to_restore(actor, target, &history).await?;
        let undo = ProgressEvent {
            id: EventId(self.uuid()),
            user_id: actor.user_id,
            item_id: target.item_id,
            occurred_at: now,
            progress: Progress::Undo { event_id: id },
            client_op_id: Some(uuid::Uuid::new_v5(&id.0, b"undo")),
            recorded_at: now,
            status_change: revert.as_ref().map(|(_, c)| c.clone()),
            language: None,
        };
        let stored = self.repos.progress.append(&undo).await?;
        if stored.id != undo.id {
            return Ok(stored);
        }
        if let Some((mut entry, c)) = revert
            && entry.status.set(c.to.clone(), c.stamp)
        {
            self.save_entry(&entry).await?;
        }
        self.publish(AppEvent::entity_updated(
            "progress_event",
            stored.id.0,
            vec![actor.user_id],
        ))
        .await;
        Ok(stored)
    }

    /// The move that takes back the status move of `target`, with the entry to write it to:
    /// only while the entry still carries that write (DEC-208), also when an undo of a later
    /// event restored it meanwhile ([`StatusChange::carried`]; the Undo of a whole rewatch
    /// run takes its last episode back first, then its start). A status chosen by hand since
    /// stays.
    async fn status_to_restore(
        &self,
        actor: Actor,
        target: &ProgressEvent,
        history: &[ProgressEvent],
    ) -> AppResult<Option<(LibraryEntry, StatusChange)>> {
        let Some(c) = &target.status_change else {
            return Ok(None);
        };
        let entry = self
            .repos
            .library
            .get(actor.user_id, target.item_id)
            .await?
            .filter(|e| e.status.value == c.to)
            .filter(|e| StatusChange::carried(e.status.stamp, c.stamp, history));
        Ok(entry.map(|e| {
            let back = StatusChange {
                from: c.to.clone(),
                to: c.from.clone(),
                stamp: self.stamp(None),
                from_stamp: Some(e.status.stamp),
            };
            (e, back)
        }))
    }

    /// Every stored event of the item, undo events included, oldest first.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn progress(&self, actor: Actor, item_id: ItemId) -> AppResult<Vec<ProgressEvent>> {
        Ok(self.repos.progress.for_item(actor.user_id, item_id).await?)
    }

    /// The item's effective history (undone events and undo events left out), oldest first.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn history(&self, actor: Actor, item_id: ItemId) -> AppResult<Vec<ProgressEvent>> {
        let all = self.progress(actor, item_id).await?;
        Ok(effective(&all).into_iter().cloned().collect())
    }

    /// Write or replace the actor's review of an item.
    ///
    /// # Errors
    /// Unknown item or invalid body.
    pub async fn write_review(
        &self,
        actor: Actor,
        item_id: ItemId,
        body: &str,
        contains_spoilers: bool,
        visibility: Option<Visibility>,
    ) -> AppResult<Review> {
        validate_review_body(body)?;
        self.catalog_item(item_id).await?;
        let now = self.now();
        let review = match self.repos.reviews.get(actor.user_id, item_id).await? {
            Some(mut r) => {
                r.body = body.to_string();
                r.contains_spoilers = contains_spoilers;
                if let Some(v) = visibility {
                    r.visibility = v;
                }
                r.updated_at = now;
                r
            }
            None => Review {
                id: ReviewId(self.uuid()),
                user_id: actor.user_id,
                item_id,
                body: body.to_string(),
                contains_spoilers,
                visibility: visibility.unwrap_or(Visibility::Instance),
                created_at: now,
                updated_at: now,
            },
        };
        self.repos.reviews.upsert(&review).await?;
        self.publish(AppEvent::entity_updated(
            "review",
            review.id.0,
            vec![actor.user_id],
        ))
        .await;
        Ok(review)
    }

    /// # Errors
    /// Storage errors.
    pub async fn delete_review(&self, actor: Actor, item_id: ItemId) -> AppResult<()> {
        if let Some(r) = self.repos.reviews.get(actor.user_id, item_id).await? {
            self.repos.reviews.delete(r.id).await?;
        }
        Ok(())
    }
}

/// Does this progress carry the language of a view (#22)? A view, a finish, a page, a
/// position or a session; not a marker or an undo.
fn counts_language(p: &Progress) -> bool {
    matches!(
        p,
        Progress::Finished
            | Progress::Episode { .. }
            | Progress::Paged { .. }
            | Progress::Position { .. }
            | Progress::Session { .. }
    )
}

/// The language a log names (#22).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ViewLanguage {
    /// It names none: the default applies ([`App::default_view_language`]).
    Default,
    /// "Without a language" (an empty text).
    Unset,
    /// One of the 41 title languages.
    Set(String),
}

/// # Errors
/// A language that is not one of the 41 title languages (DEC-888).
pub(crate) fn view_language(sent: Option<&str>) -> AppResult<ViewLanguage> {
    match sent.map(str::trim) {
        None => Ok(ViewLanguage::Default),
        Some("") => Ok(ViewLanguage::Unset),
        Some(tag) => domain::language::content_language(tag)
            .map(|l| ViewLanguage::Set(l.to_string()))
            .ok_or_else(|| {
                domain::DomainError::invalid("language", "not one of the offered languages").into()
            }),
    }
}

impl App {
    /// The language stored on a new event: the one the log names, else the default; never
    /// on a marker.
    async fn language_of(
        &self,
        user: domain::ids::UserId,
        item: ItemId,
        sent: ViewLanguage,
        progress: &Progress,
        history: &[ProgressEvent],
    ) -> AppResult<Option<String>> {
        if !counts_language(progress) {
            return Ok(None);
        }
        match sent {
            ViewLanguage::Set(l) => Ok(Some(l)),
            ViewLanguage::Unset => Ok(None),
            ViewLanguage::Default => {
                self.default_view_language(user, item, progress, history)
                    .await
            }
        }
    }
}

impl App {
    /// The language of a view logged without one (#22, DEC-950 L1, review G-4): a page read in
    /// an edition with a language reads in that language; else the language of the person's
    /// last view of the item that has one; else none.
    async fn default_view_language(
        &self,
        user: domain::ids::UserId,
        item: ItemId,
        progress: &Progress,
        history: &[ProgressEvent],
    ) -> AppResult<Option<String>> {
        if let Progress::Paged {
            edition: Some(e), ..
        } = progress
            && let Some(ed) = self.repos.editions.get(*e).await?
            && let Some(l) = ed
                .language
                .as_deref()
                .and_then(domain::language::content_language)
        {
            return Ok(Some(l.to_string()));
        }
        let read;
        let history = if history.is_empty() {
            read = self.repos.progress.for_item(user, item).await?;
            &read
        } else {
            history
        };
        Ok(last_view_language(history))
    }
}

/// The language of the newest view of a history (undone views left out): a view logged
/// without one ends the language too ("changing it once changes it for the next views").
#[must_use]
pub fn last_view_language(history: &[ProgressEvent]) -> Option<String> {
    let mut live = domain::progress::effective(history);
    live.retain(|e| counts_language(&e.progress));
    live.sort_by_key(|e| (e.recorded_at, e.occurred_at, e.id));
    live.last().and_then(|e| e.language.clone())
}
