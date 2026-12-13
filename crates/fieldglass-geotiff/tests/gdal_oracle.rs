//! The structure this crate reads, checked against GDAL 3.12.2 on thirty
//! layouts GDAL wrote, all but one of them of one real CHIRPS crop
//! (`tests/fixtures/`, built by `tools/build_geotiff_fixtures.py`; provenance
//! in `NOTICE.md`).
//!
//! Two oracles per fixture. `<name>.gdal.ref.json` is `gdalinfo -json`: size,
//! bands, each band's type and block size, overviews, mask flags and mask
//! overviews, no-data, compression, predictor, interleaving and the geo
//! transform. `<name>.blocks.ref.json` is the offset and size GDAL reports
//! for every block of every band, at full resolution and in every overview.
//!
//! The fixtures are embedded with `include_bytes!`, so the suite runs under
//! `wasm32-wasip1`, which can't open an absolute path.

mod common;

use fieldglass_geotiff::{
    Block, BlockLayout, ByteOrder, Ifd, SampleType, Tiff, TiffVariant, ValueLocation,
};
use serde_json::Value;

struct Fixture {
    name: &'static str,
    tif: &'static [u8],
    gdal: &'static str,
    blocks: &'static str,
}

macro_rules! fixture {
    ($name:literal) => {
        Fixture {
            name: $name,
            tif: include_bytes!(concat!("fixtures/", $name, ".tif")),
            gdal: include_str!(concat!("fixtures/", $name, ".gdal.ref.json")),
            blocks: include_str!(concat!("fixtures/", $name, ".blocks.ref.json")),
        }
    };
}

const FIXTURES: &[Fixture] = &[
    fixture!("strips_le_f32"),
    fixture!("tiles_be_f32_deflate_pred3"),
    fixture!("bigtiff_le_tiles_f64_zstd_pred3"),
    fixture!("bigtiff_be_strips_i16_lzw_pred2"),
    fixture!("cog_f32_deflate_overviews"),
    fixture!("tiles_le_f32_mask_overviews"),
    fixture!("planar_tiles_u16_2band"),
    fixture!("chunky_strips_i32_2band"),
    fixture!("strips_le_i8_packbits"),
    fixture!("tiles_be_u32"),
    fixture!("rgb_jpeg_ycbcr"),
    fixture!("rgba_u8_deflate"),
    fixture!("palette_u8"),
    // Added for pixel decode (#1977).
    fixture!("strips_le_u8_deflate_pred2"),
    fixture!("tiles_be_u64_zstd_pred2"),
    fixture!("strips_be_i64_lzw_pred2"),
    fixture!("strips_le_f32_lzw_pred2"),
    fixture!("tiles_le_f32_sparse_nodata"),
    fixture!("chunky_tiles_f32_3band_lzw_pred3"),
    fixture!("planar_strips_be_f64_3band_deflate_pred3"),
    fixture!("chunky_tiles_be_i32_3band_deflate_pred2"),
    fixture!("cog_f32_zstd22"),
    // Added for the array source (#1980).
    fixture!("nodata_frac_f32"),
    fixture!("nodata_nan_f32"),
    fixture!("scaled_i16_3band"),
    // Added for masks (#1980).
    fixture!("mask_internal_f32"),
    fixture!("mask_sparse_f32"),
    fixture!("alpha_u8_gray"),
    // Added for half precision (#2064), written by GDAL 3.12.3.
    fixture!("tiles_be_f16_deflate_pred3"),
    fixture!("strips_be_f16_lzw_pred2"),
    fixture!("tiles_le_f16_sparse_nodata"),
    fixture!("chunky_tiles_f16_3band_zstd_pred3"),
    fixture!("specials_le_f16_deflate_pred3"),
];

fn read(fixture: &Fixture) -> Tiff {
    Tiff::read(fixture.tif).unwrap_or_else(|e| panic!("{}: {e}", fixture.name))
}

fn fixture(name: &str) -> &'static Fixture {
    FIXTURES.iter().find(|f| f.name == name).unwrap()
}

