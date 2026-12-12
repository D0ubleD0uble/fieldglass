//! A GeoTIFF's images as named arrays, through core's [`ArraySource`]
//! (#1980): the seam NetCDF and Zarr already present, so a host lists, reads,
//! places and unpacks a GeoTIFF the way it does those.

use std::ops::Range;

use fieldglass_core::array::{
    ArrayDescription, ArraySource, Attribute, CfUnpacking, ChunkGrid, Dimension, ElementType,
    Group, LeftOut, LeftOutCause,
};
use fieldglass_core::cf::{SOURCE_ONLY, SlicePlacement};
use fieldglass_core::projection::{GridFingerprint, GridGeometry};
use fieldglass_core::{ByteSource, FieldglassError};

use crate::{BlockLayout, Ifd, SampleType, Samples, Tiff};

/// The name of a file's first image as an array: `band_data`, as rioxarray
/// names a GeoTIFF's data variable. Stable.
pub const BAND_DATA: &str = "band_data";

/// A GeoTIFF's images, presented as arrays over the source they are read
/// from.
///
/// # Arrays
///
/// Each full-resolution image ([`Tiff::images`]) is one array; its overviews
/// and masks are not arrays. The names are stable:
///
/// - the first image is [`BAND_DATA`] (`band_data`), as rioxarray names it;
/// - each later image, a page that is a separate image, is `image_<n>`,
///   where `n` is its index in [`Tiff::images`]: `image_1`, `image_2`.
///
/// Each array's axes are `(band, y, x)`: the image's bands, then its rows
/// from the first stored, then its columns. A later image names an axis the
/// same as the first image does when it has as many points along it, and
/// `band_<n>`, `y_<n>` or `x_<n>` when it does not, so axes of one length
/// are shared and axes of two are never confused. The chunks are the
/// strips or tiles, one band of them for a planar image.
///
/// Each array's element type is its samples'. Its attributes are those CF
/// would give it: `_FillValue`, from `GDAL_NODATA` as [`Ifd::nodata`] casts
/// it to the samples' type; and from `GDAL_METADATA`, `scale_factor`,
/// `add_offset`, `units` and `long_name` (a band's description), each only
/// when every band states the same. A band that states its own scale or
/// offset is unpacked by its own ([`ArraySource::unpacking`]).
///
/// An image whose pixels this crate does not decode (imagery, by owner
/// decision on #1975; a sample type or compression not decoded; an IFD a
/// decode refuses as damaged) is still an array, so its structure shows,
/// and is listed by [`ArraySource::undecodable`] with the refusal a read
/// gives.
///
/// # Placement
///
/// The slice on axes `(1, 2)`, `(y, x)`, is placed by the image's own tags
/// ([`Ifd::grid_geometry`]), ahead of any CF rule
/// ([`ArraySource::stated_placement`]). A CRS or transform the crate does
/// not place is drawn in its own raster, labeled
/// [`SOURCE_ONLY`](fieldglass_core::cf::SOURCE_ONLY); tags that are damaged
/// are the placement's error. An image with no model tags, and any other
/// pair of axes, is left to CF, which places nothing here.
pub struct GeoTiffArrays<S = Vec<u8>> {
    source: S,
    tiff: Tiff,
    group: Group,
    images: Vec<ImageArray>,
}

impl<S> std::fmt::Debug for GeoTiffArrays<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeoTiffArrays")
            .field("tiff", &self.tiff)
            .field("group", &self.group)
            .finish_non_exhaustive()
    }
}

/// One image, as an array.
struct ImageArray {
    name: String,
    /// Its IFD, by index in [`Tiff::ifds`].
    ifd: usize,
    /// Each band's mask-and-scale.
    rules: Vec<CfUnpacking>,
    /// Whether every band scales and offsets alike. The no-data value is
    /// the IFD's, so then every band's rule is the same, though a NaN fill
    /// keeps the rules from comparing equal.
    shared: bool,
}

impl ImageArray {
    /// The rule every band shares, or `None` when bands differ.
    fn common(&self) -> Option<&CfUnpacking> {
        self.rules.first().filter(|_| self.shared)
    }
}

impl<S: ByteSource> GeoTiffArrays<S> {
    /// Read `source`'s structure ([`Tiff::read`]) and present its images.
    ///
    /// # Errors
    ///
    /// Those of [`Tiff::read`].
    pub fn open(source: S) -> Result<Self, FieldglassError> {
        let tiff = Tiff::read(&source)?;
        Ok(Self::new(source, tiff))
    }
}

