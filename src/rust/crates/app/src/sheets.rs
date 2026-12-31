//! Score sheets (#28, DEC-952): made, changed, copied and removed on the instance, a play
//! scored with one, an old play given one (S6), the sheet file (S8) and the stats per
//! category on the game's Plays tab.

use std::collections::{BTreeMap, HashMap};

use domain::Timestamp;
use domain::ids::{CompanionId, GameGroupId, ItemId, ScoreSheetId, SessionId};
use domain::session::{CoopOutcome, Participant, Session};
use domain::sheet::{
    FileError, GameRef, Inputs, LICENCE, Num, ScoreSheet, SessionSheet, SheetDef, SheetFile,
    SheetOrigin, SheetVersion, Stat, def,
};
use domain::user::Actor;

use crate::error::OptionExt;
use crate::ports::RepoError;
use crate::{App, AppError, AppResult};

/// The kind whose plays sheets score (design Q2: board games only in 1.2.0).
pub const SHEET_KIND: &str = "board_game";

/// What a play types into a sheet, as the log sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetInput {
    pub sheet_id: ScoreSheetId,
    pub version: u32,
    pub inputs: Inputs,
}

/// A sheet with the version asked for and whether the reader may change it.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetView {
    pub sheet: ScoreSheet,
    pub version: SheetVersion,
    pub can_change: bool,
    pub maker_name: Option<String>,
}

/// One field's figures over the reader's plays with a sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldStat {
    pub key: String,
    pub stat: Stat,
    /// The aggregate the sheet asks for (max, min, sum or average).
    pub value: Num,
    pub average: Num,
    pub plays: u32,
    /// The play of the best (max or min) value.
    pub best_at: Option<Timestamp>,
}

/// One game group's figures with a sheet (a campaign's running total, design Q8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupStat {
    pub group: GameGroupId,
    pub name: String,
    pub plays: u32,
    pub best_total: Num,
    pub sum_total: Num,
}

/// The stats per category of one sheet over the reader's own plays of a game.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetStats {
    pub sheet: ScoreSheet,
    /// The current version: its labels name the fields.
    pub definition: SheetDef,
    pub plays: u32,
    pub best_total: Option<Num>,
    pub average_total: Option<Num>,
    pub best_at: Option<Timestamp>,
    pub fields: Vec<FieldStat>,
    pub groups: Vec<GroupStat>,
}

fn invalid(e: impl std::fmt::Display) -> AppError {
    domain::DomainError::invalid("sheet", e.to_string()).into()
}

fn clean_note(note: Option<String>) -> AppResult<Option<String>> {
    let note = note.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    if note
        .as_ref()
        .is_some_and(|n| n.chars().count() > domain::sheet::MAX_NOTE)
    {
        return Err(domain::DomainError::invalid("note", "at most 200 characters").into());
    }
    Ok(note)
}

/// Sum `v` into an average with four places.
fn average(sum: Num, n: u32) -> Num {
    Num::int(i64::from(n))
        .and_then(|d| sum.checked_div(d).ok())
        .unwrap_or_default()
}

impl App {
    async fn sheet_item(&self, item: ItemId) -> AppResult<domain::catalog::CatalogItem> {
        let item = self.catalog_item(item).await?;
        if item.kind.as_str() != SHEET_KIND {
            return Err(AppError::Conflict(
                "score sheets are for board games".into(),
            ));
        }
        Ok(item)
    }

    async fn sheet_record(&self, id: ScoreSheetId) -> AppResult<ScoreSheet> {
        self.repos.sheets.sheet(id).await?.found("score sheet")
    }

    fn may_change(actor: Actor, s: &ScoreSheet) -> bool {
        actor.is_admin() || s.owner == Some(actor.user_id)
    }

    /// The sheets of a game that are not removed, oldest first.
    ///
    /// # Errors
    /// Unknown item; storage errors.
    pub async fn item_sheets(&self, _actor: Actor, item: ItemId) -> AppResult<Vec<ScoreSheet>> {
        let mut v = self.repos.sheets.sheets_of_item(item).await?;
        v.retain(|s| s.removed_at.is_none());
        Ok(v)
    }

