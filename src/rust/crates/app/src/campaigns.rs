//! Campaigns (part 2 of #28, DEC-978, DEC-983): a campaign sheet followed by one game group
//! over many plays of a per-game sheet. A campaign is the person's own record (the group is
//! theirs); its state is computed from its plays when it is read, so an undone play moves
//! back by itself. The blocks and the walk are in `score-sheet` (generic, DEC-980).

use std::collections::{BTreeMap, BTreeSet};

use domain::ids::{CampaignId, GameGroupId, ItemId, ScoreSheetId};
use domain::session::Session;
use domain::sheet::campaign::{CampaignBlocks, CampaignPlay, CampaignState, progress};
use domain::sheet::{Campaign, Num, SheetDef, SheetKind};
use domain::user::Actor;

use crate::error::OptionExt;
use crate::{App, AppError, AppResult};

/// The longest campaign name.
pub const MAX_CAMPAIGN_NAME: usize = 80;

/// A change of [`App::change_campaign`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CampaignChange {
    /// Place a step for the oldest play with steps to place.
    Place(domain::sheet::campaign::Dot),
    /// Take back the newest step placed.
    Unplace,
    /// An achievement (checklist item) ticked by hand, or not.
    Tick(String, bool),
    /// The end date (none: open).
    End(Option<chrono::NaiveDate>),
}

/// Input of [`App::create_campaign`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewCampaign {
    pub sheet_id: ScoreSheetId,
    pub game_sheet_id: ScoreSheetId,
    pub group: GameGroupId,
    pub name: String,
    pub started_on: chrono::NaiveDate,
    pub ended_on: Option<chrono::NaiveDate>,
}

/// A play of a campaign with its number and what it did.
#[derive(Debug, Clone, PartialEq)]
pub struct CampaignPlayView {
    pub session: Session,
    pub number: u32,
    pub result: Num,
}

/// A campaign as its page shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct CampaignView {
    pub campaign: Campaign,
    pub item_id: ItemId,
    pub group_name: String,
    /// The campaign sheet's version the campaign follows.
    pub definition: SheetDef,
    pub state: CampaignState,
    pub plays: Vec<CampaignPlayView>,
}

impl CampaignView {
    /// The number the next play gets, and the modules it may count.
    #[must_use]
    pub fn next(&self) -> (u32, BTreeSet<String>) {
        let n = u32::try_from(self.plays.len())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        (n, self.state.modules_for(n))
    }

    /// Whether a play on `day` belongs to the campaign by its dates.
    #[must_use]
    pub fn open_on(&self, day: chrono::NaiveDate) -> bool {
        day >= self.campaign.started_on && self.campaign.ended_on.is_none_or(|e| day <= e)
    }
}

/// The result a play brings to the campaign: the table's total of a co-op sheet, else the
/// highest player's total.
fn result_of(s: &Session, coop: bool) -> Option<Num> {
    let x = s.sheet.as_ref()?;
    if coop {
        Some(x.scored.table.total)
    } else {
        x.scored.totals.values().max().copied()
    }
}

impl App {
    async fn own_campaign(&self, actor: Actor, id: CampaignId) -> AppResult<Campaign> {
        let c = self.repos.sheets.campaign(id).await?.found("campaign")?;
        if c.owner != actor.user_id {
            return Err(AppError::NotFound("campaign"));
        }
        Ok(c)
    }

    /// Start a campaign: a campaign sheet of a game, the game's per-game sheet whose plays
    /// count, and one of the person's game groups.
    ///
    /// # Errors
    /// Not a campaign sheet, a per-game sheet of another game, a group of someone else, a
    /// name of the wrong length, an end before the start.
    pub async fn create_campaign(&self, actor: Actor, new: NewCampaign) -> AppResult<Campaign> {
        let sheet = self
            .repos
            .sheets
            .sheet(new.sheet_id)
            .await?
            .found("score sheet")?;
        let game = self
            .repos
            .sheets
            .sheet(new.game_sheet_id)
            .await?
            .found("score sheet")?;
        if sheet.kind != SheetKind::Campaign || game.kind != SheetKind::Game {
            return Err(domain::DomainError::invalid(
                "sheet",
                "a campaign sheet and a per-game sheet",
            )
            .into());
        }
        if sheet.item_id != game.item_id {
            return Err(domain::DomainError::invalid(
                "sheet",
                "the sheets are for different games",
            )
            .into());
        }
        self.own_game_group(actor, new.group).await?;
        let name = new.name.trim().to_string();
        if name.is_empty() || name.chars().count() > MAX_CAMPAIGN_NAME {
            return Err(domain::DomainError::invalid("name", "1 to 80 characters").into());
        }
        if new.ended_on.is_some_and(|e| e < new.started_on) {
            return Err(domain::DomainError::invalid("ended_on", "before the start").into());
        }
        let now = self.now();
        let c = Campaign {
            id: CampaignId(self.uuid()),
            owner: actor.user_id,
            sheet_id: sheet.id,
            sheet_version: sheet.current_version,
            game_sheet_id: game.id,
            game_group_id: new.group,
            name,
            started_on: new.started_on,
            ended_on: new.ended_on,
            placements: BTreeMap::new(),
            ticked: BTreeMap::new(),
            created_at: now,
            updated_at: now,
        };
        // the campaign follows the version it was started with: frozen
        self.repos
            .sheets
            .mark_used(c.sheet_id, c.sheet_version)
            .await?;
        self.repos.sheets.put_campaign(&c).await?;
        Ok(c)
    }

