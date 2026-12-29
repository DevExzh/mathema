//! External check for the portable pdfLaTeX output profile.

use mathema::{Config, LatexProfile, from_latex_with, from_unicode_math_with};
use std::fs;
use std::process::Command;

#[test]
fn own_color_boxes_keep_their_math_body_on_reread() {
    let tex = mathema::from_latex(r"\colorbox{yellow}{$\frac ab$}").unwrap();
    let xml = mathema::from_mathml(
        // `menclose notation="box"` is a frame; a padded background is the
        // MathML spelling of `\colorbox`.
        "<mpadded style='padding: 0.3em' mathbackground='yellow'><mfrac><mi>a</mi><mi>b</mi></mfrac></mpadded>",
    )
    .unwrap();
    for parsed in [tex, xml] {
        let latex = parsed.to_latex().unwrap();
        assert_eq!(latex, r"\colorbox{yellow}{$\frac{a}{b}$}");
        let reread = mathema::from_latex(&latex).unwrap();
        assert_eq!(reread.expr(), parsed.expr());
        assert_eq!(reread.to_latex().unwrap(), latex);
    }
    let nested = mathema::from_latex(r"\fcolorbox{blue}{red}{\colorbox{yellow}{x^2}}").unwrap();
    let latex = nested.to_latex().unwrap();
    assert_eq!(
        latex,
        r"\fcolorbox{blue}{red}{$\colorbox{yellow}{$x^{2}$}$}"
    );
    assert_eq!(mathema::from_latex(&latex).unwrap().expr(), nested.expr());
}

/// What KaTeX 0.16 and MathJax 4 write for `\colorbox{yellow}{$\frac ab$}`:
/// the math body stays, and the padding and paint they spell as `mpadded`
/// dimensions are reported.
#[test]
fn producer_color_boxes_keep_their_math_body() {
    for xml in [
        r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><semantics><mrow><mpadded width="+6pt" height="+6pt" lspace="3pt" voffset="3pt" mathbackground="yellow"><mstyle scriptlevel="0" displaystyle="false"><mstyle scriptlevel="0" displaystyle="false"><mfrac><mi>a</mi><mi>b</mi></mfrac></mstyle></mstyle></mpadded></mrow><annotation encoding="application/x-tex">\colorbox{yellow}{$\frac ab$}</annotation></semantics></math>"#,
        r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block"><mpadded mathbackground="yellow" width="+10px" height="+5px" depth="+5px" lspace="5px"><mrow data-mjx-texclass="ORD"><mfrac><mi>a</mi><mi>b</mi></mfrac></mrow></mpadded></math>"#,
    ] {
        let parsed = mathema::from_mathml(xml).unwrap();
        let latex = parsed.to_latex().unwrap();
        assert!(latex.contains(r"\frac{a}{b}"), "{latex}");
        assert!(
            parsed
                .diagnostics()
                .iter()
                .any(|d| d.message.contains("mpadded") && d.message.contains("mathbackground")),
            "{:?}",
            parsed.diagnostics()
        );
    }
}

/// KaTeX's `\boxed{x}` is a frame.
#[test]
fn producer_frames_stay_frames() {
    let xml = r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><semantics><mrow><menclose notation="box"><mstyle scriptlevel="0" displaystyle="false"><mi>x</mi></mstyle></menclose></mrow><annotation encoding="application/x-tex">\boxed{x}</annotation></semantics></math>"#;
    let latex = mathema::from_mathml(xml).unwrap().to_latex().unwrap();
    assert!(latex.starts_with(r"\boxed{"), "{latex}");
}

/// A MathML box with a background is a frame around a fill: LaTeX writes
/// it with `\fcolorbox`, in black where MathML draws the text's color.
#[test]
fn filled_mathml_frames_keep_their_frame() {
    let parsed = mathema::from_mathml(
        "<menclose notation='box' mathbackground='yellow'><mfrac><mi>a</mi><mi>b</mi></mfrac></menclose>",
    )
    .unwrap();
    let (latex, diagnostics) = parsed.to_latex_with_diagnostics().unwrap();
    assert_eq!(latex, r"\fcolorbox{black}{yellow}{$\frac{a}{b}$}");
    assert!(
        diagnostics.iter().any(|d| d.message.contains("black")),
        "{diagnostics:?}"
    );
    let reread = mathema::from_latex(&latex).unwrap();
    assert_eq!(reread.to_latex().unwrap(), latex);
}

#[test]
fn portable_symbols_keep_their_atom_class_and_report_unmapped_text() {
    use mathema::ast::{MathExpr, MathNode, SymbolKind};
    use mathema::writer::{Writer, latex::LatexWriter};
    let config = Config::default().with_latex_profile(LatexProfile::PdfLaTeX);
    let relation = MathExpr::inline(vec![MathNode::Symbol(SymbolKind::Relation, "𝜶".into())]);
    let latex = LatexWriter::write(&relation, &config).unwrap();
    assert!(latex.contains(r"\mathrel{\boldsymbol{\alpha}}"), "{latex}");

    let text = mathema::from_mathml_with("<math><mtext>中</mtext></math>", &config).unwrap();
    let (output, diagnostics) = text.to_latex_with_diagnostics().unwrap();
    assert!(output.contains('中'));
    assert!(diagnostics.iter().any(|d| d.message.contains("U+4E2D")));
}

