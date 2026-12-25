//! Languages a person can read titles and names in (DEC-887, issue #10): the ISO 639-1 codes
//! the episode sources (TMDB, TVDB) both offer, with the ISO 639-2/T code TVDB uses.
//! A language may be chosen for titles and names before the app is translated into it.

/// The stored `content_language` of a person who chose "Same as the app language": a choice,
/// so the browser's language is not adopted over it (DEC-908, DEC-917).
pub const SAME_AS_APP: &str = "app";

/// `(ISO 639-1, ISO 639-2/T)` of every language offered for titles and names, by code.
pub const CONTENT_LANGUAGES: &[(&str, &str)] = &[
    ("ar", "ara"),
    ("bg", "bul"),
    ("bn", "ben"),
    ("ca", "cat"),
    ("cs", "ces"),
    ("da", "dan"),
    ("de", "deu"),
    ("el", "ell"),
    ("en", "eng"),
    ("es", "spa"),
    ("et", "est"),
    ("fa", "fas"),
    ("fi", "fin"),
    ("fr", "fra"),
    ("he", "heb"),
    ("hi", "hin"),
    ("hr", "hrv"),
    ("hu", "hun"),
    ("id", "ind"),
    ("it", "ita"),
    ("ja", "jpn"),
    ("ko", "kor"),
    ("lt", "lit"),
    ("lv", "lav"),
    ("ms", "msa"),
    ("nl", "nld"),
    ("no", "nor"),
    ("pl", "pol"),
    ("pt", "por"),
    ("ro", "ron"),
    ("ru", "rus"),
    ("sk", "slk"),
    ("sl", "slv"),
    ("sr", "srp"),
    ("sv", "swe"),
    ("ta", "tam"),
    ("th", "tha"),
    ("tr", "tur"),
    ("uk", "ukr"),
    ("vi", "vie"),
    ("zh", "zho"),
];

/// The first language of a browser's `Accept-Language` header (highest weight first, then the
/// order given) that [`CONTENT_LANGUAGES`] offers; weight 0 is refused (sharing design Q9).
#[must_use]
pub fn from_accept_language(header: &str) -> Option<&'static str> {
    let mut tags: Vec<(f32, usize, &str)> = header
        .split(',')
        .enumerate()
        .filter_map(|(i, part)| {
            let mut it = part.trim().split(';');
            let tag = it.next()?.trim();
            let q: f32 = it
                .find_map(|p| p.trim().strip_prefix("q=").and_then(|q| q.parse().ok()))
                .unwrap_or(1.0);
            (q > 0.0 && !tag.is_empty()).then_some((q, i, tag))
        })
        .collect();
    tags.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    tags.into_iter()
        .find_map(|(_, _, tag)| content_language(tag))
}

/// The offered ISO 639-1 code of a language tag (`de`, `de-DE`, `deu`, `ger`, any case);
/// `None` for a language not offered.
#[must_use]
pub fn content_language(tag: &str) -> Option<&'static str> {
    let primary = tag
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    // the ISO 639-2/B codes that differ from 639-2/T
    let primary = match primary.as_str() {
        "ger" => "deu",
        "fre" => "fra",
        "dut" => "nld",
        "cze" => "ces",
        "gre" => "ell",
        "per" => "fas",
        "rum" => "ron",
        "slo" => "slk",
        "chi" => "zho",
        "may" => "msa",
        "nob" | "nb" => "no",
        other => other,
    };
    CONTENT_LANGUAGES
        .iter()
        .find(|(one, three)| *one == primary || *three == primary)
        .map(|(one, _)| *one)
}

/// TVDB's code (ISO 639-2/T) of an offered language.
#[must_use]
pub fn tvdb_code(language: &str) -> Option<&'static str> {
    let one = content_language(language)?;
    CONTENT_LANGUAGES
        .iter()
        .find(|(o, _)| *o == one)
        .map(|(_, three)| *three)
}

