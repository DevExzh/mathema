use mathema::ast::TypeSize;
use mathema::writer::Writer;
use mathema::{Config, MathNode, MtefVersion, MtefWriteOptions, from_mathml, from_mtef_bytes};

#[path = "support/typesetting.rs"]
mod typesetting;
use typesetting::{
    every_route_agrees, id, logical, points, sized, strip, wml, written_as_if_unsized,
};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/mtef/{name}.bin",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(path).unwrap()
}

#[test]
fn a_logical_size_is_used_only_while_it_matches_the_drawn_one() {
    let expr = from_mtef_bytes(&fixture("govdocs-v5-size-delta")).unwrap();
    let mathml = expr.to_mathml().unwrap();
    assert!(mathml.contains(r#"mathsize="10pt""#), "{mathml}");
    assert_eq!(
        from_mathml(&mathml).unwrap().expr().nodes,
        expr.expr().nodes
    );
    let edited = mathml.replace(r#"mathsize="10pt""#, r#"mathsize="20pt""#);
    assert_eq!(
        from_mathml(&edited).unwrap().expr().nodes,
        [sized(points(20, 1), id("H"))]
    );
}

/// What the preview pictures of the `govdocs-*` equations show is in the
/// README; `synthetic-v3-size-typesize` is built with the same records.
#[test]
fn mtef_sizes_are_those_of_the_preview_pictures() {
    let nodes = |name| from_mtef_bytes(&fixture(name)).unwrap().expr().into_nodes();
    assert_eq!(
        nodes("govdocs-v5-size-points"),
        [sized(points(12, 1), id("r"))]
    );
    assert!(matches!(
        &nodes("govdocs-v3-size-points")[..],
        [MathNode::Attributed { attrs, .. }] if *attrs == points(9, 1)
    ));
    assert_eq!(
        nodes("govdocs-v5-size-typesize"),
        [sized(logical(TypeSize::Sub2), id("o"))]
    );
    assert_eq!(
        nodes("synthetic-v3-size-typesize")[1],
        sized(logical(TypeSize::Sub), MathNode::Number("12".into()))
    );
}

#[test]
fn mtef_sizes_survive_every_format_that_has_them() {
    for name in [
        "govdocs-v3-size-points",
        "govdocs-v5-size-points",
        "govdocs-v5-size-delta",
        "synthetic-v3-size-typesize",
        "govdocs-v5-size-typesize",
    ] {
        let read = from_mtef_bytes(&fixture(name)).unwrap();
        for version in [MtefVersion::V3, MtefVersion::V5] {
            let bytes = read.to_mtef_bytes(&MtefWriteOptions::new(version)).unwrap();
            let again = from_mtef_bytes(&bytes).unwrap();
            assert_eq!(again.expr().nodes, read.expr().nodes, "{name} {version:?}");
        }
        let again = from_mathml(&read.to_mathml().unwrap()).unwrap();
        assert_eq!(again.expr().nodes, read.expr().nodes, "{name}");
    }
}

#[test]
fn nested_sizes_settle_after_one_rewrite() {
    let dir = format!("{}/tests/fixtures/mtef-sizes", env!("CARGO_MANIFEST_DIR"));
    let config = Config::default().with_strictness(mathema::Strictness::Lenient);
    let mut tried = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "bin") {
            continue;
        }
        let read = mathema::from_mtef_bytes_with(&std::fs::read(&path).unwrap(), &config).unwrap();
        for version in [MtefVersion::V3, MtefVersion::V5] {
            let options = MtefWriteOptions::new(version);
            let one = from_mtef_bytes(&read.to_mtef_bytes(&options).unwrap()).unwrap();
            let bytes = one.to_mtef_bytes(&options).unwrap();
            let two = from_mtef_bytes(&bytes).unwrap();
            assert_eq!(
                two.to_mtef_bytes(&options).unwrap(),
                bytes,
                "{path:?} {version:?}"
            );
        }
        tried += 1;
    }
    assert_eq!(tried, 16);
}

#[cfg(feature = "render")]
#[test]
fn mtef_sizes() {
    use typesetting::drawn::{near, sizes};
    // Pictures of real equations draw such digits at 0.58 of the text; the
    // AST's subscript size is TeX's 0.7.
    let read = from_mtef_bytes(&fixture("synthetic-v3-size-typesize")).unwrap();
    near(&sizes(&read, '1'), &[0.7, 0.7]);
}

/// The same through [`mathema::convert`], from each format that has sizes.
#[test]
fn sizes_that_are_not_written_change_nothing() {
    use mathema::reader::{Reader, mathml::MathmlReader, mtef::MtefReader, omml::OmmlReader};
    use mathema::{Format, convert};
    let config = Config::default();
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut inputs = Vec::new();
    for dir in ["mtef", "mtef-sizes"] {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
        for entry in std::fs::read_dir(format!("{root}/{dir}")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "bin")
                && let Ok(read) = from_mtef_bytes(&std::fs::read(&path).unwrap())
                && read.compact_expr().arena.has_attrs()
            {
                written_as_if_unsized(read.compact_expr());
                inputs.push((Format::Mtef, hex(&std::fs::read(&path).unwrap())));
                inputs.push((Format::MathML, read.to_mathml().unwrap()));
                inputs.push((Format::Omml, read.to_omml_with_options(&wml()).unwrap().0));
            }
        }
    }
    for (from, input) in inputs {
        let parsed = match from {
            Format::Mtef => MtefReader::parse_compact(&input, &config),
            Format::MathML => MathmlReader::parse_compact(&input, &config),
            _ => OmmlReader::parse_compact(&input, &config),
        };
        let mut plain = strip(&parsed.unwrap().expr);
        use mathema::writer::{omml::OmmlWriter, unicode_math::UnicodeMathWriter};
        let expected = if from == Format::Mtef {
            // The letters of MTEF are not joined.
            let read = from_mtef_bytes(&hex_bytes(&input)).unwrap();
            (read.to_omml().unwrap(), read.to_unicode_math().unwrap())
        } else {
            mathema::ast::normalize::normalize_compact_expr(&mut plain).unwrap();
            (
                <OmmlWriter as Writer>::write_compact(&plain, &config).unwrap(),
                <UnicodeMathWriter as Writer>::write_compact(&plain, &config).unwrap(),
            )
        };
        assert_eq!(convert(&input, from, Format::Omml).unwrap(), expected.0);
        assert_eq!(
            convert(&input, from, Format::UnicodeMath).unwrap(),
            expected.1
        );
    }
}

fn hex_bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

#[test]
fn heap_and_compact_agree_on_sizes() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let mut read = 0;
    for dir in ["mtef", "mtef-sizes"] {
        for entry in std::fs::read_dir(format!("{root}/{dir}")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "bin")
                && let Ok(result) = from_mtef_bytes(&std::fs::read(&path).unwrap())
                && result.compact_expr().arena.has_attrs()
            {
                read += 1;
                every_route_agrees(result.compact_expr());
            }
        }
    }
    assert!(read >= 6, "{read}");
}