/// GDAL's name for a sample type.
fn gdal_type(t: Option<SampleType>) -> &'static str {
    match t {
        Some(SampleType::U8) => "Byte",
        Some(SampleType::I8) => "Int8",
        Some(SampleType::U16) => "UInt16",
        Some(SampleType::I16) => "Int16",
        Some(SampleType::U32) => "UInt32",
        Some(SampleType::I32) => "Int32",
        Some(SampleType::U64) => "UInt64",
        Some(SampleType::I64) => "Int64",
        Some(SampleType::F32) => "Float32",
        Some(SampleType::F64) => "Float64",
        Some(SampleType::F16) => "Float16",
        _ => "none of ours",
    }
}

/// The block size GDAL reports: a strip is as wide as the image.
fn block_size(ifd: &Ifd) -> [u64; 2] {
    match ifd.blocks().layout() {
        BlockLayout::Strips { rows_per_strip } => [ifd.width(), rows_per_strip],
        BlockLayout::Tiles { width, length } => [width, length],
        other => panic!("unexpected layout {other:?}"),
    }
}

fn pair(v: &Value) -> [u64; 2] {
    [v[0].as_u64().unwrap(), v[1].as_u64().unwrap()]
}

fn size(ifd: &Ifd) -> [u64; 2] {
    [ifd.width(), ifd.height()]
}

/// GDAL's `IMAGE_STRUCTURE` name for a compression code.
fn gdal_compression(ifd: &Ifd) -> Option<&'static str> {
    match ifd.compression() {
        1 => None,
        5 => Some("LZW"),
        7 if ifd.photometric() == Some(6) => Some("YCbCr JPEG"),
        7 => Some("JPEG"),
        8 => Some("DEFLATE"),
        32773 => Some("PACKBITS"),
        50000 => Some("ZSTD"),
        other => panic!("no GDAL name recorded for compression {other}"),
    }
}

