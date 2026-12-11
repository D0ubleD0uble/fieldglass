// The long native calls, run off the extension host's thread (#1060).
//
// Every napi call is synchronous, and the extension host runs every
// extension in the window on one thread, so a render that takes seconds froze
// all of them. The owner's decision on #1060: a worker thread that owns the
// addon now, and napi `AsyncTask`s later. The worker needs no change to Rust,
// and Cancel can always work: the call rejects at once, the worker is ended,
// and its files are opened again in the next one. Node cannot interrupt native
// code, so the ended worker runs its call to the end before its thread exits
// (a Mollweide render canceled 100 ms in exited about a second later). The
// next worker starts once it has exited, so one canceled call at most holds a
// core and a copy of the files.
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
 *  (the addon's `code`, a render's `rangeRefusal`) and its `cause`, which a
 *  structured clone of an `Error` drops or flattens. */
export interface WireError {
  message: string;
  name?: string;
  fields: Record<string, unknown>;
  cause?: WireError;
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
  if (cause !== undefined && depth < WIRE_CAUSE_DEPTH) wire.cause = toWire(cause, depth + 1);
  return wire;
}

// When #1072 gives the addon's failures a `FieldglassError` class, an error
// that crossed the thread must be rebuilt as one here, not as a plain `Error`.
export function fromWire(wire: WireError): Error {
  const err = Object.assign(new Error(wire.message), wire.fields);
  if (wire.name) err.name = wire.name;
  if (wire.cause) {
    // Not enumerable, as `new Error(message, { cause })` makes it.
    Object.defineProperty(err, "cause", { value: fromWire(wire.cause), writable: true, configurable: true });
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

// `canceled` and `worker_stopped` are the host's own codes. Rust's
// `Error::code()` names neither, and must not: a host tells these apart from
// the addon's refusals by the code alone. `closed` is the addon's own code,
// used here for the same refusal.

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
}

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
 *  a core and its own copy of each file it opened. At most one may be left
 *  doing that: while it is, no new worker starts, and the calls wait (the
 *  caller of the canceled one already has its answer).
 */
export class WorkerOffThread<H extends OffThreadHandle> implements OffThread<H> {
  private readonly files = new Map<H, number>();
  private readonly sources = new Map<number, HandleSource>();
  private nextFile = 1;
  private nextId = 1;
  private readonly waiting: Job[] = [];
  private running: Job | null = null;
  private live: Live | null = null;
  /** A worker that was ended and has not exited yet. */
  private ending: Live | null = null;
  private disposed = false;

  /** `spawn` starts a worker: `native-worker.js` in a `Worker`, or a stand-in. */
  constructor(private readonly spawn: () => WorkerLike) {}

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
    for (const job of jobs) this.settle(job, false, closedHandle());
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
    // An ended worker still finishing its call: the next starts once it exits.
    if (this.running || this.disposed || this.ending) return;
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
      if (this.ending === live) {
        this.ending = null;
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
    this.ending = live;
  }
}
