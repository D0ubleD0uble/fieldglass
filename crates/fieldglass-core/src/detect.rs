//! The [`Format`] type and functions that tell file types apart from path and
//! bytes.
//!
//! Detection reads a file's own signature, not its name:
//!
//! - GRIB starts with the four letters `GRIB`, and its eighth byte is the
//!   edition, 1 or 2.
//! - Classic NetCDF starts with `CDF` and a version byte: 1 for classic, 2 for
//!   64-bit offset, or 5 for CDF-5.
//! - NetCDF-4 is an HDF5 file, which starts with the eight-byte
//!   [`HDF5_SIGNATURE`]. An HDF5 file may begin with a block of user data, so
//!   the signature is also looked for at 512 bytes and each power of two after
//!   that, up to 16 KiB ([`HDF5_SIGNATURE_OFFSETS`]). [`find_hdf5_signature`]
//!   does that search over any [`ByteSource`], and the NetCDF reader uses the
//!   same search, so detection and the reader agree on which files are HDF5.
//! - TIFF starts with a byte-order mark, `II` or `MM`, and then 42 for a
//!   classic TIFF or 43 for BigTIFF, in that byte order. A GeoTIFF is a TIFF
//!   file. In this release detection reads only that header, not the
//!   georeferencing.
//! - BUFR starts with the four letters `BUFR`, and its eighth byte is the
//!   edition. This release takes editions 0 to 4 as BUFR.
//! - A ZIP archive starts with a local file header, `PK\x03\x04`, or, when
//!   it holds nothing, with its end of central directory record,
//!   `PK\x05\x06`.
//!
//! In this release every signature but HDF5's is looked for at byte 0 only,
//! so a GRIB or BUFR message behind leading bytes, such as a WMO abbreviated
//! heading, isn't found, and a file that starts with one format and holds
//! another further in reads as the one it starts with. A later release may
//! look past leading bytes.
//!
//! [`detect_from_bytes`] looks at no more than the first [`DETECT_WINDOW`]
//! bytes. A host that reads only the start of a file should pass at least
//! that many, or a NetCDF-4 file with user data in front reads as
//! [`Format::Unknown`].
//!
//! With the `fs` feature on, `detect_format` opens a path, reads those bytes,
//! and falls back to the file extension when they don't match. Without a file
//! system, as in a browser, call `detect_from_bytes` on bytes you fetched.
//!
//! A Zarr store isn't detected here. It is a folder of objects, not one file
//! with a signature. Zipped into one file, it is a [`Format::Zip`], which
//! says only that the bytes are a ZIP archive.

#[cfg(feature = "fs")]
use std::fs::File;
#[cfg(feature = "fs")]
use std::io::Read;

use crate::bytes::{ByteSource, read_at};
use crate::error::FieldglassError;

/// The HDF5 signature, `\x89HDF\r\n\x1a\n`, which opens a NetCDF-4 file's
/// superblock.
pub const HDF5_SIGNATURE: [u8; 8] = [0x89, b'H', b'D', b'F', b'\r', b'\n', 0x1a, b'\n'];

/// Where [`find_hdf5_signature`] looks: byte 0, then 512 and each power of two
/// after it, through 16384.
///
/// An HDF5 file may begin with a userblock, a power of two from 512 bytes up,
/// and the superblock then follows it (#936). The specification places no top
/// on its size and libhdf5 searches to the end of the file; a bounded list
/// keeps detection a handful of small reads over any source. A userblock larger
/// than 16 KiB is rare enough that such a file reads as not HDF5.
pub const HDF5_SIGNATURE_OFFSETS: [u64; 7] = [0, 512, 1024, 2048, 4096, 8192, 16384];

/// How many leading bytes [`detect_from_bytes`] can look at: through the HDF5
/// signature at the last offset [`HDF5_SIGNATURE_OFFSETS`] names. A host that
/// detects from a prefix of the file passes at least this much, or a NetCDF-4
/// file with a userblock reads as unknown.
pub const DETECT_WINDOW: usize = 16384 + HDF5_SIGNATURE.len();

