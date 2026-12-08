//! Scripts beside a horizontal brace (`\overbrace{x}\nolimits_o`): the brace
//! is an operator whose scripts are limits, so the LaTeX writer keeps it an
//! operator with `\nolimits`, as the reader reads it, and not an ordinary
//! group (`{\overbrace{x}}_o`), which the reader reads as another tree.

use mathema::ast::normalize::normalize_compact_expr;
use mathema::error::Config;
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::writer::Writer;
use mathema::writer::latex::LatexWriter;
use mathema::{Format, convert};

/// Parse, normalize and write, as `fuzz_latex_roundtrip` does.
fn raw(input: &str) -> Option<String> {
    let config = Config::default();
    let mut read = LatexReader::parse_compact(input, &config).ok()?;
    normalize_compact_expr(&mut read.expr).ok()?;
    LatexWriter::write_compact(&read.expr, &config).ok()
}

fn assert_stable(input: &str) {
    let first = raw(input).unwrap_or_else(|| panic!("{input:?} is not read"));
    assert_eq!(raw(&first).as_ref(), Some(&first), "raw route: {input:?}");
    let converted = convert(input, Format::LaTeX, Format::LaTeX).unwrap();
    assert_eq!(
        convert(&converted, Format::LaTeX, Format::LaTeX).unwrap(),
        converted,
        "convert(): {input:?}"
    );
}

/// The fuzz input, minimized: a font switch's run holds a bracket with a
/// subscript beside it, which a source line break puts there.
#[test]
fn the_fuzz_repro_is_stable() {
    let input = "K\\bf\\overbracket*\n_o\\rm.";
    assert_stable(input);
    assert_eq!(
        raw(input).unwrap(),
        r"K{\mathbf{\overbracket{*}\nolimits_o}\mathrm{.}}"
    );
    assert_eq!(
        raw(r"K{\overbracket{*}\nolimits_o.}").unwrap(),
        r"K{\overbracket{*}\nolimits_o.}"
    );
}

#[test]
fn a_brace_with_side_scripts_is_written_as_an_operator() {
    for (input, written) in [
        (r"\overbrace{x}\nolimits_o", r"\overbrace{x}\nolimits_o"),
        (r"\underbrace{x}\nolimits^o", r"\underbrace{x}\nolimits^o"),
        (
            r"\overbracket{x}\nolimits_a^b",
            r"\overbracket{x}\nolimits_a^b",
        ),
        (
            r"\underbracket{x}\nolimits_a",
            r"\underbracket{x}\nolimits_a",
        ),
        // A group is an ordinary atom, and stays one.
        (r"{\overbrace{x}}_o", r"{\overbrace{x}}_o"),
        // Limits stay limits.
        (r"\overbrace{x}^n", r"\overbrace{x}^n"),
    ] {
        assert_eq!(raw(input).unwrap(), written, "{input}");
    }
}

#[test]
fn brace_operators_in_style_switches_and_groups_are_stable() {
    let braces = [
        r"\overbrace{*}",
        r"\underbrace{*}",
        r"\overbracket{*}",
        r"\underbracket{*}",
        r"\overbracket{a+b}",
    ];
    let others = [
        r"\int",
        r"\sum",
        r"\mathop{x}",
        r"\lim",
        r"\operatorname{f}",
    ];
    let scripts = [
        "",
        r"\nolimits_o",
        r"\nolimits^o",
        r"\nolimits_a^b",
        "_o",
        "^o",
        r"\limits_o",
    ];
    let wrappers: [(&str, &str); 10] = [
        (r"K\bf ", r"\rm."),
        (r"K\it ", r"\rm."),
        (r"K\sf ", r"\rm."),
        (r"K\tt ", r"\rm."),
        (r"K\mathbf{", r"}\mathrm{.}"),
        (r"K{\bf ", r"\rm.}"),
        (r"K{", ".}"),
        (r"K{\color{red}", ".}"),
        (r"K\textcolor{red}{", "}."),
        ("", ""),
    ];
    for op in braces.iter().chain(&others) {
        for script in scripts {
            for (before, after) in wrappers {
                assert_stable(&format!("{before}{op}{script}{after}"));
            }
        }
    }
}