    /// A sheet with its current version (`version`: that one; plays show their version).
    ///
    /// # Errors
    /// Unknown sheet or version.
    pub async fn sheet_view(
        &self,
        actor: Actor,
        id: ScoreSheetId,
        version: Option<u32>,
    ) -> AppResult<SheetView> {
        let sheet = self.sheet_record(id).await?;
        let v = self
            .repos
            .sheets
            .version(id, version.unwrap_or(sheet.current_version))
            .await?
            .found("sheet version")?;
        let maker_name = match sheet.owner {
            Some(o) => self.user_opt(o).await?.map(|u| u.display_name),
            None => None,
        };
        Ok(SheetView {
            can_change: Self::may_change(actor, &sheet),
            sheet,
            version: v,
            maker_name,
        })
    }

    /// Every version of a sheet, oldest first.
    ///
    /// # Errors
    /// Unknown sheet.
    pub async fn sheet_versions(
        &self,
        _actor: Actor,
        id: ScoreSheetId,
    ) -> AppResult<Vec<SheetVersion>> {
        self.sheet_record(id).await?;
        Ok(self.repos.sheets.versions(id).await?)
    }

    /// Make a sheet for a board game. The maker agrees that it is public domain (CC0,
    /// DEC-952 S8); without the agreement nothing is made.
    ///
    /// # Errors
    /// Not a board game, no agreement, a definition that breaks a rule.
    pub async fn create_sheet(
        &self,
        actor: Actor,
        item: ItemId,
        definition: SheetDef,
        note: Option<String>,
        cc0: bool,
    ) -> AppResult<ScoreSheet> {
        self.new_sheet(actor, item, definition, note, cc0, SheetOrigin::Made)
            .await
    }

    async fn new_sheet(
        &self,
        actor: Actor,
        item: ItemId,
        definition: SheetDef,
        note: Option<String>,
        cc0: bool,
        origin: SheetOrigin,
    ) -> AppResult<ScoreSheet> {
        if !cc0 {
            return Err(domain::DomainError::invalid(
                "cc0",
                "the maker agrees that the sheet is public domain (CC0)",
            )
            .into());
        }
        self.sheet_item(item).await?;
        definition.validate().map_err(invalid)?;
        let note = clean_note(note)?;
        let now = self.now();
        let sheet = ScoreSheet {
            id: ScoreSheetId(self.uuid()),
            item_id: item,
            owner: Some(actor.user_id),
            kind: definition.kind,
            name: definition.name.clone(),
            default_language: definition.default_language.clone(),
            current_version: 1,
            origin,
            cc0_agreed_at: now,
            removed_at: None,
            created_at: now,
            updated_at: now,
        };
        let version = SheetVersion {
            sheet_id: sheet.id,
            version: 1,
            definition,
            note,
            used: false,
            created_by: Some(actor.user_id),
            created_at: now,
        };
        self.repos.sheets.put(&sheet, &version).await?;
        Ok(sheet)
    }

    /// Save a changed sheet (its maker or an admin): a current version no play used is
    /// overwritten, a used one is frozen and the change becomes the next version (Q6).
    ///
    /// # Errors
    /// Not the maker or an admin, a removed sheet, a definition that breaks a rule.
    pub async fn change_sheet(
        &self,
        actor: Actor,
        id: ScoreSheetId,
        definition: SheetDef,
        note: Option<String>,
    ) -> AppResult<SheetView> {
        let mut sheet = self.sheet_record(id).await?;
        if !Self::may_change(actor, &sheet) {
            return Err(AppError::Forbidden);
        }
        if definition.kind != sheet.kind {
            return Err(invalid("the kind of a sheet stays"));
        }
        definition.validate().map_err(invalid)?;
        let note = clean_note(note)?;
        // two tries: a play may freeze the current version between the read and the write
        for _ in 0..2 {
            let current = self
                .repos
                .sheets
                .version(id, sheet.current_version)
                .await?
                .found("sheet version")?;
            if current.definition == definition && current.note == note {
                return self.sheet_view(actor, id, None).await;
            }
            let number = if current.used {
                sheet.current_version + 1
            } else {
                sheet.current_version
            };
            let now = self.now();
            let mut next = sheet.clone();
            next.current_version = number;
            next.name = definition.name.clone();
            next.default_language = definition.default_language.clone();
            next.updated_at = now;
            let version = SheetVersion {
                sheet_id: id,
                version: number,
                definition: definition.clone(),
                note: note.clone(),
                used: false,
                created_by: Some(actor.user_id),
                created_at: now,
            };
            match self.repos.sheets.put(&next, &version).await {
                Ok(()) => return self.sheet_view(actor, id, None).await,
                Err(RepoError::Duplicate(_)) => sheet = self.sheet_record(id).await?,
                Err(e) => return Err(e.into()),
            }
        }
        Err(AppError::Conflict("the sheet changed meanwhile".into()))
    }

