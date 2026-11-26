// SPDX-License-Identifier: GPL-3.0-or-later

//! A bound on the time of a check over many items, for the tests.

use std::time::{Duration, Instant};

/// The number of items a test feeds to a check that looks for a pair.
pub const MANY: usize = 50_000;

/// Runs `f` and fails when it takes five seconds or more. A check that
/// compares each item with every other one takes far longer on [`MANY`]
/// items: the old check of tool versions took 29 seconds in a debug build.
pub fn within_bound<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    let took = start.elapsed();
    assert!(took < Duration::from_secs(5), "{what} took {took:?}");
    out
}
