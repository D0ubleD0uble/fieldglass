//! A CF time as a date, counted on the calendar the file names (#1033).
//!
//! A CF time coordinate holds numbers in `units` of the form `<unit> since
//! <reference>`, such as `days since 2000-01-01` (CF §4.4.1). Its `calendar`
//! attribute says how those units turn into dates (CF §4.4.2). On `noleap`
//! every year has 365 days, so day 365 is 2001-01-01, where the Gregorian
//! calendar reaches only 2000-12-31. On `360_day` every month has 30 days, so
//! day 360 is 2001-01-01 and 2000-02-30 is a real date.
//!
//! [`CfTime`] reads the `units`, and [`CfTime::date_time`] gives the date of a
//! value. The calendars counted are the ones [`Calendar`] lists. Any other
//! `calendar` has no dates here: `none` (no annual cycle, CF §4.4.4), `utc`
//! (which counts leap seconds), `tai`, and a calendar a file defines for
//! itself with `month_lengths` (CF §4.4.5).
//!
//! The rules follow CF 1.12 §4.4.2. cftime, the Python library CF's own
//! tools use, is the oracle (`tools/cf_calendar_oracle.py`), and the tests
//! below compare against it. The two differ in one place. CF allows no date
//! before year 1 on `standard` or `julian`, so such a time has no date here,
//! where cftime writes year -1.

use std::fmt;

/// Milliseconds in a day.
const DAY_MS: i64 = 86_400_000;

/// The Julian day number of 1970-01-01, the day [`Calendar::days_from`]
/// counts the real calendars from.
const UNIX_JDN: i64 = 2_440_588;

/// The Julian day number of 1582-10-15, the first Gregorian day of the
/// `standard` calendar.
const SWITCH_JDN: i64 = 2_299_161;

/// The furthest a value may move from its reference, in milliseconds: about
/// 31,700 years. Further than that no year has four digits, and `i64`
/// arithmetic stays far from overflow.
const MAX_OFFSET_MS: f64 = 1e15;

/// A calendar CF defines and Fieldglass counts dates on (CF §4.4.2).
///
/// [`Calendar::from_attribute`] reads one from a `calendar` attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Calendar {
    /// `standard`, or its older name `gregorian`, and the calendar of a time
    /// that names none. Julian before 1582-10-15 and Gregorian from that day,
    /// which follows 1582-10-04. There is no year 0.
    Standard,
    /// `proleptic_gregorian`: the Gregorian calendar for every date. Year 0
    /// is the year before year 1.
    ProlepticGregorian,
    /// `julian`: a leap year every fourth year, the century years included.
    /// There is no year 0.
    Julian,
    /// `noleap` or `365_day`: every year has 365 days.
    NoLeap,
    /// `all_leap` or `366_day`: every year has 366 days, with a 29 February.
    AllLeap,
    /// `360_day`: every month has 30 days, so every year has 360.
    Day360,
}

impl Calendar {
    /// The calendar a `calendar` attribute names, in any letter case and with
    /// spaces around it ignored. No attribute, or a blank one, is
    /// [`Calendar::Standard`], as CF reads it.
    ///
    /// `None` for a calendar not counted here, such as `none`, `utc`, `tai`
    /// or a name a file defines for itself.
    ///
    /// ```
    /// use fieldglass_core::cf::time::Calendar;
    /// assert_eq!(Calendar::from_attribute(Some("NoLeap")), Some(Calendar::NoLeap));
    /// assert_eq!(Calendar::from_attribute(None), Some(Calendar::Standard));
    /// assert_eq!(Calendar::from_attribute(Some("none")), None);
    /// ```
    #[must_use]
    pub fn from_attribute(calendar: Option<&str>) -> Option<Self> {
        let name = calendar.map_or("", str::trim).to_ascii_lowercase();
        Some(match name.as_str() {
            "" | "standard" | "gregorian" => Self::Standard,
            "proleptic_gregorian" => Self::ProlepticGregorian,
            "julian" => Self::Julian,
            "noleap" | "365_day" => Self::NoLeap,
            "all_leap" | "366_day" => Self::AllLeap,
            "360_day" => Self::Day360,
            _ => return None,
        })
    }

