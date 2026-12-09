//! siunitx units, numbers and quantities read as siunitx v3 prints them with
//! its standard settings: each input converts to the same MathML as the
//! plain LaTeX siunitx typesets for it.

use mathema::error::{Config, Strictness};
use mathema::{Format, convert, convert_with};

fn mathml(input: &str) -> String {
    convert(input, Format::LaTeX, Format::MathML).unwrap_or_else(|error| panic!("{input}: {error}"))
}

/// Each siunitx input and the plain LaTeX siunitx v3 typesets for it.
const CASES: &[(&str, &str)] = &[
    // Spaces in a literal unit are ignored, with or without unit macros.
    (r"\si{k g}", r"\mathrm{kg}"),
    (r"\si{k \gram}", r"\mathrm{kg}"),
    (r"\SI{3}{\kilo g}", r"3\,\mathrm{kg}"),
    // Unit macros print their symbols.
    (r"\si{\square\metre}", r"\mathrm{m}^{2}"),
    (r"\si{\cubic\centi\metre}", r"\mathrm{cm}^{3}"),
    (r"\si{\hour}", r"\mathrm{h}"),
    (r"\si{\minute}", r"\mathrm{min}"),
    (r"\si{\tonne}", r"\mathrm{t}"),
    (r"\si{\electronvolt}", r"\mathrm{eV}"),
    (r"\si{\decibel}", r"\mathrm{dB}"),
    (r"\si{\kibi\byte}", r"\mathrm{KiB}"),
    (r"\si{\km}", r"\mathrm{km}"),
    (r"\si{\kWh}", r"\mathrm{kW}\mathrm{h}"),
    (r"\si{\degreeCelsius}", r"\mathrm{°C}"),
    // `\per` gives a negative power (`per-mode = power`).
    (r"\si{\metre\per\second}", r"\mathrm{m}\,\mathrm{s}^{-1}"),
    (
        r"\SI{9.81}{\metre\per\second\squared}",
        r"9.81\,\mathrm{m}\,\mathrm{s}^{-2}",
    ),
    (
        r"\si{\joule\per\mole\per\kelvin}",
        r"\mathrm{J}\,\mathrm{mol}^{-1}\,\mathrm{K}^{-1}",
    ),
    (r"\si{\per\square\metre}", r"\mathrm{m}^{-2}"),
    (r"\si{\metre\tothe{4}}", r"\mathrm{m}^{4}"),
    (r"\si{\gram\of{x}}", r"\mathrm{g}_{\mathrm{x}}"),
    (r"\si{\cancel\metre}", r"\cancel{\mathrm{m}}"),
    // Literal units: `.` and `~` are thin spaces, `/` stays, `\cdot` is a
    // centred dot, scripts take one token.
    (r"\si{kg.m/s^2}", r"\mathrm{kg}\,\mathrm{m}/\mathrm{s}^{2}"),
    (r"\si{kg~m}", r"\mathrm{kg}\,\mathrm{m}"),
    (r"\si{m\cdot s}", r"\mathrm{m\cdot s}"),
    (r"\si{\metre\cdot\second}", r"\mathrm{m\cdot s}"),
    (r"\si{s^-1}", r"\mathrm{s}^{-}\mathrm{1}"),
    (r"\si{m_e}", r"\mathrm{m}_{\mathrm{e}}"),
    // Unit macros inside a group or a script of a literal unit.
    (
        r"\si{\kilogram\per{\metre\cubed}}",
        r"\mathrm{kg}/\mathrm{{m^{3}}}",
    ),
    (r"\si{{\kilo\metre}}", r"\mathrm{{km}}"),
    (r"\si{kg/{\metre\cubed}}", r"\mathrm{kg}/\mathrm{{m^{3}}}"),
    (r"\si{m_{\kilo}}", r"\mathrm{m}_{\mathrm{k}}"),
    // A prefix with no unit at all is printed (with a warning).
    (r"\si{\kilo}", r"\mathrm{k}"),
    // Package macros the parser expands first are still unit macros.
    (r"\qty{30}{\degree}", r"30\mathrm{°}"),
    (r"\si{\degree\per\second}", r"\mathrm{°}\,\mathrm{s}^{-1}"),
    (r"\si{\N}", r"\mathrm{N}"),
    // Numbers, ranges and lists.
    (r"\num{0.123456}", r"0.123\,456"),
    (r"\num{1.2 \pm 0.1}", r"1.2(1)"),
    (r"\num{1.2e0}", r"1.2"),
    (r"\num{2E{3}}", r"2\times10^{3}"),
    (r"\num{0822.5}", r"822.5"),
    (r"\num{-0}", r"0"),
    (r"\numrange{1}{10}", r"1\text{ to }10"),
    (
        r"\SIrange{1}{10}{\metre}",
        r"1\,\mathrm{m}\text{ to }10\,\mathrm{m}",
    ),
    (
        r"\SIlist{1;2}{\metre}",
        r"1\,\mathrm{m}\text{ and }2\,\mathrm{m}",
    ),
];

#[test]
fn siunitx_reads_as_the_latex_it_typesets() {
    for (input, latex) in CASES {
        assert_eq!(mathml(input), mathml(latex), "{input} vs {latex}");
    }
}

/// The written LaTeX reads back to itself, and MathML read back writes the
/// same LaTeX.
#[test]
fn siunitx_rewrites_are_stable() {
    for (input, _) in CASES {
        let once = convert(input, Format::LaTeX, Format::LaTeX).unwrap();
        let twice = convert(&once, Format::LaTeX, Format::LaTeX).unwrap();
        assert_eq!(once, twice, "{input}");
        let ml = mathml(input);
        let back = convert(&ml, Format::MathML, Format::LaTeX).unwrap();
        assert_eq!(mathml(&back), ml, "{input}: {back}");
    }
}

/// An unknown command in a unit is reported and kept as an undefined
/// command, never printed as its name.
#[test]
fn unknown_unit_command_follows_the_undefined_command_rules() {
    for strictness in [Strictness::Strict, Strictness::Lenient] {
        let config = Config::default().with_strictness(strictness);
        let ml = convert_with(r"\si{\kilo\foo}", Format::LaTeX, Format::MathML, &config).unwrap();
        assert!(ml.contains("<merror>"), "{ml}");
        assert!(!ml.contains(">foo<"), "{ml}");
        let latex = convert_with(r"\si{\kilo\foo}", Format::LaTeX, Format::LaTeX, &config).unwrap();
        assert!(latex.contains("foo"), "{latex}");
        assert!(!latex.contains(r"\mathrm{kfoo}"), "{latex}");
    }
}

/// Unit macros in a group of a literal unit are units, not undefined
/// commands, and a dangling prefix is reported.
#[test]
fn unit_macros_in_groups_are_units() {
    for input in [
        r"\si{\kilogram\per{\metre\cubed}}",
        r"\si{{\kilo\metre}}",
        r"\si{kg/{\metre\cubed}}",
        r"\si{m_{\kilo}}",
        r"\si{{\pmol}}",
    ] {
        let result = mathema::from_latex_with(input, &Config::default()).unwrap();
        assert!(
            result.diagnostics().is_empty(),
            "{input}: {:?}",
            result.diagnostics()
        );
    }
    let result =
        mathema::from_latex_with(r"\SI{5}{\kilo\metre\milli}", &Config::default()).unwrap();
    let [warning] = result.diagnostics() else {
        panic!("{:?}", result.diagnostics());
    };
    assert!(
        warning
            .message
            .ends_with("found prefix part with no unit; ignored"),
        "{warning:?}"
    );
}
