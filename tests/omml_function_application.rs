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

/// A large operator with no body keeps an empty `m:e`, as before: only a body
/// that writes nothing with something after it is an empty box.
#[test]
fn large_operator_bodies_are_as_written() {
    let nary = |chr: &str, hide: bool, sub: &str, sup: &str, body: &str| {
        let pr = if hide {
            r#"<m:subHide m:val="1"/><m:supHide m:val="1"/>"#
        } else {
            ""
        };
        format!(
            r#"<m:nary><m:naryPr><m:chr m:val="{chr}"/>{pr}</m:naryPr><m:sub>{sub}</m:sub><m:sup>{sup}</m:sup><m:e>{body}</m:e></m:nary>"#
        )
    };
    let r = |t: &str| format!("<m:r><m:t>{t}</m:t></m:r>");
    let int = nary("∫", true, "", "", "");
    for (latex, omml, back) in [
        (r"\int", int.clone(), r"\int"),
        (
            r"\int_0^1",
            nary("∫", false, &r("0"), &r("1"), ""),
            r"\int_{0}^{1}",
        ),
        (
            r"\sum_{i=0}^n",
            nary(
                "∑",
                false,
                &format!("{}{}{}", r("i"), r("="), r("0")),
                &r("n"),
                "",
            ),
            r"\sum_{i= 0}^n",
        ),
        (r"x\int", format!("{}{int}", r("x")), r"x\int"),
        (r"\int x", nary("∫", true, "", "", &r("x")), r"\int x"),
        (r"\prod", nary("∏", true, "", "", ""), r"\prod"),
        (
            r"\int\mbox{}b",
            format!(
                "{}{}",
                nary("∫", true, "", "", "<m:box><m:e></m:e></m:box>"),
                r("b")
            ),
            r"\int{}b",
        ),
        // No body, with something after the operator.
        (
            r"\int\\x",
            format!(
                "{}{}",
                nary("∫", true, "", "", "<m:box><m:e></m:e></m:box>"),
                r("x")
            ),
            r"\int{}x",
        ),
        // The reader looks for the body through a leading script's base.
        (
            r"{}^{n}\int\mbox{}x",
            format!(
                "<m:sPre><m:sub></m:sub><m:sup>{}</m:sup><m:e>{}</m:e></m:sPre>{}",
                r("n"),
                nary("∫", true, "", "", "<m:box><m:e></m:e></m:box>"),
                r("x")
            ),
            r"{}^{n}\int{}x",
        ),
    ] {
        let written = convert(latex, Format::LaTeX, Format::Omml).unwrap();
        let body = written
            .strip_prefix(
                r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">"#,
            )
            .and_then(|w| w.strip_suffix("</m:oMath>"))
            .unwrap();
        assert_eq!(body, omml, "{latex}");
        assert_eq!(
            convert(&written, Format::Omml, Format::LaTeX).unwrap(),
            back,
            "{latex}"
        );
    }
}

