//! UnicodeMath that `fuzz_unicode_math_roundtrip` found written so that it
//! read back otherwise: each input is checked as the fuzz target checks raw
//! UnicodeMath, its spelling through `convert()` is pinned, and it reads back
//! the same through LaTeX and MathML.

use mathema::{Format, convert, from_latex, from_mathml};

#[path = "support/unicode_math_roundtrip.rs"]
#[allow(dead_code)]
mod support;

/// `input` written as UnicodeMath, after checking that it reads back as it
/// was on every route.
fn settles(input: &str) -> String {
    if let Some((kind, what)) = support::check(input, Format::UnicodeMath) {
        panic!("{kind} of UnicodeMath {input}\n  {what}");
    }
    let mathml = |unicode: &str| {
        let mathml = convert(unicode, Format::UnicodeMath, Format::MathML).unwrap();
        support::structure(&convert(&mathml, Format::MathML, Format::MathML).unwrap())
    };
    let wanted = mathml(input);
    let written = convert(input, Format::UnicodeMath, Format::UnicodeMath).unwrap();
    assert_eq!(mathml(&written), wanted, "{input} written {written}");
    for via in [Format::LaTeX, Format::MathML] {
        let there = convert(&written, Format::UnicodeMath, via).unwrap();
        // What the writer reports lost is not expected back (MathML's
        // `<mover>` on a letter is a movable bound, `α^β`).
        let read = match via {
            Format::LaTeX => from_latex(&there),
            _ => from_mathml(&there),
        }
        .unwrap();
        let (back, losses) = read.to_unicode_math_with_diagnostics().unwrap();
        if !losses.is_empty() {
            continue;
        }
        assert_eq!(mathml(&back), wanted, "{input} through {via:?}: {there} / {back}");
        assert_eq!(
            convert(&back, Format::UnicodeMath, Format::UnicodeMath).unwrap(),
            back,
            "{input} through {via:?}"
        );
    }
    written
}

#[test]
fn an_accent_on_an_arrow_above_or_below_stays_on_the_arrow() {
    // An arrow first after `┴` or `┬` is a stretchy accent, and an accent
    // after it that accent's (`α┴→̂` is `\hat{\overrightarrow{α}}`): an arrow
    // with an accent above something is written in parentheses.
    for (input, written) in [
        ("α┴α┴→̂α┴α┴", "α┴(α┴(→̂)) \"α┴α┴\""),
        ("α┴(→̂)", "α┴(→̂)"),
        ("α┬(→̂)", "α┬(→̂)"),
        // A bare arrow is the accent, and one in parentheses the bound.
        ("α┴→̂", "〖α┴→〗̂"),
        ("α┴(→)", "α┴(→)"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
}

#[test]
fn a_number_after_a_number_stays_apart() {
    // The reader joins digits and a point after them into one number: a
    // number that starts with its point is set apart from a digit before it
    // where it keeps a script of its own.
    for (input, written) in [
        ("! 0 .100'", "!0 .100′"),
        ("0 .1^2", "0 .1^2"),
        ("2 .5_3", "2 .5_3"),
        ("x_1 .5", "x_1 .5"),
        ("1.5 .5", "1.5 .5"),
        // Unscripted, they are one number either way.
        ("0 .100", "0.100"),
        ("1. 5", "1.5"),
    ] {
        assert_eq!(settles(input), written, "{input}");
    }
}
