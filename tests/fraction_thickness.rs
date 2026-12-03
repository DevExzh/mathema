//! Explicit fraction rule thicknesses: `\genfrac`'s third argument,
//! `\above`/`\abovewithdelims`, and MathML's `linethickness`.

use mathema::ast::{FractionKind, LengthUnit, MathNode, Rational, RuleThickness};
use mathema::{
    Config, LatexProfile, from_latex, from_latex_with, from_mathml, from_omml, from_unicode_math,
};

/// The first fraction of a tree, depth first.
fn fraction(nodes: &[MathNode]) -> Option<(FractionKind, Option<RuleThickness>)> {
    nodes.iter().find_map(|node| match node {
        MathNode::Fraction {
            kind, thickness, ..
        } => Some((*kind, *thickness)),
        MathNode::Row(children) | MathNode::Styled(_, children) => fraction(children),
        MathNode::Fenced { content, .. } => content.iter().find_map(|item| match item {
            mathema::ast::FencedItem::Element(node) => fraction(std::slice::from_ref(node)),
            _ => None,
        }),
        _ => None,
    })
}

fn latex_fraction(input: &str) -> (FractionKind, Option<RuleThickness>) {
    let parsed = from_latex(input).unwrap_or_else(|e| panic!("{input}: {e}"));
    fraction(&parsed.expr().nodes).unwrap_or_else(|| panic!("{input}: no fraction"))
}

fn length(num: i32, den: u32, unit: LengthUnit) -> Option<RuleThickness> {
    Some(RuleThickness::length(Rational::new(num, den), unit))
}

#[test]
fn latex_reads_every_spelling_of_a_thickness() {
    let cases = [
        (r"\genfrac{}{}{2pt}{}{a}{b}", length(2, 1, LengthUnit::Pt)),
        (
            r"\genfrac{}{}{ .4 pt}{}{a}{b}",
            length(2, 5, LengthUnit::Pt),
        ),
        (r"\genfrac{}{}{.1em}{}{a}{b}", length(1, 10, LengthUnit::Em)),
        (r"\genfrac{}{}{1.5ex}{}{a}{b}", length(3, 2, LengthUnit::Ex)),
        (r"\genfrac{}{}{3mu}{}{a}{b}", length(3, 1, LengthUnit::Mu)),
        (r"\genfrac{}{}{2.5bp}{}{a}{b}", length(5, 2, LengthUnit::Bp)),
        // pdfTeX's and KaTeX's `px` is a big point.
        (r"\genfrac{}{}{2px}{}{a}{b}", length(2, 1, LengthUnit::Bp)),
        (r"\genfrac{}{}{1mm}{}{a}{b}", length(1, 1, LengthUnit::Mm)),
        (r"\genfrac{}{}{-1pt}{}{a}{b}", length(-1, 1, LengthUnit::Pt)),
        (r"{a \above 2pt b}", length(2, 1, LengthUnit::Pt)),
        (r"{a \above{1.5pt} b}", length(3, 2, LengthUnit::Pt)),
        (
            r"{a \abovewithdelims() 1em b}",
            length(1, 1, LengthUnit::Em),
        ),
        (r"\genfrac{}{}{}{}{a}{b}", None),
        (r"{a \over b}", None),
    ];
    for (input, expected) in cases {
        let (kind, thickness) = latex_fraction(input);
        assert_eq!(thickness, expected, "{input}");
        assert_ne!(kind, FractionKind::NoBar, "{input}");
    }
    assert_eq!(
        latex_fraction(r"\genfrac(){2pt}{0}{a}{b}"),
        (FractionKind::Delimited, length(2, 1, LengthUnit::Pt))
    );
    assert_eq!(
        latex_fraction(r"\genfrac{}{}{2pt}{0}{a}{b}"),
        (FractionKind::Display, length(2, 1, LengthUnit::Pt))
    );
}

