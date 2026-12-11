# 0020 — BUFR reads as features and reports, not as fields

**Status:** Accepted (2026-12-10, the owner's four decisions on #1992).
Written 2026-12-11. Governs the BUFR epic #1991: #1993, #1994, #1995, #1996,
#1997 and #1998, with #1999, #2000 and #2001 after them. Shares #1974
(`Format::Bufr` detection, breaking) with the GeoTIFF epic.

## Context

BUFR (WMO FM 94) is the format the WMO uses to exchange observations: surface
reports from land stations and ships (SYNOP), radiosonde soundings (TEMP),
aircraft reports, tropical-cyclone tracks, and much more. DWD and ECMWF
publish it openly. Fieldglass can't open it today. `fieldglass_core::Format`
has no variant for it, and nothing in the workspace reads it.

A BUFR message is a run of six sections. Editions 3 and 4 share the layout
except for section 1, as eccodes' definitions spell it out
(`definitions/bufr/boot_edition_{3,4}.def`, `section.1.{3,4}.def`,
`section.3.def`, `section.4.def`, `section.5.def`):

| Section | Holds | Edition 3 | Edition 4 |
| --- | --- | --- | --- |
| 0 | `BUFR`, total length (octets 5 to 7), edition (octet 8) | same | same |
| 1 | Identification | 1-octet sub-center (5) and center (6), data category (9) and subcategory (10), master table version (11), local table version (12), year of century (13) to minute (17) | 2-octet center (5 to 6) and sub-center (7 to 8), data category (11), international (12) and local (13) subcategory, master table version (14), local table version (15), 4-digit year (16 to 17) to second (22) |
| 2 | Optional local section, present when bit 1 of section 1's flag octet is set | same | same |
| 3 | Number of data subsets (octets 5 to 6), flags (octet 7: bit 1 observed data, bit 2 compressed), then the descriptors, two octets each | same | same |
| 4 | The data, a bit stream from octet 5 | same | same |
| 5 | `7777` | same | same |

Section 1 also names the master table number (octet 4), 0 for meteorology.

The data in section 4 can't be read without tables. Section 3 holds a list of
descriptors, each 16 bits split as F (2 bits), X (6) and Y (8). F = 0 is an
element from Table B, which gives its unit, scale, reference value and width
in bits. F = 1 replicates the descriptors that follow, either a fixed number
of times or a number read from the data (the delayed replication factors
0 31 000, 0 31 001 and 0 31 002, and the repetition factors 0 31 011 and
0 31 012). F = 2 is a Table C operator that changes how later elements are
read. F = 3 is a Table D sequence that expands into other descriptors. So a
message is decoded by expanding its descriptor list through Tables D and C
and reading each element at the width Table B gives it, and those widths
depend on the table version the message names. A missing value is an element
with every bit set (the WMO binary guide, "Guide binary 1B").

One message carries one or more data subsets, each one report: a station's
observation, one sounding, one ensemble member's track. In a compressed
message the values are stored element by element across subsets (a reference
value, a 6-bit increment width, then one increment per subset) rather than
subset by subset. Compression is a storage detail. A subset reads the same
either way.

Two more facts from the Manual on Codes shape the error surface. Classes 48
to 63 of Table B, and entries 192 to 255 in every class, are reserved for
local use (Table B, notes 5 and 6), so a message that uses one can't be read
with the WMO tables alone. Operator 2 06 YYY exists for that case: "YYY bits
of data are described by the immediately following descriptor", which lets a
reader skip a local element it doesn't know. It applies to element
descriptors only (Table C, note 12).

So BUFR isn't gridded. A report is a tree of named values (replication
nests), and its position, if it has one, is one of its values. That fits
neither half of `Session` today. `Addressing::Messages` assumes every message
is a `Field` on a `GridGeometry`, and `MessageListing` carries a grid, a
placement and grid support for each message. `Addressing::Variables`
assumes named arrays over shared dimensions.

Others have faced the same shape. CF chapter 9, "Discrete Sampling
Geometries", names six feature types (`point`, `timeSeries`, `trajectory`,
`profile`, `timeSeriesProfile`, `trajectoryProfile`), and netCDF-Java's
Common Data Model reads observation formats, BUFR among them, as those
feature types. OGC CoverageJSON's domain types describe the same shapes in
JSON.

The scoping pass on #1991 (2026-12-10) found no Rust crate to build on:
`tinybufr` 0.1.3, `bufr` 0.1.1 and `rustbufrkit` are partial or unmaintained.

