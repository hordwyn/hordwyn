//! Admin > Tasks (#34, `docs/design/task-executor.md`, DEC-925): the six repair commands of
//! `cli` as tasks. A dry run is free and shows what would change; its run page then offers
//! the apply (fresh proof, the dry run at most 24 hours old; the admin types the number for
//! a task that deletes or empties something). One run at a time on the instance. The run
//! page shows the state, the progress, the log, the result and the refreshes it queued, and
//! reads itself again every two seconds while the run is active.

use contracts::admin::{TaskArgsDto, TaskDto, TaskRunDto, TasksPageDto};
use leptos::prelude::*;
use leptos_router::hooks::{use_navigate, use_params_map};
use ui::{
    Alert, AlertRole, AlertVariant, Badge, BadgeVariant, Button, ButtonVariant, Checkbox, Dialog,
    Disclosure, Input, Label, ProgressBar, Select, SelectOption, Table, TableBody, TableCell,
    TableHead, TableHeader, TableRow,
};

use super::AdminFrame;
use crate::admin_api;
use crate::i18n::{t, use_i18n};
use crate::reauth::{gated, use_reauth};
use crate::settings::{Outcome, loaded};

/// How often an active run's page reads it again.
const POLL_MS: u64 = 2000;

type Page = Resource<Result<TasksPageDto, ServerFnError>>;

/// The name of a task in words (`admin-task-<id>`); an unknown one shows its id.
fn task_name(id: &str) -> String {
    let key = format!("admin-task-{id}");
    let text = t(&key);
    if text == key { id.to_string() } else { text }
}

/// The state of a run in words.
fn state_badge(state: &str) -> impl IntoView + use<> {
    let variant = match state {
        "done" => BadgeVariant::Success,
        "failed" => BadgeVariant::Destructive,
        "cancelled" => BadgeVariant::Warning,
        "running" => BadgeVariant::Info,
        _ => BadgeVariant::Outline,
    };
    let label = t(&format!("admin-tasks-state-{state}"));
    view! { <Badge variant=variant attr:data-testid="task-state">{label}</Badge> }
}

fn mode(apply: bool) -> String {
    if apply {
        t("admin-tasks-apply")
    } else {
        t("admin-tasks-dry-run")
    }
}

fn who(r: &TaskRunDto) -> String {
    r.actor_name
        .clone()
        .unwrap_or_else(|| t("admin-audit-actor-cli"))
}

fn active(r: &TaskRunDto) -> bool {
    matches!(r.state.as_str(), "queued" | "running")
}

#[component]
pub fn Tasks() -> impl IntoView {
    view! {
        <AdminFrame title=t("admin-nav-tasks") lead=t("admin-tasks-lead")>
            <TasksBody/>
        </AdminFrame>
    }
}

#[component]
fn TasksBody() -> impl IntoView {
    let data: Page = Resource::new(|| (), |()| admin_api::admin_tasks());
    loaded(data, move |d| {
        let i18n = use_i18n();
        let busy_line = d.active.as_ref().map(|r| {
            let text = i18n.t_args(
                "admin-tasks-busy",
                &[
                    ("task", task_name(&r.task).into()),
                    ("who", who(r).into()),
                    ("when", i18n.datetime(&r.created_at).into()),
                ],
            );
            (text, format!("/admin/tasks/{}", r.id))
        });
        let (sources, kinds, maintenance) = (d.sources.clone(), d.kinds.clone(), d.maintenance);
        view! {
            {maintenance.then(|| view! {
                <Alert variant=AlertVariant::Warning role=AlertRole::None class="mb-6 max-w-3xl">{t("admin-tasks-maintenance")}</Alert>
            })}
            {busy_line.map(|(text, href)| view! {
                <Alert variant=AlertVariant::Info role=AlertRole::None class="mb-6 max-w-3xl">
                    <span data-testid="task-busy">{text}</span> " "
                    <a class="underline" href=href>{t("admin-tasks-open-run")}</a>
                </Alert>
            })}
            <ul class="mb-8 grid max-w-4xl gap-4" aria-label=t("admin-nav-tasks")>
                {d.tasks.into_iter().map(|task| view! {
                    <TaskCard task=task sources=sources.clone() kinds=kinds.clone()/>
                }).collect_view()}
            </ul>
            <Recent runs=d.runs/>
            {(!d.matches.is_empty()).then(|| {
                let summary = i18n.t_args("admin-tasks-matches-summary", &[("count", d.matches.len().into())]);
                view! {
                    <Disclosure id="adm-task-matches" class="mb-8 max-w-4xl" title=t("admin-tasks-matches") summary=summary>
                        <ul class="grid gap-1 text-sm">
                            {d.matches.into_iter().map(|m| {
                                let year = m.year_before.map(|y| format!(" ({y})")).unwrap_or_default();
                                let when = i18n.datetime(&m.at);
                                view! {
                                    <li><span class="text-muted-foreground">{when}</span> " " {m.title_before}{year}
                                        " -> " <span class="font-mono">{m.source} " " {m.external_id}</span></li>
                                }
                            }).collect_view()}
                        </ul>
                    </Disclosure>
                }
            })}
            <p class="max-w-3xl text-sm text-muted-foreground">
                {t("admin-tasks-elsewhere")} " "
                <a class="underline" href="/admin/storage">{t("admin-tasks-elsewhere-storage")}</a> ", "
                <a class="underline" href="/admin/instance">{t("admin-tasks-elsewhere-security")}</a>
            </p>
        }
    })
}

