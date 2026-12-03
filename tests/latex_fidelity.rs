//! LaTeX reading and writing that follows TeX and KaTeX: what they accept,
//! what they reject, and what a written formula reads back as.

use mathema::error::Config;
use mathema::{Format, convert_with, convert_with_config_and_diagnostics};

/// Write `input` as LaTeX, then check that the output reads back to itself.
fn stable_latex(input: &str, from: Format) -> String {
    let once = convert_with(input, from, Format::LaTeX, &Config::default())
        .unwrap_or_else(|e| panic!("{input:?}: {e}"));
    let twice = convert_with(&once, Format::LaTeX, Format::LaTeX, &Config::default())
        .unwrap_or_else(|e| panic!("{once:?} does not read back: {e}"));
    assert_eq!(once, twice, "{input:?} is not stable");
    once
}

// An empty operator draws nothing, so LaTeX gets nothing (or an empty group
// where a slot needs one), never a stand-in glyph.
#[test]
fn empty_symbol_writes_no_placeholder_glyph() {
    for (mathml, latex) in [
        ("<math><mi>a</mi><mo/><mi>b</mi></math>", "ab"),
        ("<math><mo/></math>", ""),
        ("<math><msup><mo/><mn>2</mn></msup></math>", "{}^{2}"),
        (
            "<math><mover><mi>x</mi><mo/></mover></math>",
            r"\overset{}{x}",
        ),
        ("<math><mi>sin</mi><mo/><mi>x</mi></math>", r"\sin x"),
        ("<math><mo>(</mo><mo/><mo>)</mo></math>", "()"),
    ] {
        let (out, diagnostics) = convert_with_config_and_diagnostics(
            mathml,
            Format::MathML,
            Format::LaTeX,
            &Config::default(),
        )
        .unwrap();
        assert_eq!(out, latex, "{mathml}");
        assert!(diagnostics.is_empty(), "{mathml}: {diagnostics:?}");
        assert!(!stable_latex(mathml, Format::MathML).contains('?'));
    }
}

// A large operator is no `\genfrac` delimiter (TeX inserts the null one,
// KaTeX drops it): it must not be kept on the first read only to be lost on
// the second.
#[test]
fn genfrac_large_operator_is_no_delimiter() {
    for (input, latex) in [
        (r"\genfrac\intop{}{}{}{a}{b}", r"\frac{a}{b}"),
        (r"\genfrac(\sum{}{}{a}{b}", r"\genfrac{(}{}{}{}{a}{b}"),
    ] {
        let (out, diagnostics) = convert_with_config_and_diagnostics(
            input,
            Format::LaTeX,
            Format::LaTeX,
            &Config::default(),
        )
        .unwrap();
        assert_eq!(out, latex, "{input}");
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("is not a delimiter")),
            "{input}: {diagnostics:?}"
        );
        assert_eq!(stable_latex(input, Format::LaTeX), latex);
    }
    // The three fuzz_latex_roundtrip artifacts reduce to this one.
    stable_latex(
        "\\genfrac\\frac\\ijt\\s\n\\intop\\olive[:m\t\t\nijt",
        Format::LaTeX,
    );
}
