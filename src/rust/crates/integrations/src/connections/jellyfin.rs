//! Jellyfin (#42): the watched history of one person, read once through the REST API for
//! "Bring in your history". Our own client, written from the public API documentation only
//! (the OpenAPI document of api.jellyfin.org; DEC-169, the server is GPL-2.0): `GET /Users`
//! (the id of the person's user, an API key of the server sees every user), `GET /Items`
//! with `userId`, `recursive`, `includeItemTypes=Movie,Episode`, `filters=IsPlayed`,
//! `fields=ProviderIds` and paging, and the series of the episodes by `ids`. The key goes in
//! `Authorization: MediaBrowser Token="..."` (the older `X-Emby-Token` headers were removed
//! in Jellyfin 12).

use std::collections::{BTreeMap, BTreeSet};

use importers::ImportRow;
use importers::row::HistoryEntry;
use serde_json::Value;

use super::Problem;

/// Items per page.
pub const PAGE: usize = 200;
/// Most played items one history import reads.
pub const MAX_ITEMS: usize = 20_000;

/// The auth header of an API key.
#[must_use]
pub fn headers(key: &str) -> Vec<(String, String)> {
    vec![(
        "Authorization".into(),
        format!("MediaBrowser Token=\"{}\"", key.replace('"', "")),
    )]
}

/// The id of the user called `name` (case does not matter) in a `GET /Users` answer.
///
/// # Errors
/// [`Problem::NotServer`] for an answer that is no user list, [`Problem::UserUnknown`].
pub fn user_id(users: &Value, name: &str) -> Result<String, Problem> {
    let list = users.as_array().ok_or(Problem::NotServer)?;
    list.iter()
        .find(|u| {
            u["Name"]
                .as_str()
                .is_some_and(|n| n.trim().eq_ignore_ascii_case(name.trim()))
        })
        .and_then(|u| u["Id"].as_str())
        .map(String::from)
        .ok_or(Problem::UserUnknown)
}

