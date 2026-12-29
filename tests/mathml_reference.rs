//! MathML output checked against MathML Core, TeX and what KaTeX and MathJax
//! write, and the readers against those spellings.

use mathema::Format::{LaTeX, MathML, Omml, UnicodeMath};
use mathema::{convert, from_latex, from_mathml};

/// The drawing of a formula, without metadata naming its source spelling.
#[cfg(feature = "render")]
trait Drawing {
    fn drawing(&self) -> String;
}

#[cfg(feature = "render")]
impl Drawing for mathema::ConvertResult {
    fn drawing(&self) -> String {
        let options = mathema::render::SvgOptions::default().with_source_metadata(false);
        self.to_svg_with_svg_options(&options).unwrap()
    }
}

/// The MathML of a formula, without its `<math>` element.
fn mathml(latex: &str) -> String {
    inner(&convert(latex, LaTeX, MathML).unwrap())
}

fn inner(math: &str) -> String {
    let start = math.find('>').unwrap() + 1;
    math[start..].trim_end_matches("</math>").to_owned()
}

/// What `to` makes of the MathML, with or without a `<math>` element.
fn read(mathml: &str, to: mathema::Format) -> String {
    convert(&format!("<math>{mathml}</math>"), MathML, to).unwrap()
}

/// The formula's MathML is `expected`, from both entry points, and reads back
/// as the formula.
fn check(latex: &str, expected: &str) {
    assert_eq!(mathml(latex), expected, "{latex}");
    let parsed = from_latex(latex).unwrap();
    let built = parsed.to_mathml().unwrap();
    let read = from_mathml(&built).unwrap();
    assert_eq!(read.expr(), parsed.expr(), "{latex}: {built}");
}

