//! libFuzzer target for the Zarr chunk-decode path.
//!
//! `fieldglass-zarr` reads two kinds of attacker-controllable input, and they
//! are different inputs rather than two spellings of one:
//!
//! * **A metadata document.** A `.zarray` or a `zarr.json` fetched from a store
//!   states the codec chain, the chunk shape and the element type. A malformed
//!   one must be refused by name, not mis-read into a chain that then decodes
//!   something.
//! * **A stored chunk.** Length-prefixed binary written by someone else: a
//!   blosc header declaring an uncompressed size and a block count, a
//!   block-offset table that indexes into the buffer, two hand-rolled LZ77
//!   decoders (LZ4 and BloscLZ) doing overlap-copies from a match distance the
//!   stream chooses, and a v3 shard index of offset/length pairs whose "absent"
//!   sentinel is an all-ones offset a decoder must not read as a position.
//!
//! A third input is a whole store zipped into one file (#2066): a central
//! directory of offsets and sizes, Zip64 values in extra fields, local headers
//! that must agree with it, and deflated entries that inflate to a stated
//! length. The archive half reads the fuzzer's bytes as one.
//!
//! Every half runs on every input. The crate's unit tests reach the malformed
//! cases someone thought to hand-write; its fixtures are all well-formed stores
//! written by zarr-python, so the malformed space is exactly what is otherwise
//! uncovered.

#![no_main]

use std::sync::LazyLock;

use libfuzzer_sys::fuzz_target;

use fieldglass_zarr::{
    ArraySource, ByteRange, ChunkDecoder, ObjectSource, StoredShape, ZarrStore, ZipObjects,
};

/// The fixed decoders the chunk half runs against, built from real fixture
/// documents rather than copies of them: a copy drifts silently, and
/// `include_str!` of a renamed fixture is a compile error in the one job that
/// builds this crate.
///
/// Five, because they reach disjoint code:
///
/// * **blosc** is the container, so the fuzzer owning the chunk's header bytes
///   reaches all five inner compressors (blosclz, lz4, lz4hc, zlib, zstd) and
///   both shuffle modes through this one decoder.
/// * **raw** has no codec at all, so `decode_raw_values`' element-width and length
///   arithmetic is reached without a decompressor refusing the buffer first.
/// * **sharded** is the only way into the shard index.
/// * **wrapped** is a shard behind a `gzip` over the whole of it (#1303), so
///   the bound the outer codec is held to, and the shard it inflates to, are
///   the fuzzer's to steer.
/// * **fixedscaleoffset** is a v2 chain with numcodecs' `fixedscaleoffset`
///   filter before a `shuffle` and a `zlib` (#1823), so the codes it
///   decodes, their width, and the shuffle between the two, are the
///   fuzzer's.
///
/// `expect` rather than a silent skip: a decoder that stopped building would
/// leave a fuzz run that green-lights a target decoding nothing.
static FIXED: LazyLock<[ChunkDecoder; 5]> = LazyLock::new(|| {
    [
        ChunkDecoder::from_v2_metadata(include_str!(
            "../../tests/fixtures/blosc_zstd_shuffle/.zarray"
        ))
        .expect("the blosc fixture's .zarray builds a decoder"),
        ChunkDecoder::from_v2_metadata(include_str!("../../tests/fixtures/raw/.zarray"))
            .expect("the raw fixture's .zarray builds a decoder"),
        ChunkDecoder::from_v3_metadata(include_str!("../../tests/fixtures/v3_shard/zarr.json"))
            .expect("the shard fixture's zarr.json builds a decoder"),
        ChunkDecoder::from_v3_metadata(include_str!(
            "../../tests/fixtures/wrapped_shards/gzip/zarr.json"
        ))
        .expect("the wrapped shard fixture's zarr.json builds a decoder"),
        ChunkDecoder::from_v2_metadata(include_str!(
            "../../tests/fixtures/fixedscaleoffset/shuffle_after/.zarray"
        ))
        .expect("the fixedscaleoffset fixture's .zarray builds a decoder"),
    ]
});

/// The element count above which a fuzzer-declared chunk shape is not decoded.
///
/// `CodecChain::decode` bounds every decompression step by the *array's own*
/// geometry — element count times element width — which is exact for a real
/// store and unbounded for a metadata document the fuzzer wrote. Decoding a
/// declared 10^9-element chunk would reserve the buffer the document asked for
/// and be reported as a libFuzzer OOM on almost every input, drowning the
/// findings that are about this crate's arithmetic.
///
/// The guard is about keeping the run informative, not about a safe input:
/// that a fetched `.zarray` names an allocation directly is a real property of
/// the current API and is filed separately.
const MAX_DECLARED_ELEMENTS: usize = 1 << 16;

