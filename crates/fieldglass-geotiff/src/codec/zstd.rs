//! ZSTD (compression 50000): one zstd frame (RFC 8878) per block, as libtiff's
//! `tif_zstd.c` writes it.
//!
//! `fieldglass-zarr`'s `zstd::decompress_into`, copied: two ceilings, because
//! a frame asks for memory two ways. The window is sized from the frame
//! header before any output exists, so it is held to
//! [`output_limits::zstd_window_limit`] of the block; the output is held to
//! the block itself.

use fieldglass_core::FieldglassError;
use fieldglass_core::array::ArrayError;
use fieldglass_core::output_limits;
use ruzstd::decoding::errors::FrameDecoderError;

/// The largest window any frame may ask for, whatever the block: the Zarr
/// crate's bound, ours rather than `ruzstd`'s 128 MiB default, so a version
/// bump can't widen it.
const MAX_WINDOW: u64 = 64 << 20;

/// Decompress one zstd frame to at most `limit` bytes.
pub(super) fn decompress(data: &[u8], limit: usize) -> Result<Vec<u8>, FieldglassError> {
    let window = output_limits::zstd_window_limit(limit, MAX_WINDOW);
    let decoder = ruzstd::decoding::StreamingDecoder::new_with_max_window_size(data, window)
        .map_err(|e| match e {
            FrameDecoderError::WindowSizeTooBig { requested, .. } => {
                // A single-segment frame's window is its whole content, so
                // one past the limit decodes past the block.
                if output_limits::zstd_single_segment(data)
                    && requested > u64::try_from(limit).unwrap_or(u64::MAX)
                {
                    super::past_limit("ZSTD", limit)
                } else {
                    ArrayError::WindowTooLarge {
                        codec: "zstd",
                        window: requested,
                        limit: window,
                    }
                    .into()
                }
            }
            e => FieldglassError::Parse(format!("TIFF: a ZSTD block's frame header: {e}")),
        })?;
    let hint = limit.min(output_limits::unzstd_bound(data.len()));
    output_limits::read_to_end_within(decoder, hint, limit)
        .map_err(|e| FieldglassError::Parse(format!("TIFF: a ZSTD block is corrupt: {e}")))?
        .ok_or_else(|| super::past_limit("ZSTD", limit))
}
