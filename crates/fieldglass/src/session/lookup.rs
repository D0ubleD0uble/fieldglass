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

use super::{Session, wrong_addressing};
use crate::api::{Addressing, MessageInfo, VariableInfo};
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
/// shows it: `level` is `92500` for a GRIB2 isobaric surface, which states
/// pascals, where eccodes' `level` is `925` in hectopascals; and `short_name`
/// is [`MessageInfo::abbreviation`], which for an NCEP field is wgrib2's
/// `TMP`, where eccodes says `t`.
///
/// | key | compared with |
/// |---|---|
/// | `short_name` | [`MessageInfo::abbreviation`] |
/// | `level_type` | [`MessageInfo::level_type`] |
/// | `level` | [`MessageInfo::level`] |
/// | `step` | [`MessageInfo::forecast_hours`] for a number, [`MessageInfo::forecast`] for any other text |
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
    /// [`MessageInfo::abbreviation`]: `2t`, `TMP`, `WEASD`.
    #[serde(default)]
    pub short_name: Option<KeyCondition>,
    /// The level's surface type, compared with [`MessageInfo::level_type`]:
    /// `Isobaric surface (Pa)`, `Ground or water surface`.
    #[serde(default)]
    pub level_type: Option<KeyCondition>,
    /// The level, compared with [`MessageInfo::level`]: `92500`, `2`,
    /// `Mean sea level`.
    #[serde(default)]
    pub level: Option<KeyCondition>,
    /// The step. A number is compared with [`MessageInfo::forecast_hours`],
    /// the hours to the start of what the message describes, so `0` keeps an
    /// analysis and a `0–6h accum` alike. Any other text is compared with
    /// [`MessageInfo::forecast`], whose wording is for display and can change
    /// in any release, so a filter kept across versions names the hours.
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

    /// Whether `message` meets every condition that is set.
    fn keeps(&self, message: &MessageInfo) -> bool {
        let short_name = Key::text(message.abbreviation.as_deref());
        let level_type = Key::text(message.level_type.as_deref());
        let level = Key {
            text: message.level.as_deref(),
            number: message.level.as_deref().and_then(number),
            stated: message.level.is_some(),
        };
        let step = Key {
            text: message.forecast.as_deref(),
            number: message.forecast_hours.map(f64::from),
            stated: message.forecast_hours.is_some(),
        };
        [
            (self.short_name.as_ref(), short_name),
            (self.level_type.as_ref(), level_type),
            (self.level.as_ref(), level),
            (self.step.as_ref(), step),
        ]
        .into_iter()
        .all(|(condition, key)| condition.is_none_or(|c| c.holds(&key)))
    }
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

    /// Whether `key` meets this condition.
    fn holds(&self, key: &Key<'_>) -> bool {
        match self {
            Self::OneOf(values) => values.iter().any(|v| key.equals(v)),
            Self::NoneOf(values) => !values.iter().any(|v| key.equals(v)),
        }
    }
}

/// What one message states for one key.
struct Key<'a> {
    /// The key as text, as [`MessageInfo`] words it.
    text: Option<&'a str>,
    /// The key as a number, when it has one.
    number: Option<f64>,
    /// Whether the message states the key at all.
    stated: bool,
}

impl<'a> Key<'a> {
    /// A key that is text alone.
    fn text(text: Option<&'a str>) -> Self {
        Self {
            text,
            number: None,
            stated: text.is_some(),
        }
    }

    /// Whether this key's value is `value`, under [`KeyCondition`]'s rules.
    fn equals(&self, value: &str) -> bool {
        if !self.stated && matches!(value, "missing" | "MISSING" | "Missing") {
            return true;
        }
        if self.text == Some(value) {
            return true;
        }
        // `==` on two finite numbers: `number` refuses NaN and the infinities,
        // so neither side can be one.
        #[allow(clippy::float_cmp)]
        match (self.number, number(value)) {
            (Some(have), Some(want)) => have == want,
            _ => false,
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

/// The variable `name` names among `variables`, as [`Session::variable`]
/// finds it (#1071).
///
/// For a host that lists variables without a `Session`, as the Node addon
/// lists a NetCDF file's: the same rule over the same [`VariableInfo`] list.
///
/// # Errors
///
/// [`Error::NoSuchVariable`] when no variable is named `name`, and
/// [`Error::AmbiguousVariable`] when `name` is the last part of more than one
/// variable's path and the whole of none.
pub fn variable_named(variables: &[VariableInfo], name: &str) -> Result<VariableInfo, Error> {
    let wanted = name.strip_prefix('/').unwrap_or(name);
    let path =
        |v: &VariableInfo| -> String { v.name.strip_prefix('/').unwrap_or(&v.name).to_string() };
    // A variable's whole name is that variable, whatever else ends in it: the
    // names a list holds are unique, so `variable(v.name)` is always `v`.
    if let Some(exact) = variables.iter().find(|v| path(v) == wanted) {
        return Ok(exact.clone());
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
    /// (`forecast/t2m`; a leading `/` is optional), or the end of one: its
    /// last part (`t2m`) or any trailing run of its parts. A variable's whole
    /// name always finds it, even when another variable's path ends in it.
    /// The end of a name finds a variable only when one variable ends in it:
    /// when `t2m` is both `analysis/t2m` and `forecast/t2m`, neither is
    /// picked, and the refusal names both. Names are compared exactly, case
    /// and all.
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
