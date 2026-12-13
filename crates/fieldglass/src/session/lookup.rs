//! Finding messages and variables by name (#1071).
//!
//! Two questions a caller asks before it has an index. Of a message stream,
//! which messages are this parameter at this level and step:
//! [`Session::find_messages`], with a [`MessageFilter`] that reads like a
//! `grib_ls -w` where-clause. Of an array dataset, which variable is
//! `t2m`: [`Session::variable`].
//!
//! Neither one guesses. A filter answers with every message it matches, in
//! file order, so a caller sees when a name, level and step do not single out
//! one field: RAP writes `WEASD` at the surface under four step texts, RRFS
//! writes `COLMD` four times at one level and step, once per aerosol, and an
//! ensemble's members can differ in nothing a filter reads. A variable name
//! that could mean more than one variable is refused with the candidates.

use std::collections::HashSet;

use super::{Session, wrong_addressing};
use crate::api::{Addressing, MessageFingerprint, MessageInfo, VariableInfo};
use crate::error::Error;

/// Which messages [`Session::find_messages`] keeps: a `grib_ls -w`
/// where-clause, as data (#1071).
///
/// Each key set is one condition, and a message is kept when it meets every
/// one, as `grib_ls -w shortName=t,level=500` keeps a message that is both. A
/// key left `None` keeps every message. A filter with no key set keeps them
/// all, as `grib_ls` without `-w` lists them all.
///
/// The keys are read from what [`Session::message`] reports, not from
/// eccodes' keys of the same name, so a value is written as a message list
/// shows it, which is not always eccodes' value:
///
/// * a GRIB2 `level` is as the message states it, in the surface's SI unit:
///   `92500` for the 925 hPa isobaric surface, which GRIB2 states in pascals,
///   where eccodes' `level` is `925`. GRIB1 states an isobaric level in
///   hectopascals, so there it is `850`;
/// * a GRIB2 `short_name` is [`MessageInfo::abbreviation`], which is wgrib2's
///   name for every center: `TMP`, where eccodes says `t` or `2t`.
///
/// | key | compared with |
/// |---|---|
/// | `short_name` | [`MessageInfo::abbreviation`] |
/// | `level_type` | [`MessageInfo::level_type`] |
/// | `level` | [`MessageInfo::level`] |
/// | `step` | the hours to the end of the message's period for a number, the period for `a-b`, [`MessageInfo::forecast`] for any other text |
///
/// Text that a table or the display wording supplies can change in any
/// release: a `level_type` such as `Isobaric surface (Pa)`, a `level` that
/// names a surface such as `Mean sea level`, and a `step` compared with
/// [`MessageInfo::forecast`]. A filter meant to work across versions names a
/// short name, a level by its number and a step by its hours.
///
/// How one value is compared is [`KeyCondition`]'s.
///
/// **On the wire** it is a camelCase object, each key optional and an unknown
/// one refused: a misspelt `shortname` dropped silently would keep every
/// message. `{ "shortName": { "oneOf": ["VGRD"] }, "level": { "noneOf":
/// ["10"] } }` is `grib_ls -w shortName=VGRD,level!=10`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename_all = "camelCase"))]
#[non_exhaustive]
pub struct MessageFilter {
    /// The parameter's short name, compared with
    /// [`MessageInfo::abbreviation`]: `2t`, `TMP`, `WEASD`. A GRIB2 message's
    /// is wgrib2's for every center, so ECMWF's 2 m temperature is `TMP`.
    #[serde(default)]
    pub short_name: Option<KeyCondition>,
    /// The level's surface type, compared with [`MessageInfo::level_type`]:
    /// `Isobaric surface (Pa)`, `Ground or water surface`. This is table
    /// wording, which can change in any release.
    #[serde(default)]
    pub level_type: Option<KeyCondition>,
    /// The level, compared with [`MessageInfo::level`]: `92500` (a GRIB2
    /// isobaric level, in pascals), `850` (a GRIB1 one, in hectopascals), `2`,
    /// or the name of a surface such as `Mean sea level`, which is table
    /// wording and can change in any release.
    #[serde(default)]
    pub level: Option<KeyCondition>,
    /// The step, as `grib_ls -w step=` reads it. A number is the hours to the
    /// end of what the message describes: the forecast hour of a field at an
    /// instant, and the end of a statistic's period, so `6` keeps a `0–6h`
    /// accumulation and not a `6–12h` one. `a-b` is eccodes' `stepRange`, the
    /// period from hour `a` to hour `b` exactly, so `0-6` keeps the `0–6h`
    /// accumulation alone. Any other text is compared with
    /// [`MessageInfo::forecast`], whose wording is for display and can change
    /// in any release, so a filter kept across versions names the hours.
    ///
    /// The period is the one eccodes' `endStep` reads. For GRIB2 it is the
    /// time range of templates 4.8 to 4.12 within one run (Code Table 4.11
    /// type 2); a statistic over successive runs at one forecast time, type
    /// 1, has its step at that forecast time. For GRIB1 it is P1 to P2 of
    /// time-range indicators 2 to 5. Every other GRIB1 indicator has its step
    /// where [`MessageInfo::forecast_hours`] puts it, so an analysis
    /// (indicator 1) is at `0` whatever P1 holds, as FM 92 Code Table 5
    /// defines it. A period whose end has no length in hours, a month for
    /// instance, has no number, where eccodes counts a month as 30 days.
    ///
    /// `a-b` is the period this reads, which can differ from eccodes'
    /// `stepRange` text: for a month of 6-hour accumulations, whose `endStep`
    /// is 6, eccodes writes `0-262800`, and `0-6` finds it here.
    #[serde(default)]
    pub step: Option<KeyCondition>,
}

