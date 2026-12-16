//! A map of points: reports at their stations, colored by one element (#1998).
//!
//! A point feature (`Session::points`, ADR-0020 decision 7) has no grid, and
//! every target here draws through one: the warp sizes its raster from the
//! source grid, and the overlays project through the same target. So the
//! points are drawn over a **backdrop**, a regular lat/lon grid around them
//! with no values ([`points_backdrop`]). It decides the raster and the window
//! as a field's grid would, and nothing of it is painted. The points then go
//! through the forward map an overlay goes through, so a station lands on the
//! coastline the same call draws, and their colors through the same
//! [`color_range`](crate::color_range) and [`Palette`] a field's cells take
//! (ADR-0006 decision 3).

use fieldglass_core::colormap::Palette;
use fieldglass_core::projection::{GridGeometry, LatLonParams};
use fieldglass_core::{ProjectedPolylines, Scan};

use super::{
    Projection, ProjectionPreset, RenderOptions, ResolvedOptions, Source, overlay_polylines,
    project, with_overlay_map,
};
use crate::api::ColorRange;
use crate::error::Error;

/// How many cells the backdrop's longer side has. The warp sizes a raster
/// from its source grid, with a floor of 720 pixels for a reprojection, so
/// this is about the size a map of a field of that extent is drawn at.
const BACKDROP_CELLS: u32 = 720;

/// The margin around the points, as a share of their extent, so a station on
/// the edge of the group is not drawn on the edge of the map.
const MARGIN_SHARE: f64 = 0.1;

/// The least margin, in degrees: a single station, or stations in a line,
/// still get a map around them.
const MARGIN_MIN_DEG: f64 = 1.0;

/// The backdrop's shorter side is at least this share of its longer one.
const MIN_ASPECT: f64 = 0.5;

/// A map of points, as [`points_map`] draws it.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PointsMap {
    /// Raster columns: the width a field's map over the same window has.
    pub width: u32,
    /// Raster rows.
    pub height: u32,
    /// Where each point is drawn, `[x, y]` in raster pixels from the top
    /// left, in the order the points were given; `None` for a point the
    /// target can't place or that falls outside the raster (the far side of
    /// an orthographic globe, or outside a manual window).
    pub pixels: Vec<Option<[f64; 2]>>,
    /// Each point's color, four bytes (`r, g, b, a`) a point, in the order
    /// given. A point with no value is the palette's no-data color, which is
    /// transparent.
    pub rgba: Vec<u8>,
    /// The range the points were colored over, with its counts taken over the
    /// points, as a field's are over its cells.
    pub range: ColorRange,
    /// `[lat_min, lat_max, lon_min, lon_max]` of the window drawn, for the
    /// lat/lon-box targets; `None` for the others, as [`super::Projected`]
    /// says.
    pub bounds: Option<[f64; 4]>,
}

/// The backdrop grid the points at `lat` and `lon` are drawn over: a regular
/// lat/lon grid around every point that has a position, with a margin of a
/// tenth of their extent (at least 1°), and the whole globe when there is no
/// such point or they span more than half of it. Its longer side has 720
/// cells.
///
/// A point has a position when its latitude is within ±90 and its longitude
/// is finite, as `Session::points` gives only such points. The others are
/// left out of the window. Longitudes are taken modulo 360, and the window
/// crosses the antimeridian when that makes it narrower, so stations either
/// side of 180° get one map rather than one around the world.
#[must_use]
pub fn points_backdrop(lat: &[f64], lon: &[f64]) -> GridGeometry {
    GridGeometry::LatLon(backdrop_params(lat, lon))
}

