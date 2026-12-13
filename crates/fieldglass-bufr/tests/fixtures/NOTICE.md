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

## The reader's fixtures (#1994)

Written by `tools/build_bufr_fixtures.py`, which pins each download by its
SHA-256, and read by `tests/reader.rs`. Each `.bufr` has a
`.eccodes.ref.json` beside it, read with the eccodes 2.34.1 command line
tools (`bufr_dump -js` for the header keys, `bufr_dump -d` for the expanded
descriptors, `bufr_ls` for the offsets and lengths).

DWD's and ECMWF's open data servers keep a file for a few days only, so the
URLs in the builder stop working soon after the pins were taken (2026-12-12).
The committed files are the record, and the pins say which bytes they are.

- `dwd_synop.bufr`: a whole DWD SYNOP bulletin file,
  `Z__C_EDZW_20261211001700_bda01,synop_bufr_GER_999999_999999__MW_052.bin`
  from <https://opendata.dwd.de/weather/weather_reports/synoptic/germany/>.
  Seven edition 4 messages from German stations (center 78, master table
  version 31, local table version 8), with the WMO abbreviated headings of
  the bulletins between them. They use DWD's local descriptors 0 20 237 to
  239 with no 2 06 before them, so the reader lists them with a refusal.
- `dwd_temp.bufr`: one radiosonde message (station 10618, sequence
  3 09 056) cut at byte 357732 from DWD's TEMP bulletin file
  `Z__C_EDZW_20261211005805_bda01,temp_bufr_999999_999999__MW_333.bin`, from
  <https://opendata.dwd.de/weather/weather_reports/radiosonde/bufr/>. Only
  the message DWD itself made (center 78) is kept: the file's other
  messages come from other WMO members.
- `ecmwf_tc_tracks.bufr`: ECMWF's tropical cyclone tracks from the
  deterministic forecast of 2026-12-12 00 UTC,
  `20261212000000-360h-oper-tf.bufr` from
  <https://data.ecmwf.int/forecasts/20261212/00z/ifs/0p25/oper/>, whole:
  eleven uncompressed messages of one subset, master table version 35.
- `ecmwf_tc_ensemble.bufr`: one compressed message of three subsets, cut at
  byte 348711 from the ensemble's track file of the same run,
  `20261212000000-360h-enfo-tf.bufr`.
- `edition3_structure.bufr`: hand-built by the builder. An edition 3 message
  with a section 2, naming master table version 12 (read as 13), whose
  descriptors cover a Table D sequence, a fixed replication, a delayed
  replication nesting a fixed one, a delayed repetition, a delayed
  replication of 70 descriptors once written out, and the operators 2 01,
  2 02, 2 03, 2 05, 2 06 (before a local descriptor), 2 07 and 2 08. Its
  section 4 is zero bytes, so it is no decode fixture.

DWD's open data is under CC BY 4.0, source: Deutscher Wetterdienst
(<https://www.dwd.de/EN/service/legal_notice/legal_notice_node.html>).
ECMWF's open data is under CC BY 4.0, source: ECMWF
(<https://www.ecmwf.int/en/forecasts/datasets/open-data>).

### Where eccodes is not the reference

`bufr_dump -d` writes a delayed replication's descriptor with its `XX`
rewritten to count the descriptors that follow the factor once fixed
replications inside it are written out. At 2.34.1 it does so whatever the
count, so the last replication of `edition3_structure.bufr`, `1 02 000`
over a factor and 70 descriptors, is written `170000`, which is no
descriptor: `XX` has six bits. Later eccodes keeps the descriptor's own code
from 64 on (ECC-1958). The reader keeps every replication as the message
wrote it, with its members, and the test writes the expansion out the way
2.34.1 does to compare.

### Bundled Table D entries that can't be expanded

Two entries in eccodes' copies of the older master table versions, which
the crate bundles for versions 2 to 30, can't be expanded as written:

- `3 13 043` in versions 3 to 6 has a `1 12 000` with only 11 descriptors
  after it, one `0 06 012` short of the WMO entry.
- `3 08 015` and `3 08 016` in versions 7 to 13 name `0 01 205`, an element
  in the range Table B reserves for local use, which no version defines.

A message that names one of them is refused as unsupported, with a reason
that names the Table D entry and the version, not as malformed: the fault
is in the table, not in the message. `hostile.rs`
`a_fault_in_a_bundled_table_entry_is_not_the_messages` holds both.
