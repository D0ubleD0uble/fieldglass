// The editor opens a Zarr store zipped into one file (#2066).
//
// A `.zarr.zip` is one file, so unlike a store directory it reaches the editor
// the way a NetCDF file does: VS Code opens it with Fieldglass by its
// `*.zarr.zip` pattern, `detectBytes` says `zarr`, and the addon's `open`
// reads the store out of the archive. It is then drawn by variables, its list
// beside the map.
//
// There are two oracles. The archive is `crates/fieldglass-zarr/tests/fixtures/
// zips/v3_nested.zarr.zip`, the committed `stores/v3_nested` store copied into
// zarr-python 3.3.0's `ZipStore`, so the editor must show what "Open Zarr
// Store" shows for that directory: the same list, and the same value at every
// cell. And `zips_oracle.json` holds the values zarr-python itself reads from
// the archive, which every probed value must be one of. Both are read from the
// crate's fixtures, not copied in, so there is one copy.
//
// Before this, a `.zarr.zip` was not offered to Fieldglass at all, and opened
// with Open With it showed a page with nothing on it.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import * as vscode from "vscode";

import {
  extensionPath,
  inventoryOf,
  isType,
  type Msg,
  openEditor,
  openReal,
  openStore,
  provider,
  type RealPanel,
} from "./real-panel";

const FIXTURES = () => path.join(extensionPath(), "..", "crates", "fieldglass-zarr", "tests", "fixtures");

/** `temp` in `v3_nested`: 5 rows of 7, as the oracle's shape says. */
const TEMP = { ni: 7, nj: 5 };

/** Copy `zips/<name>.zarr.zip` into a fresh folder and open it as VS Code
 *  opens a file a user double-clicks: with the editor its pattern names. */
