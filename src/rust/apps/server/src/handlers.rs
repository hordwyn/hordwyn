//! Job handlers run by the worker role.

use std::sync::Arc;

use app::App;
use app::ports::{HttpFetch, Lane};
use async_trait::async_trait;
use catalog_core::Registry;
use domain::ids::ItemId;
use jobs::{Handler, Job, Worker, WorkerConfig};

use crate::Server;

/// Lane of catalog refreshes queued by page views (interactive) is kept; refreshes the
/// worker schedules itself run in this lane.
pub const REFRESH_LANE: Lane = Lane::BackgroundRefresh;

fn uuid_field(job: &Job, field: &str) -> Result<uuid::Uuid, String> {
    job.payload
        .get(field)
        .and_then(|v| v.as_str())
        .and_then(|s| uuid::Uuid::parse_str(s).ok())
        .ok_or_else(|| format!("payload field `{field}` missing or not a UUID"))
}

/// The source whose client fetches and stores the cover of `item`: the connector that gave
/// the address, else the one of the item's first external id. `None` means the server never
/// fetches it: an address a person typed (provenance `user`; every browser loads it by
/// itself, v1-plan.md 7, B5) and an address nobody answers for (no source: the fetch ran
/// under an empty connector name and failed).
fn cover_source(item: &domain::catalog::CatalogItem) -> Option<String> {
    let source = match item.provenance.get("cover_url") {
        Some(by) if by == app::USER_PROVENANCE => return None,
        Some(by) => Some(by.clone()),
        None => item.external_ids.first().map(|e| e.namespace.clone()),
    };
    source.filter(|s| !s.is_empty())
}

/// `catalog.refresh`: details from every connector, merge, store; then register the cover
/// as an asset (pinned if the item is in a library), unless it has no [`cover_source`].
///
/// Safe to run twice (#32, DEC-928): the cover asset is set with one conditional statement,
/// and only the run that set it pins the asset. Two runs at once register the same asset
/// (one row per address) and leave it pinned once.
struct Refresh {
    app: App,
    registry: Registry,
    http: Arc<dyn HttpFetch>,
    assets: Arc<assets::AssetService>,
}

