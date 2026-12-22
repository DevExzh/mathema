#![no_main]
use libfuzzer_sys::fuzz_target;
use mathema::error::Error;
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::reader::omml::OmmlReader;
use mathema::writer::Writer;
use mathema::writer::latex::LatexWriter;
use mathema::writer::omml::OmmlWriter;
use mathema::{OmmlOptions, OmmlRunProperties};

#[path = "../support/limits.rs"]
mod limits;

fuzz_target!(|data: &[u8]| {
    if let Ok(input) = std::str::from_utf8(data) {
        let config = limits::config();
        if let Ok(parsed) = LatexReader::parse(input, &config) {
            // If parsing succeeds, writing must not panic
            let _ = LatexWriter::write(&parsed.expr, &config);
        }
        // What is written for Word groups operators with their operands, and
        // is well-formed OMML to read.
        if let Ok(parsed) = LatexReader::parse_compact(input, &config) {
            let word =
                OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
            if let Ok((omml, _)) = OmmlWriter::write_with_options(&parsed.expr, &config, &word) {
                match OmmlReader::parse_compact(&omml, &config) {
                    Ok(_) | Err(Error::LimitExceeded { .. } | Error::InputTooLarge { .. }) => {},
                    Err(error) => panic!("{error}: {omml}"),
                }
            }
        }
    }
});
