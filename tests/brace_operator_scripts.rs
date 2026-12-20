//! Scripts beside a horizontal brace (`\overbrace{x}\nolimits_o`): the brace
//! is an operator whose scripts are limits, so the LaTeX writer keeps it an
//! operator with `\nolimits`, as the reader reads it, and not an ordinary
//! group (`{\overbrace{x}}_o`), which the reader reads as another tree.
//! KaTeX takes `\nolimits` only after an operator command, so the writer
//! puts the brace in `\mathop` (`\mathop{\overbrace{x}}\nolimits_o`), which
//! TeX sets as the same box and the reader reads as the same tree.

use mathema::ast::normalize::normalize_compact_expr;
use mathema::error::{Config, LatexProfile};
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::writer::Writer;
use mathema::writer::latex::LatexWriter;
use mathema::{Format, MathExpr, convert, convert_with};

/// Parse and normalize, as `fuzz_latex_roundtrip` does.
fn tree(input: &str) -> Option<MathExpr> {
    let config = Config::default();
    let mut read = LatexReader::parse_compact(input, &config).ok()?;
    normalize_compact_expr(&mut read.expr).ok()?;
    Some(read.expr.to_math_expr().unwrap())
}

/// Parse, normalize and write, as `fuzz_latex_roundtrip` does.
fn raw(input: &str) -> Option<String> {
    let config = Config::default();
    let mut read = LatexReader::parse_compact(input, &config).ok()?;
    normalize_compact_expr(&mut read.expr).ok()?;
    LatexWriter::write_compact(&read.expr, &config).ok()
}

fn assert_stable(input: &str) {
    let first = raw(input).unwrap_or_else(|| panic!("{input:?} is not read"));
    assert_eq!(raw(&first).as_ref(), Some(&first), "raw route: {input:?}");
    let converted = convert(input, Format::LaTeX, Format::LaTeX).unwrap();
    assert_eq!(
        convert(&converted, Format::LaTeX, Format::LaTeX).unwrap(),
        converted,
        "convert(): {input:?}"
    );
}

/// The fuzz input, minimized: a font switch's run holds a bracket with a
/// subscript beside it. The fuzz input reached that shape through a source
/// line break, which is now a space, so the subscript there is a limit.
#[test]
fn the_fuzz_repro_is_stable() {
    let input = "K\\bf\\overbracket*\n_o\\rm.";
    assert_stable(input);
    assert_eq!(raw(input), raw("K\\bf\\overbracket*_o\\rm."));
    let beside = "K\\bf\\overbracket*\\nolimits_o\\rm.";
    assert_stable(beside);
    assert_eq!(
        raw(beside).unwrap(),
        r"K{\mathbf{\mathop{\overbracket{*}}\nolimits_o}\mathrm{.}}"
    );
    assert_eq!(
        raw(r"K{\overbracket{*}\nolimits_o.}").unwrap(),
        r"K{\mathop{\overbracket{*}}\nolimits_o.}"
    );
}

#[test]
fn explicit_stacks_keep_their_group_without_repeating_it_in_latex() {
    let source = r"a\underset{o}{\overbrace{x}}b";
    assert_ne!(tree(source), tree(r"a\overbrace{x}_o b"));
    assert_eq!(raw(source).as_deref(), Some(source));
    let mathml = convert(source, Format::LaTeX, Format::MathML).unwrap();
    assert_eq!(
        convert(&mathml, Format::MathML, Format::LaTeX).unwrap(),
        source
    );
    for latex in [
        source,
        r"{}_a\overbrace{x}_o x",
        r"{\atop {\sum\underbrace{_1a}'}}",
        r"\underset{}\overbrace{_1a}_2",
    ] {
        assert_stable(latex);
    }
}

