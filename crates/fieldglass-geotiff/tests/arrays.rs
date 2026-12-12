//! A GeoTIFF through core's `ArraySource` (#1980): names, axes and
//! attributes; values in physical units, each band by its own scale and
//! offset; the no-data value as the band's type holds it; placement from the
//! file's own tags ahead of CF; and the values `gdallocationinfo` reports at
//! pixels and at points.
//!
//! The oracles are GDAL 3.12.2's: `gdalinfo -json` (`*.gdal.ref.json`),
//! every sample (`*.values.ref.json`) and `gdallocationinfo -xml`
//! (`*.locations.ref.json`), built by `tools/build_geotiff_fixtures.py`
//! (provenance in `tests/fixtures/NOTICE.md`). Embedded with
//! `include_bytes!`, so the suite runs under `wasm32-wasip1`.

// Without `codecs` only the tests over uncompressed fixtures run.
#![cfg_attr(not(feature = "codecs"), allow(dead_code))]

mod common;

use std::ops::Range;

use common::*;
use fieldglass_core::array::{ArraySource, AttributeValue, ElementType, LeftOutCause, attribute};
use fieldglass_core::cf::{SOURCE_ONLY, slice_placement};
use fieldglass_geotiff::{
    BAND_DATA, FieldglassError, GeoTiffArrays, GridGeometry, SampleValue, Tiff,
};
use serde_json::Value;

struct Fixture {
    name: &'static str,
    tif: &'static [u8],
    gdal: &'static str,
    values: &'static str,
    locations: &'static str,
}

macro_rules! fixture {
    ($name:literal) => {
        Fixture {
            name: $name,
            tif: include_bytes!(concat!("fixtures/", $name, ".tif")),
            gdal: include_str!(concat!("fixtures/", $name, ".gdal.ref.json")),
            values: include_str!(concat!("fixtures/", $name, ".values.ref.json")),
            locations: include_str!(concat!("fixtures/", $name, ".locations.ref.json")),
        }
    };
}

/// Every fixture the builder records `gdallocationinfo` for.
const LOCATED: &[Fixture] = &[
    fixture!("strips_le_f32"),
    fixture!("cog_f32_deflate_overviews"),
    fixture!("chunky_tiles_f32_3band_lzw_pred3"),
    fixture!("nodata_frac_f32"),
    fixture!("nodata_nan_f32"),
    fixture!("scaled_i16_3band"),
];

fn located(name: &str) -> &'static Fixture {
    LOCATED.iter().find(|f| f.name == name).unwrap()
}

fn open(bytes: &[u8]) -> GeoTiffArrays<Vec<u8>> {
    GeoTiffArrays::open(bytes.to_vec()).expect("opens")
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// A sample of the values oracle, as a double: floats are their bits.
fn oracle_sample(v: &Value, float32: bool) -> f64 {
    if float32 {
        f64::from(f32::from_bits(u32::try_from(v.as_u64().unwrap()).unwrap()))
    } else {
        v.as_f64().unwrap()
    }
}

/// Every band of the full image, as GDAL reads it.
fn oracle_bands(f: &Fixture) -> Vec<Vec<f64>> {
    let values = json(f.values);
    let level = &values["levels"][0];
    let float32 = level["type"] == "float32";
    level["bands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            b.as_array()
                .unwrap()
                .iter()
                .map(|v| oracle_sample(v, float32))
                .collect()
        })
        .collect()
}

fn whole(arrays: &GeoTiffArrays<Vec<u8>>) -> Vec<Range<u64>> {
    let ifd = arrays.ifd(BAND_DATA).unwrap();
    vec![
        0..u64::from(ifd.samples_per_pixel()),
        0..ifd.height(),
        0..ifd.width(),
    ]
}

/// Two numbers as `gdallocationinfo` prints them (`%.15g`) and as read.
fn same_printed(gdal: &str, ours: f64) -> bool {
    match gdal.parse::<f64>() {
        Ok(g) if g.is_nan() => ours.is_nan(),
        Ok(g) => (g - ours).abs() <= 1e-14 * g.abs().max(1.0),
        Err(_) => false,
    }
}

