//! `GridGeometry`'s own behavior: dispatch, bounds, and the states it refuses.
//!
//! The projection arithmetic behind it is checked elsewhere — against PROJ in
//! `grid_geometry_proj.rs` and point-by-point in `grid_round_trip.rs`. What is
//! left, and what this file covers, is the lid: that each variant reaches its
//! own family's map, that a bounding box survives the two places a naive
//! min/max loses it (the antimeridian and a pole inside the domain), and that
//! an unmodeled family declines rather than guesses.

use fieldglass_core::projection::*;

/// ECMWF open data: 0.25° global, published starting at 180°E, so `lon_last`
/// (179.75) reads numerically *below* `lon_first`. The grid that
/// `eastward_lon_span` exists for.
fn ecmwf_wrapping() -> LatLonParams {
    LatLonParams {
        ni: 1440,
        nj: 721,
        lat_first: 90.0,
        lon_first: 180.0,
        lat_last: -90.0,
        lon_last: 179.75,
    }
}

fn cmc_polar() -> PolarStereoParams {
    PolarStereoParams {
        earth_radius_m: DEFAULT_EARTH_RADIUS_M,
        ni: 135,
        nj: 95,
        lat_first: 11.43,
        lon_first: -110.27,
        lov: 247.0,
        lad: 60.0,
        dx_metres: 60_000.0,
        dy_metres: 60_000.0,
        south_pole: false,
    }
}

fn eta_lambert() -> LambertParams {
    LambertParams {
        earth_radius_m: DEFAULT_EARTH_RADIUS_M,
        ni: 93,
        nj: 65,
        lat_first: 12.19,
        lon_first: -133.459,
        lad: 25.0,
        lov: -95.0,
        dx_metres: 81_271.0,
        dy_metres: 81_271.0,
        latin1: 25.0,
        latin2: 25.0,
    }
}

/// The five families added in #464, each the real grid its round-trip test
/// uses (`grid_round_trip.rs`) rather than a convenient synthetic one — #488
/// hid in a synthetic grid that never left the northern hemisphere.
fn maritime_mercator() -> MercatorParams {
    MercatorParams {
        ni: 40,
        nj: 40,
        lat_first: -40.0,
        lon_first: 100.0,
        lat_last: 40.0,
        lon_last: 140.0,
    }
}

/// A COSMO-EU-shaped rotated grid, coarsened: the pole is moved to 40S 10E and
/// the grid is laid out around the new equator. Its corners are rotated-frame
/// degrees, so the region it actually covers — western and central Europe — is
/// nowhere near the numbers below.
fn cosmo_rotated() -> RotatedLatLonParams {
    RotatedLatLonParams {
        ni: 40,
        nj: 42,
        lat_first: -20.0,
        lon_first: -18.0,
        lat_last: 21.0,
        lon_last: 21.0,
        south_pole_lat: -40.0,
        south_pole_lon: 10.0,
        angle_of_rotation: 0.0,
    }
}

fn ukv_transverse_mercator() -> TransverseMercatorParams {
    TransverseMercatorParams {
        semi_major_m: 6_377_563.0,
        semi_minor_m: 6_356_257.0,
        ni: 24,
        nj: 30,
        lat_ref: 49.0,
        lon_ref: -2.0,
        scale_factor: 0.999_601_244_926_452_6,
        false_easting_m: 400_000.0,
        false_northing_m: -100_000.0,
        x1_metres: -238_000.0,
        y1_metres: 1_222_000.0,
        dx_metres: 48_000.0,
        dy_metres: -48_000.0,
    }
}

fn efas_lambert_azimuthal() -> LambertAzimuthalParams {
    LambertAzimuthalParams {
        semi_major_m: 6_378_137.0,
        semi_minor_m: 6_356_752.314,
        ni: 20,
        nj: 16,
        lat_first: 35.0,
        lon_first: -10.0,
        standard_parallel: 52.0,
        central_longitude: 10.0,
        dx_metres: 200_000.0,
        dy_metres: 200_000.0,
    }
}

/// A GOES-16 ABI mesoscale window, well inside the limb so every grid point is
/// a place on Earth. The near-limb case is `grid_geometry_proj.rs`'s.
fn abi_mesoscale() -> GeostationaryParams {
    GeostationaryParams {
        ni: 100,
        nj: 100,
        h_metres: 42_164_160.0,
        r_eq: 6_378_137.0,
        r_pol: 6_356_752.314_14,
        sub_lon_deg: -75.0,
        sweep_x: true,
        x0: -0.028,
        dx_rad: 0.056 / 99.0,
        y0: 0.078,
        dy_rad: -0.056 / 99.0,
    }
}

/// Every variant, for the tests that must not quietly stop covering one.
fn every_modeled_family() -> Vec<GridGeometry> {
    vec![
        GridGeometry::LatLon(ecmwf_wrapping()),
        GridGeometry::Gaussian(n80_gaussian()),
        GridGeometry::Mercator(maritime_mercator()),
        GridGeometry::RotatedLatLon(cosmo_rotated()),
        GridGeometry::Lambert(eta_lambert()),
        GridGeometry::PolarStereo(cmc_polar()),
        GridGeometry::TransverseMercator(ukv_transverse_mercator()),
        GridGeometry::LambertAzimuthal(efas_lambert_azimuthal()),
        GridGeometry::Geostationary(abi_mesoscale()),
    ]
}

fn n80_gaussian() -> GaussianParams {
    GaussianParams {
        ni: 320,
        nj: 160,
        lat_first: 89.142,
        lon_first: 0.0,
        lat_last: -89.142,
        lon_last: 358.875,
        n_parallels: 80,
    }
}

#[test]
fn each_variant_reports_the_tag_the_hosts_already_use() {
    // These strings are load-bearing: #464 swaps napi's `grid_type` string
    // dispatch for this enum, and a rename here would be a host-visible break.
    let families = every_modeled_family();
    let tags: Vec<&str> = families.iter().map(|g| g.kind()).collect();
    assert_eq!(
        tags,
        [
            "latlon",
            "gaussian",
            "mercator",
            "rotated_latlon",
            "lambert",
            "polar_stereo",
            "transverse_mercator",
            "lambert_azimuthal",
            // The variant is named for the projection and the tag for the
            // template, because `space_view` is what both readers and the hosts
            // already print for a §3.90 message.
            "space_view",
        ],
    );
    assert_eq!(
        GridGeometry::Unsupported {
            label: "spherical_harmonic".into(),
            declared: None,
        }
        .kind(),
        "unsupported",
        "kind() is the serde tag, so an unmodeled family reports the tag",
    );
    assert_eq!(
        GridGeometry::Unsupported {
            label: "spherical_harmonic".into(),
            declared: None,
        }
        .label(),
        "spherical_harmonic",
        "label() is what says which grid was declined",
    );
}

#[test]
fn every_grid_point_round_trips_through_the_enum() {
    // The dispatch is what is under test, not the projections: if `forward`
    // and `inverse` reached different families the indices would not come back.
    for geom in every_modeled_family() {
        let (ni, nj) = geom.dims().expect("a modeled family has dimensions");
        let mut worst = 0.0f64;
        // Stride so the global grids stay quick; the exhaustive walk is
        // `grid_round_trip.rs`'s job.
        for j in (0..nj).step_by(7) {
            for i in (0..ni).step_by(7) {
                let (lat, lon) = geom
                    .forward(i, j)
                    .unwrap_or_else(|| panic!("{}: no position at ({i}, {j})", geom.kind()));
                let idx = geom
                    .inverse(lat, lon)
                    .unwrap_or_else(|| panic!("{}: ({i}, {j}) did not invert", geom.kind()));
                worst = worst
                    .max((idx.i - i as f64).abs())
                    .max((idx.j - j as f64).abs());
            }
        }
        assert!(
            worst < 1e-6,
            "{}: worst index error {worst:e} cells",
            geom.kind()
        );
    }
}

