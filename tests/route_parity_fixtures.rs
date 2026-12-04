//! Route parity (see `route_parity`) over the OMML and MTEF fixtures, which
//! stay out of the crate archive.

#[path = "support/route_parity.rs"]
#[allow(dead_code)] // The MathML and UnicodeMath inputs are `route_parity`'s.
mod parity;
use mathema::Format;
use parity::{LATEX, assert_parity};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The files with `extension` in a fixture directory.
fn fixtures(directory: &str, extension: &str) -> Vec<Vec<u8>> {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(directory);
    let mut paths: Vec<_> = std::fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == extension))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| std::fs::read(path).unwrap())
        .collect()
}

#[test]
fn omml_is_written_alike_on_both_routes() {
    let fixtures = fixtures("omml", "omml");
    assert!(!fixtures.is_empty());
    for bytes in fixtures {
        assert_parity(std::str::from_utf8(&bytes).unwrap(), Format::Omml);
    }
    // What the other formats write reads back alike, too.
    for input in LATEX.iter().take(12) {
        if let Ok(omml) = mathema::convert(input, Format::LaTeX, Format::Omml) {
            assert_parity(&omml, Format::Omml);
        }
    }
}

#[test]
fn mtef_is_written_alike_on_both_routes() {
    let mut inputs = Vec::new();
    for directory in ["mtef", "mtef-writer", "mtef-sizes", "latex-escaping"] {
        inputs.extend(fixtures(directory, "bin").iter().map(|bytes| hex(bytes)));
    }
    assert!(inputs.len() > 10);
    for input in LATEX.iter().take(12) {
        if let Ok(mtef) = mathema::convert(input, Format::LaTeX, Format::Mtef) {
            inputs.push(mtef);
        }
    }
    for input in &inputs {
        assert_parity(input, Format::Mtef);
    }
}
