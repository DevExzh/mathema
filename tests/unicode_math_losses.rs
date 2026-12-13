//! UnicodeMath reports the style and layout it cannot express, on every
//! public route that returns diagnostics, and writes what it can express:
//! a text style as math alphanumerics (UTN #28 sections 3.15 and 4.1), and
//! movable limits outside display style as scripts (section 3.4).

use mathema::ast::compact::CompactExpr;
use mathema::writer::limits::OutputLimits;
use mathema::writer::unicode_math::UnicodeMathWriter;
use mathema::{
    Config, DiagnosticCode, Format, convert, convert_with_diagnostic_records,
    convert_with_diagnostics, from_latex, from_unicode_math, write_compact_expr_with_diagnostics,
    write_expr_with_diagnostics,
};

/// LaTeX and a word the loss record must name.
const LOSSES: &[(&str, &str)] = &[
    (r"\char130a", "U+0082"),
    (r"\cfrac{1}{2}", r"\cfrac"),
    (r"\dfrac{1}{2}", r"\dfrac"),
    (r"\substack{a\\b}", r"\substack"),
    (r"\widehat{AB}", r"\widehat"),
    (r"\overset{⏞}{x}", "accent ⏞"),
    (r"{\displaystyle x}^2", r"\displaystyle"),
    (r"\left/ x\right|", r"\left"),
    (r"\bigl(x", "without its other side"),
    (r"a\bigm|b", "between operands"),
    (r"a\mathinner{x_1}^2", "spacing class"),
    (r"\left(a\middle. b\right)", r"\middle"),
    (r"{x=}a", "ordinary group"),
    (r"\mathbf{0.5}", r"\mathbf"),
    (r"a\\b", r"line break"),
    (r"a⟌b", "large operator"),
    (r"\overbar{x}", r"\overbar"),
    (r"\mathrm{x^2}", "upright"),
    (r"\mathinner{\mathrm{z_i}}", "upright"),
    (r"\frac{𝟑}{ab}", "math digit"),
    (r"\operatorname{Re} x", r"\operatorname"),
    (r"\mathbf{x^2}", r"\mathbf"),
    (r"a\mathbf{=}b", r"\mathbf"),
    (r"\sideset{_1}{^2}\sum x", r"\sideset"),
    (r"{\large x}y", "size"),
    (r"\textit{2}", r"\textit"),
    // A character without a form of the face keeps the text out of it.
    (r"\textit{it 2}", r"\textit"),
    (r"\textbf{A!}", r"\textbf"),
    (r"\textbf{a𝑧}", r"\textbf"),
    (r"\textbf{bold}", r"\textbf"),
    (r"\texttt{ab1}", r"\texttt"),
];

#[test]
fn c1_controls_leave_the_following_math_intact() {
    use mathema::{DiagnosticKind, MathExpr, MathNode, ast::TextStyle, error::Span, write_expr};
    let (unicode, warnings) =
        convert_with_diagnostics(r"\char130a", Format::LaTeX, Format::UnicodeMath).unwrap();
    assert_eq!(unicode, "a");
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].kind, DiagnosticKind::Warning);
    assert_eq!(
        convert(
            "\\mathrm{\\text{\u{82}}}a",
            Format::LaTeX,
            Format::UnicodeMath
        )
        .unwrap(),
        "a"
    );
    assert_eq!(
        convert(&unicode, Format::UnicodeMath, Format::LaTeX).unwrap(),
        "a"
    );

    let expr = MathExpr::inline(vec![
        MathNode::Identifier("x\u{80}".into()),
        MathNode::Text(TextStyle::Normal, "a\u{85}b\u{9f}".into()),
    ]);
    let config = Config::default().with_max_output_bytes(Some(6));
    let heap = write_expr(&expr, Format::UnicodeMath, &config).unwrap();
    let (compact, losses) =
        write_expr_with_diagnostics(&expr, Format::UnicodeMath, &config).unwrap();
    assert_eq!(heap, r#"x "ab""#);
    assert_eq!(heap, compact);
    assert_eq!(losses.len(), 2);

    for (input, start) in [("\u{82}a", 0), (" (x+\u{82}a)", 4)] {
        let (mathml, warnings) =
            convert_with_diagnostics(input, Format::UnicodeMath, Format::MathML).unwrap();
        assert!(
            mathml.contains("<mtext>\u{82}</mtext><mi>a</mi>"),
            "{mathml}"
        );
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].span, Some(Span::new(start, start + 2)));
    }
}

