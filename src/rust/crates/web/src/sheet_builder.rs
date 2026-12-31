//! The score-sheet builder (#28, design Q11; DEC-980: a generic engine of building blocks):
//! `/sheets/new?item=<game>` makes a sheet (or imports a sheet file), `/sheets/<id>` shows
//! one and lets its maker and admins change it. Settings at the top (name, languages,
//! layout, who wins, co-op), then rows, columns and modules, then the fields (type, scope,
//! points, formula, place, module, stat), and a live preview with two made-up players that
//! runs the same scoring the server runs. Labels are edited per language; the sheet's
//! default language is shown when a reader's language has none (DEC-952 S7). Making a sheet
//! needs the maker's CC0 agreement (S8).

use std::collections::BTreeSet;

use contracts::{ImportSheetDto, SaveSheetDto, SheetDto};
use leptos::prelude::*;
use leptos_router::hooks::{use_params_map, use_query_map};
use score_sheet::def::{Layout, Part, ResultRule, Scope, Stat, Winner};
use score_sheet::{Field, FieldType, Labels, Num, SheetDef, SheetKind};
use ui::{
    Button, ButtonLink, ButtonVariant, Checkbox, FormField, Input, Label, Select, SelectOption,
    Switch,
};

use crate::api;
use crate::i18n::{t, use_i18n};
use crate::pages::PageTitle;
use crate::settings::{Lead, Outcome, loaded};
use crate::sheet_entry::{EntryState, FIELD_CLASS, SheetEntry, def_error_text};

/// Languages a label may be written in (the app's and the household's first, then common
/// ones); the sheet names its default.
pub const LANGUAGES: &[&str] = &[
    "en", "de", "ru", "fr", "es", "it", "nl", "pl", "pt", "sv", "da", "fi", "nb", "cs", "uk", "tr",
    "ja", "ko", "zh",
];

/// A key from a label: lower-case ASCII letters, digits and `_`, starting with a letter, at
/// most 32, not a word of the formula language, and not one of `taken`.
#[must_use]
pub fn key_from(label: &str, taken: &BTreeSet<String>) -> String {
    let mut k = String::new();
    for c in label.chars().flat_map(char::to_lowercase) {
        let c = match c {
            '\u{e4}' => 'a',
            '\u{f6}' => 'o',
            '\u{fc}' => 'u',
            '\u{df}' => 's',
            c => c,
        };
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            k.push(c);
        } else if !k.ends_with('_') && !k.is_empty() {
            k.push('_');
        }
    }
    let mut k: String = k.trim_matches('_').chars().take(28).collect();
    if !k.starts_with(|c: char| c.is_ascii_lowercase()) {
        k = format!("f_{k}");
    }
    let k = k.trim_end_matches('_').to_string();
    let base = if score_sheet::formula::RESERVED.contains(&k.as_str()) {
        format!("{k}_1")
    } else {
        k
    };
    let mut out = base.clone();
    let mut n = 2;
    while taken.contains(&out) {
        out = format!("{base}_{n}");
        n += 1;
    }
    out
}

#[derive(Clone, Copy)]
struct PartDraft {
    uid: u32,
    key: RwSignal<String>,
    labels: RwSignal<Labels>,
}

#[derive(Clone, Copy)]
struct FieldDraft {
    uid: u32,
    key: RwSignal<String>,
    labels: RwSignal<Labels>,
    help: RwSignal<Labels>,
    kind: RwSignal<String>,
    scope: RwSignal<String>,
    points: RwSignal<String>,
    formula: RwSignal<String>,
    row: RwSignal<String>,
    column: RwSignal<String>,
    module: RwSignal<String>,
    minus: RwSignal<bool>,
    stat: RwSignal<String>,
    counts: RwSignal<bool>,
}

const fn kind_word(k: FieldType) -> &'static str {
    match k {
        FieldType::Number => "number",
        FieldType::Count => "count",
        FieldType::Check => "check",
        FieldType::Info => "info",
        FieldType::Formula => "formula",
        FieldType::Lookup => "lookup",
        FieldType::Choice => "choice",
    }
}

fn kind_of(w: &str) -> FieldType {
    match w {
        "count" => FieldType::Count,
        "check" => FieldType::Check,
        "info" => FieldType::Info,
        "formula" => FieldType::Formula,
        _ => FieldType::Number,
    }
}

const fn stat_word(s: Stat) -> &'static str {
    match s {
        Stat::None => "none",
        Stat::Max => "max",
        Stat::Min => "min",
        Stat::Sum => "sum",
        Stat::Average => "average",
    }
}

fn stat_of(w: &str) -> Stat {
    match w {
        "max" => Stat::Max,
        "min" => Stat::Min,
        "sum" => Stat::Sum,
        "average" => Stat::Average,
        _ => Stat::None,
    }
}

