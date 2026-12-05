//! A script after an explicit empty group keeps that group as its base, as in
//! TeX, KaTeX and MathJax: `x{}_1` is x followed by an empty ordinary atom
//! carrying the subscript (set apart from x, with no italic correction or
//! kerning against it), not `x_1`. Leading scripts (`{}_1 x`) still belong to
//! the node after them.

#[cfg(feature = "render")]
#[path = "common/svg.rs"]
mod svg_compare;

use mathema::{Format, MathNode, convert, from_latex};

fn latex(input: &str) -> String {
    convert(input, Format::LaTeX, Format::LaTeX).unwrap()
}

/// The LaTeX of the parsed, normalized tree, without `convert`'s passes.
fn raw_latex(input: &str) -> String {
    use mathema::ast::normalize::normalize_compact_expr;
    use mathema::reader::Reader;
    use mathema::reader::latex::LatexReader;
    use mathema::writer::Writer;
    use mathema::writer::latex::LatexWriter;
    let config = mathema::Config::default();
    let mut parsed = LatexReader::parse_compact(input, &config).unwrap();
    normalize_compact_expr(&mut parsed.expr).unwrap();
    LatexWriter::write_compact(&parsed.expr, &config).unwrap()
}

fn mathml_body(input: &str) -> String {
    let mathml = convert(input, Format::LaTeX, Format::MathML).unwrap();
    let start = mathml.find('>').unwrap() + 1;
    let end = mathml.rfind("</math>").unwrap();
    mathml[start..end].to_owned()
}

/// Input, its LaTeX spelling, and its MathML.
const CASES: &[(&str, &str, &str)] = &[
    (
        r"x{}_1",
        r"x{}_{1}",
        "<mi>x</mi><msub><mrow></mrow><mn>1</mn></msub>",
    ),
    (
        r"x{}^2",
        r"x{}^{2}",
        "<mi>x</mi><msup><mrow></mrow><mn>2</mn></msup>",
    ),
    (
        r"x{}'",
        r"x{}^{\prime}",
        "<mi>x</mi><msup><mrow></mrow><mo>′</mo></msup>",
    ),
    (
        r"x {}_1^2",
        r"x{}_{1}^{2}",
        "<mi>x</mi><msubsup><mrow></mrow><mn>1</mn><mn>2</mn></msubsup>",
    ),
    (
        r"a+{}_1",
        r"a+{}_{1}",
        "<mi>a</mi><mo>+</mo><msub><mrow></mrow><mn>1</mn></msub>",
    ),
    (
        r"\left(x{}_1\right)",
        r"\left( x{}_{1} \right)",
        "<mrow><mo fence=\"true\">(</mo><mi>x</mi><msub><mrow></mrow><mn>1</mn></msub><mo fence=\"true\">)</mo></mrow>",
    ),
    (
        r"x{}_1\quad",
        r"x{}_{1}\quad ",
        "<mi>x</mi><msub><mrow></mrow><mn>1</mn></msub><mspace width=\"1em\"/>",
    ),
    (
        r"x\sideset{_1 {}_2}{}\sum",
        // `\sideset` reads as a group of its scripts and operator.
        r"x {{}_{1} {{}_{2}\sum}}",
        "<mi>x</mi><mrow><msub><mrow></mrow><mn>1</mn></msub><mmultiscripts><mo>∑</mo><mprescripts/><mn>2</mn><none/></mmultiscripts></mrow>",
    ),
];

#[test]
fn latex_keeps_the_empty_base() {
    for &(input, expected, _) in CASES {
        assert_eq!(latex(input), expected, "{input}");
        // Written unnormalized, as parsed, it means the same.
        let unnormalized = from_latex(input).unwrap().to_latex().unwrap();
        assert_eq!(latex(&unnormalized), expected, "{input} as {unnormalized}");
    }
}

#[test]
fn mathml_keeps_the_empty_base() {
    for &(input, _, expected) in CASES {
        assert_eq!(mathml_body(input), expected, "{input}");
    }
}

#[test]
fn latex_round_trip_is_stable() {
    for &(input, expected, _) in CASES {
        assert_eq!(latex(expected), expected, "{input}");
    }
}

/// No script ends up on x through any format and back.
#[test]
fn every_format_keeps_the_empty_base() {
    fn x_is_a_script_base(nodes: &[MathNode]) -> bool {
        nodes.iter().any(|node| match node {
            MathNode::Subscript { base, .. }
            | MathNode::Superscript { base, .. }
            | MathNode::SubSup { base, .. } => {
                matches!(**base, MathNode::Identifier(ref name) if name == "x")
            },
            MathNode::Row(children) => x_is_a_script_base(children),
            _ => false,
        })
    }
    for input in [
        r"x{}_1",
        r"x{}^2",
        r"x{}'",
        r"x {}_1^2",
        r"\ell{}^2",
        r"a+{}_1",
    ] {
        for format in [
            Format::MathML,
            Format::Omml,
            Format::Mtef,
            Format::UnicodeMath,
        ] {
            // The UnicodeMath reader reads no prime script back, with or
            // without an empty base (`x^′` is text, as `x'` is).
            if format == Format::UnicodeMath && input.contains('\'') {
                continue;
            }
            let written = convert(input, Format::LaTeX, format).unwrap();
            let back = convert(&written, format, Format::LaTeX).unwrap();
            assert_eq!(back, latex(input), "{input} via {format:?}");
            let nodes = from_latex(&back).unwrap().expr().nodes;
            assert!(!x_is_a_script_base(&nodes), "{input} via {format:?}");
        }
    }
}

