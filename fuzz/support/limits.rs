//! The configuration the fuzz targets read with, and which read-back errors
//! a round trip may skip.
//!
//! [`config`] lowers the node limit from the default 1,000,000 to
//! [`MAX_NODES`]. A kilobyte of nested `\pu` or `\SIlist` legitimately builds
//! a tree as large as the limit allows: under a second in a release build,
//! but up to half a minute in a fuzzing build (ASan), which is a timeout.
//! Fuzzing looks for shapes, not sizes: a smaller limit reaches the same
//! shapes in a tenth of the time. `tests/*_time.rs` time large trees at the
//! default limits in ordinary builds.
#![allow(dead_code)]

use mathema::{Config, Error};

#[path = "../../tests/support/limits.rs"]
mod size;

/// The node limit of [`config`].
pub const MAX_NODES: usize = 100_000;

/// Whether `error`, from reading back what was written from a first read of
/// `first_nodes` nodes under [`config`], refuses the output only for its
/// size; see `tests/support/limits.rs`.
pub fn over_size_limit(error: &Error, first_nodes: usize) -> bool {
    size::over_size_limit(error, first_nodes, &config())
}

/// [`Config::default`] with the node limit lowered to [`MAX_NODES`].
pub fn config() -> Config {
    Config::default().with_max_nodes(Some(MAX_NODES))
}
