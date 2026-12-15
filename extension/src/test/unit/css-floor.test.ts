// The pages' CSS has to work on the Chromium of the oldest VS Code the
// extension supports, 1.85 (Chromium 114), and PR CI runs only the latest
// one (#2125). A declaration Chromium 114 cannot parse is dropped whole, so a
// CSS function newer than that needs the same property, without it, in the
// declaration just before: the older Chromium keeps that one, and a newer one
// takes the second. `round(down, …)` on the drawer's width lost it on 1.85,
// and the map collapsed to a 2 px box.

import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";

import { steppedWidthCss } from "../../stepped-width";

/** CSS functions Chromium 114 does not have: the stepped-value and sign-related
 *  ones (125 and later), `light-dark()` (123), `calc-size()` (129) and anchor
 *  positioning (125). */
const NEWER = /(?<![.\w-])(round|mod|rem|abs|sign|light-dark|calc-size|anchor|anchor-size)\(/;

/** A declaration, `property: value`, as the text between two of `;`, `{`
 *  and `}`: one on a line of its own or several on one line, a value over
 *  more than one line, and the last in a rule with no `;` after it. */
const DECLARATION = /^\s*(-?[a-z][a-z-]*)\s*:\s*([\s\S]+?)\s*$/;

/** `text` with its comments blanked, newlines kept, so a comment that names
 *  a function, or holds a `;`, is not read as CSS. */
function uncommented(text: string): string {
  const blank = (s: string) => s.replace(/[^\n]/g, " ");
  return text.replace(/\/\*[\s\S]*?\*\//g, blank).replace(/\/\/[^\n]*/g, blank);
}

/** Each declaration in `text` that uses a CSS function newer than Chromium
 *  114 without a declaration of the same property, using none, just before
 *  it in the same rule. As `line: declaration`. */
function unguarded(text: string): string[] {
  const css = uncommented(text);
  const found: string[] = [];
  let before: RegExpExecArray | null = null;
  let start = 0;
  for (let i = 0; i <= css.length; i++) {
    const c = css[i];
    if (i < css.length && c !== ";" && c !== "{" && c !== "}") continue;
    const decl = DECLARATION.exec(css.slice(start, i));
    if (decl && NEWER.test(decl[2]) && !(before && before[1] === decl[1] && !NEWER.test(before[2]))) {
      const line = css.slice(0, start).split("\n").length + (/^\s*/.exec(css.slice(start, i))?.[0].split("\n").length ?? 1) - 1;
      found.push(`${line}: ${decl[1]}: ${decl[2].replace(/\s+/g, " ")}`);
    }
    // Only a declaration ended by `;` stands before the next in its rule.
    before = c === ";" ? decl : null;
    start = i + 1;
  }
  return found;
}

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
    const missing = files.flatMap((file) => unguarded(fs.readFileSync(file, "utf8")).map((m) => `${path.relative(SRC, file)}:${m}`));
    assert.deepStrictEqual(missing, [], "no fallback just before");
  });

  test("the check reads every way a declaration is written", () => {
    const fallback = "width: clamp(1px, 2cqi, 3px);";
    const newer = "width: round(down, 10px, 1px)";
    // (what, CSS with no fallback, the same with one)
    const forms: Array<[string, string, string]> = [
      ["on a line of its own", `.x {\n  ${newer};\n}`, `.x {\n  ${fallback}\n  ${newer};\n}`],
      ["in a one-line rule", `.x1 { ${newer}; }`, `.x1 { ${fallback} ${newer}; }`],
      ["over two lines", `.x {\n  width: round(down,\n    10px, 1px);\n}`, `.x {\n  ${fallback}\n  width: round(down,\n    10px, 1px);\n}`],
      ["last with no ;", `.x { color: red; ${newer} }`, `.x { ${fallback} ${newer} }`],
    ];
    for (const [what, bare, guarded] of forms) {
      assert.strictEqual(unguarded(bare).length, 1, `${what}: found without a fallback`);
      assert.deepStrictEqual(unguarded(guarded), [], `${what}: passed with one`);
    }
    // Not a fallback: another property, one that itself needs one, one in the
    // rule before, or a declaration only a comment names.
    assert.strictEqual(unguarded(`.x { height: 1px; ${newer}; }`).length, 1);
    assert.strictEqual(unguarded(`.x { width: round(up, 1px, 1px); ${newer}; }`).length, 2);
    assert.strictEqual(unguarded(`.x { ${fallback} } .y { ${newer}; }`).length, 1);
    assert.strictEqual(unguarded(`.x { /* ${fallback} */ ${newer}; }`).length, 1);
    assert.deepStrictEqual(unguarded(`/* ${newer}; */ .x { color: red; }`), [], "a comment is not CSS");
    assert.deepStrictEqual(unguarded("const n = Math.round(2.5);"), [], "nor is a method call");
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
