// The render panel's saved view (#1065), read and written in plain mocha:
// `npm run test:unit` runs it without Electron, and the Electron suite runs
// it too. The page and the provider both read a saved state through
// `readViewRecord`, so what it accepts and refuses is what a reload does.

import * as assert from "assert";

import {
  dimensionKeys,
  readFingerprint,
  readSelection,
  readSource,
  readViewRecord,
  type RecordVariable,
  sameFingerprint,
  shareableView,
  sliceFromSelection,
  sliceSelection,
  VIEW_RECORD_VERSION,
  type ViewRecord,
} from "../../webview/render-panel/view-record";

const T: RecordVariable = {
  index: 2,
  name: "t",
  dims: [{ name: "time" }, { name: "level" }, { name: "lat" }, { name: "lon" }],
};

/** A record with every group, as a page saves one. */
function full(): ViewRecord {
  return {
    version: VIEW_RECORD_VERSION,
    source: { kind: "file", uri: "file:///data/t.nc" },
    selection: { kind: "variable", variable: "t", y: "lat", x: "lon", indices: { time: 3, level: 1, lat: 0, lon: 0 } },
    colormap: { name: "turbo", reverse: true },
    scale: { log: false },
    range: { mode: "manual", min: "250.5", max: "300", shown: { min: "250.5", max: "300" }, filled: { min: false, max: true } },
    projection: { target: "mollweide", centralMeridian: "30", resampling: "bilinear", flipY: false },
    camera: { mode: "manual", latMin: "-10", latMax: "60", lonMin: "170", lonMax: "190", shown: { "lat-min": "-10" }, filled: { "lat-min": false } },
    overlays: {
      layers: { coastlines: { on: true, color: "#ff0000", colorUserSet: true, width: "2" } },
      graticuleSpacing: "15",
      contours: { on: true, interval: "5", only: false },
      vectors: { on: false, v: "4", vKey: { edition: "grib2", parameter: 3 }, spacing: "20" },
    },
    compare: { op: "sub", fieldB: "1", keyB: { edition: "grib2", parameter: 1 }, indicesB: [0, 0, 0, 0] },
    animation: { dim: "time", speed: "2", loop: true },
    plots: { zonal: false, line: true, lineAxis: "level" },
    page: { drawer: { open: true, closed: ["overlays"], last: "color" }, inventory: { open: true, closed: [], scroll: 40 } },
  };
}

