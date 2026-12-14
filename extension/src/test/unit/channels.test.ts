// The render panel's request tracker (#1810), in plain mocha: `npm run
// test:unit` runs it without Electron. The Electron suite runs it too, and
// `request-channels.test.ts` drives it through the real panel.

import * as assert from "assert";
import { webcrypto } from "crypto";

import { Channel, Channels, firstId, RENDER_RECORDS, SCOPES } from "../../webview/render-panel/channels";

const START = 1000;

suite("The render panel's request tracker (#1810)", () => {
  // `firstId` runs in the webview, which always has a global `crypto`. Node
  // has one only from 19, and the extension host of VS Code 1.85, where the
  // Electron suite runs this file, is Node 18 (#2125). There the suite lends
  // it Node's own Web Crypto, the same API, and takes it back after.
  let lent = false;
  suiteSetup(() => {
    if (globalThis.crypto === undefined) {
      Object.defineProperty(globalThis, "crypto", { value: webcrypto, configurable: true, writable: true });
      lent = true;
    }
  });
  suiteTeardown(() => {
    if (lent) delete (globalThis as { crypto?: unknown }).crypto;
  });

  test("only the answer to the latest request is accepted", () => {
    const c = new Channel(START);
    assert.strictEqual(c.pending(), false, "nothing asked yet");
    const a = c.ask();
    const b = c.ask();
    assert.strictEqual(b, a + 1);
    assert.strictEqual(c.last(), b);
    assert.strictEqual(c.pending(), true);
    assert.strictEqual(c.accept({ seq: a }), false, "an older request's answer is dropped");
    assert.strictEqual(c.pending(), true, "and does not end the wait");
    assert.strictEqual(c.accept({ seq: b + 1 }), false, "nor is an id never handed out taken");
    assert.strictEqual(c.accept({ seq: b }), true);
    assert.strictEqual(c.pending(), false);
    // The same answer again is still the latest one's.
    assert.strictEqual(c.accept({ seq: b }), true);
  });

  test("an answer with no id is taken only where the host answers unasked", () => {
    const reply = new Channel(START);
    reply.ask();
    assert.strictEqual(reply.accept({}), false);
    assert.strictEqual(reply.accept(null), false);
    assert.strictEqual(reply.accept({ seq: "1001" }), false, "an id that is not a number is none");
    assert.strictEqual(reply.pending(), true);
    const render = new Channel(START, { unnumberedIsLatest: true });
    render.ask();
    assert.strictEqual(render.isLatest({}), true);
    assert.strictEqual(render.pending(), true, "isLatest changes nothing");
    assert.strictEqual(render.accept(undefined), true);
    assert.strictEqual(render.pending(), false);
  });

  test("cancel drops every answer on its way and ends the wait", () => {
    const c = new Channel(START);
    const a = c.ask();
    c.cancel();
    assert.strictEqual(c.pending(), false);
    assert.strictEqual(c.accept({ seq: a }), false, "the canceled request's answer is dropped");
    const b = c.ask();
    assert.ok(b > a);
    assert.notStrictEqual(b, a + 1, "the cancel used an id, so no answer to it can match a later request");
    assert.strictEqual(c.pending(), true);
    assert.strictEqual(c.accept({ seq: b }), true);
  });

  test("a record is kept per request until its answer takes it, the oldest dropped past the limit", () => {
    const c = new Channel<string>(START, { keep: 2 });
    const a = c.ask("a");
    const b = c.ask("b");
    const plain = c.ask();
    assert.strictEqual(c.record({ seq: plain }), undefined, "a request asked with no record keeps none");
    assert.strictEqual(c.record({ seq: a }), "a", "and drops none");
    const d = c.ask("d");
    assert.strictEqual(c.record({ seq: a }), undefined, "the oldest went");
    assert.strictEqual(c.record({ seq: b }), "b");
    assert.strictEqual(c.take({ seq: b }), "b");
    assert.strictEqual(c.record({ seq: b }), undefined, "taken");
    assert.strictEqual(c.take({ seq: d }), "d");
    assert.strictEqual(c.take({}), undefined);
  });

  test("the render channel keeps its records and takes unnumbered answers", () => {
    const all = new Channels<number>(START);
    const ids = Array.from({ length: RENDER_RECORDS + 1 }, (_, i) => all.render.ask(i));
    assert.strictEqual(all.render.record({ seq: ids[0] }), undefined, `only the last ${RENDER_RECORDS} are kept`);
    assert.strictEqual(all.render.record({ seq: ids[1] }), 1);
    assert.strictEqual(all.render.accept({}), true);
    assert.strictEqual(all.overlay.accept({}), false, "the other kinds are always asked");
  });

  test("the render channel takes only its latest id, not a higher one", () => {
    // Another page's ids start elsewhere (firstId), so one above this
    // page's latest is not an answer to it: `>=` would take it.
    const { render } = new Channels<never>(START);
    const older = render.ask();
    const r = render.ask();
    assert.strictEqual(render.isLatest({ seq: r + 1 }), false);
    assert.strictEqual(render.accept({ seq: r + 1 }), false, "an id above the latest is not taken");
    assert.strictEqual(render.accept({ seq: r + 1000 }), false);
    assert.strictEqual(render.pending(), true, "and the latest is still awaited");
    assert.strictEqual(render.accept({ seq: older }), false, "nor an older one");
    assert.strictEqual(render.pending(), true);
    assert.strictEqual(render.accept({ seq: r }), true);
    assert.strictEqual(render.pending(), false);
  });

  test("each scope cancels exactly the channels it names", () => {
    assert.deepStrictEqual(SCOPES.get("scene"), ["probe", "line"]);
    assert.deepStrictEqual(SCOPES.get("cleared"), ["overlay", "contour", "vector", "probe", "line"]);
    for (const scope of ["scene", "cleared"] as const) {
      const all = new Channels<never>(START);
      const kinds = ["render", "overlay", "contour", "vector", "probe", "line"] as const;
      const asked = Object.fromEntries(kinds.map((k) => [k, all[k].ask()]));
      all.invalidate(scope);
      for (const k of kinds) {
        const dropped = (SCOPES.get(scope) as readonly string[]).includes(k);
        assert.strictEqual(all[k].pending(), !dropped, `${scope}: ${k} pending`);
        assert.strictEqual(all[k].accept({ seq: asked[k] }), !dropped, `${scope}: ${k}'s answer taken`);
      }
    }
  });

  test("lines pending counts the overlay, contours and arrows, and drawing the render too", () => {
    for (const k of ["overlay", "contour", "vector"] as const) {
      const all = new Channels<never>(START);
      all[k].ask();
      assert.strictEqual(all.linesPending(), true, k);
      assert.strictEqual(all.drawing(), true, k);
      all[k].cancel();
      assert.strictEqual(all.linesPending(), false, `${k} canceled`);
    }
    for (const k of ["probe", "line"] as const) {
      const all = new Channels<never>(START);
      all[k].ask();
      assert.strictEqual(all.linesPending(), false, `a ${k} draws no line over the picture`);
      assert.strictEqual(all.drawing(), false, k);
    }
    const all = new Channels<never>(START);
    const r = all.render.ask();
    assert.strictEqual(all.linesPending(), false);
    assert.strictEqual(all.drawing(), true);
    all.render.accept({ seq: r });
    assert.strictEqual(all.drawing(), false);
  });

  test("two pages' ids do not meet, and stay exact integers", () => {
    const starts = Array.from({ length: 200 }, () => firstId());
    for (const s of starts) {
      assert.ok(Number.isSafeInteger(s) && s >= 0 && s < 2 ** 52, String(s));
    }
    assert.strictEqual(new Set(starts).size, starts.length, "no two pages start at the same id");
    // A page loaded again does not number its requests as the page before it.
    const before = new Channel(firstId());
    const after = new Channel(firstId());
    const old = [before.ask(), before.ask()];
    const now = after.ask();
    assert.ok(!old.includes(now));
    assert.strictEqual(after.accept({ seq: old[1] }), false, "the old page's answer is not the new page's");
  });
});
