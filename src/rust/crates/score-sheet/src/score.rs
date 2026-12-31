//! Scoring a play with a sheet: the values typed for the table and for each player, the
//! ticked modules; out come each field's value and points, the sums per row and column, the
//! totals and the winners. The browser runs it for the live preview, the server again when
//! the play is saved (it never trusts the browser's totals).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde::{Deserialize, Serialize};

use crate::def::{FieldType, KeyOf, Scope, SheetDef, Winner};
use crate::formula::{ErrorCode, Formula, FormulaError};
use crate::num::Num;

/// A typed value: a number, or yes/no for a `check` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
    Number(Num),
}

pub type Values = BTreeMap<String, Value>;

/// What a play typed into a sheet. Players are keyed by the play's People entry ids.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inputs {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub modules: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub table: Values,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub players: BTreeMap<String, Values>,
    /// The play's number within a campaign (DEC-978), shown at the top of the sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_number: Option<u32>,
}

/// The computed side of one part (the table, or one player).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PartScore {
    /// Each field's value (formulas computed; a check is 1 or 0).
    #[serde(default)]
    pub values: BTreeMap<String, Num>,
    /// Each field's points (0 for info fields and fields of modules not ticked).
    #[serde(default)]
    pub points: BTreeMap<String, Num>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rows: BTreeMap<String, Num>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub columns: BTreeMap<String, Num>,
    /// The sum of the points of the fields that count.
    pub total: Num,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Scored {
    pub table: PartScore,
    #[serde(default)]
    pub players: BTreeMap<String, PartScore>,
    /// Each player's total: their own fields plus the table's (in a co-op play the table's).
    #[serde(default)]
    pub totals: BTreeMap<String, Num>,
    /// The players the rule makes winners (all who tie); empty in co-op, with the rule
    /// `none`, or with fewer than two players.
    #[serde(default)]
    pub winners: Vec<String>,
}

/// A value that does not fit the sheet, or a formula that failed for these values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoreError {
    /// `field_unknown`, `field_scope`, `field_computed`, `not_number`, `not_whole`,
    /// `negative`, `not_yes_no`, `module_unknown`, `player_unknown`, `formula`.
    pub code: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<FormulaError>,
}

impl std::fmt::Display for ScoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.code, self.key)?;
        if let Some(e) = &self.formula {
            write!(f, ": {e}")?;
        }
        Ok(())
    }
}

fn err(code: &str, key: &str, player: Option<&str>) -> ScoreError {
    ScoreError {
        code: code.into(),
        key: key.into(),
        player: player.map(str::to_string),
        formula: None,
    }
}

struct Part<'a> {
    def: &'a SheetDef,
    scope: Scope,
    player: Option<&'a str>,
    typed: &'a Values,
    modules: &'a BTreeSet<String>,
    /// The table's results (a player's part reads table fields there).
    table: Option<&'a PartScore>,
    formulas: &'a BTreeMap<&'a str, Formula>,
    done: BTreeMap<String, (Num, Num)>,
    sums: BTreeMap<String, Num>,
    busy: HashSet<String>,
}

