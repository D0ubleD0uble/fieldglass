//! Files that say something untrue about themselves are refused by name, and
//! never panic, loop or allocate what they claim.
//!
//! Each test builds a valid file with `common::build`, breaks exactly one
//! field, and checks the refusal names what is wrong. The valid file is read
//! first where it helps, so a test can't pass because the file was already
//! broken somewhere else.

mod common;

use common::*;
use fieldglass_core::testing::CutOff;
use fieldglass_geotiff::{Block, ByteRange, FieldglassError, Tiff, ValueLocation};

fn refusal(bytes: &[u8]) -> String {
    match Tiff::read(bytes) {
        Ok(tiff) => panic!("read a malformed file: {tiff:?}"),
        Err(FieldglassError::Parse(message)) => message,
        Err(other) => panic!("expected a parse refusal, got {other:?}"),
    }
}

fn assert_refused(bytes: &[u8], fragment: &str) {
    let message = refusal(bytes);
    assert!(
        message.contains(fragment),
        "refusal {message:?} does not mention {fragment:?}"
    );
}

fn valid(spec: Spec) -> Built {
    let built = build(spec, &[strip_image(spec, 4, 2, 8)]);
    Tiff::read(&built.bytes).expect("the unbroken file reads");
    built
}

#[test]
fn every_variant_of_the_unbroken_file_reads() {
    for spec in [CLASSIC_LE, CLASSIC_BE, BIG_LE, BIG_BE] {
        let built = valid(spec);
        let tiff = Tiff::read(&built.bytes).unwrap();
        let ifd = &tiff.ifds()[0];
        assert_eq!((ifd.width(), ifd.height()), (4, 2));
        assert_eq!(
            ifd.blocks().get(0),
            Some(Block::At(ByteRange::new(data(spec.big), 8)))
        );
    }
}

#[test]
fn a_file_that_is_not_a_tiff_is_invalid_magic() {
    for bytes in [
        &b"GIF89a\0\0\0\0"[..],
        b"II",
        b"",
        b"II\x2c\0\x08\0\0\0",
        b"MI*\0\x08\0\0\0",
    ] {
        match Tiff::read(bytes) {
            Err(FieldglassError::InvalidMagic { .. }) => {}
            other => panic!("{bytes:?}: expected InvalidMagic, got {other:?}"),
        }
    }
}

#[test]
fn a_bigtiff_header_must_declare_eight_byte_offsets() {
    let mut built = valid(BIG_LE);
    built.put(4, 4, 2);
    assert_refused(&built.bytes, "offset size of 8");
    let mut built = valid(BIG_LE);
    built.put(6, 1, 2);
    assert_refused(&built.bytes, "offset size of 8");
}

#[test]
fn a_truncated_bigtiff_header_is_refused() {
    assert_refused(b"II+\0\x08\0\0\0\x10\0", "16 bytes");
}

#[test]
fn a_first_ifd_offset_of_zero_is_refused() {
    let mut built = valid(CLASSIC_LE);
    built.put(4, 0, 4);
    assert_refused(&built.bytes, "holds no image");
}

#[test]
fn an_ifd_past_the_end_is_refused() {
    let mut built = valid(CLASSIC_LE);
    let len = built.bytes.len() as u64;
    built.put(4, len, 4);
    assert_refused(&built.bytes, "starts past the end");
}

#[test]
fn entries_past_the_end_are_refused() {
    for spec in [CLASSIC_LE, BIG_BE] {
        let mut built = valid(spec);
        built.set_entry_count(0, 1000);
        assert_refused(&built.bytes, "run past the end");
    }
}

#[test]
fn a_bigtiff_entry_count_over_the_cap_is_refused() {
    let mut built = valid(BIG_LE);
    built.set_entry_count(0, 65_536);
    assert_refused(&built.bytes, "more than the 65535");
    // A count a 64-bit multiply would wrap: refused before any arithmetic.
    built.set_entry_count(0, u64::MAX / 4);
    assert_refused(&built.bytes, "more than the 65535");
}

#[test]
fn an_ifd_that_points_at_itself_is_refused() {
    let mut built = valid(CLASSIC_LE);
    let own = built.ifds[0];
    built.set_next(0, own);
    assert_refused(&built.bytes, "loop");
}

