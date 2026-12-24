//! "Add people" on a logged view (#13, DEC-899): a history row, a row of the item page's
//! History tab, or a watched episode's row menu opens this dialog; the people picked join the
//! view's session (`POST /progress/{event}/people`), no second view is logged. A page that
//! shows such rows provides an [`AddPeopleState`] and mounts one [`AddPeopleDialog`].

use contracts::CompanionDto;
use leptos::prelude::*;
use ui::{Button, ButtonVariant, FormDialog, ToastVariant};

use crate::i18n::{t, use_i18n};
use crate::rest;
use crate::widgets::CompanionPicker;

/// The view the dialog adds people to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddPeopleTarget {
    pub event_id: String,
    /// What the view was, for the dialog's description ("Heat - Watched").
    pub label: String,
}

/// The page's dialog state; rows find it in the context.
#[derive(Clone, Copy)]
pub struct AddPeopleState {
    pub target: RwSignal<Option<AddPeopleTarget>>,
    open: RwSignal<bool>,
    selected: RwSignal<Vec<String>>,
    error: RwSignal<Option<String>>,
    busy: RwSignal<bool>,
}

impl AddPeopleState {
    /// A state in the context of the page (rows ask for it there).
    #[must_use]
    pub fn provide() -> Self {
        let s = Self {
            target: RwSignal::new(None),
            open: RwSignal::new(false),
            selected: RwSignal::new(Vec::new()),
            error: RwSignal::new(None),
            busy: RwSignal::new(false),
        };
        provide_context(s);
        s
    }

    /// Open the dialog for one view.
    pub fn open(&self, target: AddPeopleTarget) {
        self.selected.set(Vec::new());
        self.error.set(None);
        self.target.set(Some(target));
        self.open.set(true);
    }
}

/// Which views take people: a finish, an episode, a page, a position (not a play, a marker).
#[must_use]
pub fn takes_people(progress: Option<&serde_json::Value>) -> bool {
    matches!(
        progress
            .and_then(|p| p.get("type"))
            .and_then(serde_json::Value::as_str),
        Some("finished" | "episode" | "paged" | "position")
    )
}

const FORM: &str = "joiners-form";

/// The dialog: the people picker and Save; `done` runs after the people were added.
#[component]
pub fn AddPeopleDialog(state: AddPeopleState, done: Callback<()>) -> impl IntoView {
    let i18n = use_i18n();
    let companions = RwSignal::new(Vec::<CompanionDto>::new());
    let s = state;
    Effect::new(move |_| {
        if s.open.get() && companions.with_untracked(Vec::is_empty) {
            leptos::task::spawn_local(async move {
                if let Ok(cs) = crate::api::companions().await {
                    let _ = companions.try_set(cs);
                }
            });
        }
    });
    let added = i18n.t("add-people-done");
    let failed = i18n.t("error-generic");
    let toasts = expect_context::<ui::Toasts>();
    let save = Callback::new(move |()| {
        let Some(target) = s.target.get_untracked() else {
            return;
        };
        let picked = s.selected.get_untracked();
        if picked.is_empty() {
            s.error.set(Some(use_i18n().t("add-people-none")));
            return;
        }
        s.busy.set(true);
        let (added, failed) = (added.clone(), failed.clone());
        leptos::task::spawn_local(async move {
            let path = format!("/progress/{}/people", target.event_id);
            let r = rest::send(
                "POST",
                &path,
                Some(serde_json::json!({ "companions": picked })),
            )
            .await;
            let _ = s.busy.try_set(false);
            match r {
                Ok(()) => {
                    let _ = s.open.try_set(false);
                    toasts.push(added, None, ToastVariant::Default);
                    done.try_run(());
                }
                Err(_) => {
                    let _ = s.error.try_set(Some(failed));
                }
            }
        });
    });
    let description =
        MaybeProp::derive(move || s.target.with(|t| t.as_ref().map(|t| t.label.clone())));
    let footer = move || {
        view! {
            <div class="grid gap-3">
                {move || s.error.get().map(|e| view! { <p role="alert" class="text-sm text-destructive-text">{e}</p> })}
                <div class="flex flex-wrap items-center justify-end gap-2">
                    <Button variant=ButtonVariant::Outline class="max-sm:hidden" on:click=move |_| s.open.set(false)>{t("log-cancel")}</Button>
                    <Button r#type="submit" attr:form=FORM loading=s.busy class="max-sm:h-11 max-sm:w-full">{t("add-people-save")}</Button>
                </div>
            </div>
        }
    };
    view! {
        <FormDialog open=s.open title=t("add-people-title") close_label=t("dialog-close")
            description=description footer=footer>
            <form id=FORM class="grid gap-2" novalidate
                on:submit=move |ev| { ev.prevent_default(); save.run(()); }>
                <CompanionPicker id="add-people" legend=t("add-people-legend") companions=companions selected=s.selected
                    described_by="add-people-hint"/>
                <p id="add-people-hint" class="text-xs text-muted-foreground">{t("add-people-hint")}</p>
            </form>
        </FormDialog>
    }
}