impl MessageFilter {
    /// A filter with no key set, which keeps every message. Set the keys with
    /// [`short_name`](Self::short_name), [`level_type`](Self::level_type),
    /// [`level`](Self::level) and [`step`](Self::step).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// This filter, with its `short_name` condition set.
    #[must_use]
    pub fn short_name(mut self, condition: KeyCondition) -> Self {
        self.short_name = Some(condition);
        self
    }

    /// This filter, with its `level_type` condition set.
    #[must_use]
    pub fn level_type(mut self, condition: KeyCondition) -> Self {
        self.level_type = Some(condition);
        self
    }

    /// This filter, with its `level` condition set.
    #[must_use]
    pub fn level(mut self, condition: KeyCondition) -> Self {
        self.level = Some(condition);
        self
    }

    /// This filter, with its `step` condition set.
    #[must_use]
    pub fn step(mut self, condition: KeyCondition) -> Self {
        self.step = Some(condition);
        self
    }

    /// The conditions that are set, with the wire name of each key.
    fn conditions(&self) -> impl Iterator<Item = (&'static str, &KeyCondition)> {
        [
            ("shortName", self.short_name.as_ref()),
            ("levelType", self.level_type.as_ref()),
            ("level", self.level.as_ref()),
            ("step", self.step.as_ref()),
        ]
        .into_iter()
        .filter_map(|(key, condition)| condition.map(|c| (key, c)))
    }

    /// Refuse a condition that lists no value, or an empty one, as
    /// `grib_ls -w` refuses `level=`: no message states an empty value, so
    /// the condition could only ever keep nothing or keep everything.
    fn check(&self) -> Result<(), Error> {
        for (key, condition) in self.conditions() {
            let values = condition.values();
            if values.is_empty() {
                return Err(Error::invalid_option(format!(
                    "the filter's `{key}` condition lists no values; give at least one"
                )));
            }
            if values.iter().any(String::is_empty) {
                return Err(Error::invalid_option(format!(
                    "the filter's `{key}` condition lists an empty value; every value must \
                     have text"
                )));
            }
        }
        Ok(())
    }

    /// The filter with every value read once, to test many messages with.
    fn compile(&self) -> CompiledFilter<'_> {
        CompiledFilter {
            short_name: self.short_name.as_ref().map(Compiled::new),
            level_type: self.level_type.as_ref().map(Compiled::new),
            level: self.level.as_ref().map(Compiled::new),
            step: self.step.as_ref().map(Compiled::new),
        }
    }
}

/// A [`MessageFilter`] whose values have been read: each one's number,
/// period and missing word, worked out once per filter rather than once per
/// message.
struct CompiledFilter<'f> {
    short_name: Option<Compiled<'f>>,
    level_type: Option<Compiled<'f>>,
    level: Option<Compiled<'f>>,
    step: Option<Compiled<'f>>,
}

