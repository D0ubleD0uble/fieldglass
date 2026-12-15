// The pages' CSS has to work on the Chromium of the oldest VS Code the
// extension supports, 1.85 (Chromium 114), and PR CI runs only the latest
// one (#2125). A declaration Chromium 114 cannot parse is dropped whole, so a
// CSS function newer than that needs the same property, without it, on the
// line before: the older Chromium keeps that one, and a newer one takes the
// second. `round(down, …)` on the drawer's width lost it on 1.85, and the map
// collapsed to a 2 px box.

import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";

import { steppedWidthCss } from "../../stepped-width";

/** CSS functions Chromium 114 does not have: the stepped-value and sign-related
 *  ones (125 and later), `light-dark()` (123), `calc-size()` (129) and anchor
 *  positioning (125). */
const NEWER = /(?<![.\w-])(round|mod|rem|abs|sign|light-dark|calc-size|anchor|anchor-size)\(/;

/** A declaration: `property: value;` on its own line. */
const DECLARATION = /^\s*(-?[a-z][a-z-]*)\s*:\s*(.+);\s*$/;

/** The extension's own sources, every page's CSS among them. */
const SRC = path.resolve(__dirname, "..", "..", "..", "src");

function sources(dir: string): string[] {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) return e.name === "test" ? [] : sources(p);
    return e.name.endsWith(".ts") ? [p] : [];
  });
}

suite("The pages' CSS on VS Code 1.85's Chromium (#2125)", () => {
  test("a declaration with a CSS function newer than Chromium 114 follows a fallback for the same property", () => {
    const files = sources(SRC);
    assert.ok(files.some((f) => f.endsWith("render-panel.ts")), `no sources under ${SRC}`);
    const missing: string[] = [];
    for (const file of files) {
      const lines = fs.readFileSync(file, "utf8").split("\n");
      lines.forEach((line, i) => {
        const decl = DECLARATION.exec(line);
        if (!decl || !NEWER.test(decl[2])) return;
        const before = DECLARATION.exec(lines[i - 1] ?? "");
        if (!before || before[1] !== decl[1] || NEWER.test(before[2])) {
          missing.push(`${path.relative(SRC, file)}:${i + 1}: ${line.trim()}`);
        }
      });
    }
    assert.deepStrictEqual(missing, [], "no fallback on the line before");
  });

  // The steps, read as Chromium 114 reads them, at 16 px to the rem: at every
  // container width the clamp's width is taken down to a whole pixel, and by
  // less than the half rem a step spans.
  for (const [what, min, fraction, max] of [["drawer", 18, 0.34, 26], ["file list", 13, 0.24, 22]] as const) {
    test(`the ${what}'s width without round() is whole at every container width`, () => {
      const css = steppedWidthCss(".box", "c", min, fraction, max);
      const steps = Array.from(css.matchAll(/min-width: ([\d.]+)rem\) \{ \.box \{ width: ([\d.]+)rem;/g), (m) => ({
        from: Number(m[1]) * 16,
        width: Number(m[2]) * 16,
      }));
      assert.strictEqual(steps.length, (max - min) * 2 + 1);
      for (let px = 300; px <= 2000; px += 0.25) {
        const clamp = Math.min(Math.max(min * 16, fraction * px), max * 16);
        const step = steps.filter((s) => px >= s.from).pop();
        const width = step ? step.width : clamp;
        assert.ok(Number.isInteger(width) && width <= clamp && clamp - width < 8, `${px} px: ${width} for ${clamp}`);
      }
    });
  }

  test("each stepped width steps the clamp its file writes", () => {
    let calls = 0;
    for (const file of sources(SRC)) {
      const text = fs.readFileSync(file, "utf8");
      for (const m of text.matchAll(/steppedWidthCss\("([^"]+)", "[^"]+", ([\d.]+), ([\d.]+), ([\d.]+)\)/g)) {
        calls++;
        const clamp = `width: clamp(${m[2]}rem, ${Math.round(Number(m[3]) * 100)}cqi, ${m[4]}rem);`;
        assert.ok(text.includes(clamp), `${path.relative(SRC, file)}: ${m[1]} steps ${clamp}`);
      }
    }
    assert.strictEqual(calls, 2, "the drawer and the file list");
  });
});
