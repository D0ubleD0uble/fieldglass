//! Reads the structure of TIFF, BigTIFF and GeoTIFF files from the bytes you
//! hand it.
//!
//! A TIFF file is a header and a chain of image file directories (IFDs). Each
//! IFD describes one image: its size, how its samples are stored, and where
//! each strip or tile of it is in the file. A GeoTIFF adds tags that place the
//! image on the Earth, and GDAL adds two more for a no-data value and per-band
//! metadata. A cloud-optimized GeoTIFF (COG) is the same thing with the IFDs
//! at the front and reduced-resolution copies of the image (overviews) after
//! the first.
//!
//! [`Tiff::read`] reads the header and every IFD in the chain, classic TIFF or
//! BigTIFF, little- or big-endian, and keeps:
//!
//! - every entry of every IFD as written, so no tag is lost, and the typed
//!   fields a reader needs: size, samples, bits and sample format,
//!   compression, predictor, planar configuration, photometric
//!   interpretation, extra samples, and whether a color map or JPEG tables
//!   are present;
//! - the address of every strip and tile, so a caller can fetch exactly the
//!   blocks it wants without reading the IFDs again;
//! - the GeoTIFF tags and GDAL's `GDAL_NODATA` and `GDAL_METADATA`, as stored;
//! - which IFDs are an image's overviews and masks ([`Image`]).
//!
//! ```
//! use fieldglass_geotiff::{BlockLayout, Tiff};
//!
//! // A one-strip, 2 x 1 pixel, 8-bit little-endian TIFF.
//! let mut file = b"II*\0\x08\0\0\0".to_vec();
//! let entries: [(u16, u16, u32, u32); 4] = [
//!     (256, 3, 1, 2),  // ImageWidth
//!     (257, 3, 1, 1),  // ImageLength
//!     (273, 4, 1, 62), // StripOffsets
//!     (279, 4, 1, 2),  // StripByteCounts
//! ];
//! file.extend_from_slice(&(entries.len() as u16).to_le_bytes());
//! for (tag, kind, count, value) in entries {
//!     file.extend_from_slice(&tag.to_le_bytes());
//!     file.extend_from_slice(&kind.to_le_bytes());
//!     file.extend_from_slice(&count.to_le_bytes());
//!     file.extend_from_slice(&value.to_le_bytes());
//! }
//! file.extend_from_slice(&0u32.to_le_bytes()); // no next IFD
//! file.extend_from_slice(&[7, 9]); // the strip, at offset 62
//!
//! let tiff = Tiff::read(&file)?;
//! let ifd = &tiff.ifds()[0];
//! assert_eq!((ifd.width(), ifd.height()), (2, 1));
//! assert_eq!(ifd.blocks().layout(), BlockLayout::Strips { rows_per_strip: 1 });
//! assert_eq!(tiff.images().len(), 1);
//! # Ok::<(), fieldglass_geotiff::FieldglassError>(())
//! ```
//!
//! # What it doesn't do
//!
//! It doesn't decode pixels, and it doesn't turn the GeoTIFF tags into a
//! coordinate reference system. Imagery (RGB, palette, JPEG) is read like any
//! other TIFF: its structure is all here, and only its pixels are out of
//! scope.
//!
//! It doesn't fetch anything. It reads through [`ByteSource`], announcing each
//! batch of ranges with [`ByteSource::prefetch`] before reading them, so the
//! same code reads a buffer in memory or a file fetched over HTTP by range.
//!
//! # Malformed files
//!
//! A file that says something untrue about itself is refused with
//! [`FieldglassError::Parse`], naming the IFD and what is wrong, rather than
//! read in part: an IFD or a tag value or a block past the end of the file, an
//! IFD chain that loops or runs past 65,536 IFDs, an IFD of more than 65,535
//! entries, a missing size or block array, fewer block addresses than the
//! image has blocks. So is a file whose IFDs overlap or share their values so
//! much that reading them would take more than twice the file's size, which
//! is how a small file could otherwise ask for a great deal of memory. A file
//! that is not a TIFF at all is [`FieldglassError::InvalidMagic`].

mod ifd;
mod image;
mod parse;
pub mod tag;

pub use fieldglass_core::{ByteRange, ByteSource, FieldglassError};
pub use ifd::{
    Block, BlockLayout, Blocks, ByteOrder, Entry, FieldType, GeoTags, Ifd, SampleType, TiffVariant,
    ValueLocation,
};
pub use image::{Image, Overview};

/// The parsed structure of one TIFF file: its header, every IFD, and how the
/// IFDs group into images.
///
/// Holds no bytes of the file and no reference to the source, so it can be
/// kept and used to plan reads of the blocks later.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Tiff {
    byte_order: ByteOrder,
    variant: TiffVariant,
    size: u64,
    ifds: Vec<Ifd>,
    images: Vec<Image>,
    unattached: Vec<usize>,
}

impl Tiff {
    /// Read the header and the whole IFD chain from `source`.
    ///
    /// Reads the header, then for each IFD its entry count, its entries, and
    /// the out-of-line values of the tags [`Ifd`] has fields for, each step
    /// one [`ByteSource::prefetch`] batch followed by its reads. Other tags'
    /// values, the color map and the JPEG tables are located but not read.
    ///
    /// # Errors
    ///
    /// [`FieldglassError::InvalidMagic`] for a file that doesn't start with a
    /// TIFF header, [`FieldglassError::Parse`] for one that is malformed (see
    /// the [crate docs](crate#malformed-files)), and whatever the source
    /// returns when a read fails.
    pub fn read<S: ByteSource + ?Sized>(source: &S) -> Result<Self, FieldglassError> {
        let header = parse::read_header(source)?;
        let ifds = parse::read_ifds(source, &header)?;
        let (images, unattached) = image::group(&ifds);
        Ok(Self {
            byte_order: header.order,
            variant: header.variant,
            size: source.size(),
            ifds,
            images,
            unattached,
        })
    }

    /// The byte order the file is written in.
    #[must_use]
    pub fn byte_order(&self) -> ByteOrder {
        self.byte_order
    }

    /// Classic TIFF or BigTIFF.
    #[must_use]
    pub fn variant(&self) -> TiffVariant {
        self.variant
    }

    /// The size of the source it was read from, in bytes.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Every IFD, in chain order.
    #[must_use]
    pub fn ifds(&self) -> &[Ifd] {
        &self.ifds
    }

    /// The full-resolution images, in file order, each with its overviews and
    /// masks. A multi-page file has more than one.
    #[must_use]
    pub fn images(&self) -> &[Image] {
        &self.images
    }

    /// IFDs that belong to no image: an overview before any image, or with a
    /// different number of samples or a larger size than the image before
    /// it, and a mask with no image or overview of its size to cover.
    #[must_use]
    pub fn unattached_ifds(&self) -> &[usize] {
        &self.unattached
    }
}
