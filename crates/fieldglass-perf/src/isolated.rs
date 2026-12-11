//! The catalog, read where the measured thread's heap cannot see it (#1774).
//!
//! Gungraun counts an operation's instructions on the thread that prepared it,
//! and glibc's allocator does more or less work depending on what that thread
//! allocated and freed before. Parsing `corpus.json` and building the catalog
//! allocate in proportion to the whole corpus, so on the measuring thread a new
//! input moved unrelated rows: #764's szip input moved four `place` rows by
//! about 34,000 instructions with no reader code changed.
//!
//! So both run on a thread of their own. glibc keeps `main_arena` for the main
//! thread and serves every other thread from other arenas, so what the worker
//! allocates never lands in the measuring thread's heap, and what it returns is
//! leaked rather than freed later on the measuring thread. The measuring thread
//! allocates the same few blocks to start and join the thread whatever the
//! corpus holds; the test below holds it to that.
//!
//! One path still crosses threads: glibc's dynamic mmap and trim thresholds are
//! process-wide, so a worker freeing an mmapped block (128 KiB or more) would
//! raise them for the main thread too. The worker's largest blocks are the
//! `corpus.json` text (26,650 bytes today) and the catalog's `Vec` (196
//! scenarios, under 16 KiB), well short of that.

use std::thread;

use crate::{Corpus, Scenario, catalog};

/// Every scenario id in catalog order, read on another thread.
///
/// The ids are leaked: Gungraun drops what is left of the list after `setup`
/// returns, before the operation starts, and a free there would land on the
/// measuring thread.
pub fn scenario_ids(open: impl FnOnce() -> Corpus + Send) -> &'static [&'static str] {
    elsewhere(|| {
        let corpus = open();
        let ids: Vec<&'static str> = catalog(&corpus)
            .into_iter()
            .map(|s| &*s.id.leak())
            .collect();
        &*ids.leak()
    })
}

/// The corpus and the scenario named `id`, read on another thread and leaked.
///
/// # Panics
///
/// When the catalog has no scenario `id`.
pub fn scenario(
    open: impl FnOnce() -> Corpus + Send,
    id: &str,
) -> (&'static Corpus, &'static Scenario) {
    elsewhere(|| {
        let corpus = open();
        let scenario = catalog(&corpus)
            .into_iter()
            .find(|s| s.id == id)
            .unwrap_or_else(|| panic!("the catalog has no scenario {id:?}"));
        (
            &*Box::leak(Box::new(corpus)),
            &*Box::leak(Box::new(scenario)),
        )
    })
}

/// Run `work` on a new thread and return what it returns, re-raising a panic.
fn elsewhere<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    thread::scope(|scope| scope.spawn(work).join())
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

#[cfg(test)]
mod tests {
    //! A counting allocator, so the test sees each thread's own allocations.

    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    use std::path::{Path, PathBuf};

    use super::*;

    thread_local! {
        /// Allocator calls on this thread: count, and an order-sensitive hash
        /// of each call's kind, size and alignment.
        static CALLS: Cell<(u64, u64)> = const { Cell::new((0, 0xcbf2_9ce4_8422_2325)) };
    }

    fn note(kind: u64, layout: Layout) {
        // `try_with`: the allocator also runs while thread locals are torn down.
        let _ = CALLS.try_with(|calls| {
            let (count, mut hash) = calls.get();
            for word in [kind, layout.size() as u64, layout.align() as u64] {
                hash = (hash ^ word).wrapping_mul(0x0100_0000_01b3);
            }
            calls.set((count + 1, hash));
        });
    }

    struct Counting;

    // SAFETY: every call goes straight to `System` with the caller's own
    // arguments; the bookkeeping beside it touches a thread-local `Cell` only.
    // nosemgrep: rust.lang.security.unsafe-usage.unsafe-usage
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            note(1, layout);
            // SAFETY: as the impl; the caller upholds `alloc`'s contract.
            // nosemgrep: rust.lang.security.unsafe-usage.unsafe-usage
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            note(2, layout);
            // SAFETY: as the impl; `ptr` came from `System` with `layout`.
            // nosemgrep: rust.lang.security.unsafe-usage.unsafe-usage
            unsafe { System.dealloc(ptr, layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            note(3, layout);
            note(
                4,
                Layout::from_size_align(new_size, layout.align()).unwrap_or(layout),
            );
            // SAFETY: as the impl; the caller upholds `realloc`'s contract.
            // nosemgrep: rust.lang.security.unsafe-usage.unsafe-usage
            unsafe { System.realloc(ptr, layout, new_size) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    /// This thread's allocator calls while `f` runs.
    fn calls_during(f: impl FnOnce()) -> (u64, u64) {
        CALLS.set((0, 0xcbf2_9ce4_8422_2325));
        f();
        CALLS.get()
    }

    /// A corpus of `extra` inputs beside `grib2-5.0-S`. The catalog reads
    /// names and formats only, so no input file is written.
    fn corpus_dir(name: &str, extra: usize) -> PathBuf {
        // Under this crate's ignored `target/`, beside what `run.sh` writes.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("isolated-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        let mut inputs =
            vec![r#""grib2-5.0-S": {"format": "grib2", "file": "a.grib2"}"#.to_string()];
        for i in 0..extra {
            inputs.push(format!(
                r#""dummy-{i:04}-S": {{"format": "netcdf", "file": "d.nc", "variable": "t", "ni": 180, "nj": 91}}"#
            ));
        }
        let doc = format!(r#"{{"digest": "", "inputs": {{{}}}}}"#, inputs.join(", "));
        std::fs::write(dir.join("corpus.json"), doc).expect("corpus.json written");
        dir
    }

    fn open(dir: &Path) -> Corpus {
        Corpus::open(dir).expect("the test corpus opens")
    }

    #[test]
    fn the_measuring_thread_allocates_the_same_whatever_the_corpus_holds() {
        let small = corpus_dir("small", 0);
        let large = corpus_dir("large", 400);
        let id = "grib2-5.0-S/place";

        let isolated = |dir: &Path| {
            calls_during(|| {
                let ids = scenario_ids(|| open(dir));
                let (corpus, scenario) = scenario(|| open(dir), id);
                assert!(ids.contains(&id));
                assert_eq!(scenario.id, id);
                assert_eq!(corpus.format(&scenario.input), "grib2");
            })
        };
        // The same steps on this thread, as the bench did before #1774: the
        // control that shows the probe sees a corpus-sized difference at all.
        let inline = |dir: &Path| {
            calls_during(|| {
                let corpus = open(dir);
                let scenario = catalog(&corpus)
                    .into_iter()
                    .find(|s| s.id == id)
                    .expect("the scenario");
                assert_eq!(scenario.id, id);
            })
        };

        // The first spawn sets up the thread machinery once; measure after it.
        isolated(&small);
        let first = isolated(&small);
        assert_eq!(isolated(&large), first);
        assert_eq!(isolated(&small), first);
        assert_ne!(
            inline(&large),
            inline(&small),
            "the probe should see the corpus when it is read on this thread"
        );

        for dir in [small, large] {
            std::fs::remove_dir_all(dir).expect("the test corpus is removed");
        }
    }
}
