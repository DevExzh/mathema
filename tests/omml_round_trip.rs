//! OMML → AST → OMML round trips for Word and PowerPoint equations, plus a
//! structural check of the writer output against the content models of the
//! OMML schema (ECMA-376 Part 1, Annex A, `shared-math.xsd`).

use mathema::ast::{MathNode, TextStyle};
use mathema::reader::Reader;
use mathema::reader::omml::OmmlReader;
use mathema::writer::omml::OmmlWriter;
use mathema::{
    Config, OmmlAtomBoxes, OmmlJustification, OmmlOptions, OmmlRunProperties, from_latex, from_omml,
};

#[path = "support/omml_schema.rs"]
mod omml_schema;
use omml_schema::{check_schema, dialects};

#[test]
fn leading_decimal_is_one_number() {
    let omml = from_latex("0.25+.008").unwrap().to_omml().unwrap();
    assert!(omml.contains("<m:t>0.25</m:t>"));
    assert!(omml.contains("<m:t>.008</m:t>"));
    let back = from_omml(&omml).unwrap();
    assert_eq!(back.to_latex().unwrap(), "0.25+ .008");
    assert_eq!(back.to_omml().unwrap(), omml);
    let bold = from_latex(r"\mathbf{.5}").unwrap().to_omml().unwrap();
    assert_eq!(
        from_omml(&bold).unwrap().to_latex().unwrap(),
        r"\mathbf{.5}"
    );
}

/// Issue #29: Word shows an empty `m:box` as a placeholder and sets no space
/// around an operator in one, so the dialects written for Office have none for
/// a TeX atom class.
#[test]
fn office_dialects_write_no_box_for_an_atom_class() {
    let word = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    let drawing = OmmlOptions::default().with_run_properties(OmmlRunProperties::DrawingMl);
    let omit = OmmlOptions::default().with_atom_boxes(OmmlAtomBoxes::Omit);
    let keep = word.with_atom_boxes(OmmlAtomBoxes::Keep);
    for latex in [
        "{}+x",
        r"\ce{2H2 + O2 -> 2H2O}",
        r"x \mod a",
        r"a={\textstyle\sum_i} x_i",
        "a{+}b",
        "1{,}000",
        r"\dag",
        r"\mathop{x}",
        r"\sum{}+x",
        r"a{{}^{2}+}b",
        r"{=\sum_i }x",
        r"\sqrt{-\sum }",
    ] {
        let parsed = from_latex(latex).unwrap();
        for options in [&word, &drawing, &omit] {
            let (omml, diagnostics) = parsed.to_omml_with_options(options).unwrap();
            assert!(!omml.contains("<m:box>"), "{latex}: {omml}");
            check_schema(&omml);
            // These leave out empty atoms only.
            // Those for Office keep the comma and the plus, as normal text.
            let kept = ["1{,}000", "a{+}b"].contains(&latex) && !std::ptr::eq(options, &omit);
            let noted = !kept && !["{}+x", r"\ce{2H2 + O2 -> 2H2O}"].contains(&latex);
            let notes = diagnostics
                .iter()
                .filter(|d| d.message.contains("m:box"))
                .inspect(|d| assert_eq!(d.kind, mathema::DiagnosticKind::Info))
                .count();
            assert_eq!(notes, usize::from(noted), "{latex}: {diagnostics:?}");
            from_omml(&omml).unwrap();
        }
        assert!(parsed.to_omml().unwrap().contains("<m:box>"), "{latex}");
        let (omml, _) = parsed.to_omml_with_options(&keep).unwrap();
        assert!(omml.contains("<m:box>"), "{latex}");
    }
    // An atom class left out is noted; an empty `{}` loses nothing to see.
    let notes = |latex: &str| {
        let parsed = from_latex(latex).unwrap();
        parsed.to_omml_with_options(&omit).unwrap().1.len()
    };
    assert_eq!((notes("a{+}b"), notes("{}+x"), notes("x")), (1, 0, 0));
    // An empty function name needs its box in any dialect.
    let parsed = from_latex("a{}\u{2061}x").unwrap();
    let (omml, _) = parsed.to_omml_with_options(&omit).unwrap();
    check_schema(&omml);
    assert_eq!(
        from_omml(&omml).unwrap().to_omml().unwrap(),
        parsed.to_omml().unwrap()
    );
}

