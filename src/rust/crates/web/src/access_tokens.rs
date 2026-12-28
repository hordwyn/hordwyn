//! Settings > Integrations, "Access tokens" (#38): named keys for scripts, dashboards and
//! apps, sent as `Authorization: Bearer` on the REST API. Making one asks for a fresh proof
//! (a token is a credential); its value is shown once; each row says when it was last used
//! and revokes it. Reads come from a server function, changes go to the REST routes
//! (DEC-327).

use contracts::access_tokens::{AccessTokenCreatedDto, AccessTokenDto};
use leptos::prelude::*;
use ui::{
    Alert, AlertRole, AlertVariant, Button, ButtonSize, ButtonVariant, CopyField, FormField, Input,
    Select, SelectOption, field_described_by,
};

use crate::api;
use crate::i18n::{t, use_i18n};
use crate::reauth::{gated, use_reauth};
use crate::rest;

type Data = Resource<Result<Vec<AccessTokenDto>, ServerFnError>>;

#[component]
pub fn AccessTokens() -> impl IntoView {
    let data: Data = Resource::new(|| (), |()| api::access_tokens());
    let created = RwSignal::new(None::<AccessTokenCreatedDto>);
    view! {
        <section class="grid gap-3" aria-labelledby="at-h" data-testid="access-tokens">
            <h2 id="at-h" class="text-lg font-semibold">{t("access-tokens-title")}</h2>
            <p class="-mt-2 text-sm text-muted-foreground">{t("access-tokens-lead")}</p>
            <div class="grid gap-3 rounded-xl border border-border bg-card p-4 shadow-elevation-1">
                {move || created.get().map(|c| view! { <Created c=c/> })}
                <NewToken data=data created=created/>
                {crate::settings::loaded(data, move |list: Vec<AccessTokenDto>| {
                    (!list.is_empty()).then(|| view! {
                        <div class="grid gap-2">
                            <h3 class="text-sm font-semibold">{t("access-tokens-list")}</h3>
                            <ul class="grid gap-2" data-testid="at-list">
                                {list.into_iter().map(|tk| view! {
                                    <TokenRow tk=tk data=data created=created/>
                                }).collect_view()}
                            </ul>
                        </div>
                    })
                })}
            </div>
        </section>
    }
}

#[component]
fn NewToken(data: Data, created: RwSignal<Option<AccessTokenCreatedDto>>) -> impl IntoView {
    let i18n = use_i18n();
    let reauth = use_reauth();
    let name = RwSignal::new(String::new());
    let scope = RwSignal::new("read".to_string());
    let expiry = RwSignal::new("never".to_string());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let scopes = vec![
        SelectOption {
            value: "read".into(),
            label: i18n.t("access-tokens-read"),
        },
        SelectOption {
            value: "write".into(),
            label: i18n.t("access-tokens-write"),
        },
    ];
    let expiries: Vec<SelectOption> = ["never", "30", "90", "365"]
        .iter()
        .map(|v| SelectOption {
            value: (*v).into(),
            label: i18n.t(&format!("access-tokens-expires-{v}")),
        })
        .collect();
    let save = move || {
        let body = serde_json::json!({
            "name": name.get_untracked(),
            "write": scope.get_untracked() == "write",
            "expires_in_days": expiry.get_untracked().parse::<u32>().ok(),
        });
        let call = move || {
            let body = body.clone();
            async move {
                rest::call::<AccessTokenCreatedDto>("POST", "/access-tokens", Some(body)).await
            }
        };
        gated(
            reauth,
            busy,
            call,
            Callback::new(
                move |r: Result<Option<AccessTokenCreatedDto>, String>| match r {
                    Ok(c) => {
                        name.set(String::new());
                        error.set(None);
                        created.set(c);
                        data.refetch();
                    }
                    Err(e) => error.set(Some(e)),
                },
            ),
        );
    };
    view! {
        <form class="grid gap-2" data-testid="at-new"
            on:submit=move |ev| { ev.prevent_default(); save(); }>
            <div class="flex flex-wrap items-end gap-2">
                <FormField id="at-name" label=t("access-tokens-name") description=t("access-tokens-name-hint")>
                    <Input id="at-name" value=name placeholder=t("access-tokens-name-placeholder") autocomplete="off"
                        described_by=field_described_by("at-name")/>
                </FormField>
                <FormField id="at-scope" label=t("access-tokens-scope")>
                    <Select id="at-scope" value=scope options=Signal::derive(move || scopes.clone())/>
                </FormField>
                <FormField id="at-expiry" label=t("access-tokens-expiry")>
                    <Select id="at-expiry" value=expiry options=Signal::derive(move || expiries.clone())/>
                </FormField>
            </div>
            <Button class="w-fit" r#type="submit" loading=busy>{t("access-tokens-make")}</Button>
            {move || error.get().map(|m| view! {
                <Alert variant=AlertVariant::Destructive role=AlertRole::Alert>
                    <span data-testid="at-error">{m}</span>
                </Alert>
            })}
        </form>
    }
}

