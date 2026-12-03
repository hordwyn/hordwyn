//! Languages a person can read titles and names in (DEC-887, issue #10): the ISO 639-1 codes
//! the episode sources (TMDB, TVDB) both offer, with the ISO 639-2/T code TVDB uses.
//! A language may be chosen for titles and names before the app is translated into it.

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

/// A name a source makes up for an episode without one ("Episode 5", "Folge 5", "5"): it is
/// not stored, so the row falls back to the next language.
#[must_use]
pub fn placeholder_episode_name(name: &str, number: u32) -> bool {
    let name = name.trim();
    if name.is_empty() {
        return true;
    }
    let n = number.to_string();
    let last = name.rsplit(char::is_whitespace).next().unwrap_or_default();
    let last = last.trim_start_matches('#');
    name == n || (last == n && name.split_whitespace().count() == 2)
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
