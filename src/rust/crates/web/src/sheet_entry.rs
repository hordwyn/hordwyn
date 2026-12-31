//! Typing a play into a score sheet (#28): the ticked modules, the table's fields (a grid of
//! rows and columns with their sums, or a list), each player's fields, and the totals as the
//! person types. The scoring is the server's own code (`score-sheet`, DEC-976): the play
//! dialog, the builder's preview and "Score with a sheet" all show what the server will
//! store. The words are built here as plain data and tested; the components lay them out.

use std::collections::{BTreeMap, BTreeSet};

use leptos::prelude::*;
use score_sheet::def::{FieldType, Layout, Scope, label};
use score_sheet::{
    DefError, Field, FormulaError, Inputs, Num, ScoreError, Scored, SheetDef, Value,
};

use crate::i18n::{I18n, use_i18n};

/// The look of a text field (as `ui::Input`), for the inputs drawn here.
pub(crate) const FIELD_CLASS: &str = "flex w-full rounded-md border border-input bg-background px-3 py-1 text-sm \
    shadow-sm transition-colors placeholder:text-muted-foreground focus-visible:outline-none \
    focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50";

/// The part of the table (the players' parts are their People entry ids).
pub const TABLE: &str = "table";

/// What was typed: `(part, field key)` to text; a ticked yes/no field is `"1"`.
pub type Typed = BTreeMap<(String, String), String>;

/// The entry's state, owned by the dialog or page that shows it.
#[derive(Clone, Copy)]
pub struct EntryState {
    pub def: RwSignal<Option<SheetDef>>,
    /// The players: People entry id and name, in the play's order.
    pub players: RwSignal<Vec<(String, String)>>,
    pub typed: RwSignal<Typed>,
    pub modules: RwSignal<BTreeSet<String>>,
    pub game_number: RwSignal<String>,
    /// The fields marked after a failed save (or while typing): `(part, key)`.
    pub bad: RwSignal<Vec<(String, String)>>,
}

impl EntryState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            def: RwSignal::new(None),
            players: RwSignal::new(Vec::new()),
            typed: RwSignal::new(Typed::new()),
            modules: RwSignal::new(BTreeSet::new()),
            game_number: RwSignal::new(String::new()),
            bad: RwSignal::new(Vec::new()),
        }
    }

    /// Fresh values for a sheet.
    pub fn reset(&self, def: Option<SheetDef>) {
        self.def.set(def);
        self.typed.set(Typed::new());
        self.modules.set(BTreeSet::new());
        self.game_number.set(String::new());
        self.bad.set(Vec::new());
    }

    fn player_ids(&self) -> Vec<String> {
        self.players
            .with(|p| p.iter().map(|(id, _)| id.clone()).collect())
    }

    /// The inputs as the save sends them, or the fields that are not numbers.
    ///
    /// # Errors
    /// The fields whose text is not a number.
    pub fn inputs(&self) -> Result<Inputs, Vec<(String, String)>> {
        let Some(def) = self.def.get() else {
            return Ok(Inputs::default());
        };
        inputs_of(
            &def,
            &self.typed.get(),
            &self.modules.get(),
            &self.player_ids(),
            &self.game_number.get(),
        )
    }
}

impl Default for EntryState {
    fn default() -> Self {
        Self::new()
    }
}

