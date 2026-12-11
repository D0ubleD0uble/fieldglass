// The long native calls, run off the extension host's thread (#1060).
//
// Every napi call is synchronous, and the extension host runs every
// extension in the window on one thread, so a render that takes seconds froze
// all of them. The owner's decision on #1060: a worker thread that owns the
// addon now, and napi `AsyncTask`s later. The worker needs no change to Rust,
// and Cancel can always work: the call rejects at once, the worker is ended,
// and the next call starts at once in a new one, which opens its files again.
// Node cannot interrupt native code, so the ended worker runs its call to the
// end before its thread exits (a Mollweide render canceled 100 ms in exited
// about a second later). How many may be left doing that is bounded: see
// {@link WorkerOffThread}.
//
// The provider calls through {@link OffThread} alone: a request in, a promise
// out, and an `AbortSignal` to cancel it. An `AsyncTask` binding can replace
// the worker behind that interface without touching a call site.
//
// No `vscode` here: the worker loads this file, and the unit tests run it in
// plain Node.

/** The handle calls that decode or draw a field, which run off the host's
 *  thread. The calls that only list a file (`count`, `messageListing`,
 *  `variables`, `sliceGrid`, `axisValues`, …) stay on it: they read what the
 *  handle indexed when it opened. */
export const OFF_THREAD_METHODS = [
  "renderGrid",
  "projectOverlay",
  "projectContours",
  "projectVectors",
  "probePixel",
  "zonalMean",
  "decodeLine",
  "decodeLineCombined",
  "exportCsv",
] as const;

export type OffThreadMethod = (typeof OFF_THREAD_METHODS)[number];

/** The handle methods {@link OffThread} runs, as the addon's `Handle`
 *  declares them. Generic so the unit tests can use a stand-in. */
export type OffThreadHandle = {
  [M in OffThreadMethod]: (...args: never[]) => unknown;
};

/** Where a handle's file comes from, so another thread can open it too. */
export type HandleSource = { bytes: Uint8Array } | { store: string };

/** Why a call was given up: the user canceled it, or a newer request of the
 *  same kind replaced it. `code` is `"canceled"` either way, so a host tells
 *  it apart from a decode failure by the code, as it does every refusal the
 *  addon raises (#1072 will give every failure such a code). */
export class CanceledError extends Error {
  readonly code = "canceled";
  /** A newer request replaced this one: nobody is waiting for its answer. */
  readonly superseded: boolean;

  constructor(superseded = false) {
    super(superseded ? "replaced by a newer request" : "canceled");
    this.name = "CanceledError";
    this.superseded = superseded;
  }
}

/** Whether `err` is a {@link CanceledError}, or any error carrying its code. */
export function isCanceled(err: unknown): boolean {
  return typeof err === "object" && err !== null && (err as { code?: unknown }).code === "canceled";
}

/** Whether `err` says a newer request replaced the one it ends. */
export function isSuperseded(err: unknown): boolean {
  return err instanceof CanceledError && err.superseded;
}

/** Long handle calls with a promise for each, and an `AbortSignal` to cancel.
 *
 *  `signal` follows the WHATWG rules, as the reserved `*Async` names will
 *  (docs/architecture/planned/04-hosts.md): a signal already aborted rejects at
 *  once, and an abort rejects at once with `signal.reason`. Abort with a
 *  {@link CanceledError} whose `superseded` is set when a newer call replaces
 *  this one: the work may then run to its end, and only its answer is
 *  dropped. Any other reason stops the work. */
export interface OffThread<H extends OffThreadHandle> {
  /** `handle[method](...args)`, run elsewhere. */
  run<M extends OffThreadMethod>(
    handle: H,
    method: M,
    args: Parameters<H[M]>,
    signal?: AbortSignal,
  ): Promise<ReturnType<H[M]>>;
  /** Say where `handle`'s file comes from, once, before the first `run` on
   *  it. A second call for the same handle is ignored. */
  register(handle: H, source: HandleSource): void;
  /** `handle` has been closed: let go of its file. */
  forget(handle: H): void;
  /** Stop: every call still waiting rejects. */
  dispose(): void;
}

// ---------------------------------------------------------------------------
// The messages between the host and the worker
// ---------------------------------------------------------------------------

/** What the host posts the worker. `file` numbers a handle's file for the
 *  host's lifetime: a new worker sees the same numbers. */
export type ToWorker =
  | { kind: "open"; file: number; source: HandleSource }
  | { kind: "close"; file: number }
  | { kind: "call"; id: number; file: number; method: OffThreadMethod; args: unknown[] };