impl<S> GeoTiffArrays<S> {
    /// Present the images of `tiff`, read from `source`.
    #[must_use]
    pub fn new(source: S, tiff: Tiff) -> Self {
        let mut group = Group {
            name: String::new(),
            attributes: Vec::new(),
            dimensions: Vec::new(),
            arrays: Vec::new(),
            groups: Vec::new(),
        };
        let mut images = Vec::new();
        let mut first_shape: Option<[u64; 3]> = None;
        for (n, image) in tiff.images().iter().enumerate() {
            let Some(ifd) = tiff.ifds().get(image.ifd()) else {
                continue;
            };
            let name = if n == 0 {
                BAND_DATA.to_owned()
            } else {
                format!("image_{n}")
            };
            let shape = [
                u64::from(ifd.samples_per_pixel()),
                ifd.height(),
                ifd.width(),
            ];
            let first = *first_shape.get_or_insert(shape);
            let dims: Vec<String> = ["band", "y", "x"]
                .iter()
                .zip(shape.iter().zip(first))
                .map(|(axis, (&len, first))| {
                    if len == first {
                        (*axis).to_owned()
                    } else {
                        format!("{axis}_{n}")
                    }
                })
                .collect();
            for (dim, &length) in dims.iter().zip(&shape) {
                if !group.dimensions.iter().any(|d| d.name == *dim) {
                    group.dimensions.push(Dimension {
                        name: dim.clone(),
                        length,
                    });
                }
            }
            let rules: Vec<CfUnpacking> = (0..ifd.samples_per_pixel())
                .map(|band| CfUnpacking::from_attributes(&band_attributes(ifd, band)))
                .collect();
            group.arrays.push(ArrayDescription {
                name: name.clone(),
                element_type: element_type(ifd),
                dimensions: dims,
                attributes: array_attributes(ifd),
                chunk_grid: chunk_grid(ifd, shape),
            });
            let pair = |band: u16| {
                let meta = ifd.band_metadata(band);
                (
                    meta.scale().unwrap_or(1.0).to_bits(),
                    meta.offset().unwrap_or(0.0).to_bits(),
                )
            };
            let shared = (1..ifd.samples_per_pixel()).all(|band| pair(band) == pair(0));
            images.push(ImageArray {
                name,
                ifd: image.ifd(),
                rules,
                shared,
            });
        }
        Self {
            source,
            tiff,
            group,
            images,
        }
    }

    /// The file's structure.
    #[must_use]
    pub fn tiff(&self) -> &Tiff {
        &self.tiff
    }

    /// The source the values are read from.
    #[must_use]
    pub fn source(&self) -> &S {
        &self.source
    }

    /// The source, given back.
    #[must_use]
    pub fn into_source(self) -> S {
        self.source
    }

    /// The IFD the array `array` is read from, or `None` for a name that is
    /// no array here.
    #[must_use]
    pub fn ifd(&self, array: &str) -> Option<&Ifd> {
        let image = self.image(array)?;
        self.tiff.ifds().get(image.ifd)
    }

    fn image(&self, array: &str) -> Option<&ImageArray> {
        self.images.iter().find(|i| i.name == array)
    }

    fn no_such_array(array: &str) -> FieldglassError {
        FieldglassError::Parse(format!("this GeoTIFF holds no array {array:?}"))
    }
}

/// The CF attributes one band's values are unpacked by.
fn band_attributes(ifd: &Ifd, band: u16) -> Vec<Attribute> {
    let meta = ifd.band_metadata(band);
    let mut attributes = Vec::new();
    if let Some(fill) = ifd.nodata() {
        attributes.push(Attribute::number("_FillValue", fill.to_f64()));
    }
    attributes.push(Attribute::number(
        "scale_factor",
        meta.scale().unwrap_or(1.0),
    ));
    attributes.push(Attribute::number(
        "add_offset",
        meta.offset().unwrap_or(0.0),
    ));
    attributes
}

