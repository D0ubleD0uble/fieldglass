//! The fuel tier: each decoding scenario's work in wasm, counted by Wasmtime
//! (#1922). See [`fieldglass_perf::fuel`].
//!
//!     FIELDGLASS_PERF_CORPUS=<dir> cargo run --release --bin fuel -- measure <guest.wasm> > fuel.json
//!     cargo run --release --bin fuel -- gate fuel.json <performance.md> <wasm README> [--write]
//!
//! `measure` runs the guest that `cargo build --profile fuel --target
//! wasm32-unknown-unknown --bin fuel_guest` builds; `run.sh` does both.
//! `gate` checks the measurement against `docs/performance.md` and the wasm
//! README's decode table, or with `--write` re-records both.

use std::path::Path;
use std::process::ExitCode;

use fieldglass_perf::{Corpus, fuel};

const USAGE: &str = "usage: fuel measure <guest.wasm>\n       \
                     fuel gate <fuel.json> <performance.md> <wasm README> [--write]";

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    match args {
        [command, guest] if command == "measure" => {
            let corpus = Corpus::from_env()?;
            let measured = fuel::measure(Path::new(guest), &corpus)?;
            println!("{}", fuel::to_json(&measured));
            Ok(ExitCode::SUCCESS)
        }
        [command, measured, doc_path, readme_path, rest @ ..]
            if command == "gate" && (rest.is_empty() || rest == ["--write"]) =>
        {
            let measured =
                fuel::from_json(&read(measured)?).map_err(|e| format!("{measured}: {e}"))?;
            let doc = read(doc_path)?;
            let readme = read(readme_path)?;
            if rest.is_empty() {
                let failures = fuel::check(&doc, &readme, &measured)?;
                for failure in &failures {
                    eprintln!("error: {failure}");
                }
                if failures.is_empty() {
                    println!(
                        "fuel: {} scenarios within their tolerance",
                        measured.rows.len()
                    );
                    return Ok(ExitCode::SUCCESS);
                }
                eprintln!(
                    "\n{} fuel check(s) failed. If the change is meant to move them, \
                     re-record with run.sh --write and say why in the pull request.",
                    failures.len()
                );
                return Ok(ExitCode::FAILURE);
            }
            let (doc, readme) = fuel::write(&doc, &readme, &measured)?;
            std::fs::write(doc_path, doc).map_err(|e| format!("{doc_path}: {e}"))?;
            std::fs::write(readme_path, readme).map_err(|e| format!("{readme_path}: {e}"))?;
            println!(
                "re-recorded {} fuel rows in {doc_path} and {readme_path}",
                measured.rows.len()
            );
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(USAGE.to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    run(&args).unwrap_or_else(|e| {
        eprintln!("error: {e}");
        ExitCode::from(2)
    })
}
