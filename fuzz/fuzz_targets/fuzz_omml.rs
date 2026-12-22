#![no_main]
use libfuzzer_sys::fuzz_target;
use mathema::reader::Reader;
use mathema::reader::omml::OmmlReader;
use mathema::writer::Writer;
use mathema::writer::omml::OmmlWriter;
use mathema::{Error, OmmlAtomBoxes, OmmlOptions, OmmlRunProperties};

#[path = "../support/latex_output.rs"]
mod latex_output;
#[path = "../support/limits.rs"]
mod limits;

fuzz_target!(|data: &[u8]| {
    if let Ok(input) = std::str::from_utf8(data) {
        let config = limits::config();
        if let Ok(parsed) = OmmlReader::parse(input, &config) {
            let _ = OmmlWriter::write(&parsed.expr, &config);
        }
        if let Ok(parsed) = OmmlReader::parse_compact(input, &config) {
            for options in [
                OmmlOptions::default().with_atom_boxes(OmmlAtomBoxes::Omit),
                OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl),
            ] {
                let written = OmmlWriter::write_with_options(&parsed.expr, &config, &options);
                if let Ok((omml, _)) = written {
                    // The reader takes what the writer writes without boxes.
                    match OmmlReader::parse_compact(&omml, &config) {
                        Ok(_) | Err(Error::LimitExceeded { .. } | Error::InputTooLarge { .. }) => {
                        },
                        Err(error) => panic!("{error}: {omml}"),
                    }
                }
            }
            latex_output::write(parsed.expr, &config);
        }
    }
});
