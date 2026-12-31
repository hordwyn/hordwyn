//! Score sheets (#28): the sheet format, its formula language and the scoring. Pure code
//! without IO: `domain` re-exports it for the server, `web` runs it in the browser for the
//! builder's live preview and the play dialog (DEC-976).
#![deny(unsafe_code)]

pub mod campaign;
pub mod def;
pub mod formula;
pub mod num;
pub mod score;

use serde::{Deserialize, Serialize};

pub use def::{DefError, Field, FieldType, Labels, Layout, Part, Scope, SheetDef, SheetKind, Stat};
pub use formula::{ErrorCode, Formula, FormulaError};
pub use num::Num;
pub use score::{Inputs, PartScore, ScoreError, Scored, Value, Values, rekey, score};

/// The only licence of a shared sheet (DEC-952 S8).
pub const LICENCE: &str = "CC0-1.0";

/// The game a sheet file is for: Wikidata QID (the key), BGG id (a reference) and title.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wikidata: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bgg: Option<String>,
    pub title: String,
}

/// A sheet file (format `score-sheet`, version 1): download, import, and later the hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetFile {
    pub format: String,
    pub version: u32,
    /// The sheet's id where it was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_version: Option<u32>,
    pub game: GameRef,
    pub licence: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<String>,
    pub sheet: SheetDef,
}

/// Why a sheet file was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileError {
    /// Not JSON of the format, or a field it does not know (`message` says which).
    Malformed(String),
    NotASheet,
    /// Written by a newer version.
    NewerVersion(u32),
    Licence,
    Invalid(DefError),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(m) => write!(f, "not a sheet file: {m}"),
            Self::NotASheet => f.write_str("not a score-sheet file"),
            Self::NewerVersion(v) => write!(f, "written by a newer version ({v})"),
            Self::Licence => f.write_str("a shared sheet must be CC0-1.0"),
            Self::Invalid(e) => write!(f, "the sheet is not valid: {e}"),
        }
    }
}

