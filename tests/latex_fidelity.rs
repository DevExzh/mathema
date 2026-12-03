//! LaTeX reading and writing that follows TeX and KaTeX: what they accept,
//! what they reject, and what a written formula reads back as.

use mathema::error::{Config, Strictness};
use mathema::{Format, convert_with, convert_with_config_and_diagnostics};

fn lenient() -> Config {
    Config::default().with_strictness(Strictness::Lenient)
}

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
        // An atom: an empty base `{}` would give the next atom prescripts.
        (
            "<math><msup><mo/><mn>2</mn></msup></math>",
            r"{\mathord{}}^{2}",
        ),
        (
            "<math><mn>1</mn><msub><mo/><mi>i</mi></msub><mn>1</mn></math>",
            r"1{\mathord{}}_i1",
        ),
        // Two numbers do not join into one.
        ("<math><mn>1</mn><mo/><mn>2</mn></math>", r"1\mathord{}2"),
        (
            "<math><mn>.5</mn><mo/><mn>5.0</mn></math>",
            r".5\mathord{}5.0",
        ),
        (
            "<math><mn>.5</mn><mo></mo><mo/><mn>5.0</mn></math>",
            r".5\mathord{}5.0",
        ),
        (
            "<math><mn>1</mn><mo/><msup><mn>2</mn><mi>x</mi></msup></math>",
            r"1\mathord{}2^x",
        ),
        ("<math><mn>1</mn><mo/></math>", "1"),
        (
            "<math><mover><mi>x</mi><mo/></mover></math>",
            r"\overset{}{x}",
        ),
        ("<math><mi>sin</mi><mo/><mi>x</mi></math>", r"\sin x"),
        ("<math><mo>(</mo><mo/><mo>)</mo></math>", "()"),
        // In a fence too.
        (
            "<math><mfenced separators=\"\"><mn>1</mn><mo/><mn>2</mn></mfenced></math>",
            r"\left( 1\mathord{}2 \right)",
        ),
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
        // The numbers stay apart.
        let numbers = |text: &str, from| {
            convert_with(text, from, Format::MathML, &Config::default())
                .unwrap()
                .matches("<mn>")
                .count()
        };
        assert_eq!(
            numbers(&out, Format::LaTeX),
            numbers(mathml, Format::MathML),
            "{mathml}"
        );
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

