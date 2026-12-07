//! The parse-once route (`from_*(..).to_*()`) and the one-shot route
//! (`convert_with`) write the same bytes for every reader and writer, strict
//! and lenient, and report the same diagnostics: both write the tree the
//! reader built, normalized for the target by one function.

#[path = "support/route_parity.rs"]
mod parity;
use mathema::Format;
use parity::{LATEX, MATHML, UNICODE_MATH, assert_parity};

#[test]
fn latex_is_written_alike_on_both_routes() {
    for input in LATEX {
        assert_parity(input, Format::LaTeX);
    }
}

#[test]
fn mathml_is_written_alike_on_both_routes() {
    for input in MATHML {
        assert_parity(input, Format::MathML);
    }
}

#[test]
fn unicode_math_is_written_alike_on_both_routes() {
    for input in UNICODE_MATH {
        assert_parity(input, Format::UnicodeMath);
    }
}

/// Package translations are written without a group of their own, on both
/// routes, as `convert` always wrote them.
#[test]
fn package_translations_have_no_extra_group() {
    for (input, latex) in [
        (r"\SI{9.8}{m/s^2}", r"9.8\,\mathrm{m}/\mathrm{s}^{2}"),
        (r"\ce{H2O}", r"\mathrm{H}_{2}\mathrm{O}"),
        (r"\num{1.5e3}", r"1.5\times 10^{3}"),
        (r"\pu{123 kJ/mol}", r"123\ \mathrm{kJ}/\mathrm{mol}"),
    ] {
        let result = mathema::from_latex(input).unwrap();
        assert_eq!(result.to_latex().unwrap(), latex, "{input}");
        let mathml = result.to_mathml().unwrap();
        assert!(
            mathml.starts_with(
                r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">"#
            ) && !mathml.contains(r#"display="block"><mrow>"#),
            "{input}: {mathml}"
        );
    }
    let sideset = mathema::from_latex(r"\sideset{_a^b}{_c^d}\sum")
        .unwrap()
        .to_mathml()
        .unwrap();
    assert!(
        sideset.contains(
            r#"display="block"><mrow data-mjx-texclass="ORD"></mrow><mrow data-mjx-texclass="OP"><msubsup><mmultiscripts>"#
        ),
        "{sideset}"
    );
}

/// The renderer sets a group as one atom, as TeX does, on both routes: an
/// empty group after a relation keeps the space after it.
#[cfg(feature = "render")]
#[test]
fn rendering_keeps_groups_as_atoms() {
    let width = |latex: &str| {
        let svg = mathema::convert(latex, Format::LaTeX, Format::Svg).unwrap();
        let start = svg.find("width=\"").unwrap() + 7;
        let end = start + svg[start..].find('"').unwrap();
        svg[start..end].parse::<f64>().unwrap()
    };
    assert!(width("x={}") > width("x="), "x={{}} lost the space after =");
    assert!(width("a{+b}") < width("a+b"), "{{+b}} spaced + as binary");
    assert!(width("{a,}b") < width("a,b"), "{{a,}} spaced the comma");
}
