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
    // After a large operator whose body is a function, or ends with a
    // relation: what the body ends with is beside the function once the
    // MathML is read back (`fuzz_latex_roundtrip`).
    (r"\int\operatorname{supp}\operatorname{supp} Y", 1),
    (r"\int x = \operatorname{foo} y", 1),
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
    // Before one, whose operator is what follows the argument, however its
    // body ends.
    r"\operatorname{supp} x \int \sin y",
    r"\operatorname{supp} \mathrm{a} \sum_i ,",
    // An empty group is no argument.
    r"\large \operatorname{foo} {} x",
    r"\operatorname{foo} {} x",
    // An ordinary symbol before: it may read back as an operand.
    r"\mathbb{Z} \operatorname{foo} c",
    r"\infty \operatorname{foo} c",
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
fn an_inner_atom_is_an_argument_as_the_content_it_is_written_as() {
    // MathML has no inner class: `\mathinner{x}` is written `<mi>x</mi>`,
    // which reads back as an operand. Unless the first write marks it too,
    // the second marked write differs (`fuzz_latex_roundtrip`).
    for (latex, count) in [
        (r"\operatorname{s}\mathinner{x}", 1),
        (r"\operatorname{s}\mathinner{x}+\operatorname{t}y", 2),
        (r"\operatorname{s}\mathinner{\frac{a}{b}}", 1),
    ] {
        let parsed = from_latex(latex).unwrap();
        let plain = parsed.to_mathml().unwrap();
        let once = parsed.to_mathml_with(&on()).unwrap();
        assert_eq!(applications(&once), count, "{latex}: {once}");
        let reread = from_mathml(&once).unwrap();
        assert_eq!(
            reread.expr(),
            from_mathml(&plain).unwrap().expr(),
            "{latex}"
        );
        assert_eq!(reread.to_mathml_with(&on()).unwrap(), once, "{latex}");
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

/// A fuzz input (`fuzz_mathml`) with a function after `<integers/>`, an
/// identifier written as `<mo>ℤ</mo>`, which reads back as an ordinary
/// symbol: neither is something a function is marked after.
const FUZZ_FUNCTION_AFTER_A_SET: &[u8] = b"\
    g\x00OO\x01/\x01A<intforall\r<forall\r/>\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00<\x00<fo\
    rall\r/>\nc f<orall\r<forall\r/>\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00 < />OOOOOO\x01A\
    <i.< < nt  />\x01-S\x01/\x01;< />\x01/\x01\x01.\x01/\x01\x01.< < ntegers  />\x01-S\x01/\
    \x01;<]/>\x01/\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\nforall\n\n\n\n\n1\n\n\n\n\n\n\n\n\n\n\n\n\
    \n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\x01\x01.\x01/\x01\x01\
    .< < />\x01/\x01 <  < < />\x01/\x01A<integers  \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x11\x00\x00\x00\x00\x00\x00\x00\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00<\x00\x00\x00\x00forall\r/6\nc <forall\r\
    />\n<forall\r/>\nc <forall\r<forall\r/>\x00\x1c\x01\x00momentabout.<-z\x00\x00<\x00<for \
    \x08\x00\x00\x00!\x00\x00'5\x00\x00\x00all\r/>\ncc `<forall\r/>\nc  \x08\x00'0\x00\x00\
    \x00all\r/\x00\x00\x00fora<<ll\r/>\nc <forall\r/>\ncc `<forall\r/>\nc  \x08\x00\x00\x00!\
    p'\x000\x00\x00\x00>\n~c <forall\r/>\ncc `<f<forall\r/>\nc <forall\r<forall\r/>\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00<\x00\x00\x00=\x00\x00\x00\x00\x00\x00\x00\x00f\x00\x00\
    \x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00<\x00\x00\x00\x00forall\r/6\nc <forall\r\
    />\n<forall\r/>\nc <forall\r<forall\r/>\x00\x1c\x01\x00momentabout.<-z\x00\x00<\x00<for \
    \x08\x00\x00\x00!\x00\x00'5\x00\x00\x00all\r/>\ncc `<forall\r/>\nc  \x08\x00'0\x00\x00\
    \x00all\r/\x00\x00\x00fora<<ll\r/>\nc <forall\r/>\ncc `orall\r/7\nc <forall\r/>\ncc `<fo\
    rall\r/>\nc  \x08\x00\x00\x00!\x00\x00'0orall\r/>\nc  \x08\x00\x00\x00!\x00\x00'5\x00\
    \x00egers  />\x01-S\x01/g\x00\x00\x00\x00\x00\x00\x00\x01\x01";

#[test]
fn a_function_after_a_symbol_is_not_marked() {
    let mathml =
        r#"<math><mi>a</mi><mo>=</mo><apply><forall/><ci>c</ci></apply><integers/></math>"#;
    marks_stay(mathml);
    marks_stay(r#"<math><integers/><mi data-mathema-operator="name">foo</mi><mi>c</mi></math>"#);
    marks_stay(&String::from_utf8_lossy(FUZZ_FUNCTION_AFTER_A_SET));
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
            r#"<math><mi>a</mi><mrow intent="$f:function($x)"><mo arg="f">foo</mo><mi arg="x">x</mi></mrow></math>"#,
            r#"<math><mi>a</mi><mrow><mo>foo</mo><mi>x</mi></mrow></math>"#,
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

/// Marks of `latex` settle on the first write: read back, the MathML reads
/// as the unmarked MathML does, and written again it marks the same, where
/// unmarked MathML written again is the same. Whether it was checked.
fn settles(latex: &str) -> bool {
    let Ok(parsed) = from_latex(latex) else {
        return false;
    };
    let (Ok(plain), Ok(once)) = (parsed.to_mathml(), parsed.to_mathml_with(&on())) else {
        return false;
    };
    let reread_plain = from_mathml(&plain).unwrap();
    if reread_plain.to_mathml().unwrap() != plain {
        return false;
    }
    let reread = from_mathml(&once).unwrap();
    assert_eq!(reread.expr(), reread_plain.expr(), "{latex}\n{once}");
    assert_eq!(reread.to_mathml_with(&on()).unwrap(), once, "{latex}");
    true
}

/// A `fuzz_latex_roundtrip` input whose marks changed on the second write.
const FUZZ_STYLED_APPLICATIONS: &str = concat!(
    r#"{\textstyle \operatorname{f}\left({\textstyle \operatorname{f}\left({\textstyle "#,
    r#"\operatorname{f}\left({\textstyle \operatorname{f}\left({\textstyle \operatornam"#,
    r#"e{f}\left({\textstyle \operatorname{f}\left({\textstyle \operatorname{f}\left({\"#,
    r#"textstyle \operatorname{f}\left({\textstyle \operatorname{f}\left({\textstyle \o"#,
    r#"peratorname{f}\left({\textstyle \operatorname{f}\left({\textstyle \operatorname{"#,
    r#"f}\left({\textstyle \operatorname{f}\left({\textstyle \operatorname{f}\left({eee"#,
    r#"eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"#,
    r#"eeeeeeeeeeeeeeeeeeeeeeeeeeee\textstyle \operatorname{f}\left({\textstyle \operat"#,
    r#"orname{f}\left({\textstyle \operatorname{f}\left({\textstyle \operatorname{f}\le"#,
    r#"ft({\textstyle \operatorname{f}\left({\textstyle \operatorname{f}\left(x\right)}"#,
    r#"\right)}\right)}\right)}\right)}\right)}\right)}\right)}\right)}\right)}\right)}"#,
    r#"\right)}\right)}\right)}\right)}\right)}\right)}\right)}\right)}\right)}"#,
);

#[test]
fn a_style_switch_anywhere_leaves_the_marks_settled() {
    // The fuzz input (`fuzz_latex_roundtrip`), and its least form: a run in a
    // style is a row of its own in MathML.
    assert!(settles(r"e\textstyle \operatorname{f}\left(x\right)"));
    let nested = format!(
        "{}x{}",
        r"{\textstyle \operatorname{f}\left(".repeat(20),
        r"\right)}".repeat(20)
    );
    settles(&nested);
    assert!(settles(FUZZ_STYLED_APPLICATIONS));
    let marked = from_latex(r"e\textstyle \operatorname{f}\left(x\right)")
        .unwrap()
        .to_mathml_with(&on())
        .unwrap();
    assert_eq!(applications(&marked), 1, "{marked}");

    let switches = [
        r"\textstyle",
        r"\displaystyle",
        r"\scriptstyle",
        r"\scriptscriptstyle",
        r"\large",
        r"\small",
        r"\color{red}",
    ];
    let arguments = ["x", r"\left(x\right)", r"\frac{a}{b}"];
    let places = [
        "{S} H A",
        "e {S} H A",
        "e H {S} A",
        "H {S} A",
        "e H A {S} + y",
        "H A {S}",
        "H A {S} y",
        "{S} e H A {T} y",
        "e {S} H A {T} H A",
        "{e {S} H A} z",
        "e {{S} H A} + z",
        r"\frac{e {S} H A}{2}",
        "e {S} H A, {T} H A",
        "{S} H {T} A",
    ];
    let mut checked = 0;
    let mut total = 0;
    for s in switches {
        for t in [r"\textstyle", r"\large", r"\color{blue}"] {
            for argument in arguments {
                for place in places {
                    let latex = place
                        .replace("{S}", s)
                        .replace("{T}", t)
                        .replace('H', r"\operatorname{foo}")
                        .replace('A', argument);
                    total += 1;
                    checked += usize::from(settles(&latex));
                }
            }
        }
    }
    // Nearly all are checked; only unmarked MathML that a second write
    // changes is left out (792 of 882 are checked).
    assert!(checked * 100 >= total * 85, "{checked} of {total}");
}

#[test]
fn marking_a_row_of_style_runs_is_linear() {
    // Many switches first, then many runs in a style, each with an
    // application: a run that looked back over the row would make four times
    // the row take sixteen times as long.
    let row = |scale: usize| {
        let latex = format!(
            r"\mathord{{{}{}}}",
            r"\displaystyle\textstyle".repeat(1_000 * scale),
            r"\operatorname{f} x \scriptstyle".repeat(500 * scale)
        );
        from_latex(&latex).unwrap()
    };
    let time = |parsed: &mathema::ConvertResult| {
        (0..3)
            .map(|_| {
                let start = std::time::Instant::now();
                let written = parsed.to_mathml_with(&on()).unwrap();
                let elapsed = start.elapsed();
                assert!(applications(&written) > 0);
                elapsed
            })
            .min()
            .unwrap()
    };
    let (small, large) = (row(1), row(4));
    let (small, large) = (time(&small), time(&large));
    assert!(
        large < small * 8 + std::time::Duration::from_millis(50),
        "{small:?} for one, {large:?} for four times as much"
    );
}

#[test]
fn a_function_after_a_large_operators_function_body_marks_the_same_again() {
    // `fuzz_latex_roundtrip`: the body of `\int` is the first `supp`, which
    // the MathML has beside the second one; read back, the second one was
    // marked, as after any function, but not on the first write.
    use mathema::ast::normalize::normalize_compact_expr;
    use mathema::reader::Reader;
    use mathema::reader::latex::LatexReader;
    use mathema::reader::mathml::MathmlReader;
    use mathema::writer::Writer;
    use mathema::writer::mathml::MathmlWriter;
    for latex in [
        r"\int\operatorname{supp}\operatorname{supp} Y",
        r"K\int\operatorname{supp}\operatorname{supp} Y",
        r"\int x=\operatorname{supp} Y",
        r"\operatorname{supp}\int\operatorname{supp} Y",
        r"\int\int\operatorname{supp}\operatorname{supp} Y",
        r"Y\sqrt{\operatorname{supp} \mathrm{a} \sum_i ,}",
        r"\operatorname{supp} x \int \sin y",
    ] {
        assert!(settles(latex), "{latex}");
        let plain_config = Config::default();
        let mut read = LatexReader::parse_compact(latex, &plain_config).unwrap();
        normalize_compact_expr(&mut read.expr).unwrap();
        let marked = MathmlWriter::write_compact(&read.expr, &on()).unwrap();
        let reread = MathmlReader::parse_compact(&marked, &plain_config).unwrap();
        let again = MathmlWriter::write_compact(&reread.expr, &on()).unwrap();
        assert_eq!(again, marked, "{latex}");
    }
}

#[test]
fn a_class_atom_written_as_its_content_is_classed_as_its_content() {
    // MathML has no class for `\mathbin{x}`: it is written `<mi>x</mi>` and
    // read back as an operand. Taken as a binary operator, it ended the
    // argument of `supp` on the first write but not on the second.
    for latex in [
        r"\operatorname{supp} x \mathbin{x}",
        r"\operatorname{supp} x \mathrel{x} y",
        r"\operatorname{supp} x \mathpunct{x}",
        r"\colorbox{red}{$\operatorname{supp} x \mathbin{x}$}",
    ] {
        assert!(settles(latex), "{latex}");
        let parsed = from_latex(latex).unwrap();
        assert_eq!(
            parsed.to_mathml_with(&on()).unwrap(),
            parsed.to_mathml().unwrap(),
            "{latex}"
        );
    }
    // A class atom MathML writes as an operator still ends the argument;
    // one written as an operand is one.
    for latex in [
        r"\operatorname{supp} \mathord{x} +",
        r"\operatorname{supp} x \mathbin{+} 1",
        r"\operatorname{foo} x \bmod 2",
    ] {
        assert!(settles(latex), "{latex}");
        let marked = from_latex(latex).unwrap().to_mathml_with(&on()).unwrap();
        assert_eq!(applications(&marked), 1, "{latex}: {marked}");
    }
}

#[test]
fn a_composed_relation_ends_the_argument_after_a_reread_too() {
    // `\colonapprox` is `<mo>∶≈</mo>`, which read back as an ordinary
    // symbol: the relation ended the argument of `sh` on the first write,
    // the ordinary symbol not on the second. It reads back as the relation.
    for latex in [
        r"\sh D\colonapprox",
        r"\let\\\sh\\D\colonapprox",
        r"\operatorname{supp} x \Colonsim y",
        r"\operatorname{supp} x \approxcoloncolon y",
        r"\operatorname{supp} x \mathord{\colonapprox} y",
    ] {
        assert!(settles(latex), "{latex}");
    }
    let marked = from_latex(r"\sh D\colonapprox")
        .unwrap()
        .to_mathml_with(&on())
        .unwrap();
    assert_eq!(applications(&marked), 1, "{marked}");
}
