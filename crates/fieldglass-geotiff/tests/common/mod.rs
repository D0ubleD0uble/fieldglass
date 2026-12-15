//! A small TIFF writer for building files the GDAL fixtures can't be: ones
//! that are malformed on purpose, and layouts GDAL doesn't write.
//!
//! Every file has the same shape: the header, then a 64-byte data area that
//! strip and tile offsets can point into ([`data`]), then each IFD followed by
//! its out-of-line values. [`Built`] records where every entry and next-IFD
//! field landed, so a test can overwrite exactly the field it is about.

#![allow(dead_code)]

/// Field types, by their TIFF codes.
pub(crate) const SHORT: u16 = 3;
pub(crate) const LONG: u16 = 4;
pub(crate) const ASCII: u16 = 2;
pub(crate) const DOUBLE: u16 = 12;
pub(crate) const LONG8: u16 = 16;

/// Bytes in the data area after the header.
pub(crate) const DATA_LEN: u64 = 64;

/// Where the data area starts: right after the header.
pub(crate) fn data(big: bool) -> u64 {
    if big { 16 } else { 8 }
}

#[derive(Clone, Copy)]
pub(crate) struct Spec {
    pub(crate) big: bool,
    pub(crate) be: bool,
}

pub(crate) const CLASSIC_LE: Spec = Spec {
    big: false,
    be: false,
};
pub(crate) const CLASSIC_BE: Spec = Spec {
    big: false,
    be: true,
};
pub(crate) const BIG_LE: Spec = Spec {
    big: true,
    be: false,
};
pub(crate) const BIG_BE: Spec = Spec {
    big: true,
    be: true,
};

/// One entry: a tag, a type code, and its values (an `f64`'s bits for a
/// `DOUBLE`, one byte each for `ASCII`).
#[derive(Clone)]
pub(crate) struct E {
    pub(crate) tag: u16,
    pub(crate) kind: u16,
    pub(crate) values: Vec<u64>,
}

pub(crate) fn e(tag: u16, kind: u16, values: &[u64]) -> E {
    E {
        tag,
        kind,
        values: values.to_vec(),
    }
}

pub(crate) fn text(tag: u16, s: &str) -> E {
    let mut values: Vec<u64> = s.bytes().map(u64::from).collect();
    values.push(0);
    E {
        tag,
        kind: ASCII,
        values,
    }
}

/// The four entries a one-strip image needs: `width` x `height`, its single
/// strip the first `len` bytes of the data area.
pub(crate) fn strip_image(spec: Spec, width: u64, height: u64, len: u64) -> Vec<E> {
    vec![
        e(256, LONG, &[width]),
        e(257, LONG, &[height]),
        e(273, LONG, &[data(spec.big)]),
        e(279, LONG, &[len]),
    ]
}

pub(crate) struct Built {
    pub(crate) bytes: Vec<u8>,
    pub(crate) spec: Spec,
    /// Where each IFD starts.
    pub(crate) ifds: Vec<u64>,
    /// Where each IFD's entries start, by IFD then entry.
    pub(crate) entries: Vec<Vec<usize>>,
    /// Where each IFD's next-IFD offset is.
    pub(crate) nexts: Vec<usize>,
}

fn width(kind: u16) -> usize {
    match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        _ => 8,
    }
}

impl Built {
    pub(crate) fn put(&mut self, at: usize, value: u64, bytes: usize) {
        let all = if self.spec.be {
            value.to_be_bytes()
        } else {
            value.to_le_bytes()
        };
        let slice = if self.spec.be {
            &all[8 - bytes..]
        } else {
            &all[..bytes]
        };
        self.bytes[at..at + bytes].copy_from_slice(slice);
    }

    /// Overwrite one IFD's next-IFD offset.
    pub(crate) fn set_next(&mut self, ifd: usize, offset: u64) {
        let at = self.nexts[ifd];
        let n = if self.spec.big { 8 } else { 4 };
        self.put(at, offset, n);
    }

    /// Overwrite one entry's count field.
    pub(crate) fn set_count(&mut self, ifd: usize, entry: usize, count: u64) {
        let at = self.entries[ifd][entry] + 4;
        let n = if self.spec.big { 8 } else { 4 };
        self.put(at, count, n);
    }

    /// Overwrite one entry's value field (the inline value or the offset).
    pub(crate) fn set_value_field(&mut self, ifd: usize, entry: usize, value: u64) {
        let (at, n) = if self.spec.big {
            (self.entries[ifd][entry] + 12, 8)
        } else {
            (self.entries[ifd][entry] + 8, 4)
        };
        self.put(at, value, n);
    }

    /// Overwrite an IFD's entry-count field.
    pub(crate) fn set_entry_count(&mut self, ifd: usize, count: u64) {
        let at = self.ifds[ifd] as usize;
        let n = if self.spec.big { 8 } else { 2 };
        self.put(at, count, n);
    }
}

/// Lay out a file with these IFDs, chained in order, each IFD's entries
/// sorted by tag as TIFF asks (a stable sort, so a tag given twice keeps its
/// order). [`Built::entries`] stays indexed by the order the entries were
/// given.
pub(crate) fn build(spec: Spec, ifds: &[Vec<E>]) -> Built {
    lay_out(spec, ifds, true)
}

/// As [`build`], with each IFD's entries in the order given, sorted or not.
#[allow(dead_code)] // Not every test binary builds an unsorted file.
pub(crate) fn build_as_given(spec: Spec, ifds: &[Vec<E>]) -> Built {
    lay_out(spec, ifds, false)
}

