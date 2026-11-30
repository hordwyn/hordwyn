//! Book editions on the item page (issue #20, docs/design/book-editions.md): the edition
//! line ("Edition: Collector's Edition, Hardcover, Bloomsbury YA 2019, 433 pages - Change",
//! or "Edition: not set - Choose"), and the picker dialog with the work's editions, filters
//! by format and language, a box for an ISBN or a publisher, "Enter by hand", "No specific
//! edition", and "Continue on page N" when the reader changes the edition mid-read. The
//! dialog is mounted once on the page, outside the view a refetch rebuilds.

use contracts::{EditionDto, EditionListDto, ManualEditionDto, SetEditionDto};
use leptos::prelude::*;
use ui::{Button, ButtonSize, ButtonVariant, Dialog, FormField, Input, Select, SelectOption};

use crate::api;
use crate::i18n::{I18n, t, use_i18n};

/// The formats a reader can filter by and enter (audio is its own kind).
pub const FORMATS: [&str; 4] = ["hardcover", "paperback", "ebook", "other"];
/// Languages with a name of their own in the messages; others show their code.
const NAMED_LANGUAGES: [&str; 9] = [
    "eng", "ger", "fre", "spa", "ita", "dut", "por", "pol", "swe",
];
/// DOM id of the button that opens the picker (focus returns there after a refetch).
pub const EDITION_OPENER: &str = "pick-edition";

/// The name of a format.
#[must_use]
pub fn format_label(i: &I18n, format: &str) -> String {
    let format = if format.is_empty() { "unknown" } else { format };
    i.t(&format!("edition-format-{format}"))
}

/// The name of a language code (`eng`), or the code itself.
#[must_use]
pub fn language_label(i: &I18n, code: &str) -> String {
    if NAMED_LANGUAGES.contains(&code) {
        i.t(&format!("edition-lang-{code}"))
    } else {
        code.to_uppercase()
    }
}

/// Do two titles differ in nothing but case, blanks and punctuation ("Fantastic Mr. Fox",
/// "Fantastic Mr Fox")?
fn same_title(a: &str, b: &str) -> bool {
    let plain = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    plain(a) == plain(b)
}

/// One edition in a line: its title when it differs from the work's, its name, format,
/// publisher with year, pages ("Collector's Edition, Hardcover, Bloomsbury YA 2019, 433
/// pages"; Q10 of the design).
#[must_use]
pub fn summary(i: &I18n, e: &EditionDto, work_title: &str) -> String {
    let mut parts = Vec::new();
    if let Some(title) = e
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty() && !same_title(t, work_title))
    {
        parts.push(title.to_string());
    }
    if let Some(name) = e.edition_name.as_deref().filter(|n| !n.trim().is_empty()) {
        parts.push(name.trim().to_string());
    }
    if e.format != "unknown" && !e.format.is_empty() {
        parts.push(format_label(i, &e.format));
    }
    let publisher = e.publishers.first().map(|p| p.trim().to_string());
    match (publisher, e.year) {
        (Some(p), Some(y)) => parts.push(format!("{p} {y}")),
        (Some(p), None) => parts.push(p),
        (None, Some(y)) => parts.push(y.to_string()),
        (None, None) => {}
    }
    if let Some(p) = e.pages {
        parts.push(i.t_args("edition-pages", &[("pages", p.into())]));
    }
    if parts.is_empty() {
        return format_label(i, &e.format);
    }
    parts.join(", ")
}

/// [`summary`] in the page's language (the messages in context; English without them).
#[must_use]
pub fn summary_here(e: &EditionDto, work_title: &str) -> String {
    match use_context::<std::sync::Arc<I18n>>() {
        Some(i) => summary(&i, e, work_title),
        None => summary(
            &I18n::new("en", std::collections::BTreeMap::new()),
            e,
            work_title,
        ),
    }
}

/// The page to go on from in a new edition (Q7): the same share of the book, at least 1 and
/// at most the new total; without both totals the page as it is.
#[must_use]
pub fn carry_over(page: u32, from_total: Option<u32>, to_total: Option<u32>) -> u32 {
    let page = page.max(1);
    let carried = match (from_total.filter(|t| *t > 0), to_total) {
        (Some(from), Some(to)) => {
            let scaled = (u64::from(page) * u64::from(to) + u64::from(from) / 2) / u64::from(from);
            u32::try_from(scaled).unwrap_or(u32::MAX)
        }
        _ => page,
    };
    to_total.map_or(carried, |to| carried.clamp(1, to.max(1)))
}

