// A HEALPix grid whose `Lo` is not 45° is drawn turned, and the editor says so
// beside the map; one Fieldglass refuses to place says why in its row, where
// it said "the grid declares no points" (#2103).
//
// Every test opens the real editor through VS Code (`vscode.openWith`) and
// drives its real page through the driver in `real-panel.ts`, over the
// committed GRIB2 fixtures: `healpix_n4_ring_lo0.grib2` and
// `healpix_n2_nested_lo100p5.grib2` are the standard fixtures with `Lo`
// patched (`tools/build_grib2_healpix_rotated_fixtures.py`), and the refused
// grids are `healpix_n4_ring.grib2` patched here, as the Rust tests patch it.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import * as vscode from "vscode";

import { loadNative } from "../../native";
import type { FieldglassEditorProvider } from "../../provider";
import { renderImagePanelHtml } from "../../render-panel";
import { fakeWebview } from "./fake-webview";
import { extensionPath, isType, type Msg, openReal, provider, type RealPanel } from "./real-panel";

const FIXTURES = path.join(extensionPath(), "..", "crates", "fieldglass-grib2", "tests", "fixtures");
const drawnOrRefused = (m: Msg) => m && (m.type === "gridReady" || m.type === "gridError");

function fixture(name: string): Buffer {
  return fs.readFileSync(path.join(FIXTURES, name));
}

/** The standard Nside 4 ring fixture with `patch` written into its section 3
 *  at octet `at`, counted from one at the section's start. */
function edited(at: number, patch: number[]): Buffer {
  const bytes = fixture("healpix_n4_ring.grib2");
  const s3 = 16 + bytes.readUInt32BE(16);
  assert.strictEqual(bytes[s3 + 4], 3, "section 3 starts here");
  patch.forEach((b, i) => (bytes[s3 + at - 1 + i] = b));
  return bytes;
}

interface Opened {
  panel: RealPanel;
  close: () => Promise<void>;
}

async function openFile(p: FieldglassEditorProvider, name: string, bytes: Buffer): Promise<Opened> {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-2103-"));
  const file = path.join(dir, name);
  fs.writeFileSync(file, bytes);
  const panel = await openReal(
    p,
    () => vscode.commands.executeCommand("vscode.openWith", vscode.Uri.file(file), "fieldglass.viewer"),
    "editor",
  );
  return {
    panel,
    close: async () => {
      await vscode.commands.executeCommand("workbench.action.closeAllEditors");
      fs.rmSync(dir, { recursive: true, force: true });
    },
  };
}

async function pickMessage(panel: RealPanel, index: number): Promise<Msg> {
  const from = panel.sent.length;
  await panel.drive([{ selector: `#inventory button.inv-draw[data-message-index="${index}"]`, click: true }]);
  return panel.waitSent(drawnOrRefused, from, `message ${index} drawn`);
}