#[test]
fn the_first_image_is_band_data_on_band_y_and_x() {
    let f = located("strips_le_f32");
    let arrays = open(f.tif);
    let group = arrays.group();
    assert_eq!(
        group
            .arrays
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>(),
        [BAND_DATA]
    );
    assert_eq!(BAND_DATA, "band_data");
    let array = &group.arrays[0];
    assert_eq!(array.dimensions, ["band", "y", "x"]);
    assert_eq!(array.element_type, ElementType::Float(32));
    assert_eq!(
        group
            .dimensions
            .iter()
            .map(|d| (d.name.as_str(), d.length))
            .collect::<Vec<_>>(),
        [("band", 1), ("y", 48), ("x", 64)]
    );
    // Strips of 10 rows across the whole width.
    let grid = array.chunk_grid.as_ref().unwrap();
    assert_eq!(grid.chunk_shape(), [1, 10, 64]);
    assert_eq!(
        attribute(&array.attributes, "_FillValue").and_then(AttributeValue::number),
        Some(-9999.0)
    );
    assert!(arrays.undecodable().is_empty());
}

#[test]
// Its fixtures are compressed.
#[cfg(feature = "codecs")]
fn a_float32_no_data_is_the_value_the_band_holds() {
    // GDAL writes a Float32 band's no-data as the float it holds, and its
    // `gdalinfo` reports that as -9999.9: compared as reported, the sea
    // would be data.
    let f = located("nodata_frac_f32");
    assert_eq!(json(f.gdal)["bands"][0]["noDataValue"], -9999.9);
    let arrays = open(f.tif);
    let ifd = arrays.ifd(BAND_DATA).unwrap();
    assert_eq!(ifd.gdal_nodata(), Some("-9999.900390625"));
    assert_eq!(ifd.nodata(), Some(SampleValue::F32(-9999.9)));
    let fill = attribute(&arrays.group().arrays[0].attributes, "_FillValue")
        .and_then(AttributeValue::number)
        .unwrap();
    assert_eq!(fill, -9_999.900_390_625);
    // Every cell GDAL wrote as the no-data is masked, and nothing else.
    let raw = &oracle_bands(f)[0];
    let physical = arrays
        .read_region_physical(BAND_DATA, &whole(&arrays))
        .unwrap();
    let sea = raw.iter().filter(|&&v| v == fill).count();
    assert!(sea > 100, "the crop's sea is in the fixture: {sea}");
    for (cell, (&gdal, ours)) in raw.iter().zip(&physical).enumerate() {
        if gdal == fill {
            assert_eq!(*ours, None, "cell {cell}");
        } else {
            assert_eq!(*ours, Some(gdal), "cell {cell}");
        }
    }
}

#[test]
fn a_no_data_written_as_its_type_cannot_hold_it_masks_its_cast() {
    // An Int16 band with -9999.5 and a Float32 band with -9999.9, as
    // writers other than GDAL write them.
    let tif = include_bytes!("fixtures/hand/nodata_fractional.tif");
    let values = json(include_str!(
        "fixtures/hand/nodata_fractional.values.ref.json"
    ));
    let arrays = open(tif);
    let cases = [
        (BAND_DATA, "-9999.5", SampleValue::I16(-10_000), -10_000.0),
        (
            "image_1",
            "-9999.9",
            SampleValue::F32(-9999.9),
            -9_999.900_390_625,
        ),
    ];
    for (n, (array, text, cast, fill)) in cases.into_iter().enumerate() {
        let ifd = arrays.ifd(array).unwrap();
        assert_eq!(ifd.gdal_nodata(), Some(text));
        assert_eq!(ifd.nodata(), Some(cast));
        assert_eq!(
            attribute(&arrays.group().arrays[n].attributes, "_FillValue")
                .and_then(AttributeValue::number),
            Some(fill)
        );
        let level = &values["ifds"][n];
        let float32 = level["type"] == "float32";
        let gdal: Vec<Option<f64>> = level["bands"][0]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| Some(oracle_sample(v, float32)))
            .collect();
        let region = [0..1, 0..1, 0..4];
        assert_eq!(arrays.read_region(array, &region).unwrap(), gdal);
        // The cast value, which an unwritten block of the band reads as, is
        // the fill; the value the text truncates to is data.
        assert_eq!(gdal[0], Some(fill));
        let mut expected = gdal.clone();
        expected[0] = None;
        assert_eq!(
            arrays.read_region_physical(array, &region).unwrap(),
            expected,
            "{array}"
        );
    }
}

