//! Reading the header and walking the IFD chain through a [`ByteSource`].
//!
//! Every read is announced to the source with [`ByteSource::prefetch`] first
//! (ADR-0005): the header, then for each IFD its entry count, its entries,
//! and in one batch the values of the tags this crate reads. A remote source
//! therefore makes three requests per IFD and never one per tag.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::BTreeSet;

use fieldglass_core::bytes::read_exact;
use fieldglass_core::{ByteRange, ByteSource, FieldglassError};

use crate::ifd::{
    BlockLayout, Blocks, ByteOrder, Entry, FieldType, GeoTags, Ifd, TiffVariant, ValueLocation,
};
use crate::tag;

/// The most IFDs one file may chain. GDAL writes a few dozen at most (an image,
/// its mask and their overviews); libtiff stops at 1,048,576. The bound is on
/// work and memory: past it a chain is a fuzzer's, not a writer's.
pub(crate) const MAX_IFDS: usize = 65_536;

/// The most entries one BigTIFF IFD may hold. Classic TIFF stores the count in
/// 16 bits, so this is its natural limit too; libtiff refuses a larger BigTIFF
/// count the same way.
pub(crate) const MAX_ENTRIES: u64 = 65_535;

/// Bytes the whole walk may read beyond twice the file's size.
const READ_SLACK: u64 = 64 << 10;

/// How many bytes the IFD walk may still read.
///
/// A writer puts each IFD and each of its values in its own place in the file,
/// so the walk reads each byte of the file at most once. A hostile file can
/// instead point many IFDs at one large value, or start IFDs a few bytes apart
/// so their entries overlap, and have a small file decode into far more memory
/// than it holds (every offset becomes a `u64`, every entry an [`Entry`]). The
/// walk is therefore held to twice the file's size, plus [`READ_SLACK`], which
/// no file whose parts are where TIFF puts them comes near.
struct Budget {
    left: Cell<u64>,
    limit: u64,
}

impl Budget {
    fn for_size(size: u64) -> Self {
        let limit = size.saturating_mul(2).saturating_add(READ_SLACK);
        Self {
            left: Cell::new(limit),
            limit,
        }
    }

    fn spend(&self, bytes: u64, size: u64) -> Result<(), FieldglassError> {
        match self.left.get().checked_sub(bytes) {
            Some(left) => {
                self.left.set(left);
                Ok(())
            }
            None => Err(parse_error(format!(
                "the IFDs would read more than {} bytes of a {size}-byte file; they overlap \
                 or share their values",
                self.limit
            ))),
        }
    }
}

/// What the header says.
pub(crate) struct Header {
    pub(crate) order: ByteOrder,
    pub(crate) variant: TiffVariant,
    pub(crate) first_ifd: u64,
}

/// The magic a TIFF file starts with, in the error a non-TIFF gets.
const EXPECTED_MAGIC: &str = "a TIFF header (II*\\0, MM\\0*, II+\\0 or MM\\0+)";

fn parse_error(message: String) -> FieldglassError {
    FieldglassError::Parse(format!("TIFF: {message}"))
}

/// Reads numbers in the file's byte order.
#[derive(Clone, Copy)]
pub(crate) struct Endian(pub(crate) ByteOrder);

impl Endian {
    fn u16(self, b: &[u8]) -> u16 {
        let a = [b[0], b[1]];
        match self.0 {
            ByteOrder::LittleEndian => u16::from_le_bytes(a),
            ByteOrder::BigEndian => u16::from_be_bytes(a),
        }
    }

    fn u32(self, b: &[u8]) -> u32 {
        let a = [b[0], b[1], b[2], b[3]];
        match self.0 {
            ByteOrder::LittleEndian => u32::from_le_bytes(a),
            ByteOrder::BigEndian => u32::from_be_bytes(a),
        }
    }

    fn u64(self, b: &[u8]) -> u64 {
        let a = [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]];
        match self.0 {
            ByteOrder::LittleEndian => u64::from_le_bytes(a),
            ByteOrder::BigEndian => u64::from_be_bytes(a),
        }
    }
}

/// The range, if it lies wholly inside a source of `size` bytes.
fn inside(start: u64, len: u64, size: u64) -> Option<ByteRange> {
    let range = ByteRange::new(start, len);
    (range.end()? <= size).then_some(range)
}

