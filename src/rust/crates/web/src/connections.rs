//! Settings > Integrations, "Connected servers" (package F: #36 Audiobookshelf, #42 Jellyfin;
//! design integrations-1.2 Q3, Q6, Q10). A person connects their own server with its address
//! and a key; the key is tested with one read before it is saved and never shown again. Each
//! connection is a card with its last sync, "Sync now", "Pause", "Bring in your history" (a
//! dry run on the imports page) and "Remove", and its waiting list: books the server knows
//! and this app does not, with "Find it" (the search palette, prefilled), "Add by hand" and
//! "Ignore". Problems are named by category, never with text the server sent (review F-6).
//! Reads come from a server function, changes go to the REST routes (DEC-327).

use contracts::connections::{ConnectionCreatedDto, ConnectionDto, WaitingDto};
use leptos::prelude::*;
use ui::{
    Alert, AlertRole, AlertVariant, Button, ButtonLink, ButtonSize, ButtonVariant, FormField,
    Input, Select, SelectOption, StatusDot, StatusState, field_described_by,
};

use crate::api;
use crate::i18n::{t, use_i18n};
use crate::rest;

type Data = Resource<Result<Vec<ConnectionDto>, ServerFnError>>;

/// The name people know a server by.
#[must_use]
pub fn kind_name(kind: &str) -> &'static str {
    match kind {
        "jellyfin" => "Jellyfin",
        _ => "Audiobookshelf",
    }
}

/// The text of a problem code (`connections-problem-<code>`), with the host the operator
/// would list for `address_private`; an unknown code is the generic error.
#[must_use]
pub fn problem_text(i: &crate::i18n::I18n, code: &str, host: &str) -> String {
    let key = format!("connections-problem-{code}");
    let text = i.t_args(&key, &[("host", host.to_string().into())]);
    if text == key {
        i.t("error-generic")
    } else {
        text
    }
}

#[component]
pub fn ConnectedServers() -> impl IntoView {
    let data: Data = Resource::new(|| (), |()| api::connections());
    let events = crate::events::use_events();
    Effect::new(move |_| {
        if let Some((topic, _)) = events.0.get()
            && topic == "connection.synced"
        {
            data.refetch();
        }
    });
    crate::events::refresh_when_lagged(Callback::new(move |()| data.refetch()));
    let open = RwSignal::new(false);
    let created = RwSignal::new(None::<ConnectionCreatedDto>);
    // kept here: a refetch draws the cards anew
    let outcome = RwSignal::new(None::<Result<String, String>>);
    view! {
        <section class="grid gap-3" aria-labelledby="cs-h" data-testid="connected-servers">
            <h2 id="cs-h" class="text-lg font-semibold">{t("connections-title")}</h2>
            <p class="-mt-2 text-sm text-muted-foreground">{t("connections-lead")}</p>
            <Show when=move || !open.get()>
                <Button variant=ButtonVariant::Outline class="w-fit"
                    on:click=move |_| { created.set(None); open.set(true); }>{t("connections-connect")}</Button>
            </Show>
            <Show when=move || open.get()>
                <ConnectForm open=open created=created data=data/>
            </Show>
            {move || created.get().map(|c| view! { <Created c=c/> })}
            <crate::settings::Outcome message=outcome/>
            {crate::settings::loaded(data, move |list: Vec<ConnectionDto>| view! {
                <ul class="grid gap-3" aria-label=t("connections-list")>
                    {list.into_iter().map(|c| view! { <ConnectionCard c=c data=data outcome=outcome/> }).collect_view()}
                </ul>
            })}
        </section>
    }
}

