//! The default palettes of a difference and a direction (#1972), through the
//! real path: a committed file read by `Session`, the subject built from what
//! the session lists, `default_palette`, and a render with the options the
//! default filled in.
//!
//! The fixtures are `tests/fixtures/palette_defaults.grib2` (a wind direction
//! and two temperatures whose difference runs from -3 to 8) and
//! `palette_wind_from_direction.nc` (the same direction, named by its CF
//! standard name), built by `tools/build_palette_default_fixtures.py`.

use fieldglass::{
    DecodeOptions, Field, Orientation, PaletteDefault, PaletteOptions, PaletteReason,
    PaletteSubject, RangeSource, Session, default_palette,
};

const GRIB: &[u8] = include_bytes!("fixtures/palette_defaults.grib2");
const NETCDF: &[u8] = include_bytes!("fixtures/palette_wind_from_direction.nc");

/// Messages of `palette_defaults.grib2`.
const DIRECTION: u32 = 0;
const TEMPERATURE_A: u32 = 1;
const TEMPERATURE_B: u32 = 2;

fn session() -> Session {
    Session::open(GRIB.to_vec()).expect("the fixture opens")
}

fn decode(s: &Session, index: u32) -> Field {
    s.decode(index, &DecodeOptions::default()).expect("decodes")
}

/// The subject a host builds for message `index` as read.
fn message_subject(s: &Session, index: u32) -> PaletteSubject {
    let m = s.message(index).expect("listed");
    let mut subject = PaletteSubject::default();
    if let Some(units) = m.units {
        subject = subject.with_units(units);
    }
    if let Some(parameter) = m.parameter {
        subject = subject.with_parameter(parameter);
    }
    subject
}

fn value(field: &Field, cell: usize) -> f64 {
    match &field.values {
        fieldglass::Values::F32(v) => f64::from(v[cell]),
        fieldglass::Values::F64(v) => v[cell],
        other => panic!("unexpected values {other:?}"),
    }
}

/// The RGB the raster painted cell `cell` with. The source raster is the
/// grid as stored, north up, and this grid is stored north to south.
fn rgb(rgba: &[u8], cell: usize) -> [i32; 3] {
    [0, 1, 2].map(|c| i32::from(rgba[cell * 4 + c]))
}

/// The largest per-channel step between two neighboring entries of a
/// palette's lookup table: what "adjacent colors" means here.
fn largest_neighbor_step(lut: &[u8]) -> i32 {
    (0..255)
        .map(|i| step(rgb(lut, i), rgb(lut, i + 1)))
        .max()
        .expect("256 entries")
}

fn step(a: [i32; 3], b: [i32; 3]) -> i32 {
    (0..3)
        .map(|c| (a[c] - b[c]).abs())
        .max()
        .expect("3 channels")
}

fn the_default(subject: &PaletteSubject) -> PaletteDefault {
    default_palette(subject)
        .expect("a known subject")
        .expect("this field has a default")
}

#[test]
fn a_wind_direction_message_is_drawn_cyclic_with_359_9_beside_0_1() {
    let s = session();
    let subject = message_subject(&s, DIRECTION);
    let default = the_default(&subject);
    assert_eq!(default.reason, PaletteReason::Direction, "{subject:?}");
    assert_eq!(default.colormap, "phase");

    let field = decode(&s, DIRECTION);
    // The fixture's first four cells, which the builder pinned.
    let cells = [0.0, 0.1, 359.9, 360.0];
    for (cell, want) in cells.iter().enumerate() {
        assert!((value(&field, cell) - want).abs() < 1e-6, "cell {cell}");
    }

    let options = default.apply_to_palette(PaletteOptions::default());
    let raster = s
        .render(&field, &options, Orientation::NorthUp)
        .expect("renders");
    assert_eq!(
        (raster.range.used_min, raster.range.used_max),
        (Some(0.0), Some(360.0))
    );
    assert_eq!(raster.range.range_source, RangeSource::Manual);
    let palette = s.palette(&field, &options).expect("a palette");
    let near = largest_neighbor_step(&palette.lut);
    let px = |cell| rgb(&raster.rgba, cell);
    // 0 and 360 are the same bearing, and 0.1 and 359.9 are 0.2° apart: each
    // pair paints colors no farther apart than two neighboring entries.
    assert!(
        step(px(0), px(3)) <= near,
        "0 vs 360: {:?} {:?}",
        px(0),
        px(3)
    );
    assert!(
        step(px(1), px(2)) <= near,
        "0.1 vs 359.9: {:?} {:?}",
        px(1),
        px(2)
    );

    // Viridis over the data's range, what this field got before, puts them
    // at opposite ends.
    let before = s
        .render(&field, &PaletteOptions::default(), Orientation::NorthUp)
        .expect("renders");
    let before_rgb = |cell| rgb(&before.rgba, cell);
    assert!(
        step(before_rgb(1), before_rgb(2)) > 100,
        "viridis spreads them apart"
    );
}

