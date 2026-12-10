#![no_main]
//! OLE compound file (CFB) fuzz target for the MTEF reader.
//!
//! Inputs start from the containers in `fuzz/seeds/mtef-ole/`. For every
//! input:
//!
//! - listing the equations and reading the input in Strict and Lenient mode
//!   must not panic, and must end (looping chains and directory trees);
//! - the listed equations together never hold more bytes than the input;
//! - a container that reads in Strict mode names the stream it read, and
//!   that stream is among the listed equations, unless the listing is
//!   refused for another stream's damage;
//! - each listed equation decodes without panicking, and reads in Strict
//!   mode as the container does when it is the one the container reads.
use libfuzzer_sys::fuzz_target;
use mathema::reader::mtef::MtefReader;
use mathema::{Strictness, from_mtef_bytes_with};

#[path = "../support/limits.rs"]
mod limits;

fuzz_target!(|data: &[u8]| {
    // The signature, so that every input reaches the container reader.
    let mut input = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    input.extend_from_slice(data.get(8..).unwrap_or_default());
    let input = if data.starts_with(&input[..4]) {
        data
    } else {
        &input[..]
    };

    let strict = limits::config().with_strictness(Strictness::Strict);
    let lenient = limits::config().with_strictness(Strictness::Lenient);
    let listed = MtefReader::ole_equations(input);
    if let Ok(equations) = &listed {
        let total: usize = equations.iter().map(|e| e.data.len()).sum();
        assert!(total <= input.len(), "{total} bytes out of {}", input.len());
        for equation in equations {
            let _ = from_mtef_bytes_with(&equation.data, &lenient);
            let _ = equation.read(&lenient);
        }
    }
    if let Ok(result) = from_mtef_bytes_with(input, &strict) {
        let latex = result.to_latex();
        if let Some(info) = result.mtef_info() {
            let path = info
                .ole_stream
                .as_deref()
                .expect("a container names its stream");
            if let Ok(equations) = &listed {
                let equation = equations.iter().find(|e| e.path == path);
                let equation = equation.unwrap_or_else(|| panic!("{path} is not listed"));
                let alone = equation.read(&strict).expect("the listed equation reads");
                assert_eq!(alone.to_latex().ok(), latex.ok(), "{path}");
            }
        }
    }
    let _ = from_mtef_bytes_with(input, &lenient);
});
