//! Placement by projection parameters (#1978), checked against GDAL 3.12.2 on
//! one small GeoTIFF per supported method and per raster-space case
//! (`tests/fixtures/crs/`, built by `tools/build_crs_fixtures.py`; provenance
//! in `tests/fixtures/NOTICE.md`).
//!
//! The raster half is read from each file as GDAL wrote it: the tie point
//! and pixel scale, or the `ModelTransformation`, and the raster type. The
//! CRS half is stated here by hand, as the table below, because reading it
//! out of the GeoKeys is #1979; each row restates the PROJ definition the
//! builder gave GDAL. `fieldglass_core::projection::raster_geometry` then
//! places the grid, and the center of each corner pixel and of the middle
//! pixel has to be where `gdaltransform` puts it.
//!
//! The fixtures are embedded with `include_bytes!`, so the suite runs under
//! `wasm32-wasip1`, which can't open an absolute path.

use fieldglass_core::projection::{
    CrsParams, CrsRefusalKind, Earth, GridGeometry, RasterTransform, RasterType, raster_geometry,
};
use fieldglass_geotiff::{Ifd, Tiff};
use serde_json::Value;

const ORACLE: &str = include_str!("fixtures/crs/crs.gdal.ref.json");

/// The sphere the spherical fixtures are on.
const SPHERE: f64 = 6_371_229.0;

/// How far from GDAL a placed point may be, in degrees: a millimetre or so.
/// The projections here are closed forms or series exact to well below it.
const TOLERANCE_DEG: f64 = 1e-8;

macro_rules! fixture {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("fixtures/crs/", $name, ".tif")) as &[u8],
        )
    };
}

const FIXTURES: &[(&str, &[u8])] = &[
    fixture!("latlon_area"),
    fixture!("latlon_point"),
    fixture!("latlon_v11"),
    fixture!("latlon_south_up"),
    fixture!("latlon_rotated"),
    fixture!("web_mercator"),
    fixture!("mercator_sphere"),
    fixture!("utm33n_area"),
    fixture!("utm33n_point"),
    fixture!("utm33n_south_up"),
    fixture!("laea_europe"),
    fixture!("lcc_sphere"),
    fixture!("lcc_south_sphere"),
    fixture!("stere_north"),
    fixture!("stere_south_k"),
];

/// The CRS each fixture was written in, as the builder's `-a_srs` states it.
fn crs(name: &str) -> CrsParams {
    let sphere = Earth::sphere(SPHERE);
    let utm33n = CrsParams::transverse_mercator(Earth::WGS84, 0.0, 15.0, 0.9996)
        .with_false_origin(500_000.0, 0.0);
    match name {
        // EPSG:4326.
        n if n.starts_with("latlon_") => CrsParams::geographic(Earth::WGS84),
        // EPSG:3857, the spherical formulas on the WGS 84 semi-major axis.
        "web_mercator" => CrsParams::mercator(Earth::sphere(6_378_137.0), 0.0, 0.0),
        "mercator_sphere" => {
            CrsParams::mercator(sphere, 100.0, 30.0).with_false_origin(1000.0, 2000.0)
        }
        // EPSG:32633.
        n if n.starts_with("utm33n_") => utm33n,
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
        other => panic!("no CRS for {other}"),
    }
}

/// One GeoKey's value from the key directory, where it is stored in the
/// directory itself (`TIFFTagLocation` 0). Only for `GTRasterTypeGeoKey`
/// (1025) here; the directory as a whole is #1979's.
fn short_geokey(ifd: &Ifd, key: u16) -> Option<u16> {
    let dir = ifd.geo().key_directory()?;
    dir.get(4..)?
        .as_chunks::<4>()
        .0
        .iter()
        .find(|&&[k, location, _, _]| k == key && location == 0)
        .map(|&[_, _, _, value]| value)
}

/// The raster half, as the file states it.
fn transform(ifd: &Ifd) -> RasterTransform {
    // GeoTIFF's default is PixelIsArea (OGC 19-008r4, requirement 7.2.1).
    let raster_type = match short_geokey(ifd, 1025) {
        Some(2) => RasterType::PixelIsPoint,
        Some(1) | None => RasterType::PixelIsArea,
        Some(other) => panic!("raster type {other}"),
    };
    let geo = ifd.geo();
    if let Some(m) = geo.model_transformation() {
        let m: &[f64; 16] = m.try_into().expect("sixteen values");
        return RasterTransform::from_model_transformation(m, raster_type);
    }
    let tie = geo.model_tiepoint().expect("a tie point");
    let scale = geo.model_pixel_scale().expect("a pixel scale");
    RasterTransform::from_tie_point(
        (tie[0], tie[1]),
        (tie[3], tie[4]),
        (scale[0], scale[1]),
        raster_type,
    )
}

fn read(bytes: &[u8]) -> Tiff {
    Tiff::read(bytes).expect("the fixture reads")
}

