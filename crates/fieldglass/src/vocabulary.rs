//! How an option a host sends as a string becomes a typed choice (#1075).
//!
//! Every such option is one of a short list of names, and a name outside the
//! list is refused with the nearest one suggested
//! ([`fieldglass_core::UnknownName`]), never read as the default. This module
//! holds the two halves of that rule that the option types share: the macro
//! that gives this crate's own enums their names, and the serde readers an
//! option struct's fields are read through, which word a refusal with the
//! nearest name where a derived `Deserialize` says only "unknown variant".

/// Give an option enum of this crate its wire names: `ALL`, `as_str`, and
/// `FromStr` refusing any other name with an `UnknownName`.
///
/// An enum that is a field of a wire type derives `Serialize`, `Deserialize`
/// and `JsonSchema` itself, with `rename_all = "snake_case"`, and
/// `every_option_name_round_trips` holds those names to the ones given here.
/// A field of an option struct is read through [`named`] and its siblings
/// rather than the derive, so a host's typo is answered with the nearest
/// name. `ReadB` and `CsvFormat` are not fields of a wire type: a host passes
/// each as a string of its own, read through `FromStr` alone, so they derive
/// none of the three.
///
/// `ALL` is a slice, so a variant added later does not change its type.
/// `ALL` and `as_str` are on every build; `FromStr` needs `render` or
/// `analysis`, the features that carry `UnknownName`.
macro_rules! option_vocabulary {
    ($ty:ident, $what:literal, [$($variant:ident => $name:literal),+ $(,)?]) => {
        impl $ty {
            /// Every value, in the order a picker lists them.
            pub const ALL: &'static [$ty] = &[$($ty::$variant),+];

            /// The name a host sends for this value.
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $($ty::$variant => $name),+
                }
            }
        }

        // `ALL` stays a slice: a count in its type would make a new variant a
        // breaking change (#2082). The bound is on the exact type, so an array,
        // which `&[T]` would accept by coercion, fails to compile.
        const _: () = {
            trait Slice {}
            impl<E> Slice for &'static [E] {}
            const fn pin<S: Slice + Copy>(_: S) {}
            pin($ty::ALL);
        };

        #[cfg(any(feature = "render", feature = "analysis"))]
        impl std::str::FromStr for $ty {
            type Err = fieldglass_core::UnknownName;

            /// The value an [`as_str`](Self::as_str) name names, exactly; any
            /// other name is refused with the nearest one suggested.
            fn from_str(name: &str) -> Result<Self, Self::Err> {
                Self::ALL
                    .iter()
                    .copied()
                    .find(|v| v.as_str() == name)
                    .ok_or_else(|| {
                        fieldglass_core::UnknownName::new(
                            $what,
                            name,
                            &Self::ALL.iter().map(|v| v.as_str()).collect::<Vec<_>>(),
                        )
                    })
            }
        }
    };
}

pub(crate) use option_vocabulary;

/// Chainable `with_*` setters for an option struct's public fields
/// (create-set-call, #1075): `Options::default().with_x(..).with_y(..)`.
///
/// Each takes the field's value, and an `Option` field, marked `Some` here,
/// takes the value it holds, so `with_range_min(2.0)` sets `Some(2.0)`. A
/// field left alone keeps what the constructor gave it.
macro_rules! with_setters {
    ($ty:ident { $($wrap:ident $field:ident: $value:ty => $setter:ident),+ $(,)? }) => {
        impl $ty {
            $(
                #[doc = concat!(
                    "These options with [`", stringify!($field), "`](Self::",
                    stringify!($field), ") set to `value`."
                )]
                #[must_use]
                pub fn $setter(mut self, value: $value) -> Self {
                    self.$field = crate::vocabulary::with_setters!(@wrap $wrap value);
                    self
                }
            )+
        }
    };
    (@wrap Some $value:ident) => { Some($value) };
    (@wrap Set $value:ident) => { $value };
}

pub(crate) use with_setters;

