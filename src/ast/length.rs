//! Explicit lengths carried by the AST: the rule thickness of a fraction.

use super::Rational;

/// The unit of an explicit [`RuleThickness::Length`].
///
/// TeX's units keep TeX's meaning: `pt` is 1/72.27 inch and an `em` is the
/// quad of the text font. CSS and MathML units that TeX lacks are separate
/// units, so a length read from either format keeps its value: MathML's `pt`
/// is TeX's `bp`, and its `px` is [`LengthUnit::Px`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum LengthUnit {
    /// TeX point, 1/72.27 inch.
    Pt,
    /// Pica, 12 TeX points.
    Pc,
    /// Inch.
    In,
    /// Big point, 1/72 inch: PostScript's, CSS's and MathML's `pt`.
    Bp,
    /// Centimetre.
    Cm,
    /// Millimetre.
    Mm,
    /// Didot point, 1238/1157 TeX points.
    Dd,
    /// Cicero, 12 Didot points.
    Cc,
    /// New Didot point, 0.375 mm.
    Nd,
    /// New cicero, 12 new Didot points.
    Nc,
    /// Scaled point, 1/65536 TeX point.
    Sp,
    /// CSS pixel, 1/96 inch (MathML's `px`). LaTeX's `px` is pdfTeX's and
    /// KaTeX's one big point, and reads as [`LengthUnit::Bp`].
    Px,
    /// The quad of the text font at the current text size. MathML's `em`
    /// reads as this unit too.
    Em,
    /// The x-height of the text font, 0.431 em as in KaTeX.
    Ex,
    /// A math unit: 1/18 of the quad of the math font in the current style.
    Mu,
}

/// Every unit, in declaration order.
const UNITS: [LengthUnit; 15] = [
    LengthUnit::Pt,
    LengthUnit::Pc,
    LengthUnit::In,
    LengthUnit::Bp,
    LengthUnit::Cm,
    LengthUnit::Mm,
    LengthUnit::Dd,
    LengthUnit::Cc,
    LengthUnit::Nd,
    LengthUnit::Nc,
    LengthUnit::Sp,
    LengthUnit::Px,
    LengthUnit::Em,
    LengthUnit::Ex,
    LengthUnit::Mu,
];

impl LengthUnit {
    /// The unit's two-letter spelling, as TeX and CSS write it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pt => "pt",
            Self::Pc => "pc",
            Self::In => "in",
            Self::Bp => "bp",
            Self::Cm => "cm",
            Self::Mm => "mm",
            Self::Dd => "dd",
            Self::Cc => "cc",
            Self::Nd => "nd",
            Self::Nc => "nc",
            Self::Sp => "sp",
            Self::Px => "px",
            Self::Em => "em",
            Self::Ex => "ex",
            Self::Mu => "mu",
        }
    }

    /// The unit with this spelling (ASCII case-insensitive), if any. `px`
    /// is the CSS pixel.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        UNITS
            .into_iter()
            .find(|unit| unit.as_str().eq_ignore_ascii_case(name))
    }

    /// One unit as a multiple of the nominal ten-point em (an absolute
    /// unit), of the text em (`em`, `ex`) or of the current math quad
    /// (`mu`). The ratios are those of TeX and KaTeX.
    pub(crate) const fn per_unit(self) -> Rational {
        let (num, den) = match self {
            Self::Pt => (1, 10),
            Self::Pc => (6, 5),
            Self::In => (7227, 1000),
            Self::Bp => (803, 8000),
            Self::Cm => (7227, 2540),
            Self::Mm => (7227, 25400),
            Self::Dd => (1238, 11570),
            Self::Cc => (14856, 11570),
            Self::Nd => (685, 6420),
            Self::Nc => (1370, 1070),
            Self::Sp => (1, 655360),
            Self::Px => (2409, 32000),
            Self::Em => (1, 1),
            Self::Ex => (431, 1000),
            Self::Mu => (1, 18),
        };
        Rational { num, den }
    }
}

/// An explicit thickness of a fraction rule: `\genfrac`'s third argument,
/// the dimension of `\above` and `\abovewithdelims`, or MathML's
/// `linethickness`.
///
/// A [`MathNode::Fraction`](super::MathNode::Fraction) without one draws
/// the font's default rule. A TeX dimension ([`Length`](Self::Length)) and
/// a MathML length ([`Css`](Self::Css)) differ in what an `em` is and in
/// how far the parts clear the rule: TeX's Rule 15d clears a given rule θ
/// by 3θ in display style and θ otherwise, MathML by the font's gap minima.
///
/// One rule decides whether there is a rule at all, in every reader, writer
/// and the renderer: a thickness that rounds to zero scaled points at the
/// nominal ten-point text size, as pdfTeX rounds a dimension
/// ([`is_zero`](Self::is_zero)), is none. Readers make such a fraction
/// [`FractionKind::NoBar`](super::FractionKind::NoBar) without a thickness,
/// and the rest treat a ruled fraction with one as `NoBar`, as TeX lays out
/// `\above 0pt` as `\atop`. A negative TeX dimension draws no rule but keeps
/// the ruled fraction's shifts (TeX's `\above -1pt`); a format that cannot
/// keep them writes the fraction without a rule. A negative MathML length
/// is zero, as in MathML Core. `NoBar` and
/// [`FractionKind::Skewed`](super::FractionKind::Skewed) ignore a thickness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum RuleThickness {
    /// A TeX dimension, such as `0.8pt` or `.1em`: an `em` or `ex` is the
    /// text font's at the current size, also in a script, and `mu` is the
    /// math font's in the current style.
    #[non_exhaustive]
    Length {
        /// The number of units.
        value: Rational,
        /// The unit.
        unit: LengthUnit,
    },
    /// A MathML (CSS) length, such as `2px`, `1pt` (read as
    /// [`LengthUnit::Bp`]) or `0.1em`: an `em` or `ex` is the fraction's own
    /// font's, which is smaller in a script.
    #[non_exhaustive]
    Css {
        /// The number of units.
        value: Rational,
        /// The unit; [`LengthUnit::Mu`] counts as an eighteenth of an em.
        unit: LengthUnit,
    },
    /// A multiple of the default rule thickness: a MathML percentage
    /// divided by 100 (`200%` is 2) or a unitless MathML 3 number.
    Relative(Rational),
    /// MathML 3's `thin`: half the default rule, as Gecko drew it.
    Thin,
    /// MathML 3's `thick`: twice the default rule, as Gecko drew it.
    Thick,
}

