// The codicons the pages draw from CSS are the ones their names say (#1056).
//
// A pseudo-element's content is a code point, not a class, so nothing but this
// ties it to the icon: a new `@vscode/codicons` that moved `chevron-right`
// would otherwise draw some other icon with every test green. Each code point
// in `CODICON_POINTS` is held to the stylesheet the package ships; the pages
// write their own rules from those code points (`codiconCss`), so the class
// names the pages' markup uses must be among them. Plain mocha, so `npm run
// test:unit` runs it without Electron.

import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";

import { CODICON_POINTS, codiconContent, codiconCss, type CodiconName } from "../../codicons";

/** The stylesheet as the package ships it (`extension/node_modules`). */
const STYLESHEET = path.resolve(__dirname, "..", "..", "..", "node_modules", "@vscode", "codicons", "dist", "codicon.css");

/** Every `.codicon-<name>:before { content: "\<hex>" }` in the stylesheet. */
function pointsByName(): Map<string, string> {
  const css = fs.readFileSync(STYLESHEET, "utf8");
  const out = new Map<string, string>();
  for (const m of css.matchAll(/\.codicon-([a-z0-9-]+):before\s*\{\s*content:\s*"\\([0-9a-f]+)"/g)) {
    out.set(m[1], m[2]);
  }
  return out;
}

/** The codicon classes the pages' markup names (`codicon-<name>`). */
function classesInMarkup(): string[] {
  const src = path.resolve(__dirname, "..", "..", "..", "src");
  const names = new Set<string>();
  for (const file of ["render-panel.ts", "provider.ts", "inventory.ts"]) {
    const text = fs.readFileSync(path.join(src, file), "utf8");
    for (const m of text.matchAll(/class="codicon codicon-([a-z0-9-]+)"/g)) names.add(m[1]);
  }
  return [...names].sort();
}

suite("Codicons drawn from CSS (#1056)", () => {
  test("each code point is the one the shipped stylesheet gives its name", () => {
    const shipped = pointsByName();
    assert.ok(shipped.size > 300, `the stylesheet lists the font's icons, found ${shipped.size}`);
    for (const [name, point] of Object.entries(CODICON_POINTS)) {
      assert.strictEqual(shipped.get(name), point, `codicon-${name}`);
    }
  });

  test("a rule's content is the escaped code point", () => {
    for (const name of Object.keys(CODICON_POINTS) as CodiconName[]) {
      assert.strictEqual(codiconContent(name), `"\\${CODICON_POINTS[name]}"`);
    }
  });

  test("every codicon class the pages write is one the pages' rules draw", () => {
    const used = classesInMarkup();
    assert.ok(used.includes("zoom-in") && used.includes("zoom-out"), `the zoom buttons are codicons, found ${used}`);
    const css = codiconCss("https://file+.vscode-resource.vscode-cdn.net/x/codicon.ttf");
    for (const name of used) {
      assert.ok(name in CODICON_POINTS, `codicon-${name} has a code point`);
      assert.ok(css.includes(`.codicon-${name}::before { content: ${codiconContent(name as CodiconName)}; }`), `codicon-${name} has a rule`);
    }
  });

  test("the font is loaded from the URL given, and a URL that would end its string is refused", () => {
    const css = codiconCss("https://file+.vscode-resource.vscode-cdn.net/a%20b/codicon.ttf");
    assert.ok(css.includes('src: url("https://file+.vscode-resource.vscode-cdn.net/a%20b/codicon.ttf") format("truetype");'));
    for (const bad of ['x") ; y', "x\\y", "x\ny", "</style>"]) {
      assert.throws(() => codiconCss(bad), /CSS can't hold/, JSON.stringify(bad));
    }
  });
});
