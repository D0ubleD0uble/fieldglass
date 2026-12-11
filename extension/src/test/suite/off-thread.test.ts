// The worker client that runs the long native calls off the extension host's
// thread (#1060), against a stand-in worker: which call it sends and when,
// what an abort does to a call that waits and to the one running, and what a
// worker that ends does to its calls and its files.
//
// No `vscode` and no addon: this file runs under plain mocha as well
// (`npx mocha --ui tdd out/test/suite/off-thread.test.js`).

import * as assert from "assert";

import {
  CanceledError,
  fromWire,
  isCanceled,
  isSuperseded,
  toWire,
  WorkerOffThread,
  type FromWorker,
  type OffThreadHandle,
  type ToWorker,
  type WorkerLike,
} from "../../off-thread";

/** A stand-in worker: records what it is sent, and answers when told. */
class FakeWorker implements WorkerLike {
  readonly got: ToWorker[] = [];
  terminated = false;
  exited = false;
  /** Busy in a native call that ending the worker cannot stop: it exits
   *  only when {@link finish} is called. */
  blocking = false;
  private readonly listeners: Record<string, Array<(arg: never) => void>> = { message: [], error: [], exit: [] };

  postMessage(message: ToWorker): void {
    assert.ok(!this.terminated, "nothing is posted to a worker that was ended");
    this.got.push(message);
  }

  terminate(): void {
    this.terminated = true;
    // A real worker says it exited once it has.
    if (!this.blocking) queueMicrotask(() => this.finish());
  }

  /** The native call returns, and an ended worker's thread exits. */
  finish(): void {
    if (!this.terminated || this.exited) return;
    this.exited = true;
    this.emit("exit", 1);
  }

  on(event: string, listener: (arg: never) => void): this {
    this.listeners[event].push(listener);
    return this;
  }

  emit(event: "message" | "error" | "exit", arg: unknown): void {
    for (const l of this.listeners[event]) (l as (a: unknown) => void)(arg);
  }

  /** The calls it was sent, by method. */
  calls(): Array<Extract<ToWorker, { kind: "call" }>> {
    return this.got.filter((m): m is Extract<ToWorker, { kind: "call" }> => m.kind === "call");
  }

  /** Answer its last call. */
  answer(value: unknown): void {
    const calls = this.calls();
    const last = calls[calls.length - 1];
    assert.ok(last, "a call to answer");
    this.emit("message", { id: last.id, ok: true, value } satisfies FromWorker);
  }
}

/** A stand-in handle: the client never calls it, only names it. */
function handle(): OffThreadHandle {
  const no = () => {
    throw new Error("the host's handle is not called");
  };
  return {
    renderGrid: no,
    projectOverlay: no,
    projectContours: no,
    projectVectors: no,
    probePixel: no,
    zonalMean: no,
    decodeLine: no,
    decodeLineCombined: no,
    exportCsv: no,
  };
}