#[test]
fn an_index_off_the_grid_has_no_position() {
    let geom = GridGeometry::Lambert(eta_lambert());
    let (ni, nj) = geom.dims().unwrap();
    assert!(geom.forward(ni - 1, nj - 1).is_some());
    assert!(geom.forward(ni, nj - 1).is_none(), "i past the last column");
    assert!(geom.forward(ni - 1, nj).is_none(), "j past the last row");
}

#[test]
fn an_unsupported_family_declines_every_question_but_its_name() {
    let geom = GridGeometry::Unsupported {
        label: "reduced_gaussian".into(),
        declared: None,
    };
    assert_eq!(geom.kind(), "unsupported");
    assert_eq!(geom.label(), "reduced_gaussian");
    assert!(geom.dims().is_none());
    assert!(geom.forward(0, 0).is_none());
    assert!(geom.inverse(0.0, 0.0).is_none());
    assert!(geom.lonlat_bbox().is_none());
    assert!(
        geom.proj4().is_none(),
        "a CRS we cannot name must be absent, never a plausible default",
    );
}

#[test]
fn a_global_grid_published_from_the_antimeridian_keeps_its_full_span() {
    let LonLatBox {
        lat_min,
        lat_max,
        lon_min,
        lon_max,
    } = GridGeometry::LatLon(ecmwf_wrapping())
        .lonlat_bbox()
        .expect("lat/lon has a box");
    // The failure this guards is the span collapsing to one 0.25 deg cell,
    // which is what min/max of the two stated corners produces. `lon_max` runs
    // past 180 on purpose — see the method's own note.
    assert!((lon_min - 180.0).abs() < 1e-9, "lon_min was {lon_min}");
    assert!(
        ((lon_max - lon_min) - 359.75).abs() < 1e-9,
        "span was {}",
        lon_max - lon_min
    );
    assert!((lat_max - 90.0).abs() < 1e-9 && (lat_min - -90.0).abs() < 1e-9);
}

#[test]
fn a_regional_grid_that_straddles_the_antimeridian_keeps_a_continuous_span() {
    // A Pacific tile running 170 degE to 170 degW is 20 degrees wide. Reported
    // as 170..190 rather than -170..170, which would be the 340 degrees of
    // world the grid does *not* cover.
    let LonLatBox {
        lon_min, lon_max, ..
    } = GridGeometry::LatLon(LatLonParams {
        ni: 81,
        nj: 41,
        lat_first: 20.0,
        lon_first: 170.0,
        lat_last: 10.0,
        lon_last: -170.0,
    })
    .lonlat_bbox()
    .unwrap();
    assert!((lon_min - 170.0).abs() < 1e-9, "lon_min was {lon_min}");
    assert!((lon_max - 190.0).abs() < 1e-9, "lon_max was {lon_max}");
}

#[test]
fn an_ordinary_grid_reports_its_corners_unchanged() {
    let LonLatBox {
        lat_min,
        lat_max,
        lon_min,
        lon_max,
    } = GridGeometry::LatLon(LatLonParams {
        ni: 100,
        nj: 50,
        lat_first: 60.0,
        lon_first: -20.0,
        lat_last: 30.0,
        lon_last: 40.0,
    })
    .lonlat_bbox()
    .unwrap();
    // Nothing to unwrap here, so the box is exactly the stated corners and
    // stays inside [-180, 180].
    assert!((lon_min - -20.0).abs() < 1e-9 && (lon_max - 40.0).abs() < 1e-9);
    assert!((lat_min - 30.0).abs() < 1e-9 && (lat_max - 60.0).abs() < 1e-9);
}

#[test]
fn a_projected_grid_crossing_the_equator_reports_the_half_below_it() {
    // The #488 grid: its far corner sits at 4.718 degS. A bounds that stopped
    // at the equator would be describing a grid the file does not contain.
    let LonLatBox {
        lat_min, lat_max, ..
    } = GridGeometry::PolarStereo(cmc_polar())
        .lonlat_bbox()
        .expect("polar stereo has a box");
    // Measured, not guessed: -4.71787 degN is the corner #488 was about. The
    // edge walk subdivides, so it finds a hair further south than the corner
    // grid point itself does — which is the reason it subdivides.
    assert!(
        (lat_min - -4.717_874_643_538_869).abs() < 1e-9,
        "southern extent was {lat_min}"
    );
    assert!(
        (lat_max - 51.937_317_605_591_59).abs() < 1e-6,
        "northern extent was {lat_max}"
    );
}

#[test]
fn a_grid_containing_the_pole_covers_every_meridian() {
    // Meridians converge inside the domain, so no walk of the outer ring can
    // find the longitude range — every value is present. A hemispheric grid
    // centered on the pole is the case: 4000 km each way at 60 km spacing.
    let geom = GridGeometry::PolarStereo(PolarStereoParams {
        ni: 135,
        nj: 135,
        lat_first: 20.0,
        lon_first: 247.0 - 45.0,
        ..cmc_polar()
    });
    assert!(
        geom.inverse(90.0, 0.0).is_some(),
        "test grid must actually contain the pole for this to mean anything",
    );
    let LonLatBox {
        lat_max,
        lon_min,
        lon_max,
        ..
    } = geom.lonlat_bbox().unwrap();
    assert!(
        (lon_min - -180.0).abs() < 1e-9 && (lon_max - 180.0).abs() < 1e-9,
        "every meridian is present; got {lon_min}..{lon_max}"
    );
    assert!(
        (lat_max - 90.0).abs() < 1e-9,
        "the pole is in the grid, so it is the northern bound; got {lat_max}"
    );
}

/// A rotated grid whose `(rlat, rlon)` box is `lat` by `lon`, on the COSMO
/// pole: the rotated north pole at 40°N, 50° from the geographic one, which
/// is therefore at rotated latitude 40°.
fn rotated_box(lat: (f64, f64), lon: (f64, f64), step: f64) -> GridGeometry {
    let count = |a: f64, b: f64| ((b - a) / step).round() as u32 + 1;
    GridGeometry::RotatedLatLon(RotatedLatLonParams {
        ni: count(lon.0, lon.1),
        nj: count(lat.0, lat.1),
        lat_first: lat.0,
        lon_first: lon.0,
        lat_last: lat.1,
        lon_last: lon.1,
        ..cosmo_rotated()
    })
}

