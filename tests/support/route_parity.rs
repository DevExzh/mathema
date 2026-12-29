//! What `route_parity` and `route_parity_fixtures` share: the inputs and
//! the assertion that both routes write them alike.

use mathema::error::{Config, Diagnostic, Strictness};
use mathema::{ConvertResult, Format, OutputLimits, RequestControl};

pub const LATEX: &[&str] = &[
    // Package translations, once written with an outer group or `<mrow>`
    // by one route only.
    r"\SI{9.8}{m/s^2}",
    r"\SI{3e5}{m^2}",
    r"\num{1.5e3}",
    r"\ce{H2O}",
    r"\ce{CO2 + C -> 2CO}",
    r"\ce{^{227}_{90}Th}",
    r"\ce{SO4^2-}",
    r"\pu{123 kJ/mol}",
    r"\pu{123 kJ mol-1}",
    r"\pu{m_2}",
    r"x + \SI{2}{\metre} = \ce{A}",
    r"\sideset{_a^b}{_c^d}\sum",
    r"\sideset{_a}{}\sum{}",
    r"{\sideset{_a}{}\sum}{\sideset{_c}{}\prod}",
    r"\dv{f}{x}",
    // Leading scripts and operators.
    r"{}_{a}^{b} X",
    r"x={}^{14}_{6}C",
    r"t_\oiint_a^b x",
    r"{}^n\mathbf{}x",
    r"\operatorname{\overline{lim\,sup}}_n x",
    r"\operatorname*{argmax}_{22} a",
    r"\sin{}x",
    // Groups whose class sets TeX's spacing.
    r"x={}",
    r"{}={}",
    r"a{+b}",
    r"{a,}b",
    r"a{-}b",
    r"{logic}",
    r"\left( a\\ {b\\ c} \right)",
    // Colors and sizes each target drops or keeps.
    r"{\large a{\small b}}",
    r"\textcolor{red}{x}+y",
    r"a\textcolor{$}{b+}c",
    r"\colorbox{yellow}{$x$}",
    r"\fcolorbox{red}{blue}{$x$}",
    r"\color{red}x+y",
    r"\begin{array}{cc}\cellcolor{red}x & y\end{array}",
    // Structures.
    r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}",
    r"\sum_{i=0}^{n} \frac{1}{i^2}",
    r"\begin{pmatrix} x^{12} & y_{34} \\ 5^{67} & 8_{9.5} \end{pmatrix}",
    r"\begin{cases} x & x > 0 \\ 0 & \text{else} \end{cases}",
    r"\overbrace{a+b}^{10}_{20}",
    r"\textit{one }\text{two}\textit{ three}",
    r"\begin{empheq}[left={x=\empheqlbrace}]{align}a&=b\end{empheq}",
    r"1.2 .3^a",
    // Undefined commands, and input only Lenient reads.
    r"\foo{a}{b}+\bar x",
    r"\frac{a",
    r"x^",
    r"\left( x",
];

pub const MATHML: &[&str] = &[
    "<math><mrow><mi>x</mi><mo>+</mo><mi>y</mi></mrow></math>",
    "<math><mstyle mathcolor=\"red\"><mi>x</mi><mo>+</mo><mi>y</mi></mstyle></math>",
    "<math><mstyle mathsize=\"20pt\" mathcolor=\"red\"><mi>x</mi></mstyle></math>",
    "<math><mmultiscripts><mi>eractionmode</mi><none/><mspace width='0'/>\
     <mprescripts/><mo>&#x222B;</mo><none/></mmultiscripts></math>",
    "<math><mrow><mn>1.2</mn><mn>3.4</mn></mrow></math>",
    "<math><mpadded lspace=\"0.5em\"><mi>g</mi></mpadded></math>",
    "<math><mi>a</mi><mo lspace=\"0em\" rspace=\"0.25em\">:</mo><mi>b</mi></math>",
    "<math><merror><mtext>\\foo</mtext></merror><mrow><mi>a</mi><mi>b</mi></mrow></math>",
    "<math><apply><factorial/><cn>3</cn></apply></math>",
    "<math><apply><max/><bvar><ci>x</ci></bvar><condition><apply><in/><ci>x</ci>\
     <ci>S</ci></apply></condition><ci>x</ci></apply></math>",
    "<math><mfrac><mrow><mo>-</mo><mi>b</mi></mrow><mn>2</mn></mfrac></math>",
    "<math><msup><mi>x</mi><mn>22</mn></msup></math>",
    "<math><mi>x</mi><mo>=</mo><mrow></mrow></math>",
    "<math><mi>x</mi>",
];

pub const UNICODE_MATH: &[&str] = &[
    "^n(xx)",
    "^n〖xx〗y",
    "_2■(a&b)",
    "sec〖〗x",
    "a/b+c",
    "∑_(i=0)^n i",
    "√(x^2+1)",
    "(a+b",
    "x_1 ^n〖xx〗",
];

