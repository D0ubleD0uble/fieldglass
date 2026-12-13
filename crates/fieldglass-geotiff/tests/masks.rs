//! An image's own masks through the array source (#1980): an internal mask
//! IFD and an alpha sample each hide the cells GDAL's mask band hides.
//!
//! The oracle is GDAL 3.12.2's `GetMaskBand()`, every cell
//! (`*.mask.ref.json`), with every stored sample from rasterio
//! (`*.values.ref.json`), both built by `tools/build_geotiff_fixtures.py`
//! (provenance in `tests/fixtures/NOTICE.md`). Embedded with
//! `include_bytes!`, so the suite runs under `wasm32-wasip1`.

// Every fixture here is compressed, so without `codecs` nothing runs.
#![cfg(feature = "codecs")]

mod common;

use std::ops::Range;

use common::{CLASSIC_LE, LONG, SHORT, build, data, e};
use fieldglass_core::array::{ArrayError, ArraySource, MAX_PLANNED_CHUNKS};
use fieldglass_geotiff::{BAND_DATA, FieldglassError, GeoTiffArrays};
use serde_json::Value;

struct Fixture {
    tif: &'static [u8],
    values: &'static str,
    mask: &'static str,
}

macro_rules! fixture {
    ($name:literal) => {
        Fixture {
            tif: include_bytes!(concat!("fixtures/", $name, ".tif")),
            values: include_str!(concat!("fixtures/", $name, ".values.ref.json")),
            mask: include_str!(concat!("fixtures/", $name, ".mask.ref.json")),
        }
    };
}

const INTERNAL: Fixture = fixture!("mask_internal_f32");
const SPARSE: Fixture = fixture!("mask_sparse_f32");
const ALPHA: Fixture = fixture!("alpha_u8_gray");

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// Band `band` of the full image as GDAL reads it, as doubles.
fn stored(f: &Fixture, band: usize) -> Vec<f64> {
    let values = json(f.values);
    let level = &values["levels"][0];
    let float32 = level["type"] == "float32";
    level["bands"][band]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            if float32 {
                f64::from(f32::from_bits(u32::try_from(v.as_u64().unwrap()).unwrap()))
            } else {
                v.as_f64().unwrap()
            }
        })
        .collect()
}

