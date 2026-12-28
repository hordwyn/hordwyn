//! The parts of a list page that package H added (#29, DEC-959, DEC-960): the reader's
//! progress on a numbered list, the "Add to my library" checklist, "Save to my lists", the
//! comparison of a saved copy with its original, list files and the unresolved rows of an
//! imported file.

use contracts::{
    AddedDto, CatalogItemDto, ListDto, ListPageDto, ListProgressDto, OriginCompareDto, TakenDto,
    UnresolvedRowDto,
};
use leptos::prelude::*;
use serde_json::json;
use ui::{Button, ButtonLink, ButtonSize, ButtonVariant, Checkbox, Sheet, SheetSide};

use crate::i18n::{kind_label, t, title_text, use_i18n};
use crate::rest;
use crate::settings::{Outcome, kept};
use crate::sharing::share_error;

/// One line of the checklist.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CheckRow {
    pub id: String,
    pub title: String,
    pub optional: bool,
    pub in_library: bool,
}

impl CheckRow {
    pub(crate) fn of(item: &CatalogItemDto, optional: bool, in_library: bool) -> Self {
        let title = title_text(&item.title);
        Self {
            id: item.id.clone(),
            title: match item.year {
                Some(y) => format!("{title} ({y})"),
                None => title,
            },
            optional,
            in_library,
        }
    }

    /// Ticked at first: every item but the optional ones and those in the library (T2).
    pub(crate) fn ticked(&self) -> bool {
        !self.optional && !self.in_library
    }
}

/// "You: 3 of 7 done, next: The Two Towers".
#[component]
pub(crate) fn ProgressLine(p: ListProgressDto) -> impl IntoView {
    let i18n = use_i18n();
    let head = i18n.t_args(
        "lists-progress",
        &[("done", p.done.into()), ("total", p.total.into())],
    );
    view! {
        <p class="text-sm font-medium" data-testid="lst-progress">
            {head}
            {p.next.map(|n| view! {
                " " {t("lists-progress-next")} " "
                <a href=format!("/items/{}", n.id) class="text-primary underline underline-offset-2">{title_text(&n.title)}</a>
            })}
        </p>
    }
}

