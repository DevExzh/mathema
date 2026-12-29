//! UnicodeMath scripts (Unicode Technical Note 28) read back as what was
//! written: primes (section 3.10), leading scripts and empty bases (sections
//! 3.3 and 3.16), nested scripts (section 2.2), compound script bases, and
//! scripted, fenced and parenthesized fraction operands (section 2.1).

use mathema::{Config, Format, convert};

#[path = "support/unicode_math_roundtrip.rs"]
#[allow(dead_code)]
mod support;

fn unicode_math(input: &str) -> String {
    convert(input, Format::UnicodeMath, Format::UnicodeMath).unwrap()
}

#[test]
fn nary_fraction_boundaries_keep_empty_and_scripted_operators_scoped() {
    let scripted_nary = r#"\frac{{\sum _{1}^{xxxx}}_{x}}{x}xx"#;
    let scripted_unicode = convert(scripted_nary, Format::LaTeX, Format::UnicodeMath).unwrap();
    // Movable limits in a numerator are drawn as scripts, which `∑2` keeps
    // (UTN #28 section 3.4).
    assert_eq!(scripted_unicode, "〖∑2_1^xxxx 〗_x/x xx");
    let scripted_back = convert(&scripted_unicode, Format::UnicodeMath, Format::MathML).unwrap();
    assert!(
        scripted_back.contains(r#"<mfrac><msub><mrow data-mjx-texclass="ORD"><msubsup>"#),
        "{scripted_back}"
    );

    let large_op_numerator = r#"<math><mfrac><mo>⋃</mo><msub><mrow><mo form="prefix">∂</mo><msub><mo>∞</mo><mi>x</mi></msub></mrow><mi>x</mi></msub></mfrac><mi>x</mi></math>"#;
    let large_op_unicode =
        convert(large_op_numerator, Format::MathML, Format::UnicodeMath).unwrap();
    assert_eq!(large_op_unicode, "(⋃)/〖∂∞_x〗_x x");
    let large_op_back = convert(&large_op_unicode, Format::UnicodeMath, Format::MathML).unwrap();
    assert!(
        large_op_back.contains("<mfrac><mo>⋃</mo>"),
        "{large_op_back}"
    );

    let simple_nary = r#"<math><mfrac><mo>⨁</mo><mi>x</mi></mfrac></math>"#;
    let simple_unicode = convert(simple_nary, Format::MathML, Format::UnicodeMath).unwrap();
    assert_eq!(simple_unicode, "(⨁)/x");
    let simple_back = convert(&simple_unicode, Format::UnicodeMath, Format::MathML).unwrap();
    assert!(
        simple_back.contains("<mfrac><mo>⨁</mo><mi>x</mi>"),
        "{simple_back}"
    );

    let barless = r#"<math><mfrac linethickness="0"><mo>∮</mo><mi>x</mi></mfrac></math>"#;
    let barless_unicode = convert(barless, Format::MathML, Format::UnicodeMath).unwrap();
    assert_eq!(barless_unicode, "(∮)¦x");
    let barless_back = convert(&barless_unicode, Format::UnicodeMath, Format::MathML).unwrap();
    assert!(
        barless_back.contains("<mfrac linethickness=\"0\"><mo>∮</mo>"),
        "{barless_back}"
    );

    let neighboring_fractions = r#"<math><msub><mrow><mfrac><mrow><mi>x</mi><mi>x</mi><mi>x</mi></mrow><mo>∑</mo></mfrac><mfrac><mrow><mi>x</mi><mi>x</mi><mi>x</mi></mrow><mi>x</mi></mfrac></mrow><mi>x</mi></msub><mi>x</mi></math>"#;
    let neighboring_unicode =
        convert(neighboring_fractions, Format::MathML, Format::UnicodeMath).unwrap();
    assert_eq!(neighboring_unicode, "〖(xxx)/(∑) (xxx)/x〗_x x");
    let neighboring_back =
        convert(&neighboring_unicode, Format::UnicodeMath, Format::MathML).unwrap();
    assert!(
        neighboring_back.contains("<mrow><mfrac>")
            && neighboring_back.matches("<mfrac>").count() == 2,
        "{neighboring_back}"
    );
}

fn mathml_body(input: &str, from: Format) -> String {
    let mathml = convert(input, from, Format::MathML).unwrap();
    let start = mathml.find('>').unwrap() + 1;
    let end = mathml.rfind("</math>").unwrap();
    mathml[start..end].to_owned()
}

/// UnicodeMath input, its UnicodeMath spelling and its LaTeX.
const READS: &[(&str, &str, &str)] = &[
    // Primes after a base are its superscript, merged with a superscript or
    // a subscript that follows.
    ("x′", "x′", r"x^{\prime}"),
    ("x^′", "x′", r"x^{\prime}"),
    ("x′′", "x′′", r"x^{\prime\prime}"),
    ("x^′′", "x′′", r"x^{\prime\prime}"),
    ("x′^2", "x′^2", r"x^{\prime2}"),
    ("x′_1", "x_1^′", r"x_{1}^{\prime}"),
    ("〖〗′", "〖〗′", r"{}^{\prime}"),
    ("′′", "′′", r"\prime\prime"),
    // A zero-width space is an empty operand (`x〖〗_1`).
    ("x\u{200B}_1", "x〖〗_1", r"x{}_{1}"),
    // A script with no base is a leading script of what follows.
    ("_1 F_1", "(_1)F_1", r"{{}_{1}F_{1}}"),
    // An empty leading script argument or base stays a group: TeX's empty
    // atom.
    ("〖〗_1〖〗", "(_1)〖〗", r"{{}_{1}{}}"),
    ("〖〗^〖〗|", "(^〖〗)|", r"{{}^{{}}|}"),
    ("x^〖〗", "x^〖〗", r"x^{{}}"),
    // An invisible group around an empty-base script is TeX's group, set
    // as the leading script of what follows (`{{}_1}y`).
    ("〖〖〗_1〗y", "(_1)y", r"{{}_{1}y}"),
    // Scripts bind tighter than a fraction bar.
    ("x^2/y", "x^2/y", r"\frac{x^{2}}{y}"),
    ("a/b^2", "a/b^2", r"\frac{a}{b^{2}}"),
    ("a¦b_1", "a¦b_1", r"\genfrac{}{}{0pt}{}{a}{b_{1}}"),
    // Repeated scripts nest right to left; a superscript may come before
    // the subscript (section 2.2). They are not leading scripts.
    ("x^2^3", "x^(2^3)", r"x^{2^{3}}"),
    ("a_b_c", "a_(b_c)", r"a_{b_c}"),
    ("a^b_c", "a_c^b", r"a_c^b"),
    // A script after a space has no base.
    ("x _1", "x〖〗_1", r"x{}_{1}"),
    // Primes after a subscript join the superscript, as in TeX; an operator
    // or a big operator takes them as in TeX too.
    ("x_1′", "x_1^′", r"x_{1}^{\prime}"),
    ("a+′", "a+ ′", r"a+ \prime"),
    ("∑′_i x", "∑_i^′ x", r"\sum\limits_i^{\prime} x"),
    // A fenced run before a fraction bar is the numerator.
    ("|x|^2/2", "(|x|^2)/2", r"\frac{|x|^{2}}{2}"),
    ("|x|/2", "(|x|)/2", r"\frac{|x|}{2}"),
    ("⟨x⟩^2/2", "(⟨x⟩^2)/2", r"\frac{\langle x\rangle^{2}}{2}"),
    // Parentheses around a numerator only group it (section 2.1).
    ("(a+b)/c", "(a+b)/c", r"\frac{a+ b}{c}"),
    ("((a+b))/c", "((a+b))/c", r"\frac{\left( a+b \right)}{c}"),
    // A prescript belongs to the operand, not to a fraction after it.
    ("(_1)a/b", "(_1)a/b", r"\frac{{{}_{1}a}}{b}"),
    ("_1 〖a/b〗", "(_1)〖a/b〗", r"{{}_{1}\frac{a}{b}}"),
    ("(_1)〖a/b〗", "(_1)〖a/b〗", r"{{}_{1}\frac{a}{b}}"),
    // A grouped denominator keeps its accent.
    ("x/〖ab〗̅", "x/〖ab〗̅", r"\frac{x}{\overline{ab}}"),
    // Empty operands are empty groups.
    ("\u{200B}/y", "〖〗/y", r"\frac{{}}{y}"),
    ("√\u{200B}", "√〖〗", r"\sqrt{{}}"),
    ("\u{200B}̂", "〖〗̂", r"\hat{}"),
    // Adjacent numbers and a number after a fraction stay apart.
    ("1 12′", "1 12′", r"1{12}^{\prime}"),
    ("x/y^3 2", "x/y^3 2", r"\frac{x}{y^{3}}2"),
    // `\/` is a literal solidus.
    ("x\\/y", "x\\/y", r"x/y"),
    // A numerator or denominator is the whole operand (section 2.1), so a
    // function or product keeps its parentheses before `/`.
    ("f(x)/2", "(f(x))/2", r"\frac{f\left( x \right)}{2}"),
    (
        "P(A)/P(B)",
        "(P(A))/(P(B))",
        r"\frac{P\left( A \right)}{P\left( B \right)}",
    ),
    ("n(n+1)/2", "(n(n+1))/2", r"\frac{n\left( n+1 \right)}{2}"),
    ("sin(x)/x", "(sin(x))/x", r"\frac{\sin \left( x \right)}{x}"),
    (
        "Γ(n)/n!",
        "(Γ(n))/(n!)",
        r"\frac{\Gamma\left( n \right)}{n!}",
    ),
    ("2(a+b)/c", "(2(a+b))/c", r"\frac{2\left( a+b \right)}{c}"),
    (
        "f′(x)/2",
        "(f′(x))/2",
        r"\frac{f^{\prime}\left( x \right)}{2}",
    ),
    ("abc/d", "(abc)/d", r"\frac{abc}{d}"),
    ("a+(b)/c", "a+b/c", r"a+ \frac{b}{c}"),
    ("a+b/c d", "a+b/c d", r"a+ \frac{b}{c}d"),
    ("a/b/c", "(a/b)/c", r"\frac{\frac{a}{b}}{c}"),
    ("∑ a/b", "∑ a/b", r"\sum\limits {\frac{a}{b}}"),
    // A prescript is an operand wherever one is read.
    (
        "∫_0^1 (_1)F_1",
        "∫_0^1 (_1)F_1",
        r"\int\nolimits_{0}^{1} {{}_{1}F_{1}}",
    ),
    ("√(_1)F", "√((_1)F)", r"\sqrt{{{}_{1}F}}"),
    ("x/(_1)F", "x/(_1)F", r"\frac{x}{{{}_{1}F}}"),
    ("▭(_1)F", "▭((_1)F)", r"\boxed{{{}_{1}F}}"),
    // A quote in text is `\"` (section 3.15).
    ("\"a\\\"b\"", "\"a\\\"b\"", r#"\text{a"b}"#),
    // The n-aryand is the whole operand after the operator (section 3.4),
    // with the differential after it.
    (
        "∫_0^1 f(x)/x ⅆx",
        "∫_0^1 (f(x))/x ⅆx",
        r"\int\nolimits_{0}^{1} {\frac{f\left( x \right)}{x}ⅆx}",
    ),
    (
        "∫ f(x)/2",
        "∫ (f(x))/2",
        r"\int\nolimits {\frac{f\left( x \right)}{2}}",
    ),
    (
        "∑ f(x)/2",
        "∑ (f(x))/2",
        r"\sum\limits {\frac{f\left( x \right)}{2}}",
    ),
    (
        "∫ f(x)/g(x)",
        "∫ (f(x))/(g(x))",
        r"\int\nolimits {\frac{f\left( x \right)}{g\left( x \right)}}",
    ),
    (
        "∫ 2(a+b)/2",
        "∫ (2(a+b))/2",
        r"\int\nolimits {\frac{2\left( a+b \right)}{2}}",
    ),
    ("∑_i a_i", "∑_i a_i", r"\sum\limits_i {a_i}"),
    (
        "∑_i a_i b_i+1",
        "∑_i a_i b_i+1",
        r"\sum\limits_i {a_i}b_i+ 1",
    ),
    ("|∑_i a_i|", "|∑_i a_i|", r"|\sum\limits_i {a_i}|"),
    ("∫∫ f", "∫ ∫ f", r"\int\nolimits \int\nolimits f"),
    // Parentheses around an n-aryand are kept (section 3.4).
    ("∑ (a+b)", "∑ (a+b)", r"\sum\limits \left( a+b \right)"),
    (
        "∏_k (1+x_k)",
        "∏_k (1+x_k)",
        r"\prod\limits_k \left( 1+x_k \right)",
    ),
    (
        "∑_(k=0)^n (n¦k) a^k b^(n-k)",
        "∑_(k=0)^n (n¦k) a^k b^(n-k)",
        r"\sum\limits_{k= 0}^n {\binom{n}{k}}a^k{b}^{n- k}",
    ),
    ("∑ 〖a+b〗", "∑ 〖a+b〗", r"\sum\limits {a+ b}"),
    ("∑_i′ a", "∑_i^′ a", r"\sum\limits_i^{\prime} a"),
    // In text, `\\` is a backslash; a backslash before the last quote ends
    // the text, and any other backslash is literal.
    ("\"C:\\\"", "\"C:\\\\\"", r"\text{C:$\backslash$}"),
    ("\"a\\b\"", "\"a\\\\b\"", r"\text{a$\backslash$b}"),
    // A word in a decorated group stays unquoted.
    (
        "〖〖ab〗┬n〗^2",
        "〖〖ab〗┬n〗^2",
        r"{\underset{n}{ab}}^{2}",
    ),
];

#[test]
fn unicode_math_scripts_read_and_write_back() {
    for &(input, written, latex) in READS {
        assert_eq!(unicode_math(input), written, "{input}");
        assert_eq!(unicode_math(written), written, "{input}: {written}");
        assert_eq!(
            convert(written, Format::UnicodeMath, Format::LaTeX).unwrap(),
            latex,
            "{input}: {written}"
        );
    }
}

/// LaTeX whose UnicodeMath spelling reads back with the same meaning.
const LATEX: &[&str] = &[
    "x'",
    "x''",
    "x'^2",
    "x_1'",
    "x'_1",
    "x^{\\prime}",
    "{}'",
    "x^{'}",
    "a{}_1",
    "{}^{\\mathord{}}|",
    "{}^{\\prime}y",
    "{}_1 xy",
    "{}_1 \\frac{a}{b}",
    "{a+b}^2",
    "\\frac{a}{b}_1",
    "{a \\atop b}^2",
    "\\frac{x^2}{y}",
    "\\frac{a}{b^2}",
    "\\frac{a'}{b'}",
    "{ab}_1",
    "x\\prime",
    "x_1\\prime",
    "{{}_1}y",
    "\\frac{x}{y^3}2",
    "{}_1\\frac{a}{b}",
    "\\frac{\\left(a+b\\right)}{c}",
    "x/{ab}",
    "+'",
    "\\frac{a}{b}c",
    "a\\frac{b}{c}",
    "\\text{a\"b}",
    "\\text{C:\\textbackslash}+\\text{x}",
    "\\text{a\\textbackslash}x\\text{b}",
];

/// LaTeX whose UnicodeMath spelling writes back the same.
const LATEX_STABLE: &[&str] = &[
    "\\frac{x}{y^3}2",
    "\\overline{ab}^2",
    "{}_1\\frac{a}{b}",
    "x/{ab}",
    "x^{2^3}",
    "a_{b_c}",
    "\\frac{f(x)}{2}",
    "\\frac{a}{b}c",
    "a\\frac{b}{c}",
    "\\text{a\"b}",
    "\\text{C:\\textbackslash}+\\text{x}",
    "\\text{a\\textbackslash}x\\text{b}",
    "\\sum_i a_i",
    "\\int_0^1 \\frac{f(x)}{x} dx",
    "\\prod_k \\left(1+x_k\\right)",
    "\\sum_k \\binom{n}{k}",
    "\\sum_i (a_i+b_i)",
];

/// LaTeX n-aryands in parentheses keep a single pair.
#[test]
fn latex_naryand_parentheses_stay_single() {
    for (input, written) in [
        ("\\prod_k \\left(1+x_k\\right)", "∏_k (1+x_k)"),
        ("\\sum_k \\binom{n}{k}", "∑_k (n¦k)"),
        // The n-aryand is the opening parenthesis alone.
        ("\\sum_i (a_i+b_i)", "∑_i \\(a_i+b_i\\)"),
    ] {
        assert_eq!(
            convert(input, Format::LaTeX, Format::UnicodeMath).unwrap(),
            written,
            "{input}"
        );
        let latex = convert(written, Format::UnicodeMath, Format::LaTeX).unwrap();
        assert!(
            latex.contains('(') || latex.contains("binom"),
            "{written}: {latex}"
        );
    }
}

#[test]
fn latex_scripts_write_stable_unicode_math() {
    for &input in LATEX_STABLE {
        let unicode = convert(input, Format::LaTeX, Format::UnicodeMath).unwrap();
        assert_eq!(unicode_math(&unicode), unicode, "{input}");
    }
}

#[test]
fn latex_scripts_survive_unicode_math() {
    for &input in LATEX {
        let unicode = convert(input, Format::LaTeX, Format::UnicodeMath).unwrap();
        let strip = |mathml: String| mathml.replacen(" display=\"block\"", "", 1);
        assert_eq!(
            mathml_body(&unicode, Format::UnicodeMath),
            strip(mathml_body(input, Format::LaTeX)),
            "{input}: {unicode}"
        );
    }
}

/// A prime that is not a superscript is set apart from the node before it,
/// which would otherwise take it as one.
#[test]
fn a_sibling_prime_is_not_written_as_a_superscript() {
    assert_eq!(
        convert("x\\prime", Format::LaTeX, Format::UnicodeMath).unwrap(),
        "x ′"
    );
    assert_eq!(
        convert("\\prime\\prime", Format::LaTeX, Format::UnicodeMath).unwrap(),
        "′′"
    );
}

/// A prime after a lone `⟨` keeps its space: without it, after an n-ary
/// operator, the prime reads back as a script on the n-ary and the bracket
/// (fuzz_unicode_math_roundtrip). After `(`, `[`, `{` or `〖`, which always
/// open a group, the reader drops the space, so none is written.
#[test]
fn a_prime_after_an_angle_bracket_stays_a_prime() {
    for (input, written) in [
        ("⟨ ′", "⟨ ′"),
        ("∑_i⟨ ′", "∑_i ⟨ ′"),
        ("∑_ⅆ⟨'∑|x |'", "∑_ⅆ ⟨ ′∑ |x|′"),
        ("∑_i⟨′|∫|′┴′|", "∑_i ⟨ ′| 〖∫ |′〗┴′|"),
        ("⟨′⟩", "⟨ ′⟩"),
        ("(′)", "(′)"),
    ] {
        assert_eq!(unicode_math(input), written, "{input}");
        // One more pass may settle how a bar pair is spelled.
        let again = unicode_math(written);
        assert!(
            again == written || written.contains('|'),
            "{input}: {again}"
        );
        assert_eq!(unicode_math(&again), again, "{input}");
        // The prime is an operator of its own after the bracket, not a
        // script on it.
        let mathml = convert(written, Format::UnicodeMath, Format::MathML).unwrap();
        let bracket = if written.contains('⟨') { "⟨" } else { "(" };
        assert!(
            mathml.contains(&format!("{bracket}</mo><mo>′</mo>"))
                || mathml.contains(&format!("{bracket}</mo><mi>′</mi>")),
            "{input}: {mathml}"
        );
    }
}

/// A prime after a bracket that opens no group keeps its space: an escaped
/// literal bracket (`\〖`, `\(`) or the glyph of an explicit fence side
/// (`├(x┤(`, whose `(` closes the fence) would take the prime as its
/// superscript without it. A real opener still drops it (`\pod'+1` is
/// `(′)`), and a lone `⟨` keeps it.
#[test]
fn a_prime_after_a_literal_or_fence_bracket_stays_a_prime() {
    for (input, written) in [
        ("\\〖 ′", "\\〖 ′"),
        ("∑\\( ′", "∑ \\( ′"),
        ("├(x┤( ′", "├(x┤( ′"),
        ("├0(x┤0( ′", "├0(x┤0( ′"),
        ("∑_i⟨ ′", "∑_i ⟨ ′"),
        // The first backslash is the glyph of the bar `║`, the second
        // escapes `〖`.
        ("(║\\\\〖 ′)", "(║\\\\〖 ′)"),
    ] {
        assert_eq!(unicode_math(input), written, "{input}");
        assert_eq!(unicode_math(written), written, "{input}");
        let mathml = convert(written, Format::UnicodeMath, Format::MathML).unwrap();
        assert!(!mathml.contains("<msup"), "{input}: {mathml}");
        // The prime is an operator of its own, not a script on the bracket
        // or the fence.
        assert!(mathml.contains("<mo>′</mo>"), "{input}: {mathml}");
    }
    // From MathML, where the bracket is a plain operator.
    let mathml = "<math><mo>∑</mo><mo>(</mo><mo>′</mo></math>";
    let written = convert(mathml, Format::MathML, Format::UnicodeMath).unwrap();
    assert!(
        !convert(&written, Format::UnicodeMath, Format::MathML)
            .unwrap()
            .contains("<msup"),
        "{written}"
    );
    let pod = convert(r"\pod'+1", Format::LaTeX, Format::UnicodeMath).unwrap();
    // `\pod` writes a fixed-size pair, whose opening side opens a group.
    assert!(pod.contains("(′┤"), "{pod}");
}

/// The other paths to a prime after a token that would take it: a styled
/// run (`\mathrm{〖\prime}`), a null fence side whose blank is one space
/// (`├1 ┤1 ′`), and a symbol that starts with a prime but ends in a literal
/// (`′\〖`).
#[test]
fn a_prime_after_a_styled_run_null_side_or_mixed_symbol_stays_a_prime() {
    for (input, from, written) in [
        (r"\mathrm{〖\prime}", Format::LaTeX, "\\〖 ′"),
        (r"\bigl.\bigr.\prime", Format::LaTeX, "├1 ┤1  ′"),
        (r"\Bigl.\Bigr.\prime", Format::LaTeX, "├2 ┤2  ′"),
        (r"\biggl.\biggr.\prime", Format::LaTeX, "├3 ┤3  ′"),
        (r"\Biggl.\Biggr.\prime", Format::LaTeX, "├4 ┤4  ′"),
        (
            "<math><mo>′\\〖</mo><mo>′</mo></math>",
            Format::MathML,
            "\"′\\\\〖\" ′",
        ),
    ] {
        let unicode = convert(input, from, Format::UnicodeMath).unwrap();
        assert_eq!(unicode, written, "{input}");
        let mathml = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
        assert!(!mathml.contains("<msup"), "{input}: {mathml}");
        assert!(mathml.ends_with("<mo>′</mo></math>"), "{input}: {mathml}");
    }
}

/// A sibling prime after each kind of token (letters, numbers, operators,
/// lone, literal and fence brackets, null and sized delimiters, styled runs,
/// scripts and compounds), alone, after an n-ary operator and in a styled
/// run, reads back where it was: after what the token itself reads back as,
/// and, where the token reads back whole, as the source's whole tree.
#[test]
fn a_sibling_prime_after_any_token_reads_back_a_sibling() {
    let tokens = [
        "x",
        "2",
        "+",
        "=",
        ",",
        r"\sum",
        r"\int",
        r"\langle",
        r"\rangle",
        "(",
        ")",
        "[",
        r"\{",
        r"\}",
        "|",
        r"\|",
        r"\backslash",
        r"\mathrm{〖}",
        r"\mathrm{(}",
        r"\mathord{(}",
        r"\mathopen{(}",
        r"\mathclose{)}",
        r"\left(x\right)",
        r"\left(x\right.",
        r"\bigl(x\bigr)",
        r"\bigl(x\bigr(",
        r"\bigl.\bigr.",
        r"\big(",
        r"\big.",
        r"\Bigl.x\Bigr.",
        r"\text{a}",
        r"\text{☃}",
        r"\mathbf{x}",
        "x^2",
        "x_i",
        "x_1^2",
        r"\sqrt{x}",
        r"\frac{a}{b}",
        r"\sin",
        r"\lim",
        r"\mathrm{\backslash〖}",
        r"\overbrace{x}",
        r"\underline{x}",
        r"\hat{x}",
        r"\,",
        r"\quad",
        r"\mathord{\sum+}'",
        r"\mathrm{\sum+}'",
        // Round 9: a branch of `\mathchoice`, text a styled run quotes, a
        // name ending in punctuation.
        r"\mathchoice{\big.}{\big.}{\big.}{\big.}",
        r"\mathchoice{\big(}{\big(}{\big(}{\big(}",
        r"\mathchoice{x}{x}{x}{x}",
        r"\text{☃a}",
        r"\text{☃1}",
        r"\text{(}",
        r"\text{\textbackslash{}┤}",
        r"\mathrm{\text{(}}",
        r"\mathrm{☃}",
        r"\operatorname{x!}",
        // Round 10: text faces, nested styled text, operators an n-ary
        // operator takes as its n-aryand.
        r"\textbf{A}",
        r"\text{𝐀}",
        r"\mathrm{\text{(}\mathrm{\text{sin}}}",
        r"\to",
    ];
    // As on main: a symbol the reader keeps as text (`☃`) takes the prime
    // into that text.
    let known = [
        r"\mathrm{☃}\prime",
        r"\sum \mathrm{☃}\prime",
        r"\mathrm{\mathrm{☃}\prime}",
    ];
    // On the one-shot and the builder route.
    let reread = |latex: &str, builder: bool| {
        let unicode = if builder {
            mathema::from_latex(latex)
                .unwrap()
                .to_unicode_math()
                .unwrap()
        } else {
            convert(latex, Format::LaTeX, Format::UnicodeMath).unwrap()
        };
        let mathml = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
        (unicode, support::structure(&mathml))
    };
    let mut failures = Vec::new();
    for token in tokens {
        for (context, latex) in [
            (token.to_string(), format!(r"{token}\prime")),
            (format!(r"\sum {token}"), format!(r"\sum {token}\prime")),
            (
                format!(r"\mathrm{{{token}}}"),
                format!(r"\mathrm{{{token}\prime}}"),
            ),
        ] {
            if known.contains(&latex.as_str()) {
                continue;
            }
            let Ok(direct) = convert(&latex, Format::LaTeX, Format::MathML) else {
                continue;
            };
            for builder in [false, true] {
                let (unicode, found) = reread(&latex, builder);
                // The prime after what the token reads back as.
                let (_, before) = reread(&context, builder);
                let after = format!("{before} mo(′)");
                // The whole tree, where the token reads back whole.
                let whole = convert(&context, Format::LaTeX, Format::MathML)
                    .is_ok_and(|context| support::structure(&context) == before);
                let wanted = support::structure(&direct);
                if found != after || whole && found != wanted {
                    failures.push(format!(
                        "{latex} (builder: {builder}): {unicode}\n  wanted {wanted} ({after})\n  found  {found}"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Round 8 of review: on every route (one-shot and builder) each of these
/// reads back with the source's structure: a grouped n-ary operator keeps
/// its prime superscript, a prime after a sized null close written after an
/// escaped backslash or ending a denominator stays a sibling, the fence
/// marks of the source are literals, text keeps its own spacing, and a
/// bracket in a name is no group to drop a separator after.
#[test]
fn primes_keep_their_place_on_every_route() {
    let cases = [
        (Format::UnicodeMath, "〖∑+〗′"),
        (
            Format::MathML,
            "<math display=\"inline\"><msup><mrow><mo>∑</mo><mo>+</mo></mrow><mo>′</mo></msup></math>",
        ),
        (Format::UnicodeMath, "├(\\\\┤1  ′"),
        (Format::UnicodeMath, "├(\\\\┤4  ′"),
        (Format::UnicodeMath, "■(├(\\\\┤2  ′&x)"),
        (Format::UnicodeMath, "a/(├1(┤ ) ′"),
        (Format::LaTeX, r"├┤1\prime"),
        (
            Format::MathML,
            "<math><mrow><mi>x</mi><mi>(</mi></mrow><mo>′</mo></math>",
        ),
    ];
    for (from, input) in cases {
        let source = convert(input, from, Format::MathML).unwrap();
        let parsed = match from {
            Format::LaTeX => mathema::from_latex(input),
            Format::MathML => mathema::from_mathml(input),
            _ => mathema::from_unicode_math(input),
        }
        .unwrap();
        let routes = [
            convert(input, from, Format::UnicodeMath).unwrap(),
            parsed.to_unicode_math().unwrap(),
        ];
        for unicode in routes {
            let reread = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
            assert_eq!(
                support::structure(&reread),
                support::structure(&source),
                "{input}: {unicode}"
            );
        }
    }
    // Text in a styled run that is not letters and digits is quoted, with
    // the text next to it: a math prime after it is set apart, a text one
    // stays in it (a space would be drawn).
    for (input, written) in [
        (r"\mathrm{\text{┤1 }\prime}", "\"┤1 \" ′"),
        (r"\mathrm{\text{┤1 }\text{′}}", "\"┤1 ′\""),
        (r"\mathrm{\text{┤}\text{′}}", "\"┤′\""),
        (r"\mathrm{\text{☃}\text{′}}", "\"☃′\""),
        (r"\mathrm{\text{☃1}\prime}", "\"☃1\" ′"),
        (r"\mathrm{\text{(}}\prime", "\"(\" ′"),
        (r"\mathrm{☃\text{′}}", "\"☃′\""),
        (r"\mathrm{\text{\textbackslash{}┤}}", "\"\\\\┤\""),
    ] {
        assert_eq!(
            convert(input, Format::LaTeX, Format::UnicodeMath).unwrap(),
            written
        );
        let parsed = mathema::from_latex(input).unwrap();
        assert_eq!(parsed.to_unicode_math().unwrap(), written, "{input}");
    }
    // A name ending in a bracket is no opener: its prime follows it
    // unspaced, as on main.
    assert_eq!(
        convert(
            "<math><mi>x(</mi><mo>′</mo></math>",
            Format::MathML,
            Format::UnicodeMath
        )
        .unwrap(),
        "x(′"
    );
}

/// Round 9 of review: the glyph of a separator `║` is its own (a backslash
/// there escapes nothing) and is written with its mark between delimiters
/// of fixed size, the branch of `\mathchoice` written decides whether a
/// null fence side ends what comes before, a name ending in a symbol the
/// reader reads (`x!`) keeps its prime a sibling, and a script on nothing
/// keeps its group when the size of the group is dropped.
#[test]
fn separator_glyphs_mathchoice_null_sides_and_punctuated_names_read_back() {
    for (input, wanted) in [
        ("√(├(║\\┤)&a)", "mroot(mi(a) mrow(mo(() mo(\\) mo())))"),
        (
            "■(√(├(║\\┤)&a)&b)",
            "mtable(mtr(mtd(mroot(mi(a) mrow(mo(() mo(\\) mo())))) mtd(mi(b))))",
        ),
    ] {
        let mathml = convert(input, Format::UnicodeMath, Format::MathML).unwrap();
        assert_eq!(support::structure(&mathml), wanted, "{input}");
    }
    for (input, from) in [
        (r"\mathchoice{\big.}{}{}{}\prime", Format::LaTeX),
        (r"\mathchoice{\big(}{}{}{}\frac ab", Format::LaTeX),
        (
            r"\begin{matrix}\mathchoice{\big.}{\big.}{}{}\prime&x\end{matrix}",
            Format::LaTeX,
        ),
        ("<math><mi>x!</mi><mo>′</mo></math>", Format::MathML),
    ] {
        let source = convert(input, from, Format::MathML).unwrap();
        let parsed = match from {
            Format::LaTeX => mathema::from_latex(input),
            _ => mathema::from_mathml(input),
        }
        .unwrap();
        for unicode in [
            convert(input, from, Format::UnicodeMath).unwrap(),
            parsed.to_unicode_math().unwrap(),
        ] {
            let reread = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
            let found = support::structure(&reread);
            match from {
                // The name splits into the letter and the symbol.
                Format::MathML => assert_eq!(found, "mi(x) mo(!) mo(′)", "{unicode}"),
                _ => assert_eq!(found, support::structure(&source), "{input}: {unicode}"),
            }
        }
    }
    // A separator between delimiters of fixed size keeps its mark, and a
    // script on nothing in a group of a dropped size stays in its group.
    for (input, from, written) in [
        ("├0(║0┤0)", Format::UnicodeMath, "├0(║0┤0)"),
        ("├0(║0| ′┤0)", Format::UnicodeMath, "├0(║0| ′┤0)"),
        ("├4[║4| ⁗┤0)", Format::UnicodeMath, "├4[║4| ⁗┤0)"),
        (
            r"\sum(){\tiny{}^m}a",
            Format::LaTeX,
            "∑ \\(\\)〖\u{200B}\u{200B}〗^m a",
        ),
        (
            r"{\small \text{t}\sum(a)x{\Large{}^{m}}\text{t}}",
            Format::LaTeX,
            "\"t\"∑ \\(a\\)x〖\u{200B}\u{200B}〗^m \"t\"",
        ),
    ] {
        let source = convert(input, from, Format::MathML).unwrap();
        let parsed = match from {
            Format::LaTeX => mathema::from_latex(input),
            _ => mathema::from_unicode_math(input),
        }
        .unwrap();
        for unicode in [
            convert(input, from, Format::UnicodeMath).unwrap(),
            parsed.to_unicode_math().unwrap(),
        ] {
            assert_eq!(unicode, written, "{input}");
            let reread = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
            assert_eq!(
                support::structure(&reread),
                support::structure(&source),
                "{input}"
            );
        }
    }
    // A name ending in a bracket the reader keeps as text takes the prime
    // into the text, unspaced.
    assert_eq!(
        convert(
            "<math><mi>x(</mi><mo>′</mo></math>",
            Format::MathML,
            Format::UnicodeMath
        )
        .unwrap(),
        "x(′"
    );
}

/// Round 10 of review: on every route (one-shot, builder, heap and compact
/// writer) these are written alike and read back with the source's
/// structure: a name with a backslash after a letter is quoted, text in a
/// nested styled scope that holds a function name is quoted, a chain of scripts
/// on nothing before a dropped size is grouped only where a script would
/// lead what follows (its base two empty atoms), a dingbat digit or a symbol
/// the reader keeps as text is a separator glyph, primes after an n-ary
/// operator with an operator n-aryand are between null sides, and a brace
/// after its base reads as before it.
#[test]
fn round_ten_spellings_read_back_on_every_route() {
    use mathema::{Config, write_compact_expr, write_expr};
    let cases = [
        (
            Format::MathML,
            "<math><mi>a</mi><mi>x\\┤</mi></math>",
            "a\"x\\\\┤\"",
        ),
        (
            Format::MathML,
            "<math><mi>a</mi><mi>b(</mi><mo>′</mo></math>",
            "ab(′",
        ),
        (
            Format::LaTeX,
            r"\mathrm{\text{(}\mathrm{\text{sin}}}",
            "\"(\"\"sin\"",
        ),
        (
            Format::LaTeX,
            r"{}^i{}^j{\tiny{}^m}{\tiny}",
            "〖〗^i〖〗^j〖〗^m",
        ),
        (
            Format::LaTeX,
            r"{}^i{}^j{\tiny{}^m}a",
            "〖\u{200B}\u{200B}〗^i〖\u{200B}\u{200B}〗^j〖\u{200B}\u{200B}〗^m a",
        ),
        (Format::LaTeX, r"{{}^m\tiny}a", "〖\u{200B}\u{200B}〗^m a"),
        (Format::UnicodeMath, "├0(║❶┤0)", "├0(║❶┤0)"),
        (Format::UnicodeMath, "■(├0(║❶┤0)&b)", "■(├0(║❶┤0)&b)"),
        (Format::UnicodeMath, "├3[├2(║➓┤2)┤3]", "├3[├2(║➓┤2)┤3]"),
        (Format::UnicodeMath, "├0(x║☃y┤0)", "├0(x║☃y┤0)"),
        (
            Format::LaTeX,
            r"\bigl(\sum+\prime\bigr.",
            "├1(∑ +├0 ║′┤0  ┤1 ",
        ),
        (
            Format::LaTeX,
            r"\bigl(\sum=″_a\bigr.",
            "├1(∑ =├0 ║″┤0 _a┤1 ",
        ),
        (
            Format::LaTeX,
            r"\bigl({\sum+}\prime\prime^n\bigr.",
            "├1(〖∑ +〗 ′′^n┤1 ",
        ),
        (Format::UnicodeMath, "x⏞", "⏞x"),
        (Format::UnicodeMath, "x⏞+y", "⏞x+y"),
        (Format::UnicodeMath, "x⏟", "⏟x"),
    ];
    let config = Config::default();
    for (from, input, written) in cases {
        let source = convert(input, from, Format::MathML).unwrap();
        let parsed = match from {
            Format::LaTeX => mathema::from_latex(input),
            Format::MathML => mathema::from_mathml(input),
            _ => mathema::from_unicode_math(input),
        }
        .unwrap();
        for unicode in [
            convert(input, from, Format::UnicodeMath).unwrap(),
            parsed.to_unicode_math().unwrap(),
            write_expr(&parsed.expr(), Format::UnicodeMath, &config).unwrap(),
            write_compact_expr(parsed.compact_expr(), Format::UnicodeMath, &config).unwrap(),
        ] {
            assert_eq!(unicode, written, "{input}");
            let reread = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
            let expected = match from {
                // Names read back split into their letters and symbols, and
                // the text recovered from a bracket takes the prime.
                Format::MathML if input.contains("b(") => "mi(a) mi(b) mtext((′)".to_owned(),
                Format::MathML => "mi(a) mtext(x\\┤)".to_owned(),
                // The text reads back as one.
                _ if input.contains("sin") => "mtext((sin)".to_owned(),
                _ => support::structure(&source),
            };
            assert_eq!(support::structure(&reread), expected, "{input}: {unicode}");
        }
    }
    // A separator glyph outside a pair after a symbol the reader keeps as
    // text is part of that text, not marks it would show.
    assert_eq!(
        convert("├0║☃║0┤", Format::UnicodeMath, Format::UnicodeMath).unwrap(),
        "☃0"
    );
}

/// Writes `input` on every route (one-shot, builder, heap and compact
/// writer), checks that each writes the same, and returns that.
fn written_on_every_route(input: &str, from: Format) -> String {
    use mathema::{Config, write_compact_expr, write_expr};
    let parsed = match from {
        Format::LaTeX => mathema::from_latex(input),
        Format::MathML => mathema::from_mathml(input),
        _ => mathema::from_unicode_math(input),
    }
    .unwrap();
    let config = Config::default();
    let one_shot = convert(input, from, Format::UnicodeMath).unwrap();
    for unicode in [
        parsed.to_unicode_math().unwrap(),
        write_expr(&parsed.expr(), Format::UnicodeMath, &config).unwrap(),
        write_compact_expr(parsed.compact_expr(), Format::UnicodeMath, &config).unwrap(),
    ] {
        assert_eq!(unicode, one_shot, "{input}");
    }
    one_shot
}

/// Round 11 of review: a script on nothing written apart has a base of two
/// empty atoms (`〖\u{200B}\u{200B}〗^m`), and primes after an n-ary operator
/// with an operator n-aryand are between null sides (`├0 ║′┤0 `): both are
/// spaced as ordinary atoms and nest no deeper than the source, so output at
/// the depth limit reads back. A quoted name is not broken as a function
/// name, a mark the reader would put on a separator's glyph is a separator
/// glyph of its own, and text that holds a function name is quoted.
#[test]
fn round_eleven_spellings_read_back_on_every_route() {
    let cases = [
        (
            Format::LaTeX,
            r"{{}^m\tiny}\text{t}",
            "〖\u{200B}\u{200B}〗^m \"t\"",
        ),
        (
            Format::LaTeX,
            r"{}^i{}^j{{}^m\tiny}\text{t}",
            "〖\u{200B}\u{200B}〗^i〖\u{200B}\u{200B}〗^j〖\u{200B}\u{200B}〗^m \"t\"",
        ),
        (
            Format::LaTeX,
            r"+{{}^m\Large}a",
            "+〖\u{200B}\u{200B}〗^m a",
        ),
        (Format::LaTeX, r"{{}_m\tiny}1", "〖\u{200B}\u{200B}〗_m 1"),
        (Format::LaTeX, r"\sqrt{\sum+\prime}", "√(∑ +├0 ║′┤0 )"),
        (Format::LaTeX, r"\sum+\prime_a", "∑ +├0 ║′┤0 _a"),
        (Format::LaTeX, r"\sum+\prime\frac{a}{b}", "∑ +├0 ║′┤0  a/b"),
        (Format::LaTeX, r"\sum+{\tiny}\prime", "∑ +├0 ║′┤0 "),
        (Format::LaTeX, r"\sum+\prime", "∑ +├0 ║′┤0 "),
        // An empty group is an atom (U+200B) the prime follows.
        (Format::LaTeX, r"\sum+{}\prime", "∑ +\u{200B} ′"),
        (
            Format::MathML,
            "<math><mi>a</mi><mi>ln^</mi></math>",
            "a\"ln^\"",
        ),
        (
            Format::MathML,
            "<math><mi>a</mi><mi>ln☃^</mi></math>",
            "a\"ln☃^\"",
        ),
        (Format::LaTeX, "(║\u{301})", "├0(║║║\u{301}┤0)"),
        (
            Format::LaTeX,
            "\\begin{matrix}(║\u{301})&x\\end{matrix}",
            "■(├0(║║║\u{301}┤0)&x)",
        ),
        (Format::UnicodeMath, "├0(║⁺┤0)", "├0(║⁺┤0)"),
        (
            Format::LaTeX,
            r"\mathrm{\text{(}\mathrm{\mathrm{\text{sin}}}}",
            "\"(\"\"sin\"",
        ),
        (
            Format::LaTeX,
            r"\mathrm{\text{(}\textcolor{red}{\mathrm{\text{sin}}}}",
            "\"(\"✎(red&\"sin\")",
        ),
    ];
    for (from, input, written) in cases {
        let unicode = written_on_every_route(input, from);
        assert_eq!(unicode, written, "{input}");
        let source = convert(input, from, Format::MathML).unwrap();
        let reread = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
        let expected = match from {
            // A name reads back as text, and the text as one.
            Format::MathML => {
                let name = input.strip_prefix("<math><mi>a</mi><mi>").unwrap();
                format!(
                    "mi(a) mtext({})",
                    name.strip_suffix("</mi></math>").unwrap()
                )
            },
            _ if input.contains(r"\mathrm{\mathrm") => "mtext((sin)".to_owned(),
            // The source's prescript of what follows is the script on
            // nothing it was written as.
            _ if input.contains(r"\tiny}\text") => support::structure(&source).replace(
                "mmultiscripts(mtext(t) mprescripts() none() mi(m))",
                "msup(mrow() mi(m)) mtext(t)",
            ),
            _ => support::structure(&source),
        };
        if !input.contains(r"\tiny}1") && !input.contains(r"\Large}a") {
            assert_eq!(support::structure(&reread), expected, "{input}: {unicode}");
        }
        // The name read back as text is written apart from the letter, and
        // texts read back as one are written as one.
        if from != Format::MathML && !input.contains(r"\mathrm{\mathrm") {
            assert_eq!(unicode_math(&unicode), unicode, "{input}: saved again");
        }
    }
}

/// Output of an input near the depth limit reads back, or the write fails as
/// too deep: primes after an n-ary operator nest no deeper than the source,
/// and the base of a script on nothing is written only where a bound on
/// the depth of the reader proves there is room for it.
#[test]
fn round_eleven_output_at_the_depth_limit_reads_back() {
    // Inputs this deep need more than a test thread's stack in debug builds.
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            let config = Config::default();
            let nested = format!("{}i{}", "(".repeat(63), ")".repeat(63));
            for input in [
                format!(r"z^{{\sum+\prime_{{{nested}}}}}"),
                format!(r"z^{{{{}}^{{{nested}}}{{}}^j{{\tiny{{}}^m}}a}}"),
            ] {
                let result = mathema::from_latex(&input).unwrap();
                written_within(&result, &config);
            }
            // A script on nothing takes the base of two empty atoms where
            // there is room; near the limit the write may fail, but never
            // reads with the letter after it as a base.
            for depth in [30, 124, 125] {
                for wrap in [r"\sqrt{", r"x^{", r"\frac{"] {
                    let close = if wrap == r"\frac{" { "}{b}" } else { "}" };
                    let input = format!(
                        r"{}{{{{}}^m\tiny}}a{}",
                        wrap.repeat(depth),
                        close.repeat(depth)
                    );
                    let result = mathema::from_latex(&input).unwrap();
                    let unicode = written_within(&result, &config);
                    if depth == 30 {
                        let unicode = unicode.as_deref().expect("written");
                        assert!(unicode.contains("〖\u{200B}\u{200B}〗^m a"), "{unicode}");
                    }
                    if let Some(unicode) = unicode {
                        let reread = convert(&unicode, Format::UnicodeMath, Format::MathML);
                        assert!(!reread.unwrap().contains("mprescripts"), "{unicode}");
                    }
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Writes `result` under `config` on every route (builder, heap and compact
/// writer), checks that each writes the same, and returns it. Output that is
/// written reads back within the configured depth, and its reading written
/// again is the same; a write that is not fails as too deep.
fn written_within(result: &mathema::ConvertResult, config: &Config) -> Option<String> {
    use mathema::{write_compact_expr, write_expr};
    let builder = result.to_unicode_math_with(config);
    for written in [
        write_expr(&result.expr(), Format::UnicodeMath, config),
        write_compact_expr(result.compact_expr(), Format::UnicodeMath, config),
    ] {
        assert_eq!(
            written.as_ref().map_err(ToString::to_string),
            builder.as_ref().map_err(ToString::to_string)
        );
    }
    match builder {
        Ok(unicode) => {
            let reread = mathema::from_unicode_math_with(&unicode, config)
                .unwrap_or_else(|error| panic!("{unicode}: {error}"));
            let again = reread
                .to_unicode_math_with(config)
                .unwrap_or_else(|error| panic!("{unicode}: saved again: {error}"));
            assert_eq!(again, unicode, "saved again");
            Some(unicode)
        },
        Err(error) => {
            assert!(
                matches!(
                    error,
                    mathema::Error::LimitExceeded {
                        kind: mathema::LimitKind::Depth,
                        ..
                    }
                ),
                "{error}"
            );
            None
        },
    }
}

/// A long chain of scripts on nothing before a dropped size is written in
/// linear time: each is grouped, and each reads back on its own base.
#[test]
fn round_eleven_long_script_chains_read_back() {
    let count = 4096;
    let input = format!(r"{}{{\tiny{{}}^m}}a", "{}^i".repeat(count));
    let unicode = written_on_every_route(&input, Format::LaTeX);
    assert_eq!(unicode.matches("〖\u{200B}\u{200B}〗^").count(), count + 1);
    let reread = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
    assert_eq!(reread.matches("<msup>").count(), count + 1);
    assert!(!reread.contains("mprescripts"));
}

/// The spellings of round 11 draw as their sources do: ordinary atoms, not
/// inner ones set apart by a thin space.
#[cfg(feature = "render")]
#[test]
fn round_eleven_spellings_keep_ordinary_spacing() {
    let width = |mathml: &str| {
        let svg = convert(mathml, Format::MathML, Format::Svg).unwrap();
        let start = svg.find("width=\"").unwrap() + 7;
        svg[start..start + svg[start..].find('"').unwrap()].to_owned()
    };
    for input in [
        r"{{}^m\tiny}\text{t}",
        r"{}^i{}^j{{}^m\tiny}\text{t}",
        r"\sqrt{\sum+\prime}",
        r"\sqrt{\sum+\prime\prime\prime}",
        r"\sum+\prime_a",
        r"\sum+\prime\prime^n",
        r"\sum+{\tiny}\prime",
    ] {
        let source = convert(input, Format::LaTeX, Format::MathML)
            .unwrap()
            .replace("display=\"block\"", "display=\"inline\"");
        let unicode = convert(input, Format::LaTeX, Format::UnicodeMath).unwrap();
        let reread = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
        assert_eq!(width(&reread), width(&source), "{input}: {unicode}");
    }
}

/// A script on nothing shared by a shallow and a deep path of a compact
/// expression keeps its own base at each: the bound on the depth of the
/// reader follows each path, so the output reads back or the write fails.
#[test]
fn round_twelve_shared_scripts_keep_their_bases() {
    use mathema::ast::{DisplayStyle, arena::AstArena};
    use mathema::{CompactExpr, CompactNode, NodeId, write_compact_expr};
    fn row(arena: &mut AstArena, nodes: &[NodeId]) -> NodeId {
        let span = arena.push_children(nodes).unwrap();
        arena.push_node(CompactNode::Row(span))
    }
    fn script(arena: &mut AstArena, name: &str) -> NodeId {
        let base = row(arena, &[]);
        let name = arena.push_str(name);
        let sup = arena.push_node(CompactNode::Identifier(name));
        arena.push_node(CompactNode::superscript(base, sup))
    }
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            for depth in [8, 30, 124, 125, 126, 127] {
                for shared in [false, true] {
                    let mut arena = AstArena::new();
                    let i = script(&mut arena, "i");
                    let m = script(&mut arena, "m");
                    let switch = arena.push_node(CompactNode::SizeScale(0));
                    let switched = row(&mut arena, &[switch, m]);
                    let mut deep = if shared { i } else { script(&mut arena, "i") };
                    for _ in 0..depth {
                        deep = row(&mut arena, &[deep]);
                    }
                    let roots = arena.push_children(&[i, switched, deep]).unwrap();
                    let expr = CompactExpr::new(arena, roots, DisplayStyle::Inline);
                    let written =
                        write_compact_expr(&expr, Format::UnicodeMath, &Config::default());
                    let unicode = match written {
                        Ok(unicode) => unicode,
                        Err(mathema::Error::LimitExceeded {
                            kind: mathema::LimitKind::Depth,
                            ..
                        }) if depth > 30 => continue,
                        Err(error) => panic!("{depth} {shared}: {error}"),
                    };
                    let reread = convert(&unicode, Format::UnicodeMath, Format::MathML)
                        .unwrap_or_else(|error| panic!("{depth} {shared}: {unicode}: {error}"));
                    assert_eq!(
                        reread.matches("<msup>").count(),
                        3,
                        "{depth} {shared}: {unicode}"
                    );
                    assert!(
                        !reread.contains("mprescripts"),
                        "{depth} {shared}: {unicode}"
                    );
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// A script on nothing is written so that its output reads back within the
/// configured depth limit, not only the default one, or the write fails.
#[test]
fn round_twelve_grouped_bases_respect_the_configured_depth() {
    let mut written_at = Vec::new();
    for depth in 2..16 {
        let config = Config::default().with_max_depth(depth);
        let Ok(parsed) = mathema::from_latex_with(r"{{}^m\tiny}a", &config) else {
            continue;
        };
        if written_within(&parsed, &config).is_some() {
            written_at.push(depth);
        }
    }
    // Each depth limit past the first written one writes too.
    let first = written_at[0];
    assert!(first <= 12, "{written_at:?}");
    assert_eq!(written_at, (first..16).collect::<Vec<_>>());
    // Inside growing fences at the default limit.
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            for pairs in [30, 124, 125] {
                let input = format!(
                    r"{}{{{{}}^m\tiny}}a{}",
                    r"\left(".repeat(pairs),
                    r"\right)".repeat(pairs)
                );
                let result = mathema::from_latex(&input).unwrap();
                let unicode = written_within(&result, &Config::default());
                assert!(unicode.is_some() || pairs > 30, "{pairs}");
                if let Some(unicode) = unicode {
                    let reread = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
                    assert!(reread.contains("<mi>a</mi>"), "{pairs}: {unicode}");
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Round 12: text next to quoted text, nested text, a struck mark and an
/// ordinary operator in a pair of fixed size keep their characters and
/// classes on every route.
#[test]
fn round_twelve_spellings_read_back_on_every_route() {
    for (input, from, written, reread) in [
        (
            r"\mathrm{☃\rm\text{ln}}",
            Format::LaTeX,
            "\"☃\"\"ln\"",
            "<mtext>☃ln</mtext>",
        ),
        (
            r"\mathrm{☃\mathrm{\text{sin}}}",
            Format::LaTeX,
            "\"☃\"\"sin\"",
            "<mtext>☃sin</mtext>",
        ),
        (
            r"☃\text{ln}",
            Format::LaTeX,
            "\"☃\" \"ln\"",
            "<mtext>☃ln</mtext>",
        ),
        (
            r"\mathrm{\text{(}\mathrm{\text{x}}}",
            Format::LaTeX,
            "\"(\"\"x\"",
            "<mtext>(x</mtext>",
        ),
        (
            "(║\u{338}\u{301})",
            Format::LaTeX,
            "├0(║║║\u{338}║\u{301}┤0)",
            "<mo>\u{338}</mo>",
        ),
        (
            "├0(x║+║\u{301}┤0)",
            Format::UnicodeMath,
            "├0(x║+║\u{301}┤0)",
            "lspace=\"0em\"",
        ),
        // A fence side before quoted text stays a fence side.
        (
            r"\bigl(\text{t}",
            Format::LaTeX,
            "├1(┤  \"t\"",
            "<mtext>t</mtext>",
        ),
        (
            r"\mathrm{x☃\rm\text{ln}}",
            Format::LaTeX,
            "x\"☃\"\"ln\"",
            "<mtext>☃ln</mtext>",
        ),
        // Bare text next to quoted text is quoted too, whatever is between.
        (
            r"\mathrm{☃9\rm\text{ln}}",
            Format::LaTeX,
            "\"☃\"9\"ln\"",
            "<mtext>☃</mtext><mn>9</mn><mtext>ln</mtext>",
        ),
        (
            r"\backslash\mathrm{☃\rm\text{ln}}",
            Format::LaTeX,
            "\\\\\"☃\"\"ln\"",
            "<mtext>☃ln</mtext>",
        ),
        (
            r"\mathrm{☃\&\rm\text{ln}}",
            Format::LaTeX,
            "\"☃\"\\&\"ln\"",
            "<mtext>☃</mtext><mo>&amp;</mo><mtext>ln</mtext>",
        ),
        (
            "\\mathrm{☃\"\\rm\\text{ln}}",
            Format::LaTeX,
            "\"☃\"\\\"\"ln\"",
            "<mtext>☃</mtext><mo>&quot;</mo><mtext>ln</mtext>",
        ),
        (
            "\\mathrm{☃\u{200B}\\rm\\text{ln}}",
            Format::LaTeX,
            "\"☃\u{200B}\"\"ln\"",
            "<mtext>☃\u{200B}ln</mtext>",
        ),
    ] {
        let unicode = written_on_every_route(input, from);
        assert_eq!(unicode, written, "{input}");
        let back = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
        assert!(back.contains(reread), "{input}: {back}");
        // Saved again, it may join quoted text (`"☃ln"`), and reads the same.
        let again = convert(&unicode_math(&unicode), Format::UnicodeMath, Format::MathML).unwrap();
        assert_eq!(again, back, "{input}");
    }
}

#[test]
fn round_thirteen_failed_classification_is_not_kept() {
    use mathema::RequestControl;
    // Stopped while the writer asks the reader how it takes `☃`: the
    // request fails, and no answer of that stopped read is kept for later
    // requests on the thread. Each budget starts on a thread of its own,
    // where nothing is known yet.
    for work in 0..64 {
        std::thread::spawn(move || {
            let result = mathema::from_latex(r"\mathrm{☃\rm\text{ln}}").unwrap();
            let stopped = RequestControl::with_max_work(work).scope(|| result.to_unicode_math());
            if let Ok(unicode) = stopped {
                assert_eq!(unicode, "\"☃\"\"ln\"", "{work}");
            }
            for _ in 0..2 {
                assert_eq!(result.to_unicode_math().unwrap(), "\"☃\"\"ln\"", "{work}");
            }
        })
        .join()
        .unwrap();
    }
}

#[test]
fn round_thirteen_too_deep_output_keeps_its_scripts_or_fails() {
    for (input, depth) in [
        (r"{{}^m\tiny}a+((i))", 3),
        (r"{{}^i\tiny}a+({{}^m\tiny}b)", 2),
        (r"{{}^m\tiny}a+\frac{\frac{x}{y}}{z}", 2),
    ] {
        // Output the reader may not take within the depth is an error; no
        // other spelling (brackets written flat, `\(`) is tried.
        let config = Config::default().with_max_depth(depth);
        let result = mathema::from_latex_with(input, &config).unwrap();
        assert_eq!(written_within(&result, &config), None, "{input}");
        // Within the default limit, each script on nothing reads back on
        // its own base and leads nothing (`a` and `b` no base of a
        // prescript).
        let config = Config::default();
        let unicode = written_within(&result, &config).unwrap();
        assert!(!unicode.contains('\\'), "{unicode}");
        let back = mathema::from_unicode_math(&unicode).unwrap();
        let back = back.to_mathml().unwrap();
        let source = result.to_mathml().unwrap();
        assert_eq!(
            back.matches("<msup>").count(),
            source.matches("<msup>").count()
        );
        assert!(!back.contains("mprescripts"), "{input}: {back}");
        assert!(
            back.contains("</msup><mi>a</mi><mo>+</mo>"),
            "{input}: {back}"
        );
    }
}

/// Round 14: every write that succeeds, at any depth limit, reads back
/// within that limit, and its reading written again is the same output.
/// A sum of absolute values is no deeper for its bars, and a script on a
/// closing bracket closes it.
#[test]
fn round_fourteen_written_output_reads_back_and_saves_again() {
    let terms = |term: &str| {
        (1..=32)
            .map(|i| term.replace('#', &i.to_string()))
            .collect::<Vec<_>>()
            .join("+")
    };
    let inputs = [
        r"{{}^m\tiny}a".to_owned(),
        r"{{}^m\tiny}a+((i))".to_owned(),
        r"{{}^i\tiny}a+({{}^m\tiny}b)".to_owned(),
        r"{}^i{}^j{{}^m\tiny}\text{t}".to_owned(),
        r"x^{{{}^m\tiny}a}+\frac{{{}^m\tiny}a}{(b)}".to_owned(),
        r"{{}^m\tiny}a+|x|+|y+|z||".to_owned(),
        r"\mathrm{{{}^2\tiny}\text{t}}".to_owned(),
        format!(
            r"{{\scriptstyle{{}}^{{14}}}}\mathrm{{C}}+{}",
            terms("|x_{#}|")
        ),
        format!(
            r"{{\scriptstyle{{}}^{{14}}}}\mathrm{{C}}+{}",
            terms("(x_{#}+1)^2")
        ),
        format!(
            r"{{\scriptstyle{{}}^{{14}}}}\mathrm{{C}}+{}",
            terms("|x_{#}|^2")
        ),
    ];
    for input in &inputs {
        let parsed = mathema::from_latex(input).unwrap();
        // Shallow sums are written at the default limit.
        written_within(&parsed, &Config::default()).expect(input);
        for depth in 1..24 {
            let config = Config::default().with_max_depth(depth);
            if let Ok(parsed) = mathema::from_latex_with(input, &config) {
                written_within(&parsed, &config);
            }
        }
    }
}

#[test]
fn round_thirteen_styled_scripts_on_nothing_lead_nothing() {
    for (input, written, reread) in [
        (
            r"\mathrm{{{}^2\tiny}\text{t}}",
            "〖\u{200B}\u{200B}〗^2 \"t\"",
            "<mn>2</mn></msup><mtext>t</mtext>",
        ),
        (
            r"\mathrm{x{{}_i\tiny}y}",
            "x〖\u{200B}\u{200B}〗_i y",
            "<mi>i</mi></msub><mi>y</mi>",
        ),
    ] {
        let unicode = convert(input, Format::LaTeX, Format::UnicodeMath).unwrap();
        assert_eq!(unicode, written, "{input}");
        let back = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
        assert!(back.contains(reread), "{input}: {back}");
        assert!(!back.contains("mprescripts"), "{input}: {back}");
    }
}

#[test]
fn round_thirteen_separator_marked_operator_is_not_reported() {
    let result = mathema::from_unicode_math("├0(x║+║\u{301}┤0)").unwrap();
    let (unicode, diagnostics) = result.to_unicode_math_with_diagnostics().unwrap();
    assert_eq!(unicode, "├0(x║+║\u{301}┤0)");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn round_thirteen_bare_text_is_quoted_at_any_offset() {
    // The writer scans its output eight bytes at a time: bare text, quotes
    // and escapes are found wherever they fall.
    for pad in 1..24 {
        let lead = "a".repeat(pad);
        for (input, written) in [
            (
                format!(r"{lead}\mathrm{{☃\rm\text{{ln}}}}"),
                format!("{lead}\"☃\"\"ln\""),
            ),
            (
                format!(r"\text{{{lead}}}\backslash\mathrm{{☃\rm\text{{ln}}}}"),
                format!("\"{lead}\"\\\\\"☃\"\"ln\""),
            ),
            (
                format!(r#"\text{{{lead}"}}+\mathrm{{☃9\rm\text{{ln}}}}"#),
                format!("\"{lead}\\\"\"+\"☃\"9\"ln\""),
            ),
        ] {
            let unicode = convert(&input, Format::LaTeX, Format::UnicodeMath).unwrap();
            assert_eq!(unicode, written, "{input}");
            let back = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
            assert!(back.contains("<mtext>☃"), "{input}: {back}");
        }
    }
}

#[test]
fn round_thirteen_empty_atoms_take_three_levels() {
    // Two empty atoms never read below a depth limit of three, and the
    // writer gives none there.
    let reads = |depth| {
        mathema::from_unicode_math_with(
            "〖\u{200B}\u{200B}〗^m a",
            &Config::default().with_max_depth(depth),
        )
        .is_ok()
    };
    assert!(!reads(2));
    assert!(reads(3));
    for depth in 2..3 {
        let config = Config::default().with_max_depth(depth);
        let result = mathema::from_latex_with(r"{{}^m\tiny}a", &config).unwrap();
        assert_eq!(written_within(&result, &config), None);
    }
}

#[test]
fn round_thirteen_byte_limits_never_change_the_spelling() {
    use mathema::CompactExpr;
    // Under every byte limit the output is that of none, or an output
    // limit error, and one that fits exactly is written.
    let mut cases = Vec::new();
    for (input, depth) in [
        (r"{{}^m\tiny}a", 12),
        (r"{{}^m\tiny}a", 128),
        (r"{{}^m\tiny}a+((i))", 12),
        (r"{{}^m\tiny}a+((i))", 128),
        (r"{{}^i\tiny}a+({{}^m\tiny}b)", 12),
        (r"{{}^i\tiny}a+({{}^m\tiny}b)", 128),
    ] {
        let config = Config::default().with_max_depth(depth);
        let result = mathema::from_latex_with(input, &config).unwrap();
        cases.push((input.to_owned(), config, result.compact_expr().clone()));
    }
    // A compact expression that writes a list of its nodes twice, which a
    // write counts at each use (round 14).
    for depth in [12, 128] {
        let config = Config::default().with_max_depth(depth);
        let result = mathema::from_latex_with(r"{{}^m\tiny}a+((x))", &config).unwrap();
        let expr = result.compact_expr();
        let mut arena = expr.arena.clone();
        let roots = arena.children(expr.roots).to_vec();
        let mut shared = roots.clone();
        shared.extend_from_slice(&roots[roots.len() - 5..]);
        let span = arena.push_children(&shared).unwrap();
        let mut dag = CompactExpr::new(arena, span, expr.display);
        dag.meta = expr.meta.clone();
        cases.push(("shared".to_owned(), config, dag));
    }
    for (input, config, expr) in cases {
        let write =
            |config: &Config| mathema::write_compact_expr(&expr, Format::UnicodeMath, config);
        let full = write(&config).unwrap_or_else(|error| panic!("{input}: {error}"));
        for limit in 0..full.len() + 3 {
            let limited = write(&config.with_max_output_bytes(Some(limit)));
            if limit >= full.len() {
                assert_eq!(limited.unwrap(), full, "{input} {limit}");
            } else {
                assert!(
                    matches!(limited, Err(mathema::Error::OutputLimit { limit: l, .. }) if l == limit),
                    "{input} {limit}: {limited:?}"
                );
            }
        }
    }
}

/// Round 14: quoting bare text before a run of empty atoms and finding the
/// pairs around marked symbols take time linear in the output: sixteen
/// times the input takes far less than 256 times as long. The small and
/// large inputs are timed in turn and the least of each kept, so that load
/// on the machine during one of them does not decide.
#[test]
fn round_fourteen_quotes_and_marked_pairs_scale_linearly() {
    let quoted = |n: usize| -> Box<dyn Fn()> {
        let input = format!(
            r"\mathrm{{☃{}x\rm\text{{a}}}}{}",
            "\u{200B}".repeat(n),
            r"+\text{a}".repeat(n)
        );
        let parsed = mathema::from_latex(&input).unwrap();
        let unicode = parsed.to_unicode_math().unwrap();
        assert!(unicode.starts_with("\"☃\""), "{}", &unicode[..16]);
        Box::new(move || {
            std::hint::black_box(parsed.to_unicode_math().unwrap());
        })
    };
    let marked = |n: usize| -> Box<dyn Fn()> {
        let input = format!(
            "<math>{}</math>",
            "<mo>(</mo><mo>a</mo><mo>)</mo>".repeat(n)
        );
        let parsed = mathema::from_mathml(&input).unwrap();
        Box::new(move || {
            std::hint::black_box(parsed.to_unicode_math_with_diagnostics().unwrap());
        })
    };
    let time = |run: &dyn Fn()| {
        let start = std::time::Instant::now();
        run();
        start.elapsed().as_nanos().max(1)
    };
    for (name, build) in [
        ("quoted", &quoted as &dyn Fn(usize) -> Box<dyn Fn()>),
        ("marked", &marked),
    ] {
        let (small_run, large_run) = (build(256), build(4096));
        let (mut small, mut large) = (u128::MAX, u128::MAX);
        for _ in 0..9 {
            small = small.min(time(&*small_run));
            large = large.min(time(&*large_run));
        }
        assert!(
            large < 64 * small,
            "{name}: {small} ns for 256, {large} ns for 4096"
        );
    }
}

#[test]
fn escaped_bases_keep_their_brackets_before_quoted_text() {
    for input in [
        r"\overbracket{(}\text{e}",
        r"\underbracket{[}\text{e}",
        r"\backslash\overbracket{(}\text{e}",
    ] {
        let written = written_on_every_route(input, Format::LaTeX);
        let back = convert(&written, Format::UnicodeMath, Format::LaTeX).unwrap();
        assert_eq!(back, convert(input, Format::LaTeX, Format::LaTeX).unwrap());
        assert_eq!(unicode_math(&written), written);
    }
}

/// Round 14: a structure sign that takes no operand where it is written
/// (`■` before no bracket, `┬` after no base) and a character after an
/// escaped `║` start text the reader keeps to the end of the list: they are
/// quoted, never shown with the quotes of the text after them.
#[test]
fn round_fourteen_literal_prefixes_before_quoted_text_are_quoted() {
    for (input, written, reread) in [
        (
            r"\mathrm{■\rm\text{x}}",
            r#"\■"x""#,
            "<mi>■</mi><mtext>x</mtext>",
        ),
        (
            r"\mathrm{║☃\rm\text{x}}",
            r#"\║"☃""x""#,
            "<mi>║</mi><mtext>☃</mtext><mtext>x</mtext>",
        ),
        (
            r"■\mathrm{☃\rm\text{ln}}",
            r#"\■"☃""ln""#,
            "<mi>■</mi><mtext>☃</mtext><mtext>ln</mtext>",
        ),
        (
            r"█\mathrm{☃\rm\text{ln}}",
            r#""█☃""ln""#,
            "<mtext>█☃</mtext><mtext>ln</mtext>",
        ),
        (
            r"✎\mathrm{☃\rm\text{ln}}",
            r#""✎☃""ln""#,
            "<mtext>✎☃</mtext><mtext>ln</mtext>",
        ),
        (
            r"┬\mathrm{☃\rm\text{ln}}",
            r#""┬☃""ln""#,
            "<mtext>┬☃</mtext><mtext>ln</mtext>",
        ),
        (
            r"┴\mathrm{☃\rm\text{ln}}",
            r#""┴☃""ln""#,
            "<mtext>┴☃</mtext><mtext>ln</mtext>",
        ),
        // Where they take an operand they are structure, not text.
        (
            r"\boxed{\text{x}}",
            r#"▭("x")"#,
            "<menclose notation=\"box\"><mtext>x</mtext>",
        ),
        (
            r"\mathrm{☃\rm\text{ln}}+\textcolor{red}{\text{x}}",
            r#""☃""ln"+✎(red&"x")"#,
            "<mstyle mathcolor=\"red\"><mtext>x</mtext></mstyle>",
        ),
        (
            r"\mathrm{☃\rm\text{ln}}+\begin{matrix}\text{x}&y\end{matrix}",
            r#""☃""ln"+■("x"&y)"#,
            "<mtd columnalign=\"center\"><mtext>x</mtext></mtd>",
        ),
        (
            r"\mathrm{☃\rm\text{ln}}+\overset{\text{x}}{a}",
            r#""☃""ln"+a┴"x""#,
            "<mover><mi>a</mi><mtext>x</mtext></mover>",
        ),
    ] {
        let unicode = written_on_every_route(input, Format::LaTeX);
        assert_eq!(unicode, written, "{input}");
        // Adjacent texts may read back as one.
        let back = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
        let joined = |mathml: &str| mathml.replace("</mtext><mtext>", "");
        assert!(joined(&back).contains(&joined(reread)), "{input}: {back}");
        assert!(!back.contains("&quot;"), "{input}: {back}");
    }
}

/// Round 14: an over- or underscript sign after an operator and a space
/// still binds to the operator, which the reader takes with the space: it
/// is never quoted as text.
#[test]
fn round_fourteen_spaced_signs_after_operators_stay_bounds() {
    for input in ["∏┬i▒′", "∑┬( \"(\" ′)q", "a+┬\"x\"", "∫┴b x"] {
        let unicode = written_on_every_route(input, Format::UnicodeMath);
        assert!(
            !unicode.contains("\"┬\"") && !unicode.contains("\"┴\""),
            "{input}: {unicode}"
        );
        let source = convert(input, Format::UnicodeMath, Format::MathML).unwrap();
        let reread = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
        assert_eq!(reread, source, "{input}: {unicode}");
    }
}

/// Round 14: a combining mark of its own after a symbol the reader keeps as
/// text is no accent on that symbol once it is quoted: the two are written
/// between null sides (`├0 ║☃║́┤0 `), which read back as both symbols.
#[test]
fn round_fourteen_marks_after_text_symbols_stay_marks() {
    for symbol in ['☃', '☀', '\u{10FFFF}'] {
        for input in [
            format!("├0║{symbol}║\u{301}┤┤0)"),
            format!("├0 ║{symbol}║\u{301}┤0 \"┤0)\""),
            format!("├0 ║{symbol}║\u{301}┤0 \"x\""),
        ] {
            let unicode = written_on_every_route(&input, Format::UnicodeMath);
            assert!(
                unicode.starts_with(&format!("├0 ║{symbol}║\u{301}┤0 ")),
                "{input}: {unicode}"
            );
            let source = convert(&input, Format::UnicodeMath, Format::MathML).unwrap();
            let reread = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
            assert_eq!(reread, source, "{input}: {unicode}");
            assert!(!reread.contains("<mover"), "{input}: {reread}");
            assert_eq!(unicode_math(&unicode), unicode, "{input}: saved again");
            #[cfg(feature = "render")]
            {
                let svg = |mathml: &str| convert(mathml, Format::MathML, Format::Svg).unwrap();
                assert_eq!(svg(&reread), svg(&source), "{input}: {unicode}");
            }
        }
    }
}

#[test]
fn a_literal_backslash_does_not_escape_the_base_of_a_combining_mark() {
    for input in [
        r"\backslash☃́",
        r"\backslash☃\char769",
        r"\backslash\backslash☃́",
    ] {
        let unicode = written_on_every_route(input, Format::LaTeX);
        assert!(unicode.ends_with(r"\\├0 ║☃║́┤0 "), "{unicode}");
        let (mathml, warnings) =
            mathema::convert_with_diagnostics(&unicode, Format::UnicodeMath, Format::MathML)
                .unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(
            mathml.contains(r"<mo>\</mo><mi>☃</mi><mo>́</mo>"),
            "{mathml}"
        );
        assert_eq!(unicode_math(&unicode), unicode);
    }
    // A letter in the same position keeps its separate fixed-size spelling.
    assert_eq!(unicode_math(r"\\├0 ║☃║ā┤0 "), r"\\☃├0 ║ā┤0 ");
}

/// Round 15: a compact list that holds one bracket many times nests the
/// reader at each one. The bound on the depth of the output counts each
/// listed child, not each node, so such a write either reads back within
/// its depth limit or fails as too deep.
#[test]
fn round_fifteen_repeated_brackets_count_at_each_use() {
    use mathema::CompactExpr;
    for (input, open) in [(r"{{}^m\tiny}a+(x)", "("), (r"{{}^m\tiny}a+[x]", "[")] {
        let result = mathema::from_latex(input).unwrap();
        let expr = result.compact_expr();
        let roots = expr.arena.children(expr.roots).to_vec();
        let n = roots.len();
        let (side, x, close) = (roots[n - 3], roots[n - 2], roots[n - 1]);
        for times in [1, 20, 40, 63, 64, 70, 120] {
            let mut listed = roots[..n - 3].to_vec();
            listed.extend(std::iter::repeat_n(side, times));
            listed.push(x);
            listed.extend(std::iter::repeat_n(close, times));
            let mut arena = expr.arena.clone();
            let span = arena.push_children(&listed).unwrap();
            let mut dag = CompactExpr::new(arena, span, expr.display);
            dag.meta = expr.meta.clone();
            for depth in [96, 128] {
                let config = Config::default().with_max_depth(depth);
                let written = mathema::write_compact_expr(&dag, Format::UnicodeMath, &config);
                match &written {
                    Ok(unicode) => {
                        let back = mathema::from_unicode_math_with(unicode, &config);
                        assert!(back.is_ok(), "{open}×{times} at {depth}: {back:?}");
                    },
                    Err(error) => assert!(
                        matches!(
                            error,
                            mathema::Error::LimitExceeded {
                                kind: mathema::LimitKind::Depth,
                                ..
                            }
                        ),
                        "{open}×{times} at {depth}: {error:?}"
                    ),
                }
                if times <= 20 {
                    assert!(written.is_ok(), "{open}×{times} at {depth}");
                }
            }
        }
    }
}

/// Round 16: a combining mark of its own after a character that starts text
/// is joined with that character between null sides once all is written,
/// never by changing output a caller still refers to: `{֚̂x}` (U+059A, then
/// U+0302) wrote `├0 ║` inside the character before a recorded offset and
/// panicked. Every route writes it, under every byte limit, and it reads
/// back as both symbols.
#[test]
fn round_sixteen_marks_after_text_never_move_earlier_output() {
    use mathema::{OutputLimits, RequestControl, convert_with_config_and_control_and_limits};
    for input in [
        "{\u{59A}\u{302}x}",
        "{\u{59A}\u{302}{{}}}",
        "\u{59A}\u{302}{{}}",
        "a+{\u{59A}\u{302}x}\\text{t}",
        "1.{\u{59A}\u{302}}\\text{kg}(.356)",
    ] {
        let unicode = convert(input, Format::LaTeX, Format::UnicodeMath).unwrap();
        assert!(
            unicode.contains("├0 ║\u{59A}║\u{302}┤0 "),
            "{input}: {unicode}"
        );
        let back = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
        assert!(!back.contains("<mover"), "{input}: {back}");
        assert_eq!(unicode_math(&unicode), unicode, "{input}: saved again");
        for limit in 0..unicode.len() + 2 {
            let written = convert_with_config_and_control_and_limits(
                input,
                Format::LaTeX,
                Format::UnicodeMath,
                &Config::default(),
                &RequestControl::new(),
                &OutputLimits::with_max_bytes(limit),
            );
            match written {
                Ok((text, _)) => assert_eq!(text, unicode, "{input} at {limit}"),
                Err(error) => assert!(
                    limit < unicode.len() && matches!(error, mathema::Error::OutputLimit { .. }),
                    "{input} at {limit}: {error:?}"
                ),
            }
        }
    }
}

/// Round 16: quoted text that holds what looks like a character and a mark
/// between null sides is text, never joined: only marks written bare are.
#[test]
fn round_sixteen_quoted_text_keeps_its_marks() {
    for (input, from, text) in [
        (
            "{\u{59A}\u{302}x}+\\text{☃├0 ║\u{301}┤0 }",
            Format::LaTeX,
            "☃├0 ║\u{301}┤0 ",
        ),
        (
            "├0║☃║\u{301}┤┤0)+\"☃├0 ║\u{301}┤0 \"",
            Format::UnicodeMath,
            "┤0)+\"☃├0 ║\u{301}┤0 \"",
        ),
        (
            "{\u{59A}\u{302}x}+\\text{\\textbackslash☃├0 ║\u{301}┤0 \"}",
            Format::LaTeX,
            "\\☃├0 ║\u{301}┤0 \"",
        ),
    ] {
        let unicode = convert(input, from, Format::UnicodeMath).unwrap();
        let source = convert(input, from, Format::MathML).unwrap();
        let back = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
        // MathML keeps spaces of text as no-break spaces.
        let spaced = |mathml: String| mathml.replace('\u{A0}', " ");
        let (source, back) = (spaced(source), spaced(back));
        let mtext = format!("<mtext>{}</mtext>", text.replace('"', "&quot;"));
        assert!(source.contains(&mtext), "{input}: {source} lacks {mtext}");
        assert!(back.contains(&mtext), "{input}: {unicode} reads {back}");
    }
}