## Decision

Names below are provisional, in the sense of
[`docs/architecture/planned/README.md`](../architecture/planned/README.md):
the implementing issue may rename them, and a name the codebase already uses
wins over a new one. Decisions 1 to 4 are the owner's. The rest is this
record's design within them, written so #1993 to #1998 can be built from it.

### 1. First-release decode scope (owner decision 1, 2026-12-10)

In 0.7.0 the decoder reads:

- editions 3 and 4, sections 0 to 5;
- Table D expansion, and fixed and delayed replication;
- operators 2 01 (data width), 2 02 (scale), 2 03 (reference values),
  2 05 (characters), 2 06 (local descriptor width), 2 07 (scale, reference
  and width together) and 2 08 (character width);
- missing values;
- uncompressed and compressed messages with any number of subsets.

That covers DWD's SYNOP, TEMP and ship reports and ECMWF's cyclone tracks.

Out of scope, and so a reason rather than a decode:

- 2 04 (associated fields) and the quality-control and bitmap operators
  2 22 to 2 37. A message that uses one stops with a reason naming the
  operator. They stay in #1999, unplanned.
- Edition 2, local tables and NCEP PrepBUFR. They stay in #2000, unplanned.
  A category 11 message, which carries tables rather than data, lists and is
  not applied.

### 2. Each message decodes with the table version it names (owner decision 2, 2026-12-10)

The crate ships the latest WMO master tables plus a generated table of older
definitions. The owner measured, on 2026-12-10, every Table B element (scale,
reference, width) and Table D sequence against the latest, over
`wmo-im/BUFR4` v31 to v47 and eccodes' copies of v2 to v44:

| Versions | Entries that decode differently with the latest tables |
| --- | --- |
| v2 to v12 | 30 |
| v13 to v18 | 64 |
| v19 to v35 | none |
| v36 and v37 | one, 0 15 083, added with reference 0 and corrected to -8192 in v38 |
| v38 to v47 | none |

Nothing has been removed since v31; older versions hold 26 Table B elements
and 4 sequences the latest lacks. So "entries are only added" holds from
about v19, apart from one corrected error, and not for older archives.

