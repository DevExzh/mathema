//! UnicodeMath that reads back as it was written: classes the notation has no
//! markup for are reported, and rows, n-aryands and scripted bases are
//! written so that the reader finds them again. The writer of heap trees and
//! that of compact trees agree.

use mathema::writer::Writer;
use mathema::writer::unicode_math::UnicodeMathWriter;
use mathema::{Config, Format, from_latex, from_unicode_math};

#[path = "support/unicode_math_roundtrip.rs"]
#[allow(dead_code)]
mod support;

/// The compact and the heap writer agree, and the output reads back as the
/// fuzz target checks it (structure, settling).
fn rereads(input: &str, from: Format) -> String {
    let read = match from {
        Format::LaTeX => from_latex(input),
        _ => from_unicode_math(input),
    }
    .unwrap();
    let unicode = read.to_unicode_math().unwrap();
    let heap = UnicodeMathWriter::write(&read.expr(), &Config::default()).unwrap();
    assert_eq!(heap, unicode, "heap writer");
    if let Some((kind, what)) = support::check(input, from) {
        panic!("{kind}: {input}\n  {what}");
    }
    unicode
}

#[test]
fn rows_n_aryands_and_scripted_bases_read_back() {
    for (input, written) in [
        // A row that starts with a fraction, after a letter.
        ("x〖x/x∑_i〗_", "x x/x∑_i  \"_\""),
        // A script on nothing in an n-aryand leads what follows it there.
        ("∫〖_2|〗", "∫ (_2)|"),
        ("∑〖^n⌉〗", "∑ 〖〖〗^n⌉〗"),
        // A script on a base with leading scripts, as a numerator.
        ("〖_2⟨〗⁻¹¦y", "〖(_2)⟨〗^−1¦y"),
        // An invisible group is TeX's group: around a fraction, the
        // fraction itself.
        ("x〖x/x〗y", "x x/x y"),
        // Around an operator, an ordinary atom, which reads back as one.
        ("x〖+〗y", "x〖+〗y"),
        ("x〖a+〗y", "x〖a+〗y"),
    ] {
        assert_eq!(rereads(input, Format::UnicodeMath), written, "{input}");
        let read = from_unicode_math(input).unwrap();
        let (_, losses) = read.to_unicode_math_with_diagnostics().unwrap();
        assert!(losses.is_empty(), "{input}: {losses:?}");
    }
}

#[test]
fn classes_without_markup_are_reported() {
    // MathML marks `\colon` (PUNCT) and `\lvert`/`\rvert` (OPEN, CLOSE),
    // which UnicodeMath reads as a relation and as symmetric bars.
    for input in [
        r"{:}_{x}",
        r"a{:}b",
        r"\dag x",
        r"a\colon b",
        r"\lvert x\rvert",
    ] {
        let read = from_latex(input).unwrap();
        let (_, losses) = read.to_unicode_math_with_diagnostics().unwrap();
        assert!(
            losses.iter().any(|d| d.message.contains("spacing class")),
            "{input}: {losses:?}"
        );
    }
    // A class the reader gives another kind but MathML spells alike.
    for input in [r"a:b", r"x!", r"|x|", r"\{x\}"] {
        let read = from_latex(input).unwrap();
        let (_, losses) = read.to_unicode_math_with_diagnostics().unwrap();
        // Brackets of fixed size grow in UnicodeMath, which is reported
        // apart (UTN #28 section 3.1).
        assert!(
            losses
                .iter()
                .all(|loss| !loss.message.contains("spacing class")),
            "{input}: {losses:?}"
        );
        rereads(input, Format::LaTeX);
    }
}

/// Groups are arguments however far they close (`x^(…)`, `√(…)`, `∑_(…)`).
#[test]
fn long_arguments_are_arguments() {
    let long = "a+".repeat(200) + "b";
    for latex in [
        format!(r"x^{{{long}}}"),
        format!(r"\sqrt[n]{{{long}}}"),
        format!(r"\sum_{{{long}}}^{{n}} x"),
        format!(r"x_{{{} \iff y}}", r"a \iff b".repeat(40)),
    ] {
        rereads(&latex, Format::LaTeX);
    }
}

/// A leading script before a group, a fence or a matrix is written as one of
/// it, in MathML too: `msup` on nothing before a row would read as a script
/// of the row's first node.
#[test]
fn leading_scripts_lead_the_whole_group_in_mathml() {
    use mathema::writer::mathml::MathmlWriter;
    for input in [
        "^n〖xx〗",
        "^n(xx)",
        "_2■(a&b)",
        "^n〖xx〗y",
        "x_1 ^n〖xx〗",
    ] {
        let read = from_unicode_math(input).unwrap();
        let mathml = read.to_mathml().unwrap();
        assert!(mathml.contains("<mprescripts/>"), "{input}: {mathml}");
        let heap = MathmlWriter::write(&read.expr(), &Config::default()).unwrap();
        let compact = MathmlWriter::write_compact(read.compact_expr(), &Config::default()).unwrap();
        assert_eq!(heap, compact, "{input}");
        assert!(compact.contains("<mprescripts/>"), "{input}: {compact}");
        assert_eq!(
            mathema::from_mathml(&mathml).unwrap().to_mathml().unwrap(),
            mathml,
            "{input}"
        );
        rereads(input, Format::UnicodeMath);
    }
}

