// Does the wasm build decode the same numbers the shipped Node addon does?
//
//   node crates/fieldglass-wasm/tests/node/parity.mjs \
//     [--addon <path>] [--pkg <dir>] [<grib file>...]
//
// Two independent builds of the same decoders, one native and one wasm32,
// asked for the same message. Any difference is a target-dependent bug (a
// `usize` that is 32 bits on wasm, a float path that reassociated), which is
// exactly the class the Rust suite cannot see because it only ever runs on the
// host.
//
// This is a CI check (the `range-hosts` job, #1193). By default it reads two
// committed fixtures, so it needs no sample corpus:
//   hrrr_complex_spd_lambert.grib2   5.3 complex packing with spatial
//                                    differencing, Lambert
//   rap_jpeg2000_lambert.grib2       5.40 JPEG 2000, Lambert
// They come from the same HRRR and RAP sources, with the same packings, as
// `samples/hrrr.grib2` and `samples/rap.grib2`. Name other files (for example
// fresh ones from `tools/fetch_samples.sh`) to compare those instead.
//
// It fails loudly when the addon, the wasm build or a file is missing rather
// than skipping: a parity check that quietly passes because it compared
// nothing is worse than no parity check.
//
// Prerequisites:
//   cd crates/fieldglass-napi && npx napi build --platform   # the addon
//   crates/fieldglass-wasm/build.sh nodejs                   # the wasm build

import { createRequire } from 'node:module';
import { readFileSync, existsSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join, resolve } from 'node:path';

const require = createRequire(import.meta.url);
const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = join(here, '..', '..', '..', '..');

const args = process.argv.slice(2);
const flag = (name, fallback) => {
  const i = args.indexOf(name);
  if (i === -1) return fallback;
  const [, value] = args.splice(i, 2);
  return value;
};
const ADDON = join(repoRoot, flag('--addon', 'crates/fieldglass-napi/fieldglass.linux-x64-gnu.node'));
const WASM = join(repoRoot, flag('--pkg', 'crates/fieldglass-wasm/pkg/nodejs'), 'fieldglass_wasm.js');
const FIXTURES = join(repoRoot, 'crates/fieldglass-grib2/tests/fixtures');
const SAMPLES = args.length
  ? args.map((a) => resolve(a))
  : ['hrrr_complex_spd_lambert.grib2', 'rap_jpeg2000_lambert.grib2'].map((f) => join(FIXTURES, f));

function require_file(path, how) {
  if (!existsSync(path)) {
    console.error(`missing: ${path}\n  build or fetch it first: ${how}`);
    process.exit(1);
  }
  return path;
}

require_file(ADDON, 'cd crates/fieldglass-napi && npx napi build --platform');
require_file(WASM, 'crates/fieldglass-wasm/build.sh nodejs');

const native = require(ADDON);
const wasm = require(WASM);

let failures = 0;
let comparedCells = 0;

for (const rel of SAMPLES) {
  const path = require_file(rel, 'check out the committed fixture or pass an existing file');
  const bytes = readFileSync(path);

  const nativeHandle = native.open(bytes);
  const nativeGrid = nativeHandle.decode(0, { dtype: 'f64' });

  const handle = wasm.open(new Uint8Array(bytes));
  const field = handle.decode(0, { dtype: 'f64' });

  const label = rel.startsWith(repoRoot) ? rel.slice(repoRoot.length + 1) : rel;
  const problems = [];

  if (field.ni() !== nativeGrid.ni || field.nj() !== nativeGrid.nj) {
    problems.push(
      `dimensions: wasm ${field.ni()}x${field.nj()}, native ${nativeGrid.ni}x${nativeGrid.nj}`,
    );
  }

  const values = field.values();
  const mask = field.mask();
  const n = Math.min(values.length, nativeGrid.values.length);
  if (values.length !== nativeGrid.values.length) {
    problems.push(`value count: wasm ${values.length}, native ${nativeGrid.values.length}`);
  }

  const before = comparedCells;
  let maskDiff = 0;
  let valueDiff = 0;
  let firstDiff = null;
  for (let k = 0; k < n; k++) {
    const nativePresent = nativeGrid.mask[k] === 1;
    const wasmPresent = mask[k] === 1;
    if (nativePresent !== wasmPresent) {
      // Both hosts pack through the API's rule since #1073, which masks a
      // non-finite value, so any disagreement here is a real one.
      maskDiff++;
      continue;
    }
    if (!wasmPresent) continue;
    comparedCells++;
    if (values[k] !== nativeGrid.values[k]) {
      valueDiff++;
      if (firstDiff === null) firstDiff = { k, wasm: values[k], native: nativeGrid.values[k] };
    }
  }
  if (comparedCells === before) problems.push('no present cells, so nothing was compared');
  if (maskDiff) problems.push(`${maskDiff} cells disagree about being present`);
  if (valueDiff) {
    problems.push(
      `${valueDiff} of ${n} values differ; first at ${firstDiff.k}: ` +
        `wasm ${firstDiff.wasm}, native ${firstDiff.native}`,
    );
  }

  if (problems.length) {
    failures++;
    console.error(`FAIL ${label}\n  ${problems.join('\n  ')}`);
  } else {
    const grid = field.georef();
    console.log(
      `ok   ${label}: ${field.ni()}x${field.nj()} ${grid.kind}, ` +
        `${n} values identical, dtype ${field.dtype()}`,
    );
  }

  field.free();
  handle.free();
}

if (comparedCells === 0) {
  console.error('FAIL: no cells were compared, so nothing was proved');
  process.exit(1);
}
console.log(`${comparedCells} present cells compared`);
process.exit(failures === 0 ? 0 : 1);
