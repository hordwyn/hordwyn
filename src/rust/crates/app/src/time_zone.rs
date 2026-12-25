//! The per-user time zone (DEC-239, DEC-211, DEC-230): days, "today", times and the month
//! buckets of the statistics follow the user's IANA zone; without one, UTC.
//!
//! Zones come from jiff with the tz database bundled into the build (#31 part 1, DEC-931),
//! so results do not depend on the zoneinfo files of the container image. Instants stay
//! chrono's ([`domain::Timestamp`]); [`Tz`] converts at its edges.

use std::sync::LazyLock;

use chrono::{DateTime, NaiveDate, NaiveDateTime, Utc};
use domain::ids::UserId;
use domain::time::{from_jiff, to_jiff};
use domain::user::{Actor, User};
use jiff::tz::{AmbiguousOffset, TimeZone, TimeZoneDatabase};

use crate::{App, AppResult};

/// The tz database of the build (not the system's).
static DB: LazyLock<TimeZoneDatabase> = LazyLock::new(TimeZoneDatabase::bundled);

/// An IANA time zone, with the name it was chosen by.
#[derive(Debug, Clone)]
pub struct Tz {
    name: String,
    zone: TimeZone,
}

impl PartialEq for Tz {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl Eq for Tz {}

impl Tz {
    /// UTC, the zone of a person without one.
    #[must_use]
    pub fn utc() -> Self {
        Self {
            name: "UTC".into(),
            zone: TimeZone::UTC,
        }
    }

    /// The name as the tz database spells it (`Europe/Berlin`).
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The jiff zone (for schedules evaluated in it).
    #[must_use]
    pub fn jiff(&self) -> &TimeZone {
        &self.zone
    }

    /// The wall-clock time of `t` in this zone.
    #[must_use]
    pub fn local(&self, t: DateTime<Utc>) -> NaiveDateTime {
        let dt = self.zone.to_datetime(to_jiff(t));
        NaiveDate::from_ymd_opt(
            i32::from(dt.year()),
            u32::try_from(dt.month()).unwrap_or(1),
            u32::try_from(dt.day()).unwrap_or(1),
        )
        .and_then(|d| {
            d.and_hms_nano_opt(
                u32::try_from(dt.hour()).unwrap_or(0),
                u32::try_from(dt.minute()).unwrap_or(0),
                u32::try_from(dt.second()).unwrap_or(0),
                u32::try_from(dt.subsec_nanosecond()).unwrap_or(0),
            )
        })
        .unwrap_or_else(|| t.naive_utc())
    }

    /// The local date of `t` in this zone.
    #[must_use]
    pub fn date(&self, t: DateTime<Utc>) -> NaiveDate {
        self.local(t).date()
    }

    /// The instant of the wall-clock time `local`: the earlier one when the clocks show it
    /// twice (a fold), `None` when they skip it (a gap). The rule chrono's
    /// `from_local_datetime(..).earliest()` had; callers step over a gap themselves.
    #[must_use]
    pub fn earliest(&self, local: NaiveDateTime) -> Option<DateTime<Utc>> {
        use chrono::{Datelike, Timelike};
        let civil = jiff::civil::DateTime::new(
            i16::try_from(local.year()).ok()?,
            i8::try_from(local.month()).ok()?,
            i8::try_from(local.day()).ok()?,
            i8::try_from(local.hour()).ok()?,
            i8::try_from(local.minute()).ok()?,
            i8::try_from(local.second()).ok()?,
            i32::try_from(local.nanosecond()).ok()?,
        )
        .ok()?;
        let ambiguous = self.zone.to_ambiguous_timestamp(civil);
        match ambiguous.offset() {
            AmbiguousOffset::Gap { .. } => None,
            AmbiguousOffset::Unambiguous { .. } | AmbiguousOffset::Fold { .. } => {
                ambiguous.earlier().ok().map(from_jiff)
            }
        }
    }
}

/// An IANA zone name (`Europe/Berlin`), exactly as the tz database spells it.
#[must_use]
pub fn parse_zone(name: &str) -> Option<Tz> {
    let zone = DB.get(name).ok()?;
    (zone.iana_name() == Some(name)).then(|| Tz {
        name: name.to_string(),
        zone,
    })
}

/// The zone of `user`: their choice, else UTC.
#[must_use]
pub fn zone_of(user: &User) -> Tz {
    user.time_zone
        .as_deref()
        .and_then(parse_zone)
        .unwrap_or_else(Tz::utc)
}

/// The local day of `t` in `zone` (`2026-02-01`).
#[must_use]
pub fn local_day(t: DateTime<Utc>, zone: &Tz) -> String {
    zone.local(t).format("%Y-%m-%d").to_string()
}

/// The local time of `t` in `zone` (`00:30`).
#[must_use]
pub fn local_time(t: DateTime<Utc>, zone: &Tz) -> String {
    zone.local(t).format("%H:%M").to_string()
}

impl App {
    /// The zone of a user (UTC for an unknown one).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn user_zone(&self, user: UserId) -> AppResult<Tz> {
        Ok(self
            .user_opt(user)
            .await?
            .as_ref()
            .map_or_else(Tz::utc, zone_of))
    }

    /// Today in the user's zone (`ClientConfig.today`, "Today" headings).
    ///
    /// # Errors
    /// Storage errors.
    pub async fn today_for(&self, user: UserId) -> AppResult<NaiveDate> {
        let zone = self.user_zone(user).await?;
        Ok(zone.date(self.clock.now()))
    }

    /// Set the caller's zone (`None`: back to the default). The caller checks the name with
    /// [`parse_zone`].
    ///
    /// # Errors
    /// Storage errors.
    pub async fn set_time_zone(&self, actor: Actor, zone: Option<Tz>) -> AppResult<User> {
        let mut user = self.user(actor.user_id).await?;
        user.time_zone = zone.map(|z| z.name().to_string());
        self.repos.users.update(&user).await?;
        Ok(user)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_names_and_local_days() {
        let berlin = parse_zone("Europe/Berlin").unwrap();
        assert_eq!(parse_zone("Mars/Olympus"), None);
        assert_eq!(parse_zone("europe/berlin"), None, "exact spelling only");
        let t = DateTime::parse_from_rfc3339("2026-01-31T23:30:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(local_day(t, &Tz::utc()), "2026-01-31");
        assert_eq!(
            (local_day(t, &berlin), local_time(t, &berlin)),
            ("2026-02-01".to_string(), "00:30".to_string())
        );
        // summer time: UTC+2
        let s = DateTime::parse_from_rfc3339("2026-07-01T22:15:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(local_time(s, &berlin), "00:15");
    }

    /// #31 part 1, pinned before the move to jiff: only the tz database's own spelling is
    /// accepted; old alias names (links) are accepted as they are spelled.
    #[test]
    fn zone_names_are_spelled_as_the_tz_database_spells_them() {
        assert_eq!(
            parse_zone("America/Sao_Paulo").map(|z| z.name().to_string()),
            Some("America/Sao_Paulo".into())
        );
        assert_eq!(parse_zone("AMERICA/SAO_PAULO"), None);
        assert_eq!(parse_zone("Europe/Berlin "), None);
        assert_eq!(parse_zone(""), None);
        assert_eq!(
            parse_zone("Asia/Calcutta").map(|z| z.name().to_string()),
            Some("Asia/Calcutta".into())
        );
        assert_eq!(
            parse_zone("US/Eastern").map(|z| z.name().to_string()),
            Some("US/Eastern".into())
        );
        assert_eq!(
            parse_zone("UTC").map(|z| z.name().to_string()),
            Some("UTC".into())
        );
    }
}
