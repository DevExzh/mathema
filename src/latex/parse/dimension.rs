//! Numeric TeX dimensions at the converter's normal ten-point text size.
use crate::ast::length::{
    NOMINAL_QUAD, product, split_tex_dimen, tex_digits, tex_dimen_in, tex_keyword, tex_scanned,
    tex_sp, tex_space,
};
use crate::ast::{LengthUnit, Rational};
use nom::IResult;
use std::borrow::Cow;

/// The em, in scaled points, at which an em or ex must fit TeX: that of
/// cmr10, pdfLaTeX's default text font, one more than [`NOMINAL_QUAD`]. Its
/// ex here (0.431 em) is larger than cmr10's, so an ex fits too.
const LIMIT_QUAD: i64 = NOMINAL_QUAD + 1;

pub(super) struct Dimension<'a> {
    pub(super) width: Rational,
    pub(super) unit: Option<&'static str>,
    /// The unsigned coefficient TeX scans, with `.` as its decimal point.
    decimal: Cow<'a, str>,
    negative: bool,
}

struct Unit {
    name: &'static str,
    numerator: i32,
    denominator: u32,
}

/// The unit called `name`, with its size in text ems: KaTeX's default
/// x-height, and TeX's and KaTeX's point conversion ratios.
fn unit_size(name: &'static str) -> Unit {
    let (numerator, denominator) = match name {
        "em" => (1, 1),
        "ex" => (431, 1000),
        "mu" => (1, 18),
        "pt" => (1, 10),
        "pc" => (6, 5),
        "bp" | "px" => (803, 8000),
        "mm" => (7227, 25400),
        "cm" => (7227, 2540),
        "in" => (7227, 1000),
        "dd" => (1238, 11570),
        "cc" => (14856, 11570),
        "nd" => (685, 6420),
        "nc" => (1370, 1070),
        _ => (1, 655360),
    };
    Unit {
        name,
        numerator,
        denominator,
    }
}

/// The unit as [`crate::ast::length`] measures it: a number without a unit
/// is in points, and `px` is pdfTeX's and KaTeX's big point.
fn length_unit(name: Option<&str>) -> LengthUnit {
    match name {
        Some("px") => LengthUnit::Bp,
        Some(name) => LengthUnit::from_name(name).unwrap_or(LengthUnit::Pt),
        None => LengthUnit::Pt,
    }
}

