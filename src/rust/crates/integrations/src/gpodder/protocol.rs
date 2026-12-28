//! The wire shapes of the gpodder.net API version 2 subset AntennaPod uses (#37, DEC-939),
//! written from the public API documentation only (DEC-169): devices, subscription changes
//! and episode actions. Everything here is plain data and pure rules, tested on synthetic
//! requests in the documented shape.

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Longest feed or media address kept.
pub const MAX_URL: usize = 2000;
/// Longest device id (the docs allow `[\w.-]+`).
pub const MAX_DEVICE_ID: usize = 64;
/// Longest device caption kept.
pub const MAX_CAPTION: usize = 100;
/// Most feeds in one subscription upload.
pub const MAX_CHANGES: usize = 5000;
/// Most actions in one episode upload.
pub const MAX_ACTIONS: usize = 10_000;
/// The device types of the docs.
pub const DEVICE_TYPES: [&str; 5] = ["desktop", "laptop", "mobile", "server", "other"];
/// The action types of the docs.
pub const ACTIONS: [&str; 5] = ["download", "play", "delete", "new", "flattr"];
/// Seconds before the end from which an episode counts as listened (DEC-937 ruling 7).
pub const END_SECONDS: i64 = 120;

/// Addresses an upload had rewritten: (as sent, as kept; empty: ignored).
pub type Rewritten = Vec<(String, String)>;

/// A request the docs would answer with `400 Bad Request`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct BadRequest(pub String);

fn bad(m: impl Into<String>) -> BadRequest {
    BadRequest(m.into())
}

/// Is `id` a device id of the docs (`[\w.-]+`, at most [`MAX_DEVICE_ID`] characters)?
#[must_use]
pub fn valid_device_id(id: &str) -> bool {
    !id.is_empty()
        && id.chars().count() <= MAX_DEVICE_ID
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '-')
}

/// The last path segment of a call without its `.json` (`robin.json` -> `robin`); `None`
/// for another format.
#[must_use]
pub fn json_segment(segment: &str) -> Option<&str> {
    segment.strip_suffix(".json").filter(|s| !s.is_empty())
}

/// A feed or media address as the docs sanitise it: surrounding blanks go; an address that
/// is not `http`/`https`, holds blanks or control characters, or is too long becomes empty
/// (ignored, and reported in `update_urls`).
#[must_use]
pub fn sanitize_url(raw: &str) -> String {
    let t = raw.trim();
    let lower = t.to_ascii_lowercase();
    let scheme = lower.starts_with("http://") || lower.starts_with("https://");
    if !scheme
        || t.len() > MAX_URL
        || t.chars().any(|c| c.is_whitespace() || c.is_control())
        || url::Url::parse(t).is_err()
    {
        return String::new();
    }
    t.to_string()
}

/// `POST /api/2/devices/<user>/<device>.json`: only the keys sent are changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct DeviceUpdate {
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
}

impl DeviceUpdate {
    /// The update with a trimmed caption and a known type.
    ///
    /// # Errors
    /// A type the docs do not list.
    pub fn checked(self) -> Result<Self, BadRequest> {
        let kind = match self.kind.map(|k| k.trim().to_ascii_lowercase()) {
            Some(k) if DEVICE_TYPES.contains(&k.as_str()) => Some(k),
            Some(_) => return Err(bad("type: desktop, laptop, mobile, server or other")),
            None => None,
        };
        let caption = self
            .caption
            .map(|c| c.trim().chars().take(MAX_CAPTION).collect::<String>());
        Ok(Self { caption, kind })
    }
}

/// One device in `GET /api/2/devices/<user>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceOut {
    pub id: String,
    pub caption: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub subscriptions: u32,
}

/// `POST /api/2/subscriptions/<user>/<device>.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct SubscriptionChanges {
    #[serde(default)]
    pub add: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
}