fn fetch<'s, S: ByteSource + ?Sized>(
    source: &'s S,
    range: ByteRange,
) -> Result<Cow<'s, [u8]>, FieldglassError> {
    source.prefetch(&[range])?;
    read_exact(source, range)
}

pub(crate) fn read_header<S: ByteSource + ?Sized>(source: &S) -> Result<Header, FieldglassError> {
    let size = source.size();
    let head = fetch(source, ByteRange::new(0, size.min(16)))?;
    if head.len() < 8 {
        return Err(FieldglassError::invalid_magic(EXPECTED_MAGIC, &head));
    }
    let order = match &head[..2] {
        b"II" => ByteOrder::LittleEndian,
        b"MM" => ByteOrder::BigEndian,
        _ => return Err(FieldglassError::invalid_magic(EXPECTED_MAGIC, &head)),
    };
    let e = Endian(order);
    match e.u16(&head[2..4]) {
        42 => Ok(Header {
            order,
            variant: TiffVariant::Classic,
            first_ifd: u64::from(e.u32(&head[4..8])),
        }),
        43 => {
            if head.len() < 16 {
                return Err(parse_error(format!(
                    "a BigTIFF header is 16 bytes and the file has {}",
                    head.len()
                )));
            }
            let (offset_size, reserved) = (e.u16(&head[4..6]), e.u16(&head[6..8]));
            if offset_size != 8 || reserved != 0 {
                return Err(parse_error(format!(
                    "a BigTIFF header gives an offset size of 8 and then 0; this one gives \
                     {offset_size} and {reserved}"
                )));
            }
            Ok(Header {
                order,
                variant: TiffVariant::BigTiff,
                first_ifd: e.u64(&head[8..16]),
            })
        }
        _ => Err(FieldglassError::invalid_magic(EXPECTED_MAGIC, &head)),
    }
}

/// Walk the chain from the header's first IFD to the one whose next offset is
/// zero.
pub(crate) fn read_ifds<S: ByteSource + ?Sized>(
    source: &S,
    header: &Header,
) -> Result<Vec<Ifd>, FieldglassError> {
    if header.first_ifd == 0 {
        return Err(parse_error(
            "the header's first IFD offset is 0, so the file holds no image".to_owned(),
        ));
    }
    let mut ifds = Vec::new();
    let mut seen = BTreeSet::new();
    let budget = Budget::for_size(source.size());
    let mut next = header.first_ifd;
    while next != 0 {
        if ifds.len() == MAX_IFDS {
            return Err(parse_error(format!(
                "more than {MAX_IFDS} IFDs in one chain"
            )));
        }
        if !seen.insert(next) {
            return Err(parse_error(format!(
                "IFD {} points back to the IFD at offset {next}, which would loop forever",
                ifds.len().saturating_sub(1)
            )));
        }
        let ifd = read_ifd(source, header, &budget, ifds.len(), next)?;
        next = ifd.next_offset;
        ifds.push(ifd);
    }
    Ok(ifds)
}

/// The sizes of the parts of an IFD for one variant.
struct Shape {
    /// Bytes in the entry count.
    count: u64,
    /// Bytes in one entry.
    entry: u64,
    /// Bytes in an entry's value field, and so the most stored inline.
    inline: u64,
    /// Bytes in the next-IFD offset.
    next: u64,
}

impl Shape {
    fn of(variant: TiffVariant) -> Self {
        match variant {
            TiffVariant::Classic => Self {
                count: 2,
                entry: 12,
                inline: 4,
                next: 4,
            },
            TiffVariant::BigTiff => Self {
                count: 8,
                entry: 20,
                inline: 8,
                next: 8,
            },
        }
    }
}

