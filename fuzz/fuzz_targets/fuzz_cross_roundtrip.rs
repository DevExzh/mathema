#![no_main]
//! LaTeX through every writable format and back, and each format through
//! itself, trip after trip: the outputs settle by a set trip, never cycle and
//! never grow on every trip. The check is `tests/support/cross_roundtrip.rs`,
//! which `tests/cross_roundtrip.rs` runs on fixed shapes.
use libfuzzer_sys::fuzz_target;

#[path = "../support/limits.rs"]
mod limits;
#[path = "../../tests/support/cross_roundtrip.rs"]
mod support;

fuzz_target!(|data: &[u8]| {
    // Up to 35 conversions an input: keep each one small.
    if data.len() > 1024 {
        return;
    }
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    if let Err(what) = support::check_all(input, limits::config()) {
        panic!("{what}");
    }
});
