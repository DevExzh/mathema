//! Every XML output is well-formed XML 1.0, whatever characters the tree holds.

use mathema::ast::{MathExpr, MathNode, SymbolKind, TextStyle};
use mathema::error::Config;
use mathema::writer::Writer;
use mathema::writer::mathml::MathmlWriter;
use mathema::writer::omml::OmmlWriter;

/// Trees holding the characters from `start`, a few of each kind of node.
fn trees(chars: &[char]) -> Vec<MathExpr> {
    let text: String = chars.iter().collect();
    let first = chars[0].to_string();
    vec![
        MathExpr::inline(
            chars
                .iter()
                .map(|c| MathNode::Identifier(c.to_string()))
                .collect(),
        ),
        MathExpr::inline(
            chars
                .iter()
                .map(|c| MathNode::Symbol(SymbolKind::Ordinary, c.to_string()))
                .collect(),
        ),
        MathExpr::inline(vec![
            MathNode::Text(TextStyle::Normal, text.clone()),
            MathNode::Number(text.clone()),
            MathNode::Symbol(SymbolKind::Relation, first.clone()),
            MathNode::superscript(
                MathNode::Identifier(first.clone()),
                MathNode::Text(TextStyle::Monospace, text.clone()),
            ),
            MathNode::fenced(
                first.clone(),
                first.clone(),
                vec![mathema::ast::FencedItem::Element(MathNode::Identifier(
                    first.clone(),
                ))],
            ),
        ]),
    ]
}

fn parse(kind: &str, xml: &str, chars: &[char]) {
    if let Err(error) = roxmltree::Document::parse(xml) {
        let codes: Vec<String> = chars
            .iter()
            .take(4)
            .map(|c| format!("{:X}", *c as u32))
            .collect();
        panic!("{kind} is not well-formed ({error}) from {codes:?}…:\n{xml:.300}");
    }
}

#[test]
fn boundary_characters_are_well_formed() {
    let config = Config::default();
    let chars: Vec<char> = [
        0x00, 0x01, 0x08, 0x09, 0x0a, 0x0d, 0x1f, 0x20, 0x7f, 0x84, 0x85, 0x9f, 0xd7ff, 0xe000,
        0xfffd, 0xfffe, 0xffff, 0x10000, 0x10ffff,
    ]
    .into_iter()
    .filter_map(char::from_u32)
    .collect();
    for expr in trees(&chars) {
        parse(
            "MathML",
            &MathmlWriter::write(&expr, &config).unwrap(),
            &chars,
        );
        let compact = mathema::ast::compact::CompactExpr::from_math_expr(&expr).unwrap();
        parse(
            "MathML",
            &MathmlWriter::write_compact(&compact, &config).unwrap(),
            &chars,
        );
        // An OMML fragment: one root around it.
        if let Ok(omml) = OmmlWriter::write(&expr, &config) {
            parse("OMML", &omml, &chars);
        }
    }
}

#[cfg(feature = "render")]
#[test]
fn every_svg_is_well_formed() {
    use mathema::render::RenderOptions;
    let options = RenderOptions::default();
    let chars: Vec<char> = [
        0x00, 0x01, 0x08, 0x09, 0x0a, 0x0d, 0x1f, 0x20, 0x7f, 0x85, 0xd7ff, 0xe000, 0xfffd, 0xfffe,
        0xffff, 0x10000, 0x10ffff,
    ]
    .into_iter()
    .filter_map(char::from_u32)
    .collect();
    for expr in trees(&chars) {
        parse(
            "SVG",
            &mathema::render::render_to_svg_text(&expr, &options).unwrap(),
            &chars,
        );
        parse(
            "standalone SVG",
            &mathema::render::render_to_svg_standalone(&expr, &options).unwrap(),
            &chars,
        );
        let compact = mathema::ast::compact::CompactExpr::from_math_expr(&expr).unwrap();
        parse(
            "SVG",
            &mathema::render::render_to_svg_text_compact(&compact, &options).unwrap(),
            &chars,
        );
        parse(
            "standalone SVG",
            &mathema::render::render_to_svg_standalone_compact(&compact, &options).unwrap(),
            &chars,
        );
        let prepared = mathema::render::prepare_render_compact(&compact, &options).unwrap();
        for svg in [
            prepared.to_svg(&options).unwrap(),
            prepared.to_svg_text(&options).unwrap(),
            prepared.to_svg_with_diagnostics(&options).unwrap().0,
            prepared.to_svg_text_with_diagnostics(&options).unwrap().0,
        ] {
            parse("prepared SVG", &svg, &chars);
        }
    }
}

