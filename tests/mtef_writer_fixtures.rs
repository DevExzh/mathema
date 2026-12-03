//! MTEF writer round trips on real equations and saved regression inputs.

use std::path::Path;

use mathema::{MtefVersion, MtefWriteOptions, from_mtef_bytes};

fn fixtures() -> Vec<(String, Vec<u8>)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mtef");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "bin"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read(&path).unwrap())
        })
        .collect()
}

/// Every fixture, written with the version and product it declares, reads
/// back to the same AST and header identity, and writing it again gives the
/// same bytes. MTEF 2 and 4 fixtures are written as MTEF 3 or 5.
#[test]
fn fixtures_round_trip_as_the_same_kind_of_object() {
    for (name, bytes) in fixtures() {
        let original = from_mtef_bytes(&bytes).unwrap();
        let info = original.mtef_info().unwrap();
        let options = MtefWriteOptions::from_info(info);
        let written = original.to_mtef_bytes(&options).unwrap();
        let back = from_mtef_bytes(&written).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(back.expr(), original.expr(), "{name}");
        let back_info = back.mtef_info().unwrap();
        if matches!(info.version, MtefVersion::V2 | MtefVersion::V4) {
            // MTEF 2 and 4 are not written: Equation Editor equations become
            // Equation Editor 3 ones, MathType equations MathType 6 ones.
            let expected = if info.product == mathema::MtefProduct::EquationEditor {
                MtefVersion::V3
            } else {
                MtefVersion::V5
            };
            assert_eq!(back_info.version, expected, "{name}");
            assert_eq!(back_info.product, options.product, "{name}");
            assert_eq!(back_info.ole_header.is_some(), info.ole_header.is_some());
            assert_eq!(back.to_mtef_bytes(&options).unwrap(), written, "{name}");
            continue;
        }
        assert_eq!(back_info.version, info.version, "{name}");
        assert_eq!(back_info.product, info.product, "{name}");
        assert_eq!(back_info.product_version, info.product_version, "{name}");
        assert_eq!(
            back_info.product_subversion, info.product_subversion,
            "{name}"
        );
        assert_eq!(back_info.application_key, info.application_key, "{name}");
        assert_eq!(back_info.inline, info.inline, "{name}");
        assert_eq!(
            back_info.ole_header.is_some(),
            info.ole_header.is_some(),
            "{name}"
        );
        assert_eq!(back.to_mtef_bytes(&options).unwrap(), written, "{name}");
    }
}

/// Every fixture can also be written as the other MTEF version and read in
/// Strict mode.
#[test]
fn fixtures_convert_between_versions() {
    for (name, bytes) in fixtures() {
        let original = from_mtef_bytes(&bytes).unwrap();
        for version in [MtefVersion::V3, MtefVersion::V5] {
            let written = original
                .to_mtef_bytes(&MtefWriteOptions::new(version))
                .unwrap();
            let back = from_mtef_bytes(&written).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(back.mtef_info().unwrap().version, version, "{name}");
        }
    }
}

/// A write that succeeds reads back, in every mode; an AST the reader would
/// rebuild too deep is refused with a limit error instead.
#[test]
fn written_output_always_reads_back() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mtef-writer/fuzz-nested-piles.bin");
    let data = std::fs::read(path).unwrap();
    let lenient = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
    let result = mathema::from_mtef_bytes_with(&data, &lenient).unwrap();
    for version in [MtefVersion::V5, MtefVersion::V3] {
        match result.to_mtef_bytes(&MtefWriteOptions::new(version)) {
            Ok(bytes) => {
                from_mtef_bytes(&bytes).unwrap();
                mathema::from_mtef_bytes_with(&bytes, &lenient).unwrap();
            },
            Err(err) => assert!(
                matches!(
                    err,
                    mathema::Error::LimitExceeded {
                        kind: mathema::LimitKind::Depth,
                        ..
                    }
                ),
                "{err}"
            ),
        }
    }
}

/// The read-back check ignores the caller's input-size limit, which is for
/// reading, not writing.
#[test]
fn read_back_check_ignores_the_input_size_limit() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mtef-writer/fuzz-nested-piles.bin");
    let data = std::fs::read(path).unwrap();
    let lenient = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
    let result = mathema::from_mtef_bytes_with(&data, &lenient).unwrap();
    let compact = result.compact_expr();
    let small = lenient.with_max_input_bytes(Some(100));
    for version in [MtefVersion::V5, MtefVersion::V3] {
        let written = mathema::writer::mtef::MtefWriter::write_bytes(
            compact,
            &small,
            &MtefWriteOptions::new(version),
        );
        match written {
            Ok(bytes) => {
                from_mtef_bytes(&bytes).unwrap();
            },
            Err(err) => assert!(
                matches!(
                    err,
                    mathema::Error::LimitExceeded {
                        kind: mathema::LimitKind::Depth,
                        ..
                    }
                ),
                "{err}"
            ),
        }
    }
}
