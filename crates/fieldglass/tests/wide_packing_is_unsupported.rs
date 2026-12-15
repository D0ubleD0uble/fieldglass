//! A GRIB message packed 33 to 64 bits wide is valid and not read here, so
//! its decode is `unsupported`; wider than 64 bits it is `decode` (#2155).
//!
//! Neither GRIB edition limits a packed width to 32 bits, and eccodes refuses
//! one only above 64, the size of its `long`. Each case patches one width of a
//! committed fixture in memory and decodes it through `Session`, once for each
//! packing that reads the width. CCSDS (template 5.42) is the exception: CCSDS
//! 121.0-B allows at most 32 bits a sample, so a wider one is damage.
//!
//! Paths are relative for the `wasm32-wasip1` run's sandbox, which preopens the
//! package directory and its parent.

#![cfg(all(feature = "grib1", feature = "grib2"))]

use std::error::Error as _;

use fieldglass::{DecodeOptions, Error, FieldglassError, Session};

const GRIB1: &str = "../fieldglass-grib1/tests/fixtures";
const GRIB2: &str = "../fieldglass-grib2/tests/fixtures";

/// The byte offset of each section of the first GRIB2 message, by number.
fn grib2_section(bytes: &[u8], number: u8) -> usize {
    let mut at = 16;
    while bytes[at..at + 4] != *b"7777" {
        let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        if bytes[at + 4] == number {
            return at;
        }
        at += len;
    }
    panic!("no section {number}");
}

/// The byte offset of a GRIB1 message's binary data section.
fn grib1_bds(bytes: &[u8]) -> usize {
    let len = |at: usize| u32::from_be_bytes([0, bytes[at], bytes[at + 1], bytes[at + 2]]) as usize;
    let pds = 8;
    let mut at = pds + len(pds);
    // PDS octet 8, bit 1: a GDS follows; bit 2: a bitmap section.
    let flags = bytes[pds + 7];
    if flags & 0x80 != 0 {
        at += len(at);
    }
    if flags & 0x40 != 0 {
        at += len(at);
    }
    at
}

/// The error a decode of message 0 of `bytes` gives.
fn decode_error(bytes: Vec<u8>) -> Error {
    Session::open(bytes)
        .expect("opens")
        .decode(0, &DecodeOptions::default())
        .expect_err("the patched width is refused")
}

/// `err` has `code`, and the reader's error behind it is the kind that code
/// stands for.
fn assert_code(err: &Error, code: &str, what: &str) {
    assert_eq!(err.code(), code, "{what}: {err:?}");
    let source = err
        .source()
        .and_then(|s| s.downcast_ref::<FieldglassError>())
        .map(FieldglassError::kind);
    let kind_matches = match code {
        "decode" => matches!(source, Some(FieldglassError::Parse(_))),
        "unsupported" => matches!(source, Some(FieldglassError::UnsupportedSection(_))),
        _ => false,
    };
    assert!(kind_matches, "{what}: {source:?}");
}

/// The widths every case tries, with the code each one gives.
const WIDTHS: [(u8, &str); 3] = [(33, "unsupported"), (64, "unsupported"), (65, "decode")];

/// `fixture` with the octet at `at(bytes)` set to each of [`WIDTHS`]: the
/// decode refuses it with that width's code, and a message that names
/// `field`, so the field's own check refused it and not the bit reader's.
fn assert_widths(fixture: &str, at: impl Fn(&[u8]) -> usize, field: &str) {
    let bytes = std::fs::read(fixture).unwrap_or_else(|e| panic!("{fixture}: {e}"));
    let at = at(&bytes);
    Session::open(bytes.clone())
        .expect("opens")
        .decode(0, &DecodeOptions::default())
        .unwrap_or_else(|e| panic!("{fixture}: the unpatched fixture decodes: {e}"));
    for (bits, code) in WIDTHS {
        let mut patched = bytes.clone();
        patched[at] = bits;
        let err = decode_error(patched);
        let what = format!("{fixture}, {bits} bits");
        assert_code(&err, code, &what);
        assert!(
            err.message().contains(&format!("{field} of {bits} bits")),
            "{what}: {}",
            err.message()
        );
    }
}

