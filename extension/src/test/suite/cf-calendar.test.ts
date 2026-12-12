// A CF time is counted on the calendar its file names (#1033).
//
// The panel counted every CF time on the proleptic Gregorian calendar, so a
// `360_day` axis at `360 days since 2000-01-01` read `2000-12-26` where the
// model means 2001-01-01, and a `noleap` axis drifted a day every four years.
// 0.6.1 showed those times as numbers instead. Now every calendar CF 1.12
// §4.4.2 defines with dates is counted on its own rules: `standard`
// (`gregorian`), `proleptic_gregorian`, `julian`, `noleap` (`365_day`),
// `all_leap` (`366_day`) and `360_day`. That covers every place a CF time is
// shown as a date: the slice steppers, the subtitle and the export name, the
// cross-section rails and their caption, and the line plot's ticks, which
// tick at round dates of the file's calendar. `none`, `utc`, `tai` and a
// calendar a file defines with `month_lengths` still read as numbers.
//
// The dates are cftime's (`tools/cf_calendar_oracle.py`, cftime 1.6.5), the
// table `fieldglass_core::cf::time` holds too. The engine hands each axis's
// dates over as `dates`, and the panel's labels are held to them.
//
// Driven through the real handle and the real panel on classic NetCDF files
// built here, and on ERSST v5, whose time is `360_day`.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";

import { loadNative } from "../../native";
import {
  axisDecimals,
  calendarTicks,
  composeExportName,
  coordinateTicks,
  formatAxisValue,
  formatCoordinate,
  heldSliceParts,
  memoAxisDecimals,
  railTicks,
  typesetMinus,
} from "../../render-panel";
import {
  classicNetcdf,
  extensionPath,
  isType,
  type Msg,
  openEditor,
  openReal,
  type PageState,
  provider,
  type RealPanel,
} from "./real-panel";

const UNITS = "days since 2000-01-01";
/** New Year's Day, the end of February, and day 360. */
const TIMES = [0, 59, 360];

/** What cftime 1.6.5 makes of each case (`tools/cf_calendar_oracle.py`):
 *  `[calendar, units, value, date]`, `null` where cftime refuses it or CF
 *  allows no date. CF 1.12 §4.4.2 allows no date before year 1 on `standard`
 *  and `julian`, where cftime writes `-0001-12-31T00:00:00` for `-1 days
 *  since 0001-01-01`; those two rows follow CF. */
