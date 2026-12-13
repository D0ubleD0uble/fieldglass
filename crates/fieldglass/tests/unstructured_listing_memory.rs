//! What listing a file with crafted ICON coordinates may cost (#420).
//!
//! Listing a §3.101 field places it when the file holds its CLAT and CLON,
//! so a listing decodes the coordinates and builds their index. A header
//! declares the point count, so a small crafted file could ask for a great
//! deal. The bound held here: listing costs no more than one ordinary
//! decode of one coordinate message, the decode every reader already makes
//! under its field cap, whatever the point count declares. The index and the
//! values kept are sized by the points that have a value.
//!
//! Each case is a CLAT, a CLON and a field on a grid declaring 4 Mi points,
//! built from the committed ICON-D2 messages with §3's point count and §5 to
//! §7 replaced. A tracking global allocator records the peak of live bytes
//! on this thread while it is armed, so tests on other threads cannot add to
//! it.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use fieldglass::{Placement, Session};

const CLAT: &[u8] = include_bytes!("../../fieldglass-grib2/tests/fixtures/icon_d2_clat.grib2");
const CLON: &[u8] = include_bytes!("../../fieldglass-grib2/tests/fixtures/icon_d2_clon.grib2");
const T_2M: &[u8] = include_bytes!("../../fieldglass-grib2/tests/fixtures/icon_d2_t_2m.grib2");

/// The declared point count of every crafted grid here.
const POINTS: u32 = 4 * 1024 * 1024;

struct Tracking;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static LIVE: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn note(delta: isize) {
    // `try_with`: the allocator also runs while thread-locals are torn down.
    let _ = ARMED.try_with(|armed| {
        if armed.get() {
            let _ = LIVE.try_with(|live| {
                live.set(live.get() + delta);
                let _ = PEAK.try_with(|peak| peak.set(peak.get().max(live.get())));
            });
        }
    });
}

// SAFETY: every method forwards to `System` unchanged; tracking touches only
// const-initialized thread-locals, which never allocate.
unsafe impl GlobalAlloc for Tracking {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size() as isize);
        // SAFETY: the caller's contract for `alloc`, passed through.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size() as isize);
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(new_size as isize - layout.size() as isize);
        // SAFETY: as above.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note(-(layout.size() as isize));
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Tracking = Tracking;

/// The most bytes live at once, counted from zero when `f` starts, while `f`
/// runs on this thread.
fn peak_while<R>(f: impl FnOnce() -> R) -> (isize, R) {
    LIVE.with(|l| l.set(0));
    PEAK.with(|p| p.set(0));
    ARMED.with(|a| a.set(true));
    let result = f();
    ARMED.with(|a| a.set(false));
    (PEAK.with(Cell::get), result)
}

/// The offset of section `number` of the one-message file `bytes`.
fn section(bytes: &[u8], number: u8) -> usize {
    let mut at = 16;
    while bytes[at + 4] != number {
        at += u32::from_be_bytes(bytes[at..at + 4].try_into().expect("4")) as usize;
    }
    at
}

/// A §5 of template 5.0: `present` values, each `reference + X` for an `X`
/// of `bits` bits.
fn simple(present: u32, reference: f32, bits: u8) -> Vec<u8> {
    let mut s5 = vec![0u8; 21];
    s5[0..4].copy_from_slice(&21u32.to_be_bytes());
    s5[4] = 5;
    s5[5..9].copy_from_slice(&present.to_be_bytes());
    s5[11..15].copy_from_slice(&reference.to_be_bytes());
    s5[19] = bits;
    s5
}

/// `bytes` on a grid of `POINTS` points with `s5`, a §6 carrying `bitmap`
/// (packed, one bit a point) or none, and a §7 of `data`.
fn rebuilt(bytes: &[u8], s5: Vec<u8>, bitmap: Option<Vec<u8>>, data: &[u8]) -> Vec<u8> {
    let piece = |n: u8| {
        let at = section(bytes, n);
        let len = u32::from_be_bytes(bytes[at..at + 4].try_into().expect("4")) as usize;
        bytes[at..at + len].to_vec()
    };
    let mut s3 = piece(3);
    s3[6..10].copy_from_slice(&POINTS.to_be_bytes());
    let s6 = match bitmap {
        None => vec![0, 0, 0, 6, 6, 255],
        Some(packed) => {
            let len = 6 + packed.len() as u32;
            [len.to_be_bytes().to_vec(), vec![6, 0], packed].concat()
        }
    };
    let s7 = [
        (5 + data.len() as u32).to_be_bytes().to_vec(),
        vec![7],
        data.to_vec(),
    ]
    .concat();
    let body = [
        piece(1),
        piece(2),
        s3,
        piece(4),
        s5,
        s6,
        s7,
        b"7777".to_vec(),
    ]
    .concat();
    let total = 16 + body.len() as u64;
    [
        b"GRIB\0\0\0\x02".to_vec(),
        total.to_be_bytes().to_vec(),
        body,
    ]
    .concat()
}