function setUp(blocking = false): {
  client: WorkerOffThread<OffThreadHandle>;
  workers: FakeWorker[];
  h: OffThreadHandle;
} {
  const workers: FakeWorker[] = [];
  const client = new WorkerOffThread<OffThreadHandle>(() => {
    const w = new FakeWorker();
    w.blocking = blocking;
    workers.push(w);
    return w;
  });
  const h = handle();
  client.register(h, { bytes: new Uint8Array([1, 2, 3]) });
  return { client, workers, h };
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

suite("Off-thread native calls (#1060)", () => {
  test("a call opens its file in the worker, then runs, and resolves with the answer", async () => {
    const { client, workers, h } = setUp();
    const p = client.run(h, "zonalMean", [0] as never);
    assert.strictEqual(workers.length, 1, "a worker is started for the first call");
    const [open, call] = workers[0].got;
    assert.strictEqual(open.kind, "open");
    assert.deepStrictEqual(open.kind === "open" && open.source, { bytes: new Uint8Array([1, 2, 3]) });
    assert.strictEqual(call.kind, "call");
    assert.strictEqual(call.kind === "call" && call.method, "zonalMean");
    workers[0].answer({ mean: 1 });
    assert.deepStrictEqual(await p, { mean: 1 });
    assert.strictEqual(client.pending, 0);
  });

  test("calls run one at a time, in order, and the file is opened once", async () => {
    const { client, workers, h } = setUp();
    const a = client.run(h, "zonalMean", [0] as never);
    const b = client.run(h, "zonalMean", [1] as never);
    assert.strictEqual(workers[0].calls().length, 1, "the second waits for the first");
    workers[0].answer("a");
    assert.strictEqual(await a, "a");
    assert.strictEqual(workers[0].calls().length, 2, "then it is sent");
    assert.deepStrictEqual(workers[0].calls()[1].args, [1]);
    workers[0].answer("b");
    assert.strictEqual(await b, "b");
    assert.strictEqual(workers[0].got.filter((m) => m.kind === "open").length, 1);
  });

  test("an error from the worker keeps its code and fields", async () => {
    const { client, workers, h } = setUp();
    const p = outcome(client.run(h, "renderGrid", [0, {}] as never));
    const id = workers[0].calls()[0].id;
    workers[0].emit("message", {
      id,
      ok: false,
      error: { message: "range refused", fields: { code: "invalid_option", rangeRefusal: { kind: "x" } } },
    } satisfies FromWorker);
    const { err } = await p;
    assert.ok(err instanceof Error);
    assert.strictEqual(err.message, "range refused");
    assert.strictEqual((err as { code?: string }).code, "invalid_option");
    assert.deepStrictEqual((err as { rangeRefusal?: unknown }).rangeRefusal, { kind: "x" });
    assert.ok(!isCanceled(err), "a failure is not a cancel");
  });

  test("an already-aborted signal rejects at once with its reason, and sends nothing", async () => {
    const { client, workers, h } = setUp();
    const asked = new AbortController();
    const reason = new CanceledError();
    asked.abort(reason);
    const { err } = await outcome(client.run(h, "zonalMean", [0] as never, asked.signal));
    assert.strictEqual(err, reason);
    assert.strictEqual(workers.length, 0);
  });

  test("aborting a call that waits removes it at once; the worker never sees it", async () => {
    const { client, workers, h } = setUp();
    const first = client.run(h, "zonalMean", [0] as never);
    const asked = new AbortController();
    const second = outcome(client.run(h, "zonalMean", [1] as never, asked.signal));
    asked.abort(new CanceledError());
    const { err } = await second;
    assert.ok(isCanceled(err), "rejected as canceled");
    workers[0].answer("first");
    assert.strictEqual(await first, "first");
    await tick();
    assert.strictEqual(workers[0].calls().length, 1, "the canceled call was never sent");
    assert.ok(!workers[0].terminated, "and the worker was left running");
  });

  test("canceling the running call ends the worker; the next call reopens its file in a new one", async () => {
    const { client, workers, h } = setUp();
    const asked = new AbortController();
    const running = outcome(client.run(h, "renderGrid", [0, {}] as never, asked.signal));
    const next = client.run(h, "probePixel", [0, {}, 1, 1] as never);
    asked.abort(new CanceledError());
    const { err } = await running;
    assert.ok(isCanceled(err) && !isSuperseded(err), "rejected at once as canceled");
    assert.ok(workers[0].terminated, "the worker running it was ended");
    await tick();
    assert.strictEqual(workers.length, 2, "once it exited, the waiting call started a new worker");
    assert.deepStrictEqual(
      workers[1].got.map((m) => m.kind),
      ["open", "call"],
      "which opened the file again before running it",
    );
    assert.strictEqual(workers[1].calls()[0].method, "probePixel");
    // The old worker's late answer is not taken for the new one's.
    workers[0].emit("message", { id: workers[0].calls()[0].id, ok: true, value: "stale" } satisfies FromWorker);
    workers[1].answer("probe");
    assert.strictEqual(await next, "probe");
  });

  test("a superseded running call rejects at once, but the worker finishes it and its answer is dropped", async () => {
    const { client, workers, h } = setUp();
    const asked = new AbortController();
    const old = outcome(client.run(h, "renderGrid", [0, {}] as never, asked.signal));
    const newer = client.run(h, "renderGrid", [1, {}] as never);
    asked.abort(new CanceledError(true));
    const { err } = await old;
    assert.ok(isSuperseded(err), "rejected at once as superseded");
    assert.ok(!workers[0].terminated, "the worker is not ended");
    assert.strictEqual(workers[0].calls().length, 1, "the newer call waits for the worker");
    workers[0].answer("old picture");
    await tick();
    assert.strictEqual(workers[0].calls().length, 2, "then runs on the same worker");
    workers[0].answer("new picture");
    assert.strictEqual(await newer, "new picture");
  });

  test("a cancel after a supersede ends the worker still busy with the superseded call", async () => {
    const { client, workers, h } = setUp();
    const first = new AbortController();
    const second = new AbortController();
    const old = outcome(client.run(h, "renderGrid", [0, {}] as never, first.signal));
    const newer = outcome(client.run(h, "renderGrid", [1, {}] as never, second.signal));
    first.abort(new CanceledError(true));
    second.abort(new CanceledError());
    assert.ok(isSuperseded((await old).err));
    assert.ok(isCanceled((await newer).err));
    assert.ok(workers[0].terminated, "nobody waits for its call, so the worker is ended");
    await tick();
    const next = client.run(h, "probePixel", [0, {}, 1, 1] as never);
    assert.strictEqual(workers.length, 2, "the next call does not wait for the abandoned one");
    assert.strictEqual(workers[1].calls()[0].method, "probePixel");
    workers[1].answer("probe");
    assert.strictEqual(await next, "probe");
  });

  test("rapid cancels leave at most one ended worker alive; the next starts when it exits", async () => {
    const { client, workers, h } = setUp(true);
    const alive = () => workers.filter((w) => !w.exited).length;
    let most = 0;
    for (let i = 0; i < 6; i++) {
      const asked = new AbortController();
      const p = outcome(client.run(h, "renderGrid", [i, {}] as never, asked.signal));
      await tick();
      asked.abort(new CanceledError());
      assert.ok(isCanceled((await p).err), `cancel ${i} answers at once`);
      await tick();
      most = Math.max(most, alive());
    }
    assert.ok(most <= 2, `at most two workers alive, saw ${most}`);
    assert.strictEqual(workers.length, 1, "no worker starts while the ended one still runs");
    const next = client.run(h, "probePixel", [0, {}, 1, 1] as never);
    await tick();
    assert.strictEqual(workers.length, 1, "the next call waits for it");
    workers[0].finish();
    await tick();
    assert.strictEqual(workers.length, 2, "and starts in a new worker once it exits");
    assert.strictEqual(workers[1].calls()[0].method, "probePixel");
    workers[1].answer("probe");
    assert.strictEqual(await next, "probe");
  });

  test("an error crosses the thread with its name, code and causes", () => {
    const inner = Object.assign(new Error("bad section 5"), { code: "invalid_data" });
    const outer = Object.assign(new Error("render failed"), { code: "decode" });
    Object.defineProperty(outer, "cause", { value: inner });
    outer.name = "FieldglassError";
    // Through a structured clone, as `postMessage` sends it.
    const back = fromWire(structuredClone(toWire(outer)));
    assert.strictEqual(back.message, "render failed");
    assert.strictEqual(back.name, "FieldglassError");
    assert.strictEqual((back as { code?: string }).code, "decode");
    const cause = (back as { cause?: unknown }).cause;
    assert.ok(cause instanceof Error, "the cause is an Error again");
    assert.strictEqual(cause.message, "bad section 5");
    assert.strictEqual((cause as { code?: string }).code, "invalid_data");
    assert.ok(!Object.keys(back).includes("cause"), "cause is not enumerable, as Error makes it");
    // A loop is cut, not followed for ever.
    const looped = new Error("a");
    Object.defineProperty(looped, "cause", { value: looped });
    let depth = 0;
    for (let w = toWire(looped).cause; w; w = w.cause) depth++;
    assert.ok(depth > 0 && depth <= 4, `cut at depth ${depth}`);
  });

  test("a worker that dies fails its running call, and the next call gets a new worker", async () => {
    const { client, workers, h } = setUp();
    const running = outcome(client.run(h, "renderGrid", [0, {}] as never));
    const next = client.run(h, "zonalMean", [0] as never);
    workers[0].emit("error", new Error("boom"));
    const { err } = await running;
    assert.strictEqual((err as { code?: string }).code, "worker_stopped");
    assert.ok(!isCanceled(err), "a death is not a cancel");
    assert.strictEqual(workers.length, 2);
    assert.deepStrictEqual(workers[1].got.map((m) => m.kind), ["open", "call"], "not sent again; the next one is");
    workers[1].answer(7);
    assert.strictEqual(await next, 7);
  });

  test("forgetting a handle closes its file in the worker and refuses its calls", async () => {
    const { client, workers, h } = setUp();
    const p = client.run(h, "zonalMean", [0] as never);
    workers[0].answer(1);
    await p;
    client.forget(h);
    assert.deepStrictEqual(workers[0].got[workers[0].got.length - 1], { kind: "close", file: (workers[0].got[0] as { file: number }).file });
    const { err } = await outcome(client.run(h, "zonalMean", [0] as never));
    assert.strictEqual((err as { code?: string }).code, "closed");
  });

  test("a handle closed while its call waited is refused, and the queue moves on", async () => {
    const { client, workers, h } = setUp();
    const other = handle();
    client.register(other, { store: "/store" });
    const first = client.run(other, "zonalMean", [0] as never);
    const waiting = outcome(client.run(h, "zonalMean", [0] as never));
    const after = client.run(other, "zonalMean", [1] as never);
    client.forget(h);
    workers[0].answer("first");
    assert.strictEqual(await first, "first");
    const { err } = await waiting;
    assert.strictEqual((err as { code?: string }).code, "closed");
    await tick();
    workers[0].answer("after");
    assert.strictEqual(await after, "after");
  });

  test("dispose ends the worker and rejects what waits", async () => {
    const { client, workers, h } = setUp();
    const a = outcome(client.run(h, "zonalMean", [0] as never));
    const b = outcome(client.run(h, "zonalMean", [1] as never));
    client.dispose();
    assert.ok(workers[0].terminated);
    for (const { err } of [await a, await b]) assert.strictEqual((err as { code?: string }).code, "closed");
  });
});
