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

#[test]
fn each_application_is_a_level_of_nesting() {
    let nested = |depth: usize| {
        format!(
            "{}x{}",
            r"\operatorname{foo}\left(".repeat(depth),
            r"\right)".repeat(depth)
        )
    };
    let shallow = from_latex(&nested(63)).unwrap();
    let marked = shallow.to_mathml_with(&on()).unwrap();
    assert_eq!(applications(&marked), 63);
    assert_eq!(
        from_mathml(&marked).unwrap().expr(),
        from_mathml(&shallow.to_mathml().unwrap()).unwrap().expr()
    );
    // One more is deeper than the reader's limit, which the plain MathML is not.
    let deep = from_latex(&nested(64)).unwrap();
    assert!(from_mathml(&deep.to_mathml().unwrap()).is_ok());
    let error = from_mathml(&deep.to_mathml_with(&on()).unwrap()).unwrap_err();
    assert!(
        error.to_string().contains("maximum nesting depth"),
        "{error}"
    );
}
