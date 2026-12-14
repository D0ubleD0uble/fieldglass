//! Which GRIB2 parameters are directions, read from the names and units this
//! crate's tables give them (#1972).
//!
//! The rule is `fieldglass_core::direction`'s: degree units and a name with
//! the word `direction`. A direction is drawn with a cyclic colormap by
//! default, so this holds the rule to the tables it reads: the directions of
//! the WMO master table are recognized, and every name with the word whose
//! units are not degrees is on a reviewed list.
//!
//! `cargo test -p fieldglass-grib2 --test directions -- --nocapture` prints
//! every direction the sweep finds.

use std::collections::BTreeSet;

use fieldglass_core::direction::{is_direction, names_a_direction};
use fieldglass_grib2::{Originator, lookup_parameter};

const WMO: Originator = Originator::new(0, 0, 0);
const NCEP: Originator = Originator::new(7, 0, 1);
const ECMWF: Originator = Originator::new(98, 0, 0);
const DWD: Originator = Originator::new(78, 0, 1);

fn entry(originator: Originator, (d, c, n): (u8, u8, u8)) -> (&'static str, &'static str) {
    let (_, name, units) =
        lookup_parameter(originator, d, c, n).unwrap_or_else(|| panic!("{d}-{c}-{n} resolves"));
    (name, units)
}

fn recognized(originator: Originator, code: (u8, u8, u8)) -> bool {
    let (name, units) = entry(originator, code);
    is_direction(Some(units), None, Some(name))
}

#[test]
fn the_master_tables_directions_are_recognized() {
    for code in [
        // WDIR, and the geostrophic wind's.
        (0, 2, 0),
        (0, 2, 43),
        // Wind waves, swell, primary and secondary waves.
        (10, 0, 4),
        (10, 0, 7),
        (10, 0, 10),
        (10, 0, 12),
        // Current, and ice drift.
        (10, 1, 0),
        (10, 2, 2),
    ] {
        assert!(recognized(WMO, code), "{code:?}: {:?}", entry(WMO, code));
    }
    // Their neighbors are not: speeds, and a directional width.
    for code in [(0, 2, 1), (10, 1, 1), (10, 0, 31)] {
        assert!(!recognized(WMO, code), "{code:?}: {:?}", entry(WMO, code));
    }
}

/// Every `(name, units)` the WMO, NCEP, ECMWF and DWD tables give.
fn all_entries() -> BTreeSet<(&'static str, &'static str)> {
    let mut entries = BTreeSet::new();
    for originator in [WMO, NCEP, ECMWF, DWD] {
        for d in 0..=255u8 {
            for c in 0..=255u8 {
                for n in 0..=255u8 {
                    if let Some((_, name, units)) = lookup_parameter(originator, d, c, n) {
                        entries.insert((name, units));
                    }
                }
            }
        }
    }
    entries
}

/// The names with the word `direction`, and none of the statistic words,
/// whose units are not degrees, reviewed one by one (#1972). None is a
/// bearing in degrees, so none is drawn cyclic.
const NOT_IN_DEGREES: &[&str] = &[
    // A code table of flow directions (Code Table 4.250), not an angle.
    "Drainage direction",
];

#[test]
fn every_direction_name_is_in_degrees_or_reviewed() {
    let mut directions = 0;
    let mut unreviewed = Vec::new();
    for (name, units) in all_entries() {
        if !names_a_direction(name) {
            continue;
        }
        if is_direction(Some(units), None, Some(name)) {
            println!("direction: {name} [{units}]");
            directions += 1;
        } else if !NOT_IN_DEGREES.contains(&name) {
            unreviewed.push(format!("{name} [{units}]"));
        }
    }
    assert!(
        unreviewed.is_empty(),
        "names a direction but its units are not degrees; review each and add it \
         to NOT_IN_DEGREES, or widen the rule:\n{}",
        unreviewed.join("\n")
    );
    assert!(
        directions >= 8,
        "the master directions at least, found {directions}"
    );
}