impl CompiledFilter<'_> {
    /// Whether `message` meets every condition that is set.
    fn keeps(&self, message: &MessageInfo) -> bool {
        let short_name = Key::text(message.abbreviation.as_deref());
        let level_type = Key::text(message.level_type.as_deref());
        let level = Key {
            text: message.level.as_deref(),
            number: message.level.as_deref().and_then(number),
            period: None,
            stated: message.level.is_some(),
        };
        let (end, period) = step_hours(message);
        let step = Key {
            text: message.forecast.as_deref(),
            number: end,
            period,
            stated: message.forecast_hours.is_some(),
        };
        [
            (&self.short_name, short_name),
            (&self.level_type, level_type),
            (&self.level, level),
            (&self.step, step),
        ]
        .into_iter()
        .all(|(condition, key)| condition.as_ref().is_none_or(|c| c.holds(&key)))
    }
}

/// One condition, with its values read into sets: a message's key is then
/// looked up once in each, so a long list of values costs the same for every
/// message as a short one.
///
/// A key equals the condition's values when it equals any one of them, and
/// it equals a value as text, as a number, as a period, or as `missing`
/// ([`KeyCondition`]). Those are four independent tests, so the union of
/// four sets answers what testing each value in turn would.
struct Compiled<'f> {
    /// `noneOf` rather than `oneOf`.
    negated: bool,
    /// Every value, as text.
    texts: HashSet<&'f str>,
    /// Some value is `missing`, `MISSING` or `Missing`.
    missing: bool,
    /// The values that read as numbers, by [`number_bits`].
    numbers: HashSet<u64>,
    /// The values that read as periods `a-b`, each end by [`number_bits`].
    periods: HashSet<(u64, u64)>,
}

impl<'f> Compiled<'f> {
    fn new(condition: &'f KeyCondition) -> Self {
        let values = condition.values();
        Self {
            negated: matches!(condition, KeyCondition::NoneOf(_)),
            texts: values.iter().map(String::as_str).collect(),
            missing: values
                .iter()
                .any(|v| matches!(v.as_str(), "missing" | "MISSING" | "Missing")),
            numbers: values
                .iter()
                .filter_map(|v| number(v))
                .map(number_bits)
                .collect(),
            periods: values
                .iter()
                .filter_map(|v| period(v))
                .map(|(start, end)| (number_bits(start), number_bits(end)))
                .collect(),
        }
    }

    /// Whether `key` meets this condition.
    fn holds(&self, key: &Key<'_>) -> bool {
        self.equals(key) != self.negated
    }

    /// Whether `key` equals one of the values.
    fn equals(&self, key: &Key<'_>) -> bool {
        (!key.stated && self.missing)
            || key.text.is_some_and(|text| self.texts.contains(text))
            || key
                .number
                .is_some_and(|n| self.numbers.contains(&number_bits(n)))
            || key.period.is_some_and(|(start, end)| {
                self.periods
                    .contains(&(number_bits(start), number_bits(end)))
            })
    }
}

/// A finite number as a set key: its bits, with `-0` read as `0`, so two
/// numbers have one key exactly when `==` holds between them.
fn number_bits(n: f64) -> u64 {
    (n + 0.0).to_bits()
}

/// One condition of a [`MessageFilter`]: the key's value is one of these, or
/// none of them (#1071).
///
/// `grib_ls -w` writes the two as `key=a/b` and `key!=a/b`. A value is
/// compared the way `grib_ls` compares it:
///
/// * as text, exactly, case and all;
/// * as a number when it reads as one and the key has a number, so `10.0`
///   is the level `10` and `6` the step of a message 6 hours out. An integer,
///   a decimal or an exponent reads as a number; `inf` and `NaN` do not;
/// * for `step` alone, as a period when it reads as two numbers joined by
///   `-`, as eccodes' `stepRange` is written: `0-6` is the period from hour 0
///   to hour 6. A field at an instant has no period, and neither has a
///   period that starts where it ends, which eccodes writes as one number;
/// * `missing` (or `MISSING`, or `Missing`) is also a message that states no
///   value for the key: [`MessageInfo`]'s field is `null`. For `step` that is
///   [`MessageInfo::forecast_hours`]. It is still text as well, so `Missing`
///   keeps a level type a table names `Missing`, as eccodes'
///   `typeOfFirstFixedSurface=missing` keeps a surface coded 255.
///
/// A message that states no value for a key never equals a value, so `oneOf`
/// does not keep it and `noneOf` does. eccodes 2.34.1 differs there for a key
/// it computes as a number: it reads a key it cannot get as 0.
///
/// **On the wire** it is an object of one key, `{ "oneOf": [...] }` or
/// `{ "noneOf": [...] }`. Every value is text, numbers included, as on the
/// `grib_ls` command line. A condition with no values, or with an empty one,
/// is refused as `invalid_option`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum KeyCondition {
    /// The key's value is one of these: `key=a/b`.
    OneOf(Vec<String>),
    /// The key's value is none of these: `key!=a/b`.
    NoneOf(Vec<String>),
}