/** An error as it crosses the thread: its message, its name, its own fields
 *  and its `cause`, which a structured clone of an `Error` drops or flattens.
 *  The addon's errors (#1072) are `Error`s named `FieldglassError` whose
 *  fields are their own: `code`, `location`, `keys`, `detail`, `help`,
 *  `rangeRefusal`, and `cause`, an `Error` set as an ordinary property. */
export interface WireError {
  message: string;
  name?: string;
  fields: Record<string, unknown>;
  cause?: WireError;
  /** `cause` was an ordinary (enumerable) property, as the addon sets it,
   *  not the hidden one `new Error(message, { cause })` makes. */
  causeEnumerable?: boolean;
}

/** What the worker posts back: the answer to call `id`. */
export type FromWorker =
  | { id: number; ok: true; value: unknown }
  | { id: number; ok: false; error: WireError };

/** How many `cause`s deep an error crosses the thread; a deeper chain, or a
 *  loop, is cut there. */
const WIRE_CAUSE_DEPTH = 4;

export function toWire(err: unknown, depth = 0): WireError {
  if (!(err instanceof Error)) return { message: String(err), fields: {} };
  const fields = Object.fromEntries(
    Object.entries(err).filter(([key]) => key !== "stack" && key !== "cause" && key !== "name"),
  );
  const wire: WireError = { message: err.message, fields };
  if (err.name !== "Error") wire.name = err.name;
  const cause = (err as { cause?: unknown }).cause;
  if (cause !== undefined && depth < WIRE_CAUSE_DEPTH) {
    wire.cause = toWire(cause, depth + 1);
    if (Object.prototype.propertyIsEnumerable.call(err, "cause")) wire.causeEnumerable = true;
  }
  return wire;
}

/** The error `wire` was, rebuilt on this side in the same shape: an `Error`
 *  with the same name, own fields and cause. The addon's `FieldglassError`
 *  (#1072) is such an `Error`, not a class of its own, so nothing more is
 *  needed for it; should it become a class, it is rebuilt as one here. */
export function fromWire(wire: WireError): Error {
  const err = Object.assign(new Error(wire.message), wire.fields);
  if (wire.name) err.name = wire.name;
  if (wire.cause) {
    // An ordinary property when it was one (the addon's), else hidden, as
    // `new Error(message, { cause })` makes it.
    Object.defineProperty(err, "cause", {
      value: fromWire(wire.cause),
      writable: true,
      configurable: true,
      enumerable: wire.causeEnumerable === true,
    });
  }
  return err;
}

// ---------------------------------------------------------------------------
// The worker client
// ---------------------------------------------------------------------------

/** What the client needs of a `worker_threads` `Worker`. */
export interface WorkerLike {
  postMessage(message: ToWorker): void;
  terminate(): unknown;
  on(event: "message", listener: (message: FromWorker) => void): unknown;
  on(event: "error", listener: (err: Error) => void): unknown;
  on(event: "exit", listener: (code: number) => void): unknown;
}

// `canceled`, `worker_stopped` and `worker_stuck` are the host's own codes.
// Rust's `Error::code()` names none of them, and must not: a host tells these
// apart from the addon's refusals by the code alone. `closed` is the addon's
// own code, used here for the same refusal.

/** How long a new worker waits for an ended one to exit, when another ended
 *  one is still finishing its call, before it stops waiting for it. */
export const ENDED_WORKER_WAIT_MS = 5_000;

/** How many ended workers may be left running, untracked, before calls are
 *  refused rather than started beside them. */
export const MAX_LEAKED_WORKERS = 2;

/** Calls are refused: canceled drawings are still running in threads that
 *  did not exit, and starting more beside them would pile up. */
export function workerStuck(): Error {
  return Object.assign(
    new Error(
      "A canceled drawing is still running and holds up the next one. " +
        "Run Developer: Reload Window to stop it.",
    ),
    { code: "worker_stuck" },
  );
}

/** The worker stopped without being asked to: it threw outside a call, or its
 *  thread ended. The call it was running rejects with this. */
export function workerStopped(cause: string): Error {
  return Object.assign(new Error(`the decoding thread stopped (${cause})`), { code: "worker_stopped" });
}

/** A call on a handle that has been closed, or that nobody registered. The
 *  addon refuses a call on a closed handle with the same code. */
function closedHandle(): Error {
  return Object.assign(new Error("the file is closed"), { code: "closed" });
}

interface Job {
  id: number;
  file: number;
  method: OffThreadMethod;
  args: unknown[];
  resolve(value: unknown): void;
  reject(err: unknown): void;
  /** Set once the caller has its answer (an abort): a late reply is dropped. */
  settled: boolean;
  /** Undo the abort listener. */
  unlisten(): void;
}