fn names(messages: impl IntoIterator<Item = String>, word: &str) -> bool {
    messages.into_iter().any(|message| message.contains(word))
}

#[test]
fn losses_are_reported_on_every_route() {
    let config = Config::default();
    for &(latex, word) in LOSSES {
        let read = from_latex(latex).unwrap();
        let (_, diagnostics) = read.to_unicode_math_with_diagnostics().unwrap();
        assert!(
            names(diagnostics.into_iter().map(|d| d.message), word),
            "builder: {latex}"
        );
        let records = read.diagnostics_for(Format::UnicodeMath).unwrap();
        assert!(
            records
                .iter()
                .any(|record| record.code == DiagnosticCode::TargetLoss
                    && record.message.contains(word)),
            "records: {latex}: {records:?}"
        );
        let (_, diagnostics) =
            convert_with_diagnostics(latex, Format::LaTeX, Format::UnicodeMath).unwrap();
        assert!(
            names(diagnostics.into_iter().map(|d| d.message), word),
            "one-shot: {latex}"
        );
        let (_, records) =
            convert_with_diagnostic_records(latex, Format::LaTeX, Format::UnicodeMath).unwrap();
        assert!(
            records
                .iter()
                .any(|record| record.code == DiagnosticCode::TargetLoss
                    && record.message.contains(word)),
            "one-shot records: {latex}: {records:?}"
        );
        let expr = read.expr();
        let (_, diagnostics) =
            write_expr_with_diagnostics(&expr, Format::UnicodeMath, &config).unwrap();
        assert!(
            names(diagnostics.into_iter().map(|d| d.message), word),
            "heap writer: {latex}"
        );
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let (_, diagnostics) =
            write_compact_expr_with_diagnostics(&compact, Format::UnicodeMath, &config).unwrap();
        assert!(
            names(diagnostics.into_iter().map(|d| d.message), word),
            "compact writer: {latex}"
        );
        let (_, diagnostics) = UnicodeMathWriter::write_compact_with_diagnostics_and_limits(
            &compact,
            &config,
            &OutputLimits::unlimited(),
        )
        .unwrap();
        assert!(
            names(diagnostics.into_iter().map(|d| d.message), word),
            "limited writer: {latex}"
        );
    }
}

