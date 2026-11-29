//! Open Library (books). Terms, limits and attribution: `docs/connectors/openlibrary.md`.
//!
//! No key. The source asks clients to name the application and a contact in the
//! `User-Agent`; the governed client adds the operator contact for this connector
//! ([`ContactUse::Preferred`]). One item is one work (`OL...W`), whatever the edition: an
//! ISBN finds its edition and returns the edition's work. Covers are addressed by cover id
//! only, never by ISBN (that form is limited to 100 requests in 5 minutes per address).
//! Written from the public API documentation alone (DEC-169).

use std::collections::BTreeMap;

use async_trait::async_trait;
use catalog_core::{
    Attribution, Auth, Capability, Connector, ConnectorError, ConnectorInfo, ContactUse, Ctx,
    Details, DetailsRequest, EditionSnapshot, Editions, ImageKind, ImageRef, RateLimit, Search,
    SearchRequest, Snapshot,
};
use domain::catalog::ExternalId;
use domain::edition::{EditionFormat, edition_pages};
use kinds::builtin::BookAttributes;
use serde::Deserialize;

use crate::util::{get_json, non_empty};

pub const ID: &str = "openlibrary";
/// Namespace of the ISBN-13 an item was found by.
pub const ISBN_NAMESPACE: &str = "isbn";
const DEFAULT_API_BASE: &str = "https://openlibrary.org";
const DEFAULT_COVERS_BASE: &str = "https://covers.openlibrary.org";
const KIND: &str = "book";
/// The fields asked of `search.json` (the answer holds nothing else).
pub const FIELDS: &str =
    "key,title,author_name,first_publish_year,cover_i,edition_count,number_of_pages_median";
/// Rows of a search answer.
const SEARCH_LIMIT: u32 = 20;
/// Works asked with one search ([`OpenLibrary::works`]).
pub const BATCH: usize = 50;
/// Subjects kept of a work.
const MAX_SUBJECTS: usize = 20;

pub struct OpenLibrary {
    info: ConnectorInfo,
    api_base: String,
    covers_base: String,
}

fn host_of(base: &str) -> String {
    url::Url::parse(base)
        .ok()
        .and_then(|u| {
            let host = u.host_str()?.to_string();
            Some(u.port().map_or(host.clone(), |p| format!("{host}:{p}")))
        })
        .unwrap_or_default()
}

impl Default for OpenLibrary {
    fn default() -> Self {
        Self::new()
    }
}

impl OpenLibrary {
    #[must_use]
    pub fn new() -> Self {
        let mut c = Self::with_base_urls(DEFAULT_API_BASE, DEFAULT_COVERS_BASE);
        // a stored cover is fetched by the server: covers.openlibrary.org answers with a
        // redirect to archive.org, which redirects to a numbered ia*.us.archive.org host; the
        // governed client checks every hop against this list (sec2), and `*.archive.org`
        // covers the subdomains only, so the domain is an entry of its own
        c.info.hosts.push("archive.org".into());
        c.info.hosts.push("*.archive.org".into());
        c
    }

    /// Other hosts for the API and the covers (tests, a mirror).
    #[must_use]
    pub fn with_base_urls(api_base: &str, covers_base: &str) -> Self {
        let api_base = api_base.trim_end_matches('/').to_string();
        let covers_base = covers_base.trim_end_matches('/').to_string();
        let mut hosts = vec![host_of(&api_base)];
        let covers_host = host_of(&covers_base);
        if !hosts.contains(&covers_host) {
            hosts.push(covers_host);
        }
        Self {
            info: ConnectorInfo {
                id: ID.into(),
                name: "Open Library".into(),
                kinds: vec![KIND.into()],
                capabilities: vec![
                    Capability::Search,
                    Capability::Details,
                    Capability::Images,
                    Capability::Editions,
                ],
                // the source allows 1 request per second without and 3 with a contact; one
                // household needs no more than the lower rate
                rate_limit: RateLimit {
                    per_second: 1,
                    burst: 1,
                    max_concurrency: 1,
                },
                auth: Auth::None,
                attribution: Attribution {
                    text: "Book data and covers from Open Library.".into(),
                    url: "https://openlibrary.org/".into(),
                    licence: "No licence stated; the Internet Archive asserts no new rights \
                              over the database"
                        .into(),
                },
                hosts,
                cache_ttl_secs: 7 * 24 * 3600,
                contact: ContactUse::Preferred,
            },
            api_base,
            covers_base,
        }
    }