    /// "Make my own version": a copy of the sheet's current version that the actor makes
    /// (a house rule), remembering where it came from.
    ///
    /// # Errors
    /// Unknown sheet, no CC0 agreement.
    pub async fn copy_sheet(
        &self,
        actor: Actor,
        id: ScoreSheetId,
        cc0: bool,
    ) -> AppResult<ScoreSheet> {
        let view = self.sheet_view(actor, id, None).await?;
        self.new_sheet(
            actor,
            view.sheet.item_id,
            view.version.definition,
            None,
            cc0,
            SheetOrigin::Copy {
                sheet: id,
                version: view.version.version,
            },
        )
        .await
    }

    /// Hide a sheet from the lists (its maker or an admin); plays keep it. `false` shows it
    /// again.
    ///
    /// # Errors
    /// Not the maker or an admin.
    pub async fn remove_sheet(
        &self,
        actor: Actor,
        id: ScoreSheetId,
        removed: bool,
    ) -> AppResult<ScoreSheet> {
        let mut sheet = self.sheet_record(id).await?;
        if !Self::may_change(actor, &sheet) {
            return Err(AppError::Forbidden);
        }
        sheet.removed_at = if removed { Some(self.now()) } else { None };
        sheet.updated_at = self.now();
        self.repos.sheets.update_sheet(&sheet).await?;
        Ok(sheet)
    }

    /// The sheet file of the current version (S8: its maker and admins only).
    ///
    /// # Errors
    /// Not the maker or an admin.
    pub async fn sheet_file(&self, actor: Actor, id: ScoreSheetId) -> AppResult<SheetFile> {
        let view = self.sheet_view(actor, id, None).await?;
        if !view.can_change {
            return Err(AppError::Forbidden);
        }
        let item = self.catalog_item(view.sheet.item_id).await?;
        Ok(SheetFile {
            format: def::FORMAT.into(),
            version: def::FORMAT_VERSION,
            id: Some(id.0.to_string()),
            sheet_version: Some(view.version.version),
            game: game_ref(&item),
            licence: LICENCE.into(),
            forked_from: match view.sheet.origin {
                SheetOrigin::Copy { sheet, .. } => Some(sheet.0.to_string()),
                _ => None,
            },
            sheet: view.version.definition,
        })
    }

    /// Import a sheet file for `item`, or else for the board game the file's Wikidata id
    /// names. The importer becomes its maker; the file is public domain already.
    ///
    /// # Errors
    /// A file that is not a sheet file of a version this build reads, no game found.
    pub async fn import_sheet_file(
        &self,
        actor: Actor,
        item: Option<ItemId>,
        text: &str,
    ) -> AppResult<ScoreSheet> {
        let file = SheetFile::read(text).map_err(|e| match e {
            FileError::Invalid(d) => invalid(d),
            other => domain::DomainError::invalid("file", other.to_string()).into(),
        })?;
        let item = if let Some(i) = item {
            i
        } else {
            let qid = file
                .game
                .wikidata
                .as_deref()
                .ok_or(AppError::NotFound("game"))?;
            let kind = domain::kind::KindId::new(SHEET_KIND)?;
            self.repos
                .catalog
                .by_external_id(&kind, &domain::catalog::ExternalId::new("wikidata", qid))
                .await?
                .found("game")?
                .id
        };
        self.new_sheet(
            actor,
            item,
            file.sheet,
            None,
            true,
            SheetOrigin::File {
                id: file.id,
                version: file.sheet_version,
            },
        )
        .await
    }