/// UnicodeMath has no text faces (UTN #28 section 3.15): text in one is
/// written quoted in its own characters and the face is reported; it reads
/// back as that text, without the face.
#[test]
fn text_styles_keep_their_characters_and_are_reported() {
    for (latex, written) in [
        (r"\textbf{bold}", "\"bold\""),
        (r"\textbf{A}", "\"A\""),
        (r"\textit{it}", "\"it\""),
        (r"\texttt{ab1}", "\"ab1\""),
        (r"\textsf{a b}", "\"a b\""),
    ] {
        let read = from_latex(latex).unwrap();
        let (unicode, diagnostics) = read.to_unicode_math_with_diagnostics().unwrap();
        assert_eq!(unicode, written, "{latex}");
        assert!(
            names(
                diagnostics.into_iter().map(|d| d.message),
                "written without that style"
            ),
            "{latex}"
        );
        let back = from_unicode_math(&unicode).unwrap();
        let text = &written[1..written.len() - 1];
        assert_eq!(
            back.to_latex().unwrap(),
            format!(r"\text{{{text}}}"),
            "{latex}"
        );
        assert_eq!(
            convert(&unicode, Format::UnicodeMath, Format::UnicodeMath).unwrap(),
            unicode
        );
    }
    // Under a math alphabet the report says nothing of what was written: the
    // alphabet's own letters, or the text's.
    for latex in [r"\mathrm{\textbf{A}}", r"\mathbf{\textit{x!}}"] {
        let (_, diagnostics) = from_latex(latex)
            .unwrap()
            .to_unicode_math_with_diagnostics()
            .unwrap();
        let messages: Vec<_> = diagnostics.into_iter().map(|d| d.message).collect();
        assert!(
            messages
                .iter()
                .any(|m| m.contains("written without that style")),
            "{latex}: {messages:?}"
        );
        assert!(
            !messages.iter().any(|m| m.contains("math alphanumerics")),
            "{latex}: {messages:?}"
        );
    }
    // Quoted math alphanumerics are those characters, and plain text of them
    // is written so with nothing to report.
    for unicode in ["\"𝐀\"", "\"𝐀𝐁\"", "\"ℝ\"", "\"x𝐛\"", "\"𝐛𝑥\""] {
        let read = from_unicode_math(unicode).unwrap();
        let text = &unicode[1..unicode.len() - 1];
        assert_eq!(
            read.to_latex().unwrap(),
            format!(r"\text{{{text}}}"),
            "{unicode}"
        );
        let (again, diagnostics) = read.to_unicode_math_with_diagnostics().unwrap();
        assert_eq!(again, unicode);
        assert!(diagnostics.is_empty(), "{unicode}: {diagnostics:?}");
    }
    let plain = from_latex(r"\text{𝐀𝐁}").unwrap();
    let (unicode, diagnostics) = plain.to_unicode_math_with_diagnostics().unwrap();
    assert_eq!(unicode, "\"𝐀𝐁\"");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert!(
        convert(&unicode, Format::UnicodeMath, Format::MathML)
            .unwrap()
            .ends_with("<mtext>𝐀𝐁</mtext></math>")
    );
}

