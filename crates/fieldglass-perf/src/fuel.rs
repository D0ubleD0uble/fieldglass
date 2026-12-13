//! The fuel tier: each decoding scenario's work in wasm, counted by Wasmtime's
//! fuel meter (#1922).
//!
//! The instruction tier counts what the native build executes. This counts
//! what the wasm build executes, in the same unit-for-unit way: with fuel
//! metering on, Wasmtime charges one unit for most wasm instructions and none
//! for a few that do no work of their own (`nop`, `drop`, `block`, `loop`). The
//! same module on the same input therefore always uses the same fuel, however
//! busy the machine is, which is what lets it gate a pull request.
//! [`measure`] runs every scenario twice, each in a fresh instance, and
//! refuses a run where the two disagree. That proves the count exact for the
//! module that ran, not across builds: a guest rebuilt in another environment
//! can differ by a few hundred bytes and move a row by a few tenths of a
//! percent, which [`TOLERANCE`] covers.
//!
//! The module is `src/bin/fuel_guest.rs`: this crate's own catalog and
//! [`Prepared`](crate::Prepared), built for `wasm32-unknown-unknown` under the
//! `fuel` profile, which copies the shipped module's `wasm-release` profile,
//! then put through `wasm-opt -Oz` as the shipped module is (`run.sh` does
//! both). The shipped module is not run as it is, because its exports take
//! wasm-bindgen's JavaScript values and it imports wasm-bindgen's glue.
//!
//! Only the operation is counted. The guest prepares the scenario, calls
//! [`mark`](#host-functions), runs the operation and calls it again; the fuel
//! between the two marks is the row. Instantiation, reading the corpus and
//! preparing are all outside it.
//!
//! # Host functions
//!
//! The guest imports four functions from the `fieldglass_perf` module, which
//! [`Meter`] defines:
//!
//! * `file_len(path, path_len) -> i64` and `file_read(path, path_len, dst,
//!   dst_len) -> i32` read a corpus file. The guest has no file system.
//!   `corpus.json` is served with only the scenario's own input in it
//!   ([`Corpus::index_for`]), so what the guest allocates and frees before the
//!   operation does not depend on the rest of the corpus (#1774).
//! * `mark()` notes the fuel left.
//! * `fail(message, message_len)` carries a panic's message out; the guest is
//!   built with `panic = "abort"` and would otherwise trap without one.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use wasmtime::{Caller, Config, Engine, Linker, Module, Store};

use crate::{Corpus, Op, catalog};

/// How far a recorded fuel count may move before the gate fails, as a
/// fraction of the recorded count. The reasoning is in `docs/performance.md`.
pub const TOLERANCE: f64 = 0.02;

/// The markers around the fuel table in `docs/performance.md`.
pub const TABLE_BEGIN: &str =
    "<!-- perf-fuel:table:begin — regenerate with crates/fieldglass-perf/run.sh --write -->";
/// See [`TABLE_BEGIN`].
pub const TABLE_END: &str = "<!-- perf-fuel:table:end -->";

/// The markers around the decode table in `crates/fieldglass-wasm/README.md`.
pub const README_BEGIN: &str = "<!-- perf-fuel:readme:begin — regenerate with FIELDGLASS_PERF_FUEL=readme (see docs/performance.md) -->";
/// See [`README_BEGIN`].
pub const README_END: &str = "<!-- perf-fuel:readme:end -->";

/// The instruction tier's table, which this one reads its native counts from.
const NATIVE_BEGIN: &str = "<!-- perf-gate:table:begin";
const NATIVE_END: &str = "<!-- perf-gate:table:end -->";

/// The rows the wasm README shows, and what each one decodes.
const README_ROWS: &[(&str, &str)] = &[
    (
        "grib2-5.42-L/decode",
        "GRIB2, [CCSDS](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-42.shtml)",
    ),
    (
        "grib2-5.3-L/decode",
        "GRIB2, [complex packing with spatial differencing](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-3.shtml)",
    ),
    (
        "grib2-5.40-L/decode",
        "GRIB2, [JPEG 2000](https://www.nco.ncep.noaa.gov/pmb/docs/grib2/grib2_doc/grib2_temp5-40.shtml)",
    ),
    (
        "netcdf4-zlib-L/slice",
        "NetCDF-4, zlib and shuffle, one time step",
    ),
];

