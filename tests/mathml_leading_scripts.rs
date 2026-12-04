//! MathML writes the tree it is given, and a script on nothing before the
//! node it leads as a leading script of that node (`mmultiscripts` with
//! `mprescripts`): with font sizes, in fences, from heap and compact trees,
//! as the normalized tree is written.

use mathema::ast::compact::CompactExpr;
use mathema::ast::{FencedItem, FontSize, NodeAttrs, Rational};
use mathema::writer::Writer;
use mathema::writer::mathml::MathmlWriter;
use mathema::{Config, Format, MathExpr, MathNode, convert, from_latex, from_mathml};

#[path = "support/unicode_math_roundtrip.rs"]
#[allow(dead_code)]
mod support;

fn sized(content: MathNode) -> MathNode {
    MathNode::Attributed {
        attrs: NodeAttrs::with_size(FontSize::Points(Rational::new(14, 1))),
        content: Box::new(content),
    }
}

fn id(name: &str) -> MathNode {
    MathNode::Identifier(name.into())
}

fn on_nothing() -> MathNode {
    MathNode::Superscript {
        base: Box::new(MathNode::Row(Vec::new())),
        sup: Box::new(id("n")),
    }
}

/// An invisible group (UnicodeMath `〖x y〗`), which a leading script leads
/// as a whole; a plain row is spliced and its first node led.
fn group() -> MathNode {
    MathNode::MathAtom {
        atom_type: mathema::ast::MathAtomType::Inner,
        content: Box::new(MathNode::Row(vec![id("x"), id("y")])),
    }
}

fn fenced(content: Vec<MathNode>) -> MathNode {
    MathNode::Fenced {
        open: "(".into(),
        close: ")".into(),
        content: content.into_iter().map(FencedItem::Element).collect(),
    }
}

/// Heap and compact trees are written alike, with the script leading the
/// group, and the MathML reads back as it is.
fn leads(nodes: Vec<MathNode>) -> String {
    let expr = MathExpr::inline(nodes);
    let config = Config::default();
    let heap = MathmlWriter::write(&expr, &config).unwrap();
    let compact =
        MathmlWriter::write_compact(&CompactExpr::from_math_expr(&expr).unwrap(), &config).unwrap();
    assert_eq!(heap, compact);
    assert!(heap.contains("<mprescripts/>"), "{heap}");
    assert!(!heap.contains("<msup><mrow></mrow>"), "{heap}");
    // The reading of it is written the same again.
    let again = from_mathml(&heap).unwrap().to_mathml().unwrap();
    let third = from_mathml(&again).unwrap().to_mathml().unwrap();
    assert_eq!(third, again, "{heap}");
    heap
}

#[test]
fn leading_scripts_with_sizes_and_in_fences() {
    leads(vec![on_nothing(), group()]);
    leads(vec![on_nothing(), sized(group())]);
    leads(vec![sized(on_nothing()), group()]);
    leads(vec![id("a"), sized(on_nothing()), sized(group()), id("b")]);
    leads(vec![fenced(vec![on_nothing(), group()])]);
    leads(vec![fenced(vec![id("a"), on_nothing(), sized(group())])]);
    leads(vec![sized(fenced(vec![sized(on_nothing()), group()]))]);
    let mathml = leads(vec![on_nothing(), fenced(vec![id("x")])]);
    assert!(mathml.starts_with("<math"), "{mathml}");
}

#[test]
fn mathsize_and_sized_latex_write_leading_scripts() {
    for mathml in [
        r#"<math><mstyle mathsize="120%"><msup><mrow/><mi>n</mi></msup><mrow><mi>x</mi><mi>y</mi></mrow></mstyle></math>"#,
        r#"<math><msup><mrow/><mi>n</mi></msup><mrow mathsize="2em"><mi>x</mi><mi>y</mi></mrow></math>"#,
    ] {
        let written = from_mathml(mathml).unwrap().to_mathml().unwrap();
        let normalized = convert(mathml, Format::MathML, Format::MathML).unwrap();
        let written = convert(&written, Format::MathML, Format::MathML).unwrap();
        assert_eq!(
            support::structure(&written),
            support::structure(&normalized),
            "{written}"
        );
    }
}

