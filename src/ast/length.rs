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
/// the font's default rule. A barless fraction (`\atop`, `\binom`, a zero
/// `\genfrac` or `\above` thickness, `linethickness="0"`) is
/// [`FractionKind::NoBar`](super::FractionKind::NoBar) with no thickness:
/// readers never produce a zero thickness. A zero one a caller sets draws no
/// rule and lays the fraction out as `\atop`, as TeX does for `\above 0pt`; a
/// negative one draws no rule either, but keeps the ruled fraction's shifts.
/// `NoBar` and [`FractionKind::Skewed`](super::FractionKind::Skewed)
/// ignore a thickness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum RuleThickness {
    /// A length, such as `0.8pt`, `.1em` or MathML's `2px`.
    Length {
        /// The number of units.
        value: Rational,
        /// The unit.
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

/// The default fraction rule of Latin Modern Math and KaTeX, in TeX points
/// at the nominal ten-point size.
const DEFAULT_RULE_PT: Rational = Rational { num: 2, den: 5 };

impl RuleThickness {
    /// A thickness of `value` units.
    #[must_use]
    pub const fn length(value: Rational, unit: LengthUnit) -> Self {
        Self::Length { value, unit }
    }

    /// Whether the thickness is zero, so that no rule is drawn.
    #[must_use]
    pub const fn is_zero(self) -> bool {
        match self {
            Self::Length { value, .. } | Self::Relative(value) => value.num == 0,
            Self::Thin | Self::Thick => false,
        }
    }

    /// The thickness as a multiple of the default rule, for those that are
    /// one.
    #[must_use]
    pub fn relative(self) -> Option<Rational> {
        match self {
            Self::Relative(factor) => Some(factor),
            Self::Thin => Some(Rational { num: 1, den: 2 }),
            Self::Thick => Some(Rational { num: 2, den: 1 }),
            Self::Length { .. } => None,
        }
    }

    /// A thickness relative to the default rule as TeX points at the
    /// nominal ten-point text size (the default rule is 0.4pt), or `None`
    /// if the product does not fit a [`Rational`].
    pub(crate) fn relative_points(factor: Rational) -> Option<Rational> {
        product(factor, DEFAULT_RULE_PT)
    }

    /// The thickness in ems of the current size.
    ///
    /// `default` is the default rule thickness there, `size_scale` the
    /// current text-size factor (an em is the text font's quad, a point is
    /// absolute) and `mu_em` the ems of one 18th of the current math quad
    /// per `mu`.
    #[cfg(feature = "render")]
    pub(crate) fn resolve_em(
        self,
        default: f64,
        style: super::style::MathStyle,
        size_scale: f64,
    ) -> f64 {
        use super::SpaceBasis;
        match self {
            Self::Length { value, unit } => {
                let em = value.as_f64() * unit.per_unit().as_f64();
                let basis = match unit {
                    LengthUnit::Em | LengthUnit::Ex => SpaceBasis::TextEm,
                    LengthUnit::Mu => SpaceBasis::MathMu,
                    _ => SpaceBasis::Physical,
                };
                super::style::space_width_in_em_f64(em, basis, style, size_scale)
            },
            other => other
                .relative()
                .map_or(default, |factor| factor.as_f64() * default),
        }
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

    /// A MathML 3 `linethickness`, other than `0` and `medium`, which
    /// readers take as no rule and the default rule. MathML's `pt` and `pc`
    /// are CSS units, which TeX calls big points; `px` is the CSS pixel.
    pub(crate) fn parse_mathml(value: &str) -> Option<Self> {
        let value = value.trim();
        match value {
            "thin" => return Some(Self::Thin),
            "thick" => return Some(Self::Thick),
            _ => {},
        }
        let (number, unit) = split_number(value);
        if number.is_empty() || number == "." || number.ends_with(['+', '-']) {
            return None;
        }
        let scaled =
            |num: i32, den: u32| Rational::from_scaled_decimal(number, Rational::new(num, den));
        let length = |unit| Some(Self::length(scaled(1, 1)?, unit));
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
            "pc" => Some(Self::length(scaled(12, 1)?, LengthUnit::Bp)),
            _ => None,
        }
    }

    /// Write the thickness as a MathML `linethickness` value. A TeX unit
    /// MathML lacks is written in ems of the nominal ten-point font, and its
    /// TeX length is returned for the writer to keep beside it.
    pub(crate) fn write_mathml(self, buf: &mut String) -> Option<(Rational, LengthUnit)> {
        match self {
            Self::Thin => buf.push_str("thin"),
            Self::Thick => buf.push_str("thick"),
            Self::Relative(factor) => {
                factor.write_scaled_decimal(buf, 100);
                buf.push('%');
            },
            Self::Length { value, unit } => match unit {
                LengthUnit::Em
                | LengthUnit::Ex
                | LengthUnit::Px
                | LengthUnit::In
                | LengthUnit::Cm
                | LengthUnit::Mm => Self::write_tex_length(buf, value, unit),
                LengthUnit::Bp => {
                    value.write_scaled_decimal(buf, 1);
                    buf.push_str("pt");
                },
                _ => {
                    let per_unit = unit.per_unit();
                    match product(value, per_unit) {
                        Some(em) => em.write_scaled_decimal(buf, 1),
                        None => {
                            let em = value.as_f64() * per_unit.as_f64();
                            let _ = std::fmt::Write::write_fmt(buf, format_args!("{em}"));
                        },
                    }
                    buf.push_str("em");
                    return Some((value, unit));
                },
            },
        }
        None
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
    fn relative_thickness_in_points() {
        assert_eq!(
            RuleThickness::relative_points(Rational::new(2, 1)),
            Some(Rational::new(4, 5))
        );
        assert_eq!(RuleThickness::Thin.relative(), Some(Rational::new(1, 2)));
        assert!(RuleThickness::Relative(Rational::zero()).is_zero());
        assert!(!RuleThickness::Thick.is_zero());
    }
}