#[test]
// Its fixtures are compressed.
#[cfg(feature = "codecs")]
fn a_nan_no_data_is_read_exactly() {
    let f = located("nodata_nan_f32");
    let arrays = open(f.tif);
    let ifd = arrays.ifd(BAND_DATA).unwrap();
    assert_eq!(ifd.gdal_nodata(), Some("nan"));
    assert!(matches!(ifd.nodata(), Some(SampleValue::F32(v)) if v.is_nan()));
    let info = json(f.gdal);
    assert_eq!(info["bands"][0]["noDataValue"], "NaN");
    let raw = &oracle_bands(f)[0];
    let physical = arrays
        .read_region_physical(BAND_DATA, &whole(&arrays))
        .unwrap();
    let mut nan = 0;
    for (cell, (&gdal, ours)) in raw.iter().zip(&physical).enumerate() {
        if gdal.is_nan() {
            nan += 1;
            // No number: every host masks a cell that isn't finite.
            assert!(ours.is_none_or(f64::is_nan), "cell {cell}: {ours:?}");
        } else {
            assert_eq!(*ours, Some(gdal), "cell {cell}");
        }
    }
    assert!(nan > 100, "{nan}");
}

#[test]
// Its fixtures are compressed.
#[cfg(feature = "codecs")]
fn each_band_is_unpacked_by_its_own_scale_and_offset() {
    let f = located("scaled_i16_3band");
    let arrays = open(f.tif);
    let info = json(f.gdal);
    let ifd = arrays.ifd(BAND_DATA).unwrap();
    let raw = oracle_bands(f);
    let gdal_bands = info["bands"].as_array().unwrap();
    let mut rules = Vec::new();
    for (b, band) in gdal_bands.iter().enumerate() {
        let meta = ifd.band_metadata(u16::try_from(b).unwrap());
        let (scale, offset) = (band["scale"].as_f64(), band["offset"].as_f64());
        assert_eq!(meta.scale(), scale, "band {b}");
        assert_eq!(meta.offset(), offset, "band {b}");
        assert_eq!(meta.units(), band["unit"].as_str(), "band {b}");
        assert_eq!(meta.description(), band["description"].as_str(), "band {b}");
        rules.push((scale.unwrap(), offset.unwrap()));
    }
    assert_eq!(ifd.band_metadata(3), Default::default());
    assert!(
        rules.windows(2).all(|w| w[0] != w[1]),
        "every band differs: {rules:?}"
    );

    // Every band, in one read and band by band, as GDAL's scale and offset
    // take the stored values.
    let nodata = gdal_bands[0]["noDataValue"].as_f64().unwrap();
    let all = arrays
        .read_region_physical(BAND_DATA, &whole(&arrays))
        .unwrap();
    let per_band = 64 * 48;
    for (b, (&(scale, offset), stored)) in rules.iter().zip(&raw).enumerate() {
        let expected: Vec<Option<f64>> = stored
            .iter()
            .map(|&v| (v != nodata).then_some(v * scale + offset))
            .collect();
        assert_eq!(
            &all[b * per_band..(b + 1) * per_band],
            &expected[..],
            "band {b}"
        );
        let b64 = b as u64;
        let one = arrays
            .read_region_physical(BAND_DATA, &[b64..b64 + 1, 0..48, 0..64])
            .unwrap();
        assert_eq!(one, expected, "band {b} alone");
        // And the rule for the band held is the one that gave it.
        let rule = arrays
            .unpacking(BAND_DATA, &[Some(b64), None, None])
            .unwrap();
        assert_eq!((rule.scale(), rule.offset()), (scale, offset), "band {b}");
        assert_eq!(rule.fill_values(), [nodata]);
    }
    // Across the bands no one rule holds, and the array states none.
    assert_eq!(arrays.unpacking(BAND_DATA, &[None, None, None]), None);
    let attributes = &arrays.group().arrays[0].attributes;
    for name in ["scale_factor", "add_offset", "units", "long_name"] {
        assert!(attribute(attributes, name).is_none(), "{name}");
    }
    assert!(attribute(attributes, "_FillValue").is_some());
}