/// TeX's largest dimension, 16383.99998pt, in scaled points.
pub(crate) const MAX_SP: i64 = (1 << 30) - 1;

impl RuleThickness {
    /// A TeX dimension of `value` units.
    #[must_use]
    pub const fn length(value: Rational, unit: LengthUnit) -> Self {
        Self::Length { value, unit }
    }

    /// A MathML length of `value` units.
    #[must_use]
    pub const fn css(value: Rational, unit: LengthUnit) -> Self {
        Self::Css { value, unit }
    }

    /// Whether the thickness is zero scaled points at the nominal ten-point
    /// text size, so that there is no rule. A TeX dimension is scanned as
    /// TeX scans it, rounding its decimal fraction to 2^-16 first; any other
    /// thickness rounds to the nearest scaled point.
    #[must_use]
    pub fn is_zero(self) -> bool {
        match self {
            Self::Length { value, unit } => tex_sp(value, unit) == 0,
            Self::Css { value, unit } => Exact::of(value)
                .times(Exact::of(unit.per_unit()))
                .and_then(|em| em.times(Exact::integer(NOMINAL_QUAD)))
                .is_some_and(Exact::below_half),
            // The default rule is 0.4pt, 26214.4sp.
            other => other.relative().is_some_and(|factor| {
                Exact::of(factor)
                    .times(Exact {
                        num: 131_072,
                        den: 5,
                    })
                    .is_some_and(Exact::below_half)
            }),
        }
    }

    /// Whether the thickness is negative and not zero.
    #[must_use]
    pub fn is_negative(self) -> bool {
        match self {
            Self::Length { value, .. } | Self::Css { value, .. } | Self::Relative(value) => {
                value.num() < 0 && !self.is_zero()
            },
            Self::Thin | Self::Thick => false,
        }
    }

    /// Whether a rule is drawn: the thickness is neither zero nor negative.
    #[must_use]
    pub fn draws_rule(self) -> bool {
        !self.is_zero() && !self.is_negative()
    }

    /// Whether the parts clear the rule by Rule 15d's multiples of it, as
    /// for a TeX dimension, rather than by the font's gap minima.
    pub(crate) fn clears_by_multiples(self) -> bool {
        matches!(self, Self::Length { .. })
    }

    /// The thickness as a multiple of the default rule, for those that are
    /// one.
    #[must_use]
    pub fn relative(self) -> Option<Rational> {
        match self {
            Self::Relative(factor) => Some(factor),
            Self::Thin => Some(Rational::new(1, 2)),
            Self::Thick => Some(Rational::new(2, 1)),
            Self::Length { .. } | Self::Css { .. } => None,
        }
    }

    /// The thickness in ems of the current size.
    ///
    /// `default` is the default rule thickness there, `size_scale` the
    /// current text-size factor (an em is the text font's quad, a point is
    /// absolute).
    #[cfg(feature = "render")]
    pub(crate) fn resolve_em(
        self,
        default: f64,
        style: super::style::MathStyle,
        size_scale: f64,
    ) -> f64 {
        use super::SpaceBasis;
        match self {
            // The dimension TeX scans at this size, which the LaTeX writer
            // spells: a TeX em is the current size's quad.
            Self::Length { value, unit } if matches!(unit, LengthUnit::Em | LengthUnit::Ex) => {
                tex_sp_in(value, unit, quad_at_scale(size_scale)) as f64 / NOMINAL_QUAD as f64
            },
            Self::Length { value, unit } => {
                let em = tex_sp(value, unit) as f64 / NOMINAL_QUAD as f64;
                super::style::space_width_in_em_f64(em, unit.tex_basis(), style, size_scale)
            },
            Self::Css { value, unit } => {
                let em = value.as_f64() * unit.per_unit().as_f64();
                if unit.is_font_relative() {
                    em * style.size_multiplier() * size_scale
                } else {
                    super::style::space_width_in_em_f64(em, SpaceBasis::Physical, style, size_scale)
                }
            },
            other => other
                .relative()
                .map_or(default, |factor| factor.as_f64() * default),
        }
    }

    /// The thickness in ems of the text font (TeX's `em`) in `style`,
    /// exactly, for one that is relative to a font and written so: a MathML
    /// `em`, `ex` or `mu` (an em of the fraction's own font), a multiple of
    /// the default rule, or a TeX `mu` where `mu_as_em`.
    pub(crate) fn em_coefficient(
        self,
        style: super::style::MathStyle,
        mu_as_em: bool,
    ) -> Option<Exact> {
        match self {
            Self::Length {
                value,
                unit: LengthUnit::Mu,
            } if mu_as_em => Exact::of(value)
                .times(Exact::of(LengthUnit::Mu.per_unit()))?
                .times(mu_quad_ratio(style))?
                .times(style_ratio(style)),
            Self::Css { value, unit } if unit.is_font_relative() => Exact::of(value)
                .times(Exact::of(unit.per_unit()))?
                .times(style_ratio(style)),
            Self::Length { .. } | Self::Css { .. } => None,
            other => Exact::of(other.relative()?)
                .times(Exact { num: 1, den: 25 })?
                .times(style_ratio(style)),
        }
    }

