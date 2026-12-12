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
//! The rules follow CF 1.12 §4.4.1 and §4.4.2 (1.13 §4.4.3 says the same).
//! cftime, the Python library CF's own tools use, is the oracle: its dates
//! are committed as `tests/fixtures/cf_calendar_oracle.json`, written by
//! `tools/cf_calendar_oracle.py`, and the tests below compare against them.
//! Where cftime differs from CF, this follows CF, and the fixture lists each
//! such row with what cftime gives and why:
//!
//! - On `standard` and `julian`, negative years are invalid, and year 0
//!   marks a climatology, a use CF deprecates. So a time that falls before
//!   year 1 there has no date, and a reference in year 0 or earlier is
//!   refused, where cftime writes such a date with a negative year (and reads
//!   a negative reference year on `standard`).
//! - A zone offset is read in all four of CF's forms (`-6`, `5:30`, `0530`,
//!   `530`, each with an optional sign), where cftime ignores `-6`, `+5:30`
//!   and `530` and reads `+530` as 530 hours. A zone's minute of 60 or more,
//!   or an offset past 14:00, is refused, where cftime ignores the zone or
//!   reads it as given.
//!
//! Where CF is silent, UDUNITS-2, whose grammar CF's units follow, decides:
//! an hour is 0 to 23 (`ut_check_clock`), so `24:00:00` is refused, as
//! cftime refuses it too, and a zone offset is at most 14:00
//! (`check_tz_range`).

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

    /// Whether the calendar has a year 0, the year before year 1, and the
    /// negative years before it. On `standard` and `julian` CF makes negative
    /// years invalid, and year 0 marks a climatology, a use it deprecates
    /// (CF 1.12 §4.4.2), so neither is a date there.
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
    /// are not on it or on [`Calendar::Julian`]: negative years are invalid
    /// there, and year 0 marks a deprecated climatology, so it is not dated.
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
/// Its `Display` is `YYYY-MM-DDTHH:MM:SS`, the year always in four digits,
/// with `.mmm` (three digits) after the seconds only when the time is off a
/// whole second, and a `-` before a year below 0: `2000-02-30T00:00:00` on
/// `360_day`, `-0001-12-31T00:00:00` on `proleptic_gregorian`,
/// `1970-01-01T00:00:00.500`.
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
/// any letter case. The reference is a date of a one to four digit year,
/// optionally signed, and one or two digit month and day (`1900-1-1`,
/// `-100-01-01`), then optionally a time after a space or `T` (`00:00`,
/// `00:00:00`, `00:00:0.0`), then optionally a zone. The zone is `Z`, `UTC`
/// or `GMT`, or an offset in one of CF 1.12 §4.4.1's four forms, each
/// optionally signed: the hour alone (`-6`, `+11`), hour and minute
/// (`5:30`, `-06:00`), four digits (`0530`) or three (`530`), of at most
/// 14:00 either way, as UDUNITS-2 allows. An offset with no sign must
/// follow a time and a space.
///
/// A reference that is not a date of the calendar is refused: 2001-02-29 on
/// `noleap`, 2000-02-31 on `360_day`, 1582-10-10 on `standard`, and on
/// `standard` or `julian` any day of year 0 or earlier (negative years are
/// invalid there; year 0 marks a deprecated climatology, so it is not
/// dated). So is a field out of range, rather than rolled over into the next
/// one: a month of 13, an hour past 23 (`24:00:00` too, as UDUNITS-2 and
/// cftime refuse it), a minute of 60, or a second of 60 (CF 1.13 §4.4.3
/// allows that only on `utc`, which is not counted).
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
        let year = text.sign() * text.digits(1, 4)?;
        text.literal('-')?;
        let month = text.digits(1, 2)?;
        text.literal('-')?;
        let day = text.digits(1, 2)?;
        let mut clock_ms = 0i64;
        let mut timed = false;
        // A time after a space or `T`; without one, what follows is a zone.
        let mut clock = text;
        if clock.separator()
            && let Some(hour) = clock.digits(1, 2)
            && clock.literal(':').is_some()
        {
            let minute = clock.digits(1, 2)?;
            let mut seconds = 0.0;
            if clock.0.starts_with(':') {
                clock.literal(':')?;
                // Digits and a point only, so never negative or NaN.
                seconds = clock.seconds()?;
            }
            // Nothing rolls over into the next minute, hour or day; an hour
            // is 0 to 23, as UDUNITS-2 reads one, so 24:00:00 is refused.
            if hour > 23 || minute > 59 || seconds >= 60.0 {
                return None;
            }
            // Under 60 s, so the cast is exact to the millisecond.
            #[allow(clippy::cast_possible_truncation)]
            let ms = (seconds * 1000.0).round() as i64;
            clock_ms = (hour * 60 + minute) * 60_000 + ms;
            text = clock;
            timed = true;
        }
        let offset_ms = zone_offset_ms(text.0, timed)?;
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

