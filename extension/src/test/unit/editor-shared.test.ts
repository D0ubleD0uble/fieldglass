// The file page's logic that touches neither the page nor VS Code (#1809),
// tested in plain mocha: `npm run test:unit` runs it without Electron. The
// Electron suite runs this file too.

import * as assert from "assert";

import { refreshedP1Value } from "../../webview/editor/shared";

suite("File page logic, without Electron (#1809)", () => {
  test("a refreshed P1 box carries the octet, never the normalized hours", () => {
    assert.strictEqual(refreshedP1Value({ identification: { edition: "grib1", p1Octet: 4 } }), "4");
    assert.strictEqual(refreshedP1Value({ identification: { edition: "grib1", p1Octet: 0 } }), "0");
  });

  test("a two-octet P1, and GRIB2, leave the box alone (#773)", () => {
    assert.strictEqual(refreshedP1Value({ identification: { edition: "grib1", p1Octet: null } }), null);
    assert.strictEqual(
      refreshedP1Value({
        identification: { edition: "grib2", discipline: "", productionStatus: "", dataType: "" },
      }),
      null,
    );
  });
});
