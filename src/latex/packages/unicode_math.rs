//! `unicode-math` font commands, and shorthands that MathJax defines with
//! them in its base package.
//!
//! See [`super`] (`packages/mod.rs`) for the per-package file contract.
//!
//! The `\sym…` commands choose the same letters as `\math…`, which every
//! writer and reader here knows.

use super::SymbolClass;

/// Builtin macros contributed by this package: `(name, param_count, body)`.
pub const MACROS: &[(&str, u8, &str)] = &[
    ("symbb", 1, r"\mathbb{#1}"),
    ("symbf", 1, r"\mathbf{#1}"),
    ("symbfcal", 1, r"\mathbfcal{#1}"),
    ("symbffrak", 1, r"\mathbffrak{#1}"),
    ("symbfit", 1, r"\mathbfit{#1}"),
    ("symbfscr", 1, r"\mathbfscr{#1}"),
    ("symbfsf", 1, r"\mathbfsfup{#1}"),
    ("symbfsfit", 1, r"\mathbfsfit{#1}"),
    ("symbfsfup", 1, r"\mathbfsfup{#1}"),
    ("symbfup", 1, r"\mathbfup{#1}"),
    ("symcal", 1, r"\mathcal{#1}"),
    ("symfrak", 1, r"\mathfrak{#1}"),
    ("symit", 1, r"\mathit{#1}"),
    ("symnormal", 1, r"\mathnormal{#1}"),
    ("symrm", 1, r"\mathrm{#1}"),
    ("symscr", 1, r"\mathscr{#1}"),
    ("symsf", 1, r"\mathsf{#1}"),
    ("symsfit", 1, r"\mathsfit{#1}"),
    ("symsfup", 1, r"\mathsfup{#1}"),
    ("symtt", 1, r"\mathtt{#1}"),
    ("symup", 1, r"\mathup{#1}"),
    ("mathbfsf", 1, r"\mathbfsfup{#1}"),
    ("stackbin", 2, r"\mathbin{\mathop{#2}\limits^{#1}}"),
    ("overunderset", 3, r"\overset{#1}{\underset{#2}{#3}}"),
    // Plain TeX's accent moved by some mu.
    ("skew", 3, r"{{#2{#3\mkern#1mu}\mkern-#1mu}{}}"),
    ("overparen", 1, "\\overset{\u{23DC}}{#1}"),
    ("underparen", 1, "\\underset{\u{23DD}}{#1}"),
];

/// Symbol entries contributed by this package: none.
pub const SYMBOLS: &[(&str, &str, SymbolClass)] = &[];
