// A canceled request leaves nothing of another step, pair or layer on the
// map (#2131).
//
// Cancel (#1060) keeps what is on screen: a canceled redraw of the same
// field is not a failure, and the arrows, isolines or plot drawn before stay.
// But three ways of asking for arrows (#1048) do not clear the old ones
// first: a slice panel stepping along a held axis, a new U or V, and the
// editor's pair stepping with the message. Canceled there, the old arrows,
// their key and the note on their pair stayed over the new map, and Export
// PNG drew them. Contours and the zonal average asked for again on a step had
// the same shape, and so did a map layer unticked while the others were
// asked for again.
//
// Driven through the real panel and the real addon. The call being canceled
// is held off the drawing thread until Cancel is pressed, as on a machine too
// slow to answer first; everything else is drawn as usual.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import * as vscode from "vscode";

import type { FieldglassEditorProvider } from "../../provider";
import { loadNative } from "../../native";
import {
  classicNetcdf,
  decodePng,
  extensionPath,
  isType,
  type Msg,
  openEditor,
  openReal,
  provider,
  type RealPanel,
  waitUntil,
} from "./real-panel";
import { GRID_RELATIVE_NOTE } from "../../webview/render-panel/shared";

type Image = ReturnType<typeof decodePng>;

/** Inks no color map or theme draws, so a pixel of one is a stroke. */
const ARROW_INK = "#ff00ff";
const CONTOUR_INK = "#00ff00";
const COAST_INK = "#00ffff";

/** Hold every call to `p`'s drawing thread for one of `methods` until it is
 *  canceled or `release` is called. Other calls run as usual. */
function holdCalls(p: FieldglassEditorProvider, methods: string[]): { held(): number; release(): void } {
  const offThread = p.offThread;
  const run = offThread.run;
  let release!: () => void;
  const released = new Promise<void>((resolve) => (release = resolve));
  let held = 0;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  (offThread as any).run = async (...call: Parameters<typeof run>) => {
    if (!methods.includes(String(call[1]))) return run.apply(offThread, call);
    const signal = call[3];
    held += 1;
    await new Promise<void>((resolve) => {
      void released.then(resolve);
      signal?.addEventListener("abort", () => resolve(), { once: true });
    });
    signal?.throwIfAborted();
    return run.apply(offThread, call);
  };
  return {
    held: () => held,
    release: () => {
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      delete (offThread as any).run;
      release();
    },
  };
}

/** Run `act` with `methods` held, then press Cancel once `count` calls are
 *  held and wait for the canceled answer `answer` picks. With `unmarked`,
 *  any answer `answer` picks: one the provider does not mark canceled. */
async function cancelDuring(
  panel: RealPanel,
  methods: string[],
  act: () => Promise<void>,
  answer: (m: Msg) => boolean,
  what: string,
  count = 1,
  unmarked = false,
): Promise<Msg> {
  const from = panel.sent.length;
  const hold = holdCalls(await provider(), methods);
  try {
    await act();
    await waitUntil(() => (hold.held() >= count ? true : undefined), `${what}: the request held`);
    await panel.drive([{ id: "cancel-work", click: true }]);
    const reply = await panel.waitSent((m: Msg) => answer(m) && (unmarked || m.canceled === true), from, `${what}: the canceled answer`);
    return reply;
  } finally {
    hold.release();
  }
}

const canceledArrows = (m: Msg) => isType("vectorResult")(m);

/** Click Export PNG with the save dialog answered "cancel", and read back the
 *  PNG the page made. */