    /// A physical MathML length in scaled points, exactly.
    pub(crate) fn physical_sp(self) -> Option<Exact> {
        match self {
            Self::Css { value, unit } if !unit.is_font_relative() => Exact::of(value)
                .times(Exact::of(unit.per_unit()))?
                .times(Exact::integer(NOMINAL_QUAD)),
            _ => None,
        }
    }

    /// Whether a TeX dimension is one TeX can hold, in its own unit
    /// ([`tex_dimen_in`]) at the nominal size; anything else is not a TeX
    /// dimension.
    pub(crate) fn is_tex_dimension(self) -> bool {
        match self {
            Self::Length { value, unit } => tex_dimen_in(value, unit, NOMINAL_QUAD).is_some(),
            _ => false,
        }
    }

    /// Whether the TeX dimension `self`, kept beside a MathML
    /// `linethickness` of `visible` in `style`, is that length: a physical
    /// length for a physical one and a font-relative one for a
    /// font-relative one, either the same size as its digits say (`0.1in`
    /// beside `9.6px`, `7.2pt` or `0.254cm`) or less than a scaled point
    /// from what TeX scans of them (TeX's `.1em` beside `0.100006em`),
    /// compared exactly at the nominal size.
    pub(crate) fn is_scanned_from(self, visible: Self, style: super::style::MathStyle) -> bool {
        let Self::Length { value, unit } = self else {
            return false;
        };
        let nominal = Exact::integer(NOMINAL_QUAD);
        // In scaled points: the marker's digits, TeX's scan of them, and the
        // visible length.
        let (digits, scanned, shown) = match visible {
            Self::Css { unit: shown, .. } if !shown.is_font_relative() => {
                if unit.is_font_relative() {
                    return false;
                }
                (
                    Exact::of(value)
                        .times(Exact::of(unit.per_unit()))
                        .and_then(|em| em.times(nominal)),
                    Some(Exact::integer(tex_sp(value, unit))),
                    visible.physical_sp(),
                )
            },
            Self::Css { .. } if unit.is_font_relative() => {
                let digits = if unit == LengthUnit::Mu {
                    self.em_coefficient(style, true)
                } else {
                    Exact::of(value).times(Exact::of(unit.per_unit()))
                }
                .and_then(|em| em.times(nominal));
                let scanned = if unit == LengthUnit::Mu {
                    digits
                } else {
                    Some(Exact::integer(tex_sp(value, unit)))
                };
                let shown = visible
                    .em_coefficient(style, false)
                    .and_then(|em| em.times(nominal));
                (digits, scanned, shown)
            },
            _ => return false,
        };
        let Some(shown) = shown else {
            return false;
        };
        // |a - b| < limit, exactly.
        let within = |a: Exact, limit: i128| {
            a.num
                .checked_mul(shown.den)
                .zip(shown.num.checked_mul(a.den))
                .and_then(|(a, b)| a.checked_sub(b))
                .zip(a.den.checked_mul(shown.den))
                .is_some_and(|(difference, den)| {
                    if limit == 0 {
                        difference == 0
                    } else {
                        difference.abs() < den
                    }
                })
        };
        digits.is_some_and(|digits| within(digits, 0))
            || scanned.is_some_and(|scanned| within(scanned, 1))
    }
}

impl LengthUnit {
    /// Whether the unit is relative to a font (`em`, `ex`, `mu`).
    pub(crate) const fn is_font_relative(self) -> bool {
        matches!(self, Self::Em | Self::Ex | Self::Mu)
    }

    /// How TeX scales a dimension in this unit.
    #[cfg(feature = "render")]
    const fn tex_basis(self) -> super::SpaceBasis {
        match self {
            Self::Em | Self::Ex => super::SpaceBasis::TextEm,
            Self::Mu => super::SpaceBasis::MathMu,
            _ => super::SpaceBasis::Physical,
        }
    }
}

/// A TeX dimension in scaled points at the nominal ten-point text size, as
/// TeX's `scan_dimen` makes it (TeX: The Program, §448-§458): the decimal
/// fraction is first rounded to a multiple of 2^-16, which a unit then
/// multiplies with truncation, so `0.000001in` and `0.000005em` are 0sp; a
/// fraction of a scaled point given in `sp` is dropped.
pub(crate) fn tex_sp(value: Rational, unit: LengthUnit) -> i64 {
    tex_sp_in(value, unit, NOMINAL_QUAD)
}

/// [`tex_sp`] where the text font's em is `quad` scaled points; `mu` is
/// converted at the nominal size.
pub(crate) fn tex_sp_in(value: Rational, unit: LengthUnit, quad: i64) -> i64 {
    const UNITY: i128 = 0x10000;
    let magnitude = i128::from(value.num()).abs();
    let den = i128::from(value.den());
    let whole = magnitude / den;
    // round_decimals: the fraction to the nearest 2^-16.
    let fraction = (2 * (magnitude % den) * UNITY + den) / (2 * den);
    // The ratio of a physical unit to the point.
    let physical = |num: i128, denom: i128| {
        let product = whole * num;
        product / denom * UNITY + (num * fraction + UNITY * (product % denom)) / denom
    };
    // A font dimension of `quad` scaled points per unit.
    let font = |quad: i128| whole * quad + quad * fraction / UNITY;
    let sp = match unit {
        LengthUnit::Sp => whole,
        LengthUnit::Pt => whole * UNITY + fraction,
        LengthUnit::Pc => physical(12, 1),
        LengthUnit::In => physical(7227, 100),
        LengthUnit::Bp => physical(7227, 7200),
        LengthUnit::Cm => physical(7227, 254),
        LengthUnit::Mm => physical(7227, 2540),
        LengthUnit::Dd => physical(1238, 1157),
        LengthUnit::Cc => physical(14856, 1157),
        LengthUnit::Nd => physical(685, 642),
        LengthUnit::Nc => physical(1370, 107),
        LengthUnit::Px => physical(7227, 9600),
        LengthUnit::Em => font(i128::from(quad)),
        // KaTeX's x-height, 0.431 em.
        LengthUnit::Ex => font(i128::from(quad) * 431 / 1000),
        // An eighteenth of the math quad.
        LengthUnit::Mu => (whole * UNITY + fraction) * 10 / 18,
    };
    let sp = i64::try_from(sp).unwrap_or(i64::MAX);
    if value.num() < 0 { -sp } else { sp }
}

