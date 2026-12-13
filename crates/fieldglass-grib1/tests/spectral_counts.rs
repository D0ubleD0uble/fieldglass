//! A spherical-harmonic data section that disagrees with its truncation is read
//! by the truncation and says so, or is refused when it is too short (#2062).
//!
//! GRIB1 states no value count: the data section's length is the only one.
//! Every fixture under `fixtures/spectral_*_t63_*` is the committed T63
//! fixture with that section grown or cut by eight octets
//! (`tools/build_spectral_count_fixtures.py`, recorded in `fixtures/NOTICE.md`),
//! so a repaired decode must return the original's coefficients.

use fieldglass_core::FieldglassError;
use fieldglass_grib1::Grib1Reader;

const COMPLEX: &[u8] = include_bytes!("fixtures/spectral_complex_t63.grib1");
const SIMPLE: &[u8] = include_bytes!("fixtures/spectral_simple_t63.grib1");

fn reader(bytes: &[u8]) -> Grib1Reader {
    Grib1Reader::from_bytes(bytes.to_vec()).expect("the fixture scans")
}

#[test]
fn data_past_the_truncation_is_read_by_it_and_said() {
    for (original, crafted) in [
        (
            COMPLEX,
            &include_bytes!("fixtures/spectral_complex_t63_data_long.grib1")[..],
        ),
        (
            SIMPLE,
            &include_bytes!("fixtures/spectral_simple_t63_data_long.grib1")[..],
        ),
    ] {
        let want = reader(original).decode_spectral_message(0).unwrap();
        assert_eq!(want.counts_disagree, None, "the original agrees");

        let r = reader(crafted);
        let got = r
            .decode_spectral_message(0)
            .expect("a longer section is repaired, not refused");
        assert_eq!(
            got.coefficients, want.coefficients,
            "read by the truncation"
        );
        let note = "the data section holds 8 octets past the last value of truncation \
                    T63 (4160 values), which were not read. The coefficients were read by \
                    the truncation.";
        assert_eq!(got.counts_disagree.as_deref(), Some(note));
        assert_eq!(r.spectral_counts_disagree(0).as_deref(), Some(note));
    }
}

#[test]
fn a_data_section_too_short_for_the_truncation_is_refused() {
    for bytes in [
        &include_bytes!("fixtures/spectral_complex_t63_data_short.grib1")[..],
        &include_bytes!("fixtures/spectral_simple_t63_data_short.grib1")[..],
    ] {
        let r = reader(bytes);
        let err = r
            .decode_spectral_message(0)
            .expect_err("a section too short for T63 is refused");
        assert!(matches!(err.kind(), FieldglassError::Parse(_)), "{err:?}");
        assert!(err.to_string().contains("T=63"), "{err}");
        assert_eq!(r.spectral_counts_disagree(0), None);
    }
}

/// The pad octet that brings a section to an even length is not a surplus:
/// the simple T63 fixture's data ends one octet short of even, and carries it.
#[test]
fn the_committed_fixtures_agree_with_themselves() {
    for bytes in [
        COMPLEX,
        SIMPLE,
        &include_bytes!("fixtures/spectral_simple_t383.grib1")[..],
    ] {
        let r = reader(bytes);
        assert_eq!(r.spectral_counts_disagree(0), None);
        assert_eq!(r.decode_spectral_message(0).unwrap().counts_disagree, None);
    }
}

#[test]
fn a_message_that_is_not_spectral_has_no_spectral_counts() {
    let r = reader(include_bytes!("fixtures/j_consecutive_latlon.grib1"));
    assert_eq!(r.spectral_counts_disagree(0), None);
    assert_eq!(r.spectral_counts_disagree(99), None);
}

/// Offset of the BDS in a single-message GRIB1 buffer.
fn bds_offset(bytes: &[u8]) -> usize {
    let u24 = |at: usize| {
        usize::from(bytes[at]) << 16 | usize::from(bytes[at + 1]) << 8 | usize::from(bytes[at + 2])
    };
    let pds = 8;
    let flag = bytes[pds + 7];
    let mut at = pds + u24(pds);
    if flag & 0x80 != 0 {
        at += u24(at);
    }
    if flag & 0x40 != 0 {
        at += u24(at);
    }
    at
}

/// The complex T63 fixture with its sub-truncation `JS`, `KS`, `MS` (BDS
/// octets 16 to 18) set as given.
fn with_subset(js: u8, ks: u8, ms: u8) -> Vec<u8> {
    let mut bytes = COMPLEX.to_vec();
    let bds = bds_offset(&bytes);
    assert_eq!(
        bytes[bds + 15..bds + 18],
        [20, 20, 20],
        "the fixture's subset"
    );
    bytes[bds + 15..bds + 18].copy_from_slice(&[js, ks, ms]);
    bytes
}

/// The sub-truncation sweep (ECC-2337): GRIB1 states no subset count, so
/// what can disagree is `JS`, `KS`, `MS` with each other, or with `J`.
#[test]
fn a_sub_truncation_that_is_not_triangular_or_exceeds_j_is_refused() {
    for (bytes, says) in [
        (with_subset(20, 21, 20), "is not triangular"),
        (with_subset(64, 64, 64), "exceeds the truncation T=63"),
    ] {
        let r = reader(&bytes);
        let err = r.decode_spectral_message(0).expect_err("refused");
        assert!(err.to_string().contains(says), "{err}");
        assert_eq!(r.spectral_counts_disagree(0), None);
    }
}

/// eccodes 2.34.1 counts the long simple section's values by its length and
/// refuses it, so its oracle is the source fixture's eccodes values, which
/// the eight octets past the truncation did not touch:
/// `spectral_simple_t63_data_long_expected.json`, copied from the source's
/// snapshot by `tools/build_spectral_count_fixtures.py`.
#[test]
fn the_long_simple_section_decodes_to_its_sources_eccodes_values() {
    let expected: serde_json::Value = serde_json::from_str(include_str!(
        "fixtures/spectral_simple_t63_data_long_expected.json"
    ))
    .unwrap();
    let got = reader(include_bytes!(
        "fixtures/spectral_simple_t63_data_long.grib1"
    ))
    .decode_spectral_message(0)
    .unwrap();
    assert_eq!(
        got.coefficients.len() as u64,
        expected["count"].as_u64().unwrap()
    );
    let sample = expected["sample"].as_array().unwrap();
    assert!(sample.len() > 10, "the oracle samples the field");
    for point in sample {
        let i = point[0].as_u64().unwrap() as usize;
        let want = point[1].as_f64().unwrap();
        let have = got.coefficients[i];
        // `grib_dump -j` prints six significant figures.
        assert!(
            (have - want).abs() <= 1e-5 * want.abs().max(1e-3),
            "coefficient {i}: {have} against eccodes' {want}"
        );
    }
}