fn place(
    name: &str,
    bytes: &[u8],
) -> Result<GridGeometry, fieldglass_core::projection::CrsRefusal> {
    let tiff = read(bytes);
    let ifd = &tiff.ifds()[0];
    let (w, h) = (
        u32::try_from(ifd.width()).unwrap(),
        u32::try_from(ifd.height()).unwrap(),
    );
    raster_geometry(&crs(name), &transform(ifd), w, h)
}

/// The difference between two longitudes, wrapped into (-180, 180].
fn lon_diff(a: f64, b: f64) -> f64 {
    (a - b + 180.0).rem_euclid(360.0) - 180.0
}

#[test]
fn every_method_places_its_corners_and_center_where_gdal_does() {
    let oracle: Value = serde_json::from_str(ORACLE).unwrap();
    for &(name, bytes) in FIXTURES {
        if name == "latlon_rotated" {
            continue;
        }
        let want = &oracle["files"][name];
        let g = place(name, bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        for point in want["points"].as_array().unwrap() {
            let i = u32::try_from(point["pixel"][0].as_u64().unwrap()).unwrap();
            let j = u32::try_from(point["pixel"][1].as_u64().unwrap()).unwrap();
            let lon = point["lonlat"][0].as_f64().unwrap();
            let lat = point["lonlat"][1].as_f64().unwrap();
            let (got_lat, got_lon) = g
                .forward(i, j)
                .unwrap_or_else(|| panic!("{name} ({i}, {j})"));
            assert!(
                (got_lat - lat).abs() < TOLERANCE_DEG
                    && lon_diff(got_lon, lon).abs() < TOLERANCE_DEG,
                "{name} pixel ({i}, {j}): placed at ({got_lat}, {got_lon}), GDAL says ({lat}, {lon})"
            );
        }
    }
}

#[test]
fn each_method_reaches_its_own_family() {
    for (name, family) in [
        ("latlon_area", "latlon"),
        ("web_mercator", "mercator"),
        ("mercator_sphere", "mercator"),
        ("utm33n_area", "transverse_mercator"),
        ("laea_europe", "lambert_azimuthal"),
        ("lcc_sphere", "lambert"),
        ("lcc_south_sphere", "lambert"),
        ("stere_north", "polar_stereo"),
        ("stere_south_k", "polar_stereo"),
    ] {
        let bytes = FIXTURES.iter().find(|f| f.0 == name).unwrap().1;
        assert_eq!(place(name, bytes).unwrap().kind(), family, "{name}");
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
        let bytes = |n: &str| FIXTURES.iter().find(|f| f.0 == n).unwrap().1;
        let (a, p) = (read(bytes(area)), read(bytes(point)));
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
        assert_eq!(place(area, bytes(area)), place(point, bytes(point)));
    }
}

/// GeoTIFF 1.1 changed no axis order: model space is longitude then latitude
/// in both versions (OGC 19-008r4 section 7.3), although EPSG:4326's own
/// order is latitude first.
#[test]
fn geotiff_1_0_and_1_1_place_a_geographic_raster_alike() {
    let bytes = |n: &str| FIXTURES.iter().find(|f| f.0 == n).unwrap().1;
    let (v10, v11) = (read(bytes("latlon_area")), read(bytes("latlon_v11")));
    // The key directory's header is version, revision, minor revision.
    assert_eq!(
        &v10.ifds()[0].geo().key_directory().unwrap()[..3],
        &[1, 1, 0]
    );
    assert_eq!(
        &v11.ifds()[0].geo().key_directory().unwrap()[..3],
        &[1, 1, 1]
    );
    let g = place("latlon_v11", bytes("latlon_v11")).unwrap();
    assert_eq!(g, place("latlon_area", bytes("latlon_area")).unwrap());
    // Longitude 47.75 east, latitude 16.25 south: Madagascar, not the
    // Southern Ocean south of India.
    assert_eq!(g.forward(0, 0), Some((-16.25, 47.75)));
}

/// A south-up raster's first row is its southernmost. GDAL writes it as a
/// `ModelTransformation`, since its pixel scale is never negative.
#[test]
fn a_south_up_raster_runs_north_from_its_first_row() {
    for name in ["latlon_south_up", "utm33n_south_up"] {
        let bytes = FIXTURES.iter().find(|f| f.0 == name).unwrap().1;
        let tiff = read(bytes);
        let geo = tiff.ifds()[0].geo();
        assert!(geo.model_transformation().is_some() && geo.model_pixel_scale().is_none());
        let g = place(name, bytes).unwrap();
        let (south, _) = g.forward(0, 0).unwrap();
        let (north, _) = g.forward(0, 4).unwrap();
        assert!(south < north, "{name}: row 0 at {south}, row 4 at {north}");
    }
}

#[test]
fn a_rotated_raster_is_refused() {
    let bytes = FIXTURES.iter().find(|f| f.0 == "latlon_rotated").unwrap().1;
    let err = place("latlon_rotated", bytes).unwrap_err();
    assert_eq!(err.kind(), CrsRefusalKind::RotatedTransform, "{err}");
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
