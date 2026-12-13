//! Reading a mask IFD (#1980): which cells of a region its samples leave
//! valid, as GDAL reads an internal mask band.
//!
//! A mask IFD is what [`Image::mask`](crate::Image::mask) names: one sample
//! per pixel, or as many as its image, of at most 8 bits. GDAL writes one
//! bit, `PhotometricInterpretation` 4, compressed as the image is. A cell is
//! valid where its sample is not 0, as GDAL's mask band reads it (0 is
//! masked, anything else 255).
//!
//! This is crate-private: what the array source needs from a mask, not a
//! decode surface of its own.

use std::ops::Range;

use fieldglass_core::array::{ArrayError, MAX_PLANNED_CHUNKS};
use fieldglass_core::bytes::read_exact;
use fieldglass_core::{ByteRange, ByteSource, FieldglassError};

use crate::codec::{self, Codec};
use crate::{Block, BlockLayout, Ifd, MAX_BLOCK_BYTES};

fn unsupported(message: String) -> FieldglassError {
    FieldglassError::UnsupportedSection(format!("TIFF: mask: {message}"))
}

fn malformed(message: String) -> FieldglassError {
    FieldglassError::Parse(format!("TIFF: mask: {message}"))
}

/// Whether each cell of `rows` × `columns` is valid under `mask`, row by
/// row: `true` where the sample is not 0.
///
/// `sample` is the image sample the mask is read for: a mask of one sample
/// serves every sample, and one of as many samples as its image gives
/// sample `n` the mask's sample `n`, as GDAL gives band `n` the mask band
/// `n`.
///
/// A block the file never wrote reads as 0, masked: GDAL fills an unwritten
/// block of a band without no-data with 0, and an all-masked block is the
/// one a sparse writer leaves out.
///
/// # Errors
///
/// [`FieldglassError::UnsupportedSection`] for a mask this does not read (a
/// compression the crate does not decode, or a predictor on samples under
/// 8 bits), [`FieldglassError::Parse`] for one that is damaged or ends
/// short, and [`ArrayError::RegionTooLarge`] for a region that touches more
/// than [`MAX_PLANNED_CHUNKS`] of its blocks; each located at the mask's
/// IFD. Whatever `source` returns.
pub(crate) fn valid_cells<S: ByteSource + ?Sized>(
    mask: &Ifd,
    source: &S,
    sample: u64,
    rows: &Range<u64>,
    columns: &Range<u64>,
) -> Result<Vec<bool>, FieldglassError> {
    read(mask, source, sample, rows, columns).map_err(|e| mask.locate(e))
}