/// "Add to my library" (T2): a checklist sheet; the ticked items are added as Planned. "Also
/// save this list to my lists" is offered in the same sheet (T3). `token`: a link-shared
/// list.
#[component]
pub(crate) fn AddChecklist(
    id: String,
    token: Option<String>,
    rows: Vec<CheckRow>,
    /// Offer "Also save this list to my lists".
    can_save: bool,
) -> impl IntoView {
    let i18n = use_i18n();
    let open = RwSignal::new(false);
    let message = kept("ls-added", || None::<Result<String, String>>);
    let ticks: Vec<(CheckRow, RwSignal<bool>)> = rows
        .into_iter()
        .map(|r| {
            let on = RwSignal::new(r.ticked());
            (r, on)
        })
        .collect();
    let ticks = StoredValue::new(ticks);
    let save_too = RwSignal::new(false);
    let base = match &token {
        Some(tok) => format!("/shared/lists/{tok}"),
        None => format!("/lists/{id}"),
    };
    let run = Action::new(move |(): &()| {
        let ids: Vec<String> = ticks.with_value(|t| {
            t.iter()
                .filter(|(_, on)| on.get_untracked())
                .map(|(r, _)| r.id.clone())
                .collect()
        });
        let save = save_too.get_untracked();
        let base = base.clone();
        let i18n = use_i18n();
        async move {
            let r = rest::call::<AddedDto>(
                "POST",
                &format!("{base}/library"),
                Some(json!({"item_ids": ids})),
            )
            .await;
            let mut text = match r {
                Ok(Some(a)) => i18n.t_args(
                    "lists-added-all",
                    &[("added", a.added.into()), ("already", a.already.into())],
                ),
                Ok(None) => {
                    let _ = message.try_set(Some(Err(t("error-generic"))));
                    return;
                }
                Err(e) => {
                    let _ = message.try_set(Some(Err(share_error(&e))));
                    return;
                }
            };
            if save {
                match rest::call::<ListDto>("POST", &format!("{base}/copy"), None).await {
                    Ok(Some(_)) => text = format!("{text} {}", i18n.t("lists-saved-copy")),
                    Ok(None) => {}
                    Err(e) => {
                        let _ = message.try_set(Some(Err(share_error(&e))));
                        return;
                    }
                }
            }
            let _ = open.try_set(false);
            let _ = message.try_set(Some(Ok(text)));
        }
    });
    let count = move || ticks.with_value(|t| t.iter().filter(|(_, on)| on.get()).count());
    let confirm = {
        let i18n = i18n.clone();
        Signal::derive(move || i18n.t_args("lists-checklist-confirm", &[("count", count().into())]))
    };
    view! {
        <div class="grid gap-2">
            <Button class="w-fit" on:click=move |_| open.set(true)>{t("lists-add-to-library")}</Button>
            <Outcome message=message/>
        </div>
        <Sheet open=open side=SheetSide::Adaptive title=i18n.t("lists-checklist-title") close_label=i18n.t("dialog-close")>
            <form class="grid gap-4" on:submit=move |ev| { ev.prevent_default(); run.dispatch(()); }>
                <p class="text-sm text-muted-foreground">{t("lists-checklist-lead")}</p>
                <ul class="grid gap-2" data-testid="lst-checklist">
                    {ticks.with_value(Clone::clone).into_iter().enumerate().map(|(i, (r, on))| {
                        let cid = format!("lst-check-{i}");
                        view! {
                            <li class="flex items-center gap-3">
                                <Checkbox id=cid.clone() checked=on/>
                                <label for=cid class=if r.optional { "text-muted-foreground" } else { "" }>{r.title.clone()}</label>
                                {r.optional.then(|| view! { <ui::Badge variant=ui::BadgeVariant::Outline>{t("lists-optional")}</ui::Badge> })}
                                {r.in_library.then(|| view! { <ui::Badge variant=ui::BadgeVariant::Secondary>{t("lists-in-library")}</ui::Badge> })}
                            </li>
                        }
                    }).collect_view()}
                </ul>
                {can_save.then(|| view! {
                    <div class="flex items-center gap-3">
                        <Checkbox id="lst-save-too" checked=save_too/>
                        <label for="lst-save-too">{t("lists-also-save")}</label>
                    </div>
                })}
                <Button r#type="submit" class="w-fit" loading=run.pending()>{move || confirm.get()}</Button>
            </form>
        </Sheet>
    }
}

/// "Save to my lists" (T3): a copy of the reader's own that remembers the original.
#[component]
pub(crate) fn SaveCopy(id: String, token: Option<String>) -> impl IntoView {
    let message = kept("ls-saved", || None::<Result<String, String>>);
    let path = match &token {
        Some(tok) => format!("/shared/lists/{tok}/copy"),
        None => format!("/lists/{id}/copy"),
    };
    let run = Action::new(move |(): &()| {
        let path = path.clone();
        async move {
            match rest::call::<ListDto>("POST", &path, None).await {
                Ok(Some(l)) => crate::pages::go(&format!("/lists/{}", l.id)),
                Ok(None) => {
                    let _ = message.try_set(Some(Err(t("error-generic"))));
                }
                Err(e) => {
                    let _ = message.try_set(Some(Err(share_error(&e))));
                }
            }
        }
    });
    view! {
        <Button variant=ButtonVariant::Outline class="w-fit" loading=run.pending() on:click=move |_| { run.dispatch(()); }>
            {t("lists-save-copy")}
        </Button>
        <Outcome message=message/>
    }
}

