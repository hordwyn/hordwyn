//! Audiobookshelf (#36): our own client, written from the public API documentation only
//! (DEC-169; the server is GPL-3.0, no code of it is read). Field names are protocol facts:
//! `GET /api/me` (the user and their `mediaProgress`), `GET /api/libraries`,
//! `GET /api/items/<id>` (book metadata: `title`, `authors`/`authorName`, `narrators`,
//! `publishedYear`, `isbn`, `asin`; `media.duration`), and Media Progress (`libraryItemId`,
//! `episodeId`, `duration`, `currentTime`, `isFinished`, `lastUpdate`, `startedAt`,
//! `finishedAt`, times in milliseconds since the epoch).
//!
//! What counts (design Q7 with the owner's rulings, DEC-937): the position becomes
//! `Position {seconds}` dated by `lastUpdate`, at most one step per sync and only when it moved
//! by [`MIN_MOVE_SECS`] or more; `isFinished` completes the entry, dated by `finishedAt`; a play
//! after a finish starts "Listen again" only after about ten minutes of real listening
//! ([`LISTEN_AGAIN_SECS`], review F-3), never on a tap on play. Podcast episodes and ebooks
//! are not read (DEC-941, DEC-938).

use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A position is recorded only when it moved by this much since the last one.
pub const MIN_MOVE_SECS: u64 = 60;
/// Listening past the start of a finished audiobook that starts "Listen again" (F-3).
pub const LISTEN_AGAIN_SECS: u64 = 600;

/// One entry of the user's progress list, as the sync reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteProgress {
    pub item_id: String,
    pub current_time: u64,
    pub duration: Option<u64>,
    pub finished: bool,
    pub last_update: DateTime<Utc>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
}

/// What the server says about a book (shown on the waiting list to its owner only; its cover
/// is never taken: it sits behind the member's token on their own server).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteBook {
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isbn13: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<u64>,
    /// Audio files: an ebook-only item has none and is not read (DEC-938).
    #[serde(default)]
    pub audio: bool,
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "milliseconds since the epoch fit an i64 for any real date"
)]
fn millis(v: &Value) -> Option<DateTime<Utc>> {
    let ms = v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))?;
    (ms > 0)
        .then(|| Utc.timestamp_millis_opt(ms).single())
        .flatten()
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "checked finite and not negative; whole seconds are wanted"
)]
fn seconds(v: &Value) -> Option<u64> {
    v.as_f64()
        .filter(|f| f.is_finite() && *f >= 0.0)
        .map(|f| f as u64)
}

/// The book progress of a `mediaProgress` list (`GET /api/me`); podcast episodes
/// (`episodeId` set) are left out.
#[must_use]
pub fn progress_list(me: &Value) -> Vec<RemoteProgress> {
    me["mediaProgress"]
        .as_array()
        .map(|list| list.iter().filter_map(progress).collect())
        .unwrap_or_default()
}

/// One Media Progress object; `None` for a podcast episode or an entry without a
/// `libraryItemId` or `lastUpdate`.
#[must_use]
pub fn progress(p: &Value) -> Option<RemoteProgress> {
    if p["episodeId"].as_str().is_some_and(|e| !e.is_empty()) {
        return None;
    }
    Some(RemoteProgress {
        item_id: p["libraryItemId"]
            .as_str()
            .filter(|s| !s.is_empty())?
            .into(),
        current_time: seconds(&p["currentTime"]).unwrap_or(0),
        duration: seconds(&p["duration"]).filter(|d| *d > 0),
        finished: p["isFinished"].as_bool().unwrap_or(false),
        last_update: millis(&p["lastUpdate"])?,
        started_at: millis(&p["startedAt"]),
        finished_at: millis(&p["finishedAt"]),
    })
}

fn text(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// The ISBN-13 of an `isbn` field (an ISBN-10 is converted); `None` when it is not one.
#[must_use]
pub fn isbn13(raw: &str) -> Option<String> {
    domain::edition::isbn13(raw)
}

/// A library item (`GET /api/items/<id>`); `None` for anything but a book.
#[must_use]
pub fn book(item: &Value) -> Option<RemoteBook> {
    if item["mediaType"].as_str().is_some_and(|t| t != "book") {
        return None;
    }
    let media = &item["media"];
    let meta = &media["metadata"];
    let title = text(&meta["title"])?;
    let mut authors: Vec<String> = meta["authors"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| text(&x["name"])).collect())
        .unwrap_or_default();
    if authors.is_empty()
        && let Some(names) = text(&meta["authorName"])
    {
        authors = names.split(',').map(|s| s.trim().to_string()).collect();
    }
    let year = text(&meta["publishedYear"])
        .and_then(|y| y.get(..4).and_then(|y| y.parse().ok()))
        .filter(|y| (1000..=2999).contains(y));
    let audio = media["audioFiles"].as_array().map_or_else(
        || seconds(&media["duration"]).is_some_and(|d| d > 0),
        |a| !a.is_empty(),
    ) || media["numAudioFiles"].as_u64().is_some_and(|n| n > 0);
    Some(RemoteBook {
        title,
        authors,
        year,
        isbn13: text(&meta["isbn"]).and_then(|i| isbn13(&i)),
        asin: text(&meta["asin"]).map(|a| a.to_ascii_uppercase()),
        duration: seconds(&media["duration"]).filter(|d| *d > 0),
        audio,
    })
}

