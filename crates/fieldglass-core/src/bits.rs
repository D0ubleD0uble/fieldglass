//! A bit reader that reads values of any bit width from packed bytes, and
//! functions that help decode specific byte formats.
//!
//! GRIB packs most of its values at a bit width the file chooses, back to back
//! with no padding, most significant bit first. [`BitReader`] reads them. Each
//! [`read_bits`](BitReader::read_bits) call takes the next 0 to 32 bits as an
//! unsigned number, and [`align_to_byte`](BitReader::align_to_byte) skips to
//! the start of the next byte.
//!
//! The bit reader carries a machine-checked proof, made with the Verus
//! verifier. For any input, a read either returns exactly the bits asked for
//! and moves past them, or fails and leaves the position where it was. It
//! never reads past the end of the buffer, overflows or panics.
//!
//! The functions read number formats the binary weather formats use:
//!
//! - [`sign_magnitude_i16`] and [`sign_magnitude_to_i64`] read signed
//!   integers stored as a sign bit plus a size, rather than in two's
//!   complement. GRIB stores its scale factors this way.
//! - [`ibm_float_to_f64`] reads IBM's 32-bit floating-point format, which
//!   GRIB1 uses for reference values.
//! - [`bits_to_bytes`] works out how many bytes a run of packed values takes,
//!   or `None` if that overflows.
//! - [`half_to_f32`] and [`half_to_f64`] read an IEEE 754 half-precision
//!   (binary16) float from its bits, and [`f64_to_half`] rounds a double to
//!   one. HDF5 (`f2`) and GeoTIFF (Float16) store them.

// The bit reader is a verified kernel (#771), so it sits in a file of its own
// that the verification crate includes; see `docs/verification.md`.
mod reader;

pub use reader::BitReader;

/// 16-bit sign-magnitude integer used by GRIB for binary scale factors.
/// High bit is sign, low 15 bits are magnitude. Negative zero collapses
/// to `0` (the wire encoding is well-defined; the value isn't).
pub fn sign_magnitude_i16(raw: u16) -> i16 {
    let magnitude = (raw & 0x7FFF) as i16;
    if raw & 0x8000 != 0 {
        -magnitude
    } else {
        magnitude
    }
}

/// Sign-magnitude to signed integer for arbitrary widths up to 32 bits.
/// The high bit of the `width`-bit field is the sign; the lower `width-1`
/// bits are the magnitude. `width == 0` returns 0.
pub fn sign_magnitude_to_i64(raw: u32, width: u8) -> i64 {
    if width == 0 {
        return 0;
    }
    let sign_bit = 1u32 << (width - 1);
    let mag_mask = sign_bit - 1;
    let mag = (raw & mag_mask) as i64;
    if raw & sign_bit != 0 { -mag } else { mag }
}

/// Bytes needed to hold `count * bits_per_value` bits, rounded up. Returns
/// `None` on `usize` overflow so callers can build a parse error with the
/// field name they have on hand.
pub fn bits_to_bytes(count: usize, bits_per_value: usize) -> Option<usize> {
    count
        .checked_mul(bits_per_value)
        .map(|bits| bits.div_ceil(8))
}

/// IBM System/360 single-precision float → `f64`.
/// Layout: sign (1) | characteristic (7, excess-64) | fraction (24), base 16.
pub fn ibm_float_to_f64(raw: u32) -> f64 {
    if raw == 0 {
        return 0.0;
    }
    let sign = if raw & 0x8000_0000 != 0 { -1.0 } else { 1.0 };
    let characteristic = ((raw >> 24) & 0x7F) as i32;
    let fraction = (raw & 0x00FF_FFFF) as f64 / (1u32 << 24) as f64;
    sign * fraction * 16f64.powi(characteristic - 64)
}

