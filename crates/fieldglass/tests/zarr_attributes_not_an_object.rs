//! A Zarr coordinate whose attributes are not a JSON object opens without
//! them, and the notes that depend on what was lost fire (#1970).
//!
//! `ZarrStore` says so through `attributes_not_read`, and through
//! `unread_attribute_names` too, which the session reads to decide that an
//! axis is not dated, or placed by its name alone, on what is left of it
//! (#1687). Both go through `Session`, the path both hosts take.

use fieldglass::{MemoryObjects, Session};

fn v3(shape: &str, dims: &str, attrs: &str) -> Vec<u8> {
    format!(
        "{{\"zarr_format\":3,\"node_type\":\"array\",\"shape\":{shape},\"data_type\":\"float64\",\
         \"chunk_grid\":{{\"name\":\"regular\",\"configuration\":{{\"chunk_shape\":{shape}}}}},\
         \"chunk_key_encoding\":{{\"name\":\"default\",\"configuration\":{{\"separator\":\"/\"}}}},\
         \"fill_value\":\"NaN\",\"codecs\":[{{\"name\":\"bytes\",\"configuration\":\
         {{\"endian\":\"little\"}}}}],\"dimension_names\":{dims},\"attributes\":{attrs}}}"
    )
    .into_bytes()
}

fn f8(values: &[f64]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// `t(time, lon)`, whose `time` and `lon` hold `coordinate_attrs`.
fn store(coordinate_attrs: &str) -> Session {
    let group = b"{\"zarr_format\":3,\"node_type\":\"group\",\"attributes\":{}}".to_vec();
    Session::open_store(MemoryObjects::from_iter([
        ("zarr.json".to_string(), group),
        (
            "time/zarr.json".to_string(),
            v3("[2]", "[\"time\"]", coordinate_attrs),
        ),
        ("time/c/0".to_string(), f8(&[0.0, 1.0])),
        (
            "lon/zarr.json".to_string(),
            v3("[3]", "[\"lon\"]", coordinate_attrs),
        ),
        ("lon/c/0".to_string(), f8(&[0.0, 90.0, 180.0])),
        (
            "t/zarr.json".to_string(),
            v3("[2,3]", "[\"time\",\"lon\"]", "{}"),
        ),
        ("t/c/0/0".to_string(), f8(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0])),
    ]))
    .expect("opens")
}

fn variable(session: &Session, name: &str) -> fieldglass::VariableInfo {
    session
        .variables()
        .into_iter()
        .find(|v| v.name == name)
        .unwrap_or_else(|| panic!("{name} is listed"))
}

#[test]
fn an_axis_whose_attributes_are_not_an_object_is_not_dated_and_says_so() {
    let session = store("[]");
    let t = variable(&session, "t");
    let time = session.axis_values(t.index, 0).expect("the time axis");
    assert_eq!(time.units, None);
    assert_eq!(
        time.not_dated.as_deref(),
        Some("its units may not have been read, so it is not shown as a date")
    );
    // The same coordinate with its attributes intact says nothing.
    let whole = store("{\"units\":\"days since 2000-01-01\"}");
    let t = variable(&whole, "t");
    let time = whole.axis_values(t.index, 0).expect("the time axis");
    assert_eq!(time.not_dated, None);
}

#[test]
fn a_longitude_whose_attributes_are_not_an_object_is_placed_by_name_with_a_note() {
    let t = |session: &Session| variable(session, "t");
    let lost = store("[]");
    let note = t(&lost).placed_by_name.expect("a note says why");
    assert!(note.contains("not read"), "{note}");
    let whole = store("{\"units\":\"degrees_east\"}");
    assert_eq!(t(&whole).placed_by_name, None);
}