// An undefined command in text mode is reported and kept, as in math mode
// (KaTeX: "Undefined control sequence"), not silently dropped.
#[test]
fn undefined_command_in_text_is_reported_and_kept() {
    for config in [Config::default(), lenient()] {
        let (latex, diagnostics) = convert_with_config_and_diagnostics(
            r"\text{a\foo b}",
            Format::LaTeX,
            Format::LaTeX,
            &config,
        )
        .unwrap();
        assert_eq!(
            latex,
            r"\text{a}\mathord{\text{\textbackslash{}foo}}\text{b}"
        );
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message == r"undefined control sequence \foo"),
            "{diagnostics:?}"
        );
        let mathml = convert_with(
            r"\textbf{a\foo{x} b}",
            Format::LaTeX,
            Format::MathML,
            &config,
        )
        .unwrap();
        assert!(
            mathml.contains(
                r#"<mtext mathvariant="bold">a</mtext><merror><mtext>\foo</mtext></merror><mtext mathvariant="bold">x b</mtext>"#
            ),
            "{mathml}"
        );
    }
    stable_latex(r"\text{a\foo b}", Format::LaTeX);
    // Every control word KaTeX accepts in text is defined: its symbol, its
    // accent, or (a size or colour macro) nothing, without a report.
    for (input, latex) in [
        (r"\text{a\textbraceleft b}", r"\text{a\{b}"),
        (r"\text{a\textbraceright b}", r"\text{a\}b}"),
        (r"\text{a\textunderscore b}", r"\text{a\_b}"),
        (r"\text{a\textbardbl b}", "\\text{a\u{2016}b}"),
        // A circle pdfLaTeX and KaTeX draw: `\textcircled`, not the combining
        // mark.
        (r"\text{a\textcircled{x} b}", r"\text{a\textcircled{x} b}"),
        (r"\text{a\textcircled{} b}", r"\text{a\textcircled{} b}"),
        (r"\text{a\dotsx b}", "\\text{a\u{2026}\u{2009}b}"),
        (r"\text{a\sixptsize b}", r"\text{ab}"),
        (r"\text{a\kaBlue b}", r"\text{ab}"),
        (r"\text{a\kaGreen b}", r"\text{ab}"),
    ] {
        let (out, diagnostics) = convert_with_config_and_diagnostics(
            input,
            Format::LaTeX,
            Format::LaTeX,
            &Config::default(),
        )
        .unwrap();
        assert_eq!(out, latex, "{input}");
        assert!(diagnostics.is_empty(), "{input}: {diagnostics:?}");
    }
    for (hue, shades) in [
        ("blue", "ABCDE"),
        ("teal", "ABCDE"),
        ("green", "ABCDE"),
        ("gold", "ABCDE"),
        ("red", "ABCDE"),
        ("maroon", "ABCDE"),
        ("purple", "ABCDE"),
        ("mint", "ABC"),
        ("gray", "ABCDEFGHI"),
    ] {
        for shade in shades.chars() {
            let input = format!(r"\text{{a\{hue}{shade}{{b}}c}}");
            let (out, diagnostics) = convert_with_config_and_diagnostics(
                &input,
                Format::LaTeX,
                Format::LaTeX,
                &Config::default(),
            )
            .unwrap();
            assert_eq!(out, r"\text{abc}", "{input}");
            assert!(diagnostics.is_empty(), "{input}: {diagnostics:?}");
        }
    }
    // A shade past the palette is no colour macro.
    for input in [r"\text{a\grayJ b}", r"\text{a\mintD b}"] {
        let (_, diagnostics) =
            convert_with_config_and_diagnostics(input, Format::LaTeX, Format::LaTeX, &lenient())
                .unwrap();
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.starts_with("undefined control sequence")),
            "{input}: {diagnostics:?}"
        );
    }
    // A dangerous command is kept as inert text with its own warning.
    let (latex, diagnostics) = convert_with_config_and_diagnostics(
        r"\text{a\input b}",
        Format::LaTeX,
        Format::LaTeX,
        &Config::default(),
    )
    .unwrap();
    assert!(latex.contains(r"\textbackslash{}input"), "{latex}");
    assert!(
        diagnostics
            .iter()
            .any(|d| d.message.contains("not allowed"))
    );
    // A command math mode knows is not reported here.
    let (latex, diagnostics) = convert_with_config_and_diagnostics(
        r"\text{a\quad b}",
        Format::LaTeX,
        Format::LaTeX,
        &Config::default(),
    )
    .unwrap();
    assert_eq!(latex, r"\text{ab}");
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