/// Whole percent of `page` in `total`.
#[must_use]
pub fn percent(page: u32, total: u32) -> u32 {
    if total == 0 {
        return 0;
    }
    let p = (u64::from(page) * 100 + u64::from(total) / 2) / u64::from(total);
    u32::try_from(p.min(100)).unwrap_or(100)
}

/// The editions the filters let through: a format (`""` all; `other` takes unknown ones
/// too), a language (`""` all) and a text that is part of an ISBN (digits, hyphens and
/// blanks) or of a publisher, edition name or title.
#[must_use]
pub fn filtered<'a>(
    list: &'a [EditionDto],
    format: &str,
    language: &str,
    text: &str,
) -> Vec<&'a EditionDto> {
    let text = text.trim().to_lowercase();
    let digits: String = text.chars().filter(|c| !matches!(c, '-' | ' ')).collect();
    let isbn_like = digits.len() >= 3 && digits.chars().all(|c| c.is_ascii_digit() || c == 'x');
    list.iter()
        .filter(|e| match format {
            "" => true,
            "other" => matches!(e.format.as_str(), "other" | "unknown" | ""),
            f => e.format == f,
        })
        .filter(|e| language.is_empty() || e.language.as_deref() == Some(language))
        .filter(|e| {
            if text.is_empty() {
                return true;
            }
            if isbn_like {
                return e.isbn13.as_deref().is_some_and(|i| i.contains(&digits));
            }
            let has = |s: &str| s.to_lowercase().contains(&text);
            e.publishers.iter().any(|p| has(p))
                || e.edition_name.as_deref().is_some_and(has)
                || e.title.as_deref().is_some_and(has)
        })
        .collect()
}

/// The body that picks `e`: a stored edition by its id, a listed one by its source id.
#[must_use]
pub fn pick(e: &EditionDto) -> SetEditionDto {
    SetEditionDto {
        edition: e.id.clone(),
        source_id: if e.id.is_none() {
            e.source_id.clone()
        } else {
            None
        },
        ..SetEditionDto::default()
    }
}

/// What the picker works on: written by each render of the item page, read when it opens.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EditionTarget {
    pub item_id: String,
    pub work_title: String,
    /// The reader's edition now.
    pub current: Option<EditionDto>,
    /// Where the reader stands and the total that page is of (for "Continue on page N").
    pub page: Option<u32>,
    pub total: Option<u32>,
    /// The entry is being read (In progress): a change offers to carry the page over.
    pub reading: bool,
}

/// The picker's state on the item page.
#[derive(Clone, Copy)]
pub struct EditionUi {
    pub open: RwSignal<bool>,
    pub target: RwSignal<Option<EditionTarget>>,
}

impl EditionUi {
    #[must_use]
    pub fn new() -> Self {
        Self {
            open: RwSignal::new(false),
            target: RwSignal::new(None),
        }
    }
}

impl Default for EditionUi {
    fn default() -> Self {
        Self::new()
    }
}

/// "Edition: ... - Change" or "Edition: not set - Choose", and the year of the edition
/// beside the first publication (Q9).
#[component]
pub fn EditionLine(target: EditionTarget, year: Option<i32>, ui: EditionUi) -> impl IntoView {
    let i18n = use_i18n();
    let (text, button, label) = match &target.current {
        Some(e) => (
            i18n.t_args(
                "edition-line",
                &[("edition", summary(&i18n, e, &target.work_title).into())],
            ),
            t("edition-change"),
            t("edition-change-label"),
        ),
        None => (
            i18n.t("edition-not-set"),
            t("edition-choose"),
            t("edition-choose-label"),
        ),
    };
    let years = target
        .current
        .as_ref()
        .and_then(|e| e.year)
        .zip(year)
        .filter(|(edition, first)| edition != first)
        .map(|(edition, first)| {
            i18n.t_args(
                "edition-years",
                &[
                    ("first", first.to_string().into()),
                    ("edition", edition.to_string().into()),
                ],
            )
        });
    let open = move |_| {
        ui.target.set(Some(target.clone()));
        ui.open.set(true);
    };
    view! {
        <div class="grid gap-0.5" data-testid="edition-line">
            <p class="flex flex-wrap items-baseline gap-x-2 text-sm">
                <span data-testid="edition-text">{text}</span>
                <Button variant=ButtonVariant::Link size=ButtonSize::Sm attr:id=EDITION_OPENER
                    attr:aria-label=label on:click=open>{button}</Button>
            </p>
            {years.map(|y| view! { <p class="text-sm text-muted-foreground" data-testid="edition-years">{y}</p> })}
        </div>
    }
}