/// The offset of the HDF5 signature in `source`, if it is at one of
/// [`HDF5_SIGNATURE_OFFSETS`].
///
/// The offset is the superblock's: the userblock's size, and the base every
/// other address in the file is relative to. A source whose size ends before
/// the next offset has no signature past it, and that is `Ok(None)`.
///
/// # Errors
///
/// A failure of the source, or a read that comes back shorter than the source's
/// own size promised ([`FieldglassError::ShortRead`]). Neither says the bytes
/// are not HDF5, so neither is folded into `Ok(None)`: a host over a transport
/// can tell a retryable failure from a file it cannot open (#998).
pub fn find_hdf5_signature<S: ByteSource + ?Sized>(
    source: &S,
) -> Result<Option<u64>, FieldglassError> {
    let size = source.size();
    for off in HDF5_SIGNATURE_OFFSETS {
        // A signature that does not fit before the end is the ordinary "not
        // here"; one that should fit and comes back short is an error.
        if off.saturating_add(HDF5_SIGNATURE.len() as u64) > size {
            return Ok(None);
        }
        let at = read_at(source, off, HDF5_SIGNATURE.len())?;
        if at[..] == HDF5_SIGNATURE {
            return Ok(Some(off));
        }
    }
    Ok(None)
}

/// What the leading bytes of a file turned out to be.
///
/// `#[non_exhaustive]`: a later release may add a format without a breaking
/// change, so a `match` needs a wildcard arm. A format may be detected before
/// a reader for it exists, so a variant here doesn't promise that anything in
/// the workspace opens it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Format {
    /// WMO FM 92 GRIB edition 1.
    Grib1,
    /// WMO FM 92 GRIB edition 2.
    Grib2,
    /// NetCDF, either the classic layout or NetCDF-4 / HDF5.
    NetCdf,
    /// None of the others: the caller has no reader for these bytes.
    Unknown,
    // Later formats go after `Unknown`, so its discriminant never moves.
    /// A TIFF file, classic or BigTIFF, which is what a GeoTIFF or a Cloud
    /// Optimized GeoTIFF is. In this release it is told from the header
    /// alone, so a TIFF with no georeferencing is this too, and the reader
    /// decides what it can place.
    GeoTiff,
    /// WMO FM 94 BUFR. In this release, editions 0 to 4 are detected; the
    /// reader decides which editions it reads.
    Bufr,
    /// A ZIP archive (PKWARE APPNOTE), told by the signature it starts with.
    /// What it holds is the reader's question: a Zarr store zipped into one
    /// file, `.zarr.zip`, is one (#2066).
    Zip,
}

/// Detect format from the first bytes of a file.
/// Returns `Unknown` if the bytes don't match any known magic sequence.
///
/// In this release GRIB, BUFR, TIFF, ZIP and classic NetCDF are told by their first
/// eight bytes. An HDF5 file may put its signature after a userblock, as far as
/// [`DETECT_WINDOW`] in, so a prefix shorter than that misses one that does.
///
/// ```
/// use fieldglass_core::{Format, detect_from_bytes};
///
/// // A GRIB message starts with "GRIB", and its eighth byte is the edition.
/// assert_eq!(detect_from_bytes(b"GRIB\0\0\0\x02"), Format::Grib2);
/// ```
pub fn detect_from_bytes(bytes: &[u8]) -> Format {
    // GRIB: first 4 bytes are ASCII "GRIB"; edition is at byte offset 7.
    if bytes.len() >= 8 && &bytes[0..4] == b"GRIB" {
        return match bytes[7] {
            1 => Format::Grib1,
            2 => Format::Grib2,
            _ => Format::Unknown,
        };
    }
    // BUFR: the same rule as GRIB, read at byte 0. Section 0 is "BUFR", the
    // total length in three octets, and the edition at offset 7. Editions 0 to
    // 4 are BUFR, and the reader decides which it reads.
    if bytes.len() >= 8 && &bytes[0..4] == b"BUFR" {
        return match bytes[7] {
            0..=4 => Format::Bufr,
            _ => Format::Unknown,
        };
    }
    // NetCDF classic / 64-bit offset / CDF-5: "CDF\x01", "CDF\x02", "CDF\x05"
    if bytes.len() >= 4 && &bytes[0..3] == b"CDF" && matches!(bytes[3], 1 | 2 | 5) {
        return Format::NetCdf;
    }
    // TIFF: the byte-order mark, "II" little-endian or "MM" big-endian, then
    // 42 (classic) or 43 (BigTIFF) as a 16-bit number in that order. What the
    // file holds past the header is the reader's question.
    if matches!(
        bytes.get(..4),
        Some(b"II*\0" | b"MM\0*" | b"II+\0" | b"MM\0+")
    ) {
        return Format::GeoTiff;
    }
    // ZIP: a local file header, which an archive that holds an entry starts
    // with, or the end of central directory record of one that holds none
    // (APPNOTE 4.3.7 and 4.3.16).
    if matches!(bytes.get(..4), Some(b"PK\x03\x04" | b"PK\x05\x06")) {
        return Format::Zip;
    }
    // NetCDF-4 / HDF5: "\x89HDF\r\n\x1a\n", at byte 0 or after a userblock.
    // A slice cannot fail to read, so the error arm is unreachable.
    if matches!(find_hdf5_signature(bytes), Ok(Some(_))) {
        return Format::NetCdf;
    }
    Format::Unknown
}

