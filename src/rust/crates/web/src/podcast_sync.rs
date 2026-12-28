//! Settings > Integrations, "Podcast sync (AntennaPod)" (#37, DEC-965): the server address
//! and user name to enter in AntennaPod (Settings > Synchronization > gpodder.net, custom
//! server), device passwords (shown once, revocable), the devices AntennaPod registered, and
//! what waits: feeds no podcast was found for ("Find it", "Ignore") and played episodes the
//! feed does not list ("Ignore"). Reads come from a server function, changes go to the REST
//! routes (DEC-327).

use contracts::podcast_sync::{DevicePasswordCreatedDto, DevicePasswordDto, PodcastSyncDto};
use leptos::prelude::*;
use ui::{
    Alert, AlertRole, AlertVariant, Button, ButtonSize, ButtonVariant, CopyField, FormField, Input,
    field_described_by,
};

use crate::api;
use crate::i18n::{t, use_i18n};
use crate::rest;

type Data = Resource<Result<PodcastSyncDto, ServerFnError>>;
type Said = RwSignal<Option<Result<String, String>>>;

#[component]
pub fn PodcastSync() -> impl IntoView {
    let data: Data = Resource::new(|| (), |()| api::podcast_sync());
    let events = crate::events::use_events();
    Effect::new(move |_| {
        if let Some((topic, _)) = events.0.get()
            && topic == "gpodder.synced"
        {
            data.refetch();
        }
    });
    crate::events::refresh_when_lagged(Callback::new(move |()| data.refetch()));
    let created = RwSignal::new(None::<DevicePasswordCreatedDto>);
    let outcome: Said = RwSignal::new(None);
    view! {
        <section class="grid gap-3" aria-labelledby="ps-h" data-testid="podcast-sync">
            <h2 id="ps-h" class="text-lg font-semibold">{t("podcast-sync-title")}</h2>
            <p class="-mt-2 text-sm text-muted-foreground">{t("podcast-sync-lead")}</p>
            <crate::settings::Outcome message=outcome/>
            {crate::settings::loaded(data, move |p: PodcastSyncDto| view! {
                <Card p=p data=data created=created outcome=outcome/>
            })}
        </section>
    }
}

#[component]
fn Card(
    p: PodcastSyncDto,
    data: Data,
    created: RwSignal<Option<DevicePasswordCreatedDto>>,
    outcome: Said,
) -> impl IntoView {
    let i18n = use_i18n();
    let server = p.server.clone();
    let username = p.username.clone();
    let counts = i18n.t_args(
        "podcast-sync-counts",
        &[
            ("subscribed", p.subscribed.into()),
            ("linked", p.linked.into()),
            ("logged", p.logged.into()),
        ],
    );
    let has_passwords = !p.passwords.is_empty();
    view! {
        <div class="grid gap-3 rounded-xl border border-border bg-card p-4 shadow-elevation-1"
            data-testid="ps-card">
            <ol class="ml-5 grid list-decimal gap-1 text-sm">
                <li>{t("podcast-sync-step-password")}</li>
                <li>{t("podcast-sync-step-open")}</li>
                <li>{t("podcast-sync-step-enter")}</li>
                <li>{t("podcast-sync-step-device")}</li>
            </ol>
            <div class="grid gap-2 sm:grid-cols-2">
                <div class="grid gap-1">
                    <label class="text-sm font-medium" for="ps-server">{t("podcast-sync-server")}</label>
                    <CopyField id="ps-server" value=Signal::derive(move || server.clone())
                        copy_label=t("settings-copy") copied_label=t("settings-copied")/>
                </div>
                <div class="grid gap-1">
                    <label class="text-sm font-medium" for="ps-user">{t("podcast-sync-username")}</label>
                    <CopyField id="ps-user" value=Signal::derive(move || username.clone())
                        copy_label=t("settings-copy") copied_label=t("settings-copied")/>
                </div>
            </div>
            {move || created.get().map(|c| view! { <Created c=c/> })}
            <NewPassword data=data created=created/>
            {has_passwords.then(|| view! {
                <div class="grid gap-2">
                    <h3 class="text-sm font-semibold">{t("podcast-sync-passwords")}</h3>
                    <ul class="grid gap-2" data-testid="ps-passwords">
                        {p.passwords.clone().into_iter().map(|pw| view! {
                            <PasswordRow pw=pw data=data created=created/>
                        }).collect_view()}
                    </ul>
                </div>
            })}
            <p class="text-sm" data-testid="ps-counts">{counts}</p>
            {(!p.devices.is_empty()).then(|| {
                let devices = p.devices.clone();
                view! {
                    <div class="grid gap-1">
                        <h3 class="text-sm font-semibold">{t("podcast-sync-devices")}</h3>
                        <ul class="grid gap-1 text-sm" data-testid="ps-devices">
                            {devices.into_iter().map(|d| {
                                let name = if d.caption.is_empty() { d.id.clone() } else { d.caption.clone() };
                                view! { <li>{name}</li> }
                            }).collect_view()}
                        </ul>
                    </div>
                }
            })}
            <Waiting p=p data=data outcome=outcome/>
        </div>
    }
}