#[test]
fn a_difference_is_drawn_balance_symmetric_about_zero_with_zero_in_the_middle() {
    let s = session();
    let a = decode(&s, TEMPERATURE_A);
    let b = decode(&s, TEMPERATURE_B);
    // The subject of a Compare map is its operation, not either field.
    assert_eq!(
        default_palette(&message_subject(&s, TEMPERATURE_A)).expect("known"),
        None
    );
    let diff = s
        .combine(&a, &b, "a_minus_b".parse().expect("an op"))
        .expect("aligned");
    assert_eq!((diff.stats.min, diff.stats.max), (Some(-3.0), Some(8.0)));

    let default = the_default(&PaletteSubject::default().with_combine_op("a_minus_b".into()));
    assert_eq!(default.reason, PaletteReason::Difference);
    assert_eq!(default.colormap, "balance");
    let options = default.apply_to_palette(PaletteOptions::default());
    let raster = s
        .render(&diff, &options, Orientation::NorthUp)
        .expect("renders");
    // ±max|value|: the data runs -3 to 8, so the range is -8 to 8.
    assert_eq!(
        (
            raster.range.used_min,
            raster.range.used_max,
            raster.range.center
        ),
        (Some(-8.0), Some(8.0), Some(0.0))
    );

    // Zero takes the map's middle entry, and a cell of no change paints it.
    let palette = s.palette(&diff, &options).expect("a palette");
    assert_eq!(palette.index(0.0), Some(128));
    let zero = (0..diff.values.len())
        .find(|&c| diff.mask[c] == 1 && value(&diff, c) == 0.0)
        .expect("a cell of no change");
    assert_eq!(rgb(&raster.rgba, zero), rgb(&palette.lut, 128));
    // And +8 and -8 take the two ends.
    assert_eq!(palette.index(8.0), Some(255));
    assert_eq!(palette.index(-8.0), Some(0));
}

#[test]
fn the_user_overrides_the_colormap_and_the_range_of_either_default() {
    let s = session();
    let diff = s
        .combine(
            &decode(&s, TEMPERATURE_A),
            &decode(&s, TEMPERATURE_B),
            "a_minus_b".parse().expect("an op"),
        )
        .expect("aligned");
    let default = the_default(&PaletteSubject::default().with_combine_op("a_minus_b".into()));
    let chosen = PaletteOptions::default()
        .with_colormap(fieldglass::ColormapChoice::Named("viridis".into()))
        .with_min(-1.0)
        .with_max(2.0);
    let options = default.apply_to_palette(chosen.clone());
    assert_eq!(options, chosen, "nothing of the user's is replaced");
    let raster = s
        .render(&diff, &options, Orientation::NorthUp)
        .expect("renders");
    assert_eq!(
        (
            raster.range.used_min,
            raster.range.used_max,
            raster.range.center
        ),
        (Some(-1.0), Some(2.0), None)
    );

    // One end alone is the user's too: the other comes from the data.
    let options = default.apply_to_palette(PaletteOptions::default().with_max(4.0));
    assert_eq!(options.colormap.as_deref(), Some("balance"));
    let raster = s
        .render(&diff, &options, Orientation::NorthUp)
        .expect("renders");
    assert_eq!(
        (raster.range.used_min, raster.range.used_max),
        (Some(-3.0), Some(4.0))
    );

    let dir = decode(&s, DIRECTION);
    let default = the_default(&message_subject(&s, DIRECTION));
    let options = default.apply_to_palette(
        PaletteOptions::default().with_colormap(fieldglass::ColormapChoice::Named("plasma".into())),
    );
    assert_eq!(options.colormap.as_deref(), Some("plasma"));
    let raster = s
        .render(&dir, &options, Orientation::NorthUp)
        .expect("renders");
    assert_eq!(
        (raster.range.used_min, raster.range.used_max),
        (Some(0.0), Some(360.0))
    );
}

#[test]
fn a_netcdf_direction_is_recognized_by_its_standard_name() {
    let s = Session::open(NETCDF.to_vec()).expect("opens");
    let var = s
        .variables()
        .into_iter()
        .find(|v| v.name == "wdir")
        .expect("listed");
    assert_eq!(var.standard_name.as_deref(), Some("wind_from_direction"));
    let mut subject =
        PaletteSubject::default().with_standard_name(var.standard_name.clone().expect("named"));
    if let Some(units) = var.units.clone() {
        subject = subject.with_units(units);
    }
    let default = the_default(&subject);
    assert_eq!(default.reason, PaletteReason::Direction);
    assert_eq!(default.colormap, "phase");
    // The coordinates are listed with no standard name of the wind's.
    for v in s.variables() {
        if v.name != "wdir" {
            assert_ne!(
                v.standard_name.as_deref(),
                Some("wind_from_direction"),
                "{}",
                v.name
            );
        }
    }
}
