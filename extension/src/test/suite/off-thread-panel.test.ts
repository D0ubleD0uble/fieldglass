// A render that takes seconds holds up nothing else in the window (#1060,
// #1527).
//
// Every napi call ran on the extension host's thread, which every extension
// in the window shares, so a slow render froze them all until it ended, and
// nothing could stop it. The long calls now run as napi AsyncTasks on a libuv
// pool thread (off-thread.ts): the host goes on answering while one runs, the
// panel says it is drawing and offers Cancel, Cancel stops the render at its
// next row, and a render that a newer one replaced is never answered.
//
// Driven through the real panel and the real addon, on a real file: the
// National Blend of Models field, whose Mollweide map takes about a second.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import * as vscode from "vscode";

import { loadNative } from "../../native";
import { afterDelayCancellable, type FieldglassEditorProvider, resolveRerenderOptions } from "../../provider";
import { AsyncOffThread, CanceledError, isCanceled } from "../../off-thread";
import { CANCELING_REASON } from "../../render-panel";
import { extensionPath, type Msg, openEditor, openReal, pageNumberOf, provider, type RealPanel, waitUntil } from "./real-panel";

const NBM = () => path.join(extensionPath(), "..", "crates", "fieldglass", "tests", "fixtures", "nbm_core_co_apcp.grib2");

/** The slow request: the whole field reprojected onto a world map. */
const SLOW = { projection: "mollweide", resampling: "bilinear", orientation: "north_up" };
const QUICK = { projection: "source", resampling: "nearest", orientation: "north_up" };

async function nbmPanel(): Promise<{ panel: RealPanel; close: () => void }> {
  const p = await provider();
  const editor = await openEditor(p, NBM());
  const panel = await openReal(p, () => editor.send({ type: "decodeGrid", messageIndex: 0 }));
  await panel.waitSent((m: Msg) => m.type === "gridReady", 0, "the first render");
  return {
    panel,
    close: () => {
      panel.dispose();
      editor.close();
    },
  };
}

/** Ask for a render as the page does, numbered `seq`. */
async function askRender(panel: RealPanel, seq: number, options: object): Promise<void> {
  await panel.sendAsPage({ type: "rerenderRequest", page: pageNumberOf(panel.html()), seq, ...options });
}

const answering = (seq: number) => (m: Msg) => (m.type === "gridReady" || m.type === "gridError") && m.seq === seq;

/** Hold every call to `p`'s drawing thread until `release`, as a machine too
 *  slow to answer before Cancel would. A held call whose signal aborts
 *  rejects with its reason at once, as `OffThread.run` promises; released,
 *  the calls still held go on to the drawing thread. */
