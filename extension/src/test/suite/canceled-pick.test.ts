// A message pick canceled in the editor leaves the editor on the message drawn
// before (#2143).
//
// Cancel keeps the picture on screen (#1060), and the page keeps its message.
// The host had already moved to the message picked, so the next control
// change drew the message the user canceled, in the projection the request
// named for it. Each test holds the pick's render until Cancel is pressed, as
// on a machine too slow to draw first, then changes the colormap, and reads
// the screen, Export PNG, Copy View and the tab title.
//
// Driven through the real editor panel and the real addon.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import * as vscode from "vscode";

import type { ViewSpec } from "../../api.generated";
import { loadNative } from "../../native";
import { PICK_FROM_LIST } from "../../render-panel";
import {
  cancelDuring,
  extensionPath,
  holdCalls,
  isType,
  marked,
  answerToRender,
  type Msg,
  openReal,
  provider,
  pageNumberOf,
  type RealPanel,
  waitUntil,
} from "./real-panel";

const drawnOrRefused = (m: Msg) => m && (m.type === "gridReady" || m.type === "gridError");
const canceledRender = (m: Msg) => isType("gridError")(m);

const GRIB2_FIXTURES = path.join(extensionPath(), "..", "crates", "fieldglass-grib2", "tests", "fixtures");

/** The extension's one-message GRIB2 fixture as parameter `number`, with its
 *  §5 reference value set to `reference`, so each copy draws its own picture
 *  and has its own identity. */
function field(number: number, reference: number): Buffer {
  const bytes = fs.readFileSync(path.join(extensionPath(), "src", "test", "fixtures", "regular_latlon_surface.grib2"));
  let at = 16;
  while (at + 5 <= bytes.length && bytes.toString("latin1", at, at + 4) !== "7777") {
    if (bytes[at + 4] === 4) bytes[at + 10] = number;
    if (bytes[at + 4] === 5) bytes.writeFloatBE(reference, at + 11);
    at += bytes.readUInt32BE(at);
  }
  return bytes;
}

/** Open the editor on a file of `bytes`, and wait for its first answer. */
async function editorOn(name: string, bytes: Buffer, presetState?: unknown): Promise<{ panel: RealPanel; first: Msg; file: string; dir: string }> {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-2143-"));
  const file = path.join(dir, name);
  fs.writeFileSync(file, bytes);
  return { ...(await reopenEditor(file, presetState)), file, dir };
}

async function reopenEditor(file: string, presetState?: unknown): Promise<{ panel: RealPanel; first: Msg }> {
  const panel = await openReal(
    await provider(),
    () => vscode.commands.executeCommand("vscode.openWith", vscode.Uri.file(file), "fieldglass.viewer"),
    "editor",
    { presetState },
  );
  const first = await panel.waitSent(drawnOrRefused, 0, "the editor's first answer");
  return { panel, first };
}

/** Click the list's row for message `index`. */
async function clickRow(panel: RealPanel, index: number): Promise<void> {
  await panel.drive([{ selector: `#inventory button.inv-draw[data-message-index="${index}"]`, click: true }]);
}

/** Click the list's row for message `index` and wait for it to be drawn. */
async function pick(panel: RealPanel, index: number): Promise<Msg> {
  const from = panel.sent.length;
  await clickRow(panel, index);
  const drawn = await panel.waitSent(drawnOrRefused, from, `message ${index} drawn`);
  assert.strictEqual(drawn.type, "gridReady", `message ${index}: ${drawn.error ?? ""}`);
  assert.strictEqual(drawn.messageIndex, index);
  return drawn;
}

/** Change the colormap to `name`, and wait for the answer to that render. */
async function recolor(panel: RealPanel, name: string): Promise<Msg> {
  const from = marked(panel);
  await panel.drive([{ id: "picker-colormap", value: name }]);
  return answerToRender(panel, from, `the render in ${name}`);
}

/** The view Copy View as JSON puts on the clipboard, read back (#1528). */
async function copiedView(panel: RealPanel): Promise<ViewSpec> {
  await vscode.env.clipboard.writeText("");
  const from = panel.sent.length;
  await panel.drive([{ id: "copy-view", click: true }]);
  const done = await panel.waitSent(isType("viewDone"), from, "the view copied");
  assert.deepStrictEqual(done.outcome, { status: "copied" });
  return loadNative()!.readView(await vscode.env.clipboard.readText());
}

/** The view Export PNG writes into its PNG (#1528), with the save dialog
 *  answered "cancel". */
