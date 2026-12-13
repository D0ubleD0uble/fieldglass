//! eccodes' `typeOfLevel` names, for [`MessageFilter`](super::MessageFilter)'s
//! `typeOfLevel` key (#2053).
//!
//! eccodes names a message's surface with a concept: a list of entries, each
//! a name and the key values a message must have to take it. The entries are
//! eccodes' own, generated into [`table`] by `tools/gen_type_of_level.py` from
//! the 2.34.1 definitions; this module evaluates them by eccodes' rule
//! (`grib_accessor_class_concept`'s `concept_evaluate`):
//!
//! * a center's local file is read first and the master file after it, as one
//!   list;
//! * an entry matches when every one of its conditions holds, and the match
//!   with the most conditions wins; of several with as many, the last in the
//!   list, so a master entry beats a local one it ties with;
//! * with no match a GRIB2 surface is `unknown`. A GRIB1 one first asks the
//!   same of ECMWF's local file and the master (eccodes' `typeOfLevelECMF`),
//!   then is `unknown`.
//!
//! `tests/fixtures/type_of_level.eccodes.ref.json` holds eccodes' answer for
//! every surface type at several centers, and the test below holds this
//! module to it.

#[path = "type_of_level_table.rs"]
#[rustfmt::skip]
mod table;

pub(super) use table::NAMES;

/// One condition of a concept entry: a key and the value it must have. `None`
/// is eccodes' `missing()`.
#[derive(Debug, Clone, Copy)]
pub(super) enum Condition {
    /// GRIB1 PDS octet 10, the level type (Code Table 3).
    IndicatorOfTypeOfLevel(u8),
    /// GRIB1 `level`, as [`Grib1Surface::level`] holds it.
    Level(Option<u16>),
    /// GRIB2 §4 octet 23, the first surface's type (Code Table 4.5).
    TypeOfFirstFixedSurface(u8),
    /// Its scale factor, `None` coded missing.
    ScaleFactorOfFirstFixedSurface(Option<i8>),
    /// Its scaled value, `None` coded missing.
    ScaledValueOfFirstFixedSurface(Option<i64>),
    /// The second surface's type, 255 for none.
    TypeOfSecondFixedSurface(u8),
    /// Its scale factor, `None` coded missing.
    ScaleFactorOfSecondFixedSurface(Option<i8>),
    /// Its scaled value, `None` coded missing.
    ScaledValueOfSecondFixedSurface(Option<i64>),
    /// eccodes' `pressureUnits`, `Pa` or `hPa`: see
    /// [`Grib2Surface::pressure_in_pascals`].
    PressureUnits(&'static str),
    /// eccodes' `genVertHeightCoords`: 1 when the first surface is a
    /// generalized vertical height coordinate (type 150), 0 otherwise.
    GenVertHeightCoords(u8),
    /// GRIB2 §4 octets 6-7, the number of coordinate values after the
    /// template.
    Nv(u16),
}

/// A name and the conditions a message must meet to take it.
#[derive(Debug)]
pub(super) struct Entry {
    pub(super) name: &'static str,
    pub(super) conditions: &'static [Condition],
}

/// A GRIB1 message's surface, as the concept reads it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Grib1Surface {
    /// The originating center (PDS octet 5).
    pub(super) centre: u8,
    /// The level type (PDS octet 10).
    pub(super) level_type: u8,
    /// eccodes' `level`: PDS octet 11 for a layer type, octets 11-12 as one
    /// number otherwise, `None` when coded missing (all ones).
    pub(super) level: Option<u16>,
}

/// A GRIB2 surface code as §4 writes it.
#[derive(Debug, Clone, Copy)]
pub(super) struct SurfaceCode {
    pub(super) surface_type: u8,
    pub(super) scale_factor: Option<i8>,
    pub(super) scaled_value: Option<i64>,
}

/// A GRIB2 message's surfaces, as the concept reads them.
#[derive(Debug, Clone, Copy)]
pub(super) struct Grib2Surface {
    /// The originating center (§1 octets 6-7).
    pub(super) centre: u16,
    pub(super) first: SurfaceCode,
    pub(super) second: SurfaceCode,
    /// eccodes' `pressureUnits` is `Pa`: an isobaric surface below 1 hPa,
    /// which eccodes names `isobaricInPa` and gives its level in pascals.
    pub(super) pressure_in_pascals: bool,
    /// §4 octets 6-7.
    pub(super) coordinate_values: u16,
}

impl Condition {
    fn holds_grib1(self, s: &Grib1Surface) -> bool {
        match self {
            Self::IndicatorOfTypeOfLevel(t) => s.level_type == t,
            Self::Level(level) => s.level == level,
            _ => false,
        }
    }

    fn holds_grib2(self, s: &Grib2Surface) -> bool {
        match self {
            Self::TypeOfFirstFixedSurface(t) => s.first.surface_type == t,
            Self::ScaleFactorOfFirstFixedSurface(f) => s.first.scale_factor == f,
            Self::ScaledValueOfFirstFixedSurface(v) => s.first.scaled_value == v,
            Self::TypeOfSecondFixedSurface(t) => s.second.surface_type == t,
            Self::ScaleFactorOfSecondFixedSurface(f) => s.second.scale_factor == f,
            Self::ScaledValueOfSecondFixedSurface(v) => s.second.scaled_value == v,
            Self::PressureUnits(units) => units == if s.pressure_in_pascals { "Pa" } else { "hPa" },
            Self::GenVertHeightCoords(g) => u8::from(s.first.surface_type == 150) == g,
            Self::Nv(n) => s.coordinate_values == n,
            Self::IndicatorOfTypeOfLevel(_) | Self::Level(_) => false,
        }
    }
}

