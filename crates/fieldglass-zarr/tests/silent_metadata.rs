//! Metadata the Zarr specs do not allow is never accepted without a word
//! (#1970): attributes that are not an object, a consolidated key with a
//! leading `/`, and a filter or order of the wrong type.
//!
//! Each goes through the real `ZarrStore` over in-memory objects, read as a
//! host reads it, through `ArraySource`.

// A region over a one-dimensional array is a slice of one range.
#![allow(clippy::single_range_in_vec_init)]

use fieldglass_core::array::ArraySource;
use fieldglass_core::bytes::MemoryObjects;
use fieldglass_zarr::{ArrayMetadata, ZarrStore};

const ZARRAY: &str = r#"{"zarr_format": 2, "shape": [2, 2], "chunks": [2, 2],
    "dtype": "<i2", "fill_value": 0, "compressor": null, "filters": null, "order": "C"}"#;

fn v2_store(zattrs: &str) -> MemoryObjects {
    MemoryObjects::from_iter([
        (".zgroup", br#"{"zarr_format": 2}"#.to_vec()),
        ("v/.zarray", ZARRAY.as_bytes().to_vec()),
        ("v/.zattrs", zattrs.as_bytes().to_vec()),
    ])
}

fn v3_store(attributes: &str) -> MemoryObjects {
    let array = format!(
        r#"{{"zarr_format": 3, "node_type": "array", "shape": [2, 2],
        "data_type": "int16", "chunk_grid": {{"name": "regular",
        "configuration": {{"chunk_shape": [2, 2]}}}},
        "chunk_key_encoding": {{"name": "default"}}, "fill_value": 0,
        "codecs": [{{"name": "bytes", "configuration": {{"endian": "little"}}}}],
        "attributes": {attributes}}}"#
    );
    MemoryObjects::from_iter([
        (
            "zarr.json",
            br#"{"zarr_format": 3, "node_type": "group"}"#.to_vec(),
        ),
        ("v/zarr.json", array.into_bytes()),
    ])
}

/// What a v2 `.zattrs` that is not an object does: the array still opens, its
/// attributes are empty, and the store says why instead of saying nothing.
#[test]
fn a_v2_zattrs_that_is_not_an_object_is_named() {
    for (zattrs, kind) in [("[]", "a list"), ("\"text\"", "a string"), ("null", "null")] {
        let store = ZarrStore::open(v2_store(zattrs)).expect("the store opens");
        let (_, array) = &store.group().arrays_qualified()[0];
        // Only the `_FillValue` the store presents from `fill_value`.
        assert!(
            array.attributes.iter().all(|a| a.name == "_FillValue"),
            "{zattrs}"
        );
        let note = store
            .attributes_not_read("v")
            .unwrap_or_else(|| panic!("{zattrs}: nothing said its attributes were lost"));
        assert!(note.contains(".zattrs") && note.contains(kind), "{note}");
        assert_eq!(store.global_attributes_not_read(), None, "{zattrs}");
        // The data is still readable.
        assert!(store.read_region("v", &[0..2, 0..2]).is_ok(), "{zattrs}");
    }
}

#[test]
fn a_v3_attributes_that_is_not_an_object_is_named() {
    for (attributes, kind) in [("[]", "a list"), ("\"x\"", "a string"), ("null", "null")] {
        let store = ZarrStore::open(v3_store(attributes)).expect("the store opens");
        let note = store
            .attributes_not_read("v")
            .unwrap_or_else(|| panic!("{attributes}: nothing said its attributes were lost"));
        assert!(note.contains("attributes") && note.contains(kind), "{note}");
    }
}

/// A group's attributes go on the one channel a container has for them.
#[test]
fn a_group_whose_attributes_are_not_an_object_is_named() {
    let store = ZarrStore::open(MemoryObjects::from_iter([(
        "zarr.json",
        br#"{"zarr_format": 3, "node_type": "group", "attributes": 5}"#.to_vec(),
    )]))
    .expect("opens");
    let note = store.global_attributes_not_read().expect("said");
    assert!(note.contains("a number"), "{note}");
}

/// What a valid store says: nothing.
#[test]
fn valid_attributes_and_absent_ones_say_nothing() {
    for zattrs in [r#"{"units": "K"}"#, "{}"] {
        let store = ZarrStore::open(v2_store(zattrs)).expect("opens");
        assert_eq!(store.attributes_not_read("v"), None);
        assert_eq!(store.global_attributes_not_read(), None);
        assert!(store.metadata_repairs().is_empty());
    }
    let store = ZarrStore::open(v3_store("{}")).expect("opens");
    assert_eq!(store.attributes_not_read("v"), None);
}

