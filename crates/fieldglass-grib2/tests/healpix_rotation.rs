//! A §3.150 HEALPix grid whose `Lo` is not 45° lands turned by the difference
//! (#2061).
//!
//! Template 3.150 octets 36-39 state `Lo`, the longitude of the line dividing
//! rhomboids 0 and 8 vertically. WMO's note to the octet gives 45 as an example
//! rather than fixing it, so a message stating another value is the standard
//! grid turned in longitude. Both fixtures are the 45° ones with those four
//! octets patched (`tools/build_grib2_healpix_rotated_fixtures.py`), so the
//! values are still the ramp and each point's value names the pixel it read.
//!
//! The oracle is healpy, not eccodes: eccodes 2.45+ refuses these messages and
//! 2.34.1 places them as if `Lo` were 45. Every point of the resample grid is
//! checked, not a sample.

use fieldglass_grib2::{Grib2Reader, GridTemplate};

struct Case {
    name: &'static str,
    bytes: &'static [u8],
    oracle: &'static str,
    lon_first: f64,
}

const CASES: &[Case] = &[
    Case {
        name: "Nside 4 ring, Lo 0",
        bytes: include_bytes!("fixtures/healpix_n4_ring_lo0.grib2"),
        oracle: include_str!("fixtures/healpix_n4_ring_lo0.grib2.healpy.json"),
        lon_first: 0.0,
    },
    Case {
        name: "Nside 2 nested, Lo 100.5",
        bytes: include_bytes!("fixtures/healpix_n2_nested_lo100p5.grib2"),
        oracle: include_str!("fixtures/healpix_n2_nested_lo100p5.grib2.healpy.json"),
        lon_first: 100.5,
    },
];

#[test]
fn a_grid_turned_from_45_degrees_lands_where_healpy_puts_it() {
    for case in CASES {
        let name = case.name;
        let oracle: serde_json::Value = serde_json::from_str(case.oracle).expect("oracle parses");
        let reader = Grib2Reader::from_bytes(case.bytes.to_vec()).expect("fixture parses");
        let GridTemplate::Healpix(t) = reader.messages()[0].gds().template else {
            panic!("{name}: expected a HEALPix template");
        };
        // The oracle read `Lo` off the same bytes on its own; both agreeing
        // with the patch is what says the octets are the ones that moved.
        assert_eq!(t.lon_first, case.lon_first, "{name}");
        assert_eq!(oracle["lon_first"].as_f64(), Some(case.lon_first), "{name}");
        assert_eq!(
            oracle["ordering"].as_str(),
            Some(if t.nested { "nested" } else { "ring" }),
            "{name}"
        );

        let (grid, values) = reader
            .synthesize_message_global(0)
            .expect("synthesizes")
            .expect("HEALPix is a synthesis family");
        assert_eq!(
            (grid.ni as u64, grid.nj as u64),
            (
                oracle["ni"].as_u64().expect("ni"),
                oracle["nj"].as_u64().expect("nj")
            ),
            "{name}: the oracle restates the resample grid's rule"
        );
        let pixels = oracle["pixels"].as_array().expect("pixels");
        assert_eq!(values.len(), pixels.len(), "{name}");

        let mut wrong = Vec::new();
        for (k, (got, want)) in values.iter().zip(pixels).enumerate() {
            let want = want.as_f64().expect("pixel number");
            if *got != Some(want) {
                wrong.push((k / grid.ni, k % grid.ni, *got, want));
            }
        }
        assert!(
            wrong.is_empty(),
            "{name}: {} of {} points read the wrong pixel, e.g. (row, col, got, healpy) {:?}",
            wrong.len(),
            values.len(),
            &wrong[..wrong.len().min(5)]
        );
    }
}

/// The turn is relative to 45°, so the unpatched fixture and the same bytes
/// with `Lo` moved by a whole turn place every point alike, and a turn of a
/// quarter (one base pixel) moves the field rather than leaving it.
#[test]
fn only_the_difference_from_45_degrees_turns_the_grid() {
    let original = include_bytes!("fixtures/healpix_n4_ring.grib2");
    let patched = |lo_micro: u32| {
        let mut bytes = original.to_vec();
        // §3 follows §0 (16 octets) and §1; `Lo` is its octets 36-39.
        let s1 = u32::from_be_bytes(bytes[16..20].try_into().expect("4 octets")) as usize;
        let at = 16 + s1 + 35;
        assert_eq!(
            u32::from_be_bytes(bytes[at..at + 4].try_into().expect("4 octets")),
            45_000_000,
            "the source fixture states 45 here"
        );
        bytes[at..at + 4].copy_from_slice(&lo_micro.to_be_bytes());
        let reader = Grib2Reader::from_bytes(bytes).expect("parses");
        reader
            .synthesize_message_global(0)
            .expect("synthesizes")
            .expect("HEALPix")
    };
    let standard = patched(45_000_000);
    assert_eq!(patched(405_000_000), standard, "a whole turn is no turn");
    assert_ne!(
        patched(135_000_000),
        standard,
        "a quarter turn moves the field"
    );
    // The largest value four octets hold, 4294.967295 degrees: many turns,
    // still a placement, and every point still lands in a pixel.
    let (_, far) = patched(u32::MAX);
    assert!(far.iter().all(Option::is_some), "every point reads a pixel");
}