/// The inputs of typed texts: empty fields are left out, a yes/no field is ticked by `"1"`,
/// values of players no longer at the table are dropped.
///
/// # Errors
/// The `(part, key)` of each text that is not a number.
pub fn inputs_of(
    def: &SheetDef,
    typed: &Typed,
    modules: &BTreeSet<String>,
    players: &[String],
    game_number: &str,
) -> Result<Inputs, Vec<(String, String)>> {
    let mut out = Inputs {
        modules: modules
            .iter()
            .filter(|m| def.modules.iter().any(|p| &p.key == *m))
            .cloned()
            .collect(),
        game_number: game_number.trim().parse().ok(),
        ..Inputs::default()
    };
    let mut bad = Vec::new();
    for ((part, key), text) in typed {
        let Some(f) = def.field(key) else { continue };
        if !f.typed() || text.trim().is_empty() {
            continue;
        }
        let is_table = part == TABLE;
        if is_table != (f.scope == Scope::Table) || (!is_table && !players.contains(part)) {
            continue;
        }
        let value = if f.kind == FieldType::Check {
            if text == "1" {
                Value::Bool(true)
            } else {
                continue;
            }
        } else if let Some(n) = Num::parse(text) {
            Value::Number(n)
        } else {
            bad.push((part.clone(), key.clone()));
            continue;
        };
        let target = if is_table {
            &mut out.table
        } else {
            out.players.entry(part.clone()).or_default()
        };
        target.insert(key.clone(), value);
    }
    if bad.is_empty() { Ok(out) } else { Err(bad) }
}

/// A number as the reader writes it.
#[must_use]
pub fn num_text(i: &I18n, n: Num) -> String {
    i.number(n.to_f64())
}

/// The label of a field in the reader's language.
#[must_use]
pub fn field_label(def: &SheetDef, key: &str, lang: &str) -> String {
    let keys = def.keys();
    let labels = match keys.get(key) {
        Some(score_sheet::def::KeyOf::Field(f)) => Some(&f.label),
        Some(_) => def
            .rows
            .iter()
            .chain(&def.columns)
            .chain(&def.modules)
            .find(|p| p.key == key)
            .map(|p| &p.label),
        None => None,
    };
    labels.map_or_else(
        || key.to_string(),
        |l| label(l, lang, &def.default_language).to_string(),
    )
}

/// A formula's error in words: "Division by zero (at 7)".
#[must_use]
pub fn formula_text(i: &I18n, e: &FormulaError) -> String {
    i.t_args(
        &format!("sheet-formula-{}", e.code.as_str()),
        &[
            ("name", e.name.clone().unwrap_or_default().into()),
            ("at", (e.at + 1).to_string().into()),
        ],
    )
}

/// A value or formula that failed for these values, in words.
#[must_use]
pub fn score_error_text(i: &I18n, def: &SheetDef, e: &ScoreError, lang: &str) -> String {
    let field = field_label(def, &e.key, lang);
    let line = i.t_args(
        &format!("sheet-error-{}", e.code),
        &[("field", field.into())],
    );
    match &e.formula {
        Some(f) => format!("{line} {}", formula_text(i, f)),
        None => line,
    }
}

/// A rule the definition breaks, in words, naming the part.
#[must_use]
pub fn def_error_text(i: &I18n, def: &SheetDef, e: &DefError, lang: &str) -> String {
    let part = e
        .path
        .split_once('.')
        .map_or_else(String::new, |(_, k)| field_label(def, k, lang));
    let line = i.t_args(&format!("sheet-def-{}", e.code), &[("part", part.into())]);
    match &e.formula {
        Some(f) => format!("{line} {}", formula_text(i, f)),
        None => line,
    }
}

/// The totals in words: "Anna 21, Ben 18 - Anna won" or the table's total.
#[must_use]
pub fn totals_text(i: &I18n, def: &SheetDef, s: &Scored, players: &[(String, String)]) -> String {
    if def.result.coop || players.is_empty() {
        return i.t_args(
            "sheet-total-table",
            &[("total", num_text(i, s.table.total).into())],
        );
    }
    let each: Vec<String> = players
        .iter()
        .map(|(id, name)| {
            let t = s.totals.get(id).copied().unwrap_or_default();
            format!("{name} {}", num_text(i, t))
        })
        .collect();
    let mut line = each.join(", ");
    let winners: Vec<String> = players
        .iter()
        .filter(|(id, _)| s.winners.contains(id))
        .map(|(_, n)| n.clone())
        .collect();
    if !winners.is_empty() {
        line.push_str(" - ");
        line.push_str(&i.t_args("sheet-total-won", &[("names", winners.join(", ").into())]));
    }
    line
}

