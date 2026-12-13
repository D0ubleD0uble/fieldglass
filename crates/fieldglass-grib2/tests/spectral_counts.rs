//! A spherical-harmonic message whose own counts disagree with its truncation
//! is read by the truncation and says so, or is refused when §7 is too short
//! for it (#2062).
//!
//! Every fixture under `fixtures/spectral_*_t63_*` is a byte edit of a
//! committed T63 fixture (`tools/build_spectral_count_fixtures.py`, recorded in
//! `fixtures/NOTICE.md`), so the coefficients a repaired decode returns must
//! be the original's, value for value.

use fieldglass_core::FieldglassError;
use fieldglass_grib2::Grib2Reader;

const COMPLEX: &[u8] = include_bytes!("fixtures/spectral_complex_t63.grib2");
const SIMPLE: &[u8] = include_bytes!("fixtures/spectral_simple_t63.grib2");

fn reader(bytes: &[u8]) -> Grib2Reader {
    Grib2Reader::from_bytes(bytes.to_vec()).expect("the fixture scans")
}

/// The crafted message decodes to the original's coefficients, and both the
/// header-only answer and the decode name every clause in `says`.
fn repaired(original: &[u8], crafted: &[u8], says: &[&str]) {
    let want = reader(original)
        .decode_spectral_message(0)
        .expect("the original decodes");
    assert_eq!(want.counts_disagree, None, "the original's counts agree");

    let r = reader(crafted);
    let got = r
        .decode_spectral_message(0)
        .expect("a count that disagrees is repaired, not refused");
    assert_eq!(
        got.coefficients, want.coefficients,
        "read by the truncation"
    );
    let note = got
        .counts_disagree
        .clone()
        .expect("the decode says the counts disagree");
    assert_eq!(
        r.spectral_counts_disagree(0).as_deref(),
        Some(note.as_str()),
        "the header-only answer is the decode's"
    );
    for clause in says {
        assert!(note.contains(clause), "{note:?} should say {clause:?}");
    }
    assert!(
        note.ends_with("The coefficients were read by the truncation."),
        "{note:?}"
    );
}

#[test]
fn a_section_5_count_too_few_is_read_by_the_truncation_and_said() {
    repaired(
        COMPLEX,
        include_bytes!("fixtures/spectral_complex_t63_values_100.grib2"),
        &["§5 declares 100 values where truncation T63 holds 4160"],
    );
    repaired(
        SIMPLE,
        include_bytes!("fixtures/spectral_simple_t63_values_100.grib2"),
        &["§5 declares 100 values where truncation T63 holds 4160"],
    );
}

#[test]
fn a_section_5_count_too_many_is_read_by_the_truncation_and_said() {
    repaired(
        COMPLEX,
        include_bytes!("fixtures/spectral_complex_t63_values_9999.grib2"),
        &["§5 declares 9999 values where truncation T63 holds 4160"],
    );
}

#[test]
fn a_section_3_point_count_that_disagrees_is_said() {
    repaired(
        COMPLEX,
        include_bytes!("fixtures/spectral_complex_t63_points_100.grib2"),
        &["§3 declares 100 data points where truncation T63 holds 4160"],
    );
}

#[test]
fn a_subset_count_ts_that_disagrees_with_ks_is_said() {
    // KS = 20 holds 21·22 = 462 values; the fixture's TS says 100 (ECC-2337).
    repaired(
        COMPLEX,
        include_bytes!("fixtures/spectral_complex_t63_ts_100.grib2"),
        &["§5 declares 100 unpacked values (TS) where sub-truncation KS=20 holds 462"],
    );
}

#[test]
fn section_7_octets_past_the_truncation_are_said_not_read() {
    let clause = "§7 holds 8 octets past the last value of truncation T63, which were not read";
    repaired(
        COMPLEX,
        include_bytes!("fixtures/spectral_complex_t63_data_long.grib2"),
        &[clause],
    );
    repaired(
        SIMPLE,
        include_bytes!("fixtures/spectral_simple_t63_data_long.grib2"),
        &[clause],
    );
}

#[test]
fn a_section_7_too_short_for_the_truncation_is_refused() {
    for (name, bytes) in [
        (
            "complex",
            &include_bytes!("fixtures/spectral_complex_t63_data_short.grib2")[..],
        ),
        (
            "simple",
            &include_bytes!("fixtures/spectral_simple_t63_data_short.grib2")[..],
        ),
    ] {
        let r = reader(bytes);
        let err = r
            .decode_spectral_message(0)
            .expect_err("a §7 too short for T63 is refused");
        assert!(
            matches!(err.kind(), FieldglassError::Parse(_)),
            "{name}: {err:?}"
        );
        assert!(err.to_string().contains("T=63"), "{name}: {err}");
        // Too short is the decode's to refuse, not a count to note.
        assert_eq!(r.spectral_counts_disagree(0), None, "{name}");
    }
}

#[test]
fn the_t63_fixtures_agree_with_themselves() {
    for bytes in [COMPLEX, SIMPLE] {
        let r = reader(bytes);
        assert_eq!(r.spectral_counts_disagree(0), None);
        assert_eq!(r.decode_spectral_message(0).unwrap().counts_disagree, None);
    }
}

/// The T383 fixture is the case in the wild: the eccodes 2.48 wheel wrote its
/// coefficients with `codes_set_values` and left §5's count at the T63
/// sample's 4160 (its `fixtures/NOTICE.md` entry), while §3 and §7 hold
/// T383's 147,840. The decode reads T383, which the oracle tests in
/// `spectral_truncation.rs` hold to pyshtools, and says §5 disagrees.
#[test]
fn the_t383_fixture_says_its_stale_section_5_count() {
    let r = reader(include_bytes!("fixtures/spectral_simple_t383.grib2"));
    let note = "§5 declares 4160 values where truncation T383 holds 147840. \
                The coefficients were read by the truncation.";
    assert_eq!(r.spectral_counts_disagree(0).as_deref(), Some(note));
    let coefficients = r.decode_spectral_message(0).unwrap();
    assert_eq!(coefficients.coefficients.len(), 147_840);
    assert_eq!(coefficients.counts_disagree.as_deref(), Some(note));
}

#[test]
fn a_message_that_is_not_spectral_has_no_spectral_counts() {
    let r = reader(include_bytes!("fixtures/regular_latlon_surface.grib2"));
    assert_eq!(r.spectral_counts_disagree(0), None);
    assert_eq!(r.spectral_counts_disagree(99), None);
}

/// Offset of section `number`'s first octet in a one-message GRIB2 buffer.
fn section(bytes: &[u8], number: u8) -> usize {
    let mut at = 16;
    while &bytes[at..at + 4] != b"7777" {
        if bytes[at + 4] == number {
            return at;
        }
        at += u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    }
    panic!("no section {number}");
}

/// A message the decode refuses is never said to have been read: a §7 too
/// short for the truncation reports no counts, whatever §5 says.
#[test]
fn a_short_section_7_is_refused_whatever_its_counts_say() {
    let mut bytes = include_bytes!("fixtures/spectral_complex_t63_data_short.grib2").to_vec();
    let s5 = section(&bytes, 5);
    bytes[s5 + 5..s5 + 9].copy_from_slice(&100u32.to_be_bytes());
    let r = reader(&bytes);
    assert_eq!(
        r.messages()[0].drs().num_data_points,
        100,
        "the edit landed"
    );
    assert!(r.decode_spectral_message(0).is_err());
    assert_eq!(r.spectral_counts_disagree(0), None);
}
