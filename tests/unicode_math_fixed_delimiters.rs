//! Edge cases of the UnicodeMath delimiters, groups and scripts that the
//! writer now spells out (UTN #28 sections 3.1, 3.2 and 3.8).

use mathema::ast::{MathNode, SymbolKind};
use mathema::{Format, convert_with_diagnostics, from_unicode_math};

fn latex(unicode: &str) -> String {
    from_unicode_math(unicode).unwrap().to_latex().unwrap()
}

fn nodes(unicode: &str) -> Vec<MathNode> {
    from_unicode_math(unicode).unwrap().expr().nodes.clone()
}

fn messages(latex: &str) -> Vec<String> {
    let (_, diagnostics) =
        convert_with_diagnostics(latex, Format::LaTeX, Format::UnicodeMath).unwrap();
    diagnostics.into_iter().map(|d| d.message).collect()
}

fn unicode(latex: &str) -> String {
    convert_with_diagnostics(latex, Format::LaTeX, Format::UnicodeMath)
        .unwrap()
        .0
}

#[test]
fn explicit_sides_read_back() {
    // A size with a blank side is no delimiter.
    assert_eq!(latex("├1 x┤1)"), r"x\big)");
    // A sized brace opens.
    let braces = format!("{:?}", nodes("├1{x┤1}"));
    assert!(braces.contains(r#"Symbol(Open, "{")"#), "{braces}");
    // A bar that opens a pair is an opening atom.
    assert!(
        latex("├0|x┤0|").contains(r"\mathopen"),
        "{}",
        latex("├0|x┤0|")
    );
    // A fixed pair is spliced into its list, not grouped.
    assert_eq!(nodes("a├0(x┤0)").len(), 4);
    // A literal bracket inside bars is no fence.
    assert_eq!(latex(r"|a\(b|"), "|a(b|");
    // A literal group bracket is an ordinary symbol.
    assert!(
        matches!(nodes(r"\〖a")[0], MathNode::Symbol(SymbolKind::Ordinary, ref g) if g == "〖")
    );
}

#[test]
fn brackets_and_bold_symbols_read_back() {
    assert_eq!(latex("x┬⏟"), r"\underbrace{x}");
    assert!(!format!("{:?}", nodes("𝛁x")).contains("Text"));
    assert_eq!(unicode(r"\overgroup{x}"), "x┴⏜");
    assert!(messages(r"\overgroup{x}").is_empty());
    assert_eq!(unicode(r"\undergroup{x}"), "x┬⏝");
    assert!(messages(r"\undergroup{x}").is_empty());
    // An equation array is written as one, with nothing lost.
    let (written, diagnostics) = from_unicode_math("█(a&=b@c&=d)")
        .unwrap()
        .to_unicode_math_with_diagnostics()
        .unwrap();
    assert_eq!(written, "█(a&=b@c&=d)");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn atoms_and_brackets_alone_are_not_losses() {
    for source in [
        r"\mathopen{(}x",
        r"(x",
        r"[x",
        r"\sqrt{{x=}}",
        r"{a+b}c",
        r"a{,b}",
    ] {
        assert!(
            messages(source).is_empty(),
            "{source}: {:?}",
            messages(source)
        );
    }
}

#[test]
fn groups_with_operators_at_an_edge_are_reported() {
    for source in [r"{x=}a", r"a{=x}", r"{a+}b", r"a{+b}", r"{a,}b"] {
        assert!(
            messages(source)
                .iter()
                .any(|m| m.contains("ordinary group")),
            "{source}: {:?}",
            messages(source)
        );
    }
}

#[test]
fn middles_and_colors_are_reported() {
    assert!(
        messages(r"\left(\frac{a\middle|b}{c}\right)")
            .iter()
            .any(|m| m.contains(r"\middle")),
        "{:?}",
        messages(r"\left(\frac{a\middle|b}{c}\right)")
    );
    assert!(
        messages(r"\textcolor{#}{x}")
            .iter()
            .any(|m| m.contains("color #"))
    );
}

#[test]
fn stacked_scripts_are_grouped_outside_group_brackets() {
    assert_eq!(unicode(r"a_{\underset{n}{x}}"), "a_(x┬n)");
    assert_eq!(unicode(r"a_{\underrightarrow{q}}"), "a_(q┬→)");
    assert_eq!(unicode(r"a^{\mathinner{\overset{n}{x}}}"), "a^〖x┴n〗");
}

#[test]
fn bracket_letters_are_literals() {
    let (written, diagnostics) = convert_with_diagnostics(
        "<math><mi>(</mi><mi>x</mi></math>",
        Format::MathML,
        Format::UnicodeMath,
    )
    .unwrap();
    assert_eq!(written, r"\(x");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

/// A script on nothing before two numbers that normalization keeps apart
/// leads the first on every route (fuzz: `∫|!max ^x½½`).
#[test]
fn script_on_nothing_leads_an_unjoined_number() {
    for unicode in ["〖〗^x½½", "∫|!max ^x½½"] {
        let builder = from_unicode_math(unicode).unwrap().to_mathml().unwrap();
        let converted = mathema::convert(unicode, Format::UnicodeMath, Format::MathML).unwrap();
        assert_eq!(builder, converted, "{unicode}");
        assert!(builder.contains("<mmultiscripts><mn>½</mn>"), "{builder}");
    }
    // Digits are joined first, so the builder leaves the script on nothing
    // and its MathML reads back with the script leading the whole number.
    let digits = from_unicode_math("〖〗^x 1 2")
        .unwrap()
        .to_mathml()
        .unwrap();
    let reread = mathema::convert(&digits, Format::MathML, Format::MathML).unwrap();
    let converted = mathema::convert("〖〗^x 1 2", Format::UnicodeMath, Format::MathML).unwrap();
    assert_eq!(
        reread,
        mathema::convert(&converted, Format::MathML, Format::MathML).unwrap()
    );
    assert!(reread.contains("<mn>12</mn><mprescripts/>"), "{reread}");
}