/// Every output format both routes write.
#[cfg_attr(not(feature = "render"), allow(unused_mut))]
pub fn targets() -> Vec<Format> {
    let mut targets = vec![
        Format::LaTeX,
        Format::MathML,
        Format::Omml,
        Format::UnicodeMath,
        Format::Mtef,
    ];
    #[cfg(feature = "render")]
    targets.push(Format::Svg);
    targets
}

pub fn configs() -> [Config; 2] {
    [
        Config::default(),
        Config::default().with_strictness(Strictness::Lenient),
    ]
}

pub fn read(input: &str, from: Format, config: &Config) -> mathema::Result<ConvertResult> {
    match from {
        Format::LaTeX => mathema::from_latex_with(input, config),
        Format::MathML => mathema::from_mathml_with(input, config),
        Format::Omml => mathema::from_omml_with(input, config),
        Format::UnicodeMath => mathema::from_unicode_math_with(input, config),
        Format::Mtef => mathema::from_mtef_with(input, config),
        _ => unreachable!("{from:?} is no input format"),
    }
}

pub type Written = Result<String, String>;

pub fn plain(result: &ConvertResult, to: Format) -> Written {
    match to {
        Format::LaTeX => result.to_latex(),
        Format::MathML => result.to_mathml(),
        Format::Omml => result.to_omml(),
        Format::UnicodeMath => result.to_unicode_math(),
        Format::Mtef => result.to_mtef(),
        #[cfg(feature = "render")]
        Format::Svg => result.to_svg(),
        _ => unreachable!("{to:?}"),
    }
    .map_err(|error| error.to_string())
}

pub fn with_config(result: &ConvertResult, to: Format, config: &Config) -> Written {
    match to {
        Format::LaTeX => result.to_latex_with(config),
        Format::MathML => result.to_mathml_with(config),
        Format::Omml => result.to_omml_with(config),
        Format::UnicodeMath => result.to_unicode_math_with(config),
        Format::Mtef => result.to_mtef_with(config),
        #[cfg(feature = "render")]
        Format::Svg => result.to_svg(),
        _ => unreachable!("{to:?}"),
    }
    .map_err(|error| error.to_string())
}

/// The output and the reader's diagnostics followed by the writer's.
pub fn with_diagnostics(result: &ConvertResult, to: Format) -> Result<(String, String), String> {
    match to {
        Format::LaTeX => result.to_latex_with_diagnostics(),
        Format::MathML => result.to_mathml_with_diagnostics(),
        Format::Omml => result.to_omml_with_diagnostics(),
        Format::UnicodeMath => result.to_unicode_math_with_diagnostics(),
        Format::Mtef => result.to_mtef_with_diagnostics(),
        #[cfg(feature = "render")]
        Format::Svg => result.to_svg_with_diagnostics(),
        _ => unreachable!("{to:?}"),
    }
    .map(|(output, written)| {
        let mut all = result.diagnostics().to_vec();
        all.extend(written);
        (output, listed(&all))
    })
    .map_err(|error| error.to_string())
}

pub fn listed(diagnostics: &[Diagnostic]) -> String {
    format!("{diagnostics:?}")
}

/// Assert that both routes write `input` alike to every target.
pub fn assert_parity(input: &str, from: Format) {
    for config in configs() {
        let strictness = config.strictness;
        let case = |to: Format| format!("{from:?} -> {to:?} ({strictness:?}): {input:?}");
        let result = match read(input, from, &config) {
            Ok(result) => result,
            Err(error) => {
                for to in targets() {
                    let direct = mathema::convert_with(input, from, to, &config);
                    assert_eq!(
                        direct.map_err(|error| error.to_string()),
                        Err(error.to_string()),
                        "{}",
                        case(to)
                    );
                }
                continue;
            },
        };
        for to in targets() {
            let built = plain(&result, to);
            let direct =
                mathema::convert_with(input, from, to, &config).map_err(|error| error.to_string());
            assert_eq!(built, direct, "{}", case(to));
            assert_eq!(with_config(&result, to, &config), built, "{}", case(to));

            let direct = mathema::convert_with_config_and_diagnostics(input, from, to, &config)
                .map(|(output, diagnostics)| (output, listed(&diagnostics)))
                .map_err(|error| error.to_string());
            let built_with_diagnostics = with_diagnostics(&result, to);
            assert_eq!(built_with_diagnostics, direct, "{}", case(to));
            assert_eq!(
                built_with_diagnostics.map(|(output, _)| output),
                built.clone(),
                "{}",
                case(to)
            );

            let control = RequestControl::new();
            let bounded = mathema::convert_with_config_and_control_and_limits(
                input,
                from,
                to,
                &config,
                &control,
                &OutputLimits::unlimited(),
            )
            .map(|(output, _)| output)
            .map_err(|error| error.to_string());
            assert_eq!(bounded, built, "{}", case(to));
        }
    }
}