The generator (`tools/gen_wmo_bufr_tables.py`, #1993) therefore emits:

- the latest Table B, C and D, from `wmo-im/BUFR4` at a pinned tag (v47);
- for every entry that differs in any older version, the older definition
  keyed by the range of versions it applies to (about 95 entries today);
- the entries that older versions have and the latest lacks.

The decoder reads each element with the definition for the message's master
table version. The generator fails when a new release redefines an existing
entry, so a change is reviewed rather than absorbed. Versions 31 and later
come from `wmo-im/BUFR4` (MIT). Versions 2 to 30 exist only in eccodes'
definitions (Apache-2.0). Both are recorded in `DATA_NOTICES` and in a
`NOTICE` file in the new crate.

A message that names a master table version newer than the build's latest
decodes with the latest, and says so as data: its listing carries the version
it named and the version used, and a host that sees them differ shows a note.
A host never reads the wording to decide.

### 3. A general features source, plus BUFR's own report view (owner decision 3, 2026-12-10)

`Session` gains a general "features" source that follows the CF Discrete
Sampling Geometry and netCDF-Java CDM feature types, not a BUFR-only
"reports" addressing:

- A non-exhaustive set of feature types: point, timeSeries, profile and
  trajectory, with timeSeriesProfile and trajectoryProfile free to follow.
  All four are named from the start, so the set can grow in patches. The
  first release implements **point**, the station map.
- BUFR maps onto them naturally: a SYNOP as a point (or a timeSeries per
  station), a TEMP as a profile, cyclone tracks and aircraft reports as
  trajectories.
- BUFR's own report view stays beside it as a second, BUFR-specific view:
  each element's descriptor, name, value and unit, keeping nested
  replication. Not every message flattens into a feature, and a user reading
  a report wants it as the message says it.
- New types are `#[non_exhaustive]` with private fields. The DTOs are plain
  data built in the umbrella (ADR-0006). CoverageJSON's domain types are a
  reference for the JSON shape.
- CF DSG NetCDF files join the same model later, as #2001 (unplanned).

### 4. The first view is the report table plus stations on the map (owner decision 4, 2026-12-10)

Every message opens to its reports: descriptor, name, value, unit and code
meaning. Picking an element draws the reports that have a position as colored
points over the existing map and overlays, with the full report on hover.
That is the point feature type. A skew-T for soundings and track lines for
trajectories stay in #2000, unplanned.

### 5. A new crate, `fieldglass-bufr`, that links only `core`

The reader is our own, as for every other format, in a new crate that
depends on `fieldglass-core` and nothing else (ADR-0010 decision 6; the
conventions' "A format crate stays lightweight"). #1994's acceptance names
the check: `cargo tree -p fieldglass-bufr` shows only `core`. The tables are
compiled-in data, so they add bytes and no dependency. Table B, C and D are
in a default `wmo-tables` feature. The code and flag tables (537 files,
2.2 MB as eccodes' text for v44) go behind a `code-tables` feature, and #1993
measures what each adds to the wasm bundle against the 5% gate.

The crate reads through `ByteSource` like the GRIB readers (ADR-0005) and
finds messages by the same scan-for-marker rule (#1974). It records what it
finds as it goes (ADR-0005 decision 4): each message's offset and section
ranges, and, once a message is walked, where each subset starts in an
uncompressed message and where each element's increments start in a
compressed one. So reading one subset again costs that subset, not the
message.

Its public types follow ADR-0018: `#[non_exhaustive]`, private fields with
accessors. Table D recursion depth, the expanded descriptor count,
replication counts and the subset count times the elements per subset are
bounded through `core::output_limits`, and the crate gets fuzz targets for
the scan, the expansion and both decode paths.

### 6. The session around BUFR, and the report view

The provisional shape, all built in the umbrella with `api_type!`:

- `SourceFormat::Bufr`, spelled `bufr` on the wire.
- `Addressing::Features`, which a BUFR session answers. A message-addressed
  call (`message`, `decode`) or a variable-addressed one on a BUFR session
  is `wrong_addressing`, and a report or feature call on a GRIB or NetCDF
  session is too. `Session::count()` answers 0 for a BUFR session, as it
  does for an array dataset, because its documentation promises that every
  index below it is a `message(i)`.
- `Session::report_messages()`: one `ReportMessage` per BUFR message, read
  from sections 0 to 3 only. Index, offset and length, edition, center and
  sub-center, data category and subcategories, the master table version named
  and the version used (decision 2), the local table version, the typical
  date and time, the subset count, the observed and compressed flags, and a
  refusal when sections 0 to 3 already show the message can't be decoded
  (decision 8).
- `Session::report(message, subset)`: one subset as a tree of entries. An
  entry is an element (descriptor, name, unit, value, and the code or flag
  meaning when the `code-tables` feature is on and the element is coded) or
  a replication (its descriptor, its count, and one list of entries per
  repetition). A value is a number, a text or missing. Descriptors cross as
  the FXXYYY number (12101 for 0 12 101, 301001 for 3 01 001), which is how
  eccodes and the WMO tables key them; the name and unit are labels.

A report from a compressed message reads exactly as one from an uncompressed
message. Operators are applied, not shown: an element read under 2 02 or
2 07 carries its changed scale in its value, and an element skipped through
2 06 is listed with its descriptor, its width and no value, so the reader
can see it was there.

### 7. The point feature, and how a host asks for one element across reports

A host picks an element by descriptor and occurrence: `ElementKey {
descriptor, rank }`, where `rank` counts from 1 the times that descriptor
appears in the expanded subset. That separates a SYNOP's several
temperatures at different heights, and it is close to eccodes' `#rank#key`
rule, so a value a host draws can be checked against `bufr_dump`. eccodes
ranks by key name rather than by descriptor, and a few descriptors share a
name (0 05 001 and 0 05 002 are both `latitude`), so the oracle tests map
between the two. A report that doesn't reach that rank has no value for it.

- `Session::report_elements()` lists the keys the file's reports carry, with
  name, unit and how many reports have a value, for the element picker.
- `Session::feature_types()` answers which feature types this session can
  present. A BUFR file whose reports carry positions answers `[point]` in
  0.7.0.
- `Session::points(request)` returns `PointFeatures` for one `ElementKey`
  over every message in the file, or one message when the request names it.
  It is columnar, as ADR-0006 decision 2 asks of bulk data: latitude,
  longitude and value columns (`Values`, so the element type follows the
  source), a `u8` mask for a missing value, and the message index and subset
  index of each point, which is what a host's hover asks `report` for.

A report has a position when it carries a latitude (0 05 001 or 0 05 002)
and a longitude (0 06 001 or 0 06 002). A report without one is left out of
the points and counted. Color stays decided in Rust: the point values go
through the same `ColorRange` and `Palette` path as a field's (ADR-0006
decision 3). Drawing the points over the map and overlays, and the hover, are
the host's (#1998), over the same lon/lat projection the overlays use.

### 8. A message that can't be decoded stays in the list, with its reason

Nothing is dropped silently. A message the reader can't decode still lists
from sections 0 to 3, and every other message in the file decodes normally.
A refusal names its cause and, where there is one, the descriptor. Most
causes show in the expanded descriptor list, so the listing carries them;
the replication mismatch and some size bounds only show while section 4 is
read, so they arrive as the error of `report` or `points` instead:

- an operator out of scope (2 04, 2 21, 2 22 to 2 43), named;
- a local descriptor (class 48 to 63, or entry 192 to 255) with no preceding
  2 06, or any descriptor the message's table version doesn't define;
- a compressed message whose subsets disagree on a delayed replication count
  (#1996);
- a size past an `output_limits` bound, which is `unsupported` rather than
  corrupt, as for an HDF5 listing past its cap (ADR-0016);
- an edition other than 3 or 4, or a tables message (category 11).

`report` and `points` on a refused message fail with `unsupported` for a
message that is valid and out of scope, and `decode` for one that is
malformed (section lengths that disagree, no `7777`). A whole-file `points`
skips refused messages and returns their indices beside the points, so the
host can say "3 messages not drawn" and why. The shape of the refusal's
structured context follows #1072, as ADR-0019's refusal does.

### 9. Oracles

eccodes 2.34.1 `bufr_dump -jf`, committed as `.eccodes.ref.json` snapshots,
is the oracle for header keys, the expanded descriptors and values.
pybufrkit (MIT) is a second opinion where the two disagree, and where both
disagree with the Manual on Codes the Manual wins, with the evidence
recorded as for every other format. Fixtures are real DWD SYNOP and TEMP
files (licence to confirm), an ECMWF tropical-cyclone track (CC BY 4.0, only
available while a storm is active), and hand-built cases encoded with
eccodes for each operator.

## What was rejected

- **Bending `Field`.** A report isn't a grid, and a field of one cell per
  station would lose the report's structure, its text values and its
  replication. `Field` and `GridGeometry` stay untouched.
- **A BUFR-only "reports" addressing.** The epic's first proposal. The owner
  took the general features source (decision 3), so CF DSG NetCDF (#2001)
  joins the same station map instead of a second one.
- **Features only, no report view.** A report without a position, a status
  report, or one made mostly of text has no feature to become. And a TEMP
  read only as a profile loses which replicated block (standard levels,
  significant levels, wind shear) each level came from.
- **Reusing `MessageListing` for BUFR messages.** It carries a grid, a
  placement and grid support for every message, and fields such as the
  level, packing and parameter that a BUFR message doesn't have. Filling them
  with nulls would make a host read every BUFR message as an unplaceable
  grid.
- **The latest tables only, with a warning** (the epic's first proposal).
  The measurement in decision 2 shows 30 entries that decode differently for
  a v2 to v12 archive and 64 for v13 to v18. A warning would tell the user
  the values may be wrong rather than reading them right.
- **Shipping every table version whole.** One copy per version, more than
  40 of them, of tables that differ in about 95 entries.
- **An existing Rust crate, or eccodes through FFI.** None of the crates is
  complete, and FFI would make a format crate link a C library, against
  ADR-0010 decision 6 and the wasm host.
- **Element by name.** Two Table B elements can share a name, and a name
  doesn't say which occurrence. The descriptor and rank do.

## Consequences

- **A fifth container reader.** `fieldglass-bufr` is a new published crate:
  `release.yml` publish order, the owner-run crates.io bootstrap on the
  release chain, `cargo deny`, codecov and the wasm bundle size (#1997).
- **API.** `SourceFormat` and `Addressing` each gain a variant. Both are
  `#[non_exhaustive]` and go through `api_type!`, so a Rust `match` keeps
  compiling, and npm allows a new enum value on a returned type (#1871). The
  new DTOs are new output types. `api.schema.json`, both generated
  declarations and the conformance suite are regenerated together, as the
  merge rule in the conventions requires. `Format::Bufr` in core is #1974's,
  and that one is breaking.
- **Conformance.** The suite gains a BUFR subject with a listing, one
  report's entries and one element's points, run in napi and wasm (#1997).
- **The umbrella holds the feature model.** It is the first model in the
  umbrella that core doesn't have. That is right while only the umbrella maps
  formats onto it; see "When to revisit".
- **No memo for values.** The report and points calls decode again each
  time, and only the offsets the reader records are kept (decision 5), as
  ADR-0011 leaves value retention to the host.
- **Code meanings may be missing in a build.** Without `code-tables`, an
  entry's meaning is `null` and the code figure is still there.

## Not settled here

These came up while writing this record, and none of the four decisions
answers them. They are left for the owner or the implementing issue:

- Whether 2 21 ("data not present") and 2 41 to 2 43 (events and
  categorical forecasts) get the same refusal as the quality-control
  operators. Decision 1's scope is a list of what is read, so decision 8
  refuses them, but the owner named only 2 04 and 2 22 to 2 37.
- What a master table version older than any the build knows (below v2)
  does: refuse, or decode with the oldest and say so. And whether master
  table number 10 (oceanography) is refused or read.
- Where a report with several positions sits on the map. A cyclone track
  carries one per forecast step. This record takes the first latitude and
  longitude in the subset until the trajectory view of #2000.
- Whether the point feature carries a time column in 0.7.0. CF's point type
  requires one, and the station map doesn't need it.
- The wire spelling of the feature types: CF's `timeSeries`, or the
  `snake_case` every Fieldglass enum value uses (`time_series`). This record
  leans `snake_case`, with the CF name in the documentation.
- Decision 3's "private fields" for the umbrella DTOs. Every DTO in
  `crates/fieldglass/src/api.rs` is built by `api_type!` with public fields
  and `#[non_exhaustive]`, which a caller can read and can't construct. This
  record reads "private fields" as the rule for `fieldglass-bufr`'s own types
  and keeps the DTO convention.
- Whether the npm package's default entry carries `code-tables` or leaves
  it to `@fieldglass/wasm/full`, beside Zarr and the fetch planner (#1158).
  #1993's measurement decides how much is at stake.
- How a code-table element colors the map: as a category, or on the numeric
  ramp. A text element can't be colored and isn't offered.
- Whether units from Table B are typeset like GRIB's (ADR-0007) or shown as
  the table spells them.
- The element key itself. Decision 7's descriptor and rank is this record's
  design for the question #1992 asked, not one of the owner's four answers,
  and so is `Session::count()` answering 0 for a BUFR session (decision 6).

## When to revisit

When a second format maps onto the features model (#2001) and a format crate
would like the model without the umbrella; then the feature types move to
core, as the array model did (ADR-0010 decision 1). When #1999 or #2000 is
scheduled, decision 1 is where the scope widens. And if a new WMO release
trips the generator's redefinition check, decision 2 says to review the
change, not to relax the check.

## References

- WMO-No. 306, Manual on Codes, Volume I.2, FM 94 BUFR. Table B, notes 5 and
  6 (local use), as published in BUFR/CREX Table B v33.0.0:
  <https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/WMO306_vI2_BUFRCREX_TableB_en_v33.0.0.pdf>
- `wmo-im/BUFR4` v47 (MIT), the CSV working copy of the tables:
  `BUFR_TableC_en.csv` and `notes/BUFR_TableC_notes.csv` (operator
  definitions, note 12), `BUFR_TableA_en.csv` (data categories):
  <https://github.com/wmo-im/BUFR4/tree/v47>
- WMO, "Guide to WMO Table Driven Code Forms", binary part 1B (missing
  values, compression):
  <https://old.wmo.int/extranet/pages/prog/www/WDM/Guides/Guide-binary-1B.html>
- eccodes 2.45.0 source tree, `definitions/bufr/` (section layouts above,
  `tables/0/wmo/2` to `44`, `tables/operators.table`).
- CF Conventions 1.7, chapter 9, Discrete Sampling Geometries:
  <https://cfconventions.org/Data/cf-conventions/cf-conventions-1.7/build/ch09.html>
- netCDF-Java, Scientific Feature Types:
  <https://docs.unidata.ucar.edu/netcdf-java/5.0/userguide/feature_types.html>
- OGC CoverageJSON, domain types: <https://docs.ogc.org/cs/21-069r2/21-069r2.html>
- #1992 (this record and decisions 1 to 4), epic #1991, #1993, #1994, #1995,
  #1996, #1997, #1998, #1999, #2000, #2001, #1974, #1871 (npm enum growth),
  #1072 (structured errors).
- ADR-0005, ADR-0006, ADR-0007, ADR-0010, ADR-0011, ADR-0016, ADR-0018,
  ADR-0019.