#[component]
fn NewPassword(data: Data, created: RwSignal<Option<DevicePasswordCreatedDto>>) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let save = Action::new(move |(): &()| {
        let body = serde_json::json!({ "name": name.get_untracked() });
        let i18n = use_i18n();
        async move {
            match rest::call_dto::<DevicePasswordCreatedDto>(
                "POST",
                "/podcast-sync/passwords",
                Some(body),
            )
            .await
            {
                Ok(c) => {
                    name.set(String::new());
                    error.set(None);
                    created.set(c);
                    data.refetch();
                }
                Err(e) => {
                    let key = format!("podcast-sync-error-{}", e.code);
                    let text = i18n.t(&key);
                    error.set(Some(if text == key {
                        i18n.t("error-generic")
                    } else {
                        text
                    }));
                }
            }
        }
    });
    view! {
        <form class="flex flex-wrap items-end gap-2" data-testid="ps-new"
            on:submit=move |ev| { ev.prevent_default(); save.dispatch(()); }>
            <FormField id="ps-name" label=t("podcast-sync-device-name") description=t("podcast-sync-device-name-hint")>
                <Input id="ps-name" value=name placeholder=t("podcast-sync-device-name-placeholder") autocomplete="off"
                    described_by=field_described_by("ps-name")/>
            </FormField>
            <Button r#type="submit" loading=save.pending()>{t("podcast-sync-make-password")}</Button>
            {move || error.get().map(|m| view! {
                <Alert variant=AlertVariant::Destructive role=AlertRole::Alert>
                    <span data-testid="ps-error">{m}</span>
                </Alert>
            })}
        </form>
    }
}

/// The new password, once, with what to enter in AntennaPod.
#[component]
fn Created(c: DevicePasswordCreatedDto) -> impl IntoView {
    let i18n = use_i18n();
    let key = c.key.clone();
    let title = i18n.t_args(
        "podcast-sync-password-for",
        &[("name", c.password.name.clone().into())],
    );
    view! {
        <Alert variant=AlertVariant::Success role=AlertRole::Status title=title>
            <div class="grid gap-1">
                <label class="text-sm font-medium" for="ps-key">{t("podcast-sync-password")}</label>
                <CopyField id="ps-key" value=Signal::derive(move || key.clone())
                    copy_label=t("settings-copy") copied_label=t("settings-copied")
                    shown_once=t("podcast-sync-password-once")/>
            </div>
        </Alert>
    }
}

#[component]
fn PasswordRow(
    pw: DevicePasswordDto,
    data: Data,
    created: RwSignal<Option<DevicePasswordCreatedDto>>,
) -> impl IntoView {
    let i18n = use_i18n();
    let confirm = RwSignal::new(false);
    let id = StoredValue::new(pw.id.clone());
    let revoke = Action::new(move |(): &()| {
        let path = format!("/podcast-sync/passwords/{}", id.get_value());
        async move {
            let _ = rest::send("DELETE", &path, None).await;
            created.set(None);
            data.refetch();
        }
    });
    let used = pw.last_used_at.as_deref().map_or_else(
        || t("podcast-sync-never-used"),
        |at| {
            i18n.t_args(
                "podcast-sync-last-used",
                &[("when", i18n.datetime(at).into())],
            )
        },
    );
    let title = i18n.t_args(
        "podcast-sync-revoke-title",
        &[("name", pw.name.clone().into())],
    );
    view! {
        <li class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border px-3 py-2">
            <span class="min-w-0">
                <span class="block break-words text-sm font-medium">{pw.name.clone()}</span>
                <span class="block text-xs text-muted-foreground">{used}</span>
            </span>
            <Button size=ButtonSize::Sm variant=ButtonVariant::Ghost on:click=move |_| confirm.set(true)>
                {t("podcast-sync-revoke")}</Button>
            <crate::admin::ConfirmDialog open=confirm title=title
                body=t("podcast-sync-revoke-body") confirm=t("podcast-sync-revoke")
                on_confirm=Callback::new(move |()| { revoke.dispatch(()); })/>
        </li>
    }
}