async function exportedPng(panel: RealPanel): Promise<Image> {
  const saved = vscode.window.showSaveDialog;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  (vscode.window as any).showSaveDialog = () => Promise.resolve(undefined);
  try {
    const from = panel.received.length;
    const sentFrom = panel.sent.length;
    await panel.drive([{ id: "export-png", click: true }]);
    const exported = await waitUntil(() => panel.received.slice(from).find(isType("exportPng")), "the exported PNG");
    await panel.waitSent(isType("exportPngDone"), sentFrom, "the PNG export's outcome");
    const png = Buffer.from(String(exported.dataUrl).replace(/^data:image\/png;base64,/, ""), "base64");
    // Kept for a reviewer to look at, when asked for.
    const dump = process.env.FIELDGLASS_2131_DUMP;
    if (dump) {
      fs.mkdirSync(dump, { recursive: true });
      fs.writeFileSync(path.join(dump, `export-${Date.now()}.png`), png);
    }
    return decodePng(png);
  } finally {
    vscode.window.showSaveDialog = saved;
  }
}

/** How many pixels of `image` are `hex`, give or take a little. */
function inked(image: Image, hex: string): number {
  const ink = [0, 2, 4].map((k) => parseInt(hex.slice(1 + k, 3 + k), 16));
  let n = 0;
  for (let i = 0; i < image.rgba.length; i += 4) {
    if (Math.hypot(image.rgba[i] - ink[0], image.rgba[i + 1] - ink[1], image.rgba[i + 2] - ink[2]) < 30) n += 1;
  }
  return n;
}

/** The answer to the page's latest `vectorRequest`, once it has landed. */
async function latestArrows(panel: RealPanel, from: number, what: string): Promise<Msg> {
  for (;;) {
    await panel.drive([]);
    const request = panel.received.filter(isType("vectorRequest")).pop();
    assert.ok(request, `${what}: arrows were asked for`);
    const result = panel.sent.find((m: Msg) => isType("vectorResult")(m) && m.seq === request.seq);
    if (result) return result;
    await panel.waitSent((m: Msg) => isType("vectorResult")(m) && m.seq === request.seq, from, what);
  }
}

/** What the page shows of the arrows, and what Export PNG draws of them. */
async function arrowsShown(panel: RealPanel) {
  const state = await panel.drive([]);
  const png = await exportedPng(panel);
  const after = await panel.drive([]);
  return {
    scale: state.vectorScale as string,
    pairNote: state.vectorPairNote as string,
    frameNote: state.vectorNote as string,
    key: state.vectorKey,
    status: state.vectorStatus as string,
    inPng: inked(png, ARROW_INK),
    keyInPng: after.exportedKey,
  };
}

function assertNoArrows(shown: Awaited<ReturnType<typeof arrowsShown>>, what: string) {
  assert.strictEqual(shown.scale, "", `${what}: no full-length arrow is said`);
  assert.strictEqual(shown.pairNote, "", `${what}: no note on the pair before`);
  assert.strictEqual(shown.key, null, `${what}: no arrow key on the map`);
  assert.strictEqual(shown.status, "", `${what}: a cancel is not a refusal`);
  assert.strictEqual(shown.inPng, 0, `${what}: Export PNG draws no arrows`);
  assert.strictEqual(shown.keyInPng, null, `${what}: Export PNG draws no arrow key`);
}

/** A time x lat x lon file of `u10`, `v10` and `t2m`, the wind turning
 *  round between the two steps and t2m warming. */
