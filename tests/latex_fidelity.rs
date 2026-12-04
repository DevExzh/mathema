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

/// Read `input`, write it, and return the output and the messages.
fn written_with_messages(input: &str, from: Format, config: &Config) -> (String, Vec<String>) {
    let (out, diagnostics) =
        convert_with_config_and_diagnostics(input, from, Format::LaTeX, config).unwrap();
    (out, diagnostics.into_iter().map(|d| d.message).collect())
}

// An empty operator draws nothing: it is written as its old stand-in `?`
// would be, a closing atom in TeX, but empty (`\mathclose{}`), everywhere, so its
// place and spacing stay and no two tokens around it join.
#[test]
fn empty_symbol_writes_no_placeholder_glyph() {
    for (mathml, latex) in [
        ("<math><mi>a</mi><mo/><mi>b</mi></math>", r"a\mathclose{}b"),
        ("<math><mo/></math>", r"\mathclose{}"),
        (
            "<math><msup><mo/><mn>2</mn></msup></math>",
            r"{\mathclose{}}^{2}",
        ),
        (
            "<math><msup><mrow><mo/><mo/></mrow><mi>i</mi></msup></math>",
            r"{\mathclose{}\mathclose{}}^i",
        ),
        (
            "<math><mn>1</mn><msup><mrow><mo/><mn>2</mn></mrow><mi>i</mi></msup></math>",
            r"1{\mathclose{}2}^i",
        ),
        (
            "<math><msup><mrow><mo/><mo>=</mo></mrow><mi>i</mi></msup></math>",
            r"{\mathclose{}=}^i",
        ),
        (
            "<math><mn>1</mn><msub><mo/><mi>i</mi></msub><mn>1</mn></math>",
            r"1{\mathclose{}}_i1",
        ),
        ("<math><mn>1</mn><mo/><mn>2</mn></math>", r"1\mathclose{}2"),
        (
            "<math><mn>.5</mn><mo></mo><mo/><mn>5.0</mn></math>",
            r".5\mathclose{}\mathclose{}5.0",
        ),
        ("<math><mn>1</mn><mo/><mi>2</mi></math>", r"1\mathclose{}2"),
        ("<math><mn>1</mn><mo/></math>", r"1\mathclose{}"),
        (
            "<math><mover><mi>x</mi><mo/></mover></math>",
            r"\overset{\mathclose{}}{x}",
        ),
        (
            "<math><mi>sin</mi><mo/><mi>x</mi></math>",
            r"\sin \mathclose{}x",
        ),
        ("<math><mo>(</mo><mo/><mo>)</mo></math>", r"(\mathclose{})"),
        (
            "<math><mfenced separators=\"\"><mn>1</mn><mo/><mi>2</mi></mfenced></math>",
            r"\left( 1\mathclose{}2 \right)",
        ),
        (
            "<math><mo>sin</mo><mo/><mo>,</mo></math>",
            r"\sin \mathclose{},",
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
        // The tokens with digits stay apart: as many as before.
        let numbers = |text: &str, from| {
            let mathml = convert_with(text, from, Format::MathML, &Config::default()).unwrap();
            mathml
                .split('<')
                .filter(|tag| {
                    tag.split_once('>').is_some_and(|(_, text)| {
                        !tag.starts_with('/') && text.contains(|ch: char| ch.is_ascii_digit())
                    })
                })
                .count()
        };
        assert_eq!(
            numbers(&out, Format::LaTeX),
            numbers(mathml, Format::MathML),
            "{mathml}"
        );
    }
}

// Before a combining mark the empty operator stays a `?`: after `}` the
// mark would make one token with the brace, which KaTeX cannot close.
#[test]
fn empty_symbol_before_a_combining_mark_is_a_question_mark() {
    for (mathml, latex) in [
        ("<math><mo/><mo>&#x301;</mo></math>", "?\u{301}"),
        ("<math><mo/><mi>&#x301;</mi></math>", "?\u{301}"),
        ("<math><mo/><mn>&#x301;</mn></math>", "?\u{301}"),
        (
            "<math><mo/><mo>&#x20D7;</mo><mi>x</mi></math>",
            "?\u{20D7}x",
        ),
        (
            "<math><mo/><mtext>&#x301;</mtext></math>",
            "\\mathclose{}\\text{\\char769{}}",
        ),
    ] {
        let out = convert_with(mathml, Format::MathML, Format::LaTeX, &Config::default()).unwrap();
        assert_eq!(out, latex, "{mathml}");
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

// KaTeX's text symbols `\textbraceleft`, `\textbraceright`,
// `\textunderscore` and `\textbardbl` keep their characters in text. Any
// other control word text runs do not decode is dropped without a report, as
// before, and an accent on one of these symbols reads as before.
#[test]
fn text_symbols_are_kept_in_text() {
    for (input, latex) in [
        (r"\text{a\textbraceleft b}", r"\text{a\{b}"),
        (r"\text{a\textbraceright b}", r"\text{a\}b}"),
        (r"\text{a\textunderscore b}", r"\text{a\_b}"),
        (r"\text{a\textbardbl b}", "\\text{a\u{2016}b}"),
        // KaTeX's `\ldots\,`, which pdfLaTeX cannot spell in text: as before.
        (r"\text{a\dotsx b}", r"\text{ab}"),
        (r"\text{a\textcircled{x} b}", r"\text{ax b}"),
        (r"\text{a\foo b}", r"\text{ab}"),
        (r"\text{A\normalfont B}", r"\text{AB}"),
        (r"\text{A\bfseries B\itshape C\rmfamily D}", r"\text{ABCD}"),
        (r"\text{A\strut B\ignorespaces C}", r"\text{ABC}"),
        (r"\text{a\kaBlue b}", r"\text{ab}"),
        (r"\text{\'{\textunderscore}}", r"\text{'}"),
        (r"\text{\'\textunderscore}", r"\text{'}"),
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
    // A user macro in text is dropped with no report in every mode, its
    // argument kept as text.
    let keep = Config::default().with_undefined_commands(mathema::UndefinedCommands::Keep);
    let out = convert_with(r"\text{\foo{x}}", Format::LaTeX, Format::LaTeX, &keep).unwrap();
    assert_eq!(out, r"\text{x}");
}

// A font or color switch stays in force after a line break in its list, as
// in KaTeX, the break inside its group; a table row separator still ends it
// with the cell.
#[test]
fn style_switches_apply_to_every_line() {
    for (input, latex, mathml) in [
        (
            r"{\bf a \\ b}",
            r"\mathbf{a\\ b}",
            r#"<mstyle mathvariant="bold"><mi>a</mi><mspace linebreak="newline"/><mi>b</mi></mstyle>"#,
        ),
        (
            r"\begin{matrix}{\color{red} a \\ b}\end{matrix}",
            r"\begin{matrix} \textcolor{red}{a\\ b} \end{matrix}",
            r#"<mstyle mathcolor="red"><mrow><mi>a</mi><mspace linebreak="newline"/><mi>b</mi></mrow></mstyle>"#,
        ),
        (
            r"x\color{red} a \\ b \over c",
            r"\frac{x\textcolor{red}{a\\ b}}{\textcolor{red}{c}}",
            r#"<mstyle mathcolor="red"><mi>c</mi></mstyle>"#,
        ),
        (
            r"\left(\bf a \\ b\right)",
            r"\left( \mathbf{a\\ b} \right)",
            r#"<mspace linebreak="newline"/><mi>b</mi></mstyle>"#,
        ),
        // The operator after the break keeps its binary spacing.
        (
            r"\color{red}a\newline +b",
            r"\textcolor{red}{a\\ + b}",
            r#"<mspace linebreak="newline"/><mo>+</mo><mi>b</mi></mrow></mstyle>"#,
        ),
        (
            r"{\bf a\\ +b}",
            r"\mathbf{a\\ + b}",
            r#"<mstyle mathvariant="bold"><mi>a</mi><mspace linebreak="newline"/><mo>+</mo><mi>b</mi></mstyle>"#,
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
    // Without normalization too.
    let read = mathema::from_latex(r"x\bf a\\ b").unwrap();
    assert_eq!(read.to_latex().unwrap(), r"x\mathbf{a\\ b}");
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
    // The reports cover the whole command, its backslash included.
    let error = convert_with(
        r"\sideset{\cr}{}\sum",
        Format::LaTeX,
        Format::LaTeX,
        &Config::default(),
    )
    .expect_err("cr");
    assert_eq!(error.span(), Some(mathema::error::Span::new(9, 12)));
    for (input, span) in [
        (r"\sideset{\\}{}\sum", (9, 11)),
        (r"\sideset{\newline}{}\sum", (9, 17)),
        (r"\sideset{\cr}{}\sum", (9, 12)),
    ] {
        let (_, diagnostics) =
            convert_with_config_and_diagnostics(input, Format::LaTeX, Format::LaTeX, &lenient())
                .unwrap();
        let spans: Vec<_> = diagnostics.iter().map(|d| d.span).collect();
        assert_eq!(
            spans,
            [Some(mathema::error::Span::new(span.0, span.1))],
            "{input}"
        );
    }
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

// `\not` and `\centernot` are read and written as before; whatever their
// spelling, it reads back the same.
#[test]
fn negations_read_back_the_same() {
    for input in [
        r"\not{12x}",
        r"\not{{xy}z}",
        r"\not{1.2x}",
        r"\int\not x",
        r"\sum\limits_i^n\not x",
        r"\not\mathord{}",
        r"a\not\not{}b",
        r"\not x'",
        r"\not{xy}_i",
        r"\centernot{123}",
        r"\centernot\idotsint",
        r"\q{\not\sin}",
        "12\u{338}{}\u{338}",
        r"\not\textordmasculine2",
    ] {
        stable_latex(input, Format::LaTeX);
    }
    stable_latex(
        "<math><mi>\u{3b1}\u{3b2}</mi><mo>\u{338}</mo></math>",
        Format::MathML,
    );
}
