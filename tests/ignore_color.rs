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

/// How the LaTeX writer spells a `\colorbox` without its color: the box
/// that keeps its padding, painted in no color.
const PADDED: &str = r"\colorbox{transparent}";

fn assert_uncolored(what: &str, result: &mathema::ConvertResult) {
    let latex = result.to_latex().unwrap().replace(PADDED, "");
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
        (r"\color{red}x+y", "x+ y"),
        (r"a\textcolor{red}{+}b", "a+ b"),
        (r"\textcolor{blue}{\frac{a}{b}}", r"\frac{a}{b}"),
        (r"{\color{red} a \over b}", r"\frac{a}{b}"),
        // `\colorbox` keeps its padding, as LaTeX's monochrome option does.
        (r"\colorbox{red}{$x$}", r"\colorbox{transparent}{$x$}"),
        (
            r"\begin{array}{c}\colorbox{red}{$x$}\end{array}",
            r"\begin{array}{c} \colorbox{transparent}{$x$} \end{array}",
        ),
        // `\fcolorbox` keeps its frame.
        (r"\fcolorbox{blue}{red}{$x$}", r"\boxed{x}"),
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
    // pdfLaTeX has no transparent color: an `\fbox` without a rule is as
    // large.
    let config = ignoring().with_latex_profile(mathema::LatexProfile::PdfLaTeX);
    let result = from_latex_with(r"\colorbox{red}{$x$}", &config).unwrap();
    assert_eq!(
        result.to_latex().unwrap(),
        r"{\setlength{\fboxrule}{0pt}\fbox{\ensuremath{x}}}"
    );
}

/// Width, height and depth in ems.
#[cfg(feature = "render")]
fn extent(result: &mathema::ConvertResult) -> [f64; 3] {
    let options = mathema::RenderOptions::default().with_font_size_px(10.0);
    let geometry = mathema::prepare_render(&result.expr(), &options)
        .unwrap()
        .geometry(&options)
        .unwrap();
    [
        geometry.width_px / 10.0,
        geometry.baseline_px / 10.0,
        geometry.depth_px / 10.0,
    ]
}

#[cfg(feature = "render")]
fn assert_same_extent(what: &str, colored: [f64; 3], plain: [f64; 3]) {
    for (colored, plain) in colored.into_iter().zip(plain) {
        assert!(
            (colored - plain).abs() < 1e-9,
            "{what}: {colored} vs {plain}"
        );
    }
}

