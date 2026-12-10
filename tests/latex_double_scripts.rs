//! A second script of one kind on one nucleus is TeX's "Double superscript"
//! or "Double subscript". White space, a line end, a comment, `\relax`, an
//! old-style font switch (`\rm`) and a prime add no atom to the list, so
//! they do not end the nucleus; an atom (`{}`, a group, glue, a kern, a style
//! change) does. Primes take a `^` only right after them: a space ends them,
//! but a comment does not, as it eats its line end and the next line's
//! indent.
//!
//! The verdicts below are pdfLaTeX's (TeX Live 2025, `amsmath`, `amssymb`,
//! `xcolor`, `siunitx`, `mhchem`, each input alone in `$…$`), recorded as
//! data: TeX is not run here. KaTeX
//! 0.16.47 agrees on each, except that it ignores `\relax`, `\nonumber` and
//! `\begingroup\endgroup` and so accepts the rows that have them; this
//! reader follows TeX there.

use mathema::error::{Config, Strictness};
use mathema::{Format, convert_with, convert_with_config_and_diagnostics};

/// pdfLaTeX's verdict on an input.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tex {
    Ok,
    DoubleSuperscript,
    DoubleSubscript,
    /// Another error ("Limit controls must follow a math operator").
    OtherError,
}
use Tex::*;

/// Input (`\n` is a line end) and pdfLaTeX's verdict.
const VERDICTS: &[(&str, Tex)] = &[
    ("x^1^2", DoubleSuperscript),
    ("x_1_2", DoubleSubscript),
    ("x^1 ^2", DoubleSuperscript),
    ("x^1\n^2", DoubleSuperscript),
    ("x_1 _2", DoubleSubscript),
    ("x_1\n_2", DoubleSubscript),
    ("x^1%c\n^2", DoubleSuperscript),
    (r"x^1\relax^2", DoubleSuperscript),
    (r"x^1 \relax ^2", DoubleSuperscript),
    (r"x^1\nonumber^2", DoubleSuperscript),
    (r"x^1\begingroup\endgroup^2", DoubleSuperscript),
    ("x^1 '", DoubleSuperscript),
    ("x^1'", DoubleSuperscript),
    ("x'^1'", DoubleSuperscript),
    ("x' ^1 '", DoubleSuperscript),
    ("x'_1'", DoubleSuperscript),
    (r"x'\relax^1", DoubleSuperscript),
    ("x^1_2^3", DoubleSuperscript),
    ("x^1 _2 ^3", DoubleSuperscript),
    ("x_1^2_3", DoubleSubscript),
    (r"\sum\limits ^1 ^2", DoubleSuperscript),
    (r"\sum\limits^1\nolimits^2", DoubleSuperscript),
    (r"\sum^1\limits^2", DoubleSuperscript),
    (r"\sum ^1 ^2", DoubleSuperscript),
    (r"\sum_1 _2", DoubleSubscript),
    (r"\int^1 ^2", DoubleSuperscript),
    (r"\lim_1 _2", DoubleSubscript),
    (r"\operatorname{f}^1 ^2", DoubleSuperscript),
    (r"\mathop{x}^1 ^2", DoubleSuperscript),
    (r"\left(x\right)^1 ^2", DoubleSuperscript),
    (r"\left(x\right)^1^2", DoubleSuperscript),
    (r"\left(x\right)^2'", DoubleSuperscript),
    ("{}^1 ^2", DoubleSuperscript),
    ("{}^1^2", DoubleSuperscript),
    ("^1 ^2", DoubleSuperscript),
    ("_1 _2", DoubleSubscript),
    (r"\sideset{_1 _2}{}\sum", DoubleSubscript),
    (r"\sideset{_1_2}{}\sum", DoubleSubscript),
    (r"x^1\limits^2", OtherError),
    ("x^1{}^2", Ok),
    (r"x^1\,^2", Ok),
    (r"x^1\;^2", Ok),
    (r"x^1\quad^2", Ok),
    (r"x^1\!^2", Ok),
    (r"x^1\kern1pt^2", Ok),
    (r"x^1\hspace{1pt}^2", Ok),
    (r"x^1\mskip1mu^2", Ok),
    (r"x^1\ ^2", Ok),
    ("x^1~^2", Ok),
    (r"x^1\displaystyle^2", Ok),
    (r"x^1\mathstrut^2", Ok),
    (r"x^1\phantom{a}^2", Ok),
    (r"x^1\color{red}^2", Ok),
    ("{x^1}^2", Ok),
    ("{x^1} ^2", Ok),
    ("{x^1}'", Ok),
    ("x^1{}'", Ok),
    ("x^1 _2", Ok),
    ("x''", Ok),
    ("x''^1", Ok),
    ("x'^1", Ok),
    ("x'_1", Ok),
    ("x_1'", Ok),
    ("x_1 '", Ok),
    ("x' _1", Ok),
    ("x'%c\n^1", Ok),
    (r"\left(x\right)'^2", Ok),
    // A space ends primes; a comment, with its line end and the next
    // line's indent, does not.
    ("x' ^1", DoubleSuperscript),
    ("x'  ^1", DoubleSuperscript),
    ("x'\n^1", DoubleSuperscript),
    ("x'\r\n^1", DoubleSuperscript),
    ("x'' ^1", DoubleSuperscript),
    ("x' '", DoubleSuperscript),
    ("x''\n'", DoubleSuperscript),
    ("x_1' '", DoubleSuperscript),
    ("x' %c\n^1", DoubleSuperscript),
    (r"x'\relax'", DoubleSuperscript),
    ("x'%c\n   ^1", Ok),
    ("x'%c\n\t^1", Ok),
    ("x'%c\r\n^1", Ok),
    ("x'%c\n %d\n ^1", Ok),
    ("x'%c\n'", Ok),
    ("x''%c\n''", Ok),
    ("x^1%c\n  _2", Ok),
    (r"x'\,^1", Ok),
    // An old-style font switch adds no atom.
    (r"x^1\rm^2", DoubleSuperscript),
    (r"x^1\bf^2", DoubleSuperscript),
    (r"x^1\it^2", DoubleSuperscript),
    (r"x^1\sf^2", DoubleSuperscript),
    (r"x^1\tt^2", DoubleSuperscript),
    (r"x^1\cal^2", DoubleSuperscript),
    (r"x_1\rm_2", DoubleSubscript),
    (r"x^1\rm ^2", DoubleSuperscript),
    ("x^1\\rm\n^2", DoubleSuperscript),
    ("x^1\\rm%c\n^2", DoubleSuperscript),
    (r"x^1\rm\bf^2", DoubleSuperscript),
    (r"x^1\rm\relax^2", DoubleSuperscript),
    (r"x'\rm^2", DoubleSuperscript),
    (r"x'\rm'", DoubleSuperscript),
    (r"x^1\rm x^2", Ok),
    (r"x^1{\rm}^2", Ok),
    (r"{\rm x}^1", Ok),
    (r"x^1\mathrm{}^2", Ok),
    (r"x^1\scriptstyle^2", Ok),
];

