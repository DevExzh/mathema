//! `Config::ignore_color` removes every color of the input, whichever reader
//! read it, before any writer or renderer sees it.

use mathema::{
    Config, Format, convert_with_config_and_diagnostics, from_latex_with, from_mathml_with,
    from_mtef_with, from_omml_with, from_unicode_math_with,
};

fn ignoring() -> Config {
    Config::default().with_ignore_color(true)
}

/// Every text output of a result, for checking that none has a color.
fn outputs(result: &mathema::ConvertResult) -> Vec<String> {
    let all = vec![
        result.to_latex().unwrap(),
        result.to_mathml().unwrap(),
        result.to_omml().unwrap(),
        result.to_unicode_math().unwrap(),
    ];
    #[cfg(feature = "render")]
    let all = {
        let mut all = all;
        all.push(result.to_svg().unwrap());
        all.push(result.to_svg_text().unwrap());
        all
    };
    all
}

fn assert_uncolored(what: &str, result: &mathema::ConvertResult) {
    let latex = result.to_latex().unwrap();
    for command in [
        r"\color",
        r"\textcolor",
        r"\colorbox",
        r"\fcolorbox",
        r"\cellcolor",
    ] {
        assert!(!latex.contains(command), "{what}: {latex}");
    }
    let mathml = result.to_mathml().unwrap();
    for attribute in ["mathcolor", "mathbackground", "color:"] {
        assert!(!mathml.contains(attribute), "{what}: {mathml}");
    }
    let omml = result.to_omml_with_diagnostics().unwrap();
    assert!(!omml.0.contains("color"), "{what}: {}", omml.0);
    // OMML approximates the kerns of a `\colorbox`; nothing is said about
    // color.
    assert!(
        !omml
            .1
            .iter()
            .any(|d| d.message.to_ascii_lowercase().contains("colo")),
        "{what}: {:?}",
        omml.1
    );
    #[cfg(feature = "render")]
    for svg in [result.to_svg().unwrap(), result.to_svg_text().unwrap()] {
        // Everything is painted in the current color, or not at all.
        let body = svg.split("</metadata>").last().unwrap();
        for paint in ["fill=\"", "stroke=\""] {
            for value in body.split(paint).skip(1) {
                let value = value.split('"').next().unwrap();
                assert!(
                    matches!(value, "currentColor" | "none"),
                    "{what}: {paint}{value} in {body}"
                );
            }
        }
    }
    assert!(
        result.diagnostics().is_empty(),
        "{what}: {:?}",
        result.diagnostics()
    );
}

#[test]
fn latex_colors_are_removed() {
    let cases = [
        // A color is a group of its content, as in the renderer.
        (r"\color{red}x+y", "{x+ y}"),
        (r"a\textcolor{red}{+}b", "a+ b"),
        (r"\textcolor{blue}{\frac{a}{b}}", r"\frac{a}{b}"),
        (r"{\color{red} a \over b}", r"\frac{a}{b}"),
        // `\colorbox` keeps its `\fboxsep` kerns, as LaTeX's monochrome
        // option does.
        (r"\colorbox{red}{x}", r"{\hspace{0.3em}x\hspace{0.3em}}"),
        // `\fcolorbox` keeps its frame.
        (r"\fcolorbox{blue}{red}{x}", r"\boxed{x}"),
        // colortbl's backgrounds take no space.
        (
            r"\begin{array}{cc}\cellcolor{red}x & y\\\rowcolor{blue} z & w\end{array}",
            r"\begin{array}{cc} x & y \\ z & w \end{array}",
        ),
        (r"\definecolor{c}{rgb}{1,0,0}\color{c}x", "x"),
        (r"\color{red!50!blue}x", "x"),
        (r"\textcolor{red}{\color{blue}x}", "x"),
    ];
    for (input, expected) in cases {
        let result = from_latex_with(input, &ignoring()).unwrap();
        assert_eq!(result.to_latex().unwrap(), expected, "{input}");
        assert_uncolored(input, &result);
        // Without the option the colors stay.
        let colored = mathema::from_latex(input).unwrap();
        assert_ne!(colored.to_latex().unwrap(), expected, "{input}");
    }
}

/// The renderer draws what LaTeX's monochrome option draws: a `\colorbox`
/// is as wide as it was, without a background.
#[cfg(feature = "render")]
#[test]
fn rendering_keeps_the_box_geometry() {
    let options = mathema::RenderOptions::default();
    let width = |input: &str, config: &Config| {
        let result = from_latex_with(input, config).unwrap();
        mathema::prepare_render(&result.expr(), &options)
            .unwrap()
            .geometry(&options)
            .unwrap()
            .width_px
    };
    for input in [
        r"a+\colorbox{red}{x}+b",
        r"a+\fcolorbox{blue}{red}{x}+b",
        r"a+\textcolor{red}{x}+b",
    ] {
        let colored = width(input, &Config::default());
        let plain = width(input, &ignoring());
        assert!(
            (colored - plain).abs() < 1e-9,
            "{input}: {colored} vs {plain}"
        );
    }
}