fn read_ifd<S: ByteSource + ?Sized>(
    source: &S,
    header: &Header,
    budget: &Budget,
    index: usize,
    at: u64,
) -> Result<Ifd, FieldglassError> {
    let size = source.size();
    let e = Endian(header.order);
    let shape = Shape::of(header.variant);
    let here = |message: String| parse_error(format!("IFD {index} at offset {at}: {message}"));

    let count_range = inside(at, shape.count, size)
        .ok_or_else(|| here(format!("starts past the end of the {size}-byte file")))?;
    budget.spend(count_range.len, size)?;
    let count_bytes = fetch(source, count_range)?;
    let count = match header.variant {
        TiffVariant::Classic => u64::from(e.u16(&count_bytes)),
        TiffVariant::BigTiff => e.u64(&count_bytes),
    };
    if count > MAX_ENTRIES {
        return Err(here(format!(
            "claims {count} entries, more than the {MAX_ENTRIES} an IFD may hold"
        )));
    }
    // `count <= MAX_ENTRIES`, so neither product can overflow.
    let body_len = count * shape.entry + shape.next;
    let body_range = inside(count_range.start + shape.count, body_len, size).ok_or_else(|| {
        here(format!(
            "{count} entries and the next-IFD offset run past the end of the {size}-byte file"
        ))
    })?;
    budget.spend(body_range.len, size)?;
    let body = fetch(source, body_range)?;

    let mut entries = Vec::with_capacity(count as usize);
    for raw in body[..(count * shape.entry) as usize].chunks_exact(shape.entry as usize) {
        entries.push(read_entry(raw, e, &shape, size).map_err(here)?);
    }
    let next_at = (count * shape.entry) as usize;
    let next_offset = match header.variant {
        TiffVariant::Classic => u64::from(e.u32(&body[next_at..])),
        TiffVariant::BigTiff => e.u64(&body[next_at..]),
    };

    // One batch for every out-of-line value this crate reads.
    let wanted: Vec<ByteRange> = READ_TAGS
        .iter()
        .filter_map(|&t| first(&entries, t))
        .filter_map(|entry| match entry.location {
            ValueLocation::At(range) => Some(range),
            _ => None,
        })
        .collect();
    if !wanted.is_empty() {
        budget.spend(
            wanted.iter().fold(0u64, |n, r| n.saturating_add(r.len)),
            size,
        )?;
        source.prefetch(&wanted)?;
    }
    let values = Values {
        source,
        entries: &entries,
        e,
    };
    build_ifd(&values, index, at, next_offset, size).map_err(|err| match err {
        Problem::Bad(message) => here(message),
        Problem::Source(err) => err,
    })
}

/// The tags whose values are read when the IFD is.
const READ_TAGS: &[u16] = &[
    tag::NEW_SUBFILE_TYPE,
    tag::IMAGE_WIDTH,
    tag::IMAGE_LENGTH,
    tag::BITS_PER_SAMPLE,
    tag::COMPRESSION,
    tag::PHOTOMETRIC_INTERPRETATION,
    tag::STRIP_OFFSETS,
    tag::SAMPLES_PER_PIXEL,
    tag::ROWS_PER_STRIP,
    tag::STRIP_BYTE_COUNTS,
    tag::PLANAR_CONFIGURATION,
    tag::PREDICTOR,
    tag::TILE_WIDTH,
    tag::TILE_LENGTH,
    tag::TILE_OFFSETS,
    tag::TILE_BYTE_COUNTS,
    tag::EXTRA_SAMPLES,
    tag::SAMPLE_FORMAT,
    tag::MODEL_PIXEL_SCALE,
    tag::MODEL_TIEPOINT,
    tag::MODEL_TRANSFORMATION,
    tag::GEO_KEY_DIRECTORY,
    tag::GEO_DOUBLE_PARAMS,
    tag::GEO_ASCII_PARAMS,
    tag::GDAL_METADATA,
    tag::GDAL_NODATA,
];

fn first(entries: &[Entry], tag: u16) -> Option<&Entry> {
    entries.iter().find(|e| e.tag == tag)
}

fn read_entry(raw: &[u8], e: Endian, shape: &Shape, size: u64) -> Result<Entry, String> {
    let tag = e.u16(&raw[0..2]);
    let field_type = FieldType::from_code(e.u16(&raw[2..4]));
    let (count, value) = match shape.count {
        2 => (u64::from(e.u32(&raw[4..8])), &raw[8..12]),
        _ => (e.u64(&raw[4..12]), &raw[12..20]),
    };
    let location = match field_type.size() {
        None => ValueLocation::Unsized,
        Some(width) => {
            let len = width.checked_mul(count).ok_or_else(|| {
                format!("tag {tag} claims {count} values, more bytes than a file can hold")
            })?;
            if len <= shape.inline {
                ValueLocation::Inline(value[..len as usize].to_vec())
            } else {
                let offset = match shape.inline {
                    4 => u64::from(e.u32(value)),
                    _ => e.u64(value),
                };
                ValueLocation::At(inside(offset, len, size).ok_or_else(|| {
                    format!(
                        "tag {tag}'s {len} bytes of values at offset {offset} run past the end \
                         of the {size}-byte file"
                    )
                })?)
            }
        }
    };
    Ok(Entry {
        tag,
        field_type,
        count,
        location,
    })
}

