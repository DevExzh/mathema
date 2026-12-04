//! `Config::function_intent`: U+2061 FUNCTION APPLICATION is kept where the
//! input has it and never invented; with the option the MathML writer marks a
//! named function and its argument with a MathML 4 `intent` application
//! instead, which the MathML reader reads back as the two nodes it marks.

use mathema::{
    Config, Format, MathNode, convert_with, from_latex, from_latex_with, from_mathml,
    from_mathml_with, from_omml,
};

const OPEN: &str = r#"<mrow intent="$f:function($x)">"#;

fn on() -> Config {
    Config::default().with_function_intent(true)
}

fn applications(mathml: &str) -> usize {
    mathml.matches(OPEN).count()
}

fn has_function_application(nodes: &[MathNode]) -> bool {
    format!("{nodes:?}").contains("\\u{2061}")
}

/// Formulas the option marks, with the number of applications.
const MARKED: &[(&str, usize)] = &[
    (r"\operatorname{foo} x", 1),
    (r"\operatorname{Var} X = \operatorname{E} X^2 - \mu^2", 2),
    (r"\operatorname{foo}^2 x + \operatorname{bar}\frac{a}{b}", 2),
    (r"\operatorname*{argmax}_{x} f", 1),
    (r"\operatorname{foo}\left(\operatorname{bar} x\right)", 2),
    (
        r"\frac{\operatorname{foo} x}{2}, \sqrt{\operatorname{foo}\hat{x}}",
        2,
    ),
    (r"\DeclareMathOperator{\Res}{Res} \Res z", 1),
    (r"\begin{pmatrix}\operatorname{foo} x & 1\end{pmatrix}", 1),
];

/// Formulas it leaves as they are.
const UNMARKED: &[&str] = &[
    r"\sin x + \cos y",
    r"\lim_{n\to\infty} a_n",
    r"\operatorname{tr} A",
    r"\operatorname{foo} 2x",
    r"\operatorname{foo} xy",
    r"a \operatorname{xor} b",
    r"a \bmod b",
    r"\mathop{f} x",
    r"f(x)",
    // Delimiters that are no pair may read back as a plain row
    // (`fuzz_latex_roundtrip`).
    r"\operatorname{foo}^2 \left*x\right| \cos y",
    r"\operatorname{foo} \left(x\right]",
    // After a large operator's body, written beside it
    // (`fuzz_latex_roundtrip`).
    r"\int'40\operatorname{foo}0,1",
    r"\sum_i x_i \operatorname{foo} y + 1",
    // A name that is no word is written as an operator.
    "\\operatorname{\u{2062}} K",
    r"\operatorname{+} x",
];

#[test]
fn the_default_writes_no_intent() {
    assert!(!Config::default().function_intent);
    for (latex, _) in MARKED {
        let parsed = from_latex(latex).unwrap();
        assert!(!parsed.to_mathml().unwrap().contains("intent"), "{latex}");
        let converted = convert_with(latex, Format::LaTeX, Format::MathML, &Config::default());
        assert!(!converted.unwrap().contains("intent"), "{latex}");
    }
}

