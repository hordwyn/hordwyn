//! The server's integration tests, one test binary (DEC-565): every file here is a module, so
//! the server is linked once instead of once per file. Run one module with
//! `cargo test -p server --test it -- item_page::`.
//!
//! Tests of all modules run as parallel threads of one process: nothing here may change
//! process-wide state (environment variables, the working directory, a global subscriber) or
//! use a fixed port, file or database name.

mod support;

mod about;
mod access_tokens;
mod admin;
mod admin_fns;
mod admin_pages;
mod archive;
mod auth_pages;
mod body_limit;
mod books;
mod brand;
mod cli;
mod connections;
mod editions;
mod episode_names;
mod gpodder;
mod home_page;
mod i18n_context;
mod imports;
mod instance;
mod item_page;
mod latency;
mod library_page;
mod load;
mod maintenance;
mod manual;
mod member_pin;
mod notifications;
mod offline;
mod oidc;
mod ops;
mod phase1_fns;
mod read_timeout;
mod retention;
mod run_twice;
mod search_language;
mod security_headers;
mod setup_page;
mod sharing;
mod sheets;
mod shell;
mod ssr_routes;
mod tasks;
mod titles;
#[cfg(feature = "tmdb")]
mod upcoming;
mod upgrade_seed;
mod usage;
mod webhook;