// A font or color switch stays in force after a line break in its list, as
// in KaTeX; a table row separator still ends it with the cell.
#[test]
fn style_switches_apply_to_every_line() {
    for (input, latex, mathml) in [
        (
            r"{\bf a \\ b}",
            r"\mathbf{a}\\ \mathbf{b}",
            r#"<mstyle mathvariant="bold"><mi>a</mi></mstyle><mspace linebreak="newline"/><mstyle mathvariant="bold"><mi>b</mi></mstyle>"#,
        ),
        (
            r"\begin{matrix}{\color{red} a \\ b}\end{matrix}",
            r"\begin{matrix} {\textcolor{red}{a}\\ \textcolor{red}{b}} \end{matrix}",
            r#"<mstyle mathcolor="red"><mi>a</mi></mstyle><mspace linebreak="newline"/><mstyle mathcolor="red"><mi>b</mi></mstyle>"#,
        ),
        (
            r"x\color{red} a \\ b \over c",
            r"\frac{x\textcolor{red}{a}\\ \textcolor{red}{b}}{\textcolor{red}{c}}",
            r#"<mstyle mathcolor="red"><mi>c</mi></mstyle>"#,
        ),
        (
            r"\left(\bf a \\ b\right)",
            r"\left( \mathbf{a}\\ \mathbf{b} \right)",
            r#"<mspace linebreak="newline"/><mstyle mathvariant="bold"><mi>b</mi></mstyle>"#,
        ),
        // A cell ends at its row separator, and the switch with it.
        (
            r"\begin{matrix}\bf a \\ b\end{matrix}",
            r"\begin{matrix} \mathbf{a} \\ b \end{matrix}",
            r#"<mtd columnalign="center"><mi>b</mi></mtd>"#,
        ),
        (
            r"\begin{matrix}\color{red} a \\ b\end{matrix}",
            r"\begin{matrix} \textcolor{red}{a} \\ b \end{matrix}",
            r#"<mtd columnalign="center"><mi>b</mi></mtd>"#,
        ),
        // `\cr` too, as in KaTeX, pdfLaTeX and XeLaTeX: two rows, b in black.
        (
            r"\begin{matrix}\color{red}a\cr b\end{matrix}",
            r"\begin{matrix} \textcolor{red}{a} \\ b \end{matrix}",
            r#"<mtd columnalign="center"><mi>b</mi></mtd>"#,
        ),
        (
            r"\begin{aligned}\color{red}a&=b\cr c&=d\end{aligned}",
            r"\begin{aligned} \textcolor{red}{a} & = b \\ c & = d \end{aligned}",
            r#"<mtd columnalign="right"><mstyle displaystyle="true" scriptlevel="0"><mi>c</mi>"#,
        ),
        (
            r"\begin{cases}\color{red}a&b\cr c&d\end{cases}",
            r"\begin{cases} \textcolor{red}{a} & b \\ c & d \end{cases}",
            r#"<mtd columnalign="left"><mi>c</mi></mtd>"#,
        ),
    ] {
        assert_eq!(stable_latex(input, Format::LaTeX), latex, "{input}");
        let out = convert_with(input, Format::LaTeX, Format::MathML, &Config::default()).unwrap();
        assert!(out.contains(mathml), "{input}: {out}");
    }
    // `\newline` ends no row of a table: TeX keeps the cell on one line,
    // the switch in force over it. (KaTeX, whose `\newline` is `\\`, starts
    // a new row; TeX is followed.)
    for (input, latex) in [
        (
            r"\begin{matrix}\color{red}a\newline b\end{matrix}",
            r"\begin{matrix} \textcolor{red}{ab} \end{matrix}",
        ),
        (
            r"\begin{matrix}\bf a\newline b\end{matrix}",
            r"\begin{matrix} \mathbf{ab} \end{matrix}",
        ),
        (
            r"\begin{matrix}a\newline b\end{matrix}",
            r"\begin{matrix} ab \end{matrix}",
        ),
        // At any depth in the cell (pdfLaTeX: both letters red, on one line).
        (
            r"\begin{matrix}{\color{red}a\newline b}\end{matrix}",
            r"\begin{matrix} \textcolor{red}{ab} \end{matrix}",
        ),
        (
            r"\begin{matrix}\frac{a\newline b}{c}\end{matrix}",
            r"\begin{matrix} \frac{ab}{c} \end{matrix}",
        ),
    ] {
        let (out, diagnostics) =
            convert_with_config_and_diagnostics(input, Format::LaTeX, Format::LaTeX, &lenient())
                .unwrap();
        assert_eq!(out, latex, "{input}");
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains(r"\newline in a table cell")),
            "{input}: {diagnostics:?}"
        );
    }
    // Without normalization the lines join the enclosing list too.
    let read = mathema::from_latex(r"x\bf a\\ b").unwrap();
    assert_eq!(read.to_latex().unwrap(), r"x\mathbf{a}\\ \mathbf{b}");
}

