//! The person's own TV Time data export (#41, DEC-944): the zip of CSV files TV Time sent on a
//! data request (or one CSV of it). No network call, no TV Time API. The file format is not
//! documented by TV Time; it is taken from public descriptions of real exports (cited in
//! DEC-944) and must be confirmed with a real file:
//!
//! - `tracking-prod-records-v2.csv` (exports since mid 2024; some spell it `traking-`): one row
//!   per event; `key` starting with `watch-episode-` or `rewatch-episode-` is a watched
//!   episode, `user-series-` with `is_followed` = `true` a followed show. `s_id` is the TVDB id
//!   of the show; `season_number`/`s_no`, `episode_number`/`ep_no`, `series_name`,
//!   `created_at` (`YYYY-MM-DD HH:MM:SS`, taken as UTC), `uuid`.
//! - `seen_episode.csv` (older exports): `tv_show_name`, `episode_season_number`,
//!   `episode_number`, `episode_id`, `updated_at`; no show id, so its rows are unmatched.
//! - `tracking-prod-records.csv`: movies, `movie_name`, `type` (`watch`, `rewatch`; anything
//!   else is the watchlist), `updated_at`, `release_date`; no id, so its rows are unmatched.
//!
//! Files are told apart by their header row, not their name. One row per show (source id
//! `show:<TVDB id>`, else `show-name:<name>`) and per movie (`movie:<name>:<year>`).

use std::collections::BTreeMap;
use std::io::Read;

use crate::row::{HistoryEntry, ImportRow, RowError};
use crate::{Mapping, Parsed, lost_list};

pub const FORMAT: &str = "tvtime-export";

/// Largest CSV read out of the zip (a decompressed file).
const MAX_FILE: u64 = 256 << 20;

/// What the preview says maps to what.
#[must_use]
pub fn mapping() -> Vec<Mapping> {
    [
        ("s_id (TVDB)", "external_ids"),
        ("series_name, tv_show_name, movie_name", "title"),
        (
            "watch-episode, rewatch-episode: season, episode, created_at",
            "history",
        ),
        ("user-series is_followed, watchlist", "status"),
    ]
    .into_iter()
    .map(|(f, t)| Mapping::new(f, t))
    .collect()
}

#[derive(Default)]
struct Show {
    title: String,
    tvdb: Option<String>,
    history: Vec<HistoryEntry>,
    followed: bool,
}

#[derive(Default)]
struct Movie {
    title: String,
    year: Option<i32>,
    history: Vec<HistoryEntry>,
}

#[derive(Default)]
struct Acc {
    shows: BTreeMap<String, Show>,
    movies: BTreeMap<String, Movie>,
    errors: Vec<RowError>,
    lost: BTreeMap<&'static str, u64>,
}

/// Parse a zip of the export or one of its CSV files.
#[must_use]
pub fn parse(bytes: &[u8]) -> Parsed {
    let mut acc = Acc::default();
    if bytes.starts_with(b"PK\x03\x04") {
        match zip_entries(bytes) {
            Ok(files) => {
                let mut read = 0;
                for (name, data) in files {
                    if !name.to_ascii_lowercase().ends_with(".csv") {
                        continue;
                    }
                    if file(&data, &mut acc) {
                        read += 1;
                    } else {
                        *acc.lost.entry("tvtime_file_skipped").or_insert(0) += 1;
                    }
                }
                if read == 0 {
                    return Parsed::error(
                        "no watched episodes or movies in this zip: is it the TV Time data export?"
                            .into(),
                    );
                }
            }
            Err(e) => return Parsed::error(format!("not a readable zip file: {e}")),
        }
    } else if !file(bytes, &mut acc) {
        return Parsed::error(
            "not a TV Time file: expected tracking-prod-records-v2.csv, seen_episode.csv or \
             tracking-prod-records.csv (or the zip)"
                .into(),
        );
    }
    acc.into_parsed()
}

impl Acc {
    fn into_parsed(self) -> Parsed {
        let mut rows: Vec<Result<ImportRow, RowError>> = self.errors.into_iter().map(Err).collect();
        for (key, s) in self.shows {
            if s.history.is_empty() && !s.followed {
                continue;
            }
            let status = if s.history.is_empty() {
                "planned"
            } else {
                "in_progress"
            };
            rows.push(Ok(ImportRow {
                source_id: key,
                kind: "show".into(),
                title: s.title,
                year: None,
                external_ids: s
                    .tvdb
                    .map(|t| ("tvdb".to_string(), t))
                    .into_iter()
                    .collect(),
                status: Some(status.into()),
                rating: None,
                notes: None,
                history: s.history,
                lists: Vec::new(),
                cover_url: None,
                edition: None,
                earlier_passes: 0,
            }));
        }
        for (key, m) in self.movies {
            let status = if m.history.is_empty() {
                "planned"
            } else {
                "completed"
            };
            rows.push(Ok(ImportRow {
                source_id: key,
                kind: "movie".into(),
                title: m.title,
                year: m.year,
                external_ids: BTreeMap::new(),
                status: Some(status.into()),
                rating: None,
                notes: None,
                history: m.history,
                lists: Vec::new(),
                cover_url: None,
                edition: None,
                earlier_passes: 0,
            }));
        }
        Parsed {
            archive: None,
            rows,
            lost: lost_list(self.lost),
        }
    }
}