async function openZip(name: string): Promise<{ panel: RealPanel; close: () => Promise<void> }> {
  const source = path.join(FIXTURES(), "zips", `${name}.zarr.zip`);
  assert.ok(fs.existsSync(source), `fixture missing: ${source}`);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-2066-"));
  const file = path.join(dir, `${name}.zarr.zip`);
  fs.copyFileSync(source, file);
  const panel = await openReal(
    await provider(),
    () => vscode.commands.executeCommand("vscode.open", vscode.Uri.file(file)),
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

/** Draw `name` from the list beside the map, and wait for it. */
async function draw(panel: RealPanel, name: string): Promise<void> {
  const row = (inventoryOf(panel.html())?.rows ?? []).find((r) => r.name === name);
  assert.ok(row && row.draws !== null, `the list offers ${name} to draw`);
  const from = panel.sent.length;
  await panel.drive([{ selector: `#inventory button.inv-draw[data-variable-index="${row.draws}"]`, click: true }]);
  const answer = await panel.waitSent((m) => m && (m.type === "gridReady" || m.type === "gridError"), from, `${name} drawn`);
  assert.strictEqual(answer.type, "gridReady", `${name} draws: ${answer.error ?? ""}`);
}

/** The probe's value at the middle of cell `i`, row `j` of `temp`. */
async function valueAt(panel: RealPanel, i: number, j: number): Promise<number | null> {
  const from = panel.sent.length;
  await panel.probe((j + 0.5) / TEMP.nj, (i + 0.5) / TEMP.ni);
  const reply: Msg = await panel.waitSent(isType("probeResult"), from, `the probe at (${i}, ${j})`);
  assert.ok(reply.result, `the click at (${i}, ${j}) lands on the map`);
  return reply.result.value ?? null;
}

/** CRC-32 (IEEE), for the one entry of {@link zipOf}. */
function crc32(bytes: Buffer): number {
  let crc = ~0;
  for (const b of bytes) {
    crc ^= b;
    for (let k = 0; k < 8; k++) crc = (crc >>> 1) ^ (0xedb88320 & -(crc & 1));
  }
  return ~crc >>> 0;
}

/** A ZIP archive holding one stored file, as any ZIP writer makes it: here a
 *  word processor's document, which holds no Zarr store. */
function zipOf(name: string, data: Buffer): Buffer {
  const n = Buffer.from(name, "utf8");
  const crc = crc32(data);
  const local = Buffer.alloc(30);
  local.writeUInt32LE(0x04034b50, 0);
  local.writeUInt16LE(20, 4);
  local.writeUInt32LE(crc, 14);
  local.writeUInt32LE(data.length, 18);
  local.writeUInt32LE(data.length, 22);
  local.writeUInt16LE(n.length, 26);
  const central = Buffer.alloc(46);
  central.writeUInt32LE(0x02014b50, 0);
  central.writeUInt16LE(20, 4);
  central.writeUInt16LE(20, 6);
  central.writeUInt32LE(crc, 16);
  central.writeUInt32LE(data.length, 20);
  central.writeUInt32LE(data.length, 24);
  central.writeUInt16LE(n.length, 28);
  const cdOffset = local.length + n.length + data.length;
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(1, 8);
  end.writeUInt16LE(1, 10);
  end.writeUInt32LE(central.length + n.length, 12);
  end.writeUInt32LE(cdOffset, 16);
  return Buffer.concat([local, n, data, central, n, end]);
}

suite("A zipped Zarr store in the editor (#2066)", function () {
  this.timeout(120_000);

  teardown(async () => {
    await vscode.commands.executeCommand("workbench.action.closeAllEditors");
  });

  test("a .zarr.zip opens in the editor and reads as its unzipped store does", async () => {
    // Each page is read while it is the one in front: a page behind another
    // tab does not answer the driver.
    const zipped = await openZip("v3_nested");
    let zipList: ReturnType<typeof inventoryOf>;
    const fromZip: Array<number | null> = [];
    try {
      // Two variables, so the editor opens on its list with nothing drawn.
      const opened = await zipped.panel.drive([]);
      assert.ok(opened.inventory?.shown, "the list is on screen");
      assert.strictEqual(opened.inventory.label, "Zarr");
      assert.ok(!zipped.panel.sent.some(isType("gridReady")), "nothing is drawn until a pick");
      zipList = inventoryOf(zipped.panel.html());

      await draw(zipped.panel, "temp");
      const state = await zipped.panel.drive([]);
      assert.ok(zipped.panel.html().includes("Zarr slice"), "the map is captioned as a Zarr store's");
      assert.deepStrictEqual(state.pageErrors, []);
      for (let j = 0; j < TEMP.nj; j++) {
        for (let i = 0; i < TEMP.ni; i++) fromZip.push(await valueAt(zipped.panel, i, j));
      }
    } finally {
      await zipped.close();
    }

    const store = await openStore(
      await provider(),
      vscode.Uri.file(path.join(FIXTURES(), "stores", "v3_nested")),
      "temp",
    );
    const storeList = inventoryOf(store.html());
    assert.ok(zipList && storeList, "both list their contents");
    assert.deepStrictEqual(
      zipList.rows.map((r) => [r.name, r.meta, r.draws]),
      storeList.rows.map((r) => [r.name, r.meta, r.draws]),
      "the archive lists what the directory lists",
    );
    assert.deepStrictEqual(
      zipList.sections.find((s) => s.id === "dimensions")?.chips,
      storeList.sections.find((s) => s.id === "dimensions")?.chips,
    );

    const oracle = JSON.parse(fs.readFileSync(path.join(FIXTURES(), "zips_oracle.json"), "utf8"));
    const read = new Set<number>(oracle.v3_nested.arrays.temp.values);
    let drawn = 0;
    for (let j = 0; j < TEMP.nj; j++) {
      for (let i = 0; i < TEMP.ni; i++) {
        const zipped = fromZip[j * TEMP.ni + i];
        const unzipped = await valueAt(store, i, j);
        assert.strictEqual(zipped, unzipped, `(${i}, ${j}) reads ${zipped} zipped and ${unzipped} unzipped`);
        if (zipped !== null) {
          drawn++;
          assert.ok(read.has(zipped), `(${i}, ${j}) reads ${zipped}, which zarr-python never read`);
        }
      }
    }
    assert.ok(drawn > TEMP.ni, `most cells hold a value (${drawn})`);
  });

  test("a ZIP archive that holds no Zarr store is refused on the page, with its first bytes", async () => {
    // Every ZIP archive starts like a zipped store, so a .docx opened with
    // Open With, Fieldglass reaches the store reader. It says why on the page,
    // as an unreadable file does, rather than in a notification.
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-2066-"));
    const file = path.join(dir, "report.docx");
    fs.writeFileSync(file, zipOf("word/document.xml", Buffer.from("<w:document/>")));
    const editor = await openEditor(await provider(), file);
    try {
      const html = editor.html();
      assert.match(html, /<div class="badge">ZIP<\/div>/, "badged as a ZIP archive");
      assert.match(html, /inputValidation-warningBackground/, "with the badge of a file Fieldglass can't read");
      assert.ok(html.includes("Fieldglass can't read a Zarr store from this ZIP archive."), "the reason is on the page");
      assert.ok(html.includes("First 32 bytes"), "its first bytes are shown");
      assert.match(html, /50 4b 03 04/, "which start with the ZIP signature");
    } finally {
      editor.close();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});
