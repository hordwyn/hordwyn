//! Coming up and For you (package H: #30, #39; DEC-961..964): the Upcoming page (90 days by
//! week, filter by kind, the calendar feed, "new episode" on or off), the For you page
//! ("Next in order", "Because you rated", "Not interested" with undo) and the two Home
//! blocks. Reads come from server functions, changes go to the REST routes.

use contracts::{
    CalendarFeedDto, EpisodeNoticesDto, ForYouDto, ForYouRowDto, NextInOrderDto, SuggestionDto,
    UpcomingDto, UpcomingRowDto,
};
use leptos::prelude::*;
use serde_json::json;
use ui::{
    Button, ButtonSize, ButtonVariant, CopyField, EmptyState, IconName, Label, Select,
    SelectOption, Switch,
};

use crate::api;
use crate::history_state::Day;
use crate::i18n::{I18n, kind_label, t, title_text, use_i18n};
use crate::pages::PageTitle;
use crate::people::refetch_on_update;
use crate::rest;
use crate::settings::{Lead, Outcome, loaded};
use crate::sharing::share_error;

/// "Today", "Tomorrow", else "Fri Jan 3" / "Fr. 03.01.".
pub(crate) fn day_text(i18n: &I18n, date: &str, today: Option<Day>) -> String {
    let Some(d) = Day::parse(date) else {
        return date.to_string();
    };
    match today.map(|t| d.days() - t.days()) {
        Some(0) => i18n.t("upcoming-today"),
        Some(1) => i18n.t("upcoming-tomorrow"),
        _ => format!(
            "{} {}",
            i18n.t(&format!("weekday-short-{}", d.weekday())),
            i18n.day_month(date)
        ),
    }
}

/// What comes out: "S2 E3 - Name", "S2 E1-8", "Season 3 starts", "Release".
pub(crate) fn release_text(i18n: &I18n, r: &UpcomingRowDto) -> String {
    match r.what.as_str() {
        "episode" => {
            let (s, e) = (r.season.unwrap_or(0), r.episode.unwrap_or(0));
            match (r.last_episode, &r.episode_name) {
                (Some(last), _) if r.count > 1 => i18n.t_args(
                    "upcoming-episodes",
                    &[
                        ("season", s.into()),
                        ("first", e.into()),
                        ("last", last.into()),
                    ],
                ),
                (_, Some(name)) if !name.trim().is_empty() => i18n.t_args(
                    "upcoming-episode-named",
                    &[
                        ("season", s.into()),
                        ("episode", e.into()),
                        ("name", name.clone().into()),
                    ],
                ),
                _ => i18n.t_args(
                    "upcoming-episode",
                    &[("season", s.into()), ("episode", e.into())],
                ),
            }
        }
        "season" => i18n.t_args(
            "upcoming-season",
            &[("season", r.season.unwrap_or(0).into())],
        ),
        _ => i18n.t("upcoming-release"),
    }
}

/// One row: day, title (a link), what comes out.
#[component]
fn UpcomingRow(
    r: UpcomingRowDto,
    today: Option<Day>,
    #[prop(optional)] dated: bool,
) -> impl IntoView {
    let i18n = use_i18n();
    let what = release_text(&i18n, &r);
    let day = day_text(&i18n, &r.date, today);
    let title = title_text(&r.item.title);
    view! {
        <li class="flex flex-wrap items-baseline gap-x-3 gap-y-1 rounded-md border border-border px-3 py-2" data-testid="upcoming-row">
            {dated.then(|| view! { <span class="w-24 shrink-0 text-sm font-medium">{day}</span> })}
            <a href=format!("/items/{}", r.item.id) class="font-medium underline-offset-2 hover:underline">{title}</a>
            <span class="text-sm text-muted-foreground">{what}</span>
            <span class="ml-auto text-xs text-muted-foreground">{kind_label(&r.item.kind)}</span>
        </li>
    }
}

/// The "Coming up" block on Home: up to 5 rows of the next 7 days.
#[component]
pub(crate) fn ComingUp(rows: Vec<UpcomingRowDto>) -> impl IntoView {
    let today = Some(crate::history::today());
    view! {
        <ul class="flex flex-col gap-2" data-testid="home-coming-up">
            {rows.into_iter().map(|r| view! { <UpcomingRow r=r today=today dated=true/> }).collect_view()}
        </ul>
    }
}

