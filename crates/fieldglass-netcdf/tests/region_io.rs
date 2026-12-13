//! A region read reads the region (#939): its own bytes in a classic file or a
//! contiguous dataset, the chunks it overlaps in a chunked one, and nothing
//! else. `region_reads.rs` proves the values; this proves the cost, through a
//! source that records what it is asked for.
//!
//! The HDF5 cases (chunked, contiguous, the chunk memo) pick datasets by their
//! storage layout, which the public reader does not show, so they live with
//! the region arithmetic in `src/region.rs` (#1076).

use std::ops::Range;

use fieldglass_core::testing::Recording;
use fieldglass_netcdf::{NcType, NetcdfBacking, NetcdfReader};

/// Deterministic boxes inside a shape: every axis whole, each corner cell, and
/// a spread of sub-ranges.
fn regions(shape: &[u64]) -> Vec<Vec<Range<u64>>> {
    let mut out = vec![shape.iter().map(|&n| 0..n).collect::<Vec<_>>()];
    if shape.iter().all(|&n| n > 0) {
        out.push(shape.iter().map(|_| 0..1).collect());
        out.push(shape.iter().map(|&n| n - 1..n).collect());
        for k in 1..6u64 {
            out.push(
                shape
                    .iter()
                    .map(|&n| {
                        let a = (k * 7) % n;
                        let b = (k * 13 + 1) % n;
                        a.min(b)..a.max(b) + 1
                    })
                    .collect(),
            );
        }
    }
    out
}

/// Bytes per element of a classic type, from the format specification.
fn width(nc_type: NcType) -> u64 {
    match nc_type {
        NcType::Byte | NcType::UByte | NcType::Char => 1,
        NcType::Short | NcType::UShort => 2,
        NcType::Int | NcType::UInt | NcType::Float => 4,
        NcType::Double | NcType::Int64 | NcType::UInt64 => 8,
        other => panic!("a type this test does not know: {other:?}"),
    }
}

/// A classic region's plan is exactly what its decode reads, in one batch, and
/// is the region's own bytes: as many as its elements take, never the
/// variable's.
#[test]
fn a_classic_region_reads_its_own_bytes_and_no_others() {
    let mut checked = 0usize;
    // A record variable interleaved with others, a lone record variable of
    // `short` (unpadded records), and fixed variables in all three versions.
    for bytes in [
        &include_bytes!("fixtures/wrf_lambert.nc")[..],
        &include_bytes!("fixtures/record_mixed_cdf1.nc")[..],
        &include_bytes!("fixtures/record_single_short_cdf2.nc")[..],
        &include_bytes!("fixtures/ersst_v5_187001_cdf5.nc")[..],
    ] {
        let reader = NetcdfReader::from_source(Recording::new(bytes)).expect("classic header");
        let header = match reader.backing() {
            NetcdfBacking::Classic(header) => header.clone(),
            other => panic!("expected a classic backing, got {}", other.label()),
        };
        let source = reader.source();
        for (index, var) in header.variables.iter().enumerate() {
            let shape = reader.variable_shape(index).expect("shape");
            for region in regions(&shape) {
                if var.nc_type == NcType::Char {
                    continue; // text
                }
                // The plan is the one batch the decode prefetches before it
                // reads anything; the decode then reads exactly that.
                source.clear();
                reader
                    .decode_region_raw(index, &region)
                    .unwrap_or_else(|e| panic!("{} {region:?}: {e}", var.name));
                let batches = source.prefetches();
                assert_eq!(batches.len(), 1, "{} {region:?}", var.name);
                let plan = &batches[0];
                assert_eq!(&source.reads(), plan, "{} {region:?}", var.name);
                let elements: u64 = region.iter().map(|r| r.end - r.start).product();
                assert_eq!(
                    plan.iter().map(|r| r.len).sum::<u64>(),
                    elements * width(var.nc_type),
                    "{} {region:?} read bytes outside the region",
                    var.name
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 100, "only {checked} regions checked");
}