fn field_id(part: &str, key: &str) -> String {
    format!("se-{part}-{key}")
}

/// The entry for the sheet in `state`: modules, the table's part, each player's part, and the
/// totals. `scored` is the live result (or why it failed).
#[component]
pub fn SheetEntry(state: EntryState) -> impl IntoView {
    let i18n = use_i18n();
    let lang = i18n.locale().to_string();
    let s = state;
    let scored = Memo::new(move |_| {
        let def = s.def.get()?;
        let players: Vec<String> = s
            .players
            .with(|p| p.iter().map(|(id, _)| id.clone()).collect());
        Some(match s.inputs() {
            Ok(inputs) => score_sheet::score(&def, &inputs, &players).map_err(Some),
            Err(_) => Err(None),
        })
    });
    let i2 = i18n.clone();
    let lang2 = lang.clone();
    let summary = move || {
        let def = s.def.get()?;
        let players = s.players.get();
        Some(match scored.get()? {
            Ok(sc) => (false, totals_text(&i2, &def, &sc, &players)),
            Err(Some(e)) => (true, score_error_text(&i2, &def, &e, &lang2)),
            Err(None) => (true, i2.t("sheet-error-not_number_typed")),
        })
    };
    let lang3 = lang.clone();
    view! {
        {move || s.def.get().map(|def| {
            let lang = lang3.clone();
            let modules = def.modules.clone();
            let has_table = def.fields.iter().any(|f| f.scope == Scope::Table);
            let has_player = def.fields.iter().any(|f| f.scope == Scope::Player);
            let d2 = def.clone();
            let l2 = lang.clone();
            view! {
                <div class="grid gap-4" data-testid="sheet-entry">
                    <div class="w-28">
                        <ui::FormField id="se-game-number" label=use_i18n().t("sheet-game-number")>
                            <ui::Input id="se-game-number" value=s.game_number inputmode="numeric" autocomplete="off"/>
                        </ui::FormField>
                    </div>
                    {(!modules.is_empty()).then(|| {
                        let lang = lang.clone();
                        view! {
                            <fieldset class="grid gap-2" data-testid="sheet-modules">
                                <legend class="text-sm font-medium">{use_i18n().t("sheet-modules")}</legend>
                                <div class="flex flex-wrap gap-x-4 gap-y-2">
                                    {modules.into_iter().map(|m| {
                                        let id = format!("se-module-{}", m.key);
                                        let id2 = id.clone();
                                        let key = m.key.clone();
                                        let key2 = m.key.clone();
                                        let text = label(&m.label, &lang, &def.default_language).to_string();
                                        view! {
                                            <label r#for=id2 class="flex items-center gap-2 text-sm">
                                                <input id=id type="checkbox" class="size-4"
                                                    prop:checked=move || s.modules.with(|ms| ms.contains(&key))
                                                    on:change=move |ev| {
                                                        let on = event_target_checked(&ev);
                                                        s.modules.update(|ms| {
                                                            if on { ms.insert(key2.clone()); } else { ms.remove(&key2); }
                                                        });
                                                    }/>
                                                {text}
                                            </label>
                                        }
                                    }).collect_view()}
                                </div>
                            </fieldset>
                        }
                    })}
                    {has_table.then(|| view! { <PartView state=s def=d2.clone() part=TABLE.to_string() name=use_i18n().t("sheet-part-table") scored=scored lang=l2.clone()/> })}
                    {has_player.then(|| {
                        let d3 = d2.clone();
                        let l3 = l2.clone();
                        move || s.players.get().into_iter().map(|(id, name)| {
                            view! { <PartView state=s def=d3.clone() part=id name=name scored=scored lang=l3.clone()/> }
                        }).collect_view()
                    })}
                </div>
            }
        })}
        {move || summary().map(|(bad, text)| view! {
            <p class=if bad { "text-sm text-destructive" } else { "text-sm font-medium" }
                role="status" data-testid="sheet-totals">{text}</p>
        })}
    }
}

