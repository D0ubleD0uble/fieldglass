//! CRC-32, the checksum a ZIP archive stores for each entry (#2066).
//!
//! The ISO 3309 / ITU-T V.42 CRC of zlib, PNG and gzip, in its reflected form:
//! APPNOTE 4.4.7 names "the magic number 0xdebb20e3", which is this CRC's
//! residue. Not the CRC-32C of the Zarr v3 `crc32c` codec (`crc32c.rs`),
//! whose polynomial is a different one.

/// Reflected CRC-32 generator (`0x04C11DB7` reversed).
const POLY: u32 = 0xEDB8_8320;

/// One step of the remainder for every byte value, built from [`POLY`] at
/// compile time, so the polynomial is written down once. A table rather than
/// `crc32c.rs`'s bitwise loop because this one runs over whole chunks.
const TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut crc = byte as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ POLY
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[byte] = crc;
        byte += 1;
    }
    table
};

/// The CRC-32 of a buffer.
#[must_use]
pub(crate) fn checksum(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc = (crc >> 8) ^ TABLE[usize::from((crc as u8) ^ byte)];
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The published check values: `"123456789"` is the catalog's check
    /// vector, and the rest are what zlib's `crc32` gives.
    #[test]
    fn matches_the_published_check_values() {
        assert_eq!(checksum(b""), 0);
        assert_eq!(checksum(b"123456789"), 0xCBF4_3926);
        assert_eq!(checksum(b"a"), 0xE8B7_BE43);
        assert_eq!(
            checksum(b"The quick brown fox jumps over the lazy dog"),
            0x414F_A339
        );
    }
}