impl KeyCondition {
    /// The key is one of `values`: `key=a/b`.
    #[must_use]
    pub fn one_of<S: Into<String>>(values: impl IntoIterator<Item = S>) -> Self {
        Self::OneOf(values.into_iter().map(Into::into).collect())
    }

    /// The key is none of `values`: `key!=a/b`.
    #[must_use]
    pub fn none_of<S: Into<String>>(values: impl IntoIterator<Item = S>) -> Self {
        Self::NoneOf(values.into_iter().map(Into::into).collect())
    }

    fn values(&self) -> &[String] {
        match self {
            Self::OneOf(values) | Self::NoneOf(values) => values,
        }
    }
}

/// What one message states for one key.
struct Key<'a> {
    /// The key as text, as [`MessageInfo`] words it.
    text: Option<&'a str>,
    /// The key as a number, when it has one.
    number: Option<f64>,
    /// The key as a period from one hour to another, for a step that covers
    /// one.
    period: Option<(f64, f64)>,
    /// Whether the message states the key at all.
    stated: bool,
}

impl<'a> Key<'a> {
    /// A key that is text alone.
    fn text(text: Option<&'a str>) -> Self {
        Self {
            text,
            number: None,
            period: None,
            stated: text.is_some(),
        }
    }
}

/// `text` as a finite number, when the whole of it reads as one.
fn number(text: &str) -> Option<f64> {
    // Rust reads `inf`, `infinity` and `NaN` as numbers, which `strtod` would
    // too; no message states a level of NaN, and a value that never equals
    // anything is no help, so those stay text.
    text.parse::<f64>().ok().filter(|n| n.is_finite())
}

/// `text` as a period `a-b` of two numbers, as eccodes writes `stepRange`.
/// The `-` that joins them is the first one after the first character, so
/// the start may be negative.
fn period(text: &str) -> Option<(f64, f64)> {
    let at = text.get(1..)?.find('-')? + 1;
    Some((number(&text[..at])?, number(&text[at + 1..])?))
}

/// A message's step as `step` compares it: the hours to its end, and the
/// period it covers, `None` for a field at an instant. The rule is eccodes'
/// `endStep`, described at [`MessageFilter::step`].
fn step_hours(message: &MessageInfo) -> (Option<f64>, Option<(f64, f64)>) {
    match statistical_period(&message.fingerprint) {
        Period::Instant => (message.forecast_hours.map(f64::from), None),
        Period::NoHours => (None, None),
        Period::Hours(start, end) => (Some(end), (start != end).then_some((start, end))),
    }
}

/// What a message's statistic covers, as [`statistical_period`] reads it.
enum Period {
    /// A field at an instant, or a statistic whose step is its forecast time.
    Instant,
    /// A period whose ends have no length in hours, or that names no period
    /// within a run.
    NoHours,
    /// From one hour to another, from the reference time.
    Hours(f64, f64),
}

