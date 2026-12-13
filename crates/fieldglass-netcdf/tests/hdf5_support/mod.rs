//! Dataset names by decode index, over the public API, for the HDF5 tests that
//! used to list the root group's datasets themselves (#1076).
//!
//! A decode index counts every dataset in traversal order; the reader says
//! how many there are, refusing the first index past them as out of range.
//! The resolved metadata names the variables with their index. The datasets
//! it does not list as variables are either left out, named in `unsupported`
//! in traversal order, or pure dimensions (a dimension scale with no values of
//! its own), named in `dimensions`. The indices no variable claims are those,
//! in order, when only one kind is present; with both, which is which is not
//! in the public output, and the helper refuses rather than guess.

// Each test binary uses a different part of this module.
#![allow(dead_code)]

use fieldglass_netcdf::{ByteSource, FieldglassError, NetcdfReader};

/// How many datasets the reader addresses, asked without decoding any.
pub(crate) fn dataset_count<S: ByteSource>(reader: &NetcdfReader<S>) -> usize {
    let mut count = 0;
    loop {
        match reader.variable_shape(count) {
            Err(FieldglassError::OutOfRange { index, .. }) if index == count => return count,
            _ => count += 1,
        }
    }
}

/// The name of every dataset, indexed by decode index.
///
/// Panics when the metadata cannot say which dataset an index is.
pub(crate) fn dataset_names<S: ByteSource>(reader: &NetcdfReader<S>) -> Vec<String> {
    let meta = reader.hdf5_metadata().expect("the metadata resolves");
    let total = dataset_count(reader);
    let mut names: Vec<Option<String>> = vec![None; total];
    for v in &meta.variables {
        let slot = names
            .get_mut(v.decode_index)
            .unwrap_or_else(|| panic!("{} has decode index {} of {total}", v.name, v.decode_index));
        *slot = Some(v.name.clone());
    }
    let gaps = names.iter().filter(|n| n.is_none()).count();
    let pure_dimensions: Vec<String> = meta
        .dimensions
        .iter()
        .filter(|d| !meta.variables.iter().any(|v| v.name == d.name))
        .map(|d| d.name.clone())
        .collect();
    let left_out: Vec<String> = if gaps == meta.unsupported.len() {
        meta.unsupported.iter().map(|u| u.name.clone()).collect()
    } else if meta.unsupported.is_empty() && gaps == pure_dimensions.len() {
        pure_dimensions
    } else {
        panic!(
            "{gaps} datasets are not variables, and the metadata leaves out {:?} and has \
             pure dimensions {pure_dimensions:?}: which index is which is ambiguous",
            meta.unsupported
        )
    };
    let mut left_out = left_out.into_iter();
    names
        .into_iter()
        .map(|slot| {
            slot.or_else(|| left_out.next())
                .expect("every decode index is named")
        })
        .collect()
}

/// The decode index of the dataset called `name`.
pub(crate) fn dataset_index<S: ByteSource>(reader: &NetcdfReader<S>, name: &str) -> usize {
    dataset_names(reader)
        .iter()
        .position(|n| n == name)
        .unwrap_or_else(|| panic!("no dataset {name}"))
}

/// Every dataset decoded, by decode index: index 0 upward until the reader
/// says the index is out of range.
pub(crate) fn decode_each<S: ByteSource>(
    reader: &NetcdfReader<S>,
) -> Vec<Result<Vec<Option<f64>>, FieldglassError>> {
    let mut out = Vec::new();
    loop {
        match reader.decode_variable_raw(out.len()) {
            Err(FieldglassError::OutOfRange { index, .. }) if index == out.len() => return out,
            other => out.push(other),
        }
    }
}