/// The field: one constant, which listing never decodes.
fn field() -> Vec<u8> {
    rebuilt(T_2M, simple(POINTS, 280.0, 0), None, &[])
}

/// The peak of one ordinary decode of `message`, the reader's own.
fn decode_peak(message: &[u8]) -> isize {
    let reader = fieldglass_grib2::Grib2Reader::from_bytes(message.to_vec()).expect("opens");
    let (peak, values) = peak_while(|| reader.decode_message_values(0).expect("decodes"));
    assert_eq!(values.len(), POINTS as usize);
    peak
}

/// What listing all three messages of a file holding them costs at its
/// peak, and the placement it reports for the field.
fn listing_peak(lat: &[u8], lon: &[u8]) -> (isize, Placement) {
    let session = Session::open([lat, lon, &field()].concat()).expect("opens");
    peak_while(|| {
        for i in 0..3 {
            session.message_listing(i).expect("lists");
        }
        session.message_listing(2).expect("lists").placement
    })
}

/// The review's file: constant CLAT and CLON under an all-ones bitmap. It
/// gives every point one place, so nothing is decoded: listing holds the
/// header reads and no more. It took 735 MB at 16 Mi points before.
#[test]
fn constant_coordinates_under_a_full_bitmap_cost_nothing_to_list() {
    let all = || Some(vec![0xff; POINTS as usize / 8]);
    let lat = rebuilt(CLAT, simple(POINTS, 50.0, 0), all(), &[]);
    let lon = rebuilt(CLON, simple(POINTS, 10.0, 0), all(), &[]);
    let (peak, placement) = listing_peak(&lat, &lon);
    assert_eq!(placement, Placement::GridUnresolved);
    assert!(peak < 1 << 20, "listing peaked at {peak} bytes");
}

/// A bitmap that marks two points present: the decode is the reader's,
/// sized by the declared count under its field cap, and everything kept
/// after it is sized by the two points. Listing peaks at about one decode;
/// at 16 Mi points it took 690 MB before.
#[test]
fn a_mostly_masked_pair_costs_one_decode_to_list() {
    let mut two = vec![0u8; POINTS as usize / 8];
    two[0] = 0b1100_0000;
    let lat = rebuilt(CLAT, simple(2, 50.0, 8), Some(two.clone()), &[0, 1]);
    let lon = rebuilt(CLON, simple(2, 10.0, 8), Some(two), &[0, 1]);
    let decode = decode_peak(&lat);
    let (peak, placement) = listing_peak(&lat, &lon);
    // Two points in two places: placed, on an index of two.
    assert_eq!(placement, Placement::Placed);
    assert!(
        peak <= decode + decode / 4,
        "listing peaked at {peak} bytes, one decode at {decode}"
    );
}

/// A 1-bit packing with no bitmap: every point present, two values a
/// coordinate, so four places for 4 Mi points. §5 and §6 say so before
/// anything is decoded, so listing holds the header reads and no more. At
/// 16 Mi points it took 545 MB when both halves were decoded first.
#[test]
fn a_one_bit_pair_is_refused_before_decoding() {
    let data = vec![0b0101_0101; POINTS as usize / 8];
    let lat = rebuilt(CLAT, simple(POINTS, 50.0, 1), None, &data);
    let lon = rebuilt(CLON, simple(POINTS, 10.0, 1), None, &data);
    let (peak, placement) = listing_peak(&lat, &lon);
    assert_eq!(placement, Placement::GridUnresolved);
    assert!(peak < 1 << 20, "listing peaked at {peak} bytes");

    // Attached, the same pair is refused in the decode's words, as cheaply.
    let mut session = Session::open(field()).expect("opens");
    let (peak, refused) = peak_while(|| session.attach_grid([lat, lon].concat()));
    let message = refused.expect_err("refused").to_string();
    assert!(
        message.contains("at most 2 latitudes and 2 longitudes, fewer than one place a point"),
        "{message}"
    );
    // The attached bytes are copied in once; nothing is decoded.
    assert!(
        peak < 2 * data.len() as isize + (1 << 20),
        "attaching peaked at {peak} bytes"
    );
}
