// The NetCDF file page names a variable or dimension in a nested group the way
// the render panel does: `PRODUCT/qa_value`, with no leading `/` (#1231).
//
// #704 dropped the `/` from the names the panel and the page's Render buttons
// read, but the page's tables came from the dataset metadata, which still
// spelled the HDF5 path, so one file showed two spellings of each name. This
// opens the committed grouped file in the real editor and reads the list of
// its contents the editor wrote beside the map (#1055).

import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";

import { loadNative } from "../../native";
import { extensionPath, inventoryOf, openEditor, provider } from "./real-panel";

const GROUPED = path.join(
  extensionPath(), "..", "crates", "fieldglass-netcdf", "tests", "fixtures", "netcdf4_grouped.nc",
);

suite("The NetCDF file page names group members as the panel does (#1231)", function () {
  this.timeout(60_000);

  test("netcdf4_grouped.nc: Variables, Dimensions and each variable's dimensions", async () => {
    const native = loadNative();
    assert.ok(native, "native binding required");
    // What the panel and its variable picker read.
    const panel = native.open(fs.readFileSync(GROUPED)).variables();
    assert.deepStrictEqual(
      panel.map((v) => v.name).sort(),
      ["PRODUCT/SUPPORT_DATA/surface_altitude", "PRODUCT/latitude", "PRODUCT/longitude", "PRODUCT/qa_value"],
      "the panel's names, as #704 spells them",
    );

    const p = await provider();
    const editor = await openEditor(p, GROUPED);
    try {
      // The file can be drawn, so the editor lists its contents beside the
      // map (#1055): each row a variable, its line under the name its
      // dimensions, and the Dimensions a line of `name: length`.
      const html = editor.html();
      const inv = inventoryOf(html);
      assert.ok(inv, "the editor lists the file's contents");
      const buttons = inv.rows.filter((r) => r.draws !== null);
      assert.deepStrictEqual(
        buttons.map((r) => r.draws).sort(),
        panel.map((v) => v.index).sort(),
        "a button per variable the panel draws",
      );
      const named = new Map(inv.rows.filter((r) => r.section === "variables" || r.section === "coordinates")
        .map((r) => [r.name, /^\(([^)]*)\)/.exec(r.meta)?.[1] ?? ""]));
      assert.deepStrictEqual(
        [...named.keys()].sort(),
        [...panel.map((v) => v.name), "time"].sort(),
        "the list names each variable as the panel does",
      );
      for (const r of buttons) {
        assert.strictEqual(r.name, panel.find((v) => v.index === r.draws)?.name, "a row names what its button draws");
      }
      // Each variable's line lists the axes the panel steps through.
      for (const v of panel) {
        assert.strictEqual(
          named.get(v.name),
          v.dims.map((d) => d.name).join(", "),
          `${v.name}'s dimensions`,
        );
      }

      const dimensions = inv.sections.find((s) => s.id === "dimensions")?.chips.map((c) => c.split(": ")[0]) ?? [];
      assert.deepStrictEqual(
        dimensions,
        ["time", "PRODUCT/scanline", "PRODUCT/ground_pixel"],
        "the Dimensions name a group's dimensions as the panel's axes do",
      );

      // Nothing in the list spells the HDF5 path.
      assert.ok(!inv.rows.some((r) => r.name.startsWith("/") || r.meta.includes("/PRODUCT")), "no name starts with `/PRODUCT`");
      assert.ok(!dimensions.some((d) => d.startsWith("/")), "nor any dimension");
    } finally {
      editor.close();
    }
  });
});
