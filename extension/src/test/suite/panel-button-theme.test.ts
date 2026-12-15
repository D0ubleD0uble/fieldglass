// The render panel's buttons take the VS Code theme's colors (#1118).
//
// They had no styling, so in a dark theme they drew as the browser's default
// light-gray buttons. Every `<button>` the panel writes (Export PNG, Export
// CSV, the Animate transport row, the zoom buttons) now takes the theme's
// secondary button colors, a focus ring from `--vscode-focusBorder` (2px,
// offset 1px, #1717), and a dimmed look when disabled.
//
// Driven through the real panel in a light, a dark and the two
// high-contrast themes. The page resolves the theme's variables itself, with
// a probe element, so the test holds no copy of any theme's colors.

import * as assert from "assert";

import { type PanelButton, type PageState, type RealPanel } from "./real-panel";
import { inThemes, openAnimated, pageHasFocus } from "./themed-panel";

const THEMES = [
  ["Default Light Modern", "vscode-light"],
  ["Default Dark Modern", "vscode-dark"],
  ["Default High Contrast", "vscode-high-contrast"],
  ["Default High Contrast Light", "vscode-high-contrast-light"],
] as const;

/** Every button the slice panel writes. */
const IDS = [
  // The controls drawer's own button (#1054).
  "drawer-toggle",
  "cancel-work",
  "export-png",
  "export-csv",
  // Copy View as JSON and Save View… (#1528).
  "copy-view",
  "save-view",
  "anim-first",
  "anim-back",
  "anim-play",
  "anim-forward",
  "anim-last",
  "zoom-in",
  "zoom-out",
  "zoom-reset",
];

const TRANSPARENT = "rgba(0, 0, 0, 0)";
/** The browser's own button background, which an unstyled button draws. */
const BROWSER_GRAY = "rgb(239, 239, 239)";

/** Focus each button in turn, as the Tab key would, and read its ring. */
async function assertFocusRing(panel: RealPanel, theme: string): Promise<void> {
  await pageHasFocus(
    async () => (await panel.drive([])).docHasFocus,
    () => panel.takeFocus(),
    `the render panel in ${theme}`,
  );
  // A button that is put away (the zoom buttons on a panel that cannot zoom)
  // cannot take focus; its colors are still checked.
  const shown = (await panel.drive([])).panelButtons.filter((b) => b.shown).map((b) => b.id);
  assert.ok(shown.includes("export-png") && shown.includes("anim-play"), `the toolbar buttons are on screen in ${theme}`);
  for (const id of shown) {
    const state = await panel.drive([{ id, focus: true }]);
    const b = state.panelButtons.find((x) => x.id === id);
    assert.ok(b?.focused, `#${id} takes focus in ${theme}`);
    assert.notStrictEqual(
      b.focusOutlineStyle,
      "none",
      `#${id} has a focus ring in ${theme} (document.hasFocus()=${state.docHasFocus}, activeElement=${state.focused})`,
    );
    assert.strictEqual(b.focusOutlineColor, b.wantFocus, `#${id}'s ring is --vscode-focusBorder in ${theme}`);
    assertRingSize(b, `#${id} in ${theme}`);
  }
}

/** The ring is 2px, 1px clear of the button (#1717): a 1px ring was easy to
 *  lose among a table of identical buttons. */
function assertRingSize(b: PanelButton, at: string): void {
  assert.strictEqual(b.focusOutlineStyle, "solid", `${at}: the ring is a solid line`);
  assert.strictEqual(b.focusOutlineWidth, "2px", `${at}: the ring is 2px wide`);
  assert.strictEqual(b.focusOutlineOffset, "1px", `${at}: the ring is 1px clear of the button`);
}

/** The color checks every button gets, on either page. */
function assertButtons(all: PanelButton[], theme: string, kind: string): void {
  for (const b of all) {
    const at = `#${b.id} in ${theme}`;
    assert.strictEqual(b.background, b.wantBackground, `${at}: background is the theme's secondary button background`);
    assert.strictEqual(b.color, b.wantColor, `${at}: text is the theme's secondary button foreground`);
    assert.strictEqual(b.borderColor, b.wantBorder, `${at}: border is the theme's button or contrast border`);
    assert.ok(Number.parseFloat(b.opacity) === 1, `${at}: an enabled button is not dimmed, got ${b.opacity}`);
    assert.ok(
      Number.parseFloat(b.disabledOpacity) < 1,
      `${at}: a disabled button is dimmed, got ${b.disabledOpacity}`,
    );
  }
  // A probe that resolved nothing would make the checks above vacuous. The
  // text color is inherited, so it proves nothing: the background must be
  // really defined in light and dark, and the border in high contrast.
  const [first] = all;
  assert.ok(first, `${theme} has buttons`);
  if (kind === "vscode-light") {
    assert.notStrictEqual(first.wantBackground, TRANSPARENT, `${theme} defines a button background`);
  }
  if (kind === "vscode-dark") {
    // Dark Modern's secondary button is transparent with a hairline border,
    // so what proves the probe resolved is the border, and a background that
    // is not the browser's own gray.
    assert.notStrictEqual(first.wantBorder, TRANSPARENT, `${theme} gives buttons a border`);
    assert.notStrictEqual(first.wantBackground, BROWSER_GRAY, `${theme} is not the browser's gray button`);
  }
  if (kind.startsWith("vscode-high-contrast")) {
    assert.notStrictEqual(first.wantBorder, TRANSPARENT, `${theme} gives buttons a visible border`);
  }
}

function assertThemed(state: PageState, theme: string): void {
  assert.deepStrictEqual(
    state.panelButtons.map((b) => b.id).sort(),
    [...IDS].sort(),
    `the panel's buttons are the ones this test knows (${theme}); a new button must be themed and listed`,
  );
  assertButtons(state.panelButtons, theme, state.themeKind);
}

suite("Render panel buttons follow the theme (#1118)", function () {
  this.timeout(90_000);

  test("every button takes the theme's colors in light, dark and high-contrast themes, and the themes differ", async () => {
    const seen = new Map<string, string>();
    await inThemes(
      await openAnimated(),
      THEMES,
      async (state, theme, panel) => {
        assertThemed(state, theme);
        await assertFocusRing(panel, theme);
        seen.set(theme, state.panelButtons[0].background);
      },
    );
    // Light and dark really are different colors, so following the theme is
    // not the same as drawing one color in both.
    assert.notStrictEqual(seen.get("Default Light Modern"), seen.get("Default Dark Modern"));
  });
});