/// What UnicodeMath can spell reads back as it was: movable limits beside a
/// sum in text style, `\overline`, a scripted group, literal operators,
/// math alphanumeric digits and an empty text.
#[test]
fn expressible_constructs_read_back() {
    let config = Config::default().with_display(mathema::ast::DisplayStyle::Inline);
    // Movable limits beside a sum in text style stay beside it.
    let sum = mathema::from_latex_with(r"\sum_{i=1}^n a_i", &config).unwrap();
    let unicode = sum.to_unicode_math().unwrap();
    assert_eq!(unicode, "∑2_(i=1)^n a_i");
    let back = from_unicode_math(&unicode).unwrap().to_mathml().unwrap();
    assert!(
        back.contains("<msubsup><mo movablelimits=\"false\">∑</mo>"),
        "{back}"
    );
    // An empty text is nothing: `""` would be two quotes.
    let empty = from_latex(r"a\text{}b").unwrap();
    assert_eq!(empty.to_unicode_math().unwrap(), "a \u{200B}b");
    // A bold digit is a number.
    let bold = from_latex(r"\mathbf{P}_{\mathbf{2}}").unwrap();
    let unicode = bold.to_unicode_math().unwrap();
    assert_eq!(unicode, "𝐏_𝟐");
    let back = from_unicode_math(&unicode).unwrap().to_mathml().unwrap();
    assert!(back.contains("<msub><mi>𝐏</mi><mn>𝟐</mn></msub>"), "{back}");
    // Stretchy arrows and brackets (UTN #28 section 3.8).
    for (latex, written) in [
        (r"\overrightarrow{AB}", "〖AB〗┴→"),
        (r"\underleftarrow{x}", "x┬←"),
        (r"\overbrace{a+b}^{k}", "〖⏞(a+b)〗┴k"),
        (r"\underbrace{x}", "⏟x"),
        (r"\overset{\rightarrow}{x}", "x┴(→)"),
    ] {
        let read = from_latex(latex).unwrap();
        let (unicode, diagnostics) = read.to_unicode_math_with_diagnostics().unwrap();
        assert_eq!(unicode, written, "{latex}");
        assert!(diagnostics.is_empty(), "{latex}: {diagnostics:?}");
        let back = from_unicode_math(&unicode).unwrap();
        assert_eq!(
            back.to_latex().unwrap(),
            read.to_latex().unwrap(),
            "{latex}"
        );
    }
    // Parentheses before an accent group its base (section 3.10).
    let hat = from_unicode_math("(a+b)\u{302}").unwrap();
    assert_eq!(hat.to_latex().unwrap(), r"\hat{a+ b}");
    // A styled run is one script base.
    let run = from_latex(r"\mathbf{AB}^2").unwrap();
    let (unicode, diagnostics) = run.to_unicode_math_with_diagnostics().unwrap();
    assert_eq!(unicode, "〖𝐀𝐁〗^2");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let back = from_unicode_math(&unicode).unwrap().to_mathml().unwrap();
    assert!(
        back.contains("<msup><mrow><mi>𝐀</mi><mi>𝐁</mi></mrow><mn>2</mn></msup>"),
        "{back}"
    );
    // A bold partial is a symbol, not text.
    let partial = from_unicode_math("𝛛x").unwrap().to_mathml().unwrap();
    assert!(!partial.contains("<mtext>"), "{partial}");
    // A decimal point between bold digits stays in the number; it has no
    // bold form, so the bold of the point is reported.
    let decimal = from_latex(r"\mathbf{17.2}x").unwrap();
    let (unicode, diagnostics) = decimal.to_unicode_math_with_diagnostics().unwrap();
    assert_eq!(unicode, "𝟏𝟕.𝟐x");
    assert!(
        names(diagnostics.into_iter().map(|d| d.message), r"\mathbf"),
        "decimal point"
    );
    let back = from_unicode_math(&unicode).unwrap().to_mathml().unwrap();
    assert!(back.contains("<mn>𝟏𝟕.𝟐</mn><mi>x</mi>"), "{back}");
    let back = from_unicode_math("𝟏𝟕.x").unwrap().to_mathml().unwrap();
    assert!(back.contains("<mn>𝟏𝟕</mn><mo"), "{back}");
    for (latex, written) in [
        (r"\overline{x}+\underline{y}", "x̅+y̲"),
        (r"m{V_b}^2", "m〖V_b〗^2"),
        (r"\#\$\%\&\_", "\\#\\$\\%\\&\\_"),
        (r"x^\#", "x^\\#"),
    ] {
        let read = mathema::from_latex_with(latex, &config).unwrap();
        let (unicode, diagnostics) = read.to_unicode_math_with_diagnostics().unwrap();
        assert_eq!(unicode, written, "{latex}");
        assert!(
            diagnostics
                .iter()
                .all(|d| d.message.contains("brackets grow")),
            "{latex}: {diagnostics:?}"
        );
        let back = from_unicode_math(&unicode).unwrap();
        assert_eq!(
            back.to_mathml().unwrap().replace(" display=\"inline\"", ""),
            read.to_mathml().unwrap().replace(" display=\"inline\"", ""),
            "{latex}"
        );
    }
}

fn unicode_math_messages(latex: &str) -> Vec<String> {
    let read = from_latex(latex).unwrap();
    let (_, diagnostics) = read.to_unicode_math_with_diagnostics().unwrap();
    diagnostics.into_iter().map(|d| d.message).collect()
}

