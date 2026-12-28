//! Coming up (#30, DEC-961, DEC-962): what comes out for the items a person tracks, the
//! daily queue that keeps those dates fresh, and the release notices.

use chrono::NaiveDate;
use domain::catalog::CatalogItem;
use domain::ids::{ItemId, UserId};
use domain::kind::Status;
use domain::user::Actor;

use crate::ports::{Audience, Lane, NewJob, Notification, Reach, ReleaseRow, ReleaseWhat, Subject};
use crate::{App, AppResult, REFRESH_JOB};

/// The daily job that queues a refresh of the tracked items whose dates may move (shows
/// still airing, movies not out yet), each about once a week (review X-10, H-3).
pub const DATES_JOB: &str = "catalog.dates_refresh";
/// Items queued per run of [`DATES_JOB`].
pub const DATES_BATCH: u32 = 200;
/// An item is refreshed again by [`DATES_JOB`] once its data is this old.
pub const DATES_EVERY_DAYS: i64 = 6;
/// The hourly job that sends the release notices of the day (T6, review H-4).
pub const NOTICES_JOB: &str = "release.notices";
/// Days back a notice is still sent for (a run missed during maintenance mode).
pub const NOTICES_LOOKBACK_DAYS: i64 = 1;
/// "Coming up" on Home: the next 7 days, at most 5 rows (T5).
pub const HOME_DAYS: u32 = 7;
pub const HOME_ROWS: usize = 5;
/// The Upcoming page and the calendar feed: the next 90 days.
pub const PAGE_DAYS: u32 = 90;

/// One row of Coming up: an item's release on a day. Episodes of one show on one day are
/// one row (`count` of them, from `season`/`episode` to `last_episode`).
#[derive(Debug, Clone, PartialEq)]
pub struct UpcomingRow {
    pub date: NaiveDate,
    /// In the reader's title language (DEC-955).
    pub item: CatalogItem,
    pub what: ReleaseWhat,
    pub count: u32,
    pub last_episode: Option<u32>,
    /// The episode's name in the reader's language (one episode only).
    pub episode_name: Option<String>,
    pub status: Option<Status>,
}

/// Episodes of one show on one day collapse into one row; others stay as they are.
fn collapse(rows: Vec<ReleaseRow>) -> Vec<(ReleaseRow, u32, Option<u32>)> {
    let mut out: Vec<(ReleaseRow, u32, Option<u32>)> = Vec::new();
    for r in rows {
        if let ReleaseWhat::Episode { number, .. } = r.what
            && let Some(last) = out.last_mut()
            && last.0.item == r.item
            && last.0.date == r.date
            && matches!(last.0.what, ReleaseWhat::Episode { .. })
        {
            last.1 += 1;
            last.2 = Some(number);
            continue;
        }
        out.push((r, 1, None));
    }
    out
}

impl App {
    /// The person's local today.
    async fn local_today(&self, user: UserId) -> AppResult<NaiveDate> {
        let zone = self.user_zone(user).await?;
        Ok(zone.local(self.now()).date())
    }

