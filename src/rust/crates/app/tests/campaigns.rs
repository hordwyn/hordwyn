//! Campaigns (part 2 of #28, DEC-978, DEC-983, DEC-984): a campaign sheet followed by a game
//! group over the plays of a per-game sheet. The ladder rounds each result down to a row and
//! logs the game numbers; the group places each play's steps on the track freely, split
//! across branches, connected to the start; a station unlocks a module for the next play,
//! which keeps a snapshot of its modules; an achievement ticked by hand unlocks a checklist
//! item; an undone play restores the track and the ladder log. Neutral labels only.

mod common;

use app::{AppError, CampaignChange, NewCampaign, NewSession, SheetInput};
use domain::ids::{CompanionId, ItemId};
use domain::session::Participant;
use domain::sheet::campaign::Dot;
use domain::sheet::{Inputs, Num, SheetDef, Value};
use domain::user::Actor;
use testkit::TestEnv;

/// A co-op per-game sheet: a score for the table, and a module "extra" with a count.
fn game_sheet() -> SheetDef {
    serde_json::from_value(serde_json::json!({
        "default_language": "en",
        "name": {"en": "Per game"},
        "result": {"winner": "none", "coop": true},
        "modules": [{"key": "extra", "label": {"en": "Extra"}}],
        "fields": [
            {"key": "score", "label": {"en": "Score"}, "type": "number", "scope": "table"},
            {"key": "bonus", "label": {"en": "Bonus"}, "type": "count", "points": 2, "scope": "table", "module": "extra"}
        ]
    }))
    .unwrap()
}

/// The ladder: 0 one step, 100 two, 120 three, 140 four. The track: start -3- first
/// (unlocks "extra"; a reward on step 2), start -2- side (unlocks the label "Side way").
/// The checklist: "rule" (no score line) unlocked by the achievement "feat" ticked by hand.
fn campaign_sheet() -> SheetDef {
    serde_json::from_value(serde_json::json!({
        "kind": "campaign",
        "default_language": "en",
        "name": {"en": "The long run"},
        "campaign": {
            "ladder": {"rows": [
                {"at": 0, "label": {"en": "0-99"}, "steps": 1},
                {"at": 100, "label": {"en": "100"}, "steps": 2},
                {"at": 120, "label": {"en": "120"}, "steps": 3},
                {"at": 140, "label": {"en": "140"}, "steps": 4}
            ]},
            "track": {
                "start": "start",
                "stations": [
                    {"key": "start", "label": {"en": "Start"}},
                    {"key": "first", "label": {"en": "First box"},
                     "unlocks": [{"type": "module", "key": "extra"}]},
                    {"key": "side", "label": {"en": "Side"},
                     "unlocks": [{"type": "label", "label": {"en": "Side way"}}]}
                ],
                "paths": [
                    {"from": "start", "to": "first", "steps": 3,
                     "rewards": [{"at": 2, "label": {"en": "A token"}}]},
                    {"from": "start", "to": "side", "steps": 2}
                ]
            },
            "checklist": [{"key": "g1", "label": {"en": "Group 1"}, "items": [
                {"key": "feat", "label": {"en": "Feat"}, "unlocks": [{"type": "item", "key": "rule"}]},
                {"key": "rule", "label": {"en": "A new rule"}}
            ]}]
        }
    }))
    .unwrap()
}

struct Setup {
    env: TestEnv,
    robin: Actor,
    me: CompanionId,
    game: ItemId,
    game_sheet: domain::ids::ScoreSheetId,
    campaign_sheet: domain::ids::ScoreSheetId,
    group: domain::ids::GameGroupId,
    campaign: domain::ids::CampaignId,
}

fn day(d: u32) -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 3, d).unwrap()
}

fn start() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()
}

async fn setup() -> Setup {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let game = common::item(&env.app, "board_game", "Tiles").await;
    let anna = env.app.create_companion(robin, "Anna").await.unwrap();
    let group = env
        .app
        .create_game_group(
            robin,
            app::GameGroupInput {
                name: "Weekend".into(),
                members: vec![anna.id],
            },
        )
        .await
        .unwrap()
        .id;
    let gs = env
        .app
        .create_sheet(robin, game.id, game_sheet(), None, true)
        .await
        .unwrap();
    let cs = env
        .app
        .create_sheet(robin, game.id, campaign_sheet(), None, true)
        .await
        .unwrap();
    let campaign = env
        .app
        .create_campaign(
            robin,
            NewCampaign {
                sheet_id: cs.id,
                game_sheet_id: gs.id,
                group,
                name: "Our run".into(),
                started_on: start(),
                ended_on: None,
            },
        )
        .await
        .unwrap()
        .id;
    let me = env.app.user(robin.user_id).await.unwrap().self_companion;
    Setup {
        env,
        robin,
        me,
        game: game.id,
        game_sheet: gs.id,
        campaign_sheet: cs.id,
        group,
        campaign,
    }
}