#[component]
fn TaskCard(task: TaskDto, sources: Vec<String>, kinds: Vec<String>) -> impl IntoView {
    let i18n = use_i18n();
    let reauth = use_reauth();
    let navigate = use_navigate();
    let busy = RwSignal::new(false);
    let message = RwSignal::new(None::<Result<String, String>>);
    let id = task.id.clone();
    let kind = RwSignal::new(String::new());
    let source = RwSignal::new(sources.first().cloned().unwrap_or_default());
    let clear = RwSignal::new(false);
    let field = |name: &str| format!("adm-task-{}-{name}", task.id);
    let args = match task.id.as_str() {
        "refresh_failed" => {
            let mut options = vec![SelectOption {
                value: String::new(),
                label: t("admin-tasks-every-kind"),
            }];
            options.extend(kinds.iter().map(|k| SelectOption {
                value: k.clone(),
                label: k.clone(),
            }));
            let f = field("kind");
            view! {
                <div class="grid max-w-xs gap-1">
                    <Label r#for=f.clone()>{t("admin-tasks-kind")}</Label>
                    <Select id=f value=kind options=Signal::derive(move || options.clone())/>
                </div>
            }
            .into_any()
        }
        "refresh_source" => {
            let options: Vec<SelectOption> = sources
                .iter()
                .map(|s| SelectOption {
                    value: s.clone(),
                    label: s.clone(),
                })
                .collect();
            let f = field("source");
            view! {
                <div class="grid max-w-xs gap-1">
                    <Label r#for=f.clone()>{t("admin-tasks-source")}</Label>
                    <Select id=f value=source options=Signal::derive(move || options.clone())/>
                </div>
            }
            .into_any()
        }
        "reindex" => {
            let f = field("clear");
            view! {
                <div class="flex items-center gap-2">
                    <Checkbox id=f.clone() checked=clear/>
                    <Label r#for=f>{t("admin-tasks-clear")}</Label>
                </div>
            }
            .into_any()
        }
        _ => ().into_any(),
    };
    let start = move |_| {
        let task = id.clone();
        let input = TaskArgsDto {
            kind: Some(kind.get_untracked()).filter(|k| !k.is_empty()),
            source: Some(source.get_untracked()).filter(|s| !s.is_empty()),
            clear: clear.get_untracked(),
        };
        let navigate = navigate.clone();
        let call = move || admin_api::start_task_dry_run(task.clone(), input.clone());
        gated(
            reauth,
            busy,
            call,
            Callback::new(move |r: Result<TaskRunDto, String>| match r {
                Ok(run) => navigate(
                    &format!("/admin/tasks/{}", run.id),
                    leptos_router::NavigateOptions::default(),
                ),
                Err(e) => {
                    message.try_set(Some(Err(e)));
                }
            }),
        );
    };
    let last = task.last_run.clone().map(|r| {
        let line = i18n.t_args(
            "admin-tasks-last",
            &[
                ("mode", mode(r.apply).into()),
                ("who", who(&r).into()),
                ("when", i18n.datetime(&r.created_at).into()),
            ],
        );
        let href = format!("/admin/tasks/{}", r.id);
        view! {
            <p class="flex flex-wrap items-center gap-2 text-sm">
                {state_badge(&r.state)} <a class="underline" href=href>{line}</a>
            </p>
        }
        .into_any()
    });
    let label = i18n.t_args(
        "admin-tasks-dry-run-named",
        &[("task", task_name(&task.id).into())],
    );
    view! {
        <li data-testid="task-card" data-task=task.id.clone() class="grid gap-3 rounded-xl border bg-card p-4">
            <div class="grid gap-1">
                <h2 class="text-base font-semibold">{task_name(&task.id)}</h2>
                <p class="text-sm text-muted-foreground">{t(&format!("admin-task-{}-hint", task.id))}</p>
                <p class="font-mono text-xs text-muted-foreground">{task.command.clone()}</p>
            </div>
            {last.unwrap_or_else(|| view! {
                <p class="text-sm text-muted-foreground">{t("admin-tasks-never")}</p>
            }.into_any())}
            {args}
            <div>
                <Button variant=ButtonVariant::Outline attr:aria-label=label loading=busy on:click=start>{t("admin-tasks-dry-run")}</Button>
            </div>
            <Outcome message=message/>
        </li>
    }
}