#[test]
fn a_two_ifd_loop_is_refused() {
    let spec = BIG_BE;
    let mut built = build(
        spec,
        &[strip_image(spec, 4, 2, 8), strip_image(spec, 4, 2, 8)],
    );
    assert_eq!(Tiff::read(&built.bytes).unwrap().ifds().len(), 2);
    let first = built.ifds[0];
    built.set_next(1, first);
    assert_refused(&built.bytes, "loop");
}

#[test]
fn a_chain_longer_than_the_cap_is_refused() {
    let spec = CLASSIC_LE;
    let one = strip_image(spec, 1, 1, 1);
    let at_cap = build(spec, &vec![one.clone(); 65_536]);
    assert_eq!(Tiff::read(&at_cap.bytes).unwrap().ifds().len(), 65_536);
    let over = build(spec, &vec![one; 65_537]);
    assert_refused(&over.bytes, "more than 65536 IFDs");
}

#[test]
fn a_tag_value_past_the_end_is_refused() {
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.push(text(42113, "-9999"));
    let mut built = build(spec, &[entries]);
    assert_eq!(
        Tiff::read(&built.bytes).unwrap().ifds()[0].gdal_nodata(),
        Some("-9999")
    );
    let len = built.bytes.len() as u64;
    built.set_value_field(0, 4, len - 2);
    assert_refused(&built.bytes, "run past the end");
}

#[test]
fn a_value_count_that_overflows_is_refused() {
    let spec = BIG_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.push(e(33550, DOUBLE, &[1f64.to_bits(), 1f64.to_bits(), 0]));
    let mut built = build(spec, &[entries]);
    built.set_count(0, 4, u64::MAX / 4);
    assert_refused(&built.bytes, "more bytes than a file can hold");
}

#[test]
fn a_missing_size_is_refused() {
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.remove(0);
    assert_refused(&build(spec, &[entries]).bytes, "no ImageWidth");
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.remove(1);
    assert_refused(&build(spec, &[entries]).bytes, "no ImageLength");
}

#[test]
fn a_zero_size_is_refused() {
    let spec = CLASSIC_BE;
    assert_refused(
        &build(spec, &[strip_image(spec, 4, 0, 8)]).bytes,
        "4 x 0 pixels",
    );
    assert_refused(
        &build(spec, &[strip_image(spec, 0, 2, 8)]).bytes,
        "0 x 2 pixels",
    );
}

#[test]
fn zero_samples_per_pixel_is_refused() {
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.push(e(277, SHORT, &[0]));
    assert_refused(&build(spec, &[entries]).bytes, "SamplesPerPixel is 0");
}

#[test]
fn an_undefined_planar_configuration_is_refused() {
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.push(e(284, SHORT, &[3]));
    assert_refused(&build(spec, &[entries]).bytes, "PlanarConfiguration is 3");
}

#[test]
fn zero_rows_per_strip_is_refused() {
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.push(e(278, LONG, &[0]));
    assert_refused(&build(spec, &[entries]).bytes, "RowsPerStrip is 0");
}

fn tile_image(spec: Spec, tile_width: u64, tile_length: u64) -> Vec<E> {
    vec![
        e(256, LONG, &[4]),
        e(257, LONG, &[2]),
        e(322, LONG, &[tile_width]),
        e(323, LONG, &[tile_length]),
        e(324, LONG, &[data(spec.big)]),
        e(325, LONG, &[8]),
    ]
}

#[test]
fn zero_size_tiles_are_refused() {
    let spec = BIG_LE;
    Tiff::read(&build(spec, &[tile_image(spec, 16, 16)]).bytes).unwrap();
    assert_refused(
        &build(spec, &[tile_image(spec, 0, 16)]).bytes,
        "tiles are 0 x 16",
    );
}

#[test]
fn half_a_tile_size_is_refused() {
    let spec = CLASSIC_LE;
    let mut entries = tile_image(spec, 16, 16);
    entries.remove(3);
    assert_refused(
        &build(spec, &[entries]).bytes,
        "TileWidth without TileLength",
    );
    let mut entries = tile_image(spec, 16, 16);
    entries.remove(2);
    assert_refused(
        &build(spec, &[entries]).bytes,
        "TileLength without TileWidth",
    );
}