/// The answer of an upload: the server's timestamp and the addresses it rewrote.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UploadAnswer {
    pub timestamp: i64,
    pub update_urls: Vec<(String, String)>,
}

/// `GET /api/2/subscriptions/<user>/<device>.json?since=<t>`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionDelta {
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub timestamp: i64,
}

/// Subscription changes with sanitised addresses: what to add, what to remove and the
/// rewritten pairs for `update_urls`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanChanges {
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub update_urls: Vec<(String, String)>,
}

/// Sanitise an upload. The same feed in `add` and `remove` is refused (the docs: 400).
///
/// # Errors
/// A feed in both lists, too many feeds.
pub fn clean_changes(c: SubscriptionChanges) -> Result<CleanChanges, BadRequest> {
    if c.add.len() + c.remove.len() > MAX_CHANGES {
        return Err(bad(format!("at most {MAX_CHANGES} feeds per upload")));
    }
    let mut out = CleanChanges::default();
    let take = |list: Vec<String>, into: &mut Vec<String>, rewritten: &mut Vec<_>| {
        for raw in list {
            let clean = sanitize_url(&raw);
            if clean != raw {
                rewritten.push((raw, clean.clone()));
            }
            if !clean.is_empty() && !into.contains(&clean) {
                into.push(clean);
            }
        }
    };
    let mut update_urls = Vec::new();
    take(c.add, &mut out.add, &mut update_urls);
    take(c.remove, &mut out.remove, &mut update_urls);
    if out.add.iter().any(|a| out.remove.contains(a)) {
        return Err(bad("the same feed is in add and remove"));
    }
    out.update_urls = update_urls;
    Ok(out)
}

/// One uploaded episode action, read leniently: unknown keys are ignored, numbers may come
/// as floats, `guid` (sent by some clients, the Nextcloud flavour) is kept when present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpisodeAction {
    pub podcast: String,
    pub episode: String,
    pub guid: Option<String>,
    pub device: Option<String>,
    pub action: String,
    /// The action's own time; `None`: the time it arrives.
    pub timestamp: Option<DateTime<Utc>>,
    pub started: Option<i64>,
    pub position: Option<i64>,
    pub total: Option<i64>,
}

/// An action time as clients send it: ISO 8601 in UTC with or without `Z`, an offset or
/// fractions (`2009-12-12T09:00:00`), or Unix seconds.
#[must_use]
pub fn parse_time(v: &Value) -> Option<DateTime<Utc>> {
    if let Some(n) = v.as_i64() {
        return DateTime::from_timestamp(n, 0);
    }
    let s = v.as_str()?.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.with_timezone(&Utc));
    }
    for f in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
    ] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, f) {
            return Some(t.and_utc());
        }
    }
    None
}

/// An action time as the server answers it (the docs' example: `2009-12-12T09:00:00`).
#[must_use]
pub fn format_time(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn seconds(v: Option<&Value>, field: &str) -> Result<Option<i64>, BadRequest> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(v) => {
            #[allow(clippy::cast_possible_truncation)]
            let n = v
                .as_i64()
                .or_else(|| {
                    v.as_f64()
                        .filter(|f| f.is_finite())
                        .map(|f| f.round() as i64)
                })
                .ok_or_else(|| bad(format!("{field}: a number of seconds")))?;
            if n < 0 {
                return Err(bad(format!("{field}: not negative")));
            }
            Ok(Some(n))
        }
    }
}