/// Fuel the guest starts each scenario with: far more than any operation uses,
/// so the meter only counts and never stops it.
const START_FUEL: u64 = u64::MAX;

/// Whether the fuel tier measures `op`: the operations that decode values.
/// Opening, placing and listing are a few thousand instructions each and say
/// nothing about how wasm decodes; the render-side operations are gated by
/// the instruction tier and do not decode.
pub fn fueled(op: Op) -> bool {
    matches!(op, Op::Decode | Op::Slice | Op::Scrub | Op::Codec(_))
}

/// One fuel run over the corpus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measured {
    /// The corpus digest the run measured.
    pub digest: String,
    /// Fuel per scenario id, in catalog order.
    pub rows: Vec<(String, u64)>,
}

/// What the store carries for the host functions.
struct Host {
    dir: PathBuf,
    /// The `corpus.json` this instance is served.
    index: Vec<u8>,
    /// The last file `file_len` read, so `file_read` does not read it again.
    last: Option<(String, Vec<u8>)>,
    marks: Vec<u64>,
    panic: Option<String>,
}

impl Host {
    /// The bytes of corpus file `path`, which must name a file inside the
    /// corpus directory.
    fn file(&mut self, path: &str) -> Option<&[u8]> {
        if self.last.as_ref().is_none_or(|(last, _)| last != path) {
            let bytes = if path == "corpus.json" {
                self.index.clone()
            } else {
                let relative = Path::new(path);
                let inside = !path.is_empty()
                    && relative
                        .components()
                        .all(|part| matches!(part, Component::Normal(_)));
                if !inside {
                    return None;
                }
                std::fs::read(self.dir.join(relative)).ok()?
            };
            self.last = Some((path.to_string(), bytes));
        }
        self.last.as_ref().map(|(_, bytes)| bytes.as_slice())
    }
}

/// The guest's memory, `len` bytes at `ptr`.
fn guest_bytes(caller: &mut Caller<'_, Host>, ptr: u32, len: u32) -> Option<Vec<u8>> {
    let memory = caller.get_export("memory")?.into_memory()?;
    let mut bytes = vec![0; len as usize];
    memory.read(&*caller, ptr as usize, &mut bytes).ok()?;
    Some(bytes)
}

fn guest_str(caller: &mut Caller<'_, Host>, ptr: u32, len: u32) -> Option<String> {
    String::from_utf8(guest_bytes(caller, ptr, len)?).ok()
}

/// The compiled guest and the host functions it imports.
pub struct Meter {
    engine: Engine,
    module: Module,
    linker: Linker<Host>,
}

impl Meter {
    /// Compile the guest module at `guest`.
    ///
    /// # Errors
    ///
    /// When the module does not load or compile.
    pub fn new(guest: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(guest).map_err(|e| format!("{}: {e}", guest.display()))?;
        Self::from_module(&bytes).map_err(|e| format!("{}: {e}", guest.display()))
    }

