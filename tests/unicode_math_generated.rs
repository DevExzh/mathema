//! Generated input of `fuzz_unicode_math_roundtrip`: LaTeX, MathML and
//! UnicodeMath, of the grammars of `fuzz/support/unicode_math_roundtrip.rs`,
//! go through UnicodeMath and back with nothing but grouping changed, and the
//! UnicodeMath settles.

use mathema::{Format, convert};

#[path = "../fuzz/support/unicode_math_roundtrip.rs"]
#[allow(dead_code)]
mod support;

/// A xorshift generator.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn bytes(&mut self, most: u64) -> Vec<u8> {
        let length = self.next() % most + 1;
        (0..length).map(|_| (self.next() >> 24) as u8).collect()
    }
}

#[test]
fn generated_latex_and_mathml_read_back() {
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    for _ in 0..600 {
        let bytes = random.bytes(80);
        let mut latex = String::new();
        support::latex(&mut support::Choices(&bytes), 3, &mut latex);
        if let Some((kind, what)) = support::check(&latex, Format::LaTeX) {
            panic!("{kind} of LaTeX {latex}\n  {what}");
        }
        let Ok(mathml) = convert(&latex, Format::LaTeX, Format::MathML) else {
            continue;
        };
        if let Some((kind, what)) = support::check(&mathml, Format::MathML) {
            panic!("{kind} of MathML {mathml}\n  {what}");
        }
    }
}

#[test]
fn generated_unicode_math_reads_back() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for _ in 0..1500 {
        let bytes = random.bytes(40);
        let unicode = support::unicode_math(&mut support::Choices(&bytes));
        if let Some((kind, what)) = support::check(&unicode, Format::UnicodeMath) {
            panic!("{kind} of UnicodeMath {unicode}\n  {what}");
        }
    }
}
