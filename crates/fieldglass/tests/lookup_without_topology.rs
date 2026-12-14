//! A grid with a single row or column offers no contours or arrows (#1986).
//!
//! Such a grid places its points and joins none of them to another, so a
//! contour or an arrow field over it drew nothing. It is a NetCDF slice on an
//! axis of length one, a one-row lat/lon message, or a 1 x N lookup grid (an
//! ICON field placed by its CLAT and CLON, #420). It keeps the long CSV, which needs
//! positions only, and a lat/lon grid of one row or column has them: a single
//! row sits at `lat_first` and a single column at `lon_first`. A grid with two
//! rows and two columns keeps both.
//!
//! The answers go through `GridSupport::of`, and each is held to what the
//! operation it describes does, the way the conformance suite holds a real
//! field's.

#![cfg(all(feature = "render", feature = "analysis"))]

use fieldglass::render::{VectorOptions, contour_polylines, vector_polylines, zonal_mean};
use fieldglass::{GridSupport, RenderOptions, Scan, Source};
use fieldglass_core::{GridGeometry, LatLonParams, SpatialIndex};

/// A lookup grid of `ni x nj` cells strung along a diagonal.
fn lookup(ni: u32, nj: u32) -> GridGeometry {
    let n = (ni * nj) as usize;
    let lats: Vec<f64> = (0..n).map(|k| 40.0 + 0.5 * k as f64).collect();
    let lons: Vec<f64> = (0..n).map(|k| -10.0 + 0.5 * k as f64).collect();
    GridGeometry::Lookup(SpatialIndex::new(ni, nj, &lats, &lons).expect("finite centers"))
}

fn source(geometry: &GridGeometry, ni: u32, nj: u32) -> Source<'_> {
    Source {
        geometry: Ok(geometry),
        ni,
        nj,
        scan: Scan::north_down(),
        family: "curvilinear",
        points_per_row: None,
    }
}

fn ramp(n: usize) -> Vec<Option<f64>> {
    (0..n).map(|k| Some(k as f64)).collect()
}

/// Each answer against the operation, on the source view and one map.
fn assert_agrees(geometry: &GridGeometry, ni: u32, nj: u32) -> GridSupport {
    let supports = GridSupport::of(geometry);
    let src = source(geometry, ni, nj);
    let values = ramp((ni * nj) as usize);
    for projection in ["source", "equirectangular"] {
        let options = RenderOptions::new(
            projection.parse().expect("a projection"),
            fieldglass::Resampling::Nearest,
        );
        let contours = contour_polylines(&src, &values, &options, None);
        assert_eq!(
            supports.contours,
            contours.is_ok(),
            "contours: {contours:?}"
        );
        let arrows = vector_polylines(
            &src,
            &values,
            &src,
            &values,
            &options,
            &VectorOptions::default(),
        );
        assert_eq!(
            supports.vectors,
            arrows.is_ok(),
            "vectors: {:?}",
            arrows.as_ref().err()
        );
    }
    assert_eq!(
        supports.zonal_mean,
        zonal_mean(&src, &values, None, None).is_ok(),
        "zonal mean"
    );
    // The cells as stored (#2083).
    let painted = fieldglass::render::project(
        &src,
        &values,
        &RenderOptions::new(
            fieldglass::Projection::Source,
            fieldglass::Resampling::Nearest,
        ),
    );
    assert_eq!(
        supports.source_view,
        Some(painted.is_ok()),
        "source view: {:?}",
        painted.as_ref().err()
    );
    supports
}

#[test]
fn a_list_of_cells_refuses_contours_and_arrows_with_a_reason() {
    for (ni, nj) in [(12, 1), (1, 12)] {
        let geometry = lookup(ni, nj);
        let supports = assert_agrees(&geometry, ni, nj);
        assert!(!supports.contours && !supports.vectors, "{ni} x {nj}");
        // What a position-only operation still takes.
        assert!(
            supports.long_csv,
            "{ni} x {nj}: the long CSV needs positions only"
        );
        assert!(!supports.zonal_mean, "{ni} x {nj}");
        // Its cells as stored are a list, not a picture (#2083).
        assert_eq!(supports.source_view, Some(false), "{ni} x {nj}");

        let src = source(&geometry, ni, nj);
        let values = ramp(12);
        let options = RenderOptions::new(
            fieldglass::Projection::Source,
            fieldglass::Resampling::Nearest,
        );
        let why = contour_polylines(&src, &values, &options, None)
            .expect_err("no contours")
            .to_string();
        assert!(why.contains("single row or column"), "{why}");
        let why = vector_polylines(
            &src,
            &values,
            &src,
            &values,
            &options,
            &VectorOptions::default(),
        )
        .expect_err("no arrows")
        .to_string();
        assert!(why.contains("single row or column"), "{why}");
    }
}

#[test]
fn a_2d_curvilinear_lookup_keeps_contours_and_arrows() {
    let geometry = lookup(4, 3);
    let supports = assert_agrees(&geometry, 4, 3);
    assert!(supports.contours && supports.vectors && supports.long_csv);
    assert_eq!(supports.source_view, Some(true));
}

/// A regular lat/lon grid of `ni x nj` cells.
fn latlon(ni: u32, nj: u32) -> GridGeometry {
    GridGeometry::LatLon(LatLonParams {
        ni,
        nj,
        lat_first: 60.0,
        lon_first: -10.0,
        lat_last: if nj > 1 { 40.0 } else { 60.0 },
        lon_last: if ni > 1 { 25.0 } else { -10.0 },
    })
}

#[test]
fn a_one_row_or_one_column_latlon_grid_refuses_both_and_places_its_points() {
    for (ni, nj) in [(12, 1), (1, 12)] {
        let geometry = latlon(ni, nj);
        let supports = assert_agrees(&geometry, ni, nj);
        assert!(!supports.contours && !supports.vectors, "{ni} x {nj}");
        assert!(supports.long_csv, "{ni} x {nj}");
        // Its points are placed, so the long CSV has a row for each and the
        // zonal mean has a latitude for each row.
        assert!(supports.zonal_mean, "{ni} x {nj}");
        // A row of a raster is still a picture of it.
        assert_eq!(supports.source_view, Some(true), "{ni} x {nj}");
        let src = source(&geometry, ni, nj);
        let csv = fieldglass::render::field_csv(&src, &ramp(12), fieldglass::CsvFormat::Long)
            .expect("long CSV");
        let rows: Vec<&str> = csv.lines().skip(1).collect();
        assert_eq!(rows.len(), 12, "{ni} x {nj}: a data row per point");
        for row in &rows {
            let mut cols = row.split(',');
            let (lat, lon): (f64, f64) = (
                cols.next().expect("lat").parse().expect("number"),
                cols.next().expect("lon").parse().expect("number"),
            );
            if nj == 1 {
                assert_eq!(lat, 60.0, "a single row sits at lat_first");
            }
            if ni == 1 {
                assert_eq!(lon, -10.0, "a single column sits at lon_first");
            }
        }
        let why = contour_polylines(
            &src,
            &ramp(12),
            &RenderOptions::new(
                fieldglass::Projection::Source,
                fieldglass::Resampling::Nearest,
            ),
            None,
        )
        .expect_err("no contours")
        .to_string();
        assert!(why.contains("single row or column"), "{why}");
    }
    let supports = assert_agrees(&latlon(8, 5), 8, 5);
    assert!(supports.contours && supports.vectors && supports.long_csv);
}