fn opt(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// The builder's state: the settings and a draft per row, column, module and field.
#[derive(Clone, Copy)]
struct Builder {
    name: RwSignal<Labels>,
    default_language: RwSignal<String>,
    /// The language whose labels are edited now.
    lang: RwSignal<String>,
    layout: RwSignal<String>,
    winner: RwSignal<String>,
    coop: RwSignal<bool>,
    won_at: RwSignal<String>,
    rows: RwSignal<Vec<PartDraft>>,
    columns: RwSignal<Vec<PartDraft>>,
    modules: RwSignal<Vec<PartDraft>>,
    fields: RwSignal<Vec<FieldDraft>>,
    next: StoredValue<u32>,
    /// `game` or `campaign` (part 2): a campaign sheet has blocks instead of fields.
    kind: RwSignal<String>,
    campaign: crate::campaign_builder::CampaignDraft,
}

impl Builder {
    fn new(lang: &str) -> Self {
        let edit = RwSignal::new(lang.to_string());
        Self {
            kind: RwSignal::new("game".into()),
            campaign: crate::campaign_builder::CampaignDraft::new(edit),
            name: RwSignal::new(Labels::new()),
            default_language: RwSignal::new(lang.to_string()),
            lang: edit,
            layout: RwSignal::new("list".into()),
            winner: RwSignal::new("highest".into()),
            coop: RwSignal::new(false),
            won_at: RwSignal::new(String::new()),
            rows: RwSignal::new(Vec::new()),
            columns: RwSignal::new(Vec::new()),
            modules: RwSignal::new(Vec::new()),
            fields: RwSignal::new(Vec::new()),
            next: StoredValue::new(1),
        }
    }

    fn uid(&self) -> u32 {
        let n = self.next.get_value();
        self.next.set_value(n + 1);
        n
    }

    fn taken(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for list in [self.rows, self.columns, self.modules] {
            list.with_untracked(|l| out.extend(l.iter().map(|p| p.key.get_untracked())));
        }
        self.fields
            .with_untracked(|l| out.extend(l.iter().map(|f| f.key.get_untracked())));
        out
    }

    fn part(&self, p: &Part) -> PartDraft {
        PartDraft {
            uid: self.uid(),
            key: RwSignal::new(p.key.clone()),
            labels: RwSignal::new(p.label.clone()),
        }
    }

    fn field(&self, f: &Field) -> FieldDraft {
        FieldDraft {
            uid: self.uid(),
            key: RwSignal::new(f.key.clone()),
            labels: RwSignal::new(f.label.clone()),
            help: RwSignal::new(f.help.clone().unwrap_or_default()),
            kind: RwSignal::new(kind_word(f.kind).into()),
            scope: RwSignal::new(
                if f.scope == Scope::Table {
                    "table"
                } else {
                    "player"
                }
                .into(),
            ),
            points: RwSignal::new(f.points.map(|p| p.to_string()).unwrap_or_default()),
            formula: RwSignal::new(f.formula.clone().unwrap_or_default()),
            row: RwSignal::new(f.row.clone().unwrap_or_default()),
            column: RwSignal::new(f.column.clone().unwrap_or_default()),
            module: RwSignal::new(f.module.clone().unwrap_or_default()),
            minus: RwSignal::new(f.minus),
            stat: RwSignal::new(stat_word(f.stat).into()),
            counts: RwSignal::new(f.counts),
        }
    }

    fn load(&self, d: &SheetDef) {
        self.name.set(d.name.clone());
        self.default_language.set(d.default_language.clone());
        self.lang.set(d.default_language.clone());
        self.kind.set(
            if d.kind == SheetKind::Campaign {
                "campaign"
            } else {
                "game"
            }
            .into(),
        );
        if let Some(b) = &d.campaign {
            self.campaign.load(b, &d.default_language);
        }
        self.layout.set(
            if d.layout == Layout::Grid {
                "grid"
            } else {
                "list"
            }
            .into(),
        );
        self.winner.set(
            match d.result.winner {
                Winner::Highest => "highest",
                Winner::Lowest => "lowest",
                Winner::None => "none",
            }
            .into(),
        );
        self.coop.set(d.result.coop);
        self.won_at.set(
            d.result
                .coop_won_at
                .map(|n| n.to_string())
                .unwrap_or_default(),
        );
        self.rows.set(d.rows.iter().map(|p| self.part(p)).collect());
        self.columns
            .set(d.columns.iter().map(|p| self.part(p)).collect());
        self.modules
            .set(d.modules.iter().map(|p| self.part(p)).collect());
        self.fields
            .set(d.fields.iter().map(|f| self.field(f)).collect());
    }

    fn parts(list: RwSignal<Vec<PartDraft>>) -> Vec<Part> {
        list.get()
            .iter()
            .map(|p| Part {
                key: p.key.get(),
                label: p.labels.get(),
            })
            .collect()
    }

    /// The definition as drafted (checked by [`SheetDef::validate`] where it is shown).
    fn def(&self) -> SheetDef {
        if self.kind.get() == "campaign" {
            return SheetDef {
                kind: SheetKind::Campaign,
                default_language: self.default_language.get(),
                name: self.name.get(),
                layout: Layout::List,
                shape: score_sheet::def::Shape::Categories,
                result: ResultRule::default(),
                tie_breakers: Vec::new(),
                rows: Vec::new(),
                columns: Vec::new(),
                modules: Vec::new(),
                fields: Vec::new(),
                campaign: Some(self.campaign.blocks()),
            };
        }
        let grid = self.layout.get() == "grid";
        SheetDef {
            kind: SheetKind::Game,
            campaign: None,
            default_language: self.default_language.get(),
            name: self.name.get(),
            layout: if grid { Layout::Grid } else { Layout::List },
            shape: score_sheet::def::Shape::Categories,
            result: ResultRule {
                winner: match self.winner.get().as_str() {
                    "lowest" => Winner::Lowest,
                    "none" => Winner::None,
                    _ => Winner::Highest,
                },
                coop: self.coop.get(),
                coop_won_at: if self.coop.get() {
                    Num::parse(&self.won_at.get())
                } else {
                    None
                },
            },
            tie_breakers: Vec::new(),
            rows: Self::parts(self.rows),
            columns: if grid {
                Self::parts(self.columns)
            } else {
                Vec::new()
            },
            modules: Self::parts(self.modules),
            fields: self
                .fields
                .get()
                .iter()
                .map(|f| {
                    let kind = kind_of(&f.kind.get());
                    let help = f.help.get();
                    Field {
                        key: f.key.get(),
                        label: f.labels.get(),
                        help: (!help.is_empty()).then_some(help),
                        kind,
                        scope: if f.scope.get() == "table" {
                            Scope::Table
                        } else {
                            Scope::Player
                        },
                        points: matches!(kind, FieldType::Count | FieldType::Check)
                            .then(|| Num::parse(&f.points.get()))
                            .flatten(),
                        formula: (kind == FieldType::Formula).then(|| f.formula.get()),
                        row: opt(&f.row.get()),
                        column: if grid { opt(&f.column.get()) } else { None },
                        module: opt(&f.module.get()),
                        minus: f.minus.get(),
                        stat: stat_of(&f.stat.get()),
                        counts: kind != FieldType::Formula || f.counts.get(),
                    }
                })
                .collect(),
        }
    }

    fn add_field(&self) {
        let taken = self.taken();
        let key = key_from("field", &taken);
        let f = Field {
            key,
            label: Labels::new(),
            help: None,
            kind: FieldType::Number,
            scope: if self.coop.get_untracked() {
                Scope::Table
            } else {
                Scope::Player
            },
            points: None,
            formula: None,
            row: None,
            column: None,
            module: None,
            minus: false,
            stat: Stat::None,
            counts: true,
        };
        let d = self.field(&f);
        self.fields.update(|l| l.push(d));
    }

    fn add_part(&self, list: RwSignal<Vec<PartDraft>>, base: &str) {
        let key = key_from(base, &self.taken());
        let d = self.part(&Part {
            key,
            label: Labels::new(),
        });
        list.update(|l| l.push(d));
    }
}

/// A label input for the language being edited; typing in the default language of a new
/// part also gives it a key from the text.
#[component]
fn LabelInput(
    #[prop(into)] id: String,
    #[prop(into)] label: String,
    labels: RwSignal<Labels>,
    lang: RwSignal<String>,
    #[prop(optional)] key: Option<(RwSignal<String>, Builder)>,
) -> impl IntoView {
    view! {
        <div class="grid gap-1">
            <Label r#for=id.clone()>{label}</Label>
            <input id=id type="text" autocomplete="off" class=ui::cn(&[FIELD_CLASS, "h-9"])
                prop:value=move || labels.with(|l| l.get(&lang.get()).cloned().unwrap_or_default())
                on:input=move |ev| {
                    let v = event_target_value(&ev);
                    let l = lang.get_untracked();
                    let before = labels.with_untracked(|x| x.get(&l).cloned().unwrap_or_default());
                    labels.update(|x| {
                        if v.trim().is_empty() { x.remove(&l); } else { x.insert(l.clone(), v.clone()); }
                    });
                    if let Some((k, b)) = key
                        && l == b.default_language.get_untracked()
                    {
                        let mut taken = b.taken();
                        let now = k.get_untracked();
                        taken.remove(&now);
                        let was = key_from(&before, &taken);
                        // a key still made from the label (or the first one given) follows the label
                        let made = now.is_empty() || now == was
                            || ["field", "row", "column", "module"].iter().any(|p| now.starts_with(p));
                        if made && !v.trim().is_empty() {
                            k.set(key_from(&v, &taken));
                        }
                    }
                }/>
        </div>
    }
}

fn options(pairs: &[(&str, &str)]) -> Vec<SelectOption> {
    let i = use_i18n();
    pairs
        .iter()
        .map(|(v, k)| SelectOption {
            value: (*v).to_string(),
            label: i.t(k),
        })
        .collect()
}

/// The kinds of sheet a new sheet may be.
const KINDS: [(&str, &str); 2] = [
    ("game", "sheet-kind-game"),
    ("campaign", "sheet-kind-campaign"),
];

/// The title and add button of the rows, columns and modules.
const ROWS: (&str, &str) = ("sheet-builder-rows", "sheet-builder-add-rows");
const COLUMNS: (&str, &str) = ("sheet-builder-columns", "sheet-builder-add-columns");
const MODULES: (&str, &str) = ("sheet-builder-modules", "sheet-builder-add-modules");

/// The rows, columns or modules: a label and key each, add and remove.
#[component]
fn PartList(
    b: Builder,
    list: RwSignal<Vec<PartDraft>>,
    what: &'static str,
    title: &'static str,
    add: &'static str,
) -> impl IntoView {
    let i18n = use_i18n();
    view! {
        <fieldset class="grid gap-2" data-testid=format!("sb-{what}")>
            <legend class="text-sm font-semibold">{i18n.t(title)}</legend>
            <For each=move || list.get() key=|p| p.uid let:p>
                {
                    let id = format!("sb-{what}-{}", p.uid);
                    let kid = format!("{id}-key");
                    view! {
                        <div class="flex flex-wrap items-end gap-2">
                            <LabelInput id=id label=use_i18n().t("sheet-builder-label") labels=p.labels lang=b.lang key=(p.key, b)/>
                            <div class="w-40"><FormField id=kid.clone() label=use_i18n().t("sheet-builder-key")>
                                <Input id=kid value=p.key autocomplete="off"/>
                            </FormField></div>
                            <Button r#type="button" variant=ButtonVariant::Ghost on:click=move |_| list.update(|l| l.retain(|x| x.uid != p.uid))>
                                {use_i18n().t("sheet-builder-remove")}
                            </Button>
                        </div>
                    }
                }
            </For>
            <div>
                <Button r#type="button" variant=ButtonVariant::Outline attr:data-testid=format!("sb-add-{what}")
                    on:click=move |_| b.add_part(list, what.trim_end_matches('s'))>
                    {i18n.t(add)}
                </Button>
            </div>
        </fieldset>
    }
}

/// The choices of a field's row, column or module select.
fn part_options(
    list: RwSignal<Vec<PartDraft>>,
    lang: RwSignal<String>,
) -> Signal<Vec<SelectOption>> {
    Signal::derive(move || {
        let mut v = vec![SelectOption {
            value: String::new(),
            label: "-".into(),
        }];
        let l = lang.get();
        v.extend(list.get().iter().map(|p| {
            let key = p.key.get();
            let label = p
                .labels
                .with(|x| x.get(&l).or_else(|| x.values().next()).cloned());
            SelectOption {
                value: key.clone(),
                label: label.map_or(key.clone(), |t| format!("{t} ({key})")),
            }
        }));
        v
    })
}

#[component]
fn FieldCard(b: Builder, f: FieldDraft) -> impl IntoView {
    let id = format!("sb-field-{}", f.uid);
    let ids = |s: &str| format!("{id}-{s}");
    let kinds = options(&[
        ("number", "sheet-type-number"),
        ("count", "sheet-type-count"),
        ("check", "sheet-type-check"),
        ("info", "sheet-type-info"),
        ("formula", "sheet-type-formula"),
    ]);
    let scopes = options(&[
        ("player", "sheet-scope-player"),
        ("table", "sheet-scope-table"),
    ]);
    let stats = options(&[
        ("none", "sheet-stat-none"),
        ("max", "sheet-stat-max"),
        ("min", "sheet-stat-min"),
        ("sum", "sheet-stat-sum"),
        ("average", "sheet-stat-average"),
    ]);
    let has_points = move || matches!(f.kind.get().as_str(), "count" | "check");
    let is_formula = move || f.kind.get() == "formula";
    let grid = move || b.layout.get() == "grid";
    let up = move |_| {
        b.fields.update(|l| {
            if let Some(i) = l.iter().position(|x| x.uid == f.uid)
                && i > 0
            {
                l.swap(i, i - 1);
            }
        });
    };
    let remove = move |_| b.fields.update(|l| l.retain(|x| x.uid != f.uid));
    let (kid, tid, sid, pid, fid, rid, cid, mid, stid, hid, mnid, ctid) = (
        ids("key"),
        ids("type"),
        ids("scope"),
        ids("points"),
        ids("formula"),
        ids("row"),
        ids("column"),
        ids("module"),
        ids("stat"),
        ids("help"),
        ids("minus"),
        ids("counts"),
    );
    view! {
        <li class="grid gap-3 rounded-xl border border-border p-3" data-testid="sb-field">
            <div class="flex flex-wrap items-end gap-3">
                <LabelInput id=id.clone() label=t("sheet-builder-label") labels=f.labels lang=b.lang key=(f.key, b)/>
                <div class="w-40"><FormField id=kid.clone() label=t("sheet-builder-key") description=t("sheet-builder-key-hint")>
                    <Input id=kid value=f.key autocomplete="off"/>
                </FormField></div>
                <div class="w-44"><FormField id=tid.clone() label=t("sheet-builder-type")>
                    <Select id=tid value=f.kind options=kinds/>
                </FormField></div>
                <div class="w-40"><FormField id=sid.clone() label=t("sheet-builder-scope")>
                    <Select id=sid value=f.scope options=scopes/>
                </FormField></div>
            </div>
            <div class="flex flex-wrap items-end gap-3">
                <Show when=has_points>
                    {
                        let (pid, pid2) = (pid.clone(), pid.clone());
                        view! {
                            <div class="w-32"><FormField id=pid2 label=use_i18n().t("sheet-builder-points")>
                                <Input id=pid value=f.points inputmode="decimal" autocomplete="off"/>
                            </FormField></div>
                        }
                    }
                </Show>
                <Show when=is_formula>
                    {
                        let (fid, fid2, ctid, ctid2) = (fid.clone(), fid.clone(), ctid.clone(), ctid.clone());
                        view! {
                    <div class="min-w-64 flex-1"><FormField id=fid.clone() label=use_i18n().t("sheet-builder-formula") description=use_i18n().t("sheet-builder-formula-hint")>
                        <Input id=fid2 value=f.formula autocomplete="off" class="font-mono"/>
                    </FormField></div>
                    <div class="flex items-center gap-2">
                        <Checkbox id=ctid.clone() checked=f.counts/>
                        <Label r#for=ctid2>{use_i18n().t("sheet-builder-counts")}</Label>
                    </div>
                        }
                    }
                </Show>
                <div class="w-44"><FormField id=rid.clone() label=t("sheet-builder-row")>
                    <Select id=rid value=f.row options=part_options(b.rows, b.lang)/>
                </FormField></div>
                <Show when=grid>
                    {
                        let (cid, cid2) = (cid.clone(), cid.clone());
                        view! {
                            <div class="w-44"><FormField id=cid2 label=use_i18n().t("sheet-builder-column")>
                                <Select id=cid value=f.column options=part_options(b.columns, b.lang)/>
                            </FormField></div>
                        }
                    }
                </Show>
                <div class="w-44"><FormField id=mid.clone() label=t("sheet-builder-module")>
                    <Select id=mid value=f.module options=part_options(b.modules, b.lang)/>
                </FormField></div>
                <div class="w-40"><FormField id=stid.clone() label=t("sheet-builder-stat")>
                    <Select id=stid value=f.stat options=stats/>
                </FormField></div>
                <div class="flex items-center gap-2">
                    <Checkbox id=mnid.clone() checked=f.minus/>
                    <Label r#for=mnid>{t("sheet-builder-minus")}</Label>
                </div>
            </div>
            <LabelInput id=hid label=t("sheet-builder-help") labels=f.help lang=b.lang/>
            <div class="flex gap-2">
                <Button r#type="button" variant=ButtonVariant::Ghost on:click=up>{t("sheet-builder-up")}</Button>
                <Button r#type="button" variant=ButtonVariant::Ghost on:click=remove>{t("sheet-builder-remove")}</Button>
            </div>
        </li>
    }
}

/// The builder for a new sheet of `item` (`sheet`: none) or a sheet the reader may change.
#[component]
fn BuilderForm(item: String, sheet: Option<SheetDto>) -> impl IntoView {
    let i18n = use_i18n();
    let b = Builder::new(i18n.locale());
    if let Some(d) = sheet
        .as_ref()
        .and_then(|s| serde_json::from_value::<SheetDef>(s.definition.clone()).ok())
    {
        b.load(&d);
    }
    let sheet_id = RwSignal::new(sheet.as_ref().map(|s| s.summary.id.clone()));
    let cc0 = RwSignal::new(false);
    let note = RwSignal::new(String::new());
    let outcome = RwSignal::new(None::<Result<String, String>>);
    let def = Memo::new(move |_| b.def());
    let lang = i18n.locale().to_string();
    let i2 = i18n.clone();
    let problem = Memo::new(move |_| {
        let d = def.get();
        d.validate()
            .err()
            .map(|e| def_error_text(&i2, &d, &e, &lang))
    });
    let entry = EntryState::new();
    let (p1, p2) = (
        i18n.t("sheet-builder-player-1"),
        i18n.t("sheet-builder-player-2"),
    );
    entry
        .players
        .set(vec![("p1".into(), p1), ("p2".into(), p2)]);
    Effect::new(move |_| {
        let d = def.get();
        let ok = d.validate().is_ok();
        entry.def.set(ok.then_some(d));
    });
    let json = RwSignal::new(String::new());
    let i3 = i18n.clone();
    let apply_json = move |_| match serde_json::from_str::<SheetDef>(&json.get_untracked()) {
        Ok(d) => {
            b.load(&d);
            outcome.set(None);
        }
        Err(e) => outcome.set(Some(Err(
            i3.t_args("sheet-builder-json-bad", &[("error", e.to_string().into())])
        ))),
    };
    let show_json = move |_| {
        json.set(serde_json::to_string_pretty(&def.get_untracked()).unwrap_or_default());
    };
    let i4 = i18n.clone();
    let save = Action::new(move |(): &()| {
        let id = sheet_id.get_untracked();
        let body = SaveSheetDto {
            item_id: Some(item.clone()),
            definition: serde_json::to_value(def.get_untracked()).unwrap_or_default(),
            note: opt(&note.get_untracked()),
            cc0: cc0.get_untracked(),
        };
        let i = i4.clone();
        async move {
            match api::save_sheet(id, body).await {
                Ok(s) => {
                    let _ = sheet_id.try_set(Some(s.summary.id.clone()));
                    let _ = outcome.try_set(Some(Ok(
                        i.t_args("sheet-builder-saved", &[("version", s.version.into())])
                    )));
                }
                Err(e) => {
                    let _ = outcome.try_set(Some(Err(crate::pages::error_text(&e))));
                }
            }
        }
    });
    let creating = move || sheet_id.with(Option::is_none);
    let can_save =
        move || problem.get().is_none() && (!creating() || cc0.get()) && !save.pending().get();
    let langs: Vec<SelectOption> = LANGUAGES
        .iter()
        .map(|l| SelectOption {
            value: (*l).to_string(),
            label: (*l).to_string(),
        })
        .collect();
    let layouts = options(&[("list", "sheet-layout-list"), ("grid", "sheet-layout-grid")]);
    let winners = options(&[
        ("highest", "sheet-winner-highest"),
        ("lowest", "sheet-winner-lowest"),
        ("none", "sheet-winner-none"),
    ]);
    let grid = move || b.layout.get() == "grid";
    let langs2 = langs.clone();
    view! {
        <form class="grid max-w-5xl gap-6" novalidate data-testid="sheet-builder"
            on:submit=move |ev| { ev.prevent_default(); if can_save() { save.dispatch(()); } }>
            <section class="grid gap-3">
                <div class="flex flex-wrap items-end gap-3">
                    <LabelInput id="sb-name" label=t("sheet-builder-name") labels=b.name lang=b.lang/>
                    <div class="w-32"><FormField id="sb-default-language" label=t("sheet-builder-default-language")>
                        <Select id="sb-default-language" value=b.default_language options=langs/>
                    </FormField></div>
                    <div class="w-32"><FormField id="sb-lang" label=t("sheet-builder-edit-language") description=t("sheet-builder-edit-language-hint")>
                        <Select id="sb-lang" value=b.lang options=langs2/>
                    </FormField></div>
                    <Show when=creating>
                        {
                            let kinds = options(&KINDS);
                            view! {
                                <div class="w-44"><FormField id="sb-kind" label=t("sheet-builder-kind")>
                                    <Select id="sb-kind" value=b.kind options=kinds/>
                                </FormField></div>
                            }
                        }
                    </Show>
                </div>
                <div class="flex flex-wrap items-end gap-3">
                    <div class="w-40"><FormField id="sb-layout" label=t("sheet-builder-layout")>
                        <Select id="sb-layout" value=b.layout options=layouts/>
                    </FormField></div>
                    <div class="flex items-center gap-2">
                        <Switch id="sb-coop" checked=b.coop/>
                        <Label r#for="sb-coop">{t("sheet-builder-coop")}</Label>
                    </div>
                    <Show when=move || !b.coop.get()>
                        {
                            let winners = winners.clone();
                            view! {
                                <div class="w-48"><FormField id="sb-winner" label=use_i18n().t("sheet-builder-winner")>
                                    <Select id="sb-winner" value=b.winner options=winners/>
                                </FormField></div>
                            }
                        }
                    </Show>
                    <Show when=move || b.coop.get()>
                        <div class="w-48"><FormField id="sb-won-at" label=use_i18n().t("sheet-builder-won-at")>
                            <Input id="sb-won-at" value=b.won_at inputmode="decimal" autocomplete="off"/>
                        </FormField></div>
                    </Show>
                </div>
            </section>
            <Show when=move || b.kind.get() != "campaign" fallback=move || view! { <crate::campaign_builder::CampaignEditor d=b.campaign/> }>
            <div class="grid gap-4 md:grid-cols-3">
                <PartList b=b list=b.rows what="rows" title=ROWS.0 add=ROWS.1/>
                <Show when=grid><PartList b=b list=b.columns what="columns" title=COLUMNS.0 add=COLUMNS.1/></Show>
                <PartList b=b list=b.modules what="modules" title=MODULES.0 add=MODULES.1/>
            </div>
            <section class="grid gap-3">
                <h3 class="text-base font-semibold">{t("sheet-builder-fields")}</h3>
                <ul class="grid gap-3">
                    <For each=move || b.fields.get() key=|f| f.uid let:f>
                        <FieldCard b=b f=f/>
                    </For>
                </ul>
                <div>
                    <Button r#type="button" variant=ButtonVariant::Outline attr:data-testid="sb-add-field" on:click=move |_| b.add_field()>
                        {t("sheet-builder-add-field")}
                    </Button>
                </div>
            </section>
            </Show>
            <details class="grid gap-2" data-testid="sb-json-box">
                <summary class="cursor-pointer text-sm font-medium" on:click=show_json>{t("sheet-builder-json")}</summary>
                <textarea id="sb-json" aria-label=t("sheet-builder-json") rows="12" class=ui::cn(&[FIELD_CLASS, "min-h-40 font-mono text-xs"]) data-testid="sb-json"
                    prop:value=move || json.get() on:input=move |ev| json.set(event_target_value(&ev))></textarea>
                <div><Button r#type="button" variant=ButtonVariant::Outline attr:data-testid="sb-json-apply" on:click=apply_json>{t("sheet-builder-json-apply")}</Button></div>
            </details>
            <section class="grid gap-3" data-testid="sb-preview">
                <h3 class="text-base font-semibold">{t("sheet-builder-preview")}</h3>
                {move || problem.get().map(|p| view! { <p class="text-sm text-destructive" role="status" data-testid="sb-problem">{p}</p> })}
                <SheetEntry state=entry/>
            </section>
            <section class="grid gap-3">
                <Show when=move || !creating()>
                    <div class="max-w-lg"><FormField id="sb-note" label=use_i18n().t("sheet-builder-note")>
                        <Input id="sb-note" value=note autocomplete="off"/>
                    </FormField></div>
                </Show>
                <Show when=creating>
                    <div class="flex items-start gap-2">
                        <Checkbox id="sb-cc0" checked=cc0/>
                        <Label r#for="sb-cc0">{use_i18n().t("sheet-builder-cc0")}</Label>
                    </div>
                </Show>
                <Outcome message=outcome/>
                <div class="flex flex-wrap gap-2">
                    <Button r#type="submit" disabled=Signal::derive(move || !can_save()) attr:data-testid="sb-save">{t("sheet-builder-save")}</Button>
                    {move || sheet_id.get().map(|id| view! {
                        <ButtonLink href=format!("/sheets/{id}") variant=ButtonVariant::Outline>{use_i18n().t("sheet-builder-open")}</ButtonLink>
                    })}
                </div>
            </section>
        </form>
    }
}

/// `/sheets/new?item=<game>`: a blank sheet, or a sheet file to import.
#[component]
pub fn NewSheet() -> impl IntoView {
    let query = use_query_map();
    let item = query.with_untracked(|q| q.get("item").unwrap_or_default());
    let message = RwSignal::new(None::<Result<String, String>>);
    let input = NodeRef::<leptos::html::Input>::new();
    let item2 = item.clone();
    let send = Action::new(move |text: &String| {
        let text = text.clone();
        let item = item2.clone();
        async move {
            let Ok(file) = serde_json::from_str::<serde_json::Value>(&text) else {
                let _ = message.try_set(Some(Err(t("sheet-import-not-json"))));
                return;
            };
            let body = ImportSheetDto {
                item_id: (!item.is_empty()).then_some(item),
                file,
            };
            match api::import_sheet(body).await {
                Ok(s) => crate::pages::go(&format!("/sheets/{}", s.summary.id)),
                Err(e) => {
                    let _ = message.try_set(Some(Err(crate::pages::error_text(&e))));
                }
            }
        }
    });
    let on_change = move |_| crate::list_order::read_file(input, send);
    view! {
        <PageTitle text=t("sheet-new-title")/>
        <Lead text=t("sheet-new-lead")/>
        <div class="grid gap-6">
            <div class="grid gap-2">
                <div>
                    <input node_ref=input id="sheet-import" type="file" accept="application/json,.json" class="peer sr-only"
                        data-testid="sheet-import" on:change=on_change/>
                    <label for="sheet-import" class=crate::imports::PICK_LABEL>{t("sheet-import")}</label>
                </div>
                <Outcome message=message/>
            </div>
            <BuilderForm item=item sheet=None/>
        </div>
    }
}

/// `/sheets/<id>`: the sheet, changed by its maker and admins; others may make their own
/// version.
#[component]
pub fn SheetPage() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.with(|p| p.get("id").unwrap_or_default());
    let data = Resource::new(id, |id| api::score_sheet(id, None));
    view! {
        {loaded(data, move |s: SheetDto| view! { <SheetBody s=s/> })}
    }
}