/// Where the picker is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    List,
    Manual,
    /// The pick waits for "Continue on page N": the body, the new total.
    Carry(SetEditionDto, Option<u32>),
}

/// Each opening of the picker starts on the list and asks for it again (the server answers
/// from its cache); an older answer that comes late is dropped.
fn load_on_open(
    ui: EditionUi,
    stage: RwSignal<Stage>,
    list: RwSignal<Option<Result<EditionListDto, String>>>,
    error: RwSignal<Option<String>>,
) {
    let asked = StoredValue::new(0u32);
    Effect::new(move |_| {
        if !ui.open.get() {
            return;
        }
        let Some(target) = ui.target.get_untracked() else {
            return;
        };
        stage.set(Stage::List);
        error.set(None);
        list.set(None);
        let n = asked.get_value() + 1;
        asked.set_value(n);
        leptos::task::spawn_local(async move {
            let got = api::item_editions(target.item_id)
                .await
                .map_err(|e| crate::pages::error_text(&e));
            if asked.try_get_value() == Some(n) {
                let _ = list.try_set(Some(got));
            }
        });
    });
}

/// The picker dialog (Q12), mounted once on the item page.
#[component]
pub fn EditionDialog(ui: EditionUi, refresh: Callback<()>) -> impl IntoView {
    let i18n = use_i18n();
    let stage = RwSignal::new(Stage::List);
    let list = RwSignal::new(None::<Result<EditionListDto, String>>);
    let (format, language, text) = (
        RwSignal::new(String::new()),
        RwSignal::new(String::new()),
        RwSignal::new(String::new()),
    );
    let (busy, error) = (RwSignal::new(false), RwSignal::new(None::<String>));
    load_on_open(ui, stage, list, error);
    let toasts = ui::use_toasts();
    let i2 = i18n.clone();
    // the change itself; the dialog closes and the page reads the entry again
    let save = move |body: SetEditionDto| {
        let Some(target) = ui.target.get_untracked() else {
            return;
        };
        let cleared = body.edition.is_none() && body.source_id.is_none() && body.manual.is_none();
        busy.set(true);
        error.set(None);
        let i18n = i2.clone();
        leptos::task::spawn_local(async move {
            match api::set_edition(target.item_id, body).await {
                Ok(_) => {
                    let key = if cleared {
                        "edition-cleared"
                    } else {
                        "edition-saved"
                    };
                    toasts.push(i18n.t(key), None, ui::ToastVariant::Default);
                    let _ = ui.open.try_set(false);
                    // the page may be gone by now (DEC-870)
                    let _ = refresh.try_run(());
                }
                Err(e) => {
                    let _ = error.try_set(Some(crate::pages::error_text(&e)));
                }
            }
            let _ = busy.try_set(false);
        });
    };
    let save = StoredValue::new(save);
    // a pick while reading asks where to go on first (Q7)
    let choose = move |body: SetEditionDto, pages: Option<u32>| {
        let carry = ui.target.with_untracked(|t| {
            t.as_ref()
                .is_some_and(|t| t.reading && t.page.is_some_and(|p| p > 0))
        });
        if carry {
            stage.set(Stage::Carry(body, pages));
        } else {
            save.with_value(|s| s(body));
        }
    };
    let choose = StoredValue::new(choose);
    let title = Signal::derive({
        let i18n = i18n.clone();
        move || i18n.t("edition-dialog-title")
    });
    view! {
        <Dialog open=ui.open title=title close_label=i18n.t("dialog-close") return_to=EDITION_OPENER
            initial_focus="edition-filter-text" class="max-w-2xl">
            <div class="grid gap-4" data-testid="edition-dialog">
                {move || match stage.get() {
                    Stage::List => view! {
                        <EditionList ui=ui list=list filters=(format, language, text) busy=busy
                            choose=Callback::new(move |(b, p): (SetEditionDto, Option<u32>)| choose.with_value(|c| c(b, p)))
                            manual=Callback::new(move |()| stage.set(Stage::Manual))
                            none=Callback::new(move |()| save.with_value(|s| s(SetEditionDto::default())))/>
                    }.into_any(),
                    Stage::Manual => view! {
                        <ManualForm busy=busy back=Callback::new(move |()| stage.set(Stage::List))
                            done=Callback::new(move |(b, p): (SetEditionDto, Option<u32>)| choose.with_value(|c| c(b, p)))/>
                    }.into_any(),
                    Stage::Carry(body, pages) => view! {
                        <CarryOver ui=ui body=body pages=pages busy=busy
                            back=Callback::new(move |()| stage.set(Stage::List))
                            save=Callback::new(move |b: SetEditionDto| save.with_value(|s| s(b)))/>
                    }.into_any(),
                }}
                <p role="alert" class="text-sm text-destructive-text" data-testid="edition-error">{move || error.get()}</p>
            </div>
        </Dialog>
    }
}

