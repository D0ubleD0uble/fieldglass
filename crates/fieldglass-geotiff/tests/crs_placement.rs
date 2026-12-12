//! Placement of a GeoTIFF, checked against GDAL 3.12.2 on one small file per
//! supported projection method, per raster-space case and per way of stating
//! a CRS in the GeoKeys (`tests/fixtures/crs/`, built by
//! `tools/build_crs_fixtures.py`; provenance in `tests/fixtures/NOTICE.md`).
//!
//! Each file is read the way a caller reads it: `Ifd::grid_geometry` reads
//! the GeoKeys (#1979) and the tie point and pixel scale or
//! `ModelTransformation`, and places the grid through
//! `fieldglass_core::projection::raster_geometry` (#1978). The center of each
//! corner pixel and of the middle pixel has to be where `gdaltransform` puts
//! it. For the files #1978 placed from a CRS stated by hand, the CRS the
//! GeoKeys give has to be that one, exactly.
//!
//! The fixtures are embedded with `include_bytes!`, so the suite runs under
//! `wasm32-wasip1`, which can't open an absolute path.

use fieldglass_core::projection::{CrsParams, Earth};
use fieldglass_geotiff::{FieldglassError, GridGeometry, Ifd, Tiff};
use serde_json::Value;

const ORACLE: &str = include_str!("fixtures/crs/crs.gdal.ref.json");

/// The sphere the spherical fixtures are on.
const SPHERE: f64 = 6_371_229.0;

/// How far from GDAL a placed point may be, in degrees of latitude or of
/// arc along the parallel: a millimetre or so. The projections here are
/// closed forms or series exact to well below it.
const TOLERANCE_DEG: f64 = 1e-8;

