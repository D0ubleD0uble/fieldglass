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

/// `bytes` with `value` written at `at`.
fn patched(bytes: &[u8], at: usize, value: &[u8]) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    bytes[at..at + value.len()].copy_from_slice(value);
    bytes
}

/// `bytes` claiming GRIB2 master tables `version` in §1 (octet 10).
fn with_tables_version(bytes: &[u8], version: u8) -> Vec<u8> {
    patched(bytes, grib2_section(bytes, 1) + 9, &[version])
}

/// A template number is `unsupported` whether Code Table 5.0 or 3.1 defines
/// it, reserves it or codes it missing: a later edition can define a reserved
/// one, so the file may be valid and only not read here. GRIB1's data
/// representation type (ON388 Table 6) is the same field, and answers the
/// same.
#[test]
fn a_template_number_this_build_does_not_read_is_unsupported() {
    let fixture = std::fs::read(format!("{GRIB2}/regular_latlon_surface.grib2")).unwrap();
    // §5 octets 10-11: 5.5, 5.39 and 5.49 are reserved, 65535 is missing.
    let drs = grib2_section(&fixture, 5) + 9;
    for n in [5u16, 39, 49, 65_535] {
        let err = decode_error(patched(&fixture, drs, &n.to_be_bytes()));
        assert_code(&err, "unsupported", &format!("template 5.{n}"));
    }
    // §3 octets 13-14: 3.7 is reserved, 3.204 defined and not read, 65535
    // missing.
    let gds = grib2_section(&fixture, 3) + 12;
    for n in [7u16, 204, 65_535] {
        let err = decode_error(patched(&fixture, gds, &n.to_be_bytes()));
        assert_code(&err, "unsupported", &format!("template 3.{n}"));
        assert!(
            err.message()
                .contains(&format!("template 3.{n} is not one")),
            "{}",
            err.message()
        );
    }

    let fixture =
        std::fs::read("../fieldglass-grib1/tests/fixtures/ieee64_cmc_wind.grib1").unwrap();
    let pds_len = u32::from_be_bytes([0, fixture[8], fixture[9], fixture[10]]) as usize;
    // GDS octet 6. 13 (oblique Lambert) is defined and not read, 99 is not
    // defined.
    let at = 8 + pds_len + 5;
    for t in [13u8, 99] {
        let err = decode_error(patched(&fixture, at, &[t]));
        assert_code(&err, "unsupported", &format!("GRIB1 grid type {t}"));
    }
}

/// A modeled template with a count coded missing is still damage: the
/// template-number rule does not reach it.
#[test]
fn a_grid_with_its_size_coded_missing_is_still_decode() {
    let fixture = std::fs::read(format!("{GRIB2}/regular_latlon_surface.grib2")).unwrap();
    // Template 3.0 Nj, octets 35-38 of §3.
    let at = grib2_section(&fixture, 3) + 34;
    let err = decode_error(patched(&fixture, at, &u32::MAX.to_be_bytes()));
    assert_code(&err, "decode", "Nj missing");
}

/// §1 octet 10 names the edition of the WMO tables a message follows. A value
/// version 35 reserves is damage in a message that follows version 35 or
/// earlier (0 is the experimental tables), and a valid value Fieldglass
/// doesn't read in one that follows a newer version, which may define it, or
/// that states 255, only local tables in use (GRIB2 §1 note 2). Missing and
/// local use do not depend on the edition.
#[test]
fn a_reserved_value_in_a_newer_tables_edition_is_unsupported() {
    let spd = std::fs::read(format!("{GRIB2}/complex_spd2_regular_latlon.grib2")).unwrap();
    let order = grib2_section(&spd, 5) + 47;
    let ieee = std::fs::read(format!("{GRIB2}/ieee32_regular_latlon.grib2")).unwrap();
    let precision = grib2_section(&ieee, 5) + 11;
    for (version, reserved) in [
        (0, "decode"),
        (34, "decode"),
        (35, "decode"),
        (255, "unsupported"),
        (36, "unsupported"),
        (254, "unsupported"),
    ] {
        let spd = with_tables_version(&spd, version);
        let ieee = with_tables_version(&ieee, version);
        let what = |s: &str| format!("{s} under version {version}");
        assert_code(
            &decode_error(patched(&spd, order, &[3])),
            reserved,
            &what("order 3"),
        );
        assert_code(
            &decode_error(patched(&ieee, precision, &[0])),
            reserved,
            &what("precision 0"),
        );
        assert_code(
            &decode_error(patched(&spd, order, &[255])),
            "decode",
            &what("order 255"),
        );
        assert_code(
            &decode_error(patched(&spd, order, &[192])),
            "unsupported",
            &what("order 192"),
        );
    }
    let err = decode_error(patched(&with_tables_version(&spd, 40), order, &[3]));
    assert!(
        err.message().contains("version 35") && err.message().contains("version 40"),
        "{}",
        err.message()
    );
    let err = decode_error(patched(&with_tables_version(&spd, 255), order, &[3]));
    assert!(
        err.message().contains("only local tables"),
        "{}",
        err.message()
    );
}