/// The list with its filters, "Enter by hand" and "No specific edition".
#[component]
fn EditionList(
    ui: EditionUi,
    list: RwSignal<Option<Result<EditionListDto, String>>>,
    filters: (RwSignal<String>, RwSignal<String>, RwSignal<String>),
    busy: RwSignal<bool>,
    choose: Callback<(SetEditionDto, Option<u32>)>,
    manual: Callback<()>,
    none: Callback<()>,
) -> impl IntoView {
    let i18n = use_i18n();
    let (format, language, text) = filters;
    let all = i18n.t("edition-filter-all");
    let mut format_options = vec![SelectOption {
        value: String::new(),
        label: all.clone(),
    }];
    format_options.extend(FORMATS.iter().map(|f| SelectOption {
        value: (*f).to_string(),
        label: format_label(&i18n, f),
    }));
    let i2 = i18n.clone();
    let language_options = Signal::derive(move || {
        let mut codes: Vec<String> = list.with(|l| {
            l.as_ref()
                .and_then(|r| r.as_ref().ok())
                .map(|l| {
                    l.editions
                        .iter()
                        .filter_map(|e| e.language.clone())
                        .collect()
                })
                .unwrap_or_default()
        });
        codes.sort();
        codes.dedup();
        let mut out = vec![SelectOption {
            value: String::new(),
            label: all.clone(),
        }];
        out.extend(codes.into_iter().map(|c| SelectOption {
            label: language_label(&i2, &c),
            value: c,
        }));
        out
    });
    let work = ui
        .target
        .with_untracked(|t| t.as_ref().map(|t| t.work_title.clone()))
        .unwrap_or_default();
    let current = ui.target.with_untracked(|t| {
        t.as_ref()
            .and_then(|t| t.current.as_ref().and_then(|e| e.id.clone()))
    });
    let rows = move || {
        let i18n = use_i18n();
        list.with(|l| match l {
            None => view! { <p class="text-sm text-muted-foreground" aria-live="polite">{t("edition-loading")}</p> }.into_any(),
            Some(Err(e)) => view! { <p role="alert" class="text-sm text-destructive-text">{e.clone()}</p> }.into_any(),
            Some(Ok(l)) => {
                let shown: Vec<EditionDto> = filtered(&l.editions, &format.get(), &language.get(), &text.get())
                    .into_iter()
                    .cloned()
                    .collect();
                let source_error = l.error.clone().map(|e| i18n.t_args("edition-source-error", &[("error", e.into())]));
                let empty = shown.is_empty().then(|| view! { <p class="text-sm text-muted-foreground">{t("edition-none-found")}</p> });
                let items = shown.into_iter().map(|e| {
                    let line = summary(&i18n, &e, &work);
                    let mine = e.id.is_some() && e.id == current;
                    let (body, pages) = (pick(&e), e.pages);
                    let cover = e.cover_url.clone();
                    view! {
                        <li>
                            <button type="button" data-testid="edition-row" aria-current=mine.then_some("true")
                                disabled=move || busy.get()
                                class="flex w-full items-center gap-3 rounded-md border border-border p-2 text-left text-sm hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-60"
                                on:click=move |_| choose.run((body.clone(), pages))>
                                <span class="h-12 w-8 shrink-0 overflow-hidden rounded-sm bg-muted" aria-hidden="true">
                                    {cover.map(|src| view! { <img src=src alt="" loading="lazy" class="h-full w-full object-cover"/> })}
                                </span>
                                <span>{line}</span>
                            </button>
                        </li>
                    }
                }).collect_view();
                view! {
                    {source_error.map(|e| view! { <p class="text-sm text-muted-foreground">{e}</p> })}
                    {empty}
                    <ul class="grid max-h-[50vh] gap-2 overflow-y-auto" data-testid="edition-list">{items}</ul>
                }.into_any()
            }
        })
    };
    view! {
        <div class="grid gap-3 sm:grid-cols-3">
            <FormField id="edition-filter-format" label=t("edition-filter-format")>
                <Select id="edition-filter-format" value=format options=Signal::derive(move || format_options.clone())/>
            </FormField>
            <FormField id="edition-filter-language" label=t("edition-filter-language")>
                <Select id="edition-filter-language" value=language options=language_options/>
            </FormField>
            <FormField id="edition-filter-text" label=t("edition-filter-text")>
                <Input id="edition-filter-text" value=text autocomplete="off"/>
            </FormField>
        </div>
        {rows}
        <div class="flex flex-wrap gap-2">
            <Button variant=ButtonVariant::Outline disabled=busy on:click=move |_| manual.run(())>{t("edition-by-hand")}</Button>
            <Button variant=ButtonVariant::Outline disabled=busy on:click=move |_| none.run(())>{t("edition-no-specific")}</Button>
        </div>
        <p class="text-sm text-muted-foreground">{t("edition-audiobook")}</p>
    }
}