#[test]
fn structure_matches_gdalinfo() {
    for f in FIXTURES {
        let tiff = read(f);
        let info: Value = serde_json::from_str(f.gdal).unwrap();
        let name = f.name;
        assert_eq!(tiff.images().len(), 1, "{name}: one image");
        assert!(
            tiff.unattached_ifds().is_empty(),
            "{name}: every IFD placed"
        );
        let image = &tiff.images()[0];
        let base = &tiff.ifds()[image.ifd()];

        assert_eq!(pair(&info["size"]), size(base), "{name}: size");
        let bands = info["bands"].as_array().unwrap();
        assert_eq!(
            bands.len(),
            usize::from(base.samples_per_pixel()),
            "{name}: bands"
        );

        let structure = &info["metadata"]["IMAGE_STRUCTURE"];
        assert_eq!(
            structure["COMPRESSION"].as_str(),
            gdal_compression(base),
            "{name}: compression"
        );
        let predictor = structure["PREDICTOR"].as_str().map(|p| p.parse().unwrap());
        assert_eq!(
            predictor.unwrap_or(1u16),
            base.predictor(),
            "{name}: predictor"
        );
        let interleave = if base.planar_configuration() == 2 || base.samples_per_pixel() == 1 {
            "BAND"
        } else {
            "PIXEL"
        };
        assert_eq!(structure["INTERLEAVE"], interleave, "{name}: interleave");

        let alpha = base.extra_samples().iter().any(|&s| s == 1 || s == 2);
        let overview_sizes: Vec<[u64; 2]> = image
            .overviews()
            .iter()
            .map(|o| size(&tiff.ifds()[o.ifd()]))
            .collect();
        for (b, band) in bands.iter().enumerate() {
            let what = format!("{name} band {}", b + 1);
            assert_eq!(band["type"], gdal_type(base.sample_type()), "{what}: type");
            assert_eq!(pair(&band["block"]), block_size(base), "{what}: block");
            let gdal_overviews: Vec<[u64; 2]> = band["overviews"]
                .as_array()
                .map(|o| o.iter().map(|o| pair(&o["size"])).collect())
                .unwrap_or_default();
            assert_eq!(gdal_overviews, overview_sizes, "{what}: overviews");

            // No-data: GDAL's number, our text, and our value in the band's
            // type. GDAL reports a Float32 band's no-data rounded for
            // display (-9999.9 for -9999.900390625) and NaN as text.
            match (&band["noDataValue"], base.gdal_nodata()) {
                (Value::Null, None) => {}
                (Value::String(nan), Some(ours)) if nan == "NaN" => {
                    assert!(ours.parse::<f64>().unwrap().is_nan(), "{what}: nodata");
                    assert!(base.nodata().unwrap().to_f64().is_nan(), "{what}: nodata");
                }
                (gdal, Some(ours)) => {
                    let gdal = gdal.as_f64().unwrap();
                    let ours_value = base.nodata().unwrap().to_f64();
                    if base.sample_type() == Some(SampleType::F32) {
                        assert_eq!(f64::from(gdal as f32), ours_value, "{what}: nodata");
                    } else if base.sample_type() == Some(SampleType::F16) {
                        // GDAL reports the tag (-9999); the band holds the
                        // nearest half (-10000), which is what is masked.
                        assert_eq!(Some(gdal), ours.parse::<f64>().ok(), "{what}: nodata");
                        assert_eq!((gdal, ours_value), (-9999.0, -10000.0), "{what}: nodata");
                    } else {
                        assert_eq!(Some(gdal), ours.parse::<f64>().ok(), "{what}: nodata");
                        assert_eq!(gdal, ours_value, "{what}: nodata");
                    }
                }
                (gdal, None) => panic!("{what}: GDAL has no-data {gdal} and we have none"),
            }

            // A mask IFD is GDAL's PER_DATASET mask; an alpha sample masks the
            // color bands and is itself unmasked.
            let flags: Vec<&str> = band["mask"]["flags"]
                .as_array()
                .map(|f| f.iter().map(|f| f.as_str().unwrap()).collect())
                .unwrap_or_default();
            let is_alpha_band = alpha && b + 1 == bands.len();
            let expected: &[&str] = match (image.mask(), alpha) {
                (Some(_), _) => &["PER_DATASET"],
                (None, true) if !is_alpha_band => &["PER_DATASET", "ALPHA"],
                _ => &[],
            };
            assert_eq!(flags, expected, "{what}: mask flags");
            if let Some(mask) = image.mask() {
                assert_eq!(size(&tiff.ifds()[mask]), size(base), "{what}: mask size");
                let gdal_mask_overviews: Vec<[u64; 2]> = band["mask"]["overviews"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|o| pair(&o["size"]))
                    .collect();
                let ours: Vec<[u64; 2]> = image
                    .overviews()
                    .iter()
                    .filter_map(|o| o.mask())
                    .map(|m| size(&tiff.ifds()[m]))
                    .collect();
                assert_eq!(ours, gdal_mask_overviews, "{what}: mask overviews");
            }
        }

        // Every overview shares the image's sample layout, as GDAL requires.
        for o in image.overviews() {
            let ifd = &tiff.ifds()[o.ifd()];
            assert_eq!(
                ifd.sample_type(),
                base.sample_type(),
                "{name}: overview type"
            );
        }
    }
}

#[test]
fn every_block_address_matches_gdal() {
    for f in FIXTURES {
        let tiff = read(f);
        let oracle: Value = serde_json::from_str(f.blocks).unwrap();
        let image = &tiff.images()[0];
        let levels = oracle["levels"].as_array().unwrap();
        assert_eq!(
            levels.len(),
            1 + image.overviews().len(),
            "{}: levels",
            f.name
        );
        let ifds = std::iter::once((image.ifd(), image.mask()))
            .chain(image.overviews().iter().map(|o| (o.ifd(), o.mask())));
        for (level, (ifd, mask)) in levels.iter().zip(ifds) {
            let ifd = &tiff.ifds()[ifd];
            let what = format!("{} IFD {}", f.name, ifd.index());
            assert_eq!(pair(&level["size"]), size(ifd), "{what}: size");
            for (b, band) in level["bands"].as_array().unwrap().iter().enumerate() {
                assert_eq!(pair(&band["block"]), block_size(ifd), "{what}: block");
                // Chunky: every band reads the same blocks. Planar: band b
                // has the b-th grid.
                let plane = if ifd.planar_configuration() == 2 {
                    b as u64
                } else {
                    0
                };
                assert_eq!(
                    grid(ifd, plane),
                    gdal_grid(&band["blocks"]),
                    "{what} band {}: blocks",
                    b + 1
                );
            }
            // GDAL has a mask band read from a mask IFD exactly where this
            // crate grouped one, and its blocks are the same.
            let gdal_mask = &level["mask"];
            assert_eq!(mask.is_some(), !gdal_mask.is_null(), "{what}: mask");
            if let Some(mask) = mask {
                let mask = &tiff.ifds()[mask];
                assert_eq!(
                    pair(&gdal_mask["block"]),
                    block_size(mask),
                    "{what}: mask block"
                );
                assert_eq!(
                    grid(mask, 0),
                    gdal_grid(&gdal_mask["blocks"]),
                    "{what}: mask blocks"
                );
            }
        }
    }
}

