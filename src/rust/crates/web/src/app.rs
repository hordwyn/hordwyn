use std::collections::BTreeMap;
use std::sync::Arc;

use leptos::prelude::*;
use leptos_meta::{HashedStylesheet, MetaTags, Title, provide_meta_context};
use leptos_router::components::{Route, Router, Routes};
use leptos_router::{SsrMode, path};
use serde::{Deserialize, Serialize};

use crate::i18n::I18n;

/// Sets the `dark` class before first paint so there is no flash of the wrong theme.
const THEME_BOOT: &str = "try{var t=localStorage.getItem('app-theme');if(t==='dark'||(!t&&matchMedia('(prefers-color-scheme: dark)').matches)){document.documentElement.classList.add('dark')}}catch(e){}";

/// What the browser needs to render the same page as the server (read at hydration).
/// The session part (`signed_in` .. `unread`) is filled from the session on the server, so
/// the shell never flashes the signed-out bar (design.md 3.2).
// independent yes/no facts the server fills in (signed in, admin, session ended, funnel on);
// an enum per flag would only rename them
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientConfig {
    /// The locale the page renders in (`<html lang>`).
    pub locale: String,
    /// The signed-in user's own choice (`None`: automatic), for the language picker.
    pub locale_setting: Option<String>,
    pub product_name: String,
    /// Brand overrides of message keys for `locale`.
    pub strings: BTreeMap<String, String>,
    pub signed_in: bool,
    pub display_name: String,
    /// The signed-in user's username (account menu head, design.md 3.2).
    pub username: String,
    pub is_admin: bool,
    /// Unread inbox notifications at render time.
    pub unread: u32,
    /// The brand's support link (last in the account menu, addendum-1 D13).
    pub support_url: Option<String>,
    /// The brand's legal links (`imprint` -> URL ...), in the auth pages' footer (6.14).
    pub legal: Vec<(String, String)>,
    /// Today (UTC) when the server rendered the page: History groups by day with it on both
    /// sides, so hydration sees the same Today and Yesterday.
    pub today: String,
    /// The browser sent a session cookie that is no longer a session (expired, ended by the
    /// provider): the sign-in page says "Your session ended" (addendum-1 4.4).
    pub session_ended: bool,
    /// The instance counts the logging funnel (WP4-5, `usage.funnel`): the browser records
    /// and sends its beacon only then, and Settings > Privacy says so.
    pub usage_funnel: bool,
    /// The running version (`1.1.0`) and the commit it was built from when the build knew it
    /// (`APP_BUILD_COMMIT` at build time): account menu and About page (#18).
    pub version: String,
    pub commit: Option<String>,
    /// The brand's About links; `release_notes_url` has the version filled in.
    pub source_url: Option<String>,
    pub docs_url: Option<String>,
    pub release_notes_url: Option<String>,
    pub security_url: Option<String>,
    /// The instance is in maintenance mode (#23): every page shows the banner, writes are
    /// refused with `503`.
    pub maintenance: bool,
}

impl ClientConfig {
    #[must_use]
    pub fn i18n(&self) -> Arc<I18n> {
        Arc::new(I18n::new(&self.locale, self.strings.clone()))
    }
}

/// Element id of the JSON config script.
pub const CONFIG_ID: &str = "app-config";

