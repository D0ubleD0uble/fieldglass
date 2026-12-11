//! N, the number of products a statistic combines (PDS octets 22-23), and the
//! display that reads it (#1623).

use std::borrow::Cow;
use std::cell::Cell;

use fieldglass_core::{ByteRange, ByteSource, FieldglassError};
use fieldglass_grib1::{Grib1Reader, forecast_display, forecast_display_with_number_included};

const FIXTURE: &[u8] = include_bytes!("fixtures/j_consecutive_latlon.grib1");

/// The fixture with PDS octets 19-21 (P1, P2, time range) and 22-23 (N)
/// restamped, after `lead` bytes that are no GRIB message. Section 0 is 8
/// octets, so PDS octet n sits at 8 + n - 1 from the message's start.
fn stamped(lead: usize, time_range: u8, p1: u8, p2: u8, n: [u8; 2]) -> Vec<u8> {
    let mut bytes = vec![0u8; lead];
    bytes.extend_from_slice(FIXTURE);
    let at = |octet: usize| lead + 8 + octet - 1;
    bytes[at(19)] = p1;
    bytes[at(20)] = p2;
    bytes[at(21)] = time_range;
    bytes[at(22)..=at(23)].copy_from_slice(&n);
    bytes
}

#[test]
fn n_is_the_16_bit_value_of_octets_22_and_23() {
    // Octet 22 is the high byte. The fixture leaves both at 0, as a message
    // that is no statistic writes them.
    let reader = Grib1Reader::from_bytes(FIXTURE.to_vec()).expect("reader");
    assert_eq!(reader.number_included(0).expect("reads"), 0);
    let reader = Grib1Reader::from_bytes(stamped(0, 113, 6, 6, [0x01, 0x02])).expect("reader");
    assert_eq!(reader.number_included(0).expect("reads"), 0x0102);
    let reader = Grib1Reader::from_bytes(stamped(0, 113, 6, 6, [0xFF, 0xFF])).expect("reader");
    assert_eq!(reader.number_included(0).expect("reads"), 0xFFFF);
}

#[test]
fn n_is_read_where_the_message_starts_in_the_file() {
    // A message that does not start the file, found by the scan or named by
    // its offset, reads its own octets rather than the file's first ones.
    let bytes = stamped(13, 113, 6, 0, [0x00, 0x01]);
    let scanned = Grib1Reader::from_bytes(bytes.clone()).expect("reader");
    assert_eq!(scanned.messages[0].byte_offset, 13);
    assert_eq!(scanned.number_included(0).expect("reads"), 1);
    let at = Grib1Reader::from_message_at(bytes, 13).expect("reader");
    assert_eq!(at.number_included(0).expect("reads"), 1);
}

#[test]
fn an_index_past_the_end_is_an_error() {
    let reader = Grib1Reader::from_bytes(FIXTURE.to_vec()).expect("reader");
    assert!(reader.number_included(1).is_err());
}

#[test]
fn only_the_display_given_n_reads_one_product() {
    let reader = Grib1Reader::from_bytes(stamped(0, 113, 6, 0, [0, 1])).expect("reader");
    let pds = &reader.messages[0].pds;
    let n = reader.number_included(0).expect("reads");
    assert_eq!(
        forecast_display_with_number_included(pds, n),
        "average of one +6h forecast"
    );
    // `forecast_display` has no N, so it shows the step of 0 raw, as 0.6.1
    // did, and so does the hours number without N.
    assert_eq!(forecast_display(pds), "time range 113, P1 6h, P2 0h");
    assert_eq!(fieldglass_grib1::forecast_hours(pds), None);
    // Any other N shows what `forecast_display` shows.
    for n in [0u16, 2, 0xFFFF] {
        assert_eq!(
            forecast_display_with_number_included(pds, n),
            forecast_display(pds),
            "N {n}"
        );
    }
}

/// A source that counts the reads made of it after the scan.
struct Counting {
    bytes: Vec<u8>,
    reads: Cell<usize>,
}

impl ByteSource for Counting {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read(&self, range: ByteRange) -> Result<Cow<'_, [u8]>, FieldglassError> {
        self.reads.set(self.reads.get() + 1);
        let start = usize::try_from(range.start).expect("fits");
        let end = start + usize::try_from(range.len).expect("fits");
        self.bytes
            .get(start..end)
            .map(Cow::Borrowed)
            .ok_or_else(|| FieldglassError::Parse(format!("{range:?} is past the end")))
    }
}

/// The scan already holds the PDS, so N comes from what it recorded, not a
/// second read per message: over a range source that does not keep the
/// scan's window, that read was one more request per listed message (#1684).
#[test]
fn n_costs_no_read_after_the_scan() {
    let mut bytes = stamped(0, 113, 6, 0, [0x00, 0x01]);
    bytes.extend_from_slice(&stamped(0, 113, 6, 6, [0x01, 0x02]));
    let source = Counting {
        bytes,
        reads: Cell::new(0),
    };
    let reader = Grib1Reader::from_source(source).expect("reader");
    assert_eq!(reader.message_count(), 2);
    reader.source().reads.set(0);
    assert_eq!(reader.number_included(0).expect("reads"), 1);
    assert_eq!(reader.number_included(1).expect("reads"), 0x0102);
    assert_eq!(reader.source().reads.get(), 0, "no read after the scan");

    // A reader named at one message's offset records it too.
    let reader = Grib1Reader::from_message_at(
        Counting {
            bytes: stamped(13, 113, 6, 0, [0x00, 0x07]),
            reads: Cell::new(0),
        },
        13,
    )
    .expect("reader");
    reader.source().reads.set(0);
    assert_eq!(reader.number_included(0).expect("reads"), 7);
    assert_eq!(reader.source().reads.get(), 0, "no read after the scan");
}

/// `messages` is public, so a caller can change it after the scan. N then
/// follows the message now at that index, read from where it starts, never
/// a recorded value of the message that used to be there.
#[test]
fn n_follows_a_message_list_the_caller_changed() {
    let mut bytes = stamped(0, 113, 6, 0, [0x00, 0x01]);
    bytes.extend_from_slice(&stamped(0, 113, 6, 6, [0x01, 0x02]));
    let mut reader = Grib1Reader::from_bytes(bytes).expect("reader");
    reader.messages.remove(0);
    assert_eq!(reader.number_included(0).expect("reads"), 0x0102);
}