    /// Whether the calendar has a year 0, the year before year 1. CF gives
    /// `standard` and `julian` none, and allows no date before year 1 on
    /// them.
    #[must_use]
    pub fn has_year_zero(self) -> bool {
        !matches!(self, Self::Standard | Self::Julian)
    }

    /// Whether `year` has a 29 February.
    fn is_leap(self, year: i64) -> bool {
        let julian = year.rem_euclid(4) == 0;
        let gregorian = julian && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0);
        match self {
            // 1582 is no leap year on either calendar, so the year decides.
            Self::Standard => {
                if year <= 1582 {
                    julian
                } else {
                    gregorian
                }
            }
            Self::ProlepticGregorian => gregorian,
            Self::Julian => julian,
            Self::NoLeap | Self::Day360 => false,
            Self::AllLeap => true,
        }
    }

    /// The days in `month` (1 to 12) of `year`.
    fn month_days(self, year: i64, month: u8) -> u8 {
        match (self, month) {
            (Self::Day360, _) => 30,
            (_, 2) => 28 + u8::from(self.is_leap(year)),
            (_, 4 | 6 | 9 | 11) => 30,
            _ => 31,
        }
    }

    /// Whether `year-month-day` is a date of this calendar. 1582-10-05 to
    /// 1582-10-14 are not on [`Calendar::Standard`], and year 0 and earlier
    /// are not on it or on [`Calendar::Julian`].
    #[must_use]
    pub fn is_date(self, year: i64, month: u8, day: u8) -> bool {
        if !(1..=12).contains(&month) || day < 1 || day > self.month_days(year, month) {
            return false;
        }
        if !self.has_year_zero() && year < 1 {
            return false;
        }
        !(self == Self::Standard && year == 1582 && month == 10 && (5..=14).contains(&day))
    }

    /// The day number of a date, counted on this calendar: days from
    /// 1970-01-01 on the real calendars, so the three agree on a day, and
    /// from 0000-01-01 on the ones with years of fixed length.
    fn days_from(self, year: i64, month: u8, day: u8) -> i64 {
        let (m, d) = (i64::from(month), i64::from(day));
        match self {
            Self::Day360 => year * 360 + (m - 1) * 30 + d - 1,
            Self::NoLeap | Self::AllLeap => {
                let length = if self == Self::NoLeap { 365 } else { 366 };
                let before: i64 = (1..month).map(|k| i64::from(self.month_days(0, k))).sum();
                year * length + before + d - 1
            }
            Self::ProlepticGregorian => gregorian_jdn(year, m, d) - UNIX_JDN,
            Self::Julian => julian_jdn(year, m, d) - UNIX_JDN,
            Self::Standard => {
                if (year, month, day) >= (1582, 10, 15) {
                    gregorian_jdn(year, m, d) - UNIX_JDN
                } else {
                    julian_jdn(year, m, d) - UNIX_JDN
                }
            }
        }
    }

    /// The date of a day number, the inverse of [`Calendar::days_from`].
    fn date_of(self, days: i64) -> (i64, u8, u8) {
        let fixed = |length: i64| {
            let year = days.div_euclid(length);
            let mut left = days.rem_euclid(length);
            let mut month = 1u8;
            while month < 12 && left >= i64::from(self.month_days(year, month)) {
                left -= i64::from(self.month_days(year, month));
                month += 1;
            }
            // `left` is under the month's length, at most 31.
            (year, month, u8::try_from(left + 1).unwrap_or(1))
        };
        match self {
            Self::Day360 => fixed(360),
            Self::NoLeap => fixed(365),
            Self::AllLeap => fixed(366),
            Self::ProlepticGregorian => gregorian_date(days + UNIX_JDN),
            Self::Julian => julian_date(days + UNIX_JDN),
            Self::Standard => {
                let jdn = days + UNIX_JDN;
                if jdn >= SWITCH_JDN {
                    gregorian_date(jdn)
                } else {
                    julian_date(jdn)
                }
            }
        }
    }
}

