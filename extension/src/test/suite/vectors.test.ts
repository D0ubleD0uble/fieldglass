// Wind arrows from a u/v pair (#241).
//
// The geometry and the rotation are proved in Rust
// (`crates/fieldglass/tests/vector_arrows.rs`, against a solid-rotation field on
// two targets). What is pinned here is the binding and the panel: that the
// addon projects arrows onto the rendered raster, that it reports which
// convention a file's components use, and that the Vectors row is built and
// wired — including the part that is easy to get wrong, passing the file's own
// `uvRelativeToGrid` rather than asking the user.

import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";
import * as vscode from "vscode";

import { loadNative } from "../../native";
import {
  composeRangeText,
  composeVectorScale,
  renderImagePanelHtml,
  typesetMinus,
  SATELLITE_NOT_YET_REASON,
  UNPLACED_REASON,
  type CompareFieldOption,
  type PanelField,
} from "../../render-panel";
import { fakeWebview, pageData, withPageScript } from "./fake-webview";

/** One arrow is one run of five vertices: tail, tip, barb, tip, barb. */
const ARROW_VERTICES = 5;

function extensionPath(): string {
  const ext = vscode.extensions.getExtension("fieldglass.fieldglass");
  assert.ok(ext, "extension is installed");
  return ext.extensionPath;
}

/** A committed GRIB1 fixture of the reader's own: CMC's 300 hPa wind, on a
 *  polar-stereographic grid that states grid-relative components. */
function cmcWind() {
  const native = loadNative();
  assert.ok(native, "native module must load");
  const p = path.join(
    extensionPath(),
    "..",
    "crates",
    "fieldglass-grib1",
    "tests",
    "fixtures",
    "cmc_wind_300_2010052400_p012.grib",
  );
  assert.ok(fs.existsSync(p), `fixture missing: ${p}`);
  return native.open(fs.readFileSync(p));
}

const SOURCE = { projection: "source" as const, resampling: "nearest" as const, orientation: "north_up" as const };

/** A window over the southern Indian Ocean, which this northern polar grid
 *  never reaches: every cell of the render is masked and every arrow clips. */
const OFF_THE_GRID = {
  projection: "equirectangular" as const,
  resampling: "nearest" as const,
  orientation: "north_up" as const,
  boundsLatMin: -50,
  boundsLatMax: -30,
  boundsLonMin: 60,
  boundsLonMax: 90,
};

