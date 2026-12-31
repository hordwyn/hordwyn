//! Score sheets (#28, DEC-952): made and changed on the instance, versions frozen by plays,
//! plays scored with a sheet (the server computes the totals), an old play given a sheet
//! (S6), copies to linked people (S9), the sheet file (S8) and the stats per category.

mod common;

use app::{AppError, NewSession, SheetInput};
use domain::ids::{CompanionId, ItemId};
use domain::session::{CoopOutcome, Participant};
use domain::sheet::{Inputs, Num, SheetDef, SheetFile, Value, Values};
use domain::user::{Actor, Role};
use testkit::TestEnv;

const EXAMPLE: &str =
    include_str!("../../../../../docs/modules/ROOT/attachments/score-sheet-example.json");

fn example() -> SheetDef {
    SheetFile::read(EXAMPLE).unwrap().sheet
}

fn n(s: &str) -> Num {
    Num::parse(s).unwrap()
}

/// The example's round: 98 + 51 = 149.
fn round() -> Inputs {
    let mut table = Values::new();
    for (k, v) in [
        ("goals_red", "30"),
        ("goals_yellow", "25"),
        ("goals_green", "20"),
        ("goals_blue", "13"),
        ("goals_grey", "10"),
        ("flags_red", "12"),
        ("flags_yellow", "9"),
        ("flags_green", "6"),
        ("longest_blue", "14"),
        ("longest_grey", "10"),
    ] {
        table.insert(k.into(), Value::Number(n(v)));
    }
    Inputs {
        table,
        ..Inputs::default()
    }
}

/// A competitive sheet: gold (3 each) and a card (2 when held), per player.
fn competitive() -> SheetDef {
    serde_json::from_value(serde_json::json!({
        "default_language": "en",
        "name": {"en": "Gold rush"},
        "fields": [
            {"key": "gold", "label": {"en": "Gold"}, "type": "count", "points": 3, "stat": "max"},
            {"key": "card", "label": {"en": "Card"}, "type": "check", "points": 2},
            {"key": "length", "label": {"en": "Longest line"}, "type": "info", "stat": "max"},
            {"key": "line", "label": {"en": "Line"}, "type": "formula",
             "formula": "max(length - 2, 0)", "stat": "average"}
        ]
    }))
    .unwrap()
}

async fn admin(env: &TestEnv) -> Actor {
    let u = env
        .app
        .register_user("admin", "Admin", None, Role::Admin)
        .await
        .unwrap();
    Actor {
        user_id: u.id,
        role: u.role,
    }
}

async fn me(env: &TestEnv, a: Actor) -> CompanionId {
    env.app.user(a.user_id).await.unwrap().self_companion
}

fn play(item: ItemId, people: &[CompanionId], sheet: Option<SheetInput>) -> NewSession {
    let mut s = NewSession::new(item, people.iter().copied().map(Participant::new).collect());
    s.sheet = sheet;
    s
}

#[tokio::test]
async fn a_sheet_needs_the_cc0_agreement_a_board_game_and_a_valid_definition() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let game = common::item(&env.app, "board_game", "Tiles").await;
    let film = common::item(&env.app, "movie", "Film").await;
    let e = env
        .app
        .create_sheet(robin, game.id, example(), None, false)
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::Domain(_)), "{e:?}");
    let e = env
        .app
        .create_sheet(robin, film.id, example(), None, true)
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::Conflict(_)), "{e:?}");
    let mut bad = example();
    bad.fields[0].formula = Some("1".into());
    let e = env
        .app
        .create_sheet(robin, game.id, bad, None, true)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("formula_not_allowed"), "{e}");
    let s = env
        .app
        .create_sheet(robin, game.id, example(), Some("first".into()), true)
        .await
        .unwrap();
    assert_eq!(s.current_version, 1);
    assert_eq!(s.owner, Some(robin.user_id));
    // shared on the instance: anybody sees it
    let (_, anna) = common::user(&env, "anna").await;
    let listed = env.app.item_sheets(anna, game.id).await.unwrap();
    assert_eq!(listed.len(), 1);
    let view = env.app.sheet_view(anna, s.id, None).await.unwrap();
    assert!(!view.can_change, "only the maker and admins change it");
    assert_eq!(view.maker_name.as_deref(), Some("ROBIN"));
}