/// A xorshift generator.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Generated LaTeX in sizes and fences, with scripts on nothing before groups,
/// fences and matrices: the tree as it is and the normalized tree are written
/// as the same MathML.
#[test]
fn generated_sized_and_fenced_trees_are_written_as_normalized() {
    let pieces = [
        "{}^{n}",
        "{}_{2}",
        "{}_{i}^{j}",
        "{x y}",
        "(a)",
        r"\left(b\right)",
        r"\begin{matrix}a&b\end{matrix}",
        "x",
        r"\text{t}",
        r"\text{u}",
        "12",
        "+",
        r"\sum",
        r"\sin",
        r"{\small c d}",
        r"{\Large{}^{m}}",
        r"\left[ {}^{k} {e f} \right]",
    ];
    let mut random = Random(0x5DEE_CE66_D1CE_4E5B);
    for _ in 0..800 {
        let mut latex = String::new();
        for _ in 0..1 + random.next() % 6 {
            latex.push_str(pieces[(random.next() % pieces.len() as u64) as usize]);
        }
        let latex = match random.next() % 3 {
            0 => format!(r"{{\small {latex}}}"),
            1 => format!(r"\left( {latex} \right)"),
            _ => latex,
        };
        let Ok(read) = from_latex(&latex) else {
            continue;
        };
        // The tree as read, from the public compact writer: `to_mathml`
        // writes it normalized, as `convert` does.
        let written = MathmlWriter::write_compact(read.compact_expr(), &Config::default()).unwrap();
        let normalized = convert(&latex, Format::LaTeX, Format::MathML).unwrap();
        let heap = MathmlWriter::write(&read.expr(), &Config::default()).unwrap();
        assert_eq!(heap, written, "{latex}");
        let (written, normalized) = (
            convert(&written, Format::MathML, Format::MathML).unwrap(),
            convert(&normalized, Format::MathML, Format::MathML).unwrap(),
        );
        assert_eq!(
            support::structure(&written),
            support::structure(&normalized),
            "{latex}"
        );
    }
}

/// A script on nothing before a closing delimiter stays one (TeX `{}^n)`,
/// as KaTeX and MathJax write it); written leading scripts on a delimiter
/// stay leading scripts.
#[test]
fn closing_delimiters_take_no_scripts_on_nothing() {
    for mathml in [
        // KaTeX `x{}^n)`.
        r#"<math><semantics><mrow><mi>x</mi><msup><mrow></mrow><mi>n</mi></msup><mo stretchy="false">)</mo></mrow><annotation encoding="application/x-tex">x{}^n)</annotation></semantics></math>"#,
        // MathJax `x{}^n)`.
        r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><mi>x</mi><msup><mi></mi><mi>n</mi></msup><mo stretchy="false">)</mo></math>"#,
        r#"<math><mrow><mo fence="true">{</mo><mo>⟨</mo><msup><mrow/><mi>n</mi></msup><mo fence="true">}</mo></mrow></math>"#,
    ] {
        let normalized = convert(mathml, Format::MathML, Format::MathML).unwrap();
        assert!(normalized.contains("<msup>"), "{normalized}");
        assert!(!normalized.contains("<mprescripts/>"), "{normalized}");
    }
    let explicit =
        "<math><mmultiscripts><mo>)</mo><mprescripts/><none/><mi>n</mi></mmultiscripts></math>";
    let normalized = convert(explicit, Format::MathML, Format::MathML).unwrap();
    assert!(normalized.contains("<mprescripts/>"), "{normalized}");
    // UnicodeMath: a script on nothing at the end of a fence, and the
    // input the fuzz target found.
    for input in ["{⟨ ^n}", "|∫ {∫y¦| |⟨xxxx ^nxxysinx}⌊ ⟨√ √‖∑_i‖⟩,|√^‖⌊}⌊ ′̂"]
    {
        if let Some((kind, what)) = support::check(input, Format::UnicodeMath) {
            panic!("{kind}: {input}\n  {what}");
        }
    }
}