/// IEEE 754 half precision (binary16) to `f32`, from its 16 bits.
///
/// Layout: sign (1) | exponent (5, bias 15) | fraction (10). Every half is a
/// float, so this is exact: zeros keep their sign, subnormals (exponent 0)
/// become the normal floats they equal, infinities stay infinite, and a NaN
/// stays a NaN with its sign and its fraction bits, the quiet bit among them,
/// moved to the top of the float's fraction.
#[must_use]
pub fn half_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exponent = u32::from((bits >> 10) & 0x1f);
    let fraction = u32::from(bits & 0x03ff);
    let magnitude = match exponent {
        0 if fraction == 0 => 0,
        // Subnormal, fraction x 2^-24: with its leading one at bit `top`, it
        // is 2^(top - 24) times 1.(the bits below), a normal float.
        0 => {
            let top = 31 - fraction.leading_zeros();
            ((top + 127 - 24) << 23) | ((fraction << (23 - top)) & 0x007f_ffff)
        }
        0x1f => 0x7f80_0000 | (fraction << 13),
        _ => ((exponent + 127 - 15) << 23) | (fraction << 13),
    };
    f32::from_bits(sign | magnitude)
}

/// IEEE 754 half precision (binary16) to `f64`, from its 16 bits: exact, as
/// [`half_to_f32`] is.
#[must_use]
pub fn half_to_f64(bits: u16) -> f64 {
    f64::from(half_to_f32(bits))
}

