//! `siunitx` (and the small `units` package's `\unit`) support: typesetting of
//! numbers, units, angles, and quantities.
//!
//! Like [`super::mhchem`], this module does **not** introduce a dedicated
//! [`crate::ast::compact::CompactNode`] variant. Instead it **translates** each
//! siunitx command into an equivalent standard-LaTeX math string, which the
//! parser then re-parses through its normal path. Every existing layout /
//! render / writer feature (superscripts, `\mathrm`, thin spaces `\,`,
//! `\times`, …) is therefore reused for free.
//!
//! The reference is siunitx v3 with its standard settings (the package's
//! `siunitx-unit`, `siunitx-number`, `siunitx-quantity`, `siunitx-compound`,
//! `siunitx-abbreviation` and `siunitx-binary` modules). The translation never
//! panics; input siunitx rejects degrades to a best-effort rewrite, and a
//! rewrite that does not read back is reported by the parser.
//!
//! # Commands
//!
//! * `\num{<number>}` — a formatted number: an optional comparator (`<`,
//!   `\approx`, …) and sign (`-`, `\pm`, `\mp`; an explicit `+` is dropped), a
//!   `.`/`,` decimal marker printed as `.`, an `e`/`E`/`d`/`D` exponent
//!   (`1.23e4` → `1.23\times10^{4}`, `e3` → `10^{3}`; a zero exponent is not
//!   printed), digit groups of three split by `\,` in an integer or decimal
//!   part of five or more digits (`12345` → `12\,345`, `0.123456` →
//!   `0.123\,456`), and a compact uncertainty, either given (`1.2(3)`) or
//!   converted from `\pm` (`1.2\pm0.1` → `1.2(1)`, `1.23\pm0.5` →
//!   `1.23(50)`). Leading zeros are dropped (`0822.5` → `822.5`) and a
//!   negative zero loses its sign (`-0` → `0`). Spaces, braces and `\,` in a
//!   number are ignored (`2E{3}` → `2\times10^{3}`). Input that is not a
//!   number in this sense is kept as it is.
//! * `\si{<unit>}` / `\unit{<unit>}` (v3) — a formatted unit; see below.
//! * `\SI{<number>}{<unit>}` / `\qty{<number>}{<unit>}` (v3) — number, `\,`,
//!   unit. A unit that is exactly `\degree`, `\arcminute` or `\arcsecond`
//!   takes no space (`\qty{30}{\degree}` → `30°`).
//! * `\ang{<angle>}` — `\ang{30}` → `30°`, `\ang{1;2;3}` → `1°2′3″`.
//! * `\numrange{a}{b}` → `a to b`; `\SIrange{a}{b}{unit}` /
//!   `\qtyrange{a}{b}{unit}` repeat the unit, `a unit to b unit`.
//! * `\numlist{a;b;c}` → `a, b and c`; `\SIlist` / `\qtylist` repeat the unit.
//! * `\sisetup{…}` and the optional `[…]` of every command are accepted and
//!   ignored: the standard settings always apply.
//!
//! # Units
//!
//! As in siunitx, a unit argument is either **symbolic** or **literal**.
//!
//! *Symbolic* input holds only unit macros (and spaces, which do not
//! matter). It is parsed into units, each with an optional prefix, power,
//! qualifier and cancel/highlight, and printed with siunitx's defaults
//! `per-mode = power`, `inter-unit-product = \,`, `qualifier-mode =
//! subscript`, `unit-font-command = \mathrm`:
//!
//! * a prefix and the unit after it share one `\mathrm`: `\kilo\metre` →
//!   `\mathrm{km}`;
//! * units are separated by `\,`: `\newton\metre` → `\mathrm{N}\,\mathrm{m}`;
//! * `\per` makes the next unit's power negative: `\metre\per\second` →
//!   `\mathrm{m}\,\mathrm{s}^{-1}`, `\per\square\metre` → `\mathrm{m}^{-2}`;
//! * `\square`/`\cubic`/`\raiseto{n}` raise the next unit, `\squared`/
//!   `\cubed`/`\tothe{n}` the previous one;
//! * `\of{q}` is a subscript qualifier of the previous unit:
//!   `\gram\of{x}` → `\mathrm{g}_{\mathrm{x}}`;
//! * `\cancel` and `\highlight{colour}` wrap the next unit in `\cancel{…}` /
//!   `\textcolor{colour}{…}`.
//!
//! siunitx reports an error for a second prefix, power, qualifier or `\per`
//! of the same unit, a postfix power or qualifier before any unit and a
//! prefix, power or `\per` after the last unit, and goes on without them;
//! here each is a warning (in either mode, and capped at 100 plus a summary,
//! as for an undefined command) and is dropped the same way. As in
//! siunitx's recovery, a prefix and power that no unit follows at all are
//! printed (`\si{\kilo}` → `\mathrm{k}`,
//! `\si{\square}` → `{}^{2}`), while `\si{\metre\kilo}` is just `m`.
//!
//! The unit macros are siunitx v3's: the SI base and coherent derived units,
//! `\kilogram`, `\gram`, the non-SI units accepted for use with the SI
//! (`\astronomicalunit`, `\bel`, `\dalton`, `\day`, `\decibel`, `\degree`,
//! `\electronvolt`, `\hectare`, `\hour`, `\litre`/`\liter`, `\minute`,
//! `\arcminute`, `\arcsecond`, `\neper`, `\tonne`), `\percent`, the SI
//! prefixes from `\quecto` to `\quetta` (with `\deka`), the binary prefixes
//! `\kibi`…`\yobi` with `\bit` and `\byte`, the abbreviations (`\km`, `\kg`,
//! `\ms`, `\MHz`, `\kWh`, … — inside a unit only, so `\pm` there is a
//! picometre) and the deprecated `\celsius`.
//!
//! *Literal* input holds anything else. It is printed as siunitx prints it:
//! unit macros become their symbols (`\per` a `/`, `\squared` `^{2}`,
//! `\square X` `X^{2}`, `\of{q}` `\ (q)`); spaces are ignored (`k g` and
//! `k \gram` are both `\mathrm{kg}`); `.` and `~` separate factors with `\,`;
//! `/` is printed as is; unit macros inside a group or a script are expanded
//! too (`{\kilo\metre}^2` → `\mathrm{{km}}^{2}`, `m_{\kilo}` →
//! `\mathrm{m}_{\mathrm{k}}`); `^` and `_` take one token or group, as TeX does, and
//! apply to the text since the last separator or script (`kg m^2` →
//! `\mathrm{kgm}^{2}`, `s^-1` → `\mathrm{s}^{-}\mathrm{1}`); digits are text
//! (`m2` → `\mathrm{m2}`). Every other command keeps its meaning inside the
//! `\mathrm`, so `m\cdot s` is `\mathrm{m\cdot s}` (a centred dot) and an
//! undefined command reaches the parser, which reports it and keeps it as an
//! undefined command, as for any other math.
//!
//! # Differences from siunitx v3 and MathJax
//!
//! * Glyphs: `\ohm` is U+03A9, not U+2126 (its canonical equivalent);
//!   `\micro` is U+00B5, not U+03BC (its compatibility equivalent), the glyph
//!   gensymb's `\micro` gives outside units; and `\arcminute`/`\arcsecond`
//!   are the primes U+2032/U+2033, not the modifier letters U+02B9/U+02BA,
//!   which the bundled fonts do not cover. `\degreeCelsius` (and the
//!   deprecated `\celsius`) is siunitx's `°C`, two characters.
//! * The parser expands gensymb's `\degree`, `\celsius`, `\micro`, `\ohm`
//!   and KaTeX's `\N` before a unit is read, so their expansions (`°`, `℃`,
//!   `µ`, `Ω`, `\mathbb{N}`) are read back as the unit macros. The unit
//!   argument the translator sees cannot tell these from the same text typed
//!   in the unit, so a typed `°`, `µ`, `Ω` or `℃` counts as the macro too
//!   (`℃` prints `°C`), and a typed `\si{\mathbb{N}}` is a newton where
//!   siunitx prints ℕ. (`ℕ`, `\mathbb N` and `\R` are left alone.)
//! * A user's `\newcommand` of a unit macro's name (`\metre`) applies inside
//!   units too; in LaTeX siunitx's own definition wins there.
//! * In symbolic input, the arguments of `\of`, `\tothe` and `\raiseto` are
//!   kept as written; siunitx does the same for `\of` (`\of{\kilo}` is an
//!   undefined `\kilo` in both).
//! * In a literal unit, a `^` or `_` with nothing after it is dropped but the
//!   text before it is kept, and a `/` with nothing before it is kept;
//!   siunitx drops that text and that slash.
//! * `+-` is read as `\pm` in a number, as siunitx v2 did.
//! * Options are ignored, so every other `per-mode`, rounding, `S` columns,
//!   complex numbers, products (`\numproduct`) and `\complexnum` are not
//!   supported.
//! * MathJax's third-party siunitx port (siunitx-pcc) treats any input with a
//!   backslash as symbolic and rejects an unknown macro there; it reads
//!   literal units by splitting known prefixes and units out of words. This
//!   module follows siunitx: one unknown macro makes the whole input literal.
//!
//! ## `\unit` / `\qty` conflict resolution
//!
//! The `units` package previously defined `\unit{x}` → `\,\mathrm{x}` and the
//! `physics` package defined `\qty{x}` → `\left(x\right)`. siunitx redefines
//! both. The conflict is resolved here:
//!
//! * `\unit` — siunitx semantics win: it is the unit-only formatter (no leading
//!   thin space). The old `units` macro is removed; simple cases such as
//!   `\unit{m}` / `\unit{kg}` still render upright.
//! * `\qty` — **arity-based coexistence**: `\qty{n}{unit}` (two groups) is a
//!   siunitx quantity, while the single-group `\qty{x}` keeps the `physics`
//!   auto-sized parentheses `\left(x\right)`.
//!
//! Both are wired through the parser's `dispatch_command`; user `\newcommand`
//! redefinitions still win because they expand in the preprocessor first.

use super::capture_braced;

/// Translate a siunitx command (already matched by `name`, with `input`
/// positioned right after the command name) into standard LaTeX.
///
/// Returns `(remaining_input, latex)`. Always succeeds; malformed input yields
/// a best-effort (possibly empty) translation.
#[cfg(test)]
#[must_use]
pub fn translate<'a>(name: &str, input: &'a str) -> (&'a str, String) {
    let (rest, latex, _) = translate_reporting(name, input);
    (rest, latex)
}

/// Translate a siunitx command into LaTeX and return the remaining input,
/// the translation and warnings for recoverable unit errors (a part with no
/// unit, a part given twice, a power or qualifier before the first unit).
#[must_use]
pub fn translate_reporting<'a>(name: &str, input: &'a str) -> (&'a str, String, Vec<String>) {
    let mut warnings = Vec::new();
    let (rest, latex) = translate_into(name, input, &mut warnings);
    (rest, latex, warnings)
}

fn translate_into<'a>(name: &str, input: &'a str, warnings: &mut Vec<String>) -> (&'a str, String) {
    let input = skip_optional(input);
    match name {
        "num" => map1(input, num_to_latex),
        "ang" => map1(input, ang_to_latex),
        "si" | "unit" => map1(input, |body| format_unit(body, warnings).latex),
        "numlist" => map1(input, numlist_to_latex),
        "SI" | "qty" => si_qty(name, input, warnings),
        "numrange" => {
            let (r1, a) = grab(input);
            let (r2, b) = grab(r1);
            match (a, b) {
                (Some(a), Some(b)) => (r2, numrange_to_latex(a, b)),
                _ => (input, String::new()),
            }
        },
        "SIrange" | "qtyrange" => {
            let (r1, a) = grab(input);
            let (r2, b) = grab(r1);
            let (r3, u) = grab(r2);
            match (a, b) {
                (Some(a), Some(b)) => {
                    // siunitx's `range-units = repeat`: each end carries the
                    // unit (an empty unit leaves no trailing `\,`).
                    let unit = format_unit(u.unwrap_or(""), warnings);
                    let out = format!(
                        "{}{RANGE_PHRASE}{}",
                        quantity_to_latex(a, &unit),
                        quantity_to_latex(b, &unit)
                    );
                    (r3, out)
                },
                _ => (input, String::new()),
            }
        },
        "SIlist" | "qtylist" => {
            let (r1, list) = grab(input);
            let (r2, u) = grab(r1);
            match list {
                Some(list) => {
                    let unit = format_unit(u.unwrap_or(""), warnings);
                    (r2, silist_to_latex(list, &unit))
                },
                None => (input, String::new()),
            }
        },
        "sisetup" => {
            // Accept and ignore the mandatory option group.
            let (rest, _) = grab(input);
            (rest, String::new())
        },
        _ => (input, String::new()),
    }
}

