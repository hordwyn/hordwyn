//! The campaign blocks in the builder (part 2 of #28, DEC-978, DEC-980): a ladder (rows of
//! thresholds with a label and steps, and a helper that adds evenly spaced rows), a track
//! (stations with what they unlock, paths of steps between them, the start) and a checklist
//! (groups of items). All generic: the labels and their meaning are the maker's.

use std::collections::BTreeSet;

use leptos::prelude::*;
use score_sheet::campaign::{
    CampaignBlocks, ChecklistGroup, ChecklistItem, Ladder, LadderRow, Path, Station, StepReward,
    Track, Unlock,
};
use score_sheet::{Labels, Num};
use ui::{Button, ButtonVariant, FormField, Input, Select, SelectOption};

use crate::i18n::t;
use crate::sheet_builder::key_from;
use crate::sheet_entry::FIELD_CLASS;

/// What a station unlocks, written as a comma list: `module:<key>`, `item:<key>`, anything
/// else a label in the language being edited.
#[must_use]
pub fn unlocks_from(text: &str, lang: &str) -> Vec<Unlock> {
    text.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(|x| {
            if let Some(k) = x.strip_prefix("module:") {
                Unlock::Module {
                    key: k.trim().to_string(),
                }
            } else if let Some(k) = x.strip_prefix("item:") {
                Unlock::Item {
                    key: k.trim().to_string(),
                }
            } else {
                Unlock::Label {
                    label: Labels::from([(lang.to_string(), x.to_string())]),
                }
            }
        })
        .collect()
}

