//! Cold modules split out of `weavon-commonmark` so they compile at
//! `opt-level = "z"` in `dist` builds.

#![cfg_attr(not(test), deny(clippy::disallowed_methods))]
#![forbid(unsafe_code)]
#![allow(
    missing_docs,
    reason = "this crate is an internal split of `weavon-commonmark`; its items are not public API"
)]

pub mod attrs;
pub mod cold_helpers;
pub mod leaves;
pub mod lists;
pub mod marks;
pub mod meta;
pub mod rebase;
pub mod schemes;
pub mod sourcepos;
pub mod spans;

/// A count of the work of the parsers in test builds, for tests of the time that inputs need.
#[cfg(any(test, feature = "test-hooks"))]
pub mod steps {
    use std::cell::Cell;

    thread_local! {
        static COUNT: Cell<u64> = const { Cell::new(0) };
    }

    /// Adds work units.
    pub fn add(units: u64) {
        COUNT.with(|count| count.set(count.get() + units));
    }

    /// Returns the work units since the last call and starts a new count.
    pub fn take() -> u64 {
        COUNT.with(|count| count.replace(0))
    }
}

/// Outside test builds, the count does nothing.
#[cfg(not(any(test, feature = "test-hooks")))]
pub mod steps {
    /// Does nothing.
    #[inline(always)]
    pub fn add(_units: u64) {}
}
