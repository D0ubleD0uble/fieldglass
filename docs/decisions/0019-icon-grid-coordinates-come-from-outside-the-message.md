# 0019 — An ICON grid's coordinates come from outside the message

**Status:** Accepted (2026-12-10, the owner's four decisions on #419). Written
2026-12-11. Governs the ICON epic #1984: #1985, #1986, #420, #1987 and #1988,
with #1989 and #1990 after them.

## Context

ICON is DWD's model, run on a mesh of spherical triangles. DWD publishes it
worldwide and free under CC BY 4.0, and since its 2026 open-data move
(#1942) ICON-D2 and the new ICON-EU nest are published only on that native
mesh. GDAL can't open those files, and most people remap
them with CDO before any other tool can read them. Fieldglass lists their
messages today and does nothing else with them, because `gds.rs` reads grid
template 3.101 as `GridTemplate::Unsupported(101)`.

GRIB2 grid definition template 3.101, "General unstructured grid", carries no
coordinates at all. After the common part of section 3 it holds four fields:

| Octets | Field (WMO) | eccodes key |
| --- | --- | --- |
| 15 | Shape of the Earth (Code Table 3.2) | `shapeOfTheEarth` |
| 16–18 | Number of grid used, defined by the originating center | `numberOfGridUsed` |
| 19 | Number of grid in reference, for the dependent grids of one mesh | `numberOfGridInReference` |
| 20–35 | UUID of the horizontal grid, 16 bytes | `uuidOfHGrid` |

The WMO notes (as NCEP reproduces them) explain the reference number. One
mesh has several dependent grids, the cell centers, the polygon vertices and
the edge midpoints, and each has its own coordinates. So a message names its
mesh by the UUID and the grid number, and names which of the mesh's point sets
its values sit on by the reference number. The coordinates themselves are
identical for every message on that mesh, which is why the format leaves them
out: ICON's global grid has 2,949,120 cells, and repeating their positions in
every message would be most of the file.

So the coordinates have to come from somewhere else, and choosing where is a
product decision rather than a decode one. There are two published sources:

- **DWD's CLAT and CLON messages.** Ordinary GRIB2 messages on template 3.101,
  parameters 0/191/1 (geographical latitude) and 0/191/2 (geographical
  longitude), published beside every other field under
  `https://opendata.dwd.de/weather/nwp/v1/m/<model>/p/{CLAT,CLON}/r/<run>/s/`.
  They are small: CCSDS-packed at 16 bits, which keeps positions to about
  27 m on D2 and 430 m on the global grid. D2's CLAT for the 00 UTC run of
  2026-12-11 is 585,941 bytes.
- **The ICON grid NetCDF files.** They hold `clat` and `clon` in radians, the
  vertices and the neighbor tables, and the grid's UUID and number as
  attributes. They are 342 MB to 1.86 GB each. MPI-M hosts them, and their
  licence is unverified (related MPI-M data is CC BY-NC-SA).

One D2 run, read with eccodes 2.34.1 (`grib_ls`, `grib_dump -O`) on
2026-12-11, shows what a matcher has to tell apart:

| File (D2, 2026-12-11 00 UTC, step 0) | Grid used | Grid in reference | Points | Parameter |
| --- | --- | --- | --- | --- |
| `CLAT` | 47 | 1 | 542,040 | 0/191/1 |
| `CLON` | 47 | 1 | 542,040 | 0/191/2 |
| `ELAT` | 47 | 3 | 814,128 | 0/191/1 |
| `T_2M` | 47 | 1 | 542,040 | 0/0/0 |

All four carry the same `uuidOfHGrid`
(`c6b12daa-91ad-6404-5b26-c1b6452a2a20`). `ELAT` is the latitude of the edge
midpoints: same mesh, same grid number, same parameter as `CLAT`, and a
different point set. A matcher that keyed on the UUID alone could place
`T_2M` by the edges. The scoping pass on #419 (2026-12-10) gives the other
grids as EU nest 62 with 768,608 cells and global 26 with 2,949,120.

eccodes is no help with positions. Its `template.3.101.def` (checked in the
2.45.0 source tree; 2.34.1 behaves the same) leaves the unstructured iterator
commented out, so it decodes a 3.101 message's values and reports no latitude
or longitude. CDO's `remapnn` with `setgrid` and the grid file is the raster
oracle instead.

Two pieces of the existing design shape the answer. ADR-0005 says the host
fetches and Rust is a function of the bytes it is given. ADR-0006 says a host
is a binding over `Session` and writes nothing of the engine. And the
`SpatialIndex` behind `GridGeometry::Lookup` (#437) already draws a grid that
is only a list of cell centers: probe, the long CSV, reprojection and overlays
all work through it for NetCDF swaths and tripolar meshes.

## Decision

Names below are provisional, in the sense of
[`docs/architecture/planned/README.md`](../architecture/planned/README.md):
the implementing issue may rename them, and a name the codebase already uses
wins over a new one.

### 1. Two coordinate sources, both in 0.7.0 (owner decision 1, 2026-12-10)

A grid's cell positions come from either of:

- a CLAT and CLON pair of GRIB2 messages on the same grid, or
- an ICON grid NetCDF file, of which only `clat` and `clon` are read, by
  range, never the whole file (#1988). Its vertices are read later, by the
  same rule, for the exact triangles of #1989.

Both are matched to fields the same way (decision 3). Fieldglass bundles no
coordinates for any grid.

### 2. The order coordinates are looked for in

1. CLAT and CLON messages already in the same file.
2. Coordinates already attached to the session (`Session::attach_grid`).
3. The host's remembered association from a grid's UUID to a file.
4. Sibling files in the same folder, read for their headers only. The
   extension does this; the browser host has no folder to look in.
5. A file the user picks.
6. Later, an opt-in download (#1990, deferred; decision 6).

The first two happen inside `Session`. The last four are a host's, and they
end in the host handing bytes to step 2.

A small table from grid number to model name (47 is ICON-D2, 62 the EU nest,
26 global, for center 78) may name a grid in a message. It is never used to
match coordinates to a field. DWD regridded ICON-EU in 2026, so a table can be
out of date, and content can't.

### 3. A field and its coordinates match on three things

Coordinates answer for a field when all three agree:

- the `uuidOfHGrid` (for the NetCDF, its `uuidOfHGrid` attribute),
- the number of grid in reference (CLAT and CLON carry their own; the NetCDF's
  `clat`/`clon` are the cell centers, reference 1),
- the point count.

The grid number is checked as well and reported in a mismatch, but the UUID is
what identifies the mesh. Coordinates that match on UUID and disagree on the
point count are refused with a reason, not drawn.

### 4. Where the work is done

- `fieldglass-grib2` parses 3.101 into its own template with the shape of the
  Earth, `number_of_grid_used`, `number_of_grid_in_reference`,
  `uuid_of_h_grid` and the point count, and decodes the values as N x 1
  through the existing packings (#1985). It also recognizes CLAT and CLON as
  coordinates for their grid. It links nothing new, and it holds no URL.
- `fieldglass-core` gains only a flag that a lookup grid has no rows and
  columns, so contours and vectors are refused on it (#1986). That is a defect
  today for any 1 x N lookup grid, not only ICON's. Core adds no dependency
  (conventions, "A format crate stays lightweight").
- The `fieldglass` umbrella matches coordinates to fields (decision 3), builds
  the `SpatialIndex` over the matched centers, and memoizes it per grid key in
  the session (decision 5). Drawing is by nearest cell, through the existing
  `GridGeometry::Lookup` warp (#420). Reading a grid NetCDF needs the umbrella's
  `netcdf` feature beside `grib2`; `fieldglass-grib2` never links the NetCDF
  reader.
- Hosts own discovery and policy: which files to look at, what to remember,
  what to ask the user.

Decode stays independent of rendering. A 3.101 field decodes with no
coordinates at all, and coordinates change only where its cells are drawn
(conventions, "Decode is decoupled from rendering").

### 5. What is cached, and where

The index lives in memory, memoized per grid key in `Session`, for the reasons
ADR-0011 memoizes a placement: it is a pure function of the coordinates, it is
bounded by the number of grids rather than by use (every field on D2 shares
one), and every host needs it. Nothing is written to disk by the crates.

Only the host persists anything. The extension keeps the UUID-to-file
associations in its `globalStorageUri`, with a command that clears them
(#1987). In 0.7.0 it keeps no copy of any coordinates. If #1990 lands, the
downloaded CLAT/CLON go in the same place under the same Clear command.

Offline changes nothing, because no step makes a request.

### 6. No network access in 0.7.0 (owner decision 2, 2026-12-10)

Fieldglass makes no network request for an ICON grid in 0.7.0. When a grid is
missing, the host names it (number and model) and says, as text, where DWD
publishes its CLAT and CLON (the `weather/nwp/v1/m/<model>/p/{CLAT,CLON}/`
layout), and offers to pick a file. The crates hold no URL; the host writes
that text.

The opt-in download stays deferred as #1990. When it comes it is never
silent: a setting that is off by default, then a prompt per grid naming the
URL and the size, from DWD over HTTPS only. Not from MPI-M's server, which
answers on HTTP only, unless the file's SHA-256 is pinned. The browser host
can't fetch from opendata.dwd.de directly in any case, because the server
sends no CORS headers; a browser app needs its own proxy.

### 7. A new `grid_unresolved` state (owner decision 3, 2026-12-10)

A 3.101 field whose coordinates are not available reports a new placement,
`Placement::GridUnresolved`, spelled `grid_unresolved` on the wire. It is
separate from `unsupported`. The meaning of each:

- `unsupported`: this build does not model the template. Nothing the user
  supplies will fix it; a newer build might.
- `grid_unresolved`: this build models the template and draws it, and the
  coordinates are in a file the user can supply. Attaching them fixes it.
- `predefined_unresolved` (GRIB1 only): the message names a catalog grid this
  build doesn't have. Like `unsupported`, only a build can fix it.

The state carries the grid's `uuidOfHGrid`, its grid number and reference
number, and the model name where the table of decision 2 knows it. These
travel in a field beside `placement`, not inside the enum value (decision 8),
on `MessageInfo` and `MessageListing` at least, and on `Georef` and
`ListedGrid` if the implementer finds a host that needs them there. The
field is `null` for every grid that is not 3.101. A field present for a
resolved 3.101 grid too is the natural reading, so the panel can name the
grid it drew with; #1985 decides.

What a `grid_unresolved` message does:

- It lists normally, with its metadata.
- Its values decode, so statistics and the matrix CSV work. Its
  `GridSupport` takes nothing that needs a position (no contours, vectors,
  long CSV, zonal mean or bilinear), and it is not reprojectable.
- Render, warp, probe and contours refuse it. Hosts don't reach those calls,
  because they read the placement first; a refusal that does happen names the
  grid it needed. #1072 decides the shape of structured error context, and
  this refusal follows it.
- Hosts act on the state as data. The extension's `messageIsRenderable` stays
  false for it, and `unrenderableReason` gains a case; the panel offers
  "Choose grid file..." (#1987). No host reads the refusal's wording to decide
  anything.

Once coordinates are attached for its grid key, the same message reports
`placed`, and a host lists it again to see that. Attaching only ever adds, so
nothing already drawn changes.

### 8. The identifying data sits beside the state, not inside it

`Placement` is `Copy`, a plain string on the wire, and has a published
`Placement::ALL` and `as_str`. A variant that carried the UUID and model would
make it an object on the wire and lose `Copy`, and every host would change how
it reads `placement`. #574 already settled the same question for `Georef`:
the corners stay a plain value, and `placement` beside them says which absence
a `null` is. So `grid_unresolved` is a unit variant, and the grid's identity
is its own sibling field.

### 9. The test fixture is real DWD data (owner decision 4, 2026-12-10)

The fixture is one real ICON-D2 field plus its CLAT and CLON, about 1.8 MB,
from DWD open data under CC BY 4.0 ("Source: Deutscher Wetterdienst"), with
the URL, the run time and the SHA-256 of each file in `tests/fixtures/NOTICE.md`
(#1985). The global grid, about 5 MB, stays a `tools/fetch_samples.sh` sample.
No MPI-M grid NetCDF is committed until its licence is confirmed; #1988 tests
with a small synthetic file of the same layout and checks the real D2 grid
locally, recording that in its PR.

The oracles are eccodes 2.34.1 for values (with `.eccodes.ref.json`
snapshots, as for every GRIB fixture), CDO `remapnn` with `setgrid` for the
rendered raster, and the grid file's own `clat`/`clon` for positions, which
must agree with CLAT/CLON within their 16-bit packing.

## What was rejected

- **Bundling coordinates for known grids.** About 1 MB for D2 and 5 MB for
  global, in every build, and it goes stale the day DWD regrids, as it did for
  ICON-EU in 2026.
- **Downloading by default.** A viewer that makes network requests because a
  file was opened is something a user can reasonably refuse, and the first
  release can teach the user where the file is instead.
- **The grid NetCDF only, or CLAT/CLON only.** CLAT/CLON are small and sit
  beside the data, so they suit most users; the grid file is exact and carries
  the vertices the triangle drawing needs. The owner took both (decision 1).
- **Reusing `unsupported`.** It would tell the user the build can't read the
  file when one more file would draw it, and a host could only tell the two
  apart by reading the template label.
- **Reusing `predefined_unresolved`.** Its documentation promises that only
  `MessageInfo::placement` reports it and that a `Georef` never does, and its
  fix is a catalog in the build, not a file from the user.
- **A variant carrying data.** Decision 8.
- **Matching on the UUID alone, or on a table.** The D2 `ELAT` file shows
  why the reference number and the point count are part of the key; DWD's
  2026 regrid shows why a table can't be.
- **Matching in each host.** It would be written twice and drift, which is
  what ADR-0006 exists to stop. The host finds files; the session decides
  whether they fit.
- **A separate mesh renderer.** It would split probe, overlays and export
  away from the raster pipeline, which already draws a list of cell centers.
- **Resolution in `core` or in `fieldglass-grib2`.** Reading a grid NetCDF
  would make the GRIB2 crate link the NetCDF reader, and a policy about which
  files to look at belongs to a host.

## Consequences

- **API.** `Placement` gains `GridUnresolved`. The enum is
  `#[non_exhaustive]`, so a downstream `match` already has a wildcard and
  keeps compiling. Two items do change, though: `Placement::ALL` is typed
  `[Placement; 5]` and becomes `[Placement; 6]`, and the `as_str` doc lists
  the five spellings. Changing a public constant's type is a break under
  ADR-0018, so this lands in 0.7.0, which is a minor, and the PR says so.
- **npm.** A new enum value on a returned type is allowed (#1871). Callers
  already have to handle a value they don't know, and the extension's
  `unrenderableReason` has a default case. The sibling field is a new output
  field, which is also allowed. `api.schema.json`, both generated
  declarations and the conformance suite are regenerated together, as the
  merge rule in the conventions requires.
- **Conformance.** The key set grows by the sibling field, and the suite gains
  a subject in each state: a D2 field alone (`grid_unresolved`) and one with
  CLAT/CLON attached (`placed`). A host must forward the new field.
- **A session is no longer only a function of one file.** After
  `attach_grid`, a message's placement depends on what was attached. ADR-0011's
  purity argument still holds per grid key, because attaching adds entries and
  never changes one. A host lists again after it attaches.
- **Range reading of a grid NetCDF needs a host source.** `attach_grid(bytes)`
  suits CLAT/CLON. A 1.86 GB grid file needs the `ByteSource` form, mirroring
  `Session::open_source`, and the extension has no file-backed `ByteSource`
  today. #1988 adds it, following ADR-0005.
- **Contours and vectors are refused on any lookup grid with no rows and
  columns** (#1986), which fixes a defect for unstructured NetCDF as well.
- **ICON is drawn by nearest cell first.** A cell shows as the area nearest
  its center, not as its triangle, until #1989.
- **The extension gains a stored association and a Clear command**, its first
  persistent state about a user's files outside settings.

## Not settled here

These came up while writing this record and none of the four decisions
answers them. They are left for the owner or the implementing issue:

- Which source wins when two match the same grid key, for example CLAT/CLON
  in the file (16-bit) and an attached grid NetCDF (exact). The order in
  decision 2 says the in-file pair; precision would say the NetCDF.
- Whether a session can drop attached coordinates, or only gain them. This
  record assumes only gain, and a host reopens to forget.
- Whether the model-name table is keyed on the grid number (coarse, and a
  number could be reused) or on the UUID (exact, and needs every UUID).
- Whether the sibling field also sits on `Georef` and `ListedGrid`, and
  whether it is present for a resolved 3.101 grid (decision 7 leans yes).

## When to revisit

If a second center publishes 3.101 data with a different way of naming its
coordinates. If DWD starts putting coordinates in the data files, step 1 of
decision 2 already covers it. And when #1990 is taken up, decision 6 is the
starting point, not a constraint to work around.

## References

- WMO GRIB2 grid definition template 3.101, as reproduced by NCEP:
  <https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp3-101.shtml>
- eccodes `definitions/grib2/templates/template.3.101.def` (2.45.0 source tree)
  and eccodes 2.34.1 `grib_ls` / `grib_dump -O` on the D2 files above.
- DWD open data, ICON-D2 parameters:
  <https://opendata.dwd.de/weather/nwp/v1/m/icon-d2/p/>, read 2026-12-11.
- DWD terms of use, "Re-use is permitted solely under the terms of the
  Creative Commons license BY 4.0":
  <https://www.dwd.de/EN/service/legal_notice/legal_notice_node.html>, linked
  from <https://opendata.dwd.de/README.txt>.
- #419 (this record, its scoping comment and decisions 1 to 4), epic #1984,
  #1985, #1986, #420, #1987, #1988, #1989, #1990, #1871 (npm enum growth),
  #574 (sibling rather than wrapper), #1072 (structured errors).
- ADR-0005, ADR-0006, ADR-0011, ADR-0018.