async function exportedView(panel: RealPanel): Promise<ViewSpec> {
  const saved = vscode.window.showSaveDialog;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  (vscode.window as any).showSaveDialog = () => Promise.resolve(undefined);
  try {
    const from = panel.received.length;
    const sentFrom = panel.sent.length;
    await panel.drive([{ id: "export-png", click: true }]);
    await panel.waitSent(isType("exportPngDone"), sentFrom, "the PNG export's outcome");
    const exported = panel.received.slice(from).find(isType("exportPng"));
    assert.ok(exported, "the page sent its PNG");
    return loadNative()!.readView(JSON.stringify(exported.view));
  } finally {
    vscode.window.showSaveDialog = saved;
  }
}

const indexOf = (view: ViewSpec): number | null => (view.selection?.kind === "message" ? view.selection.index : null);

/** Everything that names the message on screen agrees on `index`, drawn in
 *  `projection`: the last picture, the list's mark, Copy View, the view in
 *  Export PNG and the tab title `title`. */
async function agreeOn(panel: RealPanel, index: number, projection: string, title: string, when: string): Promise<void> {
  const drawn = panel.sent.filter(isType("gridReady")).slice(-1)[0];
  assert.strictEqual(drawn.messageIndex, index, `${when}: the picture is of message ${index}`);
  assert.strictEqual(drawn.options.projection, projection, `${when}: drawn in ${projection}`);
  const state = await panel.drive([]);
  assert.deepStrictEqual(
    state.inventory?.rows.flatMap((r, i) => (r.current ? [i] : [])),
    [index],
    `${when}: the list marks message ${index}`,
  );
  assert.strictEqual(state.projection, projection, `${when}: the picker shows ${projection}`);
  const copied = await copiedView(panel);
  assert.strictEqual(indexOf(copied), index, `${when}: Copy View names message ${index}`);
  assert.strictEqual(copied.projection?.target, projection, `${when}: Copy View records ${projection}`);
  const exported = await exportedView(panel);
  assert.strictEqual(indexOf(exported), index, `${when}: Export PNG names message ${index}`);
  assert.strictEqual(exported.projection?.target, projection, `${when}: Export PNG records ${projection}`);
  assert.strictEqual(panel.title(), title, `${when}: the tab title`);
}

