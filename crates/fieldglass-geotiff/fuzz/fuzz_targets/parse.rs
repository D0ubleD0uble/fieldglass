//! libFuzzer target for the TIFF structure reader.
//!
//! `Tiff::read` walks attacker-controlled offsets: the header's first-IFD
//! offset, each IFD's entry count and next-IFD offset, every entry's value
//! offset and count, and the strip and tile offset and byte-count arrays. Each
//! is bounded against the file before it is used. This drives the whole read
//! on arbitrary bytes, then walks everything the result exposes, so an index
//! the parser let through that the accessors trip over is found too.

#![no_main]

use libfuzzer_sys::fuzz_target;

use fieldglass_geotiff::{Block, Tiff};

fuzz_target!(|data: &[u8]| {
    let Ok(tiff) = Tiff::read(data) else {
        return;
    };
    let size = data.len() as u64;
    for ifd in tiff.ifds() {
        let _ = (ifd.sample_type(), ifd.has_color_map(), ifd.jpeg_tables());
        let blocks = ifd.blocks();
        assert_eq!(blocks.iter().len(), blocks.len());
        for block in blocks.iter() {
            if let Block::At(range) = block {
                // The parser promises every stored block lies in the file.
                assert!(range.end().is_some_and(|end| end <= size));
            }
        }
        for plane in 0..blocks.planes() {
            assert!(blocks.at(plane, blocks.down(), 0).is_none());
            assert!(blocks.at(plane, 0, 0).is_some());
        }
    }
    for image in tiff.images() {
        let _ = &tiff.ifds()[image.ifd()];
        let _ = image.mask().map(|m| &tiff.ifds()[m]);
        for overview in image.overviews() {
            let _ = &tiff.ifds()[overview.ifd()];
            let _ = overview.mask().map(|m| &tiff.ifds()[m]);
        }
    }
    for &i in tiff.unattached_ifds() {
        let _ = &tiff.ifds()[i];
    }
    for problem in tiff.problems() {
        let _ = (&tiff.ifds()[problem.ifd()], problem.to_string());
    }
});