/// Heap normalization leaves a script on nothing before a closing delimiter
/// as it is, as the compact one does; an empty node between a script on
/// nothing and what it leads is passed over.
#[test]
fn heap_trees_lead_as_compact_ones() {
    use mathema::ast::SymbolKind;
    let close = MathNode::Symbol(SymbolKind::Close, ")".into());
    let mut expr = MathExpr::inline(vec![id("x"), on_nothing(), close]);
    mathema::ast::normalize::normalize_expr(&mut expr);
    assert!(
        matches!(expr.nodes[1], MathNode::Superscript { .. }),
        "{:?}",
        expr.nodes
    );
    for latex in [
        r"{}^n\mathbf{}x",
        r"{}^n\mathbf{}\left(y\right)",
        r"a{}_2\mathrm{}\mathrm{}(b)",
    ] {
        let read = from_latex(latex).unwrap();
        // The tree as read, from the public compact writer: `to_mathml`
        // writes it normalized, as `convert` does.
        let written = MathmlWriter::write_compact(read.compact_expr(), &Config::default()).unwrap();
        let heap = MathmlWriter::write(&read.expr(), &Config::default()).unwrap();
        assert_eq!(heap, written, "{latex}");
        let normalized = convert(latex, Format::LaTeX, Format::MathML).unwrap();
        let (written, normalized) = (
            convert(&written, Format::MathML, Format::MathML).unwrap(),
            convert(&normalized, Format::MathML, Format::MathML).unwrap(),
        );
        assert_eq!(
            support::structure(&written),
            support::structure(&normalized),
            "{latex}"
        );
    }
}

/// A script on nothing before a script on a zero-width space does not lead
/// it on any route: full normalization counts that space as nothing too, so
/// the controlled route, which only leads scripts, writes what `convert` and
/// `convert_with_diagnostics` write (found by `fuzz_controlled_convert`).
#[test]
fn scripts_on_nothing_before_zero_width_spaces_agree_on_every_route() {
    use mathema::{
        OutputLimits, RequestControl, convert_with_config_and_control_and_limits,
        convert_with_diagnostics,
    };

    for input in [
        r"x^a{}^b\hspace{0pt}^c",
        r"x^a'\mkern'",
        r"x{}^b\mkern0mu^c",
        r"x^a{}^b\kern0pt^c",
        r"x^a{}^b\mskip0mu^c",
        r"x^a{}^b\mkern^c",
        r"x{}^b{\mkern0mu}^c",
    ] {
        for to in [Format::UnicodeMath, Format::MathML] {
            let plain = convert(input, Format::LaTeX, to).unwrap();
            let diagnosed = convert_with_diagnostics(input, Format::LaTeX, to)
                .unwrap()
                .0;
            let controlled = convert_with_config_and_control_and_limits(
                input,
                Format::LaTeX,
                to,
                &Config::default(),
                &RequestControl::new(),
                &OutputLimits::with_max_bytes(1 << 16),
            )
            .unwrap()
            .0;
            assert_eq!(diagnosed, plain, "{input} to {to:?}");
            assert_eq!(controlled, plain, "{input} to {to:?}");
            if to == Format::MathML {
                assert!(!plain.contains("mprescripts"), "{input}: {plain}");
            }
        }
    }
    assert_eq!(
        convert(r"x^a{}^b\hspace{0pt}^c", Format::LaTeX, Format::UnicodeMath).unwrap(),
        "x^a〖〗^b〖\u{200b}〗^c"
    );
}
