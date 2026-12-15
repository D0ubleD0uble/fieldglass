// The render panel's requests and the answers it waits for (#1810).
//
// Every request the page sends carries an id, which the host echoes, and the
// page takes only the answer to its latest request of each kind
// (`webview/render-panel/channels.ts`). These tests hold answers back and
// deliver them out of turn, through the real panel:
//
// - Playback paces on the answer to the frame it asked for.
// - Export PNG waits for the lines on their way, and only for the latest.
// - A tab switch loads the page again from its HTML, and the host still posts
//   the answers to what the page before it asked. The new page counted its
//   ids from 1, as the old one did, so an old answer could carry the id of
//   one of the new page's requests and be taken as its answer. Each page now
//   starts its ids at a random point.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import * as vscode from "vscode";

import { loadNative } from "../../native";
import {
  answerToRender,
  classicNetcdf,
  extensionPath,
  isType,
  type Mark,
  marked,
  type Msg,
  openEditor,
  openReal,
  provider,
  type RealPanel,
  waitUntil,
} from "./real-panel";

const FIXTURES = path.join(extensionPath(), "src", "test", "fixtures");
const GRIB = path.join(FIXTURES, "regular_latlon_surface.grib2");

/** `variable` of `file` in a real slice panel, once its first render has
 *  landed. */
async function slicePanel(file: string, variable: string): Promise<{ panel: RealPanel; close: () => void }> {
  const p = await provider();
  const native = loadNative();
  assert.ok(native, "native binding required");
  const found = native.open(fs.readFileSync(file)).variables().find((v) => v.name === variable);
  assert.ok(found, `${path.basename(file)} has ${variable}`);
  const editor = await openEditor(p, file);
  const panel = await openReal(p, () => editor.send({ type: "renderVariable", variableIndex: found.index }));
  await panel.waitSent(isType("gridReady"), 0, "the first render");
  return {
    panel,
    close: () => {
      panel.dispose();
      editor.close();
    },
  };
}

/** A classic NetCDF file of `air(time, lat, lon)` with four steps. */
function stepsFile(): Buffer {
  const steps: Array<[number, number]> = [[250, 261], [240, 275], [230, 290], [220, 300]];
  return classicNetcdf(
    [["time", steps.length], ["lat", 3], ["lon", 4]],
    [
      { name: "time", dims: ["time"], attrs: { units: "hours since 2024-01-01 00:00:00" }, values: steps.map((_, t) => 6 * t) },
      { name: "lat", dims: ["lat"], attrs: { units: "degrees_north" }, values: [-10, 0, 10] },
      { name: "lon", dims: ["lon"], attrs: { units: "degrees_east" }, values: [0, 90, 180, 270] },
      {
        name: "air",
        dims: ["time", "lat", "lon"],
        attrs: { units: "K" },
        values: steps.flatMap(([lo, hi]) => Array.from({ length: 12 }, (_, k) => lo + ((hi - lo) * k) / 11)),
      },
    ],
  );
}

const rerenders = (panel: RealPanel, from: number) => panel.received.slice(from).filter(isType("rerenderRequest"));

/** Wait until the page loaded again has its answers: the ready's, and the
 *  controls' render that follows a kept picture's (#1427), if it asks one. */
async function settled(panel: RealPanel, from: Mark, what: string): Promise<void> {
  for (;;) {
    await answerToRender(panel, from, what);
    const asked = panel.received.length;
    await panel.pageTimer(300);
    if (!panel.received.slice(asked).some((m: Msg) => m.type === "ready" || m.type === "rerenderRequest")) return;
  }
}