fn read<S: ByteSource + ?Sized>(
    mask: &Ifd,
    source: &S,
    sample: u64,
    rows: &Range<u64>,
    columns: &Range<u64>,
) -> Result<Vec<bool>, FieldglassError> {
    let bits = u64::from(mask.bits_per_sample().first().copied().unwrap_or(1));
    if !(1..=8).contains(&bits) {
        return Err(unsupported(format!("samples of {bits} bits are not read")));
    }
    let samples = u64::from(mask.samples_per_pixel()).max(1);
    let sample = if samples == 1 { 0 } else { sample };
    if sample >= samples {
        return Err(malformed(format!(
            "it holds {samples} samples per pixel, none for sample {sample}"
        )));
    }
    let planar = mask.planar_configuration() == 2 && samples > 1;
    let per_pixel = if planar { 1 } else { samples };
    let in_pixel = if planar { 0 } else { sample };
    let codec = Codec::from_code(mask.compression())
        .ok_or_else(|| unsupported(format!("compression {} is not decoded", mask.compression())))?;
    let predictor = mask.predictor();
    match predictor {
        1 => {}
        2 if bits == 8 => {}
        p => {
            return Err(unsupported(format!(
                "predictor {p} on {bits}-bit samples is not read"
            )));
        }
    }
    let blocks = mask.blocks();
    let (block_rows, block_columns, tiled) = match blocks.layout() {
        BlockLayout::Strips { rows_per_strip } => (rows_per_strip, mask.width(), false),
        BlockLayout::Tiles { width, length } => (length, width, true),
    };
    if block_rows == 0 || block_columns == 0 {
        return Err(malformed("a block has no rows or no columns".to_owned()));
    }
    // Each row of a block starts on a byte (TIFF 6.0, section 6).
    let row_bytes = (block_columns * per_pixel * bits).div_ceil(8);
    let full = row_bytes
        .checked_mul(block_rows)
        .filter(|&n| n <= MAX_BLOCK_BYTES)
        .ok_or_else(|| unsupported(format!("a block is larger than {MAX_BLOCK_BYTES} bytes")))?;
    let (height, width) = (mask.height(), mask.width());
    if rows.end > height
        || columns.end > width
        || rows.start > rows.end
        || columns.start > columns.end
    {
        return Err(malformed(format!(
            "rows {rows:?} and columns {columns:?} are not inside its {height} x {width}"
        )));
    }
    let n_rows = rows.end - rows.start;
    let n_columns = columns.end - columns.start;
    let mut out = vec![false; usize::try_from(n_rows * n_columns).unwrap_or(usize::MAX)];
    if out.is_empty() {
        return Ok(out);
    }
    let plane = if planar { sample } else { 0 };
    let down = (rows.start / block_rows)..(rows.end - 1) / block_rows + 1;
    let across = (columns.start / block_columns)..(columns.end - 1) / block_columns + 1;
    // A mask of small blocks under a region the image reads in few: the
    // same limit as any region read.
    let touched = (down.end - down.start).saturating_mul(across.end - across.start);
    if touched > MAX_PLANNED_CHUNKS {
        return Err(ArrayError::RegionTooLarge {
            limit: MAX_PLANNED_CHUNKS,
        }
        .into());
    }

    // Every stored block the region touches, announced in one batch.
    let mut jobs = Vec::new();
    for block_row in down {
        for block_column in across.clone() {
            let index = (plane * blocks.down() + block_row) * blocks.across() + block_column;
            let index = usize::try_from(index).unwrap_or(usize::MAX);
            let top = block_row * block_rows;
            let left = block_column * block_columns;
            let held_rows = block_rows.min(height - top);
            // An uncompressed strip holds only its own rows; a tile, all.
            let needed = if tiled { full } else { row_bytes * held_rows };
            let range = match blocks.get(index) {
                Some(Block::At(range)) => Some(range),
                Some(Block::Sparse) => None,
                None => return Err(malformed(format!("block {index} is past the last"))),
            };
            jobs.push((index, top, left, needed, range));
        }
    }
    let wanted: Vec<ByteRange> = jobs.iter().filter_map(|job| job.4).collect();
    if !wanted.is_empty() {
        source.prefetch(&wanted)?;
    }
    for (index, top, left, needed, range) in jobs {
        let Some(range) = range else {
            // Unwritten: 0, masked, as `out` already holds.
            continue;
        };
        let stored = read_exact(source, range)?;
        let mut raw = if codec == Codec::None {
            stored.into_owned()
        } else {
            codec::decompress(codec, &stored, usize::try_from(full).unwrap_or(usize::MAX))?
        };
        let needed = usize::try_from(needed).unwrap_or(usize::MAX);
        if raw.len() < needed {
            return Err(malformed(format!(
                "block {index} holds {} bytes, short of the {needed} its rows take",
                raw.len()
            )));
        }
        let row_len = usize::try_from(row_bytes).unwrap_or(usize::MAX);
        if predictor == 2 {
            let stride = usize::try_from(per_pixel).unwrap_or(usize::MAX);
            for row in raw[..needed].chunks_exact_mut(row_len) {
                for i in stride..row.len() {
                    row[i] = row[i].wrapping_add(row[i - stride]);
                }
            }
        }
        let cell_rows = rows.start.max(top)..rows.end.min(top + block_rows);
        let cell_columns = columns.start.max(left)..columns.end.min(left + block_columns);
        for r in cell_rows {
            let row_start = (r - top) * row_bytes * 8;
            for c in cell_columns.clone() {
                let bit = row_start + ((c - left) * per_pixel + in_pixel) * bits;
                let byte = raw[usize::try_from(bit / 8).unwrap_or(usize::MAX)];
                let shift = 8 - bits - bit % 8;
                let value = (u64::from(byte) >> shift) & ((1 << bits) - 1);
                let at = (r - rows.start) * n_columns + (c - columns.start);
                out[usize::try_from(at).unwrap_or(usize::MAX)] = value != 0;
            }
        }
    }
    Ok(out)
}
