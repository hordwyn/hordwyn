//! Our own format (Q10), also produced by the export: JSON Lines (a header line, then one
//! [`ImportRow`] per line) or CSV with the same fields. Both are parsed as streams, row by row.

use std::io::{BufRead, Read};

use crate::archive::{Archive, EntryExtras, Record};
use crate::row::{GENERIC_FORMAT, GENERIC_VERSION, Header, HistoryEntry, ImportRow, RowError};

pub type Parsed = Result<ImportRow, RowError>;

/// Rows of a JSON Lines file. The first non-empty line must be the header. The record lines
/// and row extras of a version 2 file are left out (see [`jsonl_archive`]).
pub fn jsonl<R: BufRead + 'static>(input: R) -> Box<dyn Iterator<Item = Parsed>> {
    Box::new(lines(input).filter_map(|l| match l {
        Line::Row(r, _) => Some(r),
        Line::Archive | Line::Record(_) | Line::Unknown => None,
    }))
}

/// A JSON Lines file of any version this build reads: its rows, what a version 2 file holds
/// besides them (`None` for version 1), and how many record lines of a type this version
/// does not know were left out.
#[must_use]
pub fn jsonl_archive<R: BufRead + 'static>(input: R) -> (Vec<Parsed>, Option<Archive>, u64) {
    let mut rows = Vec::new();
    let mut archive: Option<Archive> = None;
    let mut unknown = 0;
    for l in lines(input) {
        match l {
            Line::Row(r, extras) => {
                if let (Ok(row), Some(e)) = (&r, extras) {
                    archive
                        .get_or_insert_with(Archive::default)
                        .entries
                        .insert(row.source_id.clone(), e);
                }
                rows.push(r);
            }
            Line::Archive => {
                archive.get_or_insert_with(Archive::default);
            }
            Line::Record(rec) => {
                let a = archive.get_or_insert_with(Archive::default);
                match rec {
                    Record::Person(p) => a.people.push(p),
                    Record::Goal(g) => a.goals.push(g),
                    Record::List(l) => a.lists.push(l),
                    Record::Session(s) => a.sessions.push(s),
                    Record::ScoreSheet(x) => a.sheets.push(x),
                }
            }
            Line::Unknown => unknown += 1,
        }
    }
    (rows, archive, unknown)
}

/// One line of a JSON Lines file.
enum Line {
    /// An entry row, with the extras of a version 2 row.
    Row(Parsed, Option<EntryExtras>),
    /// The header of a version 2 file (it has an archive, even an empty one).
    Archive,
    Record(Record),
    /// A version 2 record line of a type this version does not know (left out).
    Unknown,
}

fn header(n: u64, line: &str, version: &mut Option<u32>, refused: &mut bool) -> Option<Line> {
    match serde_json::from_str::<Header>(line) {
        Ok(h) if h.format == GENERIC_FORMAT && (1..=GENERIC_VERSION).contains(&h.version) => {
            *version = Some(h.version);
            (h.version >= 2).then_some(Line::Archive)
        }
        // the version rule (X-3): a file of a newer version is refused as a whole
        Ok(h) if h.format == GENERIC_FORMAT && h.version > GENERIC_VERSION => {
            *refused = true;
            Some(Line::Row(
                Err(err(
                    n,
                    None,
                    format!(
                        "this file was written by a newer version (format version {}); \
                         upgrade first",
                        h.version
                    ),
                )),
                None,
            ))
        }
        Ok(h) => {
            *version = Some(1);
            Some(Line::Row(
                Err(err(
                    n,
                    None,
                    format!("unsupported format {} version {}", h.format, h.version),
                )),
                None,
            ))
        }
        Err(e) => {
            *version = Some(1);
            Some(Line::Row(
                Err(err(n, None, format!("missing header: {e}"))),
                None,
            ))
        }
    }
}

fn version_1(n: u64, line: &str) -> Line {
    Line::Row(
        serde_json::from_str::<ImportRow>(line).map_err(|e| {
            let id = serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .and_then(|v| v["source_id"].as_str().map(String::from));
            err(n, id, e.to_string())
        }),
        None,
    )
}