/// Detect format from a file path.
/// Tries magic bytes first; falls back to file extension if the file cannot be
/// read or the bytes don't match a known signature.
///
/// Requires the `fs` feature (default). Hosts without a filesystem should call
/// [`detect_from_bytes`] on a buffer they fetched themselves: on a target where
/// `File::open` always fails this would silently degrade to guessing from the
/// extension.
#[cfg(feature = "fs")]
pub fn detect_format(file_path: &str) -> Format {
    if let Ok(f) = File::open(file_path) {
        // `take` + `read_to_end` rather than one `read`, which may return
        // fewer bytes than the file holds.
        let mut buf = Vec::with_capacity(DETECT_WINDOW);
        if f.take(DETECT_WINDOW as u64).read_to_end(&mut buf).is_ok() {
            match detect_from_bytes(&buf) {
                Format::Unknown => {}
                fmt => return fmt,
            }
        }
    }
    detect_format_from_extension(file_path)
}

#[cfg(feature = "fs")]
fn detect_format_from_extension(file_path: &str) -> Format {
    let lower = file_path.to_lowercase();
    if lower.ends_with(".grb")
        || lower.ends_with(".grib")
        || lower.ends_with(".grib1")
        || lower.ends_with(".grb1")
    {
        return Format::Grib1;
    }
    if lower.ends_with(".grb2") || lower.ends_with(".grib2") {
        return Format::Grib2;
    }
    if lower.ends_with(".nc") || lower.ends_with(".nc4") || lower.ends_with(".netcdf") {
        return Format::NetCdf;
    }
    if lower.ends_with(".tif") || lower.ends_with(".tiff") {
        return Format::GeoTiff;
    }
    if lower.ends_with(".bufr") || lower.ends_with(".bfr") {
        return Format::Bufr;
    }
    if lower.ends_with(".zip") {
        return Format::Zip;
    }
    Format::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An archive with entries, and an empty one, by their first four bytes;
    /// a `PK` followed by anything else is not an archive's start.
    #[test]
    fn a_zip_archive_is_told_by_its_signature() {
        assert_eq!(detect_from_bytes(b"PK\x03\x04\x14\0\0\0"), Format::Zip);
        assert_eq!(detect_from_bytes(b"PK\x05\x06\0\0\0\0"), Format::Zip);
        assert_eq!(detect_from_bytes(b"PK\x01\x02\0\0\0\0"), Format::Unknown);
        assert_eq!(detect_from_bytes(b"PK\x03"), Format::Unknown);
    }

    #[test]
    fn grib_edition_selects_the_format() {
        assert!(matches!(
            detect_from_bytes(b"GRIB\0\0\0\x01"),
            Format::Grib1
        ));
        assert!(matches!(
            detect_from_bytes(b"GRIB\0\0\0\x02"),
            Format::Grib2
        ));
        // Editions 0 and 3 are not registered; neither is a GRIB we can read.
        assert!(matches!(
            detect_from_bytes(b"GRIB\0\0\0\x03"),
            Format::Unknown
        ));
    }

    #[test]
    fn netcdf_magics_cover_every_container() {
        for magic in [b"CDF\x01", b"CDF\x02", b"CDF\x05"] {
            assert!(matches!(detect_from_bytes(magic), Format::NetCdf));
        }
        assert!(matches!(
            detect_from_bytes(b"\x89HDF\r\n\x1a\n"),
            Format::NetCdf
        ));
        // CDF-3 and CDF-4 were never assigned; netCDF-4 is HDF5, not a CDF.
        assert!(matches!(detect_from_bytes(b"CDF\x03"), Format::Unknown));
        assert!(matches!(detect_from_bytes(b"CDF\x04"), Format::Unknown));
    }

    /// `len` zero bytes with the HDF5 signature at `at`.
    fn signature_at(at: usize, len: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; len];
        bytes[at..at + HDF5_SIGNATURE.len()].copy_from_slice(&HDF5_SIGNATURE);
        bytes
    }

    #[test]
    fn an_hdf5_signature_after_a_userblock_is_netcdf() {
        for at in HDF5_SIGNATURE_OFFSETS {
            let at = at as usize;
            let bytes = signature_at(at, at + 64);
            assert_eq!(find_hdf5_signature(&bytes[..]).unwrap(), Some(at as u64));
            assert!(matches!(detect_from_bytes(&bytes), Format::NetCdf), "{at}");
        }
        // The last offset is inside the window a host is told to pass.
        assert_eq!(DETECT_WINDOW, 16384 + 8);
        let bytes = signature_at(16384, DETECT_WINDOW);
        assert!(matches!(detect_from_bytes(&bytes), Format::NetCdf));
    }

    #[test]
    fn an_hdf5_signature_off_the_searched_offsets_is_unknown() {
        // Past the last offset searched, between two of them, and cut off by
        // the end of the buffer.
        for (at, len) in [(32768, 32768 + 64), (256, 1024), (100, 200)] {
            let bytes = signature_at(at, len);
            assert_eq!(find_hdf5_signature(&bytes[..]).unwrap(), None, "{at}");
            assert!(matches!(detect_from_bytes(&bytes), Format::Unknown), "{at}");
        }
        let bytes = signature_at(512, 1024);
        assert!(matches!(detect_from_bytes(&bytes[..515]), Format::Unknown));
    }

    #[test]
    fn a_failed_or_short_read_is_an_error_not_no_signature() {
        use crate::testing::{Short, Starved};

        // Truncated at 512: the probe there comes back a byte short.
        let err = find_hdf5_signature(&Short::new(vec![0u8; 4096], 512, 1))
            .expect_err("a short read is not a verdict");
        assert!(matches!(
            err,
            FieldglassError::ShortRead {
                at: 512,
                got: 7,
                wanted: 8
            }
        ));
        let starved = Starved::new(vec![0u8; 4096]);
        starved.arm();
        assert!(find_hdf5_signature(&starved).is_err());
        // A source too small for the next offset is still just "not there".
        assert_eq!(find_hdf5_signature(&vec![0u8; 600]).unwrap(), None);
        assert_eq!(find_hdf5_signature(&Vec::<u8>::new()).unwrap(), None);
    }

    /// A classic TIFF header in each byte order: the byte-order mark, then
    /// 42 in that order, then the first IFD's offset. The little-endian one is
    /// the first eight bytes of a 2x2 grayscale TIFF Pillow writes.
    const TIFF_LE: &[u8] = b"II*\0\x08\0\0\0";
    const TIFF_BE: &[u8] = b"MM\0*\0\0\0\x08";
    /// BigTIFF: 43 in place of 42, an offset size of 8, then the first IFD's
    /// offset in eight bytes.
    const BIGTIFF_LE: &[u8] = b"II+\0\x08\0\0\0\x10\0\0\0\0\0\0\0";
    const BIGTIFF_BE: &[u8] = b"MM\0+\0\x08\0\0\0\0\0\0\0\0\0\x10";

    #[test]
    fn classic_tiff_in_either_byte_order_is_geotiff() {
        assert_eq!(detect_from_bytes(TIFF_LE), Format::GeoTiff);
        assert_eq!(detect_from_bytes(TIFF_BE), Format::GeoTiff);
    }

    #[test]
    fn bigtiff_in_either_byte_order_is_geotiff() {
        assert_eq!(detect_from_bytes(BIGTIFF_LE), Format::GeoTiff);
        assert_eq!(detect_from_bytes(BIGTIFF_BE), Format::GeoTiff);
    }

    #[test]
    fn a_tiff_with_no_georeferencing_is_still_geotiff() {
        // A plain image: one IFD with width, height and one strip offset, and
        // no GeoKeyDirectory (tag 34735). Detection reads only the header, so
        // it says TIFF, and the GeoTIFF reader decides whether it can place it.
        let mut plain = TIFF_LE.to_vec();
        plain.extend_from_slice(&3u16.to_le_bytes()); // three entries
        for (tag, value) in [(256u16, 2u32), (257, 2), (273, 50)] {
            plain.extend_from_slice(&tag.to_le_bytes());
            plain.extend_from_slice(&3u16.to_le_bytes()); // SHORT
            plain.extend_from_slice(&1u32.to_le_bytes());
            plain.extend_from_slice(&value.to_le_bytes());
        }
        plain.extend_from_slice(&[0; 4]); // no next IFD
        plain.extend_from_slice(&[0; 4]); // the 2x2 pixels
        assert_eq!(detect_from_bytes(&plain), Format::GeoTiff);
    }

    #[test]
    fn a_byte_order_mark_needs_its_own_magic() {
        // The magic in the other byte order, the wrong number either side of
        // 42 and 43, the two byte-order letters mixed, and a header cut short
        // of its magic.
        for bytes in [
            &b"II\0*\x08\0\0\0"[..],
            b"MM*\0\0\0\0\x08",
            b"II\x29\0\x08\0\0\0",
            b"II\x2c\0\x08\0\0\0",
            b"MM\0\x29\0\0\0\x08",
            b"MM\0\x2c\0\0\0\x08",
            b"IM*\0\x08\0\0\0",
            b"MI\0*\0\0\0\x08",
            b"II*",
            b"MM\0",
        ] {
            assert_eq!(detect_from_bytes(bytes), Format::Unknown, "{bytes:?}");
        }
    }

    /// Section 0 of a BUFR message: `BUFR`, the total length in three octets,
    /// and the edition. The first eight bytes of eccodes' `BUFR3.tmpl` and
    /// `BUFR4.tmpl` samples, each a 231-byte message.
    fn bufr_section_0(edition: u8) -> [u8; 8] {
        [b'B', b'U', b'F', b'R', 0, 0, 0xe7, edition]
    }

    #[test]
    fn bufr_editions_3_and_4_are_bufr() {
        assert_eq!(detect_from_bytes(&bufr_section_0(3)), Format::Bufr);
        assert_eq!(detect_from_bytes(&bufr_section_0(4)), Format::Bufr);
    }

    #[test]
    fn every_assigned_bufr_edition_is_bufr_and_no_other() {
        // Editions 0 to 2 are BUFR the reader lists as unsupported, so they
        // have to reach it; 5 and up are not assigned.
        for edition in 0..=2 {
            assert_eq!(detect_from_bytes(&bufr_section_0(edition)), Format::Bufr);
        }
        for edition in [5, 0xff] {
            assert_eq!(
                detect_from_bytes(&bufr_section_0(edition)),
                Format::Unknown,
                "edition {edition}"
            );
        }
        // "BUFR" alone: the edition octet is not there to read.
        assert_eq!(detect_from_bytes(b"BUFR"), Format::Unknown);
        assert_eq!(detect_from_bytes(&bufr_section_0(4)[..7]), Format::Unknown);
        assert_eq!(detect_from_bytes(b"bufr\0\0\xe7\x04"), Format::Unknown);
    }

    #[test]
    fn the_signature_at_byte_zero_wins_over_one_further_in() {
        // A GRIB message whose bytes later spell out a BUFR one, and the
        // reverse: detection reads byte 0 for both, so neither is taken for
        // the other however the rest of the file looks.
        let mut grib_first = b"GRIB\0\0\x20\x02".to_vec();
        grib_first.extend_from_slice(&bufr_section_0(4));
        assert_eq!(detect_from_bytes(&grib_first), Format::Grib2);
        let mut bufr_first = bufr_section_0(4).to_vec();
        bufr_first.extend_from_slice(b"GRIB\0\0\x20\x02");
        assert_eq!(detect_from_bytes(&bufr_first), Format::Bufr);
        // A message behind leading bytes, such as a WMO abbreviated heading,
        // is not detected, for BUFR as for GRIB.
        let mut behind = b"ISMD01 EDZW 110000\r\r\n".to_vec();
        behind.extend_from_slice(&bufr_section_0(4));
        assert_eq!(detect_from_bytes(&behind), Format::Unknown);
        let mut behind = b"HTXA50 KWBC 110000\r\r\n".to_vec();
        behind.extend_from_slice(b"GRIB\0\0\x20\x02");
        assert_eq!(detect_from_bytes(&behind), Format::Unknown);
        // A TIFF header at byte 0 wins over an HDF5 signature after it.
        let mut tiff_first = signature_at(512, 1024);
        tiff_first[..8].copy_from_slice(TIFF_LE);
        assert_eq!(detect_from_bytes(&tiff_first), Format::GeoTiff);
    }

    #[test]
    fn short_and_unrecognized_buffers_are_unknown() {
        assert!(matches!(detect_from_bytes(b""), Format::Unknown));
        // "GRIB" alone: the edition byte at offset 7 is not there to read.
        assert!(matches!(detect_from_bytes(b"GRIB"), Format::Unknown));
        assert!(matches!(detect_from_bytes(b"CD"), Format::Unknown));
        assert!(matches!(
            detect_from_bytes(b"not a data file"),
            Format::Unknown
        ));
    }
}

