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
        (r"{a \overwithdelims() b}", r"\genfrac{(}{)}{}{}{a}{b}"),
        (r"{a \atopwithdelims[] b}", r"\genfrac[]{0pt}{}{a}{b}"),
        (r"{a \atopwithdelims() b}", r"\binom{a}{b}"),
        (
            r"{a \abovewithdelims\{\} 2pt b}",
            r"\genfrac{\{}{\}}{2pt}{}{a}{b}",
        ),
        (
            r"{a \abovewithdelims\{\} 0pt b}",
            r"\genfrac\{\}{0pt}{}{a}{b}",
        ),
        (r"{a \overwithdelims.) b}", r"\genfrac{.}{)}{}{}{a}{b}"),
        (r"{a \atopwithdelims.. b}", r"\genfrac{}{}{0pt}{}{a}{b}"),
        (
            r"x^{a \overwithdelims<> b}",
            r"x^{\genfrac{\langle}{\rangle}{}{}{a}{b}}",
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
            r#"<mrow><mo fence="true">(</mo><mfrac data-mathema-fraction="delimited"><mi>a</mi><mi>b</mi></mfrac><mo fence="true">)</mo></mrow>"#,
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
            r"\genfrac{.}{]}{0pt}{}{a}{b}",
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
            r#"<mfrac linethickness="1.5em" data-mathema-linethickness="1.5em" data-mathema-fraction="delimited">"#,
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

/// A large operator is no `\genfrac` delimiter, bare or in a group (TeX
/// inserts the null one, KaTeX drops it), so nothing is written that reads
/// back otherwise.
#[test]
fn genfrac_operator_is_no_delimiter_in_a_group() {
    for input in [
        r"\genfrac{}{\int}{}{}ab",
        r"\genfrac{}\int{}{}ab",
        r"\genfrac{}{∫}{}{}ab",
    ] {
        let once = latex(input);
        assert_eq!(once, r"\frac{a}{b}", "{input}");
        assert_eq!(latex(&once), once, "{input}");
        let (_, diagnostics) = mathema::convert_with_config_and_diagnostics(
            input,
            mathema::Format::LaTeX,
            mathema::Format::LaTeX,
            &mathema::Config::default(),
        )
        .unwrap();
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("is not a delimiter")),
            "{input}: {diagnostics:?}"
        );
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
            r"\genfrac{\Arrowvert}{\backslash}{}{}{a}{b}",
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

/// A `\genfrac` between delimiters, whose delimiters TeX sizes as a
/// fraction's, stays one through MathML, apart from the same fraction in
/// `\left`…`\right`, with or without a rule thickness.
#[cfg(feature = "render")]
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

/// The raw route: parse, normalize and write the compact tree.
fn raw_latex(source: &str) -> String {
    use mathema::ast::normalize::normalize_compact_expr;
    use mathema::reader::Reader;
    use mathema::reader::latex::LatexReader;
    use mathema::writer::Writer;
    use mathema::writer::latex::LatexWriter;
    let config = Config::default();
    let mut parsed = LatexReader::parse_compact(source, &config).unwrap();
    normalize_compact_expr(&mut parsed.expr).unwrap();
    LatexWriter::write_compact(&parsed.expr, &config).unwrap()
}

/// Whether reading `input` reports anything.
fn diagnosed(input: &str) -> Vec<String> {
    let mut lenient = Config::default();
    lenient.strictness = Strictness::Lenient;
    mathema::from_latex_with(input, &lenient)
        .unwrap()
        .diagnostics()
        .iter()
        .map(|d| d.message.clone())
        .collect()
}

/// `input` is written `written` on both routes, which is a fixed point with
/// the same tree, and nothing is reported.
#[track_caller]
fn assert_written(input: &str, written: &str) {
    assert_eq!(latex(input), written, "{input}");
    assert_eq!(raw_latex(input), written, "raw: {input}");
    assert_eq!(latex(written), written, "unstable: {input}");
    assert_eq!(raw_latex(written), written, "raw unstable: {input}");
    assert_eq!(
        from_latex(written).unwrap().expr(),
        from_latex(input).unwrap().expr(),
        "tree changed: {input}"
    );
    assert_eq!(diagnosed(input), Vec::<String>::new(), "{input}");
}

/// A generalized fraction's delimiters are its own, which TeX sizes by Rule
/// 15e (`delim1`/`delim2`): it is written as `\genfrac` (or `\binom`)
/// whatever the delimiters and the rule, never as `\left`…`\right`, which
/// TeX sizes by Rule 19 to what is between them (pdfLaTeX:
/// `\genfrac(]{0pt}{}{a}{b}` is 13.09pt wide inline and 24pt high in display
/// style, `\left(a\atop b\right]` 15.49pt and 18.36pt). A barless fraction
/// alone in `\left`…`\right` stays there; the infix `\overwithdelims` and
/// `\abovewithdelims` are `\genfrac`s with a rule, as in pdfLaTeX.
#[test]
fn generalized_fraction_delimiters_are_the_fractions_own() {
    for (input, written) in [
        (r"\genfrac(]{0pt}{}{a}{b}", r"\genfrac{(}{]}{0pt}{}{a}{b}"),
        (r"\genfrac(]{0}{}ab", r"\genfrac{(}{]}{0pt}{}{a}{b}"),
        (
            r"\genfrac{\langle}{\rangle}{0pt}{}{a}{b}",
            r"\genfrac{\langle}{\rangle}{0pt}{}{a}{b}",
        ),
        (
            r"\genfrac{\lvert}{.}{0pt}{2}{a}{b}",
            r"{\scriptstyle \genfrac{|}{.}{0pt}{}{a}{b}}",
        ),
        (r"\genfrac.){0pt}{}ab", r"\genfrac{.}{)}{0pt}{}{a}{b}"),
        (
            r"{a\atopwithdelims\langle) b}",
            r"\genfrac{\langle}{)}{0pt}{}{a}{b}",
        ),
        (r"{a\overwithdelims[) b}", r"\genfrac{[}{)}{}{}{a}{b}"),
        (r"{a\overwithdelims() b}", r"\genfrac{(}{)}{}{}{a}{b}"),
        (
            r"{a\abovewithdelims() 1pt b}",
            r"\genfrac{(}{)}{1pt}{}{a}{b}",
        ),
        (
            r"\left(a\atop b\right]",
            r"\left( \genfrac{}{}{0pt}{}{a}{b} \right]",
        ),
        (
            r"\left[a\atop b\right]",
            r"\left[ \genfrac{}{}{0pt}{}{a}{b} \right]",
        ),
        (
            r"\left( {a\atop b} \right)",
            r"\left( \genfrac{}{}{0pt}{}{a}{b} \right)",
        ),
        (
            r"\left( \genfrac(){1pt}{}{a}{b} \right)",
            r"\left( \genfrac{(}{)}{1pt}{}{a}{b} \right)",
        ),
        (
            r"\abs{a\atop b}",
            r"\left| \genfrac{}{}{0pt}{}{a}{b} \right|",
        ),
    ] {
        assert_written(input, written);
    }
    // The group that keeps `\left`…`\right` apart survives normalization of
    // the heap tree too.
    let mut expr = from_latex(r"\left(a\atop b\right]").unwrap().expr();
    let once = expr.clone();
    mathema::ast::normalize::normalize_expr(&mut expr).unwrap();
    assert_eq!(expr, once);
    assert_ne!(once, from_latex(r"\genfrac(]{0pt}{}ab").unwrap().expr());
}

/// amsmath reads the style argument with `\ifcase`: any integer, past
/// `0`–`2` scriptscript style (pdfLaTeX gives `\genfrac(){0pt}{4}{a}{b}`,
/// `{-1}` and `{10}` the 11.65pt × 6.25pt box of `{3}`, `{00}` and `{+1}`
/// those of `{0}` and `{1}`).
#[test]
fn genfrac_style_is_an_integer() {
    for (input, written) in [
        (
            r"\genfrac(){0pt}{4}{a}{b}",
            r"{\scriptscriptstyle \binom{a}{b}}",
        ),
        (
            r"\genfrac(){0pt}{-1}{a}{b}",
            r"{\scriptscriptstyle \binom{a}{b}}",
        ),
        (
            r"\genfrac(){0pt}{10}{a}{b}",
            r"{\scriptscriptstyle \binom{a}{b}}",
        ),
        (
            r"\genfrac(){0pt}{00}{a}{b}",
            r"{\displaystyle \binom{a}{b}}",
        ),
        (r"\genfrac(){0pt}{+1}{a}{b}", r"{\textstyle \binom{a}{b}}"),
        (
            r"\genfrac(){0pt}{ 2 }{a}{b}",
            r"{\scriptstyle \binom{a}{b}}",
        ),
    ] {
        assert_written(input, written);
    }
}

/// `\arrowvert`, `\Arrowvert` and `\bracevert` are TeX's extensible pieces:
/// math characters anywhere (their small variants: `\arrowvert` is `|` and
/// `\Arrowvert` is `\Vert`, as wide in pdfLaTeX) and delimiters after
/// `\left`, `\big` and in `\genfrac`, where `\Arrowvert`'s larger variants
/// are wider than `\|`'s (pdfLaTeX: `\big\Arrowvert` 7.78pt, `\big\|`
/// 5.56pt), so it keeps its name. None is undefined.
#[test]
fn extensible_pieces_are_symbols_and_delimiters() {
    for (input, written) in [
        (
            r"\genfrac{\arrowvert}{\Arrowvert}{}{}{a}{b}",
            r"\genfrac{\arrowvert}{\Arrowvert}{}{}{a}{b}",
        ),
        (
            r"\genfrac{\Arrowvert}{\bracevert}{0pt}{}{a}{b}",
            r"\genfrac{\Arrowvert}{\bracevert}{0pt}{}{a}{b}",
        ),
        (r"\big\Arrowvert x\big\|", r"\big\Arrowvert x\big\|"),
        (r"\left\Arrowvert x\right\|", r"\left\Arrowvert x \right\|"),
        (
            r"a\arrowvert b\Arrowvert c\bracevert d",
            r"a\char`|b\Vert c\bracevert d",
        ),
    ] {
        assert_written(input, written);
    }
}

/// `\delimiter` with a code of LaTeX's delimiters is that delimiter, after
/// `\left` and in `\genfrac`, and a math character of its class elsewhere;
/// the null code is the null delimiter. pdfLaTeX sets
/// `\genfrac{\delimiter"4266308}{\delimiter"026B33D}{}{}{a}{b}` as
/// `\genfrac{\{}{\Arrowvert}{}{}{a}{b}` (17.95pt).
#[test]
fn delimiter_codes_are_their_delimiters() {
    for (input, written) in [
        (
            r#"\genfrac{\delimiter"4266308}{\delimiter"026B33D}{}{}{a}{b}"#,
            r"\genfrac{\{}{\Arrowvert}{}{}{a}{b}",
        ),
        (
            r#"\genfrac{\delimiter0}{)}{}{}{a}{b}"#,
            r"\genfrac{.}{)}{}{}{a}{b}",
        ),
        (
            r#"\left\delimiter"426830A x\right\delimiter 86418188"#,
            r"\left\langle x \right|",
        ),
        (r"\left\delimiter'501400 x\right.", r"\left( x \right."),
        (r#"a\delimiter"4266308 b"#, r"a\{b"),
        (r#"\delimiter"3222378"#, r"\uparrow"),
    ] {
        assert_written(input, written);
    }
    // A code of no delimiter this reader knows stays an undefined command.
    assert!(
        diagnosed(r#"\delimiter"1234567 x"#)
            .iter()
            .any(|message| message.contains(r"undefined control sequence \delimiter"))
    );
    // Nor is a code past 27 bits, TeX's "Bad delimiter code".
    assert!(
        diagnosed(r#"x\delimiter"F028300 y"#)
            .iter()
            .any(|message| message.contains(r"undefined control sequence \delimiter"))
    );
}

/// The other formats have one double bar, and read U+2225 as the relation
/// `\parallel`: `\Arrowvert` goes through them as `\|` does, a fence, a
/// sized delimiter or a `\middle`, and never as `\parallel`.
#[test]
fn arrowvert_goes_through_other_formats_as_the_double_bar() {
    use mathema::{Format, convert};
    for input in [
        r"\left\Arrowvert x\right\Arrowvert",
        r"\big\Arrowvert x",
        r"\bigg\Arrowvert\Bigg\Arrowvert",
        r"\genfrac{\Arrowvert}{)}{}{}{a}{b}",
        r"\genfrac{(}{\Arrowvert}{0pt}{}{a}{b}",
        r"\left( a \middle\Arrowvert b \right)",
    ] {
        let bar = input.replace(r"\Arrowvert", r"\|");
        for format in [
            Format::UnicodeMath,
            Format::Omml,
            Format::Mtef,
            Format::MathML,
        ] {
            let written = convert(input, Format::LaTeX, format).unwrap();
            assert_eq!(
                written,
                convert(&bar, Format::LaTeX, format).unwrap(),
                "{input} as {format:?}"
            );
            assert!(
                !written.contains('\u{2225}'),
                "{input} as {format:?}: {written}"
            );
            let back = convert(&written, format, Format::LaTeX).unwrap();
            assert!(
                !back.contains("parallel"),
                "{input} through {format:?}: {back}"
            );
            // The heap writers write it so too.
            let config = Config::default();
            let tree = from_latex(input).unwrap().expr();
            let bar_tree = from_latex(&bar).unwrap().expr();
            let heap = mathema::write_expr(&tree, format, &config).unwrap();
            assert_eq!(
                heap,
                mathema::write_expr(&bar_tree, format, &config).unwrap()
            );
            assert!(!heap.contains('\u{2225}'), "{input} as {format:?}: {heap}");
            let (heap, _) = mathema::write_expr_with_diagnostics(&tree, format, &config).unwrap();
            assert!(!heap.contains('\u{2225}'), "{input} as {format:?}: {heap}");
        }
        {
            use mathema::writer::Writer;
            use mathema::writer::mathml::MathmlWriter;
            use mathema::writer::mtef::MtefWriter;
            use mathema::writer::omml::OmmlWriter;
            use mathema::writer::unicode_math::UnicodeMathWriter;
            let config = Config::default();
            let tree = from_latex(input).unwrap().expr();
            let bar_tree = from_latex(&bar).unwrap().expr();
            let write: [fn(&mathema::MathExpr, &Config) -> mathema::Result<String>; 4] = [
                UnicodeMathWriter::write,
                MathmlWriter::write,
                OmmlWriter::write,
                MtefWriter::write,
            ];
            for write in write {
                let written = write(&tree, &config).unwrap();
                assert_eq!(written, write(&bar_tree, &config).unwrap(), "{input}");
                assert!(!written.contains('\u{2225}'), "{input}: {written}");
            }
            // And an OMML paragraph.
            let paragraph = mathema::OmmlParagraph::new(vec![
                from_latex(input).unwrap().compact_expr().clone(),
            ]);
            let (written, _) = OmmlWriter::write_paragraph(
                &paragraph,
                &config,
                &mathema::writer::omml::OmmlOptions::default(),
            )
            .unwrap();
            assert!(!written.contains('\u{2225}'), "{input}: {written}");
        }
        // LaTeX keeps it.
        assert!(latex(input).contains(r"\Arrowvert"), "{input}");
    }
    // A stray `\middle\Arrowvert` (TeX's "Extra \middle") is the double bar,
    // as `\middle\|` is, in every format.
    assert_eq!(latex(r"x\middle\Arrowvert y"), latex(r"x\middle\| y"));
    assert_eq!(latex(r"\middle\Arrowvert"), r"\Vert");
    for format in [
        Format::UnicodeMath,
        Format::Omml,
        Format::Mtef,
        Format::MathML,
    ] {
        let written = convert(r"x\middle\Arrowvert y", Format::LaTeX, format).unwrap();
        assert_eq!(
            written,
            convert(r"x\middle\| y", Format::LaTeX, format).unwrap()
        );
        let back = convert(&written, format, Format::LaTeX).unwrap();
        assert!(!back.contains("parallel"), "{format:?}: {back}");
    }
    // The relation stays one.
    for format in [
        Format::UnicodeMath,
        Format::Omml,
        Format::Mtef,
        Format::MathML,
    ] {
        let written = convert(r"a\parallel b", Format::LaTeX, format).unwrap();
        let back = convert(&written, format, Format::LaTeX).unwrap();
        assert_eq!(back, r"a\parallel b", "{format:?}");
    }
}

/// TeX skips a `\relax` after a delimiter too, before the next delimiter or
/// the rule thickness: pdfLaTeX sets `\genfrac{\lbrace\relax}{)}{}{}{a}{b}`
/// as `\genfrac{\{}{)}{}{}{a}{b}` (14.75pt).
#[test]
fn genfrac_delimiter_before_relax_is_kept() {
    for (input, written) in [
        (
            r"\genfrac{\lbrace\relax}{)}{}{}{a}{b}",
            r"\genfrac{\{}{)}{}{}{a}{b}",
        ),
        (
            r"\genfrac{(\relax}{\rbrace\relax }{0pt}{}{a}{b}",
            r"\genfrac{(}{\}}{0pt}{}{a}{b}",
        ),
        (
            r"\genfrac{\relax\langle\relax\relax}{.}{}{}{a}{b}",
            r"\genfrac{\langle}{.}{}{}{a}{b}",
        ),
    ] {
        assert_written(input, written);
    }
}

/// The SVG sizes a fraction's own delimiters as pdfLaTeX does (Rule 15e:
/// cmsy's `delim2` of the style, centred on the axis of the style), and
/// those of `\left`…`\right` around a barless fraction by Rule 19. pdfLaTeX
/// boxes at 10pt (width, height, depth); Latin Modern Math's variants are
/// not cmex's, so a text-style delimiter differs.
#[cfg(feature = "render")]
#[test]
fn generalized_fraction_delimiters_are_sized_as_pdflatex_sizes_them() {
    let geometry = |input: &str, display: bool| {
        let options = mathema::RenderOptions::default()
            .with_font_size_px(10.0)
            .with_display_mode(display);
        let parsed = from_latex(input).unwrap();
        let reference = from_latex("x").unwrap();
        let measure = |expr| {
            let g = mathema::prepare_render(&expr, &options)
                .unwrap()
                .geometry(&options)
                .unwrap();
            (g.width_px, g.baseline_px, g.depth_px)
        };
        // Without the padding around the box (`x` is 5.72pt × 4.31pt).
        let (w, h, d) = measure(parsed.expr());
        let (xw, xh, _) = measure(reference.expr());
        (w - (xw - 5.715), h - (xh - 4.31), d - (xh - 4.31))
    };
    for (input, display, tex) in [
        (r"\genfrac(){0pt}{2}{a}{b}", false, (11.650, 6.750, 3.250)),
        (r"\genfrac(){0pt}{3}{a}{b}", false, (11.650, 6.250, 3.750)),
        (r"x^{\binom{a}{b}}", false, (17.874, 11.080, 0.0)),
        (r"{a\overwithdelims() b}", true, (20.008, 14.500, 9.500)),
        (
            r"{a\abovewithdelims() 1pt b}",
            true,
            (20.008, 14.500, 9.500),
        ),
        (r"\left(a\atop b\right]", true, (18.380, 11.500, 6.860)),
        (r"\left(a\atop b\right)", true, (19.630, 11.500, 6.860)),
    ] {
        let (w, h, d) = geometry(input, display);
        for (value, oracle) in [(w, tex.0), (h, tex.1), (d, tex.2)] {
            assert!(
                (value - oracle).abs() < 0.06,
                "{input}: {w:.3}/{h:.3}/{d:.3} vs {tex:?}"
            );
        }
    }
}
