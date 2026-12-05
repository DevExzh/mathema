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

    /// The thickness in ems of the current size: [`rendered_sp`] at the
    /// text size `size_scale` times the normal one, or, for a multiple of
    /// the default rule, that multiple of `default`.
    ///
    /// [`rendered_sp`]: Self::rendered_sp
    #[cfg(feature = "render")]
    pub(crate) fn resolve_em(
        self,
        default: f64,
        style: super::style::MathStyle,
        size_scale: f64,
    ) -> f64 {
        match self {
            Self::Length { .. } | Self::Css { .. } => self
                .rendered_sp(style, TextSize::of_scale(size_scale))
                .map_or(default, |sp| sp.as_f64() / NOMINAL_QUAD as f64),
            other => other
                .relative()
                .map_or(default, |factor| factor.as_f64() * default),
        }
    }

    /// The thickness the renderer draws in `style` at the text size `size`,
    /// in scaled points of the nominal ten-point size, exactly: what every
    /// writer spells and every marker is compared by.
    ///
    /// A TeX `em` or `ex` is TeX's scan with the quad of the size (`\Huge`'s
    /// is 24.88pt as TeX scans it); a physical TeX unit is TeX's scan; a TeX
    /// `mu` is TeX's scan of its coefficient in eighteenths of the math
    /// quad of `style` at the size. A MathML `em`, `ex` or `mu` is one of
    /// the fraction's own font, `style`'s factor of the size, exactly; a
    /// physical MathML length is exact. A multiple of the default rule is
    /// one of the font's, 0.04em of the fraction's font.
    pub(crate) fn rendered_sp(
        self,
        style: super::style::MathStyle,
        size: TextSize,
    ) -> Option<Exact> {
        let own_em = || {
            style_ratio(style)
                .times(size.ratio)?
                .times(Exact::integer(NOMINAL_QUAD))
        };
        match self {
            Self::Length { value, unit } => match unit {
                LengthUnit::Em | LengthUnit::Ex => {
                    Some(Exact::integer(tex_sp_in(value, unit, size.quad)))
                },
                LengthUnit::Mu => Exact::integer(tex_sp(value, unit))
                    .times(mu_quad_ratio(style))?
                    .times(style_ratio(style))?
                    .times(size.ratio),
                _ => Some(Exact::integer(tex_sp(value, unit))),
            },
            Self::Css { value, unit } if unit.is_font_relative() => Exact::of(value)
                .times(Exact::of(unit.per_unit()))?
                .times(own_em()?),
            Self::Css { value, unit } => Exact::of(value)
                .times(Exact::of(unit.per_unit()))?
                .times(Exact::integer(NOMINAL_QUAD)),
            other => Exact::of(other.relative()?)
                .times(Exact { num: 1, den: 25 })?
                .times(own_em()?),
        }
    }

    /// Whether TeX can hold the TeX dimension at the text size `size`, in
    /// its own unit ([`tex_dimen_in`]); anything else is no TeX dimension.
    pub(crate) fn fits_tex(self, size: TextSize) -> bool {
        match self {
            Self::Length { value, unit } => tex_dimen_in(value, unit, size.quad).is_some(),
            _ => false,
        }
    }

    /// Whether the TeX dimension `self`, kept beside a MathML
    /// `linethickness` of `visible` for a fraction in `style` at the text
    /// size `size`, only refines it. Either both draw no rule (a negative
    /// TeX dimension keeps a ruled fraction's shifts where MathML has none),
    /// or both are lengths of the same kind, physical or font-relative, and
    /// the same: the length the marker's digits name is the visible one
    /// exactly (`0.1in` beside `9.6px`), or what the renderer draws of it
    /// ([`rendered_sp`](Self::rendered_sp), TeX's scan) is less than half a
    /// scaled point from the visible one, as the MathML writer spells it.
    /// A marker never brings a rule the visible value does not draw, nor
    /// takes one away.
    pub(crate) fn refines(
        self,
        visible: Self,
        style: super::style::MathStyle,
        size: TextSize,
    ) -> bool {
        let Self::Length { value, unit } = self else {
            return false;
        };
        if !self.draws_rule() || !visible.draws_rule() {
            return !self.draws_rule() && !visible.draws_rule();
        }
        let Self::Css { unit: shown, .. } = visible else {
            return false;
        };
        if unit.is_font_relative() != shown.is_font_relative() {
            return false;
        }
        let Some(shown) = visible.rendered_sp(style, size) else {
            return false;
        };
        // The length the digits name: TeX's em of the text font at the size,
        // its math unit an eighteenth of the math quad, exactly.
        let named = Exact::of(value)
            .times(Exact::of(unit.per_unit()))
            .and_then(|em| match unit {
                LengthUnit::Em | LengthUnit::Ex => em.times(size.ratio),
                LengthUnit::Mu => em
                    .times(mu_quad_ratio(style))?
                    .times(style_ratio(style))?
                    .times(size.ratio),
                _ => Some(em),
            })
            .and_then(|em| em.times(Exact::integer(NOMINAL_QUAD)));
        // 2 |a - shown| compared with `limit` (0: equal; 1: below half).
        let within = |a: Exact, half: bool| {
            a.num
                .checked_mul(shown.den)
                .zip(shown.num.checked_mul(a.den))
                .and_then(|(a, b)| a.checked_sub(b))
                .and_then(|difference| difference.checked_mul(2))
                .zip(a.den.checked_mul(shown.den))
                .is_some_and(|(difference, den)| {
                    if half {
                        difference.abs() < den
                    } else {
                        difference == 0
                    }
                })
        };
        named.is_some_and(|named| within(named, false))
            || self
                .rendered_sp(style, size)
                .is_some_and(|drawn| within(drawn, true))
    }
}