fn text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// Read one action of an upload.
///
/// # Errors
/// A missing `podcast`, `episode` or `action`, an unknown action, a time or number that
/// does not read.
pub fn parse_action(v: &Value) -> Result<EpisodeAction, BadRequest> {
    let o = v
        .as_object()
        .ok_or_else(|| bad("each action is an object"))?;
    let podcast = o
        .get("podcast")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("podcast: the feed address is missing"))?
        .to_string();
    let episode = o
        .get("episode")
        .and_then(Value::as_str)
        .ok_or_else(|| bad("episode: the media address is missing"))?
        .to_string();
    let action = text(o.get("action"))
        .map(|a| a.to_ascii_lowercase())
        .ok_or_else(|| bad("action is missing"))?;
    if !ACTIONS.contains(&action.as_str()) {
        return Err(bad("action: download, play, delete, new or flattr"));
    }
    let timestamp = match o.get("timestamp") {
        None | Some(Value::Null) => None,
        Some(t) => Some(parse_time(t).ok_or_else(|| bad("timestamp: ISO 8601 in UTC"))?),
    };
    let device = text(o.get("device")).filter(|d| valid_device_id(d));
    let guid = text(o.get("guid")).map(|g| g.chars().take(MAX_URL).collect());
    Ok(EpisodeAction {
        podcast,
        episode,
        guid,
        device,
        action,
        timestamp,
        started: seconds(o.get("started"), "started")?,
        position: seconds(o.get("position"), "position")?,
        total: seconds(o.get("total"), "total")?,
    })
}

/// Read an upload of episode actions: a JSON array (the docs) or, leniently, an object
/// with an `actions` array. Addresses are sanitised; actions whose addresses become empty
/// are left out and reported in `update_urls`.
///
/// # Errors
/// A body that is not JSON or not a list of actions, too many actions, a refused action.
pub fn parse_actions(body: &[u8]) -> Result<(Vec<EpisodeAction>, Rewritten), BadRequest> {
    let v: Value = serde_json::from_slice(body).map_err(|_| bad("the body is not JSON"))?;
    let list = match &v {
        Value::Array(a) => a,
        Value::Object(o) => o
            .get("actions")
            .and_then(Value::as_array)
            .ok_or_else(|| bad("a list of episode actions is expected"))?,
        _ => return Err(bad("a list of episode actions is expected")),
    };
    if list.len() > MAX_ACTIONS {
        return Err(bad(format!("at most {MAX_ACTIONS} actions per upload")));
    }
    let mut out = Vec::with_capacity(list.len());
    let mut update_urls: Vec<(String, String)> = Vec::new();
    for item in list {
        let mut a = parse_action(item)?;
        let mut keep = true;
        for raw in [&mut a.podcast, &mut a.episode] {
            let clean = sanitize_url(raw);
            if clean != *raw {
                let pair = (raw.clone(), clean.clone());
                if !update_urls.contains(&pair) {
                    update_urls.push(pair);
                }
            }
            keep &= !clean.is_empty();
            *raw = clean;
        }
        if keep {
            out.push(a);
        }
    }
    Ok((out, update_urls))
}

/// One action in `GET /api/2/episodes/<user>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionOut {
    pub podcast: String,
    pub episode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    pub action: String,
    pub timestamp: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}

/// `GET /api/2/episodes/<user>.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionsAnswer {
    pub actions: Vec<ActionOut>,
    pub timestamp: i64,
}

/// Does a play at `position` of `total` seconds count as listened? At 90 % of the length or
/// within [`END_SECONDS`] of its end, whichever comes first (DEC-937 ruling 7); the
/// two-minute rule needs half of the episode heard, so a short clip does not count when it
/// is opened (DEC-967).
#[must_use]
pub fn listened(position: i64, total: i64) -> bool {
    if total <= 0 || position <= 0 {
        return false;
    }
    let position = position.min(total);
    position * 10 >= total * 9 || (total - position <= END_SECONDS && position * 2 >= total)
}

/// A device password as the card shows it once: 20 letters and digits in groups of five,
/// typeable on a phone (`abcde-fghij-klmno-pqrst`), from a random token.
#[must_use]
pub fn shown_password(token: &str) -> String {
    let chars: Vec<char> = token
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .take(20)
        .collect();
    chars
        .chunks(5)
        .map(|c| c.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-")
}

/// What a typed device password is compared as: lower case, without dashes and blanks.
#[must_use]
pub fn password_key(typed: &str) -> String {
    typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// A candidate episode for a number: its media address, its guid and the numbers its feed
/// gives, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyCandidate {
    pub media_url: String,
    pub guid: Option<String>,
    pub season: Option<u32>,
    pub number: Option<u32>,
}

/// An episode of a podcast with its number, given once (review F-2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodeKey {
    pub season: u32,
    pub number: u32,
    pub media_url: String,
    pub guid: Option<String>,
}

