// The fields that show only while their toggle is on are hidden while it is
// off (#1260). The rule was once styled for the graticule spacing and the
// Bounds fields only, so the contour interval box showed with Contours
// unticked; every control now takes it from one function (controlStates,
// #1054). Read through the real panel's layout.

import * as assert from "assert";
import * as path from "path";

import { extensionPath, isType, openEditor, openReal, provider } from "./real-panel";

const FIXTURE = () => path.join(extensionPath(), "src", "test", "fixtures", "regular_latlon_surface.grib2");

suite("Toggle-dependent fields hide with their toggle (#1260)", () => {
  test("contour interval, graticule spacing and the Bounds fields follow their toggles", async () => {
    const p = await provider();
    const editor = await openEditor(p, FIXTURE());
    const panel = await openReal(p, () => editor.send({ type: "decodeGrid", messageIndex: 0 }));
    try {
      await panel.waitSent(isType("gridReady"), 0, "the first render");
      let state = await panel.drive([]);
      assert.deepStrictEqual(state.fieldVisibility, {
        "graticule-spacing-label": "hidden",
        "contour-interval-label": "hidden",
        "contours-only-label": "hidden",
        "bounds-manual-fields": "hidden",
      });

      state = await panel.drive([{ id: "overlay-contours", checked: true }]);
      assert.strictEqual(state.fieldVisibility["contour-interval-label"], "visible", "Contours on");
      assert.strictEqual(state.fieldVisibility["contours-only-label"], "visible", "only, Contours on");
      assert.strictEqual(state.fieldVisibility["graticule-spacing-label"], "hidden");
      state = await panel.drive([{ id: "overlay-contours", checked: false }]);
      assert.strictEqual(state.fieldVisibility["contour-interval-label"], "hidden", "Contours off again");
      assert.strictEqual(state.fieldVisibility["contours-only-label"], "hidden", "only, Contours off again");

      // "only" hides the raster, so with Contours off it must not (#1265): the
      // map would be blank. Unticking Contours brings the raster back, and
      // ticking "only" with Contours off does nothing to it.
      state = await panel.drive([
        { id: "overlay-contours", checked: true },
        { id: "contours-only", checked: true },
      ]);
      assert.strictEqual(state.canvasVisibility, "hidden", "Contours and only: the raster is hidden");
      state = await panel.drive([{ id: "overlay-contours", checked: false }]);
      assert.strictEqual(state.canvasVisibility, "visible", "Contours unticked: the raster is back");
      state = await panel.drive([{ id: "contours-only", checked: false }]);
      state = await panel.drive([{ id: "contours-only", checked: true }]);
      assert.strictEqual(state.canvasVisibility, "visible", "only ticked with Contours off");
      state = await panel.drive([{ id: "overlay-contours", checked: true }]);
      assert.strictEqual(state.canvasVisibility, "hidden", "Contours ticked again with only still ticked");
      state = await panel.drive([
        { id: "contours-only", checked: false },
        { id: "overlay-contours", checked: false },
      ]);

      state = await panel.drive([{ id: "overlay-graticule", checked: true }]);
      assert.strictEqual(state.fieldVisibility["graticule-spacing-label"], "visible", "Graticule on");
      // A tab switch reloads the page from its saved state, which keeps the
      // Graticule toggle under its layers (#1530).
      let from = panel.sent.length;
      await panel.hideShow();
      await panel.waitSent(isType("gridReady"), from, "the render after a hide and show");
      state = await panel.drive([]);
      assert.strictEqual(state.fieldVisibility["graticule-spacing-label"], "visible", "Graticule on, shown again");
      state = await panel.drive([{ id: "overlay-graticule", checked: false }]);
      from = panel.sent.length;
      await panel.hideShow();
      await panel.waitSent(isType("gridReady"), from, "the render after a second hide and show");
      state = await panel.drive([]);
      assert.strictEqual(state.fieldVisibility["graticule-spacing-label"], "hidden", "Graticule off, shown again");
      // Bounds is a row of the lat/lon warps only.
      from = panel.sent.length;
      await panel.drive([{ id: "picker-projection", value: "equirectangular" }]);
      await panel.waitSent(isType("gridReady"), from, "the render on equirectangular");
      state = await panel.drive([]);
      assert.strictEqual(state.fieldVisibility["bounds-manual-fields"], "hidden", "Bounds Auto");
      state = await panel.drive([{ selector: 'input[name="bounds-mode"][value="manual"]', checked: true }]);
      assert.strictEqual(state.fieldVisibility["bounds-manual-fields"], "visible", "Bounds Manual");
      state = await panel.drive([{ selector: 'input[name="bounds-mode"][value="auto"]', checked: true }]);
      assert.strictEqual(state.fieldVisibility["bounds-manual-fields"], "hidden", "Bounds Auto");
    } finally {
      panel.dispose();
      editor.close();
    }
  });
});
