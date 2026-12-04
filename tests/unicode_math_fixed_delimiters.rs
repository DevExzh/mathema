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
    // A size with a blank side is a sized null delimiter (`\bigl.`).
    assert_eq!(latex("├1 x┤1)"), r"\bigl.x\bigr)");
    assert_eq!(latex("├1┤"), r"\big.");
    assert_eq!(unicode(r"a\Big. b"), "a├2 ┤  b");
    assert_eq!(unicode(r"\bigl( x \bigr. \frac{a}{b}"), "├1(x┤1 a/b");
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

/// Whether `latex` written as UnicodeMath reads back to the same MathML, or
/// its writer reports a loss.
fn kept_or_reported(latex: &str) -> Result<(), String> {
    let config = mathema::Config::default().with_display(mathema::ast::DisplayStyle::Inline);
    let read = mathema::from_latex_with(latex, &config).unwrap();
    let (unicode, diagnostics) = read.to_unicode_math_with_diagnostics().unwrap();
    if !diagnostics.is_empty() {
        return Ok(());
    }
    let inline = |mathml: String| mathml.replace(" display=\"block\"", " display=\"inline\"");
    let normal =
        |mathml: String| inline(mathema::convert(&mathml, Format::MathML, Format::MathML).unwrap());
    let back = from_unicode_math(&unicode).map_err(|e| format!("{latex}: {unicode}: {e}"))?;
    let (wanted, found) = (
        normal(read.to_mathml().unwrap()),
        normal(back.to_mathml().unwrap()),
    );
    if wanted == found {
        Ok(())
    } else {
        Err(format!(
            "{latex}: {unicode}\n  wanted {wanted}\n  found  {found}"
        ))
    }
}

/// A brace without a label is a prefix operator (UTN #28 section 3.10), so
/// one after an operand braces what follows it, not the operand.
#[test]
fn braces_after_an_operand_read_back() {
    for (latex, written) in [
        (r"x\overbrace{a+b}", "x⏞(a+b)"),
        (r"x\underbrace{a+b}", "x⏟(a+b)"),
        (r"2\underbrace{x}", "2⏟x"),
        (r"a+\overbrace{b+c}", "a+⏞(b+c)"),
        (r"\{\underbrace{2x}", r"\{⏟(2x)"),
        (r"\#\overbrace{y}", r"\#⏞y"),
        (r"\overbrace{a}\overbrace{b}", "⏞a⏞b"),
        (r"\text{t}\overbrace{ab}", "\"t\"⏞(ab)"),
    ] {
        assert_eq!(unicode(latex), written, "{latex}");
        kept_or_reported(latex).unwrap();
    }
    for latex in [
        r"f(x)\overbrace{a}",
        r"x_{\overbrace{a+b}}",
        r"\left(x\right)\overbrace{ab}",
    ] {
        kept_or_reported(latex).unwrap();
    }
    // A brace with nothing after it still ends the operand before it.
    assert_eq!(latex("x⏞"), r"\overbrace{x}");
    assert_eq!(latex("x⏞+y"), r"\overbrace{x}+ y");
}

/// The blank of an empty fence side leaves the space that ends the operand
/// before a fraction, so the delimiter stays out of the numerator.
#[test]
fn lone_delimiters_stay_out_of_fractions() {
    for latex in [
        r"\big(\frac{a}{b}",
        r"\frac{a}{b}\big)",
        r"\big( \frac{a}{b} \big)",
        r"\bigl( \frac{a}{b} \bigr)",
        r"\big| \frac{a}{b}",
        r"x \big( \frac{a}{b}",
        r"\bigl(\frac{a}{b}",
        r"\big( x/y",
        r"2\big(\frac{1}{2}",
        r"\big(\frac{a}{b}\big)^2",
        r"\left( x \right. \frac{a}{b}",
        r"\left| x \right. \frac{a}{b}",
        r"\left. x \right) \frac{a}{b}",
        r"\big( {a \atop b}",
        r"\big| \binom{a}{b}",
        r"\big\} \frac{a}{b}",
        r"\bigl( x \bigr. \frac{a}{b}",
        r"a \bigm| \frac{b}{c}",
    ] {
        kept_or_reported(latex).unwrap();
    }
    // The blank side takes one space; a second ends the operand.
    assert_eq!(latex("├1(┤  a/b"), r"\big(\frac{a}{b}");
    assert_eq!(latex("├1(┤ a/b"), r"\frac{\big(a}{b}");
    // A styled row with a comma is one denominator; math digits go on with
    // a script run of math letters.
    assert_eq!(unicode(r"\frac{a}{\mathrm{1,000}}"), "a/(1,000)");
    assert_eq!(latex("a/(1,000)"), r"\frac{a}{1,000}");
    assert_eq!(latex("x^𝐀𝟏"), "x^{𝐀𝟏}");
    assert_eq!(latex("a┴𝗑𝟤"), r"\overset{𝗑𝟤}{a}");
}

