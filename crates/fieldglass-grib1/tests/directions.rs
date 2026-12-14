//! Which GRIB1 parameters are directions, read from the names and units this
//! crate's tables give them (#1972).
//!
//! The rule is `fieldglass_core::direction`'s, held here to ON388 Table 2
//! (WDIR, DIRC, DICED and the wave directions) and to every ECMWF local table
//! this crate carries.
//!
//! `cargo test -p fieldglass-grib1 --test directions -- --nocapture` prints
//! every direction the sweep finds.

use std::collections::BTreeSet;

use fieldglass_core::direction::{is_direction, names_a_direction};
use fieldglass_grib1::lookup_parameter;

const NCEP: u8 = 7;
const ECMWF: u8 = 98;

fn recognized(table_version: u8, centre: u8, id: u8) -> bool {
    let e = lookup_parameter(id, table_version, centre, 0)
        .unwrap_or_else(|| panic!("{centre}/{table_version}/{id} resolves"));
    is_direction(Some(e.units), None, Some(e.name))
}

#[test]
fn on388_table_2_directions_are_recognized() {
    // WDIR, DIRC, DICED, WVDIR, SWDIR, DIRPW, DIRSW.
    for id in [31, 47, 93, 101, 104, 107, 109] {
        assert!(recognized(2, NCEP, id), "{id}");
    }
    // Their neighbors are not: wind speed, current speed.
    for id in [32, 48] {
        assert!(!recognized(2, NCEP, id), "{id}");
    }
}

/// Every `(name, units)` ON388 Table 2 and the ECMWF tables hold.
fn all_entries() -> BTreeSet<(&'static str, &'static str)> {
    let mut entries = BTreeSet::new();
    for (version, centre) in std::iter::once((2, NCEP)).chain((128..=254u8).map(|v| (v, ECMWF))) {
        for id in 0..=255u8 {
            if let Some(e) = lookup_parameter(id, version, centre, 0) {
                entries.insert((e.name, e.units));
            }
        }
    }
    entries
}

/// The names with the word `direction`, and none of the statistic words,
/// whose units are not degrees, reviewed one by one (#1972).
const NOT_IN_DEGREES: &[&str] = &[];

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
        directions >= 7,
        "Table 2's directions at least, found {directions}"
    );
}