impl Part<'_> {
    fn open(&self, module: Option<&String>) -> bool {
        module.is_none_or(|m| self.modules.contains(m))
    }

    /// Value and points of a field of this part.
    fn field(&mut self, key: &str) -> Result<(Num, Num), ScoreError> {
        if let Some(v) = self.done.get(key) {
            return Ok(*v);
        }
        let def = self.def;
        let f = def
            .field(key)
            .ok_or_else(|| err("field_unknown", key, self.player))?;
        if f.scope != self.scope {
            // a player's formula reads a table field: the table's result
            let t = self
                .table
                .ok_or_else(|| err("field_scope", key, self.player))?;
            return Ok((
                t.values.get(key).copied().unwrap_or_default(),
                t.points.get(key).copied().unwrap_or_default(),
            ));
        }
        if !self.busy.insert(key.to_string()) {
            return Err(ScoreError {
                formula: Some(FormulaError::named(ErrorCode::Cycle, 0, key)),
                ..err("formula", key, self.player)
            });
        }
        let open = self.open(f.module.as_ref());
        let typed = self.typed.get(key).copied();
        let pts = |v: Num, factor: Option<Num>| v.checked_mul(factor.unwrap_or(Num::ONE));
        let arith = |_| ScoreError {
            formula: Some(FormulaError::named(ErrorCode::Overflow, 0, key)),
            ..err("formula", key, self.player)
        };
        let r = match f.kind {
            FieldType::Check => {
                let yes = matches!(typed, Some(Value::Bool(true)));
                let v = Num::truth(yes);
                (
                    v,
                    if yes {
                        f.points.unwrap_or_default()
                    } else {
                        Num::ZERO
                    },
                )
            }
            FieldType::Number | FieldType::Count | FieldType::Info => {
                let v = match typed {
                    Some(Value::Number(n)) => n,
                    _ => Num::ZERO,
                };
                let p = match f.kind {
                    FieldType::Info => Num::ZERO,
                    FieldType::Count => pts(v, f.points).map_err(arith)?,
                    _ => v,
                };
                (v, p)
            }
            FieldType::Formula => {
                let formula = &self.formulas[key];
                let v = formula
                    .eval(&mut |k, points| self.lookup(k, points))
                    .map_err(|e| ScoreError {
                        formula: Some(e),
                        ..err("formula", key, self.player)
                    })?;
                (v, v)
            }
            FieldType::Lookup | FieldType::Choice => (Num::ZERO, Num::ZERO),
        };
        let r = if open { r } else { (Num::ZERO, Num::ZERO) };
        let r = (r.0, if f.scores() { r.1 } else { Num::ZERO });
        self.busy.remove(key);
        self.done.insert(key.to_string(), r);
        Ok(r)
    }

    /// The sum of the points of a row's or a column's fields of this part (a player's sum
    /// includes the table's fields there).
    fn sum(&mut self, key: &str, row: bool) -> Result<Num, ScoreError> {
        if let Some(s) = self.sums.get(key) {
            return Ok(*s);
        }
        let def = self.def;
        let scope = self.scope;
        let player_part = self.table.is_some();
        let mut s = Num::ZERO;
        for f in def.fields.iter().filter(|f| {
            (if row {
                f.row.as_deref()
            } else {
                f.column.as_deref()
            }) == Some(key)
        }) {
            if f.scope == scope || (player_part && f.scope == Scope::Table) {
                let (_, p) = self.field(&f.key)?;
                s = s
                    .checked_add(p)
                    .map_err(|_| err("formula", key, self.player))?;
            }
        }
        self.sums.insert(key.to_string(), s);
        Ok(s)
    }

    fn lookup(&mut self, k: &str, points: bool) -> Result<Num, FormulaError> {
        let what = self.def.keys().get(k).copied();
        let to_formula = |e: ScoreError| {
            e.formula
                .unwrap_or_else(|| FormulaError::named(ErrorCode::UnknownName, 0, k))
        };
        match what {
            Some(KeyOf::Field(_)) => {
                let (v, p) = self.field(k).map_err(to_formula)?;
                Ok(if points { p } else { v })
            }
            Some(KeyOf::Row) => self.sum(k, true).map_err(to_formula),
            Some(KeyOf::Column) => self.sum(k, false).map_err(to_formula),
            Some(KeyOf::Module) => Ok(Num::truth(self.modules.contains(k))),
            None => Err(FormulaError::named(ErrorCode::UnknownName, 0, k)),
        }
    }

    fn finish(mut self) -> Result<PartScore, ScoreError> {
        let def = self.def;
        let scope = self.scope;
        let mut out = PartScore::default();
        for f in def.fields.iter().filter(|f| f.scope == scope) {
            let (v, p) = self.field(&f.key)?;
            out.values.insert(f.key.clone(), v);
            out.points.insert(f.key.clone(), p);
            out.total = out
                .total
                .checked_add(p)
                .map_err(|_| err("formula", &f.key, self.player))?;
        }
        for r in &def.rows {
            let s = self.sum(&r.key, true)?;
            out.rows.insert(r.key.clone(), s);
        }
        for c in &def.columns {
            let s = self.sum(&c.key, false)?;
            out.columns.insert(c.key.clone(), s);
        }
        Ok(out)
    }
}