// amsmath sets a `\sideset` group in a box, where `\\` has no line to end:
// TeX draws nothing for it. It must not escape as a line break of the
// formula.
#[test]
fn sideset_line_break_does_not_escape() {
    for (input, latex) in [
        (r"\sideset{_1 \\ 2}{}\sum", r"{{}_{1}2}\sum"),
        (r"\sideset{_1 {a\\b}}{}\sum", r"{{}_{1}a}b\sum"),
        (r"\sideset{\\}{}\sum", r"\sum"),
        // At any depth in the group, as pdfLaTeX draws it.
        (r"\sideset{_{a\\b}}{}\sum", r"{{}_{ab}\sum}"),
        (r"\sideset{}{^1 \\ 2}\sum", r"{\sum}^{1}2"),
        (r"\sideset{\frac{a\\b}{c}}{}\sum", r"\frac{ab}{c}\sum"),
        (r"\sideset{_1 \\[2pt] 2}{}\sum", r"{{}_{1}2}\sum"),
        (r"\sideset{_1 \newline 2}{}\sum", r"{{}_{1}2}\sum"),
    ] {
        let (out, diagnostics) = convert_with_config_and_diagnostics(
            input,
            Format::LaTeX,
            Format::LaTeX,
            &Config::default(),
        )
        .unwrap();
        assert_eq!(out, latex, "{input}");
        assert!(!out.contains(r"\\"), "{input}");
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains(r"line break in \sideset")),
            "{input}: {diagnostics:?}"
        );
        assert_eq!(stable_latex(input, Format::LaTeX), latex);
    }
    // A table's row separator in the group is no line break.
    assert_eq!(
        stable_latex(
            r"\sideset{\begin{matrix}a\\b\end{matrix}}{}\sum",
            Format::LaTeX
        ),
        r"\begin{matrix} a \\ b \end{matrix}\sum"
    );
    // `\cr` is misplaced there (TeX: "Misplaced \cr"): Strict mode rejects
    // it; Lenient drops it with the warning.
    let input = r"\sideset{_1 \cr 2}{}\sum";
    let error = convert_with(input, Format::LaTeX, Format::LaTeX, &Config::default())
        .expect_err(input)
        .to_string();
    assert!(error.contains(r"\cr in \sideset"), "{error}");
    let (out, messages) = written_with_messages(input, Format::LaTeX, &lenient());
    assert_eq!(out, r"{{}_{1}2}\sum");
    assert!(
        messages
            .iter()
            .any(|m| m.contains(r"line break in \sideset")),
        "{messages:?}"
    );
    // In a table cell `\\` would reach the alignment from inside the box:
    // pdfLaTeX and XeLaTeX stop ("Missing } inserted"). Strict mode rejects
    // it; Lenient drops it with the warning. `\newline` they draw as
    // nothing there too.
    for env in ["matrix", "aligned", "cases", "gathered"] {
        for group in [r"_1 \\ 2", r"_{a\\b}", r"\frac{a\\b}{x}"] {
            let input = format!(r"\begin{{{env}}}\sideset{{{group}}}{{}}\sum\end{{{env}}}");
            let error = convert_with(&input, Format::LaTeX, Format::LaTeX, &Config::default())
                .expect_err(&input)
                .to_string();
            assert!(
                error.contains(r"line break in \sideset"),
                "{input}: {error}"
            );
            let (out, diagnostics) = convert_with_config_and_diagnostics(
                &input,
                Format::LaTeX,
                Format::LaTeX,
                &lenient(),
            )
            .unwrap();
            assert!(!out.contains(r"\\"), "{input}: {out}");
            assert!(
                diagnostics
                    .iter()
                    .any(|d| d.message.contains(r"line break in \sideset")),
                "{input}: {diagnostics:?}"
            );
        }
        let input = format!(r"\begin{{{env}}}\sideset{{_1 \newline 2}}{{}}\sum\end{{{env}}}");
        let (out, messages) = written_with_messages(&input, Format::LaTeX, &Config::default());
        assert!(out.contains(r"{{}_{1}2}\sum"), "{input}: {out}");
        assert!(
            messages
                .iter()
                .any(|m| m.contains(r"line break in \sideset")),
            "{input}: {messages:?}"
        );
    }
}