/// The coefficient TeX keeps from `decimal` before the unit multiplies it
/// (TeX: The Program, §452): the fraction rounded to 2^-16 from at most
/// seventeen digits, or, in `sp`, the integer part alone.
pub(crate) fn tex_scanned(decimal: &str, negative: bool, unit: LengthUnit) -> Option<Rational> {
    const UNITY: i64 = 0x10000;
    let (whole, fraction) = decimal.split_once('.').unwrap_or((decimal, ""));
    if !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let fraction = if unit == LengthUnit::Sp {
        0
    } else {
        // round_decimals
        let mut a: i64 = 0;
        for digit in fraction.bytes().take(17).rev() {
            a = (a + i64::from(digit - b'0') * 2 * UNITY) / 10;
        }
        (a + 1) / 2
    };
    // Reduced before narrowing: a coefficient in `sp` up to TeX's limit
    // is a whole number, and any other up to 16383 units fits.
    let (scaled, den) = if unit == LengthUnit::Sp {
        (whole, 1)
    } else {
        (whole.checked_mul(UNITY)?.checked_add(fraction)?, UNITY)
    };
    let gcd = gcd_u64(scaled.unsigned_abs(), den as u64).max(1) as i64;
    let num = i32::try_from(if negative { -scaled } else { scaled } / gcd).ok()?;
    Some(Rational::new(num, u32::try_from(den / gcd).ok()?))
}

/// Append `scaled` 2^-16ths as TeX prints a dimension, without a unit: the
/// shortest decimal that TeX scans back to exactly `scaled`.
pub(crate) fn push_scaled(buf: &mut String, sp: i64) {
    const UNITY: i64 = 0x10000;
    if sp < 0 {
        buf.push('-');
    }
    let sp = sp.abs();
    super::decimal::push_u64(buf, (sp / UNITY) as u64);
    if sp % UNITY != 0 {
        buf.push('.');
        let mut s = 10 * (sp % UNITY) + 5;
        let mut delta = 10;
        loop {
            if delta > UNITY {
                // Round the last digit.
                s += 0x8000 - 50000;
            }
            buf.push(char::from(b'0' + (s / UNITY) as u8));
            s = 10 * (s % UNITY);
            delta *= 10;
            if s <= delta {
                break;
            }
        }
    }
}

/// TeX's em at the nominal ten-point size, in scaled points.
pub(crate) const NOMINAL_QUAD: i64 = 655_360;

/// TeX's em in scaled points at a text size `scale` times the normal one:
/// that of the size declaration of the scale, if there is one.
#[cfg(feature = "render")]
fn quad_at_scale(scale: f64) -> i64 {
    match super::SIZE_SCALE_PER_MILLE
        .iter()
        .position(|&per_mille| (f64::from(per_mille) / 1000.0 - scale).abs() < 1e-9)
    {
        Some(index) => tex_quad(index as u8),
        None => (scale * NOMINAL_QUAD as f64).round() as i64,
    }
}

/// TeX's em in scaled points under the text-size declaration `size`
/// (`\tiny` 0 … `\Huge` 9): its point size (`\Huge` is 24.88pt) as TeX
/// scans it.
pub(crate) fn tex_quad(size: u8) -> i64 {
    let per_mille = super::SIZE_SCALE_PER_MILLE
        .get(usize::from(size))
        .copied()
        .unwrap_or(1000);
    tex_sp(Rational::new(i32::from(per_mille), 100), LengthUnit::Pt)
}

/// A TeX dimension of `value` `unit` where the em is `quad` scaled points,
/// in scaled points (in scaled math units for `mu`), or `None` where TeX
/// stops with "Dimension too large" (TeX: The Program, §448-§461): 16384
/// whole units or more in any unit but `sp`, or more than 2^30-1 scaled
/// points (math units for `mu`).
pub(crate) fn tex_dimen_in(value: Rational, unit: LengthUnit, quad: i64) -> Option<i64> {
    let whole = value.num().unsigned_abs() / value.den().max(1);
    if unit != LengthUnit::Sp && whole >= 16_384 {
        return None;
    }
    let sp = match unit {
        LengthUnit::Mu => {
            // The coefficient as TeX keeps it, in 2^-16ths.
            tex_sp(value, LengthUnit::Pt)
        },
        _ => tex_sp_in(value, unit, quad),
    };
    (sp.abs() <= MAX_SP).then_some(sp)
}

/// [`tex_dimen_in`] of a dimension as written (`-0.5em`), with its unit.
pub(crate) fn scan_tex_dimen(text: &str, quad: i64) -> Option<(i64, LengthUnit)> {
    let text = text.trim();
    let (negative, text) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (number, unit) = split_number(text);
    let unit = LengthUnit::from_name(unit)?;
    if number.is_empty() || number == "." {
        return None;
    }
    let value = tex_scanned(number, negative, unit)?;
    Some((tex_dimen_in(value, unit, quad)?, unit))
}

/// An exact ratio of integers, for comparing lengths without rounding; not
/// kept reduced, so compared by value, not by field.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Exact {
    num: i128,
    /// Positive.
    den: i128,
}

impl Exact {
    pub(crate) fn integer(value: i64) -> Self {
        Self {
            num: i128::from(value),
            den: 1,
        }
    }

    pub(crate) fn ratio(num: i128, den: i128) -> Option<Self> {
        if den == 0 {
            return None;
        }
        let (num, den) = if den < 0 {
            (num.checked_neg()?, den.checked_neg()?)
        } else {
            (num, den)
        };
        let gcd = gcd_u128(num.unsigned_abs(), den.unsigned_abs()).max(1) as i128;
        Some(Self {
            num: num / gcd,
            den: den / gcd,
        })
    }

