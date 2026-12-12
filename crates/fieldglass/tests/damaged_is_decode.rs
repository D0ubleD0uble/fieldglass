//! A section the format does not allow is `decode`, and only a valid one this
//! build does not read is `unsupported` (#1061).
//!
//! Each case patches one value of a committed fixture in memory, to a value
//! its specification leaves undefined, and reads it through `Session`: a
//! reserved code-table value, an indicator with nothing to point at, a
//! compressor or method no codec defines, a datatype class the format does
//! not have. Where the same field also has a range for local use, or an entry
//! the reader does not decode, that value is read too and stays
//! `unsupported`.
//!
//! Paths are relative for the `wasm32-wasip1` run's sandbox, which preopens the
//! package directory and its parent.

#![cfg(all(
    feature = "grib1",
    feature = "grib2",
    feature = "netcdf",
    feature = "zarr"
))]

use std::error::Error as _;

use fieldglass::{DecodeOptions, Error, FieldglassError, MemoryObjects, Session};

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

/// The error a decode of message 0 of `bytes` gives.
fn decode_error(bytes: Vec<u8>) -> Error {
    Session::open(bytes)
        .expect("opens")
        .decode(0, &DecodeOptions::default())
        .expect_err("the patched section is refused")
}

/// `err` has `code`, and the reader's error behind it is the kind that code
/// stands for.
fn assert_code(err: &Error, code: &str, what: &str) {
    assert_eq!(err.code(), code, "{what}: {err:?}");
    let source = err
        .source()
        .and_then(|s| s.downcast_ref::<FieldglassError>());
    let kind_matches = match code {
        "decode" => matches!(source, Some(FieldglassError::Parse(_))),
        "unsupported" => matches!(source, Some(FieldglassError::UnsupportedSection(_))),
        _ => false,
    };
    assert!(kind_matches, "{what}: {source:?}");
    let json = serde_json::to_value(err).expect("serialize");
    assert_eq!(json["code"], code, "{what}");
}

/// Template 5.3's order of spatial differencing, octet 48 of §5 (Code Table
/// 5.6): reserved and missing are damage, local use is not read here.
#[test]
fn a_reserved_spatial_differencing_order_is_decode() {
    let fixture = std::fs::read(format!("{GRIB2}/complex_spd2_regular_latlon.grib2")).unwrap();
    let at = grib2_section(&fixture, 5) + 47;
    assert_eq!(fixture[at], 2, "the fixture is second order");
    for (order, code) in [
        (0, "decode"),
        (3, "decode"),
        (255, "decode"),
        (192, "unsupported"),
    ] {
        let mut bytes = fixture.clone();
        bytes[at] = order;
        assert_code(&decode_error(bytes), code, &format!("order {order}"));
    }
}

/// Template 5.2's missing-value management, octet 23 of §5 (Code Table 5.5).
#[test]
fn a_reserved_missing_value_management_is_decode() {
    let fixture = std::fs::read(format!("{GRIB2}/complex_regular_latlon.grib2")).unwrap();
    let at = grib2_section(&fixture, 5) + 22;
    assert_eq!(fixture[at], 0, "the fixture has no missing values");
    for (mvm, code) in [(3, "decode"), (255, "decode"), (200, "unsupported")] {
        let mut bytes = fixture.clone();
        bytes[at] = mvm;
        assert_code(&decode_error(bytes), code, &format!("management {mvm}"));
    }
}

/// Template 5.4's precision, octet 12 of §5 (Code Table 5.7): 128-bit is
/// valid and not read here, everything else undefined is damage.
#[test]
fn a_reserved_ieee_precision_is_decode() {
    let fixture = std::fs::read(format!("{GRIB2}/ieee32_regular_latlon.grib2")).unwrap();
    let at = grib2_section(&fixture, 5) + 11;
    assert_eq!(fixture[at], 1, "the fixture is 32-bit");
    for (precision, code) in [(0, "decode"), (200, "decode"), (3, "unsupported")] {
        let mut bytes = fixture.clone();
        bytes[at] = precision;
        assert_code(
            &decode_error(bytes),
            code,
            &format!("precision {precision}"),
        );
    }
}

/// A bit-map indicator of 254 in the first field of a message: Code Table
/// 6.0 points it at a bitmap defined earlier in the message, and there is
/// none, so the message is damaged.
#[test]
fn a_bitmap_indicator_with_nothing_before_it_is_decode() {
    let mut bytes = std::fs::read(format!("{GRIB2}/regular_latlon_surface.grib2")).unwrap();
    let at = grib2_section(&bytes, 6) + 5;
    assert_eq!(bytes[at], 255, "the fixture has no bitmap");
    bytes[at] = 254;
    let err = decode_error(bytes);
    assert_code(&err, "decode", "indicator 254");
    assert!(
        err.message().contains("defined earlier"),
        "{}",
        err.message()
    );
}