/// The empty group between a node and its script is what keeps them apart:
/// without it, the script attaches to the node (also after white space).
#[test]
fn a_script_without_a_group_still_attaches() {
    assert_eq!(latex(r"x_1"), r"x_{1}");
    assert_eq!(latex(r"x '"), r"x^{\prime}");
}

#[test]
fn leading_scripts_still_lead_the_next_node() {
    assert_eq!(latex(r"{}_1 x"), r"{{}_{1}x}");
    // After a node and before another, the script leads the one after it.
    assert_eq!(latex(r"x{}_1 y"), r"x {{}_{1}y}");
    assert!(mathml_body(r"{}_1 x").starts_with("<mmultiscripts><mi>x</mi><mprescripts/>"));
    assert_eq!(latex(r"x={}^{14}_{6}C"), r"x= {{}_{6}^{14}C}");
}

/// The UnicodeMath spelling of an empty base is an empty invisible group;
/// `()` would read back as visible parentheses.
#[test]
fn unicode_math_writes_the_empty_base_as_an_invisible_group() {
    for (input, expected) in [
        (r"x{}_1", "x〖〗_1"),
        (r"\ell{}^2", "ℓ〖〗^2"),
        (r"a+{}_1", "a+〖〗_1"),
        (r"x {}_1^2", "x〖〗_1^2"),
    ] {
        let written = convert(input, Format::LaTeX, Format::UnicodeMath).unwrap();
        assert_eq!(written, expected, "{input}");
        let back = convert(&written, Format::UnicodeMath, Format::LaTeX).unwrap();
        assert_eq!(mathml_body(&back), mathml_body(input), "{input}");
    }
}

/// A script after an empty group is the empty group's after a function name
/// or big operator too, as in TeX: `\lim{}_x` sets x beside an empty atom,
/// not under lim (pdfLaTeX: 19.57pt against 13.89pt for `\lim_x`).
#[test]
fn operators_leave_a_script_after_an_empty_group_on_it() {
    for (input, written) in [
        (r"\lim{}_x", r"\lim{}_{x}"),
        (r"\max{}^2", r"\max{}^{2}"),
        (r"\operatorname{f}{}_1", r"\operatorname{f}{}_{1}"),
        (r"\mathop{T}{}_a", r"\mathop{T}{}_{a}"),
        (r"\lim{}_x a", r"\lim {{}_{x}a}"),
        (r"\sin{}^2 x", r"\sin {{}^{2}x}"),
    ] {
        assert_eq!(latex(input), written, "{input}");
        assert_eq!(latex(written), written, "{input}");
        assert_eq!(raw_latex(input), written, "{input}");
        assert_eq!(raw_latex(written), written, "{input}");
        let mathml = convert(input, Format::LaTeX, Format::MathML).unwrap();
        assert!(!mathml.contains("<munder>"), "{input}: {mathml}");
        assert!(
            mathml.contains("<msub><mrow></mrow>")
                || mathml.contains("<msup><mrow></mrow>")
                || mathml.contains("<mprescripts/>"),
            "{input}: {mathml}"
        );
    }
    assert_ne!(latex(r"\lim{}_x"), latex(r"\lim_x"));
}

/// `\relax`, `\nonumber` and `\notag` add nothing to TeX's list: a script
/// after them is the atom's before them, a limit of an operator too.
#[test]
fn scripts_see_through_what_adds_nothing_to_the_list() {
    for (input, written) in [
        (r"\lim\relax_x a", r"\lim_xa"),
        (r"\lim\relax\relax_x", r"\lim_x"),
        (r"\int\relax_a^b f", r"\int_a^b f"),
        (r"\det\nonumber^a", r"\det^a"),
        (r"\max\notag_b", r"\max_b"),
        (r"a\relax_b c", r"a_bc"),
        (r"x_a\relax^b", r"x_a^b"),
        (
            r"\begin{matrix}\lim\relax_x\end{matrix}",
            r"\begin{matrix} \lim_x \end{matrix}",
        ),
        // An empty group is an atom: the script stays on it.
        (r"\lim{}\relax_x", r"\lim{}_{x}"),
        (r"\lim{\relax}_x", r"\lim{}_{x}"),
    ] {
        assert_eq!(latex(input), written, "{input}");
        assert_eq!(raw_latex(input), written, "{input}");
        assert_eq!(latex(written), written, "{input}");
    }
    // The metadata is still reported as dropped.
    let lenient = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
    let read = mathema::from_latex_with(r"\det\nonumber^a", &lenient).unwrap();
    assert!(
        read.diagnostics().iter().any(|d| d
            .message
            .contains(r"\nonumber equation metadata was dropped")),
        "{:?}",
        read.diagnostics()
    );
}

#[cfg(feature = "render")]
#[test]
fn layout_keeps_the_empty_base() {
    let svg =
        |input: &str| svg_compare::drawing(convert(input, Format::LaTeX, Format::Svg).unwrap());
    // Only the second is under the slope of the letter.
    assert_ne!(svg(r"f{}_1"), svg(r"f_1"));
    assert_eq!(svg(r"x{}_1"), svg(r"x{}_{1}"));
}
