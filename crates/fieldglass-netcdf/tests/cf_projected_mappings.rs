//! CF `grid_mapping`s placed by their projection parameters (#1978), checked
//! against GDAL 3.12.2 and PROJ at each grid's corners and middle.
//!
//! `cf_projected_mappings.nc` holds one variable per mapping, each on its own
//! 1-D `x` and `y` axes, built by `tools/build_crs_fixtures.py` (provenance
//! in `tests/fixtures/NOTICE.md`). Its oracle is `gdaltransform` taking each
//! cell's own `x` and `y` to longitude and latitude in the CRS the mapping's
//! attributes name.
//!
//! The rest are the refusals, and one twin in kilometres checked against the
//! CF rule rather than an oracle: CF 1.11 Appendix F states the false easting
//! and northing in the unit of the projection coordinates.

use fieldglass_core::projection::GridGeometry;
use fieldglass_netcdf::NetcdfReader;
use fieldglass_netcdf::placement::SOURCE_ONLY;
use serde_json::Value;

const FILE: &[u8] = include_bytes!("fixtures/cf_projected_mappings.nc");
const ORACLE: &str = include_str!("fixtures/cf_projected_mappings.nc.gdal.ref.json");

/// How far from GDAL a placed cell may be, in degrees: a millimetre or so.
const TOLERANCE_DEG: f64 = 1e-8;

/// The slice of `name` on its own `y` and `x` axes, as the render path asks.
fn placed(name: &str) -> GridGeometry {
    let reader = NetcdfReader::from_bytes(FILE.to_vec()).expect("fixture opens");
    let view = reader.view().expect("view resolves");
    let var = view
        .renderable_variables()
        .into_iter()
        .find(|v| v.name == name)
        .unwrap_or_else(|| panic!("{name} is renderable"));
    reader
        .slice_geometry(&view, &var, 0, 1)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn lon_diff(a: f64, b: f64) -> f64 {
    (a - b + 180.0).rem_euclid(360.0) - 180.0
}

#[test]
fn each_mapping_places_its_corners_and_middle_where_gdal_does() {
    let oracle: Value = serde_json::from_str(ORACLE).unwrap();
    let variables = oracle["variables"].as_object().unwrap();
    assert_eq!(variables.len(), 7, "every placed mapping has an oracle");
    for (name, want) in variables {
        let g = placed(name);
        for point in want["points"].as_array().unwrap() {
            let i = u32::try_from(point["cell"][0].as_u64().unwrap()).unwrap();
            let j = u32::try_from(point["cell"][1].as_u64().unwrap()).unwrap();
            let lon = point["lonlat"][0].as_f64().unwrap();
            let lat = point["lonlat"][1].as_f64().unwrap();
            let (got_lat, got_lon) = g
                .forward(i, j)
                .unwrap_or_else(|| panic!("{name} ({i}, {j}) in {g:?}"));
            assert!(
                (got_lat - lat).abs() < TOLERANCE_DEG
                    && lon_diff(got_lon, lon).abs() < TOLERANCE_DEG,
                "{name} cell ({i}, {j}): placed at ({got_lat}, {got_lon}), GDAL says ({lat}, {lon})"
            );
        }
    }
}

#[test]
fn each_mapping_reaches_its_own_family() {
    for (name, family) in [
        ("lcc", "lambert"),
        ("lcc_1sp", "lambert"),
        ("lcc_km", "lambert"),
        ("polar", "polar_stereo"),
        ("polar_south_k", "polar_stereo"),
        ("tmerc", "transverse_mercator"),
        ("laea", "lambert_azimuthal"),
        ("merc", "mercator"),
    ] {
        assert_eq!(placed(name).kind(), family, "{name}");
    }
}

/// CF states the false origin in the projection coordinates' own unit, so the
/// grid in kilometres is the grid in metres.
#[test]
fn a_grid_in_kilometres_is_the_grid_in_metres() {
    let (m, km) = (placed("lcc"), placed("lcc_km"));
    for (i, j) in [(0, 0), (3, 0), (0, 2), (3, 2)] {
        let (a, b) = (m.forward(i, j).unwrap(), km.forward(i, j).unwrap());
        assert!(
            (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9,
            "({i}, {j}): {a:?} in metres, {b:?} in kilometres"
        );
    }
}

/// What the parameters can't place stays unplaced, as before: an ellipsoidal
/// cone until #1982, a mapping that states no figure of the Earth, and axes
/// that are not evenly spaced. Never the coordinates read as degrees.
#[test]
fn what_cannot_be_placed_stays_source_only() {
    for name in ["lcc_ellipsoid", "lcc_no_earth", "lcc_uneven"] {
        match placed(name) {
            GridGeometry::Unsupported { label, .. } => assert_eq!(label, SOURCE_ONLY, "{name}"),
            other => panic!("{name} placed as {}", other.kind()),
        }
    }
}