#[test]
fn a_labelled_brace_needs_only_one_group() {
    use mathema::writer::unicode_math::UnicodeMathWriter;
    for (stack, unicode) in [
        (r"\overset{n}{\underbrace{x}}", "〖⏟x〗┴n"),
        (r"\underset{n}{\underbrace{x}}", "〖⏟x〗┬n"),
        (r"\overset{n}{\overbrace{x}}", "〖⏞x〗┴n"),
        (r"\underset{n}{\overbrace{x}}", "〖⏞x〗┬n"),
    ] {
        let ordinary = format!(r"\mathord{{{stack}}}");
        assert_eq!(tree(stack), tree(&ordinary));
        for latex in [stack, &ordinary, &format!(r"\mathord{{{ordinary}}}")] {
            let parsed = mathema::from_latex(latex).unwrap();
            assert_eq!(parsed.to_omml().unwrap().matches("<m:box>").count(), 1);
            assert_eq!(
                parsed
                    .to_mathml()
                    .unwrap()
                    .matches("texclass=\"ORD\"")
                    .count(),
                1
            );
            assert_eq!(parsed.to_unicode_math().unwrap(), unicode);
            assert_eq!(
                UnicodeMathWriter::write(&parsed.expr(), &Config::default()).unwrap(),
                unicode
            );
            assert_stable(latex);
        }
        for latex in [
            format!(r"\mathop{{{stack}}}"),
            format!(r"\boxed{{{stack}}}"),
        ] {
            let parsed = mathema::from_latex(&latex).unwrap();
            assert!(parsed.to_omml().unwrap().matches("<m:box>").count() <= 1);
            assert!(!parsed.to_mathml().unwrap().contains("texclass=\"ORD\""));
            assert_stable(&latex);
        }
    }

    let latex = r"\mathord{\underset{}{\overbrace{{{}_{1}a}}}}_{2}";
    let parsed = mathema::from_latex(latex).unwrap();
    assert_eq!(parsed.to_omml().unwrap().matches("<m:box>").count(), 1);
    // The inner group binds the empty label to the brace, the outer the
    // subscript to the whole stack.
    assert_eq!(parsed.to_unicode_math().unwrap(), "〖〖⏞((_1)a)〗┬〖〗〗_2");
    assert_stable(latex);
}

#[test]
fn a_brace_with_side_scripts_is_written_as_an_operator() {
    for (input, written) in [
        (
            r"\overbrace{x}\nolimits_o",
            r"\mathop{\overbrace{x}}\nolimits_o",
        ),
        (
            r"\underbrace{x}\nolimits^o",
            r"\mathop{\underbrace{x}}\nolimits^o",
        ),
        (
            r"\overbracket{x}\nolimits_a^b",
            r"\mathop{\overbracket{x}}\nolimits_a^b",
        ),
        (
            r"\underbracket{x}\nolimits_a",
            r"\mathop{\underbracket{x}}\nolimits_a",
        ),
        // A group is an ordinary atom, and stays one.
        (r"{\overbrace{x}}_o", r"{\overbrace{x}}_o"),
        // Limits stay limits.
        (r"\overbrace{x}^n", r"\overbrace{x}^n"),
        (
            r"\mathop{\overbrace{x}}\limits_o",
            r"\mathop{\overbrace{x}}\limits_o",
        ),
    ] {
        assert_eq!(raw(input).unwrap(), written, "{input}");
    }
}

/// KaTeX rejects `\nolimits` after a brace ("Limit controls must follow a
/// math operator") and takes it after `\mathop`, which in pdfLaTeX makes a
/// box of the same width, height and depth: both profiles write that.
#[test]
fn both_profiles_write_the_katex_spelling() {
    for profile in [LatexProfile::KaTeX, LatexProfile::PdfLaTeX] {
        let config = Config::default().with_latex_profile(profile);
        for (input, written) in [
            (
                r"a\overbrace{x}\nolimits_o b",
                r"a\mathop{\overbrace{x}}\nolimits_ob",
            ),
            (
                r"a\underbracket{x}\nolimits^o_a b",
                r"a\mathop{\underbracket{x}}\nolimits_a^ob",
            ),
        ] {
            let latex = convert_with(input, Format::LaTeX, Format::LaTeX, &config).unwrap();
            assert_eq!(latex, written, "{profile:?}: {input}");
            assert_eq!(
                convert_with(&latex, Format::LaTeX, Format::LaTeX, &config).unwrap(),
                latex,
                "{profile:?}: {input}"
            );
        }
    }
}