fn consolidated(keys: &[&str]) -> MemoryObjects {
    let mut metadata = serde_json::Map::new();
    for key in keys {
        let document: serde_json::Value = if key.ends_with(".zarray") {
            serde_json::from_str(ZARRAY).expect("json")
        } else {
            serde_json::json!({"zarr_format": 2})
        };
        metadata.insert((*key).to_string(), document);
    }
    let zmetadata = serde_json::json!({"zarr_consolidated_format": 1, "metadata": metadata});
    MemoryObjects::from_iter([(".zmetadata", zmetadata.to_string().into_bytes())])
}

/// `/v/.zarray` is the array `v`: it lists as `v`, asking for `v` finds it, and
/// a plan fetches `v/0.0`, not `/v/0.0`.
#[test]
fn a_consolidated_key_with_a_leading_slash_is_repaired_and_said() {
    let store = ZarrStore::open(consolidated(&["/.zgroup", "/v/.zarray"])).expect("opens");
    assert_eq!(store.group().arrays_qualified()[0].0, "v");
    assert!(store.left_out().is_empty());
    let keys = store.chunk_keys("v", &[0..2, 0..2]).expect("v is readable");
    assert_eq!(keys, vec![(vec![0, 0], "v/0.0".to_string())]);
    let repairs = store.metadata_repairs();
    assert!(
        repairs
            .iter()
            .any(|r| r.contains("\"/v/.zarray\"") && r.contains("\"v/.zarray\"")),
        "{repairs:?}"
    );
}

#[test]
fn a_v3_consolidated_path_with_a_leading_slash_is_repaired_and_said() {
    let array: serde_json::Value = serde_json::from_str(
        r#"{"zarr_format": 3, "node_type": "array", "shape": [2, 2], "data_type": "int16",
        "chunk_grid": {"name": "regular", "configuration": {"chunk_shape": [2, 2]}},
        "chunk_key_encoding": {"name": "default"}, "fill_value": 0,
        "codecs": [{"name": "bytes", "configuration": {"endian": "little"}}]}"#,
    )
    .expect("json");
    let root = serde_json::json!({"zarr_format": 3, "node_type": "group",
        "consolidated_metadata": {"kind": "inline", "must_understand": false,
        "metadata": {"/v": array}}});
    let objects = MemoryObjects::from_iter([("zarr.json", root.to_string().into_bytes())]);
    let store = ZarrStore::open(objects).expect("opens");
    assert_eq!(
        store.chunk_keys("v", &[0..2, 0..2]).expect("readable")[0].1,
        "v/c/0/0"
    );
    assert_eq!(store.metadata_repairs().len(), 1);
}

/// Two keys that are one once the slash is gone: the spelling the specs use
/// wins, the other is ignored and says so.
#[test]
fn a_repaired_key_that_collides_is_ignored_and_said() {
    let store = ZarrStore::open(consolidated(&["/v/.zarray", "v/.zarray"])).expect("opens");
    assert_eq!(store.group().arrays_qualified().len(), 1);
    let repairs = store.metadata_repairs();
    assert_eq!(repairs.len(), 1, "{repairs:?}");
    assert!(
        repairs[0].contains("ignored") && repairs[0].contains("\"/v/.zarray\""),
        "{repairs:?}"
    );
}

#[test]
fn a_shuffle_elementsize_of_the_wrong_type_is_refused_not_replaced() {
    let store = |filter: &str| {
        let zarray = format!(
            r#"{{"zarr_format": 2, "shape": [4], "chunks": [4], "dtype": "<f4",
            "compressor": null, "filters": [{filter}], "fill_value": 0, "order": "C"}}"#
        );
        ZarrStore::open(MemoryObjects::from_iter([
            (".zgroup", br#"{"zarr_format": 2}"#.to_vec()),
            ("v/.zarray", zarray.into_bytes()),
        ]))
        .expect("opens")
    };
    // Absent is the array's own width, as before.
    assert!(
        store(r#"{"id": "shuffle"}"#)
            .read_region("v", &[0..4])
            .is_ok()
    );
    let bad = store(r#"{"id": "shuffle", "elementsize": "4"}"#);
    let err = bad.read_region("v", &[0..4]).expect_err("refused");
    assert!(err.to_string().contains("elementsize"), "{err}");
}

#[test]
fn a_v2_order_of_the_wrong_type_is_refused_not_read_as_c() {
    let doc = r#"{"zarr_format": 2, "shape": [2], "chunks": [2], "dtype": "<i2",
        "compressor": null, "filters": null, "fill_value": 0, "order": 1}"#;
    let err = ArrayMetadata::from_v2(doc).expect_err("refused");
    assert!(err.to_string().contains("neither"), "{err}");
}
