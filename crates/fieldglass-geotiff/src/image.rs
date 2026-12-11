//! Which IFDs belong together: an image, its overviews, and their masks.

use crate::ifd::Ifd;

/// A full-resolution image, with the IFDs that serve it.
///
/// Indices are into [`Tiff::ifds`](crate::Tiff::ifds).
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

/// Group IFDs in the order GDAL and the COG layout write them.
///
/// An IFD that is neither reduced-resolution nor a mask starts an image. A
/// reduced-resolution IFD is an overview of the image before it, if it has as
/// many samples per pixel and is no larger. A mask is matched by size: a
/// full-resolution mask to its image, a reduced-resolution one to the first
/// overview of the same size still without a mask. Masks are matched after
/// every overview is known, since a mask may come first in the file.
///
/// Returns the images and the IFDs that fit none of them.
pub(crate) fn group(ifds: &[Ifd]) -> (Vec<Image>, Vec<usize>) {
    let mut images: Vec<Image> = Vec::new();
    // Which image each IFD falls after, for matching masks.
    let mut owner: Vec<Option<usize>> = Vec::with_capacity(ifds.len());
    let mut unattached = Vec::new();
    for (i, ifd) in ifds.iter().enumerate() {
        if !ifd.is_reduced_resolution() && !ifd.is_mask() {
            images.push(Image {
                ifd: i,
                mask: None,
                overviews: Vec::new(),
            });
        } else if ifd.is_reduced_resolution() && !ifd.is_mask() {
            match images.last_mut() {
                Some(image) if fits_under(ifd, &ifds[image.ifd]) => {
                    image.overviews.push(Overview { ifd: i, mask: None });
                }
                _ => unattached.push(i),
            }
        }
        owner.push(images.len().checked_sub(1));
    }
    for (i, ifd) in ifds.iter().enumerate() {
        if !ifd.is_mask() {
            continue;
        }
        let image = owner[i].map(|n| &mut images[n]);
        let attached = match image {
            None => false,
            Some(image) if !ifd.is_reduced_resolution() => {
                let base = &ifds[image.ifd];
                if image.mask.is_none() && same_size(ifd, base) {
                    image.mask = Some(i);
                    true
                } else {
                    false
                }
            }
            Some(image) => match image
                .overviews
                .iter_mut()
                .find(|o| o.mask.is_none() && same_size(ifd, &ifds[o.ifd]))
            {
                Some(overview) => {
                    overview.mask = Some(i);
                    true
                }
                None => false,
            },
        };
        if !attached {
            unattached.push(i);
        }
    }
    unattached.sort_unstable();
    (images, unattached)
}

fn same_size(a: &Ifd, b: &Ifd) -> bool {
    a.width == b.width && a.height == b.height
}

fn fits_under(overview: &Ifd, base: &Ifd) -> bool {
    overview.samples_per_pixel == base.samples_per_pixel
        && overview.width <= base.width
        && overview.height <= base.height
}