/// Inputs and what pdfLaTeX sets as the same box: a comment eats its line
/// end and the next line's indent, in text, `\ce` and `\SI` too, but does
/// not join a control word to the next line's letters.
const SAME_AS: &[(&str, &str)] = &[
    ("x'%c\n'", "x''"),
    ("x''%c\n''", "x''''"),
    ("x'%c\n %d\n ^1", "x'^1"),
    ("x^1%c\n  _2", "x^1_2"),
    ("\\text{a%c\n b}", r"\text{ab}"),
    ("\\text{a %c\n b}", r"\text{a b}"),
    ("\\mbox{a%c\n b}", r"\mbox{ab}"),
    ("\\ce{H2%c\n O}", r"\ce{H2O}"),
    ("\\ce{A %c\n -> B}", r"\ce{A -> B}"),
    ("\\num{1%c\n 2}", r"\num{12}"),
    ("\\SI{10%c\n 5}{\\meter}", r"\SI{105}{\meter}"),
    ("\\SI{1}{\\kilo%c\n\\gram}", r"\SI{1}{\kilo\gram}"),
    ("\\alpha%c\n x", r"\alpha x"),
    ("\\alpha%c\n2", r"\alpha2"),
    ("\\foo%c\nbar", r"\foo bar"),
    ("\\foo%\nbar", r"\foo bar"),
    ("a\\\\%c\n[2pt]b", r"a\\[2pt]b"),
];

