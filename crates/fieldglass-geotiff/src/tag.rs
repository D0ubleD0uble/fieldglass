//! The tag numbers this crate reads into [`Ifd`](crate::Ifd)'s typed fields.
//!
//! Every other tag is still kept, as an [`Entry`](crate::Entry) with its value
//! left where the file put it; pass any number to
//! [`Ifd::entry`](crate::Ifd::entry). These constants are only names for the
//! numbers, from [TIFF 6.0], the [GeoTIFF 1.1 standard] (OGC 19-008r4) and
//! GDAL's own tags.
//!
//! [TIFF 6.0]: https://download.osgeo.org/libtiff/doc/TIFF6.pdf
//! [GeoTIFF 1.1 standard]: https://docs.ogc.org/is/19-008r4/19-008r4.html

/// 254: bit 0 marks a reduced-resolution image (an overview), bit 1 one page
/// of several, bit 2 a transparency mask.
pub const NEW_SUBFILE_TYPE: u16 = 254;
/// 256: columns in the image.
pub const IMAGE_WIDTH: u16 = 256;
/// 257: rows in the image.
pub const IMAGE_LENGTH: u16 = 257;
/// 258: bits in each sample, one value per sample of a pixel.
pub const BITS_PER_SAMPLE: u16 = 258;
/// 259: the compression scheme, such as 1 (none), 5 (LZW), 7 (JPEG) or 8
/// (Deflate).
pub const COMPRESSION: u16 = 259;
/// 262: how sample values map to color, such as 1 (black is zero), 2 (RGB),
/// 3 (palette), 4 (transparency mask) or 6 (YCbCr).
pub const PHOTOMETRIC_INTERPRETATION: u16 = 262;
/// 266: the order of bits in a byte: 1, most significant first (the
/// default), or 2, least significant first.
pub const FILL_ORDER: u16 = 266;
/// 273: where each strip starts.
pub const STRIP_OFFSETS: u16 = 273;
/// 277: samples in each pixel.
pub const SAMPLES_PER_PIXEL: u16 = 277;
/// 278: rows in each strip but the last.
pub const ROWS_PER_STRIP: u16 = 278;
/// 279: bytes in each strip, as stored.
pub const STRIP_BYTE_COUNTS: u16 = 279;
/// 284: 1 when a pixel's samples are stored together, 2 when each sample has
/// its own strips or tiles.
pub const PLANAR_CONFIGURATION: u16 = 284;
/// 317: 1 for none, 2 for horizontal differencing, 3 for floating point.
pub const PREDICTOR: u16 = 317;
/// 320: the palette of a palette-color image.
pub const COLOR_MAP: u16 = 320;
/// 322: columns in each tile.
pub const TILE_WIDTH: u16 = 322;
/// 323: rows in each tile.
pub const TILE_LENGTH: u16 = 323;
/// 324: where each tile starts.
pub const TILE_OFFSETS: u16 = 324;
/// 325: bytes in each tile, as stored.
pub const TILE_BYTE_COUNTS: u16 = 325;
/// 338: what each sample beyond the color ones means, such as 2 for an
/// unassociated alpha.
pub const EXTRA_SAMPLES: u16 = 338;
/// 339: 1 unsigned integer, 2 signed integer, 3 floating point, one value
/// per sample.
pub const SAMPLE_FORMAT: u16 = 339;
/// 347: the JPEG tables shared by every strip or tile of a JPEG image.
pub const JPEG_TABLES: u16 = 347;
/// 33550: GeoTIFF's pixel size in model units.
pub const MODEL_PIXEL_SCALE: u16 = 33550;
/// 33922: GeoTIFF's tie points between raster and model space.
pub const MODEL_TIEPOINT: u16 = 33922;
/// 34264: GeoTIFF's 4 x 4 raster-to-model transformation.
pub const MODEL_TRANSFORMATION: u16 = 34264;
/// 34735: GeoTIFF's key directory.
pub const GEO_KEY_DIRECTORY: u16 = 34735;
/// 34736: GeoTIFF's double-valued key parameters.
pub const GEO_DOUBLE_PARAMS: u16 = 34736;
/// 34737: GeoTIFF's text key parameters.
pub const GEO_ASCII_PARAMS: u16 = 34737;
/// 42112: GDAL's XML metadata, such as per-band scale, offset and units.
pub const GDAL_METADATA: u16 = 42112;
/// 42113: GDAL's no-data value, written as text.
pub const GDAL_NODATA: u16 = 42113;
