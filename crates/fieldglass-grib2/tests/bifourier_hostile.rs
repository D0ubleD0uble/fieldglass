//! A bi-Fourier message whose truncation disagrees with §5, or whose §7 is
//! too short for it, is refused before anything proportional to the
//! truncation is allocated (#849).
//!
//! The seed is the committed fuzz input
//! `fuzz/corpus/decode/constant_field_bifourier_ellipse_wide.grib2` (145
//! bytes; provenance in `fuzz/README.md`), read from its copy in
//! `tests/fuzz_seeds/` so the published crate carries it (#926): an ellipse
//! truncation N = 16,783,359, M = 0, with §5 declaring 80 coefficients. Its
//! limit array alone is 134 MB, so the reader used to spend that and about
//! 0.3 s before the count refused it.
//!
//! A tracking global allocator records the largest single allocation, only
//! while this thread has armed it, so tests on other threads cannot add to it.
//! The message is parsed before arming.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use fieldglass_grib2::Grib2Reader;

struct Tracking;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static LARGEST: Cell<usize> = const { Cell::new(0) };
}

fn note(size: usize) {
    // `try_with`: the allocator also runs while thread-locals are torn down.
    let _ = ARMED.try_with(|armed| {
        if armed.get() {
            let _ = LARGEST.try_with(|largest| largest.set(largest.get().max(size)));
        }
    });
}

// SAFETY: every method forwards to `System` unchanged; tracking touches only
// const-initialized thread-locals, which never allocate.
unsafe impl GlobalAlloc for Tracking {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: the caller's contract for `alloc`, passed through.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note(new_size);
        // SAFETY: as above.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Tracking = Tracking;

/// The largest single allocation made on this thread while `f` runs.
fn largest_allocation_in<R>(f: impl FnOnce() -> R) -> (usize, R) {
    LARGEST.with(|l| l.set(0));
    ARMED.with(|a| a.set(true));
    let result = f();
    ARMED.with(|a| a.set(false));
    (LARGEST.with(Cell::get), result)
}

#[test]
fn wide_ellipse_seed_is_refused_before_its_layout_is_allocated() {
    // Embedded rather than read at run time: the wasm32-wasip1 run preopens
    // only the working directory and its parent.
    let bytes = include_bytes!("fuzz_seeds/constant_field_bifourier_ellipse_wide.grib2").to_vec();
    let reader = Grib2Reader::from_bytes(bytes).expect("parse");
    let bf = reader.messages()[0]
        .gds()
        .bifourier()
        .expect("§3 bi-Fourier");
    assert_eq!(
        (bf.bif_i, bf.bif_j, bf.truncation_type),
        (16_783_359, 0, 88)
    );

    let (largest, result) = largest_allocation_in(|| reader.decode_bifourier_message(0));
    let err = result.expect_err("§5 disagrees with the truncation");
    assert!(
        format!("{err:?}").contains("reconstructs 67133440 coefficients but §5 declares 80"),
        "{err:?}"
    );
    // The limit array would be 8·(N+1) = 134,266,880 bytes. Nothing near the
    // truncation's size may be allocated; the error message is the largest.
    assert!(largest < 4096, "largest allocation {largest} bytes");
}

#[test]
fn matching_count_with_an_empty_section_7_is_refused_before_its_layout() {
    // The seed with its axes swapped and §5 set to match: an ellipse with
    // N = 0 and M = 16,783,359 holds one pair per row, 4·(M+1) coefficients,
    // so the count agrees and only §7's length can refuse it. Its full limit
    // array would again be 8·(M+1) bytes.
    //
    // Reached through the reader by editing the seed's bytes: §3 (at octet
    // 38) holds the truncation as `bif_i` then `bif_j`, four octets each from
    // section octet 16, and §5 (at octet 96) its value count at section octets
    // 6-9. The seed's §7 is already the bare five-octet header.
    let mut bytes =
        include_bytes!("fuzz_seeds/constant_field_bifourier_ellipse_wide.grib2").to_vec();
    let (gds, drs) = (37, 95);
    assert_eq!(bytes[gds + 4], 3, "§3 where the seed has it");
    assert_eq!(bytes[drs + 4], 5, "§5 where the seed has it");
    let bif_i: [u8; 4] = bytes[gds + 15..gds + 19].try_into().expect("4");
    let bif_j: [u8; 4] = bytes[gds + 19..gds + 23].try_into().expect("4");
    bytes[gds + 15..gds + 19].copy_from_slice(&bif_j);
    bytes[gds + 19..gds + 23].copy_from_slice(&bif_i);
    bytes[drs + 5..drs + 9].copy_from_slice(&67_133_440u32.to_be_bytes());
    let reader = Grib2Reader::from_bytes(bytes).expect("parse");
    let bf = reader.messages()[0]
        .gds()
        .bifourier()
        .expect("§3 bi-Fourier");
    assert_eq!(
        (bf.bif_i, bf.bif_j, bf.truncation_type),
        (0, 16_783_359, 88)
    );
    let (largest, result) = largest_allocation_in(|| reader.decode_bifourier_message(0));
    let err = result.expect_err("§7 is empty");
    assert!(format!("{err:?}").contains("§7 holds only 0"), "{err:?}");
    assert!(largest < 4096, "largest allocation {largest} bytes");
}