    /// What comes out for the actor from today on for `days` days (T5): episodes, new
    /// seasons and release dates of the items they track (library entries not Dropped,
    /// items of their own lists), by day; episodes of one show on one day are one row.
    /// Read from stored dates only (no source is asked).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn upcoming(&self, actor: Actor, days: u32) -> AppResult<Vec<UpcomingRow>> {
        let from = self.local_today(actor.user_id).await?;
        let to = from + chrono::Duration::days(i64::from(days.max(1)) - 1);
        self.upcoming_between(actor.user_id, from, to).await
    }

    /// [`App::upcoming`] between two days (both included).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn upcoming_between(
        &self,
        user: UserId,
        from: NaiveDate,
        to: NaiveDate,
    ) -> AppResult<Vec<UpcomingRow>> {
        let rows = collapse(self.repos.plan.releases(user, from, to).await?);
        let ids: Vec<ItemId> = rows.iter().map(|(r, _, _)| r.item).collect();
        let mut items = self.repos.catalog.get_many(&ids).await?;
        self.titles_for(user, &mut items).await?;
        let keys: Vec<(ItemId, u32, u32)> = rows
            .iter()
            .filter(|(_, count, _)| *count == 1)
            .filter_map(|(r, _, _)| match r.what {
                ReleaseWhat::Episode { season, number } => Some((r.item, season, number)),
                _ => None,
            })
            .collect();
        let instance = self.instance_language.get();
        let names = self
            .episode_names(user, instance.as_deref(), &keys)
            .await
            .unwrap_or_default();
        Ok(rows
            .into_iter()
            .filter_map(|(r, count, last_episode)| {
                let item = items.iter().find(|i| i.id == r.item)?.clone();
                let episode_name = match r.what {
                    ReleaseWhat::Episode { season, number } if count == 1 => {
                        names.get(&(r.item, season, number)).cloned()
                    }
                    _ => None,
                };
                Some(UpcomingRow {
                    date: r.date,
                    item,
                    what: r.what,
                    count,
                    last_episode,
                    episode_name,
                    status: r.status,
                })
            })
            .collect())
    }

    /// [`DATES_JOB`]: queue a refresh (background lane, one per item) of the tracked items
    /// whose dates may move and whose data is [`DATES_EVERY_DAYS`] old. The refresh then
    /// queues the episode fetch of new seasons as usual. Safe to run twice (the queue holds
    /// one refresh per item). Returns the items queued.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn queue_date_refreshes(&self) -> AppResult<Vec<ItemId>> {
        let now = self.now();
        let due = self
            .repos
            .plan
            .dates_to_refresh(
                now.date_naive(),
                now - chrono::Duration::days(DATES_EVERY_DAYS),
                DATES_BATCH,
            )
            .await?;
        for id in &due {
            self.jobs
                .enqueue(NewJob {
                    lane: Lane::BackgroundRefresh,
                    kind: REFRESH_JOB.into(),
                    payload: serde_json::json!({ "item_id": id }),
                    dedupe_key: Some(format!("{REFRESH_JOB}:{id}")),
                    priority: 0,
                    run_at: None,
                })
                .await
                .map_err(|e| crate::ports::RepoError::Backend(e.to_string()))?;
        }
        Ok(due)
    }

    /// [`NOTICES_JOB`]: the release notices of each person's today (and of yesterday, for a
    /// run that was missed), over stored dates:
    /// - "new episode" for shows In progress, Planned or Paused: one notice per show and
    ///   day ("8 new episodes of ...", review H-4), on by default (T6: everybody, members of
    ///   before the upgrade included, unless they turned it off);
    /// - "item released" for a tracked movie, game or book on its date, and "release date
    ///   changed" when a stored future date moved: for people who subscribed.
    ///
    /// Each notice has a dedupe key, so a second run (or two at once) sends nothing new
    /// (#32). Returns the notices emitted (before dedupe).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn send_release_notices(&self) -> AppResult<usize> {
        let mut sent = 0;
        for user in self.repos.users.list().await? {
            let today = self.local_today(user.id).await?;
            let from = today - chrono::Duration::days(NOTICES_LOOKBACK_DAYS);
            for row in self.upcoming_between(user.id, from, today).await? {
                if let Some(n) = release_notice(user.id, &row) {
                    self.notify(n).await;
                    sent += 1;
                }
            }
        }
        // moved dates: compared with what the last run saw, then remembered
        let today = self.now().date_naive();
        for (item, _seen, now) in self.repos.plan.moved_release_dates().await? {
            if now < today {
                continue;
            }
            for user in self.repos.plan.users_tracking(item).await? {
                let titled = self.title_for(user, self.catalog_item(item).await?).await?;
                self.notify(
                    Notification::new(
                        "release.date_changed",
                        Audience::Users(vec![user]),
                        format!("date:{item}:{now}"),
                    )
                    .arg("title", titled.title.clone())
                    .arg("date", now.format("%Y-%m-%d").to_string())
                    .subject(subject(&titled))
                    .link(format!("/items/{item}"))
                    .reach(Reach::Subscribed),
                )
                .await;
                sent += 1;
            }
        }
        self.repos.plan.see_release_dates(today, self.now()).await?;
        Ok(sent)
    }
}

