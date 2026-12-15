// A control unavailable only for now stays on screen, disabled, and says why
// (#1058): the reason is the tooltip of the control and of its label, and the
// text its aria-describedby names, so a screen reader reads it with the
// control. Log₁₀ names the value that rules it out, and the reason follows
// the state: a range with a positive floor makes Log₁₀ usable again, and the
// reason and its description go.
//
// Through the real panel: a slice panel on ERSST (sea surface temperature,
// whose sea-ice cells are below 0 °C, on a variable with a time and a level of
// one slice each), and a GRIB panel whose Compare draws a field of zeros.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";

import { loadNative } from "../../native";
import { formatReading, logScaleReason, singleSliceReason } from "../../render-panel";
import { type DisabledControl, extensionPath, isType, type Msg, openEditor, openReal, type PageState, provider, type RealPanel } from "./real-panel";

const fixture = (name: string) => path.join(extensionPath(), "src", "test", "fixtures", name);
const MANUAL = { selector: 'input[name="range-mode"][value="manual"]', checked: true };
const AUTO = { selector: 'input[name="range-mode"][value="auto"]', checked: true };

/** Every disabled control on screen says why, the same way three times over:
 *  its tooltip, its label's, and the text its aria-describedby names. */
function assertEveryReasonStated(state: PageState, what: string): void {
  for (const c of state.disabledControls.filter((d) => d.shown)) {
    assert.ok(c.title, `${what}: ${c.id} has a tooltip`);
    assert.strictEqual(c.description, c.title, `${what}: ${c.id} is described by its reason`);
    if (c.labelTitle !== null) assert.strictEqual(c.labelTitle, c.title, `${what}: ${c.id}'s label shows the reason`);
  }
}

function control(state: PageState, id: string): DisabledControl | undefined {
  return state.disabledControls.find((c) => c.id === id);
}

/** Log₁₀ shown, disabled, with `reason` as its tooltip, its label's tooltip
 *  and its description. */
function assertLogDisabled(state: PageState, reason: string, what: string): void {
  const log = control(state, "scale-log");
  assert.ok(log, `${what}: Log₁₀ is disabled`);
  assert.deepStrictEqual(log, { id: "scale-log", shown: true, title: reason, labelTitle: reason, description: reason }, what);
  assert.strictEqual(state.logBox?.describedBy, "scale-log-reason", what);
}

/** Log₁₀ usable, with no reason left on it. */
function assertLogUsable(state: PageState, what: string): void {
  assert.strictEqual(control(state, "scale-log"), undefined, `${what}: Log₁₀ is not disabled`);
  assert.deepStrictEqual(
    state.logBox && { disabled: state.logBox.disabled, title: state.logBox.title, labelTitle: state.logBox.labelTitle, describedBy: state.logBox.describedBy },
    { disabled: false, title: "", labelTitle: "", describedBy: null },
    `${what}: no tooltip or description left over`,
  );
  // A node once written holds no stale reason for another reader (#1059).
  assert.ok(!state.logBox?.reasonNode, `${what}: the reason node is empty`);
}

