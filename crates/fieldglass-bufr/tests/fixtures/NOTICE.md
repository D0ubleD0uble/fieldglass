# fieldglass-bufr test fixtures

## `wmo_bufr.ref.json`

The oracle `tests/wmo_tables.rs` and `tests/code_flag_tables.rs` check the
generated tables against. Written
by `tools/gen_wmo_bufr_tables.py` from the same pinned downloads as the
tables, so regenerating writes both:

- `wmo-im/BUFR4` (MIT), the releases v31 to v47, each pinned by commit and by
  the SHA-256 of its GitHub archive (the pins are in the generator and in the
  oracle's `bufr4` member);
- eccodes 2.48.0 (Apache-2.0), commit
  `19e71ddcc8f45862a3909b4dae690c3cc95bbc16`, for the copies of master table
  versions 2, 6 and 13 to 30 in `definitions/bufr/tables/0/wmo`.

It holds the latest tables as parsed from the BUFR4 CSVs (Table B with name,
unit, kind, scale, reference and width; Table D; Table C; the code and flag
tables), and, for every older version, each Table B and Table D entry whose
definition differs from the latest (decode or the unit's meaning) or which
the latest lacks, read from that version's own tables, with the name and
unit the lookup reports for it. It is built version by version, not from the version
ranges the Rust tables hold, so the test checks the range lookup.

The data is the WMO's and ECMWF's, under the terms in the crate's `NOTICE`.
