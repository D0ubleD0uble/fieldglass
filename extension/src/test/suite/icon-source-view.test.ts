// The projection the user chose comes back once a field that can't use it is
// gone (#2134).
//
// An ICON field placed by its CLAT and CLON is a list of cells, with no source
// view (#2083), so picking it moves the picker onto a map. The choice that was
// moved off is held and put back by the next field that takes it, through the
// real panel and the real addon.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";

import * as vscode from "vscode";

import type { GridSupport, RenderOptions } from "../../native";
import { onAMapWhereNeeded } from "../../provider";
import { extensionPath, isType, openReal, provider, type Msg } from "./real-panel";

const FIXTURES = path.join(extensionPath(), "..", "crates", "fieldglass-grib2", "tests", "fixtures");

const drawnOrRefused = (m: Msg) => m && (m.type === "gridReady" || m.type === "gridError");

function fixture(name: string): Buffer {
  return Buffer.from(fs.readFileSync(path.join(FIXTURES, name)));
}

suite("A projection chosen is restored after an ICON field (#2134)", () => {
  // Messages: 0 and 1 are CLAT and CLON, 2 the ICON field, 3 an ordinary
  // lat/lon field.
  const ICON = 2;
  const ORDINARY = 3;

  async function walk(choice: string, reload = false): Promise<{ onIcon: Msg; backOnOrdinary: Msg; picked: string; offers: string[] }> {
    const p = await provider();
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-2134-"));
    const file = path.join(dir, "icon_then_ordinary.grib2");
    fs.writeFileSync(
      file,
      Buffer.concat([
        fixture("icon_d2_clat.grib2"),
        fixture("icon_d2_clon.grib2"),
        fixture("icon_d2_t_2m.grib2"),
        fixture("regular_latlon_surface.grib2"),
      ]),
    );
    const panel = await openReal(
      p,
      () => vscode.commands.executeCommand("vscode.openWith", vscode.Uri.file(file), "fieldglass.viewer"),
      "editor",
    );
    const pick = async (index: number): Promise<Msg> => {
      const from = panel.sent.length;
      await panel.drive([{ selector: `#inventory button.inv-draw[data-message-index="${index}"]`, click: true }]);
      return panel.waitSent(drawnOrRefused, from, `message ${index} drawn`);
    };
    try {
      // The editor of a file of many fields draws nothing until one is picked.
      await panel.waitSent(drawnOrRefused, 0, "the page asks for a pick");
      const first = await pick(ORDINARY);
      assert.strictEqual(first.type, "gridReady", `${first.error ?? ""}`);
      // The editor opens on a map; the choice is the user's.
      const from = panel.sent.length;
      await panel.drive([{ id: "picker-projection", value: choice }]);
      await panel.waitSent(isType("gridReady"), from, `the ordinary field on ${choice}`);
      assert.strictEqual((await panel.drive([])).projection, choice, "the choice is on the picker");
      const onIcon = await pick(ICON);
      assert.strictEqual(onIcon.type, "gridReady", `${onIcon.error ?? ""}`);
      assert.strictEqual(onIcon.options.projection, choice === "source" ? "equirectangular" : choice);
      // The map it is drawn on takes the wheel as a zoom, though the choice
      // held for it is the source view.
      const wheeled = await panel.wheel([0.5, 0.5], -100);
      assert.strictEqual(wheeled.prevented, choice === "source" || choice === "equirectangular", "the wheel zooms a lat/lon map");
      // A page loaded again on the ICON field, as a tab switch does, is on
      // the map it is drawn in, not on a source view it has no entry for.
      if (reload) {
        await panel.hideShow();
        const shown = await panel.drive([]);
        assert.ok(shown.projectionOffers.includes(shown.projection), `the picker shows ${shown.projection}`);
        return { onIcon, backOnOrdinary: onIcon, picked: shown.projection, offers: shown.projectionOffers };
      }
      const backOnOrdinary = await pick(ORDINARY);
      assert.strictEqual(backOnOrdinary.type, "gridReady", `${backOnOrdinary.error ?? ""}`);
      const page = await panel.drive([]);
      return { onIcon, backOnOrdinary, picked: page.projection, offers: page.projectionOffers };
    } finally {
      panel.dispose();
      await vscode.commands.executeCommand("workbench.action.closeAllEditors");
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }

  test("the source view, then an ICON field, then an ordinary message: drawn in the source view", async () => {
    const r = await walk("source");
    assert.strictEqual(r.backOnOrdinary.options.projection, "source", "drawn in the source view");
    assert.strictEqual(r.picked, "source", "and the picker shows it");
    assert.ok(r.offers.includes("source"));
  });

  test("a map, then an ICON field, then an ordinary message: drawn on that map", async () => {
    const r = await walk("mollweide");
    assert.strictEqual(r.backOnOrdinary.options.projection, "mollweide");
    assert.strictEqual(r.picked, "mollweide");
  });

  test("a page loaded again on the ICON field, with the source view held, shows the map it is drawn in", async () => {
    const r = await walk("source", true);
    assert.strictEqual(r.picked, "equirectangular");
    assert.ok(!r.offers.includes("source"));
  });

  test("a request for the source view is moved to a map only where the field has none and reprojects", () => {
    const source = { projection: "source" } as RenderOptions;
    const list = { sourceView: false } as GridSupport;
    const picture = { sourceView: true } as GridSupport;
    assert.strictEqual(onAMapWhereNeeded(source, list, true).projection, "equirectangular");
    // A field that can't reproject has only the source view, whatever it says.
    assert.strictEqual(onAMapWhereNeeded(source, list, false).projection, "source");
    assert.strictEqual(onAMapWhereNeeded(source, picture, true).projection, "source");
    assert.strictEqual(onAMapWhereNeeded(source, null, true).projection, "source");
    // Not a request for the source view.
    const map = { projection: "mollweide" } as RenderOptions;
    assert.strictEqual(onAMapWhereNeeded(map, list, true).projection, "mollweide");
  });
});