#[cfg(all(test, feature = "fs"))]
mod fs_tests {
    use super::*;
    use std::io::Write;

    /// A temp file holding `bytes` and ending in `suffix`.
    ///
    /// The suffix is the point: these tests are about how the extension and the
    /// magic bytes interact, so the name has to end in a real one.
    ///
    /// `tempfile` rather than a name of our own under `std::env::temp_dir()`.
    /// That directory is shared between users, so a predictable name is a
    /// liability: another user can plant a symlink at the path we are about to
    /// write, and an ordinary create follows it. This gives a random name,
    /// `O_EXCL` creation and 0600 — nothing to guess and nothing to race.
    ///
    /// Returned by value, not as a path: the file lives exactly as long as the
    /// handle and is removed on drop, so a test cannot leak one into `/tmp` and
    /// no test needs to remember to clean up.
    fn temp_file(suffix: &str, bytes: &[u8]) -> tempfile::NamedTempFile {
        let mut file = tempfile::Builder::new()
            .prefix("fieldglass-detect-")
            .suffix(suffix)
            .tempfile()
            .expect("create temp file");
        file.write_all(bytes).expect("write temp file");
        file.flush().expect("flush temp file");
        file
    }

    /// The path of `file` as the `&str` `detect_format` takes.
    fn path_of(file: &tempfile::NamedTempFile) -> &str {
        file.path().to_str().expect("temp path is utf-8")
    }