/// Server side: brand + `Accept-Language` + session -> config. The locale is the user's
/// choice, else the browser's, else the brand's default (DEC-201).
#[cfg(feature = "ssr")]
fn server_config() -> ClientConfig {
    let brand = use_context::<Arc<brand::Brand>>();
    let parts = use_context::<axum::http::request::Parts>();
    let accept = parts.as_ref().and_then(|p| {
        p.headers
            .get(axum::http::header::ACCEPT_LANGUAGE)
            .and_then(|v| v.to_str().ok())
            .map(String::from)
    });
    let session = parts
        .as_ref()
        .and_then(|p| p.extensions.get::<crate::backend::ShellSession>().cloned());
    let default = brand
        .as_ref()
        .map_or_else(|| "en".to_string(), |b| b.default_locale.clone());
    let backend = use_context::<Arc<dyn crate::backend::Backend>>();
    let session_ended = session.is_none()
        && parts.as_ref().zip(backend.as_ref()).is_some_and(|(p, b)| {
            crate::backend::session_token(&p.headers, &b.session_cookie()).is_some()
        });
    let setting = session.as_ref().and_then(|s| s.locale.clone());
    let locale = crate::i18n::effective_locale(setting.as_deref(), accept.as_deref(), &default);
    let signed_in = session.is_some();
    ClientConfig {
        strings: brand
            .as_ref()
            .and_then(|b| b.strings.get(&locale).cloned())
            .unwrap_or_default(),
        product_name: brand.as_ref().map(|b| b.name.clone()).unwrap_or_default(),
        locale,
        locale_setting: setting,
        signed_in,
        display_name: session
            .as_ref()
            .map(|s| s.display_name.clone())
            .unwrap_or_default(),
        username: session
            .as_ref()
            .map(|s| s.username.clone())
            .unwrap_or_default(),
        is_admin: session.as_ref().is_some_and(|s| s.is_admin),
        unread: session.as_ref().map_or(0, |s| s.unread),
        support_url: brand.as_ref().and_then(|b| b.support_url.clone()),
        legal: brand
            .as_ref()
            .map(|b| b.legal.clone().into_iter().collect())
            .unwrap_or_default(),
        // the server knows the user's zone (DEC-239); the browser has no tz database
        today: session
            .as_ref()
            .and_then(|s| s.today.clone())
            .unwrap_or_else(|| crate::history_state::Day::today_utc().iso()),
        session_ended,
        usage_funnel: session.as_ref().is_some_and(|s| s.usage_funnel),
        // the build is told to signed-in people only (DEC-868): the config is in every page
        version: if signed_in {
            env!("CARGO_PKG_VERSION").to_string()
        } else {
            String::new()
        },
        commit: option_env!("APP_BUILD_COMMIT")
            .filter(|c| signed_in && !c.is_empty())
            .map(String::from),
        source_url: brand.as_ref().and_then(|b| b.source_url.clone()),
        docs_url: brand.as_ref().and_then(|b| b.docs_url.clone()),
        release_notes_url: brand
            .as_ref()
            .and_then(|b| b.release_notes_url.as_ref())
            .filter(|_| signed_in)
            .map(|u| u.replace("{version}", env!("CARGO_PKG_VERSION"))),
        security_url: brand.as_ref().and_then(|b| b.security_url.clone()),
        maintenance: backend.as_ref().is_some_and(|b| b.maintenance()),
    }
}

/// The config as JSON for the `<script type="application/json">` block. Every `<` is
/// escaped as `\u003c` (still valid JSON), so user text such as a display name cannot end
/// the script or switch the tokenizer into a script-data escape state (`<!--`, `<script`).
#[must_use]
pub(crate) fn config_json(cfg: &ClientConfig) -> String {
    serde_json::to_string(cfg)
        .unwrap_or_default()
        .replace('<', "\\u003c")
}

/// HTML document around the app (server side). Brand theme tokens, product name, locale and
/// string overrides come from the brand in context (D-10).
#[must_use]
pub fn shell(options: LeptosOptions) -> impl IntoView {
    #[cfg(feature = "ssr")]
    let cfg = server_config();
    #[cfg(not(feature = "ssr"))]
    let cfg = ClientConfig::default();
    #[cfg(feature = "ssr")]
    let theme = use_context::<Arc<brand::Brand>>()
        .map(|b| b.head_css())
        .unwrap_or_default();
    #[cfg(not(feature = "ssr"))]
    let theme = String::new();
    crate::provide_page_context(&cfg);
    let json = config_json(&cfg);
    // the nonce of this answer's content security policy (the server puts it in the
    // context); without it the browser runs neither script nor applies the brand theme
    let nonce = leptos::nonce::use_nonce();
    view! {
        <!DOCTYPE html>
        // the tab bar (and the room kept for it) exists only for a signed-in user (UX0-13)
        <html lang=cfg.locale.clone() class=cfg.signed_in.then_some("has-tab-bar")>
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <script nonce=nonce.clone()>{THEME_BOOT}</script>
                <script type="application/json" id=CONFIG_ID inner_html=json></script>
                <AutoReload options=options.clone()/>
                <HydrationScripts options=options.clone()/>
                // the stylesheet under the name of this build (content hash, OPS-8)
                <HashedStylesheet options id="leptos"/>
                <MetaTags/>
                // after the stylesheet link: brand fonts (same origin) and theme tokens
                <style id="brand-theme" nonce=nonce inner_html=theme></style>
            </head>
            // the words the browser shows without the app when a page fails to start
            // (`crate::hydration`, RACE-4, RACE-13): the app is not there to translate them
            <body class="min-h-screen bg-background text-foreground antialiased"
                data-start-failed=crate::i18n::t("boot-failed")
                data-start-reload=crate::i18n::t("boot-reload")
                data-start-reloaded=crate::i18n::t("boot-reloaded")>
                <App/>
            </body>
        </html>
    }
}