/// Capture one `{ ... }` group, returning `(rest, Some(body))` or `(input,
/// None)` when no group is present.
fn grab(input: &str) -> (&str, Option<&str>) {
    match capture_braced(input) {
        Some((rest, body)) => (rest, Some(body)),
        None => (input, None),
    }
}

/// Apply a one-argument translator to the next `{...}` group.
fn map1(input: &str, f: impl FnOnce(&str) -> String) -> (&str, String) {
    match capture_braced(input) {
        Some((rest, body)) => (rest, f(body)),
        None => (input, String::new()),
    }
}
/// `\SI` / `\qty`: a number followed by a unit, with `\qty`'s single-argument
/// form falling back to the `physics` auto-sized parentheses.
fn si_qty<'a>(name: &str, input: &'a str, warnings: &mut Vec<String>) -> (&'a str, String) {
    let (r1, num) = grab(input);
    let (r2, unit) = grab(r1);
    match (num, unit) {
        (Some(n), Some(u)) => (r2, quantity_to_latex(n, &format_unit(u, warnings))),
        (Some(x), None) if name == "qty" => (r1, format!("\\left({x}\\right)")),
        (Some(x), None) => (r1, num_to_latex(x)),
        (None, _) => (input, String::new()),
    }
}

/// A quantity: the number, siunitx's `quantity-product` (`\,`) and the unit.
/// siunitx sets the product empty for a unit that is just `\degree`,
/// `\arcminute` or `\arcsecond`; an empty unit leaves no product either.
fn quantity_to_latex(number: &str, unit: &Unit) -> String {
    let mut out = num_to_latex(number);
    if unit.latex.is_empty() {
        return out;
    }
    if !unit.angle {
        out.push_str("\\,");
    }
    out.push_str(&unit.latex);
    out
}

/// Skip a leading optional `[...]` argument (accepted and ignored).
fn skip_optional(input: &str) -> &str {
    let trimmed = input.trim_start();
    let Some(rest) = trimmed.strip_prefix('[') else {
        return input;
    };
    let mut depth = 1usize;
    for (i, b) in rest.bytes().enumerate() {
        match b {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return &rest[i + 1..];
                }
            },
            _ => {},
        }
    }
    input
}

// ---------------------------------------------------------------------------
// Numbers
// ---------------------------------------------------------------------------

/// Translate a `\num{...}` body.
#[must_use]
pub fn num_to_latex(body: &str) -> String {
    let body = clean_number(body);
    if body.is_empty() {
        return String::new();
    }
    // A separate uncertainty: `1.2 \pm 0.1` (or siunitx v2's `+-`). A leading
    // `\pm` is the number's sign instead.
    if let Some((value, unc)) = split_pm(&body) {
        if let Some(compact) = compact_uncertainty(value, unc) {
            return compact;
        }
        return format!("{} \\pm {}", format_number(value), format_number(unc));
    }
    format_number(&body)
}

/// Drop what siunitx ignores in a number: spaces and `\,` (`input-ignore`).
/// A space between a control word and a letter is kept, as it ends the word.
fn clean_number(body: &str) -> String {
    let body = body.trim().replace("\\,", "");
    let mut out = String::with_capacity(body.len());
    let mut in_word = false;
    let mut pending_space = false;
    let mut prev = '\0';
    for c in body.chars() {
        if c.is_whitespace() {
            pending_space = true;
            continue;
        }
        if pending_space && in_word && c.is_ascii_alphabetic() {
            out.push(' ');
        }
        pending_space = false;
        in_word = if c.is_ascii_alphabetic() {
            in_word || prev == '\\'
        } else {
            false
        };
        out.push(c);
        prev = c;
    }
    out
}

/// Split a number body on a `\pm` / `+-` uncertainty separator, when a value
/// comes before it. Only a separator outside braces counts, so both sides
/// stay balanced.
fn split_pm(body: &str) -> Option<(&str, &str)> {
    for marker in ["\\pm", "+-"] {
        let bytes = body.as_bytes();
        let mut depth = 0usize;
        let mut i = 0;
        while i < bytes.len() {
            // The markers are ASCII, so a match starts on a char boundary.
            if depth == 0 && i > 0 && bytes[i..].starts_with(marker.as_bytes()) {
                return Some((&body[..i], &body[i + marker.len()..]));
            }
            match bytes[i] {
                // `\{` and `\}` are not group braces.
                b'\\' => i += 1,
                b'{' => depth += 1,
                b'}' => depth = depth.saturating_sub(1),
                _ => {},
            }
            i += 1;
        }
    }
    None
}

/// The parts of a number, as siunitx's number parser splits them.
#[derive(Debug, Default)]
struct Number {
    /// A comparator before the number (`<`, `\approx`, …), or empty.
    comparator: String,
    /// `-`, `\pm` or `\mp`; an explicit `+` is dropped
    /// (`retain-explicit-plus = false`).
    sign: String,
    integer: String,
    /// The decimal part after a decimal marker, if there was a marker.
    decimal: Option<String>,
    /// The digits of a compact uncertainty, `1.2(3)`.
    uncertainty: Option<String>,
    /// The exponent, sign included, after `e`, `E`, `d` or `D`.
    exponent: Option<String>,
}

/// The comparators siunitx reads before a number (`input-comparators`).
const COMPARATORS: &[&str] = &[
    "\\approx", "\\geq", "\\leq", "\\ge", "\\gg", "\\le", "\\ll", "\\sim", "<", "=", ">",
];

/// Strip `word` from the front of `s`, if it is there as a whole token (a
/// control word is not followed by another letter).
fn strip_token<'a>(s: &'a str, word: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(word)?;
    if !word.starts_with('\\') {
        return Some(rest);
    }
    if rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    // The space that ends a control word.
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

fn take_digits(s: &str) -> (&str, &str) {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    (&s[..end], &s[end..])
}

/// Parse a cleaned number, or `None` when it is not one siunitx reads.
/// [`parse_number`], reading a number with braces in it (`2E{3}`) without
/// them, as siunitx does.
fn read_number(s: &str) -> Option<Number> {
    parse_number(s).or_else(|| {
        s.contains(['{', '}'])
            .then(|| s.replace(['{', '}'], ""))
            .and_then(|bare| parse_number(&bare))
    })
}

fn parse_number(s: &str) -> Option<Number> {
    let mut number = Number::default();
    let mut rest = s;
    if let Some(c) = COMPARATORS.iter().find(|c| strip_token(rest, c).is_some()) {
        number.comparator = (*c).to_string();
        rest = strip_token(rest, c)?;
    }
    for sign in ["+", "-", "\\pm", "\\mp"] {
        if let Some(after) = strip_token(rest, sign) {
            if sign != "+" {
                number.sign = sign.to_string();
            }
            rest = after;
            break;
        }
    }
    let (integer, after) = take_digits(rest);
    number.integer = integer.to_string();
    rest = after;
    if let Some(after) = rest.strip_prefix(['.', ',']) {
        let (decimal, after) = take_digits(after);
        number.decimal = Some(decimal.to_string());
        rest = after;
    }
    let mantissa =
        !number.integer.is_empty() || number.decimal.as_deref().is_some_and(|d| !d.is_empty());
    if number.decimal.is_some() && !mantissa {
        return None;
    }
    if let Some(after) = rest.strip_prefix('(') {
        let (digits, after) = take_digits(after);
        let after = after.strip_prefix(')')?;
        if !mantissa || digits.is_empty() {
            return None;
        }
        number.uncertainty = Some(digits.to_string());
        rest = after;
    }
    if let Some(after) = rest.strip_prefix(['e', 'E', 'd', 'D']) {
        let (sign, after) = match after.strip_prefix(['+', '-']) {
            Some(unsigned) => (&after[..1], unsigned),
            None => ("", after),
        };
        let (digits, after) = take_digits(after);
        if digits.is_empty() {
            return None;
        }
        number.exponent = Some(format!("{sign}{digits}"));
        rest = after;
    }
    (rest.is_empty() && (mantissa || number.exponent.is_some())).then_some(number)
}

/// Format a single number, or keep the input when it is not a number.
fn format_number(tok: &str) -> String {
    let tok = tok.trim();
    match read_number(tok) {
        Some(number) => render_number(&number),
        None => tok.to_string(),
    }
}

fn render_number(number: &Number) -> String {
    let mut out = String::with_capacity(32);
    out.push_str(&number.comparator);
    // Leading zeros are dropped (`0822.5` is `822.5`), keeping one before
    // the decimal marker (`print-zero-integer`: `.5` is `0.5`).
    let integer = number.integer.trim_start_matches('0');
    let decimal = number.decimal.as_deref().unwrap_or("");
    // `retain-negative-zero = false`: `-0` and `-0.0` lose their sign.
    let mantissa = !number.integer.is_empty() || number.decimal.is_some();
    let zero = mantissa && integer.is_empty() && decimal.bytes().all(|b| b == b'0');
    if !(zero && number.sign == "-") {
        out.push_str(&number.sign);
    }
    if mantissa {
        if integer.is_empty() {
            out.push('0');
        } else {
            out.push_str(&group_int(integer));
        }
        // `\num{1.}` → `1` (`retain-explicit-decimal-marker = false`).
        if let Some(decimal) = number.decimal.as_deref().filter(|d| !d.is_empty()) {
            out.push('.');
            out.push_str(&group_decimal(decimal));
        }
        if let Some(unc) = &number.uncertainty {
            out.push('(');
            out.push_str(unc);
            out.push(')');
        }
    }
    if let Some(exp) = &number.exponent {
        let exp = clean_exp(exp);
        // `print-zero-exponent = false`: `1.2e0` is `1.2`.
        if !mantissa || exp != "0" {
            if mantissa {
                out.push_str("\\times");
            }
            out.push_str("10^{");
            out.push_str(&exp);
            out.push('}');
        }
    }
    out
}

/// siunitx's standard `uncertainty-mode = compact`: `1.2 \pm 0.1` is printed
/// `1.2(1)`, the uncertainty's digits in the value's last places. The part
/// with fewer decimal places is padded with zeros (`1.23 \pm 0.5` →
/// `1.23(50)`, `1.2 \pm 0.05` → `1.20(5)`); a zero uncertainty is dropped
/// (`retain-zero-uncertainty = false`). An exponent may follow either part.
fn compact_uncertainty(value: &str, unc: &str) -> Option<String> {
    let mut value = read_number(value)?;
    let unc = read_number(unc)?;
    if value.uncertainty.is_some()
        || unc.uncertainty.is_some()
        || !unc.comparator.is_empty()
        || !unc.sign.is_empty()
        || (unc.integer.is_empty() && unc.decimal.is_none())
        || (value.integer.is_empty() && value.decimal.is_none())
        || (value.exponent.is_some() && unc.exponent.is_some())
    {
        return None;
    }
    let value_places = value.decimal.as_ref().map_or(0, String::len);
    let unc_places = unc.decimal.as_ref().map_or(0, String::len);
    let places = value_places.max(unc_places);
    if places > 0 {
        let decimal = value.decimal.get_or_insert_with(String::new);
        decimal.extend(std::iter::repeat_n('0', places - value_places));
    }
    let mut digits = unc.integer.clone();
    digits.push_str(unc.decimal.as_deref().unwrap_or(""));
    digits.extend(std::iter::repeat_n('0', places - unc_places));
    let digits = digits.trim_start_matches('0');
    if !digits.is_empty() {
        value.uncertainty = Some(digits.to_string());
    }
    if value.exponent.is_none() {
        value.exponent = unc.exponent;
    }
    Some(render_number(&value))
}