/// Q6: an unused version is overwritten; once a play used it, a change is the next version
/// and the play keeps its own. Only the maker and admins change a sheet.
#[tokio::test]
async fn a_version_a_play_used_is_frozen() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let (_, anna) = common::user(&env, "anna").await;
    let boss = admin(&env).await;
    let game = common::item(&env.app, "board_game", "Tiles").await;
    let s = env
        .app
        .create_sheet(robin, game.id, example(), None, true)
        .await
        .unwrap();
    let mut changed = example();
    changed.name.insert("en".into(), "Renamed".into());
    let v = env
        .app
        .change_sheet(robin, s.id, changed.clone(), None)
        .await
        .unwrap();
    assert_eq!(v.version.version, 1, "nobody used it: overwritten");
    assert!(matches!(
        env.app
            .change_sheet(anna, s.id, example(), None)
            .await
            .unwrap_err(),
        AppError::Forbidden
    ));
    let robin_me = me(&env, robin).await;
    let input = SheetInput {
        sheet_id: s.id,
        version: 1,
        inputs: round(),
    };
    let (session, _) = env
        .app
        .log_play(robin, play(game.id, &[robin_me], Some(input)))
        .await
        .unwrap();
    changed.name.insert("en".into(), "Second".into());
    let v = env
        .app
        .change_sheet(boss, s.id, changed, Some("renamed".into()))
        .await
        .unwrap();
    assert_eq!(v.version.version, 2, "the used version stays as it was");
    let old = env.app.sheet_view(robin, s.id, Some(1)).await.unwrap();
    assert!(old.version.used);
    assert_eq!(old.version.definition.name["en"], "Renamed");
    let stored = env.app.session(robin, session.id).await.unwrap();
    assert_eq!(stored.sheet.unwrap().version, 1);
    assert_eq!(
        env.app
            .sheet_versions(robin, s.id)
            .await
            .unwrap()
            .iter()
            .map(|v| v.version)
            .collect::<Vec<_>>(),
        [1, 2]
    );
}

/// The co-op example: the table's total is everybody's score, nobody is named winner and
/// the play has its co-op result; the server computes it, whatever the browser sent.
#[tokio::test]
async fn a_coop_play_scored_with_the_example_has_149_for_everybody() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let game = common::item(&env.app, "board_game", "Tiles").await;
    let anna = env.app.create_companion(robin, "Anna").await.unwrap();
    let s = env
        .app
        .create_sheet(robin, game.id, example(), None, true)
        .await
        .unwrap();
    let robin_me = me(&env, robin).await;
    let mut new = play(
        game.id,
        &[robin_me, anna.id],
        Some(SheetInput {
            sheet_id: s.id,
            version: 1,
            inputs: round(),
        }),
    );
    // what a browser might have sent: ignored
    new.participants[0].score = Some(5.0);
    new.participants[0].winner = true;
    let (session, _) = env.app.log_play(robin, new).await.unwrap();
    assert_eq!(
        session
            .participants
            .iter()
            .map(|p| (p.score, p.winner))
            .collect::<Vec<_>>(),
        [(Some(149.0), false), (Some(149.0), false)]
    );
    assert_eq!(session.coop_outcome, Some(CoopOutcome::NoResult));
    let sheet = session.sheet.unwrap();
    assert_eq!(sheet.scored.table.total, n("149"));
    assert_eq!(sheet.scored.table.rows["goals"], n("98"));
    // a value that does not fit is refused, and nothing is logged
    let mut bad = round();
    bad.table.insert("goals_red".into(), Value::Bool(true));
    let e = env
        .app
        .log_play(
            robin,
            play(
                game.id,
                &[robin_me],
                Some(SheetInput {
                    sheet_id: s.id,
                    version: 1,
                    inputs: bad,
                }),
            ),
        )
        .await
        .unwrap_err();
    assert!(e.to_string().contains("not_number"), "{e}");
    assert_eq!(env.app.my_sessions(robin).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_competitive_play_names_the_highest_total_winner() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let game = common::item(&env.app, "board_game", "Gold").await;
    let anna = env.app.create_companion(robin, "Anna").await.unwrap();
    let s = env
        .app
        .create_sheet(robin, game.id, competitive(), None, true)
        .await
        .unwrap();
    let robin_me = me(&env, robin).await;
    let mut inputs = Inputs::default();
    inputs.players.insert(
        robin_me.0.to_string(),
        Values::from([
            ("gold".into(), Value::Number(n("4"))),
            ("card".into(), Value::Bool(true)),
            ("length".into(), Value::Number(n("9"))),
        ]),
    );
    inputs.players.insert(
        anna.id.0.to_string(),
        Values::from([("gold".into(), Value::Number(n("6")))]),
    );
    let (session, _) = env
        .app
        .log_play(
            robin,
            play(
                game.id,
                &[robin_me, anna.id],
                Some(SheetInput {
                    sheet_id: s.id,
                    version: 1,
                    inputs,
                }),
            ),
        )
        .await
        .unwrap();
    // robin 12 + 2 + 7 = 21, anna 18
    assert_eq!(session.participants[0].score, Some(21.0));
    assert_eq!(session.participants[1].score, Some(18.0));
    assert!(session.participants[0].winner);
    assert!(!session.participants[1].winner);
    assert_eq!(session.coop_outcome, None);
    let totals = env.app.item_play_totals(robin, game.id).await.unwrap();
    assert_eq!(
        (totals.decided, totals.wins),
        (1, 1),
        "the win rate counts it"
    );
}