#[test]
fn a_band_rule_every_band_shares_is_the_arrays() {
    // One band: its units and description are the array's.
    let mut entries = strip_image(CLASSIC_LE, 4, 1, 4);
    entries.push(e(258, SHORT, &[8]));
    entries.push(text(
        42112,
        r#"<GDALMetadata><Item name="SCALE" sample="0" role="scale">2</Item><Item name="U" sample="0" role="unittype">K</Item><Item name="D" sample="0" role="description">air</Item></GDALMetadata>"#,
    ));
    let built = build(CLASSIC_LE, &[entries]);
    let arrays = open(&built.bytes);
    let attributes = &arrays.group().arrays[0].attributes;
    let number = |n| attribute(attributes, n).and_then(AttributeValue::number);
    let words = |n| attribute(attributes, n).and_then(AttributeValue::text);
    assert_eq!(number("scale_factor"), Some(2.0));
    // No band states an offset, so the array states none.
    assert_eq!(number("add_offset"), None);
    assert_eq!(words("units"), Some("K"));
    assert_eq!(words("long_name"), Some("air"));
    // The data area is a ramp from 0.
    assert_eq!(
        arrays
            .read_region_physical(BAND_DATA, &[0..1, 0..1, 0..4])
            .unwrap(),
        [Some(0.0), Some(2.0), Some(4.0), Some(6.0)]
    );
    let rule = arrays.unpacking(BAND_DATA, &[None, None, None]).unwrap();
    assert_eq!(rule.scale(), 2.0);
}

#[test]
fn a_gdal_metadata_that_is_not_xml_is_ignored_and_listed() {
    let mut entries = strip_image(CLASSIC_LE, 4, 1, 4);
    entries.push(e(258, SHORT, &[8]));
    entries.push(text(42112, "<GDALMetadata><Item>"));
    let built = build(CLASSIC_LE, &[entries]);
    let tiff = Tiff::read(&built.bytes).unwrap();
    assert!(tiff.ifds()[0].band_metadata(0).is_empty());
    let problem = tiff
        .problems()
        .iter()
        .find(|p| p.tag() == Some(42112))
        .expect("listed");
    assert!(
        problem.message().contains("not well-formed XML"),
        "{problem}"
    );
}

