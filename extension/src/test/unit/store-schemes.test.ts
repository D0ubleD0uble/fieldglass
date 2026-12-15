// The Explorer entry for a Zarr store folder and the handler behind it agree
// on which folders count (#2133). VS Code evaluates the `when` clause, so the
// test reads it from package.json and holds it against the scheme lists the
// handler uses.

import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";

import { STORE_MENU_SCHEMES, STORE_SCHEMES } from "../../store-schemes";

const manifest = JSON.parse(fs.readFileSync(path.join(__dirname, "..", "..", "..", "package.json"), "utf8"));
const entry = manifest.contributes.menus["explorer/context"].find(
  (m: { command: string }) => m.command === "fieldglass.openZarrStore",
);

/** Whether the entry's `resourceScheme` test accepts `scheme`: an equality or
 *  a regex over alternatives, the two forms this manifest may use. */
function whenAccepts(when: string, scheme: string): boolean {
  const eq = /resourceScheme == (\S+)/.exec(when);
  if (eq) return eq[1] === scheme;
  const re = /resourceScheme =~ \/\^\(([^)]*)\)\$\//.exec(when);
  assert.ok(re, `no resourceScheme test in: ${when}`);
  return re[1].split("|").includes(scheme);
}

suite("Zarr store Explorer entry", () => {
  test("is contributed", () => {
    assert.ok(entry, "no explorer/context entry for fieldglass.openZarrStore");
  });

  test("is offered for exactly the schemes the menu list names", () => {
    for (const scheme of ["file", "vscode-remote", "vscode-vfs", "untitled", "http"]) {
      assert.strictEqual(whenAccepts(entry.when, scheme), STORE_MENU_SCHEMES.includes(scheme), scheme);
    }
  });

  test("is offered in a remote window, where the UI names a folder vscode-remote:", () => {
    assert.ok(whenAccepts(entry.when, "vscode-remote"));
  });

  test("only offers what the handler accepts once the host has made the URI a file: one", () => {
    // The extension host is given `file:` for a remote folder, so every menu
    // scheme is either a handler scheme or the UI's name for one.
    for (const s of STORE_SCHEMES) assert.ok(STORE_MENU_SCHEMES.includes(s), s);
    assert.deepStrictEqual(
      STORE_MENU_SCHEMES.filter((s) => !STORE_SCHEMES.includes(s)),
      ["vscode-remote"],
    );
  });
});