// A `\color` switch or a line break is no script argument (KaTeX: "Got
// function … with no arguments as superscript"): an error when strict; when
// lenient, a warning, the color on the one argument after it, and the line
// break left in the list.
#[test]
fn switch_or_line_break_is_no_script_argument() {
    for input in [
        r"x^\color{red}a b",
        r"x_\color{red}",
        r"x^\\",
        r"x^\newline y",
        r"x^\cr",
    ] {
        let error = convert_with(input, Format::LaTeX, Format::LaTeX, &Config::default())
            .expect_err(input)
            .to_string();
        assert!(error.contains("with no arguments as"), "{input}: {error}");
    }
    for (input, latex) in [
        (r"x^\color{red}a b", r"x^{\textcolor{red}{a}}b"),
        (r"x^\color{red}{ab}c", r"x^{\textcolor{red}{ab}}c"),
        (r"x^\\ y", r"x\\ y"),
        (
            r"\begin{matrix}x^\\ y\end{matrix}",
            r"\begin{matrix} x \\ y \end{matrix}",
        ),
        (r"^\color{}\colorbox{~}{\bf{}}", ""),
        (
            r"x^\color{red}\color{blue}a b",
            r"x^{\textcolor{red}{\textcolor{blue}{a}}}b",
        ),
    ] {
        let (out, diagnostics) =
            convert_with_config_and_diagnostics(input, Format::LaTeX, Format::LaTeX, &lenient())
                .unwrap();
        assert_eq!(out, latex, "{input}");
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("with no arguments as")),
            "{input}: {diagnostics:?}"
        );
        let again = convert_with(&out, Format::LaTeX, Format::LaTeX, &lenient()).unwrap();
        assert_eq!(again, out, "{input}");
    }
    // Braced, both are fine.
    assert_eq!(
        stable_latex(r"x^{\color{red}a}b", Format::LaTeX),
        r"x^{\textcolor{red}{a}}b"
    );
    // A chain of switches is read without recursion: thousands of them stop
    // at a limit, with an error, and never overflow the stack. Run on a
    // small stack so a recursive reader fails here.
    let chain = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(|| {
            let input = format!("x^{}a", r"\color{red}".repeat(20_000));
            let strict = convert_with(&input, Format::LaTeX, Format::LaTeX, &Config::default());
            assert!(strict.is_err());
            let lenient = convert_with(&input, Format::LaTeX, Format::LaTeX, &lenient());
            lenient.map(|out| out.len())
        })
        .unwrap()
        .join()
        .expect("the chain overflowed the stack");
    if let Ok(len) = chain {
        assert!(len > 0);
    }
}

// A bare combining mark draws over whatever is written before it, which is
// not its base there. `\not`'s solidus follows the atom it draws over in the
// tree, as a combining character does: `\not x` reads as x and the solidus
// after it, written back as `\not{x}`, `\not\relax` before a symbol (`\not=`
// would be `≠`). KaTeX 0.16.47 and pdfLaTeX put the slash on x for each
// spelling below; neither has `\centernot`, which is never written. Any other
// mark is written as its code, in an atom of its class.
/// Read `input` leniently, write it, and return the output and the messages.
fn written_with_messages(input: &str, from: Format, config: &Config) -> (String, Vec<String>) {
    let (out, diagnostics) =
        convert_with_config_and_diagnostics(input, from, Format::LaTeX, config).unwrap();
    (out, diagnostics.into_iter().map(|d| d.message).collect())
}