/// The text size a rule is drawn at: its ratio to the normal size, exactly,
/// and TeX's em there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TextSize {
    ratio: Exact,
    quad: i64,
}

impl TextSize {
    /// The normal size.
    #[cfg(feature = "render")]
    pub(crate) const NORMAL: Self = Self {
        ratio: Exact { num: 1, den: 1 },
        quad: NOMINAL_QUAD,
    };

    /// The size of the text-size declaration `size` (`\tiny` 0 … `\Huge`
    /// 9, an index past the last read as `\Huge`).
    pub(crate) fn declared(size: u8) -> Self {
        let sizes = super::SIZE_SCALE_PER_MILLE;
        let per_mille = sizes[usize::from(size).min(sizes.len() - 1)];
        Self {
            ratio: Exact {
                num: i128::from(per_mille),
                den: 1000,
            },
            quad: tex_quad(size),
        }
    }

    /// The size `per_mille` thousandths of the normal one: a declaration's
    /// where it is one, otherwise that ratio with the em of that size to the
    /// nearest scaled point.
    pub(crate) fn per_mille(per_mille: u16) -> Self {
        if let Some(index) = super::SIZE_SCALE_PER_MILLE
            .iter()
            .position(|&declared| declared == per_mille)
        {
            return Self::declared(index as u8);
        }
        let ratio = Exact {
            num: i128::from(per_mille),
            den: 1000,
        };
        Self {
            ratio,
            quad: (i64::from(per_mille) * NOMINAL_QUAD + 500) / 1000,
        }
    }

    /// The size `scale` times the normal one: a declaration's where it is
    /// one, otherwise `scale` exactly (as the binary fraction it is), with
    /// the em of that size to the nearest scaled point.
    #[cfg(feature = "render")]
    pub(crate) fn of_scale(scale: f64) -> Self {
        if let Some(index) = super::SIZE_SCALE_PER_MILLE
            .iter()
            .position(|&per_mille| (f64::from(per_mille) / 1000.0 - scale).abs() < 1e-9)
        {
            return Self::declared(index as u8);
        }
        let Some(ratio) = Exact::from_f64(scale) else {
            return Self::NORMAL;
        };
        let quad = ratio
            .times(Exact::integer(NOMINAL_QUAD))
            .and_then(|quad| i64::try_from(quad.nearest()).ok())
            .unwrap_or(NOMINAL_QUAD);
        Self { ratio, quad }
    }
}