/// S6: an old play with plain scores gets a sheet; its totals replace the plain scores.
#[tokio::test]
async fn an_old_play_gets_a_sheet_and_its_totals() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let (_, anna) = common::user(&env, "anna").await;
    let game = common::item(&env.app, "board_game", "Tiles").await;
    let robin_me = me(&env, robin).await;
    let mut old = Participant::new(robin_me);
    old.score = Some(280.0);
    let mut coop = NewSession::new(game.id, vec![old]);
    coop.coop_outcome = Some(CoopOutcome::Won);
    let (session, _) = env.app.log_play(robin, coop).await.unwrap();
    let s = env
        .app
        .create_sheet(robin, game.id, example(), None, true)
        .await
        .unwrap();
    let input = SheetInput {
        sheet_id: s.id,
        version: 1,
        inputs: round(),
    };
    assert!(
        matches!(
            env.app
                .score_session(anna, session.id, input.clone(), None)
                .await
                .unwrap_err(),
            AppError::Forbidden
        ),
        "only the play owner"
    );
    let scored = env
        .app
        .score_session(robin, session.id, input, None)
        .await
        .unwrap();
    assert_eq!(scored.participants[0].score, Some(149.0));
    assert_eq!(
        scored.coop_outcome,
        Some(CoopOutcome::Won),
        "the result stays"
    );
    assert!(
        env.app
            .sheet_view(robin, s.id, None)
            .await
            .unwrap()
            .version
            .used
    );
}

/// S9 (review I-1): a copy carries the sheet version, the table's values and the receiver's
/// own values with the stored result; the others' values stay with the sharer.
#[tokio::test]
async fn a_copy_carries_the_sheet_and_the_receivers_own_values() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let (anna_user, anna) = common::user(&env, "anna").await;
    let entry = env.app.create_companion(robin, "Anna").await.unwrap();
    let req = env
        .app
        .request_link(robin, entry.id, anna_user.id)
        .await
        .unwrap();
    env.app
        .accept_link_adding(anna, req.id, true)
        .await
        .unwrap();
    let ben = env.app.create_companion(robin, "Ben").await.unwrap();
    let game = common::item(&env.app, "board_game", "Gold").await;
    let s = env
        .app
        .create_sheet(robin, game.id, competitive(), None, true)
        .await
        .unwrap();
    let robin_me = me(&env, robin).await;
    let mut inputs = Inputs::default();
    for (who, gold) in [(robin_me, "5"), (entry.id, "7"), (ben.id, "1")] {
        inputs.players.insert(
            who.0.to_string(),
            Values::from([("gold".into(), Value::Number(n(gold)))]),
        );
    }
    env.app
        .log_play(
            robin,
            play(
                game.id,
                &[robin_me, entry.id, ben.id],
                Some(SheetInput {
                    sheet_id: s.id,
                    version: 1,
                    inputs,
                }),
            ),
        )
        .await
        .unwrap();
    let hers = env.app.my_sessions(anna).await.unwrap();
    assert_eq!(hers.len(), 1);
    let copy = &hers[0];
    let anna_me = me(&env, anna).await;
    assert_eq!(copy.participants[0].companion_id, anna_me);
    assert_eq!(copy.participants[0].score, Some(21.0));
    assert!(copy.participants[0].winner);
    let sheet = copy.sheet.as_ref().unwrap();
    assert_eq!((sheet.sheet_id, sheet.version), (s.id, 1));
    assert_eq!(
        sheet.inputs.players.keys().cloned().collect::<Vec<_>>(),
        [anna_me.0.to_string()],
        "only her own values"
    );
    assert_eq!(sheet.scored.totals[&anna_me.0.to_string()], n("21"));
    assert_eq!(sheet.scored.winners, [anna_me.0.to_string()]);
    let robin_entry = copy.participants[1].companion_id;
    assert_eq!(sheet.scored.totals[&robin_entry.0.to_string()], n("15"));
}