/// "Export list": the `list-export` file (T4).
#[component]
pub(crate) fn ExportLink(id: String, token: Option<String>) -> impl IntoView {
    let href = match token {
        Some(tok) => format!("/api/v1/shared/lists/{tok}/export"),
        None => format!("/api/v1/lists/{id}/export"),
    };
    view! {
        <ButtonLink href=href variant=ButtonVariant::Outline class="w-fit" attr:download="">
            {t("lists-export")}
        </ButtonLink>
    }
}

/// The comparison of a saved copy with its original (review H-1): what the original added
/// and removed since, to tick and take.
#[component]
pub(crate) fn CompareBox(
    list: String,
    c: OriginCompareDto,
    refresh: Callback<()>,
) -> impl IntoView {
    let i18n = use_i18n();
    let message = kept("ls-taken", || None::<Result<String, String>>);
    if c.added.is_empty() && c.removed.is_empty() {
        let same = i18n.t_args(
            "lists-copy-same",
            &[("name", c.original_name.clone().into())],
        );
        return view! {
            <p class="text-sm text-muted-foreground" data-testid="lst-compare">
                {same} " "
                <a href=format!("/lists/{}", c.original_id) class="text-primary underline">{t("lists-copy-open")}</a>
            </p>
            <Outcome message=message/>
        }
        .into_any();
    }
    let adds: Vec<(CatalogItemDto, RwSignal<bool>)> = c
        .added
        .iter()
        .map(|i| (i.clone(), RwSignal::new(true)))
        .collect();
    let removes: Vec<(CatalogItemDto, RwSignal<bool>)> = c
        .removed
        .iter()
        .map(|i| (i.clone(), RwSignal::new(false)))
        .collect();
    let (a2, r2) = (adds.clone(), removes.clone());
    let take = Action::new(move |(): &()| {
        let picked = |v: &[(CatalogItemDto, RwSignal<bool>)]| -> Vec<String> {
            v.iter()
                .filter(|(_, on)| on.get_untracked())
                .map(|(i, _)| i.id.clone())
                .collect()
        };
        let body = json!({"add": picked(&a2), "remove": picked(&r2)});
        let path = format!("/lists/{list}/take");
        let i18n = use_i18n();
        async move {
            match rest::call::<TakenDto>("POST", &path, Some(body)).await {
                Ok(Some(t)) => {
                    let _ = message.try_set(Some(Ok(i18n.t_args(
                        "lists-taken",
                        &[("added", t.added.into()), ("removed", t.removed.into())],
                    ))));
                    let _ = refresh.try_run(());
                }
                Ok(None) => {}
                Err(e) => {
                    let _ = message.try_set(Some(Err(share_error(&e))));
                }
            }
        }
    });
    let lead = i18n.t_args(
        "lists-copy-changed",
        &[
            ("name", c.original_name.clone().into()),
            ("added", c.added.len().into()),
            ("removed", c.removed.len().into()),
        ],
    );
    let line = |prefix: &'static str, v: Vec<(CatalogItemDto, RwSignal<bool>)>| {
        v.into_iter()
            .enumerate()
            .map(|(i, (item, on))| {
                let cid = format!("{prefix}-{i}");
                view! {
                    <li class="flex items-center gap-3">
                        <Checkbox id=cid.clone() checked=on/>
                        <label for=cid>{title_text(&item.title)} " " <span class="text-xs text-muted-foreground">{kind_label(&item.kind)}</span></label>
                    </li>
                }
            })
            .collect_view()
    };
    view! {
        <section class="grid gap-3 rounded-xl border border-border bg-muted/30 p-4" aria-labelledby="lst-compare-title" data-testid="lst-compare">
            <h2 id="lst-compare-title" class="font-semibold">{t("lists-copy-title")}</h2>
            <p class="text-sm">{lead} " "
                <a href=format!("/lists/{}", c.original_id) class="text-primary underline">{t("lists-copy-open")}</a>
            </p>
            {(!adds.is_empty()).then(|| view! {
                <h3 class="text-sm font-medium">{t("lists-copy-added")}</h3>
                <ul class="grid gap-1">{line("lst-take-add", adds.clone())}</ul>
            })}
            {(!removes.is_empty()).then(|| view! {
                <h3 class="text-sm font-medium">{t("lists-copy-removed")}</h3>
                <ul class="grid gap-1">{line("lst-take-remove", removes.clone())}</ul>
            })}
            <Button class="w-fit" loading=take.pending() on:click=move |_| { take.dispatch(()); }>{t("lists-copy-take")}</Button>
        </section>
        <Outcome message=message/>
    }
    .into_any()
}

