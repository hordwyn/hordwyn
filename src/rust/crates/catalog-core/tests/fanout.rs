//! The search fan-out hands each connector the requesting member's own credential for that
//! connector (design.md 4.1: `TheTVDB` subscriber PIN; DEC-246 follow-up), and nothing to the
//! others.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use catalog_core::search::{SearchFanout, UserKeys};
use catalog_core::{
    Attribution, Auth, Capability, Connector, ConnectorError, ConnectorInfo, CredentialSpec, Ctx,
    KeySlot, RateLimit, Registry, Search, SearchRequest, Snapshot,
};

struct Spy {
    info: ConnectorInfo,
    key: KeySlot,
    seen: Arc<Mutex<Vec<Option<String>>>>,
}

impl Spy {
    fn new(id: &str, seen: Arc<Mutex<Vec<Option<String>>>>) -> Self {
        Self {
            info: ConnectorInfo {
                id: id.into(),
                name: id.to_uppercase(),
                kinds: vec!["movie".into()],
                capabilities: vec![Capability::Search],
                rate_limit: RateLimit {
                    per_second: 1,
                    burst: 1,
                    max_concurrency: 1,
                },
                auth: Auth::Bearer { env: "X".into() },
                attribution: Attribution {
                    text: String::new(),
                    url: String::new(),
                    licence: String::new(),
                },
                hosts: vec![],
                cache_ttl_secs: 0,
                contact: catalog_core::ContactUse::None,
            },
            key: KeySlot::new(Some("instance".into())),
            seen,
        }
    }
}

#[async_trait]
impl Search for Spy {
    async fn search(
        &self,
        ctx: &Ctx,
        _req: &SearchRequest,
    ) -> Result<Vec<Snapshot>, ConnectorError> {
        self.seen
            .lock()
            .unwrap()
            .push(ctx.user_key.as_deref().cloned());
        Ok(vec![])
    }
}

impl Connector for Spy {
    fn info(&self) -> &ConnectorInfo {
        &self.info
    }

    fn key_slot(&self) -> Option<KeySlot> {
        Some(self.key.clone())
    }

    fn credentials(&self) -> CredentialSpec {
        CredentialSpec {
            instance_fields: &["api_key"],
            user_fields: &["pin"],
        }
    }

    fn as_search(&self) -> Option<&dyn Search> {
        Some(self)
    }
}

#[tokio::test]
async fn each_connector_gets_the_members_own_key_and_no_other() {
    let env = testkit::TestEnv::new();
    let (mine, other) = (Arc::default(), Arc::default());
    let mut r = Registry::default();
    r.register(Arc::new(Spy::new("mine", Arc::clone(&mine))));
    r.register(Arc::new(Spy::new("other", Arc::clone(&other))));
    let http = Arc::new(testkit::ReplayHttp::default());
    let fanout = SearchFanout::new(env.app.clone(), r, http);
    let mut keys = UserKeys::new();
    keys.insert("mine".into(), zeroize::Zeroizing::new("1234".into()));
    let kinds = vec!["movie".to_string()];
    fanout.run_as(&keys, "alien", &kinds, 5, |_| async {}).await;
    fanout.run("alien", &kinds, 5, |_| async {}).await;
    assert_eq!(*mine.lock().unwrap(), vec![Some("1234".to_string()), None]);
    assert_eq!(*other.lock().unwrap(), vec![None, None]);
}

/// UX2-S9: the members' keys never show up in `Debug` output.
#[test]
fn user_keys_redact_their_values_in_debug() {
    let mut keys = UserKeys::new();
    keys.insert("tvdb".into(), zeroize::Zeroizing::new("pin-5678".into()));
    let shown = format!("{keys:?}");
    assert!(!shown.contains("pin-5678"), "{shown}");
    assert!(shown.contains("tvdb"), "{shown}");
}

/// A search source that notes the language of each request.
struct LanguageSpy(Spy, Arc<Mutex<Vec<Option<String>>>>);

#[async_trait]
impl Search for LanguageSpy {
    async fn search(&self, _: &Ctx, req: &SearchRequest) -> Result<Vec<Snapshot>, ConnectorError> {
        self.1.lock().unwrap().push(req.language.clone());
        Ok(vec![])
    }
}

impl Connector for LanguageSpy {
    fn info(&self) -> &ConnectorInfo {
        &self.0.info
    }

    fn as_search(&self) -> Option<&dyn Search> {
        Some(self)
    }
}