/// The new token, once.
#[component]
fn Created(c: AccessTokenCreatedDto) -> impl IntoView {
    let i18n = use_i18n();
    let value = c.value.clone();
    let title = i18n.t_args(
        "access-tokens-created",
        &[("name", c.token.name.clone().into())],
    );
    view! {
        <Alert variant=AlertVariant::Success role=AlertRole::Status title=title>
            <div class="grid gap-1" data-testid="at-created">
                <label class="text-sm font-medium" for="at-value">{t("access-tokens-value")}</label>
                <CopyField id="at-value" value=Signal::derive(move || value.clone())
                    copy_label=t("settings-copy") copied_label=t("settings-copied")
                    shown_once=t("access-tokens-once")/>
            </div>
        </Alert>
    }
}

#[component]
fn TokenRow(
    tk: AccessTokenDto,
    data: Data,
    created: RwSignal<Option<AccessTokenCreatedDto>>,
) -> impl IntoView {
    let i18n = use_i18n();
    let confirm = RwSignal::new(false);
    let id = StoredValue::new(tk.id.clone());
    let revoke = Action::new(move |(): &()| {
        let path = format!("/access-tokens/{}", id.get_value());
        async move {
            let _ = rest::send("DELETE", &path, None).await;
            created.set(None);
            data.refetch();
        }
    });
    let mut facts = vec![
        if tk.write {
            i18n.t("access-tokens-write")
        } else {
            i18n.t("access-tokens-read")
        },
        i18n.t_args(
            "access-tokens-made",
            &[("when", i18n.datetime(&tk.created_at).into())],
        ),
        tk.last_used_at.as_deref().map_or_else(
            || i18n.t("access-tokens-never-used"),
            |at| {
                i18n.t_args(
                    "access-tokens-last-used",
                    &[("when", i18n.datetime(at).into())],
                )
            },
        ),
    ];
    if let Some(at) = tk.expires_at.as_deref() {
        facts.push(i18n.t_args(
            "access-tokens-expires",
            &[("when", i18n.datetime(at).into())],
        ));
    }
    let title = i18n.t_args(
        "access-tokens-revoke-title",
        &[("name", tk.name.clone().into())],
    );
    let hint = format!("pat_{}...", tk.hint);
    view! {
        <li class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border px-3 py-2"
            data-testid="at-row">
            <span class="min-w-0">
                <span class="block break-words text-sm font-medium">{tk.name.clone()}
                    " "<code class="text-xs text-muted-foreground">{hint}</code></span>
                <span class="block text-xs text-muted-foreground">{facts.join(" \u{b7} ")}</span>
            </span>
            <Button size=ButtonSize::Sm variant=ButtonVariant::Ghost on:click=move |_| confirm.set(true)>
                {t("access-tokens-revoke")}</Button>
            <crate::admin::ConfirmDialog open=confirm title=title
                body=t("access-tokens-revoke-body") confirm=t("access-tokens-revoke")
                on_confirm=Callback::new(move |()| { revoke.dispatch(()); })/>
        </li>
    }
}