#[test]
fn smashed_content_is_visible_in_every_format() {
    check(
        r"\smash{a}",
        r#"<mpadded height="0em" depth="0em"><mi>a</mi></mpadded>"#,
    );
    check(
        r"\smash[t]{a}",
        r#"<mpadded height="0em"><mi>a</mi></mpadded>"#,
    );
    check(
        r"\smash[b]{a}",
        r#"<mpadded depth="0em"><mi>a</mi></mpadded>"#,
    );
    check(
        r"\hphantom{a}",
        r#"<mpadded height="0em" depth="0em"><mphantom><mi>a</mi></mphantom></mpadded>"#,
    );
    check(
        r"\vphantom{a}",
        r#"<mpadded width="0em"><mphantom><mi>a</mi></mphantom></mpadded>"#,
    );
    check(r"\phantom{a}", "<mphantom><mi>a</mi></mphantom>");
    // UTN #28 section 3.17.
    for (latex, unicode) in [
        (r"\smash{a+b}", "⬍(a+b)"),
        (r"\smash[t]{a}", "⬆a"),
        (r"\smash[b]{a}", "⬇a"),
        (r"\hphantom{a}", "⬄a"),
        (r"\vphantom{a}", "⇳a"),
        (r"\phantom{a}", "⟡a"),
    ] {
        assert_eq!(convert(latex, LaTeX, UnicodeMath).unwrap(), unicode);
        assert_eq!(
            convert(unicode, UnicodeMath, LaTeX)
                .unwrap()
                .replace(' ', ""),
            latex
        );
        let omml = convert(latex, LaTeX, Omml).unwrap();
        assert_eq!(convert(&omml, Omml, LaTeX).unwrap().replace(' ', ""), latex);
        assert_eq!(
            omml.contains(r#"<m:show m:val="0"/>"#),
            latex.contains("phantom")
        );
    }
    // KaTeX 0.16 and MathJax 3.
    for (theirs, latex) in [
        (
            r#"<mpadded height="0px" depth="0px"><mi>a</mi></mpadded>"#,
            r"\smash{a}",
        ),
        (
            r#"<mpadded height="0"><mi>a</mi></mpadded>"#,
            r"\smash[t]{a}",
        ),
        (
            r#"<mpadded width="0px"><mphantom><mi>a</mi></mphantom></mpadded>"#,
            r"\vphantom{a}",
        ),
        // Boxes whose overlap has no node are read as their content.
        (r#"<mpadded width="0px"><mi>a</mi></mpadded>"#, "a"),
        (
            r#"<mpadded width="0" height="0" depth="0"><mi>a</mi></mpadded>"#,
            "a",
        ),
    ] {
        assert_eq!(read(theirs, LaTeX), latex, "{theirs}");
    }
}

#[test]
fn rules_have_ink_and_read_back() {
    check(
        r"\rule{1em}{2em}",
        r#"<mspace width="1em" height="2em" depth="0em" mathbackground="currentcolor"/>"#,
    );
    check(
        r"\rule[-0.1em]{1em}{0.4em}",
        r#"<mspace width="1em" height="0.3em" depth="0.1em" mathbackground="currentcolor"/>"#,
    );
    check(
        r"\rule[0.2em]{1em}{2em}",
        r#"<mpadded height="2.2em" depth="0em" voffset="0.2em"><mspace width="1em" height="2em" depth="0em" mathbackground="currentcolor"/></mpadded>"#,
    );
    check(
        r"\rule[-0.2em]{1em}{0.1em}",
        r#"<mpadded height="0em" depth="0.2em" voffset="-0.2em"><mspace width="1em" height="0.1em" depth="0em" mathbackground="currentcolor"/></mpadded>"#,
    );
    check(
        r"\rule{0em}{2em}",
        r#"<mspace width="0em" height="2em" depth="0em"/>"#,
    );
    for (theirs, latex) in [
        // KaTeX, MathJax.
        (
            r#"<mpadded height="+0.2em" voffset="0.2em"><mspace mathbackground="black" width="1em" height="2em"/></mpadded>"#,
            r"\rule[0.2em]{1em}{2em}",
        ),
        (
            r#"<mspace width="1em" height="2em" mathbackground="red"></mspace>"#,
            r"\textcolor{red}{\rule{1em}{2em}}",
        ),
        // A space, not a rule.
        (r#"<mspace width="1em" height="2em"/>"#, r"\quad "),
    ] {
        assert_eq!(
            read(theirs, LaTeX).replace(r"\hspace{1em}", r"\quad "),
            latex,
            "{theirs}"
        );
    }
}

#[test]
fn a_bracket_after_a_row_break_and_a_space_is_content() {
    for environment in [
        "matrix",
        "pmatrix",
        "cases",
        "aligned",
        "gathered",
        "smallmatrix",
    ] {
        let latex = format!(r"\begin{{{environment}}} a \\ [1cm] \end{{{environment}}}");
        for to in [LaTeX, MathML, Omml, UnicodeMath] {
            let output = convert(&latex, LaTeX, to).unwrap();
            assert!(output.contains('['), "{latex}: {output}");
        }
        let back = convert(&convert(&latex, LaTeX, LaTeX).unwrap(), LaTeX, LaTeX).unwrap();
        assert!(back.contains("[1cm]"), "{back}");
    }
    assert!(mathml(r"\substack{a \\ [c]}").contains("<mi>c</mi>"));
    assert!(mathml(r"\begin{array}{c} a \cr[1cm] b \end{array}").contains("<mi>m</mi>"));
    // LaTeX's own array skips the space before a length.
    for (latex, spacing) in [
        (r"\begin{array}{c} a \\ [1cm] b \end{array}", true),
        (r"\begin{array}{c} a \\ [1em plus 1fil] b \end{array}", true),
        (r"\begin{array}{c} a \\ [\jot] b \end{array}", true),
        (r"\begin{array}{c} a \\ [0, 1] \end{array}", false),
        (r"\begin{array}{c} a \\ [c] \end{array}", false),
        (r"\begin{matrix} a \\[1cm] b \end{matrix}", true),
        (r"\begin{matrix} a \\[c] b \end{matrix}", true),
    ] {
        assert_eq!(!mathml(latex).contains('['), spacing, "{latex}");
    }
}

#[test]
fn greek_capitals_are_upright_from_tex_and_omml_and_italic_from_mathml() {
    check(r"\Gamma", r#"<mi mathvariant="normal">Γ</mi>"#);
    check(r"\varGamma", "<mi>𝛤</mi>");
    check(r"\alpha\aleph", "<mi>α</mi><mi>ℵ</mi>");
    check(
        r"\mathbf{\Gamma}",
        r#"<mstyle mathvariant="bold"><mi>Γ</mi></mstyle>"#,
    );
    check(
        r"\mathit{\Gamma}",
        r#"<mstyle mathvariant="italic"><mi>Γ</mi></mstyle>"#,
    );
    for (theirs, latex) in [
        // Italic by MathML's rule for one letter; `\varGamma` in KaTeX is so.
        ("<mi>Γ</mi>", r"\varGamma "),
        (r#"<mi mathvariant="italic">Γ</mi>"#, r"\varGamma "),
        (r#"<mi mathvariant="normal">Γ</mi>"#, r"\Gamma "),
        (r#"<mi mathvariant="bold">Γ</mi>"#, r"\mathbf{\Gamma}"),
        (
            r#"<mstyle mathvariant="bold"><mi>Γ</mi></mstyle>"#,
            r"\mathbf{\Gamma}",
        ),
        ("<mi>ΔT</mi>", r"\Delta T"),
        ("<ci>Γ</ci>", r"\varGamma"),
    ] {
        assert_eq!(read(theirs, LaTeX).trim(), latex.trim(), "{theirs}");
    }

    let run = |properties: &str, text: &str| {
        format!(
            r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:r>{properties}<m:t>{text}</m:t></m:r></m:oMath>"#
        )
    };
    let upright = r#"<m:rPr><m:sty m:val="p"/></m:rPr>"#;
    let italic = r#"<m:rPr><m:sty m:val="i"/></m:rPr>"#;
    for (omml, latex) in [
        // Word draws a capital of a run without `m:sty` upright, as TeX.
        (run("", "Γ"), r"\Gamma"),
        (run("", "𝛤"), r"\varGamma"),
        (run(upright, "Γ"), r"\Gamma"),
        (run(italic, "Γ"), r"\varGamma"),
        (run("", "Δx"), r"\Delta x"),
        (run(italic, "Δx"), r"\varDelta x"),
        (run(upright, "Δx"), r"\mathrm{\Delta x}"),
    ] {
        assert_eq!(convert(&omml, Omml, LaTeX).unwrap(), latex, "{omml}");
    }
    for latex in [
        r"\Gamma",
        r"\varGamma",
        r"\mathbf{\Gamma}",
        r"\Delta x",
        r"\sin\Sigma_{\Omega}",
        r"\mathbf{\varGamma}",
    ] {
        for format in [MathML, Omml, UnicodeMath] {
            // Their styled letters have no TeX spelling of their own.
            if format == UnicodeMath && latex.contains("mathbf")
                || format == Omml && latex == r"\mathbf{\varGamma}"
            {
                continue;
            }
            let there = convert(latex, LaTeX, format).unwrap();
            let back = convert(&there, format, LaTeX).unwrap();
            assert_eq!(back, convert(latex, LaTeX, LaTeX).unwrap(), "{there}");
        }
    }
    assert_eq!(
        convert(r"\mathit{\Gamma}", LaTeX, UnicodeMath).unwrap(),
        "𝛤"
    );
    for (latex, back) in [
        // A style for all capitals: a mixed equation loses the italic.
        (r"\Gamma\varGamma x", r"\Gamma\Gamma x"),
        (r"\varGamma x", r"\varGamma x"),
        (r"\mathit{\Gamma}", r"\varGamma"),
    ] {
        let mtef = from_latex(latex).unwrap().to_mtef().unwrap();
        let read = mathema::from_mtef(&mtef).unwrap();
        assert_eq!(read.to_latex().unwrap(), back);
    }
    for (latex, properties, back) in [
        (r"\Gamma", upright, r"\Gamma"),
        ("Γ", upright, r"\Gamma"),
        (r"\mathrm{\Gamma}", upright, r"\Gamma"),
        (r"\mathit{\Gamma}", italic, r"\varGamma"),
    ] {
        let omml = convert(latex, LaTeX, Omml).unwrap();
        assert_eq!(omml, run(properties, "Γ"), "{latex}");
        assert_eq!(convert(&omml, Omml, LaTeX).unwrap(), back);
    }
    #[cfg(feature = "render")]
    assert_eq!(
        from_latex(r"\mathit{\Gamma}").unwrap().drawing(),
        from_latex(r"\varGamma").unwrap().drawing()
    );
}

#[test]
fn ordinary_symbols_have_no_operator_space() {
    // Not in MathML Core's operator dictionary, or spaced there.
    for (latex, glyph) in [
        (r"\infty", "∞"),
        (r"\partial", "∂"),
        (r"\%", "%"),
        (r"\$", "$"),
        (r"\emptyset", "∅"),
        (r"\sharp", "♯"),
        (r"\clubsuit", "♣"),
        (r"\top", "⊤"),
        (".", "."),
        ("?", "?"),
    ] {
        check(latex, &format!("<mi>{glyph}</mi>"));
        for theirs in [
            format!("<mi>{glyph}</mi>"),
            format!(r#"<mi mathvariant="normal">{glyph}</mi>"#),
            format!("<mo>{glyph}</mo>"),
        ] {
            let read = from_mathml(&format!("<math>{theirs}</math>")).unwrap();
            assert_eq!(read.expr().nodes, from_latex(latex).unwrap().expr().nodes);
        }
    }
    // Listed there without space.
    for (latex, glyph) in [
        (r"\forall", "∀"),
        (r"\nabla", "∇"),
        (r"\neg", "¬"),
        ("!", "!"),
        (r"\prime", "′"),
        (r"\ldots", "…"),
    ] {
        check(latex, &format!("<mo>{glyph}</mo>"));
    }
    assert_eq!(
        read(r#"<mi mathvariant="bold">∞</mi>"#, LaTeX),
        r"\mathbf{\infty}"
    );
}

#[test]
fn function_names_are_identifiers() {
    // Without U+2061: TeX does not say what the argument of `\sin 2x` is.
    check(
        r"\sin x",
        r#"<mi style="margin-inline-end:0.1667em">sin</mi><mi>x</mi>"#,
    );
    check(
        r"a\cos(x)",
        r#"<mi>a</mi><mi style="margin-inline-start:0.1667em">cos</mi><mo stretchy="false">(</mo><mi>x</mi><mo stretchy="false">)</mo>"#,
    );
    check(
        r"a\log_2 x",
        r#"<mi>a</mi><msub style="margin-inline:0.1667em"><mi>log</mi><mn>2</mn></msub><mi>x</mi>"#,
    );
    check(r"\sin=\cos", "<mi>sin</mi><mo>=</mo><mi>cos</mi>");
    check(
        r"\operatorname{foo}",
        r#"<mi data-mathema-operator="name">foo</mi>"#,
    );
    check(
        r"\operatorname{E}",
        r#"<mi mathvariant="normal" data-mathema-operator="name">E</mi>"#,
    );
    check(r"\max", "<mi>max</mi>");
    check(
        r"\frac{\sin}{x_{\ln^2}}",
        "<mfrac><mi>sin</mi><msub><mi>x</mi><msup><mi>ln</mi><mn>2</mn></msup></msub></mfrac>",
    );
    assert!(!mathml(r"\sum\sin 2x").contains('\u{2061}'));
    // Movable limits need an operator, spaced as TeX does.
    check(
        r"\lim_x f",
        r#"<munder><mo movablelimits="true" lspace="0.1667em" rspace="0.1667em">lim</mo><mi>x</mi></munder><mi>f</mi>"#,
    );
    // Both entry points and both writers.
    for latex in [
        r"\sin x\cos(y)+\log_2\max x",
        r"\left(a\sin\middle|\tan^2 b\right)",
        r"\large a\sin\small x",
        r"\sum\sin x",
        r"a:=b\colon c",
        r"1{,}000\bmod 5\pmod{n}",
        r"=~'=~'z",
        r"{}_{\max}W",
        r"\mathbf{\operatorname{E}}x",
    ] {
        let parsed = from_latex(latex).unwrap();
        let heap = <mathema::writer::mathml::MathmlWriter as mathema::writer::Writer>::write(
            &parsed.expr(),
            &Default::default(),
        )
        .unwrap();
        assert_eq!(heap, parsed.to_mathml().unwrap(), "{latex}");
        let read = from_mathml(&heap).unwrap();
        assert_eq!(read.to_mathml().unwrap(), heap, "{latex}");
    }

    for (theirs, latex) in [
        // An application keeps its sign, which LaTeX spells `{}`.
        ("<mi>sin</mi><mo>&#x2061;</mo><mi>x</mi>", r"\sin{}x"),
        ("<mo>sin</mo><mi>x</mi>", r"\sin x"),
        ("<mi>sin</mi>", r"\sin"),
        // KaTeX.
        (
            "<msup><mrow><mi>sin</mi><mo>&#x2061;</mo></mrow><mn>2</mn></msup><mi>x</mi>",
            r"\sin^{2}x",
        ),
        (
            "<munder><mrow><mi>lim</mi><mo>&#x2061;</mo></mrow><mi>n</mi></munder>",
            r"\lim_n",
        ),
        (
            r#"<mi mathvariant="normal">E</mi><mo>&#x2061;</mo><mi>x</mi>"#,
            r"\operatorname{E}{}x",
        ),
        // MathJax.
        (
            r#"<msub><mi>log</mi><mn>2</mn></msub><mo data-mjx-texclass="NONE">&#x2061;</mo><mi>x</mi>"#,
            r"\log_{2}{}x",
        ),
        (
            r#"<munder><mo data-mjx-texclass="OP" movablelimits="true">lim</mo><mi>n</mi></munder>"#,
            r"\lim_n",
        ),
        // Not a function's name.
        (r#"<mi mathvariant="normal">sin</mi>"#, r"\mathrm{sin}"),
    ] {
        let theirs = format!(r#"<math display="block">{theirs}</math>"#);
        assert_eq!(
            convert(&theirs, MathML, LaTeX).unwrap().trim(),
            latex,
            "{theirs}"
        );
    }
    // An application stays one, of a function and of a variable.
    for name in ["f", "sin", "foo"] {
        let there = format!("<math><mi>{name}</mi><mo>&#x2061;</mo><mi>x</mi></math>");
        assert_eq!(from_mathml(&there).unwrap().expr().nodes.len(), 3);
        let again = convert(&there, MathML, MathML).unwrap();
        assert_eq!(again.matches('\u{2061}').count(), 1);
        assert_eq!(convert(&again, MathML, MathML).unwrap(), again);
        assert!(convert(&there, MathML, Omml).unwrap().contains("<m:func>"));
    }
    // TeX's output asserts none.
    assert!(
        !convert(r"\sin 2x", LaTeX, MathML)
            .unwrap()
            .contains('\u{2061}')
    );
}

#[test]
fn colons_mod_commas_and_implications_are_spaced_as_in_tex() {
    check(
        "a:b",
        r#"<mi>a</mi><mo lspace="0.2778em" rspace="0.2778em">:</mo><mi>b</mi>"#,
    );
    check(
        "a:=b",
        r#"<mi>a</mi><mo lspace="0.2778em" rspace="0em">:</mo><mo lspace="0em">=</mo><mi>b</mi>"#,
    );
    check(
        r"f\colon A",
        r#"<mi>f</mi><mo data-mjx-texclass="PUNCT" lspace="0.1111em" rspace="0.3333em">:</mo><mi>A</mi>"#,
    );
    check(
        r"a\bmod n",
        r#"<mi>a</mi><mo lspace="0.2778em" rspace="0.2778em">mod</mo><mi>n</mi>"#,
    );
    check(
        "1{,}000",
        r#"<mn>1</mn><mo data-mjx-texclass="ORD" lspace="0em" rspace="0em">,</mo><mn>000</mn>"#,
    );
    check(
        "f(x,y)_{,}",
        "<mi>f</mi><mo stretchy=\"false\">(</mo><mi>x</mi><mo>,</mo><mi>y</mi><msub><mo stretchy=\"false\">)</mo><mo>,</mo></msub>",
    );
    for (latex, arrow) in [
        (r"\iff", r"\Longleftrightarrow"),
        (r"\implies", r"\Longrightarrow"),
        (r"\impliedby", r"\Longleftarrow"),
    ] {
        let spaced = format!(r"a\;{arrow}\;b");
        assert_eq!(mathml(&format!("a{latex} b")), mathml(&spaced));
        assert_eq!(
            convert(&format!("a{latex} b"), LaTeX, LaTeX).unwrap(),
            spaced
        );
        assert_eq!(convert(&spaced, LaTeX, LaTeX).unwrap(), spaced);
    }
    for (latex, output) in [
        (r"f\colon A: B", r"f\colon A: B"),
        (r"a\bmod n", r"a\bmod n"),
        (r"a\pod{n}", r"a\quad (n)"),
        (r"a\pmod{n}", r"a\quad (\operatorname{mod}\,n)"),
        // amsmath's `{\operator@font mod}` is an ordinary atom.
        (
            r"a\mod n",
            r"a\quad \mathord{\operatorname{mod}}\mkern6mu n",
        ),
    ] {
        let written = convert(latex, LaTeX, LaTeX).unwrap();
        assert_eq!(written, output);
        assert_eq!(convert(&written, LaTeX, LaTeX).unwrap(), written);
    }
    // MathJax's `\bmod`.
    let bmod =
        r#"<mi>a</mi><mo lspace="thickmathspace" rspace="thickmathspace">mod</mo><mi>n</mi>"#;
    assert_eq!(read(bmod, LaTeX), r"a\bmod n");
    for colon in ["a:b", r"a\colon b"] {
        for format in [MathML, Omml, UnicodeMath] {
            let there = convert(colon, LaTeX, format).unwrap();
            let back = convert(&there, format, LaTeX).unwrap().replace(' ', "");
            // Only MathML tells them apart.
            let expected = if format == MathML { colon } else { "a:b" };
            assert_eq!(back, expected.replace(' ', ""), "{there}");
        }
    }
    #[cfg(feature = "render")]
    for (latex, same) in [("a:b", r"a\mathrel{:}b"), (r"a{,}b", r"a\mathord{,}b")] {
        assert_eq!(
            from_latex(latex).unwrap().drawing(),
            from_latex(same).unwrap().drawing()
        );
    }
}

#[test]
fn bare_delimiters_keep_their_size() {
    check(
        r"f(\frac{a}{b})",
        r#"<mi>f</mi><mo stretchy="false">(</mo><mfrac><mi>a</mi><mi>b</mi></mfrac><mo stretchy="false">)</mo>"#,
    );
    for (latex, glyph) in [
        (r"\{", "{"),
        (r"\rangle", "⟩"),
        (r"\lfloor", "⌊"),
        (r"\llbracket", "⟦"),
        (r"\uparrow", "↑"),
        (r"\Downarrow", "⇓"),
        ("[", "["),
    ] {
        check(latex, &format!(r#"<mo stretchy="false">{glyph}</mo>"#));
    }
    for (latex, glyph) in [("/", "/"), (r"\to", "→"), (r"\sum", "∑"), (r"\int", "∫")] {
        let expected = format!("<mi>a</mi><mo>{glyph}</mo><mi>b</mi>");
        assert_eq!(mathml(&format!("a{latex} b")), expected);
    }
    check("a/b", "<mi>a</mi><mo>/</mo><mi>b</mi>");
    #[cfg(feature = "render")]
    assert_eq!(
        from_latex("a/b").unwrap().drawing(),
        from_latex(r"a\mathord{/}b").unwrap().drawing()
    );
    // The bars of `|x|` are ordinary symbols in TeX.
    check("|x|", "<mi>|</mi><mi>x</mi><mi>|</mi>");
    check(r"\|x\|", "<mi>‖</mi><mi>x</mi><mi>‖</mi>");
    check(
        "P(a|b)",
        r#"<mi>P</mi><mo stretchy="false">(</mo><mi>a</mi><mi>|</mi><mi>b</mi><mo stretchy="false">)</mo>"#,
    );
    check(
        r"\lvert x\rvert",
        // MathJax's spelling, which keeps TeX's class.
        r#"<mo fence="false" stretchy="false" form="prefix" data-mjx-texclass="OPEN">|</mo><mi>x</mi><mo fence="false" stretchy="false" form="postfix" data-mjx-texclass="CLOSE">|</mo>"#,
    );
    check(
        r"\vert",
        r#"<mo fence="false" stretchy="false" lspace="0em" rspace="0em">|</mo>"#,
    );
    // `\left` and `\right` stretch, as MathML's fences do.
    check(
        r"\left(x|y\right)",
        r#"<mrow><mo fence="true">(</mo><mi>x</mi><mi>|</mi><mi>y</mi><mo fence="true">)</mo></mrow>"#,
    );
    check(
        r"\left|x|y\right|",
        r#"<mrow><mo fence="true" form="prefix" stretchy="true" symmetric="true">|</mo><mi>x</mi><mi>|</mi><mi>y</mi><mo fence="true" form="postfix" stretchy="true" symmetric="true">|</mo></mrow>"#,
    );
    for (theirs, latex) in [
        // KaTeX's spelling of `|x|` keeps the authored U+2223.
        (
            r#"<mi mathvariant="normal">∣</mi><mi>x</mi><mi mathvariant="normal">∣</mi>"#,
            r"\mathord{\mid}x\mathord{\mid}",
        ),
        (
            r#"<mo data-mjx-texclass="ORD" stretchy="false">|</mo>"#,
            "|",
        ),
        (
            r#"<mo fence="true" stretchy="true" form="prefix">|</mo>"#,
            "|",
        ),
        (r#"<mi mathvariant="normal">∥</mi>"#, r"\mathord{\parallel}"),
        (r#"<mo stretchy="true" form="prefix">(</mo>"#, "("),
        (r#"<mo largeop="true" form="prefix">∑</mo>"#, r"\sum"),
        (r#"<mo stretchy="false">(</mo>"#, "("),
        (r#"<mi mathvariant="normal">/</mi>"#, "/"),
        (r#"<mi mathvariant="normal">ℜ</mi>"#, r"\Re"),
        (r#"<mi mathvariant="normal">x</mi>"#, r"\mathrm{x}"),
    ] {
        assert_eq!(read(theirs, LaTeX).trim(), latex, "{theirs}");
    }
}

#[test]
fn upright_letters_are_upright_in_mathml_core() {
    // Core ignores `mathvariant` on `mstyle`.
    check(
        r"\mathrm{d}x",
        r#"<mi mathvariant="normal">d</mi><mi>x</mi>"#,
    );
    for (latex, letters) in [
        (r"\mathrm{a_b}", 2),
        (r"\mathrm{xy}", 2),
        (r"\mathbf{a}", 0),
        (r"\mathrm{\Gamma}", 1),
        // A letter `<mi>` does not make italic stays in its style.
        (r"\mathrm{\hbar}", 0),
    ] {
        let parsed = from_latex(latex).unwrap();
        let written = parsed.to_mathml().unwrap();
        assert_eq!(
            written.matches(r#"<mi mathvariant="normal">"#).count(),
            letters,
            "{written}"
        );
        let read = from_mathml(&written).unwrap();
        // A style of several nodes reads back with a row in it.
        if !latex.contains("xy") && !latex.contains("a_b") {
            assert_eq!(read.expr().nodes, parsed.expr().nodes, "{written}");
        }
        assert_eq!(
            read.to_latex().unwrap().replace(['{', '}'], ""),
            parsed.to_latex().unwrap().replace(['{', '}'], "")
        );
    }
}

#[test]
fn katex_commands_are_known() {
    for (command, same) in [
        (r"\Bbb R", r"\mathbb{R}"),
        (r"\frak{g}", r"\mathfrak{g}"),
        (r"\bold x", r"\mathbf{x}"),
        (r"\AA", "Å"),
        (r"a\space b", r"a\ b"),
        (r"\lparen x\rparen", "(x)"),
        (r"a\ordinarycolon b", "a:b"),
        (r"\operatornamewithlimits{foo}_x", r"\operatorname*{foo}_x"),
        (
            r"\infin\plusmn\sdot\sube\supe",
            r"\infty\pm\cdot\subseteq\supseteq",
        ),
        (
            r"\clubs\diamonds\hearts\spades",
            r"\clubsuit\diamondsuit\heartsuit\spadesuit",
        ),
        (r"a\DOTSB b", "ab"),
        (r"a\Doteq b", r"a\mathrel{≑}b"),
        (r"a\backsimeq b", r"a\mathrel{⋍}b"),
        (r"a\backepsilon b", r"a\mathrel{∍}b"),
    ] {
        let parsed = from_latex(command).unwrap();
        assert!(parsed.diagnostics().is_empty(), "{command}");
        assert_eq!(
            parsed.to_mathml().unwrap(),
            from_latex(same).unwrap().to_mathml().unwrap()
        );
        let latex = parsed.to_latex().unwrap();
        assert_eq!(from_latex(&latex).unwrap().to_latex().unwrap(), latex);
    }
}

#[test]
fn an_at_sign_does_not_join_the_command_before() {
    // KaTeX takes `@` for a letter.
    for (latex, written) in [
        (r"\infty @", r"\infty @"),
        (r"\lVert @x", r"\lVert @x"),
        ("1@", "1@"),
    ] {
        assert_eq!(convert(latex, LaTeX, LaTeX).unwrap(), written);
    }
}

#[test]
fn applied_functions_have_one_application_sign() {
    let content = "<apply><sin/><ci>x</ci></apply>";
    let written = inner(&convert(&format!("<math>{content}</math>"), MathML, MathML).unwrap());
    assert_eq!(written.matches('\u{2061}').count(), 1, "{written}");
    // OMML's function object, and its name, stay in the tree.
    let function = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:func><m:fName><m:r><m:rPr><m:sty m:val="p"/></m:rPr><m:t>sin</m:t></m:r></m:fName><m:e><m:r><m:t>x</m:t></m:r></m:e></m:func></m:oMath>"#;
    for (there, from) in [
        (function.to_owned(), Omml),
        (format!("<math>{content}</math>"), MathML),
    ] {
        let mathml = convert(&there, from, MathML).unwrap();
        assert!(
            convert(&mathml, MathML, Omml).unwrap().contains("<m:func>"),
            "{mathml}"
        );
        assert_eq!(convert(&mathml, MathML, MathML).unwrap(), mathml);
    }
    for theirs in [
        content,
        "<true/>",
        "<mo>sin</mo><mo>&#x2061;</mo><mi>x</mi>",
    ] {
        let first = from_mathml(&format!("<math>{theirs}</math>")).unwrap();
        let written = first.to_mathml().unwrap();
        let again = from_mathml(&written).unwrap();
        assert_eq!(again.to_mathml().unwrap(), written);
    }
}

#[test]
fn what_writes_nothing_is_not_spaced() {
    // The builder does not normalize: an empty space stays in the tree.
    for latex in [
        r"M=\mkern0 =0z",
        r"M:\mkern0 :0z",
        r"x+\mkern0 +",
        r"=\xymatrix%",
        r"~=\ce\\ a",
        r"m{}_{s}/\Gamma",
        r"m{}_{s}+b",
        r"a12\mkern0 34",
    ] {
        let first = from_latex(latex).unwrap().to_latex().unwrap();
        let second = from_latex(&first).unwrap().to_latex().unwrap();
        assert_eq!(second, first, "{latex}");
    }
    assert_eq!(read("<mn>12:30</mn>", LaTeX), "12{:}30");
    assert_eq!(convert("12{:}30", LaTeX, LaTeX).unwrap(), "12{:}30");
}

#[test]
fn spaces_of_operators_do_not_depend_on_groups_and_sizes() {
    for latex in [
        r":\large:x",
        r"a\mathrel{>}>>b",
        r"x\large\sin\small y",
        r"\mathrm{a}{\sin}x",
        r"b\,\sin\,c",
    ] {
        let first = from_latex(latex).unwrap().to_mathml().unwrap();
        let second = from_mathml(&first).unwrap().to_mathml().unwrap();
        assert_eq!(second, first, "{latex}");
    }
    // A row among others keeps its group, one that is an argument does not.
    for theirs in [
        "<mrow><mtext>a</mtext><mrow><mi>sin</mi><mo>&#x2061;</mo></mrow></mrow>",
        "<mfrac><mrow><mi>sin</mi><mo>&#x2061;</mo></mrow><mi>a</mi></mfrac>",
    ] {
        let first = from_mathml(&format!("<math>{theirs}</math>"))
            .unwrap()
            .to_mathml()
            .unwrap();
        let second = from_mathml(&first).unwrap().to_mathml().unwrap();
        assert_eq!(second, first, "{theirs}");
    }
}

#[test]
fn bars_are_the_same_tree_from_every_spelling() {
    let source = from_latex("|x|").unwrap();
    for theirs in [
        "<mi>|</mi><mi>x</mi><mi>|</mi>",
        // What this writer wrote before.
        r#"<mo fence="true" stretchy="true" form="prefix">|</mo><mi>x</mi><mo fence="true" stretchy="true" form="prefix">|</mo>"#,
    ] {
        let read = from_mathml(&format!(r#"<math display="block">{theirs}</math>"#)).unwrap();
        assert_eq!(read.expr(), source.expr());
        #[cfg(feature = "render")]
        assert_eq!(read.drawing(), source.drawing());
    }
}

#[test]
fn a_function_after_a_large_operator_is_spaced_not_its_scripts() {
    // The large operator's body is the scripted `\sin`, whose superscript has
    // a function of its own: the space after the body is the `<msup>`'s.
    let stable = |latex: &str| {
        let built = from_latex(latex).unwrap().to_mathml().unwrap();
        assert_eq!(from_mathml(&built).unwrap().to_mathml().unwrap(), built);
        inner(&built)
    };
    assert_eq!(
        stable(r"\sum\sin^{\log x}y"),
        concat!(
            r#"<mo>∑</mo><msup style="margin-inline-end:0.1667em"><mi>sin</mi>"#,
            r#"<mrow><mi style="margin-inline-end:0.1667em">log</mi><mi>x</mi></mrow>"#,
            r#"</msup><mi>y</mi>"#,
        ),
    );
    let built = stable(r"\bigcup_{}\lg^{\log\,\log}y");
    assert!(
        built.contains(r#"<mspace width="0.16666666666666666em"/>"#),
        "{built}"
    );
}

#[test]
fn an_empty_atom_beside_a_function_is_kept() {
    // `〖〗` is TeX's empty atom `{}`, written as MathJax's empty ORD row:
    // after a function's name it is no argument, and it reads back as itself.
    let built = convert("sec〖〗x", UnicodeMath, MathML).unwrap();
    assert_eq!(
        inner(&built),
        r#"<mi>sec</mi><mrow data-mjx-texclass="ORD"></mrow><mi>x</mi>"#
    );
    let again = from_mathml(&built).unwrap().to_mathml().unwrap();
    assert_eq!(again, built);
}

#[test]
fn what_the_reader_makes_of_functions_bars_rules_and_mod() {
    for (theirs, latex) in [
        // A function name alone has its limits as a function, one with
        // scripts at its side has them there.
        ("<mi>lim</mi><mo>\u{2061}</mo><mi>x</mi>", r"\lim{}x"),
        (
            "<msub><mi>lim</mi><mi>n</mi></msub><mo>\u{2061}</mo><mi>x</mi>",
            r"\lim\nolimits_n{}x",
        ),
        // Limits under a name are movable only in a display.
        (
            r#"<math display="inline"><munder><mi>lim</mi><mi>n</mi></munder><mi>x</mi></math>"#,
            r"\lim\limits_nx",
        ),
        (
            r#"<math display="block"><munder><mi>lim</mi><mi>n</mi></munder><mi>x</mi></math>"#,
            r"\lim_nx",
        ),
        // Fixed bars with a form are delimiters, unless marked fences.
        (
            r#"<mo form="prefix" stretchy="false">|</mo><mi>x</mi><mo form="postfix" stretchy="false">|</mo>"#,
            r"\lvert x\rvert",
        ),
        (
            r#"<mo fence="true" form="prefix" stretchy="false">|</mo><mi>x</mi><mo fence="true" form="postfix" stretchy="false">|</mo>"#,
            "|x|",
        ),
        // MathJax's `\bmod` has thick spaces; a bare `mod` is a name.
        (
            r#"<mi>a</mi><mo lspace="0.2778em" rspace="0.2778em">mod</mo><mi>b</mi>"#,
            r"a\bmod b",
        ),
        ("<mi>a</mi><mo>mod</mo><mi>b</mi>", r"a\operatorname{mod}b"),
        // A rule has a height.
        (
            r#"<mspace width="1em" height="0.1em" mathbackground="currentcolor"/>"#,
            r"\rule{1em}{0.1em}",
        ),
        (
            r#"<mspace width="1em" height="0em" mathbackground="currentcolor"/>"#,
            r"\quad",
        ),
    ] {
        let math = if theirs.starts_with("<math") {
            theirs.to_owned()
        } else {
            format!("<math>{theirs}</math>")
        };
        assert_eq!(
            convert(&math, MathML, LaTeX).unwrap().trim(),
            latex,
            "{theirs}"
        );
    }
    // An upright word before U+2061 is a function: alone, a name with limits
    // has them, with scripts at its side it has them there.
    let tree = |mathml: &str| {
        from_mathml(&format!("<math>{mathml}</math>"))
            .unwrap()
            .expr()
            .nodes
            .clone()
    };
    for (upright, function) in [
        (
            r#"<mi mathvariant="normal">lim</mi><mo>⁡</mo><mi>x</mi>"#,
            "<mi>lim</mi><mo>⁡</mo><mi>x</mi>",
        ),
        (
            r#"<msub><mi mathvariant="normal">lim</mi><mi>n</mi></msub><mo>⁡</mo><mi>x</mi>"#,
            "<msub><mi>lim</mi><mi>n</mi></msub><mo>⁡</mo><mi>x</mi>",
        ),
    ] {
        assert_eq!(tree(upright), tree(function), "{upright}");
    }
    // A Greek capital, which `<mi>` would make italic, names a function as
    // `<mo>`.
    check(
        r"\operatorname{\Gamma}x",
        r#"<mo data-mathema-operator="name" lspace="0.1667em" rspace="0.1667em">Γ</mo><mi>x</mi>"#,
    );
}

/// `\smash` and the directional phantoms keep their dimensions through
/// MathML, and a smash read from MathML is drawn.
#[test]
fn smashes_and_phantoms_survive_mathml() {
    for latex in [
        r"\smash{x}",
        r"\smash[t]{x}",
        r"\smash[b]{x}",
        r"\vphantom{x}",
        r"\hphantom{x}",
        r"\phantom{x}",
        r"\rule[-0.2em]{0.8em}{0.7em}",
        r"\rule[0.3em]{0.8em}{0.7em}",
        r"\rule[-1em]{0.8em}{0.7em}",
        r"\smash{\rule[-0.2em]{0.8em}{0.7em}}",
        r"\smash[t]{\rule[-0.2em]{0.8em}{0.7em}}",
        r"\smash[b]{\rule[-0.2em]{0.8em}{0.7em}}",
        r"\smash{\rule[0.3em]{0.8em}{0.7em}}",
        r"\smash[b]{\rule[-1em]{0.8em}{0.7em}}",
        r"\vphantom{\rule[0.1em]{0.8em}{0.7em}}",
    ] {
        let mathml = convert(latex, LaTeX, MathML).unwrap();
        assert_eq!(convert(&mathml, MathML, LaTeX).unwrap(), latex, "{mathml}");
    }
    let smash = convert(r"\smash{x}", LaTeX, MathML).unwrap();
    assert!(!smash.contains("mphantom"), "{smash}");
    #[cfg(feature = "render")]
    {
        let svg = from_mathml(&smash).unwrap().drawing();
        assert!(svg.contains("<use "), "{svg}");
        assert_eq!(svg, from_latex(r"\smash{x}").unwrap().drawing());
        let hidden = from_latex(r"\phantom{x}").unwrap().to_mathml().unwrap();
        let svg = from_mathml(&hidden).unwrap().drawing();
        assert!(!svg.contains("<use "), "{svg}");
    }
}

/// `mpadded` follows MathML 3 §3.3.6: a signed value changes the content's
/// own dimension, so only an unsigned zero (in a valid unit) smashes; side
/// padding becomes kerns; whatever else it sets is reported.
/// A clamped rule's advance at any size: kerns in points and in ems are
/// kept apart, so it is zero, or the padding is reported.
#[cfg(feature = "render")]
#[test]
fn mpadded_rules_in_points_and_ems_keep_their_advance_at_every_size() {
    use mathema::render::{RenderOptions, layout::layout_expr, style::MathStyle};
    let config = mathema::Config::default();
    let width = |size: &str, padded: Option<&str>| {
        let rule = r#"<mspace width="1em" height="1em" mathbackground="black"/>"#;
        let middle = padded.map_or(String::new(), |padded| {
            format!("<mpadded {padded}>{rule}</mpadded>")
        });
        let xml = format!(
            r#"<math><mstyle mathsize="{size}"><mi>x</mi>{middle}<mi>y</mi></mstyle></math>"#
        );
        let parsed = mathema::from_mathml_with(&xml, &config).unwrap();
        let reported = parsed
            .diagnostics()
            .iter()
            .any(|d| d.message.contains("mpadded"));
        let width = layout_expr(&parsed.expr(), MathStyle::Text, &RenderOptions::default())
            .unwrap()
            .width;
        (width, reported)
    };
    for size in ["6pt", "10pt", "20pt"] {
        let (bare, _) = width(size, None);
        for padded in [
            r#"width="-2em" lspace="1pt""#,
            r#"width="-2em" lspace="0.1em""#,
            r#"width="0pt""#,
            r#"width="0em" lspace="3pt""#,
        ] {
            let (got, reported) = width(size, Some(padded));
            assert!(!reported, "{size} {padded}");
            assert!(
                (got - bare).abs() < 1e-9,
                "{size} {padded}: {got} vs {bare}"
            );
        }
        // A width is never negative: an unsigned one below zero is zero,
        // whatever the lspace, and reported.
        for padded in [
            r#"width="negativethinmathspace""#,
            r#"width="negativeveryverythickmathspace" lspace="0.5em""#,
        ] {
            let (got, reported) = width(size, Some(padded));
            assert!(reported, "{size} {padded}");
            assert!(
                (got - bare).abs() < 1e-9,
                "{size} {padded}: {got} vs {bare}"
            );
        }
        // Grown in points, whatever the size.
        let (got, reported) = width(size, Some(r#"width="+2pt" lspace="1em""#));
        assert!(!reported, "{size}");
        let (rule, _) = width(size, Some(r#"width="+0em""#));
        assert!(got > rule, "{size}: {got} vs {rule}");
        // Shrunk in points or set to a length in points: whether the box
        // stays wider than zero depends on the size, so it is reported.
        for padded in [r#"width="-20pt""#, r#"width="3pt""#] {
            assert!(width(size, Some(padded)).1, "{size} {padded}");
        }
    }
}

#[test]
fn mpadded_dimensions_are_kept_or_reported() {
    let config = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
    for (padded, latex, reported) in [
        (r#"height="+0em""#, "g", None),
        (r#"depth="-0em""#, "g", None),
        (r#"height="0bogus""#, "g", Some("height")),
        (r#"height="0px""#, r"\smash[t]{g}", None),
        (r#"height="0in" depth="0ex""#, r"\smash{g}", None),
        (r#"height="+0.5em""#, "g", Some("height")),
        (r#"voffset="0.2em""#, "g", Some("voffset")),
        (r#"lspace="0.5em""#, r"\enspace g\hspace{-0.5em}", None),
        (r#"width="+1em""#, r"g\quad ", None),
        (r#"width="1em""#, "g", Some("width")),
        // Unsigned zero sets the width; only a signed zero changes nothing.
        (r#"width="0em""#, "g", Some("width")),
        (
            r#"mathcolor="red" height="0em""#,
            r"\smash[t]{g}",
            Some("mathcolor"),
        ),
    ] {
        let mathml = format!("<math><mpadded {padded}><mi>g</mi></mpadded></math>");
        let parsed = mathema::from_mathml_with(&mathml, &config).unwrap();
        assert_eq!(parsed.to_latex().unwrap(), latex, "{padded}");
        let messages: Vec<_> = parsed
            .diagnostics()
            .iter()
            .map(|d| d.message.clone())
            .collect();
        match reported {
            Some(name) => assert!(
                messages
                    .iter()
                    .any(|m| m.contains(&format!("mpadded {name}"))),
                "{padded}: {messages:?}"
            ),
            None => assert!(messages.is_empty(), "{padded}: {messages:?}"),
        }
    }
    // An unsigned width sets a rule's box: lspace and the rest are kerns.
    let rule = r#"<math><mpadded width="7em" lspace="2em"><mspace width="1em" height="1em" mathbackground="black"/></mpadded></math>"#;
    let parsed = mathema::from_mathml_with(rule, &config).unwrap();
    assert_eq!(
        parsed.to_latex().unwrap(),
        r"\qquad \rule{1em}{1em}\hspace{4em}"
    );
    assert!(
        parsed.diagnostics().is_empty(),
        "{:?}",
        parsed.diagnostics()
    );
    // A width shrunk below zero is zero (MathML 3 §3.3.6.2); around content
    // of unknown width the decrement is reported.
    let rule = |padded: &str| {
        let xml = format!(
            r#"<math><mi>x</mi><mpadded {padded}><mspace width="1em" height="1em" mathbackground="black"/></mpadded><mi>y</mi></math>"#
        );
        let parsed = mathema::from_mathml_with(&xml, &config).unwrap();
        let messages: Vec<_> = parsed
            .diagnostics()
            .iter()
            .map(|d| d.message.clone())
            .collect();
        (parsed.to_latex().unwrap(), messages)
    };
    assert_eq!(
        rule(r#"width="-2em""#),
        (r"x\rule{1em}{1em}\hspace{-1em}y".to_owned(), vec![])
    );
    assert_eq!(
        rule(r#"width="-0.5em""#),
        (r"x\rule{1em}{1em}\hspace{-0.5em}y".to_owned(), vec![])
    );
    let parsed = mathema::from_mathml_with(
        r#"<math><mpadded width="-0.2em"><mi>g</mi></mpadded></math>"#,
        &config,
    )
    .unwrap();
    assert!(
        parsed
            .diagnostics()
            .iter()
            .any(|d| d.message.contains("mpadded width")),
        "{:?}",
        parsed.diagnostics()
    );
    // A raised rule keeps its lift; its paint is reported.
    let (latex, messages) = rule(r#"voffset="+0.5em" height="+0.5em" mathbackground="red""#);
    assert_eq!(latex, r"x\rule[0.5em]{1em}{1em}y");
    assert!(
        messages
            .iter()
            .any(|m| m.contains("mpadded mathbackground")),
        "{messages:?}"
    );
    let parsed = mathema::from_mathml_with(
        r#"<math><mpadded height="0" depth="0" style="color:red"><mi>g</mi></mpadded></math>"#,
        &config,
    )
    .unwrap();
    assert!(
        parsed
            .diagnostics()
            .iter()
            .any(|d| d.message.contains("mpadded style")),
        "{:?}",
        parsed.diagnostics()
    );
}

/// Each `menclose` notation is drawn by the node that draws it in LaTeX, or
/// kept as its content with a diagnostic naming it; none becomes a box
/// unless it is one.
#[test]
fn menclose_notations_are_drawn_or_reported() {
    let config = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
    for (notation, latex, reported) in [
        ("top", r"\overline{x}", None),
        ("bottom", r"\underline{x}", None),
        ("top bottom", r"\overline{\underline{x}}", None),
        ("radical", r"\sqrt{x}", None),
        ("box", r"\boxed{x}", None),
        ("top bottom left right", r"\boxed{x}", None),
        ("updiagonalstrike", r"\cancel{x}", None),
        ("downdiagonalstrike", r"\bcancel{x}", None),
        ("updiagonalstrike downdiagonalstrike", r"\xcancel{x}", None),
        ("horizontalstrike", r"\cancel{x}", None),
        ("verticalstrike", r"\cancel{x}", None),
        ("left", r"\left| x \right.", Some("left")),
        ("right", r"\left. x \right|", Some("right")),
        ("left right", r"\left| x \right|", Some("left right")),
        ("circle", r"\boxed{x}", Some("circle")),
        ("roundedbox", r"\boxed{x}", Some("roundedbox")),
        ("longdiv", "x", Some("longdiv")),
        ("phasorangle", "x", Some("phasorangle")),
        ("madruwb", "x", Some("madruwb")),
        ("northeastarrow", "x", Some("northeastarrow")),
        ("updiagonalarrow", "x", Some("updiagonalarrow")),
        ("nonsense", "x", Some("nonsense")),
        ("radical nonsense", r"\sqrt{x}", Some("nonsense")),
    ] {
        let xml = format!(r#"<math><menclose notation="{notation}"><mi>x</mi></menclose></math>"#);
        let parsed = mathema::from_mathml_with(&xml, &config).unwrap();
        assert_eq!(parsed.to_latex().unwrap(), latex, "{notation}");
        let records = parsed.diagnostic_records();
        match reported {
            Some(name) => assert!(
                records.iter().any(|record| record.code
                    == mathema::DiagnosticCode::ReaderInterpretation
                    && record.message.contains(&format!("notation=\"{name}\""))),
                "{notation}: {records:?}"
            ),
            None => assert!(records.is_empty(), "{notation}: {records:?}"),
        }
    }
    // Every approximated shape is named.
    let parsed = mathema::from_mathml_with(
        r#"<math><menclose notation="roundedbox circle"><mi>x</mi></menclose></math>"#,
        &config,
    )
    .unwrap();
    for name in ["roundedbox", "circle"] {
        assert!(
            parsed
                .diagnostics()
                .iter()
                .any(|d| d.message.contains(name)),
            "{name}: {:?}",
            parsed.diagnostics()
        );
    }
    // Past the cap on listed interpretations, a summary still counts the
    // approximations by kind.
    let names: Vec<String> = (0..100).map(|i| format!("vendor{i}")).collect();
    let xml = format!(
        r#"<math><menclose notation="{}"><mi>x</mi></menclose><menclose notation="circle"><mi>y</mi></menclose><mpadded voffset="0.2em"><mi>z</mi></mpadded></math>"#,
        names.join(" ")
    );
    let parsed = mathema::from_mathml_with(&xml, &config).unwrap();
    assert_eq!(parsed.to_latex().unwrap(), r"x\boxed{y}z");
    for summary in [
        "1 more reader interpretation was not listed: menclose notation=\"…\" was approximated as a rectangular box",
        "1 more reader interpretation was not listed: mpadded voffset is not represented; its content was kept without it",
    ] {
        assert!(
            parsed.diagnostics().iter().any(|d| d.message == summary),
            "{summary}: {:?}",
            parsed.diagnostics()
        );
    }
    // A strike keeps its direction through LaTeX, or LaTeX's writer says it
    // could not.
    for (notation, warned) in [("horizontalstrike", true), ("verticalstrike", true)] {
        let xml = format!(r#"<math><menclose notation="{notation}"><mi>x</mi></menclose></math>"#);
        let (latex, diagnostics) = from_mathml(&xml)
            .unwrap()
            .to_latex_with_diagnostics()
            .unwrap();
        let back = convert(&latex, LaTeX, MathML).unwrap();
        assert_eq!(back.contains(notation), !warned, "{back}");
        assert_eq!(
            diagnostics
                .iter()
                .any(|d| d.message.contains(" strike has no")),
            warned,
            "{diagnostics:?}"
        );
    }
    // MathML 3's default notation is `longdiv`.
    let parsed =
        mathema::from_mathml_with("<math><menclose><mi>x</mi></menclose></math>", &config).unwrap();
    assert_eq!(parsed.to_latex().unwrap(), "x");
    assert!(
        parsed
            .diagnostics()
            .iter()
            .any(|d| d.message.contains("longdiv"))
    );
}

/// amsmath's `\mod` is spaced the same whether or not it is in a group, and
/// by the builder as by `convert`: its name is an ordinary atom.
#[test]
fn mod_is_spaced_alike_in_and_out_of_a_group() {
    let flat = from_latex(r"a\mod n").unwrap();
    let grouped = from_latex(r"a{\mod n}").unwrap();
    let rows = |mathml: String| mathml.replace("<mrow>", "").replace("</mrow>", "");
    assert_eq!(
        rows(flat.to_mathml().unwrap()),
        rows(grouped.to_mathml().unwrap())
    );
    assert_eq!(
        rows(flat.to_mathml().unwrap()),
        rows(convert(r"a\mod n", LaTeX, MathML).unwrap())
    );
    assert!(
        flat.to_mathml()
            .unwrap()
            .contains(r#"<mrow data-mjx-texclass="ORD"><mi>mod</mi></mrow>"#)
    );
    #[cfg(feature = "render")]
    assert_eq!(flat.drawing(), grouped.drawing());
}

/// A control character, which XML cannot hold, is written as U+FFFD in an
/// `<mo>`, and that output reads back as itself.
#[test]
fn a_replaced_control_character_reads_back_as_written() {
    for latex in [
        r"\char2",
        r"\char0",
        r"a\char6 b",
        r"\char65534",
        r"\char65535",
    ] {
        let mathml = convert(latex, LaTeX, MathML).unwrap();
        assert!(mathml.contains("<mo>\u{FFFD}</mo>"), "{mathml}");
        assert_eq!(convert(&mathml, MathML, MathML).unwrap(), mathml);
    }
    // An authored identifier U+FFFD stays one.
    let authored = "<math><mi>\u{FFFD}</mi></math>";
    assert!(
        convert(authored, MathML, MathML)
            .unwrap()
            .contains("<mi>\u{FFFD}</mi>")
    );
}

/// What an author wrote on an `<mo>` or `<mi>` is kept: brackets made
/// stretchy grow with their content, a colon set without its spaces stays
/// unspaced, and an unmarked U+2223 or U+2225 keeps its code point.
#[test]
fn authored_operator_properties_are_kept() {
    let config = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
    let read = |xml: &str| mathema::from_mathml_with(xml, &config).unwrap();
    let stretchy = read(
        r#"<math><mi>f</mi><mo stretchy="true">(</mo><mfrac><mi>a</mi><mi>b</mi></mfrac><mo stretchy="true">)</mo></math>"#,
    );
    assert_eq!(stretchy.to_latex().unwrap(), r"f\left( \frac{a}{b} \right)");
    assert!(stretchy.diagnostics().is_empty());
    assert!(
        !stretchy
            .to_mathml()
            .unwrap()
            .contains(r#"stretchy="false""#)
    );
    let lone = read(r#"<math><mi>f</mi><mo stretchy="true">(</mo><mi>x</mi></math>"#);
    assert!(
        lone.diagnostics()
            .iter()
            .any(|d| d.message.contains("kept only in MathML")),
        "{:?}",
        lone.diagnostics()
    );
    // KaTeX's `a{:}b`.
    let colon = read(r#"<math><mi>a</mi><mo lspace="0em" rspace="0em">:</mo><mi>b</mi></math>"#);
    assert_eq!(colon.to_latex().unwrap(), "a{:}b");
    assert!(
        colon
            .to_mathml()
            .unwrap()
            .contains(r#"lspace="0em" rspace="0em">:"#)
    );
    for glyph in ["∣", "∥"] {
        let mathml = read(&format!("<math><mi>{glyph}</mi><mi>x</mi></math>"))
            .to_mathml()
            .unwrap();
        assert!(mathml.contains(glyph), "{mathml}");
        assert_eq!(
            read(&mathml).to_mathml().unwrap(),
            mathml,
            "stable after one pass"
        );
    }
    // Upright too, as KaTeX writes `|` and `\|`: the code point is kept.
    for glyph in ["∣", "∥"] {
        let parsed = read(&format!(
            r#"<math><mi mathvariant="normal">{glyph}</mi><mi>x</mi></math>"#
        ));
        let mathml = parsed.to_mathml().unwrap();
        assert!(mathml.contains(glyph), "{mathml}");
        assert_eq!(read(&mathml).to_mathml().unwrap(), mathml);
    }
    // An operator made stretchy that does not stretch by itself keeps it in
    // MathML, also as the base of a script; elsewhere it is reported.
    for (xml, glyph) in [
        (
            r#"<mi>a</mi><mo stretchy="true">/</mo><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
            "/",
        ),
        (
            r#"<mi>a</mi><msup><mo stretchy="true">/</mo><mn>2</mn></msup><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
            "/",
        ),
        (
            r#"<msub><mo stretchy="true">/</mo><mn>2</mn></msub><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
            "/",
        ),
        (
            r#"<msub><mo stretchy="true">∥</mo><mn>2</mn></msub><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
            "∥",
        ),
        (
            r#"<msup><mo stretchy="true">(</mo><mn>2</mn></msup><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
            "(",
        ),
        // Whatever the operator: a bar or a slash otherwise written as an
        // `<mi>`, an arrow the writer marks fixed, an integral, an n-ary sum
        // with scripts, also as the base of `mmultiscripts`.
        (
            r#"<mi>a</mi><mo stretchy="true">|</mo><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
            "|",
        ),
        (
            r#"<msup><mo stretchy="true">‖</mo><mn>2</mn></msup><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
            "‖",
        ),
        (
            r#"<mi>a</mi><mo stretchy="true">↑</mo><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
            "↑",
        ),
        (
            r#"<mi>a</mi><mo stretchy="true">∕</mo><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
            "∕",
        ),
        (
            r#"<mi>a</mi><mo stretchy="true">→</mo><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
            "→",
        ),
        (
            r#"<mi>a</mi><mo stretchy="true">∫</mo><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
            "∫",
        ),
        (
            r#"<msub><mo stretchy="true">∑</mo><mn>2</mn></msub><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
            "∑",
        ),
        (
            r#"<mmultiscripts><mo stretchy="true">∏</mo><mn>1</mn><none/></mmultiscripts><mi>x</mi>"#,
            "∏",
        ),
    ] {
        let parsed = read(&format!("<math>{xml}</math>"));
        assert!(
            parsed.diagnostics().iter().any(|d| d
                .message
                .contains(&format!(r#"on "{glyph}" is kept only in MathML"#))),
            "{xml}: {:?}",
            parsed.diagnostics()
        );
        let mathml = parsed.to_mathml().unwrap();
        let sign = mathml.find(&format!(">{glyph}</mo>")).expect(&mathml);
        let tag = &mathml[mathml[..sign].rfind('<').unwrap()..sign];
        assert!(
            tag.starts_with("<mo ") && tag.contains(r#"stretchy="true""#),
            "{mathml}"
        );
        assert!(!mathml.contains(&format!(">{glyph}</mi>")), "{mathml}");
        let again = read(&mathml);
        assert_eq!(again.to_mathml().unwrap(), mathml);
        assert_eq!(again.expr(), parsed.expr(), "{xml}");
    }
    // A slash its author did not make stretchy is written without it.
    for xml in [
        r#"<mi>a</mi><mo>/</mo><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
        r#"<mi>a</mi><mo stretchy="false">/</mo><mfrac><mi>b</mi><mi>c</mi></mfrac>"#,
    ] {
        let mathml = read(&format!("<math>{xml}</math>")).to_mathml().unwrap();
        assert!(!mathml.contains("stretchy"), "{mathml}");
    }
    // A colon its author spaced otherwise than none or a relation keeps
    // those spaces, in MathML and in LaTeX.
    for (spaces, latex, mathml) in [
        (
            r#"lspace="0em" rspace="0.25em""#,
            r"a{:}\ b",
            r#"<mspace width="0.25em"/>"#,
        ),
        (
            r#"lspace="0em" rspace="0.5em""#,
            r"a{:}\enspace b",
            r#"<mspace width="0.5em"/>"#,
        ),
        (
            r#"lspace="0em" rspace="1em""#,
            r"a{:}\quad b",
            r#"<mspace width="1em"/>"#,
        ),
        (
            r#"lspace="1em" rspace="0em""#,
            r"a\quad {:}b",
            r#"<mspace width="1em"/><mo"#,
        ),
    ] {
        let colon = read(&format!(
            r#"<math><mi>a</mi><mo {spaces}>:</mo><mi>b</mi></math>"#
        ));
        assert_eq!(colon.to_latex().unwrap(), latex, "{spaces}");
        assert!(colon.diagnostics().is_empty(), "{spaces}");
        let written = colon.to_mathml().unwrap();
        assert!(written.contains(mathml), "{spaces}: {written}");
        assert!(
            written.contains(r#"lspace="0em" rspace="0em">:</mo>"#),
            "{written}"
        );
        let again = read(&written);
        assert_eq!(again.to_mathml().unwrap(), written, "{spaces}");
    }
}

/// amsmath's `\mod#1`, `\pod#1` and `\pmod#1` do not group their argument:
/// in `\mod{a+b}^2` the exponent is b's, in `\pmod{n}^2` the parenthesis's,
/// as TeX, KaTeX and MathJax set them.
#[test]
fn mod_arguments_are_not_groups() {
    let mathml = |latex: &str| convert(latex, LaTeX, MathML).unwrap();
    assert_eq!(mathml(r"a\mod{a+b}^2"), mathml(r"a\mod{a+b^2}"));
    assert!(mathml(r"a\mod{a+b}^2").contains("<msup><mi>b</mi>"));
    assert!(mathml(r"a\pmod{n}^2").contains(r#"<msup><mo stretchy="false">)</mo>"#));
    assert!(mathml(r"a\pod{n}^2").contains(r#"<msup><mo stretchy="false">)</mo>"#));
    // A single token is the argument as it is.
    assert!(mathml(r"a\mod n^2").contains("<msup><mi>n</mi>"));
    // A group in the argument is one atom: `\mod{{a+b}}^2` scripts a+b.
    assert_eq!(mathml(r"a\mod{{a+b}}^2"), mathml(r"a\mod{}{a+b}^2"));
    assert!(mathml(r"a\mod{{a+b}}^2").contains("<msup><mrow><mi>a</mi>"));
}

/// What each writer writes reads back as itself: the second serialization
/// is the first.
#[test]
fn first_serializations_are_fixed_points() {
    use mathema::Format::UnicodeMath;
    for (input, from, to) in [
        (r"\pod'+1", LaTeX, UnicodeMath),
        (r"x{'_0{}}", LaTeX, LaTeX),
        (r"x{{}_0'}", LaTeX, LaTeX),
        (r"a\mathrel{]}=b", LaTeX, MathML),
        (r"\foo\mathord{\mathrel{>}}>>B", LaTeX, MathML),
        (r"\foo{+\ce{}}x", LaTeX, LaTeX),
        (r"\bbsum", LaTeX, MathML),
        (r"\mathop{\char59687}", LaTeX, MathML),
        (r"\char65535", LaTeX, MathML),
        (
            "<math><mtext>a</mtext><mrow><mtext>b</mtext><mrow/></mrow></math>",
            MathML,
            UnicodeMath,
        ),
        (
            "<math><mtext>a</mtext><mrow><mtext>b</mtext><mrow><mrow/></mrow></mrow></math>",
            MathML,
            LaTeX,
        ),
        (
            "<math><mi>\u{3bb}</mi><mo>.</mo><mi>true</mi></math>",
            MathML,
            UnicodeMath,
        ),
        (r#"<math><mo largeop="true">⟦</mo></math>"#, MathML, MathML),
    ] {
        let once = convert(input, from, to).unwrap();
        let twice = convert(&once, to, to).unwrap();
        assert_eq!(twice, once, "{input} as {to:?}");
    }
}

#[test]
fn an_unpaired_stretchy_bracket_is_reported() {
    for (xml, latex) in [
        (r#"<math><mo stretchy="true">(</mo><mi>x</mi></math>"#, "(x"),
        (r#"<math><mi>x</mi><mo stretchy="true">)</mo></math>"#, "x)"),
    ] {
        let parsed = from_mathml(xml).unwrap();
        assert_eq!(parsed.to_latex().unwrap(), latex);
        // MathML says it, and reads it back.
        let mathml = parsed.to_mathml().unwrap();
        assert!(mathml.contains(r#"stretchy="true""#), "{mathml}");
        assert_eq!(from_mathml(&mathml).unwrap().to_mathml().unwrap(), mathml);
        assert!(
            parsed
                .diagnostics()
                .iter()
                .any(|d| d.message.contains("kept only in MathML")),
            "{xml}: {:?}",
            parsed.diagnostics()
        );
    }
}

#[test]
fn an_undefined_command_group_is_spaced_by_what_it_writes() {
    // An empty `\ce` writes nothing: `+` is last before `\}`, as it is when
    // the escaped braces are read back. An empty group is an atom.
    for (input, end) in [
        (r"\foo{+{}}x", r"+ {}\}"),
        (r"\foo{a+\ce{}}x", r"+ \}"),
        (r"\foo{+\ce{$}}x", r"+ \}"),
    ] {
        let once = convert(input, LaTeX, LaTeX).unwrap();
        assert!(once.contains(end), "{input}: {once}");
        assert_eq!(convert(&once, LaTeX, LaTeX).unwrap(), once, "{input}");
    }
    // A stray `}` leaves the group's empty row inside one more row.
    let config = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
    let once = mathema::from_latex_with(r"\foo{+\ce{$}}\ce{$}}x", &config)
        .unwrap()
        .to_latex()
        .unwrap();
    assert!(once.contains(r"+ \}"), "{once}");
    assert_eq!(convert(&once, LaTeX, LaTeX).unwrap(), once);
}

#[test]
fn the_first_of_a_repeated_attribute_counts() {
    // XML forbids a repeat; read leniently, the first one is the element's.
    let lenient = |math: &str| {
        let config = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
        let result = mathema::from_mathml_with(&format!("<math>{math}</math>"), &config);
        result.and_then(|parsed| parsed.to_latex()).unwrap()
    };
    for (repeated, single) in [
        // get_attr
        (
            r#"<mpadded width="+1em" width="0"><mi>x</mi></mpadded>"#,
            r#"<mpadded width="+1em"><mi>x</mi></mpadded>"#,
        ),
        // mspace
        (
            r#"<mspace width="1em" width="2em"/>"#,
            r#"<mspace width="1em"/>"#,
        ),
        // mstyle
        (
            r#"<mstyle mathcolor="red" mathcolor="blue"><mi>x</mi></mstyle>"#,
            r#"<mstyle mathcolor="red"><mi>x</mi></mstyle>"#,
        ),
        // mtd
        (
            r#"<mtable><mtr><mtd columnalign="left" columnalign="right"><mi>x</mi></mtd></mtr></mtable>"#,
            r#"<mtable><mtr><mtd columnalign="left"><mi>x</mi></mtd></mtr></mtable>"#,
        ),
    ] {
        assert_eq!(lenient(repeated), lenient(single), "{repeated}");
        // The second alone reads otherwise: the test tells them apart.
        let second = single
            .replace("+1em", "0")
            .replace("1em", "2em")
            .replace("red", "blue")
            .replace("left", "right");
        assert_ne!(lenient(single), lenient(&second), "{single}");
    }
}

#[test]
fn a_separator_bar_in_a_fence_reads_back_as_content() {
    let mut mathml = read(
        r#"<menclose notation="right"><mo separator="true">|</mo></menclose>"#,
        MathML,
    );
    for _ in 0..3 {
        let again = read(&inner(&mathml), MathML);
        assert_eq!(again, mathml);
        mathml = again;
    }
}

#[test]
fn a_sign_only_a_package_names_keeps_its_class() {
    // mathtools' `\coloneqq`, a relation, as MathJax has it.
    let source = "<mi>a</mi><mo>\u{2254}</mo><mi>b</mi>";
    let mathml = read(source, MathML);
    assert!(mathml.contains("<mo>\u{2254}</mo>"), "{mathml}");
    assert_eq!(read(source, LaTeX), r"a\coloneqq b");
}

#[test]
fn token_and_row_paint_stays_with_its_content() {
    for (name, body) in [
        ("mi", "x"),
        ("mn", "23"),
        ("mo", "+"),
        ("mtext", "label"),
        ("ms", "s"),
        ("mrow", "<mi>x</mi><mo>+</mo><mi>y</mi>"),
    ] {
        let painted = format!(r#"<{name} mathcolor=" red ">{body}</{name}><mi>z</mi>"#);
        let scoped =
            format!(r#"<mstyle mathcolor="red"><{name}>{body}</{name}></mstyle><mi>z</mi>"#);
        assert_eq!(read(&painted, MathML), read(&scoped, MathML), "{name}");
    }
    assert_eq!(
        read(r#"<mi mathcolor="red">x</mi>"#, LaTeX),
        r"\textcolor{red}{x}"
    );
    let painted =
        r#"<math><mrow mathbackground="yellow"><mi mathcolor="red">x</mi></mrow><mi>z</mi></math>"#;
    let fenced = r#"<mo fence="true" stretchy="true">(</mo><mi>x</mi><mo fence="true" stretchy="true">)</mo>"#;
    assert_eq!(
        read(&format!(r#"<mrow mathcolor="red">{fenced}</mrow>"#), LaTeX),
        read(
            &format!(r#"<mstyle mathcolor="red"><mrow>{fenced}</mrow></mstyle>"#),
            LaTeX
        )
    );
    let canonical = r"\textcolor{red}{x}z";
    let result = from_mathml(painted).unwrap();
    assert_eq!(result.to_latex().unwrap(), canonical);
    for (target, recovered, losses) in [
        (MathML, canonical, 1),
        (LaTeX, canonical, 1),
        (Omml, "xz", 2),
        (mathema::Format::Mtef, r"\textcolor{#ff0000}{x}z", 1),
        // UnicodeMath writes the colour (`✎(red&x)z`) but no background.
        (UnicodeMath, canonical, 1),
    ] {
        let (out, diagnostics) =
            mathema::convert_with_diagnostics(painted, MathML, target).unwrap();
        assert_eq!(diagnostics.len(), losses, "{target}: {diagnostics:?}");
        assert_eq!(convert(&out, target, LaTeX).unwrap(), recovered, "{target}");
    }
    #[cfg(feature = "render")]
    assert_eq!(result.drawing(), from_latex(canonical).unwrap().drawing());
    #[cfg(feature = "raster")]
    {
        let expected = from_latex(canonical).unwrap();
        assert_eq!(result.to_png().unwrap(), expected.to_png().unwrap());
        assert_eq!(result.to_jpeg().unwrap(), expected.to_jpeg().unwrap());
    }
}

#[test]
fn painted_large_operators_keep_their_limits_and_geometry() {
    for display in ["inline", "block"] {
        for (attrs, movable) in [("", true), (" movablelimits='false'", false)] {
            let plain = format!(
                "<math display='{display}'><munderover><mo{attrs}>∑</mo><mi>i</mi><mi>n</mi></munderover><mi>x</mi></math>"
            );
            let painted = plain.replace("<mo", "<mo mathcolor='red'");
            let result = from_mathml(&painted).unwrap();
            let xml = result.to_mathml().unwrap();
            let tree = roxmltree::Document::parse(&xml).unwrap();
            let sign = tree.descendants().find(|el| el.has_tag_name("mo")).unwrap();
            assert_eq!(sign.attribute("mathcolor"), Some("red"), "{xml}");
            assert_eq!(
                sign.attribute("movablelimits"),
                Some(if movable { "true" } else { "false" })
            );
            assert!(sign.parent().unwrap().has_tag_name("munderover"));
            let latex = result.to_latex().unwrap();
            assert!(
                latex.contains(r"\textcolor{red}{\sum}") && latex.ends_with("_i^nx"),
                "{latex}"
            );
            #[cfg(feature = "render")]
            {
                let geometry = |source: &str| {
                    let svg = from_mathml(source).unwrap().drawing();
                    let tree = roxmltree::Document::parse(&svg).unwrap();
                    let mut glyphs: Vec<_> = tree
                        .descendants()
                        .filter(|el| el.has_tag_name("use"))
                        .map(|el| {
                            (
                                el.attribute("href").unwrap().to_owned(),
                                el.attribute("transform").unwrap().to_owned(),
                            )
                        })
                        .collect();
                    glyphs.sort();
                    (
                        tree.root_element().attribute("viewBox").unwrap().to_owned(),
                        glyphs,
                    )
                };
                assert_eq!(geometry(&painted), geometry(&plain), "{painted}");
            }
        }
    }
}

#[test]
fn token_row_and_style_backgrounds_leave_math_geometry_unchanged() {
    for (tag, body, tex) in [
        ("mi", "x", "x"),
        ("mrow", "<msup><mi>x</mi><mn>2</mn></msup>", "x^{2}"),
        (
            "mstyle",
            "<mfrac><mi>a</mi><mi>b</mi></mfrac>",
            r"\frac{a}{b}",
        ),
    ] {
        let plain = from_mathml(&format!("<{tag}>{body}</{tag}>")).unwrap();
        for bg in ["yellow", "transparent", "#ff00"] {
            let xml = format!("<{tag} mathbackground='{bg}'>{body}</{tag}>");
            let result = from_mathml(&xml).unwrap();
            assert_eq!(result.to_latex().unwrap(), tex);
            assert_eq!(result.expr(), plain.expr());
            assert!(
                result
                    .diagnostics()
                    .iter()
                    .any(|d| d.message.contains("mathbackground"))
            );
            #[cfg(feature = "render")]
            assert_eq!(result.drawing(), plain.drawing());
        }
    }
    let plain = "<math><mi>y</mi><mo>=</mo><mstyle mathcolor='red'><mfrac><mi>a</mi><mi>b</mi></mfrac></mstyle></math>";
    let painted =
        from_mathml(&plain.replace("<mstyle ", "<mstyle mathbackground='yellow' ")).unwrap();
    let plain = from_mathml(plain).unwrap();
    assert_eq!(
        painted.to_latex().unwrap(),
        r"y= \textcolor{red}{\frac{a}{b}}"
    );
    assert_eq!(painted.expr(), plain.expr());
    #[cfg(feature = "render")]
    assert_eq!(painted.drawing(), plain.drawing());
}

#[test]
fn explicitly_upright_words_remain_one_identifier() {
    for word in ["ab", "sin", "résumé"] {
        let tokens = format!(r#"<mi mathvariant="normal">{word}</mi><mi>x</mi>"#);
        assert_eq!(read(&tokens, LaTeX), format!(r"\mathrm{{{word}}}x"));
        assert_eq!(inner(&read(&tokens, MathML)), tokens);
    }
    assert_eq!(read("<mi>sin</mi><mi>x</mi>", LaTeX), r"\sin x");
}

#[test]
fn arrow_accents_stretch_and_recover_the_same_command() {
    for (command, glyph) in [
        ("overrightarrow", '→'),
        ("overleftarrow", '←'),
        ("overleftrightarrow", '↔'),
        ("overleftharpoon", '↼'),
        ("overrightharpoon", '⇀'),
        ("Overrightarrow", '⇒'),
        ("underleftarrow", '←'),
        ("underrightarrow", '→'),
        ("underleftrightarrow", '↔'),
    ] {
        let latex = format!(r"\{command}{{abc}}");
        let parsed = from_latex(&latex).unwrap();
        let xml = parsed.to_mathml().unwrap();
        assert!(
            xml.contains(&format!(r#"<mo stretchy="true">{glyph}</mo>"#)),
            "{xml}"
        );
        let recovered = from_mathml(&xml).unwrap();
        assert_eq!(recovered.to_latex().unwrap(), latex);
        assert_eq!(recovered.expr(), parsed.expr());
        #[cfg(feature = "render")]
        assert_eq!(recovered.drawing(), parsed.drawing());
    }
    assert!(mathml(r"\vec{abc}").contains(r#"<mo stretchy="false">⃗</mo>"#));
}

#[test]
fn lenient_namespace_errors_preserve_content_and_valid_bindings() {
    let limit = (0..140)
        .map(|i| format!("xmlns:p{i}='urn:{i}' "))
        .collect::<String>();
    for attrs in ["xmlns:xml='urn:x'", "xmlns:xmlns='urn:x'", &limit] {
        let xml = format!("<math {attrs}><mi>y</mi><mi>x</mi></math>");
        let strict = from_mathml(&xml).unwrap_err().to_string();
        assert!(
            strict.contains("namespace") && !strict.contains("NamespaceResolver"),
            "{strict}"
        );
        let config = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
        let result = mathema::from_mathml_with(&xml, &config).unwrap();
        assert_eq!(result.to_latex().unwrap(), "yx");
        assert_eq!(result.diagnostics().len(), 1);
        assert!(result.diagnostics()[0].message.contains("binding ignored"));
    }
    let config = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
    let xml = r#"<math><mrow xmlns:xml="urn:bad" xmlns:m="http://www.w3.org/1998/Math/MathML"><m:mi>x</m:mi></mrow><mi>y</mi></math>"#;
    assert_eq!(
        mathema::from_mathml_with(xml, &config)
            .unwrap()
            .to_latex()
            .unwrap(),
        "xy"
    );
}

#[test]
fn foreign_elements_cannot_supply_mathml_tokens_or_arguments() {
    let math = "http://www.w3.org/1998/Math/MathML";
    let xml = format!(
        r#"<m:math xmlns:m="{math}" xmlns:f="urn:foreign"><f:mi>y</f:mi><f:mrow><m:mi>z</m:mi></f:mrow><m:mfrac><f:mi/><m:mn>1</m:mn><m:mn>2</m:mn></m:mfrac></m:math>"#
    );
    let parsed = from_mathml(&xml).unwrap();
    assert_eq!(parsed.to_latex().unwrap(), r"\frac{}{1}");
    assert!(
        parsed
            .diagnostics()
            .iter()
            .any(|d| d.message.contains("urn:foreign"))
    );
    for xml in [
        "<math><f:mi>z</f:mi><mi>x</mi></math>",
        "<f:mi/><mi>x</mi>",
        "<math><mi xmlns:f='urn:temporary'/><f:mi/><mi>x</mi></math>",
    ] {
        assert!(
            from_mathml(xml)
                .unwrap_err()
                .to_string()
                .contains("undeclared prefix"),
            "{xml}"
        );
        let config = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
        let parsed = mathema::from_mathml_with(xml, &config).unwrap();
        assert_eq!(parsed.to_latex().unwrap(), "x");
        assert!(
            parsed
                .diagnostics()
                .iter()
                .any(|d| d.message.contains("undeclared prefix"))
        );
    }
    let xml = format!(
        r#"<math xmlns="{math}"><mrow xmlns="urn:foreign"><mi>y</mi></mrow><mi>x</mi></math>"#
    );
    assert_eq!(from_mathml(&xml).unwrap().to_latex().unwrap(), "x");
    let xml = format!(r#"<m:math xmlns:m="{math}" xmlns="urn:foreign"><mi>y</mi></m:math>"#);
    assert!(from_mathml(&xml).unwrap().to_latex().unwrap().is_empty());
}

#[test]
fn foreign_children_keep_their_argument_positions() {
    for foreign in ["<x:a xmlns:x='urn:x'/>", "<a xmlns='urn:x'><mi>z</mi></a>"] {
        for (xml, expected) in [
            (format!("<mfrac>{foreign}<mi>b</mi></mfrac>"), r"\frac{}{b}"),
            (format!("<msup><mi>x</mi>{foreign}<mn>2</mn></msup>"), "x"),
            (format!("<mroot>{foreign}<mn>3</mn></mroot>"), r"\sqrt[3]{}"),
            (
                format!("<mmultiscripts><mi>x</mi>{foreign}<mn>2</mn></mmultiscripts>"),
                "x^{2}",
            ),
        ] {
            assert_eq!(read(&xml, LaTeX), expected, "{xml}");
        }
    }
    for template in [
        "<apply><divide/>{slot}<ci>b</ci></apply>",
        "<apply>{slot}<ci>b</ci><ci>c</ci></apply>",
        "<interval>{slot}<cn>3</cn></interval>",
        "<semantics>{slot}<mi>b</mi></semantics>",
    ] {
        let expected = read(&template.replace("{slot}", "<mrow/>"), LaTeX);
        assert_eq!(
            read(&template.replace("{slot}", "<a xmlns='urn:x'/>"), LaTeX),
            expected,
            "{template}"
        );
    }
}

#[test]
fn embedded_math_and_host_text_survive_foreign_wrappers() {
    let math = "http://www.w3.org/1998/Math/MathML";
    for (xml, expected) in [
        (
            format!(
                "<html xmlns='http://www.w3.org/1999/xhtml'><body><p>t <math xmlns='{math}'><mi>x</mi></math></p></body></html>"
            ),
            "tx",
        ),
        (
            format!(
                "<svg xmlns='http://www.w3.org/2000/svg' xmlns:m='{math}'><foreignObject><m:math><m:mn>2</m:mn></m:math></foreignObject></svg>"
            ),
            "2",
        ),
        (
            format!(
                "<host xmlns='urn:h'><math xmlns='{math}'><mi>a</mi></math>+<p><math xmlns='{math}'><mi>b</mi></math></p></host>"
            ),
            r"a\text{+}b",
        ),
    ] {
        assert_eq!(from_mathml(&xml).unwrap().to_latex().unwrap(), expected);
    }
    let island = format!(
        "<svg xmlns='urn:svg'><foreignObject><math xmlns='{math}'><mfrac><mi>a</mi><mi>b</mi></mfrac></math></foreignObject></svg>"
    );
    for xml in [
        format!("<html>{island}</html>"),
        format!("<mi>t</mi>{island}"),
    ] {
        assert!(
            from_mathml(&xml)
                .unwrap()
                .to_latex()
                .unwrap()
                .ends_with(r"\frac{a}{b}"),
            "{xml}"
        );
    }
    for empty in [
        "<math xmlns='urn:wrong'/>",
        "<math xmlns='urn:wrong'></math>",
    ] {
        assert!(from_mathml(empty).is_err());
    }
    assert!(from_mathml("<math/><h:div xmlns:h='urn:h'/>").is_err());
    for uri in ["urn:wrong", &format!("{math}/")] {
        let xml = format!("<math xmlns='{uri}'><mi>x</mi><mi xmlns='urn:other'>y</mi></math>");
        let parsed = from_mathml(&xml).unwrap();
        assert_eq!(parsed.to_latex().unwrap(), "x");
        assert!(parsed.diagnostics().iter().any(|d| d.message.contains(uri)));
    }
}

#[test]
fn latex_color_profiles_preserve_names_and_transparent_frames() {
    let pdf = mathema::Config::default().with_latex_profile(mathema::LatexProfile::PdfLaTeX);
    for (input, katex, portable) in [
        (
            r"\color{RoyalBlue}x",
            r"\textcolor{RoyalBlue}{x}",
            r"\textcolor{RoyalBlue}{x}",
        ),
        (
            r"\textcolor{ForestGreen}{x}",
            r"\textcolor{ForestGreen}{x}",
            r"\textcolor{ForestGreen}{x}",
        ),
        (
            r"\textcolor{navy}{x}",
            r"\textcolor{navy}{x}",
            r"\textcolor{navy}{x}",
        ),
        (
            r"\textcolor{myblue}{x}",
            r"\textcolor{myblue}{x}",
            r"\textcolor{myblue}{x}",
        ),
        (
            r"\definecolor{myblue}{RGB}{1,2,3}\textcolor{myblue}{x}",
            r"\textcolor{#010203}{x}",
            r"\textcolor[HTML]{010203}{x}",
        ),
        (
            r"\textcolor{red!30!myblue}{x}",
            r"\textcolor{red!30!myblue}{x}",
            r"\textcolor{red!30!myblue}{x}",
        ),
        (
            r"\textcolor{currentColor}{x}",
            r"\textcolor{currentColor}{x}",
            r"\textcolor{.}{x}",
        ),
    ] {
        assert_eq!(convert(input, LaTeX, LaTeX).unwrap(), katex, "{input}");
        assert_eq!(
            mathema::convert_with(input, LaTeX, LaTeX, &pdf).unwrap(),
            portable,
            "{input}"
        );
    }
    let css = "<mi mathcolor='ForestGreen'>x</mi>";
    assert_eq!(
        from_mathml(css).unwrap().to_latex_with(&pdf).unwrap(),
        r"\textcolor[HTML]{228b22}{x}"
    );
    for (input, katex) in [
        (r"\textcolor{transparent}{x}", r"\textcolor{transparent}{x}"),
        (
            r"\colorbox{transparent}{$x$}",
            r"\colorbox{transparent}{$x$}",
        ),
        (
            r"\fcolorbox{red}{transparent}{$x$}",
            r"\fcolorbox{red}{transparent}{$x$}",
        ),
        (r"\colorbox{#ff00}{$x$}", r"\colorbox{#ff00}{$x$}"),
        (r"\textcolor{#12345680}{x}", r"\textcolor{#12345680}{x}"),
    ] {
        let (output, ds) = mathema::convert_with_diagnostics(input, LaTeX, LaTeX).unwrap();
        assert_eq!(output, katex);
        assert!(ds.is_empty(), "{ds:?}");
        let (output, ds) =
            mathema::convert_with_config_and_diagnostics(input, LaTeX, LaTeX, &pdf).unwrap();
        assert!(ds.iter().any(|d| d.message.contains("alpha")), "{ds:?}");
        if input.contains("fcolorbox") {
            assert!(
                output.contains(r"\textcolor{red}{\fbox{") && output.contains(r"\ensuremath{x}"),
                "{output}"
            );
        } else if input.contains("80") {
            assert_eq!(output, r"\textcolor[HTML]{123456}{x}");
        } else if input.contains("colorbox") {
            // An invisible `\colorbox` keeps its padding.
            assert_eq!(output, r"{\setlength{\fboxrule}{0pt}\fbox{\ensuremath{x}}}");
        } else {
            assert_eq!(output, "x");
        }
    }
}

#[test]
fn rule_backgrounds_validate_paint_and_preserve_transparent_dimensions() {
    for bad in [
        "var(--p, red) }extra{",
        "url(#fill)",
        "attr(color)",
        "rgb(50%, 0, 0)",
    ] {
        let xml = format!("<mspace width='2em' height='1em' mathbackground='{bad}'/>");
        let result = from_mathml(&xml).unwrap();
        assert!(
            result
                .diagnostics()
                .iter()
                .any(|d| d.message.contains("unsupported mathbackground"))
        );
        assert!(!result.to_latex().unwrap().contains(r"\rule"));
        #[cfg(feature = "render")]
        assert!(!result.drawing().contains(bad));
    }
    let rule = from_mathml("<mspace width='2em' height='1em' mathbackground='black'/>").unwrap();
    for color in ["transparent", "#ff00", "rgba(1, 2, 3, 0)"] {
        let result = from_mathml(&format!(
            "<mspace width='2em' height='1em' mathbackground='{color}'/>"
        ))
        .unwrap();
        assert_eq!(
            result.to_latex().unwrap(),
            format!(r"\phantom{{{}}}", rule.to_latex().unwrap())
        );
    }
}

/// A frame without a border color is drawn in the text's color: a
/// transparent fill leaves it, and every target keeps it.
#[test]
fn transparent_fill_keeps_an_implicit_frame() {
    for fill in ["transparent", "#ff00", "rgba(1, 2, 3, 0)"] {
        let xml = format!(
            r#"<math><menclose notation="box" mathbackground="{fill}"><mi>x</mi></menclose></math>"#
        );
        let result = from_mathml(&xml).unwrap();
        for target in [Omml, mathema::Format::Mtef, UnicodeMath] {
            let output = mathema::convert(&xml, mathema::Format::MathML, target).unwrap();
            assert_eq!(
                convert(&output, target, LaTeX).unwrap(),
                r"\boxed{x}",
                "{fill} {target}"
            );
        }
        let pdf = mathema::Config::default().with_latex_profile(mathema::LatexProfile::PdfLaTeX);
        let latex = mathema::write_expr(&result.expr(), LaTeX, &pdf).unwrap();
        assert_eq!(latex, r"\boxed{x}", "{fill}");
    }
    // An explicit transparent border is an invisible frame.
    let xml = r#"<math><menclose notation="box" style="border-color: transparent"><mi>x</mi></menclose></math>"#;
    for target in [Omml, mathema::Format::Mtef, UnicodeMath] {
        let output = mathema::convert(xml, mathema::Format::MathML, target).unwrap();
        assert_eq!(convert(&output, target, LaTeX).unwrap(), "x", "{target}");
    }
}

#[test]
fn zero_alpha_preserves_content_and_inherited_office_ink() {
    for (tex, expected) in [
        (r"\colorbox{transparent}{$x$}", "x"),
        (r"\fcolorbox{red}{#ff00}{$x$}", r"\boxed{x}"),
        (r"\fcolorbox{#ff00}{#ff00}{$x$}", "x"),
    ] {
        for target in [Omml, mathema::Format::Mtef, UnicodeMath] {
            let (output, ds) = mathema::convert_with_diagnostics(tex, LaTeX, target).unwrap();
            assert!(!ds.is_empty(), "{tex} {target}");
            assert_eq!(
                convert(&output, target, LaTeX).unwrap(),
                expected,
                "{tex} {target}"
            );
        }
    }
    let result = from_mathml(
        "<math><mstyle mathcolor='red'><mi mathcolor='#ff00'>x</mi><mi>y</mi></mstyle></math>",
    )
    .unwrap();
    let (mtef, ds) = result.to_mtef_with_diagnostics().unwrap();
    assert!(ds.iter().any(|d| d.message.contains("zero alpha")));
    let recovered = convert(&mtef, mathema::Format::Mtef, LaTeX).unwrap();
    assert!(
        recovered.contains("#ff0000") && !recovered.contains("#ffff00"),
        "{recovered}"
    );
    let options = mathema::OmmlOptions::default()
        .with_run_properties(mathema::OmmlRunProperties::WordprocessingMl);
    let (omml, ds) = result.to_omml_with_options(&options).unwrap();
    assert!(ds.iter().any(|d| d.message.contains("zero alpha")));
    assert!(
        omml.contains("FF0000") && !omml.contains("FFFF00"),
        "{omml}"
    );
    let (xml, ds) = result
        .to_mathml_with_options_and_diagnostics(&mathema::MathmlOptions::standard())
        .unwrap();
    assert!(ds.iter().any(|d| d.message.contains("zero alpha")));
    assert!(
        xml.contains("mathcolor=\"red\"") && !xml.contains("#ffff00"),
        "{xml}"
    );
}

#[test]
fn css_colors_preserve_rgb_and_report_unrepresentable_alpha() {
    for (css, hex, alpha) in [
        ("#f00", "ff0000", false),
        ("#FF0000", "ff0000", false),
        ("#ff000080", "ff0000", true),
        ("#f008", "ff0000", true),
        ("rEbEcCaPuRpLe", "663399", false),
        ("rgb(255 0 0 / .5)", "ff0000", true),
        ("hsl(0,100%,50%)", "ff0000", false),
    ] {
        let xml = format!(r#"<math><mi mathcolor="{css}">x</mi></math>"#);
        let result = from_mathml(&xml).unwrap();
        assert!(result.diagnostics().is_empty(), "{css}");
        let (latex, ds) = result.to_latex_with_diagnostics().unwrap();
        let spelling = match css {
            "rgb(255 0 0 / .5)" => "#ff000080",
            "hsl(0,100%,50%)" => "#ff0000",
            other => other,
        };
        assert_eq!(latex, format!(r"\textcolor{{{spelling}}}{{x}}"));
        assert!(ds.is_empty(), "{css}: {ds:?}");
        let pdf = mathema::Config::default().with_latex_profile(mathema::LatexProfile::PdfLaTeX);
        let (latex, ds) =
            mathema::convert_with_config_and_diagnostics(&xml, MathML, LaTeX, &pdf).unwrap();
        let pdf_hex = css
            .strip_prefix('#')
            .filter(|h| h.len() == 6)
            .unwrap_or(hex);
        assert_eq!(latex, format!(r"\textcolor[HTML]{{{pdf_hex}}}{{x}}"));
        assert_eq!(
            ds.iter().any(|d| d.message.contains("alpha")),
            alpha,
            "{css}"
        );
        let (mathml, ds) = result.to_mathml_with_diagnostics().unwrap();
        assert!(mathml.contains(&format!(r#"mathcolor="{css}""#)) && ds.is_empty());
        let (standard, ds) = result
            .to_mathml_with_options_and_diagnostics(
                &mathema::writer::mathml::MathmlOptions::standard(),
            )
            .unwrap();
        let standard_color = if css.starts_with('#') && matches!(css.len(), 4 | 7) {
            css.to_owned()
        } else {
            format!("#{hex}")
        };
        assert!(standard.contains(&format!(r#"mathcolor="{standard_color}""#)));
        assert_eq!(ds.iter().any(|d| d.message.contains("alpha")), alpha);
        let (mtef, ds) = result.to_mtef_with_diagnostics().unwrap();
        assert_eq!(ds.iter().any(|d| d.message.contains("alpha")), alpha);
        assert_eq!(
            convert(&mtef, mathema::Format::Mtef, LaTeX).unwrap(),
            format!(r"\textcolor{{#{hex}}}{{x}}")
        );
        let options = mathema::OmmlOptions::default()
            .with_run_properties(mathema::OmmlRunProperties::WordprocessingMl);
        let (omml, ds) = result.to_omml_with_options(&options).unwrap();
        assert!(omml.contains(&hex.to_uppercase()), "{omml}");
        assert_eq!(ds.iter().any(|d| d.message.contains("alpha")), alpha);
        // UnicodeMath writes a colour as a name or `#` value (`✎(#f00&x)`),
        // one written as a CSS function as its `#` value, with its alpha.
        let (unicode, ds) = result.to_unicode_math_with_diagnostics().unwrap();
        assert!(ds.is_empty(), "{css}: {ds:?}");
        assert!(
            unicode.contains(&format!("\u{270E}({spelling}&")),
            "{unicode}"
        );
        assert_eq!(
            convert(&unicode, UnicodeMath, LaTeX).unwrap(),
            format!(r"\textcolor{{{spelling}}}{{x}}"),
            "{css}"
        );
    }
    let current = r#"<math><mi mathcolor="red" mathbackground="currentcolor">x</mi></math>"#;
    assert_eq!(
        convert(current, MathML, LaTeX).unwrap(),
        r"\textcolor{red}{x}"
    );
    let roundtrip = convert(&convert(current, MathML, LaTeX).unwrap(), LaTeX, MathML).unwrap();
    assert_eq!(roundtrip, convert(current, MathML, MathML).unwrap());
    for (format, input) in [
        (LaTeX, r"\color{nosuchcolor}x"),
        (LaTeX, r"\definecolor{a}{HTML}{zzz}\color{a}x"),
        (MathML, r#"<math><mi mathcolor="nosuchcolor">x</mi></math>"#),
    ] {
        let (out, warnings) = mathema::convert_with_diagnostics(input, format, MathML).unwrap();
        assert!(
            !out.contains("mathcolor") && out.contains("<mi>x</mi>"),
            "{out}"
        );
        assert!(
            warnings.iter().any(|d| d.message.contains("color")),
            "{input}"
        );
    }
}
