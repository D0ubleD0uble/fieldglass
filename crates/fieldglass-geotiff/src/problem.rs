//! What was wrong in a file that was read anyway.

use std::fmt;

use fieldglass_core::FieldglassErrorLocation;

/// Something wrong in a file that did not stop it being read, and what the
/// reader did about it.
///
/// A TIFF is refused only when what it needs to be read at all is wrong: the
/// header, the first IFD, an image's size or block addresses. Everything else
/// that GDAL reads past, this crate reads past too, and says so here rather
/// than dropping it silently. The cases follow GDAL's and libtiff's warnings
/// for the same files; the wording is this crate's own.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Problem {
    pub(crate) ifd: usize,
    /// Where that IFD starts.
    pub(crate) offset: u64,
    pub(crate) tag: Option<u16>,
    pub(crate) action: Action,
    pub(crate) message: String,
}

impl Problem {
    /// The IFD it was found in, by its index in [`Tiff::ifds`](crate::Tiff::ifds).
    #[must_use]
    pub fn ifd(&self) -> usize {
        self.ifd
    }

    /// Where it is, in the terms an error gives a place: the IFD's index as
    /// the message, and the byte the IFD starts at. See
    /// [`FieldglassError::location`](fieldglass_core::FieldglassError::location)
    /// and the [crate docs](crate#where-an-error-is).
    #[must_use]
    pub fn location(&self) -> FieldglassErrorLocation {
        crate::parse::ifd_location(self.ifd, self.offset)
    }

    /// The tag it concerns, if it concerns one.
    #[must_use]
    pub fn tag(&self) -> Option<u16> {
        self.tag
    }

    /// What the reader did instead of refusing the file.
    #[must_use]
    pub fn action(&self) -> Action {
        self.action
    }

    /// What was wrong, in words.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "IFD {}: {}", self.ifd, self.message)
    }
}

/// What the reader did about a [`Problem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Action {
    /// The tag's value could not be read: it runs past the end of the file,
    /// or has a type that can't hold what the tag means. Or it does not
    /// apply: a `Predictor` under a compression libtiff runs no predictor
    /// with, such as an uncompressed or PackBits image. The entry
    /// is still in [`Ifd::entries`](crate::Ifd::entries); the field that
    /// reads the tag says what it would without the tag (`None`, or 1 for
    /// the predictor). GDAL ignores the tag too.
    TagIgnored,
    /// The IFD's next-IFD offset leads to nothing this reader can read: an
    /// IFD that can't be read, one already read (a loop), or one past the
    /// 65,536 a chain may hold. The chain ends at this IFD and every IFD
    /// before it is kept. GDAL stops at the same place, except at the cap:
    /// libtiff's limit on IFDs is higher, so GDAL reads on past 65,536.
    ChainEnded,
    /// The IFD has one strip or tile per plane and no byte counts for them,
    /// or one strip whose stored count libtiff judges wrong (0; or,
    /// uncompressed, past the end of the file or short of the image's rows).
    /// The counts were computed as libtiff computes them. For an
    /// uncompressed image that is exact. For a compressed one it is an upper
    /// bound: the space the file has after its header and this IFD, split
    /// between the planes and cut at the end of the file.
    ByteCountsComputed,
    /// The tag's value has a fault GDAL reads past, and it was read as GDAL
    /// reads it. In `GDAL_METADATA`: an end tag whose name differs from its
    /// start tag's only in case, an attribute value with no quotes, or text
    /// outside the root element (skipped). In `GDAL_NODATA` on an integer
    /// band: a value with a fraction, which masks both the value rounded and
    /// the value truncated.
    TagRepaired,
}
