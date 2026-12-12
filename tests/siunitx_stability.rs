//! Generated siunitx inputs are stable: LaTeX → LaTeX is idempotent, and
//! LaTeX → MathML → LaTeX settles as `tests/cross_roundtrip.rs` requires.
//!
//! The inputs come from a fixed seed; `SIUNITX_STABILITY_CASES` sets how many
//! (2,000 by default).

#[path = "support/cross_roundtrip.rs"]
#[allow(dead_code)]
mod support;

use mathema::{Config, Format, convert_with};
use support::{Route, check, config_for};

/// A small xorshift generator, so the inputs are the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// Pieces of a unit: unit macros of every kind, literal text, separators,
/// scripts, commands siunitx does not define and glyphs the parser makes
/// from package macros.
const UNIT_PIECES: &[&str] = &[
    r"\metre",
    r"\second",
    r"\kilogram",
    r"\gram",
    r"\hour",
    r"\minute",
    r"\day",
    r"\degree",
    r"\litre",
    r"\tonne",
    r"\electronvolt",
    r"\bel",
    r"\decibel",
    r"\neper",
    r"\ohm",
    r"\degreeCelsius",
    r"\celsius",
    r"\percent",
    r"\arcminute",
    r"\byte",
    r"\kilo",
    r"\micro",
    r"\mega",
    r"\milli",
    r"\quetta",
    r"\kibi",
    r"\km",
    r"\kWh",
    r"\pm",
    r"\N",
    r"\per",
    r"\square",
    r"\cubic",
    r"\squared",
    r"\cubed",
    r"\tothe{3}",
    r"\tothe{-2}",
    r"\raiseto{4}",
    r"\of{x}",
    r"\of{\metre}",
    r"\cancel",
    r"\highlight{red}",
    "m",
    "kg",
    "s",
    "k",
    "g",
    " ",
    "  ",
    ".",
    "~",
    "/",
    "^2",
    "^{-1}",
    "^-1",
    "_e",
    "_{x}",
    "2",
    r"\cdot",
    r"\,",
    r"\foo",
    "{m}",
    r"{\kilo\metre}",
    r"^{\kilo}",
    r"_{\metre}",
    r"{\metre\cubed}",
    "°",
    "µ",
    "Ω",
    r"\%",
    "^",
    "_",
    r"\times",
    r"\mathrm{x}",
    r"\text{a}",
];

/// Pieces of a number.
const NUMBER_PIECES: &[&str] = &[
    "1", "2", "12345", "0", ".", ",", "5", "e", "e3", "E-2", "d4", "-", "+", "(3)", r"\pm", "+-",
    " ", r"\,", r"\approx", "<", "0.123456", "x",
];

fn unit(rng: &mut Rng) -> String {
    (0..rng.below(6)).map(|_| rng.pick(UNIT_PIECES)).collect()
}

fn number(rng: &mut Rng) -> String {
    (0..1 + rng.below(4))
        .map(|_| rng.pick(NUMBER_PIECES))
        .collect()
}

fn input(rng: &mut Rng) -> String {
    let mut out = String::new();
    for _ in 0..1 + rng.below(2) {
        let part = match rng.below(10) {
            0 | 1 => format!(r"\si{{{}}}", unit(rng)),
            2 => format!(r"\unit{{{}}}", unit(rng)),
            3 => format!(r"\SI{{{}}}{{{}}}", number(rng), unit(rng)),
            4 => format!(r"\qty{{{}}}{{{}}}", number(rng), unit(rng)),
            5 => format!(r"\num{{{}}}", number(rng)),
            6 => format!(r"\ang{{{};{}}}", number(rng), number(rng)),
            7 => format!(
                r"\qtyrange{{{}}}{{{}}}{{{}}}",
                number(rng),
                number(rng),
                unit(rng)
            ),
            8 => format!(
                r"\SIlist{{{};{}}}{{{}}}",
                number(rng),
                number(rng),
                unit(rng)
            ),
            _ => format!(r"\numrange{{{}}}{{{}}}", number(rng), number(rng)),
        };
        out.push_str(&part);
        if rng.below(3) == 0 {
            out.push_str(rng.pick(&["+", "x", "=", "^2", " "]));
        }
    }
    out
}

/// LaTeX written once reads back and writes the same LaTeX.
fn idempotent(input: &str, config: &Config) -> Result<(), String> {
    let Ok(once) = convert_with(input, Format::LaTeX, Format::LaTeX, config) else {
        return Ok(());
    };
    match convert_with(&once, Format::LaTeX, Format::LaTeX, config) {
        Ok(twice) if twice == once => Ok(()),
        Ok(twice) => Err(format!(
            "LaTeX is not idempotent\ninput: {input:?}\nonce:  {once:?}\ntwice: {twice:?}"
        )),
        Err(error) => Err(format!(
            "written LaTeX does not read back\ninput: {input:?}\nonce:  {once:?}\n{error}"
        )),
    }
}

#[test]
fn generated_siunitx_inputs_are_stable() {
    let cases = std::env::var("SIUNITX_STABILITY_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(2_000);
    let mut rng = Rng(0x5eed_51a1_7a11_u64);
    let mut failures = Vec::new();
    let mut read = 0;
    for _ in 0..cases {
        let input = input(&mut rng);
        let config = config_for(&input, Config::default());
        if convert_with(&input, Format::LaTeX, Format::LaTeX, &config).is_ok() {
            read += 1;
        }
        if let Err(fault) = idempotent(&input, &config) {
            failures.push(fault);
        }
        if let Err(fault) = check(&input, Route::Via(Format::MathML), &config) {
            failures.push(fault);
        }
    }
    eprintln!("{read} of {cases} generated inputs read");
    assert!(read * 2 > cases, "only {read} of {cases} inputs read");
    assert!(
        failures.is_empty(),
        "{} of {cases} inputs fail; the first:\n{}",
        failures.len(),
        failures
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n\n")
    );
}