/// A typed year: four digits from 1000 to 2999.
fn parse_year(s: &str) -> Option<i32> {
    s.trim()
        .parse::<i32>()
        .ok()
        .filter(|y| (1000..=2999).contains(y))
}

/// "Enter by hand" (Q4): format, publisher, year, pages, ISBN.
#[component]
fn ManualForm(
    busy: RwSignal<bool>,
    back: Callback<()>,
    done: Callback<(SetEditionDto, Option<u32>)>,
) -> impl IntoView {
    let i18n = use_i18n();
    let format = RwSignal::new(FORMATS[0].to_string());
    let (publisher, year, pages, isbn) = (
        RwSignal::new(String::new()),
        RwSignal::new(String::new()),
        RwSignal::new(String::new()),
        RwSignal::new(String::new()),
    );
    let error = RwSignal::new(None::<String>);
    let options: Vec<SelectOption> = FORMATS
        .iter()
        .map(|f| SelectOption {
            value: (*f).to_string(),
            label: format_label(&i18n, f),
        })
        .collect();
    let i2 = i18n.clone();
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let y = year.get_untracked();
        let year = if y.trim().is_empty() {
            None
        } else if let Some(y) = parse_year(&y) {
            Some(y)
        } else {
            error.set(Some(i2.t("edition-error-year")));
            return;
        };
        let p = pages.get_untracked();
        let pages = if p.trim().is_empty() {
            None
        } else if let Some(p) = crate::log_form::parse_page_total(&p) {
            Some(p)
        } else {
            error.set(Some(i2.t("log-error-pages-total")));
            return;
        };
        error.set(None);
        let text = |s: RwSignal<String>| {
            Some(s.get_untracked().trim().to_string()).filter(|s| !s.is_empty())
        };
        let body = SetEditionDto {
            manual: Some(ManualEditionDto {
                format: Some(format.get_untracked()),
                publisher: text(publisher),
                year,
                pages,
                isbn: text(isbn),
            }),
            ..SetEditionDto::default()
        };
        done.run((body, pages));
    };
    view! {
        <form class="grid gap-3" novalidate on:submit=submit data-testid="edition-manual">
            <h3 class="text-sm font-semibold">{t("edition-manual-heading")}</h3>
            <div class="grid gap-3 sm:grid-cols-2">
                <FormField id="edition-manual-format" label=t("edition-manual-format")>
                    <Select id="edition-manual-format" value=format options=Signal::derive(move || options.clone())/>
                </FormField>
                <FormField id="edition-manual-publisher" label=t("edition-manual-publisher")>
                    <Input id="edition-manual-publisher" value=publisher autocomplete="off"/>
                </FormField>
                <FormField id="edition-manual-year" label=t("edition-manual-year")>
                    <Input id="edition-manual-year" value=year inputmode="numeric" autocomplete="off" class="w-24"/>
                </FormField>
                <FormField id="edition-manual-pages" label=t("edition-manual-pages")>
                    <Input id="edition-manual-pages" value=pages inputmode="numeric" autocomplete="off" class="w-24"/>
                </FormField>
                <FormField id="edition-manual-isbn" label=t("edition-manual-isbn")>
                    <Input id="edition-manual-isbn" value=isbn autocomplete="off"/>
                </FormField>
            </div>
            <p role="alert" class="text-sm text-destructive-text">{move || error.get()}</p>
            <div class="flex flex-wrap justify-end gap-2">
                <Button variant=ButtonVariant::Outline on:click=move |_| back.run(())>{t("edition-back")}</Button>
                <Button r#type="submit" loading=busy>{t("edition-save")}</Button>
            </div>
        </form>
    }
}