/// The comma list of [`unlocks_from`] for the unlocks of a station.
#[must_use]
pub fn unlocks_text(u: &[Unlock], lang: &str, default: &str) -> String {
    u.iter()
        .map(|x| match x {
            Unlock::Module { key } => format!("module:{key}"),
            Unlock::Item { key } => format!("item:{key}"),
            Unlock::Label { label } => score_sheet::def::label(label, lang, default).to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The rewards on a path's steps written as "2: label; 4: label" (labels in the language
/// being edited); a part without a step number is left out.
#[must_use]
pub fn rewards_from(text: &str, lang: &str) -> Vec<StepReward> {
    text.split(';')
        .filter_map(|x| {
            let (at, label) = x.split_once(':')?;
            let at: u32 = at.trim().parse().ok()?;
            let label = label.trim();
            (!label.is_empty()).then(|| StepReward {
                at,
                label: Labels::from([(lang.to_string(), label.to_string())]),
            })
        })
        .collect()
}

/// The text of [`rewards_from`] for the rewards of a path.
#[must_use]
pub fn rewards_text(r: &[StepReward], lang: &str, default: &str) -> String {
    r.iter()
        .map(|x| {
            format!(
                "{}: {}",
                x.at,
                score_sheet::def::label(&x.label, lang, default)
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Rows from `from` to `to` every `every` points, the steps counting up from `steps`.
#[must_use]
pub fn even_rows(from: Num, to: Num, every: Num, steps: u32, lang: &str) -> Vec<LadderRow> {
    let mut out = Vec::new();
    if every <= Num::ZERO || to < from {
        return out;
    }
    let mut at = from;
    let mut s = steps;
    while at <= to && out.len() < score_sheet::campaign::MAX_BLOCK {
        out.push(LadderRow {
            at,
            label: Labels::from([(lang.to_string(), at.to_string())]),
            steps: s,
        });
        let Ok(next) = at.checked_add(every) else {
            break;
        };
        at = next;
        s += 1;
    }
    out
}

#[derive(Clone, Copy)]
struct RowDraft {
    uid: u32,
    at: RwSignal<String>,
    label: RwSignal<Labels>,
    steps: RwSignal<String>,
}

#[derive(Clone, Copy)]
struct StationDraft {
    uid: u32,
    key: RwSignal<String>,
    label: RwSignal<Labels>,
    unlocks: RwSignal<String>,
}

#[derive(Clone, Copy)]
struct PathDraft {
    uid: u32,
    from: RwSignal<String>,
    to: RwSignal<String>,
    steps: RwSignal<String>,
    /// "2: label; 4: label": the rewards on steps.
    rewards: RwSignal<String>,
}

#[derive(Clone, Copy)]
struct GroupDraft {
    uid: u32,
    key: RwSignal<String>,
    label: RwSignal<Labels>,
    /// One item per line; the keys come from the labels.
    items: RwSignal<String>,
}

/// The campaign blocks as drafts.
#[derive(Clone, Copy)]
pub struct CampaignDraft {
    lang: RwSignal<String>,
    rows: RwSignal<Vec<RowDraft>>,
    stations: RwSignal<Vec<StationDraft>>,
    paths: RwSignal<Vec<PathDraft>>,
    start: RwSignal<String>,
    groups: RwSignal<Vec<GroupDraft>>,
    next: StoredValue<u32>,
}

fn text_of(l: &Labels, lang: &str) -> String {
    l.get(lang)
        .or_else(|| l.values().next())
        .cloned()
        .unwrap_or_default()
}

impl CampaignDraft {
    #[must_use]
    pub fn new(lang: RwSignal<String>) -> Self {
        Self {
            lang,
            rows: RwSignal::new(Vec::new()),
            stations: RwSignal::new(Vec::new()),
            paths: RwSignal::new(Vec::new()),
            start: RwSignal::new(String::new()),
            groups: RwSignal::new(Vec::new()),
            next: StoredValue::new(1),
        }
    }

    fn uid(&self) -> u32 {
        let n = self.next.get_value();
        self.next.set_value(n + 1);
        n
    }

    fn row(&self, r: &LadderRow) -> RowDraft {
        RowDraft {
            uid: self.uid(),
            at: RwSignal::new(r.at.to_string()),
            label: RwSignal::new(r.label.clone()),
            steps: RwSignal::new(r.steps.to_string()),
        }
    }

    /// Load the blocks of a sheet.
    pub fn load(&self, b: &CampaignBlocks, default: &str) {
        let lang = self.lang.get_untracked();
        self.rows.set(
            b.ladder
                .iter()
                .flat_map(|l| l.rows.iter())
                .map(|r| self.row(r))
                .collect(),
        );
        let track = b.track.clone().unwrap_or_default();
        self.start.set(track.start.clone());
        self.stations.set(
            track
                .stations
                .iter()
                .map(|s| StationDraft {
                    uid: self.uid(),
                    key: RwSignal::new(s.key.clone()),
                    label: RwSignal::new(s.label.clone()),
                    unlocks: RwSignal::new(unlocks_text(&s.unlocks, &lang, default)),
                })
                .collect(),
        );
        self.paths.set(
            track
                .paths
                .iter()
                .map(|p| PathDraft {
                    uid: self.uid(),
                    from: RwSignal::new(p.from.clone()),
                    to: RwSignal::new(p.to.clone()),
                    steps: RwSignal::new(p.steps.to_string()),
                    rewards: RwSignal::new(rewards_text(&p.rewards, &lang, default)),
                })
                .collect(),
        );
        self.groups.set(
            b.checklist
                .iter()
                .map(|g| GroupDraft {
                    uid: self.uid(),
                    key: RwSignal::new(g.key.clone()),
                    label: RwSignal::new(g.label.clone()),
                    items: RwSignal::new(
                        g.items
                            .iter()
                            .map(|i| {
                                let line = format!("{}: {}", i.key, text_of(&i.label, &lang));
                                if i.unlocks.is_empty() {
                                    line
                                } else {
                                    format!(
                                        "{line} => {}",
                                        unlocks_text(&i.unlocks, &lang, default)
                                    )
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                })
                .collect(),
        );
    }

    /// The blocks as drafted.
    #[must_use]
    pub fn blocks(&self) -> CampaignBlocks {
        let lang = self.lang.get();
        let rows: Vec<LadderRow> = self
            .rows
            .get()
            .iter()
            .map(|r| LadderRow {
                at: Num::parse(&r.at.get()).unwrap_or_default(),
                label: r.label.get(),
                steps: r.steps.get().trim().parse().unwrap_or(0),
            })
            .collect();
        let stations: Vec<Station> = self
            .stations
            .get()
            .iter()
            .map(|s| Station {
                key: s.key.get(),
                label: s.label.get(),
                note: None,
                unlocks: unlocks_from(&s.unlocks.get(), &lang),
            })
            .collect();
        let paths: Vec<Path> = self
            .paths
            .get()
            .iter()
            .map(|p| Path {
                from: p.from.get(),
                to: p.to.get(),
                steps: p.steps.get().trim().parse().unwrap_or(0),
                rewards: rewards_from(&p.rewards.get(), &lang),
            })
            .collect();
        let mut taken = BTreeSet::new();
        let checklist = self
            .groups
            .get()
            .iter()
            .map(|g| ChecklistGroup {
                key: g.key.get(),
                label: g.label.get(),
                items: g
                    .items
                    .get()
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(|line| {
                        // "key: label => unlocks", or a label whose key is made from it
                        let (line, unlocks) = line
                            .split_once("=>")
                            .map_or((line, ""), |(a, b)| (a.trim(), b.trim()));
                        let (key, text) = match line.split_once(':') {
                            Some((k, v)) if score_sheet::def::valid_key(k.trim()) => {
                                (k.trim().to_string(), v.trim())
                            }
                            _ => (key_from(line, &taken), line),
                        };
                        taken.insert(key.clone());
                        ChecklistItem {
                            key,
                            label: Labels::from([(lang.clone(), text.to_string())]),
                            unlocks: unlocks_from(unlocks, &lang),
                        }
                    })
                    .collect(),
            })
            .collect();
        CampaignBlocks {
            ladder: (!rows.is_empty()).then_some(Ladder { rows }),
            track: (!stations.is_empty()).then(|| Track {
                start: self.start.get(),
                stations,
                paths,
            }),
            checklist,
        }
    }
}

fn station_options(d: CampaignDraft) -> Signal<Vec<SelectOption>> {
    Signal::derive(move || {
        let lang = d.lang.get();
        let mut v = vec![SelectOption {
            value: String::new(),
            label: "-".into(),
        }];
        v.extend(d.stations.get().iter().map(|s| {
            let key = s.key.get();
            SelectOption {
                label: format!("{} ({key})", s.label.with(|l| text_of(l, &lang))),
                value: key,
            }
        }));
        v
    })
}

/// A label input for the language being edited (as the sheet builder's).
#[component]
fn Labelled(
    #[prop(into)] id: String,
    #[prop(into)] label: String,
    labels: RwSignal<Labels>,
    lang: RwSignal<String>,
) -> impl IntoView {
    view! {
        <div class="grid gap-1">
            <ui::Label r#for=id.clone()>{label}</ui::Label>
            <input id=id type="text" autocomplete="off" class=ui::cn(&[FIELD_CLASS, "h-9"])
                prop:value=move || labels.with(|l| l.get(&lang.get()).cloned().unwrap_or_default())
                on:input=move |ev| {
                    let v = event_target_value(&ev);
                    let l = lang.get_untracked();
                    labels.update(|x| { if v.trim().is_empty() { x.remove(&l); } else { x.insert(l, v); } });
                }/>
        </div>
    }
}

/// The editor of the campaign blocks.
#[component]
#[allow(clippy::too_many_lines)] // three blocks of rows, one view
pub fn CampaignEditor(d: CampaignDraft) -> impl IntoView {
    let (from, to, every, first) = (
        RwSignal::new("100".to_string()),
        RwSignal::new("400".to_string()),
        RwSignal::new("10".to_string()),
        RwSignal::new("1".to_string()),
    );
    let add_even = move |_| {
        let lang = d.lang.get_untracked();
        let (Some(lo), Some(hi), Some(step)) = (
            Num::parse(&from.get_untracked()),
            Num::parse(&to.get_untracked()),
            Num::parse(&every.get_untracked()),
        ) else {
            return;
        };
        let first_steps = first.get_untracked().trim().parse().unwrap_or(1);
        let rows = even_rows(lo, hi, step, first_steps, &lang);
        let drafts: Vec<RowDraft> = rows.iter().map(|r| d.row(r)).collect();
        d.rows.update(|l| l.extend(drafts));
    };
    let add_row = move |_| {
        let r = d.row(&LadderRow {
            at: Num::ZERO,
            label: Labels::new(),
            steps: 1,
        });
        d.rows.update(|l| l.push(r));
    };
    let add_station = move |_| {
        let taken: BTreeSet<String> = d
            .stations
            .with_untracked(|s| s.iter().map(|x| x.key.get_untracked()).collect());
        let s = StationDraft {
            uid: d.uid(),
            key: RwSignal::new(key_from("station", &taken)),
            label: RwSignal::new(Labels::new()),
            unlocks: RwSignal::new(String::new()),
        };
        d.stations.update(|l| l.push(s));
        if d.start.with_untracked(String::is_empty) {
            d.start.set(s.key.get_untracked());
        }
    };
    let add_path = move |_| {
        let p = PathDraft {
            uid: d.uid(),
            from: RwSignal::new(String::new()),
            to: RwSignal::new(String::new()),
            steps: RwSignal::new("1".into()),
            rewards: RwSignal::new(String::new()),
        };
        d.paths.update(|l| l.push(p));
    };
    let add_group = move |_| {
        let g = GroupDraft {
            uid: d.uid(),
            key: RwSignal::new(format!("group_{}", d.next.get_value())),
            label: RwSignal::new(Labels::new()),
            items: RwSignal::new(String::new()),
        };
        d.groups.update(|l| l.push(g));
    };
    view! {
        <div class="grid gap-6" data-testid="campaign-editor">
            <section class="grid gap-2" data-testid="ce-ladder">
                <h3 class="text-base font-semibold">{t("campaign-ladder")}</h3>
                <p class="text-xs text-muted-foreground">{t("campaign-ladder-hint")}</p>
                <For each=move || d.rows.get() key=|r| r.uid let:r>
                    {
                        let id = format!("ce-row-{}", r.uid);
                        let (aid, sid) = (format!("{id}-at"), format!("{id}-steps"));
                        view! {
                            <div class="flex flex-wrap items-end gap-2" data-testid="ce-row">
                                <div class="w-28"><FormField id=aid.clone() label=t("campaign-ladder-at")><Input id=aid value=r.at inputmode="decimal" autocomplete="off"/></FormField></div>
                                <Labelled id=id label=t("sheet-builder-label") labels=r.label lang=d.lang/>
                                <div class="w-24"><FormField id=sid.clone() label=t("campaign-ladder-steps")><Input id=sid value=r.steps inputmode="numeric" autocomplete="off"/></FormField></div>
                                <Button r#type="button" variant=ButtonVariant::Ghost on:click=move |_| d.rows.update(|l| l.retain(|x| x.uid != r.uid))>{t("sheet-builder-remove")}</Button>
                            </div>
                        }
                    }
                </For>
                <div class="flex flex-wrap items-end gap-2">
                    <Button r#type="button" variant=ButtonVariant::Outline on:click=add_row attr:data-testid="ce-add-row">{t("campaign-add-row")}</Button>
                    <div class="w-24"><FormField id="ce-even-from" label=t("campaign-even-from")><Input id="ce-even-from" value=from inputmode="decimal" autocomplete="off"/></FormField></div>
                    <div class="w-24"><FormField id="ce-even-to" label=t("campaign-even-to")><Input id="ce-even-to" value=to inputmode="decimal" autocomplete="off"/></FormField></div>
                    <div class="w-24"><FormField id="ce-even-every" label=t("campaign-even-every")><Input id="ce-even-every" value=every inputmode="decimal" autocomplete="off"/></FormField></div>
                    <div class="w-24"><FormField id="ce-even-steps" label=t("campaign-even-steps")><Input id="ce-even-steps" value=first inputmode="numeric" autocomplete="off"/></FormField></div>
                    <Button r#type="button" variant=ButtonVariant::Outline on:click=add_even attr:data-testid="ce-add-even">{t("campaign-add-even")}</Button>
                </div>
            </section>
            <section class="grid gap-2" data-testid="ce-track">
                <h3 class="text-base font-semibold">{t("campaign-track")}</h3>
                <p class="text-xs text-muted-foreground">{t("campaign-unlocks-hint")}</p>
                <For each=move || d.stations.get() key=|s| s.uid let:s>
                    {
                        let id = format!("ce-station-{}", s.uid);
                        let (kid, uid) = (format!("{id}-key"), format!("{id}-unlocks"));
                        view! {
                            <div class="flex flex-wrap items-end gap-2" data-testid="ce-station">
                                <Labelled id=id label=t("campaign-station") labels=s.label lang=d.lang/>
                                <div class="w-36"><FormField id=kid.clone() label=t("sheet-builder-key")><Input id=kid value=s.key autocomplete="off"/></FormField></div>
                                <div class="min-w-64 flex-1"><FormField id=uid.clone() label=t("campaign-unlocks")><Input id=uid value=s.unlocks autocomplete="off"/></FormField></div>
                                <Button r#type="button" variant=ButtonVariant::Ghost on:click=move |_| d.stations.update(|l| l.retain(|x| x.uid != s.uid))>{t("sheet-builder-remove")}</Button>
                            </div>
                        }
                    }
                </For>
                <div class="flex flex-wrap items-end gap-2">
                    <Button r#type="button" variant=ButtonVariant::Outline on:click=add_station attr:data-testid="ce-add-station">{t("campaign-add-station")}</Button>
                    <div class="w-56"><FormField id="ce-start" label=t("campaign-start")><Select id="ce-start" value=d.start options=station_options(d)/></FormField></div>
                </div>
                <For each=move || d.paths.get() key=|p| p.uid let:p>
                    {
                        let id = format!("ce-path-{}", p.uid);
                        let (fid, tid, sid, rid) = (format!("{id}-from"), format!("{id}-to"), format!("{id}-steps"), format!("{id}-rewards"));
                        view! {
                            <div class="flex flex-wrap items-end gap-2" data-testid="ce-path">
                                <div class="w-56"><FormField id=fid.clone() label=t("campaign-path-from")><Select id=fid value=p.from options=station_options(d)/></FormField></div>
                                <div class="w-56"><FormField id=tid.clone() label=t("campaign-path-to")><Select id=tid value=p.to options=station_options(d)/></FormField></div>
                                <div class="w-24"><FormField id=sid.clone() label=t("campaign-ladder-steps")><Input id=sid value=p.steps inputmode="numeric" autocomplete="off"/></FormField></div>
                                <div class="min-w-56 flex-1"><FormField id=rid.clone() label=t("campaign-rewards")><Input id=rid value=p.rewards autocomplete="off"/></FormField></div>
                                <Button r#type="button" variant=ButtonVariant::Ghost on:click=move |_| d.paths.update(|l| l.retain(|x| x.uid != p.uid))>{t("sheet-builder-remove")}</Button>
                            </div>
                        }
                    }
                </For>
                <div><Button r#type="button" variant=ButtonVariant::Outline on:click=add_path attr:data-testid="ce-add-path">{t("campaign-add-path")}</Button></div>
            </section>
            <section class="grid gap-2" data-testid="ce-checklist">
                <h3 class="text-base font-semibold">{t("campaign-checklist")}</h3>
                <For each=move || d.groups.get() key=|g| g.uid let:g>
                    {
                        let id = format!("ce-group-{}", g.uid);
                        let iid = format!("{id}-items");
                        view! {
                            <div class="grid gap-2" data-testid="ce-group">
                                <Labelled id=id label=t("campaign-group") labels=g.label lang=d.lang/>
                                <ui::Label r#for=iid.clone()>{t("campaign-items")}</ui::Label>
                                <textarea id=iid rows="4" class=ui::cn(&[FIELD_CLASS, "min-h-20 py-2"])
                                    prop:value=move || g.items.get() on:input=move |ev| g.items.set(event_target_value(&ev))></textarea>
                                <div><Button r#type="button" variant=ButtonVariant::Ghost on:click=move |_| d.groups.update(|l| l.retain(|x| x.uid != g.uid))>{t("sheet-builder-remove")}</Button></div>
                            </div>
                        }
                    }
                </For>
                <div><Button r#type="button" variant=ButtonVariant::Outline on:click=add_group attr:data-testid="ce-add-group">{t("campaign-add-group")}</Button></div>
            </section>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlocks_read_as_a_comma_list() {
        let u = unlocks_from("module:extra_a, item:i1 , A new road", "en");
        assert_eq!(
            u,
            vec![
                Unlock::Module {
                    key: "extra_a".into()
                },
                Unlock::Item { key: "i1".into() },
                Unlock::Label {
                    label: Labels::from([("en".to_string(), "A new road".to_string())])
                },
            ]
        );
        assert_eq!(
            unlocks_text(&u, "en", "en"),
            "module:extra_a, item:i1, A new road"
        );
        assert_eq!(unlocks_from(" , ", "en"), Vec::new());
    }

    #[test]
    fn even_rows_count_their_steps_up() {
        let n = |s: &str| Num::parse(s).unwrap();
        let rows = even_rows(n("100"), n("400"), n("10"), 1, "en");
        assert_eq!(rows.len(), 31);
        assert_eq!((rows[4].at, rows[4].steps), (n("140"), 5));
        assert_eq!(rows[0].label["en"], "100");
        assert_eq!(even_rows(n("10"), n("5"), n("1"), 1, "en"), Vec::new());
        assert_eq!(even_rows(n("1"), n("5"), Num::ZERO, 1, "en"), Vec::new());
    }
}