/// The Monday of a day's week.
fn week_of(d: Day) -> Day {
    Day::from_days(d.days() - i64::from(d.weekday()) + 1)
}

#[component]
pub fn Upcoming() -> impl IntoView {
    let data = Resource::new(|| (), |()| api::upcoming_page());
    let own = refetch_on_update(move || data.refetch());
    let refresh = own.wrap(Callback::new(move |()| data.refetch()));
    let outcome = RwSignal::new(None::<Result<String, String>>);
    view! {
        <PageTitle text=t("upcoming-title")/>
        <Lead text=t("upcoming-lead")/>
        <div class="grid max-w-4xl gap-6">
            <Outcome message=outcome/>
            {loaded(data, move |u: UpcomingDto| view! { <UpcomingBody u=u refresh=refresh outcome=outcome/> })}
        </div>
    }
}

#[component]
fn UpcomingBody(
    u: UpcomingDto,
    refresh: Callback<()>,
    outcome: RwSignal<Option<Result<String, String>>>,
) -> impl IntoView {
    let i18n = use_i18n();
    let today = Day::parse(&u.today);
    let kind = RwSignal::new(String::new());
    let mut kinds: Vec<String> = Vec::new();
    for r in &u.rows {
        if !kinds.contains(&r.item.kind) {
            kinds.push(r.item.kind.clone());
        }
    }
    let mut options = vec![SelectOption {
        value: String::new(),
        label: i18n.t("upcoming-all-kinds"),
    }];
    options.extend(kinds.iter().map(|k| SelectOption {
        value: k.clone(),
        label: kind_label(k),
    }));
    let rows = StoredValue::new(u.rows.clone());
    let weeks = move || {
        let wanted = kind.get();
        let mut out: Vec<(Day, Vec<UpcomingRowDto>)> = Vec::new();
        for r in rows.get_value() {
            if !wanted.is_empty() && r.item.kind != wanted {
                continue;
            }
            let Some(d) = Day::parse(&r.date) else {
                continue;
            };
            let w = week_of(d);
            match out.last_mut() {
                Some((at, list)) if *at == w => list.push(r),
                _ => out.push((w, vec![r])),
            }
        }
        out
    };
    let heading = {
        let i18n = i18n.clone();
        move |w: Day| match today.map(|t| (w.days() - week_of(t).days()) / 7) {
            Some(0) => i18n.t("upcoming-this-week"),
            Some(1) => i18n.t("upcoming-next-week"),
            _ => i18n.t_args(
                "upcoming-week-of",
                &[("day", i18n.day_month(&w.iso()).into())],
            ),
        }
    };
    let empty = u.rows.is_empty();
    view! {
        <section class="grid gap-4" aria-labelledby="up-list-title">
            <h2 id="up-list-title" class="sr-only">{t("upcoming-title")}</h2>
            {(!empty).then(|| view! {
                <div class="flex flex-wrap items-center gap-2">
                    <Label r#for="up-kind">{t("upcoming-kind")}</Label>
                    <Select id="up-kind" value=kind options=Signal::derive(move || options.clone()) class="w-auto"/>
                </div>
            })}
            {if empty {
                view! { <EmptyState title=t("upcoming-empty") body=t("upcoming-empty-body") icon=IconName::List level=2/> }.into_any()
            } else {
                view! {
                    <div class="grid gap-6">
                        {move || weeks().into_iter().map(|(w, list)| {
                            let h = heading(w);
                            view! {
                                <section class="grid gap-2">
                                    <h3 class="font-semibold">{h}</h3>
                                    <ul class="grid gap-2">
                                        {list.into_iter().map(|r| view! { <UpcomingRow r=r today=today dated=true/> }).collect_view()}
                                    </ul>
                                </section>
                            }
                        }).collect_view()}
                    </div>
                }.into_any()
            }}
            <p class="text-xs text-muted-foreground">{t("upcoming-dates-note")}</p>
        </section>
        <EpisodeNotices on=u.episode_notices outcome=outcome/>
        <CalendarFeed since=u.feed_since.clone() refresh=refresh outcome=outcome/>
    }
}