const CFTIME_ORACLE: [string, string, number, string | null][] = [
  ["standard", "days since 1582-10-04", 0, "1582-10-04T00:00:00"],
  ["standard", "days since 1582-10-04", 1, "1582-10-15T00:00:00"],
  ["standard", "days since 1582-10-15", -1, "1582-10-04T00:00:00"],
  ["standard", "hours since 1800-01-01", -15769752, "0001-01-01T00:00:00"],
  ["standard", "days since 1500-02-28", 1, "1500-02-29T00:00:00"],
  ["standard", "days since 1900-02-28", 1, "1900-03-01T00:00:00"],
  ["standard", "days since 2000-02-28", 1, "2000-02-29T00:00:00"],
  ["standard", "days since 1500-02-29", 0, "1500-02-29T00:00:00"],
  ["standard", "days since 1700-02-29", 0, null],
  ["standard", "days since 2000-01-01", 360, "2000-12-26T00:00:00"],
  ["standard", "days since 0001-01-01", -1, null],
  ["standard", "days since 0000-01-01", 0, null],
  ["standard", "days since 1582-10-10", 0, null],
  ["gregorian", "days since 1582-10-04 12:00", 0.5, "1582-10-15T00:00:00"],
  ["proleptic_gregorian", "days since 0001-01-01", -1, "0000-12-31T00:00:00"],
  ["proleptic_gregorian", "days since 0001-01-01", -367, "-0001-12-31T00:00:00"],
  ["proleptic_gregorian", "days since 1500-02-28", 1, "1500-03-01T00:00:00"],
  ["proleptic_gregorian", "days since 1582-10-10", 0, "1582-10-10T00:00:00"],
  ["proleptic_gregorian", "days since 0000-01-01", 59, "0000-02-29T00:00:00"],
  ["julian", "days since 1900-02-28", 1, "1900-02-29T00:00:00"],
  ["julian", "days since 2100-02-28", 1, "2100-02-29T00:00:00"],
  ["julian", "days since 2000-01-01", 360, "2000-12-26T00:00:00"],
  ["julian", "days since 1582-10-10", 0, "1582-10-10T00:00:00"],
  ["julian", "days since 0001-01-01", -1, null],
  ["noleap", "days since 2000-01-01", 59, "2000-03-01T00:00:00"],
  ["noleap", "days since 2000-01-01", 365, "2001-01-01T00:00:00"],
  ["noleap", "days since 2000-01-01", 1460, "2004-01-01T00:00:00"],
  ["365_day", "days since 2000-02-28", 1, "2000-03-01T00:00:00"],
  ["noleap", "days since 0000-01-01", -1, "-0001-12-31T00:00:00"],
  ["noleap", "days since 2001-02-29", 0, null],
  ["all_leap", "days since 2001-01-01", 59, "2001-02-29T00:00:00"],
  ["366_day", "days since 2001-01-01", 366, "2002-01-01T00:00:00"],
  ["all_leap", "days since 1900-02-28", 1, "1900-02-29T00:00:00"],
  ["all_leap", "days since 0000-01-01", -1, "-0001-12-31T00:00:00"],
  ["360_day", "days since 2000-01-01", 360, "2001-01-01T00:00:00"],
  ["360_day", "days since 2000-01-01", 58, "2000-02-29T00:00:00"],
  ["360_day", "days since 2000-01-01", 59, "2000-02-30T00:00:00"],
  ["360_day", "days since 2000-01-01", 60, "2000-03-01T00:00:00"],
  ["360_day", "days since 2000-02-30", 0, "2000-02-30T00:00:00"],
  ["360_day", "days since 2000-02-31", 0, null],
  ["360_day", "days since 0000-01-01", -1, "-0001-12-30T00:00:00"],
  ["360_day", "minutes since 1870-01-01 00:00", 481140, "1870-12-05T03:00:00"],
  ["360_day", "hours since 2000-01-30 18:00", 7.5, "2000-02-01T01:30:00"],
  ["NoLeap", "days since 2000-01-01", 59, "2000-03-01T00:00:00"],
  ["none", "days since 2000-01-01", 360, null],
  ["utc", "days since 2000-01-01", 360, null],
];

/** A date as the panel labels one: the day alone at midnight, else the day
 *  and the minute. A year below 0 has no four-digit form, so the panel shows
 *  the number, as it does where there is no date. */
function label(iso: string | null, value: number): string {
  if (iso === null || iso.startsWith("-")) return typesetMinus(String(value));
  const time = iso.slice(11, 16);
  return time === "00:00" ? iso.slice(0, 10) : iso.slice(0, 10) + " " + time;
}

function fileOf(attrs: Record<string, string | number>): Buffer {
  return classicNetcdf(
    [["time", TIMES.length], ["lat", 3], ["lon", 3]],
    [
      { name: "time", dims: ["time"], attrs: { units: UNITS, ...attrs }, values: TIMES },
      { name: "lat", dims: ["lat"], attrs: { units: "degrees_north" }, values: [-10, 0, 10] },
      { name: "lon", dims: ["lon"], attrs: { units: "degrees_east" }, values: [0, 10, 20] },
      { name: "v", dims: ["time", "lat", "lon"], attrs: {}, values: Array.from({ length: 9 * TIMES.length }, (_, k) => k) },
    ],
  );
}

const onCalendar = (calendar: string) => fileOf({ calendar });

function handleOf(bytes: Buffer) {
  const native = loadNative();
  assert.ok(native, "native binding required");
  const handle = native.open(bytes);
  const found = handle.variables().find((v) => v.name.endsWith("v") || v.name.endsWith("sst"));
  assert.ok(found, "the file has its variable");
  return { handle, index: found.index };
}

