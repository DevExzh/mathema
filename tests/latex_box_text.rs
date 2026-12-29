//! LaTeX sets the content of `\fbox`, `\colorbox` and `\raisebox` as text, and
//! that of `\boxed` as mathematics.

use mathema::from_latex;

fn latex(source: &str) -> String {
    from_latex(source).unwrap().to_latex().unwrap()
}

#[test]
fn boxes_hold_text() {
    for (source, same) in [
        (r"\fbox{ab}", r"\boxed{\text{ab}}"),
        (r"\framebox[2em]{ab}", r"\boxed{\text{ab}}"),
        (r"\fbox{a $x^2$}", r"\boxed{\text{a }x^2}"),
        (r"\fbox{Note \dots}", r"\boxed{\text{Note …}}"),
        (
            r"\fbox{\textcolor{#ff0000}{R} t}",
            r"\boxed{\textcolor{#ff0000}{\text{R}}\text{ t}}",
        ),
        (r"\raisebox{1em}{ab}", r"\raisebox{1em}{$\text{ab}$}"),
        (
            r"\colorbox{red}{a\textbf{b}}",
            r"\colorbox{red}{$\text{a\textbf{b}}$}",
        ),
    ] {
        assert_eq!(latex(source), latex(same), "{source}");
    }
    assert!(!latex(r"\boxed{ab}").contains("text"));
}

/// These are errors in LaTeX. They are read as before, as mathematics.
#[test]
fn mathematics_in_a_text_box_is_read() {
    for (source, same) in [
        (r"\fbox{x^2}", r"\boxed{x^2}"),
        (r"\fbox{\frac{a}{b}}", r"\boxed{\frac{a}{b}}"),
        (r"\fbox{a\!b}", r"\boxed{a\!b}"),
        (r"\fbox{a\quad b}", r"\boxed{a\quad b}"),
        (r"\fbox{\|x\|}", r"\boxed{\|x\|}"),
        (r"\colorbox{red}{\alpha_1}", r"\colorbox{red}{$\alpha_1$}"),
    ] {
        assert_eq!(latex(source), latex(same), "{source}");
    }
}

#[test]
fn bold_capitals_are_upright() {
    for command in ["boldsymbol", "bm"] {
        let mathml = from_latex(&format!(r"\{command}{{\Gamma x}}"))
            .unwrap()
            .to_mathml()
            .unwrap();
        assert!(
            mathml.contains(r#"<mstyle mathvariant="bold"><mi>Γ</mi></mstyle><mi>x</mi>"#),
            "{mathml}"
        );
    }
}
