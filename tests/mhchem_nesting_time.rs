//! `\pu` and `\ce` bodies nested in a `//` fraction take time linear in the
//! input. mhchem writes such a fraction four times, once per style, and a
//! `\pu` inside it was rewritten again in each copy, so every level of
//! `\pu{a//\pu{a//…}}` read four times the text of the one below: under a
//! kilobyte of input took 30 seconds in a fuzzer and minutes in an
//! unoptimized build, where text TeX adds nothing for (`\rm`) kept the node
//! limit from stopping it. The rewrites of one parse now read at most the
//! macro expansion cap. (The exact bound is a unit test of the reader.)

use std::sync::mpsc;
use std::time::Duration;

use mathema::Format;
use mathema::error::{Config, Strictness};

/// Generous bound for reading each input below in an unoptimized build;
/// each takes well under a second.
const BUDGET: Duration = Duration::from_secs(20);

/// `outer` around itself `levels` times, around `inner`.
fn nest(outer: &str, levels: usize, inner: &str) -> String {
    let mut text = inner.to_owned();
    for _ in 0..levels {
        text = outer.replace('@', &text);
    }
    text
}

/// Found by fuzzing: 25 s in a fuzzing build.
const FOUND: &str = r"\pu{\tex\nshortparallel2\odcot \mat\pu{skg//tparallel2\cdoot \mat\pu{sjg//''\L'at\pu{skg//tparallel1\odcot \mat\pu{skg//tparallel2\cdoot \mat\pu{sjg//''\L'at\pu{skg//tparallel1\cdoot \mat\pu{sjg//''\L'\rm \pu̸i}\text{a}\\coseca}''\L'\\ran elrmg\pu̸i}\text{a}=\cdopt{a}\cdo\rm \pu̸i}\text{a}\cdopt{a}''\L'\\r\rm \pu̸i}\text{a}\cdopt{a}''\L'\\ran elrmg\pu̸i}\text{a}=\cdopt{a}\cdo\rm \pu̸i}\text{a}\cdopt{e}''\L'\\ran elrmg\pu̸i}\text{a}\cdopt{a}\cdot {\cosh(1)°C}";

fn inputs() -> Vec<String> {
    let quiet = r"\rm".repeat(300);
    vec![
        nest(r"\pu{a//@}", 10, &quiet),
        nest(r"\pu{@//a}", 10, &quiet),
        nest(r"\pu{124(5\L'\rm @//x}", 10, &quiet),
        nest(r"\ce{A->[\pu{a//@}]B}", 10, &quiet),
        nest(r"\pu{a//@}", 10, &r"\relax".repeat(300)),
        nest(r"\pu{a//@}", 16, "m"),
        FOUND.to_owned(),
    ]
}

fn read_in_time(input: String) {
    let head: String = input.chars().take(24).collect();
    let (done, finished) = mpsc::channel();
    // Left running on failure: the test process ends with the test.
    std::thread::spawn(move || {
        let lenient = Config::default().with_strictness(Strictness::Lenient);
        for config in [Config::default(), lenient] {
            if let Ok(result) = mathema::from_latex_with(&input, &config) {
                let _ = result.to_latex();
                let _ = result.to_mathml();
            }
        }
        let _ = mathema::convert(&input, Format::LaTeX, Format::MathML);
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
fn nested_unit_fractions_take_linear_time() {
    for input in inputs() {
        read_in_time(input);
    }
}

#[test]
fn nested_unit_fractions_stop_at_the_expansion_cap() {
    let input = nest(r"\pu{a//@}", 10, &r"\rm".repeat(300));
    let error = mathema::from_latex(&input).expect_err("over the cap");
    assert!(
        error.to_string().contains("expansion exceeded size limit"),
        "{error}"
    );
    // Short of the cap, the fraction reads as before.
    let input = nest(r"\pu{a//@}", 2, "m");
    let latex = mathema::from_latex(&input).unwrap().to_latex().unwrap();
    assert_eq!(latex.matches(r"\frac").count(), 4 + 4 * 4);
}
