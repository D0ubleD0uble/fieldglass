// A small grid's PNG export with Arrows on shows the field (#1944).
//
// From the 0.6.2 manual pass: `uv_derived.grib2` message 0 is a 16 x 31 grid,
// and its export was drawn at one PNG pixel per cell. The arrows are laid out
// in raster pixels, one per cell here and about a cell long, drawn with a
// stroke over a pixel wide, so they covered every pixel and left a gray box.
// On screen the same raster is drawn many times larger and reads fine. The
// export now draws a map whose arrows are too short at a whole-number multiple
// of the raster, as large as its arrows need, and one with arrows long enough
// already (any larger grid) is drawn as before.
//
// Through the real panel and the real addon: the export is read back as the
// PNG the page made, and judged against the same message exported with Arrows
// off, which is the field the arrows must leave showing.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import * as vscode from "vscode";

import { EXPORT_FOOTER_H, exportColumnHeight, exportMapScale } from "../../render-panel";
import {
  decodePng,
  extensionPath,
  isType,
  openEditor,
  openReal,
  provider,
  type RealPanel,
  waitUntil,
} from "./real-panel";

const MARGIN = 14;
const TITLE_H = 46;

function fixture(crate: string, name: string): string {
  const p = path.join(extensionPath(), "..", "crates", crate, "tests", "fixtures", name);
  assert.ok(fs.existsSync(p), `fixture missing: ${p}`);
  return p;
}

type Png = ReturnType<typeof decodePng>;

/** Export message 0, with the arrows of messages 0 and 1 on or off. */
async function exported(file: string, arrowsOn: boolean, tag: string): Promise<{ png: Png; mapW: number; mapH: number }> {
  const p = await provider();
  const editor = await openEditor(p, file);
  const panel: RealPanel = await openReal(p, () => editor.send({ type: "decodeGrid", messageIndex: 0 }));
  const saved = vscode.window.showSaveDialog;
  try {
    const drawn = await panel.waitSent(isType("gridReady"), 0, "the first render");
    if (arrowsOn) {
      const from = panel.sent.length;
      await panel.drive([
        { id: "vector-field-v", value: 1 },
        { id: "overlay-vectors", checked: true },
      ]);
      await panel.waitSent(isType("vectorResult"), from, "the arrows");
    }
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    (vscode.window as any).showSaveDialog = () => Promise.resolve(undefined);
    const from = panel.received.length;
    await panel.drive([{ id: "export-png", click: true }]);
    const msg = await waitUntil(() => panel.received.slice(from).find(isType("exportPng")), "the exported PNG");
    const bytes = Buffer.from(String(msg.dataUrl).replace(/^data:image\/png;base64,/, ""), "base64");
    const dump = process.env.FIELDGLASS_1944_DUMP;
    if (dump) {
      fs.mkdirSync(dump, { recursive: true });
      fs.writeFileSync(path.join(dump, `${tag}.png`), bytes);
    }
    return { png: decodePng(bytes), mapW: drawn.width as number, mapH: drawn.height as number };
  } finally {
    vscode.window.showSaveDialog = saved;
    panel.dispose();
    editor.close();
  }
}

suite("Export PNG of a small grid with arrows (#1944)", function () {
  this.timeout(180_000);

  test("the scale: 1 without arrows or with long arrows, a whole number for short ones", () => {
    assert.strictEqual(exportMapScale(null, 16, 31), 1, "no arrows");
    assert.strictEqual(exportMapScale(undefined, 16, 31), 1);
    assert.strictEqual(exportMapScale(60, 1440, 721), 1, "a 0.25 degree global grid");
    assert.strictEqual(exportMapScale(12, 100, 100), 1, "arrows 12 pixels long already");
    assert.strictEqual(exportMapScale(1, 16, 31), 12);
    assert.strictEqual(exportMapScale(5, 100, 100), 3, "rounds up, so arrows are never under 12");
    assert.strictEqual(exportMapScale(0.7, 16, 31), 16, "capped at 16 times");
    assert.strictEqual(exportMapScale(0, 16, 31), 1);
    assert.strictEqual(exportMapScale(NaN, 16, 31), 1);
    // The 4096 pixel cap: 1000 wide holds 4 times. Arrows 2 long reach 8, over
    // half the target, so it scales; arrows 1 long would reach 4, which no
    // larger picture makes readable, so it stays 1.
    assert.strictEqual(exportMapScale(2, 1000, 600), 4);
    assert.strictEqual(exportMapScale(1, 1000, 600), 1, "the cap leaves the arrows under 6 pixels");
    assert.strictEqual(exportMapScale(2, 1440, 721), 1, "a 1440 x 721 grid with arrows every cell");
  });

  test("uv_derived message 0 (16 x 31): the field shows under the arrows", async () => {
    const file = fixture("fieldglass", "uv_derived.grib2");
    const off = await exported(file, false, "uv_derived_noarrows");
    const on = await exported(file, true, "uv_derived_arrows");
    assert.strictEqual(off.mapW, 16);
    assert.strictEqual(off.mapH, 31);
    // The scale the page used, from the PNG's height: the map's rows times it,
    // held to the color bar's column height.
    const mapRows = on.png.height - 2 * MARGIN - TITLE_H - EXPORT_FOOTER_H;
    let scale = 0;
    for (let s = 1; s <= 16; s++) if (exportColumnHeight(off.mapH * s, true) === mapRows) scale = s;
    assert.ok(scale >= 1, `the PNG's map height ${mapRows} is a whole number of times ${off.mapH}`);
    // Every pixel of the map that is the field's own color, against the field
    // exported without arrows: the arrows are strokes over it, not a fill.
    let same = 0;
    for (let y = 0; y < off.mapH * scale; y++) {
      for (let x = 0; x < off.mapW * scale; x++) {
        const a = ((MARGIN + TITLE_H + y) * on.png.width + MARGIN + x) * 4;
        const b = ((MARGIN + TITLE_H + Math.floor(y / scale)) * off.png.width + MARGIN + Math.floor(x / scale)) * 4;
        if (
          on.png.rgba[a] === off.png.rgba[b] &&
          on.png.rgba[a + 1] === off.png.rgba[b + 1] &&
          on.png.rgba[a + 2] === off.png.rgba[b + 2]
        ) {
          same++;
        }
      }
    }
    const share = same / (off.mapW * scale * off.mapH * scale);
    assert.ok(share > 0.5, `the field shows through over half the map; ${(share * 100).toFixed(1)}% does`);
    assert.ok(scale > 1, `the map is drawn larger than one pixel per cell, not ${scale}`);
  });

  test("a 1440 x 721 grid with arrows exports at one PNG pixel per cell", async () => {
    const one = fs.readFileSync(fixture("fieldglass", "gfs_0p25_rh_2mb.grib2"));
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1944-"));
    try {
      const file = path.join(dir, "pair.grib2");
      fs.writeFileSync(file, Buffer.concat([one, one]));
      const on = await exported(file, true, "gfs_arrows");
      assert.strictEqual(on.png.height, 2 * MARGIN + TITLE_H + on.mapH + EXPORT_FOOTER_H, "the map is not scaled");
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});