/// The milliseconds the zone in `rest`, what follows a reference's date and
/// time, is ahead of UTC. Nothing, `Z`, `UTC` or `GMT` (any case) are 0. An
/// offset is one of CF 1.12 §4.4.1's four forms, each optionally signed: the
/// hour alone of one or two digits (`-6`, `+11`), hour and minute of one or
/// two digits each (`5:30`, `-06:00`), four digits (`0530`), or three, the
/// first the hour (`530`). One with no sign must follow a time (`timed`) and
/// a space, so it is never a date's stray digits. A minute past 59, an
/// offset past 14:00 (UDUNITS-2's `check_tz_range`), or anything else, is
/// `None`.
fn zone_offset_ms(rest: &str, timed: bool) -> Option<i64> {
    let zone = rest.trim();
    if zone.is_empty() || ["z", "utc", "gmt"].contains(&zone.to_ascii_lowercase().as_str()) {
        return Some(0);
    }
    let (sign, digits) = match zone.as_bytes().first()? {
        b'+' => (1, &zone[1..]),
        b'-' => (-1, &zone[1..]),
        _ if timed && rest.starts_with(char::is_whitespace) => (1, zone),
        _ => return None,
    };
    let number = |s: &str, widths: std::ops::RangeInclusive<usize>| {
        (widths.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<i64>().ok())
            .flatten()
    };
    let (hours, minutes) = match digits.split_once(':') {
        Some((h, m)) => (number(h, 1..=2)?, number(m, 1..=2)?),
        None => match digits.len() {
            1 | 2 => (number(digits, 1..=2)?, 0),
            3 => (number(&digits[..1], 1..=1)?, number(&digits[1..], 2..=2)?),
            4 => (number(&digits[..2], 2..=2)?, number(&digits[2..], 2..=2)?),
            _ => return None,
        },
    };
    if minutes > 59 || hours * 60 + minutes > 14 * 60 {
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

    /// A sign, `-1` for `-` and `1` for `+` or none.
    fn sign(&mut self) -> i64 {
        if let Some(rest) = self.0.strip_prefix('-') {
            self.0 = rest;
            -1
        } else {
            self.0 = self.0.strip_prefix('+').unwrap_or(self.0);
            1
        }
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

    /// cftime's dates, as `tools/cf_calendar_oracle.py` writes them: hand
    /// picked edges (the 1582 switch, year 0 and negative years, 29 and 30
    /// February, each calendar's leap rule, every zone form, an hour of 24, the end of a
    /// day) and a few hundred random cases over every calendar. A row where
    /// cftime differs from CF gives what cftime writes as `cftime`, and why
    /// as `why`; its `date` is CF's.
    const ORACLE: &str = include_str!("../../tests/fixtures/cf_calendar_oracle.json");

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
        let oracle: serde_json::Value = serde_json::from_str(ORACLE).expect("the oracle is JSON");
        let cases = oracle["cases"].as_array().expect("cases");
        assert!(cases.len() > 300, "{} cases", cases.len());
        let mut wrong = Vec::new();
        for case in cases {
            let calendar = case["calendar"].as_str().expect("calendar");
            let units = case["units"].as_str().expect("units");
            let value = case["value"].as_f64().expect("value");
            let want = case["date"].as_str();
            let got = date(calendar, units, value);
            if got.as_deref() != want {
                wrong.push(format!(
                    "{calendar} {value} {units}: {got:?}, want {want:?}"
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
        // CF 1.12 section 4.4.1's four zone forms, signed or not.
        for (units, want) in [
            (
                "hours since 1992-10-8 15:15:42.5 -6:00",
                "1992-10-08T21:15:42.500",
            ),
            ("hours since 2000-01-01 00:00 +5:30", "1999-12-31T18:30:00"),
            ("hours since 2000-01-01 00:00 5:30", "1999-12-31T18:30:00"),
            ("hours since 2000-01-01 00:00 530", "1999-12-31T18:30:00"),
            ("hours since 2000-01-01 00:00 -530", "2000-01-01T05:30:00"),
            ("hours since 2000-01-01 00:00 0530", "1999-12-31T18:30:00"),
            ("hours since 2000-01-01 00:00 11", "1999-12-31T13:00:00"),
            (
                "hours since 2000-01-01 00:00:00-06:00",
                "2000-01-01T06:00:00",
            ),
            ("hours since 2000-01-01 00:00 +14:00", "1999-12-31T10:00:00"),
            ("hours since 2000-01-01 00:00 -1400", "2000-01-01T14:00:00"),
            (
                "hours since 2000-01-01 23:59:59.5",
                "2000-01-01T23:59:59.500",
            ),
        ] {
            assert_eq!(at(units, 0.0), some(want), "{units:?}");
        }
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
            "days since 2000-01-01 +12345",
            "days since 2000-01-01 +5:60",
            "days since 2000-01-01 +5:",
            "days since 2000-01-01 +:30",
            "days since 2000-01-01 0530",
            "days since 2000-01-01 00:00:00530",
            "hours since 2000-01-01 24:30",
            "hours since 2000-01-01 24:00:01",
            "hours since 2000-01-01 24:00:00",
            "hours since 2000-01-01 24:00",
            "hours since 2000-01-01 00:00 +14:01",
            "hours since 2000-01-01 00:00 +99",
            "hours since 2000-01-01 00:00 45",
            "hours since 2000-01-01 25:00",
            "hours since 2000-01-01 23:59:60",
            "hours since 2000-01-01 23:60",
            "days since -100-01-01",
            "days since 0-1-1",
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
        // A negative reference year is read where the calendar has one.
        let on = |units: &str, calendar: Calendar, value: f64| {
            CfTime::parse(units, calendar)
                .and_then(|t| t.date_time(value))
                .map(|d| d.to_string())
        };
        assert_eq!(
            on("days since -100-01-01", Calendar::ProlepticGregorian, 400.0),
            some("-0099-02-05T00:00:00")
        );
        assert_eq!(
            on("days since +2000-01-01", Calendar::Day360, 360.0),
            some("2001-01-01T00:00:00")
        );
        assert_eq!(on("days since -100-01-01", Calendar::Julian, 0.0), None);
    }
}