#[test]
// Its fixtures are compressed.
#[cfg(feature = "codecs")]
fn values_at_pixels_and_points_are_gdallocationinfos() {
    for f in LOCATED {
        let arrays = open(f.tif);
        let locations = json(f.locations);
        let info = json(f.gdal);
        let name = f.name;
        let placed = slice_placement(&arrays, BAND_DATA, 1, 2).unwrap();
        let ifd = arrays.ifd(BAND_DATA).unwrap();
        assert_eq!(Some(placed.geometry.clone()), ifd.grid_geometry().unwrap());
        let inverse = placed.geometry.inverse_at();
        for (kind, list) in [("pixel", "pixels"), ("point", "points")] {
            for p in locations[list].as_array().unwrap() {
                let (column, row) = (p["pixel"].as_u64().unwrap(), p["line"].as_u64().unwrap());
                if kind == "point" {
                    // The point lands in the pixel GDAL found it in.
                    let q = p["query"].as_array().unwrap();
                    let (lon, lat) = (q[0].as_f64().unwrap(), q[1].as_f64().unwrap());
                    let at = inverse(lat, lon).unwrap_or_else(|| panic!("{name}: {q:?}"));
                    assert_eq!(
                        (at.i.round() as u64, at.j.round() as u64),
                        (column, row),
                        "{name}: {q:?}"
                    );
                }
                for band in p["bands"].as_array().unwrap() {
                    let b = band["band"].as_u64().unwrap() - 1;
                    let region = [b..b + 1, row..row + 1, column..column + 1];
                    let raw = arrays.read_region(BAND_DATA, &region).unwrap()[0].unwrap();
                    let gdal = band["value"].as_str().unwrap();
                    assert!(same_printed(gdal, raw), "{name} {p}: {raw} vs {gdal}");
                    // In physical units, as GDAL's scale and offset take it.
                    let physical = arrays.read_region_physical(BAND_DATA, &region).unwrap()[0];
                    let gband = &info["bands"][b as usize];
                    // GDAL reports a Float32 band's no-data rounded
                    // (-9999.9); the band holds it as a float.
                    let nodata = gband["noDataValue"].as_f64().map(|n| {
                        if gband["type"] == "Float32" {
                            f64::from(n as f32)
                        } else {
                            n
                        }
                    });
                    if nodata == Some(raw) || (gdal == "nan" && raw.is_nan()) {
                        assert!(physical.is_none_or(f64::is_nan), "{name} {p}");
                        continue;
                    }
                    let scale = gband["scale"].as_f64().unwrap_or(1.0);
                    let offset = gband["offset"].as_f64().unwrap_or(0.0);
                    assert_eq!(physical, Some(raw * scale + offset), "{name} {p}");
                }
            }
        }
    }
}

#[test]
fn the_placement_is_the_files_own_on_its_y_and_x_axes_only() {
    let arrays = open(located("strips_le_f32").tif);
    let geometry = arrays
        .ifd(BAND_DATA)
        .unwrap()
        .grid_geometry()
        .unwrap()
        .unwrap();
    let stated = arrays.stated_placement(BAND_DATA, 1, 2).unwrap().unwrap();
    assert_eq!(stated.geometry, geometry);
    assert!(matches!(geometry, GridGeometry::LatLon(_)));
    // Any other pair of axes, and any other name, is left to CF.
    assert!(arrays.stated_placement(BAND_DATA, 2, 1).is_none());
    assert!(arrays.stated_placement(BAND_DATA, 0, 2).is_none());
    assert!(arrays.stated_placement("image_1", 1, 2).is_none());
    let across = slice_placement(&arrays, BAND_DATA, 0, 2).unwrap();
    assert_eq!(across.geometry.label(), SOURCE_ONLY);
}

#[test]
fn a_crs_not_placed_is_drawn_in_its_own_raster() {
    let albers = include_bytes!("fixtures/crs/albers_5070.tif");
    let nsidc = include_bytes!("fixtures/crs/nsidc_3413.tif");
    let mut declared = Vec::new();
    for bytes in [&albers[..], &nsidc[..]] {
        let arrays = open(bytes);
        assert!(arrays.ifd(BAND_DATA).unwrap().grid_geometry().is_err());
        let placed = slice_placement(&arrays, BAND_DATA, 1, 2).unwrap();
        let GridGeometry::Unsupported { label, declared: d } = placed.geometry else {
            panic!("{:?}", placed.geometry);
        };
        assert_eq!(label, SOURCE_ONLY);
        declared.push(d.expect("a fingerprint"));
    }
    // Two CRSs declined are still two grids.
    assert_ne!(declared[0], declared[1]);
}

#[test]
fn model_tags_without_a_crs_are_the_placements_error() {
    // A tie point and pixel scale, and no GeoKey directory to say in what CRS:
    // damaged, so placing the slice fails rather than guessing.
    let mut entries = strip_image(CLASSIC_LE, 4, 1, 4);
    entries.push(e(258, SHORT, &[8]));
    entries.push(e(
        33550,
        DOUBLE,
        &[1f64.to_bits(), 1f64.to_bits(), 0f64.to_bits()],
    ));
    entries.push(e(
        33922,
        DOUBLE,
        &[0u64, 0, 0, 10f64.to_bits(), 50f64.to_bits(), 0],
    ));
    let built = build(CLASSIC_LE, &[entries]);
    let arrays = open(&built.bytes);
    let err = slice_placement(&arrays, BAND_DATA, 1, 2).unwrap_err();
    assert!(matches!(err.kind(), FieldglassError::Parse(_)), "{err}");
    assert!(err.to_string().contains("no GeoKey directory"), "{err}");
}