/// The renderer draws what LaTeX's monochrome option draws: a `\colorbox`
/// is as large as it was (padded by `\fboxsep` on every side, also in a
/// table cell), an `\fcolorbox` and a framed MathML box keep their frames,
/// and only a background that is all of a cell (colortbl) takes no space.
#[cfg(feature = "render")]
#[test]
fn rendering_keeps_the_box_geometry() {
    let latex = |input: &str, config: &Config| extent(&from_latex_with(input, config).unwrap());
    for input in [
        r"a+\colorbox{red}{$x$}+b",
        r"a+\colorbox{red}{$x$}",
        r"a+\fcolorbox{blue}{red}{$x$}+b",
        r"a+\textcolor{red}{x}+b",
        r"\begin{array}{c}\colorbox{red}{$x$}\end{array}",
    ] {
        assert_same_extent(
            input,
            latex(input, &Config::default()),
            latex(input, &ignoring()),
        );
    }
    for input in [
        r#"<math><mi>a</mi><menclose notation="box" mathbackground="red"><mi>x</mi></menclose></math>"#,
        r#"<math><mi>a</mi><menclose notation="box" style="background-color: red"><mi>x</mi></menclose></math>"#,
    ] {
        let colored = extent(&from_mathml_with(input, &Config::default()).unwrap());
        let plain = extent(&from_mathml_with(input, &ignoring()).unwrap());
        assert_same_extent(input, colored, plain);
        // The frame takes its rule beside the padding.
        let framed = latex(r"a\boxed{x}", &Config::default());
        assert_same_extent(input, plain, framed);
    }
    // MathML's padded background is `\colorbox`, and so is its geometry.
    let colorbox = latex(r"a\colorbox{red}{$x$}", &Config::default());
    for input in [
        r#"<math><mi>a</mi><mpadded style="padding: 0.3em" mathbackground="red"><mi>x</mi></mpadded></math>"#,
        r#"<math><mi>a</mi><mpadded style="padding: 0.3em" mathbackground="rgb(255 0 0 / 50%)"><mi>x</mi></mpadded></math>"#,
    ] {
        let colored = extent(&from_mathml_with(input, &Config::default()).unwrap());
        let plain = extent(&from_mathml_with(input, &ignoring()).unwrap());
        assert_same_extent(input, colored, plain);
        assert_same_extent(input, plain, colorbox);
    }
    // A cell background takes no space in LaTeX; the renderer draws a
    // colored one 0.1em past the content.
    for (input, plain) in [
        (
            r"\begin{array}{c}\cellcolor{red}x\end{array}",
            r"\begin{array}{c}x\end{array}",
        ),
        (
            r"\begin{array}{cc}\multicolumn{2}{c}{\cellcolor{red}x}\end{array}",
            r"\begin{array}{cc}\multicolumn{2}{c}{x}\end{array}",
        ),
        (
            r"\begin{array}{c}\rowcolor{red}x\end{array}",
            r"\begin{array}{c}x\end{array}",
        ),
    ] {
        let uncolored = latex(plain, &Config::default());
        assert_same_extent(input, latex(input, &ignoring()), uncolored);
        let colored = latex(input, &Config::default());
        assert_same_extent(
            input,
            colored,
            [uncolored[0] + 0.2, uncolored[1], uncolored[2]],
        );
    }
    // `\colorbox` pads by 0.3em on every side, also in a cell. In the
    // one-column array LaTeX makes `\colorbox{red}{$x$}` 21.715pt wide and
    // `\cellcolor{red}x` 15.715pt with or without color.
    for (config, cell_padding) in [(Config::default(), 0.1), (ignoring(), 0.0)] {
        let x = latex("x", &config);
        let boxed = latex(r"\colorbox{red}{$x$}", &config);
        assert_same_extent("colorbox", boxed, [x[0] + 0.6, x[1] + 0.3, x[2] + 0.3]);
        let in_cell = latex(r"\begin{array}{c}\colorbox{red}{$x$}\end{array}", &config);
        let cell = latex(r"\begin{array}{c}\cellcolor{red}x\end{array}", &config);
        assert!(
            (in_cell[0] - cell[0] - 0.6 + 2.0 * cell_padding).abs() < 1e-9,
            "{in_cell:?} vs {cell:?}"
        );
    }
}