#[component]
pub fn App() -> impl IntoView {
    // `generate_route_list(App)` renders the app without the shell: use defaults then.
    if use_context::<ClientConfig>().is_none() {
        crate::provide_page_context(&ClientConfig::default());
    }
    provide_meta_context();
    crate::events::provide_events();
    let cfg = expect_context::<ClientConfig>();
    let user = Resource::new(|| (), |()| crate::api::current_user());
    provide_context(user);
    // (the marker `body[data-hydrated]` is set by `crate::hydrate` once hydration went
    // through, not by an effect here: an effect queued before a hydration panic still runs)
    // Routes: `/history` and `/people` replaced `/sessions` and `/companions`, and the
    // settings area `/settings/*` replaced `/notifications`, `/integrations` and `/sources`,
    // without redirects (owner ruling, DEC-171); the old paths are 404s.
    view! {
            <Title text=cfg.product_name.clone()/>
            <Router>
                <crate::shell::AppShell>
                    <Routes fallback=crate::shell::NotFound>
                        <Route path=path!("/") view=crate::home::Home/>
                        <Route path=path!("/setup") view=crate::setup::SetupPage/>
                        <Route path=path!("/sign-in") view=crate::pages::SignIn/>
                        <Route path=path!("/sign-in/local") view=crate::sign_in::LocalSignIn/>
                        <Route path=path!("/sign-in/link") view=crate::sign_in::LinkAccount/>
                        <Route path=path!("/signed-out") view=crate::sign_in::SignedOut/>
                        <Route path=path!("/reset-password/:token") view=crate::sign_in::ResetPassword/>
                        <Route path=path!("/sign-up") view=crate::pages::SignUp/>
                        <Route path=path!("/invite/:token") view=crate::pages::SignUp/>
                        <Route path=path!("/library") view=crate::library::Library/>
                        <Route path=path!("/items/:id") view=crate::item::ItemPage/>
                        <Route path=path!("/people") view=crate::people::People/>
                        <Route path=path!("/people/:id") view=crate::people::PersonPage/>
                        <Route path=path!("/history") view=crate::history::History/>
                        <Route path=path!("/stats") view=crate::home::Stats/>
                        <Route path=path!("/about") view=crate::about::About/>
                        <Route path=path!("/you") view=crate::shell::You/>
                        <Route path=path!("/upcoming") view=crate::upcoming::Upcoming/>
                        <Route path=path!("/for-you") view=crate::upcoming::ForYou/>
                        <Route path=path!("/shared/lists/:token") view=crate::lists::SharedList ssr=SsrMode::Async/>
                        <Route path=path!("/lists") view=crate::lists::Lists/>
                        <Route path=path!("/lists/:id") view=crate::lists::ListPage/>
                        <Route path=path!("/sheets/new") view=crate::sheet_builder::NewSheet/>
                        <Route path=path!("/sheets/:id") view=crate::sheet_builder::SheetPage/>
                        <Route path=path!("/campaigns/:id") view=crate::campaign::CampaignPage/>
                        <Route path=path!("/settings/account") view=crate::settings::SettingsAccount/>
                        <Route path=path!("/settings/notifications") view=crate::settings::SettingsNotifications/>
                        <Route path=path!("/settings/integrations") view=crate::settings::SettingsIntegrations/>
                        <Route path=path!("/settings/sources") view=crate::settings::SettingsSources/>
                        <Route path=path!("/settings/privacy") view=crate::settings::SettingsPrivacy/>
    <Route path=path!("/settings/imports") view=crate::imports::SettingsImports/>
                        <Route path=path!("/admin") view=crate::admin::Overview/>
                        <Route path=path!("/admin/instance") view=crate::admin::Instance/>
                        <Route path=path!("/admin/sso") view=crate::admin::SignInSso/>
                        <Route path=path!("/admin/users") view=crate::admin::Users/>
                        <Route path=path!("/admin/sources") view=crate::admin::Sources/>
                        <Route path=path!("/admin/storage") view=crate::admin::Storage/>
                        <Route path=path!("/admin/notifications") view=crate::admin::NotificationDefaults/>
                        <Route path=path!("/admin/tasks") view=crate::admin::Tasks/>
                        <Route path=path!("/admin/tasks/:id") view=crate::admin::TaskRunPage/>
                        <Route path=path!("/admin/audit") view=crate::admin::Audit/>
                        <Route path=path!("/dev/gallery") view=GalleryPage/>
                    </Routes>
                </crate::shell::AppShell>
            </Router>
        }
}

/// The signed-in user (shared resource).
pub type UserResource = Resource<Result<Option<contracts::UserDto>, ServerFnError>>;

/// The component gallery exists only in builds with the `gallery` feature (dev).
#[component]
fn GalleryPage() -> impl IntoView {
    #[cfg(feature = "gallery")]
    let page = view! { <crate::gallery::Gallery/> }.into_any();
    #[cfg(not(feature = "gallery"))]
    let page = view! { <crate::shell::NotFound/> }.into_any();
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UX0-8: user text in the hydration config cannot break out of its script block.
    #[test]
    fn the_config_json_has_no_angle_bracket() {
        let cfg = ClientConfig {
            display_name: "<!--<script></script>".into(),
            ..ClientConfig::default()
        };
        let json = config_json(&cfg);
        assert!(!json.contains('<'), "{json}");
        let back: ClientConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back, cfg);
    }
}