async function timePanel(bytes: Buffer): Promise<{ panel: RealPanel; close: () => void }> {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1033-"));
  const file = path.join(dir, "t.nc");
  fs.writeFileSync(file, bytes);
  const { index } = handleOf(bytes);
  const p = await provider();
  const editor = await openEditor(p, file);
  const panel = await openReal(p, () => editor.send({ type: "renderVariable", variableIndex: index }));
  await panel.waitSent(isType("gridReady"), 0, "v drawn");
  await panel.waitSent((m: Msg) => m && m.type === "axisResult" && m.dim === 0, 0, "the time axis's values");
  return {
    panel,
    close: () => {
      panel.dispose();
      editor.close();
      fs.rmSync(dir, { recursive: true, force: true });
    },
  };
}

const drawn = (m: Msg) => m && m.type === "gridReady";

async function stepTime(panel: RealPanel, index: number): Promise<PageState> {
  const from = panel.sent.length;
  await panel.drive([{ selector: `#slice-dims .slice-number[data-dim="0"]`, value: index }]);
  await panel.waitSent(drawn, from, `the render at time ${index}`);
  return panel.drive([]);
}

const DATE = /^\d{4}-\d\d-\d\d/;
const NUMBER = /^\d+$/;

suite("A CF time is counted on its own calendar (#1033)", function () {
  this.timeout(120_000);

  test("the acceptance case: 360 on a 360_day calendar reads 2001-01-01, never 2000-12-26", () => {
    assert.strictEqual(formatAxisValue(360, UNITS, 0, "360_day"), "2001-01-01");
    // The control: on the Gregorian calendar the same value is that date.
    assert.strictEqual(formatAxisValue(360, UNITS, 0, null), "2000-12-26");
    assert.strictEqual(formatAxisValue(360, UNITS, 0, "standard"), "2000-12-26");
    assert.strictEqual(formatCoordinate(360, UNITS, 0, "360_day"), "2001-01-01");
    assert.strictEqual(formatCoordinate(360, UNITS, 0, null), "2000-12-26");
  });

  test("every case of the cftime table reads as cftime dates it", () => {
    const wrong = CFTIME_ORACLE.flatMap(([calendar, units, value, iso]) => {
      const got = formatAxisValue(value, units, 0, calendar);
      const want = label(iso, value);
      return got === want ? [] : [`${calendar} ${value} ${units}: ${got}, cftime ${want}`];
    });
    assert.deepStrictEqual(wrong, []);
  });

  test("calendar names are read in any case, and the ones not counted read as numbers", () => {
    const named: [string | null, string][] = [
      [null, "2000-12-26"],
      ["", "2000-12-26"],
      [" STANDARD ", "2000-12-26"],
      ["Gregorian", "2000-12-26"],
      ["Proleptic_Gregorian", "2000-12-26"],
      ["Julian", "2000-12-26"],
      ["NOLEAP", "2000-12-27"],
      ["365_day", "2000-12-27"],
      ["366_DAY", "2000-12-26"],
      ["All_Leap", "2000-12-26"],
      ["360_DAY", "2001-01-01"],
    ];
    for (const [calendar, date] of named) {
      assert.strictEqual(formatAxisValue(360, UNITS, 0, calendar), date, JSON.stringify(calendar));
    }
    for (const calendar of ["none", "utc", "tai", "126 kyr B.P.", "360"]) {
      assert.strictEqual(formatAxisValue(360, UNITS, 0, calendar), "360", `${calendar} is not counted`);
      assert.strictEqual(formatCoordinate(360, UNITS, 0, calendar), "360 days since 2000-01-01", "never a bare count");
    }
  });

  test("ticks fall on round dates of the axis's own calendar", () => {
    // A 360_day year in quarters: 90 days each, where the Gregorian ones are
    // 91, 91, 92 and 92 days.
    const quarters = calendarTicks(0, 360, UNITS, 4, 30, "360_day");
    assert.deepStrictEqual(quarters, [
      { value: 0, text: "2000-01-01" },
      { value: 90, text: "2000-04-01" },
      { value: 180, text: "2000-07-01" },
      { value: 270, text: "2000-10-01" },
      { value: 360, text: "2001-01-01" },
    ]);
    assert.deepStrictEqual(
      calendarTicks(0, 360, UNITS, 4, 30, "standard")?.map((t) => t.value),
      [0, 91, 182, 274],
      "the control: Gregorian quarters",
    );
    // Every 360_day month has a 16th, February's included.
    const february = calendarTicks(30, 60, UNITS, 2, 1, "360_day");
    assert.deepStrictEqual(february, [
      { value: 30, text: "2000-02-01" },
      { value: 45, text: "2000-02-16" },
      { value: 60, text: "2000-03-01" },
    ]);
    // Four noleap years are 1460 days; four Gregorian ones from 2000 are 1461.
    const years = calendarTicks(0, 1460, UNITS, 5, 1, "noleap");
    assert.deepStrictEqual(years?.map((t) => t.value), [0, 365, 730, 1095, 1460]);
    assert.deepStrictEqual(years?.map((t) => t.text), ["2000-01-01", "2001-01-01", "2002-01-01", "2003-01-01", "2004-01-01"]);
    // all_leap years are 366 days, every one of them.
    const leap = calendarTicks(0, 1464, UNITS, 5, 1, "all_leap");
    assert.deepStrictEqual(leap?.map((t) => t.value), [0, 366, 732, 1098, 1464]);
    // Julian 1900 is a leap year: 1 March is day 60, not 59.
    const march = calendarTicks(0, 90, "days since 1900-01-01", 3, 1, "julian");
    assert.ok(march?.some((t) => t.value === 60 && t.text === "1900-03-01"), JSON.stringify(march));
    const gregorianMarch = calendarTicks(0, 90, "days since 1900-01-01", 3, 1, "standard");
    assert.ok(gregorianMarch?.some((t) => t.value === 59 && t.text === "1900-03-01"), JSON.stringify(gregorianMarch));
    // A calendar that is not counted has no dates to tick at.
    assert.strictEqual(calendarTicks(0, 720, UNITS, 5, 180, "none"), null);
  });

  test("coordinate ticks, rails and decimals date a 360_day axis", () => {
    const axis = { coordinates: [0, 90, 180, 270, 360], units: UNITS, calendar: "360_day" };
    const ticks = coordinateTicks(axis, 5);
    assert.deepStrictEqual(ticks?.map((t) => [t.index, t.text]), [
      [0, "2000-01-01"], [1, "2000-04-01"], [2, "2000-07-01"], [3, "2000-10-01"], [4, "2001-01-01"],
    ]);
    const rail = railTicks(axis, 5, 5).map((t) => t.text);
    assert.deepStrictEqual(rail, ["2000-01-01", "2000-04-01", "2000-07-01", "2000-10-01", "2001-01-01"]);
    // Six hours apart is whole minutes, the flag for seconds off.
    assert.strictEqual(axisDecimals([0, 0.25, 0.5], UNITS, "360_day"), 0);
    // A calendar that is not counted ticks at round numbers.
    const plain = coordinateTicks({ ...axis, calendar: "none" }, 5);
    assert.ok(plain?.every((t) => t.text === String(t.value)), `numbers: ${plain?.map((t) => t.text).join(", ")}`);
    assert.strictEqual(axisDecimals([0, 0.25, 0.5], UNITS, "none"), 2);
  });

  test("the engine's dates and the panel's labels agree on every calendar", () => {
    for (const calendar of ["standard", "proleptic_gregorian", "julian", "noleap", "all_leap", "360_day", "Gregorian"]) {
      const { handle, index } = handleOf(onCalendar(calendar));
      const time = handle.axisValues(index, 0);
      assert.strictEqual(time.calendar, calendar);
      assert.ok(time.dates, `${calendar}: the engine dates the axis`);
      const panel = (time.coordinates ?? []).map((v) => formatAxisValue(v, time.units, 0, time.calendar));
      assert.deepStrictEqual(panel, time.dates.map((d, i) => label(d, TIMES[i])), calendar);
      const line = handle.decodeLine({ variable: index, alongDim: 0, sliceIndices: [0, 1, 1] });
      assert.deepStrictEqual(line.coordinateDates, time.dates, `${calendar}: the line carries the dates`);
    }
    const day59 = (calendar: string) => {
      const { handle, index } = handleOf(onCalendar(calendar));
      return handle.axisValues(index, 0).dates?.[1];
    };
    assert.strictEqual(day59("360_day"), "2000-02-30T00:00:00");
    assert.strictEqual(day59("noleap"), "2000-03-01T00:00:00");
    assert.strictEqual(day59("standard"), "2000-02-29T00:00:00");
    const none = handleOf(onCalendar("none"));
    assert.strictEqual(none.handle.axisValues(none.index, 0).dates, null, "none has no dates");
  });

  test("the real handle carries the calendar, and the export name reads the date", () => {
    const { handle, index } = handleOf(onCalendar("360_day"));
    const held = heldSliceParts(
      ["time", "lat", "lon"],
      { yDim: 1, xDim: 2, sliceIndices: [2, 0, 0] },
      (dim) => handle.axisValues(index, dim),
      memoAxisDecimals,
    );
    assert.strictEqual(held?.[0].coordinate, "2001-01-01");
    const name = composeExportName({ index, parameter: "v" }, { kind: "variable", name: "t.nc" }, "png", held ?? []);
    assert.ok(name.includes("2001-01-01"), name);
    assert.ok(!name.includes("2000-12-26"), name);

    // A file that states no calendar is standard, and its times are
    // Gregorian dates.
    const plain = handleOf(fileOf({}));
    assert.strictEqual(plain.handle.axisValues(plain.index, 0).calendar, null);
    const dated = heldSliceParts(
      ["time", "lat", "lon"],
      { yDim: 1, xDim: 2, sliceIndices: [2, 0, 0] },
      (dim) => plain.handle.axisValues(plain.index, dim),
      memoAxisDecimals,
    );
    assert.strictEqual(dated?.[0].coordinate, "2000-12-26");
  });

  test("ERSST v5, a real 360_day file, reads its date", () => {
    const ersst = handleOf(fs.readFileSync(path.join(extensionPath(), "src", "test", "fixtures", "ersst_v5_187001_cdf1.nc")));
    const time = ersst.handle.axisValues(ersst.index, 0);
    assert.strictEqual(time.calendar, "360_day");
    assert.deepStrictEqual(time.dates, ["1870-01-01T00:00:00"]);
    assert.strictEqual(formatCoordinate(time.coordinates?.[0] ?? NaN, time.units, 0, time.calendar), "1870-01-01");
  });

  test("a calendar defined by month_lengths reads as numbers and says why", () => {
    // CF 1.12 §4.4.5. A real one lists twelve lengths; one number is enough
    // to name the attribute, which is what the engine reads.
    const { handle, index } = handleOf(fileOf({ month_lengths: 30 }));
    const time = handle.axisValues(index, 0);
    assert.strictEqual(time.dates, null);
    assert.strictEqual(time.notDated, "not shown as a date: its calendar is one the file defines with month_lengths");
    const held = heldSliceParts(
      ["time", "lat", "lon"],
      { yDim: 1, xDim: 2, sliceIndices: [2, 0, 0] },
      (dim) => handle.axisValues(index, dim),
      memoAxisDecimals,
    );
    assert.strictEqual(held?.[0].coordinate, "360 days since 2000-01-01");
  });

  test("the stepper and the subtitle read the 360_day date", async () => {
    const { panel, close } = await timePanel(onCalendar("360_day"));
    try {
      let state = await stepTime(panel, 1);
      assert.strictEqual(state.steppers?.main.find((s) => s.dim === 0)?.coordinate, "2000-02-30");
      state = await stepTime(panel, 2);
      const time = state.steppers?.main.find((s) => s.dim === 0);
      assert.strictEqual(time?.coordinate, "2001-01-01");
      assert.ok(state.subtitle.endsWith(" · time 2001-01-01"), state.subtitle);
      assert.ok(!state.subtitle.includes("2000-12-26"), state.subtitle);
    } finally {
      close();
    }
  });

  test("the control: the same file on the standard calendar reads the Gregorian date", async () => {
    const { panel, close } = await timePanel(onCalendar("standard"));
    try {
      const state = await stepTime(panel, 2);
      assert.strictEqual(state.steppers?.main.find((s) => s.dim === 0)?.coordinate, "2000-12-26");
      assert.ok(state.subtitle.endsWith(" · time 2000-12-26"), state.subtitle);
    } finally {
      close();
    }
  });

  test("a time on the none calendar still reads its number", async () => {
    const { panel, close } = await timePanel(onCalendar("none"));
    try {
      const state = await stepTime(panel, 2);
      assert.strictEqual(state.steppers?.main.find((s) => s.dim === 0)?.coordinate, "360 days since 2000-01-01");
    } finally {
      close();
    }
  });

  test("a time × latitude section's rail reads noleap dates", async () => {
    const { panel, close } = await timePanel(onCalendar("noleap"));
    try {
      const from = panel.sent.length;
      await panel.drive([{ id: "slice-y", value: 1 }, { id: "slice-x", value: 0 }]);
      await panel.waitSent((m: Msg) => drawn(m) && m.width === TIMES.length, from, "the time × lat section");
      let rails = (await panel.drive([])).rails;
      for (let i = 0; i < 100 && !(rails?.shown && rails.x.length >= 2); i++) {
        await new Promise((resolve) => setTimeout(resolve, 100));
        rails = (await panel.drive([])).rails;
      }
      assert.ok(rails?.shown, "the rails are shown");
      const texts = rails.x.map((l) => l.text);
      assert.ok(texts.length >= 2, `time labels: ${texts.join(", ")}`);
      assert.ok(texts.every((t) => DATE.test(t)), `dates: ${texts.join(", ")}`);
      // Day 59 is 1 March and day 360 is 27 December on noleap.
      assert.ok(texts.includes("2000-12-27") || texts.includes("2000-03-01"), `noleap dates: ${texts.join(", ")}`);
      assert.ok(!texts.includes("2000-12-26") && !texts.includes("2000-02-29"), `no Gregorian dates: ${texts.join(", ")}`);
    } finally {
      close();
    }
  });

  test("a line plot along a 360_day time ticks its dates", async () => {
    const { panel, close } = await timePanel(onCalendar("360_day"));
    try {
      await panel.drive([{ id: "line-toggle", checked: true }]);
      let from = panel.sent.length;
      await panel.probe();
      await panel.waitSent(isType("probeResult"), from, "the probe's answer");
      await panel.waitSent(isType("lineResult"), from, "the line");
      from = panel.sent.length;
      await panel.drive([{ id: "line-axis", value: "0" }]);
      const line = await panel.waitSent(isType("lineResult"), from, "the line along time");
      assert.strictEqual(line.result?.coordinateCalendar, "360_day", "the line carries its calendar to the page");
      let labels: string[] = [];
      for (let i = 0; i < 100; i++) {
        labels = ((await panel.drive([])).linePlot?.plot.x ?? []).map((l) => l.text);
        if (labels.length >= 2 && labels.every((t) => DATE.test(t))) break;
        await new Promise((resolve) => setTimeout(resolve, 100));
      }
      assert.ok(labels.length >= 2, `time ticks drawn: ${labels.join(", ")}`);
      assert.ok(labels.every((t) => DATE.test(t) && !NUMBER.test(t)), `dates: ${labels.join(", ")}`);
      // Round dates of the 360_day year: each on the 1st (or the 16th) of a
      // 30-day month, so a day number that is a whole number of months.
      const days = labels.map((t) => (Number(t.slice(0, 4)) - 2000) * 360 + (Number(t.slice(5, 7)) - 1) * 30 + Number(t.slice(8, 10)) - 1);
      assert.ok(days.every((d) => d >= 0 && d <= 360), `in the span: ${labels.join(", ")}`);
      assert.ok(!labels.includes("2000-12-26"), labels.join(", "));
    } finally {
      close();
    }
  });
});