interface Live {
  worker: WorkerLike;
  /** The files this worker has been told to open. */
  opened: Set<number>;
  /** Ended, and no longer waited for: it did not exit in time. */
  leaked?: boolean;
}

/** Start a timer, and return what stops it. A stand-in in the unit tests. */
export type SetTimer = (run: () => void, ms: number) => () => void;

const realTimer: SetTimer = (run, ms) => {
  const t = setTimeout(run, ms);
  return () => clearTimeout(t);
};

/** {@link OffThread} over one worker thread that owns the addon.
 *
 *  Calls run one at a time, in the order asked, so the worker is only ever
 *  sent the call it is to run now. Aborting a call that waits removes it.
 *  Aborting the call the worker is running ends the worker, unless a newer
 *  call superseded it: then the worker runs it to its end and its answer is
 *  dropped. A cancel also ends a worker still busy with such a call, since
 *  nobody waits for it. A worker that ends, asked to or not, is replaced at the
 *  next call, and that one opens its files again from their sources. The call
 *  it was running is not sent again: a call that ended a worker could end the
 *  next.
 *
 *  An ended worker finishes its native call before its thread exits, holding
 *  a core and its own copy of each file it opened. One may do that beside the
 *  live worker, so the calls after a Cancel start at once. When a second
 *  would be ended while one still is, the next worker waits for the first to
 *  exit, for {@link ENDED_WORKER_WAIT_MS} at most; then it stops waiting for
 *  it (the worker is counted as leaked, and logged) and goes on. A leaked
 *  worker that exits later is no longer counted. With
 *  {@link MAX_LEAKED_WORKERS} leaked and two more ending, calls are refused
 *  with {@link workerStuck} until one of them exits, rather than waiting for
 *  ever.
 */
export class WorkerOffThread<H extends OffThreadHandle> implements OffThread<H> {
  private readonly files = new Map<H, number>();
  private readonly sources = new Map<number, HandleSource>();
  private nextFile = 1;
  private nextId = 1;
  private readonly waiting: Job[] = [];
  private running: Job | null = null;
  private live: Live | null = null;
  /** Workers that were ended and have not exited yet, oldest first. */
  private readonly ending: Live[] = [];
  /** Ended workers no longer waited for, still running. */
  private leaked = 0;
  /** Stops the wait for the oldest ending worker, while one runs. */
  private stopWait: (() => void) | null = null;
  /** Calls are refused with {@link workerStuck}. */
  private stuck = false;
  private disposed = false;

  /** `spawn` starts a worker: `native-worker.js` in a `Worker`, or a stand-in.
   *  `setTimer` is a stand-in clock for the tests. */
  constructor(
    private readonly spawn: () => WorkerLike,
    private readonly setTimer: SetTimer = realTimer,
  ) {}

  register(handle: H, source: HandleSource): void {
    if (this.files.has(handle)) return;
    const file = this.nextFile++;
    this.files.set(handle, file);
    this.sources.set(file, source);
  }

  forget(handle: H): void {
    const file = this.files.get(handle);
    if (file === undefined) return;
    this.files.delete(handle);
    this.sources.delete(file);
    const live = this.live;
    if (live?.opened.delete(file)) live.worker.postMessage({ kind: "close", file });
  }

  run<M extends OffThreadMethod>(
    handle: H,
    method: M,
    args: Parameters<H[M]>,
    signal?: AbortSignal,
  ): Promise<ReturnType<H[M]>> {
    if (signal?.aborted) return Promise.reject(signal.reason);
    if (this.disposed) return Promise.reject(closedHandle());
    const file = this.files.get(handle);
    if (file === undefined) return Promise.reject(closedHandle());
    return new Promise((resolve, reject) => {
      const job: Job = {
        id: this.nextId++,
        file,
        method,
        args: args as unknown[],
        resolve: resolve as (value: unknown) => void,
        reject,
        settled: false,
        unlisten: () => undefined,
      };
      if (signal) {
        const onAbort = () => this.abort(job, signal.reason);
        signal.addEventListener("abort", onAbort, { once: true });
        job.unlisten = () => signal.removeEventListener("abort", onAbort);
      }
      this.waiting.push(job);
      this.pump();
    });
  }

  dispose(): void {
    this.disposed = true;
    const jobs = [...(this.running ? [this.running] : []), ...this.waiting.splice(0)];
    this.running = null;
    this.retire();
    this.stopWait?.();
    this.stopWait = null;
    for (const job of jobs) this.settle(job, false, closedHandle());
  }

  /** How many ended workers are no longer waited for, for tests. */
  get leakedWorkers(): number {
    return this.leaked;
  }

  /** How many calls wait or run, for tests. */
  get pending(): number {
    return this.waiting.length + (this.running && !this.running.settled ? 1 : 0);
  }