impl Setup {
    /// A play of the group on day `d` of March with `score`, the modules `modules` ticked
    /// (`bonus` 3 when "extra" is one).
    async fn play(
        &self,
        d: u32,
        score: &str,
        modules: &[&str],
    ) -> (domain::ids::SessionId, domain::ids::EventId) {
        let mut inputs = Inputs::default();
        inputs
            .table
            .insert("score".into(), Value::Number(Num::parse(score).unwrap()));
        for m in modules {
            inputs.modules.insert((*m).to_string());
        }
        if modules.contains(&"extra") {
            inputs
                .table
                .insert("bonus".into(), Value::Number(Num::parse("3").unwrap()));
        }
        let mut s = NewSession::new(self.game, vec![Participant::new(self.me)]);
        s.game_group = Some(self.group);
        s.started_at = Some(day(d).and_hms_opt(20, 0, 0).unwrap().and_utc());
        s.sheet = Some(SheetInput {
            sheet_id: self.game_sheet,
            version: 1,
            inputs,
        });
        let (session, event) = self.env.app.log_play(self.robin, s).await.unwrap();
        (session.id, event.id)
    }

    async fn view(&self) -> app::CampaignView {
        self.env
            .app
            .campaign(self.robin, self.campaign)
            .await
            .unwrap()
    }

    async fn change(&self, c: CampaignChange) -> Result<app::CampaignView, AppError> {
        self.env
            .app
            .change_campaign(self.robin, self.campaign, c)
            .await
    }
}

fn dot(path: usize, step: u32) -> Dot {
    Dot { path, step }
}

/// The ladder rounds a result down to a row and logs the game numbers: 128 lands in the
/// 120 row, 149 in the 140 row (four steps).
#[tokio::test]
async fn results_land_in_their_rows_and_the_ladder_logs_them() {
    let s = setup().await;
    s.play(1, "128", &[]).await;
    s.play(2, "149", &[]).await;
    let v = s.view().await;
    assert_eq!(v.plays.len(), 2);
    assert_eq!((v.state.plays[0].row, v.state.plays[0].steps), (Some(2), 3));
    assert_eq!((v.state.plays[1].row, v.state.plays[1].steps), (Some(3), 4));
    assert_eq!(v.state.ladder, [vec![], vec![], vec![1], vec![2]]);
    assert_eq!(
        v.state.open_play().map(|p| p.number),
        Some(1),
        "the first play's steps first"
    );
}

/// The group places the steps one by one, split across two branches; a step that is not
/// connected is refused; a step's reward is kept; the newest step can be taken back.
#[tokio::test]
async fn steps_are_placed_freely_split_across_branches() {
    let s = setup().await;
    s.play(1, "149", &[]).await; // four steps
    assert!(
        matches!(
            s.change(CampaignChange::Place(dot(0, 2))).await,
            Err(AppError::Domain(_))
        ),
        "not connected"
    );
    for d in [dot(0, 1), dot(0, 2), dot(1, 1), dot(1, 2)] {
        s.change(CampaignChange::Place(d)).await.unwrap();
    }
    let v = s.view().await;
    assert_eq!(v.state.plays[0].open, 0);
    assert_eq!(v.state.reached.get("side"), Some(&1));
    assert_eq!(v.state.rewards.len(), 1, "the reward on the second step");
    assert_eq!(
        v.state.labels.len(),
        1,
        "the side way, from the next play on"
    );
    assert!(
        matches!(
            s.change(CampaignChange::Place(dot(0, 3))).await,
            Err(AppError::Conflict(_))
        ),
        "no steps left"
    );
    let v = s.change(CampaignChange::Unplace).await.unwrap();
    assert!(!v.state.reached.contains_key("side"));
    assert_eq!(v.state.plays[0].open, 1);
}