/// A fill that the user has colored or made bold still fills nothing.
#[test]
fn a_restyled_fill_is_an_empty_argument() {
    for run in [
        r#"<m:r><w:rPr><w:color w:val="FF0000"/></w:rPr><m:t>@</m:t></m:r>"#,
        r#"<m:r><m:rPr><m:sty m:val="bi"/></m:rPr><m:t>@</m:t></m:r>"#,
        r"<m:r><m:rPr><m:nor/></m:rPr><m:t>@</m:t></m:r>",
    ] {
        let omml = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><m:f><m:num>{}</m:num><m:den><m:r><m:t>2</m:t></m:r></m:den></m:f></m:oMath>"#,
            run.replace('@', "\u{200B}")
        );
        let latex = from_omml(&omml).unwrap().to_latex().unwrap();
        assert_eq!(latex, r"\frac{}{2}", "{omml}");
    }
}

/// Losses of the output without boxes are reported by any dialect.
#[test]
fn omitting_boxes_reports_what_it_drops() {
    let omit = OmmlOptions::default().with_atom_boxes(OmmlAtomBoxes::Omit);
    let parsed = from_latex(r"\textcolor{red}{a}x^{{}}").unwrap();
    let (_, diagnostics) = parsed.to_omml_with_options(&omit).unwrap();
    let count = |part: &str| {
        diagnostics
            .iter()
            .filter(|d| d.message.contains(part))
            .count()
    };
    assert_eq!(
        (count("empty script"), count("color")),
        (1, 1),
        "{diagnostics:?}"
    );
}

/// Word draws a dotted box in an argument that holds nothing.
#[test]
fn office_dialects_leave_no_argument_empty() {
    let word = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    for (latex, back) in [
        (r"\sum_i", r"\sum_i"),
        (r"\int", r"\int"),
        (r"\frac{}{2}", r"\frac{}{2}"),
        (r"\sqrt{}", r"\sqrt{}"),
        (r"{}^2x", r"{}^{2}x"),
        (r"\left(\right)", r"\left(\right)"),
        (
            r"\begin{array}{cc}a&\\&b\end{array}",
            r"\begin{array}{cc}a&\\&b\end{array}",
        ),
    ] {
        let parsed = from_latex(latex).unwrap();
        let (omml, _) = parsed.to_omml_with_options(&word).unwrap();
        check_schema(&omml);
        for tag in ["e", "num", "den", "lim"] {
            assert!(!omml.contains(&format!("<m:{tag}></m:{tag}>")), "{omml}");
        }
        assert!(omml.contains("<m:t>\u{200B}</m:t>"), "{omml}");
        let read = from_omml(&omml).unwrap().to_latex().unwrap();
        assert_eq!(
            from_latex(&read).unwrap().to_mathml().unwrap(),
            from_latex(back).unwrap().to_mathml().unwrap(),
            "{omml}: {read}"
        );
        assert!(!parsed.to_omml().unwrap().contains('\u{200B}'), "{latex}");
    }
    // A limit the operator does not have holds U+200B, which reads back as
    // none: Word for Windows 2019 sets the body of an operator with a hidden
    // limit apart from it (#30).
    let parsed = from_latex(r"\int x").unwrap();
    let (omml, _) = parsed.to_omml_with_options(&word).unwrap();
    assert!(!omml.contains("Hide"), "{omml}");
    assert!(
        omml.contains("<m:sub><m:r><m:t>\u{200B}</m:t></m:r></m:sub>"),
        "{omml}"
    );
    let read = from_omml(&omml).unwrap();
    assert_eq!(
        read.to_latex().unwrap(),
        parsed.to_latex().unwrap(),
        "{omml}"
    );
    assert!(parsed.to_omml().unwrap().contains("m:subHide"));
}

#[test]
fn bmod_has_its_spaces_and_reads_back() {
    for (latex, back) in [
        (r"a\bmod b", r"a\bmod b"),
        (r"x_{a\bmod b}", r"x_{a\bmod b}"),
        (r"a\;\operatorname{mod}\;b", r"a\;\operatorname{mod}\;b"),
        (r"\mathbf{\bmod}", r"\mathbf{\bmod}"),
        (r"\mathit{\bmod}", r"\mathit{\bmod}"),
        (r"\mathsf{\bmod}", r"\mathsf{\bmod}"),
        (r"\boldsymbol{\bmod}", r"\boldsymbol{\bmod}"),
    ] {
        let omml = from_latex(latex).unwrap().to_omml().unwrap();
        assert_eq!(
            from_omml(&omml).unwrap().to_latex().unwrap(),
            back,
            "{omml}"
        );
        assert_eq!(
            omml.contains("<m:t>\u{2005}mod\u{2005}</m:t>"),
            latex.contains("bmod")
        );
    }
}