/// The Julian day number of a proleptic Gregorian date, years counted
/// astronomically (year 0 is 1 BC).
fn gregorian_jdn(year: i64, month: i64, day: i64) -> i64 {
    let a = (14 - month) / 12;
    let y = year + 4800 - a;
    let m = month + 12 * a - 3;
    day + (153 * m + 2) / 5 + 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400)
        - 32045
}

/// The Julian day number of a Julian calendar date, years counted
/// astronomically.
fn julian_jdn(year: i64, month: i64, day: i64) -> i64 {
    let a = (14 - month) / 12;
    let y = year + 4800 - a;
    let m = month + 12 * a - 3;
    day + (153 * m + 2) / 5 + 365 * y + y.div_euclid(4) - 32083
}

/// The proleptic Gregorian date of a Julian day number (Richards'
/// algorithm).
fn gregorian_date(jdn: i64) -> (i64, u8, u8) {
    let a = jdn + 32044;
    let b = (4 * a + 3).div_euclid(146_097);
    let c = a - (146_097 * b).div_euclid(4);
    let d = (4 * c + 3).div_euclid(1461);
    let e = c - (1461 * d).div_euclid(4);
    let m = (5 * e + 2).div_euclid(153);
    let day = e - (153 * m + 2).div_euclid(5) + 1;
    let month = m + 3 - 12 * m.div_euclid(10);
    let year = 100 * b + d - 4800 + m.div_euclid(10);
    (year, narrow(month), narrow(day))
}

/// The Julian calendar date of a Julian day number (Richards' algorithm).
fn julian_date(jdn: i64) -> (i64, u8, u8) {
    let c = jdn + 32082;
    let d = (4 * c + 3).div_euclid(1461);
    let e = c - (1461 * d).div_euclid(4);
    let m = (5 * e + 2).div_euclid(153);
    let day = e - (153 * m + 2).div_euclid(5) + 1;
    let month = m + 3 - 12 * m.div_euclid(10);
    let year = d - 4800 + m.div_euclid(10);
    (year, narrow(month), narrow(day))
}

/// A month (1 to 12) or a day (1 to 31) as the algorithms above give one.
fn narrow(n: i64) -> u8 {
    u8::try_from(n).unwrap_or(0)
}

/// A date and time on a CF calendar, to the millisecond.
///
/// Its `Display` is ISO 8601's `YYYY-MM-DDTHH:MM:SS`, as cftime's
/// `isoformat` writes it, with `.mmm` after the seconds when the time is off
/// a whole second, and a `-` before a year below 0: `2000-02-30T00:00:00` on
/// `360_day`, `-0001-12-31T00:00:00` on `proleptic_gregorian`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct CfDateTime {
    /// The year, astronomically: year 0 is the year before year 1. Between
    /// -9999 and 9999, and 1 or later on a calendar with no year 0.
    pub year: i64,
    /// The month, 1 to 12.
    pub month: u8,
    /// The day of the month, from 1.
    pub day: u8,
    /// The hour, 0 to 23.
    pub hour: u8,
    /// The minute, 0 to 59.
    pub minute: u8,
    /// The second, 0 to 59.
    pub second: u8,
    /// The millisecond, 0 to 999.
    pub millisecond: u16,
}

impl fmt::Display for CfDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.year < 0 { "-" } else { "" };
        write!(
            f,
            "{sign}{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.year.unsigned_abs(),
            self.month,
            self.day,
            self.hour,
            self.minute,
            self.second
        )?;
        if self.millisecond > 0 {
            write!(f, ".{:03}", self.millisecond)?;
        }
        Ok(())
    }
}