/// A zero thickness, in any unit, stays the barless fraction it was; no
/// reader produces an explicit zero.
#[test]
fn zero_thickness_is_a_barless_fraction() {
    for input in [
        r"\genfrac{}{}{0pt}{}{a}{b}",
        r"\genfrac{}{}{0}{}{a}{b}",
        r"\genfrac{}{}{0.0em}{}{a}{b}",
        r"{a \above 0pt b}",
        r"{a \abovewithdelims[] 0mu b}",
    ] {
        assert_eq!(
            latex_fraction(input),
            (FractionKind::NoBar, None),
            "{input}"
        );
        assert!(
            from_latex(input).unwrap().diagnostics().is_empty(),
            "{input}"
        );
    }
    for value in ["0", "0px", "0%", "-0em"] {
        let input =
            format!(r#"<math><mfrac linethickness="{value}"><mi>a</mi><mi>b</mi></mfrac></math>"#);
        let parsed = from_mathml(&input).unwrap();
        assert_eq!(
            fraction(&parsed.expr().nodes),
            Some((FractionKind::NoBar, None)),
            "{value}"
        );
    }
}

/// The writer spells a thickness with `\genfrac`, keeping its style.
#[test]
fn latex_writer_spells_genfrac() {
    let cases = [
        (r"\genfrac{}{}{2pt}{}{a}{b}", r"\genfrac{}{}{2pt}{}{a}{b}"),
        (r"{a \above 2pt b}", r"\genfrac{}{}{2pt}{}{a}{b}"),
        (r"\genfrac{}{}{2pt}{0}{a}{b}", r"\genfrac{}{}{2pt}{0}{a}{b}"),
        (r"\genfrac{}{}{2pt}{1}{a}{b}", r"\genfrac{}{}{2pt}{1}{a}{b}"),
        (
            r"\genfrac{}{}{2pt}{2}{a}{b}",
            r"{\scriptstyle \genfrac{}{}{2pt}{}{a}{b}}",
        ),
        (
            r"\genfrac(){.5ex}{}{a}{b}",
            r"\genfrac{(}{)}{0.5ex}{}{a}{b}",
        ),
        (
            r"{a \abovewithdelims() 1em b}",
            r"\left( \genfrac{}{}{1em}{}{a}{b} \right)",
        ),
        (r"\genfrac{}{}{3mu}{}{a}{b}", r"\genfrac{}{}{3mu}{}{a}{b}"),
        (r"x^{a \above 1pt b}", r"x^{\genfrac{}{}{1pt}{}{a}{b}}"),
    ];
    for (input, expected) in cases {
        let parsed = from_latex(input).unwrap();
        let written = parsed.to_latex().unwrap();
        assert_eq!(written, expected, "{input}");
        let again = from_latex(&written).unwrap();
        assert_eq!(again.expr(), parsed.expr(), "AST changed: {input}");
        assert_eq!(again.to_latex().unwrap(), written, "unstable: {input}");
    }
}

/// pdfLaTeX's `\genfrac` takes a dimension, not math units; a CSS pixel is
/// three quarters of a big point in both profiles.
#[test]
fn latex_profiles_spell_units_their_consumer_reads() {
    let pdf = Config::default().with_latex_profile(LatexProfile::PdfLaTeX);
    let parsed = from_latex(r"\genfrac{}{}{9mu}{}{a}{b}").unwrap();
    assert_eq!(parsed.to_latex().unwrap(), r"\genfrac{}{}{9mu}{}{a}{b}");
    assert_eq!(
        parsed.to_latex_with(&pdf).unwrap(),
        r"\genfrac{}{}{0.5em}{}{a}{b}"
    );
    let parsed =
        from_mathml(r#"<math><mfrac linethickness="2px"><mi>a</mi><mi>b</mi></mfrac></math>"#)
            .unwrap();
    for config in [Config::default(), pdf] {
        assert_eq!(
            parsed.to_latex_with(&config).unwrap(),
            r"\genfrac{}{}{1.5bp}{}{a}{b}"
        );
    }
}

/// MathML writes its own units directly, and a TeX unit it lacks in ems
/// with the TeX length kept beside it for the reader.
#[test]
fn mathml_writer_and_reader_keep_the_thickness() {
    let cases = [
        (
            r"\genfrac{}{}{2pt}{}{a}{b}",
            r#"<mfrac linethickness="0.2em" data-mathema-linethickness="2pt">"#,
        ),
        (
            r"\genfrac{}{}{.1em}{}{a}{b}",
            r#"<mfrac linethickness="0.1em">"#,
        ),
        (
            r"\genfrac{}{}{1.5ex}{}{a}{b}",
            r#"<mfrac linethickness="1.5ex">"#,
        ),
        (
            r"\genfrac{}{}{2bp}{}{a}{b}",
            r#"<mfrac linethickness="2pt">"#,
        ),
        (
            r"\genfrac{}{}{1mm}{}{a}{b}",
            r#"<mfrac linethickness="1mm">"#,
        ),
        (
            r"\genfrac{}{}{9mu}{}{a}{b}",
            r#"<mfrac linethickness="0.5em" data-mathema-linethickness="9mu">"#,
        ),
        (
            r"\genfrac{}{}{1pc}{}{a}{b}",
            r#"<mfrac linethickness="1.2em" data-mathema-linethickness="1pc">"#,
        ),
    ];
    for (input, tag) in cases {
        let parsed = from_latex(input).unwrap();
        let mathml = parsed.to_mathml().unwrap();
        assert!(mathml.contains(tag), "{input}: {mathml}");
        let back = from_mathml(&mathml).unwrap();
        assert_eq!(
            fraction(&back.expr().nodes),
            fraction(&parsed.expr().nodes),
            "{input}: {mathml}"
        );
        assert_eq!(
            back.to_latex().unwrap(),
            parsed.to_latex().unwrap(),
            "{input}"
        );
        // The standard profile drops the private attribute but keeps the
        // thickness it stands for.
        let standard = parsed
            .to_mathml_with_options(&mathema::MathmlOptions::standard())
            .unwrap();
        assert!(!standard.contains("data-mathema"), "{standard}");
        assert!(standard.contains("linethickness"), "{standard}");
    }
    // An edited `linethickness` wins over a stale TeX length.
    let edited = r#"<math><mfrac linethickness="3px" data-mathema-linethickness="2pt"><mi>a</mi><mi>b</mi></mfrac></math>"#;
    assert_eq!(
        fraction(&from_mathml(edited).unwrap().expr().nodes),
        Some((FractionKind::Normal, length(3, 1, LengthUnit::Px)))
    );
}

#[test]
fn mathml_reader_reads_lengths_percentages_and_names() {
    let cases = [
        ("2px", length(2, 1, LengthUnit::Px)),
        ("1pt", length(1, 1, LengthUnit::Bp)),
        ("1pc", length(12, 1, LengthUnit::Bp)),
        ("0.5em", length(1, 2, LengthUnit::Em)),
        ("2ex", length(2, 1, LengthUnit::Ex)),
        ("1in", length(1, 1, LengthUnit::In)),
        ("200%", Some(RuleThickness::Relative(Rational::new(2, 1)))),
        ("3", Some(RuleThickness::Relative(Rational::new(3, 1)))),
        ("thin", Some(RuleThickness::Thin)),
        ("thick", Some(RuleThickness::Thick)),
        ("medium", None),
    ];
    for (value, expected) in cases {
        let input =
            format!(r#"<math><mfrac linethickness="{value}"><mi>a</mi><mi>b</mi></mfrac></math>"#);
        let parsed = from_mathml(&input).unwrap();
        assert_eq!(
            fraction(&parsed.expr().nodes),
            Some((FractionKind::Normal, expected)),
            "{value}"
        );
        assert!(
            parsed.diagnostics().is_empty(),
            "{value}: {:?}",
            parsed.diagnostics()
        );
        // MathML to MathML keeps it.
        let again = from_mathml(&parsed.to_mathml().unwrap()).unwrap();
        assert_eq!(again.expr(), parsed.expr(), "{value}");
    }
    // Multiples of the 0.4pt default rule are points in LaTeX.
    for (value, latex) in [
        ("200%", r"\genfrac{}{}{0.8pt}{}{a}{b}"),
        ("thin", r"\genfrac{}{}{0.2pt}{}{a}{b}"),
        ("thick", r"\genfrac{}{}{0.8pt}{}{a}{b}"),
    ] {
        let input =
            format!(r#"<math><mfrac linethickness="{value}"><mi>a</mi><mi>b</mi></mfrac></math>"#);
        assert_eq!(
            from_mathml(&input).unwrap().to_latex().unwrap(),
            latex,
            "{value}"
        );
    }
    // A value that is no length still draws the default rule, with a warning.
    let parsed =
        from_mathml(r#"<math><mfrac linethickness="wide"><mi>a</mi><mi>b</mi></mfrac></math>"#)
            .unwrap();
    assert_eq!(
        fraction(&parsed.expr().nodes),
        Some((FractionKind::Normal, None))
    );
    assert!(
        parsed
            .diagnostics()
            .iter()
            .any(|d| d.message.contains("linethickness"))
    );
}

/// OMML, MTEF and UnicodeMath have no rule thickness: each writes the
/// default rule and says so.
#[test]
fn formats_without_a_thickness_report_its_loss() {
    let parsed = from_latex(r"\genfrac{}{}{2pt}{}{a}{b}").unwrap();
    let (omml, diagnostics) = parsed.to_omml_with_diagnostics().unwrap();
    assert!(
        diagnostics.iter().any(|d| d.message.contains("thickness")),
        "{diagnostics:?}"
    );
    assert_eq!(
        from_omml(&omml).unwrap().to_latex().unwrap(),
        r"\frac{a}{b}"
    );
    let (mtef, diagnostics) = parsed.to_mtef_with_diagnostics().unwrap();
    assert!(
        diagnostics.iter().any(|d| d.message.contains("thickness")),
        "{diagnostics:?}"
    );
    assert_eq!(
        mathema::from_mtef(&mtef).unwrap().to_latex().unwrap(),
        r"\frac{a}{b}"
    );
    let (unicode, diagnostics) = parsed.to_unicode_math_with_diagnostics().unwrap();
    assert!(
        diagnostics.iter().any(|d| d.message.contains("thickness")),
        "{diagnostics:?}"
    );
    assert_eq!(
        from_unicode_math(&unicode).unwrap().to_latex().unwrap(),
        r"\frac{a}{b}"
    );
    // A default or barless fraction loses nothing.
    for input in [r"\frac{a}{b}", r"\genfrac{}{}{0pt}{}{a}{b}"] {
        let parsed = from_latex(input).unwrap();
        for (_, diagnostics) in [
            parsed.to_omml_with_diagnostics().unwrap(),
            parsed.to_mtef_with_diagnostics().unwrap(),
            parsed.to_unicode_math_with_diagnostics().unwrap(),
        ] {
            assert!(
                !diagnostics.iter().any(|d| d.message.contains("thickness")),
                "{input}: {diagnostics:?}"
            );
        }
    }
}

/// `\above` with a register or a malformed dimension keeps the default rule.
#[test]
fn unevaluated_thicknesses_keep_the_default_rule() {
    let lenient = Config::default().with_strictness(mathema::Strictness::Lenient);
    for input in [
        r"{a \above\fboxrule b}",
        r"\genfrac{}{}{2pt plus 1fil}{}{a}{b}",
        r"\genfrac{}{}{wide}{}{a}{b}",
    ] {
        let parsed = from_latex_with(input, &lenient).unwrap();
        assert_eq!(
            fraction(&parsed.expr().nodes),
            Some((FractionKind::Normal, None)),
            "{input}"
        );
        assert!(
            parsed
                .diagnostics()
                .iter()
                .any(|d| d.message.contains("default thickness")),
            "{input}: {:?}",
            parsed.diagnostics()
        );
    }
}

#[cfg(feature = "serde")]
#[test]
fn serde_keeps_the_thickness_and_reads_old_documents() {
    use serde::Deserialize;
    let decode = |json: &str| {
        let mut decoder = serde_json::Deserializer::from_str(json);
        mathema::MathExpr::deserialize(&mut decoder).unwrap()
    };
    let parsed = from_latex(r"\genfrac{}{}{2pt}{}{a}{b}").unwrap();
    let json = serde_json::to_string(&parsed.expr()).unwrap();
    assert!(
        json.contains(r#""thickness":{"Length":{"value":{"num":2,"den":1},"unit":"Pt"}}"#),
        "{json}"
    );
    assert_eq!(decode(&json), parsed.expr());
    let default = serde_json::to_string(&from_latex(r"\frac{a}{b}").unwrap().expr()).unwrap();
    assert!(default.contains(r#""thickness":null"#), "{default}");
    // A document written before the field existed.
    let old = r#"{"nodes":[{"Fraction":{"kind":"Normal","num":{"Identifier":"a"},"den":{"Identifier":"b"}}}],"display":"Block"}"#;
    assert_eq!(
        fraction(&decode(old).nodes),
        Some((FractionKind::Normal, None))
    );
    // A zero denominator is refused, so no writer can see it; another
    // denominator is reduced.
    let with_value = |value: &str| {
        format!(
            r#"{{"nodes":[{{"Fraction":{{"kind":"Normal","num":{{"Identifier":"a"}},"den":{{"Identifier":"b"}},"thickness":{{"Length":{{"value":{value},"unit":"Bp"}}}}}}}}],"display":"Block"}}"#
        )
    };
    let invalid = with_value(r#"{"num":1,"den":0}"#);
    let mut decoder = serde_json::Deserializer::from_str(&invalid);
    let error = mathema::MathExpr::deserialize(&mut decoder).unwrap_err();
    assert!(error.to_string().contains("denominator"), "{error}");
    let reduced = decode(&with_value(r#"{"num":2,"den":4}"#));
    assert_eq!(
        fraction(&reduced.nodes),
        Some((
            FractionKind::Normal,
            Some(RuleThickness::length(Rational::new(1, 2), LengthUnit::Bp))
        ))
    );
}

/// TeXBook Rule 15 with the given θ: the rule is θ thick and clears each
/// part by 3θ in display style and θ otherwise. Classic TeX (XeTeX with
/// Computer Modern) and KaTeX 0.16 give these increments over `\over`, in
/// ems at ten points.
#[cfg(feature = "render")]
#[test]
fn layout_follows_rule_15_with_the_given_thickness() {
    fn extent(input: &str) -> (f64, f64) {
        let options = mathema::RenderOptions::default().with_font_size_px(10.0);
        let parsed = from_latex(input).unwrap();
        let geometry = mathema::prepare_render(&parsed.expr(), &options)
            .unwrap()
            .geometry(&options)
            .unwrap();
        (geometry.baseline_px / 10.0, geometry.depth_px / 10.0)
    }
    let cases = [
        // (formula, the same with `\over`, height and depth increase) from
        // KaTeX and TeX.
        (
            r"\displaystyle{a\above 2pt b}",
            r"\displaystyle{a\over b}",
            0.2730,
            0.4584,
        ),
        (
            r"\displaystyle{a\above 5pt b}",
            r"\displaystyle{a\over b}",
            1.3230,
            1.5084,
        ),
        (
            r"\displaystyle{a\above .4pt b}",
            r"\displaystyle{a\over b}",
            0.0,
            0.0,
        ),
        (
            r"\displaystyle{a\above -1pt b}",
            r"\displaystyle{a\over b}",
            0.0,
            0.0,
        ),
        (
            r"\textstyle{a\above 5pt b}",
            r"\textstyle{a\over b}",
            0.6060,
            0.6411,
        ),
    ];
    for (input, over, height, depth) in cases {
        let base = extent(over);
        let given = extent(input);
        // TeX's and KaTeX's numerator shift in text style differs from
        // Latin Modern Math's by 0.0073em.
        let tolerance = if input.starts_with(r"\textstyle") {
            0.008
        } else {
            0.001
        };
        assert!(
            (given.0 - base.0 - height).abs() < tolerance,
            "{input}: height {:.4} over {over}",
            given.0 - base.0
        );
        assert!(
            (given.1 - base.1 - depth).abs() < tolerance,
            "{input}: depth {:.4} over {over}",
            given.1 - base.1
        );
    }
    // A zero rule is `\atop`.
    assert_eq!(
        extent(r"\displaystyle\genfrac{}{}{0pt}{}{a}{b}"),
        extent(r"\displaystyle{a\atop b}")
    );
}
