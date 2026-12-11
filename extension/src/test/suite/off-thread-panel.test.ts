// A render that takes seconds holds up nothing else in the window (#1060).
//
// Every napi call ran on the extension host's thread, which every extension
// in the window shares, so a slow render froze them all until it ended, and
// nothing could stop it. The long calls now run in a worker thread
// (off-thread.ts): the host goes on answering while one runs, the panel says
// it is drawing and offers Cancel, Cancel ends the render, and a render that
// a newer one replaced is never answered.
//
// Driven through the real panel and the real addon, on a real file: the
// National Blend of Models field, whose Mollweide map takes about a second.

import * as assert from "assert";
import * as path from "path";
import * as vscode from "vscode";

import { afterDelayCancellable } from "../../provider";
import { CanceledError, isCanceled } from "../../off-thread";
import { extensionPath, type Msg, openEditor, openReal, pageNumberOf, provider, type RealPanel, waitUntil } from "./real-panel";

const NBM = () => path.join(extensionPath(), "..", "crates", "fieldglass", "tests", "fixtures", "nbm_core_co_apcp.grib2");

/** The slow request: the whole field reprojected onto a world map. */
const SLOW = { projection: "mollweide", resampling: "bilinear", flipY: false };
const QUICK = { projection: "source", resampling: "nearest", flipY: false };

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
      console.log(`[#1060] slow render took ${tookMs.toFixed(0)} ms; longest host gap ${longestGapMs.toFixed(0)} ms`);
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

      const pressed = performance.now();
      await panel.drive([{ id: "cancel-work", click: true }]);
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
      const after = await panel.drive([]);
      assert.strictEqual(after.busy?.shown, false, "the busy line is gone");
      assert.match(after.status, /^Canceled\./, "the status line says it was canceled");

      // The panel recovers: the next render is drawn, by a new worker.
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
      // Long enough for the replaced render to have ended in the worker.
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
