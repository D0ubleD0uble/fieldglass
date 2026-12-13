//! Dense attribute and link storage holding a huge fractal-heap object (#899).
//!
//! An attribute or link message larger than its heap's maximum managed size
//! (4 KB) is stored outside the heap's blocks and found through the heap's
//! huge-object B-tree. The reader refused every non-managed object, which
//! failed all of an object's attributes, and the file with them: a NetCDF-4
//! file with ten global attributes and a long `history` did not open.
//!
//! Fixtures from `tools/build_netcdf4_huge_attribute_fixture.py`; provenance
//! in `tests/fixtures/NOTICE.md`; the oracles hold what netCDF4-python and
//! h5py read back.

use fieldglass_netcdf::{Hdf5Attribute, Hdf5Metadata, NetcdfReader};
use serde_json::Value;
use std::collections::BTreeMap;

const ATTRS: &[u8] = include_bytes!("fixtures/netcdf4_huge_attributes.nc");
const ATTRS_ORACLE: &str = include_str!("fixtures/netcdf4_huge_attributes.nc.oracle.json");
// The group-link tests and the shared huge object test moved into
// `src/hdf5.rs` (#1076): a group's links and a single object's attribute
// listing are crate-private.

fn metadata(bytes: &[u8]) -> Hdf5Metadata {
    NetcdfReader::from_bytes(bytes.to_vec())
        .expect("the file opens")
        .hdf5_metadata()
        .expect("the metadata builds")
}

/// Name → string value of every string attribute in an oracle object.
fn strings(oracle: &Value) -> BTreeMap<String, String> {
    oracle
        .as_object()
        .expect("an attribute object")
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                v.as_str().expect("a string attribute").to_string(),
            )
        })
        .collect()
}

fn attrs_of(attributes: &[Hdf5Attribute]) -> BTreeMap<String, String> {
    attributes
        .iter()
        .map(|a| (a.name.clone(), a.value.clone()))
        .collect()
}

/// The attributes of variable `name`, by name.
fn variable_attrs(meta: &Hdf5Metadata, name: &str) -> BTreeMap<String, String> {
    let v = meta
        .variables
        .iter()
        .find(|v| v.name == name)
        .unwrap_or_else(|| panic!("variable {name}"));
    attrs_of(&v.attributes)
}

#[test]
fn a_huge_global_attribute_is_read() {
    let oracle: Value = serde_json::from_str(ATTRS_ORACLE).unwrap();
    let want = strings(&oracle["global_attributes"]);
    assert_eq!(
        want["history"].len(),
        5600,
        "the oracle's history is the huge one"
    );
    let got = attrs_of(&metadata(ATTRS).global_attributes);
    for (name, value) in &want {
        assert_eq!(got.get(name), Some(value), "global attribute {name}");
    }
    // netCDF-C adds `_NCProperties`, which netCDF4-python hides; nothing else.
    let extra: Vec<&String> = got.keys().filter(|k| !want.contains_key(*k)).collect();
    assert!(
        extra.iter().all(|k| k.starts_with('_')),
        "unexpected attributes {extra:?}"
    );
}

#[test]
fn a_huge_variable_attribute_is_read_and_the_variable_decodes() {
    let oracle: Value = serde_json::from_str(ATTRS_ORACLE).unwrap();
    let want = strings(&oracle["variables"]["t"]["attributes"]);
    assert!(
        want["comment"].len() > 4096,
        "the oracle's comment is the huge one"
    );
    let got = variable_attrs(&metadata(ATTRS), "t");
    for (name, value) in &want {
        assert_eq!(got.get(name), Some(value), "attribute t:{name}");
    }

    // And the file opens: its metadata builds and `t` decodes.
    let reader = NetcdfReader::from_bytes(ATTRS.to_vec()).expect("the file opens");
    let index = reader
        .hdf5_metadata()
        .expect("the metadata builds")
        .variables
        .iter()
        .find(|v| v.name == "t")
        .expect("t is listed")
        .decode_index;
    assert_eq!(
        reader.decode_variable_raw(index).expect("t decodes"),
        vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0)]
    );
}

const HUGE_ONLY: &[u8] = include_bytes!("fixtures/hdf5_huge_only_heaps.h5");
const HUGE_ONLY_ORACLE: &str = include_str!("fixtures/hdf5_huge_only_heaps.h5.oracle.json");

/// `(first character, length)` of each string an oracle object records.
fn shapes(oracle: &Value) -> BTreeMap<String, (char, usize)> {
    oracle
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| {
            let first = v[0].as_str().unwrap().chars().next().unwrap();
            (k.clone(), (first, v[1].as_u64().unwrap() as usize))
        })
        .collect()
}

#[test]
fn heaps_holding_only_huge_objects_are_read() {
    // libhdf5 gives a heap its root block on the first managed insert, so a
    // heap of only huge objects has none, and the reader refused it (#907).
    let oracle: Value = serde_json::from_str(HUGE_ONLY_ORACLE).unwrap();
    let meta = metadata(HUGE_ONLY);
    for name in ["one", "nine"] {
        let got: BTreeMap<String, (char, usize)> = variable_attrs(&meta, name)
            .into_iter()
            .map(|(k, v)| (k, (v.chars().next().unwrap_or(' '), v.len())))
            .collect();
        assert_eq!(got, shapes(&oracle[name]), "dataset {name}");
    }
    // Group `g`'s links, in the same heap shape, are checked by
    // `a_link_heap_holding_only_huge_objects_is_read` in `src/hdf5.rs`.
}
