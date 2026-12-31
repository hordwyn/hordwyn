//! The definition of a sheet (format `score-sheet`, version 1; design score-sheets-1.2
//! section 6 as changed by DEC-952 and DEC-977): fields laid out as a list or a grid of rows
//! and columns, per player or for the whole table, optional modules that a play ticks, and
//! formulas. Checked by [`SheetDef::validate`] on every save and import.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::formula::{ErrorCode, Formula, FormulaError, RESERVED};
use crate::num::Num;

/// The name of the file format.
pub const FORMAT: &str = "score-sheet";
/// The version of the file format this build writes and reads.
pub const FORMAT_VERSION: u32 = 1;

pub const MAX_FIELDS: usize = 120;
pub const MAX_PARTS: usize = 30;
pub const MAX_LABEL: usize = 60;
pub const MAX_NAME: usize = 80;
pub const MAX_HELP: usize = 200;
pub const MAX_LANGUAGES: usize = 8;
pub const MAX_KEY: usize = 32;
/// The largest factor of a field (points per item, points when ticked).
pub const MAX_FACTOR: i64 = 1000;

/// Texts in several languages (DEC-952 S7): language code to text. The sheet names the
/// language shown when the reader's is missing ([`SheetDef::default_language`], review I-4).
pub type Labels = BTreeMap<String, String>;

/// The text of `labels` for `language`, else the default language's, else any.
#[must_use]
pub fn label<'a>(labels: &'a Labels, language: &str, default: &str) -> &'a str {
    labels
        .get(language)
        .or_else(|| labels.get(default))
        .or_else(|| labels.values().next())
        .map_or("", String::as_str)
}

/// What a sheet is for. A campaign sheet (part 2) follows a game group over many plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SheetKind {
    #[default]
    Game,
    Campaign,
}

/// How the fields are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// One field under the other; rows group them with a subtotal.
    #[default]
    List,
    /// Rows times columns, a field in each cell; sums per row and column.
    Grid,
}

/// The shape of play: categories filled at the end. `rounds` is kept for later (DEC-952 S2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Categories,
    Rounds,
}

/// Who wins a competitive play.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Winner {
    #[default]
    Highest,
    Lowest,
    /// Scores are kept, the winner is chosen by hand.
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResultRule {
    #[serde(default)]
    pub winner: Winner,
    /// Played together: one total for the table and the play's co-op result.
    #[serde(default)]
    pub coop: bool,
    /// A co-op play with at least this total is won, below it lost (the person may change it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coop_won_at: Option<Num>,
}

/// Who a field is filled for. (`team` is kept for later, DEC-952 S2.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    #[default]
    Player,
    /// Once for everybody at the table (a co-op game's score).
    Table,
    Team,
}

/// The building blocks (review I-5: the scope is `table`; a points list, once a type
/// `table`, is called `lookup` and kept for later with `choice`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    /// A number typed; the points are the number.
    Number,
    /// A whole number typed; the points are the number times `points`.
    Count,
    /// Yes or no; `points` when yes.
    Check,
    /// A number kept for the stats, no points.
    Info,
    /// Computed from other parts of the sheet.
    Formula,
    Lookup,
    Choice,
}

/// How a field's values are summed up in the stats per category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stat {
    #[default]
    None,
    Max,
    Min,
    Sum,
    Average,
}

/// A row, a column or a module: a key and a label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub key: String,
    pub label: Labels,
}

fn yes() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde hands a reference
fn is_true(b: &bool) -> bool {
    *b
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub key: String,
    pub label: Labels,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<Labels>,
    #[serde(rename = "type")]
    pub kind: FieldType,
    #[serde(default)]
    pub scope: Scope,
    /// Points per item (`count`) or when ticked (`check`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    /// The row (a group in a list), and in a grid the column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    /// Counted only in plays that tick this module.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// Values below zero are allowed (penalties).
    #[serde(default)]
    pub minus: bool,
    #[serde(default)]
    pub stat: Stat,
    /// Adds to the total; a formula may be a helper that does not (info never counts).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub counts: bool,
}

