//! U+2061 FUNCTION APPLICATION through OMML: what is applied, and to what,
//! is the same after LaTeX or MathML → OMML → MathML. OMML writes an
//! application as `m:func`; one whose name writes nothing has an empty box
//! for its name, and one with no argument stays a run.

use mathema::{Format, convert};

fn via_omml(input: &str, from: Format) -> String {
    let omml = convert(input, from, Format::Omml).unwrap();
    // OMML read and written again is the same.
    let again = convert(&omml, Format::Omml, Format::Omml).unwrap();
    assert_eq!(again, omml, "{input:?}");
    convert(&omml, Format::Omml, Format::MathML).unwrap()
}

/// Applications OMML holds as they are.
#[test]
fn applications_keep_their_meaning() {
    for source in [
        // The fuzz repro: a relation applied to punctuation.
        ">\u{2061};",
        ">\u{2061}x",
        "(\u{2061}x",
        "\\left(x\\right)\u{2061}x",
        "f\u{2061}x",
        "\\sin\u{2061}x",
        "x^2\u{2061}x",
        // At the start, at the end, doubled.
        "\u{2061}x",
        "a\u{2061}",
        ">\u{2061}",
        "\\sin\u{2061}",
        "\\sin^2\u{2061}",
        "x^2\u{2061}",
        "\u{2061}\u{2061}",
        "f\u{2061}\u{2061}x",
        "a\u{2061}\u{2061}(x)",
    ] {
        let direct = convert(source, Format::LaTeX, Format::MathML).unwrap();
        assert_eq!(via_omml(source, Format::LaTeX), direct, "{source:?}");
    }
}

/// An application whose name OMML cannot hold (`\\`, `\text{}`, `\!`) has
/// an empty name: the node before it does not become its name.
#[test]
fn nameless_application_takes_no_neighbour() {
    let empty_name = r#"<mrow data-mjx-texclass="ORD"></mrow><mo>⁡</mo>"#;
    for (source, from, before) in [
        ("a\\\\\u{2061}x", Format::LaTeX, "<mi>a</mi>"),
        ("a\\text{}\u{2061}x", Format::LaTeX, "<mi>a</mi>"),
        ("a\\!\u{2061}x", Format::LaTeX, "<mi>a</mi>"),
        (">\\mbox{}\u{2061};", Format::LaTeX, "<mo>&gt;</mo>"),
        ("a\\\\\u{2061}", Format::LaTeX, "<mi>a</mi>"),
        (
            r#"<math><mo>&gt;</mo><mspace linebreak="newline"/><mo>&#x2061;</mo><mo>;</mo></math>"#,
            Format::MathML,
            "<mo>&gt;</mo>",
        ),
        (
            "<math><mi>a</mi><mtext></mtext><mo>&#x2061;</mo><mi>x</mi></math>",
            Format::MathML,
            "<mi>a</mi>",
        ),
    ] {
        let mathml = via_omml(source, from);
        assert!(
            mathml.contains(before) && mathml.contains(empty_name),
            "{source:?}: {mathml}"
        );
        assert!(
            !mathml.contains(&format!("{before}<mo>⁡</mo>")),
            "{source:?}: {mathml}"
        );
    }
}

/// Third-party OMML: a function with an empty or missing name, which Word
/// shows with a placeholder for it.
#[test]
fn empty_name_in_omml_takes_no_neighbour() {
    let ns = r#"xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math""#;
    for name in [
        "<m:fName/>",
        "<m:fName><m:r><m:t></m:t></m:r></m:fName>",
        "",
    ] {
        let input = format!(
            "<m:oMath {ns}><m:r><m:t>&gt;</m:t></m:r><m:func>{name}<m:e><m:r><m:t>;</m:t></m:r></m:e></m:func></m:oMath>"
        );
        let mathml = convert(&input, Format::Omml, Format::MathML).unwrap();
        assert!(
            mathml.contains(r#"<mrow data-mjx-texclass="ORD"></mrow><mo>⁡</mo><mo>;</mo>"#)
                && !mathml.contains("<mo>&gt;</mo><mo>⁡</mo>"),
            "{name}: {mathml}"
        );
        let omml = convert(&input, Format::Omml, Format::Omml).unwrap();
        assert_eq!(via_omml(&omml, Format::Omml), mathml, "{name}");
    }
}

/// An argument OMML cannot hold is an empty box: the node after it does not
/// become the argument.
#[test]
fn empty_argument_takes_no_neighbour() {
    for (source, after) in [
        ("a\u{2061}\\text{}b", "<mi>b</mi>"),
        ("\\cos\u{2061}\\mbox{}\\sum", "<mo>∑</mo>"),
    ] {
        let mathml = via_omml(source, Format::LaTeX);
        assert!(
            mathml.contains(r#"<mo>⁡</mo><mrow data-mjx-texclass="ORD"></mrow>"#)
                && mathml.contains(after)
                && !mathml.contains(&format!("<mo>⁡</mo>{after}")),
            "{source:?}: {mathml}"
        );
    }
}