/// The pole a rotated grid holds is inside its box, and so is every meridian
/// (#2058). Walked from the edge alone, this grid reported a box from 56°N to
/// 80°N, over 359° of longitude with its seam where the walk's widest gap
/// fell.
#[test]
fn a_rotated_grid_over_a_pole_reaches_it_on_every_meridian() {
    let geom = rotated_box((30.0, 70.0), (-30.0, 30.0), 0.5);
    let pole = geom
        .inverse(90.0, 0.0)
        .expect("the grid holds the north pole");
    let (ni, nj) = geom.dims().expect("dims");
    assert!(
        pole.i > 0.0 && pole.i < f64::from(ni - 1) && pole.j > 0.0 && pole.j < f64::from(nj - 1)
    );
    let LonLatBox {
        lat_max,
        lon_min,
        lon_max,
        ..
    } = geom.lonlat_bbox().expect("a box");
    assert_eq!(lat_max, 90.0, "the pole is in the grid");
    assert_eq!((lon_min, lon_max), (-180.0, 180.0), "every meridian");
}

/// A rotated grid whose edge runs through a pole reaches it from one side
/// only, so it keeps the arc its edge walks. The repository's
/// `rotated_latlon_surface.grib2` is one: its box is 0° to 180°.
#[test]
fn a_rotated_grid_with_a_pole_on_its_edge_keeps_its_arc() {
    // The pole on the last row, then on the first column.
    for geom in [
        rotated_box((0.0, 40.0), (-30.0, 30.0), 0.5),
        rotated_box((20.0, 60.0), (0.0, 30.0), 0.5),
    ] {
        let pole = geom
            .inverse(90.0, 0.0)
            .expect("the pole is on the grid's edge");
        let (_, nj) = geom.dims().expect("dims");
        assert!(
            (pole.j - f64::from(nj - 1)).abs() < 1e-6 || pole.i.abs() < 1e-6,
            "{pole:?}"
        );
        let LonLatBox {
            lat_max,
            lon_min,
            lon_max,
            ..
        } = geom.lonlat_bbox().expect("a box");
        assert!(
            (lat_max - 90.0).abs() < 1e-6,
            "the walk reaches the pole: {lat_max}"
        );
        let GridGeometry::RotatedLatLon(p) = geom else {
            unreachable!("built as rotated")
        };
        let walked = RotatedLatLonProjector::new(p).lonlat_bbox();
        assert_eq!((lon_min, lon_max), (walked.lon_min, walked.lon_max));
        assert!(lon_max - lon_min < 300.0, "{lon_min}..{lon_max}");
    }
}

/// A rotated grid over the whole sphere covers the whole sphere. Its edge is
/// one rotated meridian and two points at the rotated poles, so the walk saw
/// a box 180° wide from 40°S to 89.9°N.
#[test]
fn a_rotated_global_grid_reports_the_whole_sphere() {
    let geom = rotated_box((-90.0, 90.0), (0.0, 359.0), 1.0);
    let LonLatBox {
        lat_min,
        lat_max,
        lon_min,
        lon_max,
    } = geom.lonlat_bbox().expect("a box");
    assert_eq!((lat_min, lat_max), (-90.0, 90.0));
    assert_eq!((lon_min, lon_max), (-180.0, 180.0));
}

/// A rotated belt round the globe that holds neither pole still crosses every
/// meridian, so its box is the full turn. Its latitudes are the walk's: the
/// belt's edges are where they are extreme.
#[test]
fn a_rotated_belt_round_the_globe_covers_every_meridian_and_no_pole() {
    let geom = rotated_box((-10.0, 10.0), (0.0, 359.0), 1.0);
    assert!(geom.inverse(90.0, 0.0).is_none() && geom.inverse(-90.0, 0.0).is_none());
    let LonLatBox {
        lat_min,
        lat_max,
        lon_min,
        lon_max,
    } = geom.lonlat_bbox().expect("a box");
    assert_eq!((lon_min, lon_max), (-180.0, 180.0));
    // The belt runs 10° either side of a great circle tilted 50° from the
    // equator, so it reaches 60° from it on each side.
    assert!((lat_max - 60.0).abs() < 0.01, "{lat_max}");
    assert!((lat_min + 60.0).abs() < 0.01, "{lat_min}");
}

/// A belt only a degree wide still covers every meridian. The meridian
/// crosses it for under 3° of latitude, which a coarse pass of 64 points
/// steps over, so this one needs the fine pass.
#[test]
fn a_thin_rotated_belt_covers_every_meridian() {
    let geom = rotated_box((-0.5, 0.5), (0.0, 359.5), 0.5);
    let LonLatBox {
        lon_min, lon_max, ..
    } = geom.lonlat_bbox().expect("a box");
    assert_eq!((lon_min, lon_max), (-180.0, 180.0));
}

/// A rotated grid crossing the antimeridian away from both poles keeps the
/// span its edge walks: nothing here may widen a regional grid.
#[test]
fn a_rotated_grid_across_the_antimeridian_keeps_its_span() {
    let geom = rotated_box((0.0, 60.0), (140.0, 220.0), 1.0);
    let LonLatBox {
        lon_min, lon_max, ..
    } = geom.lonlat_bbox().expect("a box");
    let span = lon_max - lon_min;
    assert!(span > 60.0 && span < 180.0, "{lon_min}..{lon_max}");
    assert!(
        lon_min < -180.0 || lon_max > 180.0,
        "it crosses ±180: {lon_min}..{lon_max}"
    );
}

/// A polar Lambert azimuthal grid centered on its pole, as EASE-Grid 2.0
/// North is, holds the pole, and its edge walk alone reported a box ending
/// at 68°N, 22° short of it.
#[test]
fn a_polar_lambert_azimuthal_grid_holds_its_pole() {
    let geom = GridGeometry::LambertAzimuthal(LambertAzimuthalParams {
        ni: 100,
        nj: 100,
        // The corner 3,535 km from the pole on the 45°W meridian, so the
        // 50 km grid is centered on it.
        lat_first: 57.8,
        lon_first: -45.0,
        standard_parallel: 90.0,
        central_longitude: 0.0,
        dx_metres: 50_000.0,
        dy_metres: 50_000.0,
        ..efas_lambert_azimuthal()
    });
    assert!(geom.inverse(90.0, 0.0).is_some(), "the grid holds the pole");
    let LonLatBox {
        lat_max,
        lon_min,
        lon_max,
        ..
    } = geom.lonlat_bbox().expect("a box");
    assert_eq!(lat_max, 90.0);
    assert_eq!((lon_min, lon_max), (-180.0, 180.0));
}

/// The regional families keep the box their edge walk gives: the projector's
/// own, unchanged.
#[test]
fn a_regional_grid_walked_from_its_edge_is_not_widened() {
    for geom in [
        GridGeometry::RotatedLatLon(cosmo_rotated()),
        GridGeometry::Lambert(eta_lambert()),
        GridGeometry::LambertAzimuthal(efas_lambert_azimuthal()),
        GridGeometry::TransverseMercator(ukv_transverse_mercator()),
        GridGeometry::Geostationary(abi_mesoscale()),
    ] {
        let LonLatBox {
            lon_min, lon_max, ..
        } = geom.lonlat_bbox().expect("a box");
        assert!(
            lon_max - lon_min < 180.0,
            "{}: {lon_min}..{lon_max}",
            geom.label()
        );
    }
}

