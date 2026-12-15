// The client that runs the long native calls off the extension host's thread
// (#1060, #1527), against a stand-in handle whose `runOffThread` answers when
// told: which call it starts and when, what an abort does to a call that
// waits and to the one running, and what the native work is told.
//
// No `vscode` and no addon: this file runs under plain mocha as well
// (`npx mocha --ui tdd out/test/suite/off-thread.test.js`).

import * as assert from "assert";

import { AsyncOffThread, CanceledError, isCanceled, isSuperseded, type AsyncHandle } from "../../off-thread";

/** One `runOffThread` the stand-in was asked, and how to settle it. */
interface Started {
  method: string;
  args: unknown[];
  signal: AbortSignal;
  answer(value: unknown): void;
  fail(err: unknown): void;
}

/** A stand-in handle: records each `runOffThread`, which settles when told. */
function handle(): { h: AsyncHandle; started: Started[] } {
  const started: Started[] = [];
  const no = () => {
    throw new Error("the synchronous method is not called");
  };
  const h: AsyncHandle = {
    renderGrid: no,
    projectOverlay: no,
    projectContours: no,
    projectVectors: no,
    probePixel: no,
    zonalMean: no,
    decodeLine: no,
    decodeLineCombined: no,
    exportCsv: no,
    runOffThread(method, args, signal) {
      return new Promise((answer, fail) => {
        assert.ok(signal, "the native work is given a signal");
        started.push({ method, args, signal, answer, fail });
      });
    },
  };
  return { h, started };
}

/** Let promise callbacks run. */
const tick = () => new Promise((r) => setImmediate(r));

/** How a promise ended, without throwing. */
async function outcome<T>(p: Promise<T>): Promise<{ value?: T; err?: unknown }> {
  try {
    return { value: await p };
  } catch (err) {
    return { err };
  }
}

