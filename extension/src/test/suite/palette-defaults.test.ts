// A difference is drawn diverging about 0 and a direction cyclic, until the
// user picks colors (#1972).
//
// Rust decides which fields have colors of their own
// (`fieldglass::default_palette`); the provider asks it for every render, and
// the page shows the colormap each answer names until the user picks one.
// Driven through the real panel and the real provider, on the fixtures
// `tools/build_palette_default_fixtures.py` writes: message 0 is a 10 m wind
// direction, messages 1 and 2 two 2 m temperatures whose difference (1 − 2)
// runs from −3 to 8 K; the NetCDF file holds the direction as `wdir`, with CF
// `standard_name = "wind_from_direction"`, a current direction declared over
// -180 to 180 as `cdir`, a wave direction with only a `long_name` as `mwd`,
// and a standard deviation of the direction, by its `cell_methods`, as
// `wdir_sd`; messages 3 to 7 are a spread, a standard deviation, a mean, a
// change over time and a probability of the direction.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";

import { loadNative } from "../../native";
import { resolveRerenderOptions } from "../../provider";
import { extensionPath, isType, type Msg, openEditor, openReal, provider, type RealPanel } from "./real-panel";

const fixture = (name: string) => path.join(extensionPath(), "..", "crates", "fieldglass", "tests", "fixtures", name);

/** A panel on a copy of the fixture `name`, opened on what `open` asks for. */
async function panelOn(name: string, open: Msg): Promise<{ panel: RealPanel; first: Msg; close: () => void }> {
  const p = await provider();
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1972-"));
  const file = path.join(dir, name);
  fs.copyFileSync(fixture(name), file);
  const editor = await openEditor(p, file);
  const panel = await openReal(p, () => editor.send(open));
  const first = await panel.waitSent(isType("gridReady"), 0, "the first render");
  return {
    panel,
    first,
    close: () => {
      panel.dispose();
      editor.close();
      fs.rmSync(dir, { recursive: true, force: true });
    },
  };
}

/** The next map drawn after `from` that `pred` holds for. */
async function drawn(panel: RealPanel, from: number, pred: (m: Msg) => boolean, what: string): Promise<Msg> {
  return panel.waitSent((m) => isType("gridReady")(m) && pred(m), from, what);
}