/// Shapes a random UnicodeMath generator found written in a form that read
/// back as something else.
#[test]
fn generated_shapes_read_back() {
    for (source, written) in [
        // A lone brace glyph is a literal, not a brace over a neighbour.
        (r"\{  ⏞", r"\{\⏞"),
        ("⎵ ⟨", "\\⎵⟨"),
        // An overlined script base needs no group (`〖x̅〗′` is an inner atom).
        ("x̅′", "x̅′"),
        // An empty base of a bound is no inner atom.
        ("├┤0┬b", "〖〗┬b"),
        // A point of punctuation stays apart from a digit after it.
        (r"\[. 2", r"\[. 2"),
        // A separator outside a fence is a literal.
        ("├║│|┤2", "\\│|├2 ┤ "),
    ] {
        let read = from_unicode_math(source).unwrap();
        let unicode = read.to_unicode_math().unwrap();
        assert_eq!(unicode, written, "{source}");
        let back = from_unicode_math(&unicode).unwrap();
        assert_eq!(back.expr().nodes, read.expr().nodes, "{source}: {unicode}");
    }
    // A stacked script base keeps its class.
    kept_or_reported(r"a\overset{=}{x}^{2}b").unwrap();
    assert_eq!(latex("〖x┴=〗^2"), r"{\overset{=}{x}}^{2}");
    // An inner atom the reader takes for a group only is reported.
    assert!(
        messages(r"a\mathinner{x_1}^2")
            .iter()
            .any(|message| message.contains("spacing class"))
    );
}

/// A lone sized delimiter's loss names it as written.
#[test]
fn lone_delimiter_losses_name_the_delimiter() {
    let bigm = messages(r"a\Bigm] b");
    assert!(
        bigm.iter()
            .any(|m| m.contains(r"\Bigm]") && m.contains("├ ┤2]") && m.contains(r"\Big]")),
        "{bigm:?}"
    );
    let bigl = messages(r"\biggl\{ x");
    assert!(
        bigl.iter()
            .any(|m| m.contains(r"\biggl\{") && m.contains("├3{┤") && m.contains("opening")),
        "{bigl:?}"
    );
    let bigr = messages(r"x \Biggr)");
    assert!(
        bigr.iter()
            .any(|m| m.contains(r"\Biggr)") && m.contains("├ ┤4)") && m.contains("closing")),
        "{bigr:?}"
    );
}

/// A sized glyph UTN #28 cannot size keeps both its class and its size loss.
#[test]
fn unsized_glyph_atoms_report_their_class() {
    for latex in [r"\bigl/ +x", r"\bigl\uparrow x", r"\Bigr\backslash"] {
        let found = messages(latex);
        assert!(
            found.iter().any(|m| m.contains("math atom spacing class")),
            "{latex}: {found:?}"
        );
        assert!(
            found.iter().any(|m| m.contains("explicit scale factor")),
            "{latex}: {found:?}"
        );
    }
}

/// The closing bracket of a pair with scripts (`┤0}_Y`) fits an output limit
/// of exactly its final length: its literal backslash is replaced by the size
/// digit in place, so the output never grows past that length. Minimised
/// from `fuzz_controlled_convert` artifacts, from LaTeX and from MTEF.
#[test]
fn scripted_closing_brackets_fit_an_exact_output_limit() {
    use mathema::{
        Config, OutputLimits, RequestControl, convert, convert_with_config_and_control_and_limits,
    };

    for latex in [r"(a\}_Y", r"(1m\}_Y", r"[a\}^2", r"m_{\\}Y(1m\}_Y"] {
        let mtef = convert(latex, Format::LaTeX, Format::Mtef).unwrap();
        for (input, from) in [(latex, Format::LaTeX), (mtef.as_str(), Format::Mtef)] {
            let (plain, diagnostics) =
                convert_with_diagnostics(input, from, Format::UnicodeMath).unwrap();
            assert!(plain.contains("┤0}"), "{latex}: {plain}");
            let (exact, exact_diagnostics) = convert_with_config_and_control_and_limits(
                input,
                from,
                Format::UnicodeMath,
                &Config::default(),
                &RequestControl::new(),
                &OutputLimits::with_max_bytes(plain.len()),
            )
            .unwrap_or_else(|error| panic!("{latex} from {from:?}: {error}"));
            assert_eq!(exact, plain, "{latex} from {from:?}");
            assert_eq!(
                exact_diagnostics.len(),
                diagnostics.len(),
                "{latex} from {from:?}"
            );
        }
    }
}
