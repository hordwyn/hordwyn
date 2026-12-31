//! Numbers of a sheet: decimals with four places, kept as whole ten-thousandths, so sums and
//! products are exact ("0.1 + 0.2" is 0.3) and the browser and the server agree to the digit.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Ten-thousandths per unit.
pub const SCALE: i64 = 10_000;
/// The largest amount a value, a factor or a result may have (one billion).
pub const MAX_UNITS: i64 = 1_000_000_000;
const LIMIT: i128 = (MAX_UNITS as i128) * (SCALE as i128);

/// Arithmetic that left the numbers of a sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArithError {
    DivisionByZero,
    Overflow,
}

/// A decimal number with four places.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Num(i64);

fn fits(raw: i128) -> Result<Num, ArithError> {
    if raw.abs() > LIMIT {
        return Err(ArithError::Overflow);
    }
    i64::try_from(raw)
        .map(Num)
        .map_err(|_| ArithError::Overflow)
}

/// `n / d` rounded half away from zero (`d` is not zero).
fn div_round(n: i128, d: i128) -> i128 {
    let q = n / d;
    let r = n % d;
    if 2 * r.abs() >= d.abs() {
        if (n < 0) == (d < 0) { q + 1 } else { q - 1 }
    } else {
        q
    }
}

impl Num {
    pub const ZERO: Self = Self(0);
    pub const ONE: Self = Self(SCALE);

    /// A whole number.
    #[must_use]
    pub fn int(units: i64) -> Option<Self> {
        fits(i128::from(units) * i128::from(SCALE)).ok()
    }

    /// The number of a float, rounded to four places; `None` when not finite or too large.
    #[must_use]
    pub fn from_f64(f: f64) -> Option<Self> {
        if !f.is_finite() || f.abs() > 1e9 {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        let raw = (f * 10_000.0).round() as i64;
        Some(Self(raw))
    }

    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn to_f64(self) -> f64 {
        self.0 as f64 / 10_000.0
    }

    /// Typed text: digits with one optional `.` or `,` and at most four places, an optional
    /// leading minus; blanks around are ignored.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let t = text.trim();
        let (neg, t) = t.strip_prefix('-').map_or((false, t), |r| (true, r));
        let (whole, frac) = match t.find(['.', ',']) {
            Some(at) => (&t[..at], &t[at + 1..]),
            None => (t, ""),
        };
        if whole.is_empty() && frac.is_empty()
            || !whole.chars().all(|c| c.is_ascii_digit())
            || !frac.chars().all(|c| c.is_ascii_digit())
            || frac.len() > 4
            || whole.len() > 10
        {
            return None;
        }
        let w: i128 = if whole.is_empty() {
            0
        } else {
            whole.parse().ok()?
        };
        let mut f: i128 = if frac.is_empty() {
            0
        } else {
            frac.parse().ok()?
        };
        for _ in frac.len()..4 {
            f *= 10;
        }
        let raw = w * i128::from(SCALE) + f;
        fits(if neg { -raw } else { raw }).ok()
    }

    /// The whole units, the decimals cut off.
    #[must_use]
    pub const fn units(self) -> i64 {
        self.0 / SCALE
    }

    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }

    #[must_use]
    pub const fn is_whole(self) -> bool {
        self.0 % SCALE == 0
    }

    /// A truth value: anything but zero is true.
    #[must_use]
    pub const fn truth(b: bool) -> Self {
        if b { Self::ONE } else { Self::ZERO }
    }

    /// # Errors
    /// The sum leaves the limits.
    pub fn checked_add(self, o: Self) -> Result<Self, ArithError> {
        fits(i128::from(self.0) + i128::from(o.0))
    }

    /// # Errors
    /// The difference leaves the limits.
    pub fn checked_sub(self, o: Self) -> Result<Self, ArithError> {
        fits(i128::from(self.0) - i128::from(o.0))
    }

    /// # Errors
    /// The product leaves the limits.
    pub fn checked_mul(self, o: Self) -> Result<Self, ArithError> {
        fits(div_round(
            i128::from(self.0) * i128::from(o.0),
            i128::from(SCALE),
        ))
    }

    /// # Errors
    /// Division by zero, or a quotient beyond the limits.
    pub fn checked_div(self, o: Self) -> Result<Self, ArithError> {
        if o.0 == 0 {
            return Err(ArithError::DivisionByZero);
        }
        fits(div_round(
            i128::from(self.0) * i128::from(SCALE),
            i128::from(o.0),
        ))
    }

    #[must_use]
    pub const fn neg(self) -> Self {
        Self(-self.0)
    }

    #[must_use]
    pub const fn abs(self) -> Self {
        Self(self.0.abs())
    }

    /// The next whole number down.
    #[must_use]
    pub const fn floor(self) -> Self {
        Self(self.0.div_euclid(SCALE) * SCALE)
    }

    /// The next whole number up.
    #[must_use]
    pub const fn ceil(self) -> Self {
        let f = self.floor();
        if f.0 == self.0 { f } else { Self(f.0 + SCALE) }
    }

    /// Rounded half away from zero to `places` (0 to 4) decimal places.
    #[must_use]
    pub fn round(self, places: u32) -> Self {
        let places = places.min(4);
        let step = 10_i128.pow(4 - places);
        let raw = div_round(i128::from(self.0), step) * step;
        Self(i64::try_from(raw).unwrap_or(self.0))
    }
}

