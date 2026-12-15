// A variable stored as integers reads as whole numbers (#1950).
//
// `formatReading` writes every value to at least five significant figures
// (#1432), so the probe read `dset_szip`, an int32 in the committed
// `hdf5_szip2_h5repack.h5`, as `0.0000`, `19.000`, `780.00` and `799.00`
// where h5py gives 0, 19, 780 and 799. Rust now says which variables are
// whole (`VariableInfo.wholeNumbers`: an integer type with no fractional
// `scale_factor` or `add_offset`), and the probe, the color bar's labels and the Export PNG
// bar, the status line's range, the contour key and the manual range's
// pre-filled ends write them with no padding zeros. A float, a fractionally
// scaled integer and every GRIB message read exactly as before: GRIB values are
// always decoded floats and carry no such flag.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";

import {
  colorbarTicks,
  composeContourKey,
  composeProbeValue,
  composeRangeText,
  formatReading,
} from "../../render-panel";
import { loadNative } from "../../native";
import {
  classicNetcdf,
  extensionPath,
  isType,
  openEditor,
  openReal,
  provider,
} from "./real-panel";

const MINUS = "−";

/** The color bar's labels, top first, for a range from `min` to `max` (#1064). */
const barLabels = (min: number, max: number, log10: boolean, whole?: boolean) =>
  colorbarTicks({ min, max, log10, center: null, whole }).map((t) => t.text);

const one = { fullDetailValue: null, fullDetailTruncation: null };
const fixtures = () => path.join(extensionPath(), "..", "crates", "fieldglass-netcdf", "tests", "fixtures");
/** The value part of a probe readout, `coordinates · value · grid i,j`. */
const valueOf = (text: string) => text.split(" · ").slice(-2)[0];