#[test]
fn the_lambert_perimeter_bulges_past_its_corners() {
    // A conic's edges are curves. Taking the four corners would understate the
    // box, which is the reason the projector's walk subdivides each edge.
    let geom = GridGeometry::Lambert(eta_lambert());
    let LonLatBox {
        lat_min, lat_max, ..
    } = geom.lonlat_bbox().unwrap();
    let (ni, nj) = geom.dims().unwrap();
    let corners = [(0, 0), (ni - 1, 0), (0, nj - 1), (ni - 1, nj - 1)];
    let corner_north = corners
        .iter()
        .map(|&(i, j)| geom.forward(i, j).unwrap().0)
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(
        lat_max > corner_north,
        "the top edge should reach north of every corner: box {lat_max} vs corners {corner_north}"
    );
    // And every grid point must be inside the reported box.
    for j in (0..nj).step_by(5) {
        for i in (0..ni).step_by(5) {
            let (lat, _) = geom.forward(i, j).unwrap();
            assert!(
                lat >= lat_min - 1e-9 && lat <= lat_max + 1e-9,
                "({i}, {j}) at {lat} is outside {lat_min}..{lat_max}"
            );
        }
    }
}

#[test]
fn the_box_is_the_projectors_own_and_not_a_second_implementation() {
    // `PlanarGridProjector::placed_lonlat_bbox` subdivides each edge 512 times
    // and skips perimeter samples that are not on the Earth. Re-deriving any of
    // that here would be a second thing to keep right; this pins the delegation
    // instead — and names the `Option` form, because the enum stopped going
    // through the total one that reports the empty box.
    assert_eq!(
        GridGeometry::Lambert(eta_lambert()).lonlat_bbox(),
        LambertProjector::new(eta_lambert()).placed_lonlat_bbox(),
    );
    let polar = cmc_polar();
    assert_eq!(
        GridGeometry::PolarStereo(polar).lonlat_bbox(),
        PolarStereoProjector::new(polar).placed_lonlat_bbox(),
        "a grid with the pole outside it passes the projector's answer straight through",
    );
}

#[test]
fn the_closure_and_the_one_shot_inverse_agree() {
    // `inverse` routes through `inverse_at`, and this is what keeps that true:
    // the closure is the one a warp uses, so a divergence would show up only
    // in rendered output.
    let geom = GridGeometry::Lambert(eta_lambert());
    let at = geom.inverse_at();
    let (ni, nj) = geom.dims().unwrap();
    for j in (0..nj).step_by(11) {
        for i in (0..ni).step_by(11) {
            let (lat, lon) = geom.forward(i, j).unwrap();
            assert_eq!(at(lat, lon), geom.inverse(lat, lon));
        }
    }
    // And a family with no map hands back a closure rather than making the
    // caller branch.
    let none = GridGeometry::Unsupported {
        label: "spherical_harmonic".into(),
        declared: None,
    };
    assert!((none.inverse_at())(45.0, 0.0).is_none());
}

// The one case here that touches the wire (#641); the geometry cases
// beside it are the same with the derives off.
#[cfg(feature = "serde")]
#[test]
fn the_enum_survives_a_json_round_trip() {
    // ADR-0006 requires serde on every API type; a host derives its own DTO
    // from this one, so the tag has to be stable and the payload complete.
    for geom in every_modeled_family()
        .into_iter()
        .chain([GridGeometry::Unsupported {
            label: "spherical_harmonic".into(),
            declared: None,
        }])
    {
        let json = serde_json::to_string(&geom).expect("serializes");
        assert!(
            json.contains(&format!("\"kind\":\"{}\"", geom.kind())),
            "the tag must be the same string `kind()` reports: {json}",
        );
        let back: GridGeometry = serde_json::from_str(&json).expect("deserializes");
        assert_eq!(back, geom);
    }
}

#[test]
fn a_rotated_grid_reports_where_it_really_is_not_where_its_corners_say() {
    // The corners (-18..21E, -20..21N in the rotated frame) are not a place:
    // read as geographic they would put half the grid in the Sahara. The box
    // has to come from unrotating the perimeter, which puts it over Europe.
    let geom = GridGeometry::RotatedLatLon(cosmo_rotated());
    let LonLatBox {
        lat_min,
        lat_max,
        lon_min,
        lon_max,
    } = geom.lonlat_bbox().expect("a rotated grid is placed");
    let (lat, lon) = geom.forward(0, 0).expect("first point");
    // The box runs east from `lon_min` and may pass 180 rather than wrapping —
    // the convention `lonlat_bbox` documents — so bring the point into that
    // turn before comparing.
    let lon = lon_min + (lon - lon_min).rem_euclid(360.0);
    assert!(
        (lat_min..=lat_max).contains(&lat) && (lon_min..=lon_max).contains(&lon),
        "the box ({lat_min}..{lat_max}, {lon_min}..{lon_max}) must contain its own \
         first point ({lat}, {lon})",
    );
    assert!(
        lat_min > 25.0 && lat_max < 75.0,
        "the box ({lat_min}..{lat_max}) is not over Europe, so the perimeter was \
         read as geographic instead of unrotated",
    );
}

/// The one family whose CRS is an oblique transformation rather than a plane.
///
/// `grid_geometry_proj.rs` is where the string itself is checked against PROJ,
/// on three real grid shapes; what is pinned here is the shape of the answer —
/// the axes are the *rotated* frame's degrees, so the affine is the message's
/// own corners and not a projected origin.
#[test]
fn a_rotated_grid_names_its_rotated_frame_as_a_crs() {
    let p = cosmo_rotated();
    let geom = GridGeometry::RotatedLatLon(p);
    assert_eq!(
        geom.proj4().as_deref(),
        Some(
            "+proj=ob_tran +o_proj=longlat +o_lat_p=40 +o_lon_p=0 +lon_0=10 \
             +R=6371229 +to_meter=0.017453292519943295 +no_defs"
        ),
    );
    let affine = geom.plane_affine().expect("the rotated frame is a plane");
    assert_eq!(affine.units, PlaneUnits::Degrees);
    assert_eq!((affine.x0, affine.y0), (p.lon_first, p.lat_first));
    assert_eq!(affine.dx, Some(1.0));
    assert_eq!(affine.dy, Some(1.0));

    let (lat, lon) = geom
        .forward(3, 4)
        .expect("a rotated grid places its points");
    let idx = geom.inverse(lat, lon).expect("and finds them again");
    assert!(
        (idx.i - 3.0).abs() < 1e-9 && (idx.j - 4.0).abs() < 1e-9,
        "{idx:?}"
    );
}

/// `angle_of_rotation` has no `ob_tran` term of its own. eccodes — which
/// `forward` matches for this family — applies it to the *geographic*
/// longitude after unrotating, which makes the whole map a function of
/// `lon - (south_pole_lon - angle_of_rotation)`, so it belongs in `+lon_0`.
/// Putting it in `+o_lon_p` instead would spin the rotated longitudes, which
/// is a different grid; this pins which of the two the string says.
#[test]
fn a_stated_angle_of_rotation_folds_into_the_crs_central_meridian() {
    let spun = GridGeometry::RotatedLatLon(RotatedLatLonParams {
        angle_of_rotation: 25.0,
        ..cosmo_rotated()
    });
    let crs = spun.proj4().expect("a rotated grid names a CRS");
    assert!(crs.contains(" +lon_0=-15 "), "{crs}");
    assert!(crs.contains(" +o_lon_p=0 "), "{crs}");

    // And it moves the grid: the same raster cell is 25 deg further west.
    let (lat, lon) = spun.forward(0, 0).expect("placed");
    let (lat0, lon0) = GridGeometry::RotatedLatLon(cosmo_rotated())
        .forward(0, 0)
        .expect("placed");
    assert!((lat - lat0).abs() < 1e-12, "the angle is a longitude spin");
    assert!((lon - (lon0 - 25.0)).abs() < 1e-12, "{lon} vs {lon0}");
}