impl fmt::Display for Num {
    /// "12", "-1.5", "0.0001": no trailing zeros, a point as separator.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let a = self.0.unsigned_abs();
        let scale = SCALE.unsigned_abs();
        let (w, r) = (a / scale, a % scale);
        if r == 0 {
            return write!(f, "{sign}{w}");
        }
        let frac = format!("{r:04}");
        write!(f, "{sign}{w}.{}", frac.trim_end_matches('0'))
    }
}

impl fmt::Debug for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Serialize for Num {
    /// A JSON number: whole numbers as integers, others as decimals.
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.is_whole() {
            s.serialize_i64(self.0 / SCALE)
        } else {
            s.serialize_f64(self.to_f64())
        }
    }
}

impl<'de> Deserialize<'de> for Num {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = Num;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a number of at most one billion with up to four decimal places")
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Num, E> {
                Num::int(v).ok_or_else(|| E::custom("the number is too large"))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Num, E> {
                i64::try_from(v)
                    .ok()
                    .and_then(Num::int)
                    .ok_or_else(|| E::custom("the number is too large"))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Num, E> {
                Num::from_f64(v).ok_or_else(|| E::custom("the number is too large"))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Num, E> {
                Num::parse(v).ok_or_else(|| E::custom("not a number"))
            }
        }
        d.deserialize_any(V)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> Num {
        Num::parse(s).unwrap()
    }

    #[test]
    fn decimals_are_exact() {
        assert_eq!(n("0.1").checked_add(n("0.2")).unwrap(), n("0.3"));
        assert_eq!(n("1,5").to_string(), "1.5");
        assert_eq!(n("-3").checked_mul(n("2.5")).unwrap().to_string(), "-7.5");
        assert_eq!(n("10").checked_div(n("3")).unwrap().to_string(), "3.3333");
        assert_eq!(n("2").checked_div(n("3")).unwrap().to_string(), "0.6667");
        assert_eq!(
            n("1").checked_div(Num::ZERO),
            Err(ArithError::DivisionByZero)
        );
        assert_eq!(
            n("1000000000").checked_add(Num::ONE),
            Err(ArithError::Overflow),
            "one billion is the limit"
        );
        assert_eq!(Num::parse("1.23456"), None, "four places at most");
        assert_eq!(Num::parse("abc"), None);
        assert_eq!(Num::parse(""), None);
        assert_eq!(Num::parse("-"), None);
        assert_eq!(n(".5").to_string(), "0.5");
    }

    #[test]
    fn rounding_goes_half_away_from_zero() {
        assert_eq!(n("2.5").round(0), n("3"));
        assert_eq!(n("-2.5").round(0), n("-3"));
        assert_eq!(n("2.45").round(1), n("2.5"));
        assert_eq!(n("2.7").floor(), n("2"));
        assert_eq!(n("-2.3").floor(), n("-3"));
        assert_eq!(n("2.1").ceil(), n("3"));
        assert_eq!(n("2").ceil(), n("2"));
    }

    #[test]
    fn numbers_travel_as_json_numbers() {
        assert_eq!(serde_json::to_string(&n("12")).unwrap(), "12");
        assert_eq!(serde_json::to_string(&n("1.25")).unwrap(), "1.25");
        let back: Num = serde_json::from_str("1.25").unwrap();
        assert_eq!(back, n("1.25"));
        let back: Num = serde_json::from_str("\"7\"").unwrap();
        assert_eq!(back, n("7"));
        assert!(serde_json::from_str::<Num>("1e12").is_err());
    }
}