impl SheetFile {
    /// Read and check a file.
    ///
    /// # Errors
    /// See [`FileError`].
    pub fn read(text: &str) -> Result<Self, FileError> {
        let head: serde_json::Value =
            serde_json::from_str(text).map_err(|e| FileError::Malformed(e.to_string()))?;
        if head.get("format").and_then(serde_json::Value::as_str) != Some(def::FORMAT) {
            return Err(FileError::NotASheet);
        }
        let version = head
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or(FileError::NotASheet)?;
        if version > def::FORMAT_VERSION {
            return Err(FileError::NewerVersion(version));
        }
        let file: Self =
            serde_json::from_value(head).map_err(|e| FileError::Malformed(e.to_string()))?;
        if file.licence != LICENCE {
            return Err(FileError::Licence);
        }
        file.sheet.validate().map_err(FileError::Invalid)?;
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    const EXAMPLE: &str =
        include_str!("../../../../../docs/modules/ROOT/attachments/score-sheet-example.json");

    fn n(s: &str) -> Num {
        Num::parse(s).unwrap()
    }

    fn num(s: &str) -> Value {
        Value::Number(n(s))
    }

    fn example() -> SheetDef {
        SheetFile::read(EXAMPLE).unwrap().sheet
    }

    /// The owner's example in neutral words: a co-op grid of five columns, goals and flags,
    /// two columns of flags take the length of the longest line; 98 + 51 = 149.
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
            // the longest lines
            ("longest_blue", "14"),
            ("longest_grey", "10"),
        ] {
            table.insert(k.into(), num(v));
        }
        Inputs {
            table,
            ..Inputs::default()
        }
    }

    #[test]
    fn the_example_sheet_scores_98_plus_51() {
        let def = example();
        let players = ["p1".to_string(), "p2".to_string()];
        let s = score(&def, &round(), &players).unwrap();
        assert_eq!(s.table.rows["goals"], n("98"));
        assert_eq!(s.table.rows["flags"], n("27"));
        assert_eq!(s.table.rows["longest"], n("24"));
        assert_eq!(
            s.table.values["sum_flags"],
            n("51"),
            "S2: flags and longest lines"
        );
        assert_eq!(s.table.values["sum_goals"], n("98"), "S1");
        assert_eq!(
            s.table.points["sum_goals"],
            Num::ZERO,
            "a helper adds nothing"
        );
        assert_eq!(
            s.table.columns["blue"],
            n("27"),
            "13 goals and a line of 14"
        );
        assert_eq!(s.table.total, n("149"));
        assert_eq!(s.totals["p1"], n("149"), "a co-op total is everybody's");
        assert_eq!(s.totals["p2"], n("149"));
        assert!(s.winners.is_empty(), "co-op: no winner");
    }

    /// A module counts only when the play ticks it; a value typed for one not ticked is
    /// kept but scores nothing.
    #[test]
    fn a_module_counts_only_when_ticked() {
        let def = example();
        let mut i = round();
        i.table.insert("edges".into(), num("5"));
        i.table.insert("crossings".into(), num("3"));
        let s = score(&def, &i, &[]).unwrap();
        assert_eq!(s.table.total, n("149"));
        assert_eq!(s.table.points["edges"], Num::ZERO);
        i.modules.insert("extra_b".into());
        let s = score(&def, &i, &[]).unwrap();
        assert_eq!(
            s.table.points["crossings"],
            n("6"),
            "3 crossings, 2 points each"
        );
        assert_eq!(s.table.total, n("155"));
        i.modules.insert("extra_c".into());
        i.table.insert("enclosed".into(), Value::Bool(true));
        assert_eq!(score(&def, &i, &[]).unwrap().table.total, n("165"));
    }

    /// The formula "length minus 2, at least 0" of a module; the length itself is an info
    /// field (kept for the stats, no points).
    #[test]
    fn a_formula_field_computes_from_another_field() {
        let def = example();
        let mut i = round();
        i.modules.insert("extra_d".into());
        i.table.insert("line_length".into(), num("9"));
        let s = score(&def, &i, &[]).unwrap();
        assert_eq!(s.table.values["line_length"], n("9"));
        assert_eq!(
            s.table.points["line_length"],
            Num::ZERO,
            "info has no points"
        );
        assert_eq!(s.table.points["line_points"], n("7"));
        assert_eq!(s.table.total, n("156"));
        i.table.insert("line_length".into(), num("1"));
        assert_eq!(
            score(&def, &i, &[]).unwrap().table.points["line_points"],
            Num::ZERO
        );
    }

    #[allow(clippy::needless_pass_by_value)]
    fn sheet(fields: serde_json::Value) -> SheetDef {
        serde_json::from_value(serde_json::json!({
            "default_language": "en",
            "name": {"en": "Test"},
            "fields": fields,
        }))
        .unwrap()
    }

    #[test]
    fn a_cycle_is_refused_when_saved() {
        let def = sheet(serde_json::json!([
            {"key": "a", "label": {"en": "A"}, "type": "formula", "formula": "b + 1"},
            {"key": "b", "label": {"en": "B"}, "type": "formula", "formula": "c * 2"},
            {"key": "c", "label": {"en": "C"}, "type": "formula", "formula": "a"}
        ]));
        let e = def.validate().unwrap_err();
        assert_eq!(e.code, "formula_cycle");
        assert_eq!(e.formula.unwrap().code, ErrorCode::Cycle);
        // a field referring to itself, and a formula of a row referring to the row
        let own = sheet(serde_json::json!([
            {"key": "a", "label": {"en": "A"}, "type": "formula", "formula": "a + 1"}
        ]));
        assert_eq!(own.validate().unwrap_err().code, "formula_cycle");
        let mut row = sheet(serde_json::json!([
            {"key": "x", "label": {"en": "X"}, "type": "number", "row": "r"},
            {"key": "y", "label": {"en": "Y"}, "type": "formula", "formula": "r * 2", "row": "r"}
        ]));
        row.rows = vec![Part {
            key: "r".into(),
            label: BTreeMap::from([("en".into(), "R".into())]),
        }];
        assert_eq!(row.validate().unwrap_err().code, "formula_cycle");
        // the same formula outside the row is fine
        row.fields[1].row = None;
        row.validate().unwrap();
    }

    #[test]
    fn division_by_zero_is_an_error_of_the_field() {
        let def = sheet(serde_json::json!([
            {"key": "tiles", "label": {"en": "Tiles"}, "type": "number"},
            {"key": "rounds", "label": {"en": "Rounds"}, "type": "info"},
            {"key": "avg", "label": {"en": "Per round"}, "type": "formula", "formula": "tiles / rounds"}
        ]));
        def.validate().unwrap();
        let players = ["p".to_string()];
        let mut i = Inputs::default();
        i.players.insert(
            "p".into(),
            Values::from([("tiles".into(), num("12")), ("rounds".into(), num("4"))]),
        );
        let s = score(&def, &i, &players).unwrap();
        assert_eq!(s.totals["p"], n("15"), "12 + 3; info adds nothing");
        i.players
            .get_mut("p")
            .unwrap()
            .insert("rounds".into(), num("0"));
        let e = score(&def, &i, &players).unwrap_err();
        assert_eq!((e.code.as_str(), e.key.as_str()), ("formula", "avg"));
        assert_eq!(e.formula.unwrap().code, ErrorCode::DivisionByZero);
    }

    /// Competitive: the highest (or lowest) total wins; a tie makes everybody tied a winner;
    /// table fields add to each player's total.
    #[test]
    fn winners_follow_the_rule_and_share_a_tie() {
        let mut def = sheet(serde_json::json!([
            {"key": "gold", "label": {"en": "Gold"}, "type": "count", "points": 3},
            {"key": "card", "label": {"en": "Card"}, "type": "check", "points": 2},
            {"key": "bonus", "label": {"en": "Bonus"}, "type": "formula",
             "formula": "if(gold >= 4 and card, 10, 0)"},
            {"key": "turn", "label": {"en": "Turn"}, "type": "number", "scope": "table"}
        ]));
        def.validate().unwrap();
        let ps = ["a".to_string(), "b".to_string(), "c".to_string()];
        let mut i = Inputs::default();
        i.table.insert("turn".into(), num("1"));
        i.players.insert(
            "a".into(),
            Values::from([
                ("gold".into(), num("4")),
                ("card".into(), Value::Bool(true)),
            ]),
        );
        i.players
            .insert("b".into(), Values::from([("gold".into(), num("8"))]));
        i.players
            .insert("c".into(), Values::from([("gold".into(), num("2"))]));
        let s = score(&def, &i, &ps).unwrap();
        assert_eq!(s.totals["a"], n("25"), "12 + 2 + 10 + 1");
        assert_eq!(s.totals["b"], n("25"), "24 + 1");
        assert_eq!(s.totals["c"], n("7"));
        assert_eq!(s.winners, ["a", "b"]);
        def.result.winner = def::Winner::Lowest;
        assert_eq!(score(&def, &i, &ps).unwrap().winners, ["c"]);
        def.result.winner = def::Winner::None;
        assert_eq!(score(&def, &i, &ps).unwrap().winners, Vec::<String>::new());
    }

    #[test]
    fn values_that_do_not_fit_are_refused() {
        let def = sheet(serde_json::json!([
            {"key": "gold", "label": {"en": "Gold"}, "type": "count", "points": 3},
            {"key": "card", "label": {"en": "Card"}, "type": "check", "points": 2},
            {"key": "debt", "label": {"en": "Debt"}, "type": "number", "minus": true},
            {"key": "sum2", "label": {"en": "S"}, "type": "formula", "formula": "gold * 2"}
        ]));
        let ps = ["a".to_string()];
        let one = |k: &str, v: Value| {
            let mut i = Inputs::default();
            i.players
                .insert("a".into(), Values::from([(k.to_string(), v)]));
            score(&def, &i, &ps).map(|_| ()).map_err(|e| e.code)
        };
        assert_eq!(one("gold", num("1.5")), Err("not_whole".into()));
        assert_eq!(one("gold", num("-1")), Err("negative".into()));
        assert_eq!(one("debt", num("-4")), Ok(()));
        assert_eq!(one("card", num("1")), Err("not_yes_no".into()));
        assert_eq!(one("gold", Value::Bool(true)), Err("not_number".into()));
        assert_eq!(one("sum2", num("1")), Err("field_computed".into()));
        assert_eq!(one("nope", num("1")), Err("field_unknown".into()));
        let mut i = Inputs::default();
        i.players.insert("stranger".into(), Values::new());
        assert_eq!(score(&def, &i, &ps).unwrap_err().code, "player_unknown");
        let mut i = Inputs::default();
        i.table.insert("gold".into(), num("1"));
        assert_eq!(score(&def, &i, &ps).unwrap_err().code, "field_scope");
    }

    #[test]
    fn definitions_are_checked() {
        let bad = |fields: serde_json::Value| sheet(fields).validate().unwrap_err().code;
        assert_eq!(bad(serde_json::json!([])), "fields_count");
        assert_eq!(
            bad(serde_json::json!([{"key": "Gold", "label": {"en": "G"}, "type": "number"}])),
            "key_invalid"
        );
        assert_eq!(
            bad(serde_json::json!([{"key": "max", "label": {"en": "G"}, "type": "number"}])),
            "key_invalid"
        );
        assert_eq!(
            bad(serde_json::json!([
            {"key": "a", "label": {"en": "A"}, "type": "number"},
            {"key": "a", "label": {"en": "B"}, "type": "number"}])),
            "key_twice"
        );
        assert_eq!(
            bad(serde_json::json!([{"key": "a", "label": {"de": "A"}, "type": "number"}])),
            "label_default_missing"
        );
        assert_eq!(
            bad(serde_json::json!([{"key": "a", "label": {"en": "<b>A</b>"}, "type": "number"}])),
            "label_invalid"
        );
        assert_eq!(
            bad(serde_json::json!([{"key": "a", "label": {"en": "A"}, "type": "count"}])),
            "points_missing"
        );
        assert_eq!(
            bad(
                serde_json::json!([{"key": "a", "label": {"en": "A"}, "type": "count", "points": 5000}])
            ),
            "points_too_large"
        );
        assert_eq!(
            bad(serde_json::json!([{"key": "a", "label": {"en": "A"}, "type": "formula"}])),
            "formula_missing"
        );
        assert_eq!(
            bad(
                serde_json::json!([{"key": "a", "label": {"en": "A"}, "type": "formula", "formula": "b"}])
            ),
            "formula_invalid"
        );
        assert_eq!(
            bad(serde_json::json!([{"key": "a", "label": {"en": "A"}, "type": "lookup"}])),
            "type_not_supported"
        );
        assert_eq!(
            bad(
                serde_json::json!([{"key": "a", "label": {"en": "A"}, "type": "number", "module": "m"}])
            ),
            "module_unknown"
        );
        assert_eq!(
            bad(serde_json::json!([
            {"key": "p", "label": {"en": "P"}, "type": "number"},
            {"key": "t", "label": {"en": "T"}, "type": "formula", "formula": "p", "scope": "table"}])),
            "formula_invalid"
        );
        let mut coop =
            sheet(serde_json::json!([{"key": "a", "label": {"en": "A"}, "type": "number"}]));
        coop.result.coop = true;
        assert_eq!(
            coop.validate().unwrap_err().code,
            "coop_player_field_counts"
        );
        coop.fields[0].kind = FieldType::Info;
        coop.validate().unwrap();
        let mut campaign = coop.clone();
        campaign.kind = SheetKind::Campaign;
        assert_eq!(campaign.validate().unwrap_err().code, "campaign_has_fields");
    }

    #[test]
    fn a_file_names_its_format_version_and_licence() {
        assert_eq!(SheetFile::read("{}").unwrap_err(), FileError::NotASheet);
        let newer = EXAMPLE.replacen("\"version\": 1", "\"version\": 2", 1);
        assert_eq!(
            SheetFile::read(&newer).unwrap_err(),
            FileError::NewerVersion(2)
        );
        let other = EXAMPLE.replacen("CC0-1.0", "CC-BY-4.0", 1);
        assert_eq!(SheetFile::read(&other).unwrap_err(), FileError::Licence);
        let unknown = EXAMPLE.replacen("\"licence\"", "\"extra\": 1, \"licence\"", 1);
        assert!(matches!(
            SheetFile::read(&unknown).unwrap_err(),
            FileError::Malformed(_)
        ));
        // written back, read again: the same sheet
        let f = SheetFile::read(EXAMPLE).unwrap();
        let again = SheetFile::read(&serde_json::to_string(&f).unwrap()).unwrap();
        assert_eq!(f, again);
        assert_eq!(f.sheet.name_in("de"), "Beispiel: Raster mit Modulen");
        assert_eq!(
            f.sheet.name_in("ru"),
            "Example: grid with modules",
            "the default language"
        );
    }
}