/// Inputs this reader accepts although pdfLaTeX rejects them, and why.
const DIVERGENT: &[(&str, &str)] = &[
    // A font switch before a script of the other kind ends the base here;
    // TeX sets the script on the nucleus before the switch, in the new font
    // (`x^1\rm_a` is `x^1_{\rm a}`), and `x^1 \it _2 \bf ^3` is a double
    // superscript.
    (r"x^1\rm_a", "font switch before a script of the other kind"),
    (r"x'\rm _1", "font switch before a script of the other kind"),
    (
        r"x^1 \it _2 \bf ^3",
        "font switch before a script of the other kind",
    ),
    // A first script that is empty, invisible or a bare limit operator
    // leaves the second one a base of its own (older Mathema output).
    ("x^{}^2", "empty first script"),
    ("x^{} ^2", "empty first script"),
    ("x_{}_2", "empty first script"),
    ("x^{} '", "empty first script"),
    (r"x^{\hspace{0pt}}^2", "invisible first script"),
    (r"x_{\lim}_2", "limit operator as the first script"),
];

fn strict(input: &str) -> Result<String, String> {
    convert_with(input, Format::LaTeX, Format::LaTeX, &Config::default())
        .map_err(|error| error.to_string())
}

#[test]
fn double_scripts_are_read_as_tex_reads_them() {
    let lenient = Config::default().with_strictness(Strictness::Lenient);
    for &(input, tex) in VERDICTS {
        let read = strict(input);
        match tex {
            Ok => {
                let written = read.unwrap_or_else(|error| panic!("{input:?}: {error}"));
                assert_eq!(strict(&written).as_ref(), std::result::Result::Ok(&written));
            },
            OtherError => assert!(read.is_err(), "{input:?}"),
            DoubleSuperscript | DoubleSubscript => {
                let role = if tex == DoubleSuperscript {
                    "superscript"
                } else {
                    "subscript"
                };
                let error = read.expect_err(input);
                assert!(
                    error.contains(&format!("double {role}")),
                    "{input:?}: {error}"
                );
                // Lenient reading warns, and what it writes reads strictly.
                let (written, diagnostics) = convert_with_config_and_diagnostics(
                    input,
                    Format::LaTeX,
                    Format::LaTeX,
                    &lenient,
                )
                .unwrap();
                let double = diagnostics
                    .iter()
                    .find(|d| d.message.starts_with(&format!("double {role}")))
                    .unwrap_or_else(|| panic!("{input:?}: {diagnostics:?}"));
                // At the second script's marker in the source, past any
                // comment (with none where macros were expanded).
                if let Some(span) = double.span {
                    assert!(
                        matches!(&input[span.start..span.end], "^" | "_" | "'"),
                        "{input:?}: {span:?}"
                    );
                }
                assert_eq!(
                    strict(&written).as_ref(),
                    std::result::Result::Ok(&written),
                    "{input:?}"
                );
            },
        }
    }
}

#[test]
fn known_divergences_from_tex_are_accepted() {
    for &(input, why) in DIVERGENT {
        let written = strict(input).unwrap_or_else(|error| panic!("{input:?} ({why}): {error}"));
        assert_eq!(
            strict(&written).as_ref(),
            std::result::Result::Ok(&written),
            "{input:?}"
        );
    }
}

#[test]
fn comments_are_read_as_tex_reads_them() {
    for &(input, same) in SAME_AS {
        assert_eq!(strict(input), strict(same), "{input:?}");
    }
}

/// Spans point into the source when the text read is the source with its
/// comments removed.
#[test]
fn spans_after_a_comment_are_in_the_source() {
    use mathema::Format::LaTeX;
    let lenient = Config::default().with_strictness(Strictness::Lenient);
    for (input, message, at) in [
        ("x^1%c\n ^2", "double superscript", "^2"),
        ("  x'%a\n%b\n' '", "double superscript", "'"),
        ("x%c\n}y", "ignored trailing input", "}y"),
        (
            "a%c\n  \\undefinedname",
            "undefined control sequence",
            "\\undefinedname",
        ),
    ] {
        let (_, diagnostics) =
            convert_with_config_and_diagnostics(input, LaTeX, LaTeX, &lenient).unwrap();
        let found = diagnostics
            .iter()
            .find(|d| d.message.starts_with(message))
            .unwrap_or_else(|| panic!("{input:?}: {diagnostics:?}"));
        let span = found.span.unwrap_or_else(|| panic!("{input:?}: {found:?}"));
        assert_eq!(span.start, input.rfind(at).unwrap(), "{input:?}");
    }
}
