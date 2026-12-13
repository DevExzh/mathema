//! Functions whose name is an n-ary operator without a body, as Word and
//! other tools write them (`<m:fName><m:nary>…<m:e/></m:nary></m:fName>`):
//! the operator keeps an empty body, U+2061 stays between the name and the
//! argument, and the argument stays the function's, on every route.

use mathema::reader::omml::OmmlReader;
use mathema::writer::omml::OmmlWriter;
use mathema::{Config, Format, OmmlOptions, convert};

#[path = "support/omml_schema.rs"]
#[allow(dead_code)]
mod omml_schema;
use omml_schema::check_schema;

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/omml/nary_function_names.omml"
);
const NS: &str = r#"xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math""#;
/// What the writer writes for the empty body, `{}`.
const EMPTY_BODY: &str = "<m:e><m:box><m:e></m:e></m:box></m:e></m:nary></m:fName>";
const APPLY: &str = "<mo>\u{2061}</mo>";

/// The equations of the fixture, each a document of its own, and how many
/// functions each holds.
fn equations() -> Vec<(String, usize)> {
    let source = std::fs::read_to_string(FIXTURE).unwrap();
    let mut out = Vec::new();
    let mut rest = source.as_str();
    while let Some(start) = rest.find("<m:oMath>") {
        let end = rest[start..].find("</m:oMath>").unwrap() + start + "</m:oMath>".len();
        let equation = &rest[start..end];
        let functions = equation.matches("<m:func>").count();
        out.push((
            equation.replacen("<m:oMath>", &format!("<m:oMath {NS}>"), 1),
            functions,
        ));
        rest = &rest[end..];
    }
    assert_eq!(out.len(), 3);
    out
}

/// One trip `from` → `via` → `from`, which must succeed.
fn trip(input: &str, from: Format, via: Format) -> String {
    let there = convert(input, from, via).unwrap();
    convert(&there, via, from).unwrap()
}

#[test]
fn paragraph_round_trips_with_its_functions() {
    let config = Config::default();
    let source = std::fs::read_to_string(FIXTURE).unwrap();
    let first = OmmlReader::parse_paragraph(&source, &config).unwrap();
    let options = OmmlOptions::default();
    let (out1, _) = OmmlWriter::write_paragraph(&first, &config, &options).unwrap();
    check_schema(&out1);
    let second = OmmlReader::parse_paragraph(&out1, &config).unwrap();
    let nodes = |p: &mathema::OmmlParagraph| {
        p.equations
            .iter()
            .map(|e| e.to_math_expr().unwrap().into_nodes())
            .collect::<Vec<_>>()
    };
    assert_eq!(nodes(&first), nodes(&second), "{out1}");
    let (out2, _) = OmmlWriter::write_paragraph(&second, &config, &options).unwrap();
    assert_eq!(out1, out2);
    assert_eq!(out1.matches("<m:func>").count(), 4, "{out1}");
    assert_eq!(out1.matches(EMPTY_BODY).count(), 4, "{out1}");
    assert!(!out1.contains("<m:t>\u{2061}</m:t>"), "{out1}");
}

#[test]
fn omml_to_omml_keeps_name_and_argument() {
    for (input, functions) in equations() {
        let once = convert(&input, Format::Omml, Format::Omml).unwrap();
        check_schema(&once);
        assert_eq!(once.matches("<m:func>").count(), functions, "{once}");
        assert_eq!(once.matches(EMPTY_BODY).count(), functions, "{once}");
        assert!(!once.contains("<m:t>\u{2061}</m:t>"), "{once}");
        assert_eq!(convert(&once, Format::Omml, Format::Omml).unwrap(), once);
    }
}

