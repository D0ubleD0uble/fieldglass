// The packaged smoke test's file list (#1809). The release copies only the
// files `SMOKE_FILES` names into the unzipped `.vsix`, and PR CI never runs
// that step, so a helper one of them starts to load would first fail at
// release time with "Cannot find module". This catches it in plain mocha.

import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";

import { SMOKE_FILES } from "../smoke-files";

/** `out/test/suite/`, where the listed files are compiled to. */
const SUITE = path.resolve(__dirname, "..", "suite");

/** The relative modules a compiled file loads, as file names (`./x` is `x.js`). */
function relativeRequires(file: string): string[] {
  const source = fs.readFileSync(path.join(SUITE, file), "utf8");
  const found: string[] = [];
  for (const m of source.matchAll(/\brequire\(\s*["'](\.\/[^"']+)["']\s*\)/g)) {
    const name = m[1].slice(2);
    found.push(name.endsWith(".js") ? name : name + ".js");
  }
  return found;
}

suite("Packaged smoke test files (#1809)", () => {
  test("every file the smoke test loads from beside it is copied with it", () => {
    for (const file of SMOKE_FILES) {
      assert.ok(fs.existsSync(path.join(SUITE, file)), `${file} is compiled`);
      for (const needed of relativeRequires(file)) {
        assert.ok(SMOKE_FILES.includes(needed), `${file} loads ./${needed}, which SMOKE_FILES does not copy`);
      }
    }
  });

  test("the check reads the requires the compiler writes", () => {
    // If tsc ever wrote requires another way, the test above would pass with
    // nothing to check. real-panel.js loads at least one helper.
    assert.ok(relativeRequires("real-panel.js").length > 0);
  });
});