/// One plane's blocks, row by row, as the oracle lists them.
fn grid(ifd: &Ifd, plane: u64) -> Vec<[Option<u64>; 2]> {
    let blocks = ifd.blocks();
    let mut ours = Vec::new();
    for row in 0..blocks.down() {
        for col in 0..blocks.across() {
            ours.push(match blocks.at(plane, row, col).unwrap() {
                Block::At(r) => [Some(r.start), Some(r.len)],
                Block::Sparse => [None, None],
                other => panic!("unexpected block {other:?}"),
            });
        }
    }
    ours
}

fn gdal_grid(blocks: &Value) -> Vec<[Option<u64>; 2]> {
    blocks
        .as_array()
        .unwrap()
        .iter()
        .map(|p| [p[0].as_u64(), p[1].as_u64()])
        .collect()
}

#[test]
fn the_mask_comparison_is_not_vacuous() {
    // The image and both overviews of the mask fixture have mask blocks.
    let f = fixture("tiles_le_f32_mask_overviews");
    let oracle: Value = serde_json::from_str(f.blocks).unwrap();
    let masks = oracle["levels"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| !l["mask"].is_null())
        .count();
    assert_eq!(masks, 3);
}

#[test]
fn the_sparse_block_is_the_one_gdal_left_unwritten() {
    // Not vacuous: the sparse comparison above needs a sparse block to compare.
    let tiff = read(fixture("tiles_be_u32"));
    let sparse = tiff.ifds()[0]
        .blocks()
        .iter()
        .filter(|b| *b == Block::Sparse)
        .count();
    assert_eq!(sparse, 1);
}

#[test]
fn header_variant_and_byte_order() {
    for f in FIXTURES {
        let tiff = read(f);
        let big = f.name.starts_with("bigtiff");
        let be = f.name.contains("_be_");
        assert_eq!(
            tiff.variant(),
            if big {
                TiffVariant::BigTiff
            } else {
                TiffVariant::Classic
            },
            "{}",
            f.name
        );
        assert_eq!(
            tiff.byte_order(),
            if be {
                ByteOrder::BigEndian
            } else {
                ByteOrder::LittleEndian
            },
            "{}",
            f.name
        );
        assert_eq!(tiff.size(), f.tif.len() as u64);
    }
}