/// What a container holds is alone in it: U+2061 at the end of a matrix cell
/// or a fence part is a run after its name, at the start a run, whatever is
/// beside the matrix or the fence.
#[test]
fn containers_hold_their_applications_alone() {
    for (source, inside) in [
        (
            "x\\begin{matrix}a\u{2061}\\end{matrix}y",
            "<m:e><m:r><m:t>a</m:t></m:r><m:r><m:t>\u{2061}</m:t></m:r></m:e>",
        ),
        (
            "x\\begin{matrix}\u{2061}a\\end{matrix}y",
            "<m:e><m:r><m:t>\u{2061}</m:t></m:r><m:r><m:t>a</m:t></m:r></m:e>",
        ),
        (
            "x\\left(a\u{2061}\\right)y",
            "<m:e><m:r><m:t>a</m:t></m:r><m:r><m:t>\u{2061}</m:t></m:r></m:e>",
        ),
        (
            "x\\left(\u{2061}a\\right)y",
            "<m:e><m:r><m:t>\u{2061}</m:t></m:r><m:r><m:t>a</m:t></m:r></m:e>",
        ),
        (
            "x\\sqrt{a\u{2061}}y",
            "<m:e><m:r><m:t>a</m:t></m:r><m:r><m:t>\u{2061}</m:t></m:r></m:e>",
        ),
        (
            "x\\left(a\u{2061}\\middle|\u{2061}b\\right)y",
            "<m:e><m:r><m:t>a</m:t></m:r><m:r><m:t>\u{2061}</m:t></m:r></m:e><m:e><m:r><m:t>\u{2061}</m:t></m:r><m:r><m:t>b</m:t></m:r></m:e>",
        ),
    ] {
        let omml = convert(source, Format::LaTeX, Format::Omml).unwrap();
        assert!(
            omml.contains(inside) && !omml.contains("m:func"),
            "{source}: {omml}"
        );
        // OMML keeps no environment name.
        let direct = convert(source, Format::LaTeX, Format::MathML)
            .unwrap()
            .replace(r#" data-mathema-array-environment="matrix""#, "");
        assert_eq!(via_omml(source, Format::LaTeX), direct, "{source}");
    }
}

/// An application that U+2061 follows is the name of the next, as the reader
/// reads an `m:func` before a U+2061 run, and a style switch is passed over.
#[test]
fn chained_applications_nest() {
    let func = |name: &str, arg: &str| {
        format!("<m:func><m:fName>{name}</m:fName><m:e>{arg}</m:e></m:func>")
    };
    let r = |t: &str| format!("<m:r><m:t>{t}</m:t></m:r>");
    for (source, omml) in [
        (
            "f\u{2061}g\u{2061}x",
            func(&func(&r("f"), &r("g")), &r("x")),
        ),
        (
            // The switch's group is one argument.
            "f\u{2061}\\displaystyle g\u{2061}x",
            func(&r("f"), &func(&r("g"), &r("x"))),
        ),
        (
            "f\u{2061}g\u{2061}",
            format!("{}{}", func(&r("f"), &r("g")), r("\u{2061}")),
        ),
    ] {
        let written = convert(source, Format::LaTeX, Format::Omml).unwrap();
        assert!(
            written.ends_with(&format!(">{omml}</m:oMath>")),
            "{source}: {written}"
        );
        assert_eq!(
            convert(&written, Format::Omml, Format::Omml).unwrap(),
            written,
            "{source}"
        );
    }
    for source in [
        "f\u{2061}\\overbrace{x}\u{2061}{}^{n}\\sin\u{2061}",
        "\\}\u{2061}\\mathrel{f}\u{2061}\u{2061}\u{2061}\u{2061}",
    ] {
        let written = convert(source, Format::LaTeX, Format::Omml).unwrap();
        assert_eq!(
            convert(&written, Format::Omml, Format::Omml).unwrap(),
            written,
            "{source}"
        );
    }
}

/// U+2061 that starts a group written in the list it is in, after something,
/// has an empty box for its name: a run of it would apply the node before
/// the group. Ending its container it is a run.
#[test]
fn application_after_a_group_edge() {
    for (source, omml) in [
        (
            "<math><mi>a</mi><mstyle displaystyle=\"true\"><mo>\u{2061}</mo><mi>x</mi></mstyle></math>",
            "<m:r><m:t>a</m:t></m:r><m:func><m:fName><m:box><m:e></m:e></m:box></m:fName><m:e><m:r><m:t>x</m:t></m:r></m:e></m:func>",
        ),
        (
            "<math><mi>a</mi><mstyle displaystyle=\"true\"><mo>\u{2061}</mo></mstyle></math>",
            "<m:r><m:t>a</m:t></m:r><m:r><m:t>\u{2061}</m:t></m:r>",
        ),
    ] {
        let written = convert(source, Format::MathML, Format::Omml).unwrap();
        assert!(
            written.ends_with(&format!(">{omml}</m:oMath>")),
            "{source}: {written}"
        );
        assert_eq!(
            convert(&written, Format::Omml, Format::Omml).unwrap(),
            written,
            "{source}"
        );
    }
}

/// A style switch is no atom: the node before it is the name, as in MathML,
/// and no empty box stands for it.
#[test]
fn style_switch_is_no_name() {
    for (source, omml) in [
        (
            "a\\bf\u{2061}",
            r#"<m:r><m:t>a</m:t></m:r><m:r><m:rPr><m:sty m:val="b"/></m:rPr><m:t>⁡</m:t></m:r>"#,
        ),
        (
            "\\displaystyle\u{2061}x",
            "<m:r><m:t>⁡</m:t></m:r><m:r><m:t>x</m:t></m:r>",
        ),
    ] {
        let written = convert(source, Format::LaTeX, Format::Omml).unwrap();
        assert!(
            written.contains(omml) && !written.contains("m:box"),
            "{source}: {written}"
        );
    }
}
