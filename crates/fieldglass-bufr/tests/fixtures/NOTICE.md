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

## The decoder's fixtures (#1995)

Written by `tools/build_bufr_decode_fixtures.py` and read by
`tests/decode.rs`. Each `.bufr` has a `.values.json` beside it: every
subset of every message as eccodes flattens it with `bufr_dump -jf`, one
`[code, value]` pair per entry, a delayed replication factor included and
a reference value 2 03 defines left out. `"text"` is the code `-jf` gives
the characters of 2 05, and `{"skipped": n}` marks the bits 2 06 lets a
reader skip.

`bufr_dump -jf` prints a number with `%g`, six significant digits, which
can't tell two stored values apart. So the values are read with the eccodes
2.48.0 Python API (the `eccodes` wheel from PyPI), at full precision, and
the builder checks that each `bufr_dump -jf` agrees with them as far as it
prints. A message's `values_from` says where its values come from, and an
`eccodes_<version>_jf` member records what that version printed where it
doesn't agree.

- `dwd_temp.bufr.values.json` and `ecmwf_tc_tracks.bufr.values.json`: the
  values of the #1994 fixtures, from eccodes 2.48.0, which the pinned 2.34.1
  agrees with on every value.
- `operators.bufr`: seven messages of one subset each, edition 4, master
  table version 38. eccodes 2.48.0 encoded five of them: 2 01 and 2 02
  cancelled one at a time with a missing value at the changed width
  (ECC-2189), 2 03 defining and cancelling reference values, 2 07, 2 08,
  and missing values of each kind. The builder wrote two bit by bit, since
  eccodes can't encode them: 2 05, and 2 06 before a local element that no
  table defines and before one that Table B does.
- `replications.bufr`: seven messages encoded by eccodes 2.48.0. Fixed
  replication nested in fixed replication (ECC-971), each of 0 31 000, 001
  and 002, a descriptor after a delayed replication inside Table D entry
  3 06 017 (ECC-2195), a delayed factor of 0 followed by more descriptors
  (ECC-2300), delayed replications nested two and three deep with an empty
  inner one (ECC-2153), and three subsets with their own factors.
- `divergences.bufr`: three messages written bit by bit, whose values are
  the specification's; see below.

eccodes 2.48.0 is the value oracle for the hand-built cases it encodes,
not the pinned 2.34.1, because the ECC numbers above are fixes made after
2.34.1 (in 2.45 to 2.48). 2.34.1 agrees with 2.48.0 on all of them but one:
in the three-deep nested replication it stops reading after the empty
inner replication, and loses the rest of the subset (ECC-2153).

eccodes keeps a text's trailing spaces in the data and drops them when it
prints, so the tests compare text without trailing spaces. It writes a
missing text as zero octets rather than all ones, and reads one back as
missing; the reader reads a text whose every bit is clear as missing too
(`Value::Missing`).

### Where eccodes is not the reference for values

The three messages of `divergences.bufr`, each against the WMO Manual on
Codes (WMO-No. 306, Vol. I.2, from `wmo-im/BUFR4` v47):

- Table C note 10, "Data description operators shall not be applied to
  Table B, Class 31 entries": a 0 31 001 factor read while 2 01 130 is in
  force is 8 bits. eccodes 2.34.1 widens it and runs out of data; 2.48.0
  reads it as the note says. ADR-0020 decision 9 expected eccodes to differ here, as
  2.34.1 does.
- Table B note 127, on 0 31 011: "the value of the single element defined
  by the following descriptor is repeated N times". For a single element,
  as under the message's 0 31 011, reading it once and repeating it is the
  note's value. The note doesn't cover a delayed repetition of several
  descriptors, as under the message's 0 31 012 (0 07 004 and 0 12 103):
  reading those once and repeating them is this reader's generalization of
  it, not a value the specification gives. eccodes 2.34.1 and 2.48.0 read
  both as a replication, once per repetition, and run out of data.
- Table C, 2 06 YYY: "YYY bits of data are described by the immediately
  following descriptor", one descriptor. After 2 06 006, the code table
  element 0 02 001 is 6 bits, and the 0 12 101 after it is read as Table B
  gives it. eccodes 2.34.1 and 2.48.0 read 0 02 001 at 6 bits too, then
  read 0 12 101 at 6 bits with scale 0 as well, as if the 2 06 still held.