#[test]
fn unused_interned_controls_do_not_report_an_output_loss() {
    let expr = MathExpr::inline(vec![MathNode::Identifier("x".into())]);
    let mut compact = mathema::ast::compact::CompactExpr::from_math_expr(&expr).unwrap();
    compact.arena.push_str("unused\u{0013}");
    let (xml, diagnostics) =
        MathmlWriter::write_compact_with_diagnostics(&compact, &Config::default()).unwrap();
    assert!(xml.contains("<mi>x</mi>"));
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn inline_operator_and_accent_chars_are_repaired_without_invalid_interned_text() {
    use mathema::ast::compact::CompactExpr;
    use mathema::ast::{AccentPosition, LimitStyle};

    let operand = || Box::new(MathNode::Identifier("x".into()));
    for node in [
        MathNode::nary('\u{13}', None, None, *operand(), LimitStyle::Default),
        MathNode::accent(*operand(), '\u{FFFF}', AccentPosition::Above, false),
    ] {
        let heap = MathExpr::inline(vec![node]);
        let compact = CompactExpr::from_math_expr(&heap).unwrap();
        let (xml, diagnostics) =
            MathmlWriter::write_compact_with_diagnostics(&compact, &Config::default()).unwrap();
        roxmltree::Document::parse(&xml).unwrap();
        assert!(xml.contains('\u{FFFD}'));
        assert!(diagnostics.iter().any(|d| d.message.contains("U+FFFD")));
        assert_eq!(
            MathmlWriter::write_compact(&compact, &Config::default()).unwrap(),
            xml
        );
    }
}

/// `\char'23` and other inputs that hold such characters, through the API.
#[test]
fn control_characters_from_latex_are_replaced() {
    for input in [
        r"\char'23",
        r#"\char"1 x"#,
        r#"\text{a\char"8 b}"#,
        r#"\char"FFFF"#,
    ] {
        let read = mathema::from_latex(input).unwrap();
        let (mathml, diagnostics) = read.to_mathml_with_diagnostics().unwrap();
        roxmltree::Document::parse(&mathml).unwrap_or_else(|e| panic!("{input}: {e}\n{mathml}"));
        assert!(mathml.contains('\u{FFFD}'), "{input}: {mathml}");
        assert!(
            diagnostics.iter().any(|d| d.message.contains("U+FFFD")),
            "{input}: {diagnostics:?}"
        );
        let (omml, diagnostics) = read.to_omml_with_diagnostics().unwrap();
        roxmltree::Document::parse(&format!(
            "<r xmlns:m=\"m\" xmlns:w=\"w\" xmlns:a=\"a\">{omml}</r>"
        ))
        .unwrap_or_else(|e| panic!("{input}: {e}\n{omml}"));
        assert!(!diagnostics.is_empty(), "{input}");
        #[cfg(feature = "render")]
        for svg in [read.to_svg().unwrap(), read.to_svg_text().unwrap()] {
            roxmltree::Document::parse(&svg).unwrap_or_else(|e| panic!("{input}: {e}"));
        }
    }
}

#[cfg(feature = "render")]
#[test]
fn svg_options_and_leaf_strings_repair_xml_controls_while_writing() {
    use mathema::render::RenderOptions;

    let parsed = mathema::from_latex(r#"\text{a\char"13 b}x"#).unwrap();
    let options = RenderOptions::default()
        .with_fg_color("red\u{13}&")
        .with_font_family("serif\u{FFFF}<");

    let heap = parsed.expr();
    let compact = parsed.compact_expr();
    for (kind, svg) in [
        (
            "SVG",
            mathema::render::render_to_svg_text(&heap, &options).unwrap(),
        ),
        (
            "compact SVG",
            mathema::render::render_to_svg_text_compact(compact, &options).unwrap(),
        ),
        (
            "standalone SVG",
            mathema::render::render_to_svg_standalone(&heap, &options).unwrap(),
        ),
        (
            "compact standalone SVG",
            mathema::render::render_to_svg_standalone_compact(compact, &options).unwrap(),
        ),
    ] {
        parse(kind, &svg, &['\u{13}', '\u{FFFF}']);
        assert!(svg.contains('\u{FFFD}'), "{kind}: {svg}");
    }
}

/// The message of an XML error says what is wrong, not only that something is.
#[test]
fn xml_errors_name_their_cause() {
    const OMML: &str =
        r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">"#;
    for (message, cause) in [
        (
            mathema::from_mathml("<math><mi>x</mn></math>").map(drop),
            "expected `</mi>`, but `</mn>` was found",
        ),
        (
            mathema::from_mathml("<math><mi>x</mi").map(drop),
            "tag not closed",
        ),
        (
            mathema::from_omml(&format!("{OMML}<m:r><m:t>x</m:r></m:oMath>")).map(drop),
            "expected `</m:t>`, but `</m:r>` was found",
        ),
        (
            mathema::from_omml(&format!(
                r#"{OMML}<m:acc><m:accPr><m:chr m:val="&foo;"/></m:accPr><m:e/></m:acc></m:oMath>"#
            ))
            .map(drop),
            "unrecognized entity `foo`",
        ),
    ] {
        let message = message.unwrap_err().to_string();
        assert_eq!(message.matches(cause).count(), 1, "{message}");
    }
}

/// Lenient OMML input keeps the formula around a reference to a character
/// that XML does not allow.
#[test]
fn omml_recovers_from_references_to_noncharacters() {
    for reference in ["&#1;", "&#xFFFE;", "&#xFFFF;", "&#65535;"] {
        let omml = format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:r><m:t>a</m:t></m:r><m:acc><m:accPr><m:chr m:val="{reference}"/></m:accPr><m:e><m:r><m:t>b</m:t></m:r></m:e></m:acc><m:r><m:t>c</m:t></m:r></m:oMath>"#
        );
        assert!(mathema::from_omml(&omml).is_err(), "{reference}");
        let config = Config::default().with_strictness(mathema::Strictness::Lenient);
        let latex = mathema::from_omml_with(&omml, &config)
            .unwrap()
            .to_latex()
            .unwrap();
        assert!(
            latex.starts_with('a') && latex.contains('b') && latex.ends_with('c'),
            "{reference}: {latex}"
        );
    }
}