suite("An integer variable reads as whole numbers (#1950)", function () {
  this.timeout(120_000);

  test("whole numbers read with no padding zeros, in every readout", () => {
    // The issue's corners of dset_szip: not 0.0000, 19.000, 780.00, 799.00.
    for (const [v, text] of [[0, "0"], [19, "19"], [780, "780"], [799, "799"], [-7, `${MINUS}7`], [101325, "101325"]] as const) {
      assert.strictEqual(formatReading(v, 5, true), text, `probe ${v}`);
      assert.strictEqual(composeProbeValue({ value: v, ...one }, "", true), text);
    }
    assert.strictEqual(composeProbeValue({ value: 799, ...one }, "K", true), "799 K");
    assert.strictEqual(composeRangeText(0, 799, true), "range 0 … 799");
    assert.strictEqual(composeRangeText(-30, 30, true), `range ${MINUS}30 … 30`);
    assert.strictEqual(composeRangeText(null, null, true), "no values");
    assert.deepStrictEqual(barLabels(0, 800, false, true), ["800", "600", "400", "200", "0"]);
    // A flat range is one label.
    assert.deepStrictEqual(barLabels(5, 5, false, true), ["5"]);
    // A tick between is written with no padding, and only whole values are
    // ticked: a 0/1 mask has its two ends alone (#1064).
    assert.deepStrictEqual(barLabels(0, 5, false, true), ["5", "4", "3", "2", "1", "0"]);
    assert.deepStrictEqual(barLabels(0, 1, false, true), ["1", "0"]);
    assert.strictEqual(composeContourKey(10, 0, 799, "", true), "Contours every 10 · 0 … 799");
    assert.strictEqual(composeContourKey(null, 5, 5, "", true), "No contours · 5");
  });

  test("a float and a scaled integer read as they did", () => {
    // `whole` unset is what a GRIB message, a float variable and a scaled
    // integer send: the padding zeros stay (#1432, #1450).
    for (const whole of [undefined, false]) {
      assert.strictEqual(formatReading(799, 5, whole), "799.00");
      assert.strictEqual(formatReading(0, 5, whole), "0.0000");
      assert.strictEqual(composeProbeValue({ value: 799, ...one }, "", whole), "799.00");
      assert.strictEqual(composeRangeText(0, 799, whole), "range 0.000 … 799.0");
      assert.deepStrictEqual(barLabels(0, 5, false, whole), ["5.000", "4.000", "3.000", "2.000", "1.000", "0.000"]);
    }
    // A fraction, as a scaled integer unpacks to one.
    assert.strictEqual(formatReading(287.45, 5, false), "287.45");
    assert.strictEqual(formatReading(-12.3456, 5, false), `${MINUS}12.346`);
    // A value no figures can trim, and one that is not a number, read as before.
    assert.strictEqual(formatReading(1.5e-7, 5, true), `1.5000e${MINUS}7`);
    // A whole number past 2^53 stays in exponent form, not padded with zeros.
    assert.strictEqual(formatReading(1.8446744073709552e19, 5, true), "1.8447e+19");
    assert.strictEqual(formatReading(Number.NaN, 5, true), "NaN");
  });

  test("the probe, color bar, status line and manual range of an integer variable", async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1950-"));
    const file = path.join(dir, "szip2.h5");
    fs.copyFileSync(path.join(fixtures(), "hdf5_szip2_h5repack.h5"), file);
    const p = await provider();
    const editor = await openEditor(p, file);
    const panel = await openReal(p, () => editor.send({ type: "renderVariable", variableIndex: 0 }));
    try {
      const drawn = await panel.waitSent(isType("gridReady"), 0, "dset_szip drawn");
      assert.strictEqual(drawn.wholeNumbers, true, "an unscaled int32 is sent as whole numbers");
      assert.deepStrictEqual([drawn.usedMin, drawn.usedMax], [0, 799]);
      const shown = await panel.drive([]);
      assert.deepStrictEqual(shown.colorbarLabels, ["0", "799"]);
      assert.ok(shown.status.includes("range 0 … 799"), shown.status);
      assert.deepStrictEqual(shown.rangeFields, ["0", "799"], "the pre-filled ends");

      // The four corners of the plane, as h5py reads them: 0, 19, 780, 799.
      const seen = new Set<number>();
      for (const [fy, fx] of [[0.02, 0.02], [0.02, 0.98], [0.98, 0.02], [0.98, 0.98]]) {
        const from = panel.sent.length;
        await panel.probe(fy, fx);
        const reply = await panel.waitSent(isType("probeResult"), from, "the probe");
        const value = reply.result.value as number;
        seen.add(value);
        const text = (await panel.drive([])).probe;
        assert.ok(text.includes(`${value} · grid `), `readout "${text}" reads ${value}`);
        assert.ok(!valueOf(text).includes("."), `no decimals in "${text}"`);
      }
      assert.deepStrictEqual([...seen].sort((a, b) => a - b), [0, 19, 780, 799]);
    } finally {
      panel.dispose();
      editor.close();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a float variable and a scaled integer keep their decimals in the panel", async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1950-"));
    const packed = path.join(dir, "cf_packed_data.nc");
    fs.copyFileSync(path.join(fixtures(), "cf_packed_data.nc"), packed);
    const floats = path.join(dir, "floats.nc");
    fs.writeFileSync(
      floats,
      classicNetcdf([["y", 4], ["x", 4]], [{ name: "t", dims: ["y", "x"], attrs: {}, values: Array.from({ length: 16 }, (_, i) => 100 + i * 50) }]),
    );
    const p = await provider();
    try {
      // `temp` is the packed int16, the file's only renderable array.
      for (const [name, file] of [["a scaled int16", packed], ["a float64", floats]] as const) {
        const editor = await openEditor(p, file);
        const panel = await openReal(p, () => editor.send({ type: "renderVariable", variableIndex: 0 }));
        try {
          const drawn = await panel.waitSent(isType("gridReady"), 0, `${name} drawn`);
          assert.strictEqual(drawn.wholeNumbers, false, name);
          // The first cell that holds a value: the packed fixture has masked ones.
          let value = "no data";
          for (const [fy, fx] of [[0.5, 0.5], [0.1, 0.1], [0.1, 0.9], [0.9, 0.1], [0.9, 0.9], [0.3, 0.7]]) {
            if (value !== "no data") break;
            const from = panel.sent.length;
            await panel.probe(fy, fx);
            await panel.waitSent(isType("probeResult"), from, "the probe");
            value = valueOf((await panel.drive([])).probe);
          }
          const text = value;
          assert.ok(/\d\.\d/.test(value), `${name} reads with its decimals: "${text}"`);
        } finally {
          panel.dispose();
          editor.close();
        }
      }
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("switching variables in one panel follows the variable drawn", async () => {
    // One file with an int32 `ints` and a float64 `floats` holding whole
    // values, 100 to 250: the page's `WHOLE` is set again by every render, so
    // the readouts follow the variable on screen and not the one the page
    // was written for.
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1950-"));
    const file = path.join(dir, "ints-and-floats.nc");
    const values = Array.from({ length: 16 }, (_, i) => 100 + i * 10);
    fs.writeFileSync(
      file,
      classicNetcdf([["y", 4], ["x", 4]], [
        { name: "ints", dims: ["y", "x"], attrs: {}, values, int: true },
        { name: "floats", dims: ["y", "x"], attrs: {}, values },
      ]),
    );
    const native = loadNative();
    assert.ok(native, "native binding required");
    const listed = native.open(fs.readFileSync(file)).variables();
    const index = (name: string) => listed.find((v) => v.name === name)!.index;
    assert.deepStrictEqual(listed.map((v) => [v.name, v.wholeNumbers]), [["ints", true], ["floats", false]]);
    const p = await provider();
    const editor = await openEditor(p, file);
    const panel = await openReal(p, () => editor.send({ type: "renderVariable", variableIndex: index("ints") }));
    try {
      await panel.waitSent(isType("gridReady"), 0, "ints drawn");
      const read = async (name: string, whole: boolean) => {
        let from = panel.sent.length;
        await panel.drive([{ id: "slice-variable", value: index(name) }]);
        const drawn = await panel.waitSent(isType("gridReady"), from, `${name} drawn`);
        assert.strictEqual(drawn.wholeNumbers, whole, name);
        from = panel.sent.length;
        await panel.probe(0.9, 0.9);
        await panel.waitSent(isType("probeResult"), from, "the probe");
        const state = await panel.drive([]);
        const probed = valueOf(state.probe);
        const decimals = (t: string) => /\d\.\d/.test(t);
        assert.strictEqual(decimals(probed), !whole, `${name}: probe "${probed}"`);
        assert.strictEqual(decimals(state.status), !whole, `${name}: status "${state.status}"`);
        assert.strictEqual(state.colorbarLabels.some(decimals), !whole, `${name}: color bar ${state.colorbarLabels}`);
      };
      await read("floats", false);
      await read("ints", true);
      await read("floats", false);
    } finally {
      panel.dispose();
      editor.close();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});
