//! How IFDs group into images, overviews and masks, on layouts the GDAL
//! fixtures don't cover: several pages, a mask before its overview, and IFDs
//! that fit no image.

mod common;

use common::*;
use fieldglass_geotiff::Tiff;

/// A one-strip image of `width` x `height` with this `NewSubfileType` and
/// `samples` samples per pixel.
fn ifd(spec: Spec, width: u64, height: u64, subfile: u64, samples: u64) -> Vec<E> {
    let mut entries = strip_image(spec, width, height, 4);
    entries.push(e(254, LONG, &[subfile]));
    entries.push(e(277, SHORT, &[samples]));
    entries
}

type Group = (usize, Option<usize>, Vec<(usize, Option<usize>)>);

fn groups(tiff: &Tiff) -> Vec<Group> {
    tiff.images()
        .iter()
        .map(|i| {
            (
                i.ifd(),
                i.mask(),
                i.overviews().iter().map(|o| (o.ifd(), o.mask())).collect(),
            )
        })
        .collect()
}

#[test]
fn each_page_keeps_its_own_overviews() {
    let s = CLASSIC_LE;
    let built = build(
        s,
        &[
            ifd(s, 8, 8, 0, 1),
            ifd(s, 4, 4, 1, 1),
            ifd(s, 6, 6, 2, 1), // a second page
            ifd(s, 3, 3, 1, 1),
        ],
    );
    let tiff = Tiff::read(&built.bytes).unwrap();
    assert_eq!(
        groups(&tiff),
        [(0, None, vec![(1, None)]), (2, None, vec![(3, None)])]
    );
    assert!(tiff.unattached_ifds().is_empty());
}

#[test]
fn a_cog_style_mask_after_its_image_and_before_the_overviews() {
    // GDAL's COG order: image, mask, overview, overview mask.
    let s = BIG_BE;
    let built = build(
        s,
        &[
            ifd(s, 8, 8, 0, 1),
            ifd(s, 8, 8, 4, 1),
            ifd(s, 4, 4, 1, 1),
            ifd(s, 4, 4, 5, 1),
        ],
    );
    let tiff = Tiff::read(&built.bytes).unwrap();
    assert_eq!(groups(&tiff), [(0, Some(1), vec![(2, Some(3))])]);
}

#[test]
fn an_overview_mask_before_its_overview_fits_none_as_in_gdal() {
    // GDAL matches an overview mask only to overviews it has already seen.
    let s = CLASSIC_LE;
    let built = build(
        s,
        &[ifd(s, 8, 8, 0, 1), ifd(s, 4, 4, 5, 1), ifd(s, 4, 4, 1, 1)],
    );
    let tiff = Tiff::read(&built.bytes).unwrap();
    assert_eq!(groups(&tiff), [(0, None, vec![(2, None)])]);
    assert_eq!(tiff.unattached_ifds(), [1]);
}

#[test]
fn the_first_ifd_is_an_image_whatever_its_subfile_type() {
    let s = CLASSIC_LE;
    let built = build(s, &[ifd(s, 8, 8, 1, 1), ifd(s, 4, 4, 1, 1)]);
    let tiff = Tiff::read(&built.bytes).unwrap();
    assert_eq!(groups(&tiff), [(0, None, vec![(1, None)])]);
}

#[test]
fn only_a_plain_ifd_or_a_page_starts_an_image() {
    // GDAL lists an IFD as a subdataset only when its NewSubfileType is 0 or
    // FILETYPE_PAGE, and ignores one with other bits that is neither an
    // overview nor a mask.
    let s = CLASSIC_LE;
    let built = build(
        s,
        &[
            ifd(s, 8, 8, 0, 1),
            ifd(s, 8, 8, 8, 1),  // an unknown bit
            ifd(s, 8, 8, 2, 1),  // a page
            ifd(s, 4, 4, 1, 1),  // its overview
            ifd(s, 8, 8, 10, 1), // a page with an unknown bit
        ],
    );
    let tiff = Tiff::read(&built.bytes).unwrap();
    assert_eq!(
        groups(&tiff),
        [(0, None, vec![]), (2, None, vec![(3, None)])]
    );
    assert_eq!(tiff.unattached_ifds(), [1, 4]);
}

#[test]
fn an_overview_is_matched_by_samples_not_size() {
    // GDAL checks the band count of an overview, not its size.
    let s = CLASSIC_LE;
    let built = build(
        s,
        &[
            ifd(s, 8, 8, 0, 1),
            ifd(s, 4, 4, 1, 3),   // different samples per pixel
            ifd(s, 16, 16, 1, 1), // larger than the image, still an overview
        ],
    );
    let tiff = Tiff::read(&built.bytes).unwrap();
    assert_eq!(groups(&tiff), [(0, None, vec![(2, None)])]);
    assert_eq!(tiff.unattached_ifds(), [1]);
}

#[test]
fn an_image_takes_at_most_thirty_overviews() {
    let s = CLASSIC_LE;
    let mut layout = vec![ifd(s, 8, 8, 0, 1)];
    layout.extend(std::iter::repeat_n(ifd(s, 4, 4, 1, 1), 31));
    let tiff = Tiff::read(&build(s, &layout).bytes).unwrap();
    assert_eq!(tiff.images()[0].overviews().len(), 30);
    assert_eq!(tiff.unattached_ifds(), [31]);
}

#[test]
fn ifds_that_fit_no_image_are_listed_not_dropped() {
    let s = CLASSIC_LE;
    let built = build(
        s,
        &[
            ifd(s, 8, 8, 0, 1),
            ifd(s, 5, 5, 4, 1), // a mask of no image's size
            ifd(s, 2, 2, 5, 1), // a mask of no overview's size
            ifd(s, 8, 8, 4, 1), // the image's real mask
            ifd(s, 8, 8, 4, 1), // and a second one
        ],
    );
    let tiff = Tiff::read(&built.bytes).unwrap();
    assert_eq!(groups(&tiff), [(0, Some(3), vec![])]);
    assert_eq!(tiff.unattached_ifds(), [1, 2, 4]);
}

/// A full-resolution mask of a `samples`-sample 8 x 8 image, with these
/// bits and sample format.
fn mask_of(samples: u64, mask_samples: u64, bits: u64, format: u64) -> Vec<u8> {
    let s = CLASSIC_LE;
    let mut mask = ifd(s, 8, 8, 4, mask_samples);
    mask.push(e(258, SHORT, &[bits]));
    mask.push(e(339, SHORT, &[format]));
    build(s, &[ifd(s, 8, 8, 0, samples), mask]).bytes
}

#[test]
fn a_mask_is_what_gdal_reads_as_eight_bit_unsigned() {
    for (samples, mask_samples, bits, format, fits) in [
        (1, 1, 1, 1, true),   // GDAL's own 1-bit mask
        (1, 1, 8, 1, true),   // and an 8-bit one
        (1, 1, 4, 2, true),   // GDAL reads signed under 8 bits as Byte
        (3, 3, 8, 1, true),   // one mask sample per image sample
        (3, 2, 8, 1, false),  // neither one nor as many as the image
        (1, 1, 8, 2, false),  // signed 8-bit is Int8 to GDAL
        (1, 1, 16, 1, false), // wider than a byte
        (1, 1, 4, 3, false),  // floating point under 8 bits has no type
    ] {
        let tiff = Tiff::read(&mask_of(samples, mask_samples, bits, format)).unwrap();
        let mask = tiff.images()[0].mask();
        assert_eq!(
            mask.is_some(),
            fits,
            "{samples} samples, mask of {mask_samples} x {bits} bits, format {format}"
        );
    }
}