/// A line of a version 2 file: unknown keys and record types are left out.
fn version_2(n: u64, line: &str) -> Line {
    let value = match serde_json::from_str::<serde_json::Value>(line) {
        Ok(v) => v,
        Err(e) => return Line::Row(Err(err(n, None, e.to_string())), None),
    };
    if let Some(kind) = value.get("record") {
        if !matches!(
            kind.as_str(),
            Some("person" | "goal" | "list" | "session" | "score_sheet")
        ) {
            return Line::Unknown;
        }
        return match serde_json::from_value::<Record>(value) {
            Ok(r) => Line::Record(r),
            Err(e) => Line::Row(Err(err(n, None, format!("record: {e}"))), None),
        };
    }
    let id = value["source_id"].as_str().map(String::from);
    let (row, extras) = crate::archive::split_row(value);
    match serde_json::from_value::<ImportRow>(row) {
        Ok(r) => Line::Row(Ok(r), (!extras.is_empty()).then_some(extras)),
        Err(e) => Line::Row(Err(err(n, id, e.to_string())), None),
    }
}

fn lines<R: BufRead + 'static>(input: R) -> impl Iterator<Item = Line> {
    // `None` until the header is read; then the version
    let mut version: Option<u32> = None;
    let mut refused = false;
    input.lines().enumerate().filter_map(move |(i, line)| {
        let n = i as u64 + 1;
        if refused {
            return None;
        }
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                return Some(Line::Row(
                    Err(err(n, None, format!("read error: {e}"))),
                    None,
                ));
            }
        };
        if line.trim().is_empty() {
            return None;
        }
        match version {
            None => header(n, &line, &mut version, &mut refused),
            Some(1) => Some(version_1(n, &line)),
            Some(_) => Some(version_2(n, &line)),
        }
    })
}

fn err(line: u64, source_id: Option<String>, message: String) -> RowError {
    RowError {
        line,
        source_id,
        message,
    }
}

/// CSV columns of the generic format (header row required).
pub const CSV_COLUMNS: [&str; 12] = [
    "source_id",
    "kind",
    "title",
    "year",
    "status",
    "rating",
    "notes",
    "external_ids",
    "finished_dates",
    // added later; files without it still read (the column is optional)
    "lists",
    // v1-manual, optional as well
    "cover_url",
    // 1.1.0 (issue #14), optional: earlier times that were never logged, 0 to 999
    "earlier_passes",
];