/// [`points_backdrop`]'s grid.
fn backdrop_params(lat: &[f64], lon: &[f64]) -> LatLonParams {
    let placed: Vec<(f64, f64)> = lat
        .iter()
        .zip(lon)
        .filter(|(la, lo)| la.is_finite() && (-90.0..=90.0).contains(*la) && lo.is_finite())
        .map(|(&la, &lo)| (la, lo.rem_euclid(360.0)))
        .collect();
    let Some(lats) = extent(placed.iter().map(|p| p.0)) else {
        return global();
    };
    let (west, east_span) = lon_window(placed.iter().map(|p| p.1));
    let margin = |span: f64| (span * MARGIN_SHARE).max(MARGIN_MIN_DEG);
    let lon_margin = margin(east_span);
    let mut west_edge = west - lon_margin;
    let mut lon_span = east_span + 2.0 * lon_margin;
    let lat_margin = margin(lats.1 - lats.0);
    let mut north = (lats.1 + lat_margin).min(90.0);
    let mut south = (lats.0 - lat_margin).max(-90.0);
    // No flatter than 2 to 1 either way: two stations on one parallel would
    // otherwise draw as a strip a few pixels tall.
    let lat_short = lon_span * MIN_ASPECT - (north - south);
    if lat_short > 0.0 {
        north += lat_short / 2.0;
        south -= lat_short / 2.0;
        if north > 90.0 {
            south -= north - 90.0;
            north = 90.0;
        }
        if south < -90.0 {
            north = (north + (-90.0 - south)).min(90.0);
            south = -90.0;
        }
    }
    let lon_short = (north - south) * MIN_ASPECT - lon_span;
    if lon_short > 0.0 {
        west_edge -= lon_short / 2.0;
        lon_span += lon_short;
    }
    if lon_span >= 180.0 {
        return global();
    }
    let lat_span = north - south;
    let step = lon_span.max(lat_span) / f64::from(BACKDROP_CELLS - 1);
    // Enough steps to reach the far edge, so the window holds the whole
    // margin; a row past the south pole is one too many.
    let steps = |span: f64| ((span / step - 1e-9).ceil() as u32).clamp(1, BACKDROP_CELLS - 1);
    let rows = steps(lat_span);
    let rows = if north - f64::from(rows) * step < -90.0 {
        rows - 1
    } else {
        rows
    };
    let (ni, nj) = (steps(lon_span) + 1, rows.max(1) + 1);
    let lon_first = normalized(west_edge);
    LatLonParams {
        ni,
        nj,
        lat_first: north,
        lon_first,
        lat_last: north - f64::from(nj - 1) * step,
        lon_last: normalized(lon_first + f64::from(ni - 1) * step),
    }
}

/// The whole globe at 0.5°, west to east from 180°W, north to south.
fn global() -> LatLonParams {
    let ni = BACKDROP_CELLS;
    let step = 360.0 / f64::from(ni);
    LatLonParams {
        ni,
        nj: 361,
        lat_first: 90.0,
        lon_first: -180.0,
        lat_last: -90.0,
        lon_last: 180.0 - step,
    }
}

/// A longitude in `[-180, 180)`.
fn normalized(lon: f64) -> f64 {
    (lon + 180.0).rem_euclid(360.0) - 180.0
}

/// The lowest and highest of `values`, or `None` for none.
fn extent(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    values.fold(None, |acc, v| match acc {
        None => Some((v, v)),
        Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
    })
}

/// The narrowest eastward window holding every longitude in `lons` (each in
/// `[0, 360)`): its western edge and its span. It is the circle less the
/// widest gap between two neighboring longitudes.
fn lon_window(lons: impl Iterator<Item = f64>) -> (f64, f64) {
    let mut sorted: Vec<f64> = lons.collect();
    sorted.sort_by(f64::total_cmp);
    let (Some(&first), Some(&last)) = (sorted.first(), sorted.last()) else {
        return (0.0, 0.0);
    };
    // The gap from the last longitude round to the first, then each gap
    // between neighbors. The window starts after the widest.
    let mut widest = (first + 360.0 - last, first);
    for pair in sorted.windows(2) {
        let gap = pair[1] - pair[0];
        if gap > widest.0 {
            widest = (gap, pair[1]);
        }
    }
    (widest.1, 360.0 - widest.0)
}

/// The backdrop as a [`Source`] the warp and the overlays read.
fn backdrop_source(geometry: &GridGeometry) -> Source<'_> {
    let (ni, nj) = match geometry {
        GridGeometry::LatLon(p) => (p.ni, p.nj),
        // `points_backdrop` makes only a lat/lon grid.
        _ => (0, 0),
    };
    Source {
        geometry: Ok(geometry),
        ni,
        nj,
        scan: Scan::north_down(),
        family: "latlon",
        points_per_row: None,
    }
}