/// "New episodes in my inbox" (DEC-962): on unless the person turned it off.
#[component]
fn EpisodeNotices(on: bool, outcome: RwSignal<Option<Result<String, String>>>) -> impl IntoView {
    let checked = RwSignal::new(on);
    let save = Action::new(move |want: &bool| {
        let want = *want;
        async move {
            let r = rest::call::<EpisodeNoticesDto>(
                "PUT",
                "/upcoming/episode-notices",
                Some(json!({"on": want})),
            )
            .await;
            match r {
                Ok(Some(d)) => {
                    let _ = checked.try_set(d.on);
                }
                Ok(None) => {}
                Err(e) => {
                    let _ = outcome.try_set(Some(Err(share_error(&e))));
                    let _ = checked.try_set(!want);
                }
            }
        }
    });
    // a click flips the switch; the change is saved
    Effect::new(move |prev: Option<bool>| {
        let now = checked.get();
        if prev.is_some_and(|p| p != now) && !save.pending().get_untracked() {
            save.dispatch(now);
        }
        now
    });
    view! {
        <section class="grid gap-2 rounded-xl border border-border p-4" aria-labelledby="up-notices-title">
            <h2 id="up-notices-title" class="font-semibold">{t("upcoming-notices-title")}</h2>
            <div class="flex items-center gap-3">
                <Switch id="up-notices" checked=checked/>
                <Label r#for="up-notices">{t("upcoming-notices-label")}</Label>
            </div>
            <p class="text-sm text-muted-foreground">{t("upcoming-notices-hint")}</p>
        </section>
    }
}

/// The calendar feed (#39): make a secret address (shown once), a new one, or turn it off.
#[component]
fn CalendarFeed(
    since: Option<String>,
    refresh: Callback<()>,
    outcome: RwSignal<Option<Result<String, String>>>,
) -> impl IntoView {
    let i18n = use_i18n();
    let url = crate::settings::kept("up-feed-url", String::new);
    let make = Action::new(move |(): &()| async move {
        match rest::call::<CalendarFeedDto>("POST", "/calendar-feed", None).await {
            Ok(Some(f)) => {
                let _ = url.try_set(f.url);
                let _ = refresh.try_run(());
            }
            Ok(None) => {}
            Err(e) => {
                let _ = outcome.try_set(Some(Err(share_error(&e))));
            }
        }
    });
    let stop = Action::new(move |(): &()| async move {
        match rest::send("DELETE", "/calendar-feed", None).await {
            Ok(()) => {
                let _ = url.try_set(String::new());
                let _ = outcome.try_set(Some(Ok(t("upcoming-feed-off"))));
                let _ = refresh.try_run(());
            }
            Err(e) => {
                let _ = outcome.try_set(Some(Err(share_error(&e))));
            }
        }
    });
    let state = since
        .as_deref()
        .map(|s| i18n.t_args("upcoming-feed-on", &[("date", i18n.date(s).into())]));
    let on = since.is_some();
    view! {
        <section class="grid gap-3 rounded-xl border border-border p-4" aria-labelledby="up-feed-title">
            <h2 id="up-feed-title" class="font-semibold">{t("upcoming-feed-title")}</h2>
            <p class="text-sm text-muted-foreground">{t("upcoming-feed-lead")}</p>
            {state.map(|s| view! { <p class="text-sm" data-testid="up-feed-state">{s}</p> })}
            <Show when=move || !url.get().is_empty()>
                <CopyField id="up-feed-url" value=Signal::derive(move || url.get())
                    copy_label=t("upcoming-feed-copy") copied_label=t("upcoming-feed-copied")
                    shown_once=t("upcoming-feed-once")/>
            </Show>
            <div class="flex flex-wrap gap-2">
                <Button variant=if on { ButtonVariant::Outline } else { ButtonVariant::Default }
                    loading=make.pending() on:click=move |_| { make.dispatch(()); }>
                    {if on { t("upcoming-feed-new") } else { t("upcoming-feed-make") }}
                </Button>
                {on.then(|| view! {
                    <Button variant=ButtonVariant::Ghost loading=stop.pending() on:click=move |_| { stop.dispatch(()); }>
                        {t("upcoming-feed-stop")}
                    </Button>
                })}
            </div>
        </section>
    }
}