// TeX's `\not x` slashes x: the solidus follows its operand in the tree, as a
// combining character does, and is written `\not` before it.
#[test]
fn negation_follows_its_operand() {
    for (input, latex) in [
        (r"\not x", r"\not{x}"),
        (r"a\not x", r"a\not{x}"),
        (r"\not\relax x", r"\not{x}"),
        (r"\not{ab}", r"\not{a}b"),
        (r"\not x^2 y", r"\not{x^{2}}y"),
        (r"\not\relax=", r"\not\relax="),
        (r"\not\mid x", r"\not\relax\mid x"),
        (r"\not=", r"\neq"),
        (r"\centernot x", r"\not{x}"),
        (r"\centernot{x}y", r"\not{x}y"),
        (r"a\centernot{\frac ab}", r"a\not{\frac{a}{b}}"),
        (r"\centernot\intop", r"{\not{\int}}"),
        (r"\operatorname{x\not y}", r"\operatorname{x\not{y}}"),
        // TeX slashes a number's first digit; a solidus over a number's last
        // digit is written over that digit, and the reader joins the rest.
        (r"\not{12}", r"\not{1}2"),
        (r"\not 12", r"\not{1}2"),
        (r"12\not{3}", r"12\not{3}"),
        (r"1.5\not{3}", r"1.5\not{3}"),
        (r"a=\not x", r"a= \not{x}"),
        // Both solidi of `\not\not` are the operand's.
        (r"a\not\not x", r"a\not\not{x}"),
        (r"\not\not=", r"\not\relax\neq"),
        (r"\not\not{12}", r"\not\not{1}2"),
        // On the atom that takes the scripts before it.
        (r"{}^n\not x", r"{{}^{n}\not{x}}"),
        (r"\sideset{^n \not x}{}\sum", r"{{}^{n}\not{x}}\sum"),
        // In a table cell and a fence too.
        (
            r"\begin{matrix}x\not y\end{matrix}",
            r"\begin{matrix} x\not{y} \end{matrix}",
        ),
        (
            r"\begin{aligned}x\not y&=1\end{aligned}",
            r"\begin{aligned} x\not{y} & = 1 \end{aligned}",
        ),
        (
            r"\begin{array}{c}{x}_t\not\relax!e\end{array}",
            r"\begin{array}{c} x_t\not\relax!e \end{array}",
        ),
        (r"\left(x\not y\right)", r"\left( x\not{y} \right)"),
        (r"\left(\not\int\right)", r"\left( {\not{\int}} \right)"),
        // A large operator with no body stays one.
        (r"\not\idotsint", r"{\not{\int}}\cdots\int"),
        (r"\not{\bigsqcup\nolimits}x", r"{\not{\bigsqcup\nolimits}}x"),
        // With no atom after it, the solidus is a relation of its own, over
        // nothing, never the atom before it.
        (r"a\not{}x", r"a\not{} x"),
        (r"a\not\,x", r"a\not{}\,x"),
        (r"\not{}^2", r"\not{}{}^{2}"),
        (r"{\not}", r"\not{}"),
        (r"\mathrel{\not}", r"\mathrel{\not{}}"),
        // A solidus written as itself is the text of the letter or number
        // before it, as before.
        ("x\u{338}y", "x\u{338}y"),
        ("12\u{338}", "12\u{338}"),
    ] {
        let out = stable_latex(input, Format::LaTeX);
        assert_eq!(out, latex, "{input}");
        assert!(!out.contains("centernot"), "{input}: {out}");
        // The same tree on the second read.
        let mathml = |latex: &str| {
            convert_with(latex, Format::LaTeX, Format::MathML, &Config::default()).unwrap()
        };
        assert_eq!(mathml(input), mathml(&out), "{input}");
    }
    for (input, latex) in [
        // A solidus written as itself after the scripts before a letter, or
        // after an operator's body, is still the letter's.
        ("_dP\u{338}t", "{{}_{d}P}\u{338}t"),
        ("\\int x\u{338}", "\\int {x\u{338}}"),
        // A negated body is braced, or `\not` would be the body.
        (r"\not\idotsint\not x", r"{\not{\int}}\cdots\int {\not{x}}"),
        // After an empty atom, as before (`\mathord{}` reads back as one).
        ("c\u{2063}\u{338}a", "c\\mathord{}\u{338}a"),
        (r"\not\mathord{}a", "\\mathord{}\u{338}a"),
        // The base of scripts after it, past a line break as without one.
        ("x\n\u{338}\n^2", "x{\u{338}}^{2}"),
        // A letter symbol is negated as the letter it is written as.
        (r"\not\textordmasculine2", "\\not{\u{ba}}2"),
        // First in an undefined command's group, it is the escaped brace's.
        (
            "\\foo{\u{338}a}",
            r"\mathord{\text{\textbackslash{}foo}\not\relax\{a\}}",
        ),
    ] {
        assert_eq!(stable_latex(input, Format::LaTeX), latex, "{input}");
    }
    // A `\not` that ends its list has nothing to draw over: it stays where it
    // is, reported.
    for (input, latex) in [
        (r"x\not", r"x\not{}"),
        (r"\left(a\not\right)", r"\left( a\not{} \right)"),
        (
            r"\begin{matrix}a\not\end{matrix}",
            r"\begin{matrix} a\not{} \end{matrix}",
        ),
    ] {
        let (out, messages) = written_with_messages(input, Format::LaTeX, &lenient());
        assert_eq!(out, latex, "{input}");
        assert!(
            messages
                .iter()
                .any(|m| m.contains(r"\not with nothing after it")),
            "{input}: {messages:?}"
        );
        assert_eq!(stable_latex(input, Format::LaTeX), latex);
    }
    // No `\not` draws over the middle of several atoms: `\centernot` over
    // them is reported, its solidus on the last one.
    for (input, latex) in [
        (r"\centernot{xyz}", r"xy\not{z}"),
        (r"\centernot\idotsint", "\\idotsint \u{338}"),
    ] {
        let (out, messages) = written_with_messages(input, Format::LaTeX, &lenient());
        assert_eq!(out, latex, "{input}");
        assert!(
            messages.iter().any(|m| m.contains(r"\centernot over more")),
            "{input}: {messages:?}"
        );
        assert_eq!(stable_latex(input, Format::LaTeX), latex);
    }
    // From MathML: a solidus after an atom is that atom's `\not`; one in a
    // leaf's text stays there, as it was.
    for (mathml, latex) in [
        (
            "<math><mi>a</mi><mo>&#x338;</mo><mi>b</mi></math>",
            r"\not{a}b",
        ),
        // A leaf that is only the solidus too: as itself it would read back
        // as `\not`'s.
        ("<math><mo>=</mo><mn>&#x338;</mn></math>", r"\not\relax="),
        ("<math><mi>a</mi><mi>&#x338;</mi></math>", r"\not{a}"),
        (
            "<math><mi>x</mi><mo>+</mo><mi>&#x338;</mi><mi>y</mi></math>",
            r"x\not\relax+ y",
        ),
        (
            "<math><mo data-mjx-texclass=\"REL\">&#x338;</mo></math>",
            r"\not{}",
        ),
        ("<math><mi>x&#x338;</mi></math>", "x\u{338}"),
        ("<math><mn>12&#x338;</mn></math>", "12\u{338}"),
        ("<math><mi>&#x6587;&#x338;</mi></math>", "\u{6587}\u{338}"),
        ("<math><mi>q&#x30B;&#x338;</mi></math>", "q\u{30B}\u{338}"),
    ] {
        assert_eq!(stable_latex(mathml, Format::MathML), latex, "{mathml}");
    }
}