type Live = Memo<Option<Result<Scored, Option<ScoreError>>>>;

/// One part (the table, or a player): the grid of its cells with the sums, the fields
/// outside the grid grouped by row, and the fields of each ticked module.
#[component]
fn PartView(
    state: EntryState,
    def: SheetDef,
    part: String,
    name: String,
    scored: Live,
    lang: String,
) -> impl IntoView {
    let scope = if part == TABLE {
        Scope::Table
    } else {
        Scope::Player
    };
    let mine: Vec<Field> = def
        .fields
        .iter()
        .filter(|f| f.scope == scope)
        .cloned()
        .collect();
    let in_grid = |f: &Field| def.layout == Layout::Grid && f.row.is_some() && f.column.is_some();
    let grid = def.layout == Layout::Grid && mine.iter().any(in_grid);
    let loose: Vec<Field> = mine
        .iter()
        .filter(|f| !in_grid(f) && f.module.is_none())
        .cloned()
        .collect();
    let gated: Vec<(String, String, Vec<Field>)> = def
        .modules
        .iter()
        .filter_map(|m| {
            let fs: Vec<Field> = mine
                .iter()
                .filter(|f| !in_grid(f) && f.module.as_deref() == Some(m.key.as_str()))
                .cloned()
                .collect();
            (!fs.is_empty()).then(|| {
                (
                    m.key.clone(),
                    label(&m.label, &lang, &def.default_language).to_string(),
                    fs,
                )
            })
        })
        .collect();
    let testid = format!("se-part-{part}");
    let grid_view = grid.then(|| {
        view! { <GridView state=state def=def.clone() part=part.clone() scored=scored lang=lang.clone()/> }
    });
    let loose_view = (!loose.is_empty()).then(|| {
        view! { <FieldList state=state def=def.clone() part=part.clone() fields=loose scored=scored lang=lang.clone()/> }
    });
    let gated_view = gated
        .into_iter()
        .map(|(key, title, fs)| {
            let watch = key.clone();
            let (def, part, lang) = (def.clone(), part.clone(), lang.clone());
            view! {
                <Show when=move || state.modules.with(|m| m.contains(&watch))>
                    <div class="grid gap-2 border-l-2 border-border pl-3" data-testid=format!("se-module-fields-{key}")>
                        <p class="text-xs font-medium text-muted-foreground">{title.clone()}</p>
                        <FieldList state=state def=def.clone() part=part.clone() fields=fs.clone() scored=scored lang=lang.clone()/>
                    </div>
                </Show>
            }
        })
        .collect_view();
    view! {
        <section class="grid gap-3 rounded-xl border border-border p-3" data-testid=testid>
            <h4 class="text-sm font-semibold">{name}</h4>
            {grid_view}
            {loose_view}
            {gated_view}
        </section>
    }
}

/// The value a part's sum or formula shows.
fn shown(
    scored: Live,
    part: &str,
    pick: impl Fn(&score_sheet::PartScore) -> Option<Num>,
) -> Option<Num> {
    let p = scored.get()?.ok()?;
    let x = if part == TABLE {
        Some(&p.table)
    } else {
        p.players.get(part)
    };
    x.and_then(pick)
}

