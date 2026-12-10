//! A second script of one kind on one nucleus is TeX's "Double superscript"
//! or "Double subscript". White space, a line end, a comment, `\relax` and a
//! prime add no atom to the list, so they do not end the nucleus; an atom
//! (`{}`, a group, glue, a kern, a style change) does.
//!
//! The verdicts below are pdfLaTeX's (TeX Live, `amsmath`, `xcolor`, each
//! input alone in `$…$`), recorded as data: TeX is not run here. KaTeX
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
];

/// Inputs this reader accepts although pdfLaTeX rejects them, and why.
const DIVERGENT: &[(&str, &str)] = &[
    // TeX's primes end at a space, but this reader keeps the line end of a
    // comment as a space, and `x'%\n^1` (or `x''%\n''`) is valid TeX, so
    // white space after primes is looked past: a `^` joins them and more
    // primes keep a base of their own.
    ("x' ^1", "white space after primes"),
    ("x'\n^1", "white space after primes"),
    ("x'' ^1", "white space after primes"),
    ("x' '", "white space after primes"),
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
                assert!(
                    diagnostics
                        .iter()
                        .any(|d| d.message.starts_with(&format!("double {role}"))),
                    "{input:?}: {diagnostics:?}"
                );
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
