//! Helpers the integration tests share, over the crate's public API only.
//!
//! The tests used to reach the HDF5 and classic internals (`list_root_children`,
//! `parse_header`, ...) directly. Those are crate-private since #1076, so the
//! tests go through [`NetcdfReader`] the way a caller does.

// Each test binary uses a different part of this module.
#![allow(dead_code)]

use fieldglass_netcdf::{ByteSource, ClassicHeader, Hdf5Probe, NetcdfBacking, NetcdfReader};

/// The reader over `bytes`, which must open.
pub(crate) fn reader(bytes: &[u8]) -> NetcdfReader {
    NetcdfReader::from_bytes(bytes.to_vec()).expect("the fixture opens")
}

/// The classic header behind `reader`, which must be a classic file.
pub(crate) fn classic_header<S: ByteSource>(reader: &NetcdfReader<S>) -> &ClassicHeader {
    match reader.backing() {
        NetcdfBacking::Classic(header) => header,
        other => panic!("expected a classic backing, got {}", other.label()),
    }
}

/// The HDF5 probe behind `reader`, which must be a NetCDF-4 / HDF5 file.
pub(crate) fn hdf5_probe<S: ByteSource>(reader: &NetcdfReader<S>) -> &Hdf5Probe {
    match reader.backing() {
        NetcdfBacking::Hdf5(probe) => probe,
        other => panic!("expected an HDF5 backing, got {}", other.label()),
    }
}

/// The decode index of the HDF5 variable called `name`, from the resolved
/// metadata: the index [`NetcdfReader::decode_variable_raw`] takes.
pub(crate) fn decode_index<S: ByteSource>(reader: &NetcdfReader<S>, name: &str) -> usize {
    reader
        .hdf5_metadata()
        .expect("the metadata resolves")
        .variables
        .iter()
        .find(|v| v.name == name)
        .unwrap_or_else(|| panic!("no variable {name}"))
        .decode_index
}

/// The names of the HDF5 variables, in decode-index order.
pub(crate) fn variable_names<S: ByteSource>(reader: &NetcdfReader<S>) -> Vec<String> {
    let mut vars = reader
        .hdf5_metadata()
        .expect("the metadata resolves")
        .variables;
    vars.sort_by_key(|v| v.decode_index);
    vars.into_iter().map(|v| v.name).collect()
}