/// A CF time's `units`, read on a calendar: the length of its unit and the
/// instant of its reference.
///
/// The `units` are read in UDUNITS' spelling, as the extension's panel reads
/// them: `<unit> since <reference>`, `since` in any letter case. The unit is
/// a second, minute, hour, day or week, in the spellings
/// `second`/`seconds`/`sec`/`secs`/`s`, `minute`/`minutes`/`min`/`mins`,
/// `hour`/`hours`/`hr`/`hrs`/`h`, `day`/`days`/`d` and `week`/`weeks`, in
/// any letter case. The reference is a date of one to four digit year and
/// one or two digit month and day (`1900-1-1`), then optionally a time after
/// a space or `T` (`00:00`, `00:00:00`, `00:00:0.0`), then optionally a zone:
/// `Z`, `UTC`, `GMT`, or an offset (`+5`, `-06`, `+0530`, `+05:30`).
///
/// A reference that is not a date of the calendar is refused: 2001-02-29 on
/// `noleap`, 2000-02-31 on `360_day`, 1582-10-10 or any day of year 0 on
/// `standard`. So is a field out of range, a month of 13 or a minute of 60,
/// rather than rolled over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct CfTime {
    calendar: Calendar,
    /// Milliseconds in one unit.
    unit_ms: i64,
    /// The reference, as milliseconds on the calendar's day count (see
    /// [`Calendar::days_from`]).
    epoch_ms: i64,
}

impl CfTime {
    /// Reads `units` on `calendar`, or `None` when they are no CF time this
    /// reads (see [`CfTime`]).
    ///
    /// ```
    /// use fieldglass_core::cf::time::{Calendar, CfTime};
    /// let time = CfTime::parse("days since 2000-01-01", Calendar::Day360).unwrap();
    /// assert_eq!(time.date_time(360.0).unwrap().to_string(), "2001-01-01T00:00:00");
    /// assert!(CfTime::parse("days since 2001-02-29", Calendar::NoLeap).is_none());
    /// ```
    #[must_use]
    pub fn parse(units: &str, calendar: Calendar) -> Option<Self> {
        let mut words = units.trim_start().splitn(2, char::is_whitespace);
        let unit = words.next()?;
        let rest = words.next()?.trim_start();
        let (since, reference) = rest.split_at_checked(5)?;
        if !since.eq_ignore_ascii_case("since") || !reference.starts_with(char::is_whitespace) {
            return None;
        }
        let unit_ms = unit_ms(unit)?;
        let mut text = Cursor(reference.trim());
        let year = text.digits(1, 4)?;
        text.literal('-')?;
        let month = text.digits(1, 2)?;
        text.literal('-')?;
        let day = text.digits(1, 2)?;
        let mut clock_ms = 0i64;
        // A time after a space or `T`; without one, what follows is a zone.
        let mut clock = text;
        if clock.separator()
            && let Some(hour) = clock.digits(1, 2)
            && clock.literal(':').is_some()
        {
            let minute = clock.digits(1, 2)?;
            if hour > 24 || minute > 59 {
                return None;
            }
            clock_ms = (hour * 60 + minute) * 60_000;
            if clock.0.starts_with(':') {
                clock.literal(':')?;
                // Digits and a point only, so never negative or NaN.
                let seconds = clock.seconds()?;
                if seconds >= 61.0 {
                    return None;
                }
                // Under 61 s, so the cast is exact to the millisecond.
                #[allow(clippy::cast_possible_truncation)]
                let ms = (seconds * 1000.0).round() as i64;
                clock_ms += ms;
            }
            text = clock;
        }
        let offset_ms = zone_offset_ms(text.0.trim())?;
        let (month, day) = (u8::try_from(month).ok()?, u8::try_from(day).ok()?);
        if !calendar.is_date(year, month, day) {
            return None;
        }
        let epoch_ms = calendar.days_from(year, month, day) * DAY_MS + clock_ms - offset_ms;
        Some(Self {
            calendar,
            unit_ms,
            epoch_ms,
        })
    }

    /// The calendar these units were read on.
    #[must_use]
    pub fn calendar(&self) -> Calendar {
        self.calendar
    }