#[component]
fn GridView(
    state: EntryState,
    def: SheetDef,
    part: String,
    scored: Live,
    lang: String,
) -> impl IntoView {
    let i18n = use_i18n();
    let scope = if part == TABLE {
        Scope::Table
    } else {
        Scope::Player
    };
    let head = "px-2 py-1 text-left text-xs font-medium text-muted-foreground";
    let cols = def.columns.clone();
    let rows = def.rows.clone();
    let (p1, p2) = (part.clone(), part.clone());
    let lang2 = lang.clone();
    let d2 = def.clone();
    view! {
        <div class="overflow-x-auto">
            <table class="border-collapse text-sm" data-testid=format!("se-grid-{part}")>
                <caption class="sr-only">{i18n.t("sheet-grid")}</caption>
                <thead>
                    <tr class="border-b border-border">
                        <th scope="col" class=head></th>
                        {cols.iter().map(|c| view! { <th scope="col" class=head>{label(&c.label, &lang, &def.default_language).to_string()}</th> }).collect_view()}
                        <th scope="col" class=head>{i18n.t("sheet-sum")}</th>
                    </tr>
                </thead>
                <tbody>
                    {rows.iter().map(|r| {
                        let rk = r.key.clone();
                        let part = p1.clone();
                        let cells = cols.iter().map(|c| {
                            let f = d2.fields.iter().find(|f| f.scope == scope && f.row.as_deref() == Some(r.key.as_str()) && f.column.as_deref() == Some(c.key.as_str())).cloned();
                            let part = part.clone();
                            let lang = lang2.clone();
                            let d = d2.clone();
                            view! {
                                <td class="px-1 py-1">
                                    {f.map(|f| view! { <FieldInput state=state def=d part=part field=f scored=scored lang=lang compact=true/> })}
                                </td>
                            }
                        }).collect_view();
                        let part2 = part.clone();
                        let row_id = format!("se-row-sum-{part2}-{rk}");
                        view! {
                            <tr class="border-b border-border last:border-0">
                                <th scope="row" class="px-2 py-1 text-left font-normal">{label(&r.label, &lang2, &d2.default_language).to_string()}</th>
                                {cells}
                                <td class="px-2 py-1 tabular-nums" data-testid=row_id>
                                    {
                                        let i = use_i18n();
                                        let rk = rk.clone();
                                        move || shown(scored, &part2, |p| p.rows.get(&rk).copied()).map(|n| num_text(&i, n))
                                    }
                                </td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
                <tfoot>
                    <tr class="border-t border-border">
                        <th scope="row" class=head>{i18n.t("sheet-sum")}</th>
                        {def.columns.iter().map(|c| {
                            let ck = c.key.clone();
                            let part = p2.clone();
                            let col_id = format!("se-column-sum-{part}-{ck}");
                            let i = use_i18n();
                            view! {
                                <td class="px-2 py-1 tabular-nums" data-testid=col_id>
                                    {move || shown(scored, &part, |p| p.columns.get(&ck).copied()).map(|n| num_text(&i, n))}
                                </td>
                            }
                        }).collect_view()}
                        <td></td>
                    </tr>
                </tfoot>
            </table>
        </div>
    }
}

/// Fields one under the other, a row's fields under its label (a list's group).
#[component]
fn FieldList(
    state: EntryState,
    def: SheetDef,
    part: String,
    fields: Vec<Field>,
    scored: Live,
    lang: String,
) -> impl IntoView {
    let mut groups: Vec<(Option<String>, Vec<Field>)> = Vec::new();
    for f in fields {
        match groups.iter_mut().find(|(r, _)| *r == f.row) {
            Some((_, list)) => list.push(f),
            None => groups.push((f.row.clone(), vec![f])),
        }
    }
    groups
        .into_iter()
        .map(|(row, fs)| {
            let title = row.as_ref().map(|r| field_label(&def, r, &lang));
            let (def, part, lang) = (def.clone(), part.clone(), lang.clone());
            let sum = row.clone().map(|rk| {
                let part = part.clone();
                let i = use_i18n();
                move || shown(scored, &part, |p| p.rows.get(&rk).copied()).map(|n| num_text(&i, n))
            });
            view! {
                <div class="grid gap-2">
                    {title.map(|t| view! { <p class="flex gap-2 text-xs font-medium text-muted-foreground"><span>{t}</span><span class="tabular-nums">{sum}</span></p> })}
                    <div class="grid gap-2 sm:grid-cols-2">
                        {fs.into_iter().map(|f| view! { <FieldInput state=state def=def.clone() part=part.clone() field=f scored=scored lang=lang.clone() compact=false/> }).collect_view()}
                    </div>
                </div>
            }
        })
        .collect_view()
}

/// One field: a number, a yes/no box, or a computed value.
#[component]
fn FieldInput(
    state: EntryState,
    def: SheetDef,
    part: String,
    field: Field,
    scored: Live,
    lang: String,
    compact: bool,
) -> impl IntoView {
    let id = field_id(&part, &field.key);
    let text = label(&field.label, &lang, &def.default_language).to_string();
    let help = field
        .help
        .as_ref()
        .map(|h| label(h, &lang, &def.default_language).to_string());
    let key = (part.clone(), field.key.clone());
    let gated = field.module.clone();
    let open = move || {
        gated
            .as_ref()
            .is_none_or(|m| state.modules.with(|ms| ms.contains(m)))
    };
    let label_class = if compact { "sr-only" } else { "text-sm" };
    let control = match field.kind {
        FieldType::Check => {
            let (k1, k2) = (key.clone(), key.clone());
            view! {
                <input id=id.clone() type="checkbox" class="size-4" disabled=move || !open()
                    prop:checked=move || state.typed.with(|t| t.get(&k1).is_some_and(|v| v == "1"))
                    on:change=move |ev| {
                        let on = event_target_checked(&ev);
                        state.typed.update(|t| { t.insert(k2.clone(), if on { "1".into() } else { String::new() }); });
                    }/>
            }
            .into_any()
        }
        FieldType::Formula => {
            let fk = field.key.clone();
            let part = part.clone();
            let out_id = format!("se-out-{part}-{fk}");
            let i = use_i18n();
            view! {
                <output id=id.clone() class="tabular-nums font-medium" data-testid=out_id>
                    {move || shown(scored, &part, |p| p.values.get(&fk).copied()).map_or_else(|| "-".to_string(), |n| num_text(&i, n))}
                </output>
            }
            .into_any()
        }
        _ => {
            let (k1, k2, k3) = (key.clone(), key.clone(), key.clone());
            let mode = if field.kind == FieldType::Count {
                "numeric"
            } else {
                "decimal"
            };
            view! {
                <input id=id.clone() type="text" inputmode=mode autocomplete="off"
                    class=ui::cn(&[FIELD_CLASS, "h-9 w-20 aria-[invalid=true]:border-destructive"])
                    disabled=move || !open()
                    aria-invalid=move || state.bad.with(|b| b.contains(&k3)).then_some("true")
                    prop:value=move || state.typed.with(|t| t.get(&k1).cloned().unwrap_or_default())
                    on:input=move |ev| {
                        let v = event_target_value(&ev);
                        state.typed.update(|t| { t.insert(k2.clone(), v); });
                    }/>
            }
            .into_any()
        }
    };
    let points = field.points.map(|p| {
        let i = use_i18n();
        i.t_args("sheet-points-each", &[("points", num_text(&i, p).into())])
    });
    view! {
        <div class=if compact { "flex items-center" } else { "flex flex-wrap items-center gap-2" }>
            <label r#for=id class=label_class>{text}</label>
            {control}
            {(!compact).then(|| points.map(|p| view! { <span class="text-xs text-muted-foreground">{p}</span> }))}
            {(!compact).then(|| help.map(|h| view! { <span class="w-full text-xs text-muted-foreground">{h}</span> }))}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def() -> SheetDef {
        serde_json::from_value(serde_json::json!({
            "default_language": "en",
            "name": {"en": "Test"},
            "modules": [{"key": "extra", "label": {"en": "Extra", "de": "Zusatz"}}],
            "fields": [
                {"key": "gold", "label": {"en": "Gold", "de": "Gold"}, "type": "count", "points": 3},
                {"key": "card", "label": {"en": "Card", "de": "Karte"}, "type": "check", "points": 2},
                {"key": "turn", "label": {"en": "Turn"}, "type": "number", "scope": "table"},
                {"key": "bonus", "label": {"en": "Bonus"}, "type": "number", "module": "extra"},
                {"key": "per", "label": {"en": "Per turn"}, "type": "formula", "formula": "gold / turn"}
            ]
        }))
        .unwrap()
    }

    fn typed(rows: &[(&str, &str, &str)]) -> Typed {
        rows.iter()
            .map(|(p, k, v)| (((*p).to_string(), (*k).to_string()), (*v).to_string()))
            .collect()
    }

    #[test]
    fn typed_texts_become_the_inputs_the_server_takes() {
        let d = def();
        let players = ["a".to_string()];
        let t = typed(&[
            ("a", "gold", " 4 "),
            ("a", "card", "1"),
            ("a", "bonus", ""),
            (TABLE, "turn", "2"),
            ("gone", "gold", "9"),
            (TABLE, "gold", "5"),
        ]);
        let mods = BTreeSet::from(["extra".to_string(), "old".to_string()]);
        let i = inputs_of(&d, &t, &mods, &players, "3").unwrap();
        assert_eq!(i.modules, BTreeSet::from(["extra".to_string()]));
        assert_eq!(i.game_number, Some(3));
        assert_eq!(
            i.table.len(),
            1,
            "a player field typed for the table is left out"
        );
        assert_eq!(i.players.len(), 1, "a player no longer there is left out");
        assert_eq!(
            i.players["a"]["gold"],
            Value::Number(Num::parse("4").unwrap())
        );
        assert_eq!(i.players["a"]["card"], Value::Bool(true));
        let bad = inputs_of(&d, &typed(&[("a", "gold", "four")]), &mods, &players, "").unwrap_err();
        assert_eq!(bad, [("a".to_string(), "gold".to_string())]);
    }

    #[test]
    #[allow(clippy::many_single_char_names)]
    fn errors_and_totals_read_as_sentences() {
        let en = I18n::new("en", BTreeMap::new());
        let d = def();
        let players = vec![
            ("a".to_string(), "Anna".to_string()),
            ("b".to_string(), "Ben".to_string()),
        ];
        let ids: Vec<String> = players.iter().map(|p| p.0.clone()).collect();
        let t = typed(&[("a", "gold", "4"), ("b", "gold", "2"), (TABLE, "turn", "2")]);
        let i = inputs_of(&d, &t, &BTreeSet::new(), &ids, "").unwrap();
        let s = score_sheet::score(&d, &i, &ids).unwrap();
        assert_eq!(
            totals_text(&en, &d, &s, &players),
            "Anna 16, Ben 9 - Anna won"
        );
        let t = typed(&[("a", "gold", "4"), (TABLE, "turn", "0")]);
        let i = inputs_of(&d, &t, &BTreeSet::new(), &ids, "").unwrap();
        let e = score_sheet::score(&d, &i, &ids).unwrap_err();
        assert_eq!(
            score_error_text(&en, &d, &e, "en"),
            "Per turn cannot be computed: Division by zero at character 6."
        );
        let mut broken = d.clone();
        broken.fields[4].formula = Some("gold / nope".into());
        let de = I18n::new("de", BTreeMap::new());
        let e = broken.validate().unwrap_err();
        assert_eq!(
            def_error_text(&de, &broken, &e, "de"),
            "Die Formel von \u{201e}Per turn\u{201c} ist fehlerhaft: Unbekannter Name \u{201e}nope\u{201c} an Zeichen 8."
        );
        assert_eq!(field_label(&d, "extra", "de"), "Zusatz");
        assert_eq!(
            field_label(&d, "card", "ru"),
            "Card",
            "the default language"
        );
    }
}