/// A TeX dimension at the start of `input`, as TeX's `scan_dimen` reads it
/// (TeX: The Program, §448-§458): spaces and any number of signs, a
/// coefficient (with a decimal point or comma, or an octal, hexadecimal or
/// character constant), and a unit, optionally after `true` (magnification
/// is 1000, so `true` changes nothing); keywords in either case. The value
/// is what TeX keeps of the digits as written ([`tex_digits`]), and no
/// fraction of a scaled point. TeX's
/// "Dimension too large" (16384 units, or past 2^30-1 scaled points) is a
/// failure. Mathema has historically accepted a decimal coefficient without
/// a unit as points; only a plain decimal (`1.5`, not `1,5` or `"A`) may
/// omit it.
pub(super) fn parse(input: &str) -> IResult<&str, Dimension<'_>> {
    let bad = || nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Digit));
    let too_large =
        || nom::Err::Failure(nom::error::Error::new(input, nom::error::ErrorKind::Verify));
    let dimen = split_tex_dimen(input, true, false).ok_or_else(bad)?;
    let unit = dimen.unit.map(unit_size);
    let (name, n, d) = match unit {
        Some(unit) => (Some(unit.name), unit.numerator, unit.denominator),
        None => (None, 1, 10),
    };
    let negative = dimen.negative;
    let measure = length_unit(name);
    let decimal: &str = &dimen.decimal;
    let sign = Rational::new(if negative { -1 } else { 1 }, 1);
    // The coefficient as written, exact when it has at most nine digits.
    let written = Rational::from_scaled_decimal(decimal, sign);
    // What TeX keeps of it: the decimal as written where TeX keeps the
    // same multiple of 2^-16 (`tex_digits`), but no fraction of a scaled
    // point (`1.9sp` is 1sp). TeX rounds at most nine digits after the
    // point, which never fall halfway, to the nearest multiple, as
    // `tex_sp` does.
    let value = match written {
        Some(written) if measure != LengthUnit::Sp && decimal.len() <= 10 => written,
        _ => {
            let scanned = tex_scanned(decimal, negative, measure).ok_or_else(too_large)?;
            let kept = |value| tex_sp(value, LengthUnit::Pt);
            match written {
                Some(written) if measure != LengthUnit::Sp && kept(written) == kept(scanned) => {
                    written
                },
                _ => scanned,
            }
        },
    };
    // TeX stores a dimension in scaled points (or scaled mu), at most
    // 2^30-1 of them. An em is checked at pdfLaTeX's (cmr10's 10.00002pt),
    // a scaled point more than the nominal one, so no dimension accepted
    // here is too large there (`1638.4em` is).
    if tex_dimen_in(value, measure, LIMIT_QUAD).is_none() {
        return Err(too_large());
    }
    let size = Rational::new(n, d);
    let width = if written == Some(value) {
        // Exact, so the product is the decimal's own width if it fits.
        (decimal.len() <= 10)
            .then(|| product(value, size))
            .flatten()
            .or_else(|| Rational::from_scaled_decimal(decimal, Rational::new(n * sign.num, d)))
    } else {
        product(value, size)
    }
    .ok_or_else(too_large)?;
    Ok((
        dimen.rest,
        Dimension {
            width,
            unit: name,
            decimal: dimen.decimal,
            negative,
        },
    ))
}

pub(super) fn width(input: &str) -> IResult<&str, Rational> {
    parse(input).map(|(rest, dim)| (rest, dim.width))
}

/// Whether `input` is a length with a unit, with any stretch after it.
pub(super) fn is_length(input: &str) -> bool {
    parse(input).is_ok_and(|(rest, dimension)| {
        dimension.unit.is_some()
            && (tex_space(rest).is_empty()
                || tex_keyword(rest, "plus").is_some()
                || tex_keyword(rest, "minus").is_some())
    })
}

/// The stretch or shrink after `plus` or `minus`: a dimension with a unit,
/// or an infinite one (`1fil`, `-2 fill`); the rest and the unit. A
/// coefficient without one is not glue, and what follows it still belongs
/// to the formula.
pub(super) fn glue_component(input: &str) -> Option<(&str, &'static str)> {
    let dimen = split_tex_dimen(input, true, true)?;
    Some((dimen.rest, dimen.unit?))
}