#[test]
fn group_characters_keep_their_wide_brackets() {
    for (chr, pos, latex) in [
        ("⎴", "top", r"\overbracket{x}"),
        ("⎵", "bot", r"\underbracket{x}"),
    ] {
        // The base of a character over it stays on the line (#30).
        let align = match pos {
            "top" => r#"<m:vertJc m:val="bot"/>"#,
            _ => "",
        };
        let input = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:groupChr><m:groupChrPr><m:chr m:val="{chr}"/><m:pos m:val="{pos}"/>{align}</m:groupChrPr><m:e><m:r><m:t>x</m:t></m:r></m:e></m:groupChr></m:oMath>"#
        );
        let parsed = from_omml(&input).unwrap();
        assert_eq!(parsed.to_latex().unwrap(), latex);
        assert_eq!(parsed.to_omml().unwrap(), input);
    }
}

/// A line segment and a mark used as a limit are no brackets: they are
/// written as limits, which the reader keeps apart from Word's group
/// brackets.
#[test]
fn line_segments_and_limits_do_not_become_brackets() {
    for (latex, tag, back, lost) in [
        (
            r"\underlinesegment{x}",
            "<m:limLow>",
            r"\underlinesegment{x}",
            true,
        ),
        (
            r"\underset{⎵}{x}",
            "<m:limLow>",
            r"\underlinesegment{x}",
            true,
        ),
        (
            r"\mathop{a+b}\limits^⎴",
            "<m:limUpp>",
            r"\mathop{a+ b}\limits^{⎴}",
            false,
        ),
        (
            r"\mathop{a+b}\limits_⎵",
            "<m:limLow>",
            r"\mathop{a+ b}\limits_{⎵}",
            false,
        ),
    ] {
        let (omml, diagnostics) = from_latex(latex)
            .unwrap()
            .to_omml_with_diagnostics()
            .unwrap();
        check_schema(&omml);
        assert!(omml.contains(tag), "{latex}: {omml}");
        assert!(!omml.contains("m:groupChr"), "{latex}: {omml}");
        // An accent below is reported: it is read back as a mark under x.
        assert_eq!(!diagnostics.is_empty(), lost, "{latex}: {diagnostics:?}");
        let parsed = from_omml(&omml).unwrap();
        assert_eq!(parsed.to_latex().unwrap(), back, "{latex}: {omml}");
        assert_eq!(parsed.to_omml().unwrap(), omml);
    }
    // `\overlinesegment` stays an accent.
    let omml = from_latex(r"\overlinesegment{x}")
        .unwrap()
        .to_omml()
        .unwrap();
    assert!(omml.contains("<m:acc>"), "{omml}");
    assert_eq!(
        from_omml(&omml).unwrap().to_latex().unwrap(),
        r"\overlinesegment{x}"
    );
}

#[test]
fn host_math_run_bold_and_italic_overrides_survive_reading() {
    let source = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
        <m:r><w:rPr><w:b/></w:rPr><m:t>x</m:t></m:r>
        <m:r><w:rPr><w:i w:val="0"/></w:rPr><m:t>y</m:t></m:r>
        <m:r><m:rPr><m:scr m:val="sans-serif"/></m:rPr><w:rPr><w:b/></w:rPr><m:t>z</m:t></m:r>
        <m:r><a:rPr b="1" i="0"/><m:t>q</m:t></m:r>
        <m:r><w:rPr><w:b/></w:rPr><m:t>2</m:t></m:r>
        <m:r><m:rPr><m:sty m:val="bi"/></m:rPr><w:rPr><w:i w:val="0"/></w:rPr><m:t>3</m:t></m:r>
    </m:oMath>"#;
    let nodes = mathema::from_omml(source).unwrap().expr().into_nodes();
    assert_eq!(
        nodes,
        [
            MathNode::Styled(
                TextStyle::BoldItalic,
                vec![MathNode::Identifier("x".into())]
            ),
            MathNode::Styled(TextStyle::Normal, vec![MathNode::Identifier("y".into())]),
            MathNode::Styled(
                TextStyle::SansSerifBold,
                vec![MathNode::Identifier("z".into())]
            ),
            MathNode::Styled(TextStyle::Bold, vec![MathNode::Identifier("q".into())]),
            MathNode::Styled(TextStyle::Bold, vec![MathNode::Number("2".into())]),
            MathNode::Styled(TextStyle::Bold, vec![MathNode::Number("3".into())]),
        ]
    );
}