/// Losses only some inputs show, and near misses that are no loss.
#[test]
fn edge_losses_are_reported_and_near_misses_are_not() {
    // A row spacing without \jot (cases: \arraystretch 1.2) is a loss.
    let stretched = unicode_math_messages(r"\begin{cases}a&b\\c&d\end{cases}");
    assert!(names(stretched.clone(), "row spacing"), "{stretched:?}");
    // Brackets of fixed size are written so (UTN #28 section 3.1), and a
    // \middle delimiter as a separator that grows.
    for (latex, written) in [
        (r"(\frac{a}{b})", "├0(a/b┤0)"),
        (r"a(x)b", "a├0(x┤0)b"),
        (r"(x-a)^2", "├0(x−a┤0)^2"),
        (r"\sin\bigl(x\bigr)", "sin├1(x┤1)"),
        (r"a_{\overrightarrow{q}}", "a_(q┴→)"),
        (r"\big(x\big)", "├1(┤  x├ ┤1)"),
        (r"\textcolor{red}{🙂}", "✎(red&🙂)"),
        ("\u{F700}", "\u{F700}"),
        ("〖a〗", "\\〖a\\〗"),
        (r"((a)_i)'", "├0(├0(a┤0)_i┤0)′"),
        (r"\bigl[x\bigr)", "├1[x┤1)"),
        (r"\Bigg\{", "├4{┤ "),
        (r"a[b", "a\\[b"),
        (r"\left[0,1\right)", "├[0,1┤)"),
        (r"\left.x\right|", "├ x┤|"),
        (r"\left( a\middle| b\right)", "(a│b)"),
        (r"\left\langle x\middle\| y\right\rangle", "├⟨x║‖y┤⟩"),
    ] {
        let read = from_latex(latex).unwrap();
        let (unicode, diagnostics) = read.to_unicode_math_with_diagnostics().unwrap();
        assert_eq!(unicode, written, "{latex}");
        assert!(diagnostics.is_empty(), "{latex}: {diagnostics:?}");
        let back = from_unicode_math(&unicode).unwrap();
        assert_eq!(back.to_unicode_math().unwrap(), unicode, "{latex}");
        #[cfg(feature = "render")]
        {
            let inline = mathema::render::RenderOptions::default().with_display_mode(false);
            // Only the drawing: the title and metadata name the source.
            let drawing = |svg: String| {
                let cut = |svg: String, open: &str, close: &str| match svg.find(open) {
                    Some(start) => {
                        let end = svg[start..]
                            .find(close)
                            .map_or(svg.len(), |end| start + end + close.len());
                        format!("{}{}", &svg[..start], &svg[end..])
                    },
                    None => svg,
                };
                cut(cut(svg, "<title>", "</desc>"), "<metadata>", "</metadata>")
            };
            assert_eq!(
                drawing(back.to_svg_with(&inline).unwrap()),
                drawing(read.to_svg_with(&inline).unwrap()),
                "{latex}: {}",
                back.to_latex().unwrap()
            );
        }
    }
    // Plain text with a character outside the face stays as it is.
    let mixed = from_latex(r"\text{𝐀!}").unwrap();
    let (unicode, diagnostics) = mixed.to_unicode_math_with_diagnostics().unwrap();
    assert_eq!(unicode, "\"𝐀!\"");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let back = from_unicode_math(&unicode).unwrap();
    assert_eq!(back.to_latex().unwrap(), r"\text{𝐀!}");
    // A cell's own style is reported with the table, not as a style switch.
    let small = unicode_math_messages(r"\begin{smallmatrix}a\end{smallmatrix}");
    assert!(names(small.clone(), "no style for the cells"), "{small:?}");
    assert!(!names(small.clone(), "style switch"), "{small:?}");
    // A bar read back as a fence of another class is spelled alike in MathML.
    let bar = unicode_math_messages(r"a\vert b\Vert c");
    assert!(!names(bar.clone(), "spacing class"), "{bar:?}");
    // Quoted letters of a math alphabet that is no text face keep their
    // letters: LaTeX text has no such alphabet.
    for (unicode, latex) in [("\"𝕒𝕓\"", r"\text{𝕒𝕓}"), ("\"𝔞\"", r"\text{𝔞}")] {
        let read = from_unicode_math(unicode).unwrap();
        assert_eq!(read.to_latex().unwrap(), latex, "{unicode}");
    }
}