suite("Vector arrows", () => {
  test("the addon reports which convention a file's components use", () => {
    const message = cmcWind().message(0);
    assert.strictEqual(
      message.uvRelativeToGrid,
      true,
      "this polar-stereographic wind file states components along the grid",
    );
    const native = loadNative();
    assert.ok(native);
    const latlon = native.open(
      fs.readFileSync(path.join(extensionPath(), "src", "test", "fixtures", "regular_latlon_surface.grib2")),
    );
    assert.strictEqual(latlon.message(0).uvRelativeToGrid, false, "a plain lat/lon grid does not");
  });

  test("arrows come back as whole runs, and spacing thins them", () => {
    const handle = cmcWind();
    // The corpus holds one message per file, so the pair is this field against
    // itself: a flow at 45° to the grid. What matters here is the plumbing.
    const dense = handle.projectVectors({ u: 0, v: 0, spacing: 4, componentFrame: "grid_relative" }, SOURCE);
    const sparse = handle.projectVectors({ u: 0, v: 0, spacing: 16, componentFrame: "grid_relative" }, SOURCE);
    for (const arrows of [dense, sparse]) {
      assert.ok(arrows.segLengths.length > 0, "some arrows");
      assert.ok(
        arrows.segLengths.every((n) => n === ARROW_VERTICES),
        "every run is one whole arrow on the source projection",
      );
      assert.strictEqual(arrows.xy.length, arrows.segLengths.length * ARROW_VERTICES * 2);
    }
    assert.ok(
      dense.segLengths.length > sparse.segLengths.length * 3,
      `${dense.segLengths.length} dense vs ${sparse.segLengths.length} sparse`,
    );
    // The scale a legend puts beside its reference arrow, in the field's units:
    // the fastest cell *drawn*, so the plot fills itself at any spacing. The
    // sparse sample is a subset of the dense one here, so it cannot be faster.
    assert.ok((sparse.referenceSpeed ?? NaN) > 0, `got ${sparse.referenceSpeed}`);
    assert.ok(
      (dense.referenceSpeed ?? NaN) >= (sparse.referenceSpeed ?? NaN),
      `${dense.referenceSpeed} dense vs ${sparse.referenceSpeed} sparse`,
    );
  });

  test("a window off the grid keeps the field's range and reports no made-up speed (#871, #1155)", () => {
    const handle = cmcWind();
    // A window off the grid is a view of the field, not a field with no
    // cells: the range is still the field's own (#1155), and nothing is
    // painted or counted as present.
    const rendered = handle.renderGrid(0, OFF_THE_GRID);
    const own = handle.renderGrid(0, SOURCE);
    assert.deepStrictEqual([rendered.usedMin, rendered.usedMax], [own.usedMin, own.usedMax]);
    assert.ok(rendered.rgba.every((b, i) => i % 4 !== 3 || b === 0), "nothing is painted");
    assert.strictEqual(rendered.range.present, 0, "no present cell in the window");
    const arrows = handle.projectVectors({ u: 0, v: 0, spacing: 8, componentFrame: "grid_relative" }, OFF_THE_GRID);
    assert.strictEqual(arrows.segLengths.length, 0, "no arrow is on the window");
    assert.strictEqual(arrows.referenceSpeed, null, "no speed when no arrow was drawn");

    // The panel's text for a field with no range at all (#871), and an empty
    // arrow key.
    assert.strictEqual(composeRangeText(null, null), "no values");
    assert.strictEqual(composeVectorScale(arrows.referenceSpeed, "m s**-1"), "");

    // Over the grid's own domain both are numbers, and the panel shows them.
    const drawn = handle.renderGrid(0, SOURCE);
    assert.ok(drawn.usedMin != null && drawn.usedMax != null);
    // Four figures, as before #1432: both ends are below 10^4.
    assert.ok(Math.abs(drawn.usedMin) < 1e4 && Math.abs(drawn.usedMax) < 1e4, `${drawn.usedMin} … ${drawn.usedMax}`);
    assert.strictEqual(
      composeRangeText(drawn.usedMin, drawn.usedMax),
      `range ${typesetMinus(drawn.usedMin.toPrecision(4))} … ${typesetMinus(drawn.usedMax.toPrecision(4))}`,
    );
    const speed = handle.projectVectors({ u: 0, v: 0, spacing: 8, componentFrame: "grid_relative" }, SOURCE).referenceSpeed;
    assert.ok(speed != null && speed > 0, `got ${speed}`);
    // The key's label: the speed and its units. The key itself is an arrow
    // drawn on the map (#1046), so no glyph stands in for one.
    assert.strictEqual(composeVectorScale(speed, "kt"), `${speed.toPrecision(3)} kt`);
  });

  test("the two conventions point differently on a projected grid", () => {
    const handle = cmcWind();
    const grid = handle.projectVectors({ u: 0, v: 0, spacing: 8, componentFrame: "grid_relative" }, SOURCE);
    const earth = handle.projectVectors({ u: 0, v: 0, spacing: 8, componentFrame: "earth_relative" }, SOURCE);
    assert.strictEqual(grid.segLengths.length, earth.segLengths.length);
    // Same tails, different tips: the rotation is the whole difference.
    let moved = 0;
    for (let a = 0; a < grid.segLengths.length; a++) {
      const at = a * ARROW_VERTICES * 2;
      assert.strictEqual(grid.xy[at], earth.xy[at], "same tail x");
      assert.strictEqual(grid.xy[at + 1], earth.xy[at + 1], "same tail y");
      if (Math.abs(grid.xy[at + 2] - earth.xy[at + 2]) > 0.01) moved += 1;
    }
    assert.ok(moved > grid.segLengths.length / 2, `${moved} of ${grid.segLengths.length} tips moved`);
  });

  test("a grid that cannot be placed is refused, not drawn", () => {
    const native = loadNative();
    assert.ok(native);
    // §3.20 declaring Dx = Dy = 0: it decodes, and has no extent to put an
    // arrow on.
    const p = path.join(
      extensionPath(),
      "..",
      "crates",
      "fieldglass-grib2",
      "tests",
      "fixtures",
      "polar_stereographic_surface.grib2",
    );
    const handle = native.open(fs.readFileSync(p));
    assert.throws(() => handle.projectVectors({ u: 0, v: 0, spacing: 8, componentFrame: "earth_relative" }, SOURCE), /grid|extent|reproject|support/i);
  });

  test("the Vectors row appears with a pair to choose from, and carries the file's convention", () => {
    const native = loadNative();
    assert.ok(native);
    const meta = (uvRelativeToGrid: boolean | null) =>
      ({
        grid: { label: "polar_stereo" },
        reprojectable: true,
        placement: "placed",
        supports: { contours: true, vectors: true, longCsv: true, zonalMean: false, bilinear: true },
        uvRelativeToGrid,
      }) as unknown as PanelField;
    const fields: CompareFieldOption[] = [
      { index: 0, label: "#0 · UGRD" },
      { index: 1, label: "#1 · VGRD" },
    ];
    const html = (m: PanelField, f: CompareFieldOption[]) =>
      renderImagePanelHtml(
        fakeWebview(),
        m,
        "summary",
        native.colormaps(),
        native.combineOps(),
        undefined,
        f,
      );

    const paired = withPageScript(html(meta(true), fields));
    for (const id of [
      "vector-fieldset",
      "overlay-vectors",
      "vector-field-u",
      "vector-field-v",
      "vector-spacing",
      "color-vectors",
      "vector-scale",
    ]) {
      assert.ok(paired.includes(`id="${id}"`), `the Vectors row has #${id}`);
    }
    assert.strictEqual(pageData(paired).uvRelativeToGrid, true, "the file's convention reaches the script");
    assert.match(paired, /rotated to true north/, "and is explained in the row");
    // Arrows start unticked, so the note is not on the page until they are (#1945).
    assert.match(paired, /class="picker-note" id="vector-note" hidden>[^<]*rotated to true north/, "but hidden");
    for (const wiring of [
      /type: 'vectorRequest'/,
      // The pair is the page's, U as well as V (#1048); the frame is the pair's own.
      /messageIndexU: u,/,
      /else if \(msg\.type === 'vectorResult'\) handleVectorResult\(msg\);/,
      /strokeRuns\(lastVectors\.xy \|\| \[\], lastVectors\.segLengths \|\| \[\]\);/,
      /lastVectors && lastVectors\.referenceSpeed/,
      /function composeVectorScale\(/,
      /function composeRangeText\(/,
      /colorbar\.hidden = !hasRange \|\| contoursOnlyOn\(\);/,
    ]) {
      assert.ok(wiring.test(paired), `the panel script wires ${wiring}`);
    }

    // Earth-relative: the row is there, the note is not.
    const plain = html(meta(false), fields);
    assert.ok(plain.includes('id="vector-fieldset"'));
    assert.strictEqual(pageData(plain).uvRelativeToGrid, false);
    assert.doesNotMatch(plain, /rotated to true north/);

    // A placed grid that takes no arrows (a space view, #945): the
    // row is written, hidden (#1036), the "Not available" line gives the
    // reason, and the frame note is not written.
    const noArrows = html(
      {
        ...meta(true),
        // The reason names the grid's own family (#1057).
        grid: { label: "space_view" },
        supports: { contours: false, vectors: false, longCsv: false, zonalMean: false, bilinear: true },
      } as PanelField,
      fields,
    );
    assert.match(noArrows, /<fieldset id="vector-fieldset" hidden>/, "the Vectors row is hidden");
    assert.match(noArrows, /<li data-kind="notYet">[^<]*\bVectors\b[^<]*: ([^<]*)<\/li>/, "with a not-yet reason");
    // The long CSV layout shares the reason: a GRIB panel has Export CSV too (#1039).
    assert.ok(
      noArrows.includes(`Vectors, Export CSV (long layout): ${SATELLITE_NOT_YET_REASON}`),
      "the satellite-view one (#979)",
    );
    assert.doesNotMatch(SATELLITE_NOT_YET_REASON, /position|none/);
    assert.ok(!noArrows.includes(UNPLACED_REASON), "not the not-placed one: this grid is placed");
    assert.doesNotMatch(noArrows, /rotated to true north/);
    // And one that takes them is shown.
    assert.match(paired, /<fieldset id="vector-fieldset">/);

    // One message is no pair, so there is nothing to offer.
    assert.ok(!html(meta(false), [fields[0]]).includes('id="vector-fieldset"'));
    // And a NetCDF slice panel has no message pair either.
    const slicePanel = renderImagePanelHtml(
      fakeWebview(),
      meta(false),
      "summary",
      native.colormaps(),
      native.combineOps(),
      { variables: [], initial: { variableIndex: 0, yDim: 0, xDim: 1, sliceIndices: [0, 0] } },
    );
    assert.ok(!slicePanel.includes('id="vector-fieldset"'), "vectors are a GRIB pair for now");
  });
});