/// A message can declare a spheroid that is not one — GRIB2 §3 lets it — and
/// the Krüger and authalic series stay arithmetically finite when it does. So
/// the two spheroidal families check their own constants before answering;
/// without that gate a nonsense §3.12 would geolocate every point somewhere
/// plausible and wrong.
#[test]
fn a_spheroid_that_is_not_one_is_declined_rather_than_projected() {
    let broken = [
        GridGeometry::TransverseMercator(TransverseMercatorParams {
            semi_major_m: 1.0,
            semi_minor_m: -1.0,
            ..ukv_transverse_mercator()
        }),
        GridGeometry::LambertAzimuthal(LambertAzimuthalParams {
            semi_major_m: 0.0,
            semi_minor_m: 0.0,
            ..efas_lambert_azimuthal()
        }),
    ];
    for geom in broken {
        // The predicate the other three have to agree with: a point inside the
        // grid's nominal domain that the projection cannot place.
        assert!(
            geom.inverse(52.0, 0.0).is_none(),
            "{}: inverse",
            geom.kind()
        );
        assert!(geom.forward(0, 0).is_none(), "{}: forward", geom.kind());
        assert!(geom.lonlat_bbox().is_none(), "{}: bbox", geom.kind());
        assert!(geom.plane_affine().is_none(), "{}: affine", geom.kind());
        // `dims` still answers: the raster shape is a fact about the message,
        // not about whether its projection resolves. `proj4` does not: a
        // spheroid that is not one names no CRS, and PROJ refuses the string
        // ("Must specify ellipsoid or sphere") (#844).
        assert!(geom.dims().is_some(), "{}: dims", geom.kind());
        assert!(geom.proj4().is_none(), "{}: proj4", geom.kind());
    }
}

/// An affine is a position in a plane, so there has to be a plane to name.
/// The converse does not hold and is not asserted: a grid whose *raster* has no
/// position still belongs to a sound projection, so `proj4` keeps naming it
/// while `plane_affine` declines — see the two tests below. Only parameters
/// that describe no CRS at all lose the string as well (#844).
///
/// `grid_geometry_proj.rs` checks the numbers themselves against PROJ; what is
/// checked here is that the two cannot disagree about whether there is a plane.
#[test]
fn an_affine_is_never_reported_without_a_crs_to_measure_it_in() {
    for geom in every_modeled_family() {
        if geom.plane_affine().is_some() {
            assert!(
                geom.proj4().is_some(),
                "{}: an affine with no CRS is a number with no plane",
                geom.kind(),
            );
        }
    }
}

/// §3.10 states its corner latitudes, and nothing stops a message stating one
/// at a pole — where the Mercator ordinate diverges. The forward and inverse
/// maps have always refused such a grid; the affine has to refuse it too, or a
/// host receives an infinite origin and a NaN step, which JSON renders as
/// `null` and which place the raster nowhere.
#[test]
fn a_mercator_corner_at_a_pole_has_no_affine() {
    let geom = GridGeometry::Mercator(MercatorParams {
        lat_first: -90.0,
        ..maritime_mercator()
    });
    assert_eq!(geom.plane_affine(), None);
    assert_eq!(geom.forward(0, 0), None);
    assert_eq!(geom.inverse(0.0, 120.0), None);
    // The plane is still `+proj=merc`; it is this grid that cannot be put in
    // it, which is what the one-way implication above is about.
    assert!(geom.proj4().is_some());
}

#[test]
fn the_geographic_families_measure_their_affine_in_degrees() {
    let latlon = GridGeometry::LatLon(ecmwf_wrapping())
        .plane_affine()
        .expect("a lat/lon grid has an affine");
    assert_eq!(latlon.units, PlaneUnits::Degrees);
    assert_eq!(
        latlon.x0, 180.0,
        "the stated first point, not a normalized one"
    );
    assert_eq!(latlon.dx, Some(0.25));
    assert_eq!(latlon.dy, Some(-0.25), "the grid scans north to south");

    // Gaussian rows are Gauss-Legendre nodes: there is no constant spacing,
    // and a mean one would misplace every row but the middle.
    let gaussian = GridGeometry::Gaussian(n80_gaussian())
        .plane_affine()
        .expect("a Gaussian grid has an affine");
    assert_eq!(gaussian.units, PlaneUnits::Degrees);
    assert!(gaussian.dx.is_some());
    assert_eq!(gaussian.dy, None);
}

#[test]
fn a_family_with_no_plane_reports_no_affine() {
    assert_eq!(
        GridGeometry::Unsupported {
            label: "bifourier".into(),
            declared: None,
        }
        .plane_affine(),
        None,
    );
}