    /// # Errors
    /// A base URL from the configuration that does not parse.
    fn url(&self, path: &str, query: &[(&str, &str)]) -> Result<String, ConnectorError> {
        let mut u = url::Url::parse(&format!("{}{path}", self.api_base))
            .map_err(|e| ConnectorError::Parse(format!("base url: {e}")))?;
        if !query.is_empty() {
            u.query_pairs_mut().extend_pairs(query);
        }
        Ok(u.to_string())
    }

    fn cover(&self, id: i64) -> ImageRef {
        ImageRef {
            kind: ImageKind::Cover,
            // `default=false`: 404 instead of a blank picture when the cover is gone
            url: format!("{}/b/id/{id}-L.jpg?default=false", self.covers_base),
            width: None,
            height: None,
        }
    }

    fn snapshot(&self, doc: Doc) -> Option<Snapshot> {
        let id = work_id(&doc.key)?.to_string();
        let attributes = BookAttributes {
            authors: doc.author_name,
            page_count: doc.number_of_pages_median.filter(|p| *p > 0),
            ..BookAttributes::default()
        };
        Some(Snapshot {
            connector: ID.into(),
            kind: KIND.into(),
            external_ids: vec![ExternalId::new(ID, id)],
            title: doc.title,
            original_title: None,
            year: doc.first_publish_year,
            description: None,
            attributes: serde_json::to_value(attributes).unwrap_or_default(),
            images: doc
                .cover_i
                .filter(|c| *c > 0)
                .map(|c| self.cover(c))
                .into_iter()
                .collect(),
            complete: false,
            // a tie-break between rows only (DEC-611)
            popularity: doc.edition_count.map(f64::from),
            edition: None,
        })
    }

    async fn search_docs(
        &self,
        ctx: &Ctx,
        op: &str,
        query: &[(&str, &str)],
    ) -> Result<Vec<Doc>, ConnectorError> {
        let url = self.url("/search.json", query)?;
        let page: SearchPage = get_json(ctx, ID, op, &url, headers()).await?;
        Ok(page.docs)
    }

    /// The search row of one work (authors, year, median page count, cover): the work record
    /// itself names its authors by key only.
    async fn work_doc(&self, ctx: &Ctx, work: &str) -> Result<Option<Doc>, ConnectorError> {
        let q = format!("key:/works/{work}");
        let docs = self
            .search_docs(
                ctx,
                "work_row",
                &[("q", q.as_str()), ("fields", FIELDS), ("limit", "1")],
            )
            .await?;
        Ok(docs.into_iter().find(|d| work_id(&d.key) == Some(work)))
    }

    /// The publication year of a work by [`plausible_year`] over its editions, for a work of
    /// at most [`EDITION_YEARS_UP_TO`] editions (one request); `None` for a bigger work or
    /// when the list cannot be read (the caller keeps `first_publish_year`).
    async fn edition_year(&self, ctx: &Ctx, work: &str, editions: Option<u32>) -> Option<i32> {
        if !editions.is_some_and(|n| (1..=EDITION_YEARS_UP_TO).contains(&n)) {
            return None;
        }
        let limit = EDITION_YEARS_UP_TO.to_string();
        let url = self
            .url(
                &format!("/works/{work}/editions.json"),
                &[("limit", &limit)],
            )
            .ok()?;
        match get_json::<EditionList>(ctx, ID, "editions", &url, headers()).await {
            Ok(list) => plausible_year(&list.entries),
            Err(e) => {
                tracing::debug!(work, error = %e, "editions unreadable; first_publish_year kept");
                None
            }
        }
    }

    /// Works whose title field matches `title` (not the full text): the candidates for a
    /// title-only book.
    ///
    /// # Errors
    /// As [`Search::search`].
    pub async fn search_title(
        &self,
        ctx: &Ctx,
        title: &str,
        limit: u32,
    ) -> Result<Vec<Snapshot>, ConnectorError> {
        let limit = limit.clamp(1, SEARCH_LIMIT).to_string();
        let docs = self
            .search_docs(
                ctx,
                "search_title",
                &[("title", title), ("fields", FIELDS), ("limit", &limit)],
            )
            .await?;
        Ok(docs.into_iter().filter_map(|d| self.snapshot(d)).collect())
    }

