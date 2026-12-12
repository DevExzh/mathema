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

fn css(num: i32, den: u32, unit: LengthUnit) -> Option<RuleThickness> {
    Some(RuleThickness::css(Rational::new(num, den), unit))
}

fn mfrac(thickness: &str) -> String {
    format!(r#"<math><mfrac linethickness="{thickness}"><mi>a</mi><mi>b</mi></mfrac></math>"#)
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
        // pdfTeX rounds a dimension to the scaled point and drops the
        // fraction of one given in `sp`.
        r"{a \above 0.000001pt b}",
        r"{a \above 0.0000000001in b}",
        r"\genfrac{}{}{0.5sp}{}{a}{b}",
        r"\genfrac{}{}{-0.9sp}{}{a}{b}",
        // TeX rounds the decimal fraction to 2^-16 before the unit
        // multiplies it: these are 0sp in pdfTeX and XeTeX.
        r"{a \above 0.000001in b}",
        r"\genfrac{}{}{0.000005em}{}{a}{b}",
        r"{a \above 0.000007bp b}",
        r"{a \above 0.000007cm b}",
        r"{a \above 0.000007mm b}",
        r"{a \above 0.000007dd b}",
        r"{a \above 0.000007pc b}",
        r"\genfrac{}{}{0.000007ex}{}{a}{b}",
        r"{a \above -0.000005em b}",
        // Decided from the digits as written, not after reducing them to a
        // bounded fraction: just below one scaled point in `sp`, and just
        // below half of one in `pt` and `in`.
        r"{a \above 0.9999999999sp b}",
        r"{a \above 0.9999999998sp b}",
        r"{a \above -0.9999999999sp b}",
        r"{a \above 0.0000076293945312pt b}",
        r"{a \above 0.000007629394531pt b}",
        r"{a \above 0.0000076293945312in b}",
    ] {
        let parsed = from_latex(input).unwrap();
        assert_eq!(
            fraction(&parsed.expr().nodes),
            Some((FractionKind::NoBar, None)),
            "{input}"
        );
        assert!(parsed.diagnostics().is_empty(), "{input}");
        // Every other format reads back a barless fraction.
        let omml = parsed.to_omml().unwrap();
        assert!(omml.contains("noBar"), "{input}: {omml}");
        let unicode = parsed.to_unicode_math().unwrap();
        assert!(unicode.contains('¦'), "{input}: {unicode}");
        let mtef = mathema::convert(input, mathema::Format::LaTeX, mathema::Format::Mtef).unwrap();
        let back = mathema::convert(&mtef, mathema::Format::Mtef, mathema::Format::LaTeX).unwrap();
        assert!(!back.contains("frac"), "{input}: {back}");
    }
    // One scaled point is a rule: 0.00001pt is 1sp, 0.000008in 72sp.
    for input in [
        r"{a \above 0.00001pt b}",
        r"{a \above 0.000008in b}",
        r"\genfrac{}{}{0.00002em}{}{a}{b}",
        // The other side of the same boundaries.
        r"{a \above 1sp b}",
        r"{a \above 1.9999999999sp b}",
        r"{a \above 0.0000076293945313pt b}",
    ] {
        let (kind, thickness) = latex_fraction(input);
        assert_eq!(kind, FractionKind::Normal, "{input}");
        assert!(thickness.is_some_and(RuleThickness::draws_rule), "{input}");
    }
    // Natively, a negative MathML length is no rule too (MathML Core).
    for value in [
        "0",
        "0px",
        "0%",
        "-0em",
        "0.0000000001in",
        "-1px",
        "-200%",
        "-0.5em",
        "negativethinmathspace",
    ] {
        let parsed = from_mathml(&mfrac(value)).unwrap();
        assert_eq!(
            fraction(&parsed.expr().nodes),
            Some((FractionKind::NoBar, None)),
            "{value}"
        );
    }
    // A ruled fraction with such a thickness, built by hand, is barless in
    // every writer and in the renderer.
    use mathema::writer::Writer;
    let ab = || {
        (
            Box::new(MathNode::Identifier("a".into())),
            Box::new(MathNode::Identifier("b".into())),
        )
    };
    for thickness in [
        RuleThickness::length(Rational::new(1, 1_000_000_000), LengthUnit::In),
        RuleThickness::css(Rational::new(-1, 1), LengthUnit::Px),
        RuleThickness::Relative(Rational::new(-2, 1)),
    ] {
        let (num, den) = ab();
        let expr = mathema::MathExpr::block(vec![MathNode::fraction_with_thickness(
            FractionKind::Normal,
            *num,
            *den,
            thickness,
        )]);
        let config = Config::default();
        let mathml = mathema::writer::mathml::MathmlWriter::write(&expr, &config).unwrap();
        assert!(mathml.contains(r#"<mfrac linethickness="0">"#), "{mathml}");
        let latex = mathema::writer::latex::LatexWriter::write(&expr, &config).unwrap();
        assert_eq!(latex, r"\genfrac{}{}{0pt}{}{a}{b}", "{thickness:?}");
        let omml = mathema::writer::omml::OmmlWriter::write(&expr, &config).unwrap();
        assert!(omml.contains("noBar"), "{omml}");
        let unicode =
            mathema::writer::unicode_math::UnicodeMathWriter::write(&expr, &config).unwrap();
        assert!(unicode.contains('¦'), "{unicode}");
        #[cfg(feature = "render")]
        {
            let options = mathema::RenderOptions::default();
            let extent = |expr: &mathema::MathExpr| {
                let geometry = mathema::prepare_render(expr, &options)
                    .unwrap()
                    .geometry(&options)
                    .unwrap();
                (geometry.width_px, geometry.baseline_px, geometry.depth_px)
            };
            let atop = from_latex(r"{a \atop b}").unwrap().expr();
            assert_eq!(extent(&expr), extent(&atop), "{thickness:?}");
        }
    }
}

/// A negative TeX rule draws nothing but keeps the ruled fraction's shifts.
/// MathML keeps it beside a `linethickness` of 0; the other formats write
/// the fraction without a rule and say what they lose.
#[test]
fn negative_tex_rules_keep_their_shifts_where_they_can() {
    let parsed = from_latex(r"{a \above -1pt b}").unwrap();
    let negative = latex_fraction(r"{a \above -1pt b}");
    assert_eq!(
        negative,
        (FractionKind::Normal, length(-1, 1, LengthUnit::Pt))
    );
    let mathml = parsed.to_mathml().unwrap();
    assert!(
        mathml.contains(r#"<mfrac linethickness="0" data-mathema-linethickness="-1pt">"#),
        "{mathml}"
    );
    assert_eq!(
        fraction(&from_mathml(&mathml).unwrap().expr().nodes),
        Some(negative)
    );
    assert_eq!(parsed.to_latex().unwrap(), r"\genfrac{}{}{-1pt}{}{a}{b}");
    let (omml, diagnostics) = parsed.to_omml_with_diagnostics().unwrap();
    assert!(omml.contains("noBar"), "{omml}");
    assert!(
        diagnostics.iter().any(|d| d.message.contains("negative")),
        "{diagnostics:?}"
    );
    let (mtef, diagnostics) = parsed.to_mtef_with_diagnostics().unwrap();
    assert!(
        diagnostics.iter().any(|d| d.message.contains("negative")),
        "{diagnostics:?}"
    );
    let back = mathema::from_mtef(&mtef).unwrap().to_latex().unwrap();
    assert!(!back.contains("frac"), "{back}");
    let (unicode, diagnostics) = parsed.to_unicode_math_with_diagnostics().unwrap();
    assert!(unicode.contains('¦'), "{unicode}");
    assert!(
        diagnostics.iter().any(|d| d.message.contains("negative")),
        "{diagnostics:?}"
    );
    // A tiny negative rule keeps its sign for pdfLaTeX, which reads
    // `-0.000001666666667em` as 0sp: it is spelled as TeX prints -1sp.
    let pdf = Config::default().with_latex_profile(LatexProfile::PdfLaTeX);
    let tiny = from_latex(r"\textstyle{a\above -0.00003mu b}").unwrap();
    let (latex, diagnostics) =
        mathema::write_expr_with_diagnostics(&tiny.expr(), mathema::Format::LaTeX, &pdf).unwrap();
    assert!(latex.contains("{-0.00002pt}"), "{latex}");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let (kind, thickness) = latex_fraction(&latex);
    assert_eq!(kind, FractionKind::Normal, "{latex}");
    assert!(thickness.is_some_and(RuleThickness::is_negative), "{latex}");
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
            r"\genfrac{(}{)}{1em}{}{a}{b}",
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

/// pdfLaTeX's `\genfrac` takes a dimension, not math units; a MathML length
/// TeX does not scan to its nearest scaled point (a CSS pixel, 0.75bp) is
/// written as that point in both profiles.
#[test]
fn latex_profiles_spell_units_their_consumer_reads() {
    let pdf = Config::default().with_latex_profile(LatexProfile::PdfLaTeX);
    let parsed = from_latex(r"\genfrac{}{}{9mu}{}{a}{b}").unwrap();
    assert_eq!(parsed.to_latex().unwrap(), r"\genfrac{}{}{9mu}{}{a}{b}");
    assert_eq!(
        parsed.to_latex_with(&pdf).unwrap(),
        r"\genfrac{}{}{5pt}{}{a}{b}"
    );
    let parsed =
        from_mathml(r#"<math><mfrac linethickness="2px"><mi>a</mi><mi>b</mi></mfrac></math>"#)
            .unwrap();
    for config in [Config::default(), pdf] {
        assert_eq!(
            parsed.to_latex_with(&config).unwrap(),
            r"\genfrac{}{}{1.50563pt}{}{a}{b}"
        );
    }
    // A rule beyond TeX's largest dimension is written as the default rule,
    // with a note, as it was before thicknesses were kept.
    for value in ["16384pt", "3000em"] {
        let parsed = from_mathml(&format!(
            r#"<math><mfrac linethickness="{value}"><mi>a</mi><mi>b</mi></mfrac></math>"#
        ))
        .unwrap();
        for config in [Config::default(), pdf] {
            let (latex, diagnostics) = mathema::write_expr_with_diagnostics(
                &parsed.expr(),
                mathema::Format::LaTeX,
                &config,
            )
            .unwrap();
            assert_eq!(latex, r"\genfrac{}{}{}{}{a}{b}", "{value}");
            assert!(
                diagnostics
                    .iter()
                    .any(|d| d.message.contains("largest dimension")),
                "{value}: {diagnostics:?}"
            );
        }
    }
    // The rule is spelled for the text size it is under: in its points
    // there, as an em under a size declaration is not the same in TeX
    // (a rounded quad) and KaTeX; and TeX's limit is checked at that size.
    let sized = |mathsize: &str, thickness: &str| {
        from_mathml(&format!(
            r#"<math><mstyle mathsize="{mathsize}"><mfrac linethickness="{thickness}"><mi>a</mi><mi>b</mi></mfrac></mstyle></math>"#
        ))
        .unwrap()
    };
    for (mathsize, thickness, latex) in [
        ("2.488em", ".25em", r"\Huge \genfrac{}{}{6.22pt}{}{a}{b}"),
        // 0.1 of `\Huge`'s 24.88pt quad.
        ("2.488em", ".1em", r"\Huge \genfrac{}{}{2.488pt}{}{a}{b}"),
        ("0.5em", "2000em", r"\tiny \genfrac{}{}{10000pt}{}{a}{b}"),
        ("0.5em", "2500em", r"\tiny \genfrac{}{}{12500pt}{}{a}{b}"),
        ("0.5em", ".25em", r"\tiny \genfrac{}{}{1.25pt}{}{a}{b}"),
        // 144pt exactly, not ten of `\Large`'s rounded quad.
        ("144%", "10em", r"\Large \genfrac{}{}{144pt}{}{a}{b}"),
        ("2.488em", "1pt", r"\Huge \genfrac{}{}{1.00375pt}{}{a}{b}"),
    ] {
        for config in [Config::default(), pdf] {
            let (written, diagnostics) = mathema::write_expr_with_diagnostics(
                &sized(mathsize, thickness).expr(),
                mathema::Format::LaTeX,
                &config,
            )
            .unwrap();
            assert_eq!(written, latex, "{mathsize} {thickness}");
            assert!(diagnostics.is_empty(), "{diagnostics:?}");
        }
    }
    // 800em is too large for TeX under `\Huge`, though not at the normal size.
    let (written, diagnostics) = mathema::write_expr_with_diagnostics(
        &sized("2.488em", "800em").expr(),
        mathema::Format::LaTeX,
        &pdf,
    )
    .unwrap();
    assert_eq!(written, r"\Huge \genfrac{}{}{}{}{a}{b}");
    assert!(
        diagnostics
            .iter()
            .any(|d| d.message.contains("largest dimension")),
        "{diagnostics:?}"
    );
    // A coefficient in `sp` above 32767 is read as TeX reads it.
    assert_eq!(
        from_latex(r"{a\above 32768.999999999999sp b}")
            .unwrap()
            .to_latex()
            .unwrap(),
        r"\genfrac{}{}{32768sp}{}{a}{b}"
    );
    // 18mu in a script is the script font's quad: 8.197pt, not 10pt, which
    // no decimal of ems (a multiple of 10sp) is.
    let script = from_latex(r"x^{\genfrac{}{}{18mu}{}{a}{b}}").unwrap();
    assert_eq!(
        script.to_latex_with(&pdf).unwrap(),
        r"x^{\genfrac{}{}{8.197pt}{}{a}{b}}"
    );
    // A multiple multiplies the font's rule at the fraction's own size:
    // 0.028em in a script; an em of MathML is the script font's.
    for (value, latex) in [
        ("200%", r"x^{\genfrac{}{}{0.56pt}{}{a}{b}}"),
        ("0.1em", r"x^{\genfrac{}{}{0.7pt}{}{a}{b}}"),
        ("2px", r"x^{\genfrac{}{}{1.50563pt}{}{a}{b}}"),
    ] {
        let input = format!(
            r#"<math><msup><mi>x</mi><mfrac linethickness="{value}"><mi>a</mi><mi>b</mi></mfrac></msup></math>"#
        );
        assert_eq!(
            from_mathml(&input).unwrap().to_latex().unwrap(),
            latex,
            "{value}"
        );
    }
}

/// A thickness keeps its effective width through every format that can
/// spell it: in a script, under a size command, in display style.
#[cfg(feature = "render")]
#[test]
fn every_spelling_keeps_the_effective_width() {
    let options = mathema::RenderOptions::default().with_font_size_px(10.0);
    let extent = |result: &mathema::ConvertResult| {
        let geometry = mathema::prepare_render(&result.expr(), &options)
            .unwrap()
            .geometry(&options)
            .unwrap();
        [geometry.width_px, geometry.baseline_px, geometry.depth_px]
    };
    let same = |what: &str, a: [f64; 3], b: [f64; 3]| {
        for (a, b) in a.into_iter().zip(b) {
            assert!((a - b).abs() < 1e-3, "{what}: {a} vs {b}");
        }
    };
    // The thickness of the fraction rule, the first rectangle drawn.
    let rule = |result: &mathema::ConvertResult| {
        let svg = result.to_svg().unwrap();
        let rect = svg.split("<rect").nth(1).unwrap().to_owned();
        rect.split("height=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .to_owned()
    };
    let pdf = Config::default().with_latex_profile(LatexProfile::PdfLaTeX);
    for input in [
        r"{\Huge{a\above 1pt b}}",
        r"{\Huge{a\above 1em b}}",
        r"x^{a\above 2pt b}",
        r"x^{a\above 0.2em b}",
        r"x^{\genfrac{}{}{18mu}{}{a}{b}}",
        r"x^{y^{\genfrac{}{}{9mu}{}{a}{b}}}",
        // A forced style is the rule's style too.
        r"x^{\genfrac{}{}{18mu}{0}{a}{b}}",
        r"x^{\genfrac{}{}{18mu}{1}{a}{b}}",
        r"\genfrac{}{}{18mu}{1}{a}{b}",
        r"\genfrac{}{}{1pc}{}{a}{b}",
        r"\genfrac{}{}{3sp}{}{a}{b}",
    ] {
        let parsed = from_latex(input).unwrap();
        let expected = extent(&parsed);
        let mathml = parsed.to_mathml().unwrap();
        let reread = from_mathml(&mathml).unwrap();
        assert_eq!(rule(&reread), rule(&parsed), "{input} via {mathml}");
        // MathML spells a forced style as an `mstyle`, which the renderer
        // shifts as a script a little differently, rule or not.
        if !input.contains("}{0}") && !input.contains("}{1}") {
            same(&format!("{input} via MathML"), extent(&reread), expected);
        }
        let standard = parsed
            .to_mathml_with_options(&mathema::MathmlOptions::standard())
            .unwrap();
        // Without the TeX length MathML keeps the rule, not TeX's
        // clearance.
        assert_eq!(
            rule(&from_mathml(&standard).unwrap()),
            rule(&parsed),
            "{input} via standard MathML {standard}"
        );
        let latex = parsed.to_latex_with(&pdf).unwrap();
        same(
            &format!("{input} via {latex}"),
            extent(&from_latex(&latex).unwrap()),
            expected,
        );
    }
    for (value, script) in [
        ("200%", true),
        ("0.1em", true),
        ("thick", false),
        ("3pt", true),
    ] {
        let input = if script {
            format!(
                r#"<math><msup><mi>x</mi><mfrac linethickness="{value}"><mi>a</mi><mi>b</mi></mfrac></msup></math>"#
            )
        } else {
            mfrac(value)
        };
        let parsed = from_mathml(&input).unwrap();
        let expected = extent(&parsed);
        let mathml = parsed.to_mathml().unwrap();
        same(value, extent(&from_mathml(&mathml).unwrap()), expected);
        // LaTeX clears a given rule by multiples of it: compare the rule.
        let latex = parsed.to_latex().unwrap();
        let back = from_latex(&latex).unwrap();
        assert_eq!(rule(&back), rule(&parsed), "{value}: {latex}");
    }
    // A positive MathML rule too thin to see stays a rule in TeX, whose
    // dimension scanning would make a short decimal zero.
    // The thinnest TeX rule stays one in MathML without the private TeX
    // length.
    let one_sp = from_latex(r"\genfrac{}{}{1sp}{}{a}{b}").unwrap();
    let standard = one_sp
        .to_mathml_with_options(&mathema::MathmlOptions::standard())
        .unwrap();
    let (kind, thickness) = fraction(&from_mathml(&standard).unwrap().expr().nodes).unwrap();
    assert_ne!(kind, FractionKind::NoBar, "{standard}");
    assert!(
        thickness.is_some_and(RuleThickness::draws_rule),
        "{standard}"
    );
    // A rule of exactly four scaled points is 4sp, where a short decimal
    // (`0.00001em`) would scan as 10sp.
    let exact = from_mathml(&mfrac("0.000006103515625em")).unwrap();
    let (latex, diagnostics) = exact.to_latex_with_diagnostics().unwrap();
    assert_eq!(latex, r"\genfrac{}{}{0.00006pt}{}{a}{b}");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    // In a script, 3/65536 of the script font's em is exactly 21sp, which
    // `0.00003em` (20sp) is not; TeX's printed `0.00032pt` is.
    let script = from_mathml(
        r#"<math><msup><mi>x</mi><mfrac linethickness="0.0000457763671875em"><mi>a</mi><mi>b</mi></mfrac></msup></math>"#,
    )
    .unwrap();
    for config in [Config::default(), pdf] {
        assert_eq!(
            mathema::write_expr(&script.expr(), mathema::Format::LaTeX, &config).unwrap(),
            r"x^{\genfrac{}{}{0.00032pt}{}{a}{b}}"
        );
    }
    // Standard MathML shows what TeX scans of a dimension, to half a scaled
    // point: TeX's `0.000008in` is 72sp, 0.0011 CSS points.
    let scanned = from_latex(r"{a\above 0.000008in b}")
        .unwrap()
        .to_mathml_with_options(&mathema::MathmlOptions::standard())
        .unwrap();
    assert!(scanned.contains(r#"linethickness="0.0011pt""#), "{scanned}");
    for value in ["0.000004em", "0.002%", "0.00002px", "0.00001pt"] {
        let parsed = from_mathml(&mfrac(value)).unwrap();
        let (kind, thickness) = fraction(&parsed.expr().nodes).unwrap();
        assert_ne!(kind, FractionKind::NoBar, "{value}");
        assert!(thickness.is_some_and(RuleThickness::draws_rule), "{value}");
        for config in [Config::default(), pdf] {
            let (latex, diagnostics) = mathema::write_expr_with_diagnostics(
                &parsed.expr(),
                mathema::Format::LaTeX,
                &config,
            )
            .unwrap();
            assert!(
                diagnostics.iter().any(|d| d.message.contains("sp")) == latex.contains("sp}"),
                "{value}: {latex} {diagnostics:?}"
            );
            let (kind, thickness) = latex_fraction(&latex);
            assert_ne!(kind, FractionKind::NoBar, "{value}: {latex}");
            assert!(
                thickness.is_some_and(RuleThickness::draws_rule),
                "{value}: {latex}"
            );
        }
    }
}

/// MathML writes its own units directly, and a TeX unit it lacks in ems
/// with the TeX length kept beside it for the reader.
#[test]
fn mathml_writer_and_reader_keep_the_thickness() {
    // The visible length is the one TeX scans, to half a scaled point:
    // TeX's `.1em` is 6554/65536 em, and its `2bp` 131563sp.
    let cases = [
        (
            r"\genfrac{}{}{2pt}{}{a}{b}",
            r#"<mfrac linethickness="1.99253pt" data-mathema-linethickness="2pt">"#,
        ),
        (
            r"{a\above 0.000008in b}",
            r#"<mfrac linethickness="0.0011pt" data-mathema-linethickness="0.000008in">"#,
        ),
        (
            r"\genfrac{}{}{.1em}{}{a}{b}",
            r#"<mfrac linethickness="0.100006em" data-mathema-linethickness="0.1em">"#,
        ),
        (
            r"\genfrac{}{}{1.5ex}{}{a}{b}",
            r#"<mfrac linethickness="0.6465em" data-mathema-linethickness="1.5ex">"#,
        ),
        // A TeX em is the text font's: in a script it is more of the
        // script font's ems.
        (
            r"x^{\genfrac{}{}{.1em}{}{a}{b}}",
            r#"<mfrac linethickness="0.142866em" data-mathema-linethickness="0.1em">"#,
        ),
        // A physical length stays one under a size change.
        (
            r"{\Huge{a\above 1pt b}}",
            r#"<mfrac linethickness="0.99626pt" data-mathema-linethickness="1pt">"#,
        ),
        (
            r"\genfrac{}{}{2bp}{}{a}{b}",
            r#"<mfrac linethickness="1.99999pt" data-mathema-linethickness="2bp">"#,
        ),
        (
            r"\genfrac{}{}{1mm}{}{a}{b}",
            r#"<mfrac linethickness="2.83463pt" data-mathema-linethickness="1mm">"#,
        ),
        (
            r"\genfrac{}{}{9mu}{}{a}{b}",
            r#"<mfrac linethickness="0.5em" data-mathema-linethickness="9mu">"#,
        ),
        (
            r"\genfrac{}{}{1pc}{}{a}{b}",
            r#"<mfrac linethickness="11.95517pt" data-mathema-linethickness="1pc">"#,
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
        Some((FractionKind::Normal, css(3, 1, LengthUnit::Px)))
    );
    // The marker is checked in the fraction's own style only: `2em` is how
    // a TeX `1em` is spelled in scriptscript, but this fraction is in text
    // style, so the edit wins.
    let edited = r#"<math><mfrac linethickness="2em" data-mathema-linethickness="1em"><mi>a</mi><mi>b</mi></mfrac></math>"#;
    assert_eq!(
        fraction(&from_mathml(edited).unwrap().expr().nodes),
        Some((FractionKind::Normal, css(2, 1, LengthUnit::Em)))
    );
    // In scriptscript the same pair is the TeX length.
    let nested = r#"<math><msup><mi>x</mi><msup><mi>y</mi><mfrac linethickness="2em" data-mathema-linethickness="1em"><mi>a</mi><mi>b</mi></mfrac></msup></msup></math>"#;
    assert!(
        from_mathml(nested)
            .unwrap()
            .to_latex()
            .unwrap()
            .contains("{1em}"),
        "{nested}"
    );
    // A marker beyond TeX's largest dimension is ignored: TeX could not
    // read it. A negative one TeX can read is kept beside a zero rule.
    let pdf = Config::default().with_latex_profile(LatexProfile::PdfLaTeX);
    // A math dimension is bounded in math units, as TeX bounds it.
    let katex = Config::default().with_latex_profile(LatexProfile::KaTeX);
    for (marker, latex) in [
        ("-20000pt", r"\genfrac{}{}{0pt}{}{a}{b}"),
        ("-20000mu", r"\genfrac{}{}{0pt}{}{a}{b}"),
        ("-16384mu", r"\genfrac{}{}{0pt}{}{a}{b}"),
        ("-1pt", r"\genfrac{}{}{-1pt}{}{a}{b}"),
    ] {
        let xml = format!(
            r#"<math><mfrac linethickness="0" data-mathema-linethickness="{marker}"><mi>a</mi><mi>b</mi></mfrac></math>"#
        );
        let parsed = from_mathml(&xml).unwrap();
        for config in [Config::default(), pdf, katex] {
            assert_eq!(
                mathema::write_expr(&parsed.expr(), mathema::Format::LaTeX, &config).unwrap(),
                latex,
                "{marker}"
            );
        }
    }
    // A marker is scanned and bounded at the fraction's text size: under
    // `\Huge` -800em is too large for TeX, and the visible zero stays.
    let huge = |visible: &str, marker: &str| {
        let xml = format!(
            r#"<math><mstyle mathsize="248.8%"><mfrac linethickness="{visible}" data-mathema-linethickness="{marker}"><mi>a</mi><mi>b</mi></mfrac></mstyle></math>"#
        );
        fraction(&from_mathml(&xml).unwrap().expr().nodes)
    };
    assert_eq!(huge("0", "-800em"), Some((FractionKind::NoBar, None)));
    assert!(matches!(
        huge("0", "-600em"),
        Some((FractionKind::Normal, Some(RuleThickness::Length { .. })))
    ));
    // `1em` there is 1630536sp, 1.3sp from `1.000001em`.
    assert!(matches!(
        huge("1.000001em", "1em"),
        Some((_, Some(RuleThickness::Css { .. })))
    ));
    assert!(matches!(
        huge("1em", "1em"),
        Some((_, Some(RuleThickness::Length { .. })))
    ));
    // The digits are scanned as TeX scans them: `0.9999999999sp` is 0sp,
    // no rule beside a visible one.
    for (marker, visible) in [
        ("0.9999999999sp", "0.00002pt"),
        ("32.999999999999sp", ".00051pt"),
    ] {
        let xml = format!(
            r#"<math><mfrac linethickness="{visible}" data-mathema-linethickness="{marker}"><mi>a</mi><mi>b</mi></mfrac></math>"#
        );
        assert!(
            matches!(
                fraction(&from_mathml(&xml).unwrap().expr().nodes),
                Some((_, Some(RuleThickness::Css { .. })))
            ),
            "{marker} beside {visible}"
        );
    }
    // A marked `px` whose big points do not fit a fraction is written in
    // points, the rule it is, without a note.
    let xml = r#"<math><mfrac linethickness="1073.741823px" data-mathema-linethickness="1073.741823px"><mi>a</mi><mi>b</mi></mfrac></math>"#;
    let parsed = from_mathml(xml).unwrap();
    for config in [Config::default(), pdf] {
        let (latex, diagnostics) =
            mathema::write_expr_with_diagnostics(&parsed.expr(), mathema::Format::LaTeX, &config)
                .unwrap();
        assert!(
            latex.starts_with(r"\genfrac{}{}{808.") && latex.ends_with(r"pt}{}{a}{b}"),
            "{latex}"
        );
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }
    // The largest math dimension TeX holds is kept for KaTeX.
    let largest = from_mathml(
        r#"<math><mfrac linethickness="0" data-mathema-linethickness="-16383.99999mu"><mi>a</mi><mi>b</mi></mfrac></math>"#,
    )
    .unwrap();
    assert_eq!(
        mathema::write_expr(&largest.expr(), mathema::Format::LaTeX, &katex).unwrap(),
        r"\genfrac{}{}{-16383.99999mu}{}{a}{b}"
    );
    // Absolute lengths are compared by their size: each of these is the
    // `0.1in` the marker was written for, so the TeX length stays.
    // Equal sizes whose fractions do not fit 32 bits are compared exactly.
    for (marker, visible) in [
        ("0.1in", "0.1in"),
        ("0.1in", "9.6px"),
        ("0.1in", "7.2pt"),
        ("0.1in", "0.254cm"),
        ("0.1in", "2.54mm"),
        ("0.1in", "0.6pc"),
        ("0.300001in", "28.800096px"),
        ("0.300001in", "21.600072pt"),
        ("0.300001in", "0.76200254cm"),
        // What TeX scans of `0.1in` (473657sp), as the writer spells it.
        ("0.1in", "7.20043pt"),
    ] {
        let xml = format!(
            r#"<math display="block"><mfrac linethickness="{visible}" data-mathema-linethickness="{marker}"><mi>a</mi><mi>b</mi></mfrac></math>"#
        );
        let Some((FractionKind::Normal, Some(RuleThickness::Length { unit, .. }))) =
            fraction(&from_mathml(&xml).unwrap().expr().nodes)
        else {
            panic!("{marker} beside {visible} was not kept");
        };
        assert_eq!(unit, LengthUnit::In, "{visible}");
    }
    // A marker is not kept beside another length, or one of another kind.
    for (marker, visible) in [("0.1in", "7.3pt"), ("0.1in", "0.7em"), ("1em", "10pt")] {
        let xml = format!(
            r#"<math><mfrac linethickness="{visible}" data-mathema-linethickness="{marker}"><mi>a</mi><mi>b</mi></mfrac></math>"#
        );
        assert!(
            matches!(
                fraction(&from_mathml(&xml).unwrap().expr().nodes),
                Some((_, Some(RuleThickness::Css { .. })))
            ),
            "{marker} beside {visible}"
        );
    }
    // A spelling of the same number keeps the TeX length, in display style
    // too.
    for math in ["<math>", r#"<math display="block">"#] {
        let respelled = format!(
            r#"{math}<mfrac linethickness="1.0em" data-mathema-linethickness="1em"><mi>a</mi><mi>b</mi></mfrac></math>"#
        );
        let original = format!(
            r#"{math}<mfrac linethickness="1em" data-mathema-linethickness="1em"><mi>a</mi><mi>b</mi></mfrac></math>"#
        );
        assert_eq!(
            fraction(&from_mathml(&respelled).unwrap().expr().nodes),
            fraction(&from_mathml(&original).unwrap().expr().nodes),
            "{math}"
        );
        assert_eq!(
            fraction(&from_mathml(&original).unwrap().expr().nodes),
            Some((FractionKind::Normal, length(1, 1, LengthUnit::Em))),
            "{math}"
        );
    }
}

#[test]
fn mathml_reader_reads_lengths_percentages_and_names() {
    let cases = [
        ("2px", css(2, 1, LengthUnit::Px)),
        ("1pt", css(1, 1, LengthUnit::Bp)),
        ("1pc", css(12, 1, LengthUnit::Bp)),
        ("0.5em", css(1, 2, LengthUnit::Em)),
        ("2ex", css(2, 1, LengthUnit::Ex)),
        ("1in", css(1, 1, LengthUnit::In)),
        // MathML 3's named lengths, in eighteenths of an em as MathJax drew
        // them.
        ("thinmathspace", css(3, 18, LengthUnit::Em)),
        ("veryverythickmathspace", css(7, 18, LengthUnit::Em)),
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
    // Multiples of the default rule (0.04em in text style) in LaTeX: in
    // points as TeX prints them where no decimal of ems scans to the rule.
    for (value, latex) in [
        ("200%", r"\genfrac{}{}{0.8pt}{}{a}{b}"),
        ("thin", r"\genfrac{}{}{0.2pt}{}{a}{b}"),
        ("thick", r"\genfrac{}{}{0.8pt}{}{a}{b}"),
        ("thinmathspace", r"\genfrac{}{}{1.66667pt}{}{a}{b}"),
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
    // An `mstyle` sets the thickness of the fractions in it (MathML 3); a
    // fraction's own wins.
    let parsed = from_mathml(
        r#"<math><mstyle linethickness="2px"><mfrac><mi>a</mi><mi>b</mi></mfrac><mfrac linethickness="thick"><mi>c</mi><mi>d</mi></mfrac></mstyle><mfrac><mi>e</mi><mi>f</mi></mfrac></math>"#,
    )
    .unwrap();
    let mut fractions = Vec::new();
    fn collect(nodes: &[MathNode], out: &mut Vec<Option<RuleThickness>>) {
        for node in nodes {
            match node {
                MathNode::Fraction { thickness, .. } => out.push(*thickness),
                MathNode::Row(children) | MathNode::Styled(_, children) => collect(children, out),
                _ => {},
            }
        }
    }
    collect(&parsed.expr().nodes, &mut fractions);
    assert_eq!(
        fractions,
        [css(2, 1, LengthUnit::Px), Some(RuleThickness::Thick), None],
        "{:?}",
        parsed.expr()
    );
}

/// A MathML rule clears the numerator and the denominator by the font's
/// gap minima (MathML Core), not by multiples of itself as `\genfrac`.
#[cfg(feature = "render")]
#[test]
fn mathml_rules_clear_by_the_font_gaps() {
    let options = mathema::RenderOptions::default()
        .with_font_size_px(10.0)
        .with_display_mode(true);
    let height = |result: mathema::ConvertResult| {
        let geometry = mathema::prepare_render(&result.expr(), &options)
            .unwrap()
            .geometry(&options)
            .unwrap();
        geometry.baseline_px + geometry.depth_px
    };
    let display = |value: &str| {
        format!(
            r#"<math display="block"><mfrac linethickness="{value}"><mi>a</mi><mi>b</mi></mfrac></math>"#
        )
    };
    let mathml = height(from_mathml(&display("3pt")).unwrap());
    let tex = height(from_latex(r"\displaystyle\genfrac{}{}{3bp}{}{a}{b}").unwrap());
    let default = height(from_mathml(&display("medium")).unwrap());
    // TeX clears 3bp by 9bp on each side; MathML by the 0.12em gap.
    assert!(tex > mathml + 1.0, "{tex} vs {mathml}");
    assert!(mathml >= default, "{mathml} vs {default}");

    // The gaps are the font's at the fraction's own size, also in scripts:
    // Latin Modern Math's FractionNumeratorGapMin and
    // FractionDenominatorGapMin are 0.04em, 70% and 50% of it in a script
    // and a scriptscript, and the display gaps 0.12em.
    use mathema::render::layout::{BoxKind, LayoutBox, layout_expr};
    /// The gaps above and below the first fraction rule, and the rule, in
    /// ems.
    fn gaps(layout: &LayoutBox) -> Option<(f64, f64, f64)> {
        let (BoxKind::HBox { children, .. } | BoxKind::VBox { children, .. }) = &layout.kind else {
            return None;
        };
        if let BoxKind::VBox { .. } = layout.kind
            && let [num, den, rule] = children.as_slice()
            && let BoxKind::Rule { thickness, .. } = rule.layout.kind
        {
            let above = num.dy - num.layout.depth - (rule.dy + thickness / 2.0);
            let below = (rule.dy - thickness / 2.0) - (den.dy + den.layout.height);
            return Some((above, below, thickness));
        }
        children.iter().find_map(|child| gaps(&child.layout))
    }
    let options = mathema::RenderOptions::default();
    // A multiple multiplies the font's FractionRuleThickness, 0.04em, at
    // the fraction's own size.
    for (value, wrap, gap, rule) in [
        ("1em", "", 0.12, 1.0),
        ("1em", "msup", 0.04 * 0.7, 0.7),
        ("1em", "msupsup", 0.04 * 0.5, 0.5),
        ("100%", "", 0.12, 0.04),
        ("100%", "msup", 0.04 * 0.7, 0.04 * 0.7),
        ("100%", "msupsup", 0.04 * 0.5, 0.04 * 0.5),
        ("200%", "msup", 0.04 * 0.7, 0.08 * 0.7),
        ("thick", "msupsup", 0.04 * 0.5, 0.08 * 0.5),
        ("1em", "mstyle", 0.12 * 0.7, 0.7),
        ("3px", "msup", 0.04 * 0.7, f64::NAN),
    ] {
        let fraction = format!(r#"<mfrac linethickness="{value}"><mi>a</mi><mi>b</mi></mfrac>"#);
        let body = match wrap {
            "msup" => format!("<msup><mi>x</mi>{fraction}</msup>"),
            "msupsup" => format!("<msup><mi>x</mi><msup><mi>y</mi>{fraction}</msup></msup>"),
            // Display style at script size: the display gaps, scaled.
            "mstyle" => {
                format!(r#"<msup><mi>x</mi><mstyle displaystyle="true">{fraction}</mstyle></msup>"#)
            },
            _ => fraction,
        };
        let display = if wrap.is_empty() { "block" } else { "inline" };
        let input = format!(r#"<math display="{display}">{body}</math>"#);
        let expr = from_mathml(&input).unwrap().expr();
        let style = if wrap.is_empty() {
            mathema::ast::style::MathStyle::Display
        } else {
            mathema::ast::style::MathStyle::Text
        };
        let (above, below, thickness) =
            gaps(&layout_expr(&expr, style, &options).unwrap()).unwrap();
        // (A physical length's rule is checked elsewhere.)
        assert!(
            rule.is_nan() || (thickness - rule).abs() < 1e-9,
            "{input}: rule {thickness} vs {rule}"
        );
        // The parts clear the rule by at least the gap, and exactly by it
        // when the rule is thick enough to push them.
        for measured in [above, below] {
            if value.ends_with('%') || value == "thick" {
                assert!(measured >= gap - 1e-9, "{input}: {measured} vs {gap}");
            } else {
                assert!(
                    (measured - gap).abs() < 1e-9,
                    "{input}: {measured} vs {gap}"
                );
            }
        }
    }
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