    #[test]
    fn magic_bytes_beat_a_lying_extension() {
        // The discriminating case for the `fs` feature: without the file read,
        // this would answer Grib1 from the extension alone.
        let file = temp_file(".grib1", b"GRIB\0\0\0\x02");
        assert!(matches!(detect_format(path_of(&file)), Format::Grib2));
    }

    #[test]
    fn extension_is_the_fallback_when_the_bytes_say_nothing() {
        let file = temp_file(".nc", b"not a data file");
        assert!(matches!(detect_format(path_of(&file)), Format::NetCdf));
    }

    #[test]
    fn a_file_with_a_userblock_is_read_far_enough_to_find_its_signature() {
        // Named `.bin` so only the bytes can say NetCDF.
        let mut bytes = vec![0u8; 2048 + 64];
        bytes[2048..2056].copy_from_slice(&HDF5_SIGNATURE);
        let file = temp_file(".bin", &bytes);
        assert!(matches!(detect_format(path_of(&file)), Format::NetCdf));
    }

    #[test]
    fn tiff_and_bufr_extensions_are_a_fallback_too() {
        let file = temp_file(".TIF", b"not a data file");
        assert_eq!(detect_format(path_of(&file)), Format::GeoTiff);
        assert_eq!(
            detect_format("/nonexistent/fieldglass/x.tiff"),
            Format::GeoTiff
        );
        assert_eq!(
            detect_format("/nonexistent/fieldglass/x.bufr"),
            Format::Bufr
        );
        assert_eq!(detect_format("/nonexistent/fieldglass/x.BFR"), Format::Bufr);
        // The bytes still win over the name.
        let file = temp_file(".tif", b"BUFR\0\0\xe7\x04");
        assert_eq!(detect_format(path_of(&file)), Format::Bufr);
    }

    #[test]
    fn a_zip_extension_is_a_fallback_too() {
        assert_eq!(
            detect_format("/nonexistent/fieldglass/store.zarr.ZIP"),
            Format::Zip
        );
    }

    #[test]
    fn an_unreadable_path_still_answers_from_its_extension() {
        assert!(matches!(
            detect_format("/nonexistent/fieldglass/x.GRB2"),
            Format::Grib2
        ));
        assert!(matches!(
            detect_format("/nonexistent/fieldglass/x.grb"),
            Format::Grib1
        ));
        assert!(matches!(
            detect_format("/nonexistent/fieldglass/x.tar"),
            Format::Unknown
        ));
    }
}