/// Rows of a CSV file: `external_ids` as `ns:value;ns:value`, `finished_dates` and `lists`
/// as `a;b`.
pub fn csv<R: Read + 'static>(input: R) -> Box<dyn Iterator<Item = Parsed>> {
    let reader = ::csv::ReaderBuilder::new()
        .flexible(false)
        .from_reader(input);
    Box::new(reader.into_records().enumerate().map(|(i, rec)| {
        // header is line 1
        let n = i as u64 + 2;
        let rec = rec.map_err(|e| err(n, None, e.to_string()))?;
        let get = |c: &str| -> Option<String> {
            let idx = CSV_COLUMNS.iter().position(|x| *x == c)?;
            rec.get(idx)
                .map(|v| crate::cell::unguard(v.trim()))
                .filter(|v| !v.is_empty())
                .map(String::from)
        };
        let source_id =
            get("source_id").ok_or_else(|| err(n, None, "source_id is empty".into()))?;
        let parse_num = |c: &str| -> Result<Option<i64>, RowError> {
            get(c)
                .map(|v| {
                    v.parse::<i64>().map_err(|_| {
                        err(
                            n,
                            Some(source_id.clone()),
                            format!("{c} `{v}` is not a number"),
                        )
                    })
                })
                .transpose()
        };
        let year = parse_num("year")?.and_then(|y| i32::try_from(y).ok());
        let earlier_passes = parse_num("earlier_passes")?
            .map(|v| {
                u32::try_from(v).ok().filter(|v| *v <= 999).ok_or_else(|| {
                    err(
                        n,
                        Some(source_id.clone()),
                        format!("earlier_passes {v} is not 0..999"),
                    )
                })
            })
            .transpose()?
            .unwrap_or(0);
        let rating = parse_num("rating")?
            .map(|r| {
                u8::try_from(r).ok().filter(|r| *r <= 100).ok_or_else(|| {
                    err(
                        n,
                        Some(source_id.clone()),
                        format!("rating {r} is not 0..100"),
                    )
                })
            })
            .transpose()?;
        let external_ids = get("external_ids")
            .map(|v| {
                v.split(';')
                    .filter_map(|p| p.split_once(':'))
                    .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let history = get("finished_dates")
            .map(|v| {
                v.split(';')
                    .map(str::trim)
                    .filter(|d| !d.is_empty())
                    .map(|d| HistoryEntry {
                        date: d.to_string(),
                        progress: None,
                        event_id: None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(ImportRow {
            kind: get("kind")
                .ok_or_else(|| err(n, Some(source_id.clone()), "kind is empty".into()))?,
            title: get("title")
                .ok_or_else(|| err(n, Some(source_id.clone()), "title is empty".into()))?,
            source_id,
            year,
            external_ids,
            status: get("status"),
            rating,
            notes: get("notes"),
            history,
            lists: get("lists")
                .map(|v| {
                    v.split(';')
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default(),
            cover_url: get("cover_url"),
            edition: None,
            earlier_passes,
        })
    }))
}

/// Rows as CSV with the columns of [`CSV_COLUMNS`] (the CSV export). CSV keeps the dates of
/// finished views only (`finished_dates`); episodes and positions need JSON Lines. A `;`
/// inside a list name becomes `,` (the separator of the column).
#[must_use]
pub fn csv_text(rows: &[ImportRow]) -> String {
    let mut w = ::csv::Writer::from_writer(Vec::new());
    let _ = w.write_record(CSV_COLUMNS);
    for r in rows {
        let finished: Vec<&str> = r
            .history
            .iter()
            .filter(|h| h.progress.as_ref().is_none_or(|p| p["type"] == "finished"))
            .map(|h| h.date.as_str())
            .collect();
        let ids: Vec<String> = r
            .external_ids
            .iter()
            .map(|(k, v)| format!("{k}:{v}"))
            .collect();
        let lists: Vec<String> = r.lists.iter().map(|l| l.replace(';', ",")).collect();
        // free-text cells are spreadsheet-safe (UX3-5); numbers and dates are our own
        let text = |v: &str| crate::cell::guard(v).into_owned();
        let _ = w.write_record([
            text(&r.source_id),
            text(&r.kind),
            text(&r.title),
            r.year.map(|y| y.to_string()).unwrap_or_default(),
            text(r.status.as_deref().unwrap_or_default()),
            r.rating.map(|v| v.to_string()).unwrap_or_default(),
            text(r.notes.as_deref().unwrap_or_default()),
            text(&ids.join(";")),
            finished.join(";"),
            text(&lists.join(";")),
            text(r.cover_url.as_deref().unwrap_or_default()),
            if r.earlier_passes > 0 {
                r.earlier_passes.to_string()
            } else {
                String::new()
            },
        ]);
    }
    w.into_inner()
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_default()
}

/// The header line of an export.
#[must_use]
pub fn header_line() -> String {
    serde_json::to_string(&Header {
        format: GENERIC_FORMAT.into(),
        version: GENERIC_VERSION,
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(it: Box<dyn Iterator<Item = Parsed>>) -> Vec<Parsed> {
        it.collect()
    }

    #[test]
    fn parses_json_lines_and_reports_bad_rows() {
        // a version 1 file reads as before 1.2.0: an unknown key is a row error
        let text = format!(
            "{}\n{}\n\n{}\n{}\n",
            r#"{"format":"library-export","version":1}"#,
            r#"{"source_id":"1","kind":"movie","title":"Heat","year":1995,"external_ids":{"tmdb":"949"},"status":"completed","rating":90,"history":[{"date":"2024-05-01"}]}"#,
            r#"{"source_id":"2","kind":"movie"}"#,
            r#"{"source_id":"3","kind":"book","title":"Dune","bogus":1}"#,
        );
        let out = rows(jsonl(std::io::Cursor::new(text)));
        assert_eq!(out.len(), 3);
        let first = out[0].as_ref().unwrap();
        assert_eq!(first.title, "Heat");
        assert_eq!(first.external_ids["tmdb"], "949");
        let e = out[1].as_ref().unwrap_err();
        assert_eq!(
            (e.line, e.source_id.as_deref()),
            (4, Some("2")),
            "blank line 3 counts"
        );
        assert!(out[2].as_ref().unwrap_err().message.contains("bogus"));
    }

    /// #40, X-3: a version 2 file has record lines and row extras; unknown keys and record
    /// types are left out (a newer build may add some), and its rows read as before.
    #[test]
    fn a_version_2_file_has_records_and_ignores_what_it_does_not_know() {
        let text = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n",
            header_line(),
            r#"{"record":"person","name":"Anna","notes":"neighbour","colour":"red"}"#,
            r#"{"record":"goal","year":2026,"metric":"plays","target":50}"#,
            r#"{"source_id":"e1","kind":"boardgame","title":"Azul","tags":["family"],"review":{"body":"Fine","visibility":"private"},"later":true}"#,
            r#"{"record":"session","id":"s1","entry":"e1","started_at":"2026-01-02T19:00:00Z","players":[{"self":true,"score":40,"winner":true},{"name":"Anna","score":31}],"sheet":{"rows":[]},"weather":"rain"}"#,
            r#"{"record":"badge","name":"x"}"#,
        );
        assert!(header_line().contains("\"version\":2"));
        let (rows, archive, unknown) = jsonl_archive(std::io::Cursor::new(text));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].as_ref().unwrap().title, "Azul");
        let a = archive.expect("a version 2 file has an archive");
        assert_eq!(a.people[0].notes.as_deref(), Some("neighbour"));
        assert_eq!(a.goals[0].target, 50);
        assert_eq!(a.entries["e1"].tags, vec!["family".to_string()]);
        assert_eq!(a.sessions[0].players[1].score, Some(31.0));
        assert!(a.sessions[0].players[0].me);
        assert_eq!(
            unknown, 1,
            "the unknown record type is counted, not an error"
        );
    }

    /// X-3: a file of a newer version is refused as a whole, with one error that says so.
    #[test]
    fn a_newer_version_is_refused_as_a_whole() {
        let text = "{\"format\":\"library-export\",\"version\":3}\n\
                    {\"source_id\":\"1\",\"kind\":\"movie\",\"title\":\"Heat\"}\n";
        let (rows, archive, _) = jsonl_archive(std::io::Cursor::new(text.to_string()));
        assert_eq!(rows.len(), 1);
        assert!(archive.is_none());
        let e = rows[0].as_ref().unwrap_err();
        assert!(e.message.contains("newer version"), "{}", e.message);
        assert!(e.message.contains("upgrade first"), "{}", e.message);
    }

    /// A version 1 file has no archive and no extras: `tags` there is still a row error.
    #[test]
    fn a_version_1_file_has_no_archive() {
        let text = "{\"format\":\"library-export\",\"version\":1}\n\
                    {\"source_id\":\"1\",\"kind\":\"movie\",\"title\":\"Heat\"}\n\
                    {\"source_id\":\"2\",\"kind\":\"movie\",\"title\":\"Ronin\",\"tags\":[\"x\"]}\n";
        let (rows, archive, _) = jsonl_archive(std::io::Cursor::new(text.to_string()));
        assert!(archive.is_none());
        assert!(rows[0].is_ok());
        assert!(rows[1].as_ref().unwrap_err().message.contains("tags"));
    }

    #[test]
    fn requires_the_header() {
        let out = rows(jsonl(std::io::Cursor::new(
            r#"{"source_id":"1","kind":"movie","title":"Heat"}"#.to_string(),
        )));
        assert!(
            out[0]
                .as_ref()
                .unwrap_err()
                .message
                .contains("missing header")
        );
    }

    #[test]
    fn parses_csv() {
        let text = "source_id,kind,title,year,status,rating,notes,external_ids,finished_dates\n\
                    a1,movie,Heat,1995,completed,90,great,tmdb:949;imdb:tt0113277,2024-05-01;2025-01-02\n\
                    a2,movie,Ronin,abc,,,,,\n";
        let out = rows(csv(std::io::Cursor::new(text.to_string())));
        let r = out[0].as_ref().unwrap();
        assert_eq!(r.external_ids["imdb"], "tt0113277");
        assert_eq!(r.history.len(), 2);
        assert_eq!(r.rating, Some(90));
        let e = out[1].as_ref().unwrap_err();
        assert_eq!(e.line, 3);
        assert!(e.message.contains("year"));
    }

    #[test]
    fn csv_export_reads_back() {
        let row = ImportRow {
            source_id: "s1".into(),
            kind: "movie".into(),
            title: "Heat, the film".into(),
            year: Some(1995),
            external_ids: [("tmdb".to_string(), "949".to_string())].into(),
            status: Some("completed".into()),
            rating: Some(90),
            notes: Some("line one\nline \"two\"".into()),
            history: vec![
                HistoryEntry {
                    date: "2024-05-01".into(),
                    progress: None,
                    event_id: None,
                },
                HistoryEntry {
                    date: "2024-06-01".into(),
                    progress: Some(
                        serde_json::json!({"type": "episode", "season": 1, "episode": 2}),
                    ),
                    event_id: None,
                },
            ],
            lists: vec!["Picks".into(), "A;B".into()],
            cover_url: Some("https://img.example/heat.jpg".into()),
            edition: None,
            earlier_passes: 0,
        };
        let text = csv_text(std::slice::from_ref(&row));
        assert!(text.starts_with(
            "source_id,kind,title,year,status,rating,notes,external_ids,finished_dates,lists,cover_url,earlier_passes\n"
        ));
        let back = rows(csv(std::io::Cursor::new(text)));
        let back = back[0].as_ref().unwrap();
        assert_eq!(back.title, row.title);
        assert_eq!(back.notes, row.notes);
        assert_eq!(back.external_ids, row.external_ids);
        assert_eq!(back.history.len(), 1, "episodes need JSON Lines");
        assert_eq!(back.lists, vec!["Picks".to_string(), "A,B".into()]);
        assert_eq!(back.cover_url, row.cover_url);
    }

    /// UX3-5: a free-text cell a spreadsheet would run as a formula gets a leading `'`, and
    /// our own reader takes it off again, so an export still reads back unchanged.
    #[test]
    fn formula_cells_are_neutralised_and_read_back() {
        let row = ImportRow {
            source_id: "@s1".into(),
            kind: "movie".into(),
            title: "=HYPERLINK(\"http://x.example\",\"Heat\")".into(),
            year: None,
            external_ids: std::collections::BTreeMap::new(),
            status: Some("+planned".into()),
            rating: None,
            notes: Some("-1 star".into()),
            history: Vec::new(),
            lists: vec!["@home".into(), "'=quoted".into()],
            cover_url: None,
            edition: None,
            earlier_passes: 0,
        };
        let text = csv_text(std::slice::from_ref(&row));
        let line = text.lines().nth(1).unwrap();
        for cell in [
            "'@s1",
            "'=HYPERLINK",
            "'+planned",
            "'-1 star",
            "'@home;'=quoted",
        ] {
            assert!(line.contains(cell), "{cell}: {line}");
        }
        let back = rows(csv(std::io::Cursor::new(text)));
        let back = back[0].as_ref().unwrap();
        assert_eq!(back.title, row.title);
        assert_eq!(back.notes, row.notes);
        assert_eq!(back.source_id, row.source_id);
        assert_eq!(back.lists, row.lists);
    }
}