## Compressed messages (#1996)

Written by `tools/build_bufr_decode_fixtures.py` and read by
`tests/decode.rs`, with a `.values.json` beside each as for #1995. A
compressed message's values are read with the eccodes 2.48.0 Python API,
one array per element across the subsets, and `bufr_dump -jf`, which
prints an element that varies as a list and one that doesn't as a single
value, is spread over the subsets to compare.

The layout is the WMO Manual on Codes (WMO-No. 306, Vol. I.2), Regulation
94.6.3, note 2, as the WMO Guide to Table Driven Code Forms, layer 3,
section 3.1.5, sets it out: for each element, the local reference value R0
at the element's width, a 6-bit increment width NBINC, then one increment
of NBINC bits per subset. NBINC 0 means no increments and the same value in
every subset, missing in all of them when R0 is all ones. An increment of
all ones is missing in its subset. Character data counts NBINC in octets.
The Manual's own text was not to hand (the WMO library's copy could not be
fetched); the guide, eccodes, BUFRLIB (NCEPLIBS-bufr `rdcmps`) and
pybufrkit all read these rules the same way.

- `ecmwf_tc_ensemble.bufr.values.json`: the values of #1994's compressed
  ensemble track, one subset per ensemble member (members 5, 26 and 44).
  2.34.1 agrees with 2.48.0 on every value.
- `synop_compressed.bufr`: one compressed SYNOP of 13 stations (3 07 080,
  edition 4, master table version 13) from Moscow (center 4), cut at byte
  2961 from the GTS bulletin file
  `Z__C_EDZW_20261213124100_bda01,synop_bufr_999999_999999__MW_598.bin` on
  <https://opendata.dwd.de/weather/weather_reports/synoptic/international/>,
  pinned by its SHA-256 in the builder. DWD relays it under CC BY 4.0
  (source: Deutscher Wetterdienst); the observations are Armenian stations'
  SYNOPs, WMO core data exchanged without restriction under the WMO Unified
  Data Policy (Resolution 1 (Cg-Ext(2021))). 2.34.1 agrees with 2.48.0 on
  every value.
- `compressed.bufr`: eight messages. eccodes 2.48.0 encoded three:
  numbers, codes and text that vary, a value missing in one subset, an
  element missing in all and one the same in all; 2 01, 2 02, 2 07 and 2 08
  in force; and delayed replications whose counts the subsets share. The
  builder wrote five bit by bit: 2 05 and a 1-bit element, 2 06 before a
  local element, 2 03, a delayed factor whose increments are all the same,
  and subsets that disagree on a delayed count, which the reader refuses.

eccodes writes a compressed text that varies with R0 set to the first
subset's text, not all zeros, and pads a text shorter than the field with
NUL octets rather than spaces. It stops reading a text at the first NUL,
so the tests compare text without trailing NULs or spaces. The
reader reads R0 only when NBINC is 0, as eccodes and BUFRLIB do, and keeps a
text as the message holds it.

A 1-bit element is never missing (ADR-0020), compressed or not: a 1-bit
increment of 1 on 0 31 031 is the value 1, as eccodes reads it. pybufrkit
reads it as missing.

### Where eccodes is not the reference for compressed values

- A delayed replication factor whose increments are all the same (R0 1,
  NBINC 2, increments 1 and 1): every subset's count is 2, so the subsets
  agree, which is all the layout needs. eccodes 2.34.1 and 2.48.0 refuse
  any factor with a non-zero NBINC ("Function not yet implemented");
  pybufrkit reads it as 2.
- 2 03 YYY in a compressed message (ECC-2136): each new reference value is
  R0 at YYY bits, sign in the first, then NBINC and the increments, as for
  any field in section 4. BUFRLIB reads it so (`rdcmps` reads every numeric
  node of the subset, the 2 03 ones included, as R0, NBINC and an increment,
  and `ups` applies the sign), and pybufrkit does too (it asks NBINC to be
  0). eccodes reads the YYY bits alone, with no NBINC, and since 2.45
  (ECC-2136) writes them that way, so this message runs it out of data:
  "Number of bits left=68 but element size=99". A compressed message eccodes
  wrote with 2 03 would not read here, nor in BUFRLIB. The Manual's text on
  this was not checked; this follows the two decoders that agree, pending
  the owner's call.