/// GRIB2 §5 octet 20, bits per value, in every template that has one there
/// and decodes to a grid or to spectral coefficients.
#[test]
fn a_grib2_bits_per_value_from_33_to_64_is_unsupported() {
    // Complex packing (5.2, 5.3) packs its group references at bits per
    // value, so the field that refuses is theirs.
    for (file, field) in [
        (
            "regular_latlon_surface.grib2",
            "simple packing: bits_per_value",
        ),
        ("complex_regular_latlon.grib2", "the group reference field"),
        (
            "complex_spd2_regular_latlon.grib2",
            "the group reference field",
        ),
        (
            "jpeg2000_regular_latlon.grib2",
            "JPEG 2000 packing: bits_per_value",
        ),
        ("png_eta_lambert.grib2", "PNG packing: bits_per_value"),
        (
            "spectral_simple_t63.grib2",
            "spectral_simple: bits_per_value",
        ),
        (
            "spectral_complex_t63.grib2",
            "spectral_complex: bits_per_value",
        ),
        ("log_regular_latlon.grib2", "simple packing: bits_per_value"),
    ] {
        assert_widths(
            &format!("{GRIB2}/{file}"),
            |b| grib2_section(b, 5) + 19,
            field,
        );
    }
}

/// CCSDS 121.0-B allows at most 32 bits a sample, so a 5.42 message wider
/// than that is damage at every width.
#[test]
fn a_ccsds_bits_per_value_over_32_is_decode() {
    let bytes = std::fs::read(format!("{GRIB2}/ccsds_regular_latlon.grib2")).unwrap();
    let at = grib2_section(&bytes, 5) + 19;
    for bits in [33, 64, 65] {
        let mut patched = bytes.clone();
        patched[at] = bits;
        assert_code(&decode_error(patched), "decode", &format!("{bits} bits"));
    }
}

/// Run-length packing (5.200) states its width in §5 octet 12.
#[test]
fn a_run_length_width_from_33_to_64_is_unsupported() {
    assert_widths(
        &format!("{GRIB2}/runlength_regular_latlon.grib2"),
        |b| grib2_section(b, 5) + 11,
        "run-length packing: bits_per_value",
    );
}

/// Second-order packing (5.50002) reads its first-order values at
/// `widthOfFirstOrderValues`, §5 octet 21, and states `widthOfWidths` and
/// `widthOfLengths` at octets 30 and 31.
#[test]
fn a_second_order_field_width_from_33_to_64_is_unsupported() {
    let fixture = format!("{GRIB2}/second_order_regular_latlon.grib2");
    for (octet, field) in [
        (21, "second-order packing: widthOfFirstOrderValues"),
        (30, "second-order packing: widthOfWidths"),
        (31, "second-order packing: widthOfLengths"),
    ] {
        assert_widths(&fixture, |b| grib2_section(b, 5) + octet - 1, field);
    }
}

/// 5.50002's `widthOfSPD`, §5 octet 34 after the flags and the order of
/// differencing, is read with the template, when the file is opened, so the
/// open is what refuses it.
#[test]
fn a_second_order_differencing_width_from_33_to_64_is_unsupported() {
    let bytes = std::fs::read(format!("{GRIB2}/second_order_regular_latlon.grib2")).unwrap();
    let at = grib2_section(&bytes, 5) + 33;
    assert_eq!(bytes[at], 15, "the fixture's widthOfSPD");
    for (bits, code) in [(0, "decode")].into_iter().chain(WIDTHS) {
        let mut patched = bytes.clone();
        patched[at] = bits;
        let err = Session::open(patched).expect_err("the template is refused");
        assert_code(&err, code, &format!("widthOfSPD {bits}"));
    }
}

/// Complex packing (5.2) packs its stored group widths at §5 octet 37's
/// width, and adds octet 36, the reference for group widths, to each, so a
/// reference over 32 makes every group at least that wide. The first group
/// of this fixture is the one refused, at the reference plus its stored
/// width.
#[test]
fn a_complex_group_width_from_33_to_64_is_unsupported() {
    let fixture = format!("{GRIB2}/complex_regular_latlon.grib2");
    assert_widths(
        &fixture,
        |b| grib2_section(b, 5) + 36,
        "the group width field",
    );
    let bytes = std::fs::read(&fixture).unwrap();
    let at = grib2_section(&bytes, 5) + 35;
    for (reference, code) in [(33, "unsupported"), (65, "decode")] {
        let mut patched = bytes.clone();
        patched[at] = reference;
        let err = decode_error(patched);
        assert_code(&err, code, &format!("group width reference {reference}"));
        assert!(err.message().contains("group 0 of"), "{}", err.message());
    }
}

