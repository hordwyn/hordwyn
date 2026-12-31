//! Score sheets on Postgres (migration 0011, #28): versions and their freeze, the sheet of a
//! session with its stored result, and a game with a sheet kept by the clean-up.

mod common;

use app::{NewSession, SheetInput};
use domain::session::Participant;
use domain::sheet::{Inputs, Num, SheetDef, Value};

fn sheet() -> SheetDef {
    serde_json::from_value(serde_json::json!({
        "default_language": "en",
        "name": {"en": "Tiles", "de": "Kacheln"},
        "result": {"winner": "none", "coop": true},
        "modules": [{"key": "extra", "label": {"en": "Extra"}}],
        "fields": [
            {"key": "goals", "label": {"en": "Goals"}, "type": "number", "scope": "table", "stat": "max"},
            {"key": "length", "label": {"en": "Length"}, "type": "info", "scope": "table", "module": "extra"},
            {"key": "line", "label": {"en": "Line"}, "type": "formula", "scope": "table",
             "formula": "max(length - 2, 0)", "module": "extra"}
        ]
    }))
    .unwrap()
}

#[tokio::test]
async fn sheets_versions_and_scored_sessions_round_trip() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let (_, me) = common::user(app, "robin").await;
    let game = common::item(app, "board_game", "Tiles").await;
    let s = app
        .create_sheet(me, game.id, sheet(), Some("first".into()), true)
        .await
        .unwrap();
    let view = app.sheet_view(me, s.id, None).await.unwrap();
    assert_eq!(view.sheet.name["de"], "Kacheln");
    assert_eq!(view.version.definition, sheet());
    assert_eq!(view.version.note.as_deref(), Some("first"));
    let mut inputs = Inputs::default();
    inputs.modules.insert("extra".into());
    inputs
        .table
        .insert("goals".into(), Value::Number(Num::parse("40").unwrap()));
    inputs
        .table
        .insert("length".into(), Value::Number(Num::parse("9").unwrap()));
    let me_entry = app.user(me.user_id).await.unwrap().self_companion;
    let mut new = NewSession::new(game.id, vec![Participant::new(me_entry)]);
    new.sheet = Some(SheetInput {
        sheet_id: s.id,
        version: 1,
        inputs: inputs.clone(),
    });
    let (session, _) = app.log_play(me, new).await.unwrap();
    let read = app.session(me, session.id).await.unwrap();
    let x = read.sheet.unwrap();
    assert_eq!((x.sheet_id, x.version), (s.id, 1));
    assert_eq!(x.inputs, inputs);
    assert_eq!(x.scored.table.total, Num::parse("47").unwrap());
    assert_eq!(read.participants[0].score, Some(47.0));
    // the version is frozen: the store refuses to replace it, a change is version 2
    assert!(
        app.sheet_view(me, s.id, Some(1))
            .await
            .unwrap()
            .version
            .used
    );
    let mut changed = sheet();
    changed.name.insert("en".into(), "Tiles 2".into());
    let v = app.change_sheet(me, s.id, changed, None).await.unwrap();
    assert_eq!(v.version.version, 2);
    assert_eq!(v.sheet.current_version, 2);
    assert_eq!(
        app.sheet_view(me, s.id, Some(1))
            .await
            .unwrap()
            .version
            .definition
            .name["en"],
        "Tiles"
    );
    assert_eq!(app.sheet_versions(me, s.id).await.unwrap().len(), 2);
    assert_eq!(app.item_sheets(me, game.id).await.unwrap().len(), 1);
    // the window reads carry the sheet too
    let w = app::ports::HistoryWindow {
        before: None,
        since: None,
        kinds: vec![],
        limit: 10,
    };
    let rows = env
        .app
        .repos
        .sessions
        .by_owner_window(me.user_id, &w)
        .await
        .unwrap();
    assert!(rows[0].sheet.is_some());
}

/// Review I-7: a game with a sheet is not an unreferenced item.
#[tokio::test]
async fn a_game_with_a_sheet_is_kept_by_the_clean_up() {
    let Some(env) = common::env().await else {
        return;
    };
    let app = &env.app;
    let (_, me) = common::user(app, "robin").await;
    let game = common::item(app, "board_game", "Kept").await;
    app.create_sheet(me, game.id, sheet(), None, true)
        .await
        .unwrap();
    let r = app
        .repos
        .catalog
        .delete_unreferenced(game.id)
        .await
        .unwrap();
    assert_eq!(r, app::ports::Removal::Kept);
}
