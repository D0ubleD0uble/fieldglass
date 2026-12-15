// Every grid family token the Rust readers can report has a display name
// (#1057). The panel's caption, its "Not available" line and the CSV layout
// prompt name a grid by `GRID_FAMILY_NAMES`, and a token missing from it would
// reach the copy raw (`space_view`, `lambert`). The tokens are read out of the
// Rust sources that produce them, so a family added there fails here until it
// is named.

import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";

import {
  displayProjectionSummary,
  GRID_FAMILY_NAMES,
  gridFamilyName,
  gridsOfFamily,
  notYetReason,
} from "../../grid-names";

/** The repository root, from `extension/out/test/unit`. */
const ROOT = path.join(__dirname, "..", "..", "..", "..");

function source(rel: string): string {
  const p = path.join(ROOT, rel);
  assert.ok(fs.existsSync(p), `Rust source missing: ${rel}`);
  return fs.readFileSync(p, "utf8");
}

/** The body of the first item after `signature`, from its opening brace (or
 *  bracket, for a const list) to the one that closes it. */
function bodyOf(src: string, signature: string): string {
  const at = src.indexOf(signature);
  assert.ok(at >= 0, `not found: ${signature}`);
  const from = at + signature.length;
  const open = src.slice(from).search(/[{[]/) + from;
  const [o, c] = src[open] === "{" ? ["{", "}"] : ["[", "]"];
  let depth = 0;
  for (let i = open; i < src.length; i++) {
    if (src[i] === o) depth++;
    else if (src[i] === c && --depth === 0) return src.slice(open, i + 1);
  }
  assert.fail(`unclosed: ${signature}`);
}

/** The lowercase string literals in `body` that look like family tokens, with
 *  comments stripped so a quoted name in prose is not taken for one. */
function tokens(body: string): string[] {
  const code = body.replace(/\/\/[^\n]*/g, "");
  return Array.from(code.matchAll(/"([a-z][a-z0-9_]*)"/g), (m) => m[1]);
}

/** Every family token the readers produce, with where each was found. */
function producedTokens(): Map<string, string> {
  const found = new Map<string, string>();
  const add = (where: string, list: string[]) => {
    assert.ok(list.length > 0, `no tokens read from ${where}: the scrape no longer matches the source`);
    for (const t of list) if (!found.has(t)) found.set(t, where);
  };
  const projection = source("crates/fieldglass-core/src/projection.rs");
  add("GridGeometry::kind", tokens(bodyOf(projection, "pub fn kind(&self) -> &str")));
  add("GridGeometry::label", tokens(bodyOf(projection, "pub fn label(&self) -> &str")));
  add("MODELED_FAMILIES", tokens(bodyOf(projection, "const MODELED_FAMILIES: &[&str] =")));
  add(
    "GRIB2 GridDefinitionSection::template_name",
    tokens(bodyOf(source("crates/fieldglass-grib2/src/gds.rs"), "pub fn template_name(&self) -> String")),
  );
  add(
    "GRIB1 GridDescription::grid_type_name",
    tokens(bodyOf(source("crates/fieldglass-grib1/src/gds.rs"), "pub fn grid_type_name(&self)")),
  );
  const sourceOnly = /pub const SOURCE_ONLY: &str = "([^"]+)";/.exec(source("crates/fieldglass-core/src/cf/placement.rs"));
  assert.ok(sourceOnly, "SOURCE_ONLY not found");
  add("cf::SOURCE_ONLY", [sourceOnly[1]]);
  // A label written into a decline or a georef by hand.
  for (const rel of ["crates/fieldglass-core/src/cf/placement.rs", "crates/fieldglass/src/combine.rs"]) {
    const src = source(rel).split("#[cfg(test)]")[0];
    const hand = [
      ...Array.from(src.matchAll(/label: "([a-z_]+)"\.to_(?:string|owned)\(\)/g), (m) => m[1]),
      ...Array.from(src.matchAll(/Georef::from_declared\([^)]*?"([a-z_]+)"\)/g), (m) => m[1]),
    ];
    for (const t of hand) if (!found.has(t)) found.set(t, rel);
  }
  return found;
}