/// Template 5.3 reads each spatial-differencing extra descriptor in §5 octet
/// 49's count of octets: 5 to 8 octets are 40 to 64 bits, which this build
/// does not read, more is damage, and 0 leaves the minimum no magnitude bit,
/// which is damage too.
#[test]
fn a_spatial_differencing_descriptor_over_four_octets_is_unsupported() {
    let bytes = std::fs::read(format!("{GRIB2}/complex_spd2_regular_latlon.grib2")).unwrap();
    let at = grib2_section(&bytes, 5) + 48;
    assert!((1..=4).contains(&bytes[at]), "the fixture's descriptors");
    for (octets, code) in [
        (0, "decode"),
        (5, "unsupported"),
        (8, "unsupported"),
        (9, "decode"),
    ] {
        let mut patched = bytes.clone();
        patched[at] = octets;
        assert_code(&decode_error(patched), code, &format!("{octets} octets"));
    }
}

/// GRIB1 second-order packing with spatial differencing states the widths of
/// its group widths, group lengths and differencing values in BDS octets 22,
/// 23 and 26.
#[test]
fn a_grib1_second_order_field_width_from_33_to_64_is_unsupported() {
    let fixture = format!("{GRIB1}/hand_second_order_SPD1.grib1");
    for (octet, field) in [
        (22, "BDS widthOfWidths"),
        (23, "BDS widthOfLengths"),
        (26, "BDS widthOfSPD"),
    ] {
        assert_widths(&fixture, |b| grib1_bds(b) + octet - 1, field);
    }
    // 0 bits leaves the differencing values none: damage.
    let mut bytes = std::fs::read(&fixture).unwrap();
    let at = grib1_bds(&bytes) + 25;
    bytes[at] = 0;
    let err = decode_error(bytes);
    assert_code(&err, "decode", "widthOfSPD 0");
    assert!(err.message().contains("widthOfSPD=0"), "{}", err.message());
}

/// The conformance suite's `error_class/*` cases decode each message of these
/// two built files (`tools/build_conformance_error_class_fixtures.py`). Each
/// is refused for the one change made to it, which is what the case means to
/// pin, and not for anything else the build broke.
#[test]
fn each_error_class_fixture_is_refused_for_its_change() {
    for (file, cases) in [
        (
            "tests/fixtures/error_classes.grib2",
            &[
                (0, "decode", "precision 0 is reserved"),
                (1, "unsupported", "version 38"),
                (2, "decode", "missing-value management 3"),
                (3, "decode", "spatial-differencing order 3"),
                (4, "unsupported", "bits_per_value of 33 bits"),
            ][..],
        ),
        (
            "tests/fixtures/error_classes.grib1",
            &[
                (0, "decode", "255"),
                (1, "unsupported", "grid number, 7,"),
                (2, "unsupported", "bits_per_value of 33 bits"),
            ][..],
        ),
    ] {
        let session = Session::open(std::fs::read(file).unwrap()).expect("opens");
        assert_eq!(session.count() as usize, cases.len(), "{file}");
        for &(index, code, needle) in cases {
            let err = session
                .decode(index, &DecodeOptions::default())
                .expect_err("refused");
            let what = format!("{file} message {index}");
            assert_code(&err, code, &what);
            assert!(err.message().contains(needle), "{what}: {}", err.message());
        }
    }
}

/// GRIB1 BDS octet 11, bits per value, in every packing that reads it as the
/// width of its values: simple, spectral simple and complex, and the
/// first-order values of second-order packing, extended and classic.
#[test]
fn a_grib1_bits_per_value_from_33_to_64_is_unsupported() {
    for (file, field) in [
        ("j_consecutive_latlon.grib1", "BDS bits_per_value"),
        (
            "matrix_simple_cmc_wind.grib1",
            "grid_simple_matrix bits_per_value",
        ),
        ("spectral_simple_t63.grib1", "spectral BDS bits_per_value"),
        ("spectral_complex_t63.grib1", "spectral BDS bits_per_value"),
        (
            "hand_second_order_SPD1.grib1",
            "BDS widthOfFirstOrderValues",
        ),
        (
            "hand_second_order_general_grib1.grib1",
            "BDS widthOfFirstOrderValues",
        ),
    ] {
        assert_widths(&format!("{GRIB1}/{file}"), |b| grib1_bds(b) + 10, field);
    }
}

