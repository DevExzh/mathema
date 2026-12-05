//! TeX's delimited generalized fractions (`\overwithdelims`,
//! `\atopwithdelims`, `\abovewithdelims`) and the null delimiter `.` read as
//! the equivalent `\genfrac`.

use mathema::{Config, Strictness};
use mathema::{from_latex, from_mathml};

fn latex(input: &str) -> String {
    from_latex(input).unwrap().to_latex().unwrap()
}

fn mathml(input: &str) -> String {
    from_latex(input).unwrap().to_mathml().unwrap()
}

/// MathML without the private attributes that tell a `\genfrac`'s
/// delimiters from `\left`…`\right`.
fn standard_mathml(input: &str) -> String {
    from_latex(input)
        .unwrap()
        .to_mathml_with_options(&mathema::MathmlOptions::standard())
        .unwrap()
}

/// Infix forms preserve the same mathematical content as their amsmath spelling.
/// A ruled amsmath fraction also records its distinct delimiter sizing.
#[test]
fn withdelims_reads_as_genfrac() {
    let cases = [
        (r"{a \overwithdelims() b}", r"\genfrac(){}{}{a}{b}"),
        (r"{a\overwithdelims\{\}b}", r"\genfrac\{\}{}{}{a}{b}"),
        (r"{a \overwithdelims ( ) b}", r"\genfrac(){}{}{a}{b}"),
        (
            r"{a \overwithdelims\langle\rangle b}",
            r"\genfrac\langle\rangle{}{}{a}{b}",
        ),
        (r"{a \overwithdelims<> b}", r"\genfrac<>{}{}{a}{b}"),
        (r"{a \atopwithdelims[] b}", r"\genfrac[]{0pt}{}{a}{b}"),
        (r"{n \atopwithdelims() k}", r"\binom{n}{k}"),
        (r"{n \atopwithdelims() k}", r"{n \choose k}"),
        (
            r"{a \abovewithdelims\{\} 0pt b}",
            r"\genfrac\{\}{0pt}{}{a}{b}",
        ),
        (r"{a \abovewithdelims[] 0.0em b}", r"{a \brack b}"),
        (
            r"{a \abovewithdelims\{\} 2pt b}",
            r"\genfrac\{\}{2pt}{}{a}{b}",
        ),
        (r"{a \overwithdelims.) b}", r"\genfrac.){}{}{a}{b}"),
        (r"{a \overwithdelims.. b}", r"{a \over b}"),
        (r"{a \atopwithdelims.. b}", r"{a \atop b}"),
        (r"{a \abovewithdelims|. 0pt b}", r"\genfrac|.{0pt}{}{a}{b}"),
        (r"x+a \overwithdelims() b", r"\genfrac(){}{}{x+a}{b}"),
    ];
    for (input, equivalent) in cases {
        let parsed = from_latex(input).unwrap_or_else(|e| panic!("{input}: {e}"));
        if equivalent.contains("{}{}{") || equivalent.contains("{2pt}") {
            assert_eq!(
                standard_mathml(input),
                standard_mathml(equivalent),
                "{input}"
            );
        } else {
            assert_eq!(
                parsed.expr(),
                from_latex(equivalent).unwrap().expr(),
                "{input}"
            );
        }
        assert!(
            !parsed.to_mathml().unwrap().contains("__infix"),
            "{input}: marker leaked"
        );
    }
}

/// The LaTeX writer writes them back stably, without the infix form.
#[test]
fn withdelims_latex_round_trip() {
    let cases = [
        (r"{a \overwithdelims() b}", r"\left( \frac{a}{b} \right)"),
        (r"{a \atopwithdelims[] b}", r"\genfrac[]{0pt}{}{a}{b}"),
        (r"{a \atopwithdelims() b}", r"\binom{a}{b}"),
        (
            r"{a \abovewithdelims\{\} 2pt b}",
            r"\left\{ \genfrac{}{}{2pt}{}{a}{b} \right\}",
        ),
        (
            r"{a \abovewithdelims\{\} 0pt b}",
            r"\genfrac\{\}{0pt}{}{a}{b}",
        ),
        (r"{a \overwithdelims.) b}", r"\left. \frac{a}{b} \right)"),
        (r"{a \atopwithdelims.. b}", r"\genfrac{}{}{0pt}{}{a}{b}"),
        (
            r"x^{a \overwithdelims<> b}",
            r"x^{\left\langle \frac{a}{b} \right\rangle}",
        ),
    ];
    for (input, expected) in cases {
        let written = latex(input);
        assert_eq!(written, expected, "input: {input}");
        assert_eq!(latex(&written), written, "unstable: {input}");
        assert_eq!(
            from_latex(&written).unwrap().expr(),
            from_latex(input).unwrap().expr(),
            "AST changed: {input}"
        );
    }
}