/// The other ways a message declares a grid that cannot be placed.
///
/// A degenerate spheroid (above) is not the only one, and none of these are
/// spheroids. §3.12's scale factor is read straight out of the template as an
/// IEEE `f32` with no guard, and it multiplies the rectifying radius, so a zero
/// collapses the whole plane onto the false origin; §3.30's declared Earth
/// radius scales the Lambert cone, and a zero puts every point of the grid at
/// the south pole — finite arithmetic, and a coordinate to anything reading it.
///
/// The last three state a projection that is fine and a *raster* that has no
/// position in it: a first point at the pole the cone opens away from sends the
/// origin to infinity, a §3.20 first point at the far pole puts it at ~1.9e23 m
/// where a 60 km step is a no-op in `f64` and every grid point collapses onto
/// one position, and a zero spacing divides the whole plane onto one index.
///
/// `inverse` declined all of these already. What is asserted here is that the
/// other three answers agree with it, because they did not: a caller gating on
/// `lonlat_bbox` got the empty box at null island and warped onto it.
#[test]
fn a_projection_that_resolves_nowhere_is_declined_by_every_answer() {
    // Each case pairs the grid with a point inside its nominal domain, so the
    // `inverse` assertion is about the projection rather than about the point
    // being off the grid.
    let broken = [
        (
            "a §3.12 scale factor of zero",
            GridGeometry::TransverseMercator(TransverseMercatorParams {
                scale_factor: 0.0,
                ..ukv_transverse_mercator()
            }),
            (54.0, -2.0),
        ),
        (
            "a §3.12 scale factor that is not a number",
            GridGeometry::TransverseMercator(TransverseMercatorParams {
                scale_factor: f64::NAN,
                ..ukv_transverse_mercator()
            }),
            (54.0, -2.0),
        ),
        (
            "a Lambert cone on a declared radius of zero",
            GridGeometry::Lambert(LambertParams {
                earth_radius_m: 0.0,
                ..eta_lambert()
            }),
            (40.0, -100.0),
        ),
        (
            // The polar counterpart of the Lambert case above, and the one that
            // reads least like a failure: `two_r_k0` is zero, so the forward map
            // sends the whole Earth to the projected origin and the index
            // division answers cell (0, 0) for every query — the South Atlantic
            // included, on a Canadian grid (#603).
            "a polar stereographic plane on a declared radius of zero",
            GridGeometry::PolarStereo(PolarStereoParams {
                earth_radius_m: 0.0,
                ..cmc_polar()
            }),
            (60.0, -90.0),
        ),
        (
            // Negative is the same gate and a different symptom: `rho` comes
            // back negative, so `forward` reported latitudes past ±90° while
            // `inverse` already declined — the two disagreeing about the same
            // grid.
            "a polar stereographic plane on a negative declared radius",
            GridGeometry::PolarStereo(PolarStereoParams {
                earth_radius_m: -DEFAULT_EARTH_RADIUS_M,
                ..cmc_polar()
            }),
            (60.0, -90.0),
        ),
        (
            "a Lambert cone with both parallels on the equator",
            GridGeometry::Lambert(LambertParams {
                latin1: 0.0,
                latin2: 0.0,
                ..eta_lambert()
            }),
            (40.0, -100.0),
        ),
        // The two below state a usable projection and then put their first
        // point where the forward map cannot follow, so the *raster* has no
        // position in the plane even though the plane is fine.
        (
            "a Lambert first point at the pole its cone opens away from",
            GridGeometry::Lambert(LambertParams {
                lat_first: -90.0,
                ..eta_lambert()
            }),
            (40.0, -100.0),
        ),
        (
            "a polar stereographic first point at the far pole",
            GridGeometry::PolarStereo(PolarStereoParams {
                lat_first: -90.0,
                ..cmc_polar()
            }),
            (60.0, -90.0),
        ),
        (
            "a planar grid with no spacing to step by",
            GridGeometry::Lambert(LambertParams {
                dx_metres: 0.0,
                ..eta_lambert()
            }),
            (40.0, -100.0),
        ),
        // #610. Each of the four states a plane that is positive, finite and
        // narrower than one of the grid's own cells, so every `> 0.0` check
        // above passes and the raster resolves nothing. Two shrink the plane
        // through the declared Earth and two through the second factor the
        // message also states, which is why they are all four here rather than
        // one representative.
        (
            "a Lambert cone on an Earth of one micrometre",
            GridGeometry::Lambert(LambertParams {
                earth_radius_m: 1e-6,
                ..eta_lambert()
            }),
            (40.0, -100.0),
        ),
        (
            "a Lambert azimuthal disc on a spheroid of one micrometre",
            GridGeometry::LambertAzimuthal(LambertAzimuthalParams {
                semi_major_m: 1e-6,
                semi_minor_m: 1e-6,
                ..efas_lambert_azimuthal()
            }),
            (52.0, 10.0),
        ),
        (
            "a polar stereographic latitude of true scale that shrinks the plane",
            GridGeometry::PolarStereo(PolarStereoParams {
                lad: 268.0,
                ..cmc_polar()
            }),
            (60.0, -90.0),
        ),
        (
            "a §3.12 scale factor that shrinks the plane onto its false origin",
            GridGeometry::TransverseMercator(TransverseMercatorParams {
                scale_factor: 1e-5,
                ..ukv_transverse_mercator()
            }),
            (54.0, -2.0),
        ),
        // #1002. The other way round: the family's own plane carries a cell and
        // the declared Earth does not. The render measures the declared Earth
        // (`require_declared_radius`), so a grid in the band between the two
        // used to be placed here and then refused every point operation.
        // Polar stereographic's plane is `2·R·k₀`, 1.87·R at a 60° latitude of
        // true scale: a 45 km Earth under 60 km cells is 84 km of plane.
        (
            "a polar stereographic Earth smaller than one cell but not its plane",
            GridGeometry::PolarStereo(PolarStereoParams {
                earth_radius_m: 45_000.0,
                ..cmc_polar()
            }),
            (60.0, -90.0),
        ),
        // Transverse Mercator's plane is `k·rectifying_radius`, and `k` is an
        // unguarded `f32` that can exceed one: a 40 km sphere at `k = 2` is
        // 80 km of plane under 48 km cells.
        (
            "a transverse Mercator Earth smaller than one cell but not its plane",
            GridGeometry::TransverseMercator(TransverseMercatorParams {
                semi_major_m: 40_000.0,
                semi_minor_m: 40_000.0,
                scale_factor: 2.0,
                ..ukv_transverse_mercator()
            }),
            (54.0, -2.0),
        ),
    ];
    for (what, geom, (lat, lon)) in broken {
        assert!(geom.inverse(lat, lon).is_none(), "{what}: inverse");
        assert!(geom.forward(0, 0).is_none(), "{what}: forward");
        assert!(geom.lonlat_bbox().is_none(), "{what}: bbox");
        assert!(geom.plane_affine().is_none(), "{what}: affine");
        // The raster shape is a fact about the message. The plane is too,
        // unless the parameters describe no CRS: a radius of zero or below, a
        // scale factor that is not positive, or a cone with no apex angle.
        // PROJ refuses those strings, so none is written (#844). The rest state
        // a sound CRS and a grid that cannot be put in it.
        assert!(geom.dims().is_some(), "{what}: dims");
        let names_no_crs = [
            "a §3.12 scale factor of zero",
            "a §3.12 scale factor that is not a number",
            "a Lambert cone on a declared radius of zero",
            "a polar stereographic plane on a declared radius of zero",
            "a polar stereographic plane on a negative declared radius",
            "a Lambert cone with both parallels on the equator",
        ]
        .contains(&what);
        assert_eq!(geom.proj4().is_none(), names_no_crs, "{what}: proj4");
    }
}

/// Every answer a planar grid gives measures its Earth the same way, on both
/// sides of one cell (#1002).
///
/// The declared radius is swept across `|dx|` for each family, and for the two
/// whose plane is a second factor times that radius, the factor is pushed past
/// one so the family's own plane is wider than the declared Earth. Each grid is
/// three cells starting at the projection's center, so no answer is lost to a
/// point off the projection's reach: whatever declines here declines because of
/// the radius.
#[test]
fn every_answer_measures_a_planar_grid_against_the_same_earth() {
    let ps = PolarStereoParams {
        ni: 3,
        nj: 3,
        lat_first: 89.0,
        lon_first: 0.0,
        lov: 0.0,
        lad: 60.0,
        ..cmc_polar()
    };
    let lambert = LambertParams {
        ni: 3,
        nj: 3,
        lat_first: 25.0,
        lon_first: -95.0,
        ..eta_lambert()
    };
    let tm = TransverseMercatorParams {
        ni: 3,
        nj: 3,
        lat_ref: 0.0,
        lon_ref: 0.0,
        scale_factor: 1.5,
        false_easting_m: 0.0,
        false_northing_m: 0.0,
        x1_metres: 0.0,
        y1_metres: 0.0,
        ..ukv_transverse_mercator()
    };
    let laea = LambertAzimuthalParams {
        ni: 3,
        nj: 3,
        lat_first: 52.0,
        lon_first: 10.0,
        ..efas_lambert_azimuthal()
    };
    let mut declined = 0;
    let mut placed = 0;
    for ratio in [0.3, 0.6, 0.9, 0.99, 1.01, 1.2, 1.9, 2.5, 10.0] {
        let grids = [
            GridGeometry::PolarStereo(PolarStereoParams {
                earth_radius_m: ratio * ps.dx_metres,
                ..ps
            }),
            GridGeometry::Lambert(LambertParams {
                earth_radius_m: ratio * lambert.dx_metres,
                ..lambert
            }),
            GridGeometry::TransverseMercator(TransverseMercatorParams {
                semi_major_m: ratio * tm.dx_metres,
                semi_minor_m: ratio * tm.dx_metres,
                ..tm
            }),
            GridGeometry::LambertAzimuthal(LambertAzimuthalParams {
                semi_major_m: ratio * laea.dx_metres,
                semi_minor_m: ratio * laea.dx_metres,
                ..laea
            }),
        ];
        for geom in grids {
            let what = format!("{:?} at R = {ratio}·|dx|", geom.kind());
            let offered = geom.reprojectable(Scan::north_down());
            assert_eq!(offered, ratio > 1.0, "{what}: reprojectable");
            assert_eq!(geom.lonlat_bbox().is_some(), offered, "{what}: bbox");
            assert_eq!(geom.plane_affine().is_some(), offered, "{what}: affine");
            assert_eq!(geom.forward(0, 0).is_some(), offered, "{what}: forward");
            assert_eq!(
                (geom.forward_at())(0, 0).is_some(),
                offered,
                "{what}: forward_at"
            );
            // The grid's own first point, read back.
            let first = geom.first_point().filter(|_| offered);
            let found = first.and_then(|(lat, lon)| geom.inverse(lat, lon));
            assert_eq!(found.is_some(), offered, "{what}: inverse");
            if offered {
                placed += 1;
            } else {
                declined += 1;
            }
        }
    }
    assert!(
        placed > 0 && declined > 0,
        "both sides of the floor are swept"
    );
}