fn query(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// One page of the user's played movies and episodes.
#[must_use]
pub fn played_path(user: &str, start: usize, limit: usize) -> String {
    format!(
        "/Items?userId={}&recursive=true&includeItemTypes=Movie,Episode&filters=IsPlayed\
         &fields=ProviderIds&enableUserData=true&startIndex={start}&limit={limit}",
        query(user)
    )
}

/// The series of `ids`, with their provider ids.
#[must_use]
pub fn series_path(user: &str, ids: &[String]) -> String {
    let ids: Vec<String> = ids.iter().map(|i| query(i)).collect();
    format!(
        "/Items?userId={}&ids={}&fields=ProviderIds",
        query(user),
        ids.join(",")
    )
}

/// The series the episodes belong to, sorted, once each.
#[must_use]
pub fn series_ids(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter(|i| i["Type"].as_str() == Some("Episode"))
        .filter_map(|i| i["SeriesId"].as_str().map(String::from))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Provider ids we match on (TMDB, `IMDb`, TVDB), in lower case.
fn provider_ids(v: &Value) -> BTreeMap<String, String> {
    v["ProviderIds"]
        .as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| {
                    let k = k.to_ascii_lowercase();
                    let v = v.as_str()?.trim();
                    (matches!(k.as_str(), "tmdb" | "imdb" | "tvdb") && !v.is_empty())
                        .then(|| (k, v.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn year(v: &Value) -> Option<i32> {
    v["ProductionYear"]
        .as_i64()
        .and_then(|y| i32::try_from(y).ok())
}

fn played_at(v: &Value) -> Option<String> {
    v["UserData"]["LastPlayedDate"]
        .as_str()
        .filter(|s| !s.is_empty())
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|d| {
            d.with_timezone(&chrono::Utc)
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        })
}

fn number(v: &Value) -> Option<u32> {
    v.as_u64().and_then(|n| u32::try_from(n).ok())
}

/// The import rows of a played history: one row per movie and one per series (its episodes
/// as history, a double episode as each episode of its range). Rows are matched by provider
/// id; one without is unmatched. A view without its date is left out (the import would date
/// it today); a movie without one is still Completed.
#[must_use]
pub fn rows(items: &[Value], series: &[Value]) -> Vec<ImportRow> {
    let series: BTreeMap<&str, &Value> = series
        .iter()
        .filter_map(|s| Some((s["Id"].as_str()?, s)))
        .collect();
    let mut out = Vec::new();
    let mut shows: BTreeMap<String, ImportRow> = BTreeMap::new();
    for item in items {
        let id = item["Id"].as_str().unwrap_or_default();
        match item["Type"].as_str() {
            Some("Movie") => {
                let Some(title) = item["Name"].as_str().filter(|t| !t.trim().is_empty()) else {
                    continue;
                };
                out.push(ImportRow {
                    source_id: format!("movie:{id}"),
                    kind: "movie".into(),
                    title: title.trim().into(),
                    year: year(item),
                    external_ids: provider_ids(item),
                    status: Some("completed".into()),
                    rating: None,
                    notes: None,
                    history: played_at(item)
                        .map(|date| HistoryEntry {
                            date,
                            progress: None,
                            event_id: Some(format!("played:{id}")),
                        })
                        .into_iter()
                        .collect(),
                    lists: Vec::new(),
                    cover_url: None,
                    edition: None,
                    earlier_passes: 0,
                });
            }
            Some("Episode") => {
                let (Some(sid), Some(season), Some(first)) = (
                    item["SeriesId"].as_str(),
                    number(&item["ParentIndexNumber"]),
                    number(&item["IndexNumber"]),
                ) else {
                    continue;
                };
                let s = series.get(sid).copied();
                let title = s
                    .and_then(|s| s["Name"].as_str())
                    .or_else(|| item["SeriesName"].as_str())
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if title.is_empty() {
                    continue;
                }
                let row = shows.entry(sid.to_string()).or_insert_with(|| ImportRow {
                    source_id: format!("show:{sid}"),
                    kind: "show".into(),
                    title,
                    year: s.and_then(year),
                    external_ids: s.map(provider_ids).unwrap_or_default(),
                    status: Some("in_progress".into()),
                    rating: None,
                    notes: None,
                    history: Vec::new(),
                    lists: Vec::new(),
                    cover_url: None,
                    edition: None,
                    earlier_passes: 0,
                });
                let Some(date) = played_at(item) else {
                    continue;
                };
                let last = number(&item["IndexNumberEnd"])
                    .filter(|e| *e >= first && *e - first < 10)
                    .unwrap_or(first);
                for episode in first..=last {
                    row.history.push(HistoryEntry {
                        date: date.clone(),
                        progress: Some(serde_json::json!({
                            "type": "episode", "season": season, "episode": episode
                        })),
                        event_id: Some(format!("ep:{id}:{episode}")),
                    });
                }
            }
            _ => {}
        }
    }
    out.extend(shows.into_values());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic `GET /Items` page shaped like the OpenAPI document's `BaseItemDto`.
    fn page() -> Value {
        serde_json::json!({"TotalRecordCount": 4, "StartIndex": 0, "Items": [
            {"Id": "m1", "Name": "Heat", "Type": "Movie", "ProductionYear": 1995,
             "ProviderIds": {"Tmdb": "949", "Imdb": "tt0113277", "Trakt": "1"},
             "UserData": {"Played": true, "PlayCount": 2, "LastPlayedDate": "2025-12-01T20:00:00.0000000Z"}},
            {"Id": "m2", "Name": "Home video", "Type": "Movie", "ProviderIds": {},
             "UserData": {"Played": true}},
            {"Id": "e1", "Name": "Pilot", "Type": "Episode", "SeriesId": "s1", "SeriesName": "Northern Lights Station",
             "ParentIndexNumber": 1, "IndexNumber": 1, "ProviderIds": {"Tvdb": "555"},
             "UserData": {"Played": true, "LastPlayedDate": "2025-11-01T20:00:00Z"}},
            {"Id": "e2", "Name": "Two parts", "Type": "Episode", "SeriesId": "s1",
             "ParentIndexNumber": 1, "IndexNumber": 2, "IndexNumberEnd": 3,
             "UserData": {"Played": true, "LastPlayedDate": "2025-11-02T20:00:00Z"}}
        ]})
    }

    #[test]
    fn users_are_found_by_name() {
        let users =
            serde_json::json!([{"Name": "Admin", "Id": "u0"}, {"Name": "Robin", "Id": "u1"}]);
        assert_eq!(user_id(&users, " robin ").unwrap(), "u1");
        assert_eq!(user_id(&users, "kim"), Err(Problem::UserUnknown));
        assert_eq!(
            user_id(&serde_json::json!({"x": 1}), "robin"),
            Err(Problem::NotServer)
        );
    }

    #[test]
    fn played_items_become_rows_with_the_series_ids() {
        let items = page()["Items"].as_array().unwrap().clone();
        assert_eq!(series_ids(&items), vec!["s1".to_string()]);
        let series = vec![
            serde_json::json!({"Id": "s1", "Name": "Northern Lights Station",
            "Type": "Series", "ProductionYear": 2021, "ProviderIds": {"Tmdb": "1001", "Tvdb": "2002"}}),
        ];
        let rows = rows(&items, &series);
        assert_eq!(rows.len(), 3);
        let heat = &rows[0];
        assert_eq!(
            heat.external_ids.get("tmdb").map(String::as_str),
            Some("949")
        );
        assert!(!heat.external_ids.contains_key("trakt"));
        assert_eq!(heat.history[0].date, "2025-12-01T20:00:00Z");
        assert!(rows[1].external_ids.is_empty(), "unmatched later");
        assert_eq!(rows[1].history.len(), 0);
        let show = &rows[2];
        assert_eq!(show.kind, "show");
        assert_eq!(show.year, Some(2021));
        assert_eq!(
            show.external_ids.get("tvdb").map(String::as_str),
            Some("2002")
        );
        let episodes: Vec<u64> = show
            .history
            .iter()
            .map(|h| h.progress.as_ref().unwrap()["episode"].as_u64().unwrap())
            .collect();
        assert_eq!(episodes, vec![1, 2, 3], "a double episode is both episodes");
    }

    #[test]
    fn paths_carry_the_user_and_paging() {
        let p = played_path("u 1", 200, 200);
        assert!(p.contains("userId=u%201") && p.contains("startIndex=200"));
        assert!(p.contains("filters=IsPlayed"));
        assert_eq!(
            series_path("u1", &["a".into(), "b".into()]),
            "/Items?userId=u1&ids=a,b&fields=ProviderIds"
        );
        assert_eq!(headers("k\"ey")[0].1, "MediaBrowser Token=\"key\"");
    }
}
