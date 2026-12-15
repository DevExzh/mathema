//! A line ending in LaTeX math is a space, as in TeX: math ignores it, so
//! it breaks no line and parts no base from its scripts or limits. A blank
//! line, which TeX reads as `\par` and refuses in math, is read as a space
//! with a warning, as KaTeX and MathJax read it.

use mathema::ast::normalize::normalize_compact_expr;
use mathema::error::{Config, Strictness};
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::writer::Writer;
use mathema::writer::latex::LatexWriter;
use mathema::{Format, convert};
use proptest::prelude::*;

/// Parse, normalize and write, as `fuzz_latex_roundtrip` does.
fn raw(input: &str) -> Result<String, String> {
    let config = Config::default();
    let mut read = LatexReader::parse_compact(input, &config).map_err(|e| e.to_string())?;
    normalize_compact_expr(&mut read.expr).map_err(|e| e.to_string())?;
    LatexWriter::write_compact(&read.expr, &config).map_err(|e| e.to_string())
}

fn latex(input: &str) -> String {
    convert(input, Format::LaTeX, Format::LaTeX).unwrap()
}

/// `input` reads as `spaced` on both routes, and its output is stable.
fn assert_reads_as(input: &str, spaced: &str) {
    let first = raw(input).unwrap();
    assert_eq!(first, raw(spaced).unwrap(), "raw route: {input:?}");
    assert_eq!(
        raw(&first).unwrap(),
        first,
        "raw route is stable: {input:?}"
    );
    let converted = latex(input);
    assert_eq!(converted, latex(spaced), "convert(): {input:?}");
    assert_eq!(
        latex(&converted),
        converted,
        "convert() is stable: {input:?}"
    );
}

#[test]
fn a_line_ending_is_a_space() {
    for (input, spaced) in [
        ("\\sum\n_o x", r"\sum_o x"),
        ("\\overbracket*\n_o", r"\overbracket*_o"),
        ("\\overbrace{x}\n^n", r"\overbrace{x}^n"),
        ("x\n^2", "x^2"),
        ("x\n'", "x'"),
        ("x\n''\n_2", "x''_2"),
        ("\\frac\n{a}\n{b}", r"\frac{a}{b}"),
        ("\\sqrt\n[3]\n{x}", r"\sqrt[3]{x}"),
        ("\\int\n\\limits\n_a^b", r"\int\limits_a^b"),
        ("\\sum\n\\nolimits\n_2", r"\sum\nolimits_2"),
        ("\\lim\n_{x\\to 0}", r"\lim_{x\to 0}"),
        ("\\mathop{x}\n\\limits\n^2", r"\mathop{x}\limits^2"),
        ("\\operatorname\n*{f}\n_x", r"\operatorname*{f}_x"),
        // No line break after a relation, nor anywhere else.
        ("a+b=\nc+d", "a+b=c+d"),
        ("a<\nb;\nc:\nd", "a<b;c:d"),
        ("a\r\nb\rc", "abc"),
        // Old-style font and colour switches run on across lines.
        ("K\\bf\\overbracket*\n_o\\rm.", r"K\bf\overbracket*_o\rm."),
        ("\\bf x=\ny\\rm z", r"\bf x=y\rm z"),
        ("\\it x\n_2", r"\it x_2"),
        ("\\sf x=\n\\tt y", r"\sf x=\tt y"),
        ("\\color{red}\nx\n_2", r"\color{red}x_2"),
        ("{\\bf a=\nb}_c", r"{\bf a=b}_c"),
        // Macros take their arguments across lines.
        (
            "\\newcommand\n{\\f}\n[1]\n{#1^2}\n\\f\n{x}",
            r"\newcommand{\f}[1]{#1^2}\f{x}",
        ),
        ("\\sideset\n{_1}\n{^2}\n\\sum", r"\sideset{_1}{^2}\sum"),
        ("\\left(\nx\n\\right)\n^2", r"\left(x\right)^2"),
        // A comment eats the rest of its line.
        ("a%c\n_b", "a_b"),
        ("\\sum%\n_o", r"\sum_o"),
        // Environments, `\\` and `&` across lines.
        (
            "\\begin{aligned}\na&=b\\\\\nc\n&=d\n\\end{aligned}",
            r"\begin{aligned}a&=b\\c&=d\end{aligned}",
        ),
        ("a\\\\\nb", r"a\\b"),
        // mhchem and siunitx.
        ("\\ce{2H2 +\nO2}", r"\ce{2H2 + O2}"),
        ("\\SI{3}{\\kilo\n\\gram}", r"\SI{3}{\kilo\gram}"),
        ("\\SI{3}{\\kilo g}", r"\SI{3}{\kilo\gram}"),
        ("\\SI{3}{\\kilo\ng}", r"\SI{3}{\kilo\gram}"),
    ] {
        assert_reads_as(input, spaced);
    }
}