/// `options` with the view centered on the points, for a target that takes a
/// center and was given none: the orthographic globe on the middle of the
/// backdrop, the polar view on the pole of the hemisphere that middle is in,
/// and the world maps on its meridian. A center or preset the caller gave
/// is kept. So stations in the Pacific open on the side of the globe they
/// are on, rather than behind the default Atlantic view.
fn centered(options: &RenderOptions, p: &LatLonParams) -> RenderOptions {
    let mut o = options.clone();
    if o.projection_preset.is_some() {
        return o;
    }
    let lat = (p.lat_first + p.lat_last) / 2.0;
    let span = fieldglass_core::projection::eastward_lon_span(p.lon_first, p.lon_last);
    let lon = normalized(p.lon_first + span / 2.0);
    match o.projection {
        Projection::Orthographic => {
            o.center_lat.get_or_insert(lat);
            o.center_lon.get_or_insert(lon);
        }
        Projection::PolarStereographic => {
            if lat < 0.0 {
                o.projection_preset = Some(ProjectionPreset::South);
            }
            o.center_lon.get_or_insert(lon);
        }
        Projection::Mollweide | Projection::Robinson | Projection::EqualEarth => {
            o.center_lon.get_or_insert(lon);
        }
        _ => {}
    }
    o
}

/// Refuse columns that aren't one entry a point.
fn same_length(lat: &[f64], lon: &[f64], values: usize) -> Result<(), Error> {
    if lat.len() == lon.len() && lon.len() == values {
        Ok(())
    } else {
        Err(Error::invalid_option(format!(
            "points need one latitude, longitude and value each: {} latitudes, {} longitudes \
             and {values} values were given",
            lat.len(),
            lon.len()
        )))
    }
}

/// Draw points at `lat` and `lon` colored by `values` (`None` for no value),
/// onto the target `options` names, over [`points_backdrop`]. A globe, a
/// polar view or a world map given no center or preset is centered on the
/// points.
///
/// The color range is [`color_range`](crate::color_range) over the present
/// values, with the manual ends, center and scale `options` gives, and each
/// point is colored by the [`Palette`] a field's cell with that value would
/// take. Its counts are over the points: `present` counts the points with a
/// value, `total` every point.
///
/// # Errors
///
/// [`Error::InvalidOption`] for columns of different lengths, a bad option,
/// or a manual range that doesn't hold (with its `RangeRefusal`), as a
/// field's render refuses it.
pub fn points_map(
    lat: &[f64],
    lon: &[f64],
    values: &[Option<f64>],
    options: &RenderOptions,
) -> Result<PointsMap, Error> {
    same_length(lat, lon, values.len())?;
    let params = backdrop_params(lat, lon);
    let options = &centered(options, &params);
    let resolved = ResolvedOptions::parse(options)?;
    let extremes = fieldglass_core::colormap::min_max_ignoring_mask(values.iter().copied());
    let range = crate::color_range(
        extremes,
        resolved.range_min,
        resolved.range_max,
        resolved.range_center,
        resolved.scale.is_logarithmic(),
    )?;

    let geometry = GridGeometry::LatLon(params);
    let source = backdrop_source(&geometry);
    let cells = (source.ni as usize) * (source.nj as usize);
    // The backdrop has no values: only its raster and window are kept.
    let drawn = project(&source, &vec![None; cells], options)?;
    let pixels = place(&source, options, lat, lon)?;

    let (lo, hi) = range.paint_domain();
    let palette = Palette::build(
        &resolved.colormap,
        resolved.reverse_colormap,
        lo,
        hi,
        resolved.scale,
    );
    let flat: Vec<f64> = values.iter().map(|v| v.unwrap_or(f64::NAN)).collect();
    let mask: Vec<u8> = values.iter().map(|v| u8::from(v.is_some())).collect();
    let n = u32::try_from(flat.len()).map_err(|_| {
        Error::unsupported(format!("{} points are more than a map holds", flat.len()))
    })?;
    // One row of `n` cells: the painter a field's raster goes through.
    let (rgba, counts) = palette.paint_counted(&flat, Some(&mask), n, 1, false);
    Ok(PointsMap {
        width: drawn.width,
        height: drawn.height,
        pixels,
        rgba,
        range: range.counted(&counts, u64::from(n)),
        bounds: drawn.bounds,
    })
}

/// Where each point is drawn on the raster `options` gives the backdrop:
/// through the overlays' forward map, so a point and a coastline vertex at
/// the same place land on the same pixel.
fn place(
    source: &Source<'_>,
    options: &RenderOptions,
    lat: &[f64],
    lon: &[f64],
) -> Result<Vec<Option<[f64; 2]>>, Error> {
    with_overlay_map(None, source, options, |map, raster| {
        let (w, h) = (f64::from(raster.width), f64::from(raster.height));
        lat.iter()
            .zip(lon)
            .map(|(&la, &lo)| {
                if !(la.is_finite() && lo.is_finite() && (-90.0..=90.0).contains(&la)) {
                    return None;
                }
                let at = map.lonlat_to_pixel(la, normalized(lo))?;
                let (x, y) = raster.drawn(at);
                ((0.0..=w).contains(&x) && (0.0..=h).contains(&y)).then_some([x, y])
            })
            .collect()
    })
}