fn lay_out(spec: Spec, ifds: &[Vec<E>], sort: bool) -> Built {
    let mut b = Built {
        bytes: Vec::new(),
        spec,
        ifds: Vec::new(),
        entries: Vec::new(),
        nexts: Vec::new(),
    };
    let order: &[u8] = if spec.be { b"MM" } else { b"II" };
    b.bytes.extend_from_slice(order);
    if spec.big {
        b.bytes.extend_from_slice(&[0; 14]);
        b.put(2, 43, 2);
        b.put(4, 8, 2);
    } else {
        b.bytes.extend_from_slice(&[0; 6]);
        b.put(2, 42, 2);
    }
    // The data area: a recognizable ramp.
    b.bytes.extend((0..DATA_LEN).map(|i| i as u8));
    let (count_len, entry_len, inline, next_len) = if spec.big {
        (8, 20, 8, 8)
    } else {
        (2, 12, 4, 4)
    };
    let mut previous_next: Option<usize> = None;
    for entries in ifds {
        if b.bytes.len() % 2 == 1 {
            b.bytes.push(0);
        }
        let at = b.bytes.len();
        match previous_next {
            None => {
                let first_field = if spec.big { 8 } else { 4 };
                b.put(first_field, at as u64, if spec.big { 8 } else { 4 });
            }
            Some(field) => b.put(field, at as u64, next_len),
        }
        b.ifds.push(at as u64);
        b.bytes
            .resize(at + count_len + entries.len() * entry_len + next_len, 0);
        b.put(at, entries.len() as u64, count_len);
        let mut order: Vec<usize> = (0..entries.len()).collect();
        if sort {
            order.sort_by_key(|&i| entries[i].tag);
        }
        let mut positions = vec![0; entries.len()];
        for (slot, &given) in order.iter().enumerate() {
            let entry = &entries[given];
            let pos = at + count_len + slot * entry_len;
            positions[given] = pos;
            b.put(pos, u64::from(entry.tag), 2);
            b.put(pos + 2, u64::from(entry.kind), 2);
            let count_field = if spec.big { 8 } else { 4 };
            b.put(pos + 4, entry.values.len() as u64, count_field);
            let w = width(entry.kind);
            let mut payload = Vec::new();
            for &v in &entry.values {
                let all = if spec.be {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                };
                payload.extend_from_slice(if spec.be { &all[8 - w..] } else { &all[..w] });
            }
            let value_at = pos + 4 + count_field;
            if payload.len() <= inline {
                b.bytes[value_at..value_at + payload.len()].copy_from_slice(&payload);
            } else {
                if b.bytes.len() % 2 == 1 {
                    b.bytes.push(0);
                }
                let off = b.bytes.len() as u64;
                b.bytes.extend_from_slice(&payload);
                b.put(value_at, off, inline);
            }
        }
        let next_field = at + count_len + entries.len() * entry_len;
        b.nexts.push(next_field);
        previous_next = Some(next_field);
        b.entries.push(positions);
    }
    b
}

/// The least of `runs` timings each of `small` and `big`, taken alternately
/// (small, big, small, big, ...), so a burst of load on the machine falls on
/// both sides and not on one. The least is the run a busy runner, or a
/// coverage build, disturbed least.
/// If the least big run so far, after the second round or any later one, is
/// already over `give_up` times the least small run (taken as at least 2 ms),
/// the rounds stop there:
/// the caller's assertion fails on those timings at once, instead of the
/// remaining rounds running a regression that takes minutes each, which under
/// a slow coverage job would end in the job's timeout and not in the
/// assertion.
pub(crate) fn alternating<S, B>(
    runs: u32,
    give_up: u32,
    mut small: impl FnMut() -> S,
    mut big: impl FnMut() -> B,
) -> (std::time::Duration, std::time::Duration) {
    use std::time::{Duration, Instant};
    let (mut least_small, mut least_big) = (Duration::MAX, Duration::MAX);
    for round in 1..=runs {
        let start = Instant::now();
        std::hint::black_box(small());
        least_small = least_small.min(start.elapsed());
        let start = Instant::now();
        std::hint::black_box(big());
        least_big = least_big.min(start.elapsed());
        if round >= 2 && least_big > least_small.max(Duration::from_millis(2)) * give_up {
            break;
        }
    }
    (least_small, least_big)
}

/// Work that grows `k` times in size must not cost much more than `k` times
/// the time: a linear cost gives a ratio near `k`, a sort a little over it,
/// and a quadratic one near `k * k`, so the ceiling is three times `k`. With
/// `k` of 8 that is 24 against 64. The ratio is of two timings from this run
/// on this machine, so a slow or instrumented runner moves both. The 2 ms
/// floor on the small timing keeps a case too quick to measure from making
/// the ratio noise; it raises the ceiling when it applies, and the failure
/// message prints the ceiling that was used.
#[track_caller]
pub(crate) fn assert_scales_linearly(
    what: &str,
    k: u32,
    small: std::time::Duration,
    big: std::time::Duration,
) {
    let floor = std::time::Duration::from_millis(2);
    let ceiling = small.max(floor) * (3 * k);
    println!(
        "margin {}: {:.2}",
        what,
        ceiling.as_secs_f64() / big.as_secs_f64()
    );
    assert!(
        big <= ceiling,
        "{what}: {k}x the input took {big:?} against {small:?} for the first, over the \
         {ceiling:?} that three times a linear cost allows"
    );
}