/// The numbers of the new candidates (DEC-966): a candidate whose guid or media address
/// has a number keeps it; a new one takes the season and number its feed gives when that
/// number is free, else the next free number of its season (season 1 when the feed gives
/// none). `candidates` come oldest first, so a first fetch numbers by publication date.
/// Numbers once given never change.
#[must_use]
pub fn assign_numbers(existing: &[EpisodeKey], candidates: &[KeyCandidate]) -> Vec<EpisodeKey> {
    let mut all: Vec<EpisodeKey> = existing.to_vec();
    let mut added = Vec::new();
    for c in candidates {
        let known = all.iter().any(|k| {
            k.media_url == c.media_url || (c.guid.is_some() && k.guid.is_some() && k.guid == c.guid)
        });
        if known || c.media_url.is_empty() {
            continue;
        }
        let season = c.season.filter(|s| *s > 0).unwrap_or(1);
        let taken = |n: u32| all.iter().any(|k| k.season == season && k.number == n);
        let number = match c.number.filter(|n| *n > 0) {
            Some(n) if !taken(n) => n,
            _ => {
                all.iter()
                    .filter(|k| k.season == season)
                    .map(|k| k.number)
                    .max()
                    .unwrap_or(0)
                    + 1
            }
        };
        let key = EpisodeKey {
            season,
            number,
            media_url: c.media_url.clone(),
            guid: c.guid.clone(),
        };
        all.push(key.clone());
        added.push(key);
    }
    added
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn device_ids_follow_the_docs() {
        assert!(valid_device_id("phone-au90f923023.203f9j23f"));
        assert!(valid_device_id("antennapod_pixel"));
        assert!(!valid_device_id(""));
        assert!(!valid_device_id("a/b"));
        assert!(!valid_device_id("has space"));
        assert!(!valid_device_id(&"x".repeat(65)));
        assert_eq!(json_segment("robin.json"), Some("robin"));
        assert_eq!(
            json_segment("phone-au90f923023.203f9j23f.json"),
            Some("phone-au90f923023.203f9j23f")
        );
        assert_eq!(json_segment("robin.opml"), None);
        assert_eq!(json_segment(".json"), None);
    }

    #[test]
    fn addresses_are_sanitised_like_the_docs_say() {
        assert_eq!(
            sanitize_url("http://example.org/podcast.rss "),
            "http://example.org/podcast.rss"
        );
        assert_eq!(sanitize_url("ftp://example.org/feed"), "");
        assert_eq!(sanitize_url("example.org/feed"), "");
        assert_eq!(sanitize_url("https://exa mple.org/feed"), "");
        assert_eq!(
            sanitize_url(&format!("https://e.org/{}", "a".repeat(MAX_URL))),
            ""
        );
    }

    #[test]
    fn subscription_uploads_are_cleaned_and_a_feed_in_both_lists_is_refused() {
        let c = clean_changes(SubscriptionChanges {
            add: vec![
                "http://example.com/feed.rss".into(),
                "http://example.org/podcast.php ".into(),
                "gopher://old.example/".into(),
            ],
            remove: vec!["http://example.net/foo.xml".into()],
        })
        .unwrap();
        assert_eq!(
            c.add,
            vec![
                "http://example.com/feed.rss",
                "http://example.org/podcast.php"
            ]
        );
        assert_eq!(c.remove, vec!["http://example.net/foo.xml"]);
        assert_eq!(
            c.update_urls,
            vec![
                (
                    "http://example.org/podcast.php ".to_string(),
                    "http://example.org/podcast.php".to_string()
                ),
                ("gopher://old.example/".to_string(), String::new()),
            ]
        );
        let both = clean_changes(SubscriptionChanges {
            add: vec!["http://example.com/feed.rss".into()],
            remove: vec!["http://example.com/feed.rss ".into()],
        });
        assert!(both.is_err());
    }

    #[test]
    fn times_read_in_the_shapes_clients_send() {
        let want: DateTime<Utc> = "2009-12-12T09:00:00Z".parse().unwrap();
        for v in [
            json!("2009-12-12T09:00:00"),
            json!("2009-12-12T09:00:00Z"),
            json!("2009-12-12T09:00:00.000Z"),
            json!("2009-12-12T10:00:00+01:00"),
            json!(1_260_608_400),
        ] {
            assert_eq!(parse_time(&v), Some(want), "{v}");
        }
        assert_eq!(parse_time(&json!("yesterday")), None);
        assert_eq!(format_time(want), "2009-12-12T09:00:00");
    }

    /// The upload of the docs' example, plus what AntennaPod adds (a guid, a device, a time).
    #[test]
    fn an_upload_in_the_documented_shape_reads() {
        let body = json!([
            {"podcast": "http://example.org/podcast.php", "episode": "http://ftp.example.org/foo.ogg",
             "action": "play", "started": 15, "position": 120, "total": 500},
            {"podcast": "http://example.org/podcast.php", "episode": "http://ftp.example.org/bar.ogg",
             "guid": "bar-1", "device": "pixel", "action": "PLAY",
             "timestamp": "2026-12-28T09:00:00", "started": 0, "position": 1790.4, "total": 1800,
             "unknown": true},
            {"podcast": "http://example.org/podcast.php", "episode": "http://ftp.example.org/foo.ogg",
             "action": "download", "timestamp": "2026-12-28T08:00:00"},
            {"podcast": "http://example.org/podcast.php", "episode": "file:///sdcard/x.mp3",
             "action": "delete"}
        ]);
        let (actions, rewritten) = parse_actions(body.to_string().as_bytes()).unwrap();
        assert_eq!(actions.len(), 3);
        assert_eq!(actions[0].timestamp, None);
        assert_eq!(actions[0].position, Some(120));
        assert_eq!(actions[1].action, "play");
        assert_eq!(actions[1].position, Some(1790));
        assert_eq!(actions[1].guid.as_deref(), Some("bar-1"));
        assert_eq!(actions[1].device.as_deref(), Some("pixel"));
        assert_eq!(actions[2].action, "download");
        assert_eq!(
            rewritten,
            vec![("file:///sdcard/x.mp3".to_string(), String::new())]
        );
    }

    #[test]
    fn refused_uploads_say_why() {
        for (body, why) in [
            (json!({"podcast": "x"}), "a list of episode actions"),
            (
                json!([{"episode": "http://e.org/a.mp3", "action": "play"}]),
                "podcast",
            ),
            (
                json!([{"podcast": "http://e.org/f", "action": "play"}]),
                "episode",
            ),
            (
                json!([{"podcast": "http://e.org/f", "episode": "http://e.org/a", "action": "skip"}]),
                "action",
            ),
            (
                json!([{"podcast": "http://e.org/f", "episode": "http://e.org/a", "action": "play",
                    "position": -3, "total": 10}]),
                "position",
            ),
            (
                json!([{"podcast": "http://e.org/f", "episode": "http://e.org/a", "action": "play",
                    "timestamp": "soon"}]),
                "timestamp",
            ),
        ] {
            let e = parse_actions(body.to_string().as_bytes()).unwrap_err();
            assert!(e.0.contains(why), "{e} for {body}");
        }
        assert!(parse_actions(b"not json").is_err());
        let wrapped = json!({"actions": []});
        assert_eq!(
            parse_actions(wrapped.to_string().as_bytes())
                .unwrap()
                .0
                .len(),
            0
        );
    }

    #[test]
    fn device_updates_take_known_types_only() {
        let u = DeviceUpdate {
            caption: Some("  AntennaPod on my phone ".into()),
            kind: Some("Mobile".into()),
        }
        .checked()
        .unwrap();
        assert_eq!(u.caption.as_deref(), Some("AntennaPod on my phone"));
        assert_eq!(u.kind.as_deref(), Some("mobile"));
        assert!(
            DeviceUpdate {
                caption: None,
                kind: Some("toaster".into())
            }
            .checked()
            .is_err()
        );
    }

    /// DEC-937 ruling 7: a 60-minute episode counts after 54 minutes; a 10-minute one at 8
    /// minutes (2 minutes before its end); a short clip not when it is opened.
    #[test]
    fn an_episode_counts_at_ninety_percent_or_two_minutes_before_its_end() {
        assert!(!listened(3239, 3600));
        assert!(listened(3240, 3600));
        assert!(listened(480, 600));
        assert!(!listened(479, 600));
        assert!(listened(4000, 3600));
        assert!(!listened(0, 90));
        assert!(!listened(10, 90));
        assert!(listened(45, 90));
        assert!(!listened(100, 0));
    }

    #[test]
    fn device_passwords_are_typeable_and_compared_loosely() {
        let shown = shown_password("Ab3_dE-f9GhIjKlMnOpQrStUvWxYz0123");
        assert_eq!(shown, "ab3de-f9ghi-jklmn-opqrs");
        assert_eq!(password_key(&shown), "ab3def9ghijklmnopqrs");
        assert_eq!(
            password_key(" AB3DE f9ghi-JKLMN-opqrs "),
            password_key(&shown)
        );
    }

    fn cand(
        url: &str,
        guid: Option<&str>,
        season: Option<u32>,
        number: Option<u32>,
    ) -> KeyCandidate {
        KeyCandidate {
            media_url: url.into(),
            guid: guid.map(String::from),
            season,
            number,
        }
    }

    /// Review F-2: numbers are given once; an older episode that turns up later takes the
    /// next free number instead of moving the others.
    #[test]
    fn numbers_are_given_once_and_never_move() {
        let first = assign_numbers(
            &[],
            &[
                cand("https://e.org/1.mp3", Some("g1"), None, None),
                cand("https://e.org/2.mp3", Some("g2"), None, None),
            ],
        );
        assert_eq!(
            first
                .iter()
                .map(|k| (k.season, k.number))
                .collect::<Vec<_>>(),
            vec![(1, 1), (1, 2)]
        );
        let later = assign_numbers(
            &first,
            &[
                cand("https://e.org/0.mp3", Some("g0"), None, None),
                cand("https://cdn.e.org/1.mp3", Some("g1"), None, None),
                cand("https://e.org/2.mp3", None, None, None),
                cand("https://e.org/3.mp3", Some("g3"), None, None),
            ],
        );
        assert_eq!(
            later
                .iter()
                .map(|k| (k.media_url.as_str(), k.number))
                .collect::<Vec<_>>(),
            vec![("https://e.org/0.mp3", 3), ("https://e.org/3.mp3", 4)]
        );
    }

    #[test]
    fn the_feeds_own_numbers_are_used_while_they_are_free() {
        let keys = assign_numbers(
            &[],
            &[
                cand("https://e.org/t.mp3", None, None, None),
                cand("https://e.org/a.mp3", None, Some(2), Some(1)),
                cand("https://e.org/b.mp3", None, Some(2), Some(2)),
                cand("https://e.org/c.mp3", None, Some(1), Some(1)),
                cand("https://e.org/d.mp3", None, Some(0), Some(5)),
            ],
        );
        assert_eq!(
            keys.iter()
                .map(|k| (k.season, k.number))
                .collect::<Vec<_>>(),
            vec![(1, 1), (2, 1), (2, 2), (1, 2), (1, 5)]
        );
    }
}
