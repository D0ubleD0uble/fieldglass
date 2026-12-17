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
//! Every signature but HDF5's is looked for at byte 0 first, so a file that
//! starts with one format and holds another further in reads as the one it
//! starts with. When nothing matches there, a GRIB or BUFR message is also
//! looked for behind the framing the WMO Global Telecommunication System
//! puts in front of a bulletin (WMO-No. 386, Manual on the GTS), as in a
//! file of bulletins from a GTS center or an open-data service such as
//! DWD's. That framing is read by its layout, not by searching for the
//! letters `GRIB` or `BUFR`:
//!
//! - an optional length and format identifier, eight ASCII digits and then
//!   `00`, `01`, `AN`, `BI` or `FX` (Part II, Attachment II-15: messages
//!   accumulated into a file for FTP, and the socket exchange's envelope);
//! - an optional starting line, SOH, CR CR LF and a sequence number of three
//!   characters or five digits (Part II, 2.3.1);
//! - the abbreviated heading, `T1T2A1A2ii CCCC YYGGgg`, with an optional
//!   `BBB`, each part as Part II, 2.3.2 gives it, ended by CR CR LF;
//! - then the message itself, which in a binary bulletin starts right there
//!   (Part II, 2.3.3.3.1).
//!
//! When a length field is there, it must hold the whole message as its
//! section 0 states it: a GRIB1 or BUFR (edition 2 and later) length in three
//! octets at offset 4, a GRIB2 length in eight at offset 8.
//!
//! One space after a three-digit sequence number is accepted too. That is a
//! repair, not the Manual: products stored from the US NOAAPORT feed, usually
//! through Unidata's LDM, carry the starting line as `SOH CR CR LF 123 SP CR
//! CR LF`, and eccodes opens them. No other spacing is read: not two spaces,
//! and not a space after a five-digit or three-character number.
//!
//! A bulletin whose whole text is `NIL` is stepped over to the next one. That
//! is a repair, not the Manual: `NIL` belongs after one station's index in an
//! alphanumeric bulletin (Part II, 2.3.3.2.7), and a BUFR bulletin marks a
//! station with no report by missing values in its subset (2.3.3.3.2). DWD's
//! open data sends a whole `NIL` bulletin for a heading with nothing to
//! report, so the bulletin is passed over rather than the file refused.
//! Anything else ends the search with [`Format::Unknown`]: a text bulletin, a
//! heading out of shape, a message longer than its length field, or a message
//! whose first eight bytes don't fit in [`DETECT_WINDOW`].
//!
//! [`detect_from_source`] does the same over a [`ByteSource`] with a few small
//! reads, and reads the whole window only when the first bytes may start that
//! framing.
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

use crate::bytes::{ByteSource, read_at, read_head};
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

