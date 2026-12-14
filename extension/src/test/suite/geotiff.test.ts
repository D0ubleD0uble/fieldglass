// The editor opens a GeoTIFF (#1980).
//
// A GeoTIFF's image is a variable on band, y and x, so the editor shows it as
// it shows a NetCDF variable: its list beside the map, a band stepper, the
// probe, and PNG and CSV export. `.tif` and `.tiff` are offered under Open
// With and never claimed by default (owner decision 2 on #1975), so each test
// opens the file through that view type, as a user does.
//
// The oracle is GDAL 3.12.2's `gdallocationinfo`, run in the pinned Docker
// image the fixtures' NOTICE.md names, on the committed CHIRPS crop:
//
//   gdallocationinfo strips_le_f32.tif 10 5          -> 576.933349609375
//   gdallocationinfo -wgs84 strips_le_f32.tif 49.123 -17.777
//                                                    -> (30P,35L) 253.450622558594
//   gdallocationinfo strips_le_f32.tif 63 47         -> -9999 (the no-data value)
//   gdallocationinfo scaled_i16_3band.tif 10 5       -> 5769, 627, 1054
//                                    descaled 576.9, 577, 577
//
// The same values are in `strips_le_f32.locations.ref.json` and
// `scaled_i16_3band.locations.ref.json`, which the Rust tests read. Fixtures
// are read from the crate's directory, not copied in, so there is one copy.
//
// Before this, a TIFF opened with Open With showed its format badge and the
// line "this editor can't show them yet", and nothing else.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import * as vscode from "vscode";

import { FieldglassEditorProvider } from "../../provider";
import { extensionPath, isType, type Msg, openEditor, openReal, provider, type RealPanel, waitUntil } from "./real-panel";

const FIXTURES = () => path.join(extensionPath(), "..", "crates", "fieldglass-geotiff", "tests", "fixtures");

/** CHIRPS v2.0, January 2020, a 64 x 48 crop off Madagascar at 0.05 degrees,
 *  Float32, no-data -9999 (see the fixtures' NOTICE.md). Its geotransform, as
 *  `gdalinfo -json` reports it. */
const CHIRPS = { file: "strips_le_f32.tif", ni: 64, nj: 48, lon0: 47.60000339150429, lat0: -16.00000098347664, step: 0.0500000007450581 };

/** The center of pixel `i`, line `j` of the CHIRPS crop. */
function center(i: number, j: number): { lat: number; lon: number } {
  return { lon: CHIRPS.lon0 + (i + 0.5) * CHIRPS.step, lat: CHIRPS.lat0 - (j + 0.5) * CHIRPS.step };
}

interface Opened {
  panel: RealPanel;
  dir: string;
  close: () => Promise<void>;
}

/** Copy the fixture `name` (from the crate's fixtures, under `sub` when given)
 *  into a fresh folder as `as`, and open it as VS Code opens a TIFF the user
 *  picked Fieldglass for: through the TIFF view type. */
async function openTiff(name: string, as: string): Promise<Opened> {
  const source = path.join(FIXTURES(), name);
  assert.ok(fs.existsSync(source), `fixture missing: ${source}`);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1980-"));
  const file = path.join(dir, as);
  fs.copyFileSync(source, file);
  const p = await provider();
  const panel = await openReal(
    p,
    () => vscode.commands.executeCommand("vscode.openWith", vscode.Uri.file(file), FieldglassEditorProvider.viewTypeTiff),
    "editor",
  );
  return {
    panel,
    dir,
    close: async () => {
      await vscode.commands.executeCommand("workbench.action.closeAllEditors");
      fs.rmSync(dir, { recursive: true, force: true });
    },
  };
}

/** The file page the editor writes for the fixture `name`, a file with
 *  nothing to draw. It is no render panel, so it is read as the provider
 *  wrote it, without the page's script. */
