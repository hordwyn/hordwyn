//! Instants at the edges (#31 part 1, DEC-931): [`crate::Timestamp`] stays chrono's UTC
//! instant for now; time zones are jiff's. These helpers bridge the two and fix how an
//! instant is written on the REST wire, so a later move of the instants to jiff cannot change
//! what clients read.

use chrono::{DateTime, Utc};

use crate::Timestamp;

/// The same instant as a jiff timestamp.
#[must_use]
pub fn to_jiff(t: Timestamp) -> jiff::Timestamp {
    // a chrono instant always fits jiff's range for the dates this app stores; the
    // fallback is the Unix epoch, never a panic
    jiff::Timestamp::new(
        t.timestamp(),
        i32::try_from(t.timestamp_subsec_nanos()).unwrap_or(0),
    )
    .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
}

/// The same instant as a chrono timestamp.
#[must_use]
pub fn from_jiff(t: jiff::Timestamp) -> Timestamp {
    DateTime::<Utc>::from_timestamp(
        t.as_second(),
        u32::try_from(t.subsec_nanosecond()).unwrap_or(0),
    )
    .unwrap_or(DateTime::UNIX_EPOCH)
}

/// How an instant is written on the REST wire, in exports and in notifications where it was
/// `to_rfc3339()` before: RFC 3339 with the UTC offset `+00:00` (not `Z`) and the fractional
/// seconds as they are (none, milliseconds, microseconds or nanoseconds). Serde of a
/// [`Timestamp`] field writes `Z`; both stay as they are within a minor version.
pub trait WireTime {
    fn wire(&self) -> String;
}

impl WireTime for Timestamp {
    fn wire(&self) -> String {
        self.to_rfc3339()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Timestamp {
        DateTime::parse_from_rfc3339(s).unwrap().to_utc()
    }

    #[test]
    fn the_wire_keeps_the_offset_and_the_fraction() {
        assert_eq!(
            at("2026-03-01T08:00:00Z").wire(),
            "2026-03-01T08:00:00+00:00"
        );
        // Postgres keeps microseconds
        assert_eq!(
            at("2026-03-01T08:00:00.123456Z").wire(),
            "2026-03-01T08:00:00.123456+00:00"
        );
        assert_eq!(
            at("2026-03-01T08:00:00.120Z").wire(),
            "2026-03-01T08:00:00.120+00:00"
        );
        // serde writes `Z` (the other spelling on the wire, kept as well)
        assert_eq!(
            serde_json::to_string(&at("2026-03-01T08:00:00.5Z")).unwrap(),
            "\"2026-03-01T08:00:00.500Z\""
        );
    }

    #[test]
    fn instants_cross_to_jiff_and_back() {
        for s in [
            "2026-03-29T01:00:00Z",
            "1970-01-01T00:00:00Z",
            "2026-10-25T00:30:00.123456789Z",
        ] {
            let t = at(s);
            assert_eq!(from_jiff(to_jiff(t)), t, "{s}");
        }
        assert_eq!(
            to_jiff(at("2026-03-29T01:00:00Z")).to_string(),
            "2026-03-29T01:00:00Z"
        );
    }

    /// A day on an instant is exactly 24 hours, also across a clock change of any zone
    /// (retention cut-offs, reset links).
    #[test]
    fn a_day_on_an_instant_is_24_hours() {
        let t = at("2026-03-29T12:00:00Z");
        assert_eq!(t - chrono::Duration::days(1), at("2026-03-28T12:00:00Z"));
        assert_eq!(
            to_jiff(t) - jiff::SignedDuration::from_hours(24),
            to_jiff(at("2026-03-28T12:00:00Z"))
        );
    }
}
