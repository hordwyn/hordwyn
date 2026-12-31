//! The campaign page (part 2 of #28, DEC-978, DEC-983, DEC-984): `/campaigns/<id>` shows the
//! ladder with the game numbers that landed on each row, the track (each path with its
//! steps; while a play has steps to place the group clicks the next reachable steps, with
//! undo), the stations reached, the rewards and achievements, the checklist (ticked by
//! stations or by hand) and the plays with their numbers. Everything is computed from the
//! plays by the server (`score-sheet` campaign blocks); undoing a play moves back by itself.
//! The words are built here as plain data and tested; the components lay them out.

use contracts::{CampaignChangeDto, CampaignDto};
use leptos::prelude::*;
use leptos_router::hooks::use_params_map;
use score_sheet::campaign::{CampaignBlocks, CampaignState, Dot};
use score_sheet::def::label;
use score_sheet::{Labels, SheetDef};
use ui::{
    Button, ButtonLink, ButtonVariant, Table, TableBody, TableCell, TableHead, TableHeader,
    TableRow,
};

use crate::api;
use crate::i18n::{t, use_i18n};
use crate::pages::PageTitle;
use crate::settings::{Outcome, loaded};

/// One ladder row as the page shows it: label (or threshold), steps, the game numbers that
/// landed on it, and whether the newest play did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LadderLine {
    pub label: String,
    pub steps: String,
    pub games: String,
    pub last: bool,
}

fn text(l: &Labels, lang: &str, default: &str) -> String {
    label(l, lang, default).to_string()
}

/// The ladder rows, highest threshold first.
#[must_use]
pub fn ladder_lines(
    blocks: &CampaignBlocks,
    st: &CampaignState,
    lang: &str,
    default: &str,
) -> Vec<LadderLine> {
    let Some(l) = &blocks.ladder else {
        return Vec::new();
    };
    let last = st.plays.last().and_then(|p| p.row);
    let mut rows: Vec<(usize, &score_sheet::campaign::LadderRow)> =
        l.rows.iter().enumerate().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1.at));
    rows.into_iter()
        .map(|(n, r)| {
            let name = text(&r.label, lang, default);
            LadderLine {
                label: if name.is_empty() {
                    r.at.to_string()
                } else {
                    name
                },
                steps: r.steps.to_string(),
                games: st
                    .ladder
                    .get(n)
                    .map(|g| g.iter().map(u32::to_string).collect::<Vec<_>>().join(", "))
                    .unwrap_or_default(),
                last: last == Some(n),
            }
        })
        .collect()
}

/// One path as the page shows it: its name and each step, placed or not, reachable now, and
/// the reward on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathLine {
    pub name: String,
    pub steps: Vec<(Dot, bool, bool, Option<String>)>,
}

/// The paths with their steps.
#[must_use]
pub fn path_lines(
    blocks: &CampaignBlocks,
    st: &CampaignState,
    lang: &str,
    default: &str,
) -> Vec<PathLine> {
    let Some(t) = &blocks.track else {
        return Vec::new();
    };
    let name = |k: &str| {
        t.stations
            .iter()
            .find(|s| s.key == k)
            .map_or_else(|| k.to_string(), |s| text(&s.label, lang, default))
    };
    t.paths
        .iter()
        .enumerate()
        .map(|(n, p)| PathLine {
            name: format!("{} - {}", name(&p.from), name(&p.to)),
            steps: (1..=p.steps)
                .map(|s| {
                    let d = Dot { path: n, step: s };
                    let reward = p
                        .rewards
                        .iter()
                        .find(|r| r.at == s)
                        .map(|r| text(&r.label, lang, default));
                    (d, st.placed.contains(&d), st.reachable.contains(&d), reward)
                })
                .collect(),
        })
        .collect()
}

#[component]
pub fn CampaignPage() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.with(|p| p.get("id").unwrap_or_default());
    let data = Resource::new(id, api::campaign);
    view! { {loaded(data, move |c: CampaignDto| view! { <CampaignBody c=c refetch=Callback::new(move |()| data.refetch())/> })} }
}

