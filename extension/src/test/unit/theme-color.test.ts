// A theme color is seeded into a map line's color input as `#rrggbb` (#1056).
//
// The map's line colors now come from the colors the extension contributes,
// which a theme or `workbench.colorCustomizations` sets in any CSS form,
// often with an alpha. The input takes only `#rrggbb`, and silently shows
// black for anything else. Plain mocha.

import * as assert from "assert";

import { toHexColor } from "../../webview/render-panel/theme-color";

suite("A theme color as a color input holds it (#1056)", () => {
  test("six-digit hex is kept", () => {
    assert.strictEqual(toHexColor("#4f9fd8"), "#4f9fd8");
    assert.strictEqual(toHexColor("  #CCCCCC "), "#CCCCCC");
  });

  test("an alpha is dropped, in either hex form", () => {
    assert.strictEqual(toHexColor("#ff00ff80"), "#ff00ff");
    assert.strictEqual(toHexColor("#f0f8"), "#ff00ff");
  });

  test("three-digit hex is widened", () => {
    assert.strictEqual(toHexColor("#fff"), "#ffffff");
    assert.strictEqual(toHexColor("#0a3"), "#00aa33");
  });

  test("rgb() and rgba() are written as hex", () => {
    assert.strictEqual(toHexColor("rgb(59, 59, 59)"), "#3b3b3b");
    assert.strictEqual(toHexColor("rgba(255, 0, 255, 0.5)"), "#ff00ff");
  });

  test("anything else is white, never a value the input would turn black", () => {
    for (const bad of ["", "red", "#12", "#12345", "#1234567", "#gggggg", "hsl(0, 0%, 50%)"]) {
      assert.strictEqual(toHexColor(bad), "#ffffff", JSON.stringify(bad));
    }
  });
});