#[test]
fn fewer_block_addresses_than_blocks_are_refused() {
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 4, 8);
    entries.push(e(278, LONG, &[1]));
    assert_refused(
        &build(spec, &[entries.clone()]).bytes,
        "1 strip offsets for the 4 strips",
    );
    // Enough offsets, too few byte counts.
    entries[2] = e(273, LONG, &[8, 9, 10, 11]);
    assert_refused(
        &build(spec, &[entries]).bytes,
        "1 strip byte counts for the 4 strips",
    );
}

#[test]
fn planar_configuration_two_needs_a_grid_per_sample() {
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.push(e(277, SHORT, &[3]));
    entries.push(e(284, SHORT, &[2]));
    assert_refused(
        &build(spec, &[entries.clone()]).bytes,
        "1 strip offsets for the 3 strips",
    );
    entries[2] = e(273, LONG, &[8, 16, 24]);
    entries[3] = e(279, LONG, &[8, 8, 8]);
    let tiff = Tiff::read(&build(spec, &[entries]).bytes).unwrap();
    let blocks = tiff.ifds()[0].blocks();
    assert_eq!((blocks.planes(), blocks.down(), blocks.len()), (3, 1, 3));
    assert_eq!(blocks.at(2, 0, 0), Some(Block::At(ByteRange::new(24, 8))));
    assert_eq!(blocks.at(3, 0, 0), None);
}

#[test]
fn missing_block_arrays_are_refused() {
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.remove(3);
    assert_refused(&build(spec, &[entries]).bytes, "no strip byte counts");
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.remove(2);
    assert_refused(&build(spec, &[entries]).bytes, "no strip offsets");
    let mut entries = tile_image(spec, 16, 16);
    entries.remove(4);
    assert_refused(&build(spec, &[entries]).bytes, "no tile offsets");
}

#[test]
fn a_block_past_the_end_is_refused() {
    let spec = CLASSIC_LE;
    let len = build(spec, &[strip_image(spec, 4, 2, 8)]).bytes.len() as u64;
    assert_refused(
        &build(spec, &[strip_image(spec, 4, 2, len)]).bytes,
        "strip 0 is",
    );
}

#[test]
fn a_block_whose_end_overflows_is_refused() {
    let spec = BIG_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries[2] = e(273, LONG8, &[u64::MAX - 4]);
    entries[3] = e(279, LONG8, &[16]);
    assert_refused(&build(spec, &[entries]).bytes, "strip 0 is 16 bytes");
}

#[test]
fn a_block_grid_that_overflows_is_refused() {
    let spec = BIG_LE;
    let mut entries = tile_image(spec, 1, 1);
    entries[0] = e(256, LONG8, &[u64::MAX]);
    entries[1] = e(257, LONG8, &[u64::MAX]);
    assert_refused(&build(spec, &[entries]).bytes, "overflow a 64-bit count");
}

#[test]
fn a_size_of_the_wrong_type_is_refused() {
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries[0] = e(256, DOUBLE, &[4f64.to_bits()]);
    assert_refused(
        &build(spec, &[entries]).bytes,
        "unsigned integer is required",
    );
    let mut entries = strip_image(spec, 4, 2, 8);
    entries[0] = e(256, LONG, &[4, 4]);
    assert_refused(
        &build(spec, &[entries]).bytes,
        "holds 2 values where one is required",
    );
}

#[test]
fn a_transfer_that_runs_short_is_a_short_read_not_a_parse_error() {
    let built = valid(CLASSIC_LE);
    let cut = built.ifds[0] + 4;
    match Tiff::read(&CutOff::new(built.bytes.clone(), cut)) {
        Err(FieldglassError::ShortRead { .. }) => {}
        other => panic!("expected ShortRead, got {other:?}"),
    }
}

#[test]
fn an_unwritten_block_is_sparse() {
    // GDAL's SPARSE_OK: offset and count both 0. A zero count at a real
    // offset holds nothing either.
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 3, 8);
    entries.push(e(278, LONG, &[1]));
    entries[2] = e(273, LONG, &[0, 8, 12]);
    entries[3] = e(279, LONG, &[0, 4, 0]);
    let tiff = Tiff::read(&build(spec, &[entries]).bytes).unwrap();
    let blocks: Vec<Block> = tiff.ifds()[0].blocks().iter().collect();
    assert_eq!(
        blocks,
        [
            Block::Sparse,
            Block::At(ByteRange::new(8, 4)),
            Block::Sparse
        ]
    );
}