impl LengthUnit {
    /// Whether the unit is relative to a font (`em`, `ex`, `mu`).
    pub(crate) const fn is_font_relative(self) -> bool {
        matches!(self, Self::Em | Self::Ex | Self::Mu)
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
    // TeX's decimal point is `.` or `,` (TeX: The Program, §448).
    let (whole, fraction) = decimal.split_once(['.', ',']).unwrap_or((decimal, ""));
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

/// The value of a TeX dimension's unsigned `decimal` digits in `unit`: the
/// decimal as written, unless reducing it to a bounded fraction changed what
/// TeX scans from it (`0.9999999999sp` would become 1sp, where TeX reads
/// 0sp), in which case TeX's coefficient ([`tex_scanned`]). `None` where
/// neither fits.
pub(crate) fn tex_digits(decimal: &str, negative: bool, unit: LengthUnit) -> Option<Rational> {
    let sign = Rational::new(if negative { -1 } else { 1 }, 1);
    let scanned = tex_scanned(decimal, negative, unit);
    // TeX keeps the whole part and the fraction to 2^-16 (none in `sp`),
    // whatever the unit multiplies them by.
    let kept = |value: Rational| {
        tex_sp(
            value,
            if unit == LengthUnit::Sp {
                unit
            } else {
                LengthUnit::Pt
            },
        )
    };
    match Rational::from_scaled_decimal(decimal, sign) {
        Some(value) if scanned.is_none_or(|scanned| kept(value) == kept(scanned)) => Some(value),
        _ => scanned,
    }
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

/// TeX's em in scaled points under the text-size declaration `size`
/// (`\tiny` 0 … `\Huge` 9): its point size (`\Huge` is 24.88pt) as TeX
/// scans it.
pub(crate) fn tex_quad(size: u8) -> i64 {
    let sizes = super::SIZE_SCALE_PER_MILLE;
    let per_mille = sizes[usize::from(size).min(sizes.len() - 1)];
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

/// [`tex_dimen_in`] of a dimension as written (`-0.5em`, `1truein`), with
/// its unit; `None` unless the whole text is one dimension.
pub(crate) fn scan_tex_dimen(text: &str, quad: i64) -> Option<(i64, LengthUnit)> {
    let (dimen, unit) = whole_tex_dimen(text)?;
    let value = tex_scanned(&dimen.decimal, dimen.negative, unit)?;
    Some((tex_dimen_in(value, unit, quad)?, unit))
}

/// `text` as one TeX dimension with a unit and nothing after it, the unit
/// named as [`LengthUnit::from_name`] names it.
fn whole_tex_dimen(text: &str) -> Option<(TexDimen<'_>, LengthUnit)> {
    let dimen = split_tex_dimen(text, true, false)?;
    let unit = LengthUnit::from_name(dimen.unit?)?;
    tex_space(dimen.rest).is_empty().then_some((dimen, unit))
}

/// A TeX `<dimen>` spelled at the start of some text, split as TeX's
/// `scan_dimen` reads it (TeX: The Program, §448-§458).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TexDimen<'a> {
    /// An odd number of `-` signs.
    pub(crate) negative: bool,
    /// The unsigned coefficient in decimal digits, with `.` as its decimal
    /// point: borrowed as written unless written with `,`, as a lone point
    /// or as an octal, hexadecimal or character constant.
    pub(crate) decimal: std::borrow::Cow<'a, str>,
    /// The unit's lower-case name, if a unit follows: one of TeX's physical
    /// units, `em`, `ex`, `mu` or pdfTeX's `px`.
    pub(crate) unit: Option<&'static str>,
    /// Whether the unit came after the keyword `true`.
    pub(crate) true_unit: bool,
    /// What follows the unit (or the coefficient, without one).
    pub(crate) rest: &'a str,
}

/// Skip the spaces TeX skips before a sign, a keyword or a unit.
pub(crate) fn tex_space(text: &str) -> &str {
    text.trim_start_matches([' ', '\t', '\n', '\r'])
}

/// The keyword `word` (ASCII case-insensitive, as TeX's `scan_keyword`) at
/// the start of `text`, after spaces; what follows it.
pub(crate) fn tex_keyword<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let text = tex_space(text);
    let (head, rest) = text.split_at_checked(word.len())?;
    head.eq_ignore_ascii_case(word).then_some(rest)
}

/// The two-letter unit at the start of `text`, in any case: with
/// `after_true`, only one TeX multiplies after `true` (§458), not `em`,
/// `ex` or pdfTeX's `px`, which it takes as internal dimensions, nor `mu`.
fn two_letter_unit(text: &str, after_true: bool) -> Option<(&'static str, &str)> {
    let (head, rest) = text.split_at_checked(2)?;
    let [a, b] = head.as_bytes() else {
        return None;
    };
    let name = match [a.to_ascii_lowercase(), b.to_ascii_lowercase()] {
        [b'p', b't'] => "pt",
        [b'p', b'c'] => "pc",
        [b'i', b'n'] => "in",
        [b'b', b'p'] => "bp",
        [b'c', b'm'] => "cm",
        [b'm', b'm'] => "mm",
        [b'd', b'd'] => "dd",
        [b'c', b'c'] => "cc",
        [b'n', b'd'] => "nd",
        [b'n', b'c'] => "nc",
        [b's', b'p'] => "sp",
        [b'e', b'm'] if !after_true => "em",
        [b'e', b'x'] if !after_true => "ex",
        [b'm', b'u'] if !after_true => "mu",
        [b'p', b'x'] if !after_true => "px",
        _ => return None,
    };
    Some((name, rest))
}

/// The unit at the start of `text` (after spaces): `true` and a physical
/// unit, or any unit; its name, whether `true` preceded it, and the rest.
pub(crate) fn tex_unit(text: &str) -> Option<(&'static str, bool, &str)> {
    let text = tex_space(text);
    // TeX takes `em`, `ex` (and pdfTeX's `px`) before `true`, so `true em`
    // is an illegal unit, as `true mu` is.
    if text.starts_with(['t', 'T'])
        && let Some(after) = tex_keyword(text, "true")
        && let Some((name, rest)) = two_letter_unit(tex_space(after), true)
    {
        return Some((name, true, rest));
    }
    two_letter_unit(text, false).map(|(name, rest)| (name, false, rest))
}

/// An infinite unit at the start of `text`: `fil` and up to two more
/// `l`s, each after optional spaces, as TeX's keywords are (§454).
fn tex_fil(text: &str) -> Option<(&'static str, bool, &str)> {
    let mut rest = tex_keyword(text, "fil")?;
    let mut order = 0;
    while order < 2
        && let Some(after) = tex_keyword(rest, "l")
    {
        rest = after;
        order += 1;
    }
    Some((["fil", "fill", "filll"][order], false, rest))
}

/// Split the TeX dimension at the start of `text`: spaces and signs, a
/// coefficient and an optional unit (TeX: The Program, §448-§458). With
/// `tex_forms`, the coefficient may also be written as TeX alone reads
/// it: with a decimal comma (`0,5pt`), as a lone point (`.pt`), or as an
/// octal (`'17pt`), hexadecimal (`"Apt`) or character (`` `Apt ``)
/// constant; such a coefficient needs a unit after it, and without one the
/// text is split as without `tex_forms`. With `fil`, as in the stretch and
/// shrink of glue, the unit may also be `fil`, `fill` or `filll` (§454).
/// `None` without a coefficient. A constant too big for TeX ("Number too
/// big") is 2^31, which no dimension can be.
pub(crate) fn split_tex_dimen(text: &str, tex_forms: bool, fil: bool) -> Option<TexDimen<'_>> {
    use std::borrow::Cow;
    let mut number = tex_space(text);
    let mut negative = false;
    while let Some(&sign @ (b'-' | b'+')) = number.as_bytes().first() {
        negative ^= sign == b'-';
        number = tex_space(&number[1..]);
    }
    let dimen = |decimal, rest| with_unit(negative, decimal, rest, fil);
    let plain = tex_decimal(number, false);
    // The forms `tex_forms` adds start with a constant's mark, a comma or
    // a lone point, or put a comma after the digits.
    if let Some((decimal, rest)) = plain
        && !(tex_forms && rest.starts_with(','))
    {
        return Some(dimen(Cow::Borrowed(decimal), rest));
    }
    if tex_forms {
        let extended = tex_constant(number)
            .or_else(|| {
                let (decimal, rest) = tex_decimal(number, true)?;
                // The forms `tex_forms` adds: a comma or a lone point.
                let plain = tex_decimal(number, false)
                    .is_some_and(|(plain, _)| plain.len() == decimal.len());
                (!plain).then(|| (Cow::Owned(decimal.replace(',', ".")), rest))
            })
            .map(|(decimal, rest)| dimen(decimal, rest))
            .filter(|dimen| dimen.unit.is_some());
        if extended.is_some() {
            return extended;
        }
    }
    let (decimal, rest) = plain?;
    Some(dimen(Cow::Borrowed(decimal), rest))
}

/// A dimension of the coefficient `decimal` and the unit, if any, at the
/// start of `rest`.
fn with_unit<'a>(
    negative: bool,
    decimal: std::borrow::Cow<'a, str>,
    rest: &'a str,
    fil: bool,
) -> TexDimen<'a> {
    let unit = fil
        .then(|| tex_fil(rest))
        .flatten()
        .or_else(|| tex_unit(rest));
    let (unit, true_unit, rest) = match unit {
        Some((unit, true_unit, rest)) => (Some(unit), true_unit, rest),
        None => (None, false, rest),
    };
    TexDimen {
        negative,
        decimal,
        unit,
        true_unit,
        rest,
    }
}