/// The array's own attributes: what every band shares.
fn array_attributes(ifd: &Ifd) -> Vec<Attribute> {
    let mut attributes = Vec::new();
    if let Some(fill) = ifd.nodata() {
        attributes.push(Attribute::number("_FillValue", fill.to_f64()));
    }
    let bands: Vec<_> = (0..ifd.samples_per_pixel())
        .map(|b| ifd.band_metadata(b))
        .collect();
    let shared = |value: &dyn Fn(&crate::BandMetadata) -> Option<String>| {
        let first = bands.first().and_then(value)?;
        bands
            .iter()
            .all(|b| value(b).as_ref() == Some(&first))
            .then_some(first)
    };
    let states =
        |f: &dyn Fn(&crate::BandMetadata) -> Option<f64>| bands.iter().any(|b| f(b).is_some());
    let scale = |b: &crate::BandMetadata| Some(b.scale().unwrap_or(1.0));
    let offset = |b: &crate::BandMetadata| Some(b.offset().unwrap_or(0.0));
    let same = |f: &dyn Fn(&crate::BandMetadata) -> Option<f64>| {
        let first = bands.first().and_then(f)?;
        bands
            .iter()
            .all(|b| f(b).map(f64::to_bits) == Some(first.to_bits()))
            .then_some(first)
    };
    if states(&|b| b.scale())
        && let Some(s) = same(&scale)
    {
        attributes.push(Attribute::number("scale_factor", s));
    }
    if states(&|b| b.offset())
        && let Some(o) = same(&offset)
    {
        attributes.push(Attribute::number("add_offset", o));
    }
    if let Some(units) = shared(&|b| b.units().filter(|u| !u.is_empty()).map(str::to_owned)) {
        attributes.push(Attribute::text("units", units));
    }
    if let Some(text) = shared(&|b| b.description().filter(|d| !d.is_empty()).map(str::to_owned)) {
        attributes.push(Attribute::text("long_name", text));
    }
    attributes
}

/// The samples' type as the array model names it.
fn element_type(ifd: &Ifd) -> ElementType {
    match ifd.sample_type() {
        Some(SampleType::U8) => ElementType::Uint(8),
        Some(SampleType::U16) => ElementType::Uint(16),
        Some(SampleType::U32) => ElementType::Uint(32),
        Some(SampleType::U64) => ElementType::Uint(64),
        Some(SampleType::I8) => ElementType::Int(8),
        Some(SampleType::I16) => ElementType::Int(16),
        Some(SampleType::I32) => ElementType::Int(32),
        Some(SampleType::I64) => ElementType::Int(64),
        Some(SampleType::F32) => ElementType::Float(32),
        Some(SampleType::F64) => ElementType::Float(64),
        None => ElementType::Other(dtype(ifd)),
    }
}

/// The samples' bits and format, spelled for a type the model doesn't name.
fn dtype(ifd: &Ifd) -> String {
    format!(
        "bits {:?}, sample format {:?}",
        ifd.bits_per_sample(),
        ifd.sample_format()
    )
}

/// The strips or tiles as the array's chunks: one band of them for a planar
/// image, every band for a chunky one.
fn chunk_grid(ifd: &Ifd, shape: [u64; 3]) -> Option<ChunkGrid> {
    let per_pixel = if ifd.planar_configuration() == 2 {
        1
    } else {
        shape[0]
    };
    let (rows, columns) = match ifd.blocks().layout() {
        BlockLayout::Strips { rows_per_strip } => (rows_per_strip, ifd.width()),
        BlockLayout::Tiles { width, length } => (length, width),
    };
    ChunkGrid::new(shape.to_vec(), vec![per_pixel, rows, columns]).ok()
}

/// Samples as the seam's values: each `Some`, as a double.
fn to_values(samples: Samples) -> Vec<Option<f64>> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "64-bit integers read as doubles"
    )]
    match samples {
        Samples::U8(v) => v.into_iter().map(|x| Some(f64::from(x))).collect(),
        Samples::U16(v) => v.into_iter().map(|x| Some(f64::from(x))).collect(),
        Samples::U32(v) => v.into_iter().map(|x| Some(f64::from(x))).collect(),
        Samples::U64(v) => v.into_iter().map(|x| Some(x as f64)).collect(),
        Samples::I8(v) => v.into_iter().map(|x| Some(f64::from(x))).collect(),
        Samples::I16(v) => v.into_iter().map(|x| Some(f64::from(x))).collect(),
        Samples::I32(v) => v.into_iter().map(|x| Some(f64::from(x))).collect(),
        Samples::I64(v) => v.into_iter().map(|x| Some(x as f64)).collect(),
        Samples::F32(v) => v.into_iter().map(|x| Some(f64::from(x))).collect(),
        Samples::F64(v) => v.into_iter().map(Some).collect(),
    }
}

