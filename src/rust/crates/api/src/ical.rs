//! The calendar feed as iCalendar (RFC 5545, #39): one all-day event per Coming up row.
//! Written by hand: a few properties, escaped and folded as the RFC says.

use app::UpcomingRow;
use app::ports::ReleaseWhat;
use chrono::{DateTime, Utc};

/// Escape a TEXT value (RFC 5545 3.3.11).
fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// Fold a content line at 75 octets, never inside a character (RFC 5545 3.1), with CRLF.
fn fold(line: &str, out: &mut String) {
    let mut width = 0;
    for c in line.chars() {
        let n = c.len_utf8();
        if width + n > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += n;
    }
    out.push_str("\r\n");
}

/// What a row says: "Severance S2 E3 - Name", "Severance S2 E1-8", "Severance S3",
/// "Dune Three".
#[must_use]
pub fn summary(r: &UpcomingRow) -> String {
    let title = r.item.title.trim();
    match r.what {
        ReleaseWhat::Episode { season, number } => match (r.last_episode, &r.episode_name) {
            (Some(last), _) if r.count > 1 => format!("{title} S{season} E{number}-{last}"),
            (_, Some(name)) if !name.trim().is_empty() => {
                format!("{title} S{season} E{number} - {}", name.trim())
            }
            _ => format!("{title} S{season} E{number}"),
        },
        ReleaseWhat::Season { season } => format!("{title} S{season}"),
        ReleaseWhat::Item => title.to_string(),
    }
}

/// The feed: `product` names the calendar, `base` is the public address of the app.
#[must_use]
pub fn calendar(product: &str, base: &str, rows: &[UpcomingRow], now: DateTime<Utc>) -> String {
    let host = url::Url::parse(base)
        .ok()
        .and_then(|u| u.host_str().map(String::from))
        .unwrap_or_else(|| "localhost".into());
    let stamp = now.format("%Y%m%dT%H%M%SZ").to_string();
    let mut out = String::new();
    for line in [
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".into(),
        format!("PRODID:-//{}//Upcoming//EN", text(product)),
        "CALSCALE:GREGORIAN".into(),
        "METHOD:PUBLISH".into(),
        format!("X-WR-CALNAME:{}", text(&format!("{product} - Upcoming"))),
        // calendar apps ask again about twice a day
        "REFRESH-INTERVAL;VALUE=DURATION:PT12H".into(),
        "X-PUBLISHED-TTL:PT12H".into(),
    ] {
        fold(&line, &mut out);
    }
    for r in rows {
        let what = match r.what {
            ReleaseWhat::Episode { season, number } => format!("s{season}e{number}"),
            ReleaseWhat::Season { season } => format!("s{season}"),
            ReleaseWhat::Item => "release".into(),
        };
        let end = r.date.succ_opt().unwrap_or(r.date);
        for line in [
            "BEGIN:VEVENT".to_string(),
            format!(
                "UID:{}-{what}-{}@{host}",
                r.item.id,
                r.date.format("%Y%m%d")
            ),
            format!("DTSTAMP:{stamp}"),
            format!("DTSTART;VALUE=DATE:{}", r.date.format("%Y%m%d")),
            format!("DTEND;VALUE=DATE:{}", end.format("%Y%m%d")),
            format!("SUMMARY:{}", text(&summary(r))),
            format!("URL:{base}/items/{}", r.item.id),
            "TRANSP:TRANSPARENT".into(),
            "END:VEVENT".into(),
        ] {
            fold(&line, &mut out);
        }
    }
    fold("END:VCALENDAR", &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_escaped_and_long_lines_fold_on_characters() {
        assert_eq!(text("a,b;c\\d\ne"), "a\\,b\\;c\\\\d\\ne");
        let mut out = String::new();
        fold(&format!("SUMMARY:{}", "\u{00e4}".repeat(60)), &mut out);
        let lines: Vec<&str> = out.split("\r\n").filter(|l| !l.is_empty()).collect();
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| l.len() <= 75), "{lines:?}");
        assert!(lines[1].starts_with(' '));
    }
}