    pub(crate) fn of(value: Rational) -> Self {
        Self {
            num: i128::from(value.num()),
            den: i128::from(value.den()).max(1),
        }
    }

    /// The product, reduced only where it would not fit otherwise.
    pub(crate) fn times(self, other: Self) -> Option<Self> {
        if let (Some(num), Some(den)) = (
            self.num.checked_mul(other.num),
            self.den.checked_mul(other.den),
        ) {
            return Some(Self { num, den });
        }
        let (a, b) = (
            Self::ratio(self.num, self.den)?,
            Self::ratio(other.num, other.den)?,
        );
        Self::ratio(a.num.checked_mul(b.num)?, a.den.checked_mul(b.den)?)
    }

    pub(crate) fn is_integer(self) -> bool {
        self.num % self.den == 0
    }

    pub(crate) fn signum(self) -> i128 {
        self.num.signum()
    }

    /// For choosing a spelling to check exactly, not for comparing.
    pub(crate) fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    pub(crate) fn floor(self) -> i128 {
        self.num.div_euclid(self.den)
    }

    pub(crate) fn ceil(self) -> i128 {
        -(-self.num).div_euclid(self.den)
    }

    /// The nearest integer, a half away from zero.
    pub(crate) fn nearest(self) -> i128 {
        let twice = Self {
            num: 2 * self.num.abs() + self.den,
            den: 2 * self.den,
        };
        self.num.signum() * twice.floor()
    }

    /// Whether `self` is less than a half in magnitude.
    pub(crate) fn below_half(self) -> bool {
        2 * self.num.abs() < self.den
    }

    /// Whether `scanned` stands for `self` scaled points: equal to it, or,
    /// for a size between two scaled points, one of them, not zero.
    pub(crate) fn accepts(self, scanned: i64) -> bool {
        let scanned = i128::from(scanned);
        if self.is_integer() {
            scanned == self.floor()
        } else {
            scanned != 0 && (scanned == self.floor() || scanned == self.ceil())
        }
    }
}

const fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a
}

/// A CSS point (a TeX big point) in scaled points: 65781.76.
const CSS_POINT: Exact = Exact {
    num: 1_644_544,
    den: 25,
};

/// The math-style factor of a font size (1, 0.7 or 0.5), exactly.
fn style_ratio(style: super::style::MathStyle) -> Exact {
    match style.size_class() {
        1 => Exact { num: 7, den: 10 },
        2 => Exact { num: 1, den: 2 },
        _ => Exact { num: 1, den: 1 },
    }
}

/// The quad of the math font in `style`, in ems of that style's size.
fn mu_quad_ratio(style: super::style::MathStyle) -> Exact {
    match style.size_class() {
        1 => Exact {
            num: 1171,
            den: 1000,
        },
        2 => Exact {
            num: 1472,
            den: 1000,
        },
        _ => Exact { num: 1, den: 1 },
    }
}

/// Split a decimal number from the unit after it.
fn split_number(text: &str) -> (&str, &str) {
    let end = text
        .char_indices()
        .find(|&(index, ch)| {
            !(ch.is_ascii_digit() || ch == '.' || (index == 0 && matches!(ch, '+' | '-')))
        })
        .map_or(text.len(), |(index, _)| index);
    text.split_at(end)
}

/// Append `value` rounded to five decimals, without trailing zeros; a value
/// that would round to zero keeps its first significant digits instead.
pub(crate) fn push_decimal(buf: &mut String, value: f64) {
    let scaled = (value * 100_000.0).round();
    if scaled == 0.0 && value != 0.0 && value.is_finite() {
        // At most 15 decimals: nothing smaller is a length.
        let text = format!("{value:.15}");
        let digits = text.trim_end_matches('0');
        if digits.bytes().any(|byte| matches!(byte, b'1'..=b'9')) {
            buf.push_str(digits);
            return;
        }
    }
    if !scaled.is_finite() || scaled.abs() >= 9.0e15 {
        let _ = std::fmt::Write::write_fmt(buf, format_args!("{value}"));
        return;
    }
    let scaled = scaled as i64;
    if scaled < 0 {
        buf.push('-');
    }
    let magnitude = scaled.unsigned_abs();
    super::decimal::push_u64(buf, magnitude / 100_000);
    let mut fraction = magnitude % 100_000;
    if fraction != 0 {
        buf.push('.');
        let mut divisor = 10_000;
        while fraction != 0 {
            buf.push(char::from(b'0' + (fraction / divisor) as u8));
            fraction %= divisor;
            divisor /= 10;
        }
    }
}

/// The MathML 3 named spaces (§2.1.5.2), in eighteenths of an em.
pub(crate) fn named_space(name: &str) -> Option<i32> {
    let (negative, name) = match name.strip_prefix("negative") {
        Some(rest) => (true, rest),
        None => (false, name),
    };
    let eighteenths = match name {
        "veryverythinmathspace" => 1,
        "verythinmathspace" => 2,
        "thinmathspace" => 3,
        "mediummathspace" => 4,
        "thickmathspace" => 5,
        "verythickmathspace" => 6,
        "veryverythickmathspace" => 7,
        _ => return None,
    };
    Some(if negative { -eighteenths } else { eighteenths })
}

impl RuleThickness {
    /// A TeX length as [`write_tex_length`](Self::write_tex_length) spells
    /// it: a decimal number and a unit (`px` the CSS pixel).
    pub(crate) fn parse_tex_length(text: &str) -> Option<Self> {
        let (number, unit) = split_number(text.trim());
        let unit = LengthUnit::from_name(unit)?;
        let value = Rational::from_scaled_decimal(number, Rational::one())?;
        Some(Self::length(value, unit))
    }

