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
fn an_overview_mask_before_its_overview_still_matches() {
    let s = CLASSIC_LE;
    let built = build(
        s,
        &[ifd(s, 8, 8, 0, 1), ifd(s, 4, 4, 5, 1), ifd(s, 4, 4, 1, 1)],
    );
    let tiff = Tiff::read(&built.bytes).unwrap();
    assert_eq!(groups(&tiff), [(0, None, vec![(2, Some(1))])]);
}

#[test]
fn ifds_that_fit_no_image_are_listed_not_dropped() {
    let s = CLASSIC_LE;
    let built = build(
        s,
        &[
            ifd(s, 4, 4, 1, 1),   // an overview before any image
            ifd(s, 8, 8, 0, 1),   //
            ifd(s, 4, 4, 1, 3),   // different samples per pixel
            ifd(s, 16, 16, 1, 1), // larger than the image
            ifd(s, 5, 5, 4, 1),   // a mask of no image's size
            ifd(s, 2, 2, 5, 1),   // a mask of no overview's size
            ifd(s, 8, 8, 4, 1),   // the image's real mask
            ifd(s, 8, 8, 4, 1),   // and a second one
        ],
    );
    let tiff = Tiff::read(&built.bytes).unwrap();
    assert_eq!(groups(&tiff), [(1, Some(6), vec![])]);
    assert_eq!(tiff.unattached_ifds(), [0, 2, 3, 4, 5, 7]);
}