  private abort(job: Job, reason: unknown): void {
    if (job.settled) return;
    const at = this.waiting.indexOf(job);
    if (at >= 0) {
      this.waiting.splice(at, 1);
      this.settle(job, false, reason);
    } else if (job === this.running) {
      this.settle(job, false, reason);
    } else {
      return;
    }
    // Superseded: the worker runs it to its end, which `pump` waits for.
    if (isSuperseded(reason)) return;
    // Canceled. A call the worker runs that nobody waits for any more (this
    // one, or one a newer call superseded before this cancel) is given up
    // on: a synchronous native call cannot be stopped, so its thread is
    // ended, and the calls that wait go to a new one.
    if (this.running?.settled) {
      this.running = null;
      this.retire();
      this.pump();
    }
  }

  private settle(job: Job, ok: boolean, value: unknown): void {
    if (job.settled) return;
    job.settled = true;
    job.unlisten();
    if (ok) job.resolve(value);
    else job.reject(value);
  }

  /** Send the next call, if the worker is free. */
  private pump(): void {
    if (this.running || this.disposed) return;
    if (this.ending.length >= 2) {
      // Two ended workers still finishing: no third thread until one exits.
      if (this.stuck) {
        for (const job of this.waiting.splice(0)) this.settle(job, false, workerStuck());
        return;
      }
      this.waitForOldest();
      return;
    }
    const job = this.waiting.shift();
    if (!job) return;
    const source = this.sources.get(job.file);
    if (!source) {
      // Closed while it waited.
      this.settle(job, false, closedHandle());
      this.pump();
      return;
    }
    let live: Live;
    try {
      live = this.ensure();
      if (!live.opened.has(job.file)) {
        live.worker.postMessage({ kind: "open", file: job.file, source });
        live.opened.add(job.file);
      }
      live.worker.postMessage({ kind: "call", id: job.id, file: job.file, method: job.method, args: job.args });
    } catch (err) {
      // Nothing reached the worker: a worker that would not start, or
      // arguments that do not clone.
      this.settle(job, false, err);
      this.pump();
      return;
    }
    this.running = job;
  }

  private ensure(): Live {
    if (this.live) return this.live;
    const worker = this.spawn();
    const live: Live = { worker, opened: new Set() };
    worker.on("message", (reply) => {
      if (this.live !== live) return;
      const job = this.running;
      if (!job || reply.id !== job.id) return;
      this.running = null;
      if (reply.ok) this.settle(job, true, reply.value);
      else this.settle(job, false, fromWire(reply.error));
      this.pump();
    });
    const stopped = (cause: string) => {
      if (this.live !== live) return;
      this.live = null;
      const job = this.running;
      this.running = null;
      if (job) this.settle(job, false, workerStopped(cause));
      this.pump();
    };
    worker.on("error", (err) => stopped(err.message));
    worker.on("exit", (code) => {
      if (live.leaked) {
        live.leaked = false;
        this.leaked -= 1;
        this.stuck = false;
        this.pump();
        return;
      }
      const at = this.ending.indexOf(live);
      if (at >= 0) {
        this.ending.splice(at, 1);
        // The wait was for the oldest; a new one starts if it is still due.
        this.stopWait?.();
        this.stopWait = null;
        this.stuck = false;
        this.pump();
        return;
      }
      stopped(`exit code ${code}`);
    });
    this.live = live;
    return live;
  }

  /** End the worker, which takes its open files with it once its thread
   *  exits. */
  private retire(): void {
    const live = this.live;
    this.live = null;
    if (!live) return;
    try {
      void live.worker.terminate();
    } catch {
      // Already gone.
      return;
    }
    this.ending.push(live);
  }

  /** Wait for the oldest ended worker to exit, for {@link ENDED_WORKER_WAIT_MS}
   *  at most. Then stop waiting for it, unless {@link MAX_LEAKED_WORKERS} are
   *  already left running: then refuse the calls until one exits. */
  private waitForOldest(): void {
    if (this.stopWait) return;
    const oldest = this.ending[0];
    this.stopWait = this.setTimer(() => {
      this.stopWait = null;
      if (this.ending[0] !== oldest) {
        this.pump();
        return;
      }
      if (this.leaked < MAX_LEAKED_WORKERS) {
        this.ending.shift();
        oldest.leaked = true;
        this.leaked += 1;
        console.warn(
          `[Fieldglass] a canceled drawing's thread did not exit within ${ENDED_WORKER_WAIT_MS} ms; ` +
            `no longer waiting for it (${this.leaked} left running)`,
        );
      } else {
        this.stuck = true;
      }
      this.pump();
    }, ENDED_WORKER_WAIT_MS);
  }
}
