//! Verifies that every text writer reports lossy conversions via
//! `write_compact_with_diagnostics` (feature-matrix item FM1/FM2/FM8).

use mathema::ast::FractionKind;
use mathema::error::{Config, DiagnosticKind};
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::writer::Writer;
use mathema::writer::mathml::MathmlWriter;
use mathema::writer::mtef::MtefWriter;
use mathema::writer::omml::OmmlWriter;
use mathema::writer::unicode_math::UnicodeMathWriter;
use mathema::{MathExpr, MathNode, OmmlOptions, OmmlRunProperties, from_latex};

fn compact(tex: &str) -> mathema::CompactExpr {
    LatexReader::parse_compact(tex, &Config::default())
        .unwrap()
        .expr
}

fn has_warning(diags: &[mathema::error::Diagnostic], needle: &str) -> bool {
    diags
        .iter()
        .any(|d| d.kind == DiagnosticKind::Warning && d.message.to_lowercase().contains(needle))
}

#[test]
fn mathml_reports_mathchoice_loss() {
    let expr = compact(r"\mathchoice{D}{T}{S}{SS}");
    let (_, diags) =
        MathmlWriter::write_compact_with_diagnostics(&expr, &Config::default()).unwrap();
    assert!(has_warning(&diags, "mathchoice"), "{diags:?}");
}

