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
        // Another mark follows the empty atom.
        ("<math><mo/><mo>&#x5B0;</mo></math>", "\\mathclose{}\u{5B0}"),
    ] {
        let out = convert_with(mathml, Format::MathML, Format::LaTeX, &Config::default()).unwrap();
        assert_eq!(out, latex, "{mathml}");
        // The output fits a limit of its own length, and not one byte less.
        let at = |bytes| {
            convert_with(
                mathml,
                Format::MathML,
                Format::LaTeX,
                &Config::default().with_max_output_bytes(Some(bytes)),
            )
        };
        assert_eq!(at(latex.len()).unwrap(), latex, "{mathml}");
        assert!(at(latex.len() - 1).is_err(), "{mathml}");
    }
    // An empty atom that is no `?` does not fit in less than its spelling.
    let mathml = "<math><mo/></math>";
    for bytes in 0..12 {
        let config = Config::default().with_max_output_bytes(Some(bytes));
        assert!(convert_with(mathml, Format::MathML, Format::LaTeX, &config).is_err());
    }
    let config = Config::default().with_max_output_bytes(Some(12));
    assert_eq!(
        convert_with(mathml, Format::MathML, Format::LaTeX, &config).unwrap(),
        r"\mathclose{}"
    );
}

// A large operator is no `\genfrac` delimiter (TeX inserts the null one,
// KaTeX drops it): it must not be kept on the first read only to be lost on
// the second.
#[test]
fn genfrac_large_operator_is_no_delimiter() {
    for (input, latex) in [
        (r"\genfrac\intop{}{}{}{a}{b}", r"\frac{a}{b}"),
        (r"\genfrac(\sum{}{}{a}{b}", r"\genfrac{(}{.}{}{}{a}{b}"),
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

// KaTeX's text symbols `\textbraceleft`, `\textbraceright` and
// `\textunderscore` keep their characters in text. Any other control word
// text runs do not decode is dropped without a report, as before, and an
// accent on one of these symbols reads as before.
#[test]
fn text_symbols_are_kept_in_text() {
    for (input, latex) in [
        (r"\text{a\textbraceleft b}", r"\text{a\{b}"),
        (r"\text{a\textbraceright b}", r"\text{a\}b}"),
        (r"\text{a\textunderscore b}", r"\text{a\_b}"),
        // KaTeX's `\ldots\,` (pdfLaTeX cannot spell it in text; defined in math
        // only) and `∥` (not allowed in text by strict KaTeX): as before.
        (r"\text{a\dotsx b}", r"\text{ab}"),
        (r"\text{a\textbardbl b}", r"\text{ab}"),
        (r"\text{a\textcircled{x} b}", r"\text{ax b}"),
        (r"\text{a\foo b}", r"\text{ab}"),
        (r"\text{A\normalfont B}", r"\text{AB}"),
        (r"\text{A\bfseries B\itshape C\rmfamily D}", r"\text{ABCD}"),
        (r"\text{A\strut B\ignorespaces C}", r"\text{ABC}"),
        (r"\text{a\kaBlue b}", r"\text{ab}"),
        (r"\text{\'{\textunderscore}}", r"\text{'}"),
        (r"\text{\'\textunderscore}", r"\text{'}"),
        (r"\text{a\' \textunderscore b}", r"\text{a' b}"),
        (r"\text{a\'{ \textunderscore} b}", "\\text{a \u{301} b}"),
        (r"\text{a\v \textunderscore b}", r"\text{ab}"),
        (r"\text{a\v{\textbraceleft}b}", r"\text{ab}"),
        (r"\text{\'{}\textunderscore}", r"\text{'\_}"),
        (r"\text{\'{a\textunderscore}}", r"\text{á}"),
        (r"\text{\'{\c{}\textunderscore}}", r"\text{'}"),
        (r"\text{\'{\c{}{\textbraceleft}}}", r"\text{'}"),
        (
            r"\text{\'{\textbf{\textbraceleft}}}",
            r"\text{'}\textbf{\{}",
        ),
        (r"\text{\_\char769}", r"\text{\_\char769{}}"),
        (r"\text{\&\char768 x}", r"\text{\&\char768{}x}"),
        // A combining mark after one is written by its code: it would join
        // the control symbol.
        (r"\text{\textunderscore\char769}", r"\text{\_\char769{}}"),
        (r"\text{\textbraceleft\char769 x}", r"\text{\{\char769{}x}"),
        (r"\text{a\textunderscore é}", r"\text{a\_é}"),
        (
            r"\text{a\textunderscore\textunderscore\char769}",
            r"\text{a\_\_\char769{}}",
        ),
        (r"\text{\textunderscore\textbraceright}", r"\text{\_\}}"),
        (
            r"\text{\textunderscore}\text{\char769}",
            r"\text{\_\char769{}}",
        ),
        (
            r"\text{\textunderscore\text{\char769}}",
            r"\text{\_\char769{}}",
        ),
        (
            r"\textbf{\textunderscore}\textbf{\char769}",
            r"\textbf{\_\char769{}}",
        ),
        (
            r"\text{a\textunderscore}\text{\char769 b}",
            r"\text{a\_\char769{}b}",
        ),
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

// A combining mark after a control symbol in text (`\_`) would join it, so it
// is written by its code, wherever the text came from.
#[test]
fn combining_mark_after_a_text_control_symbol_is_a_code() {
    let symbols = [
        r"\_",
        r"\{",
        r"\}",
        r"\&",
        r"\%",
        r"\#",
        r"\$",
        r"\textunderscore",
        r"\textbraceleft",
        r"\textbraceright",
        r"\textbackslash",
        r"\textasciitilde",
        r"\textasciicircum",
    ];
    let marks = [0x300, 0x301, 0x20D7, 0xFE20, 0x1AB0, 0x1DC0];
    let forms: [fn(&str, &str) -> String; 7] = [
        |s, m| format!(r"\text{{{s}{m}}}"),
        |s, m| format!(r"\text{{{s}}}\text{{{m}}}"),
        |s, m| format!(r"\text{{{s}\text{{{m}}}}}"),
        |s, m| format!(r"\textbf{{{s}}}\textbf{{{m}}}"),
        |s, m| format!(r"\mbox{{{s}}}\mbox{{{m}}}"),
        |s, m| format!(r"\text{{{s}{{}}{m}}}"),
        |s, m| format!(r"\text{{{s}\relax{m}}}"),
    ];
    for symbol in symbols {
        for mark in marks {
            let literal = char::from_u32(mark).unwrap().to_string();
            for spelled in [format!(r"\char{mark}"), format!(r"{{{literal}}}")] {
                for form in forms {
                    let input = form(symbol, &spelled);
                    let out =
                        convert_with(&input, Format::LaTeX, Format::LaTeX, &Config::default())
                            .unwrap_or_else(|error| panic!("{input}: {error}"));
                    if (0x300..=0x36F).contains(&mark) {
                        assert!(!out.contains(&literal), "{input}: {out}");
                    }
                    let again =
                        convert_with(&out, Format::LaTeX, Format::LaTeX, &Config::default())
                            .unwrap_or_else(|error| panic!("{input}: {out}: {error}"));
                    assert_eq!(again, out, "{input}");
                }
            }
        }
    }
}

// amsmath sets a `\sideset` group in a box, where `\\` has no line to end:
// TeX draws nothing for it, and stops at it in a table cell. Outside a cell
// the break is read as before, with a warning; Strict mode rejects what TeX
// stops at.
#[test]
fn sideset_line_break_is_reported() {
    for (input, latex) in [
        (r"\sideset{_1 \\ 2}{}\sum", r"{{}_{1}\\ 2\sum}"),
        (r"\sideset{\\}{}\sum", r"{\\ \sum}"),
        (r"\sideset{_1 \\[2pt] 2}{}\sum", r"{{}_{1}\\ 2\sum}"),
        (r"\sideset{_1 \newline 2}{}\sum", r"{{}_{1}\\ 2\sum}"),
    ] {
        let (out, messages) = written_with_messages(input, Format::LaTeX, &Config::default());
        assert_eq!(out, latex, "{input}");
        assert!(
            messages
                .iter()
                .any(|m| m.contains(r"line break in \sideset")),
            "{input}: {messages:?}"
        );
    }
    // A table's row separator in the group is no line break.
    let (_, messages) = written_with_messages(
        r"\sideset{\begin{matrix}a\\b\end{matrix}}{}\sum",
        Format::LaTeX,
        &Config::default(),
    );
    assert!(messages.is_empty(), "{messages:?}");
    // `\cr` is misplaced there (TeX: "Misplaced \cr"): Strict mode rejects
    // it; Lenient reads it as before, with the warning.
    let input = r"\sideset{_1 \cr 2}{}\sum";
    let error = convert_with(input, Format::LaTeX, Format::LaTeX, &Config::default())
        .expect_err(input)
        .to_string();
    assert!(error.contains(r"\cr in \sideset"), "{error}");
    let (out, messages) = written_with_messages(input, Format::LaTeX, &lenient());
    assert_eq!(out, r"{{}_{1}\\ 2\sum}");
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
    // it; Lenient warns.
    for env in ["matrix", "aligned", "cases", "gathered"] {
        for group in [r"_1 \\ 2", r"_{a\\b}", r"\frac{a\\b}{x}"] {
            let input = format!(r"\begin{{{env}}}\sideset{{{group}}}{{}}\sum\end{{{env}}}");
            let error = convert_with(&input, Format::LaTeX, Format::LaTeX, &Config::default())
                .expect_err(&input)
                .to_string();
            assert!(
                error.contains(r"line break in a table cell and a \sideset group"),
                "{input}: {error}"
            );
            let (_, messages) = written_with_messages(&input, Format::LaTeX, &lenient());
            assert!(
                messages
                    .iter()
                    .any(|m| m.contains(r"line break in \sideset")),
                "{input}: {messages:?}"
            );
        }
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
        (r"^\color{}\colorbox{~}{\bf{}}", r"{}^{\mathbf{{}}}"),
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

/// `{}` is an empty ordinary atom, as in TeX: `x={}` has the relation's
/// space after it and `{}+x` makes the `+` binary. `\relax` adds nothing.
/// Every format but MTEF keeps the atom: MathML as an ORD `mrow`, OMML as an
/// empty box and UnicodeMath as U+200B.
#[test]
fn an_empty_group_is_an_ordinary_atom_on_every_route() {
    for (input, latex) in [
        ("x={}", "x= {}"),
        ("{}+x", "{}+ x"),
        (r"\cdots{}\ldots", r"\cdots{}\ldots"),
        ("a{}b", "a{}b"),
        (r"\sin{}x", r"\sin{}x"),
        (r"x=\relax", "x="),
        (r"x=\relax{}", "x= {}"),
        // A script on `{}` is on the empty base, as before.
        ("{}_1x", "{{}_{1}x}"),
        ("x{}^2", "x{}^{2}"),
    ] {
        assert_eq!(stable_latex(input, Format::LaTeX), latex, "{input}");
        for via in [Format::MathML, Format::Omml, Format::UnicodeMath] {
            let there = convert_with(input, Format::LaTeX, via, &Config::default()).unwrap();
            assert_eq!(stable_latex(&there, via), latex, "{input} via {via:?}");
        }
    }
    // A large operator's empty body is no atom.
    assert_eq!(stable_latex(r"\sum{}x", Format::LaTeX), r"\sum{}x");
    let mathml = convert_with("x={}", Format::LaTeX, Format::MathML, &Config::default()).unwrap();
    assert!(
        mathml.contains(r#"<mo>=</mo><mrow data-mjx-texclass="ORD"></mrow>"#),
        "{mathml}"
    );
    // An empty `mrow` without a class is a group, which adds nothing.
    assert_eq!(
        stable_latex("<math><mi>x</mi><mo>=</mo><mrow/></math>", Format::MathML),
        "x="
    );
}

/// `\int` is `\intop\nolimits`: `\intop` (and `\int\displaylimits`) sets the
/// limits above and below in display style and beside the sign otherwise.
/// MathML keeps that as a movable `munderover`, the form MathJax gives
/// `\intop`. OMML and MTEF limits do not move, so they are placed as the
/// style of the equation places them.
#[test]
fn bare_integral_limits_move_with_the_style() {
    let config = Config::default();
    for (input, latex) in [
        (r"\intop_a^b x", r"\intop_a^bx"),
        (r"\int\displaylimits_0^1 f", r"\intop_{0}^{1}f"),
        // KaTeX and MathJax lack `\ointop` and `\displaylimits`.
        (r"\ointop_C f", r"\mathop{\oint}_Cf"),
        (r"\iint\displaylimits_D f", r"\mathop{\iint}_Df"),
    ] {
        assert_eq!(stable_latex(input, Format::LaTeX), latex, "{input}");
        // Through MathML and back.
        let mathml = convert_with(input, Format::LaTeX, Format::MathML, &config).unwrap();
        assert!(
            mathml.contains(r#"<mo movablelimits="true">"#)
                || mathml.contains(r#"data-mathema-limits="movable""#),
            "{input}: {mathml}"
        );
        assert_eq!(
            stable_latex(&mathml, Format::MathML),
            latex,
            "{input} via MathML"
        );
    }
    // MathML's movable contour and double integrals, and pdfLaTeX's exact
    // spellings of them.
    let pdflatex = Config::default().with_latex_profile(mathema::LatexProfile::PdfLaTeX);
    for (sign, latex, exact) in [
        ("∮", r"\mathop{\oint}_a^bx", r"\ointop_a^bx"),
        ("∬", r"\mathop{\iint}_a^bx", r"\iint\displaylimits_a^bx"),
    ] {
        let mathml = format!(
            r#"<math><munderover><mo movablelimits="true">{sign}</mo><mi>a</mi><mi>b</mi></munderover><mi>x</mi></math>"#
        );
        assert_eq!(stable_latex(&mathml, Format::MathML), latex, "{sign}");
        let written = convert_with(&mathml, Format::MathML, Format::LaTeX, &pdflatex).unwrap();
        assert_eq!(written, exact, "{sign}");
        assert_eq!(
            convert_with(&written, Format::LaTeX, Format::LaTeX, &pdflatex).unwrap(),
            exact,
            "{sign}"
        );
    }
    // MathJax's MathML for `\intop_a^b x`.
    let mathjax = r#"<math><munderover><mo movablelimits="true">∫</mo><mi>a</mi><mi>b</mi></munderover><mi>x</mi></math>"#;
    assert_eq!(stable_latex(mathjax, Format::MathML), r"\intop_a^bx");
    let msubsup = r#"<math><msubsup><mo>∫</mo><mi>a</mi><mi>b</mi></msubsup><mi>x</mi></math>"#;
    assert_eq!(
        stable_latex(msubsup, Format::MathML),
        r"\int\nolimits_a^b x"
    );

    for (input, place, latex) in [
        (r"\intop_a^b x", "undOvr", r"\int\limits_a^b{}x"),
        (r"\textstyle\intop_a^b x", "subSup", r"\int\nolimits_a^b{}x"),
    ] {
        let (omml, diagnostics) =
            convert_with_config_and_diagnostics(input, Format::LaTeX, Format::Omml, &config)
                .unwrap();
        assert!(
            omml.contains(&format!(r#"<m:chr m:val="∫"/><m:limLoc m:val="{place}"/>"#)),
            "{input}: {omml}"
        );
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("OMML n-ary limits do not move")),
            "{input}: {diagnostics:?}"
        );
        assert_eq!(stable_latex(&omml, Format::Omml), latex, "{input} via OMML");
    }
    let mtef = mathema::from_latex(r"\intop_a^b x")
        .unwrap()
        .to_mtef_bytes(&mathema::MtefWriteOptions::default())
        .unwrap();
    let back = mathema::from_mtef_bytes(&mtef).unwrap().to_latex().unwrap();
    assert_eq!(back, r"\int\limits_a^b x");
}

/// mathtools' `\overbracket[rule thickness][bracket height]{x}` and
/// `\underbracket`: the optional arguments are read, not set as text, and
/// dropped with a diagnostic, as the bracket is drawn at its default size.
#[test]
fn bracket_optional_arguments_are_dropped() {
    for (input, latex) in [
        (r"\overbracket[1pt]{x}", r"\overbracket{x}"),
        (r"\overbracket[1pt][3pt]{x+y}^n", r"\overbracket{x+ y}^n"),
        (
            r"\underbracket[0.5pt] [4pt]{abc}_n",
            r"\underbracket{abc}_n",
        ),
    ] {
        let (out, messages) = written_with_messages(input, Format::LaTeX, &Config::default());
        assert_eq!(out, latex, "{input}");
        assert!(
            messages
                .iter()
                .any(|m| m.contains("optional arguments") && m.contains("dropped")),
            "{input}: {messages:?}"
        );
        assert_eq!(stable_latex(input, Format::LaTeX), latex, "{input}");
        let mathml =
            convert_with(input, Format::LaTeX, Format::MathML, &Config::default()).unwrap();
        assert!(
            !mathml.contains("1pt") && !mathml.contains('['),
            "{input}: {mathml}"
        );
        assert_eq!(
            stable_latex(&mathml, Format::MathML),
            latex,
            "{input} via MathML"
        );
    }
    // Lenient reading recovers from an unclosed bracket.
    assert!(
        convert_with(
            r"\overbracket[1pt{x}",
            Format::LaTeX,
            Format::LaTeX,
            &Config::default()
        )
        .is_err()
    );
    assert!(
        convert_with(
            r"\overbracket[1pt{x}",
            Format::LaTeX,
            Format::LaTeX,
            &lenient()
        )
        .is_ok()
    );
}