    /// Write `value` `unit` as a decimal and the unit's name.
    pub(crate) fn write_tex_length(buf: &mut String, value: Rational, unit: LengthUnit) {
        value.write_scaled_decimal(buf, 1);
        buf.push_str(unit.as_str());
    }

    /// A MathML 3 `linethickness`, other than `medium`, which readers take as
    /// the default rule: a length, a percentage, a unitless multiple,
    /// `thin`, `thick` or a named space. MathML's `pt` and `pc` are CSS
    /// units, which TeX calls big points; `px` is the CSS pixel.
    pub(crate) fn parse_mathml(value: &str) -> Option<Self> {
        let value = value.trim();
        match value {
            "thin" => return Some(Self::Thin),
            "thick" => return Some(Self::Thick),
            _ => {},
        }
        if let Some(eighteenths) = named_space(value) {
            return Some(Self::css(Rational::new(eighteenths, 18), LengthUnit::Em));
        }
        let (number, unit) = split_number(value);
        if number.is_empty() || number == "." || number.ends_with(['+', '-']) {
            return None;
        }
        let scaled =
            |num: i32, den: u32| Rational::from_scaled_decimal(number, Rational::new(num, den));
        let length = |unit| Some(Self::css(scaled(1, 1)?, unit));
        match unit.to_ascii_lowercase().as_str() {
            "" => Some(Self::Relative(scaled(1, 1)?)),
            "%" => Some(Self::Relative(scaled(1, 100)?)),
            "em" => length(LengthUnit::Em),
            "ex" => length(LengthUnit::Ex),
            "px" => length(LengthUnit::Px),
            "in" => length(LengthUnit::In),
            "cm" => length(LengthUnit::Cm),
            "mm" => length(LengthUnit::Mm),
            "pt" => length(LengthUnit::Bp),
            "pc" => Some(Self::css(scaled(12, 1)?, LengthUnit::Bp)),
            _ => None,
        }
    }

    /// Write the thickness as a MathML `linethickness` value for a fraction
    /// in `style`. A TeX dimension is written in the CSS unit that means the
    /// same there (a physical one in points, a font-relative one in ems of
    /// the fraction's font; a negative one as `0`, MathML's meaning), and is
    /// returned for the writer to keep beside it: MathML would clear the
    /// rule by the font's gaps, not by multiples of it.
    pub(crate) fn write_mathml(
        self,
        buf: &mut String,
        style: super::style::MathStyle,
    ) -> Option<(Rational, LengthUnit)> {
        match self {
            Self::Thin => buf.push_str("thin"),
            Self::Thick => buf.push_str("thick"),
            Self::Relative(factor) => {
                factor.write_scaled_decimal(buf, 100);
                buf.push('%');
            },
            Self::Css { value, unit } => match unit {
                LengthUnit::Bp => {
                    value.write_scaled_decimal(buf, 1);
                    buf.push_str("pt");
                },
                LengthUnit::Mu => {
                    // An eighteenth of an em, to half a scaled point.
                    let per_em = Exact::integer(NOMINAL_QUAD);
                    let sp = Exact::of(value)
                        .times(Exact::of(LengthUnit::Mu.per_unit()))
                        .and_then(|em| em.times(per_em));
                    push_near(buf, sp.unwrap_or(Exact::integer(0)), Some(per_em));
                    buf.push_str("em");
                },
                LengthUnit::Em
                | LengthUnit::Ex
                | LengthUnit::Px
                | LengthUnit::In
                | LengthUnit::Cm
                | LengthUnit::Mm => Self::write_tex_length(buf, value, unit),
                _ => {
                    // In CSS points, to half a scaled point.
                    let sp = self.physical_sp().unwrap_or(Exact::integer(0));
                    push_near(buf, sp, Some(CSS_POINT));
                    buf.push_str("pt");
                },
            },
            Self::Length { value, unit } => {
                if value.num() < 0 {
                    buf.push('0');
                    return Some((value, unit));
                }
                // The TeX dimension is always kept: MathML clears a rule
                // otherwise. The visible length is the one TeX scans, to
                // half a scaled point (`0.000008in` is 72sp).
                let sp = Exact::integer(tex_sp(value, unit));
                match unit {
                    LengthUnit::Mu | LengthUnit::Em | LengthUnit::Ex => {
                        // In ems of the fraction's own font.
                        let sp = if unit == LengthUnit::Mu {
                            self.em_coefficient(style, true)
                                .and_then(|em| em.times(Exact::integer(NOMINAL_QUAD)))
                                .unwrap_or(sp)
                        } else {
                            sp
                        };
                        let per_em = style_ratio(style).times(Exact::integer(NOMINAL_QUAD));
                        push_near(buf, sp, per_em);
                        buf.push_str("em");
                    },
                    _ => {
                        // CSS points (big points), 65781.76sp each.
                        push_near(buf, sp, Some(CSS_POINT));
                        buf.push_str("pt");
                    },
                }
                return Some((value, unit));
            },
        }
        None
    }
}

/// How a format without rule thicknesses writes a fraction of `kind` with
/// `thickness`: the kind to write (no rule when the thickness draws none)
/// and what it cannot keep, after the format's name.
pub(crate) fn without_thickness(
    kind: super::FractionKind,
    thickness: Option<RuleThickness>,
) -> (super::FractionKind, Option<&'static str>) {
    use super::FractionKind;
    match thickness {
        Some(given) if !matches!(kind, FractionKind::NoBar | FractionKind::Skewed) => {
            if given.draws_rule() {
                (
                    kind,
                    Some("has no fraction rule thickness; written with the default rule"),
                )
            } else if given.is_negative() && given.clears_by_multiples() {
                (
                    FractionKind::NoBar,
                    Some(
                        "has no negative fraction rule, which TeX draws as none with a ruled fraction's shifts; written without a rule",
                    ),
                )
            } else {
                (FractionKind::NoBar, None)
            }
        },
        _ => (kind, None),
    }
}

