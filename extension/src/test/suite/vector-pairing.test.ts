// The Vectors row says when the arrows' u and v are not a u/v pair (#1049),
// and when they are at different levels or times (#1140).
//
// From the 0.6.0 manual pass (§6): the V component picker takes any message in
// the file, so wind speed paired with itself draws arrows as confident as a
// real pair's. Drawing stays permitted; the row now says so. Whether two
// messages pair is Rust's answer, read from the parameter tables
// (`Session::vector_pairing`), and reaches the page as
// `ProjectedVectors.pairing`.
//
// Driven through the real panel on committed fixtures. No committed GRIB file
// holds a wind component, so the UGRD/VGRD pair is the GFS fixture with its §4
// parameter octets rewritten, as the release plan builds its samples, and the
// WIND + WIND pair is CMC's wind speed twice over, as `samples/0.6.0/cmc_pair.grib` is.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";

import { composeVectorMismatchNote, composeVectorPairingNote } from "../../render-panel";
import { extensionPath, isType, type Msg, openEditor, openReal, provider, type RealPanel } from "./real-panel";

function fixture(crate: string, name: string): Buffer {
  const p = path.join(extensionPath(), "..", "crates", crate, "tests", "fixtures", name);
  assert.ok(fs.existsSync(p), `fixture missing: ${p}`);
  return fs.readFileSync(p);
}

/** The offset of a GRIB2 message's section `number`. */
function section(msg: Buffer, number: number): number {
  let at = 16;
  while (msg.toString("ascii", at, at + 4) !== "7777") {
    if (msg[at + 4] === number) return at;
    at += msg.readUInt32BE(at);
  }
  throw new Error(`no section ${number}`);
}

/** The GFS message as discipline-0 parameter `category`-`number`. */
function gfsAs(category: number, number: number): Buffer {
  const msg = Buffer.from(fixture("fieldglass-grib2", "gfs_c255_latlon.grib2"));
  const s4 = section(msg, 4);
  msg[s4 + 9] = category;
  msg[s4 + 10] = number;
  return msg;
}

/** The GFS message as parameter `category`-`number` at `metres` above ground
 *  (first surface 103, octets 23-28 of §4) and `hours` ahead (octets 19-22),
 *  as `tools/build_conformance_uv_fixtures.py` builds `uv_mismatch.grib2`. With
 *  `pa`, the surface is isobaric at that many pascals instead. */
function gfsAt(category: number, number: number, at: { metres?: number; pa?: number; hours: number }): Buffer {
  const msg = gfsAs(category, number);
  const s4 = section(msg, 4);
  msg.writeUInt32BE(at.hours, s4 + 18);
  msg[s4 + 22] = at.pa !== undefined ? 100 : 103;
  msg[s4 + 23] = 0;
  msg.writeUInt32BE(at.pa ?? at.metres ?? 0, s4 + 24);
  return msg;
}

/** A GRIB1 message with its PDS parameter (octet 9) rewritten. */
function grib1As(msg: Buffer, parameter: number): Buffer {
  const out = Buffer.from(msg);
  out[8 + 8] = parameter;
  return out;
}

function file(name: string, ...messages: Buffer[]): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-vector-pairing-"));
  const out = path.join(dir, name);
  fs.writeFileSync(out, Buffer.concat(messages));
  return out;
}

const mark = (panel: RealPanel) => ({ sent: panel.sent.length, received: panel.received.length });

/** Open message `u` of `path`, pick message `v` as the V component, tick
 *  Arrows, and read the result and the page once it has landed. */
async function arrows(path: string, u: number, v: number) {
  const p = await provider();
  const editor = await openEditor(p, path);
  const panel = await openReal(p, () => editor.send({ type: "decodeGrid", messageIndex: u }));
  try {
    await panel.waitSent(isType("gridReady"), 0, "the first render");
    const from = mark(panel);
    // U as well: the row starts on the file's u/v pair (#1048), which on a
    // panel of the v is not the message drawn.
    await panel.drive([
      { id: "vector-field-u", value: u },
      { id: "vector-field-v", value: v },
      { id: "overlay-vectors", checked: true },
    ]);
    await panel.waitSent(isType("vectorResult"), from.sent, `the arrows for #${u} with #${v}`);
    let result: Msg;
    let state;
    for (;;) {
      state = await panel.drive([]);
      const request = panel.received.filter(isType("vectorRequest")).pop();
      result = panel.sent.find((m: Msg) => isType("vectorResult")(m) && m.seq === request.seq);
      if (result) break;
      await panel.waitSent((m: Msg) => isType("vectorResult")(m) && m.seq === request.seq, from.sent, "the latest arrows");
    }
    assert.ok(!result.error, `#${u} with #${v}: ${result.error}`);
    // Ticked off, the note goes with the arrows.
    const off = await panel.drive([{ id: "overlay-vectors", checked: false }]);
    return { result, state, off };
  } finally {
    panel.dispose();
    editor.close();
  }
}

