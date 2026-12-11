//! Reads go through `ByteSource` as ADR-0005 asks: every range is announced
//! in a prefetch batch before it is read, the batches stay few, and reading
//! the structure never touches a block.

use fieldglass_core::testing::Recording;
use fieldglass_geotiff::{Block, ByteRange, Tiff};

const COG: &[u8] = include_bytes!("fixtures/cog_f32_deflate_overviews.tif");
const MASKED: &[u8] = include_bytes!("fixtures/tiles_le_f32_mask_overviews.tif");
const BIG: &[u8] = include_bytes!("fixtures/bigtiff_be_strips_i16_lzw_pred2.tif");

fn covers(batch: &[ByteRange], read: ByteRange) -> bool {
    batch
        .iter()
        .any(|b| b.start <= read.start && read.end() <= b.end())
}

#[test]
fn every_read_was_prefetched_first() {
    for bytes in [COG, MASKED, BIG] {
        let source = Recording::new(bytes);
        let tiff = Tiff::read(&source).unwrap();
        let reads = source.reads();
        let batches = source.prefetches();
        let before = source.reads_before_each_batch();
        assert!(!reads.is_empty());
        for (i, &read) in reads.iter().enumerate() {
            // The batches that had arrived by the time of this read.
            let earlier = before.iter().take_while(|&&n| n <= i).count();
            assert!(
                batches[..earlier].iter().any(|b| covers(b, read)),
                "read {i} {read:?} was never prefetched"
            );
        }
        // The header, then per IFD its count, its entries and one batch of
        // values. Never one request per tag.
        let ifds = tiff.ifds().len();
        assert!(
            batches.len() <= 1 + 3 * ifds,
            "{} batches for {ifds} IFDs",
            batches.len()
        );
    }
}

#[test]
fn no_block_is_read_while_reading_the_structure() {
    let source = Recording::new(COG);
    let tiff = Tiff::read(&source).unwrap();
    let blocks: Vec<ByteRange> = tiff
        .ifds()
        .iter()
        .flat_map(|ifd| ifd.blocks().iter())
        .filter_map(|b| match b {
            Block::At(r) => Some(r),
            _ => None,
        })
        .collect();
    assert!(!blocks.is_empty());
    for read in source.reads() {
        for block in &blocks {
            let overlap = read.start < block.end().unwrap() && block.start < read.end().unwrap();
            assert!(!overlap, "read {read:?} touches block {block:?}");
        }
    }
}
