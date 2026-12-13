//! HDF5 half-precision floats, NumPy's `f2` (issue #2064).
//!
//! libhdf5 stores `<f2` and `>f2` as a two-byte floating-point datatype with
//! the IEEE 754 binary16 layout. NetCDF defines no `nc_type` for it, so the
//! reader names it [`NcType::Float16`], `float16`, as the GeoTIFF reader
//! names a GDAL `Float16` band, and reads each element as the value it holds.
//!
//! `hdf5_float16.h5` is built by `tools/build_hdf5_fixtures.py`
//! (`build_float16`) with h5py, and its oracle holds what h5py reads back,
//! each element as its 16 bits. This file reads them through the reader:
//! contiguous and chunked (gzip and shuffle at element size 2), both byte
//! orders, the Fill Value message unwritten chunks read as, a `_FillValue`
//! attribute that masks, and attribute values. Each half is checked against
//! a value worked out here from the IEEE 754 definition, not by the crate's
//! conversion.

mod hdf5_support;

use std::collections::BTreeMap;

use fieldglass_core::array::ElementType;
use fieldglass_netcdf::{NcType, NetcdfReader};
use hdf5_support::dataset_names;
use serde_json::Value;

const FIXTURE: &[u8] = include_bytes!("fixtures/hdf5_float16.h5");
const ORACLE: &str = include_str!("fixtures/hdf5_float16.h5.oracle.json");

fn oracle() -> Value {
    serde_json::from_str(ORACLE).expect("oracle parses")
}

/// A half's value from IEEE 754 binary16: (-1)^s x fraction x 2^-24 for
/// exponent 0, (-1)^s x (1024 + fraction) x 2^(e - 25) for exponents 1 to
/// 30, an infinity or a NaN for 31. Arithmetic, not bits, so it checks the
/// crate's conversion rather than repeating it.
fn half_by_definition(bits: u16) -> f64 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let fraction = f64::from(bits & 0x03ff);
    match exponent {
        0 => sign * fraction * 2f64.powi(-24),
        31 if fraction == 0.0 => sign * f64::INFINITY,
        31 => f64::NAN,
        e => sign * (1024.0 + fraction) * 2f64.powi(e - 25),
    }
}

/// Whether a decoded value is the half: the same number, sign of zero
/// included, or a NaN for a NaN.
fn is_half(got: f64, bits: u16) -> bool {
    let want = half_by_definition(bits);
    if want.is_nan() {
        got.is_nan()
    } else {
        got.to_bits() == want.to_bits()
    }
}

fn bits_of(entry: &Value, key: &str) -> Vec<u16> {
    entry[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| u16::try_from(v.as_u64().unwrap()).unwrap())
        .collect()
}

/// Every dataset through the reader, keyed by name.
fn decode_all() -> BTreeMap<String, Vec<Option<f64>>> {
    let reader = NetcdfReader::from_bytes(FIXTURE.to_vec()).expect("recognized HDF5");
    dataset_names(&reader)
        .into_iter()
        .enumerate()
        .map(|(index, name)| {
            let values = reader
                .decode_variable_raw(index)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, values)
        })
        .collect()
}

/// The acceptance criterion: every dataset, contiguous and chunked, little-
/// and big-endian, decodes to what h5py reads, with the cells equal to a
/// `_FillValue` attribute masked and nothing else.
#[test]
fn every_half_dataset_decodes_like_h5py() {
    let oracle = oracle();
    let decoded = decode_all();
    let objects = oracle["objects"].as_object().unwrap();
    assert_eq!(decoded.len(), objects.len());
    for (name, entry) in objects {
        let got = &decoded[name];
        let want = bits_of(entry, "value_bits");
        assert_eq!(got.len(), want.len(), "{name}");
        let fill = entry["fill_value_attribute_bits"]
            .as_u64()
            .map(|b| u16::try_from(b).unwrap());
        for (i, (got, &bits)) in got.iter().zip(&want).enumerate() {
            if Some(bits) == fill {
                assert_eq!(*got, None, "{name}[{i}] equals _FillValue");
            } else {
                let got = got.unwrap_or_else(|| panic!("{name}[{i}] masked"));
                assert!(
                    is_half(got, bits),
                    "{name}[{i}]: {got} is not half {bits:#06x}"
                );
            }
        }
    }
}