#[test]
fn mathml_colors_are_removed() {
    let cases = [
        (
            r#"<math><mstyle mathcolor="red"><mi>x</mi><mo>+</mo><mi>y</mi></mstyle></math>"#,
            "{x+ y}",
        ),
        (r##"<math><mi mathcolor="#00ff00">x</mi></math>"##, "x"),
        (r#"<math><mi color="blue">x</mi></math>"#, "x"),
        (
            r#"<math><menclose notation="box" style="background-color: red"><mi>x</mi></menclose></math>"#,
            r"{\hspace{0.3em}x\hspace{0.3em}}",
        ),
        (
            r#"<math><menclose notation="box" style="border-color: blue; background-color: red"><mi>x</mi></menclose></math>"#,
            r"\boxed{x}",
        ),
        (
            r#"<math><mrow mathbackground="red"><mi>x</mi></mrow></math>"#,
            "x",
        ),
    ];
    for (input, expected) in cases {
        let result = from_mathml_with(input, &ignoring()).unwrap();
        let latex = result.to_latex().unwrap();
        // A background without padding in MathML may be read as a box.
        assert!(
            latex == expected || latex == r"{\hspace{0.3em}x\hspace{0.3em}}",
            "{input}: {latex}"
        );
        assert_uncolored(input, &result);
    }
}

#[test]
fn omml_colors_are_removed() {
    let input = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><m:r><w:rPr><w:color w:val="FF0000"/></w:rPr><m:t>x</m:t></m:r><m:r><m:t>+</m:t></m:r><m:r><w:rPr><w:color w:val="0000FF"/></w:rPr><m:t>y</m:t></m:r></m:oMath>"#;
    let colored = from_omml_with(input, &Config::default()).unwrap();
    assert!(colored.to_latex().unwrap().contains(r"\textcolor"));
    let result = from_omml_with(input, &ignoring()).unwrap();
    assert_eq!(result.to_latex().unwrap(), "x+ y");
    assert_uncolored("OMML", &result);
}

#[test]
fn mtef_colors_are_removed() {
    let mtef = mathema::from_latex(r"\color{red}{x}+\textcolor{blue}{y}")
        .unwrap()
        .to_mtef()
        .unwrap();
    let colored = from_mtef_with(&mtef, &Config::default()).unwrap();
    assert!(colored.to_latex().unwrap().contains(r"\textcolor"));
    let result = from_mtef_with(&mtef, &ignoring()).unwrap();
    assert_eq!(result.to_latex().unwrap(), "x+ y");
    assert_uncolored("MTEF", &result);
    // MTEF written from it has no color records: it reads back uncolored.
    let again = from_mtef_with(&result.to_mtef().unwrap(), &Config::default()).unwrap();
    assert_eq!(again.to_latex().unwrap(), "x+ y");
}

/// UnicodeMath has no color syntax; the option changes nothing there.
#[test]
fn unicode_math_is_unchanged() {
    for input in ["a/b+√x", "x_1^2", "(■(a&b@c&d))"] {
        let plain = from_unicode_math_with(input, &Config::default()).unwrap();
        let result = from_unicode_math_with(input, &ignoring()).unwrap();
        assert_eq!(outputs(&result), outputs(&plain), "{input}");
    }
}

/// `convert_with` applies it too, and reports nothing about the colors it
/// removed (OMML without host properties would otherwise warn).
#[test]
fn convert_applies_it_without_diagnostics() {
    let input = r"\textcolor{red}{x}+\colorbox{blue}{y}";
    let (_, diagnostics) =
        convert_with_config_and_diagnostics(input, Format::LaTeX, Format::Omml, &Config::default())
            .unwrap();
    assert!(!diagnostics.is_empty());
    for to in [
        Format::LaTeX,
        Format::MathML,
        Format::Omml,
        Format::Mtef,
        Format::UnicodeMath,
    ] {
        let (output, diagnostics) =
            convert_with_config_and_diagnostics(input, Format::LaTeX, to, &ignoring()).unwrap();
        // OMML and UnicodeMath approximate the kerns of `\colorbox`; nothing
        // is said about color.
        assert!(
            !diagnostics
                .iter()
                .any(|d| d.message.to_ascii_lowercase().contains("colo")),
            "{to}: {diagnostics:?}"
        );
        assert!(
            !output.to_ascii_lowercase().contains("color"),
            "{to}: {output}"
        );
    }
    assert_eq!(
        mathema::convert_with(input, Format::LaTeX, Format::LaTeX, &ignoring()).unwrap(),
        r"x+\hspace{0.3em}y\hspace{0.3em}"
    );
}