impl Field {
    /// Whether the field adds its points to the total.
    #[must_use]
    pub fn scores(&self) -> bool {
        self.kind != FieldType::Info && self.counts
    }

    /// Whether a play types a value into it.
    #[must_use]
    pub fn typed(&self) -> bool {
        self.kind != FieldType::Formula
    }
}

/// A sheet of format version 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetDef {
    #[serde(default)]
    pub kind: SheetKind,
    pub default_language: String,
    pub name: Labels,
    #[serde(default)]
    pub layout: Layout,
    #[serde(default)]
    pub shape: Shape,
    #[serde(default)]
    pub result: ResultRule,
    /// Kept for later (DEC-952 S2): empty in version 1.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tie_breakers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<Part>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<Part>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<Part>,
    #[serde(default)]
    pub fields: Vec<Field>,
    /// The blocks of a campaign sheet (kind `campaign`, part 2): ladder, track, checklist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub campaign: Option<crate::campaign::CampaignBlocks>,
}

/// Why a definition was refused: a stable code, the part it is about (`fields.tasks`,
/// `rows`, `name`) and for a formula the formula's own error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefError {
    pub code: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<FormulaError>,
}

impl DefError {
    fn new(code: &str, path: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            path: path.into(),
            formula: None,
        }
    }
}

impl std::fmt::Display for DefError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.code, self.path)?;
        if let Some(e) = &self.formula {
            write!(f, ": {e}")?;
        }
        Ok(())
    }
}

/// A key: a lower-case letter, then letters, digits and `_`; at most 32; no reserved word.
#[must_use]
pub fn valid_key(k: &str) -> bool {
    let mut c = k.chars();
    c.next().is_some_and(|f| f.is_ascii_lowercase())
        && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '_')
        && k.len() <= MAX_KEY
        && !RESERVED.contains(&k)
}

fn valid_language(l: &str) -> bool {
    (2..=3).contains(&l.len()) && l.chars().all(|c| c.is_ascii_lowercase())
}

fn check_labels(
    labels: &Labels,
    max: usize,
    path: &str,
    need: Option<&str>,
) -> Result<(), DefError> {
    if labels.is_empty() || labels.len() > MAX_LANGUAGES {
        return Err(DefError::new("label_missing", path));
    }
    for (lang, text) in labels {
        let t = text.trim();
        if !valid_language(lang) {
            return Err(DefError::new("language_invalid", path));
        }
        if t.is_empty()
            || t.chars().count() > max
            || t.contains(['<', '>'])
            || t.chars().any(char::is_control)
        {
            return Err(DefError::new("label_invalid", path));
        }
    }
    if let Some(l) = need
        && !labels.contains_key(l)
    {
        return Err(DefError::new("label_default_missing", path));
    }
    Ok(())
}

/// What a key names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOf<'a> {
    Field(&'a Field),
    Row,
    Column,
    Module,
}

