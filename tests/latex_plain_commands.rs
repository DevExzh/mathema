//! Commands and environments added for #30, by what they are read as.

use mathema::{from_latex, from_mathml};

fn latex(source: &str) -> String {
    from_latex(source).unwrap().to_latex().unwrap()
}

#[test]
fn commands_are_read_as_the_constructs_they_are() {
    for (source, same) in [
        (
            r"\matrix{a&b\cr c&d}",
            r"\begin{matrix}a&b\\c&d\end{matrix}",
        ),
        (r"\pmatrix{a\cr b\cr}", r"\begin{pmatrix}a\\b\end{pmatrix}"),
        (r"\cases{a&b\cr c&d}", r"\begin{cases}a&b\\c&d\end{cases}"),
        (
            r"\eqalign{a&=b\cr c&=d}",
            r"\begin{aligned}a&=b\\c&=d\end{aligned}",
        ),
        (
            r"\displaylines{a\cr b}",
            r"\begin{gathered}a\\b\end{gathered}",
        ),
        (r"\root n+1\of{x}", r"\sqrt[n+1]{x}"),
        (r"\root {\root 2\of 3}\of x", r"\sqrt[{\sqrt[2]{3}}]{x}"),
        (
            r"a\buildrel \alpha\over= b",
            r"a\mathrel{\overset{\alpha}{=}}b",
        ),
        (
            r"\raise2pt{x}\lower 2pt{y}",
            r"\raisebox{2pt}{$x$}\raisebox{-2pt}{$y$}",
        ),
        (r"\symbf{x}\symup{y}", r"\mathbf{x}\mathup{y}"),
        (r"\stackbin{a}{+}", r"\mathbin{\mathop{+}\limits^{a}}"),
        (r"\begin{math}a\end{math}", "a"),
        (
            r"\begin{xalignat}{1}a&=b\end{xalignat}",
            r"\begin{alignat}{1}a&=b\end{alignat}",
        ),
        (r"{\mit x}", r"{\it x}"),
        (r"\blueD{x}", r"\textcolor{#11accd}{x}"),
        (r"\framebox[1em][l]{x}\makebox{y}", r"\fbox{x}\mbox{y}"),
        (r"\text{\textcolor{red}{}}", r"\text{}"),
        (r"\mbox{a\textcolor{red}{}}", r"\mbox{a}"),
        (
            r"\text{a\textcolor{red}{b}}",
            r"\text{a}\textcolor{red}{\text{b}}",
        ),
    ] {
        assert_eq!(latex(source), latex(same), "{source}");
    }
}

/// What has no shorter spelling keeps its own output through every reader.
#[test]
fn commands_round_trip() {
    for source in [
        r"\smallint x",
        r"a\smallint_0^1 x",
        r"\begin{darray}{c|c}\frac{a}{b}&1\end{darray}",
        r"\begin{eqnarray}a&=&b\\&=&c\end{eqnarray}",
        r"\sum_{\begin{subarray}{l}i\\j<n\end{subarray}}a",
        r"\mathsfup{x}\mathbfsfup{y}\mathbfsfit{z}",
    ] {
        let parsed = from_latex(source).unwrap();
        let written = parsed.to_latex().unwrap();
        assert_eq!(latex(&written), written, "{source}");
        let mathml = parsed.to_mathml().unwrap();
        let back = from_mathml(&mathml).unwrap();
        assert_eq!(back.to_mathml().unwrap(), mathml, "{source}");
    }
    assert_eq!(latex(r"\smallint x"), r"\smallint x");
    let mathml = from_latex(r"\smallint x").unwrap().to_mathml().unwrap();
    assert!(mathml.contains(r#"largeop="false""#), "{mathml}");
    let sign = r#"<math display="block"><mo largeop="false">∫</mo><mi>x</mi></math>"#;
    assert_eq!(
        from_mathml(sign).unwrap().to_latex().unwrap(),
        r"\smallint x"
    );
    assert_eq!(latex(r"\mathord{\int}x"), r"\mathord{\int}x");
}

/// A delimited argument that has no delimiter is an error, not a panic.
#[test]
fn malformed_plain_commands_are_errors() {
    for source in [
        r"\root 3",
        r"\root 3}\of x",
        r"\buildrel a",
        r"\matrix",
        r"\matrix{a}}",
        r"\cases{a\end{b}}",
        r"\raise",
        r"\raise x",
    ] {
        assert!(from_latex(source).is_err(), "{source}");
    }
}

/// Sans-serif letters of math keep their weight and slant in LaTeX, which has
/// no command for them.
#[test]
fn sans_serif_weight_and_slant_are_written() {
    for (source, written) in [
        (r"\mathsfup{x}", r"\mathsf{x}"),
        (r"\mathbfsfup{x}", r"\mathbf{\mathsf{x}}"),
        (r"\mathsfit{x}", r"\mathit{\mathsf{x}}"),
        (r"\mathbfsfit{x}", r"\boldsymbol{\mathsf{x}}"),
    ] {
        let (out, diagnostics) = from_latex(source)
            .unwrap()
            .to_latex_with_diagnostics()
            .unwrap();
        assert_eq!(out, written);
        assert_eq!(latex(&out), out);
        assert_eq!(diagnostics.len(), usize::from(source != r"\mathsfup{x}"));
    }
}