#[component]
fn ConnectForm(
    open: RwSignal<bool>,
    created: RwSignal<Option<ConnectionCreatedDto>>,
    data: Data,
) -> impl IntoView {
    let kind = RwSignal::new("audiobookshelf".to_string());
    let url = RwSignal::new(String::new());
    let key = RwSignal::new(String::new());
    let user = RwSignal::new(String::new());
    let error = RwSignal::new(None::<(String, String)>);
    let jellyfin = Signal::derive(move || kind.get() == "jellyfin");
    let save = Action::new(move |(): &()| {
        let body = serde_json::json!({
            "kind": kind.get_untracked(),
            "base_url": url.get_untracked(),
            "key": key.get_untracked(),
            "user": (kind.get_untracked() == "jellyfin").then(|| user.get_untracked()),
        });
        async move {
            match rest::call_dto::<ConnectionCreatedDto>("POST", "/connections", Some(body)).await {
                Ok(c) => {
                    key.set(String::new());
                    error.set(None);
                    created.set(c);
                    open.set(false);
                    data.refetch();
                }
                Err(e) => {
                    let field = e.field.clone().unwrap_or_default();
                    let code = if e.code == "invalid" {
                        format!("invalid-{field}")
                    } else {
                        e.code
                    };
                    error.set(Some((code, e.message)));
                }
            }
        }
    });
    let options = Signal::derive(|| {
        vec![
            SelectOption {
                value: "audiobookshelf".into(),
                label: "Audiobookshelf".into(),
            },
            SelectOption {
                value: "jellyfin".into(),
                label: "Jellyfin".into(),
            },
        ]
    });
    let message = Signal::derive(move || {
        error
            .get()
            .map(|(code, host)| problem_text(&use_i18n(), &code, &host))
    });
    view! {
        <form class="grid max-w-xl gap-3 rounded-xl border border-primary p-4" data-testid="cs-form"
            on:submit=move |ev| { ev.prevent_default(); save.dispatch(()); }>
            <h3 class="font-semibold">{t("connections-connect")}</h3>
            <FormField id="cs-kind" label=t("connections-kind")>
                <Select id="cs-kind" value=kind options=options/>
            </FormField>
            <FormField id="cs-url" label=t("connections-url") description=t("connections-url-hint")>
                <Input id="cs-url" value=url placeholder=t("connections-url-placeholder") autocomplete="url"
                    described_by=field_described_by("cs-url")/>
            </FormField>
            <FormField id="cs-key" label=t("connections-key")
                description=Signal::derive(move || if jellyfin.get() { t("connections-key-hint-jellyfin") } else { t("connections-key-hint") })>
                <Input id="cs-key" value=key r#type="password" autocomplete="off"
                    described_by=field_described_by("cs-key")/>
            </FormField>
            <Show when=move || jellyfin.get()>
                <FormField id="cs-user" label=t("connections-user") description=t("connections-user-hint")>
                    <Input id="cs-user" value=user autocomplete="off" described_by=field_described_by("cs-user")/>
                </FormField>
            </Show>
            <p class="text-xs text-muted-foreground">{t("connections-stored")}</p>
            {move || message.get().map(|m| view! {
                <Alert variant=AlertVariant::Destructive role=AlertRole::Alert title=t("connections-refused")>
                    <span data-testid="cs-error">{m}</span>
                </Alert>
            })}
            <div class="flex flex-wrap gap-2">
                <Button r#type="submit" loading=save.pending()>{t("connections-test-save")}</Button>
                <Button variant=ButtonVariant::Ghost on:click=move |_| open.set(false)>{t("integrations-cancel")}</Button>
            </div>
        </form>
    }
}

/// What the test read found, and the offer to bring in the history.
#[component]
fn Created(c: ConnectionCreatedDto) -> impl IntoView {
    let i18n = use_i18n();
    let text = if c.connection.kind == "jellyfin" {
        i18n.t_args(
            "connections-found-jellyfin",
            &[("played", c.in_progress.into())],
        )
    } else {
        i18n.t_args(
            "connections-found",
            &[
                ("libraries", c.libraries.into()),
                ("progress", c.in_progress.into()),
                ("finished", c.finished.into()),
            ],
        )
    };
    view! {
        <Alert variant=AlertVariant::Success role=AlertRole::Status title=t("connections-saved")>
            <p data-testid="cs-found">{text}</p>
            <p class="mt-1">{t("connections-history-offer")}</p>
        </Alert>
    }
}

fn state_of(c: &ConnectionDto) -> (StatusState, String) {
    match (c.state.as_str(), c.last_error.as_deref()) {
        ("paused", _) => (StatusState::Off, t("connections-paused")),
        ("refused", _) => (StatusState::Bad, t("connections-state-refused")),
        (_, Some(_)) => (StatusState::Warn, t("connections-failing")),
        _ => (StatusState::Ok, t("connections-working")),
    }
}