suite("A canceled message pick leaves the editor on the message drawn before (#2143)", function () {
  this.timeout(180_000);

  teardown(async () => {
    await vscode.commands.executeCommand("workbench.action.closeAllEditors");
  });

  test("pick, cancel, recolor: the message drawn before is drawn again", async () => {
    const { panel, dir } = await editorOn("three.grib2", Buffer.concat([field(0, 250), field(2, 270), field(3, 290)]));
    try {
      await pick(panel, 0);
      const title = panel.title();
      const projection = (await panel.drive([])).projection;
      await agreeOn(panel, 0, projection, title, "before the pick");

      const canceled = await cancelDuring(panel, ["renderGrid"], () => clickRow(panel, 2), canceledRender, "the pick of message 2");
      assert.strictEqual(canceled.canceled, true);
      await agreeOn(panel, 0, projection, title, "after the cancel");

      const again = await recolor(panel, "magma");
      assert.strictEqual(again.type, "gridReady", `${again.error ?? ""}`);
      assert.strictEqual(again.messageIndex, 0, "the recolor draws message 0, not the one canceled");
      assert.strictEqual(again.picked?.index, 0, "and names it");
      await agreeOn(panel, 0, projection, title, "after the recolor");

      // The pick asked again is drawn, and a recolor canceled after it
      // leaves the panel on it: the move ended when its render landed.
      await pick(panel, 2);
      await cancelDuring(panel, ["renderGrid"], async () => {
        await panel.drive([{ id: "picker-colormap", value: "viridis" }]);
      }, canceledRender, "a recolor of message 2");
      const after = await recolor(panel, "turbo");
      assert.strictEqual(after.messageIndex, 2, "a recolor canceled after the pick landed leaves message 2");
    } finally {
      panel.dispose();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("two picks, the second canceled: the message drawn before both is drawn again", async () => {
    const { panel, dir } = await editorOn("three.grib2", Buffer.concat([field(0, 250), field(2, 270), field(3, 290)]));
    try {
      await pick(panel, 0);
      const title = panel.title();
      const projection = (await panel.drive([])).projection;
      // The first pick is replaced by the second while it is held, and the
      // second is canceled.
      await cancelDuring(panel, ["renderGrid"], async () => {
        await clickRow(panel, 1);
        await clickRow(panel, 2);
      }, canceledRender, "the picks of messages 1 and 2", 2);
      const again = await recolor(panel, "magma");
      assert.strictEqual(again.messageIndex, 0, "the recolor draws message 0");
      await agreeOn(panel, 0, projection, title, "after the recolor");
    } finally {
      panel.dispose();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a recolor while a pick is on its way draws the message picked; canceled, the one before", async () => {
    const { panel, dir } = await editorOn("three.grib2", Buffer.concat([field(0, 250), field(2, 270), field(3, 290)]));
    try {
      await pick(panel, 0);
      const title = panel.title();
      const projection = (await panel.drive([])).projection;
      // The recolor replaces the pick's render and draws the message picked.
      await cancelDuring(panel, ["renderGrid"], async () => {
        await clickRow(panel, 2);
        await panel.drive([{ id: "picker-colormap", value: "magma" }]);
      }, canceledRender, "the pick and the recolor", 2);
      const again = await recolor(panel, "viridis");
      assert.strictEqual(again.messageIndex, 0, "the next recolor draws message 0");
      await agreeOn(panel, 0, projection, title, "after the recolor");

      // Not canceled, a recolor asked while the pick is on its way draws the
      // message picked, as before.
      const from = marked(panel);
      await clickRow(panel, 2);
      await panel.drive([{ id: "picker-colormap", value: "magma" }]);
      const landed = await answerToRender(panel, from, "the recolor after the pick", 2);
      assert.strictEqual(landed.messageIndex, 2, "the recolor draws the message picked");
    } finally {
      panel.dispose();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a pick that fails is the panel's message: a cancel after it does not go back (#1388)", async () => {
    const { panel, dir } = await editorOn("three.grib2", Buffer.concat([field(0, 250), field(2, 270), field(3, 290)]));
    const offThread = (await provider()).offThread;
    try {
      await pick(panel, 0);
      // Message 2's render fails once.
      const run = offThread.run;
      let failed = false;
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      (offThread as any).run = async (...call: Parameters<typeof run>) => {
        if (!failed && call[1] === "renderGrid") {
          failed = true;
          throw new Error("a decode that fails");
        }
        return run.apply(offThread, call);
      };
      let refused: Msg;
      try {
        const from = panel.sent.length;
        await clickRow(panel, 2);
        refused = await panel.waitSent(drawnOrRefused, from, "message 2 refused");
      } finally {
        // eslint-disable-next-line @typescript-eslint/no-explicit-any
        delete (offThread as any).run;
      }
      assert.strictEqual(refused.type, "gridError");
      assert.strictEqual(refused.picked?.index, 2, "the failure names message 2");
      await cancelDuring(panel, ["renderGrid"], async () => {
        await panel.drive([{ id: "picker-colormap", value: "viridis" }]);
      }, canceledRender, "a recolor after the failure");
      const after = await recolor(panel, "turbo");
      assert.strictEqual(after.messageIndex, 2, "the next render is of message 2, the one asked for");
    } finally {
      panel.dispose();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a file changed while a pick is on its way places the panel itself: a cancel after it does not go back", async () => {
    const { panel, file, dir } = await editorOn("three.grib2", Buffer.concat([field(0, 250), field(2, 270), field(3, 290)]));
    await pick(panel, 0);
    const hold = holdCalls(await provider(), ["renderGrid"]);
    try {
      const readies = panel.received.filter(isType("ready")).length;
      await clickRow(panel, 2);
      await waitUntil(() => (hold.held() >= 1 ? true : undefined), "the pick of message 2 held");
      // The file changes on disk and is read again: the message picked
      // (parameter 3) is now message 1, and message 0 is parameter 2.
      fs.writeFileSync(file, Buffer.concat([field(2, 270), field(3, 290), field(0, 250)]));
      // File: Revert File, on the editor's own document.
      const p = await provider();
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      const doc = (p as any)._editorDocs.get(vscode.Uri.file(file).toString());
      assert.ok(doc, "the editor's document");
      await p.revertCustomDocument(doc, new vscode.CancellationTokenSource().token);
      // The page is written again for the message picked, found by its
      // identity, and its render is held and canceled.
      await waitUntil(() => (hold.held() >= 2 ? true : undefined), "the render of the page written again held");
      assert.ok(panel.received.filter(isType("ready")).length > readies, "the page was written again");
      const from = panel.sent.length;
      await panel.drive([{ id: "cancel-work", click: true }]);
      await panel.waitSent((m: Msg) => isType("gridError")(m) && m.canceled === true, from, "the canceled answer");
    } finally {
      hold.release();
    }
    try {
      // The page draws nothing now and sends no render on a control change:
      // one sent as it would be names no message.
      const ready = panel.received.filter(isType("ready")).slice(-1)[0];
      const from = panel.sent.length;
      const { restoring: _restoring, ...options } = ready;
      await panel.sendAsPage({ ...options, type: "rerenderRequest", page: pageNumberOf(panel.html()), seq: 9001 });
      const answer = await panel.waitSent((m: Msg) => drawnOrRefused(m) && m.seq === 9001, from, "the render without a message");
      assert.strictEqual(answer.type, "gridReady", `${answer.error ?? ""}`);
      assert.strictEqual(answer.messageIndex, 1, "the message the file change placed the panel on");
    } finally {
      panel.dispose();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("the source view, an ICON field, then a pick of an ordinary message canceled: the ICON field on its map", async () => {
    const fixture = (name: string) => fs.readFileSync(path.join(GRIB2_FIXTURES, name));
    // Messages: 0 and 1 are CLAT and CLON, 2 the ICON field, 3 an ordinary
    // lat/lon field.
    const ICON = 2;
    const ORDINARY = 3;
    const { panel, dir } = await editorOn(
      "icon_then_ordinary.grib2",
      Buffer.concat([
        fixture("icon_d2_clat.grib2"),
        fixture("icon_d2_clon.grib2"),
        fixture("icon_d2_t_2m.grib2"),
        fixture("regular_latlon_surface.grib2"),
      ]),
    );
    try {
      await pick(panel, ORDINARY);
      const from = panel.sent.length;
      await panel.drive([{ id: "picker-projection", value: "source" }]);
      await panel.waitSent(isType("gridReady"), from, "the ordinary field in the source view");
      const onIcon = await pick(panel, ICON);
      assert.strictEqual(onIcon.options.projection, "equirectangular", "the ICON field is drawn on a map");
      const title = panel.title();
      await agreeOn(panel, ICON, "equirectangular", title, "on the ICON field");

      // The pick asks for the source view the picker holds (#2134).
      const asked = panel.received.length;
      await cancelDuring(panel, ["renderGrid"], () => clickRow(panel, ORDINARY), canceledRender, "the pick of the ordinary message");
      const pickAsk = panel.received.slice(asked).find(isType("rerenderRequest"));
      assert.strictEqual(pickAsk?.message, ORDINARY);
      assert.strictEqual(pickAsk?.projection, "source", "the pick asked for the source view");
      await agreeOn(panel, ICON, "equirectangular", title, "after the cancel");

      const again = await recolor(panel, "magma");
      assert.strictEqual(again.type, "gridReady", `${again.error ?? ""}`);
      assert.strictEqual(again.messageIndex, ICON, "the recolor draws the ICON field, not the one canceled");
      assert.strictEqual(again.options.projection, "equirectangular", "on its map, not in a source view");
      await agreeOn(panel, ICON, "equirectangular", title, "after the recolor");

      // The source view comes back with the ordinary message, as #2134 has it.
      const back = await pick(panel, ORDINARY);
      assert.strictEqual(back.options.projection, "source");
    } finally {
      panel.dispose();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a saved view's message restored on ready, canceled: the editor waits for a pick, as it opened", async () => {
    const bytes = Buffer.concat([field(0, 250), field(2, 270), field(3, 290)]);
    const { panel, first, file, dir } = await editorOn("three.grib2", bytes);
    try {
      assert.strictEqual(first.choose, true, "a file of many messages opens on its list");
      const listTitle = panel.title();
      await pick(panel, 2);
      const saved = await panel.saved();
      panel.dispose();
      await vscode.commands.executeCommand("workbench.action.closeAllEditors");

      // Opened again, as after a window reload, with message 2's draw held
      // and canceled.
      const p = await provider();
      const hold = holdCalls(p, ["renderGrid"]);
      let again: RealPanel | undefined;
      let ready: Msg;
      try {
        again = await openReal(
          p,
          () => vscode.commands.executeCommand("vscode.openWith", vscode.Uri.file(file), "fieldglass.viewer"),
          "editor",
          { presetState: saved },
        );
        ready = await waitUntil(() => again!.received.find(isType("ready")), "the reopened page's ready");
        assert.strictEqual(ready.restoring?.index, 2, "the page asks for the message its view names");
        await waitUntil(() => (hold.held() >= 1 ? true : undefined), "the restored message's draw held");
        await again.drive([{ id: "cancel-work", click: true }]);
        const canceled = await again.waitSent((m: Msg) => isType("gridError")(m) && m.canceled === true, 0, "the canceled answer");
        assert.strictEqual(canceled.seq, ready.seq);
      } finally {
        hold.release();
      }
      try {
        assert.strictEqual(again.title(), listTitle, "the tab title is the one the list opened with");
        // After this cancel the page draws nothing and sends no render on a
        // control change. A render it sent would name no message, as a
        // recolor does: sent here as one.
        const page = pageNumberOf(again.html());
        const from = again.sent.length;
        const { restoring: _restoring, ...options } = ready;
        await again.sendAsPage({ ...options, type: "rerenderRequest", page, seq: 9001 });
        const answer = await again.waitSent((m: Msg) => drawnOrRefused(m) && m.seq === 9001, from, "the render without a message");
        assert.strictEqual(answer.type, "gridError", `the render draws nothing: message ${answer.messageIndex}`);
        assert.strictEqual(answer.error, PICK_FROM_LIST, "it asks for a pick, as the editor opened");
        assert.strictEqual(answer.choose, true);
        // And a pick then draws.
        await pick(again, 1);
      } finally {
        again.dispose();
      }
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});