/// Read a `core` vocabulary (`ScaleMode`, `Resampling`) from its name, so a
/// misspelt one is refused with the nearest suggested rather than with serde's
/// bare "unknown variant". A `null` or absent key is the type's default.
#[cfg(any(feature = "render", feature = "analysis"))]
pub(crate) fn named_or_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + std::str::FromStr<Err = fieldglass_core::UnknownName>,
{
    use serde::Deserialize as _;
    match Option::<String>::deserialize(d)? {
        None => Ok(T::default()),
        Some(name) => name.parse().map_err(serde::de::Error::custom),
    }
}

/// As [`named_or_default`] for `Resampling`, which has no default of its
/// own: a warp's is bilinear.
#[cfg(feature = "render")]
pub(crate) fn named_or_bilinear<'de, D>(d: D) -> Result<fieldglass_core::warp::Resampling, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize as _;
    match Option::<String>::deserialize(d)? {
        None => Ok(fieldglass_core::warp::Resampling::Bilinear),
        Some(name) => name.parse().map_err(serde::de::Error::custom),
    }
}

/// As [`named_or_default`], for a key whose absence is `None`.
#[cfg(feature = "render")]
pub(crate) fn named_opt<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: std::str::FromStr<Err = fieldglass_core::UnknownName>,
{
    use serde::Deserialize as _;
    Option::<String>::deserialize(d)?
        .map(|name| name.parse().map_err(serde::de::Error::custom))
        .transpose()
}

/// As [`named_or_default`], for a key that has to be given.
#[cfg(feature = "render")]
pub(crate) fn named<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: std::str::FromStr<Err = fieldglass_core::UnknownName>,
{
    use serde::Deserialize as _;
    let name = String::deserialize(d)?;
    name.parse().map_err(serde::de::Error::custom)
}

/// The schema of `core`'s `ScaleMode`, as a named definition, for a field
/// that may also be `null`.
#[cfg(all(feature = "schema", any(feature = "render", feature = "analysis")))]
pub(crate) fn scale_mode_or_null(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    or_null(generator.subschema_for::<ScaleModeSchema>())
}

/// The schema of `core`'s `Resampling`, as a named definition.
#[cfg(all(feature = "schema", feature = "render"))]
pub(crate) fn resampling(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    generator.subschema_for::<ResamplingSchema>()
}

/// As [`resampling`], for a field that may also be `null`.
#[cfg(all(feature = "schema", feature = "render"))]
pub(crate) fn resampling_or_null(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    or_null(generator.subschema_for::<ResamplingSchema>())
}

#[cfg(all(feature = "schema", any(feature = "render", feature = "analysis")))]
fn or_null(schema: schemars::Schema) -> schemars::Schema {
    schemars::json_schema!({ "anyOf": [schema, { "type": "null" }] })
}

/// `core`'s `ScaleMode` as a schema consumer sees it. `core` cannot derive
/// `JsonSchema`, so the names are restated here, and
/// `the_restated_vocabularies_match_core` holds them to `ScaleMode::ALL`.
#[cfg(all(feature = "schema", any(feature = "render", feature = "analysis")))]
#[derive(schemars::JsonSchema)]
#[schemars(rename = "ScaleMode")]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)] // Only its schema is read.
enum ScaleModeSchema {
    /// Color position is the value's position in the range.
    Linear,
    /// Color position is `log10(value)`'s position in the range; a
    /// non-positive value paints as missing.
    Log10,
}

/// `core`'s `Resampling` as a schema consumer sees it, restated for the
/// reason [`ScaleModeSchema`] is.
#[cfg(all(feature = "schema", feature = "render"))]
#[derive(schemars::JsonSchema)]
#[schemars(rename = "Resampling")]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)] // Only its schema is read.
enum ResamplingSchema {
    /// Take the nearest source cell's value unchanged.
    Nearest,
    /// Blend the four surrounding cells. A grid that is a list of cell
    /// centers is drawn nearest whatever this says.
    Bilinear,
}

/// The schema of `core`'s `Severity`, as a named definition.
#[cfg(feature = "schema")]
pub(crate) fn severity(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    generator.subschema_for::<SeveritySchema>()
}

/// The schema of `core`'s `ReaderAction`, as a named definition.
#[cfg(feature = "schema")]
pub(crate) fn reader_action(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    generator.subschema_for::<ReaderActionSchema>()
}

