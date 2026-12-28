//! The history of a connected server (package F, DEC-942): "Bring in your history" reads the
//! person's own Audiobookshelf or Jellyfin server (crate `integrations`) and hands the runner
//! one [`ImportRow`] per line, so the import has its preview, its unmatched list and its real
//! run like an uploaded file. Audiobooks are never made as stubs: an audiobook has no data
//! source, and an item made from a member's server must not claim an ISBN or ASIN for
//! everybody (review F-4). A row without a match waits on the import's unmatched list.

use crate::row::{ImportRow, RowError};
use crate::{Mapping, Parsed};

/// The history of an Audiobookshelf connection.
pub const AUDIOBOOKSHELF_FORMAT: &str = "audiobookshelf-json";
/// The watched history of a Jellyfin connection.
pub const JELLYFIN_FORMAT: &str = "jellyfin-json";

/// One row per line, no header.
#[must_use]
pub fn parse(bytes: &[u8]) -> Parsed {
    let text = String::from_utf8_lossy(bytes);
    let rows = text
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            serde_json::from_str::<ImportRow>(l).map_err(|e| RowError {
                line: i as u64 + 1,
                source_id: None,
                message: e.to_string(),
            })
        })
        .collect();
    Parsed {
        archive: None,
        rows,
        lost: Vec::new(),
    }
}

/// What the preview says maps to what.
#[must_use]
pub fn mapping(format: &str) -> Vec<Mapping> {
    let lines: &[(&str, &str)] = if format == AUDIOBOOKSHELF_FORMAT {
        &[
            ("isbn, asin", "external_ids"),
            ("title, publishedYear", "title"),
            ("currentTime, lastUpdate, isFinished, finishedAt", "history"),
            ("isFinished", "status"),
        ]
    } else {
        &[
            ("ProviderIds (Tmdb, Imdb, Tvdb)", "external_ids"),
            ("Name, SeriesName, ProductionYear", "title"),
            ("UserData.LastPlayedDate, season and episode", "history"),
        ]
    };
    lines.iter().map(|(f, t)| Mapping::new(*f, *t)).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn rows_are_read_line_by_line() {
        let file = b"{\"source_id\":\"li_1\",\"kind\":\"audiobook\",\"title\":\"A\"}\n\nnot json\n";
        let p = super::parse(file);
        assert_eq!(p.rows.len(), 2);
        assert!(p.rows[0].is_ok());
        assert_eq!(p.rows[1].as_ref().unwrap_err().line, 3);
    }
}