/// Append the shortest decimal number of units of `per_unit` scaled points
/// that is within half a scaled point of `sp`, by long division.
fn push_near(buf: &mut String, sp: Exact, per_unit: Option<Exact>) {
    // units = a / b, b > 0.
    let fraction = per_unit.filter(|unit| unit.num > 0).and_then(|unit| {
        Some((
            sp.num.checked_mul(unit.den)?,
            sp.den.checked_mul(unit.num)?,
            unit,
        ))
    });
    let Some((a, b, unit)) = fraction else {
        buf.push('0');
        return;
    };
    let negative = a < 0;
    let (a, b) = (a.unsigned_abs(), b.unsigned_abs());
    let (unit_num, unit_den) = (unit.num.unsigned_abs(), unit.den.unsigned_abs());
    let mut digits = [0_u8; 16];
    // Long division to the first number of places where, rounded, the error
    // min(rest, b - rest) / (b * 10^places) units is within half a scaled
    // point: min(rest, b - rest) * 2 * unit_num < b * unit_den * 10^places.
    // Rounded a half up, carrying. In 64 bits where everything fits, as it
    // does for any length up to TeX's limit.
    macro_rules! divide {
        ($t:ty, $a:expr, $b:expr, $num:expr, $den:expr) => {{
            let (a, b): ($t, $t) = ($a, $b);
            let (mut whole, mut rest) = (a / b, a % b);
            let factor = $num.saturating_mul(2);
            let mut bound = b.saturating_mul($den);
            let mut places = 0;
            while rest.min(b - rest).saturating_mul(factor) >= bound && places < digits.len() {
                rest *= 10;
                digits[places] = (rest / b) as u8;
                rest %= b;
                places += 1;
                bound = bound.saturating_mul(10);
            }
            if rest.saturating_mul(2) >= b {
                let mut carry = true;
                for digit in digits[..places].iter_mut().rev() {
                    if *digit == 9 {
                        *digit = 0;
                    } else {
                        *digit += 1;
                        carry = false;
                        break;
                    }
                }
                if carry {
                    whole += 1;
                }
            }
            (u64::try_from(whole).unwrap_or(u64::MAX), places)
        }};
    }
    let small = (
        u64::try_from(a),
        u64::try_from(b).ok().filter(|&b| b < 1 << 59),
        u64::try_from(unit_num).ok().filter(|&n| n < 1 << 62),
        u64::try_from(unit_den),
    );
    let (whole, mut places) = match small {
        (Ok(a), Some(b), Some(num), Ok(den)) => divide!(u64, a, b, num, den),
        _ => divide!(u128, a, b, unit_num, unit_den),
    };
    while places > 0 && digits[places - 1] == 0 {
        places -= 1;
    }
    if negative && (whole != 0 || places != 0) {
        buf.push('-');
    }
    super::decimal::push_u64(buf, whole);
    if places != 0 {
        let mut text = [b'.'; 17];
        for (byte, digit) in text[1..].iter_mut().zip(&digits[..places]) {
            *byte = b'0' + digit;
        }
        // ASCII digits.
        buf.push_str(std::str::from_utf8(&text[..=places]).unwrap_or_default());
    }
}

/// The exact product of two rationals, if it fits.
pub(crate) fn product(a: Rational, b: Rational) -> Option<Rational> {
    let num = i64::from(a.num) * i64::from(b.num);
    let den = u64::from(a.den) * u64::from(b.den);
    let gcd = gcd_u64(num.unsigned_abs(), den).max(1);
    let num = i32::try_from(num / gcd as i64).ok()?;
    let den = u32::try_from(den / gcd).ok()?;
    (den != 0).then(|| Rational::new(num, den))
}

const fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_names_round_trip() {
        for unit in UNITS {
            assert_eq!(LengthUnit::from_name(unit.as_str()), Some(unit));
        }
        assert_eq!(LengthUnit::from_name("PT"), Some(LengthUnit::Pt));
        assert_eq!(LengthUnit::from_name("fil"), None);
    }

    #[test]
    fn relative_thickness() {
        assert_eq!(RuleThickness::Thin.relative(), Some(Rational::new(1, 2)));
        assert!(RuleThickness::Relative(Rational::zero()).is_zero());
        assert!(!RuleThickness::Thick.is_zero());
    }

    /// A thickness is zero when it rounds to no scaled point, as pdfTeX
    /// reads it.
    #[test]
    fn zero_is_less_than_half_a_scaled_point() {
        let tex = |text: &str| RuleThickness::parse_tex_length(text).unwrap();
        for zero in [
            "0pt",
            "0.000001pt",
            "0.5sp",
            "-0.9sp",
            "0.0000000001in",
            "0.00000001em",
        ] {
            assert!(tex(zero).is_zero(), "{zero}");
            assert!(!tex(zero).is_negative(), "{zero}");
        }
        for rule in ["0.00001pt", "1sp", "0.01mu"] {
            assert!(!tex(rule).is_zero(), "{rule}");
            assert!(tex(rule).draws_rule(), "{rule}");
        }
        assert!(tex("-1pt").is_negative());
        assert!(!tex("-1pt").draws_rule());
        let css = RuleThickness::parse_mathml("0.0000000001in").unwrap();
        assert!(css.is_zero());
    }

    #[test]
    fn decimals_are_rounded_and_trimmed() {
        for (value, text) in [
            (0.996_264, "0.99626"),
            (1.0, "1"),
            (-0.05, "-0.05"),
            // What would round to zero keeps its significant digits.
            (0.000_001, "0.000001"),
            (-0.000_004_2, "-0.0000042"),
            (0.0, "0"),
        ] {
            let mut buf = String::new();
            push_decimal(&mut buf, value);
            assert_eq!(buf, text);
        }
    }
}

#[cfg(test)]
mod tex_scan_tests {
    use super::{LengthUnit, Rational, tex_sp};