/// The period a message's statistic covers, as eccodes' `endStep` reads it.
fn statistical_period(fingerprint: &MessageFingerprint) -> Period {
    let hours =
        |ends: Option<(f64, f64)>| ends.map_or(Period::NoHours, |(s, e)| Period::Hours(s, e));
    match fingerprint {
        MessageFingerprint::Grib1 {
            time_unit,
            p1,
            p2,
            time_range,
            ..
        } => {
            if !matches!(time_range, 2..=5) {
                return Period::Instant;
            }
            let unit = grib1_unit_seconds(*time_unit);
            hours(hours_between(
                unit,
                i64::from(*p1),
                unit,
                i64::from(*p2),
                false,
            ))
        }
        MessageFingerprint::Grib2 {
            forecast_time_unit,
            forecast_time,
            statistics,
            ..
        } => {
            // eccodes' `endStep` (G2EndStep.cc): one range adds its length
            // unless it moves the reference time (GRIB-488); of two, the first
            // that moves the forecast time is the period, and with none of
            // them it has no end.
            let range = match statistics.as_slice() {
                [] => return Period::Instant,
                [one] if one.increment_type == Some(1) => return Period::Instant,
                [one] => Some(one),
                several => several.iter().find(|s| s.increment_type == Some(2)),
            };
            hours(range.and_then(|range| {
                hours_between(
                    grib2_unit_seconds((*forecast_time_unit)?),
                    (*forecast_time)?,
                    grib2_unit_seconds(range.length_unit),
                    i64::from(range.length),
                    true,
                )
            }))
        }
    }
}

/// A start and an end in hours from the reference time: the start `start`
/// units of `start_unit` seconds, and the end `end` units of `end_unit`
/// seconds, counted from the start when `end_after_start`. A count of 0 is no
/// time in any unit; any other count of a unit with no length in seconds has
/// no hours.
fn hours_between(
    start_unit: Option<i64>,
    start: i64,
    end_unit: Option<i64>,
    end: i64,
    end_after_start: bool,
) -> Option<(f64, f64)> {
    let seconds = |unit: Option<i64>, count: i64| match count {
        0 => Some(0),
        _ => count.checked_mul(unit?),
    };
    let start = seconds(start_unit, start)?;
    let mut end = seconds(end_unit, end)?;
    if end_after_start {
        end = start.checked_add(end)?;
    }
    // Exact for any period a message states: §4 counts in 32 bits, and a
    // 32-bit count of a unit no longer than a day is far inside 2^53 seconds.
    #[allow(clippy::cast_precision_loss)]
    Some((start as f64 / 3_600.0, end as f64 / 3_600.0))
}

/// One GRIB1 time unit (ON388 Table 4) in seconds. No GRIB1 message exists
/// without the `grib1` feature, so without it nothing asks.
fn grib1_unit_seconds(unit: u8) -> Option<i64> {
    #[cfg(feature = "grib1")]
    return fieldglass_grib1::time_range_unit_seconds(unit);
    #[cfg(not(feature = "grib1"))]
    {
        let _ = unit;
        None
    }
}

/// One GRIB2 time unit (Code Table 4.4) in seconds, as
/// [`grib1_unit_seconds`] is for GRIB1.
fn grib2_unit_seconds(unit: u8) -> Option<i64> {
    #[cfg(feature = "grib2")]
    return fieldglass_grib2::time_range_unit_seconds(unit);
    #[cfg(not(feature = "grib2"))]
    {
        let _ = unit;
        None
    }
}

/// The variable `name` names among `variables`, as [`Session::variable`]
/// finds it (#1071).
///
/// Not advertised API: it exists for a host that lists variables without a
/// `Session`, as the Node addon lists a NetCDF file's, so that it finds one
/// by the same rule over the same [`VariableInfo`] list.
///
/// # Errors
///
/// [`Error::NoSuchVariable`] when no variable is named `name`, and
/// [`Error::AmbiguousVariable`] when `name` is the last part of more than one
/// variable's path and the whole of none.
#[doc(hidden)]
pub fn variable_named(variables: &[VariableInfo], name: &str) -> Result<VariableInfo, Error> {
    // A leading `/` is the root: `/t2m` is a `t2m` at the root and nothing
    // else, as a path from the root names one array in HDF5 and Zarr.
    let (wanted, anchored) = match name.strip_prefix('/') {
        Some(rest) => (rest, true),
        None => (name, false),
    };
    let path =
        |v: &VariableInfo| -> String { v.name.strip_prefix('/').unwrap_or(&v.name).to_string() };
    // A variable's whole name is that variable, whatever else ends in it: the
    // names a list holds are unique, so `variable(v.name)` is always `v`.
    if let Some(exact) = variables.iter().find(|v| path(v) == wanted) {
        return Ok(exact.clone());
    }
    if anchored {
        return Err(Error::no_such_variable(name));
    }
    let suffix = format!("/{wanted}");
    let mut matches = variables
        .iter()
        .filter(|v| !wanted.is_empty() && path(v).ends_with(&suffix));
    match (matches.next(), matches.next()) {
        (None, _) => Err(Error::no_such_variable(name)),
        (Some(one), None) => Ok(one.clone()),
        (Some(first), Some(second)) => {
            let candidates = [first, second]
                .into_iter()
                .chain(matches)
                .map(|v| v.name.clone())
                .collect();
            Err(Error::ambiguous_variable(name, candidates))
        }
    }
}