#[component]
fn Recent(runs: Vec<TaskRunDto>) -> impl IntoView {
    let i18n = use_i18n();
    view! {
        <section aria-labelledby="adm-task-runs-h" class="mb-8 grid max-w-4xl gap-3">
            <h2 id="adm-task-runs-h" class="text-lg font-semibold">{t("admin-tasks-recent")}</h2>
            {if runs.is_empty() {
                view! { <p class="text-sm text-muted-foreground">{t("admin-tasks-none")}</p> }.into_any()
            } else {
                view! {
                    <Table attr:data-testid="task-runs">
                        <caption class="sr-only">{t("admin-tasks-recent")}</caption>
                        <TableHeader><TableRow>
                            <TableHead>{t("admin-audit-when")}</TableHead>
                            <TableHead>{t("admin-tasks-task")}</TableHead>
                            <TableHead>{t("admin-audit-who")}</TableHead>
                            <TableHead>{t("admin-tasks-state")}</TableHead>
                        </TableRow></TableHeader>
                        <TableBody>
                            {runs.into_iter().map(|r| {
                                let (when, href) = (i18n.datetime(&r.created_at), format!("/admin/tasks/{}", r.id));
                                let name = format!("{} ({})", task_name(&r.task), mode(r.apply));
                                let (by, badge) = (who(&r), state_badge(&r.state));
                                view! {
                                    <TableRow attr:data-testid="task-run-row">
                                        <TableCell class="sm:whitespace-nowrap"><a class="underline" href=href>{when}</a></TableCell>
                                        <TableCell>{name}</TableCell>
                                        <TableCell>{by}</TableCell>
                                        <TableCell>{badge}</TableCell>
                                    </TableRow>
                                }
                            }).collect_view()}
                        </TableBody>
                    </Table>
                }.into_any()
            }}
        </section>
    }
}

// ---------------------------------------------------------------- the run page

#[component]
pub fn TaskRunPage() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.with(|p| p.get("id").unwrap_or_default());
    view! {
        <AdminFrame title=t("admin-tasks-run-title") lead=t("admin-tasks-run-lead")>
            {move || { let id = id(); view! { <RunBody id=id/> } }}
        </AdminFrame>
    }
}

#[component]
fn RunBody(id: String) -> impl IntoView {
    let key = id.clone();
    let data = Resource::new(move || key.clone(), admin_api::task_run);
    // read it again while it runs (the page may be gone by then)
    let alive = StoredValue::new(());
    Effect::new(move |_| {
        if let Some(Ok(r)) = data.get()
            && active(&r)
        {
            set_timeout(
                move || {
                    // only while it is still active: a timer of an earlier answer must not draw
                    // a finished run anew (that closed an open dialog under the pointer)
                    let still = alive.try_get_value().is_some()
                        && matches!(data.try_get_untracked(), Some(Some(Ok(r))) if active(&r));
                    if still {
                        data.refetch();
                    }
                },
                std::time::Duration::from_millis(POLL_MS),
            );
        }
    });
    loaded(data, move |r| view! { <Run r=r data=data/> })
}

