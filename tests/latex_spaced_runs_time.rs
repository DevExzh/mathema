//! The LaTeX reader takes time linear in a run of numbers parted only by
//! white space (`1 2 3 …`), as in one of the commands TeX adds nothing to the
//! list for (`\relax\relax…`). Each part once looked ahead to the end of the
//! run, for a U+2061 after it or a script: 50,000 parts took a minute in an
//! unoptimized build, and the most the node limit allows over an hour in an
//! optimized one. (The exact work bound is a unit test of the reader, which
//! counts its steps.)

use std::sync::mpsc;
use std::time::Duration;

use mathema::Format;

/// Generous bound for reading and writing each run below in an unoptimized
/// build; each takes well under a second.
const BUDGET: Duration = Duration::from_secs(20);

/// Runs of `parts` parts of each shape.
fn runs(parts: usize) -> Vec<String> {
    let f = '\u{2061}';
    let spaced = "1 ".repeat(parts);
    vec![
        spaced.clone(),
        "1\t".repeat(parts),
        "1\n".repeat(parts),
        "1\r\n".repeat(parts),
        "1 . 5 ".repeat(parts / 3),
        "1.5 ".repeat(parts),
        "1 2 3^n ".repeat(parts / 3),
        format!("{spaced}2^n"),
        format!("{spaced}2'"),
        format!("{spaced}{f}x"),
        format!("{f}{spaced}"),
        format!("{}{f}{}", "1 ".repeat(parts / 2), "1 ".repeat(parts / 2)),
        format!("{spaced}2{{{f}x}}"),
        format!("\\mathrm{{{spaced}}}"),
        "\\relax".repeat(parts),
        // Each is a few items of a row, which holds at most 65,535.
        "\\nonumber ".repeat(parts / 8),
        "\\notag\\relax ".repeat(parts / 2),
        format!("x{}^2", "\\relax ".repeat(parts)),
    ]
}

fn read_in_time(input: String) {
    let head: String = input.chars().take(24).collect();
    let (done, finished) = mpsc::channel();
    // Left running on failure: the test process ends with the test.
    std::thread::spawn(move || {
        let result = mathema::from_latex(&input).unwrap_or_else(|e| panic!("{e}"));
        result.to_latex().unwrap();
        result.to_mathml().unwrap();
        mathema::convert(&input, Format::LaTeX, Format::MathML).unwrap();
        done.send(()).unwrap();
    });
    match finished.recv_timeout(BUDGET) {
        Ok(()) => {},
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("reading {head:?}… took over {BUDGET:?}")
        },
        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("reading {head:?}… failed"),
    }
}

#[test]
fn runs_of_5000_parts_take_linear_time() {
    for input in runs(5_000) {
        read_in_time(input);
    }
}

#[test]
fn runs_of_50000_parts_take_linear_time() {
    for input in runs(50_000) {
        read_in_time(input);
    }
}
