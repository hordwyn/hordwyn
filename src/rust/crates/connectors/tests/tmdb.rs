#![cfg(feature = "tmdb")]
//! TMDB connector against the fixtures in `fixtures/tmdb` (synthetic, see
//! docs/connectors/tmdb.md).

use std::path::Path;
use std::sync::Arc;

use app::ports::{KindCatalog, Lane};
use catalog_core::{ConnectorError, Ctx, DetailsRequest, ImageKind, Registry, SearchRequest};
use connectors::tmdb::Tmdb;
use domain::catalog::{EntityState, ExternalId};
use domain::kind::KindId;
use testkit::{ReplayHttp, TestEnv};

fn fixtures() -> Arc<ReplayHttp> {
    Arc::new(ReplayHttp::from_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/tmdb"),
    ))
}

fn ctx(http: Arc<ReplayHttp>) -> Ctx {
    Ctx::new(http, Lane::Interactive)
}

fn tmdb() -> Tmdb {
    Tmdb::new(Some("test-token".into()))
}

#[tokio::test]
async fn search_movies() {
    let http = fixtures();
    let req = SearchRequest {
        kind: "movie".into(),
        query: "fight club".into(),
        language: None,
        limit: 10,
    };
    let hits = catalog_core::Search::search(&tmdb(), &ctx(http.clone()), &req)
        .await
        .unwrap();
    assert_eq!(hits.len(), 10, "limit applies");
    let first = &hits[0];
    assert_eq!(first.title, "Fight Club");
    assert_eq!(first.year, Some(1999));
    assert_eq!(first.external_ids, vec![ExternalId::new("tmdb", "550")]);
    assert!(!first.complete);
    assert_eq!(
        first.popularity,
        Some(26279.0),
        "the number of ratings (vote_count) of the search answer"
    );
    assert_eq!(
        first
            .images
            .iter()
            .find(|i| i.kind == ImageKind::Cover)
            .unwrap()
            .url,
        "https://image.tmdb.org/t/p/w780/pB8BM7pdSp6B6Ih7QZ4DrQ3PmJK.jpg"
    );
    let sent = &http.requests()[0];
    assert!(
        sent.headers
            .contains(&("Authorization".into(), "Bearer test-token".into()))
    );
    assert_eq!(sent.connector, "tmdb");
}

#[tokio::test]
async fn movie_details_have_valid_typed_attributes() {
    let req = DetailsRequest {
        kind: "movie".into(),
        id: "11".into(),
        language: None,
    };
    let s = catalog_core::Details::details(&tmdb(), &ctx(fixtures()), &req)
        .await
        .unwrap();
    assert_eq!((s.title.as_str(), s.year), ("Star Wars", Some(1977)));
    assert!(
        s.external_ids
            .contains(&ExternalId::new("imdb", "tt0076759"))
    );
    assert_eq!(s.attributes["runtime_minutes"], 121);
    assert_eq!(s.attributes["genres"][0], "Adventure");
    assert_eq!(s.popularity, Some(22061.0), "vote_count of the details");
    let kinds = kinds::Registry::with_builtins();
    kinds
        .validate_attributes(&KindId::new("movie").unwrap(), &s.attributes)
        .unwrap();
    assert!(s.images.iter().any(|i| i.kind == ImageKind::Backdrop));
}

