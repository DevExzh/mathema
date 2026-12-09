//! Every reader and writer takes time near linear in a long run of points,
//! digits and the characters around numbers. The UnicodeMath writer once
//! took time cubic in a run of points (`....`): 20 s for a thousand of them
//! in a fuzzing build, and hours for a run as long as the input limit
//! allows. (The exact work bound is a unit test of the writer, which counts
//! the bytes it looks at.)

use std::sync::mpsc;
use std::time::Duration;

use mathema::error::Config;
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::reader::mathml::MathmlReader;
use mathema::reader::mtef::MtefReader;
use mathema::reader::omml::OmmlReader;
use mathema::reader::unicode_math::UnicodeMathReader;
use mathema::{ConvertResult, Format, MathExpr};

/// The length of each run.
const N: usize = 20_000;

/// Generous bound for each run below through every reader and writer in an
/// unoptimized build; each takes well under a second. At 20,000 points the
/// cubic writer would have taken days.
const BUDGET: Duration = Duration::from_secs(30);

/// (UnicodeMath, LaTeX, MathML) runs of `N` repetitions of a piece, after a
/// prefix. The OMML and MTEF runs are the MathML run written in them.
const RUNS: &[(&str, &str, &str, &str, &str, &str)] = &[
    // (UnicodeMath prefix, piece), (LaTeX prefix, piece), (MathML prefix, piece)
    ("", ".", "", "{.}", "", "<mo>.</mo>"),
    ("", "..", "", ".", "", "<mn>.</mn>"),
    ("", ". ", "", "{.}\\,", "", "<mrow><mo>.</mo></mrow>"),
    ("", "1", "", "1", "", "<mn>1</mn>"),
    ("", "1.", "1", "{.}", "<mn>1</mn>", "<mo>.</mo>"),
    ("", ".5", "", ".5", "", "<mn>.5</mn>"),
    ("𝟏", ".", "\\mathbf{1}", "{.}", "<mn>𝟏</mn>", "<mo>.</mo>"),
    ("", "𝟏.", "", "\\mathbf{1}.", "", "<mn>𝟏</mn><mo>.</mo>"),
    ("", "\\\\", "", "\\backslash ", "", "<mo>\\</mo>"),
    (
        "\\\\1",
        ".",
        "\\backslash 1",
        "{.}",
        "<mo>\\</mo><mn>1</mn>",
        "<mo>.</mo>",
    ),
    ("", ",", "", ",", "", "<mo>,</mo>"),
    ("x", "′", "x", "'", "<mi>x</mi>", "<mo>′</mo>"),
    ("", "+", "", "+", "", "<mo>+</mo>"),
    ("", "1+", "", "1+", "", "<mn>1</mn><mo>+</mo>"),
    ("", "…", "", "\\ldots ", "", "<mo>…</mo>"),
];

const FORMATS: &[Format] = &[
    Format::LaTeX,
    Format::MathML,
    Format::Omml,
    Format::UnicodeMath,
    Format::Mtef,
];

/// The run in every format that reads it: format, the text, and the result
/// and expression read from it.
fn read_all(run: &(&str, &str, &str, &str, &str, &str)) -> Vec<(Format, ConvertResult, MathExpr)> {
    let &(unicode_prefix, unicode, latex_prefix, latex, mathml_prefix, mathml) = run;
    let config = Config::default();
    let unicode = format!("{unicode_prefix}{}", unicode.repeat(N));
    let latex = format!("{latex_prefix}{}", latex.repeat(N));
    let mathml = format!("<math>{mathml_prefix}{}</math>", mathml.repeat(N));
    let mut read = vec![
        (
            Format::UnicodeMath,
            mathema::from_unicode_math(&unicode),
            UnicodeMathReader::parse(&unicode, &config),
        ),
        (
            Format::LaTeX,
            mathema::from_latex(&latex),
            LatexReader::parse(&latex, &config),
        ),
        (
            Format::MathML,
            mathema::from_mathml(&mathml),
            MathmlReader::parse(&mathml, &config),
        ),
    ];
    let mathml_read = mathema::from_mathml(&mathml).unwrap();
    let omml = mathml_read.to_omml().unwrap();
    read.push((
        Format::Omml,
        mathema::from_omml(&omml),
        OmmlReader::parse(&omml, &config),
    ));
    // MTEF has no math digits.
    if let Ok(mtef) = mathml_read.to_mtef() {
        read.push((
            Format::Mtef,
            mathema::from_mtef(&mtef),
            MtefReader::parse(&mtef, &config),
        ));
    }
    read.into_iter()
        .map(|(format, result, heap)| {
            let what = format!("{format:?} {:?}", run.1);
            (
                format,
                result.unwrap_or_else(|e| panic!("{what}: {e}")),
                heap.unwrap_or_else(|e| panic!("{what}: {e}")).expr,
            )
        })
        .collect()
}

/// A writer either writes the input or reports a loss its format has.
fn written<T>(written: mathema::Result<T>) {
    match written {
        Ok(_) | Err(mathema::Error::LimitExceeded { .. } | mathema::Error::Unsupported { .. }) => {
        },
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
    for &format in FORMATS {
        written(mathema::write_expr(expr, format, &config));
    }
}

#[test]
fn every_reader_and_writer_takes_near_linear_time_in_a_run() {
    for run in RUNS {
        let (done, finished) = mpsc::channel();
        // Left running on failure: the test process ends with the test.
        std::thread::spawn(move || {
            for (_, result, expr) in read_all(run) {
                write_all(&result, &expr);
            }
            done.send(()).unwrap();
        });
        match finished.recv_timeout(BUDGET) {
            Ok(()) => {},
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("a run of {:?} took over {BUDGET:?}", run.1)
            },
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("a run of {:?} failed", run.1),
        }
    }
}