/// What the crate must make of a fixture.
#[derive(Clone, Copy)]
enum Want {
    /// Placed, in this grid family.
    Placed(&'static str),
    /// Refused as valid but not placed, the message naming this.
    Unsupported(&'static str),
}

use Want::{Placed, Unsupported};

macro_rules! fixture {
    ($name:literal, $want:expr) => {
        (
            $name,
            include_bytes!(concat!("fixtures/crs/", $name, ".tif")) as &[u8],
            $want,
        )
    };
}

const FIXTURES: &[(&str, &[u8], Want)] = &[
    fixture!("latlon_area", Placed("latlon")),
    fixture!("latlon_point", Placed("latlon")),
    fixture!("latlon_v11", Placed("latlon")),
    fixture!("latlon_south_up", Placed("latlon")),
    fixture!("latlon_rotated", Unsupported("rotated")),
    fixture!("web_mercator", Placed("mercator")),
    fixture!("mercator_sphere", Placed("mercator")),
    fixture!("utm33n_area", Placed("transverse_mercator")),
    fixture!("utm33n_point", Placed("transverse_mercator")),
    fixture!("utm33n_south_up", Placed("transverse_mercator")),
    fixture!("laea_europe", Placed("lambert_azimuthal")),
    fixture!("lcc_sphere", Placed("lambert")),
    fixture!("lcc_south_sphere", Placed("lambert")),
    fixture!("stere_north", Placed("polar_stereo")),
    fixture!("stere_south_k", Placed("polar_stereo")),
    // #1979's acceptance files: CHIRPS as published (EPSG:4326), the PRISM
    // grid on NAD83 (EPSG:4269), and CHIRPS warped to a UTM zone and to Web
    // Mercator.
    fixture!("chirps_4326", Placed("latlon")),
    fixture!("prism_nad83", Placed("latlon")),
    fixture!("chirps_utm39s", Placed("transverse_mercator")),
    fixture!("chirps_web_mercator", Placed("mercator")),
    // Valid, and not placed: named by EPSG code, method or key.
    fixture!(
        "albers_5070",
        Unsupported(
            "EPSG:5070 (NAD83 / Conus Albers): the projection method \"Albers Equal Area\""
        )
    ),
    fixture!(
        "nsidc_3413",
        Unsupported("EPSG:3413 (WGS 84 / NSIDC Sea Ice Polar Stereographic North)")
    ),
    fixture!("latlon_paris", Unsupported("prime meridian 2.33722916")),
    fixture!("stere_south_ts0", Unsupported("which pole")),
    // The other ways the GeoKeys state a CRS.
    fixture!("tmerc_us_ft", Placed("transverse_mercator")),
    fixture!("latlon_grads", Placed("latlon")),
    fixture!("ease2_north_6931", Placed("lambert_azimuthal")),
    fixture!("easegrid_north_3408", Placed("lambert_azimuthal")),
    fixture!("osgb_27700", Placed("transverse_mercator")),
    fixture!("utm33_intl", Placed("transverse_mercator")),
    fixture!("lcc_1sp_sphere", Placed("lambert")),
];

/// The CRS each #1978 fixture was written in, as the builder's `-a_srs`
/// states it, by hand. The GeoKeys must give exactly this.
fn crs(name: &str) -> Option<CrsParams> {
    let sphere = Earth::sphere(SPHERE);
    let utm33n = CrsParams::transverse_mercator(Earth::WGS84, 0.0, 15.0, 0.9996)
        .with_false_origin(500_000.0, 0.0);
    let crs = match name {
        // EPSG:4326.
        "latlon_area" | "latlon_point" | "latlon_v11" | "latlon_south_up" | "latlon_rotated" => {
            CrsParams::geographic(Earth::WGS84)
        }
        // EPSG:3857, the spherical formulas on the WGS 84 semi-major axis.
        "web_mercator" => CrsParams::mercator(Earth::sphere(6_378_137.0), 0.0, 0.0),
        "mercator_sphere" => {
            CrsParams::mercator(sphere, 100.0, 30.0).with_false_origin(1000.0, 2000.0)
        }
        // EPSG:32633.
        "utm33n_area" | "utm33n_point" | "utm33n_south_up" => utm33n,
        // EPSG:3035, on GRS 1980.
        "laea_europe" => CrsParams::lambert_azimuthal_equal_area(
            Earth::from_inverse_flattening(6_378_137.0, 298.257_222_101),
            52.0,
            10.0,
        )
        .with_false_origin(4_321_000.0, 3_210_000.0),
        "lcc_sphere" => CrsParams::lambert_conformal_conic(sphere, (33.0, 45.0), 40.0, -97.0)
            .with_false_origin(500_000.0, 300_000.0),
        "lcc_south_sphere" => {
            CrsParams::lambert_conformal_conic(sphere, (-10.0, -40.0), -25.0, 135.0)
        }
        "stere_north" => CrsParams::polar_stereographic(sphere, 90.0, -105.0, 60.0),
        "stere_south_k" => CrsParams::polar_stereographic_with_scale(sphere, -90.0, 0.0, 0.97)
            .with_false_origin(200_000.0, -100_000.0),
        _ => return None,
    };
    Some(crs.with_model_unit(1.0))
}

fn read(bytes: &[u8]) -> Tiff {
    Tiff::read(bytes).expect("the fixture reads")
}

fn fixture(name: &str) -> &'static [u8] {
    FIXTURES.iter().find(|f| f.0 == name).unwrap().1
}

fn place(bytes: &[u8]) -> Result<GridGeometry, FieldglassError> {
    let tiff = read(bytes);
    let g = tiff.ifds()[0].grid_geometry()?;
    Ok(g.expect("the fixture has model tags"))
}

/// One GeoKey's value from the key directory, as the file stores it.
fn short_geokey(ifd: &Ifd, key: u16) -> Option<u16> {
    let dir = ifd.geo().key_directory()?;
    dir.get(4..)?
        .as_chunks::<4>()
        .0
        .iter()
        .find(|&&[k, location, _, _]| k == key && location == 0)
        .map(|&[_, _, _, value]| value)
}

/// The difference between two longitudes, wrapped into (-180, 180].
fn lon_diff(a: f64, b: f64) -> f64 {
    (a - b + 180.0).rem_euclid(360.0) - 180.0
}

#[test]
fn every_placed_fixture_has_its_corners_and_center_where_gdal_does() {
    let oracle: Value = serde_json::from_str(ORACLE).unwrap();
    for &(name, bytes, want) in FIXTURES {
        let Placed(_) = want else { continue };
        let want = &oracle["files"][name];
        let g = place(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut worst: f64 = 0.0;
        for point in want["points"].as_array().unwrap() {
            let i = u32::try_from(point["pixel"][0].as_u64().unwrap()).unwrap();
            let j = u32::try_from(point["pixel"][1].as_u64().unwrap()).unwrap();
            let lon = point["lonlat"][0].as_f64().unwrap();
            let lat = point["lonlat"][1].as_f64().unwrap();
            let (got_lat, got_lon) = g
                .forward(i, j)
                .unwrap_or_else(|| panic!("{name} ({i}, {j})"));
            // A longitude is measured along its parallel, so on a pole,
            // where every longitude is the same place, it counts for nothing.
            let along = lon_diff(got_lon, lon).abs() * lat.to_radians().cos();
            let off = (got_lat - lat).abs().max(along);
            worst = worst.max(off);
            assert!(
                off < TOLERANCE_DEG,
                "{name} pixel ({i}, {j}): placed at ({got_lat}, {got_lon}), GDAL says ({lat}, {lon})"
            );
        }
        // `cargo test -- --nocapture` prints what NOTICE.md records.
        println!("{name}: worst {worst:e} degrees from GDAL");
    }
}

#[test]
fn each_fixture_is_placed_in_its_family_or_refused_naming_its_crs() {
    for &(name, bytes, want) in FIXTURES {
        match want {
            Placed(family) => {
                let g = place(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
                assert_eq!(g.kind(), family, "{name}");
            }
            Unsupported(says) => {
                let err = place(bytes).expect_err(name);
                assert!(
                    matches!(err.kind(), FieldglassError::UnsupportedSection(_)),
                    "{name}: {err:?}"
                );
                assert!(err.to_string().contains(says), "{name}: {err}");
                // Located at the IFD, as every error of the crate is.
                assert!(err.location().is_some(), "{name}: {err:?}");
            }
        }
    }
}

/// The CRS #1978 stated by hand for its fixtures is the one the GeoKeys
/// give: the EPSG table's ellipsoids and conversions, and the user-defined
/// keys GDAL writes for a PROJ string, read to the same numbers.
#[test]
fn the_geokeys_state_the_crs_each_fixture_was_written_in() {
    let mut compared = 0;
    for &(name, bytes, _) in FIXTURES {
        let Some(want) = crs(name) else { continue };
        let tiff = read(bytes);
        let keys = tiff.ifds()[0].geo_keys().unwrap().expect("a key directory");
        assert_eq!(keys.crs().unwrap().params(), &want, "{name}");
        compared += 1;
    }
    assert_eq!(compared, 15);
}

#[test]
fn each_crs_is_labeled_by_its_epsg_code_or_its_method() {
    for (name, label) in [
        ("latlon_area", "EPSG:4326 (WGS 84)"),
        ("prism_nad83", "EPSG:4269 (NAD83)"),
        ("utm33n_area", "EPSG:32633 (WGS 84 / UTM zone 33N)"),
        ("chirps_utm39s", "EPSG:32739 (WGS 84 / UTM zone 39S)"),
        ("web_mercator", "EPSG:3857 (WGS 84 / Pseudo-Mercator)"),
        ("albers_5070", "EPSG:5070 (NAD83 / Conus Albers)"),
        (
            "lcc_sphere",
            "a user-defined Lambert conformal conic (two parallels) CRS",
        ),
        (
            "utm33_intl",
            "a user-defined CRS with the projection EPSG:16033 (UTM zone 33N)",
        ),
        (
            "latlon_grads",
            "a user-defined geographic CRS on World Geodetic System 1984 ensemble",
        ),
    ] {
        let tiff = read(fixture(name));
        let keys = tiff.ifds()[0].geo_keys().unwrap().unwrap();
        assert_eq!(keys.crs().unwrap().label(), label, "{name}");
    }
}

/// GDAL writes a PixelIsPoint raster's tie point at the first pixel's
/// center, half a pixel from where the PixelIsArea one sits, and both name
/// the same pixels: the half-pixel offset is the whole difference.
#[test]
fn pixel_is_point_and_pixel_is_area_place_the_same_pixels() {
    let oracle: Value = serde_json::from_str(ORACLE).unwrap();
    for (area, point) in [
        ("latlon_area", "latlon_point"),
        ("utm33n_area", "utm33n_point"),
    ] {
        let (a, p) = (read(fixture(area)), read(fixture(point)));
        let (a, p) = (&a.ifds()[0], &p.ifds()[0]);
        assert_eq!(short_geokey(a, 1025), Some(1), "{area} is PixelIsArea");
        assert_eq!(short_geokey(p, 1025), Some(2), "{point} is PixelIsPoint");
        assert_eq!(oracle["files"][point]["area_or_point"], "Point");
        let (ta, tp) = (
            a.geo().model_tiepoint().unwrap(),
            p.geo().model_tiepoint().unwrap(),
        );
        let scale = a.geo().model_pixel_scale().unwrap();
        assert_eq!(
            tp[3] - ta[3],
            scale[0] / 2.0,
            "{point}: tie point half a pixel east"
        );
        assert_eq!(
            ta[4] - tp[4],
            scale[1] / 2.0,
            "{point}: tie point half a pixel south"
        );
        assert_eq!(
            place(fixture(area)).unwrap(),
            place(fixture(point)).unwrap()
        );
    }
}

/// GeoTIFF 1.1 changed no axis order: model space is longitude then latitude
/// in both versions (OGC 19-008r4 section 7.3), although EPSG:4326's own
/// order is latitude first.
#[test]
fn geotiff_1_0_and_1_1_place_a_geographic_raster_alike() {
    let (v10, v11) = (read(fixture("latlon_area")), read(fixture("latlon_v11")));
    // The key directory's header is version, revision, minor revision.
    assert_eq!(
        v10.ifds()[0].geo_keys().unwrap().unwrap().version(),
        [1, 1, 0]
    );
    assert_eq!(
        v11.ifds()[0].geo_keys().unwrap().unwrap().version(),
        [1, 1, 1]
    );
    let g = place(fixture("latlon_v11")).unwrap();
    assert_eq!(g, place(fixture("latlon_area")).unwrap());
    // Longitude 47.75 east, latitude 16.25 south: Madagascar, not the
    // Southern Ocean south of India.
    assert_eq!(g.forward(0, 0), Some((-16.25, 47.75)));
}

/// A south-up raster's first row is its southernmost. GDAL writes it as a
/// `ModelTransformation`, since its pixel scale is never negative.
#[test]
fn a_south_up_raster_runs_north_from_its_first_row() {
    for name in ["latlon_south_up", "utm33n_south_up"] {
        let tiff = read(fixture(name));
        let geo = tiff.ifds()[0].geo();
        assert!(geo.model_transformation().is_some() && geo.model_pixel_scale().is_none());
        let g = place(fixture(name)).unwrap();
        let (south, _) = g.forward(0, 0).unwrap();
        let (north, _) = g.forward(0, 4).unwrap();
        assert!(south < north, "{name}: row 0 at {south}, row 4 at {north}");
    }
}

/// GDAL writes PROJ's `+proj=stere +lat_0=-90 +lat_ts=0` with its latitude
/// of true scale, 0, in `ProjNatOriginLatGeoKey`, which then names neither
/// pole, and reads the file back on the north pole: the oracle puts the
/// projection's origin at 90 N. The crate refuses it instead of guessing.
#[test]
fn a_polar_stereographic_true_at_the_equator_names_no_pole_in_a_geotiff() {
    let oracle: Value = serde_json::from_str(ORACLE).unwrap();
    let middle = &oracle["files"]["stere_south_ts0"]["points"][4];
    assert_eq!(middle["model"], serde_json::json!([0.0, 0.0]));
    assert_eq!(
        middle["lonlat"][1], 90.0,
        "GDAL puts the origin on the north pole"
    );
    assert!(place(fixture("stere_south_ts0")).is_err());
}

/// The list above is every fixture committed, so a new one can't be added
/// without being compared. Reads the directory, so not on wasm.
#[cfg(not(target_family = "wasm"))]
#[test]
fn every_committed_fixture_is_compared() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/crs");
    let mut on_disk: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".tif").map(str::to_owned)
        })
        .collect();
    on_disk.sort();
    let mut listed: Vec<&str> = FIXTURES.iter().map(|f| f.0).collect();
    listed.sort_unstable();
    assert_eq!(on_disk, listed);
    let oracle: Value = serde_json::from_str(ORACLE).unwrap();
    let mut in_oracle: Vec<&str> = oracle["files"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    in_oracle.sort_unstable();
    assert_eq!(in_oracle, listed);
}