    /// Score a play with a sheet: the server computes the totals again (never the browser's)
    /// and writes them into the players' scores; the winners follow the sheet's rule (a rule
    /// `none` keeps the winners chosen); a co-op play without a result takes the sheet's
    /// threshold, else "no result".
    pub(crate) async fn apply_sheet(
        &self,
        item: ItemId,
        input: &SheetInput,
        participants: &mut [Participant],
        coop: &mut Option<CoopOutcome>,
    ) -> AppResult<SessionSheet> {
        let sheet = self.sheet_record(input.sheet_id).await?;
        if sheet.item_id != item {
            return Err(invalid("the sheet is for another game"));
        }
        let v = self
            .repos
            .sheets
            .version(input.sheet_id, input.version)
            .await?
            .found("sheet version")?;
        let def = &v.definition;
        let players: Vec<String> = participants
            .iter()
            .map(|p| p.companion_id.0.to_string())
            .collect();
        let scored = domain::sheet::score(def, &input.inputs, &players).map_err(invalid)?;
        // frozen before the play is written: a change saved meanwhile becomes a new version
        self.repos
            .sheets
            .mark_used(input.sheet_id, input.version)
            .await?;
        if self
            .repos
            .sheets
            .version(input.sheet_id, input.version)
            .await?
            .is_none_or(|again| again.definition != v.definition)
        {
            return Err(AppError::Conflict("the sheet changed meanwhile".into()));
        }
        for p in participants.iter_mut() {
            let key = p.companion_id.0.to_string();
            p.score = scored.totals.get(&key).map(|t| t.to_f64());
            if !def.result.coop && def.result.winner != def::Winner::None {
                p.winner = scored.winners.contains(&key);
            }
            if def.result.coop {
                p.winner = false;
            }
        }
        if def.result.coop {
            if coop.is_none() {
                *coop = Some(match domain::sheet::score::coop_won(def, &scored) {
                    Some(true) => CoopOutcome::Won,
                    Some(false) => CoopOutcome::Lost,
                    None => CoopOutcome::NoResult,
                });
            }
        } else {
            *coop = None;
        }
        Ok(SessionSheet {
            sheet_id: input.sheet_id,
            version: input.version,
            inputs: input.inputs.clone(),
            scored,
        })
    }

    /// Give one of the actor's plays a sheet, or score it again (S6): the plain scores are
    /// replaced by the sheet's totals (the page asked first). Copies others hold already do
    /// not change (only undo and delete travel, DEC-900); changing one's own copy makes it
    /// one's own for good.
    ///
    /// # Errors
    /// Not the actor's play, not a board game play, values that do not fit.
    pub async fn score_session(
        &self,
        actor: Actor,
        id: SessionId,
        input: SheetInput,
        coop: Option<CoopOutcome>,
    ) -> AppResult<Session> {
        let mut s = self.repos.sessions.get(id).await?.found("session")?;
        if s.owner != actor.user_id {
            return Err(AppError::Forbidden);
        }
        self.sheet_item(s.item_id).await?;
        let mut outcome = coop.or(s.coop_outcome);
        let sheet = self
            .apply_sheet(s.item_id, &input, &mut s.participants, &mut outcome)
            .await?;
        s.coop_outcome = outcome;
        s.sheet = Some(sheet);
        if s.copied_from.is_some() {
            s.copy_kept = true;
        }
        s.validate()?;
        self.repos.sessions.update(&s).await?;
        self.repos
            .sheets
            .mark_used(input.sheet_id, input.version)
            .await?;
        self.publish_session(&s).await?;
        Ok(s)
    }

    /// The stats per category of every sheet the actor's own plays of `item` used: per stat
    /// field the aggregate and average (a player field: the actor's own value), the best and
    /// average total, and per game group the plays, the best and the running total.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn sheet_stats(&self, actor: Actor, item: ItemId) -> AppResult<Vec<SheetStats>> {
        let mine = self.own_entries(actor).await?;
        let plays: Vec<Session> = self
            .repos
            .sessions
            .by_owner(actor.user_id)
            .await?
            .into_iter()
            .filter(|s| s.item_id == item && s.sheet.is_some())
            .collect();
        let mut by_sheet: BTreeMap<ScoreSheetId, Vec<&Session>> = BTreeMap::new();
        for s in &plays {
            if let Some(x) = &s.sheet {
                by_sheet.entry(x.sheet_id).or_default().push(s);
            }
        }
        let groups: HashMap<GameGroupId, String> = self
            .repos
            .companions
            .game_groups(actor.user_id)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|g| (g.id, g.name))
            .collect();
        let mut out = Vec::new();
        for (id, sessions) in by_sheet {
            let Some(sheet) = self.repos.sheets.sheet(id).await? else {
                continue;
            };
            let Some(current) = self.repos.sheets.version(id, sheet.current_version).await? else {
                continue;
            };
            out.push(stats_of(
                sheet,
                current.definition,
                &sessions,
                &mine,
                &groups,
            ));
        }
        Ok(out)
    }
}