#[test]
fn extra_block_addresses_are_kept_and_ignored() {
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries[2] = e(273, LONG, &[8, 16]);
    entries[3] = e(279, LONG, &[8, 8]);
    let tiff = Tiff::read(&build(spec, &[entries]).bytes).unwrap();
    let blocks = tiff.ifds()[0].blocks();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks.offsets(), [8, 16]);
    assert_eq!(blocks.get(1), None);
}

#[test]
fn a_duplicate_tag_is_kept_and_the_first_wins() {
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.push(e(256, LONG, &[99]));
    let tiff = Tiff::read(&build(spec, &[entries]).bytes).unwrap();
    let ifd = &tiff.ifds()[0];
    assert_eq!(ifd.width(), 4);
    assert_eq!(ifd.entries().iter().filter(|e| e.tag == 256).count(), 2);
}

#[test]
fn an_unknown_field_type_is_kept_unsized_and_skipped() {
    let spec = BIG_BE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.push(e(65000, 99, &[1, 2, 3]));
    let tiff = Tiff::read(&build(spec, &[entries]).bytes).unwrap();
    let entry = tiff.ifds()[0].entry(65000).unwrap();
    assert_eq!(entry.location, ValueLocation::Unsized);
    assert_eq!(entry.count, 3);
}

#[test]
fn rows_per_strip_past_the_height_means_one_strip() {
    let spec = CLASSIC_LE;
    let mut entries = strip_image(spec, 4, 2, 8);
    entries.push(e(278, LONG, &[u64::from(u32::MAX)]));
    let tiff = Tiff::read(&build(spec, &[entries]).bytes).unwrap();
    let blocks = tiff.ifds()[0].blocks();
    assert_eq!(
        blocks.layout(),
        fieldglass_geotiff::BlockLayout::Strips { rows_per_strip: 2 }
    );
    assert_eq!(blocks.len(), 1);
}

/// IFD 0 has 4000 one-row strips. Every IFD after it starts as a one-strip
/// image and is then pointed at IFD 0's offset and byte-count arrays, which is
/// how a small file asks to be decoded into many copies of one large array.
fn sharing_arrays(ifds: usize) -> Vec<u8> {
    const ROWS: u64 = 4000;
    let spec = CLASSIC_LE;
    let at = data(spec.big);
    let big = vec![
        e(256, LONG, &[1]),
        e(257, LONG, &[ROWS]),
        e(273, LONG, &vec![at; ROWS as usize]),
        e(278, LONG, &[1]),
        e(279, LONG, &vec![1; ROWS as usize]),
    ];
    let small = vec![
        e(256, LONG, &[1]),
        e(257, LONG, &[1]),
        e(273, LONG, &[at]),
        e(278, LONG, &[1]),
        e(279, LONG, &[1]),
    ];
    let mut layout = vec![big];
    layout.extend(std::iter::repeat_n(small, ifds - 1));
    let mut built = build(spec, &layout);
    let first = Tiff::read(&built.bytes).unwrap();
    let array = |tag| match first.ifds()[0].entry(tag).unwrap().location {
        ValueLocation::At(range) => range.start,
        ref other => panic!("{other:?}"),
    };
    let (offsets, counts) = (array(273), array(279));
    for ifd in 1..ifds {
        built.set_value_field(ifd, 1, ROWS);
        built.set_count(ifd, 2, ROWS);
        built.set_value_field(ifd, 2, offsets);
        built.set_count(ifd, 4, ROWS);
        built.set_value_field(ifd, 4, counts);
    }
    built.bytes
}

#[test]
fn ifds_that_share_their_arrays_are_held_to_twice_the_file() {
    // Two sharing is within the budget, and reads as written: the arrays are
    // where the file says.
    let two = sharing_arrays(2);
    let tiff = Tiff::read(&two).unwrap();
    assert_eq!(tiff.ifds()[1].blocks().len(), 4000);
    // Ten would read the 32,000-byte pair ten times from a file of about
    // 33,000 bytes.
    let ten = sharing_arrays(10);
    assert!(ten.len() < 40_000);
    assert_refused(&ten, "overlap or share their values");
}