#[test]
fn native_fixed_limits_stay_fixed_across_all_host_dialects() {
    let source = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:limLow><m:e><m:r><m:t>lim</m:t></m:r></m:e><m:lim><m:r><m:t>x</m:t></m:r></m:lim></m:limLow></m:oMath>"#;
    for options in dialects() {
        let parsed = from_omml(source).unwrap();
        let parsed_nodes = parsed.expr().into_nodes();
        assert!(matches!(
            parsed_nodes.as_slice(),
            [MathNode::Subscript {
                base,
                ..
            }] if matches!(base.as_ref(), MathNode::Operator(attr) if attr.limit_style == mathema::ast::LimitStyle::AboveBelow)
        ));
        let mathml = parsed.to_mathml().unwrap();
        assert!(
            mathml.contains(
                r#"<munder><mo movablelimits="false" lspace="0.1667em" rspace="0.1667em">lim</mo>"#
            ),
            "{mathml}"
        );
        let (written, diagnostics) = parsed.to_omml_with_options(&options).unwrap();
        assert!(written.contains("<m:limLow>"), "{written}");
        assert!(
            diagnostics.is_empty(),
            "native named limit is representable: {diagnostics:?}"
        );
        let back = from_omml(&written).unwrap();
        assert!(matches!(
            back.expr().nodes.as_slice(),
            [MathNode::Subscript {
                base,
                ..
            }] if matches!(base.as_ref(), MathNode::Operator(attr) if attr.limit_style == mathema::ast::LimitStyle::AboveBelow)
        ));
    }
}

#[test]
fn native_max_limit_stays_fixed_across_all_host_dialects() {
    let source = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:limLow><m:e><m:r><m:t>max</m:t></m:r></m:e><m:lim><m:r><m:t>x</m:t></m:r></m:lim></m:limLow></m:oMath>"#;
    for options in dialects() {
        let parsed = from_omml(source).unwrap();
        let mathml = parsed.to_mathml().unwrap();
        assert!(
            mathml.contains(
                r#"<munder><mo movablelimits="false" lspace="0.1667em" rspace="0.1667em">max</mo>"#
            ),
            "{mathml}"
        );
        let (written, diagnostics) = parsed.to_omml_with_options(&options).unwrap();
        assert!(written.contains("<m:limLow>"), "{written}");
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert!(
            from_omml(&written)
                .unwrap()
                .to_mathml()
                .unwrap()
                .contains("movablelimits=\"false\"")
        );
    }
}