    /// The person's campaigns of a game.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn item_campaigns(&self, actor: Actor, item: ItemId) -> AppResult<Vec<CampaignView>> {
        let mut out = Vec::new();
        for c in self.repos.sheets.campaigns_of(actor.user_id).await? {
            let view = self.view_campaign(actor, c).await?;
            if view.item_id == item {
                out.push(view);
            }
        }
        Ok(out)
    }

    /// A campaign of the person with its state.
    ///
    /// # Errors
    /// Unknown or someone else's campaign.
    pub async fn campaign(&self, actor: Actor, id: CampaignId) -> AppResult<CampaignView> {
        let c = self.own_campaign(actor, id).await?;
        self.view_campaign(actor, c).await
    }

    async fn view_campaign(&self, actor: Actor, c: Campaign) -> AppResult<CampaignView> {
        let sheet = self
            .repos
            .sheets
            .sheet(c.sheet_id)
            .await?
            .found("score sheet")?;
        let def = self
            .repos
            .sheets
            .version(c.sheet_id, c.sheet_version)
            .await?
            .found("sheet version")?
            .definition;
        let blocks = def.campaign.clone().unwrap_or_default();
        let group_name = self
            .repos
            .companions
            .game_group(c.game_group_id)
            .await?
            .map(|g| g.name)
            .unwrap_or_default();
        let tz = crate::time_zone::zone_of(&self.user(actor.user_id).await?);
        let mut sessions: Vec<Session> = self
            .repos
            .sessions
            .by_owner(actor.user_id)
            .await?
            .into_iter()
            .filter(|s| {
                s.game_group_id == Some(c.game_group_id)
                    && s.sheet
                        .as_ref()
                        .is_some_and(|x| x.sheet_id == c.game_sheet_id)
            })
            .filter(|s| {
                let day = tz.date(s.started_at);
                day >= c.started_on && c.ended_on.is_none_or(|e| day <= e)
            })
            .collect();
        sessions.sort_by_key(|s| (s.started_at, s.id.0));
        let mut coop = BTreeMap::new();
        let mut plays = Vec::new();
        let mut steps = Vec::new();
        for s in sessions {
            let Some(x) = &s.sheet else { continue };
            let is_coop = if let Some(c) = coop.get(&x.version) {
                *c
            } else {
                let c = self
                    .repos
                    .sheets
                    .version(x.sheet_id, x.version)
                    .await?
                    .is_some_and(|v| v.definition.result.coop);
                coop.insert(x.version, c);
                c
            };
            let Some(result) = result_of(&s, is_coop) else {
                continue;
            };
            let id = s.id.0.to_string();
            steps.push(CampaignPlay {
                placed: c.placements.get(&id).cloned().unwrap_or_default(),
                id,
                result,
            });
            let number = u32::try_from(plays.len() + 1).unwrap_or(u32::MAX);
            plays.push(CampaignPlayView {
                session: s,
                number,
                result,
            });
        }
        let state = progress(&blocks, &steps, &c.ticked);
        Ok(CampaignView {
            item_id: sheet.item_id,
            group_name,
            definition: def,
            state,
            plays,
            campaign: c,
        })
    }

    /// Change a campaign: place a step for the oldest play with steps to place (it must be
    /// reachable), take back the newest step placed, tick an achievement by hand or untick
    /// it, set the end date.
    ///
    /// # Errors
    /// Someone else's campaign, a step that cannot be placed now or no steps to place, an
    /// item the checklist does not have, an end before the start.
    pub async fn change_campaign(
        &self,
        actor: Actor,
        id: CampaignId,
        change: CampaignChange,
    ) -> AppResult<CampaignView> {
        let mut c = self.own_campaign(actor, id).await?;
        let view = self.view_campaign(actor, c.clone()).await?;
        let blocks: CampaignBlocks = view.definition.campaign.clone().unwrap_or_default();
        match change {
            CampaignChange::Place(dot) => {
                let play = view
                    .state
                    .open_play()
                    .ok_or_else(|| AppError::Conflict("no steps to place".into()))?;
                if !view.state.reachable.contains(&dot) {
                    return Err(domain::DomainError::invalid("step", "not reachable now").into());
                }
                c.placements.entry(play.id.clone()).or_default().push(dot);
            }
            CampaignChange::Unplace => {
                // the newest step placed: of the newest play with steps placed
                let newest = view
                    .state
                    .plays
                    .iter()
                    .rev()
                    .find(|p| !p.placed.is_empty())
                    .map(|p| p.id.clone())
                    .ok_or_else(|| AppError::Conflict("no step placed".into()))?;
                if let Some(list) = c.placements.get_mut(&newest) {
                    list.pop();
                    if list.is_empty() {
                        c.placements.remove(&newest);
                    }
                }
            }
            CampaignChange::Tick(item, on) => {
                if !blocks.items().contains(item.as_str()) {
                    return Err(
                        domain::DomainError::invalid("item", "no such checklist item").into(),
                    );
                }
                if on {
                    let plays = u32::try_from(view.plays.len()).unwrap_or(u32::MAX);
                    c.ticked.entry(item).or_insert(plays);
                } else {
                    c.ticked.remove(&item);
                }
            }
            CampaignChange::End(e) => {
                if e.is_some_and(|e| e < c.started_on) {
                    return Err(domain::DomainError::invalid("ended_on", "before the start").into());
                }
                c.ended_on = e;
            }
        }
        c.updated_at = self.now();
        self.repos.sheets.put_campaign(&c).await?;
        self.view_campaign(actor, c).await
    }

    /// Delete a campaign (its plays stay).
    ///
    /// # Errors
    /// Someone else's campaign.
    pub async fn delete_campaign(&self, actor: Actor, id: CampaignId) -> AppResult<()> {
        self.own_campaign(actor, id).await?;
        self.repos.sheets.delete_campaign(id).await?;
        Ok(())
    }
}