// Any other combining mark is written as before, as itself; where nothing is
// before it to draw over, that is reported.
#[test]
fn bare_combining_marks_are_reported() {
    for (mathml, latex, mark) in [
        ("<math><mo>&#x3099;</mo></math>", "\u{3099}", "U+3099"),
        (
            "<math><mover accent=\"true\"><mi>x</mi><mo>&#x5B0;</mo></mover></math>",
            "\\overset{\u{5B0}}{x}",
            "U+05B0",
        ),
    ] {
        assert_eq!(stable_latex(mathml, Format::MathML), latex, "{mathml}");
        let (_, messages) = written_with_messages(mathml, Format::MathML, &Config::default());
        assert!(
            messages.iter().any(|m| m.contains(mark)),
            "{mathml}: {messages:?}"
        );
    }
    // On a character, it draws over that one: nothing to report.
    let (out, messages) = written_with_messages(
        "<math><mi>x</mi><mo>&#x30B;</mo></math>",
        Format::MathML,
        &Config::default(),
    );
    assert_eq!(out, "x\u{30B}");
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn pdflatex_profile_reports_a_wide_character_code() {
    let config = Config::default().with_latex_profile(mathema::LatexProfile::PdfLaTeX);
    let (latex, messages) = written_with_messages(r"\overset{\char779}{x}", Format::LaTeX, &config);
    assert_eq!(latex, r"\overset{\char779 }{x}");
    assert!(
        messages.iter().any(|m| m.contains(r"\char779")),
        "{messages:?}"
    );
    let (_, messages) = written_with_messages(r"\char`\%x", Format::LaTeX, &config);
    assert!(messages.is_empty(), "{messages:?}");
}
