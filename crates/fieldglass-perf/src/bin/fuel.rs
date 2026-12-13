//! The fuel tier: each decoding scenario's work in wasm, counted by Wasmtime
//! (#1922). See [`fieldglass_perf::fuel`].
//!
//! Configured through the environment rather than arguments, like `report`:
//! reading `std::env::args()` trips semgrep's `rust.lang.security.args.args`.
//! `FIELDGLASS_PERF_FUEL` names what to do:
//!
//! * `measure`: run the guest at `FIELDGLASS_PERF_FUEL_GUEST` over the corpus
//!   at `FIELDGLASS_PERF_CORPUS` and print the counts as JSON.
//! * `gate`: check the counts at `FIELDGLASS_PERF_FUEL_MEASURED` against the
//!   doc at `FIELDGLASS_PERF_DOC` (`docs/performance.md`).
//! * `write`: re-record that doc's fuel table from those counts.
//! * `readme`: re-render the decode table of the README at
//!   `FIELDGLASS_PERF_README` (`crates/fieldglass-wasm/README.md`) from what
//!   the doc records. Not part of the gate: release prep runs it.
//!
//! `run.sh` builds the guest and runs `measure`, `gate` and `write`.

use std::path::PathBuf;
use std::process::ExitCode;

use fieldglass_perf::{Corpus, fuel};

/// The path in environment variable `name`, which must be set and not empty.
fn path(name: &str) -> Result<PathBuf, String> {
    match std::env::var_os(name) {
        Some(value) if !value.is_empty() => Ok(PathBuf::from(value)),
        _ => Err(format!("{name} is not set")),
    }
}

fn read(name: &str) -> Result<(PathBuf, String), String> {
    let path = path(name)?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((path, text))
}

fn save(path: &PathBuf, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn measured() -> Result<fuel::Measured, String> {
    let (path, text) = read("FIELDGLASS_PERF_FUEL_MEASURED")?;
    fuel::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn run() -> Result<ExitCode, String> {
    let mode = std::env::var("FIELDGLASS_PERF_FUEL").unwrap_or_default();
    match mode.as_str() {
        "measure" => {
            let corpus = Corpus::from_env()?;
            let measured = fuel::measure(&path("FIELDGLASS_PERF_FUEL_GUEST")?, &corpus)?;
            println!("{}", fuel::to_json(&measured));
        }
        "gate" => {
            let measured = measured()?;
            let (_, doc) = read("FIELDGLASS_PERF_DOC")?;
            let failures = fuel::check(&doc, &measured)?;
            for failure in &failures {
                eprintln!("error: {failure}");
            }
            if !failures.is_empty() {
                eprintln!(
                    "\n{} fuel check(s) failed. If the change is meant to move them, \
                     re-record with run.sh --write and say why in the pull request.",
                    failures.len()
                );
                return Ok(ExitCode::FAILURE);
            }
            println!(
                "fuel: {} scenarios within their tolerance",
                measured.rows.len()
            );
        }
        "write" => {
            let measured = measured()?;
            let (doc_path, doc) = read("FIELDGLASS_PERF_DOC")?;
            save(&doc_path, &fuel::write(&doc, &measured)?)?;
            println!(
                "re-recorded {} fuel rows in {}",
                measured.rows.len(),
                doc_path.display()
            );
        }
        "readme" => {
            let (_, doc) = read("FIELDGLASS_PERF_DOC")?;
            let (readme_path, readme) = read("FIELDGLASS_PERF_README")?;
            save(&readme_path, &fuel::readme(&doc, &readme)?)?;
            println!("re-rendered the decode table in {}", readme_path.display());
        }
        _ => {
            return Err(
                "set FIELDGLASS_PERF_FUEL to measure, gate, write or readme; see this binary's docs"
                    .to_string(),
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    run().unwrap_or_else(|e| {
        eprintln!("error: {e}");
        ExitCode::from(2)
    })
}
