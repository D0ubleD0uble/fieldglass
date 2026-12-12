//! A grid with a single row or column offers no contours or arrows (#1986).
//!
//! Such a grid places its points and joins none of them to another, so a
//! contour or an arrow field over it drew nothing. It is a NetCDF slice on an
//! axis of length one, a one-row lat/lon message, or a 1 x N lookup grid (ICON
//! will reach this once #420 lands). It keeps the long CSV, which needs
//! positions only. A grid with two rows and two columns keeps both.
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
        let options = RenderOptions::new(projection, "nearest");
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
    supports
}

/// `GridSupport::zonal_mean` against the operation, for the lookup grids,
/// which answer false whatever their shape.
fn assert_zonal_refused(geometry: &GridGeometry, ni: u32, nj: u32) {
    let src = source(geometry, ni, nj);
    let values = ramp((ni * nj) as usize);
    assert!(!GridSupport::of(geometry).zonal_mean);
    assert!(zonal_mean(&src, &values, None, None).is_err());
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
        assert_zonal_refused(&geometry, ni, nj);

        let src = source(&geometry, ni, nj);
        let values = ramp(12);
        let options = RenderOptions::new("source", "nearest");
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
fn a_one_row_or_one_column_latlon_grid_refuses_both_and_keeps_the_long_csv() {
    for (ni, nj) in [(12, 1), (1, 12)] {
        let geometry = latlon(ni, nj);
        let supports = assert_agrees(&geometry, ni, nj);
        assert!(!supports.contours && !supports.vectors, "{ni} x {nj}");
        assert!(supports.long_csv, "{ni} x {nj}");
        let src = source(&geometry, ni, nj);
        let why = contour_polylines(
            &src,
            &ramp(12),
            &RenderOptions::new("source", "nearest"),
            None,
        )
        .expect_err("no contours")
        .to_string();
        assert!(why.contains("single row or column"), "{why}");
    }
    let supports = assert_agrees(&latlon(8, 5), 8, 5);
    assert!(supports.contours && supports.vectors && supports.long_csv);
}
