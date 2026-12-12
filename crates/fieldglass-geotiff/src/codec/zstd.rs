//! ZSTD (compression 50000): one zstd frame (RFC 8878) per block, as libtiff's
//! `tif_zstd.c` writes it.
//!
//! Adapted from `fieldglass-zarr`'s `zstd::decompress_into`, with two
//! ceilings, because a frame asks for memory two ways: the window, sized
//! from the frame header before any output exists, and the output, held to
//! the block.
//!
//! The window ceiling is not scaled to the block, as the Zarr crate's is.
//! libtiff compresses each block as a stream with no pledged size, so the
//! frame states the window of its compression level whatever the block
//! holds: at `ZSTD_LEVEL` 20 to 22, the COG driver's `LEVEL=22` among them,
//! GDAL writes 32 MiB and 128 MiB windows for tiles of a few KiB. libzstd,
//! and so GDAL, accepts any window up to 128 MiB (`ZSTD_WINDOWLOG_LIMIT_DEFAULT`,
//! 27), so this reader does too.
//!
//! The cost is memory: `ruzstd` allocates the window up front, so decoding
//! one such block holds up to about 128 MiB however small it is, beside the
//! block itself. The output still stops at the block.

use fieldglass_core::FieldglassError;
use fieldglass_core::output_limits;
use ruzstd::decoding::errors::FrameDecoderError;

/// The largest window a frame may ask for: libzstd's default limit, 2^27
/// bytes. Ours rather than `ruzstd`'s default, so a version bump can't widen
/// it.
const MAX_WINDOW: u64 = 1 << 27;

/// Decompress one zstd frame to at most `limit` bytes.
pub(super) fn decompress(data: &[u8], limit: usize) -> Result<Vec<u8>, FieldglassError> {
    let decoder = ruzstd::decoding::StreamingDecoder::new_with_max_window_size(data, MAX_WINDOW)
        .map_err(|e| match e {
            FrameDecoderError::WindowSizeTooBig { requested, .. } => {
                // A single-segment frame's window is its whole content, so
                // one past the limit decodes past the block.
                if output_limits::zstd_single_segment(data)
                    && requested > u64::try_from(limit).unwrap_or(u64::MAX)
                {
                    super::past_limit("ZSTD", limit)
                } else {
                    FieldglassError::UnsupportedSection(format!(
                        "TIFF: a ZSTD block asks to keep {} MiB of history while it decodes, \
                         more than the {} MiB libzstd (and so GDAL) accepts by default",
                        requested.div_ceil(1 << 20),
                        MAX_WINDOW >> 20
                    ))
                }
            }
            e => FieldglassError::Parse(format!("TIFF: a ZSTD block's frame header: {e}")),
        })?;
    let hint = limit.min(output_limits::unzstd_bound(data.len()));
    output_limits::read_to_end_within(decoder, hint, limit)
        .map_err(|e| FieldglassError::Parse(format!("TIFF: a ZSTD block is corrupt: {e}")))?
        .ok_or_else(|| super::past_limit("ZSTD", limit))
}