/// The rows of an imported file that matched no item (T4): "Find" opens the search scoped
/// to the list (adding the item takes the row's place), "Remove" drops the row.
#[component]
pub(crate) fn Unresolved(
    list: String,
    name: String,
    rows: Vec<UnresolvedRowDto>,
    refresh: Callback<()>,
) -> impl IntoView {
    let i18n = use_i18n();
    let target = expect_context::<crate::palette::PaletteScope>().0;
    let open = expect_context::<crate::palette::PaletteOpen>().0;
    let message = RwSignal::new(None::<Result<String, String>>);
    let lead = i18n.t_args("lists-unresolved-lead", &[("count", rows.len().into())]);
    view! {
        <section class="grid gap-2 rounded-xl border border-border p-4" aria-labelledby="lst-unresolved-title" data-testid="lst-unresolved">
            <h2 id="lst-unresolved-title" class="font-semibold">{t("lists-unresolved-title")}</h2>
            <p class="text-sm text-muted-foreground">{lead}</p>
            <ul class="grid gap-2">
                {rows.into_iter().enumerate().map(|(i, r)| {
                    let shown = match r.year {
                        Some(y) => format!("{} ({y})", r.title),
                        None => r.title.clone(),
                    };
                    let (list, name) = (list.clone(), name.clone());
                    let remove = Action::new({
                        let list = list.clone();
                        move |(): &()| {
                            let path = format!("/lists/{list}/unresolved/{i}");
                            async move {
                                match rest::send("DELETE", &path, None).await {
                                    Ok(()) => {
                                        let _ = refresh.try_run(());
                                    }
                                    Err(e) => {
                                        let _ = message.try_set(Some(Err(share_error(&e))));
                                    }
                                }
                            }
                        }
                    });
                    let find_label = use_i18n().t_args("lists-unresolved-find-named", &[("title", r.title.clone().into())]);
                    let remove_label = use_i18n().t_args("lists-remove-named", &[("title", r.title.clone().into())]);
                    view! {
                        <li class="flex flex-wrap items-center gap-3">
                            <span class="min-w-0 flex-1">{shown} " "
                                <span class="text-xs text-muted-foreground">{kind_label(&r.kind)}</span>
                            </span>
                            <Button size=ButtonSize::Sm variant=ButtonVariant::Outline attr:aria-label=find_label on:click=move |_| {
                                target.set(Some(crate::palette::PaletteTarget::List { id: list.clone(), name: name.clone() }));
                                open.set(true);
                            }>{t("lists-unresolved-find")}</Button>
                            <Button size=ButtonSize::Sm variant=ButtonVariant::Ghost attr:aria-label=remove_label
                                on:click=move |_| { remove.dispatch(()); }>{t("lists-remove")}</Button>
                        </li>
                    }
                }).collect_view()}
            </ul>
            <Outcome message=message/>
        </section>
    }
}

