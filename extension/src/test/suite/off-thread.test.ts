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
  ENDED_WORKER_WAIT_MS,
  fromWire,
  isCanceled,
  isSuperseded,
  MAX_LEAKED_WORKERS,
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

/** A stand-in clock: the timers set, which a test fires by hand. */
interface FakeTimer {
  ms: number;
  run(): void;
  stopped: boolean;
}

function setUp(blocking = false): {
  client: WorkerOffThread<OffThreadHandle>;
  workers: FakeWorker[];
  h: OffThreadHandle;
  timers: FakeTimer[];
} {
  const workers: FakeWorker[] = [];
  const timers: FakeTimer[] = [];
  const client = new WorkerOffThread<OffThreadHandle>(
    () => {
      const w = new FakeWorker();
      w.blocking = blocking;
      workers.push(w);
      return w;
    },
    (run, ms) => {
      const timer: FakeTimer = { ms, run, stopped: false };
      timers.push(timer);
      return () => (timer.stopped = true);
    },
  );
  const h = handle();
  client.register(h, { bytes: new Uint8Array([1, 2, 3]) });
  return { client, workers, h, timers };
}

/** Fire the one timer still set. */
function fire(timers: FakeTimer[]): FakeTimer {
  const set = timers.filter((t) => !t.stopped);
  assert.strictEqual(set.length, 1, "one timer is set");
  set[0].stopped = true;
  set[0].run();
  return set[0];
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

  test("after a cancel the next call starts at once; rapid cancels leave at most two workers alive", async () => {
    const { client, workers, h, timers } = setUp(true);
    const alive = () => workers.filter((w) => !w.exited).length;
    // The first cancel: its worker is left to finish, and the next call
    // starts beside it at once.
    const first = new AbortController();
    const a = outcome(client.run(h, "renderGrid", [0, {}] as never, first.signal));
    first.abort(new CanceledError());
    assert.ok(isCanceled((await a).err));
    const b = client.run(h, "probePixel", [0, {}, 1, 1] as never);
    await tick();
    assert.strictEqual(workers.length, 2, "the next call does not wait for the ended worker");
    assert.strictEqual(workers[1].calls()[0].method, "probePixel");
    workers[1].answer("probe");
    assert.strictEqual(await b, "probe");
    // Then cancels in a row, each of a call that ending cannot stop.
    let most = 0;
    for (let i = 1; i <= 6; i++) {
      const asked = new AbortController();
      const p = outcome(client.run(h, "renderGrid", [i, {}] as never, asked.signal));
      await tick();
      asked.abort(new CanceledError());
      assert.ok(isCanceled((await p).err), `cancel ${i} answers at once`);
      await tick();
      most = Math.max(most, alive());
    }
    assert.ok(most <= 2, `at most two workers alive, saw ${most}`);
    assert.strictEqual(timers.filter((t) => !t.stopped).length, 1, "the next worker waits for the first ended one");
    const next = client.run(h, "probePixel", [0, {}, 1, 1] as never);
    await tick();
    const before = workers.length;
    workers[0].finish();
    await tick();
    assert.strictEqual(workers.length, before + 1, "and starts once it exits");
    assert.ok(timers.every((t) => t.stopped), "with the wait stopped");
    workers[workers.length - 1].answer("probe");
    assert.strictEqual(await next, "probe");
    assert.strictEqual(client.leakedWorkers, 0);
  });

  test("an ended worker that never exits is waited for 5 s, two are left running at most, then calls are refused", async () => {
    const { client, workers, h, timers } = setUp(true);
    const cancelRunning = async (i: number) => {
      const asked = new AbortController();
      const p = outcome(client.run(h, "renderGrid", [i, {}] as never, asked.signal));
      await tick();
      asked.abort(new CanceledError());
      assert.ok(isCanceled((await p).err), `cancel ${i}`);
      await tick();
    };
    await cancelRunning(0);
    await cancelRunning(1);
    // Two ended workers that never exit: the next call waits for the first.
    const c = client.run(h, "probePixel", [0, {}, 1, 1] as never);
    await tick();
    assert.strictEqual(workers.length, 2, "no third worker yet");
    const timer = fire(timers);
    assert.strictEqual(timer.ms, ENDED_WORKER_WAIT_MS);
    assert.strictEqual(ENDED_WORKER_WAIT_MS, 5_000, "five seconds");
    assert.strictEqual(client.leakedWorkers, 1, "then it is left running, untracked");
    await tick();
    assert.strictEqual(workers.length, 3, "and the call goes on in a new worker");
    workers[2].answer("c");
    assert.strictEqual(await c, "c");

    await cancelRunning(2);
    const d = client.run(h, "probePixel", [0, {}, 1, 1] as never);
    await tick();
    fire(timers);
    assert.strictEqual(client.leakedWorkers, 2);
    await tick();
    workers[workers.length - 1].answer("d");
    assert.strictEqual(await d, "d");

    // With two left running and two more ending, calls are refused.
    await cancelRunning(3);
    const e = outcome(client.run(h, "probePixel", [0, {}, 1, 1] as never));
    await tick();
    fire(timers);
    assert.strictEqual(client.leakedWorkers, MAX_LEAKED_WORKERS, "no third is left running");
    assert.strictEqual((await e).err && (((await e).err as { code?: string }).code), "worker_stuck");
    const f = await outcome(client.run(h, "probePixel", [0, {}, 1, 1] as never));
    assert.strictEqual((f.err as { code?: string }).code, "worker_stuck", "a new call is refused at once");
    assert.match((f.err as Error).message, /Reload Window/);
    const alive = workers.filter((w) => !w.exited).length;
    assert.ok(alive <= MAX_LEAKED_WORKERS + 2, `${alive} threads at most`);

    // One of them exits: calls start again.
    const spawned = workers.length;
    workers[workers.length - 2].finish();
    await tick();
    const g = client.run(h, "probePixel", [0, {}, 1, 1] as never);
    await tick();
    assert.strictEqual(workers.length, spawned + 1, "a new worker starts");
    workers[workers.length - 1].answer("g");
    assert.strictEqual(await g, "g");
    client.dispose();
  });

  test("a left-running worker that exits while calls are refused lets them start again", async () => {
    const { client, workers, h, timers } = setUp(true);
    const cancelRunning = async (i: number) => {
      const asked = new AbortController();
      const p = outcome(client.run(h, "renderGrid", [i, {}] as never, asked.signal));
      await tick();
      asked.abort(new CanceledError());
      assert.ok(isCanceled((await p).err), `cancel ${i}`);
      await tick();
    };
    const answered = async (label: string) => {
      const p = client.run(h, "probePixel", [0, {}, 1, 1] as never);
      await tick();
      if (timers.some((t) => !t.stopped)) fire(timers);
      await tick();
      workers[workers.length - 1].answer(label);
      assert.strictEqual(await p, label);
    };
    // Two left running, two more ending: calls are refused.
    await cancelRunning(0);
    await cancelRunning(1);
    await answered("c");
    await cancelRunning(2);
    await answered("d");
    await cancelRunning(3);
    const e = outcome(client.run(h, "probePixel", [0, {}, 1, 1] as never));
    await tick();
    fire(timers);
    assert.strictEqual(((await e).err as { code?: string }).code, "worker_stuck", "the waiting call is refused");
    const refused = await outcome(client.run(h, "probePixel", [0, {}, 1, 1] as never));
    assert.strictEqual((refused.err as { code?: string }).code, "worker_stuck");
    assert.strictEqual(client.leakedWorkers, 2);

    // The first one left running exits at last: it is no longer counted,
    // and the next call waits out the 5 s for an ending one, which is then
    // left running in its place, and goes on.
    workers[0].finish();
    await tick();
    assert.strictEqual(client.leakedWorkers, 1, "the exited one is no longer counted");
    const spawned = workers.length;
    let ended = false;
    const next = client.run(h, "probePixel", [0, {}, 1, 1] as never);
    void next.then(
      () => (ended = true),
      () => (ended = true),
    );
    await tick();
    assert.ok(!ended, "the next call is not refused: it waits");
    fire(timers);
    await tick();
    assert.strictEqual(workers.length, spawned + 1, "a new worker starts");
    workers[workers.length - 1].answer("next");
    assert.strictEqual(await next, "next");
    client.dispose();
  });

  test("dispose during the wait for an ended worker stops the wait; nothing starts after", async () => {
    const { client, workers, h, timers } = setUp(true);
    for (let i = 0; i < 2; i++) {
      const asked = new AbortController();
      const p = outcome(client.run(h, "renderGrid", [i, {}] as never, asked.signal));
      await tick();
      asked.abort(new CanceledError());
      await p;
      await tick();
    }
    const waiting = outcome(client.run(h, "probePixel", [0, {}, 1, 1] as never));
    await tick();
    assert.strictEqual(timers.filter((t) => !t.stopped).length, 1, "the wait has begun");
    client.dispose();
    assert.strictEqual(((await waiting).err as { code?: string }).code, "closed");
    assert.ok(timers.every((t) => t.stopped), "dispose stops the wait");
    // Should a timer fire all the same, it starts nothing and throws nothing.
    const spawned = workers.length;
    for (const t of timers) assert.doesNotThrow(() => t.run());
    await tick();
    assert.strictEqual(workers.length, spawned, "no worker starts after dispose");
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

  test("an addon error (#1072) crosses the thread with every field it has on the main thread", () => {
    // Built as the addon throws one (`RenderError::throw`): an `Error` whose
    // name, wire fields, `rangeRefusal`, `help` and `cause` are all ordinary
    // properties set on it. `not_fetched` is the one with `keys`.
    const thrown = new Error("the store's chunks c/0/0 and c/0/1 have not been fetched");
    const set = (key: string, value: unknown) => Object.defineProperty(thrown, key, {
      value, writable: true, enumerable: true, configurable: true,
    });
    set("name", "FieldglassError");
    set("code", "not_fetched");
    set("location", { messageIndex: null, fieldInMessage: null, byteOffset: null, section: null, template: null, variable: "air" });
    set("keys", ["air/c/0/0", "air/c/0/1"]);
    set("detail", "2 chunks");
    set("rangeRefusal", null);
    set("help", "Fetch the keys listed in `keys`, then ask again.");
    set("cause", new Error("chunk air/c/0/0 is not in the store"));

    const back = fromWire(structuredClone(toWire(thrown))) as Error & Record<string, unknown>;
    assert.ok(back instanceof Error);
    for (const key of ["name", "message", "code", "location", "keys", "detail", "rangeRefusal", "help"]) {
      assert.deepStrictEqual(back[key], (thrown as unknown as Record<string, unknown>)[key], key);
    }
    assert.ok(back.cause instanceof Error, "the cause is an Error");
    assert.strictEqual((back.cause as Error).message, "chunk air/c/0/0 is not in the store");
    // The same own keys, in either order, as on the main thread.
    assert.deepStrictEqual(Object.keys(back).sort(), Object.keys(thrown).sort());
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
