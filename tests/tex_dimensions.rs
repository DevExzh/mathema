//! TeX's `<dimen>` syntax (TeX: The Program, §448-§458) in every command
//! that takes a dimension: each spelling pdfTeX reads as a dimension reads
//! as the same dimension in a canonical spelling, strictly, and the writers
//! write it in a spelling KaTeX and pdfLaTeX both read.

use mathema::ast::normalize::normalize_compact_expr;
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::writer::Writer;
use mathema::writer::latex::LatexWriter;
use mathema::{Config, Format, Strictness, convert, convert_with};

/// Commands taking a dimension; `#` is the dimension.
const CONTEXTS: [&str; 12] = [
    r"a\kern#x",
    r"a\kern{#}x",
    r"a\hskip #x",
    r"a\mkern#x",
    r"a\mskip #x",
    r"a\hspace{#}x",
    r"a\rule{#}{1pt}x",
    r"a\rule[#]{1pt}{1pt}x",
    r"a\raisebox{#}{$a$}x",
    r"\genfrac(){#}{0}{a}{b}",
    r"{a \above # b}",
    r"\begin{aligned}a\\[#]b\end{aligned}",
];

/// TeX spellings and a canonical spelling of the same dimension, each
/// checked with pdfTeX's `\number` of the dimension.
const SPELLINGS: [(&str, &str); 21] = [
    ("1truein", "1in"),
    ("2 true pt", "2pt"),
    ("-.5truecm", "-0.5cm"),
    ("0.3TRUEMM", "0.3mm"),
    ("1 true sp", "1sp"),
    ("0,5pt", "0.5pt"),
    (",5pt", "0.5pt"),
    ("-0,25 bp", "-0.25bp"),
    ("1PT", "1pt"),
    ("1Pt", "1pt"),
    ("--1pt", "1pt"),
    ("+-1pt", "-1pt"),
    ("- + - 1pt", "1pt"),
    ("'17pt", "15pt"),
    ("\"Apt", "10pt"),
    ("`Apt", "65pt"),
    ("2.5em", "2.5em"),
    ("0,5ex", "0.5ex"),
    ("1DD", "1dd"),
    ("1nc", "1nc"),
    ("16383,99999pt", "16383.99999pt"),
];

fn strict(input: &str, to: Format) -> String {
    convert(input, Format::LaTeX, to).unwrap_or_else(|error| panic!("{input}: {error}"))
}

#[test]
fn tex_spellings_read_as_the_canonical_dimension() {
    for (tex, canonical) in SPELLINGS {
        for context in CONTEXTS {
            let input = context.replace('#', tex);
            let expected = context.replace('#', canonical);
            for to in [Format::LaTeX, Format::MathML] {
                assert_eq!(strict(&input, to), strict(&expected, to), "{input} {to:?}");
            }
            let lenient = Config::default().with_strictness(Strictness::Lenient);
            assert_eq!(
                convert_with(&input, Format::LaTeX, Format::LaTeX, &lenient).unwrap(),
                strict(&expected, Format::LaTeX),
                "{input}"
            );
        }
    }
}

/// `\kern.pt` is TeX's zero, and `\genfrac` and `\above` take a zero
/// thickness as no rule.
#[test]
fn a_lone_decimal_point_is_zero() {
    for (input, expected) in [
        (r"a\kern.pt x", r"a\kern0pt x"),
        (r"a\kern,pt x", r"a\kern0pt x"),
        (r"\genfrac(){.pt}{}{a}{b}", r"\genfrac(){0pt}{}{a}{b}"),
        (r"{a \above .pt b}", r"{a \above 0pt b}"),
        // TeX drops a fraction of a scaled point; a rule thickness keeps
        // its spelling, which TeX reads as the same number of them.
        (r"a\kern1.9sp x", r"a\kern1sp x"),
        (r"a\hspace{-2.5sp}x", r"a\hspace{-2sp}x"),
    ] {
        assert_eq!(
            strict(input, Format::LaTeX),
            strict(expected, Format::LaTeX)
        );
    }
}