suite("A HEALPix grid drawn turned says so (#2103)", function () {
  this.timeout(120_000);

  teardown(async () => {
    await vscode.commands.executeCommand("workbench.action.closeAllEditors");
  });

  // A panel opened on its own ("Open in New Panel") is written once for its
  // message and never sent a pick, so the note must be in the page as written.
  test("a panel is written with the note for a turned grid, and without one otherwise", () => {
    const native = loadNative();
    assert.ok(native, "native binding required");
    const note = (name: string) => {
      const meta = native.open(fixture(name)).message(0);
      const html = renderImagePanelHtml(fakeWebview(), meta, "summary", [], []);
      const tag = /<div class="grid-note" id="grid-turned-note" role="note"( hidden)?>([^<]*)<\/div>/.exec(html);
      assert.ok(tag, `${name}: the page has the note's place`);
      return tag[1] ? null : tag[2];
    };
    assert.match(note("healpix_n4_ring_lo0.grib2") ?? "", /^This HEALPix grid states 0° .*eccodes GRIB2 sample/);
    assert.match(note("healpix_n2_nested_lo100p5.grib2") ?? "", /turned 55\.5° east\.$/);
    assert.strictEqual(note("healpix_n4_ring.grib2"), null);
  });

  test("a file of one turned grid opens drawn, with the note beside the map", async () => {
    const opened = await openFile(await provider(), "lo0.grib2", fixture("healpix_n4_ring_lo0.grib2"));
    try {
      const drawn = await opened.panel.waitSent(drawnOrRefused, 0, "the first answer");
      assert.ok(isType("gridReady")(drawn), `${drawn.error ?? ""}`);
      const state = await opened.panel.drive([]);
      assert.ok(state.turnedNote, "the note is shown");
      assert.match(state.turnedNote, /^This HEALPix grid states 0° /);
      assert.match(state.turnedNote, /drawn turned 45° west/);
      assert.match(state.turnedNote, /eccodes GRIB2 sample often state 0° by mistake/);
      const [row] = state.inventory?.rows ?? [];
      assert.match(row.meta, /grid turned/);
      assert.strictEqual(row.reason, null, "a turned grid is drawn");
    } finally {
      await opened.close();
    }
  });

  test("the note follows the message the editor moves to", async () => {
    const bytes = Buffer.concat([
      fixture("healpix_n4_ring.grib2"),
      fixture("healpix_n4_ring_lo0.grib2"),
      fixture("healpix_n2_nested_lo100p5.grib2"),
    ]);
    const opened = await openFile(await provider(), "three.grib2", bytes);
    const { panel } = opened;
    try {
      // A file of many fields opens on its list, with nothing drawn and no note.
      assert.strictEqual((await panel.drive([])).turnedNote, null);
      const notes: Array<string | null> = [];
      for (const index of [1, 2, 0, 1]) {
        const drawn = await pickMessage(panel, index);
        assert.ok(isType("gridReady")(drawn), `${drawn.error ?? ""}`);
        notes.push((await panel.drive([])).turnedNote);
      }
      assert.match(notes[0] ?? "", /turned 45° west\. Files written from the eccodes GRIB2 sample/);
      assert.match(notes[1] ?? "", /states 100\.5° .* turned 55\.5° east\.$/);
      assert.ok(!(notes[1] ?? "").includes("eccodes"), "only 0 can be the sample's");
      assert.strictEqual(notes[2], null, "the standard grid says nothing");
      assert.match(notes[3] ?? "", /turned 45° west/, "and the note comes back");
    } finally {
      await opened.close();
    }
  });

  test("a grid Fieldglass refuses to place says why in its row, not that it has no points", async () => {
    // (octet of §3, bytes, what the reason must name)
    const refused: Array<[number, number[], RegExp]> = [
      [36, [0xff, 0xff, 0xff, 0xff], /codes Lo, the longitude of the first rhomboid, as missing/],
      [40, [0], /grid point position 0 \(code table 3\.8\); only 4/],
      [40, [255], /grid point position 255, which code table 3\.8 reserves or codes missing/],
      [42, [0x80], /scanning mode 0b10000000 \(flag table 3\.13\)/],
      [42, [0x01], /scanning mode 0b00000001, which sets bits flag table 3\.13 reserves/],
    ];
    // The standard grid last, so the file opens drawn on the one it can draw.
    const bytes = Buffer.concat([...refused.map(([at, patch]) => edited(at, patch)), fixture("healpix_n4_ring.grib2")]);
    const opened = await openFile(await provider(), "refused.grib2", bytes);
    try {
      await opened.panel.waitSent(drawnOrRefused, 0, "the first answer");
      const rows = (await opened.panel.drive([])).inventory?.rows ?? [];
      assert.strictEqual(rows.length, 6);
      refused.forEach(([, , names], i) => {
        const row = rows[i];
        assert.strictEqual(row.button, null, `message ${i} offers no render`);
        assert.ok(row.reason, `message ${i} says why`);
        assert.match(row.reason, names, `message ${i}`);
        assert.ok(!row.reason.includes("declares no points"), row.reason);
      });
      assert.strictEqual(rows[5].reason, null, "the standard grid is drawn");
    } finally {
      await opened.close();
    }
  });
});
