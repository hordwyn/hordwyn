//! Sharing helpers (D-9): error texts of the sharing actions, absolute links people copy and
//! send, and the per-user privacy switch (Settings > Privacy, and its copy on the invite
//! dialog). The People and Lists pages are `people` and `lists`.

use leptos::prelude::*;
use ui::Label;

use crate::api;
use crate::i18n::t;

/// Error text for sharing actions (`sharing-error-<code>`).
pub(crate) fn share_error(e: &ServerFnError) -> String {
    let key = format!("sharing-error-{}", api::error_code(e));
    let text = t(&key);
    if text == key {
        t("error-generic")
    } else {
        text
    }
}

/// Absolute URL of an app path, for links people copy and send.
pub(crate) fn absolute(path: &str) -> String {
    #[cfg(feature = "hydrate")]
    if let Some(origin) = web_sys::window().and_then(|w| w.location().origin().ok()) {
        return format!("{origin}{path}");
    }
    path.to_string()
}
/// Per-user privacy: whether linked participants see the sessions you log (Settings >
/// Privacy).
#[component]
pub(crate) fn Privacy() -> impl IntoView {
    let user = expect_context::<crate::app::UserResource>();
    let on = RwSignal::new(true);
    let message = RwSignal::new(None::<Result<String, String>>);
    Effect::new(move |_| {
        if let Some(Ok(Some(u))) = user.get() {
            on.set(u.share_sessions);
        }
    });
    // The switch shows the new value while it is saved and is disabled meanwhile; it says
    // when the server has it, and a failed save puts the switch back and says so (DEC-848):
    // never a value on screen that the server does not have.
    let i18n = crate::i18n::use_i18n();
    let save = Action::new(move |v: &bool| {
        let v = *v;
        let i18n = i18n.clone();
        async move {
            if let Ok(u) = api::set_privacy(v).await {
                let _ = on.try_set(u.share_sessions);
                let _ = message.try_set(Some(Ok(i18n.t("privacy-saved"))));
                user.refetch();
            } else {
                let _ = on.try_set(!v);
                let _ = message.try_set(Some(Err(i18n.t("privacy-save-failed"))));
            }
        }
    });
    view! {
        <section class="max-w-md" aria-labelledby="privacy-title">
            <h2 id="privacy-title" class="mb-2 font-medium">{t("privacy-title")}</h2>
            <div class="flex items-center gap-3">
                <input id="share-sessions" type="checkbox" class="size-4 rounded border-input accent-primary"
                    prop:checked=move || on.get()
                    prop:disabled=move || save.pending().get()
                    on:change=move |ev| { let v = event_target_checked(&ev); on.set(v); message.set(None); save.dispatch(v); }/>
                <Label r#for="share-sessions">{t("privacy-share-sessions")}</Label>
            </div>
            <div class="mt-3"><crate::settings::Outcome message=message/></div>
        </section>
    }
}

/// The choices of how sessions of linked people arrive (#19, design Q4); with `default`, a
/// first choice that follows Settings > Privacy (its label names what that is now).
pub(crate) fn receive_options(
    i18n: &crate::i18n::I18n,
    default: Option<&str>,
) -> Vec<ui::SelectOption> {
    let word = |w: &str| i18n.t(&format!("sharing-receive-{w}"));
    let mut out = Vec::new();
    if let Some(d) = default {
        out.push(ui::SelectOption {
            value: String::new(),
            label: i18n.t_args("sharing-receive-default", &[("choice", word(d).into())]),
        });
    }
    out.extend(
        ["auto", "ask", "hide"]
            .into_iter()
            .map(|w| ui::SelectOption {
                value: w.into(),
                label: word(w),
            }),
    );
    out
}

