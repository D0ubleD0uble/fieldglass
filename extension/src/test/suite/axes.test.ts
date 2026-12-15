// Line-plot and cross-section axes (#1043).
//
// A vertical axis is drawn the way up CF's `positive` attribute says (§4.3):
// a pressure profile stands upright with the surface at the bottom, on a
// logarithmic scale, a depth profile has the surface at the top, and a
// latitude-height section has the ground at the bottom by default. Every axis
// is ticked at round values where they fall (#1229), a time at round dates
// (#1392) and a pressure at its levels, and its end labels stay inside
// its own label area rather than running into the other axis, the color bar
// or anything above the image.
//
// Driven through the real panel: the stores are written to disk, opened the
// way a user opens them, and the page reports where it drew each mark.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import * as vscode from "vscode";

import { loadNative } from "../../native";
import {
  type AxisLabel,
  type Box,
  classicNetcdf,
  extensionPath,
  isType,
  type Msg,
  openEditor,
  openReal,
  openStorePanel,
  type PageState,
  provider,
  type RailsState,
  type RealPanel,
  waitUntil,
} from "./real-panel";

/** One array of a Zarr v2 store: its axes, shape, float32 values and the
 *  attributes a CF writer gives it. */
interface StoreArray {
  dims: string[];
  shape: number[];
  values: number[];
  attrs: Record<string, string>;
}

function writeStore(root: string, arrays: Record<string, StoreArray>): void {
  fs.mkdirSync(root);
  fs.writeFileSync(path.join(root, ".zgroup"), JSON.stringify({ zarr_format: 2 }));
  for (const [name, a] of Object.entries(arrays)) {
    const dir = path.join(root, name);
    fs.mkdirSync(dir);
    fs.writeFileSync(
      path.join(dir, ".zarray"),
      JSON.stringify({
        zarr_format: 2,
        shape: a.shape,
        chunks: a.shape,
        dtype: "<f8",
        compressor: null,
        fill_value: null,
        order: "C",
        filters: null,
      }),
    );
    fs.writeFileSync(path.join(dir, ".zattrs"), JSON.stringify({ _ARRAY_DIMENSIONS: a.dims, ...a.attrs }));
    const bytes = Buffer.alloc(a.values.length * 8);
    a.values.forEach((v, i) => bytes.writeDoubleLE(v, i * 8));
    fs.writeFileSync(path.join(dir, a.shape.map(() => "0").join(".")), bytes);
  }
}

// The NCEP/NCAR reanalysis's 17 pressure levels, stored as the file stores
// them, surface first, with its attributes.
const LEVELS = [1000, 925, 850, 700, 600, 500, 400, 300, 250, 200, 150, 100, 70, 50, 30, 20, 10];
// A profile like 30° S 25° E: warm at the surface, coldest near 100 mb.
const AIR = [31, 24, 19, 8, 0, -8, -18, -31, -40, -50, -62, -72, -66, -61, -54, -50, -43];
// An ocean's depths, surface first.
const DEPTHS = [0, 10, 50, 200, 1000];
const LAT3 = [-32.5, -30, -27.5];
const LON3 = [22.5, 25, 27.5];
const each = (n: number, v: number) => Array.from({ length: n }, () => v);

/** A store with `air(level, lat, lon)` on pressure levels and
 *  `temp(depth, lat, lon)` on depths, each the same at every cell. */
function profileStore(root: string): void {
  writeStore(root, {
    level: {
      dims: ["level"],
      shape: [LEVELS.length],
      values: LEVELS,
      attrs: { units: "millibar", positive: "down", axis: "Z", long_name: "Level" },
    },
    depth: { dims: ["depth"], shape: [DEPTHS.length], values: DEPTHS, attrs: { units: "m", positive: "down" } },
    lat: { dims: ["lat"], shape: [3], values: LAT3, attrs: { units: "degrees_north", axis: "Y" } },
    lon: { dims: ["lon"], shape: [3], values: LON3, attrs: { units: "degrees_east", axis: "X" } },
    air: {
      dims: ["level", "lat", "lon"],
      shape: [LEVELS.length, 3, 3],
      values: AIR.flatMap((v) => each(9, v)),
      attrs: { units: "degC" },
    },
    temp: {
      dims: ["depth", "lat", "lon"],
      shape: [DEPTHS.length, 3, 3],
      values: [25, 24, 18, 10, 4].flatMap((v) => each(9, v)),
      attrs: { units: "degC" },
    },
  });
}

// The daily file's time axis: 2024, one value a day, in hours since 1800 with
// the fractional seconds NCEP writes; and its 73 latitudes, north first.
const DAYS = Array.from({ length: 366 }, (_, d) => 1963536 + 24 * d);
const LAT73 = Array.from({ length: 73 }, (_, j) => 90 - 2.5 * j);

/** A store with `air(time, lat, lon)` over 2024 at 73 latitudes. */
function dailyStore(root: string): void {
  dailyStoreOf(root, DAYS);
}

/** The same store with its days stored last first (#1529). */
function descendingDailyStore(root: string): void {
  dailyStoreOf(root, DAYS.slice().reverse());
}

/** `dailyStore` over the given `days`, in the order given. */
function dailyStoreOf(root: string, days: number[]): void {
  const lon = [0, 90, 180, 270];
  const values: number[] = [];
  for (let t = 0; t < days.length; t++) {
    for (let j = 0; j < LAT73.length; j++) {
      const v = 270 + 20 * Math.cos((LAT73[j] * Math.PI) / 180) + 10 * Math.sin((2 * Math.PI * t) / 366);
      for (let i = 0; i < lon.length; i++) values.push(v);
    }
  }
  writeStore(root, {
    time: {
      dims: ["time"],
      shape: [days.length],
      values: days,
      attrs: { units: "hours since 1800-01-01 00:00:0.0", standard_name: "time", axis: "T" },
    },
    lat: { dims: ["lat"], shape: [73], values: LAT73, attrs: { units: "degrees_north", axis: "Y" } },
    lon: { dims: ["lon"], shape: [4], values: lon, attrs: { units: "degrees_east", axis: "X" } },
    air: { dims: ["time", "lat", "lon"], shape: [days.length, 73, 4], values, attrs: { units: "degK" } },
  });
}

async function storePanel(build: (root: string) => void): Promise<{ panel: RealPanel; store: string; close: () => void }> {
  const p = await provider();
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1043-"));
  const store = path.join(dir, "axes.zarr");
  build(store);
  // The store's own render panel on its first variable, as Open in New Panel
  // opens it from the store's page: these measure the plot across the
  // panel's whole width, with no list beside it (#1055).
  const panel = await openStorePanel(p, vscode.Uri.file(store));
  await panel.waitSent(isType("gridReady"), 0, "the first render");
  return {
    panel,
    store,
    close: () => {
      panel.dispose();
      fs.rmSync(dir, { recursive: true, force: true });
    },
  };
}

function variableIndex(store: string, name: string): number {
  const native = loadNative();
  assert.ok(native, "native binding required");
  const v = native.openStore(store).variables().find((x) => x.name === name);
  assert.ok(v, `the store has ${name}`);
  return v.index;
}

const drawn = (m: Msg) => m && (m.type === "gridReady" || m.type === "gridError");

/** Set controls, then wait for the render they ask for: the first, or the
 *  first `until` accepts when they ask for more than one. */