#[component]
fn ConnectionCard(
    c: ConnectionDto,
    data: Data,
    outcome: RwSignal<Option<Result<String, String>>>,
) -> impl IntoView {
    let i18n = use_i18n();
    let id = StoredValue::new(c.id.clone());
    let confirm = RwSignal::new(false);
    let post = Action::new(move |(path, body): &(String, Option<serde_json::Value>)| {
        let (path, body) = (path.clone(), body.clone());
        let i18n = use_i18n();
        async move {
            let r = rest::send("POST", &path, body).await;
            if let Err(e) = r {
                let text = problem_text(&i18n, &crate::api::error_code(&e), "");
                let text = if text == i18n.t("error-generic") {
                    crate::settings::admin_error_with(&i18n, &e)
                } else {
                    text
                };
                outcome.set(Some(Err(text)));
            }
            data.refetch();
        }
    });
    let history = Action::new(move |(): &()| {
        let path = format!("/connections/{}/history", id.get_value());
        let i18n = use_i18n();
        async move {
            match rest::call_dto::<serde_json::Value>("POST", &path, None).await {
                Ok(_) => outcome.set(Some(Ok(i18n.t("connections-history-started")))),
                Err(e) => outcome.set(Some(Err(problem_text(&i18n, &e.code, &e.message)))),
            }
            data.refetch();
        }
    });
    let remove = Action::new(move |(): &()| {
        let path = format!("/connections/{}", id.get_value());
        async move {
            let _ = rest::send("DELETE", &path, None).await;
            data.refetch();
        }
    });
    let (dot, words) = state_of(&c);
    let name = kind_name(&c.kind);
    let last = c.last_sync_at.as_deref().map_or_else(
        || t("connections-never-synced"),
        |at| {
            i18n.t_args(
                "connections-last-sync",
                &[
                    ("when", i18n.datetime(at).into()),
                    ("count", c.last_recorded.into()),
                ],
            )
        },
    );
    let problem = c
        .last_error
        .as_deref()
        .map(|code| problem_text(&i18n, code, ""));
    let paused = c.state == "paused";
    let active = c.state == "active";
    let polled = c.polled;
    let title_named = i18n.t_args("connections-remove-title", &[("name", name.into())]);
    view! {
        <li class="grid gap-3 rounded-xl border border-border bg-card p-4 shadow-elevation-1"
            data-testid=format!("cs-card-{}", c.kind)>
            <div class="flex flex-wrap items-start justify-between gap-2">
                <div class="min-w-0">
                    <h3 class="font-semibold">{name}</h3>
                    <p class="break-all text-sm text-muted-foreground">{c.base_url.clone()}
                        {c.remote_user.clone().map(|u| format!(" ({u})"))}</p>
                </div>
                <StatusDot state=dot label=words/>
            </div>
            {polled.then(|| view! { <p class="text-sm" data-testid="cs-last">{last}</p> })}
            {c.last_title.clone().map(|title| view! {
                <p class="text-sm text-muted-foreground">{use_i18n().t_args("connections-last-title", &[("title", title.into())])}</p>
            })}
            {problem.map(|p| view! { <p class="text-sm text-destructive" data-testid="cs-problem">{p}</p> })}
            <div class="flex flex-wrap gap-2">
                {(polled && active).then(|| view! {
                    <Button size=ButtonSize::Sm variant=ButtonVariant::Outline loading=post.pending()
                        on:click=move |_| { post.dispatch((format!("/connections/{}/sync", id.get_value()), None)); }>
                        {t("connections-sync-now")}</Button>
                })}
                {(polled && c.state != "refused").then(|| view! {
                    <Button size=ButtonSize::Sm variant=ButtonVariant::Outline
                        on:click=move |_| { post.dispatch((format!("/connections/{}/pause", id.get_value()), Some(serde_json::json!({"paused": !paused})))); }>
                        {if paused { t("connections-resume") } else { t("connections-pause") }}</Button>
                })}
                <Button size=ButtonSize::Sm variant=ButtonVariant::Outline loading=history.pending()
                    on:click=move |_| { history.dispatch(()); }>{t("connections-history")}</Button>
                {c.history_import.clone().map(|_| view! {
                    <ButtonLink href="/settings/imports" size=ButtonSize::Sm variant=ButtonVariant::Ghost>
                        {t("connections-history-open")}</ButtonLink>
                })}
                <Button size=ButtonSize::Sm variant=ButtonVariant::Ghost on:click=move |_| confirm.set(true)>
                    {t("connections-remove")}</Button>
            </div>
            {(!c.waiting.is_empty()).then(|| {
                let rows = c.waiting.clone();
                view! {
                    <div class="grid gap-2">
                        <h4 class="text-sm font-semibold">{use_i18n().t_args("connections-waiting", &[("count", rows.len().into())])}</h4>
                        <p class="text-xs text-muted-foreground">{t("connections-waiting-lead")}</p>
                        <ul class="grid gap-2" data-testid="cs-waiting">
                            {rows.into_iter().map(|w| view! { <WaitingRow w=w id=id post=post outcome=outcome data=data/> }).collect_view()}
                        </ul>
                    </div>
                }
            })}
            <crate::admin::ConfirmDialog open=confirm title=title_named
                body=t("connections-remove-body") confirm=t("connections-remove")
                on_confirm=Callback::new(move |()| { remove.dispatch(()); })/>
        </li>
    }
}

