//! Use-cases and ports (traits). Depends on `domain` only (+ async-trait, thiserror).
//!
//! [`App`] holds one adapter per port and exposes every use-case as an async method. The
//! REST API, server functions, importers and the sync endpoint all call these methods.
#![deny(unsafe_code)]

mod activity;
mod backfill;
mod browse;
mod bulk;
mod campaigns;
mod catalog;
mod companions;
mod cursor;
mod editions;
mod episodes;
mod error;
mod game_groups;
mod goals;
mod library;
mod list_copies;
mod lists;
mod manual;
mod next_step;
mod people;
mod plays;
pub mod ports;
mod run_rules;
mod sessions;
mod sharing;
mod sheets;
mod stats;
pub mod time_zone;
mod titles;
mod upcoming;
mod users;

use std::sync::Arc;

pub use activity::{
    ActivityPage, ActivityPerson, ActivityPlay, ActivityQuery, ActivityRow, ActivityType, ItemPlay,
    MAX_ACTIVITY_PAGE, MAX_ITEM_PLAYS,
};
pub use backfill::{BackfillGap, SessionBackfill};
pub use browse::{
    CountCell, DEFAULT_PAGE, LibraryCounts, LibraryPage, LibraryQuery, LibraryRow, TagCount,
    UpNext, UpNextReason, series_of,
};
pub use bulk::{
    BulkFailure, BulkOp, BulkOutcome, BulkUndo, EntrySnapshot, MAX_BULK, MAX_UNDO_BYTES, StatusBack,
};
pub use campaigns::{
    CampaignChange, CampaignPlayView, CampaignView, MAX_CAMPAIGN_NAME, NewCampaign,
};
pub use catalog::{
    CatalogRefresh, ITEM_WATCH_SECS, MAX_PAGE_COUNT, MAX_TITLE_CHARS, NewCatalogItem, REFRESH_JOB,
    USER_PROVENANCE,
};
pub use editions::{
    EDITION_KINDS, EditionChoice, ISBN as EDITION_ISBN, MAX_EDITION_TEXT, ManualEdition,
    NewEdition, for_reader,
};
pub use episodes::{
    EPISODES_JOB, EPISODES_MAX_AGE_DAYS, SWEEP_PAUSE_HOURS, SWEEP_PAUSE_MAX_HOURS, SeasonFetch,
    SeasonKey, episode_languages, original_language, season_keys, season_needs_fetch,
    sweep_pause_hours,
};
pub use error::{AppError, AppResult};
pub use game_groups::{GameGroupInput, GameGroupView};
pub use goals::{ComparePair, GoalProgress, NewGoal, YearCompare, same_day_last_year};
pub use library::{MAX_EARLIER_PASSES, UNDO_WINDOW_HOURS, last_view_language};
pub use list_copies::{NewList, NextInOrder, OriginCompare};
pub use manual::{
    ItemDetails, MAX_COVER_URL_CHARS, MAX_TITLED, MAX_YEARS_AHEAD, checked_cover_url,
};
pub use next_step::{
    NextStep, Rewatch, episode_view_counts, first_step, next_step, pass_at, rewatch, times,
};
pub use people::{CompanionStats, MergeSuggestion, MostPlayed, StatItem, suggest_merges};
pub use plays::PlayTotals;
pub use sessions::{NewSession, view_session_id};
pub use sharing::ShareOfferView;
pub use sheets::{FieldStat, GroupStat, SHEET_KIND, SheetInput, SheetStats, SheetView};
pub use stats::{
    Amounts, Bucket, GroupTotals, KindAmounts, KindTotals, MonthAmounts, SeriesPoint, StatsTotals,
    Totals, UNDATED, month_amounts, window_amounts,
};
pub use titles::{InstanceLanguage, UI_LANGUAGES, cleaned_titles, search_titles};
pub use upcoming::{
    DATES_BATCH, DATES_EVERY_DAYS, DATES_JOB, HOME_DAYS, HOME_ROWS, NOTICES_JOB, PAGE_DAYS,
    SUGGEST_JOB, SUGGEST_KINDS, SUGGEST_MIN_RATING, UpcomingRow,
};

use domain::Timestamp;
use domain::hlc::Hlc;
use ports::{
    AppEvent, CatalogRepo, Clock, CompanionRepo, EditionRepo, EventBus, IdGen, InviteRepo,
    JobQueue, KindCatalog, LibraryRepo, LinkRequestRepo, ListRepo, Notification, Notifications,
    PlanRepo, ProgressRepo, ReviewRepo, SessionRepo, SheetRepo, UserRepo,
};

/// How far ahead of the server clock a client's HLC stamp may be (5 minutes).
pub const MAX_CLOCK_DRIFT_MS: u64 = 5 * 60 * 1000;

/// Repository adapters, one per aggregate.
#[derive(Clone)]
pub struct Repos {
    pub users: Arc<dyn UserRepo>,
    pub companions: Arc<dyn CompanionRepo>,
    pub link_requests: Arc<dyn LinkRequestRepo>,
    pub invites: Arc<dyn InviteRepo>,
    pub catalog: Arc<dyn CatalogRepo>,
    pub editions: Arc<dyn EditionRepo>,
    pub library: Arc<dyn LibraryRepo>,
    pub progress: Arc<dyn ProgressRepo>,
    pub reviews: Arc<dyn ReviewRepo>,
    pub lists: Arc<dyn ListRepo>,
    pub sessions: Arc<dyn SessionRepo>,
    pub plan: Arc<dyn PlanRepo>,
    pub sheets: Arc<dyn SheetRepo>,
}

/// The application core: use-cases over ports.
#[derive(Clone)]
pub struct App {
    pub repos: Repos,
    pub kinds: Arc<dyn KindCatalog>,
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn IdGen>,
    pub events: Arc<dyn EventBus>,
    pub jobs: Arc<dyn JobQueue>,
    pub notifications: Arc<dyn Notifications>,
    /// The instance language (#17), shared with the source registry and the notification
    /// texts.
    pub instance_language: InstanceLanguage,
}

impl App {
    fn now(&self) -> Timestamp {
        self.clock.now()
    }

    /// HLC stamp for a write: the client's stamp if it sent one, else a fresh server stamp.
    /// Client stamps more than [`MAX_CLOCK_DRIFT_MS`] ahead of the server are not trusted: a
    /// device with a wrong clock would otherwise win every later write and drag the server
    /// clock along (DEC-126). Such writes get a fresh server stamp instead.
    fn stamp(&self, client: Option<Hlc>) -> Hlc {
        let now_ms = u64::try_from(self.now().timestamp_millis()).unwrap_or(0);
        match client {
            Some(h) if h.wall_ms <= now_ms.saturating_add(MAX_CLOCK_DRIFT_MS) => {
                self.clock.observe(h);
                h
            }
            _ => self.clock.hlc(),
        }
    }

    fn uuid(&self) -> uuid::Uuid {
        self.ids.new_id()
    }

    async fn publish(&self, event: AppEvent) {
        self.events.publish(event).await;
    }

    async fn notify(&self, n: Notification) {
        self.notifications.emit(n).await;
    }
}
