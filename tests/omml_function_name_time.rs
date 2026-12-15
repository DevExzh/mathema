//! Reading and writing the name of a function takes time linear in the runs
//! it is written in. The OMML reader joins the letters of a name in several
//! runs, and the OMML writer writes the letters of a name in several nodes as
//! one run; each once copied the whole name again for every run it added.
//! An `m:fName` of 65,535 one-letter runs (1.5 MB) took about a second in an
//! optimized build and 4 GB of memory, and one of Greek letters was refused
//! as over the arena size.
//!
//! The test compares the time of a size with that of a size eight times
//! smaller: linear work takes about eight times as long, the quadratic work
//! about 64 times.

use std::time::{Duration, Instant};

use mathema::error::Config;
use mathema::reader::Reader;
use mathema::reader::omml::OmmlReader;

const NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";

/// Runs of the smaller size; the larger has `GROWTH` times as many.
const SMALL: usize = 2_000;
const GROWTH: usize = 8;
/// The most the time may grow from the smaller size to the larger, well
/// above the linear 8 and well below the quadratic 64.
const MAX_RATIO: f64 = 24.0;

fn letter(i: usize) -> char {
    char::from(b'a' + (i % 26) as u8)
}

/// The `i`th run of a name.
type Run = fn(usize) -> String;

/// An `m:func` whose `m:fName` is `runs` runs that `run` writes.
fn omml_name(runs: usize, run: Run) -> String {
    let name: String = (0..runs).map(run).collect();
    format!(
        "<m:oMath xmlns:m=\"{NS}\"><m:func><m:fName>{name}</m:fName>\
         <m:e><m:r><m:t>x</m:t></m:r></m:e></m:func></m:oMath>"
    )
}

/// One letter in each run, in the shapes the reader joins.
const OMML_SHAPES: &[(&str, Run)] = &[
    ("letters", |i| {
        format!("<m:r><m:t>{}</m:t></m:r>", letter(i))
    }),
    ("upright letters", |i| {
        format!(
            "<m:r><m:rPr><m:sty m:val=\"p\"/></m:rPr><m:t>{}</m:t></m:r>",
            letter(i)
        )
    }),
    ("bold letters", |i| {
        format!(
            "<m:r><m:rPr><m:sty m:val=\"b\"/></m:rPr><m:t>{}</m:t></m:r>",
            letter(i)
        )
    }),
    ("Greek letters", |i| {
        let greek = char::from_u32(0x3B1 + (i % 24) as u32).unwrap();
        format!("<m:r><m:t>{greek}</m:t></m:r>")
    }),
    ("italic Greek capitals", |i| {
        let greek = char::from_u32(0x391 + (i % 17) as u32).unwrap();
        format!("<m:r><m:rPr><m:sty m:val=\"i\"/></m:rPr><m:t>{greek}</m:t></m:r>")
    }),
    ("words", |i| {
        format!(
            "<m:r><m:t>{}{}{}</m:t></m:r>",
            letter(i),
            letter(i + 1),
            letter(i + 2)
        )
    }),
];

/// A name the writer writes as one run from nodes in alternating styles.
fn latex_name(runs: usize) -> String {
    let name: String = (0..runs / 2)
        .map(|i| format!("{}\\mathit{{{}}}", letter(i), letter(i + 1)))
        .collect();
    format!("\\operatorname{{{name}}}x")
}

/// Write every text format, as a service converting the input would.
fn convert(result: &mathema::ConvertResult) {
    result.to_omml().unwrap();
    result.to_latex().unwrap();
    result.to_mathml().unwrap();
    result.to_unicode_math().unwrap();
}

/// The least time of a few runs of `work`.
fn time(mut work: impl FnMut()) -> Duration {
    (0..5)
        .map(|_| {
            let start = Instant::now();
            work();
            start.elapsed()
        })
        .min()
        .unwrap()
}

fn assert_linear(what: &str, mut at: impl FnMut(usize) -> Duration) {
    let small = at(SMALL);
    let large = at(SMALL * GROWTH);
    let ratio = large.as_secs_f64() / small.as_secs_f64().max(1e-6);
    assert!(
        ratio < MAX_RATIO,
        "{what}: {} runs took {large:?}, {GROWTH} times fewer {small:?} ({ratio:.1} times as long)",
        SMALL * GROWTH
    );
}

// One test, so that no other test of this file runs beside the timing.
#[test]
fn a_function_name_in_many_runs_takes_linear_time_and_memory() {
    read_in_linear_memory();
    for &(what, run) in OMML_SHAPES {
        assert_linear(what, |runs| {
            let input = omml_name(runs, run);
            time(|| convert(&mathema::from_omml(&input).unwrap()))
        });
    }
    assert_linear("a LaTeX name in alternating styles", |runs| {
        let input = latex_name(runs);
        let result = mathema::from_latex(&input).unwrap();
        time(|| {
            result.to_omml().unwrap();
        })
    });
}

/// The reader keeps no copy of the name for each run it joins: what it reads
/// takes memory linear in the input.
fn read_in_linear_memory() {
    let runs = SMALL * GROWTH;
    for &(what, run) in OMML_SHAPES {
        let input = omml_name(runs, run);
        let read = OmmlReader::parse_compact(&input, &Config::default()).unwrap();
        let bytes = read.expr.arena.heap_bytes();
        assert!(
            bytes < 16 * input.len(),
            "{what}: {runs} runs of {} bytes read into {bytes} bytes",
            input.len()
        );
    }
}
