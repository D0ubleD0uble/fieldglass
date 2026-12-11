# fieldglass-geotiff fuzzing

A [`cargo-fuzz`](https://github.com/rust-fuzz/cargo-fuzz) target for the TIFF
structure reader. `Tiff::read` follows offsets the file chooses: the first-IFD
offset, each IFD's entry count and next-IFD offset, each entry's value offset
and count, and the strip and tile arrays. The target reads arbitrary bytes and
then walks everything the result exposes, and asserts nothing panics, loops,
or reports a block outside the file.

This crate is intentionally **not** a member of the workspace, so the standard
stable-toolchain gates (`cargo fmt/clippy/test --workspace`) never try to build
the nightly-only libFuzzer target.

## Run

```sh
# from crates/fieldglass-geotiff/fuzz
cargo +nightly fuzz run parse --target x86_64-unknown-linux-gnu
```

The seed corpus under `corpus/parse/` is ten of the crate's GDAL fixtures (see
`../tests/fixtures/NOTICE.md`): classic and BigTIFF, both byte orders, strips
and tiles, a COG, a file with a mask and overviews, a planar file, and the JPEG
and palette imagery.