/// MathML: `<mfrac>` (barless with `linethickness="0"`) between fences.
#[test]
fn withdelims_mathml() {
    let cases = [
        (
            r"{a \overwithdelims() b}",
            r#"<mrow><mo fence="true">(</mo><mfrac><mi>a</mi><mi>b</mi></mfrac><mo fence="true">)</mo></mrow>"#,
        ),
        (
            r"{a \atopwithdelims[] b}",
            r#"<mrow><mo fence="true">[</mo><mfrac linethickness="0"><mi>a</mi><mi>b</mi></mfrac><mo fence="true">]</mo></mrow>"#,
        ),
        (
            r"{a \abovewithdelims\{\} 0pt b}",
            r#"<mrow><mo fence="true">{</mo><mfrac linethickness="0"><mi>a</mi><mi>b</mi></mfrac><mo fence="true">}</mo></mrow>"#,
        ),
        (
            r"{a \atopwithdelims.. b}",
            r#"<mfrac linethickness="0"><mi>a</mi><mi>b</mi></mfrac>"#,
        ),
    ];
    for (input, expected) in cases {
        let out = mathml(input);
        assert!(out.contains(expected), "{input}: {out}");
        // Reading that MathML back keeps the fences and the (missing) rule.
        assert_eq!(
            from_mathml(&out).unwrap().to_latex().unwrap(),
            latex(input),
            "{input}"
        );
    }
}