#[test]
fn geotiff_tags_match_gdals_geotransform() {
    for f in FIXTURES {
        let tiff = read(f);
        let info: Value = serde_json::from_str(f.gdal).unwrap();
        let geo = tiff.ifds()[0].geo();
        let t: Vec<f64> = info["geoTransform"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        let scale = geo.model_pixel_scale().unwrap();
        let tie = geo.model_tiepoint().unwrap();
        // A tie point at raster (0, 0) and a scale: GDAL's origin and steps.
        assert_eq!(&tie[..3], &[0.0, 0.0, 0.0], "{}", f.name);
        // gdalinfo prints 16 significant digits, so compare to that.
        for (gdal, ours) in [t[0], t[1], t[3], t[5]]
            .into_iter()
            .zip([tie[3], scale[0], tie[4], -scale[1]])
        {
            assert!(
                (gdal - ours).abs() <= ours.abs() * 1e-15,
                "{}: GDAL {gdal}, ours {ours}",
                f.name
            );
        }
        // Version 1, and the geographic CRS key (2048) is EPSG:4326, which is
        // what GDAL's STAC block reports too.
        let keys = geo.key_directory().unwrap();
        assert_eq!(keys[0], 1, "{}", f.name);
        assert_eq!(keys.len(), 4 + 4 * usize::from(keys[3]), "{}", f.name);
        let (entries, _) = keys[4..].as_chunks::<4>();
        let crs = entries.iter().find(|k| k[0] == 2048).map(|k| k[3]);
        assert_eq!(crs, Some(4326), "{}", f.name);
        assert_eq!(info["stac"]["proj:epsg"], 4326, "{}", f.name);
    }
}

#[test]
fn imagery_reports_photometric_samples_and_tables() {
    let tiff = read(fixture("rgb_jpeg_ycbcr"));
    let ifd = &tiff.ifds()[0];
    assert_eq!(ifd.photometric(), Some(6));
    assert_eq!(ifd.compression(), 7);
    assert_eq!(ifd.samples_per_pixel(), 3);
    assert_eq!(ifd.sample_type(), Some(SampleType::U8));
    match ifd.jpeg_tables() {
        Some(ValueLocation::At(range)) => assert!(range.len > 4),
        other => panic!("expected JPEG tables in the file, got {other:?}"),
    }
    assert!(!ifd.has_color_map());

    let tiff = read(fixture("palette_u8"));
    let ifd = &tiff.ifds()[0];
    assert_eq!(ifd.photometric(), Some(3));
    assert!(ifd.has_color_map());
    // Three 16-bit channels of 2^8 entries.
    assert_eq!(
        ifd.entry(fieldglass_geotiff::tag::COLOR_MAP)
            .unwrap()
            .count(),
        768
    );
    assert!(ifd.jpeg_tables().is_none());

    let tiff = read(fixture("rgba_u8_deflate"));
    let ifd = &tiff.ifds()[0];
    assert_eq!(ifd.photometric(), Some(2));
    assert_eq!(ifd.samples_per_pixel(), 4);
    assert_eq!(ifd.extra_samples(), [2]);

    let tiff = read(fixture("chunky_strips_i32_2band"));
    assert_eq!(tiff.ifds()[0].extra_samples(), [0]);
    assert_eq!(tiff.ifds()[0].photometric(), Some(1));
}

#[test]
fn the_mask_and_its_overviews_are_one_bit_transparency_masks() {
    let tiff = read(fixture("tiles_le_f32_mask_overviews"));
    let image = &tiff.images()[0];
    let masks = std::iter::once(image.mask().unwrap())
        .chain(image.overviews().iter().map(|o| o.mask().unwrap()));
    for m in masks {
        let ifd = &tiff.ifds()[m];
        assert!(ifd.is_mask());
        assert_eq!(ifd.photometric(), Some(4));
        assert_eq!(ifd.bits_per_sample(), [1]);
        assert_eq!(ifd.sample_type(), None, "a one-bit mask has no SampleType");
    }
    // In file order: image, mask, two overviews, their two masks.
    assert_eq!(image.ifd(), 0);
    assert_eq!(image.mask(), Some(1));
    let overviews: Vec<_> = image
        .overviews()
        .iter()
        .map(|o| (o.ifd(), o.mask()))
        .collect();
    assert_eq!(overviews, [(2, Some(4)), (3, Some(5))]);
}

#[test]
fn gdal_metadata_and_nodata_are_read_as_text() {
    let tiff = read(fixture("cog_f32_deflate_overviews"));
    let ifd = &tiff.ifds()[0];
    assert_eq!(ifd.gdal_nodata(), Some("-9999"));
    let metadata = ifd.gdal_metadata().unwrap();
    assert!(metadata.starts_with("<GDALMetadata>"), "{metadata}");
    assert_eq!(ifd.geo().ascii_params(), Some("WGS 84|"));
}

/// The list above is every fixture committed, so a new one can't be added
/// without being compared. Reads the directory, so not on wasm.
#[cfg(not(target_family = "wasm"))]
#[test]
fn every_committed_fixture_is_compared() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let mut on_disk: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().into_string().unwrap();
            name.strip_suffix(".tif").map(str::to_owned)
        })
        .collect();
    on_disk.sort();
    let mut listed: Vec<&str> = FIXTURES.iter().map(|f| f.name).collect();
    listed.sort_unstable();
    assert_eq!(on_disk, listed);
}