async function rerender(
  panel: RealPanel,
  actions: Parameters<RealPanel["drive"]>[0],
  until: (m: Msg) => boolean = () => true,
): Promise<PageState> {
  const from = panel.sent.length;
  await panel.drive(actions);
  const reply = await panel.waitSent((m) => drawn(m) && (m.type === "gridError" || until(m)), from, "the render");
  assert.strictEqual(reply.type, "gridReady", reply.error);
  return panel.drive([]);
}

/** A render `width` × `height` pixels: the plane the axes asked for. */
const sized = (width: number, height: number) => (m: Msg) => m.width === width && m.height === height;

/** The color bar's end labels sit inside the bar and clear of each other
 *  (#1414): both at its ends when two fit, only the max (at the top) when not. */
function barLabelsFit(rails: RailsState, what: string, both: boolean): void {
  const bar = rails.colorbar;
  assert.ok(bar && rails.colorbarMax, `${what}: the color bar and its max label are shown`);
  assert.ok(Math.abs(rails.colorbarMax.top - bar.top) <= 1, `${what}: the max label is at the bar's top`);
  assert.ok(rails.colorbarMax.bottom <= bar.bottom + 1, `${what}: the max label runs past the bar`);
  if (!rails.colorbarMin) {
    assert.ok(!both, `${what}: the min label is shown`);
    return;
  }
  assert.ok(both, `${what}: the min label is shown on a bar too short for two`);
  assert.ok(rails.colorbarMin.bottom <= bar.bottom + 1, `${what}: the min label hangs below the bar`);
  assert.ok(Math.abs(rails.colorbarMin.bottom - bar.bottom) <= 1, `${what}: the min label is at the bar's bottom`);
  assert.ok(!overlaps(rails.colorbarMax, rails.colorbarMin), `${what}: the two labels overlap`);
}

/** The color bar is never taller than the image beside it (#1393). The page
 *  fits it when the image changes size, a frame after the layout, so the read
 *  repeats until it has settled. */
async function barFits(panel: RealPanel, what: string): Promise<void> {
  let bar = 0;
  let img = 0;
  for (let i = 0; i < 40; i++) {
    const rails = (await panel.drive([])).rails;
    assert.ok(rails?.colorbar, `${what}: the color bar is shown`);
    bar = rails.colorbar.bottom - rails.colorbar.top;
    img = rails.image.bottom - rails.image.top;
    if (Math.abs(bar - img) <= 1) return;
    await new Promise((r) => setTimeout(r, 50));
  }
  assert.fail(`${what}: the color bar (${bar} px) is not the image's height (${img} px)`);
}

/** Tick Line plot, click the middle of the image, and read the drawn line. */
async function plotted(panel: RealPanel, axis?: number): Promise<PageState> {
  await panel.drive([{ id: "line-toggle", checked: true }]);
  let from = panel.sent.length;
  await panel.probe();
  await panel.waitSent(isType("lineResult"), from, "the line");
  if (axis !== undefined) {
    from = panel.sent.length;
    await panel.drive([{ id: "line-axis", value: axis }]);
    await panel.waitSent(isType("lineResult"), from, "the line along the chosen axis");
  }
  return panel.drive([]);
}

const overlaps = (a: Box, b: Box) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;

/** Fail if any two labels overlap. */
function assertApart(labels: AxisLabel[], what: string): void {
  for (let i = 0; i < labels.length; i++) {
    for (let j = i + 1; j < labels.length; j++) {
      assert.ok(
        !overlaps(labels[i].box, labels[j].box),
        `${what}: "${labels[i].text}" ${JSON.stringify(labels[i].box)} overlaps "${labels[j].text}" ${JSON.stringify(labels[j].box)}`,
      );
    }
  }
}

/** Fail unless every label lies within `area`, give or take half a pixel. */
function assertWithin(labels: AxisLabel[], area: { left?: number; right?: number; top?: number; bottom?: number }, what: string): void {
  for (const l of labels) {
    const b = l.box;
    const ok = (area.left === undefined || b.left >= area.left - 0.5) &&
      (area.right === undefined || b.right <= area.right + 0.5) &&
      (area.top === undefined || b.top >= area.top - 0.5) &&
      (area.bottom === undefined || b.bottom <= area.bottom + 0.5);
    assert.ok(ok, `${what}: "${l.text}" ${JSON.stringify(b)} leaves ${JSON.stringify(area)}`);
  }
}

function pointAt(state: PageState, index: number): { x: number; y: number } {
  const p = state.linePlot?.plot.points.find((q) => q.index === index);
  assert.ok(p, `the plot draws point ${index}`);
  return p;
}

