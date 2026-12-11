# 0.6.2 manual pass: outcome

**Version: 0.6.2. Pass run 2026-12-09/10 on master `3f7328ba` (the re-prep
merge, PR #1948); released from `aa82889a` (PR #1951), which only dates the
CHANGELOG section and adds two RELEASING / plan wording fixes (#1949).** If the
version above is not the one you are cutting, this file is history, not
status. The 0.6.1 and 0.6.0 records follow below as history.

## Result: PASS, no product defects

- RELEASE-TEST-PLAN.md, run headless by four testers on hidden Xvfb displays,
  each value checked against eccodes, netCDF4, zarr or h5py.
  - §1 regression floor: 30/30 PASS.
  - §2–§7: PASS. The #1945 fix holds: the rotation note shows only while
    Arrows is ticked, and nothing below it moves.
  - §8–§13, §15–§17: PASS. The #1944 fix holds: a small grid exports at 12×
    with the field under the arrows; a large grid exports at its usual size.
  - §14 license notices on the dry-run tarball and `.vsix`: PASS.
- Probe parity: 229 items against eccodes and xarray, 0 failures.
- RELEASING.md §2 smoke test on the dry run's linux-x64 `.vsix` in a clean
  profile: PASS, including `icon.grib2` listed but not placed, and Reload
  Window.
- Issues: #1740 (pre-deploy checks) and #1741 (this pass) carry the summary.

## Observations (not filed unless noted)

- An integer HDF5 variable reads with decimals (`799.00`). 0.6.1 does the
  same. Filed as #1950 (0.7.0).
- A render tab comes back empty after Reload Window: #1065.
- A cross-section in a ~220 px panel draws small with one color-bar label; a
  transient status line moves the map down once (#1255, by design).

## Plan wording fixed (#1949)

- RELEASING §2 named a constant-value GRIB1 file for the resampling check;
  it now names `reduced_gg_n32_smooth.grib1`.
- Plan §16 said "Tick Compare"; the control is the Operation select.

## 2026-12-10: v0.6.2 released (tag on aa82889a)

- The CHANGELOG still dated 0.6.2 2026-11-28, so #1951 set the tag date and
  its merge became the release commit. CI and the release dry run
  (48635475126) passed on it. Two dry-run jobs for macOS arm64 were
  cancelled after 15 minutes in GitHub's queue (runner capacity, not a
  failure) and passed on re-run.
- Release run 48643528341: every job green. Marketplace (six platforms),
  crates.io (all eight crates at 0.6.2, docs.rs built all eight) and npm
  `@fieldglass/wasm@0.6.2` with provenance. npm served it as `latest` about
  two minutes after the publish.
- §4: the GitHub Release has six .vsix files, and its body matches the
  CHANGELOG section. The compare link resolves. Every crate carries
  LICENSE-MIT and LICENSE-APACHE, plus NOTICE where the crate has one; the
  npm tarball carries all three. Every `#N` in the 0.6.2 section is closed.
  `dry-run/v0.6.2` is deleted. fieldglass-app was told on its #1246.
  `tools/semver-release-type` reads `patch`, with no `tools/semver-baseline`.
- Clean install from the Marketplace (linux-x64, gallery, VS Code 1.115.0)
  round-trip on a hidden display: PASS. The CLI kept installing 0.6.1 for
  about 11 minutes after the publish, then gave 0.6.2.
  - cmc_pair.grib (GRIB1, CMC 300 hPa wind, 0.2096..75.21).
  - gfs.grib2 (2 m T, 1440×721, 225.3..312.1, eccodes agrees).
  - oisst.nc (sst, -1.8..32.72, land masked).
  - air_v3.zarr (NCEP air, 144×73, 231.8..310.3; time reads 2024-01-01).
  - szip2_h5repack.h5 (dset_szip 0..799, shown as 799.00, #1950).
  - Export PNG from the Zarr render matches the screen.

---

# 0.6.1 manual pass: outcome

**Version: 0.6.1. Pass run 2026-11-05 on master `00045c99` (the prep merge,
PR #1732).** If the version above is not the one you are cutting, this file is
history, not status. The 0.6.0 record follows below as history.

## Result: PASS, no product defects

- RELEASE-TEST-PLAN.md, run live in Xephyr with the owner watching. Every
  section run passed. The one visual judgement, whether the message-row focus
  ring is easy to find, was the owner's: yes.
- §8 `verifyMessage` on the release.yml dry-run tarball: PASS.
- §9 npm, .vsix and crate packaging checks: PASS.
- RELEASING.md §2 smoke test using the dry run's linux-x64 .vsix in a clean
  profile (own user-data and extensions dir): PASS.
  - GRIB1 reduced_gg_n32: 285.5 K constant. The caption follows Source →
    Equirectangular and nearest → bilinear, and goes back to "no reprojection"
    on Source.
  - GRIB2 regular_latlon_surface: 16×31, 270.5..311.1.
  - NetCDF classic dummy: the metadata view matches netCDF4.
  - Zarr cf_v2: `a` 4×3, 1..12, both fill cells masked where zarr has them.
- The message-row CSV exports (long and matrix) are byte-identical to 0.6.0's.
- Marketplace screenshot not refreshed. The render UI did not change
  materially.
- Issues: #1584 (pre-deploy checks) and #1585 (this pass) are closed. The
  summary is on #1585.

## Observations

- O-5: `cf_ro` and `constituent` rows show "Ground or water surface" in both
  the Level and the Level Type columns. 0.6.0 does the same, so it is not a
  0.6.1 regression.

## Plan wording to fix (#1734)

- P-1: the theme names. VS Code now ships "Light 2026" and "Dark 2026", and
  lists HC as "Dark High Contrast". Ctrl+K Ctrl+T opens the built-in list.
- P-2: `unread_axes` has no Projection or Overlay row. The "Not available for
  this grid" line lists them instead.

Not used: a screen reader. The row's accessible name ("Render message N") was
read from the webview DevTools instead.

## 2026-11-06: v0.6.1 released (tag on 00045c99)

- Release run 42165585091: every job green. Marketplace (six platforms),
  crates.io (all eight crates at 0.6.1) and npm `@fieldglass/wasm@0.6.1`, the
  first npm publish through the trusted publisher (#1586), with signed
  provenance. `npm view` lagged the publish by about a minute.
- §4: the GitHub Release has six .vsix files, and its body matches the
  CHANGELOG section. The compare link resolves. Every crate and the npm
  tarball carry the license files, and npm's NOTICE has the colormap credits.
  The open CHANGELOG refs are only #1033 (Part of) and #1683 (the breaking
  follow-up). `dry-run/v0.6.1` is deleted. fieldglass-app was told on its #236.
- Clean install from the Marketplace (linux-x64, gallery) round-trip in
  Xephyr: PASS.
  - cmc_pair.grib (GRIB1, CMC 300 hPa wind, 0.2096..75.21).
  - gfs.grib2 (2 m T, 1440×721, 213.9..312.5).
  - oisst.nc (sst, -1.8..32.72, land masked).
  - air_v3.zarr (NCEP air, 144×73, 231.8..310.3).

---

# 0.6.0 manual pass — outcome

**Version: 0.6.0. Pass 1 of 2: stopped 2026-10-16, on master `41b8ed39`,
before prep.** If the version above is not the one you are cutting, this file is
history, not status.

Pass 1 was an early run, so its findings could be fixed in this cycle. It ended
after §7 check 6 so the 0.6.0 issues it filed could be fixed. **Pass 2** is the
release pass that #855 requires. It runs the whole plan from §0 after those
fixes merge, and its result table goes above Pass 1's. Pass 1's findings and the
"Retest after fixes" table stay below as its input.

Env (pass 1): native module (release, x86_64-unknown-linux-gnu) and TypeScript
built from `41b8ed39`; `samples/0.6.0/` built per §0 on 2026-10-12, plus
`tiny_earth_pair.grib2`. Headless preflight: every `samples/` file decodes and
renders. In `samples/0.6.0/`, only `tiny_earth_pair.grib2` fails to render,
which is the refusal §39 expects.

## Between the passes

- **Each fix PR updates `RELEASE-TEST-PLAN.md`** so the section it touches
  expects the fixed behaviour (as #1034 did for #1027/#1028), and ticks nothing
  here. Pass 2 then tests the fix in its normal section. The retest table below
  lists what pass 2 must see. A row whose fix changed the plan is marked "in
  plan".
- **New 0.6.0 work** (issues pulled in or drafted from the gap review) adds or
  extends a plan section in the same PR, per the plan's "How to add" rules.
- **Pass 1 stopped at:** §7 check 7 (`gfs_wind.grib2` overlays after zoom,
  priority). §7.7 to §44 have not been run yet. Their first run is pass 2.
- **Issues from pass 1.** 0.6.0: #1035–#1043, #1045, #1046, #1049, #1051.
  0.7.0: #1044, #1047, #1048 (needs-decision), #1050, #1079, #1080, and #249
  moved there.
- **Elsewhere:** #994 was being fixed by a separate /next-issue worker. The
  ux-agent's #1036 comment waits for the owner's approval.
- **Pass 2 setup:** run §0 again at the SHA under test: rebuild the addon,
  copy it and `index.d.ts` to `extension/bin/`, compile the TypeScript and
  re-run the headless preflight. `samples/0.6.0/` can be reused unless a fix
  changes a file it is built from. `samples/0.6.0/air_copy` (for §2.4) is
  git-ignored. Launch with
  `code --new-window --extensionDevelopmentPath=$PWD/extension $PWD <files>`.
  Opening a file from the CLI into a running dev host reloads it, so close the
  window first.

## Claude pass (automated, before pass 2)

Run 2026-10-19 on master `957ef367` by Claude, driving the dev host on a
private X display (xdotool + screenshots), with numbers checked against the
files (netCDF4, eccodes, the T383 oracle). It does not replace pass 2: the
owner runs that by hand. Full per-check notes: `claude-pass-2026-10-19.md`.

| Sections | Result |
|---|---|
| §0–§6, §8–§31, §33–§40, §42, §43, §45, §46 | pass, with findings below |
| §7 | pass except §7.8 (C4: cannot be met by hand) |
| §32 | pass; "60,000,000 records" not shown (P3) |
| §41 | FAIL on a map projection (C12) |
| §44 | pass on a local `pack.sh` build (no dry run since 31bbe97e) and SwiftShader, not a real GPU |

Findings, all filed in 0.6.0 on 2026-10-19: C1 Resampling on cell-centre
grids (#1225); C2 very thin slice draws a broken tall box (#1226); C3 held
playback range vs tab switch (#1227); C5 first wheel tick shifts the map
(#1228); C6 unrounded coordinate ticks (#1229); C7/C9 panel labels after a
file change (#1230); C8 leading "/" on the grouped file page (#1231); C10
doubled "Error:", empty colour bar, unrounded bound (#1053, pulled in); C11
long attribute tooltip cut (#1232); C12 palette repaint re-warps (#1233); C13
Zonal does not untick Line plot (#1234); C4 and P1–P4 plan wording (#1235).

All of them were fixed and merged on master by 2026-10-20, along with the 0.6.0
follow-ups their reviews found. Pass 2 runs on that master.

## Pass 1 result

| Section | Result | Notes / issues |
|---|---|---|
| §0 Setup (once) | done | |
| §1 Regression floor | pass (10/10) | F1 (#1035), F2 (#1036), F3 (#1037), F4 |
| §2 Open a Zarr store (#246, #657, #658, #659, #704) | pass (2.1–2.5f) | F5 (#1039), F6 (#1038), F7 (#1040) |
| §3 Animate through a dimension (#170) | pass | F8 (#1041), F9 (#1042) |
| §4 Click a cell for a line plot (#172) | pass | F10 (#1043; parts added to #1037, #1041) |
| §5 Any two dimensions as axes (#171) | pass with findings (5.1 labels, 5.5 orientation) | F11 (#1043 widened), F12 (#1044, 0.7.0) |
| §6 Wind and current arrows (#241, #793, #805) | pass with findings | F13 (#1045), F14 (#1046), F15 (#1049; #1047 and #1048 are 0.7.0), F16 (#1050, 0.7.0), F17 (#1051) |
| §7 Zoom and pan (#245) | 1–6 pass (1–3 on both projections); 7–8 not run | Bounds question answered (see Note §7), F18 (#1079, 0.7.0), F19 (#1080, 0.7.0) |
| §8 A zonal average (#240) | | |
| §9 Import a GMT color table (#236) | | |
| §10 NetCDF-4 and HDF5 files compressed with szip (#421, #816) | | |
| §11 Every ECMWF GRIB1 parameter has a name (#547, #601, #633) | | |
| §12 GRIB1 surface fields are labelled as the surface (#869) | | |
| §13 A code a table does not name shows as its number (#774) | | |
| §14 Code-table labels and dimensionless units (#653, #654, #873) | | |
| §15 The metadata table (#773, #775) | | |
| §16 Spectral fields drawn at map resolution (#637, #814) | | |
| §17 GRIB2 CCSDS with Fieldglass's own decoder (#762) | | |
| §18 A NetCDF or Zarr panel offers only what the slice can do (#574, #822, #831) | | |
| §19 The projection note says "not placed", not "not supported" (#960) | | |
| §20 Overlays offered only where they can be drawn (#840) | | |
| §21 Contours, the long CSV and the zonal average gated by grid (#945, #979) | | |
| §22 A NetCDF or Zarr panel copes with its file changing or closing (#839) | | |
| §23 A GRIB panel finds its message after its file changes (#959) | | |
| §24 A render with no values says "no values" (#871) | | |
| §25 A variable in a nested NetCDF-4 group (#704) | | |
| §26 Unnamed axes are named as NetCDF names them (#704) | | |
| §27 A NetCDF slice reads only that slice (#939, #950, #942) | | |
| §28 Very large grids drawn at up to about 67 million pixels (#918) | | |
| §29 HDF5 files that begin with a userblock (#936) | | |
| §30 One unreadable variable no longer hides a NetCDF-4 file (#550) | | |
| §31 More HDF5 and NetCDF-4 files open (#899, #900, #907, #914, #920, #922) | | |
| §32 Damaged or hostile files fail fast (#837, #847, #888, #895, #901, #908, #920, #921, #970, #975, #981, #986, #987, #989, #1000) | | |
| §33 HDF5 integers narrower than their storage (#795) | | |
| §34 A classic file whose only record variable is bytes or shorts (#204) | | |
| §34a A streaming classic file shows its records (#1008) | | |
| §35 A field stored column by column is the right way round (#542, #602, #792) | | |
| §36 Reduced grids in second-order packing (#605, #611) | | |
| §37 CSV on reduced grids (#244) | | |
| §38 A global grid's default window covers the seam | | |
| §39 Grids that cannot be placed (#576, #603, #610, #843, #844, #1002, #1011) | | |
| §40 A geostationary grid in metres is placed (#966) | | |
| §41 Repainting a slice reuses its placement (#662) | | |
| §42 Error messages read the same in both hosts (#574) | | |
| §43 GRIB1 P1 re-save that changes nothing | | |
| §44 The browser package (#460, #466, #808, #939, #950) | | |

## Findings

- **F1** (§1, GRIB render panel): an empty "Message" dropdown shows on every GRIB render panel.
  `.toolbar-row { display: flex }` beats the `hidden` attribute, so `#message-pick-row` (#959) is
  never hidden. `#animate-row` has the same shape. Filed as #1035 (0.6.0).

- **F2** (§1, critique): features a grid can't support (zonal average, contours, arrows, overlays, long CSV, reprojection) are greyed out with a note. The owner prefers hiding them. Filed as #1036; ux-agent asked to research where the explanation goes.
- **F3** (§1, critique): clicking a NetCDF map always opens the line plot ("Plot along Channel"). It's unclear what it plots, and it can't be turned off. Filed as #1037: a toggle, off by default, and a clearer label.
- **F4** (§1, observation): the Reopen With picker lists "Fieldglass Viewer" twice (`fieldglass.viewer` and `fieldglass.viewer.any`). Not filed.
- **F5** (§2, critique + defect): Export CSV sits in a different row from Export PNG. Its save dialog also suggests no name or folder (PNG suggests both), and doesn't add `.csv`, so the owner's export was saved as `~/Downloads/test-fieldglass` with no extension. The content was right: 10,512 rows, and 40°N 260°E read 246.6. Filed as #1039.
- **Note** (§1): the 141.4 to 501.4 longitude bounds on mirs_swath came from the owner panning. Whether a value over 360 should show in the Bounds fields is checked in §7.
- **F6** (§2): no panel names its file or store. NetCDF/Zarr headings say "Message 0 — s", and the slice tab title keeps the first variable's name. Filed as #1038.
- **F7** (§2.5e/f, wording, filed as #1040): selecting `fixtures/stores` (a folder of stores) says "is not a Zarr store — it holds no zarr.json, .zmetadata, .zgroup or .zarray. A store is a directory of metadata documents and chunks…". That is accurate but technical, and it doesn't say the folder *contains* stores. The v2_problems "Left out" reasons are raw codec and dtype tokens.
- **F8** (§3): steppers and the Animate label show only indexes (`level 5`, `step 5 of 0–16`), not 500 hPa or the date. Filed as #1041.
- **F9** (§3): the transport buttons are mismatched glyphs. Back has no bar while forward does, and ⏮/⏭ are small and above centre. Filed as #1042.
- **F10** (§4.3): the line plot has no ticks, the `1000 … 10` label reads backwards, a pressure profile is drawn sideways, the range caption `-72.769–31.484` hides the plus sign, and Field B's steppers are mistaken for the main ones. Axes filed as #1043. The caption went to #1037 and the stepper labels to #1041, as comments.
- **F11** (§5): cross-section end labels collide (`-90` over `2024-01-01`, `2024-12-31` under the colour bar, `90` under the note), and level × lat draws 1000 mb at the top. Added to #1043, which now covers line-plot and cross-section axes.
- **F12** (§5, feature): size a cross-section or source view independently of the panel. #1044, 0.7.0.
- **F13** (§6): GFS arrows smear along the top and bottom edges. Pole-row cells (one point, u/v in rotating meridian frames) each start an arrow. Filed as #1045.
- **F14** (§6): the speed key `⟶ 18.1 m s⁻¹` is a fixed glyph, so a reader can't see what a full-length arrow looks like. Filed as #1046 (draw a real reference arrow). #1045 is also confirmed as a half-fan at the South Pole in Orthographic −90.
- **F15** (§6, discussion): arrows over u-only colours, the from/to wind-direction conventions, derived fields and layering. Filed #1049 (0.6.0: warn on a non-u/v pair), #1047 (0.7.0: derived speed and direction with from/to), #1048 (0.7.0, needs-decision: arrows over any coloured field, plus the ROADMAP "manage layers" wording).
- **F16** (§6.7): Borders draws country lines only (NE 1:110m admin-0), with no state lines, and is coarse when zoomed in. Filed as 0.7.0 feature #1050.
- **F17** (§6, `hrrr_frames.grib2`): the arrow refusal ("component frame differs") stays on screen after a valid pair draws, because it shares the contour status line and is never cleared. Filed as #1051.

- **Note** (§7): after panning, lon reached 171 to 394 on `gfs.grib2`. The window runs past 360 and folds back once it is fully past. The owner finds this reasonable. Not filed; the §1 open question is closed.
- **F18** (§7, feature): with the colour scale on auto, zooming or panning rescales it to the values in the window. So the colours change even though the data didn't. Filed as #1079 (0.7.0): lock the auto range by default from the full view, with a Lock toggle.
- **F19** (§7.6, feature): Mollweide, Orthographic and polar stereographic ignore scroll and drag (out of scope in #245). Owner wants them, for 0.7.0. Drag spins the globe or shifts the central meridian, scroll zooms. Filed as #1080.

## Retest after fixes

Checks to run again once the issue's fix has merged and the addon and extension are rebuilt.

| Issue | Retest | In plan / done |
|---|---|---|
| #1035 | Fresh GRIB render panel (any, e.g. `samples/gfs.grib2`): no Message row under Export PNG. 2-D-only NetCDF variable: no Animate row. §23: the Message row appears, with options, after an ambiguous file change. | done (PR #1088) |
| #1036 | `samples/mirs_swath.nc` and `tiny_earth_pair.grib2`: unavailable controls are hidden, not greyed out; the agreed explanation shows. `gfs.grib2`: every control still shown. | in plan; look judged PASS by owner (PR #1094) |
| #1037 | NetCDF panel (`mirs_swath.nc` BT): Line plot box unticked by default, a click draws no plot; ticked, the plot appears with a label naming the variable and the axis. | |
| #1038 | Open `air_v2.zarr`, `air_v3.zarr` and `ncep_air_daily_2024.nc` on `air`: each tab and heading names its source. Switch the variable: the tab follows. No NetCDF/Zarr panel says "Message". | in plan (PR #1101) |
| #1039 | Both export buttons in one row (GRIB and slice panels). The CSV dialog opens in the file's folder with a suggested `.csv` name. Typing `out` saves `out.csv`. With #1112: `air_v2.zarr` at time 14 offers `air_v2_air_time-2024-01-15.png` and `.csv`; time 15 offers `…_time-2024-01-16`. | in plan §1, §2 |
| #1040 | Open Zarr Store on `fixtures/stores`: plain message listing the stores inside. On `v2_problems`: a plain lead sentence, no raw codec or dtype tokens; Details shows the reasons. | in plan §2 |
| #1041 | `ncep_air_levels_ltm.nc` level 5: 500 millibar beside the stepper, in the Animate label and in the subtitle. `ncep_air_daily_2024.nc` time 14: 2024-01-15. Compare: Field B's steppers labelled and set apart, `0–11 · level` spaced. | in plan §2, §3 |
| #1042 | Animate buttons: matching SVG icons, equal size, centred; back and forward mirror. Play becomes pause without the button changing size; the buttons and icons follow a light and a dark theme (#1118). | in plan §3 |
| #1118 | Render panel buttons (Export PNG, Export CSV, Animate row, zoom) take the theme's colours in a light, a dark and a high-contrast theme; no light-grey buttons in dark; a focus ring on Tab; Play dims when disabled (seen only while a variable is waiting to be picked; test only). File page (GRIB) buttons likewise. | in plan §3 (render panel and file page); NetCDF page by `panel-button-theme.test.ts` only |
| #1115 | A sigma level (units `1`) shows no stray `1` in the stepper, Animate label or subtitle. No sample has one. | No manual check (`slice-coordinates.test.ts`), in plan's list |
| #1043 | `ncep_air_levels_ltm.nc` 30°S 25°E along `level`: an upright profile with the surface at the bottom and millibar ticks. Level × lat section: ground at the bottom by default. Time × lat on the daily file: no colliding end labels. The Siberia time plot keeps date ticks. The sparse plot still shows two unjoined points. |  |
| #1045 | `gfs_wind.grib2` arrows: no band along the top or bottom edge in Equirectangular, and no starburst at either pole in Orthographic ±90. | in plan §6, plus arrowheads square on their shafts (PR #1089) |
| #1046, #1159 | `gfs_wind.grib2` arrows: the key is an arrow as long as an arrow at its speed is drawn, and as long as the longest arrow on the map on Equirectangular and Orthographic (arrows are one on-screen length per speed, #1159). It follows spacing, zoom and projection changes, and is in an exported PNG with a readable label. | in plan §6 |
| #1049 | `gfs_wind.grib2` UGRD+VGRD: no note. `cmc_pair.grib`: the not-a-u/v-pair note, and arrows still draw. VGRD as u: the swapped-order note. With #1142: `gfs_unnamed_pair.grib2` (two parameters no table names): arrows, and no pair note. | in plan §6 |
| #1051 | `hrrr_frames.grib2`: V #1 refused, then V #2 draws and the refusal is gone. Unticking Arrows clears the message. | in plan §6 (refusal line, export line; PR #1143) |
| #1091 | `gfs.grib2` on Source projection: no Resampling picker. Equirectangular: it shows. Bilinear, then Source and back: still Bilinear and the map is unchanged. | in plan §1 (PR #1097) |
| #1099 | `ncep_air_daily_2024.nc` `air`: Mollweide with Bilinear, then a time × lat cross-section, then back to lon × lat: Mollweide and Bilinear come back. The same through `netcdf4_dimscale.nc` temperature → lat_bnds → temperature. | in plan §5, §18 (PR #1107) |
| #1149 | `gfs_wind.grib2` message 0, Range Manual -30 to 30, Contours on, Compare A − B against VGRD: the isolines redraw to follow the difference, and again for another Field B. | in plan §45 |
| #1146 | Stale probe, line and zonal replies dropped. | No manual check (`probe-seq.test.ts`), in plan's list |
| #1114 | `mrms.grib2`: pick Mollweide and click at once; the readout matches the image still up. The Flip Y cross-section case is covered by tests only. | in plan §7, No manual check |

## 2026-10-31: §2 checks on RELEASE_SHA 1163ff26
- `cargo +1.88.0 check --locked --workspace --lib`: PASS.
- `cargo publish --workspace --dry-run --locked`: PASS (8 crates packaged and verified).
- §44 with the dry-run tarball (run 41222559472, sha256 647d558d…): PASS. The page lines match the plan, and the console shows no errors. The GPU smoke reports PASS with 151987 pixels compared, 0 off by one and 0 mismatched.
- Smoke test using the dry run's linux-x64 .vsix in a clean profile (Xephyr): PASS.
  - GRIB1 reduced_gg_n32: 285.5 K constant, Source → Equirectangular, nearest → bilinear, coastlines.
  - GRIB2 regular_latlon_surface: 16×31, 270.5..311.1.
  - NetCDF classic dummy: metadata view.
  - Zarr cf_v2: `a` 4×3, 1..12, fill masked.

## 2026-10-31: v0.6.0 released (tag on 5a6fc444, the date PR #1543 on top of 1163ff26)
- npm @fieldglass/wasm 0.6.0 published by hand, with the integrity matching dry run 41240012301. fieldglass-aec, -zarr, -fetchplan and fieldglass were first-published by hand, and each got a Trusted Publishing entry. The release run 41248394514 is green after the crates job re-ran, skipping all eight. The token is revoked.
- §4: GitHub Release with 6 .vsix; the compare link resolves; all 8 crates at 0.6.0; Marketplace 0.6.0; the open CHANGELOG refs are only #246 (Part of) and #248 (mentioned as unsupported).
- Clean install from the Marketplace (linux-x64, gallery) round-trip in Xephyr: PASS.
  - cmc_pair.grib (GRIB1, CMC 300 hPa wind, 0.21..75.21).
  - gfs.grib2 (2 m T, 1440×721, 210.4..309.7).
  - oisst.nc (sst, -1.8..32.72, land masked).
  - air_v3.zarr (NCEP air, 231.8..310.3).