impl<S: ByteSource> ArraySource for GeoTiffArrays<S> {
    fn group(&self) -> &Group {
        &self.group
    }

    /// The image's samples over `region`, `(band, y, x)`, as stored: no
    /// no-data, scale or offset applied. Every value is `Some`.
    fn read_region(
        &self,
        array: &str,
        region: &[Range<u64>],
    ) -> Result<Vec<Option<f64>>, FieldglassError> {
        let ifd = self.ifd(array).ok_or_else(|| Self::no_such_array(array))?;
        Ok(to_values(ifd.read_region(&self.source, region)?))
    }

    /// Each band's values with that band's own rule.
    fn read_region_physical(
        &self,
        array: &str,
        region: &[Range<u64>],
    ) -> Result<Vec<Option<f64>>, FieldglassError> {
        let image = self
            .image(array)
            .ok_or_else(|| Self::no_such_array(array))?;
        let mut values = self.read_region(array, region)?;
        // `read_region` checked the region: three ranges, inside the image.
        let (Some(bands), Some(rows), Some(columns)) =
            (region.first(), region.get(1), region.get(2))
        else {
            return Ok(values);
        };
        let per_band = usize::try_from((rows.end - rows.start) * (columns.end - columns.start))
            .unwrap_or(usize::MAX)
            .max(1);
        for (band, chunk) in (bands.start..bands.end).zip(values.chunks_mut(per_band)) {
            let Some(rule) = usize::try_from(band).ok().and_then(|b| image.rules.get(b)) else {
                continue;
            };
            for cell in chunk {
                *cell = cell.and_then(|v| rule.value(v));
            }
        }
        Ok(values)
    }

    /// The arrays whose pixels a read refuses, each with that refusal: see
    /// [`Ifd::decode_refusal`].
    fn undecodable(&self) -> Vec<LeftOut> {
        self.images
            .iter()
            .filter_map(|image| {
                let ifd = self.tiff.ifds().get(image.ifd)?;
                let refusal = ifd.decode_refusal()?;
                let cause = if ifd.sample_type().is_none() {
                    LeftOutCause::UnsupportedDtype { dtype: dtype(ifd) }
                } else if matches!(refusal.kind(), FieldglassError::Parse(_)) {
                    LeftOutCause::UnreadableMetadata
                } else {
                    LeftOutCause::Unsupported
                };
                Some(LeftOut {
                    name: image.name.clone(),
                    reason: refusal.to_string(),
                    cause,
                })
            })
            .collect()
    }

    /// The image's own placement, on its `(y, x)` axes (see
    /// [the type](GeoTiffArrays#placement)).
    fn stated_placement(
        &self,
        array: &str,
        y_dim: usize,
        x_dim: usize,
    ) -> Option<Result<SlicePlacement, FieldglassError>> {
        if (y_dim, x_dim) != (1, 2) {
            return None;
        }
        let ifd = self.ifd(array)?;
        let geometry = match ifd.grid_geometry() {
            Ok(Some(geometry)) => geometry,
            Ok(None) => return None,
            Err(e) if matches!(e.kind(), FieldglassError::UnsupportedSection(_)) => {
                // Two images this declines are still told apart (#962), by
                // their size and every GeoTIFF tag.
                let declared = format!("{}x{} {:?}", ifd.width(), ifd.height(), ifd.geo());
                GridGeometry::Unsupported {
                    label: SOURCE_ONLY.to_owned(),
                    declared: Some(GridFingerprint::of(declared.as_bytes())),
                }
            }
            Err(e) => return Some(Err(e)),
        };
        Some(Ok(SlicePlacement {
            geometry,
            scan: None,
        }))
    }

    /// A band's own rule when the read holds the band axis at one band, and
    /// the rule every band shares otherwise, or `None` when bands differ.
    fn unpacking(&self, array: &str, held: &[Option<u64>]) -> Option<CfUnpacking> {
        let image = self.image(array)?;
        match held.first() {
            Some(Some(band)) => usize::try_from(*band)
                .ok()
                .and_then(|b| image.rules.get(b))
                .cloned(),
            _ => image.common().cloned(),
        }
    }
}