fuzz_target!(|data: &[u8]| {
    // ---- Metadata half -------------------------------------------------
    //
    // Lossy rather than a `from_utf8` early return: a metadata document is
    // fetched text and need not be well-formed UTF-8, and discarding those
    // inputs would throw away most of what the fuzzer generates.
    let text = String::from_utf8_lossy(data);
    for built in [
        ChunkDecoder::from_v2_metadata(&text),
        ChunkDecoder::from_v3_metadata(&text),
    ] {
        let Ok(decoder) = built else { continue };
        // The cheap accessors, which a host reads before it decodes anything.
        let _ = decoder.dtype();
        let _ = decoder.chain();
        let _ = decoder.fill_value();

        // A chain the *fuzzer* chose — a transpose with a bogus axis order, a
        // shuffle with a zero element width, a sharding codec nested where it
        // cannot be — applied to the fuzzer's own bytes. The fixed decoders
        // below never reach this space, because their chains come from
        // zarr-python.
        let elements = decoder
            .chunk_shape()
            .iter()
            .try_fold(1usize, |acc, &n| acc.checked_mul(n))
            .unwrap_or(usize::MAX);
        if elements <= MAX_DECLARED_ELEMENTS {
            drive(&decoder, data);
        }
    }

    // ---- Chunk half ----------------------------------------------------
    //
    // The same bytes as a stored chunk, against chains zarr-python really
    // wrote. Every allocation here is bounded by the fixture's geometry, so
    // the fuzzer steers the decoders' arithmetic and not their appetite.
    for decoder in FIXED.iter() {
        drive(decoder, data);
    }

    // ---- Archive half --------------------------------------------------
    drive_zip(data);
});

/// The bytes as a zipped store: the central directory read, every entry read
/// whole and by range, and the store walked over them. No region is read: its
/// shape would be the fuzzer's, and the chunk half already owns the decode.
fn drive_zip(archive: &[u8]) {
    let Ok(zip) = ZipObjects::new(archive) else {
        return;
    };
    let _ = zip.root_folder();
    let Ok(keys) = zip.list("") else {
        return;
    };
    let _ = zip.prefetch(&keys.iter().map(String::as_str).collect::<Vec<_>>());
    for key in &keys {
        let _ = zip.get(key);
        let _ = zip.object_size(key);
        let _ = zip.get_range(key, ByteRange::new(1, 3));
    }
    if let Ok(store) = ZarrStore::open(&zip) {
        let _ = store.group().arrays_qualified();
        let _ = store.left_out();
    }
}

/// Every decode entry point, on bytes that are expected to be refused.
///
/// The contract is no panic, no over-read and no hang; an error is the normal
/// outcome and says nothing either way.
fn drive(decoder: &ChunkDecoder, chunk: &[u8]) {
    let _ = decoder.decode(chunk);
    let _ = decoder.decode_raw_values(chunk);
    // Answers for any decoder, and gates nothing — `decode_shard` is driven
    // unconditionally so a chain that wrongly reports itself unsharded cannot
    // hide the shard-index walk from the fuzzer.
    let _ = decoder.is_sharded();
    let _ = decoder.decode_shard(chunk);
    drive_layout(decoder, chunk);
}

/// The public layout API a host reads a shard through by range (#1123): the
/// index found and parsed from the bytes alone, and each inner chunk it names
/// decoded. The shard's extent is the [`StoredShape`] the array's own chunk
/// shape and chain give (#1368), so a fuzzer-chosen transpose reaches it too.
fn drive_layout(decoder: &ChunkDecoder, shard: &[u8]) {
    let Some(sharding) = decoder.chain().sharding() else {
        return;
    };
    let Ok(shape) = StoredShape::new(decoder.chunk_shape(), decoder.chain()) else {
        return;
    };
    let layout = sharding.layout();
    let size = shard.len() as u64;
    let _ = layout.index_len(&shape);
    let Ok(at) = layout.index_range(&shape, size) else {
        return;
    };
    let Some(raw) = bytes_at(shard, at.start, at.len) else {
        return;
    };
    let Ok(index) = layout.read_index(raw, &shape, size) else {
        return;
    };
    for position in 0..index.len() {
        if let Some(range) = index.entry(position) {
            if let Some(stored) = bytes_at(shard, range.start, range.len) {
                let _ = sharding.decode_inner(stored, decoder.dtype().size);
            }
        }
    }
}

/// `len` bytes of `bytes` from `start`, or `None` when they are not all there.
fn bytes_at(bytes: &[u8], start: u64, len: u64) -> Option<&[u8]> {
    let start = usize::try_from(start).ok()?;
    let end = start.checked_add(usize::try_from(len).ok()?)?;
    bytes.get(start..end)
}