    /// The search rows of up to [`BATCH`] works with one request (title, authors, year,
    /// median page count, cover; no description). The source asks for this instead of one
    /// request per book. Ids that are not work ids are left out; a work the index does not
    /// hold is absent from the answer.
    ///
    /// # Errors
    /// As [`Search::search`].
    pub async fn works(&self, ctx: &Ctx, ids: &[String]) -> Result<Vec<Snapshot>, ConnectorError> {
        let keys: Vec<String> = ids
            .iter()
            .filter(|i| is_olid(i, 'W'))
            .take(BATCH)
            .map(|i| format!("/works/{i}"))
            .collect();
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let q = format!("key:({})", keys.join(" OR "));
        let limit = BATCH.to_string();
        let docs = self
            .search_docs(
                ctx,
                "works",
                &[("q", q.as_str()), ("fields", FIELDS), ("limit", &limit)],
            )
            .await?;
        Ok(docs.into_iter().filter_map(|d| self.snapshot(d)).collect())
    }

    /// The work an ISBN belongs to, as the one search result.
    async fn by_isbn(
        &self,
        ctx: &Ctx,
        typed: &str,
        isbn: String,
    ) -> Result<Vec<Snapshot>, ConnectorError> {
        let url = self.url(&format!("/isbn/{typed}.json"), &[])?;
        let edition: EditionRecord = match get_json(ctx, ID, "isbn", &url, headers()).await {
            Ok(e) => e,
            Err(ConnectorError::NotFound) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let Some(work) = edition.work().map(String::from) else {
            return Ok(Vec::new());
        };
        let mut snapshot = match self.work_doc(ctx, &work).await? {
            Some(doc) => self.snapshot(doc),
            None => None,
        }
        // the index does not hold the work (yet): the edition's title is all there is
        .unwrap_or_else(|| Snapshot {
            connector: ID.into(),
            kind: KIND.into(),
            external_ids: vec![ExternalId::new(ID, work)],
            title: edition.title.clone().unwrap_or_default(),
            original_title: None,
            year: None,
            description: None,
            attributes: serde_json::json!({}),
            images: Vec::new(),
            complete: false,
            popularity: None,
            edition: None,
        });
        snapshot
            .external_ids
            .push(ExternalId::new(ISBN_NAMESPACE, isbn.clone()));
        if let Some(a) = snapshot.attributes.as_object_mut() {
            a.insert("isbn13".into(), isbn.into());
        }
        // the answer is that edition: it comes along with its work (issue #20, Q11)
        snapshot.edition = self.edition_snapshot(edition);
        Ok(vec![snapshot])
    }

    /// The edition an Open Library edition record describes; `None` without an edition key.
    /// The page total follows `domain::edition::edition_pages` (numbered pages of
    /// `pagination`, else `number_of_pages`, none for audio); the year is the one in
    /// `publish_date`, left out when it is older than ISBNs and the edition has one (the rule
    /// of DEC-859); the ISBN-10s become ISBN-13s.
    fn edition_snapshot(&self, e: EditionRecord) -> Option<EditionSnapshot> {
        let id = e.id()?.to_string();
        let work = e.work().map(String::from);
        let format = format_of(e.physical_format.as_deref());
        let number = e
            .number_of_pages
            .as_ref()
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| u32::try_from(n).ok());
        let pages = edition_pages(format, e.pagination.as_deref(), number);
        let mut isbns: Vec<String> = Vec::new();
        for i in e.isbn_13.iter().chain(&e.isbn_10).filter_map(|i| isbn13(i)) {
            if !isbns.contains(&i) {
                isbns.push(i);
            }
        }
        let year = e
            .publish_date
            .as_deref()
            .and_then(year_in)
            .filter(|y| isbns.is_empty() || *y >= FIRST_ISBN_YEAR);
        let language = e
            .languages
            .first()
            .and_then(|l| l.key.strip_prefix("/languages/"))
            .filter(|c| c.len() == 3 && c.chars().all(|c| c.is_ascii_lowercase()))
            .map(String::from);
        let cover_url = e
            .covers
            .iter()
            .flatten()
            .copied()
            .find(|c| *c > 0)
            .map(|c| self.cover(c).url);
        let mut external_ids = vec![ExternalId::new(ID, id)];
        external_ids.extend(
            isbns
                .into_iter()
                .map(|i| ExternalId::new(ISBN_NAMESPACE, i)),
        );
        Some(EditionSnapshot {
            connector: ID.into(),
            work,
            external_ids,
            title: non_empty(e.title).map(|t| t.trim().to_string()),
            subtitle: non_empty(e.subtitle).map(|t| t.trim().to_string()),
            edition_name: non_empty(e.edition_name).map(|t| t.trim().to_string()),
            format,
            format_text: non_empty(e.physical_format).map(|t| t.trim().to_string()),
            publishers: e
                .publishers
                .iter()
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect(),
            published: non_empty(e.publish_date).map(|t| t.trim().to_string()),
            year,
            pages: pages.map(|p| p.0),
            pages_from: pages.map(|p| p.1.to_string()),
            language,
            cover_url,
        })
    }
}

