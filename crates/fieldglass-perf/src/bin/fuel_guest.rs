//! The fuel tier's guest: this crate's scenarios, built for wasm32 (#1922).
//!
//!     cargo build --profile fuel --target wasm32-unknown-unknown --bin fuel_guest
//!
//! `run.sh` then puts the module through `wasm-opt -Oz`, as the shipped module
//! is. The `fuel` binary loads the result into Wasmtime with fuel metering on
//! and calls its one export, `run(index)`, in a fresh instance per scenario.
//! Everything the guest needs from outside comes through four host functions
//! in the `fieldglass_perf` import module: `file_len` and `file_read` stand in
//! for the file system, which wasm32-unknown-unknown does not have; `mark`
//! brackets the operation; `fail` carries a panic's message out, since the
//! module aborts without printing one.
//!
//! The scenario is prepared by the same `Prepared::new` the instruction tier
//! calls, then `mark`, the operation, `mark`. The host reads the fuel left at
//! each mark, so the difference is the operation's and not the
//! instantiation's, the corpus reading's or the preparation's.
//!
//! Built natively it does nothing but say how to build it, so that
//! `cargo clippy --all-targets` and `cargo build` keep working.

#![cfg_attr(target_family = "wasm", no_main)]

#[cfg(target_family = "wasm")]
mod guest {
    use std::hint::black_box;
    use std::path::Path;

    use fieldglass_perf::{Corpus, Prepared, Via, catalog};

    // What the `fuel` binary provides; see `fieldglass_perf::fuel`.
    // SAFETY: the host defines each of these with exactly this signature, and
    // links nothing else under this module name. `mark` and `fail` touch no
    // memory the guest has not handed them, so they are declared safe;
    // `file_read` writes into the guest's memory and is called below only
    // with a buffer of the length it is given.
    // nosemgrep: rust.lang.security.unsafe-usage.unsafe-usage
    #[link(wasm_import_module = "fieldglass_perf")]
    unsafe extern "C" {
        /// The length of the corpus file at `path`, or -1 when there is none.
        safe fn file_len(path: *const u8, path_len: usize) -> i64;
        /// Copy the corpus file at `path` into `dst`, which holds `dst_len`
        /// bytes, the length `file_len` returned. Returns 0 on success.
        fn file_read(path: *const u8, path_len: usize, dst: *mut u8, dst_len: usize) -> i32;
        /// Note the fuel left now.
        safe fn mark();
        /// Report a panic's message before the module aborts.
        safe fn fail(message: *const u8, message_len: usize);
    }

    fn read(path: &Path) -> std::io::Result<Vec<u8>> {
        let name = path
            .to_str()
            .ok_or_else(|| std::io::Error::other("a corpus path is not UTF-8"))?;
        let len = file_len(name.as_ptr(), name.len());
        let len = usize::try_from(len).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::NotFound, format!("no file {name}"))
        })?;
        let mut bytes = vec![0; len];
        let (path, path_len) = (name.as_ptr(), name.len());
        let (dst, dst_len) = (bytes.as_mut_ptr(), bytes.len());
        // SAFETY: `dst` is a live, writable buffer of exactly `dst_len` bytes,
        // and the host writes at most `dst_len` bytes into it.
        // nosemgrep: rust.lang.security.unsafe-usage.unsafe-usage -- the import's contract is above
        let status = unsafe { file_read(path, path_len, dst, dst_len) };
        if status == 0 {
            Ok(bytes)
        } else {
            Err(std::io::Error::other(format!(
                "the host could not read {name}"
            )))
        }
    }

    /// Run scenario `index` of the catalog of the corpus the host serves.
    ///
    /// The host serves a `corpus.json` that lists only the scenario's own
    /// input, so what is allocated and freed before the operation does not
    /// depend on how many other inputs the corpus holds (#1774).
    #[unsafe(no_mangle)]
    pub extern "C" fn run(index: u32) -> u64 {
        std::panic::set_hook(Box::new(|info| {
            let message = info.to_string();
            fail(message.as_ptr(), message.len());
        }));
        let corpus = Corpus::open_with(Path::new(""), read).expect("the host serves a corpus");
        let scenario = catalog(&corpus)
            .into_iter()
            .nth(index as usize)
            .expect("the host asks for a scenario the catalog has");
        let mut prepared = Prepared::new(&corpus, &scenario, Via::Memory);
        mark();
        let cells = black_box(prepared.execute());
        mark();
        drop(prepared);
        cells
    }
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    eprintln!(
        "fuel_guest is a wasm module, not a program: build it with\n  \
         cargo build --profile fuel --target wasm32-unknown-unknown --bin fuel_guest\n\
         and run it with the fuel binary (crates/fieldglass-perf/run.sh --only fuel)"
    );
    std::process::exit(2);
}