    /// Compile the guest module `bytes`.
    ///
    /// # Errors
    ///
    /// When the module does not compile.
    pub fn from_module(bytes: &[u8]) -> Result<Self, String> {
        let mut config = Config::new();
        config.consume_fuel(true);
        let engine = Engine::new(&config).map_err(|e| format!("Wasmtime: {e}"))?;
        let module = Module::new(&engine, bytes).map_err(|e| e.to_string())?;
        let mut linker = Linker::new(&engine);
        let host = "fieldglass_perf";
        let defined = linker
            .func_wrap(
                host,
                "file_len",
                |mut caller: Caller<'_, Host>, path: u32, path_len: u32| -> i64 {
                    guest_str(&mut caller, path, path_len)
                        .and_then(|path| {
                            let bytes = caller.data_mut().file(&path)?;
                            i64::try_from(bytes.len()).ok()
                        })
                        .unwrap_or(-1)
                },
            )
            .and_then(|linker| {
                linker.func_wrap(
                    host,
                    "file_read",
                    |mut caller: Caller<'_, Host>,
                     path: u32,
                     path_len: u32,
                     dst: u32,
                     dst_len: u32|
                     -> i32 {
                        let Some(path) = guest_str(&mut caller, path, path_len) else {
                            return 1;
                        };
                        let Some(bytes) = caller.data_mut().file(&path).map(<[u8]>::to_vec) else {
                            return 1;
                        };
                        let Some(memory) = caller
                            .get_export("memory")
                            .and_then(wasmtime::Extern::into_memory)
                        else {
                            return 1;
                        };
                        if bytes.len() != dst_len as usize
                            || memory.write(&mut caller, dst as usize, &bytes).is_err()
                        {
                            return 1;
                        }
                        0
                    },
                )
            })
            .and_then(|linker| {
                linker.func_wrap(
                    host,
                    "mark",
                    |mut caller: Caller<'_, Host>| -> wasmtime::Result<()> {
                        let fuel = caller.get_fuel()?;
                        caller.data_mut().marks.push(fuel);
                        Ok(())
                    },
                )
            })
            .and_then(|linker| {
                linker.func_wrap(
                    host,
                    "fail",
                    |mut caller: Caller<'_, Host>, message: u32, message_len: u32| {
                        let message = guest_str(&mut caller, message, message_len);
                        caller.data_mut().panic = message;
                    },
                )
            });
        defined.map_err(|e| format!("defining the host functions: {e}"))?;
        Ok(Self {
            engine,
            module,
            linker,
        })
    }

    /// The fuel scenario `index` of the catalog over `index_json` uses, in a
    /// fresh instance.
    ///
    /// # Errors
    ///
    /// When the guest does not instantiate, traps, or does not mark the
    /// operation exactly once on each side.
    pub fn run(&self, dir: &Path, index_json: &[u8], index: u32) -> Result<u64, String> {
        let host = Host {
            dir: dir.to_path_buf(),
            index: index_json.to_vec(),
            last: None,
            marks: Vec::new(),
            panic: None,
        };
        let mut store = Store::new(&self.engine, host);
        store
            .set_fuel(START_FUEL)
            .map_err(|e| format!("setting the fuel: {e}"))?;
        let instance = self
            .linker
            .instantiate(&mut store, &self.module)
            .map_err(|e| format!("instantiating the guest: {e}"))?;
        let run = instance
            .get_typed_func::<u32, u64>(&mut store, "run")
            .map_err(|e| format!("the guest exports no `run(u32) -> u64`: {e}"))?;
        if let Err(trap) = run.call(&mut store, index) {
            let reason = store
                .data()
                .panic
                .clone()
                .unwrap_or_else(|| trap.to_string());
            return Err(format!("the guest stopped: {reason}"));
        }
        match store.data().marks[..] {
            [before, after] if before >= after => Ok(before - after),
            ref marks => Err(format!(
                "the guest marked the fuel {marks:?}; it should mark it once before \
                 the operation and once after"
            )),
        }
    }
}

/// Every [`fueled`] scenario of `corpus`, run twice in the guest at `guest`.
///
/// # Errors
///
/// When the guest fails on a scenario, or uses a different amount of fuel the
/// second time: the count is deterministic or it is not a gate.
pub fn measure(guest: &Path, corpus: &Corpus) -> Result<Measured, String> {
    let meter = Meter::new(guest)?;
    let mut rows = Vec::new();
    for name in corpus.input_names() {
        let index = corpus.index_for(&name);
        // The catalog the guest will build from the same `corpus.json`, so an
        // index here names the same scenario there.
        let one = Corpus::from_index(corpus.dir(), &index, |path| std::fs::read(path))?;
        for (position, scenario) in catalog(&one).into_iter().enumerate() {
            if !fueled(scenario.op) {
                continue;
            }
            let position = u32::try_from(position).expect("a short catalog");
            let first = meter
                .run(corpus.dir(), &index, position)
                .map_err(|e| format!("{}: {e}", scenario.id))?;
            let second = meter
                .run(corpus.dir(), &index, position)
                .map_err(|e| format!("{}: {e}", scenario.id))?;
            if first != second {
                return Err(format!(
                    "{}: used {first} fuel, then {second} in a fresh instance; \
                     a count that is not deterministic cannot gate",
                    scenario.id
                ));
            }
            eprintln!("{:<40} {first:>14} fuel", scenario.id);
            rows.push((scenario.id, first));
        }
    }
    if rows.is_empty() {
        return Err("the corpus has no decoding scenario to measure".to_string());
    }
    Ok(Measured {
        digest: corpus.digest().to_string(),
        rows,
    })
}