#[component]
#[allow(clippy::too_many_lines)] // one page of blocks
fn CampaignBody(c: CampaignDto, refetch: Callback<()>) -> impl IntoView {
    let i18n = use_i18n();
    let lang = i18n.locale().to_string();
    let def: Option<SheetDef> = serde_json::from_value(c.definition.clone()).ok();
    let default = def
        .as_ref()
        .map_or_else(|| "en".to_string(), |d| d.default_language.clone());
    let blocks = def.and_then(|d| d.campaign).unwrap_or_default();
    let st: CampaignState = serde_json::from_value(c.state.clone()).unwrap_or_default();
    let outcome = RwSignal::new(None::<Result<String, String>>);
    let id = c.id.clone();
    let change = Action::new(move |body: &CampaignChangeDto| {
        let (id, body) = (id.clone(), body.clone());
        async move {
            match api::change_campaign(id, body).await {
                Ok(_) => {
                    let _ = outcome.try_set(None);
                    true
                }
                Err(e) => {
                    let _ = outcome.try_set(Some(Err(crate::pages::error_text(&e))));
                    false
                }
            }
        }
    });
    // the page reads afresh once a change is saved (never a callback after an await, DEC-870)
    Effect::new(move |_| {
        if change.value().get() == Some(true) {
            refetch.run(());
        }
    });
    let about = i18n.t_args(
        "campaign-about",
        &[
            ("group", c.group_name.clone().into()),
            ("since", c.started_on.clone().into()),
            ("plays", c.plays.len().into()),
        ],
    );
    let ladder = ladder_lines(&blocks, &st, &lang, &default);
    let paths = path_lines(&blocks, &st, &lang, &default);
    let open = st.open_play().map(|p| {
        i18n.t_args(
            "campaign-open",
            &[("number", p.number.into()), ("open", p.open.into())],
        )
    });
    let can_place = open.is_some();
    let any_placed = !st.placed.is_empty();
    let station_name = {
        let blocks = blocks.clone();
        let (lang, default) = (lang.clone(), default.clone());
        move |k: &str| {
            blocks
                .track
                .as_ref()
                .and_then(|t| t.stations.iter().find(|s| s.key == k))
                .map_or_else(|| k.to_string(), |s| text(&s.label, &lang, &default))
        }
    };
    let reached: Vec<(String, u32)> = st
        .reached
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(k, n)| (station_name(k), *n))
        .collect();
    let gains: Vec<String> = st
        .rewards
        .iter()
        .chain(st.labels.iter())
        .map(|(n, l)| {
            i18n.t_args(
                "campaign-gain",
                &[
                    ("what", text(l, &lang, &default).into()),
                    ("play", n.to_string().into()),
                ],
            )
        })
        .collect();
    let checklist = blocks.checklist.clone();
    let ticked = st.ticked.clone();
    let by_hand: std::collections::BTreeSet<String> = c.ticked.iter().cloned().collect();
    let heads = [
        t("campaign-ladder-row"),
        t("campaign-ladder-steps"),
        t("campaign-ladder-games"),
    ];
    let cols = heads.clone();
    let plays = c.plays.clone();
    let item = c.item_id.clone();
    view! {
        <PageTitle text=c.name.clone()/>
        <p class="text-sm text-muted-foreground" data-testid="campaign-about">{about}</p>
        <div class="my-4"><ButtonLink href=format!("/items/{item}") variant=ButtonVariant::Outline>{t("sheet-back-to-game")}</ButtonLink></div>
        <Outcome message=outcome/>
        <div class="grid max-w-5xl gap-6">
            {(!ladder.is_empty()).then(|| view! {
                <section class="grid gap-2" data-testid="campaign-ladder">
                    <h3 class="text-base font-semibold">{t("campaign-ladder")}</h3>
                    <Table stacked=true>
                        <TableHeader><TableRow>{heads.into_iter().map(|h| view! { <TableHead>{h}</TableHead> }).collect_view()}</TableRow></TableHeader>
                        <TableBody>
                            {ladder.into_iter().map(|l| {
                                let cells = [l.label, l.steps, l.games].into_iter().zip(cols.clone())
                                    .map(|(x, c)| view! { <TableCell label=c>{x}</TableCell> }).collect_view();
                                view! { <TableRow class=if l.last { "font-semibold" } else { "" }>{cells}</TableRow> }
                            }).collect_view()}
                        </TableBody>
                    </Table>
                </section>
            })}
            {(!paths.is_empty()).then(|| view! {
                <section class="grid gap-3" data-testid="campaign-track">
                    <h3 class="text-base font-semibold">{t("campaign-track")}</h3>
                    {open.clone().map(|o| view! { <p class="text-sm font-medium" role="status" data-testid="campaign-open">{o}</p> })}
                    <ul class="grid gap-2">
                        {paths.into_iter().map(|p| view! {
                            <li class="flex flex-wrap items-center gap-2" data-testid="campaign-path">
                                <span class="w-48 text-sm">{p.name.clone()}</span>
                                {p.steps.into_iter().map(|(d, placed, reachable, reward)| {
                                    let name = use_i18n().t_args("campaign-step", &[
                                        ("path", p.name.clone().into()),
                                        ("step", d.step.into()),
                                    ]);
                                    let name = match &reward { Some(r) => format!("{name} ({r})"), None => name };
                                    let class = if placed { "size-7 rounded-full bg-primary text-primary-foreground text-xs" }
                                        else if reachable && can_place { "size-7 rounded-full border-2 border-primary text-xs" }
                                        else { "size-7 rounded-full border border-border text-xs text-muted-foreground" };
                                    let mark = if reward.is_some() { "*" } else { "" };
                                    let body = CampaignChangeDto {
                                        path: u32::try_from(d.path).ok(),
                                        step: Some(d.step),
                                        ..CampaignChangeDto::default()
                                    };
                                    view! {
                                        <button type="button" class=class aria-label=name aria-pressed=if placed { "true" } else { "false" }
                                            disabled=!(reachable && can_place)
                                            on:click=move |_| { change.dispatch(body.clone()); }>{mark}</button>
                                    }
                                }).collect_view()}
                            </li>
                        }).collect_view()}
                    </ul>
                    {any_placed.then(|| view! {
                        <div>
                            <Button r#type="button" variant=ButtonVariant::Outline attr:data-testid="campaign-unplace"
                                on:click=move |_| { change.dispatch(CampaignChangeDto { unplace: true, ..CampaignChangeDto::default() }); }>
                                {t("campaign-unplace")}
                            </Button>
                        </div>
                    })}
                    <ul class="grid gap-1 text-sm" data-testid="campaign-reached">
                        {reached.into_iter().map(|(name, n)| view! {
                            <li>{use_i18n().t_args("campaign-cleared", &[("at", name.into()), ("play", n.into())])}</li>
                        }).collect_view()}
                    </ul>
                </section>
            })}
            {(!gains.is_empty()).then(|| view! {
                <ul class="grid gap-1 text-sm" data-testid="campaign-gains">
                    {gains.into_iter().map(|g| view! { <li>{g}</li> }).collect_view()}
                </ul>
            })}
            {(!checklist.is_empty()).then(|| {
                let (lang, default) = (lang.clone(), default.clone());
                view! {
                    <section class="grid gap-3" data-testid="campaign-checklist">
                        <h3 class="text-base font-semibold">{t("campaign-checklist")}</h3>
                        <p class="text-xs text-muted-foreground">{t("campaign-checklist-hint")}</p>
                        {checklist.into_iter().map(|g| {
                            let (lang, default) = (lang.clone(), default.clone());
                            let ticked = ticked.clone();
                            let by_hand = by_hand.clone();
                            view! {
                                <fieldset class="grid gap-1">
                                    <legend class="text-sm font-medium">{text(&g.label, &lang, &default)}</legend>
                                    {g.items.into_iter().map(|it| {
                                        let id = format!("cl-{}", it.key);
                                        let id2 = id.clone();
                                        let on = ticked.contains_key(&it.key);
                                        // ticked by a station or another item: shown, not changed by hand
                                        let fixed = on && !by_hand.contains(&it.key);
                                        let key = it.key.clone();
                                        view! {
                                            <label r#for=id2 class="flex items-center gap-2 text-sm">
                                                <input id=id type="checkbox" class="size-4" prop:checked=on disabled=fixed
                                                    on:change=move |ev| {
                                                        let body = CampaignChangeDto { item: Some(key.clone()), ticked: Some(event_target_checked(&ev)), ..CampaignChangeDto::default() };
                                                        change.dispatch(body);
                                                    }/>
                                                {text(&it.label, &lang, &default)}
                                            </label>
                                        }
                                    }).collect_view()}
                                </fieldset>
                            }
                        }).collect_view()}
                    </section>
                }
            })}
            <section class="grid gap-2" data-testid="campaign-plays">
                <h3 class="text-base font-semibold">{t("campaign-plays")}</h3>
                {if plays.is_empty() {
                    view! { <p class="text-sm text-muted-foreground">{t("campaign-plays-none")}</p> }.into_any()
                } else {
                    view! {
                        <ol class="grid gap-1 text-sm">
                            {plays.into_iter().map(|p| view! {
                                <li>{use_i18n().t_args("campaign-play", &[
                                    ("number", p.number.into()),
                                    ("day", p.day.clone().into()),
                                    ("result", use_i18n().number(p.result).into()),
                                    ("steps", p.steps.into()),
                                ])}</li>
                            }).collect_view()}
                        </ol>
                    }.into_any()
                }}
            </section>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use score_sheet::Num;
    use score_sheet::campaign::{
        CampaignPlay, Ladder, LadderRow, Path, Station, StepReward, Track, progress,
    };

    use super::*;

    fn l(s: &str) -> Labels {
        Labels::from([("en".to_string(), s.to_string())])
    }

    #[test]
    fn the_ladder_and_the_track_read_as_lines() {
        let b = CampaignBlocks {
            ladder: Some(Ladder {
                rows: vec![
                    LadderRow {
                        at: Num::ZERO,
                        label: l("low"),
                        steps: 1,
                    },
                    LadderRow {
                        at: Num::int(120).unwrap(),
                        label: Labels::new(),
                        steps: 3,
                    },
                ],
            }),
            track: Some(Track {
                start: "s".into(),
                stations: vec![
                    Station {
                        key: "s".into(),
                        label: l("Start"),
                        note: None,
                        unlocks: vec![],
                    },
                    Station {
                        key: "a".into(),
                        label: l("A"),
                        note: None,
                        unlocks: vec![],
                    },
                ],
                paths: vec![Path {
                    from: "s".into(),
                    to: "a".into(),
                    steps: 3,
                    rewards: vec![StepReward {
                        at: 2,
                        label: l("Token"),
                    }],
                }],
            }),
            checklist: vec![],
        };
        let plays = vec![
            CampaignPlay {
                id: "1".into(),
                result: Num::int(128).unwrap(),
                placed: vec![Dot { path: 0, step: 1 }],
            },
            CampaignPlay {
                id: "2".into(),
                result: Num::int(5).unwrap(),
                placed: vec![],
            },
        ];
        let st = progress(&b, &plays, &BTreeMap::new());
        let lines = ladder_lines(&b, &st, "en", "en");
        assert_eq!(
            lines[0].label, "120",
            "a row without a label shows its threshold"
        );
        assert_eq!(lines[0].games, "1");
        assert_eq!(lines[1].games, "2");
        assert!(lines[1].last);
        let paths = path_lines(&b, &st, "en", "en");
        assert_eq!(paths[0].name, "Start - A");
        assert!(paths[0].steps[0].1, "placed");
        assert!(paths[0].steps[1].2, "reachable next");
        assert_eq!(paths[0].steps[1].3.as_deref(), Some("Token"));
    }
}