/// A grid in the band #1002 names declines `inverse` as well, for every point:
/// a probe on a grid that is not placed answers nothing, as `forward` does.
#[test]
fn a_grid_smaller_than_its_declared_earth_inverts_no_point() {
    let healthy = cmc_polar();
    let shrunk = GridGeometry::PolarStereo(PolarStereoParams {
        earth_radius_m: 45_000.0,
        ..healthy
    });
    assert!(
        PolarStereoProjector::new(PolarStereoParams {
            earth_radius_m: 45_000.0,
            ..healthy
        })
        .is_well_defined(),
        "the projector's own plane, 2·R·k₀ = 84 km, carries a 60 km cell"
    );
    // Every grid point of the shrunk grid, as the projector places them: the
    // closure answers none of them.
    let proj = PolarStereoProjector::new(PolarStereoParams {
        earth_radius_m: 45_000.0,
        ..healthy
    });
    let inverse = shrunk.inverse_at();
    for (i, j) in [(0, 0), (67, 47), (134, 94)] {
        let (lat, lon) = proj.grid_point_lonlat(i, j);
        assert!(lat.is_finite() && lon.is_finite());
        assert!(
            proj.inverse(lat, lon).is_some(),
            "the bare projector finds ({i}, {j})"
        );
        assert_eq!(inverse(lat, lon), None, "the geometry does not ({i}, {j})");
    }
}

/// A well-defined projection still has places it cannot reach.
///
/// Lambert azimuthal equal-area maps the globe onto a disc whose outside is
/// nowhere at all, and an oversized §3.140 — the EFAS domain at 900 km spacing
/// rather than 200 km — puts most of its grid off it. `grid_point_lonlat`
/// answers `(NaN, NaN)` there, which reaches a host as JSON `null` and poisons
/// an exporter's coordinates. The geostationary arm has always called that
/// space; so does this one now.
#[test]
fn a_grid_point_off_the_projection_disc_is_space_not_a_nan() {
    let geom = GridGeometry::LambertAzimuthal(LambertAzimuthalParams {
        ni: 40,
        nj: 40,
        dx_metres: 900_000.0,
        dy_metres: 900_000.0,
        ..efas_lambert_azimuthal()
    });
    // The origin corner is a real place — the grid is part-way off the disc,
    // not wholly off it, so the family is not declined as a whole.
    let (lat, lon) = geom.forward(0, 0).expect("the origin corner is on Earth");
    assert!((lat - 35.0).abs() < 1e-6 && (lon - -10.0).abs() < 1e-6);
    assert_eq!(geom.forward(39, 39), None, "the far corner is off the disc");
    // And the box is still drawn around the part that exists.
    assert!(geom.lonlat_bbox().is_some());
}

/// The space-view bbox fallback answers for the case it documents, and only it.
///
/// `GeostationaryProjector::lonlat_bbox` returns `None` for two different
/// reasons. A full disc whose whole perimeter is limb has nothing on-disc to
/// walk, and framing the hemisphere in view is right for it. A raster of one
/// column — or one row, or a zero scan-angle step — is a grid with no extent at
/// all, and `inverse` declines every point of it; framing a hemisphere there
/// describes a grid the message does not contain.
#[test]
fn a_space_view_with_no_raster_to_walk_is_not_framed_as_a_hemisphere() {
    let single_column = GridGeometry::Geostationary(GeostationaryParams {
        ni: 1,
        ..abi_mesoscale()
    });
    assert_eq!(single_column.lonlat_bbox(), None);
    assert_eq!(
        single_column.inverse(0.0, -75.0),
        None,
        "the inverse it has to agree with"
    );
    // `forward` is the one answer a one-column raster keeps, and the line is
    // deliberate rather than an omission: that pixel's line of sight really
    // does hit the Earth, so it has a position. `inverse` is an *interpolating*
    // query and needs two points per axis to have a cell; `lonlat_bbox` is a
    // window and a single column has no extent to frame. Naming the point is
    // not the same claim as framing a map on it.
    assert!(
        single_column.forward(0, 0).is_some(),
        "a real pixel still has a position",
    );

    // A zero scan-angle step is different: it puts every pixel on one plane
    // coordinate, so there is no position to name and no affine to state.
    let zero_step = GridGeometry::Geostationary(GeostationaryParams {
        dx_rad: 0.0,
        ..abi_mesoscale()
    });
    assert_eq!(zero_step.lonlat_bbox(), None);
    assert_eq!(zero_step.inverse(0.0, -75.0), None);
    assert_eq!(
        zero_step.plane_affine(),
        None,
        "an affine with a zero step places the whole raster on one pixel",
    );

    // The case the fallback is for, kept: a walkable raster whose perimeter is
    // entirely off the disc (the apparent radius is ~0.151 rad, and this window
    // is ±0.2) still frames the hemisphere in view.
    let full_disc = GridGeometry::Geostationary(GeostationaryParams {
        x0: -0.2,
        dx_rad: 0.4 / 99.0,
        y0: -0.2,
        dy_rad: 0.4 / 99.0,
        ..abi_mesoscale()
    });
    assert_eq!(
        full_disc.lonlat_bbox(),
        Some(LonLatBox::new(-90.0, 90.0, -165.0, 15.0))
    );
}