#[test]
fn the_option_marks_named_functions_and_their_arguments() {
    for &(latex, count) in MARKED {
        let via_result = from_latex(latex).unwrap().to_mathml_with(&on()).unwrap();
        assert_eq!(applications(&via_result), count, "{latex}: {via_result}");
        let via_config = from_latex_with(latex, &on()).unwrap().to_mathml().unwrap();
        assert_eq!(via_config, via_result, "{latex}");
        // `convert_with` takes its own route, which writes a declaration as
        // an empty row.
        let converted = convert_with(latex, Format::LaTeX, Format::MathML, &on()).unwrap();
        assert_eq!(applications(&converted), count, "{latex}: {converted}");
        // Each application names its two arguments.
        assert_eq!(via_result.matches(r#" arg="f""#).count(), count, "{latex}");
        assert_eq!(via_result.matches(r#" arg="x""#).count(), count, "{latex}");
    }
    for latex in UNMARKED {
        let parsed = from_latex(latex).unwrap();
        assert_eq!(
            parsed.to_mathml_with(&on()).unwrap(),
            parsed.to_mathml().unwrap(),
            "{latex}"
        );
    }
}

#[test]
fn only_mathml_changes() {
    for (latex, _) in MARKED {
        let plain = from_latex(latex).unwrap();
        let marked = from_latex_with(latex, &on()).unwrap();
        assert_eq!(
            marked.to_latex().unwrap(),
            plain.to_latex().unwrap(),
            "{latex}"
        );
        assert_eq!(
            marked.to_omml().unwrap(),
            plain.to_omml().unwrap(),
            "{latex}"
        );
        assert_eq!(
            marked.to_unicode_math().unwrap(),
            plain.to_unicode_math().unwrap(),
            "{latex}"
        );
        assert_eq!(
            marked.to_mtef().unwrap(),
            plain.to_mtef().unwrap(),
            "{latex}"
        );
    }
}

#[test]
fn removing_the_applications_gives_the_plain_mathml() {
    for (latex, _) in MARKED {
        let parsed = from_latex(latex).unwrap();
        let marked = parsed.to_mathml_with(&on()).unwrap();
        let mut stripped = marked.replace(r#" arg="f""#, "").replace(r#" arg="x""#, "");
        // Each application's `</mrow>` is the first one after its opening
        // that leaves the `mrow`s between balanced.
        while let Some(start) = stripped.rfind(OPEN) {
            let body = start + OPEN.len();
            let mut depth = 1;
            let mut at = body;
            while depth > 0 {
                let open = stripped[at..].find("<mrow").map(|i| at + i);
                let close = at + stripped[at..].find("</mrow>").unwrap();
                match open {
                    Some(open) if open < close => {
                        depth += 1;
                        at = open + 1;
                    },
                    _ => {
                        depth -= 1;
                        at = close + "</mrow>".len();
                    },
                }
            }
            stripped.replace_range(at - "</mrow>".len()..at, "");
            stripped.replace_range(start..body, "");
        }
        assert_eq!(stripped, parsed.to_mathml().unwrap(), "{latex}");
    }
}

#[test]
fn latex_round_trips_through_marked_mathml() {
    for (latex, _) in MARKED {
        let parsed = from_latex(latex).unwrap();
        let marked = parsed.to_mathml_with(&on()).unwrap();
        let plain = parsed.to_mathml().unwrap();
        let from_marked = from_mathml(&marked).unwrap();
        let from_plain = from_mathml(&plain).unwrap();
        assert_eq!(from_marked.expr(), from_plain.expr(), "{latex}");
        assert_eq!(
            from_marked.to_latex().unwrap(),
            from_plain.to_latex().unwrap(),
            "{latex}"
        );
        assert_eq!(
            from_marked.to_latex().unwrap(),
            parsed.to_latex().unwrap(),
            "{latex}"
        );
    }
}

#[test]
fn mathml_round_trips_apart_from_the_applications() {
    for (latex, _) in MARKED {
        let parsed = from_latex(latex).unwrap();
        let marked = parsed.to_mathml_with(&on()).unwrap();
        let plain = parsed.to_mathml().unwrap();
        // Written again with the option, and without it.
        assert_eq!(
            from_mathml_with(&marked, &on())
                .unwrap()
                .to_mathml()
                .unwrap(),
            marked
        );
        assert_eq!(from_mathml(&marked).unwrap().to_mathml().unwrap(), plain);
        assert_eq!(
            from_mathml_with(&plain, &on())
                .unwrap()
                .to_mathml()
                .unwrap(),
            marked
        );
    }
}

#[test]
fn reading_intent_adds_no_function_application() {
    for mathml in [
        r#"<math><mrow intent="$f:function($x)"><mi arg="f">g</mi><mi arg="x">x</mi></mrow></math>"#,
        r#"<math><mrow intent="$f($x)"><mi arg="f">g</mi><mi arg="x">x</mi></mrow></math>"#,
        r#"<math><mi intent=":function">foo</mi><mi>x</mi></math>"#,
        r#"<math><mrow intent="sin:function($x)"><mi>sin</mi><mi arg="x">x</mi></mrow></math>"#,
    ] {
        let read = from_mathml(mathml).unwrap();
        assert!(!has_function_application(&read.expr().nodes), "{mathml}");
        assert!(
            !read.to_mathml_with(&on()).unwrap().contains('\u{2061}'),
            "{mathml}"
        );
    }
}

#[test]
fn an_explicit_function_application_is_kept_and_not_doubled() {
    let mathml = r#"<math><mi data-mathema-operator="name">foo</mi><mo>&ApplyFunction;</mo><mi>x</mi></math>"#;
    let read = from_mathml(mathml).unwrap();
    assert!(has_function_application(&read.expr().nodes));
    let written = read.to_mathml_with(&on()).unwrap();
    assert!(!written.contains("intent"), "{written}");
    assert_eq!(written.matches('\u{2061}').count(), 1, "{written}");

    let omml = concat!(
        r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">"#,
        "<m:func><m:fName><m:r><m:t>foo</m:t></m:r></m:fName>",
        "<m:e><m:r><m:t>x</m:t></m:r></m:e></m:func></m:oMath>"
    );
    let written = from_omml(omml).unwrap().to_mathml_with(&on()).unwrap();
    assert!(!written.contains("intent"), "{written}");
    assert_eq!(written.matches('\u{2061}').count(), 1, "{written}");
}

#[test]
fn latex_never_gains_a_function_application() {
    for (latex, _) in MARKED {
        let read = from_latex_with(latex, &on()).unwrap();
        assert!(!has_function_application(&read.expr().nodes), "{latex}");
        assert!(!read.to_mathml().unwrap().contains('\u{2061}'), "{latex}");
    }
}

/// Read back as MathML written without the option is, wherever that is.
fn reads_back_as_plain(latex: &str) -> bool {
    let Ok(parsed) = from_latex(latex) else {
        return false;
    };
    let plain = from_mathml(&parsed.to_mathml().unwrap()).map(|read| read.expr());
    let marked = from_mathml(&parsed.to_mathml_with(&on()).unwrap()).map(|read| read.expr());
    assert_eq!(marked.ok(), plain.ok(), "{latex}");
    true
}

#[test]
fn no_application_nests_mathml_past_what_reads_back() {
    // Deep formulas recurse further than a test thread's stack allows.
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            for depth in [39, 40, 41, 63, 64, 65, 100] {
                let fences = format!(
                    "{}x{}",
                    r"\operatorname{f}\left(".repeat(depth),
                    r"\right)".repeat(depth)
                );
                assert!(reads_back_as_plain(&fences) || depth > 65, "{depth}");
                let fractions = format!(
                    "{}x{}",
                    r"\operatorname{f}\left(\frac{1}{".repeat(depth),
                    r"}\right)".repeat(depth)
                );
                assert!(reads_back_as_plain(&fractions) || depth > 41, "{depth}");
            }
            // All 63 fit. Of 64 the two outermost go: the writer counts
            // elements, tokens included, one more than the reader counts.
            let nested = |depth: usize| {
                format!(
                    "{}x{}",
                    r"\operatorname{foo}\left(".repeat(depth),
                    r"\right)".repeat(depth)
                )
            };
            let marked = |depth| {
                from_latex(&nested(depth))
                    .unwrap()
                    .to_mathml_with(&on())
                    .unwrap()
            };
            assert_eq!(applications(&marked(63)), 63);
            assert_eq!(applications(&marked(64)), 62);
            assert!(marked(64).starts_with(concat!(
                r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">"#,
                r#"<mi style="margin-inline-end:0.1667em" data-mathema-operator="name">foo</mi>"#
            )));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_second_write_marks_the_same() {
    let mut formulas: Vec<&str> = MARKED.iter().map(|(latex, _)| *latex).collect();
    formulas.extend(UNMARKED);
    formulas.extend([
        r"\operatorname{foo}\tfrac12",
        r"\operatorname{foo}\dfrac{a}{b} + 1",
        r"\operatorname{foo}\left(x+1\right) y",
        r"\textstyle\operatorname{foo} x",
        r"\operatorname{foo} {\displaystyle x}",
    ]);
    for latex in formulas {
        // Where writing the MathML read back gives the same MathML.
        let plain = from_latex(latex).unwrap().to_mathml().unwrap();
        if from_mathml(&plain).unwrap().to_mathml().unwrap() != plain {
            continue;
        }
        let once = from_latex(latex).unwrap().to_mathml_with(&on()).unwrap();
        let twice = from_mathml(&once).unwrap().to_mathml_with(&on()).unwrap();
        assert_eq!(twice, once, "{latex}");
    }
}

#[test]
fn a_row_with_the_same_intent_that_mathema_did_not_write_stays_a_row() {
    let negation =
        r#"<math><mi>a</mi><mrow intent="$f:function($x)"><mo>-</mo><mi>x</mi></mrow></math>"#;
    let plain = r#"<math><mi>a</mi><mrow><mo>-</mo><mi>x</mi></mrow></math>"#;
    for config in [Config::default(), on()] {
        let read = from_mathml_with(negation, &config).unwrap();
        let expected = from_mathml_with(plain, &config).unwrap();
        assert_eq!(read.expr(), expected.expr());
        assert_eq!(read.to_latex().unwrap(), expected.to_latex().unwrap());
        assert_eq!(read.to_mathml().unwrap(), expected.to_mathml().unwrap());
    }
}

#[test]
fn a_second_write_of_read_mathml_marks_the_same() {
    // `cfro` is read as a normal-style identifier, which the writer writes
    // as the identifier it was written from.
    let mathml = concat!(
        r#"<math><mi data-mathema-operator="name">foo</mi>"#,
        r#"<mi mathvariant="normal">cfro</mi><mo>+</mo><mi>y</mi></math>"#
    );
    let once = from_mathml(mathml).unwrap().to_mathml_with(&on()).unwrap();
    assert_eq!(applications(&once), 1, "{once}");
    let twice = from_mathml(&once).unwrap().to_mathml_with(&on()).unwrap();
    assert_eq!(twice, once);
}

/// A fuzz input (`fuzz_mathml`) whose MathML has `<mi>|</mi>` after a
/// function: that reads back as a bar, no argument, so it is not marked.
const FUZZ_BAR_AFTER_A_FUNCTION: &[u8] = b"\
    \x18merror\x00<ci><subset \x01o\x00/>|<da\r/>\nc\x1c~><lambda\r/>\nc\x1c <~<dl\r/>\nc?d?\
    >; l\x04\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00i><sub,et < />\
    \x01o\x00/>|?d?>; l\x01/> $< /\nc\x01 < />\x01/\x01\x01d?>; \x00\x00\x00o\x00\x00\x00\
    \x00\x00i>\x01\x01.\x01/\x01\x01; < / />\x01\x01\x04\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x04\x00\x00\x00<piecewise>\
    \x00\x00\x00\x00\x00\x00M\ne Aqi>q<ci>\x01\x01.\x01/\x01\x01; < / />\x01\x01 < />\x01/\
    \x01\x01*\x01/> < />\x01\x01\x00\x01";

/// Written with the option, read back and written again with it: the same.
fn marks_stay(mathml: &str) {
    let Ok(read) = from_mathml(mathml) else {
        return;
    };
    let (Ok(plain), Ok(once)) = (read.to_mathml(), read.to_mathml_with(&on())) else {
        return;
    };
    let reread = from_mathml(&once).unwrap();
    assert_eq!(reread.expr(), from_mathml(&plain).unwrap().expr(), "{once}");
    if from_mathml(&plain).unwrap().to_mathml().unwrap() == plain {
        assert_eq!(reread.to_mathml_with(&on()).unwrap(), once);
    }
}

#[test]
fn a_bar_is_no_argument() {
    let mathml = concat!(
        r#"<math><mi data-mathema-operator="name">subset</mi><mi>|</mi>"#,
        r#"<mi data-mathema-operator="name">da</mi></math>"#
    );
    let once = from_mathml(mathml).unwrap().to_mathml_with(&on()).unwrap();
    assert_eq!(applications(&once), 0, "{once}");
    marks_stay(mathml);
    marks_stay(&String::from_utf8_lossy(FUZZ_BAR_AFTER_A_FUNCTION));
    if let Ok(text) = std::str::from_utf8(FUZZ_BAR_AFTER_A_FUNCTION) {
        marks_stay(text);
    }
}

#[test]
fn only_the_shape_the_writer_writes_is_taken_apart() {
    // Each is a row on main, and stays one: the argument is an operator,
    // a space or text, which the writer never marks, or the function is a
    // name it does not mark; taking the row apart would change what the
    // operator is (a postfix `-` would become infix).
    for (mathml, plain) in [
        (
            r#"<math><mi>a</mi><mo>=</mo><mrow intent="$f:function($x)"><mi arg="f" data-mathema-operator="name">foo</mi><mo arg="x">-</mo></mrow><mi>b</mi></math>"#,
            r#"<math><mi>a</mi><mo>=</mo><mrow><mi data-mathema-operator="name">foo</mi><mo>-</mo></mrow><mi>b</mi></math>"#,
        ),
        (
            r#"<math><mrow intent="$f:function($x)"><mi arg="f" data-mathema-operator="name">foo</mi><mo arg="x">(</mo></mrow><mi>y</mi><mo>)</mo></math>"#,
            r#"<math><mrow><mi data-mathema-operator="name">foo</mi><mo>(</mo></mrow><mi>y</mi><mo>)</mo></math>"#,
        ),
        (
            r#"<math><mi>a</mi><mrow intent="$f:function($x)"><mi arg="f" data-mathema-operator="name">foo</mi><mo arg="x">=</mo></mrow><mi>b</mi></math>"#,
            r#"<math><mi>a</mi><mrow><mi data-mathema-operator="name">foo</mi><mo>=</mo></mrow><mi>b</mi></math>"#,
        ),
        (
            r#"<math><mi>a</mi><mrow intent="$f:function($x)"><mi arg="f" data-mathema-operator="name">foo</mi><mspace arg="x" width="1em"/></mrow><mi>b</mi></math>"#,
            r#"<math><mi>a</mi><mrow><mi data-mathema-operator="name">foo</mi><mspace width="1em"/></mrow><mi>b</mi></math>"#,
        ),
        (
            r#"<math><mi>a</mi><mrow intent="$f:function($x)"><mi arg="f" data-mathema-operator="name">foo</mi><mtext arg="x">and</mtext></mrow><mi>b</mi></math>"#,
            r#"<math><mi>a</mi><mrow><mi data-mathema-operator="name">foo</mi><mtext>and</mtext></mrow><mi>b</mi></math>"#,
        ),
        (
            r#"<math><mi>a</mi><mrow intent="$f:function($x)"><mi arg="f">sin</mi><mo arg="x">-</mo></mrow><mi>b</mi></math>"#,
            r#"<math><mi>a</mi><mrow><mi>sin</mi><mo>-</mo></mrow><mi>b</mi></math>"#,
        ),
        (
            r#"<math><mi>a</mi><mrow intent="$f:function($x)"><mi arg="f" data-mathema-operator="name">foo</mi><mi arg="x" intent="velocity">x</mi></mrow></math>"#,
            r#"<math><mi>a</mi><mrow><mi data-mathema-operator="name">foo</mi><mi>x</mi></mrow></math>"#,
        ),
        (
            r#"<math><mi>a</mi><mrow intent="$f:function($x)"><mi arg="f">sin</mi><mi arg="x">x</mi></mrow></math>"#,
            r#"<math><mi>a</mi><mrow><mi>sin</mi><mi>x</mi></mrow></math>"#,
        ),
    ] {
        let (read, expected) = (from_mathml(mathml).unwrap(), from_mathml(plain).unwrap());
        assert_eq!(read.expr(), expected.expr(), "{mathml}");
        assert_eq!(
            read.to_latex().unwrap(),
            expected.to_latex().unwrap(),
            "{mathml}"
        );
    }
}