async function filePage(name: string, as: string): Promise<string> {
  const source = path.join(FIXTURES(), name);
  assert.ok(fs.existsSync(source), `fixture missing: ${source}`);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1980-"));
  const file = path.join(dir, as);
  fs.copyFileSync(source, file);
  const editor = await openEditor(await provider(), file);
  try {
    return editor.html();
  } finally {
    editor.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

/** Click the middle of pixel `i`, line `j` of a `ni` x `nj` map, and return
 *  the probe's answer. */
async function probeCell(panel: RealPanel, i: number, j: number, ni: number, nj: number): Promise<Msg> {
  return probeAt(panel, (i + 0.5) / ni, (j + 0.5) / nj);
}

/** Click `fx` of the way across the map and `fy` down, and return the
 *  probe's answer. */
async function probeAt(panel: RealPanel, fx: number, fy: number): Promise<Msg> {
  const from = panel.sent.length;
  await panel.probe(fy, fx);
  const reply = await panel.waitSent(isType("probeResult"), from, `the probe at ${fx}, ${fy}`);
  assert.ok(reply.result, `the click at ${fx}, ${fy} lands on the map`);
  return reply.result;
}

/** What the stubbed dialogs were asked while `act` ran: the CSV layout
 *  prompt picks `layout`, and the save dialog answers `answer`. */
async function withDialogs(answer: vscode.Uri, layout: "long" | "matrix", act: () => Promise<void>, done: () => boolean): Promise<void> {
  const w = vscode.window as unknown as Record<string, unknown>;
  const saved = {
    showSaveDialog: w.showSaveDialog,
    showQuickPick: w.showQuickPick,
    showInformationMessage: w.showInformationMessage,
  };
  w.showSaveDialog = () => Promise.resolve(answer);
  w.showQuickPick = (items: Array<{ format?: string }>) =>
    Promise.resolve(Array.isArray(items) ? items.find((i) => i.format === layout) : undefined);
  w.showInformationMessage = () => Promise.resolve(undefined);
  try {
    await act();
    await waitUntil(() => (done() ? true : undefined), "the export to finish");
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    await ((await provider()) as any)._csvExport;
  } finally {
    Object.assign(w, saved);
  }
}

suite("GeoTIFF in the editor (#1980)", function () {
  this.timeout(120_000);

  teardown(async () => {
    await vscode.commands.executeCommand("workbench.action.closeAllEditors");
  });

  test("a CHIRPS GeoTIFF opens on its map, listed as a variable on band, y and x", async () => {
    const opened = await openTiff(CHIRPS.file, "chirps.tif");
    try {
      const first = await opened.panel.waitSent((m) => m && (m.type === "gridReady" || m.type === "gridError"), 0, "the first answer");
      assert.strictEqual(first.type, "gridReady", `drawn on open: ${first.error ?? ""}`);
      assert.strictEqual(first.width, CHIRPS.ni, "one pixel a cell across");
      assert.strictEqual(first.height, CHIRPS.nj, "one pixel a cell down");
      const state = await opened.panel.drive([]);
      assert.ok(opened.panel.html().includes("GeoTIFF slice"), "the map is captioned as a GeoTIFF's");
      const inv = state.inventory;
      assert.ok(inv && inv.shown, "the list is beside the map");
      assert.strictEqual(inv.label, "GeoTIFF");
      const dims = inv.sections.find((s) => s.id === "dimensions");
      assert.deepStrictEqual(dims?.chips, ["band: 1", "y: 48", "x: 64"]);
      assert.deepStrictEqual(inv.rows.map((r) => r.name), ["band_data"]);
      assert.strictEqual(inv.rows[0].current, true, "the one image is the field drawn");
      assert.deepStrictEqual(state.pageErrors, []);
    } finally {
      await opened.close();
    }
  });

  test("the probe reads what gdallocationinfo reads, and nothing at the no-data value", async () => {
    const opened = await openTiff(CHIRPS.file, "chirps.tif");
    try {
      await opened.panel.waitSent(isType("gridReady"), 0, "the first render");
      // By pixel: gdallocationinfo strips_le_f32.tif 10 5. By position:
      // gdallocationinfo -wgs84 strips_le_f32.tif 49.123 -17.777, which GDAL
      // finds in pixel 30, line 35. That point is well inside its cell (0.46
      // and 0.54 of the way across and down), so a half-cell slip lands in
      // another cell, and the click goes where the point is, not to the
      // center of the cell GDAL named.
      const point = { lon: 49.123, lat: -17.777 };
      const at = {
        x: (point.lon - CHIRPS.lon0) / CHIRPS.step,
        y: (CHIRPS.lat0 - point.lat) / CHIRPS.step,
      };
      for (const [where, i, j, value] of [
        [{ x: 10.5, y: 5.5 }, 10, 5, 576.933349609375],
        [at, 30, 35, 253.450622558594],
      ] as const) {
        const result = await probeAt(opened.panel, where.x / CHIRPS.ni, where.y / CHIRPS.nj);
        assert.ok(result.value != null, `a value at (${i}, ${j})`);
        assert.ok(Math.abs(result.value - value) < 1e-9, `(${i}, ${j}) reads ${result.value}; GDAL says ${value}`);
        // The probe answers with the center of the cell it read, which is
        // GDAL's cell.
        const c = center(i, j);
        assert.ok(
          result.lat != null && result.lon != null
            && Math.abs(result.lat - c.lat) < 1e-6 && Math.abs(result.lon - c.lon) < 1e-6,
          `(${i}, ${j}) is at ${result.lat}, ${result.lon}; GDAL's cell is centered on ${c.lat}, ${c.lon}`,
        );
      }
      // The sea is -9999, the file's no-data value: no value there.
      const sea = await probeCell(opened.panel, 63, 47, CHIRPS.ni, CHIRPS.nj);
      assert.strictEqual(sea.value, null, `the no-data cell reads ${sea.value}`);
    } finally {
      await opened.close();
    }
  });

  test("each band of a three-band GeoTIFF is drawn with its own scale and offset", async () => {
    // scaled_i16_3band: Int16 x 3, scale 0.1, 1 and 0.5, offset 0, -50 and 50.
    // gdallocationinfo scaled_i16_3band.tif 10 5 gives 5769, 627 and 1054,
    // descaled 576.9, 577 and 577.
    const opened = await openTiff("scaled_i16_3band.tif", "scaled.tif");
    try {
      await opened.panel.waitSent(isType("gridReady"), 0, "the first render");
      const inv = (await opened.panel.drive([])).inventory;
      assert.deepStrictEqual(inv?.sections.find((s) => s.id === "dimensions")?.chips, ["band: 3", "y: 48", "x: 64"]);
      const expected = [5769 * 0.1, 627 * 1 - 50, 1054 * 0.5 + 50];
      for (const band of [0, 1, 2]) {
        if (band > 0) {
          const from = opened.panel.sent.length;
          await opened.panel.drive([{ selector: '#slice-dims .slice-number[data-dim="0"]', value: band }]);
          await opened.panel.waitSent(isType("gridReady"), from, `band ${band} drawn`);
        }
        const result = await probeCell(opened.panel, 10, 5, 64, 48);
        assert.ok(
          result.value != null && Math.abs(result.value - expected[band]) < 1e-9,
          `band ${band} reads ${result.value} at (10, 5); GDAL's descaled value is ${expected[band]}`,
        );
      }
    } finally {
      await opened.close();
    }
  });

  test("a GeoTIFF exports as PNG and as CSV", async () => {
    const opened = await openTiff(CHIRPS.file, "chirps.tif");
    const out = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1980-out-"));
    try {
      await opened.panel.waitSent(isType("gridReady"), 0, "the first render");
      const state = await opened.panel.drive([]);
      const png = state.exports.find((b) => b.text === "Export PNG…");
      const csv = state.exports.find((b) => b.text === "Export CSV…");
      assert.ok(png?.shown && csv?.shown, `both export buttons: ${JSON.stringify(state.exports)}`);

      // CSV, in the long layout: one lat,lon,value row a cell.
      const csvFile = path.join(out, "chirps.csv");
      await withDialogs(
        vscode.Uri.file(csvFile),
        "long",
        () => opened.panel.drive([{ id: csv.id, click: true }]).then(() => undefined),
        () => fs.existsSync(csvFile),
      );
      const lines = fs.readFileSync(csvFile, "utf8").replace(/\n$/, "").split("\n");
      assert.strictEqual(lines[0], "lat,lon,value");
      assert.strictEqual(lines.length - 1, CHIRPS.ni * CHIRPS.nj, "one row a cell");
      const rows = lines.slice(1).map((l) => l.split(","));
      const at = (i: number, j: number) => {
        const c = center(i, j);
        const found = rows.filter(([lat, lon]) => Math.abs(Number(lat) - c.lat) < 1e-6 && Math.abs(Number(lon) - c.lon) < 1e-6);
        assert.strictEqual(found.length, 1, `one row at the center of (${i}, ${j}), ${c.lat}, ${c.lon}`);
        return found[0][2];
      };
      assert.ok(Math.abs(Number(at(10, 5)) - 576.933349609375) < 1e-9, `the CSV holds GDAL's value at (10, 5): ${at(10, 5)}`);
      assert.strictEqual(at(63, 47), "", "the no-data cell is empty");

      // PNG, composited by the page and written through the same dialog.
      const pngFile = path.join(out, "chirps.png");
      const from = opened.panel.sent.length;
      await withDialogs(
        vscode.Uri.file(pngFile),
        "matrix",
        () => opened.panel.drive([{ id: png.id, click: true }]).then(() => undefined),
        () => fs.existsSync(pngFile),
      );
      const done = await opened.panel.waitSent(isType("exportPngDone"), from, "the PNG export's outcome");
      assert.strictEqual(done.outcome.status, "saved");
      assert.deepStrictEqual([...fs.readFileSync(pngFile).subarray(1, 4)], [...Buffer.from("PNG")], "a PNG");
    } finally {
      await opened.close();
      fs.rmSync(out, { recursive: true, force: true });
    }
  });

  test("an RGB GeoTIFF opens on its list, which says its pixels aren't decoded", async () => {
    // Owner decision 1 on #1975: imagery is listed, not drawn.
    const html = await filePage("rgb_jpeg_ycbcr.tif", "photo.tif");
    assert.ok(html.includes('<div class="badge">GeoTIFF</div>'), "the format badge says GeoTIFF");
    assert.ok(html.includes("Nothing in this file can be drawn."));
    assert.ok(html.includes("<td>band_data</td>"), "the image is listed");
    assert.ok(html.includes("<td>(band, y, x) ubyte</td>"), "with its axes and type");
    assert.ok(html.includes("band: 3 · y: 48 · x: 64"), "and the length of each axis");
    assert.match(html, /its pixels aren(&#39;|')t decoded/, "the reader's reason is on the page, not only in a tooltip");
    // Nothing on the page shows the structure or footprint yet (the inspect
    // view, #1980), so the reason doesn't claim it.
    assert.ok(!html.includes("footprint"), "no claim of a footprint the page doesn't show");
    assert.ok(!html.includes("Nothing to list in this file."), "not called empty");
  });

  test("an image this build can't read shows the unreadable mark, naming the codec (#2050)", async () => {
    // masks/mask_g4.tif: an image whose internal mask is CCITT Group 4, which
    // this build does not decode, though GDAL reads it.
    const html = await filePage(path.join("masks", "mask_g4.tif"), "g4.tif");
    assert.ok(html.includes("Can&#39;t be read in this build: CCITT Group 4"), "the mark names the codec");
    assert.ok(!html.includes("Can&#39;t be drawn: can&#39;t be read"), "once (#2057)");
    assert.ok(html.includes("compression 4 (CCITT Group 4) is not decoded"), "and the reader's whole reason is there");
    // A TIFF has no sections, so the reason names none (#2057).
    assert.ok(html.includes("unsupported: TIFF: compression 4"), "the reason starts as every format's does");
    assert.ok(!html.includes("unsupported section"), "and names no section");
  });

  test("a damaged GeoTIFF is reported as a GeoTIFF file", async () => {
    // The CHIRPS crop cut to 60 bytes: its first directory runs past the end.
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1980-"));
    const file = path.join(dir, "cut.tif");
    fs.writeFileSync(file, fs.readFileSync(path.join(FIXTURES(), CHIRPS.file)).subarray(0, 60));
    const errors: string[] = [];
    const w = vscode.window as unknown as Record<string, unknown>;
    const real = w.showErrorMessage;
    w.showErrorMessage = (message: string) => {
      errors.push(message);
      return Promise.resolve(undefined);
    };
    try {
      const editor = await openEditor(await provider(), file);
      editor.close();
    } finally {
      w.showErrorMessage = real;
      fs.rmSync(dir, { recursive: true, force: true });
    }
    assert.deepStrictEqual(errors, [
      `Fieldglass: couldn't open "cut.tif" as a GeoTIFF file. It may be damaged or incomplete, or use a feature Fieldglass doesn't read yet.`,
    ]);
  });

  test("a GeoTIFF's render panel comes back after a window reload (#1065)", async () => {
    // As view-reload.test.ts does it: the state the page saved is handed to
    // the serializer with a new panel, as VS Code does after the reload.
    const p = await provider();
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1980-"));
    const file = path.join(dir, "scaled.tif");
    fs.copyFileSync(path.join(FIXTURES(), "scaled_i16_3band.tif"), file);
    const editor = await openEditor(p, file);
    const panel = await openReal(p, () => editor.send({ type: "renderVariable", variableIndex: 0 }));
    let back: RealPanel | undefined;
    try {
      await panel.waitSent(isType("gridReady"), 0, "the first render");
      const from = panel.sent.length;
      await panel.drive([{ selector: '#slice-dims .slice-number[data-dim="0"]', value: 2 }]);
      const drawn = await panel.waitSent(isType("gridReady"), from, "band 2 drawn");
      // The view the page saved once it drew band 2, as VS Code keeps it.
      let saved: unknown;
      for (let tries = 0; tries < 50; tries++) {
        saved = await panel.saved();
        const selection = (saved as { selection?: { indices?: Record<string, number> } } | null)?.selection;
        if (selection?.indices?.band === 2) break;
        await panel.pageTimer(100);
      }
      assert.deepStrictEqual(
        (saved as { selection?: unknown }).selection,
        { kind: "variable", variable: "band_data", y: "y", x: "x", indices: { band: 2, y: 0, x: 0 } },
        "the view names the image by its name and the band by its axis",
      );
      panel.dispose();
      editor.close();
      back = await openReal(
        p,
        () => p.renderPanelSerializer.deserializeWebviewPanel(
          vscode.window.createWebviewPanel("fieldglass.render", "Fieldglass", vscode.ViewColumn.Beside, {}),
          JSON.parse(JSON.stringify(saved)),
        ),
        "panel",
        { presetState: JSON.parse(JSON.stringify(saved)) },
      );
      const again = await back.waitSent(isType("gridReady"), 0, "the restored panel's map");
      assert.strictEqual(back.html().includes("GeoTIFF slice"), true, "captioned as a GeoTIFF's");
      assert.deepStrictEqual(again.slice, drawn.slice, "the same band of the same image");
      assert.strictEqual(Buffer.from(again.rgba).toString("base64"), Buffer.from(drawn.rgba).toString("base64"), "the same picture");
    } finally {
      back?.dispose();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});