suite("Vector pairing note (#1049)", () => {
  test("UGRD with VGRD: no note; VGRD as u: the swapped-order note", async function () {
    this.timeout(120_000);
    const pair = file("gfs_wind.grib2", gfsAs(2, 2), gfsAs(2, 3));
    try {
      const right = await arrows(pair, 0, 1);
      assert.strictEqual(right.result.pairing, "recognized");
      assert.deepStrictEqual(right.result.pairNames, ["UGRD", "VGRD"]);
      assert.strictEqual(right.state.vectorPairNote, "", "a u/v pair gets no note");
      assert.ok(right.result.segLengths.length > 0, "and its arrows draw");

      const swapped = await arrows(pair, 1, 0);
      assert.strictEqual(swapped.result.pairing, "swapped");
      const note = composeVectorPairingNote("swapped", "VGRD", "UGRD");
      assert.ok(note.includes("wrong way round"), note);
      assert.strictEqual(swapped.state.vectorPairNote, note, "the swapped pair says so");
      assert.ok(swapped.state.text.includes(note), "and the note is shown");
      assert.ok(swapped.result.segLengths.length > 0, "the arrows still draw");
      assert.ok(swapped.state.vectorKey, "with their key");
      assert.strictEqual(swapped.off.vectorPairNote, "", "unticking Arrows clears the note");
    } finally {
      fs.rmSync(path.dirname(pair), { recursive: true, force: true });
    }
  });

  test("WIND with WIND: the not-a-pair note, and the arrows still draw", async function () {
    this.timeout(120_000);
    const cmc = fixture("fieldglass-grib1", "cmc_wind_300_2010052400_p012.grib");
    const pair = file("cmc_pair.grib", cmc, cmc);
    try {
      const wind = await arrows(pair, 0, 1);
      assert.strictEqual(wind.result.pairing, "not_a_pair");
      const note = composeVectorPairingNote("not_a_pair", "WIND", "WIND");
      assert.strictEqual(note, "These messages aren't a u/v pair (WIND, WIND). The arrows treat them as the u and v components.");
      assert.strictEqual(wind.state.vectorPairNote, note);
      assert.ok(wind.state.text.includes(note), "the note is shown");
      assert.ok(wind.result.segLengths.length > 0, "the arrows still draw");
      assert.ok(wind.state.vectorKey, "with their key");
      // The grid-axes note of #241 is a separate line, and still there.
      assert.match(wind.state.vectorNote ?? "", /rotated to true north/);
      // And it goes with the arrows (#1945).
      assert.strictEqual(wind.state.vectorNoteShown, true, "ticked, the frame note is shown");
      assert.strictEqual(wind.off.vectorNoteShown, false, "unticking Arrows hides the frame note");
      assert.strictEqual(wind.off.vectorPairNote, "", "unticking Arrows clears the note");
    } finally {
      fs.rmSync(path.dirname(pair), { recursive: true, force: true });
    }
  });

  // From the 0.6.0 manual pass: a 10 m u with an 850 hPa v, or this run's
  // +204 h u with its +210 h v, drew arrows with nothing said (#1140). The
  // drawing stays; the row now says where each component is.
  test("u at 10 m with v at 850 hPa and six hours on: the level and time note, and the arrows still draw", async function () {
    this.timeout(120_000);
    const pair = file(
      "gfs_mismatch.grib2",
      gfsAt(2, 2, { metres: 10, hours: 204 }),
      gfsAt(2, 3, { metres: 10, hours: 204 }),
      gfsAt(2, 3, { pa: 85000, hours: 210 }),
    );
    try {
      const same = await arrows(pair, 0, 1);
      assert.strictEqual(same.result.pairing, "recognized");
      assert.deepStrictEqual(same.result.mismatch, { level: null, time: null, run: null, ensemble: null, derivedForecast: null });
      assert.strictEqual(same.state.vectorPairNote, "", "one level and one time get no note");

      const apart = await arrows(pair, 0, 2);
      // The pairing answer is unchanged: still a u/v pair.
      assert.strictEqual(apart.result.pairing, "recognized");
      assert.deepStrictEqual(apart.result.mismatch, {
        level: ["10 m above ground", "850 hPa"],
        time: ["+204h", "+210h"],
        run: null,
        ensemble: null,
        derivedForecast: null,
      });
      const note = composeVectorMismatchNote(apart.result.mismatch);
      assert.strictEqual(note, "U is at 10 m above ground and V at 850 hPa. U is for +204h and V for +210h.");
      assert.strictEqual(apart.state.vectorPairNote, note);
      assert.ok(apart.state.text.includes(note), "the note is shown");
      assert.ok(apart.result.segLengths.length > 0, "the arrows still draw");
      assert.ok(apart.state.vectorKey, "with their key");
      assert.strictEqual(apart.off.vectorPairNote, "", "unticking Arrows clears the note");

      // Two runs say so, and two members are named.
      assert.strictEqual(
        composeVectorMismatchNote({
          time: ["2012-03-02T06:00:00Z +204h", "2012-03-02T12:00:00Z +198h"],
          run: ["2012-03-02T06:00:00Z", "2012-03-02T12:00:00Z"],
          ensemble: ["1", "7"],
        }),
        "U and V are from two runs: U is for 2012-03-02T06:00:00Z +204h and V for 2012-03-02T12:00:00Z +198h." +
          " U is member 1 and V member 7.",
      );

      // A swapped pair at two levels says both.
      const both = await arrows(pair, 2, 0);
      assert.strictEqual(both.result.pairing, "swapped");
      assert.strictEqual(
        both.state.vectorPairNote,
        composeVectorPairingNote("swapped", "VGRD", "UGRD") + " " + composeVectorMismatchNote(both.result.mismatch),
      );
    } finally {
      fs.rmSync(path.dirname(pair), { recursive: true, force: true });
    }
  });

  // An ensemble mean's u with one member's v mixes two kinds of field (#1794).
  // `uv_derived.grib2` is built by `tools/build_conformance_uv_fixtures.py`:
  // 0 the mean's u, 1 the mean's v, 2 member 7's v, 3 the spread's v.
  test("the ensemble mean's u with a member's v: the derived-forecast note, and the arrows still draw", async function () {
    this.timeout(120_000);
    const derived = path.join(extensionPath(), "..", "crates", "fieldglass", "tests", "fixtures", "uv_derived.grib2");
    assert.ok(fs.existsSync(derived), `fixture missing: ${derived}`);

    const same = await arrows(derived, 0, 1);
    assert.strictEqual(same.result.mismatch.derivedForecast, null);
    assert.strictEqual(same.state.vectorPairNote, "", "the mean's u and v get no note");

    const member = await arrows(derived, 0, 2);
    assert.deepStrictEqual(member.result.mismatch, {
      level: null,
      time: null,
      run: null,
      ensemble: null,
      derivedForecast: ["the unweighted mean of all members", "member 7"],
    });
    const note = composeVectorMismatchNote(member.result.mismatch);
    assert.strictEqual(note, "U is the unweighted mean of all members and V member 7.");
    assert.strictEqual(member.state.vectorPairNote, note);
    assert.ok(member.state.text.includes(note), "the note is shown");
    assert.ok(member.result.segLengths.length > 0, "the arrows still draw");
    assert.strictEqual(member.off.vectorPairNote, "", "unticking Arrows clears the note");

    const spread = await arrows(derived, 0, 3);
    assert.strictEqual(
      spread.state.vectorPairNote,
      "U is the unweighted mean of all members and V the spread of all members.",
    );
  });

  // A parameter no table names is shown as `Parameter 0/2/250`, a placeholder
  // that says nothing about whether it is a component, so the row says
  // nothing either (#1142). A named pair that is not one still gets its note.
  test("two unnamed local parameters: no note; WIND with WDIR: the not-a-pair note", async function () {
    this.timeout(120_000);
    const unnamed = file("gfs_unnamed.grib2", gfsAs(2, 250), gfsAs(2, 251));
    const cmc = fixture("fieldglass-grib1", "cmc_wind_300_2010052400_p012.grib");
    const named = file("cmc_wind_wdir.grib", cmc, grib1As(cmc, 31));
    try {
      assert.strictEqual(composeVectorPairingNote("unknown", "a", "b"), "");
      const unknown = await arrows(unnamed, 0, 1);
      assert.strictEqual(unknown.result.pairing, "unknown");
      assert.deepStrictEqual(unknown.result.pairNames, ["Parameter 0/2/250", "Parameter 0/2/251"]);
      assert.strictEqual(unknown.state.vectorPairNote, "", "an unnamed pair gets no note");
      assert.ok(!unknown.state.text.includes("u/v pair"), "and no pair text is shown");
      assert.ok(unknown.result.segLengths.length > 0, "its arrows draw");

      const wind = await arrows(named, 0, 1);
      assert.strictEqual(wind.result.pairing, "not_a_pair");
      const note = composeVectorPairingNote("not_a_pair", "WIND", "WDIR");
      assert.strictEqual(note, "These messages aren't a u/v pair (WIND, WDIR). The arrows treat them as the u and v components.");
      assert.strictEqual(wind.state.vectorPairNote, note);
      assert.ok(wind.state.text.includes(note), "the note is shown");
    } finally {
      fs.rmSync(path.dirname(unnamed), { recursive: true, force: true });
      fs.rmSync(path.dirname(named), { recursive: true, force: true });
    }
  });
});