#[test]
fn mathml_keeps_the_application_after_the_empty_body() {
    for (input, functions) in equations() {
        let mathml = convert(&input, Format::Omml, Format::MathML).unwrap();
        let applied = format!(r#"<mrow data-mjx-texclass="ORD"></mrow>{APPLY}"#);
        assert_eq!(mathml.matches(&applied).count(), functions, "{mathml}");
        assert_eq!(mathml.matches(APPLY).count(), functions, "{mathml}");
    }
}

/// OMML → LaTeX → OMML and OMML → MathML → OMML settle after one trip.
#[test]
fn cross_format_round_trips_are_stable() {
    for (input, _) in equations() {
        for via in [Format::LaTeX, Format::MathML] {
            let once = trip(&input, Format::Omml, via);
            check_schema(&once);
            let twice = trip(&once, Format::Omml, via);
            assert_eq!(once, twice, "{via:?}: {input}");
        }
    }
}

/// An operator with scripts written as MathML is read back as the operator,
/// so the function survives OMML → MathML → OMML whole.
#[test]
fn scripted_operator_names_survive_mathml() {
    let (input, functions) = &equations()[0];
    let back = trip(input, Format::Omml, Format::MathML);
    assert_eq!(back.matches("<m:func>").count(), *functions, "{back}");
    assert_eq!(back.matches(EMPTY_BODY).count(), *functions, "{back}");
}

#[test]
fn application_follows_the_sum_on_both_routes() {
    let latex = "\\sum\u{2061}x";
    let mathml = convert(latex, Format::LaTeX, Format::MathML).unwrap();
    let direct = convert(latex, Format::LaTeX, Format::Omml).unwrap();
    let via_mathml = convert(&mathml, Format::MathML, Format::Omml).unwrap();
    assert_eq!(direct, via_mathml);
    assert!(direct.contains(r#"<m:func><m:fName><m:nary><m:naryPr><m:chr m:val="∑"/>"#));
    assert!(direct.contains(&format!(
        "{EMPTY_BODY}<m:e><m:r><m:t>x</m:t></m:r></m:e></m:func>"
    )));
    assert_eq!(
        convert(&via_mathml, Format::Omml, Format::LaTeX).unwrap(),
        r"\sum{}{}x"
    );
    assert_eq!(
        convert(&direct, Format::Omml, Format::Omml).unwrap(),
        direct
    );
}

#[test]
fn a_large_operator_body_does_not_take_the_application() {
    let input = format!(
        r#"<m:oMath {NS}><m:func><m:fName><m:nary><m:naryPr><m:chr m:val="∑"/></m:naryPr><m:e><m:r><m:t>∫</m:t></m:r></m:e></m:nary></m:fName><m:e><m:r><m:t>x</m:t></m:r><m:r><m:t>y</m:t></m:r></m:e></m:func></m:oMath>"#
    );
    let mathml = convert(&input, Format::Omml, Format::MathML).unwrap();
    assert!(
        mathml.contains(&format!(
            "<mo>∑</mo><mo>∫</mo>{APPLY}<mrow><mi>x</mi><mi>y</mi></mrow>"
        )),
        "{mathml}"
    );
    let once = convert(&input, Format::Omml, Format::Omml).unwrap();
    assert!(
        once.contains("<m:e><m:r><m:t>∫</m:t></m:r></m:e></m:nary></m:fName>"),
        "{once}"
    );
    assert_eq!(convert(&once, Format::Omml, Format::Omml).unwrap(), once);
}

#[test]
fn compound_nary_names_settle_in_one_pass() {
    let input = include_str!("fixtures/omml/nary_function_name_55803174.omml");
    let mathml = convert(input, Format::Omml, Format::MathML).unwrap();
    // Each of the five functions keeps its U+2061, and the n-ary nested in
    // the last name keeps its empty body before it.
    assert_eq!(input.matches("<m:func>").count(), 5);
    assert_eq!(mathml.matches(APPLY).count(), 5, "{mathml}");
    assert!(
        mathml.contains(&format!(
            concat!(
                r#"<mo>∐</mo><msup><mo movablelimits="false">∑</mo>"#,
                r#"<mrow><mo>=</mo><mo>∑</mo></mrow></msup>"#,
                r#"<mrow data-mjx-texclass="ORD"></mrow>{}"#,
            ),
            APPLY
        )),
        "{mathml}"
    );
    let once = convert(input, Format::Omml, Format::Omml).unwrap();
    check_schema(&once);
    assert_eq!(
        convert(&once, Format::Omml, Format::MathML).unwrap(),
        mathml
    );
    assert_eq!(convert(&once, Format::Omml, Format::Omml).unwrap(), once);
}

/// A name of several nodes is a row, where the reader gives the n-ary at
/// its end no body: it is written back as it was, its `m:e` empty.
#[test]
fn an_operator_ending_a_longer_name_keeps_its_empty_body() {
    let input = format!(
        r#"<m:oMath {NS}><m:func><m:fName><m:r><m:t>a</m:t></m:r><m:nary><m:naryPr><m:chr m:val="∑"/></m:naryPr><m:sub/><m:sup/><m:e/></m:nary></m:fName><m:e><m:r><m:t>x</m:t></m:r></m:e></m:func></m:oMath>"#
    );
    let once = convert(&input, Format::Omml, Format::Omml).unwrap();
    assert_eq!(
        once,
        format!(
            r#"<m:oMath {NS}><m:func><m:fName><m:r><m:t>a</m:t></m:r><m:nary><m:naryPr><m:chr m:val="∑"/></m:naryPr><m:sub></m:sub><m:sup></m:sup><m:e></m:e></m:nary></m:fName><m:e><m:r><m:t>x</m:t></m:r></m:e></m:func></m:oMath>"#
        )
    );
    assert_eq!(convert(&once, Format::Omml, Format::Omml).unwrap(), once);
    assert_eq!(
        convert(&once, Format::Omml, Format::MathML).unwrap(),
        convert(&input, Format::Omml, Format::MathML).unwrap()
    );
}

/// U+2061 after an operator chain is written `{}`, the body of the last
/// operator, which keeps its class (`{\int}` would be an ordinary atom).
#[test]
fn an_operator_chain_before_the_application_is_written_bare() {
    for (latex, written) in [
        ("\\sum\\int\u{2061}x", r"\sum \int{}x"),
        ("\\sum_a\\int\\oint^b\u{2061}x", r"\sum_a \int \oint^b{}x"),
    ] {
        let out = convert(latex, Format::LaTeX, Format::LaTeX).unwrap();
        assert_eq!(out, written);
        assert_eq!(convert(&out, Format::LaTeX, Format::LaTeX).unwrap(), out);
    }
}
