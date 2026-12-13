//! `forecast_hours` is the hours from the reference time to the start of what
//! the message describes, by the time-range indicator (Code Table 5), the
//! same contract as GRIB2's `forecast_hours` (#1684). Before 0.7.0 it was P1
//! in hours whatever the time range said, which put an analysis with a stray
//! P1 at +6 and a period that starts P1 before the reference time after it.
//!
//! Each case restamps the committed fixture's PDS and reads it back through
//! [`Grib1Reader`], so the unit, P1, P2 and time range come off the wire.

use fieldglass_grib1::{
    Grib1Reader, ProductDefinition, forecast_display, forecast_display_with_number_included,
    forecast_hours, forecast_hours_with_number_included,
};

const FIXTURE: &[u8] = include_bytes!("fixtures/j_consecutive_latlon.grib1");

/// DWD, whose Code Table 5 names code 13.
const CENTRE_DWD: u8 = 78;

/// The fixture with PDS octets 5 (center) and 18-21 (unit, P1, P2, time
/// range) restamped. Section 0 is 8 octets, so PDS octet n sits at 8 + n - 1.
fn stamped(centre: u8, unit: u8, p1: u8, p2: u8, time_range: u8) -> ProductDefinition {
    let mut bytes = FIXTURE.to_vec();
    bytes[8 + 5 - 1] = centre;
    bytes[8 + 18 - 1] = unit;
    bytes[8 + 19 - 1] = p1;
    bytes[8 + 20 - 1] = p2;
    bytes[8 + 21 - 1] = time_range;
    let reader = Grib1Reader::from_bytes(bytes).expect("reader");
    let pds = *reader.messages().first().expect("one message").pds();
    assert_eq!(
        (pds.originating_centre, pds.time_unit, pds.time_range),
        (centre, unit, time_range),
        "the stamp reached the PDS"
    );
    pds
}

#[test]
fn forecast_hours_is_where_the_product_starts_by_its_time_range() {
    // (what, center, time range, P1, P2, forecast_hours)
    let cases = [
        ("WMO 0, a forecast", 98u8, 0u8, 24u8, 0u8, Some(24)),
        ("WMO 1, an analysis, P1 not read", 98, 1, 6, 0, Some(0)),
        ("WMO 2, a period from P1 to P2", 98, 2, 6, 12, Some(6)),
        ("WMO 4, an accumulation from P1 to P2", 98, 4, 0, 6, Some(0)),
        ("WMO 6, from −P1 to −P2", 98, 6, 18, 6, Some(-18)),
        ("WMO 7, from −P1 to +P2", 98, 7, 6, 18, Some(-6)),
        ("WMO 123, analyses every P2", 98, 123, 6, 6, Some(0)),
        ("DWD 13, an analysis", CENTRE_DWD, 13, 6, 0, Some(0)),
        (
            "unnamed 8: P1 means what its producer says",
            98,
            8,
            6,
            18,
            None,
        ),
        ("unnamed 200", 98, 200, 12, 0, None),
        ("WMO 123 with no step", 98, 123, 6, 0, None),
        ("WMO 4 running backwards", 98, 4, 12, 6, None),
    ];
    for (what, centre, code, p1, p2, want) in cases {
        let pds = stamped(centre, 1, p1, p2, code);
        assert_eq!(forecast_hours(&pds), want, "{what}");
    }
}

#[test]
fn forecast_hours_converts_through_the_unit_and_rounds() {
    // 15-minute units (ON388 Table 4 code 13): 8 × 15 min is 2 hours, and
    // 6 × 15 min, 90 minutes, rounds to 2, a half hour away from zero.
    assert_eq!(forecast_hours(&stamped(98, 13, 8, 0, 0)), Some(2));
    assert_eq!(forecast_hours(&stamped(98, 13, 6, 0, 0)), Some(2));
    // 30-minute units (code 14): one is half an hour, which rounds to 1.
    assert_eq!(forecast_hours(&stamped(98, 14, 1, 0, 0)), Some(1));
    // Days: P1 = 2 at code 6 starts 48 hours before the reference time.
    assert_eq!(forecast_hours(&stamped(98, 2, 2, 1, 6)), Some(-48));
    // Code 10 spends P1 and P2 on one 16-bit P1: 0x012C is 300 hours.
    assert_eq!(forecast_hours(&stamped(98, 1, 1, 44, 10)), Some(300));
}

/// A unit with no fixed length in hours gives a defined answer: 0 for a
/// start of 0, which is the reference time in any unit, and `None` for any
/// other, never a number of hours made up for a month.
#[test]
fn a_calendar_unit_is_zero_at_the_reference_time_and_none_elsewhere() {
    for unit in [3u8, 4, 5, 6, 7] {
        // A forecast of 0 months, and an analysis whatever P1 holds.
        assert_eq!(
            forecast_hours(&stamped(98, unit, 0, 0, 0)),
            Some(0),
            "{unit}"
        );
        assert_eq!(
            forecast_hours(&stamped(98, unit, 6, 0, 1)),
            Some(0),
            "{unit}"
        );
        // A forecast of 6 months, and a period from 1 to 2 months.
        assert_eq!(forecast_hours(&stamped(98, unit, 6, 0, 0)), None, "{unit}");
        assert_eq!(forecast_hours(&stamped(98, unit, 1, 2, 2)), None, "{unit}");
    }
    // The missing unit (255) says nothing about what P1 counts, so a start
    // taken from P1 has no hours, 0 included; an analysis keeps its 0.
    assert_eq!(forecast_hours(&stamped(98, 255, 0, 0, 0)), None);
    assert_eq!(forecast_hours(&stamped(98, 255, 0, 0, 1)), Some(0));
}

/// The display and the hours read N the same way: a statistic over one
/// product whose step is 0 is that product (#1623).
#[test]
fn given_n_a_statistic_over_one_product_starts_where_that_product_does() {
    // (time range, P1, N, display, hours given N)
    let cases = [
        (113u8, 6u8, 1u16, "average of one +6h forecast", Some(6)),
        (113, 0, 1, "average of one initialized analysis", Some(0)),
        (
            123,
            6,
            1,
            "average of one analysis (P1 6h not used)",
            Some(0),
        ),
        (113, 6, 2, "time range 113, P1 6h, P2 0h", None),
        (113, 6, 0xFFFF, "time range 113, P1 6h, P2 0h", None),
    ];
    for (code, p1, n, text, hours) in cases {
        let pds = stamped(98, 1, p1, 0, code);
        assert_eq!(
            forecast_display_with_number_included(&pds, n),
            text,
            "{code} P1 {p1} N {n}"
        );
        assert_eq!(
            forecast_hours_with_number_included(&pds, n),
            hours,
            "{code} P1 {p1} N {n}"
        );
        // Without N, both show the step of 0 as it is.
        assert_eq!(forecast_hours(&pds), None, "{code} P1 {p1}");
        assert!(forecast_display(&pds).starts_with("time range"), "{code}");
    }
}