#[async_trait]
impl Editions for OpenLibrary {
    /// `/works/{id}/editions.json`, [`EDITIONS_PAGE`] a page, following `links.next` for at
    /// most [`EDITIONS_PAGES`] pages (research R-6); an entry that does not parse is left out.
    async fn editions(
        &self,
        ctx: &Ctx,
        req: &DetailsRequest,
    ) -> Result<Vec<EditionSnapshot>, ConnectorError> {
        check_kind(&req.kind)?;
        if !is_olid(&req.id, 'W') {
            return Err(ConnectorError::NotFound);
        }
        let path = format!("/works/{}/editions.json", req.id);
        let mut url = self.url(&path, &[("limit", &EDITIONS_PAGE.to_string())])?;
        let mut out = Vec::new();
        for _ in 0..EDITIONS_PAGES {
            let page: EditionPage = get_json(ctx, ID, "edition_list", &url, headers()).await?;
            out.extend(
                page.entries
                    .into_iter()
                    .filter_map(|v| serde_json::from_value::<EditionRecord>(v).ok())
                    .filter_map(|e| self.edition_snapshot(e)),
            );
            // only a next page of the same list is followed
            match page
                .links
                .next
                .filter(|n| n.starts_with(&format!("{path}?")))
            {
                Some(next) => url = format!("{}{next}", self.api_base),
                None => break,
            }
        }
        Ok(out)
    }