/// `.` in a `\genfrac` delimiter slot is the null delimiter, not a period.
#[test]
fn genfrac_dot_is_the_null_delimiter() {
    let cases = [
        (r"\genfrac{.}{.}{}{}{a}{b}", r"\frac{a}{b}"),
        (r"\genfrac..{0pt}{}{a}{b}", r"\genfrac{}{}{0pt}{}{a}{b}"),
        // Beside another delimiter `{}` is no argument to amsmath's
        // `\genfrac` (TeX reads the next token as the delimiter): `.` is.
        (r"\genfrac.){}{}{a}{b}", r"\genfrac{.}{)}{}{}{a}{b}"),
        (r"\genfrac{(}{.}{}{}{a}{b}", r"\genfrac{(}{.}{}{}{a}{b}"),
        (r"\genfrac{(}{}{}{}{a}{b}", r"\genfrac{(}{.}{}{}{a}{b}"),
        (
            r"\genfrac{.}{]}{0pt}{}{a}{b}",
            r"\left. \genfrac{}{}{0pt}{}{a}{b} \right]",
        ),
    ];
    for (input, expected) in cases {
        let written = latex(input);
        assert_eq!(written, expected, "input: {input}");
        assert_eq!(latex(&written), written, "unstable: {input}");
        assert!(!mathml(input).contains("<mo>.</mo>"), "{input}");
        assert!(
            !mathml(input).contains(r#"<mo fence="true">.</mo>"#),
            "{input}"
        );
    }
    assert_eq!(
        standard_mathml(r"\genfrac.){}{}{a}{b}"),
        standard_mathml(r"\left. \frac{a}{b} \right)")
    );
}

/// `\above` and `\abovewithdelims` keep a nonzero thickness, as `\genfrac`
/// does, without a warning; a zero one is barless.
#[test]
fn above_custom_thickness_is_kept_like_genfrac() {
    let mut lenient = Config::default();
    lenient.strictness = Strictness::Lenient;
    for (input, linethickness) in [
        (
            r"{a \above 2pt b}",
            r#"<mfrac linethickness="1.99253pt" data-mathema-linethickness="2pt">"#,
        ),
        (
            r"{a \abovewithdelims() 1.5em b}",
            r#"<mfrac linethickness="1.5em" data-mathema-linethickness="1.5em">"#,
        ),
        (
            r"\genfrac{}{}{2pt}{}{a}{b}",
            r#"<mfrac linethickness="1.99253pt" data-mathema-linethickness="2pt">"#,
        ),
    ] {
        for parsed in [
            from_latex(input).unwrap(),
            mathema::from_latex_with(input, &lenient).unwrap(),
        ] {
            assert!(
                parsed.diagnostics().is_empty(),
                "{input}: {:?}",
                parsed.diagnostics()
            );
            let mathml = parsed.to_mathml().unwrap();
            assert!(mathml.contains(linethickness), "{input}: {mathml}");
        }
    }
    for input in [r"{a \above 0pt b}", r"{a \abovewithdelims() 0pt b}"] {
        let parsed = from_latex(input).unwrap();
        assert!(parsed.diagnostics().is_empty(), "{input}");
        assert!(
            parsed.to_mathml().unwrap().contains(r#"linethickness="0""#),
            "{input}"
        );
    }
}

/// A missing delimiter is an error in strict mode (TeX: "Missing
/// delimiter"), never a leaked marker.
#[test]
fn withdelims_needs_two_delimiters() {
    for input in [r"{a \overwithdelims b}", r"{a \atopwithdelims( b}"] {
        assert!(from_latex(input).is_err(), "{input}");
    }
}

/// A large operator is the same `\genfrac` delimiter bare or in a group, so
/// the written `{∫}` reads back as the delimiter it was.
#[test]
fn genfrac_operator_delimiter_is_kept_in_a_group() {
    for input in [
        r"\genfrac{}{\int}{}{}ab",
        r"\genfrac{}\int{}{}ab",
        r"\genfrac{}{∫}{}{}ab",
    ] {
        let once = latex(input);
        assert_eq!(once, r"\genfrac{}{∫}{}{}{a}{b}", "{input}");
        assert_eq!(latex(&once), once, "{input}");
    }
    // An operator with limits is no delimiter.
    assert_eq!(latex(r"\genfrac{}{\int_0}{}{}ab"), r"\frac{a}{b}");
}

/// A quote or a superscript digit is no `\genfrac` delimiter either (TeX has
/// no delimiter code for it). Spelled in the delimiter group it would read
/// back as a script, so one from another format is written in `\left`…
/// `\right` instead.
#[test]
fn genfrac_quote_or_script_digit_is_no_delimiter() {
    use mathema::ast::normalize::normalize_compact_expr;
    use mathema::reader::Reader;
    use mathema::reader::latex::LatexReader;
    use mathema::writer::Writer;
    use mathema::writer::latex::LatexWriter;
    // The path `fuzz_latex_roundtrip` checks.
    let raw = |source: &str| {
        let config = Config::default();
        let mut parsed = LatexReader::parse_compact(source, &config).unwrap();
        normalize_compact_expr(&mut parsed.expr).unwrap();
        LatexWriter::write_compact(&parsed.expr, &config).unwrap()
    };
    for input in [
        r"\genfrac{}{\textquotesingle}{}{}{a}{b}",
        r"\genfrac{}{\textthreesuperior}{}{}ab",
        r"\genfrac{\textquotesingle}{}{}{}ab",
    ] {
        assert_eq!(raw(input), r"\frac{a}{b}", "{input}");
        assert_eq!(latex(input), r"\frac{a}{b}", "{input}");
    }
    for close in ["'", "³"] {
        let source = format!(
            "<math><mfenced open=\"(\" close=\"{close}\"><mfrac data-mathema-fraction=\"delimited\"><mi>a</mi><mi>b</mi></mfrac></mfenced></math>"
        );
        let once = from_mathml(&source).unwrap().to_latex().unwrap();
        assert!(!once.contains(r"\genfrac"), "{close}: {once}");
        assert_eq!(raw(&once), once, "{close}");
    }
}

/// A `\genfrac` delimiter is what TeX takes as one (a character with a
/// delimiter code, or a `\delimiter` control sequence) or what KaTeX draws on
/// that side. Anything else pdfLaTeX reports as "Missing delimiter (.
/// inserted)" and KaTeX drops: it is read as no delimiter, with a warning,
/// in strict mode too.
#[test]
fn genfrac_delimiters_are_those_tex_or_katex_takes() {
    use mathema::ast::normalize::normalize_compact_expr;
    use mathema::reader::Reader;
    use mathema::reader::latex::LatexReader;
    use mathema::writer::Writer;
    use mathema::writer::latex::LatexWriter;
    let raw = |source: &str| {
        let config = Config::default();
        let mut parsed = LatexReader::parse_compact(source, &config).unwrap();
        normalize_compact_expr(&mut parsed.expr).unwrap();
        LatexWriter::write_compact(&parsed.expr, &config).unwrap()
    };
    let warned = |input: &str| {
        let (_, diagnostics) = mathema::convert_with_config_and_diagnostics(
            input,
            mathema::Format::LaTeX,
            mathema::Format::LaTeX,
            &Config::default(),
        )
        .unwrap();
        diagnostics
            .iter()
            .any(|d| d.message.contains("is not a delimiter"))
    };
    for token in [
        r"\textdagger",
        r"\textregistered",
        r"\textquoteright",
        r"\textdegree",
        r"\textbar",
        r"\textless",
        r"\textbackslash",
        r"\dagger",
        r"\mid",
        r"\setminus",
        r"\colon",
        r"\lt",
        "+",
        "=",
        "!",
        ";",
        "†",
        "‖",
    ] {
        for (input, written) in [
            (
                format!(r"\genfrac{{{token}}}{{)}}{{}}{{}}{{a}}{{b}}"),
                r"\genfrac{.}{)}{}{}{a}{b}",
            ),
            (
                format!(r"\genfrac{{(}}{{{token}}}{{}}{{}}{{a}}{{b}}"),
                r"\genfrac{(}{.}{}{}{a}{b}",
            ),
        ] {
            assert_eq!(latex(&input), written, "{input}");
            assert_eq!(raw(&input), written, "{input}");
            assert_eq!(latex(written), written, "{input}");
            assert_eq!(mathml(&input), mathml(written), "{input}");
            assert!(warned(&input), "{input}");
        }
    }
    for (input, written) in [
        (
            r"\genfrac{\arrowvert}{\bracevert}{}{}{a}{b}",
            r"\genfrac{\arrowvert}{\bracevert}{}{}{a}{b}",
        ),
        (
            r"\genfrac{\Arrowvert}{\backslash}{}{}{a}{b}",
            r"\genfrac{\|}{\backslash}{}{}{a}{b}",
        ),
        (
            r"\genfrac{<}{>}{}{}{a}{b}",
            r"\genfrac{\langle}{\rangle}{}{}{a}{b}",
        ),
        (
            r"\genfrac{\lgroup}{\rmoustache}{}{}{a}{b}",
            r"\genfrac{\lgroup}{\rmoustache}{}{}{a}{b}",
        ),
        (
            r"\genfrac{\ulcorner}{\Uparrow}{}{}{a}{b}",
            r"\genfrac{\ulcorner}{\Uparrow}{}{}{a}{b}",
        ),
        (r"\genfrac{)}{/}{}{}{a}{b}", r"\genfrac{)}{/}{}{}{a}{b}"),
        (
            r"\genfrac{|}{\lbrack}{}{}{a}{b}",
            r"\genfrac{|}{[}{}{}{a}{b}",
        ),
        // KaTeX draws its opening brackets on the left, closing ones on the
        // right, and drops them on the other side, where TeX takes none.
        (
            r"\genfrac{⌊}{⟩}{}{}{a}{b}",
            r"\genfrac{\lfloor}{\rangle}{}{}{a}{b}",
        ),
        (r"\genfrac{⟩}{⌊}{}{}{a}{b}", r"\frac{a}{b}"),
    ] {
        assert_eq!(latex(input), written, "{input}");
        assert_eq!(raw(input), written, "{input}");
        assert_eq!(latex(written), written, "{input}");
        assert_eq!(mathml(input), mathml(written), "{input}");
    }
    assert!(!warned(r"\genfrac{\bracevert}{.}{}{}{a}{b}"));
    // A fraction from another format between other glyphs is written with
    // `\left`…`\right`.
    let source = "<math><mfenced open=\"†\" close=\")\"><mfrac data-mathema-fraction=\"delimited\"><mi>a</mi><mi>b</mi></mfrac></mfenced></math>";
    let once = from_mathml(source).unwrap().to_latex().unwrap();
    assert!(!once.contains(r"\genfrac"), "{once}");
    assert_eq!(raw(&once), once);
}

/// A `\genfrac` between delimiters, whose delimiters TeX sizes as a
/// fraction's, stays one through MathML, apart from the same fraction in
/// `\left`…`\right`, with or without a rule thickness.
#[cfg(feature = "render")]
/// TeX skips `\relax` before a delimiter, and so does the reader: every
/// delimiter `\genfrac` takes is the same delimiter after it, braced or bare,
/// and none is read as the null delimiter or reported as no delimiter.
#[test]
fn genfrac_delimiter_after_relax_is_kept() {
    let warned = |input: &str| {
        let (_, diagnostics) = mathema::convert_with_config_and_diagnostics(
            input,
            mathema::Format::LaTeX,
            mathema::Format::LaTeX,
            &Config::default(),
        )
        .unwrap();
        diagnostics
            .iter()
            .any(|d| d.message.contains("is not a delimiter"))
    };
    for (input, written) in [
        (
            r"\genfrac{\relax\langle}{\relax\rangle}{}{}{a}{b}",
            r"\genfrac{\langle}{\rangle}{}{}{a}{b}",
        ),
        (
            r"\genfrac{\relax \langle}{.}{}{}{a}{b}",
            r"\genfrac{\langle}{.}{}{}{a}{b}",
        ),
        (
            r"\genfrac{\relax\lvert}{\relax \rvert}{}{}{a}{b}",
            r"\genfrac{|}{|}{}{}{a}{b}",
        ),
        (
            r"\genfrac{\relax\{}{\relax\}}{}{}{a}{b}",
            r"\genfrac{\{}{\}}{}{}{a}{b}",
        ),
        (
            r"\genfrac{\relax\arrowvert}{\relax\bracevert}{}{}{a}{b}",
            r"\genfrac{\arrowvert}{\bracevert}{}{}{a}{b}",
        ),
    ] {
        assert_eq!(latex(input), written, "{input}");
        assert_eq!(latex(written), written, "{input}");
        assert_eq!(mathml(input), mathml(written), "{input}");
        assert!(!warned(input), "{input}");
    }
    const BOTH: [&str; 39] = [
        "{",
        "}",
        "|",
        "lbrace",
        "rbrace",
        "lbrack",
        "rbrack",
        "langle",
        "rangle",
        "lfloor",
        "rfloor",
        "lceil",
        "rceil",
        "vert",
        "Vert",
        "lvert",
        "rvert",
        "lVert",
        "rVert",
        "backslash",
        "uparrow",
        "downarrow",
        "updownarrow",
        "Uparrow",
        "Downarrow",
        "Updownarrow",
        "lgroup",
        "rgroup",
        "lmoustache",
        "rmoustache",
        "arrowvert",
        "Arrowvert",
        "bracevert",
        "ulcorner",
        "urcorner",
        "llcorner",
        "lrcorner",
        "llbracket",
        "rrbracket",
    ];
    let sides = BOTH
        .iter()
        .flat_map(|name| [(*name, true), (*name, false)])
        .chain([("lparen", true), ("rparen", false)]);
    for (name, left) in sides {
        let at = |argument: &str| {
            if left {
                format!(r"\genfrac{argument}.{{}}{{}}{{a}}{{b}}")
            } else {
                format!(r"\genfrac.{argument}{{}}{{}}{{a}}{{b}}")
            }
        };
        let plain = latex(&at(&format!(r"{{\{name}}}")));
        assert_ne!(plain, latex(&at(".")), "{name}");
        for argument in [
            format!(r"\{name}"),
            format!(r"{{ \{name} }}"),
            format!(r"{{\relax\{name}}}"),
            format!(r"{{\relax \relax \{name}}}"),
        ] {
            let input = at(&argument);
            assert_eq!(latex(&input), plain, "{input}");
            assert!(!warned(&input), "{input}");
        }
    }
}

#[test]
fn delimited_genfrac_keeps_its_delimiter_sizing_through_mathml() {
    let options = mathema::RenderOptions::default()
        .with_font_size_px(10.0)
        .with_display_mode(true);
    let width = |result: &mathema::ConvertResult| {
        mathema::prepare_render(&result.expr(), &options)
            .unwrap()
            .geometry(&options)
            .unwrap()
            .width_px
    };
    for input in [
        r"\genfrac(){1em}{}ab",
        r"\genfrac(){}{}ab",
        r"\genfrac[]{1pt}{0}ab",
        r"x^{\genfrac(){0.4em}{}ab}",
        r"\left(\frac ab\right)",
    ] {
        let parsed = from_latex(input).unwrap();
        let back = from_mathml(&parsed.to_mathml().unwrap()).unwrap();
        assert_eq!(back.expr(), parsed.expr(), "{input}");
        assert!(
            (width(&back) - width(&parsed)).abs() < 1e-9,
            "{input}: {} vs {}",
            width(&back),
            width(&parsed)
        );
    }
}