suite("The render panel takes only the answer to its latest request (#1810)", function () {
  this.timeout(120_000);

  test("playback steps on its own frame's answer, not on one the page before a tab switch asked for", async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-channels-"));
    const file = path.join(dir, "steps.nc");
    fs.writeFileSync(file, stepsFile());
    const { panel, close } = await slicePanel(file, "air");
    let holding = true;
    // The old page's answers, posted again below, pass.
    const gate = panel.hold((m: Msg) => holding && m.type === "gridReady" && !m.late);
    try {
      await panel.drive([{ id: "anim-speed", value: "10" }]);
      // The page asks for two renders and a frame of playback, whose answers
      // are all still on their way when the tab is switched. Playback ends
      // with the page.
      let from = panel.received.length;
      const asks: Array<[string, object]> = [
        ["Flip Y", { id: "flip-y", checked: true }],
        ["Flip Y undone", { id: "flip-y", checked: false }],
        ["the first page's frame", { id: "anim-play", click: true }],
      ];
      for (const [what, action] of asks) {
        const before = rerenders(panel, from).length;
        // eslint-disable-next-line @typescript-eslint/no-explicit-any
        await panel.drive([action as any]);
        const asked = await waitUntil(() => rerenders(panel, from)[before], `${what}, asked`);
        await waitUntil(() => gate.held.find((m: Msg) => m.seq === asked.seq), `${what}, answered and held back`);
      }
      const oldAnswers = gate.held.splice(0);
      holding = false;
      const reload = marked(panel);
      await panel.hideShow();
      await settled(panel, reload, "the render of the page loaded again");
      // Playback on the page loaded again: its frame is held back.
      holding = true;
      from = panel.received.length;
      await panel.drive([{ id: "anim-play", click: true }]);
      const frame = await waitUntil(() => rerenders(panel, from)[0], "the frame asked for after the tab switch");
      await waitUntil(() => gate.held.find((m: Msg) => m.seq === frame.seq), "that frame, held back");
      // The old page's answers land now. None is this page's frame.
      for (const old of oldAnswers) await panel.post({ ...old, late: true });
      await panel.pageTimer(700);
      assert.strictEqual(rerenders(panel, from).length, 1, "no step is asked for until the page's own frame lands");
      holding = false;
      await gate.release();
      await waitUntil(
        () => (rerenders(panel, from).length >= 2 ? true : undefined),
        "the next step, once the page's own frame landed",
      );
    } finally {
      holding = false;
      await gate.release();
      await panel.drive([{ id: "anim-play", click: true }]);
      close();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a probe answer the page before a tab switch asked for is not shown on the page after it", async () => {
    const { panel, close } = await slicePanel(path.join(FIXTURES, "netcdf4_dimscale.nc"), "temperature");
    const held = panel.hold((m: Msg) => m.type === "probeResult");
    try {
      await panel.probe();
      await waitUntil(() => (held.held.length === 1 ? true : undefined), "the probe answer, held back");
      assert.ok(held.held[0].result, "the click landed on the grid");
      let from = marked(panel);
      await panel.hideShow();
      await settled(panel, from, "the render of the page loaded again");
      // A new picture on the page loaded again, as the page before it drew
      // one before its click.
      from = marked(panel);
      await panel.drive([{ id: "flip-y", checked: true }]);
      const flipped = await answerToRender(panel, from, "the flipped render");
      assert.strictEqual(flipped.type, "gridReady");
      await held.deliver(() => true);
      const state = await panel.drive([]);
      assert.strictEqual(state.probe, "", "the readout is not filled by a click the page never had");
    } finally {
      await held.release();
      close();
    }
  });

  test("Export PNG waits for the contours last asked for, not for an older answer", async () => {
    const p = await provider();
    const editor = await openEditor(p, GRIB);
    const panel = await openReal(p, () => editor.send({ type: "decodeGrid", messageIndex: 0 }));
    const savedDialog = vscode.window.showSaveDialog;
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    (vscode.window as any).showSaveDialog = () => Promise.resolve(undefined);
    const held = panel.hold((m: Msg) => m.type === "contourReady");
    try {
      await panel.waitSent(isType("gridReady"), 0, "the first render");
      await panel.drive([{ id: "overlay-contours", checked: true }]);
      await waitUntil(() => held.held[0], "the first contours, held back");
      await held.deliver(() => true);
      // Two intervals asked for in turn. The first answer is drawn before
      // the second request, so the host answers both.
      const asked = panel.received.length;
      await panel.drive([{ id: "contour-interval", value: 5 }]);
      const older = await waitUntil(() => held.held[0], "the 5-unit contours, held back");
      await panel.drive([{ id: "contour-interval", value: 10 }]);
      const newer = await waitUntil(() => held.held[1], "the 10-unit contours, held back");
      const requests = panel.received.slice(asked).filter(isType("contourRequest"));
      assert.deepStrictEqual(
        [older.seq, newer.seq],
        requests.map((m: Msg) => m.seq),
        "one answer to each request",
      );

      const from = panel.received.length;
      const sentFrom = panel.sent.length;
      let state = await panel.drive([{ id: "export-png", click: true }]);
      assert.match(state.exportStatus, /^Waiting for the picture to finish drawing/, "the export waits for the contours");
      assert.strictEqual(state.busy?.text, "Drawing lines…", "and the busy line says so");

      await held.deliver((m) => m === older);
      await panel.pageTimer(300);
      state = await panel.drive([]);
      assert.ok(!panel.received.slice(from).some(isType("exportPng")), "the older contours do not end the wait");
      assert.match(state.exportStatus, /^Waiting for the picture/);

      await held.deliver((m) => m === newer);
      await waitUntil(() => panel.received.slice(from).find(isType("exportPng")), "the PNG, once the latest contours landed");
      await panel.waitSent(isType("exportPngDone"), sentFrom, "the PNG export's outcome");
      state = await panel.drive([]);
      assert.strictEqual(state.busy?.shown, false, "nothing is left drawing");
    } finally {
      vscode.window.showSaveDialog = savedDialog;
      await held.release();
      panel.dispose();
      editor.close();
    }
  });

  test("a line still on its way when a new picture is drawn is not plotted (#172)", async () => {
    const { panel, close } = await slicePanel(path.join(FIXTURES, "netcdf4_dimscale.nc"), "temperature");
    const held = panel.hold((m: Msg) => m.type === "lineResult");
    try {
      await panel.drive([{ id: "line-toggle", checked: true }]);
      await panel.probe();
      await waitUntil(() => held.held[0], "the line through the clicked cell, held back");
      const from = marked(panel);
      await panel.drive([{ id: "flip-y", checked: true }]);
      const flipped = await answerToRender(panel, from, "the flipped render");
      assert.strictEqual(flipped.type, "gridReady");
      await held.deliver(() => true);
      const state = await panel.drive([]);
      assert.strictEqual(state.linePlot?.shown, false, "the old picture's line is not plotted over the new one");
      assert.strictEqual(state.probe, "", "nor its cell read out");
    } finally {
      await held.release();
      close();
    }
  });

  test("an answer the host sends with no id ends the wait for the render", async () => {
    // The host answers on its own, with no id, when it refuses or moves the
    // panel to another file (`refuse` and `adopt` in provider.ts): that is
    // the answer to the render last asked for.
    const p = await provider();
    const editor = await openEditor(p, GRIB);
    const panel = await openReal(p, () => editor.send({ type: "decodeGrid", messageIndex: 0 }));
    let holding = false;
    const held = panel.hold((m: Msg) => holding && m.type === "gridReady");
    try {
      await panel.waitSent(isType("gridReady"), 0, "the first render");
      holding = true;
      const asked = panel.received.length;
      await panel.drive([{ id: "flip-y", checked: true }]);
      const render = await waitUntil(() => rerenders(panel, asked)[0], "the flipped render, asked");
      await waitUntil(() => held.held.find((m: Msg) => m.seq === render.seq), "its answer, held back");
      let state = await panel.drive([{ id: "export-png", click: true }]);
      assert.match(state.exportStatus, /^Waiting for the picture to finish drawing/, "the export waits for the render");

      await panel.post({ type: "gridError", messageIndex: 0, error: "the host refused on its own" });
      state = await panel.drive([]);
      assert.strictEqual(
        state.exportStatus,
        "Export failed: the last render failed or was canceled; see the status line.",
        "the export stops waiting and reads the refusal",
      );
      assert.strictEqual(state.busy?.shown, false, "and nothing is left drawing");
    } finally {
      holding = false;
      await held.release();
      panel.dispose();
      editor.close();
    }
  });
});
