// A spectral message whose counts disagree with its truncation is drawn by the
// truncation and says so in the editor's list (#2062).
//
// Over the committed fixtures, through the real addon: `spectral_complex_t63_values_100.grib2`
// is the T63 fixture with §5's value count edited to 100 (built by
// `tools/build_spectral_count_fixtures.py`).

import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";

import { loadNative, type MessageListing } from "../../native";
import { gribInventory } from "../../provider";
import { extensionPath } from "./real-panel";

const FIXTURES = path.join(extensionPath(), "..", "crates", "fieldglass-grib2", "tests", "fixtures");

function listing(name: string): MessageListing[] {
  const native = loadNative();
  assert.ok(native, "native binding required");
  const h = native.open(fs.readFileSync(path.join(FIXTURES, name)));
  return Array.from({ length: h.count() }, (_, i) => h.messageListing(i));
}

suite("A spectral message whose counts disagree (#2062)", () => {
  test("its row says so, its Details say what, and it can still be drawn", () => {
    const [row] = gribInventory(listing("spectral_complex_t63_values_100.grib2")).sections[0].rows;
    assert.match(row.meta, /counts disagree/);
    const counts = row.details.find(([k]) => k === "Counts");
    assert.ok(counts, JSON.stringify(row.details));
    assert.match(counts[1], /§5 declares 100 values where truncation T63 holds 4160/);
    assert.deepStrictEqual(row.target, { kind: "message", index: 0 });
  });

  test("a message whose counts agree says nothing of them", () => {
    const [row] = gribInventory(listing("spectral_complex_t63.grib2")).sections[0].rows;
    assert.ok(!row.meta.includes("counts disagree"), row.meta);
    assert.ok(!row.details.some(([k]) => k === "Counts"), JSON.stringify(row.details));
  });
});