type Post = Action<(String, String), ()>;

#[component]
fn Waiting(p: PodcastSyncDto, data: Data, outcome: Said) -> impl IntoView {
    let post: Post = Action::new(move |(path, source): &(String, String)| {
        let (path, body) = (path.clone(), serde_json::json!({ "source_id": source }));
        let i18n = use_i18n();
        async move {
            if let Err(e) = rest::send("POST", &path, Some(body)).await {
                outcome.set(Some(Err(crate::settings::admin_error_with(&i18n, &e))));
            }
            data.refetch();
        }
    });
    let feeds = p.waiting_feeds.clone();
    let episodes = p.waiting_episodes.clone();
    view! {
        {(!feeds.is_empty()).then(|| view! {
            <div class="grid gap-2">
                <h3 class="text-sm font-semibold">{use_i18n().t_args("podcast-sync-waiting-feeds", &[("count", feeds.len().into())])}</h3>
                <p class="text-xs text-muted-foreground">{t("podcast-sync-waiting-feeds-lead")}</p>
                <ul class="grid gap-2" data-testid="ps-waiting-feeds">
                    {feeds.clone().into_iter().map(|f| view! { <FeedRow url=f post=post data=data outcome=outcome/> }).collect_view()}
                </ul>
            </div>
        })}
        {(!episodes.is_empty()).then(|| view! {
            <div class="grid gap-2">
                <h3 class="text-sm font-semibold">{use_i18n().t_args("podcast-sync-waiting-episodes", &[("count", episodes.len().into())])}</h3>
                <p class="text-xs text-muted-foreground">{t("podcast-sync-waiting-episodes-lead")}</p>
                <ul class="grid gap-2" data-testid="ps-waiting-episodes">
                    {episodes.clone().into_iter().map(|e| {
                        let url = e.episode_url.clone();
                        view! {
                            <li class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border px-3 py-2">
                                <span class="min-w-0 break-all text-sm">{e.episode_url.clone()}</span>
                                <Button size=ButtonSize::Sm variant=ButtonVariant::Ghost
                                    on:click=move |_| { post.dispatch(("/podcast-sync/episodes/ignore".into(), url.clone())); }>
                                    {t("connections-ignore")}</Button>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            </div>
        })}
    }
}

#[component]
fn FeedRow(url: String, post: Post, data: Data, outcome: Said) -> impl IntoView {
    let i18n = use_i18n();
    let matching = expect_context::<crate::palette::PaletteScope>().0;
    let open = expect_context::<crate::palette::PaletteOpen>().0;
    let source = StoredValue::new(url.clone());
    let find_label = i18n.t_args("imports-find-named", &[("title", url.clone().into())]);
    let i18n_done = StoredValue::new(use_i18n());
    let find = move |_| {
        let i18n = i18n_done.get_value();
        matching.set(Some(crate::palette::PaletteTarget::Match(
            crate::palette::MatchTarget {
                path: "/podcast-sync/feeds/match".into(),
                source_id: source.get_value(),
                title: String::new(),
                done: Callback::new(move |err: Option<String>| {
                    outcome.set(Some(err.map_or_else(|| Ok(i18n.t("imports-matched")), Err)));
                    data.refetch();
                }),
            },
        )));
        open.set(true);
    };
    view! {
        <li class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border px-3 py-2">
            <span class="min-w-0 break-all text-sm">{url.clone()}</span>
            <span class="flex flex-wrap gap-2">
                <Button size=ButtonSize::Sm variant=ButtonVariant::Outline attr:aria-label=find_label
                    on:click=find>{t("imports-find")}</Button>
                <Button size=ButtonSize::Sm variant=ButtonVariant::Ghost
                    on:click=move |_| { post.dispatch(("/podcast-sync/feeds/ignore".into(), source.get_value())); }>
                    {t("connections-ignore")}</Button>
            </span>
        </li>
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_password_error_has_words() {
        let i = crate::i18n::I18n::new("en", std::collections::BTreeMap::new());
        for code in ["too_many_passwords", "invalid"] {
            let key = format!("podcast-sync-error-{code}");
            assert_ne!(i.t(&key), key, "{code}");
        }
    }
}
