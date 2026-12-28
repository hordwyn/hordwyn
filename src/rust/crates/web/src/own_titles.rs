//! "Also known as" on the item page (#12 C, DEC-956): the viewer's own titles of the item,
//! private and searchable for them, optionally for one season; and the item's named seasons
//! (#12 B), so a season name the palette found shows where it belongs.

use std::fmt::Write as _;

use contracts::OwnTitleDto;
use leptos::prelude::*;
use serde_json::json;
use ui::{
    Button, ButtonSize, ButtonVariant, FormField, Icon, IconName, Input, Select, SelectOption,
};

use crate::i18n::{t, use_i18n};
use crate::rest;

/// The request path of an item's own titles.
fn path(item_id: &str) -> String {
    format!("/items/{item_id}/titles")
}

/// The season choices: none, then each named season, then the plain numbers 1 to the
/// highest named one (a season without a name can be meant too).
#[must_use]
pub fn season_options(i18n: &crate::i18n::I18n, seasons: &[(u32, String)]) -> Vec<SelectOption> {
    let mut out = vec![SelectOption {
        value: String::new(),
        label: i18n.t("aka-season-none"),
    }];
    let highest = seasons.iter().map(|(n, _)| *n).max().unwrap_or(0);
    for n in 1..=highest.max(1) {
        let named = seasons.iter().find(|(s, _)| *s == n).map(|(_, name)| name);
        let label = match named {
            Some(name) => i18n.t_args(
                "aka-season-named",
                &[("number", n.into()), ("name", name.clone().into())],
            ),
            None => i18n.t_args("aka-season-number", &[("number", n.into())]),
        };
        out.push(SelectOption {
            value: n.to_string(),
            label,
        });
    }
    out
}

#[component]
pub fn OwnTitles(
    item_id: String,
    titles: Vec<OwnTitleDto>,
    seasons: Vec<(u32, String)>,
) -> impl IntoView {
    let i18n = use_i18n();
    let list = RwSignal::new(titles);
    let text = RwSignal::new(String::new());
    let season = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let options = season_options(&i18n, &seasons);
    let has_seasons = !seasons.is_empty();
    let add_id = item_id.clone();
    let add = Action::new(move |(title, season): &(String, String)| {
        let body = json!({"title": title, "season": season.parse::<u32>().ok()});
        let p = path(&add_id);
        let texts = use_i18n();
        async move {
            match rest::call::<Vec<OwnTitleDto>>("POST", &p, Some(body)).await {
                Ok(Some(now)) => {
                    list.set(now);
                    text.set(String::new());
                    error.set(None);
                }
                Ok(None) => {}
                Err(_) => error.set(Some(texts.t("aka-error"))),
            }
        }
    });
    let remove_id = item_id.clone();
    let remove = Action::new(move |title: &String| {
        let p = format!("{}?title={}", path(&remove_id), url_escape(title));
        async move {
            if let Ok(Some(now)) = rest::call::<Vec<OwnTitleDto>>("DELETE", &p, None).await {
                list.set(now);
            }
        }
    });
    let named = seasons.clone();
    view! {
        <section class="grid gap-2" aria-labelledby="aka-h" data-testid="own-titles">
            <h2 id="aka-h" class="text-sm font-semibold">{t("aka-heading")}</h2>
            {(!named.is_empty()).then(|| view! {
                <ul class="text-sm text-muted-foreground" data-testid="season-names">
                    {named.iter().map(|(n, name)| {
                        let line = use_i18n().t_args("aka-season-named", &[("number", (*n).into()), ("name", name.clone().into())]);
                        view! { <li>{line}</li> }
                    }).collect_view()}
                </ul>
            })}
            <ul class="flex flex-wrap gap-2">
                {move || list.get().into_iter().map(|x| {
                    let label = use_i18n().t_args("aka-remove", &[("title", x.title.clone().into())]);
                    let title = x.title.clone();
                    let season_text = x.season.map(|n| use_i18n().t_args("aka-season-number", &[("number", n.into())]));
                    view! {
                        <li class="flex items-center gap-1 rounded-md border px-2 py-1 text-sm">
                            <span>{x.title.clone()}</span>
                            {season_text.map(|s| view! { <span class="text-muted-foreground">{s}</span> })}
                            <Button r#type="button" variant=ButtonVariant::Ghost size=ButtonSize::Sm attr:aria-label=label
                                on:click=move |_| { remove.dispatch(title.clone()); }><Icon name=IconName::Close/></Button>
                        </li>
                    }
                }).collect_view()}
            </ul>
            <form class="flex flex-wrap items-end gap-2" on:submit=move |ev| {
                ev.prevent_default();
                let title = text.get_untracked();
                if !title.trim().is_empty() {
                    add.dispatch((title, season.get_untracked()));
                }
            }>
                <FormField id="aka-title" label=t("aka-field") description=t("aka-hint")>
                    <Input id="aka-title" value=text/>
                </FormField>
                {has_seasons.then(|| view! {
                    <FormField id="aka-season" label=t("aka-season")>
                        <Select id="aka-season" value=season options=Signal::derive(move || options.clone())/>
                    </FormField>
                })}
                <Button r#type="submit" variant=ButtonVariant::Outline loading=add.pending()>{t("aka-add")}</Button>
            </form>
            {move || error.get().map(|e| view! { <p class="text-sm text-destructive" role="alert">{e}</p> })}
        </section>
    }
    .into_any()
}

/// A query value with the characters that would break it escaped.
fn url_escape(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_escaped_for_the_query() {
        assert_eq!(
            url_escape("Pokemon Indigo & Co"),
            "Pokemon%20Indigo%20%26%20Co"
        );
    }

    #[test]
    fn the_season_choices_name_the_named_seasons() {
        let i18n = crate::i18n::I18n::new("en", std::collections::BTreeMap::new());
        let o = season_options(&i18n, &[(2, "Orange Islands".into())]);
        assert_eq!(o.len(), 3);
        assert_eq!(o[0].value, "");
        assert_eq!(o[2].value, "2");
        assert!(o[2].label.contains("Orange Islands"));
    }
}
