//! Editions of a book (issue #20, docs/design/book-editions.md): one manifestation of a
//! work (format, publisher, pages, cover), a shared record linked to the work item. A
//! library entry may name the edition its reader holds; without one the work's page total
//! counts, as before.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::DomainError;
use crate::catalog::ExternalId;
use crate::ids::{EditionId, ItemId};

/// Largest page total of an edition (the same bound as an item's page total).
pub const MAX_EDITION_PAGES: u32 = 100_000;

/// Where an edition's page total came from ([`Edition::pages_from`]).
pub mod pages_from {
    /// The last numbered page of the catalogue extent (`pagination`, "433 pages : map").
    pub const PAGINATION: &str = "pagination";
    /// The source's page count (`number_of_pages`, often every page, blank ones included).
    pub const NUMBER_OF_PAGES: &str = "number_of_pages";
    /// A person set or corrected it; a refresh keeps it.
    pub const USER: &str = "user";
}

/// The form of an edition. `audio` editions are not offered for a book (an audiobook is its
/// own kind, Q3 of the design); they are stored only to be recognised and left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditionFormat {
    Hardcover,
    Paperback,
    Ebook,
    Audio,
    Other,
    Unknown,
}

impl EditionFormat {
    pub const ALL: [Self; 6] = [
        Self::Hardcover,
        Self::Paperback,
        Self::Ebook,
        Self::Audio,
        Self::Other,
        Self::Unknown,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hardcover => "hardcover",
            Self::Paperback => "paperback",
            Self::Ebook => "ebook",
            Self::Audio => "audio",
            Self::Other => "other",
            Self::Unknown => "unknown",
        }
    }

    /// The format a stored or sent value names.
    ///
    /// # Errors
    /// Any other value.
    pub fn parse(s: &str) -> Result<Self, DomainError> {
        Self::ALL
            .into_iter()
            .find(|f| f.as_str() == s)
            .ok_or_else(|| DomainError::invalid("format", format!("unknown format `{s}`")))
    }

    /// Can it be read page by page (everything but audio)?
    #[must_use]
    pub const fn readable(self) -> bool {
        !matches!(self, Self::Audio)
    }
}

/// One edition of a book.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edition {
    pub id: EditionId,
    /// The work item it is an edition of.
    pub item_id: ItemId,
    /// `openlibrary` `OL...M`, `isbn` (ISBN-13 digits); none required (old and private
    /// printings have no ISBN).
    pub external_ids: Vec<ExternalId>,
    /// The edition's own title, when it has one (a translation, a reissue).
    pub title: Option<String>,
    pub subtitle: Option<String>,
    /// Free text ("Collector's Edition").
    pub edition_name: Option<String>,
    pub format: EditionFormat,
    /// The source's words for the format ("Taschenbuch"), as given.
    pub format_text: Option<String>,
    pub publishers: Vec<String>,
    /// The publication date as the source wrote it ("Nov 05, 2019").
    pub published: Option<String>,
    pub year: Option<i32>,
    /// The page total of this edition (numbered pages, see [`pages_from_pagination`]).
    pub pages: Option<u32>,
    /// Where `pages` came from ([`pages_from`]).
    pub pages_from: Option<String>,
    /// ISO 639 code of the edition's language (`eng`).
    pub language: Option<String>,
    pub cover_asset: Option<String>,
    pub cover_url: Option<String>,
    /// Which source supplied each field; `user` wins over a refresh (as on items).
    pub provenance: BTreeMap<String, String>,
}

impl Edition {
    /// The id this edition has at `namespace`, if any.
    #[must_use]
    pub fn external_id(&self, namespace: &str) -> Option<&str> {
        self.external_ids
            .iter()
            .find(|e| e.namespace == namespace)
            .map(|e| e.value.as_str())
    }

    /// Did a person set the page total?
    #[must_use]
    pub fn pages_by_user(&self) -> bool {
        self.pages_from.as_deref() == Some(pages_from::USER)
    }

    /// The first publisher, for a one-line summary.
    #[must_use]
    pub fn publisher(&self) -> Option<&str> {
        self.publishers.first().map(String::as_str)
    }
}

/// Words of a catalogue extent that name a sound or time carrier: such an extent ("13 audio
/// discs (16 hr.)", "1 sound disc") gives no pages.
const AUDIO_WORDS: [&str; 10] = [
    "audio", "sound", "disc", "disk", "cassette", "cd", "hr", "hour", "min", "mp3",
];

/// Does `rest` start with a word that says "pages" ("p", "p.", "pp", "page", "pages",
/// "pgs", and the German "S." / "Seiten")?
fn starts_with_pages_word(rest: &str) -> bool {
    let word: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
    matches!(
        word.as_str(),
        "p" | "pp" | "page" | "pages" | "pgs" | "s" | "seiten"
    )
}

