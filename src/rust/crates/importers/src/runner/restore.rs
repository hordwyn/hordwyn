//! The archive part of a `library-export` version 2 file (#40): people, goals, lists and
//! sessions, after the entry rows. Every step is safe to run again: people are found by
//! name, goals by their year, group and measure, lists by name, sessions by a key derived
//! from their exported id.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use app::{NewGoal, NewList, NewSession};
use domain::goal::GoalMetric;
use domain::ids::{CompanionId, ItemId};
use domain::kind::KindGroup;
use domain::list::{UnresolvedItem, Visibility};
use domain::progress::Progress;
use domain::session::{CoopOutcome, Participant};
use domain::user::Actor;
use uuid::Uuid;

use super::Importer;
use crate::archive::{Archive, ArchiveList, ArchiveSession, EntryExtras, name_key};
use crate::row::HistoryEntry;
use crate::{ArchiveReport, ImportError, ImportRecord, RowError, op_id, parse_date};

/// The People entries of `actor` by [`name_key`]: active, not the person themself; of
/// several with one name the oldest (DEC-973, as DEC-867 picks the oldest linked entry).
async fn people_by_name(
    imp: &Importer,
    actor: Actor,
) -> Result<HashMap<String, CompanionId>, ImportError> {
    let mut all = imp.app.companions(actor).await?;
    all.retain(|c| !c.is_self);
    all.sort_by_key(|c| c.created_at);
    let mut out = HashMap::new();
    for c in all {
        out.entry(name_key(&c.name)).or_insert(c.id);
    }
    Ok(out)
}

/// A checked review: body, spoilers, visibility.
type CheckedReview = (String, bool, Visibility);

/// Tags and review of a row, checked before anything of the row is written: a row is
/// imported whole or not at all.
pub(super) fn checked_extras(
    extras: Option<&EntryExtras>,
) -> Result<(Vec<String>, Option<CheckedReview>), ImportError> {
    let Some(e) = extras else {
        return Ok((Vec::new(), None));
    };
    let mut tags: Vec<String> = Vec::new();
    for t in &e.tags {
        let t = domain::tag::normalize_tag(t).map_err(app::AppError::from)?;
        if !tags
            .iter()
            .any(|x| domain::tag::tag_key(x) == domain::tag::tag_key(&t))
        {
            tags.push(t);
        }
    }
    if tags.len() > domain::tag::MAX_TAGS_PER_ENTRY {
        return Err(app::AppError::from(domain::DomainError::invalid(
            "tags",
            "too many tags on this entry",
        ))
        .into());
    }
    let review = match &e.review {
        Some(r) => {
            domain::review::validate_review_body(&r.body).map_err(app::AppError::from)?;
            // a link belongs to the instance that made it: such a review comes back private
            let visibility = match r.visibility.as_deref() {
                Some("instance") => Visibility::Instance,
                _ => Visibility::Private,
            };
            Some((r.body.clone(), r.contains_spoilers, visibility))
        }
        None => None,
    };
    Ok((tags, review))
}

/// The idempotency key of an exported session for `user` (#40).
fn session_key(user: Uuid, format: &str, session: &str) -> Uuid {
    let key = format!("import:{user}:{format}:session:{session}");
    let h = blake3::hash(key.as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&h.as_bytes()[..16]);
    uuid::Builder::from_random_bytes(b).into_uuid()
}

impl Importer {
    /// The names of `a` that find no People entry of `actor` (the preview, DEC-867).
    pub(super) async fn missing_people(
        &self,
        actor: Actor,
        a: &Archive,
    ) -> Result<Vec<String>, ImportError> {
        let known = people_by_name(self, actor).await?;
        Ok(a.names()
            .into_iter()
            .filter(|n| !known.contains_key(&name_key(n)))
            .collect())
    }

    /// The archive part of a real run; what fails is a row error of the record, the rest
    /// goes on.
    pub(super) async fn archive(&self, actor: Actor, r: &mut ImportRecord, a: &Archive) {
        let mut rep = ArchiveReport {
            reviews: a.entries.values().filter(|e| e.review.is_some()).count() as u64,
            tagged: a.entries.values().filter(|e| !e.tags.is_empty()).count() as u64,
            ..ArchiveReport::default()
        };
        let people = match self.people(actor, r, a, &mut rep).await {
            Ok(p) => p,
            Err(e) => {
                note(r, None, format!("people: {e}"));
                HashMap::new()
            }
        };
        if let Err(e) = self.goals(actor, a, &mut rep).await {
            note(r, None, format!("goals: {e}"));
        }
        for l in &a.lists {
            match self.restore_list(actor, r, l).await {
                Ok(()) => rep.lists += 1,
                Err(e) => note(r, None, format!("list {}: {e}", l.name)),
            }
        }
        let me = match self.app.user(actor.user_id).await {
            Ok(u) => u.self_companion,
            Err(e) => {
                note(r, None, format!("sessions: {e}"));
                r.archive = Some(rep);
                return;
            }
        };
        // the score sheets first: the sessions name them (#28)
        let mut sheets: HashMap<String, domain::ids::ScoreSheetId> = HashMap::new();
        for x in &a.sheets {
            match self.restore_sheet(actor, r, x).await {
                Ok(Some(id)) => {
                    sheets.insert(x.id.clone(), id);
                }
                Ok(None) => {}
                Err(e) => note(
                    r,
                    Some(x.entry.clone()),
                    format!("score sheet {}: {e}", x.id),
                ),
            }
        }
        for s in &a.sessions {
            match self.session(actor, r, s, (me, &people), &sheets).await {
                Ok(Some(true)) => rep.sessions += 1,
                Ok(Some(false)) => rep.sessions_existing += 1,
                Ok(None) => rep.sessions_skipped += 1,
                Err(e) => note(r, Some(s.entry.clone()), format!("session {}: {e}", s.id)),
            }
        }
        r.archive = Some(rep);
    }