/// Check one part's typed values against the sheet.
fn check_values(
    def: &SheetDef,
    scope: Scope,
    typed: &Values,
    player: Option<&str>,
) -> Result<(), ScoreError> {
    for (k, v) in typed {
        let f = def
            .field(k)
            .ok_or_else(|| err("field_unknown", k, player))?;
        if f.scope != scope {
            return Err(err("field_scope", k, player));
        }
        match (f.kind, v) {
            (FieldType::Formula, _) => return Err(err("field_computed", k, player)),
            (FieldType::Check, Value::Bool(_)) => {}
            (FieldType::Check, _) => return Err(err("not_yes_no", k, player)),
            (_, Value::Bool(_)) => return Err(err("not_number", k, player)),
            (kind, Value::Number(n)) => {
                if kind == FieldType::Count && !n.is_whole() {
                    return Err(err("not_whole", k, player));
                }
                if n.is_negative() && !f.minus {
                    return Err(err("negative", k, player));
                }
            }
        }
    }
    Ok(())
}

/// Score a play. `players` are the play's People entry ids in the play's order; values of
/// anybody else are refused. The sheet must be valid ([`SheetDef::validate`]).
///
/// # Errors
/// A value that does not fit the sheet, an unknown module or player, a formula that fails
/// for these values (division by zero, a result beyond the limits).
pub fn score(def: &SheetDef, inputs: &Inputs, players: &[String]) -> Result<Scored, ScoreError> {
    for m in &inputs.modules {
        if !def.modules.iter().any(|p| &p.key == m) {
            return Err(err("module_unknown", m, None));
        }
    }
    for p in inputs.players.keys() {
        if !players.contains(p) {
            return Err(err("player_unknown", "", Some(p)));
        }
    }
    check_values(def, Scope::Table, &inputs.table, None)?;
    for (p, v) in &inputs.players {
        check_values(def, Scope::Player, v, Some(p))?;
    }
    let formulas: BTreeMap<&str, Formula> = def
        .fields
        .iter()
        .filter_map(|f| {
            let src = f.formula.as_ref()?;
            Some(
                Formula::parse(src)
                    .map(|x| (f.key.as_str(), x))
                    .map_err(|e| ScoreError {
                        formula: Some(e),
                        ..err("formula", &f.key, None)
                    }),
            )
        })
        .collect::<Result<_, _>>()?;
    let empty = Values::new();
    let table = Part {
        def,
        scope: Scope::Table,
        player: None,
        typed: &inputs.table,
        modules: &inputs.modules,
        table: None,
        formulas: &formulas,
        done: BTreeMap::new(),
        sums: BTreeMap::new(),
        busy: HashSet::new(),
    }
    .finish()?;
    let mut out = Scored::default();
    for p in players {
        let part = Part {
            def,
            scope: Scope::Player,
            player: Some(p),
            typed: inputs.players.get(p).unwrap_or(&empty),
            modules: &inputs.modules,
            table: Some(&table),
            formulas: &formulas,
            done: BTreeMap::new(),
            sums: BTreeMap::new(),
            busy: HashSet::new(),
        }
        .finish()?;
        let total = part
            .total
            .checked_add(table.total)
            .map_err(|_| err("formula", "", Some(p)))?;
        out.totals.insert(p.clone(), total);
        out.players.insert(p.clone(), part);
    }
    if !def.result.coop && players.len() >= 2 {
        let best = match def.result.winner {
            Winner::Highest => out.totals.values().max().copied(),
            Winner::Lowest => out.totals.values().min().copied(),
            Winner::None => None,
        };
        if let Some(b) = best {
            out.winners = players
                .iter()
                .filter(|p| out.totals.get(*p) == Some(&b))
                .cloned()
                .collect();
        }
    }
    out.table = table;
    Ok(out)
}

/// A co-op play's result from the sheet's threshold: won at or above it, lost below.
#[must_use]
pub fn coop_won(def: &SheetDef, s: &Scored) -> Option<bool> {
    def.result.coop_won_at.map(|at| s.table.total >= at)
}

/// The same values and result with the players keyed anew by `to` (People entries of another
/// log, or positions in a file); a player `to` answers `None` for is left out.
#[must_use]
pub fn rekey(
    inputs: &Inputs,
    scored: &Scored,
    to: impl Fn(&str) -> Option<String>,
) -> (Inputs, Scored) {
    let mut i = inputs.clone();
    i.players = inputs
        .players
        .iter()
        .filter_map(|(k, v)| Some((to(k)?, v.clone())))
        .collect();
    let mut s = scored.clone();
    s.players = scored
        .players
        .iter()
        .filter_map(|(k, v)| Some((to(k)?, v.clone())))
        .collect();
    s.totals = scored
        .totals
        .iter()
        .filter_map(|(k, v)| Some((to(k)?, *v)))
        .collect();
    s.winners = scored.winners.iter().filter_map(|k| to(k)).collect();
    (i, s)
}