/// A double rounded to IEEE 754 half precision (binary16), as its 16 bits.
///
/// Rounds to nearest, ties to even, the IEEE 754 default. Past the largest
/// half (65504) a value rounds to infinity from 65520 up and to 65504 below
/// that. Below the smallest subnormal (2^-24) it rounds to a zero of its sign
/// at half of that and under. Infinities stay infinite, and a NaN becomes a
/// quiet NaN of its sign that keeps the top of its payload.
#[must_use]
pub fn f64_to_half(value: f64) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 48) & 0x8000) as u16;
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1 << 52) - 1);
    if exponent == 0x7ff {
        return if fraction == 0 {
            sign | 0x7c00
        } else {
            sign | 0x7e00 | ((fraction >> 42) as u16 & 0x03ff)
        };
    }
    // Zero, or a double subnormal: far under half the smallest half.
    if exponent == 0 {
        return sign;
    }
    let unbiased = exponent - 1023;
    if unbiased > 15 {
        return sign | 0x7c00;
    }
    let significand = fraction | (1 << 52);
    // How far the 53-bit significand moves right to put its last kept bit at
    // the half's last fraction bit: 42 for a normal half, more for a
    // subnormal one, whose unit is 2^-24.
    let shift = if unbiased >= -14 {
        42
    } else {
        (28 - unbiased) as u32
    };
    if shift > 53 {
        return sign;
    }
    let kept = significand >> shift;
    let rest = significand & ((1 << shift) - 1);
    let halfway = 1u64 << (shift - 1);
    let round_up = rest > halfway || (rest == halfway && kept & 1 == 1);
    // A normal `kept` holds the implicit one at bit 10, which adds one to the
    // exponent field above it, so the field is written as `unbiased + 14`. A
    // carry out of the fraction when rounding up moves into the exponent the
    // same way, which is how 65520 becomes infinity and a subnormal becomes
    // the smallest normal.
    let base = if unbiased >= -14 {
        (((unbiased + 14) as u64) << 10) + kept
    } else {
        kept
    };
    sign | (base + u64::from(round_up)) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// IBM single precision has no NaN or infinity: every bit pattern is a
    /// number, at most 16^63 in magnitude, so a GRIB1 float field is always
    /// finite and needs no check a GRIB2 IEEE one does (#823). Every
    /// characteristic with the largest and smallest fractions, both signs.
    #[test]
    fn every_ibm_float_is_finite() {
        for sign in [0u32, 0x8000_0000] {
            for characteristic in 0u32..128 {
                for fraction in [0x00_0001, 0x10_0000, 0x80_0000, 0xFF_FFFF] {
                    let raw = sign | characteristic << 24 | fraction;
                    let v = ibm_float_to_f64(raw);
                    assert!(v.is_finite(), "{raw:#010x} -> {v}");
                }
            }
        }
        assert!(ibm_float_to_f64(0x7FFF_FFFF) > 7.2e75);
    }

    /// A half's value worked out from the IEEE 754 definition with
    /// arithmetic rather than bits: (-1)^s x fraction x 2^-24 for exponent 0,
    /// (-1)^s x (1024 + fraction) x 2^(e - 25) otherwise. `None` for the
    /// infinities and NaNs (exponent 31), checked on their own.
    fn half_by_definition(bits: u16) -> Option<f64> {
        let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
        let exponent = i32::from((bits >> 10) & 0x1f);
        let fraction = f64::from(bits & 0x03ff);
        match exponent {
            31 => None,
            0 => Some(sign * fraction * 2f64.powi(-24)),
            e => Some(sign * (1024.0 + fraction) * 2f64.powi(e - 25)),
        }
    }

    /// Every one of the 65536 halves reads as the definition says, sign of
    /// zero included; exponent 31 is an infinity with a zero fraction and a
    /// NaN otherwise, keeping its sign and fraction bits.
    #[test]
    fn every_half_reads_as_ieee_defines_it() {
        for bits in 0..=u16::MAX {
            let got = half_to_f64(bits);
            assert_eq!(f64::from(half_to_f32(bits)).to_bits(), got.to_bits());
            match half_by_definition(bits) {
                Some(want) => {
                    assert_eq!(got.to_bits(), want.to_bits(), "{bits:#06x}");
                }
                None if bits & 0x03ff == 0 => {
                    assert!(got.is_infinite(), "{bits:#06x}");
                    assert_eq!(got.is_sign_negative(), bits & 0x8000 != 0);
                }
                None => {
                    assert!(got.is_nan(), "{bits:#06x}");
                    let f = half_to_f32(bits).to_bits();
                    assert_eq!(f >> 31, u32::from(bits >> 15), "{bits:#06x} sign");
                    assert_eq!((f >> 13) & 0x03ff, u32::from(bits & 0x03ff), "{bits:#06x}");
                }
            }
        }
    }

    /// The landmarks, by value, so a reader of the test sees them.
    #[test]
    fn half_landmarks() {
        assert_eq!(half_to_f64(0x3c00), 1.0);
        assert_eq!(half_to_f64(0xc000), -2.0);
        assert_eq!(half_to_f64(0x7bff), 65504.0);
        assert_eq!(half_to_f64(0x0400), 2f64.powi(-14));
        assert_eq!(half_to_f64(0x0001), 2f64.powi(-24));
        assert_eq!(half_to_f64(0x03ff), 1023.0 * 2f64.powi(-24));
        assert_eq!(half_to_f64(0x8001), -(2f64.powi(-24)));
        assert!(half_to_f64(0x8000).is_sign_negative());
        assert_eq!(half_to_f64(0x7c00), f64::INFINITY);
        assert_eq!(half_to_f64(0xfc00), f64::NEG_INFINITY);
        assert!(half_to_f64(0x7e00).is_nan());
        assert!(half_to_f64(0x7c01).is_nan());
        // -9999 is no half: the nearest is -10000, 8 apart from its neighbors.
        assert_eq!(f64_to_half(-9999.0), 0xf0e2);
        assert_eq!(half_to_f64(0xf0e2), -10000.0);
    }

    /// Every finite half survives the trip through a double and back, and
    /// every point between two neighbors rounds to the nearer one, a tie to
    /// the one whose last bit is 0, as IEEE 754's default rounding says.
    #[test]
    fn f64_to_half_rounds_to_nearest_even() {
        for bits in 0..0x7c00u16 {
            for sign in [0, 0x8000] {
                let h = bits | sign;
                assert_eq!(f64_to_half(half_to_f64(h)), h, "{h:#06x}");
            }
            let low = half_to_f64(bits);
            // The next half up; past 65504 that is where 2^16 would be.
            let high = if bits == 0x7bff {
                65536.0
            } else {
                half_to_f64(bits + 1)
            };
            let up = if bits == 0x7bff { 0x7c00 } else { bits + 1 };
            let middle = (low + high) / 2.0;
            let even = if bits & 1 == 0 { bits } else { up };
            assert_eq!(f64_to_half(middle), even, "tie above {bits:#06x}");
            assert_eq!(
                f64_to_half(-middle),
                even | 0x8000,
                "-tie above {bits:#06x}"
            );
            let below = f64::from_bits(middle.to_bits() - 1);
            let above = f64::from_bits(middle.to_bits() + 1);
            assert_eq!(f64_to_half(below), bits, "below the tie above {bits:#06x}");
            assert_eq!(f64_to_half(above), up, "above the tie above {bits:#06x}");
        }
    }

    #[test]
    fn f64_to_half_edges() {
        assert_eq!(f64_to_half(0.0), 0x0000);
        assert_eq!(f64_to_half(-0.0), 0x8000);
        assert_eq!(f64_to_half(65519.0), 0x7bff);
        assert_eq!(f64_to_half(65520.0), 0x7c00);
        assert_eq!(f64_to_half(-1e300), 0xfc00);
        assert_eq!(f64_to_half(f64::INFINITY), 0x7c00);
        assert_eq!(f64_to_half(f64::NEG_INFINITY), 0xfc00);
        // Half the smallest subnormal is a tie with zero, which is even.
        assert_eq!(f64_to_half(2f64.powi(-25)), 0x0000);
        assert_eq!(f64_to_half(2f64.powi(-25) * 1.000_001), 0x0001);
        assert_eq!(f64_to_half(-(2f64.powi(-26))), 0x8000);
        assert_eq!(f64_to_half(f64::MIN_POSITIVE / 4.0), 0x0000);
        assert_eq!(f64_to_half(0.1), 0x2e66);
        let nan = f64_to_half(f64::NAN);
        assert!(half_to_f64(nan).is_nan());
        assert_eq!(nan & 0x0200, 0x0200, "quiet");
        assert_eq!(f64_to_half(-f64::NAN) & 0x8000, 0x8000);
    }

    #[test]
    fn ibm_float_zero() {
        assert_eq!(ibm_float_to_f64(0x0000_0000), 0.0);
    }

    #[test]
    fn ibm_float_one_half() {
        // 0.5 = 0x40 80 00 00: char=64 → exp 0, fraction = 0x800000/2^24 = 0.5.
        assert!((ibm_float_to_f64(0x4080_0000) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn ibm_float_negative_one_half() {
        assert!((ibm_float_to_f64(0xC080_0000) + 0.5).abs() < 1e-12);
    }

    #[test]
    fn ibm_float_one() {
        // 1.0 = 0x41 10 00 00: char=65 → exp 1, fraction = 0x100000/2^24 = 1/16, *16 = 1.0.
        assert!((ibm_float_to_f64(0x4110_0000) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn sign_magnitude_positive() {
        assert_eq!(sign_magnitude_i16(0x0005), 5);
    }

    #[test]
    fn sign_magnitude_negative() {
        assert_eq!(sign_magnitude_i16(0x8005), -5);
    }

    #[test]
    fn sign_magnitude_zero_signed() {
        // Negative zero is well-defined in sign-magnitude; we collapse it to 0.
        assert_eq!(sign_magnitude_i16(0x8000), 0);
    }

    #[test]
    fn sign_magnitude_i64_basic() {
        assert_eq!(sign_magnitude_to_i64(0b0_0101, 5), 5);
        assert_eq!(sign_magnitude_to_i64(0b1_0101, 5), -5);
        assert_eq!(sign_magnitude_to_i64((1 << 20) | 7, 21), -7);
        assert_eq!(sign_magnitude_to_i64(0, 0), 0);
    }

    #[test]
    fn bits_to_bytes_rounds_up() {
        assert_eq!(bits_to_bytes(1, 1), Some(1));
        assert_eq!(bits_to_bytes(8, 1), Some(1));
        assert_eq!(bits_to_bytes(9, 1), Some(2));
        assert_eq!(bits_to_bytes(0, 32), Some(0));
        assert_eq!(bits_to_bytes(7, 8), Some(7));
    }

    #[test]
    fn bits_to_bytes_overflow_returns_none() {
        assert_eq!(bits_to_bytes(usize::MAX, 2), None);
    }
}