    /// Every name of the file to a People entry: found by name, or created when the person
    /// asked for it; the others are reported and left out of the sessions.
    async fn people(
        &self,
        actor: Actor,
        r: &ImportRecord,
        a: &Archive,
        rep: &mut ArchiveReport,
    ) -> Result<HashMap<String, CompanionId>, ImportError> {
        let mut known = people_by_name(self, actor).await?;
        let notes: HashMap<String, Option<String>> = a
            .people
            .iter()
            .map(|p| (name_key(&p.name), p.notes.clone()))
            .collect();
        for name in a.names() {
            let key = name_key(&name);
            let note = notes.get(&key).cloned().flatten();
            match known.entry(key) {
                Entry::Occupied(_) => rep.people_matched += 1,
                Entry::Vacant(v) if r.create_people => {
                    let c = self.app.add_person(actor, &name, note).await?;
                    v.insert(c.id);
                    rep.people_created += 1;
                }
                Entry::Vacant(_) => rep.people_unmatched.push(name),
            }
        }
        Ok(known)
    }

    /// Goals: a goal for the same year, group and measure takes the file's target.
    async fn goals(
        &self,
        actor: Actor,
        a: &Archive,
        rep: &mut ArchiveReport,
    ) -> Result<(), ImportError> {
        let have = self.app.goals(actor).await?;
        for g in &a.goals {
            let new = NewGoal {
                year: g.year,
                group: g.group.as_deref().map(KindGroup::parse),
                metric: GoalMetric::parse(&g.metric).map_err(app::AppError::from)?,
                target: g.target,
            };
            let same = have.iter().find(|p| {
                p.goal.year == new.year && p.goal.group == new.group && p.goal.metric == new.metric
            });
            match same {
                Some(p) if p.goal.target == new.target => {}
                Some(p) => {
                    self.app.update_goal(actor, p.goal.id, new).await?;
                }
                None => {
                    self.app.set_goal(actor, new).await?;
                }
            }
            rep.goals += 1;
        }
        Ok(())
    }

    /// The item of an entry row of this file, once the row was imported.
    async fn entry_item(
        &self,
        r: &ImportRecord,
        entry: &str,
    ) -> Result<Option<ItemId>, ImportError> {
        Ok(self
            .store
            .item_for(r.user_id, &r.format, entry)
            .await?
            .map(ItemId))
    }

    /// A list: a new private one in the file's order, or, when the person has a list of that
    /// name, the items it lacks appended.
    async fn restore_list(
        &self,
        actor: Actor,
        r: &ImportRecord,
        l: &ArchiveList,
    ) -> Result<(), ImportError> {
        let mut items: Vec<(ItemId, Option<String>, bool)> = Vec::new();
        let mut unresolved = Vec::new();
        for i in &l.items {
            let here = match &i.entry {
                Some(e) => self.entry_item(r, e).await?,
                None => None,
            };
            let here = match here {
                Some(id) => Some(id),
                None => self.app.item_for_file_row(&i.item).await?.map(|c| c.id),
            };
            match here {
                Some(id) => items.push((id, i.item.note.clone(), i.item.optional)),
                None => unresolved.push(UnresolvedItem {
                    kind: i.item.kind.clone(),
                    title: i.item.title.trim().to_string(),
                    year: i.item.year,
                    ids: i.item.ids.clone(),
                    note: i.item.note.clone(),
                    optional: i.item.optional,
                }),
            }
        }
        let existing = self
            .app
            .lists(actor)
            .await?
            .into_iter()
            .find(|x| x.name == l.name);
        match existing {
            None => {
                self.app
                    .create_list_with(
                        actor,
                        NewList {
                            name: l.name.clone(),
                            description: l.description.clone(),
                            numbered: l.numbered,
                            origin: None,
                            items,
                            unresolved,
                        },
                    )
                    .await?;
            }
            Some(list) => {
                for (id, note, optional) in items {
                    if list.items.iter().any(|i| i.item_id == id) {
                        continue;
                    }
                    self.app.add_to_list(actor, list.id, id, note).await?;
                    if optional {
                        self.app
                            .set_list_item_optional(actor, list.id, id, true)
                            .await?;
                    }
                }
            }
        }
        Ok(())
    }

