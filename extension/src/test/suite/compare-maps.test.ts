// Compare With… another open map (#1070).
//
// Owner decision on #1070 (2026-12-10): Compare With accepts any open
// Fieldglass map whose field is on the same grid, a map of another file
// included, side by side with the camera and the probe linked, or as a
// difference in the diverging colors of #1972. Fields on other grids are
// refused, saying why. Run the way a user does: the command through
// `vscode.commands`, its quick picks answered, on real pages.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import * as vscode from "vscode";

import { COMPARE_MODES, OWN_FIELDS } from "../../panel-commands";
import { FieldglassEditorProvider } from "../../provider";
import { classicNetcdf, isType, type Msg, openReal, provider, type RealPanel, waitUntil } from "./real-panel";

const NI = 4;
const NJ = 5;
/** Field A, cell `k` in file order. */
const A = (k: number) => 280 + k;
/** Field B: not a constant offset from A, so a value read at the wrong
 *  cell is a wrong value. */
const B = (k: number) => (k * k) % 7 + 0.5;

/** A classic NetCDF file of one variable `t` on `nj` latitudes from 10
 *  degrees north and 4 longitudes from 0, 10 degrees apart. */
function oneField(values: (k: number) => number, nj = NJ): Buffer {
  return classicNetcdf(
    [["lat", nj], ["lon", NI]],
    [
      { name: "lat", dims: ["lat"], attrs: { units: "degrees_north" }, values: Array.from({ length: nj }, (_, k) => 10 + 10 * k) },
      { name: "lon", dims: ["lon"], attrs: { units: "degrees_east" }, values: Array.from({ length: NI }, (_, k) => 10 * k) },
      { name: "t", dims: ["lat", "lon"], attrs: { units: "K" }, values: Array.from({ length: nj * NI }, (_, k) => values(k)) },
    ],
  );
}

const DRAWN = (m: Msg) => m && (m.type === "gridReady" || m.type === "gridError");

/** Run `body` with each quick pick answered by the next of `picks`, which
 *  is handed the items offered; every list offered is kept. */
async function picking<T>(
  picks: Array<(items: vscode.QuickPickItem[]) => vscode.QuickPickItem | undefined>,
  body: () => Thenable<T>,
): Promise<{ result: T; offered: vscode.QuickPickItem[][] }> {
  const w = vscode.window as unknown as Record<string, unknown>;
  const real = w.showQuickPick;
  const offered: vscode.QuickPickItem[][] = [];
  w.showQuickPick = async (items: readonly vscode.QuickPickItem[] | Thenable<readonly vscode.QuickPickItem[]>) => {
    const list = [...(await items)];
    offered.push(list);
    const next = picks.shift();
    return next ? next(list) : undefined;
  };
  try {
    return { result: await body(), offered };
  } finally {
    w.showQuickPick = real;
  }
}

/** Run `body` with the information messages it shows recorded, not shown. */
async function recordingInfo<T>(body: () => Thenable<T>): Promise<{ result: T; info: string[] }> {
  const w = vscode.window as unknown as Record<string, unknown>;
  const real = w.showInformationMessage;
  const info: string[] = [];
  w.showInformationMessage = (m: string) => (info.push(m), Promise.resolve(undefined));
  try {
    return { result: await body(), info };
  } finally {
    w.showInformationMessage = real;
  }
}

const byLabel = (label: string) => (items: vscode.QuickPickItem[]) => items.find((i) => i.label === label);
const mode = (m: "sideBySide" | "difference") => byLabel(COMPARE_MODES.find((x) => x.mode === m)!.label);