#[component]
fn SheetBody(s: SheetDto) -> impl IntoView {
    let i18n = use_i18n();
    let lang = i18n.locale().to_string();
    let def = serde_json::from_value::<SheetDef>(s.definition.clone()).ok();
    let name = def
        .as_ref()
        .map(|d| d.name_in(&lang).to_string())
        .unwrap_or_default();
    let maker = s
        .summary
        .maker
        .clone()
        .unwrap_or_else(|| i18n.t("sheet-maker-gone"));
    let about = i18n.t_args(
        "sheet-about",
        &[
            ("maker", maker.into()),
            ("version", s.version.into()),
            ("versions", s.versions.len().to_string().into()),
        ],
    );
    let id = s.summary.id.clone();
    let item = s.summary.item_id.clone();
    let outcome = RwSignal::new(None::<Result<String, String>>);
    let cc0 = RwSignal::new(false);
    let (id2, id3) = (id.clone(), id.clone());
    let copy = Action::new(move |(): &()| {
        let id = id2.clone();
        async move {
            match api::copy_sheet(id, true).await {
                Ok(c) => crate::pages::go(&format!("/sheets/{}", c.summary.id)),
                Err(e) => {
                    let _ = outcome.try_set(Some(Err(crate::pages::error_text(&e))));
                }
            }
        }
    });
    let removed = RwSignal::new(s.summary.removed);
    let remove = Action::new(move |on: &bool| {
        let (id, on) = (id3.clone(), *on);
        async move {
            match api::remove_sheet(id, on).await {
                Ok(x) => {
                    let _ = removed.try_set(x.summary.removed);
                }
                Err(e) => {
                    let _ = outcome.try_set(Some(Err(crate::pages::error_text(&e))));
                }
            }
        }
    });
    let can_change = s.summary.can_change;
    let preview = EntryState::new();
    preview.players.set(vec![
        ("p1".into(), i18n.t("sheet-builder-player-1")),
        ("p2".into(), i18n.t("sheet-builder-player-2")),
    ]);
    preview.def.set(def);
    view! {
        <PageTitle text=name/>
        <p class="text-sm text-muted-foreground" data-testid="sheet-about">{about}</p>
        <div class="my-4 flex flex-wrap gap-2">
            <ButtonLink href=format!("/items/{item}") variant=ButtonVariant::Outline>{t("sheet-back-to-game")}</ButtonLink>
            {can_change.then(|| view! {
                <ButtonLink href=format!("/api/v1/score-sheets/{id}/file") variant=ButtonVariant::Outline attr:download="" attr:data-testid="sheet-download">
                    {use_i18n().t("sheet-download")}
                </ButtonLink>
                <Button r#type="button" variant=ButtonVariant::Ghost attr:data-testid="sheet-remove"
                    on:click=move |_| { remove.dispatch(!removed.get_untracked()); }>
                    {move || use_i18n().t(if removed.get() { "sheet-restore" } else { "sheet-remove" })}
                </Button>
            })}
        </div>
        <Outcome message=outcome/>
        {if can_change {
            view! { <BuilderForm item=item sheet=Some(s)/> }.into_any()
        } else {
            view! {
                <div class="grid max-w-5xl gap-4">
                    <SheetEntry state=preview/>
                    <div class="flex items-start gap-2">
                        <Checkbox id="sheet-copy-cc0" checked=cc0/>
                        <Label r#for="sheet-copy-cc0">{use_i18n().t("sheet-builder-cc0")}</Label>
                    </div>
                    <div>
                        <Button r#type="button" disabled=Signal::derive(move || !cc0.get()) attr:data-testid="sheet-copy"
                            on:click=move |_| { copy.dispatch(()); }>
                            {use_i18n().t("sheet-copy")}
                        </Button>
                    </div>
                </div>
            }.into_any()
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_come_from_labels_and_stay_unique() {
        let none = BTreeSet::new();
        assert_eq!(key_from("Longest line", &none), "longest_line");
        assert_eq!(key_from("Laengster Fluss!", &none), "laengster_fluss");
        assert_eq!(key_from("Gr\u{f6}sse", &none), "grosse");
        assert_eq!(key_from("7 or more", &none), "f_7_or_more");
        assert_eq!(key_from("Max", &none), "max_1", "a word of the formulas");
        assert_eq!(key_from("", &none), "f");
        let taken = BTreeSet::from(["gold".to_string(), "gold_2".to_string()]);
        assert_eq!(key_from("Gold", &taken), "gold_3");
        assert!(key_from(&"x".repeat(80), &none).len() <= 32);
    }
}
