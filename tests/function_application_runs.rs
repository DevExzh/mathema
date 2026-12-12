//! The name of a function and its argument, on either side of U+2061
//! FUNCTION APPLICATION, take in no text or number beside them. Normalization
//! joins neighbouring texts and numbers, but the AST holds an application flat,
//! `[name, U+2061, argument]`, so it once made `\SS\I⁡d` the application of
//! `\SS\I`. In MathML `<mi>S</mi><mi>I</mi><mo>⁡</mo>` applies `I`, as
//! `<mtext>ab</mtext><mtext>cd</mtext><mo>⁡</mo>` applies `cd`.

use mathema::{Config, Format, MathExpr, convert, from_latex, from_mathml, from_omml, write_expr};

const MATH: &str = r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">"#;

/// What is inside `<math>`.
fn body(mathml: &str) -> &str {
    mathml
        .strip_prefix(MATH)
        .and_then(|rest| rest.strip_suffix("</math>"))
        .unwrap_or_else(|| panic!("{mathml}"))
}

/// LaTeX as MathML, by `convert()`, by the builder and by the raw route
/// (the heap tree normalized and written), which agree.
fn latex_to_mathml(source: &str) -> String {
    let converted = convert(source, Format::LaTeX, Format::MathML).unwrap();
    let read = from_latex(source).unwrap();
    assert_eq!(read.to_mathml().unwrap(), converted, "builder: {source:?}");
    let mut heap: MathExpr = read.expr();
    mathema::ast::normalize::normalize_expr(&mut heap).unwrap();
    let raw = write_expr(&heap, Format::MathML, &Config::default()).unwrap();
    assert_eq!(raw, converted, "raw: {source:?}");
    body(&converted).to_owned()
}

const A: &str = "<mo>\u{2061}</mo>";

#[test]
fn latex_names_and_arguments_take_no_neighbour() {
    let x = "<mi>x</mi>";
    for (source, expected) in [
        // The fuzz repro, minimized.
        (
            "I\u{2061}\\to\u{2061}\\SS\\I\u{2061}d",
            format!(
                "<mi>I</mi>{A}<mo>→</mo>{A}<merror><mtext>\\SS</mtext></merror>\
                 <merror><mtext>\\I</mtext></merror>{A}<mi>d</mi>"
            ),
        ),
        // Text or a number before a name.
        (
            "\\text{ab}\\text{cd}\u{2061}x",
            format!("<mtext>ab</mtext><mtext>cd</mtext>{A}{x}"),
        ),
        (
            "\\text{a}\\text{b}\\text{c}\u{2061}x",
            format!("<mtext>ab</mtext><mtext>c</mtext>{A}{x}"),
        ),
        // TeX reads digits parted by spaces as one number, and so does
        // the reader beside U+2061: `12 3` is the name `123`, also before a
        // group U+2061 opens. A real space parts them, and so do two decimal
        // points and a script on the next digits.
        ("12 3\u{2061}x", format!("<mn>123</mn>{A}{x}")),
        ("1 2{\u{2061}x}", format!("<mn>12</mn>{A}{x}")),
        (
            "f\u{2061}2 3^n",
            format!("<mi>f</mi>{A}<mn>2</mn><msup><mn>3</mn><mi>n</mi></msup>"),
        ),
        ("1.5\n2\u{2061}x", format!("<mn>1.52</mn>{A}{x}")),
        (
            "12\\,3\u{2061}x",
            format!("<mn>12</mn><mspace width=\"0.16666666666666666em\"/><mn>3</mn>{A}{x}"),
        ),
        (
            "1.5 2.5\u{2061}x",
            format!("<mn>1.5</mn><mn>2.5</mn>{A}{x}"),
        ),
        // Text or a number after an argument.
        (
            "f\u{2061}\\text{a}\\text{b}",
            format!("<mi>f</mi>{A}<mtext>a</mtext><mtext>b</mtext>"),
        ),
        ("f\u{2061}2 3", format!("<mi>f</mi>{A}<mn>23</mn>")),
        (
            "f\u{2061}2{}3",
            format!("<mi>f</mi>{A}<mn>2</mn><mrow data-mjx-texclass=\"ORD\"></mrow><mn>3</mn>"),
        ),
        ("f\u{2061}23", format!("<mi>f</mi>{A}<mn>23</mn>")),
        // A chain: the middle node is an argument and a name.
        (
            "f\u{2061}\\text{a}\\text{b}\u{2061}x",
            format!("<mi>f</mi>{A}<mtext>a</mtext><mtext>b</mtext>{A}{x}"),
        ),
        (
            "1 2\u{2061}3 4\u{2061}5 6",
            format!("<mn>12</mn>{A}<mn>34</mn>{A}<mn>56</mn>"),
        ),
        // An empty text is a name of its own.
        (
            "\\textrm{z}\\text{}\u{2061}=",
            format!("<mtext>z</mtext><mtext></mtext>{A}<mo>=</mo>"),
        ),
        // A script on nothing leads the text before the name, not both.
        (
            "{}^2\\text{a}\\text{b}\u{2061}x",
            format!(
                "<mmultiscripts><mtext>a</mtext><mprescripts/><none/><mn>2</mn></mmultiscripts>\
                 <mtext>b</mtext>{A}{x}"
            ),
        ),
        // Away from an application, runs join as before.
        (
            "f\u{2061}x\\text{a}\\text{b}",
            format!("<mi>f</mi>{A}{x}<mtext>ab</mtext>"),
        ),
        ("12 3x", format!("<mn>123</mn>{x}")),
    ] {
        assert_eq!(latex_to_mathml(source), expected, "{source:?}");
    }
}

