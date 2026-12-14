// The provider's half of the default palettes (#1972): filling what the user
// left unset, as `PaletteDefault::apply_to_render` does in Rust. The cases
// are that function's own unit test's.

import * as assert from "assert";

import type { PaletteDefault } from "../../api.generated";
import type { RenderOptions } from "../../native";
import { paletteDefaultOf, paletteNoteFor, withPaletteDefault } from "../../palette-default";

const DIFF: PaletteDefault = {
  colormap: "balance",
  reason: "difference",
  rangeMin: null,
  rangeMax: null,
  rangeCenter: 0,
  note: "diverging, centered on 0: difference",
};
const DIR: PaletteDefault = {
  colormap: "phase",
  reason: "direction",
  rangeMin: 0,
  rangeMax: 360,
  rangeCenter: null,
  note: "cyclic: direction",
};
const BASE: RenderOptions = { projection: "source", resampling: "nearest" };

suite("withPaletteDefault (#1972)", () => {
  test("nothing chosen: the default's colormap and range", () => {
    assert.deepStrictEqual(withPaletteDefault(BASE, DIFF), {
      ...BASE,
      colormap: "balance",
      rangeMin: undefined,
      rangeMax: undefined,
      rangeCenter: 0,
    });
    assert.deepStrictEqual(withPaletteDefault(BASE, DIR), {
      ...BASE,
      colormap: "phase",
      rangeMin: 0,
      rangeMax: 360,
      rangeCenter: undefined,
    });
  });

  test("no default: the options as they were", () => {
    assert.strictEqual(withPaletteDefault(BASE, null), BASE);
  });

  test("a colormap or an imported table chosen is kept, and the range still filled", () => {
    const named = withPaletteDefault({ ...BASE, colormap: "plasma" }, DIR);
    assert.deepStrictEqual([named.colormap, named.rangeMin, named.rangeMax], ["plasma", 0, 360]);
    const table = withPaletteDefault({ ...BASE, colormapTable: [0, 0, 0, 255, 255, 255] }, DIFF);
    assert.strictEqual(table.colormap, undefined);
    assert.strictEqual(table.rangeCenter, 0);
  });

  test("any part of a range chosen keeps the range whole, and the colormap still filled", () => {
    for (const range of [{ rangeMin: -3 }, { rangeMax: 4 }, { rangeCenter: 1 }, { rangeMin: NaN }]) {
      const out = withPaletteDefault({ ...BASE, ...range }, DIFF);
      assert.strictEqual(out.colormap, "balance");
      assert.deepStrictEqual(
        [out.rangeMin, out.rangeMax, out.rangeCenter],
        [range.rangeMin, (range as { rangeMax?: number }).rangeMax, (range as { rangeCenter?: number }).rangeCenter],
      );
    }
  });

  test("a log10 scale leaves the range to the data", () => {
    const out = withPaletteDefault({ ...BASE, scaleMode: "log10" }, DIR);
    assert.deepStrictEqual([out.colormap, out.rangeMin, out.rangeMax], ["phase", undefined, undefined]);
  });

  test("no addon: no default", () => {
    assert.strictEqual(paletteDefaultOf(undefined, { units: "degree" }), null);
    assert.strictEqual(paletteDefaultOf({ defaultPalette: () => DIR }, { units: "degree" }), DIR);
  });

  test("the note is the default's only while its colormap is drawn", () => {
    assert.strictEqual(paletteNoteFor(BASE, DIR), "cyclic: direction");
    assert.strictEqual(paletteNoteFor({ ...BASE, rangeMin: 10 }, DIR), "cyclic: direction");
    assert.strictEqual(paletteNoteFor({ ...BASE, colormap: "plasma" }, DIR), null);
    assert.strictEqual(paletteNoteFor({ ...BASE, colormapTable: [0, 0, 0] }, DIR), null);
    assert.strictEqual(paletteNoteFor(BASE, null), null);
  });
});