fn game_ref(item: &domain::catalog::CatalogItem) -> GameRef {
    GameRef {
        wikidata: item
            .external_ids
            .iter()
            .find(|e| e.namespace == "wikidata")
            .map(|e| e.value.clone()),
        bgg: item.attributes.get("bgg_id").and_then(|v| match v {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        }),
        title: item.title.clone(),
    }
}

/// The part of a play that stands for the reader: the table, or their own player.
fn own_part<'a>(
    x: &'a SessionSheet,
    s: &Session,
    mine: &[CompanionId],
) -> Option<&'a domain::sheet::PartScore> {
    let me = s
        .participants
        .iter()
        .find(|p| mine.contains(&p.companion_id))?;
    x.scored.players.get(&me.companion_id.0.to_string())
}

fn total_of(x: &SessionSheet, s: &Session, mine: &[CompanionId], coop: bool) -> Option<Num> {
    if coop {
        return Some(x.scored.table.total);
    }
    let me = s
        .participants
        .iter()
        .find(|p| mine.contains(&p.companion_id))?;
    x.scored.totals.get(&me.companion_id.0.to_string()).copied()
}

fn stats_of(
    sheet: ScoreSheet,
    def: SheetDef,
    sessions: &[&Session],
    mine: &[CompanionId],
    group_names: &HashMap<GameGroupId, String>,
) -> SheetStats {
    let coop = def.result.coop;
    let lowest = def.result.winner == def::Winner::Lowest;
    let better = |a: Num, b: Num| if lowest { a < b } else { a > b };
    let mut totals: Vec<(Num, Timestamp)> = Vec::new();
    let mut groups: BTreeMap<GameGroupId, (u32, Num, Num)> = BTreeMap::new();
    for s in sessions {
        let Some(x) = &s.sheet else { continue };
        if let Some(t) = total_of(x, s, mine, coop) {
            totals.push((t, s.started_at));
            if let Some(g) = s.game_group_id {
                let e = groups.entry(g).or_insert((0, t, Num::ZERO));
                e.0 += 1;
                if better(t, e.1) {
                    e.1 = t;
                }
                e.2 = e.2.checked_add(t).unwrap_or(e.2);
            }
        }
    }
    let mut best: Option<(Num, Timestamp)> = None;
    let mut sum = Num::ZERO;
    for (t, at) in &totals {
        if best.is_none_or(|(b, _)| better(*t, b)) {
            best = Some((*t, *at));
        }
        sum = sum.checked_add(*t).unwrap_or(sum);
    }
    let n = u32::try_from(totals.len()).unwrap_or(u32::MAX);
    let mut fields = Vec::new();
    for f in def.fields.iter().filter(|f| f.stat != Stat::None) {
        let mut vals: Vec<(Num, Timestamp)> = Vec::new();
        for s in sessions {
            let Some(x) = &s.sheet else { continue };
            // a field counts only in plays whose version has it and ticked its module
            if f.module
                .as_ref()
                .is_some_and(|m| !x.inputs.modules.contains(m))
            {
                continue;
            }
            let part = if f.scope == domain::sheet::Scope::Table {
                Some(&x.scored.table)
            } else {
                own_part(x, s, mine)
            };
            let Some(part) = part else { continue };
            let src = if f.kind == domain::sheet::FieldType::Info {
                &part.values
            } else {
                &part.points
            };
            if let Some(v) = src.get(&f.key) {
                vals.push((*v, s.started_at));
            }
        }
        if vals.is_empty() {
            continue;
        }
        let count = u32::try_from(vals.len()).unwrap_or(u32::MAX);
        let total = vals
            .iter()
            .fold(Num::ZERO, |a, (v, _)| a.checked_add(*v).unwrap_or(a));
        let max = vals.iter().max_by_key(|(v, _)| *v).copied();
        let min = vals.iter().min_by_key(|(v, _)| *v).copied();
        let avg = average(total, count);
        let (value, best_at) = match f.stat {
            Stat::Max => (max.map(|m| m.0).unwrap_or_default(), max.map(|m| m.1)),
            Stat::Min => (min.map(|m| m.0).unwrap_or_default(), min.map(|m| m.1)),
            Stat::Sum => (total, None),
            Stat::Average | Stat::None => (avg, None),
        };
        fields.push(FieldStat {
            key: f.key.clone(),
            stat: f.stat,
            value,
            average: avg,
            plays: count,
            best_at,
        });
    }
    let mut groups: Vec<GroupStat> = groups
        .into_iter()
        .map(|(g, (plays, best_total, sum_total))| GroupStat {
            group: g,
            name: group_names.get(&g).cloned().unwrap_or_default(),
            plays,
            best_total,
            sum_total,
        })
        .collect();
    groups.sort_by(|a, b| b.plays.cmp(&a.plays).then(a.name.cmp(&b.name)));
    SheetStats {
        sheet,
        definition: def,
        plays: n,
        best_total: best.map(|b| b.0),
        average_total: (n > 0).then(|| average(sum, n)),
        best_at: best.map(|b| b.1),
        fields,
        groups,
    }
}