/// WD-2: a search asks in the member's own language; a member who left it automatic is asked
/// in the instance language, and without either the source picks its own.
#[tokio::test]
async fn the_search_carries_the_members_language_else_the_instances() {
    let env = testkit::TestEnv::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut r = Registry::default();
    r.register(Arc::new(LanguageSpy(
        Spy::new("lang", Arc::default()),
        Arc::clone(&seen),
    )));
    let http = Arc::new(testkit::ReplayHttp::default());
    let kinds = vec!["movie".to_string()];
    SearchFanout::new(env.app.clone(), r.clone(), http.clone())
        .run("x", &kinds, 5, |_| async {})
        .await;
    let fanout = SearchFanout::new(env.app.clone(), r.with_language("de"), http);
    fanout.run("x", &kinds, 5, |_| async {}).await;
    let member = UserKeys::new().with_language(Some("fr".into()));
    fanout.run_as(&member, "x", &kinds, 5, |_| async {}).await;
    assert_eq!(
        *seen.lock().unwrap(),
        [None, Some("de".to_string()), Some("fr".to_string())]
    );
}

/// A book source that answers every query with one work and the edition it was found by
/// (an ISBN search, issue #20).
struct IsbnSource(Spy);

#[async_trait]
impl Search for IsbnSource {
    async fn search(&self, _: &Ctx, _: &SearchRequest) -> Result<Vec<Snapshot>, ConnectorError> {
        use domain::catalog::ExternalId;
        Ok(vec![Snapshot {
            connector: "isbnsrc".into(),
            kind: "book".into(),
            external_ids: vec![
                ExternalId::new("isbnsrc", "W1"),
                ExternalId::new("isbn", "9781547604173"),
            ],
            title: "A Court of Thorns and Roses".into(),
            original_title: None,
            year: Some(2015),
            description: None,
            attributes: serde_json::json!({"page_count": 454}),
            images: vec![],
            complete: false,
            popularity: None,
            edition: Some(catalog_core::EditionSnapshot {
                connector: "isbnsrc".into(),
                work: Some("W1".into()),
                external_ids: vec![
                    ExternalId::new("isbnsrc", "E1"),
                    ExternalId::new("isbn", "9781547604173"),
                ],
                title: None,
                subtitle: None,
                edition_name: Some("Collector's Edition".into()),
                format: domain::edition::EditionFormat::Hardcover,
                format_text: Some("hardcover".into()),
                publishers: vec!["Bloomsbury YA".into()],
                published: Some("2019".into()),
                year: Some(2019),
                pages: Some(433),
                pages_from: Some("pagination".into()),
                language: Some("eng".into()),
                cover_url: None,
            }),
            titles: Vec::new(),
        }])
    }
}

impl Connector for IsbnSource {
    fn info(&self) -> &ConnectorInfo {
        &self.0.info
    }

    fn as_search(&self) -> Option<&dyn Search> {
        Some(self)
    }
}

/// Issue #20 (Q11): the edition of an ISBN result is stored with its work, once, and comes
/// with the result so adding the row can set it.
#[tokio::test]
async fn the_edition_of_an_isbn_result_is_stored_with_its_work() {
    let env = testkit::TestEnv::new();
    let mut spy = Spy::new("isbnsrc", Arc::default());
    spy.info.kinds = vec!["book".into()];
    spy.info.auth = Auth::None;
    let mut r = Registry::default();
    r.register(Arc::new(IsbnSource(spy)));
    let http = Arc::new(testkit::ReplayHttp::default());
    let fanout = SearchFanout::new(env.app.clone(), r, http);
    let kinds = vec!["book".to_string()];
    let got = Arc::new(Mutex::new(Vec::new()));
    for _ in 0..2 {
        let got = Arc::clone(&got);
        fanout
            .run("9781547604173", &kinds, 5, move |res| {
                let got = Arc::clone(&got);
                async move { got.lock().unwrap().push(res) }
            })
            .await;
    }
    let got = got.lock().unwrap();
    assert_eq!(got.len(), 2);
    let (item, ed) = &got[0].editions[0];
    assert_eq!(*item, got[0].items[0].id);
    assert_eq!(ed.item_id, *item);
    assert_eq!(ed.pages, Some(433));
    assert_eq!(
        got[1].editions[0].1.id, ed.id,
        "the second search finds the same edition"
    );
    assert_eq!(env.store.state().editions.len(), 1);
}
