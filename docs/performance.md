# Performance and memory

*Bootstrapped 2026-09-14 ([#743](https://github.com/D0ubleD0uble/fieldglass/issues/743)).*

This is the cost half of [verification](verification.md). The correctness half
proves the numbers are right; this half measures what it costs to produce them.
The gate holds each number to the value recorded in this file, so a number that
moves either way by more than its tolerance fails until the table is
re-recorded. Bytes, requests, allocations and peak heap have no tolerance at
all. Each cost is also compared with a **stated bound**, such as "one chunk per
frame", and the gap is reported, not gated: a scenario over its bound is a
finding with its own issue. Comparing a number only with its last recording lets
it drift slowly forever; the bound is the fixed point that drift is measured
against.

## Running it

```sh
crates/fieldglass-perf/run.sh            # every gated tier, checked against this file
crates/fieldglass-perf/run.sh --write    # the same, then re-record the tables below
crates/fieldglass-perf/run.sh --report   # also the timed and real-data report
crates/fieldglass-perf/run.sh --clean    # empty the real-data cache and the outputs
```

It needs, and fails without:

| Tier | Needs |
|---|---|
| all | Python with `crates/fieldglass-perf/requirements.txt` installed at exactly those versions |
| all | The Rust release pinned in `crates/fieldglass-perf/rust-toolchain.toml` |
| instructions | Valgrind (Linux) and `cargo install gungraun-runner --version 0.19.4 --locked` |
| wasm | Node.js, the `wasm32-unknown-unknown` target for the pinned release, and what `crates/fieldglass-wasm/build.sh` needs (the matching `wasm-bindgen` CLI and binaryen) |
| fuel | The `wasm32-unknown-unknown` target for the pinned release, and `wasm-opt` from the binaryen release `.github/workflows/perf.yml` pins. Wasmtime is a pinned dependency of the harness and is built with it |
| report, real data | network access once, for `tools/fetch_perf_data.py` |

A missing prerequisite stops the run and names what to install. It never skips a
tier: a gate that passes because Valgrind was absent has measured nothing.

## Where it lives

`crates/fieldglass-perf` is a nested workspace with its own `Cargo.lock`, like
the `fuzz/` crates and `crates/fieldglass-verify`. Its heavy tooling — dhat,
Gungraun, Wasmtime, the codecs linked on their own — stays out of the root workspace
graph, out of `cargo deny`, and out of every published crate: `cargo tree` for
each published crate is the same with it as without it. It is not in
`crates/fieldglass-verify`, although that crate is the other half of
verification, because that crate is pinned to Verus's toolchain for reasons that
have nothing to do with benchmarks.

## Tiers

Only a deterministic metric may gate a pull request.

| Tier | Metric | How | In CI |
|---|---|---|---|
| Gate | Bytes read and requests per operation | `fieldglass_core::testing::Recording` around the source | exact |
| Gate | Allocation count, peak heap | dhat's testing profiler around the operation alone | exact |
| Gate | Instructions, estimated cycles | Gungraun on Callgrind, cache geometry fixed | 2%, or 40,000 for small operations |
| Gate | wasm linear-memory high-water mark | `memory.buffer.byteLength` after preparing and running the operation, one Node process per scenario | one 64 KiB page |
| Gate | wasm fuel per decoding operation | Wasmtime's fuel meter around the operation alone, in a wasm32 build of the harness ([Fuel](#fuel)) | 2% |
| Report | Wall time, native and wasm (baseline and `+simd128`) | `report` binary, `wasm/measure.mjs` | printed |
| Report | Ratio to a reference tool | `report.py`: eccodes, netCDF4, h5py, zarr-python | printed |
| Report | Real data: requests, bytes and time on the remote path | the pinned ERA5 manifest | printed |
| Local | Flame graphs, long scrubs | `perf`, Callgrind's own output under `target/gungraun` | manual |

**Why these are deterministic.** dhat counts the sizes the code *requests*, not
what the system allocator rounds them to, so the heap numbers are a property of
the code and the input. The recording counts the ranges the reader asks for.
Callgrind counts instructions, not time, and its cache simulation uses a fixed
geometry rather than the host CPU's, so a laptop and a runner agree. Bytes read
and requests follow from the reader's range logic alone. Allocations and peak
heap count the standard library's own allocations too, and instruction counts
and wasm memory depend on the generated code, so all of these can move with the
compiler, which is why the harness pins one Rust release (see
[Re-recording](#re-recording)). Instruction counts also wander a little from
run to run, hence their tolerance, and wasm memory is allowed one 64 KiB page.
Wasm fuel counts the wasm instructions a module runs, so for one build of the
module it is exact. A rebuild elsewhere can produce slightly different bytes and
move a row by a few tenths of a percent, and the compiler, binaryen and Wasmtime
are pinned so that nothing larger moves it.

Each scenario is **prepared** first and **measured** second: the input is read,
the session opened and anything the operation takes as given (a render starts
from a decoded field) is done before the profiler starts, and dhat's figures are
read the moment the operation returns, before the harness keeps its output
alive. A heap or I/O row costs exactly the operation it names. Two tiers are
looser, and say so: an instruction count also includes the one box the harness
wraps the output in (a constant, the same at every size), and a wasm memory
figure is the high-water mark of preparation *and* operation, because linear
memory cannot be read for one without the other. A render-side row whose cost
fits inside what preparing its decoded field already grew will read the same as
the decode.

## The corpus

**Generated, never committed.** `crates/fieldglass-perf/corpus/generate.py`
writes every gated input into a temporary directory at the start of a run, and
the run deletes it at the end. The values are closed-form and the writers are
pinned, so the bytes are the same every time; the digest below says which bytes
the table describes.

A bound about scaling needs two points, so every input exists at `S` and `L`,
except [5.200](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-200.shtml), which has one size. Array inputs also exist at `D`:

| Size | Grid | Time steps | Used for |
|---|---|---|---|
| `S` | 2° (180 × 91) | 8 | the baseline |
| `L` | 1° (360 × 181), four times the cells | 8 | cost against cell count |
| `D` | 2° (180 × 91) | 32, four times the variable | cost against the variable, not the plane |

| Format | Inputs |
|---|---|
| GRIB1 | simple; second-order; spectral simple and spectral complex (`S` = T63, `L` = T127) |
| GRIB2 [§5](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_sect5.shtml) | [5.0](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-0.shtml), [5.3](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-3.shtml), [5.40](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-40.shtml), [5.41](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-41.shtml), [5.42](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-42.shtml) at `S` and `L`; [5.200](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-200.shtml) at one size |
| NetCDF | [classic](https://docs.unidata.ucar.edu/netcdf-c/current/file_format_specifications.html#classic_format_spec); [NetCDF-4](https://docs.unidata.ucar.edu/netcdf-c/current/file_format_specifications.html#netcdf_4_spec) with zlib and shuffle, chunked one step per chunk, and four steps per chunk (`netcdf4-zlib-span`); NetCDF-4 with szip (`netcdf4-szip`, written with h5py: nearest-neighbor, 16 pixels per block, one step per chunk) |
| Zarr | [v2](https://zarr-specs.readthedocs.io/en/latest/v2/v2.0.html) with blosc (lz4, shuffle); [v3](https://zarr-specs.readthedocs.io/en/latest/v3/core/index.html) with zstd; v3 [sharded](https://zarr-specs.readthedocs.io/en/latest/v3/codecs/sharding-indexed/index.html), four steps per shard |

| Operation | On |
|---|---|
| open, decode, place | every message input |
| open, variables, slice, scrub (eight frames), place | every array input |
| warp, palette, render, contours | `grib2-5.0` and `zarr-v3-zstd`, at `S` and `L` |
| codec alone | [5.40](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-40.shtml) (JPEG 2000), [5.41](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-41.shtml) (PNG), [5.42](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-42.shtml) (AEC), [NetCDF-4](https://docs.unidata.ucar.edu/netcdf-c/current/file_format_specifications.html#netcdf_4_spec) (zlib and szip), [Zarr v3](https://zarr-specs.readthedocs.io/en/latest/v3/core/index.html) (zstd), [Zarr v2](https://zarr-specs.readthedocs.io/en/latest/v2/v2.0.html) (blosc) |

What is deliberately not covered, and why:

- **5.200 has one size.** eccodes decodes run-length packing but cannot encode
  it, so the committed fixture stands in and has no second size to scale against.
- **Zarr has no wasm rows.** The wasm host opens bytes, not stores.
- **Spectral inputs do not scale in cells.** Every spectral field is synthesized
  onto the same 0.5° grid, so `S` and `L` differ in coefficients only.

## Bounds

Every bound is a formula over facts the *writer* recorded (eccodes keys, HDF5's
own chunk records, the layout the [classic format](https://docs.unidata.ucar.edu/netcdf-c/current/file_format_specifications.html#classic_format_spec) fixes), never over what the
reader under test reports.

- **Bytes read.** A message's decode needs the message. Its open and place need
  everything but the data section's payload, plus one 64-byte look-ahead window
  per section: the scanner reads through a `FileCursor` whose first window is
  wider than a length field on purpose, trading a few bytes for half the round
  trips. An array's open, variables and place need everything but the variable's
  planes; a slice needs everything but the other planes, and a scrub everything
  but the planes past its frames. For a sharded store the unit is the shard,
  because an object source fetches whole objects.
- **Allocations** do not grow with cell count: the same operation at `S` and `L`
  allocates the same number of times.
- **Peak heap** is at most `cells × B + C`. `B` is measured as the slope between
  `S` and `L`, so the fixed overhead cancels, and printed beside its floor: the
  least any implementation could hold per cell for that operation.
- **Work** is proportional to the cells an operation touches, not to the size of
  the variable: a slice at `D` costs what it costs at `S`.
- **Codec ceiling.** Each decompressor runs alone over the bytes the decode
  hands it, so the share of a decode spent outside its codec is visible.

## Gated measurements

Corpus digest: `9d502b493b90cea14fe5d7edfa32911f540be1ac35c3cf72fba543d2254d630c`

A pull request that moves any number here by more than its tolerance fails the
`perf` job until the table is re-recorded with
`crates/fieldglass-perf/run.sh --write`, and the pull request says why the
number moved. Both directions: an improvement nobody records is
lost to the next regression.

<!-- perf-gate:table:begin — regenerate with tools/check_perf_gate.py --write -->
| Scenario | Cells | Value bytes | Bytes read | Bound | Requests | Allocations | Peak heap | Instructions | Est. cycles | wasm memory | wasm +simd128 memory |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `grib1-second-order-L/open` | 0 | — | 192 | 491 | 6 | 3 | 800 | 2,188 | 10,137 | 1,769,472 | 1,769,472 |
| `grib1-second-order-L/decode` | 65,160 | 4 | 26,524 | 26,620 | 1 | 20 | 2,106,981 | 12,012,853 | 17,526,438 | 3,866,624 | 3,866,624 |
| `grib1-second-order-L/place` | 0 | — | 0 | 491 | 0 | 3 | 64 | 2,887 | 12,454 | — | — |
| `grib1-second-order-S/open` | 0 | — | 192 | 491 | 6 | 3 | 800 | 2,188 | 10,103 | 1,769,472 | 1,769,472 |
| `grib1-second-order-S/decode` | 16,380 | 4 | 10,454 | 10,550 | 1 | 20 | 532,188 | 3,214,831 | 4,562,503 | 2,424,832 | 2,424,832 |
| `grib1-second-order-S/place` | 0 | — | 0 | 491 | 0 | 3 | 64 | 2,887 | 12,424 | — | — |
| `grib1-simple-L/open` | 0 | — | 192 | 491 | 6 | 3 | 800 | 2,337 | 10,471 | 1,966,080 | 1,966,080 |
| `grib1-simple-L/decode` | 65,160 | 4 | 130,332 | 130,428 | 1 | 15 | 1,889,666 | 12,537,186 | 17,547,352 | 3,801,088 | 3,801,088 |
| `grib1-simple-L/place` | 0 | — | 0 | 491 | 0 | 3 | 64 | 2,887 | 12,462 | — | — |
| `grib1-simple-S/open` | 0 | — | 192 | 491 | 6 | 3 | 800 | 2,188 | 10,103 | 1,835,008 | 1,835,008 |
| `grib1-simple-S/decode` | 16,380 | 4 | 32,772 | 32,868 | 1 | 15 | 475,046 | 3,159,341 | 4,375,013 | 2,293,760 | 2,293,760 |
| `grib1-simple-S/place` | 0 | — | 0 | 491 | 0 | 3 | 64 | 2,887 | 12,424 | — | — |
| `grib1-spectral-complex-L/open` | 0 | — | 192 | 491 | 6 | 3 | 800 | 2,105 | 9,792 | 1,835,008 | 1,835,008 |
| `grib1-spectral-complex-L/decode` | 259,920 | 8 | 33,966 | 34,062 | 1 | 24 | 6,498,082 | 253,221,618 | 362,186,319 | 10,682,368 | 10,682,368 |
| `grib1-spectral-complex-L/place` | 0 | — | 0 | 491 | 0 | 4 | 70 | 2,867 | 11,049 | — | — |
| `grib1-spectral-complex-S/open` | 0 | — | 192 | 491 | 6 | 3 | 800 | 2,105 | 9,792 | 1,769,472 | 1,769,472 |
| `grib1-spectral-complex-S/decode` | 259,920 | 8 | 9,262 | 9,358 | 1 | 24 | 6,498,082 | 122,217,776 | 180,259,263 | 9,240,576 | 9,240,576 |
| `grib1-spectral-complex-S/place` | 0 | — | 0 | 491 | 0 | 4 | 70 | 2,867 | 11,053 | — | — |
| `grib1-spectral-simple-L/open` | 0 | — | 192 | 491 | 6 | 3 | 800 | 2,105 | 9,796 | 1,835,008 | 1,835,008 |
| `grib1-spectral-simple-L/decode` | 259,920 | 8 | 33,038 | 33,134 | 1 | 23 | 6,498,082 | 252,974,075 | 361,784,799 | 10,682,368 | 10,682,368 |
| `grib1-spectral-simple-L/place` | 0 | — | 0 | 491 | 0 | 4 | 70 | 2,867 | 11,053 | — | — |
| `grib1-spectral-simple-S/open` | 0 | — | 192 | 491 | 6 | 3 | 800 | 2,105 | 9,796 | 1,769,472 | 1,769,472 |
| `grib1-spectral-simple-S/decode` | 259,920 | 8 | 8,334 | 8,430 | 1 | 23 | 6,498,082 | 122,118,272 | 180,114,016 | 9,240,576 | 9,240,576 |
| `grib1-spectral-simple-S/place` | 0 | — | 0 | 491 | 0 | 4 | 70 | 2,867 | 11,053 | — | — |
| `grib2-5.0-L/open` | 0 | — | 424 | 755 | 7 | 5 | 2,968 | 4,959 | 19,921 | 2,031,616 | 2,031,616 |
| `grib2-5.0-L/decode` | 65,160 | 4 | 130,331 | 130,499 | 1 | 16 | 1,889,658 | 12,538,050 | 17,549,674 | 3,866,624 | 3,866,624 |
| `grib2-5.0-L/place` | 0 | — | 0 | 755 | 0 | 4 | 70 | 3,537 | 13,028 | — | — |
| `grib2-5.0-L/warp` | 65,160 | — | 0 | 0 | 0 | 4 | 847,088 | 27,653,297 | 38,690,709 | 3,866,624 | 3,866,624 |
| `grib2-5.0-L/palette` | 0 | — | 0 | 0 | 0 | 0 | 0 | 1,365,090 | 1,540,444 | 3,866,624 | 3,866,624 |
| `grib2-5.0-L/render` | 65,160 | — | 0 | 0 | 0 | 2 | 781,920 | 6,238,439 | 8,347,275 | 3,866,624 | 3,866,624 |
| `grib2-5.0-L/contours` | 65,160 | — | 0 | 0 | 0 | 54 | 1,165,776 | 15,207,364 | 18,826,233 | 3,866,624 | 3,866,624 |
| `grib2-5.0-S/open` | 0 | — | 424 | 755 | 7 | 5 | 2,968 | 4,810 | 19,621 | 1,835,008 | 1,835,008 |
| `grib2-5.0-S/decode` | 16,380 | 4 | 32,771 | 32,939 | 1 | 16 | 475,038 | 3,160,216 | 4,377,338 | 2,293,760 | 2,293,760 |
| `grib2-5.0-S/place` | 0 | — | 0 | 755 | 0 | 4 | 70 | 3,537 | 13,044 | — | — |
| `grib2-5.0-S/warp` | 16,380 | — | 0 | 0 | 0 | 4 | 212,948 | 6,954,142 | 9,733,562 | 2,293,760 | 2,293,760 |
| `grib2-5.0-S/palette` | 0 | — | 0 | 0 | 0 | 0 | 0 | 389,487 | 452,021 | 2,293,760 | 2,293,760 |
| `grib2-5.0-S/render` | 16,380 | — | 0 | 0 | 0 | 2 | 196,560 | 1,614,321 | 2,163,047 | 2,293,760 | 2,293,760 |
| `grib2-5.0-S/contours` | 16,380 | — | 0 | 0 | 0 | 49 | 332,048 | 3,938,362 | 4,932,399 | 2,293,760 | 2,293,760 |
| `grib2-5.200-S/open` | 0 | — | 211 | 211 | 7 | 6 | 2,978 | 5,551 | 21,249 | 1,769,472 | 1,769,472 |
| `grib2-5.200-S/decode` | 496 | 4 | 20 | 211 | 1 | 18 | 14,402 | 44,791 | 88,588 | 1,769,472 | 1,769,472 |
| `grib2-5.200-S/place` | 0 | — | 0 | 211 | 0 | 4 | 70 | 3,537 | 12,964 | — | — |
| `grib2-5.3-L/open` | 0 | — | 403 | 783 | 7 | 5 | 2,968 | 4,868 | 19,897 | 1,835,008 | 1,835,008 |
| `grib2-5.3-L/decode` | 65,160 | 4 | 57,954 | 58,150 | 1 | 18 | 1,889,658 | 14,738,700 | 20,451,769 | 3,735,552 | 3,735,552 |
| `grib2-5.3-L/place` | 0 | — | 0 | 783 | 0 | 4 | 70 | 3,537 | 13,002 | — | — |
| `grib2-5.3-S/open` | 0 | — | 403 | 783 | 7 | 5 | 2,968 | 5,017 | 20,211 | 1,769,472 | 1,769,472 |
| `grib2-5.3-S/decode` | 16,380 | 4 | 18,586 | 18,782 | 1 | 18 | 475,038 | 3,874,440 | 5,346,225 | 2,228,224 | 2,228,224 |
| `grib2-5.3-S/place` | 0 | — | 0 | 783 | 0 | 4 | 70 | 3,537 | 13,010 | — | — |
| `grib2-5.40-L/open` | 0 | — | 403 | 757 | 7 | 5 | 2,968 | 4,959 | 19,905 | 1,769,472 | 1,769,472 |
| `grib2-5.40-L/decode` | 65,160 | 4 | 14,681 | 14,851 | 1 | 359 | 1,889,658 | 30,606,733 | 41,780,141 | 4,063,232 | 4,063,232 |
| `grib2-5.40-L/place` | 0 | — | 0 | 757 | 0 | 4 | 70 | 3,537 | 13,028 | — | — |
| `grib2-5.40-L/codec` | 65,160 | — | — | — | — | 343 | 532,804 | 25,116,761 | 32,815,196 | — | — |
| `grib2-5.40-S/open` | 0 | — | 403 | 757 | 7 | 5 | 2,968 | 4,959 | 19,939 | 1,769,472 | 1,769,472 |
| `grib2-5.40-S/decode` | 16,380 | 4 | 6,278 | 6,448 | 1 | 298 | 475,038 | 10,583,529 | 14,263,594 | 2,424,832 | 2,424,832 |
| `grib2-5.40-S/place` | 0 | — | 0 | 757 | 0 | 4 | 70 | 3,537 | 13,024 | — | — |
| `grib2-5.40-S/codec` | 16,380 | — | — | — | — | 282 | 139,204 | 9,192,886 | 12,033,525 | — | — |
| `grib2-5.41-L/open` | 0 | — | 424 | 755 | 7 | 5 | 2,968 | 4,959 | 19,863 | 1,966,080 | 1,966,080 |
| `grib2-5.41-L/decode` | 65,160 | 4 | 80,490 | 80,658 | 1 | 25 | 1,898,632 | 11,411,763 | 16,652,781 | 3,866,624 | 3,866,624 |
| `grib2-5.41-L/place` | 0 | — | 0 | 755 | 0 | 4 | 70 | 3,537 | 13,016 | — | — |
| `grib2-5.41-L/codec` | 65,160 | — | — | — | — | 9 | 334,744 | 5,496,304 | 7,334,563 | — | — |
| `grib2-5.41-S/open` | 0 | — | 424 | 755 | 7 | 5 | 2,968 | 4,957 | 19,941 | 1,769,472 | 1,769,472 |
| `grib2-5.41-S/decode` | 16,380 | 4 | 23,501 | 23,669 | 1 | 25 | 511,568 | 3,051,235 | 4,444,106 | 2,424,832 | 2,424,832 |
| `grib2-5.41-S/place` | 0 | — | 0 | 755 | 0 | 4 | 70 | 3,537 | 13,012 | — | — |
| `grib2-5.41-S/codec` | 16,380 | — | — | — | — | 9 | 118,400 | 1,545,713 | 2,104,915 | — | — |
| `grib2-5.42-L/open` | 0 | — | 403 | 759 | 7 | 5 | 2,968 | 4,960 | 19,980 | 1,966,080 | 1,966,080 |
| `grib2-5.42-L/decode` | 65,160 | 4 | 80,767 | 80,939 | 1 | 16 | 1,889,658 | 9,742,453 | 13,770,329 | 3,801,088 | 3,801,088 |
| `grib2-5.42-L/place` | 0 | — | 0 | 759 | 0 | 4 | 70 | 3,537 | 13,008 | — | — |
| `grib2-5.42-L/codec` | 65,160 | — | — | — | — | 1 | 130,320 | 5,071,861 | 6,107,365 | — | — |
| `grib2-5.42-S/open` | 0 | — | 403 | 759 | 7 | 5 | 2,968 | 4,962 | 19,944 | 1,769,472 | 1,769,472 |
| `grib2-5.42-S/decode` | 16,380 | 4 | 22,449 | 22,621 | 1 | 16 | 475,038 | 2,464,228 | 3,437,629 | 2,228,224 | 2,228,224 |
| `grib2-5.42-S/place` | 0 | — | 0 | 759 | 0 | 4 | 70 | 3,535 | 13,038 | — | — |
| `grib2-5.42-S/codec` | 16,380 | — | — | — | — | 1 | 32,760 | 1,286,549 | 1,555,303 | — | — |
| `netcdf-classic-D/open` | 0 | — | 448 | 1,704 | 4 | 103 | 5,078 | 38,957 | 74,619 | 6,029,312 | 6,029,312 |
| `netcdf-classic-D/variables` | 0 | — | 1,084 | 1,704 | 2 | 109 | 5,900 | 60,778 | 88,170 | 6,029,312 | 6,029,312 |
| `netcdf-classic-D/slice` | 16,380 | 4 | 66,604 | 67,224 | 3 | 104 | 476,012 | 1,734,765 | 2,602,940 | 6,029,312 | 6,029,312 |
| `netcdf-classic-D/scrub` | 16,380 | 4 | 525,244 | 525,864 | 10 | 559 | 476,012 | 13,539,822 | 18,856,018 | 6,029,312 | 6,029,312 |
| `netcdf-classic-D/place` | 0 | — | 1,084 | 1,704 | 2 | 85 | 6,179 | 66,643 | 97,663 | — | — |
| `netcdf-classic-L/open` | 0 | — | 448 | 2,592 | 4 | 103 | 5,078 | 38,957 | 74,619 | 5,898,240 | 5,898,240 |
| `netcdf-classic-L/variables` | 0 | — | 2,164 | 2,592 | 2 | 109 | 10,220 | 81,246 | 112,347 | 5,898,240 | 5,898,240 |
| `netcdf-classic-L/slice` | 65,160 | 4 | 262,804 | 263,232 | 3 | 104 | 1,890,632 | 6,706,847 | 10,035,287 | 5,898,240 | 5,898,240 |
| `netcdf-classic-L/scrub` | 65,160 | 4 | 2,087,284 | 2,087,712 | 10 | 559 | 1,890,632 | 53,081,136 | 74,135,501 | 5,898,240 | 5,898,240 |
| `netcdf-classic-L/place` | 0 | — | 2,164 | 2,592 | 2 | 85 | 11,219 | 100,145 | 138,187 | — | — |
| `netcdf-classic-S/open` | 0 | — | 448 | 1,512 | 4 | 103 | 5,078 | 38,957 | 74,619 | 2,883,584 | 2,883,584 |
| `netcdf-classic-S/variables` | 0 | — | 1,084 | 1,512 | 2 | 109 | 5,900 | 60,778 | 88,162 | 2,883,584 | 2,883,584 |
| `netcdf-classic-S/slice` | 16,380 | 4 | 66,604 | 67,032 | 3 | 104 | 476,012 | 1,734,765 | 2,602,932 | 2,883,584 | 2,883,584 |
| `netcdf-classic-S/scrub` | 16,380 | 4 | 525,244 | 525,672 | 10 | 559 | 476,012 | 13,539,822 | 18,856,014 | 2,883,584 | 2,883,584 |
| `netcdf-classic-S/place` | 0 | — | 1,084 | 1,512 | 2 | 85 | 6,179 | 66,643 | 97,655 | — | — |
| `netcdf4-szip-D/open` | 0 | — | 3,069 | 11,804 | 46 | 313 | 13,723 | 286,092 | 449,333 | 4,063,232 | 4,063,232 |
| `netcdf4-szip-D/variables` | 0 | — | 1,084 | 11,804 | 2 | 141 | 5,900 | 123,635 | 172,229 | 4,063,232 | 4,063,232 |
| `netcdf4-szip-D/slice` | 16,380 | 4 | 38,379 | 47,107 | 9 | 203 | 544,324 | 6,584,459 | 8,864,174 | 4,063,232 | 4,063,232 |
| `netcdf4-szip-D/scrub` | 16,380 | 4 | 284,532 | 293,260 | 16 | 842 | 1,003,736 | 51,808,007 | 68,444,129 | 4,063,232 | 4,063,232 |
| `netcdf4-szip-D/place` | 0 | — | 1,084 | 11,804 | 2 | 117 | 6,179 | 129,311 | 180,870 | — | — |
| `netcdf4-szip-D/codec` | 16,380 | — | — | — | — | 1 | 65,520 | 4,231,177 | 5,192,811 | — | — |
| `netcdf4-szip-L/open` | 0 | — | 3,069 | 12,692 | 46 | 313 | 13,723 | 286,099 | 449,303 | 3,801,088 | 3,801,088 |
| `netcdf4-szip-L/variables` | 0 | — | 2,164 | 12,692 | 2 | 141 | 10,220 | 151,044 | 207,902 | 3,801,088 | 3,801,088 |
| `netcdf4-szip-L/slice` | 65,160 | 4 | 128,924 | 138,996 | 7 | 177 | 2,152,528 | 24,382,671 | 32,733,412 | 5,373,952 | 5,373,952 |
| `netcdf4-szip-L/scrub` | 65,160 | 4 | 1,011,807 | 1,021,879 | 14 | 816 | 3,977,780 | 197,179,114 | 260,847,600 | 6,946,816 | 6,946,816 |
| `netcdf4-szip-L/place` | 0 | — | 2,164 | 12,692 | 2 | 117 | 11,219 | 168,591 | 230,585 | — | — |
| `netcdf4-szip-L/codec` | 65,160 | — | — | — | — | 1 | 260,640 | 16,044,534 | 19,712,516 | — | — |
| `netcdf4-szip-S/open` | 0 | — | 3,069 | 11,612 | 46 | 313 | 13,723 | 286,092 | 449,385 | 2,359,296 | 2,359,296 |
| `netcdf4-szip-S/variables` | 0 | — | 1,084 | 11,612 | 2 | 141 | 5,900 | 123,635 | 172,217 | 2,359,296 | 2,359,296 |
| `netcdf4-szip-S/slice` | 16,380 | 4 | 36,843 | 46,915 | 7 | 177 | 542,788 | 6,552,676 | 8,819,431 | 2,818,048 | 2,818,048 |
| `netcdf4-szip-S/scrub` | 16,380 | 4 | 282,996 | 293,068 | 14 | 816 | 1,002,200 | 51,768,832 | 68,388,625 | 3,211,264 | 3,211,264 |
| `netcdf4-szip-S/place` | 0 | — | 1,084 | 11,612 | 2 | 117 | 6,179 | 129,311 | 180,854 | — | — |
| `netcdf4-szip-S/codec` | 16,380 | — | — | — | — | 1 | 65,520 | 4,231,177 | 5,192,811 | — | — |
| `netcdf4-zlib-D/open` | 0 | — | 2,788 | 12,942 | 29 | 390 | 16,689 | 304,375 | 475,004 | 4,063,232 | 4,063,232 |
| `netcdf4-zlib-D/variables` | 0 | — | 1,084 | 12,942 | 2 | 179 | 5,900 | 154,292 | 215,617 | 4,063,232 | 4,063,232 |
| `netcdf4-zlib-D/slice` | 16,380 | 4 | 37,587 | 47,445 | 10 | 257 | 544,324 | 4,752,279 | 6,923,085 | 4,063,232 | 4,063,232 |
| `netcdf4-zlib-D/scrub` | 16,380 | 4 | 278,950 | 288,808 | 17 | 1,008 | 1,003,736 | 36,640,262 | 51,613,183 | 4,259,840 | 4,259,840 |
| `netcdf4-zlib-D/place` | 0 | — | 1,084 | 12,942 | 2 | 155 | 6,179 | 160,009 | 224,939 | — | — |
| `netcdf4-zlib-D/codec` | 16,380 | — | — | — | — | 2 | 79,510 | 1,118,929 | 1,492,471 | — | — |
| `netcdf4-zlib-L/open` | 0 | — | 2,788 | 14,990 | 29 | 390 | 16,689 | 304,396 | 475,010 | 3,801,088 | 3,801,088 |
| `netcdf4-zlib-L/variables` | 0 | — | 2,164 | 14,990 | 2 | 179 | 10,220 | 190,072 | 262,432 | 3,801,088 | 3,801,088 |
| `netcdf4-zlib-L/slice` | 65,160 | 4 | 126,701 | 139,063 | 8 | 231 | 2,152,528 | 16,876,883 | 24,320,716 | 5,373,952 | 5,373,952 |
| `netcdf4-zlib-L/scrub` | 65,160 | 4 | 993,924 | 1,006,286 | 15 | 982 | 3,977,780 | 135,158,076 | 190,524,213 | 7,471,104 | 7,471,104 |
| `netcdf4-zlib-L/place` | 0 | — | 2,164 | 14,990 | 2 | 155 | 11,219 | 207,675 | 286,586 | — | — |
| `netcdf4-zlib-L/codec` | 65,160 | — | — | — | — | 3 | 506,796 | 4,043,108 | 6,179,286 | — | — |
| `netcdf4-zlib-S/open` | 0 | — | 2,788 | 12,942 | 29 | 390 | 16,689 | 304,375 | 474,994 | 2,359,296 | 2,359,296 |
| `netcdf4-zlib-S/variables` | 0 | — | 1,084 | 12,942 | 2 | 179 | 5,900 | 154,252 | 215,592 | 2,359,296 | 2,359,296 |
| `netcdf4-zlib-S/slice` | 16,380 | 4 | 36,051 | 47,445 | 8 | 231 | 542,788 | 4,719,801 | 6,877,623 | 2,818,048 | 2,818,048 |
| `netcdf4-zlib-S/scrub` | 16,380 | 4 | 277,414 | 288,808 | 15 | 982 | 1,002,200 | 36,599,931 | 51,556,242 | 3,211,264 | 3,211,264 |
| `netcdf4-zlib-S/place` | 0 | — | 1,084 | 12,942 | 2 | 155 | 6,179 | 160,009 | 224,927 | — | — |
| `netcdf4-zlib-S/codec` | 16,380 | — | — | — | — | 2 | 79,510 | 1,118,929 | 1,492,471 | — | — |
| `netcdf4-zlib-span-D/open` | 0 | — | 2,788 | 12,942 | 29 | 390 | 16,689 | 304,370 | 475,017 | 3,932,160 | 3,932,160 |
| `netcdf4-zlib-span-D/variables` | 0 | — | 1,084 | 12,942 | 2 | 179 | 5,900 | 154,252 | 215,600 | 3,932,160 | 3,932,160 |
| `netcdf4-zlib-span-D/slice` | 16,380 | 4 | 135,885 | 147,279 | 8 | 231 | 739,348 | 10,371,730 | 14,704,997 | 3,932,160 | 3,932,160 |
| `netcdf4-zlib-span-D/scrub` | 16,380 | 4 | 270,555 | 281,949 | 15 | 944 | 1,001,468 | 36,153,290 | 50,595,670 | 3,932,160 | 3,932,160 |
| `netcdf4-zlib-span-D/place` | 0 | — | 1,084 | 12,942 | 2 | 155 | 6,179 | 160,009 | 224,931 | — | — |
| `netcdf4-zlib-span-L/open` | 0 | — | 2,788 | 14,990 | 29 | 390 | 16,689 | 304,426 | 475,058 | 3,801,088 | 3,801,088 |
| `netcdf4-zlib-span-L/variables` | 0 | — | 2,164 | 14,990 | 2 | 179 | 10,220 | 190,072 | 262,396 | 3,801,088 | 3,801,088 |
| `netcdf4-zlib-span-L/slice` | 65,160 | 4 | 486,788 | 499,406 | 7 | 224 | 2,934,144 | 35,856,205 | 51,427,384 | 5,898,240 | 5,898,240 |
| `netcdf4-zlib-span-L/scrub` | 65,160 | 4 | 972,454 | 985,072 | 14 | 937 | 3,976,744 | 131,884,111 | 185,708,523 | 6,946,816 | 6,946,816 |
| `netcdf4-zlib-span-L/place` | 0 | — | 2,164 | 14,990 | 2 | 155 | 11,219 | 207,675 | 286,578 | — | — |
| `netcdf4-zlib-span-S/open` | 0 | — | 2,788 | 12,942 | 29 | 390 | 16,689 | 304,380 | 475,061 | 2,359,296 | 2,359,296 |
| `netcdf4-zlib-span-S/variables` | 0 | — | 1,084 | 12,942 | 2 | 179 | 5,900 | 154,252 | 215,580 | 2,359,296 | 2,359,296 |
| `netcdf4-zlib-span-S/slice` | 16,380 | 4 | 135,629 | 147,279 | 7 | 224 | 739,044 | 10,363,359 | 14,693,191 | 2,883,584 | 2,883,584 |
| `netcdf4-zlib-span-S/scrub` | 16,380 | 4 | 270,299 | 281,949 | 14 | 937 | 1,001,164 | 36,143,544 | 50,581,865 | 3,145,728 | 3,145,728 |
| `netcdf4-zlib-span-S/place` | 0 | — | 1,084 | 12,942 | 2 | 155 | 6,179 | 160,009 | 224,931 | — | — |
| `zarr-v2-blosc-D/open` | 0 | — | 1,584 | 1,584 | 6 | 504 | 15,659 | 321,800 | 535,618 | — | — |
| `zarr-v2-blosc-D/variables` | 0 | — | 426 | 1,584 | 2 | 171 | 9,068 | 112,570 | 165,853 | — | — |
| `zarr-v2-blosc-D/slice` | 16,380 | 4 | 37,996 | 39,154 | 3 | 170 | 656,243 | 4,102,629 | 6,350,509 | — | — |
| `zarr-v2-blosc-D/scrub` | 16,380 | 4 | 300,515 | 301,673 | 10 | 772 | 656,616 | 32,140,975 | 47,523,999 | — | — |
| `zarr-v2-blosc-D/place` | 0 | — | 426 | 1,584 | 2 | 121 | 9,347 | 108,916 | 160,699 | — | — |
| `zarr-v2-blosc-D/codec` | 16,380 | — | — | — | — | 5 | 196,560 | 1,437,389 | 2,312,117 | — | — |
| `zarr-v2-blosc-L/open` | 0 | — | 1,900 | 1,900 | 6 | 457 | 22,859 | 346,310 | 568,712 | — | — |
| `zarr-v2-blosc-L/variables` | 0 | — | 739 | 1,900 | 2 | 173 | 16,268 | 161,906 | 230,310 | — | — |
| `zarr-v2-blosc-L/slice` | 65,160 | 4 | 144,560 | 145,721 | 3 | 173 | 2,607,443 | 15,951,453 | 25,083,978 | — | — |
| `zarr-v2-blosc-L/scrub` | 65,160 | 4 | 1,141,368 | 1,142,529 | 10 | 782 | 2,607,816 | 126,308,260 | 187,199,267 | — | — |
| `zarr-v2-blosc-L/place` | 0 | — | 739 | 1,900 | 2 | 123 | 17,267 | 171,484 | 241,213 | — | — |
| `zarr-v2-blosc-L/codec` | 65,160 | — | — | — | — | 6 | 781,920 | 5,727,400 | 9,246,922 | — | — |
| `zarr-v2-blosc-S/open` | 0 | — | 1,583 | 1,583 | 6 | 455 | 15,659 | 295,208 | 498,324 | — | — |
| `zarr-v2-blosc-S/variables` | 0 | — | 426 | 1,583 | 2 | 171 | 9,068 | 113,034 | 166,470 | — | — |
| `zarr-v2-blosc-S/slice` | 16,380 | 4 | 37,996 | 39,153 | 3 | 170 | 656,243 | 4,100,969 | 6,348,245 | — | — |
| `zarr-v2-blosc-S/scrub` | 16,380 | 4 | 300,515 | 301,672 | 10 | 772 | 656,616 | 32,140,148 | 47,522,257 | — | — |
| `zarr-v2-blosc-S/place` | 0 | — | 426 | 1,583 | 2 | 121 | 9,347 | 109,384 | 161,374 | — | — |
| `zarr-v2-blosc-S/codec` | 16,380 | — | — | — | — | 5 | 196,560 | 1,437,389 | 2,312,117 | — | — |
| `zarr-v3-sharded-D/open` | 0 | — | 3,413 | 3,413 | 5 | 568 | 36,169 | 515,452 | 817,266 | — | — |
| `zarr-v3-sharded-D/variables` | 0 | — | 613 | 3,413 | 2 | 210 | 17,245 | 255,897 | 366,265 | — | — |
| `zarr-v3-sharded-D/slice` | 16,380 | 4 | 139,799 | 142,599 | 3 | 350 | 1,967,139 | 20,102,878 | 31,758,637 | — | — |
| `zarr-v3-sharded-D/scrub` | 16,380 | 4 | 278,830 | 281,630 | 10 | 1,939 | 1,967,512 | 159,040,604 | 244,130,383 | — | — |
| `zarr-v3-sharded-D/place` | 0 | — | 613 | 3,413 | 2 | 160 | 17,524 | 252,265 | 360,279 | — | — |
| `zarr-v3-sharded-L/open` | 0 | — | 4,019 | 4,019 | 5 | 557 | 38,966 | 604,589 | 939,284 | — | — |
| `zarr-v3-sharded-L/variables` | 0 | — | 1,215 | 4,019 | 2 | 212 | 23,034 | 352,373 | 493,942 | — | — |
| `zarr-v3-sharded-L/slice` | 65,160 | 4 | 526,253 | 529,057 | 3 | 446 | 7,820,739 | 81,974,726 | 129,711,330 | — | — |
| `zarr-v3-sharded-L/scrub` | 65,160 | 4 | 1,058,791 | 1,061,595 | 10 | 2,713 | 7,821,112 | 678,968,433 | 1,047,812,559 | — | — |
| `zarr-v3-sharded-L/place` | 0 | — | 1,215 | 4,019 | 2 | 162 | 24,033 | 362,912 | 506,374 | — | — |
| `zarr-v3-sharded-S/open` | 0 | — | 3,412 | 3,412 | 5 | 555 | 36,169 | 508,457 | 806,841 | — | — |
| `zarr-v3-sharded-S/variables` | 0 | — | 613 | 3,412 | 2 | 210 | 17,245 | 255,559 | 365,890 | — | — |
| `zarr-v3-sharded-S/slice` | 16,380 | 4 | 139,799 | 142,598 | 3 | 350 | 1,967,139 | 20,106,123 | 31,765,645 | — | — |
| `zarr-v3-sharded-S/scrub` | 16,380 | 4 | 278,830 | 281,629 | 10 | 1,939 | 1,967,512 | 159,025,808 | 244,098,347 | — | — |
| `zarr-v3-sharded-S/place` | 0 | — | 613 | 3,412 | 2 | 160 | 17,524 | 252,167 | 360,333 | — | — |
| `zarr-v3-zstd-D/open` | 0 | — | 2,799 | 2,799 | 5 | 562 | 32,468 | 509,425 | 806,427 | — | — |
| `zarr-v3-zstd-D/variables` | 0 | — | 613 | 2,799 | 2 | 210 | 17,245 | 255,224 | 365,562 | — | — |
| `zarr-v3-zstd-D/slice` | 16,380 | 4 | 52,381 | 54,567 | 3 | 222 | 656,219 | 6,254,804 | 9,492,654 | — | — |
| `zarr-v3-zstd-D/scrub` | 16,380 | 4 | 414,719 | 416,905 | 10 | 933 | 656,592 | 48,496,123 | 71,195,467 | — | — |
| `zarr-v3-zstd-D/place` | 0 | — | 613 | 2,799 | 2 | 160 | 17,524 | 251,814 | 359,961 | — | — |
| `zarr-v3-zstd-D/codec` | 16,380 | — | — | — | — | 29 | 258,467 | 3,980,402 | 5,822,296 | — | — |
| `zarr-v3-zstd-L/open` | 0 | — | 3,404 | 3,404 | 5 | 514 | 35,457 | 577,604 | 899,257 | — | — |
| `zarr-v3-zstd-L/variables` | 0 | — | 1,215 | 3,404 | 2 | 212 | 23,034 | 351,623 | 493,266 | — | — |
| `zarr-v3-zstd-L/slice` | 65,160 | 4 | 207,207 | 209,396 | 3 | 236 | 2,607,419 | 23,689,830 | 35,995,613 | — | — |
| `zarr-v3-zstd-L/scrub` | 65,160 | 4 | 1,645,094 | 1,647,283 | 10 | 1,004 | 2,607,792 | 190,774,042 | 279,858,648 | — | — |
| `zarr-v3-zstd-L/place` | 0 | — | 1,215 | 3,404 | 2 | 162 | 24,033 | 361,656 | 503,375 | — | — |
| `zarr-v3-zstd-L/warp` | 65,160 | — | 0 | 0 | 0 | 4 | 847,088 | 27,651,325 | 38,686,089 | — | — |
| `zarr-v3-zstd-L/palette` | 0 | — | 0 | 0 | 0 | 0 | 0 | 1,365,229 | 1,538,807 | — | — |
| `zarr-v3-zstd-L/render` | 65,160 | — | 0 | 0 | 0 | 2 | 781,920 | 6,236,401 | 8,340,825 | — | — |
| `zarr-v3-zstd-L/contours` | 65,160 | — | 0 | 0 | 0 | 55 | 1,182,160 | 15,221,759 | 18,875,925 | — | — |
| `zarr-v3-zstd-L/codec` | 65,160 | — | — | — | — | 43 | 769,444 | 15,812,691 | 23,215,150 | — | — |
| `zarr-v3-zstd-S/open` | 0 | — | 2,798 | 2,798 | 5 | 512 | 32,468 | 481,431 | 767,303 | — | — |
| `zarr-v3-zstd-S/variables` | 0 | — | 613 | 2,798 | 2 | 210 | 17,245 | 255,497 | 365,966 | — | — |
| `zarr-v3-zstd-S/slice` | 16,380 | 4 | 52,381 | 54,566 | 3 | 222 | 656,219 | 6,255,061 | 9,493,037 | — | — |
| `zarr-v3-zstd-S/scrub` | 16,380 | 4 | 414,719 | 416,904 | 10 | 933 | 656,592 | 48,492,747 | 71,192,188 | — | — |
| `zarr-v3-zstd-S/place` | 0 | — | 613 | 2,798 | 2 | 160 | 17,524 | 251,943 | 360,073 | — | — |
| `zarr-v3-zstd-S/warp` | 16,380 | — | 0 | 0 | 0 | 4 | 212,948 | 6,954,297 | 9,694,929 | — | — |
| `zarr-v3-zstd-S/palette` | 0 | — | 0 | 0 | 0 | 0 | 0 | 389,554 | 450,335 | — | — |
| `zarr-v3-zstd-S/render` | 16,380 | — | 0 | 0 | 0 | 2 | 196,560 | 1,614,504 | 2,130,318 | — | — |
| `zarr-v3-zstd-S/contours` | 16,380 | — | 0 | 0 | 0 | 48 | 323,856 | 3,924,014 | 4,857,599 | — | — |
| `zarr-v3-zstd-S/codec` | 16,380 | — | — | — | — | 29 | 258,467 | 3,980,402 | 5,822,296 | — | — |
<!-- perf-gate:table:end -->

## Bounds today

Derived from the table above by the same checker, which checks that this
section still matches the table. The bounds themselves are reported, not gated.

<!-- perf-gate:bounds:begin — regenerate with tools/check_perf_gate.py --write -->
#### Bytes read

Each row that reads more than its bound. The bound is stated beside every
scenario in the table above; these are the ones over it.

| Scenario | Bytes read | Bound | Over by |
|---|---:|---:|---:|
| none | | | |

#### Allocations against cell count

The same operation at `S` and at `L` (four times the cells). The bound is
that the count does not change.

| Operation | `S` | `L` | Verdict |
|---|---:|---:|---|
| `grib1-second-order/open` | 3 | 3 | holds |
| `grib1-second-order/decode` | 20 | 20 | holds |
| `grib1-second-order/place` | 3 | 3 | holds |
| `grib1-simple/open` | 3 | 3 | holds |
| `grib1-simple/decode` | 15 | 15 | holds |
| `grib1-simple/place` | 3 | 3 | holds |
| `grib1-spectral-complex/open` | 3 | 3 | holds |
| `grib1-spectral-complex/decode` | 24 | 24 | holds |
| `grib1-spectral-complex/place` | 4 | 4 | holds |
| `grib1-spectral-simple/open` | 3 | 3 | holds |
| `grib1-spectral-simple/decode` | 23 | 23 | holds |
| `grib1-spectral-simple/place` | 4 | 4 | holds |
| `grib2-5.0/open` | 5 | 5 | holds |
| `grib2-5.0/decode` | 16 | 16 | holds |
| `grib2-5.0/place` | 4 | 4 | holds |
| `grib2-5.0/warp` | 4 | 4 | holds |
| `grib2-5.0/palette` | 0 | 0 | holds |
| `grib2-5.0/render` | 2 | 2 | holds |
| `grib2-5.0/contours` | 49 | 54 | grows +5 |
| `grib2-5.3/open` | 5 | 5 | holds |
| `grib2-5.3/decode` | 18 | 18 | holds |
| `grib2-5.3/place` | 4 | 4 | holds |
| `grib2-5.40/open` | 5 | 5 | holds |
| `grib2-5.40/decode` | 298 | 359 | grows +61 |
| `grib2-5.40/place` | 4 | 4 | holds |
| `grib2-5.40/codec` | 282 | 343 | grows +61 |
| `grib2-5.41/open` | 5 | 5 | holds |
| `grib2-5.41/decode` | 25 | 25 | holds |
| `grib2-5.41/place` | 4 | 4 | holds |
| `grib2-5.41/codec` | 9 | 9 | holds |
| `grib2-5.42/open` | 5 | 5 | holds |
| `grib2-5.42/decode` | 16 | 16 | holds |
| `grib2-5.42/place` | 4 | 4 | holds |
| `grib2-5.42/codec` | 1 | 1 | holds |
| `netcdf-classic/open` | 103 | 103 | holds |
| `netcdf-classic/variables` | 109 | 109 | holds |
| `netcdf-classic/slice` | 104 | 104 | holds |
| `netcdf-classic/scrub` | 559 | 559 | holds |
| `netcdf-classic/place` | 85 | 85 | holds |
| `netcdf4-szip/open` | 313 | 313 | holds |
| `netcdf4-szip/variables` | 141 | 141 | holds |
| `netcdf4-szip/slice` | 177 | 177 | holds |
| `netcdf4-szip/scrub` | 816 | 816 | holds |
| `netcdf4-szip/place` | 117 | 117 | holds |
| `netcdf4-szip/codec` | 1 | 1 | holds |
| `netcdf4-zlib/open` | 390 | 390 | holds |
| `netcdf4-zlib/variables` | 179 | 179 | holds |
| `netcdf4-zlib/slice` | 231 | 231 | holds |
| `netcdf4-zlib/scrub` | 982 | 982 | holds |
| `netcdf4-zlib/place` | 155 | 155 | holds |
| `netcdf4-zlib/codec` | 2 | 3 | grows +1 |
| `netcdf4-zlib-span/open` | 390 | 390 | holds |
| `netcdf4-zlib-span/variables` | 179 | 179 | holds |
| `netcdf4-zlib-span/slice` | 224 | 224 | holds |
| `netcdf4-zlib-span/scrub` | 937 | 937 | holds |
| `netcdf4-zlib-span/place` | 155 | 155 | holds |
| `zarr-v2-blosc/open` | 455 | 457 | grows +2 |
| `zarr-v2-blosc/variables` | 171 | 173 | grows +2 |
| `zarr-v2-blosc/slice` | 170 | 173 | grows +3 |
| `zarr-v2-blosc/scrub` | 772 | 782 | grows +10 |
| `zarr-v2-blosc/place` | 121 | 123 | grows +2 |
| `zarr-v2-blosc/codec` | 5 | 6 | grows +1 |
| `zarr-v3-sharded/open` | 555 | 557 | grows +2 |
| `zarr-v3-sharded/variables` | 210 | 212 | grows +2 |
| `zarr-v3-sharded/slice` | 350 | 446 | grows +96 |
| `zarr-v3-sharded/scrub` | 1,939 | 2,713 | grows +774 |
| `zarr-v3-sharded/place` | 160 | 162 | grows +2 |
| `zarr-v3-zstd/open` | 512 | 514 | grows +2 |
| `zarr-v3-zstd/variables` | 210 | 212 | grows +2 |
| `zarr-v3-zstd/slice` | 222 | 236 | grows +14 |
| `zarr-v3-zstd/scrub` | 933 | 1,004 | grows +71 |
| `zarr-v3-zstd/place` | 160 | 162 | grows +2 |
| `zarr-v3-zstd/codec` | 29 | 43 | grows +14 |
| `zarr-v3-zstd/warp` | 4 | 4 | holds |
| `zarr-v3-zstd/palette` | 0 | 0 | holds |
| `zarr-v3-zstd/render` | 2 | 2 | holds |
| `zarr-v3-zstd/contours` | 48 | 55 | grows +7 |

#### Peak heap per cell

`B` is the slope between `S` and `L`: `(peak(L) − peak(S)) / (cells(L) − cells(S))`,
so a fixed overhead `C` cancels out. The floor is the least any implementation
could hold per cell for that operation.

| Operation | `B` today | `C` today | Floor `B` | Gap | Floor is |
|---|---:|---:|---:|---:|---|
| `grib1-second-order/decode` | 32.3 B | 3,383 B | 5 B | 6.5× | output value (4) + mask byte (1); unpacking writes straight into the output |
| `grib1-simple/decode` | 29.0 B | 26 B | 5 B | 5.8× | output value (4) + mask byte (1); unpacking writes straight into the output |
| `grib2-5.0/decode` | 29.0 B | 18 B | 5 B | 5.8× | output value (4) + mask byte (1); unpacking writes straight into the output |
| `grib2-5.0/warp` | 13.0 B | 8 B | 5 B | 2.6× | f32 output (4) + mask (1) per output pixel |
| `grib2-5.0/render` | 12.0 B | 0 B | 4 B | 3.0× | one RGBA pixel |
| `grib2-5.0/contours` | 17.1 B | 52,088 B | 0 B | +17.1 B | marching squares needs a row of state, not a cell's |
| `grib2-5.3/decode` | 29.0 B | 18 B | 5 B | 5.8× | output value (4) + mask byte (1); unpacking writes straight into the output |
| `grib2-5.40/decode` | 29.0 B | 18 B | 5 B | 5.8× | output value (4) + mask byte (1); unpacking writes straight into the output |
| `grib2-5.41/decode` | 28.4 B | 45,801 B | 5 B | 5.7× | output value (4) + mask byte (1); unpacking writes straight into the output |
| `grib2-5.42/decode` | 29.0 B | 18 B | 5 B | 5.8× | output value (4) + mask byte (1); unpacking writes straight into the output |
| `netcdf-classic/slice` | 29.0 B | 992 B | 5 B | 5.8× | output value (4) + mask (1); the plane is read in place |
| `netcdf-classic/scrub` | 29.0 B | 992 B | 5 B | 5.8× | output value (4) + mask (1); the plane is read in place |
| `netcdf4-szip/slice` | 33.0 B | 2,248 B | 9 B | 3.7× | output value (4) + mask (1) + one decompressed f32 chunk element (4) |
| `netcdf4-szip/scrub` | 61.0 B | 3,020 B | 9 B | 6.8× | output value (4) + mask (1) + one decompressed f32 chunk element (4) |
| `netcdf4-zlib/slice` | 33.0 B | 2,248 B | 9 B | 3.7× | output value (4) + mask (1) + one decompressed f32 chunk element (4) |
| `netcdf4-zlib/scrub` | 61.0 B | 3,020 B | 9 B | 6.8× | output value (4) + mask (1) + one decompressed f32 chunk element (4) |
| `netcdf4-zlib-span/slice` | 45.0 B | 1,944 B | 21 B | 2.1× | output value (4) + mask (1) + one decompressed chunk of four f32 planes (16) |
| `netcdf4-zlib-span/scrub` | 61.0 B | 1,984 B | 21 B | 2.9× | output value (4) + mask (1) + one decompressed chunk of four f32 planes (16) |
| `zarr-v2-blosc/slice` | 40.0 B | 1,043 B | 9 B | 4.4× | output value (4) + mask (1) + one decompressed f32 chunk element (4) |
| `zarr-v2-blosc/scrub` | 40.0 B | 1,416 B | 9 B | 4.4× | output value (4) + mask (1) + one decompressed f32 chunk element (4) |
| `zarr-v3-sharded/slice` | 120.0 B | 1,539 B | 9 B | 13.3× | output value (4) + mask (1) + one decompressed f32 chunk element (4) |
| `zarr-v3-sharded/scrub` | 120.0 B | 1,912 B | 9 B | 13.3× | output value (4) + mask (1) + one decompressed f32 chunk element (4) |
| `zarr-v3-zstd/slice` | 40.0 B | 1,019 B | 9 B | 4.4× | output value (4) + mask (1) + one decompressed f32 chunk element (4) |
| `zarr-v3-zstd/scrub` | 40.0 B | 1,392 B | 9 B | 4.4× | output value (4) + mask (1) + one decompressed f32 chunk element (4) |
| `zarr-v3-zstd/warp` | 13.0 B | 8 B | 5 B | 2.6× | f32 output (4) + mask (1) per output pixel |
| `zarr-v3-zstd/render` | 12.0 B | 0 B | 4 B | 3.0× | one RGBA pixel |
| `zarr-v3-zstd/contours` | 17.6 B | 35,643 B | 0 B | +17.6 B | marching squares needs a row of state, not a cell's |

#### Work against the variable, not the plane

An open, a slice and a scrub at `D` (four times the variable, the same plane)
against `S`. The bound is a ratio of 1: the planes nobody asked for cost nothing.

| Operation | Peak heap `D`/`S` | Allocations `D`/`S` | Instructions `D`/`S` |
|---|---:|---:|---:|
| `netcdf-classic/open` | 1.00 | 1.00 | 1.00 |
| `netcdf-classic/slice` | 1.00 | 1.00 | 1.00 |
| `netcdf-classic/scrub` | 1.00 | 1.00 | 1.00 |
| `netcdf4-szip/open` | 1.00 | 1.00 | 1.00 |
| `netcdf4-szip/slice` | 1.00 | 1.15 | 1.00 |
| `netcdf4-szip/scrub` | 1.00 | 1.03 | 1.00 |
| `netcdf4-zlib/open` | 1.00 | 1.00 | 1.00 |
| `netcdf4-zlib/slice` | 1.00 | 1.11 | 1.01 |
| `netcdf4-zlib/scrub` | 1.00 | 1.03 | 1.00 |
| `netcdf4-zlib-span/open` | 1.00 | 1.00 | 1.00 |
| `netcdf4-zlib-span/slice` | 1.00 | 1.03 | 1.00 |
| `netcdf4-zlib-span/scrub` | 1.00 | 1.01 | 1.00 |
| `zarr-v2-blosc/open` | 1.00 | 1.11 | 1.09 |
| `zarr-v2-blosc/slice` | 1.00 | 1.00 | 1.00 |
| `zarr-v2-blosc/scrub` | 1.00 | 1.00 | 1.00 |
| `zarr-v3-sharded/open` | 1.00 | 1.02 | 1.01 |
| `zarr-v3-sharded/slice` | 1.00 | 1.00 | 1.00 |
| `zarr-v3-sharded/scrub` | 1.00 | 1.00 | 1.00 |
| `zarr-v3-zstd/open` | 1.00 | 1.10 | 1.06 |
| `zarr-v3-zstd/slice` | 1.00 | 1.00 | 1.00 |
| `zarr-v3-zstd/scrub` | 1.00 | 1.00 | 1.00 |

#### Work against cell count

Instructions at `L` over `S`. Proportional work is a ratio of about 4
(the cell ratio); spectral inputs grow coefficients, not cells.

| Operation | Instructions `S` | Instructions `L` | `L`/`S` |
|---|---:|---:|---:|
| `grib1-second-order/decode` | 3,214,831 | 12,012,853 | 3.74 |
| `grib1-simple/decode` | 3,159,341 | 12,537,186 | 3.97 |
| `grib1-spectral-complex/decode` | 122,217,776 | 253,221,618 | 2.07 |
| `grib1-spectral-simple/decode` | 122,118,272 | 252,974,075 | 2.07 |
| `grib2-5.0/decode` | 3,160,216 | 12,538,050 | 3.97 |
| `grib2-5.0/warp` | 6,954,142 | 27,653,297 | 3.98 |
| `grib2-5.0/render` | 1,614,321 | 6,238,439 | 3.86 |
| `grib2-5.0/contours` | 3,938,362 | 15,207,364 | 3.86 |
| `grib2-5.3/decode` | 3,874,440 | 14,738,700 | 3.80 |
| `grib2-5.40/decode` | 10,583,529 | 30,606,733 | 2.89 |
| `grib2-5.40/codec` | 9,192,886 | 25,116,761 | 2.73 |
| `grib2-5.41/decode` | 3,051,235 | 11,411,763 | 3.74 |
| `grib2-5.41/codec` | 1,545,713 | 5,496,304 | 3.56 |
| `grib2-5.42/decode` | 2,464,228 | 9,742,453 | 3.95 |
| `grib2-5.42/codec` | 1,286,549 | 5,071,861 | 3.94 |
| `netcdf-classic/slice` | 1,734,765 | 6,706,847 | 3.87 |
| `netcdf-classic/scrub` | 13,539,822 | 53,081,136 | 3.92 |
| `netcdf4-szip/slice` | 6,552,676 | 24,382,671 | 3.72 |
| `netcdf4-szip/scrub` | 51,768,832 | 197,179,114 | 3.81 |
| `netcdf4-szip/codec` | 4,231,177 | 16,044,534 | 3.79 |
| `netcdf4-zlib/slice` | 4,719,801 | 16,876,883 | 3.58 |
| `netcdf4-zlib/scrub` | 36,599,931 | 135,158,076 | 3.69 |
| `netcdf4-zlib/codec` | 1,118,929 | 4,043,108 | 3.61 |
| `netcdf4-zlib-span/slice` | 10,363,359 | 35,856,205 | 3.46 |
| `netcdf4-zlib-span/scrub` | 36,143,544 | 131,884,111 | 3.65 |
| `zarr-v2-blosc/slice` | 4,100,969 | 15,951,453 | 3.89 |
| `zarr-v2-blosc/scrub` | 32,140,148 | 126,308,260 | 3.93 |
| `zarr-v2-blosc/codec` | 1,437,389 | 5,727,400 | 3.98 |
| `zarr-v3-sharded/slice` | 20,106,123 | 81,974,726 | 4.08 |
| `zarr-v3-sharded/scrub` | 159,025,808 | 678,968,433 | 4.27 |
| `zarr-v3-zstd/slice` | 6,255,061 | 23,689,830 | 3.79 |
| `zarr-v3-zstd/scrub` | 48,492,747 | 190,774,042 | 3.93 |
| `zarr-v3-zstd/codec` | 3,980,402 | 15,812,691 | 3.97 |
| `zarr-v3-zstd/warp` | 6,954,297 | 27,651,325 | 3.98 |
| `zarr-v3-zstd/render` | 1,614,504 | 6,236,401 | 3.86 |
| `zarr-v3-zstd/contours` | 3,924,014 | 15,221,759 | 3.88 |

#### Decode above its codec

The share of a decode's instructions spent outside the decompressor, over
the same bytes. What is left once the codec's ceiling is taken out.

| Input | Decode | Codec alone | Outside the codec |
|---|---:|---:|---:|
| `grib2-5.40-L` | 30,606,733 | 25,116,761 | 18% |
| `grib2-5.40-S` | 10,583,529 | 9,192,886 | 13% |
| `grib2-5.41-L` | 11,411,763 | 5,496,304 | 52% |
| `grib2-5.41-S` | 3,051,235 | 1,545,713 | 49% |
| `grib2-5.42-L` | 9,742,453 | 5,071,861 | 48% |
| `grib2-5.42-S` | 2,464,228 | 1,286,549 | 48% |
| `netcdf4-szip-D` | 6,584,459 | 4,231,177 | 36% |
| `netcdf4-szip-L` | 24,382,671 | 16,044,534 | 34% |
| `netcdf4-szip-S` | 6,552,676 | 4,231,177 | 35% |
| `netcdf4-zlib-D` | 4,752,279 | 1,118,929 | 76% |
| `netcdf4-zlib-L` | 16,876,883 | 4,043,108 | 76% |
| `netcdf4-zlib-S` | 4,719,801 | 1,118,929 | 76% |
| `zarr-v2-blosc-D` | 4,102,629 | 1,437,389 | 65% |
| `zarr-v2-blosc-L` | 15,951,453 | 5,727,400 | 64% |
| `zarr-v2-blosc-S` | 4,100,969 | 1,437,389 | 65% |
| `zarr-v3-zstd-D` | 6,254,804 | 3,980,402 | 36% |
| `zarr-v3-zstd-L` | 23,689,830 | 15,812,691 | 33% |
| `zarr-v3-zstd-S` | 6,255,061 | 3,980,402 | 36% |
<!-- perf-gate:bounds:end -->

## Fuel

The instruction tier counts what the native build runs. The fuel tier counts
what the wasm build runs, for every operation that decodes values: each
decode, slice, scrub and codec row. It runs the scenario in
[Wasmtime](https://docs.wasmtime.dev/) with fuel metering on. Wasmtime charges
one unit of fuel for most wasm instructions and none for the few that do no
work of their own, such as `nop`, `drop`, `block` and `loop`, so the same
module on the same input uses the same fuel every time, however busy the
machine is. The `fuel` binary runs every scenario twice, each in a fresh
instance, and fails if the two counts differ. That proves the count is exact
for the module it ran, and no more: a rebuild of the module is a different
module (see **Pinned**).

**Which module.** The published `@fieldglass/wasm` module can't run in
Wasmtime as it is: its exports take JavaScript values through wasm-bindgen,
and it imports wasm-bindgen's glue. So the tier meters
`crates/fieldglass-perf/src/bin/fuel_guest.rs` instead. That is this harness's
own scenarios, built for the same `wasm32-unknown-unknown` target under a
`fuel` profile that copies the shipped `wasm-release` profile setting for
setting (`opt-level = "z"`, LTO, one codegen unit, `panic = "abort"`), then put
through the same `wasm-opt -Oz` from the same pinned binaryen. The decoders in
it are the same source, compiled the same way. What differs:

- **The compiler.** The guest is built with the harness's pinned Rust, like the
  wasm memory tier's bundles. The published module is built with the release
  `ci.yml` and `release.yml` pin, which can be newer.
- **What surrounds the decoders.** The guest carries the harness (the corpus
  reader, the codec-alone rows, Zarr stores) and no wasm-bindgen glue. The
  published module carries the glue and the rest of the JavaScript API. LTO
  inlines across whatever is linked, so a decoder can be inlined differently in
  the two.
- **Size**, as a rough measure of how far apart the two are, measured when the
  tier was added (#1922): the guest is
  1,993,404 bytes after `wasm-opt -Oz`. The published default entry is
  2,145,036 bytes, and the `full` entry, which also has Zarr stores, is
  2,768,020 (the wasm README's bundle table, 0.6.2's build).

`wasm-opt -Oz` on its own moved the fuel rows by −3% to +7% when the tier was
added, which is why the guest goes through it too.

**Only the operation.** The guest prepares the scenario with the same
`Prepared::new` the other tiers use, calls the host's `mark`, runs the
operation, and calls `mark` again. The row is the fuel between the two marks.
Instantiating the module, reading the corpus and preparing are all outside it.
The guest is served a `corpus.json` that lists only its own input, so what it
allocated and freed before the operation does not depend on the rest of the
corpus (#1774).

**Pinned.** Fuel follows the module's bytes and what Wasmtime charges per
instruction. The bytes follow the Rust release (`rust-toolchain.toml`), the
dependencies (`Cargo.lock`) and binaryen (the `BINARYEN_VERSION` the workflows
pin; `run.sh` refuses another). Those pins do not make the bytes identical
everywhere. Source paths are remapped so the checkout's path is not compiled
in, but a guest built at another path in review came out 242 bytes larger
with a different code section, and 14 of the 79 rows moved, by up to +0.245%
(about one unit of fuel per cell on the GRIB2 decodes). So a count is exact for
one build and can move by a few tenths of a percent with the build
environment. What Wasmtime charges is
Wasmtime's choice, with no promise that it stays the same between releases, so
the `wasmtime` crate is pinned exactly in `crates/fieldglass-perf/Cargo.toml`.
Bumping it is a re-record with the bump named as the reason, like a toolchain
bump.

**Tolerance: 2%, either way, with no floor.** Fuel does not wander from run to
run, and between build environments it has moved by at most 0.245%, so most of
the tolerance is not there for noise. It sets how big a change has to be before
the pull request must re-record. 2% matches the instruction tier, so a decoder
change the native count lets through is let through here too, and one it stops
is stopped here. The instruction tier's 40,000 floor is for glibc's allocator
jumping by a fixed amount depending on what preparation left behind. The guest
starts every scenario in a fresh instance with the same allocator history, so
nothing here needs it.

The ratio column compares the two counts, not two speeds: a wasm instruction
and an x86-64 instruction are different units, and Wasmtime compiles the wasm
to machine code before it runs. A ratio that moves says the two builds
diverged. The wasm README's decode table shows a few of these rows; it is not
gated, and release prep re-renders it from this table with
`FIELDGLASS_PERF_FUEL=readme FIELDGLASS_PERF_DOC=docs/performance.md
FIELDGLASS_PERF_README=crates/fieldglass-wasm/README.md cargo run --release
--manifest-path crates/fieldglass-perf/Cargo.toml --bin fuel`, so a change that
moves a count does not also rewrite a README that ships to npm.

<!-- perf-fuel:table:begin — regenerate with crates/fieldglass-perf/run.sh --write -->
| Scenario | Fuel | Instructions | Fuel per instruction |
|---|---:|---:|---:|
| `grib1-second-order-L/decode` | 32,319,944 | 12,012,853 | 2.69 |
| `grib1-second-order-S/decode` | 8,497,861 | 3,214,831 | 2.64 |
| `grib1-simple-L/decode` | 27,972,661 | 12,537,186 | 2.23 |
| `grib1-simple-S/decode` | 7,045,877 | 3,159,341 | 2.23 |
| `grib1-spectral-complex-L/decode` | 1,448,599,369 | 253,221,618 | 5.72 |
| `grib1-spectral-complex-S/decode` | 708,149,635 | 122,217,776 | 5.79 |
| `grib1-spectral-simple-L/decode` | 1,448,098,052 | 252,974,075 | 5.72 |
| `grib1-spectral-simple-S/decode` | 707,940,852 | 122,118,272 | 5.80 |
| `grib2-5.0-L/decode` | 27,908,434 | 12,538,050 | 2.23 |
| `grib2-5.0-S/decode` | 7,030,417 | 3,160,216 | 2.22 |
| `grib2-5.200-S/decode` | 120,112 | 44,791 | 2.68 |
| `grib2-5.3-L/decode` | 36,354,437 | 14,738,700 | 2.47 |
| `grib2-5.3-S/decode` | 9,469,016 | 3,874,440 | 2.44 |
| `grib2-5.40-L/decode` | 87,028,518 | 30,606,733 | 2.84 |
| `grib2-5.40-L/codec` | 71,758,166 | 25,116,761 | 2.86 |
| `grib2-5.40-S/decode` | 27,625,136 | 10,583,529 | 2.61 |
| `grib2-5.40-S/codec` | 23,769,465 | 9,192,886 | 2.59 |
| `grib2-5.41-L/decode` | 42,218,048 | 11,411,763 | 3.70 |
| `grib2-5.41-L/codec` | 24,019,431 | 5,496,304 | 4.37 |
| `grib2-5.41-S/decode` | 11,027,299 | 3,051,235 | 3.61 |
| `grib2-5.41-S/codec` | 6,437,890 | 1,545,713 | 4.16 |
| `grib2-5.42-L/decode` | 26,565,805 | 9,742,453 | 2.73 |
| `grib2-5.42-L/codec` | 14,862,873 | 5,071,861 | 2.93 |
| `grib2-5.42-S/decode` | 6,729,024 | 2,464,228 | 2.73 |
| `grib2-5.42-S/codec` | 3,773,119 | 1,286,549 | 2.93 |
| `netcdf-classic-D/slice` | 4,551,449 | 1,734,765 | 2.62 |
| `netcdf-classic-D/scrub` | 35,612,449 | 13,539,822 | 2.63 |
| `netcdf-classic-L/slice` | 17,655,973 | 6,706,847 | 2.63 |
| `netcdf-classic-L/scrub` | 139,886,814 | 53,081,136 | 2.64 |
| `netcdf-classic-S/slice` | 4,551,449 | 1,734,765 | 2.62 |
| `netcdf-classic-S/scrub` | 35,612,449 | 13,539,822 | 2.63 |
| `netcdf4-szip-D/slice` | 17,247,742 | 6,584,459 | 2.62 |
| `netcdf4-szip-D/scrub` | 134,925,067 | 51,808,007 | 2.60 |
| `netcdf4-szip-D/codec` | 11,008,045 | 4,231,177 | 2.60 |
| `netcdf4-szip-L/slice` | 64,951,787 | 24,382,671 | 2.66 |
| `netcdf4-szip-L/scrub` | 516,432,144 | 197,179,114 | 2.62 |
| `netcdf4-szip-L/codec` | 41,927,740 | 16,044,534 | 2.61 |
| `netcdf4-szip-S/slice` | 17,171,136 | 6,552,676 | 2.62 |
| `netcdf4-szip-S/scrub` | 134,827,305 | 51,768,832 | 2.60 |
| `netcdf4-szip-S/codec` | 11,008,045 | 4,231,177 | 2.60 |
| `netcdf4-zlib-D/slice` | 16,467,919 | 4,752,279 | 3.47 |
| `netcdf4-zlib-D/scrub` | 128,619,281 | 36,640,262 | 3.51 |
| `netcdf4-zlib-D/codec` | 6,303,241 | 1,118,929 | 5.63 |
| `netcdf4-zlib-L/slice` | 57,825,178 | 16,876,883 | 3.43 |
| `netcdf4-zlib-L/scrub` | 459,114,985 | 135,158,076 | 3.40 |
| `netcdf4-zlib-L/codec` | 23,354,394 | 4,043,108 | 5.78 |
| `netcdf4-zlib-S/slice` | 16,390,950 | 4,719,801 | 3.47 |
| `netcdf4-zlib-S/scrub` | 128,523,764 | 36,599,931 | 3.51 |
| `netcdf4-zlib-S/codec` | 6,303,241 | 1,118,929 | 5.63 |
| `netcdf4-zlib-span-D/slice` | 43,520,895 | 10,371,730 | 4.20 |
| `netcdf4-zlib-span-D/scrub` | 127,876,233 | 36,153,290 | 3.54 |
| `netcdf4-zlib-span-L/slice` | 142,379,769 | 35,856,205 | 3.97 |
| `netcdf4-zlib-span-L/scrub` | 444,212,168 | 131,884,111 | 3.37 |
| `netcdf4-zlib-span-S/slice` | 43,499,425 | 10,363,359 | 4.20 |
| `netcdf4-zlib-span-S/scrub` | 127,848,596 | 36,143,544 | 3.54 |
| `zarr-v2-blosc-D/slice` | 12,968,675 | 4,102,629 | 3.16 |
| `zarr-v2-blosc-D/scrub` | 101,892,793 | 32,140,975 | 3.17 |
| `zarr-v2-blosc-D/codec` | 4,847,827 | 1,437,389 | 3.37 |
| `zarr-v2-blosc-L/slice` | 50,755,397 | 15,951,453 | 3.18 |
| `zarr-v2-blosc-L/scrub` | 402,302,644 | 126,308,260 | 3.19 |
| `zarr-v2-blosc-L/codec` | 19,416,963 | 5,727,400 | 3.39 |
| `zarr-v2-blosc-S/slice` | 12,968,348 | 4,100,969 | 3.16 |
| `zarr-v2-blosc-S/scrub` | 101,891,698 | 32,140,148 | 3.17 |
| `zarr-v2-blosc-S/codec` | 4,847,386 | 1,437,389 | 3.37 |
| `zarr-v3-sharded-D/slice` | 46,208,499 | 20,102,878 | 2.30 |
| `zarr-v3-sharded-D/scrub` | 364,207,308 | 159,040,604 | 2.29 |
| `zarr-v3-sharded-L/slice` | 185,105,335 | 81,974,726 | 2.26 |
| `zarr-v3-sharded-L/scrub` | 1,495,187,021 | 678,968,433 | 2.20 |
| `zarr-v3-sharded-S/slice` | 46,208,298 | 20,106,123 | 2.30 |
| `zarr-v3-sharded-S/scrub` | 364,206,038 | 159,025,808 | 2.29 |
| `zarr-v3-zstd-D/slice` | 20,319,445 | 6,254,804 | 3.25 |
| `zarr-v3-zstd-D/scrub` | 157,702,371 | 48,496,123 | 3.25 |
| `zarr-v3-zstd-D/codec` | 13,481,656 | 3,980,402 | 3.39 |
| `zarr-v3-zstd-L/slice` | 76,983,907 | 23,689,830 | 3.25 |
| `zarr-v3-zstd-L/scrub` | 610,496,429 | 190,774,042 | 3.20 |
| `zarr-v3-zstd-L/codec` | 52,174,528 | 15,812,691 | 3.30 |
| `zarr-v3-zstd-S/slice` | 20,319,199 | 6,255,061 | 3.25 |
| `zarr-v3-zstd-S/scrub` | 157,699,118 | 48,492,747 | 3.25 |
| `zarr-v3-zstd-S/codec` | 13,484,932 | 3,980,402 | 3.39 |
<!-- perf-fuel:table:end -->

## Re-recording

A gated number that moves by more than its tolerance fails the `Performance`
workflow until the table is re-recorded, and the pull request that re-records it
says why it moved.

```sh
crates/fieldglass-perf/run.sh --write
```

Instruction counts differ a little between machines, so the table is recorded
from one CI run. A full `run.sh` without `--write`, which is what the workflow
runs, prints the patch `--write` would make to this file from that run's
numbers, under "what --write would record". Copy it from the log and apply it
with `patch -p1`. A raw log downloaded from GitHub starts every line with a
timestamp, so copy from the log view in the browser or strip that prefix
first.

- **Exact tiers** (bytes, requests, allocations, peak heap) move only when the
  code, the corpus or the compiler does. The standard library's own allocations
  are counted, so the harness is pinned to one Rust release in
  `crates/fieldglass-perf/rust-toolchain.toml` (`run.sh` builds the wasm bundles
  with it too, and refuses any other). Bumping it is a re-record with the bump
  named as the reason.
- **Instructions** are allowed 2%, or 40,000 instructions, whichever is
  larger. Two full runs on one machine differ by under 0.02% on almost every
  row, but a row can jump by a fixed amount when glibc's allocator does work
  that preparation set up. On 2026-09-14, `netcdf-classic-S/place` read 123,558
  run alone and 136,757 inside the full run, because malloc took its
  heap-growth path or not. Later, glibc's deferred merging of small freed
  chunks (`malloc_consolidate`) landed inside some operations and not others:
  a change that only added an unused field (#1799) moved `zarr-v3-zstd-S/open`
  and `netcdf-classic-S/slice` by 40,000 to 55,000 instructions and 2 to 5% in
  estimated cycles, and a longer corpus path moved `grib2-5.41-L/codec` by
  157,000 (#1818). The bench now ends preparation with `malloc_trim(0)`, which
  does that merging before the count starts. What is left is where
  preparation's free chunks sit, and on #1818's runs it moved no row by a
  quarter of its tolerance, where one row had moved by more than twice it.
  Turning fastbins off instead (`GLIBC_TUNABLES=glibc.malloc.mxfast=0`) left
  up to 44% of the tolerance in estimated cycles, and forcing the merge with
  one 96 KiB allocation left 60%, against 22% for the trim. That is why the
  bench makes an `unsafe` call to glibc for it. The trim did not stop a new
  input from moving unrelated rows, because parsing `corpus.json` and building
  the catalog still left free chunks in the heap the operation ran on: a dummy
  copy of the three szip inputs moved all 196 rows, `grib2-5.41-L/decode` by
  104,000 (#1774). So the bench now reads the corpus and the catalog on a
  thread of its own, which glibc serves from an arena other than the main
  thread's, and leaks what it returns; the same dummy input then moved no row
  by more than 1% of its tolerance, about what two runs of the same corpus
  differ by. The 40,000 floor covers the remaining jump and nothing bigger:
  most injected faults in the next section moved their rows by far more, and
  the one that stayed inside the 2% tolerance on one sharded-store row still
  failed bytes read. The heap tier is
  not affected either way: dhat counts the sizes requested, which no allocator
  state changes, and the `measure` binary does not trim.
- **wasm memory** is allowed one 64 KiB page either way, the unit linear memory
  grows in.
- **Fuel** is allowed 2% either way, for the reasons in [Fuel](#fuel). `--write`
  re-records its table after the instruction table, because it shows
  instruction counts beside fuel, and the gate fails when the table is not what
  the recorded counts render to. Like the instruction table, it is recorded
  from CI's run. The wasm README's decode table is left alone until release
  prep.
- **The corpus digest** changes when a generator or a pinned writer does. Every
  number may then move with it, and the checker says so before listing them.

## Proving the gates can fail

A gate nobody has seen fail proves nothing, so each was checked by injecting the
fault it exists for, running the harness, and reverting. Measured on the table
above, 2026-09-14.

| Fault injected | Where | What tripped |
|---|---|---|
| An extra copy of the decoded raster, while it is alive | `Session::decode` | Peak heap on all 19 decode rows (+14% to +64%) |
| An allocation per cell | `Session::decode` | Allocations on all 19 decode rows (`grib2-5.0-L`: +65,160, one per cell), and the `S`/`L` verdict turns to "grows" |
| A read and decode of the whole variable in a region decode | `fieldglass-zarr` `read_region` | Bytes read on all nine Zarr slice rows (up to 31× the bound at `D`); instructions on eight of them, with blosc and zstd at a `D`/`S` ratio of 3.4–3.6 |

Two limits the checks showed, worth knowing before trusting a green run:

- **Peak heap only sees a copy that raises the high-water mark.** A first
  attempt copied the finished `Values` buffer after the reader's own buffers
  were freed. Peak heap moved only on the spectral rows; the allocation count
  caught the rest, at +1 each. The two metrics cover each other, which is why
  both are gated.
- **A cheap wasted read hides from instruction counts.** On the sharded store
  the injected decode of each shard failed early, so instructions moved 2–6%,
  inside tolerance on one row. Bytes read still failed on every row. Instruction
  counts are the gate for wasted work; bytes read are the gate for wasted reads.

## The report tier

`crates/fieldglass-perf/run.sh --report` prints, and never gates:

- **Wall time**, native and wasm (baseline and `+simd128`), median of five runs,
  for every scenario the wasm host can run.
- **Ratios to the reference tools** over the same in-memory bytes: eccodes
  for GRIB, netCDF4 for NetCDF (h5py for the szip input, which reads it as plain HDF5, as the file was written), zarr-python for Zarr, xarray beside zarr-python
  on the real data. Each tool's binding floor (one value through the same call)
  is measured and subtracted, but only where the reference took at least three
  floors; below that the row says "binding-dominated", because subtracting a
  floor from a number no larger than it produces nonsense. Spectral GRIB1 is not
  compared: eccodes returns coefficients and synthesizes nothing.
- **The real-data scrub** below.

On the generated corpus most reference rows are binding-dominated: a 2° field
decodes in well under a millisecond. The ERA5 rows are the comparison that means
something.

## Real data

`crates/fieldglass-perf/manifests/era5.json` pins one field held three ways by
the public ARCO-ERA5 bucket on Google Cloud: 2 m temperature, 2020-01-01
00Z–11Z, twelve hourly frames. No ERA5 bytes are committed. The manifest lists
each object's URL, byte range, length and SHA-256; `manifests/build_era5.py`
wrote it by reading the bucket once.

| Container | Source | What the manifest pins |
|---|---|---|
| Zarr | `ar/full_37-1h-0p25deg-chunk-1.zarr-v3` | twelve chunks, the coordinate arrays, and a small authored subset store around them |
| NetCDF classic | `raw/date-variable-single_level/2020/01/01/2m_temperature/surface.nc` | the whole day's file, 49.8 MB |
| GRIB1 | `raw/ERA5GRIB/HRES/Month/2020/202001_hres_sfc.grb2` | twelve message ranges of an 11.7 GB file |

Three things about the bucket were not what the issue assumed, each found by
reading the bytes rather than the names:

- **The `…zarr-v3` store is [Zarr v2](https://zarr-specs.readthedocs.io/en/latest/v2/v2.0.html)** (`.zarray`, blosc lz4). Its `.zarray` and
  `.zmetadata` are rewritten daily as ERA5T is appended, so they cannot be pinned
  by hash. The manifest carries an authored `.zarray` with the shape cut to
  twelve frames and the chunk keys renumbered from 0, around the bucket's own
  chunk bytes.
- **The `.grb2` files are [GRIB edition 1](https://www.nco.ncep.noaa.gov/pmb/docs/on388/)**, on the native N320 reduced Gaussian
  grid, padded to multiples of 120 bytes, with no sidecar index. The builder
  walks message headers to find parameter 167.
- **2020-01-01T00 is time index 1,051,896**, read from the store's own `time`
  array (`hours since 1900-01-01`, one step per index). A calendar-computed
  index was wrong the first time.

**The cache** is `$XDG_CACHE_HOME/fieldglass-perf` (override with
`FIELDGLASS_PERF_CACHE`), one file per object named by its hash, capped at
256 MiB, least recently used evicted first. `tools/fetch_perf_data.py` fetches
what is missing and verifies everything; `--offline` verifies without the
network and fails on anything missing; `--clean` removes the cache. A cached
object that changed on disk fails the run and is not quietly replaced, a fetched
object whose hash is not the manifest's fails and leaves no partial file, and a
cache directory inside the repository is refused. In CI the cache is keyed on
the manifest's hash, so the network is touched only when the manifest changes.

**First run, 2026-09-14** (wall time on one machine, not gated):

| Container | Cells per frame | Bytes read | Bound | Requests | ms per frame | Reference ms per frame |
|---|---:|---:|---:|---:|---:|---|
| Zarr | 1,038,240 | 28,024,263 | 28,024,263 | 18 | 30.7 | zarr-python 2.9, xarray 3.2 |
| NetCDF classic | 1,038,240 | 49,845,328 | 24,927,568 | 1 | 197.1 | netCDF4 3.5 |
| GRIB1 | 819,200 | 13,026,576 | 13,026,576 | 77 | 11.7 | eccodes 2.4 |

eccodes returns the GRIB field's 542,080 reduced-grid points; `Session::decode`
expands them to a 1280 × 640 regular grid, so the comparison includes work
eccodes does not do.

ERA5 is Copernicus Climate Change Service information, used under the
Copernicus license.

## What the first run found

Every one of these was measured, not estimated. None was fixed in the bootstrap:
each bound violation is its own issue, and the findings fixed since are marked
Resolved.

1. **NetCDF read and decoded the whole variable for every plane. Resolved
   (#939 for the decode, #950 for the read).** A slice's peak heap and instructions grew
   with the variable, not the plane (`D`/`S` 3.3–4.0), at 144–160 B per cell
   against a floor of 5–9. The reader now decodes only the region asked for:
   a classic slice reads its runs, a NetCDF-4 slice inflates the chunks it
   covers, and the `D`/`S` ratios are 1.00 for peak heap and 1.00–1.01 for
   instructions on every NetCDF slice and scrub row, at 29 B per cell on
   classic (the decoded-cell cost of finding 2) and 33–61 B on NetCDF-4. A
   classic slice at `S` runs 28% of the old instructions (1,786,193 against
   6,276,125), a NetCDF-4 one 17% (4,732,123 against 28,602,616). Measured by
   hand on a 0.5° hourly `t2m(48, 361, 720)`, release build,
   `Session::decode_slice` per plane went from 84 ms to 1.8 ms (classic) and
   from 241 ms to 4.6 ms (NetCDF-4 zlib, one plane per chunk), against 2.5 ms
   for picking a plane out of a whole-variable memo. What remains is
   the bytes. A chunk spanning several time steps is kept decompressed (64 MiB
   a file, least recently used first), so a scrub inflates it once rather than
   once a frame: `netcdf4-zlib-span` scrubs eight frames over two chunks for
   3.4 times one slice's instructions. On `t2m(48, 361, 720)` with
   netCDF-C's default (24, 181, 360) chunks, a 48-frame scrub went from 3.0 s
   without it to 0.25 s, against 0.28 s for the old memo's decode and
   extraction. The bytes were the file, 6× to 1,231× each row's bound, until
   the reader read through a `ByteSource` (#950). Now opening a session reads a
   classic header, or an HDF5 file's [superblock](https://support.hdfgroup.org/documentation/hdf5/latest/_f_m_t3.html#subsec_fmt3_boot_super) and metadata, and every NetCDF bytes-read row is within its bound: an open reads 448 bytes of
   a classic file (bound 1,512 to 2,592) and 2,788 of a NetCDF-4 one (12,942 to
   14,990), a slice its runs or chunks and the metadata to find them
   (`netcdf-classic-D/slice` 66,604 of 2,098,344 bytes, bound 67,224). Reading
   by range costs round trips: a NetCDF-4 open takes 29 requests, one per
   structure the walk follows. On ERA5 the twelve-frame scrub read the whole
   49.8 MB file; it now reads 24,927,472 bytes in 21 requests, against a bound
   of 24,927,568 (re-measured 2026-10-11; the ERA5 table above is the first run).
2. **A decoded cell costs 29 B where the floor is 5.** The readers return
   `Vec<Option<f64>>` (16 B), `pack_values` copies into a `Vec<f64>` (8 B) and
   the mask (1 B), then `Dtype::Auto` narrows to `f32` (4 B) while all three are
   alive. Zarr slices hold 40 B per cell against a floor of 9.
3. **The AEC decoder allocated per block. Resolved (#762).** [5.42](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-42.shtml) decodes
   allocated 529 times at `S` and 2,054 at `L`, and the external decoder alone
   accounted for 513 and 2,038. On `fieldglass-aec` (ADR-0012) a codec call
   allocates once at both sizes (its output buffer) and a decode 16 times at
   both, so the allocation bound holds. The codec runs 22% of the old
   instructions at `L` (5,249,124 against 23,764,511) and the whole decode 32%
   (9,788,554 against 30,573,243), because samples now scale straight into the
   output instead of passing through a byte buffer.
4. **JPEG 2000's cost is the codec's.** 82–87% of a [5.40](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-40.shtml) decode's instructions
   are in `rust_j2k` 0.5.0, which also allocates more as the grid grows (282 → 343;
   0.4.0 made 300 → 392 for the same instructions, give or take 0.2%).
   With rust-j2k 0.3.0 it was 95–96%, allocating 413 → 551, and 3.7× eccodes
   (OpenJPEG) at 1°; that ratio has not been measured again since. This
   answers the issue's question: the ceiling is the codec's, not the decode path's.
5. **NetCDF-4 slices spent 97–99% of their instructions outside zlib**, which
   was finding 1 again from the other side. With region decode it is 74–76%,
   most of it the decoded-cell cost of finding 2.
6. **A [sharded](https://zarr-specs.readthedocs.io/en/latest/v3/codecs/sharding-indexed/index.html) Zarr slice decodes every chunk in its shard.** Fetching the whole
   shard is the bound (an object source fetches whole objects), but decoding
   it is not: 120 B per cell against 9, and allocations grow with cells (350 → 446).
7. **[Zarr v2](https://zarr-specs.readthedocs.io/en/latest/v2/v2.0.html) blosc on ERA5 is 10.7× zarr-python** (30.7 ms against 2.9 ms per
   frame). Two thirds of a blosc slice's instructions are outside the codec.
8. **Contours hold 17 B per cell** where the floor is a row of state, and
   allocate a few more times as the grid grows.
9. **Opening a Zarr store costs more as the variable grows** (allocations and
   instructions `D`/`S` up to 1.20): the walk does work per chunk key.
10. **`+simd128` buys nothing measurable**, and spectral synthesis is 13× slower
    under wasm than native, against 2–4× for everything else.
