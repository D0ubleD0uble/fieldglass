//! Stopping a long decode or render partway (#1527).
//!
//! A host that runs a decode on another thread, such as the Node addon's
//! `AsyncTask`s, cannot interrupt it: the thread runs native code to its end.
//! So the work stops itself. The host makes a [`CancelFlag`], runs the work
//! inside [`scope`] with it, and sets the flag from its own thread to cancel.
//! The readers and the render loops call [`check`] once a row, a chunk, a
//! block group or a tile, and [`check`] returns
//! [`FieldglassError::Canceled`] once the flag is set, which the work passes
//! up with `?` like any other error.
//!
//! The flag in force is kept per thread, so no reader's signature carries it,
//! and work outside any [`scope`] is never canceled. A check is one
//! thread-local read and, inside a scope, one relaxed atomic load.
//!
//! ```
//! use fieldglass_core::cancel::{self, CancelFlag};
//! use fieldglass_core::FieldglassError;
//!
//! let flag = CancelFlag::new();
//! let rows = cancel::scope(&flag, || -> Result<u32, FieldglassError> {
//!     let mut done = 0;
//!     for row in 0..1_000 {
//!         cancel::check()?;
//!         if row == 10 {
//!             flag.cancel(); // what another thread does
//!         }
//!         done += 1;
//!     }
//!     Ok(done)
//! });
//! assert!(matches!(rows, Err(FieldglassError::Canceled)));
//! ```

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::FieldglassError;

/// A request to stop, shared between the thread doing the work and the
/// thread that may cancel it. Clones share one flag.
#[derive(Debug, Clone, Default)]
pub struct CancelFlag {
    set: Arc<AtomicBool>,
    /// How many more checks pass before the flag sets itself, for a test
    /// that cancels at an exact check point.
    #[cfg(feature = "testing")]
    countdown: Option<Arc<std::sync::atomic::AtomicIsize>>,
}

impl CancelFlag {
    /// A flag not yet set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A flag that sets itself at the `n + 1`-th time the work checks it, so
    /// a test can cancel at an exact check point: `after_checks(0)` cancels
    /// at the first. Only with the `testing` feature.
    #[cfg(feature = "testing")]
    #[must_use]
    pub fn after_checks(n: usize) -> Self {
        Self {
            set: Arc::default(),
            countdown: Some(Arc::new(std::sync::atomic::AtomicIsize::new(
                isize::try_from(n).unwrap_or(isize::MAX),
            ))),
        }
    }

    /// Ask the work under this flag to stop at its next [`check`]. Setting it
    /// twice is harmless, and it is never unset.
    pub fn cancel(&self) {
        self.set.store(true, Ordering::Relaxed);
    }

    /// Whether [`cancel`](Self::cancel) has been called on this flag or a
    /// clone of it.
    #[must_use]
    pub fn is_canceled(&self) -> bool {
        self.set.load(Ordering::Relaxed)
    }

    /// [`is_canceled`](Self::is_canceled), as a check point in the work asks
    /// it: what counts down a test's [`after_checks`](Self::after_checks).
    fn polled(&self) -> bool {
        #[cfg(feature = "testing")]
        if let Some(left) = &self.countdown
            && left.fetch_sub(1, Ordering::Relaxed) <= 0
        {
            self.cancel();
        }
        self.is_canceled()
    }
}

thread_local! {
    static CURRENT: RefCell<Option<CancelFlag>> = const { RefCell::new(None) };
}

/// Run `work` with `flag` as this thread's flag, so every [`check`] inside it
/// reads `flag`. The flag in force before is restored afterwards, also when
/// `work` panics, so scopes nest.
pub fn scope<R>(flag: &CancelFlag, work: impl FnOnce() -> R) -> R {
    /// Puts the outer flag back when the scope ends, however it ends.
    struct Restore(Option<CancelFlag>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let outer = self.0.take();
            CURRENT.with(|c| *c.borrow_mut() = outer);
        }
    }
    let outer = CURRENT.with(|c| c.borrow_mut().replace(flag.clone()));
    let _restore = Restore(outer);
    work()
}

/// [`FieldglassError::Canceled`] when this thread's flag is set, else `Ok`.
/// Always `Ok` outside a [`scope`].
///
/// # Errors
///
/// [`FieldglassError::Canceled`] when the flag in force has been set.
pub fn check() -> Result<(), FieldglassError> {
    if is_canceled() {
        Err(FieldglassError::Canceled)
    } else {
        Ok(())
    }
}

/// How many steps of a loop over single values [`check_every`] lets pass
/// between checks: about a row of a large grid, and a few microseconds of
/// decoding.
pub const STRIDE: usize = 4096;

/// [`check`] at step `i` of a loop over single values, when `i` is a
/// multiple of [`STRIDE`], else `Ok`. For a loop whose steps are too short
/// to check each one.
///
/// # Errors
///
/// [`FieldglassError::Canceled`] when `i` is a multiple of [`STRIDE`] and the
/// flag in force has been set.
pub fn check_every(i: usize) -> Result<(), FieldglassError> {
    if i.is_multiple_of(STRIDE) {
        check()
    } else {
        Ok(())
    }
}

/// Whether this thread's flag is set: [`check`] for a loop that has no
/// [`FieldglassError`] to return.
#[must_use]
pub fn is_canceled() -> bool {
    CURRENT.with(|c| c.borrow().as_ref().is_some_and(CancelFlag::polled))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outside_a_scope_nothing_is_canceled() {
        assert!(check().is_ok());
        assert!(!is_canceled());
    }

    #[test]
    fn a_set_flag_cancels_only_inside_its_scope() {
        let flag = CancelFlag::new();
        flag.cancel();
        assert!(matches!(
            scope(&flag, check),
            Err(FieldglassError::Canceled)
        ));
        assert!(check().is_ok(), "the scope ended");
    }

    #[test]
    fn scopes_nest_and_restore_the_outer_flag() {
        let outer = CancelFlag::new();
        let inner = CancelFlag::new();
        inner.cancel();
        scope(&outer, || {
            assert!(scope(&inner, check).is_err());
            assert!(check().is_ok(), "back to the outer flag");
        });
    }

    // A panic aborts on wasm32-wasip1, so there is nothing to catch there.
    #[cfg(panic = "unwind")]
    #[test]
    fn a_panic_inside_a_scope_restores_the_outer_flag() {
        let flag = CancelFlag::new();
        flag.cancel();
        let caught = std::panic::catch_unwind(|| scope(&flag, || panic!("inside")));
        assert!(caught.is_err());
        assert!(check().is_ok());
    }

    #[cfg(feature = "testing")]
    #[test]
    fn a_counted_flag_cancels_at_the_check_it_names() {
        let flag = CancelFlag::after_checks(2);
        scope(&flag, || {
            assert!(check().is_ok());
            assert!(check().is_ok());
            assert!(check().is_err());
            assert!(check().is_err(), "and stays set");
        });
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn another_thread_cancels_the_work() {
        let flag = CancelFlag::new();
        let remote = flag.clone();
        let canceler = std::thread::spawn(move || remote.cancel());
        canceler.join().expect("joins");
        assert!(scope(&flag, check).is_err());
    }
}