suite("Off-thread native calls (#1060, #1527)", () => {
  test("a call runs through runOffThread and resolves with its answer", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    const p = client.run(h, "zonalMean", [0] as never);
    assert.strictEqual(started.length, 1);
    assert.strictEqual(started[0].method, "zonalMean");
    assert.deepStrictEqual(started[0].args, [0]);
    started[0].answer({ mean: 1 });
    assert.deepStrictEqual(await p, { mean: 1 });
    assert.strictEqual(client.pending, 0);
  });

  test("calls run one at a time, in order", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    const a = client.run(h, "zonalMean", [0] as never);
    const b = client.run(h, "zonalMean", [1] as never);
    assert.strictEqual(started.length, 1, "the second waits for the first");
    started[0].answer("a");
    assert.strictEqual(await a, "a");
    await tick();
    assert.strictEqual(started.length, 2, "then it starts");
    assert.deepStrictEqual(started[1].args, [1]);
    started[1].answer("b");
    assert.strictEqual(await b, "b");
  });

  test("work between calls waits for the running one, and the next waits for it (#1987)", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    const order: string[] = [];
    const a = client.run(h, "renderGrid", [0, {}] as never);
    const between = client.between(() => {
      order.push(`between, with ${started.length} started`);
      return 7;
    });
    const b = client.run(h, "zonalMean", [0] as never);
    await tick();
    assert.deepStrictEqual(order, [], "not while a call runs");
    started[0].answer("a");
    assert.strictEqual(await a, "a");
    assert.strictEqual(await between, 7);
    assert.deepStrictEqual(order, ["between, with 1 started"], "before the next call started");
    await tick();
    assert.strictEqual(started.length, 2, "then the next starts");
    started[1].answer("b");
    assert.strictEqual(await b, "b");
    // A throw is the caller's, and the queue goes on.
    const thrown = new Error("refused");
    const { err } = await outcome(client.between(() => {
      throw thrown;
    }));
    assert.strictEqual(err, thrown);
    const c = client.run(h, "zonalMean", [1] as never);
    await tick();
    started[2].answer("c");
    assert.strictEqual(await c, "c");
  });

  test("work between calls that hands back a promise is refused, and the queue goes on (#1987)", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    // Awaited, this one would wait on the queue that waits on it, for good.
    const nested = await outcome(client.between(() => client.between(() => 1)));
    assert.ok(nested.err instanceof TypeError, String(nested.err));
    assert.match((nested.err as Error).message, /synchronous/);
    const thenable = await outcome(client.between(() => ({ then: () => undefined })));
    assert.ok(thenable.err instanceof TypeError, "any thenable");
    const next = client.run(h, "zonalMean", [0] as never);
    await tick();
    started[0].answer("next");
    assert.strictEqual(await next, "next");
  });

  test("a refusal reaches the caller as the addon threw it", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    const p = outcome(client.run(h, "renderGrid", [0, {}] as never));
    const thrown = Object.assign(new Error("range refused"), {
      code: "invalid_option",
      rangeRefusal: { kind: "x" },
    });
    started[0].fail(thrown);
    const { err } = await p;
    assert.strictEqual(err, thrown, "the same object, fields and all");
    assert.ok(!isCanceled(err), "a failure is not a cancel");
  });

  test("a refusal before the work starts rejects, and the queue moves on", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    const closed: AsyncHandle = {
      ...h,
      runOffThread() {
        throw Object.assign(new Error("closed"), { code: "closed" });
      },
    };
    const refused = outcome(client.run(closed, "zonalMean", [0] as never));
    const next = client.run(h, "zonalMean", [1] as never);
    assert.strictEqual(((await refused).err as { code?: string }).code, "closed");
    await tick();
    started[0].answer(7);
    assert.strictEqual(await next, 7);
  });

  test("an already-aborted signal rejects at once with its reason, and starts nothing", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    const asked = new AbortController();
    const reason = new CanceledError();
    asked.abort(reason);
    const { err } = await outcome(client.run(h, "zonalMean", [0] as never, asked.signal));
    assert.strictEqual(err, reason);
    assert.strictEqual(started.length, 0);
  });

  test("aborting a call that waits removes it at once; it never starts", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    const first = client.run(h, "zonalMean", [0] as never);
    const asked = new AbortController();
    const second = outcome(client.run(h, "zonalMean", [1] as never, asked.signal));
    asked.abort(new CanceledError());
    assert.ok(isCanceled((await second).err), "rejected as canceled");
    started[0].answer("first");
    assert.strictEqual(await first, "first");
    await tick();
    assert.strictEqual(started.length, 1, "the canceled call never started");
    assert.ok(!started[0].signal.aborted, "and the running one was not stopped");
  });

  test("canceling the running call rejects at once with the reason and stops the native work", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    const asked = new AbortController();
    const reason = new CanceledError();
    const running = outcome(client.run(h, "renderGrid", [0, {}] as never, asked.signal));
    const next = client.run(h, "probePixel", [0, {}, 1, 1] as never);
    asked.abort(reason);
    assert.strictEqual((await running).err, reason, "rejected at once with signal.reason");
    assert.ok(started[0].signal.aborted, "the native work is told to stop");
    assert.strictEqual(started.length, 1, "the next waits for the work to settle");
    // The addon settles it soon after, as `canceled`; nobody reads it.
    started[0].fail(Object.assign(new Error("canceled"), { code: "canceled" }));
    await tick();
    assert.strictEqual(started[1].method, "probePixel");
    started[1].answer("probe");
    assert.strictEqual(await next, "probe");
  });

  test("a superseded running call rejects at once, runs to its end unstopped, and its answer is dropped", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    const asked = new AbortController();
    const old = outcome(client.run(h, "renderGrid", [0, {}] as never, asked.signal));
    const newer = client.run(h, "renderGrid", [1, {}] as never);
    asked.abort(new CanceledError(true));
    assert.ok(isSuperseded((await old).err), "rejected at once as superseded");
    assert.ok(!started[0].signal.aborted, "the native work is not stopped");
    assert.strictEqual(started.length, 1, "the newer call waits for it");
    started[0].answer("old picture");
    await tick();
    assert.strictEqual(started.length, 2, "then starts");
    started[1].answer("new picture");
    assert.strictEqual(await newer, "new picture");
  });

  test("a cancel after a supersede ends the work still busy with the superseded call", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    const first = new AbortController();
    const second = new AbortController();
    const old = outcome(client.run(h, "renderGrid", [0, {}] as never, first.signal));
    const newer = outcome(client.run(h, "renderGrid", [1, {}] as never, second.signal));
    first.abort(new CanceledError(true));
    assert.ok(!started[0].signal.aborted, "superseded, the work runs on");
    second.abort(new CanceledError());
    assert.ok(isSuperseded((await old).err));
    assert.ok(isCanceled((await newer).err));
    assert.ok(started[0].signal.aborted, "the cancel stops the superseded work too");
    started[0].fail(Object.assign(new Error("canceled"), { code: "canceled" }));
    await tick();
    assert.strictEqual(started.length, 1, "the canceled newer call never started");
    assert.strictEqual(client.pending, 0);
    assert.ok(!client.busy);
  });

  test("dispose rejects what waits and runs, and stops the native work", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    const a = outcome(client.run(h, "zonalMean", [0] as never));
    const b = outcome(client.run(h, "zonalMean", [1] as never));
    client.dispose();
    assert.ok(started[0].signal.aborted);
    for (const { err } of [await a, await b]) assert.strictEqual((err as { code?: string }).code, "closed");
    started[0].answer("late");
    await tick();
    assert.strictEqual(started.length, 1, "nothing starts after dispose");
    const { err } = await outcome(client.run(h, "zonalMean", [2] as never));
    assert.strictEqual((err as { code?: string }).code, "closed");
  });

  test("register and forget do nothing", async () => {
    const client = new AsyncOffThread<AsyncHandle>();
    const { h, started } = handle();
    client.register();
    client.forget();
    const p = client.run(h, "zonalMean", [0] as never);
    started[0].answer(1);
    assert.strictEqual(await p, 1);
  });
});