#[async_trait]
impl Handler for Refresh {
    async fn run(&self, job: &Job) -> Result<(), String> {
        let id = ItemId(uuid_field(job, "item_id")?);
        catalog_core::refresh::refresh_item(
            &self.app,
            &self.registry,
            self.http.clone(),
            job.lane,
            id,
        )
        .await
        .map_err(|e| e.to_string())?;
        let item = self.app.catalog_item(id).await.map_err(|e| e.to_string())?;
        if item.cover_asset.is_none()
            && let Some(url) = &item.cover_url
            && let Some(connector) = cover_source(&item)
        {
            let in_library = self
                .app
                .item_in_any_library(id)
                .await
                .map_err(|e| e.to_string())?;
            let priority = if in_library {
                assets::FetchPriority::Library
            } else {
                assets::FetchPriority::Catalog
            };
            let asset = self
                .assets
                .register(assets::AssetKind::Cover, url, &connector, priority)
                .await
                .map_err(|e| e.to_string())?;
            // the claim comes first: a run that did not set the cover pins nothing
            let set = self
                .app
                .set_cover_asset_if_none(id, asset.id.to_string())
                .await
                .map_err(|e| e.to_string())?;
            if set && in_library {
                self.assets.pin(asset.id).await.map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}

/// `catalog.episodes`: per-episode release dates of one item, one call per season that needs
/// it, on the background lane it was queued on (WP4-7).
struct Episodes {
    app: App,
    registry: Registry,
    http: Arc<dyn HttpFetch>,
}

#[async_trait]
impl Handler for Episodes {
    async fn run(&self, job: &Job) -> Result<(), String> {
        let id = ItemId(uuid_field(job, "item_id")?);
        catalog_core::refresh::refresh_episodes(
            &self.app,
            &self.registry,
            self.http.clone(),
            job.lane,
            id,
        )
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
    }
}

/// `catalog.episode_names` (hourly): queue `catalog.episodes` for the library shows whose
/// names in a language in use are missing or older than five months (issue #10, DEC-887).
struct EpisodeNames {
    app: App,
    registry: Registry,
}

#[async_trait]
impl Handler for EpisodeNames {
    async fn run(&self, _job: &Job) -> Result<(), String> {
        let queued = catalog_core::refresh::queue_due_episode_names(&self.app, &self.registry)
            .await
            .map_err(|e| e.to_string())?;
        if !queued.is_empty() {
            tracing::info!(count = queued.len(), "episode names queued");
        }
        Ok(())
    }
}

/// `catalog.dates_refresh` (daily): queue a refresh of the tracked items whose dates may move
/// (#30, DEC-961). Safe to run twice: it only queues, one refresh per item (dedupe key).
struct DatesRefresh(App);

#[async_trait]
impl Handler for DatesRefresh {
    async fn run(&self, _job: &Job) -> Result<(), String> {
        let queued = self
            .0
            .queue_date_refreshes()
            .await
            .map_err(|e| e.to_string())?;
        if !queued.is_empty() {
            tracing::info!(count = queued.len(), "dates of tracked items queued");
        }
        Ok(())
    }
}

/// `release.notices` (hourly): the release notices of each person's day (#30, DEC-962). Safe
/// to run twice: every notice has a dedupe key.
struct ReleaseNotices(App);

#[async_trait]
impl Handler for ReleaseNotices {
    async fn run(&self, _job: &Job) -> Result<(), String> {
        self.0
            .send_release_notices()
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// `suggestions.refresh`: "Because you rated" of one person (`user_id`) or of everybody
/// (`{}`, daily), asked of the sources with ids only, never while a page loads (DEC-964).
/// Safe to run twice: a run replaces the person's stored suggestions.
struct Suggest {
    app: App,
    registry: Registry,
    http: Arc<dyn HttpFetch>,
}

#[async_trait]
impl Handler for Suggest {
    async fn run(&self, job: &Job) -> Result<(), String> {
        if job.payload.get("user_id").is_some() {
            let user = domain::ids::UserId(uuid_field(job, "user_id")?);
            catalog_core::suggest::refresh_suggestions(
                &self.app,
                &self.registry,
                self.http.clone(),
                user,
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
        } else {
            catalog_core::suggest::refresh_all(&self.app, &self.registry, self.http.clone())
                .await
                .map(|_| ())
                .map_err(|e| e.to_string())
        }
    }
}

struct FetchAsset(Arc<assets::AssetService>);

#[async_trait]
impl Handler for FetchAsset {
    async fn run(&self, job: &Job) -> Result<(), String> {
        let id = uuid_field(job, "asset_id")?;
        self.0
            .fetch(id)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// `import.run`. Safe to run twice (#32, DEC-928): a run claims the import before it handles
/// a row. When another run holds it (this job was claimed again while the first worker
/// still runs, or soon after it died), this one waits, with its lease renewed, until that
/// run has finished or has not saved for `importers::RUN_STALE_MINUTES`, and then finishes
/// what is left. A run whose import was taken over stops and leaves the rest to the other.
struct Import(Arc<importers::Importer>);

/// Pause between two tries to take an import another run holds.
const IMPORT_HELD_RETRY: std::time::Duration = std::time::Duration::from_secs(20);

#[async_trait]
impl Handler for Import {
    async fn run(&self, job: &Job) -> Result<(), String> {
        use importers::ImportError::Conflict;
        let id = uuid_field(job, "import_id")?;
        loop {
            match self.0.run(id).await {
                Ok(_) => return Ok(()),
                Err(Conflict { code, .. }) if code == importers::RUN_TAKEN_OVER => return Ok(()),
                Err(Conflict { code, .. }) if code == importers::RUN_HELD => {
                    tokio::time::sleep(IMPORT_HELD_RETRY).await;
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

/// `integrations.sync`: poll one connected server (package F). Safe to run twice (#32): a run
/// claims the connection before it reads anything; a second run finds it claimed and ends,
/// and the steps carry op ids from the server's own times (DEC-940).
struct ConnectionSync(Arc<integrations::connections::Connections>);

#[async_trait]
impl Handler for ConnectionSync {
    async fn run(&self, job: &Job) -> Result<(), String> {
        let id = uuid_field(job, "connection_id")?;
        self.0.sync(id).await.map(|_| ()).map_err(|e| e.to_string())
    }
}

/// `gpodder.process`: handle what a person's podcast apps uploaded (#37). Safe to run twice:
/// a feed lookup is stored once, an episode is logged with its op id, episode numbers are
/// given under a lock per podcast (DEC-966, DEC-967).
struct GpodderProcess(Arc<integrations::gpodder::Gpodder>);

#[async_trait]
impl Handler for GpodderProcess {
    async fn run(&self, job: &Job) -> Result<(), String> {
        let user = domain::ids::UserId(uuid_field(job, "user_id")?);
        self.0
            .process(user)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// `integrations.sync_due` (cron, every minute): queue the sync of every connection that is
/// due; the queue holds one sync per connection (dedupe key).
struct ConnectionsDue(Arc<integrations::connections::Connections>);

#[async_trait]
impl Handler for ConnectionsDue {
    async fn run(&self, _job: &Job) -> Result<(), String> {
        self.0
            .queue_due()
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}
struct Evict(Arc<assets::StorageBudget>);

#[async_trait]
impl Handler for Evict {
    async fn run(&self, _job: &Job) -> Result<(), String> {
        self.0.evict().await.map(|_| ()).map_err(|e| e.to_string())
    }
}

struct Deliver(Arc<notify::Deliverer>);

#[async_trait]
impl Handler for Deliver {
    async fn run(&self, job: &Job) -> Result<(), String> {
        self.0.deliver(uuid_field(job, "delivery_id")?).await
    }
}

struct Digest(Arc<notify::Deliverer>);

#[async_trait]
impl Handler for Digest {
    async fn run(&self, job: &Job) -> Result<(), String> {
        let until = serde_json::from_value(job.payload["until"].clone())
            .map_err(|e| format!("job payload `until`: {e}"))?;
        self.0.digest(uuid_field(job, "channel_id")?, until).await
    }
}

/// `admin.audit_retention`: delete audit rows older than 365 days (OD-13), expired
/// password reset links (UX3-12) and task runs older than 90 days (#34).
struct AuditRetention(api::admin::AdminApi, auth::Auth);

#[async_trait]
impl Handler for AuditRetention {
    async fn run(&self, _job: &Job) -> Result<(), String> {
        let n = api::admin::purge_audit(self.0.store.as_ref(), chrono::Utc::now())
            .await
            .map_err(|e| e.to_string())?;
        if n > 0 {
            tracing::info!(count = n, "deleted audit rows past the retention period");
        }
        let n = self
            .1
            .purge_password_resets()
            .await
            .map_err(|e| e.to_string())?;
        if n > 0 {
            tracing::info!(count = n, "deleted expired password reset links");
        }
        if let Some(q) = &self.0.queue {
            let before = chrono::Utc::now() - chrono::Duration::days(jobs::tasks::KEEP_DAYS);
            let n = q.purge_task_runs(before).await.map_err(|e| e.to_string())?;
            if n > 0 {
                tracing::info!(count = n, "deleted task runs past the retention period");
            }
        }
        Ok(())
    }
}

/// `secrets.rewrap`: move values on an old key version to the active one (nightly while
/// any is left; counts only, never values).
///
/// Safe to run twice (#32, DEC-928): each value is moved by exactly one run (the update
/// names the old value), and the audit row is written only by a run that moved a value. A
/// run that finds only values no loaded key opens writes none: they stay in the attention
/// block of Admin > Security.
struct Rewrap(api::admin::AdminApi);

#[async_trait]
impl Handler for Rewrap {
    async fn run(&self, _job: &Job) -> Result<(), String> {
        let r = api::admin::rewrap_all(&self.0)
            .await
            .map_err(|e| e.to_string())?;
        if r.rewrapped > 0 || r.locked > 0 {
            tracing::info!(
                rewrapped = r.rewrapped,
                locked = r.locked,
                "re-wrapped stored secrets"
            );
        }
        if r.rewrapped > 0 {
            let entry = auth::admin::AuditEntry {
                id: uuid::Uuid::now_v7(),
                at: chrono::Utc::now(),
                actor_id: None,
                actor_kind: auth::admin::ActorKind::System,
                actor_name: None,
                action: "secrets.rewrapped".into(),
                target_type: None,
                target_id: None,
                detail: serde_json::json!({
                    "rewrapped": r.rewrapped, "locked": r.locked, "key_version": self.0.keys.active()
                }),
                client_addr: None,
                request_id: None,
            };
            self.0
                .store
                .audit(&entry)
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

/// `admin.probes`: the Overview health rows, every minute on the background lane (DEC-285).
struct Probes(api::ApiState);

#[async_trait]
impl Handler for Probes {
    async fn run(&self, _job: &Job) -> Result<(), String> {
        api::admin::run_probes(&self.0)
            .await
            .map(|_| ())
            .map_err(|e| e.message)
    }
}

/// `usage.funnel_daily`: one `metrics` event per flow of yesterday, then the 180-day
/// retention of the funnel totals (WP4-5).
struct UsageDaily(api::ApiState);

#[async_trait]
impl Handler for UsageDaily {
    async fn run(&self, _job: &Job) -> Result<(), String> {
        api::usage::daily(&self.0, chrono::Utc::now().date_naive())
            .await
            .map(|_| ())
            .map_err(|e| e.message)
    }
}

/// `catalog.retention`: catalog data of sources whose terms limit caching (TMDB 1.C) is
/// refreshed, or purged with its stored cover when no refresh is possible; stale stored
/// provider responses older than the same age go too (DEC-453).
struct Retention {
    app: App,
    registry: Registry,
    assets: Arc<assets::AssetService>,
    cache: catalog_core::cache::HttpCache,
    max_age_days: u32,
}

#[async_trait]
impl Handler for Retention {
    async fn run(&self, _job: &Job) -> Result<(), String> {
        let report = catalog_core::retention::sweep(&self.app, &self.registry, self.max_age_days)
            .await
            .map_err(|e| e.to_string())?;
        for id in &report.refreshed {
            // the stored image is as old as the data: fetch it again with it
            let item = self
                .app
                .catalog_item(*id)
                .await
                .map_err(|e| e.to_string())?;
            if let Some(asset) = item
                .cover_asset
                .as_deref()
                .and_then(|a| uuid::Uuid::parse_str(a).ok())
            {
                self.assets
                    .refetch(asset)
                    .await
                    .map_err(|e| e.to_string())?;
            }
        }
        for p in report.purged.iter().chain(&report.deleted) {
            if let Some(asset) = p
                .cover_asset
                .as_deref()
                .and_then(|a| uuid::Uuid::parse_str(a).ok())
            {
                self.assets.forget(asset).await.map_err(|e| e.to_string())?;
            }
        }
        let before = self.app.clock.now() - chrono::Duration::days(i64::from(self.max_age_days));
        let responses = self
            .cache
            .purge_stale_before(before)
            .await
            .map_err(|e| e.to_string())?;
        let changed = report.refreshed.len()
            + report.purged.len()
            + report.deleted.len()
            + report.refetched.len();
        if changed > 0 || responses > 0 {
            tracing::info!(
                refreshed = report.refreshed.len(),
                purged = report.purged.len(),
                deleted = report.deleted.len(),
                refetched = report.refetched.len(),
                responses,
                "catalog retention"
            );
        }
        Ok(())
    }
}

/// Cron entries of the admin jobs (registered when a worker starts).
pub async fn schedule_admin_jobs(s: &Server) {
    let now = chrono::Utc::now();
    for (name, cron, kind) in [
        (
            "admin.audit_retention",
            "17 3 * * *",
            crate::admin_wiring::AUDIT_RETENTION_JOB,
        ),
        (
            "secrets.rewrap",
            "37 3 * * *",
            crate::admin_wiring::REWRAP_JOB,
        ),
        ("admin.probes", "* * * * *", crate::admin_wiring::PROBES_JOB),
        (
            "usage.funnel_daily",
            "47 3 * * *",
            crate::admin_wiring::USAGE_DAILY_JOB,
        ),
        (
            "catalog.retention",
            "41 * * * *",
            catalog_core::retention::RETENTION_JOB,
        ),
        (
            "catalog.episode_names",
            "23 * * * *",
            catalog_core::refresh::EPISODE_NAMES_JOB,
        ),
        (
            "integrations.sync_due",
            "* * * * *",
            integrations::connections::DUE_JOB,
        ),
        ("catalog.dates_refresh", "29 4 * * *", app::DATES_JOB),
        ("release.notices", "11 * * * *", app::NOTICES_JOB),
        ("suggestions.refresh", "53 4 * * *", app::SUGGEST_JOB),
    ] {
        if let Err(e) = s
            .queue
            .schedule(
                name,
                cron,
                Lane::BackgroundRefresh,
                kind,
                serde_json::json!({}),
                now,
            )
            .await
        {
            tracing::warn!(error = %e, name, "scheduling a cron job failed");
        }
    }
}

/// The handler of the task executor's jobs (#34): the catalog commands on the server's
/// parts, so a run uses its registry and governed client.
fn task_job(s: &Server) -> Arc<crate::tasks::TaskJob> {
    Arc::new(crate::tasks::TaskJob {
        env: Arc::new(crate::tasks::TaskEnv {
            catalog: crate::book_stubs::Catalog::from_parts(
                s.app.clone(),
                &s.registry,
                s.http.clone(),
                s.pool.clone(),
                &s.config,
            ),
            pool: s.pool.clone(),
            config: s.config.clone(),
        }),
        queue: s.queue.clone(),
        audit: s.api.admin.as_ref().map(|a| a.store.clone()),
    })
}

pub fn worker(s: &Server) -> Worker {
    let podcasts = s.api.podcast_sync.as_ref().map(|p| p.sync.clone());
    let podcasts = podcasts.expect("the podcast sync is wired");
    let connections = s
        .api
        .connections
        .clone()
        .expect("connected servers are wired");
    let cfg = WorkerConfig {
        concurrency: usize::try_from(s.config.jobs.concurrency).unwrap_or(4),
        shutdown_grace: std::time::Duration::from_secs(s.config.jobs.shutdown_grace_secs),
        ..WorkerConfig::default()
    };
    let mut w = Worker::new(s.queue.clone(), cfg);
    let tasks = task_job(s);
    w = w
        .handle(jobs::tasks::DRY_RUN_JOB, tasks.clone())
        .handle(jobs::tasks::APPLY_JOB, tasks);
    if let Some(a) = &s.api.admin {
        w = w
            .handle(
                crate::admin_wiring::AUDIT_RETENTION_JOB,
                Arc::new(AuditRetention(a.clone(), s.api.auth.clone())),
            )
            .handle(crate::admin_wiring::REWRAP_JOB, Arc::new(Rewrap(a.clone())))
            .handle(
                crate::admin_wiring::PROBES_JOB,
                Arc::new(Probes(s.api.clone())),
            )
            .handle(
                crate::admin_wiring::USAGE_DAILY_JOB,
                Arc::new(UsageDaily(s.api.clone())),
            );
    }
    w.handle(
        app::REFRESH_JOB,
        Arc::new(Refresh {
            app: s.app.clone(),
            registry: s.registry.clone(),
            http: s.http.clone(),
            assets: s.assets.clone(),
        }),
    )
    .handle(
        app::EPISODES_JOB,
        Arc::new(Episodes {
            app: s.app.clone(),
            registry: s.registry.clone(),
            http: s.http.clone(),
        }),
    )
    .handle(
        catalog_core::refresh::EPISODE_NAMES_JOB,
        Arc::new(EpisodeNames {
            app: s.app.clone(),
            registry: s.registry.clone(),
        }),
    )
    .handle(
        catalog_core::retention::RETENTION_JOB,
        Arc::new(Retention {
            app: s.app.clone(),
            registry: s.registry.clone(),
            assets: s.assets.clone(),
            cache: catalog_core::cache::HttpCache {
                index: Arc::new(catalog_core::pg::PgCacheIndex::new(s.pool.clone())),
                blobs: s.budget.clone(),
            },
            max_age_days: s.config.jobs.catalog_max_age_days,
        }),
    )
    .handle(assets::FETCH_JOB, Arc::new(FetchAsset(s.assets.clone())))
    .handle(assets::EVICT_JOB, Arc::new(Evict(s.budget.clone())))
    .handle(
        importers::IMPORT_JOB,
        Arc::new(Import(s.api.importer.clone().expect("importer is wired"))),
    )
    .handle(notify::DELIVER_JOB, Arc::new(Deliver(s.deliverer.clone())))
    .handle(notify::DIGEST_JOB, Arc::new(Digest(s.deliverer.clone())))
    .handle(
        integrations::connections::SYNC_JOB,
        Arc::new(ConnectionSync(connections.clone())),
    )
    .handle(
        integrations::connections::DUE_JOB,
        Arc::new(ConnectionsDue(connections)),
    )
    .handle(
        integrations::gpodder::PROCESS_JOB,
        Arc::new(GpodderProcess(podcasts)),
    )
    .handle(app::DATES_JOB, Arc::new(DatesRefresh(s.app.clone())))
    .handle(app::NOTICES_JOB, Arc::new(ReleaseNotices(s.app.clone())))
    .handle(
        app::SUGGEST_JOB,
        Arc::new(Suggest {
            app: s.app.clone(),
            registry: s.registry.clone(),
            http: s.http.clone(),
        }),
    )
}

#[cfg(test)]
mod tests {
    use domain::catalog::{CatalogItem, EntityState, ExternalId};

    use super::cover_source;

    fn item(ids: &[&str], cover_by: Option<&str>) -> CatalogItem {
        CatalogItem {
            id: domain::ids::ItemId(uuid::Uuid::nil()),
            kind: domain::kind::KindId::new("movie").unwrap(),
            title: "x".into(),
            original_title: None,
            year: None,
            description: None,
            cover_asset: None,
            cover_url: Some("https://img.example/a.jpg".into()),
            external_ids: ids.iter().map(|ns| ExternalId::new(*ns, "1")).collect(),
            attributes: serde_json::json!({}),
            provenance: cover_by
                .map(|by| ("cover_url".to_string(), by.to_string()))
                .into_iter()
                .collect(),
            state: EntityState::Full,
            fetched_at: None,
            fresh_until: None,
            popularity: None,
        }
    }

    #[test]
    fn a_cover_a_person_typed_has_no_source_to_fetch_it() {
        // B5: also when the item holds ids of a source (a corrected cover)
        assert_eq!(cover_source(&item(&[], Some("user"))), None);
        assert_eq!(cover_source(&item(&["tmdb"], Some("user"))), None);
        // nobody answers for the address: no fetch under an empty name
        assert_eq!(cover_source(&item(&[], None)), None);
        assert_eq!(cover_source(&item(&[], Some(""))), None);
        // a source's cover is fetched by that source's client
        assert_eq!(
            cover_source(&item(&["tmdb"], Some("tvdb"))).as_deref(),
            Some("tvdb")
        );
        assert_eq!(
            cover_source(&item(&["igdb"], None)).as_deref(),
            Some("igdb")
        );
    }
}