    /// The values TeX gives, from `\showthe\dimexpr`.
    /// What pdfTeX and XeTeX store for each spelling, from the digits as
    /// written.
    #[test]
    fn spellings_scan_as_tex_does() {
        let scan = |text: &str| super::scan_tex_dimen(text, super::NOMINAL_QUAD).map(|(sp, _)| sp);
        for (text, sp) in [
            ("0.00001em", 10),
            ("0.000006103515625em", 0),
            ("0.00006103515625pt", 4),
            ("-0.000001666666667em", 0),
            ("-1sp", -1),
            ("0.9999999999sp", 0),
            ("0.0000076293945312pt", 0),
            ("0.0000076293945313pt", 1),
            ("0.0000076293945312in", 0),
            ("0.000008in", 72),
            ("32768.999999999999sp", 32_768),
            ("40000.99999999999999sp", 40_000),
            ("1073741823sp", 1_073_741_823),
        ] {
            assert_eq!(scan(text), Some(sp), "{text}");
        }
        assert_eq!(scan("1.2.3pt"), None);
        // TeX's own printing of a dimension scans back exactly.
        let sizes = (0..70_000).chain((0..40).map(|k| (1_i64 << 30) - 1 - k * 104_729));
        for sp in sizes {
            for sp in [sp, -sp] {
                let mut text = String::new();
                super::push_scaled(&mut text, sp);
                text.push_str("pt");
                assert_eq!(scan(&text), Some(sp), "{text}");
            }
        }
        let mut text = String::new();
        super::push_scaled(&mut text, 9);
        assert_eq!(text, "0.00014");
    }

    /// The shortest decimal within half a scaled point, rounded and carried.
    #[test]
    fn near_spellings_are_shortest_within_half_a_point() {
        use super::{CSS_POINT, Exact, push_near};
        let pt = Some(CSS_POINT);
        let em = Some(Exact::integer(655_360));
        for (sp, per_unit, text) in [
            (Exact::integer(72), pt, "0.0011"),
            (Exact::integer(131_072), pt, "1.99253"),
            (Exact::integer(-131_072), pt, "-1.99253"),
            (Exact::integer(0), pt, "0"),
            (Exact::integer(65_540), em, "0.100006"),
            (Exact::integer(655_360), em, "1"),
            (Exact::integer(655_359), em, "0.999998"),
            (Exact::integer(1_073_741_823), em, "1638.399998"),
        ] {
            let mut buf = String::new();
            push_near(&mut buf, sp, per_unit);
            assert_eq!(buf, text);
        }
        // Each is within half a scaled point and no shorter one is.
        for sp in (0..200_000).step_by(7) {
            let mut buf = String::new();
            push_near(&mut buf, Exact::integer(sp), pt);
            let value: f64 = buf.parse().unwrap();
            assert!(
                (value * 65_781.76 - sp as f64).abs() < 0.5 + 1e-6,
                "{sp}: {buf}"
            );
        }
    }

    /// TeX stops with "Dimension too large" at 16384 whole units (but `sp`)
    /// and beyond 2^30-1 scaled points, in math units for `mu`, and its em
    /// is the current size's.
    #[test]
    fn dimensions_too_large_for_tex_are_none() {
        use super::{NOMINAL_QUAD, scan_tex_dimen, tex_quad};
        for text in [
            "16384pt",
            "-20000mu",
            "16384mu",
            "29491.1mu",
            // 1073741830sp; TeX's 1638.4em is 1073741820sp.
            "1638.400001525878906250em",
            "1073741824sp",
            "20000mm",
            "16384bp",
        ] {
            assert_eq!(scan_tex_dimen(text, NOMINAL_QUAD), None, "{text}");
        }
        for (text, sp) in [
            ("16383.99999pt", 1_073_741_823),
            ("16383.99999mu", 1_073_741_823),
            ("1638.4em", 1_073_741_820),
            ("-1pt", -65_536),
            ("1073741823sp", 1_073_741_823),
        ] {
            assert_eq!(
                scan_tex_dimen(text, NOMINAL_QUAD).map(|(sp, _)| sp),
                Some(sp),
                "{text}"
            );
        }
        // `\Huge` is 24.88pt: 800em is too large there, and 1em is its quad.
        assert_eq!(tex_quad(9), 1_630_536);
        assert_eq!(tex_quad(4), NOMINAL_QUAD);
        assert_eq!(tex_quad(0), 327_680);
        assert_eq!(scan_tex_dimen("800em", tex_quad(9)), None);
        assert!(scan_tex_dimen("800em", NOMINAL_QUAD).is_some());
        assert_eq!(
            scan_tex_dimen("1em", tex_quad(9)),
            Some((1_630_536, LengthUnit::Em))
        );
    }

    #[test]
    fn dimensions_scan_as_in_tex() {
        let cases = [
            (Rational::new(1, 1), LengthUnit::In, 4_736_286),
            (Rational::new(1, 1), LengthUnit::Cm, 1_864_679),
            (Rational::new(1, 1), LengthUnit::Mm, 186_467),
            (Rational::new(1, 1), LengthUnit::Bp, 65_781),
            (Rational::new(1, 1), LengthUnit::Pc, 786_432),
            (Rational::new(1, 1), LengthUnit::Dd, 70_124),
            (Rational::new(1, 1), LengthUnit::Cc, 841_489),
            (Rational::new(4, 10), LengthUnit::Pt, 26_214),
            (Rational::new(-3, 2), LengthUnit::Pt, -98_304),
            (Rational::new(9, 10), LengthUnit::Sp, 0),
            (Rational::new(1, 1_000_000), LengthUnit::In, 0),
            (Rational::new(5, 1_000_000), LengthUnit::Em, 0),
            (Rational::new(1, 100_000), LengthUnit::Pt, 1),
        ];
        for (value, unit, sp) in cases {
            assert_eq!(tex_sp(value, unit), sp, "{value:?} {unit:?}");
        }
    }
}