#[test]
fn mathml_preserves_skewed_fraction_presentation() {
    let expr = mathema::CompactExpr::from_math_expr(&MathExpr::inline(vec![MathNode::fraction(
        FractionKind::Skewed,
        MathNode::Identifier("a".into()),
        MathNode::Identifier("b".into()),
    )]))
    .unwrap();
    let (output, diags) =
        MathmlWriter::write_compact_with_diagnostics(&expr, &Config::default()).unwrap();
    assert!(output.contains(r#"<mfrac bevelled="true">"#), "{output}");
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn omml_reports_color_loss_without_host_run_properties() {
    // OMML keeps run color in the host's run properties, never in `m:rPr`.
    // Pure OMML (the default) has none, so the color is reported as lost.
    let expr = compact(r"\color{red}{x}");
    let (out, diags) =
        OmmlWriter::write_compact_with_diagnostics(&expr, &Config::default()).unwrap();
    assert!(has_warning(&diags, "color"), "{diags:?}");
    assert!(
        out.contains("<m:t>x</m:t>"),
        "content must be preserved: {out}"
    );
}

#[test]
fn omml_preserves_color_in_host_run_properties() {
    let expr = compact(r"\color{red}{x}");
    let options = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    let (out, diags) = OmmlWriter::write_with_options(&expr, &Config::default(), &options).unwrap();
    assert!(!has_warning(&diags, "color"), "{diags:?}");
    assert!(out.contains(r#"<w:color w:val="FF0000"/>"#), "{out}");
}

#[test]
fn omml_reports_later_delimiter_separators() {
    let expr = compact(r"\left(a\middle|b\middle;c\right)");
    let (_, diagnostics) =
        OmmlWriter::write_compact_with_diagnostics(&expr, &Config::default()).unwrap();
    assert!(has_warning(&diagnostics, "separator"), "{diagnostics:?}");
}

#[test]
fn unicode_math_writes_color_and_reports_background_loss() {
    // UTN #28 section 3.25: text color is `✎(color&content)`; a background
    // color is dropped (with a loss diagnostic) while the content is kept.
    let expr = compact(r"\color{red}{x}");
    let (out, diags) =
        UnicodeMathWriter::write_compact_with_diagnostics(&expr, &Config::default()).unwrap();
    assert_eq!(out, "\u{270E}(red&x)");
    assert!(diags.is_empty(), "{diags:?}");
    let expr = compact(r"\colorbox{red}{$x$}");
    let (out, diags) =
        UnicodeMathWriter::write_compact_with_diagnostics(&expr, &Config::default()).unwrap();
    assert!(has_warning(&diags, "color"), "{diags:?}");
    assert!(out.contains('x'), "content must be preserved: {out}");
}

#[test]
fn unicode_math_reports_box_and_cancel_loss() {
    let (_, d1) = UnicodeMathWriter::write_compact_with_diagnostics(
        &compact(r"\boxed{x}"),
        &Config::default(),
    )
    .unwrap();
    assert!(has_warning(&d1, "box"), "{d1:?}");
    let (_, actuarial) = UnicodeMathWriter::write_compact_with_diagnostics(
        &compact(r"\angl{x}"),
        &Config::default(),
    )
    .unwrap();
    assert!(has_warning(&actuarial, "actuarial"), "{actuarial:?}");
    // UTN #28 section 3.7: a box with its sides hidden and a strike.
    let (out, d2) = UnicodeMathWriter::write_compact_with_diagnostics(
        &compact(r"\cancel{y}"),
        &Config::default(),
    )
    .unwrap();
    assert_eq!(out, "\u{25AD}(143&y)");
    assert!(d2.is_empty(), "{d2:?}");
}

#[test]
fn unicode_math_reports_structured_operator_source_loss() {
    let expr = compact(r"\operatorname*{\overline{lim}}_n x");
    let (_, diagnostics) =
        UnicodeMathWriter::write_compact_with_diagnostics(&expr, &Config::default()).unwrap();
    assert!(
        has_warning(&diagnostics, "structuredoperator"),
        "{diagnostics:?}"
    );
}

#[test]
fn mtef_reports_phantom_loss() {
    let expr = compact(r"\phantom{x}");
    let (_, diags) = MtefWriter::write_compact_with_diagnostics(&expr, &Config::default()).unwrap();
    assert!(has_warning(&diags, "phantom"), "{diags:?}");
}

#[test]
fn mtef_reports_structured_operator_source_loss() {
    let expr = compact(r"\operatorname*{\overline{lim}}_n x");
    let (_, diagnostics) =
        MtefWriter::write_compact_with_diagnostics(&expr, &Config::default()).unwrap();
    assert!(
        has_warning(&diagnostics, "structuredoperator"),
        "{diagnostics:?}"
    );
}

#[test]
fn mtef_reports_continued_fraction_spacing_loss() {
    let expr = compact(r"\cfrac{1}{1+\cfrac{1}{x}}");
    let (_, diagnostics) =
        MtefWriter::write_compact_with_diagnostics(&expr, &Config::default()).unwrap();
    assert!(
        has_warning(&diagnostics, "continued-fraction"),
        "{diagnostics:?}"
    );
}

#[test]
fn continued_fraction_routes_keep_structure_and_report_mtef_loss() {
    let result = from_latex(r"\cfrac{1}{1+\cfrac{1}{x}}").unwrap();
    assert!(result.to_latex().unwrap().contains(r"\cfrac"));
    assert!(result.to_mathml().unwrap().contains("<mfrac"));
    assert!(result.to_omml().unwrap().contains("<m:f"));
    assert!(result.to_unicode_math().unwrap().contains('/'));
    let (_, diagnostics) = result.to_mtef_with_diagnostics().unwrap();
    assert!(
        has_warning(&diagnostics, "continued-fraction"),
        "{diagnostics:?}"
    );
}

#[test]
fn lossless_input_has_no_writer_diagnostics() {
    let expr = compact("x + y = z");
    for (name, diags) in [
        (
            "mathml",
            MathmlWriter::write_compact_with_diagnostics(&expr, &Config::default())
                .unwrap()
                .1,
        ),
        (
            "omml",
            OmmlWriter::write_compact_with_diagnostics(&expr, &Config::default())
                .unwrap()
                .1,
        ),
        (
            "unicode",
            UnicodeMathWriter::write_compact_with_diagnostics(&expr, &Config::default())
                .unwrap()
                .1,
        ),
        (
            "mtef",
            MtefWriter::write_compact_with_diagnostics(&expr, &Config::default())
                .unwrap()
                .1,
        ),
    ] {
        assert!(
            diags.is_empty(),
            "{name} emitted unexpected diagnostics: {diags:?}"
        );
    }
}

/// Writer-loss diagnostics must be reachable through the mainstream public
/// builder API (`from_latex().to_*_with_diagnostics()`), not only the
/// `#[doc(hidden)]` writer trait.
#[test]
fn convert_result_surfaces_writer_diagnostics() {
    // A lossy conversion (UnicodeMath cannot express color) must surface its
    // diagnostic through the mainstream builder API.
    let r = mathema::from_latex(r"\colorbox{red}{$x$}").unwrap();
    let (_, diags) = r.to_unicode_math_with_diagnostics().unwrap();
    assert!(has_warning(&diags, "color"), "unicode color: {diags:?}");

    let r = mathema::from_latex(r"\phantom{x}").unwrap();
    let (_, diags) = r.to_mtef_with_diagnostics().unwrap();
    assert!(has_warning(&diags, "phantom"), "mtef: {diags:?}");

    let r = mathema::from_latex(r"\boxed{x}").unwrap();
    let (_, diags) = r.to_unicode_math_with_diagnostics().unwrap();
    assert!(has_warning(&diags, "box"), "unicode: {diags:?}");

    // OMML keeps color only in host run properties: lost by default,
    // preserved with a host dialect.
    let r = mathema::from_latex(r"\color{red}{x}").unwrap();
    assert!(has_warning(
        &r.to_omml_with_diagnostics().unwrap().1,
        "color"
    ));
    let options = OmmlOptions::default().with_run_properties(OmmlRunProperties::DrawingMl);
    assert!(!has_warning(
        &r.to_omml_with_options(&options).unwrap().1,
        "color"
    ));

    // Lossless input → no writer diagnostics via the builder either.
    let r = mathema::from_latex("x + y = z").unwrap();
    assert!(r.to_mathml_with_diagnostics().unwrap().1.is_empty());
}

#[test]
fn omml_reports_structure_colors_it_drops() {
    use mathema::{OmmlOptions, OmmlRunProperties};
    let result = mathema::from_latex(r"\textcolor{red}{\left\{ \right.}").unwrap();
    for host in [
        OmmlRunProperties::None,
        OmmlRunProperties::WordprocessingMl,
        OmmlRunProperties::DrawingMl,
    ] {
        let options = OmmlOptions::default().with_run_properties(host);
        let (omml, diagnostics) = result.to_omml_with_options(&options).unwrap();
        let drops = diagnostics.iter().any(|d| d.message.contains("color"));
        // The host dialects color the fence through `m:ctrlPr` (#30).
        assert_eq!(drops, host == OmmlRunProperties::None, "{diagnostics:?}");
        assert_eq!(omml.contains("m:ctrlPr"), !drops, "{omml}");
    }
}