    /// The date and time `value` units after the reference, rounded to the
    /// millisecond, or `None` when it has none: a value that is not finite,
    /// or a date outside the years -9999 to 9999, or before year 1 on a
    /// calendar with no year 0 (CF §4.4.2).
    #[must_use]
    pub fn date_time(&self, value: f64) -> Option<CfDateTime> {
        // The product, not the value, is bounded: `i64` milliseconds are
        // exact in an `f64` only up to 2^53.
        #[allow(clippy::cast_precision_loss)]
        let offset = value * self.unit_ms as f64;
        if !offset.is_finite() || offset.abs() > MAX_OFFSET_MS {
            return None;
        }
        // Bounded above, so the cast neither saturates nor truncates.
        #[allow(clippy::cast_possible_truncation)]
        let at = self.epoch_ms + offset.round() as i64;
        let (year, month, day) = self.calendar.date_of(at.div_euclid(DAY_MS));
        if !(-9999..=9999).contains(&year) || (!self.calendar.has_year_zero() && year < 1) {
            return None;
        }
        let ms = at.rem_euclid(DAY_MS);
        let part = |n: i64| u8::try_from(n).unwrap_or(0);
        Some(CfDateTime {
            year,
            month,
            day,
            hour: part(ms / 3_600_000),
            minute: part(ms / 60_000 % 60),
            second: part(ms / 1000 % 60),
            millisecond: u16::try_from(ms % 1000).unwrap_or(0),
        })
    }
}

/// Milliseconds in a unit as UDUNITS spells it, in any letter case.
fn unit_ms(unit: &str) -> Option<i64> {
    Some(match unit.to_ascii_lowercase().as_str() {
        "second" | "seconds" | "sec" | "secs" | "s" => 1000,
        "minute" | "minutes" | "min" | "mins" => 60_000,
        "hour" | "hours" | "hr" | "hrs" | "h" => 3_600_000,
        "day" | "days" | "d" => DAY_MS,
        "week" | "weeks" => 7 * DAY_MS,
        _ => return None,
    })
}

/// The milliseconds a zone is ahead of UTC: nothing, `Z`, `UTC` or `GMT`
/// (any case) are 0; `+5`, `+05`, `+0530` or `+05:30` an offset of at most
/// 14 hours. Anything else, such as `+123`, is `None`.
fn zone_offset_ms(zone: &str) -> Option<i64> {
    if zone.is_empty() || ["z", "utc", "gmt"].contains(&zone.to_ascii_lowercase().as_str()) {
        return Some(0);
    }
    let sign = match zone.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let digits = &zone[1..];
    let number = |s: &str| {
        (s.bytes().all(|b| b.is_ascii_digit()) && !s.is_empty())
            .then(|| s.parse::<i64>().ok())
            .flatten()
    };
    let (hours, minutes) = match digits.len() {
        1 | 2 => (number(digits)?, 0),
        4 => (number(&digits[..2])?, number(&digits[2..])?),
        5 if digits.as_bytes()[2] == b':' => (number(&digits[..2])?, number(&digits[3..])?),
        _ => return None,
    };
    if hours > 14 || minutes > 59 {
        return None;
    }
    Some(sign * (hours * 60 + minutes) * 60_000)
}

/// The unread rest of a reference, read from the front.
#[derive(Clone, Copy)]
struct Cursor<'a>(&'a str);