/// A fraction rule thickness: the dimension with its number and unit as
/// written, and the dimension in ems. A number without a unit reads as
/// points, as [`parse`] does; `px` is pdfTeX's and KaTeX's big point.
pub(super) fn thickness(
    input: &str,
) -> IResult<&str, (crate::ast::RuleThickness, Rational, Option<&'static str>)> {
    let (rest, dimension) = parse(input)?;
    let too_large =
        || nom::Err::Failure(nom::error::Error::new(input, nom::error::ErrorKind::Verify));
    let unit = length_unit(dimension.unit);
    // What TeX scans from the digits as written.
    let value = tex_digits(&dimension.decimal, dimension.negative, unit).ok_or_else(too_large)?;
    Ok((
        rest,
        (
            crate::ast::RuleThickness::length(value, unit),
            dimension.width,
            dimension.unit,
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::{glue_component, is_length, parse, thickness, width};
    use crate::ast::{LengthUnit, Rational, RuleThickness};

    fn em(input: &str) -> Rational {
        width(input)
            .unwrap_or_else(|error| panic!("{input}: {error:?}"))
            .1
    }

    /// Every spelling TeX reads as the same dimension has the same width.
    #[test]
    fn tex_spellings_have_the_same_width() {
        for (text, same) in [
            ("1truein", "1in"),
            ("2 true pt", "2pt"),
            ("-.5truecm", "-0.5cm"),
            ("1 TRUE PT", "1pt"),
            ("0,5pt", "0.5pt"),
            (",5pt", "0.5pt"),
            (".pt", "0pt"),
            ("1PT", "1pt"),
            ("1Em", "1em"),
            ("--1pt", "1pt"),
            ("+-1pt", "-1pt"),
            ("- + - 1pt", "1pt"),
            ("'17pt", "15pt"),
            ("\"Apt", "10pt"),
            ("`Apt", "65pt"),
            ("1.9sp", "1sp"),
            ("-2.5sp", "-2sp"),
            ("2 true sp", "2sp"),
            ("0,5mu", "0.5mu"),
        ] {
            assert_eq!(em(text), em(same), "{text}");
        }
        assert_eq!(em("1truein"), Rational::new(7227, 1000));
        assert_eq!(em("1sp"), Rational::new(1, 655_360));
    }

    /// TeX's "Dimension too large": 16384 units, or more than 2^30-1 scaled
    /// points (math units for `mu`).
    #[test]
    fn dimensions_too_large_for_tex_fail() {
        for text in [
            "16384pt",
            "16384truept",
            "1638.5em",
            // 1073741820sp at the nominal em, too large at cmr10's.
            "1638.4em",
            "-1638.4em",
            "1638.39999em",
            "1638.398em",
            "3802ex",
            "\"80000000sp",
            "\"FFFFFFFFFsp",
            "'20000000000sp",
            "2147483648sp",
            "\"7FFFFFFFsp",
            "1073741824sp",
            "16384mu",
            "\"4000pt",
            "1366pc",
        ] {
            assert!(matches!(parse(text), Err(nom::Err::Failure(_))), "{text}");
        }
        for text in [
            "16383.99999pt",
            "16383,99999pt",
            "1073741823sp",
            "1365pc",
            "1638.397em",
            "3801ex",
        ] {
            assert!(parse(text).is_ok(), "{text}");
        }
    }

    /// A form only TeX reads needs a unit; without one the number reads as
    /// it always has, as points.
    #[test]
    fn unitless_numbers_read_as_before() {
        let (rest, dimension) = parse("1,5").unwrap();
        assert_eq!((rest, dimension.unit), (",5", None));
        assert_eq!(dimension.width, Rational::new(1, 10));
        let (rest, dimension) = parse("1 true em").unwrap();
        assert_eq!((rest, dimension.unit), (" true em", None));
        assert!(matches!(parse(".x"), Err(nom::Err::Error(_))));
        assert!(matches!(parse("'x"), Err(nom::Err::Error(_))));
    }

    #[test]
    fn stretch_and_shrink() {
        assert!(is_length("0,5pt"));
        assert!(is_length("1pt PLUS 1fil"));
        assert!(is_length("1 true pt minus 2pt"));
        assert!(!is_length("1"));
        assert_eq!(glue_component(" 1 FIL l x"), Some((" x", "fill")));
        assert_eq!(glue_component("-,5 true pt"), Some(("", "pt")));
        assert_eq!(glue_component("2"), None);
    }

    /// A rule thickness keeps the unit TeX reads, without `true`, and the
    /// value TeX scans.
    #[test]
    fn thickness_in_tex_spellings() {
        let rule = |text| thickness(text).unwrap().1.0;
        let length = |num, den, unit| RuleThickness::length(Rational::new(num, den), unit);
        assert_eq!(rule("1truein"), length(1, 1, LengthUnit::In));
        assert_eq!(rule("0,5pt"), length(1, 2, LengthUnit::Pt));
        assert_eq!(rule("\"Apt"), length(10, 1, LengthUnit::Pt));
        assert_eq!(rule("--2 TRUE BP"), length(2, 1, LengthUnit::Bp));
        assert!(rule(".pt").is_zero());
    }
}
