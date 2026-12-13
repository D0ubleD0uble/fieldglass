//! Enumerates the root group's children for both bundled HDF5 fixtures (issue
//! #38) and pins the result against `h5dump -n`.
//!
//! The v1 fixture (`libver='earliest'`) exercises the legacy **symbol-table**
//! path (local heap + B-tree v1 + `SNOD`); the v2 fixture (`libver='v110'`)
//! exercises the modern **dense link** path (fractal heap + B-tree v2).

use fieldglass_netcdf::{FieldglassError, NetcdfReader};

const V1_SYMBOLTABLE: &[u8] = include_bytes!("fixtures/hdf5_v1_symboltable.h5");
const V2_LINKINFO: &[u8] = include_bytes!("fixtures/hdf5_v2_linkinfo.h5");

/// The root group's datasets in listing (decode-index) order, checked to be
/// every dataset the file holds: none left out as unsupported, and the decode
/// index running out exactly past the last.
fn dataset_names(bytes: &[u8]) -> Vec<String> {
    let reader = NetcdfReader::from_bytes(bytes.to_vec()).expect("recognized HDF5");
    let meta = reader.hdf5_metadata().expect("metadata resolves");
    assert!(
        meta.unsupported.is_empty(),
        "every dataset is described: {:?}",
        meta.unsupported
    );
    let mut vars = meta.variables;
    vars.sort_by_key(|v| v.decode_index);
    let indices: Vec<usize> = vars.iter().map(|v| v.decode_index).collect();
    assert_eq!(indices, (0..vars.len()).collect::<Vec<_>>());
    match reader.decode_variable_raw(vars.len()) {
        Err(FieldglassError::OutOfRange { index, bound }) => {
            assert_eq!((index, bound), (vars.len(), vars.len()));
        }
        other => panic!("expected the listing to end at {}: {other:?}", vars.len()),
    }
    vars.into_iter().map(|v| v.name).collect()
}

/// v1 symbol-table layout: 9 datasets, matching `h5dump -n`.
#[test]
fn v1_root_children() {
    let names = dataset_names(V1_SYMBOLTABLE);
    assert_eq!(
        names,
        vec![
            "compressed",
            "label",
            "masked",
            "record",
            "scalar_i32",
            "temp_be_i32",
            "temp_f32",
            "temp_f64",
            "temp_i32",
        ],
    );
}

/// v2 dense-link layout: 10 datasets, matching `h5dump -n`.
#[test]
fn v2_root_children() {
    let names = dataset_names(V2_LINKINFO);
    assert_eq!(
        names,
        vec![
            "chunked",
            "dense_attrs",
            "label",
            "masked",
            "record",
            "scalar_i32",
            "temp_be_i32",
            "temp_f32",
            "temp_f64",
            "temp_i32",
        ],
    );
}