impl Cursor<'_> {
    /// `min` to `max` ASCII digits, as many as there are, as a number.
    fn digits(&mut self, min: usize, max: usize) -> Option<i64> {
        let n = self
            .0
            .bytes()
            .take(max)
            .take_while(u8::is_ascii_digit)
            .count();
        if n < min {
            return None;
        }
        let value = self.0[..n].parse().ok()?;
        self.0 = &self.0[n..];
        Some(value)
    }

    /// The character `c`.
    fn literal(&mut self, c: char) -> Option<()> {
        self.0 = self.0.strip_prefix(c)?;
        Some(())
    }

    /// One or more spaces or `T`s, as a reference puts before its time.
    fn separator(&mut self) -> bool {
        let rest = self.0.trim_start_matches([' ', 'T']);
        let moved = rest.len() < self.0.len();
        self.0 = rest;
        moved
    }

    /// Seconds: one or two digits, then optionally a point and more digits
    /// (`0`, `00`, `0.0`, `5.`).
    fn seconds(&mut self) -> Option<f64> {
        let whole = self
            .0
            .bytes()
            .take(2)
            .take_while(u8::is_ascii_digit)
            .count();
        if whole == 0 {
            return None;
        }
        let mut end = whole;
        if self.0[end..].starts_with('.') {
            end += 1;
            end += self.0[end..].bytes().take_while(u8::is_ascii_digit).count();
        }
        let value = self.0[..end].trim_end_matches('.').parse().ok()?;
        self.0 = &self.0[end..];
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What cftime 1.6.5 makes of each case, as `tools/cf_calendar_oracle.py`
    /// prints it: `(calendar, units, value, date)`, the date `None` where
    /// cftime refuses the case or CF allows no date.
    ///
    /// Two rows follow CF where cftime differs. CF 1.12 §4.4.2 allows no date
    /// before year 1 on `standard` and `julian`, where cftime writes
    /// `-0001-12-31T00:00:00` for `-1 days since 0001-01-01` on both.
    #[rustfmt::skip]
    const CFTIME_ORACLE: &[(&str, &str, f64, Option<&str>)] = &[
        // The mixed calendar's switch: 1582-10-04 is followed by 10-15.
        ("standard", "days since 1582-10-04", 0.0, Some("1582-10-04T00:00:00")),
        ("standard", "days since 1582-10-04", 1.0, Some("1582-10-15T00:00:00")),
        ("standard", "days since 1582-10-15", -1.0, Some("1582-10-04T00:00:00")),
        // NCEP/NCAR's long-term means: time 0 means 0001-01-01 (#1574).
        ("standard", "hours since 1800-01-01", -15_769_752.0, Some("0001-01-01T00:00:00")),
        // Julian leap years before the switch, Gregorian after it.
        ("standard", "days since 1500-02-28", 1.0, Some("1500-02-29T00:00:00")),
        ("standard", "days since 1900-02-28", 1.0, Some("1900-03-01T00:00:00")),
        ("standard", "days since 2000-02-28", 1.0, Some("2000-02-29T00:00:00")),
        // A 29 February is a reference only in a leap year of its rule.
        ("standard", "days since 1500-02-29", 0.0, Some("1500-02-29T00:00:00")),
        ("standard", "days since 1700-02-29", 0.0, None),
        ("standard", "days since 2000-01-01", 360.0, Some("2000-12-26T00:00:00")),
        // CF: no year 0 and nothing before year 1 (cftime: -0001-12-31).
        ("standard", "days since 0001-01-01", -1.0, None),
        // cftime refuses both: year 0, and a day the switch skips.
        ("standard", "days since 0000-01-01", 0.0, None),
        ("standard", "days since 1582-10-10", 0.0, None),
        ("gregorian", "days since 1582-10-04 12:00", 0.5, Some("1582-10-15T00:00:00")),
        ("proleptic_gregorian", "days since 0001-01-01", -1.0, Some("0000-12-31T00:00:00")),
        ("proleptic_gregorian", "days since 0001-01-01", -367.0, Some("-0001-12-31T00:00:00")),
        ("proleptic_gregorian", "days since 1500-02-28", 1.0, Some("1500-03-01T00:00:00")),
        ("proleptic_gregorian", "days since 1582-10-10", 0.0, Some("1582-10-10T00:00:00")),
        ("proleptic_gregorian", "days since 0000-01-01", 59.0, Some("0000-02-29T00:00:00")),
        ("julian", "days since 1900-02-28", 1.0, Some("1900-02-29T00:00:00")),
        ("julian", "days since 2100-02-28", 1.0, Some("2100-02-29T00:00:00")),
        ("julian", "days since 2000-01-01", 360.0, Some("2000-12-26T00:00:00")),
        ("julian", "days since 1582-10-10", 0.0, Some("1582-10-10T00:00:00")),
        // CF: no date before year 1 (cftime: -0001-12-31).
        ("julian", "days since 0001-01-01", -1.0, None),
        ("noleap", "days since 2000-01-01", 59.0, Some("2000-03-01T00:00:00")),
        ("noleap", "days since 2000-01-01", 365.0, Some("2001-01-01T00:00:00")),
        ("noleap", "days since 2000-01-01", 1460.0, Some("2004-01-01T00:00:00")),
        ("365_day", "days since 2000-02-28", 1.0, Some("2000-03-01T00:00:00")),
        ("noleap", "days since 0000-01-01", -1.0, Some("-0001-12-31T00:00:00")),
        ("noleap", "days since 2001-02-29", 0.0, None),
        ("all_leap", "days since 2001-01-01", 59.0, Some("2001-02-29T00:00:00")),
        ("366_day", "days since 2001-01-01", 366.0, Some("2002-01-01T00:00:00")),
        ("all_leap", "days since 1900-02-28", 1.0, Some("1900-02-29T00:00:00")),
        ("all_leap", "days since 0000-01-01", -1.0, Some("-0001-12-31T00:00:00")),
        // The acceptance case of #1033.
        ("360_day", "days since 2000-01-01", 360.0, Some("2001-01-01T00:00:00")),
        ("360_day", "days since 2000-01-01", 58.0, Some("2000-02-29T00:00:00")),
        ("360_day", "days since 2000-01-01", 59.0, Some("2000-02-30T00:00:00")),
        ("360_day", "days since 2000-01-01", 60.0, Some("2000-03-01T00:00:00")),
        ("360_day", "days since 2000-02-30", 0.0, Some("2000-02-30T00:00:00")),
        ("360_day", "days since 2000-02-31", 0.0, None),
        ("360_day", "days since 0000-01-01", -1.0, Some("-0001-12-30T00:00:00")),
        // ERSST v5's units, at its December 1870.
        ("360_day", "minutes since 1870-01-01 00:00", 481_140.0, Some("1870-12-05T03:00:00")),
        ("360_day", "hours since 2000-01-30 18:00", 7.5, Some("2000-02-01T01:30:00")),
        ("NoLeap", "days since 2000-01-01", 59.0, Some("2000-03-01T00:00:00")),
        // Calendars cftime refuses, and Fieldglass does not count.
        ("none", "days since 2000-01-01", 360.0, None),
        ("utc", "days since 2000-01-01", 360.0, None),
    ];

    fn date(calendar: &str, units: &str, value: f64) -> Option<String> {
        let calendar = Calendar::from_attribute(Some(calendar))?;
        Some(
            CfTime::parse(units, calendar)?
                .date_time(value)?
                .to_string(),
        )
    }

    #[test]
    fn every_case_matches_cftime() {
        let mut wrong = Vec::new();
        for &(calendar, units, value, want) in CFTIME_ORACLE {
            let got = date(calendar, units, value);
            if got.as_deref() != want {
                wrong.push(format!(
                    "{calendar} {value} {units}: {got:?}, cftime {want:?}"
                ));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// Every day of 1601 to 2400 on each calendar comes back as the date it
    /// was counted from, so `days_from` and `date_of` are inverses, and every
    /// next day is one later.
    #[test]
    fn counting_a_date_and_back_is_the_same_date() {
        for calendar in [
            Calendar::Standard,
            Calendar::ProlepticGregorian,
            Calendar::Julian,
            Calendar::NoLeap,
            Calendar::AllLeap,
            Calendar::Day360,
        ] {
            let mut previous = None;
            for year in [
                -400, -1, 0, 1, 1500, 1582, 1600, 1700, 1900, 2000, 2100, 2400,
            ] {
                for month in 1..=12 {
                    for day in 1..=31 {
                        if !calendar.is_date(year, month, day) {
                            continue;
                        }
                        let n = calendar.days_from(year, month, day);
                        assert_eq!(calendar.date_of(n), (year, month, day), "{calendar:?}");
                        if let Some((p, last)) = previous
                            && p == year
                        {
                            assert_eq!(n, last + 1, "{calendar:?} {year}-{month}-{day}");
                        }
                        previous = Some((year, n));
                    }
                }
            }
        }
    }

    /// Each calendar's year has its own length, which is its leap rule.
    #[test]
    fn each_year_has_its_calendars_length() {
        let length = |c: Calendar, y: i64| c.days_from(y + 1, 1, 1) - c.days_from(y, 1, 1);
        // The years 1500 and 1900 (century years, leap only on the Julian
        // rule), 2001, and 2000 (leap on both rules).
        let cases = [
            (Calendar::ProlepticGregorian, [365, 365, 365, 366]),
            (Calendar::Julian, [366, 366, 365, 366]),
            // Julian in 1500, Gregorian in 1900.
            (Calendar::Standard, [366, 365, 365, 366]),
            (Calendar::NoLeap, [365; 4]),
            (Calendar::AllLeap, [366; 4]),
            (Calendar::Day360, [360; 4]),
        ];
        for (calendar, want) in cases {
            let got = [1500, 1900, 2001, 2000].map(|y| length(calendar, y));
            assert_eq!(got, want, "{calendar:?}");
        }
        // The switch year is ten days short.
        assert_eq!(length(Calendar::Standard, 1582), 355);
    }

    #[test]
    fn calendar_names_are_read_in_any_case() {
        for (name, calendar) in [
            (None, Some(Calendar::Standard)),
            (Some(""), Some(Calendar::Standard)),
            (Some("  "), Some(Calendar::Standard)),
            (Some(" Gregorian "), Some(Calendar::Standard)),
            (Some("STANDARD"), Some(Calendar::Standard)),
            (
                Some("Proleptic_Gregorian"),
                Some(Calendar::ProlepticGregorian),
            ),
            (Some("julian"), Some(Calendar::Julian)),
            (Some("365_day"), Some(Calendar::NoLeap)),
            (Some("366_DAY"), Some(Calendar::AllLeap)),
            (Some("all_leap"), Some(Calendar::AllLeap)),
            (Some("360_day"), Some(Calendar::Day360)),
            (Some("none"), None),
            (Some("utc"), None),
            (Some("tai"), None),
            (Some("126 kyr B.P."), None),
            (Some("360"), None),
        ] {
            assert_eq!(Calendar::from_attribute(name), calendar, "{name:?}");
        }
    }

    /// The reference is read as the panel reads it (#1028): UDUNITS'
    /// spellings, a zone, and nothing rolled over.
    #[test]
    fn units_are_read_in_udunits_spelling() {
        let at = |units: &str, value: f64| {
            CfTime::parse(units, Calendar::Standard)
                .and_then(|t| t.date_time(value))
                .map(|d| d.to_string())
        };
        let some = |s: &str| Some(s.to_string());
        assert_eq!(
            at("hours since 1900-1-1 00:00:0.0", 6.0),
            some("1900-01-01T06:00:00")
        );
        assert_eq!(
            at("HOURS SINCE 2020-01-01T00:00:00Z", 1.0),
            some("2020-01-01T01:00:00")
        );
        assert_eq!(
            at("seconds since 1970-01-01 00:00:00 UTC", 0.5),
            some("1970-01-01T00:00:00.500")
        );
        assert_eq!(
            at("days since 2000-01-01 +05:30", 0.0),
            some("1999-12-31T18:30:00")
        );
        assert_eq!(
            at("days since 2000-01-01 -6", 0.0),
            some("2000-01-01T06:00:00")
        );
        assert_eq!(
            at("weeks since 2000-01-01", 1.0),
            some("2000-01-08T00:00:00")
        );
        assert_eq!(
            at("  d   since   2000-01-01  ", 1.0),
            some("2000-01-02T00:00:00")
        );
        for refused in [
            "days since 2000-13-01",
            "days since 2000-01-01 00:60",
            "days since 2000-01-01 +123",
            "days since 2000-02-30",
            "days since 20000-01-01",
            "days since whenever",
            "parsecs since 2000-01-01",
            "days 2000-01-01",
            "dayssince 2000-01-01",
            "days since",
            "",
        ] {
            assert_eq!(at(refused, 0.0), None, "{refused:?}");
        }
        for value in [f64::NAN, f64::INFINITY, 1e300] {
            assert_eq!(at("days since 2000-01-01", value), None, "{value}");
        }
        // Past year 9999 there is no four-digit year.
        assert_eq!(at("days since 9999-12-31", 1.0), None);
    }
}