/// One step per play: the first box, three steps away, is reached in the third play; its
/// module is available from the fourth on, which keeps the snapshot of its modules; undoing
/// the third play restores the track and the ladder log.
#[tokio::test]
async fn a_station_unlocks_a_module_for_the_next_play_and_undo_moves_back() {
    let s = setup().await;
    let mut third = None;
    for d in 1..=3 {
        let (_, e) = s.play(d, "20", &[]).await;
        s.change(CampaignChange::Place(dot(0, d))).await.unwrap();
        third = Some(e);
    }
    let v = s.view().await;
    assert_eq!(v.state.reached.get("first"), Some(&3));
    let (n, modules) = v.next();
    assert_eq!(n, 4);
    assert!(modules.contains("extra"), "available from the next play on");
    assert!(
        !v.state.modules_for(3).contains("extra"),
        "not in the play that reached it"
    );
    // the fourth play keeps the snapshot of the modules it was played with: 10 + 3 x 2
    let (fourth, _) = s.play(4, "10", &["extra"]).await;
    let stored = s.env.app.session(s.robin, fourth).await.unwrap();
    let sheet = stored.sheet.unwrap();
    assert!(sheet.inputs.modules.contains("extra"));
    assert_eq!(sheet.scored.table.total, Num::parse("16").unwrap());
    // the third play undone: its step and its station are gone, the ladder log too
    s.env
        .app
        .undo_progress(s.robin, third.unwrap())
        .await
        .unwrap();
    let v = s.view().await;
    assert_eq!(v.plays.len(), 3);
    assert!(!v.state.reached.contains_key("first"));
    assert_eq!(v.state.placed.len(), 2);
    assert_eq!(
        v.state.ladder[0],
        [1, 2, 3],
        "the fourth play is now the third"
    );
}

/// An achievement ticked by hand unlocks a checklist item that has no score line; it
/// applies from the next play on; unticking takes it back.
#[tokio::test]
async fn an_achievement_ticked_by_hand_unlocks_a_rule() {
    let s = setup().await;
    s.play(1, "20", &[]).await;
    let v = s
        .change(CampaignChange::Tick("feat".into(), true))
        .await
        .unwrap();
    assert_eq!(v.state.ticked.get("feat"), Some(&2));
    assert_eq!(
        v.state.ticked.get("rule"),
        Some(&2),
        "the rule follows from the next play"
    );
    assert_eq!(v.state.modules.len(), 0, "a rule changes no score line");
    assert!(matches!(
        s.change(CampaignChange::Tick("nope".into(), true)).await,
        Err(AppError::Domain(_))
    ));
    let v = s
        .change(CampaignChange::Tick("feat".into(), false))
        .await
        .unwrap();
    assert_eq!(v.state.ticked.len(), 0);
}

#[tokio::test]
async fn campaigns_are_their_owners_and_run_side_by_side() {
    let s = setup().await;
    let (_, sam) = common::user(&s.env, "sam").await;
    assert!(matches!(
        s.env.app.campaign(sam, s.campaign).await.unwrap_err(),
        AppError::NotFound(_)
    ));
    let wrong = NewCampaign {
        sheet_id: s.game_sheet,
        game_sheet_id: s.game_sheet,
        group: s.group,
        name: "Wrong".into(),
        started_on: start(),
        ended_on: None,
    };
    assert!(matches!(
        s.env.app.create_campaign(s.robin, wrong).await.unwrap_err(),
        AppError::Domain(_)
    ));
    // a second campaign of the same game with another group
    let ben = s.env.app.create_companion(s.robin, "Ben").await.unwrap();
    let other = s
        .env
        .app
        .create_game_group(
            s.robin,
            app::GameGroupInput {
                name: "Evenings".into(),
                members: vec![ben.id],
            },
        )
        .await
        .unwrap()
        .id;
    s.env
        .app
        .create_campaign(
            s.robin,
            NewCampaign {
                sheet_id: s.campaign_sheet,
                game_sheet_id: s.game_sheet,
                group: other,
                name: "Second run".into(),
                started_on: start(),
                ended_on: None,
            },
        )
        .await
        .unwrap();
    // a play of the first group, and one without a group: only the first campaign counts it
    s.play(1, "149", &[]).await;
    let mut loose = NewSession::new(s.game, vec![Participant::new(s.me)]);
    loose.sheet = Some(SheetInput {
        sheet_id: s.game_sheet,
        version: 1,
        inputs: Inputs::default(),
    });
    s.env.app.log_play(s.robin, loose).await.unwrap();
    let all = s.env.app.item_campaigns(s.robin, s.game).await.unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(
        all.iter().map(|c| c.plays.len()).collect::<Vec<_>>(),
        [1, 0]
    );
    assert_eq!(
        s.env.app.item_campaigns(sam, s.game).await.unwrap().len(),
        0
    );
}