/// Settings > Privacy: how sessions of linked people arrive unless chosen per person (#19).
#[component]
pub(crate) fn ReceiveDefault() -> impl IntoView {
    let user = expect_context::<crate::app::UserResource>();
    let value = RwSignal::new("auto".to_string());
    Effect::new(move |_| {
        if let Some(Ok(Some(u))) = user.get() {
            value.set(u.receive_default.clone());
        }
    });
    let message = RwSignal::new(None::<Result<String, String>>);
    let options = receive_options(&crate::i18n::use_i18n(), None);
    let save = Action::new(move |v: &String| {
        let body = serde_json::json!({ "receive_default": v });
        let i18n = crate::i18n::use_i18n();
        async move {
            match crate::rest::send("PUT", "/auth/me/receive", Some(body)).await {
                Ok(()) => {
                    let _ = message.try_set(Some(Ok(i18n.t("privacy-saved"))));
                    // the shared user knows the new default: this field after a page change
                    // and a person's first choice (R3-10, DEC-848)
                    user.refetch();
                }
                Err(_) => {
                    let _ = message.try_set(Some(Err(i18n.t("privacy-save-failed"))));
                }
            }
        }
    });
    view! {
        <section class="mt-6 grid max-w-md gap-3" aria-labelledby="receive-title">
            <h2 id="receive-title" class="font-medium">{t("sharing-receive-default-title")}</h2>
            <form class="grid gap-3" on:submit=move |ev| { ev.prevent_default(); message.set(None); save.dispatch(value.get_untracked()); }>
                <ui::FormField id="receive-default" label=t("sharing-receive-default-field") description=t("sharing-receive-default-hint")>
                    <ui::Select id="receive-default" value=value options=Signal::derive(move || options.clone())/>
                </ui::FormField>
                <crate::settings::Outcome message=message/>
                <div><ui::Button r#type="submit" loading=save.pending()>{t("sharing-receive-save")}</ui::Button></div>
            </form>
        </section>
    }
}

/// A linked person's page: how their sessions with you arrive (#19); "As in Settings"
/// follows the default. The outcome is the page's (`message`): the page renders this form
/// again when its data comes back after the save, and a message of the form would go with it.
#[component]
pub(crate) fn PersonReceive(
    id: String,
    name: String,
    receive: Option<String>,
    message: RwSignal<Option<Result<String, String>>>,
) -> impl IntoView {
    let i18n = crate::i18n::use_i18n();
    let user = expect_context::<crate::app::UserResource>();
    // the first choice names the default as the shared user has it now (R3-10)
    let options = {
        let i18n = i18n.clone();
        Signal::derive(move || {
            let default = user
                .get()
                .and_then(Result::ok)
                .flatten()
                .map_or_else(|| "auto".to_string(), |u| u.receive_default);
            receive_options(&i18n, Some(&default))
        })
    };
    let value = RwSignal::new(receive.unwrap_or_default());
    let path = format!("/companions/{id}/receive");
    let save = Action::new(move |v: &String| {
        let body = serde_json::json!({ "receive": (!v.is_empty()).then(|| v.clone()) });
        let path = path.clone();
        let i18n = crate::i18n::use_i18n();
        async move {
            match crate::rest::send("PUT", &path, Some(body)).await {
                Ok(()) => {
                    let _ = message.try_set(Some(Ok(i18n.t("privacy-saved"))));
                }
                Err(e) => {
                    let _ = message.try_set(Some(Err(share_error(&e))));
                }
            }
        }
    });
    let hint = i18n.t_args("sharing-receive-hint", &[("name", name.into())]);
    view! {
        <section class="grid gap-3 rounded-xl border border-border bg-card p-4" aria-labelledby="pp-receive-h">
            <h2 id="pp-receive-h" class="text-lg font-semibold">{t("sharing-receive")}</h2>
            <form class="grid gap-3" on:submit=move |ev| { ev.prevent_default(); message.set(None); save.dispatch(value.get_untracked()); }>
                <ui::FormField id="pp-receive" label=t("sharing-receive-field") description=hint>
                    <ui::Select id="pp-receive" value=value options=options/>
                </ui::FormField>
                <div><ui::Button r#type="submit" loading=save.pending()>{t("sharing-receive-save")}</ui::Button></div>
            </form>
        </section>
    }
}