/// The best match among `lists` read as one list, by eccodes' rule.
fn best<'a>(
    lists: impl IntoIterator<Item = &'a [Entry]>,
    holds: impl Fn(Condition) -> bool,
) -> Option<&'static str> {
    let mut best = None;
    let mut most = 0;
    for entry in lists.into_iter().flatten() {
        if entry.conditions.iter().all(|&c| holds(c)) && entry.conditions.len() >= most {
            most = entry.conditions.len();
            best = Some(entry.name);
        }
    }
    best
}

/// The center's local entries, or none.
fn local<C: PartialEq + Copy>(
    tables: &'static [(C, &'static [Entry])],
    centre: C,
) -> &'static [Entry] {
    tables
        .iter()
        .find(|(c, _)| *c == centre)
        .map_or(&[], |(_, entries)| entries)
}

/// ECMWF, whose local GRIB1 file is the fallback for every center.
const CENTRE_ECMWF: u8 = 98;

/// The name eccodes gives a GRIB1 message's surface.
pub(super) fn grib1(surface: &Grib1Surface) -> &'static str {
    let holds = |c: Condition| c.holds_grib1(surface);
    best(
        [
            local(table::GRIB1_LOCAL, surface.centre),
            table::GRIB1_MASTER,
        ],
        holds,
    )
    .or_else(|| {
        best(
            [local(table::GRIB1_LOCAL, CENTRE_ECMWF), table::GRIB1_MASTER],
            holds,
        )
    })
    .unwrap_or("unknown")
}

/// The name eccodes gives a GRIB2 message's surfaces.
pub(super) fn grib2(surface: &Grib2Surface) -> &'static str {
    best(
        [
            local(table::GRIB2_LOCAL, surface.centre),
            table::GRIB2_MASTER,
        ],
        |c| c.holds_grib2(surface),
    )
    .unwrap_or("unknown")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table and its evaluation give the name eccodes 2.34.1 gives, for
    /// every GRIB2 first-surface type alone and as a layer at ECMWF and NCEP,
    /// and every GRIB1 level type at every center with a local file and two
    /// without. The oracle's messages are `j_consecutive_latlon` with the
    /// type rewritten by `grib_set`, so the GRIB2 surfaces keep its scale
    /// factors and values, coded missing, and the GRIB1 level octets are 0.
    #[test]
    fn every_surface_type_is_named_as_eccodes_names_it() {
        let oracle: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/type_of_level.eccodes.ref.json"
        ))
        .expect("the oracle reads");
        let number = |case: &serde_json::Value, key: &str| {
            case[key].as_u64().expect("a number in the oracle")
        };
        let mut checked = 0;
        for case in oracle["grib2"].as_array().expect("GRIB2 cases") {
            let first = SurfaceCode {
                surface_type: number(case, "first") as u8,
                scale_factor: None,
                scaled_value: None,
            };
            let second_type = number(case, "second") as u8;
            let second = SurfaceCode {
                surface_type: second_type,
                scale_factor: None,
                scaled_value: None,
            };
            let surface = Grib2Surface {
                centre: number(case, "centre") as u16,
                first,
                second,
                // No value, so eccodes keeps its default, hPa.
                pressure_in_pascals: false,
                coordinate_values: 0,
            };
            assert_eq!(grib2(&surface), case["typeOfLevel"], "{case}");
            checked += 1;
        }
        for case in oracle["grib1"].as_array().expect("GRIB1 cases") {
            let surface = Grib1Surface {
                centre: number(case, "centre") as u8,
                level_type: number(case, "type") as u8,
                level: Some(0),
            };
            assert_eq!(grib1(&surface), case["typeOfLevel"], "{case}");
            checked += 1;
        }
        assert_eq!(checked, 2 * 256 * 2 + 7 * 256);
    }

    /// Every name the evaluation can give is in [`NAMES`], which is sorted.
    #[test]
    fn names_are_sorted_and_hold_unknown() {
        assert!(NAMES.windows(2).all(|w| w[0] < w[1]));
        assert!(NAMES.contains(&"unknown"));
        for entry in table::GRIB1_MASTER.iter().chain(table::GRIB2_MASTER) {
            assert!(NAMES.contains(&entry.name), "{}", entry.name);
        }
    }

    /// Of two entries that match with as many conditions, the later wins,
    /// and an entry with more conditions beats an earlier one with fewer.
    #[test]
    fn the_last_of_the_longest_matches_wins() {
        static FIRST: &[Entry] = &[Entry {
            name: "first",
            conditions: &[Condition::IndicatorOfTypeOfLevel(1)],
        }];
        static SECOND: &[Entry] = &[
            Entry {
                name: "second",
                conditions: &[Condition::IndicatorOfTypeOfLevel(1)],
            },
            Entry {
                name: "fewer",
                conditions: &[],
            },
        ];
        static MORE: &[Entry] = &[Entry {
            name: "more",
            conditions: &[
                Condition::IndicatorOfTypeOfLevel(1),
                Condition::Level(Some(0)),
            ],
        }];
        let s = Grib1Surface {
            centre: 0,
            level_type: 1,
            level: Some(0),
        };
        let holds = |c: Condition| c.holds_grib1(&s);
        assert_eq!(best([FIRST, SECOND], holds), Some("second"));
        assert_eq!(best([MORE, FIRST], holds), Some("more"));
        assert_eq!(best([FIRST, MORE], holds), Some("more"));
    }
}