fn subject(item: &CatalogItem) -> Subject {
    Subject {
        kind: Some(item.kind.to_string()),
        item: Some(item.id),
        ..Subject::default()
    }
}

/// The notice of one Coming up row, if it gets one.
fn release_notice(user: UserId, row: &UpcomingRow) -> Option<Notification> {
    let item = &row.item;
    match row.what {
        ReleaseWhat::Episode { season, number } => {
            let watching = row.status.as_ref().is_some_and(|s| {
                matches!(
                    s.as_str(),
                    Status::IN_PROGRESS | Status::PLANNED | Status::PAUSED
                )
            });
            watching.then(|| {
                Notification::new(
                    "release.episode",
                    Audience::Users(vec![user]),
                    format!("episodes:{}:{}", item.id, row.date),
                )
                .arg("title", item.title.clone())
                .arg("season", season)
                .arg("episode", number)
                .arg("count", row.count)
                .subject(subject(item))
                .link(format!("/items/{}", item.id))
                .reach(Reach::UnlessMuted)
            })
        }
        ReleaseWhat::Item => Some(
            Notification::new(
                "release.item_released",
                Audience::Users(vec![user]),
                format!("released:{}:{}", item.id, row.date),
            )
            .arg("title", item.title.clone())
            .subject(subject(item))
            .link(format!("/items/{}", item.id))
            .reach(Reach::Subscribed),
        ),
        ReleaseWhat::Season { .. } => None,
    }
}

/// The job that refreshes the stored "Because you rated" suggestions (T7, DEC-964): `{}`
/// for everybody (daily), `{"user_id": ...}` for one person (after a high rating).
pub const SUGGEST_JOB: &str = "suggestions.refresh";
/// The lowest rating (0..=100) that seeds suggestions: 7 of 10.
pub const SUGGEST_MIN_RATING: u8 = 70;
/// The kinds suggestions are asked for in 1.2.0 (T7: TMDB recommendations).
pub const SUGGEST_KINDS: [&str; 2] = ["movie", "show"];

impl App {
    /// A rating of [`SUGGEST_MIN_RATING`] or more on a movie or show queues the person's
    /// suggestions afresh (background lane; the queue holds one per person). Best effort.
    pub(crate) async fn queue_suggestions_after(
        &self,
        actor: Actor,
        entry: &domain::library::LibraryEntry,
    ) {
        let high = entry
            .rating
            .value
            .is_some_and(|r| r.value() >= SUGGEST_MIN_RATING);
        if !high || !SUGGEST_KINDS.contains(&entry.kind.as_str()) {
            return;
        }
        let _ = self
            .jobs
            .enqueue(NewJob {
                lane: Lane::BackgroundRefresh,
                kind: SUGGEST_JOB.into(),
                payload: serde_json::json!({ "user_id": actor.user_id }),
                dedupe_key: Some(format!("{SUGGEST_JOB}:{}", actor.user_id)),
                priority: 0,
                run_at: None,
            })
            .await;
    }
}

impl App {
    /// The stored "Because you rated" suggestions of the actor that are still new to them:
    /// not in their library (they may have added one since) and not in `skip`.
    ///
    /// # Errors
    /// Storage errors.
    pub async fn suggestions_for(
        &self,
        actor: Actor,
        skip: &std::collections::HashSet<ItemId>,
    ) -> AppResult<Vec<crate::ports::Suggestion>> {
        let rows = self.repos.plan.suggestions(actor.user_id).await?;
        let ids: Vec<ItemId> = rows.iter().map(|r| r.item).collect();
        let owned: std::collections::HashSet<ItemId> = self
            .repos
            .library
            .entries_for(actor.user_id, &ids)
            .await?
            .into_iter()
            .map(|e| e.item_id)
            .collect();
        Ok(rows
            .into_iter()
            .filter(|r| !owned.contains(&r.item) && !skip.contains(&r.item))
            .collect())
    }
}