/// `healpix_n4_ring.grib2` with §3 octet `octet` set to `value` and §1
/// claiming tables `version`.
fn healpix(octet: usize, value: u8, version: u8) -> Vec<u8> {
    let bytes = std::fs::read(format!("{GRIB2}/healpix_n4_ring.grib2")).unwrap();
    let bytes = with_tables_version(&bytes, version);
    patched(&bytes, grib2_section(&bytes, 3) + octet - 1, &[value])
}

/// The HEALPix placement refusals follow the same rule: a grid point position
/// (Code Table 3.8) or scanning bits (Flag Table 3.13) reserved in version 35
/// are `refused` there and `unsupported` under a newer edition or local
/// tables only. An ordering (Code Table 3.12) refuses the message when it is
/// read: reserved is damage up to version 35, and local use is valid and not
/// read. 255 is that table's own missing, damage under any version.
#[test]
fn a_reserved_healpix_value_follows_the_tables_edition() {
    use fieldglass::Placement::{Refused, Unsupported};
    for (what, octet, value, version, want) in [
        ("position 6", 40, 6, 35, Refused),
        ("position 6", 40, 6, 36, Unsupported),
        ("position 6", 40, 6, 255, Unsupported),
        ("position 255", 40, 255, 36, Refused),
        ("position 255", 40, 255, 255, Refused),
        ("scan bit 8", 42, 0x01, 35, Refused),
        ("scan bit 8", 42, 0x01, 36, Unsupported),
        ("scan bit 8", 42, 0x01, 255, Unsupported),
    ] {
        let session = Session::open(healpix(octet, value, version)).expect("opens");
        let info = session.message(0).expect("listed");
        assert_eq!(info.placement, want, "{what} under version {version}");
        let err = session
            .decode(0, &DecodeOptions::default())
            .expect_err(what);
        let code = if want == Refused {
            "decode"
        } else {
            "unsupported"
        };
        assert_eq!(err.code(), code, "{what} under version {version}: {err}");
    }
    for (ordering, version, code) in [
        (7, 35, "decode"),
        (255, 36, "decode"),
        (255, 255, "decode"),
        (7, 36, "unsupported"),
        (7, 255, "unsupported"),
        (200, 35, "unsupported"),
    ] {
        let err = Session::open(healpix(41, ordering, version))
            .expect_err("the ordering is refused when the message is read");
        assert_eq!(
            err.code(),
            code,
            "ordering {ordering} under version {version}: {err}"
        );
    }
}

/// A spectral truncation that is not triangular is valid (WMO also defines
/// rhomboidal and trapezoidal ones) and not decoded here, in both editions.
#[test]
fn a_truncation_that_is_not_triangular_is_unsupported() {
    // §3.50 M, octets 23-26.
    let simple = std::fs::read(format!("{GRIB2}/spectral_simple_t63.grib2")).unwrap();
    let complex = std::fs::read(format!("{GRIB2}/spectral_complex_t63.grib2")).unwrap();
    for (what, fixture) in [("5.50", simple), ("5.51", complex)] {
        let at = grib2_section(&fixture, 3) + 22;
        let err = decode_error(patched(&fixture, at, &62u32.to_be_bytes()));
        assert_code(&err, "unsupported", what);
        assert!(
            err.message().contains("only a triangular truncation"),
            "{what}: {}",
            err.message()
        );
    }
    // GRIB1 GDS octets 11-12 hold M.
    let fixture =
        std::fs::read("../fieldglass-grib1/tests/fixtures/spectral_simple_t63.grib1").unwrap();
    let pds_len = u32::from_be_bytes([0, fixture[8], fixture[9], fixture[10]]) as usize;
    let at = 8 + pds_len + 10;
    assert_eq!(fixture[at..at + 2], 63u16.to_be_bytes(), "M = 63");
    let err = decode_error(patched(&fixture, at, &62u16.to_be_bytes()));
    assert_code(&err, "unsupported", "GRIB1");
    assert!(
        err.message().contains("only a triangular truncation"),
        "{}",
        err.message()
    );
}