suite("Saved view record (#1065)", () => {
  test("a record reads back as itself, through JSON as VS Code keeps it", () => {
    const rec = full();
    const read = readViewRecord(JSON.parse(JSON.stringify(rec)));
    assert.deepStrictEqual(read, { status: "read", record: rec });
  });

  test("nothing saved is no view", () => {
    assert.deepStrictEqual(readViewRecord(undefined), { status: "none" });
    assert.deepStrictEqual(readViewRecord(null), { status: "none" });
  });

  test("a newer version is refused with its version named, not read as this one", () => {
    assert.deepStrictEqual(readViewRecord({ version: 2, colormap: { name: "turbo" } }), { status: "newer", version: 2 });
  });

  test("a version that is not a whole number from 1, or a state that is not an object, is malformed", () => {
    for (const bad of [{ version: "1" }, { version: 0 }, { version: 1.5 }, { version: null }, { version: -1 }]) {
      assert.strictEqual(readViewRecord(bad).status, "malformed", JSON.stringify(bad));
    }
    for (const bad of [[], "view", 3, true]) {
      assert.strictEqual(readViewRecord(bad).status, "malformed", JSON.stringify(bad));
    }
  });

  test("an unknown key is ignored, and a group of the wrong type is left out", () => {
    const read = readViewRecord({ version: 1, colormap: "turbo", range: [1, 2], futureKey: { a: 1 }, scale: { log: true } });
    assert.deepStrictEqual(read, { status: "read", record: { version: 1, scale: { log: true } } });
  });

  test("a source is a file or a store with a URI; any other kind is not read as one", () => {
    assert.deepStrictEqual(readSource({ kind: "file", uri: "file:///a.grib2" }), { kind: "file", uri: "file:///a.grib2" });
    assert.deepStrictEqual(readSource({ kind: "store", uri: "file:///s.zarr" }), { kind: "store", uri: "file:///s.zarr" });
    for (const bad of [{ kind: "kernel", uri: "x" }, { kind: "file" }, { kind: "file", uri: "" }, { uri: "file:///a" }, "file:///a"]) {
      assert.strictEqual(readSource(bad), undefined, JSON.stringify(bad));
    }
    const read = readViewRecord({ version: 1, source: { kind: "inline", bytes: "AAAA" } });
    assert.deepStrictEqual(read, { status: "read", record: { version: 1 } }, "a source of an unknown kind is not taken as a file");
  });

  test("a message selection needs a whole index; one with no identity keeps the index alone", () => {
    const key = { edition: "grib2", parameter: 3 };
    assert.deepStrictEqual(readSelection({ kind: "message", index: 3, key }), { kind: "message", index: 3, key });
    assert.deepStrictEqual(readSelection({ kind: "message", index: 3 }), { kind: "message", index: 3, key: null });
    for (const none of ["k", "", 3, [], {}, null]) {
      assert.deepStrictEqual(readSelection({ kind: "message", index: 3, key: none }), { kind: "message", index: 3, key: null }, JSON.stringify(none));
    }
    for (const bad of [{ kind: "message", index: -1 }, { kind: "message", index: 1.5 }, { kind: "message", index: "3" }, { kind: "msg", index: 3 }]) {
      assert.strictEqual(readSelection(bad), undefined, JSON.stringify(bad));
    }
  });

  test("a message's identity is kept as its fields, and matched on the fields both sides have", () => {
    // As Rust writes a GRIB1 fingerprint today: a field (#994's
    // extensionOctets) has been added since an older record was saved.
    const now = { edition: "grib1", tableVersion: 128, parameter: 167, levelType: 1, extensionOctets: "0a0b" };
    const older = { edition: "grib1", tableVersion: 128, parameter: 167, levelType: 1 };
    assert.ok(sameFingerprint(older, now), "a saved identity lacking a field the file's has still matches");
    assert.ok(sameFingerprint({ ...now, futureField: [1, 2] }, now), "and so does one with a field this build lacks");
    assert.ok(!sameFingerprint({ ...older, parameter: 168 }, now), "a field both have that differs keeps them apart");
    assert.ok(!sameFingerprint({ levelOctets: [500, 0] }, now), "a saved identity with no field in common names nothing");
    assert.ok(sameFingerprint(older, JSON.stringify(now)), "the page's option keys are the JSON of one");
    assert.ok(!sameFingerprint(older, "not json"));
    assert.deepStrictEqual(readFingerprint(JSON.stringify(older)), older);
    // A field named __proto__ is kept as a field, never a prototype.
    const proto = readFingerprint(JSON.parse('{"__proto__": {"edition": "grib1"}}'));
    assert.ok(proto && Object.prototype.hasOwnProperty.call(proto, "__proto__"));
    assert.ok(!sameFingerprint(proto!, { edition: "grib1" }));
  });

  test("a variable selection needs its name, both axes and whole indices", () => {
    const ok = { kind: "variable", variable: "t", y: "lat", x: "lon", indices: { time: 1 } };
    assert.deepStrictEqual(readSelection(ok), ok);
    for (const bad of [
      { ...ok, variable: 3 },
      { ...ok, y: undefined },
      { ...ok, indices: [1] },
      { ...ok, indices: { time: -1 } },
      { ...ok, indices: { time: 0.5 } },
    ]) {
      assert.strictEqual(readSelection(bad), undefined, JSON.stringify(bad));
    }
  });

  test("a slice is saved by dimension name and read back to the same positions", () => {
    const spec = { yDim: 2, xDim: 3, sliceIndices: [3, 1, 0, 0] };
    const sel = sliceSelection(T, spec);
    assert.deepStrictEqual(sel, { kind: "variable", variable: "t", y: "lat", x: "lon", indices: { time: 3, level: 1, lat: 0, lon: 0 } });
    assert.deepStrictEqual(sliceFromSelection(T, sel!), spec);
  });

  test("the same names find the slice when the file orders its dimensions differently", () => {
    const sel = sliceSelection(T, { yDim: 2, xDim: 3, sliceIndices: [3, 1, 0, 0] })!;
    const reordered: RecordVariable = { index: 0, name: "t", dims: [{ name: "level" }, { name: "time" }, { name: "lon" }, { name: "lat" }] };
    assert.deepStrictEqual(sliceFromSelection(reordered, sel), { yDim: 3, xDim: 2, sliceIndices: [1, 3, 0, 0] });
  });

  test("a dimension used twice is named by its use, so a (x, x) map keeps both axes", () => {
    const cov: RecordVariable = { index: 0, name: "cov", dims: [{ name: "t" }, { name: "x" }, { name: "x" }] };
    assert.deepStrictEqual(dimensionKeys(cov), ["t", "x", "x#2"]);
    const spec = { yDim: 1, xDim: 2, sliceIndices: [4, 0, 0] };
    const sel = sliceSelection(cov, spec)!;
    assert.deepStrictEqual(sel, { kind: "variable", variable: "cov", y: "x", x: "x#2", indices: { t: 4, x: 0, "x#2": 0 } });
    assert.deepStrictEqual(sliceFromSelection(cov, sel), spec);
  });

  test("a dimension named __proto__ is kept as a name like any other", () => {
    const odd: RecordVariable = { index: 0, name: "v", dims: [{ name: "__proto__" }, { name: "y" }, { name: "x" }] };
    const spec = { yDim: 1, xDim: 2, sliceIndices: [5, 0, 0] };
    const sel = sliceSelection(odd, spec)!;
    const wire = JSON.parse(JSON.stringify(sel));
    assert.strictEqual(wire.indices.__proto__, 5, "written as a key");
    const back = readSelection(wire)!;
    assert.deepStrictEqual(sliceFromSelection(odd, back), spec, "and read back as one");
  });

  test("a selection is not read onto another variable, an axis it lacks, or one axis twice", () => {
    const sel = sliceSelection(T, { yDim: 2, xDim: 3, sliceIndices: [0, 0, 0, 0] })!;
    assert.strictEqual(sliceFromSelection({ ...T, name: "u" }, sel), null, "another variable");
    assert.strictEqual(sliceFromSelection({ ...T, dims: [{ name: "time" }, { name: "lat" }, { name: "lon2" }] }, sel), null, "no lon");
    assert.strictEqual(sliceFromSelection(T, { ...sel, x: "lat" } as typeof sel), null, "one axis twice");
    assert.strictEqual(sliceFromSelection(T, { kind: "message", index: 0, key: null }), null, "a message");
  });

  test("a dimension the selection does not name is held at 0", () => {
    const sel = { kind: "variable" as const, variable: "t", y: "lat", x: "lon", indices: { time: 2 } };
    assert.deepStrictEqual(sliceFromSelection(T, sel), { yDim: 2, xDim: 3, sliceIndices: [2, 0, 0, 0] });
  });

  test("a slice that does not fit its variable has no selection", () => {
    assert.strictEqual(sliceSelection(T, { yDim: 2, xDim: 2, sliceIndices: [0, 0, 0, 0] }), null, "one axis twice");
    assert.strictEqual(sliceSelection(T, { yDim: 2, xDim: 9, sliceIndices: [0, 0, 0, 0] }), null, "no such axis");
    assert.strictEqual(sliceSelection(T, { yDim: 2, xDim: 3, sliceIndices: [0, 0] }), null, "too few indices");
    assert.strictEqual(sliceSelection(T, { yDim: 2, xDim: 3, sliceIndices: [0, -1, 0, 0] }), null, "a negative index");
  });

  test("another panel starts from everything but this page's own part", () => {
    const rec = full();
    const shared = shareableView(rec);
    assert.ok(!("page" in shared));
    assert.deepStrictEqual({ ...shared, page: rec.page }, rec);
    assert.ok(rec.page, "the page's own record is left as it was");
  });

  test("a state saved before #1065 is read into the groups, its slice by name", () => {
    const legacy = {
      projection: "mollweide",
      centerLon: "10",
      resampling: "bilinear",
      colormap: "turbo",
      reverseColormap: true,
      scaleLog: false,
      compareOp: "sub",
      compareFieldB: "1",
      // As the page kept an identity before #1065: its JSON.
      compareKeyB: JSON.stringify({ edition: "grib2", parameter: 1 }),
      compareIndices: [0, 0, 0, 0],
      flipY: true,
      rangeMode: "manual",
      rangeMin: "250",
      rangeMax: "300",
      rangeShown: { min: "250", max: "300" },
      rangeFilled: { min: false, max: true },
      boundsMode: "auto",
      boundsShown: { "lat-min": "" },
      boundsFilled: { "lat-min": false },
      layers: { coastlines: { on: true, width: "2" } },
      graticuleSpacing: "15",
      contours: true,
      contourInterval: "5",
      contoursOnly: false,
      vectors: false,
      vectorFieldV: "4",
      zonal: false,
      linePlot: true,
      animateDim: "time",
      animSpeed: "2",
      animLoop: true,
      lineAxis: "level",
      pausedRange: [1, 2],
      pausedPage: 0,
      slice: { variableIndex: 7, yDim: 2, xDim: 3, sliceIndices: [3, 1, 0, 0] },
      sliceName: "t",
      drawer: { open: false, closed: [], last: null },
      inventory: { open: true, closed: ["attributes"], scroll: 12 },
    };
    const read = readViewRecord(legacy, [T]);
    assert.strictEqual(read.status, "read");
    const rec = (read as { record: ViewRecord }).record;
    assert.deepStrictEqual(rec, {
      version: 1,
      selection: { kind: "variable", variable: "t", y: "lat", x: "lon", indices: { time: 3, level: 1, lat: 0, lon: 0 } },
      colormap: { name: "turbo", reverse: true },
      scale: { log: false },
      range: { mode: "manual", min: "250", max: "300", shown: { min: "250", max: "300" }, filled: { min: false, max: true } },
      projection: { target: "mollweide", centerLon: "10", resampling: "bilinear", flipY: true },
      camera: { mode: "auto", shown: { "lat-min": "" }, filled: { "lat-min": false } },
      overlays: {
        layers: { coastlines: { on: true, width: "2" } },
        graticuleSpacing: "15",
        contours: { on: true, interval: "5", only: false },
        vectors: { on: false, v: "4" },
      },
      compare: { op: "sub", fieldB: "1", keyB: { edition: "grib2", parameter: 1 }, indicesB: [0, 0, 0, 0] },
      animation: { dim: "time", speed: "2", loop: true },
      plots: { zonal: false, line: true, lineAxis: "level" },
      page: {
        drawer: { open: false, closed: [], last: null },
        inventory: { open: true, closed: ["attributes"], scroll: 12 },
        pausedRange: [1, 2],
        pausedPage: 0,
      },
    });
  });

  test("an old state's slice is found by index when it saved no name, and left out with no variables to name it", () => {
    const legacy = { slice: { variableIndex: 2, yDim: 2, xDim: 3, sliceIndices: [0, 0, 0, 0] } };
    const byIndex = readViewRecord(legacy, [T]) as { record: ViewRecord };
    assert.strictEqual(byIndex.record.selection?.kind, "variable");
    const none = readViewRecord(legacy) as { record: ViewRecord };
    assert.strictEqual(none.record.selection, undefined);
  });

  test("an old state holding only the drawer reads as only the page's own part", () => {
    const read = readViewRecord({ drawer: { open: false, closed: [], last: null } }) as { record: ViewRecord };
    assert.deepStrictEqual(read.record, { version: 1, page: { drawer: { open: false, closed: [], last: null } } });
  });
});
