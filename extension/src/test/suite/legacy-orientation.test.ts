// A picture a page kept from before #1075 reopens the way it was drawn.
//
// The page's saved state keeps the options of the picture on screen, and a
// state saved before the `orientation` option replaced the `flipY` boolean
// still says `flipY`. The addon now refuses that key, so the provider reads it
// into the orientation it meant instead of passing it on.

import * as assert from "assert";

import { resolveRerenderOptions } from "../../provider";

suite("Saved options from before the orientation option (#1075)", () => {
  test("a kept flipY: true reopens flipped, and is not sent on", () => {
    const options = resolveRerenderOptions({ flipY: true });
    assert.strictEqual(options.orientation, "flipped");
    assert.ok(!("flipY" in options), "the key the addon refuses is not passed on");
  });

  test("a kept flipY: false, or none, reopens north up", () => {
    assert.strictEqual(resolveRerenderOptions({ flipY: false }).orientation, "north_up");
    assert.strictEqual(resolveRerenderOptions({}).orientation, "north_up");
  });

  test("an orientation the page sends wins over a flipY beside it", () => {
    const both = { orientation: "north_up", flipY: true } as const;
    assert.strictEqual(resolveRerenderOptions(both).orientation, "north_up");
    assert.strictEqual(resolveRerenderOptions({ orientation: "flipped" }).orientation, "flipped");
  });
});