suite("Default palettes for a difference and a direction (#1972)", () => {
  test("a difference is drawn in balance, ±max|value| about 0, and Compare off draws as before", async () => {
    const { panel, first, close } = await panelOn("palette_defaults.grib2", { type: "decodeGrid", messageIndex: 1 });
    try {
      // A temperature has no colors of its own.
      assert.strictEqual(first.options.colormap, undefined, "the registry's default");
      assert.strictEqual(first.paletteNote, null);
      assert.strictEqual((await panel.controls())["picker-colormap"], "viridis");

      let from = panel.sent.length;
      await panel.drive([
        { id: "compare-op", value: "a_minus_b" },
        { id: "compare-field-b", value: 2 },
      ]);
      const diff = await drawn(panel, from, (m) => m.compare?.messageIndexB === 2, "the difference");
      assert.strictEqual(diff.options.colormap, "balance");
      assert.strictEqual(diff.options.rangeCenter, 0);
      // The difference runs from −3 to 8, so the range is ±8 and 0 is its middle.
      assert.ok(Math.abs(diff.usedMin + 8) < 1e-9 && Math.abs(diff.usedMax - 8) < 1e-9, `${diff.usedMin}..${diff.usedMax}`);
      assert.strictEqual(diff.paletteNote, "diverging, centered on 0: difference");
      const page = await panel.drive([]);
      assert.strictEqual((await panel.controls())["picker-colormap"], "balance", "the picker follows the map");
      assert.strictEqual(page.paletteNote, "Balance (diverging, centered on 0: difference)");
      assert.deepStrictEqual(page.pageErrors, []);

      // The contours are drawn over the map's range, which the provider
      // fills in for them too: their automatic levels are ±8's, not −3 to 8's.
      from = panel.sent.length;
      await panel.drive([{ id: "overlay-contours", checked: true }]);
      const contours = await panel.waitSent((m) => isType("contourReady")(m), from, "the difference's contours");
      const asked = panel.received.filter((m: Msg) => m && m.type === "contourRequest").pop();
      assert.ok(asked, "a contour request");
      const native = loadNative();
      assert.ok(native, "native binding required");
      const reader = native.open(fs.readFileSync(fixture("palette_defaults.grib2")));
      const target = { a: 1, b: 2, op: "a_minus_b" as const };
      const resolved = resolveRerenderOptions(asked.options ?? {});
      const centered = reader.projectContours(target, { ...resolved, rangeCenter: 0 }, null);
      const plain = reader.projectContours(target, resolved, null);
      assert.notDeepStrictEqual(Array.from(plain.segLengths), Array.from(centered.segLengths), "the range moves the levels");
      assert.deepStrictEqual(Array.from(contours.segLengths), Array.from(centered.segLengths), "the map's levels");

      // Compare off: the temperature again, in the default colors.
      from = panel.sent.length;
      await panel.drive([{ id: "compare-op", value: "" }]);
      const back = await drawn(panel, from, (m) => m.compare === null, "field A alone");
      assert.strictEqual(back.options.colormap, undefined);
      assert.ok(back.usedMin > 250, `the temperature's own range: ${back.usedMin}`);
      assert.strictEqual((await panel.controls())["picker-colormap"], "viridis");
      assert.strictEqual((await panel.drive([])).paletteNote, null);
    } finally {
      close();
    }
  });

  test("a GRIB wind direction is drawn in phase over 0 to 360", async () => {
    const { panel, first, close } = await panelOn("palette_defaults.grib2", { type: "decodeGrid", messageIndex: 0 });
    try {
      assert.strictEqual(first.options.colormap, "phase");
      assert.deepStrictEqual([first.usedMin, first.usedMax], [0, 360]);
      assert.strictEqual(first.paletteNote, "cyclic: direction");
      assert.strictEqual((await panel.controls())["picker-colormap"], "phase");
      assert.strictEqual((await panel.drive([])).paletteNote, "Phase (cyclic: direction)");
    } finally {
      close();
    }
  });

  test("a NetCDF variable whose standard name is wind_from_direction is drawn in phase", async () => {
    const native = loadNative();
    assert.ok(native, "native binding required");
    const wdir = native.open(fs.readFileSync(fixture("palette_wind_from_direction.nc")))
      .variables()
      .find((v) => v.name === "wdir");
    assert.ok(wdir, "the fixture has wdir");
    assert.strictEqual(wdir.standardName, "wind_from_direction");
    const { panel, first, close } = await panelOn("palette_wind_from_direction.nc", {
      type: "renderVariable",
      variableIndex: wdir.index,
    });
    try {
      assert.strictEqual(first.options.colormap, "phase");
      assert.deepStrictEqual([first.usedMin, first.usedMax], [0, 360]);
      assert.strictEqual((await panel.controls())["picker-colormap"], "phase");
    } finally {
      close();
    }
  });

  test("a spread, a standard deviation, a change or a probability of a direction is not drawn as one, and a mean is", async () => {
    // Messages 3 (an ensemble spread, template 4.12), 4 (a standard
    // deviation over time, 4.8), 6 (a change over time, 4.8) and 7 (a
    // probability, 4.9) keep the direction's parameter and units.
    for (const messageIndex of [3, 4, 6, 7]) {
      const { first, close } = await panelOn("palette_defaults.grib2", { type: "decodeGrid", messageIndex });
      try {
        assert.strictEqual(first.options.colormap, undefined, `message ${messageIndex}: the registry's default`);
        assert.strictEqual(first.paletteNote, null);
        assert.ok(first.usedMax <= 100, `message ${messageIndex}: its own range, ${first.usedMin}..${first.usedMax}`);
      } finally {
        close();
      }
    }
    // Message 5, the ensemble mean, is a direction.
    const { first, close } = await panelOn("palette_defaults.grib2", { type: "decodeGrid", messageIndex: 5 });
    try {
      assert.strictEqual(first.options.colormap, "phase");
    } finally {
      close();
    }
  });

  test("a NetCDF direction declared over -180 to 180 is drawn over it, and a long_name is read", async () => {
    const native = loadNative();
    assert.ok(native, "native binding required");
    const variables = native.open(fs.readFileSync(fixture("palette_wind_from_direction.nc"))).variables();
    const index = (name: string) => {
      const v = variables.find((x) => x.name === name);
      assert.ok(v, `the fixture has ${name}`);
      return v.index;
    };
    let { first, close } = await panelOn("palette_wind_from_direction.nc", {
      type: "renderVariable",
      variableIndex: index("cdir"),
    });
    try {
      assert.strictEqual(first.options.colormap, "phase");
      // -18000 to 18000 at a float 0.01: -180 to 180 within a millionth of a turn.
      assert.ok(Math.abs(first.usedMin + 180) < 1e-3 && Math.abs(first.usedMax - 180) < 1e-3, `${first.usedMin}..${first.usedMax}`);
    } finally {
      close();
    }
    ({ first, close } = await panelOn("palette_wind_from_direction.nc", {
      type: "renderVariable",
      variableIndex: index("mwd"),
    }));
    try {
      assert.strictEqual(first.options.colormap, "phase", "Mean wave direction, by its long_name");
      assert.deepStrictEqual([first.usedMin, first.usedMax], [0, 360]);
    } finally {
      close();
    }
    // `wdir_sd` is named and measured as `wdir` is, but its cell methods
    // make it a standard deviation.
    ({ first, close } = await panelOn("palette_wind_from_direction.nc", {
      type: "renderVariable",
      variableIndex: index("wdir_sd"),
    }));
    try {
      assert.strictEqual(first.options.colormap, undefined, "time: standard_deviation is no bearing");
      assert.strictEqual(first.paletteNote, null);
      assert.ok(first.usedMax < 61, `its own range, ${first.usedMin}..${first.usedMax}`);
    } finally {
      close();
    }
  });

  test("a colormap or a range the user picks replaces the default, and is kept", async () => {
    const { panel, close } = await panelOn("palette_defaults.grib2", { type: "decodeGrid", messageIndex: 0 });
    try {
      // A colormap picked: drawn in it, over the direction's range still.
      let from = panel.sent.length;
      await panel.drive([{ id: "picker-colormap", value: "plasma" }]);
      const picked = await drawn(panel, from, (m) => m.options.colormap === "plasma", "drawn in plasma");
      assert.deepStrictEqual([picked.usedMin, picked.usedMax], [0, 360]);
      assert.strictEqual(picked.paletteNote, null);
      assert.strictEqual((await panel.drive([])).paletteNote, null, "no note for the user's colors");
      const saved = (await panel.saved()) as { colormap?: { name?: string; chosen?: boolean } };
      assert.deepStrictEqual([saved.colormap?.name, saved.colormap?.chosen], ["plasma", true]);

      // A range typed: drawn over it, in the colormap picked.
      from = panel.sent.length;
      await panel.drive([
        { selector: 'input[name="range-mode"][value="manual"]', checked: true },
        { id: "range-min", value: 90 },
        { id: "range-max", value: 180 },
      ]);
      const typed = await drawn(panel, from, (m) => m.options.rangeMin === 90 && m.options.rangeMax === 180, "the range typed");
      assert.strictEqual(typed.options.colormap, "plasma");
      assert.deepStrictEqual([typed.usedMin, typed.usedMax], [90, 180]);

      // Picking the registry's first again is a choice too: viridis, sent.
      from = panel.sent.length;
      await panel.drive([{ id: "picker-colormap", value: "viridis" }]);
      await drawn(panel, from, (m) => m.options.colormap === "viridis", "drawn in viridis");
    } finally {
      close();
    }
  });

  test("a range typed for a difference keeps balance, with the other end the data's", async () => {
    const { panel, close } = await panelOn("palette_defaults.grib2", { type: "decodeGrid", messageIndex: 1 });
    try {
      let from = panel.sent.length;
      await panel.drive([
        { id: "compare-op", value: "a_minus_b" },
        { id: "compare-field-b", value: 2 },
      ]);
      await drawn(panel, from, (m) => m.compare?.messageIndexB === 2, "the difference");
      from = panel.sent.length;
      await panel.drive([
        { selector: 'input[name="range-mode"][value="manual"]', checked: true },
        { id: "range-min", value: "" },
        { id: "range-max", value: 4 },
      ]);
      const typed = await drawn(
        panel,
        from,
        (m) => m.compare?.messageIndexB === 2 && m.options.rangeMax === 4,
        "the difference over a typed max",
      );
      assert.strictEqual(typed.options.colormap, "balance");
      assert.strictEqual(typed.options.rangeCenter, undefined, "the range is the user's, whole");
      assert.ok(Math.abs(typed.usedMin + 3) < 1e-9 && typed.usedMax === 4, `${typed.usedMin}..${typed.usedMax}`);
    } finally {
      close();
    }
  });
});