/// Project polylines (a coastline, a graticule) onto the raster
/// [`points_map`] draws the points at `lat` and `lon` on, with the same
/// `options`. Only the positions are read: the backdrop is the same however
/// the points are colored.
///
/// # Errors
///
/// [`Error::InvalidOption`] for a bad option or columns of different
/// lengths.
pub fn points_overlay(
    lat: &[f64],
    lon: &[f64],
    options: &RenderOptions,
    latlon: &[f64],
    ring_lengths: &[u32],
) -> Result<ProjectedPolylines, Error> {
    same_length(lat, lon, lon.len())?;
    let params = backdrop_params(lat, lon);
    let options = centered(options, &params);
    let geometry = GridGeometry::LatLon(params);
    overlay_polylines(&backdrop_source(&geometry), &options, latlon, ring_lengths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{Projection, ProjectionPreset};
    use fieldglass_core::warp::Resampling;

    fn options(projection: Projection) -> RenderOptions {
        RenderOptions::new(projection, Resampling::Nearest)
    }

    fn params(lat: &[f64], lon: &[f64]) -> LatLonParams {
        backdrop_params(lat, lon)
    }

    /// German stations get a window over Germany with a margin, not the
    /// world, and the longer side has 720 cells.
    #[test]
    fn the_backdrop_is_around_the_stations() {
        let p = params(&[47.5, 54.5, 51.0], &[6.0, 14.5, 10.0]);
        // Latitude 7° plus 1° either side; longitude 8.5° plus 1° either side.
        assert!((p.lat_first - 55.5).abs() < 1e-9, "{p:?}");
        assert!((p.lon_first - 5.0).abs() < 1e-9, "{p:?}");
        assert_eq!(p.ni, BACKDROP_CELLS, "the longer side, longitude");
        assert!(p.nj < p.ni);
        assert!((p.lon_last - 15.5).abs() < 1e-6, "{p:?}");
        assert!(
            p.lat_last <= 46.5 + 1e-9 && p.lat_last > 46.5 - 0.02,
            "{p:?}"
        );
        let south = params(&[-89.5, -80.0], &[0.0, 10.0]);
        assert!(south.lat_last >= -90.0, "no row past the pole: {south:?}");
    }

    /// Stations either side of 180° get one window across it.
    #[test]
    fn a_window_crosses_the_antimeridian_when_that_is_narrower() {
        let p = params(&[10.0, 20.0], &[175.0, -175.0]);
        assert!((p.lon_first - 174.0).abs() < 1e-9, "{p:?}");
        assert!((p.lon_last - -174.0).abs() < 1e-6, "{p:?}");
    }

    /// No position, or stations around the world, is the whole globe; a
    /// point past the pole or with no longitude doesn't count.
    #[test]
    fn no_position_or_a_world_of_stations_is_the_globe() {
        assert_eq!(params(&[], &[]), global());
        assert_eq!(params(&[95.0, f64::NAN], &[0.0, 1.0]), global());
        assert_eq!(params(&[0.0, 0.0, 0.0], &[0.0, 120.0, 240.0]), global());
        let one = params(&[50.0, 95.0], &[10.0, 100.0]);
        assert!(
            (one.lon_first - 9.0).abs() < 1e-9,
            "the point past the pole is left out: {one:?}"
        );
    }

    /// A point is drawn where the coastline's vertex at the same place is.
    #[test]
    fn a_point_lands_where_an_overlay_vertex_does() {
        let (lat, lon) = ([50.0, 52.0, 48.0], [8.0, 13.0, 11.0]);
        for projection in [
            Projection::Source,
            Projection::Equirectangular,
            Projection::Orthographic,
        ] {
            let o = options(projection);
            let map = points_map(&lat, &lon, &[Some(1.0), Some(2.0), None], &o).unwrap();
            let line = points_overlay(&lat, &lon, &o, &[52.0, 13.0, 52.0, 13.0], &[2]).unwrap();
            let at = map.pixels[1].expect("placed");
            assert!(
                (at[0] - line.xy[0]).abs() < 1e-9 && (at[1] - line.xy[1]).abs() < 1e-9,
                "{projection:?}: {at:?} against {:?}",
                &line.xy[..2]
            );
            assert!(map.width > 0 && map.height > 0);
        }
    }

    /// A point is colored as a field's cell of the same value is, and one
    /// with no value is transparent and not counted present.
    #[test]
    fn a_point_takes_the_color_a_cell_would() {
        let o = options(Projection::Equirectangular);
        let map = points_map(
            &[50.0, 51.0, 52.0],
            &[8.0, 9.0, 10.0],
            &[Some(270.0), Some(290.0), None],
            &o,
        )
        .unwrap();
        assert_eq!(map.range.used(), Some((270.0, 290.0)));
        assert_eq!((map.range.present, map.range.total), (2, 3));
        let resolved = ResolvedOptions::parse(&o).unwrap();
        let palette = Palette::build(&resolved.colormap, false, 270.0, 290.0, resolved.scale);
        assert_eq!(&map.rgba[0..4], &palette.rgba(270.0));
        assert_eq!(&map.rgba[4..8], &palette.rgba(290.0));
        assert_eq!(&map.rgba[8..12], &[0, 0, 0, 0]);
    }

    /// A manual range colors over its ends and counts what falls outside.
    #[test]
    fn a_manual_range_is_kept_and_counted() {
        let o = options(Projection::Equirectangular).with_range_min(280.0);
        let map = points_map(&[50.0, 51.0], &[8.0, 9.0], &[Some(270.0), Some(290.0)], &o).unwrap();
        assert_eq!(map.range.used(), Some((280.0, 290.0)));
        assert_eq!(map.range.below, 1);
    }

    /// Columns of different lengths are refused rather than paired up short.
    #[test]
    fn columns_of_different_lengths_are_refused() {
        let o = options(Projection::Equirectangular);
        assert!(points_map(&[50.0], &[8.0, 9.0], &[Some(1.0)], &o).is_err());
        assert!(points_map(&[50.0], &[8.0], &[Some(1.0), None], &o).is_err());
        assert!(points_overlay(&[50.0], &[], &o, &[], &[]).is_err());
    }

    /// Stations along one parallel get a map, not a strip.
    #[test]
    fn a_line_of_stations_is_not_drawn_as_a_strip() {
        let p = params(&[15.0, 15.2], &[-60.0, 60.0]);
        let tall = p.lat_first - p.lat_last;
        let wide = fieldglass_core::projection::eastward_lon_span(p.lon_first, p.lon_last);
        assert!(tall >= wide * 0.49, "{tall} by {wide}");
        assert!(p.lat_first >= 15.2 && p.lat_last <= 15.0, "{p:?}");
    }

    /// Stations in the Pacific open on the side of the globe they are on, and
    /// southern ones on the south polar view; a preset given is kept.
    #[test]
    fn a_globe_is_turned_to_the_stations() {
        let (lat, lon) = ([-20.0, -15.0], [175.0, -170.0]);
        let o = options(Projection::Orthographic);
        let map = points_map(&lat, &lon, &[Some(1.0), Some(2.0)], &o).unwrap();
        assert!(
            map.pixels.iter().all(Option::is_some),
            "both on the near side"
        );
        let p = params(&lat, &lon);
        let c = centered(&o, &p);
        assert!(
            c.center_lat.unwrap() < 0.0 && c.center_lon.unwrap().abs() > 170.0,
            "{c:?}"
        );
        let polar = centered(&options(Projection::PolarStereographic), &p);
        assert_eq!(polar.projection_preset, Some(ProjectionPreset::South));
        let kept = centered(
            &o.clone().with_projection_preset(ProjectionPreset::Atlantic),
            &p,
        );
        assert_eq!(kept.center_lat, None);
    }

    /// A point outside a manual window, or on the far side of a globe, has no
    /// pixel.
    #[test]
    fn a_point_off_the_picture_has_no_pixel() {
        let o =
            options(Projection::Orthographic).with_projection_preset(ProjectionPreset::Atlantic);
        let map = points_map(
            &[0.0, 0.0, 0.0],
            &[0.0, 120.0, 180.0],
            &[Some(1.0), Some(2.0), None],
            &o,
        )
        .unwrap();
        assert!(map.pixels[0].is_some());
        assert!(map.pixels[2].is_none(), "the far side of the globe");
    }
}