function windFile(): { file: string; names: Map<string, number> } {
  // 41 x 80 cells, 1 degree by 4.5, over the tropics: room on the map for
  // the arrow key, and coastlines across it.
  const ny = 41;
  const nx = 80;
  const lat = Array.from({ length: ny }, (_, j) => -20 + j);
  const lon = Array.from({ length: nx }, (_, k) => k * 4.5);
  const at = (t: number, f: (t: number, j: number, k: number) => number) =>
    Array.from({ length: ny * nx }, (_, i) => f(t, Math.floor(i / nx), i % nx));
  const both = (f: (t: number, j: number, k: number) => number) => [...at(0, f), ...at(1, f)];
  const v3 = (name: string, standard: string, units: string, values: number[]) =>
    ({ name, dims: ["time", "lat", "lon"], attrs: { standard_name: standard, units }, values });
  const bytes = classicNetcdf([["time", 2], ["lat", ny], ["lon", nx]], [
    { name: "lat", dims: ["lat"], attrs: { units: "degrees_north" }, values: lat },
    { name: "lon", dims: ["lon"], attrs: { units: "degrees_east" }, values: lon },
    v3("t2m", "air_temperature", "K", both((t, j, k) => 270 + j * 0.5 + 5 * t + 3 * Math.sin(k / 8))),
    v3("u10", "eastward_wind", "m s-1", both((t, j, k) => (t === 0 ? 5 + (k % 3) : -5 - (k % 3)))),
    v3("v10", "northward_wind", "m s-1", both((_t, j) => 1 + (j % 4))),
  ]);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-2131-"));
  const file = path.join(dir, "wind.nc");
  fs.writeFileSync(file, bytes);
  const native = loadNative();
  assert.ok(native, "native module must load");
  const handle = native.open(bytes);
  try {
    return { file, names: new Map(handle.variables().map((v) => [v.name, v.index] as [string, number])) };
  } finally {
    handle.close();
  }
}

/** A NetCDF panel of t2m at time 0. */
async function windPanel(): Promise<{ panel: RealPanel; names: Map<string, number>; close: () => void }> {
  const { file, names } = windFile();
  const p = await provider();
  const editor = await openEditor(p, file);
  const panel = await openReal(p, () => editor.send({ type: "renderVariable", variableIndex: names.get("t2m") }));
  await panel.waitSent(isType("gridReady"), 0, "t2m at time 0");
  return {
    panel,
    names,
    close: () => {
      panel.dispose();
      editor.close();
      fs.rmSync(path.dirname(file), { recursive: true, force: true });
    },
  };
}

/** Arrows of v10 as U and u10 as V, a pair the wrong way round, so the row
 *  has a note on it, drawn in an ink of their own. */
async function swappedArrows(panel: RealPanel, names: Map<string, number>) {
  const from = panel.sent.length;
  await panel.drive([
    { id: "color-vectors", value: ARROW_INK },
    { id: "width-vectors", value: 3 },
    { id: "vector-field-u", value: String(names.get("v10")) },
    { id: "vector-field-v", value: String(names.get("u10")) },
    { id: "overlay-vectors", checked: true },
  ]);
  const result = await latestArrows(panel, from, "the swapped pair's arrows");
  assert.ok(!result.error, result.error);
  assert.strictEqual(result.pairing, "swapped");
  const shown = await arrowsShown(panel);
  assert.ok(shown.scale !== "", "the row says what a full-length arrow is");
  assert.match(shown.pairNote, /the wrong way round/, "the row has a note on the pair");
  assert.ok(shown.key, "the arrow key is on the map");
  assert.ok(shown.inPng > 0, "Export PNG draws the arrows");
  assert.ok(shown.keyInPng, "Export PNG draws the arrow key");
  return shown;
}

const stepTo = (t: number) => [{ selector: '#slice-dims .slice-number[data-dim="0"]', value: t }];

/** A GRIB2 message's section `number`. */
function section(msg: Buffer, number: number): number {
  let at = 16;
  while (msg.toString("ascii", at, at + 4) !== "7777") {
    if (msg[at + 4] === number) return at;
    at += msg.readUInt32BE(at);
  }
  throw new Error(`no section ${number}`);
}

/** A GRIB2 message as discipline-0 parameter `category`-`number` at isobaric
 *  level `pa`, its values moved by `shift`. */
function windMessage(msg: Buffer, number: number, pa: number, shift: number): Buffer {
  const out = Buffer.from(msg);
  const s4 = section(out, 4);
  out[s4 + 9] = 2;
  out[s4 + 10] = number;
  out[s4 + 22] = 100;
  out[s4 + 23] = 0;
  out.writeUInt32BE(pa, s4 + 24);
  const s5 = section(out, 5);
  out.writeFloatBE(out.readFloatBE(s5 + 11) + shift, s5 + 11);
  return out;
}