// `core`'s `Severity` as a schema consumer sees it, restated for the reason
// `ScaleModeSchema` is, and held to `Severity::ALL` by
// `the_restated_finding_vocabularies_match_core`. Its doc is what a host
// reads.
/// How bad a finding is: what the reader's action implies.
#[cfg(feature = "schema")]
#[derive(schemars::JsonSchema)]
#[schemars(rename = "Severity")]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)] // Only its schema is read.
enum SeveritySchema {
    /// The reader refused what the finding is about: the file, a message, an
    /// array. Nothing of it was read.
    Fatal,
    /// The input was wrong and the reader read it anyway, by changing or
    /// leaving out part of it. What was read is not exactly what the file
    /// says.
    Repaired,
    /// The input breaks a rule but was read as written.
    Suspicious,
}

// `core`'s `ReaderAction`, restated as `SeveritySchema` is.
/// What a reader did about a finding.
#[cfg(feature = "schema")]
#[derive(schemars::JsonSchema)]
#[schemars(rename = "ReaderAction")]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)] // Only its schema is read.
enum ReaderActionSchema {
    /// Refused it, with an error.
    Refused,
    /// Read it with a value it worked out in place of the one the file has.
    Repaired,
    /// Read past it: a value, a tag or the rest of a chain left out.
    Ignored,
    /// Read it as written.
    ReadAsWritten,
}

#[cfg(all(test, feature = "schema"))]
mod finding_tests {
    use super::*;

    /// The names a schema enum lists, in order.
    fn names<T: schemars::JsonSchema>() -> Vec<String> {
        let schema = schemars::SchemaGenerator::default().root_schema_for::<T>();
        let json = serde_json::to_value(&schema).expect("a schema is JSON");
        let members = json["oneOf"]
            .as_array()
            .or_else(|| json["enum"].as_array())
            .expect("an enum schema")
            .clone();
        members
            .iter()
            .map(|m| {
                m.as_str()
                    .or_else(|| m["const"].as_str())
                    .or_else(|| m["enum"][0].as_str())
                    .expect("a name")
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn the_restated_finding_vocabularies_match_core() {
        let severities: Vec<String> = fieldglass_core::Severity::ALL
            .iter()
            .map(|s| s.name().to_string())
            .collect();
        assert_eq!(names::<SeveritySchema>(), severities);
        let actions: Vec<String> = fieldglass_core::ReaderAction::ALL
            .iter()
            .map(|a| a.name().to_string())
            .collect();
        assert_eq!(names::<ReaderActionSchema>(), actions);
        // And the names are what serde writes.
        for a in fieldglass_core::ReaderAction::ALL {
            assert_eq!(serde_json::to_value(a).unwrap(), a.name());
        }
        for s in fieldglass_core::Severity::ALL {
            assert_eq!(serde_json::to_value(s).unwrap(), s.name());
        }
    }
}

#[cfg(all(
    test,
    feature = "schema",
    any(feature = "render", feature = "analysis")
))]
mod tests {
    use super::*;

    /// The names a schema enum lists, in order.
    fn names<T: schemars::JsonSchema>() -> Vec<String> {
        let schema = schemars::SchemaGenerator::default().root_schema_for::<T>();
        let json = serde_json::to_value(&schema).expect("a schema is JSON");
        let members = json["oneOf"]
            .as_array()
            .or_else(|| json["enum"].as_array())
            .expect("an enum schema")
            .clone();
        members
            .iter()
            .map(|m| {
                m.get("const")
                    .or(Some(m))
                    .and_then(|v| v.as_str())
                    .expect("a string name")
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn the_restated_vocabularies_match_core() {
        let scales: Vec<String> = fieldglass_core::ScaleMode::ALL
            .iter()
            .map(|s| s.as_str().to_string())
            .collect();
        assert_eq!(names::<ScaleModeSchema>(), scales);
        #[cfg(feature = "render")]
        {
            let methods: Vec<String> = fieldglass_core::warp::Resampling::ALL
                .iter()
                .map(|r| r.as_str().to_string())
                .collect();
            assert_eq!(names::<ResamplingSchema>(), methods);
        }
    }
}