/// Glue: `plus` before `minus`, either in any case, `true` in the stretch,
/// and `fil`'s `l`s as keywords after spaces.
#[test]
fn glue_reads_as_tex_reads_it() {
    for (input, expected) in [
        (r"a\hskip 1pt PLUS 2 true pt MINUS 1fil x", r"a\hskip 1pt x"),
        (r"a\hskip 1pt plus 1 fil l x", r"a\hskip 1pt x"),
        (r"a\hskip 1pt plus -,5fill x", r"a\hskip 1pt x"),
        (r"a\mskip 3mu plus 1 FILL x", r"a\mskip 3mu x"),
        (r"a\hskip 1truein minus 2pt x", r"a\hskip 1in x"),
    ] {
        assert_eq!(
            strict(input, Format::LaTeX),
            strict(expected, Format::LaTeX),
            "{input}"
        );
    }
}

/// Spellings TeX rejects keep main's reading: `true` cannot precede `em`
/// or `mu` (TeX's "Illegal unit of measure"), and a dimension of 16384
/// units, or past 2^30-1 scaled points, is too large, as is a constant
/// past 2^31-1.
#[test]
fn illegal_units_and_large_dimensions_are_still_errors() {
    for input in [
        r"{a \above 1 true em b}",
        r"{a \above 1truemu b}",
        r"{a \above 0,5 b}",
        r"{a \above 16384pt b}",
        r"a\kern16384pt x",
        r"a\kern16384truept x",
        r"a\kern16384,5pt x",
        r#"a\kern"4000pt x"#,
        // TeX's "Number too big", then "Dimension too large".
        r#"a\kern"80000000sp x"#,
        r#"a\hskip "FFFFFFFFFsp x"#,
        r"a\mkern'20000000000sp x",
        r"a\kern2147483648sp x",
        // Too large at pdfLaTeX's em, 10.00002pt (1638.397em is not).
        r"a\kern1638.4em x",
        r"a\kern-1638.398em x",
        r"{a \above 1638.4em b}",
    ] {
        assert!(
            convert(input, Format::LaTeX, Format::LaTeX).is_err(),
            "{input}"
        );
    }
    assert!(convert(r"a\kern1638.397em x", Format::LaTeX, Format::LaTeX).is_ok());
    // A comma or `true` without a dimension after it is not part of the
    // number, as before.
    assert_eq!(
        strict(r"a\kern1,5x", Format::LaTeX),
        strict(r"a\kern1pt,5x", Format::LaTeX)
    );
    assert_eq!(
        strict(r"a\kern1 true em", Format::LaTeX),
        strict(r"a\kern1pt true em", Format::LaTeX)
    );
}

/// The raw route (`parse_compact`, `normalize_compact_expr`,
/// `write_compact`) writes each spelling as KaTeX reads it, and reads what
/// it writes back to the same text.
#[test]
fn tex_spellings_round_trip_through_the_raw_route() {
    let config = Config::default();
    let write = |input: &str| {
        let mut parsed = LatexReader::parse_compact(input, &config)
            .unwrap_or_else(|error| panic!("{input}: {error}"));
        normalize_compact_expr(&mut parsed.expr).unwrap();
        LatexWriter::write_compact(&parsed.expr, &config).unwrap()
    };
    for (tex, canonical) in SPELLINGS {
        for context in CONTEXTS {
            let input = context.replace('#', tex);
            let first = write(&input);
            assert_eq!(first, write(&context.replace('#', canonical)), "{input}");
            assert_eq!(write(&first), first, "unstable: {input}");
            for spelling in ["true", ",", "'", "\"", "`", "PT", "--", "+-"] {
                assert!(!first.contains(spelling), "{input}: {first}");
            }
        }
    }
}

/// A width too large in ems at pdfLaTeX's em (10.00002pt) is written in
/// points, which the reader and pdfLaTeX both accept; any other keeps ems.
#[test]
fn widths_near_the_limit_are_written_in_points() {
    for input in [
        r"a\hspace{16383.99999pt}x",
        r"a\rule{16383.99999pt}{1pt}x",
        r"a\rule[-16383.99pt]{1pt}{1pt}x",
        r"a\raisebox{16383.99999pt}{$a$}x",
        r"\begin{aligned}a\\[16383.99999pt]b\end{aligned}",
    ] {
        let first = strict(input, Format::LaTeX);
        assert!(!first.contains("1638.39"), "{input}: {first}");
        assert!(first.contains("1638"), "{input}: {first}");
        assert_eq!(strict(&first, Format::LaTeX), first, "{input}");
    }
    assert_eq!(
        strict(r"a\hspace{1638.397em}x", Format::LaTeX),
        r"a\hspace{1638.397em}x"
    );
}
