//! Which variables read as whole numbers (#1950): `VariableInfo::whole_numbers`
//! is true for a variable stored as integers that no `scale_factor` or
//! `add_offset` unpacks, and for nothing else, so a host writes `799` where a
//! float field is written `799.00`. A GRIB field is always decoded to floats
//! and has no such flag. Paths are relative for the `wasm32-wasip1` run.

#![cfg(all(feature = "netcdf", feature = "zarr", feature = "geotiff"))]

use fieldglass::{MemoryObjects, Session, VariableInfo};

const HDF5_INT32: &[u8] =
    include_bytes!("../../fieldglass-netcdf/tests/fixtures/hdf5_szip2_h5repack.h5");
const CF_PACKED: &[u8] = include_bytes!("../../fieldglass-netcdf/tests/fixtures/cf_packed_data.nc");
const ERSST: &[u8] =
    include_bytes!("../../fieldglass-netcdf/tests/fixtures/ersst_v5_187001_cdf1.nc");

fn variable(vars: &[VariableInfo], name: &str) -> VariableInfo {
    vars.iter()
        .find(|v| v.name.trim_start_matches('/') == name)
        .unwrap_or_else(|| panic!("{name} not listed"))
        .clone()
}

/// A Zarr v2 store of one 2 x 2 array of `dtype`, with `attrs` as its `.zattrs`.
fn store(dtype: &str, attrs: &str) -> MemoryObjects {
    let array = format!(
        r#"{{"zarr_format":2,"shape":[2,2],"chunks":[2,2],"dtype":"{dtype}","compressor":null,"fill_value":null,"order":"C","filters":null}}"#
    );
    MemoryObjects::from_iter(vec![
        (".zgroup".to_string(), br#"{"zarr_format":2}"#.to_vec()),
        ("a/.zarray".to_string(), array.into_bytes()),
        ("a/.zattrs".to_string(), attrs.as_bytes().to_vec()),
        ("a/0.0".to_string(), vec![0u8; 16]),
    ])
}

#[test]
fn an_unscaled_hdf5_integer_is_whole() {
    let vars = Session::open(HDF5_INT32.to_vec())
        .expect("opens")
        .variables();
    let v = variable(&vars, "dset_szip");
    assert_eq!(v.dtype, "int");
    assert!(v.whole_numbers);
}

#[test]
fn a_scaled_integer_and_a_float_are_not() {
    // int16 with scale_factor and add_offset: unpacked to floats.
    let packed = Session::open(CF_PACKED.to_vec())
        .expect("opens")
        .variables();
    let temp = variable(&packed, "temp");
    assert_eq!(temp.dtype, "short");
    assert!(
        !temp.whole_numbers,
        "a scaled integer reads as the physical float it is"
    );
    // float32.
    let floats = Session::open(ERSST.to_vec()).expect("opens").variables();
    let sst = variable(&floats, "sst");
    assert_eq!(sst.dtype, "float");
    assert!(!sst.whole_numbers);
}

#[test]
fn zarr_follows_the_same_rule() {
    let plain = r#"{"_ARRAY_DIMENSIONS":["y","x"]}"#;
    let scaled = r#"{"_ARRAY_DIMENSIONS":["y","x"],"scale_factor":0.5}"#;
    let fractional_offset = r#"{"_ARRAY_DIMENSIONS":["y","x"],"add_offset":10.5}"#;
    // Whole scale and offset unpack to whole numbers (CF: the unpacked type is
    // the attribute's).
    let whole_scale = r#"{"_ARRAY_DIMENSIONS":["y","x"],"scale_factor":2,"add_offset":10}"#;
    for (dtype, attrs, whole) in [
        ("<i4", plain, true),
        ("|u1", plain, true),
        ("<i4", scaled, false),
        ("<i4", fractional_offset, false),
        ("<i4", whole_scale, true),
        ("<f8", plain, false),
    ] {
        let vars = Session::open_store(store(dtype, attrs))
            .expect("opens")
            .variables();
        assert_eq!(variable(&vars, "a").whole_numbers, whole, "{dtype} {attrs}");
    }
}
