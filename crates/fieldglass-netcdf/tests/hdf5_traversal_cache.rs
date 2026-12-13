//! A warm HDF5 reader answers exactly what a cold one does (#414).
//!
//! The traversal memo has to be a pure memo: a warm reader must decode every
//! variable to exactly the values a cold reader does, byte for byte, including
//! the errors it returns for datasets outside the decoded subset.
//!
//! The tests that count structure walks (`Hdf5Probe::traversals`) moved into
//! `src/hdf5/cache.rs` (#1076), since the counter is crate-private.

use fieldglass_netcdf::NetcdfReader;

/// Every NetCDF-4 / HDF5 fixture in the crate, across the object-header
/// versions, link layouts, and chunk indexes the reader decodes.
const FIXTURES: &[(&str, &[u8])] = &[
    (
        "hdf5_v1_symboltable.h5",
        include_bytes!("fixtures/hdf5_v1_symboltable.h5"),
    ),
    (
        "hdf5_v2_linkinfo.h5",
        include_bytes!("fixtures/hdf5_v2_linkinfo.h5"),
    ),
    (
        "hdf5_btreev2_multilevel.h5",
        include_bytes!("fixtures/hdf5_btreev2_multilevel.h5"),
    ),
    (
        "hdf5_child_indirect.h5",
        include_bytes!("fixtures/hdf5_child_indirect.h5"),
    ),
    (
        "hdf5_v4_chunk_index.h5",
        include_bytes!("fixtures/hdf5_v4_chunk_index.h5"),
    ),
    (
        "hdf5_v2_btree_index.h5",
        include_bytes!("fixtures/hdf5_v2_btree_index.h5"),
    ),
    (
        "hdf5_ea_chunk_index.h5",
        include_bytes!("fixtures/hdf5_ea_chunk_index.h5"),
    ),
    (
        "hdf5_ea_filtered.h5",
        include_bytes!("fixtures/hdf5_ea_filtered.h5"),
    ),
    (
        "hdf5_implicit_index.h5",
        include_bytes!("fixtures/hdf5_implicit_index.h5"),
    ),
    (
        "netcdf4_dimscale.nc",
        include_bytes!("fixtures/netcdf4_dimscale.nc"),
    ),
    (
        "netcdf4_grouped.nc",
        include_bytes!("fixtures/netcdf4_grouped.nc"),
    ),
    (
        "missing_value_nc4.nc",
        include_bytes!("fixtures/missing_value_nc4.nc"),
    ),
    (
        "goes16_abi_cmip.nc",
        include_bytes!("fixtures/goes16_abi_cmip.nc"),
    ),
];

fn reader(bytes: &[u8]) -> NetcdfReader {
    NetcdfReader::from_bytes(bytes.to_vec()).expect("fixture parses")
}

/// How many datasets the file holds, in decode-index order.
fn dataset_count(reader: &NetcdfReader) -> usize {
    (0..)
        .take_while(|&i| reader.variable_shape(i).is_ok() || reader.decode_variable_raw(i).is_ok())
        .count()
}

/// Decode results as comparable text, so a mismatch names the fixture, the
/// variable, and whether the two runs disagreed on the value or on the error.
fn decode_all(reader: &NetcdfReader, count: usize) -> Vec<String> {
    (0..count)
        .map(|i| match reader.decode_variable_raw(i) {
            Ok(values) => format!("ok:{values:?}"),
            Err(e) => format!("err:{e}"),
        })
        .collect()
}

/// The memo must not be observable in any answer. A reader that has already
/// decoded everything, resolved metadata, and read every shape has a fully warm
/// cache; it must still produce exactly what a cold reader produces.
#[test]
fn a_warm_reader_decodes_what_a_cold_one_does() {
    for (name, bytes) in FIXTURES {
        let cold = reader(bytes);
        let count = dataset_count(&cold);
        let expected = decode_all(&cold, count);
        let cold_meta = format!("{:?}", cold.hdf5_metadata());
        let cold_shapes: Vec<String> = (0..count)
            .map(|i| format!("{:?}", cold.variable_shape(i)))
            .collect();

        // Warm every cache line the reader has, in a different order than the
        // cold run took, then re-ask for everything.
        let warm = reader(bytes);
        let _ = warm.hdf5_metadata();
        for i in (0..count).rev() {
            let _ = warm.variable_shape(i);
            let _ = warm.decode_variable_raw(i);
        }

        assert_eq!(decode_all(&warm, count), expected, "{name}: decoded values");
        assert_eq!(
            format!("{:?}", warm.hdf5_metadata()),
            cold_meta,
            "{name}: metadata"
        );
        let warm_shapes: Vec<String> = (0..count)
            .map(|i| format!("{:?}", warm.variable_shape(i)))
            .collect();
        assert_eq!(warm_shapes, cold_shapes, "{name}: shapes");
    }
}