impl Session {
    /// The messages `filter` keeps, by index, in file order (#1071).
    ///
    /// Every message it keeps, never one picked from several: when a short
    /// name, level and step do not single out one field, the caller sees all
    /// of them. An ensemble's members, a probability field's thresholds and a
    /// chemistry field's constituents can differ in nothing a filter reads,
    /// and each is its own entry here. Empty when nothing matches. See
    /// [`MessageFilter`] for what each key is compared with.
    ///
    /// Reads each message's metadata as [`Session::message`] does, and
    /// decodes nothing.
    ///
    /// # Errors
    ///
    /// [`Error::WrongAddressing`] for an array dataset, which holds variables:
    /// call [`Session::variable`]. [`Error::InvalidOption`] for a condition
    /// that lists no values, or an empty one.
    pub fn find_messages(&self, filter: &MessageFilter) -> Result<Vec<u32>, Error> {
        if self.addressing() == Addressing::Variables {
            return Err(wrong_addressing(
                Addressing::Variables,
                "find_messages",
                "variable",
            ));
        }
        filter.check()?;
        let filter = filter.compile();
        let mut kept = Vec::new();
        for index in 0..self.count() {
            if filter.keeps(&self.message_called(index, "find_messages")?) {
                kept.push(index);
            }
        }
        Ok(kept)
    }

    /// The variable called `name`, as [`Session::variables`] lists it (#1071).
    ///
    /// `name` is a variable's whole name, path-qualified for a nested group
    /// (`forecast/t2m`), or the end of one: its last part (`t2m`) or any
    /// trailing run of its parts. A variable's whole name always finds it,
    /// even when another variable's path ends in it. The end of a name finds
    /// a variable only when one variable ends in it: when `t2m` is both
    /// `analysis/t2m` and `forecast/t2m`, neither is picked, and the refusal
    /// names both. A name that starts with `/` is a path from the root and
    /// never the end of a longer one: `/t2m` is a `t2m` at the root and not
    /// `forecast/t2m`, and `/forecast/t2m` is `forecast/t2m`. Names are
    /// compared exactly, case and all.
    ///
    /// Only the variables [`Session::variables`] lists are found: a
    /// coordinate, or an array of fewer than two dimensions, is not one.
    ///
    /// # Errors
    ///
    /// [`Error::NoSuchVariable`] when no variable is called `name`,
    /// [`Error::AmbiguousVariable`] when its end names several and its whole
    /// names none, and [`Error::WrongAddressing`] for a message stream: call
    /// [`Session::find_messages`].
    pub fn variable(&self, name: &str) -> Result<VariableInfo, Error> {
        if self.addressing() == Addressing::Messages {
            return Err(wrong_addressing(
                Addressing::Messages,
                "variable",
                "find_messages",
            ));
        }
        variable_named(&self.variables(), name)
    }
}

#[cfg(test)]
mod tests {
    use super::{number, period};

    /// A period is two numbers joined by the first `-` after the first
    /// character, so a start before the reference time reads; nothing that
    /// reads as a number also reads as a period.
    #[test]
    fn a_period_is_two_numbers_and_may_start_negative() {
        assert_eq!(period("0-6"), Some((0.0, 6.0)));
        assert_eq!(period("-6-0"), Some((-6.0, 0.0)));
        assert_eq!(period("1.5-3"), Some((1.5, 3.0)));
        assert_eq!(period("0--6"), Some((0.0, -6.0)));
        for text in ["6", "-6", "1e-5", "0-", "a-b", "0-6h", "-", ""] {
            assert_eq!(period(text), None, "{text:?}");
        }
        for text in ["6", "-6", "1e-5", "6.0"] {
            assert!(number(text).is_some(), "{text}");
        }
    }
}
