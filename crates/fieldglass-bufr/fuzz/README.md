# fieldglass-bufr fuzzing

A [`cargo-fuzz`](https://github.com/rust-fuzz/cargo-fuzz) target for the BUFR
message scan, sections 0 to 3 and the descriptor expansion. The scan follows
lengths the file states: each message's total length and each section's
length, and a descriptor list that Table D sequences and replications expand.
The target opens arbitrary bytes, walks everything the result exposes and
expands every message, and asserts nothing panics, the messages lie inside the
source in file order, and every section a message reports lies inside it
(#1994).

This crate is intentionally **not** a member of the workspace, so the standard
stable-toolchain gates (`cargo fmt/clippy/test --workspace`) never try to build
the nightly-only libFuzzer target.

## Run

```sh
# from crates/fieldglass-bufr/fuzz
cargo +nightly fuzz run scan --target x86_64-unknown-linux-gnu
```

The seed corpus under `corpus/scan/` is the crate's five reader fixtures (see
`../tests/fixtures/NOTICE.md`): DWD SYNOP and TEMP messages, ECMWF cyclone
tracks, a compressed ensemble message and a hand-built edition 3 message.
