//! The podcast source of the podcast sync (#37): the data source with the `Feeds`
//! capability (Podcast Index) through the governed client, on the background lane.

use std::sync::Arc;

use app::NewCatalogItem;
use app::ports::{HttpFetch, Lane};
use async_trait::async_trait;
use catalog_core::{Capability, ConnectorError, Ctx, Registry};
use domain::catalog::CatalogItem;
use integrations::gpodder::{FeedEpisode, PodcastSource};

pub struct RegistryPodcasts {
    registry: Registry,
    http: Arc<dyn HttpFetch>,
}

impl RegistryPodcasts {
    #[must_use]
    pub fn new(registry: Registry, http: Arc<dyn HttpFetch>) -> Self {
        Self { registry, http }
    }

    fn source(&self) -> Option<Arc<dyn catalog_core::Connector>> {
        self.registry
            .for_kind("podcast", Capability::Feeds)
            .into_iter()
            .find(|c| c.as_feeds().is_some())
    }

    fn ctx(&self) -> Ctx {
        Ctx::new(self.http.clone(), Lane::BackgroundRefresh)
    }
}

/// A source that is off or has no key answers like one that knows nothing: the feed waits
/// for the person ("Find it") instead of failing the job for ever.
fn unknown_when_off<T: Default>(r: Result<T, ConnectorError>) -> Result<T, String> {
    match r {
        Ok(v) => Ok(v),
        Err(ConnectorError::MissingCredentials(_) | ConnectorError::NotFound) => Ok(T::default()),
        Err(e) => Err(e.to_string()),
    }
}

#[async_trait]
impl PodcastSource for RegistryPodcasts {
    async fn by_feed_url(&self, url: &str) -> Result<Option<NewCatalogItem>, String> {
        let Some(c) = self.source() else {
            return Ok(None);
        };
        let Some(feeds) = c.as_feeds() else {
            return Ok(None);
        };
        let found = unknown_when_off(feeds.by_feed_url(&self.ctx(), url).await)?;
        Ok(found.as_ref().and_then(catalog_core::search::new_item))
    }

    async fn episodes(
        &self,
        item: &CatalogItem,
        feed_url: Option<&str>,
    ) -> Result<Vec<FeedEpisode>, String> {
        let Some(c) = self.source() else {
            return Ok(Vec::new());
        };
        let Some(feeds) = c.as_feeds() else {
            return Ok(Vec::new());
        };
        let id = item
            .external_ids
            .iter()
            .find(|x| x.namespace == c.info().id)
            .map(|x| x.value.clone());
        let list = unknown_when_off(
            feeds
                .feed_episodes(&self.ctx(), id.as_deref(), feed_url)
                .await,
        )?;
        Ok(list
            .into_iter()
            .map(|e| FeedEpisode {
                guid: e.guid,
                media_url: e.media_url,
                title: e.title,
                published: e
                    .published
                    .and_then(|t| chrono::DateTime::from_timestamp(t, 0)),
                season: e.season,
                number: e.number,
                duration_secs: e.duration_secs,
            })
            .collect())
    }
}