// ── The tables ───────────────────────────────────────────────────────────────

/// A native row the fuel tables read: cells and instructions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Native {
    cells: u64,
    instructions: u64,
}

fn section<'a>(text: &'a str, begin: &str, end: &str, what: &str) -> Result<&'a str, String> {
    let (_, rest) = text
        .split_once(begin)
        .ok_or_else(|| format!("{what}: no {begin:?} marker"))?;
    let (body, _) = rest
        .split_once(end)
        .ok_or_else(|| format!("{what}: no {end:?} marker"))?;
    Ok(body)
}

fn splice(text: &str, begin: &str, end: &str, body: &str, what: &str) -> Result<String, String> {
    let (head, rest) = text
        .split_once(begin)
        .ok_or_else(|| format!("{what}: no {begin:?} marker"))?;
    let (_, tail) = rest
        .split_once(end)
        .ok_or_else(|| format!("{what}: no {end:?} marker"))?;
    Ok(format!("{head}{begin}\n{body}{end}{tail}"))
}

fn cells_of(line: &str) -> Vec<&str> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line);
    line.split('|').map(str::trim).collect()
}

fn number(cell: &str) -> Option<u64> {
    cell.replace(',', "").parse().ok()
}

fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Rows of a markdown table: the scenario id from the first column, then the
/// cells of the columns named in `headings`.
fn table_rows(
    body: &str,
    headings: &[&str],
    what: &str,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut lines = body
        .lines()
        .filter(|line| line.trim_start().starts_with('|'));
    let header = cells_of(lines.next().ok_or_else(|| format!("{what}: no table"))?);
    let columns: Vec<usize> = headings
        .iter()
        .map(|heading| {
            header
                .iter()
                .position(|cell| cell == heading)
                .ok_or_else(|| format!("{what}: no {heading:?} column"))
        })
        .collect::<Result<_, _>>()?;
    let mut rows = BTreeMap::new();
    for line in lines.skip(1) {
        let cells = cells_of(line);
        let id = cells[0].trim_matches('`').to_string();
        let picked = columns
            .iter()
            .map(|&column| {
                cells
                    .get(column)
                    .map(|cell| (*cell).to_string())
                    .ok_or_else(|| format!("{what}: row {id} is short"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if rows.insert(id.clone(), picked).is_some() {
            return Err(format!("{what}: {id} is listed twice"));
        }
    }
    Ok(rows)
}

/// The instruction tier's cells and instructions per scenario.
fn native(doc: &str) -> Result<BTreeMap<String, Native>, String> {
    let body = section(doc, NATIVE_BEGIN, NATIVE_END, "the instruction table")?;
    // The begin marker runs on to the end of its line.
    let body = body.split_once('\n').map_or("", |(_, rest)| rest);
    table_rows(body, &["Cells", "Instructions"], "the instruction table")?
        .into_iter()
        .map(|(id, cells)| {
            let parsed = Native {
                cells: number(&cells[0])
                    .ok_or_else(|| format!("the instruction table: {id} has no cell count"))?,
                instructions: number(&cells[1])
                    .ok_or_else(|| format!("the instruction table: {id} has no instructions"))?,
            };
            Ok((id, parsed))
        })
        .collect()
}

/// The fuel recorded per scenario in `docs/performance.md`, in table order.
fn recorded(doc: &str) -> Result<Vec<(String, u64)>, String> {
    let body = section(doc, TABLE_BEGIN, TABLE_END, "the fuel table")?;
    let rows = table_rows(body, &["Fuel"], "the fuel table")?;
    // Table order, not the map's: the order is part of what is recorded.
    let mut ordered = Vec::new();
    for line in body.lines().filter(|l| l.trim_start().starts_with("| `")) {
        let id = cells_of(line)[0].trim_matches('`').to_string();
        let fuel = number(&rows[&id][0])
            .ok_or_else(|| format!("the fuel table: {id} has no fuel count"))?;
        ordered.push((id, fuel));
    }
    Ok(ordered)
}

fn native_row<'a>(native: &'a BTreeMap<String, Native>, id: &str) -> Result<&'a Native, String> {
    native.get(id).ok_or_else(|| {
        format!("{id} has fuel but no row in the instruction table; re-record with --write")
    })
}

fn ratio(fuel: u64, instructions: u64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a ratio printed to two places; both counts are far below 2^52"
    )]
    let ratio = fuel as f64 / instructions as f64;
    format!("{ratio:.2}")
}

