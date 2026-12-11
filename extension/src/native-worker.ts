// The worker thread that runs the long native calls (#1060).
//
// It loads its own copy of the addon and opens its own handle on each file the
// host sends it, from the same bytes or the same store directory. It runs one
// call at a time, as the host sends them (`WorkerOffThread`), and answers
// each. The host ends this thread to cancel the call it is running.

import { parentPort } from "worker_threads";

import type { FieldglassNative, Handle } from "./native";
import { nativeModulePath } from "./native-path";
import { OFF_THREAD_METHODS, toWire, type FromWorker, type ToWorker } from "./off-thread";

const port = parentPort;
if (!port) throw new Error("native-worker.js runs only as a worker thread");

let native: FieldglassNative | undefined;
let loadError: unknown;
try {
  // The path is built from a closed set of platform/arch tokens, as
  // `loadNative` builds it: never user input.
  // eslint-disable-next-line @typescript-eslint/no-require-imports, security/detect-non-literal-require
  native = require(nativeModulePath()) as FieldglassNative;
} catch (err) {
  loadError = err;
}

const METHODS: ReadonlySet<string> = new Set(OFF_THREAD_METHODS);

/** Each file's handle, or why it did not open. */
const handles = new Map<number, Handle | { failed: unknown }>();

function handleFor(file: number): Handle {
  const h = handles.get(file);
  if (!h) throw Object.assign(new Error("the file is closed"), { code: "closed" });
  if ("failed" in h) throw h.failed;
  return h;
}

port.on("message", (m: ToWorker) => {
  switch (m.kind) {
    case "open": {
      try {
        if (!native) throw loadError;
        const h = "bytes" in m.source ? native.open(m.source.bytes) : native.openStore(m.source.store);
        handles.set(m.file, h);
      } catch (err) {
        handles.set(m.file, { failed: err });
      }
      return;
    }
    case "close": {
      const h = handles.get(m.file);
      handles.delete(m.file);
      if (h && !("failed" in h)) h.close();
      return;
    }
    case "call": {
      let reply: FromWorker;
      try {
        if (!METHODS.has(m.method)) throw new Error(`${m.method} is not run off the host's thread`);
        const h = handleFor(m.file);
        const call = h[m.method] as (...args: unknown[]) => unknown;
        reply = { id: m.id, ok: true, value: call.apply(h, m.args) };
      } catch (err) {
        reply = { id: m.id, ok: false, error: toWire(err) };
      }
      try {
        port.postMessage(reply);
      } catch (err) {
        // An answer that does not clone is a failure of this call, not of
        // the thread.
        port.postMessage({ id: m.id, ok: false, error: toWire(err) } satisfies FromWorker);
      }
      return;
    }
  }
});