/// `2020-07-23 06:19:45` (UTC) as RFC 3339; `None` for an empty or other value.
fn date(s: &str) -> Option<String> {
    let s = s.trim();
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.fZ"))
        .ok()
        .map(|d| {
            d.and_utc()
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        })
}

/// Which file a header row is, if any.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    TrackingV2,
    SeenEpisode,
    Movies,
}

fn shape(cols: &BTreeMap<String, usize>) -> Option<Shape> {
    if cols.contains_key("key") && cols.contains_key("s_id") {
        Some(Shape::TrackingV2)
    } else if cols.contains_key("tv_show_name") && cols.contains_key("episode_season_number") {
        Some(Shape::SeenEpisode)
    } else if cols.contains_key("movie_name") {
        Some(Shape::Movies)
    } else {
        None
    }
}

/// Read one CSV into `acc`; `false` when it is none of the known files.
fn file(data: &[u8], acc: &mut Acc) -> bool {
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    let mut r = csv::ReaderBuilder::new().flexible(true).from_reader(data);
    let Ok(headers) = r.headers().cloned() else {
        return false;
    };
    let cols: BTreeMap<String, usize> = headers
        .iter()
        .enumerate()
        .map(|(i, h)| (h.trim().to_ascii_lowercase(), i))
        .collect();
    let Some(shape) = shape(&cols) else {
        return false;
    };
    for (i, rec) in r.records().enumerate() {
        let line = i as u64 + 2;
        let rec = match rec {
            Ok(rec) => rec,
            Err(e) => {
                acc.errors.push(RowError {
                    line,
                    source_id: None,
                    message: format!("unreadable CSV row: {e}"),
                });
                continue;
            }
        };
        let get = |names: &[&str]| {
            names
                .iter()
                .find_map(|n| cols.get(*n).and_then(|i| rec.get(*i)))
                .map(str::trim)
                .filter(|v| !v.is_empty())
        };
        match shape {
            Shape::TrackingV2 => tracking(&get, acc),
            Shape::SeenEpisode => seen(&get, acc),
            Shape::Movies => movie(&get, acc),
        }
    }
    true
}

type Get<'a> = dyn Fn(&[&str]) -> Option<&'a str> + 'a;

fn episode_entry(
    season: &str,
    episode: &str,
    at: Option<String>,
    id: String,
) -> Option<HistoryEntry> {
    let season: u32 = season.parse().ok()?;
    let episode: u32 = episode.parse().ok()?;
    Some(HistoryEntry {
        date: at?,
        progress: Some(
            serde_json::json!({"type": "episode", "season": season, "episode": episode}),
        ),
        event_id: Some(id),
    })
}

fn show_key(tvdb: Option<&str>, name: &str) -> String {
    match tvdb {
        Some(t) => format!("show:{t}"),
        None => format!("show-name:{}", name.to_lowercase()),
    }
}

fn tracking(get: &Get<'_>, acc: &mut Acc) {
    let key = get(&["key"]).unwrap_or_default();
    let tvdb = get(&["s_id"]).filter(|s| s.chars().all(|c| c.is_ascii_digit()));
    let name = get(&["series_name"]).unwrap_or_default();
    let watched = key.starts_with("watch-episode-") || key.starts_with("rewatch-episode-");
    let followed = key.starts_with("user-series-") && get(&["is_followed"]) == Some("true");
    if !watched && !followed {
        *acc.lost.entry("tvtime_other_rows").or_insert(0) += 1;
        return;
    }
    if tvdb.is_none() && name.is_empty() {
        *acc.lost.entry("tvtime_other_rows").or_insert(0) += 1;
        return;
    }
    let show = acc.shows.entry(show_key(tvdb, name)).or_default();
    if show.title.is_empty() {
        show.title = if name.is_empty() {
            format!("TVDB {}", tvdb.unwrap_or_default())
        } else {
            name.to_string()
        };
    }
    show.tvdb = tvdb.map(String::from);
    if followed {
        show.followed = true;
        return;
    }
    let id = get(&["uuid"]).map_or_else(|| key.to_string(), String::from);
    match episode_entry(
        get(&["season_number", "s_no"]).unwrap_or_default(),
        get(&["episode_number", "ep_no"]).unwrap_or_default(),
        get(&["created_at"]).and_then(date),
        id,
    ) {
        Some(e) => show.history.push(e),
        None => *acc.lost.entry("tvtime_view_without_episode").or_insert(0) += 1,
    }
}

