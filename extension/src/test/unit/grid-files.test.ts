// The grid files remembered for ICON fields, and how the file page names an
// ICON grid (#1987). Plain mocha: neither touches `vscode`.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";

import { GRID_FILES_NAME, gridKey, RememberedGridFiles } from "../../grid-files";
import { gridPublishedAt, unstructuredGridName } from "../../grid-names";

const D2 = {
  uuid: "c6b12daa-91ad-6404-5b26-c1b6452a2a20",
  numberOfGridUsed: 47,
  numberOfGridInReference: 1,
  points: 542040,
  model: "ICON-D2",
};

function folder(): string {
  return fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1987-"));
}

suite("remembered grid files (#1987)", () => {
  test("a grid is keyed by all four numbers it is matched on", () => {
    assert.strictEqual(gridKey(D2), "c6b12daa-91ad-6404-5b26-c1b6452a2a20/47/1/542040");
    // The edge midpoints of the same mesh are another grid.
    assert.notStrictEqual(gridKey({ ...D2, numberOfGridInReference: 3 }), gridKey(D2));
    assert.notStrictEqual(gridKey({ ...D2, points: 1 }), gridKey(D2));
  });

  test("remembers, reads back from a second store on the same folder, forgets and clears", () => {
    const dir = folder();
    try {
      const store = new RememberedGridFiles(path.join(dir, "made-on-write"));
      assert.strictEqual(store.get(gridKey(D2)), undefined, "nothing yet");
      assert.deepStrictEqual(store.read(), { grids: new Map(), damaged: false, newer: false });
      const files = [path.join(dir, "clat.grib2"), path.join(dir, "clon.grib2")];
      store.remember(gridKey(D2), files);
      store.remember("other/1/1/1", [path.join(dir, "x.nc")]);
      // As a window reloaded would read it.
      const again = new RememberedGridFiles(path.join(dir, "made-on-write"));
      assert.deepStrictEqual(again.get(gridKey(D2)), files);
      again.forget(gridKey(D2));
      assert.strictEqual(store.get(gridKey(D2)), undefined);
      assert.deepStrictEqual(store.get("other/1/1/1"), [path.join(dir, "x.nc")]);
      assert.strictEqual(store.clear(), 1);
      assert.ok(!fs.existsSync(store.file), "the file is gone");
      assert.strictEqual(store.clear(), 0, "clearing nothing");
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a file it did not write is damaged, and read as empty", () => {
    const dir = folder();
    try {
      const store = new RememberedGridFiles(dir);
      const write = (text: string) => fs.writeFileSync(path.join(dir, GRID_FILES_NAME), text);
      for (const text of [
        "not json",
        "null",
        "[]",
        JSON.stringify({ version: "1", grids: {} }),
        JSON.stringify({ version: 0, grids: {} }),
        JSON.stringify({ version: -1, grids: {} }),
        JSON.stringify({ version: 1, grids: [] }),
        JSON.stringify({ version: 1 }),
      ]) {
        write(text);
        const read = store.read();
        assert.ok(read.damaged, text);
        assert.ok(!read.newer, text);
        assert.strictEqual(read.grids.size, 0, text);
      }
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("one bad entry is dropped on its own, and the rest kept", () => {
    const dir = folder();
    try {
      const store = new RememberedGridFiles(dir);
      fs.writeFileSync(store.file, JSON.stringify({
        version: 1,
        grids: { good: [path.join(dir, "a")], relative: ["a.grib2"], empty: [], number: [1] },
      }));
      const read = store.read();
      assert.ok(!read.damaged, "the store is not damaged for one entry");
      assert.deepStrictEqual([...read.grids.keys()], ["good"]);
      // The next change writes the good one back, and only it.
      store.remember("other", [path.join(dir, "b")]);
      assert.deepStrictEqual(Object.keys(JSON.parse(fs.readFileSync(store.file, "utf8")).grids), ["good", "other"]);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a later release's file is left alone, and this window remembers in memory", () => {
    const dir = folder();
    try {
      const store = new RememberedGridFiles(dir);
      const later = JSON.stringify({ version: 2, grids: { x: { files: ["/a"] } } });
      fs.writeFileSync(store.file, later);
      const read = store.read();
      assert.ok(read.newer);
      assert.ok(!read.damaged);
      store.remember(gridKey(D2), [path.join(dir, "clat.grib2")]);
      assert.deepStrictEqual(store.get(gridKey(D2)), [path.join(dir, "clat.grib2")]);
      store.forget(gridKey(D2));
      assert.strictEqual(store.get(gridKey(D2)), undefined);
      store.remember(gridKey(D2), [path.join(dir, "clat.grib2")]);
      assert.strictEqual(store.clear(), 1);
      assert.strictEqual(fs.readFileSync(store.file, "utf8"), later, "never written over or deleted");
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});

suite("an ICON grid in the file page's words (#1987)", () => {
  test("a grid is named by its number and, where known, its model", () => {
    assert.strictEqual(unstructuredGridName(D2), "grid 47 (ICON-D2)");
    assert.strictEqual(unstructuredGridName({ numberOfGridUsed: 9, model: null }), "grid 9");
  });

  test("DWD's CLAT and CLON folders for each model it publishes, and none for another", () => {
    assert.deepStrictEqual(gridPublishedAt("ICON-D2"), {
      clat: "https://opendata.dwd.de/weather/nwp/v1/m/icon-d2/p/CLAT/",
      clon: "https://opendata.dwd.de/weather/nwp/v1/m/icon-d2/p/CLON/",
    });
    assert.strictEqual(gridPublishedAt("ICON-EU")?.clat, "https://opendata.dwd.de/weather/nwp/v1/m/icon-eu/p/CLAT/");
    assert.strictEqual(gridPublishedAt("ICON")?.clon, "https://opendata.dwd.de/weather/nwp/v1/m/icon/p/CLON/");
    assert.strictEqual(gridPublishedAt("ICON-ART-EU")?.clat, "https://opendata.dwd.de/weather/nwp/v1/m/icon-art-eu/p/CLAT/");
    assert.strictEqual(gridPublishedAt("ICON-EU-EPS")?.clon, "https://opendata.dwd.de/weather/nwp/v1/m/icon-eu-eps/p/CLON/");
    assert.strictEqual(gridPublishedAt(null), null);
    assert.strictEqual(gridPublishedAt("../x"), null);
    assert.strictEqual(gridPublishedAt(""), null);
  });

  test("a grid two models share is named by both and found in the first one's folder (#2209)", () => {
    const shared = { numberOfGridUsed: 39, model: "ICON-EPS, ICON-ART" };
    assert.strictEqual(unstructuredGridName(shared), "grid 39 (ICON-EPS, ICON-ART)");
    assert.deepStrictEqual(gridPublishedAt(shared.model), {
      clat: "https://opendata.dwd.de/weather/nwp/v1/m/icon-eps/p/CLAT/",
      clon: "https://opendata.dwd.de/weather/nwp/v1/m/icon-eps/p/CLON/",
    });
    assert.strictEqual(gridPublishedAt("../x, ICON"), null);
  });
});