suite("A control unavailable for now says why (#1058)", function () {
  this.timeout(120_000);

  test("a slice panel: Log₁₀ names the field's minimum, the one-slice steppers say so, and a typed range moves the reason", async () => {
    const native = loadNative();
    assert.ok(native, "native binding required");
    const file = fixture("ersst_v5_187001_cdf1.nc");
    const sst = native.open(fs.readFileSync(file)).variables().find((v) => v.name === "sst");
    assert.ok(sst, "the fixture has sst");
    const p = await provider();
    const editor = await openEditor(p, file);
    const panel = await openReal(p, () => editor.send({ type: "renderVariable", variableIndex: sst.index }));
    try {
      const first = await panel.waitSent(isType("gridReady"), 0, "the first render");
      assert.ok(first.usedMin < 0, `sea ice is below 0 °C: ${first.usedMin}`);
      let state = await panel.drive([]);
      const dataReason = logScaleReason({ kind: "data", min: first.usedMin }, false);
      assert.strictEqual(dataReason, "Log scale needs all values > 0; current min " + formatReading(first.usedMin, 4));
      assert.match(dataReason, /current min −\d/, "the minimum with its minus sign");
      assertLogDisabled(state, dataReason, "the field's own minimum");

      // time and lev hold one slice each: their steppers stay, disabled, and
      // say there is nothing to step.
      for (const [dim, name] of [[0, "time"], [1, "lev"]] as const) {
        for (const c of state.disabledControls.filter((d) => d.id === `slice-dims[data-dim=${dim}]`)) {
          const reason = singleSliceReason(name);
          assert.deepStrictEqual(c, { id: c.id, shown: true, title: reason, labelTitle: reason, description: reason }, `${name} stepper`);
        }
        assert.strictEqual(state.disabledControls.filter((d) => d.id === `slice-dims[data-dim=${dim}]`).length, 2, `${name}: slider and number box`);
      }
      assertEveryReasonStated(state, "on open");

      // A typed minimum above 0 gives Log₁₀ its floor: usable, reason gone.
      state = await panel.drive([MANUAL, { id: "range-min", value: 1 }, { id: "range-max", value: 30 }]);
      assertLogUsable(state, "a manual minimum of 1");
      assertEveryReasonStated(state, "a manual minimum of 1");

      // A typed minimum below 0 takes it away again, naming what was typed.
      state = await panel.drive([{ id: "range-min", value: "-3.2" }]);
      assertLogDisabled(state, "Log scale needs a minimum > 0; manual min −3.2", "a manual minimum of −3.2");
      assertEveryReasonStated(state, "a manual minimum of −3.2");

      // Back to Auto: the field's minimum decides again.
      const from = panel.sent.length;
      await panel.drive([AUTO]);
      await panel.waitSent(isType("gridReady"), from, "the automatic render");
      state = await panel.drive([]);
      assertLogDisabled(state, dataReason, "back to Auto");
    } finally {
      panel.dispose();
      editor.close();
    }
  });

  test("a GRIB panel: a difference of zeros disables Log₁₀ with its minimum, and a field with a positive floor makes it usable again", async () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1058-"));
    const triple = path.join(dir, "triple.grib2");
    const bytes = fs.readFileSync(fixture("regular_latlon_surface.grib2"));
    fs.writeFileSync(triple, Buffer.concat([bytes, bytes, bytes]));
    const p = await provider();
    const editor = await openEditor(p, triple);
    let panel: RealPanel | undefined;
    try {
      panel = await openReal(p, () => editor.send({ type: "decodeGrid", messageIndex: 0 }));
      const first = await panel.waitSent(isType("gridReady"), 0, "the first render");
      assert.ok(first.usedMin > 0, `the field has a positive floor: ${first.usedMin}`);
      let state = await panel.drive([]);
      assertLogUsable(state, "a positive field");
      assert.deepStrictEqual(state.disabledControls.filter((d) => d.shown), [], "nothing on screen is disabled");

      // Log₁₀ on, then A − A: Rust refuses log₁₀ of a field of zeros, the
      // page draws it linearly, and Log₁₀ says why it went off.
      let from = panel.sent.length;
      await panel.drive([{ id: "scale-log", checked: true }]);
      await panel.waitSent((m: Msg) => m.type === "gridReady" && m.options.scaleMode === "log10", from, "the log10 map");
      from = panel.sent.length;
      await panel.drive([{ id: "compare-op", value: "a_minus_b" }, { id: "compare-field-b", value: 1 }]);
      const zeros = await panel.waitSent((m: Msg) => m.type === "gridReady" && m.options.scaleMode !== "log10", from, "the linear difference");
      assert.strictEqual(zeros.usedMin, 0, "A − A is zero");
      state = await panel.drive([]);
      assertLogDisabled(state, "Log scale needs all values > 0; current min 0.000", "a difference of zeros");
      assert.strictEqual(state.logBox?.checked, false, "the tick went with it");
      assertEveryReasonStated(state, "a difference of zeros");

      // Compare off: the field's own range has a positive floor again.
      from = panel.sent.length;
      await panel.drive([{ id: "compare-op", value: "" }]);
      const back = await panel.waitSent(isType("gridReady"), from, "the single field again");
      assert.ok(back.usedMin > 0);
      state = await panel.drive([]);
      assertLogUsable(state, "the field's own range");
    } finally {
      panel?.dispose();
      editor.close();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});