#[tokio::test]
async fn show_search_and_details() {
    let http = fixtures();
    let req = SearchRequest {
        kind: "show".into(),
        query: "breaking bad".into(),
        language: None,
        limit: 5,
    };
    let hits = catalog_core::Search::search(&tmdb(), &ctx(http.clone()), &req)
        .await
        .unwrap();
    assert_eq!(hits[0].title, "Breaking Bad");
    assert_eq!(hits[0].popularity, Some(11536.0));
    assert_eq!(hits[0].year, Some(2008));

    let req = DetailsRequest {
        kind: "show".into(),
        id: "1399".into(),
        language: None,
    };
    let s = catalog_core::Details::details(&tmdb(), &ctx(http), &req)
        .await
        .unwrap();
    assert_eq!(s.title, "Game of Thrones");
    assert_eq!(s.popularity, Some(21390.0));
    assert_eq!(
        s.attributes["seasons"][1],
        serde_json::json!({"number": 1, "episode_count": 10, "air_date": "2011-04-17"}),
        "WP4-7: each season keeps its air date"
    );
    assert_eq!(s.attributes["airing_status"], "ended");
    kinds::Registry::with_builtins()
        .validate_attributes(&KindId::new("show").unwrap(), &s.attributes)
        .unwrap();
}

#[tokio::test]
async fn missing_token_and_unknown_kind() {
    let req = DetailsRequest {
        kind: "movie".into(),
        id: "11".into(),
        language: None,
    };
    let err = catalog_core::Details::details(&Tmdb::new(None), &ctx(fixtures()), &req)
        .await
        .unwrap_err();
    assert!(matches!(err, ConnectorError::MissingCredentials(_)));
    let req = DetailsRequest {
        kind: "book".into(),
        id: "1".into(),
        language: None,
    };
    assert!(matches!(
        catalog_core::Details::details(&tmdb(), &ctx(fixtures()), &req).await,
        Err(ConnectorError::Unsupported(_))
    ));
}

#[test]
fn info_declares_hosts_and_attribution() {
    let t = tmdb();
    let info = catalog_core::Connector::info(&t);
    assert_eq!(
        info.hosts,
        vec![
            "api.themoviedb.org".to_string(),
            "image.tmdb.org".to_string()
        ]
    );
    assert!(
        info.attribution
            .text
            .contains("not endorsed, certified, or otherwise approved by TMDB")
    );
}

