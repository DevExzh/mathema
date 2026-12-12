#![no_main]
use libfuzzer_sys::fuzz_target;
use mathema::reader::Reader;
use mathema::reader::unicode_math::UnicodeMathReader;
use mathema::writer::Writer;
use mathema::writer::unicode_math::UnicodeMathWriter;

#[path = "../support/limits.rs"]
mod limits;

fuzz_target!(|data: &[u8]| {
    if let Ok(input) = std::str::from_utf8(data) {
        let config = limits::config();
        if let Ok(parsed) = UnicodeMathReader::parse(input, &config) {
            let _ = UnicodeMathWriter::write(&parsed.expr, &config);
        }
    }
});