#[test]
fn mathml_colors_are_removed() {
    let cases = [
        (
            r#"<math><mstyle mathcolor="red"><mi>x</mi><mo>+</mo><mi>y</mi></mstyle></math>"#,
            "x+ y",
        ),
        (r##"<math><mi mathcolor="#00ff00">x</mi></math>"##, "x"),
        (r#"<math><mi color="blue">x</mi></math>"#, "x"),
        // `notation="box"` is a frame, whatever its background.
        (
            r#"<math><menclose notation="box" style="background-color: red"><mi>x</mi></menclose></math>"#,
            r"\boxed{x}",
        ),
        (
            r#"<math><menclose notation="box" mathbackground="red"><mi>x</mi></menclose></math>"#,
            r"\boxed{x}",
        ),
        (
            r#"<math><menclose notation="box" mathbackground="transparent"><mi>x</mi></menclose></math>"#,
            r"\boxed{x}",
        ),
        // A private marker cannot take away the frame `notation="box"`
        // draws (this crate writes a `\colorbox` as `mpadded`).
        (
            r#"<math><menclose notation="box" data-mathema-box="padded" style="background-color: red"><mi>x</mi></menclose></math>"#,
            r"\boxed{x}",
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
        assert_eq!(result.to_latex().unwrap(), expected, "{input}");
        assert_uncolored(input, &result);
    }
}

/// The MathML color forms: CSS values, tokens and rows, `mstyle`, padded
/// backgrounds, rules, namespaces and formulas embedded in a document.
#[test]
fn mathml_css_and_style_colors_are_removed() {
    let cases = [
        (
            r#"<math><mi mathcolor="rgb(255 0 0)">x</mi><mo>+</mo><mn mathcolor="hsl(120deg 100% 25% / 50%)">1</mn></math>"#,
            "x+ 1",
        ),
        (
            r##"<math><mrow mathcolor="#0000ff80"><mi>x</mi><mo>+</mo><mi>y</mi></mrow></math>"##,
            "x+ y",
        ),
        (
            r#"<math><mi mathbackground="rebeccapurple" mathcolor="currentcolor">x</mi></math>"#,
            "x",
        ),
        (
            r#"<math><mstyle mathbackground="yellow" mathcolor="color-mix(in srgb, red, blue)"><mi>x</mi></mstyle></math>"#,
            "x",
        ),
        (
            r#"<math><mtext mathcolor="var(--ink)">a</mtext></math>"#,
            r"\text{a}",
        ),
        // The MathML spelling of `\colorbox` keeps its padding.
        (
            r#"<math><mpadded style="padding: 0.3em" mathbackground="rgb(255,255,0)"><mi>x</mi></mpadded></math>"#,
            r"\colorbox{transparent}{$x$}",
        ),
        (
            r#"<math><menclose notation="box" style="border-color: rgb(0 0 255); background-color: hsl(60 100% 50%)"><mi>x</mi></menclose></math>"#,
            r"\boxed{x}",
        ),
        (
            r#"<m:math xmlns:m="http://www.w3.org/1998/Math/MathML"><m:mi mathcolor="red">x</m:mi><m:mrow mathbackground="blue"><m:mn>2</m:mn></m:mrow></m:math>"#,
            "x2",
        ),
        (
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p>a <math xmlns="http://www.w3.org/1998/Math/MathML"><mi mathcolor="red">x</mi></math> b <math xmlns="http://www.w3.org/1998/Math/MathML"><mpadded style="padding: 0.3em" mathbackground="blue"><mi>y</mi></mpadded></math></p></body></html>"#,
            r"axb\colorbox{transparent}{$y$}",
        ),
        // The padding is read from the declarations, whatever colors are
        // beside it and in whatever order.
        (
            r#"<math><mpadded style="padding: 0.3em; color: red"><mi>x</mi></mpadded></math>"#,
            r"\colorbox{transparent}{$x$}",
        ),
        (
            r#"<math><mpadded style="background-color: yellow;padding:0.3em;"><mi>x</mi></mpadded></math>"#,
            r"\colorbox{transparent}{$x$}",
        ),
        // The padding is a length, and the last declaration of it counts.
        (
            r#"<math><mpadded style="padding: .3em; background-color: red"><mi>x</mi></mpadded></math>"#,
            r"\colorbox{transparent}{$x$}",
        ),
        (
            r#"<math><mpadded style="padding: 0; padding: 0.3em; color: red"><mi>x</mi></mpadded></math>"#,
            r"\colorbox{transparent}{$x$}",
        ),
        // A background that is no color loses only itself.
        (
            r#"<math><mpadded style="padding: 0.3em; background-color: nonsense; color: red"><mi>x</mi></mpadded></math>"#,
            r"\colorbox{transparent}{$x$}",
        ),
        // Padding that is not a `\colorbox` stays without its color.
        (
            r#"<math><mpadded width="+1em" mathbackground="red"><mi>x</mi></mpadded></math>"#,
            r"x\quad ",
        ),
        (
            r#"<math><mpadded lspace="1em" width="+1em" style="background-color: red"><mi>x</mi></mpadded></math>"#,
            r"\quad x",
        ),
    ];
    for (input, expected) in cases {
        let colored = from_mathml_with(input, &Config::default()).unwrap();
        let (latex, diagnostics) = colored.to_latex_with_diagnostics().unwrap();
        assert!(
            latex.contains("color") || !diagnostics.is_empty() || !colored.diagnostics().is_empty(),
            "{input} has no color to remove: {latex}"
        );
        let result = from_mathml_with(input, &ignoring()).unwrap();
        assert_eq!(result.to_latex().unwrap(), expected, "{input}");
        assert_uncolored(input, &result);
    }
    // Inline CSS wins over `mathbackground` and `mathcolor` (MathML Core).
    let both = from_mathml_with(
        r#"<math><mpadded style="padding: 0.3em; background-color: yellow; color: blue" mathbackground="red" mathcolor="green"><mi>x</mi></mpadded></math>"#,
        &Config::default(),
    )
    .unwrap();
    assert_eq!(
        both.to_latex().unwrap(),
        r"\colorbox{yellow}{$\textcolor{blue}{x}$}"
    );
    // CSS selects a declaration: one that is not valid is dropped, an
    // `!important` one wins, then the last; with no valid one the
    // presentation attribute is used.
    for (style, attributes, latex) in [
        (
            "padding:.3em;background-color:blue!important;background-color:green",
            "",
            r"\colorbox{blue}{$x$}",
        ),
        (
            "padding:.3em;background-color:blue;background-color:bogus",
            "",
            r"\colorbox{blue}{$x$}",
        ),
        (
            "padding:.3em;background-color:bogus",
            r#" mathbackground="red""#,
            r"\colorbox{red}{$x$}",
        ),
        (
            "padding:.3em;background-color:blue !IMPORTANT;background:green",
            "",
            r"\colorbox{blue}{$x$}",
        ),
        (
            "padding:.3em;color:blue;color:bogus;background-color:yellow",
            r#" mathcolor="red""#,
            r"\colorbox{yellow}{$\textcolor{blue}{x}$}",
        ),
        (
            "padding:.3em!important;padding:0;background-color:yellow",
            "",
            r"\colorbox{yellow}{$x$}",
        ),
        (
            "padding:.3em;padding:bogus;background-color:yellow",
            "",
            r"\colorbox{yellow}{$x$}",
        ),
        // Equal sides of the shorthand are one padding.
        (
            "padding:.3em .3em;background-color:yellow",
            "",
            r"\colorbox{yellow}{$x$}",
        ),
        (
            "padding:0.3em 0.3EM .3em 0.30em;background-color:yellow",
            "",
            r"\colorbox{yellow}{$x$}",
        ),
        // Declarations are read as CSS tokens: a comment, an escape and
        // `!important` after a comment.
        (
            "padding:.3em;background:red;background:blue/**/!important",
            "",
            r"\colorbox{blue}{$x$}",
        ),
        (
            r"padding:.3em;backgrou\6e d-color:blue",
            "",
            r"\colorbox{blue}{$x$}",
        ),
        (
            "padding:.3em;background-color:blue;/*;background-color:red;*/",
            "",
            r"\colorbox{blue}{$x$}",
        ),
        (
            "padding:.3em;padding-left:.3em;background-color:blue",
            "",
            r"\colorbox{blue}{$x$}",
        ),
    ] {
        let input =
            format!(r#"<math><mpadded style="{style}"{attributes}><mi>x</mi></mpadded></math>"#);
        let read = from_mathml_with(&input, &Config::default()).unwrap();
        assert_eq!(read.to_latex().unwrap(), latex, "{style}");
    }
    // So too on a framed box.
    for style in [
        "background-color:blue!important;background-color:green",
        "background-color:blue;background-color:bogus",
        "border-color:green;border-color:blue;background-color:yellow",
        "background-color:blue;/*;background-color:green;*/",
        r"backgrou\6e d-color:blue",
        "background:green;background-color:blue",
    ] {
        let input = format!(
            r#"<math><menclose notation="box" style="{style}"><mi>x</mi></menclose></math>"#
        );
        let latex = from_mathml_with(&input, &Config::default())
            .unwrap()
            .to_latex()
            .unwrap();
        assert!(
            latex.contains("blue") && !latex.contains("green"),
            "{style}: {latex}"
        );
    }
    // A padding in TeX's `mu`, which CSS has not, or of unequal sides is
    // not the `\colorbox` padding.
    for style in [
        "padding:5.4mu",
        "padding:.3em .2em",
        "padding:.3em .3em .3em .3em .3em",
        "padding:-.3em",
        // The winning declaration is valid CSS, if no `\colorbox` padding.
        "padding:.3em;padding:0px",
        "padding:0 1em!important;padding:.3em",
        "padding:.3em;padding-left:2px",
        // A value Mathema does not compute is valid, and wins; it is
        // reported, not dropped for the earlier padding.
        "padding:.3em;background:red;padding:calc(0em)",
        "padding:.3em;background:red;padding:var(--p)",
        "padding:.3em;background:red;padding:inherit",
        "padding:.3em;background:red;padding-top:max(0em, 1px)",
        "padding:.3em;background:red;background:var(--c)",
        "padding:.3em;color:red;color:var(--c)",
    ] {
        let input = format!(r#"<math><mpadded style="{style}"><mi>x</mi></mpadded></math>"#);
        let read = from_mathml_with(&input, &Config::default()).unwrap();
        assert!(!read.to_latex().unwrap().contains("colorbox"), "{style}");
        assert!(
            read.diagnostics()
                .iter()
                .any(|diagnostic| diagnostic.message.contains("not represented")),
            "{style}: {:?}",
            read.diagnostics()
        );
    }
    // A style too long to read is reported too.
    let long = format!(
        r#"<math><menclose notation="box" mathbackground="red" style="background:blue;{}"><mi>x</mi></menclose></math>"#,
        " ".repeat(65 * 1024)
    );
    let framed = from_mathml_with(&long, &Config::default()).unwrap();
    assert!(
        framed
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("not represented")),
        "{:?}",
        framed.diagnostics()
    );
    // In a frame, such a paint is none, and reported.
    let framed = from_mathml_with(
        r#"<math><menclose notation="box" style="background:red;background:var(--c)"><mi>x</mi></menclose></math>"#,
        &Config::default(),
    )
    .unwrap();
    assert!(!framed.to_latex().unwrap().contains("red"));
    assert!(
        framed
            .diagnostics()
            .iter()
            .any(|diagnostic| diagnostic.message.contains("not represented")),
        "{:?}",
        framed.diagnostics()
    );
    // `background: none` resets the paint, whatever came before it or the
    // attribute says.
    for (style, attributes) in [
        ("padding:.3em;background:blue;background:none", ""),
        ("padding:.3em;background:none", r#" mathbackground="blue""#),
    ] {
        let input =
            format!(r#"<math><mpadded style="{style}"{attributes}><mi>x</mi></mpadded></math>"#);
        let latex = from_mathml_with(&input, &Config::default())
            .unwrap()
            .to_latex()
            .unwrap();
        assert!(!latex.contains("blue"), "{style}: {latex}");
    }
    // A later `padding: 0` takes the box's padding away.
    let unpadded = from_mathml_with(
        r#"<math><mpadded style="padding: 0.3em; padding: 0; color: red"><mi>x</mi></mpadded></math>"#,
        &ignoring(),
    )
    .unwrap();
    assert_eq!(unpadded.to_latex().unwrap(), "x");
    // Uncolored padding spelled another way is the same box, colors or not.
    let plain = from_mathml_with(
        r#"<math><mpadded style="padding:0.3em"><mi>x</mi></mpadded></math>"#,
        &Config::default(),
    )
    .unwrap();
    assert!(plain.diagnostics().is_empty(), "{:?}", plain.diagnostics());
    assert_eq!(plain.to_latex().unwrap(), r"\colorbox{transparent}{$x$}");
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
    let input = r"\textcolor{red}{x}+\colorbox{blue}{$y$}";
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
            !output
                .replace(PADDED, "")
                .to_ascii_lowercase()
                .contains("color"),
            "{to}: {output}"
        );
    }
    assert_eq!(
        mathema::convert_with(input, Format::LaTeX, Format::LaTeX, &ignoring()).unwrap(),
        r"x+ \colorbox{transparent}{$y$}"
    );
}

/// Each reader applies it, also when it is called directly.
#[test]
fn readers_apply_it_directly() {
    use mathema::reader::Reader;
    use mathema::reader::latex::LatexReader;
    use mathema::reader::mathml::MathmlReader;
    use mathema::reader::mtef::MtefReader;
    use mathema::reader::omml::OmmlReader;
    use mathema::writer::Writer;
    use mathema::writer::latex::LatexWriter;

    let latex_of =
        |expr: &mathema::CompactExpr| LatexWriter::write_compact(expr, &Config::default()).unwrap();
    let check = |what: &str, colored: String, plain: String| {
        assert!(colored.contains("color"), "{what}: {colored}");
        assert!(
            !plain.replace(PADDED, "").contains("color"),
            "{what}: {plain}"
        );
    };
    let latex = r"\textcolor{red}{x}+\colorbox{blue}{$y$}";
    let read = |config: &Config| latex_of(&LatexReader::parse_compact(latex, config).unwrap().expr);
    check("LaTeX compact", read(&Config::default()), read(&ignoring()));
    let read = |config: &Config| {
        let heap = LatexReader::parse(latex, config).unwrap().expr;
        LatexWriter::write(&heap, &Config::default()).unwrap()
    };
    check("LaTeX", read(&Config::default()), read(&ignoring()));

    let mathml = r#"<math><mi mathcolor="red">x</mi><mo>+</mo><menclose notation="box" mathbackground="blue"><mi>y</mi></menclose></math>"#;
    let read =
        |config: &Config| latex_of(&MathmlReader::parse_compact(mathml, config).unwrap().expr);
    check("MathML", read(&Config::default()), read(&ignoring()));

    let omml = r#"<m:oMathPara xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><m:oMath><m:r><w:rPr><w:color w:val="FF0000"/></w:rPr><m:t>x</m:t></m:r></m:oMath></m:oMathPara>"#;
    let read = |config: &Config| latex_of(&OmmlReader::parse_compact(omml, config).unwrap().expr);
    check("OMML", read(&Config::default()), read(&ignoring()));
    let read = |config: &Config| {
        let paragraph = OmmlReader::parse_paragraph(omml, config).unwrap();
        assert_eq!(paragraph.equations.len(), 1);
        latex_of(&paragraph.equations[0])
    };
    check(
        "OMML paragraph",
        read(&Config::default()),
        read(&ignoring()),
    );

    let hex = mathema::from_latex(latex).unwrap().to_mtef().unwrap();
    let read = |config: &Config| latex_of(&MtefReader::parse_compact(&hex, config).unwrap().expr);
    check("MTEF hex", read(&Config::default()), read(&ignoring()));
    let bytes: Vec<u8> = hex
        .split_ascii_whitespace()
        .collect::<String>()
        .as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let read = |config: &Config| {
        latex_of(
            &MtefReader::parse_bytes_compact(&bytes, config)
                .unwrap()
                .expr,
        )
    };
    check("MTEF bytes", read(&Config::default()), read(&ignoring()));
    let read = |config: &Config| {
        let heap = MtefReader::parse_bytes(&bytes, config).unwrap().expr;
        LatexWriter::write(&heap, &Config::default()).unwrap()
    };
    check(
        "MTEF heap bytes",
        read(&Config::default()),
        read(&ignoring()),
    );
}

/// MathML keeps the shape of every box, on the heap and compact writers: an
/// unframed background is the padded `mpadded` that reads as `\colorbox`,
/// marked when it is not that, and a color MathML cannot carry leaves the
/// shape it implied.
#[test]
fn mathml_keeps_every_box_shape() {
    use mathema::ast::compact::CompactExpr;
    use mathema::ast::{BoxShape, MathExpr, MathNode};
    use mathema::writer::mathml::{MathmlOptions, MathmlProfile};
    let standard = MathmlOptions::default().with_profile(MathmlProfile::Standard);
    let shapes = [
        BoxShape::Auto,
        BoxShape::Framed,
        BoxShape::Padded,
        BoxShape::CellBackground,
    ];
    let colors: [(Option<&str>, Option<&str>); 5] = [
        (None, None),
        (Some("red"), None),
        (None, Some("blue")),
        (Some("red"), Some("blue")),
        (Some("cyan!50"), None),
    ];
    for shape in shapes {
        for (bg, border) in colors {
            let expr = MathExpr::inline(vec![MathNode::boxed(
                MathNode::Identifier("x".into()),
                bg.map(Into::into),
                border.map(Into::into),
                shape,
            )]);
            // What the colors imply when MathML drops a color it cannot
            // carry; a cell background written without a color is the
            // padding it shows.
            let expected = match (shape, bg) {
                (BoxShape::Auto, Some("cyan!50")) => BoxShape::Padded,
                (BoxShape::CellBackground, None | Some("cyan!50")) => BoxShape::Padded,
                _ => shape,
            };
            let compact = CompactExpr::from_math_expr(&expr).unwrap();
            let heap = mathema::write_expr(&expr, Format::MathML, &Config::default()).unwrap();
            let fast =
                mathema::write_compact_expr(&compact, Format::MathML, &Config::default()).unwrap();
            assert_eq!(heap, fast, "{shape:?} {bg:?} {border:?}");
            let reread = mathema::from_mathml(&heap).unwrap().expr();
            let [MathNode::Boxed { shape: read, .. }] = reread.nodes.as_slice() else {
                panic!("{heap}: {reread:?}");
            };
            assert_eq!(*read, expected, "{shape:?} {bg:?} {border:?}: {heap}");
            // Without the private marker (the Standard profile, or any other
            // consumer) a box keeps its frame or its lack of one: an unframed
            // box is padding, painted or not.
            let framed = shape.is_framed(bg.is_some(), border.is_some());
            let standard = mathema::from_mathml(&heap)
                .unwrap()
                .to_mathml_with_options(&standard)
                .unwrap();
            assert!(!standard.contains("data-"), "{standard}");
            for xml in [&heap, &standard] {
                assert_eq!(xml.contains("<menclose"), framed, "{xml}");
                assert_eq!(xml.contains("<mpadded"), !framed, "{xml}");
            }
            let reread = mathema::from_mathml(&standard).unwrap().expr();
            let [MathNode::Boxed { shape: read, .. }] = reread.nodes.as_slice() else {
                panic!("{standard}: {reread:?}");
            };
            assert_eq!(
                *read,
                if framed {
                    BoxShape::Framed
                } else {
                    BoxShape::Padded
                }
            );
        }
    }
    // A marker never removes the frame `notation="box"` draws: a `padded` or
    // `cell` marker on it, or `auto` where the colors mean no frame, is
    // ignored, with paint or without.
    for (attributes, config) in [
        (r#"data-mathema-box="padded""#, Config::default()),
        (r#"data-mathema-box="cell""#, Config::default()),
        (
            r#"data-mathema-box="cell" mathbackground="red""#,
            ignoring(),
        ),
        (
            r#"data-mathema-box="auto" style="background-color: red""#,
            Config::default(),
        ),
    ] {
        let xml =
            format!(r#"<math><menclose notation="box" {attributes}><mi>x</mi></menclose></math>"#);
        let reread = mathema::from_mathml_with(&xml, &config).unwrap();
        let latex = reread.to_latex().unwrap();
        assert!(
            latex.contains(r"\boxed") || latex.contains(r"\fcolorbox"),
            "{xml}: {latex}"
        );
        let in_cell = format!(
            r#"<math><mtable><mtr><mtd><menclose notation="box" {attributes}><mi>x</mi></menclose></mtd></mtr></mtable></math>"#
        );
        let latex = mathema::from_mathml_with(&in_cell, &config)
            .unwrap()
            .to_latex()
            .unwrap();
        assert!(
            latex.contains(r"\boxed") || latex.contains(r"\fcolorbox"),
            "{in_cell}: {latex}"
        );
    }
    // `\colorbox` without its color stays unframed padding everywhere.
    let result = from_latex_with(r"\colorbox{yellow}{$x$}", &ignoring()).unwrap();
    for options in [MathmlOptions::default(), standard] {
        let xml = result.to_mathml_with_options(&options).unwrap();
        assert!(
            xml.contains(r#"<mpadded style="padding: 0.3em"><mi>x</mi></mpadded>"#),
            "{xml}"
        );
        assert_eq!(
            mathema::from_mathml(&xml).unwrap().to_latex().unwrap(),
            r"\colorbox{transparent}{$x$}"
        );
    }
}

/// A cell marker cannot take away the padding of a box with no background:
/// alone in a table cell, without colors, it stays padded.
#[cfg(feature = "render")]
#[test]
fn a_cell_marker_keeps_visible_padding() {
    let options = mathema::RenderOptions::default().with_font_size_px(10.0);
    let width = |input: &str| {
        let read = from_mathml_with(input, &ignoring()).unwrap();
        mathema::prepare_render(&read.expr(), &options)
            .unwrap()
            .geometry(&options)
            .unwrap()
            .width_px
    };
    let cell = |marker: &str| {
        format!(
            r#"<math><mtable><mtr><mtd><mpadded style="padding:.3em"{marker}><mi>x</mi></mpadded></mtd></mtr></mtable></math>"#
        )
    };
    let marked = cell(r#" data-mathema-box="cell""#);
    assert!((width(&marked) - width(&cell(""))).abs() < 1e-9);
    assert!(
        from_mathml_with(&marked, &ignoring())
            .unwrap()
            .to_latex()
            .unwrap()
            .contains("colorbox"),
        "{marked}"
    );
}