/// The words sources put before the number when they make up a name ("Episode 5"), lower
/// case: TMDB's English and translated placeholders.
const PLACEHOLDER_WORDS: &[&str] = &[
    "episode",
    "folge",
    "\u{e9}pisode",
    "episodio",
    "epis\u{f3}dio",
    "aflevering",
    "odcinek",
    "avsnitt",
    "afsnit",
    "jakso",
    "b\u{f6}l\u{fc}m",
    "epizoda",
    "epiz\u{f3}d",
    "epizod",
    "\u{441}\u{435}\u{440}\u{438}\u{44f}",
    "\u{44d}\u{43f}\u{438}\u{437}\u{43e}\u{434}",
    "\u{441}\u{435}\u{440}\u{456}\u{44f}",
    "\u{3b5}\u{3c0}\u{3b5}\u{3b9}\u{3c3}\u{3cc}\u{3b4}\u{3b9}\u{3bf}",
];

/// A name a source makes up for an episode without one ("Episode 5", "Folge 5", the bare
/// number, nothing): it is stored empty, so the row falls back to the next language.
#[must_use]
pub fn placeholder_episode_name(name: &str, number: u32) -> bool {
    let name = name.trim();
    let n = number.to_string();
    if name.is_empty() || name == n {
        return true;
    }
    let mut words = name.split_whitespace();
    match (words.next(), words.next(), words.next()) {
        (Some(word), Some(last), None) => {
            last.trim_start_matches('#') == n
                && PLACEHOLDER_WORDS.contains(&word.to_lowercase().as_str())
        }
        _ => false,
    }
}

#[cfg(test)]
mod accept_tests {
    use super::*;

    /// Q9 of sharing: the first browser language the list offers, by weight then order.
    #[test]
    fn the_first_offered_browser_language_is_taken() {
        assert_eq!(from_accept_language("ru-RU,ru;q=0.9,en;q=0.8"), Some("ru"));
        assert_eq!(from_accept_language("en;q=0.5, de-AT"), Some("de"));
        // a language the sources do not offer is passed over
        assert_eq!(from_accept_language("xx, eo;q=0.9, uk;q=0.8"), Some("uk"));
        assert_eq!(from_accept_language("*"), None);
        assert_eq!(from_accept_language(""), None);
        assert_eq!(from_accept_language("de;q=0"), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_of_any_form_name_the_offered_language() {
        assert_eq!(content_language("de"), Some("de"));
        assert_eq!(content_language("de-DE"), Some("de"));
        assert_eq!(content_language("DEU"), Some("de"));
        assert_eq!(content_language("ger"), Some("de"));
        assert_eq!(content_language("rus"), Some("ru"));
        assert_eq!(content_language("pt_BR"), Some("pt"));
        assert_eq!(content_language("nb"), Some("no"));
        assert_eq!(content_language("xx"), None);
        assert_eq!(content_language(""), None);
        assert_eq!(tvdb_code("ru"), Some("rus"));
        assert_eq!(tvdb_code("de-AT"), Some("deu"));
        assert_eq!(tvdb_code("klingon"), None);
    }

    #[test]
    fn the_list_is_sorted_and_unique() {
        let codes: Vec<&str> = CONTENT_LANGUAGES.iter().map(|(c, _)| *c).collect();
        let mut sorted = codes.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(codes, sorted);
    }

    #[test]
    fn made_up_episode_names_are_placeholders() {
        for name in [
            "Episode 5",
            "Folge 5",
            "\u{421}\u{435}\u{440}\u{438}\u{44f} 5",
            "5",
            "  ",
            "Episode #5",
        ] {
            assert!(placeholder_episode_name(name, 5), "{name}");
        }
        for name in [
            "The Battle of Bulbasaur",
            "Episode 4",
            "Chapter Five",
            "Part 5 of the war",
        ] {
            assert!(!placeholder_episode_name(name, 5), "{name}");
        }
    }
}
