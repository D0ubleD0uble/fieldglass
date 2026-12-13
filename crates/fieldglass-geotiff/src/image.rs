//! Which IFDs belong together: an image, its overviews, and their masks.

use crate::ifd::Ifd;

/// A full-resolution image, with the IFDs that serve it.
///
/// Indices are into [`Tiff::ifds`](crate::Tiff::ifds). IFDs are grouped in
/// one pass in file order, by the rules of GDAL 3.12's
/// `GTiffDataset::ScanDirectories`:
///
/// - The first IFD is an image, whatever its `NewSubfileType` says. After it,
///   an IFD whose `NewSubfileType` is 0 or 2 (a page) starts the next image
///   (GDAL lists those as subdatasets). One with other bits that is neither
///   reduced-resolution nor a mask fits nothing, and GDAL ignores it too.
/// - A reduced-resolution IFD is an overview of the image before it if it has
///   as many samples per pixel, up to this release's limit of 30 overviews,
///   GDAL's. GDAL checks no size.
/// - A full-resolution mask is that image's mask if the image has none yet.
/// - A reduced-resolution mask is the mask of the first overview already seen
///   with its size and no mask. One that comes before its overview fits
///   none, as in GDAL.
///
/// A mask must also be the size of what it masks, have one sample or as many
/// as the image, and be what GDAL reads as 8-bit unsigned: at most 8 bits,
/// except signed 8-bit and floating point under 8 bits. An IFD that fits
/// nothing is in [`Tiff::unattached_ifds`](crate::Tiff::unattached_ifds).
///
/// Where this differs from GDAL: an overview or mask goes to the nearest
/// image before it, so each page of a multi-page file keeps its own, where
/// GDAL's scan of the file does not group them by page. And only the main IFD
/// chain is read: IFDs reached through `SubIFDs` (330), as libvips writes
/// pyramids with `--subifd`, are not followed, so their overviews and masks
/// are not found.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Image {
    pub(crate) ifd: usize,
    pub(crate) mask: Option<usize>,
    pub(crate) overviews: Vec<Overview>,
}

impl Image {
    /// The image's own IFD.
    #[must_use]
    pub fn ifd(&self) -> usize {
        self.ifd
    }

    /// Its transparency mask, if it has one.
    #[must_use]
    pub fn mask(&self) -> Option<usize> {
        self.mask
    }

    /// Its reduced-resolution versions, in file order.
    #[must_use]
    pub fn overviews(&self) -> &[Overview] {
        &self.overviews
    }
}

/// One reduced-resolution version of an [`Image`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Overview {
    pub(crate) ifd: usize,
    pub(crate) mask: Option<usize>,
}

impl Overview {
    /// The overview's IFD.
    #[must_use]
    pub fn ifd(&self) -> usize {
        self.ifd
    }

    /// Its transparency mask, if it has one.
    #[must_use]
    pub fn mask(&self) -> Option<usize> {
        self.mask
    }
}

/// The most overviews one image takes. GDAL stops at 30 "to avoid DoS"
/// (`GTiffDataset::ScanDirectories`); a later one is left unattached here too.
pub(crate) const MAX_OVERVIEWS: usize = 30;

/// Group IFDs by the rules on [`Image`].
///
/// Returns the images and the IFDs that fit none of them.
pub(crate) fn group(ifds: &[Ifd]) -> (Vec<Image>, Vec<usize>) {
    let mut images: Vec<Image> = Vec::new();
    let mut unattached = Vec::new();
    for (i, ifd) in ifds.iter().enumerate() {
        let (reduced, mask) = (ifd.is_reduced_resolution(), ifd.is_mask());
        if i == 0 || (!reduced && !mask && matches!(ifd.new_subfile_type, 0 | 2)) {
            images.push(Image {
                ifd: i,
                mask: None,
                overviews: Vec::new(),
            });
            continue;
        }
        if !reduced && !mask {
            // Bits GDAL gives no meaning, so no image takes it.
            unattached.push(i);
            continue;
        }
        // `i > 0`, so the first IFD made an image.
        let Some(image) = images.last_mut() else {
            unattached.push(i);
            continue;
        };
        let base = &ifds[image.ifd];
        let attached = if !mask {
            let fits = ifd.samples_per_pixel == base.samples_per_pixel
                && image.overviews.len() < MAX_OVERVIEWS;
            if fits {
                image.overviews.push(Overview { ifd: i, mask: None });
            }
            fits
        } else if !masks(ifd, base) {
            false
        } else if !reduced {
            let fits = image.mask.is_none() && same_size(ifd, base);
            if fits {
                image.mask = Some(i);
            }
            fits
        } else {
            match image
                .overviews
                .iter_mut()
                .find(|o| o.mask.is_none() && same_size(ifd, &ifds[o.ifd]))
            {
                Some(overview) => {
                    overview.mask = Some(i);
                    true
                }
                None => false,
            }
        };
        if !attached {
            unattached.push(i);
        }
    }
    (images, unattached)
}

fn same_size(a: &Ifd, b: &Ifd) -> bool {
    a.width == b.width && a.height == b.height
}

/// Whether `mask` can be a mask of `base`: one sample or as many as `base`,
/// and 8-bit unsigned to GDAL.
fn masks(mask: &Ifd, base: &Ifd) -> bool {
    (mask.samples_per_pixel == 1 || mask.samples_per_pixel == base.samples_per_pixel)
        && is_byte_mask(mask)
}

/// Whether GDAL reads the IFD's samples as `GDT_Byte`: at most 8 bits, except
/// signed 8-bit (`GDT_Int8`) and floating point under 8 bits (no GDAL type).
/// GDAL reads only the first `BitsPerSample` and `SampleFormat`, as here.
fn is_byte_mask(ifd: &Ifd) -> bool {
    let bits = ifd.bits_per_sample.first().copied().unwrap_or(1);
    let format = ifd.sample_format.first().copied().unwrap_or(1);
    bits <= 8 && !(format == 2 && bits == 8) && !(format == 3 && bits < 8)
}
