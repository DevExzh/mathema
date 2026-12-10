#![no_main]

use libfuzzer_sys::fuzz_target;
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::render::{RenderOptions, render_to_svg_standalone_compact};

#[path = "../support/limits.rs"]
mod limits;

fuzz_target!(|data: &[u8]| {
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(parsed) = LatexReader::parse_compact(input, &limits::config()) else {
        return;
    };
    let _ = render_to_svg_standalone_compact(&parsed.expr, &RenderOptions::default());
});