impl SheetDef {
    /// Every key of the sheet and what it names.
    #[must_use]
    pub fn keys(&self) -> HashMap<&str, KeyOf<'_>> {
        let mut m = HashMap::new();
        for r in &self.rows {
            m.insert(r.key.as_str(), KeyOf::Row);
        }
        for c in &self.columns {
            m.insert(c.key.as_str(), KeyOf::Column);
        }
        for p in &self.modules {
            m.insert(p.key.as_str(), KeyOf::Module);
        }
        for f in &self.fields {
            m.insert(f.key.as_str(), KeyOf::Field(f));
        }
        m
    }

    #[must_use]
    pub fn field(&self, key: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.key == key)
    }

    /// The name in `language`.
    #[must_use]
    pub fn name_in(&self, language: &str) -> &str {
        label(&self.name, language, &self.default_language)
    }

    /// # Errors
    /// The first rule the sheet breaks.
    #[allow(clippy::too_many_lines)] // one rule after the other, in the order of the format
    pub fn validate(&self) -> Result<(), DefError> {
        if self.kind == SheetKind::Campaign {
            return self.validate_campaign();
        }
        if self.campaign.is_some() {
            return Err(DefError::new("campaign_needs_kind", "campaign"));
        }
        if self.shape != Shape::Categories {
            return Err(DefError::new("shape_not_supported", "shape"));
        }
        if !self.tie_breakers.is_empty() {
            return Err(DefError::new("tie_breakers_not_supported", "tie_breakers"));
        }
        if !valid_language(&self.default_language) {
            return Err(DefError::new("language_invalid", "default_language"));
        }
        let lang = Some(self.default_language.as_str());
        check_labels(&self.name, MAX_NAME, "name", lang)?;
        if self.fields.is_empty() || self.fields.len() > MAX_FIELDS {
            return Err(DefError::new("fields_count", "fields"));
        }
        if self.layout == Layout::List && !self.columns.is_empty() {
            return Err(DefError::new("columns_need_grid", "columns"));
        }
        if self.layout == Layout::Grid && (self.rows.is_empty() || self.columns.is_empty()) {
            return Err(DefError::new("grid_needs_rows_and_columns", "rows"));
        }
        if self.result.coop_won_at.is_some() && !self.result.coop {
            return Err(DefError::new("won_at_needs_coop", "result.coop_won_at"));
        }
        let mut seen = BTreeSet::new();
        for (list, name) in [
            (&self.rows, "rows"),
            (&self.columns, "columns"),
            (&self.modules, "modules"),
        ] {
            if list.len() > MAX_PARTS {
                return Err(DefError::new("parts_count", name));
            }
            for p in list {
                let path = format!("{name}.{}", p.key);
                if !valid_key(&p.key) {
                    return Err(DefError::new("key_invalid", path));
                }
                if !seen.insert(p.key.as_str()) {
                    return Err(DefError::new("key_twice", path));
                }
                check_labels(&p.label, MAX_LABEL, &path, lang)?;
            }
        }
        let has = |list: &Vec<Part>, k: &Option<String>| {
            k.as_ref().is_none_or(|k| list.iter().any(|p| &p.key == k))
        };
        let mut cells = BTreeSet::new();
        for f in &self.fields {
            let path = format!("fields.{}", f.key);
            if !valid_key(&f.key) {
                return Err(DefError::new("key_invalid", path));
            }
            if !seen.insert(f.key.as_str()) {
                return Err(DefError::new("key_twice", path));
            }
            check_labels(&f.label, MAX_LABEL, &path, lang)?;
            if let Some(h) = &f.help {
                check_labels(h, MAX_HELP, &path, None)?;
            }
            if matches!(f.kind, FieldType::Lookup | FieldType::Choice) {
                return Err(DefError::new("type_not_supported", path));
            }
            if f.scope == Scope::Team {
                return Err(DefError::new("scope_not_supported", path));
            }
            if self.result.coop && f.scope == Scope::Player && f.scores() {
                return Err(DefError::new("coop_player_field_counts", path));
            }
            match f.kind {
                FieldType::Count | FieldType::Check => {
                    let Some(p) = f.points else {
                        return Err(DefError::new("points_missing", path));
                    };
                    let lim = Num::int(MAX_FACTOR).unwrap_or_default();
                    if p.abs() > lim {
                        return Err(DefError::new("points_too_large", path));
                    }
                }
                _ if f.points.is_some() => return Err(DefError::new("points_not_allowed", path)),
                _ => {}
            }
            if (f.kind == FieldType::Formula) != f.formula.is_some() {
                return Err(DefError::new(
                    if f.formula.is_some() {
                        "formula_not_allowed"
                    } else {
                        "formula_missing"
                    },
                    path,
                ));
            }
            if !has(&self.rows, &f.row) {
                return Err(DefError::new("row_unknown", path));
            }
            if !has(&self.columns, &f.column) {
                return Err(DefError::new("column_unknown", path));
            }
            if !has(&self.modules, &f.module) {
                return Err(DefError::new("module_unknown", path));
            }
            if self.layout == Layout::Grid {
                match (&f.row, &f.column) {
                    (Some(r), Some(c)) => {
                        if !cells.insert((r.clone(), c.clone(), f.scope == Scope::Table)) {
                            return Err(DefError::new("cell_twice", path));
                        }
                    }
                    (None, None) => {}
                    _ => return Err(DefError::new("cell_incomplete", path)),
                }
            }
        }
        self.check_formulas()
    }

    /// A campaign sheet: a name in the default language and valid blocks; no fields,
    /// rows, columns or modules of its own (they are the per-game sheet's).
    fn validate_campaign(&self) -> Result<(), DefError> {
        if !valid_language(&self.default_language) {
            return Err(DefError::new("language_invalid", "default_language"));
        }
        check_labels(
            &self.name,
            MAX_NAME,
            "name",
            Some(self.default_language.as_str()),
        )?;
        if !(self.fields.is_empty()
            && self.rows.is_empty()
            && self.columns.is_empty()
            && self.modules.is_empty())
        {
            return Err(DefError::new("campaign_has_fields", "fields"));
        }
        self.campaign
            .as_ref()
            .ok_or_else(|| DefError::new("campaign_empty", "campaign"))?
            .validate(None)
    }

    fn check_formulas(&self) -> Result<(), DefError> {
        let keys = self.keys();
        let mut deps: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for f in &self.fields {
            if let Some(src) = &f.formula {
                let path = format!("fields.{}", f.key);
                let err = |e: FormulaError| DefError {
                    code: "formula_invalid".into(),
                    path: path.clone(),
                    formula: Some(e),
                };
                let parsed = Formula::parse(src).map_err(err)?;
                let mut d = Vec::new();
                for r in parsed.references() {
                    let Some((k, what)) = keys.get_key_value(r.key.as_str()) else {
                        return Err(err(FormulaError::named(
                            ErrorCode::UnknownName,
                            r.at,
                            &r.key,
                        )));
                    };
                    match what {
                        KeyOf::Field(g) => {
                            if f.scope == Scope::Table && g.scope == Scope::Player {
                                return Err(err(FormulaError::named(
                                    ErrorCode::Scope,
                                    r.at,
                                    &r.key,
                                )));
                            }
                        }
                        _ if r.points => {
                            return Err(err(FormulaError::named(ErrorCode::Syntax, r.at, &r.key)));
                        }
                        KeyOf::Module | KeyOf::Row | KeyOf::Column => {}
                    }
                    d.push(*k);
                }
                deps.insert(f.key.as_str(), d);
            }
        }
        // a row or a column depends on its fields
        for f in &self.fields {
            for part in [&f.row, &f.column].into_iter().flatten() {
                deps.entry(part.as_str()).or_default().push(f.key.as_str());
            }
        }
        // a depth-first walk; a key met again on the way is a cycle
        let mut state: HashMap<&str, u8> = HashMap::new();
        for k in deps.keys() {
            let mut path = Vec::new();
            if let Some(cycle) = visit(k, &deps, &mut state, &mut path) {
                let field = cycle
                    .iter()
                    .find(|k| self.field(k).is_some_and(|f| f.formula.is_some()))
                    .copied()
                    .unwrap_or(cycle[0]);
                return Err(DefError {
                    code: "formula_cycle".into(),
                    path: format!("fields.{field}"),
                    formula: Some(FormulaError::named(ErrorCode::Cycle, 0, &cycle.join(" > "))),
                });
            }
        }
        Ok(())
    }
}

/// A depth-first walk over the dependencies; a key met again on the way is a cycle (its
/// keys are answered).
fn visit<'a>(
    k: &'a str,
    deps: &BTreeMap<&'a str, Vec<&'a str>>,
    state: &mut HashMap<&'a str, u8>,
    path: &mut Vec<&'a str>,
) -> Option<Vec<&'a str>> {
    match state.get(k) {
        Some(2) => return None,
        Some(1) => {
            let from = path.iter().position(|p| *p == k).unwrap_or(0);
            return Some(path[from..].to_vec());
        }
        _ => {}
    }
    state.insert(k, 1);
    path.push(k);
    for d in deps.get(k).into_iter().flatten() {
        if let Some(c) = visit(d, deps, state, path) {
            return Some(c);
        }
    }
    path.pop();
    state.insert(k, 2);
    None
}