/// The numbered pages of a catalogue extent (Open Library `pagination`, R-7 of the
/// research): the first number in arabic figures, outside square brackets, followed by a
/// word for pages, a comma, colon or semicolon, or nothing. So "433 pages : map" and
/// "433 p." give 433, "454, [1] p" 454 (the unnumbered page left out), "xii, 433 p." 433
/// (roman preliminaries skipped), "454" 454. An extent of a sound carrier ("13 audio discs
/// (16 hr.)") and one whose first number counts something else ("2 v.", "1 online
/// resource") give `None`, as does a total outside 1..=[`MAX_EDITION_PAGES`].
#[must_use]
pub fn pages_from_pagination(extent: &str) -> Option<u32> {
    let lower = extent.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words
        .iter()
        .any(|w| AUDIO_WORDS.contains(w) || w.starts_with("disc"))
    {
        return None;
    }
    let mut depth = 0u32;
    let mut chars = lower.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            d if d.is_ascii_digit() && depth == 0 => {
                let mut end = i + 1;
                while let Some((j, n)) = chars.peek().copied() {
                    if n.is_ascii_digit() {
                        end = j + 1;
                        chars.next();
                    } else {
                        break;
                    }
                }
                let rest = lower[end..].trim_start();
                let fits = rest.is_empty()
                    || rest.starts_with([',', ':', ';'])
                    || starts_with_pages_word(rest);
                if !fits {
                    return None;
                }
                return lower[i..end]
                    .parse::<u32>()
                    .ok()
                    .filter(|p| (1..=MAX_EDITION_PAGES).contains(p));
            }
            _ => {}
        }
    }
    None
}

/// The page total of an edition from what a source says: the numbered pages of
/// `pagination` when it has them, else `number_of_pages` (Q5 of the design), with where it
/// came from ([`pages_from`]). An audio edition has none (its `number_of_pages` counts discs).
#[must_use]
pub fn edition_pages(
    format: EditionFormat,
    pagination: Option<&str>,
    number_of_pages: Option<u32>,
) -> Option<(u32, &'static str)> {
    if !format.readable() {
        return None;
    }
    if let Some(p) = pagination.and_then(pages_from_pagination) {
        return Some((p, pages_from::PAGINATION));
    }
    number_of_pages
        .filter(|p| (1..=MAX_EDITION_PAGES).contains(p))
        .map(|p| (p, pages_from::NUMBER_OF_PAGES))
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

/// The query without hyphens and spaces (upper case), when what is left could be an ISBN.
#[must_use]
pub fn compact_isbn(query: &str) -> Option<String> {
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
#[cfg(test)]
mod tests {
    use super::*;

    /// The extents of the research (R-7) and the forms the design names (Q5).
    #[test]
    fn the_numbered_pages_of_a_catalogue_extent() {
        let cases = [
            ("433 pages : map, black and white illustrations", Some(433)),
            ("419 pages : map", Some(419)),
            ("454, [1] p", Some(454)),
            ("454", Some(454)),
            ("433 p.", Some(433)),
            ("433 p", Some(433)),
            ("433 pp.", Some(433)),
            ("xii, 433 p.", Some(433)),
            ("XVI, 320 p. ; 21 cm", Some(320)),
            ("[8], 433 p.", Some(433)),
            ("383 S.", Some(383)),
            ("383 Seiten", Some(383)),
            ("13 audio discs (16 hr.)", None),
            ("1 sound disc (75 min.)", None),
            ("10 CDs", None),
            ("2 v.", None),
            ("1 online resource (433 pages)", None),
            ("", None),
            ("unpaged", None),
            ("0 p.", None),
            ("200000 p.", None),
        ];
        for (extent, want) in cases {
            assert_eq!(pages_from_pagination(extent), want, "{extent:?}");
        }
    }

    /// The worked example (A0): the Collector's Edition has 433 numbered pages where
    /// `number_of_pages` says 448.
    #[test]
    fn pagination_wins_over_number_of_pages_and_audio_has_none() {
        let hard = EditionFormat::Hardcover;
        assert_eq!(
            edition_pages(
                hard,
                Some("433 pages : map, black and white illustrations"),
                Some(448)
            ),
            Some((433, pages_from::PAGINATION))
        );
        assert_eq!(
            edition_pages(hard, Some("13 audio discs"), Some(448)),
            Some((448, pages_from::NUMBER_OF_PAGES))
        );
        assert_eq!(
            edition_pages(hard, None, Some(448)),
            Some((448, pages_from::NUMBER_OF_PAGES))
        );
        assert_eq!(edition_pages(hard, None, Some(0)), None);
        assert_eq!(
            edition_pages(EditionFormat::Audio, Some("454"), Some(1)),
            None
        );
    }

    #[test]
    fn a_format_reads_back_from_its_name() {
        for f in EditionFormat::ALL {
            assert_eq!(EditionFormat::parse(f.as_str()), Ok(f));
            assert_eq!(serde_json::to_value(f).unwrap(), f.as_str());
        }
        assert!(EditionFormat::parse("vinyl").is_err());
        assert!(!EditionFormat::Audio.readable());
        assert!(EditionFormat::Ebook.readable());
    }
}