/// "You are on page 200 of 400 (50 %). Continue on page 300 of 600 in the new edition?"
/// (Q7): the page is editable; Save logs it in the new edition, where it reads no pages.
#[component]
fn CarryOver(
    ui: EditionUi,
    body: SetEditionDto,
    pages: Option<u32>,
    busy: RwSignal<bool>,
    back: Callback<()>,
    save: Callback<SetEditionDto>,
) -> impl IntoView {
    let i18n = use_i18n();
    let target = ui.target.get_untracked().unwrap_or_default();
    let page = target.page.unwrap_or(1);
    let at = match target.total {
        Some(total) => i18n.t_args(
            "edition-carry",
            &[
                ("page", page.into()),
                ("total", total.into()),
                ("percent", percent(page, total).into()),
            ],
        ),
        None => i18n.t_args("edition-carry-page", &[("page", page.into())]),
    };
    let value = RwSignal::new(carry_over(page, target.total, pages).to_string());
    let error = RwSignal::new(None::<String>);
    let of = pages.map(|p| i18n.t_args("edition-carry-of", &[("pages", p.into())]));
    let limit = pages.unwrap_or(100_000);
    let i2 = i18n.clone();
    let with_page = body.clone();
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        match value
            .get_untracked()
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|p| (1..=limit).contains(p))
        {
            Some(p) => {
                error.set(None);
                save.run(SetEditionDto {
                    continue_page: Some(p),
                    ..with_page.clone()
                });
            }
            None => error.set(Some(
                i2.t_args("edition-error-pages", &[("pages", limit.into())]),
            )),
        }
    };
    view! {
        <form class="grid gap-3" novalidate on:submit=submit data-testid="edition-carry">
            <p class="text-sm" data-testid="edition-carry-text">{at}</p>
            <div class="flex flex-wrap items-end gap-2">
                <FormField id="edition-carry-page" label=t("edition-carry-field")
                    error=Signal::derive(move || error.get())>
                    <Input id="edition-carry-page" value=value inputmode="numeric" autocomplete="off" class="w-24"/>
                </FormField>
                {of.map(|o| view! { <span class="pb-2 text-sm text-muted-foreground">{o}</span> })}
            </div>
            <div class="flex flex-wrap justify-end gap-2">
                <Button variant=ButtonVariant::Outline on:click=move |_| back.run(())>{t("edition-back")}</Button>
                <Button variant=ButtonVariant::Outline disabled=busy on:click=move |_| save.run(body.clone())>{t("edition-carry-skip")}</Button>
                <Button r#type="submit" loading=busy>{t("edition-save")}</Button>
            </div>
        </form>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn ed(format: &str) -> EditionDto {
        EditionDto {
            format: format.into(),
            ..EditionDto::default()
        }
    }

    /// The worked example (A0) and the design's example line (Q10).
    #[test]
    fn an_edition_reads_as_one_line() {
        let en = I18n::new("en", BTreeMap::new());
        let collectors = EditionDto {
            title: Some("A Court of Thorns and Roses".into()),
            edition_name: Some("Collector's Edition".into()),
            publishers: vec!["Bloomsbury YA".into()],
            year: Some(2019),
            pages: Some(433),
            ..ed("hardcover")
        };
        assert_eq!(
            summary(&en, &collectors, "A Court of Thorns and Roses"),
            "Collector's Edition, Hardcover, Bloomsbury YA 2019, 433 pages"
        );
        let hobbit = EditionDto {
            title: Some("Der Hobbit".into()),
            publishers: vec!["dtv".into()],
            year: Some(2012),
            pages: Some(383),
            ..ed("paperback")
        };
        assert_eq!(
            summary(&en, &hobbit, "The Hobbit"),
            "Der Hobbit, Paperback, dtv 2012, 383 pages"
        );
        assert_eq!(summary(&en, &ed("unknown"), "X"), "Unknown format");
        // a title that differs in punctuation only is the work's
        let fox = EditionDto {
            title: Some("Fantastic Mr. Fox".into()),
            publishers: vec!["Puffin".into()],
            year: Some(1988),
            pages: Some(96),
            ..ed("unknown")
        };
        assert_eq!(
            summary(&en, &fox, "Fantastic Mr Fox"),
            "Puffin 1988, 96 pages"
        );
        let de = I18n::new("de", BTreeMap::new());
        assert_eq!(
            summary(&de, &hobbit, "The Hobbit"),
            "Der Hobbit, Taschenbuch, dtv 2012, 383 Seiten"
        );
    }

    /// Q7: "You are on page 200 of 400 (50 %). Continue on page 300 of 600".
    #[test]
    fn the_page_carries_over_by_its_share_of_the_book() {
        assert_eq!(carry_over(200, Some(400), Some(600)), 300);
        assert_eq!(percent(200, 400), 50);
        // the worked example: page 200 of the work's 454 in the Collector's Edition's 433
        assert_eq!(carry_over(200, Some(454), Some(433)), 191);
        assert_eq!(carry_over(454, Some(454), Some(433)), 433);
        assert_eq!(
            carry_over(500, Some(454), Some(433)),
            433,
            "never past the end"
        );
        assert_eq!(carry_over(0, Some(454), Some(433)), 1);
        assert_eq!(carry_over(120, None, Some(433)), 120);
        assert_eq!(carry_over(500, None, Some(433)), 433);
        assert_eq!(carry_over(120, Some(300), None), 120);
        assert_eq!(percent(1, 0), 0);
    }

    #[test]
    fn the_filters_take_format_language_isbn_and_publisher() {
        let list = vec![
            EditionDto {
                isbn13: Some("9781547604173".into()),
                publishers: vec!["Bloomsbury YA".into()],
                language: Some("eng".into()),
                ..ed("hardcover")
            },
            EditionDto {
                publishers: vec!["dtv".into()],
                language: Some("ger".into()),
                ..ed("paperback")
            },
            ed("unknown"),
        ];
        let n = |f: &str, l: &str, t: &str| filtered(&list, f, l, t).len();
        assert_eq!(n("", "", ""), 3);
        assert_eq!(n("hardcover", "", ""), 1);
        assert_eq!(n("other", "", ""), 1, "unknown counts as other");
        assert_eq!(n("", "ger", ""), 1);
        assert_eq!(n("", "", "978-1-5476"), 1);
        assert_eq!(n("", "", "1547604173"), 1);
        assert_eq!(n("", "", "bloomsbury"), 1);
        assert_eq!(n("", "", "DTV"), 1);
        assert_eq!(n("", "", "penguin"), 0);
    }

    #[test]
    fn a_pick_names_a_stored_edition_by_id_and_a_listed_one_by_its_source_id() {
        let source = contracts::ExternalIdDto {
            namespace: "openlibrary".into(),
            value: "OL28352792M".into(),
        };
        let listed = EditionDto {
            source_id: Some(source.clone()),
            ..ed("hardcover")
        };
        assert_eq!(pick(&listed).source_id, Some(source.clone()));
        assert_eq!(pick(&listed).edition, None);
        let stored = EditionDto {
            id: Some("e1".into()),
            source_id: Some(source),
            ..ed("hardcover")
        };
        assert_eq!(pick(&stored).edition.as_deref(), Some("e1"));
        assert_eq!(pick(&stored).source_id, None);
    }
}
