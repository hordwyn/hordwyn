#![cfg(feature = "podcastindex")]
//! Podcast Index connector against synthetic fixtures (see docs/connectors/podcastindex.md).

use std::path::Path;
use std::sync::Arc;

use app::ports::Lane;
use catalog_core::{Ctx, Details, DetailsRequest, ImageKind, Search, SearchRequest};
use connectors::podcastindex::{PodcastIndex, signature};
use domain::catalog::ExternalId;
use testkit::ReplayHttp;

#[tokio::test]
async fn search_details_and_signed_requests() {
    let http = Arc::new(ReplayHttp::from_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/podcastindex"),
    ));
    let ctx = Ctx::new(http.clone(), Lane::Interactive);
    let c =
        PodcastIndex::new(Some("UXKCGDSYGUUEVQJSYDZH:secret".into())).with_clock(|| 1_613_713_388);
    let hits = c
        .search(
            &ctx,
            &SearchRequest {
                kind: "podcast".into(),
                query: "batman university".into(),
                language: None,
                limit: 10,
            },
        )
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "Batman University");
    assert!(
        hits[0]
            .external_ids
            .contains(&ExternalId::new("podcastindex", "75075"))
    );
    assert!(
        hits[0]
            .external_ids
            .contains(&ExternalId::new("itunes", "1441923632"))
    );
    assert_eq!(hits[0].images[0].kind, ImageKind::Cover);
    let d = c
        .details(
            &ctx,
            &DetailsRequest {
                kind: "podcast".into(),
                id: "75075".into(),
                language: None,
            },
        )
        .await
        .unwrap();
    assert!(d.complete);
    assert_eq!(d.attributes["episode_count"], 19);
    assert_eq!(d.attributes["author"], "Tony Sindelar");
    assert_eq!(
        d.attributes["categories"],
        serde_json::json!(["Tv", "Film", "Reviews"])
    );
    kinds_validate(&d.attributes);
    let h = &http.requests()[0].headers;
    assert!(h.contains(&("X-Auth-Key".into(), "UXKCGDSYGUUEVQJSYDZH".into())));
    assert!(h.contains(&("X-Auth-Date".into(), "1613713388".into())));
    assert!(h.contains(&(
        "Authorization".into(),
        signature("UXKCGDSYGUUEVQJSYDZH", "secret", 1_613_713_388)
    )));
}

fn kinds_validate(v: &serde_json::Value) {
    let kinds = kinds::Registry::with_builtins();
    app::ports::KindCatalog::validate_attributes(
        &kinds,
        &domain::kind::KindId::new("podcast").unwrap(),
        v,
    )
    .unwrap();
}

/// UX2-S11: a malformed base URL from the configuration is an error, not a panic.
#[tokio::test]
async fn a_bad_base_url_is_an_error() {
    let http = Arc::new(ReplayHttp::default());
    let c = PodcastIndex::with_base_url(Some("k:s".into()), "not a url");
    let r = c
        .search(
            &Ctx::new(http, Lane::Interactive),
            &SearchRequest {
                kind: "podcast".into(),
                query: "x".into(),
                language: None,
                limit: 1,
            },
        )
        .await;
    assert!(
        matches!(r, Err(catalog_core::ConnectorError::Parse(_))),
        "{r:?}"
    );
}

/// #37: a feed by its address (an unknown one is `None`) and its episodes with guid, media
/// address, date, numbers and length, as the podcast sync reads them.
#[tokio::test]
async fn feeds_by_address_and_their_episodes() {
    use catalog_core::{Connector, Feeds};
    let http = Arc::new(ReplayHttp::from_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/podcastindex"),
    ));
    let ctx = Ctx::new(http.clone(), Lane::BackgroundRefresh);
    let c =
        PodcastIndex::new(Some("UXKCGDSYGUUEVQJSYDZH:secret".into())).with_clock(|| 1_613_713_388);
    let found = c
        .by_feed_url(&ctx, "https://feeds.example.org/night-signals.xml")
        .await
        .unwrap()
        .expect("a known feed");
    assert_eq!(found.title, "Night Signals");
    assert!(
        found
            .external_ids
            .contains(&ExternalId::new("podcastindex", "920666"))
    );
    assert_eq!(
        found.attributes["feed_url"],
        "https://feeds.example.org/night-signals.xml"
    );
    kinds_validate(&found.attributes);
    assert_eq!(
        c.by_feed_url(&ctx, "https://feeds.example.org/unknown.xml")
            .await
            .unwrap(),
        None
    );
    let eps = c.feed_episodes(&ctx, Some("920666"), None).await.unwrap();
    assert_eq!(eps.len(), 3);
    assert_eq!(eps[0].guid.as_deref(), Some("ns-3"));
    assert_eq!(eps[0].media_url, "https://media.example.org/ns/3.mp3");
    assert_eq!((eps[0].season, eps[0].number), (Some(1), Some(3)));
    assert_eq!(eps[0].published, Some(1_798_351_200));
    assert_eq!(eps[0].duration_secs, Some(1800));
    assert_eq!((eps[1].season, eps[1].number), (None, None));
    assert_eq!(eps[1].duration_secs, Some(1740));
    assert_eq!(eps[2].duration_secs, None);
    assert_eq!(c.feed_episodes(&ctx, None, None).await.unwrap().len(), 0);
    assert!(
        c.info()
            .capabilities
            .contains(&catalog_core::Capability::Feeds)
    );
}