#[test]
fn syntax_in_caller_supplied_numbers_is_literal_on_both_paths() {
    use mathema::{
        CompactExpr, MathExpr, MathNode, ast::FractionKind, write_compact_expr, write_expr,
    };
    let config = Config::default();
    let write = |node| {
        let expr = MathExpr::inline(vec![node]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let heap = write_expr(&expr, Format::UnicodeMath, &config).unwrap();
        assert_eq!(
            heap,
            write_compact_expr(&compact, Format::UnicodeMath, &config).unwrap()
        );
        heap
    };
    for (number, escaped) in [
        ("1/2", "1/2"),
        ("1&", "1&amp;"),
        ("1^2", "1^2"),
        ("1_2", "1_2"),
    ] {
        let node = MathNode::Number(number.into());
        let written = write(node.clone());
        assert_eq!(written, format!("\"{number}\""));
        let text = format!("<mtext>{escaped}</mtext>");
        assert!(
            from_unicode_math(&written)
                .unwrap()
                .to_mathml()
                .unwrap()
                .contains(&text)
        );

        // A fraction argument can bypass the list writer on either path.
        let fraction = write(MathNode::fraction(
            FractionKind::Normal,
            node,
            MathNode::Number("3".into()),
        ));
        assert!(fraction.contains(&written), "{fraction}");
    }
    assert_eq!(write(MathNode::Number("1.25".into())), "1.25");
}

/// Heap trees, as normalization leaves them, are written as the compact ones:
/// rows set apart by the edges of their first and last nodes, a base with
/// leading scripts that takes a script.
#[test]
fn heap_and_compact_writers_agree_on_normalized_trees() {
    use mathema::ast::compact::CompactExpr;
    use mathema::{MathExpr, MathNode};
    let id = |name: &str| MathNode::Identifier(name.into());
    let fraction = || MathNode::fraction(mathema::ast::FractionKind::Normal, id("a"), id("b"));
    let row = |nodes: Vec<MathNode>| MathNode::Row(nodes);
    let config = Config::default();
    for (nodes, written) in [
        // A row that ends with a fraction, and one that starts with one.
        (
            vec![id("x"), row(vec![id("y"), fraction()]), id("z")],
            "xy a/b z",
        ),
        (
            vec![id("x"), row(vec![fraction(), id("y")]), id("z")],
            "x a/b yz",
        ),
        // A row in a row ends as its own last node does.
        (
            vec![
                id("x"),
                row(vec![id("y"), row(vec![id("c"), fraction()])]),
                id("z"),
            ],
            "xyc a/b z",
        ),
    ] {
        let expr = MathExpr::inline(nodes);
        let heap = UnicodeMathWriter::write(&expr, &config).unwrap();
        let compact =
            UnicodeMathWriter::write_compact(&CompactExpr::from_math_expr(&expr).unwrap(), &config)
                .unwrap();
        assert_eq!((heap.as_str(), compact.as_str()), (written, written));
    }
    for input in ["〖_2⟨〗⁻¹¦y", "x〖x/x∑_i〗_", "∫〖_2|〗"] {
        let mut expr = from_unicode_math(input).unwrap().expr();
        mathema::ast::normalize::normalize_expr(&mut expr).unwrap();
        let heap = UnicodeMathWriter::write(&expr, &config).unwrap();
        let compact =
            UnicodeMathWriter::write_compact(&CompactExpr::from_math_expr(&expr).unwrap(), &config)
                .unwrap();
        assert_eq!(heap, compact, "{input}");
        assert_eq!(
            from_unicode_math(&heap).unwrap().to_mathml().unwrap(),
            from_unicode_math(
                &mathema::convert(input, Format::UnicodeMath, Format::UnicodeMath).unwrap()
            )
            .unwrap()
            .to_mathml()
            .unwrap(),
            "{input}"
        );
    }
}

/// A scripted operand in `〖…〗` before a script is that operand's base, as
/// LaTeX `{V_b}^2`; a scripted operator stays grouped, so that a fraction
/// after it still takes it as its numerator (found by fuzzing).
#[test]
fn scripted_group_bases_read_back() {
    for (input, written) in [
        (r"m{V_b}^2", "m〖V_b〗^2"),
        // `\iff` is `\;\Longleftrightarrow\;`: its scripts are on the space.
        (
            r"\frac{{\iff_2^x}_x}{x}x",
            "〖\u{2005}⟺〖\u{2005}〗_2^x〗_x/x x",
        ),
        (r"\frac{{\Longleftrightarrow_2^x}_x}{x}x", "〖⟺_2^x〗_x/x x"),
        (r"\frac{{x_1}^2}{y}", "〖x_1〗^2/y"),
    ] {
        assert_eq!(rereads(input, Format::LaTeX), written, "{input}");
    }
    let read = from_unicode_math("m〖V_b〗^2").unwrap();
    assert!(!read.to_latex().unwrap().contains("mathinner"));
}

/// Raw inputs the round-trip fuzzer found: quoted text with a math
/// alphanumeric beside other characters stays as it is.
#[test]
fn quoted_text_keeps_characters_outside_a_face() {
    for input in [
        "#𝐱\"",
        "x_2^\u{2}𝟿",
        "1.14\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}𝟿\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}`\u{1}\u{0}\u{0}\u{0}\u{1}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{9}\u{0}\u{0}\u{0}",
    ] {
        if let Some((kind, what)) = support::check(input, Format::UnicodeMath) {
            panic!("{kind} of {input:?}\n  {what}");
        }
    }
}