#[test]
fn later_pages_are_image_n_and_overviews_are_no_arrays() {
    let s = CLASSIC_LE;
    let page = |width, height, subfile| {
        let mut entries = strip_image(s, width, height, width * height);
        entries.push(e(254, LONG, &[subfile]));
        entries.push(e(258, SHORT, &[8]));
        entries
    };
    let built = build(
        s,
        &[
            page(4, 2, 0),
            page(2, 1, 1), // an overview of the first page
            page(4, 3, 2), // a second page: as wide, taller
            page(4, 2, 2), // a third, the first's size
        ],
    );
    let arrays = open(&built.bytes);
    let group = arrays.group();
    let described: Vec<(&str, Vec<&str>)> = group
        .arrays
        .iter()
        .map(|a| {
            (
                a.name.as_str(),
                a.dimensions.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        described,
        [
            ("band_data", vec!["band", "y", "x"]),
            ("image_1", vec!["band", "y_1", "x"]),
            ("image_2", vec!["band", "y", "x"]),
        ]
    );
    assert_eq!(arrays.ifd("image_1").unwrap().index(), 2);
    assert_eq!(arrays.ifd("image_2").unwrap().index(), 3);
    assert_eq!(
        group
            .dimensions
            .iter()
            .map(|d| (d.name.as_str(), d.length))
            .collect::<Vec<_>>(),
        [("band", 1), ("y", 2), ("x", 4), ("y_1", 3)]
    );
    // Each page reads its own strip: the ramp from the data area's start.
    assert_eq!(
        arrays.read_region("image_1", &[0..1, 2..3, 0..2]).unwrap(),
        [Some(8.0), Some(9.0)]
    );
}

#[test]
fn imagery_and_damage_are_listed_with_the_refusal_a_read_gives() {
    let rgb = open(include_bytes!("fixtures/rgb_jpeg_ycbcr.tif"));
    let listed = rgb.undecodable();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, BAND_DATA);
    assert_eq!(listed[0].cause, LeftOutCause::Unsupported);
    let read = rgb.read_region(BAND_DATA, &[0..1, 0..1, 0..1]).unwrap_err();
    assert_eq!(listed[0].reason, read.to_string());

    let mut entries = strip_image(CLASSIC_LE, 4, 1, 4);
    entries.push(e(258, SHORT, &[8]));
    entries.push(e(262, SHORT, &[7]));
    let damaged = open(&build(CLASSIC_LE, &[entries]).bytes);
    let listed = damaged.undecodable();
    assert_eq!(listed[0].cause, LeftOutCause::UnreadableMetadata);

    let mut entries = strip_image(CLASSIC_LE, 4, 1, 4);
    entries.push(e(258, SHORT, &[1]));
    let one_bit = open(&build(CLASSIC_LE, &[entries]).bytes);
    let listed = one_bit.undecodable();
    assert!(
        matches!(&listed[0].cause, LeftOutCause::UnsupportedDtype { dtype } if dtype.contains("[1]")),
        "{listed:?}"
    );
    assert!(matches!(
        one_bit.group().arrays[0].element_type,
        ElementType::Other(_)
    ));
}

#[test]
fn a_name_that_is_no_array_is_refused() {
    let arrays = open(located("strips_le_f32").tif);
    for read in [
        arrays.read_region("image_1", &[0..1, 0..1, 0..1]),
        arrays.read_region_physical("image_1", &[0..1, 0..1, 0..1]),
    ] {
        assert!(matches!(read, Err(FieldglassError::Parse(_))), "{read:?}");
    }
    assert_eq!(arrays.unpacking("image_1", &[Some(0)]), None);
}