#[component]
fn Run(r: TaskRunDto, data: Resource<Result<TaskRunDto, ServerFnError>>) -> impl IntoView {
    let i18n = use_i18n();
    let started = i18n.t_args(
        "admin-tasks-started",
        &[
            ("who", who(&r).into()),
            ("when", i18n.datetime(&r.created_at).into()),
        ],
    );
    let args = [
        r.args
            .kind
            .clone()
            .map(|k| format!("{}: {k}", t("admin-tasks-kind"))),
        r.args
            .source
            .clone()
            .map(|s| format!("{}: {s}", t("admin-tasks-source"))),
        r.args.clear.then(|| t("admin-tasks-clear")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ");
    let progress = match (r.done, r.total) {
        (Some(done), Some(total)) if total > 0 => {
            let text = i18n.t_args("admin-tasks-progress", &[("done", done.into()), ("total", total.into())]);
            let value = u32::try_from(done.saturating_mul(1000) / total).unwrap_or(1000);
            view! { <ProgressBar label=t("admin-tasks-progress-label") value=value max=1000_u32 value_text=text/> }.into_any()
        }
        _ => r
            .phase
            .clone()
            .filter(|_| active(&r))
            .map(|p| view! { <p class="text-sm" data-testid="task-phase">{t(&format!("admin-tasks-phase-{}", p.replace(' ', "-")))}</p> })
            .into_any(),
    };
    let f = &r.follow_ups;
    let follow = (f.queued + f.running + f.done + f.failed > 0).then(|| {
        i18n.t_args(
            "admin-tasks-follow-ups",
            &[
                ("done", f.done.into()),
                ("all", (f.queued + f.running + f.done + f.failed).into()),
                ("failed", f.failed.into()),
                ("queued", f.queued.into()),
            ],
        )
    });
    let counts: Vec<(String, u64)> = r
        .counts
        .iter()
        .filter(|(k, _)| k.as_str() != "confirm")
        .map(|(k, v)| (t(&format!("admin-tasks-count-{k}")), *v))
        .collect();
    let log = r.log.clone();
    let can_cancel = active(&r);
    view! {
        <section class="grid max-w-4xl gap-4" data-testid="task-run" data-state=r.state.clone()>
            <h2 class="flex flex-wrap items-center gap-2 text-lg font-semibold">
                {task_name(&r.task)} <Badge variant=BadgeVariant::Outline>{mode(r.apply)}</Badge> {state_badge(&r.state)}
            </h2>
            <p class="text-sm text-muted-foreground">{started}{(!args.is_empty()).then(|| format!(" - {args}"))}</p>
            {r.waiting_for_worker.then(|| view! {
                <Alert variant=AlertVariant::Warning role=AlertRole::None>{t("admin-tasks-waiting")}</Alert>
            })}
            {progress}
            {r.cancel_requested.then(|| view! { <p class="text-sm">{t("admin-tasks-cancel-asked")}</p> })}
            {follow.map(|text| view! { <p class="text-sm" data-testid="task-follow-ups">{text}</p> })}
            {r.report.clone().map(|text| view! { <p class="font-medium" data-testid="task-report">{text}</p> })}
            {r.error.clone().map(|text| view! {
                <Alert variant=AlertVariant::Destructive role=AlertRole::None>{text}</Alert>
            })}
            {(!counts.is_empty()).then(|| view! {
                <dl class="grid grid-cols-[auto_1fr] gap-x-6 gap-y-1 text-sm" data-testid="task-counts">
                    {counts.into_iter().map(|(k, v)| view! { <dt class="font-medium">{k}</dt><dd>{v}</dd> }).collect_view()}
                </dl>
            })}
            {can_cancel.then(|| view! { <Cancel id=r.id.clone() data=data/> })}
            {r.can_apply.then(|| view! { <Apply r=r.clone()/> })}
            <h3 class="font-semibold">{t("admin-tasks-log")}</h3>
            {if log.is_empty() {
                view! { <p class="text-sm text-muted-foreground">{t("admin-tasks-log-empty")}</p> }.into_any()
            } else {
                view! {
                    <ol class="max-h-96 overflow-auto rounded-md border p-3 font-mono text-xs" data-testid="task-log">
                        {log.into_iter().map(|l| view! { <li class="whitespace-pre-wrap break-words">{l}</li> }).collect_view()}
                    </ol>
                }.into_any()
            }}
            <p><a class="text-sm underline" href="/admin/tasks">{t("admin-tasks-back")}</a></p>
        </section>
    }
}

#[component]
fn Cancel(id: String, data: Resource<Result<TaskRunDto, ServerFnError>>) -> impl IntoView {
    let reauth = use_reauth();
    let busy = RwSignal::new(false);
    let drop_queued = RwSignal::new(false);
    let message = RwSignal::new(None::<Result<String, String>>);
    let f = format!("adm-task-drop-{id}");
    let cancel = move |_| {
        let id = id.clone();
        let drop = drop_queued.get_untracked();
        let call = move || admin_api::cancel_task_run(id.clone(), drop);
        gated(
            reauth,
            busy,
            call,
            Callback::new(move |r: Result<TaskRunDto, String>| match r {
                Ok(_) => data.refetch(),
                Err(e) => {
                    message.try_set(Some(Err(e)));
                }
            }),
        );
    };
    view! {
        <div class="grid gap-2">
            <div class="flex items-center gap-2">
                <Checkbox id=f.clone() checked=drop_queued/>
                <Label r#for=f>{t("admin-tasks-drop-queued")}</Label>
            </div>
            <Button variant=ButtonVariant::Outline class="w-fit" loading=busy on:click=cancel>{t("admin-tasks-cancel")}</Button>
            <Outcome message=message/>
        </div>
    }
}

#[component]
fn Apply(r: TaskRunDto) -> impl IntoView {
    let i18n = use_i18n();
    let reauth = use_reauth();
    let navigate = use_navigate();
    let busy = RwSignal::new(false);
    let open = RwSignal::new(false);
    let typed = RwSignal::new(String::new());
    let message = RwSignal::new(None::<Result<String, String>>);
    let confirm = r.counts.get("confirm").copied().unwrap_or(0);
    let destructive = r.destructive;
    let body = if destructive {
        i18n.t_args(
            "admin-tasks-confirm-typed",
            &[
                ("task", task_name(&r.task).into()),
                ("count", confirm.into()),
            ],
        )
    } else {
        i18n.t_args(
            "admin-tasks-confirm",
            &[
                ("task", task_name(&r.task).into()),
                ("report", r.report.clone().unwrap_or_default().into()),
            ],
        )
    };
    let (task, dry) = (r.task.clone(), r.id.clone());
    // the dialog's content is gone once it closes: the call and its answer belong to this
    // component, not to the button that was clicked
    let owner = Owner::current();
    let go = move || {
        let input = contracts::admin::TaskApplyDto {
            dry_run_of: dry.clone(),
            confirm: destructive
                .then(|| typed.get_untracked().trim().parse().ok())
                .flatten(),
        };
        let task = task.clone();
        let navigate = navigate.clone();
        let call = move || admin_api::apply_task(task.clone(), input.clone());
        let start = move || {
            gated(
                reauth,
                busy,
                call,
                Callback::new(move |r: Result<TaskRunDto, String>| match r {
                    Ok(run) => navigate(
                        &format!("/admin/tasks/{}", run.id),
                        leptos_router::NavigateOptions::default(),
                    ),
                    Err(e) => {
                        message.try_set(Some(Err(e)));
                    }
                }),
            );
        };
        match &owner {
            Some(o) => o.with(start),
            None => start(),
        }
        open.set(false);
    };
    let go = StoredValue::new(go);
    let close = i18n.t("dialog-close");
    let cancel = StoredValue::new(i18n.t("reauth-cancel"));
    let blocked = Signal::derive(move || destructive && typed.get().trim() != confirm.to_string());
    view! {
        <div class="grid gap-2">
            <p class="text-sm">{t("admin-tasks-apply-hint")}</p>
            <Button class="w-fit" loading=busy on:click=move |_| open.set(true)>{t("admin-tasks-apply")}</Button>
            <Outcome message=message/>
            <Dialog open=open title=t("admin-tasks-apply-title") description=body close_label=close>
                {destructive.then(|| view! {
                    <div class="mb-4 grid max-w-xs gap-1">
                        <Label r#for="adm-task-typed">{t("admin-tasks-type-number")}</Label>
                        <Input id="adm-task-typed" value=typed inputmode="numeric"/>
                    </div>
                })}
                <div class="flex flex-wrap justify-end gap-2">
                    <Button variant=ButtonVariant::Outline on:click=move |_| open.set(false)>{cancel.get_value()}</Button>
                    <Button variant=if destructive { ButtonVariant::Destructive } else { ButtonVariant::Default }
                        disabled=blocked
                        on:click=move |_| { go.try_with_value(|g| g()); }>{t("admin-tasks-apply")}</Button>
                </div>
            </Dialog>
        </div>
    }
}