/// What the fixture claims is in it, so the test above can't pass against a
/// file libhdf5 wrote some other way.
#[test]
fn the_fixture_holds_what_it_claims() {
    let oracle = oracle();
    let o = &oracle["objects"];
    for entry in o.as_object().unwrap().values() {
        assert_eq!(entry["size_bytes"], 2);
        assert_eq!(entry["fields"], serde_json::json!([15, 10, 5, 0, 10]));
        assert_eq!(entry["exponent_bias"], 15);
    }
    assert_eq!(o["half_le_contiguous"]["dtype"], "<f2");
    assert_eq!(o["half_be_contiguous"]["dtype"], ">f2");
    assert_eq!(o["half_be_chunked"]["dtype"], ">f2");
    assert_eq!(o["half_le_contiguous"]["layout"], "contiguous");
    assert_eq!(
        o["half_chunked_fill"]["filters"],
        serde_json::json!(["shuffle", "deflate"])
    );
    // Some chunks are unwritten, so the Fill Value message is read.
    assert_eq!(o["half_chunked_fill"]["stored_chunks"], 3);
    assert_eq!(o["half_be_chunked"]["stored_chunks"], 1);
    // -9999 is no half: h5py stores -10000.
    assert_eq!(o["half_chunked_fill"]["fill_value_bits"], 0xf0e2);
    assert_eq!(o["half_chunked_fill"]["fill_value_attribute_bits"], 0xf0e2);
    assert_eq!(o["half_be_chunked"]["fill_value_bits"], 0x3800);
    let specials = bits_of(&o["half_le_contiguous"], "value_bits");
    for wanted in [
        0x8000, 0x0001, 0x83ff, 0x7bff, 0x7c00, 0xfc00, 0x7e00, 0x7c01, 0xf0e2,
    ] {
        assert!(specials.contains(&wanted), "{wanted:#06x}");
    }
}

/// The edge cases by value, spelled out: subnormals, signed zero, the
/// largest half, infinities, NaN, the same in both byte orders.
#[test]
fn subnormals_infinities_and_nan_decode_per_ieee_754() {
    let decoded = decode_all();
    for name in ["half_le_contiguous", "half_be_contiguous"] {
        let v = &decoded[name];
        assert_eq!(v[0], Some(0.0));
        assert!(v[1].unwrap() == 0.0 && v[1].unwrap().is_sign_negative());
        assert_eq!(v[2], Some(2f64.powi(-24)), "{name}: smallest subnormal");
        assert_eq!(v[3], Some(-(2f64.powi(-24))));
        assert_eq!(
            v[6],
            Some(1023.0 * 2f64.powi(-24)),
            "{name}: largest subnormal"
        );
        assert_eq!(v[8], Some(2f64.powi(-14)), "{name}: smallest normal");
        assert_eq!(v[10], Some(1.0));
        assert_eq!(v[13], Some(65504.0));
        assert_eq!(v[15], Some(f64::INFINITY));
        assert_eq!(v[16], Some(f64::NEG_INFINITY));
        for nan in [17, 18, 19, 20, 21] {
            assert!(v[nan].unwrap().is_nan(), "{name}[{nan}]");
        }
    }
    // Only the little-endian one carries `_FillValue`; -10000 is cell 23.
    assert_eq!(decoded["half_le_contiguous"][23], None);
    assert_eq!(decoded["half_be_contiguous"][23], Some(-10_000.0));
}

/// Unwritten chunks read as the Fill Value message, a half: -10000 masks
/// under the `_FillValue` attribute of the same value, and 0.5, with no
/// attribute, is data.
#[test]
fn unwritten_chunks_read_as_the_half_fill_value() {
    let decoded = decode_all();
    let chunked = &decoded["half_chunked_fill"];
    // Rows 2 and 3 were never written, nor the right half of rows 4 and 5.
    assert!(chunked[16..32].iter().all(Option::is_none));
    assert!(chunked[36..40].iter().all(Option::is_none));
    assert!(chunked[44..48].iter().all(Option::is_none));
    assert!(
        chunked[32..36]
            .iter()
            .chain(&chunked[40..44])
            .all(Option::is_some)
    );
    assert_eq!(chunked[1], Some(0.333_251_953_125));
    let be = &decoded["half_be_chunked"];
    assert_eq!(
        &be[..6],
        &[
            Some(1.0),
            Some(-2.5),
            Some(3.25),
            Some(0.5),
            Some(0.5),
            Some(0.5)
        ]
    );
    assert_eq!(
        &be[6..9],
        &[Some(2f64.powi(-24)), Some(f64::NEG_INFINITY), Some(7.0)]
    );
    assert!(be[12..].iter().all(|&v| v == Some(0.5)));
}

/// A half dataset is a `float16` variable, and a half attribute reads as its
/// values, the numbers and the display text alike.
#[test]
fn a_half_is_described_as_float16() {
    let oracle = oracle();
    let reader = NetcdfReader::from_bytes(FIXTURE.to_vec()).unwrap();
    let meta = reader.hdf5_metadata().unwrap();
    assert!(meta.unsupported.is_empty(), "{:?}", meta.unsupported);
    assert_eq!(meta.variables.len(), 4);
    for v in &meta.variables {
        assert_eq!(v.nc_type, NcType::Float16, "{}", v.name);
        assert_eq!(v.nc_type.name(), "float16");
        assert_eq!(v.nc_type.element_type(), ElementType::Float(16));
    }
    let attr = meta
        .global_attributes
        .iter()
        .find(|a| a.name == "half_attr")
        .unwrap();
    assert_eq!(attr.nc_type(), NcType::Float16);
    let want: Vec<f64> = bits_of(&oracle["attributes"], "half_attr")
        .into_iter()
        .map(half_by_definition)
        .collect();
    assert_eq!(attr.values, want);
    assert_eq!(want, [1.5, 2f64.powi(-24), 65504.0, f64::NEG_INFINITY]);
    // Each as the shortest decimal that is the half, as NumPy prints it.
    assert_eq!(attr.value, "1.5, 0.00000006, 65504, -inf");
}