/** A GRIB2 message stating its components along the grid's axes (§3 octet
 *  55, flag 3.3 bit 5), so its arrows are rotated to true north. */
function gridRelative(msg: Buffer): Buffer {
  const out = Buffer.from(msg);
  out[section(out, 3) + 54] |= 0x08;
  return out;
}

suite("A canceled request leaves nothing of another step, pair or layer on the map (#2131)", function () {
  this.timeout(120_000);

  test("a slice panel stepped along a held axis, canceled while its arrows are asked for, keeps none of the step before", async () => {
    const { panel, names, close } = await windPanel();
    try {
      await swappedArrows(panel, names);
      const gridAt1 = (m: Msg) => isType("gridReady")(m);
      const from = panel.sent.length;
      await cancelDuring(panel, ["projectVectors"], async () => {
        await panel.drive(stepTo(1));
        await panel.waitSent(gridAt1, from, "t2m at time 1");
      }, canceledArrows, "the step's arrows");
      const request = panel.received.filter(isType("vectorRequest")).pop();
      assert.strictEqual(request.slice?.sliceIndices?.[0], 1, "the arrows canceled were asked for at time 1");
      assertNoArrows(await arrowsShown(panel), "after the canceled step");
    } finally {
      close();
    }
  });

  test("another U picked, canceled while its arrows are asked for, keeps none of the pair before", async () => {
    const { panel, names, close } = await windPanel();
    try {
      await swappedArrows(panel, names);
      await cancelDuring(panel, ["projectVectors"], async () => {
        await panel.drive([{ id: "vector-field-u", value: String(names.get("t2m")) }]);
      }, canceledArrows, "t2m as U");
      const controls = await panel.controls();
      assert.strictEqual(controls["vector-field-u"], String(names.get("t2m")), "U reads the pair asked for");
      assertNoArrows(await arrowsShown(panel), "after the canceled pick");
    } finally {
      close();
    }
  });

  test("the editor's pair stepping with the message, canceled while its arrows are asked for, keeps none of the level before", async () => {
    // #0 UGRD 850, #1 VGRD 850, #2 UGRD 500, #3 VGRD 500, the 500 hPa wind
    // another wind.
    const gfs = fs.readFileSync(path.join(extensionPath(), "..", "crates", "fieldglass-grib2", "tests", "fixtures", "gfs_c255_latlon.grib2"));
    // Grid-relative, so the row notes the arrows are rotated to true north.
    const bytes = Buffer.concat([
      windMessage(gfs, 2, 85000, 0),
      windMessage(gfs, 3, 85000, 5),
      windMessage(gfs, 2, 50000, -20),
      windMessage(gfs, 3, 50000, 15),
    ].map(gridRelative));
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-2131-"));
    const levels = path.join(dir, "levels.grib2");
    fs.writeFileSync(levels, bytes);
    const p = await provider();
    const panel = await openReal(
      p,
      () => vscode.commands.executeCommand("vscode.openWith", vscode.Uri.file(levels), "fieldglass.viewer"),
      "editor",
    );
    const pick = (index: number) => async () => {
      const from = panel.sent.length;
      await panel.drive([{ selector: `#inventory button.inv-draw[data-message-index="${index}"]`, click: true }]);
      await panel.waitSent((m: Msg) => m && m.type === "gridReady" && m.messageIndex === index, from, `message ${index} drawn`);
    };
    try {
      await pick(0)();
      const from = panel.sent.length;
      await panel.drive([
        { id: "color-vectors", value: ARROW_INK },
        { id: "width-vectors", value: 3 },
        { id: "overlay-vectors", checked: true },
      ]);
      const at850 = await latestArrows(panel, from, "the 850 hPa arrows");
      assert.deepStrictEqual(at850.pair, [0, 1]);
      const before = await arrowsShown(panel);
      assert.ok(before.inPng > 0 && before.key && before.scale !== "", "the 850 hPa arrows are drawn");
      assert.strictEqual(before.frameNote, GRID_RELATIVE_NOTE, "the row says they are rotated to true north");

      await cancelDuring(panel, ["projectVectors"], pick(2), canceledArrows, "the 500 hPa arrows");
      const controls = await panel.controls();
      assert.deepStrictEqual([controls["vector-field-u"], controls["vector-field-v"]], ["2", "3"], "the pair stepped to 500 hPa");
      const after = await arrowsShown(panel);
      assertNoArrows(after, "after the canceled step");
      assert.strictEqual(after.frameNote, "", "no note on rotating arrows that are not drawn");

      // The cancel said nothing of the pair's frame: the 500 hPa pair's,
      // read when its message was drawn, still holds. A render of the same
      // message says it again while its arrows are on their way.
      const hold = holdCalls(p, ["projectVectors"]);
      try {
        const asked = panel.sent.length;
        await panel.drive([{ id: "picker-colormap", value: "magma" }]);
        await panel.waitSent(isType("gridReady"), asked, "message 2 recolored");
        await waitUntil(() => (hold.held() >= 1 ? true : undefined), "the arrows asked for again");
        const state = await panel.drive([]);
        assert.strictEqual(state.vectorNote, GRID_RELATIVE_NOTE, "the 500 hPa pair's frame is kept through the cancel");
      } finally {
        hold.release();
      }
    } finally {
      panel.dispose();
      await vscode.commands.executeCommand("workbench.action.closeAllEditors");
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a canceled redraw of the same slice and pair keeps the arrows, their key and the note on their pair (#1060)", async () => {
    const { panel, names, close } = await windPanel();
    try {
      const before = await swappedArrows(panel, names);
      // Another spacing asks for the same pair at the same slice again.
      await cancelDuring(panel, ["projectVectors"], async () => {
        await panel.drive([{ id: "vector-spacing", value: 2 }]);
      }, canceledArrows, "the arrows at another spacing");
      const after = await arrowsShown(panel);
      assert.strictEqual(after.scale, before.scale, "the full-length arrow is still said");
      assert.strictEqual(after.pairNote, before.pairNote, "the note on the pair stays");
      assert.strictEqual(after.frameNote, before.frameNote, "and the note on their frame");
      assert.ok(after.key, "the arrow key stays on the map");
      assert.strictEqual(after.status, "", "a cancel is not a refusal");
      assert.strictEqual(after.inPng, before.inPng, "Export PNG draws the same arrows");
      assert.deepStrictEqual(after.keyInPng, before.keyInPng, "and the same key");
    } finally {
      close();
    }
  });

  test("contours asked for on a step, canceled, keep none of the step before; a canceled redraw keeps them", async () => {
    const { panel, close } = await windPanel();
    const contourAnswer = (m: Msg) => isType("contourError")(m);
    try {
      let from = panel.sent.length;
      await panel.drive([
        { id: "color-contours", value: CONTOUR_INK },
        { id: "width-contours", value: 3 },
        { id: "contour-interval", value: 1 },
        { id: "overlay-contours", checked: true },
        { id: "contours-only", checked: true },
      ]);
      await panel.waitSent(isType("contourReady"), from, "the contours at time 0");
      const drawn = inked(await exportedPng(panel), CONTOUR_INK);
      assert.ok(drawn > 0, "Export PNG draws the contours");
      // Under Contours "only" the key stands in for the color bar (#1463).
      const keyed = await panel.drive([]);
      assert.match(keyed.contourKey ?? "", /^Contours every/, "the contour key describes them");

      // The interval committed again asks for the same isolines again: a
      // canceled redraw, which keeps the ones on screen (#1060).
      await cancelDuring(panel, ["projectContours"], async () => {
        await panel.drive([{ id: "contour-interval", value: 1 }]);
      }, contourAnswer, "the same contours asked for again");
      assert.strictEqual(inked(await exportedPng(panel), CONTOUR_INK), drawn, "the same contours are kept");
      assert.strictEqual((await panel.drive([])).contourKey, keyed.contourKey, "and the key for them");

      const width = (await panel.drive([])).canvasWidth;
      await cancelDuring(panel, ["projectContours"], async () => {
        from = panel.sent.length;
        await panel.drive(stepTo(1));
        await panel.waitSent(isType("gridReady"), from, "t2m at time 1");
      }, contourAnswer, "the step's contours");
      const request = panel.received.filter(isType("contourRequest")).pop();
      assert.strictEqual(request.slice?.sliceIndices?.[0], 1, "the contours canceled were asked for at time 1");
      const state = await panel.drive([]);
      assert.ok(!/^Contours:/.test(state.contourStatus), `a cancel is not a failure: "${state.contourStatus}"`);
      assert.strictEqual(state.contourKey, null, "no contour key describes lines that are not drawn");
      assert.strictEqual(state.canvasWidth, width, "the key keeps its room: the map does not move (#1255)");
      assert.strictEqual(state.colorBar, false, "nor does a color bar stand in for the hidden raster");
      assert.strictEqual(inked(await exportedPng(panel), CONTOUR_INK), 0, "Export PNG draws no contours of time 0");
      const exported = await panel.drive([]);
      assert.strictEqual(exported.exportedContourKey, "", "nor a contour key");
      assert.ok(!exported.exportedColorbarLabels?.length, "nor a color bar for the hidden raster");

      // The next render asks for time 1's isolines: on their way, the key is
      // the one they will be drawn at, as before any cancel.
      const hold = holdCalls(await provider(), ["projectContours"]);
      try {
        from = panel.sent.length;
        await panel.drive([{ id: "picker-colormap", value: "magma" }]);
        await panel.waitSent(isType("gridReady"), from, "t2m at time 1 recolored");
        await waitUntil(() => (hold.held() >= 1 ? true : undefined), "time 1's isolines asked for");
        const asked = await panel.drive([]);
        assert.match(asked.contourKey ?? "", /^Contours every/, "the key is back while they are on their way");
        assert.strictEqual(asked.canvasWidth, width, "and the map has not moved");
        from = panel.sent.length;
      } finally {
        hold.release();
      }
      await panel.waitSent(isType("contourReady"), from, "time 1's isolines");
      assert.ok(inked(await exportedPng(panel), CONTOUR_INK) > 0, "drawn");
    } finally {
      close();
    }
  });

  test("under Contours \"only\", isolines on their way keep the key, and the map does not move as they land (#1255)", async () => {
    const { panel, close } = await windPanel();
    try {
      let from = panel.sent.length;
      await panel.drive([
        { id: "body", width: "420px" },
        { id: "contour-interval", value: 1 },
        { id: "overlay-contours", checked: true },
        { id: "contours-only", checked: true },
      ]);
      await panel.waitSent(isType("contourReady"), from, "the contours");
      const hold = holdCalls(await provider(), ["projectContours"]);
      const widths: number[] = [];
      try {
        // Render 1 moves the geometry, so the isolines are asked for again
        // and held; render 2 only recolors, while they are on their way.
        from = panel.sent.length;
        await panel.drive([{ id: "picker-projection", value: "mollweide" }]);
        await panel.waitSent(isType("gridReady"), from, "render 1, Mollweide");
        await waitUntil(() => (hold.held() >= 1 ? true : undefined), "the isolines held");
        let state = await panel.drive([]);
        assert.match(state.contourKey ?? "", /^Contours every/, "the key stays while the isolines are on their way");
        widths.push(state.canvasWidth);
        from = panel.sent.length;
        await panel.drive([{ id: "picker-colormap", value: "magma" }]);
        await panel.waitSent(isType("gridReady"), from, "render 2, recolored");
        state = await panel.drive([]);
        assert.match(state.contourKey ?? "", /^Contours every/, "and through a recolor");
        widths.push(state.canvasWidth);
        from = panel.sent.length;
      } finally {
        hold.release();
      }
      await panel.waitSent(isType("contourReady"), from, "the isolines landing");
      const landed = await panel.drive([]);
      widths.push(landed.canvasWidth);
      assert.ok(widths[0] > 0, "the map has a width");
      assert.deepStrictEqual(widths, [widths[0], widths[0], widths[0]], "the map keeps its width through both renders and the isolines landing");
    } finally {
      close();
    }
  });

  test("a zonal average asked for on a step, canceled, keeps no plot of the step before", async () => {
    const { panel, close } = await windPanel();
    try {
      // The zonal average alone does not offer Cancel, so contours are on
      // and held with it: Cancel answers both (#1060).
      let from = panel.sent.length;
      await panel.drive([{ id: "overlay-contours", checked: true }, { id: "zonal-toggle", checked: true }]);
      await panel.waitSent(isType("zonalResult"), from, "the zonal average at time 0");
      let state = await panel.drive([]);
      assert.ok(state.linePlot?.shown, "the zonal average is plotted");
      const plotted = state.linePlot?.caption;

      // Another projection asks for the same field's average again: a
      // canceled redraw, which keeps the plot on screen (#1060).
      await cancelDuring(panel, ["zonalMean", "projectContours"], async () => {
        from = panel.sent.length;
        await panel.drive([{ id: "picker-projection", value: "mollweide" }]);
        await panel.waitSent(isType("gridReady"), from, "t2m on Mollweide");
      }, isType("zonalResult"), "the same zonal average asked for again", 2);
      state = await panel.drive([]);
      assert.ok(state.linePlot?.shown, "the zonal average of time 0 stays beside time 0");
      assert.strictEqual(state.linePlot?.caption, plotted, "the same plot");

      await cancelDuring(panel, ["zonalMean", "projectContours"], async () => {
        from = panel.sent.length;
        await panel.drive(stepTo(1));
        await panel.waitSent(isType("gridReady"), from, "t2m at time 1");
      }, isType("zonalResult"), "the step's zonal average", 2);
      state = await panel.drive([]);
      assert.strictEqual(state.linePlot?.shown, false, "no plot of time 0 beside the map of time 1");

      // The next render asks again and plots it.
      from = panel.sent.length;
      await panel.drive(stepTo(0));
      await panel.waitSent(isType("zonalResult"), from, "the zonal average asked for again");
      state = await panel.drive([]);
      assert.ok(state.linePlot?.shown, "plotted again");

      // A cell's line in its place, then Zonal average ticked again and
      // canceled: the plot on screen is the cell's line, not an average of
      // this field, so it goes with the Line plot box it was drawn for.
      from = panel.sent.length;
      await panel.drive([{ id: "line-toggle", checked: true }]);
      await panel.probe();
      await panel.waitSent(isType("lineResult"), from, "the cell's line");
      state = await panel.drive([]);
      assert.ok(state.linePlot?.shown, "the cell's line is plotted");
      await cancelDuring(panel, ["zonalMean", "projectContours"], async () => {
        await panel.drive([{ id: "zonal-toggle", checked: true }, { id: "contour-interval", value: 2 }]);
      }, isType("zonalResult"), "the zonal average ticked again", 2);
      state = await panel.drive([]);
      assert.strictEqual(state.linePlot?.checked, false, "Line plot unticked");
      assert.strictEqual(state.linePlot?.shown, false, "no cell's line under Zonal average");
    } finally {
      close();
    }
  });

  test("a cell's line canceled is not 'no line': the same cell's line stays, another cell's goes", async () => {
    const { panel, close } = await windPanel();
    const noLine = "No line through this cell.";
    try {
      // A line alone does not offer Cancel either, so contours are on and
      // asked for again beside it.
      let from = panel.sent.length;
      await panel.drive([{ id: "overlay-contours", checked: true }, { id: "line-toggle", checked: true }]);
      await panel.waitSent(isType("contourReady"), from, "the contours");
      from = panel.sent.length;
      await panel.probe(0.5, 0.5);
      await panel.waitSent(isType("lineResult"), from, "the line through the middle cell");
      let state = await panel.drive([]);
      assert.ok(state.linePlot?.shown, "the line is plotted");
      assert.ok(!state.text.includes(noLine), "a line was drawn");
      const caption = state.linePlot?.caption;

      // The same cell clicked again: a canceled redraw keeps its line (#1060).
      let interval = 1;
      const again = (fy: number, fx: number) => async () => {
        interval += 1;
        await panel.drive([{ id: "contour-interval", value: interval }]);
        await panel.probe(fy, fx);
      };
      await cancelDuring(panel, ["decodeLine", "projectContours"], again(0.5, 0.5), isType("lineResult"), "the same cell's line", 2, true);
      state = await panel.drive([]);
      assert.ok(!state.text.includes(noLine), "a cancel does not say the cell has no line");
      assert.ok(state.linePlot?.shown, "the line stays");
      assert.strictEqual(state.linePlot?.caption, caption, "the same line");
      assert.strictEqual(panel.sent.filter(isType("lineResult")).pop().canceled, true, "the line's answer says it was canceled");

      // Another cell: its readout is up, and the middle cell's line goes.
      await cancelDuring(panel, ["decodeLine", "projectContours"], again(0.2, 0.2), isType("lineResult"), "another cell's line", 2, true);
      state = await panel.drive([]);
      assert.ok(!state.text.includes(noLine), "a cancel does not say the cell has no line");
      assert.strictEqual(state.linePlot?.shown, false, "no line of the middle cell under the other cell's readout");

      // The next click draws it.
      from = panel.sent.length;
      await panel.probe(0.2, 0.2);
      await panel.waitSent((m: Msg) => isType("lineResult")(m) && m.result, from, "the other cell's line");
      state = await panel.drive([]);
      assert.ok(state.linePlot?.shown, "plotted");
      assert.strictEqual((await panel.controls())["line-axis"], "0", "along time");

      // Another axis for the same cell, canceled: the line along time goes.
      await cancelDuring(panel, ["decodeLine", "projectContours"], async () => {
        interval += 1;
        await panel.drive([{ id: "contour-interval", value: interval }, { id: "line-axis", value: "1" }]);
      }, isType("lineResult"), "the line along lat", 2, true);
      state = await panel.drive([]);
      assert.ok(!state.text.includes(noLine), "a cancel does not say the cell has no line");
      assert.strictEqual(state.linePlot?.shown, false, "no line along time under the axis picked");
    } finally {
      close();
    }
  });

  test("a map layer unticked while the others are asked for again, canceled, is not drawn", async () => {
    const { panel, close } = await windPanel();
    try {
      const from = panel.sent.length;
      await panel.drive([
        { id: "color-coastline", value: COAST_INK },
        { id: "width-coastline", value: 3 },
        { id: "overlay-coastlines", checked: true },
        { id: "overlay-graticule", checked: true },
      ]);
      const names = (m: Msg) => (m.layers || []).map((l: { name: string }) => l.name);
      await panel.waitSent(
        (m: Msg) => isType("overlayReady")(m) && names(m).includes("coastline") && names(m).includes("graticule"),
        from,
        "coastlines and graticule",
      );
      assert.ok((await panel.drive([])).coastlineInk > 0, "the coastlines are on screen");
      assert.ok(inked(await exportedPng(panel), COAST_INK) > 0, "Export PNG draws the coastlines");
      await cancelDuring(panel, ["projectOverlay"], async () => {
        await panel.drive([{ id: "overlay-coastlines", checked: false }]);
      }, isType("overlayError"), "the graticule alone");
      assert.strictEqual((await panel.drive([])).coastlineInk, 0, "no coastlines on screen");
      assert.strictEqual(inked(await exportedPng(panel), COAST_INK), 0, "Export PNG draws no coastlines");
    } finally {
      close();
    }
  });
});