suite("Line-plot and cross-section axes (#1043)", function () {
  this.timeout(120_000);

  test("a pressure profile stands upright, surface at the bottom, on log pressure, ticked in millibar", async () => {
    const { panel, close } = await storePanel(profileStore);
    try {
      const state = await plotted(panel);
      const plot = state.linePlot?.plot;
      assert.ok(plot, "the plot is drawn");
      assert.strictEqual(state.linePlot?.label, "air at this point, across level");
      assert.strictEqual(plot.profile, true, "a Z axis is drawn as a profile");
      const surface = pointAt(state, 0);
      const top = pointAt(state, LEVELS.length - 1);
      assert.ok(surface.y > top.y + 50, `1000 mb (y ${surface.y}) is below 10 mb (y ${top.y})`);
      // Log pressure: 100 mb is the geometric middle of 1000 and 10.
      const hundred = pointAt(state, LEVELS.indexOf(100));
      assert.ok(Math.abs(hundred.y - (surface.y + top.y) / 2) < 2, `100 mb sits halfway up (y ${hundred.y})`);
      // Value across: the surface is the warmest, so the furthest right.
      const coldest = pointAt(state, AIR.indexOf(-72));
      assert.ok(surface.x > coldest.x, "warm to the right of cold");

      const yTicks = plot.y.map((l) => l.text);
      assert.ok(yTicks.includes("1000") && yTicks.includes("10"), `ticks at both ends: ${yTicks}`);
      assert.ok(yTicks.every((t) => LEVELS.includes(Number(t))), `every tick is a real level: ${yTicks}`);
      assert.ok(yTicks.length >= 4, `several levels labeled: ${yTicks}`);
      assert.ok(plot.x.length >= 3, `the values are ticked too: ${plot.x.map((l) => l.text)}`);
      assert.ok(plot.x.some((l) => l.text.startsWith("−")), "a negative value is signed with a true minus");
      assertApart(plot.y.concat(plot.x), "the profile's labels");
      assertWithin(plot.y.concat(plot.x), plot.box, "the profile's labels");

      // The slice on screen is the surface: a rule across the profile there.
      assert.ok(plot.rule, "the slice on screen is marked");
      assert.ok(Math.abs(plot.rule.y1 - plot.rule.y2) < 0.5, "across, not upright");
      assert.ok(Math.abs(plot.rule.y1 - surface.y) < 1, "at the level on screen");
      assert.match(state.linePlot?.caption ?? "", /^air across level \(millibar\) · −72 to 31 degC · 17 of 17 points$/);
    } finally {
      close();
    }
  });

  test("a depth profile has the surface at the top", async () => {
    const { panel, store, close } = await storePanel(profileStore);
    try {
      await rerender(panel, [{ id: "slice-variable", value: variableIndex(store, "temp") }]);
      const state = await plotted(panel);
      assert.strictEqual(state.linePlot?.plot.profile, true);
      const surface = pointAt(state, 0);
      const deep = pointAt(state, DEPTHS.length - 1);
      assert.ok(surface.y < deep.y - 50, `0 m (y ${surface.y}) is above 1000 m (y ${deep.y})`);

      // Ticked at round depths, not at the depths stored (#1229), each where
      // that depth is: 200 m on the point stored there.
      const plot = state.linePlot?.plot;
      assert.ok(plot);
      const depths = plot.y.map((l) => l.text);
      assert.ok(depths.length >= 3, `several depths labeled: ${depths}`);
      assert.ok(depths.every((t) => Number(t) % 100 === 0), `every depth tick is round: ${depths}`);
      // The ticks are not the stored depths.
      assert.ok(depths.some((t) => !DEPTHS.includes(Number(t))), `a depth between the stored ones is labeled: ${depths}`);
      const two = plot.y.find((l) => l.text === "200");
      assert.ok(two, `200 m is labeled: ${depths}`);
      const center = (two.box.top + two.box.bottom) / 2;
      const stored = pointAt(state, DEPTHS.indexOf(200));
      assert.ok(Math.abs(center - stored.y) < 1.5, `"200" (y ${center}) is beside the 200 m point (y ${stored.y})`);
      assertApart(plot.y.concat(plot.x), "the depth profile's labels");
      assertWithin(plot.y.concat(plot.x), plot.box, "the depth profile's labels");
    } finally {
      close();
    }
  });

  test("a time series keeps time across, with date ticks that do not collide", async () => {
    const { panel, close } = await storePanel(dailyStore);
    try {
      const state = await plotted(panel);
      const plot = state.linePlot?.plot;
      assert.ok(plot);
      assert.strictEqual(plot.profile, false, "time is not vertical");
      const dates = plot.x.map((l) => l.text);
      assert.strictEqual(dates[0], "2024-01-01");
      // Round dates, not every 16.4 days (#1392).
      assert.ok(dates.every((d) => /^2024-\d\d-01$/.test(d)), `month starts: ${dates}`);
      assert.ok(dates.length >= 3, `more than the ends: ${dates}`);
      assertApart(plot.x.concat(plot.y), "the time series' labels");
      assertWithin(plot.x.concat(plot.y), plot.box, "the time series' labels");
      assert.ok(plot.rule && Math.abs(plot.rule.x1 - plot.rule.x2) < 0.5, "the day on screen is an upright rule");

      // Narrow, the labels are fitted again rather than squeezed together.
      const narrow = await panel.drive([{ id: "body", width: "300px" }]);
      const n = narrow.linePlot?.plot;
      assert.ok(n);
      assert.ok(n.box.right - n.box.left < 320, "the plot narrowed");
      assert.strictEqual(n.x[0]?.text, "2024-01-01");
      assertApart(n.x.concat(n.y), "the narrow time series' labels");
      assertWithin(n.x.concat(n.y), n.box, "the narrow time series' labels");
    } finally {
      close();
    }
  });

  test("a level × latitude section has the ground at the bottom, and Flip Y axis turns it over", async () => {
    const { panel, close } = await storePanel(profileStore);
    try {
      // Y = level, X = lat.
      const from = panel.received.length;
      let state = await rerender(panel, [{ id: "slice-y", value: 0 }, { id: "slice-x", value: 1 }], sized(3, LEVELS.length));
      const asked = panel.received.slice(from).filter(isType("rerenderRequest"));
      assert.ok(asked.length > 0, "the axes are drawn");
      assert.strictEqual(asked[asked.length - 1].orientation, "flipped", "rows stored surface first are drawn bottom-up");
      assert.ok(asked.every((m) => m.orientation === "flipped"), "never drawn the wrong way up first");
      const rails = state.rails;
      assert.ok(rails?.shown, "a cross-section has its rails");
      assert.strictEqual(rails.y[0].text, "10", "10 mb at the top");
      assert.strictEqual(rails.y[rails.y.length - 1].text, "1000", "1000 mb at the bottom");

      // The pixel near the top of the image reads the 10 mb value, and the one
      // near the bottom the surface's.
      const read = async (fy: number) => {
        const sent = panel.sent.length;
        await panel.probe(fy);
        return (await panel.waitSent(isType("probeResult"), sent, "the probe")).result;
      };
      assert.strictEqual((await read(0.02))?.value, AIR[AIR.length - 1], "the top row is 10 mb");
      assert.strictEqual((await read(0.98))?.value, AIR[0], "the bottom row is the surface");

      // Flip Y axis still turns it over.
      state = await rerender(panel, [{ id: "flip-y", checked: true }]);
      const flipped = panel.received.filter(isType("rerenderRequest")).pop();
      assert.strictEqual(flipped.orientation, "north_up", "the box inverts the default");
      assert.strictEqual(state.rails?.y[0].text, "1000", "1000 mb at the top once flipped");
      assert.strictEqual((await read(0.02))?.value, AIR[0], "and the top row is the surface");
    } finally {
      close();
    }
  });

  test("a narrow section's axis caption breaks between an axis and its unit, never leaving a dot alone or cutting a unit (#1429)", async () => {
    const { panel, close } = await storePanel(profileStore);
    try {
      // Y = level, X = lat: `x: lat (degrees_north) · y: level (millibar)`.
      await rerender(panel, [{ id: "slice-y", value: 0 }, { id: "slice-x", value: 1 }], sized(3, LEVELS.length));
      for (const px of [900, 450, 360, 300, 240]) {
        const rails = (await panel.drive([{ id: "body", width: `calc(${px}px - 3rem)` }])).rails;
        assert.ok(rails?.captionShown, `${px} px: the caption is shown`);
        assert.strictEqual(rails.caption.replace(/\s+/g, " ").trim(), "x: lat (degrees_north) · y: level (millibar)");
        const lines = rails.captionLines;
        const what = `${px} px: ${JSON.stringify(lines)}`;
        assert.ok(!rails.captionClipped, `${what}: the caption is drawn past its box`);
        assert.ok(lines.every((l) => l !== "·" && !l.startsWith("·")), `${what}: a line starts with the dot`);
        // The dot stays with the unit before it whatever the width; the
        // pieces are whole while the caption is wide enough for each (at
        // 240 px a wide font has no room for "(degrees_north)").
        assert.ok(lines.some((l) => l.includes(") ·")), `${what}: the dot is not on its unit's line`);
        if (px >= 300) {
          for (const piece of ["x: lat", "(degrees_north) ·", "y: level", "(millibar)"]) {
            assert.ok(lines.some((l) => l.includes(piece)), `${what}: "${piece}" is broken across lines`);
          }
        }
      }
    } finally {
      close();
    }
  });

  test("at the editor's minimum width the section keeps an image, and the Y rail gives up room first (#1529)", async () => {
    const { panel, close } = await storePanel(profileStore);
    try {
      // Y = level, X = lat, the repro's shape.
      await rerender(panel, [{ id: "slice-y", value: 0 }, { id: "slice-x", value: 1 }], sized(3, LEVELS.length));
      const wide = (await panel.drive([{ id: "body", width: "calc(900px - 3rem)" }])).rails;
      assert.ok(wide?.shown);
      const failures: string[] = [];
      const check = (ok: unknown, msg: string) => { if (!ok) failures.push(msg); };
      const fullRail = wide.railY.right - wide.railY.left;
      for (const px of [200, 280]) {
        await panel.drive([{ id: "body", width: `calc(${px}px - 3rem)` }]);
        // The color bar is fitted a frame after the layout: it is never
        // taller than the image once settled (#1393).
        let rails = (await panel.drive([])).rails;
        for (let i = 0; i < 40 && rails?.colorbar && rails.colorbar.bottom - rails.colorbar.top > rails.image.bottom - rails.image.top + 1; i++) {
          await new Promise((r) => setTimeout(r, 50));
          rails = (await panel.drive([])).rails;
        }
        assert.ok(rails?.shown && rails.colorbar, `${px} px: the rails and the color bar are shown`);
        const img = rails.image.right - rails.image.left;
        const rail = rails.railY.right - rails.railY.left;
        const bar = rails.colorbar.bottom - rails.colorbar.top;
        check(img > 16, `${px} px: the image is ${img} px wide`);
        check(rail < fullRail, `${px} px: the rail (${rail} px) gave up room`);
        check(bar <= rails.image.bottom - rails.image.top + 1, `${px} px: the color bar (${bar} px) is taller than the image`);
        check(rails.captionShown && !rails.captionClipped, `${px} px: the caption is drawn inside its box`);
        for (const piece of ["(degrees_north)", "(millibar)"]) {
          check(rails.captionLines.some((l) => l.includes(piece)), `${px} px: "${piece}" is broken across lines: ${JSON.stringify(rails.captionLines)}`);
        }
        // A label is dropped only where it would leave the page, not where
        // it runs a pixel or two past its rail into the gutter: the bottom
        // level, 1000, stays (#1529).
        const ys = rails.y.map((l) => l.text);
        check(ys.includes("1000"), `${px} px: the rail dropped 1000: ${JSON.stringify(ys)}`);
        for (const l of rails.y) check(l.box.left >= 0, `${px} px: "${l.text}" starts at ${l.box.left}, off the page`);
      }
      assert.deepStrictEqual(failures, []);
    } finally {
      close();
    }
  });

  test("a dated Y rail refits as it narrows and widens, and says its dates in the caption when it keeps no labels (#1529)", async () => {
    const { panel, close } = await storePanel(dailyStore);
    try {
      // Y = time, X = lat: the rail's labels are dates, wider than a rail
      // squeezed to its least.
      await rerender(panel, [{ id: "slice-y", value: 0 }, { id: "slice-x", value: 1 }], sized(73, DAYS.length));
      const at = async (px: number) => {
        const rails = (await panel.drive([{ id: "body", width: `calc(${px}px - 3rem)` }])).rails;
        assert.ok(rails?.shown, `${px} px: the rails are shown`);
        // Whatever the rail kept is drawn on the page, never past its edge.
        for (const l of rails.y) {
          // Half a pixel, as fitRail allows: the side bearing, not a cut.
          assert.ok(l.box.left >= -0.5, `${px} px: "${l.text}" starts at ${l.box.left}, off the page`);
        }
        return rails;
      };
      await at(320);
      for (const px of [280, 240, 220, 200]) await at(px);
      const narrow = await at(200);
      // No date fits a rail that narrow: the caption gives the span instead.
      assert.strictEqual(narrow.y.length, 0, `200 px: the rail keeps no dates: ${narrow.y.map((l) => l.text)}`);
      // The span is the axis's, its first day to its last, not the ticks'.
      assert.match(narrow.caption.replace(/\s+/g, " "), /y: time \(2024-01-01 to 2024-12-31\)/, `200 px: the caption names the axis's dates: ${narrow.caption}`);
      // Each date is drawn whole on one line: the caption breaks at " to ",
      // never inside a date.
      for (const date of ["(2024-01-01", "2024-12-31)"]) {
        assert.ok(narrow.captionLines.some((l) => l.includes(date)), `200 px: "${date}" is broken across lines: ${JSON.stringify(narrow.captionLines)}`);
      }
      // Widening brings the labels back, and the caption goes back to the name.
      const wide = await at(360);
      assert.ok(wide.y.length >= 3, `360 px: the dates are back: ${wide.y.map((l) => l.text)}`);
      assert.ok(!/ to \d{4}/.test(wide.caption), `360 px: the caption still gives a span: ${wide.caption}`);
    } finally {
      close();
    }
  });

  test("a Y rail widens for a time with a fraction of a second, and still gives up room when narrow (#1925)", async () => {
    // halves.nc's shape: four steps half a second apart, so each label reads
    // its fraction (#1481) and is wider than the rail's usual 6.5rem.
    const { panel, close } = await storePanel((root) =>
      writeStore(root, {
        time: { dims: ["time"], shape: [4], values: [0, 0.5, 1, 1.5], attrs: { units: "seconds since 1970-01-01", standard_name: "time", axis: "T" } },
        lat: { dims: ["lat"], shape: [3], values: LAT3, attrs: { units: "degrees_north", axis: "Y" } },
        lon: { dims: ["lon"], shape: [3], values: LON3, attrs: { units: "degrees_east", axis: "X" } },
        v: { dims: ["time", "lat", "lon"], shape: [4, 3, 3], values: Array.from({ length: 36 }, (_, i) => i), attrs: {} },
      }),
    );
    try {
      await rerender(panel, [{ id: "slice-y", value: 0 }, { id: "slice-x", value: 1 }], sized(3, 4));
      for (const px of [900, 600]) {
        const rails = (await panel.drive([{ id: "body", width: `calc(${px}px - 3rem)` }])).rails;
        assert.ok(rails?.shown, `${px} px: the rails are shown`);
        const ys = rails.y.map((l) => l.text);
        assert.ok(ys.length >= 3, `${px} px: the rail keeps its labels: ${JSON.stringify(ys)}`);
        assert.ok(ys.every((t) => /:\d\d\.\d$/.test(t)), `${px} px: each label reads its fraction: ${JSON.stringify(ys)}`);
        for (const l of rails.y) assert.ok(l.box.left >= 0, `${px} px: "${l.text}" starts at ${l.box.left}, off the page`);
        for (const l of rails.y) assert.ok(l.box.right <= rails.image.left + 1, `${px} px: "${l.text}" runs into the image`);
        assert.ok(!/ to \d{4}/.test(rails.caption), `${px} px: the caption gives a span though the rail has labels: ${rails.caption}`);
      }
      // Squeezed below the narrowest VS Code allows (about 220 px), the rail
      // still gives up its room and the caption gives the span (#1529).
      const narrow = (await panel.drive([{ id: "body", width: "calc(200px - 3rem)" }])).rails;
      assert.ok(narrow?.shown);
      assert.strictEqual(narrow.y.length, 0, `200 px: no label fits: ${narrow.y.map((l) => l.text)}`);
      assert.match(narrow.caption.replace(/\s+/g, " "), /y: time \(1970-01-01 00:00:00\.0 to 1970-01-01 00:00:01\.5\)/, `200 px: ${narrow.caption}`);
    } finally {
      close();
    }
  });

  test("a dated X rail that keeps no labels says its dates in the caption too (#1529)", async () => {
    const { panel, close } = await storePanel(dailyStore);
    try {
      // Y = lat, X = time: at the editor's least width no date fits under
      // the image.
      await rerender(panel, [{ id: "slice-y", value: 1 }, { id: "slice-x", value: 0 }], sized(DAYS.length, 73));
      const rails = (await panel.drive([{ id: "body", width: "calc(200px - 3rem)" }])).rails;
      assert.ok(rails?.shown, "200 px: the rails are shown");
      assert.strictEqual(rails.x.length, 0, `200 px: the rail keeps no dates: ${rails.x.map((l) => l.text)}`);
      assert.match(rails.caption.replace(/\s+/g, " "), /x: time \(2024-01-01 to 2024-12-31\) · y: lat/, `200 px: the caption names the axis's dates: ${rails.caption}`);
      for (const date of ["(2024-01-01", "2024-12-31)"]) {
        assert.ok(rails.captionLines.some((l) => l.includes(date)), `200 px: "${date}" is broken across lines: ${JSON.stringify(rails.captionLines)}`);
      }
      assert.ok(rails.captionShown && !rails.captionClipped, "200 px: the caption is drawn inside its box");
    } finally {
      close();
    }
  });

  test("a caption's dates run earliest to latest, whichever way the axis is stored (#1529)", async () => {
    const { panel, close } = await storePanel(descendingDailyStore);
    try {
      await rerender(panel, [{ id: "slice-y", value: 0 }, { id: "slice-x", value: 1 }], sized(73, DAYS.length));
      const rails = (await panel.drive([{ id: "body", width: "calc(200px - 3rem)" }])).rails;
      assert.ok(rails?.shown, "200 px: the rails are shown");
      assert.strictEqual(rails.y.length, 0, `200 px: the rail keeps no dates: ${rails.y.map((l) => l.text)}`);
      assert.match(rails.caption.replace(/\s+/g, " "), /y: time \(2024-01-01 to 2024-12-31\)/, `200 px: the caption runs in time order: ${rails.caption}`);
    } finally {
      close();
    }
  });

  test("a time × latitude section keeps every label in its own rail, at any width", async () => {
    const { panel, close } = await storePanel(dailyStore);
    try {
      // Y = lat, X = time. The panel's width is set, not left to the window,
      // so the image is the same height here and in CI: 366 × 73 drawn at
      // the width it is given, so a fifth as tall. The map is 900 px wide
      // beside the controls drawer, which is 26rem at this width (#1054).
      await panel.drive([{ id: "body", width: "calc(900px + 27rem)" }]);
      const state = await rerender(panel, [{ id: "slice-y", value: 1 }, { id: "slice-x", value: 0 }], sized(DAYS.length, 73));
      const check = (s: PageState, what: string) => {
        const rails = s.rails;
        assert.ok(rails?.shown, `${what}: the rails are shown`);
        const all = rails.y.concat(rails.x);
        assertApart(all, what);
        // Down the side of the image, never above or below it, and under it,
        // never past either edge, so clear of the color bar and the corner.
        assertWithin(rails.y, { top: rails.image.top, bottom: rails.image.bottom, right: rails.image.left }, `${what}: y`);
        assertWithin(rails.x, { left: rails.image.left, right: rails.image.right, top: rails.image.bottom }, `${what}: x`);
        if (rails.colorbar) {
          for (const l of all) assert.ok(!overlaps(l.box, rails.colorbar), `${what}: "${l.text}" is under the color bar`);
        }
        assert.strictEqual(rails.x[0].text, "2024-01-01", `${what}: the first day`);
        return rails;
      };
      let rails = check(state, "900 px");
      await barFits(panel, "900 px");
      barLabelsFit(rails, "900 px", true);
      assert.strictEqual(rails.y[0].text, "90", "90 at the top");
      assert.strictEqual(rails.y[rails.y.length - 1].text, "−90", "−90 at the bottom");
      // Round dates (#1392): month starts, the year's quarters at this width.
      const days = rails.x.map((l) => l.text);
      assert.ok(days.every((d) => /^2024-\d\d-01$/.test(d)), `month starts: ${days}`);
      assert.ok(days.length >= 3, `more than the ends: ${days}`);
      // Round latitudes, not every twelfth row's (#1229: `90, 55, 17.5 …`),
      // each beside its row: the equator is row 36 of 73.
      const lats = rails.y.map((l) => l.text);
      assert.ok(lats.length >= 5, `several latitudes labeled: ${lats}`);
      assert.ok(lats.every((t) => Number(t.replace("−", "-")) % 30 === 0), `every latitude tick is round: ${lats}`);
      const equator = rails.y.find((l) => l.text === "0");
      assert.ok(equator, `the equator is labeled: ${lats}`);
      const row36 = rails.image.top + ((36 + 0.5) / 73) * (rails.image.bottom - rails.image.top);
      const center = (equator.box.top + equator.box.bottom) / 2;
      assert.ok(Math.abs(center - row36) < 1.5, `"0" (y ${center}) is beside row 36 (y ${row36})`);

      // Narrow: the image is about 37 px tall, room for both end labels but
      // not much else (CI once drew the bottom one past it). 370 px: the
      // color bar's column took 9 px more of the row with its caption (#1064).
      rails = check(await panel.drive([{ id: "body", width: "370px" }]), "370 px");
      await barFits(panel, "370 px");
      barLabelsFit(rails, "370 px", true);
      const tall = rails.image.bottom - rails.image.top;
      assert.ok(tall > 30 && tall < 45, `the image is ${tall} px tall`);
      assert.deepStrictEqual([rails.y[0].text, rails.y[rails.y.length - 1].text], ["90", "−90"], "both ends fit");

      // Narrower still, the image is shorter than two labels: one end is
      // dropped rather than either running past the image.
      rails = check(await panel.drive([{ id: "body", width: "300px" }]), "300 px");
      await barFits(panel, "300 px");
      // The bar is too short for two labels: the max stays at the top and the
      // min is dropped, not left hanging below the bar (#1414).
      barLabelsFit((await panel.drive([])).rails!, "300 px", false);
      // Hiding a label must not change the layout, or the image resizes, the
      // label returns and the page flickers in a loop (#1414): the image and
      // the labels hold still across reads apart.
      const settled = (await panel.drive([])).rails!;
      await new Promise((r) => setTimeout(r, 400));
      const later = (await panel.drive([])).rails!;
      assert.deepStrictEqual(later.image, settled.image, "300 px: the image box holds still");
      assert.deepStrictEqual(later.colorbarMin, settled.colorbarMin, "300 px: the min label holds still");
      assert.deepStrictEqual(later.colorbarMax, settled.colorbarMax, "300 px: the max label holds still");
      const short = rails.image.bottom - rails.image.top;
      const label = rails.y.length ? rails.y[0].box.bottom - rails.y[0].box.top : 0;
      assert.ok(short < 2 * label + 4, `the image (${short} px) is shorter than two labels (${label} px each)`);
      assert.ok(rails.y.length <= 1, `at most one latitude label: ${rails.y.map((l) => l.text)}`);

      // Shorter than one label line: the max label still shows, at the bar's
      // top, and only the min is dropped (#1418). The same 5:1 section at a
      // width that leaves the image about ten pixels tall.
      await panel.drive([{ id: "body", width: "60px" }]);
      await barFits(panel, "60 px");
      const thin = (await panel.drive([])).rails!;
      assert.ok(thin.colorbar && thin.colorbarMax, "60 px: the max label is shown on a bar shorter than a line");
      assert.ok(thin.colorbar.bottom - thin.colorbar.top < thin.colorbarMax.bottom - thin.colorbarMax.top, "60 px: the bar is shorter than one label line");
      assert.ok(Math.abs(thin.colorbarMax.top - thin.colorbar.top) <= 1, "60 px: the max label is at the bar's top");
      assert.strictEqual(thin.colorbarMin, null, "60 px: only the min label is dropped");
      await new Promise((r) => setTimeout(r, 400));
      const thinLater = (await panel.drive([])).rails!;
      assert.deepStrictEqual(thinLater.image, thin.image, "60 px: the image box holds still");
      assert.deepStrictEqual(thinLater.colorbarMax, thin.colorbarMax, "60 px: the max label holds still");
      assert.deepStrictEqual(thinLater.colorbarMin, thin.colorbarMin, "60 px: the min label holds still");
    } finally {
      close();
    }
  });

  test("a sparse time series still shows its two points, unjoined", async () => {
    const p = await provider();
    const file = path.join(extensionPath(), "..", "crates", "fieldglass-netcdf", "tests", "fixtures", "netcdf4_large_sparse.nc");
    assert.ok(fs.existsSync(file), `fixture missing: ${file}`);
    const native = loadNative();
    assert.ok(native, "native binding required");
    const t2m = native.open(fs.readFileSync(file)).variables().find((v) => v.name === "t2m");
    assert.ok(t2m, "t2m is renderable");
    const editor = await openEditor(p, file);
    const panel = await openReal(p, () => editor.send({ type: "renderVariable", variableIndex: t2m.index }));
    try {
      await panel.waitSent(isType("gridReady"), 0, "the first render");
      const state = await plotted(panel);
      const plot = state.linePlot?.plot;
      assert.ok(plot);
      assert.deepStrictEqual(plot.points.map((q) => q.index), [7, 119], "the two steps with data");
      assert.strictEqual((plot.path.match(/M/g) ?? []).length, 2, `two runs: ${plot.path}`);
      assert.ok(!/L/.test(plot.path), "and no line between them");
      assertApart(plot.x.concat(plot.y), "the sparse plot's labels");
    } finally {
      panel.dispose();
      editor.close();
    }
  });

  test("a zonal average over Gaussian latitudes is ticked at round latitudes where they fall (#1229)", async () => {
    // reduced_gg_n32_smooth.grib1's 64 rows are Gaussian latitudes, north
    // first, none of them round: its zonal average was ticked
    // `−87.8638, −71.1578, −57.2066 …`.
    const p = await provider();
    const file = path.join(extensionPath(), "..", "crates", "fieldglass-grib1", "tests", "fixtures", "reduced_gg_n32_smooth.grib1");
    assert.ok(fs.existsSync(file), `fixture missing: ${file}`);
    const editor = await openEditor(p, file);
    const panel = await openReal(p, () => editor.send({ type: "decodeGrid", messageIndex: 0 }));
    try {
      await panel.waitSent(isType("gridReady"), 0, "the first render");
      const check = async (what: string, actions: Parameters<RealPanel["drive"]>[0]) => {
        const plot = (await panel.drive(actions)).linePlot?.plot;
        assert.ok(plot, `${what}: the zonal average is drawn`);
        const lats = plot.x.map((l) => l.text);
        const values = lats.map((t) => Number(t.replace("−", "-")));
        assert.ok(lats.length >= 3, `${what}: several latitudes labeled: ${lats}`);
        assert.ok(values.every((v) => v % 15 === 0), `${what}: every latitude tick is round: ${lats}`);
        assert.ok(lats.includes("0"), `${what}: the equator is labeled: ${lats}`);
        assert.ok(values.every((v, i) => i === 0 || v > values[i - 1]), `${what}: south to north, left to right: ${lats}`);
        // Each where its latitude is: the axis runs from −87.86 to 87.86, so
        // round latitudes are evenly spaced about the equator. None is near
        // enough an end of the axis to be slid inward.
        const centers = plot.x.map((l) => (l.box.left + l.box.right) / 2);
        const zero = centers[lats.indexOf("0")];
        const perDegree = (centers[centers.length - 1] - centers[0]) / (values[values.length - 1] - values[0]);
        assert.ok(Math.abs(zero - (centers[0] + centers[centers.length - 1]) / 2) < 2, `${what}: the equator is halfway`);
        for (let i = 0; i < values.length; i++) {
          const expected = zero + values[i] * perDegree;
          assert.ok(Math.abs(centers[i] - expected) < 2, `${what}: "${lats[i]}" (x ${centers[i]}) is at x ${expected}`);
        }
        assertApart(plot.x.concat(plot.y), `${what}: the zonal average's labels`);
        assertWithin(plot.x.concat(plot.y), plot.box, `${what}: the zonal average's labels`);
      };
      const from = panel.sent.length;
      await panel.drive([{ id: "zonal-toggle", checked: true }]);
      await panel.waitSent(isType("zonalResult"), from, "the zonal average");
      await check("as drawn", []);
      await check("narrow", [{ id: "body", width: "320px" }]);
    } finally {
      panel.dispose();
      editor.close();
    }
  });

  test("a click with no line, then a resize, still says so rather than drawing the line before", async () => {
    const { panel, close } = await storePanel(profileStore);
    try {
      const drawnFirst = await plotted(panel);
      assert.ok((drawnFirst.linePlot?.plot.points.length ?? 0) > 0, "a profile is drawn first");
      // The provider's answer when a cell has no line.
      const seq = panel.received.filter(isType("lineRequest")).pop()?.seq;
      await panel.post({ type: "lineResult", seq, messageIndex: 0, result: null });
      let state = await panel.drive([]);
      assert.strictEqual(state.linePlot?.caption, "No line through this cell.");
      assert.deepStrictEqual(state.linePlot?.plot.points, [], "and nothing is drawn");
      state = await panel.drive([{ id: "body", width: "500px" }]);
      assert.strictEqual(state.linePlot?.caption, "No line through this cell.", "a resize redraws what is on screen");
      assert.deepStrictEqual(state.linePlot?.plot.points, [], "not the profile before it");
    } finally {
      close();
    }
  });

  test("a page written again onto a cross-section draws, after its file is reopened or changed", async () => {
    // A page written again over a reopened or changed file (#839, #959) has
    // everything but its ready dropped until the ready arrives, so a ready
    // held for the Y axis left it blank.
    const p = await provider();
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1043-"));
    const file = path.join(dir, "ersst.nc");
    const fixtures = path.join(extensionPath(), "..", "crates", "fieldglass-netcdf", "tests", "fixtures");
    fs.copyFileSync(path.join(fixtures, "ersst_v5_187001_cdf1.nc"), file);
    const native = loadNative();
    assert.ok(native, "native binding required");
    const sst = native.open(fs.readFileSync(file)).variables().find((v) => v.name.endsWith("sst"));
    assert.ok(sst, "sst is renderable");
    let editor = await openEditor(p, file);
    const panel = await openReal(p, () => editor.send({ type: "renderVariable", variableIndex: sst.index }));
    try {
      await panel.waitSent(isType("gridReady"), 0, "the first render");
      // lev (a depth, positive down) down the rows, lat across: 89 × 1.
      await rerender(panel, [{ id: "slice-y", value: 1 }, { id: "slice-x", value: 2 }], sized(89, 1));
      for (const [what, bytes] of [
        ["reopened", null],
        ["changed", fs.readFileSync(path.join(fixtures, "ersst_v5_187001_cdf2.nc"))],
      ] as const) {
        editor.close();
        if (bytes) fs.writeFileSync(file, bytes);
        editor = await openEditor(p, file);
        const from = panel.sent.length;
        const rewritten = new Promise<void>((resolve) => panel.onNextWrite(resolve));
        // Any request after the handle changed has the page written again.
        await panel.drive([{ id: "flip-y", checked: (await panel.controls())["flip-y"] !== true }]);
        await rewritten;
        const reply = await panel.waitSent(drawn, from, `the rewritten page's render (${what})`);
        assert.strictEqual(reply.type, "gridReady", `${what}: ${reply.error ?? ""}`);
        assert.deepStrictEqual([reply.width, reply.height], [89, 1], `${what}: still the cross-section`);
      }
    } finally {
      panel.dispose();
      editor.close();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});

/** The pressure-level profile store, as a classic NetCDF file: `air(level,
 *  lat, lon)` on {@link LEVELS}, stored surface first, `offset` added. */
function levelsFile(offset: number): Buffer {
  return classicNetcdf(
    [["level", LEVELS.length], ["lat", 3], ["lon", 3]],
    [
      { name: "level", dims: ["level"], attrs: { units: "millibar", positive: "down", axis: "Z" }, values: LEVELS },
      { name: "lat", dims: ["lat"], attrs: { units: "degrees_north" }, values: LAT3 },
      { name: "lon", dims: ["lon"], attrs: { units: "degrees_east" }, values: LON3 },
      {
        name: "air",
        dims: ["level", "lat", "lon"],
        attrs: { units: "degC" },
        values: AIR.flatMap((v) => each(9, v + offset)),
      },
    ],
  );
}

suite("A cross-section restored over a reopened or changed file (#1043)", function () {
  this.timeout(120_000);

  test("is painted, then turned the right way up once its Y axis arrives", async () => {
    // The rewritten page's ready cannot wait for the axis (see the test
    // above), so it paints in storage order, 1000 mb at the top, and draws
    // again with the rows turned over once the axis says so.
    const p = await provider();
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1043-"));
    const file = path.join(dir, "levels.nc");
    fs.writeFileSync(file, levelsFile(0));
    const native = loadNative();
    assert.ok(native, "native binding required");
    const air = native.open(fs.readFileSync(file)).variables().find((v) => v.name === "air");
    assert.ok(air, "air is renderable");
    let editor = await openEditor(p, file);
    const panel = await openReal(p, () => editor.send({ type: "renderVariable", variableIndex: air.index }));
    try {
      await panel.waitSent(isType("gridReady"), 0, "the first render");
      // level down the rows, lat across: 3 × 17, ground at the bottom.
      await rerender(panel, [{ id: "slice-y", value: 0 }, { id: "slice-x", value: 1 }], sized(3, LEVELS.length));
      for (const [what, offset] of [["reopened", 0], ["changed", 5]] as const) {
        editor.close();
        if (offset) fs.writeFileSync(file, levelsFile(offset));
        editor = await openEditor(p, file);
        const sent = panel.sent.length;
        const received = panel.received.length;
        const rewritten = new Promise<void>((resolve) => panel.onNextWrite(resolve));
        // A click is a request too, and leaves Flip Y axis as it is.
        await panel.probe();
        await rewritten;
        const ready = await waitUntil(() => panel.received.slice(received).find(isType("ready")), `the new page's ready (${what})`);
        assert.strictEqual(ready.orientation, "north_up", `${what}: the ready paints in storage order`);
        const again = await waitUntil(
          () => panel.received.slice(received).find(isType("rerenderRequest")),
          `the render once the axis arrives (${what})`,
        );
        assert.strictEqual(again.orientation, "flipped", `${what}: drawn again with the rows turned over`);
        // The last render on screen is that one.
        await waitUntil(
          () => panel.sent.slice(sent).filter((m: Msg) => m.type === "gridReady").length >= 2 || undefined,
          `both renders (${what})`,
        );
        const state = await panel.drive([]);
        const rails = state.rails;
        assert.ok(rails?.shown, `${what}: the rails are shown`);
        assert.strictEqual(rails.y[0].text, "10", `${what}: 10 mb at the top`);
        assert.strictEqual(rails.y[rails.y.length - 1].text, "1000", `${what}: 1000 mb at the bottom`);
        const from = panel.sent.length;
        await panel.probe(0.98);
        const bottom = (await panel.waitSent(isType("probeResult"), from, "the probe")).result;
        assert.strictEqual(bottom?.value, AIR[0] + offset, `${what}: the bottom row is the surface`);
      }
    } finally {
      panel.dispose();
      editor.close();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});

/** Open {@link levelsFile} in the editor and draw `air` as a level × latitude
 *  section: 3 × 17, the ground at the bottom. */
async function levelsSection(): Promise<{ panel: RealPanel; close: () => void }> {
  const p = await provider();
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1114-"));
  const file = path.join(dir, "levels.nc");
  fs.writeFileSync(file, levelsFile(0));
  const native = loadNative();
  assert.ok(native, "native binding required");
  const air = native.open(fs.readFileSync(file)).variables().find((v) => v.name === "air");
  assert.ok(air, "air is renderable");
  const editor = await openEditor(p, file);
  const panel = await openReal(p, () => editor.send({ type: "renderVariable", variableIndex: air.index }));
  const close = () => {
    panel.dispose();
    editor.close();
    fs.rmSync(dir, { recursive: true, force: true });
  };
  try {
    await panel.waitSent(isType("gridReady"), 0, "the first render");
    await rerender(panel, [{ id: "slice-y", value: 0 }, { id: "slice-x", value: 1 }], sized(3, LEVELS.length));
  } catch (err) {
    close();
    throw err;
  }
  return { panel, close };
}

/** The level a Y rail label names, as an index into {@link LEVELS}. */
function levelOf(label: AxisLabel): number {
  const at = LEVELS.indexOf(Number(label.text));
  assert.ok(at >= 0, `"${label.text}" is a level`);
  return at;
}

/** Click near the top and near the bottom of the image, and require each
 *  click to read the level the rail beside it names, and its request to say
 *  the rows are the way the image on screen has them. Returns the rails. */
async function readsAsLabeled(panel: RealPanel, flipY: boolean, what: string): Promise<RailsState> {
  const state = await panel.drive([]);
  const rails = state.rails;
  assert.ok(rails?.shown, `${what}: the rails are shown`);
  const top = rails.y[0];
  const bottom = rails.y[rails.y.length - 1];
  // The ends are labeled, so a click there has a label to agree with.
  assert.deepStrictEqual(
    [top.text, bottom.text],
    flipY ? ["10", "1000"] : ["1000", "10"],
    `${what}: the rails label the image on screen`,
  );
  for (const [fy, label] of [[0.02, top], [0.98, bottom]] as const) {
    const received = panel.received.length;
    const sent = panel.sent.length;
    await panel.probe(fy);
    const asked = await waitUntil(
      () => panel.received.slice(received).find(isType("probeRequest")),
      `the click at ${fy} (${what})`,
    );
    assert.strictEqual(asked.options.orientation, flipY ? "flipped" : "north_up", `${what}: the click asks for the rows the image has`);
    const read = (await panel.waitSent(isType("probeResult"), sent, `the probe at ${fy} (${what})`)).result;
    assert.strictEqual(read?.value, AIR[levelOf(label)], `${what}: the click by "${label.text}" reads that level`);
  }
  return rails;
}

/** The last render the page drew. */
function lastDrawn(panel: RealPanel): Msg {
  const drew = panel.sent.filter(isType("gridReady"));
  assert.ok(drew.length > 0, "a render was drawn");
  return drew[drew.length - 1];
}

suite("The rails and the probe follow the image drawn, not the one on its way (#1114)", function () {
  this.timeout(120_000);

  test("a restored section, before its turned-over render arrives", async () => {
    // A restored page paints in storage order (1000 mb at the top), then asks
    // for the Y axis and draws again turned over. Until that render lands,
    // the image on screen is still the first one.
    const { panel, close } = await levelsSection();
    try {
      const gate = panel.hold((m) => m.type === "gridReady" && m.options.orientation === "flipped");
      const received = panel.received.length;
      const sent = panel.sent.length;
      panel.rebuild();
      const ready = await waitUntil(() => panel.received.slice(received).find(isType("ready")), "the restored page");
      assert.strictEqual(ready.orientation, "north_up", "the ready paints in storage order");
      await panel.waitSent(isType("gridReady"), sent, "the restored page's render");
      const again = await waitUntil(
        () => panel.received.slice(received).find(isType("rerenderRequest")),
        "the render once the Y axis answers",
      );
      assert.strictEqual(again.orientation, "flipped", "the Y axis turns the rows over");
      await waitUntil(() => gate.held.find(isType("gridReady")), "that render, held back");
      assert.strictEqual(lastDrawn(panel).options.orientation, "north_up", "the image on screen is in storage order");
      await readsAsLabeled(panel, false, "while the turned-over render is on its way");

      await gate.release();
      await waitUntil(() => (lastDrawn(panel).options.orientation === "flipped" ? true : undefined), "the turned-over render");
      await readsAsLabeled(panel, true, "once it arrives");
    } finally {
      close();
    }
  });

  test("after Flip Y axis, with an axis answer landing before the render", async () => {
    // A restored page asks for its X axis and stepper axis as well. Those
    // answers are held, Flip Y axis is ticked, and one lands while the
    // render the box asked for is still on its way: it redraws the rails.
    const { panel, close } = await levelsSection();
    try {
      let toggled = false;
      const gate = panel.hold((m) => (m.type === "axisResult" && m.dim !== 0) || (toggled && m.type === "gridReady"));
      const received = panel.received.length;
      const sent = panel.sent.length;
      panel.rebuild();
      await waitUntil(() => panel.received.slice(received).find(isType("ready")), "the restored page");
      await panel.waitSent((m) => m.type === "gridReady" && m.options.orientation === "flipped", sent, "the turned-over render");
      await waitUntil(() => (gate.held.length >= 2 ? true : undefined), "the X and stepper axes' answers, held");
      await readsAsLabeled(panel, true, "before the box is ticked");

      toggled = true;
      const asked = panel.received.length;
      await panel.drive([{ id: "flip-y", checked: true }]);
      const flip = await waitUntil(
        () => panel.received.slice(asked).find(isType("rerenderRequest")),
        "the render Flip Y axis asks for",
      );
      assert.strictEqual(flip.orientation, "north_up", "the box asks for storage order");
      await waitUntil(() => gate.held.find(isType("gridReady")), "that render, held back");
      // An axis answer lands first.
      const axisAt = panel.sent.length;
      await gate.deliver(isType("axisResult"));
      await panel.waitSent(isType("axisResult"), axisAt, "the axis answers");
      assert.strictEqual(lastDrawn(panel).options.orientation, "flipped", "the image on screen is still turned over");
      await readsAsLabeled(panel, true, "after the axis answer, before the render");

      await gate.release();
      await waitUntil(() => (lastDrawn(panel).options.orientation === "north_up" ? true : undefined), "the render Flip Y asked for");
      await readsAsLabeled(panel, false, "once it arrives");
    } finally {
      close();
    }
  });

  test("a GRIB map, after picking a projection, before its render arrives", async () => {
    // A Lambert conformal grid, drawn as stored, then on Equirectangular:
    // the same point of the image is another cell of the grid. Until the
    // equirectangular render lands, a click reads the source view's cell.
    const p = await provider();
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1114-"));
    const file = path.join(dir, "lambert.grib2");
    fs.copyFileSync(
      path.join(extensionPath(), "..", "crates", "fieldglass-grib2", "tests", "fixtures", "eta_lambert_msg0.grib2"),
      file,
    );
    const editor = await openEditor(p, file);
    const panel = await openReal(p, () => editor.send({ type: "decodeGrid", messageIndex: 0 }));
    try {
      const first = await panel.waitSent(isType("gridReady"), 0, "the first render");
      assert.strictEqual(first.options.projection, "source", "drawn as stored");
      // A point near the top middle of the image, as a click there reads.
      const click = async (what: string): Promise<{ asked: Msg; read: Msg }> => {
        const received = panel.received.length;
        const sent = panel.sent.length;
        await panel.probe(0.15);
        const asked = await waitUntil(() => panel.received.slice(received).find(isType("probeRequest")), `the click (${what})`);
        const read = (await panel.waitSent(isType("probeResult"), sent, `the probe (${what})`)).result;
        return { asked, read };
      };
      const source = await click("the source view");
      assert.ok(source.read, "the click lands on the grid");

      const gate = panel.hold(isType("gridReady"));
      const received = panel.received.length;
      await panel.drive([{ id: "picker-projection", value: "equirectangular" }]);
      const render = await waitUntil(
        () => panel.received.slice(received).find(isType("rerenderRequest")),
        "the render the picker asks for",
      );
      assert.strictEqual(render.projection, "equirectangular", "the render asks for the new target");
      await waitUntil(() => gate.held.find(isType("gridReady")), "that render, held back");
      const waiting = await click("while the map is on its way");
      assert.strictEqual(waiting.asked.options.projection, "source", "the click asks in the projection on screen");
      assert.deepStrictEqual(
        [waiting.read?.gridI, waiting.read?.gridJ, waiting.read?.value],
        [source.read.gridI, source.read.gridJ, source.read.value],
        "and reads the cell on screen",
      );

      await gate.release();
      await waitUntil(
        () => (lastDrawn(panel).options.projection === "equirectangular" ? true : undefined),
        "the map",
      );
      const mapped = await click("on the map");
      assert.strictEqual(mapped.asked.options.projection, "equirectangular", "the click follows the map once drawn");
      // Otherwise the check above could not tell the two projections apart.
      assert.notDeepStrictEqual(
        [mapped.read?.gridI, mapped.read?.gridJ],
        [source.read.gridI, source.read.gridJ],
        "the same point of the map is another cell",
      );
    } finally {
      panel.dispose();
      editor.close();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});
