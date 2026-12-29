//! No character of an expression may act as LaTeX syntax in the output: every
//! place the LaTeX writer puts a character must write it so that groups stay
//! balanced and the output reads back, in Strict mode, with that character.

use mathema::ast::normalize::normalize_expr;
use mathema::ast::*;
use mathema::error::{Config, Strictness};
use mathema::writer::Writer;
use mathema::writer::latex::LatexWriter;
use proptest::prelude::*;

#[path = "support/latex_groups.rs"]
mod latex_groups;
use latex_groups::{balanced, reread};

fn bx(node: MathNode) -> Box<MathNode> {
    Box::new(node)
}

fn id(s: &str) -> MathNode {
    MathNode::Identifier(s.into())
}

fn sym(kind: SymbolKind, s: &str) -> MathNode {
    MathNode::Symbol(kind, s.into())
}

fn nary(op: char, sub: Option<&str>, body: Option<&str>, limits: LimitStyle) -> MathNode {
    MathNode::nary(
        op,
        sub.map(id),
        None,
        body.map_or(MathNode::Row(Vec::new()), id),
        limits,
    )
}

fn fenced(open: &str, close: &str) -> MathNode {
    MathNode::fenced(
        open.into(),
        close.into(),
        vec![FencedItem::Element(id("x"))],
    )
}

fn sub(node: MathNode) -> MathNode {
    MathNode::subscript(id("x"), node)
}

fn expr(nodes: Vec<MathNode>) -> MathExpr {
    MathExpr::new(nodes, DisplayStyle::default())
}

fn write(nodes: Vec<MathNode>) -> String {
    LatexWriter::write(&expr(nodes), &Config::default()).unwrap()
}

/// The characters of the leaf nodes under `nodes`, in order.
fn glyphs(nodes: &[MathNode]) -> String {
    nodes.iter().map(node_glyphs).collect()
}

fn node_glyphs(node: &MathNode) -> String {
    match node {
        MathNode::Number(s)
        | MathNode::Identifier(s)
        | MathNode::Symbol(_, s)
        | MathNode::Text(_, s) => s.clone(),
        MathNode::Operator(op) => op.name.clone(),
        MathNode::Row(nodes) | MathNode::Styled(_, nodes) => glyphs(nodes),
        MathNode::MathAtom { content, .. } | MathNode::StructuredOperator { content, .. } => {
            node_glyphs(content)
        },
        MathNode::Subscript { base, sub, .. } => node_glyphs(base) + &node_glyphs(sub),
        MathNode::Superscript { base, sup, .. } => node_glyphs(base) + &node_glyphs(sup),
        MathNode::Underscript { base, under, .. } => node_glyphs(base) + &node_glyphs(under),
        MathNode::Overscript { base, over, .. } => node_glyphs(base) + &node_glyphs(over),
        MathNode::Accent { base, accent, .. } => format!("{}{accent}", node_glyphs(base)),
        MathNode::Nary { op, sub, body, .. } => {
            format!(
                "{op}{}{}",
                sub.as_deref().map(node_glyphs).unwrap_or_default(),
                node_glyphs(body)
            )
        },
        MathNode::Fenced {
            open,
            close,
            content,
            ..
        } => {
            let content: String = content
                .iter()
                .map(|item| match item {
                    FencedItem::Element(node) => node_glyphs(node),
                    FencedItem::Middle(s) => s.clone(),
                    other => panic!("unexpected fenced item {other:?}"),
                })
                .collect();
            format!("{open}{content}{close}")
        },
        MathNode::Space(_) => String::new(),
        MathNode::Color { content, .. } | MathNode::Scaled { content, .. } => node_glyphs(content),
        other => panic!("unexpected node {other:?}"),
    }
}

/// Every ASCII character and Unicode ones the reader treats specially:
/// letters, private-use characters, scripts, combining marks, operators.
fn characters() -> impl Iterator<Item = char> {
    (0u8..128).map(char::from).chain(
        "\u{80}\u{85}\u{9F}\u{E9}\u{3B1}\u{7800}\u{5D0}\u{E000}\u{10FFFD}\u{FFFD}\u{1F600}\u{131}\
         \u{211C}\u{B2}\u{2081}\u{301}\u{20D7}\u{338}\u{2202}\u{2264}\u{27E8}\u{2016}\u{2032}\
         \u{2191}\u{2A0B}\u{2140}\u{22C5}\u{2223}\u{2020}\u{B0}\u{1D400}"
            .chars(),
    )
}

const KINDS: [SymbolKind; 9] = [
    SymbolKind::Ordinary,
    SymbolKind::LargeOp,
    SymbolKind::BinaryOp,
    SymbolKind::Relation,
    SymbolKind::Open,
    SymbolKind::Close,
    SymbolKind::Punctuation,
    SymbolKind::Fence,
    SymbolKind::Alphabetic,
];

/// A minus and a prime read back as the glyphs TeX draws for them.
fn drawn(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '\u{2212}' => '-',
            '\u{2032}' => '\'',
            '\u{27E8}' => '<',
            '\u{27E9}' => '>',
            '\u{2018}' => '`',
            _ => ch,
        })
        .collect()
}