    /// `/isbn/{isbn}.json` for an ISBN (either form), `/books/{id}.json` for an edition id.
    async fn edition(
        &self,
        ctx: &Ctx,
        req: &DetailsRequest,
    ) -> Result<Option<EditionSnapshot>, ConnectorError> {
        check_kind(&req.kind)?;
        let path = if let (Some(_), Some(typed)) = (isbn13(&req.id), compact_isbn(&req.id)) {
            format!("/isbn/{typed}.json")
        } else if is_olid(&req.id, 'M') {
            format!("/books/{}.json", req.id)
        } else {
            return Ok(None);
        };
        let url = self.url(&path, &[])?;
        match get_json::<EditionRecord>(ctx, ID, "edition", &url, headers()).await {
            Ok(e) => Ok(self.edition_snapshot(e)),
            Err(ConnectorError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

fn headers() -> Vec<(String, String)> {
    vec![("Accept".into(), "application/json".into())]
}

/// Is `id` an Open Library id of the given sort (`W` work, `M` edition): `OL`, digits, the
/// letter? Anything else is never put into a request path.
fn is_olid(id: &str, sort: char) -> bool {
    id.strip_prefix("OL")
        .and_then(|r| r.strip_suffix(sort))
        .is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
}

/// `OL45804W` of `/works/OL45804W`, or of the bare `OL45804W`: the documentation of the
/// search shows a row's key in both forms (review BOOK-13); the recorded rows have the prefix.
fn work_id(key: &str) -> Option<&str> {
    let id = key.strip_prefix("/works/").unwrap_or(key);
    Some(id).filter(|id| is_olid(id, 'W'))
}

/// The ISBN-13 of a query that is an ISBN-10 or ISBN-13 with a valid check digit (hyphens
/// and spaces dropped); `None` for anything else, which is then searched as text.
#[must_use]
pub fn isbn13(query: &str) -> Option<String> {
    let compact = compact_isbn(query)?;
    let digit = |c: char| c.to_digit(10);
    match compact.len() {
        13 => {
            if !(compact.starts_with("978") || compact.starts_with("979")) {
                return None;
            }
            let digits: Vec<u32> = compact.chars().map(digit).collect::<Option<_>>()?;
            (ean_check(&digits[..12]) == digits[12]).then_some(compact)
        }
        10 => {
            let mut sum = 0;
            for (i, c) in compact.chars().enumerate() {
                let v = match c {
                    'X' if i == 9 => 10,
                    c => digit(c)?,
                };
                sum += v * (10 - u32::try_from(i).ok()?);
            }
            if sum % 11 != 0 {
                return None;
            }
            let mut digits = vec![9, 7, 8];
            digits.extend(compact.chars().take(9).filter_map(digit));
            let check = ean_check(&digits);
            let mut out: String = digits
                .iter()
                .filter_map(|d| char::from_digit(*d, 10))
                .collect();
            out.push(char::from_digit(check, 10)?);
            Some(out)
        }
        _ => None,
    }
}

/// The query without hyphens and spaces, when what is left could be an ISBN.
fn compact_isbn(query: &str) -> Option<String> {
    let compact: String = query
        .trim()
        .chars()
        .filter(|c| *c != '-' && *c != ' ')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    (matches!(compact.len(), 10 | 13) && compact.chars().all(|c| c.is_ascii_digit() || c == 'X'))
        .then_some(compact)
}

/// The EAN-13 check digit of the first twelve digits.
fn ean_check(first: &[u32]) -> u32 {
    let sum: u32 = first
        .iter()
        .enumerate()
        .map(|(i, d)| if i % 2 == 0 { *d } else { d * 3 })
        .sum();
    (10 - sum % 10) % 10
}

/// One row of `search.json`. Every field but the key may be absent: the documentation says
/// the schema "is not guaranteed to be stable".
#[derive(Deserialize)]
struct Doc {
    key: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    author_name: Vec<String>,
    first_publish_year: Option<i32>,
    cover_i: Option<i64>,
    edition_count: Option<u32>,
    number_of_pages_median: Option<u32>,
}

#[derive(Deserialize)]
struct SearchPage {
    #[serde(default)]
    docs: Vec<Doc>,
}

#[derive(Deserialize)]
struct KeyRef {
    key: String,
}

/// `/isbn/{isbn}.json`, `/books/{id}.json` and the entries of `editions.json`. Every field
/// may be absent (most are undocumented, research R-5); a page count that is no whole
/// number is read as none.
#[derive(Deserialize, Default)]
struct EditionRecord {
    key: Option<String>,
    title: Option<String>,
    subtitle: Option<String>,
    edition_name: Option<String>,
    physical_format: Option<String>,
    #[serde(default)]
    publishers: Vec<String>,
    publish_date: Option<String>,
    number_of_pages: Option<serde_json::Value>,
    pagination: Option<String>,
    #[serde(default)]
    languages: Vec<KeyRef>,
    #[serde(default)]
    isbn_13: Vec<String>,
    #[serde(default)]
    isbn_10: Vec<String>,
    /// Cover ids; the list can hold `-1` and `null`.
    #[serde(default)]
    covers: Vec<Option<i64>>,
    #[serde(default)]
    works: Vec<KeyRef>,
}

impl EditionRecord {
    fn work(&self) -> Option<&str> {
        self.works.first().and_then(|w| work_id(&w.key))
    }

    /// `OL28352792M` of `/books/OL28352792M`.
    fn id(&self) -> Option<&str> {
        let key = self.key.as_deref()?;
        let id = key.strip_prefix("/books/").unwrap_or(key);
        Some(id).filter(|id| is_olid(id, 'M'))
    }
}

/// The edition format of Open Library's free-text `physical_format` (research R-5: "hardcover",
/// "Taschenbuch", "audio cd", "eBook", in many languages and spellings). Anything unknown is
/// `other`, nothing given `unknown`.
#[must_use]
pub fn format_of(text: Option<&str>) -> EditionFormat {
    let Some(t) = text
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty())
    else {
        return EditionFormat::Unknown;
    };
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    if has(&[
        "audio", "sound", "cd", "mp3", "cassette", "audible", "horbuch", "hoerbuch",
    ]) || t.contains("h\u{f6}rbuch")
    {
        EditionFormat::Audio
    } else if has(&[
        "ebook",
        "e-book",
        "kindle",
        "epub",
        "electronic",
        "digital",
        "pdf",
        "online",
    ]) {
        EditionFormat::Ebook
    } else if has(&[
        "paperback",
        "taschenbuch",
        "mass market",
        "softcover",
        "soft cover",
        "trade paper",
        "broschiert",
        "kartoniert",
        "paper back",
        "poche",
    ]) {
        EditionFormat::Paperback
    } else if has(&[
        "hardcover",
        "hardback",
        "hard cover",
        "gebunden",
        "library binding",
        "cloth",
        "relie",
    ]) {
        EditionFormat::Hardcover
    } else {
        EditionFormat::Other
    }
}

/// Editions asked per page of `editions.json` (research R-6: one request answers 200).
const EDITIONS_PAGE: u32 = 200;
/// Pages of `editions.json` read at most (1,000 editions; The Hobbit has 482).
const EDITIONS_PAGES: usize = 5;

/// `GET /works/{id}/editions.json` as the picker reads it.
#[derive(Deserialize)]
struct EditionPage {
    #[serde(default)]
    entries: Vec<serde_json::Value>,
    #[serde(default)]
    links: EditionLinks,
}

#[derive(Deserialize, Default)]
struct EditionLinks {
    next: Option<String>,
}

/// Works with at most this many editions get their year from the edition list (one page).
const EDITION_YEARS_UP_TO: u32 = 100;
/// The first year an ISBN can carry (the SBN of 1966, ISO 2108 of 1970; a margin of one).
const FIRST_ISBN_YEAR: i32 = 1967;
/// A lone earliest year this far before a year two editions share is taken for a data error.
const LONE_YEAR_GAP: i32 = 5;

/// `GET /works/{id}/editions.json`.
#[derive(Deserialize)]
struct EditionList {
    #[serde(default)]
    entries: Vec<EditionDate>,
}

/// The fields of an edition the year rule reads.
#[derive(Deserialize)]
pub struct EditionDate {
    pub publish_date: Option<String>,
    #[serde(default)]
    pub isbn_13: Vec<String>,
    #[serde(default)]
    pub isbn_10: Vec<String>,
}

/// The year in an edition's free-text `publish_date` ("2014", "Oct 14, 2014", "2007-11-01",
/// "September 29, 2009"): the first four-digit number from 1000 to 2999.
fn year_in(date: &str) -> Option<i32> {
    date.split(|c: char| !c.is_ascii_digit())
        .filter(|w| w.len() == 4)
        .filter_map(|w| w.parse().ok())
        .find(|y| (1000..3000).contains(y))
}

/// The publication year of a work from its editions (OT-36, #5). Open Library's
/// `first_publish_year` is the earliest year of any edition, so one edition with a wrong date
/// wins. Here a year is left out when
/// - its edition carries an ISBN but the year is before [`FIRST_ISBN_YEAR`] (impossible), or
/// - it is the earliest, only one edition has it, and the next year comes more than
///   [`LONE_YEAR_GAP`] years later and is shared by two or more editions (repeated).
///
/// The earliest year left is the answer; `None` without any dated edition. A real first
/// edition is kept when later years are close (The Hobbit 1937, 1938), or when the next year
/// has a single edition (Moby Dick 1851, 1892).
#[must_use]
pub fn plausible_year(editions: &[EditionDate]) -> Option<i32> {
    let mut count: BTreeMap<i32, usize> = BTreeMap::new();
    for e in editions {
        let Some(y) = e.publish_date.as_deref().and_then(year_in) else {
            continue;
        };
        let has_isbn = !(e.isbn_13.is_empty() && e.isbn_10.is_empty());
        if has_isbn && y < FIRST_ISBN_YEAR {
            continue;
        }
        *count.entry(y).or_default() += 1;
    }
    let years: Vec<(i32, usize)> = count.into_iter().collect();
    let mut i = 0;
    while let (Some(&(y, n)), Some(&(next, m))) = (years.get(i), years.get(i + 1)) {
        if n == 1 && next - y > LONE_YEAR_GAP && m >= 2 {
            i += 1;
        } else {
            break;
        }
    }
    years.get(i).map(|&(y, _)| y)
}

/// A work's description: a plain string in some records, `{"type": "/type/text", "value":
/// ...}` in others (both recorded on 2026-11-12).
#[derive(Deserialize)]
#[serde(untagged)]
enum Text {
    Plain(String),
    Typed { value: String },
}

impl Text {
    fn into_string(self) -> String {
        match self {
            Self::Plain(s) | Self::Typed { value: s } => s,
        }
    }
}

/// `/works/{id}.json`.
#[derive(Deserialize)]
struct Work {
    title: String,
    description: Option<Text>,
    #[serde(default)]
    subjects: Vec<String>,
    /// Cover ids; the list can hold `-1` and `null`.
    #[serde(default)]
    covers: Vec<Option<i64>>,
}

fn check_kind(kind: &str) -> Result<(), ConnectorError> {
    if kind == KIND {
        Ok(())
    } else {
        Err(ConnectorError::Unsupported(format!("kind `{kind}`")))
    }
}

#[async_trait]
impl Search for OpenLibrary {
    async fn search(
        &self,
        ctx: &Ctx,
        req: &SearchRequest,
    ) -> Result<Vec<Snapshot>, ConnectorError> {
        check_kind(&req.kind)?;
        if let (Some(isbn), Some(typed)) = (isbn13(&req.query), compact_isbn(&req.query)) {
            return self.by_isbn(ctx, &typed, isbn).await;
        }
        let limit = req.limit.clamp(1, SEARCH_LIMIT).to_string();
        let mut query = vec![("q", req.query.as_str()), ("fields", FIELDS)];
        // "influences but doesn't exclude search results"; a two-letter code
        let lang = req
            .language
            .as_deref()
            .and_then(|l| l.get(..2))
            .filter(|l| l.chars().all(|c| c.is_ascii_lowercase()));
        if let Some(lang) = lang {
            query.push(("lang", lang));
        }
        query.push(("limit", &limit));
        let docs = self.search_docs(ctx, "search", &query).await?;
        Ok(docs.into_iter().filter_map(|d| self.snapshot(d)).collect())
    }
}

#[async_trait]
impl Details for OpenLibrary {
    async fn details(&self, ctx: &Ctx, req: &DetailsRequest) -> Result<Snapshot, ConnectorError> {
        check_kind(&req.kind)?;
        let work_of_edition;
        let work_id: &str = if is_olid(&req.id, 'W') {
            &req.id
        } else if is_olid(&req.id, 'M') {
            let url = self.url(&format!("/books/{}.json", req.id), &[])?;
            let edition: EditionRecord = get_json(ctx, ID, "edition", &url, headers()).await?;
            work_of_edition = edition
                .work()
                .map(String::from)
                .ok_or(ConnectorError::NotFound)?;
            &work_of_edition
        } else {
            return Err(ConnectorError::NotFound);
        };
        let url = self.url(&format!("/works/{work_id}.json"), &[])?;
        let work: Work = get_json(ctx, ID, "details", &url, headers()).await?;
        let doc = self.work_doc(ctx, work_id).await?;
        let own_cover = work.covers.iter().flatten().copied().find(|c| *c > 0);
        let (authors, year, pages, row_cover, editions) = doc.map_or_else(
            || (Vec::new(), None, None, None, None),
            |d| {
                (
                    d.author_name,
                    d.first_publish_year,
                    d.number_of_pages_median.filter(|p| *p > 0),
                    d.cover_i.filter(|c| *c > 0),
                    d.edition_count,
                )
            },
        );
        // one edition with a wrong date must not set the year (OT-36, #5)
        let year = self.edition_year(ctx, work_id, editions).await.or(year);
        let attributes = BookAttributes {
            authors,
            page_count: pages,
            subjects: work.subjects.into_iter().take(MAX_SUBJECTS).collect(),
            ..BookAttributes::default()
        };
        Ok(Snapshot {
            connector: ID.into(),
            kind: KIND.into(),
            // the id the item was asked by (a work id, or the edition id of an import)
            external_ids: vec![ExternalId::new(ID, req.id.clone())],
            title: work.title,
            original_title: None,
            year,
            description: non_empty(work.description.map(Text::into_string)),
            attributes: serde_json::to_value(attributes).unwrap_or_default(),
            images: own_cover
                .or(row_cover)
                .map(|c| self.cover(c))
                .into_iter()
                .collect(),
            complete: true,
            popularity: editions.map(f64::from),
            edition: None,
        })
    }
}

#[async_trait]
impl catalog_core::Images for OpenLibrary {
    async fn images(
        &self,
        ctx: &Ctx,
        req: &DetailsRequest,
    ) -> Result<Vec<ImageRef>, ConnectorError> {
        Ok(Details::details(self, ctx, req).await?.images)
    }
}

impl Connector for OpenLibrary {
    fn info(&self) -> &ConnectorInfo {
        &self.info
    }

    fn as_search(&self) -> Option<&dyn Search> {
        Some(self)
    }

    fn as_details(&self) -> Option<&dyn Details> {
        Some(self)
    }

    fn as_images(&self) -> Option<&dyn catalog_core::Images> {
        Some(self)
    }

    fn as_editions(&self) -> Option<&dyn Editions> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::{EditionDate, plausible_year, work_id, year_in};

    fn ed(date: &str, isbn: bool) -> EditionDate {
        EditionDate {
            publish_date: Some(date.into()),
            isbn_13: if isbn {
                vec!["9780000000000".into()]
            } else {
                vec![]
            },
            isbn_10: vec![],
        }
    }

    #[test]
    fn the_year_of_a_free_text_publish_date() {
        assert_eq!(year_in("Oct 14, 2014"), Some(2014));
        assert_eq!(year_in("2007-11-01"), Some(2007));
        assert_eq!(year_in("September 29, 2009"), Some(2009));
        assert_eq!(year_in("1960"), Some(1960));
        assert_eq!(year_in("c. 19th century"), None);
        assert_eq!(year_in(""), None);
    }

    /// OT-36 (#5), the two recorded cases and the classics the rule must not change.
    #[test]
    fn one_edition_with_a_wrong_date_does_not_set_the_year() {
        // "Betrayed" (OL14957436W, recorded 2026-11-19): one edition says 2001, it came out
        // in 2007, the year most editions share
        let betrayed: Vec<EditionDate> = [
            "2007-11-01",
            "2007-10-02",
            "2007",
            "2007",
            "Aug 01, 2017",
            "2009",
            "2010",
            "2009",
            "2009",
            "2010",
            "Jul 19, 2013",
            "Sep 23, 2001",
            "Sep 17, 2007",
            "2009",
            "September 29, 2009",
            "2008",
            "October 2, 2007",
            "2011",
        ]
        .into_iter()
        .map(|d| ed(d, true))
        .collect();
        assert_eq!(plausible_year(&betrayed), Some(2007));
        // an ISBN before ISBNs existed
        assert_eq!(
            plausible_year(&[ed("1960", true), ed("2014", true), ed("2014", true)]),
            Some(2014)
        );
        assert_eq!(
            plausible_year(&[ed("1960", false), ed("2014", true), ed("2014", true)]),
            Some(2014),
            "without an ISBN the gap rule still applies"
        );
    }

    #[test]
    fn real_first_editions_stay() {
        // Moby Dick: the first edition alone, the next 41 years later with one edition
        let moby = [
            ed("1851", false),
            ed("1892", false),
            ed("1900", false),
            ed("1900", false),
        ];
        assert_eq!(plausible_year(&moby), Some(1851));
        // The Hobbit: the next year is close
        let hobbit = [ed("1937", false), ed("1938", false), ed("1938", false)];
        assert_eq!(plausible_year(&hobbit), Some(1937));
        // a hardcover, then paperbacks five years later: within the gap
        let five = [ed("2005", true), ed("2010", true), ed("2010", true)];
        assert_eq!(plausible_year(&five), Some(2005));
        // two editions only
        assert_eq!(
            plausible_year(&[ed("1990", true), ed("1999", true)]),
            Some(1990)
        );
        assert_eq!(plausible_year(&[]), None);
        assert_eq!(plausible_year(&[ed("n.d.", false)]), None);
    }

    /// Review BOOK-13: a search row is kept whichever form its key has.
    #[test]
    fn a_work_key_is_read_with_and_without_its_prefix() {
        assert_eq!(work_id("/works/OL45804W"), Some("OL45804W"));
        assert_eq!(work_id("OL45804W"), Some("OL45804W"));
        assert_eq!(work_id("/books/OL7353617M"), None);
        assert_eq!(work_id("OL7353617M"), None);
        assert_eq!(work_id("/works/../x"), None);
        assert_eq!(work_id(""), None);
    }
}