/// Text keeps a line ending as a space.
#[test]
fn a_line_ending_in_text_is_a_visible_space() {
    assert_reads_as("\\text{a\nb}", r"\text{a b}");
    assert_eq!(latex("\\text{a\nb}"), r"\text{a b}");
    assert_reads_as("\\operatorname{a\nb}", r"\operatorname{a b}");
}

#[test]
fn a_blank_line_is_a_space_with_a_warning() {
    for (input, spaced, span) in [
        ("a\n\nb", "a b", (1, 3)),
        ("a\r\n \t\r\nb", "a b", (1, 7)),
        ("x^2\n\n+1", "x^2 +1", (3, 5)),
        // After a comment, which keeps its line ending.
        ("a%c\n\nb", "a b", (3, 5)),
        ("a%c\n  \n  b", "a b", (3, 7)),
        ("\\text{a\n\nb}", r"\text{a  b}", (7, 9)),
    ] {
        for strictness in [Strictness::Strict, Strictness::Lenient] {
            let mut config = Config::default();
            config.strictness = strictness;
            let read = LatexReader::parse_compact(input, &config).unwrap();
            let [warning] = &read.diagnostics[..] else {
                panic!("{input:?}: {:?}", read.diagnostics);
            };
            assert!(warning.message.contains("paragraph break"), "{warning:?}");
            let found = warning.span.expect("a blank line has a span");
            assert_eq!((found.start, found.end), span, "{input:?}");
        }
        assert_reads_as(input, spaced);
    }
    // Neither a single line ending nor a blank line in a comment or `\verb`
    // warns.
    for input in [
        "a\nb",
        "a\n \nb\n",
        "a%\n\n",
        "a%x\n%\n%\nb",
        "\\verb|x|\nb",
    ] {
        let read = LatexReader::parse_compact(input, &Config::default()).unwrap();
        let blank_line = read
            .diagnostics
            .iter()
            .any(|d| d.message.contains("paragraph break"));
        assert_eq!(blank_line, input == "a\n \nb\n", "{input:?}");
    }
}

/// A line ending wherever a space separates two tokens.
fn arb_separator() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![" ", "\n", "\r\n", " \n\t", "%c\n", "\n\n", "\n%\n  "])
}

fn arb_token() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "x",
        "1",
        "+",
        "=",
        "<",
        ";",
        ":",
        "'",
        "_",
        "^",
        "_o",
        "^2",
        "{a}",
        "{b+c}",
        "{}",
        r"\sum",
        r"\int",
        r"\lim",
        r"\intop",
        r"\limits",
        r"\nolimits",
        r"\overbrace{x}",
        r"\underbracket{*}",
        r"\overbracket*",
        r"\mathop{x}",
        r"\operatorname{f}",
        r"\frac",
        r"\sqrt",
        "[3]",
        r"\bf",
        r"\rm",
        r"\it",
        r"\sf",
        r"\tt",
        r"\mathbf{x}",
        r"\color{red}",
        r"\text{a b}",
        r"\left(",
        r"\right)",
        r"\\",
        r"\quad",
        r"\,",
        r"\not",
    ])
}

/// Joining tokens with line endings or blank lines reads as joining them
/// with spaces. A comment eats its line ending and the next line's
/// indent, as in TeX, so it joins them with nothing, or with a space
/// after a control word, whose letters it ends. Two refusals are equal too,
/// but say little, so the run fails unless enough inputs read.
#[test]
fn line_endings_read_as_spaces() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    const CASES: u32 = 2048;
    let read = AtomicU32::new(0);
    proptest!(ProptestConfig::with_cases(CASES), |(
        tokens in prop::collection::vec((arb_token(), arb_separator()), 1..10)
    )| {
        let mut input = String::new();
        let mut spaced = String::new();
        for (token, separator) in tokens {
            input.push_str(token);
            input.push_str(separator);
            spaced.push_str(token);
            let control_word = token
                .trim_end_matches(|ch: char| ch.is_ascii_alphabetic())
                .ends_with('\\')
                && token.ends_with(|ch: char| ch.is_ascii_alphabetic());
            if !separator.starts_with('%') || control_word {
                spaced.push(' ');
            }
        }
        // An error quotes the source, which differs.
        let parsed = raw(&input).ok();
        if parsed.is_some() {
            read.fetch_add(1, Relaxed);
        }
        prop_assert_eq!(parsed, raw(&spaced).ok(), "{:?}", input);
    });
    let read = read.into_inner();
    eprintln!("{read} of {CASES} inputs read");
    // About two thirds read.
    assert!(read * 2 >= CASES, "only {read} of {CASES} inputs read");
}