/// [`detect_from_bytes`] over a [`ByteSource`]: the format of `source`.
///
/// When it returns `Ok`, the answer is the one [`detect_from_bytes`] gives on
/// the first [`DETECT_WINDOW`] bytes of `source`.
///
/// Which bytes it reads to get there is not part of that promise. In this
/// release it reads the first eight bytes, then the HDF5 signature's offsets,
/// and the whole window only when those eight bytes may start WMO bulletin
/// framing, so a file that is none of the formats costs a handful of small
/// reads.
///
/// # Errors
///
/// A failure of the source, or a read that comes back shorter than the
/// source's own size promised ([`FieldglassError::ShortRead`]), as for
/// [`find_hdf5_signature`]. Neither is folded into [`Format::Unknown`].
pub fn detect_from_source<S: ByteSource + ?Sized>(source: &S) -> Result<Format, FieldglassError> {
    // Enough for every byte-0 signature: "GRIB" or "BUFR" and the edition
    // octet, a TIFF or ZIP header, "CDF" and its version.
    const PREFIX: usize = 8;
    let head = read_head(source, 0, PREFIX)?;
    let format = detect_from_bytes(&head);
    let framed = may_start_gts_framing(&head);
    drop(head);
    if format != Format::Unknown {
        return Ok(format);
    }
    if find_hdf5_signature(source)?.is_some() {
        return Ok(Format::NetCdf);
    }
    // A `false` is final for every longer prefix, so the window would say
    // Unknown too.
    if !framed {
        return Ok(Format::Unknown);
    }
    let window = read_head(source, 0, DETECT_WINDOW)?;
    Ok(detect_from_bytes(&window))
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
/// When none of those match, a GRIB or BUFR message behind WMO bulletin
/// framing is looked for, as the [module docs](self) describe, within the
/// same window. Bytes past [`DETECT_WINDOW`] never change the answer.
///
/// ```
/// use fieldglass_core::{Format, detect_from_bytes};
///
/// // A GRIB message starts with "GRIB", and its eighth byte is the edition.
/// assert_eq!(detect_from_bytes(b"GRIB\0\0\0\x02"), Format::Grib2);
/// ```
pub fn detect_from_bytes(bytes: &[u8]) -> Format {
    // GRIB or BUFR at byte 0.
    if let Some(format) = wmo_message(bytes) {
        return format;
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
    // Last, so that it only ever turns an unknown file into a known one.
    behind_gts_framing(&bytes[..bytes.len().min(DETECT_WINDOW)])
}

/// The format of a GRIB or BUFR message that starts at `bytes[0]`, by its
/// indicator section (section 0); `None` when neither marker is there.
///
/// GRIB: `GRIB`, and the edition at offset 7, 1 or 2. BUFR: `BUFR`, the
/// total length in three octets, and the edition at offset 7. Editions 0 to
/// 4 are BUFR, and the reader decides which it reads. A marker with any other
/// edition is `Some(Format::Unknown)`, not a reason to look further.
fn wmo_message(bytes: &[u8]) -> Option<Format> {
    let section_0 = bytes.get(..8)?;
    match (&section_0[..4], section_0[7]) {
        (b"GRIB", 1) => Some(Format::Grib1),
        (b"GRIB", 2) => Some(Format::Grib2),
        (b"BUFR", 0..=4) => Some(Format::Bufr),
        (b"GRIB" | b"BUFR", _) => Some(Format::Unknown),
        _ => None,
    }
}

/// SOH, which opens a GTS starting line (WMO-No. 386, Part II, 2.3.1.1).
const SOH: u8 = 0x01;
/// ETX, which closes a GTS message (Part II, 2.3.4).
const ETX: u8 = 0x03;
/// The line end every part of the GTS framing uses, in International
/// Alphabet No. 5 (Part II, 2.3.1 to 2.3.4).
const CR_CR_LF: &[u8] = b"\r\r\n";

/// Whether `prefix`, the first bytes of a file, may open with the WMO
/// bulletin framing [`detect_from_bytes`] looks behind for a GRIB or BUFR
/// message, as the [module docs](self) describe.
///
/// `false` when the bytes already break the first bulletin's length field,
/// starting line or abbreviated heading; `true` when that framing is whole
/// in them, or when they end before it does. So a `false` is final, and
/// [`detect_from_source`] reads [`DETECT_WINDOW`] bytes only on a `true`.
/// What follows the first heading, and so whether a message is found, is
/// [`detect_from_bytes`]'s question.
fn may_start_gts_framing(prefix: &[u8]) -> bool {
    !matches!(Bulletin::read(prefix, 0), Err(Stop::Mismatch))
}

/// The format of the first GRIB or BUFR message behind GTS bulletin framing
/// at the start of `window`, as the [module docs](self) describe; `Unknown`
/// when the framing is out of shape or its first message is neither.
///
/// Each pass reads one bulletin's framing from where the last one ended, and
/// a `NIL` bulletin moves past at least its 18-byte heading, so the walk is
/// linear in `window`.
fn behind_gts_framing(window: &[u8]) -> Format {
    let mut at = 0;
    loop {
        let Ok(bulletin) = Bulletin::read(window, at) else {
            return Format::Unknown;
        };
        let text = &window[bulletin.text..];
        if let Some(format) = wmo_message(text) {
            return if bulletin.holds(text, format) {
                format
            } else {
                Format::Unknown
            };
        }
        match bulletin.after_nil(window) {
            Ok(next) => at = next,
            Err(_) => return Format::Unknown,
        }
    }
}

/// Why the framing stopped being read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// The bytes are not the framing.
    Mismatch,
    /// The bytes ran out before they said either way.
    End,
}

/// `Ok` when `holds`, else a mismatch.
fn ensure(holds: bool) -> Result<(), Stop> {
    if holds { Ok(()) } else { Err(Stop::Mismatch) }
}

/// Where one GTS bulletin's text starts, and what framed it.
struct Bulletin {
    /// The offset of the text, just past the heading's CR CR LF.
    text: usize,
    /// Whether a starting line opened it, so an end-of-message signal must
    /// close it (Part II, 2.3.1 and 2.3.4).
    starting_line: bool,
    /// Where the length field says the message ends, when there is one.
    end: Option<usize>,
}

impl Bulletin {
    /// Whether this bulletin's length field, if it has one, holds the whole
    /// message that starts at `text`, as its section 0 states its length. It
    /// may hold more: the end-of-message signal follows the message. A
    /// message whose section 0 states no length (BUFR editions 0 and 1), or
    /// states it past the end of the bytes, is not checked.
    ///
    /// A GRIB1 length with its top bit (bit 23) set is not checked. eccodes
    /// writes a message of 8 MiB or more that way, as `0x800000` plus the
    /// length less 4 over 120, rounded up, and the true length is only
    /// known from the end of section 4. Read as a plain number, that is too
    /// large just above 8 MiB, and would refuse a bulletin that fits.
    fn holds(&self, text: &[u8], format: Format) -> bool {
        let Some(end) = self.end else {
            return true;
        };
        let u24 = |b: &[u8]| u64::from(b[0]) << 16 | u64::from(b[1]) << 8 | u64::from(b[2]);
        let stated = match format {
            Format::Bufr if text[7] >= 2 => Some(u24(&text[4..7])),
            Format::Grib1 if text[4] & 0x80 == 0 => Some(u24(&text[4..7])),
            Format::Grib2 => text
                .get(8..16)
                .map(|b| u64::from_be_bytes(b.try_into().expect("eight bytes"))),
            _ => None,
        };
        let Some(stated) = stated else {
            return true;
        };
        (self.text as u64)
            .checked_add(stated)
            .is_some_and(|message_end| message_end <= end as u64)
    }

    /// The bulletin framed at `window[at..]`: a mismatch if the bytes there
    /// are not GTS framing, the end if they stop inside it.
    fn read(window: &[u8], at: usize) -> Result<Self, Stop> {
        let mut cursor = Cursor { window, at };
        // Attachment II-15: "Each message should be preceded by an 8 octet
        // message length field (8 ASCII characters)" and a two-character
        // format identifier, "00 if Starting Line and End of Message strings
        // present; 01 if Starting Line and End of Message strings absent".
        // The socket exchange's envelope has the same shape, with the
        // message type "BI", "AN" or "FX" in its place, and a starting line.
        // The length counts from the starting line, or the heading's CR CR
        // LF, through the end of the message.
        let mut end = None;
        let mut expect_starting_line = None;
        match cursor.digits(8) {
            Ok(length) => {
                expect_starting_line = Some(match cursor.take(2)? {
                    b"00" | b"AN" | b"BI" | b"FX" => true,
                    b"01" => false,
                    _ => return Err(Stop::Mismatch),
                });
                let length = usize::try_from(length).map_err(|_| Stop::Mismatch)?;
                end = Some(cursor.at.checked_add(length).ok_or(Stop::Mismatch)?);
            }
            Err(Stop::End) => return Err(Stop::End),
            Err(Stop::Mismatch) => {}
        }
        // 2.3.1.1: SOH CR CR LF nnn. The number is three digits, or "a
        // fixed combination of three characters" by agreement, or five
        // digits on a fast circuit (2.3.1.2).
        let starting_line = cursor.peek()? == SOH;
        if expect_starting_line.is_some_and(|expected| expected != starting_line) {
            return Err(Stop::Mismatch);
        }
        if starting_line {
            cursor.at += 1;
            cursor.line_end()?;
            match cursor.digits(5) {
                Ok(_) => {}
                Err(Stop::End) => return Err(Stop::End),
                Err(Stop::Mismatch) => {
                    let number = cursor.class(3, u8::is_ascii_graphic)?;
                    // NOAAPORT repair: one space may follow a number of
                    // three digits, as in `\x01\r\r\n123 \r\r\n`.
                    if number.iter().all(u8::is_ascii_digit) && cursor.peek()? == b' ' {
                        cursor.at += 1;
                    }
                }
            }
        }
        // 2.3.2.1: the abbreviated heading starts on a new line. A file of
        // bulletins with no starting line may begin with that line end or
        // with the heading itself.
        match cursor.line_end() {
            Ok(()) => {}
            Err(Stop::End) => return Err(Stop::End),
            Err(Stop::Mismatch) if starting_line => return Err(Stop::Mismatch),
            Err(Stop::Mismatch) => {}
        }
        cursor.heading()?;
        // 2.3.3.3.1: a binary bulletin's text starts with CR CR LF and then
        // the code indicator, `GRIB` or `BUFR`.
        cursor.line_end()?;
        Ok(Bulletin {
            text: cursor.at,
            starting_line,
            end,
        })
    }

    /// Where the next bulletin starts, if this one's whole text is `NIL`: the
    /// word, a line end, and the end-of-message signal's ETX when a starting
    /// line opened it (2.3.4). A length field must agree with that end.
    ///
    /// The Manual has no whole-`NIL` bulletin: `NIL` follows one station's
    /// index in an alphanumeric bulletin (Part II, 2.3.3.2.7), and a BUFR
    /// bulletin marks a missing station with missing values (2.3.3.3.2).
    /// DWD sends one for a heading with nothing to report, so stepping over
    /// it is a repair of that practice.
    fn after_nil(&self, window: &[u8]) -> Result<usize, Stop> {
        let mut cursor = Cursor {
            window,
            at: self.text,
        };
        cursor.literal(b"NIL")?;
        cursor.line_end()?;
        if self.starting_line {
            cursor.byte(ETX)?;
        }
        match self.end {
            Some(end) if end != cursor.at => Err(Stop::Mismatch),
            _ => Ok(cursor.at),
        }
    }
}

/// A read position in the bytes being read. Every step is checked, so
/// framing cut off by their end is [`Stop::End`], not a panic.
struct Cursor<'a> {
    window: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn rest(&self) -> &'a [u8] {
        self.window.get(self.at..).unwrap_or_default()
    }

    fn peek(&self) -> Result<u8, Stop> {
        self.window.get(self.at).copied().ok_or(Stop::End)
    }

    /// The next `n` bytes, moving past them.
    fn take(&mut self, n: usize) -> Result<&'a [u8], Stop> {
        let to = self.at.checked_add(n).ok_or(Stop::Mismatch)?;
        let bytes = self.window.get(self.at..to).ok_or(Stop::End)?;
        self.at = to;
        Ok(bytes)
    }

    /// The next `n` bytes, each of them `ok`, moving past them. A byte that
    /// isn't is a mismatch even when fewer than `n` are left, and nothing
    /// moves unless all `n` are there.
    fn class(&mut self, n: usize, ok: fn(&u8) -> bool) -> Result<&'a [u8], Stop> {
        let rest = self.rest();
        let there = &rest[..n.min(rest.len())];
        ensure(there.iter().all(ok))?;
        if there.len() < n {
            return Err(Stop::End);
        }
        self.at += n;
        Ok(there)
    }

    /// `n` ASCII digits as a number, moving past them.
    fn digits(&mut self, n: usize) -> Result<u64, Stop> {
        Ok(self
            .class(n, u8::is_ascii_digit)?
            .iter()
            .fold(0, |acc, d| acc * 10 + u64::from(d - b'0')))
    }

    /// `n` uppercase letters, moving past them.
    fn letters(&mut self, n: usize) -> Result<(), Stop> {
        self.class(n, u8::is_ascii_uppercase).map(drop)
    }

    /// Exactly `expected`, moving past it; a mismatch as soon as a byte
    /// differs, the end if the bytes stop inside it.
    fn literal(&mut self, expected: &[u8]) -> Result<(), Stop> {
        let rest = self.rest();
        let there = &rest[..expected.len().min(rest.len())];
        ensure(expected.starts_with(there))?;
        if there.len() < expected.len() {
            return Err(Stop::End);
        }
        self.at += expected.len();
        Ok(())
    }

    fn byte(&mut self, b: u8) -> Result<(), Stop> {
        self.literal(&[b])
    }

    fn line_end(&mut self) -> Result<(), Stop> {
        self.literal(CR_CR_LF)
    }

    /// 2.3.2.1: `T1T2A1A2ii SP CCCC SP YYGGgg (SP BBB)`. T1T2A1A2 are
    /// letters (Attachment II-5), ii "a number with two digits", CCCC a
    /// four-letter location indicator, YYGGgg a day of the month and a time
    /// in UTC, and BBB a three-letter indicator (RRx, CCx, AAx, or Pxx for a
    /// segment). Stops before the heading's line end.
    fn heading(&mut self) -> Result<(), Stop> {
        self.letters(4)?;
        self.digits(2)?;
        self.byte(b' ')?;
        self.letters(4)?;
        self.byte(b' ')?;
        let day = self.digits(2)?;
        let hour = self.digits(2)?;
        let minute = self.digits(2)?;
        ensure((1..=31).contains(&day) && hour <= 23 && minute <= 59)?;
        if self.peek()? == b' ' {
            self.at += 1;
            self.letters(3)?;
        }
        Ok(())
    }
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
        // A message behind leading bytes that are not GTS framing is not
        // looked for, for BUFR as for GRIB.
        let mut behind = b"not a heading\r\r\n".to_vec();
        behind.extend_from_slice(&bufr_section_0(4));
        assert_eq!(detect_from_bytes(&behind), Format::Unknown);
        let mut behind = b"not a heading\r\r\n".to_vec();
        behind.extend_from_slice(b"GRIB\0\0\x20\x02");
        assert_eq!(detect_from_bytes(&behind), Format::Unknown);
        // A TIFF header at byte 0 wins over an HDF5 signature after it.
        let mut tiff_first = signature_at(512, 1024);
        tiff_first[..8].copy_from_slice(TIFF_LE);
        assert_eq!(detect_from_bytes(&tiff_first), Format::GeoTiff);
    }

    /// The first 241 bytes of DWD's SYNOP bulletin file, `dwd_synop.bufr` in
    /// `fieldglass-bufr`'s fixtures: four `NIL` bulletins and then one that
    /// holds BUFR, each behind an FTP length and format identifier `00`, a
    /// starting line and an abbreviated heading, through the first message's
    /// section 0.
    const DWD_SYNOP_HEAD: &[u8] =
        b"0000003800\x01\r\r\n035\r\r\nISGD81 AMDN 110000\r\r\nNIL\r\r\n\x03\
        0000003800\x01\r\r\n036\r\r\nISGD82 AMDN 110000\r\r\nNIL\r\r\n\x03\
        0000003800\x01\r\r\n037\r\r\nISGD83 AMDN 110000\r\r\nNIL\r\r\n\x03\
        0000003800\x01\r\r\n038\r\r\nISGD84 AMDN 110000\r\r\nNIL\r\r\n\x03\
        0000042100\x01\r\r\n039\r\r\nISGD86 AMDN 110000\r\r\nBUFR\x00\x01\x82\x04";

    /// A starting line, `heading` and its line end, then `text`, and the
    /// end-of-message signal (WMO-No. 386, Part II, 2.3).
    fn message(heading: &str, text: &[u8]) -> Vec<u8> {
        let mut out = b"\x01\r\r\n123\r\r\n".to_vec();
        out.extend_from_slice(heading.as_bytes());
        out.extend_from_slice(b"\r\r\n");
        out.extend_from_slice(text);
        out.extend_from_slice(b"\r\r\n\x03");
        out
    }

    /// `body` behind an FTP length field and format identifier `id`
    /// (Attachment II-15).
    fn enveloped(id: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!("{:08}{id}", body.len()).into_bytes();
        out.extend_from_slice(body);
        out
    }

    /// A `NIL` bulletin as DWD sends it: envelope, starting line, heading,
    /// `NIL`, end of message. 48 bytes.
    fn nil_bulletin() -> Vec<u8> {
        enveloped(
            "00",
            b"\x01\r\r\n035\r\r\nISGD81 AMDN 110000\r\r\nNIL\r\r\n\x03",
        )
    }

    /// The same without a starting line or end of message, format `01`.
    /// 40 bytes.
    fn nil_bulletin_01() -> Vec<u8> {
        enveloped("01", b"\r\r\nISGD81 AMDN 110000\r\r\nNIL\r\r\n")
    }

    /// A `NIL` bulletin of a heading alone, with no envelope. 27 bytes.
    const NIL_HEADING_ONLY: &[u8] = b"ISGD81 AMDN 110000\r\r\nNIL\r\r\n";

    /// A BUFR edition 4 section 0 that states an eight-byte message, so a
    /// length field around it holds it.
    const BUFR_STUB: [u8; 8] = *b"BUFR\0\0\x08\x04";

    /// `prefix` and then [`BUFR_STUB`].
    fn then_bufr(prefix: &[u8]) -> Vec<u8> {
        let mut out = prefix.to_vec();
        out.extend_from_slice(&BUFR_STUB);
        out
    }

    #[test]
    fn dwd_s_bulletin_file_is_bufr_behind_its_nil_bulletins() {
        assert_eq!(detect_from_bytes(DWD_SYNOP_HEAD), Format::Bufr);
        // Cut anywhere before the end of section 0, the head is not enough
        // to say, and no cut panics.
        for len in 0..DWD_SYNOP_HEAD.len() {
            assert_eq!(
                detect_from_bytes(&DWD_SYNOP_HEAD[..len]),
                Format::Unknown,
                "{len}"
            );
        }
    }

    #[test]
    fn every_framing_the_manual_gives_is_read() {
        let heading = "ISMD01 EDZW 110000";
        let cases: Vec<(&str, Vec<u8>)> = vec![
            // A heading alone, as a file saved from a feed often starts.
            ("heading", then_bufr(b"ISMD01 EDZW 110000\r\r\n")),
            // The same with the line end 2.3.2.1 puts before it.
            (
                "line end and heading",
                then_bufr(b"\r\r\nISMD01 EDZW 110000\r\r\n"),
            ),
            // A BBB indicator after the date-time group.
            ("BBB", then_bufr(b"ISMD01 EDZW 110000 RRA\r\r\n")),
            ("segment", then_bufr(b"ISMD01 EDZW 110000 PAB\r\r\n")),
            // A starting line with no envelope; then with five digits, and
            // with a fixed combination of three characters (2.3.1.2).
            (
                "starting line",
                then_bufr(b"\x01\r\r\n035\r\r\nISMD01 EDZW 110000\r\r\n"),
            ),
            (
                "five digits",
                then_bufr(b"\x01\r\r\n00035\r\r\nISMD01 EDZW 110000\r\r\n"),
            ),
            (
                "three characters",
                then_bufr(b"\x01\r\r\nA/B\r\r\nISMD01 EDZW 110000\r\r\n"),
            ),
            // FTP, with and without the starting line; the socket envelope.
            ("ftp 00", enveloped("00", &message(heading, &BUFR_STUB))),
            (
                "ftp 01",
                enveloped("01", &then_bufr(b"\r\r\nISMD01 EDZW 110000\r\r\n")),
            ),
            ("socket BI", enveloped("BI", &message(heading, &BUFR_STUB))),
            ("socket AN", enveloped("AN", &message(heading, &BUFR_STUB))),
            ("socket FX", enveloped("FX", &message(heading, &BUFR_STUB))),
            // NIL bulletins of either FTP form, then the message.
            ("nil 01", {
                let mut b = nil_bulletin_01();
                b.extend(enveloped(
                    "01",
                    &then_bufr(b"\r\r\nISMD01 EDZW 110000\r\r\n"),
                ));
                b
            }),
            ("nil without envelope", {
                let mut b = b"\x01\r\r\n035\r\r\nISGD81 AMDN 110000\r\r\nNIL\r\r\n\x03".to_vec();
                b.extend(message(heading, &BUFR_STUB));
                b
            }),
        ];
        for (name, bytes) in cases {
            assert_eq!(detect_from_bytes(&bytes), Format::Bufr, "{name}");
        }
    }

    /// GRIB travels the GTS in the same bulletins, and its readers scan for
    /// their marker as the BUFR one does, so the same framing is read.
    #[test]
    fn grib_behind_a_heading_is_its_edition() {
        let framed = |section_0: &[u8]| {
            let mut b = nil_bulletin();
            b.extend(enveloped("00", &message("HTXA50 KWBC 110000", section_0)));
            b
        };
        assert_eq!(
            detect_from_bytes(&framed(b"GRIB\0\0\x08\x01")),
            Format::Grib1
        );
        assert_eq!(
            detect_from_bytes(&framed(b"GRIB\0\0\x08\x02")),
            Format::Grib2
        );
        // A marker with an edition no reader has is the answer, as at byte 0.
        assert_eq!(
            detect_from_bytes(&framed(b"GRIB\0\0\x08\x03")),
            Format::Unknown
        );
        assert_eq!(
            detect_from_bytes(&framed(&bufr_section_0(5))),
            Format::Unknown
        );
    }

    /// Each part of the framing out of shape, one at a time: none of these is
    /// read as BUFR, though every one has a section 0 right after it.
    #[test]
    fn framing_out_of_shape_is_unknown() {
        let cases: &[(&str, &[u8])] = &[
            ("lf line end", b"ISMD01 EDZW 110000\n"),
            ("cr lf line end", b"ISMD01 EDZW 110000\r\n"),
            ("lowercase T1T2A1A2", b"iSMD01 EDZW 110000\r\r\n"),
            ("digit in T1T2A1A2", b"ISM101 EDZW 110000\r\r\n"),
            ("letter in ii", b"ISMD0A EDZW 110000\r\r\n"),
            ("no space after ii", b"ISMD01EDZW 110000\r\r\n"),
            ("two spaces", b"ISMD01  EDZW 110000\r\r\n"),
            ("lowercase CCCC", b"ISMD01 EDzW 110000\r\r\n"),
            ("short CCCC", b"ISMD01 EDZ 110000\r\r\n"),
            ("no space after CCCC", b"ISMD01 EDZW110000\r\r\n"),
            ("day 0", b"ISMD01 EDZW 000000\r\r\n"),
            ("day 32", b"ISMD01 EDZW 320000\r\r\n"),
            ("hour 24", b"ISMD01 EDZW 112400\r\r\n"),
            ("minute 60", b"ISMD01 EDZW 110060\r\r\n"),
            ("short date-time", b"ISMD01 EDZW 11000\r\r\n"),
            ("BBB of digits", b"ISMD01 EDZW 110000 RR1\r\r\n"),
            ("short BBB", b"ISMD01 EDZW 110000 RR\r\r\n"),
            ("text before the message", b"ISMD01 EDZW 110000\r\r\nX"),
            ("no line end", b"ISMD01 EDZW 110000"),
            // The starting line: SOH without its line end, a four-digit
            // number, and a control character for one of three.
            ("soh then heading", b"\x01ISMD01 EDZW 110000\r\r\n"),
            (
                "four digits",
                b"\x01\r\r\n0035\r\r\nISMD01 EDZW 110000\r\r\n",
            ),
            (
                "control in nnn",
                b"\x01\r\r\n0\x025\r\r\nISMD01 EDZW 110000\r\r\n",
            ),
            // A starting line must be followed by the heading's line end.
            (
                "starting line, no line end",
                b"\x01\r\r\n035ISMD01 EDZW 110000\r\r\n",
            ),
            // The envelope: seven digits, an unassigned identifier, `00`
            // without the starting line it promises, `01` with one.
            (
                "seven digits",
                b"000004200\x01\r\r\n039\r\r\nISMD01 EDZW 110000\r\r\n",
            ),
            (
                "identifier 02",
                b"0000042102\x01\r\r\n039\r\r\nISMD01 EDZW 110000\r\r\n",
            ),
            ("00 without SOH", b"0000042100ISMD01 EDZW 110000\r\r\n"),
            (
                "01 with SOH",
                b"0000042101\x01\r\r\n039\r\r\nISMD01 EDZW 110000\r\r\n",
            ),
        ];
        for (name, prefix) in cases {
            assert_eq!(
                detect_from_bytes(&then_bufr(prefix)),
                Format::Unknown,
                "{name}"
            );
        }
    }

    /// Every cut of real framing may still be framing; bytes that already
    /// break it are not, however short.
    #[test]
    fn a_prefix_says_whether_framing_may_follow() {
        for len in 0..=DWD_SYNOP_HEAD.len() {
            assert!(may_start_gts_framing(&DWD_SYNOP_HEAD[..len]), "{len}");
        }
        let heading = then_bufr(b"ISMD01 EDZW 110000 RRA\r\r\n");
        for len in 0..=heading.len() {
            assert!(may_start_gts_framing(&heading[..len]), "{len}");
        }
        for prefix in [
            &b"BBBBBBBB"[..],
            b"\0\0\0\0\0\0\0\0",
            b"GRIB\0\0\0\x09",
            b"CDF\x01\0\0\0\0",
            b"0000042102",
            b"\x01ISMD01",
            b"ISMD0A",
            b"\r\n",
        ] {
            assert!(!may_start_gts_framing(prefix), "{prefix:?}");
        }
    }

    /// NOAAPORT's one space after a three-digit sequence number is read, for
    /// GRIB and BUFR, behind an envelope or not, and in a `NIL` bulletin.
    #[test]
    fn noaaport_s_space_after_the_sequence_number_is_read() {
        let heading = b"\x01\r\r\n123 \r\r\nHTXA50 KWBC 110000\r\r\n";
        for (section_0, format) in [
            (&b"GRIB\0\0\x08\x02"[..], Format::Grib2),
            (b"GRIB\0\0\x08\x01", Format::Grib1),
            (&BUFR_STUB[..], Format::Bufr),
        ] {
            let bytes = [&heading[..], section_0].concat();
            assert_eq!(detect_from_bytes(&bytes), format);
            // Every cut is Unknown, and none panics.
            for len in 0..bytes.len() {
                assert_eq!(detect_from_bytes(&bytes[..len]), Format::Unknown, "{len}");
                assert!(may_start_gts_framing(&bytes[..len]), "{len}");
            }
            assert_eq!(detect_from_bytes(&enveloped("00", &bytes)), format);
            let mut after_nil =
                b"\x01\r\r\n122 \r\r\nISGD81 AMDN 110000\r\r\nNIL\r\r\n\x03".to_vec();
            after_nil.extend_from_slice(&bytes);
            assert_eq!(detect_from_bytes(&after_nil), format);
        }
    }

    /// Nothing but that one space is added: two, a space after a five-digit
    /// or three-character number, or a space with the text a bulletin.
    #[test]
    fn spacing_beyond_noaaport_s_one_space_is_unknown() {
        for (name, line) in [
            ("two spaces", &b"123  "[..]),
            ("five digits", b"00123 "),
            ("three characters", b"A/B "),
            ("two digits and a letter", b"12A "),
            ("tab", b"123\t"),
            ("space before the number", b" 123"),
            ("space and a line feed", b"123 \n"),
        ] {
            let mut bytes = b"\x01\r\r\n".to_vec();
            bytes.extend_from_slice(line);
            bytes.extend_from_slice(b"\r\r\nHTXA50 KWBC 110000\r\r\nGRIB\0\0\x08\x02");
            assert_eq!(detect_from_bytes(&bytes), Format::Unknown, "{name}");
        }
        let mut text = b"\x01\r\r\n123 \r\r\nSMDL01 EDZW 110000\r\r\nAAXX 11001 GRIB".to_vec();
        text.extend_from_slice(b"\0\0\x08\x02\r\r\n\x03");
        assert_eq!(detect_from_bytes(&text), Format::Unknown);
    }

    /// Only a `NIL` bulletin is stepped over: a text bulletin, a NIL with no
    /// end of message, or one whose length field disagrees ends the search.
    #[test]
    fn only_a_nil_bulletin_is_stepped_over() {
        let bufr = enveloped("00", &message("ISMD01 EDZW 110000", &BUFR_STUB));
        let after = |first: Vec<u8>| {
            let mut b = first;
            b.extend_from_slice(&bufr);
            detect_from_bytes(&b)
        };
        assert_eq!(after(nil_bulletin()), Format::Bufr);
        // A SYNOP in text.
        assert_eq!(
            after(enveloped(
                "00",
                &message("SMDL01 EDZW 110000", b"AAXX 11001")
            )),
            Format::Unknown
        );
        // "NIL" with no ETX after a starting line; "NILS"; a length one short.
        let no_etx = b"\x01\r\r\n035\r\r\nISGD81 AMDN 110000\r\r\nNIL\r\r\n".to_vec();
        assert_eq!(after(enveloped("00", &no_etx)), Format::Unknown);
        let nils = b"\x01\r\r\n035\r\r\nISGD81 AMDN 110000\r\r\nNILS\r\r\n\x03".to_vec();
        assert_eq!(after(enveloped("00", &nils)), Format::Unknown);
        let mut short = nil_bulletin();
        short[7] = b'7';
        assert_eq!(after(short), Format::Unknown);
        let mut long = nil_bulletin();
        long[7] = b'9';
        assert_eq!(after(long), Format::Unknown);
        // A huge length is a length that disagrees, not an overflow.
        let mut huge = nil_bulletin();
        huge[..8].copy_from_slice(b"99999999");
        assert_eq!(after(huge), Format::Unknown);
    }

    /// The message's section 0 must end inside [`DETECT_WINDOW`], however
    /// long the buffer: one byte further and it is not looked at.
    #[test]
    fn the_message_must_fit_in_the_detection_window() {
        // NIL bulletins of 40 and 27 bytes, then a framed message: pick
        // counts that put the end of its section 0 at `end`.
        let framed_bufr = enveloped("00", &message("ISMD01 EDZW 110000", &BUFR_STUB));
        let section_0_end = framed_bufr.len() - 4; // before "\r\r\n\x03"
        let file_ending_section_0_at = |end: usize| {
            let target = end - section_0_end;
            let (a, b) = (0..=target / 40)
                .find_map(|a| {
                    let rest = target - 40 * a;
                    rest.is_multiple_of(27).then_some((a, rest / 27))
                })
                .expect("40 and 27 reach every offset this large");
            let mut bytes = Vec::new();
            for _ in 0..a {
                bytes.extend(nil_bulletin_01());
            }
            for _ in 0..b {
                bytes.extend_from_slice(NIL_HEADING_ONLY);
            }
            bytes.extend_from_slice(&framed_bufr);
            assert_eq!(bytes.len() - 4, end);
            bytes.resize(DETECT_WINDOW * 2, 0);
            bytes
        };
        assert_eq!(nil_bulletin_01().len(), 40);
        assert_eq!(NIL_HEADING_ONLY.len(), 27);
        let fits = file_ending_section_0_at(DETECT_WINDOW);
        assert_eq!(detect_from_bytes(&fits), Format::Bufr);
        assert_eq!(detect_from_bytes(&fits[..DETECT_WINDOW]), Format::Bufr);
        let past = file_ending_section_0_at(DETECT_WINDOW + 1);
        assert_eq!(detect_from_bytes(&past), Format::Unknown);
    }

    /// The letters `BUFR` or `GRIB` that no framing leads to are not a
    /// message, and a file another signature names stays that format.
    #[test]
    fn a_marker_without_framing_is_not_a_message() {
        let mut text = b"a note about BUFR files: ".to_vec();
        text.extend_from_slice(&BUFR_STUB);
        assert_eq!(detect_from_bytes(&text), Format::Unknown);
        // A heading inside a file rather than at its start.
        let mut later = b"x".to_vec();
        later.extend(then_bufr(b"ISMD01 EDZW 110000\r\r\n"));
        assert_eq!(detect_from_bytes(&later), Format::Unknown);
        // A classic NetCDF, an HDF5 file and a TIFF holding a framed message.
        let framed = then_bufr(b"ISMD01 EDZW 110000\r\r\n");
        for (head, format) in [
            (&b"CDF\x01\0\0\0\0"[..], Format::NetCdf),
            (&HDF5_SIGNATURE[..], Format::NetCdf),
            (TIFF_LE, Format::GeoTiff),
        ] {
            let mut bytes = head.to_vec();
            bytes.extend_from_slice(&framed);
            assert_eq!(detect_from_bytes(&bytes), format);
        }
    }

    /// A length field must hold the message its section 0 states, past the
    /// framing in front of it; it may hold more, for the end of message.
    #[test]
    fn the_length_field_must_hold_the_message() {
        // DWD's bulletin of the first SYNOP, as the head above: 31 bytes of
        // starting line and heading, then a BUFR message of 386 (0x182).
        let framed = |length: u64, section_0: &[u8]| {
            let mut b = format!("{length:08}00").into_bytes();
            b.extend_from_slice(b"\x01\r\r\n039\r\r\nISGD86 AMDN 110000\r\r\n");
            b.extend_from_slice(section_0);
            b
        };
        let bufr = b"BUFR\x00\x01\x82\x04";
        assert_eq!(detect_from_bytes(&framed(31 + 386, bufr)), Format::Bufr);
        assert_eq!(detect_from_bytes(&framed(421, bufr)), Format::Bufr);
        assert_eq!(detect_from_bytes(&framed(31 + 385, bufr)), Format::Unknown);
        assert_eq!(detect_from_bytes(&framed(38, bufr)), Format::Unknown);
        // The largest field, 99999999: a GRIB2 message that ends at its end
        // fits, one a byte longer does not, and a length that would overflow
        // is too long rather than a panic.
        let grib2 = |n: u64| {
            let mut b = *b"GRIB\0\0\0\x02\0\0\0\0\0\0\0\0";
            b[8..].copy_from_slice(&n.to_be_bytes());
            b
        };
        let most = 99_999_999;
        assert_eq!(
            detect_from_bytes(&framed(most, &grib2(most - 31))),
            Format::Grib2
        );
        assert_eq!(
            detect_from_bytes(&framed(most, &grib2(most - 30))),
            Format::Unknown
        );
        assert_eq!(
            detect_from_bytes(&framed(most, &grib2(u64::MAX))),
            Format::Unknown
        );
        // GRIB1 states its length in the same three octets as BUFR.
        let grib1 = b"GRIB\0\0\x20\x01";
        assert_eq!(detect_from_bytes(&framed(31 + 0x20, grib1)), Format::Grib1);
        assert_eq!(
            detect_from_bytes(&framed(31 + 0x1f, grib1)),
            Format::Unknown
        );
        // A large GRIB1 message in eccodes' encoding, its top bit set, is not
        // checked: a true length of 8,388,700 is written 0x800000 | 69906,
        // which as a plain number is 8,458,514.
        let large = 0x80_0000 | (8_388_700u64 - 4).div_ceil(120);
        assert_eq!(large, 8_458_514);
        let mut grib1_large = *b"GRIB\0\0\0\x01";
        grib1_large[4..7].copy_from_slice(&large.to_be_bytes()[5..]);
        assert_eq!(
            detect_from_bytes(&framed(31 + 8_388_700, &grib1_large)),
            Format::Grib1
        );
        // BUFR editions 0 and 1 state no total length, so there is nothing
        // to check; edition 2 states one.
        let edition = |e: u8| [b'B', b'U', b'F', b'R', 0, 0x01, 0x82, e];
        assert_eq!(detect_from_bytes(&framed(38, &edition(1))), Format::Bufr);
        assert_eq!(detect_from_bytes(&framed(38, &edition(2))), Format::Unknown);
        // A GRIB2 section 0 cut before its length is not checked.
        assert_eq!(
            detect_from_bytes(&framed(38, b"GRIB\0\0\0\x02")),
            Format::Grib2
        );
        // With no length field there is nothing to check.
        let mut bare = b"ISGD86 AMDN 110000\r\r\n".to_vec();
        bare.extend_from_slice(bufr);
        assert_eq!(detect_from_bytes(&bare), Format::Bufr);
    }

    /// A source that counts the bytes it serves.
    struct Counting {
        bytes: Vec<u8>,
        served: std::sync::atomic::AtomicU64,
    }

    impl Counting {
        fn new(bytes: Vec<u8>) -> Self {
            Self {
                bytes,
                served: 0.into(),
            }
        }

        fn served(&self) -> u64 {
            self.served.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    impl ByteSource for Counting {
        fn size(&self) -> u64 {
            self.bytes.size()
        }

        fn read(
            &self,
            range: crate::bytes::ByteRange,
        ) -> Result<std::borrow::Cow<'_, [u8]>, FieldglassError> {
            let got = self.bytes.read(range)?;
            self.served
                .fetch_add(got.len() as u64, std::sync::atomic::Ordering::Relaxed);
            Ok(got)
        }
    }

    /// [`detect_from_source`] answers as [`detect_from_bytes`] on the first
    /// [`DETECT_WINDOW`] bytes, and reads the window only for a prefix that
    /// may start framing.
    #[test]
    fn detecting_from_a_source_answers_as_from_its_window() {
        let mut framed = DWD_SYNOP_HEAD.to_vec();
        framed.resize(DETECT_WINDOW + 100, 0);
        let mut userblock = vec![0; 4096 + 64];
        userblock[4096..4104].copy_from_slice(&HDF5_SIGNATURE);
        let mut nil_only = nil_bulletin();
        nil_only.resize(64, 0);
        for bytes in [
            framed.clone(),
            userblock,
            nil_only,
            vec![b'B'; DETECT_WINDOW + 100],
            b"GRIB\0\0\0\x02".to_vec(),
            DWD_SYNOP_HEAD[..20].to_vec(),
            Vec::new(),
        ] {
            let source = Counting::new(bytes.clone());
            let window = &bytes[..bytes.len().min(DETECT_WINDOW)];
            assert_eq!(
                detect_from_source(&source).expect("reads"),
                detect_from_bytes(window)
            );
        }
        let source = Counting::new(framed);
        assert_eq!(detect_from_source(&source).expect("reads"), Format::Bufr);
        // A file that is none of the formats and can't be framing costs the
        // eight bytes and the HDF5 probes, not the window.
        let source = Counting::new(vec![0x42; 1 << 16]);
        assert_eq!(detect_from_source(&source).expect("reads"), Format::Unknown);
        assert_eq!(source.served(), 8 + 7 * 8);
    }

    /// A window read cut short is an error, not [`Format::Unknown`].
    #[test]
    fn a_short_window_read_is_an_error() {
        let mut framed = DWD_SYNOP_HEAD.to_vec();
        framed.resize(DETECT_WINDOW + 100, 0);
        let cut = crate::testing::CutOff::new(framed, 100);
        assert!(matches!(
            detect_from_source(&cut),
            Err(FieldglassError::ShortRead { .. })
        ));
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
