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
});