/// `\nolimits` on a brace in `\mathop` is `\nolimits` on the brace: the
/// reader reads both as one tree, the brace with scripts beside it.
#[test]
fn a_brace_in_mathop_reads_as_the_brace() {
    for (bare, wrapped) in [
        (
            r"\overbrace{x}\nolimits_o",
            r"\mathop{\overbrace{x}}\nolimits_o",
        ),
        (
            r"\underbrace{x}\nolimits^o",
            r"\mathop{\underbrace{x}}\nolimits^o",
        ),
        (
            r"a\overbracket{x}\nolimits_a^b b",
            r"a\mathop{\overbracket{x}}\nolimits_a^b b",
        ),
        (
            r"\underbracket{x}\nolimits_a",
            r"\mathop{\underbracket{x}}\limits\nolimits_a",
        ),
        (
            r"{}_c\overbrace{x}\nolimits_o",
            r"{}_c\mathop{\overbrace{x}}\nolimits_o",
        ),
    ] {
        assert_eq!(tree(wrapped), tree(bare), "{wrapped}");
    }
    // With no script `\nolimits` places nothing: the class atom stays.
    assert_ne!(
        tree(r"\mathop{\overbrace{x}}\nolimits"),
        tree(r"\overbrace{x}")
    );
    // Other limit controls keep the class atom, whose scripts are its own.
    assert_ne!(
        tree(r"\mathop{\overbrace{x}}\limits_o"),
        tree(r"\overbrace{x}\limits_o")
    );
    assert_ne!(tree(r"\mathop{\overbrace{x}}_o"), tree(r"\overbrace{x}_o"));
}

/// With no script after `\nolimits` the brace stays in `\mathop`: TeX sets
/// `\mathop{\overbrace{x}}\nolimits` as the bare brace, but KaTeX sets a
/// bare brace as an inner atom, not with the operator's spacing
/// (`a\overbrace{x}+b`). Both profiles write the `\mathop`, which KaTeX,
/// MathJax and pdfLaTeX set as an operator, and read it back as written.
#[test]
fn an_unscripted_brace_in_mathop_stays_an_operator() {
    let cases = [
        (
            r"\mathop{\overbrace{x}}\nolimits",
            r"\mathop{\overbrace{x}}",
        ),
        (
            r"a\mathop{\overbrace{x}}\nolimits b",
            r"a\mathop{\overbrace{x}}b",
        ),
        (
            r"a\mathop{\underbracket{x}}\limits\nolimits b",
            r"a\mathop{\underbracket{x}}b",
        ),
        (
            r"a\mathop{\overbracket{x}}\nolimits\nolimits b",
            r"a\mathop{\overbracket{x}}b",
        ),
        (
            r"\displaystyle a\mathop{\underbrace{x}}\nolimits b",
            r"\displaystyle a\mathop{\underbrace{x}}b",
        ),
        // Leading scripts are no scripts after the limit control.
        (
            r"{}_c\mathop{\underbrace{x}}\nolimits",
            r"{}_{c}\mathop{\underbrace{x}}",
        ),
        // Nor is a script on an empty group after it.
        (
            r"\mathop{\overbrace{x}}\nolimits{}_o",
            r"\mathop{\overbrace{x}}{}_{o}",
        ),
        (
            r"K\bf\mathop{\overbracket{*}}\nolimits\rm.",
            r"K{\mathbf{\mathop{\overbracket{*}}}\mathrm{.}}",
        ),
        // A script after the limit control still places it beside the brace.
        (
            r"{}_c\mathop{\underbrace{x}}\nolimits_o",
            r"{}_{c}\mathop{\underbrace{x}}\nolimits_o",
        ),
        // TeX and KaTeX reject a limit control after a group. The reader
        // takes it on the operator in the group, as for
        // `{\mathop{x}\nolimits}\nolimits_o`, which it writes
        // `\mathop{x}\nolimits_o`.
        (
            r"{\mathop{\overbrace{x}}\nolimits}\nolimits_o",
            r"\mathop{\overbrace{x}}\nolimits_o",
        ),
    ];
    for profile in [LatexProfile::KaTeX, LatexProfile::PdfLaTeX] {
        let config = Config::default().with_latex_profile(profile);
        for (input, written) in cases {
            let latex = convert_with(input, Format::LaTeX, Format::LaTeX, &config).unwrap();
            assert_eq!(latex, written, "{profile:?}: {input}");
            assert_eq!(
                convert_with(&latex, Format::LaTeX, Format::LaTeX, &config).unwrap(),
                latex,
                "{profile:?}: {input}"
            );
        }
    }
    for (input, written) in cases {
        assert_eq!(raw(input).as_deref(), Some(written), "raw route: {input}");
        assert_stable(input);
        assert_eq!(tree(written), tree(input), "{input}");
    }
    // The bare brace is still written bare.
    assert_eq!(raw(r"a\overbrace{x}b").unwrap(), r"a\overbrace{x}b");
}