/// The planar families hold the same line, revisited in #603 and kept.
///
/// `PlanarGridProjector::inverse` refuses a raster of one column (or one row);
/// `planar_grid_is_placeable` deliberately does not, so `forward` and
/// `plane_affine` still answer for one. Asked again whether that split should
/// close, the answer is still no, for the reason the space-view case above
/// gives: `inverse` interpolates and needs two points per axis to have a cell,
/// while a real grid point has a position whether or not anything can be
/// interpolated across it, and the plane the raster sits in is a fact about the
/// message. Only the space-view side was pinned before; the split is a property
/// of the shared planar body, so it is pinned here too rather than left to be
/// rediscovered.
///
/// The one answer that differs from the space-view case is the box, and on
/// purpose: a §3.20 column of 95 points is a meridional transect whose perimeter
/// walk finds its real extent, whereas `GeostationaryProjector::lonlat_bbox`
/// declines because its fallback would frame a whole hemisphere on it.
#[test]
fn a_planar_raster_too_thin_to_interpolate_still_has_a_position() {
    let column = GridGeometry::PolarStereo(PolarStereoParams {
        ni: 1,
        ..cmc_polar()
    });
    assert_eq!(
        column.inverse(60.0, -90.0),
        None,
        "one column has no cell to interpolate across"
    );
    let (lat, lon) = column
        .forward(0, 0)
        .expect("a real grid point has a position");
    assert!((lat - cmc_polar().lat_first).abs() < 1e-9, "lat {lat}");
    assert!((lon - 249.73).abs() < 1e-9, "lon {lon}");
    assert!(
        column.plane_affine().is_some(),
        "the plane the column sits in is stated by the message"
    );
    let LonLatBox {
        lat_min, lat_max, ..
    } = column.lonlat_bbox().expect("the column's own extent");
    assert!(
        lat_max - lat_min > 40.0,
        "a 95-point transect spans real latitude, got {lat_min}..{lat_max}"
    );

    // Lambert reaches the same body by the same route, so the rule is the
    // shared one and not a polar-stereographic accident.
    let row = GridGeometry::Lambert(LambertParams {
        nj: 1,
        ..eta_lambert()
    });
    assert_eq!(row.inverse(40.0, -100.0), None);
    assert!(row.forward(0, 0).is_some());
    assert!(row.plane_affine().is_some());
}

/// A point `f` cells past grid point `edge`, continuing the step from its
/// neighbor `inner`, by straight extrapolation in latitude and longitude.
/// Good to a few hundredths of a cell at the half-cell scale this is used at.
fn past(geom: &GridGeometry, edge: (u32, u32), inner: (u32, u32), f: f64) -> (f64, f64) {
    let (a, b) = (
        geom.forward(edge.0, edge.1).expect("edge point placed"),
        geom.forward(inner.0, inner.1).expect("inner point placed"),
    );
    let dlon = (a.1 - b.1 + 540.0).rem_euclid(360.0) - 180.0;
    (a.0 + f * (a.0 - b.0), a.1 + f * dlon)
}

#[test]
fn the_inverse_over_the_cells_reaches_half_a_cell_past_every_edge() {
    // The source view draws each point as a cell centered on it, so its
    // overlays ask an inverse that answers out to the picture's edge (#1464).
    // Inside the grid it is `inverse_at`; up to half a cell past an outer
    // point it answers the fractional index there, which `inverse_at`
    // refuses; past half a cell it refuses too. The geographic families are
    // regional here, so every edge is an edge; the global grids' longitude
    // is the next test's.
    let regional_latlon = GridGeometry::LatLon(LatLonParams {
        ni: 16,
        nj: 31,
        lat_first: 30.0,
        lon_first: 0.0,
        lat_last: 60.0,
        lon_last: 30.0,
    });
    // A Gaussian grid's rows are all of its roots, pole to pole, so it has
    // no regional form; its rows' ends are the next test's.
    let families = every_modeled_family()
        .into_iter()
        .filter(|g| !matches!(g, GridGeometry::LatLon(_) | GridGeometry::Gaussian(_)))
        .chain([regional_latlon]);
    for geom in families {
        let kind = geom.kind();
        let (ni, nj) = geom.dims().expect("dims");
        let (cells, points) = (geom.cell_inverse_at(), geom.inverse_at());
        for j in (0..nj).step_by(7) {
            for i in (0..ni).step_by(7) {
                let (lat, lon) = geom.forward(i, j).expect("placed");
                let (c, p) = (cells(lat, lon), points(lat, lon));
                let (Some(c), Some(p)) = (c, p) else {
                    panic!("{kind} ({i}, {j}) at ({lat}, {lon}): {c:?} against {p:?}");
                };
                assert!(
                    (c.i - p.i).abs() < 1e-9 && (c.j - p.j).abs() < 1e-9,
                    "{kind} ({i}, {j}): {c:?} against {p:?}"
                );
            }
        }
        // Each edge's middle point, the step outward along its axis, and the
        // index that names the edge.
        let (mi, mj) = (ni / 2, nj / 2);
        let edges = [
            ((0, mj), (1, mj), true, 0.0),
            ((ni - 1, mj), (ni - 2, mj), true, f64::from(ni - 1)),
            ((mi, 0), (mi, 1), false, 0.0),
            ((mi, nj - 1), (mi, nj - 2), false, f64::from(nj - 1)),
        ];
        for (edge, inner, along_i, at) in edges {
            let outward = if at == 0.0 { -1.0 } else { 1.0 };
            let (lat, lon) = past(&geom, edge, inner, 0.4);
            assert!(
                points(lat, lon).is_none(),
                "{kind} {edge:?}: inverse_at is unchanged"
            );
            let got = cells(lat, lon).unwrap_or_else(|| panic!("{kind} {edge:?}: 0.4 past"));
            let index = if along_i { got.i } else { got.j };
            assert!(
                (index - (at + 0.4 * outward)).abs() < 0.05,
                "{kind} {edge:?}: 0.4 past lands at {got:?}"
            );
            let (lat, lon) = past(&geom, edge, inner, 0.7);
            assert!(
                cells(lat, lon).is_none(),
                "{kind} {edge:?}: 0.7 past is off the cells"
            );
        }
    }
}

#[test]
fn a_global_grid_gives_each_meridian_one_column_over_the_cells() {
    // A global grid has no east or west edge: its first column's cell runs
    // half a column west of it, the last column's half a column east, and the
    // two meet. So a meridian just west of the first column is column -0.3,
    // the picture's left edge, not ni - 0.3 on its right (#1464).
    for geom in [
        GridGeometry::LatLon(ecmwf_wrapping()),
        GridGeometry::Gaussian(n80_gaussian()),
    ] {
        let kind = geom.kind();
        let (ni, nj) = geom.dims().expect("dims");
        let cells = geom.cell_inverse_at();
        let (lat, lon) = past(&geom, (0, nj / 2), (1, nj / 2), 0.3);
        let west = cells(lat, lon).expect("on the cells");
        assert!((west.i + 0.3).abs() < 1e-6, "{kind}: {west:?}");
        let (lat, lon) = past(&geom, (0, nj / 2), (1, nj / 2), 0.7);
        let wrapped = cells(lat, lon).expect("on the cells");
        assert!(
            (wrapped.i - (f64::from(ni) - 0.7)).abs() < 1e-6,
            "{kind}: {wrapped:?}"
        );
    }
    // The Gaussian rows run on past the first and last root at the end
    // rows' own spacing, towards the poles, for half a row.
    let geom = GridGeometry::Gaussian(n80_gaussian());
    let (ni, nj) = geom.dims().expect("dims");
    let cells = geom.cell_inverse_at();
    for (edge, inner, at) in [(0, 1, 0.0), (nj - 1, nj - 2, f64::from(nj - 1))] {
        let outward = if at == 0.0 { -1.0 } else { 1.0 };
        let (lat, lon) = past(&geom, (ni / 3, edge), (ni / 3, inner), 0.4);
        let got = cells(lat, lon).expect("half a row past the end is on the cells");
        assert!((got.j - (at + 0.4 * outward)).abs() < 1e-9, "{got:?}");
        let (lat, lon) = past(&geom, (ni / 3, edge), (ni / 3, inner), 0.7);
        assert!(cells(lat, lon).is_none(), "0.7 of a row past is off");
    }
}