fn seen(get: &Get<'_>, acc: &mut Acc) {
    let Some(name) = get(&["tv_show_name"]) else {
        *acc.lost.entry("tvtime_other_rows").or_insert(0) += 1;
        return;
    };
    let show = acc.shows.entry(show_key(None, name)).or_default();
    if show.title.is_empty() {
        show.title = name.to_string();
    }
    let season = get(&["episode_season_number"]).unwrap_or_default();
    let episode = get(&["episode_number"]).unwrap_or_default();
    let id = format!(
        "seen:{}:{season}:{episode}:{}",
        get(&["episode_id"]).unwrap_or_default(),
        get(&["updated_at"]).unwrap_or_default()
    );
    match episode_entry(season, episode, get(&["updated_at"]).and_then(date), id) {
        Some(e) => show.history.push(e),
        None => *acc.lost.entry("tvtime_view_without_episode").or_insert(0) += 1,
    }
}

fn movie(get: &Get<'_>, acc: &mut Acc) {
    let Some(name) = get(&["movie_name"]) else {
        *acc.lost.entry("tvtime_other_rows").or_insert(0) += 1;
        return;
    };
    let year = get(&["release_date"])
        .and_then(|d| d.get(..4))
        .and_then(|y| y.parse::<i32>().ok())
        .filter(|y| *y > 1800);
    let key = format!(
        "movie:{}:{}",
        name.to_lowercase(),
        year.map(|y| y.to_string()).unwrap_or_default()
    );
    let m = acc.movies.entry(key).or_default();
    if m.title.is_empty() {
        m.title = name.to_string();
        m.year = year;
    }
    let kind = get(&["type"]).unwrap_or_default();
    if matches!(kind, "watch" | "rewatch") {
        let at = get(&["updated_at"]);
        if let Some(d) = at.and_then(date) {
            m.history.push(HistoryEntry {
                date: d,
                progress: None,
                event_id: Some(format!("{kind}:{}", at.unwrap_or_default())),
            });
        }
    }
}

/// The files of a zip (stored or deflated), by its central directory.
fn zip_entries(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let u16_at = |i: usize| -> Result<usize, String> {
        bytes
            .get(i..i + 2)
            .map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])))
            .ok_or_else(|| "truncated".to_string())
    };
    let u32_at = |i: usize| -> Result<usize, String> {
        bytes
            .get(i..i + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or_else(|| "truncated".to_string())
    };
    // the end of central directory record: within the last 64 KiB plus its own 22 bytes
    let from = bytes.len().saturating_sub(22 + 65_535);
    let eocd = (from..bytes.len().saturating_sub(21))
        .rev()
        .find(|&i| bytes[i..].starts_with(b"PK\x05\x06"))
        .ok_or("no central directory")?;
    let count = u16_at(eocd + 10)?;
    let mut at = u32_at(eocd + 16)?;
    let mut out = Vec::new();
    for _ in 0..count {
        if !bytes
            .get(at..)
            .is_some_and(|b| b.starts_with(b"PK\x01\x02"))
        {
            return Err("broken central directory".into());
        }
        let method = u16_at(at + 10)?;
        let size = u32_at(at + 20)?;
        let name_len = u16_at(at + 28)?;
        let extra_len = u16_at(at + 30)?;
        let comment_len = u16_at(at + 32)?;
        let local = u32_at(at + 42)?;
        let name = String::from_utf8_lossy(
            bytes
                .get(at + 46..at + 46 + name_len)
                .ok_or("truncated name")?,
        )
        .into_owned();
        at += 46 + name_len + extra_len + comment_len;
        if !bytes
            .get(local..)
            .is_some_and(|b| b.starts_with(b"PK\x03\x04"))
        {
            return Err("broken local header".into());
        }
        let start = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
        let raw = bytes.get(start..start + size).ok_or("truncated file")?;
        let data = match method {
            0 => raw.to_vec(),
            8 => {
                let mut d = Vec::new();
                flate2::read::DeflateDecoder::new(raw)
                    .take(MAX_FILE)
                    .read_to_end(&mut d)
                    .map_err(|e| e.to_string())?;
                d
            }
            _ => continue,
        };
        out.push((name, data));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_taken_as_utc() {
        assert_eq!(
            date("2020-07-23 06:19:45").as_deref(),
            Some("2020-07-23T06:19:45Z")
        );
        assert_eq!(date("23/07/2020 06:19"), None);
        assert_eq!(date(""), None);
    }

    #[test]
    fn unknown_files_are_refused() {
        let p = parse(b"a,b\n1,2\n");
        assert_eq!(p.rows.len(), 1);
        assert!(p.rows[0].is_err());
        let p = parse(b"PK\x03\x04garbage");
        assert!(p.rows[0].as_ref().unwrap_err().message.contains("zip"));
    }
}