/// A decimal constant (§452): digits, then a point (or, with `comma`, a
/// comma) and more digits. Without `comma` it needs a digit; with it, a
/// lone point is TeX's zero.
fn tex_decimal(text: &str, comma: bool) -> Option<(&str, &str)> {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let whole = digits(text);
    let mut end = whole;
    let mut fraction = 0;
    let point = text.as_bytes().get(end);
    if point == Some(&b'.') || (comma && point == Some(&b',')) {
        end += 1;
        fraction = digits(&text[end..]);
        end += fraction;
    }
    let scanned = if comma { end > 0 } else { whole + fraction > 0 };
    scanned.then(|| text.split_at(end))
}

/// A constant past TeX's 2^31-1, as [`tex_constant`] gives one: too large
/// for any dimension, as TeX's "Number too big" is.
const TOO_BIG: u32 = 1 << 31;

/// An octal (`'17`), hexadecimal (`"1F`) or character (`` `a ``, `` `\a ``)
/// constant (§442-§445) in decimal digits, and the rest of `text`. TeX
/// takes no decimal fraction after one.
fn tex_constant(text: &str) -> Option<(std::borrow::Cow<'_, str>, &str)> {
    let (value, rest) = match text.as_bytes().first()? {
        b'`' => {
            let after = &text[1..];
            // An ASCII character, or a control symbol or one-letter control
            // word naming one.
            let (ch, rest) = match after.as_bytes() {
                [b'\\', ch, ..] if ch.is_ascii() && !ch.is_ascii_control() => {
                    let rest = &after[2..];
                    if ch.is_ascii_alphabetic()
                        && rest.starts_with(|c: char| c.is_ascii_alphabetic())
                    {
                        return None;
                    }
                    (*ch, rest)
                },
                [ch, ..] if ch.is_ascii() && !ch.is_ascii_control() && *ch != b'\\' => {
                    (*ch, &after[1..])
                },
                _ => return None,
            };
            (u32::from(ch), rest)
        },
        &radix @ (b'\'' | b'"') => {
            let (radix, is_digit): (u32, fn(&u8) -> bool) = if radix == b'"' {
                // TeX's hexadecimal digits are upper case.
                (16, |b| b.is_ascii_digit() || (b'A'..=b'F').contains(b))
            } else {
                (8, |b| (b'0'..=b'7').contains(b))
            };
            let after = &text[1..];
            let len = after.bytes().take_while(is_digit).count();
            if len == 0 {
                return None;
            }
            // Past 2^31-1, TeX's "Number too big" (and then "Dimension
            // too large"): saturated, so the dimension is too large too.
            let value = u32::from_str_radix(&after[..len], radix).unwrap_or(u32::MAX);
            (value, &after[len..])
        },
        _ => return None,
    };
    let value = value.min(TOO_BIG);
    Some((std::borrow::Cow::Owned(value.to_string()), rest))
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

    /// A finite `value` exactly, as the binary fraction it is.
    #[cfg(feature = "render")]
    pub(crate) fn from_f64(value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        if value == 0.0 {
            return Some(Self::integer(0));
        }
        let bits = value.to_bits();
        let exponent = ((bits >> 52) & 0x7ff) as i32;
        let fraction = i128::from(bits & ((1 << 52) - 1));
        let (mantissa, exponent) = if exponent == 0 {
            (fraction, -1074)
        } else {
            (fraction | (1 << 52), exponent - 1075)
        };
        let mantissa = if value < 0.0 { -mantissa } else { mantissa };
        if exponent >= 0 {
            Some(Self {
                num: mantissa.checked_mul(1_i128.checked_shl(exponent as u32)?)?,
                den: 1,
            })
        } else {
            let shift = (-exponent) as u32;
            // Small binary fractions reduce; anything finer is no size.
            let zeros = mantissa.trailing_zeros().min(shift);
            let shift = shift - zeros;
            (shift < 120).then(|| Self {
                num: mantissa >> zeros,
                den: 1 << shift,
            })
        }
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

    pub(crate) fn signum(self) -> i128 {
        self.num.signum()
    }

    /// For drawing, not for comparing.
    #[cfg(feature = "render")]
    pub(crate) fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    pub(crate) fn floor(self) -> i128 {
        self.num.div_euclid(self.den)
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
    /// it: a decimal number and a unit (`px` the CSS pixel), with the value
    /// TeX scans from the digits as written ([`tex_digits`]).
    pub(crate) fn parse_tex_length(text: &str) -> Option<Self> {
        let (dimen, unit) = whole_tex_dimen(text)?;
        Some(Self::length(
            tex_digits(&dimen.decimal, dimen.negative, unit)?,
            unit,
        ))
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
    /// in `style` at the text size `size`. A TeX dimension is written as the
    /// width the renderer draws ([`rendered_sp`](Self::rendered_sp)) in the
    /// CSS unit of its kind (a physical one in points, a font-relative one in
    /// ems of the fraction's font; a negative one as `0`, MathML's meaning),
    /// and is returned for the writer to keep beside it: MathML would clear
    /// the rule by the font's gaps, not by multiples of it.
    pub(crate) fn write_mathml(
        self,
        buf: &mut String,
        style: super::style::MathStyle,
        size: TextSize,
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
                LengthUnit::Em
                | LengthUnit::Ex
                | LengthUnit::Px
                | LengthUnit::In
                | LengthUnit::Cm
                | LengthUnit::Mm => Self::write_tex_length(buf, value, unit),
                // An eighteenth of an em, or a physical unit CSS lacks: what
                // is drawn, to half a scaled point.
                _ => self.write_rendered(buf, style, size),
            },
            Self::Length { value, unit } => {
                if value.num() < 0 {
                    buf.push('0');
                } else {
                    // The TeX dimension is always kept: MathML clears a rule
                    // otherwise. The visible length is the one drawn
                    // (`0.000008in` is 72sp, `\Huge`'s 100ex 70276100sp).
                    self.write_rendered(buf, style, size);
                }
                return Some((value, unit));
            },
        }
        None
    }

    /// Write [`rendered_sp`](Self::rendered_sp) as the shortest MathML
    /// length within half a scaled point of it: in ems of the fraction's own
    /// font for a font-relative length, in CSS points otherwise.
    fn write_rendered(self, buf: &mut String, style: super::style::MathStyle, size: TextSize) {
        let sp = self.rendered_sp(style, size).unwrap_or(Exact::integer(0));
        let font_relative = match self {
            Self::Length { unit, .. } | Self::Css { unit, .. } => unit.is_font_relative(),
            _ => true,
        };
        if font_relative {
            let per_em = style_ratio(style)
                .times(size.ratio)
                .and_then(|ratio| ratio.times(Exact::integer(NOMINAL_QUAD)));
            push_near(buf, sp, per_em);
            buf.push_str("em");
        } else {
            push_near(buf, sp, Some(CSS_POINT));
            buf.push_str("pt");
        }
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
    // units = a / b. Rounded at `places` decimals the error is
    // min(rest, b - rest) / (b 10^places) units, which is less than half a
    // scaled point where 2 min(rest, b - rest) < sp.den unit.den 10^places
    // (b is sp.den unit.num).
    let Some(unit) = per_unit.filter(|unit| unit.num > 0) else {
        buf.push('0');
        return;
    };
    let mut digits = [0_u8; 16];
    // A whole number of scaled points in a unit of small terms, as every
    // TeX dimension is: in 64 bits, with no checks.
    if sp.den == 1
        && let (Ok(n), Ok(num), Ok(den)) = (
            i32::try_from(sp.num),
            u32::try_from(unit.num),
            u16::try_from(unit.den),
        )
    {
        let a = u64::from(n.unsigned_abs()) * u64::from(den);
        let (whole, places) = near_digits(a, u64::from(num), u64::from(den), &mut digits);
        return push_digits(buf, n < 0, whole, &digits[..places]);
    }
    let fraction = Some(unit).and_then(|unit| {
        Some((
            sp.num.checked_mul(unit.den)?,
            sp.den.checked_mul(unit.num)?,
            sp.den.checked_mul(unit.den)?,
        ))
    });
    let Some((a, b, bound)) = fraction else {
        buf.push('0');
        return;
    };
    let negative = a < 0;
    let (a, b, bound) = (a.unsigned_abs(), b.unsigned_abs(), bound.unsigned_abs());
    // In 64 bits where everything fits.
    let (whole, places) = match (u64::try_from(a), u64::try_from(b), u64::try_from(bound)) {
        (Ok(a), Ok(b), Ok(bound)) if b < 1 << 59 => near_digits(a, b, bound, &mut digits),
        _ => near_digits(a, b, bound, &mut digits),
    };
    push_digits(buf, negative, whole, &digits[..places]);
}

/// Append a decimal of `whole` and the decimal `digits` after it, with the
/// sign where it is not zero.
fn push_digits(buf: &mut String, negative: bool, whole: u128, digits: &[u8]) {
    // The sign, 20 digits of a u64 (no length has more), the point and 16
    // decimals.
    let mut text = [0_u8; 38];
    let mut at = 21;
    let mut rest = u64::try_from(whole).unwrap_or(u64::MAX);
    loop {
        at -= 1;
        text[at] = b'0' + (rest % 10) as u8;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    if negative && (whole != 0 || !digits.is_empty()) {
        at -= 1;
        text[at] = b'-';
    }
    let mut end = 21;
    if !digits.is_empty() {
        text[end] = b'.';
        end += 1;
        for &digit in digits {
            text[end] = b'0' + digit;
            end += 1;
        }
    }
    // ASCII.
    buf.push_str(std::str::from_utf8(&text[at..end]).unwrap_or_default());
}

/// The whole part of `a / b` and its first decimals, by long division, to
/// the first number of places where rounding (a half up, carried) is
/// within `bound` ([`push_near`]); trailing zeros dropped.
fn near_digits<T>(a: T, b: T, bound: T, digits: &mut [u8; 16]) -> (u128, usize)
where
    T: Copy
        + Ord
        + Into<u128>
        + From<u8>
        + std::ops::Div<Output = T>
        + std::ops::Rem<Output = T>
        + std::ops::Sub<Output = T>
        + std::ops::Mul<Output = T>
        + std::ops::Add<Output = T>,
{
    let (ten, two) = (T::from(10), T::from(2));
    let (whole, mut rest) = (a / b, a % b);
    let mut whole: u128 = whole.into();
    // bound 10^places, saturated: once past 2b it holds whatever follows.
    let mut bound = bound;
    let cap = b * two;
    let mut places = 0;
    while two * rest.min(b - rest) >= bound.min(cap) && places < digits.len() {
        let next = rest * ten;
        digits[places] = (next / b).into() as u8;
        rest = next % b;
        places += 1;
        bound = if bound >= cap { cap } else { bound * ten };
    }
    if two * rest >= b {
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
    while places > 0 && digits[places - 1] == 0 {
        places -= 1;
    }
    (whole, places)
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

    /// What pdfTeX 1.40 stores (`\number`) for each spelling: every unit
    /// TeX multiplies, with and without `true`, and a decimal comma.
    #[test]
    fn units_scan_as_pdftex_does() {
        const PDFTEX: &str = "
            1pt 65536
            1truept 65536
            1pc 786432
            1truepc 786432
            1in 4736286
            1truein 4736286
            1bp 65781
            1truebp 65781
            1cm 1864679
            1truecm 1864679
            1mm 186467
            1truemm 186467
            1dd 70124
            1truedd 70124
            1cc 841489
            1truecc 841489
            1nd 69925
            1truend 69925
            1nc 839105
            1truenc 839105
            1sp 1
            1truesp 1
            0.3pt 19661
            0.3truept 19661
            0.3pc 235932
            0.3truepc 235932
            0.3in 1420900
            0.3truein 1420900
            0.3bp 19734
            0.3truebp 19734
            0.3cm 559409
            0.3truecm 559409
            0.3mm 55940
            0.3truemm 55940
            0.3dd 21037
            0.3truedd 21037
            0.3cc 252449
            0.3truecc 252449
            0.3nd 20977
            0.3truend 20977
            0.3nc 251734
            0.3truenc 251734
            0.3sp 0
            0.3truesp 0
            7.77pt 509215
            7.77truept 509215
            7.77pc 6110580
            7.77truepc 6110580
            7.77in 36800968
            7.77truein 36800968
            7.77bp 511124
            7.77truebp 511124
            7.77cm 14488570
            7.77truecm 14488570
            7.77mm 1448857
            7.77truemm 1448857
            7.77dd 544864
            7.77truedd 544864
            7.77cc 6538373
            7.77truecc 6538373
            7.77nd 543321
            7.77truend 543321
            7.77nc 6519855
            7.77truenc 6519855
            7.77sp 7
            7.77truesp 7
            -2.5pt -163840
            -2.5truept -163840
            -2.5pc -1966080
            -2.5truepc -1966080
            -2.5in -11840716
            -2.5truein -11840716
            -2.5bp -164454
            -2.5truebp -164454
            -2.5cm -4661699
            -2.5truecm -4661699
            -2.5mm -466169
            -2.5truemm -466169
            -2.5dd -175310
            -2.5truedd -175310
            -2.5cc -2103722
            -2.5truecc -2103722
            -2.5nd -174813
            -2.5truend -174813
            -2.5nc -2097764
            -2.5truenc -2097764
            -2.5sp -2
            -2.5truesp -2
            123.456pt 8090812
            123.456truept 8090812
            123.456pc 97089744
            123.456truepc 97089744
            123.456in 584722983
            123.456truein 584722983
            123.456bp 8121152
            123.456truebp 8121152
            123.456cm 230205898
            123.456truecm 230205898
            123.456mm 23020589
            123.456truemm 23020589
            123.456dd 8657238
            123.456truedd 8657238
            123.456cc 103886865
            123.456truecc 103886865
            123.456nd 8632719
            123.456truend 8632719
            123.456nc 103592639
            123.456truenc 103592639
            123.456sp 123
            123.456truesp 123
            0,25pt 16384
            0,25truept 16384
            0,25pc 196608
            0,25truepc 196608
            0,25in 1184071
            0,25truein 1184071
            0,25bp 16445
            0,25truebp 16445
            0,25cm 466169
            0,25truecm 466169
            0,25mm 46616
            0,25truemm 46616
            0,25dd 17531
            0,25truedd 17531
            0,25cc 210372
            0,25truecc 210372
            0,25nd 17481
            0,25truend 17481
            0,25nc 209776
            0,25truenc 209776
            0,25sp 0
            0,25truesp 0
        ";
        for line in PDFTEX
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
        {
            let (text, sp) = line.split_once(' ').unwrap();
            let sp: i64 = sp.parse().unwrap();
            assert_eq!(
                super::scan_tex_dimen(text, super::NOMINAL_QUAD).map(|(sp, _)| sp),
                Some(sp),
                "{text}"
            );
        }
    }

    /// TeX's `<dimen>` syntax (TeX: The Program, §448-§458) as pdfTeX reads
    /// it: signs and spaces, a decimal point or comma, constants, `true`,
    /// keywords in any case.
    #[test]
    fn dimensions_split_as_tex_reads_them() {
        use super::split_tex_dimen;
        let split = |text| {
            split_tex_dimen(text, true, false).map(|dimen| {
                (
                    dimen.negative,
                    dimen.decimal.into_owned(),
                    dimen.unit,
                    dimen.rest,
                )
            })
        };
        let some = |negative, decimal: &str, unit, rest| {
            Some((negative, decimal.to_owned(), Some(unit), rest))
        };
        assert_eq!(split("1truein"), some(false, "1", "in", ""));
        assert_eq!(split(" 2 true pt x"), some(false, "2", "pt", " x"));
        assert_eq!(split("-.5TrueCM"), some(true, ".5", "cm", ""));
        assert_eq!(split("0,5pt"), some(false, "0.5", "pt", ""));
        assert_eq!(split(",5pt"), some(false, ".5", "pt", ""));
        assert_eq!(split(".pt"), some(false, ".", "pt", ""));
        assert_eq!(split(",pt"), some(false, ".", "pt", ""));
        assert_eq!(split("1.PT"), some(false, "1.", "pt", ""));
        assert_eq!(split("- + - 1pt"), some(false, "1", "pt", ""));
        assert_eq!(split("+-1 pt"), some(true, "1", "pt", ""));
        assert_eq!(split("--1pt"), some(false, "1", "pt", ""));
        assert_eq!(split("'17pt"), some(false, "15", "pt", ""));
        assert_eq!(split("\"1Fpt"), some(false, "31", "pt", ""));
        assert_eq!(split("`Apt"), some(false, "65", "pt", ""));
        assert_eq!(split("``pt"), some(false, "96", "pt", ""));
        assert_eq!(split("`\\%pt"), some(false, "37", "pt", ""));
        assert_eq!(split("`\\A pt"), some(false, "65", "pt", ""));
        assert_eq!(split("1 true sp"), some(false, "1", "sp", ""));
        assert_eq!(split("2px"), some(false, "2", "px", ""));
        assert!(split_tex_dimen("1 TRUE PT", true, false).unwrap().true_unit);
        // `true` cannot precede `em`, `ex`, `px` or `mu`: TeX's "Illegal
        // unit of measure", the number without a unit.
        for text in ["1 true em", "1trueex", "1truepx", "1truemu"] {
            let dimen = split_tex_dimen(text, true, false).unwrap();
            assert_eq!((dimen.unit, dimen.rest), (None, &text[1..]), "{text}");
        }
        // A form only TeX reads needs a unit; without one the number is
        // read as before, up to the comma or point.
        assert_eq!(split("1,5"), Some((false, "1".to_owned(), None, ",5")));
        assert_eq!(split("1,5x"), Some((false, "1".to_owned(), None, ",5x")));
        for text in [".", ",", "'8pt", "\"apt", "`\\alpha pt", "'", "\"", "pt"] {
            assert_eq!(split(text), None, "{text}");
        }
        // TeX takes no decimal fraction after a constant.
        assert_eq!(split("\"A.5pt"), None);
        // "Number too big": too large for any dimension.
        for text in ["\"80000000sp", "\"FFFFFFFFFsp", "'20000000000sp"] {
            assert_eq!(split(text), some(false, "2147483648", "sp", ""), "{text}");
            assert_eq!(super::scan_tex_dimen(text, super::NOMINAL_QUAD), None);
        }
        assert_eq!(split("\"7FFFFFFFsp"), some(false, "2147483647", "sp", ""));
        // Infinite glue, its `l`s keywords after spaces (`1fil l` is fill).
        let fil = |text| split_tex_dimen(text, true, true).and_then(|dimen| dimen.unit);
        assert_eq!(fil("1fil"), Some("fil"));
        assert_eq!(fil("-1 FILL"), Some("fill"));
        assert_eq!(fil("1fil l"), Some("fill"));
        assert_eq!(fil("1fillll"), Some("filll"));
        assert_eq!(fil("1 true fil"), None);
        assert_eq!(split("1fil"), Some((false, "1".to_owned(), None, "fil")));
    }

    /// TeX's decimal point is `.` or `,`.
    #[test]
    fn a_decimal_comma_scans_as_a_point() {
        use super::{RuleThickness, tex_scanned};
        assert_eq!(
            tex_scanned("0,5", false, LengthUnit::Pt),
            tex_scanned("0.5", false, LengthUnit::Pt)
        );
        assert_eq!(
            tex_scanned("1,9", true, LengthUnit::Sp),
            Some(Rational::new(-1, 1))
        );
        assert_eq!(tex_scanned("1,2,3", false, LengthUnit::Pt), None);
        assert_eq!(
            RuleThickness::parse_tex_length("0,5pt"),
            RuleThickness::parse_tex_length("0.5pt")
        );
        assert_eq!(
            RuleThickness::parse_tex_length("1 true in"),
            RuleThickness::parse_tex_length("1in")
        );
        assert_eq!(RuleThickness::parse_tex_length("1pt x"), None);
        assert_eq!(RuleThickness::parse_tex_length("1"), None);
    }
}