// ---------------------------------------------------------------- For you

#[component]
pub fn ForYou() -> impl IntoView {
    let data = Resource::new(|| (), |()| api::for_you_page());
    let own = refetch_on_update(move || data.refetch());
    let refresh = own.wrap(Callback::new(move |()| data.refetch()));
    let outcome = crate::settings::kept("fy-outcome", || None::<Result<String, String>>);
    view! {
        <PageTitle text=t("for-you-title")/>
        <Lead text=t("for-you-lead")/>
        <div class="grid max-w-4xl gap-6">
            <Outcome message=outcome/>
            {loaded(data, move |f: ForYouDto| view! { <ForYouBody f=f refresh=refresh outcome=outcome/> })}
        </div>
    }
}

#[component]
fn ForYouBody(
    f: ForYouDto,
    refresh: Callback<()>,
    outcome: RwSignal<Option<Result<String, String>>>,
) -> impl IntoView {
    let empty = f.next_in_order.is_empty() && f.because.is_empty();
    view! {
        {empty.then(|| view! { <EmptyState title=t("for-you-empty") body=t("for-you-empty-body") icon=IconName::List level=2/> })}
        {(!f.next_in_order.is_empty()).then(|| view! {
            <section class="grid gap-2" aria-labelledby="fy-next-title">
                <h2 id="fy-next-title" class="text-lg font-semibold">{t("for-you-next")}</h2>
                <ul class="grid gap-2">
                    {f.next_in_order.clone().into_iter().map(|n| view! { <NextRow n=n refresh=refresh outcome=outcome/> }).collect_view()}
                </ul>
            </section>
        })}
        {(!f.because.is_empty()).then(|| view! {
            <section class="grid gap-2" aria-labelledby="fy-because-title">
                <h2 id="fy-because-title" class="text-lg font-semibold">{t("for-you-because-title")}</h2>
                <ul class="grid gap-2">
                    {f.because.clone().into_iter().map(|g| view! { <BecauseRow g=g refresh=refresh outcome=outcome/> }).collect_view()}
                </ul>
            </section>
        })}
        <p class="text-xs text-muted-foreground">{t("for-you-source-note")}</p>
        {(!f.dismissed.is_empty()).then(|| view! {
            <section class="grid gap-2" aria-labelledby="fy-dismissed-title">
                <h2 id="fy-dismissed-title" class="text-lg font-semibold">{t("for-you-dismissed")}</h2>
                <ul class="grid gap-2">
                    {f.dismissed.clone().into_iter().map(|i| {
                        let undo = dismiss_action(i.id.clone(), false, refresh, outcome);
                        let title = title_text(&i.title);
                        let label = use_i18n().t_args("for-you-undo-named", &[("title", title.clone().into())]);
                        view! {
                            <li class="flex flex-wrap items-center gap-3 rounded-md border border-border px-3 py-2">
                                <span class="min-w-0 flex-1">{title}</span>
                                <Button size=ButtonSize::Sm variant=ButtonVariant::Outline attr:aria-label=label
                                    on:click=move |_| { undo.dispatch(()); }>{t("for-you-undo")}</Button>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            </section>
        })}
    }
}

fn dismiss_action(
    item: String,
    dismissed: bool,
    refresh: Callback<()>,
    outcome: RwSignal<Option<Result<String, String>>>,
) -> Action<(), ()> {
    Action::new(move |(): &()| {
        let path = format!("/for-you/{item}/dismissed");
        async move {
            let method = if dismissed { "POST" } else { "DELETE" };
            match rest::send(method, &path, None).await {
                Ok(()) => {
                    let _ = refresh.try_run(());
                }
                Err(e) => {
                    let _ = outcome.try_set(Some(Err(share_error(&e))));
                }
            }
        }
    })
}

fn add_action(
    item: String,
    title: String,
    refresh: Callback<()>,
    outcome: RwSignal<Option<Result<String, String>>>,
) -> Action<(), ()> {
    Action::new(move |(): &()| {
        let (item, title) = (item.clone(), title.clone());
        let i18n = use_i18n();
        async move {
            match api::add_to_library(item).await {
                Ok(_) => {
                    let _ = outcome.try_set(Some(Ok(
                        i18n.t_args("for-you-added", &[("title", title.into())])
                    )));
                    let _ = refresh.try_run(());
                }
                Err(e) => {
                    let _ = outcome.try_set(Some(Err(share_error(&e))));
                }
            }
        }
    })
}

/// Cover, title, the reason line, "Add as Planned" (unless in the library) and "Not
/// interested".
#[component]
fn SuggestionRow(
    item: contracts::CatalogItemDto,
    reason: String,
    refresh: Callback<()>,
    outcome: RwSignal<Option<Result<String, String>>>,
) -> impl IntoView {
    let i18n = use_i18n();
    let title = title_text(&item.title);
    let add = add_action(item.id.clone(), title.clone(), refresh, outcome);
    let no = dismiss_action(item.id.clone(), true, refresh, outcome);
    let add_label = i18n.t_args("for-you-add-named", &[("title", title.clone().into())]);
    let no_label = i18n.t_args("for-you-no-named", &[("title", title.clone().into())]);
    let shown = match item.year {
        Some(y) => format!("{title} ({y})"),
        None => title,
    };
    view! {
        <li class="flex flex-wrap items-center gap-3 rounded-md border border-border px-3 py-2" data-testid="fy-row">
            {item.cover.clone().map(|c| view! { <img src=c.url alt="" loading="lazy" class="h-12 w-8 rounded object-cover"/> })}
            <span class="min-w-0 flex-1">
                <a href=format!("/items/{}", item.id) class="font-medium underline-offset-2 hover:underline">{shown}</a>
                <span class="block text-xs text-muted-foreground">{reason}</span>
            </span>
            <Button size=ButtonSize::Sm attr:aria-label=add_label on:click=move |_| { add.dispatch(()); }>{t("for-you-add")}</Button>
            <Button size=ButtonSize::Sm variant=ButtonVariant::Ghost attr:aria-label=no_label
                on:click=move |_| { no.dispatch(()); }>{t("for-you-no")}</Button>
        </li>
    }
}

#[component]
fn NextRow(
    n: NextInOrderDto,
    refresh: Callback<()>,
    outcome: RwSignal<Option<Result<String, String>>>,
) -> impl IntoView {
    let reason = use_i18n().t_args("for-you-next-in", &[("list", n.list_name.clone().into())]);
    view! { <SuggestionRow item=n.item reason=reason refresh=refresh outcome=outcome/> }
}

#[component]
fn BecauseRow(
    g: SuggestionDto,
    refresh: Callback<()>,
    outcome: RwSignal<Option<Result<String, String>>>,
) -> impl IntoView {
    let reason = use_i18n().t_args(
        "for-you-because",
        &[
            ("title", title_text(&g.seed_title).into()),
            ("rating", g.seed_rating.into()),
        ],
    );
    view! { <SuggestionRow item=g.item reason=reason refresh=refresh outcome=outcome/> }
}

/// The "For you" block on Home: up to 3 rows with their reason.
#[component]
pub(crate) fn ForYouBlock(rows: Vec<ForYouRowDto>, refresh: Callback<()>) -> impl IntoView {
    let outcome = RwSignal::new(None::<Result<String, String>>);
    let i18n = use_i18n();
    view! {
        <Outcome message=outcome/>
        <ul class="grid gap-2" data-testid="home-for-you">
            {rows.into_iter().map(|r| {
                let reason = if r.reason == "next_in_order" {
                    i18n.t_args("for-you-next-in", &[("list", r.from.clone().into())])
                } else {
                    i18n.t_args("for-you-because", &[
                        ("title", title_text(&r.from).into()),
                        ("rating", r.rating.unwrap_or(0).into()),
                    ])
                };
                view! { <SuggestionRow item=r.item reason=reason refresh=refresh outcome=outcome/> }
            }).collect_view()}
        </ul>
    }
}