suite("Compare With… another open map (#1070)", function () {
  this.timeout(120_000);
  let dir: string;
  const open: RealPanel[] = [];
  /** The file name Compare With… names each map by. */
  const names = new Map<RealPanel, string>();
  const nameOf = (panel: RealPanel) => names.get(panel)!;

  suiteSetup(() => {
    dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1070-"));
  });
  teardown(() => {
    for (const p of open.splice(0)) p.dispose();
  });
  suiteTeardown(() => {
    fs.rmSync(dir, { recursive: true, force: true });
  });

  /** A map of a file holding `bytes`, as Open With opens it, with `t` drawn. */
  async function map(name: string, bytes: Buffer): Promise<RealPanel> {
    const file = path.join(dir, name);
    fs.writeFileSync(file, bytes);
    const p = await provider();
    const panel = await openReal(
      p,
      () => vscode.commands.executeCommand("vscode.openWith", vscode.Uri.file(file), FieldglassEditorProvider.viewType),
      "editor",
    );
    open.push(panel);
    names.set(panel, name);
    const first = await panel.waitSent(DRAWN, 0, `${name} answered`);
    if (first.type !== "gridReady") {
      const from = panel.sent.length;
      panel.takeFocus();
      await focused(panel);
      await picking([byLabel("t")], () => vscode.commands.executeCommand("fieldglass.renderVariable"));
      const drawn = await panel.waitSent(isType("gridReady"), from, `${name}: t drawn`);
      assert.strictEqual(drawn.type, "gridReady");
    }
    return panel;
  }

  /** Make `panel` the active map, as a click on its tab does, and wait
   *  for its page, loaded again if it was hidden, to be drawn. */
  async function focused(panel: RealPanel): Promise<vscode.WebviewPanel> {
    const p = await provider();
    panel.takeFocus();
    const active = await waitUntil(() => {
      const now = p.panelCommands.active();
      return now && now.title === panel.title() && now.active ? now : undefined;
    }, `${panel.title()} to be the active map`);
    await settled(panel);
    return active;
  }

  /** Wait until the page has asked for nothing for a moment, and the last
   *  render it asked for is drawn. */
  async function latestDrawn(panel: RealPanel, what: string): Promise<void> {
    await panel.pageTimer(300);
    const asked = [...panel.received].reverse().find((m) => isType("rerenderRequest")(m) || isType("ready")(m));
    assert.ok(asked, what);
    await waitUntil(() => (panel.sent.some((m) => DRAWN(m) && m.seq === asked.seq) ? true : undefined), what);
  }

  /** Wait for the answer to `panel`'s page's last load. */
  async function settled(panel: RealPanel): Promise<void> {
    await panel.drive([]);
    const ready = [...panel.received].reverse().find(isType("ready"));
    if (ready) await waitUntil(() => (panel.sent.some((m) => DRAWN(m) && m.seq === ready.seq) ? true : undefined), "the page drawn");
  }

  /** Run Compare With… on `from`, picking the map `to` and then `how`. */
  async function compare(from: RealPanel, to: RealPanel, how: "sideBySide" | "difference") {
    await focused(from);
    return recordingInfo(() =>
      picking([byLabel(nameOf(to)), mode(how)], () => vscode.commands.executeCommand<boolean>("fieldglass.compareWith")),
    ).then(({ result, info }) => ({ result: result.result, offered: result.offered, info }));
  }

  test("a difference with a map of another file on the same grid reads A − B at the cell clicked", async () => {
    const a = await map("a.nc", oneField(A));
    const b = await map("b.nc", oneField(B));
    const from = a.sent.length;
    const asked = await compare(a, b, "difference");
    assert.deepStrictEqual(asked.info, []);
    assert.strictEqual(asked.result, true);
    const list = asked.offered[0];
    assert.ok(list.some((i) => i.label === OWN_FIELDS), "the page's own Compare is still offered");
    const entry = list.find((i) => i.label === nameOf(b))!;
    assert.strictEqual(entry.detail, "On the same grid");

    const diff = await a.waitSent((m) => isType("gridReady")(m) && !!m.compare, from, "the difference drawn");
    assert.strictEqual(typeof diff.compare.view, "string");
    assert.strictEqual(diff.compare.op, "a_minus_b");
    assert.ok(!("fileB" in diff.compare), "no handle crosses to the page");
    assert.ok(diff.compare.caption.endsWith(nameOf(b)), diff.compare.caption);
    // The diverging colors a difference takes (#1972).
    assert.strictEqual(diff.options.colormap, "balance");
    assert.strictEqual(diff.paletteNote, "diverging, centered on 0: difference");

    // The value under a click, against the two files' own values there.
    for (const [fy, fx] of [[0.5, 0.5], [0.1, 0.9], [0.9, 0.1]]) {
      const sent = a.sent.length;
      await a.probe(fy, fx);
      const probed = await a.waitSent(isType("probeResult"), sent, "the probe");
      const r = probed.result;
      assert.ok(r, "a value");
      const k = r.gridJ * NI + r.gridI;
      assert.strictEqual(r.value, A(k) - B(k), `cell ${r.gridI},${r.gridJ}`);
    }

    // B drawn again on another field is followed; B closed ends it.
    const ended = a.sent.length;
    b.dispose();
    const back = await a.waitSent((m) => isType("gridReady")(m) && m.compare === null, ended, "A's own field again");
    assert.strictEqual(back.options.colormap, undefined, "the registry's default again");
    assert.ok(a.sent.slice(ended).some(isType("compareEnded")));
  });

  test("a map on another grid is offered with why not, and refused saying so", async () => {
    const a = await map("a2.nc", oneField(A));
    const c = await map("c.nc", oneField(A, NJ + 1));
    const from = a.sent.length;
    const asked = await compare(a, c, "difference");
    assert.strictEqual(asked.result, false);
    const entry = asked.offered[0].find((i) => i.label === nameOf(c))!;
    assert.strictEqual(
      entry.detail,
      "The two fields are on different grids and cannot be combined: their raster shape differs (A: 4x5, B: 4x6).",
    );
    assert.deepStrictEqual(asked.info, [`Fieldglass: ${nameOf(c)} can't be compared with this map: ${entry.detail}`]);
    // Nothing was asked of the page.
    assert.ok(!a.sent.slice(from).some((m) => isType("compareWith")(m)));
  });

  test("side by side, a zoom, a projection and a click on one map are made on the other", async () => {
    const a = await map("a3.nc", oneField(A));
    const b = await map("b3.nc", oneField(B));
    const asked = await compare(a, b, "sideBySide");
    assert.strictEqual(asked.result, true);
    // B moved beside A, and its page loaded again there.
    await settled(b);

    // A projection picked on A.
    let fromB = b.received.length;
    const drawnA = a.sent.length;
    const drawnB = b.sent.length;
    await a.drive([{ id: "picker-projection", value: "equirectangular" }]);
    const projected = await waitUntil(
      () => b.received.slice(fromB).find((m) => isType("rerenderRequest")(m) && m.projection === "equirectangular"),
      "B asked for the projection A was drawn in",
    );
    assert.ok(projected);
    const onEquirect = (m: Msg) => isType("gridReady")(m) && m.options?.projection === "equirectangular";
    await a.waitSent(onEquirect, drawnA, "A drawn on Equirectangular");
    await b.waitSent(onEquirect, drawnB, "B drawn on Equirectangular");

    // A zoom on A: B asks for the window A asked for.
    fromB = b.received.length;
    const fromA = a.received.length;
    await a.wheel([0.4, 0.6], -400);
    const zoomed = await waitUntil(
      () => [...a.received.slice(fromA)].reverse().find((m) => isType("rerenderRequest")(m) && m.boundsLatMin !== undefined),
      "A's zoom",
    );
    const window = (m: Msg) => [m.boundsLatMin, m.boundsLatMax, m.boundsLonMin, m.boundsLonMax];
    const followed = await waitUntil(
      () => b.received.slice(fromB).find((m) => isType("rerenderRequest")(m) && m.boundsLatMin !== undefined),
      "B's window",
    );
    window(zoomed).forEach((v, i) => assert.ok(Math.abs(v - window(followed)[i]) < 1e-6, `edge ${i}: ${v} against ${window(followed)[i]}`));

    // A click on A reads B at the same cell, once both show the zoom.
    await latestDrawn(a, "A zoomed");
    await latestDrawn(b, "B zoomed");
    const sentA = a.sent.length;
    const sentB = b.sent.length;
    await a.probe(0.3, 0.7);
    const readA = (await a.waitSent(isType("probeResult"), sentA, "A's probe")).result;
    const readB = (await b.waitSent(isType("probeResult"), sentB, "B's probe")).result;
    assert.ok(readA && readB);
    assert.deepStrictEqual([readB.gridI, readB.gridJ], [readA.gridI, readA.gridJ], "the same cell");
    const k = readA.gridJ * NI + readA.gridI;
    assert.strictEqual(readA.value, A(k));
    assert.strictEqual(readB.value, B(k));
    // B's own click is not passed back to A as one of A's.
    assert.ok(!a.received.slice(0).some((m) => isType("probeRequest")(m) && m.linked === true));
  });

  test("a map moved beside another takes its projection, though its page was loading again when told", async () => {
    const a = await map("a4.nc", oneField(A));
    const b = await map("b4.nc", oneField(B));
    await focused(a);
    const drawnA = a.sent.length;
    await a.drive([{ id: "picker-projection", value: "equirectangular" }]);
    await a.waitSent((m) => isType("gridReady")(m) && m.options?.projection === "equirectangular", drawnA, "A on Equirectangular");
    // B is behind A in A's column: moved beside, its page loads again, and
    // the camera passed at once reaches a page not yet listening.
    const sentB = b.sent.length;
    const asked = await compare(a, b, "sideBySide");
    assert.strictEqual(asked.result, true);
    const drawn = await b.waitSent(
      (m) => isType("gridReady")(m) && m.options?.projection === "equirectangular",
      sentB,
      "B drawn on A's projection",
    );
    assert.ok(drawn);
  });
});