/// Spectral complex packing whose sub-truncation is the whole truncation
/// (KS = J) stores every coefficient unpacked and reads no packed value, so
/// its bits per value is never used: a wide one still decodes to the same
/// field, as eccodes does not check it. With one more degree in the
/// truncation a value is packed, and the same width is refused.
fn assert_fully_unpacked_ignores_bits_per_value(
    at_truncation: impl Fn(&mut Vec<u8>, u8),
    bytes: &[u8],
    bpv_at: usize,
    what: &str,
) {
    let decode = |bytes: Vec<u8>| {
        Session::open(bytes)
            .expect("opens")
            .decode(0, &DecodeOptions::default())
    };
    let mut whole = bytes.to_vec();
    at_truncation(&mut whole, 20);
    let want = decode(whole.clone()).unwrap_or_else(|e| panic!("{what} at T20: {e}"));
    for bits in [40, 64, 65, 255] {
        let mut patched = whole.clone();
        patched[bpv_at] = bits;
        let got = decode(patched).unwrap_or_else(|e| panic!("{what}, {bits} bits: {e}"));
        assert_eq!(got.values, want.values, "{what}, {bits} bits");
    }
    let mut packed = bytes.to_vec();
    at_truncation(&mut packed, 21);
    packed[bpv_at] = 40;
    let err = decode_error(packed);
    assert_code(&err, "unsupported", &format!("{what} at T21"));
    // The packing's own check, not the bit reader's.
    assert!(
        err.message().contains("bits_per_value of 40 bits"),
        "{what} at T21: {}",
        err.message()
    );
}

/// Set J, K and M, three big-endian fields `width` octets wide from `at`.
fn set_truncation(bytes: &mut [u8], at: usize, width: usize, t: u8) {
    for i in 0..3 {
        let field = &mut bytes[at + i * width..at + (i + 1) * width];
        field.fill(0);
        field[width - 1] = t;
    }
}

/// GRIB1: GDS octets 7 to 12 hold J, K and M; BDS octet 17 holds KS, 20 in
/// this fixture.
#[test]
fn a_fully_unpacked_grib1_spectral_complex_message_ignores_its_bits_per_value() {
    let bytes = std::fs::read(format!("{GRIB1}/spectral_complex_t63.grib1")).unwrap();
    assert_eq!(bytes[grib1_bds(&bytes) + 16], 20, "the fixture's KS");
    let pds_len = u32::from_be_bytes([0, bytes[8], bytes[9], bytes[10]]) as usize;
    let gds = 8 + pds_len;
    assert_fully_unpacked_ignores_bits_per_value(
        |b, t| set_truncation(b, gds + 6, 2, t),
        &bytes,
        grib1_bds(&bytes) + 10,
        "GRIB1",
    );
}

/// GRIB2: §3 octets 15 to 26 hold J, K and M; §5 octets 27 to 28 hold KS, 20
/// in this fixture, and octets 6 to 9 the value count, which must agree.
#[test]
fn a_fully_unpacked_grib2_spectral_complex_message_ignores_its_bits_per_value() {
    let bytes = std::fs::read(format!("{GRIB2}/spectral_complex_t63.grib2")).unwrap();
    let (s3, s5) = (grib2_section(&bytes, 3), grib2_section(&bytes, 5));
    assert_eq!(bytes[s5 + 26..s5 + 28], [0, 20], "the fixture's KS");
    assert_fully_unpacked_ignores_bits_per_value(
        |b, t| {
            set_truncation(b, s3 + 14, 4, t);
            let count = (u32::from(t) + 1) * (u32::from(t) + 2);
            b[s5 + 5..s5 + 9].copy_from_slice(&count.to_be_bytes());
        },
        &bytes,
        s5 + 19,
        "GRIB2",
    );
}