/// The fuel table's body, from `fuel` and the instruction table.
fn render_table(
    fuel: &[(String, u64)],
    native: &BTreeMap<String, Native>,
) -> Result<String, String> {
    let mut out = String::from(
        "| Scenario | Fuel | Instructions | Fuel per instruction |\n|---|---:|---:|---:|\n",
    );
    for (id, fuel) in fuel {
        let row = native_row(native, id)?;
        out.push_str(&format!(
            "| `{id}` | {} | {} | {} |\n",
            grouped(*fuel),
            grouped(row.instructions),
            ratio(*fuel, row.instructions)
        ));
    }
    Ok(out)
}

/// The wasm README's decode table, from `fuel` and the instruction table.
fn render_readme(
    fuel: &[(String, u64)],
    native: &BTreeMap<String, Native>,
) -> Result<String, String> {
    let mut out = String::from(
        "| Decode | Cells | native instructions | wasm fuel | wasm / native |\n\
         |---|---:|---:|---:|---:|\n",
    );
    for (id, label) in README_ROWS {
        let fuel = fuel
            .iter()
            .find(|(row, _)| row == id)
            .map(|(_, fuel)| *fuel)
            .ok_or_else(|| format!("the README shows {id}, which has no fuel row"))?;
        let row = native_row(native, id)?;
        out.push_str(&format!(
            "| {label} (`{id}`) | {} | {} | {} | {}× |\n",
            grouped(row.cells),
            grouped(row.instructions),
            grouped(fuel),
            ratio(fuel, row.instructions)
        ));
    }
    Ok(out)
}

/// Each measured row against its recording: a row added, a row gone, or a
/// count moved by more than `tolerance` either way.
fn compare(recorded: &[(String, u64)], measured: &[(String, u64)], tolerance: f64) -> Vec<String> {
    let want: BTreeMap<&str, u64> = recorded.iter().map(|(id, f)| (id.as_str(), *f)).collect();
    let got: BTreeMap<&str, u64> = measured.iter().map(|(id, f)| (id.as_str(), *f)).collect();
    let mut failures = Vec::new();
    for (id, &fuel) in &got {
        match want.get(id) {
            None => failures.push(format!(
                "{id}: measured {} fuel, not in the fuel table — the catalog changed; re-record with --write",
                grouped(fuel)
            )),
            Some(&recorded) => {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a percentage; both counts are far below 2^52"
                )]
                let (change, limit) = (
                    fuel.abs_diff(recorded) as f64,
                    tolerance * recorded as f64,
                );
                if change > limit {
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "a percentage; both counts are far below 2^52"
                    )]
                    let percent = (fuel as f64 - recorded as f64) / recorded.max(1) as f64 * 100.0;
                    failures.push(format!(
                        "{id}: fuel {}, recorded {} ({percent:+.1}%)",
                        grouped(fuel),
                        grouped(recorded)
                    ));
                }
            }
        }
    }
    for id in want.keys().filter(|id| !got.contains_key(*id)) {
        failures.push(format!(
            "{id}: in the fuel table but not measured — the catalog changed; re-record with --write"
        ));
    }
    failures
}