/// What the sync saw of a remote item last (kept on its link).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// The last position recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u64>,
    /// The finish recorded (`finishedAt` of the server).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<DateTime<Utc>>,
    /// A listen again was started after that finish.
    #[serde(default)]
    pub again: bool,
}

/// One step the sync records for a remote item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// A position, dated.
    Position { seconds: u64, at: DateTime<Utc> },
    /// The audiobook was finished (the position at its end, then Completed).
    Finish { seconds: u64, at: DateTime<Utc> },
    /// "Listen again" starts (the marker), dated before the position that follows it.
    ListenAgain { at: DateTime<Utc> },
}

/// The steps for a remote progress, given what was seen last and whether the person's entry
/// is Completed now. Pure: the sync applies them with op ids built from the connection, the
/// remote id and the server's own times, so a second run records nothing new (DEC-159,
/// review F-7).
#[must_use]
pub fn decide(seen: &Seen, remote: &RemoteProgress, completed: bool) -> (Vec<Step>, Seen) {
    let mut next = seen.clone();
    let mut steps = Vec::new();
    if remote.finished {
        let at = remote.finished_at.unwrap_or(remote.last_update);
        if seen.finished_at != Some(at) || seen.again {
            let seconds = remote
                .duration
                .unwrap_or(remote.current_time)
                .max(remote.current_time);
            steps.push(Step::Finish { seconds, at });
            next.finished_at = Some(at);
            next.position = Some(seconds);
            next.again = false;
        }
        return (steps, next);
    }
    let finished_before = seen.finished_at.or(remote.finished_at);
    if (completed || seen.finished_at.is_some()) && !seen.again {
        // a play after a finish: only real listening starts a listen again (F-3)
        let after_finish = finished_before.is_none_or(|f| remote.last_update > f);
        if remote.current_time >= LISTEN_AGAIN_SECS && after_finish {
            let earliest = finished_before.map(|f| f + chrono::Duration::seconds(1));
            let back = i64::try_from(remote.current_time).unwrap_or(0);
            let start = remote.last_update - chrono::Duration::seconds(back);
            let at = earliest.map_or(start, |e| start.max(e));
            let at = at.min(remote.last_update - chrono::Duration::milliseconds(1));
            steps.push(Step::ListenAgain { at });
            steps.push(Step::Position {
                seconds: remote.current_time,
                at: remote.last_update,
            });
            next.again = true;
            next.position = Some(remote.current_time);
        }
        return (steps, next);
    }
    let moved = seen
        .position
        .is_none_or(|p| p.abs_diff(remote.current_time) >= MIN_MOVE_SECS);
    if moved && remote.current_time > 0 {
        steps.push(Step::Position {
            seconds: remote.current_time,
            at: remote.last_update,
        });
        next.position = Some(remote.current_time);
    }
    (steps, next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn remote(t: u64, finished: bool, last: &str, finished_at: Option<&str>) -> RemoteProgress {
        RemoteProgress {
            item_id: "li_1".into(),
            current_time: t,
            duration: Some(36_000),
            finished,
            last_update: at(last),
            started_at: None,
            finished_at: finished_at.map(at),
        }
    }

    #[test]
    fn the_progress_list_keeps_books_and_reads_milliseconds() {
        let me = serde_json::json!({"mediaProgress": [
            {"id": "p1", "libraryItemId": "li_1", "episodeId": null, "duration": 36000.5,
             "progress": 0.1, "currentTime": 3600.9, "isFinished": false,
             "lastUpdate": 1_767_265_200_000_i64, "startedAt": 1_767_261_600_000_i64, "finishedAt": null},
            {"id": "p2", "libraryItemId": "li_pod", "episodeId": "ep_1", "currentTime": 10,
             "lastUpdate": 1_767_265_200_000_i64},
            {"id": "p3", "libraryItemId": "li_2", "isFinished": true, "currentTime": 0,
             "lastUpdate": 1_767_265_300_000_i64, "finishedAt": 1_767_265_300_000_i64},
            {"id": "p4", "currentTime": 3}
        ]});
        let list = progress_list(&me);
        assert_eq!(
            list.len(),
            2,
            "the podcast episode and the broken entry are left out"
        );
        assert_eq!(list[0].item_id, "li_1");
        assert_eq!(list[0].current_time, 3600);
        assert_eq!(list[0].duration, Some(36_000));
        assert_eq!(list[0].last_update, at("2026-01-01T11:00:00Z"));
        assert!(list[1].finished);
        assert_eq!(list[1].finished_at, Some(at("2026-01-01T11:01:40Z")));
    }

    #[test]
    fn books_are_read_from_expanded_and_minified_items() {
        let expanded = serde_json::json!({"id": "li_1", "mediaType": "book", "media": {
            "metadata": {"title": " The Long Way ", "authors": [{"id": "a", "name": "Robin Reed"}],
                "narrators": ["N"], "publishedYear": "2014", "isbn": "0-306-40615-2", "asin": "b00abc1234"},
            "duration": 36000.2, "audioFiles": [{"ino": "1"}]}});
        let b = book(&expanded).unwrap();
        assert_eq!(b.title, "The Long Way");
        assert_eq!(b.authors, vec!["Robin Reed".to_string()]);
        assert_eq!(b.year, Some(2014));
        assert_eq!(b.isbn13.as_deref(), Some("9780306406157"));
        assert_eq!(b.asin.as_deref(), Some("B00ABC1234"));
        assert!(b.audio);
        let minified = serde_json::json!({"mediaType": "book", "media": {
            "metadata": {"title": "Ebook only", "authorName": "A, B", "isbn": "nonsense"},
            "duration": 0, "numAudioFiles": 0, "ebookFormat": "epub"}});
        let m = book(&minified).unwrap();
        assert_eq!(m.authors, vec!["A".to_string(), "B".to_string()]);
        assert_eq!(m.isbn13, None);
        assert!(!m.audio, "an ebook-only item has no audio");
        let podcast =
            serde_json::json!({"mediaType": "podcast", "media": {"metadata": {"title": "P"}}});
        assert_eq!(book(&podcast), None);
    }

    #[test]
    fn a_position_is_recorded_when_it_moved_a_minute() {
        let (steps, seen) = decide(
            &Seen::default(),
            &remote(600, false, "2026-01-01T10:00:00Z", None),
            false,
        );
        assert_eq!(
            steps,
            vec![Step::Position {
                seconds: 600,
                at: at("2026-01-01T10:00:00Z")
            }]
        );
        let (steps, seen) = decide(
            &seen,
            &remote(630, false, "2026-01-01T10:01:00Z", None),
            false,
        );
        assert!(steps.is_empty(), "30 seconds is not a move");
        assert_eq!(seen.position, Some(600));
        let (steps, _) = decide(
            &seen,
            &remote(660, false, "2026-01-01T10:02:00Z", None),
            false,
        );
        assert_eq!(steps.len(), 1);
        let (steps, _) = decide(
            &Seen::default(),
            &remote(0, false, "2026-01-01T10:00:00Z", None),
            false,
        );
        assert!(steps.is_empty(), "nothing heard yet");
    }

    #[test]
    fn a_finish_is_dated_by_the_server_and_recorded_once() {
        let r = remote(
            35_990,
            true,
            "2026-01-02T10:00:00Z",
            Some("2026-01-02T09:59:00Z"),
        );
        let (steps, seen) = decide(&Seen::default(), &r, false);
        assert_eq!(
            steps,
            vec![Step::Finish {
                seconds: 36_000,
                at: at("2026-01-02T09:59:00Z")
            }]
        );
        let (again, _) = decide(&seen, &r, true);
        assert!(again.is_empty(), "the same finish is not recorded twice");
    }

    /// Review F-3: a tap on play after a finish changes nothing; about ten minutes of real
    /// listening start "Listen again", dated after the finish and before the position.
    #[test]
    fn listen_again_starts_only_after_real_listening() {
        let finished = Seen {
            position: Some(36_000),
            finished_at: Some(at("2026-01-02T09:59:00Z")),
            again: false,
        };
        let tap = remote(
            40,
            false,
            "2026-01-03T10:00:00Z",
            Some("2026-01-02T09:59:00Z"),
        );
        let (steps, seen) = decide(&finished, &tap, true);
        assert_eq!(steps.len(), 0);
        assert_eq!(seen, finished);
        let real = remote(
            900,
            false,
            "2026-01-03T10:20:00Z",
            Some("2026-01-02T09:59:00Z"),
        );
        let (steps, seen) = decide(&finished, &real, true);
        assert_eq!(
            steps,
            vec![
                Step::ListenAgain {
                    at: at("2026-01-03T10:05:00Z")
                },
                Step::Position {
                    seconds: 900,
                    at: at("2026-01-03T10:20:00Z")
                },
            ]
        );
        assert!(seen.again);
        // the run goes on with plain positions, and its finish is recorded
        let (steps, seen) = decide(
            &seen,
            &remote(4000, false, "2026-01-04T10:00:00Z", None),
            false,
        );
        assert_eq!(
            steps,
            vec![Step::Position {
                seconds: 4000,
                at: at("2026-01-04T10:00:00Z")
            }]
        );
        let done = remote(
            36_000,
            true,
            "2026-01-05T10:00:00Z",
            Some("2026-01-05T10:00:00Z"),
        );
        let (steps, seen) = decide(&seen, &done, false);
        assert!(matches!(steps[..], [Step::Finish { .. }]));
        assert!(!seen.again);
        // an entry the person completed by hand: the same rule
        let (steps, _) = decide(
            &Seen::default(),
            &remote(120, false, "2026-01-03T10:00:00Z", None),
            true,
        );
        assert_eq!(steps.len(), 0);
    }
}