/// A size of the whole equation is dropped and reported once, as Info.
#[test]
fn equation_size_is_reported() {
    let omml = concat!(
        r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" "#,
        r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
        r#"<m:r><w:rPr><w:sz w:val="40"/></w:rPr><m:t>x</m:t></m:r></m:oMath>"#
    );
    for (input, from) in [
        (r#"<math mathsize="20pt"><mi>x</mi></math>"#, Format::MathML),
        (omml, Format::Omml),
    ] {
        let (output, records) =
            convert_with_diagnostic_records(input, from, Format::UnicodeMath).unwrap();
        assert_eq!(output, "x", "{input}");
        let sizes = records
            .iter()
            .filter(|record| {
                record.code == DiagnosticCode::TargetLoss && record.message.contains("font sizes")
            })
            .count();
        assert_eq!(sizes, 1, "{input}: {records:?}");
    }
}

/// Skewed fractions, text color and cancellation have UnicodeMath spellings
/// (UTN #28 sections 2.1, 3.25 and 3.7) and read back as they were.
#[test]
fn skewed_fractions_colors_and_cancels_read_back() {
    let bevelled = r#"<math><mfrac bevelled="true"><mi>a</mi><mi>b</mi></mfrac></math>"#;
    let (unicode, records) =
        convert_with_diagnostic_records(bevelled, Format::MathML, Format::UnicodeMath).unwrap();
    assert_eq!(unicode, "a\u{2044}b");
    assert!(records.is_empty(), "{records:?}");
    let back = convert(&unicode, Format::UnicodeMath, Format::MathML).unwrap();
    assert!(back.contains("bevelled=\"true\""), "{back}");
    for (latex, written) in [
        (r"\textcolor{red}{x}", "\u{270E}(red&x)"),
        (r"x^{\textcolor{blue}{a+b}}", "x^\u{270E}(blue&a+b)"),
        (r"\cancel{x}", "\u{25AD}(143&x)"),
        (r"\bcancel{a+b}", "\u{25AD}(79&a+b)"),
        (r"\xcancel{x}^2", "\u{25AD}(207&x)^2"),
    ] {
        let read = from_latex(latex).unwrap();
        let (unicode, diagnostics) = read.to_unicode_math_with_diagnostics().unwrap();
        assert_eq!(unicode, written, "{latex}");
        assert!(diagnostics.is_empty(), "{latex}: {diagnostics:?}");
        let back = from_unicode_math(&unicode).unwrap();
        let inline = |mathml: String| mathml.replace(" display=\"block\"", " display=\"inline\"");
        assert_eq!(
            inline(back.to_mathml().unwrap()),
            inline(read.to_mathml().unwrap()),
            "{latex}"
        );
    }
}

/// A grave accent symbol (MathType writes one after a letter) is a literal,
/// as UnicodeMath reads no bare `` ` ``.
#[test]
fn grave_symbol_reads_back() {
    let mathml = "<math><msup><mo>`</mo><mn>2</mn></msup></math>";
    let (unicode, diagnostics) =
        convert_with_diagnostics(mathml, Format::MathML, Format::UnicodeMath).unwrap();
    assert_eq!(unicode, "\\`^2");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let back = from_unicode_math(&unicode).unwrap();
    assert_eq!(back.to_unicode_math().unwrap(), unicode);
}

#[test]
fn c0_controls_and_delete_do_not_swallow_the_next_atom() {
    use mathema::{MathNode, error::Span};
    for (code, control) in [(0, '\0'), (7, '\x07'), (31, '\x1f'), (127, '\x7f')] {
        let input = format!(r"\char{code}a");
        let (written, warnings) =
            convert_with_diagnostics(&input, Format::LaTeX, Format::UnicodeMath).unwrap();
        assert_eq!(written, "a", "{input}");
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].message.contains(&format!("U+{code:04X}")));
        let read = from_unicode_math(&format!("{control}a")).unwrap();
        assert_eq!(read.diagnostics().len(), 1);
        assert_eq!(read.diagnostics()[0].span, Some(Span::new(0, 1)));
        assert!(matches!(&read.expr().nodes[..],
            [MathNode::Text(_, text), MathNode::Identifier(name)]
                if text == &control.to_string() && name == "a"));
    }
    let quoted = "\"a\tb\nc\rd\"";
    assert_eq!(
        convert(quoted, Format::UnicodeMath, Format::UnicodeMath).unwrap(),
        quoted
    );
}