/// Core + one connector + one kind end to end: a stub item is refreshed through the
/// connector, merged, validated by the real kind registry, stored and announced.
#[tokio::test]
async fn refresh_turns_a_stub_into_a_full_item() {
    let env = TestEnv::with_kinds(Arc::new(kinds::Registry::with_builtins()));
    let item = env
        .app
        .upsert_catalog_item(app::NewCatalogItem {
            kind: KindId::new("movie").unwrap(),
            title: "Star Wars".into(),
            original_title: None,
            year: None,
            description: None,
            external_ids: vec![ExternalId::new("tmdb", "11")],
            attributes: serde_json::json!({}),
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap();
    // updates go only to people the item matters to (DEC-490): someone has opened it
    let user = env
        .app
        .register_user("ana", "Ana", None, domain::user::Role::Member)
        .await
        .unwrap();
    let actor = domain::user::Actor {
        user_id: user.id,
        role: user.role,
    };
    env.app.watch_item(actor, item.id).await.unwrap();
    let mut registry = Registry::default();
    registry.register(Arc::new(tmdb()));
    env.events.clear();

    catalog_core::refresh::refresh_item(
        &env.app,
        &registry,
        fixtures(),
        Lane::Interactive,
        item.id,
    )
    .await
    .unwrap();

    let after = env.app.catalog_item(item.id).await.unwrap();
    assert_eq!(after.state, EntityState::Full);
    assert_eq!(after.year, Some(1977));
    assert_eq!(after.attributes["runtime_minutes"], 121);
    assert_eq!(after.provenance["title"], "tmdb");
    assert!(
        after
            .cover_url
            .as_deref()
            .unwrap()
            .starts_with("https://image.tmdb.org/t/p/w780/")
    );
    assert!(
        after
            .external_ids
            .contains(&ExternalId::new("imdb", "tt0076759"))
    );
    assert!(!after.needs_refresh(env.clock.now_for_tests()));
    assert_eq!(env.events.topics(), vec!["entity.updated".to_string()]);
}

/// Live smoke test; needs `SOURCE_TMDB_API_KEY`.
#[tokio::test]
#[ignore = "talks to the real TMDB API"]
async fn live_search() {
    let Ok(key) = std::env::var(connectors::tmdb::API_KEY_ENV) else {
        panic!("set {} to run", connectors::tmdb::API_KEY_ENV)
    };
    let t = Tmdb::new(Some(key));
    let mut http = catalog_core::GovernedHttp::new("tracker-live-test", None);
    http.add_connector(
        "tmdb",
        catalog_core::ConnectorPolicy::from_info(catalog_core::Connector::info(&t)),
    );
    let ctx = Ctx::new(Arc::new(http), Lane::Interactive);
    let req = SearchRequest {
        kind: "movie".into(),
        query: "fight club".into(),
        language: None,
        limit: 3,
    };
    let hits = catalog_core::Search::search(&t, &ctx, &req).await.unwrap();
    assert!(
        hits.iter()
            .any(|h| h.external_ids.contains(&ExternalId::new("tmdb", "550")))
    );
}

/// design.md 4.2: the key lives in a slot the server updates; a key entered in the admin UI
/// is used by the next request, no restart.
#[tokio::test]
async fn a_new_key_in_the_slot_is_used_by_the_next_request() {
    use catalog_core::Connector;
    let http = fixtures();
    let t = Tmdb::new(None);
    let req = SearchRequest {
        kind: "movie".into(),
        query: "fight club".into(),
        language: None,
        limit: 1,
    };
    assert!(matches!(
        catalog_core::Search::search(&t, &ctx(http.clone()), &req).await,
        Err(ConnectorError::MissingCredentials(_))
    ));
    assert_eq!(t.credentials().instance_fields, &["api_key"]);
    t.key_slot().unwrap().set(Some("from-the-ui".into()));
    catalog_core::Search::search(&t, &ctx(http.clone()), &req)
        .await
        .unwrap();
    assert!(
        http.requests()[0]
            .headers
            .contains(&("Authorization".into(), "Bearer from-the-ui".into()))
    );
}

/// UX2-S11: a malformed base URL from the configuration is an error, not a panic.
#[tokio::test]
async fn a_bad_base_url_is_an_error() {
    let c = Tmdb::with_base_urls(Some("t".into()), "not a url", "not a url either");
    let req = SearchRequest {
        kind: "movie".into(),
        query: "x".into(),
        language: None,
        limit: 1,
    };
    let r = catalog_core::Search::search(&c, &ctx(fixtures()), &req).await;
    assert!(matches!(r, Err(ConnectorError::Parse(_))), "{r:?}");
}

/// WP4-7: `GET /3/tv/{series_id}/season/{season_number}` keeps only the episode number, the
/// air date and the runtime (TV Seasons > Details, docs/connectors/tmdb.md).
#[tokio::test]
async fn season_episodes_keep_number_air_date_and_runtime() {
    let http = fixtures();
    let req = catalog_core::EpisodesRequest {
        kind: "show".into(),
        id: "1399".into(),
        season: 1,
        language: None,
    };
    let eps = catalog_core::Episodes::season_episodes(&tmdb(), &ctx(http.clone()), &req)
        .await
        .unwrap();
    assert_eq!(eps.len(), 10);
    assert_eq!(
        eps[0],
        domain::catalog::CatalogEpisode {
            season: 1,
            number: 1,
            air_date: chrono::NaiveDate::from_ymd_opt(2011, 4, 17),
            runtime_minutes: Some(62),
            titles: std::collections::BTreeMap::default(),
        }
    );
    assert_eq!(eps[9].number, 10);
    assert_eq!(
        eps[9].air_date,
        chrono::NaiveDate::from_ymd_opt(2011, 6, 19)
    );
    assert_eq!(eps[9].runtime_minutes, Some(53));
    let sent = &http.requests()[0];
    assert_eq!(
        sent.url,
        "https://api.themoviedb.org/3/tv/1399/season/1?language=en-US"
    );
    assert_eq!(sent.op, "season");
    // a movie has no seasons
    let movie = catalog_core::EpisodesRequest {
        kind: "movie".into(),
        id: "11".into(),
        season: 1,
        language: None,
    };
    assert!(matches!(
        catalog_core::Episodes::season_episodes(&tmdb(), &ctx(fixtures()), &movie).await,
        Err(ConnectorError::Unsupported(_))
    ));
}

async fn show_stub(env: &TestEnv) -> domain::catalog::CatalogItem {
    env.app
        .upsert_catalog_item(app::NewCatalogItem {
            kind: KindId::new("show").unwrap(),
            title: "Game of Thrones".into(),
            original_title: None,
            year: None,
            description: None,
            external_ids: vec![ExternalId::new("tmdb", "1399")],
            attributes: serde_json::json!({}),
            cover_url: None,
            popularity: None,
        })
        .await
        .unwrap()
}

fn season_calls(http: &ReplayHttp, season: u32) -> usize {
    let path = format!("/3/tv/1399/season/{season}?");
    http.requests()
        .iter()
        .filter(|r| r.url.contains(&path))
        .count()
}

/// WP4-7: the detail refresh queues the episode fetch on the background lane; that job asks
/// once per season, stores the dates and, on the next run, skips a season whose episode count
/// and air date did not change and whose episodes have all aired.
#[tokio::test]
async fn the_episode_refresh_fetches_each_season_once_and_skips_unchanged_ones() {
    let env = TestEnv::with_kinds(Arc::new(kinds::Registry::with_builtins()));
    let item = show_stub(&env).await;
    let mut registry = Registry::default();
    registry.register(Arc::new(tmdb()));
    let http = fixtures();
    catalog_core::refresh::refresh_item(
        &env.app,
        &registry,
        http.clone(),
        Lane::Interactive,
        item.id,
    )
    .await
    .unwrap();
    // no season fetched by the detail refresh itself: it is queued on the background lane
    assert_eq!(season_calls(&http, 1), 0);
    let queued: Vec<_> = env
        .jobs
        .jobs()
        .into_iter()
        .filter(|j| j.kind == app::EPISODES_JOB)
        .collect();
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_eq!(queued[0].lane, Lane::BackgroundRefresh);

    let stored = catalog_core::refresh::refresh_episodes(
        &env.app,
        &registry,
        http.clone(),
        Lane::BackgroundRefresh,
        item.id,
    )
    .await
    .unwrap();
    assert_eq!(
        stored, 1,
        "season 1 has a fixture, the others fail and are left out"
    );
    assert_eq!(season_calls(&http, 1), 1);
    assert_eq!(season_calls(&http, 2), 1);
    let eps = env.app.catalog_episodes(item.id).await.unwrap();
    assert_eq!(eps.len(), 10);
    assert_eq!(
        eps[4].air_date,
        chrono::NaiveDate::from_ymd_opt(2011, 5, 15)
    );

    // the same season data again: season 1 is not asked for again, the failed ones are
    env.events.clear();
    let again = catalog_core::refresh::refresh_episodes(
        &env.app,
        &registry,
        http.clone(),
        Lane::BackgroundRefresh,
        item.id,
    )
    .await
    .unwrap();
    assert_eq!(again, 0);
    assert_eq!(season_calls(&http, 1), 1);
    assert_eq!(season_calls(&http, 2), 2);
    assert_eq!(env.app.catalog_episodes(item.id).await.unwrap(), eps);
    assert_eq!(
        env.events.topics().len(),
        0,
        "nothing changed, nothing announced"
    );
}

/// Issue #10: the season details in an asked language give each episode's name keyed by that
/// language (`name`, TV Seasons > Details); without a language no names are kept.
#[tokio::test]
async fn season_episodes_keep_the_names_of_the_asked_language() {
    let http = fixtures();
    let req = catalog_core::EpisodesRequest {
        kind: "show".into(),
        id: "1399".into(),
        season: 1,
        language: Some("de".into()),
    };
    let eps = catalog_core::Episodes::season_episodes(&tmdb(), &ctx(http.clone()), &req)
        .await
        .unwrap();
    assert_eq!(
        eps[0].titles.get("de").map(String::as_str),
        Some("Testname 1")
    );
    // the made-up name comes through (the app drops it), the empty one does not
    assert_eq!(
        eps[2].titles.get("de").map(String::as_str),
        Some("Episode 3")
    );
    assert_eq!(eps[3].titles.get("de"), None);
    assert_eq!(
        eps[0].air_date,
        chrono::NaiveDate::from_ymd_opt(2011, 4, 17)
    );
    assert_eq!(
        http.requests()[0].url,
        "https://api.themoviedb.org/3/tv/1399/season/1?language=de"
    );
}

/// Issue #10, DEC-887: the episode job asks each season once per language in use (the show's
/// original language, and each member's title language: robin's app language, anna's German,
/// ben's chosen Russian) and stores the names per language; a row then reads its viewer's
/// language, else the original one.
#[tokio::test]
async fn the_episode_refresh_stores_the_names_of_every_language_in_use() {
    let env = TestEnv::with_kinds(Arc::new(kinds::Registry::with_builtins()));
    for (name, locale, content) in [
        ("robin", Some("en"), None),
        ("anna", Some("de"), None),
        ("ben", Some("en"), Some("ru")),
    ] {
        let mut u = env
            .app
            .register_user(name, name, None, domain::user::Role::Member)
            .await
            .unwrap();
        u.locale = locale.map(Into::into);
        u.content_language = content.map(Into::into);
        env.store.state().users.insert(u.id, u);
    }
    let item = show_stub(&env).await;
    let mut registry = Registry::default();
    registry.register(Arc::new(tmdb()));
    let http = fixtures();
    catalog_core::refresh::refresh_item(
        &env.app,
        &registry,
        http.clone(),
        Lane::Interactive,
        item.id,
    )
    .await
    .unwrap();
    catalog_core::refresh::refresh_episodes(
        &env.app,
        &registry,
        http.clone(),
        Lane::BackgroundRefresh,
        item.id,
    )
    .await
    .unwrap();
    let asked: Vec<String> = http
        .requests()
        .iter()
        .filter(|r| r.url.contains("/3/tv/1399/season/1?"))
        .map(|r| r.url.rsplit('=').next().unwrap_or_default().to_string())
        .collect();
    assert_eq!(asked, ["en", "de", "ru"]);
    let eps = env.app.catalog_episodes(item.id).await.unwrap();
    assert_eq!(eps.len(), 10);
    assert_eq!(eps[0].title_in(&["de", "en"]), Some("Testname 1"));
    assert_eq!(
        eps[0].title_in(&["ru", "en"]),
        Some("\u{422}\u{435}\u{441}\u{442} 1")
    );
    // German has no name for episodes 3 and 4: the original language
    assert_eq!(eps[2].title_in(&["de", "en"]), Some("Test Name 3"));
    assert_eq!(eps[3].title_in(&["de", "en"]), Some("Test Name 4"));
    assert_eq!(eps[3].titles.get("de").map(String::as_str), Some(""));

    // nothing new: no season 1 call again
    catalog_core::refresh::refresh_episodes(
        &env.app,
        &registry,
        http.clone(),
        Lane::BackgroundRefresh,
        item.id,
    )
    .await
    .unwrap();
    assert_eq!(season_calls(&http, 1), 3);
}

/// L5, #12 A (DEC-953): the details request also asks for `translations` and
/// `alternative_titles`; translations in a language the app does not offer are dropped, an
/// empty one is kept as "none in that language".
#[tokio::test]
async fn details_bring_the_titles_in_other_languages_and_the_alternative_titles() {
    let http = fixtures();
    let req = DetailsRequest {
        kind: "show".into(),
        id: "1399".into(),
        language: None,
    };
    let s = catalog_core::Details::details(&tmdb(), &ctx(http.clone()), &req)
        .await
        .unwrap();
    assert!(
        http.requests()[0]
            .url
            .ends_with("append_to_response=translations%2Calternative_titles")
    );
    let de = domain::catalog::ItemTitle::translation("de", "DE", "Das Lied von Eis und Feuer");
    assert!(s.titles.contains(&de));
    assert!(
        s.titles
            .contains(&domain::catalog::ItemTitle::translation("fr", "FR", ""))
    );
    assert!(
        !s.titles
            .iter()
            .any(|t| t.language == "xx" || t.title == "Nothing")
    );
    assert!(
        s.titles
            .contains(&domain::catalog::ItemTitle::alternative("", "US", "GoT"))
    );
    assert_eq!(
        domain::catalog::translated_title(&s.titles, "pt"),
        Some("A Guerra dos Tronos"),
        "Portugal before Brazil"
    );
    let movie = catalog_core::Details::details(
        &tmdb(),
        &ctx(fixtures()),
        &DetailsRequest {
            kind: "movie".into(),
            id: "11".into(),
            language: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        domain::catalog::translated_title(&movie.titles, "de"),
        Some("Krieg der Sterne")
    );
    assert!(
        movie
            .titles
            .iter()
            .any(|t| t.title == "Star Wars: Episode IV - A New Hope")
    );
}

/// #12 B: the season call gives the season's own name in the asked language.
#[tokio::test]
async fn the_season_call_gives_the_season_name() {
    let req = |language: &str| catalog_core::EpisodesRequest {
        kind: "show".into(),
        id: "1399".into(),
        season: 1,
        language: Some(language.into()),
    };
    let en = catalog_core::Episodes::season(&tmdb(), &ctx(fixtures()), &req("en"))
        .await
        .unwrap();
    assert_eq!(en.name.as_deref(), Some("Winter Arc"));
    assert_eq!(en.episodes.len(), 10);
}

/// L5 and #12 B end to end: the refresh stores the other titles; each person reads the show
/// in their title language (stored title as the fallback); the episode job stores the season
/// names per language, a "Staffel 1" as none.
#[tokio::test]
async fn titles_and_season_names_are_stored_per_language_and_read_per_person() {
    let env = TestEnv::with_kinds(Arc::new(kinds::Registry::with_builtins()));
    let mut ids = Vec::new();
    for (name, locale, content) in [
        ("robin", Some("en"), None),
        ("anna", Some("de"), None),
        ("ben", Some("en"), Some("ru")),
        ("cleo", Some("en"), Some("ja")),
    ] {
        let mut u = env
            .app
            .register_user(name, name, None, domain::user::Role::Member)
            .await
            .unwrap();
        u.locale = locale.map(Into::into);
        u.content_language = content.map(Into::into);
        ids.push(u.id);
        env.store.state().users.insert(u.id, u);
    }
    let item = show_stub(&env).await;
    let mut registry = Registry::default();
    registry.register(Arc::new(tmdb()));
    let http = fixtures();
    catalog_core::refresh::refresh_item(
        &env.app,
        &registry,
        http.clone(),
        Lane::Interactive,
        item.id,
    )
    .await
    .unwrap();
    let stored = env.app.catalog_item(item.id).await.unwrap();
    let read = |user| {
        let app = env.app.clone();
        let stored = stored.clone();
        async move { app.title_for(user, stored).await.unwrap().title }
    };
    assert_eq!(read(ids[0]).await, "Game of Thrones");
    assert_eq!(read(ids[1]).await, "Das Lied von Eis und Feuer");
    assert_eq!(
        read(ids[2]).await,
        "\u{418}\u{433}\u{440}\u{430} \u{43f}\u{440}\u{435}\u{441}\u{442}\u{43e}\u{43b}\u{43e}\u{432}"
    );
    assert_eq!(
        read(ids[3]).await,
        "Game of Thrones",
        "no Japanese title: the stored one"
    );
    catalog_core::refresh::refresh_episodes(
        &env.app,
        &registry,
        http.clone(),
        Lane::BackgroundRefresh,
        item.id,
    )
    .await
    .unwrap();
    let seasons = env.store.state().episodes.get(&item.id).cloned().unwrap();
    let s1 = seasons.get(&1).unwrap();
    assert_eq!(s1.names.get("en").map(String::as_str), Some("Winter Arc"));
    assert_eq!(
        s1.names.get("de").map(String::as_str),
        Some(""),
        "Staffel 1 is no name"
    );
    assert_eq!(s1.name_in(&["de", "en"]), Some("Winter Arc"));
}

/// #29 T4: a movie names its film series (`belongs_to_collection`, id and name only).
#[tokio::test]
async fn a_movie_names_its_collection() {
    let req = DetailsRequest {
        kind: "movie".into(),
        id: "11".into(),
        language: None,
    };
    let s = catalog_core::Details::details(&tmdb(), &ctx(fixtures()), &req)
        .await
        .unwrap();
    assert_eq!(
        s.attributes["collection"],
        serde_json::json!({"id": "10", "name": "Star Wars Collection"})
    );
    let kinds = kinds::Registry::with_builtins();
    kinds
        .validate_attributes(&KindId::new("movie").unwrap(), &s.attributes)
        .expect("the collection is a valid movie attribute");
}

/// #29 T4: the parts of a collection, as the source orders them, with their release dates;
/// a part without a date has none.
#[tokio::test]
async fn collection_parts_come_with_their_dates() {
    let http = fixtures();
    let c = catalog_core::Collections::collection(&tmdb(), &ctx(http.clone()), "10", None)
        .await
        .unwrap();
    assert_eq!(
        (c.id.as_str(), c.name.as_str()),
        ("10", "Star Wars Collection")
    );
    let parts: Vec<(&str, Option<i32>)> =
        c.parts.iter().map(|p| (p.title.as_str(), p.year)).collect();
    assert_eq!(
        parts,
        vec![
            ("The Empire Strikes Back", Some(1980)),
            ("Star Wars", Some(1977)),
            ("Star Wars: Untitled", None),
        ]
    );
    assert_eq!(c.parts[1].external_ids, vec![ExternalId::new("tmdb", "11")]);
    assert_eq!(c.parts[1].attributes["release_date"], "1977-05-25");
    assert!(c.parts[2].attributes.get("release_date").is_none());
    assert_eq!(c.parts[0].kind, "movie");
    assert!(
        catalog_core::Collections::collection(&tmdb(), &ctx(http), "../x", None)
            .await
            .is_err(),
        "only a number reaches the path"
    );
}

/// #30 T7: recommendations are asked with the item's id only (no rating, no library).
#[tokio::test]
async fn recommendations_are_asked_with_the_id_only() {
    let http = fixtures();
    let req = DetailsRequest {
        kind: "movie".into(),
        id: "11".into(),
        language: None,
    };
    let recs = catalog_core::Recommendations::recommendations(&tmdb(), &ctx(http.clone()), &req)
        .await
        .unwrap();
    let titles: Vec<&str> = recs.iter().map(|r| r.title.as_str()).collect();
    assert_eq!(
        titles,
        vec!["The Empire Strikes Back", "Raiders of the Lost Ark"]
    );
    assert_eq!(recs[1].external_ids, vec![ExternalId::new("tmdb", "85")]);
    let sent = &http.requests()[0];
    assert_eq!(
        sent.url,
        "https://api.themoviedb.org/3/movie/11/recommendations?language=en-US&page=1"
    );
}