/// Insert thin-space `\,` digit-group separators every three digits from the
/// right, but only for integer parts of five or more digits (siunitx's default
/// `group-minimum-digits=5`).
fn group_int(digits: &str) -> String {
    if digits.len() <= 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return digits.to_string();
    }
    let n = digits.len();
    let mut out = String::with_capacity(n + (n / 3) * 2);
    for (i, ch) in digits.char_indices() {
        if i > 0 && (n - i).is_multiple_of(3) {
            out.push_str("\\,");
        }
        out.push(ch);
    }
    out
}

/// Group a decimal part of five or more digits in threes from the decimal
/// marker (`group-digits = all`): `123456` → `123\,456`.
fn group_decimal(digits: &str) -> String {
    if digits.len() <= 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return digits.to_string();
    }
    let mut out = String::with_capacity(digits.len() * 2);
    for (i, ch) in digits.char_indices() {
        if i > 0 && i.is_multiple_of(3) {
            out.push_str("\\,");
        }
        out.push(ch);
    }
    out
}

/// Normalize an exponent: drop a leading `+`, strip leading zeros (keeping a
/// sign and at least one digit).
fn clean_exp(exp: &str) -> String {
    let (sign, digits) = if let Some(rest) = exp.strip_prefix('-') {
        ("-", rest)
    } else if let Some(rest) = exp.strip_prefix('+') {
        ("", rest)
    } else {
        ("", exp)
    };
    let trimmed = digits.trim_start_matches('0');
    if trimmed.is_empty() {
        // `-0` is zero too.
        return "0".to_string();
    }
    format!("{sign}{trimmed}")
}

// ---------------------------------------------------------------------------
// Units
// ---------------------------------------------------------------------------

/// How deep `\of`, `\highlight` and `\raiseto` arguments are expanded inside
/// each other in a literal unit before the rest is kept as written.
const MAX_LITERAL_DEPTH: usize = 8;

/// A token of a unit argument, as TeX reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tok<'a> {
    /// A control word, without its backslash (`kilo`).
    Word(&'a str),
    /// A control symbol, backslash included (`\,`, `\%`).
    Symbol(&'a str),
    /// The body of a brace group.
    Group(&'a str),
    /// A space.
    Space,
    /// Any other character.
    Char(char),
}

/// Split a unit argument into TeX tokens. A backslash escapes the next
/// character, as in [`capture_braced`], so groups balance the same way; a
/// lone trailing backslash is dropped.
fn tokenize(body: &str) -> Vec<Tok<'_>> {
    let mut toks = Vec::new();
    let mut chars = body.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' => {
                let Some(&(j, next)) = chars.peek() else {
                    break;
                };
                if next.is_ascii_alphabetic() {
                    let mut end = j;
                    while let Some(&(k, letter)) = chars.peek() {
                        if !letter.is_ascii_alphabetic() {
                            break;
                        }
                        end = k + 1;
                        chars.next();
                    }
                    toks.push(Tok::Word(&body[j..end]));
                    // TeX reads a control word without the spaces after it.
                    while chars.peek().is_some_and(|&(_, s)| s.is_whitespace()) {
                        chars.next();
                    }
                } else {
                    chars.next();
                    toks.push(Tok::Symbol(&body[i..j + next.len_utf8()]));
                }
            },
            '{' => {
                let mut depth = 1usize;
                let start = i + 1;
                let mut end = body.len();
                while let Some((k, inner)) = chars.next() {
                    match inner {
                        '\\' => {
                            chars.next();
                        },
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = k;
                                break;
                            }
                        },
                        _ => {},
                    }
                }
                toks.push(Tok::Group(&body[start..end]));
            },
            c if c.is_whitespace() => toks.push(Tok::Space),
            c => toks.push(Tok::Char(c)),
        }
    }
    restore_unit_macros(toks)
}