#[test]
fn native_side_limit_stays_side_limit() {
    let source = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:sSub><m:e><m:r><m:t>lim</m:t></m:r></m:e><m:sub><m:r><m:t>x</m:t></m:r></m:sub></m:sSub></m:oMath>"#;
    for options in dialects() {
        let parsed = from_omml(source).unwrap();
        assert!(
            parsed
                .to_mathml()
                .unwrap()
                .contains(r#"<msub><mo lspace="0.1667em" rspace="0.1667em">lim</mo>"#)
        );
        let (written, diagnostics) = parsed.to_omml_with_options(&options).unwrap();
        assert!(written.contains("<m:sSub>"), "{written}");
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert!(
            from_omml(&written)
                .unwrap()
                .to_mathml()
                .unwrap()
                .contains(r#"<msub><mo lspace="0.1667em" rspace="0.1667em">lim</mo>"#)
        );
    }
}

/// A subscript on an empty base after a function name is drawn beside that
/// empty base, as in TeX (`\lim{}_x`): no limit of the name.
#[test]
fn empty_base_subscript_after_a_named_operator_keeps_its_base() {
    for operator in ["lim", "max"] {
        let source = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:r><m:rPr><m:sty m:val="p"/></m:rPr><m:t>{operator}</m:t></m:r><m:sSub><m:e></m:e><m:sub><m:r><m:t>x</m:t></m:r></m:sub></m:sSub></m:oMath>"#
        );
        let parsed = from_omml(&source).unwrap();
        let mathml = parsed.to_mathml().unwrap();
        assert!(
            mathml.contains(&format!(
                r#">{operator}</mi><msub><mrow></mrow><mi>x</mi></msub>"#
            )),
            "{mathml}"
        );
        let tex = format!(r"\{operator}{{}}_x");
        assert_eq!(
            mathema::from_latex(&tex).unwrap().to_mathml().unwrap(),
            mathml
        );
        let latex = parsed.to_latex().unwrap();
        assert!(latex.ends_with(r"{}_{x}"), "{latex}");
        for options in dialects() {
            let (written, diagnostics) = parsed.to_omml_with_options(&options).unwrap();
            let base = match options.run_properties {
                OmmlRunProperties::None => "<m:sSub><m:e></m:e>",
                _ => "<m:sSub><m:e><m:r><m:t>\u{200B}</m:t></m:r></m:e>",
            };
            assert!(written.contains(base), "{written}");
            assert!(diagnostics.is_empty(), "{operator}: {diagnostics:?}");
            // Word has the operator's space from an `m:func`, which reads back
            // as a function application.
            let back = from_omml(&written).unwrap().to_mathml().unwrap();
            assert_eq!(back.replace("<mo>\u{2061}</mo>", ""), mathml);
        }
    }
}

/// An empty-base script between a function name and what follows reads as
/// LaTeX `\lim{}_x f` does: the name keeps its own limit placement (no
/// `\nolimits`), and the script leads `f`, through every format.
#[test]
fn empty_base_script_after_a_function_name_reads_as_latex_does() {
    const M: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
    let cases = [
        (
            format!(
                r#"<m:oMath xmlns:m="{M}"><m:r><m:rPr><m:sty m:val="p"/></m:rPr><m:t>lim</m:t></m:r><m:sSub><m:e></m:e><m:sub><m:r><m:t>x</m:t></m:r></m:sub></m:sSub><m:r><m:t>f</m:t></m:r></m:oMath>"#
            ),
            r"\lim{}_x f",
            r"\lim {{}_{x}f}",
        ),
        (
            format!(
                r#"<m:oMath xmlns:m="{M}"><m:r><m:rPr><m:sty m:val="p"/></m:rPr><m:t>max</m:t></m:r><m:sSubSup><m:e></m:e><m:sub><m:r><m:t>i</m:t></m:r></m:sub><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSubSup><m:r><m:t>a</m:t></m:r></m:oMath>"#
            ),
            r"\max{}_i^2 a",
            r"\max {{}_{i}^{2}a}",
        ),
    ];
    for (source, tex, written) in cases {
        let parsed = from_omml(&source).unwrap();
        let latex = parsed.to_latex().unwrap();
        assert_eq!(latex, written, "{source}");
        assert_eq!(
            mathema::from_latex(tex).unwrap().to_latex().unwrap(),
            written
        );
        let mathml = parsed.to_mathml().unwrap();
        assert_eq!(
            mathema::from_latex(tex).unwrap().to_mathml().unwrap(),
            mathml
        );
        let back =
            |format, text: &str| mathema::convert(text, format, mathema::Format::LaTeX).unwrap();
        assert_eq!(back(mathema::Format::LaTeX, &latex), written);
        assert_eq!(back(mathema::Format::MathML, &mathml), written);
        let omml = parsed.to_omml().unwrap();
        assert_eq!(back(mathema::Format::Omml, &omml), written);
        let mtef = mathema::convert(&latex, mathema::Format::LaTeX, mathema::Format::Mtef).unwrap();
        assert_eq!(back(mathema::Format::Mtef, &mtef), written);
    }
}

#[test]
fn fixed_general_omml_limit_reports_target_approximation() {
    let source = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:limLow><m:e><m:r><m:t>x</m:t></m:r></m:e><m:lim><m:r><m:t>y</m:t></m:r></m:lim></m:limLow></m:oMath>"#;
    let parsed = from_omml(source).unwrap();
    let (written, diagnostics) = parsed
        .to_omml_with_options(&OmmlOptions::default())
        .unwrap();
    assert!(written.contains("<m:limLow>"), "{written}");
    assert!(
        diagnostics
            .iter()
            .any(|d| d.message.contains("fixed over/under")),
        "{diagnostics:?}"
    );
}

#[test]
fn latex_corpus_output_is_schema_shaped() {
    let corpus = [
        r"x^2 + y^2 = z^2",
        r"\frac{a}{b} + \dfrac{1}{2} + \tfrac{3}{4} + \binom{n}{k}",
        r"\sqrt{x} + \sqrt[3]{y}",
        r"\sum_{i=0}^{n} i^2 = \int_0^1 f(x)\,dx",
        r"\lim_{n\to\infty} \frac{1}{n} + \sin x + \log_2 n",
        r"\left( a \middle| b \middle\| c \right) \left\{ z \right.",
        r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
        r"\begin{cases} x & x>0 \\ -x & \text{otherwise} \end{cases}",
        r"\begin{gathered} a = b \\ c = d \end{gathered}",
        r"\hat{x} \widehat{xyz} \overline{AB} \overbrace{a+b}^{n} \underbrace{c+d}_{m}",
        r"\overset{!}{=} \underset{x}{\arg\min} \stackrel{def}{=}",
        r"\mathbb{R} \mathcal{L} \mathfrak{g} \mathbf{v} \mathrm{d}x \mathsf{A} \mathtt{c}",
        r"\text{if } x > 0 \textbf{ and } y",
        r"\phantom{x} \vphantom{y} \hphantom{z} \smash{w}",
        r"\boxed{E = mc^2} \cancel{x} \xcancel{z} \fcolorbox{red}{blue}{$q$}",
        r"\textcolor{red}{x} + \color{blue} y",
        r"{}_{6}^{14}C \quad a \, b \; c \! d",
        r"\mathop{lim} \mathord{x} \mathrel{R} \mathchoice{D}{T}{S}{SS}",
        r"\scalebox{2}{x} \raisebox{1pt}{$y$} \rule{1em}{2pt}",
        r"\begin{array}{|l|r|} \hline 1 & 2 \\ \end{array}",
    ];
    let config = Config::default();
    for tex in corpus {
        let expr = mathema::reader::latex::LatexReader::parse_compact(tex, &config)
            .unwrap()
            .expr;
        for options in dialects()
            .into_iter()
            .chain([OmmlOptions::default().with_display_block(Some(OmmlJustification::Right))])
        {
            let (out, _) = OmmlWriter::write_with_options(&expr, &config, &options).unwrap();
            check_schema(&out);
            let back = OmmlReader::parse_compact(&out, &config)
                .unwrap_or_else(|e| panic!("{tex}: {e}\n{out}"));
            let (again, _) = OmmlWriter::write_with_options(&back.expr, &config, &options).unwrap();
            let back2 = OmmlReader::parse_compact(&again, &config).unwrap();
            let (third, _) =
                OmmlWriter::write_with_options(&back2.expr, &config, &options).unwrap();
            assert_eq!(again, third, "{tex}: not stable");
        }
    }
}

#[test]
fn structural_check_rejects_known_schema_violations() {
    let ns = r#"xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math""#;
    for bad in [
        // m:sty before m:scr.
        format!(
            r#"<m:oMath {ns}><m:r><m:rPr><m:sty m:val="p"/><m:scr m:val="script"/></m:rPr><m:t>x</m:t></m:r></m:oMath>"#
        ),
        // Undeclared w: prefix.
        format!(
            r#"<m:oMath {ns}><m:r><m:rPr><w:color w:val="FF0000"/></m:rPr><m:t>x</m:t></m:r></m:oMath>"#
        ),
        // endChr before sepChr.
        format!(
            r#"<m:oMath {ns}><m:d><m:dPr><m:endChr m:val=")"/><m:sepChr m:val=";"/></m:dPr><m:e/></m:d></m:oMath>"#
        ),
        // Missing m:den.
        format!(r#"<m:oMath {ns}><m:f><m:num/></m:f></m:oMath>"#),
    ] {
        assert!(
            std::panic::catch_unwind(|| check_schema(&bad)).is_err(),
            "accepted: {bad}"
        );
    }
}

#[test]
fn drawing_dialect_omits_forbidden_matrix_column_justification() {
    let options = OmmlOptions::default().with_run_properties(OmmlRunProperties::DrawingMl);
    let result = mathema::from_latex(r"\begin{array}{lr}a&b\\c&d\end{array}").unwrap();
    let (out, diagnostics) = result.to_omml_with_options(&options).unwrap();
    assert!(out.contains("<m:mcs>"), "{out}");
    assert!(!out.contains("m:mcJc"), "{out}");
    assert!(
        diagnostics
            .iter()
            .any(|d| { d.message.contains("DrawingML") && d.message.contains("matrix columns") }),
        "{diagnostics:?}"
    );

    let centred = mathema::from_latex(r"\begin{pmatrix}a&b\\c&d\end{pmatrix}").unwrap();
    let (out, diagnostics) = centred.to_omml_with_options(&options).unwrap();
    assert!(!out.contains("m:mcJc"), "{out}");
    assert!(
        !diagnostics
            .iter()
            .any(|d| d.message.contains("matrix columns")),
        "{diagnostics:?}"
    );
}

#[test]
fn drawing_dialect_preserves_font_sizes_in_a_run_property() {
    let result =
        mathema::from_mathml(r#"<math mathsize="18pt"><mi>x</mi><mi mathsize="9pt">y</mi></math>"#)
            .unwrap();
    let options = OmmlOptions::default().with_run_properties(OmmlRunProperties::DrawingMl);
    let (out, diagnostics) = result.to_omml_with_options(&options).unwrap();
    assert!(out.contains(r#"<a:rPr sz="1800"/>"#), "{out}");
    assert!(out.contains(r#"<a:rPr sz="900"/>"#), "{out}");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let round_trip = mathema::from_omml(&out).unwrap();
    assert_eq!(round_trip.expr(), result.expr(), "{out}");
}

#[test]
fn drawing_dialect_reads_and_writes_fractional_point_sizes() {
    let source = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><m:r><a:rPr sz="1250"/><m:t>x</m:t></m:r></m:oMath>"#;
    let result = mathema::from_omml(source).unwrap();
    let options = OmmlOptions::default().with_run_properties(OmmlRunProperties::DrawingMl);
    let (out, diagnostics) = result.to_omml_with_options(&options).unwrap();
    assert!(out.contains(r#"<a:rPr sz="1250"/>"#), "{out}");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn omml_host_size_limits_round_trip_without_arithmetic_overflow() {
    let word = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><m:r><w:rPr><w:sz w:val="65535"/></w:rPr><m:t>x</m:t></m:r><m:r><m:t>y</m:t></m:r></m:oMath>"#;
    let result = mathema::from_omml(word).unwrap();
    assert!(
        result
            .to_mathml()
            .unwrap()
            .contains(r#"mathsize="32767.5pt""#),
        "{:?}",
        result.to_mathml()
    );
    let word_full = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><m:r><w:rPr><w:sz w:val="65535"/></w:rPr><m:t>x</m:t></m:r><m:r><w:rPr><w:sz w:val="65535"/></w:rPr><m:t>y</m:t></m:r></m:oMath>"#;
    let full = mathema::from_omml(word_full).unwrap();
    let word_options =
        OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    let (word_out, word_diagnostics) = full.to_omml_with_options(&word_options).unwrap();
    assert!(word_out.contains(r#"<w:sz w:val="65535"/>"#), "{word_out}");
    assert!(word_diagnostics.is_empty(), "{word_diagnostics:?}");

    let drawing_full = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><m:r><a:rPr sz="400000"/><m:t>x</m:t></m:r><m:r><a:rPr sz="400000"/><m:t>y</m:t></m:r></m:oMath>"#;
    let result = mathema::from_omml(drawing_full).unwrap();
    let drawing_options = OmmlOptions::default().with_run_properties(OmmlRunProperties::DrawingMl);
    let (drawing_out, drawing_diagnostics) = result.to_omml_with_options(&drawing_options).unwrap();
    assert!(
        drawing_out.contains(r#"<a:rPr sz="400000"/>"#),
        "{drawing_out}"
    );
    assert!(drawing_diagnostics.is_empty(), "{drawing_diagnostics:?}");
}

/// Pure OMML holds no colors: what a color kept apart reads back together, so
/// `convert` writes it together.
#[test]
fn pure_omml_settles_where_colors_are_dropped() {
    use mathema::{Format, convert};
    let run = |text: &str, color: &str, text_run: bool| {
        let nor = if text_run {
            "<m:rPr><m:nor/></m:rPr>"
        } else {
            ""
        };
        let color = if color.is_empty() {
            String::new()
        } else {
            format!(r#"<w:rPr><w:color w:val="{color}"/></w:rPr>"#)
        };
        format!(r#"<m:r>{nor}{color}<m:t xml:space="preserve">{text}</m:t></m:r>"#)
    };
    for content in [
        run("n", "", false) + &run("e", "FF8000", false),
        run("K", "", false) + &run("b→", "0000FF", false) + &run("π", "", false),
        run("⋅", "", false) + &run("r", "FF0000", false) + &run("c≤", "", false),
        run("M\u{2061}", "0000FF", false),
        run(" ", "", true) + &run("S", "FF00FF", true),
        run("1", "FF0000", false) + &run("2", "0000FF", false),
    ] {
        let input = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">{content}</m:oMath>"#
        );
        let first = convert(&input, Format::Omml, Format::Omml).unwrap();
        let second = convert(&first, Format::Omml, Format::Omml).unwrap();
        assert_eq!(first, second, "{content}");
    }
}

/// A result drops the colors pure OMML does not write as a conversion does:
/// the runs only they kept apart are one, and what is written settles.
#[test]
fn results_drop_colors_as_conversions_do() {
    use mathema::{Format, MtefVersion, MtefWriteOptions, OmmlOptions, convert};
    for latex in [
        r"\text{a }\textcolor{red}{\text{b}}\text{ c}",
        r"1\textcolor{red}{2}\textcolor{blue}{3}",
        r"\textcolor{red}{\textcolor{blue}{\text{a}}}\text{b}",
        r"x\textcolor{red}{y}z^{\textcolor{blue}{1}2}",
    ] {
        let options = MtefWriteOptions::new(MtefVersion::V5);
        let bytes = mathema::from_latex(latex)
            .unwrap()
            .to_mtef_bytes(&options)
            .unwrap();
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let result = mathema::from_mtef_bytes(&bytes).unwrap();
        let omml = result.to_omml().unwrap();
        assert_eq!(
            omml,
            convert(&hex, Format::Mtef, Format::Omml).unwrap(),
            "{latex}"
        );
        let (with_diagnostics, lost) = result.to_omml_with_diagnostics().unwrap();
        assert_eq!(omml, with_diagnostics);
        assert!(
            lost.iter().any(|d| d.message.contains("run color")),
            "{lost:?}"
        );
        let again = mathema::from_omml(&omml).unwrap().to_omml().unwrap();
        assert_eq!(omml, again, "{latex}");
        // Word keeps them.
        let word = OmmlOptions::default()
            .with_run_properties(mathema::OmmlRunProperties::WordprocessingMl);
        let (word, _) = result.to_omml_with_options(&word).unwrap();
        assert!(word.contains("<w:color"), "{word}");
    }
}

/// A color in a color is dropped whole.
#[test]
fn nested_colors_are_dropped() {
    use mathema::{Format, convert};
    let latex = r"\text{a}{\color{red}{\color{blue}\text{b}}}\textcolor{red}{\textcolor{blue}{\textcolor{red}{\text{c}}}}";
    let omml = convert(latex, Format::LaTeX, Format::Omml).unwrap();
    assert!(omml.contains(">abc<"), "{omml}");
}

/// Every short text of function applications, and of U+200B, which is what an
/// empty argument is written as, is written the same once it is read back.
#[test]
fn short_texts_of_applications_settle_at_once() {
    const ALPHABET: [char; 7] = ['\u{200B}', '\u{2061}', 't', '∫', '+', '1', '('];
    const OPEN: &str =
        r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">"#;
    let run = |text: &str| format!("<m:r><m:t>{text}</m:t></m:r>");
    let convert =
        |omml: &str| mathema::convert(omml, mathema::Format::Omml, mathema::Format::Omml).unwrap();
    let mut texts = vec![String::new()];
    let mut from = 0;
    for _ in 0..4 {
        let to = texts.len();
        for at in from..to {
            for ch in ALPHABET {
                texts.push(format!("{}{ch}", texts[at]));
            }
        }
        from = to;
    }
    // An application that is an argument applies nothing to what follows.
    texts.extend(
        [
            "+\u{2061}\u{2061}11",
            "∫\u{2061}\u{2061}11",
            "+\u{2061}\u{2061}\u{2061}11",
        ]
        .map(String::from),
    );
    for text in &texts {
        let apart: String = text.chars().map(|ch| run(&ch.to_string())).collect();
        for body in [run(text), apart] {
            let inside = format!("{}<m:d><m:e>{body}</m:e></m:d>{}", run("a"), run("b"));
            for body in [&body, &inside] {
                let first = convert(&format!("{OPEN}{body}</m:oMath>"));
                assert_eq!(convert(&first), first, "{text:?} in {body}");
            }
        }
    }
}

/// A style switch between applications does not hide which of them applies
/// what: the argument stays `1`.
#[test]
fn a_style_switch_between_applications_keeps_the_argument() {
    let read = mathema::from_latex(
        "\\begin{matrix}x\u{2061}\\textstyle \u{2061}\u{2061}1{2}\\end{matrix}",
    )
    .unwrap();
    let omml = read.to_omml().unwrap();
    assert!(
        omml.contains("<m:t>1</m:t>") && !omml.contains("<m:t>12</m:t>"),
        "{omml}"
    );
    let mathml = read.to_mathml().unwrap();
    assert!(mathml.contains("<mn>1</mn><mn>2</mn>"), "{mathml}");
}