    /// A session; `None` when its entry row was not imported.
    async fn session(
        &self,
        actor: Actor,
        r: &ImportRecord,
        s: &ArchiveSession,
        (me, people): (CompanionId, &HashMap<String, CompanionId>),
        sheets: &HashMap<String, domain::ids::ScoreSheetId>,
    ) -> Result<Option<bool>, ImportError> {
        let Some(item_id) = self.entry_item(r, &s.entry).await? else {
            return Ok(None);
        };
        let mut participants: Vec<Participant> = Vec::new();
        // a player's position in the file to their People entry (for the sheet values)
        let mut at: HashMap<String, String> = HashMap::new();
        for (n, p) in s.players.iter().enumerate() {
            let id = if p.me {
                Some(me)
            } else {
                p.name
                    .as_deref()
                    .and_then(|n| people.get(&name_key(n)).copied())
            };
            // a name without a People entry is left out (reported with the people)
            let Some(id) = id else { continue };
            if participants.iter().any(|x| x.companion_id == id) {
                continue;
            }
            at.insert(n.to_string(), id.0.to_string());
            participants.push(Participant {
                score: p.score,
                winner: p.winner,
                rank: p.rank,
                team: p.team.clone(),
                faction: p.faction.clone(),
                starting_player: p.starting_player,
                first_play: p.first_play,
                ..Participant::new(id)
            });
        }
        let progress = s
            .progress
            .clone()
            .and_then(|p| serde_json::from_value::<Progress>(p).ok());
        // the view this session goes with: the history entry with the session's event id
        let view = match &s.event {
            Some(event) => {
                let entry = HistoryEntry {
                    date: String::new(),
                    progress: None,
                    event_id: Some(event.clone()),
                };
                let op = op_id(r.user_id, &r.format, &s.entry, &entry, 0);
                self.app
                    .progress(actor, item_id)
                    .await?
                    .into_iter()
                    .find(|e| e.client_op_id == Some(op))
            }
            None => None,
        };
        let new = NewSession {
            started_at: parse_date(&s.started_at),
            duration_minutes: s.duration_minutes,
            location: s.location.clone(),
            notes: s.notes.clone(),
            coop_outcome: s.coop.as_deref().and_then(CoopOutcome::parse),
            incomplete: s.incomplete,
            progress,
            ..NewSession::new(item_id, participants)
        };
        let key = session_key(r.user_id, &r.format, &s.id);
        Ok(Some(
            self.app
                .import_session(
                    actor,
                    key,
                    new,
                    view.as_ref(),
                    session_sheet(s, &at, sheets),
                )
                .await?,
        ))
    }
}

fn note(r: &mut ImportRecord, source_id: Option<String>, message: String) {
    r.errors.push(RowError {
        line: r.total + 1,
        source_id,
        message,
    });
}

/// The sheet of an archive session with its players keyed by their People entries; `None`
/// when the session has none or it cannot be read.
fn session_sheet(
    s: &ArchiveSession,
    at: &HashMap<String, String>,
    sheets: &HashMap<String, domain::ids::ScoreSheetId>,
) -> Option<domain::sheet::SessionSheet> {
    let x: crate::archive::ArchiveSessionSheet = serde_json::from_value(s.sheet.clone()?).ok()?;
    let inputs: domain::sheet::Inputs = serde_json::from_value(x.inputs).ok()?;
    let scored: domain::sheet::Scored = serde_json::from_value(x.scored).ok()?;
    let (inputs, scored) = domain::sheet::rekey(&inputs, &scored, |k| at.get(k).cloned());
    Some(domain::sheet::SessionSheet {
        // the sheet as the import restored it (its id may be derived, DEC-982)
        sheet_id: *sheets.get(&x.sheet)?,
        version: x.version,
        inputs,
        scored,
    })
}

impl Importer {
    /// A score sheet of the archive (#28): made or completed through the app.
    async fn restore_sheet(
        &self,
        actor: Actor,
        r: &ImportRecord,
        x: &crate::archive::ArchiveSheet,
    ) -> Result<Option<domain::ids::ScoreSheetId>, ImportError> {
        let Some(item_id) = self.entry_item(r, &x.entry).await? else {
            return Ok(None);
        };
        let Ok(id) = uuid::Uuid::parse_str(&x.id) else {
            return Ok(None);
        };
        let mut versions = Vec::new();
        for v in &x.versions {
            if let Ok(d) = serde_json::from_value(v.definition.clone()) {
                versions.push((v.version, d));
            }
        }
        Ok(Some(
            self.app
                .restore_sheet(actor, item_id, domain::ids::ScoreSheetId(id), versions)
                .await?,
        ))
    }
}