/// The parser expands builtin package macros before a siunitx command reads
/// its argument, and some share a name with a siunitx unit macro: gensymb's
/// `\degree`, `\celsius`, `\micro` and `\ohm` arrive as `°`, `℃`, `µ` and
/// `Ω`, and KaTeX's `\N` as `\mathbb{N}`. Inside a unit siunitx's own macros
/// win, so read those spellings back as the unit macros. (A unit typed with
/// these glyphs is therefore read as the macros too, which prints the same
/// symbols.)
fn restore_unit_macros(toks: Vec<Tok<'_>>) -> Vec<Tok<'_>> {
    let mut out = Vec::with_capacity(toks.len());
    let mut iter = toks.into_iter().peekable();
    while let Some(tok) = iter.next() {
        out.push(match tok {
            Tok::Char('\u{00B0}') => Tok::Word("degree"),
            Tok::Char('\u{2103}') => Tok::Word("celsius"),
            Tok::Char('\u{00B5}') => Tok::Word("micro"),
            Tok::Char('\u{03A9}') => Tok::Word("ohm"),
            Tok::Word("mathbb") if iter.peek() == Some(&Tok::Group("N")) => {
                iter.next();
                Tok::Word("N")
            },
            other => other,
        });
    }
    out
}

/// Take the next undelimited macro argument: one token or group, after any
/// spaces. Returns it as TeX source (a group without its braces).
fn take_arg(toks: &[Tok<'_>], i: &mut usize) -> Option<String> {
    while toks.get(*i) == Some(&Tok::Space) {
        *i += 1;
    }
    let tok = toks.get(*i)?;
    *i += 1;
    Some(match *tok {
        Tok::Word(w) => format!("\\{w} "),
        Tok::Symbol(s) => s.to_string(),
        Tok::Group(g) => g.to_string(),
        Tok::Char(c) => c.to_string(),
        Tok::Space => String::new(),
    })
}

/// What a siunitx unit macro is.
#[derive(Clone, Copy, Debug)]
enum Sym {
    /// A prefix and its symbol (`\kilo` → `k`).
    Prefix(&'static str),
    /// A unit and its symbol (`\metre` → `m`).
    Unit(&'static str),
    /// A unit siunitx defines through other unit macros (`\kilogram` is
    /// `\kilo\gram`).
    Compound(&'static [&'static str]),
    /// A power of the next unit (`\square`, `\cubic`).
    PrePower(&'static str),
    /// A power of the previous unit (`\squared`, `\cubed`).
    PostPower(&'static str),
    Per,
    /// `\of{qualifier}`.
    Of,
    /// `\tothe{power}` (previous unit).
    ToThe,
    /// `\raiseto{power}` (next unit).
    RaiseTo,
    Cancel,
    /// `\highlight{colour}`.
    Highlight,
}

impl Sym {
    /// Whether the macro reads a braced argument.
    fn takes_arg(self) -> bool {
        matches!(
            self,
            Self::Of | Self::ToThe | Self::RaiseTo | Self::Highlight
        )
    }
}

/// siunitx v3's unit macros (`siunitx-unit`, `siunitx-abbreviation`,
/// `siunitx-binary` and the deprecated `\celsius`). They exist only inside a
/// unit argument.
#[allow(clippy::too_many_lines)]
fn symbolic(name: &str) -> Option<Sym> {
    use Sym::{
        Cancel, Compound, Highlight, Of, Per, PostPower, PrePower, Prefix, RaiseTo, ToThe, Unit,
    };
    Some(match name {
        // --- structure ---
        "per" => Per,
        "square" => PrePower("2"),
        "cubic" => PrePower("3"),
        "squared" => PostPower("2"),
        "cubed" => PostPower("3"),
        "tothe" => ToThe,
        "raiseto" => RaiseTo,
        "of" => Of,
        "cancel" => Cancel,
        "highlight" => Highlight,
        // --- SI prefixes ---
        "quecto" => Prefix("q"),
        "ronto" => Prefix("r"),
        "yocto" => Prefix("y"),
        "zepto" => Prefix("z"),
        "atto" => Prefix("a"),
        "femto" => Prefix("f"),
        "pico" => Prefix("p"),
        "nano" => Prefix("n"),
        "micro" => Prefix("\u{00B5}"),
        "milli" => Prefix("m"),
        "centi" => Prefix("c"),
        "deci" => Prefix("d"),
        "deca" | "deka" => Prefix("da"),
        "hecto" => Prefix("h"),
        "kilo" => Prefix("k"),
        "mega" => Prefix("M"),
        "giga" => Prefix("G"),
        "tera" => Prefix("T"),
        "peta" => Prefix("P"),
        "exa" => Prefix("E"),
        "zetta" => Prefix("Z"),
        "yotta" => Prefix("Y"),
        "ronna" => Prefix("R"),
        "quetta" => Prefix("Q"),
        // --- binary prefixes and units ---
        "kibi" => Prefix("Ki"),
        "mebi" => Prefix("Mi"),
        "gibi" => Prefix("Gi"),
        "tebi" => Prefix("Ti"),
        "pebi" => Prefix("Pi"),
        "exbi" => Prefix("Ei"),
        "zebi" => Prefix("Zi"),
        "yobi" => Prefix("Yi"),
        "bit" => Unit("bit"),
        "byte" => Unit("B"),
        // --- SI base units ---
        "kilogram" => Compound(&["kilo", "gram"]),
        "metre" | "meter" => Unit("m"),
        "mole" => Unit("mol"),
        "second" => Unit("s"),
        "ampere" => Unit("A"),
        "kelvin" => Unit("K"),
        "candela" => Unit("cd"),
        "gram" => Unit("g"),
        // --- coherent derived units ---
        "becquerel" => Unit("Bq"),
        "degreeCelsius" => Unit("\u{00B0}C"),
        "celsius" => Compound(&["degreeCelsius"]),
        "coulomb" => Unit("C"),
        "farad" => Unit("F"),
        "gray" => Unit("Gy"),
        "hertz" => Unit("Hz"),
        "henry" => Unit("H"),
        "joule" => Unit("J"),
        "katal" => Unit("kat"),
        "lumen" => Unit("lm"),
        "lux" => Unit("lx"),
        "newton" => Unit("N"),
        "ohm" => Unit("\u{03A9}"),
        "pascal" => Unit("Pa"),
        "radian" => Unit("rad"),
        "siemens" => Unit("S"),
        "sievert" => Unit("Sv"),
        "steradian" => Unit("sr"),
        "tesla" => Unit("T"),
        "volt" => Unit("V"),
        "watt" => Unit("W"),
        "weber" => Unit("Wb"),
        // --- non-SI units accepted for use with the SI ---
        "astronomicalunit" => Unit("au"),
        "bel" => Unit("B"),
        "decibel" => Compound(&["deci", "bel"]),
        "dalton" => Unit("Da"),
        "day" => Unit("d"),
        "electronvolt" => Unit("eV"),
        "hectare" => Unit("ha"),
        "hour" => Unit("h"),
        "litre" | "liter" => Unit("L"),
        "minute" => Unit("min"),
        "neper" => Unit("Np"),
        "tonne" => Unit("t"),
        "arcminute" => Unit("\u{2032}"),
        "arcsecond" => Unit("\u{2033}"),
        "degree" => Unit("\u{00B0}"),
        "percent" => Unit("%"),
        // --- abbreviations ---
        _ => return abbreviation(name).map(Compound),
    })
}

/// siunitx's abbreviated units (`siunitx-abbreviation`), each a prefix and a
/// unit (`\kWh` is three macros).
fn abbreviation(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "A" => &["ampere"],
        "pA" => &["pico", "ampere"],
        "nA" => &["nano", "ampere"],
        "uA" => &["micro", "ampere"],
        "mA" => &["milli", "ampere"],
        "kA" => &["kilo", "ampere"],
        "Hz" => &["hertz"],
        "mHz" => &["milli", "hertz"],
        "kHz" => &["kilo", "hertz"],
        "MHz" => &["mega", "hertz"],
        "GHz" => &["giga", "hertz"],
        "THz" => &["tera", "hertz"],
        "mol" => &["mole"],
        "fmol" => &["femto", "mole"],
        "pmol" => &["pico", "mole"],
        "nmol" => &["nano", "mole"],
        "umol" => &["micro", "mole"],
        "mmol" => &["milli", "mole"],
        "kmol" => &["kilo", "mole"],
        "V" => &["volt"],
        "pV" => &["pico", "volt"],
        "nV" => &["nano", "volt"],
        "uV" => &["micro", "volt"],
        "mV" => &["milli", "volt"],
        "kV" => &["kilo", "volt"],
        "hl" | "hL" => &["hecto", "litre"],
        "l" | "L" => &["litre"],
        "ml" | "mL" => &["milli", "litre"],
        "ul" | "uL" => &["micro", "litre"],
        "fg" => &["femto", "gram"],
        "pg" => &["pico", "gram"],
        "ng" => &["nano", "gram"],
        "ug" => &["micro", "gram"],
        "mg" => &["milli", "gram"],
        "g" => &["gram"],
        "kg" => &["kilo", "gram"],
        "W" => &["watt"],
        "nW" => &["nano", "watt"],
        "uW" => &["micro", "watt"],
        "mW" => &["milli", "watt"],
        "kW" => &["kilo", "watt"],
        "MW" => &["mega", "watt"],
        "GW" => &["giga", "watt"],
        "J" => &["joule"],
        "uJ" => &["micro", "joule"],
        "mJ" => &["milli", "joule"],
        "kJ" => &["kilo", "joule"],
        "eV" => &["electronvolt"],
        "meV" => &["milli", "electronvolt"],
        "keV" => &["kilo", "electronvolt"],
        "MeV" => &["mega", "electronvolt"],
        "GeV" => &["giga", "electronvolt"],
        "TeV" => &["tera", "electronvolt"],
        "kWh" => &["kilo", "watt", "hour"],
        "m" => &["metre"],
        "pm" => &["pico", "metre"],
        "nm" => &["nano", "metre"],
        "um" => &["micro", "metre"],
        "mm" => &["milli", "metre"],
        "cm" => &["centi", "metre"],
        "dm" => &["deci", "metre"],
        "km" => &["kilo", "metre"],
        "K" => &["kelvin"],
        "dB" => &["deci", "bel"],
        "F" => &["farad"],
        "fF" => &["femto", "farad"],
        "pF" => &["pico", "farad"],
        "nF" => &["nano", "farad"],
        "uF" => &["micro", "farad"],
        "mF" => &["milli", "farad"],
        "H" => &["henry"],
        "fH" => &["femto", "henry"],
        "pH" => &["pico", "henry"],
        "nH" => &["nano", "henry"],
        "uH" => &["micro", "henry"],
        "mH" => &["milli", "henry"],
        "C" => &["coulomb"],
        "nC" => &["nano", "coulomb"],
        "uC" => &["micro", "coulomb"],
        "mC" => &["milli", "coulomb"],
        "T" => &["tesla"],
        "uT" => &["micro", "tesla"],
        "mT" => &["milli", "tesla"],
        "N" => &["newton"],
        "mN" => &["milli", "newton"],
        "kN" => &["kilo", "newton"],
        "MN" => &["mega", "newton"],
        "Pa" => &["pascal"],
        "kPa" => &["kilo", "pascal"],
        "MPa" => &["mega", "pascal"],
        "GPa" => &["giga", "pascal"],
        "mohm" => &["milli", "ohm"],
        "kohm" => &["kilo", "ohm"],
        "Mohm" => &["mega", "ohm"],
        "s" => &["second"],
        "as" => &["atto", "second"],
        "fs" => &["femto", "second"],
        "ps" => &["pico", "second"],
        "ns" => &["nano", "second"],
        "us" => &["micro", "second"],
        "ms" => &["milli", "second"],
        _ => return None,
    })
}

/// A formatted unit argument.
struct Unit {
    latex: String,
    /// The argument is just `\degree`, `\arcminute` or `\arcsecond`.
    angle: bool,
}

/// Translate a `\si{...}` / `\unit{...}` body into upright LaTeX, adding
/// the errors siunitx reports to `warnings`.
fn format_unit(body: &str, warnings: &mut Vec<String>) -> Unit {
    let toks = tokenize(body);
    let mut words = toks.iter().filter(|tok| **tok != Tok::Space);
    let angle = matches!(
        (words.next(), words.next()),
        (Some(Tok::Word("degree" | "arcminute" | "arcsecond")), None)
    );
    Unit {
        latex: unit_latex(&toks, warnings),
        angle,
    }
}

fn unit_latex(toks: &[Tok<'_>], warnings: &mut Vec<String>) -> String {
    if is_symbolic(toks) {
        // `\kWh` alone sets `inter-unit-product` empty (siunitx's per-unit
        // options apply when the unit is one token).
        let product = if toks
            .iter()
            .filter(|t| **t != Tok::Space)
            .eq([Tok::Word("kWh")].iter())
        {
            ""
        } else {
            "\\,"
        };
        format_symbolic(&parse_symbolic(toks, warnings), product)
    } else {
        let mut items = Vec::with_capacity(toks.len());
        let mut i = 0;
        while i < toks.len() {
            expand_literal(toks, &mut i, &mut items, 0);
        }
        format_literal(&items)
    }
}

/// Whether the input holds only unit macros (with their arguments) and
/// spaces, so siunitx parses it rather than printing it literally.
fn is_symbolic(toks: &[Tok<'_>]) -> bool {
    let mut i = 0;
    while i < toks.len() {
        match toks[i] {
            Tok::Space => i += 1,
            Tok::Word(w) => match symbolic(w) {
                Some(sym) => {
                    i += 1;
                    if sym.takes_arg() {
                        take_arg(toks, &mut i);
                    }
                },
                None => return false,
            },
            _ => return false,
        }
    }
    true
}

/// A cancelled or highlighted unit.
#[derive(Clone, Debug)]
enum Special {
    Cancel,
    Highlight(String),
}

/// One unit of a symbolic input, with everything that applies to it.
#[derive(Clone, Debug, Default)]
struct UnitPart {
    prefix: Option<&'static str>,
    unit: &'static str,
    qualifier: Option<String>,
    power: Option<String>,
    per: bool,
    special: Option<Special>,
}

/// The parser's state: the units so far and the parts waiting for the next
/// unit.
#[derive(Default)]
struct Parsed {
    units: Vec<UnitPart>,
    next: UnitPart,
}

impl Parsed {
    /// Apply the unit macro `name`. A part siunitx rejects is reported and
    /// ignored, as siunitx goes on after its error.
    fn apply(&mut self, name: &str, sym: Sym, arg: Option<String>, warnings: &mut Vec<String>) {
        // A part given twice: siunitx keeps the first.
        fn set<T>(
            slot: &mut Option<T>,
            value: T,
            kind: &str,
            name: &str,
            warnings: &mut Vec<String>,
        ) {
            if slot.is_none() {
                *slot = Some(value);
            } else {
                warnings.push(format!("duplicate {kind} part \\{name}; ignored"));
            }
        }
        fn before_unit(kind: &str, name: &str, warnings: &mut Vec<String>) {
            warnings.push(format!(
                "found {kind} part before the first unit: \\{name}; ignored"
            ));
        }
        match sym {
            Sym::Prefix(p) => set(&mut self.next.prefix, p, "prefix", name, warnings),
            Sym::Unit(u) => {
                let mut part = std::mem::take(&mut self.next);
                part.unit = u;
                self.units.push(part);
            },
            Sym::Compound(names) => {
                for name in names {
                    if let Some(sym) = symbolic(name) {
                        self.apply(name, sym, None, warnings);
                    }
                }
            },
            Sym::PrePower(n) => set(&mut self.next.power, n.to_string(), "power", name, warnings),
            Sym::RaiseTo => set(
                &mut self.next.power,
                arg.unwrap_or_default(),
                "power",
                name,
                warnings,
            ),
            Sym::PostPower(_) | Sym::ToThe => {
                let power = match sym {
                    Sym::PostPower(n) => n.to_string(),
                    _ => arg.unwrap_or_default(),
                };
                match self.units.last_mut() {
                    Some(last) => set(&mut last.power, power, "power", name, warnings),
                    None => before_unit("power", name, warnings),
                }
            },
            Sym::Per => {
                if self.next.per {
                    warnings.push(format!("duplicate per part \\{name}; ignored"));
                }
                self.next.per = true;
            },
            Sym::Of => match self.units.last_mut() {
                Some(last) => set(
                    &mut last.qualifier,
                    arg.unwrap_or_default(),
                    "qualifier",
                    name,
                    warnings,
                ),
                None => before_unit("qualifier", name, warnings),
            },
            Sym::Cancel => set(
                &mut self.next.special,
                Special::Cancel,
                "special",
                name,
                warnings,
            ),
            Sym::Highlight => set(
                &mut self.next.special,
                Special::Highlight(arg.unwrap_or_default()),
                "special",
                name,
                warnings,
            ),
        }
    }
}

/// Parse a symbolic input into its units. A `\per`, power or prefix left
/// waiting after the last unit is reported; siunitx then drops it, but
/// prints a prefix and power that no unit at all follows (`\si{\kilo}` is
/// `k`, `\si{\square}` is `^{2}`).
fn parse_symbolic(toks: &[Tok<'_>], warnings: &mut Vec<String>) -> Vec<UnitPart> {
    let mut parsed = Parsed::default();
    let mut i = 0;
    while i < toks.len() {
        let tok = toks[i];
        i += 1;
        if let Tok::Word(w) = tok
            && let Some(sym) = symbolic(w)
        {
            let arg = if sym.takes_arg() {
                take_arg(toks, &mut i)
            } else {
                None
            };
            parsed.apply(w, sym, arg, warnings);
        }
    }
    let Parsed { mut units, next } = parsed;
    let printed = units.is_empty() && (next.prefix.is_some() || next.power.is_some());
    for (kind, present) in [
        ("per", next.per),
        ("power", next.power.is_some()),
        ("prefix", next.prefix.is_some()),
    ] {
        if present {
            let fate = if printed && kind != "per" {
                "printed alone"
            } else {
                "ignored"
            };
            warnings.push(format!("found {kind} part with no unit; {fate}"));
        }
    }
    for unit in &mut units {
        if unit.per {
            unit.power = negate_power(unit.power.as_deref().unwrap_or("1"));
        }
    }
    if printed {
        units.push(UnitPart {
            prefix: next.prefix,
            power: next.power,
            ..UnitPart::default()
        });
    }
    units
}

/// The power of a unit after `\per`: its negation, or none when that is 1.
fn negate_power(power: &str) -> Option<String> {
    let power = power.trim();
    let negated = match power.strip_prefix('-') {
        Some(positive) => positive.trim_start_matches('+').to_string(),
        None => format!("-{}", power.trim_start_matches('+')),
    };
    (negated != "1").then_some(negated)
}

/// Print parsed units with siunitx's standard settings (`per-mode = power`).
fn format_symbolic(units: &[UnitPart], product: &str) -> String {
    let mut out = String::new();
    for (i, unit) in units.iter().enumerate() {
        if i > 0 {
            out.push_str(product);
        }
        let symbol = format!("{}{}", unit.prefix.unwrap_or(""), unit.unit);
        let mut part = String::new();
        if symbol.is_empty() {
            // A power with no unit (`\si{\square}`) has an empty base.
            part.push_str("{}");
        } else {
            part.push_str("\\mathrm{");
            push_escaped(&mut part, &symbol);
            part.push('}');
        }
        if let Some(qualifier) = &unit.qualifier {
            part.push_str("_{\\mathrm{");
            push_source(&mut part, qualifier);
            part.push_str("}}");
        }
        if let Some(power) = &unit.power {
            part.push_str("^{");
            push_source(&mut part, power);
            part.push('}');
        }
        match &unit.special {
            None => out.push_str(&part),
            Some(Special::Cancel) => {
                out.push_str("\\cancel{");
                out.push_str(&part);
                out.push('}');
            },
            Some(Special::Highlight(colour)) => {
                out.push_str("\\textcolor{");
                push_source(&mut out, colour);
                out.push_str("}{");
                out.push_str(&part);
                out.push('}');
            },
        }
    }
    out
}

/// A token of a literal unit after its unit macros are expanded.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Lit {
    /// A character, escaped when printed.
    Char(char),
    /// TeX source printed as it is (a command, or a braced group).
    Source(String),
    /// A group's body (the argument of a script).
    Group(String),
}

/// Expand the token at `toks[*i]` as siunitx's literal mode does: unit macros
/// become their symbols, `~` a `.`, spaces disappear and everything else is
/// kept.
fn expand_literal(toks: &[Tok<'_>], i: &mut usize, out: &mut Vec<Lit>, depth: usize) {
    let Some(&tok) = toks.get(*i) else {
        return;
    };
    *i += 1;
    match tok {
        Tok::Space => {},
        Tok::Char('~') => out.push(Lit::Char('.')),
        Tok::Char(c) => out.push(Lit::Char(c)),
        Tok::Symbol(s) => out.push(Lit::Source(s.to_string())),
        // siunitx's unit macros hold inside groups too (`{\kilo\metre}`).
        Tok::Group(g) => out.push(expanded_group(g, depth)),
        Tok::Word(w) => match symbolic(w) {
            None => out.push(Lit::Source(format!("\\{w} "))),
            Some(sym) => expand_symbol(sym, toks, i, out, depth),
        },
    }
}

/// The literal form of a unit macro.
fn expand_symbol(sym: Sym, toks: &[Tok<'_>], i: &mut usize, out: &mut Vec<Lit>, depth: usize) {
    match sym {
        Sym::Prefix(text) | Sym::Unit(text) => out.extend(text.chars().map(Lit::Char)),
        Sym::Compound(names) => {
            for name in names {
                if let Some(sym) = symbolic(name) {
                    expand_symbol(sym, toks, i, out, depth);
                }
            }
        },
        Sym::Per => out.push(Lit::Char('/')),
        Sym::PostPower(n) => {
            out.push(Lit::Char('^'));
            out.push(Lit::Group(n.to_string()));
        },
        Sym::ToThe => {
            let arg = take_arg(toks, i).unwrap_or_default();
            out.push(Lit::Char('^'));
            out.push(expanded_group(&arg, depth));
        },
        Sym::PrePower(n) => {
            // `\square X` is `X^{2}`.
            expand_next(toks, i, out, depth);
            out.push(Lit::Char('^'));
            out.push(Lit::Group(n.to_string()));
        },
        Sym::RaiseTo => {
            let arg = take_arg(toks, i).unwrap_or_default();
            expand_next(toks, i, out, depth);
            out.push(Lit::Char('^'));
            out.push(expanded_group(&arg, depth));
        },
        Sym::Of => {
            // `\of{q}` prints a space and `(q)`, with `q` expanded too.
            let arg = take_arg(toks, i).unwrap_or_default();
            out.push(Lit::Source("\\ ".to_string()));
            out.push(Lit::Char('('));
            expand_source(&arg, out, depth);
            out.push(Lit::Char(')'));
        },
        Sym::Cancel => {},
        Sym::Highlight => {
            // `\highlight{c} X` is `\textcolor{c}{X}`.
            let colour = take_arg(toks, i).unwrap_or_default();
            let mut inner = Vec::new();
            if expand_next(toks, i, &mut inner, depth) {
                let mut source = String::from("\\textcolor{");
                push_source(&mut source, &colour);
                source.push_str("}{");
                for lit in &inner {
                    push_lit(&mut source, lit);
                }
                source.push('}');
                out.push(Lit::Source(source));
            }
        },
    }
}

/// Expand the next argument token (after spaces) into `out`; false at the end
/// of the input.
fn expand_next(toks: &[Tok<'_>], i: &mut usize, out: &mut Vec<Lit>, depth: usize) -> bool {
    while toks.get(*i) == Some(&Tok::Space) {
        *i += 1;
    }
    if *i >= toks.len() {
        return false;
    }
    if depth >= MAX_LITERAL_DEPTH {
        if let Some(arg) = take_arg(toks, i) {
            out.push(Lit::Group(arg));
        }
        return true;
    }
    expand_literal(toks, i, out, depth + 1);
    true
}

/// A group (or a macro argument) with the unit macros in it expanded.
fn expanded_group(source: &str, depth: usize) -> Lit {
    let mut inner = Vec::new();
    expand_source(source, &mut inner, depth);
    let mut text = String::new();
    for lit in &inner {
        push_lit(&mut text, lit);
    }
    Lit::Group(text)
}

/// Expand TeX source (an `\of` argument or a group) into `out`.
fn expand_source(source: &str, out: &mut Vec<Lit>, depth: usize) {
    if depth >= MAX_LITERAL_DEPTH {
        out.push(Lit::Group(source.to_string()));
        return;
    }
    let toks = tokenize(source);
    let mut i = 0;
    while i < toks.len() {
        expand_literal(&toks, &mut i, out, depth + 1);
    }
}

/// Print an expanded literal unit as siunitx does: `.` separates factors with
/// `\,`, `/` stays a slash, and `^` / `_` take the next token as a script of
/// the text since the last separator or script.
fn format_literal(items: &[Lit]) -> String {
    let mut out = String::new();
    let mut separator = "";
    for chunk in items.split(|lit| *lit == Lit::Char('.')) {
        for piece in chunk.split(|lit| *lit == Lit::Char('/')) {
            let mut text = String::new();
            let mut k = 0;
            while k < piece.len() {
                let lit = &piece[k];
                k += 1;
                let script = match lit {
                    Lit::Char('^') => "^",
                    Lit::Char('_') => "_",
                    other => {
                        push_lit(&mut text, other);
                        continue;
                    },
                };
                // A script marker with nothing after it is dropped.
                let Some(arg) = piece.get(k) else {
                    break;
                };
                k += 1;
                add_literal(&mut out, &mut separator, &mut text);
                let mut arg_text = String::new();
                match arg {
                    Lit::Group(g) => push_source(&mut arg_text, g),
                    other => push_lit(&mut arg_text, other),
                }
                out.push_str(script);
                if script == "^" {
                    out.push('{');
                    out.push_str(&arg_text);
                    out.push('}');
                } else {
                    out.push_str("{\\mathrm{");
                    out.push_str(&arg_text);
                    out.push_str("}}");
                }
            }
            add_literal(&mut out, &mut separator, &mut text);
            separator = "/";
        }
        separator = "\\,";
    }
    out
}

/// siunitx's `\__siunitx_unit_format_literal_add:n`: the pending separator
/// once anything is printed, then the text so far in `\mathrm`. siunitx also
/// drops a slash with nothing before it (`/s`, `\per s`); it is kept here.
fn add_literal(out: &mut String, separator: &mut &str, text: &mut String) {
    if !out.is_empty() || *separator == "/" {
        out.push_str(separator);
    }
    if !text.is_empty() {
        out.push_str("\\mathrm{");
        out.push_str(text);
        out.push('}');
        text.clear();
    }
    *separator = "";
}

fn push_lit(out: &mut String, lit: &Lit) {
    match lit {
        // A `_` or `^` reaching here is inside a group or a script, where it
        // stays a script marker.
        Lit::Char(c @ ('_' | '^')) => out.push(*c),
        Lit::Char(c) => push_escaped(out, c.encode_utf8(&mut [0; 4])),
        Lit::Source(s) => out.push_str(s),
        Lit::Group(g) => {
            out.push('{');
            push_source(out, g);
            out.push('}');
        },
    }
}

// ---------------------------------------------------------------------------
// Angles
// ---------------------------------------------------------------------------

/// Translate an `\ang{...}` body: `30` → `30°`, `1;2;3` → `1°2′3″`.
#[must_use]
pub fn ang_to_latex(body: &str) -> String {
    let body = body.trim();
    if body.contains(';') {
        let mut out = String::new();
        for (idx, part) in body.split(';').enumerate() {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            out.push_str(&format_number(&clean_number(part)));
            out.push(match idx {
                0 => '\u{00B0}', // °
                1 => '\u{2032}', // ′
                _ => '\u{2033}', // ″
            });
        }
        out
    } else if body.is_empty() {
        String::new()
    } else {
        format!("{}\u{00B0}", format_number(&clean_number(body)))
    }
}

// ---------------------------------------------------------------------------
// Ranges and lists
// ---------------------------------------------------------------------------

/// siunitx's `range-phrase`, `\ \text{to}\ `.
const RANGE_PHRASE: &str = "\\text{ to }";

/// `\numrange{a}{b}` → `a to b`.
#[must_use]
pub fn numrange_to_latex(a: &str, b: &str) -> String {
    format!("{}{RANGE_PHRASE}{}", num_to_latex(a), num_to_latex(b))
}

/// `\numlist{a;b;c}` → `a, b and c` (best-effort).
#[must_use]
pub fn numlist_to_latex(body: &str) -> String {
    let items: Vec<String> = body
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(num_to_latex)
        .collect();
    join_list(&items)
}

/// `\SIlist{a;b;c}{unit}` → `a u, b u and c u` (`list-units = repeat`).
fn silist_to_latex(body: &str, unit: &Unit) -> String {
    let items: Vec<String> = body
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| quantity_to_latex(s, unit))
        .collect();
    join_list(&items)
}

/// Join formatted items with commas and a trailing "and".
fn join_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [head @ .., last] => {
            let mut out = head.join("\\text{, }");
            out.push_str("\\text{ and }");
            out.push_str(last);
            out
        },
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Push text into a `\mathrm{}` body, escaping LaTeX specials.
fn push_escaped(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '%' | '&' | '_' | '#' | '$' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            },
            '\\' => out.push_str("\\backslash "),
            _ => out.push(c),
        }
    }
}

/// Push TeX source from the input (an argument or group body): commands and
/// groups are kept, and a bare special that would end or break the rewrite
/// (`%`, `#`, `&`, `$`) is escaped.
fn push_source(out: &mut String, source: &str) {
    let mut chars = source.chars();
    while let Some(c) = chars.next() {
        match c {
            // A lone trailing backslash would escape the rewrite's own brace.
            '\\' => {
                if let Some(next) = chars.next() {
                    out.push('\\');
                    out.push(next);
                }
            },
            '%' | '&' | '#' | '$' => {
                out.push('\\');
                out.push(c);
            },
            _ => out.push(c),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::translate;
    use crate::convert::{from_latex, from_latex_with};
    use crate::error::{Config, Strictness};

    fn mathml(latex: &str) -> String {
        from_latex(latex)
            .expect("parse should succeed")
            .to_mathml()
            .expect("mathml render should succeed")
    }

    /// Translate one `\name<arguments>` input, which must be read whole.
    fn translated(input: &str) -> String {
        let name: String = input[1..]
            .chars()
            .take_while(char::is_ascii_alphabetic)
            .collect();
        let (rest, latex) = translate(&name, &input[1 + name.len()..]);
        assert_eq!(rest, "", "{input}: unread input");
        latex
    }

    /// The audit table: each input and the LaTeX it rewrites to, which is
    /// what siunitx v3 prints with its standard settings, apart from the
    /// differences listed in the module documentation.
    const AUDIT: &[(&str, &str)] = &[
        // Reported: spaces in a literal unit are ignored; unit macros print symbols.
        (r"\si{k g}", r"\mathrm{kg}"),
        (r"\si{k \gram}", r"\mathrm{kg}"),
        (r"\si{\kilo g}", r"\mathrm{kg}"),
        (r"\si{\square\metre}", r"\mathrm{m}^{2}"),
        (r"\si{\cubic\metre}", r"\mathrm{m}^{3}"),
        // Power macros.
        (r"\si{\metre\squared}", r"\mathrm{m}^{2}"),
        (r"\si{\metre\cubed}", r"\mathrm{m}^{3}"),
        // Non-SI units accepted for use with the SI.
        (r"\si{\hour}", r"\mathrm{h}"),
        (r"\si{\minute}", r"\mathrm{min}"),
        (r"\si{\day}", r"\mathrm{d}"),
        (r"\si{\degree}", r"\mathrm{°}"),
        (r"\si{\litre}", r"\mathrm{L}"),
        (r"\si{\liter}", r"\mathrm{L}"),
        (r"\si{\tonne}", r"\mathrm{t}"),
        (r"\si{\electronvolt}", r"\mathrm{eV}"),
        (r"\si{\bel}", r"\mathrm{B}"),
        (r"\si{\decibel}", r"\mathrm{dB}"),
        (r"\si{\neper}", r"\mathrm{Np}"),
        (r"\si{\hectare}", r"\mathrm{ha}"),
        (r"\si{\astronomicalunit}", r"\mathrm{au}"),
        (r"\si{\dalton}", r"\mathrm{Da}"),
        (r"\si{\arcminute}", r"\mathrm{′}"),
        (r"\si{\arcsecond}", r"\mathrm{″}"),
        (r"\si{\percent}", r"\mathrm{\%}"),
        // SI base and coherent derived units.
        (r"\si{\kilogram}", r"\mathrm{kg}"),
        (r"\si{\gram}", r"\mathrm{g}"),
        (r"\si{\metre}", r"\mathrm{m}"),
        (r"\si{\meter}", r"\mathrm{m}"),
        (r"\si{\second}", r"\mathrm{s}"),
        (r"\si{\ampere}", r"\mathrm{A}"),
        (r"\si{\kelvin}", r"\mathrm{K}"),
        (r"\si{\mole}", r"\mathrm{mol}"),
        (r"\si{\candela}", r"\mathrm{cd}"),
        (r"\si{\becquerel}", r"\mathrm{Bq}"),
        (r"\si{\degreeCelsius}", r"\mathrm{°C}"),
        (r"\si{\celsius}", r"\mathrm{°C}"),
        (r"\si{\coulomb}", r"\mathrm{C}"),
        (r"\si{\farad}", r"\mathrm{F}"),
        (r"\si{\gray}", r"\mathrm{Gy}"),
        (r"\si{\hertz}", r"\mathrm{Hz}"),
        (r"\si{\henry}", r"\mathrm{H}"),
        (r"\si{\joule}", r"\mathrm{J}"),
        (r"\si{\katal}", r"\mathrm{kat}"),
        (r"\si{\lumen}", r"\mathrm{lm}"),
        (r"\si{\lux}", r"\mathrm{lx}"),
        (r"\si{\newton}", r"\mathrm{N}"),
        (r"\si{\ohm}", r"\mathrm{Ω}"),
        (r"\si{\pascal}", r"\mathrm{Pa}"),
        (r"\si{\radian}", r"\mathrm{rad}"),
        (r"\si{\siemens}", r"\mathrm{S}"),
        (r"\si{\sievert}", r"\mathrm{Sv}"),
        (r"\si{\steradian}", r"\mathrm{sr}"),
        (r"\si{\tesla}", r"\mathrm{T}"),
        (r"\si{\volt}", r"\mathrm{V}"),
        (r"\si{\watt}", r"\mathrm{W}"),
        (r"\si{\weber}", r"\mathrm{Wb}"),
        // SI and binary prefixes.
        (r"\si{\quecto\gram}", r"\mathrm{qg}"),
        (r"\si{\ronto\gram}", r"\mathrm{rg}"),
        (r"\si{\yocto\gram}", r"\mathrm{yg}"),
        (r"\si{\zepto\gram}", r"\mathrm{zg}"),
        (r"\si{\atto\gram}", r"\mathrm{ag}"),
        (r"\si{\femto\gram}", r"\mathrm{fg}"),
        (r"\si{\pico\gram}", r"\mathrm{pg}"),
        (r"\si{\nano\gram}", r"\mathrm{ng}"),
        (r"\si{\micro\gram}", r"\mathrm{µg}"),
        (r"\si{\milli\gram}", r"\mathrm{mg}"),
        (r"\si{\centi\metre}", r"\mathrm{cm}"),
        (r"\si{\deci\metre}", r"\mathrm{dm}"),
        (r"\si{\deca\metre}", r"\mathrm{dam}"),
        (r"\si{\deka\metre}", r"\mathrm{dam}"),
        (r"\si{\hecto\pascal}", r"\mathrm{hPa}"),
        (r"\si{\kilo\metre}", r"\mathrm{km}"),
        (r"\si{\mega\hertz}", r"\mathrm{MHz}"),
        (r"\si{\giga\hertz}", r"\mathrm{GHz}"),
        (r"\si{\tera\hertz}", r"\mathrm{THz}"),
        (r"\si{\peta\byte}", r"\mathrm{PB}"),
        (r"\si{\exa\byte}", r"\mathrm{EB}"),
        (r"\si{\zetta\byte}", r"\mathrm{ZB}"),
        (r"\si{\yotta\byte}", r"\mathrm{YB}"),
        (r"\si{\ronna\gram}", r"\mathrm{Rg}"),
        (r"\si{\quetta\gram}", r"\mathrm{Qg}"),
        (r"\si{\kibi\byte}", r"\mathrm{KiB}"),
        (r"\si{\mebi\bit}", r"\mathrm{Mibit}"),
        // Abbreviations (inside a unit only: `\pm` is a picometre).
        (r"\si{\km}", r"\mathrm{km}"),
        (r"\si{\kg}", r"\mathrm{kg}"),
        (r"\si{\ms}", r"\mathrm{ms}"),
        (r"\si{\MHz}", r"\mathrm{MHz}"),
        (r"\si{\kWh}", r"\mathrm{kW}\mathrm{h}"),
        (r"\si{\pm}", r"\mathrm{pm}"),
        (r"\si{\mohm}", r"\mathrm{mΩ}"),
        (r"\si{\uL}", r"\mathrm{µL}"),
        // `\per` in the default `per-mode = power`, generic powers, qualifiers,
        // cancel and highlight.
        (r"\si{\metre\per\second}", r"\mathrm{m}\,\mathrm{s}^{-1}"),
        (
            r"\si{\metre\per\second\squared}",
            r"\mathrm{m}\,\mathrm{s}^{-2}",
        ),
        (r"\si{\per\second}", r"\mathrm{s}^{-1}"),
        (
            r"\si{\joule\per\mole\per\kelvin}",
            r"\mathrm{J}\,\mathrm{mol}^{-1}\,\mathrm{K}^{-1}",
        ),
        (r"\si{\per\square\metre}", r"\mathrm{m}^{-2}"),
        (
            r"\si{\kilo\metre\per\hour}",
            r"\mathrm{km}\,\mathrm{h}^{-1}",
        ),
        (r"\si{\metre\tothe{4}}", r"\mathrm{m}^{4}"),
        (r"\si{\raiseto{4}\metre}", r"\mathrm{m}^{4}"),
        (r"\si{\per\metre\tothe{-2}}", r"\mathrm{m}^{2}"),
        (r"\si{\gram\of{N}}", r"\mathrm{g}_{\mathrm{N}}"),
        (r"\si{\cancel\metre}", r"\cancel{\mathrm{m}}"),
        (
            r"\si{\highlight{red}\metre}",
            r"\textcolor{red}{\mathrm{m}}",
        ),
        (r"\si{\newton\metre}", r"\mathrm{N}\,\mathrm{m}"),
        // Parts siunitx reports and drops: dangling, duplicate, misplaced.
        (r"\si{\per\squared}", r""),
        (r"\si{\squared\metre}", r"\mathrm{m}"),
        (r"\si{\kilo\mega\metre}", r"\mathrm{km}"),
        // Literal units: `.`, `~`, `/`, `^`, `_`, `\cdot`, digits, spaces.
        (r"\si{kg.m/s^2}", r"\mathrm{kg}\,\mathrm{m}/\mathrm{s}^{2}"),
        (r"\si{m/s}", r"\mathrm{m}/\mathrm{s}"),
        (r"\si{kg~m}", r"\mathrm{kg}\,\mathrm{m}"),
        (r"\si{m^2}", r"\mathrm{m}^{2}"),
        (r"\si{s^{-1}}", r"\mathrm{s}^{-1}"),
        (r"\si{s^-1}", r"\mathrm{s}^{-}\mathrm{1}"),
        (r"\si{m_e}", r"\mathrm{m}_{\mathrm{e}}"),
        (r"\si{kg m s^{-1}}", r"\mathrm{kgms}^{-1}"),
        (r"\si{m2}", r"\mathrm{m2}"),
        (r"\si{m\cdot s}", r"\mathrm{m\cdot s}"),
        (r"\si{\metre\cdot\second}", r"\mathrm{m\cdot s}"),
        (r"\si{N\,m}", r"\mathrm{N\,m}"),
        (r"\si{\kilo\metre\per s}", r"\mathrm{km}/\mathrm{s}"),
        // Unknown commands stay commands (the parser reports them).
        (r"\si{\foo}", r"\mathrm{\foo }"),
        (r"\si{\metre\foo}", r"\mathrm{m\foo }"),
        (r"\si{x\foo y}", r"\mathrm{x\foo y}"),
        (r"\si{\%}", r"\mathrm{\%}"),
        (r"\si{\micro m}", r"\mathrm{µm}"),
        (r"\si{µm}", r"\mathrm{µm}"),
        (r"\si{\Omega}", r"\mathrm{\Omega }"),
        // Numbers.
        (r"\num{12345}", r"12\,345"),
        (r"\num{1234}", r"1234"),
        (r"\num{0.123456}", r"0.123\,456"),
        (r"\num{1.23e4}", r"1.23\times10^{4}"),
        (r"\num{1.2e0}", r"1.2"),
        (r"\num{e3}", r"10^{3}"),
        (r"\num{-3.14}", r"-3.14"),
        (r"\num{+5}", r"5"),
        (r"\num{.5}", r"0.5"),
        (r"\num{1.}", r"1"),
        (r"\num{1,5}", r"1.5"),
        (r"\num{1 234 567}", r"1\,234\,567"),
        (r"\num{1.2(3)}", r"1.2(3)"),
        (r"\num{1234.5(6)e7}", r"1234.5(6)\times10^{7}"),
        (r"\num{1.2 +- 0.1}", r"1.2(1)"),
        (r"\num{1.2\pm0.1}", r"1.2(1)"),
        (r"\num{1.23\pm0.5}", r"1.23(50)"),
        (r"\num{1.2\pm0.05}", r"1.20(5)"),
        (r"\num{12.3\pm1.5}", r"12.3(15)"),
        (r"\num{1.2\pm0.1e3}", r"1.2(1)\times10^{3}"),
        (r"\num{\approx 5}", r"\approx5"),
        (r"\num{<5}", r"<5"),
        (r"\num{\pm 5}", r"\pm5"),
        (r"\num{1d3}", r"1\times10^{3}"),
        // Quantities.
        (
            r"\SI{9.81}{\metre\per\second\squared}",
            r"9.81\,\mathrm{m}\,\mathrm{s}^{-2}",
        ),
        (
            r"\SI{5}{kg.m/s^2}",
            r"5\,\mathrm{kg}\,\mathrm{m}/\mathrm{s}^{2}",
        ),
        (r"\SI{37}{\degreeCelsius}", r"37\,\mathrm{°C}"),
        (r"\qty{30}{\degree}", r"30\mathrm{°}"),
        (r"\qty{5}{\percent}", r"5\,\mathrm{\%}"),
        (r"\qty{3}{\nano\metre}", r"3\,\mathrm{nm}"),
        (r"\qty{1.2}{}", r"1.2"),
        (r"\qty{a+b}", r"\left(a+b\right)"),
        (r"\SI{3}{\kilo g}", r"3\,\mathrm{kg}"),
        // Angles, ranges and lists.
        (r"\ang{30}", r"30°"),
        (r"\ang{1;2;3}", r"1°2′3″"),
        (r"\ang{;;3}", r"3″"),
        (r"\ang{1.5}", r"1.5°"),
        (r"\numrange{1}{10}", r"1\text{ to }10"),
        (
            r"\SIrange{1}{10}{\metre}",
            r"1\,\mathrm{m}\text{ to }10\,\mathrm{m}",
        ),
        (
            r"\qtyrange{1}{10}{\degree}",
            r"1\mathrm{°}\text{ to }10\mathrm{°}",
        ),
        (r"\SIrange{1}{10}{}", r"1\text{ to }10"),
        (r"\numlist{1;2;3}", r"1\text{, }2\text{ and }3"),
        (r"\numlist{1;2}", r"1\text{ and }2"),
        (
            r"\SIlist{1;2;3}{\metre}",
            r"1\,\mathrm{m}\text{, }2\,\mathrm{m}\text{ and }3\,\mathrm{m}",
        ),
        (
            r"\qtylist{1;2}{\degree}",
            r"1\mathrm{°}\text{ and }2\mathrm{°}",
        ),
        // More units and edge cases.
        (r"\si{\N}", r"\mathrm{N}"),
        (r"\si{\degree\per\second}", r"\mathrm{°}\,\mathrm{s}^{-1}"),
        (r"\si{\ohm\metre}", r"\mathrm{Ω}\,\mathrm{m}"),
        (r"\si{\micro\metre}", r"\mathrm{µm}"),
        (r"\si{\square\kilo\metre}", r"\mathrm{km}^{2}"),
        (r"\si{\per\kilogram}", r"\mathrm{kg}^{-1}"),
        (r"\si{\metre\squared\squared}", r"\mathrm{m}^{2}"),
        (r"\si{\tothe{0.5}\metre}", r"\mathrm{m}"),
        (r"\si{\metre\tothe{0.5}}", r"\mathrm{m}^{0.5}"),
        (r"\si{\per\metre\squared}", r"\mathrm{m}^{-2}"),
        (r"\si{\square\metre\of{x}}", r"\mathrm{m}_{\mathrm{x}}^{2}"),
        (r"\si{\metre\per}", r"\mathrm{m}"),
        (r"\si{\kilo}", r"\mathrm{k}"),
        (r"\si{}", r""),
        (r"\si{ }", r""),
        (r"\si{m..s}", r"\mathrm{m}\,\,\mathrm{s}"),
        (r"\si{/s}", r"/\mathrm{s}"),
        (r"\si{m^}", r"\mathrm{m}"),
        (r"\si{\per kg}", r"/\mathrm{kg}"),
        (r"\si{\square m}", r"\mathrm{m}^{2}"),
        (r"\si{\of{x} m}", r"\mathrm{\ (x)m}"),
        (r"\si{\highlight{red}m}", r"\mathrm{\textcolor{red}{m}}"),
        (r"\si{\cancel m}", r"\mathrm{m}"),
        (r"\si{m^2^3}", r"\mathrm{m}^{2}^{3}"),
        (
            r"\si{\metre\squared\per\second\cubed}",
            r"\mathrm{m}^{2}\,\mathrm{s}^{-3}",
        ),
        (
            r"\si{\Hz\per\square\metre}",
            r"\mathrm{Hz}\,\mathrm{m}^{-2}",
        ),
        // Unit macros inside groups and script arguments of a literal unit.
        (
            r"\si{\kilogram\per{\metre\cubed}}",
            r"\mathrm{kg}/\mathrm{{m^{3}}}",
        ),
        (r"\si{{\kilo\metre}}", r"\mathrm{{km}}"),
        (r"\si{kg/{\metre\cubed}}", r"\mathrm{kg}/\mathrm{{m^{3}}}"),
        (r"\si{m_{\kilo}}", r"\mathrm{m}_{\mathrm{k}}"),
        (r"\si{{\pmol}}", r"\mathrm{{pmol}}"),
        (r"\si{{\kilo\metre}^2}", r"\mathrm{{km}}^{2}"),
        (r"\si{m^{\kilo}}", r"\mathrm{m}^{k}"),
        (r"\si{m^\metre}", r"\mathrm{m}^{m}"),
        (r"\si{m\tothe{\kilo}}", r"\mathrm{m}^{k}"),
        (r"\si{\raiseto{\kilo}m}", r"\mathrm{m}^{k}"),
        (r"\si{m\square}", r"\mathrm{m}^{2}"),
        (r"\si{{m_e}}", r"\mathrm{{m_e}}"),
        // Symbolic `\of` keeps its argument, as siunitx does.
        (r"\si{\metre\of{\kilo}}", r"\mathrm{m}_{\mathrm{\kilo}}"),
        // Parts with no unit: printed when no unit at all follows.
        (r"\si{\square}", r"{}^{2}"),
        (r"\si{\kilo\square}", r"\mathrm{k}^{2}"),
        (r"\si{\per}", r""),
        (r"\si{\per\kilo}", r"\mathrm{k}"),
        (r"\si{\metre\kilo}", r"\mathrm{m}"),
        (r"\si{\tothe{\kilo}}", r""),
        (r"\SI{5}{\kilo\metre\milli}", r"5\,\mathrm{km}"),
        (
            r"\qtyrange{1}{2}{\kilo}",
            r"1\,\mathrm{k}\text{ to }2\,\mathrm{k}",
        ),
        // Numbers: braces, leading zeros, negative zero.
        (r"\num{2E{3}}", r"2\times10^{3}"),
        (r"\num{{1}.5}", r"1.5"),
        (r"\num{0822.5}", r"822.5"),
        (r"\num{00}", r"0"),
        (r"\num{0.5}", r"0.5"),
        (r"\num{-0}", r"0"),
        (r"\num{-0.0}", r"0.0"),
        (r"\num{-0.\pm0.001}", r"0.000(1)"),
        (r"\num{-e3}", r"-10^{3}"),
        // Known limitation: the parser's expansions of `\N` and `\celsius`.
        (r"\si{\mathbb{N}}", r"\mathrm{N}"),
        (r"\si{℃}", r"\mathrm{°C}"),
    ];

    /// Rewrites TeX rejects too (a double superscript), so they are reading
    /// errors.
    const AUDIT_ERRORS: &[&str] = &[r"\si{m^2^3}"];

    /// The inputs siunitx reports an error for and recovers from, and the
    /// warnings they give, in either mode.
    const WARNINGS: &[(&str, &[&str])] = &[
        (
            r"\si{\per\squared}",
            &[
                r"found power part before the first unit: \squared; ignored",
                "found per part with no unit; ignored",
            ],
        ),
        (
            r"\si{\squared\metre}",
            &[r"found power part before the first unit: \squared; ignored"],
        ),
        (
            r"\si{\kilo\mega\metre}",
            &[r"duplicate prefix part \mega; ignored"],
        ),
        (
            r"\si{\metre\squared\squared}",
            &[r"duplicate power part \squared; ignored"],
        ),
        (
            r"\si{\tothe{0.5}\metre}",
            &[r"found power part before the first unit: \tothe; ignored"],
        ),
        (
            r"\si{\metre\per}",
            &["found per part with no unit; ignored"],
        ),
        (
            r"\si{\kilo}",
            &["found prefix part with no unit; printed alone"],
        ),
        (
            r"\si{\square}",
            &["found power part with no unit; printed alone"],
        ),
        (
            r"\si{\kilo\square}",
            &[
                "found power part with no unit; printed alone",
                "found prefix part with no unit; printed alone",
            ],
        ),
        (r"\si{\per}", &["found per part with no unit; ignored"]),
        (
            r"\si{\per\kilo}",
            &[
                "found per part with no unit; ignored",
                "found prefix part with no unit; printed alone",
            ],
        ),
        (
            r"\si{\metre\kilo}",
            &["found prefix part with no unit; ignored"],
        ),
        (
            r"\si{\tothe{\kilo}}",
            &[r"found power part before the first unit: \tothe; ignored"],
        ),
        (
            r"\SI{5}{\kilo\metre\milli}",
            &["found prefix part with no unit; ignored"],
        ),
        // A unit repeated in a range is reported once.
        (
            r"\qtyrange{1}{2}{\kilo}",
            &["found prefix part with no unit; printed alone"],
        ),
    ];

    /// The undefined commands the table's rows are meant to give.
    const UNDEFINED: &[&str] = &[r"\foo", r"\kilo"];

    #[test]
    fn audit_table_translations() {
        for (input, expected) in AUDIT {
            assert_eq!(translated(input), *expected, "{input}");
        }
    }

    /// Every rewrite in the table reads back, strictly, with no diagnostics
    /// but the undefined-command warnings and the siunitx errors of
    /// [`WARNINGS`].
    #[test]
    fn audit_table_reads_back() {
        for (input, _) in AUDIT {
            let result = from_latex_with(input, &Config::default());
            if AUDIT_ERRORS.contains(input) {
                assert!(result.is_err(), "{input}: expected an error");
                continue;
            }
            let result = result.unwrap_or_else(|error| panic!("{input}: {error}"));
            let expected: Vec<String> = WARNINGS
                .iter()
                .filter(|(row, _)| row == input)
                .flat_map(|(_, messages)| messages.iter().map(|m| format!("{input}: {m}")))
                .collect();
            let siunitx: Vec<String> = result
                .diagnostics()
                .iter()
                .filter(|d| {
                    !UNDEFINED
                        .iter()
                        .any(|name| d.message == format!("undefined control sequence {name}"))
                })
                .map(|d| d.message.clone())
                .collect();
            assert_eq!(siunitx, expected, "{input}");
            result
                .to_mathml()
                .unwrap_or_else(|error| panic!("{input}: {error}"));
        }
    }

    /// The siunitx errors are warnings in either mode, once for a unit
    /// however often it is printed.
    #[test]
    fn siunitx_errors_are_warnings_in_either_mode() {
        for (input, messages) in WARNINGS {
            assert!(AUDIT.iter().any(|(row, _)| row == input), "{input}");
            let lenient = Config::default().with_strictness(Strictness::Lenient);
            let result = from_latex_with(input, &lenient).unwrap();
            let got: Vec<&str> = result
                .diagnostics()
                .iter()
                .map(|d| d.message.as_str())
                .collect();
            let expected: Vec<String> = messages.iter().map(|m| format!("{input}: {m}")).collect();
            assert_eq!(got, expected, "{input}");
            let span = result.diagnostics()[0].span.expect("span");
            assert_eq!((span.start, span.end), (0, input.len()), "{input}");
        }
    }

    /// A `\pm` inside braces does not split the number, so the rewrite
    /// stays balanced.
    #[test]
    fn pm_inside_braces_does_not_split() {
        for input in [
            r"\num{24{x10\pm73}}",
            r"\num{87{\pm}}",
            r"\num{{-+-D6}}",
            r"\num{{\}\pm1}}",
            r"\num{\{µ\pm1}",
        ] {
            let latex = translated(input);
            let mut depth = 0i32;
            let mut escaped = false;
            for c in latex.chars() {
                match c {
                    _ if escaped => escaped = false,
                    '\\' => escaped = true,
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {},
                }
                assert!(depth >= 0, "{input}: {latex}");
            }
            assert_eq!(depth, 0, "{input}: {latex}");
            from_latex_with(input, &Config::default())
                .unwrap_or_else(|error| panic!("{input}: {latex}: {error}"));
        }
        assert_eq!(translated(r"\num{1.2\pm0.1}"), "1.2(1)");
    }

    /// siunitx unit errors are capped like undefined commands: 100, then one
    /// summary.
    #[test]
    fn siunitx_warnings_are_capped() {
        let input = format!(r"\si{{{}\metre}}", r"\kilo".repeat(5000));
        let result = from_latex_with(&input, &Config::default()).unwrap();
        let diagnostics = result.diagnostics();
        assert_eq!(diagnostics.len(), 101, "{:?}", diagnostics.last());
        assert_eq!(
            diagnostics[100].message,
            "4899 more siunitx unit errors not listed"
        );
        let input = r"\si{\kilo}".repeat(500);
        let result = from_latex_with(&input, &Config::default()).unwrap();
        assert_eq!(result.diagnostics().len(), 101);
    }

    #[test]
    fn literal_unit_spaces_are_ignored() {
        for input in [r"\si{kg}", r"\si{k g}", r"\si{k \gram}", r"\si{\kilo g}"] {
            assert_eq!(mathml(input), mathml(r"\si{\kilo\gram}"), "{input}");
        }
    }

    #[test]
    fn unit_macros_print_their_symbols() {
        let square = mathml(r"\si{\square\metre}");
        assert!(square.contains("<msup>"), "{square}");
        assert!(
            !square.contains("square") && !square.contains(">s</mi>"),
            "{square}"
        );
        let hour = mathml(r"\si{\hour}");
        assert!(
            hour.contains(">h</mi>") && !hour.contains(">o</mi>"),
            "{hour}"
        );
        let dot = mathml(r"\si{m\cdot s}");
        assert!(
            dot.contains('\u{22C5}') || dot.contains('\u{00B7}'),
            "{dot}"
        );
        assert!(!dot.contains(">c</mi>"), "{dot}");
    }

    /// Package macros the parser expands before the unit is read (gensymb's
    /// `\degree`, KaTeX's `\N`) still act as siunitx's unit macros.
    #[test]
    fn expanded_package_macros_are_unit_macros() {
        let degree = mathml(r"\qty{30}{\degree}");
        assert!(!degree.contains("<mspace"), "{degree}");
        let per = mathml(r"\si{\degree\per\second}");
        assert!(per.contains("<msup>") && !per.contains(">/<"), "{per}");
        let newton = mathml(r"\si{\N}");
        assert!(newton.contains(">N</mi>"), "{newton}");
        assert!(!newton.contains('\u{2115}'), "{newton}");
        let micro = mathml(r"\si{\micro\metre\per\second}");
        assert!(
            micro.contains('\u{00B5}') && micro.contains("<msup>"),
            "{micro}"
        );
    }

    /// An unknown command in a unit is reported and kept as an undefined
    /// command, as in any other math; it is not printed as its name.
    #[test]
    fn unknown_unit_command_is_an_undefined_command() {
        for strictness in [Strictness::Strict, Strictness::Lenient] {
            let config = Config::default().with_strictness(strictness);
            let result = from_latex_with(r"\SI{3}{\metre\foo}", &config).unwrap();
            let [warning] = result.diagnostics() else {
                panic!("{:?}", result.diagnostics());
            };
            assert_eq!(warning.message, r"undefined control sequence \foo");
            let ml = result.to_mathml().unwrap();
            assert!(ml.contains("<merror>") && ml.contains(r"\foo"), "{ml}");
            assert!(!ml.contains(">f</mi>"), "{ml}");
        }
    }

    #[test]
    fn num_groups_long_integer() {
        let ml = mathml(r"\num{12345}");
        assert!(ml.contains("<mn>12</mn>"), "expected first group in {ml}");
        assert!(ml.contains("<mn>345</mn>"), "expected second group in {ml}");
        assert!(ml.contains("<mspace"), "expected thin space in {ml}");
    }

    #[test]
    fn num_short_integer_not_grouped() {
        let ml = mathml(r"\num{1234}");
        assert!(
            ml.contains("<mn>1234</mn>"),
            "expected ungrouped number in {ml}"
        );
        assert!(
            !ml.contains("<mspace"),
            "did not expect a thin space in {ml}"
        );
    }

    #[test]
    fn num_scientific_notation() {
        let ml = mathml(r"\num{1.23e4}");
        assert!(ml.contains("<mn>1.23</mn>"), "expected mantissa in {ml}");
        assert!(ml.contains('\u{00D7}'), "expected × in {ml}");
        assert!(
            ml.contains("<msup>"),
            "expected exponent superscript in {ml}"
        );
        assert!(ml.contains("<mn>10</mn>") && ml.contains("<mn>4</mn>"));
    }

    #[test]
    fn num_decimal_and_sign() {
        let ml = mathml(r"\num{-3.14}");
        assert!(ml.contains("<mn>3.14</mn>"), "expected decimal in {ml}");
        assert!(
            ml.contains('\u{2212}') || ml.contains('-'),
            "expected minus in {ml}"
        );
    }

    #[test]
    fn num_concise_uncertainty() {
        let ml = mathml(r"\num{1.2(3)}");
        assert!(ml.contains("<mn>1.2</mn>"));
        assert!(ml.contains('(') && ml.contains(')'));
        assert!(ml.contains("<mn>3</mn>"));
    }

    /// siunitx's standard `uncertainty-mode = compact` prints a `\pm`
    /// uncertainty in parentheses.
    #[test]
    fn num_pm_uncertainty_is_compact() {
        for input in [
            r"\num{1.2 +- 0.1}",
            r"\num{1.2\pm0.1}",
            r"\num{1.2 \pm 0.1}",
        ] {
            let ml = mathml(input);
            assert!(!ml.contains('\u{00B1}'), "{input}: {ml}");
            assert!(
                ml.contains("<mn>1</mn>") && ml.contains('('),
                "{input}: {ml}"
            );
        }
        // Not a number: kept with its `\pm`.
        assert!(mathml(r"\num{a \pm b}").contains('\u{00B1}'));
    }

    #[test]
    fn si_quantity_with_unit_macros() {
        let ml = mathml(r"\SI{9.81}{\metre\per\second\squared}");
        assert!(ml.contains("<mn>9.81</mn>"), "expected number in {ml}");
        assert!(
            ml.contains("mathvariant=\"normal\""),
            "expected upright units in {ml}"
        );
        assert!(
            ml.contains(">m</mi>") && ml.contains(">s</mi>"),
            "expected m and s in {ml}"
        );
        assert!(
            !ml.contains("<mo>/</mo>"),
            "per-mode = power: no slash in {ml}"
        );
        assert!(ml.contains("<mn>2</mn>"), "expected the power -2 in {ml}");
    }

    #[test]
    fn si_quantity_with_literal_unit() {
        let ml = mathml(r"\SI{5}{kg.m/s^2}");
        assert!(ml.contains("<mn>5</mn>"));
        assert!(
            ml.contains("mathvariant=\"normal\""),
            "expected upright units in {ml}"
        );
        assert!(ml.contains("<mo>/</mo>"), "expected slash in {ml}");
        assert!(ml.contains("<msup>"));
    }

    #[test]
    fn si_unit_dot_is_a_thin_space() {
        let ml = mathml(r"\si{kg.m.s^{-1}}");
        assert!(ml.contains("mathvariant=\"normal\""));
        assert!(
            ml.contains("<mspace"),
            "expected thin space between units in {ml}"
        );
    }

    #[test]
    fn si_prefixed_unit() {
        let ml = mathml(r"\si{\kilo\gram}");
        assert!(ml.contains("mathvariant=\"normal\""));
        assert!(
            ml.contains(">k</mi>") || ml.contains("kg"),
            "expected kg in {ml}"
        );
        assert!(ml.contains(">g</mi>") || ml.contains("kg"));
    }

    #[test]
    fn qty_v3_quantity() {
        let ml = mathml(r"\qty{3}{\nano\metre}");
        assert!(ml.contains("<mn>3</mn>"));
        assert!(ml.contains("mathvariant=\"normal\""));
        assert!(ml.contains(">n</mi>") || ml.contains("nm"));
    }

    #[test]
    fn qty_single_arg_keeps_physics_parens() {
        // Arity-based coexistence: `\qty{x}` keeps physics' auto-sized parens.
        let ml = mathml(r"\qty{a+b}");
        assert!(
            ml.contains('(') && ml.contains(')'),
            "expected parens in {ml}"
        );
    }

    #[test]
    fn unit_v3_spelling() {
        assert_eq!(
            mathml(r"\unit{\metre\per\second}"),
            mathml(r"\si{\metre\per\second}")
        );
    }

    #[test]
    fn ang_degrees() {
        let ml = mathml(r"\ang{30}");
        assert!(ml.contains("<mn>30</mn>"));
        assert!(ml.contains('\u{00B0}'), "expected ° in {ml}");
    }

    #[test]
    fn ang_dms() {
        let ml = mathml(r"\ang{1;2;3}");
        assert!(ml.contains('\u{00B0}'), "expected ° in {ml}");
        assert!(ml.contains('\u{2032}'), "expected ′ in {ml}");
        assert!(ml.contains('\u{2033}'), "expected ″ in {ml}");
    }

    /// Whether the MathML holds siunitx's range phrase, `to` between spaces.
    fn has_range_phrase(ml: &str) -> bool {
        ml.split("<mtext>")
            .skip(1)
            .filter_map(|text| text.split("</mtext>").next())
            .any(|text| text.trim() == "to")
    }

    #[test]
    fn numrange_to_phrase() {
        let ml = mathml(r"\numrange{1}{10}");
        assert!(ml.contains("<mn>1</mn>"));
        assert!(ml.contains("<mn>10</mn>"));
        assert!(has_range_phrase(&ml), "expected the range phrase in {ml}");
    }

    #[test]
    fn si_range_repeats_unit() {
        let ml = mathml(r"\SIrange{1}{10}{\metre}");
        assert!(has_range_phrase(&ml), "expected the range phrase in {ml}");
        assert_eq!(
            ml.matches(">m</mi>").count(),
            2,
            "expected unit m twice in {ml}"
        );
        assert!(ml.contains("mathvariant=\"normal\""));
    }

    #[test]
    fn numlist_best_effort() {
        let ml = mathml(r"\numlist{1;2;3}");
        assert!(
            ml.contains("<mn>1</mn>") && ml.contains("<mn>2</mn>") && ml.contains("<mn>3</mn>")
        );
        assert!(ml.contains("and"), "expected 'and' in list {ml}");
    }

    #[test]
    fn options_are_ignored() {
        let ml = mathml(r"\num[round-mode=places]{3.1415}");
        assert!(
            ml.contains("<mn>3.1415</mn>"),
            "expected number despite options in {ml}"
        );
    }

    #[test]
    fn sisetup_is_ignored() {
        let ml = mathml(r"\sisetup{round-mode=places}\num{5}");
        assert!(ml.contains("<mn>5</mn>"));
    }

    #[test]
    fn malformed_does_not_panic() {
        for input in [
            r"\num{",
            r"\SI{1}",
            r"\si{",
            r"\ang{}",
            r"\numrange{1}",
            r"\si{\per\squared}",
            r"\si{\tothe}",
            r"\si{\raiseto}",
            r"\si{\highlight}",
            r"\si{\of}",
            r"\si{\square}",
            r"\si{m^}",
            r"\si{_}",
            r"\si{\square\square\square\square\square\square\square\square\square\square m}",
            r"\si{\of{\of{\of{\of{\of{\of{\of{\of{\of{\of{x}}}}}}}}}}}",
            r"\si{\highlight{\highlight{\highlight}}}",
            r"\si{a\}",
            r"\num{1.2\pm}",
            r"\num{\pm}",
            r"\num{1e}",
        ] {
            let _ = from_latex(input).and_then(|c| c.to_mathml());
            let lenient = Config::default().with_strictness(Strictness::Lenient);
            let _ = from_latex_with(input, &lenient).and_then(|c| c.to_mathml());
        }
    }

    #[test]
    fn degree_celsius_unit() {
        // `\degreeCelsius` (and the deprecated `\celsius`) is siunitx's °C.
        let ml = mathml(r"\SI{37}{\degreeCelsius}");
        assert!(ml.contains("<mn>37</mn>"), "expected number in {ml}");
        assert!(
            ml.contains('\u{00B0}') && ml.contains(">C</mi>"),
            "expected °C in {ml}"
        );
        assert!(
            ml.contains("mathvariant=\"normal\""),
            "expected upright unit in {ml}"
        );
        assert_eq!(mathml(r"\si{\celsius}"), mathml(r"\si{\degreeCelsius}"));
    }

    #[test]
    fn num_leading_zero_for_bare_decimal() {
        // `\num{.5}` → `0.5` (siunitx supplies the omitted leading zero).
        let ml = mathml(r"\num{.5}");
        assert!(ml.contains("<mn>0.5</mn>"), "expected 0.5 in {ml}");
        let neg = mathml(r"\num{-.5}");
        assert!(
            neg.contains("<mn>0.5</mn>"),
            "expected -0.5 mantissa in {neg}"
        );
    }

    #[test]
    fn si_range_empty_unit_no_trailing_thin_space() {
        // `\SIrange{1}{10}{}`: an empty unit must not leave a trailing `\,`.
        let ml = mathml(r"\SIrange{1}{10}{}");
        assert!(ml.contains("<mn>1</mn>") && ml.contains("<mn>10</mn>"));
        assert!(
            !ml.contains("<mspace"),
            "did not expect a trailing thin space in {ml}"
        );
    }

    #[test]
    fn per_squared_no_dangling_slash() {
        // `\si{\per\squared}` must not emit a bare `/^2`; siunitx reports the
        // dangling parts and drops them.
        let ml = mathml(r"\si{\per\squared}");
        assert!(
            !ml.contains("<mo>/</mo>"),
            "did not expect a dangling slash in {ml}"
        );
    }
}
