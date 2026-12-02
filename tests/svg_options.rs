#![cfg(feature = "render")]

use mathema::{Format, SvgOptions, convert, from_latex};
use std::sync::{Arc, atomic::AtomicBool};

#[test]
fn conversion_svg_defaults_to_embedded_outlines_and_text_is_explicit() {
    let converted = convert("x^2", Format::LaTeX, Format::Svg).unwrap();
    assert!(converted.contains("<path"), "{converted}");
    assert!(converted.contains("<use"), "{converted}");
    assert!(!converted.contains("<text"), "{converted}");

    let parsed = from_latex("x^2").unwrap();
    let text = parsed.to_svg_text().unwrap();
    assert!(text.contains("<text"), "{text}");
}

#[test]
fn svg_options_add_accessibility_metadata_and_prefixed_ids() {
    let parsed = from_latex("x^2 + y^2").unwrap();
    let options = SvgOptions::default()
        .with_title("Pythagorean <x> & y")
        .with_aria_label("equation & comparison")
        .with_id_prefix("equation_42_")
        .unwrap();
    let svg = parsed.to_svg_with_svg_options(&options).unwrap();

    assert!(svg.contains(r#"role="img""#), "{svg}");
    assert!(
        svg.contains(r#"aria-label="equation &amp; comparison""#),
        "{svg}"
    );
    assert!(
        svg.contains("<title>Pythagorean &lt;x&gt; &amp; y</title>"),
        "{svg}"
    );
    assert!(svg.contains(r#"id="equation_42_g"#), "{svg}");
    assert!(svg.contains(r##"href="#equation_42_g"##), "{svg}");
    assert!(!svg.contains(r#"id="g"#), "{svg}");
    assert!(!svg.contains(r##"href="#g"##), "{svg}");
    roxmltree::Document::parse(&svg).unwrap();

    let (diagnostic_svg, _) = parsed
        .to_svg_with_svg_options_and_diagnostics(&options)
        .unwrap();
    assert!(
        diagnostic_svg.contains(r#"id="equation_42_g"#),
        "{diagnostic_svg}"
    );
    assert!(
        diagnostic_svg.contains(r##"href="#equation_42_g"##),
        "{diagnostic_svg}"
    );
}

#[test]
fn svg_options_reject_an_invalid_id_prefix() {
    let error = SvgOptions::default()
        .with_id_prefix("bad prefix")
        .unwrap_err();
    assert!(error.to_string().contains("id_prefix"), "{error}");
}

#[test]
fn svg_id_prefix_does_not_rewrite_user_metadata_text() {
    let parsed = from_latex("x").unwrap();
    let options = SvgOptions::default()
        .with_title(r##"id="g120" href="#g120" url(#g120)"##)
        .with_id_prefix("doc_")
        .unwrap();
    let svg = parsed.to_svg_with_svg_options(&options).unwrap();
    assert!(
        svg.contains(r#"<title>id=&quot;g120&quot; href=&quot;#g120&quot; url(#g120)</title>"#),
        "{svg}"
    );
    assert!(svg.contains(r#"id="doc_g"#), "{svg}");
    assert!(svg.contains(r##"href="#doc_g"##), "{svg}");
}

#[test]
fn separate_inline_svg_documents_have_independent_generated_id_namespaces() {
    let parsed = from_latex(r"\sum_{i=0}^{n} x_i").unwrap();
    let mut documents = Vec::new();
    for prefix in ["inline_a_", "inline_b_"] {
        let options = SvgOptions::default().with_id_prefix(prefix).unwrap();
        let svg = parsed.to_svg_with_svg_options(&options).unwrap();
        assert!(svg.contains(&format!(r#"id="{prefix}g"#)), "{svg}");
        assert!(svg.contains(&format!(r##"href="#{prefix}g"##)), "{svg}");
        assert!(!svg.contains(r#"id="g"#), "{svg}");
        assert!(!svg.contains(r##"href="#g"##), "{svg}");
        roxmltree::Document::parse(&svg).unwrap();
        documents.push(svg);
    }
    assert_ne!(documents[0], documents[1]);
}

#[test]
fn metadata_is_counted_before_bounded_emission_and_prepared_output_matches() {
    let parsed = from_latex("x^2 + y^2").unwrap();
    let options = SvgOptions::default()
        .with_title("x".repeat(4096))
        .with_aria_label("equation")
        .with_id_prefix("bounded_")
        .unwrap();
    let limits = mathema::render::SvgLimits::with_max_bytes(128);
    assert!(
        parsed
            .to_svg_with_svg_options_and_limits(&options, &limits)
            .is_err()
    );

    let options = SvgOptions::default()
        .with_title("Equation")
        .with_id_prefix("prepared_")
        .unwrap();
    let prepared = parsed.prepare_render(&options.render).unwrap();
    let direct = parsed.to_svg_with_svg_options(&options).unwrap();
    let prepared_svg = prepared.to_svg_with_svg_options(&options).unwrap();
    assert_eq!(direct, prepared_svg);
    let (bounded, diagnostics) = prepared
        .to_svg_with_svg_options_and_limits_and_diagnostics(
            &options,
            &mathema::render::SvgLimits::with_max_bytes(direct.len() + 32),
        )
        .unwrap();
    assert_eq!(bounded, direct);
    assert!(diagnostics.is_empty());

    let cancelled =
        mathema::render::SvgLimits::default().with_cancellation(Arc::new(AtomicBool::new(true)));
    assert!(
        prepared
            .to_svg_with_svg_options_and_limits(&options, &cancelled)
            .is_err()
    );
}

#[test]
fn default_metadata_preserves_tex_source_on_both_backends() {
    let source = r"  x ^ {2} < y \quad \text{a\&b}";
    let parsed = from_latex(source).unwrap();
    for mode in [mathema::SvgMode::Text, mathema::SvgMode::Standalone] {
        let options = SvgOptions::default().with_mode(mode);
        let svg = parsed.to_svg_with_svg_options(&options).unwrap();
        let document = roxmltree::Document::parse(&svg).unwrap();
        let root = document.root_element();
        assert_eq!(root.attribute("role"), Some("img"));
        assert_eq!(
            root.children()
                .find(|n| n.has_tag_name("title"))
                .unwrap()
                .text(),
            Some(source)
        );
        assert!(
            root.children()
                .find(|n| n.has_tag_name("desc"))
                .unwrap()
                .text()
                .is_some()
        );
        let annotation = root
            .descendants()
            .find(|n| n.has_tag_name(("http://www.w3.org/1998/Math/MathML", "annotation")))
            .unwrap();
        assert_eq!(annotation.attribute("encoding"), Some("application/x-tex"));
        assert_eq!(annotation.text(), Some(source));
        let prepared = parsed.prepare_render(&options.render).unwrap();
        assert_eq!(prepared.to_svg_with_svg_options(&options).unwrap(), svg);
        let exact = mathema::SvgLimits::with_max_bytes(svg.len());
        assert_eq!(
            parsed
                .to_svg_with_svg_options_and_limits(&options, &exact)
                .unwrap(),
            svg
        );
        assert!(
            parsed
                .to_svg_with_svg_options_and_limits(
                    &options,
                    &mathema::SvgLimits::with_max_bytes(svg.len() - 1)
                )
                .is_err()
        );
        assert_eq!(
            mathema::convert_with_svg_options(source, Format::LaTeX, Format::Svg, &options)
                .unwrap(),
            svg
        );
        let custom = parsed
            .to_svg_with_svg_options(&options.with_source_metadata(false).with_title("Quadratic"))
            .unwrap();
        assert!(custom.contains("<title>Quadratic</title>"));
        assert!(!custom.contains("<annotation"));
    }
}

#[test]
fn mathml_annotations_are_diagnosed_and_svg_describes_the_presentation() {
    let input = r#"<math><semantics><mi>x</mi><annotation encoding="application/x-tex">wrong</annotation><annotation-xml><mi>z</mi></annotation-xml></semantics></math>"#;
    let parsed = mathema::from_mathml(input).unwrap();
    assert!(
        parsed
            .diagnostics()
            .iter()
            .any(|d| d.message.contains("annotation") && d.message.contains("dropped"))
    );
    let svg = parsed.to_svg().unwrap();
    let doc = roxmltree::Document::parse(&svg).unwrap();
    assert_eq!(
        doc.descendants()
            .find(|n| n.has_tag_name("annotation"))
            .unwrap()
            .text(),
        Some("x")
    );
}

#[test]
fn source_metadata_respects_comments_opt_out_and_input_format() {
    let input = "x\\%+y%private\r\n+z\\\\%also private\n q";
    let parsed = from_latex(input).unwrap();
    let expected = "x\\%+y\r\n+z\\\\\n q".replace("\r\n", "\n");
    let source_text = |svg: &str| {
        let doc = roxmltree::Document::parse(svg).unwrap();
        let text = |tag| {
            doc.descendants()
                .find(|node| node.has_tag_name(tag))
                .and_then(|node| node.text())
                .map(str::to_owned)
        };
        (text("title"), text("annotation"))
    };
    for mode in [mathema::SvgMode::Standalone, mathema::SvgMode::Text] {
        let options = SvgOptions::default().with_mode(mode);
        let prepared = parsed.prepare_render(&options.render).unwrap();
        for svg in [
            parsed.to_svg_with_svg_options(&options).unwrap(),
            prepared.to_svg_with_svg_options(&options).unwrap(),
            mathema::convert_with_svg_options(input, Format::LaTeX, Format::Svg, &options).unwrap(),
        ] {
            assert!(!svg.contains("private"));
            assert_eq!(
                source_text(&svg),
                (Some(expected.clone()), Some(expected.clone()))
            );
        }
        let options = options.with_source_metadata(false).with_title("Explicit");
        for svg in [
            prepared.to_svg_with_svg_options(&options).unwrap(),
            prepared
                .to_svg_with_svg_options_and_limits(&options, &Default::default())
                .unwrap(),
        ] {
            assert_eq!(source_text(&svg), (Some("Explicit".into()), None));
            assert!(!svg.contains("<desc>"));
        }
    }
    let literal = r"\verb|100%| + x";
    let svg = from_latex(&format!("{literal}% draft"))
        .unwrap()
        .to_svg()
        .unwrap();
    assert_eq!(
        source_text(&svg),
        (Some(literal.into()), Some(literal.into()))
    );
    let svg = mathema::convert("<math><mi>x</mi></math>", Format::MathML, Format::Svg).unwrap();
    assert_eq!(source_text(&svg), (Some("x".into()), Some("x".into())));
}