#[test]
fn unnamed_large_operators_are_operator_atoms() {
    for (op, body) in [
        ('}', r"\mathop{\}}"),
        ('{', r"\mathop{\{}"),
        ('\\', r"\mathop{\char`\\}"),
        ('%', r"\mathop{\%}"),
        ('#', r"\mathop{\#}"),
        ('$', r"\mathop{\$}"),
        ('&', r"\mathop{\&}"),
        ('~', r"\mathop{\char`\~}"),
        ('^', r"\mathop{\char`\^}"),
        ('_', r"\mathop{\char`\_}"),
        ('\'', r"\mathop{\char`'}"),
        ('"', r#"\mathop{"}"#),
        ('8', r"\mathop{8}"),
        ('x', r"\mathop{x}"),
        ('+', r"\mathop{+}"),
        ('-', r"\mathop{-}"),
        ('\0', r"\mathop{\char0 }"),
        ('\n', r"\mathop{\char10 }"),
        (' ', r"\mathop{\char32 }"),
        ('\u{7F}', r"\mathop{\char127 }"),
        ('\u{85}', r"\mathop{\char133 }"),
        ('\u{2009}', r"\mathop{\char8201 }"),
        ('砀', r"\mathop{砀}"),
        ('\u{E000}', r"\mathop{\char57344 }"),
        ('\u{301}', r"\mathop{\char769 }"),
        ('\u{20D7}', "\\mathop{\u{20D7}}"),
        ('`', r"\mathop{\char``}"),
        ('≤', r"\mathop{\leq}"),
        ('α', r"\mathop{\alpha}"),
        ('²', r"\mathop{\char`²}"),
        ('⨋', r"\mathop{⨋}"),
    ] {
        use LimitStyle::*;
        for (limits, modifier) in [
            (SubSup, r"\nolimits"),
            (AboveBelow, r"\limits"),
            (Default, ""),
        ] {
            assert_eq!(
                write(vec![nary(op, Some("i"), Some("a"), limits)]),
                format!(r"{body}{modifier}_ia")
            );
            // Without limits there is nothing to place.
            assert_eq!(
                write(vec![nary(op, None, Some("a"), limits)]),
                format!("{body}a")
            );
            assert_eq!(
                write(vec![nary(op, None, None, limits), id("y")]),
                format!("{body}y")
            );
            assert_eq!(
                write(vec![sub(nary(op, None, Some("a"), limits))]),
                format!("x_{{{body}a}}")
            );
        }
        // A space as a symbol is spacing.
        if op == '\u{2009}' {
            continue;
        }
        let op = sym(SymbolKind::LargeOp, &op.to_string());
        assert_eq!(write(vec![op.clone(), id("y")]), format!("{body}y"));
        assert_eq!(write(vec![sub(op)]), format!("x_{{{body}}}"));
    }
    // A named operator keeps its command.
    assert_eq!(
        write(vec![nary('∑', None, Some("a"), LimitStyle::SubSup)]),
        r"\sum\nolimits a"
    );
    // KaTeX has no `\bbsum`.
    assert_eq!(
        mathema::from_latex(r"\bbsum_i a")
            .unwrap()
            .to_latex()
            .unwrap(),
        r"\mathop{⅀}_i a"
    );
}

#[test]
fn unnamed_large_operator_keeps_its_neighbours_apart() {
    let mut scripted = nary('8', None, Some("a"), LimitStyle::Default);
    if let MathNode::Nary { sub, .. } = &mut scripted {
        *sub = Some(bx(id("α")));
    }
    assert_eq!(write(vec![scripted]), r"\mathop{8}_\alpha a");
    // `\sum` in the body takes the next sibling as its own body, as the
    // reader reads it.
    let mut nested = nary('8', None, None, LimitStyle::Default);
    if let MathNode::Nary { body, .. } = &mut nested {
        *body = bx(nary('∑', None, None, LimitStyle::Default));
    }
    assert_eq!(write(vec![nested, id("y")]), r"\mathop{8}\sum y");
    let power = MathNode::superscript(nary('8', None, None, LimitStyle::Default), id("y"));
    assert_eq!(write(vec![power]), r"{\mathord{\mathop{8}}}^y");
}

#[test]
fn class_wrapped_glyphs_are_one_script_argument() {
    for (kind, glyph, latex) in [
        (SymbolKind::Relation, "砀", r"x_{\mathrel{砀}}"),
        (SymbolKind::BinaryOp, "砀", r"x_{\mathbin{砀}}"),
        (SymbolKind::Relation, "^", r"x_{\mathrel{\char`\^}}"),
        (SymbolKind::BinaryOp, "\\", r"x_{\mathbin{\char`\\}}"),
        (SymbolKind::Open, "_", r"x_{\mathopen{\char`\_}}"),
        (SymbolKind::Close, "~", r"x_{\mathclose{\char`\~}}"),
        (SymbolKind::Punctuation, "'", r"x_{\mathpunct{\char`'}}"),
        (SymbolKind::Fence, "\"", r#"x_""#),
        (SymbolKind::Relation, "\0", r"x_{\mathrel{\char0 }}"),
        (SymbolKind::Relation, " ", r"x_{\mathrel{\char32 }}"),
        (SymbolKind::Ordinary, " ", r"x_{\char32 }"),
        (SymbolKind::Relation, "²", r"x_{\mathrel{\char`²}}"),
        (SymbolKind::LargeOp, "∫", r"x_{\int}"),
        // Unchanged spellings.
        (SymbolKind::Open, "{", r"x_\{"),
        (SymbolKind::Relation, "=", "x_="),
        (SymbolKind::Relation, "≤", r"x_{\leq}"),
        (SymbolKind::Alphabetic, "ℜ", r"x_\Re"),
    ] {
        assert_eq!(
            write(vec![sub(sym(kind, glyph))]),
            latex,
            "{kind:?} {glyph:?}"
        );
        reread(latex);
    }
}

#[test]
fn numbers_and_identifiers_escape_syntax() {
    for (text, latex) in [
        ("1.5", "1.5"),
        ("1,000", "1,000"),
        ("½", "½"),
        ("10²", r"10\char`²"),
        ("50%", r"50\%"),
        ("#1", r"\#1"),
        ("$5", r"\$5"),
        ("1&2", r"1\&2"),
        ("}{", r"\}\{"),
        ("\\input", r"\char`\\input"),
        ("2^3_4", r"2\char`\^3\char`\_4"),
        ("1\n\n2", "1  2"),
        ("\0", r"\char0 "),
    ] {
        assert_eq!(write(vec![MathNode::Number(text.into())]), latex);
        reread(latex);
    }
    assert_eq!(write(vec![id("\"")]), r#"""#);
    assert_eq!(write(vec![sub(id("\""))]), r#"x_""#);
    assert_eq!(write(vec![sub(id(" "))]), r"x_{\char32 }");
    let caret = MathNode::Operator(OperatorAttr::new("a^b", LimitStyle::SubSup));
    assert_eq!(write(vec![caret]), r"\operatorname{a\char`\^b}");
    // Every character of a compound operator stays, and no large operator in
    // it takes the rest as its body.
    assert_eq!(
        write(vec![sym(SymbolKind::Ordinary, "∑∫")]),
        r"\mathord{\mathord{\sum}\mathord{\int}}"
    );
    // An accent glyph is not a prime.
    let quote = MathNode::accent(id("x"), '\'', AccentPosition::Above, false);
    assert_eq!(write(vec![quote]), r"\overset{\char`'}{x}");
}

#[test]
fn only_delimiters_follow_left_and_right() {
    for (open, close, latex) in [
        ("(", ")", r"\left( x \right)"),
        ("{", "", r"\left\{ x \right."),
        ("|", "/", r"\left| x \right/"),
        (
            "%",
            "~",
            r"\left. \mathopen{\%}x\mathclose{\char`\~} \right.",
        ),
        (
            "_",
            "^",
            r"\left. \mathopen{\char`\_}x\mathclose{\char`\^} \right.",
        ),
        ("é", "©é", r"\left. \mathopen{é}x\mathclose{©é} \right."),
        ("a", ")", r"\left. \mathopen{a}x \right)"),
        (
            "\u{301}",
            "\u{20D7}",
            "\\left. \\mathopen{\\char769 }x\\mathclose{\u{20D7}} \\right.",
        ),
        ("(", "a", r"\left( x\mathclose{a} \right."),
        (
            "8",
            "\0",
            r"\left. \mathopen{8}x\mathclose{\char0 } \right.",
        ),
        ("(", "}{", r"\left( x\mathclose{\}\{} \right."),
        (
            "\\foo",
            "\u{2009}",
            r"\left. \mathopen{\char`\\foo}x\mathclose{\char8201 } \right.",
        ),
    ] {
        assert_eq!(write(vec![fenced(open, close)]), latex);
        reread(latex);
    }
    let middle = MathNode::fenced(
        "(".into(),
        ")".into(),
        vec![
            FencedItem::Element(nary('∑', None, None, LimitStyle::Default)),
            FencedItem::Middle("a}".into()),
            FencedItem::Element(id("y")),
        ],
    );
    assert_eq!(
        write(vec![middle]),
        r"\left( \sum \middle. \mathord{a\}}y \right)"
    );
    // A sizing command is dropped from what is no delimiter.
    for (delim, latex) in [
        ("(", r"\big("),
        ("", r"\big."),
        ("a", "a"),
        ("}{", r"\operatorname{\}\{}"),
    ] {
        let big = MathNode::scaled(Rational::new(6, 5), sym(SymbolKind::Open, delim));
        let got = write(vec![big]);
        reread(&got);
        if delim != "}{" {
            assert_eq!(got, latex);
        }
    }
}

#[test]
fn dropped_color_does_not_join_the_command_before() {
    let colored = MathNode::color("}{".into(), id("x"));
    assert_eq!(write(vec![id("α"), colored]), r"\alpha\mathord{x}");
}

#[test]
fn every_character_survives_in_every_leaf() {
    for ch in characters() {
        let s = ch.to_string();
        let mut leaves: Vec<MathNode> = KINDS.iter().map(|&kind| sym(kind, &s)).collect();
        leaves.push(MathNode::Number(s.clone()));
        leaves.push(id(&s));
        for limits in [
            LimitStyle::Default,
            LimitStyle::AboveBelow,
            LimitStyle::SubSup,
        ] {
            leaves.push(MathNode::Operator(OperatorAttr::new(s.clone(), limits)));
            leaves.push(nary(ch, None, None, limits));
            leaves.push(nary(ch, Some("i"), Some("a"), limits));
        }
        for position in [AccentPosition::Above, AccentPosition::Below] {
            leaves.push(MathNode::accent(id("x"), ch, position, false));
        }
        leaves.push(fenced(&s, ")"));
        leaves.push(fenced("(", &s));
        for leaf in leaves {
            for nodes in [
                vec![leaf.clone()],
                vec![id("α"), leaf.clone(), id("y")],
                vec![sub(leaf.clone())],
                vec![MathNode::superscript(leaf.clone(), id("z"))],
                vec![MathNode::fraction(
                    FractionKind::Normal,
                    leaf.clone(),
                    id("d"),
                )],
                vec![MathNode::root(leaf.clone(), id("r"))],
            ] {
                let latex = write(nodes.clone());
                let read = reread(&latex);
                if nodes.len() > 1 || nodes[0] == leaf {
                    // Spaces and a lone script glyph are the exceptions: a
                    // space outside an operator atom is spacing.
                    // Names drop control characters.
                    let spacing = ch.is_whitespace() && !matches!(leaf, MathNode::Nary { .. })
                        || ch.is_control() && matches!(leaf, MathNode::Operator(_));
                    if !spacing {
                        let expected = drawn(&glyphs(&nodes)).replace('.', "");
                        let got = drawn(&glyphs(&read.expr().nodes)).replace('.', "");
                        let mut expected: Vec<char> = expected.chars().collect();
                        let mut got: Vec<char> = got.chars().collect();
                        expected.sort_unstable();
                        got.sort_unstable();
                        if expected != got {
                            panic!("{leaf:?}: {latex:?} reads as {:?}", read.expr().nodes);
                        }
                    }
                }
            }
        }
    }
}

/// TeX expands a color argument: only a color may be one.
#[test]
fn color_arguments_are_inert() {
    for spec in [
        r"\input{pwn}",
        r"\write18{ls}",
        r"\csname input\endcsname",
        "^^5cinput{pwn}",
        "#1",
        "red\n\n",
        "a%",
        "~",
        "$x$",
    ] {
        let boxed = |bg: &str, border: Option<&str>| {
            MathNode::boxed(
                id("x"),
                Some(bg.into()),
                border.map(String::from),
                mathema::ast::BoxShape::Auto,
            )
        };
        // A background alone draws no frame.
        assert_eq!(write(vec![boxed(spec, None)]), "x");
        assert_eq!(
            write(vec![boxed("red", Some(spec))]),
            r"\colorbox{red}{$x$}"
        );
        assert_eq!(write(vec![boxed(spec, Some("red"))]), r"\boxed{x}");
        let color = MathNode::color(spec.into(), id("x"));
        assert_eq!(write(vec![color]), "x");
    }
    for input in [
        r"\colorbox{\input{pwn}}{x}",
        r"\fcolorbox{\write18{ls}}{\input{pwn}}{x}",
        r"\begin{array}{c}\cellcolor{\input{a}}x\end{array}",
        r"\textcolor{\input{pwn}}{x}",
        r"\color{\input{pwn}}x",
        r"\definecolor{a}{rgb}{\input{pwn}}\colorbox{a}{$x$}",
        r"\rowcolors{1}{\input{a}}{\input{a}}\begin{array}{c}x\end{array}",
        r"\begin{array}{>{\columncolor{\input{a}}}c}x\end{array}",
    ] {
        let Ok(read) = mathema::from_latex(input) else {
            continue;
        };
        let (latex, lost) = read.to_latex_with_diagnostics().unwrap();
        for command in ["input", "write"] {
            assert!(!latex.contains(command), "{input}: {latex}");
        }
        let defined = input.contains("definecolor");
        assert!(defined || !lost.is_empty(), "{input}: {latex}");
    }
    let (latex, lost) = mathema::from_latex(r"\fcolorbox{red}{#ff0000}{$x$}")
        .unwrap()
        .to_latex_with_diagnostics()
        .unwrap();
    assert_eq!(latex, r"\fcolorbox{red}{#ff0000}{$x$}");
    assert!(lost.is_empty());
}

/// What a dropped color leaves is written as if the color had never been
/// there, and reads back that way.
#[test]
fn dropped_colors_leave_a_stable_expression() {
    for (input, latex) in [
        (r"\color{}\int\\ x", r"\int\\ x"),
        (r"a^'{\color{red_b}{}'}Ze", r"a^{\prime} {{}^{\prime}Z}e"),
        (r"1\textcolor{a=b}{2}3", "123"),
        (r"\alpha\textcolor{é}{x}", r"\alpha x"),
        (r"a\textcolor{$}{b+}c", "a{b+}c"),
        (r"x^\textcolor{a=b}{22}", r"x^{22}"),
        (r"\textcolor{a=b}{\lim}_x", r"{\lim}_x"),
        (
            r"\frac{\textcolor{a=b}{x}}{\colorbox{a=b}{$y$}}",
            r"\frac{x}{y}",
        ),
        (
            r"\textcolor{a=b}{\textcolor{red}{x}\textcolor{=}{y}}z",
            r"\textcolor{red}{x}yz",
        ),
        (r"\textcolor{a=b}{\scriptstyle x}y", r"{\scriptstyle x}y"),
        (
            r"\begin{array}{c}\cellcolor{a=b}x\end{array}",
            r"\begin{array}{c} x \end{array}",
        ),
        (r"\colorbox{my_c}{$x$}", r"\colorbox{my_c}{$x$}"),
        (
            r"\textcolor{red!30!ForestGreen}{x}",
            r"\textcolor{red!30!ForestGreen}{x}",
        ),
        (r"\colorbox{red!!+}{$x$}", r"\colorbox{red!!+}{$x$}"),
    ] {
        let read = mathema::from_latex(input).unwrap();
        assert_eq!(read.to_latex().unwrap(), latex, "{input}");
        assert_eq!(reread(latex).to_latex().unwrap(), latex, "{input}");
    }
}

#[test]
fn loss_reports_are_bounded() {
    let colors = (0..1000)
        .map(|i| MathNode::color(format!("={i}{}", "x".repeat(500)), id("x")))
        .collect();
    let compact = mathema::CompactExpr::from_math_expr(&expr(colors)).unwrap();
    let (latex, lost) =
        LatexWriter::write_compact_with_diagnostics(&compact, &Config::default()).unwrap();
    assert_eq!(latex, r"\mathord{x}".repeat(1000));
    assert_eq!(lost.len(), 101);
    assert!(lost.iter().all(|d| d.message.len() < 120), "{lost:?}");
    assert!(lost[100].message.starts_with("900 more"), "{:?}", lost[100]);
    // The same loss is reported once.
    let text = MathNode::Text(TextStyle::Normal, "\0".repeat(50));
    let compact = mathema::CompactExpr::from_math_expr(&expr(vec![text])).unwrap();
    let (_, lost) =
        LatexWriter::write_compact_with_diagnostics(&compact, &Config::default()).unwrap();
    assert_eq!(lost.len(), 1);
}

#[test]
fn apostrophes_are_not_two_superscripts() {
    for (nodes, latex) in [
        (vec![MathNode::Number("5''".into())], r"5\char`'{}\char`'"),
        (
            vec![
                sym(SymbolKind::Ordinary, "'"),
                sym(SymbolKind::Ordinary, "'"),
            ],
            r"\char`'{}\char`'",
        ),
        (
            vec![fenced("''", "")],
            r"\left. \mathopen{\char`'{}\char`'}x \right.",
        ),
    ] {
        assert_eq!(write(nodes), latex);
        assert_eq!(reread(latex).to_latex().unwrap(), latex);
    }
}

#[test]
fn text_is_inert() {
    let text = |style, s: &str| write(vec![MathNode::Text(style, s.into())]);
    for (s, latex) in [
        (r"\input{a}", r"\text{$\backslash$input\{a\}}"),
        ("a b", r"\text{a b}"),
        ("a\nb\tc", "\\text{a b\tc}"),
        ("a\n\0\nb", r"\text{a  b}"),
        ("a\r\n\r\nb", r"\text{a    b}"),
        ("a\x0Cb", r"\text{a b}"),
        ("a\0\x1B\x07\u{85}b", r"\text{ab}"),
        ("a-\0-b--c", r"\text{a-{}-b-{}-c}"),
        ("}\u{301}a\u{301}", "\\text{\\}\\char769{}a\u{301}}"),
    ] {
        assert_eq!(text(TextStyle::Normal, s), latex);
        assert_eq!(reread(latex).to_latex().unwrap(), latex);
    }
    // `\verb` cannot be used in the argument of a command.
    assert_eq!(
        text(TextStyle::Monospace, r"\input{a}"),
        r"\texttt{\char92{}input\char123{}a\char125{}}"
    );
    let name = |s: &str| {
        write(vec![MathNode::Operator(OperatorAttr::new(
            s,
            LimitStyle::SubSup,
        ))])
    };
    assert_eq!(name("a\n\n\x0C b\0\x1B"), r"\operatorname{a    b}");
    assert_eq!(name(r"\~"), r"\operatorname{\char`\\\char`\~}");
    assert_eq!(name("\0si\0n"), r"\sin");
    assert_eq!(name("\0inj\u{2009}lim"), r"\injlim\nolimits");
    // Nested faces around nothing would be one face and join their neighbour.
    for (style, latex) in [
        (TextStyle::Bold, r"\textbf{}"),
        (TextStyle::BoldItalic, r"\mathord{\textbf{}}"),
        (TextStyle::SansSerifBoldItalic, r"\mathord{\textsf{}}"),
    ] {
        assert_eq!(text(style, "\0"), latex);
        let around = format!(r"\textbf{{a}}{latex}\textbf{{b}}");
        if style != TextStyle::Bold {
            assert_eq!(
                mathema::convert(&around, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap(),
                around
            );
        }
    }
    // What is lost is reported.
    let (latex, lost) = mathema::from_mathml("<math><mtext>a&#x7;b</mtext></math>")
        .unwrap()
        .to_latex_with_diagnostics()
        .unwrap();
    assert_eq!(latex, r"\text{ab}");
    assert!(
        lost.len() == 1 && lost[0].message.contains("U+0007"),
        "{lost:?}"
    );
}

#[test]
fn space_commands_are_grouped_as_script_arguments() {
    for (ch, latex) in [
        ("\u{2009}", r"x_{\,}"),
        ("\u{205F}", r"x_{\:}"),
        ("\u{2001}", r"x_{\quad }"),
    ] {
        assert_eq!(write(vec![sub(sym(SymbolKind::LargeOp, ch))]), latex);
        reread(latex);
    }
}

#[test]
fn unnamed_operators_are_stable() {
    for ch in characters() {
        for limits in [
            LimitStyle::Default,
            LimitStyle::AboveBelow,
            LimitStyle::SubSup,
        ] {
            for (script, body) in [
                (None, None),
                (None, Some("a")),
                (Some("i"), Some("a")),
                (Some("α"), None),
            ] {
                let op = nary(ch, script, body, limits);
                for nodes in [
                    vec![op.clone()],
                    vec![id("α"), op.clone(), id("y")],
                    vec![sub(op.clone())],
                ] {
                    let latex = write(nodes);
                    assert_eq!(reread(&latex).to_latex().unwrap(), latex);
                }
            }
        }
        let op = sym(SymbolKind::LargeOp, &ch.to_string());
        for nodes in [
            vec![op.clone()],
            vec![id("x"), op.clone(), id("y")],
            vec![sub(op)],
        ] {
            let latex = write(nodes);
            assert_eq!(reread(&latex).to_latex().unwrap(), latex);
        }
    }
}

#[test]
fn every_format_escapes_characters() {
    let omml = |body: &str| {
        format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{body}</m:oMath>"#
        )
    };
    let run = |s: &str| format!("<m:r><m:t>{s}</m:t></m:r>");
    for ch in characters() {
        let mut xml = ch.to_string();
        if ch.is_control() {
            xml = format!("&#x{:X};", ch as u32);
        } else if matches!(ch, '<' | '>' | '&' | '"' | '\'') {
            xml = format!("&#{};", ch as u32);
        }
        let mut outputs = Vec::new();
        for body in [
            format!("<mo>{xml}</mo>"),
            format!("<mi>{xml}</mi>"),
            format!("<mn>1{xml}</mn>"),
            format!(r#"<mo largeop="true">{xml}</mo><mi>a</mi>"#),
            format!(r#"<msub><mi>x</mi><mo data-mjx-texclass="REL">{xml}</mo></msub>"#),
            format!(r#"<msub><mi>x</mi><mo data-mjx-texclass="OP">{xml}</mo></msub>"#),
            format!("<munder><mo>{xml}</mo><mi>i</mi></munder><mi>a</mi>"),
            format!("<mover><mi>x</mi><mo>{xml}</mo></mover>"),
            format!(r#"<mfenced open="{xml}" close="{xml}"><mi>x</mi></mfenced>"#),
            format!("<mtext>{xml}</mtext>"),
        ] {
            outputs.push(mathema::from_mathml(&format!("<math>{body}</math>")));
        }
        for body in [
            run(&xml),
            format!(
                r#"<m:nary><m:naryPr><m:chr m:val="{xml}"/></m:naryPr><m:sub>{}</m:sub><m:sup/><m:e>{}</m:e></m:nary>"#,
                run("i"),
                run("a")
            ),
            format!(
                r#"<m:d><m:dPr><m:begChr m:val="{xml}"/><m:endChr m:val="{xml}"/></m:dPr><m:e>{}</m:e></m:d>"#,
                run("x")
            ),
            format!(
                r#"<m:acc><m:accPr><m:chr m:val="{xml}"/></m:accPr><m:e>{}</m:e></m:acc>"#,
                run("x")
            ),
        ] {
            outputs.push(mathema::from_omml(&omml(&body)));
        }
        outputs.push(mathema::from_unicode_math(&format!("x_{ch} {ch}")));
        outputs.push(mathema::from_unicode_math(&format!("\\{ch}")));
        for output in outputs.into_iter().flatten() {
            reread(&output.to_latex().unwrap());
        }
    }
    // Reported inputs.
    let latex = |s: &str| {
        mathema::from_mathml(&format!("<math>{s}</math>"))
            .unwrap()
            .to_latex()
            .unwrap()
    };
    assert_eq!(
        latex(r#"<msub><mi>x</mi><mo data-mjx-texclass="REL">砀</mo></msub>"#),
        r"x_{\mathrel{砀}}"
    );
    assert_eq!(latex("<mn>50%</mn>"), r"50\%");
    let braces = omml(&format!(
        r#"<m:nary><m:naryPr><m:chr m:val="}}"/><m:limLoc m:val="subSup"/></m:naryPr><m:sub>{}</m:sub><m:sup/><m:e>{}</m:e></m:nary>"#,
        run("i"),
        run("a")
    ));
    assert_eq!(
        mathema::from_omml(&braces).unwrap().to_latex().unwrap(),
        r"\mathop{\}}\nolimits_i^{}a"
    );
}

fn arb_text() -> impl Strategy<Value = String> + Clone {
    let special = prop::sample::select(
        "\\{}%#$&~^_'\"<>|-.8a \n\0\u{85}α砀∑≤²′\u{E000}⅀"
            .chars()
            .collect::<Vec<_>>(),
    );
    prop_oneof![
        4 => special.clone().prop_map(String::from),
        1 => prop::collection::vec(special, 2..4).prop_map(String::from_iter),
        1 => any::<char>()
            // The lexer joins a combining mark to the character before it.
            .prop_filter("combining mark", |ch| !matches!(ch, '\u{300}'..='\u{36F}'))
            .prop_map(String::from),
    ]
}

fn arb_node() -> impl Strategy<Value = MathNode> {
    let limits = prop::sample::select(vec![
        LimitStyle::Default,
        LimitStyle::AboveBelow,
        LimitStyle::SubSup,
    ]);
    let leaf = prop_oneof![
        (prop::sample::select(KINDS.to_vec()), arb_text()).prop_map(|(kind, s)| sym(kind, &s)),
        arb_text().prop_map(MathNode::Number),
        arb_text().prop_map(MathNode::Identifier),
        arb_text().prop_map(|s| MathNode::Text(TextStyle::Normal, s)),
        (arb_text(), limits.clone()).prop_map(|(name, limit_style)| MathNode::Operator(
            OperatorAttr::new(name, limit_style)
        )),
    ];
    leaf.prop_recursive(3, 24, 3, move |inner| {
        let opt = prop::option::of(inner.clone().prop_map(bx));
        let first = arb_text().prop_map(|s| s.chars().next().unwrap()).boxed();
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(MathNode::Row),
            (arb_text(), prop::option::of(arb_text()), inner.clone()).prop_map(
                |(bg, border, x)| MathNode::boxed(
                    x,
                    Some(bg),
                    border,
                    mathema::ast::BoxShape::Auto
                )
            ),
            (
                first.clone(),
                opt.clone(),
                opt,
                inner.clone(),
                limits.clone()
            )
                .prop_map(|(op, sub, sup, body, limits)| MathNode::nary(
                    op,
                    sub.map(|b| *b),
                    sup.map(|b| *b),
                    body,
                    limits
                )),
            (inner.clone(), inner.clone()).prop_map(|(base, sub)| MathNode::subscript(base, sub)),
            (inner.clone(), inner.clone()).prop_map(|(base, sup)| MathNode::superscript(base, sup)),
            (inner.clone(), first, any::<bool>()).prop_map(|(base, accent, above)| {
                MathNode::accent(
                    base,
                    accent,
                    if above {
                        AccentPosition::Above
                    } else {
                        AccentPosition::Below
                    },
                    false,
                )
            }),
            (arb_text(), arb_text(), arb_text(), inner.clone()).prop_map(
                |(open, close, middle, x)| MathNode::fenced(
                    open,
                    close,
                    vec![
                        FencedItem::Element(x.clone()),
                        FencedItem::Middle(middle),
                        FencedItem::Element(x)
                    ]
                )
            ),
            (arb_text(), inner.clone()).prop_map(|(color, x)| MathNode::color(color, x)),
            (prop::sample::select(KINDS.to_vec()), arb_text())
                .prop_map(|(kind, s)| { MathNode::scaled(Rational::new(6, 5), sym(kind, &s)) }),
            (inner.clone(), inner.clone()).prop_map(|(num, den)| MathNode::fraction(
                FractionKind::Normal,
                num,
                den
            )),
            (inner.clone(), inner).prop_map(|(index, radicand)| MathNode::root(index, radicand)),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    /// Whatever the characters, the output has balanced groups and is read
    /// in Strict mode, as is the output of writing that again.
    #[test]
    fn any_characters_stay_characters(nodes in prop::collection::vec(arb_node(), 1..4)) {
        let mut normalized = expr(nodes.clone());
        normalize_expr(&mut normalized).unwrap();
        for nodes in [nodes, normalized.into_nodes()] {
            let latex = write(nodes);
            prop_assert!(balanced(&latex), "unbalanced groups: {}", latex);
            let read = mathema::from_latex(&latex);
            prop_assert!(read.is_ok(), "{:?}: {:?}", latex, read.err());
            let again = read.unwrap().to_latex().unwrap();
            prop_assert!(balanced(&again));
            prop_assert!(mathema::from_latex(&again).is_ok(), "{:?} => {:?}", latex, again);
        }
    }
}

#[test]
fn dropped_colors_under_leading_scripts_are_stable() {
    for input in [
        r"_.\color{}[D\atop",
        r"\frac{_a\color{}bc}{2}",
        r"_a\color{}+x",
        r"_t\textcolor{\q}{}_dx",
        r"_t\color{@}_dx",
        r"''\textcolor{@}{'A}",
    ] {
        let latex =
            mathema::convert(input, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        let again =
            mathema::convert(&latex, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        assert_eq!(latex, again, "{input}");
        // Normalized first, and written directly.
        let direct = |source: &str| {
            use mathema::reader::Reader;
            let mut read =
                mathema::reader::latex::LatexReader::parse_compact(source, &Config::default())
                    .unwrap();
            mathema::ast::normalize::normalize_compact_expr(&mut read.expr).unwrap();
            LatexWriter::write_compact(&read.expr, &Config::default()).unwrap()
        };
        assert_eq!(direct(&direct(input)), direct(input), "{input}");
    }
}

/// A line break inside a dropped color stays in its group: bare in a table
/// cell, it would end the row. A declaration inside one ends with it.
#[test]
fn dropped_colors_keep_breaks_and_declarations_inside() {
    use mathema::Format::{LaTeX, MathML};
    use mathema::ast::normalize::normalize_compact_expr;
    use mathema::reader::Reader;
    use mathema::reader::latex::LatexReader;
    let config = Config::default();
    // Letters, cells, breaks, sizes and scripts; not how they are grouped.
    let drawn = |latex: &str| {
        let mathml = mathema::convert(latex, LaTeX, MathML).unwrap();
        let mut out = String::new();
        for part in mathml.split('<').skip(1) {
            let (tag, text) = part.split_once('>').unwrap();
            let name = tag
                .trim_start_matches('/')
                .split([' ', '/'])
                .next()
                .unwrap();
            if matches!(name, "mtr" | "mtd" | "mspace" | "mstyle" | "mfrac") {
                out.push_str(&format!("<{tag}>"));
            }
            out.push_str(text);
        }
        out
    };
    let plain = |wrapped: &str| {
        // The same source with plain groups for the dropped colors.
        let mut out = wrapped.to_string();
        for color in [
            r"\textcolor{a=b}",
            r"\textcolor{$}",
            r"\colorbox{a=b}",
            r"\textcolor{é}",
        ] {
            out = out.replace(color, "");
        }
        out
    };
    for color in [
        r"\textcolor{a=b}",
        r"\textcolor{$}",
        r"\colorbox{a=b}",
        r"\textcolor{é}",
    ] {
        for body in [
            // A whole cell, and part of one.
            r"\begin{array}{cc}C{a\\b}&c\end{array}",
            r"\begin{array}{cc}xC{a\\b}y&c\\d&C{e\\f}\end{array}",
            r"\begin{matrix}C{a\\b}&c\end{matrix}",
            r"\begin{pmatrix}c&xC{a\\b}\end{pmatrix}",
            r"\begin{cases}C{a\\b}&c\\d&yC{e\\f}\end{cases}",
            r"\begin{aligned}C{a\\b}&=c\\d&=xC{e\\f}\end{aligned}",
            // Nested colors, all dropped or not.
            r"\begin{array}{cc}C{C{a\\b}}&c\end{array}",
            r"\begin{array}{cc}xC{yC{a\\b}z}&c\end{array}",
            r"\begin{array}{cc}\textcolor{red}{C{a\\b}}&c\end{array}",
            r"\begin{array}{cc}C{\textcolor{red}{a\\b}}&c\end{array}",
            r"\begin{array}{cc}C{\\}&c\end{array}",
            // Declarations.
            r"C{\large x}y",
            r"C{a\large x}y",
            r"C{\scriptstyle a\\b}y",
            r"\begin{array}{cc}C{\large a\\b}&c\end{array}",
            r"\frac{C{\large x}}{C{a\\b}}",
            r"\sum C{\large x}y",
            r"_1C{\large x}y",
            r"_1C{a\\b}y",
            r"\left(C{a\\b}\right)",
        ] {
            let input = body.replace('C', color);
            let expected = plain(&input);
            // Heap and compact, as parsed and normalized.
            let heap = |source: &str, normal: bool| {
                let mut parsed = LatexReader::parse(source, &config).unwrap().expr;
                if normal {
                    normalize_expr(&mut parsed).unwrap();
                }
                LatexWriter::write(&parsed, &config).unwrap()
            };
            let compact = |source: &str, normal: bool| {
                let mut parsed = LatexReader::parse_compact(source, &config).unwrap().expr;
                if normal {
                    normalize_compact_expr(&mut parsed).unwrap();
                }
                LatexWriter::write_compact(&parsed, &config).unwrap()
            };
            for write in [&heap as &dyn Fn(&str, bool) -> String, &compact] {
                for normal in [false, true] {
                    // The reader unwraps a group that is only a break, so
                    // without normalization that one is bare either way.
                    if !normal && body.contains(r"{\\}") {
                        continue;
                    }
                    let latex = write(&input, normal);
                    assert!(balanced(&latex), "{input}: {latex}");
                    assert_eq!(
                        write(&latex, normal),
                        latex,
                        "{input}, normalized: {normal}"
                    );
                    // MathML writes a leading script after what it leads.
                    if body.starts_with('_') {
                        continue;
                    }
                    assert_eq!(
                        drawn(&latex),
                        drawn(&write(&expected, normal)),
                        "{input}, normalized: {normal}: {latex}"
                    );
                }
            }
        }
    }
    assert_eq!(
        write(
            LatexReader::parse(r"\begin{array}{c}\textcolor{$}{a\\b}&c\end{array}", &config)
                .unwrap()
                .expr
                .into_nodes()
        ),
        r"\begin{array}{c} \mathord{a\\ b} & c \end{array}"
    );
}

/// The colors LaTeX cannot hold are lost in LaTeX only: the other formats (and
/// the expression itself, however it was normalized) keep them.
#[test]
fn colors_stay_in_the_other_formats() {
    use mathema::Format::{LaTeX, MathML, Mtef, Omml};
    for color in [
        "#f00",
        "#ff000080",
        "#f008",
        "#ff0000",
        "hsl(120,50%,50%)",
        "hsl(120 50% 50%)",
        "rgb(1, 2, 3)",
        "rgba(255,0,0,.5)",
        "rebeccapurple",
        "var(--x_y)",
    ] {
        let mathml =
            format!(r#"<math><mi>a</mi><mstyle mathcolor="{color}"><mi>x</mi></mstyle></math>"#);
        let out = mathema::convert(&mathml, MathML, MathML).unwrap();
        assert!(
            out.contains(&format!(r#"mathcolor="{color}""#)),
            "{color}: {out}"
        );
        reread(&mathema::convert(&mathml, MathML, LaTeX).unwrap());
        for format in [Omml, Mtef] {
            mathema::convert(&mathml, MathML, format).unwrap();
        }
        for node in [
            MathNode::color(color.into(), id("x")),
            MathNode::boxed(
                id("x"),
                Some(color.into()),
                None,
                mathema::ast::BoxShape::Auto,
            ),
        ] {
            let mut normal = expr(vec![MathNode::Row(vec![id("α"), node.clone()])]);
            normalize_expr(&mut normal).unwrap();
            assert_eq!(normal.nodes, [id("α"), node.clone()], "{color}");
            let mut compact = mathema::CompactExpr::from_math_expr(&normal).unwrap();
            mathema::ast::normalize::normalize_compact_expr(&mut compact).unwrap();
            assert_eq!(compact.to_math_expr().unwrap(), normal, "{color}");
            let mathml =
                mathema::writer::mathml::MathmlWriter::write(&normal, &Config::default()).unwrap();
            assert!(mathml.contains(color), "{color}: {mathml}");
        }
        let latex = format!(r"\textcolor{{{color}}}{{x}}");
        if !color.contains(['%', '_'])
            && let Ok(out) = mathema::convert(&latex, LaTeX, MathML)
        {
            assert!(
                out.contains(&format!(r#"mathcolor="{color}""#)),
                "{color}: {out}"
            );
        }
    }
    // OMML keeps a color in the host's run properties, MTEF in its color table.
    let options = mathema::OmmlOptions::default()
        .with_run_properties(mathema::OmmlRunProperties::WordprocessingMl);
    for color in ["#f00", "#ff0000", "red"] {
        let mathml = format!(r#"<math><mstyle mathcolor="{color}"><mi>x</mi></mstyle></math>"#);
        let read = mathema::from_mathml(&mathml).unwrap();
        let (omml, lost) = read.to_omml_with_options(&options).unwrap();
        assert!(omml.contains("FF0000"), "{color}: {omml} {lost:?}");
    }
    for (color, hex) in [("#f00", "FF0000"), ("#ff0000", "FF0000")] {
        let mathml = format!(r#"<math><mstyle mathcolor="{color}"><mi>x</mi></mstyle></math>"#);
        let mtef = mathema::convert(&mathml, MathML, Mtef).unwrap();
        let back = mathema::convert(&mtef, Mtef, MathML).unwrap();
        assert!(
            back.to_uppercase().contains(hex) || back.contains("red"),
            "{color}: {back}"
        );
    }
}

/// A list the arena cannot hold is an error, never empty output.
#[test]
fn large_dropped_colors_are_written_or_refused() {
    use mathema::Format::{LaTeX, MathML};
    let run = "<mi>x</mi>".repeat(40_000);
    let one = format!("<mstyle mathcolor='var(--ink)'>{run}</mstyle>");
    for input in [
        format!("<math>{one}</math>"),
        format!("<math>{one}{one}</math>"),
    ] {
        let read = mathema::from_mathml(&input).unwrap();
        let colors = input.matches("mstyle").count() / 2;
        // Both routes open the groups the colors leave: two runs make one
        // list longer than the arena holds, which both refuse.
        let built = read.to_latex();
        let converted = mathema::convert(&input, MathML, LaTeX);
        assert_eq!(built.as_ref().ok(), converted.as_ref().ok());
        assert_eq!(built.is_ok(), colors == 1);
        for latex in [
            built.ok(),
            LatexWriter::write(&read.expr(), &Config::default()).ok(),
            LatexWriter::write_compact(read.compact_expr(), &Config::default()).ok(),
            mathema::convert(&input, MathML, LaTeX).ok(),
        ]
        .into_iter()
        .flatten()
        {
            assert_eq!(latex.matches('x').count(), colors * 40_000);
        }
    }
}

/// What is dropped in an expression built in code stays a group: nothing
/// leaks out of it, however it is written.
#[test]
fn dropped_colors_in_built_expressions() {
    let colored = |node: MathNode| MathNode::color("a&".into(), node);
    let boxed = |node: MathNode| {
        MathNode::boxed(node, Some("a&".into()), None, mathema::ast::BoxShape::Auto)
    };
    for wrap in [&colored as &dyn Fn(MathNode) -> MathNode, &boxed] {
        for node in [
            MathNode::SizeSwitch(6),
            MathNode::StyleSwitch(2),
            MathNode::LineBreak,
            MathNode::Row(vec![MathNode::SizeSwitch(6), id("a")]),
            MathNode::Row(vec![id("a"), MathNode::LineBreak, id("b")]),
            MathNode::Row(Vec::new()),
            id("a"),
        ] {
            for nodes in [
                vec![wrap(node.clone()), id("x")],
                vec![id("y"), wrap(wrap(node.clone())), id("x")],
                vec![MathNode::pre_scripts(
                    wrap(node.clone()),
                    Some(id("p")),
                    None,
                )],
                vec![sub(wrap(node.clone()))],
                vec![MathNode::subscript(wrap(node.clone()), id("s")), id("x")],
            ] {
                let mut normal = expr(nodes.clone());
                normalize_expr(&mut normal).unwrap();
                let latex = write(normal.into_nodes());
                // Read back and normalized, it is written the same.
                let again =
                    mathema::convert(&latex, mathema::Format::LaTeX, mathema::Format::LaTeX)
                        .unwrap();
                assert_eq!(again, latex, "{nodes:?}");
                // A declaration and a break end with the group.
                for mark in [r"\Large", r"\scriptstyle"] {
                    assert!(!latex.starts_with(mark), "{nodes:?}: {latex}");
                }
            }
        }
    }
}

/// Deep nests of dropped and kept colors are written in linear time.
#[test]
fn nested_dropped_colors_are_linear() {
    let mut node = id("x");
    for depth in 0..60 {
        node = MathNode::color(
            if depth % 2 == 0 { "a&" } else { "red" }.into(),
            MathNode::Row(vec![node, id("y")]),
        );
    }
    let latex = write(vec![node]);
    assert_eq!(latex.matches(r"\textcolor{red}").count(), 30);
    assert_eq!(latex.matches('y').count(), 60);
    reread(&latex);
}

/// A name with a character token is a math list when it is read back: its
/// other characters are written as the atoms they are read as.
#[test]
fn names_with_character_tokens_are_stable() {
    let name = |s: &str| {
        write(vec![
            MathNode::Operator(OperatorAttr::new(s, LimitStyle::SubSup)),
            id("z"),
        ])
    };
    assert_eq!(name(r"mts i\p"), r"\operatorname{mtsi\char`\\p}z");
    assert_eq!(name(r"\<d"), r"\operatorname{\char`\\\char`<d}z");
    assert_eq!(name("a b~∂y"), r"\operatorname{ab\char`\~\partial y}z");
    // An argument in a name follows the same rule.
    let braket = mathema::convert(
        r"\operatorname{\braket*}",
        mathema::Format::LaTeX,
        mathema::Format::LaTeX,
    );
    assert_eq!(
        braket.unwrap(),
        r"\operatorname{\mathinner{\langle*\rangle}}"
    );
    for input in [
        "\\operatorname{\0lim}0",
        "\\hat{\\operatorname*{\0lim}}",
        "\\operatorname*{\0lim}_x y",
        "\\operatorname{s\0in}x",
        r"\operatorname\not",
        r"\ip{{'\middle~}}d",
        r"\ip{{\middle~d}'}d",
        r"\left('\middle~'x\right)",
        r"\left(a\middle~_1 x\middle\^ '\right)",
        r"\frac{'\middle~}{\middle~'}",
        "\\operatorname{\u{301}}x",
    ] {
        let once = mathema::convert(input, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        let twice = mathema::convert(&once, mathema::Format::LaTeX, mathema::Format::LaTeX);
        assert_eq!(twice.unwrap(), once, "{input:?}");
    }
    for ch in characters() {
        for name in [
            name(&format!("{ch}^")),
            name(&format!("x{ch}~1{ch}y")),
            name(&format!("\\R{ch}d{ch}\\{ch}e")),
        ] {
            assert_eq!(reread(&name).to_latex().unwrap(), name);
            let again = mathema::convert(&name, mathema::Format::LaTeX, mathema::Format::LaTeX);
            assert_eq!(again.unwrap(), name);
        }
    }
}

/// What is written after a control word does not depend on how a non-ASCII
/// letter there came to be. It is a letter of XeTeX and LuaTeX too, so it is
/// set apart.
#[test]
fn non_ascii_letters_after_control_words_are_stable() {
    use mathema::Format::{LaTeX, MathML};
    for (input, from, latex) in [
        (r"\alpha\char`é", LaTeX, r"\alpha é"),
        (r"\lVert\char17701", LaTeX, "\\lVert \u{4525}"),
        ("<math><mi>α</mi><mo>é</mo></math>", MathML, r"\alpha é"),
        (
            "<math><mi>α</mi><mi>ʰ</mi></math>",
            MathML,
            r"\alpha\char`ʰ",
        ),
    ] {
        let written = mathema::convert(input, from, LaTeX).unwrap();
        assert_eq!(written, latex, "{input}");
        assert_eq!(mathema::convert(&written, LaTeX, LaTeX).unwrap(), latex);
    }
}

/// Text and names are written in linear time.
#[test]
fn long_text_and_names_are_linear() {
    let n = 100_000;
    let start = std::time::Instant::now();
    for node in [
        MathNode::Text(TextStyle::Monospace, "x\u{327}".repeat(n) + "\\"),
        MathNode::Text(TextStyle::Monospace, "x\u{327}".repeat(n)),
        MathNode::Text(TextStyle::Normal, "x\u{327}-\0".repeat(n)),
        MathNode::Operator(OperatorAttr::new("a ".repeat(n) + "^", LimitStyle::SubSup)),
        MathNode::Operator(OperatorAttr::new(
            "a\0é1".repeat(n) + "^",
            LimitStyle::SubSup,
        )),
        MathNode::Number("5'".repeat(n)),
        id(&"α\u{e9}".repeat(n)),
        fenced(&"'".repeat(n), &"\\".repeat(n)),
    ] {
        assert!(write(vec![node]).len() > n);
    }
    // About 0.1 s in a debug build; quadratic, each is many seconds.
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

/// A combining mark that is all of a formula in text does not join the `$`.
#[test]
fn combining_mark_in_inline_math() {
    let mathml = "<math><menclose notation='actuarial'><mi>&#x301;</mi></menclose></math>";
    let latex = mathema::from_mathml(mathml).unwrap().to_latex().unwrap();
    assert_eq!(latex, "\\angl{$\\char769 $}");
    assert_eq!(reread(&latex).to_latex().unwrap(), latex);
}

/// A script beside a literal delimiter stays where it is: not on the atom.
#[test]
fn scripts_beside_literal_delimiters_are_stable() {
    use mathema::Format::{LaTeX, MathML, Omml};
    use mathema::reader::Reader;
    use mathema::reader::latex::LatexReader;
    let config = Config::default();
    let scripts = [
        "",
        "'",
        "_1",
        "^2",
        "_1^2",
        "{}_1",
        "{}'",
        "''",
        "{}_{a}b",
        "x'",
        "x_1",
        "x{}_1",
        r"{}_{}",
        r"\sum",
        r"\sum{}_1",
        r"\lim",
        r"\lim{}_x",
        "{_1}",
        r"{\large x}'",
        r"\textcolor{@}{'}",
        r"\textcolor{@}{_1x}",
        r"\\ '",
        r"{}_1\middle|'",
        r"\middle~'",
        r"'\middle~",
        r"a\middle\^{}_1b",
        r"\frac{'}{_1}",
        "{'}",
    ];
    let write = |read: &MathExpr| LatexWriter::write(read, &config).unwrap();
    let (mut checked, mut unstable) = (0, 0);
    for before in scripts {
        for after in scripts {
            for (open, close) in [
                ("(", r"\~"),
                (r"\~", ")"),
                (r"\^", r"\_"),
                (r"\~", "."),
                (".", r"\%"),
                ("/", r"\~"),
            ] {
                for outer in ["", "'", "_2", "{}^3", "z"] {
                    let source = format!(r"\left{open} {before} {after} \right{close} {outer}");
                    let Ok(read) = mathema::from_latex(&source) else {
                        continue;
                    };
                    checked += 1;
                    // Normalized: compact, heap, and `convert`.
                    let compact = |source: &str| {
                        let mut read = LatexReader::parse_compact(source, &config).unwrap();
                        mathema::ast::normalize::normalize_compact_expr(&mut read.expr).unwrap();
                        LatexWriter::write_compact(&read.expr, &config).unwrap()
                    };
                    let heap = |source: &str| {
                        let mut read = LatexReader::parse(source, &config).unwrap().expr;
                        normalize_expr(&mut read).unwrap();
                        write(&read)
                    };
                    let convert = |source: &str| mathema::convert(source, LaTeX, LaTeX).unwrap();
                    for (name, f) in [
                        ("compact", &compact as &dyn Fn(&str) -> String),
                        ("heap", &heap),
                        ("convert", &convert),
                    ] {
                        let once = f(&source);
                        assert!(balanced(&once), "{source}: {once}");
                        if f(&once) != once {
                            // Only what an ordinary fence does not keep either.
                            let ordinary = f(&format!(r"\left( {before} {after} \right) {outer}"));
                            assert_ne!(f(&ordinary), ordinary, "{name}: {source}: {once}");
                            unstable += 1;
                        }
                    }
                    // As read.
                    let builder = read.to_latex().unwrap();
                    reread(&builder);
                }
            }
        }
    }
    assert!(
        checked > 10_000 && unstable < checked / 20,
        "{checked} {unstable}"
    );
    // Exact spellings: only a script without a base needs the null delimiter.
    for (source, latex) in [
        (
            r"\left/ ' \right\~",
            r"\left/ {}^{\prime} \middle. \mathclose{\char`\~} \right.",
        ),
        (
            r"\left/ x' \right\~",
            r"\left/ x^{\prime}\mathclose{\char`\~} \right.",
        ),
        (
            r"\left\~ 'x \right)",
            r"\left. \mathopen{\char`\~}{{}^{\prime}x} \right)",
        ),
        (r"\left( {}_1 \right)", r"\left( {}_{1} \right)"),
    ] {
        assert_eq!(mathema::convert(source, LaTeX, LaTeX).unwrap(), latex);
    }
    // The same fence from other formats.
    let mathml =
        "<math><mfenced open='/' close='~'><msup><mrow/><mo>&#x2032;</mo></msup></mfenced></math>";
    let latex = mathema::convert(mathml, MathML, LaTeX).unwrap();
    assert_eq!(mathema::convert(&latex, LaTeX, LaTeX).unwrap(), latex);
    let omml = mathema::convert(mathml, MathML, Omml).unwrap();
    let latex = mathema::convert(&omml, Omml, LaTeX).unwrap();
    assert_eq!(mathema::convert(&latex, LaTeX, LaTeX).unwrap(), latex);
}

#[test]
fn combining_mark_at_the_start_of_a_name() {
    for (name, latex) in [
        ("\u{301}", r"\operatorname{\char769 }"),
        ("\u{301}b", r"\operatorname{\char769 b}"),
        ("\u{301}^", r"\operatorname{\char769 \char`\^}"),
        ("a\u{301}", "\\operatorname{a\u{301}}"),
    ] {
        let op = MathNode::Operator(OperatorAttr::new(name, LimitStyle::SubSup));
        assert_eq!(write(vec![op.clone()]), latex);
        let boxed = write(vec![MathNode::actuarial(op, true)]);
        assert_eq!(boxed, format!(r"\angl{{${latex}$}}"));
        for latex in [latex, &boxed] {
            assert_eq!(reread(latex).to_latex().unwrap(), latex);
        }
    }
}

/// Dropped text in a text box leaves the math around it one run.
#[test]
fn dropped_text_between_inline_math() {
    for (input, latex) in [
        ("\\angl{$h$\u{14}$`$}", r"\angl{$h`$}"),
        ("\\angl{a\0$x$\0\\textbf{\0}$y$b}", r"\angl{a$xy$b}"),
        ("\\reflectbox{$x$\0$y$}", r"\reflectbox{$xy$}"),
        (r"\angl{$x$ $y$}", r"\angl{$x$ $y$}"),
        (r"\angl{a\texttt{}b}", r"\angl{ab}"),
        (r"\angl{\verb5}", r"\angl{}"),
        ("\\angl{$N$\\r\0}", r"\angl{$N$\char778{}}"),
        (r"\angl{`\verb||`}", r"\angl{`{}`}"),
        (
            r"\angl{\reflectbox{a}\ \verb|b| c}",
            r"\angl{\reflectbox{a} \texttt{b} c}",
        ),
        (
            "\\angl{$\\foo\u{30a}\\relax\u{30a}'\\foo$}",
            "\\angl{$\\mathord{\\text{$\\backslash$foo}}\\char778 {\\char778 }^{\\prime}\\mathord{\\text{$\\backslash$foo}}$}",
        ),
        (
            "\\angl{$x\\char`\\\\$\\r\0}",
            r"\angl{$x\char`\\$\char778{}}",
        ),
        // As itself the mark would join `\$`.
        ("\\angl{\\$\\r\0}", r"\angl{\$\char778{}}"),
        (
            "\\angl{\\verb5d5\0\\verb\\{}",
            r"\angl{\texttt{d\char123{}}}",
        ),
        ("\\angl{\\textbf{a}\0\\textbf{b}}", r"\angl{\textbf{ab}}"),
        ("\\angl{a\\texttt{\0}b}", r"\angl{a\texttt{\char0{}}b}"),
    ] {
        let written = mathema::convert(input, mathema::Format::LaTeX, mathema::Format::LaTeX);
        assert_eq!(written.unwrap(), latex);
        assert_eq!(reread(latex).to_latex().unwrap(), latex);
    }
}

/// How `source` is read: strictly, or leniently when strict reading refuses
/// it as TeX's double script (`x^1'`, `x_1 _2`), which lenient reading
/// reads on an empty base (`x^1{}'`), so that what is written for it is
/// checked.
fn reading(source: &str) -> Config {
    match mathema::from_latex(source) {
        Err(error) if error.to_string().contains("double s") => {
            Config::default().with_strictness(Strictness::Lenient)
        },
        _ => Config::default(),
    }
}

/// `source` written as LaTeX, read as [`reading`] reads it.
fn convert_latex(source: &str) -> mathema::Result<String> {
    use mathema::Format::LaTeX;
    mathema::convert_with(source, LaTeX, LaTeX, &reading(source))
}

/// The normalized heap and compact expressions of `source`, as LaTeX, read
/// as [`reading`] reads it.
fn normalized_latex(source: &str) -> Option<[String; 2]> {
    use mathema::reader::Reader;
    use mathema::reader::latex::LatexReader;
    let config = reading(source);
    let mut compact = LatexReader::parse_compact(source, &config).ok()?.expr;
    let mut heap = LatexReader::parse(source, &config).ok()?.expr;
    mathema::ast::normalize::normalize_compact_expr(&mut compact).ok()?;
    normalize_expr(&mut heap).unwrap();
    Some([
        LatexWriter::write(&heap, &config).unwrap(),
        LatexWriter::write_compact(&compact, &config).unwrap(),
    ])
}

/// Scripts on a stack that is an operator with limits are written on it in
/// braces (`{\overset{\prime}{\underbrace{x}_-}}^{\prime}`), and so are
/// scripts on leading scripts (`{{}_{1}\sum}^{2}`): an ordinary atom, as the
/// scripted node is classed whether the braces are read or not, so leading
/// scripts before it and a group around it settle on the first write.
#[test]
fn braced_script_bases_are_stable() {
    // The first three hold TeX's double superscript (`'_-'`, `^a_1'`) and
    // are read leniently, each second script on an empty base.
    for (source, expected) in [
        (
            r"x' ''\underbrace{x}'_-'K",
            r"x^{\prime} {{}^{\prime\prime}{\overset{\prime}{\underbrace{x}_-}}^{\prime}}K",
        ),
        (
            r"{}^{\prime\prime}{\overset{\prime}{\underbrace{x}}}_-^{\prime}K",
            r"{{}^{\prime\prime}{\overset{\prime}{\underbrace{x}}}_-^{\prime}}K",
        ),
        (
            r"{}^2\overbrace{x}^a_1'K",
            r"{{}^{2}{\underset{1}{\overbrace{x}^a}}^{\prime}}K",
        ),
        (
            r"{\underbrace{x}'_-'}",
            r"{\overset{\prime}{\underbrace{x}_-}}^{\prime}",
        ),
        // A relation stays one, and its leading scripts bare.
        (r"{}^2\overset{a}{=}^3K", r"{}^{2}\overset{a}{=}^{3}K"),
        // Scripts on an operator alone are written on it in braces, an
        // ordinary atom, which an operator before it is ended by `{}` for.
        // The empty limits are set, as in TeX.
        (
            "\\intop_$\n_$\n\\intop_$\n_$\n_@",
            r"\intop_{}{}{\intop_{}}_@",
        ),
        (
            r"{\mathbf{\sideset{_1}{^2}\sum x~}_-}",
            r"\mathbf{{}\mathop{{{}_{1}\sum}^{2}}x\ }_-",
        ),
    ] {
        let [heap, compact] = normalized_latex(source).expect("reads");
        assert_eq!(compact, expected, "{source}");
        assert_eq!(heap, expected, "{source}");
        let [heap_again, compact_again] = normalized_latex(&compact).expect("reads back");
        assert_eq!(compact_again, compact, "{source}");
        assert_eq!(heap_again, heap, "{source}");
        let once = convert_latex(source).unwrap();
        let twice =
            mathema::convert(&once, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        assert_eq!(twice, once, "{source}");
    }
}

/// A relation or binary operator under scripts is written bare: a group
/// around it would be an ordinary atom, which the reader reads back so.
/// pdfLaTeX sets `a\lneq_a b` 27.75pt wide and `a{\lneq}_a b` 22.19pt,
/// `a\uplus_a b` 25.53pt and `a{\uplus}_a b` 21.08pt.
#[test]
fn class_symbols_take_scripts_bare() {
    for (source, expected) in [
        (r"a\lneq_a b", r"a\lneq_ab"),
        (r"a\perp'b", r"a\perp^{\prime}b"),
        (r"a\uplus_a b", r"a\uplus_ab"),
        (r"\gtrless'", r"\gtrless^{\prime}"),
        (r"a\coloneqq^a b", r"a\coloneqq^ab"),
        // A sign of more than one character with a command of its own.
        (r"a\coloncolonminus'b", r"a\Coloneq^{\prime}b"),
        (
            r"'_''_'''\lneq_!!;!_'Z",
            r"{}_{\prime}^{\prime}{}_{\prime}^{\prime} {}^{\prime\prime}\lneq_!!;!_{\prime}Z",
        ),
        // A group around one is an ordinary atom.
        (r"{\lneq}_a", r"\mathord{\lneq}_a"),
        (r"\mathrel{\lneq}_a", r"\mathrel{\lneq}_a"),
    ] {
        let [heap, compact] = normalized_latex(source).expect("reads");
        assert_eq!(compact, expected, "{source}");
        assert_eq!(heap, expected, "{source}");
        let [heap_again, compact_again] = normalized_latex(&compact).expect("reads back");
        assert_eq!(compact_again, compact, "{source}");
        assert_eq!(heap_again, heap, "{source}");
        let once = convert_latex(source).unwrap();
        assert_eq!(once, expected, "{source}");
        let twice =
            mathema::convert(&once, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        assert_eq!(twice, once, "{source}");
    }
    #[cfg(feature = "render")]
    {
        let width = |source: &str| {
            let options = mathema::render::RenderOptions::default();
            mathema::from_latex(source)
                .unwrap()
                .prepare_render(&options)
                .unwrap()
                .geometry(&options)
                .unwrap()
                .width_px
        };
        for (bare, braced) in [
            (r"a\lneq_a b", r"a{\lneq}_a b"),
            (r"a\uplus_a b", r"a{\uplus}_a b"),
        ] {
            assert!(width(bare) > width(braced) + 1.0, "{bare}");
            let written =
                mathema::convert(bare, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
            assert!((width(&written) - width(bare)).abs() < 1e-3, "{bare}");
        }
    }
}

/// An ordinary atom of a sign the writer spells in a class command
/// (`{\textbullet}`, a binary `•`) is written as a group of that command,
/// which the reader reads as it reads `\mathord{\mathbin{•}}`; one of a sign
/// with a command of its class stays `\mathord{…}`. pdfLaTeX sets
/// `a{\mathbin{\bullet}}b` and `a\mathord{\mathbin{\bullet}}b` 14.58pt wide.
#[test]
fn ordinary_signs_in_a_class_command_are_groups() {
    for (source, expected) in [
        (r"a{\textbullet}", r"a{\mathbin{•}}"),
        (r"a{\textbullet}b", r"a{\mathbin{•}}b"),
        (r"a\mathord{\textbullet}b", r"a{\mathbin{•}}b"),
        (r"a{\textbullet}_1b", r"a{\mathbin{•}}_{1}b"),
        (
            r"3ddotgmathord{{\textbullet}ic}",
            r"3ddotgmathord{\mathbin{•}}ic",
        ),
        (r"a{\mathbin{•}}b", r"a{\mathbin{•}}b"),
        (r"a{\lneq}b", r"a\mathord{\lneq}b"),
        (r"a{\perp}b", r"a\mathord{\perp}b"),
    ] {
        let [heap, compact] = normalized_latex(source).expect("reads");
        assert_eq!(compact, expected, "{source}");
        assert_eq!(heap, expected, "{source}");
        let [heap_again, compact_again] = normalized_latex(&compact).expect("reads back");
        assert_eq!(compact_again, compact, "{source}");
        assert_eq!(heap_again, heap, "{source}");
        let once =
            mathema::convert(source, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        assert_eq!(once, expected, "{source}");
        let twice =
            mathema::convert(&once, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        assert_eq!(twice, once, "{source}");
    }
}

/// A group around a scripted atom or an operator with its body, with scripts
/// after it, is read as scripts on that atom (`{\leq_1}_2`), so an ordinary
/// atom of one under scripts is written in two groups and read back so.
/// Either is one ordinary atom in TeX: pdfLaTeX sets `a{{\leq_1}}_2b`,
/// `a{\leq_1}_2b` and `a\mathord{\leq_1}_2b` 26.33pt wide, and
/// `a{}_1{{\leq_1}}_!b` and `a{{}_{1}{{\leq_{1}}}_!}b` 29.09pt.
#[test]
fn ordinary_atoms_of_scripted_atoms_take_scripts_in_two_groups() {
    for (source, expected) in [
        (r"{}_1{{\leq_1}}_!", r"{{}_{1}{{\leq_{1}}}_!}"),
        (r"a{{\leq_1}}_2b", r"a{{\leq_{1}}}_{2}b"),
        (r"a{{\leq_1}}^{2}_3b", r"a{{\leq_{1}}}_{3}^{2}b"),
        (r"{{\sum x}}_2", r"{{\sum x}}_{2}"),
        // Scripts on scripts, and on an operator with its body.
        (r"a{\leq_1}_2b", r"a{\leq_{1}}_{2}b"),
        (r"{\sum x}_2", r"{\sum x}_{2}"),
    ] {
        let [heap, compact] = normalized_latex(source).expect("reads");
        assert_eq!(compact, expected, "{source}");
        assert_eq!(heap, expected, "{source}");
        let [heap_again, compact_again] = normalized_latex(&compact).expect("reads back");
        assert_eq!(compact_again, compact, "{source}");
        assert_eq!(heap_again, heap, "{source}");
        let once =
            mathema::convert(source, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        assert_eq!(once, expected, "{source}");
        let twice =
            mathema::convert(&once, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        assert_eq!(twice, once, "{source}");
    }
}

/// `source` is written `expected` on the raw route (heap and compact) and
/// through `convert()`, and `expected` reads back to itself.
fn assert_written_stably(source: &str, expected: &str) {
    let [heap, compact] = normalized_latex(source).expect("reads");
    assert_eq!(compact, expected, "{source}");
    assert_eq!(heap, expected, "{source}");
    let [heap_again, compact_again] = normalized_latex(&compact).expect("reads back");
    assert_eq!(compact_again, compact, "{source}");
    assert_eq!(heap_again, heap, "{source}");
    let once = convert_latex(source).unwrap();
    assert_eq!(once, expected, "{source}");
    let twice = mathema::convert(&once, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
    assert_eq!(twice, once, "{source}");
}

#[test]
fn apostrophes_in_operator_name_glyph_runs_are_stable() {
    for (source, expected) in [
        // fuzz_latex_roundtrip 061e1287
        (
            r"\operatorname{\sideset{}{⅀}'}",
            r"\operatorname{\mathord{\char`'⅀}}",
        ),
        (
            r"\operatorname*{\sideset{}{'}'}",
            r"\operatorname*{\mathord{{\char`'}{\char`'}}}",
        ),
        // A letter keeps the apostrophe out of a glyph run.
        (
            r"\operatorname{\sideset{}{a}'}",
            r"\operatorname{\mathord{'a}}",
        ),
    ] {
        assert_written_stably(source, expected);
    }
}

/// A class atom's argument holds leading scripts on an atom of another class
/// in their group, as the reader reads `\mathord{{}_{2}\lneq}`; `\sideset` in
/// one gave them bare, written as a group that a whole formula opens. TeX
/// sets both as the atom's class (`a\mathord{{}_{2}\lneq}b` and
/// `a\mathord{{{}_{2}\lneq}}b` are 24.62pt in pdfLaTeX; `a{}_{2}\lneq b`,
/// the second write before, is 27.40pt).
#[test]
fn leading_scripts_in_a_class_atom_are_its_group() {
    for (source, expected) in [
        (r"\mathord{\sideset{_2}{}\lneq}", r"\mathord{{}_{2}\lneq}"),
        (
            r"a\mathord{\sideset{_2}{}\lneq}b",
            r"a\mathord{{}_{2}\lneq}b",
        ),
        (
            r"x^{\mathord{\sideset{_2}{}\lneq}}",
            r"x^{\mathord{{}_{2}\lneq}}",
        ),
        (
            r"{}_1\mathord{\sideset{_2}{}\lneq}",
            r"{{}_{1}\mathord{{}_{2}\lneq}}",
        ),
        (r"\mathbin{\sideset{_2}{}\lneq}", r"\mathbin{{}_{2}\lneq}"),
    ] {
        assert_written_stably(source, expected);
    }
}

/// A class atom of a run of glyphs (`\mathord{=\in}`) is read as the run's
/// symbol, and so is one that is such a run once an empty color in it is
/// dropped (`a\mathord{=\in\color{red}}^ab`, `a\mathord{=\in}^ab` and
/// `a{\mathord{=\in}}^ab` are all 28.86pt in pdfLaTeX). The atom was
/// written in a group, which the second write took for the symbol's.
#[test]
fn class_atoms_of_glyph_runs_take_scripts_as_the_run() {
    for (source, expected) in [
        (r"\mathord{=\in\color{}}^a", r"\mathord{=\in}^a"),
        (r"\mathord{=\in\color{}}'", r"\mathord{=\in}^{\prime}"),
        (r"\mathrel{=\in\color{}}^a", r"\mathrel{=\in}^a"),
        (r"\mathbin{--\color{}}^2", r"\mathbin{--}^{2}"),
        (r"x_{\mathord{=\in\color{}}}", r"x_{\mathord{=\in}}"),
        (
            r"a{\mathrel{\approx\approx\color{}}}b",
            r"a\mathord{\mathrel{\approx\approx}}b",
        ),
    ] {
        assert_written_stably(source, expected);
    }
}

/// An ordinary atom of a large operator is MathJax's ORD row around its
/// `<mo>`, also as the base of leading scripts in a color
/// (`\textcolor{red}{{}_1{\sum}}`): read as a bare `<mo>` there, a second
/// MathML pass lost the class and grouped the scripts once more.
#[test]
fn ordinary_operators_keep_their_row_through_mathml() {
    for source in [
        r"\textcolor{red}{{}_1{\sum}}",
        r"{}_1{\sum}",
        r"a\mathord{\int}b",
        r"{\sum}_1",
    ] {
        let once =
            mathema::convert(source, mathema::Format::LaTeX, mathema::Format::MathML).unwrap();
        assert!(
            once.contains(r#"data-mjx-texclass="ORD""#),
            "{source}: {once}"
        );
        let twice =
            mathema::convert(&once, mathema::Format::MathML, mathema::Format::MathML).unwrap();
        assert_eq!(twice, once, "{source}");
        let latex = mathema::from_mathml(&once).unwrap().to_latex().unwrap();
        let back =
            mathema::convert(&latex, mathema::Format::LaTeX, mathema::Format::MathML).unwrap();
        assert_eq!(back, once, "{source} via {latex}");
    }
}

/// A color the writer does not write leaves its content as an ordinary atom
/// or a group, and a class atom it was in is then written as the reader reads
/// that spelling: a run of glyphs as its symbol, leading scripts on an atom of
/// another class in their group. pdfLaTeX sets the colored and the written
/// forms alike (`a{\color{red}\to\to}_1b` and
/// `a\mathord{\rightarrow\rightarrow}_{1}b` are 34.06pt,
/// `a{\mathrel{+\color{red}-}}b` and `a\mathord{\mathrel{+-}}b` 25.13pt,
/// `a\textcolor{red}{{}_1;}b` and `a\mathord{{}_{1};}b` 16.84pt).
#[test]
fn class_atoms_without_their_colors_are_read_as_written() {
    // Conversion drops such a color before it normalizes, as the group of
    // its content, where the writer alone writes the ordinary atom; TeX
    // sets the two spellings alike.
    for (source, written, converted) in [
        (
            r"{\color{}\to\to}_1",
            r"\mathord{\rightarrow\rightarrow}_{1}",
            r"{\rightarrow \rightarrow}_{1}",
        ),
        (
            r"\textcolor{}{\to\equiv}^2",
            r"\mathord{\rightarrow\equiv}^{2}",
            r"{\rightarrow \equiv}^{2}",
        ),
        (
            r"a\textcolor{}{_1;}b",
            r"a\mathord{{}_{1};}b",
            r"a {{}_{1};}b",
        ),
    ] {
        let [heap, compact] = normalized_latex(source).expect("reads");
        assert_eq!((&*heap, &*compact), (written, written), "{source}");
        assert_eq!(
            normalized_latex(written).expect("reads back"),
            [heap, compact]
        );
        let once =
            mathema::convert(source, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        assert_eq!(once, converted, "{source}");
        let twice =
            mathema::convert(&once, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        assert_eq!(twice, once, "{source}");
    }
    for (source, expected) in [
        (r"{\mathrel{+\color{}-}}", r"\mathord{\mathrel{+-}}"),
        (r"\mathord{/\color{}\times}^2", r"\mathord{/\times}^{2}"),
        (r"\mathord\textcolor{}{_1;}", r"\mathord{{}_{1};}"),
        (r"a\mathrel{\textcolor{}{_1;}}b", r"a\mathrel{{}_{1};} b"),
        (
            r"\mathord\textcolor{}{^2\mathclose{}}",
            r"\mathord{{}^{2}\mathclose{}}",
        ),
    ] {
        assert_written_stably(source, expected);
    }
}

/// Class atoms that normalization settles (leading scripts in their group,
/// glyph runs, colors the LaTeX writer drops) settle through every format:
/// after one trip, LaTeX → OMML, MathML or MTEF → LaTeX gives the same LaTeX
/// each time, and MathML → MathML the same MathML. An OMML box around such a
/// group once held a second box, which read back as one more `\mathord` per
/// trip (`a{{}_1+}b` grew by 10 characters a trip).
#[test]
fn settled_class_atoms_are_stable_through_every_format() {
    use mathema::Format::{LaTeX, MathML, Mtef, Omml};
    let trip = |latex: &str, via: mathema::Format| {
        mathema::convert(&mathema::convert(latex, LaTeX, via).unwrap(), via, LaTeX).unwrap()
    };
    for source in [
        r"a{{}_1+}b",
        r"a{{}^{2}+}b",
        r"\sideset{'}{}\sum",
        r"x\sideset{_1}{}\int y",
        r"\mathop{{}_1<}",
        r"\mathord{{}_2\lneq}",
        r"\mathord{\sideset{_2}{}\lneq}",
        r"\mathord\color{}\mathinner{\sideset{_1}{}\lneq}",
        r"\mathord{=\in\color{}}^a",
        r"{\mathrel{+\color{}-}}",
        r"\mathord\textcolor{}{_1;}",
        r"\textcolor{red}{{}_1{\sum}}",
        r"{\displaystyle^2\mathord\color{}=\in}_1",
        r"^{\mathinner{}_a\mathord\color{}=\in}",
        r"{_1\mathpunct{}\mathord{=\in\color{}}}-",
    ] {
        for via in [Omml, MathML, Mtef] {
            let first = trip(source, via);
            let mut last = trip(&first, via);
            for _ in 0..3 {
                let next = trip(&last, via);
                assert_eq!(next, last, "{source} via {via:?}");
                last = next;
            }
        }
        let once = mathema::convert(source, LaTeX, MathML).unwrap();
        let twice = mathema::convert(&once, MathML, MathML).unwrap();
        let thrice = mathema::convert(&twice, MathML, MathML).unwrap();
        assert_eq!(thrice, twice, "{source}");
    }
}

/// A group around an operator whose scripts are empty is an ordinary atom,
/// and the empty scripts are limits it sets, as TeX does (`a{\prod^{}}b` is
/// 19.52pt in pdfLaTeX; `a{\prod}b`, 19.02pt, lacks the empty script's
/// \scriptspace). The group is written as it is with a set limit.
#[test]
fn operators_with_empty_scripts_in_groups_are_ordinary_atoms() {
    for (source, expected) in [
        (r"{\prod^{}}", r"{\prod^{}}"),
        (r"a{\prod^{}}b", r"a{\prod^{}}b"),
        (r"{\int_{}}", r"{\int_{}}"),
        (r"{\iint_{}}", r"{\iint_{}}"),
        (r"a{\sum^{}_{}}b", r"a{\sum_{}^{}}b"),
        (r"\left({\prod_{}}\right)", r"\left( {\prod_{}} \right)"),
    ] {
        assert_written_stably(source, expected);
    }
}

/// The body of an operator that a group would make ordinary is written
/// without one: pdfLaTeX sets `a\int\overbrace{_1.}b` and
/// `a\int \overbrace{{{}_{1}.}}b` both 39.24pt wide, the braced body 37.58pt.
/// The reader reads a body in one group as that ordinary atom, by the same
/// predicate.
#[test]
fn operator_bodies_a_group_makes_ordinary_are_written_bare() {
    for (source, expected) in [
        (r"\int\overbrace{_1.}", r"\int \overbrace{{{}_{1}.}}"),
        (r"\sum\underbrace{_1a}", r"\sum \underbrace{{{}_{1}a}}"),
        (
            r"\int\underbrace{^2\boxdot}",
            r"\int \underbrace{{}^{2}\boxdot}",
        ),
        (r"\int\overset{a}{=}", r"\int \overset{a}{=}"),
        (r"\sum\circledast_1", r"\sum \circledast_{1}"),
        // A group stays an ordinary atom of the body.
        (r"\sum{\overset{a}{=}}", r"\sum {\overset{a}{=}}"),
        (r"\int{\overbrace{x}}", r"\int {\overbrace{x}}"),
        (r"\sum{\to}", r"\sum {\rightarrow}"),
        // An operator alone keeps its group.
        (r"\int{\sum}", r"\int {\sum}"),
    ] {
        assert_written_stably(source, expected);
    }
}

/// A literal character keeps its size in display style. Reading it as a
/// large operator would enlarge it even inside an ordinary atom.
#[test]
fn literal_operator_glyphs_keep_their_size_and_scripts() {
    for (source, expected) in [
        (r"\char`\∲'", r"{\char`∲}^{\prime}"),
        (
            r"@rbec^4= \char`\∲'\ch",
            r"@rbe{c}^{4}= {\char`∲}^{\prime}\operatorname{ch}",
        ),
        (r"\char`\∑^2", r"{\char`∑}^{2}"),
        (r"\char`∫x", r"\char`∫x"),
    ] {
        assert_written_stably(source, expected);
        assert_eq!(
            mathema::from_latex(source).unwrap().expr(),
            mathema::from_latex(expected).unwrap().expr(),
            "{source}"
        );
    }
}

/// An ordinary atom written `\mathord{…}` takes scripts as one atom, with no
/// group around it (`\mathord{\lvert}_{1}`). An ordinary atom containing a
/// large operator is written as the group the reader reads it as
/// (`{\varointclockwise}^{\prime}`). pdfLaTeX sets `a{\lvert}_1b`,
/// `a\mathord{\lvert}_1b` and `a{\mathord{\lvert}}_1b` all 16.84pt wide, and
/// `a{\sum}^2b`, `a\mathord{\sum}^2b` and `a{\mathord{\sum}}^2b` 24.62pt.
#[test]
fn ordinary_atoms_take_scripts_without_another_group() {
    for (source, expected) in [
        (r"{\lvert}_1", r"\mathord{\lvert}_{1}"),
        (r"{\mathbin{\lvert}}_1", r"{\mathbin{\lvert}}_{1}"),
        (
            r"{\mathord{\varointclockwise}}^{\prime}",
            r"{\varointclockwise}^{\prime}",
        ),
    ] {
        assert_written_stably(source, expected);
    }
}

/// A stack on leading scripts is written in a group under scripts, which the
/// reader reads as an ordinary atom of it where braces change its class: it
/// is written as that atom, `\mathord{…}`, which takes the scripts as one
/// atom. pdfLaTeX sets `a{\underset{}{\overbrace{{{}_{1}a}}}}_{2}b`,
/// `a\mathord{…}_{2}b` and `a{\mathord{…}}_{2}b` all 32.06pt wide. Where the
/// braces change no class (`\mathord{\overset{a}{{}_1+}}_1`), the `\mathord`
/// is what keeps the atom.
#[test]
fn stacks_on_leading_scripts_take_scripts_as_ordinary_atoms() {
    for (source, expected) in [
        (
            r"\underset{}\overbrace{_1a}_2",
            r"\mathord{\underset{}{\overbrace{{{}_{1}a}}}}_{2}",
        ),
        (
            r"\overbrace{_a,}^''",
            r"\mathord{\overbrace{{}_{a},}^{\prime}}^{\prime}",
        ),
        (
            r"\mathord{\overset{a}{{}_1+}}_1",
            r"\mathord{\overset{a}{{}_{1}+}}_{1}",
        ),
        (
            r#"\mathord\stackrel{}{_1\textbullet}_""#,
            r#"\mathord{\overset{}{{}_{1}\mathbin{•}}}_""#,
        ),
    ] {
        assert_written_stably(source, expected);
    }
}

/// Leading scripts are written on an empty group (`{}_{1}-`), which the
/// reader reads as an empty ordinary atom before their base until
/// normalization joins them, so a group around an atom whose class is that
/// base's (in a font, a color, under scripts) changes no class it sees: an
/// ordinary atom of one is written `\mathord{…}`, and leading scripts on one
/// in a group. (`\mathord` sets one ordinary atom, as TeX's group does.)
#[test]
fn atoms_of_leading_scripts_are_written_as_ordinary_atoms() {
    for (source, expected) in [
        (
            r"\mathord{\mathbf{{}_1-}_1}",
            r"\mathord{\mathbf{{}_{1}-}_{1}}",
        ),
        (
            r"^2\textcolor{d}{\sideset{_2}{}\lneq}_!",
            r"{{}^{2}{\textcolor{d}{{}_{2}\lneq}}_!}",
        ),
        (
            r"\mathord{\mathbf{'<}_1}",
            r"\mathord{\mathbf{{}^{\prime}<}_{1}}",
        ),
        (
            r"\mathord{\overset{}{_1-}^2}",
            r"\mathord{\overset{}{{}_{1}-}^{2}}",
        ),
        (
            r"{\mathrm{\sideset{^2}{}\lneq}^2}",
            r"\mathord{\mathrm{{}^{2}\lneq}^{2}}",
        ),
        // In a color under a font, and leading scripts on those again.
        (
            r"_1\mathbf\textcolor{d}{\sideset{_2}{}\lneq}'",
            r"{{}_{1}\mathbf{\textcolor{d}{{}_{2}\lneq}}^{\prime}}",
        ),
        (
            r"_1\mathbf{^2\textcolor{d}{\sideset{_2}{}\lneq}}'",
            r"{{}_{1}\mathbf{{{}^{2}\textcolor{d}{{}_{2}\lneq}}}^{\prime}}",
        ),
        // A color is a group in TeX: leading scripts in one are their group,
        // as the reader reads them in the argument, an ordinary atom.
        (
            r"\sum\mathbf\textcolor{a}{\sideset{_2}{}\lneq}'",
            r"\sum {\mathbf{\textcolor{a}{{}_{2}\lneq}}^{\prime}}",
        ),
        // A stack takes the class of what it stacks on (amsmath's
        // `\overset`), so a group of leading scripts on one on a relation is
        // an ordinary atom, and stays one.
        (
            r"a{_1\stackrel{}{_1\leq}}b",
            r"a {{}_{1}\overset{}{{}_{1}\leq}}b",
        ),
    ] {
        assert_written_stably(source, expected);
    }
    // So does one on a font (a list, as it is) on an operator.
    assert_written_stably(
        r"a{_1\mathrm{_1\sum}'}b",
        r"a {{}_{1}\mathrm{{}_{1}\sum}^{\prime}}b",
    );
    for source in [r"a{_1\stackrel{}{_1\leq}}b", r"a{_1\mathrm{_1\sum}'}b"] {
        let mathml =
            mathema::convert(source, mathema::Format::LaTeX, mathema::Format::MathML).unwrap();
        assert!(
            mathml.contains("<mi>a</mi><mrow><mmultiscripts>"),
            "{mathml}"
        );
    }
}

/// An operator's body in a group is an ordinary atom, under scripts too, as
/// TeX sets it: pdfLaTeX sets `a\int{>_a}'b` and `a\int {{>_a}^{\prime}}b`
/// both 35.00pt wide, and `a\int{=}_{}b` as `a\int{=}b` but for the empty
/// script's \scriptspace (27.86pt, 27.36pt), where `a\int =b` is 31.24pt.
/// A body without that atom whose spelling begins with a group (scripts on
/// scripts, which `\sideset` makes) is written as the atom it is read as.
#[test]
fn a_group_under_scripts_is_an_ordinary_operator_body() {
    for (source, expected) in [
        (r"a\int{=}_{}b", r"a\int {=}b"),
        (r"a\sum{\neq}_{}b", r"a\sum {\neq}b"),
        (r"a\int{>_a}'b", r"a\int {{>_a}^{\prime}}b"),
        (r"\int{\lneq'}_1", r"\int {{\lneq^{\prime}}_{1}}"),
        (r"\int\sideset{}{_1}\lneq'", r"\int {{\lneq^{\prime}}_{1}}"),
        (r"\sum\sideset{}{'}\lneq_1", r"\sum {{\lneq_{1}}^{\prime}}"),
        (
            r"\iint\sideset{}{'}\lneq'",
            r"\iint {{\lneq^{\prime}}^{\prime}}",
        ),
    ] {
        assert_written_stably(source, expected);
    }
    // The body is the ordinary atom, as `a\int{=}b` reads.
    let mathml = |source: &str| {
        mathema::convert(source, mathema::Format::LaTeX, mathema::Format::MathML).unwrap()
    };
    assert_eq!(mathml(r"a\int{=}_{}b"), mathml(r"a\int{=}b"));
}

/// An unresolved color is written on the raw route as an ordinary atom of
/// its content. An operator without a body there, before an empty group or a
/// script on an empty base, is written with that node as its body
/// (`\int{}`), so the atom is the group the operator with its body is
/// written as: `\mathord{\int{}}` was read back and written `{\int{}}`.
/// (TeX sets both as one ordinary atom.)
#[test]
fn an_ordinary_atom_of_an_operator_and_its_written_body_is_a_group() {
    for (source, expected) in [
        (r"a\color{}\int\relax{}", r"a{\int{}}"),
        (r"a\textcolor{}{\int\relax{}}", r"a{\int{}}"),
        (r"a\color{}\iint\relax{}_1", r"a{\iint {{}_{1}}}"),
        (r"a\textcolor{}{\iint\relax{}_1}b", r"a{\iint {{}_{1}}}b"),
        // Under leading scripts, as an operator with its body is.
        (
            r"'\textcolor{}{\int\relax{}}",
            r"{{}^{\prime}\mathord{\int{}}}",
        ),
    ] {
        let [heap, compact] = normalized_latex(source).expect("reads");
        assert_eq!(compact, expected, "{source}");
        assert_eq!(heap, expected, "{source}");
        let [heap_again, compact_again] = normalized_latex(&compact).expect("reads back");
        assert_eq!(compact_again, compact, "{source}");
        assert_eq!(heap_again, heap, "{source}");
        // convert() makes the color a group of its content first.
        let once =
            mathema::convert(source, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        let twice =
            mathema::convert(&once, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        assert_eq!(twice, once, "{source}");
    }
}

/// `\color` reads an operator alone as `\textcolor` does, as the symbol. An
/// operator whose scripts are empty keeps them (TeX sets their
/// \scriptspace), and is written as the symbol it reads back as.
#[test]
fn a_color_switch_holds_a_lone_operator_as_its_symbol() {
    for (source, expected) in [
        (
            r"\stackrel1\color{a}\sum",
            r"\mathop{\textcolor{a}{\sum}}\limits^{1}",
        ),
        (
            r"\underset)\color{a}\prod",
            r"\mathop{\textcolor{a}{\prod}}\limits_)",
        ),
        // An empty limit is set, as in TeX: the operator with it is no
        // lone symbol.
        (
            r"\underset*\color{a}\iint_{}",
            r"\underset{*}{\textcolor{a}{\iint_{}}}",
        ),
        (
            r"\underset+\textcolor{a}{\prod_{}}",
            r"\underset{+}{\textcolor{a}{\prod_{}}}",
        ),
        (
            r"\underset{a}{\textcolor{a}{\int^{}}}",
            r"\underset{a}{\textcolor{a}{\int^{}}}",
        ),
    ] {
        assert_written_stably(source, expected);
    }
}

/// Scripts on a stack of operator class, or on leading scripts, are written
/// on a group, an ordinary atom in TeX: pdfLaTeX sets `a{\underbrace{x}}_1b`
/// as wide as `a\mathord{\underbrace{x}}_1b` (32.06pt), not with the thin
/// spaces of an operator. The renderer spaces the node as that group, and
/// MathML marks it so.
#[cfg(feature = "render")]
#[test]
fn scripts_on_a_braced_stack_space_as_an_ordinary_atom() {
    let width = |source: &str| {
        let options = mathema::render::RenderOptions::default();
        mathema::from_latex(source)
            .unwrap()
            .prepare_render(&options)
            .unwrap()
            .geometry(&options)
            .unwrap()
            .width_px
    };
    for (braced, ordinary) in [
        (r"a{\underbrace{x}}_1b", r"a\mathord{\underbrace{x}}_1b"),
        (r"a{\underbrace{x}_1}^2b", r"a\mathord{\underbrace{x}_1}^2b"),
        (
            r"a{\overset{a}{\sum}}^2b",
            r"a\mathord{\overset{a}{\sum}}^2b",
        ),
        (
            r"a{\underset{1}{\lim}}_2b",
            r"a\mathord{\underset{1}{\lim}}_2b",
        ),
        (r"a{\overbrace{x+y}}^2b", r"a\mathord{\overbrace{x+y}}^2b"),
        (r"a{}^2{\mathop{x}'}^2b", r"a{}^2\mathord{\mathop{x}'}^2b"),
        (r"a{\int}_1b", r"a\mathord{\int}_1b"),
    ] {
        let (got, want) = (width(braced), width(ordinary));
        assert!((got - want).abs() < 1e-3, "{braced}: {got} vs {want}");
        let mathml =
            mathema::convert(braced, mathema::Format::LaTeX, mathema::Format::MathML).unwrap();
        assert!(
            mathml.contains(r#"data-mjx-texclass="ORD""#),
            "{braced}: {mathml}"
        );
    }
    // A stack on a relation is one under scripts, as amsmath sets it.
    assert!(width(r"a\overset{a}{=}^2b") > width(r"a\mathord{\overset{a}{=}}^2b") + 1.0);
}

/// amsmath sets `\sideset` as an empty box (an ordinary atom) and then
/// `\mathop{…}`, so with limits it is an operator, unlike a plain stack on
/// a scripted sum. Empty scripts on nothing (`{}_{}`) are TeX's empty
/// ordinary atom, not nothing.
#[cfg(feature = "render")]
#[test]
fn sideset_is_an_operator_and_empty_scripts_keep_their_atom() {
    let width = |source: &str| {
        let options = mathema::render::RenderOptions::default();
        mathema::from_latex(source)
            .unwrap()
            .prepare_render(&options)
            .unwrap()
            .geometry(&options)
            .unwrap()
            .width_px
    };
    let latex = |source: &str| {
        mathema::convert(source, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap()
    };
    let mathml = |source: &str| {
        mathema::convert(source, mathema::Format::LaTeX, mathema::Format::MathML).unwrap()
    };
    for (source, written, operator, ordinary) in [
        (
            r"a\sideset{}{'}\sum_i b",
            r"a{}\mathop{\underset{i}{{\sum}^{\prime}}}b",
            r"a{}\mathop{\underset{i}{{\sum}'}}b",
            r"a{}\underset{i}{{\sum}'}b",
        ),
        (
            r"a\sideset{_1}{^2}\sum_i^n b",
            r"a{}\mathop{\underset{i}{\overset{n}{{{}_{1}\sum}^{2}}}}b",
            r"a{}\mathop{\underset{i}{\overset{n}{{}_1{\sum}^2}}}b",
            r"a{}\underset{i}{\overset{n}{{}_1{\sum}^2}}b",
        ),
        // Without limits too.
        (
            r"a\sideset{}{'}\sum b",
            r"a{}\mathop{{\sum}^{\prime}}b",
            r"a{}\mathop{{\sum}'}b",
            r"a{}{\sum}'b",
        ),
        (
            r"a\sideset{_1}{^2}\sum b",
            r"a{}\mathop{{{}_{1}\sum}^{2}}b",
            r"a{}\mathop{{}_1{\sum}^2}b",
            r"a{}{{}_1\sum}^2b",
        ),
        (
            r"a\sideset{}{'}\prod b",
            r"a{}\mathop{{\prod}^{\prime}}b",
            r"a{}\mathop{{\prod}'}b",
            r"a{}{\prod}'b",
        ),
        (
            r"a\sideset{}{'}\int b",
            r"a{}\mathop{{\int}^{\prime}}b",
            r"a{}\mathop{{\int}'}b",
            r"a{}{\int}'b",
        ),
        (
            r"a\sideset{_1}{}\sum b",
            r"a{}\mathop{{}_{1}\sum}b",
            // TeX spaces `{}_1` and `\sum` apart in the written group.
            r"a{}\mathop{{}_1{\sum}}b",
            r"a{}{{}_1{\sum}}b",
        ),
    ] {
        let (got, want) = (width(source), width(operator));
        assert!((got - want).abs() < 1e-3, "{source}: {got} vs {want}");
        assert!(got > width(ordinary) + 1.0, "{source}");
        assert_eq!(latex(source), written);
        assert_eq!(latex(written), written);
        assert!(
            mathml(source)
                .contains(r#"<mrow data-mjx-texclass="ORD"></mrow><mrow data-mjx-texclass="OP">"#),
            "{source}"
        );
    }
    // A plain stack on a scripted sum stays an ordinary atom.
    let plain = r"a\underset{i}{{\sum}'}b";
    assert_eq!(latex(plain), r"a\underset{i}{{\sum}^{\prime}}b");
    assert!(width(r"a\sideset{}{'}\sum_i b") > width(plain) + 1.0);
    assert!(!mathml(plain).contains("OP"));

    for (source, written, same) in [
        (r"{}_{}=x", r"{}= x", r"{}=x"),
        (r"{}^{}=x", r"{}= x", r"{}=x"),
        (r"{}_{}\sin", r"{}\sin", r"{}\sin"),
        (r"\max{}_{}", r"\max{}", r"\max{}"),
    ] {
        let (got, want) = (width(source), width(same));
        assert!((got - want).abs() < 1e-3, "{source}: {got} vs {want}");
        assert_eq!(latex(source), written);
        assert!(
            mathml(source).contains(r#"<mrow data-mjx-texclass="ORD"></mrow>"#),
            "{source}"
        );
    }
    assert!(width(r"{}_{}=x") > width(r"=x") + 1.0);
    assert!(width(r"{}_{}\sin") > width(r"\sin") + 1.0);
}

#[test]
fn fenced_content_is_normalized_as_a_list() {
    for (source, latex) in [
        // `{}_{}` is the empty ordinary atom `{}`.
        (r"\left( ' {}_{} \right)", r"\left( {{}^{\prime}{}} \right)"),
        (r"\left( 1{}2 \right)", r"\left( 1{}2 \right)"),
        (
            r"\left( {a{b}}\middle|{}c \right)",
            r"\left( ab \middle| {}c \right)",
        ),
        (r"\left( '{}x \right)", r"\left( {{}^{\prime}{}}x \right)"),
        // The group is a stack of its own.
        (r"\left( a\\ {b\\ c} \right)", r"\left( a\\ {b\\ c} \right)"),
        (
            r"\left( {\large x}{y} \right)",
            r"\left( {\large x}y \right)",
        ),
    ] {
        assert_eq!(
            normalized_latex(source).unwrap(),
            [latex, latex],
            "{source}"
        );
        assert_eq!(normalized_latex(latex).unwrap(), [latex, latex], "{source}");
    }
}

#[test]
fn sized_and_starred_operators_in_accents_are_stable() {
    for (source, latex) in [
        (r"\hat{\operatorname*{mod}}", r"\hat{\operatorname{mod}}"),
        (r"\^\big\bmod", r"\hat{\bmod}"),
        (r"\hat{\Big\lim}", r"\hat{\lim}"),
        (r"\vec{\big\big\bmod}", r"\vec{\bmod}"),
        (
            r"\hat{\textcolor{$}{\operatorname*{mod}}}",
            r"\hat{\operatorname{mod}}",
        ),
        (r"\hat{\big(}", r"\hat{\big(}"),
        (r"\operatorname*{mod}_x", r"\operatorname*{mod}_x"),
        (
            r"\hat{\operatorname*{mod}_x}",
            r"\hat{\operatorname*{mod}_x}",
        ),
    ] {
        use mathema::Format::LaTeX;
        assert_eq!(mathema::convert(source, LaTeX, LaTeX).unwrap(), latex);
        assert_eq!(mathema::convert(latex, LaTeX, LaTeX).unwrap(), latex);
    }
}

/// A middle delimiter takes no script beside it, and stays in the fence's list.
#[test]
fn scripts_beside_middle_delimiters_are_stable() {
    for (source, latex) in [
        (
            r"\ip{'\middle''}d",
            r"\left\langle {}^{\prime} \middle. \mathord{\char`'}{}^{\prime} \middle| d \right\rangle",
        ),
        (
            r"\left('\middle|'\right)",
            r"\left( {}^{\prime} \middle| {}^{\prime} \right)",
        ),
        (
            r"\left({}_a\middle|{}_b x\right)",
            r"\left( {}_{a} \middle| {{}_{b}x} \right)",
        ),
        (
            r"\left(a\middle'b\over c\right)",
            r"\left( \frac{a\middle.\mathord{\char`'}b}{c} \right)",
        ),
        (
            r"\left(\middle''\over c\right)",
            r"\left( \frac{\middle.\mathord{\char`'}{}^{\prime}}{c} \right)",
        ),
    ] {
        use mathema::Format::LaTeX;
        assert_eq!(mathema::convert(source, LaTeX, LaTeX).unwrap(), latex);
        assert_eq!(mathema::convert(latex, LaTeX, LaTeX).unwrap(), latex);
    }
}

#[test]
fn scripts_and_limits_with_nothing_beside_them_are_stable() {
    for (source, latex) in [
        (r"_{\hspace{}^C}", r"{}_{{}^{C}}"),
        // The group is an atom of its own, which the script is on.
        (r"\mathop\max{^2}", r"\mathop{\max}{}^{2}"),
        (r"\mathop\bmod{}^t", r"\mathop{\bmod}{}^{t}"),
        // An empty limit is set, as in TeX, and written as a set one is.
        (r"\overset{}\mathop|'", r"{\mathop{|}\limits^{}}^{\prime}"),
        (r"\overset{a}{\mathop{x}}", r"\mathop{x}\limits^a"),
        (
            "\\xrightarrow{\u{30a}}",
            r"\overset{\mathord{\char778 }}{\rightarrow}",
        ),
        (r"\sideset{_1}{}'", r"{}_{1}{}^{\prime}"),
        (r"\sideset{_1}{}{!(}", r"{{}_{1}\mathord{!(}}"),
        (r"\sideset{_1}{}\,", r"{}_{1}\,"),
        // A superscript `{}` is an atom, which TeX sets.
        (r"\sideset{_1}{}\\^{{}}", r"{{}_{1}{\\ }^{{}}}"),
    ] {
        use mathema::Format::LaTeX;
        assert_eq!(mathema::convert(source, LaTeX, LaTeX).unwrap(), latex);
        assert_eq!(mathema::convert(latex, LaTeX, LaTeX).unwrap(), latex);
    }
}

/// The heap normalizer leaves what the compact one leaves.
#[test]
fn heap_and_compact_normalize_alike() {
    for (source, latex) in [
        (r"\left( \idotsint x \right)", r"\left( \idotsint x \right)"),
        (r"\left( {\idotsint} \right)", r"\left( \idotsint \right)"),
        (r"{}^a\idotsint", r"{{}^{a}\idotsint}"),
    ] {
        for written in normalized_latex(source).unwrap() {
            assert_eq!(written, latex, "{source}");
            assert_eq!(normalized_latex(&written).unwrap(), [latex, latex]);
        }
    }
    for source in [
        r"\left(\textcolor{red}{\big\middle/\texttt{a}}\right)",
        r"\left({\middle.'}\right)",
        r"\left({\middle/-}\right)",
    ] {
        let [heap, _] = normalized_latex(source).unwrap();
        assert_eq!(normalized_latex(&heap).unwrap()[0], heap, "{source}");
    }
}

/// A colored operator token stays the bare operator, whose body is beside it.
#[test]
fn colored_operator_tokens_stay_operators() {
    use mathema::Format::LaTeX;
    for (source, latex) in [
        ("_1\\textcolor{}\\int\u{300}", "{}_{1}\\int {\u{300}}"),
        (
            r"\foo{\textcolor{}\int}",
            r"\mathord{\text{$\backslash$foo}\{\int \}}",
        ),
        (r"\textcolor{red}\sum x", r"\textcolor{red}{\sum}x"),
        (
            r"\foo{\idotsint}",
            r"\mathord{\text{$\backslash$foo}\{\idotsint\}}",
        ),
        (
            r"\foo{\textcolor{}\int+}",
            r"\mathord{\text{$\backslash$foo}\{\int +\}}",
        ),
    ] {
        assert_eq!(mathema::convert(source, LaTeX, LaTeX).unwrap(), latex);
        assert_eq!(mathema::convert(latex, LaTeX, LaTeX).unwrap(), latex);
    }
    for color in [
        r"\textcolor{red}",
        r"\colorbox{red}",
        r"\fcolorbox{red}{red}",
    ] {
        let parsed = mathema::from_latex(&format!(r"{color}\sum x")).unwrap();
        assert!(!parsed.to_omml().unwrap().contains("m:nary"), "{color}");
        assert_eq!(
            parsed.to_mathml().unwrap().matches("largeop").count(),
            mathema::from_latex(&format!(r"{color}\sum"))
                .unwrap()
                .to_mathml()
                .unwrap()
                .matches("largeop")
                .count(),
        );
    }
}

/// Command arguments and operator bodies recurse without a group, so they
/// have a depth limit.
#[test]
fn command_chains_are_bounded() {
    let chain = |command: &str, n| mathema::from_latex(&format!(r"{}\alpha", command.repeat(n)));
    assert_eq!(chain(r"\big", 100).unwrap().to_latex().unwrap(), r"\alpha");
    for command in [
        r"\big",
        r"\hat",
        r"\sum",
        r"\mathop",
        r"\sqrt",
        r"\frac",
        r"\big\mathop",
        r"\big\sum",
        r"\textcolor{red}",
        r"\color{red}",
    ] {
        for n in [200, 8_000] {
            assert!(chain(command, n).is_err(), "{command} {n}");
        }
    }
}

/// What the expression's depth limit refuses is not parsed to its end first:
/// these overflowed a 2 MB stack.
#[test]
fn deep_tables_are_refused_in_time() {
    for (open, close, accepted) in [
        (r"\begin{matrix}", r"\end{matrix}", 64),
        (r"\begin{cases}", r"\end{cases}", 42),
        (r"\begin{matrix}\hat{", r"}\end{matrix}", 42),
        (r"\begin{matrix}x_{", r"}\end{matrix}", 42),
        (r"\left(\begin{matrix}", r"\end{matrix}\right)", 42),
        (r"\xymatrix{", "}", 64),
        (r"\begin{empheq}{align}", r"\end{empheq}", 64),
        (r"\big\sum_{", "}", 60),
        (r"\mathbf{", "}", 126),
        (r"\textcolor{red}{", "}", 126),
    ] {
        let nested =
            |n| mathema::from_latex(&format!("{}x{}", open.repeat(n), close.repeat(n))).is_ok();
        assert!(nested(accepted), "{open} {accepted}");
        for n in [130, 1_000] {
            assert!(!nested(n), "{open} {n}");
        }
    }
}

#[test]
fn braces_over_operators_take_labels() {
    use mathema::Format::LaTeX;
    for (source, latex) in [
        (r"\underbrace{\mathop{e}}", r"\underbrace{\mathop{e}}"),
        (r"\underbrace{\mathop{e}}_n", r"\underbrace{\mathop{e}}_n"),
        (r"\overbrace{\max}^2", r"\overbrace{\max}^{2}"),
        (
            r"\underbrace{\sum}_n^m",
            r"\overset{m}{\underbrace{\sum}_n}",
        ),
        (r"\underbrace{x}^n", r"\overset{n}{\underbrace{x}}"),
        (r"\overbracket{x}_n", r"\underset{n}{\overbracket{x}}"),
        (r"\overbracket{\mathop{e}}^n", r"\overbracket{\mathop{e}}^n"),
        (r"\overline{\mathop{e}}", r"\overline{\mathop{e}}"),
        (r"\underline{\mathop{e}}", r"\underline{\mathop{e}}"),
        (
            r"\overrightarrow{\mathop{e}}_n",
            r"{\overrightarrow{\mathop{e}}}_n",
        ),
        (r"{\underbrace{x}}_n", r"{\underbrace{x}}_n"),
        // Beside the brace, as an operator: a group would be ordinary, and
        // KaTeX takes `\nolimits` only after `\mathop`.
        (
            r"\underbrace{x}\nolimits_n",
            r"\mathop{\underbrace{x}}\nolimits_n",
        ),
        (r"\underset{n}{\underbrace{x}}", r"{\underbrace{x}_n}"),
        (r"\overset{⏞}{x}", r"\overbrace{x}"),
    ] {
        assert_eq!(mathema::convert(source, LaTeX, LaTeX).unwrap(), latex);
        assert_eq!(mathema::convert(latex, LaTeX, LaTeX).unwrap(), latex);
        if source.contains(r"\max") {
            continue;
        }
        // And through MathML (which fixes the limits of a name in an accent).
        let mathml = mathema::from_latex(source).unwrap().to_mathml().unwrap();
        let back = mathema::from_mathml(&mathml).unwrap().to_latex().unwrap();
        assert_eq!(back, latex, "{mathml}");
    }
    let labelled = mathema::from_latex(r"\underbrace{x}_n").unwrap();
    assert!(
        labelled
            .to_mathml()
            .unwrap()
            .contains("</munder><mi>n</mi></munder>")
    );
    assert!(
        labelled
            .to_omml()
            .unwrap()
            .contains("<m:limLow><m:e><m:groupChr>")
    );
}

/// The label of a bracket is not one of the bracket character's own.
#[test]
fn unicode_math_braces_keep_their_labels() {
    use mathema::Format::{LaTeX, UnicodeMath};
    for (latex, unicode, read) in [
        (r"\overbracket{x}^n", "〖x┴⎴〗┴n", r"\overbracket{x}^n"),
        (
            r"\underbracket{x+y}_n",
            "〖〖x+y〗┬⎵〗┬n",
            r"\underbracket{x+ y}_n",
        ),
        (
            r"\overbracket{x}_n^m",
            "〖x┴⎴〗┬n┴m",
            r"\underset{n}{\overbracket{x}^m}",
        ),
        (
            r"a+\underbrace{x}_{\text{foo}}=b",
            "a+〖⏟x〗┬\"foo\"=b",
            r"a+ \underbrace{x}_{\text{foo}}= b",
        ),
        (r"x_{\text{foo}}=b", "x_\"foo\"=b", r"x_{\text{foo}}= b"),
    ] {
        assert_eq!(
            mathema::convert(latex, LaTeX, UnicodeMath).unwrap(),
            unicode
        );
        assert_eq!(mathema::convert(unicode, UnicodeMath, LaTeX).unwrap(), read);
    }
    // A mark below survives OMML.
    for unicode in ["a\u{331}", "a\u{323}", "c\u{327}"] {
        let omml = mathema::from_unicode_math(unicode)
            .unwrap()
            .to_omml()
            .unwrap();
        let back = mathema::from_omml(&omml).unwrap();
        assert_eq!(back.to_unicode_math().unwrap(), unicode);
    }
}

#[test]
fn braced_operators_are_ordinary() {
    use mathema::Format::LaTeX;
    for (source, latex) in [
        (r"{\sum}x", r"\mathord{\sum}x"),
        (r"a{\int}x", r"a\mathord{\int}x"),
        (r"\sum {\sum}x", r"\sum {\sum}x"),
        (r"\sum{}x", r"\sum{}x"),
        (r"{\sum x}", r"{\sum x}"),
        (r"{\sum}", r"\sum"),
        // So is one at the end of a list, which a thin space is before.
        (r"x^{a{\sum}}", r"x^{a\mathord{\sum}}"),
        (r"a{\sum x}b", r"a{\sum x}b"),
        (r"a{\sum_1}b", r"a{\sum_{1}}b"),
        (r"a{\sin}b", r"a\mathord{\sin}b"),
        (r"{\sum\limits}x", r"{\sum\limits}x"),
        // So is any other atom, glue and nothing in braces.
        (r"a{\quad}b", r"a{\quad }b"),
        (r"a{\relax}b", r"a{}b"),
        (r"\times{\relax\times}", r"\times \mathord{\times}"),
        // A body keeps its class without braces and is ordinary with them.
        (r"\sum\to x", r"\sum \rightarrow x"),
        (r"\sum{\to}x", r"\sum {\rightarrow}x"),
        (r"\sum\,x", r"\sum \,x"),
        (r"\sum{\,}x", r"\sum {\,}x"),
        (r"\sum\max x", r"\sum \max x"),
        (r"\sum{\max}x", r"\sum {\max}x"),
        // So does another operator with its body, scripts on such a body,
        // and `\colon`, which begins with a punctuation atom.
        (r"\sum\sum\,a", r"\sum \sum \,a"),
        (r"\sum{\sum\,}a", r"\sum {\sum \,}a"),
        (r"\sum)^{+}x", r"\sum )^+x"),
        (r"\sum\colon x", r"\sum \colon x"),
        (r"\sum{\colon}x", r"\sum {\colon}x"),
        // An empty group is the body, an ordinary atom. An operator without
        // a body is written with the next atom as its body, as the reader
        // reads it: TeX sets the two alike.
        (r"\sum{},", r"\sum{},"),
        (r"\int\relax(x", r"\int (x"),
        (r"\int\relax x", r"\int x"),
        // amsmath's empty box before an operator in `\sideset`.
        (r"(\sideset{}{}\int x", r"({}\int x"),
        // A switch with nothing after it is no atom: the `+` stays last.
        (r"a+\color{red}", r"a+"),
        // A script base keeps its class without braces.
        (r"\left(x\right)^2", r"\left( x \right)^{2}"),
        (r"{\left(x\right)}^2", r"{\left( x \right)}^{2}"),
        (r"x\mathinner{a}^2y", r"x\mathinner{a}^{2}y"),
        (r"x{\mathinner{a}}^2y", r"x{\mathinner{a}}^{2}y"),
    ] {
        assert_eq!(mathema::convert(source, LaTeX, LaTeX).unwrap(), latex);
        assert_eq!(mathema::convert(latex, LaTeX, LaTeX).unwrap(), latex);
    }
}

/// Text in one style around many empty groups is joined once.
#[test]
fn runs_of_text_groups_are_linear() {
    let time = |n| {
        let source = format!(r"\text{{{}}}", r"a\KaTeX ".repeat(n));
        let start = std::time::Instant::now();
        mathema::from_latex(&source).unwrap();
        start.elapsed()
    };
    time(1_000);
    assert!(time(20_000) < 60 * time(2_000) + std::time::Duration::from_millis(200));
}

/// Normalization reaches every level that the depth limit accepts.
#[test]
fn deep_proofs_are_stable() {
    use mathema::Format::LaTeX;
    for n in [26, 27, 30, 40] {
        let source = format!(r"\AXC{}", r"\BIC".repeat(n));
        let first = mathema::convert(&source, LaTeX, LaTeX).unwrap();
        assert_eq!(
            mathema::convert(&first, LaTeX, LaTeX).unwrap(),
            first,
            "{n}"
        );
    }
}

/// Inputs that names of other packages' tests and error messages hold.
#[test]
fn heap_drops_zero_spaces_and_leads_kept_groups() {
    for source in [
        r"\begin{array}{c}d{}'{9\\x}\end{array}",
        r"\begin{array}{c}{}_1{9\\x}y\end{array}",
        r"\kern/\hskip spacing does not use a mu unit",
        r"\mkern/\mskip spacing expects a mu unit",
        r"\v/\kern+a",
        r"\xymatrix{dd$' {9*~S\\x}}",
        r"\left(/\kern+\right)",
    ] {
        let [heap, compact] = normalized_latex(source).unwrap();
        assert_eq!(normalized_latex(&heap).unwrap()[0], heap, "{source}");
        assert_eq!(normalized_latex(&compact).unwrap()[1], compact, "{source}");
    }
}

/// Attributes are no level of the expression for the heap normalizer either,
/// and a sized zero-width space is dropped like another.
#[test]
fn sized_nodes_normalize_like_the_compact_ones() {
    use mathema::ast::{FontSize, NodeAttrs};
    let sized = |node| {
        MathNode::attributed(
            NodeAttrs::with_size(FontSize::Points(Rational::new(20, 1))),
            node,
        )
    };
    let mut deep = MathNode::Row(vec![
        MathNode::Number("1".into()),
        sized(MathNode::Space(Rational::zero())),
        MathNode::Number("2".into()),
    ]);
    for _ in 0..100 {
        deep = sized(MathNode::Sqrt(Box::new(deep)));
    }
    let mut heap = MathExpr::inline(vec![deep]);
    let mut compact = mathema::ast::compact::CompactExpr::from_math_expr(&heap).unwrap();
    normalize_expr(&mut heap).unwrap();
    mathema::ast::normalize::normalize_compact_expr(&mut compact).unwrap();
    assert_eq!(compact.to_math_expr().unwrap(), heap);
    assert!(format!("{heap:?}").contains("Number(\"12\")"));
}

#[test]
fn unwritable_colors_around_nothing_are_stable() {
    use mathema::Format::LaTeX;
    for source in [
        r"\sideset{_1}{}\color{}((",
        r"\sideset{_1}{}\color{}{}_|",
        r"\sideset{_1}{}\colorbox{~}{^2}",
        r"r\sideset{_1}{}\colorbox{~}~",
        r"\foo{\textcolor{}\int\int}",
        r"\left(\color{}\idotsint\right)",
        r"^m^\colorbox{~}{}x",
        r"^{\colorbox{~}\mathbf{}}",
        r"^{\bf{\colorbox{~}{}}}",
        // Braced: unbraced, a `\color` switch is no script argument.
        r"^{\color{}\colorbox{~}{\bf{}}}",
        r"+_\textcolor{}\colorbox{~}{}t",
        r"^\textcolor{}{\colorbox{~}{}}x",
        r"x_\textcolor{}{\colorbox{~}{}}+y",
        r"\mathop e_\kern_\}",
        r"\left(\sideset{}{}\int\middle.\right)",
    ] {
        let first = convert_latex(source).unwrap();
        assert_eq!(
            mathema::convert(&first, LaTeX, LaTeX).unwrap(),
            first,
            "{source}"
        );
        for (index, written) in normalized_latex(source).unwrap().into_iter().enumerate() {
            assert_eq!(
                normalized_latex(&written).unwrap()[index],
                written,
                "{source}"
            );
        }
    }
}

#[test]
fn nested_unicode_math_brackets_are_grouped() {
    use mathema::Format::{LaTeX, UnicodeMath};
    for (latex, unicode) in [
        (r"\overbracket{\overbracket{x}}", "〖x┴⎴〗┴⎴"),
        (r"\hat{\overbracket{x}}", "〖x┴⎴〗\u{302}"),
        (r"\overbracket{\underbracket{x}}", "〖x┬⎵〗┴⎴"),
    ] {
        assert_eq!(
            mathema::convert(latex, LaTeX, UnicodeMath).unwrap(),
            unicode
        );
    }
    // And a mark below survives MTEF.
    for mark in ['\u{327}', '\u{328}', '\u{323}'] {
        let source = format!("c{mark}");
        let mtef = mathema::from_unicode_math(&source)
            .unwrap()
            .to_mtef()
            .unwrap();
        let back = mathema::from_mtef(&mtef).unwrap();
        assert_eq!(back.to_unicode_math().unwrap(), source);
        let latex = format!(r"\underset{{\char{} }}{{c}}", mark as u32);
        assert_eq!(back.to_latex().unwrap(), latex);
    }
}

/// `\limits` is for operators, which a group is not.
#[test]
fn limits_after_a_group_are_refused() {
    for source in [
        r"{\sum}\limits_a x",
        r"{\sum} \nolimits_a x",
        "{\\sum}%\n \\limits_a x",
        r"{\sum}\relax\limits_a x",
        r"{{\sum}}\limits_a x",
        r"\sum {\sum}\limits_a x",
        r"a{\int}\limits",
        r"x^{{\sum}\limits_a}",
    ] {
        assert!(mathema::from_latex(source).is_err(), "{source}");
        let config = Config::default().with_strictness(Strictness::Lenient);
        let lenient = mathema::from_latex_with(source, &config).unwrap();
        assert!(!lenient.diagnostics().is_empty(), "{source}");
    }
    assert!(mathema::from_latex(r"\sum\limits_a x").is_ok());
}

/// Every tokenizer takes characters of any width anywhere. (A byte index into
/// one panics.)
#[test]
fn multibyte_characters_anywhere() {
    let latex = [
        r"\begin{CD}A @>a>b> B @VVV @AAA @. @= @| @\vert @<<< C\\ @V{x}VyV\end{CD}",
        r"\xymatrix{A \ar[r]^f_g & B \ar@{->}[d]|h \\ C \ar@/^/[u]}",
        r"\begin{prooftree}\AxiomC{a}\LeftLabel{l}\UnaryInfC{b}\BIC{c}\end{prooftree}",
        r"\ce{H2O + ^{14}_6C^2+ ->[a][b] SO4^2- v <=> A-B=C#D (aq) $x$}",
        r"\pu{123.4(5)e-6 m/s^2 kJ//mol}\SI{1.2e3}{\kilo\gram}\num{1.5(6)e7}\ang{1;2;3}",
        r"\definecolor{f}{RGB}{1,2,3}\color{f!50!blue}x\textcolor[rgb]{1,0,0}{y}",
        r"\begin{array}{|l*{2}{r@{x}c}>{\columncolor{red}}p{1cm}:}a&b\\[2pt]\cline{1-2}\end{array}",
        r"\begin{empheq}[left=\{,right=\}]{align}a&=b\end{empheq}",
        r"\rule[1em]{2em}{3pt}\raisebox{1em}{$x$}\hspace*{1cm}\kern-2mu\genfrac(]{0pt}{1}{a}{b}",
        r#"\char"41\char`\a\char'101\verb|a b|\text{\char`\x \'e\"{o}\c{c}\v s}"#,
        r"\newcommand{\f}[2][d]{#1x#2}\f[q]{r}\def\a#1.#2{#1}\a b.c\let\x=y",
        r"\sqrt[3]{x}\left<\frac12\middle/\right>\Bigm|\xrightarrow[b]{a}\prescript{a}{b}{c}",
        r"\href{u}{y}\tag*{2}\dv[2]{f}{x}\qty(a)\Braket{a|b}\Set{x|y}\mqty(a&b\\c&d)",
    ];
    let others = [
        "√(3&x)+■(a&b@c&d)^2_(ij)〖x┴⎴〗┴n \"t\" ∑_(i=1)^n▒a_i █(a&=b) (a/b) ⟨x|y⟩ x ̂",
        "<math><mi mathsize='12pt'>x</mi><mn>1</mn><mspace width='1em'/><ms lquote='\"'>s</ms>&alpha;<mtable columnalign='left right'><mtr><mtd>y</mtd></mtr></mtable></math>",
        "<m:oMath xmlns:m='http://schemas.openxmlformats.org/officeDocument/2006/math'><m:acc><m:accPr><m:chr m:val='^'/></m:accPr><m:e><m:r><m:rPr><m:sty m:val='p'/></m:rPr><m:t>x</m:t></m:r></m:e></m:acc></m:oMath>",
    ];
    let strict = Config::default();
    let lenient = Config::default().with_strictness(Strictness::Lenient);
    let read = |source: &str, index: usize| {
        for config in [&strict, &lenient] {
            let parsed = match index {
                0 => mathema::from_unicode_math_with(source, config),
                1 => mathema::from_mathml_with(source, config),
                2 => mathema::from_omml_with(source, config),
                _ => mathema::from_latex_with(source, config),
            };
            if let Ok(parsed) = parsed {
                let _ = parsed.to_latex();
                let _ = parsed.to_unicode_math();
            }
        }
    };
    let sources = others
        .iter()
        .enumerate()
        .map(|(index, &source)| (index, source));
    for (index, source) in sources.chain(latex.iter().map(|&source| (3, source))) {
        let mut ends = source.char_indices().map(|(at, _)| at).collect::<Vec<_>>();
        ends.push(source.len());
        for pair in ends.windows(2) {
            for wide in ["é", "\u{301}", "\u{3000}", "\u{1D400}"] {
                let (before, after) = (&source[..pair[0]], &source[pair[0]..]);
                read(&format!("{before}{wide}{after}"), index);
                read(&format!("{before}{wide}{}", &source[pair[1]..]), index);
                read(&format!("{before}{wide}"), index);
            }
        }
    }
}

/// The heap normalizer and writers on trees that no LaTeX gives.
#[test]
fn heap_trees_normalize_and_write_like_compact_ones() {
    use mathema::ast::compact::CompactExpr;
    use mathema::ast::normalize::normalize_compact_expr;
    use mathema::ast::{FontSize, NodeAttrs};
    use mathema::writer::unicode_math::UnicodeMathWriter;
    let sized = |node| {
        MathNode::attributed(
            NodeAttrs::with_size(FontSize::Points(Rational::new(20, 1))),
            node,
        )
    };
    let symbol = |kind, text: &str| MathNode::Symbol(kind, text.into());
    let leading = || MathNode::superscript(MathNode::Row(vec![]), MathNode::Number("2".into()));
    let fenced = |content: Vec<MathNode>| {
        MathNode::fenced(
            "(".into(),
            ")".into(),
            content.into_iter().map(FencedItem::Element).collect(),
        )
    };
    let dots = |first| {
        MathNode::Row(vec![
            first,
            symbol(SymbolKind::Ordinary, "\u{22EF}"),
            symbol(SymbolKind::LargeOp, "\u{222B}"),
        ])
    };
    let cell = |nodes| MathNode::array(vec![ColumnAlign::Center], vec![vec![nodes]], None, false);
    for node in [
        // A zero-width space, also a sized one, and an emptied sized group.
        fenced(vec![
            symbol(SymbolKind::BinaryOp, "+"),
            MathNode::Space(Rational::zero()),
            sized(MathNode::Space(Rational::zero())),
            symbol(SymbolKind::BinaryOp, "+"),
        ]),
        fenced(vec![
            symbol(SymbolKind::BinaryOp, "+"),
            sized(MathNode::subscript(
                MathNode::Row(vec![]),
                MathNode::Space(Rational::zero()),
            )),
        ]),
        // A leading script leads the first node of a group kept for its break.
        cell(vec![
            leading(),
            MathNode::Row(vec![
                MathNode::Number("9".into()),
                MathNode::LineBreak,
                MathNode::Identifier("x".into()),
            ]),
        ]),
        // But no space, sized or not.
        MathNode::Row(vec![leading(), MathNode::Space(Rational::new(1, 1))]),
        MathNode::Row(vec![leading(), sized(MathNode::Space(Rational::new(1, 1)))]),
        // An `\\idotsint` stays one, with a sized sign too.
        fenced(vec![dots(symbol(SymbolKind::LargeOp, "\u{222B}"))]),
        fenced(vec![dots(sized(symbol(SymbolKind::LargeOp, "\u{222B}")))]),
    ] {
        let mut heap = MathExpr::inline(vec![node]);
        let mut compact = CompactExpr::from_math_expr(&heap).unwrap();
        normalize_expr(&mut heap).unwrap();
        normalize_compact_expr(&mut compact).unwrap();
        assert_eq!(heap, compact.to_math_expr().unwrap());
    }
    let bracket = |base| MathNode::accent(base, '\u{23B4}', AccentPosition::Above, true);
    let x = || MathNode::Identifier("x".into());
    for node in [bracket(bracket(x())), bracket(sized(bracket(x())))] {
        let expr = MathExpr::inline(vec![node]);
        let written = UnicodeMathWriter::write(&expr, &Config::default()).unwrap();
        assert_eq!(written, "〖x┴⎴〗┴⎴");
    }
}

/// The text around a logo in a box is one node.
#[test]
fn text_boxes_hold_one_text() {
    for source in [
        r"\angl{a\KaTeX b}",
        r"\mbox{a\texttt{}b}",
        r"\text{a\KaTeX b}",
    ] {
        let nodes = mathema::from_latex(source).unwrap().expr().into_nodes();
        assert_eq!(format!("{nodes:?}").matches("Text(").count(), 1, "{source}");
    }
}

/// A bare operator in a fence is written with its body, as in a row; an
/// empty `\sideset` leaves amsmath's empty box before it.
#[test]
fn bare_operators_in_fences_are_stable() {
    use mathema::Format::LaTeX;
    for (source, latex) in [
        (
            r"\left(\sideset{}{}\sum2\right)",
            r"\left( {}\sum {2} \right)",
        ),
        (
            r"\left(\sideset{}{}\sum+\middle|\sideset{}{}\int\right)",
            r"\left( {}\sum + \middle| {}\int \right)",
        ),
        (
            r"\pmod{\textcolor{}\int)}",
            r"\quad (\operatorname{mod}\,\int ))",
        ),
        (r"\pod{\textcolor{}\int)}", r"\quad (\int ))"),
    ] {
        assert_eq!(mathema::convert(source, LaTeX, LaTeX).unwrap(), latex);
        assert_eq!(mathema::convert(latex, LaTeX, LaTeX).unwrap(), latex);
    }
}

#[test]
fn colored_operators_in_braces_are_symbols() {
    for color in [
        r"\textcolor{red}",
        r"\colorbox{red}",
        r"\fcolorbox{red}{red}",
    ] {
        for scripts in ["", "_a^b", "^2"] {
            let [braced, token] = [r"{\sum}", r"\sum"].map(|operator| {
                let source = format!("{color}{operator}{scripts} x");
                let parsed = mathema::from_latex(&source).unwrap();
                [
                    parsed.to_latex().unwrap(),
                    parsed.to_mathml().unwrap(),
                    parsed.to_omml().unwrap(),
                    parsed.to_unicode_math().unwrap(),
                ]
            });
            assert_eq!(braced, token, "{color}{scripts}");
            assert!(!braced[2].contains("m:nary"));
        }
    }
}

/// An operator without an operand has no thin space of its own.
#[cfg(feature = "render")]
#[test]
fn bare_operators_have_no_space() {
    let width = |source: &str| {
        let svg = mathema::from_latex(source).unwrap().to_svg_text().unwrap();
        let width = svg.split("width=\"").nth(1).unwrap();
        width.split('"').next().unwrap().parse::<f64>().unwrap()
    };
    let x = r"\textcolor{red}\sum x";
    for source in [r"\textcolor{red}{\sum}x", r"\sum x", r"\sum {}x"] {
        assert!((width(source) - width(x)).abs() < 0.01, "{source}");
    }
    // A lone sum fits inside the 1.8em brace minimum. Use a wider base
    // too so that stray glue after a bare sum would still be detected.
    assert_eq!(width(r"\underbrace{\sum}"), width(r"\underbrace{}"));
    assert!((width(r"\underbrace{ab\sum}") - width(r"ab\textcolor{red}\sum")).abs() < 0.01);
}

#[test]
fn combining_marks_are_accents() {
    use mathema::Format::{LaTeX, UnicodeMath};
    for (unicode, latex) in [
        ("a\u{301}", r"\acute{a}"),
        ("a\u{305}", r"\overline{a}"),
        ("a\u{331}", r"\underline{a}"),
        ("a\u{332}", r"\underline{a}"),
        ("a\u{330}", r"\utilde{a}"),
        ("a\u{20D6}", r"\overleftarrow{a}"),
        ("a\u{20E1}", r"\overleftrightarrow{a}"),
        ("a\u{20EE}", r"\underleftarrow{a}"),
        ("a\u{20D1}", r"\overrightharpoon{a}"),
        // No command: by its code, which does not join the brace.
        ("a\u{30B}", r"\overset{\char779 }{a}"),
        ("a\u{323}", r"\underset{\char803 }{a}"),
    ] {
        assert_eq!(
            mathema::convert(unicode, UnicodeMath, LaTeX).unwrap(),
            latex
        );
        assert_eq!(mathema::convert(latex, LaTeX, LaTeX).unwrap(), latex);
        // The mark stays where it is.
        assert_eq!(
            mathema::convert(unicode, UnicodeMath, UnicodeMath).unwrap(),
            unicode
        );
    }
}

/// An empty preamble is the preamble, not the first cell.
#[test]
fn empty_array_preamble() {
    for (source, latex) in [
        (
            r"\begin{array}{}\hline\end{array}",
            r"\begin{array}{} \hline  \end{array}",
        ),
        (
            r"\begin{array}\hline\end{array}",
            r"\begin{array}{} \hline  \end{array}",
        ),
        (
            r"\begin{array}{}\hline a\\\hline\end{array}",
            r"\begin{array}{} \hline a \\ \hline \end{array}",
        ),
        (
            r"\begin{array}{}\hdashline a\end{array}",
            r"\begin{array}{} \hdashline a \end{array}",
        ),
        (
            r"\begin{array}{}a&b\end{array}",
            r"\begin{array}{} a & b \end{array}",
        ),
        (
            r"\begin{array}{}{}a\end{array}",
            r"\begin{array}{} {}a \end{array}",
        ),
        (
            r"\begin{array}{c}\hline\end{array}",
            r"\begin{array}{c} \hline  \end{array}",
        ),
    ] {
        use mathema::Format::LaTeX;
        assert_eq!(mathema::convert(source, LaTeX, LaTeX).unwrap(), latex);
        assert_eq!(mathema::convert(latex, LaTeX, LaTeX).unwrap(), latex);
    }
}

/// A group TeX makes an ordinary atom survives each format that can spell
/// one, and each that cannot says so.
#[test]
fn braced_atoms_survive_every_format() {
    use mathema::Format::{self, LaTeX, MathML, Mtef, Omml, UnicodeMath};
    let via = |source: &str, format: Format| {
        let (written, diagnostics) =
            mathema::convert_with_diagnostics(source, LaTeX, format).unwrap();
        let back = mathema::convert(&written, format, LaTeX).unwrap();
        (written, back, diagnostics)
    };
    for (source, format, expected) in [
        // An ordinary delimiter is no fence.
        (
            r"\left[0,1{[}\right.",
            MathML,
            r"\left[ 0,1\mathord{[} \right.",
        ),
        (
            r"\left(a{)}b\right)",
            MathML,
            r"\left( a\mathord{)}b \right)",
        ),
        // A group of another atom.
        (
            r"\mathbf{{\overset{a}{=}}{\quad}}",
            MathML,
            r"\mathbf{{\overset{a}{=}}{\quad }}",
        ),
        (r"a{}{\int}b", MathML, r"a{}\mathord{\int}b"),
        // Leading scripts on an empty atom before a group, and a grouped space.
        (r"a{}^2{\quad}b", UnicodeMath, r"a {{}^{2}{\quad }}b"),
        (r"{}^2{}", UnicodeMath, r"{{}^{2}{}}"),
        (r"a{~}^2b", UnicodeMath, r"a{\ }^{2}b"),
        (r"{-}'", UnicodeMath, r"\mathord{-}^{\prime}"),
        // A scripted space in its group is one factor of a fraction.
        (r"\frac{{\,}_{x}}{x}", UnicodeMath, r"\frac{{\,}_x}{x}"),
        // Leading scripts on an operator in braces: OMML's box is the class
        // atom, which holds them in their group (`\mathord`, as TeX sets
        // the group).
        (r"a{{}^{2}+}b", Omml, r"a\mathord{{}^{2}+}b"),
        (r"\left({},\right)", Omml, r"\left( {}, \right)"),
    ] {
        let (written, back, _) = via(source, format);
        assert_eq!(back, expected, "{source} as {written}");
    }
    // An empty atom is written as one.
    for source in [r"x={}", r"{}+x", r"\sum{},x"] {
        let (written, back, diagnostics) = via(source, UnicodeMath);
        assert!(diagnostics.is_empty(), "{source}: {diagnostics:?}");
        assert!(back.contains("{}"), "{source} as {written}: {back}");
    }
    // A format without an ordinary group says it wrote one in line.
    for format in [UnicodeMath, Mtef] {
        let (_, back, diagnostics) = via(r"a{{}^{2}+}b", format);
        assert_eq!(back, r"a {}^{2}+ b");
        assert!(
            diagnostics.iter().any(|d| d.message.contains("group")),
            "{format:?}: {diagnostics:?}"
        );
    }
}

/// amsmath sets `\cdots` before a closing brace without the space of an
/// inner atom, so a LaTeX group ending with dots stays one. A list of
/// another format that ends with dots is no such group.
#[test]
fn a_group_ending_with_dots_stays_a_group() {
    use mathema::Format::{LaTeX, MathML, UnicodeMath};
    for (source, expected) in [
        (r"{{}\cdots}", r"{{}\cdots}"),
        (r"{x\cdots}", r"{x\cdots}"),
        (r"a{x+\cdots}b", r"a{x+ \cdots}b"),
        (r"\left({a\cdots}\right)", r"\left( {a\cdots} \right)"),
    ] {
        assert_eq!(mathema::convert(source, LaTeX, LaTeX).unwrap(), expected);
    }
    for (source, format, expected) in [
        (
            "<math><mrow><mi>x</mi><mo>⋯</mo></mrow></math>",
            MathML,
            r"x\cdots",
        ),
        (
            "<math><mrow><msub><mi>x</mi><mn>1</mn></msub><mo>+</mo><mo>⋯</mo></mrow></math>",
            MathML,
            r"x_{1}+ \cdots",
        ),
        (
            "<math><mfenced><mrow><mi>a</mi><mo>,</mo><mo>…</mo></mrow></mfenced></math>",
            MathML,
            r"\left( a,\ldots \right)",
        ),
        ("(a⋯)", UnicodeMath, r"\left( a\cdots \right)"),
        ("(1,2,…)", UnicodeMath, r"\left( 1,2,\ldots \right)"),
    ] {
        assert_eq!(
            mathema::convert(source, format, LaTeX).unwrap(),
            expected,
            "{source}"
        );
    }
}

fn arb_latex() -> impl Strategy<Value = String> {
    let leaf = prop::sample::select(vec![
        "a",
        "b",
        "1",
        "2",
        ".",
        "+",
        "=",
        "'",
        "_1",
        "^2",
        "{}",
        "{}_1",
        "{}^a",
        "{}_{}",
        r"\sum",
        r"\int ",
        r"\lim",
        r"\alpha ",
        r"\operatorname*{mod}",
        r"\bmod ",
        r"\big(",
        r"\Big\bmod ",
        r"\large ",
        r"\scriptstyle ",
        r"\text{t}",
        r"\text{u}",
        r"\,",
        r"\hline ",
        r"\middle|",
        r"\middle/",
        r"\middle.",
        r"\idotsint ",
        "-",
        r"\prime ",
        "x_1",
        "y'",
        r"\cdots ",
        r"\relax ",
        r"{\sum x}",
        r"\overset{a}{=}",
        r"\underset{a}{=}",
        r"\stackrel{a}{=}",
        r"\xrightarrow{a}",
        r"\sideset{_1}{}\sum ",
        r"\sideset{}{^2}\sum ",
        r"\sideset{}{}\sum ",
        r"{}^{\prime\prime}{\overset{\prime}{\underbrace{x}}}_-^{\prime}K",
        r"''\underbrace{x}'_-'",
        r"\underbrace{x}'_-'",
        r"\mathbf{\sideset{_1}{^2}\sum x}_-",
        r"{}^2\overbrace{x}^a_1",
        r"\mathop{x}",
        r"\mathinner{a}",
        r"\color{red}",
        // Signs of a class under scripts, bare and in braces.
        r"\lneq_a",
        r"{\lneq}_a",
        r"\perp'",
        r"{\perp}'",
        r"\uplus^2",
        r"{\uplus}^{\prime}",
        r"\coloneqq'",
        r"\coloncolonminus_1",
        r"\mathrel{⫷}_1",
        r"{\textbullet}",
        r"{{\leq_1}}",
        r"{{\leq_1}}_2",
        r"{\leq_1}",
        r"\textbullet ",
        r"\lneq ",
        r"\uplus ",
        "''",
        "_!",
        "!",
        ";",
        r"\bf ",
        r"\rm ",
        // Operators with empty scripts in groups, stacks on leading scripts
        // after an operator, scripted relations made operators by
        // `\sideset`, and an operator alone in a color switch.
        r"{\prod^{}}",
        r"{\int_{}}",
        r"^{}",
        r"_{}",
        r"\int\overbrace{_1x}",
        r"\sum\underbrace{_1a}",
        r"\overbrace{_1x}",
        r"\int\sideset{}{'}\lneq_1",
        r"\sideset{}{_1}\lneq ",
        r"\sum\circledast_1",
        r"\overset{1}{\color{red}\sum}",
        r"\underset{a}{\textcolor{red}{\prod_{}}}",
        r"\color{}\iint\relax{}_1",
        // Braced signs with scripts or primes as an operator's body, and
        // `\mathord` on stacks on leading scripts.
        r"\int{=}_{}",
        r"\sum{\neq}^{}",
        r"\int{>_a}'",
        r"{\in'}'",
        r"\mathord{\overset{a}{{}_1+}}_1",
        r"\mathord\stackrel{}{_1\textbullet}",
        // Ordinary atoms and leading scripts on atoms of leading scripts.
        r"\mathord{\mathbf{{}_1-}_1}",
        r"^2\textcolor{d}{\sideset{_2}{}\lneq}_!",
        r"\mathord{\mathbf{'<}_1}",
        r"\mathord{\overset{}{_1-}^2}",
        r"_1\mathbf\textcolor{d}{\sideset{_2}{}\lneq}'",
        r"\sum\mathbf\textcolor{a}{\sideset{_2}{}\lneq}'",
        r"\textcolor{d}{\sideset{_2}{}\lneq}",
        r"\mathord{\sideset{_2}{}\lneq}",
        r"\mathrel{\sideset{^2}{}-}",
        r"\mathord{=\in\color{}}",
        r"\mathrel{\approx\approx\color{}}",
        r"{\mathrel{+\color{}-}}",
        r"\textcolor{}{\to\equiv}",
        r"\mathord\textcolor{}{_1;}",
        r"\mathbin{\textcolor{}{^2\lneq}}",
    ])
    .prop_map(String::from);
    leaf.prop_recursive(4, 40, 5, |inner| {
        let list = prop::collection::vec(inner, 0..5).prop_map(|parts| parts.concat()).boxed();
        prop_oneof![
            4 => list.clone(),
            2 => list.clone().prop_map(|x| format!(r"\left({x}\right)")),
            1 => list.clone().prop_map(|x| format!("{{{x}}}")),
            1 => (list.clone(), list.clone()).prop_map(|(a, b)| format!(r"\left[{a}\middle|{b}\right.")),
            1 => list.clone().prop_map(|x| format!(r"\hat{{{x}}}")),
            1 => (list.clone(), list.clone()).prop_map(|(a, b)| format!(r"\frac{{{a}}}{{{b}}}")),
            1 => list.clone().prop_map(|x| format!("z_{{{x}}}")),
            1 => list.clone().prop_map(|x| format!(r"\textcolor{{red}}{{{x}}}")),
            1 => list.clone().prop_map(|x| format!(r"\mathbf{{{x}}}")),
            1 => (list.clone(), list.clone()).prop_map(|(a, b)| format!(r"{{{a}\atop {b}}}")),
            1 => (list.clone(), list.clone())
                .prop_map(|(a, b)| format!(r"\genfrac{{}}{{}}{{0pt}}{{}}{{{a}}}{{{b}}}")),
            1 => (prop::sample::select(vec!["", "c", "|c|", "cc"]), list)
                .prop_map(|(spec, x)| format!(r"\begin{{array}}{{{spec}}}{x}\end{{array}}")),
        ]
    })
}

/// The heap writer is as stable as the compact one, on the normalized
/// expression of any source. A source that does not read checks nothing, so
/// the run counts the sources each half checked and fails if too few were.
#[test]
fn heap_and_compact_are_stable() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    const CASES: u32 = 2048;
    let (normalized, converted) = (AtomicU32::new(0), AtomicU32::new(0));
    proptest!(ProptestConfig::with_cases(CASES), |(source in arb_latex())| {
        if let Some([heap, compact]) = normalized_latex(&source) {
            normalized.fetch_add(1, Relaxed);
            let [heap_again, _] = normalized_latex(&heap).expect("reads back");
            prop_assert_eq!(&heap_again, &heap, "heap: {}", source);
            let [_, compact_again] = normalized_latex(&compact).expect("reads back");
            prop_assert_eq!(&compact_again, &compact, "compact: {}", source);
        }
        if let Ok(once) = mathema::convert(&source, mathema::Format::LaTeX, mathema::Format::LaTeX) {
            converted.fetch_add(1, Relaxed);
            let twice = mathema::convert(&once, mathema::Format::LaTeX, mathema::Format::LaTeX);
            prop_assert_eq!(twice.ok(), Some(once), "convert: {}", source);
        }
    });
    let (normalized, converted) = (normalized.into_inner(), converted.into_inner());
    eprintln!("of {CASES} sources, {normalized} normalized and {converted} converted");
    for (checked, what) in [(normalized, "normalized"), (converted, "converted")] {
        // About 98% normalize and 91% convert.
        assert!(
            checked * 4 >= CASES * 3,
            "only {checked} of {CASES} sources {what}"
        );
    }
}

/// `\bbsum`, which no LaTeX or KaTeX command spells, is written `\mathop{⅀}` and
/// read back as the operator it is.
#[test]
fn an_operator_without_a_command_is_the_operator_again() {
    use mathema::Format::{LaTeX, MathML, Omml};
    for body in [
        "",
        "K",
        ")",
        "+",
        "-",
        "1",
        r"\degree",
        "`",
        "|",
        "{x}",
        r"{p~}",
        r"{\dot{i}m}",
        r"\gets",
        r"\sum x",
        r"\bbsum x",
        r"\mbox'\mbox9",
        "^2",
        r"^\prime K",
        "'",
        "_i",
        r"_i^n x",
        "{}_i",
        r"\limits_a b",
        r"\nolimits^a b",
        r"\frac12",
        r"\color{red}x",
        r"\middle'",
        "''2",
        "' '2",
    ] {
        for (before, after) in [
            ("", ""),
            ("'", ""),
            ("^n", ""),
            ("_1", "y"),
            ("x", "y"),
            ("{", "}_1"),
            (r"\frac{", "}{a}"),
            (r"\left(", r"\right)"),
            (r"x_{", "}"),
            (r"\mathrel{", "}"),
        ] {
            let of = |operator: &str| {
                let input = format!("{before}{operator} {body}{after}");
                mathema::from_latex(&input).ok()
            };
            let (Some(named), Some(read)) = (of(r"\sum"), of(r"\bbsum")) else {
                assert!(of(r"\sum").is_none() && of(r"\bbsum").is_none());
                continue;
            };
            let written = read.to_latex().unwrap();
            let again = mathema::from_latex(&written).unwrap();
            assert_eq!(
                again.to_latex().unwrap(),
                written,
                "{before}|{body}|{after}"
            );
            // Everywhere the same tree as of an operator that has a command.
            let shape = |read: &mathema::ConvertResult| format!("{:?}", read.expr());
            assert_eq!(
                shape(&again).replace('⅀', "∑"),
                shape(&mathema::from_latex(&named.to_latex().unwrap()).unwrap()).replace('⅀', "∑")
            );
        }
    }
    // Scripts and the operand are the operator's in other formats too.
    let mathml = mathema::convert(r"\mathop{⅀}_{i}^n x", LaTeX, MathML).unwrap();
    assert_eq!(
        mathml,
        mathema::convert(r"\bbsum_i^n x", LaTeX, MathML).unwrap()
    );
    let omml = mathema::convert(r"\mathop{⅀}_i^n x", LaTeX, Omml).unwrap();
    assert!(omml.contains("<m:nary>"), "{omml}");
    // Its operand is spelled like that of an operator with a command.
    for (input, expected) in [
        (r"\bbsum{\bbsum}\prime", r"\mathop{⅀} {\mathop{⅀}}\prime"),
        (r"\bbsum =\max", r"\mathop{⅀} =\max"),
        (r"\bbsum^b++", r"\mathop{⅀}^b ++"),
        // At the side of scripts it is a group, in amsmath's operator.
        (r"\sideset{}{^2}\bbsum x", r"{}\mathop{{\mathop{⅀}}^{2}}x"),
        (
            r"\sideset{}{^2}\mathop{⅀} x",
            r"{}\mathop{{\mathop{⅀}}^{2}}x",
        ),
        (
            r"\operatorname{\sideset{}{^2}\mathop{⅀}'}",
            r"\operatorname{{}\mathop{{\mathop{⅀}}^{2}}'}",
        ),
        (r"\mathop ⅀x", r"\mathop{⅀} x"),
        (r"\mathop{ ⅀ }x", r"\mathop{⅀} x"),
        // Content that is the glyph once normalized is an operator atom.
        (r"\mathop{{⅀}}x", r"\mathop{{⅀}}x"),
        (r"\mathop{⅀\relax}{g}", r"\mathop{{⅀}}g"),
        (r"\mathop{⅀\bf}x", r"\mathop{{⅀}}x"),
        (r"\mathop{⅀{}}x", r"\mathop{⅀{}}x"),
        (r"\mathop{\color{}⅀}x", r"\mathop{{⅀}}x"),
        (r"\mathop{\bbsum}x", r"\mathop{\mathop{⅀}}x"),
    ] {
        let written = mathema::convert(input, LaTeX, LaTeX).unwrap();
        assert_eq!(written, expected, "{input}");
        let again = mathema::convert(&written, LaTeX, LaTeX).unwrap();
        assert_eq!(again, written, "{input}");
    }
    // Another atom around the glyph is that atom.
    for atom in [r"\mathord{⅀}", r"\mathrel{⅀}", r"\mathop{⅀⅀}"] {
        let read = mathema::from_latex(&format!("{atom}x")).unwrap();
        assert!(
            matches!(read.expr().nodes[0], MathNode::MathAtom { .. }),
            "{atom}"
        );
    }
}

/// empheq sets math beside its display, and some of its commands are
/// delimiters as tall as it.
#[test]
fn empheq_sides_are_math() {
    let display = r"\begin{aligned} a & = b \end{aligned}";
    for (options, expected) in [
        (r"left=\empheqlbrace", r"\left\{ @ \right."),
        (
            r"left=\empheqbiglbrack,right=\empheqrvert",
            r"\left[ @ \right|",
        ),
        (
            r"left=\empheqlangle,right=\empheqbigrangle",
            r"\left\langle @ \right\rangle",
        ),
        (
            r"left=\empheqlfloor,right=\empheqrfloor",
            r"\left\lfloor @ \right\rfloor",
        ),
        (
            r"left=\empheqlceil,right=\empheqrbrack",
            r"\left\lceil @ \right]",
        ),
        (
            r"left=\empheqlparen,right=\empheqrparen",
            r"\left( @ \right)",
        ),
        (
            r"left=\empheqlVert,right=\empheqrVert",
            r"\left\| @ \right\|",
        ),
        (r"left=\empheqlvert", r"\left| @ \right."),
        // Other delimiters are math at their own size, as in pdfTeX.
        (r"left=\{", r"\{\left. @ \right."),
        (r"right=)", r"\left. @ \right.)"),
        (r"left=(", r"(\left. @ \right."),
        (r"left={(}", r"(\left. @ \right."),
        (r"left={{(}}", r"(\left. @ \right."),
        (r"left=.", r".\left. @ \right."),
        (r"left=\langle", r"\langle\left. @ \right."),
        (r"right={\rangle}", r"\left. @ \right.\rangle"),
        (r"left={|}", r"|\left. @ \right."),
        (r"left={\|}", r"\|\left. @ \right."),
        (r"left={/}", r"/\left. @ \right."),
        (r"left={\uparrow}", r"\uparrow \left. @ \right."),
        (r"left={\lfloor}", r"\lfloor\left. @ \right."),
        (r"right=\Uparrow", r"\left. @ \right.\Uparrow"),
        (r"left=\Rightarrow", r"\Rightarrow \left. @ \right."),
        (r"left={\int}", r"\int \left. @ \right."),
        (r"left=\sum", r"\sum \left. @ \right."),
        (r"left={{x=\empheqlbrace}}", r"{x=}\left\{ @ \right."),
        (r"left={ {x=\empheqlbrace} }", r"{x=}\left\{ @ \right."),
        // A group of the command alone is the command.
        (r"left={{\empheqlbrace}}", r"\left\{ @ \right."),
        (r"left={\empheqlbrace}x", r"\left\{ x@ \right."),
        (
            r"right={{\empheqrbrace}\quad z}",
            r"\left. @ \right\}\quad z",
        ),
        ("left=", r"\left. @ \right."),
        // keyval takes off the braces around a whole value.
        (r"left={\empheqlbrace}", r"\left\{ @ \right."),
        (r"left={x=\empheqlbrace}", r"{x=}\left\{ @ \right."),
        (r"left={f(x)=\empheqbiglbrace}", r"{f(x)=}\left\{ @ \right."),
        (r"right={\empheqrbrace\quad z}", r"\left. @ \right\}\quad z"),
        (r"left={f(x)=}\empheqlbrace", r"{f(x)=}\left\{ @ \right."),
        (r"left={\{\empheqlbrace}", r"\{\left\{ @ \right."),
        (r"right=\empheqrceil z", r"\left. @ \right\rceil z"),
        // The delimiter next to the display, and what is inside of it.
        (r"left=\empheqlbrace\,", r"\left\{ \,@ \right."),
        (r"left=\empheqlbrace x", r"\left\{ x@ \right."),
        (r"right=x\empheqrbrace y", r"\left. @x \right\}y"),
        (
            r"right=\empheqrbrace\empheqrbrack",
            r"\left. @ \right\}\mathord{\text{$\backslash$empheqrbrack}}",
        ),
        (
            r"left=\empheqlbrace\empheqlbrack",
            r"\mathord{\text{$\backslash$empheqlbrace}}\left[ @ \right.",
        ),
        (
            r"left={x\empheqlbrace}y",
            r"x\mathord{\text{$\backslash$empheqlbrace}}y\left. @ \right.",
        ),
        (
            r"right=x\empheqfoo",
            r"\left. @ \right.x\mathord{\text{$\backslash$empheqfoo}}",
        ),
        // Math of its own, declarations too.
        (r"left={a\over b}", r"\frac{a}{b}\left. @ \right."),
        (r"left=a\over b", r"\frac{a}{b}\left. @ \right."),
        (r"left=\uppi", r"\mathrm{\pi}\left. @ \right."),
        (r"left=\Large x", r"{\Large x}\left. @ \right."),
        (
            r"right=\empheqrbrace\displaystyle x",
            r"\left. @ \right\}{\displaystyle x}",
        ),
        ("left=3.", r"3 .\left. @ \right."),
        ("right=‖w", r"\left. @ \right.{\lVert w}"),
        ("left=:w", r"{: w}\left. @ \right."),
    ] {
        let input = format!(r"\begin{{empheq}}[{options}]{{align}}a&=b\end{{empheq}}");
        let written = mathema::from_latex(&input).unwrap().to_latex().unwrap();
        assert_eq!(written, expected.replace('@', display), "{options}");
        let again = mathema::from_latex(&written).unwrap().to_latex().unwrap();
        assert_eq!(again, written, "{options}");
    }
    // A symbol is no fence, braced or not.
    for symbol in [
        "=",
        r"\Rightarrow",
        r"\to",
        "+",
        "-",
        ":",
        r"\int",
        r"\sum",
        ",",
        ";",
        "!",
        "?",
        "a",
        "1",
        r"\alpha",
        r"\infty",
        r"\leq",
        r"\times",
        r"\cdot",
        r"\prime",
        r"\neq",
        r"\colon",
        r"\ldots",
        r"\forall",
        "*",
        "<",
        ">",
        r"\hbar",
        r"\ell",
        r"\partial",
        r"\bbsum",
        r"\coloneq",
        r"\lim",
        r"\sin",
        "'",
        "⅀",
        "é",
        "‰",
        r"\%",
        r"\&",
        r"\_",
        r"\#",
    ] {
        for side in [
            format!("left={symbol}"),
            format!("left={{{symbol}}}"),
            format!("right={{{symbol}}}"),
        ] {
            let input = format!(r"\begin{{empheq}}[{side}]{{align}}a\end{{empheq}}");
            let written = mathema::from_latex(&input).unwrap().to_latex().unwrap();
            assert!(
                written.contains(r"\left. \begin") && written.contains(r"\end{aligned} \right."),
                "{side}: {written}"
            );
            let again = mathema::from_latex(&written).unwrap().to_latex().unwrap();
            assert_eq!(again, written, "{side}");
        }
    }
    // A `\middle` there is not the enclosing fence's, one after it is.
    let written = |input: &str| mathema::from_latex(input).unwrap().to_latex().unwrap();
    let alone = r"\begin{empheq}[left=x\middle|y]{align}a\end{empheq}";
    let fenced = written(&format!(r"\left({alone}\middle|z\right)"));
    assert!(fenced.contains(&written(alone)), "{fenced}");
    assert!(fenced.contains(r"\middle| z"), "{fenced}");
    let fenced = written(&format!(r"\left({alone}{{z\middle|w}}\right)"));
    assert!(fenced.contains(r"{z\middle|w}"), "{fenced}");
    // What is no math is an error, or dropped with a warning when lenient.
    let lenient = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
    for side in [
        "left=‖}",
        r"left=\frac{a}",
        "right=a&b",
        r"left=\empheqlbrace&",
    ] {
        let input = format!(r"\begin{{empheq}}[{side}]{{align}}a\end{{empheq}}");
        assert!(mathema::from_latex(&input).is_err(), "{side}");
        let read = mathema::from_latex_with(&input, &lenient).unwrap();
        assert!(
            read.diagnostics()
                .iter()
                .any(|d| d.message.contains("was dropped")),
            "{side}: {:?}",
            read.diagnostics()
        );
    }
    let unbalanced = r"\begin{empheq}[left={a}{b}}]{align}c\end{empheq}";
    let read = mathema::from_latex_with(unbalanced, &lenient).unwrap();
    assert!(read.to_latex().unwrap().starts_with(r"ab\left."));
    for declaration in [r"\Large", r"\displaystyle"] {
        let input = format!(r"\begin{{empheq}}[left={declaration}]{{align}}a\end{{empheq}}");
        let written = written(&input);
        let group = format!("{{{declaration} }}");
        assert!(
            written.matches(declaration).count() == written.matches(&group).count(),
            "{written}"
        );
    }
    let deep = format!(
        r"\begin{{empheq}}[left={}x{}]{{align}}a\end{{empheq}}",
        "{".repeat(400),
        "}".repeat(400)
    );
    for config in [mathema::Config::default(), lenient] {
        assert!(matches!(
            mathema::from_latex_with(&deep, &config),
            Err(mathema::Error::LimitExceeded {
                kind: mathema::LimitKind::Depth,
                limit: mathema::ast::MAX_AST_DEPTH,
                ..
            })
        ));
    }
}

/// A compound symbol is no delimiter.
#[test]
fn compound_symbols_are_null_delimiters() {
    for command in [r"\coloneq", r"\colonapprox", r"\eqcolon", r"\simcolon"] {
        for input in [
            format!(r"\genfrac{command}){{}}{{}}{{a}}{{b}}"),
            format!(r"\genfrac({command}{{}}{{}}{{a}}{{b}}"),
        ] {
            let read = mathema::from_latex(&input).unwrap();
            assert!(
                read.diagnostics()
                    .iter()
                    .any(|d| d.message.contains("is not a delimiter")),
                "{input}"
            );
            let written = read.to_latex().unwrap();
            assert!(
                written == r"\genfrac{.}{)}{}{}{a}{b}" || written == r"\genfrac{(}{.}{}{}{a}{b}",
                "{written}"
            );
            assert_eq!(
                mathema::from_latex(&written).unwrap().to_latex().unwrap(),
                written
            );
        }
    }
}

/// A word with scripts before it is read back as letters, the scripts on the
/// first: it is written so (the fuzz input reached it through `\va`, a macro
/// name the preprocessor never expanded after an unterminated `\verb`).
#[test]
fn leading_scripts_of_a_word_are_on_its_first_letter() {
    use mathema::Format::{LaTeX, MathML};
    for (input, format, expected) in [
        (
            "<math><mmultiscripts><mi>va</mi><mprescripts/><none/><mo>′</mo></mmultiscripts></math>",
            MathML,
            r"{{}^{\prime}v}a",
        ),
        (
            "<math><mmultiscripts><mi>αβ</mi><mprescripts/><mi>i</mi><none/></mmultiscripts></math>",
            MathML,
            r"{{}_{i}\alpha}\beta",
        ),
        (
            "\\text{\\verb\u{1}}$'\\va",
            LaTeX,
            r"\texttt{} {{}^{\prime}v}a",
        ),
    ] {
        let written = mathema::convert(input, format, LaTeX).unwrap();
        assert_eq!(written, expected, "{input}");
        assert_eq!(mathema::convert(&written, LaTeX, LaTeX).unwrap(), written);
    }
}

/// Whether a group opens is decided on what its neighbours are once scripts
/// without a base have settled, past the empty groups that go, and a font
/// command's lone group opens: each output reads back as itself.
#[test]
fn kept_groups_are_written_as_a_fixed_point() {
    for source in [
        r"\left({\lim\sum}{}_1{\middle|a}\right)",
        r"\rm{*\\ x}",
        r"z{aZ+}$$?",
        r"{}^a{V+c}",
        // The script two atoms before the group joins the `-` it leads.
        r"r-'_2'-\color{})r{}",
        // `{-:}` opens once `{)d}` has.
        r"{-:}{)d}",
        // A color is written as one atom (`\mathord{\{}` where its color is
        // dropped), so the group is decided on it as written.
        r"*{r\color{}\{}",
        r"*{r\textcolor{}{\{}}",
        r"a{r\color{red}(}+",
        r"={+\textcolor{red}{}\langle}x",
        r"*{r\large\{}",
        // A leading script's base written `\mathord{…}` needs no space from
        // `\int`, and has none read back.
        r"_\int\color{}l)",
        r"{}_\sum\color{}x)",
        // A fence body ending in a color ends in an ordinary atom.
        r"\left({+\color{}x}\right)",
        r"\left({=\color{}x}\right)",
        r"\left({(\color{}x}\right)",
        r"\left({a+{\color{}x}}\right)",
    ] {
        use mathema::{Format, convert};
        let first = convert_latex(source).unwrap();
        let second = convert(&first, Format::LaTeX, Format::LaTeX).unwrap();
        assert_eq!(second, first, "{source}");
    }
}

/// The path `fuzz_latex_roundtrip` takes, which keeps colors `convert` drops
/// first: strict parse, normalize, write, twice over.
#[test]
fn kept_groups_are_written_as_a_fixed_point_with_colors() {
    use mathema::ast::normalize::normalize_compact_expr;
    use mathema::reader::Reader;
    use mathema::reader::latex::LatexReader;
    let write = |source: &str| {
        let config = Config::default();
        let mut parsed = LatexReader::parse_compact(source, &config).unwrap();
        normalize_compact_expr(&mut parsed.expr).unwrap();
        LatexWriter::write_compact(&parsed.expr, &config).unwrap()
    };
    for source in [
        // A color is one ordinary atom where a group's opening is decided,
        r"*{r\color{}\{}",
        // a leading script's base written `\mathord{…}` needs no space,
        r"_\int\color{}l)",
        // and a fence body ending in a color ends in an ordinary atom.
        r"\left({+\color{}x}\right)",
        r"\left({=\color{}x}\right)",
        r"\left({(\color{}x}\right)",
        r"\left({a+{\color{}x}}\right)",
    ] {
        let first = write(source);
        assert_eq!(write(&first), first, "{source}");
    }
}

/// The time this thread has run, without the time it waited for a processor:
/// other work on the machine made a test of the clock fail. The clock where the
/// system does not tell.
fn thread_time() -> std::time::Duration {
    static START: std::sync::LazyLock<std::time::Instant> =
        std::sync::LazyLock::new(std::time::Instant::now);
    std::fs::read_to_string("/proc/thread-self/schedstat")
        .ok()
        .and_then(|stat| stat.split(' ').next()?.parse().ok())
        .map_or_else(|| START.elapsed(), std::time::Duration::from_nanos)
}

/// A group that opens lets the kept groups near it be decided again: over a
/// long run of groups that open or stay, in turn or in a chain, that stays
/// linear.
#[test]
fn deciding_runs_of_groups_is_linear() {
    use mathema::Format::{LaTeX, MathML};
    for unit in [r"{-:}{)d}", r"{a+}{-:}", r"{-:}{+}{)d}{}", r"{-:}"] {
        for to in [LaTeX, MathML] {
            let time = |n: usize| {
                // A chain: the last group opens first.
                let source = format!(r"{}{{)d}}", unit.repeat(n));
                // The least of a few runs: what else runs only adds to it.
                (0..3)
                    .map(|_| {
                        let start = thread_time();
                        mathema::convert(&source, LaTeX, to).unwrap();
                        thread_time() - start
                    })
                    .min()
                    .unwrap()
            };
            let (small, large) = (time(500), time(2_000));
            assert!(
                large < 8 * small + std::time::Duration::from_millis(50),
                "{unit} {to:?}: {small:?} {large:?}"
            );
        }
    }
}

/// Parse, normalize and write with the compact API, as `fuzz_latex_roundtrip`
/// does (`convert` drops colours first).
fn raw_latex(input: &str) -> String {
    use mathema::ast::normalize::normalize_compact_expr;
    use mathema::reader::Reader;
    use mathema::reader::latex::LatexReader;
    let config = Config::default();
    let mut read = LatexReader::parse_compact(input, &config).unwrap();
    normalize_compact_expr(&mut read.expr).unwrap();
    LatexWriter::write_compact(&read.expr, &config).unwrap()
}

#[test]
fn a_punctuation_full_stop_after_a_digit_stays_punctuation() {
    // Found by fuzzing (`\ang{464.{464\ldotp}}`): `\ldotp` after a digit was
    // written as an ordinary ` .`, so a group around it no longer held a
    // punctuation atom and was dropped on the next read.
    for (input, expected) in [
        (r"4\ldotp", r"4\ldotp"),
        (r"4\ldotp 5", r"4\ldotp5"),
        (r"x{4\ldotp}", r"x{4\ldotp}"),
        (r"\ang{4{4\ldotp}}", r"4{4\ldotp}\degree"),
        (r"4.5", "4.5"),
        (r"4{.}", "4 ."),
    ] {
        let first = raw_latex(input);
        assert_eq!(first, expected, "{input}");
        assert_eq!(raw_latex(&first), first, "{input} is not stable");
        let converted =
            mathema::convert(input, mathema::Format::LaTeX, mathema::Format::LaTeX).unwrap();
        assert_eq!(converted, first, "{input}");
    }
    let read = mathema::from_latex(r"4\ldotp").unwrap();
    let reread = mathema::from_latex(&read.to_latex().unwrap()).unwrap();
    assert_eq!(reread.expr(), read.expr());
}

#[test]
fn a_combining_mark_after_a_brace_in_math_in_text_reads_back() {
    // The end of math in text (`\colorbox{red}{$…$}`) was found with a mark
    // joined to the brace before it, as KaTeX's lexer joins it, while the
    // math list itself reads the brace as one (as TeX does): the braces did
    // not pair, and the nested `\not` did not read back (Strict).
    use mathema::reader::Reader;
    for (input, expected) in [
        (
            r"\colorbox{red}{$a\mathbin{\not{\colorbox{red}{$a\mathbin{\not{x}}b$}}}b$}",
            "\\colorbox{red}{$a\\mathbin{\u{338}\\colorbox{red}{$a\\mathbin{\u{338}x} b$}} b$}",
        ),
        (
            r"\colorbox{red}{$a\colorbox{red}{$\mathbin{\not x}$}$}",
            "\\colorbox{red}{$a\\colorbox{red}{$\\mathbin{\u{338}x}$}$}",
        ),
        (
            r"\colorbox{red}{$\colorbox{red}{$\mathrm{a}\not x$}$}",
            "\\colorbox{red}{$\\colorbox{red}{$\\mathrm{a}\u{338}x$}$}",
        ),
        (
            r"\not{\colorbox{red}{$\not{\colorbox{red}{$\not x$}}$}}",
            "\u{338}\\colorbox{red}{$\u{338}\\colorbox{red}{$\u{338}x$}$}",
        ),
    ] {
        let first = raw_latex(input);
        assert_eq!(first, expected, "{input}");
        let strict = Config::default();
        assert_eq!(strict.strictness, Strictness::Strict);
        assert!(
            mathema::reader::latex::LatexReader::parse_compact(&first, &strict).is_ok(),
            "{first} does not read back"
        );
        assert_eq!(raw_latex(&first), first, "{input} is not stable");
        let read = mathema::from_latex(input).unwrap();
        let reread = mathema::from_latex(&first).unwrap();
        assert_eq!(reread.expr(), read.expr(), "{input}");
    }
    // A mark after the math shift is a character of the math too.
    assert_eq!(
        mathema::from_latex("\\text{$\u{338}x$}").unwrap().expr(),
        mathema::from_latex(r"\text{$\not x$}").unwrap().expr()
    );
}

#[test]
fn nested_negated_boxes_read_back_in_linear_time() {
    // The math of each box failed to end where the mark joined the brace,
    // and was read again as text, at every level: twice the work per box
    // (about 1 GB and 5 s for 20 boxes in a release build).
    let mut input = String::from("x");
    for _ in 0..20 {
        input = format!(r"\colorbox{{red}}{{$\cfrac{{\not{{{input}}}}}{{1}}$}}");
    }
    let start = std::time::Instant::now();
    let first = raw_latex(&input);
    assert_eq!(raw_latex(&first), first);
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

#[test]
fn a_group_of_an_operator_and_its_scripted_empty_body_is_not_braced() {
    // Found by `heap_and_compact_are_stable`: an operator with an empty body
    // and a script on an empty base were written together as the operator
    // with that script as its body. The empty group is the operator's body,
    // an ordinary atom as in TeX, and the group around them one too.
    for (source, expected) in [
        (r"{\sum{}{}_1}{}_1", r"{\sum{}{}_{1}}{}_{1}"),
        (r"{\sum{}{}^1}{}^1", r"{\sum{}{}^{1}}{}^{1}"),
        (r"{\int{}{}^2}{}_1", r"{\int{}{}^{2}}{}_{1}"),
        (r"{\int{}{}_1^2}{}_1", r"{\int{}{}_{1}^{2}}{}_{1}"),
        (r"{\prod{}{}_1}x", r"{\prod{}{}_{1}}x"),
        (r"{\prod{}{}^1}{}^2", r"{\prod{}{}^{1}}{}^{2}"),
        (r"a{\sum{}{}_1}\int", r"a{\sum{}{}_{1}}\int"),
        (r"{\lim{}{}_1}{}^1", r"{\lim{}{}_{1}}{}^{1}"),
        (r"{\sum{}{}_1}^2", r"{\sum{}{}_{1}}^{2}"),
    ] {
        let [heap, compact] = normalized_latex(source).unwrap();
        assert_eq!(heap, expected, "{source}");
        assert_eq!(compact, expected, "{source}");
        assert_eq!(
            normalized_latex(&heap).unwrap(),
            [heap.clone(), heap.clone()],
            "{source}"
        );
        let first = raw_latex(source);
        assert_eq!(first, expected, "{source}");
        assert_eq!(raw_latex(&first), first, "{source}");
    }
}
