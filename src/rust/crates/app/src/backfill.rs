//! The one-time backfill of sessions from before 1.1.0 (#43, review round 3 R3-13 and the
//! note on old sessions, owner ruling R1 of DEC-924).
//!
//! 1.1.0 gave a session the step it consumed (`progress`), the view it was logged with
//! (`event_id`) and, for a copy, its original (`copied_from`, `copy_kept`), but filled them
//! only for sessions logged from then on. This pass fills them for older ones where the
//! pairing is exact, and never guesses:
//!
//! - a view "watched with" people: the session id is [`crate::view_session_id`] of the
//!   view's client op id and its owner (the rule `cli sessions orphaned` uses), for the same
//!   item; the view gives the step and the event;
//! - a play: the owner's `Session` event that names the session;
//! - a "Copy to my log" copy made by 1.0: its id is [`App::copy_id`] of another person's
//!   session of the same item that starts at the same instant; it gets `copied_from` and
//!   `copy_kept` (the copier made it theirs), and its step and event when the copier's own
//!   event of that copy exists (1.0 logged one for a play and for a finish, with the copy id
//!   as op id).
//!
//! Sessions left without a step are reported with the reason. Running it twice changes
//! nothing the second time: only sessions without a step and without an event are filled,
//! only sessions without an origin get one.

use std::collections::{HashMap, HashSet};

use domain::Timestamp;
use domain::ids::{EventId, ItemId, SessionId, UserId};
use domain::progress::{Progress, ProgressEvent};
use domain::session::Session;

use crate::{App, AppResult, view_session_id};

/// Why a session stays without a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackfillGap {
    /// Its view was undone (a session an undo before 1.0.1 left behind: `cli sessions
    /// orphaned` deletes it).
    UndoneView,
    /// A 1.0 copy of a view: its origin is filled, but the copier logged no view of their
    /// own, so there is no step to take.
    CopyWithoutView,
    /// No view or play of the owner has this session's id: logged as a session by hand, or
    /// its view was deleted.
    NoView,
}

impl BackfillGap {
    /// The stable name in reports and counts.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UndoneView => "undone_view",
            Self::CopyWithoutView => "copy_without_view",
            Self::NoView => "no_view",
        }
    }
}

/// What [`App::backfill_sessions`] found (and with `apply` wrote).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionBackfill {
    /// Views "watched with": the session and the view it now names.
    pub views: Vec<(Session, EventId)>,
    /// Plays: the session and its play event.
    pub plays: Vec<(Session, EventId)>,
    /// 1.0 copies: the copy and its original (the copy's step is in `views` or `plays`
    /// when the copier's own event exists).
    pub copies: Vec<(Session, SessionId)>,
    /// Sessions that stay without a step, with the reason.
    pub gaps: Vec<(Session, BackfillGap)>,
}

impl SessionBackfill {
    /// Sessions this pass changes (or would change).
    #[must_use]
    pub fn changed(&self) -> usize {
        let mut ids: HashSet<SessionId> = HashSet::new();
        ids.extend(self.views.iter().map(|(s, _)| s.id));
        ids.extend(self.plays.iter().map(|(s, _)| s.id));
        ids.extend(self.copies.iter().map(|(s, _)| s.id));
        ids.len()
    }
}

fn is_view(p: &Progress) -> bool {
    matches!(
        p,
        Progress::Finished
            | Progress::Episode { .. }
            | Progress::Paged { .. }
            | Progress::Position { .. }
    )
}

impl App {
    /// Fill the step, the view and the copy origin of sessions from before 1.1.0 (see the
    /// module text); a dry run unless `apply`.
    ///
    /// # Errors
    /// Store errors.
    pub async fn backfill_sessions(&self, apply: bool) -> AppResult<SessionBackfill> {
        let users = self.repos.users.list().await?;
        let mut sessions: Vec<Session> = Vec::new();
        let mut events: HashMap<UserId, Vec<ProgressEvent>> = HashMap::new();
        for u in &users {
            sessions.extend(self.repos.sessions.by_owner(u.id).await?);
            events.insert(u.id, self.repos.progress.by_user(u.id).await?);
        }
        // 1.0 copies: the sessions of one item at one instant, by id
        let mut at: HashMap<(ItemId, Timestamp), Vec<(SessionId, UserId)>> = HashMap::new();
        for s in &sessions {
            at.entry((s.item_id, s.started_at))
                .or_default()
                .push((s.id, s.owner));
        }
        let mut out = SessionBackfill::default();
        for s in &sessions {
            let mut next = s.clone();
            let mut changed = false;
            if s.copied_from.is_none()
                && let Some((original, _)) = at[&(s.item_id, s.started_at)]
                    .iter()
                    .find(|(id, owner)| *owner != s.owner && Self::copy_id(*id, s.owner) == s.id)
            {
                next.copied_from = Some(*original);
                next.copy_kept = true;
                out.copies.push((s.clone(), *original));
                changed = true;
            }
            if s.progress.is_none() && s.event_id.is_none() {
                let own = events.get(&s.owner).map_or(&[][..], Vec::as_slice);
                let undone: HashSet<EventId> = own
                    .iter()
                    .filter(|e| e.item_id == s.item_id)
                    .filter_map(|e| match e.progress {
                        Progress::Undo { event_id } => Some(event_id),
                        _ => None,
                    })
                    .collect();
                let paired = own.iter().filter(|e| e.item_id == s.item_id).find(|e| {
                    match &e.progress {
                        Progress::Session { session_id } => *session_id == s.id,
                        p if is_view(p) => e.client_op_id.is_some_and(|op| {
                            view_session_id(s.owner, op) == s.id
                                // a 1.0 copy's finish: the copy id was the op id
                                || (next.copied_from.is_some() && op == s.id.0)
                        }),
                        _ => false,
                    }
                });
                match paired {
                    Some(e) if undone.contains(&e.id) => {
                        out.gaps.push((s.clone(), BackfillGap::UndoneView));
                    }
                    Some(e) => {
                        next.progress = Some(e.progress.clone());
                        next.event_id = Some(e.id);
                        if matches!(e.progress, Progress::Session { .. }) {
                            out.plays.push((s.clone(), e.id));
                        } else {
                            out.views.push((s.clone(), e.id));
                        }
                        changed = true;
                    }
                    None if next.copied_from.is_some() => {
                        out.gaps.push((s.clone(), BackfillGap::CopyWithoutView));
                    }
                    None => out.gaps.push((s.clone(), BackfillGap::NoView)),
                }
            }
            if apply && changed {
                self.repos.sessions.update(&next).await?;
            }
        }
        Ok(out)
    }
}