#[test]
fn portable_unfilled_frame_preserves_inherited_ink_on_reread() {
    let pdf = Config::default().with_latex_profile(LatexProfile::PdfLaTeX);
    let expected = mathema::from_mathml(
        "<mstyle mathcolor='blue'><menclose notation='box' style='border-color: red'><mi>x</mi></menclose></mstyle>",
    )
    .unwrap();
    for fill in [
        "transparent",
        "#ffffff00",
        "var(--fill)",
        "url(#missing)",
        "#fg0",
    ] {
        let source = format!(r"\textcolor{{blue}}{{\fcolorbox{{red}}{{{fill}}}{{$x$}}}}");
        let parsed = from_latex_with(&source, &pdf).unwrap();
        let (latex, losses) = parsed.to_latex_with_diagnostics().unwrap();
        assert!(!losses.is_empty(), "{source}");
        let reread = from_latex_with(&latex, &pdf).unwrap();
        assert_eq!(reread.expr(), expected.expr(), "{latex}");
        assert!(reread.diagnostics().is_empty());
        let (second, diagnostics) = reread.to_latex_with_diagnostics().unwrap();
        assert_eq!(second, latex);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }
}

/// Panics unless `pdflatex` runs. The tests that compile with it are
/// ignored by default; `scripts/external_compat.sh` (the CI external
/// compatibility job) runs them with `--include-ignored`.
fn require_pdflatex() {
    assert!(
        Command::new("pdflatex")
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success()),
        "pdflatex is not installed"
    );
}

#[test]
#[ignore = "needs pdflatex; scripts/external_compat.sh runs it"]
fn portable_colored_math_compiles_and_reimports() {
    require_pdflatex();

    let config = Config::default().with_latex_profile(LatexProfile::PdfLaTeX);
    for input in [
        r"\colorbox{red}{x^2+\frac{a}{b}}",
        r"\fcolorbox{red}{#ff0000}{x^2+\frac{a}{b}}",
        r"\fcolorbox{#ff0000}{green}{x^2}",
        r"\colorbox{red}{\fcolorbox{#f00}{blue}{x^2+\frac{a}{b}}}",
        r"\fcolorbox{#f00}{green}{\colorbox{blue}{\frac{a_1}{b^2}}}",
        r"\textcolor{blue}{\fcolorbox{red}{transparent}{\frac ab}}",
        r"\fcolorbox{#f03}{var(--fill)}{\fcolorbox{red}{#ff00}{x^2}}",
    ] {
        let directory = tempfile::tempdir().expect("temporary LaTeX directory");
        let result = from_latex_with(input, &config).expect(input);
        let latex = result.to_latex_with(&config).expect(input);
        let reread = from_latex_with(&latex, &config)
            .expect("portable profile output should be readable")
            .to_latex_with(&config)
            .expect("portable profile output should be stable");
        assert_eq!(reread, latex, "{input}");

        let source = format!(
            "\\documentclass{{article}}\n\\usepackage{{amsmath,amssymb,xcolor}}\n\\begin{{document}}\n$ {latex} $\n\\end{{document}}\n"
        );
        let tex = directory.path().join("profile.tex");
        fs::write(&tex, source).expect("write LaTeX profile fixture");
        let output = Command::new("pdflatex")
            .current_dir(directory.path())
            .args([
                "-interaction=nonstopmode",
                "-halt-on-error",
                "-no-shell-escape",
                "-output-directory",
            ])
            .arg(directory.path())
            .arg(&tex)
            .output()
            .expect("run pdflatex");
        assert!(
            output.status.success(),
            "pdflatex rejected {latex:?}\n{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
#[ignore = "needs pdflatex; scripts/external_compat.sh runs it"]
fn portable_profile_compiles_unicode_math_alphabets() {
    require_pdflatex();
    let config = Config::default().with_latex_profile(LatexProfile::PdfLaTeX);
    let directory = tempfile::tempdir().expect("temporary LaTeX directory");
    for input in ["𝔤", "𝖠𝖡𝖢𝖣", "𝚌𝚘𝚍𝚎", "𝐯", "𝕮", "𝜶", "𝝏", "𝜶x", "ℕ⊂ℤ⊂ℚ⊂ℝ"]
    {
        let fragment = from_unicode_math_with(input, &config)
            .unwrap()
            .to_latex_with(&config)
            .unwrap();
        let source = format!(
            r#"\documentclass{{article}}\usepackage{{amsmath,amssymb,xcolor}}\begin{{document}}$ {fragment} $\end{{document}}"#
        );
        let tex = directory.path().join("unicode.tex");
        fs::write(&tex, source).unwrap();
        let output = Command::new("pdflatex")
            .args([
                "-interaction=nonstopmode",
                "-halt-on-error",
                "-no-shell-escape",
                "-output-directory",
            ])
            .arg(directory.path())
            .arg(&tex)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{input:?} -> {fragment:?}\n{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}