/// Headers before data, against GDAL's COG validator
/// (`cog_layout.ref.json`). It finds nothing wrong with the layout of every
/// fixture but one, and those have their headers first. The one is
/// `tiles_le_f32_mask_overviews`, whose overviews `gdaladdo` appended after
/// the full-resolution data: the validator reports that data out of order,
/// and its overview IFDs come after it, so its headers are not first. A
/// file laid out data first is not either (#1980).
#[test]
fn headers_come_before_data_where_gdals_validator_finds_the_layout_sound() {
    let layout: Value = serde_json::from_str(include_str!("fixtures/cog_layout.ref.json")).unwrap();
    let checked = layout["fixtures"].as_object().unwrap();
    let mut out_of_order = Vec::new();
    for f in FIXTURES {
        let report = &checked[f.name];
        let sound = report["errors"].as_array().unwrap().is_empty();
        let tiff = Tiff::read(f.tif).unwrap();
        assert_eq!(tiff.headers_before_data(), sound, "{}: {report}", f.name);
        if !sound {
            out_of_order.push(f.name);
        }
    }
    assert_eq!(checked.len(), FIXTURES.len());
    assert_eq!(out_of_order, ["tiles_le_f32_mask_overviews"]);

    // The test builder lays the data area before every IFD.
    let s = common::CLASSIC_LE;
    let data_first = common::build(s, &[common::strip_image(s, 4, 1, 4)]);
    assert!(!Tiff::read(&data_first.bytes).unwrap().headers_before_data());
}

/// A classic little-endian 2 x 2 image in two strips, its IFD at byte 8 and
/// everything else laid out in `order`: `"counts"` (the strip byte-count
/// array), `"offsets"` (the strip offset array) and `"data"` (both strips).
/// Each array is two LONGs, so it is stored out of line.
fn laid_out(order: &[&str]) -> Vec<u8> {
    let entries: u64 = 6;
    let ifd_end = 8 + 2 + entries * 12 + 4;
    let mut at = ifd_end;
    let mut place = std::collections::HashMap::new();
    for part in order {
        place.insert(*part, at);
        at += 8;
    }
    let (counts, offsets, data) = (place["counts"], place["offsets"], place["data"]);
    let long = |v: u64| u32::try_from(v).unwrap().to_le_bytes();
    let mut bytes = b"II\x2a\x00".to_vec();
    bytes.extend_from_slice(&long(8));
    bytes.extend_from_slice(&u16::try_from(entries).unwrap().to_le_bytes());
    let mut entry = |tag: u16, kind: u16, count: u32, value: u64| {
        bytes.extend_from_slice(&tag.to_le_bytes());
        bytes.extend_from_slice(&kind.to_le_bytes());
        bytes.extend_from_slice(&count.to_le_bytes());
        bytes.extend_from_slice(&long(value));
    };
    entry(256, 4, 1, 2);
    entry(257, 4, 1, 2);
    entry(258, 3, 1, 8);
    entry(273, 4, 2, offsets);
    entry(278, 4, 1, 1);
    entry(279, 4, 2, counts);
    bytes.extend_from_slice(&[0; 4]);
    bytes.resize(usize::try_from(at).unwrap(), 0);
    let mut put = |where_: u64, values: [u64; 2]| {
        for (i, v) in values.into_iter().enumerate() {
            let start = usize::try_from(where_).unwrap() + 4 * i;
            bytes[start..start + 4].copy_from_slice(&long(v));
        }
    };
    put(offsets, [data, data + 2]);
    put(counts, [2, 2]);
    bytes
}

/// Every header byte counts, the out-of-line values among them: a block
/// address array or byte-count array stored after the first block makes a
/// file whose IFD comes first still not headers-first (#1980).
#[test]
fn an_out_of_line_value_after_the_data_is_a_header_after_it() {
    let read = |order: &[&str]| Tiff::read(&laid_out(order)).unwrap();
    let first = read(&["counts", "offsets", "data"]);
    assert_eq!(
        first.ifds()[0]
            .read_region(
                &laid_out(&["counts", "offsets", "data"])[..],
                &[0..1, 0..2, 0..2]
            )
            .unwrap()
            .len(),
        4
    );
    assert!(first.headers_before_data());
    for order in [["counts", "data", "offsets"], ["offsets", "data", "counts"]] {
        assert!(!read(&order).headers_before_data(), "{order:?}");
    }
}
