#![no_main]
use libfuzzer_sys::fuzz_target;
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::writer::Writer;
use mathema::writer::latex::LatexWriter;

#[path = "../support/limits.rs"]
mod limits;

fuzz_target!(|data: &[u8]| {
    if let Ok(input) = std::str::from_utf8(data) {
        let config = limits::config();
        if let Ok(parsed) = LatexReader::parse(input, &config) {
            // If parsing succeeds, writing must not panic
            let _ = LatexWriter::write(&parsed.expr, &config);
        }
    }
});