/// "Import list" on the Lists page: read a `list-export` file in the browser, send it, open
/// the new list.
#[component]
pub(crate) fn ImportList() -> impl IntoView {
    let message = RwSignal::new(None::<Result<String, String>>);
    let input = NodeRef::<leptos::html::Input>::new();
    let send = Action::new(move |text: &String| {
        let text = text.clone();
        async move {
            let Ok(body) = serde_json::from_str::<serde_json::Value>(&text) else {
                let _ = message.try_set(Some(Err(t("lists-import-not-json"))));
                return;
            };
            match rest::call::<ListDto>("POST", "/lists/import", Some(body)).await {
                Ok(Some(l)) => crate::pages::go(&format!("/lists/{}", l.id)),
                Ok(None) => {
                    let _ = message.try_set(Some(Err(t("error-generic"))));
                }
                Err(e) => {
                    let _ = message.try_set(Some(Err(share_error(&e))));
                }
            }
        }
    });
    let on_change = move |_| read_file(input, send);
    view! {
        <div class="grid gap-2">
            <label class="w-fit">
                <span class=ui::cn(&["inline-flex h-9 cursor-pointer items-center rounded-md border border-input px-4 text-sm font-medium hover:bg-accent focus-within:ring-2 focus-within:ring-ring"])>
                    {t("lists-import")}
                    <input node_ref=input type="file" accept="application/json,.json" class="sr-only" data-testid="lst-import"
                        on:change=on_change/>
                </span>
            </label>
            <Outcome message=message/>
        </div>
    }
}

/// Read the chosen file as text and send it (browser only).
fn read_file(input: NodeRef<leptos::html::Input>, send: Action<String, ()>) {
    #[cfg(feature = "hydrate")]
    {
        let Some(el) = input.get_untracked() else {
            return;
        };
        let Some(file) = el.files().and_then(|f| f.get(0)) else {
            return;
        };
        el.set_value("");
        leptos::task::spawn_local(async move {
            let promise = file.text();
            if let Ok(text) = wasm_bindgen_futures::JsFuture::from(promise).await
                && let Some(text) = text.as_string()
            {
                send.dispatch(text);
            }
        });
    }
    #[cfg(not(feature = "hydrate"))]
    let _ = (input, send);
}

/// The reader's page data as checklist rows.
pub(crate) fn check_rows(l: &ListPageDto) -> Vec<CheckRow> {
    l.items
        .iter()
        .map(|r| CheckRow::of(&r.item, r.optional, r.in_library))
        .collect()
}

/// The film series a movie belongs to (`attributes.collection`, DEC-960): its item id and
/// the series name.
pub(crate) fn series_of(item: &CatalogItemDto) -> Option<(String, String)> {
    if item.kind != "movie" {
        return None;
    }
    let name = item
        .attributes
        .get("collection")?
        .get("name")?
        .as_str()?
        .trim()
        .to_string();
    (!name.is_empty()).then(|| (item.id.clone(), name))
}

/// "Part of The Lord of the Rings Collection - Make a list of this series" (T4).
#[component]
pub(crate) fn SeriesLine(item: String, name: String) -> impl IntoView {
    let i18n = use_i18n();
    let message = RwSignal::new(None::<Result<String, String>>);
    let part = i18n.t_args("item-series", &[("name", name.into())]);
    let make = Action::new(move |(): &()| {
        let path = format!("/items/{item}/series-list");
        async move {
            match rest::call::<ListDto>("POST", &path, None).await {
                Ok(Some(l)) => crate::pages::go(&format!("/lists/{}", l.id)),
                Ok(None) => {
                    let _ = message.try_set(Some(Err(t("error-generic"))));
                }
                Err(e) => {
                    let _ = message.try_set(Some(Err(share_error(&e))));
                }
            }
        }
    });
    view! {
        <div class="flex flex-wrap items-center gap-2 text-sm" data-testid="item-series">
            <span class="text-muted-foreground">{part}</span>
            <Button size=ButtonSize::Sm variant=ButtonVariant::Outline loading=make.pending()
                on:click=move |_| { make.dispatch(()); }>{t("item-series-make")}</Button>
        </div>
        <Outcome message=message/>
    }
}