function holdDrawing(p: FieldglassEditorProvider): { held(): number; release(): void } {
  const offThread = p.offThread;
  const run = offThread.run;
  let release!: () => void;
  const released = new Promise<void>((resolve) => (release = resolve));
  let held = 0;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  (offThread as any).run = async (...call: Parameters<typeof run>) => {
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

/** The longest the host's thread went without running a 10 ms timer while
 *  `during` ran, and how long `during` took. */
async function hostGaps(during: () => Promise<void>): Promise<{ longestGapMs: number; tookMs: number }> {
  let last = performance.now();
  let longestGapMs = 0;
  const timer = setInterval(() => {
    const now = performance.now();
    longestGapMs = Math.max(longestGapMs, now - last);
    last = now;
  }, 10);
  const start = performance.now();
  try {
    await during();
  } finally {
    clearInterval(timer);
  }
  return { longestGapMs, tookMs: performance.now() - start };
}

suite("A slow render holds up nothing, and Cancel stops it (#1060)", function () {
  this.timeout(120_000);

  test("the host's thread keeps running while a render takes a second", async () => {
    const { panel, close } = await nbmPanel();
    try {
      const from = panel.sent.length;
      const { longestGapMs, tookMs } = await hostGaps(async () => {
        await askRender(panel, 500, SLOW);
        await panel.waitSent(answering(500), from, "the slow render");
      });
      // Measured for the PR: before #1060 the gap was the whole render.
      console.log(`[#1527] slow render took ${tookMs.toFixed(0)} ms; longest host gap ${longestGapMs.toFixed(0)} ms`);
      const reply = panel.sent.slice(from).find(answering(500));
      assert.strictEqual(reply.type, "gridReady", "the slow render was drawn");
      assert.ok(tookMs > 400, `the render is slow enough to show a freeze (${tookMs.toFixed(0)} ms)`);
      assert.ok(
        longestGapMs < Math.min(250, tookMs / 2),
        `the host's thread was held ${longestGapMs.toFixed(0)} ms of a ${tookMs.toFixed(0)} ms render`,
      );
    } finally {
      close();
    }
  });

  test("the page says it is drawing and offers Cancel, which ends the render; the panel draws again after", async () => {
    const { panel, close } = await nbmPanel();
    try {
      const from = panel.sent.length;
      // Through the page's own controls, so the busy line is the page's.
      const asked = performance.now();
      await panel.drive([{ id: "picker-projection", value: "mollweide" }]);
      const during = await panel.drive([]);
      const reported = performance.now() - asked;
      assert.ok(during.busy, "the page has a busy line");
      assert.strictEqual(during.busy.shown, true, "it is up while the render runs");
      assert.strictEqual(during.busy.text, "Drawing…");
      assert.strictEqual(during.busy.cancelEnabled, true, "and Cancel can be pressed");
      console.log(`[#1060] busy line read back ${reported.toFixed(0)} ms after the request`);
      // On screen, not only unhidden: it waits out a short delay from the
      // moment the request goes out, under the 100 ms the issue allows, and
      // is visible once that has passed.
      assert.ok(
        during.busy.showDelayMs !== null && during.busy.showDelayMs < 100,
        `shown ${during.busy.showDelayMs} ms after the request`,
      );
      let up: (typeof during)["busy"] = during.busy;
      for (let i = 0; i < 50 && up && !up.showDone; i++) up = (await panel.drive([])).busy;
      assert.ok(up?.showDone, "the busy line's show delay passed while the render ran");
      assert.strictEqual(up.visibility, "visible", "the busy line is visible once its delay has passed");

      const pressed = performance.now();
      const canceling = await panel.drive([{ id: "cancel-work", click: true }]);
      // Pressed, Cancel is disabled and says why, and the line says it is
      // canceling (#1058).
      assert.strictEqual(canceling.busy?.text, "Canceling…", "the busy line says it is canceling");
      assert.deepStrictEqual(
        canceling.disabledControls.find((c) => c.id === "cancel-work"),
        { id: "cancel-work", shown: true, title: CANCELING_REASON, labelTitle: null, description: CANCELING_REASON },
        "Cancel, pressed, says why it is disabled",
      );
      const answer = await panel.waitSent(
        (m: Msg) => m.type === "gridError" || m.type === "gridReady",
        from,
        "the canceled render's answer",
      );
      const canceledInMs = performance.now() - pressed;
      console.log(`[#1060] canceled render answered ${canceledInMs.toFixed(0)} ms after Cancel`);
      assert.strictEqual(answer.type, "gridError", "the render was not drawn");
      assert.strictEqual(answer.canceled, true, "it says it was canceled");
      // At once, not when the render would have ended (about a second).
      assert.ok(canceledInMs < 400, `answered ${canceledInMs.toFixed(0)} ms after Cancel`);
      // And the native work stops at its next row, not at the render's end.
      const offThread = (await provider()).offThread as AsyncOffThread<never>;
      await waitUntil(() => (offThread.busy ? undefined : true), "the canceled work to stop");
      const stoppedInMs = performance.now() - pressed;
      console.log(`[#1527] canceled render's native work stopped ${stoppedInMs.toFixed(0)} ms after Cancel`);
      assert.ok(stoppedInMs < 400, `the work stopped ${stoppedInMs.toFixed(0)} ms after Cancel`);
      const after = await panel.drive([]);
      assert.strictEqual(after.busy?.shown, false, "the busy line is gone");
      assert.deepStrictEqual(
        after.disabledControls.find((c) => c.id === "cancel-work"),
        { id: "cancel-work", shown: false, title: "", labelTitle: null, description: null },
        "with the line gone, Cancel's reason goes",
      );
      // And the cancel is over: the next line will not say Canceling.
      assert.notStrictEqual(after.busy?.text, "Canceling…", "the canceling state ends with the line");
      assert.match(after.status, /^Canceled\./, "the status line says it was canceled");

      // The panel recovers: the next render is drawn.
      const again = panel.sent.length;
      await askRender(panel, 601, QUICK);
      const next = await panel.waitSent(answering(601), again, "the render after the cancel");
      assert.strictEqual(next.type, "gridReady", "drawn after the cancel");
    } finally {
      close();
    }
  });

  test("a render a newer one replaced is never answered", async () => {
    const { panel, close } = await nbmPanel();
    try {
      const from = panel.sent.length;
      await askRender(panel, 700, SLOW);
      await askRender(panel, 701, QUICK);
      const newer = await panel.waitSent(answering(701), from, "the newer render");
      assert.strictEqual(newer.type, "gridReady");
      // Long enough for the replaced render to have ended on its thread.
      await new Promise((r) => setTimeout(r, 2_000));
      assert.deepStrictEqual(
        panel.sent.slice(from).filter(answering(700)),
        [],
        "the replaced render's answer was dropped",
      );
    } finally {
      close();
    }
  });

  test("a canceled contour request is not shown as a failure", async () => {
    const { panel, close } = await nbmPanel();
    const native = loadNative();
    assert.ok(native, "native binding required");
    /** Another color map than the one picked: a render that moves nothing
     *  the contours depend on, and as slow as any on this map. */
    const recolor = async () => {
      const current = (await panel.controls())["picker-colormap"];
      const other = native.colormaps().find((c) => c.name !== current);
      assert.ok(other, "a second color map to choose");
      await panel.drive([{ id: "picker-colormap", value: other.name }]);
    };
    const contourAnswer = (m: Msg) => m.type === "contourReady" || m.type === "contourError";
    try {
      // Drawn on a world map, with its contours.
      let from = panel.sent.length;
      await panel.drive([{ id: "picker-projection", value: "mollweide" }]);
      await panel.waitSent((m: Msg) => m.type === "gridReady", from, "the Mollweide map");
      from = panel.sent.length;
      await panel.drive([{ id: "overlay-contours", checked: true }]);
      await panel.waitSent(contourAnswer, from, "the first contours");
      from = panel.sent.length;
      // A render, and the contours asked for again behind it: both are held
      // off the drawing thread until Cancel is pressed, so neither can end
      // first however fast the machine.
      const asked = panel.received.length;
      const hold = holdDrawing(await provider());
      let contour: Msg;
      try {
        await recolor();
        await panel.drive([{ id: "overlay-contours", checked: false }, { id: "overlay-contours", checked: true }]);
        await waitUntil(
          () => (hold.held() >= 2 ? true : undefined),
          `the render and the contours held (asked: ${panel.received.slice(asked).map((m) => m.type)})`,
        );
        await panel.drive([{ id: "cancel-work", click: true }]);
        contour = await panel.waitSent(contourAnswer, from, "the canceled contours' answer");
      } finally {
        hold.release();
      }
      assert.strictEqual(contour.type, "contourError");
      assert.strictEqual(contour.canceled, true, "it says it was canceled");
      const after = await panel.drive([]);
      assert.ok(!/^Contours:/.test(after.contourStatus), `no contour error is shown: "${after.contourStatus}"`);
      assert.notStrictEqual(after.contourKey, "No contours drawn", "the key does not say none were drawn");

      // The next render asks for the contours again, though it moves nothing
      // they depend on (a color map only): the canceled ones were never drawn.
      const again = panel.sent.length;
      await recolor();
      const redrawn = await panel.waitSent(contourAnswer, again, "the contours asked for again after the cancel");
      assert.strictEqual(redrawn.type, "contourReady", "the contours are drawn again");
    } finally {
      close();
    }
  });

  test("a render still running when its file changes does not rename the panel, before or after a pick", async () => {
    const p = await provider();
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1060-"));
    const file = path.join(dir, "changing.grib2");
    fs.copyFileSync(NBM(), file);
    let editor = await openEditor(p, file);
    const panel = await openReal(p, () => editor.send({ type: "decodeGrid", messageIndex: 0 }));
    try {
      await panel.waitSent((m: Msg) => m.type === "gridReady", 0, "the first render");
      const before = panel.title();
      // The slowest render (Robinson, about 1.8 s), then the file changes
      // under it to one without its message.
      await askRender(panel, 900, { ...SLOW, projection: "robinson" });
      editor.close();
      fs.copyFileSync(
        path.join(extensionPath(), "src", "test", "fixtures", "regular_latlon_surface.grib2"),
        file,
      );
      editor = await openEditor(p, file);
      // The next request finds the message gone and offers the new file's.
      let from = panel.sent.length;
      await askRender(panel, 901, QUICK);
      const refused = await panel.waitSent(answering(901), from, "the refusal after the change");
      assert.ok(refused.pickMessages, "the new file's messages are offered");
      const picking = panel.title();
      assert.match(picking, /^pick a message/, "the tab asks for a pick");
      // Long enough for the old render to have ended on its thread: it does
      // not name the panel after the message that is gone.
      await new Promise((r) => setTimeout(r, 2_500));
      assert.strictEqual(panel.title(), picking, "the old render did not rename the panel while it waits on a pick");
      // A pick names the panel after the picked message.
      from = panel.sent.length;
      await panel.sendAsPage({ type: "pickMessage", page: pageNumberOf(panel.html()), messageIndex: 0 });
      const picked = panel.title();
      assert.notStrictEqual(picked, before, "the pick renamed the panel");
      await new Promise((r) => setTimeout(r, 500));
      assert.strictEqual(panel.title(), picked, "nothing asked before the pick named the panel again");
      assert.deepStrictEqual(panel.sent.filter(answering(900)), [], "the old render was never answered");
    } finally {
      panel.dispose();
      editor.close();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a render of a hidden panel shows a status-bar spinner until it ends", async () => {
    const { panel, close } = await nbmPanel();
    const shown = vscode.window.withProgress;
    const spun: Array<{ location: unknown; ended: boolean }> = [];
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    (vscode.window as any).withProgress = (options: vscode.ProgressOptions, task: (...a: unknown[]) => Promise<unknown>) => {
      const entry = { location: options.location, ended: false };
      spun.push(entry);
      const running = task({ report: () => undefined }, new vscode.CancellationTokenSource().token);
      void running.then(() => (entry.ended = true));
      return running;
    };
    let doc: vscode.TextDocument | undefined;
    try {
      const from = panel.sent.length;
      await askRender(panel, 800, SLOW);
      doc = await vscode.workspace.openTextDocument({ content: "" });
      // Over the panel, in its column (the active one), so the panel is hidden.
      await vscode.window.showTextDocument(doc, { viewColumn: vscode.ViewColumn.Active, preview: false });
      await waitUntil(() => (spun.length > 0 ? true : undefined), "the status-bar spinner");
      assert.strictEqual(spun[0].location, vscode.ProgressLocation.Window, "in the status bar, not a notification");
      await waitUntil(() => (panel.sent.slice(from).some(answering(800)) ? true : undefined), "the hidden render");
      await waitUntil(() => (spun[0].ended ? true : undefined), "the spinner to end with it");
    } finally {
      vscode.window.withProgress = shown;
      if (doc) {
        for (const group of vscode.window.tabGroups.all) {
          for (const tab of group.tabs) {
            if (tab.input instanceof vscode.TabInputText && tab.input.uri.toString() === doc.uri.toString()) {
              await vscode.window.tabGroups.close(tab, true);
            }
          }
        }
      }
      close();
    }
  });
});

suite("An addon error from the drawing thread is the one the host's thread gets (#1060, #1072, #1527)", () => {
  test("name, message, code, location, detail, help, rangeRefusal and cause all cross", async () => {
    const native = loadNative();
    assert.ok(native, "native binding required");
    // As in structured-errors.test.ts: two copies of a simple-packing
    // message, the second stating 32 bits per value (§5 octet 20), so its §7
    // is too short and decoding it fails with a place and a cause.
    const one = fs.readFileSync(path.join(extensionPath(), "src", "test", "fixtures", "regular_latlon_surface.grib2"));
    const two = new Uint8Array(one.length * 2);
    two.set(one, 0);
    two.set(one, one.length);
    const view = new DataView(two.buffer);
    let drs: number | undefined;
    for (let at = one.length + 16; at < two.length - 4; at += view.getUint32(at)) {
      if (two[at + 4] === 5) drs = at;
    }
    assert.ok(drs !== undefined, "the second message has a §5");
    two[drs + 19] = 32;

    const p = await provider();
    const handle = native.open(two);
    p.offThread.register(handle, { bytes: two });
    const options = resolveRerenderOptions({});
    try {
      const caught = async (call: () => unknown) => {
        try {
          await call();
        } catch (e) {
          return e as Error & Record<string, unknown>;
        }
        assert.fail("the render of message 1 throws");
      };
      const here = await caught(() => handle.renderGrid(1, options));
      const there = await caught(() => p.offThread.run(handle, "renderGrid", [1, options]));
      assert.strictEqual(here.name, "FieldglassError", "the addon's error, on the host's thread");
      assert.strictEqual(here.code, "decode");
      assert.ok(there instanceof Error, "an Error from the drawing thread");
      for (const key of ["name", "message", "code", "location", "detail", "help", "rangeRefusal"]) {
        assert.deepStrictEqual(there[key], here[key], key);
      }
      assert.ok(here.cause instanceof Error && there.cause instanceof Error, "the cause is an Error on both");
      assert.strictEqual((there.cause as Error).message, (here.cause as Error).message, "cause.message");
      assert.deepStrictEqual(Object.keys(there).sort(), Object.keys(here).sort(), "the same own keys");
    } finally {
      p.offThread.forget(handle);
      handle.close();
    }
  });
});

suite("runOffThread on the real addon (#1527)", () => {
  type Grid = { width: number; height: number; rgba: Uint8Array };
  const coded = (code: string) => (e: unknown) => (e as { code?: unknown }).code === code;

  for (const how of ["close()", "[Symbol.dispose]()"] as const) {
    test(`${how} while a call runs works; the call settles, and later calls refuse`, async () => {
      const native = loadNative();
      assert.ok(native, "native binding required");
      const handle = native.open(fs.readFileSync(NBM()));
      const dispose = (handle as unknown as Record<symbol, (() => void) | undefined>)[Symbol.dispose];
      if (how === "[Symbol.dispose]()" && dispose === undefined) {
        handle.close();
        return; // a runtime with no `Symbol.dispose`: `close()` covers it
      }
      const running = handle.runOffThread("renderGrid", [0, SLOW]);
      // napi-rs holds a borrow of the handle until the call settles, so a
      // `&mut self` close threw here, and the handle waited for the GC.
      assert.doesNotThrow(() => (how === "close()" ? handle.close() : dispose!.call(handle)));
      const grid = (await running) as Grid;
      assert.ok(grid.width > 0 && grid.height > 0, "the call in flight draws its map");
      assert.strictEqual(grid.rgba.length, grid.width * grid.height * 4);
      assert.throws(() => handle.runOffThread("renderGrid", [0, QUICK]), coded("closed"), "a later call");
      assert.throws(() => handle.renderGrid(0, QUICK as never), coded("closed"), "a later synchronous call");
    });
  }

  test("a signal aborted before the call cancels the work before it starts", async () => {
    const native = loadNative();
    assert.ok(native, "native binding required");
    const handle = native.open(fs.readFileSync(NBM()));
    try {
      const before = new AbortController();
      before.abort();
      const start = performance.now();
      await assert.rejects(handle.runOffThread("renderGrid", [0, SLOW], before.signal), coded("canceled"));
      const took = performance.now() - start;
      console.log(`[#1527] a call under a signal aborted already failed as canceled in ${took.toFixed(1)} ms`);
      // The slow map takes about a second; canceled, it stops at its first check.
      assert.ok(took < 300, `canceled before the work, not after it: ${took} ms`);
      // And the handle draws as before.
      const grid = (await handle.runOffThread("renderGrid", [0, QUICK])) as Grid;
      assert.ok(grid.width > 0);
    } finally {
      handle.close();
    }
  });
});

suite("A long export offers Cancel in a notification (#1060)", () => {
  const shown = vscode.window.withProgress;
  let notices: Array<{ options: vscode.ProgressOptions; cancel: vscode.CancellationTokenSource }> = [];
  setup(() => {
    notices = [];
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    (vscode.window as any).withProgress = (options: vscode.ProgressOptions, task: (...a: unknown[]) => Promise<unknown>) => {
      const cancel = new vscode.CancellationTokenSource();
      notices.push({ options, cancel });
      return task({ report: () => undefined }, cancel.token);
    };
  });
  teardown(() => {
    vscode.window.withProgress = shown;
  });

  test("work that ends before the delay shows nothing", async () => {
    const got = await afterDelayCancellable("t", 200, async () => {
      await new Promise((r) => setTimeout(r, 10));
      return 1;
    });
    assert.strictEqual(got, 1);
    await new Promise((r) => setTimeout(r, 300));
    assert.strictEqual(notices.length, 0);
  });

  test("work past the delay gets a cancellable notification, whose Cancel aborts it", async () => {
    let seen: AbortSignal | undefined;
    const running = afterDelayCancellable("Fieldglass: exporting CSV", 20, (signal) => {
      seen = signal;
      return new Promise<number>((_resolve, reject) => {
        signal.addEventListener("abort", () => reject(signal.reason));
      });
    });
    await waitUntil(() => (notices.length === 1 ? true : undefined), "the notification");
    assert.strictEqual(notices[0].options.location, vscode.ProgressLocation.Notification);
    assert.strictEqual(notices[0].options.cancellable, true);
    notices[0].cancel.cancel();
    await assert.rejects(running, (err: unknown) => isCanceled(err) && !(err as CanceledError).superseded);
    assert.ok(seen?.aborted, "the work's signal was aborted");
  });
});