/// GRIB1 `grid_ieee` precision, octet 12 of the BDS, in the table eccodes
/// gives it (`grib1/precision.table`: 1, 2, 3 and 255).
#[test]
fn an_undefined_grib1_ieee_precision_is_decode() {
    let fixture =
        std::fs::read("../fieldglass-grib1/tests/fixtures/ieee64_cmc_wind.grib1").unwrap();
    // Indicator (8), then the PDS, whose flag octet says a GDS follows.
    let pds_len = u32::from_be_bytes([0, fixture[8], fixture[9], fixture[10]]) as usize;
    assert_eq!(fixture[8 + 7] & 0xC0, 0x80, "a GDS and no bitmap");
    let gds = 8 + pds_len;
    let gds_len = u32::from_be_bytes([0, fixture[gds], fixture[gds + 1], fixture[gds + 2]]);
    let at = gds + gds_len as usize + 11;
    assert_eq!(fixture[at], 2, "the fixture is 64-bit");
    for (precision, code) in [(0, "decode"), (255, "decode"), (3, "unsupported")] {
        let mut bytes = fixture.clone();
        bytes[at] = precision;
        assert_code(
            &decode_error(bytes),
            code,
            &format!("precision {precision}"),
        );
    }
}

/// The objects of a Zarr array folder, with `patch` applied to each chunk.
fn zarr_array(dir: &str, patch: impl Fn(&mut Vec<u8>)) -> MemoryObjects {
    MemoryObjects::from_iter(std::fs::read_dir(dir).expect("the fixture").map(|entry| {
        let path = entry.expect("entry").path();
        let key = path.file_name().unwrap().to_string_lossy().into_owned();
        let mut bytes = std::fs::read(&path).expect("read");
        if !key.starts_with('.') {
            patch(&mut bytes);
        }
        (key, bytes)
    }))
}

/// The error reading the first chunk of a patched array gives.
fn slice_error(objects: MemoryObjects) -> Error {
    let session = Session::open_store(objects).expect("opens");
    let v = &session.variables()[0];
    session
        .decode_slice(v.index, 0, 1, &[0, 0], &DecodeOptions::default())
        .expect_err("the patched chunks are refused")
}

/// A blosc buffer naming compressor format 5, which the version-2 container
/// does not define, and a gzip member with method 9, which RFC 1952 does not.
/// The blosc array is one whose chunk blosc compressed: a buffer it stored
/// verbatim never reads its compressor.
#[test]
fn an_undefined_zarr_compressor_is_decode() {
    let dir = "../fieldglass-zarr/tests/fixtures";
    let blosc = zarr_array(&format!("{dir}/blosc_multiblock"), |b| {
        assert_eq!(b[2] & 0x02, 0, "the chunk is compressed");
        b[2] = (b[2] & 0x1F) | (5 << 5);
    });
    assert_code(&slice_error(blosc), "decode", "blosc format 5");
    let gzip = zarr_array(&format!("{dir}/gzip"), |b| b[2] = 9);
    assert_code(&slice_error(gzip), "decode", "gzip method 9");
}

/// `hdf5_no_userblock_earliest.h5` with the version and class octet of its
/// float32 datatype message set to `version_and_class`. The fixture's
/// version-1 object headers carry no checksum, so the patched class is what
/// the reader meets.
fn hdf5_with_class(version_and_class: u8) -> Vec<u8> {
    let mut bytes =
        std::fs::read("../fieldglass-netcdf/tests/fixtures/hdf5_no_userblock_earliest.h5").unwrap();
    // A little-endian IEEE float32 datatype message, version 1.
    let float32 = [
        0x11, 0x20, 0x1F, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x17, 0x08, 0x00,
        0x17, 0x7F, 0x00, 0x00, 0x00,
    ];
    let at = bytes
        .windows(float32.len())
        .position(|w| w == float32)
        .expect("a float32 datatype");
    bytes[at] = version_and_class;
    bytes
}

/// An HDF5 datatype message of class 12, which the format does not define
/// (specification version 4.0 defines classes 0 to 11). The whole file fails
/// to open, as for any other damaged datatype message.
#[test]
fn a_reserved_hdf5_datatype_class_is_decode() {
    Session::open(hdf5_with_class(0x11)).expect("the unpatched file opens");
    let err = Session::open(hdf5_with_class(0x1C)).expect_err("the reserved class is refused");
    assert_code(&err, "decode", "class 12");
}

/// Class 11, complex, is valid HDF5 2.0 (datatype message version 5) that
/// this build does not read: the file opens and the dataset is left out,
/// named as a type Fieldglass doesn't read.
#[test]
fn a_complex_hdf5_dataset_is_left_out_not_a_failed_open() {
    let unpatched = Session::open(hdf5_with_class(0x11)).expect("opens");
    let session = Session::open(hdf5_with_class(0x5B)).expect("a complex dataset opens");
    let left_out = session.left_out();
    assert_eq!(
        left_out.len(),
        unpatched.left_out().len() + 1,
        "{left_out:?}"
    );
    assert!(
        left_out
            .iter()
            .any(|l| l.reason.contains("class 11 (complex)")),
        "{left_out:?}"
    );
}