/// The corpus digest `docs/performance.md` records.
fn recorded_digest(doc: &str) -> Option<&str> {
    let (_, rest) = doc.split_once("Corpus digest: `")?;
    let (digest, _) = rest.split_once('`')?;
    Some(digest)
}

/// Check `measured` against `doc` (`docs/performance.md`). Returns every
/// failure; empty is a pass.
///
/// The fuel table must also be exactly what the recorded fuel and the recorded
/// instruction counts render to, so it can be neither edited by hand nor left
/// behind when the instruction table is re-recorded. The wasm README's decode
/// table is not checked: it ships to npm, so it is re-rendered with [`readme`]
/// when a release is prepared, not on every change that moves a count.
///
/// # Errors
///
/// When `doc` is missing a table or its markers.
pub fn check(doc: &str, measured: &Measured) -> Result<Vec<String>, String> {
    let native = native(doc)?;
    let recorded = recorded(doc)?;
    let mut failures = Vec::new();
    if recorded_digest(doc) != Some(measured.digest.as_str()) {
        failures.push(format!(
            "the corpus digest is {}, the doc records {}: every fuel row may move with it",
            measured.digest,
            recorded_digest(doc).unwrap_or("none")
        ));
    }
    failures.extend(compare(&recorded, &measured.rows, TOLERANCE));
    match render_table(&recorded, &native) {
        Ok(want)
            if want
                == section(doc, TABLE_BEGIN, TABLE_END, "the fuel table")?
                    .trim_start_matches('\n') => {}
        Ok(_) => failures.push(
            "the fuel table is not what the recorded fuel and instructions render to; \
             re-record with --write"
                .to_string(),
        ),
        Err(e) => failures.push(e),
    }
    Ok(failures)
}

/// `doc` with the fuel table re-recorded from `measured`, against the
/// instruction counts `doc` already holds. Run after the instruction table is
/// re-recorded, so the two agree.
///
/// # Errors
///
/// When `doc` is missing its markers, or a measured scenario has no
/// instruction row.
pub fn write(doc: &str, measured: &Measured) -> Result<String, String> {
    let native = native(doc)?;
    splice(
        doc,
        TABLE_BEGIN,
        TABLE_END,
        &render_table(&measured.rows, &native)?,
        "docs/performance.md",
    )
}

/// `readme` (`crates/fieldglass-wasm/README.md`) with its decode table
/// re-rendered from the fuel and instruction counts `doc` records.
///
/// # Errors
///
/// When either file is missing its markers, or `doc` lacks a row the README
/// shows.
pub fn readme(doc: &str, readme: &str) -> Result<String, String> {
    let native = native(doc)?;
    let recorded = recorded(doc)?;
    splice(
        readme,
        README_BEGIN,
        README_END,
        &render_readme(&recorded, &native)?,
        "the wasm README",
    )
}

/// `measured` as JSON, the form `fuel measure` writes and `fuel gate` reads.
pub fn to_json(measured: &Measured) -> String {
    let order: Vec<&str> = measured.rows.iter().map(|(id, _)| id.as_str()).collect();
    let fuel: serde_json::Map<String, serde_json::Value> = measured
        .rows
        .iter()
        .map(|(id, fuel)| (id.clone(), (*fuel).into()))
        .collect();
    let doc = serde_json::json!({ "digest": measured.digest, "order": order, "fuel": fuel });
    serde_json::to_string_pretty(&doc).expect("plain values serialize")
}

/// The inverse of [`to_json`].
///
/// # Errors
///
/// When `text` is not what [`to_json`] writes.
pub fn from_json(text: &str) -> Result<Measured, String> {
    let doc: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let digest = doc["digest"].as_str().ok_or("no digest")?.to_string();
    let order = doc["order"].as_array().ok_or("no order")?;
    let rows = order
        .iter()
        .map(|id| {
            let id = id.as_str().ok_or("an id is not a string")?;
            let fuel = doc["fuel"][id]
                .as_u64()
                .ok_or_else(|| format!("{id} has no fuel"))?;
            Ok((id.to_string(), fuel))
        })
        .collect::<Result<_, String>>()?;
    Ok(Measured { digest, rows })
}

#[cfg(test)]
mod tests;
