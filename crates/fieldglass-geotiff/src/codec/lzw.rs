//! LZW (compression 5), as TIFF 6.0 section 13 defines it and libtiff writes
//! it: codes most significant bit first, 9 to 12 bits wide, widening one code
//! before the table needs it (the "early change" TIFF readers must follow).
//! `weezl`'s TIFF mode decodes exactly that.
//!
//! libtiff before 5.0 wrote a different LZW, least significant bit first and
//! widening late; libtiff still reads it, and tells it apart by its first two
//! bytes. No current writer produces it, and this crate refuses it by name
//! rather than decode it as the new kind into noise.

use fieldglass_core::FieldglassError;
use fieldglass_core::output_limits;
use weezl::decode::Configuration;
use weezl::{BitOrder, LzwStatus};

/// The most one code can stand for: a string as long as the table, 4,096
/// entries. With the narrowest code, 9 bits, that bounds what `input_len`
/// bytes decode to.
fn lzw_bound(input_len: usize) -> usize {
    (input_len.saturating_mul(8) / 9)
        .saturating_add(1)
        .saturating_mul(4096)
}

/// Decode one LZW block to at most `limit` bytes.
///
/// A stream may end without its end-of-information code, as libtiff allows:
/// the caller then checks the output against what the block needs.
pub(super) fn decode(data: &[u8], limit: usize) -> Result<Vec<u8>, FieldglassError> {
    // libtiff's test for the old kind (`LZWPreDecode` in `tif_lzw.c`): a new
    // stream starts with a 9-bit clear code, 256, so its first byte is 0x80.
    if data.len() >= 2 && data[0] == 0 && data[1] & 1 != 0 {
        return Err(FieldglassError::UnsupportedSection(
            "TIFF: this block is the LZW libtiff wrote before version 5.0 (least \
             significant bit first), which this crate does not decode"
                .to_owned(),
        ));
    }
    let mut decoder = Configuration::with_tiff_size_switch(BitOrder::Msb, 8).build();
    let hint = limit.min(lzw_bound(data.len()));
    let mut out = Vec::new();
    output_limits::grow_toward(&mut out, hint, limit);
    let mut input = data;
    let mut written = 0;
    loop {
        if written == out.len() && !output_limits::grow_toward(&mut out, hint, limit) {
            return if produces_more(&mut decoder, input)? {
                Err(super::past_limit("LZW", limit))
            } else {
                Ok(out)
            };
        }
        let step = decoder.decode_bytes(input, &mut out[written..]);
        input = input.get(step.consumed_in..).unwrap_or_default();
        written += step.consumed_out;
        match step.status {
            Ok(LzwStatus::Done | LzwStatus::NoProgress) => {
                out.truncate(written);
                return Ok(out);
            }
            Ok(LzwStatus::Ok) => {}
            Err(e) => return Err(corrupt(e)),
        }
    }
}

/// Whether the rest of the stream decodes to at least one more byte.
fn produces_more(
    decoder: &mut weezl::decode::Decoder,
    mut input: &[u8],
) -> Result<bool, FieldglassError> {
    let mut probe = [0u8; 1];
    loop {
        let step = decoder.decode_bytes(input, &mut probe);
        if step.consumed_out > 0 {
            return Ok(true);
        }
        match step.status {
            Ok(LzwStatus::Done | LzwStatus::NoProgress) => return Ok(false),
            // A code that adds no output, such as a clear code.
            Ok(LzwStatus::Ok) if step.consumed_in > 0 => {
                input = input.get(step.consumed_in..).unwrap_or_default();
            }
            Ok(LzwStatus::Ok) => return Ok(false),
            Err(e) => return Err(corrupt(e)),
        }
    }
}

fn corrupt(e: weezl::LzwError) -> FieldglassError {
    FieldglassError::Parse(format!("TIFF: an LZW block is corrupt: {e}"))
}