/// The brace with scripts beside it, from each format, is written in
/// `\mathop` on its first LaTeX write, which is a fixed point.
#[test]
fn other_formats_write_the_katex_spelling() {
    let sources: [(Format, &str, &str); 6] = [
        (
            Format::MathML,
            "<math><msub><munder><mi>x</mi><mo>\u{23DF}</mo></munder><mi>n</mi></msub></math>",
            r"\mathop{\underbrace{x}}\nolimits_n",
        ),
        (
            Format::MathML,
            "<math><mi>a</mi><msubsup><munder accentunder=\"true\"><mi>x</mi>\
             <mo stretchy=\"true\">\u{23B5}</mo></munder><mi>a</mi><mi>o</mi></msubsup><mi>b</mi></math>",
            r"a\mathop{\underbracket{x}}\nolimits_a^ob",
        ),
        (
            Format::Omml,
            "<m:oMath xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\">\
             <m:r><m:t>a</m:t></m:r><m:sSub><m:e><m:groupChr><m:groupChrPr><m:chr m:val=\"\u{23DE}\"/>\
             <m:pos m:val=\"top\"/><m:vertJc m:val=\"bot\"/></m:groupChrPr><m:e><m:r><m:t>x</m:t></m:r></m:e></m:groupChr></m:e>\
             <m:sub><m:r><m:t>o</m:t></m:r></m:sub></m:sSub><m:r><m:t>b</m:t></m:r></m:oMath>",
            r"a\mathop{\overbrace{x}}\nolimits_ob",
        ),
        (
            Format::UnicodeMath,
            "a〖⏞x〗_o b",
            r"a\mathop{\overbrace{x}}\nolimits_ob",
        ),
        (
            Format::UnicodeMath,
            "〖⏟x〗_o",
            r"\mathop{\underbrace{x}}\nolimits_o",
        ),
        (
            Format::UnicodeMath,
            "ax┬⎵_a^o b",
            r"a\mathop{\underbracket{x}}\nolimits_a^ob",
        ),
    ];
    for (format, source, written) in sources {
        let latex = convert(source, format, Format::LaTeX).unwrap();
        assert_eq!(latex, written, "{format:?}: {source}");
        assert_eq!(
            convert(&latex, Format::LaTeX, Format::LaTeX).unwrap(),
            latex
        );
    }
    // MTEF, written from LaTeX, reads back to the same spelling.
    for input in [
        r"a\overbrace{x}\nolimits_o b",
        r"a\underbracket{x}\nolimits^o_a b",
    ] {
        let mtef = convert(input, Format::LaTeX, Format::Mtef).unwrap();
        let latex = convert(&mtef, Format::Mtef, Format::LaTeX).unwrap();
        assert_eq!(
            latex,
            convert(input, Format::LaTeX, Format::LaTeX).unwrap(),
            "{input}"
        );
    }
}

#[test]
fn brace_operators_in_style_switches_and_groups_are_stable() {
    let braces = [
        r"\overbrace{*}",
        r"\underbrace{*}",
        r"\overbracket{*}",
        r"\underbracket{*}",
        r"\overbracket{a+b}",
        r"\mathop{\overbrace{*}}",
        r"\mathop{\underbracket{*}}",
    ];
    let others = [
        r"\int",
        r"\sum",
        r"\mathop{x}",
        r"\lim",
        r"\operatorname{f}",
    ];
    let scripts = [
        "",
        r"\nolimits_o",
        r"\nolimits^o",
        r"\nolimits_a^b",
        "_o",
        "^o",
        r"\limits_o",
    ];
    let wrappers: [(&str, &str); 10] = [
        (r"K\bf ", r"\rm."),
        (r"K\it ", r"\rm."),
        (r"K\sf ", r"\rm."),
        (r"K\tt ", r"\rm."),
        (r"K\mathbf{", r"}\mathrm{.}"),
        (r"K{\bf ", r"\rm.}"),
        (r"K{", ".}"),
        (r"K{\color{red}", ".}"),
        (r"K\textcolor{red}{", "}."),
        ("", ""),
    ];
    for op in braces.iter().chain(&others) {
        for script in scripts {
            for (before, after) in wrappers {
                assert_stable(&format!("{before}{op}{script}{after}"));
            }
        }
    }
}