#[tokio::test]
async fn the_stats_per_category_count_own_plays_and_groups() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let game = common::item(&env.app, "board_game", "Tiles").await;
    let s = env
        .app
        .create_sheet(robin, game.id, example(), None, true)
        .await
        .unwrap();
    let robin_me = me(&env, robin).await;
    let anna = env.app.create_companion(robin, "Anna").await.unwrap();
    let group = env
        .app
        .create_game_group(
            robin,
            app::GameGroupInput {
                name: "Sunday".into(),
                members: vec![anna.id],
            },
        )
        .await
        .unwrap();
    let mut second = round();
    second
        .table
        .insert("goals_red".into(), Value::Number(n("40")));
    second.modules.insert("extra_d".into());
    second
        .table
        .insert("line_length".into(), Value::Number(n("12")));
    for (inputs, grouped) in [(round(), true), (second, true), (round(), false)] {
        let mut p = play(
            game.id,
            &[robin_me, anna.id],
            Some(SheetInput {
                sheet_id: s.id,
                version: 1,
                inputs,
            }),
        );
        if grouped {
            p.game_group = Some(group.id);
        }
        env.app.log_play(robin, p).await.unwrap();
    }
    let stats = env.app.sheet_stats(robin, game.id).await.unwrap();
    assert_eq!(stats.len(), 1);
    let st = &stats[0];
    assert_eq!(st.plays, 3);
    // 149, 149 + 10 + 10, 149
    assert_eq!(st.best_total, Some(n("169")));
    assert_eq!(st.average_total, Some(n("155.6667")));
    let red = st.fields.iter().find(|f| f.key == "goals_red").unwrap();
    assert_eq!((red.value, red.plays), (n("40"), 3));
    let line = st.fields.iter().find(|f| f.key == "line_length").unwrap();
    assert_eq!(
        (line.value, line.plays),
        (n("12"), 1),
        "only plays with its module"
    );
    assert_eq!(st.groups.len(), 1);
    let g = &st.groups[0];
    assert_eq!((g.name.as_str(), g.plays), ("Sunday", 2));
    assert_eq!((g.best_total, g.sum_total), (n("169"), n("318")));
}

/// S8: the maker and admins download the file; anyone imports it, found by the game's
/// Wikidata id; the importer is the new sheet's maker.
#[tokio::test]
async fn the_sheet_file_goes_out_by_its_maker_and_comes_back_in() {
    let env = TestEnv::new();
    let (_, robin) = common::user(&env, "robin").await;
    let (_, anna) = common::user(&env, "anna").await;
    let boss = admin(&env).await;
    let game = env
        .app
        .upsert_catalog_item(app::NewCatalogItem {
            kind: domain::kind::KindId::new("board_game").unwrap(),
            title: "Tiles".into(),
            original_title: None,
            year: Some(2023),
            description: None,
            external_ids: vec![domain::catalog::ExternalId::new("wikidata", "Q1")],
            attributes: serde_json::json!({"bgg_id": 42}),
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap();
    let s = env
        .app
        .create_sheet(robin, game.id, example(), None, true)
        .await
        .unwrap();
    assert!(matches!(
        env.app.sheet_file(anna, s.id).await.unwrap_err(),
        AppError::Forbidden
    ));
    env.app.sheet_file(boss, s.id).await.unwrap();
    let file = env.app.sheet_file(robin, s.id).await.unwrap();
    assert_eq!(file.licence, "CC0-1.0");
    assert_eq!(file.game.wikidata.as_deref(), Some("Q1"));
    assert_eq!(file.game.bgg.as_deref(), Some("42"));
    let text = serde_json::to_string(&file).unwrap();
    let imported = env.app.import_sheet_file(anna, None, &text).await.unwrap();
    assert_ne!(imported.id, s.id);
    assert_eq!(imported.item_id, game.id);
    assert_eq!(imported.owner, Some(anna.user_id));
    assert!(matches!(
        imported.origin,
        domain::sheet::SheetOrigin::File { .. }
    ));
    let e = env
        .app
        .import_sheet_file(anna, None, "{\"format\": \"other\"}")
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::Domain(_)));
    // a copy of one's own ("Make my own version") remembers where it came from
    let own = env.app.copy_sheet(anna, s.id, true).await.unwrap();
    assert_eq!(
        own.origin,
        domain::sheet::SheetOrigin::Copy {
            sheet: s.id,
            version: 1
        }
    );
    // removed: no longer listed, still readable for its plays
    env.app.remove_sheet(robin, s.id, true).await.unwrap();
    let listed = env.app.item_sheets(anna, game.id).await.unwrap();
    assert!(listed.iter().all(|x| x.id != s.id));
    env.app.sheet_view(anna, s.id, None).await.unwrap();
}