/// LaTeX has no function application: U+2061 is written `{}`, which reads
/// back as an empty atom. The parts of an application join their neighbours
/// there, as they would without it, so that the LaTeX written converts to
/// itself; TeX sets `\text{abcd}` as it does `\text{ab}\text{cd}`, and the
/// digits of `123` as those of `12 3`. A name the LaTeX marks as one stays
/// one: `\operatorname`, which KaTeX applies too.
#[test]
fn latex_written_reads_back_as_written() {
    for (source, expected) in [
        ("\\text{ab}\\text{cd}\u{2061}x", r"\text{abcd}{}x"),
        ("f\u{2061}\\text{a}\\text{b}", r"f{}\text{ab}"),
        ("12 3\u{2061}x", "123{}x"),
        (
            "\\mathrm{ab}\\mathrm{cd}\u{2061}x",
            r"\mathrm{ab}\mathrm{cd}{}x",
        ),
        (
            "\\operatorname{ab}\\operatorname{cd}\u{2061}x",
            r"\operatorname{ab}\operatorname{cd}{}x",
        ),
        // A fuzz input: an argument that is a text of U+2061 itself.
        (
            "\\int..\u{2061}\\mbox\n\u{2061}\\mbox\n0",
            "\\int ..{}\\text{\u{2061}0}",
        ),
    ] {
        let written = convert(source, Format::LaTeX, Format::LaTeX).unwrap();
        assert_eq!(written, expected, "{source:?}");
        assert_eq!(
            convert(&written, Format::LaTeX, Format::LaTeX).unwrap(),
            written,
            "{source:?}"
        );
    }
    for (source, expected) in [
        ("<mtext>ab</mtext><mtext>cd</mtext>", r"\text{abcd}{}x"),
        ("<mi>S</mi><mi>I</mi>", "SI{}x"),
        (
            r#"<mi mathvariant="normal">S</mi><mi mathvariant="normal">I</mi>"#,
            r"\mathrm{S}\operatorname{I}{}x",
        ),
        ("<mi>ab</mi><mi>cd</mi>", r"ab\operatorname{cd}{}x"),
    ] {
        let source = format!("<math>{source}<mo>&#x2061;</mo><mi>x</mi></math>");
        let written = convert(&source, Format::MathML, Format::LaTeX).unwrap();
        assert_eq!(written, expected, "{source}");
        assert_eq!(
            convert(&written, Format::LaTeX, Format::LaTeX).unwrap(),
            written,
            "{source}"
        );
    }
}

#[test]
fn mathml_names_and_arguments_take_no_neighbour() {
    for source in [
        "<mtext>ab</mtext><mtext>cd</mtext><mo>\u{2061}</mo><mi>x</mi>",
        "<mn>12</mn><mn>3</mn><mo>\u{2061}</mo><mi>x</mi>",
        "<mi>f</mi><mo>\u{2061}</mo><mn>2</mn><mn>3</mn>",
        "<mi>f</mi><mo>\u{2061}</mo><mtext>a</mtext><mtext>b</mtext>",
        "<mi>S</mi><mi>I</mi><mo>\u{2061}</mo><mi>x</mi>",
    ] {
        let mathml = format!("<math>{source}</math>");
        let read = from_mathml(&mathml).unwrap();
        let written = read.to_mathml().unwrap();
        assert_eq!(body(&written), source, "{source}");
        assert_eq!(
            convert(&mathml, Format::MathML, Format::MathML).unwrap(),
            written
        );
        // Through OMML and back.
        let omml = convert(&mathml, Format::MathML, Format::Omml).unwrap();
        let back = convert(&omml, Format::Omml, Format::MathML).unwrap();
        assert_eq!(
            body(&back).replace("<mrow>", "").replace("</mrow>", ""),
            source,
            "{omml}"
        );
    }
}

/// OMML from elsewhere: a run before `m:func` is no part of its `m:fName`,
/// and one after it no part of its `m:e`.
#[test]
fn omml_names_and_arguments_take_no_neighbour() {
    let r = |text: &str| format!("<m:r><m:t>{text}</m:t></m:r>");
    let nor = |text: &str| format!("<m:r><m:rPr><m:nor/></m:rPr><m:t>{text}</m:t></m:r>");
    let func = |name: &str, argument: &str| {
        format!("<m:func><m:fName>{name}</m:fName><m:e>{argument}</m:e></m:func>")
    };
    for (content, expected) in [
        (
            nor("ab") + &func(&nor("cd"), &r("x")),
            format!("<mtext>ab</mtext><mtext>cd</mtext>{A}<mi>x</mi>"),
        ),
        (
            r("12") + &func(&r("3"), &r("x")),
            format!("<mn>12</mn><mn>3</mn>{A}<mi>x</mi>"),
        ),
        (
            func(&r("f"), &r("2")) + &r("3"),
            format!("<mi>f</mi>{A}<mn>2</mn><mn>3</mn>"),
        ),
        (
            func(&r("f"), &nor("a")) + &nor("b"),
            format!("<mi>f</mi>{A}<mtext>a</mtext><mtext>b</mtext>"),
        ),
    ] {
        let omml = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{content}</m:oMath>"#
        );
        let mathml = from_omml(&omml).unwrap().to_mathml().unwrap();
        assert_eq!(body(&mathml), expected, "{omml}");
        assert_eq!(
            convert(&omml, Format::Omml, Format::MathML).unwrap(),
            mathml
        );
        // OMML written again holds the same.
        let again = convert(&omml, Format::Omml, Format::Omml).unwrap();
        assert_eq!(
            convert(&again, Format::Omml, Format::MathML).unwrap(),
            mathml,
            "{again}"
        );
    }
}