/// Why building an IFD stopped: the file is wrong, or the source failed.
enum Problem {
    Bad(String),
    Source(FieldglassError),
}

impl From<FieldglassError> for Problem {
    fn from(err: FieldglassError) -> Self {
        Self::Source(err)
    }
}

fn bad<T>(message: String) -> Result<T, Problem> {
    Err(Problem::Bad(message))
}

/// Reads the values of one IFD's entries.
struct Values<'a, S: ?Sized> {
    source: &'a S,
    entries: &'a [Entry],
    e: Endian,
}

impl<S: ByteSource + ?Sized> Values<'_, S> {
    fn entry(&self, tag: u16) -> Option<&Entry> {
        first(self.entries, tag)
    }

    fn bytes(&self, entry: &Entry) -> Result<Cow<'_, [u8]>, Problem> {
        Ok(match &entry.location {
            ValueLocation::Inline(bytes) => Cow::Owned(bytes.clone()),
            ValueLocation::At(range) => read_exact(self.source, *range)?,
            ValueLocation::Unsized => {
                return bad(format!(
                    "tag {} has the unknown type {}",
                    entry.tag,
                    entry.field_type.code()
                ));
            }
        })
    }

    /// Every value of an unsigned-integer tag.
    fn unsigned(&self, tag: u16) -> Result<Option<Vec<u64>>, Problem> {
        let Some(entry) = self.entry(tag) else {
            return Ok(None);
        };
        let e = self.e;
        let width = match entry.field_type {
            FieldType::Byte => 1,
            FieldType::Short => 2,
            FieldType::Long | FieldType::Ifd => 4,
            FieldType::Long8 | FieldType::Ifd8 => 8,
            other => {
                return bad(format!(
                    "tag {tag} has type {}, where an unsigned integer is required",
                    other.code()
                ));
            }
        };
        let bytes = self.bytes(entry)?;
        Ok(Some(
            bytes
                .chunks_exact(width)
                .map(|b| match width {
                    1 => u64::from(b[0]),
                    2 => u64::from(e.u16(b)),
                    4 => u64::from(e.u32(b)),
                    _ => e.u64(b),
                })
                .collect(),
        ))
    }

    /// The single value of an unsigned-integer tag; a count other than one
    /// is refused, since which value was meant is not knowable.
    fn one(&self, tag: u16) -> Result<Option<u64>, Problem> {
        match self.unsigned(tag)? {
            None => Ok(None),
            Some(values) if values.len() == 1 => Ok(Some(values[0])),
            Some(values) => bad(format!(
                "tag {tag} holds {} values where one is required",
                values.len()
            )),
        }
    }

    /// A single value that must fit 16 bits.
    fn short(&self, tag: u16, default: u16) -> Result<u16, Problem> {
        match self.one(tag)? {
            None => Ok(default),
            Some(v) => u16::try_from(v)
                .or_else(|_| bad(format!("tag {tag} is {v}, which does not fit 16 bits"))),
        }
    }

    /// Every value of a tag that must fit 16 bits each.
    fn shorts(&self, tag: u16) -> Result<Option<Vec<u16>>, Problem> {
        let Some(values) = self.unsigned(tag)? else {
            return Ok(None);
        };
        values
            .into_iter()
            .map(|v| {
                u16::try_from(v)
                    .or_else(|_| bad(format!("tag {tag} holds {v}, which does not fit 16 bits")))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }

    /// Every value of a numeric tag, as `f64`.
    fn numbers(&self, tag: u16) -> Result<Option<Vec<f64>>, Problem> {
        let Some(entry) = self.entry(tag) else {
            return Ok(None);
        };
        let e = self.e;
        let ft = entry.field_type;
        let width = match ft.size() {
            Some(w) if !matches!(ft, FieldType::Ascii | FieldType::Undefined) => w as usize,
            _ => {
                return bad(format!(
                    "tag {tag} has type {}, where numbers are required",
                    ft.code()
                ));
            }
        };
        let bytes = self.bytes(entry)?;
        Ok(Some(
            bytes
                .chunks_exact(width)
                .map(|b| match ft {
                    FieldType::Byte => f64::from(b[0]),
                    FieldType::SByte => f64::from(b[0] as i8),
                    FieldType::Short => f64::from(e.u16(b)),
                    FieldType::SShort => f64::from(e.u16(b) as i16),
                    FieldType::Long | FieldType::Ifd => f64::from(e.u32(b)),
                    FieldType::SLong => f64::from(e.u32(b) as i32),
                    FieldType::Float => f64::from(f32::from_bits(e.u32(b))),
                    FieldType::Double => f64::from_bits(e.u64(b)),
                    FieldType::Rational => f64::from(e.u32(b)) / f64::from(e.u32(&b[4..])),
                    FieldType::SRational => {
                        f64::from(e.u32(b) as i32) / f64::from(e.u32(&b[4..]) as i32)
                    }
                    FieldType::SLong8 => e.u64(b) as i64 as f64,
                    // Long8, Ifd8.
                    _ => e.u64(b) as f64,
                })
                .collect(),
        ))
    }

    /// A text tag up to its first NUL. Bytes that are not UTF-8 become U+FFFD,
    /// so they show in the text rather than vanishing from it.
    fn text(&self, tag: u16) -> Result<Option<String>, Problem> {
        let Some(entry) = self.entry(tag) else {
            return Ok(None);
        };
        if !matches!(
            entry.field_type,
            FieldType::Ascii | FieldType::Byte | FieldType::Undefined
        ) {
            return bad(format!(
                "tag {tag} has type {}, where text is required",
                entry.field_type.code()
            ));
        }
        let bytes = self.bytes(entry)?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        Ok(Some(String::from_utf8_lossy(&bytes[..end]).into_owned()))
    }
}

fn build_ifd<S: ByteSource + ?Sized>(
    v: &Values<'_, S>,
    index: usize,
    offset: u64,
    next_offset: u64,
    size: u64,
) -> Result<Ifd, Problem> {
    let new_subfile_type = match v.one(tag::NEW_SUBFILE_TYPE)? {
        None => 0,
        Some(n) => {
            u32::try_from(n).or_else(|_| bad(format!("NewSubfileType {n} does not fit 32 bits")))?
        }
    };
    let width = v
        .one(tag::IMAGE_WIDTH)?
        .ok_or_else(|| Problem::Bad("no ImageWidth (256)".to_owned()))?;
    let height = v
        .one(tag::IMAGE_LENGTH)?
        .ok_or_else(|| Problem::Bad("no ImageLength (257)".to_owned()))?;
    if width == 0 || height == 0 {
        return bad(format!("the image is {width} x {height} pixels"));
    }
    let samples_per_pixel = v.short(tag::SAMPLES_PER_PIXEL, 1)?;
    if samples_per_pixel == 0 {
        return bad("SamplesPerPixel is 0".to_owned());
    }
    let planar_configuration = v.short(tag::PLANAR_CONFIGURATION, 1)?;
    if !matches!(planar_configuration, 1 | 2) {
        return bad(format!(
            "PlanarConfiguration is {planar_configuration}; TIFF defines only 1 and 2"
        ));
    }
    let planes = if planar_configuration == 2 {
        u64::from(samples_per_pixel)
    } else {
        1
    };

    let tiled = v.entry(tag::TILE_WIDTH).is_some() || v.entry(tag::TILE_LENGTH).is_some();
    let (layout, across, down, offsets_tag, counts_tag) = if tiled {
        let tile_width = v
            .one(tag::TILE_WIDTH)?
            .ok_or_else(|| Problem::Bad("TileLength without TileWidth".to_owned()))?;
        let tile_length = v
            .one(tag::TILE_LENGTH)?
            .ok_or_else(|| Problem::Bad("TileWidth without TileLength".to_owned()))?;
        if tile_width == 0 || tile_length == 0 {
            return bad(format!("tiles are {tile_width} x {tile_length} pixels"));
        }
        (
            BlockLayout::Tiles {
                width: tile_width,
                length: tile_length,
            },
            width.div_ceil(tile_width),
            height.div_ceil(tile_length),
            tag::TILE_OFFSETS,
            tag::TILE_BYTE_COUNTS,
        )
    } else {
        // Absent means the whole image is one strip (TIFF 6.0 gives the
        // default as 2^32 - 1 rows).
        let rows = v.one(tag::ROWS_PER_STRIP)?.unwrap_or(height);
        if rows == 0 {
            return bad("RowsPerStrip is 0".to_owned());
        }
        let rows_per_strip = rows.min(height);
        (
            BlockLayout::Strips { rows_per_strip },
            1,
            height.div_ceil(rows_per_strip),
            tag::STRIP_OFFSETS,
            tag::STRIP_BYTE_COUNTS,
        )
    };
    let kind = if tiled { "tile" } else { "strip" };
    let offsets = v
        .unsigned(offsets_tag)?
        .ok_or_else(|| Problem::Bad(format!("no {kind} offsets (tag {offsets_tag})")))?;
    let byte_counts = v
        .unsigned(counts_tag)?
        .ok_or_else(|| Problem::Bad(format!("no {kind} byte counts (tag {counts_tag})")))?;
    // Checked: a width of 2^32 - 1 in one-pixel tiles is a product a hostile
    // file can ask for. The comparison below then bounds it by the arrays the
    // file actually holds, so nothing is ever allocated from it.
    let blocks_needed = across
        .checked_mul(down)
        .and_then(|n| n.checked_mul(planes))
        .ok_or_else(|| {
            Problem::Bad(format!(
                "{across} x {down} {kind}s in {planes} planes overflow a 64-bit count"
            ))
        })?;
    for (name, have) in [
        ("offsets", offsets.len()),
        ("byte counts", byte_counts.len()),
    ] {
        if (have as u64) < blocks_needed {
            return bad(format!(
                "{have} {kind} {name} for the {blocks_needed} {kind}s the image needs"
            ));
        }
    }
    // `blocks_needed <= offsets.len()`, so it fits `usize`.
    for i in 0..blocks_needed as usize {
        let (start, len) = (offsets[i], byte_counts[i]);
        if start != 0 && len != 0 && inside(start, len, size).is_none() {
            return bad(format!(
                "{kind} {i} is {len} bytes at offset {start}, past the end of the {size}-byte file"
            ));
        }
    }

    let geo = GeoTags {
        model_pixel_scale: v.numbers(tag::MODEL_PIXEL_SCALE)?,
        model_tiepoint: v.numbers(tag::MODEL_TIEPOINT)?,
        model_transformation: v.numbers(tag::MODEL_TRANSFORMATION)?,
        key_directory: v.shorts(tag::GEO_KEY_DIRECTORY)?,
        double_params: v.numbers(tag::GEO_DOUBLE_PARAMS)?,
        ascii_params: v.text(tag::GEO_ASCII_PARAMS)?,
    };

    Ok(Ifd {
        index,
        offset,
        next_offset,
        entries: v.entries.to_vec(),
        new_subfile_type,
        width,
        height,
        samples_per_pixel,
        bits_per_sample: v.shorts(tag::BITS_PER_SAMPLE)?.unwrap_or_else(|| vec![1]),
        sample_format: v.shorts(tag::SAMPLE_FORMAT)?.unwrap_or_else(|| vec![1]),
        compression: v.short(tag::COMPRESSION, 1)?,
        photometric: match v.one(tag::PHOTOMETRIC_INTERPRETATION)? {
            None => None,
            Some(p) => Some(u16::try_from(p).or_else(|_| {
                bad(format!(
                    "PhotometricInterpretation {p} does not fit 16 bits"
                ))
            })?),
        },
        planar_configuration,
        predictor: v.short(tag::PREDICTOR, 1)?,
        extra_samples: v.shorts(tag::EXTRA_SAMPLES)?.unwrap_or_default(),
        blocks: Blocks {
            layout,
            across,
            down,
            planes,
            offsets,
            byte_counts,
        },
        geo,
        gdal_nodata: v.text(tag::GDAL_NODATA)?,
        gdal_metadata: v.text(tag::GDAL_METADATA)?,
    })
}