/// §3 octet 12 (Code Table 3.11) says what a reduced grid's list of numbers
/// holds. Latitudes (3) are valid and not read here. A value the table
/// reserves follows the edition rule, and missing (255) is damage. Numbers
/// of points (1 and 2), and 0 with a list present, which eccodes reads the
/// same way, decode.
#[test]
fn a_reduced_grid_list_is_read_only_as_numbers_of_points() {
    let fixture = std::fs::read(format!("{GRIB2}/reduced_gaussian_pressure_level.grib2")).unwrap();
    let at = grib2_section(&fixture, 3) + 11;
    assert!(
        matches!(fixture[at], 1 | 2),
        "the fixture's list counts points"
    );
    for value in [0u8, 1, 2] {
        let session = Session::open(patched(&fixture, at, &[value])).expect("opens");
        assert_eq!(
            session.message(0).expect("listed").placement,
            fieldglass::Placement::Placed,
            "3.11 code {value}"
        );
        session
            .decode(0, &DecodeOptions::default())
            .unwrap_or_else(|e| panic!("3.11 code {value}: {e}"));
    }
    for (value, version, code) in [
        (3u8, 35u8, "unsupported"),
        (3, 36, "unsupported"),
        (4, 35, "decode"),
        (200, 35, "decode"),
        (4, 36, "unsupported"),
        (200, 255, "unsupported"),
        (255, 35, "decode"),
        (255, 36, "decode"),
    ] {
        let bytes = patched(&with_tables_version(&fixture, version), at, &[value]);
        // Listed with no grid size, and nothing to place, as the CHANGELOG
        // promises: the list is not read as numbers of points.
        let info = Session::open(bytes.clone())
            .expect("opens")
            .message(0)
            .expect("listed");
        let grid = info.grid.as_ref().expect("§3 declares a grid");
        assert_eq!(
            (grid.ni, grid.nj, info.placement),
            (None, None, fieldglass::Placement::NoRaster),
            "3.11 code {value} under version {version}"
        );
        let err = decode_error(bytes);
        assert_code(
            &err,
            code,
            &format!("3.11 code {value} under version {version}"),
        );
    }
}

/// A GRIB1 message with no grid description: the PDS grid number (octet 7)
/// names the grid. 255 says the grid is in the grid description, so a message
/// without one is damaged. Any other number is a predefined grid, and one
/// this build does not know is valid and not read. `decode` and `place` say
/// the same.
#[test]
fn a_grib1_message_with_no_grid_is_decode_only_at_grid_255() {
    for (number, code) in [(255u8, "decode"), (7, "unsupported")] {
        const BDS_LEN: usize = 12;
        let total_len = 8 + 28 + BDS_LEN + 4;
        let mut msg = b"GRIB".to_vec();
        msg.extend_from_slice(&[0, 0, total_len as u8, 1]);
        let mut pds = [0u8; 28];
        pds[2] = 28; // section length
        pds[6] = number; // octet 7: grid number
        msg.extend_from_slice(&pds);
        msg.extend_from_slice(&[0u8; BDS_LEN]);
        msg.extend_from_slice(b"7777");
        let session = Session::open(msg).expect("opens");
        let err = session
            .decode(0, &DecodeOptions::default())
            .expect_err("no grid to decode onto");
        assert_eq!(err.code(), code, "decode, grid {number}: {err}");
        let err = session.place_message(0).expect_err("no grid to place");
        assert_eq!(err.code(), code, "place, grid {number}: {err}");
    }
}
