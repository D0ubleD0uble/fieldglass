//! `forecast_hours` is the hours from the reference time to the start of what
//! the product describes, the same contract as GRIB1's `forecast_hours`
//! (#1684): a sub-hour lead rounds to the nearest hour, a lead of 0 is 0 hours
//! in any unit that is not missing, and any other lead in a unit with no
//! fixed length has none. Before 0.7.0 a sub-hour lead truncated toward zero
//! and a lead of 0 months had no hours.
//!
//! Each case restamps the committed fixture's §4 and reads it back through
//! [`Grib2Reader`], so the unit and forecast time come off the wire.

use fieldglass_grib2::{Grib2Reader, forecast_display, forecast_hours};

const FIXTURE: &[u8] = include_bytes!("fixtures/complex_regular_latlon.grib2");

/// The byte offset of section `number`, walking the section lengths from the
/// end of the 16-octet §0.
fn section_start(bytes: &[u8], number: u8) -> usize {
    let mut at = 16;
    loop {
        let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        if bytes[at + 4] == number {
            return at;
        }
        at += len;
    }
}

/// `(forecast_hours, forecast_display)` of the fixture with its unit of time
/// range (§4 octet 18, Code Table 4.4) and forecast time (octets 19-22)
/// restamped.
fn lead(unit: u8, forecast_time: u32) -> (Option<i32>, String) {
    let mut bytes = FIXTURE.to_vec();
    let s4 = section_start(&bytes, 4);
    assert_eq!(
        (bytes[s4 + 7], bytes[s4 + 8]),
        (0, 0),
        "fixture precondition: template 4.0"
    );
    bytes[s4 + 17] = unit;
    bytes[s4 + 18..s4 + 22].copy_from_slice(&forecast_time.to_be_bytes());
    let reader = Grib2Reader::from_bytes(bytes).expect("fixture parses");
    let common = reader.messages()[0].pds().common().expect("template 4.0");
    assert_eq!(common.forecast_time_unit, unit, "the stamp reached §4");
    (forecast_hours(common), forecast_display(common))
}

/// A unit with no fixed length gives a defined answer: 0 for a lead of 0,
/// which is the reference time in any unit, and `None` for any other, never
/// a number of hours made up for a month.
#[test]
fn a_zero_lead_in_a_unit_with_no_fixed_length_is_zero_hours() {
    // Calendar units 3 to 7, reserved 8, 9, 14 and 191, local-use 192 and
    // 254.
    for unit in [3u8, 4, 5, 6, 7, 8, 9, 14, 191, 192, 254] {
        assert_eq!(lead(unit, 0).0, Some(0), "unit {unit}, lead 0");
        assert_eq!(lead(unit, 6).0, None, "unit {unit}, lead 6");
    }
    // The missing unit says nothing about what the number counts, so it has
    // none at any lead (#1595).
    assert_eq!(lead(255, 0).0, None);
    assert_eq!(lead(255, 6).0, None);
    // The text keeps the producer's number and unit.
    assert_eq!(lead(3, 0).1, "+0 month");
    assert_eq!(lead(3, 6).1, "+6 month");
}

#[test]
fn a_lead_in_a_unit_with_a_fixed_length_converts_exactly() {
    // (unit, forecast time, hours): minute, hour, day, 3/6/12 hours, second.
    for (unit, value, want) in [
        (0u8, 0u32, 0i32),
        (0, 60, 1),
        (1, 0, 0),
        (1, 24, 24),
        (2, 2, 48),
        (10, 2, 6),
        (11, 2, 12),
        (12, 2, 24),
        (13, 7_200, 2),
    ] {
        assert_eq!(lead(unit, value).0, Some(want), "unit {unit}, lead {value}");
    }
}

/// A lead short of a whole hour rounds to the nearest hour, a half hour away
/// from zero, as GRIB1's does.
#[test]
fn a_sub_hour_lead_rounds_to_the_nearest_hour() {
    for (unit, value, want) in [
        (0u8, 29u32, 0i32),
        (0, 30, 1),
        (0, 90, 2),
        (0, 70_000, 1_167),
        (13, 1_799, 0),
        (13, 1_800, 1),
        (13, 5_399, 1),
    ] {
        assert_eq!(lead(unit, value).0, Some(want), "unit {unit}, lead {value}");
    }
}
