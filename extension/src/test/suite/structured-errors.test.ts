// A reader's failure crosses the addon as a structured error (#1072): the
// API's stable `code`, where in the file as data, and the reader's own error
// as `cause`, through the real built `.node`.

import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";
import * as vscode from "vscode";

import { loadNative } from "../../native";

const EXT_ID = "fieldglass.fieldglass";

function fixture(name: string): Uint8Array {
  const ext = vscode.extensions.getExtension(EXT_ID);
  assert.ok(ext, "extension is installed in the test host");
  return fs.readFileSync(
    path.join(ext.extensionPath, "src", "test", "fixtures", name),
  );
}

/** Each section of the GRIB2 message at `start`, as `[number, offset]`. */
function sections(bytes: Uint8Array, start: number): [number, number][] {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const end = start + Number(view.getBigUint64(start + 8)) - 4;
  const out: [number, number][] = [];
  for (let at = start + 16; at < end; at += view.getUint32(at))
    out.push([bytes[at + 4], at]);
  return out;
}

interface Thrown {
  name?: unknown;
  message?: unknown;
  code?: unknown;
  detail?: unknown;
  help?: unknown;
  rangeRefusal?: unknown;
  cause?: unknown;
  location?: {
    messageIndex?: unknown;
    fieldInMessage?: unknown;
    byteOffset?: unknown;
    section?: unknown;
    template?: unknown;
    variable?: unknown;
  };
}

suite("Structured errors (#1072)", () => {
  test("a short data section throws decode, says where, and keeps the reader's error as cause", () => {
    const native = loadNative();
    assert.ok(native, "native module must load");
    // Two copies of a simple-packing message; the second states 32 bits per
    // value (octet 20 of §5), so its §7 is too short for its field.
    const one = fixture("regular_latlon_surface.grib2");
    const two = new Uint8Array(one.length * 2);
    two.set(one, 0);
    two.set(one, one.length);
    const found = sections(two, one.length);
    const drs = found.find(([n]) => n === 5)?.[1];
    const ds = found.find(([n]) => n === 7)?.[1];
    assert.ok(
      drs !== undefined && ds !== undefined,
      "the fixture has §5 and §7",
    );
    two[drs + 19] = 32;

    const handle = native.open(two);
    try {
      handle.decode(0);
      let thrown: Thrown | undefined;
      try {
        handle.decode(1);
      } catch (e) {
        thrown = e as Thrown;
      }
      assert.ok(thrown, "decode(1) throws");
      assert.ok((thrown as unknown) instanceof Error, "an Error is thrown");
      assert.strictEqual(thrown.name, "FieldglassError");
      assert.strictEqual(thrown.code, "decode");
      assert.deepStrictEqual(thrown.location, {
        messageIndex: 1,
        // A message of one field: `null`, not 1 (#1840).
        fieldInMessage: null,
        byteOffset: ds,
        section: 7,
        template: "5.0",
        variable: null,
      });
      assert.strictEqual(thrown.rangeRefusal, null);
      assert.strictEqual(thrown.help, null);
      assert.ok(
        thrown.cause instanceof Error,
        "the reader's error is the cause",
      );
      const reason = (thrown.cause as Error).message;
      assert.strictEqual(thrown.detail, reason);
      assert.ok(
        typeof thrown.message === "string" &&
          thrown.message.startsWith(reason) &&
          thrown.message.includes("(at message 1, section 7"),
        String(thrown.message),
      );
    } finally {
      handle.close();
    }
  });
});