type Post = Action<(String, Option<serde_json::Value>), ()>;

#[component]
fn WaitingRow(
    w: WaitingDto,
    id: StoredValue<String>,
    post: Post,
    outcome: RwSignal<Option<Result<String, String>>>,
    data: Data,
) -> impl IntoView {
    let i18n = use_i18n();
    let matching = expect_context::<crate::palette::PaletteScope>().0;
    let open = expect_context::<crate::palette::PaletteOpen>().0;
    let remote = StoredValue::new(w.remote_id.clone());
    let title = w.title.clone();
    let mut meta = w.authors.join(", ");
    if let Some(y) = w.year {
        if !meta.is_empty() {
            meta.push_str(", ");
        }
        meta.push_str(&y.to_string());
    }
    let find_label = i18n.t_args("imports-find-named", &[("title", title.clone().into())]);
    let i18n_done = StoredValue::new(use_i18n());
    let find = move |_| {
        let i18n = i18n_done.get_value();
        matching.set(Some(crate::palette::PaletteTarget::Match(
            crate::palette::MatchTarget {
                path: format!("/connections/{}/waiting/match", id.get_value()),
                source_id: remote.get_value(),
                title: title.clone(),
                done: Callback::new(move |err: Option<String>| {
                    outcome.set(Some(err.map_or_else(|| Ok(i18n.t("imports-matched")), Err)));
                    data.refetch();
                }),
            },
        )));
        open.set(true);
    };
    let body = move || Some(serde_json::json!({"source_id": remote.get_value()}));
    view! {
        <li class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border px-3 py-2">
            <span class="min-w-0">
                <span class="block break-words text-sm font-medium">{w.title.clone()}</span>
                <span class="block text-xs text-muted-foreground">{meta}</span>
            </span>
            <span class="flex flex-wrap gap-2">
                <Button size=ButtonSize::Sm variant=ButtonVariant::Outline attr:aria-label=find_label
                    on:click=find>{t("imports-find")}</Button>
                <Button size=ButtonSize::Sm variant=ButtonVariant::Outline
                    on:click=move |_| { post.dispatch((format!("/connections/{}/waiting/add", id.get_value()), body())); }>
                    {t("connections-add-by-hand")}</Button>
                <Button size=ButtonSize::Sm variant=ButtonVariant::Ghost
                    on:click=move |_| { post.dispatch((format!("/connections/{}/waiting/ignore", id.get_value()), body())); }>
                    {t("connections-ignore")}</Button>
            </span>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_problem_code_has_words() {
        let i = crate::i18n::I18n::new("en", std::collections::BTreeMap::new());
        for code in [
            "address_invalid",
            "address_private",
            "unreachable",
            "redirected",
            "key_refused",
            "not_server",
            "user_unknown",
            "server_error",
            "secret_locked",
            "invalid-key",
            "invalid-user",
            "too_many_connections",
        ] {
            let text = problem_text(&i, code, "abs.lan:13378");
            assert_ne!(text, i.t("error-generic"), "{code}");
        }
        assert!(problem_text(&i, "address_private", "abs.lan:13378").contains("abs.lan:13378"));
        assert_eq!(problem_text(&i, "nonsense", ""), i.t("error-generic"));
    }
}