impl App {
    /// A sheet of a personal archive (#40, #28): the sheet `id` with the versions `versions`
    /// for the game `item`. A sheet of that id on this instance (a restore where it was made)
    /// gets only the versions it lacks; else it is made with that id, the importer as its
    /// maker (the file's sheets are public domain) and the origin "archive".
    ///
    /// # Errors
    /// Not a board game, a definition that breaks a rule, a sheet of that id for another game.
    pub async fn restore_sheet(
        &self,
        actor: Actor,
        item: ItemId,
        id: ScoreSheetId,
        versions: Vec<(u32, SheetDef)>,
    ) -> AppResult<ScoreSheetId> {
        self.sheet_item(item).await?;
        // the sheet of that id is for another game (another person's item of the same title on
        // this instance): the restore gets its own sheet, its id derived from both
        let id = match self.repos.sheets.sheet(id).await? {
            Some(s) if s.item_id != item => {
                ScoreSheetId(uuid::Uuid::new_v5(&id.0, item.0.as_bytes()))
            }
            _ => id,
        };
        for (_, d) in &versions {
            d.validate().map_err(invalid)?;
        }
        let Some(newest) = versions.iter().map(|(v, _)| *v).max() else {
            return Ok(id);
        };
        let now = self.now();
        let mut sheet = match self.repos.sheets.sheet(id).await? {
            Some(s) if s.item_id != item => {
                return Err(AppError::Conflict("the sheet is for another game".into()));
            }
            Some(s) => s,
            None => {
                let d = &versions
                    .iter()
                    .find(|(v, _)| *v == newest)
                    .found("sheet version")?
                    .1;
                ScoreSheet {
                    id,
                    item_id: item,
                    owner: Some(actor.user_id),
                    kind: d.kind,
                    name: d.name.clone(),
                    default_language: d.default_language.clone(),
                    current_version: newest,
                    origin: SheetOrigin::Archive,
                    cc0_agreed_at: now,
                    removed_at: None,
                    created_at: now,
                    updated_at: now,
                }
            }
        };
        sheet.current_version = sheet.current_version.max(newest);
        for (v, definition) in versions {
            if self.repos.sheets.version(id, v).await?.is_some() {
                continue;
            }
            let version = SheetVersion {
                sheet_id: id,
                version: v,
                definition,
                note: None,
                used: true,
                created_by: Some(actor.user_id),
                created_at: now,
            };
            self.repos.sheets.put(&sheet, &version).await?;
        }
        Ok(id)
    }

    /// Whether the sheet `id` has the version `version` for the game `item`.
    pub(crate) async fn sheet_version_of(
        &self,
        item: ItemId,
        id: ScoreSheetId,
        version: u32,
    ) -> AppResult<bool> {
        Ok(self
            .repos
            .sheets
            .sheet(id)
            .await?
            .is_some_and(|s| s.item_id == item)
            && self.repos.sheets.version(id, version).await?.is_some())
    }
}
