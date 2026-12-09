//! Every writer takes time bounded by a polynomial in the nesting of the
//! shapes below: rows holding only a row and their neighbours, and operators
//! whose bodies hold leading scripts. This is no claim for every shape. The
//! UnicodeMath writer once took time doubling with each level of a row
//! holding only a row (`\textstyle{\textstyle{…}}`, a MathML `<mrow>` around
//! an `<apply>`, `<lambda>` or `<mlongdiv>`): a minute at 32 levels, far
//! longer than the age of the universe at 64. The LaTeX writer once took time
//! doubling with each level of an operator whose body it writes as a group of
//! its own (`\sum {{}_{c}…}`, from `<mrow>` with `<mo>∑</mo>` in
//! `<apply><power/>` in `<mmultiscripts>` with `<mprescripts/>`), as it wrote
//! the body, then wrote it again in the group: over a minute at 28 levels.
//! (The exact work bounds are unit tests of the writers, which count their
//! calls.)

use std::sync::mpsc;
use std::time::Duration;

use mathema::error::Config;
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::reader::mathml::MathmlReader;
use mathema::{ConvertResult, Format, MathExpr};

/// Generous bound for every conversion of one shape below in an unoptimized
/// build; all of them take a few milliseconds.
const BUDGET: Duration = Duration::from_secs(15);

/// (format, open, close, deepest nesting the reader accepts up to 64)
const NESTS: &[(&str, &str, &str, usize)] = &[
    ("latex", "\\textstyle{", "}", 64),
    ("latex", "{\\textstyle ", "}", 64),
    ("latex", "\\displaystyle{", "}", 64),
    ("latex", "\\scriptstyle{", "}", 64),
    ("latex", "\\scriptscriptstyle{", "}", 64),
    ("latex", "{", "}", 64),
    ("latex", "\\left(", "\\right)", 64),
    ("latex", "\\frac{", "}{y}", 64),
    ("latex", "\\mathbf{", "}", 64),
    ("mathml", "<mrow>", "</mrow>", 64),
    ("mathml", "<mstyle displaystyle=\"true\">", "</mstyle>", 64),
    ("mathml", "<mstyle displaystyle=\"false\">", "</mstyle>", 64),
    ("mathml", "<mstyle scriptlevel=\"1\">", "</mstyle>", 64),
    ("mathml", "<apply><plus/><cn>1</cn>", "</apply>", 64),
    (
        "mathml",
        "<mrow><apply><plus/><cn>1</cn>",
        "</apply></mrow>",
        63,
    ),
    (
        "mathml",
        "<mrow><lambda><bvar><ci>x</ci></bvar>",
        "</lambda></mrow>",
        63,
    ),
    (
        "mathml",
        "<mrow><mlongdiv><mn>1</mn><mn>2</mn>",
        "</mlongdiv></mrow>",
        63,
    ),
    (
        "mathml",
        "<mmultiscripts><apply><power/><mrow><mo>&#x2211;</mo>",
        "</mrow><cn>2</cn></apply><mprescripts/><mi>c</mi><none/></mmultiscripts>",
        32,
    ),
    (
        "mathml",
        "<apply><int/><mmultiscripts><munder><mrow>",
        "</mrow><mo>_</mo></munder><mprescripts/><mi>c</mi><none/></mmultiscripts></apply>",
        31,
    ),
];

const FORMATS: &[Format] = &[
    Format::LaTeX,
    Format::MathML,
    Format::Omml,
    Format::UnicodeMath,
    Format::Mtef,
    #[cfg(feature = "render")]
    Format::Svg,
];

fn input(format: &str, open: &str, close: &str, depth: usize) -> String {
    let (open, close) = (open.repeat(depth), close.repeat(depth));
    if format == "latex" {
        format!("{open}x{close}")
    } else {
        format!("<math>{open}<mi>x</mi>{close}</math>")
    }
}

fn parse(format: &str, input: &str) -> (ConvertResult, MathExpr) {
    let config = Config::default();
    let (result, heap) = if format == "latex" {
        (
            mathema::from_latex(input),
            LatexReader::parse(input, &config),
        )
    } else {
        (
            mathema::from_mathml(input),
            MathmlReader::parse(input, &config),
        )
    };
    (
        result.unwrap_or_else(|e| panic!("{input}: {e}")),
        heap.unwrap_or_else(|e| panic!("{input}: {e}")).expr,
    )
}

/// A writer either writes the input or reports it too deep for its format.
fn written<T>(written: mathema::Result<T>) {
    match written {
        Ok(_) | Err(mathema::Error::LimitExceeded { .. }) => {},
        Err(e) => panic!("{e}"),
    }
}

/// Writes `result` and `expr` in every format.
fn write_all(result: &ConvertResult, expr: &MathExpr) {
    let config = Config::default();
    written(result.to_latex());
    written(result.to_mathml());
    written(result.to_omml());
    written(result.to_unicode_math());
    written(result.to_mtef());
    #[cfg(feature = "render")]
    written(result.to_svg());
    for &format in FORMATS {
        written(mathema::write_expr(expr, format, &config));
    }
}

#[test]
fn writers_take_polynomial_time_in_nested_rows() {
    for &(format, open, close, depth) in NESTS {
        let (done, finished) = mpsc::channel();
        // Left running on failure: the test process ends with the test.
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let (result, expr) = parse(format, &input(format, open, close, depth));
                write_all(&result, &expr);
                done.send(()).unwrap();
            })
            .unwrap();
        match finished.recv_timeout(BUDGET) {
            Ok(()) => {},
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("writing {open}…{close} nested {depth} deep took over {BUDGET:?}")
            },
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("writing {open}…{close} failed"),
        }
    }
}