suite("Grid family display names (#1057)", () => {
  test("every family token the Rust readers produce has a display name", () => {
    const produced = producedTokens();
    // The scrape reaches the families it should: a guard against a source
    // move that leaves it reading nothing useful.
    for (const t of ["latlon", "lambert", "space_view", "curvilinear", "source", "healpix", "spherical_harmonic"]) {
      assert.ok(produced.has(t), `the scrape did not find ${t}: ${[...produced.keys()].join(", ")}`);
    }
    const missing = [...produced].filter(([t]) => !Object.prototype.hasOwnProperty.call(GRID_FAMILY_NAMES, t));
    assert.deepStrictEqual(missing, [], "tokens with no display name, and where they come from");
  });

  test("the table names only families the readers produce", () => {
    const produced = producedTokens();
    const stale = Object.keys(GRID_FAMILY_NAMES).filter((t) => !produced.has(t));
    assert.deepStrictEqual(stale, [], "display names for tokens nothing produces");
  });

  test("no display name is a raw token", () => {
    for (const [token, name] of Object.entries(GRID_FAMILY_NAMES)) {
      assert.doesNotMatch(name, /_/, `${token} reads "${name}"`);
    }
    assert.strictEqual(gridFamilyName("space_view"), "satellite view");
    assert.strictEqual(gridFamilyName("latlon"), "lat/lon");
    assert.strictEqual(gridFamilyName("lambert"), "Lambert conformal");
    assert.strictEqual(gridFamilyName("curvilinear"), "2-D coordinate");
    assert.strictEqual(gridFamilyName("source"), "unplaced");
  });

  test("a template the readers do not model is named by its number", () => {
    assert.strictEqual(gridFamilyName("unsupported(3.4)"), "grid template 3.4");
    assert.strictEqual(gridFamilyName("unsupported(90)"), "grid type 90");
    assert.strictEqual(gridsOfFamily("unsupported(3.4)"), "grid template 3.4");
    assert.strictEqual(notYetReason("unsupported(90)"), "not yet supported for grid type 90.");
    // The format strings that make them, so a change of shape fails here.
    assert.match(source("crates/fieldglass-grib2/src/gds.rs"), /format!\("unsupported\(3\.\{n\}\)"\)/);
    assert.match(source("crates/fieldglass-grib1/src/gds.rs"), /format!\("unsupported\(\{grid_type\}\)"\)/);
  });

  test("a token the table does not know is shown as it is, never dropped", () => {
    assert.strictEqual(gridFamilyName("some_new_family"), "some_new_family");
    assert.strictEqual(gridFamilyName("toString"), "toString", "an Object.prototype key is no family");
    assert.strictEqual(gridsOfFamily(null), "this grid");
    assert.strictEqual(gridsOfFamily(""), "this grid");
  });

  test("the reasons read in display words", () => {
    assert.strictEqual(notYetReason("space_view"), "not yet supported for satellite view grids.");
    assert.strictEqual(notYetReason("lambert"), "not yet supported for Lambert conformal grids.");
    assert.strictEqual(notYetReason(null), "not yet supported for this grid.");
  });

  test("Rust's projection caption names the family in display words", () => {
    assert.strictEqual(
      displayProjectionSummary("source: space_view 3712×3712 → web mercator (nearest)"),
      "satellite view 3712×3712 → web mercator (nearest)",
    );
    assert.strictEqual(
      displayProjectionSummary("source: lambert 1799×1059 → lambert (no reprojection)"),
      "Lambert conformal 1799×1059 → Lambert conformal (no reprojection)",
    );
    assert.strictEqual(
      displayProjectionSummary("source: curvilinear 10×4 → equirectangular (nearest)"),
      "2-D coordinate 10×4 → equirectangular (nearest)",
    );
    // A target that merely starts with the family's token is not the family.
    assert.strictEqual(
      displayProjectionSummary("source: latlon 2×2 → latlonx (nearest)"),
      "lat/lon 2×2 → latlonx (nearest)",
    );
    // Any other shape is Rust's own wording.
    assert.strictEqual(displayProjectionSummary("nothing to say"), "nothing to say");
    assert.strictEqual(displayProjectionSummary(""), "");
    // The caption's shape is Rust's: the test fails if it changes.
    const render = source("crates/fieldglass/src/render.rs");
    assert.match(render, /format!\("source: \{\} \{\}×\{\}", source\.family, source\.ni, source\.nj\)/);
  });
});