/// GDAL's mask band for band `band`, and its flags.
fn gdal_mask(f: &Fixture, band: usize) -> (u64, Vec<u64>) {
    let oracle = json(f.mask);
    let entry = &oracle["bands"][band];
    let mask = entry["mask"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect();
    (entry["flags"].as_u64().unwrap(), mask)
}

fn open(f: &Fixture) -> GeoTiffArrays<Vec<u8>> {
    GeoTiffArrays::open(f.tif.to_vec()).expect("opens")
}

/// The size of the first image, `(height, width)`.
fn size(arrays: &GeoTiffArrays<Vec<u8>>) -> (u64, u64) {
    let ifd = arrays.ifd(BAND_DATA).unwrap();
    (ifd.height(), ifd.width())
}

/// `values` against GDAL over `rows` x `columns` of a `width`-wide band:
/// `None` exactly where GDAL's mask is 0, and the stored sample elsewhere.
fn check_against_gdal(
    values: &[Option<f64>],
    stored: &[f64],
    mask: &[u64],
    width: u64,
    rows: Range<u64>,
    columns: Range<u64>,
) -> usize {
    let mut masked = 0;
    let mut cells = values.iter();
    for r in rows {
        for c in columns.clone() {
            let at = usize::try_from(r * width + c).unwrap();
            let ours = cells.next().expect("a value per cell");
            if mask[at] == 0 {
                assert_eq!(*ours, None, "row {r}, column {c}: GDAL masks it");
                masked += 1;
            } else {
                assert_eq!(*ours, Some(stored[at]), "row {r}, column {c}");
            }
        }
    }
    assert!(cells.next().is_none(), "no value past the region");
    masked
}

/// An internal mask hides, in the physical read, the cells it holds 0 for,
/// and nothing else: the file has no no-data value, so only the mask can.
/// Its rows are 61 bits, so each ends inside a byte.
#[test]
fn an_internal_mask_hides_the_cells_gdals_mask_band_hides() {
    let arrays = open(&INTERNAL);
    let (height, width) = size(&arrays);
    assert_eq!((height, width), (45, 61));
    let (flags, mask) = gdal_mask(&INTERNAL, 0);
    assert_eq!(flags, 2, "GMF_PER_DATASET: a mask IFD");
    let stored = stored(&INTERNAL, 0);
    let region = [0..1, 0..height, 0..width];
    let physical = arrays.read_region_physical(BAND_DATA, &region).unwrap();
    let masked = check_against_gdal(&physical, &stored, &mask, width, 0..height, 0..width);
    assert_eq!(masked, 850);

    // The raw read applies no mask: the sea is there as stored.
    let raw = arrays.read_region(BAND_DATA, &region).unwrap();
    let raw: Vec<f64> = raw.into_iter().map(Option::unwrap).collect();
    assert_eq!(raw, stored);
}

/// A region that starts and ends inside a strip and inside a byte of a mask
/// row reads the same cells as the whole.
#[test]
fn a_region_of_an_internal_mask_reads_the_same_cells() {
    let arrays = open(&INTERNAL);
    let (_, width) = size(&arrays);
    let (_, mask) = gdal_mask(&INTERNAL, 0);
    let stored = stored(&INTERNAL, 0);
    let (rows, columns) = (7..33, 3..58);
    let region = [0..1, rows.clone(), columns.clone()];
    let physical = arrays.read_region_physical(BAND_DATA, &region).unwrap();
    let masked = check_against_gdal(&physical, &stored, &mask, width, rows, columns);
    assert!(masked > 0, "the region crosses the sea");
}

/// A mask tile the file never wrote reads as 0, masked, as GDAL reads it.
#[test]
fn an_unwritten_mask_tile_masks_its_cells() {
    let arrays = open(&SPARSE);
    let ifd = arrays.tiff().ifds();
    let image = &arrays.tiff().images()[0];
    let mask = &ifd[image.mask().expect("an internal mask")];
    assert!(
        mask.blocks()
            .iter()
            .any(|b| matches!(b, fieldglass_geotiff::Block::Sparse)),
        "a mask tile is unwritten"
    );
    let (height, width) = size(&arrays);
    let (_, gdal) = gdal_mask(&SPARSE, 0);
    let stored = stored(&SPARSE, 0);
    let region = [0..1, 0..height, 0..width];
    let physical = arrays.read_region_physical(BAND_DATA, &region).unwrap();
    check_against_gdal(&physical, &stored, &gdal, width, 0..height, 0..width);
    // The unwritten tile, the bottom-right one, alone.
    let (rows, columns) = (32..48, 48..64);
    let region = [0..1, rows.clone(), columns.clone()];
    let physical = arrays.read_region_physical(BAND_DATA, &region).unwrap();
    let masked = check_against_gdal(&physical, &stored, &gdal, width, rows, columns);
    assert_eq!(masked, 16 * 16);
}

/// An alpha sample is not a band: a gray image with alpha is one band.
#[test]
fn an_alpha_sample_is_not_on_the_band_axis() {
    let arrays = open(&ALPHA);
    let ifd = arrays.ifd(BAND_DATA).unwrap();
    assert_eq!(ifd.samples_per_pixel(), 2);
    assert_eq!(ifd.extra_samples(), [2], "unassociated alpha");
    let array = arrays.array(BAND_DATA).unwrap();
    let band = arrays
        .group()
        .dimensions
        .iter()
        .find(|d| d.name == array.dimensions[0])
        .unwrap();
    assert_eq!(band.length, 1);

    // The raw read of band 0 is the gray band; there is no band 1.
    let (height, width) = size(&arrays);
    let raw = arrays
        .read_region(BAND_DATA, &[0..1, 0..height, 0..width])
        .unwrap();
    let raw: Vec<f64> = raw.into_iter().map(Option::unwrap).collect();
    assert_eq!(raw, stored(&ALPHA, 0));
    let past = arrays
        .read_region(BAND_DATA, &[1..2, 0..height, 0..width])
        .unwrap_err();
    assert!(
        matches!(
            past,
            FieldglassError::Array(ArrayError::PointOutOfRange { axis: 0, .. })
        ),
        "{past:?}"
    );
}

/// Alpha 0 masks a cell, as GDAL's alpha mask (`GMF_ALPHA`) does, and a
/// partly transparent cell keeps its value.
#[test]
fn alpha_zero_masks_and_partial_alpha_keeps_the_value() {
    let arrays = open(&ALPHA);
    let (height, width) = size(&arrays);
    let (flags, mask) = gdal_mask(&ALPHA, 0);
    assert_eq!(flags, 6, "GMF_ALPHA | GMF_PER_DATASET");
    let stored = stored(&ALPHA, 0);
    let physical = arrays
        .read_region_physical(BAND_DATA, &[0..1, 0..height, 0..width])
        .unwrap();
    let masked = check_against_gdal(&physical, &stored, &mask, width, 0..height, 0..width);
    assert_eq!(masked, 1068);
    // GDAL's alpha mask is the alpha itself: some cells are partly
    // transparent, and each of those kept its value above.
    let partial = mask.iter().filter(|&&m| m > 0 && m < 255).count();
    assert_eq!(partial, 1758);
}

/// A mask of one-row strips under a region the image reads in one strip:
/// the mask read is held to the same block limit as any region read, so a
/// file cannot make one cheap read plan a million mask blocks.
#[test]
fn a_mask_of_more_blocks_than_a_region_may_touch_is_refused() {
    let rows = MAX_PLANNED_CHUNKS + 1;
    let spec = CLASSIC_LE;
    // The image: one column of bytes, one strip, after the IFDs.
    let image = vec![
        e(256, LONG, &[1]),
        e(257, LONG, &[rows]),
        e(258, SHORT, &[8]),
        e(262, SHORT, &[1]),
        e(273, LONG, &[0]),
        e(277, SHORT, &[1]),
        e(278, LONG, &[rows]),
        e(279, LONG, &[rows]),
    ];
    // Its mask: one bit a row, each row a strip, every strip the first byte
    // of the data area (0, so every cell is masked).
    let offsets = vec![data(spec.big); usize::try_from(rows).unwrap()];
    let counts = vec![1; offsets.len()];
    let mask = vec![
        e(254, LONG, &[4]),
        e(256, LONG, &[1]),
        e(257, LONG, &[rows]),
        e(258, SHORT, &[1]),
        e(262, SHORT, &[4]),
        e(273, LONG, &offsets),
        e(277, SHORT, &[1]),
        e(278, LONG, &[1]),
        e(279, LONG, &counts),
    ];
    let mut built = build(spec, &[image, mask]);
    let strip = built.bytes.len() as u64;
    built
        .bytes
        .resize(built.bytes.len() + usize::try_from(rows).unwrap(), 7);
    built.set_value_field(0, 4, strip);
    let arrays = GeoTiffArrays::open(built.bytes).expect("opens");
    assert_eq!(arrays.tiff().images()[0].mask(), Some(1));

    let whole = [0..1, 0..rows, 0..1];
    let err = arrays.read_region_physical(BAND_DATA, &whole).unwrap_err();
    assert!(
        matches!(
            err.kind(),
            FieldglassError::Array(ArrayError::RegionTooLarge { .. })
        ),
        "{err:?}"
    );
    // A region of fewer rows reads, every cell masked.
    let few = arrays
        .read_region_physical(BAND_DATA, &[0..1, 0..10, 0..1])
        .unwrap();
    assert_eq!(few, vec![None; 10]);
}
