mod braket;
mod commands;
mod dimension;
mod hbox;
mod infix;
mod place;
mod plain;
mod text_accent;

use nom::IResult;
use nom::bytes::complete::{tag, take_while, take_while1};
use nom::character::complete::char;
use smallvec::SmallVec;
use std::collections::{HashMap, HashSet};

use crate::ast::arena::{AstArena, RuleDashes};
use crate::ast::compact::{CompactExpr, CompactNode, NodeId, NodeSpan, StrId};
use crate::ast::*;
use crate::error::{
    CompactParseResult, Config, Diagnostic, DiagnosticCode, DiagnosticKind, DiagnosticMetadata,
    Error, ParseResult, Result, Span, Strictness,
};
use crate::unicode::decode_script_scalar;
use crate::unicode::fonts::{is_lone_greek_capital, latex_font_to_style};
use crate::unicode::symbols::{
    UNNAMED_NARY, is_operator_command, latex_to_unicode, lookup_command, operator_has_limits,
};

use place::{Buffers, Place};

use super::error::LatexParseError;
use super::preprocess::{ExpansionFailure, preprocess_cow};

pub(crate) const MAX_PARSE_DEPTH: u32 = 128;

/// Recovery is deliberately a slow path.  A failed `parse_node_list` may
/// have walked most of its input before returning, and retrying every suffix
/// can otherwise turn a short malformed formula into quadratic work.  Charge
/// each retry by the size of the suffix it was given and allow only a small
/// linear multiple of the input through recovery.  The floor keeps ordinary
/// short malformed formulas useful without affecting the hot path.
const RECOVERY_WORK_MULTIPLIER: usize = 8;
const MIN_RECOVERY_WORK: usize = 1024;

#[inline]
fn recovery_work_limit(input_len: usize) -> usize {
    input_len
        .saturating_mul(RECOVERY_WORK_MULTIPLIER)
        .max(MIN_RECOVERY_WORK)
}

/// The package rewrites of one formula (`\pu`, `\ce`, siunitx, physics)
/// read at most 64 times its source, as macro expansion may make, and at
/// least 256 KiB: a formula of a kilobyte reads about 20 KB of rewrites.
const REWRITE_MULTIPLIER: usize = 64;
const MIN_REWRITE_BYTES: usize = 256 << 10;

#[inline]
fn rewrite_cap(source_len: usize) -> usize {
    source_len
        .saturating_mul(REWRITE_MULTIPLIER)
        .max(MIN_REWRITE_BYTES)
}

// ---------------------------------------------------------------------------
// Byte scanning helpers
// ---------------------------------------------------------------------------

/// Skip past leading ASCII whitespace bytes, returning the count of
/// whitespace bytes consumed.
///
/// All whitespace bytes (0x20 space, 0x09 tab, 0x0A LF, 0x0D CR) are
/// single-byte ASCII, so the returned offset is a valid UTF-8 boundary.
#[inline]
fn skip_ws_bytes(input: &[u8]) -> usize {
    input
        .iter()
        .position(|&b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        .unwrap_or(input.len())
}

/// Trim leading/trailing ASCII whitespace like `str::trim`, but keep a single
/// trailing whitespace character when it immediately follows a backslash. This
/// prevents destroying backslash-space commands such as `\ ` or `\\ ` during
/// trimming. Non-ASCII spaces are literal math characters, not source spacing.
fn trim_latex_input(input: &str) -> &str {
    let trimmed_start = input.trim_start_matches(|c: char| c.is_ascii_whitespace());

    let mut end = trimmed_start.len();
    while end > 0 {
        let b = trimmed_start.as_bytes()[end - 1];
        if !b.is_ascii_whitespace() {
            break;
        }
        // Preserve the whitespace that belongs to a trailing backslash command.
        if end >= 2 && trimmed_start.as_bytes()[end - 2] == b'\\' {
            break;
        }
        end -= 1;
    }
    &trimmed_start[..end]
}

/// The ASCII characters read as symbols, with the class `classify_char` gives
/// them.
#[inline]
fn is_symbol_byte(b: u8) -> bool {
    matches!(
        b,
        b'+' | b'-'
            | b'*'
            | b'/'
            | b'='
            | b'<'
            | b'>'
            | b'!'
            | b','
            | b';'
            | b':'
            | b'.'
            | b'?'
            | b'\''
            | b'|'
            | b'@'
            | b'('
            | b')'
            | b'['
            | b']'
    )
}

// ---------------------------------------------------------------------------
// Standalone helpers (stateless — no arena access needed)
// ---------------------------------------------------------------------------

#[inline]
fn ws(input: &str) -> IResult<&str, ()> {
    let skip = skip_ws_bytes(input.as_bytes());
    Ok((&input[skip..], ()))
}

/// Boundaries at which a scanner-level `\relax` leaves an empty unbraced
/// script argument. The following token must remain for the enclosing parser
/// (or for a complementary script) rather than escaping as a sibling.
#[inline]
fn script_argument_boundary(input: &str) -> bool {
    is_table_boundary(input)
        || input.starts_with('}')
        || is_cr_row_separator(input)
        || matches!(input.as_bytes().first(), Some(b'^' | b'_' | b'\''))
        || strip_control_word(input, "right").is_some()
        || strip_control_word(input, "middle").is_some()
}

/// Consume consecutive `\\limits`, `\\nolimits` and `\\displaylimits`
/// modifiers after an operator. TeX permits repeated placement modifiers and
/// the last modifier determines the operator's placement; `\\displaylimits`
/// restores the operator's default placement. A control-word boundary is
/// required so that names such as `\\limitsize` remain ordinary commands.
#[inline]
fn consume_limit_modifiers(mut input: &str) -> (&str, Option<LimitStyle>) {
    let mut style = None;
    loop {
        let skip = skip_ws_bytes(input.as_bytes());
        let trimmed = &input[skip..];
        let Some((rest, next_style)) = [
            ("\\limits", LimitStyle::AboveBelow),
            ("\\nolimits", LimitStyle::SubSup),
            ("\\displaylimits", LimitStyle::Default),
        ]
        .into_iter()
        .find_map(|(command, next_style)| {
            let rest = trimmed.strip_prefix(command)?;
            rest.chars()
                .next()
                .is_none_or(|ch| !ch.is_ascii_alphabetic())
                .then_some((rest, next_style))
        }) else {
            // Leave whitespace that did not lead to a modifier unread.
            return (input, style);
        };
        style = Some(next_style);
        input = rest;
    }
}

/// Whether `input` starts with what can be the argument of `\overbracket`:
/// a token or group, not the end of a list or a script.
fn starts_bracket_body(input: &str) -> bool {
    let input = &input[skip_ws_bytes(input.as_bytes())..];
    !(input.is_empty()
        || matches!(input.as_bytes()[0], b'}' | b'^' | b'_' | b'&' | b'\'')
        || input.starts_with("\\\\")
        || is_table_boundary(input)
        || is_cr_row_separator(input)
        || strip_control_word(input, "right").is_some()
        || strip_control_word(input, "middle").is_some())
}

#[inline]
fn starts_limit_modifier(input: &str) -> bool {
    let trimmed = &input[skip_ws_bytes(input.as_bytes())..];
    ["\\limits", "\\nolimits"].into_iter().any(|command| {
        let Some(rest) = trimmed.strip_prefix(command) else {
            return false;
        };
        rest.chars()
            .next()
            .is_none_or(|ch| !ch.is_ascii_alphabetic())
    })
}

/// The command at the start of `input` that cannot be a script argument
/// and is not rejected elsewhere: a `\color` switch, or a line break.
fn script_rejected_command(input: &str) -> Option<&'static str> {
    if input.starts_with("\\\\") {
        Some("\\\\")
    } else if strip_control_word(input, "color").is_some() {
        Some("\\color")
    } else if strip_control_word(input, "newline").is_some() {
        Some("\\newline")
    } else if is_cr_row_separator(input) {
        Some("\\cr")
    } else {
        None
    }
}

/// Whether the next command is a text-size or math-style declaration. Keep
/// in step with `ast::normalize::is_operator_body`.
fn starts_declaration(input: &str) -> bool {
    let Some(rest) = input.strip_prefix('\\') else {
        return false;
    };
    let end = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    matches!(
        &rest[..end],
        "tiny"
            | "scriptsize"
            | "footnotesize"
            | "small"
            | "normalsize"
            | "large"
            | "Large"
            | "LARGE"
            | "huge"
            | "Huge"
            | "HUGE"
            | "Small"
            | "SMALL"
            | "Tiny"
            | "sixptsize"
            | "displaystyle"
            | "textstyle"
            | "scriptstyle"
            | "scriptscriptstyle"
    )
}

#[inline]
fn is_table_boundary(input: &str) -> bool {
    input.is_empty()
        || input.starts_with('&')
        || input.starts_with("\\\\")
        || strip_control_word(input, "end").is_some()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScriptMarker {
    Sub,
    Sup,
    Primes,
    UnicodeSub,
    UnicodeSup,
}

impl ScriptMarker {
    fn at(input: &str) -> Option<Self> {
        match *input.as_bytes().first()? {
            b'_' => Some(Self::Sub),
            b'^' => Some(Self::Sup),
            b'\'' => Some(Self::Primes),
            byte if !byte.is_ascii() => {
                let (sub, _) = decode_script_scalar(input.chars().next()?)?;
                Some(if sub {
                    Self::UnicodeSub
                } else {
                    Self::UnicodeSup
                })
            },
            _ => None,
        }
    }

    fn is_subscript(self) -> bool {
        matches!(self, Self::Sub | Self::UnicodeSub)
    }
    fn is_unicode(self) -> bool {
        matches!(self, Self::UnicodeSub | Self::UnicodeSup)
    }
}

/// Whether a script marker has reached a token boundary without an argument.
/// An unmatched opening group is treated the same way, since a lenient editor
/// parse should preserve that incomplete group as text and keep later siblings
/// at the enclosing list boundary.
#[inline]
fn script_marker_has_no_argument(input: &str, marker: ScriptMarker) -> bool {
    let marker_len = input.chars().next().map_or(0, char::len_utf8);
    let after = &input[marker_len..];
    let after = &after[skip_ws_bytes(after.as_bytes())..];
    script_argument_boundary(after)
        // A valid braced argument never reaches this helper: `script_fields`
        // returns it successfully. Treating an opening brace as a boundary
        // here avoids rescanning the whole remaining source when the group is
        // incomplete.
        || after.starts_with('{')
        || (marker.is_unicode() && after.is_empty())
}

/// True when an n-ary operator has reached a grammar boundary where an empty
/// body is valid. Other input must be parsed as a real element so malformed
/// bodies propagate their original parser error.
#[inline]
fn is_nary_body_boundary(input: &str) -> bool {
    is_table_boundary(input)
        || input.starts_with('}')
        // FUNCTION APPLICATION applies the operator to the next argument.
        || starts_function_application(input)
        || is_cr_row_separator(input)
        || strip_control_word(input, "right").is_some()
}

/// Whether `input` starts with U+2061 FUNCTION APPLICATION, literal or as
/// `\char` (`\char"2061`, `\char8289`).
fn starts_function_application(input: &str) -> bool {
    input.starts_with('\u{2061}')
        || strip_control_word(input, "char")
            .and_then(|rest| LatexCompactParser::character_code(rest).ok())
            .is_some_and(|(_, ch)| ch == '\u{2061}')
}

/// A bare character in the math parser would not reconstruct an ordinary
/// symbol made by TeX's character primitive.
pub(crate) const fn ascii_ordinary_needs_char(ch: char) -> bool {
    match ch {
        // `is_symbol_byte` whose class is ordinary (see `classify_char`), the
        // symbols with a control symbol, and the double quote.
        '!' | '.' | '/' | '?' | '\'' | '@' | '#' | '$' | '%' | '&' | '"' => false,
        _ => ch.is_ascii(),
    }
}

/// A single-glyph delimiter contributed by a supported package, such as
/// amsfonts' `\ulcorner`. Consulted only after the core table misses.
#[cold]
fn package_delimiter(name: &str) -> Option<char> {
    let (text, _) = crate::latex::packages::lookup_package_symbol(name)?;
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) if !ch.is_alphanumeric() => Some(ch),
        _ => None,
    }
}

/// The source of a `\genfrac` delimiter argument from `consumed`, the text
/// that reading it took: its group's body without surrounding white space or
/// the `\relax` TeX skips around a delimiter, or its one token. TeX looks for
/// a delimiter past white space and `\relax`, so one before the delimiter is
/// skipped; one after it (`{\lbrace\relax}`) comes before the next delimiter
/// or the rule thickness, where it is skipped too.
fn genfrac_delimiter_token(consumed: &str) -> &str {
    // TeX's white space: space, tab and the line ends.
    let consumed = consumed.trim_ascii();
    let Some(body) = consumed
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
    else {
        return consumed;
    };
    let mut body = body.trim_ascii();
    while body.starts_with("\\r")
        && let Some(rest) = strip_control_word(body, "relax")
    {
        body = rest.trim_ascii_start();
    }
    // A `\relax` at the end, unless its backslash is the second of `\\`.
    while let Some(rest) = body.strip_suffix("\\relax")
        && rest.bytes().rev().take_while(|&byte| byte == b'\\').count() % 2 == 0
    {
        body = rest.trim_ascii_end();
    }
    body
}

/// The math style that a `\genfrac` style argument forces, as amsmath's
/// `\ifcase` reads an integer: `0` display, `1` text, `2` script, and any
/// other scriptscript. An empty argument forces none, and so here does one
/// that is no integer (TeX's "Missing number").
fn genfrac_style(text: &str) -> Option<u8> {
    let mut text = text.trim_ascii();
    let mut negative = false;
    // TeX's optional signs, each with white space after it.
    while let Some(rest) = text.strip_prefix(['+', '-']) {
        negative ^= text.starts_with('-');
        text = rest.trim_ascii_start();
    }
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let digits = text.trim_start_matches('0');
    Some(match digits {
        "" => 0,
        _ if negative => 3,
        "1" => 1,
        "2" => 2,
        _ => 3,
    })
}

/// A TeX `<number>` at the start of `input`, after optional white space: `"`
/// and uppercase hexadecimal digits, `'` and octal digits, or decimal digits,
/// then the one optional space that ends it. With the rest of the input.
fn tex_number(input: &str) -> Option<(u32, &str)> {
    let input = input.trim_ascii_start();
    let (radix, digits) = match input.as_bytes().first()? {
        b'"' => (16, &input[1..]),
        b'\'' => (8, &input[1..]),
        _ => (10, input),
    };
    // TeX's hexadecimal digits are `0`–`9` and `A`–`F` only.
    let len = digits
        .bytes()
        .take_while(|&byte| match radix {
            16 => byte.is_ascii_digit() || (b'A'..=b'F').contains(&byte),
            8 => (b'0'..=b'7').contains(&byte),
            _ => byte.is_ascii_digit(),
        })
        .count();
    if len == 0 {
        return None;
    }
    let value = u32::from_str_radix(&digits[..len], radix).ok()?;
    let rest = &digits[len..];
    Some((value, rest.strip_prefix(' ').unwrap_or(rest)))
}

/// The delimiter that a `\delimiter` code names in LaTeX's fonts, by its low
/// 24 bits (the small and the large variant; the class above them does not
/// matter to a delimiter): those of LaTeX's and amsmath's delimiter commands
/// and of the characters with a delimiter code. The null code `0` is none,
/// `Some(None)`. Codes in a font family a package allocates (amssymb's
/// corners) depend on the document and are not known, and one past 27 bits
/// is TeX's "Bad delimiter code".
fn delimiter_code(code: u32) -> Option<Option<char>> {
    if code > 0x07FF_FFFF {
        return None;
    }
    Some(Some(match code & 0x00FF_FFFF {
        0 => return Some(None),
        0x02_8300 => '(',
        0x02_9301 => ')',
        0x05_B302 => '[',
        0x05_D303 => ']',
        0x02_F30E => '/',
        0x26_A30C => '|',
        0x26_B30D => '\u{2016}',
        0x26_E30F => '\\',
        0x26_6308 => '{',
        0x26_7309 => '}',
        0x26_830A => '\u{27E8}',
        0x26_930B => '\u{27E9}',
        0x26_2304 => '\u{230A}',
        0x26_3305 => '\u{230B}',
        0x26_4306 => '\u{2308}',
        0x26_5307 => '\u{2309}',
        0x22_2378 => '\u{2191}',
        0x22_3379 => '\u{2193}',
        0x26_C33F => '\u{2195}',
        0x22_A37E => '\u{21D1}',
        0x22_B37F => '\u{21D3}',
        0x26_D377 => '\u{21D5}',
        0x26_A33C => ARROWVERT,
        0x26_B33D => ARROWVERT_DOUBLE,
        0x33_E33E => BRACEVERT,
        0x33_A33A => '\u{27EE}',
        0x33_B33B => '\u{27EF}',
        0x37_A340 => '\u{23B0}',
        0x37_B341 => '\u{23B1}',
        _ => return None,
    }))
}

/// TeX's extensible pieces as delimiters: `\arrowvert` and `\bracevert` as
/// MathJax spells them, and `\Arrowvert` as the parallel sign, apart from
/// `\|` (U+2016): its large variants are wider in TeX's fonts.
pub(crate) const ARROWVERT: char = '\u{23D0}';
pub(crate) const ARROWVERT_DOUBLE: char = '\u{2225}';
pub(crate) const BRACEVERT: char = '\u{23AA}';

/// Whether `token`, the source of a `\genfrac` delimiter argument (see
/// [`genfrac_delimiter_token`]), is a delimiter on its side (`left`). TeX
/// takes a character with a delimiter code (`( ) [ ] < > / |`, and `.` for
/// none) or a control sequence defined by `\delimiter`: LaTeX's, amsmath's
/// `\lvert` family, amssymb's corners and stmaryrd's `\llbracket` and
/// `\rrbracket`. KaTeX draws an opening symbol of its delimiter list on the
/// left and a closing one on the right, which adds `\lparen`, `\rparen` and
/// the Unicode brackets. pdfLaTeX reports anything else as "Missing
/// delimiter (. inserted)" and sets the null delimiter, and KaTeX drops it
/// without a word: it is read as no delimiter, with a warning.
pub(crate) fn is_genfrac_delimiter(token: &str, left: bool) -> bool {
    if let Some(name) = token.strip_prefix('\\') {
        if let Some(code) = name.strip_prefix("delimiter") {
            // `\delimiter` and a code this reader knows (see `delimiter_code`).
            return tex_number(code).is_some_and(|(code, rest)| {
                rest.trim_ascii().is_empty() && delimiter_code(code).is_some()
            });
        }
        // By the first two letters, to compare one or two names.
        return match name.as_bytes() {
            [b'{' | b'}' | b'|'] => true,
            [side @ (b'l' | b'r'), second, rest @ ..] => match second {
                b'b' => matches!(rest, b"race" | b"rack"),
                b'a' => rest == b"ngle",
                b'f' => rest == b"loor",
                b'c' => rest == b"eil",
                b'v' | b'V' => rest == b"ert",
                b'g' => rest == b"roup",
                b'm' => rest == b"oustache",
                b'l' => *side == b'l' && matches!(rest, b"corner" | b"bracket"),
                b'r' if *side == b'l' => rest == b"corner",
                b'r' => rest == b"bracket",
                b'p' => (*side == b'l') == left && rest == b"aren",
                _ => false,
            },
            [b'u' | b'U', b'p', rest @ ..] => matches!(rest, b"arrow" | b"downarrow"),
            [b'u', b'l' | b'r', rest @ ..] => rest == b"corner",
            [b'd' | b'D', rest @ ..] => rest == b"ownarrow",
            [b'v' | b'V', rest @ ..] => rest == b"ert",
            [b'b', b'a', rest @ ..] => rest == b"ckslash",
            [b'b', b'r', rest @ ..] => rest == b"acevert",
            [b'a' | b'A', rest @ ..] => rest == b"rrowvert",
            _ => false,
        };
    }
    let mut chars = token.chars();
    let (Some(ch), None) = (chars.next(), chars.next()) else {
        return false;
    };
    matches!(ch, '(' | ')' | '[' | ']' | '<' | '>' | '/' | '|' | '.')
        || if left {
            matches!(
                ch,
                '\u{27E8}' | '\u{230A}' | '\u{2308}' | '\u{27EE}' | '\u{23B0}'
            )
        } else {
            matches!(
                ch,
                '\u{27E9}' | '\u{230B}' | '\u{2309}' | '\u{27EF}' | '\u{23B1}'
            )
        }
}

/// The commands TeX adds nothing to a math list for, which scripts after them
/// see through (see `split_transparent_before_field`).
const TRANSPARENT_COMMANDS: [&str; 3] = ["relax", "nonumber", "notag"];

fn classify_char(c: char) -> SymbolKind {
    // All callers guard with is_symbol_byte.
    crate::unicode::symbols::ascii_class(c)
        .unwrap_or_else(|| unreachable!("classify_char called with non-symbol byte: {c:?}"))
}

/// The symbol a class atom of operator glyphs is read as (see
/// `Parser::glyph_run_symbol`): its class and the glyphs, or `None` when the
/// content is no such run. The LaTeX writer spells such an atom as that run.
pub(crate) fn glyph_run_text(
    arena: &AstArena,
    atom_type: MathAtomType,
    content: NodeId,
) -> Option<(SymbolKind, String)> {
    let kind = match atom_type {
        MathAtomType::Ord => SymbolKind::Ordinary,
        MathAtomType::Rel => SymbolKind::Relation,
        MathAtomType::Bin => SymbolKind::BinaryOp,
        MathAtomType::Punct => SymbolKind::Punctuation,
        _ => return None,
    };
    let CompactNode::Row(span) = *arena.node(content) else {
        return None;
    };
    let members = arena.children(span);
    if members.len() < 2 {
        return None;
    }
    let mut text = String::new();
    let mut atoms: SmallVec<[crate::ast::atoms::AtomType; 4]> = SmallVec::new();
    for &member in members {
        let (glyph, atom) = run_glyph(arena, member)?;
        text.push(glyph);
        atoms.push(atom);
    }
    (crate::unicode::operators::is_glyph_run(&text) && crate::ast::atoms::is_unspaced_list(&atoms))
        .then_some((kind, text))
}

/// One glyph of a run in a class atom (`\mathrel{\approx\approx}`) and its
/// TeX atom: an ordinary symbol, relation, binary operator or punctuation of
/// one glyph, or one braced, which is ordinary. Brackets, bars and large
/// operators keep their own handling.
fn run_glyph(arena: &AstArena, id: NodeId) -> Option<(char, crate::ast::atoms::AtomType)> {
    if arena.attrs(id).is_some() {
        return None;
    }
    let glyph = |id: NodeId| match *arena.node(id) {
        CompactNode::Symbol(kind, sid)
            if matches!(
                kind,
                SymbolKind::Ordinary
                    | SymbolKind::Relation
                    | SymbolKind::BinaryOp
                    | SymbolKind::Punctuation
            ) && arena.attrs(id).is_none() =>
        {
            let text = arena.str_val(sid);
            let mut chars = text.chars();
            let ch = chars.next()?;
            chars
                .next()
                .is_none()
                .then(|| (ch, crate::ast::atoms::symbol_atom(kind, text)))
        },
        _ => None,
    };
    match *arena.node(id) {
        CompactNode::Symbol(..) => glyph(id),
        CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        } => glyph(content).map(|(ch, _)| (ch, crate::ast::atoms::AtomType::Ord)),
        CompactNode::Row(span) => match arena.children(span) {
            &[only] => glyph(only).map(|(ch, _)| (ch, crate::ast::atoms::AtomType::Ord)),
            _ => None,
        },
        _ => None,
    }
}

fn negate_char(ch: char) -> Option<char> {
    match ch {
        '=' => Some('\u{2260}'),
        '<' => Some('\u{226E}'),
        '>' => Some('\u{226F}'),
        '\u{2208}' => Some('\u{2209}'),
        '\u{2282}' => Some('\u{2284}'),
        '\u{2283}' => Some('\u{2285}'),
        '\u{2286}' => Some('\u{2288}'),
        '\u{2287}' => Some('\u{2289}'),
        '\u{2261}' => Some('\u{2262}'),
        '\u{223C}' => Some('\u{2241}'),
        '\u{2264}' => Some('\u{2270}'),
        '\u{2265}' => Some('\u{2271}'),
        '\u{227A}' => Some('\u{2280}'),
        '\u{227B}' => Some('\u{2281}'),
        '\u{2203}' => Some('\u{2204}'),
        // The LaTeX writer's `\not\ni`: `\notni` is in neither MathJax nor
        // amssymb.
        '\u{220B}' => Some('\u{220C}'),
        _ => None,
    }
}

fn text_character_code(input: &str) -> Option<(&str, char)> {
    let (rest, ch) = LatexCompactParser::character_code(input).ok()?;
    // TeX consumes the space token terminating a character number. A
    // following explicit control-space is part of the text and stays.
    Some((
        rest.trim_start_matches(|c: char| c.is_ascii_whitespace()),
        ch,
    ))
}

/// Nesting bound for braced accent arguments (`\'{\'{…}}`) decoded recursively.
/// Deeper accents are dropped and their argument decoded inline.
const MAX_TEXT_ACCENT_DEPTH: usize = 16;

/// What follows the opening `$` of `$\backslash$`, a backslash in text
/// (`\textbackslash`, which MathJax 4's text macros lack).
pub(super) const TEXT_BACKSLASH_MATH: &str = "\\backslash$";

/// What follows the opening `$` of `$\boldsymbol{\backslash}$`, the LaTeX
/// writer's backslash in bold text.
pub(super) const BOLD_TEXT_BACKSLASH_MATH: &str = "\\boldsymbol{\\backslash}$";

/// Process raw LaTeX text-mode content: strip braces, handle `~`, `\ `, dashes,
/// accents, etc.
fn clean_text_content(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    push_text_content(&mut out, raw, 0);
    out
}

/// Where the argument an accent at `pos` would take ends (see
/// [`push_text_accent`]): after a braced group (the rest of the run when it
/// is not closed), a control word or one character.
fn text_accent_argument_end(
    raw: &str,
    pos: usize,
    braces: &mut Option<Vec<(usize, usize)>>,
) -> usize {
    let bytes = raw.as_bytes();
    let mut i = pos;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    match bytes.get(i) {
        Some(b'{') => {
            let pairs = braces.get_or_insert_with(|| text_brace_pairs(raw));
            pairs
                .binary_search_by_key(&i, |&(open, _)| open)
                .map_or(raw.len(), |index| pairs[index].1 + 1)
        },
        Some(b'\\') => {
            let mut end = i + 1;
            while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
                end += 1;
            }
            end
        },
        _ => raw[i..].chars().next().map_or(i, |ch| i + ch.len_utf8()),
    }
}

/// Single character produced by a text-mode control word used as an accent
/// base (`\'\i`, `\"\o`).
fn text_control_word_char(name: &str) -> Option<char> {
    text_accent::special_letter(name)
        .or_else(|| crate::unicode::symbols::latex_to_unicode(name))
        .or_else(|| {
            super::packages::lookup_package_symbol(name).and_then(|(text, _)| text.chars().next())
        })
}

/// Matched `{`/`}` byte positions of a text run, sorted by the opening brace,
/// skipping escaped braces. Built once per run in O(n) so repeated accent
/// argument lookups never rescan an unbalanced run (`\'{\'{…` split by
/// inline math).
fn text_brace_pairs(raw: &str) -> Vec<(usize, usize)> {
    let bytes = raw.as_bytes();
    let mut open = Vec::new();
    let mut pairs = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'{' => open.push(i),
            b'}' => {
                if let Some(start) = open.pop() {
                    pairs.push((start, i));
                }
            },
            _ => {},
        }
        i += 1;
    }
    pairs.sort_unstable();
    pairs
}

/// Apply a text-mode accent to the argument starting at `pos` (after optional
/// spaces, as for any undelimited TeX macro argument): a braced group, a
/// control word such as `\i`, or a single character. Returns the position
/// after the argument, or `None` when there is no usable argument.
/// Beyond [`MAX_TEXT_ACCENT_DEPTH`] the accent is dropped without consuming
/// anything.
fn push_text_accent(
    out: &mut String,
    raw: &str,
    pos: usize,
    mark: char,
    depth: usize,
    braces: &mut Option<Vec<(usize, usize)>>,
) -> Option<usize> {
    if depth >= MAX_TEXT_ACCENT_DEPTH {
        // Drop the accent; the caller decodes its argument inline.
        return Some(pos);
    }
    let bytes = raw.as_bytes();
    let mut i = pos;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    match *bytes.get(i)? {
        b'{' => {
            let pairs = braces.get_or_insert_with(|| text_brace_pairs(raw));
            let close = pairs
                .binary_search_by_key(&i, |&(open, _)| open)
                .ok()
                .map(|index| pairs[index].1)?;
            let mut base = String::new();
            push_text_content(&mut base, &raw[i + 1..close], depth + 1);
            if base.is_empty() {
                return None;
            }
            text_accent::push_accented(out, &base, mark);
            Some(close + 1)
        },
        b'}' => None,
        b'\\' => {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
                end += 1;
            }
            let base = text_control_word_char(&raw[start..end])?;
            text_accent::push_accented(out, base.encode_utf8(&mut [0; 4]), mark);
            while end < bytes.len() && bytes[end].is_ascii_whitespace() {
                end += 1;
            }
            Some(end)
        },
        _ => {
            let base = raw[i..].chars().next()?;
            text_accent::push_accented(out, base.encode_utf8(&mut [0; 4]), mark);
            Some(i + base.len_utf8())
        },
    }
}

fn push_text_content(out: &mut String, raw: &str, depth: usize) {
    let mut braces = None;
    // Where the arguments of the accents that took none end.
    let mut plain_until = 0;
    let bytes = raw.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        match bytes[i] {
            b'{' | b'}' => {
                i += 1;
            }, // strip grouping braces
            b'$' if raw[i + 1..].starts_with(TEXT_BACKSLASH_MATH) => {
                out.push('\\');
                i += 1 + TEXT_BACKSLASH_MATH.len();
            },
            b'$' if raw[i + 1..].starts_with(BOLD_TEXT_BACKSLASH_MATH) => {
                out.push('\\');
                i += 1 + BOLD_TEXT_BACKSLASH_MATH.len();
            },
            b'~' => {
                out.push('\u{00A0}');
                i += 1;
            }, // non-breaking space
            b'\\' if i + 1 < len => {
                match bytes[i + 1] {
                    b' ' => {
                        out.push(' ');
                        i += 2;
                    },
                    b'&' => {
                        out.push('&');
                        i += 2;
                    },
                    b'#' => {
                        out.push('#');
                        i += 2;
                    },
                    b'$' => {
                        out.push('$');
                        i += 2;
                    },
                    b'%' => {
                        out.push('%');
                        i += 2;
                    },
                    b'_' => {
                        out.push('_');
                        i += 2;
                    },
                    b'\\' => {
                        out.push(' ');
                        i += 2;
                    }, // \\ = line break → space
                    b',' => {
                        out.push('\u{2009}');
                        i += 2;
                    }, // thin space
                    b';' => {
                        out.push('\u{2005}');
                        i += 2;
                    }, // medium space
                    _ => {
                        // Consume a control word. TeX drops source whitespace
                        // immediately following it; keep control symbols such
                        // as `\ ` and escaped punctuation on their existing
                        // paths so explicitly requested spaces stay visible.
                        i += 1; // skip backslash
                        let start = i;
                        while i < len && bytes[i].is_ascii_alphabetic() {
                            i += 1;
                        }
                        if &raw[start..i] == "char"
                            && let Some((rest, ch)) = text_character_code(&raw[i..])
                        {
                            out.push(ch);
                            i = len - rest.len();
                            continue;
                        }
                        if i == start && i < len {
                            // A control symbol consumes only its own character,
                            // unless it is an accent (`\'e`) taking an argument.
                            let ch = raw[i..].chars().next().unwrap();
                            i += ch.len_utf8();
                            if let Some(mark) = text_accent::accent_mark(&raw[start..i])
                                && let Some(next) =
                                    push_text_accent(out, raw, i, mark, depth, &mut braces)
                            {
                                i = next;
                            } else {
                                if text_accent::accent_mark(&raw[start..i]).is_some() {
                                    plain_until = plain_until.max(text_accent_argument_end(
                                        raw,
                                        i,
                                        &mut braces,
                                    ));
                                }
                                out.push(ch);
                            }
                            continue;
                        }
                        let name = &raw[start..i];
                        // A control word consumes any following source
                        // whitespace, just as TeX does.
                        while i < len && bytes[i].is_ascii_whitespace() {
                            i += 1;
                        }
                        if let Some(mark) = text_accent::accent_mark(name) {
                            if let Some(next) =
                                push_text_accent(out, raw, i, mark, depth, &mut braces)
                            {
                                i = next;
                            } else {
                                plain_until =
                                    plain_until.max(text_accent_argument_end(raw, i, &mut braces));
                            }
                        } else if let Some(ch) = text_accent::special_letter(name) {
                            out.push(ch);
                        } else if let Some(text) = text_accent::text_symbol(name)
                            && depth == 0
                            && start >= plain_until
                        {
                            // Not in an accent's argument, which reads as
                            // before: no accent goes on these.
                            out.push_str(text);
                        } else if name == "KaTeX" {
                            out.push_str("KaTeX");
                        } else if name == "LaTeX" {
                            out.push_str("LaTeX");
                        } else if name == "TeX" {
                            out.push_str("TeX");
                        } else if name == "relax" {
                            // Native TeX no-op: do not turn `\relax` into
                            // visible identifier letters in a text run.
                        } else if let Some(ch) = crate::unicode::symbols::latex_to_unicode(name) {
                            // A symbol command (`\int`, `\alpha`) keeps its
                            // character rather than vanishing from the text.
                            out.push(ch);
                        } else if let Some((text, _)) = super::packages::lookup_package_symbol(name)
                        {
                            out.push_str(text);
                        }
                        // Otherwise drop the command name. Explicit `\ ` is
                        // handled above and its space is kept.
                    },
                }
            },
            b'-' if i + 2 < len && bytes[i + 1] == b'-' && bytes[i + 2] == b'-' => {
                out.push('\u{2014}'); // em-dash
                i += 3;
            },
            b'-' if i + 1 < len && bytes[i + 1] == b'-' => {
                out.push('\u{2013}'); // en-dash
                i += 2;
            },
            b'`' if i + 1 < len && bytes[i + 1] == b'`' => {
                out.push('\u{201C}'); // left double quote
                i += 2;
            },
            b'\'' if i + 1 < len && bytes[i + 1] == b'\'' => {
                out.push('\u{201D}'); // right double quote
                i += 2;
            },
            _ => {
                // Use raw str slice to correctly handle multi-byte UTF-8 characters.
                let ch = raw[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            },
        }
    }
}

/// Decode literal content of an operatorname argument. Grouping braces are
/// removed, escaped punctuation remains literal, and known core or package
/// commands contribute their Unicode glyph.
fn decode_operator_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '{' | '}' => {},
            '\\' => {
                let Some(next) = chars.peek().copied() else {
                    out.push('\\');
                    break;
                };
                if next.is_ascii_alphabetic() {
                    let mut command = String::new();
                    while let Some(next) = chars.peek().copied() {
                        if next.is_ascii_alphabetic() {
                            command.push(next);
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    // Nested operator constructors contribute their argument to
                    // the printed name. Their script-placement controls have
                    // no glyph. This also applies when a macro expands here.
                    if matches!(
                        command.as_str(),
                        "mathop" | "operatorname" | "limits" | "nolimits" | "displaylimits"
                    ) {
                        while chars.next_if(|ch| ch.is_ascii_whitespace()).is_some() {}
                        if command == "operatorname" && chars.next_if_eq(&'*').is_some() {
                            while chars.next_if(|ch| ch.is_ascii_whitespace()).is_some() {}
                        }
                        continue;
                    }
                    if let Some(unicode) = latex_to_unicode(&command) {
                        out.push(unicode);
                    } else if let Some((unicode, _)) =
                        crate::latex::packages::lookup_package_symbol(&command)
                    {
                        out.push_str(unicode);
                    } else {
                        match command.as_str() {
                            "thinspace" => out.push('\u{2009}'),
                            "medspace" => out.push('\u{205F}'),
                            "enspace" | "enskip" => out.push('\u{2002}'),
                            "quad" => out.push('\u{2001}'),
                            "qquad" => out.push_str("\u{2001}\u{2001}"),
                            _ => out.push_str(&command),
                        }
                    }
                } else {
                    let escaped = chars.next().unwrap_or(next);
                    out.push(match escaped {
                        ',' => '\u{2009}',
                        ':' | '>' => '\u{205F}',
                        ' ' => '\u{00A0}',
                        _ => escaped,
                    });
                }
            },
            _ => out.push(ch),
        }
    }
    out
}

/// Keep literal names, spaces, and single-glyph commands on the string path.
/// A general math command or a script needs the usual parsed math list.
pub(crate) fn operator_name_needs_math(mut input: &str) -> bool {
    while let Some(pos) = input.find(['\\', '_', '^']) {
        let tail = &input[pos..];
        if !tail.starts_with('\\') {
            return true;
        }
        let Some((rest, token)) = super::split_token(tail) else {
            return false;
        };
        let name = &token[1..];
        if !matches!(
            name,
            // Nested named constructors can be expanded macros, including \plim.
            // Their printed text is still collected by decode_operator_name.
            "mathop"
                | "operatorname"
                | "limits"
                | "nolimits"
                | "displaylimits"
                | "thinspace"
                | "medspace"
                | "enspace"
                | "enskip"
                | "quad"
                | "qquad"
                | ","
                | ":"
                | ">"
                | " "
                | "{"
                | "}"
                | "%"
                | "&"
                | "#"
                | "_"
                | "$"
                | "\\"
        ) && latex_to_unicode(name).is_none()
            && super::packages::lookup_package_symbol(name).is_none()
        {
            return true;
        }
        input = rest;
    }
    false
}

/// Parse empheq option list (`box=…,left=…,right=…`), returning the raw value
/// strings for the `box`, `left`, and `right` keys. Splitting respects brace
/// depth so values like `\colorbox{a,b}` are not mis-split. Unknown keys are
/// ignored.
fn parse_empheq_options(opts: &str) -> [Option<&str>; 3] {
    let (mut box_spec, mut left_spec, mut right_spec) = (None, None, None);
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut bytes_end = opts.len();
    let mut parts: SmallVec<[&str; 4]> = SmallVec::new();
    let mut escaped = false;
    for (i, c) in opts.char_indices() {
        if escaped {
            escaped = false;
            bytes_end = i + c.len_utf8();
            continue;
        }
        match c {
            '\\' => escaped = true,
            '{' | '[' => depth += 1,
            '}' | ']' if depth > 0 => depth -= 1,
            ',' if depth <= 0 => {
                parts.push(&opts[start..i]);
                start = i + 1;
            },
            _ => {},
        }
        bytes_end = i + c.len_utf8();
    }
    if start <= bytes_end {
        parts.push(&opts[start..]);
    }
    for part in parts {
        let part = part.trim();
        if let Some((key, val)) = part.split_once('=') {
            // keyval takes the braces off a value, and those inside of them are
            // in the way of no delimiter.
            let mut val = val.trim();
            for _ in 0..2 {
                val = braced(val).unwrap_or(val).trim();
            }
            match key.trim() {
                // `box`, `innerbox` and `outerbox` all wrap the body in a box.
                "box" | "innerbox" | "outerbox" => box_spec = Some(val),
                "left" => left_spec = Some(val),
                "right" => right_spec = Some(val),
                _ => {},
            }
        }
    }
    [box_spec, left_spec, right_spec]
}

/// What is in the braces around all of `text`.
fn braced(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('{')?.strip_suffix('}')?;
    let (mut depth, mut escaped) = (0usize, false);
    for byte in inner.bytes() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'{' => depth += 1,
            b'}' => depth = depth.checked_sub(1)?,
            _ => {},
        }
    }
    (depth == 0 && !escaped).then_some(inner)
}

/// Split a side of an empheq display at the `\empheqlbrace` or the like nearest
/// to the display: what is outside of it, the delimiter, and what is between.
fn split_empheq_delimiter(spec: &str, left: bool) -> Option<(&str, char, &str)> {
    let mut found = None;
    // Where the group that is open began.
    let mut open: Option<usize> = None;
    let mut depth = 0usize;
    let mut at = 0;
    while let Some(byte) = spec.as_bytes().get(at) {
        match byte {
            b'{' => {
                depth += 1;
                open = Some(at);
            },
            b'}' => depth = depth.saturating_sub(1),
            b'\\' => {
                let name = &spec[at + 1..];
                let end = name
                    .find(|ch: char| !ch.is_ascii_alphabetic())
                    .unwrap_or(name.len());
                let (name, after) = name.split_at(end);
                let delimiter = empheq_delimiter(name);
                // A group of the command alone is the command (`{\empheqlbrace}`).
                let alone =
                    open.filter(|&start| depth == 1 && spec[start + 1..at].trim().is_empty());
                let bounds = match (depth, alone) {
                    (0, _) => Some((&spec[..at], after)),
                    (_, Some(start)) => after
                        .trim_start()
                        .strip_prefix('}')
                        .map(|after| (&spec[..start], after)),
                    _ => None,
                };
                if let (Some(delimiter), Some((before, after))) = (delimiter, bounds) {
                    found = Some((before, delimiter, after));
                    if !left {
                        break;
                    }
                }
                // (Also past a brace that is a control symbol.)
                at += end.max(
                    after
                        .chars()
                        .next()
                        .filter(|_| end == 0)
                        .map_or(0, char::len_utf8),
                );
            },
            _ => {},
        }
        at += 1;
    }
    found
}

/// empheq's delimiters as tall as the display.
fn empheq_delimiter(command: &str) -> Option<char> {
    let name = command.strip_prefix("empheq")?;
    Some(match name.strip_prefix("big").unwrap_or(name) {
        "lbrace" => '{',
        "rbrace" => '}',
        "lbrack" => '[',
        "rbrack" => ']',
        "lparen" => '(',
        "rparen" => ')',
        "langle" => '\u{27E8}',
        "rangle" => '\u{27E9}',
        "lvert" | "rvert" => '|',
        "lVert" | "rVert" => '\u{2016}',
        "lfloor" => '\u{230A}',
        "rfloor" => '\u{230B}',
        "lceil" => '\u{2308}',
        "rceil" => '\u{2309}',
        _ => return None,
    })
}

/// Extract the `n`-th `{…}` group from a slice that begins after a command
/// name (e.g. the `{yellow}` of `\colorbox{yellow}`). Returns `""` when the
/// requested group is absent.
fn empheq_brace_arg(mut s: &str, n: usize) -> &str {
    let mut idx = 0;
    loop {
        let open = match s.find('{') {
            Some(p) => p,
            None => return "",
        };
        let after = &s[open + 1..];
        let mut depth = 1i32;
        let mut close = None;
        for (i, c) in after.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                },
                _ => {},
            }
        }
        let close = match close {
            Some(p) => p,
            None => return "",
        };
        if idx == n {
            return &after[..close];
        }
        idx += 1;
        s = &after[close + 1..];
    }
}

/// Inference-line style for a bussproofs inference (`\singleLine`/`\noLine`/
/// `\doubleLine`/…).
#[derive(Clone, Copy, PartialEq, Eq)]
enum BussLine {
    /// A single solid rule (default; also `\solidLine`/`\dottedLine`).
    Single,
    /// Two stacked rules (`\doubleLine`).
    Double,
    /// No rule (`\noLine`): premises sit directly above the conclusion.
    None,
}

/// Per-cell colortbl background directives gathered while scanning the leading
/// tokens of a table cell. Used to wrap cell content in a [`CompactNode::Boxed`]
/// with a background color.
#[derive(Default)]
struct ColortblCell {
    /// Background from `\cellcolor` (or an inline `\columncolor`); takes
    /// precedence over a row background for this cell.
    cell_bg: Option<String>,
    /// Background from `\rowcolor`; applies to every cell of the row.
    row_bg: Option<String>,
}

/// If `input` begins with the control sequence `\<name>` (and the following
/// byte is not alphabetic, so `\rowcolors` is not mistaken for `\rowcolor`),
/// return the slice immediately after the command name.
fn strip_control_word<'a>(input: &'a str, name: &str) -> Option<&'a str> {
    let after = input.strip_prefix('\\')?.strip_prefix(name)?;
    if after
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphabetic)
    {
        None
    } else {
        Some(after)
    }
}

fn legacy_font_style(name: &str) -> Option<TextStyle> {
    Some(match name {
        "rm" => TextStyle::Normal,
        "it" | "mit" => TextStyle::Italic,
        "bf" => TextStyle::Bold,
        "sf" => TextStyle::SansSerif,
        "tt" => TextStyle::Monospace,
        "cal" => TextStyle::Script,
        _ => return None,
    })
}

fn legacy_font_declaration(input: &str) -> Option<(&str, TextStyle)> {
    let tail = input.strip_prefix('\\')?;
    let len = super::control_word_len(tail);
    Some((&tail[len..], legacy_font_style(&tail[..len])?))
}

/// Parse an optional leading `[model]` color-model argument (xcolor color
/// model: `rgb`, `RGB`, `HTML`, `gray`, `cmyk`, …). Returns `(rest, None)` when
/// no bracket group is present.
fn parse_optional_model(input: &str) -> IResult<&str, Option<String>> {
    if input.starts_with('[') {
        let (input, _) = char('[')(input)?;
        let (input, model) = take_while(|c: char| c != ']')(input)?;
        let (input, _) = char(']')(input)?;
        Ok((input, Some(model.trim().to_string())))
    } else {
        Ok((input, None))
    }
}

/// Consume a `{ ... }` group starting at byte offset `start` in `s` (skipping
/// leading whitespace). Returns `(index_after_close_brace, inner)` or `None`
/// when no balanced group is present. Used by array column-spec scanning.
fn take_braced_at(s: &str, start: usize) -> Option<(usize, &str)> {
    let sub = &s[start..];
    let ws_len = sub.len() - sub.trim_start().len();
    let rest = sub[ws_len..].strip_prefix('{')?;
    let open_abs = start + ws_len + 1; // absolute index of first inner char
    let mut depth = 1i32;
    for (rel, ch) in rest.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((open_abs + rel + 1, &rest[..rel]));
                }
            },
            _ => {},
        }
    }
    None
}

/// Map a LaTeX `\paired-delimiter` open/close token to its glyph string
/// (used by `\DeclarePairedDelimiter`). `.` / empty → no delimiter.
fn delim_to_glyph(d: &str) -> String {
    let d = d.trim();
    match d {
        "" | "." => String::new(),
        "\\lceil" => "\u{2308}".into(),
        "\\rceil" => "\u{2309}".into(),
        "\\lfloor" => "\u{230A}".into(),
        "\\rfloor" => "\u{230B}".into(),
        "<" | "\\lt" | "\\langle" => "\u{27E8}".into(),
        ">" | "\\gt" | "\\rangle" => "\u{27E9}".into(),
        "\\{" | "\\lbrace" => "{".into(),
        "\\}" | "\\rbrace" => "}".into(),
        "\\|" | "\\Vert" | "\\lVert" | "\\rVert" => "\u{2016}".into(),
        "\\vert" | "\\lvert" | "\\rvert" => "|".into(),
        "\\backslash" => "\\".into(),
        "(" | ")" | "[" | "]" | "|" | "/" => d.into(),
        _ => d.chars().next().map(|c| c.to_string()).unwrap_or_default(),
    }
}

/// Map a base relation/operator glyph to its precomposed *negated* Unicode
/// codepoint, used by `\centernot` so the slash is centered by the font and the
/// result round-trips to a named negation (e.g. `↛` → `\nrightarrow`). Returns
/// `None` when no precomposed negation exists (the caller then overlays a
/// combining solidus).
fn centernot_precomposed(ch: char) -> Option<char> {
    Some(match ch {
        '=' => '\u{2260}',        // ≠
        '<' => '\u{226E}',        // ≮
        '>' => '\u{226F}',        // ≯
        '\u{2192}' => '\u{219B}', // → ↛
        '\u{2190}' => '\u{219A}', // ← ↚
        '\u{2194}' => '\u{21AE}', // ↔ ↮
        '\u{21D2}' => '\u{21CF}', // ⇒ ⇏
        '\u{21D0}' => '\u{21CD}', // ⇐ ⇍
        '\u{21D4}' => '\u{21CE}', // ⇔ ⇎
        '\u{2208}' => '\u{2209}', // ∈ ∉
        '\u{220B}' => '\u{220C}', // ∋ ∌
        '\u{2282}' => '\u{2284}', // ⊂ ⊄
        '\u{2283}' => '\u{2285}', // ⊃ ⊅
        '\u{2286}' => '\u{2288}', // ⊆ ⊈
        '\u{2287}' => '\u{2289}', // ⊇ ⊉
        '\u{2261}' => '\u{2262}', // ≡ ≢
        '\u{223C}' => '\u{2241}', // ∼ ≁
        '\u{2243}' => '\u{2244}', // ≃ ≄
        '\u{2245}' => '\u{2247}', // ≅ ≇
        '\u{2248}' => '\u{2249}', // ≈ ≉
        '\u{2203}' => '\u{2204}', // ∃ ∄
        '\u{2223}' => '\u{2224}', // ∣ ∤
        '\u{2225}' => '\u{2226}', // ∥ ∦
        '\u{227A}' => '\u{2280}', // ≺ ⊀
        '\u{227B}' => '\u{2281}', // ≻ ⊁
        '\u{2264}' => '\u{2270}', // ≤ ≰
        '\u{2265}' => '\u{2271}', // ≥ ≱
        _ => return None,
    })
}

/// Column alignments, the vertical rule mask and its dashed (arydshln `:`)
/// subset. A boundary with both `|` and `:` draws a solid rule.
type ColumnSpec = (SmallVec<[ColumnAlign; 4]>, u32, u32);

/// Parse an array preamble into its column alignments and separator masks.
///
/// The alignment list is stored in an arena span whose length is a `u16`.
/// Check each append and repetition before allocating or iterating so a
/// compact input such as `*{usize::MAX}{c}` cannot consume unbounded CPU or
/// memory while constructing a preamble that could never be represented.
fn parse_column_spec(spec: &str) -> Result<ColumnSpec> {
    parse_column_spec_at_depth(spec, 0)
}

fn parse_column_spec_at_depth(spec: &str, depth: u32) -> Result<ColumnSpec> {
    if depth >= MAX_PARSE_DEPTH {
        return Err(Error::LimitExceeded {
            kind: crate::error::LimitKind::Depth,
            limit: MAX_PARSE_DEPTH as usize,
        });
    }
    let mut result = SmallVec::new();
    let mut seps: u32 = 0;
    let mut dashed: u32 = 0;
    let mut solid: u32 = 0;
    let mut chars = spec.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            'l' | 'c' | 'r' => {
                if result.len() == AstArena::MAX_CHILDREN {
                    return Err(Error::LimitExceeded {
                        kind: crate::error::LimitKind::ListLength,
                        limit: AstArena::MAX_CHILDREN,
                    });
                }
                result.push(match c {
                    'l' => ColumnAlign::Left,
                    'c' => ColumnAlign::Center,
                    _ => ColumnAlign::Right,
                });
            },
            '|' | ':' => {
                // Set separator bit at current column boundary.
                // Position = number of alignment columns seen so far.
                let pos = result.len();
                if pos < 32 {
                    seps |= 1 << pos;
                    if c == ':' {
                        dashed |= 1 << pos;
                    } else {
                        solid |= 1 << pos;
                    }
                }
            },
            '*'
                // *{n}{pattern} — repeat pattern n times
                if chars.peek() == Some(&'{') => {
                    chars.next(); // consume '{'
                    let mut n_str = String::new();
                    for ch in chars.by_ref() {
                        if ch == '}' {
                            break;
                        }
                        n_str.push(ch);
                    }
                    let count_text = n_str.trim();
                    let n = match count_text.parse::<u64>() {
                        Ok(n) => n,
                        Err(_)
                            if !count_text.is_empty()
                                && count_text.bytes().all(|b| b.is_ascii_digit()) =>
                        {
                            return Err(Error::LimitExceeded {
                                kind: crate::error::LimitKind::ListLength,
                                limit: AstArena::MAX_CHILDREN,
                            });
                        },
                        // Keep the parser's existing recovery for a malformed
                        // non-numeric repeat count (`*{foo}{c}`).
                        Err(_) => 1,
                    };
                    if chars.peek() == Some(&'{') {
                        chars.next(); // consume '{'
                        let mut pattern = String::new();
                        let mut brace_depth = 1u32;
                        for ch in chars.by_ref() {
                            if ch == '{' {
                                brace_depth += 1;
                            }
                            if ch == '}' {
                                brace_depth -= 1;
                                if brace_depth == 0 {
                                    break;
                                }
                            }
                            pattern.push(ch);
                        }
                        let (sub, _sub_seps, _) =
                            parse_column_spec_at_depth(&pattern, depth + 1)?;
                        // An empty pattern has no columns; skip the loop
                        // entirely so even a huge repetition count is O(1).
                        if sub.is_empty() {
                            continue;
                        }
                        let max_repetitions =
                            (AstArena::MAX_CHILDREN - result.len()) / sub.len();
                        if n > max_repetitions as u64 {
                            return Err(Error::LimitExceeded {
                                kind: crate::error::LimitKind::ListLength,
                                limit: AstArena::MAX_CHILDREN,
                            });
                        }
                        for _ in 0..n {
                            result.extend_from_slice(&sub);
                        }
                    }
                },
            _ => {}, // skip @{} and other decorations
        }
    }
    Ok((result, seps, dashed & !solid))
}

/// True if `input` begins with a `\cr` row separator (not `\cross` etc.).
/// Used by table-cell parsing to stop a cell at `\cr`, mirroring the `\cr`
/// branch of [`parse_row_separator`].
fn is_cr_row_separator(input: &str) -> bool {
    input.starts_with("\\cr")
        && !input
            .as_bytes()
            .get(3)
            .is_some_and(|b| b.is_ascii_alphabetic())
}

/// `spaced` is whether spaces may come before the `[dimension]` of `\\`, as
/// in LaTeX's own `array`. The environments of amsmath take only a bracket
/// that follows directly, so that `\\ [a, b]` starts the next row.
fn parse_row_separator(input: &str, spaced: bool) -> IResult<&str, (Option<&str>, RowRules)> {
    let (input, _) = ws(input)?;
    // Accept \\ or \cr as row separator
    let (input, after) =
        if let Ok((rest, _)) = tag::<&str, &str, nom::error::Error<&str>>("\\cr")(input) {
            // \cr must not be followed by alphabetic (to avoid matching \cross etc.)
            if rest
                .as_bytes()
                .first()
                .is_some_and(|b| b.is_ascii_alphabetic())
            {
                return Err(nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::Tag,
                )));
            }
            // The primitive has no argument.
            (rest, None)
        } else {
            let (rest, _) = tag("\\\\")(input)?;
            let (after, _) = ws(rest)?;
            (rest, (spaced || after.len() == rest.len()).then_some(after))
        };
    // Optionally consume [dimension] like [1ex], [3pt]; capture it so the caller
    // can apply the extra inter-row space.
    let argument = after
        .and_then(|after| after.strip_prefix('[')?.split_once(']'))
        // TeX rejects `\\ [a]`; its bracket is more likely content.
        .filter(|(extra, _)| {
            input.starts_with('[') || extra.contains('\\') || dimension::is_length(extra)
        });
    let (input, extra) = match argument {
        Some((extra, rest)) => (rest, Some(extra)),
        None => (input, None),
    };
    let (input, _) = ws(input)?;
    // Consume any rule directives that follow so the caller can record a
    // horizontal rule.
    let (input, rules) = take_table_directives(input);
    Ok((input, (extra, rules)))
}

// ---------------------------------------------------------------------------
// amscd `CD` environment helpers (commutative diagrams)
// ---------------------------------------------------------------------------

/// One lexical token inside a `CD` row.
struct CdToken<'a> {
    /// Whether this token belongs in an *object* column (objects and vertical
    /// connectors `@V`/`@A`/`@|`) as opposed to a *connector* column
    /// (horizontal connectors `@>`/`@<`/`@=`).
    is_object: bool,
    /// Raw text of the token (object text, or the full `@...` command).
    text: &'a str,
}

/// Length (in bytes) of the `CD` body, i.e. the offset of the matching
/// top-level `\end`. Brace-nested `\end` (inside labels) is ignored.
fn cd_body_len(input: &str) -> usize {
    let bytes = input.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' if depth > 0 => depth -= 1,
            b'\\' if depth == 0 && strip_control_word(&input[i..], "end").is_some() => return i,
            _ => {},
        }
        i += 1;
    }
    input.len()
}

/// Split a diagram body into rows on top-level `\\` or `\cr` separators.
/// Escaped braces remain literal tokens, and xymatrix may additionally protect
/// row separators inside optional direction brackets.
fn split_diagram_rows(body: &str, track_brackets: bool) -> SmallVec<[&str; 4]> {
    let bytes = body.as_bytes();
    let mut rows: SmallVec<[&str; 4]> = SmallVec::new();
    let mut brace_depth = 0i32;
    let mut bracket_depth = 0i32;
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => brace_depth += 1,
            b'}' if brace_depth > 0 => brace_depth -= 1,
            b'[' if track_brackets && brace_depth == 0 => bracket_depth += 1,
            b']' if track_brackets && brace_depth == 0 && bracket_depth > 0 => {
                bracket_depth -= 1;
            },
            b'\\' => {
                let top_level = brace_depth == 0 && (!track_brackets || bracket_depth == 0);
                if bytes
                    .get(i + 1)
                    .is_some_and(|b| matches!(b, b'{' | b'}' | b'[' | b']'))
                {
                    i += 2;
                    continue;
                }
                if top_level {
                    let is_double_backslash = bytes.get(i + 1) == Some(&b'\\');
                    let is_cr = is_cr_row_separator(&body[i..]);
                    if is_double_backslash || is_cr {
                        rows.push(&body[start..i]);
                        i += if is_double_backslash { 2 } else { 3 };
                        start = i;
                        continue;
                    }
                }
            },
            _ => {},
        }
        i += 1;
    }
    rows.push(&body[start..]);
    rows
}

/// Split a `CD` body. Connector syntax may use brackets as token content, so
/// only braces shield row separators here, preserving the historical contract.
fn cd_split_rows(body: &str) -> SmallVec<[&str; 4]> {
    split_diagram_rows(body, false)
}

/// Tokenize a single `CD` row into objects and `@`-connectors. Whitespace and
/// `&` act as separators; an object run extends until the next `@`/`&` at brace
/// depth 0. Empty object runs are dropped.
fn cd_tokenize_row(row: &str) -> SmallVec<[CdToken<'_>; 8]> {
    let bytes = row.as_bytes();
    let mut tokens: SmallVec<[CdToken<'_>; 8]> = SmallVec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' || b == b'&' {
            i += 1;
            continue;
        }
        if b == b'@' {
            let end = cd_connector_end(row, i);
            let text = &row[i..end];
            // Classify by the char following '@'.
            let kind = text.as_bytes().get(1).copied().unwrap_or(b'.');
            let is_object = matches!(kind, b'V' | b'A' | b'|' | b'\\');
            tokens.push(CdToken { is_object, text });
            i = end;
        } else {
            // Object run until next '@'/'&' at depth 0.
            let start = i;
            let mut depth = 0i32;
            while i < bytes.len() {
                match bytes[i] {
                    b'{' => depth += 1,
                    b'}' if depth > 0 => depth -= 1,
                    b'@' | b'&' if depth == 0 => break,
                    _ => {},
                }
                i += 1;
            }
            let text = row[start..i].trim();
            if !text.is_empty() {
                tokens.push(CdToken {
                    is_object: true,
                    text,
                });
            }
        }
    }
    tokens
}

/// Given the byte offset of an `@` in `row`, return the end offset of the
/// connector command. Delimiter forms (`@>..>..>`) consume three delimiter
/// characters at brace depth 0; `@.`/`@=`/`@|` consume two bytes; `@\vert`
/// consumes the backslash command.
fn cd_connector_end(row: &str, at: usize) -> usize {
    let bytes = row.as_bytes();
    let Some(&kind) = bytes.get(at + 1) else {
        return row.len();
    };
    match kind {
        b'>' | b'<' | b'V' | b'A' => {
            let mut depth = 0i32;
            let mut count = 0;
            let mut i = at + 1;
            while i < bytes.len() {
                match bytes[i] {
                    b'{' => depth += 1,
                    b'}' if depth > 0 => depth -= 1,
                    _ if depth == 0 && bytes[i] == kind => {
                        count += 1;
                        if count == 3 {
                            return i + 1;
                        }
                    },
                    _ => {},
                }
                i += 1;
            }
            row.len()
        },
        b'\\' => {
            let mut i = at + 2;
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            i
        },
        // `@.`, `@=`, `@|`, or `@` and any other character
        _ => row[at + 1..]
            .chars()
            .next()
            .map_or(row.len(), |ch| at + 1 + ch.len_utf8()),
    }
}

/// Split `s` on `delim` (an ASCII char) at brace depth 0.
fn cd_split_delim(s: &str, delim: u8) -> SmallVec<[&str; 4]> {
    let bytes = s.as_bytes();
    let mut parts: SmallVec<[&str; 4]> = SmallVec::new();
    let mut depth = 0i32;
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' if depth > 0 => depth -= 1,
            _ if depth == 0 && bytes[i] == delim => {
                parts.push(&s[start..i]);
                start = i + 1;
            },
            _ => {},
        }
        i += 1;
    }
    parts.push(&s[start..]);
    parts
}

// ── bussproofs / xypic helpers ─────────────────────────────────────────

/// Build a `Rational` (in em) from a floating-point value with hundredths
/// precision, clamped to a sane positive range.
fn rat_em(em: f64) -> Rational {
    let h = (em * 100.0).round().clamp(1.0, 1_000_000.0) as i32;
    Rational::new(h, 100)
}

/// If the next non-whitespace char is `{`, consume a brace-balanced group and
/// return `(rest_after, Some(inner))`; otherwise `(input, None)`.
fn bussproofs_take_arg(input: &str) -> (&str, Option<&str>) {
    match super::capture_braced(input) {
        Some((rest, inner)) => (rest, Some(inner)),
        None => (input, None),
    }
}

/// Return the byte offset just past the first top-level `\DisplayProof` (or
/// `\DP`) command in `input`, or `input.len()` when none is present.
fn bussproofs_inline_end(input: &str) -> usize {
    let bytes = input.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' if depth > 0 => depth -= 1,
            b'\\' if depth == 0 => {
                let rest = &input[i + 1..];
                for cmd in ["DisplayProof", "DP"] {
                    if let Some(after) = rest.strip_prefix(cmd)
                        && !after.starts_with(|c: char| c.is_ascii_alphabetic())
                    {
                        return i + 1 + cmd.len();
                    }
                }
            },
            _ => {},
        }
        i += 1;
    }
    input.len()
}

/// Map an xypic direction string (`r`/`l`/`u`/`d` combinations) to an arrow
/// glyph approximating that direction.
fn xy_arrow_glyph(dir: &str) -> char {
    let u = dir.contains('u');
    let d = dir.contains('d');
    let l = dir.contains('l');
    let r = dir.contains('r');
    match (u, d, l, r) {
        (true, _, true, _) => '\u{2196}', // ↖
        (true, _, _, true) => '\u{2197}', // ↗
        (_, true, true, _) => '\u{2199}', // ↙
        (_, true, _, true) => '\u{2198}', // ↘
        (true, _, _, _) => '\u{2191}',    // ↑
        (_, true, _, _) => '\u{2193}',    // ↓
        (_, _, true, _) => '\u{2190}',    // ←
        _ => '\u{2192}',                  // → (default / `r`)
    }
}

/// Split an xypic row into cells on top-level `&` (ignoring `{}` and `[]`).
fn xy_split_cells(row: &str) -> SmallVec<[&str; 8]> {
    let bytes = row.as_bytes();
    let mut out: SmallVec<[&str; 8]> = SmallVec::new();
    let mut bdepth = 0i32;
    let mut sdepth = 0i32;
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => bdepth += 1,
            b'}' if bdepth > 0 => bdepth -= 1,
            b'[' => sdepth += 1,
            b']' if sdepth > 0 => sdepth -= 1,
            b'&' if bdepth == 0 && sdepth == 0 => {
                out.push(&row[start..i]);
                start = i + 1;
            },
            _ => {},
        }
        i += 1;
    }
    out.push(&row[start..]);
    out
}

/// Split an xymatrix body. Optional direction brackets shield their contents
/// from row splitting, while a standalone `\cr` remains a row separator.
fn xy_split_rows(body: &str) -> SmallVec<[&str; 4]> {
    split_diagram_rows(body, true)
}

/// Find the byte offset of the next top-level `\ar` command in `s`, or
/// `s.len()` when none remains.
fn xy_find_ar(s: &str) -> usize {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' if depth > 0 => depth -= 1,
            b'\\'
                if depth == 0
                    && s[i..].starts_with("\\ar")
                    && !bytes.get(i + 3).is_some_and(|b| b.is_ascii_alphabetic()) =>
            {
                return i;
            },
            _ => {},
        }
        i += 1;
    }
    s.len()
}

/// Consume a `[dir]` bracket group, returning `(rest_after, dir)`. Any
/// modifiers before the bracket (e.g. `@/^/`) are skipped.
fn xy_take_bracket(input: &str) -> (&str, &str) {
    if let Some(open) = input.find('[')
        && let Some(close_rel) = input[open + 1..].find(']')
    {
        let dir = &input[open + 1..open + 1 + close_rel];
        let rest = &input[open + 1 + close_rel + 1..];
        return (rest, dir);
    }
    (input, "")
}

/// Skip optional `\ar` shaft/curve/offset modifiers: `@{->}`, `@/^/`, `@(u,d)`,
/// `@<1ex>`, `@[white]`, or a bare style char (`@2`, `@.`, `@-`, …). The arrow
/// glyph/direction is still taken from the following `[dir]`.
fn xy_skip_ar_modifiers(input: &str) -> &str {
    let mut s = input;
    loop {
        let t = s.trim_start();
        let Some(after_at) = t.strip_prefix('@') else {
            return t;
        };
        let Some(first) = after_at.chars().next() else {
            return after_at;
        };
        s = match first {
            '{' => xy_skip_pair(after_at, '{', '}'),
            '(' => xy_skip_pair(after_at, '(', ')'),
            '<' => xy_skip_pair(after_at, '<', '>'),
            '[' => xy_skip_pair(after_at, '[', ']'),
            '/' => match after_at[1..].find('/') {
                Some(p) => &after_at[1 + p + 1..],
                None => "",
            },
            _ => &after_at[first.len_utf8()..],
        };
    }
}

/// Skip a balanced `open..close` group at the start of `s`.
fn xy_skip_pair(s: &str, open: char, close: char) -> &str {
    let mut depth = 0i32;
    for (i, c) in s.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return &s[i + c.len_utf8()..];
            }
        }
    }
    ""
}

/// Consume a script argument following `^`/`_`: a braced group or a single
/// token (one command or one character). Returns `(rest_after, content)`.
fn xy_take_script(input: &str) -> (&str, &str) {
    let t = input.trim_start();
    if let Some((rest, inner)) = super::capture_braced(t) {
        return (rest, inner);
    }
    if let Some(after_bs) = t.strip_prefix('\\') {
        // A control word is ASCII letters; otherwise a control symbol is one
        // character, which may be multi-byte (`\㏁`).
        let word = after_bs
            .as_bytes()
            .iter()
            .take_while(|b| b.is_ascii_alphabetic())
            .count();
        let nlen = if word > 0 {
            word
        } else {
            after_bs.chars().next().map_or(0, char::len_utf8)
        };
        let end = 1 + nlen;
        return (&t[end..], &t[..end]);
    }
    let ch_len = t.chars().next().map_or(0, char::len_utf8);
    (&t[ch_len..], &t[..ch_len])
}

/// The rule directives at one row boundary.
#[derive(Clone, Copy, Default)]
struct RowRules {
    /// A solid `\hline`.
    hline: bool,
    /// A dashed `\hdashline`.
    hdashline: bool,
    /// Columns underlined by `\cline{i-j}`, bit `c - 1` for column `c`.
    cline: u64,
    /// A `\cline` whose range is malformed or starts past column 64.
    cline_unreadable: bool,
}

impl RowRules {
    /// Whether `\cline` rules underline every one of `columns` columns, so
    /// together they are one full-width rule.
    fn cline_spans(self, columns: usize) -> bool {
        !self.cline_unreadable
            && (1..=64).contains(&columns)
            && self.cline & (u64::MAX >> (64 - columns)) == u64::MAX >> (64 - columns)
    }

    fn has_cline(self) -> bool {
        self.cline != 0 || self.cline_unreadable
    }
}

/// The color of a command that is one (`\blue{x}`, KaTeX's `\blueA{x}`).
fn color_shorthand(name: &str) -> Option<&str> {
    match name {
        "blue" | "red" | "green" | "orange" | "purple" | "cyan" | "magenta" | "yellow"
        | "black" | "white" | "gray" | "brown" | "lime" | "olive" | "pink" | "teal" | "violet" => {
            Some(name)
        },
        _ => crate::latex::packages::katex::shade(name),
    }
}

/// Read a brace-delimited text argument (a color name, model or spec) as
/// TeX does: up to the matching `}`, so a nested group stays inside the
/// argument instead of ending it early and unbalancing the input.
fn braced_text(input: &str) -> IResult<&str, &str> {
    match super::capture_braced(input) {
        Some((rest, body)) => Ok((rest, body)),
        None => Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::Char,
        ))),
    }
}

/// The body of an xcolor frame that restores the saved ink inside its fbox.
fn restored_frame_body<'a>(group: &'a str, saved: &str) -> Option<(&'a str, &'a str)> {
    let restore = group.strip_prefix(r"{\fbox{\color")?;
    let (body, ink) = super::capture_braced(restore)?;
    if ink != saved {
        return None;
    }
    let math = body.strip_prefix(r"\ensuremath")?;
    let (after, _) = super::capture_braced(math)?;
    Some((after.strip_prefix("}}")?, math))
}

/// Trim the whitespace around a braced text argument (a color spec) as TeX
/// would skip it, but keep a whitespace character escaped by an odd run of
/// backslashes: `a\ ` is a control space, and trimming it to `a\` would
/// leave a dangling backslash that escapes the `}` written after it.
/// Like the `str::trim` it replaces, it trims Unicode `White_Space`, while
/// TeX itself skips only spaces, tabs and newlines.
fn trim_tex_text(text: &str) -> &str {
    let text = text.trim_start();
    let trimmed = text.trim_end();
    let backslashes = trimmed.bytes().rev().take_while(|&b| b == b'\\').count();
    if backslashes % 2 == 0 {
        return trimmed;
    }
    // Keep the one escaped whitespace character after the odd backslash.
    let escaped = text[trimmed.len()..]
        .chars()
        .next()
        .map_or(0, char::len_utf8);
    &text[..trimmed.len() + escaped]
}

/// Read the `{i-j}` argument of `\cline` into a column mask. A balanced
/// braced argument is consumed even when its range cannot be read; an
/// unbalanced one is left for the cell parser, as before `\cline` was read.
/// The range may brace its bounds (`{{1}-2}`), as TeX's delimited arguments
/// allow. A range past the last column still covers every column, so
/// `\cline{1-5}` (or `\cline{1-99999999999}`) in a two-column table is a full
/// rule; a range that starts past column 64 is unreadable.
fn take_cline_range(input: &str) -> (&str, Option<u64>) {
    let Some((rest, body)) = super::capture_braced(input) else {
        return (input, None);
    };
    let bound = |text: &str| -> Option<u32> {
        let text = text.trim();
        let text = text
            .strip_prefix('{')
            .and_then(|inner| inner.strip_suffix('}'))
            .unwrap_or(text);
        let text = text.trim();
        match text.parse() {
            Ok(n) => Some(n),
            // An all-digit bound too large for `u32` is still a number.
            Err(_) if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) => {
                Some(u32::MAX)
            },
            Err(_) => None,
        }
    };
    let range = body.split_once('-').and_then(|(from, to)| {
        let (from, to) = (bound(from)?, bound(to)?);
        // Columns past 64 cannot be tracked, but a range that starts inside
        // the mask still covers everything up to its (clamped) end.
        let to = to.min(64);
        (1 <= from && from <= to).then(|| (u64::MAX >> (64 - (to - from + 1))) << (from - 1))
    });
    (rest, range)
}

/// Consume leading `\hline`/`\hdashline`/`\cline` directives, reporting the
/// rules they draw. Used to record horizontal-rule positions for array
/// rendering.
fn take_table_directives(input: &str) -> (&str, RowRules) {
    let mut rules = RowRules::default();
    let mut cur = input;
    loop {
        let trimmed = cur.trim_start();
        if let Some(rest) = strip_control_word(trimmed, "hline") {
            rules.hline = true;
            cur = rest;
        } else if let Some(rest) = strip_control_word(trimmed, "hdashline") {
            rules.hdashline = true;
            cur = rest;
        } else if let Some(rest) = strip_control_word(trimmed, "cline") {
            let (rest, range) = take_cline_range(rest);
            match range {
                Some(columns) => rules.cline |= columns,
                None => rules.cline_unreadable = true,
            }
            cur = rest;
        } else {
            break;
        }
    }
    (cur, rules)
}

fn parse_cell_separator(input: &str) -> IResult<&str, ()> {
    let (input, _) = ws(input)?;
    let (input, _) = char('&')(input)?;
    let (input, _) = ws(input)?;
    Ok((input, ()))
}

// ---------------------------------------------------------------------------
// Error conversion
// ---------------------------------------------------------------------------

fn nom_err_to_latex_error(
    e: &nom::Err<nom::error::Error<&str>>,
    original_input: &str,
) -> LatexParseError {
    match e {
        nom::Err::Error(inner) | nom::Err::Failure(inner) => {
            let offset = original_input.len().saturating_sub(inner.input.len());
            let end = (offset + inner.input.chars().take(20).count()).min(original_input.len());
            let span = Some(Span::new(offset, end));
            match inner.code {
                nom::error::ErrorKind::TooLarge => LatexParseError::DepthExceeded {
                    depth: MAX_PARSE_DEPTH,
                    span,
                },
                nom::error::ErrorKind::Tag => LatexParseError::UnmatchedDelimiter {
                    delimiter: inner.input.chars().take(10).collect(),
                    span,
                },
                _ => LatexParseError::UnexpectedToken {
                    token: inner.input.chars().take(20).collect(),
                    span,
                },
            }
        },
        nom::Err::Incomplete(_) => LatexParseError::UnexpectedToken {
            token: String::new(),
            span: None,
        },
    }
}

/// At most 80 characters of `text` for a message, marked when cut.
fn shorten(text: &str) -> std::borrow::Cow<'_, str> {
    match text.char_indices().nth(80) {
        Some((end, _)) => format!("{}…", &text[..end]).into(),
        None => text.into(),
    }
}

fn expansion_error(failure: ExpansionFailure) -> Error {
    Error::from(match failure {
        ExpansionFailure::RequestCancelled => return Error::RequestCancelled,
        ExpansionFailure::RequestWork { limit } => {
            return Error::LimitExceeded {
                kind: crate::error::LimitKind::Work,
                limit,
            };
        },
        ExpansionFailure::OutputBytes { limit } => LatexParseError::ExpansionLimit { limit },
        ExpansionFailure::Work { limit } => LatexParseError::ExpansionWorkLimit { limit },
        ExpansionFailure::Depth { limit } => LatexParseError::ExpansionDepthLimit { limit },
        ExpansionFailure::Arguments { command } => LatexParseError::MacroArguments {
            command: command.into(),
        },
        ExpansionFailure::Syntax { command, kind } => LatexParseError::MalformedDefinition {
            command: command.as_str().to_owned(),
            detail: kind.as_str().to_owned(),
        },
    })
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Give an undefined-command diagnostic without a span (its name was read
/// from preprocessed text: a comment was removed or a macro expanded) the
/// span of the name's first occurrence in `input` outside comments, text
/// arguments and `\verb`, if it occurs there.
#[cold]
fn locate_undefined_commands(input: &str, diagnostics: &mut [Diagnostic]) {
    let mut skipped: Option<Vec<(usize, usize)>> = None;
    for diagnostic in diagnostics.iter_mut().filter(|d| d.span.is_none()) {
        let message = diagnostic.message.as_str();
        let Some(spelling) = message
            .strip_prefix("undefined control sequence ")
            .or_else(|| message.strip_prefix("misplaced control sequence "))
            .or_else(|| {
                let rest = message.strip_prefix("control sequence ")?;
                rest.strip_suffix(" is not expanded here")
                    .or_else(|| rest.strip_suffix(" is not allowed and was kept as text"))
            })
            .filter(|spelling| !spelling.ends_with('…'))
        else {
            continue;
        };
        let skipped = skipped.get_or_insert_with(|| text_regions(input));
        let mut from = 0;
        while let Some(found) = input[from..].find(spelling) {
            let start = from + found;
            let end = start + spelling.len();
            if !input[end..].starts_with(|ch: char| ch.is_ascii_alphabetic())
                && !skipped.iter().any(|&(a, b)| (a..b).contains(&start))
            {
                diagnostic.span = Some(Span::new(start, end));
                break;
            }
            from = end;
        }
    }
}

/// Byte ranges of `input` where a control word is not math: comments,
/// `\verb` and the arguments of text commands.
#[cold]
#[inline(never)]
fn text_regions(input: &str) -> Vec<(usize, usize)> {
    let bytes = input.as_bytes();
    let mut regions = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let end = input[i..].find('\n').map_or(bytes.len(), |n| i + n);
                regions.push((i, end));
                i = end;
            },
            b'\\' => {
                let name_len = bytes[i + 1..]
                    .iter()
                    .take_while(|b| b.is_ascii_alphabetic())
                    .count();
                let name = &input[i + 1..i + 1 + name_len];
                let after = i + 1 + name_len;
                if name == "verb" {
                    let body = after + usize::from(bytes.get(after) == Some(&b'*'));
                    if let Some(delim) = input[body..].chars().next() {
                        let open = body + delim.len_utf8();
                        let end = input[open..]
                            .find(delim)
                            .map_or(bytes.len(), |n| open + n + delim.len_utf8());
                        regions.push((i, end));
                        i = end;
                        continue;
                    }
                } else if super::text_style(name).is_some() || name == "emph" {
                    let open = after + skip_ws_bytes(&bytes[after..]);
                    if let Some((rest, _)) = super::capture_braced(&input[open..]) {
                        let end = bytes.len() - rest.len();
                        regions.push((open, end));
                        i = end;
                        continue;
                    }
                }
                // A control symbol takes the next character whole.
                i = after.max(i + 1);
                if name_len == 0
                    && let Some(ch) = input[i..].chars().next()
                {
                    i += ch.len_utf8();
                }
            },
            _ => i += 1,
        }
    }
    regions
}

/// The input with comments removed, which the parser reads, and where each
/// piece of it is in the caller's input.
struct CommentMap {
    /// Address and length of the text read.
    text: (usize, usize),
    /// The offset of the text the map is of in the caller's input.
    source_start: usize,
    map: super::preprocess::SourceMap,
}

impl CommentMap {
    /// The span in the caller's input of `text`, a slice of the text read.
    /// One that runs over a removed comment covers it.
    #[cold]
    fn span_of(&self, text: &str) -> Option<Span> {
        let (base, len) = self.text;
        let start = (text.as_ptr() as usize).checked_sub(base)?;
        let end = start.checked_add(text.len())?;
        if end > len {
            return None;
        }
        let source_start = self.map.source_offset(start);
        // The end of the last byte, not the start of what follows it, which
        // may be past a comment.
        let source_end = match end.checked_sub(1) {
            Some(last) if end > start => self.map.source_offset(last) + 1,
            _ => source_start,
        };
        Some(Span::new(
            self.source_start + source_start,
            self.source_start + source_end,
        ))
    }
}

/// The byte range of the first blank line in `input` (a line ending, then
/// spaces or tabs, then another line ending) outside comments and `\verb`,
/// with the number of such lines. TeX reads a blank line as `\par`, which
/// ends a paragraph and is an error in math; KaTeX and MathJax read it as a
/// space, as this reader does.
fn blank_lines(input: &str) -> Option<(Span, usize)> {
    let bytes = input.as_bytes();
    if !bytes.iter().any(|&b| matches!(b, b'\r' | b'\n')) {
        return None;
    }
    let line_end = |i: usize| match bytes.get(i) {
        Some(b'\r') if bytes.get(i + 1) == Some(&b'\n') => Some(i + 2),
        Some(b'\r' | b'\n') => Some(i + 1),
        _ => None,
    };
    let (mut first, mut count) = (None, 0);
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                // The comment runs up to its line ending, which still ends
                // the line.
                i += input[i..].find(['\r', '\n']).unwrap_or(input.len() - i);
            },
            b'\\' => {
                i = super::preprocess::find_verb_end(input, i).unwrap_or_else(|| {
                    // A control symbol takes the next character whole.
                    i + 1 + input[i + 1..].chars().next().map_or(0, char::len_utf8)
                });
            },
            b'\r' | b'\n' => {
                let after = line_end(i).unwrap_or(i + 1);
                let blank = after + skip_blanks(&bytes[after..]);
                match line_end(blank) {
                    Some(end) => {
                        first.get_or_insert(Span::new(i, end));
                        count += 1;
                        // The second line ending may start the next blank line.
                        i = blank;
                    },
                    None => i = after,
                }
            },
            _ => i += 1,
        }
    }
    first.map(|span| (span, count))
}

#[inline]
fn skip_blanks(input: &[u8]) -> usize {
    input
        .iter()
        .position(|&b| !matches!(b, b' ' | b'\t'))
        .unwrap_or(input.len())
}

/// Parse a LaTeX string into a compact arena representation.
///
/// This is the primary entry point for LaTeX parsing. The parser operates
/// directly on `&str` slices and builds into an arena, avoiding per-node
/// heap allocations on the hot path.
pub fn parse_compact(input: &str, config: &Config) -> Result<CompactParseResult> {
    let mut result = parse_compact_colored(input, config)?;
    crate::ast::apply_ignore_color(&mut result.expr, config)?;
    Ok(result)
}

/// [`parse_compact`] before [`Config::ignore_color`] applies.
fn parse_compact_colored(input: &str, config: &Config) -> Result<CompactParseResult> {
    let trimmed = trim_latex_input(input);
    if trimmed.is_empty() {
        return Ok(CompactParseResult::new(CompactExpr::new(
            AstArena::new(),
            NodeSpan::EMPTY,
            config.display,
        )));
    }
    precheck_source_nesting(trimmed)?;
    let (processed, source_map, warning) =
        match super::preprocess::prepare_math_input(trimmed) {
            Ok((processed, map)) => (processed, map, None),
            Err(
                failure @ (ExpansionFailure::Syntax { .. } | ExpansionFailure::Arguments { .. }),
            ) if config.strictness == Strictness::Lenient => (
                std::borrow::Cow::Borrowed(trimmed),
                None,
                Some(expansion_error(failure)),
            ),
            Err(failure) => return Err(expansion_error(failure)),
        };
    let mut parser = LatexCompactParser::with_capacity(
        processed.len(),
        config.max_nodes,
        config.source_ranges && std::ptr::eq(processed.as_ptr(), trimmed.as_ptr()),
    );
    parser.source = (input.as_ptr() as usize, input.len());
    // The rewrite budget follows the source, so that it does not multiply
    // with the room macro expansion has.
    parser.rewrite_bytes.1 = rewrite_cap(trimmed.len());
    if let Some(map) = source_map {
        parser.comment_map = Some(Box::new(CommentMap {
            text: (processed.as_ptr() as usize, processed.len()),
            source_start: trimmed.as_ptr() as usize - input.as_ptr() as usize,
            map,
        }));
    }
    parser.open_text(&processed);
    parser.lenient = config.strictness == Strictness::Lenient;
    parser.display = config.display;
    parser.max_depth = config.effective_max_depth();
    if let Some(error) = warning {
        parser.warn(format!(
            "{error}; parsed the original source without macro expansion"
        ));
    }
    if let Some((span, count)) = blank_lines(trimmed) {
        let offset = trimmed.as_ptr() as usize - input.as_ptr() as usize;
        let more = match count {
            1 => String::new(),
            n => format!(" ({n} blank lines)"),
        };
        parser.push_diagnostic_with_code(
            Diagnostic {
                kind: DiagnosticKind::Warning,
                message: format!(
                    "a blank line is a paragraph break (`\\par`) in TeX, which math does not \
                     allow; read it as a space{more}"
                ),
                span: Some(Span::new(offset + span.start, offset + span.end)),
            },
            DiagnosticCode::ReaderRecovery,
        );
    }
    match parser.parse_node_list(&processed) {
        Ok(("", ids)) => {
            if let Some(error) = parser.abort.take() {
                return Err(error);
            }
            let ids = parser.finish_infix(ids);
            parser.check_node_limit();
            if let Some(error) = parser.abort.take() {
                return Err(error);
            }
            parser.arena.check_limits()?;
            let roots = parser.arena.push_children(&ids)?;
            parser.finish_reports();
            crate::ast::validate_trusted_depth(&parser.arena, roots, config.effective_max_depth())?;
            let mut diagnostics = std::mem::take(&mut parser.diagnostics);
            if !diagnostics.is_empty() {
                locate_undefined_commands(input, &mut diagnostics);
            }
            let records = structured_records(&diagnostics, &parser.diagnostic_codes, 0);
            Ok(CompactParseResult::with_diagnostic_metadata(
                CompactExpr::new(parser.arena, roots, config.display),
                diagnostics,
                records,
            ))
        },
        Ok((rest, ids)) => {
            if let Some(error) = parser.abort.take() {
                return Err(error);
            }
            // In the source, unless macros were expanded.
            let span = parser.source_span_of(rest);
            if config.strictness == Strictness::Strict {
                Err(Error::from(LatexParseError::UnexpectedToken {
                    token: rest.chars().take(20).collect(),
                    span,
                }))
            } else {
                let mut diagnostics = vec![Diagnostic {
                    kind: DiagnosticKind::Warning,
                    message: format!("ignored trailing input: {rest:?}"),
                    span,
                }];
                let mut result_ids = ids;
                let recovered = parser.parse_lenient_remainder(rest, &mut diagnostics);
                if let Some(error) = parser.abort.take() {
                    return Err(error);
                }
                result_ids.extend(recovered);
                let result_ids = parser.finish_infix(result_ids);
                parser.check_node_limit();
                if let Some(error) = parser.abort.take() {
                    return Err(error);
                }
                parser.arena.check_limits()?;
                let roots = parser.arena.push_children(&result_ids)?;
                parser.finish_reports();
                let prefix_count = diagnostics.len();
                diagnostics.append(&mut parser.diagnostics);
                crate::ast::validate_trusted_depth(
                    &parser.arena,
                    roots,
                    config.effective_max_depth(),
                )?;
                if !diagnostics.is_empty() {
                    locate_undefined_commands(input, &mut diagnostics);
                }
                let records = structured_records(
                    &diagnostics[prefix_count..],
                    &parser.diagnostic_codes,
                    prefix_count,
                );
                Ok(CompactParseResult::with_diagnostic_metadata(
                    CompactExpr::new(parser.arena, roots, config.display),
                    diagnostics,
                    records,
                ))
            }
        },
        Err(ref e) => {
            if let Some(error) = parser.abort.take() {
                return Err(error);
            }
            if config.strictness == Strictness::Lenient {
                let mut diagnostics = Vec::new();
                let ids = parser.parse_lenient_remainder(&processed, &mut diagnostics);
                if let Some(error) = parser.abort.take() {
                    return Err(error);
                }
                diagnostics.push(Diagnostic {
                    kind: DiagnosticKind::Warning,
                    message: format!("parse error (recovered): {e}"),
                    span: None,
                });
                let ids = parser.finish_infix(ids);
                parser.check_node_limit();
                if let Some(error) = parser.abort.take() {
                    return Err(error);
                }
                parser.arena.check_limits()?;
                let roots = parser.arena.push_children(&ids)?;
                parser.finish_reports();
                let prefix_count = diagnostics.len();
                diagnostics.append(&mut parser.diagnostics);
                crate::ast::validate_trusted_depth(
                    &parser.arena,
                    roots,
                    config.effective_max_depth(),
                )?;
                if !diagnostics.is_empty() {
                    locate_undefined_commands(input, &mut diagnostics);
                }
                let records = structured_records(
                    &diagnostics[prefix_count..],
                    &parser.diagnostic_codes,
                    prefix_count,
                );
                Ok(CompactParseResult::with_diagnostic_metadata(
                    CompactExpr::new(parser.arena, roots, config.display),
                    diagnostics,
                    records,
                ))
            } else {
                Err(Error::from(nom_err_to_latex_error(e, input)))
            }
        },
    }
}

/// Reject deeply nested source groups before preprocessing can recurse through
/// them. Macro expansion has its own depth guard, but a raw chain such as
/// `\\frac{\\frac{...` is otherwise walked by the preprocessing scanner before
/// the arena parser gets a chance to enforce `MAX_PARSE_DEPTH`.
fn precheck_source_nesting(input: &str) -> Result<()> {
    // A source shorter than the ceiling cannot contain that many nested
    // groups. Avoid even the cold lexical-region scan for the normal case.
    if input.len() <= MAX_PARSE_DEPTH as usize {
        return Ok(());
    }
    // Comments, verbatim arguments and text-mode groups are consumed by their
    // own scanners. Their braces must not count toward math-list recursion.
    let ignored = text_regions(input);
    let mut ignored_at = 0usize;
    let mut depth = 0usize;
    let mut escaped = false;
    let bytes = input.as_bytes();
    let mut at = 0usize;
    while at < bytes.len() {
        while ignored_at < ignored.len() && ignored[ignored_at].1 <= at {
            ignored_at += 1;
        }
        if let Some(&(start, end)) = ignored.get(ignored_at)
            && (start..end).contains(&at)
        {
            at = end;
            escaped = false;
            continue;
        }
        let byte = bytes[at];
        if escaped {
            escaped = false;
            at += 1;
            continue;
        }
        match byte {
            b'\\' => {
                escaped = true;
                at += 1;
                continue;
            },
            b'{' => {
                if depth >= MAX_PARSE_DEPTH as usize {
                    return Err(Error::LimitExceeded {
                        kind: crate::error::LimitKind::Depth,
                        limit: MAX_PARSE_DEPTH as usize,
                    });
                }
                depth += 1;
            },
            b'}' => depth = depth.saturating_sub(1),
            _ => {},
        }
        at += 1;
    }
    Ok(())
}

fn structured_records(
    diagnostics: &[Diagnostic],
    codes: &[(usize, DiagnosticCode)],
    offset: usize,
) -> Vec<DiagnosticMetadata> {
    codes
        .iter()
        .filter_map(|&(index, code)| {
            Some(DiagnosticMetadata::new(
                index + offset,
                diagnostics.get(index)?,
                code,
            ))
        })
        .collect()
}

/// Parse a LaTeX string into the heap-allocated `MathExpr` AST.
///
/// Delegates to [`parse_compact`] and materializes the result.
pub fn parse(input: &str, config: &Config) -> Result<ParseResult> {
    parse_compact(input, config).map(|r| r.to_parse_result_trusted())
}

// ---------------------------------------------------------------------------
// Compact parser
// ---------------------------------------------------------------------------

/// How the parser's fallback treats a control word that no table, package
/// or macro defines.
#[derive(Clone, Copy, PartialEq, Eq)]
enum UndefinedKind {
    /// Kept as an undefined command.
    Undefined,
    /// Kept as an undefined command; it is read only in its own context
    /// (`\right`, `\end`).
    Misplaced,
    /// A macro the preprocessor would expand, met where it did not run:
    /// identifier letters.
    Unexpanded,
    /// A dangerous primitive: escaped text.
    Dangerous,
}

/// Whether a parser invocation is reading the caller's source or a generated
/// rewrite. Lenient editor recovery belongs to the former. Generated rewrites
/// must fail back to their owning command so it can report the rewrite and keep
/// the original source as text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RecoveryContext {
    UserSource,
    GeneratedRewrite,
}

impl UndefinedKind {
    fn of(spelling: &str) -> Self {
        if crate::ast::undefined::is_dangerous_command(spelling)
            && !crate::ast::undefined::is_context_command(spelling)
        {
            Self::Dangerous
        } else if !matches!(
            super::preprocess::preprocess_cow(spelling),
            Ok(std::borrow::Cow::Borrowed(_))
        ) {
            Self::Unexpanded
        } else if crate::ast::undefined::is_context_command(spelling) {
            Self::Misplaced
        } else {
            Self::Undefined
        }
    }
}

/// Whether the LaTeX reader keeps `spelling` (`\foo`) on its own as an
/// undefined command: the same test the reader's fallback makes, used by the
/// MathML reader before it reads `<merror><mtext>\foo</mtext>…` as one.
#[cold]
#[inline(never)]
pub(crate) fn reads_as_undefined_command(spelling: &str) -> bool {
    use crate::ast::undefined::{is_control_word, is_dangerous_command};
    if !is_control_word(spelling) || is_dangerous_command(spelling) {
        return false;
    }
    // A builtin macro is expanded, so it never reads back as itself; only a
    // leading `\plim` is left to the parser.
    let name = &spelling[1..];
    if name != "plim" && crate::latex::packages::is_builtin_macro_name(name) {
        return false;
    }
    let Ok(parsed) = parse_compact(spelling, &Config::default()) else {
        return false;
    };
    let arena = &parsed.expr.arena;
    matches!(arena.children(parsed.expr.roots), [only]
        if arena.undefined_command(*only) == Some(spelling))
}

/// The rest of a run of numbers parted only by white space (`1 2 3`), after
/// its first number, by address in the text being parsed: see
/// `LatexCompactParser::note_digit_run`.
struct DigitRun {
    /// The start of the second part and of the last.
    start: usize,
    last: usize,
    /// The end of the last part, and of the text.
    end: usize,
    text_end: usize,
    /// The decimal point of the last part but one with a decimal point.
    second_last_dot: Option<usize>,
    /// Whether U+2061 follows the run, perhaps opening a group.
    applied_after: bool,
}

#[cfg(test)]
thread_local! {
    /// The parts of numbers and commands adding nothing to the list that
    /// the reader has looked at on this thread.
    static LOOK_AHEAD_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The steps a test allows before [`count_look_ahead_step`] panics, so
    /// looking ahead over a run again for each of its parts fails at once
    /// instead of running for ages.
    static LOOK_AHEAD_BUDGET: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

/// Counts a step of looking ahead (in tests), panicking past the test's
/// budget.
#[inline]
fn count_look_ahead_step() {
    #[cfg(test)]
    {
        let steps = LOOK_AHEAD_STEPS.with(|steps| {
            steps.set(steps.get() + 1);
            steps.get()
        });
        let budget = LOOK_AHEAD_BUDGET.with(std::cell::Cell::get);
        assert!(steps <= budget, "looked ahead over {budget} steps");
    }
}

/// The end of a number starting with a digit or a point followed by a
/// digit, and whether it contains a point.
fn number_part(bytes: &[u8], start: usize) -> (usize, bool) {
    count_look_ahead_step();
    let mut i = start;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        return (i, true);
    }
    (i, false)
}

/// Past the spaces, tabs and line endings from `i`.
fn past_line_space(bytes: &[u8], mut i: usize) -> usize {
    while bytes
        .get(i)
        .is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
    {
        i += 1;
    }
    i
}

/// Whether U+2061 comes next after white space, perhaps opening a group that
/// the row it is in takes in (`1 2{⁡x}`).
fn applies_after(text: &str) -> bool {
    text.trim_start_matches([' ', '\t', '\r', '\n', '{'])
        .starts_with('\u{2061}')
}

pub(crate) struct LatexCompactParser {
    pub(crate) arena: AstArena,
    depth: u32,
    /// A typed resource error raised by a parser helper that communicates
    /// through nom's error channel. Resource failures must remain fatal in
    /// lenient mode; recovering by treating the input as text would defeat
    /// the configured bound.
    abort: Option<Error>,
    /// How the whole formula is set.
    display: DisplayStyle,
    /// Maximum number of nodes created while parsing, if configured.
    max_nodes: Option<usize>,
    /// Effective AST depth limit for trees assembled before the final depth check.
    max_depth: usize,
    /// Work already spent retrying malformed input during lenient recovery.
    recovery_work: usize,
    /// Linear cap for [`recovery_work`](Self::recovery_work).
    recovery_work_limit: usize,
    /// User-defined colors registered via `\definecolor`/`\colorlet`,
    /// keyed by exact name, resolved to RGB bytes.
    colors: HashMap<String, [u8; 3]>,
    /// Warnings accumulated during parsing (e.g. metadata-dropping macros such
    /// as `\href`/`\includegraphics`), merged into the `ParseResult`.
    diagnostics: Vec<Diagnostic>,
    /// Codes attached at the point where selected parser diagnostics are emitted.
    diagnostic_codes: Vec<(usize, DiagnosticCode)>,
    /// Active `\rowcolors{start}{odd}{even}` alternating-row coloring (xcolor
    /// `[table]`), captured for the next `array`/`tabular`. Cleared once that
    /// array consumes it.
    rowcolors: Option<(usize, String, String)>,
    /// User paired delimiters declared via `\DeclarePairedDelimiter`, mapping
    /// the command name to its `(open, close)` delimiter glyph strings.
    paired_delims: HashMap<String, (String, String)>,
    /// The last atom returned by an unstarred `\operatorname`. Placement
    /// modifiers after their scripts are accepted by KaTeX but deliberately
    /// remain side-script metadata.
    last_unstarred_operator: Option<NodeId>,
    /// The literal math codes changed by amsmath inside an operator name.
    in_operator_name: bool,
    /// The infix fraction commands (`\over`, `\atop`, `\…withdelims`, …)
    /// read so far, sorted by the id of their placeholder node. Almost every
    /// input has none, which lets list contexts skip looking for them.
    infix_markers: Vec<infix::InfixFraction>,
    /// The infix-fraction warnings given, by source address and message, so
    /// that a speculative re-parse of the same source does not repeat one.
    infix_reported: HashSet<(Place, String)>,
    /// Set by `parse_element` to the script it parsed when that script had no
    /// base of its own (`^`, `_` or `'` after white space), which TeX attaches to the
    /// preceding atom.
    implicit_base_script: Option<NodeId>,
    /// Whether the element last read in a list is U+2061, so a number read
    /// next is its argument (see `parse_number`).
    applied: bool,
    /// The run of digits parted by white space that `parse_number` read the
    /// first part of alone last, so the rest is read without looking ahead
    /// again. Boxed: most parses meet none.
    digit_run: Option<Box<DigitRun>>,
    /// The start and end of the run of commands TeX adds nothing to the list
    /// for that `past_transparent_commands` read last, and the end of the
    /// text it is in, by address.
    transparent_run: std::cell::Cell<(usize, usize, usize)>,
    /// A row standing for a macro's expansion (`\mod{a+b}`), whose items
    /// join the list it is read in.
    spliced_row: Option<NodeId>,
    /// A middle delimiter can remain nested in a fraction within this fence.
    in_left_right: bool,
    /// Whether the list being read is a `\left…\right` fence's own list,
    /// whose `\middle` delimiters stay its direct children (a nested group
    /// clears it). A `\color` switch read there stops at such a `\middle`.
    fence_list: bool,
    /// How many `\sideset` groups are being read. amsmath sets each in a
    /// box, where a line break has no line to end.
    sideset_depth: u32,
    /// Whether a letter is in `\boldsymbol`, whose Greek capitals are upright.
    boldsymbol: bool,
    /// How many table cells are being read, at any depth.
    table_cells: u32,
    /// Recovery policy for the current parser buffer. Generated rewrites use
    /// strict syntax so their owner can issue a format-specific loss report.
    recovery_context: RecoveryContext,
    /// A `\color` switch read in a fence's own list that stopped at a
    /// `\middle`: its color and the place of that `\middle`, so the fence
    /// resumes the color after the delimiter, as the switch is in force to
    /// the end of the fence.
    color_at_middle: Option<(StrId, Place)>,
    /// Commands around the current one, whose arguments need no group.
    command_depth: u32,
    /// The ordinary atom made last for an operator alone in braces, and that
    /// operator.
    grouped_operator: Option<(NodeId, NodeId)>,
    /// Used to identify the rare font argument that opened an alignment.
    arrays_built: usize,
    /// Whether to retain conservative ranges for nodes made from source
    /// slices. Rewritten macro text deliberately receives no range.
    source_ranges: bool,
    /// The most recently built n-ary node whose body was synthesized at a
    /// grammar boundary rather than read from an authored token. `\sideset`
    /// consults this immediately after parsing its operator so it does not
    /// append an empty placeholder as a trailing spacing atom.
    last_implicit_nary: Option<NodeId>,
    /// The most recent sign read from a bare integral operator (`\intop`),
    /// whose limits go above and below in display style, unlike `\int`'s.
    bare_integral: Option<NodeId>,
    /// Undefined control words met so far, each with whether it is a macro
    /// left unexpanded (see `undefined_command`), so that each name is
    /// reported once however often it occurs or is re-parsed, and the number
    /// of names not reported because the report limit was reached. Boxed:
    /// most parses meet none.
    undefined_commands: Option<Box<(HashMap<String, UndefinedKind>, usize)>>,
    /// Address of the control-word name being read as a single-token
    /// argument (`\frac\foo{a}{b}`): if that exact command is undefined it
    /// takes no groups, so none is parsed and thrown away. Keyed by address
    /// so commands nested inside a known single-token command (`\frac\left(
    /// \foo{a}\right)`) still take theirs.
    single_token: Option<usize>,
    /// Address and length of the caller's input, used only to give a
    /// diagnostic the span of a name that is a slice of it.
    source: (usize, usize),
    /// Where the text read came from, when it is the input with comments
    /// removed.
    comment_map: Option<Box<CommentMap>>,
    /// `Strictness::Lenient`: also report valid TeX that is easily misread,
    /// such as a multi-digit number after a script marker (`x^22`).
    lenient: bool,
    /// Script digits already reported as the start of a longer number
    /// (`x^22`), keyed by their place in the text being parsed so a
    /// re-read after backtracking is not reported twice, and the number of
    /// occurrences left unreported once the report limit was reached.
    /// Boxed: most parses meet none.
    split_numbers: Option<Box<(HashSet<Place>, usize)>>,
    /// Second scripts of one kind on one nucleus already reported when
    /// lenient (`x^1 ^2`), keyed by their place so a re-read after
    /// backtracking is not reported twice, and the number left unreported
    /// once the report limit was reached. Boxed: most parses meet none.
    double_scripts: Option<Box<(HashSet<Place>, usize)>>,
    /// The kind of the first double script a package rewrite met (`true`
    /// for a subscript), named when the rewrite then fails to parse.
    rewrite_double_script: Option<bool>,
    /// The siunitx unit errors reported, and those left unreported once
    /// the report limit was reached.
    siunitx_reports: (usize, usize),
    /// Bytes of package rewrites (`\pu`, `\ce`, siunitx, physics) read so
    /// far, and the most allowed (see `charge_rewrite`).
    rewrite_bytes: (usize, usize),
    /// The texts being parsed, for the places of what is in them.
    buffers: Buffers,
}

impl LatexCompactParser {
    /// Create a parser with pre-allocated arena capacity based on input length.
    ///
    /// Heuristic: a typical LaTeX formula produces roughly 1 node per 3 input bytes,
    /// with similar proportions for children and strings.
    fn with_capacity(input_len: usize, max_nodes: Option<usize>, source_ranges: bool) -> Self {
        let est_nodes = input_len / 3 + 4;
        let est_nodes = max_nodes.map_or(est_nodes, |limit| est_nodes.min(limit));
        let est_children = est_nodes;
        let est_strings = input_len;
        Self {
            arena: AstArena::with_capacity(est_nodes, est_children, est_strings),
            depth: 0,
            abort: None,
            display: DisplayStyle::Block,
            max_nodes,
            max_depth: MAX_AST_DEPTH,
            recovery_work: 0,
            recovery_work_limit: recovery_work_limit(input_len),
            colors: HashMap::new(),
            diagnostics: Vec::new(),
            diagnostic_codes: Vec::new(),
            rowcolors: None,
            paired_delims: HashMap::new(),
            last_unstarred_operator: None,
            in_operator_name: false,
            infix_markers: Vec::new(),
            infix_reported: HashSet::new(),
            implicit_base_script: None,
            applied: false,
            digit_run: None,
            transparent_run: std::cell::Cell::new((0, 0, 0)),
            spliced_row: None,
            in_left_right: false,
            fence_list: false,
            sideset_depth: 0,
            boldsymbol: false,
            table_cells: 0,
            recovery_context: RecoveryContext::UserSource,
            color_at_middle: None,
            command_depth: 0,
            grouped_operator: None,
            arrays_built: 0,
            source_ranges,
            last_implicit_nary: None,
            bare_integral: None,
            undefined_commands: None,
            single_token: None,
            source: (0, 0),
            comment_map: None,
            lenient: false,
            split_numbers: None,
            double_scripts: None,
            rewrite_double_script: None,
            siunitx_reports: (0, 0),
            rewrite_bytes: (0, rewrite_cap(input_len)),
            buffers: Buffers::default(),
        }
    }

    /// Record a non-fatal parse warning (e.g. a metadata-dropping macro).
    fn warn(&mut self, message: impl Into<String>) {
        self.diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Warning,
            message: message.into(),
            span: None,
        });
    }

    /// Append a warning and bind its stable structured category to the
    /// diagnostic's original index. The index is captured before the push so
    /// recovery staging and later prepended diagnostics cannot retarget it.
    fn warn_with_code(&mut self, message: impl Into<String>, code: DiagnosticCode) {
        let index = self.diagnostics.len();
        self.warn(message);
        self.diagnostic_codes.push((index, code));
    }

    fn push_diagnostic_with_code(&mut self, diagnostic: Diagnostic, code: DiagnosticCode) {
        let index = self.diagnostics.len();
        self.diagnostics.push(diagnostic);
        self.diagnostic_codes.push((index, code));
    }

    /// Run a parser for generated notation with editor recovery disabled.
    /// Restore the caller's context even when the nested parser returns an
    /// error so a following sibling still uses the original policy.
    fn with_generated_context<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let previous = std::mem::replace(
            &mut self.recovery_context,
            RecoveryContext::GeneratedRewrite,
        );
        let result = f(self);
        self.recovery_context = previous;
        result
    }

    #[inline]
    fn editor_recovery_enabled(&self) -> bool {
        self.lenient && self.recovery_context == RecoveryContext::UserSource && self.abort.is_none()
    }

    /// Report a script marker whose argument has not been entered yet.
    fn warn_missing_script_argument(&mut self, input: &str, marker: ScriptMarker) {
        let marker_len = input.chars().next().map_or(0, char::len_utf8);
        let marker_text = &input[..marker_len];
        let role = if marker.is_subscript() {
            "subscript"
        } else {
            "superscript"
        };
        let span = self
            .source_span_of(input)
            .map(|source| Span::new(source.start, source.start + marker_len));
        self.push_diagnostic_with_code(Diagnostic {
            kind: DiagnosticKind::Warning,
            message: format!(
                "missing {role} argument after `{marker_text}`; retained the preceding expression"
            ),
            span,
        }, DiagnosticCode::ReaderRecovery);
    }

    /// Turn an arena node-budget hit into a typed parser error. The parser
    /// keeps the last node temporarily so every in-flight ID remains valid,
    /// then unwinds before any partial tree can be returned to the caller.
    #[inline]
    fn check_node_limit(&mut self) -> bool {
        if let Some(limit) = self.max_nodes
            && self.arena.node_count() > limit
            && self.abort.is_none()
        {
            self.abort = Some(Error::LimitExceeded {
                kind: crate::error::LimitKind::Nodes,
                limit,
            });
        }
        self.abort.is_some()
    }

    fn ensure_node_budget<'a>(
        &mut self,
        input: &'a str,
    ) -> std::result::Result<(), nom::Err<nom::error::Error<&'a str>>> {
        if let Err(error) = crate::error::request_checkpoint(1) {
            self.abort = Some(error);
            return Err(nom::Err::Failure(nom::error::Error::new(
                input,
                nom::error::ErrorKind::TooLarge,
            )));
        }
        if self.check_node_limit() {
            Err(nom::Err::Failure(nom::error::Error::new(
                input,
                nom::error::ErrorKind::TooLarge,
            )))
        } else {
            Ok(())
        }
    }

    /// Turn the parser's fixed recursion ceiling into a typed resource error.
    ///
    /// Structural depth is checked in a number of small parsers which use
    /// nom's error channel.  Marking the failure here is important: the public
    /// lenient path otherwise interprets the same `TooLarge` as ordinary bad
    /// syntax and retries recovery from the input again.
    #[inline(never)]
    fn structural_limit<'a>(&mut self, input: &'a str) -> nom::Err<nom::error::Error<&'a str>> {
        if self.abort.is_none() {
            self.abort = Some(Error::LimitExceeded {
                kind: crate::error::LimitKind::Depth,
                limit: MAX_PARSE_DEPTH as usize,
            });
        }
        nom::Err::Failure(nom::error::Error::new(
            input,
            nom::error::ErrorKind::TooLarge,
        ))
    }

    /// Charge one recovery parse.  The parser itself does not expose a cheap
    /// instruction counter, so the suffix length is a conservative proxy for
    /// the scan a failed attempt can perform.  Returning `false` asks the
    /// caller to keep the remaining source as one literal text node.
    #[inline]
    fn charge_recovery_work(&mut self, input: &str) -> bool {
        let amount = input.len().max(1);
        let next = self.recovery_work.saturating_add(amount);
        if next > self.recovery_work_limit {
            false
        } else {
            self.recovery_work = next;
            true
        }
    }

    #[inline]
    fn take_resource_error(&mut self) -> Option<Error> {
        self.check_node_limit();
        self.abort.take()
    }

    /// Intern a single char as a string, avoiding heap allocation.
    #[inline]
    fn push_char_str(&mut self, c: char) -> StrId {
        let mut buf = [0u8; 4];
        let s = c.encode_utf8(&mut buf);
        self.arena.push_str(s)
    }

    /// If exactly one element, return it; otherwise wrap in a Row.
    fn flatten_single(&mut self, ids: &[NodeId]) -> NodeId {
        // A lone size declaration keeps its group, or it would size what
        // follows.
        if let [id] = *ids
            && !matches!(self.arena.node(id), CompactNode::SizeScale(_))
        {
            id
        } else {
            let span = self.arena.push_children_deferred(ids);
            self.arena.push_node(CompactNode::Row(span))
        }
    }

    /// A lone size declaration as an argument has nothing to size.
    fn scope_lone_size(&mut self, id: NodeId) -> NodeId {
        if matches!(self.arena.node(id), CompactNode::SizeScale(_)) {
            return self.flatten_single(&[id]);
        }
        id
    }

    /// Check whether a node is a large-operator symbol (n-ary).
    fn is_nary_id(&self, id: NodeId) -> bool {
        matches!(
            *self.arena.node(id),
            CompactNode::Symbol(SymbolKind::LargeOp, _)
        )
    }

    /// Build an Array node from column alignments and a row-major grid of cells.
    fn build_array(
        &mut self,
        columns: &[ColumnAlign],
        rows: Vec<Vec<SmallVec<[NodeId; 8]>>>,
    ) -> NodeId {
        self.build_array_with_spacing(columns, rows, 100, false, 0, 0, false)
    }

    fn build_array_with_seps_rows(
        &mut self,
        columns: &[ColumnAlign],
        col_seps: u32,
        row_seps: u32,
        dashes: RuleDashes,
        array_style: bool,
        rows: Vec<Vec<SmallVec<[NodeId; 8]>>>,
    ) -> NodeId {
        let id = self.build_array_with_spacing(
            columns,
            rows,
            100,
            false,
            col_seps,
            row_seps,
            array_style,
        );
        self.arena.mark_native_array(id, dashes);
        id
    }

    /// Record a table environment that overrides the default text style of its cells.
    ///
    /// TeX table environments form a fresh math list for each cell.  The
    /// declaration is therefore local to the cell and must be represented in
    /// the AST, instead of being inferred later from row spacing or alignment
    /// metadata.  A leading `StyleSwitch` also lets an explicit declaration in
    /// the cell override the environment default in the usual style-run logic.
    fn apply_table_cell_style(&mut self, rows: &mut [Vec<SmallVec<[NodeId; 8]>>], style: u8) {
        let marker = self.arena.push_node(CompactNode::StyleSwitch(style));
        for row in rows {
            for cell in row {
                self.edit_table_cell(cell, |_, nodes| nodes.insert(0, marker));
            }
        }
    }

    /// Keep the alignment template outside parser-synthesized cell content.
    /// Ordinary cells are edited directly without allocating another row.
    fn edit_table_cell(
        &mut self,
        cell: &mut SmallVec<[NodeId; 8]>,
        edit: impl FnOnce(&mut Self, &mut SmallVec<[NodeId; 8]>),
    ) {
        let Some((wrapper, _)) = self.arena.table_cell_wrapper(cell) else {
            edit(self, cell);
            return;
        };
        let (_, nodes) = self.arena.table_cell_parts(&wrapper);
        let mut nodes = SmallVec::from_slice(nodes);
        edit(self, &mut nodes);
        let updated = self.flatten_single(&nodes);
        match self.arena.node_mut_in_place(wrapper) {
            CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
                *content = updated
            },
            _ => unreachable!("whole-cell wrapper"),
        }
    }

    fn table_stride(
        &mut self,
        rows: &[Vec<SmallVec<[NodeId; 8]>>],
        declared: usize,
    ) -> Option<u16> {
        let width = rows.iter().fold(declared, |width, row| {
            width.max(row.iter().fold(0usize, |used, cell| {
                used.saturating_add(
                    self.arena
                        .table_cell_wrapper(cell)
                        .map_or(1, |(_, span)| span),
                )
            }))
        });
        self.arena.array_stride_deferred(rows.len(), width)
    }

    /// Build an Array node with explicit spacing parameters.
    #[allow(clippy::too_many_arguments)]
    fn build_array_with_spacing(
        &mut self,
        columns: &[ColumnAlign],
        rows: Vec<Vec<SmallVec<[NodeId; 8]>>>,
        arraystretch_pct: u8,
        add_jot: bool,
        col_seps: u32,
        row_seps: u32,
        array_style: bool,
    ) -> NodeId {
        // Compute the actual number of columns as the maximum of the declared
        // column spec and the widest row.  This ensures the flat cell array
        // stride is correct even when rows contain more `&` separators than
        // the column spec declares (e.g. multi-pair `aligned` environments).
        let Some(num_cols) = self.table_stride(&rows, columns.len()) else {
            return self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
        };

        let mut align_ids: SmallVec<[NodeId; 4]> = SmallVec::new();
        for &col in columns {
            if self.check_node_limit() {
                break;
            }
            align_ids.push(self.arena.push_node(CompactNode::ColAlign(col)));
        }
        let col_aligns = self.arena.push_children_deferred(&align_ids);

        let mut cell_ids: SmallVec<[NodeId; 16]> = SmallVec::new();
        let mut span_padding = None;
        for row in &rows {
            if self.check_node_limit() {
                break;
            }
            let row_start = cell_ids.len();
            for cell in row {
                if self.check_node_limit() {
                    break;
                }
                let (id, width) = if let Some(wrapper) = self.arena.table_cell_wrapper(cell) {
                    wrapper
                } else {
                    let span = self.arena.push_children_deferred(cell);
                    (self.arena.push_node(CompactNode::Row(span)), 1)
                };
                cell_ids.push(id);
                if width > 1 {
                    let padding = *span_padding.get_or_insert_with(|| {
                        self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY))
                    });
                    cell_ids.resize(cell_ids.len() + width - 1, padding);
                }
            }
            // Pad short rows to num_cols
            let used = cell_ids.len() - row_start;
            for _ in used..(num_cols as usize) {
                if self.check_node_limit() {
                    break;
                }
                cell_ids.push(self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)));
            }
        }
        let cells = self.arena.push_children_deferred(&cell_ids);
        self.arrays_built += 1;
        let array = self.arena.push_node(CompactNode::Array {
            col_aligns,
            cells,
            num_cols,
            arraystretch_pct,
            add_jot,
            col_seps,
            row_seps,
            array_style,
        });
        let row_lengths = if rows.iter().any(|row| row.len() != usize::from(num_cols)) {
            rows.iter().map(Vec::len).collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        self.arena.mark_table_metadata(
            array,
            &row_lengths,
            (arraystretch_pct != 100).then_some(f64::from(arraystretch_pct) / 100.0),
            usize::from(num_cols),
        );
        array
    }

    /// Parse a delimiter and intern the result directly into the arena.
    ///
    /// Zero-allocation: returns `StrId` instead of intermediate `String`.
    /// For command delimiters (`\langle`, `\rfloor`, etc.), the Unicode char
    /// is encoded on the stack via `char::encode_utf8` and interned.
    fn parse_delimiter_into<'a>(&mut self, input: &'a str) -> IResult<&'a str, StrId> {
        let c = input.chars().next().ok_or_else(|| {
            nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
        })?;
        let rest = &input[c.len_utf8()..];
        match c {
            '(' => Ok((rest, self.arena.push_str("("))),
            ')' => Ok((rest, self.arena.push_str(")"))),
            '[' => Ok((rest, self.arena.push_str("["))),
            ']' => Ok((rest, self.arena.push_str("]"))),
            '|' => Ok((rest, self.arena.push_str("|"))),
            '/' => Ok((rest, self.arena.push_str("/"))),
            '<' => Ok((rest, self.arena.push_str("\u{27E8}"))), // ⟨
            '>' => Ok((rest, self.arena.push_str("\u{27E9}"))), // ⟩
            '.' => Ok((rest, self.arena.push_str(""))),
            '\\' => {
                let c2 = rest.chars().next().ok_or_else(|| {
                    nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
                })?;
                let rest2 = &rest[c2.len_utf8()..];
                match c2 {
                    '%' | '$' | '#' | '&' | '_' | '^' | '~' => Ok((rest2, self.push_char_str(c2))),
                    '{' => Ok((rest2, self.arena.push_str("{"))),
                    '}' => Ok((rest2, self.arena.push_str("}"))),
                    '|' => Ok((rest2, self.arena.push_str("\u{2016}"))),
                    _ if c2.is_ascii_alphabetic() => {
                        let end = rest
                            .find(|ch: char| !ch.is_ascii_alphabetic())
                            .unwrap_or(rest.len());
                        let name = &rest[..end];
                        let after = &rest[end..];
                        // A backslash-delimited delimiter must name a known
                        // math symbol (e.g. \langle, \Vert). Unknown command
                        // names are not valid delimiters and would produce
                        // unparseable output when written back.
                        if name == "delimiter"
                            && let Some((code, after)) = tex_number(after)
                            && let Some(delimiter) = delimiter_code(code)
                        {
                            let sid = match delimiter {
                                Some(ch) => self.push_char_str(ch),
                                None => self.arena.push_str(""),
                            };
                            return Ok((after, sid));
                        }
                        let ch = match name {
                            "backslash" => Some('\\'),
                            // TeX's extensible pieces (see `ARROWVERT`).
                            "arrowvert" => Some(ARROWVERT),
                            "Arrowvert" => Some(ARROWVERT_DOUBLE),
                            "bracevert" => Some(BRACEVERT),
                            _ => latex_to_unicode(name).or_else(|| package_delimiter(name)),
                        }
                        .ok_or_else(|| {
                            nom::Err::Error(nom::error::Error::new(
                                input,
                                nom::error::ErrorKind::Char,
                            ))
                        })?;
                        let ch = match ch {
                            '<' => '\u{27E8}',
                            '>' => '\u{27E9}',
                            other => other,
                        };
                        let sid = self.push_char_str(ch);
                        Ok((after, sid))
                    },
                    _ => Err(nom::Err::Error(nom::error::Error::new(
                        input,
                        nom::error::ErrorKind::Char,
                    ))),
                }
            },
            // Any remaining non-whitespace, non-alphanumeric character that is
            // not a backslash or brace is treated as a literal delimiter string.
            // This keeps round-trips stable for delimiters produced by macros
            // such as \genfrac, which may place arbitrary math symbols (e.g. the
            // prime \u{2032}) or punctuation (e.g. ';') in the delimiter position.
            c if !c.is_ascii_alphanumeric()
                && !c.is_whitespace()
                && !matches!(c, '\\' | '{' | '}') =>
            {
                Ok((rest, self.push_char_str(c)))
            },
            _ => Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Char,
            ))),
        }
    }

    // -----------------------------------------------------------------------
    // Top-level combinators
    // -----------------------------------------------------------------------

    pub(crate) fn parse_node_list<'a>(
        &mut self,
        input: &'a str,
    ) -> IResult<&'a str, SmallVec<[NodeId; 8]>> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err(self.structural_limit(input));
        }
        self.depth += 1;
        let fence_list = std::mem::replace(&mut self.fence_list, false);
        let mut result = self.parse_node_list_inner(input);
        self.fence_list = fence_list;
        self.depth -= 1;
        // Alone, a symbol in braces is like the symbol.
        if let Ok((_, ids)) = &mut result
            && let [only] = &mut ids[..]
        {
            *only = self.nary_body(*only);
        }
        result
    }

    fn parse_node_list_inner<'a>(
        &mut self,
        input: &'a str,
    ) -> IResult<&'a str, SmallVec<[NodeId; 8]>> {
        let mut ids = SmallVec::new();
        let mut rest = input;
        loop {
            if self.check_node_limit() {
                return Err(nom::Err::Failure(nom::error::Error::new(
                    rest,
                    nom::error::ErrorKind::TooLarge,
                )));
            }
            let (r, _) = ws(rest)?;
            rest = r;
            let element_input = rest;
            match self.parse_element(rest) {
                Ok((r, id)) => {
                    self.record_element_range(element_input, r, id);
                    self.push_element(&mut ids, id);
                    self.ensure_node_budget(r)?;
                    rest = r;
                },
                Err(nom::Err::Failure(e)) => return Err(nom::Err::Failure(e)),
                Err(_) => break,
            }
        }
        Ok((rest, ids))
    }

    /// Append a parsed element. A script with no base of its own belongs to
    /// the preceding atom, as in TeX white space does not separate them; an
    /// explicit empty group (`{}^2 L`) stays a base of its own.
    fn push_element(&mut self, ids: &mut SmallVec<[NodeId; 8]>, id: NodeId) {
        let implicit = self.implicit_base_script.take() == Some(id)
            && matches!(
                *self.arena.node(id),
                CompactNode::Subscript { .. }
                    | CompactNode::Superscript { .. }
                    | CompactNode::SubSup { .. }
            );
        if implicit
            && let Some(&prev) = ids.last()
            && crate::ast::normalize::can_carry_script(*self.arena.node(prev))
            && !self.is_infix_marker_id(prev)
        {
            ids.pop();
            ids.push(crate::ast::normalize::make_script_with_base(
                &mut self.arena,
                prev,
                id,
            ));
            return;
        }
        if self.spliced_row.is_some() && self.splice_row(ids, id) {
            return;
        }
        ids.push(id);
    }

    /// Join the items of the row standing for a macro's expansion to `ids`,
    /// if `id` is that row.
    #[cold]
    #[inline(never)]
    fn splice_row(&mut self, ids: &mut SmallVec<[NodeId; 8]>, id: NodeId) -> bool {
        if self.spliced_row.take() == Some(id)
            && let CompactNode::Row(span) = *self.arena.node(id)
        {
            ids.extend_from_slice(self.arena.children(span));
            return true;
        }
        false
    }

    #[inline]
    fn script_marker_at(&self, input: &str) -> Option<ScriptMarker> {
        ScriptMarker::at(input)
            .filter(|marker| *marker != ScriptMarker::Primes || !self.in_operator_name)
    }

    /// The scripts `sub` and `sup` on the class atom `base` (`\mathop{…}`),
    /// placed by `style`. A horizontal brace is an operator already:
    /// `\nolimits` on it in `\mathop` (`\mathop{\overbrace{x}}\nolimits_o`,
    /// the writer's spelling for KaTeX) places them beside the brace itself,
    /// as `\overbrace{x}\nolimits_o` does. With no script the `\mathop`
    /// atom stays (`\mathop{\overbrace{x}}\nolimits`): TeX sets it as the
    /// bare brace, but KaTeX sets a bare brace as an inner atom, not with
    /// the operator's spacing. Out of line, so that the frame of
    /// [`Self::parse_element`], which deep nesting repeats, does not grow.
    #[inline(never)]
    fn scripts_on_mathop(
        &mut self,
        base: NodeId,
        sub: NodeId,
        sup: NodeId,
        style: LimitStyle,
    ) -> NodeId {
        if style == LimitStyle::SubSup
            && (sub.is_some() || sup.is_some())
            && let CompactNode::MathAtom {
                atom_type: MathAtomType::Op,
                content,
            } = *self.arena.node(base)
            && crate::ast::brace_side(&self.arena, content).is_some()
        {
            return self.make_script_node(content, sub, sup);
        }
        let scripted = self.make_script_node(base, sub, sup);
        self.apply_limit_style(scripted, style)
    }

    /// Parse one element: an atom optionally followed by scripts.
    #[inline]
    fn parse_element<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        if self.check_node_limit() {
            return Err(nom::Err::Failure(nom::error::Error::new(
                input,
                nom::error::ErrorKind::TooLarge,
            )));
        }
        // Handle leading ^/_ /' with implicit empty base (e.g., {^3+1})
        if input.starts_with('^')
            || input.starts_with('_')
            || (!self.in_operator_name && input.starts_with('\''))
        {
            let base = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
            let result = self.parse_scripts(input, base);
            if let Ok((_, id)) = result {
                self.implicit_base_script = Some(id);
            }
            return result;
        }
        let grouped = input.starts_with('{');
        let (input, mut base) = self.parse_atom(input)?;
        if grouped {
            base = self.group_without_relax(base);
        }
        // A letter or a number in braces is ordinary as it is (`{x}^2`).
        let grouped = grouped
            && !matches!(
                *self.arena.node(base),
                CompactNode::Identifier(_) | CompactNode::Number(_)
            );
        // A brace group is an ordinary atom: `a{:}b`.
        if grouped
            && let CompactNode::Symbol(SymbolKind::Relation, sid) = *self.arena.node(base)
            && self.arena.str_val(sid) == ":"
        {
            *self.arena.node_mut_in_place(base) = CompactNode::Symbol(SymbolKind::Ordinary, sid);
        }
        if grouped {
            base = self.ordinary_symbol(input, base);
        }
        // An infix fraction command is no atom: scripts after it begin the
        // next one, the denominator's first (`a \over^2 b`).
        if self.is_infix_marker_id(base) {
            return Ok((input, base));
        }
        if grouped
            && matches!(
                *self.arena.node(base),
                CompactNode::Operator { .. }
                    | CompactNode::StructuredOperator { .. }
                    | CompactNode::MathAtom {
                        atom_type: MathAtomType::Op,
                        ..
                    }
            )
            && self
                .script_marker_at(&input[skip_ws_bytes(input.as_bytes())..])
                .is_some()
        {
            // Braces make a TeX ordinary atom. Preserve that boundary when
            // flattening a singleton operator group would move its scripts.
            let ordinary = self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Ord,
                content: base,
            });
            return self.parse_scripts(input, ordinary);
        }

        if grouped && let Some(ordinary) = self.ordinary_operator(input, base) {
            return Ok((input, ordinary));
        }
        // Any other atom that is no ordinary one (`{\sum x}`, `{-}^2`,
        // `{\left(x\right)}`) is one in braces, scripts and all.
        if grouped && let Some(ordinary) = self.ordinary_group(input, base) {
            return self.parse_scripts(input, ordinary);
        }
        // So is glue in a group (`{\quad}`).
        if grouped
            && matches!(*self.arena.node(base), CompactNode::Space(_))
            && !self.scripts_follow(input)
        {
            return Ok((input, self.empty_ordinary(base)));
        }

        // N-ary operators consume scripts + body specially
        if self.is_nary_id(base) {
            return self.parse_nary_rest(input, base);
        }

        if let CompactNode::StructuredOperator { content, form } = *self.arena.node(base) {
            let (rest, ((sub, sup), modifier)) = self.parse_script_fields_with_limits(input)?;
            let starred = form.is_starred();
            let limits = form.limit_style();
            let operator = if starred {
                if let Some(new_limits) = modifier.filter(|&value| value != limits) {
                    self.arena.push_node(CompactNode::StructuredOperator {
                        content,
                        form: OperatorNameForm::Starred(new_limits),
                    })
                } else {
                    base
                }
            } else {
                base
            };
            return Ok((rest, self.make_script_node(operator, sub, sup)));
        }

        // Named operators retain ordinary script nodes; their Operator.limits
        // field carries the effective modifier for writers/renderers.
        if let CompactNode::Operator { name, limits } = *self.arena.node(base) {
            let unstarred_operator = self.last_unstarred_operator == Some(base);
            let (rest, ((sub, sup), modifier)) = self.parse_script_fields_with_limits(input)?;
            // An unstarred custom name ignores placement controls. Only
            // allocate another operator when its actual placement changes.
            let operator = if let Some(new_limits) =
                modifier.filter(|&v| !unstarred_operator && v != limits)
            {
                self.arena.push_node(CompactNode::Operator {
                    name,
                    limits: new_limits,
                })
            } else {
                base
            };
            return Ok((rest, self.make_script_node(operator, sub, sup)));
        }

        // \idotsint is an operator but takes no body. Keep its canonical
        // three-symbol row, including when it takes an empty limit.
        if !grouped
            && let CompactNode::Row(span) = *self.arena.node(base)
            && crate::ast::normalize::is_idotsint_ids(&self.arena, self.arena.children(span))
        {
            let (rest, ((sub, sup), modifier)) = self.parse_script_fields_with_limits(input)?;
            let style = modifier.unwrap_or(LimitStyle::SubSup);
            return Ok((rest, self.scripts_on_mathop(base, sub, sup, style)));
        }

        // Compound `\mathop` bases need an under/over wrapper because the
        // existing MathAtom node has no limit-style field.
        if let Some(default_style) = self.operator_limit_style(base) {
            let (rest, ((sub, sup), modifier)) = self.parse_script_fields_with_limits(input)?;
            // Named content already has a field for a placement override.
            // Keep a plain outer mathop grouped when no override was given.
            if let Some(limits) = modifier
                && let CompactNode::MathAtom {
                    atom_type: MathAtomType::Op,
                    content,
                } = *self.arena.node(base)
                && let CompactNode::Operator { name, .. } = *self.arena.node(content)
            {
                let named = self.arena.push_node(CompactNode::Operator { name, limits });
                return Ok((rest, self.make_script_node(named, sub, sup)));
            }
            let style = modifier.unwrap_or(default_style);
            return Ok((rest, self.scripts_on_mathop(base, sub, sup, style)));
        }

        // `\underbrace` is a `\mathop` with `\limits`: its scripts are labels.
        // A present label is set even when it is empty, as a limit is.
        if !grouped && crate::ast::brace_side(&self.arena, base).is_some() {
            let (rest, ((sub, sup), modifier)) = self.parse_script_fields_with_limits(input)?;
            let style = match modifier {
                Some(LimitStyle::SubSup) => LimitStyle::SubSup,
                _ => LimitStyle::AboveBelow,
            };
            let scripted = self.make_script_node(base, sub, sup);
            return Ok((rest, self.apply_limit_style(scripted, style)));
        }

        // An empty group is an ordinary atom of its own (`x={}`, `{}-x`),
        // as `\mathord{}` is; a script on it keeps the empty base.
        let empty_atom = grouped && self.is_empty_row(base) && !self.scripts_follow(input);
        let (rest, scripted) = self.parse_scripts(input, base)?;
        // Placement controls are only meaningful after an operator. Keep the
        // permissive empty command for standalone package input, but reject it
        // when it follows an ordinary scripted atom instead of silently
        // turning the control into an empty row.
        if starts_limit_modifier(rest) && consume_limit_modifiers(rest).1.is_some() {
            return Err(nom::Err::Error(nom::error::Error::new(
                rest,
                nom::error::ErrorKind::Tag,
            )));
        }
        if empty_atom {
            return Ok((rest, self.empty_ordinary(base)));
        }
        Ok((rest, scripted))
    }

    /// Whether scripts follow at `input`, as [`Self::parse_scripts`] reads
    /// them.
    fn scripts_follow(&self, input: &str) -> bool {
        let start = &input[skip_ws_bytes(input.as_bytes())..];
        let (_, start) = self.split_transparent_before_field(start, false);
        self.script_marker_at(start).is_some()
    }

    /// TeX's ordinary atom (`{}`, `\mathord{}`, `{\quad}`) around the empty
    /// row or glue `empty`. An empty row alone is nothing (`\relax`).
    fn empty_ordinary(&mut self, empty: NodeId) -> NodeId {
        self.arena.push_node(CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content: empty,
        })
    }

    #[inline]
    fn record_element_range(&mut self, input: &str, rest: &str, id: NodeId) {
        // Kept here, not in the list loops, whose frames deep nesting repeats.
        self.applied = matches!(*self.arena.node(id),
            CompactNode::Symbol(_, sid) if self.arena.str_val(sid) == "\u{2061}");
        if self.source_ranges
            && let Some(start) = self.source_span_of(input).map(|span| span.start)
            && let Some(end) = self.source_span_of(rest).map(|span| span.start)
        {
            self.arena.set_source_range(id, Span::new(start, end));
        }
    }

    /// Parse one KaTeX-compatible Unicode script run. KaTeX stops a run when
    /// the subscript/superscript kind changes, then lets the normal script
    /// loop consume the complementary kind. This keeps `x₂³₄` from silently
    /// merging both subscripts into one row.
    fn parse_unicode_script_arg_run<'a>(
        &mut self,
        input: &'a str,
        is_sub: bool,
    ) -> IResult<&'a str, NodeId> {
        let mut glyphs = input
            .char_indices()
            .map_while(|(offset, scalar)| {
                let (sub, glyph) = decode_script_scalar(scalar)?;
                (sub == is_sub).then_some((offset + scalar.len_utf8(), glyph))
            })
            .fuse()
            .peekable();
        let mut ids = SmallVec::<[NodeId; 4]>::new();
        let mut consumed = 0;
        while let Some((end, glyph)) = glyphs.next() {
            consumed = end;
            let id = if self.in_operator_name && glyph == '-' {
                // amsopn assigns a literal hyphen in an operator-name math
                // list an ordinary punctuation class. Keep Unicode
                // superscript-minus runs on that same path as an explicit
                // `^{-...}` spelling; outside an operator name the normal
                // binary minus class is still produced below.
                let sid = self.push_char_str('-');
                self.arena
                    .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid))
            } else if glyph.is_ascii_digit() {
                // Store a contiguous number as one atom, just like ASCII
                // input. Each digit is already a single decoded ASCII byte.
                let mut digits = SmallVec::<[u8; 16]>::new();
                digits.push(glyph as u8);
                while let Some((end, digit)) = glyphs.next_if(|(_, c)| c.is_ascii_digit()) {
                    digits.push(digit as u8);
                    consumed = end;
                }
                let text = std::str::from_utf8(&digits).expect("script digits are ASCII");
                let sid = self.arena.push_str(text);
                self.arena.push_node(CompactNode::Number(sid))
            } else if glyph.is_alphabetic() {
                let sid = self.push_char_str(glyph);
                self.arena.push_node(CompactNode::Identifier(sid))
            } else {
                self.push_ascii_math_symbol(glyph)
            };
            ids.push(id);
            self.ensure_node_budget(&input[consumed..])?;
        }
        Ok((&input[consumed..], self.flatten_single(&ids)))
    }

    fn operator_limit_style(&self, id: NodeId) -> Option<LimitStyle> {
        match *self.arena.node(id) {
            CompactNode::MathAtom {
                atom_type: MathAtomType::Op,
                ..
            } => Some(LimitStyle::Default),
            _ => None,
        }
    }

    fn make_script_node(&mut self, base: NodeId, sub: NodeId, sup: NodeId) -> NodeId {
        match (sub.is_some(), sup.is_some()) {
            (true, true) => self.arena.push_node(CompactNode::SubSup { base, sub, sup }),
            (true, false) => self.arena.push_node(CompactNode::Subscript { base, sub }),
            (false, true) => self.arena.push_node(CompactNode::Superscript { base, sup }),
            (false, false) => base,
        }
    }

    fn apply_limit_style(&mut self, id: NodeId, style: LimitStyle) -> NodeId {
        match style {
            LimitStyle::SubSup => id,
            LimitStyle::AboveBelow | LimitStyle::Default => {
                let movable_limits = style == LimitStyle::Default;
                match *self.arena.node(id) {
                    CompactNode::Subscript { base, sub } => {
                        self.arena.push_node(CompactNode::Underscript {
                            base,
                            under: sub,
                            movable_limits,
                        })
                    },
                    CompactNode::Superscript { base, sup } => {
                        self.arena.push_node(CompactNode::Overscript {
                            base,
                            over: sup,
                            movable_limits,
                        })
                    },
                    CompactNode::SubSup { base, sub, sup } => {
                        self.arena.push_node(CompactNode::UnderOver {
                            base,
                            under: sub,
                            over: sup,
                            movable_limits,
                        })
                    },
                    _ => id,
                }
            },
        }
    }

    /// A group's list without the nothing `\relax` leaves in it, so that
    /// `{\relax}` is the empty atom `{}` and `{\relax\times}` is `{\times}`.
    fn group_without_relax(&mut self, group: NodeId) -> NodeId {
        let CompactNode::Row(span) = *self.arena.node(group) else {
            return group;
        };
        // One pass: the only atom left, if any, and whether a `\relax` was.
        let mut only = NodeId::NONE;
        let mut relaxed = false;
        for &id in self.arena.children(span) {
            if self.is_empty_row(id) {
                relaxed = true;
            } else if only == NodeId::NONE {
                only = id;
            } else {
                return group;
            }
        }
        if !relaxed || self.arena.attrs(group).is_some() {
            group
        } else if only == NodeId::NONE {
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY))
        } else {
            only
        }
    }

    #[inline(always)]
    fn is_empty_row(&self, id: NodeId) -> bool {
        matches!(*self.arena.node(id), CompactNode::Row(span) if self.arena.children(span).is_empty())
    }

    /// The limits `sub` and `sup` of a large operator as they are set. A
    /// present limit is set, as TeX sets it, even an empty one; one that is
    /// only empty groups and zero-width glue is the empty group, which TeX
    /// sets alike (`\sum_{\kern0pt}` is `\sum_{}`). One that draws nothing
    /// but invisible operators keeps them (other formats carry them), and
    /// loses its line breaks and style switches, which do nothing in a limit
    /// (`\sum_{\\}` with an invisible times before the `\\` is `\sum_{}`
    /// with only that operator).
    fn set_limits(&mut self, sub: NodeId, sup: NodeId) -> (NodeId, NodeId) {
        let [sub, sup] = [sub, sup].map(|limit| {
            if limit.is_none() || self.is_empty_row(limit) {
                return limit;
            }
            match super::blank_limit(&self.arena, limit) {
                Some(super::BlankLimit::Empty) => {
                    self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY))
                },
                Some(super::BlankLimit::Invisible) => {
                    super::drop_blank_controls(&mut self.arena, limit);
                    limit
                },
                None => limit,
            }
        });
        (sub, sup)
    }

    /// Attach the current math atom's scripts. Braces or a new atom start
    /// another list of postfix fields.
    #[inline]
    fn parse_scripts<'a>(&mut self, input: &'a str, base: NodeId) -> IResult<&'a str, NodeId> {
        let start = &input[skip_ws_bytes(input.as_bytes())..];
        let (skipped, start) = self.split_transparent_before_field(start, false);
        if self.script_marker_at(start).is_none() {
            return Ok((start, base));
        };
        self.report_skipped_metadata(skipped);
        // `parse_element` returns an infix fraction command before its scripts.
        debug_assert!(!self.is_infix_marker_id(base));
        let (rest, (sub, sup)) = self.script_fields(start, false, None).or_else(|error| {
            // A trailing script marker is a common editor input while a
            // user is still typing its argument. Keep the valid base and
            // consume only the marker so following tokens remain at their
            // normal list boundary. Other script errors retain their
            // existing strict/lenient behavior.
            if self.editor_recovery_enabled()
                && let Some(marker) = self.script_marker_at(start)
                && script_marker_has_no_argument(start, marker)
            {
                self.warn_missing_script_argument(start, marker);
                let marker_len = start.chars().next().map_or(0, char::len_utf8);
                return Ok((&start[marker_len..], (NodeId::NONE, NodeId::NONE)));
            }
            if !self.lenient
                && self.recovery_context == RecoveryContext::UserSource
                && self.abort.is_none()
                && let Some(marker) = self.script_marker_at(start)
                && script_marker_has_no_argument(start, marker)
            {
                self.abort = Some(Error::LatexParse {
                    message: format!(
                        "missing {} argument after `{}`",
                        if marker.is_subscript() {
                            "subscript"
                        } else {
                            "superscript"
                        },
                        if marker.is_subscript() { "_" } else { "^" }
                    ),
                    span: self.source_span_of(start),
                });
            }
            Err(error)
        })?;
        let node = match (sub.is_some(), sup.is_some()) {
            (true, true) => CompactNode::SubSup { base, sub, sup },
            (true, false) => CompactNode::Subscript { base, sub },
            (false, true) => CompactNode::Superscript { base, sup },
            // Empty scripts on nothing (`{}_{}`, `\relax^{}`) leave TeX's
            // empty ordinary atom, as `{}`, not nothing.
            (false, false) if self.is_empty_row(base) => {
                let empty = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
                return Ok((rest, self.empty_ordinary(empty)));
            },
            (false, false) => return Ok((rest, base)),
        };
        Ok((rest, self.arena.push_node(node)))
    }

    /// `input` split after the commands at its start that TeX adds nothing to
    /// the list for (`\relax`, and amsmath's `\nonumber` and `\notag`, which
    /// only set a flag) when a script (or, with `placement`, a placement
    /// control) follows them: the source skipped and what follows it, or
    /// nothing and `input`. What follows them is a field of the atom before:
    /// `\lim\relax_x` is `\lim_x`.
    #[inline]
    fn split_transparent_before_field<'a>(
        &self,
        input: &'a str,
        placement: bool,
    ) -> (&'a str, &'a str) {
        // Each transparent command starts `\r` or `\n`.
        if !matches!(input.as_bytes(), [b'\\', b'r' | b'n', ..]) {
            return ("", input);
        }
        let rest = self.skip_transparent_commands(input, placement);
        (&input[..input.len() - rest.len()], rest)
    }

    #[cold]
    fn skip_transparent_commands<'a>(&self, input: &'a str, placement: bool) -> &'a str {
        let rest = self.past_transparent_commands(input);
        if rest.len() != input.len()
            && (self.script_marker_at(rest).is_some()
                || placement && consume_limit_modifiers(rest).1.is_some())
        {
            rest
        } else {
            input
        }
    }

    /// `input` past the commands at its start that TeX adds nothing to the
    /// list for, and the white space after each. Each of a run of them is
    /// looked past in turn, so the end of the run is noted to be found again
    /// from any command in it without reading the run again.
    #[inline(never)]
    fn past_transparent_commands<'a>(&self, input: &'a str) -> &'a str {
        let address = input.as_ptr() as usize;
        let text_end = address + input.len();
        let (start, end, noted_end) = self.transparent_run.get();
        if (start..end).contains(&address) && noted_end == text_end {
            return &input[end - address..];
        }
        let mut rest = input;
        while let Some(after) = TRANSPARENT_COMMANDS
            .iter()
            .find_map(|name| strip_control_word(rest, name))
        {
            count_look_ahead_step();
            rest = &after[skip_ws_bytes(after.as_bytes())..];
        }
        if rest.len() != input.len() && self.in_open_buffer(input) {
            self.transparent_run
                .set((address, text_end - rest.len(), text_end));
        }
        rest
    }

    /// Report the equation metadata in `skipped`, the source
    /// [`Self::split_transparent_before_field`] skipped, as reading it as an
    /// element would.
    #[inline]
    fn report_skipped_metadata(&mut self, skipped: &str) {
        if !skipped.is_empty() {
            self.report_metadata_in(skipped);
        }
    }

    #[cold]
    fn report_metadata_in(&mut self, skipped: &str) {
        let mut rest = skipped;
        while let Some(at) = rest.find('\\') {
            rest = &rest[at..];
            for name in ["nonumber", "notag"] {
                if strip_control_word(rest, name).is_some() {
                    self.warn_dropped_equation_metadata(name);
                }
            }
            rest = &rest[1..];
        }
    }

    fn warn_dropped_equation_metadata(&mut self, name: &str) {
        self.warn_with_code(
            format!(
                "\\{name} equation metadata was dropped; equation numbering is not represented"
            ),
            DiagnosticCode::ReaderInterpretation,
        );
    }

    /// Parse a sequence of scripts with `\limits`/`\nolimits` controls that
    /// may occur before, between, or after the script fields. The last
    /// placement modifier wins, matching TeX's scanner.
    fn parse_script_fields_with_limits<'a>(
        &mut self,
        input: &'a str,
    ) -> IResult<&'a str, ((NodeId, NodeId), Option<LimitStyle>)> {
        let mut placement = None;
        let (rest, (sub, sup)) = self.script_fields(input, true, Some(&mut placement))?;
        Ok((rest, (self.set_limits(sub, sup), placement)))
    }

    /// Collect all postfix fields of one base. Operators additionally accept
    /// placement controls between fields, with the final control taking effect.
    fn script_fields<'a>(
        &mut self,
        mut input: &'a str,
        keep_empty_limits: bool,
        mut placement: Option<&mut Option<LimitStyle>>,
    ) -> IResult<&'a str, (NodeId, NodeId)> {
        let (mut sub, mut sup) = (NodeId::NONE, NodeId::NONE);
        let mut saw_unicode = false;
        loop {
            let spaced = &input[skip_ws_bytes(input.as_bytes())..];
            let (skipped, next) = self.split_transparent_before_field(spaced, placement.is_some());
            if next.starts_with('\\')
                && let Some(current) = placement.as_deref_mut()
            {
                let (rest, modifier) = consume_limit_modifiers(next);
                if let Some(modifier) = modifier {
                    *current = Some(modifier);
                    self.report_skipped_metadata(skipped);
                    input = rest;
                    continue;
                }
            }
            let Some(marker) = self.script_marker_at(next) else {
                // An old-style font switch adds no atom either (`x^1\rm^2`).
                // Before a script of the other kind it still ends the base
                // here, unlike TeX's `x^1\rm_2`.
                if next.starts_with('\\')
                    && (sub.is_some() || sup.is_some())
                    && let Some((after, is_sub)) = self.script_past_font_switches(next)
                    && self.ends_on_second_script(if is_sub { sub } else { sup }, saw_unicode)
                    && !self.double_script(after, is_sub)
                {
                    return Err(nom::Err::Error(nom::error::Error::new(
                        after,
                        nom::error::ErrorKind::Verify,
                    )));
                }
                break;
            };
            let is_sub = marker.is_subscript();
            let slot = if is_sub { &mut sub } else { &mut sup };
            if !marker.is_unicode() && slot.is_some() {
                if !self.ends_on_second_script(*slot, saw_unicode) {
                    break;
                }
                // TeX's "Double superscript": white space, a comment, `\relax`
                // and a prime add no atom, so they do not end the nucleus
                // (`x^1 ^2`, `x^1\relax^2`, `x^1'`, `{}^1 ^2`).
                if self.double_script(next, is_sub) {
                    break;
                }
                return Err(nom::Err::Error(nom::error::Error::new(
                    next,
                    nom::error::ErrorKind::Verify,
                )));
            }
            saw_unicode |= marker.is_unicode();
            self.report_skipped_metadata(skipped);
            let (rest, arg) = match marker {
                ScriptMarker::UnicodeSub | ScriptMarker::UnicodeSup => {
                    self.parse_unicode_script_arg_run(next, is_sub)?
                },
                ScriptMarker::Sub | ScriptMarker::Sup => {
                    // An argument needs no group either.
                    if self.command_depth >= MAX_PARSE_DEPTH {
                        return Err(self.structural_limit(next));
                    }
                    self.command_depth += 1;
                    let parsed = self.parse_script_arg(&next[1..], is_sub);
                    self.command_depth -= 1;
                    parsed?
                },
                ScriptMarker::Primes => self.parse_prime_argument(next)?,
            };
            // KaTeX assigns the newest contiguous Unicode run to its slot.
            // Operator templates retain explicitly empty script arguments.
            if keep_empty_limits || !self.is_empty_row(arg) {
                *slot = arg;
            }
            input = rest;
        }
        Ok((input, (sub, sup)))
    }

    /// Whether a second script of the kind whose first is `slot` is TeX's
    /// double script. Older Mathema expressions use a detached empty-base
    /// script after an empty or invisible first script or a bare limit
    /// operator, so those end the base instead, unless a Unicode script
    /// was read.
    fn ends_on_second_script(&self, slot: NodeId, saw_unicode: bool) -> bool {
        slot.is_some()
            && (saw_unicode
                || !(crate::ast::normalize::is_effectively_empty_node(&self.arena, slot)
                    || crate::ast::normalize::takes_limits(&self.arena, *self.arena.node(slot))))
    }

    /// The script marker after the old-style font switches (`\rm`, `\bf`)
    /// at the start of `input`, with white space and commands that add no
    /// atom between them, and whether it is a subscript. TeX's font
    /// switches add nothing to the list, so the marker is a script on the
    /// nucleus before them.
    #[cold]
    #[inline(never)]
    fn script_past_font_switches<'a>(&self, input: &'a str) -> Option<(&'a str, bool)> {
        let mut rest = input;
        let mut switched = false;
        loop {
            rest = &rest[skip_ws_bytes(rest.as_bytes())..];
            if let Some((after, _)) = legacy_font_declaration(rest) {
                count_look_ahead_step();
                (rest, switched) = (after, true);
                continue;
            }
            let past = self.past_transparent_commands(rest);
            if past.len() == rest.len() {
                break;
            }
            rest = past;
        }
        let marker = self
            .script_marker_at(rest)
            .filter(|marker| switched && !marker.is_unicode())?;
        Some((rest, marker.is_subscript()))
    }

    /// A second script of one kind at `marker` on a nucleus that has one
    /// already: TeX's "Double superscript" or "Double subscript". When
    /// strict, an error for the caller's own source (a package rewrite fails
    /// back to its command). When lenient, a warning, and `true`: the script
    /// is read on an empty base of its own, as `x^1{}^2`.
    #[cold]
    #[inline(never)]
    fn double_script(&mut self, marker: &str, is_sub: bool) -> bool {
        let role = if is_sub { "subscript" } else { "superscript" };
        let span = self
            .source_span_of(marker)
            .map(|span| Span::new(span.start, span.start + 1));
        if self.recovery_context == RecoveryContext::GeneratedRewrite {
            // The rewrite fails back to its command, whose error names this.
            self.rewrite_double_script.get_or_insert(is_sub);
            return false;
        }
        if !self.lenient {
            if self.abort.is_none() {
                self.abort = Some(Error::LatexParse {
                    message: format!(
                        "double {role}: the base already has a {role}; write `{{}}` before the second for an empty base of its own"
                    ),
                    span,
                });
            }
            return false;
        }
        /// Occurrences reported before one summary takes their place.
        const REPORTED: usize = 100;
        let place = self.place(marker);
        let (seen, unreported) = &mut **self.double_scripts.get_or_insert_with(Box::default);
        if !seen.insert(place) {
            // The same text re-read after backtracking.
            return true;
        }
        if seen.len() > REPORTED {
            *unreported += 1;
            return true;
        }
        self.push_diagnostic_with_code(
            Diagnostic {
                kind: DiagnosticKind::Warning,
                message: format!(
                    "double {role}; read the second {role} on an empty base, as after `{{}}`"
                ),
                span,
            },
            DiagnosticCode::ReaderRecovery,
        );
        true
    }

    fn parse_prime_argument<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let count = input.bytes().take_while(|&b| b == b'\'').count();
        let rest = &input[count..];
        let mut ids = SmallVec::<[NodeId; 4]>::new();
        for _ in 0..count {
            self.ensure_node_budget(rest)?;
            let sid = self.arena.push_str("\u{2032}");
            ids.push(
                self.arena
                    .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid)),
            );
        }
        // TeX's primes take only a `^` right after them: a space ends them
        // (`x' ^1` is a double superscript). A comment does not, with its
        // line ending (`x'%\n^1` is `x'^1`), which the preprocessor drops.
        let rest = if let Some(arg) = rest.strip_prefix('^') {
            let (rest, extra) = self.parse_script_arg(arg, false)?;
            ids.push(extra);
            rest
        } else {
            rest
        };
        Ok((rest, self.flatten_single(&ids)))
    }

    /// Parse an n-ary operator with optional limits and a body.
    fn parse_nary_rest<'a>(&mut self, input: &'a str, op_id: NodeId) -> IResult<&'a str, NodeId> {
        let CompactNode::Symbol(_, sid) = *self.arena.node(op_id) else {
            return Ok((input, op_id));
        };
        let op_char = self.arena.str_val(sid).chars().next().unwrap_or('\u{2211}');
        // Before the scripts, which may hold another one.
        let bare_integral = self.bare_integral == Some(op_id);

        // TeX accepts placement modifiers before, between, and after script
        // fields. The last modifier wins.
        let (input, ((sub_id, sup_id), modifier)) = self.parse_script_fields_with_limits(input)?;
        // `\intop` and `\int\displaylimits` set an integral's limits above
        // and below in display style. That is MathML's movable under/over
        // node, not the default n-ary one, whose integral keeps them beside.
        let display_limits = match modifier {
            Some(LimitStyle::Default) => crate::unicode::symbols::is_integral_operator(op_char),
            None => bare_integral,
            Some(_) => false,
        };
        // A present limit is set, even an empty one, as in TeX (`\intop_{}x`
        // has an empty limit below it in display style).
        if display_limits && (sub_id.is_some() || sup_id.is_some()) {
            let node = match (sub_id != NodeId::NONE, sup_id != NodeId::NONE) {
                (true, true) => CompactNode::UnderOver {
                    base: op_id,
                    under: sub_id,
                    over: sup_id,
                    movable_limits: true,
                },
                (true, false) => CompactNode::Underscript {
                    base: op_id,
                    under: sub_id,
                    movable_limits: true,
                },
                _ => CompactNode::Overscript {
                    base: op_id,
                    over: sup_id,
                    movable_limits: true,
                },
            };
            return Ok((input, self.arena.push_node(node)));
        }
        let limit_style = modifier.unwrap_or(LimitStyle::Default);
        let (input, _) = ws(input)?;

        // The body is the next element, or an empty row at a grammar boundary.
        // Use `parse_element` (not bare `parse_atom`) so a nested n-ary operator
        // body — e.g. the 2nd integral in `\int\limits.. \int\limits.. f` — is
        // itself routed through `parse_nary_rest` and keeps its \limits/limits.
        //
        // Inside a `\left...\right` fence the body must not consume the closing
        // `\right`; treat it as an empty body so the fence parser can terminate.
        // A fence separator in a `\left...\right` belongs to the fence, not
        // to the body (outside a fence `\middle` is a plain delimiter). An
        // infix fraction command divides the list the operator is in.
        // A declaration is no body: it applies to the rest of the list.
        let mut implicit_empty_body = false;
        let (input, body_id) = if is_nary_body_boundary(input)
            || starts_declaration(input)
            || infix::starts_infix_command(input)
            || (self.in_left_right && strip_control_word(input, "middle").is_some())
        {
            implicit_empty_body = true;
            let row_id = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
            (input, row_id)
        } else {
            // A body needs no group either, nor is it read by the operator's
            // own `parse_command`.
            if self.command_depth >= MAX_PARSE_DEPTH {
                return Err(self.structural_limit(input));
            }
            self.command_depth += 1;
            let body = self.parse_element(input);
            self.command_depth -= 1;
            let (rest, body) = body?;
            self.record_element_range(input, rest, body);
            let body = self.nary_body(body);
            let body = self.grouped_body(input, body);
            (rest, body)
        };
        // A declaration scoping the rest of the list (`\sum \bf a \over b`,
        // `\sum \color{red} a \over b`) splits around an infix fraction
        // command: that row divides the enclosing list, with the operator in
        // the numerator, so it is no body.
        let spliced = self.is_infix_marker_id(body_id) || self.row_holds_infix_marker(body_id);
        let body = if spliced {
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY))
        } else {
            body_id
        };
        let nary = self.arena.push_node(CompactNode::Nary {
            op: op_char,
            sub: sub_id,
            sup: sup_id,
            body,
            limits: limit_style,
        });
        self.last_implicit_nary = implicit_empty_body.then_some(nary);
        if !spliced {
            return Ok((input, nary));
        }
        let mut parts: SmallVec<[NodeId; 8]> = SmallVec::new();
        parts.push(nary);
        match *self.arena.node(body_id) {
            CompactNode::Row(span) if !self.is_infix_marker_id(body_id) => {
                parts.extend_from_slice(self.arena.children(span));
            },
            _ => parts.push(body_id),
        }
        let span = self.arena.push_children_deferred(&parts);
        Ok((input, self.arena.push_node(CompactNode::Row(span))))
    }

    /// Parse optional _{...} and ^{...} in any order, returning (sub, sup).
    /// Uses `NodeId::NONE` for absent limits.
    fn parse_optional_limits<'a>(&mut self, input: &'a str) -> IResult<&'a str, (NodeId, NodeId)> {
        self.script_fields(input, true, None)
    }

    /// Parse a single script argument: exactly one TeX token or one braced
    /// group, as TeX, KaTeX and MathJax read it.
    ///
    /// What counts as one token:
    /// - one character: an ASCII letter, digit or symbol, or one Unicode
    ///   scalar. A number is *not* one token: `x^22` is `x^{2}2` and `x^2.5`
    ///   is `x^{2}.5` (`x_ab` is likewise `x_{a}b`). Under
    ///   `Strictness::Lenient` a digit followed by more digits or a decimal
    ///   part is reported, since the whole number was most likely meant.
    /// - one control sequence together with the arguments it reads itself,
    ///   each of which is again one token or one group: `x^\alpha\beta` is
    ///   `x^{\alpha}\beta`, `x^\frac12` is `x^{\frac{1}{2}}`, and
    ///   `x^\mathrm{ab}` is `x^{\mathrm{ab}}`, all as in KaTeX (its `\frac`
    ///   and font commands are `allowedInArgument`). KaTeX rejects a command
    ///   that is not, such as `x^\sqrt2` ("Got function '\sqrt' with no
    ///   arguments as superscript"); mathema reads it as `x^{\sqrt{2}}`, as
    ///   MathJax does, rather than failing on input whose meaning is clear.
    /// - a braced group, whatever it holds.
    fn parse_script_arg<'a>(&mut self, input: &'a str, is_sub: bool) -> IResult<&'a str, NodeId> {
        let (mut input, _) = ws(input)?;
        let mut skipped_relax = false;
        while let Some(rest) = strip_control_word(input, "relax") {
            skipped_relax = true;
            let (rest, _) = ws(rest)?;
            input = rest;
        }
        if skipped_relax && script_argument_boundary(input) {
            return Ok((
                input,
                self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
            ));
        }
        if input.as_bytes().first() == Some(&b'\\')
            && let Some(command) = script_rejected_command(input)
        {
            return self.rejected_script_argument(input, command, is_sub);
        }
        if legacy_font_declaration(input).is_some() {
            // A legacy font declaration is a scope command, not an argument.
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Tag,
            )));
        }
        if matches!(input.as_bytes().first(), Some(b'0'..=b'9' | b'.')) {
            // One token, even at the start of a decimal (`x^2.5`, `x^.5`).
            if self.check_node_limit() {
                return Err(nom::Err::Failure(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::TooLarge,
                )));
            }
            if input.starts_with('.') {
                return self.parse_symbol_char(input);
            }
            if self.lenient {
                self.report_split_script_number(input, is_sub);
            }
            let sid = self.arena.push_str(&input[..1]);
            return Ok((&input[1..], self.arena.push_node(CompactNode::Number(sid))));
        }
        let argument_start = input;
        let (input, arg) = self.parse_atom(input)?;
        if matches!(self.arena.node(arg), CompactNode::StyleSwitch(_)) {
            // TeX requires a braced math list around a style declaration in
            // a subscript or superscript. A braced empty scope is a Row.
            return Err(nom::Err::Error(nom::error::Error::new(
                argument_start,
                nom::error::ErrorKind::Tag,
            )));
        }
        if self.check_node_limit() {
            return Err(nom::Err::Failure(nom::error::Error::new(
                input,
                nom::error::ErrorKind::TooLarge,
            )));
        }
        let arg = self.scope_lone_size(arg);
        // An infix fraction command (`x^\over`) divides no list here.
        self.stray_infix_marker(input, arg)
    }

    /// A `\color` switch or a line break where a script argument belongs
    /// (`x^\color{red}a b`, `x^\\`). Neither is an argument: KaTeX rejects
    /// both ("Got function … with no arguments as superscript"), and TeX
    /// has no reading that keeps the formula's structure. An error when
    /// strict. When lenient, with a warning, the color applies to the one
    /// argument after it, and a line break leaves the script empty and
    /// stays in the enclosing list.
    #[cold]
    #[inline(never)]
    fn rejected_script_argument<'a>(
        &mut self,
        input: &'a str,
        command: &str,
        is_sub: bool,
    ) -> IResult<&'a str, NodeId> {
        let role = if is_sub { "subscript" } else { "superscript" };
        let message = format!("got {command} with no arguments as {role}; brace the {role}");
        if !self.lenient {
            if self.recovery_context == RecoveryContext::UserSource && self.abort.is_none() {
                self.abort = Some(Error::LatexParse {
                    message,
                    span: self.source_span_of(&input[..command.len()]),
                });
            }
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Verify,
            )));
        }
        self.push_diagnostic_with_code(
            Diagnostic {
                kind: DiagnosticKind::Warning,
                message: message.clone(),
                span: self.source_span_of(&input[..command.len()]),
            },
            DiagnosticCode::ReaderInterpretation,
        );
        if command != "\\color" {
            // The line break is read by the enclosing list.
            return Ok((
                input,
                self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
            ));
        }
        // A chain of switches (`x^\color{red}\color{blue}a`) is read in a
        // loop, not by recursion, which no depth guard would bound: each
        // colours the rest of the chain.
        let mut colors: SmallVec<[StrId; 4]> = SmallVec::new();
        let mut rest = input;
        loop {
            let (after, color) = self.parse_color_arg(&rest["\\color".len()..])?;
            colors.push(self.arena.push_str(&color));
            let (after, _) = ws(after)?;
            self.ensure_node_budget(after)?;
            rest = after;
            if script_rejected_command(rest) != Some("\\color") {
                break;
            }
            self.push_diagnostic_with_code(
                Diagnostic {
                    kind: DiagnosticKind::Warning,
                    message: message.clone(),
                    span: self.source_span_of(&rest[.."\\color".len()]),
                },
                DiagnosticCode::ReaderInterpretation,
            );
        }
        let (rest, mut content) = if script_argument_boundary(rest) {
            (
                rest,
                self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
            )
        } else {
            self.parse_script_arg(rest, is_sub)?
        };
        for &color in colors.iter().rev() {
            content = self.arena.push_node(CompactNode::Color { color, content });
        }
        Ok((rest, content))
    }

    /// Report a script argument that is the first digit of a longer number
    /// (`x^22`, `x_2.5`): valid TeX, but the whole number was most likely
    /// meant. `digits` starts at that first digit.
    #[cold]
    #[inline(never)]
    fn report_split_script_number(&mut self, digits: &str, is_sub: bool) {
        let bytes = digits.as_bytes();
        let decimal = |i: usize| {
            bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)
        };
        if !(bytes.get(1).is_some_and(u8::is_ascii_digit) || decimal(1)) {
            return;
        }
        let mut end = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
        if decimal(end) {
            end += 1 + bytes[end + 1..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
        }
        /// Occurrences reported before one summary takes their place.
        const REPORTED: usize = 100;
        let place = self.place(digits);
        let (seen, unreported) = &mut **self.split_numbers.get_or_insert_with(Box::default);
        if !seen.insert(place) {
            // The same text re-read after backtracking.
            return;
        }
        if seen.len() > REPORTED {
            *unreported += 1;
            return;
        }
        let number = &digits[..end];
        let (marker, role, verb) = if is_sub {
            ('_', "subscript", "lower")
        } else {
            ('^', "superscript", "raise")
        };
        let first = &number[..1];
        let span = self.source_span_of(number);
        let message = if span.is_some() {
            format!(
                "only the first digit `{first}` is the {role}; write `{marker}{{{number}}}` to {verb} the whole number"
            )
        } else {
            // The text came from a macro expansion or a package rewrite,
            // so the caller may not have written `^22` anywhere.
            format!(
                "after macro expansion, only the first digit `{first}` of `{number}` is the {role}; brace the number to {verb} all of it"
            )
        };
        self.push_diagnostic_with_code(
            Diagnostic {
                kind: DiagnosticKind::Warning,
                message,
                span,
            },
            DiagnosticCode::ReaderInterpretation,
        );
    }

    #[cold]
    fn summarize_split_numbers(&mut self) {
        if let Some(reports) = &self.split_numbers
            && reports.1 > 0
        {
            self.warn_with_code(
                format!(
                    "{} more script arguments that split a number not listed",
                    reports.1
                ),
                DiagnosticCode::ReaderInterpretation,
            );
        }
    }

    /// The span of `text` in the caller's input, when it is a slice of that
    /// input rather than of text the preprocessor rewrote.
    fn source_span_of(&self, text: &str) -> Option<Span> {
        let (base, len) = self.source;
        let start = (text.as_ptr() as usize).checked_sub(base);
        if let Some(start) = start
            && let Some(end) = start.checked_add(text.len())
            && end <= len
        {
            return Some(Span::new(start, end));
        }
        self.comment_map.as_ref()?.span_of(text)
    }

    // -----------------------------------------------------------------------
    // Atoms — byte-dispatch for hot-path performance
    // -----------------------------------------------------------------------

    /// Parse a single atom using byte dispatch.
    ///
    /// Instead of trying each sub-parser sequentially (try_alt!), we
    /// inspect the first byte to dispatch directly to the correct parser.
    /// This avoids the overhead of failed nom combinator attempts.
    #[inline]
    fn parse_atom<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        if self.check_node_limit() {
            return Err(nom::Err::Failure(nom::error::Error::new(
                input,
                nom::error::ErrorKind::TooLarge,
            )));
        }
        match input.as_bytes().first() {
            Some(b'{') => self.parse_braced_group(input),
            Some(b'\\') => self.parse_command(input),
            Some(b'0'..=b'9') => self.parse_number(input),
            // Only an adjacent digit starts a decimal. Across whitespace
            // the point falls through to the ordinary symbol below.
            Some(b'.') if input.as_bytes().get(1).is_some_and(u8::is_ascii_digit) => {
                self.parse_number(input)
            },
            Some(b'-' | b'*' | b'\'') if self.in_operator_name => {
                // amsopn assigns these literal character codes in the
                // operator font; an apostrophe here is not a prime field.
                let sid = self.arena.push_str(&input[..1]);
                Ok((
                    &input[1..],
                    self.arena
                        .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid)),
                ))
            },
            Some(&b) if is_symbol_byte(b) => self.parse_symbol_char(input),
            Some(&b) if b.is_ascii_alphabetic() => self.parse_letter(input),
            // ~ is a non-breaking space in LaTeX
            Some(b'~') => Ok((
                &input[1..],
                self.arena
                    .push_node(CompactNode::Space(Rational::new(1, 4))),
            )),
            // $ in math mode is a no-op (used inside \hbox{$...$} etc.)
            Some(b'$') => Ok((
                &input[1..],
                self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
            )),
            Some(b'`') => Ok(self.parse_quote(input)),
            Some(b'"') => Ok(self.parse_quote(input)),
            // Non-ASCII: math spaces → explicit widths, letters → identifiers,
            // other characters → symbols
            Some(&b) if b > 127 => {
                let ch = input.chars().next().unwrap();
                let len = ch.len_utf8();
                let scripted_nbsp = ch == '\u{00a0}' && {
                    let rest = &input[len..];
                    self.script_marker_at(&rest[skip_ws_bytes(rest.as_bytes())..])
                        .is_some()
                };
                if decode_script_scalar(ch).is_some() || scripted_nbsp {
                    let sid = self.push_char_str(ch);
                    return Ok((
                        &input[len..],
                        self.arena
                            .push_node(CompactNode::Text(TextStyle::Normal, sid)),
                    ));
                }
                if let Some(width) = crate::unicode::math_space_width(ch) {
                    return Ok((
                        &input[len..],
                        self.arena.push_node(CompactNode::Space(width)),
                    ));
                }
                let sid = self.arena.push_str(&input[..len]);
                // Letterlike symbols such as ℜ and ℑ have named ordinary
                // atoms. Use the same class for their literals and commands,
                // leaving unmapped Unicode letters as identifiers.
                let kind = crate::unicode::symbols::literal_glyph_kind(ch);
                let node = match kind {
                    None | Some(SymbolKind::Alphabetic) if ch.is_alphabetic() => {
                        CompactNode::Identifier(sid)
                    },
                    _ => CompactNode::Symbol(kind.unwrap_or(SymbolKind::Ordinary), sid),
                };
                Ok((&input[len..], self.arena.push_node(node)))
            },
            _ => Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Alt,
            ))),
        }
    }

    /// A backtick is the opening quote ‘ and a double quote the closing quote
    /// glyph in TeX's math font (and in KaTeX).
    #[inline(never)]
    fn parse_quote<'a>(&mut self, input: &'a str) -> (&'a str, NodeId) {
        let glyph = if input.starts_with('`') {
            "\u{2018}"
        } else {
            "\""
        };
        let sid = self.arena.push_str(glyph);
        let node = CompactNode::Symbol(SymbolKind::Ordinary, sid);
        (&input[1..], self.arena.push_node(node))
    }

    /// Parse a braced group `{ ... }` into a Row (or single node).
    /// Also handles TeX infix fraction operators: `{a \over b}`, `{a \atop b}`,
    /// `{n \choose k}`, `{a \brace b}`, `{a \brack b}`.
    #[inline]
    fn parse_braced_group<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = char('{')(input)?;
        let (input, ids) = self.parse_node_list(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = char('}')(input)?;
        Ok((input, self.finish_braced_group(ids)))
    }

    /// The node a group of `ids` stands for.
    fn finish_braced_group(&mut self, ids: SmallVec<[NodeId; 8]>) -> NodeId {
        let ids = self.resolve_infix_fraction(ids);
        if ids.len() == 1 && matches!(*self.arena.node(ids[0]), CompactNode::StyleSwitch(_)) {
            // Keep an empty declaration group scoped. Flattening
            // `{"\scriptstyle"}` to a bare marker would make the declaration
            // affect the following sibling.
            let span = self.arena.push_children_deferred(&ids);
            self.arena.push_node(CompactNode::Row(span))
        } else {
            self.flatten_single(&ids)
        }
    }

    /// Parse a bracket group `[ ... ]` for optional arguments.
    ///
    /// Scans forward to the matching `]` (with brace-depth tracking) before
    /// parsing content, so that `]` atoms inside `is_symbol_byte` don't get
    /// consumed as content by `parse_node_list`.
    fn parse_bracket_group<'a>(
        &mut self,
        input: &'a str,
    ) -> IResult<&'a str, SmallVec<[NodeId; 8]>> {
        if !input.starts_with('[') {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Char,
            )));
        }
        let inner = &input[1..]; // skip '['
        let end = super::optional_argument_end(inner);
        let end = end.ok_or_else(|| {
            nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
        })?;
        let content = &inner[..end];
        let rest = &inner[end + 1..];
        let (leftover, ids) = self.parse_node_list(content)?;
        // leftover should be empty; if not, ignore trailing content
        let _ = leftover;
        Ok((rest, self.resolve_infix_fraction(ids)))
    }

    /// Parse digits with an optional decimal point, including `.5`.
    ///
    /// Hand-rolled byte scan replaces nom `recognize(tuple(...))` to avoid
    /// combinator overhead on the hot path.
    ///
    /// Beside U+2061 FUNCTION APPLICATION, digits parted only by white space
    /// (line endings too) are one number, as TeX ignores spaces in math:
    /// `f⁡2 3` has the argument `23` and `12 3⁡x` the name `123`, as
    /// normalization keeps the name and the argument of a function apart
    /// from their neighbours. Elsewhere normalization joins such numbers
    /// itself, after the renderer has read them as they are. A part joins
    /// while the number keeps one decimal point at most, as normalization
    /// joins numbers (`1.5 2` is `1.52`, `1.5 2.5` two numbers), and not a
    /// part with a script (`2 3^n`); a real space (`\,`, `~`, `\ `) or a
    /// brace parts them. Out of line, as it is reached from the element
    /// parser that deep nesting repeats.
    #[inline(never)]
    fn parse_number<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        if let Some(first) = self.next_in_digit_run(input) {
            let sid = self.arena.push_str(&input[..first]);
            return Ok((
                &input[first..],
                self.arena.push_node(CompactNode::Number(sid)),
            ));
        }
        let bytes = input.as_bytes();
        let (first, mut point) = number_part(bytes, 0);
        // The parts after the first that join it: their starts and ends.
        let mut parts: SmallVec<[(usize, usize); 4]> = SmallVec::new();
        let mut end = first;
        loop {
            let next = past_line_space(bytes, end);
            if next == end || !bytes.get(next).is_some_and(u8::is_ascii_digit) {
                break;
            }
            let (after, has_point) = number_part(bytes, next);
            // A script or a prime after the part is the part's alone, as
            // normalization does not join a scripted number.
            if point && has_point
                || matches!(
                    bytes.get(past_line_space(bytes, after)),
                    Some(b'^' | b'_' | b'\'')
                )
            {
                break;
            }
            parts.push((next, after));
            (end, point) = (after, point || has_point);
        }
        let applied = self.applied || applies_after(&input[end..]);
        let (end, sid) = if parts.is_empty() || !applied {
            if !self.applied && matches!(bytes.get(first), Some(b' ' | b'\t' | b'\r' | b'\n')) {
                self.note_digit_run(input, first);
            }
            (first, self.arena.push_str(&input[..first]))
        } else {
            let mut number = String::from(&input[..first]);
            for &(start, end) in &parts {
                number.push_str(&input[start..end]);
            }
            (end, self.arena.push_str(&number))
        };
        Ok((
            &input[end..],
            self.arena.push_node(CompactNode::Number(sid)),
        ))
    }

    /// After `parse_number` read the first part of `input` alone (it ends at
    /// `first`) with no U+2061 before it: note the rest of the run of parts
    /// parted only by white space, each of which is read next and would
    /// otherwise look ahead to the end of the run again. The run ends before
    /// a part with a script or a prime, where every look-ahead in it stops.
    #[inline(never)]
    fn note_digit_run(&mut self, input: &str, first: usize) {
        let bytes = input.as_bytes();
        let start = past_line_space(bytes, first);
        if start == first || !bytes.get(start).is_some_and(u8::is_ascii_digit) {
            return;
        }
        // The start of the last part, and the decimal points of the last two
        // parts with one.
        let (mut last, mut dots, mut end) = (start, [None; 2], first);
        loop {
            let next = past_line_space(bytes, end);
            if next == end || !bytes.get(next).is_some_and(u8::is_ascii_digit) {
                break;
            }
            let (after, _) = number_part(bytes, next);
            if matches!(
                bytes.get(past_line_space(bytes, after)),
                Some(b'^' | b'_' | b'\'')
            ) {
                break;
            }
            if let Some(dot) = bytes[next..after].iter().position(|&b| b == b'.') {
                dots = [dots[1], Some(next + dot)];
            }
            (last, end) = (next, after);
        }
        if end > first && self.in_open_buffer(input) {
            let address = input.as_ptr() as usize;
            self.digit_run = Some(Box::new(DigitRun {
                start: address + start,
                last: address + last,
                end: address + end,
                text_end: address + input.len(),
                second_last_dot: dots[0].map(|dot| address + dot),
                applied_after: applies_after(&input[end..]),
            }));
        }
    }

    /// The end of the number `parse_number` reads at `input` when that is in
    /// the run [`note_digit_run`](Self::note_digit_run) noted last and is
    /// read alone, found without looking ahead: what follows joins it only
    /// if U+2061 follows the run, another part follows, and two decimal
    /// points do not, which would end the number before the second.
    fn next_in_digit_run(&self, input: &str) -> Option<usize> {
        let run = self.digit_run.as_ref()?;
        let address = input.as_ptr() as usize;
        let alone = !run.applied_after
            || address >= run.last
            || run.second_last_dot.is_some_and(|dot| address < dot);
        (!self.applied
            && alone
            && (run.start..run.end).contains(&address)
            && address + input.len() == run.text_end)
            .then(|| number_part(input.as_bytes(), 0).0)
    }

    /// Parse a single letter as an identifier.
    ///
    /// Called only when byte dispatch confirmed the first byte is ASCII alphabetic,
    /// so we consume it directly.
    #[inline]
    fn parse_letter<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let c = input.as_bytes()[0] as char;
        let rest = &input[1..]; // ASCII alphabetic chars are single-byte
        let sid = self.push_char_str(c);
        Ok((rest, self.arena.push_node(CompactNode::Identifier(sid))))
    }

    /// Parse a symbol character: +, -, =, <, >, !, comma, semicolon, etc.
    ///
    /// Called only when byte dispatch already confirmed the first byte is in
    /// `is_symbol_byte`, so we consume the char directly instead of re-checking.
    #[inline]
    fn parse_symbol_char<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let c = input.as_bytes()[0] as char;
        let rest = &input[1..]; // all symbol chars are single-byte ASCII
        Ok((rest, self.push_ascii_math_symbol(c)))
    }

    /// `\mathord{\dagger}`, the LaTeX writer's ordinary dagger (LaTeX's
    /// `\dag`, which MathJax lacks), is that ordinary symbol; `group` is the
    /// argument's source.
    #[cold]
    fn ordinary_dagger(&mut self, group: &str, content: NodeId) -> Option<NodeId> {
        let CompactNode::Symbol(SymbolKind::BinaryOp, sid) = *self.arena.node(content) else {
            return None;
        };
        matches!(
            braced(group.trim()).map(str::trim),
            Some(r"\dagger" | r"\ddagger")
        )
        .then(|| {
            self.arena
                .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid))
        })
    }

    /// The class atom `\mathrel{…}` and its kin around `content`. Out of
    /// line: `dispatch_command` recurses with every `\left`, so its frame
    /// bounds how deep a debug build nests.
    #[inline(never)]
    fn class_atom(&mut self, atom_type: MathAtomType, content: NodeId) -> NodeId {
        let ungrouped = crate::ast::atoms::ungroup_brace_label(&self.arena, content);
        if atom_type == MathAtomType::Ord && ungrouped != content {
            return content;
        }
        let content = ungrouped;
        self.glyph_run_symbol(atom_type, content)
            .unwrap_or_else(|| {
                self.arena
                    .push_node(CompactNode::MathAtom { atom_type, content })
            })
    }

    /// `\mathrel{\approx\approx}`: a class atom of operator glyphs that TeX
    /// sets side by side, without space between any two, is one symbol of
    /// the atom's class, as MathML's `<mo>≈≈</mo>` is. Each glyph is a
    /// symbol, or one in braces (`\mathrel{{=}{+}}`), an ordinary atom. A
    /// run that a package names as one relation (`\colonapprox`) is not
    /// that relation, whose glyphs mathtools sets closer.
    #[cold]
    fn glyph_run_symbol(&mut self, atom_type: MathAtomType, content: NodeId) -> Option<NodeId> {
        let (kind, text) = glyph_run_text(&self.arena, atom_type, content)?;
        let sid = self.arena.push_str(&text);
        Some(self.arena.push_node(CompactNode::Symbol(kind, sid)))
    }

    fn push_ascii_math_symbol(&mut self, c: char) -> NodeId {
        let kind = classify_char(c);
        // Remap ASCII characters that have distinct math semantics.
        let ch = match c {
            '-' => '\u{2212}',  // hyphen-minus -> minus sign
            '\'' => '\u{2032}', // apostrophe -> prime
            _ => c,
        };
        let sid = self.push_char_str(ch);
        self.arena.push_node(CompactNode::Symbol(kind, sid))
    }

    // -----------------------------------------------------------------------
    // Commands (backslash-prefixed)
    // -----------------------------------------------------------------------

    fn parse_command<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        if self.command_depth >= MAX_PARSE_DEPTH {
            return Err(self.structural_limit(input));
        }
        self.command_depth += 1;
        let result = self.parse_command_inner(input);
        self.command_depth -= 1;
        result
    }

    fn parse_command_inner<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // Skip the backslash (caller guarantees input starts with '\')
        let after_backslash = &input[1..];
        // Special single-character commands
        if let Ok((rest, id)) = self.parse_special_command(after_backslash) {
            return Ok((rest, id));
        }
        let name_len = super::control_word_len(after_backslash);
        if name_len == 0 {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Alpha,
            )));
        }
        let name = &after_backslash[..name_len];
        let rest = &after_backslash[name_len..];
        self.dispatch_command(rest, name)
    }

    fn parse_special_command<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let c = input.chars().next().ok_or_else(|| {
            nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
        })?;
        let rest = &input[c.len_utf8()..];
        let node = match c {
            '{' => {
                let sid = self.arena.push_str("{");
                CompactNode::Symbol(SymbolKind::Open, sid)
            },
            '}' => {
                let sid = self.arena.push_str("}");
                CompactNode::Symbol(SymbolKind::Close, sid)
            },
            '|' => {
                let sid = self.arena.push_str("\u{2016}");
                CompactNode::Symbol(SymbolKind::Fence, sid)
            },
            ',' => CompactNode::Space(Rational::new(3, 18)),
            ';' => CompactNode::Space(Rational::new(5, 18)),
            ':' | '>' => CompactNode::Space(Rational::new(4, 18)),
            '!' => CompactNode::Space(Rational::new(-3, 18)),
            '\\' => {
                // Consume optional [dimension] after \\ (e.g. \\[1ex])
                let rest = if rest.starts_with('[') {
                    if let Some(end) = rest.find(']') {
                        &rest[end + 1..]
                    } else {
                        rest
                    }
                } else {
                    rest
                };
                if self.sideset_depth > 0 {
                    return Ok((rest, self.sideset_line_break(&input[..1])));
                }
                return Ok((rest, self.arena.push_node(CompactNode::Newline)));
            },
            ' ' => CompactNode::Space(Rational::new(1, 4)),
            '$' => {
                let sid = self.arena.push_str("$");
                CompactNode::Symbol(SymbolKind::Ordinary, sid)
            },
            '#' => {
                let sid = self.arena.push_str("#");
                CompactNode::Symbol(SymbolKind::Ordinary, sid)
            },
            '%' => {
                let sid = self.arena.push_str("%");
                CompactNode::Symbol(SymbolKind::Ordinary, sid)
            },
            '&' => {
                let sid = self.arena.push_str("&");
                CompactNode::Symbol(SymbolKind::Ordinary, sid)
            },
            // KaTeX (like LaTeX's `\_`) reads `\_` in math as an ordinary
            // underscore glyph.
            '_' => {
                let sid = self.arena.push_str("_");
                CompactNode::Symbol(SymbolKind::Ordinary, sid)
            },
            // LaTeX's text accents, which KaTeX also reads in math mode (with
            // a strict-mode warning) as the matching math accent: `\^{x}` is
            // `\hat{x}`, `\~{x}` is `\tilde{x}`.
            '\'' | '`' | '^' | '~' | '"' | '=' | '.' => {
                let mark = text_accent::accent_mark(&input[..1]).unwrap_or('\u{0302}');
                return self.parse_accent(rest, mark, AccentPosition::Above);
            },
            _ => {
                return Err(nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::Char,
                )));
            },
        };
        Ok((rest, self.arena.push_node(node)))
    }

    fn dispatch_command<'a>(&mut self, input: &'a str, name: &str) -> IResult<&'a str, NodeId> {
        // User-declared paired delimiters (`\DeclarePairedDelimiter`).
        if let Some((open, close)) = self.paired_delims.get(name).cloned() {
            return self.parse_paired_delim(input, &open, &close);
        }
        // Leaf commands that produce a node without consuming additional input.
        if let Some(id) = self.try_leaf_command(name) {
            return Ok((input, id));
        }
        if let Some(style) = super::text_style(name) {
            return self.parse_text(input, style);
        }
        match name {
            // --- mathtools / physics paired delimiters (auto-scaling) ---
            // Each accepts an optional `*` (auto-size; a no-op here since the
            // engine always auto-sizes) before the single argument.
            "abs" => self.parse_paired_delim(input, "|", "|"),
            "norm" => self.parse_paired_delim(input, "\u{2016}", "\u{2016}"),
            "ceil" => self.parse_paired_delim(input, "\u{2308}", "\u{2309}"),
            "floor" => self.parse_paired_delim(input, "\u{230A}", "\u{230B}"),
            // `\DeclarePairedDelimiter\cmd{open}{close}` — register a delimiter.
            "DeclarePairedDelimiter" => self.parse_declare_paired_delim(input),
            // `plim` is a fixed, argument-free builtin. Keep the ordinary
            // spelling on the parser's zero-copy path. Any definition or
            // expansion trigger still reaches the package macro table through
            // `preprocess_cow` before dispatch.
            "plim" => self.parse_plim(input),
            // --- Fractions ---
            "frac" => self.parse_frac(input, FractionKind::Normal, name),
            "dfrac" => self.parse_frac(input, FractionKind::Display, name),
            "cfrac" => self.parse_frac(input, FractionKind::Continued, name),
            "tfrac" => self.parse_frac(input, FractionKind::Inline, name),
            "binom" => self.parse_binom(input),

            // --- Roots ---
            "sqrt" => self.parse_sqrt(input),

            // --- Accents (above) ---
            "hat" => self.parse_accent(input, '\u{0302}', AccentPosition::Above),
            "widehat" => self.parse_accent_wide(input, '\u{0302}', AccentPosition::Above, true),
            "bar" => self.parse_accent(input, '\u{0304}', AccentPosition::Above),
            // Unicode-math's fixed overbar and combining hook accents have
            // direct generic AST representations. The wide variant is a
            // separate command in that table and remains intentionally
            // distinct from this fixed accent.
            "overbar" => self.parse_accent(input, '\u{0305}', AccentPosition::Above),
            "ovhook" => self.parse_accent(input, '\u{0309}', AccentPosition::Above),
            "overline" => self.parse_overunder(input, true),
            "underline" | "underbar" => self.parse_overunder(input, false),
            "vec" => self.parse_accent(input, '\u{20D7}', AccentPosition::Above),
            "dot" => self.parse_accent(input, '\u{0307}', AccentPosition::Above),
            "ddot" => self.parse_accent(input, '\u{0308}', AccentPosition::Above),
            "dddot" => self.parse_accent(input, '\u{20DB}', AccentPosition::Above),
            "ddddot" => self.parse_accent(input, '\u{20DC}', AccentPosition::Above),
            "tilde" => self.parse_accent(input, '\u{0303}', AccentPosition::Above),
            "widetilde" => self.parse_accent_wide(input, '\u{0303}', AccentPosition::Above, true),
            "breve" => self.parse_accent(input, '\u{0306}', AccentPosition::Above),
            "check" => self.parse_accent(input, '\u{030C}', AccentPosition::Above),
            "widecheck" => self.parse_accent_wide(input, '\u{030C}', AccentPosition::Above, true),
            "acute" => self.parse_accent(input, '\u{0301}', AccentPosition::Above),
            "grave" => self.parse_accent(input, '\u{0300}', AccentPosition::Above),
            "mathring" => self.parse_accent(input, '\u{030A}', AccentPosition::Above),

            // --- Stretchy accents (arrows above) ---
            "overrightarrow" => self.parse_accent(input, '\u{2192}', AccentPosition::Above),
            "overleftarrow" => self.parse_accent(input, '\u{2190}', AccentPosition::Above),
            "overleftrightarrow" => self.parse_accent(input, '\u{2194}', AccentPosition::Above),
            "overrightharpoon" | "overset{\\rightharpoonup}" => {
                self.parse_accent(input, '\u{21C0}', AccentPosition::Above)
            },
            "overleftharpoon" => self.parse_accent(input, '\u{21BC}', AccentPosition::Above),
            "Overrightarrow" => self.parse_accent(input, '\u{21D2}', AccentPosition::Above),

            // --- Under accents (arrows below) ---
            "underrightarrow" => self.parse_accent(input, '\u{2192}', AccentPosition::Below),
            "underleftarrow" => self.parse_accent(input, '\u{2190}', AccentPosition::Below),
            "underleftrightarrow" => self.parse_accent(input, '\u{2194}', AccentPosition::Below),
            "utilde" => self.parse_accent(input, '\u{0330}', AccentPosition::Below),

            // --- Over/under group arcs and line segments ---
            "overgroup" => self.parse_accent(input, '\u{23DC}', AccentPosition::Above),
            "undergroup" => self.parse_accent(input, '\u{23DD}', AccentPosition::Below),
            "overlinesegment" => self.parse_accent(input, '\u{23B4}', AccentPosition::Above),
            "underlinesegment" => self.parse_accent(input, '\u{23B5}', AccentPosition::Below),

            // --- Overbrace / underbrace / overbracket / underbracket ---
            "overbrace" => self.parse_overbrace(input),
            "underbrace" => self.parse_underbrace(input),
            "overbracket" => self.parse_overbracket(input),
            "underbracket" => self.parse_underbracket(input),

            // --- Delimiters ---
            "left" => self.parse_left_right(input),

            // --- Text and font ---
            "mathrm" | "mathbf" | "mathit" | "mathtt" | "mathsf" | "mathbb" | "mathcal"
            | "mathscr" | "mathfrak" | "boldsymbol" | "bm" | "mathnormal" | "mathup"
            | "mathsfup" | "mathsfit" | "mathbfup" | "mathbfit" | "mathbfcal" | "mathbffrak"
            | "mathbfscr" | "mathbfsfit" | "mathbfsfup" => self.parse_math_font(input, name),

            // --- Decorators ---
            "phantom" | "vphantom" | "hphantom" => self.parse_phantom_command(input, name),
            "mathstrut" => self.parse_mathstrut(input),
            // \ensuremath{content} — transparent wrapper; content already in math mode
            "ensuremath" => self.parse_required_group(input),

            // These packages translate their arguments to ordinary LaTeX.
            "ce" | "pu" | "dv" | "pdv" | "fdv" | "num" | "si" | "SI" | "qty" | "unit" | "ang"
            | "numrange" | "SIrange" | "qtyrange" | "numlist" | "SIlist" | "qtylist"
            | "sisetup" => self.parse_package_translation(input, name),
            // Mathtools' explicit prescript syntax is
            // `\prescript{pre-sup}{pre-sub}{base}`.
            "prescript" => self.parse_prescript(input),
            "smash" => self.parse_smash(input),
            "tag" => self.parse_tag(input),
            "boxed" => self.parse_boxed(input),
            "fbox" => self.parse_fbox(input),
            "reflectbox" | "mathreflectbox" => self.parse_reflect(input, name == "reflectbox"),
            "cancel" => self.parse_cancel(input, StrokeKind::Forward),
            "bcancel" => self.parse_cancel(input, StrokeKind::Backward),
            "xcancel" => self.parse_cancel(input, StrokeKind::Cross),

            // --- Environments ---
            "begin" => self.parse_environment(input),

            // --- xypic: \xymatrix{...} diagram (arrow-glyph approximation) ---
            "xymatrix" => self.parse_xymatrix_cmd(input),

            // --- bussproofs: bare proof ended by \DisplayProof (best-effort) ---
            "AxiomC" | "AXC" => self.parse_bussproofs_inline(input, name),

            // --- Overset / Underset ---
            "overset" | "underset" | "stackrel" => self.parse_stack(input, name),
            "sideset" => self.parse_sideset(input),

            // --- Operatorname ---
            "operatorname" => self.parse_operatorname(input),

            // --- Additional binomials ---
            "dbinom" => self.parse_styled_binom(input, 0),
            "tbinom" => self.parse_styled_binom(input, 1),

            // --- Math atom type wrappers ---
            "@binrel" => self.parse_binrel(input),
            // Unexpanded internal commands have no math-glyph fallback.
            _ if name.starts_with('@') => Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Tag,
            ))),
            "mathop" | "mathrel" | "mathbin" | "mathord" | "mathpunct" | "mathopen"
            | "mathclose" | "mathinner" => self.parse_class_command(input, name),

            // `\char` is a math-mode primitive used by the LaTeX writer for
            // literal ASCII glyphs whose source characters have active TeX
            // meanings (`~`, `^`, `'`, ...).  The writer uses the backtick
            // form (`\char`\~`) so the following sibling cannot be consumed
            // as part of a hexadecimal character number.  Keep the result an
            // ordinary symbol: unlike `\mathord`, this preserves the public
            // AST shape when a direct ordinary symbol is written and read
            // back.
            "char" => self.parse_char(input),

            // --- Negation ---
            "not" => self.parse_not(input),

            // --- Infix fraction operators (placeholders; see `infix`) ---
            "over" | "atop" | "choose" | "brace" | "brack" | "above" => {
                self.parse_infix_command(input, name)
            },

            // --- Mod operators ---
            "pmod" | "pod" => self.parse_pmod(input, name),
            "mod" => self.parse_mod(input),

            // --- Kern/space dimension commands ---
            "kern" | "mkern" | "hskip" | "mskip" => self.parse_kern(input, name),
            "hspace" => self.parse_hspace(input),
            "mspace" => self.parse_hspace(input),

            // --- Rule (consume arguments, emit empty) ---
            "rule" => self.parse_rule(input),

            // --- Extensible arrows ---
            "xleftarrow" => self.parse_extensible_arrow(input, '\u{2190}'),
            "xrightarrow" => self.parse_extensible_arrow(input, '\u{2192}'),
            "xLeftarrow" => self.parse_extensible_arrow(input, '\u{21D0}'),
            "xRightarrow" => self.parse_extensible_arrow(input, '\u{21D2}'),
            "xleftrightarrow" => self.parse_extensible_arrow(input, '\u{2194}'),
            "xLeftrightarrow" => self.parse_extensible_arrow(input, '\u{21D4}'),
            "xhookleftarrow" => self.parse_extensible_arrow(input, '\u{21A9}'),
            "xhookrightarrow" => self.parse_extensible_arrow(input, '\u{21AA}'),
            "xmapsto" => self.parse_extensible_arrow(input, '\u{21A6}'),
            "xrightleftharpoons" => self.parse_extensible_arrow(input, '\u{21CC}'),
            "xleftrightharpoons" => self.parse_extensible_arrow(input, '\u{21CB}'),
            "xtwoheadrightarrow" => self.parse_extensible_arrow(input, '\u{21A0}'),
            "xtwoheadleftarrow" => self.parse_extensible_arrow(input, '\u{219E}'),
            "xtofrom" => self.parse_extensible_arrow(input, '\u{21C4}'),
            "xleftharpoondown" => self.parse_extensible_arrow(input, '\u{21BD}'),
            "xleftharpoonup" => self.parse_extensible_arrow(input, '\u{21BC}'),
            "xrightharpoondown" => self.parse_extensible_arrow(input, '\u{21C1}'),
            "xrightharpoonup" => self.parse_extensible_arrow(input, '\u{21C0}'),
            "xlongequal" => self.parse_extensible_arrow(input, '='),
            // extpfeil: the true long double rightarrow ⟹ (U+27F9), distinct
            // from the standard double arrow ⇒ (U+21D2) of `\xRightarrow`.
            "xLongrightarrow" => self.parse_extensible_arrow(input, '\u{27F9}'),

            // --- Substack ---
            "substack" => self.parse_substack(input),

            // --- Plain TeX's tables, roots, stacks and boxes ---
            "matrix" | "pmatrix" | "array" | "cases" | "displaylines" | "eqalign" => {
                self.parse_plain_table(input, name)
            },
            "root" => self.parse_plain_root(input),
            "buildrel" => self.parse_buildrel(input),
            "raise" | "lower" => self.parse_raise(input, name),
            "smallint" => self.parse_smallint(input),
            "dotsx" => Ok((input, self.parse_definition(r"\ldots\,"))),
            // 0.7 and 0.3 of LaTeX's `\baselineskip` at 10pt, which is 12pt.
            "strut" => Ok((input, self.parse_definition(r"\rule[-3.6pt]{0pt}{12pt}"))),
            "leftroot" | "uproot" => self.parse_move_root(input, name),
            "framebox" => self.parse_fbox(plain::skip_box_options(input)),
            "makebox" => self.parse_hbox_argument(plain::skip_box_options(input)),

            // --- Sized delimiters ---
            "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl"
            | "biggr" | "Biggl" | "Biggr" | "bigm" | "Bigm" | "biggm" | "Biggm" => {
                self.parse_big_delim(input, name)
            },

            // --- \middle delimiter (outside \left..\right context) ---
            "middle" => self.parse_bare_middle(input),

            // --- Color (consume color arg, return content) ---
            "color" => self.parse_color_discard(input),
            "textcolor" => self.parse_textcolor(input),
            "definecolor" | "providecolor" => self.parse_definecolor(input),
            "colorlet" => self.parse_colorlet(input),
            // `\rowcolors{start}{odd}{even}` — alternating-row coloring for the
            // next array/tabular (xcolor `[table]`).
            "rowcolors" | "rowcolors*" => self.parse_rowcolors(input),
            // `\arrayrulecolor{c}` at top level — accepted and ignored (rule
            // colors are not representable on the Array node).
            "arrayrulecolor" => self.parse_arrayrulecolor(input),
            // `\empheqset{...}` — global empheq option setup; accepted/ignored.
            "empheqset" => self.parse_empheqset(input),

            // --- Colored boxes (consume color, return content) ---
            "colorbox" => self.parse_colorbox(input),
            "fcolorbox" => self.parse_fcolorbox(input),

            // --- Color shorthand commands ---
            name if color_shorthand(name).is_some() => {
                self.parse_color_shorthand(input, color_shorthand(name).unwrap_or(name))
            },

            // --- Generalized fraction ---
            "genfrac" => self.parse_genfrac(input),

            // --- Strikethrough / sout ---
            "sout" => self.parse_cancel(input, StrokeKind::Horizontal),

            // --- Poor man's bold: bold-italic for math letters (amsbsy) ---
            "pmb" => self.parse_math_font(input, "pmb"),

            // --- Raisebox (consume dimension, return content) ---
            "raisebox" => self.parse_raisebox(input),

            // --- Centernot (negation overlay) ---
            "centernot" => self.parse_centernot(input),

            // --- Hyperlinks and URLs (render visible text only) ---
            "href" => self.parse_href(input),
            "url" => self.parse_url(input),

            // --- HTML attributes (transparent wrappers) ---
            "htmlId" | "htmlClass" | "htmlData" | "htmlStyle" => {
                self.parse_html_attribute(input, name)
            },

            // --- DeclareMathOperator (consume and discard) ---
            "DeclareMathOperator"
            | "newcommand"
            | "renewcommand"
            | "providecommand"
            | "newenvironment"
            | "renewenvironment" => self.parse_declaration(input),

            // --- Includegraphics (consume and skip) ---
            "includegraphics" => self.parse_includegraphics(input),

            // --- Logo text commands ---
            "TeX" => self.parse_tex_logo(input),
            "LaTeX" => self.parse_latex_logo(input),
            "KaTeX" => self.parse_katex_logo(input),

            // --- Idotsint (integral with dots) ---
            "idotsint" => self.parse_idotsint(input),

            // --- Verb (verbatim text) ---
            "verb" | "verb*" => self.parse_verb(input),

            // --- Overlap commands (emit content, ignore overlap positioning) ---
            "mathllap" | "mathrlap" | "mathclap" | "llap" | "rlap" | "clap" => {
                self.parse_required_group(input)
            },

            // --- Vcenter (vertical centering — just emit content) ---
            "vcenter" => self.parse_required_group(input),

            // --- Old-style font switches (TeX declarations) ---
            "rm" | "it" | "mit" | "bf" | "sf" | "tt" | "cal" => {
                self.parse_old_font_switch(input, name)
            },

            "overwithdelims" | "atopwithdelims" | "abovewithdelims" => {
                self.parse_infix_command(input, name)
            },

            // --- Table directives (when encountered outside table context) ---
            "hline" | "hdashline" => Ok((
                input,
                self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
            )),
            "cline" => self.parse_bare_cline(input),

            // --- Label (consume and discard) ---
            "label" => self.parse_label(input),
            "ref" | "eqref" => self.parse_reference(input, name),

            // --- Mathchoice: store all 4 branches for style-dependent selection ---
            "mathchoice" => self.parse_style_choice(input),

            // --- Bare integral operators: limits above and below in display ---
            "intop" | "ointop" => self.parse_bare_integral(input, name),

            // --- Reaction arrows (extensible) ---
            "xrightleftarrows" => self.parse_extensible_arrow(input, '\u{21C4}'),
            "xrightequilibrium" => self.parse_extensible_arrow(input, '\u{21CC}'),
            "xleftequilibrium" => self.parse_extensible_arrow(input, '\u{21CB}'),

            // --- Actuarial angle notation ---
            "angl" | "angln" => self.parse_angl(input, name),

            // --- Phase angle ---
            "phase" => self.parse_phase(input),

            // --- Braket/Set (physics notation) ---
            // The fixed lower-case form is cheap to build directly. The
            // dynamic forms need the braket.sty token-level bar helper, so
            // their arguments are rewritten into ordinary LaTeX and parsed
            // by the normal fence and text machinery below.
            "braket" => self.parse_fixed_braket(input),
            "Braket" => self.parse_braket_macro(input, braket::BRAKET),
            "Set" => self.parse_braket_macro(input, braket::SET),
            "set" => self.parse_braket_macro(input, braket::FIXED_SET),

            // --- \cr (row separator used outside table context) ---
            "cr" if self.sideset_depth > 0 => Ok((input, self.sideset_line_break(name))),
            "cr" => Ok((input, self.arena.push_node(CompactNode::Newline))),

            // --- Catch-all: symbols, n-ary, operators, Greek letters ---
            //
            // Single PHF lookup via `lookup_command` covers n-ary operators
            // (which appear as LargeOp kind) and all other symbols/Greek letters.
            // Named operators (sin, cos, etc.) are not in that map, so we fall
            // through to `is_operator_command` only when the first lookup misses.
            _ => {
                let (rest, id) = self.parse_command_symbol(input, name)?;
                Ok((rest, self.bold_capital(id)))
            },
        }
    }

    /// In `\boldsymbol`, a Greek capital is bold and upright, as TeX's
    /// capitals are. Other letters are bold italic.
    fn bold_capital(&mut self, id: NodeId) -> NodeId {
        if self.boldsymbol
            && let CompactNode::Identifier(sid) = *self.arena.node(id)
            && is_lone_greek_capital(self.arena.str_val(sid))
        {
            let span = self.arena.push_children_deferred(&[id]);
            return self
                .arena
                .push_node(CompactNode::Styled(TextStyle::Bold, span));
        }
        id
    }

    /// Whether `id` is a letter that [`Self::bold_capital`] styled.
    fn is_bold_capital(&self, id: NodeId) -> bool {
        matches!(*self.arena.node(id), CompactNode::Styled(TextStyle::Bold, span)
            if matches!(*self.arena.children(span), [only]
                if matches!(*self.arena.node(only), CompactNode::Identifier(sid)
                    if is_lone_greek_capital(self.arena.str_val(sid)))))
    }

    /// `\delimiter` and a code this reader knows (see [`delimiter_code`])
    /// as a math character: TeX sets its small variant with the code's class.
    #[cold]
    fn delimiter_symbol<'a>(&mut self, input: &'a str, name: &str) -> Option<(&'a str, NodeId)> {
        // A single-token argument is `\delimiter` alone.
        if self.single_token == Some(name.as_ptr() as usize) {
            return None;
        }
        let (code, rest) = tex_number(input)?;
        let ch = match delimiter_code(code)? {
            // The null code is character 0 of family 0 in math: `\Gamma`.
            None => {
                let sid = self.push_char_str('\u{0393}');
                return Some((rest, self.arena.push_node(CompactNode::Identifier(sid))));
            },
            // The small variants of the extensible pieces.
            Some(ARROWVERT) => '|',
            Some(ARROWVERT_DOUBLE) => '\u{2016}',
            Some(ch) => ch,
        };
        let kind = match code >> 24 & 7 {
            2 => SymbolKind::BinaryOp,
            3 => SymbolKind::Relation,
            4 => SymbolKind::Open,
            5 => SymbolKind::Close,
            6 => SymbolKind::Punctuation,
            _ => SymbolKind::Ordinary,
        };
        let sid = self.push_char_str(ch);
        Some((rest, self.arena.push_node(CompactNode::Symbol(kind, sid))))
    }

    /// A control word no table, package or macro defines, or one that is
    /// only read in another context. Keep it as the command it is (shown
    /// like KaTeX's undefined-command error) rather than as identifier
    /// letters that merge with what follows, and report it once per name.
    /// The brace groups directly after it are kept with it as possible
    /// arguments, since its arity is unknown, unless the command is itself a
    /// single-token argument (`\frac\foo{a}{b}`): then it takes none, and no
    /// group is parsed only to be thrown away.
    #[cold]
    #[inline(never)]
    fn undefined_command<'a>(
        &mut self,
        mut input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        let mut spelling = String::with_capacity(name.len() + 1);
        spelling.push('\\');
        spelling.push_str(name);
        let single_token = self.single_token == Some(name.as_ptr() as usize);
        match self.classify_undefined(name, &spelling) {
            // A macro the preprocessor expands (`\erf`) reaches this point
            // only inside text it did not preprocess, such as a rewritten
            // `\ce` argument. Written back as itself it would expand on the
            // next read, so it keeps its historical identifier spelling.
            UndefinedKind::Unexpanded => {
                let sid = self.arena.push_str(name);
                return Ok((input, self.arena.push_node(CompactNode::Identifier(sid))));
            },
            // A dangerous primitive is kept like any undefined command;
            // every writer spells it as inert text (see `ast::undefined`).
            UndefinedKind::Undefined | UndefinedKind::Misplaced | UndefinedKind::Dangerous => {},
        }
        let mut groups: SmallVec<[NodeId; 4]> = SmallVec::new();
        loop {
            let (rest, _) = ws(input)?;
            if single_token || !rest.starts_with('{') {
                break;
            }
            let (rest, group) = self.parse_braced_group(rest)?;
            let group = if matches!(*self.arena.node(group), CompactNode::Row(_)) {
                group
            } else {
                let span = self.arena.push_children_deferred(&[group]);
                self.arena.push_node(CompactNode::Row(span))
            };
            groups.push(group);
            input = rest;
        }
        let arguments = self.arena.push_children_deferred(&groups);
        let name = self.arena.push_str(&spelling);
        Ok((
            input,
            self.arena
                .push_node(CompactNode::UndefinedCommand { name, arguments }),
        ))
    }

    /// How the fallback treats `name`. Reports `name` the first time it is
    /// met.
    fn classify_undefined(&mut self, name: &str, spelling: &str) -> UndefinedKind {
        /// Distinct names reported before one summary takes their place.
        const REPORTED_NAMES: usize = 100;
        /// Longest name spelled out in a message, in bytes.
        const SPELLED_NAME: usize = 64;
        let (seen, unreported) = &mut **self.undefined_commands.get_or_insert_with(Box::default);
        if let Some(&kind) = seen.get(name) {
            return kind;
        }
        let kind = UndefinedKind::of(spelling);
        seen.insert(name.to_owned(), kind);
        if seen.len() > REPORTED_NAMES {
            *unreported += 1;
            return kind;
        }
        let shown = if spelling.len() > SPELLED_NAME {
            // Control words are ASCII, so any byte is a char boundary.
            format!("{}…", &spelling[..SPELLED_NAME])
        } else {
            spelling.to_owned()
        };
        let message = match kind {
            UndefinedKind::Dangerous => {
                format!("control sequence {shown} is not allowed and was kept as text")
            },
            UndefinedKind::Unexpanded => format!("control sequence {shown} is not expanded here"),
            UndefinedKind::Misplaced => format!("misplaced control sequence {shown}"),
            UndefinedKind::Undefined => format!("undefined control sequence {shown}"),
        };
        let span = self.source_span_of_command(name);
        let diagnostic_index = self.diagnostics.len();
        self.diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Warning,
            message,
            span,
        });
        self.diagnostic_codes
            .push((diagnostic_index, DiagnosticCode::UndefinedCommand));
        kind
    }

    /// The span of `\name` in the caller's input, when `name` is a slice of
    /// that input. A name read from preprocessed text is located by
    /// `locate_undefined_commands` instead.
    fn source_span_of_command(&self, name: &str) -> Option<Span> {
        let span = self.source_span_of(name)?;
        Some(Span::new(span.start.checked_sub(1)?, span.end))
    }

    /// Diagnostics owed at the end of a parse: the summaries of unreported
    /// undefined commands and split script numbers.
    #[inline]
    fn finish_reports(&mut self) {
        if self.undefined_commands.is_some() {
            self.summarize_undefined_commands();
        }
        if self.split_numbers.is_some() {
            self.summarize_split_numbers();
        }
        if let Some(reports) = &self.double_scripts
            && reports.1 > 0
        {
            let more = reports.1;
            self.warn_with_code(
                format!("{more} more double scripts not listed"),
                DiagnosticCode::ReaderRecovery,
            );
        }
        if self.siunitx_reports.1 > 0 {
            self.warn_with_code(
                format!(
                    "{} more siunitx unit errors not listed",
                    self.siunitx_reports.1
                ),
                DiagnosticCode::ReaderInterpretation,
            );
        }
    }

    #[cold]
    fn summarize_undefined_commands(&mut self) {
        if let Some(reports) = &self.undefined_commands
            && reports.1 > 0
        {
            self.warn_with_code(
                format!("{} more undefined control sequences not listed", reports.1),
                DiagnosticCode::UndefinedCommand,
            );
        }
    }

    fn parse_plim<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let name = self.arena.push_str("plim");
        Ok((
            input,
            self.arena.push_node(CompactNode::Operator {
                name,
                limits: LimitStyle::AboveBelow,
            }),
        ))
    }

    /// Handle commands that produce a single node without consuming further input.
    fn try_leaf_command(&mut self, name: &str) -> Option<NodeId> {
        let mut space = |num, den| {
            Some(
                self.arena
                    .push_node(CompactNode::Space(Rational::new(num, den))),
            )
        };
        match name {
            // Spacing
            "quad" => space(1, 1),
            "qquad" => space(2, 1),
            "enspace" | "enskip" => space(1, 2),
            "thinspace" => space(3, 18),
            "medspace" => space(4, 18),
            "thickspace" => space(5, 18),
            "negthinspace" => space(-3, 18),
            "negmedspace" => space(-4, 18),
            "negthickspace" => space(-5, 18),
            // Style commands — emit StyleSwitch nodes that the layout engine uses
            // to change the math style for subsequent siblings in the same row.
            "displaystyle" => Some(self.arena.push_node(CompactNode::StyleSwitch(0))),
            "textstyle" => Some(self.arena.push_node(CompactNode::StyleSwitch(1))),
            "scriptstyle" => Some(self.arena.push_node(CompactNode::StyleSwitch(2))),
            "scriptscriptstyle" => Some(self.arena.push_node(CompactNode::StyleSwitch(3))),
            // Explicit line break.
            "newline" if self.sideset_depth > 0 => Some(self.sideset_line_break(name)),
            "newline" => Some(self.arena.push_node(CompactNode::Newline)),
            // TeX's `\relax` terminates scanners and contributes no glyph or
            // spacing.  Keep it as an empty row so scripts can recognize an
            // empty argument without turning the command name into letters.
            // A `\noexpand` left over after macro expansion has already done
            // its job (suppressing expansion), so it is equally inert here.
            "relax" | "noexpand" => Some(self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY))),
            // Line-break hints and equation tags are layout no-ops in this
            // renderer, and a placement control that follows no operator has
            // nothing to place.
            "nonumber" | "notag" => {
                self.warn_dropped_equation_metadata(name);
                Some(self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)))
            },
            "hfil" | "hfill" | "hfilll" => {
                self.warn_with_code(
                    format!("\\{name} was dropped; a formula has no space to fill"),
                    DiagnosticCode::ReaderInterpretation,
                );
                Some(self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)))
            },
            "nobreak" | "allowbreak" | "goodbreak" | "badbreak" | "limits" | "nolimits"
            | "displaylimits" => Some(self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY))),
            // Font sizing commands — emit SizeScale nodes for the layout engine
            // MathJax's `\HUGE` and the like have the nearest size there is.
            "Huge" | "HUGE" => Some(self.arena.push_node(CompactNode::SizeScale(9))),
            "huge" => Some(self.arena.push_node(CompactNode::SizeScale(8))),
            "LARGE" => Some(self.arena.push_node(CompactNode::SizeScale(7))),
            "Large" => Some(self.arena.push_node(CompactNode::SizeScale(6))),
            "large" => Some(self.arena.push_node(CompactNode::SizeScale(5))),
            "normalsize" => Some(self.arena.push_node(CompactNode::SizeScale(4))),
            "small" => Some(self.arena.push_node(CompactNode::SizeScale(3))),
            "footnotesize" | "Small" => Some(self.arena.push_node(CompactNode::SizeScale(2))),
            "scriptsize" | "SMALL" => Some(self.arena.push_node(CompactNode::SizeScale(1))),
            "tiny" | "Tiny" | "sixptsize" => Some(self.arena.push_node(CompactNode::SizeScale(0))),
            // Mod operator
            "bmod" => {
                let content = self.mod_operator();
                Some(self.arena.push_node(CompactNode::MathAtom {
                    atom_type: MathAtomType::Bin,
                    content,
                }))
            },
            _ => None,
        }
    }

    // -----------------------------------------------------------------------
    // Command sub-parsers
    // -----------------------------------------------------------------------

    fn parse_required_group<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        if input.starts_with('{') {
            self.parse_braced_group(input)
        } else {
            // LaTeX allows single unbraced tokens as arguments:
            // \frac12 → \frac{1}{2}, \vec x → \vec{x}
            if legacy_font_declaration(input).is_some() {
                return Err(nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::Tag,
                )));
            }
            self.parse_single_token(input)
        }
    }

    fn parse_reflect<'a>(&mut self, input: &'a str, text_mode: bool) -> IResult<&'a str, NodeId> {
        let (rest, content) = if text_mode {
            self.parse_hbox_argument(input)?
        } else {
            self.parse_required_group(input)?
        };
        Ok((
            rest,
            self.arena
                .push_node(CompactNode::Reflect { content, text_mode }),
        ))
    }

    fn parse_reference<'a>(&mut self, input: &'a str, name: &str) -> IResult<&'a str, NodeId> {
        let source = input;
        let (input, _) = match crate::latex::capture_braced(input) {
            Some((rest, _literal_label)) => (rest, ()),
            None => {
                if !self.lenient
                    && self.recovery_context == RecoveryContext::UserSource
                    && self.abort.is_none()
                {
                    self.abort = Some(Error::LatexParse {
                        message: format!("\\{name} expected a braced reference-label argument"),
                        span: self.source_span_of(source),
                    });
                }
                return Err(nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::Tag,
                )));
            },
        };
        self.warn_with_code(
            format!("\\{name} cross-reference was dropped; equation labels are not represented"),
            DiagnosticCode::ReaderInterpretation,
        );
        Ok((
            input,
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
        ))
    }

    fn parse_prescript<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let source = input;
        let (input, pre_sup) = match self.parse_required_group(input) {
            Ok(parsed) => parsed,
            Err(error) => {
                if !self.lenient
                    && self.recovery_context == RecoveryContext::UserSource
                    && self.abort.is_none()
                {
                    self.abort = Some(Error::LatexParse {
                        message: "\\prescript expected a pre-superscript argument".into(),
                        span: self.source_span_of(source),
                    });
                }
                return Err(error);
            },
        };
        let source = input;
        let (input, pre_sub) = match self.parse_required_group(input) {
            Ok(parsed) => parsed,
            Err(error) => {
                if !self.lenient
                    && self.recovery_context == RecoveryContext::UserSource
                    && self.abort.is_none()
                {
                    self.abort = Some(Error::LatexParse {
                        message: "\\prescript expected a pre-subscript argument".into(),
                        span: self.source_span_of(source),
                    });
                }
                return Err(error);
            },
        };
        let source = input;
        let (input, base) = match self.parse_required_group(input) {
            Ok(parsed) => parsed,
            Err(error) => {
                if !self.lenient
                    && self.recovery_context == RecoveryContext::UserSource
                    && self.abort.is_none()
                {
                    self.abort = Some(Error::LatexParse {
                        message: "\\prescript expected a base argument".into(),
                        span: self.source_span_of(source),
                    });
                }
                return Err(error);
            },
        };
        Ok((
            input,
            self.arena.push_node(CompactNode::PreScripts {
                base,
                pre_sub,
                pre_sup,
            }),
        ))
    }

    /// Parse a single unbraced TeX token: one letter, one digit, one symbol, or a command.
    fn parse_single_token<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        match input.as_bytes().first() {
            Some(b'\\') => {
                // TeX reads a command argument as one unexpanded token: an
                // undefined command here takes no groups, which are the
                // enclosing command's (see `undefined_command`).
                let name = input.as_ptr() as usize + 1;
                let outer = self.single_token.replace(name);
                let parsed = self.parse_command(input);
                self.single_token = outer;
                let (rest, id) = parsed?;
                let id = self.scope_lone_size(id);
                // An infix fraction command (`\sqrt\over`) divides no list.
                self.stray_infix_marker(rest, id)
            },
            Some(&b) if b.is_ascii_alphabetic() => {
                let sid = self.arena.push_str(&input[..1]);
                Ok((
                    &input[1..],
                    self.arena.push_node(CompactNode::Identifier(sid)),
                ))
            },
            Some(&b) if b.is_ascii_digit() => {
                let sid = self.arena.push_str(&input[..1]);
                Ok((&input[1..], self.arena.push_node(CompactNode::Number(sid))))
            },
            // Ordinary in a function name (see `parse_atom`).
            Some(b'-' | b'*' | b'\'') if self.in_operator_name => self.parse_atom(input),
            Some(&b) if is_symbol_byte(b) => self.parse_symbol_char(input),
            // `~` (a non-breaking space) is one token too: `\frac~x`.
            Some(&b) if !b.is_ascii() || b == b'~' => self.parse_atom(input),
            _ => Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Alt,
            ))),
        }
    }

    /// Apply the first argument's binary/relation/ordinary class to the second
    /// argument. Like KaTeX, inspect the first atom of the outer argument group.
    fn parse_binrel<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let grouped_first = input
            .strip_prefix('{')
            .is_some_and(|body| body[skip_ws_bytes(body.as_bytes())..].starts_with('{'));
        let (rest, sample) = self.parse_required_group(input)?;
        let first = match *self.arena.node(sample) {
            CompactNode::Row(span) => self.arena.children(span).first().copied(),
            _ => Some(sample),
        };
        let atom_type = match first
            .filter(|_| !grouped_first)
            .map(|id| *self.arena.node(id))
        {
            Some(CompactNode::Symbol(SymbolKind::BinaryOp, _)) => MathAtomType::Bin,
            Some(CompactNode::Symbol(SymbolKind::Relation, _)) => MathAtomType::Rel,
            _ => MathAtomType::Ord,
        };
        let (rest, content) = self.parse_required_group(rest)?;
        let id = self
            .arena
            .push_node(CompactNode::MathAtom { atom_type, content });
        Ok((rest, id))
    }

    /// Scan the decimal, octal, hexadecimal or backtick argument of a TeX character command.
    fn character_code(input: &str) -> IResult<&str, char> {
        let (input, _) = ws(input)?;
        let Some(first) = input.chars().next() else {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Char,
            )));
        };

        let (rest, codepoint) = if first == '`' {
            let after_tick = &input[first.len_utf8()..];
            let Some(token) = after_tick.chars().next() else {
                return Err(nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::Char,
                )));
            };
            let mut rest = &after_tick[token.len_utf8()..];
            let codepoint = if token == '\\' {
                // `\char`\\` names a literal backslash; an escaped brace or
                // punctuation is handled the same way.  A control word is
                // intentionally reduced to its first character, matching
                // TeX's character-token interpretation for this form.
                let Some(escaped) = rest.chars().next() else {
                    return Err(nom::Err::Error(nom::error::Error::new(
                        input,
                        nom::error::ErrorKind::Char,
                    )));
                };
                rest = &rest[escaped.len_utf8()..];
                escaped
            } else {
                token
            };
            (rest, codepoint as u32)
        } else if first == '"' {
            let digits = &input[first.len_utf8()..];
            let count = digits
                .bytes()
                .take_while(|byte| byte.is_ascii_hexdigit())
                .count();
            if count == 0 {
                return Err(nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::HexDigit,
                )));
            }
            let value = u32::from_str_radix(&digits[..count], 16).map_err(|_| {
                nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::HexDigit,
                ))
            })?;
            (&digits[count..], value)
        } else if first == '\'' {
            let digits = &input[first.len_utf8()..];
            let count = digits
                .bytes()
                .take_while(|byte| (b'0'..=b'7').contains(byte))
                .count();
            if count == 0 {
                return Err(nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::OctDigit,
                )));
            }
            let value = u32::from_str_radix(&digits[..count], 8).map_err(|_| {
                nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::OctDigit,
                ))
            })?;
            (&digits[count..], value)
        } else {
            let digits = input.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 {
                return Err(nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::Digit,
                )));
            }
            let value = input[..digits].parse::<u32>().map_err(|_| {
                nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Digit))
            })?;
            (&input[digits..], value)
        };

        let Some(ch) = char::from_u32(codepoint) else {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Verify,
            )));
        };
        Ok((rest, ch))
    }

    fn parse_char<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (rest, ch) = Self::character_code(input)?;
        let sid = self.push_char_str(ch);
        let symbol = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid));
        let node = if crate::unicode::math_space_width(ch).is_some() {
            self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Ord,
                content: symbol,
            })
        } else {
            symbol
        };
        Ok((rest, node))
    }

    /// `\mathchoice`, reading the fraction a package rewrite writes once per
    /// style only once. mhchem writes a `//` fraction as
    /// `\mathchoice{\textstyle\frac{…}{…}}{\frac{…}{…}}{…}{…}`, and a `\pu`
    /// in it would be rewritten and read again in every copy: fourfold a
    /// level of `\pu{a//\pu{a//…}}`. In a rewrite's text, when the last three
    /// branches are the same `\frac` and the first is `\textstyle` and it,
    /// the first is read and its fraction copied into the other three, which
    /// is the tree reading each would make. (Warnings it gives are given
    /// once, not four times.)
    ///
    /// The copy must stay equivalent to reading the branch again: parser
    /// state that a branch changes (anything besides the arena and the
    /// warnings) would make the copies differ from a fresh read, so such
    /// state must either be absent here or make this path fall back.
    fn parse_style_choice<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let Some(after) = self.repeated_style_choice(input) else {
            return self.parse_mathchoice(input);
        };
        let (rest, display) = self.parse_required_group(input)?;
        let fraction = match *self.arena.node(display) {
            CompactNode::Row(span) => match *self.arena.children(span) {
                [switch, fraction]
                    if matches!(*self.arena.node(switch), CompactNode::StyleSwitch(1))
                        && matches!(*self.arena.node(fraction), CompactNode::Fraction { .. }) =>
                {
                    Some(fraction)
                },
                _ => None,
            },
            _ => None,
        };
        let Some(fraction) = fraction.filter(|_| rest.len() == after[0].len()) else {
            // Read the rest as `parse_mathchoice` does.
            let (rest, text) = self.parse_required_group(rest)?;
            let (rest, script) = self.parse_required_group(rest)?;
            let (rest, script_script) = self.parse_required_group(rest)?;
            return Ok((
                rest,
                self.arena.push_node(CompactNode::MathChoice {
                    display,
                    text,
                    script,
                    script_script,
                }),
            ));
        };
        let text = self.arena.copy_subtree(fraction);
        let script = self.arena.copy_subtree(fraction);
        let script_script = self.arena.copy_subtree(fraction);
        let choice = self.arena.push_node(CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        });
        if self.check_node_limit() {
            return Err(nom::Err::Failure(nom::error::Error::new(
                input,
                nom::error::ErrorKind::TooLarge,
            )));
        }
        Ok((after[3], choice))
    }

    /// For a `\mathchoice` in a rewrite's text whose branches are
    /// `{\textstyle\frac…}{\frac…}{\frac…}{\frac…}`, the same fraction, the
    /// text after each branch.
    fn repeated_style_choice<'a>(&self, input: &'a str) -> Option<[&'a str; 4]> {
        if !self.in_rewrite_buffer(input) {
            return None;
        }
        let (rest, display) = super::capture_braced(input)?;
        let (rest_text, text) = super::capture_braced(rest)?;
        let fraction = display.strip_prefix("\\textstyle")?;
        if fraction != text || !text.starts_with("\\frac{") {
            return None;
        }
        let (rest_script, script) = super::capture_braced(rest_text)?;
        let (rest_last, script_script) = super::capture_braced(rest_script)?;
        (script == text && script_script == text).then_some([
            rest,
            rest_text,
            rest_script,
            rest_last,
        ])
    }

    /// Count `len` bytes of rewritten text about to be read: false, with the
    /// parse aborted, once the rewrites of one parse exceed `rewrite_cap` of
    /// the source. A rewrite may copy its argument, and a rewrite command in
    /// that argument is rewritten again in every copy: siunitx writes a
    /// list's unit once per item, so `\SIlist` nested in its own unit grows
    /// eightfold a level with eight items. (mhchem's four copies of a `//`
    /// fraction are read once, see `parse_style_choice`.) The bound keeps
    /// the text read linear in the source.
    fn charge_rewrite(&mut self, len: usize) -> bool {
        let (spent, limit) = self.rewrite_bytes;
        let spent = spent.saturating_add(len);
        self.rewrite_bytes.0 = spent;
        if spent > limit {
            self.abort
                .get_or_insert(Error::from(LatexParseError::RewriteLimit { limit }));
            return false;
        }
        true
    }

    /// Keep translation buffers and preprocessing errors off the recursive
    /// command dispatch frame for ordinary commands such as fractions.
    fn parse_package_translation<'a>(
        &mut self,
        input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        let (rest, latex) = match name {
            "ce" | "pu" => {
                let Some((rest, body)) = super::capture_braced(input) else {
                    return Ok((
                        input,
                        self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
                    ));
                };
                let latex = if name == "ce" {
                    super::mhchem::ce_to_latex(body)
                } else {
                    super::mhchem::pu_to_latex(body)
                };
                (rest, latex)
            },
            "dv" | "pdv" | "fdv" => super::physics::translate_derivative(name, input),
            _ => {
                let (rest, latex, warnings) = super::siunitx::translate_reporting(name, input);
                if !warnings.is_empty() {
                    self.siunitx_warnings(input, rest, name, warnings);
                }
                (rest, latex)
            },
        };
        let processed = preprocess_cow(&latex).map_err(|failure| {
            self.abort = Some(expansion_error(failure));
            nom::Err::Failure(nom::error::Error::new(input, nom::error::ErrorKind::Verify))
        })?;
        if !self.charge_rewrite(processed.len()) {
            return Err(nom::Err::Failure(nom::error::Error::new(
                input,
                nom::error::ErrorKind::TooLarge,
            )));
        }
        self.open_buffer(input, &processed);
        let outer_double = self.rewrite_double_script.take();
        let parsed = self.with_generated_context(|parser| parser.parse_math_list(&processed));
        self.close_buffer();
        let double = std::mem::replace(&mut self.rewrite_double_script, outer_double);
        let failure = match parsed {
            Ok(("", ids)) => return Ok((rest, self.flatten_single(&ids))),
            // A double script the rewrite met is why it does not parse.
            _ if double.is_some() => {
                let role = if double == Some(true) {
                    "subscript"
                } else {
                    "superscript"
                };
                format!("double {role}")
            },
            Ok((unread, _)) => nom_err_to_latex_error(
                &nom::Err::Error(nom::error::Error::new(
                    unread,
                    nom::error::ErrorKind::Verify,
                )),
                &processed,
            )
            .to_string(),
            Err(error) => nom_err_to_latex_error(&error, &processed).to_string(),
        };
        // A pending error wins over this failure: a resource limit, or the
        // strict error of a rewrite nested in this one (`\dv{\pu{m_2}}{x}`),
        // which names the innermost command.
        self.check_node_limit();
        if self.abort.is_some() {
            return Err(nom::Err::Failure(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Verify,
            )));
        }
        let source = &input[..input.len() - rest.len()];
        self.translation_failed(input, name, source, &processed, &failure)
            .map(|id| (rest, id))
    }

    /// The errors siunitx reports for a unit and recovers from (a prefix
    /// with no unit, a power given twice): a warning each, in either mode.
    #[cold]
    #[inline(never)]
    fn siunitx_warnings(&mut self, input: &str, rest: &str, name: &str, warnings: Vec<String>) {
        let source = &input[..input.len() - rest.len()];
        let span = self
            .source_span_of_command(name)
            .zip(self.source_span_of(source))
            .map(|(command, argument)| Span::new(command.start, argument.end));
        /// Errors reported before one summary takes their place.
        const REPORTED: usize = 100;
        for message in warnings {
            if self.siunitx_reports.0 >= REPORTED {
                self.siunitx_reports.1 += 1;
                continue;
            }
            self.siunitx_reports.0 += 1;
            self.push_diagnostic_with_code(
                Diagnostic {
                    kind: DiagnosticKind::Warning,
                    message: format!("\\{name}{}: {message}", shorten(source)),
                    span,
                },
                DiagnosticCode::ReaderInterpretation,
            );
        }
    }

    /// A package command whose rewrite does not read back (mhchem itself
    /// writes `\pu{m_2}` as `\mathrm{m_^{2}}`, which TeX rejects): an error
    /// when strict; otherwise a warning, and the command's source kept as
    /// text so the input is never dropped silently.
    #[cold]
    #[inline(never)]
    fn translation_failed<'a>(
        &mut self,
        input: &'a str,
        name: &str,
        source: &str,
        translation: &str,
        failure: &str,
    ) -> std::result::Result<NodeId, nom::Err<nom::error::Error<&'a str>>> {
        let span = self
            .source_span_of_command(name)
            .zip(self.source_span_of(source))
            .map(|(command, argument)| Span::new(command.start, argument.end));
        let message = format!(
            "\\{name}{} rewrites to `{}`, which does not parse: {failure}",
            shorten(source),
            shorten(translation)
        );
        if !self.lenient {
            self.abort = Some(Error::LatexParse { message, span });
            return Err(nom::Err::Failure(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Verify,
            )));
        }
        self.push_diagnostic_with_code(
            Diagnostic {
                kind: DiagnosticKind::Warning,
                message: format!("{message}; kept the source as text"),
                span,
            },
            DiagnosticCode::ReaderInterpretation,
        );
        let text = format!("\\{name}{source}");
        let sid = self.arena.push_str(&text);
        Ok(self
            .arena
            .push_node(CompactNode::Text(TextStyle::Normal, sid)))
    }

    fn parse_cancel<'a>(&mut self, input: &'a str, stroke: StrokeKind) -> IResult<&'a str, NodeId> {
        let (input, arg_id) = self.parse_required_group(input)?;
        Ok((
            input,
            self.arena.push_node(CompactNode::Cancel {
                stroke,
                content: arg_id,
            }),
        ))
    }

    #[inline(never)]
    fn parse_continued_prefix<'a>(&mut self, input: &'a str) -> IResult<&'a str, ()> {
        let (input, _) = ws(input)?;
        let Some(rest) = input.strip_prefix('[') else {
            return Ok((input, ()));
        };
        let Some(end) = rest.find(']') else {
            return Err(nom::Err::Failure(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Verify,
            )));
        };
        let alignment = &rest[..end];
        if !matches!(alignment, "" | "c") {
            self.warn_with_code(format!(
                "continued-fraction alignment `[{alignment}]` was dropped; the AST uses centered columns"
), DiagnosticCode::ReaderInterpretation);
        }
        Ok((&rest[end + 1..], ()))
    }

    fn parse_frac<'a>(
        &mut self,
        input: &'a str,
        kind: FractionKind,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        let input = if kind == FractionKind::Continued {
            self.parse_continued_prefix(input)?.0
        } else {
            input
        };
        let source = input;
        let (input, num_id) = match self.parse_required_group(input) {
            Ok(parsed) => parsed,
            Err(error)
                if self.editor_recovery_enabled()
                    && matches!(&error, nom::Err::Error(_) | nom::Err::Incomplete(_)) =>
            {
                return self.recover_incomplete_command(name, source, error);
            },
            Err(error) => {
                if !self.lenient
                    && self.recovery_context == RecoveryContext::UserSource
                    && self.abort.is_none()
                {
                    self.abort = Some(Error::LatexParse {
                        message: format!("\\{name} expected a complete numerator argument"),
                        span: self.source_span_of(source),
                    });
                }
                return Err(error);
            },
        };
        let (input, den_id) = match self.parse_required_group(input) {
            Ok(parsed) => parsed,
            Err(error)
                if self.editor_recovery_enabled()
                    && matches!(&error, nom::Err::Error(_) | nom::Err::Incomplete(_)) =>
            {
                return self.recover_incomplete_command(name, source, error);
            },
            Err(error) => {
                if !self.lenient
                    && self.recovery_context == RecoveryContext::UserSource
                    && self.abort.is_none()
                {
                    self.abort = Some(Error::LatexParse {
                        message: format!("\\{name} expected a complete denominator argument"),
                        span: self.source_span_of(input),
                    });
                }
                return Err(error);
            },
        };
        Ok((
            input,
            self.arena.push_node(CompactNode::Fraction {
                kind,
                num: num_id,
                den: den_id,
                thickness: None,
            }),
        ))
    }

    /// Preserve a malformed fraction command as one literal text node. This
    /// keeps a cut-off command such as `\frac{1` together at the command/token
    /// boundary instead of retrying it one character at a time as `f r a c`.
    /// If the command appears inside a surrounding group, leave that group's
    /// closing delimiter for its owner to consume.
    fn recover_incomplete_command<'a>(
        &mut self,
        name: &str,
        source: &'a str,
        error: nom::Err<nom::error::Error<&'a str>>,
    ) -> IResult<&'a str, NodeId> {
        let error_input = match error {
            nom::Err::Error(inner) | nom::Err::Failure(inner) => inner.input,
            nom::Err::Incomplete(_) => "",
        };
        let (literal, rest) = if source.ends_with(error_input) {
            let consumed = source.len() - error_input.len();
            (&source[..consumed], error_input)
        } else {
            (source, "")
        };
        let text = format!("\\{name}{literal}");
        let sid = self.arena.push_str(&text);
        let span = self.source_span_of_command(name).map(|command| {
            let end = self
                .source_span_of(literal)
                .map_or(command.end, |source| source.end);
            Span::new(command.start, end)
        });
        let message = format!("incomplete \\{name} command; kept the source as text");
        if !self
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message == message && diagnostic.span == span)
        {
            self.push_diagnostic_with_code(
                Diagnostic {
                    kind: DiagnosticKind::Warning,
                    message,
                    span,
                },
                DiagnosticCode::ReaderRecovery,
            );
        }
        Ok((
            rest,
            self.arena
                .push_node(CompactNode::Text(TextStyle::Normal, sid)),
        ))
    }

    /// `\genfrac{left}{right}{thickness}{style}{num}{den}`
    ///
    /// A zero `thickness` drops the rule (`FractionKind::NoBar`); any other
    /// dimension is kept as the fraction's rule thickness, and an empty one
    /// (or a register such as `\fboxrule`, which is not evaluated) draws the
    /// default rule. A `style` of `0`–`3` forces
    /// display/text/script/scriptscript style on the fraction and its
    /// delimiters, as `\dfrac`/`\tfrac`/`\dbinom` do.
    fn parse_genfrac<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // Parse all 6 arguments (each can be braced or single token)
        let (rest, left_id) = self.parse_required_group(input)?;
        let left_token = genfrac_delimiter_token(&input[..input.len() - rest.len()]);
        let input = rest;
        let (rest, right_id) = self.parse_required_group(input)?;
        let right_token = genfrac_delimiter_token(&input[..input.len() - rest.len()]);
        let input = rest;
        let (input, thickness) = self.parse_raw_argument(input)?;
        let (input, style) = self.parse_raw_argument(input)?;
        let (input, num_id) = self.parse_required_group(input)?;
        let (input, den_id) = self.parse_required_group(input)?;

        // An empty thickness, or one that is no dimension, keeps the
        // default rule.
        let mut rule = None;
        let no_rule = match thickness.map(str::trim) {
            None | Some("") => false,
            Some(text) => match dimension::thickness(text) {
                Ok((rest, (thickness, width, unit))) if rest.trim().is_empty() => {
                    // TeX's "Illegal unit of measure (pt inserted)". A bare
                    // `0` is the common spelling of no rule.
                    let _ = width;
                    if unit.is_none() && !thickness.is_zero() {
                        self.warn_with_code(
                            format!(
                                "illegal unit of measure in \\genfrac rule thickness `{text}`; read it as points"
                            ),
                            DiagnosticCode::ReaderRecovery,
                        );
                    }
                    // A thickness that rounds to no scaled point is no rule.
                    if !thickness.is_zero() {
                        rule = Some(thickness);
                    }
                    thickness.is_zero()
                },
                _ => {
                    self.warn_with_code(
                        format!(
                            "\\genfrac rule thickness `{text}` is drawn at the default thickness"
                        ),
                        DiagnosticCode::ReaderInterpretation,
                    );
                    false
                },
            },
        };
        let style = style.and_then(genfrac_style);

        // Extract delimiter strings from the parsed nodes
        let left_s = self.genfrac_delimiter(left_id, left_token, true);
        let right_s = self.genfrac_delimiter(right_id, right_token, false);
        let fenced = !(left_s.is_empty() && right_s.is_empty());

        // `\dfrac`/`\tfrac` are `\genfrac{}{}{}{0}`/`\genfrac{}{}{}{1}`.
        let (kind, style) = match (no_rule, style, fenced) {
            (true, _, _) => (FractionKind::NoBar, style),
            (false, Some(0), false) => (FractionKind::Display, None),
            (false, Some(1), false) => (FractionKind::Inline, None),
            (false, _, true) => (FractionKind::Delimited, style),
            (false, _, false) => (FractionKind::Normal, style),
        };
        let mut node = self.arena.push_node(CompactNode::Fraction {
            kind,
            num: num_id,
            den: den_id,
            thickness: rule,
        });
        if fenced {
            let open = self.arena.push_str(&left_s);
            let close = self.arena.push_str(&right_s);
            let content = self.arena.push_children_deferred(&[node]);
            node = self.arena.push_node(CompactNode::Fenced {
                open,
                close,
                content,
            });
        }
        if let Some(style) = style {
            let marker = self.arena.push_node(CompactNode::StyleSwitch(style));
            let span = self.arena.push_children_deferred(&[marker, node]);
            node = self.arena.push_node(CompactNode::Row(span));
        }
        Ok((input, node))
    }

    /// Read an argument as source text: a brace group's body, or one
    /// character. A control sequence (a register such as `\fboxrule`) is
    /// parsed and discarded, reading as `None`.
    fn parse_raw_argument<'a>(&mut self, input: &'a str) -> IResult<&'a str, Option<&'a str>> {
        let (input, _) = ws(input)?;
        if let Some((rest, body)) = super::capture_braced(input) {
            return Ok((rest, Some(body)));
        }
        match input.chars().next() {
            Some(c) if c != '\\' && c != '{' && c != '}' => {
                let len = c.len_utf8();
                Ok((&input[len..], Some(&input[..len])))
            },
            _ => {
                let (rest, _) = self.parse_required_group(input)?;
                Ok((rest, None))
            },
        }
    }

    /// The delimiter of a `\genfrac` delimiter argument read as `id` from the
    /// source `token`, on the left or the right (see [`is_genfrac_delimiter`]):
    /// empty for none (`.` too). It is read as after `\left`
    /// (`parse_delimiter_into`), so `<` is `\langle`'s angle bracket and the
    /// output round-trips stably.
    fn genfrac_delimiter(&mut self, id: NodeId, token: &str, left: bool) -> String {
        if is_genfrac_delimiter(token, left) {
            let delimiter = match token.as_bytes() {
                b"." => String::new(),
                b"<" => "\u{27E8}".to_string(),
                b">" => "\u{27E9}".to_string(),
                // TeX's extensible pieces (`\arrowvert`, `\Arrowvert`,
                // `\bracevert`) and a `\delimiter` code are other symbols
                // than after `\left`.
                [b'\\', b'a' | b'A' | b'b' | b'd', ..]
                    if token.ends_with("vert") || token.starts_with("\\delimiter") =>
                {
                    match self.parse_delimiter_into(token) {
                        Ok(("", sid)) => self.arena.str_val(sid).to_string(),
                        _ => String::new(),
                    }
                },
                // The argument is the symbol, unless `\relax` came before it.
                [b'\\', ..] => match *self.arena.node(id) {
                    CompactNode::Symbol(_, sid) => self.arena.str_val(sid).to_string(),
                    _ => match self.parse_delimiter_into(token) {
                        Ok(("", sid)) => self.arena.str_val(sid).to_string(),
                        _ => String::new(),
                    },
                },
                _ => token.to_string(),
            };
            // Only `.` and the null code are the null delimiter; another is
            // never dropped unsaid.
            debug_assert!(
                token == "." || token.starts_with("\\delimiter") || !delimiter.is_empty(),
                "\\genfrac delimiter {token} read as none"
            );
            return delimiter;
        }
        // An empty group is no delimiter, and TeX's `\genfrac` reads it so.
        if !token.is_empty()
            && !matches!(*self.arena.node(id), CompactNode::Row(span) if span.is_empty())
        {
            let shown = if token.len() <= 32 {
                token
            } else {
                "the argument"
            };
            let message = format!("{shown} is not a delimiter");
            self.warn_with_code(message, DiagnosticCode::ReaderInterpretation);
        }
        String::new()
    }

    fn parse_binom<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, top_id) = self.parse_required_group(input)?;
        let (input, bottom_id) = self.parse_required_group(input)?;
        let frac_id = self.arena.push_node(CompactNode::Fraction {
            kind: FractionKind::NoBar,
            num: top_id,
            den: bottom_id,
            thickness: None,
        });
        let open = self.arena.push_str("(");
        let close = self.arena.push_str(")");
        let content = self.arena.push_children_deferred(&[frac_id]);
        Ok((
            input,
            self.arena.push_node(CompactNode::Fenced {
                open,
                close,
                content,
            }),
        ))
    }

    fn parse_sqrt<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        if input.starts_with('[') {
            return self.parse_root(input);
        }
        let (input, content) = self.parse_required_group(input)?;
        Ok((input, self.arena.push_node(CompactNode::Sqrt(content))))
    }

    /// `\sqrt[n]{...}`, from the bracket (apart, so that the index list is not
    /// in the frame of every nested `\sqrt`).
    fn parse_root<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, index) = self.parse_bracket_group(input)?;
        let index = self.flatten_single(&index);
        let (input, radicand) = self.parse_required_group(input)?;
        Ok((
            input,
            self.arena.push_node(CompactNode::Root { index, radicand }),
        ))
    }

    fn parse_accent<'a>(
        &mut self,
        input: &'a str,
        accent_char: char,
        position: AccentPosition,
    ) -> IResult<&'a str, NodeId> {
        self.parse_accent_wide(input, accent_char, position, false)
    }

    fn parse_accent_wide<'a>(
        &mut self,
        input: &'a str,
        accent_char: char,
        position: AccentPosition,
        wide: bool,
    ) -> IResult<&'a str, NodeId> {
        let (input, base_id) = self.parse_required_group(input)?;
        self.fix_accent_base(base_id);
        Ok((
            input,
            self.arena.push_node(CompactNode::Accent {
                base: base_id,
                accent: accent_char,
                position,
                wide,
            }),
        ))
    }

    fn parse_overunder<'a>(&mut self, input: &'a str, is_over: bool) -> IResult<&'a str, NodeId> {
        let (input, base_id) = self.parse_required_group(input)?;
        let line_sid = self.arena.push_str("\u{203E}");
        let line_id = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Ordinary, line_sid));
        if is_over {
            Ok((
                input,
                self.arena.push_node(CompactNode::Overscript {
                    base: base_id,
                    over: line_id,
                    movable_limits: false,
                }),
            ))
        } else {
            Ok((
                input,
                self.arena.push_node(CompactNode::Underscript {
                    base: base_id,
                    under: line_id,
                    movable_limits: false,
                }),
            ))
        }
    }

    fn parse_overbrace<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, base_id) = self.parse_required_group(input)?;
        let sid = self.arena.push_str("\u{23DE}");
        let over_id = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid));
        Ok((
            input,
            self.arena.push_node(CompactNode::Overscript {
                base: base_id,
                over: over_id,
                movable_limits: false,
            }),
        ))
    }

    fn parse_underbrace<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, base_id) = self.parse_required_group(input)?;
        let sid = self.arena.push_str("\u{23DF}");
        let under_id = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid));
        Ok((
            input,
            self.arena.push_node(CompactNode::Underscript {
                base: base_id,
                under: under_id,
                movable_limits: false,
            }),
        ))
    }

    fn parse_overbracket<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, ()) = self.skip_bracket_dimensions(input, "overbracket")?;
        self.parse_accent_wide(input, '\u{23B4}', AccentPosition::Above, true)
    }

    fn parse_underbracket<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, ()) = self.skip_bracket_dimensions(input, "underbracket")?;
        self.parse_accent_wide(input, '\u{23B5}', AccentPosition::Below, true)
    }

    /// mathtools' `\overbracket[rule thickness][bracket height]{x}`: the AST
    /// draws a bracket at its default size, so the optional arguments are
    /// read and dropped with a diagnostic. Neither changes the width.
    fn skip_bracket_dimensions<'a>(&mut self, input: &'a str, name: &str) -> IResult<&'a str, ()> {
        let mut rest = input;
        let mut dropped = SmallVec::<[&str; 2]>::new();
        while dropped.len() < 2 {
            // `\@ifnextchar[` skips spaces before the bracket.
            let next = &rest[skip_ws_bytes(rest.as_bytes())..];
            let Some(inner) = next.strip_prefix('[') else {
                break;
            };
            let Some(end) = super::optional_argument_end(inner) else {
                // Lenient reading recovers as before: the `[` is the bracket's
                // argument, and the command is kept.
                if self.lenient {
                    return Ok((input, ()));
                }
                return Err(nom::Err::Failure(nom::error::Error::new(
                    next,
                    nom::error::ErrorKind::Verify,
                )));
            };
            dropped.push(&inner[..end]);
            rest = &inner[end + 1..];
        }
        // So it does for optional arguments with no argument after them,
        // which strict reading refuses as TeX does.
        if self.lenient && !dropped.is_empty() && !starts_bracket_body(rest) {
            return Ok((input, ()));
        }
        if !dropped.is_empty() {
            let arguments: String = dropped.iter().map(|arg| format!("[{arg}]")).collect();
            let message = format!(
                "\\{name} optional arguments `{arguments}` (rule thickness, bracket height) were dropped; the bracket is drawn at its default size"
            );
            // Once, though lenient recovery may read the command again.
            if !self
                .diagnostics
                .iter()
                .any(|known| known.message == message)
            {
                self.warn_with_code(message, DiagnosticCode::ReaderInterpretation);
            }
        }
        Ok((rest, ()))
    }

    /// Parse \left delim ... \right delim — zero-allocation delimiter interning.
    fn parse_left_right<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err(self.structural_limit(input));
        }
        self.depth += 1;
        let enclosing_fence = self.in_left_right;
        self.in_left_right = true;
        let result = self.parse_left_right_inner(input);
        self.in_left_right = enclosing_fence;
        self.depth -= 1;
        result
    }

    fn parse_left_right_inner<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (input, open) = self.parse_delimiter_into(input)?;
        let (input, content_ids) = self.parse_until_right(input)?;
        let (input, close) = self.parse_delimiter_into(input)?;

        let content = self.fence_body(&content_ids);
        Ok((
            input,
            self.arena.push_node(CompactNode::Fenced {
                open,
                close,
                content,
            }),
        ))
    }

    /// The body of fences that are not a fraction's own (`\left`…`\right`).
    /// A fraction alone between delimiters is a generalized fraction with
    /// them (`\binom`, `\genfrac`), whose delimiters TeX sizes by Rule 15e:
    /// a fraction alone in the body of other fences stays in a group,
    /// sized as the body by Rule 19.
    fn fence_body(&mut self, ids: &[NodeId]) -> NodeSpan {
        if let [only] = *ids
            && matches!(
                *self.arena.node(only),
                CompactNode::Fraction {
                    kind: FractionKind::NoBar | FractionKind::Delimited,
                    ..
                }
            )
        {
            let group = self.arena.push_children_deferred(&[only]);
            let row = self.arena.push_node(CompactNode::Row(group));
            return self.arena.push_children_deferred(&[row]);
        }
        self.arena.push_children_deferred(ids)
    }

    fn parse_until_right<'a>(&mut self, input: &'a str) -> IResult<&'a str, SmallVec<[NodeId; 8]>> {
        let fence_list = std::mem::replace(&mut self.fence_list, true);
        let result = self.parse_until_right_inner(input);
        self.fence_list = fence_list;
        result
    }

    fn parse_until_right_inner<'a>(
        &mut self,
        input: &'a str,
    ) -> IResult<&'a str, SmallVec<[NodeId; 8]>> {
        let mut ids = SmallVec::new();
        let mut rest = input;
        // The color of a `\color` switch that stopped at the next `\middle`.
        let mut color = None;
        loop {
            self.ensure_node_budget(rest)?;
            let (r, _) = ws(rest)?;
            rest = r;
            // A command such as \rightarrow is an operand, not a closing fence.
            if let Some(after_right) = strip_control_word(rest, "right") {
                let (after_right, _) = ws(after_right)?;
                return Ok((after_right, self.resolve_infix_fraction(ids)));
            }
            if let Some(after_mid) = strip_control_word(rest, "middle") {
                let (after_mid, _) = ws(after_mid)?;
                let (after_delim, sid) = self.parse_delimiter_into(after_mid)?;
                ids.push(self.arena.push_node(CompactNode::Middle(sid)));
                rest = after_delim;
                // The delimiter stays a child of the fence; the color stays
                // in force after it, to the end of the fence, as in TeX and
                // KaTeX. (Both also color the delimiter itself, which here
                // keeps the default color: a known gap.)
                if let Some(color_sid) = color.take() {
                    let (r, run) = self.color_switch_run(color_sid, rest)?;
                    if !run.is_empty() {
                        ids.push(self.color_switch_node(color_sid, &run));
                    }
                    rest = r;
                    color = self.take_color_at_middle(rest);
                }
                continue;
            }
            if rest.is_empty() {
                return Err(nom::Err::Error(nom::error::Error::new(
                    rest,
                    nom::error::ErrorKind::Tag,
                )));
            }
            let element_input = rest;
            let (r, id) = self.parse_element(rest)?;
            self.record_element_range(element_input, r, id);
            if !(self.spliced_row.is_some() && self.splice_row(&mut ids, id)) {
                ids.push(id);
            }
            rest = r;
            color = self.take_color_at_middle(rest);
        }
    }

    /// The color of a `\color` switch read in this fence's list that stopped
    /// at the `\middle` starting `rest`, if any; clears the record.
    fn take_color_at_middle(&mut self, rest: &str) -> Option<StrId> {
        match self.color_at_middle.take() {
            Some((color, at)) if at == self.place(rest) => Some(color),
            _ => None,
        }
    }

    fn parse_text<'a>(&mut self, input: &'a str, style: TextStyle) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let invalid_arg =
            || nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char));
        let braced = input.starts_with('{');
        let (rest, raw) = hbox::argument(input)?;
        if !braced && matches!(raw, "$" | r"\\") {
            return Err(invalid_arg());
        }
        // Text groups can contain local font changes and inline math.
        if braced && raw.contains(['\\', '$']) {
            let mut nodes = SmallVec::new();
            self.hbox_runs(raw, style, false, &mut nodes)?;
            self.merge_hbox_text(&mut nodes);
            if !nodes.is_empty() {
                let content = self.flatten_single(&nodes);
                self.ensure_node_budget(rest)?;
                return Ok((rest, content));
            }
        }
        let text = clean_text_content(raw);
        if !braced && text.is_empty() {
            return Err(invalid_arg());
        }
        let sid = self.arena.push_str(&text);
        Ok((rest, self.arena.push_node(CompactNode::Text(style, sid))))
    }

    fn parse_math_font<'a>(&mut self, input: &'a str, cmd_name: &str) -> IResult<&'a str, NodeId> {
        let style = latex_font_to_style(cmd_name).unwrap_or(TextStyle::Normal);
        let previous_arrays = self.arrays_built;
        let outer = std::mem::replace(
            &mut self.boldsymbol,
            matches!(cmd_name, "boldsymbol" | "bm"),
        );
        let content = self.parse_required_group(input);
        self.boldsymbol = outer;
        let (input, content_id) = content?;
        // The capital alone has its style already.
        if matches!(cmd_name, "boldsymbol" | "bm") && self.is_bold_capital(content_id) {
            return Ok((input, content_id));
        }
        if self.arrays_built != previous_arrays {
            return Ok((input, self.font_argument_with_table(style, content_id)));
        }
        // If content is a Row, use its children span; otherwise wrap in single-element span
        let span = match *self.arena.node(content_id) {
            CompactNode::Row(s) => s,
            _ => self.arena.push_children_deferred(&[content_id]),
        };
        Ok((
            input,
            self.arena.push_node(CompactNode::Styled(style, span)),
        ))
    }

    /// `\sideset{<left scripts>}{<right scripts>}<op>` — corner scripts on a
    /// large operator. The left/right groups use bare script syntax (`_a^b`).
    /// Renders the operator flanked by the left scripts (as prescripts) and the
    /// right scripts (as postscripts); the operator keeps its own \limits.
    fn parse_sideset<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // Two brace groups, each `_x^y`-style scripts and then any other
        // material. amsmath sets the left group as `{}#1`, so in
        // `\sideset{_12}{}\sum` the prescript is `1` and a plain `2` stands
        // between it and the operator (a script argument is one token);
        // the right group's leftover follows the postscripts. MathJax
        // likewise keeps the leftover beside the operator.
        type Side = (NodeId, NodeId, SmallVec<[NodeId; 8]>);
        let parse_side = |this: &mut Self, inp: &'a str| -> IResult<&'a str, Side> {
            let (inp, _) = ws(inp)?;
            let (inp, _) = char('{')(inp)?;
            let (inp, _) = ws(inp)?;
            let (inp, (sub, sup)) = this.parse_optional_limits(inp)?;
            let (inp, leftover) = this.parse_node_list(inp)?;
            let (inp, _) = ws(inp)?;
            let (inp, _) = char('}')(inp)?;
            let leftover = this.resolve_infix_fraction(leftover);
            Ok((inp, (sub, sup, leftover)))
        };
        self.sideset_depth += 1;
        let sides = parse_side(self, input).and_then(|(input, left)| {
            parse_side(self, input).map(|(input, right)| (input, left, right))
        });
        self.sideset_depth -= 1;
        let (input, (l_sub, l_sup, l_rest), (r_sub, r_sup, r_rest)) = sides?;
        let (input, _) = ws(input)?;

        // The operator (parsed as a full element so it keeps its \limits/body).
        let element_input = input;
        let (input, op_id) = match self.parse_element(input) {
            Ok((rest, id)) => {
                self.record_element_range(element_input, rest, id);
                (rest, id)
            },
            Err(_) => (input, {
                self.check_node_limit();
                self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY))
            }),
        };
        let op_body_is_implicit = self.last_implicit_nary == Some(op_id);
        // With nothing beside it, `\sideset{}{}\sum` is amsmath's empty box,
        // an ordinary atom, and the operator: no group of it and what
        // follows.
        if [l_sub, l_sup, r_sub, r_sup]
            .iter()
            .all(|&id| id == NodeId::NONE)
            && l_rest.is_empty()
            && r_rest.is_empty()
        {
            let empty = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
            let box_atom = self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Ord,
                content: empty,
            });
            return Ok((input, self.spliced(&[box_atom, op_id])));
        }

        // Decompose the parsed operator so the four corner scripts hug the bare
        // operator glyph (like amsmath / MathJax) rather than scattering around
        // a pre-stacked limit box. For the common n-ary case (`\sum`, `\int`, …)
        // we lift the glyph out, attach the left group as prescripts and the
        // right group as corner postscripts, then re-apply the operator's own
        // limits above/below. The operator body (e.g. `a_n`) follows after.
        let (op_glyph, op_sub, op_sup, op_body, op_limits) = match *self.arena.node(op_id) {
            CompactNode::Nary {
                op,
                sub,
                sup,
                body,
                limits,
            } => {
                let mut buf = [0u8; 4];
                let sid = self.arena.push_str(op.encode_utf8(&mut buf));
                let glyph = self
                    .arena
                    .push_node(CompactNode::Symbol(SymbolKind::LargeOp, sid));
                (glyph, sub, sup, body, limits)
            },
            // An integral with movable limits (`\intop_a^b`) likewise.
            CompactNode::UnderOver {
                base,
                under,
                over,
                movable_limits: true,
            } if self.is_nary_id(base) => (base, under, over, NodeId::NONE, LimitStyle::Default),
            CompactNode::Underscript {
                base,
                under,
                movable_limits: true,
            } if self.is_nary_id(base) => {
                (base, under, NodeId::NONE, NodeId::NONE, LimitStyle::Default)
            },
            CompactNode::Overscript {
                base,
                over,
                movable_limits: true,
            } if self.is_nary_id(base) => {
                (base, NodeId::NONE, over, NodeId::NONE, LimitStyle::Default)
            },
            // Non-n-ary operator: hug it directly, no above/below limits to lift.
            _ => (
                op_id,
                NodeId::NONE,
                NodeId::NONE,
                NodeId::NONE,
                LimitStyle::Default,
            ),
        };

        let mut items: SmallVec<[NodeId; 4]> = SmallVec::new();
        // Left group → prescripts on the glyph. Material after the left
        // scripts separates them from the glyph: they become scripts on an
        // empty base (`{}_1`), followed by that material.
        // So do scripts before what takes no leading ones, or is no one atom.
        let uncolored = |mut id: NodeId| {
            while let CompactNode::Color { content, .. } | CompactNode::Boxed { content, .. } =
                *self.arena.node(id)
            {
                id = content;
            }
            id
        };
        let bare = uncolored(op_glyph);
        let nucleus = match *self.arena.node(bare) {
            CompactNode::Subscript { base, .. }
            | CompactNode::Superscript { base, .. }
            | CompactNode::SubSup { base, .. } => uncolored(base),
            _ => bare,
        };
        let hugs = l_rest.is_empty()
            && !matches!(*self.arena.node(nucleus), CompactNode::Row(_))
            && !crate::ast::normalize::is_empty_base_script(&self.arena, bare)
            && crate::ast::normalize::can_take_prescripts(*self.arena.node(nucleus));
        let (l_sub, l_sup) = if hugs {
            (l_sub, l_sup)
        } else {
            if l_sub != NodeId::NONE || l_sup != NodeId::NONE {
                let base = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
                let node = match (l_sub != NodeId::NONE, l_sup != NodeId::NONE) {
                    (true, true) => CompactNode::SubSup {
                        base,
                        sub: l_sub,
                        sup: l_sup,
                    },
                    (true, false) => CompactNode::Subscript { base, sub: l_sub },
                    _ => CompactNode::Superscript { base, sup: l_sup },
                };
                items.push(self.arena.push_node(node));
            }
            items.extend(l_rest);
            (NodeId::NONE, NodeId::NONE)
        };
        let with_pre = if l_sub != NodeId::NONE || l_sup != NodeId::NONE {
            self.arena.push_node(CompactNode::PreScripts {
                base: op_glyph,
                pre_sub: l_sub,
                pre_sup: l_sup,
            })
        } else if (r_sub != NodeId::NONE || r_sup != NodeId::NONE)
            && let CompactNode::Nary { op, limits, .. } = *self.arena.node(op_id)
        {
            // Side scripts on the operator alone are written on it in braces
            // (`{\sum}^{2}`), which read back as an ordinary atom.
            let body = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
            let nary = self.arena.push_node(CompactNode::Nary {
                op,
                sub: NodeId::NONE,
                sup: NodeId::NONE,
                body,
                limits,
            });
            self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Ord,
                content: nary,
            })
        } else {
            op_glyph
        };

        // Right group → corner postscripts. Because `with_pre` is not itself an
        // operator node, these stay as side (corner) scripts.
        let with_post = match (r_sub != NodeId::NONE, r_sup != NodeId::NONE) {
            (true, true) => self.arena.push_node(CompactNode::SubSup {
                base: with_pre,
                sub: r_sub,
                sup: r_sup,
            }),
            (true, false) => self.arena.push_node(CompactNode::Subscript {
                base: with_pre,
                sub: r_sub,
            }),
            (false, true) => self.arena.push_node(CompactNode::Superscript {
                base: with_pre,
                sup: r_sup,
            }),
            (false, false) => with_pre,
        };

        // Re-apply the operator's own limits above/below the corner-scripted op.
        // `_ = op_limits;` keeps the field available for future inline tuning;
        // over/under placement matches the display-mode amsmath rendering.
        let _ = op_limits;
        let stacked = match (op_sub != NodeId::NONE, op_sup != NodeId::NONE) {
            (true, true) => self.arena.push_node(CompactNode::UnderOver {
                base: with_post,
                under: op_sub,
                over: op_sup,
                movable_limits: true,
            }),
            (true, false) => self.arena.push_node(CompactNode::Underscript {
                base: with_post,
                under: op_sub,
                movable_limits: true,
            }),
            (false, true) => self.arena.push_node(CompactNode::Overscript {
                base: with_post,
                over: op_sup,
                movable_limits: true,
            }),
            (false, false) => with_post,
        };
        // With side scripts or limits, an operator is amsmath's `\mathop{…}`
        // as a whole, whatever classes the side-scripted glyph alone.
        // amsmath sets an empty box, an ordinary atom, before it
        // (`\hbox to\dimen@{}`), so the operator is spaced from that box,
        // not from what precedes it. Other material keeps its own class.
        let stacked = if stacked == op_glyph
            || crate::ast::atoms::classify_node_c_in(
                &self.arena,
                op_glyph,
                crate::ast::style::MathStyle::Text,
            ) != crate::ast::atoms::AtomType::Op
        {
            stacked
        } else {
            if items.is_empty() {
                let empty = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
                items.push(self.empty_ordinary(empty));
            }
            self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Op,
                content: stacked,
            })
        };

        items.push(stacked);
        items.extend(r_rest);
        if op_body != NodeId::NONE && !op_body_is_implicit {
            items.push(op_body);
        }

        // amsmath sets the pieces in the list (one operator), not in a
        // group, unless a break would end the line there.
        if !items
            .iter()
            .any(|&id| matches!(*self.arena.node(id), CompactNode::Newline))
        {
            return Ok((input, self.spliced(&items)));
        }
        let span = self.arena.push_children_deferred(&items);
        Ok((input, self.arena.push_node(CompactNode::Row(span))))
    }

    fn parse_stack<'a>(&mut self, input: &'a str, name: &str) -> IResult<&'a str, NodeId> {
        let (input, label) = self.parse_required_group(input)?;
        let (input, base) = self.parse_required_group(input)?;
        let position = if name == "underset" {
            AccentPosition::Below
        } else {
            AccentPosition::Above
        };
        if let Some(accent) = self.single_accent_glyph(label) {
            self.fix_accent_base(base);
            return Ok((
                input,
                self.arena.push_node(CompactNode::Accent {
                    base,
                    accent,
                    position,
                    wide: false,
                }),
            ));
        }
        let stack = self.arena.push_node(match position {
            AccentPosition::Above => CompactNode::Overscript {
                base,
                over: label,
                movable_limits: false,
            },
            AccentPosition::Below => CompactNode::Underscript {
                base,
                under: label,
                movable_limits: false,
            },
        });
        // amsmath's \binrel@@ groups a brace in \underset or \overset.
        // A limit on the brace itself (\overbrace{x}_o) stays an operator.
        if name != "stackrel" && crate::ast::atoms::brace_label(&self.arena, stack) {
            let ordinary = self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Ord,
                content: stack,
            });
            return Ok((input, ordinary));
        }
        Ok((input, stack))
    }

    /// A TeX accent stays attached to its base even in inline math. In
    /// native MathML a movable `<mo>` would move the accent to a side script.
    fn fix_accent_base(&mut self, base: NodeId) {
        if let CompactNode::Operator { limits, .. } = self.arena.node_mut_in_place(base)
            && *limits == LimitStyle::Default
        {
            *limits = LimitStyle::AboveBelow;
        }
    }

    fn single_accent_glyph(&self, id: NodeId) -> Option<char> {
        match *self.arena.node(id) {
            CompactNode::Symbol(_, sid) => {
                let mut chars = self.arena.str_val(sid).chars();
                let ch = chars.next()?;
                (chars.next().is_none() && crate::unicode::symbols::is_accent_glyph(ch))
                    .then_some(ch)
            },
            CompactNode::Row(span) => {
                let &[only] = self.arena.children(span) else {
                    return None;
                };
                self.single_accent_glyph(only)
            },
            _ => None,
        }
    }

    #[allow(clippy::type_complexity)]
    fn parse_multicolumn<'a>(
        &mut self,
        input: &'a str,
        remaining_columns: usize,
    ) -> IResult<
        &'a str,
        (
            u16,
            ColumnAlign,
            SmallVec<[crate::ast::SpanBoundary; 4]>,
            SmallVec<[crate::ast::SpanBoundary; 4]>,
            NodeId,
            Option<String>,
        ),
    > {
        let (input, _) = ws(input)?;
        let Some((input, span_count)) = super::capture_braced(input) else {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Char,
            )));
        };
        let span = match span_count.trim().parse::<u16>() {
            Ok(span) if usize::from(span) > remaining_columns => {
                return Err(self.table_length_error(input));
            },
            Err(error) if *error.kind() == std::num::IntErrorKind::PosOverflow => {
                return Err(self.table_length_error(input));
            },
            Ok(span) if span > 0 => span,
            _ => {
                return Err(nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::Verify,
                )));
            },
        };
        let (input, _) = ws(input)?;
        let Some((input, spec)) = super::capture_braced(input) else {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Char,
            )));
        };
        let mut spec = spec.trim();
        let mut left_boundaries = SmallVec::new();
        loop {
            if let Some(rest) = spec.strip_prefix("@{}") {
                left_boundaries.push(crate::ast::SpanBoundary::SuppressGlue);
                spec = rest.trim_start();
            } else if let Some(rest) = spec.strip_prefix('|') {
                left_boundaries.push(crate::ast::SpanBoundary::Rule);
                spec = rest.trim_start();
            } else {
                break;
            }
        }
        let mut right_boundaries = SmallVec::new();
        loop {
            if let Some(rest) = spec.strip_suffix("@{}") {
                right_boundaries.push(crate::ast::SpanBoundary::SuppressGlue);
                spec = rest.trim_end();
            } else if let Some(rest) = spec.strip_suffix('|') {
                right_boundaries.push(crate::ast::SpanBoundary::Rule);
                spec = rest.trim_end();
            } else {
                break;
            }
        }
        right_boundaries.reverse();
        if spec.contains('|') || spec.contains("@{}") {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Verify,
            )));
        }
        let alignment = match spec {
            "l" => ColumnAlign::Left,
            "r" => ColumnAlign::Right,
            "c" => ColumnAlign::Center,
            _ => {
                return Err(nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::Verify,
                )));
            },
        };
        // colortbl's `\cellcolor` comes first in the spanned text.
        let (input, _) = ws(input)?;
        let mut cell_bg = None;
        let (input, content) = if let Some(body) = input.strip_prefix('{')
            && let Ok((body, _)) = ws(body)
            && let Some(after) = strip_control_word(body, "cellcolor")
            && let Ok((body, color)) = self.parse_colortbl_color(after)
        {
            cell_bg = Some(color);
            let (input, ids) = self.parse_node_list(body)?;
            let (input, _) = ws(input)?;
            let (input, _) = char('}')(input)?;
            (input, self.finish_braced_group(ids))
        } else {
            self.parse_required_group(input)?
        };
        Ok((
            input,
            (
                span,
                alignment,
                left_boundaries,
                right_boundaries,
                content,
                cell_bg,
            ),
        ))
    }

    fn parse_operatorname<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let starred = input.starts_with('*');
        let (input, _) = ws(input.strip_prefix('*').unwrap_or(input))?;
        let (input, raw) = if input.starts_with('{') {
            super::capture_braced(input)
        } else {
            super::split_token(input).filter(|(_, token)| !matches!(*token, "}" | "_" | "^"))
        }
        .ok_or_else(|| {
            nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
        })?;
        let (input, modifier) = consume_limit_modifiers(input);
        let limits = if starred {
            modifier.unwrap_or(LimitStyle::Default)
        } else {
            LimitStyle::SubSup
        };

        // Most operator names copy straight from the source into the arena.
        let literal = !raw
            .bytes()
            .any(|b| matches!(b, b'\\' | b'{' | b'}' | b'_' | b'^'));
        let node = if !literal && operator_name_needs_math(raw) {
            let outer = std::mem::replace(&mut self.in_operator_name, true);
            let parsed = self.parse_math_list(raw);
            self.in_operator_name = outer;
            let (rest, items) = parsed?;
            if !rest.trim().is_empty() {
                return Err(nom::Err::Error(nom::error::Error::new(
                    rest,
                    nom::error::ErrorKind::Char,
                )));
            }
            let content = self.flatten_single(&items);
            self.arena.push_node(CompactNode::StructuredOperator {
                content,
                form: if starred {
                    OperatorNameForm::Starred(limits)
                } else {
                    OperatorNameForm::Unstarred
                },
            })
        } else {
            let name = if literal {
                self.arena.push_str(raw)
            } else {
                self.arena.push_str(&decode_operator_name(raw))
            };
            self.arena.push_node(CompactNode::Operator { name, limits })
        };
        if !starred {
            self.last_unstarred_operator = Some(node);
        }
        Ok((input, node))
    }

    fn parse_styled_binom<'a>(&mut self, input: &'a str, style: u8) -> IResult<&'a str, NodeId> {
        let (rest, binom) = self.parse_binom(input)?;
        let marker = self.arena.push_node(CompactNode::StyleSwitch(style));
        let span = self.arena.push_children_deferred(&[marker, binom]);
        Ok((rest, self.arena.push_node(CompactNode::Row(span))))
    }

    fn parse_not<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        // Try direct character negation: \not= \not< \not>
        if let Some(first) = input.chars().next()
            && let Some(negated) = negate_char(first)
        {
            let rest = &input[first.len_utf8()..];
            let sid = self.push_char_str(negated);
            return Ok((
                rest,
                self.arena
                    .push_node(CompactNode::Symbol(SymbolKind::Relation, sid)),
            ));
        }
        // Try command negation: \not\in, \not\subset, etc.
        if let Some(after_backslash) = input.strip_prefix('\\') {
            let cmd_end = after_backslash
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(after_backslash.len());
            if cmd_end > 0 {
                let cmd = &after_backslash[..cmd_end];
                if let Some(unicode) = latex_to_unicode(cmd)
                    && let Some(negated) = negate_char(unicode)
                {
                    let rest = &after_backslash[cmd_end..];
                    let sid = self.push_char_str(negated);
                    return Ok((
                        rest,
                        self.arena
                            .push_node(CompactNode::Symbol(SymbolKind::Relation, sid)),
                    ));
                }
            }
        }
        // Fallback: combining solidus overlay
        let sid = self.arena.push_str("\u{0338}");
        Ok((
            input,
            self.arena
                .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid)),
        ))
    }

    /// amsmath's `\mod#1`: the space, `{\operator@font mod}`, which is an
    /// ordinary atom (no operator space, in a group or not), and `\,\,`
    /// before its argument, which is not grouped: in `\mod{a+b}^2` the
    /// exponent is b's.
    #[cold]
    #[inline(never)]
    fn parse_mod<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let space = self.mod_space(12);
        let content = self.mod_operator();
        let name = self.arena.push_node(CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        });
        let after = self
            .arena
            .push_node(CompactNode::Space(Rational::new(6, 18)));
        let mut nodes: SmallVec<[NodeId; 8]> = SmallVec::from_slice(&[space, name, after]);
        let input = self.unbraced_argument(input, &mut nodes)?;
        Ok((input, self.spliced(&nodes)))
    }

    /// A macro argument in braces, which the macro's body does not group:
    /// its items, with any scripts after the closing brace on the last.
    fn unbraced_argument<'a>(
        &mut self,
        input: &'a str,
        nodes: &mut SmallVec<[NodeId; 8]>,
    ) -> std::result::Result<&'a str, nom::Err<nom::error::Error<&'a str>>> {
        let (rest, _) = ws(input)?;
        if !rest.starts_with('{') {
            return Ok(input);
        }
        // The group's items join the list; a group among them (`{{a+b}}`)
        // stays one item, the base of what follows.
        let (rest, _) = char('{')(rest)?;
        let (rest, ids) = self.parse_node_list(rest)?;
        let (rest, _) = ws(rest)?;
        let (rest, _) = char('}')(rest)?;
        let ids = self.resolve_infix_fraction(ids);
        if ids.is_empty() {
            nodes.push(self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)));
        } else {
            nodes.extend_from_slice(&ids);
        }
        let base = nodes[nodes.len() - 1];
        let (rest, scripted) = self.parse_scripts(rest, base)?;
        *nodes.last_mut().expect("the argument") = scripted;
        Ok(rest)
    }

    /// A row of `nodes` that joins the list around it.
    fn spliced(&mut self, nodes: &[NodeId]) -> NodeId {
        let span = self.arena.push_children_deferred(nodes);
        let row = self.arena.push_node(CompactNode::Row(span));
        self.spliced_row = Some(row);
        row
    }

    fn mod_operator(&mut self) -> NodeId {
        let name = self.arena.push_str("mod");
        self.arena.push_node(CompactNode::Operator {
            name,
            limits: LimitStyle::SubSup,
        })
    }

    /// amsmath's space before `\pod`, `\pmod` and `\mod`: an em in a display,
    /// `inline` mu elsewhere.
    fn mod_space(&mut self, inline: i32) -> NodeId {
        let width = match self.display {
            DisplayStyle::Block => 18,
            DisplayStyle::Inline => inline,
        };
        self.arena
            .push_node(CompactNode::Space(Rational::new(width, 18)))
    }

    /// `\pmod{n}` and `\pod{n}`, which lacks the name, as amsmath sets them.
    #[cold]
    #[inline(never)]
    fn parse_pmod<'a>(&mut self, input: &'a str, name: &str) -> IResult<&'a str, NodeId> {
        let (input, content) = self.parse_required_group(input)?;
        let space = self.mod_space(8);
        let mut delimiter = |kind, text| {
            let sid = self.arena.push_str(text);
            self.arena.push_node(CompactNode::Symbol(kind, sid))
        };
        let open = delimiter(SymbolKind::Open, "(");
        let close = delimiter(SymbolKind::Close, ")");
        let mut nodes: SmallVec<[NodeId; 8]> = SmallVec::from_slice(&[space, open]);
        if name == "pmod" {
            nodes.push(self.mod_operator());
            // The operator's thin space makes it 6mu.
            nodes.push(
                self.arena
                    .push_node(CompactNode::Space(Rational::new(3, 18))),
            );
        }
        // `(#1)`: the argument's braces group nothing, and scripts after
        // them are the closing parenthesis's.
        match *self.arena.node(content) {
            CompactNode::Row(span) => nodes.extend_from_slice(self.arena.children(span)),
            _ => nodes.push(content),
        }
        let (input, close) = self.parse_scripts(input, close)?;
        nodes.push(close);
        Ok((input, self.spliced(&nodes)))
    }

    /// A kern takes a fixed dimension. Glue additionally accepts stretch and
    /// shrink components. An unstretched math list uses the natural width.
    fn parse_kern<'a>(&mut self, input: &'a str, name: &str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let group = if input.starts_with('{') {
            Some(super::capture_braced(input).ok_or_else(|| {
                nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
            })?)
        } else {
            None
        };
        let dimension = group.map_or(input, |(_, body)| body);
        let (mut rest, parsed) = match dimension::parse(dimension) {
            Ok(parsed) => parsed,
            Err(nom::Err::Error(_)) => {
                return Ok((
                    group.map_or(input, |(tail, _)| tail),
                    self.arena.push_node(CompactNode::Space(Rational::zero())),
                ));
            },
            Err(error) => return Err(error),
        };
        let is_mu = matches!(name, "mkern" | "mskip");
        if let Some(unit) = parsed.unit {
            self.warn_kern_unit(is_mu, unit);
        }
        if matches!(name, "hskip" | "mskip") {
            let fixed_end = rest;
            for keyword in ["plus", "minus"] {
                let trimmed = &rest[skip_ws_bytes(rest.as_bytes())..];
                let Some((word, operand)) = trimmed.split_at_checked(keyword.len()) else {
                    continue;
                };
                if !word.eq_ignore_ascii_case(keyword)
                    || operand.starts_with(|c: char| c.is_ascii_alphabetic())
                {
                    continue;
                }
                if let Some((tail, unit)) = dimension::glue_component(operand) {
                    self.warn_kern_unit(is_mu, unit);
                    rest = tail;
                } else {
                    if group.is_none() {
                        self.warn_with_code(
                            "incomplete glue component; following tokens were retained as math",
                            DiagnosticCode::ReaderInterpretation,
                        );
                    }
                    break;
                }
            }
            if rest.len() != fixed_end.len() {
                self.warn_with_code(
                    "only the natural width is representable; glue stretch and shrink components were dropped",
                    DiagnosticCode::ReaderInterpretation,
                );
            }
        }
        if let Some((tail, _)) = group {
            if !rest.trim().is_empty() {
                self.warn_with_code(
                    "extra tokens in the braced spacing dimension were dropped",
                    DiagnosticCode::ReaderInterpretation,
                );
            }
            rest = tail;
        }
        let basis = match parsed.unit {
            Some("mu") => SpaceBasis::MathMu,
            Some("em" | "ex") => SpaceBasis::TextEm,
            _ => SpaceBasis::Physical,
        };
        Ok((rest, self.arena.push_space(parsed.width, basis)))
    }

    fn warn_kern_unit(&mut self, is_mu: bool, unit: &str) {
        let wrong = !matches!(unit, "fil" | "fill" | "filll") && (unit == "mu") != is_mu;
        if wrong {
            self.warn_with_code(
                if is_mu {
                    "\\mkern/\\mskip spacing expects a mu unit"
                } else {
                    "\\kern/\\hskip spacing does not use a mu unit"
                },
                DiagnosticCode::ReaderInterpretation,
            );
        }
    }

    /// `\hspace{dimension}` or `\hspace*{dimension}` — horizontal space.
    fn parse_hspace<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        // Optional * after command name
        let input = input.strip_prefix('*').unwrap_or(input);
        let (input, _) = ws(input)?;
        let (rest, dim_str) = braced_text(input)?;
        // Parse dimension
        if let Ok((_, r)) = dimension::width(dim_str) {
            return Ok((rest, self.arena.push_node(CompactNode::Space(r))));
        }
        Ok((
            rest,
            self.arena.push_node(CompactNode::Space(Rational::zero())),
        ))
    }

    /// `\rule[lift]{width}{height}` — parse dimensions and emit a filled rectangle.
    fn parse_rule<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (input, lift) = if input.starts_with('[') {
            let end = input.find(']').ok_or_else(|| {
                nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
            })?;
            let lift_str = &input[1..end];
            let rest = &input[end + 1..];
            let lift = dimension::width(lift_str)
                .map(|(_, r)| r)
                .unwrap_or(Rational::zero());
            (rest, lift)
        } else {
            (input, Rational::zero())
        };
        // Required {width}
        let (input, _) = ws(input)?;
        let (input, width_str) = braced_text(input)?;
        let width = dimension::width(width_str)
            .map(|(_, r)| r)
            .unwrap_or(Rational::zero());

        // Required {height}
        let (input, _) = ws(input)?;
        let (input, height_str) = braced_text(input)?;
        let height = dimension::width(height_str)
            .map(|(_, r)| r)
            .unwrap_or(Rational::zero());

        Ok((
            input,
            self.arena.push_node(CompactNode::Rule {
                width,
                height,
                lift,
            }),
        ))
    }

    fn parse_extensible_arrow<'a>(
        &mut self,
        input: &'a str,
        arrow: char,
    ) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        // Optional below: \xrightarrow[below]{above}
        let (input, below) = if input.starts_with('[') {
            let (rest, ids) = self.parse_bracket_group(input)?;
            (rest, Some(ids))
        } else {
            (input, None)
        };
        let (input, above_id) = self.parse_required_group(input)?;

        let arrow_sid = self.push_char_str(arrow);
        let base_id = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Relation, arrow_sid));

        match below {
            Some(below_ids) => {
                let under_id = self.flatten_single(&below_ids);
                Ok((
                    input,
                    self.arena.push_node(CompactNode::UnderOver {
                        base: base_id,
                        under: under_id,
                        over: above_id,
                        movable_limits: false,
                    }),
                ))
            },
            None => Ok((
                input,
                self.arena.push_node(CompactNode::Overscript {
                    base: base_id,
                    over: above_id,
                    movable_limits: false,
                }),
            )),
        }
    }

    fn parse_substack<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;

        let mut cells: Vec<SmallVec<[NodeId; 8]>> = Vec::new();
        let mut rest = input;
        let (r, first) = self.parse_table_cell(rest)?;
        cells.push(first);
        rest = r;
        loop {
            let saved = rest;
            match parse_row_separator(rest, false) {
                Ok((after_sep, _)) => {
                    let (r, cell) = self.parse_table_cell(after_sep)?;
                    cells.push(cell);
                    rest = r;
                },
                Err(nom::Err::Failure(e)) => return Err(nom::Err::Failure(e)),
                Err(_) => {
                    rest = saved;
                    break;
                },
            }
        }

        let (input, _) = ws(rest)?;
        let (input, _) = char('}')(input)?;

        let mut table_rows: Vec<Vec<SmallVec<[NodeId; 8]>>> =
            cells.into_iter().map(|cell| vec![cell]).collect();
        self.apply_table_cell_style(&mut table_rows, 2);
        Ok((
            input,
            self.build_array_with_spacing(
                &[ColumnAlign::Center],
                table_rows,
                50,
                false,
                0,
                0,
                false,
            ),
        ))
    }

    /// Parse `\big`, `\Bigl`, `\biggr`, `\Biggm`, and the rest of the family.
    ///
    /// The delimiter becomes a `Scaled` symbol. In TeX, `\bigl` is
    /// `\mathopen{\big…}`, `\bigr` is `\mathclose`, and `\bigm` is
    /// `\mathrel`, so those suffixes wrap the scaled symbol in the matching
    /// `MathAtom`. Plain `\big` stays a bare `Scaled` node, which the renderer
    /// treats as an ordinary atom, as TeX does.
    #[inline(never)]
    fn parse_big_delim<'a>(&mut self, input: &'a str, name: &str) -> IResult<&'a str, NodeId> {
        let (size, class) = match name.as_bytes().last() {
            Some(b'l' | b'r' | b'm') => name.split_at(name.len() - 1),
            _ => (name, ""),
        };
        let factor = crate::ast::BIG_DELIM_SIZES
            .iter()
            .find(|big| big.command == size)
            .map_or(Rational::new(6, 5), |big| big.scale);
        let atom_type = match class {
            "l" => Some(MathAtomType::Open),
            "r" => Some(MathAtomType::Close),
            "m" => Some(MathAtomType::Rel),
            _ => None,
        };
        let (input, _) = ws(input)?;
        let (input, delim_id) = self.parse_big_delim_arg(input)?;
        // TeX sets an element that is no delimiter in its own size. (An infix
        // fraction command divides no list from here.)
        if !self.is_infix_marker_id(delim_id)
            && !matches!(
                self.arena.node(delim_id),
                CompactNode::Symbol(SymbolKind::Open | SymbolKind::Close | SymbolKind::Fence, _)
            )
        {
            return Ok((input, delim_id));
        }
        let scaled = self.arena.push_node(CompactNode::Scaled {
            factor,
            content: delim_id,
        });
        let id = match atom_type {
            Some(atom_type) => self.arena.push_node(CompactNode::MathAtom {
                atom_type,
                content: scaled,
            }),
            None => scaled,
        };
        Ok((input, id))
    }

    /// Parse the delimiter after a `\big`-family command. It accepts exactly
    /// what `\left` accepts, and records the delimiter as an opening, closing
    /// or fence symbol. A named delimiter keeps the class of its command, so
    /// `\lvert` stays an opening bar.
    #[inline(never)]
    fn parse_big_delim_arg<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let parsed = self.parse_delimiter_into(input).and_then(|(rest, sid)| {
            let mut chars = self.arena.str_val(sid).chars();
            let delimiter = match (chars.next(), chars.next()) {
                (None, _) => true,
                (Some(ch), None) => crate::unicode::symbols::is_tex_delimiter(ch),
                _ => false,
            };
            if delimiter {
                Ok((rest, sid))
            } else {
                // TeX and MathJax reject `\big+`, `\big&` or `\big\alpha`.
                Err(nom::Err::Error(nom::error::Error::new(
                    input,
                    nom::error::ErrorKind::Char,
                )))
            }
        });
        let (rest, sid) = match parsed {
            Ok(parsed) => parsed,
            // TeX rejects a command that is not a delimiter here. Keep reading
            // it as an ordinary element instead, without the size.
            // parse_element (not parse_command) consumes the scripts and body
            // of an n-ary operator.
            Err(nom::Err::Error(_)) if input.starts_with('\\') => {
                let element_input = input;
                let result = self.parse_element(input);
                if let Ok((rest, id)) = result {
                    self.record_element_range(element_input, rest, id);
                }
                return result;
            },
            Err(err) => return Err(err),
        };
        let delim = self.arena.str_val(sid);
        let named_kind = input.strip_prefix('\\').and_then(|cmd| {
            let end = cmd
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(cmd.len());
            let name = &cmd[..end];
            match lookup_command(name) {
                Some((ch, kind)) => delim.starts_with(ch).then_some(kind),
                None => crate::latex::packages::lookup_package_symbol(name)
                    .filter(|&(text, _)| text == delim)
                    .map(|(_, kind)| kind),
            }
        });
        let kind = match (named_kind, delim.chars().next()) {
            (Some(kind), _) => kind,
            (None, Some('(' | '[' | '{')) => SymbolKind::Open,
            (None, Some(')' | ']' | '}')) => SymbolKind::Close,
            // A raw bar is a fence, as in `\left|`, whatever its table class.
            (None, Some('|' | '\u{2016}') | None) => SymbolKind::Fence,
            (None, Some(ch)) => crate::unicode::symbols::symbol_kind(ch),
        };
        let kind = match kind {
            SymbolKind::Open | SymbolKind::Close => kind,
            _ => SymbolKind::Fence,
        };
        Ok((rest, self.arena.push_node(CompactNode::Symbol(kind, sid))))
    }

    fn parse_color_discard<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, color_str) = self.parse_color_arg(input)?;
        let color_sid = self.arena.push_str(&color_str);
        // \color{X}{content} — if followed by braced group, parse just that group.
        // Otherwise, parse remaining elements but stop at cell/row/env boundaries
        // to avoid consuming past table structure (e.g., \\, &, \end).
        let (input, _) = ws(input)?;
        if input.starts_with('{') {
            let (input, content_id) = self.parse_braced_group(input)?;
            Ok((
                input,
                self.arena.push_node(CompactNode::Color {
                    color: color_sid,
                    content: content_id,
                }),
            ))
        } else {
            let (rest, ids) = self.color_switch_run(color_sid, input)?;
            if ids.is_empty() {
                // A switch at the end of its list colors nothing and adds no
                // atom (`a+\color{red}`: the `+` is ordinary, as last).
                return Ok((
                    rest,
                    self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
                ));
            }
            Ok((rest, self.color_switch_node(color_sid, &ids)))
        }
    }

    /// A line break (`at` is its source after the first backslash: `\`,
    /// `newline` or `cr`) in a `\sideset` group, which amsmath sets in a
    /// box. TeX draws nothing for `\newline` there, nor for `\\` outside a
    /// table; `\\` in a table cell reaches the alignment from inside the box,
    /// and `\cr` is misplaced anywhere, both errors in TeX. Strict mode
    /// rejects those; otherwise it stays a line break, with a warning, at any
    /// depth in the group.
    #[cold]
    #[inline(never)]
    fn sideset_line_break(&mut self, at: &str) -> NodeId {
        // With its backslash.
        let span = self.source_span_of_command(at);
        let error = match at {
            "cr" => Some("\\cr in \\sideset is misplaced"),
            "newline" => None,
            _ if self.table_cells > 0 => {
                Some("a line break in a table cell and a \\sideset group ends neither line nor row")
            },
            _ => None,
        };
        if let Some(message) = error
            && !self.lenient
        {
            if self.recovery_context == RecoveryContext::UserSource && self.abort.is_none() {
                self.abort = Some(Error::LatexParse {
                    message: message.to_owned(),
                    span,
                });
            }
        } else {
            let message = match error {
                // TeX stops here; recovered, the break stays.
                Some(error) => format!("{error}; the line break in \\sideset is kept"),
                None => "a line break in \\sideset has no line to end; TeX draws nothing for it"
                    .to_owned(),
            };
            self.push_diagnostic_with_code(
                Diagnostic {
                    kind: DiagnosticKind::Warning,
                    message,
                    span,
                },
                DiagnosticCode::ReaderInterpretation,
            );
        }
        self.arena.push_node(CompactNode::Newline)
    }

    /// Read the elements a `\color` switch is in force over: the rest of the
    /// list, up to a cell, row or environment boundary. In a fence's own list
    /// it also stops at a `\middle`, which must stay the fence's child, and
    /// records the color so that the fence resumes it after the delimiter.
    fn color_switch_run<'a>(
        &mut self,
        color_sid: StrId,
        input: &'a str,
    ) -> IResult<&'a str, SmallVec<[NodeId; 8]>> {
        let mut ids: SmallVec<[NodeId; 8]> = SmallVec::new();
        let mut rest = input;
        loop {
            self.ensure_node_budget(rest)?;
            let (r, _) = ws(rest)?;
            rest = r;
            if self.fence_list && strip_control_word(rest, "middle").is_some() {
                // A switch read inside this one (`\color{red} a
                // \color{blue} b \middle|`) stopped here first: it is the
                // one in force.
                let at = self.place(rest);
                if self.color_at_middle.is_none_or(|(_, inner)| inner != at) {
                    self.color_at_middle = Some((color_sid, at));
                }
                break;
            }
            if rest.is_empty()
                || rest.starts_with('&')
                || rest.starts_with("\\\\")
                || strip_control_word(rest, "end").is_some()
                || strip_control_word(rest, "right").is_some()
                || rest.starts_with('}')
            {
                break;
            }
            let element_input = rest;
            match self.parse_element(rest) {
                Ok((r, id)) => {
                    self.record_element_range(element_input, r, id);
                    self.push_element(&mut ids, id);
                    rest = r;
                },
                Err(nom::Err::Failure(e)) => return Err(nom::Err::Failure(e)),
                Err(_) => break,
            }
        }
        Ok((rest, ids))
    }

    /// The node for the elements `ids` of a `\color` switch.
    fn color_switch_node(&mut self, color_sid: StrId, ids: &[NodeId]) -> NodeId {
        // `\color` opens no group: like a font declaration, it splits
        // around an infix fraction command, which divides the enclosing
        // list (`a \color{red} b \over c` is `\frac{a\color{red}b}{c}`,
        // as in TeX and KaTeX), the color in force on both sides as in TeX
        // (KaTeX colors only the numerator side). A switch or declaration
        // read inside this one has already split its own run: splice its
        // row so the command divides this list, not that run alone.
        let ids = self.flatten_infix_marker_rows(SmallVec::from_slice(ids));
        let color = self.arena.str_val(color_sid).to_owned();
        self.split_scope_at_infix(&ids, |this, run| {
            // As in `\textcolor`: `\color{red}\sum` is the same symbol.
            let content = this.flatten_single(run);
            let content = this.color_content(content, &color);
            this.arena.push_node(CompactNode::Color {
                color: color_sid,
                content,
            })
        })
    }

    /// The content of a color. An operator alone in the group is the symbol: no
    /// operand belongs to it. (Text that names no color is dropped from LaTeX
    /// output, and the group with it.)
    fn color_content(&mut self, content: NodeId, color: &str) -> NodeId {
        let named = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'#' | b'!');
        if !color.is_empty()
            && color.bytes().all(named)
            && let Some(op) = self.lone_operator(content)
        {
            let sid = self.push_char_str(op);
            let symbol = CompactNode::Symbol(SymbolKind::LargeOp, sid);
            return self.arena.push_node(symbol);
        }
        content
    }

    /// A symbol in braces without spaces, as in `1{,}000` and `a{=}b`.
    #[inline(never)]
    fn ordinary_symbol(&mut self, rest: &str, base: NodeId) -> NodeId {
        let CompactNode::Symbol(
            SymbolKind::Punctuation | SymbolKind::BinaryOp | SymbolKind::Relation,
            _,
        ) = *self.arena.node(base)
        else {
            return base;
        };
        // The writer braces the base of a script.
        let scripts = &rest[skip_ws_bytes(rest.as_bytes())..];
        if self.script_marker_at(scripts).is_some() {
            return base;
        }
        let ordinary = self.arena.push_node(CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content: base,
        });
        self.grouped_operator = Some((ordinary, base));
        ordinary
    }

    /// Braces around an operator alone make an ordinary atom, without the space
    /// an operator has, before or after it (`a{\sum}`).
    fn ordinary_operator(&mut self, rest: &str, base: NodeId) -> Option<NodeId> {
        self.lone_operator(base)?;
        let scripts = &rest[skip_ws_bytes(rest.as_bytes())..];
        if starts_limit_modifier(scripts) || self.script_marker_at(scripts).is_some() {
            return None;
        }
        let ordinary = self.arena.push_node(CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content: base,
        });
        self.grouped_operator = Some((ordinary, base));
        Some(ordinary)
    }

    /// A brace group around one atom of another class than ordinary, as an
    /// ordinary atom: TeX spaces `a{\sum x}b`, `a{-}^2b` and
    /// `a{\left(x\right)}b` as it spaces `a{x}b` (see
    /// [`crate::ast::atoms::braces_make_ordinary`]). A limit control after the
    /// group is left to the operator, as before.
    fn ordinary_group(&mut self, rest: &str, base: NodeId) -> Option<NodeId> {
        // A list with dots in braces stays a group where it would open, as
        // amsmath sets `\cdots` by the token after it (`{{}\cdots}` is
        // narrower than `{}\cdots`; see `normalize::open_lone_group`).
        if let CompactNode::Row(span) = *self.arena.node(base) {
            // An operator ends its body at U+2061 (`{\sum⁡}`): the braces
            // still make the pair one ordinary atom, as they make the
            // operator alone.
            if let [operator, apply] = *self.arena.children(span)
                && matches!(*self.arena.node(apply), CompactNode::Symbol(_, sid)
                    if self.arena.str_val(sid) == "\u{2061}")
                && crate::ast::normalize::trailing_operator(&self.arena, operator).is_some()
                && crate::ast::atoms::braces_make_ordinary(&self.arena, operator)
                && !starts_limit_modifier(&rest[skip_ws_bytes(rest.as_bytes())..])
                && !(crate::ast::atoms::braced_base_takes_scripts(&self.arena, operator)
                    && self.scripts_follow(rest))
            {
                return Some(self.arena.push_node(CompactNode::MathAtom {
                    atom_type: MathAtomType::Ord,
                    content: base,
                }));
            }
            if self.arena.children(span).iter().any(|&id| {
                matches!(*self.arena.node(id), CompactNode::Symbol(_, sid)
                    if matches!(self.arena.str_val(sid), "\u{22EF}" | "\u{2026}"))
            }) {
                self.arena.mark_dotted_group(base);
            }
            return None;
        }
        if !crate::ast::atoms::braces_make_ordinary(&self.arena, base)
            || starts_limit_modifier(&rest[skip_ws_bytes(rest.as_bytes())..])
        {
            return None;
        }
        if crate::ast::atoms::braced_base_takes_scripts(&self.arena, base)
            && self.scripts_follow(rest)
        {
            return None;
        }
        // Leading scripts in braces are a group, as `{{}_{1}\sum}` reads
        // (`\sideset` writes them so).
        if matches!(*self.arena.node(base), CompactNode::PreScripts { .. }) {
            let span = self.arena.push_children_deferred(&[base]);
            return Some(self.arena.push_node(CompactNode::Row(span)));
        }
        let ordinary = self.arena.push_node(CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content: base,
        });
        // A symbol in braces is a body as it is in `\sum{=}` (see
        // `grouped_body`).
        if matches!(*self.arena.node(base), CompactNode::Symbol(..)) {
            self.grouped_operator = Some((ordinary, base));
        }
        Some(ordinary)
    }

    /// The body of an operator: braces around it only delimit it.
    fn nary_body(&self, body: NodeId) -> NodeId {
        match self.grouped_operator {
            Some((ordinary, operator)) if ordinary == body => operator,
            _ => body,
        }
    }

    /// The body of an operator that is a group around an atom of another
    /// class (`\sum{\to}`, `\sum{\,}`): an ordinary atom, as TeX sets it,
    /// under scripts too (`\int{=}_1`, `\int{>_a}'`).
    fn grouped_body(&mut self, source: &str, body: NodeId) -> NodeId {
        if crate::ast::atoms::braced_body_is_ordinary(&self.arena, body)
            && source.trim_start().starts_with('{')
        {
            return self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Ord,
                content: body,
            });
        }
        body
    }

    /// The operator of an n-ary node without scripts, placement or operand.
    fn lone_operator(&self, id: NodeId) -> Option<char> {
        match *self.arena.node(id) {
            CompactNode::Nary {
                op,
                sub,
                sup,
                body,
                limits: LimitStyle::Default,
            } if !sub.is_some() && !sup.is_some() && self.is_empty_row(body) => Some(op),
            _ => None,
        }
    }

    fn parse_textcolor<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, color_str) = self.parse_color_arg(input)?;
        let color_sid = self.arena.push_str(&color_str);
        let (input, content_id) = self.parse_required_group(input)?;
        let content_id = self.color_content(content_id, &color_str);
        Ok((
            input,
            self.arena.push_node(CompactNode::Color {
                color: color_sid,
                content: content_id,
            }),
        ))
    }

    /// Parse a color argument for `\color`/`\textcolor`: either an optional
    /// model `[model]{spec}` or a plain `{name}` (which may be an xcolor
    /// mixing expression or user-defined color). Returns the resolved color
    /// string ready for the renderer (named CSS colors are kept verbatim;
    /// anything computed becomes `#rrggbb`).
    fn parse_color_arg<'a>(&mut self, input: &'a str) -> IResult<&'a str, String> {
        let (input, _) = ws(input)?;
        if input.starts_with('[') {
            let (input, _) = char('[')(input)?;
            let (input, model) = take_while(|c: char| c != ']')(input)?;
            let (input, _) = char(']')(input)?;
            let (input, _) = ws(input)?;
            let (input, spec) = braced_text(input)?;
            let resolved = crate::css_colors::resolve_color_model(model.trim(), spec.trim())
                .map(crate::css_colors::rgb_to_hex)
                .unwrap_or_else(|| self.resolve_color(spec));
            Ok((input, resolved))
        } else {
            let (input, name) = braced_text(input)?;
            Ok((input, self.resolve_color(name)))
        }
    }

    /// Parse a colortbl color argument: an optional `[model]{spec}` or plain
    /// `{name}`, followed by up to two optional `[overhang]` arguments (used by
    /// `\rowcolor`/`\cellcolor`/`\columncolor`), which are parsed and ignored.
    /// Returns the resolved, renderer-ready color string.
    fn parse_colortbl_color<'a>(&mut self, input: &'a str) -> IResult<&'a str, String> {
        let (mut rest, color) = self.parse_color_arg(input)?;
        // Discard up to two trailing optional overhang args, e.g. `[2pt][3pt]`.
        for _ in 0..2 {
            let (r, _) = ws(rest)?;
            match r
                .strip_prefix('[')
                .and_then(|s| s.find(']').map(|e| &s[e + 1..]))
            {
                Some(after) => rest = after,
                None => break,
            }
        }
        Ok((rest, color))
    }

    /// `\definecolor{name}{model}{spec}` / `\providecolor{...}` — register a
    /// user-defined named color. Produces no visible output.
    fn parse_definecolor<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (input, name) = braced_text(input)?;
        let (input, _) = ws(input)?;
        let (input, model) = braced_text(input)?;
        let (input, _) = ws(input)?;
        let (input, spec) = braced_text(input)?;
        if let Some(rgb) = crate::css_colors::resolve_color_model(model.trim(), spec.trim()) {
            self.colors.insert(trim_tex_text(name).to_string(), rgb);
        } else {
            self.warn_with_code(
                format!("invalid color definition for {name:?} in model {model:?}; the definition was ignored"),
                DiagnosticCode::ReaderInterpretation,
            );
        }
        Ok((
            input,
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
        ))
    }

    /// `\colorlet{name}{colorexpr}` — define `name` as the (possibly mixed)
    /// color expression. Produces no visible output.
    fn parse_colorlet<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (input, name) = braced_text(input)?;
        let (input, _) = ws(input)?;
        let (input, expr) = braced_text(input)?;
        // xcolor draws an unfilled colored frame by saving the surrounding
        // ink and restoring it inside the fbox. The saved ink can come from
        // outside this fragment, so it has no RGB value to register here.
        if expr.trim() == "."
            && let Some(args) = input.trim_start().strip_prefix(r"\textcolor")
            && let Ok((body, frame)) = self.parse_color_arg(args)
            && let Some((rest, math)) = restored_frame_body(body, name)
        {
            let (_, content) = self.parse_required_group(math)?;
            let border_color = self.arena.push_str(&frame);
            return Ok((
                rest,
                self.arena.push_node(CompactNode::Boxed {
                    content,
                    bg_color: StrId::EMPTY,
                    border_color,
                    shape: BoxShape::Framed,
                }),
            ));
        }
        if let Some(rgb) = self.resolve_color_rgb(expr) {
            self.colors.insert(trim_tex_text(name).to_string(), rgb);
        }
        Ok((
            input,
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
        ))
    }

    /// Resolve a color token into a renderer-ready string. Plain named CSS
    /// colors are kept verbatim (for round-trip stability); user-defined
    /// colors and xcolor mixing expressions resolve to `#rrggbb`.
    fn resolve_color(&self, token: &str) -> String {
        let token = trim_tex_text(token);
        if token == "." {
            return "currentcolor".to_owned();
        }
        if token.contains('!') {
            return self
                .resolve_color_rgb(token)
                .map(crate::css_colors::rgb_to_hex)
                .unwrap_or_else(|| token.to_string());
        }
        if let Some(rgb) = self.colors.get(token) {
            return crate::css_colors::rgb_to_hex(*rgb);
        }
        token.to_string()
    }

    /// Resolve a color token (xcolor expression, user color, named CSS color,
    /// hex, or `rgb(...)`) into RGB bytes.
    fn resolve_color_rgb(&self, token: &str) -> Option<[u8; 3]> {
        let token = trim_tex_text(token);
        if token.contains('!') {
            return self.resolve_color_expr(token);
        }
        self.resolve_color_base(token)
    }

    /// Resolve a single (non-mixed) color reference to RGB bytes.
    fn resolve_color_base(&self, token: &str) -> Option<[u8; 3]> {
        let token = trim_tex_text(token);
        if let Some(rgb) = self.colors.get(token) {
            return Some(*rgb);
        }
        // A mixed-case name in an xcolor expression may come from dvipsnames
        // or the surrounding document. CSS lookup would fold its case.
        if token.bytes().all(|b| b.is_ascii_alphanumeric())
            && token.bytes().any(|b| b.is_ascii_uppercase())
        {
            return None;
        }
        crate::css_colors::resolve_named_or_hex(token)
    }

    /// Resolve an xcolor mixing expression: `a!p!b!q!c...` (left-associative).
    /// `a!p` is shorthand for `a!p!white`.
    fn resolve_color_expr(&self, expr: &str) -> Option<[u8; 3]> {
        let mut parts = expr.split('!');
        let mut cur = self.resolve_color_base(parts.next()?)?;
        while let Some(pct_s) = parts.next() {
            let pct: f64 = pct_s.trim().parse().ok()?;
            let other = match parts.next() {
                Some(name) => self.resolve_color_base(name)?,
                None => [255, 255, 255], // mix toward white
            };
            cur = crate::css_colors::mix_rgb(cur, other, pct);
        }
        Some(cur)
    }

    /// Color shorthand: `\blue{...}` or `\blue x` wraps following content in a Color node.
    fn parse_color_shorthand<'a>(
        &mut self,
        input: &'a str,
        color_name: &str,
    ) -> IResult<&'a str, NodeId> {
        let color_sid = self.arena.push_str(color_name);
        let (input, _) = ws(input)?;
        if input.starts_with('{') {
            let (input, content_id) = self.parse_braced_group(input)?;
            Ok((
                input,
                self.arena.push_node(CompactNode::Color {
                    color: color_sid,
                    content: content_id,
                }),
            ))
        } else {
            // Consume the next single token
            match self.parse_single_token(input) {
                Ok((rest, content_id)) => Ok((
                    rest,
                    self.arena.push_node(CompactNode::Color {
                        color: color_sid,
                        content: content_id,
                    }),
                )),
                Err(_) => {
                    self.check_node_limit();
                    // No content follows; just emit an empty node
                    let empty = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
                    Ok((
                        input,
                        self.arena.push_node(CompactNode::Color {
                            color: color_sid,
                            content: empty,
                        }),
                    ))
                },
            }
        }
    }

    /// Resolve a `\colorbox`/`\fcolorbox` color spec, honouring an optional
    /// `[model]` (`rgb`/`RGB`/`HTML`/`gray`/`cmyk`). Without a model the spec is
    /// resolved as a named/user/xcolor-expression color.
    fn resolve_box_color(&self, model: Option<&str>, spec: &str) -> String {
        match model {
            Some(m) => crate::css_colors::resolve_color_model(m.trim(), spec.trim())
                .map(crate::css_colors::rgb_to_hex)
                .unwrap_or_else(|| self.resolve_color(spec)),
            None => self.resolve_color(spec),
        }
    }

    /// `\rowcolors[cmds]{start}{odd}{even}` — capture alternating-row coloring
    /// for the next array/tabular. Produces no visible output.
    fn parse_rowcolors<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        // Optional `[commands]` argument (e.g. `\hline`); accepted and ignored.
        let input = if input.starts_with('[') {
            input.find(']').map(|e| &input[e + 1..]).unwrap_or(input)
        } else {
            input
        };
        let (input, _) = ws(input)?;
        let (input, start_s) = braced_text(input)?;
        let (input, odd) = self.parse_colortbl_color(input)?;
        let (input, even) = self.parse_colortbl_color(input)?;
        let start = start_s.trim().parse::<usize>().unwrap_or(1).max(1);
        self.rowcolors = Some((start, odd, even));
        Ok((
            input,
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
        ))
    }

    /// Extract per-column background colors from `>{\columncolor{c}}` prefixes in
    /// an array column spec, returning the spec with those `>{...}` (and any
    /// `<{...}`) groups removed plus a per-column color vector aligned to the
    /// alignment columns. Specs using `*{n}{...}` repetition are left untouched
    /// (column indices cannot be statically aligned) and yield no colors.
    fn extract_column_colors(&self, spec: &str) -> (String, Vec<Option<String>>) {
        if spec.contains('*') {
            return (spec.to_string(), Vec::new());
        }
        let bytes = spec.as_bytes();
        let mut i = 0usize;
        let mut cleaned = String::with_capacity(spec.len());
        let mut col_bg: Vec<Option<String>> = Vec::new();
        let mut pending: Option<String> = None;
        while i < bytes.len() {
            let c = bytes[i] as char;
            match c {
                'l' | 'c' | 'r' => {
                    cleaned.push(c);
                    col_bg.push(pending.take());
                    i += 1;
                },
                'p' | 'm' | 'b' => {
                    // Column with a {width} argument: copy the letter and the
                    // braced width verbatim.
                    cleaned.push(c);
                    col_bg.push(pending.take());
                    i += 1;
                    if let Some((after, inner)) = take_braced_at(spec, i) {
                        cleaned.push('{');
                        cleaned.push_str(inner);
                        cleaned.push('}');
                        i = after;
                    }
                },
                '>' => {
                    // `>{...}` pre-column directive: capture \columncolor, strip.
                    if let Some((after, inner)) = take_braced_at(spec, i + 1) {
                        if let Some(color) = self.columncolor_in(inner) {
                            pending = Some(color);
                        }
                        i = after;
                    } else {
                        cleaned.push(c);
                        i += 1;
                    }
                },
                '<' => {
                    // `<{...}` post-column directive: strip.
                    if let Some((after, _)) = take_braced_at(spec, i + 1) {
                        i = after;
                    } else {
                        cleaned.push(c);
                        i += 1;
                    }
                },
                '@' | '!' => {
                    // Inter-column material: keep verbatim.
                    cleaned.push(c);
                    i += 1;
                    if let Some((after, inner)) = take_braced_at(spec, i) {
                        cleaned.push('{');
                        cleaned.push_str(inner);
                        cleaned.push('}');
                        i = after;
                    }
                },
                _ => {
                    cleaned.push(c);
                    i += 1;
                },
            }
        }
        (cleaned, col_bg)
    }

    /// If `s` contains a `\columncolor{c}` / `\columncolor[model]{spec}`
    /// directive, return the resolved color string.
    fn columncolor_in(&self, s: &str) -> Option<String> {
        let after = s
            .find("\\columncolor")
            .map(|p| &s[p + "\\columncolor".len()..])?;
        let after = after.trim_start();
        // Optional [model]
        let (model, after) = if let Some(rest) = after.strip_prefix('[') {
            let end = rest.find(']')?;
            (Some(&rest[..end]), &rest[end + 1..])
        } else {
            (None, after)
        };
        let after = after.trim_start();
        let (_, spec) = super::capture_braced(after)?;
        Some(self.resolve_box_color(model, spec))
    }

    /// Apply captured `\rowcolors` and per-column `\columncolor` backgrounds to
    /// table `rows`, wrapping only cells that are not already explicitly colored
    /// (`\cellcolor`/`\rowcolor`). Consumes (clears) `self.rowcolors`.
    fn apply_table_colors(
        &mut self,
        rows: &mut [Vec<SmallVec<[NodeId; 8]>>],
        col_bg: &[Option<String>],
    ) {
        let rowcolors = self.rowcolors.take();
        if rowcolors.is_none() && col_bg.iter().all(Option::is_none) {
            return;
        }
        for (r, row) in rows.iter_mut().enumerate() {
            if self.check_node_limit() {
                return;
            }
            // Row-level alternating color (1-based row numbering).
            let row_color: Option<String> = rowcolors.as_ref().and_then(|(start, odd, even)| {
                let n = r + 1;
                if n < *start {
                    return None;
                }
                let c = if (n - start) % 2 == 0 { odd } else { even };
                if c.is_empty() { None } else { Some(c.clone()) }
            });
            for (col, cell) in row.iter_mut().enumerate() {
                if self.check_node_limit() {
                    return;
                }
                if self.cell_is_boxed(cell) {
                    continue; // already colored by \cellcolor/\rowcolor
                }
                let color = col_bg
                    .get(col)
                    .and_then(|c| c.clone())
                    .or_else(|| row_color.clone());
                if let Some(color) = color
                    && !color.is_empty()
                {
                    *cell = self.wrap_cell_bg(std::mem::take(cell), &color);
                }
            }
        }
    }

    /// Whether a parsed cell is already a single background-`Boxed` node.
    fn cell_is_boxed(&self, cell: &SmallVec<[NodeId; 8]>) -> bool {
        cell.len() == 1
            && matches!(
                *self.arena.node(cell[0]),
                CompactNode::Boxed { bg_color, .. } if !self.arena.str_val(bg_color).is_empty()
            )
    }

    /// If `id` resolves to a node carrying exactly one character (a `Symbol` or
    /// single-char `Identifier`, possibly wrapped in a one-child `Row`), return
    /// that char. Used by `\centernot` to look up a precomposed negation.
    fn node_single_char(&self, id: NodeId) -> Option<char> {
        match *self.arena.node(id) {
            CompactNode::Symbol(_, sid) | CompactNode::Identifier(sid) => {
                let s = self.arena.str_val(sid);
                let mut it = s.chars();
                let c = it.next()?;
                it.next().is_none().then_some(c)
            },
            CompactNode::Row(span) => {
                let kids = self.arena.children(span);
                if kids.len() == 1 {
                    let k = kids[0];
                    self.node_single_char(k)
                } else {
                    None
                }
            },
            _ => None,
        }
    }

    /// Parse a paired-delimiter command body: an optional `*` (auto-size, a
    /// no-op here) followed by a single required group, wrapped in a
    /// [`CompactNode::Fenced`] with the given open/close delimiters.
    fn parse_paired_delim<'a>(
        &mut self,
        input: &'a str,
        open: &str,
        close: &str,
    ) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let input = input.strip_prefix('*').unwrap_or(input);
        let (input, arg_id) = self.parse_required_group(input)?;
        let open_sid = self.arena.push_str(open);
        let close_sid = self.arena.push_str(close);
        let content = self.fence_body(&[arg_id]);
        Ok((
            input,
            self.arena.push_node(CompactNode::Fenced {
                open: open_sid,
                close: close_sid,
                content,
            }),
        ))
    }

    /// `\DeclarePairedDelimiter\cmd{open}{close}` (or `{\cmd}` form) — register a
    /// user paired delimiter so `\cmd{x}` / `\cmd*{x}` auto-scale `open x close`.
    fn parse_declare_paired_delim<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let empty = |me: &mut Self| me.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
        let mut rest = input.trim_start();
        // Command name: `{\name}` or `\name`.
        let name = if rest.starts_with('{') {
            match super::capture_braced(rest) {
                Some((r, inner)) => {
                    rest = r;
                    inner.trim().trim_start_matches('\\').to_string()
                },
                None => return Ok((input, empty(self))),
            }
        } else if let Some(after) = rest.strip_prefix('\\') {
            let len = after.bytes().take_while(u8::is_ascii_alphabetic).count();
            if len == 0 {
                return Ok((input, empty(self)));
            }
            let n = after[..len].to_string();
            rest = &after[len..];
            n
        } else {
            return Ok((input, empty(self)));
        };
        // Skip optional `[...]` groups (xparse arg-count / default-arg specs).
        loop {
            let t = rest.trim_start();
            match t
                .strip_prefix('[')
                .and_then(|r| r.find(']').map(|e| &r[e + 1..]))
            {
                Some(after) => rest = after,
                None => {
                    rest = t;
                    break;
                },
            }
        }
        // `{open}{close}` delimiter groups.
        let Some((rest, open)) = super::capture_braced(rest) else {
            return Ok((rest, empty(self)));
        };
        let Some((rest, close)) = super::capture_braced(rest) else {
            return Ok((rest, empty(self)));
        };
        self.paired_delims
            .insert(name, (delim_to_glyph(open), delim_to_glyph(close)));
        Ok((rest, empty(self)))
    }

    /// `\colorbox{color}{content}` or `\colorbox[model]{spec}{content}` —
    /// consume an optional color model and the color arg, emit content in a
    /// colored box.
    fn parse_colorbox<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (input, model) = parse_optional_model(input)?;
        let (input, _) = ws(input)?;
        let (input, color) = braced_text(input)?;
        let (input, content_id) = self.parse_colorbox_body(input)?;
        let content_id = self.color_content(content_id, color);
        let bg_color = self.resolve_box_color(model.as_deref(), color);
        let bg_sid = self.arena.push_str(&bg_color);
        let border_sid = self.arena.push_str("");
        Ok((
            input,
            self.arena.push_node(CompactNode::Boxed {
                content: content_id,
                bg_color: bg_sid,
                border_color: border_sid,
                shape: BoxShape::Padded,
            }),
        ))
    }

    /// `\fcolorbox{framecolor}{bgcolor}{content}` or
    /// `\fcolorbox[frame-model]{frame}[bg-model]{bg}{content}` — consume one
    /// optional color model before each color. With no second model, the first
    /// model applies to both colors as in xcolor.
    fn parse_fcolorbox<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (input, frame_model) = parse_optional_model(input)?;
        let (input, _) = ws(input)?;
        let (input, frame_color) = braced_text(input)?;
        let (input, _) = ws(input)?;
        let (input, bg_model) = parse_optional_model(input)?;
        let (input, _) = ws(input)?;
        let (input, bg_color) = braced_text(input)?;
        let (input, content_id) = self.parse_colorbox_body(input)?;
        let content_id = self.color_content(content_id, bg_color);
        let bg = self.resolve_box_color(bg_model.as_deref().or(frame_model.as_deref()), bg_color);
        let frame = self.resolve_box_color(frame_model.as_deref(), frame_color);
        let bg_sid = self.arena.push_str(&bg);
        let border_sid = self.arena.push_str(&frame);
        Ok((
            input,
            self.arena.push_node(CompactNode::Boxed {
                content: content_id,
                bg_color: bg_sid,
                border_color: border_sid,
                shape: BoxShape::Framed,
            }),
        ))
    }

    /// `\raisebox{dimension}[height][depth]{content}` — shift content vertically.
    fn parse_raisebox<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (rest, dim_str) = braced_text(input)?;
        let shift = dimension::width(dim_str)
            .map(|(_, r)| r)
            .unwrap_or_else(|_| Rational::zero());

        let (rest, _) = ws(rest)?;
        let (rest, height) = if rest.starts_with('[') {
            self.parse_optional_dimension_bracket(rest)?
        } else {
            (rest, None)
        };
        let (rest, _) = ws(rest)?;
        let (rest, depth) = if rest.starts_with('[') {
            self.parse_optional_dimension_bracket(rest)?
        } else {
            (rest, None)
        };
        let (rest, content) = self.parse_box_text(rest)?;
        Ok((
            rest,
            self.arena.push_node(CompactNode::RaiseBox {
                shift,
                height: height.unwrap_or_else(Rational::zero),
                depth: depth.unwrap_or_else(Rational::zero),
                extents: u8::from(height.is_some()) | (u8::from(depth.is_some()) << 1),
                content,
            }),
        ))
    }

    fn parse_optional_dimension_bracket<'a>(
        &mut self,
        input: &'a str,
    ) -> IResult<&'a str, Option<Rational>> {
        let (input, _) = char('[')(input)?;
        let end = input.find(']').ok_or_else(|| {
            nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
        })?;
        let dim_str = &input[..end];
        let rest = &input[end + 1..];
        let dim = dimension::width(dim_str).map(|(_, r)| r).ok();
        Ok((rest, dim))
    }

    /// `\verb|...|` or `\verb*|...|` — verbatim text between delimiters.
    fn parse_verb<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // The delimiter is the first non-space character after \verb or \verb*
        let input = input.strip_prefix('*').unwrap_or(input);
        let mut chars = input.chars();
        let delim = chars.next().ok_or_else(|| {
            nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
        })?;
        let after_delim = &input[delim.len_utf8()..];
        // Find matching closing delimiter
        if let Some(end) = after_delim.find(delim) {
            let text = &after_delim[..end];
            let rest = &after_delim[end + delim.len_utf8()..];
            let sid = self.arena.push_str(text);
            Ok((
                rest,
                self.arena
                    .push_node(CompactNode::Text(TextStyle::Monospace, sid)),
            ))
        } else {
            // No closing delimiter found; consume to end
            let sid = self.arena.push_str(after_delim);
            Ok((
                "",
                self.arena
                    .push_node(CompactNode::Text(TextStyle::Monospace, sid)),
            ))
        }
    }

    /// Parse font declarations as runs in the enclosing list. Switching
    /// fonts at the same brace level does not introduce a new TeX group.
    fn parse_old_font_switch<'a>(
        &mut self,
        input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        let style = legacy_font_style(name).expect("legacy font command");
        let (input, _) = ws(input)?;
        let (rest, ids) = self.parse_font_scope(input, style)?;
        Ok((rest, self.flatten_single(&ids)))
    }

    /// Parse the expression controlled by an old-style font declaration. This
    /// is deliberately separate from `parse_node_list`: table/environment
    /// sentinels such as `\end` are valid input to the outer parser but must
    /// terminate a declaration before they are interpreted as ordinary
    /// commands.
    fn parse_font_scope<'a>(
        &mut self,
        input: &'a str,
        mut style: TextStyle,
    ) -> IResult<&'a str, SmallVec<[NodeId; 8]>> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err(self.structural_limit(input));
        }
        self.depth += 1;
        let result = (|| {
            let mut ids = SmallVec::new();
            let mut run = SmallVec::new();
            let mut rest = input;
            loop {
                self.ensure_node_budget(rest)?;
                rest = ws(rest)?.0;
                if is_table_boundary(rest)
                    || rest.starts_with('}')
                    || is_cr_row_separator(rest)
                    || strip_control_word(rest, "right").is_some()
                    || strip_control_word(rest, "middle").is_some()
                {
                    break;
                }
                if let Some((after, next_style)) = legacy_font_declaration(rest) {
                    if next_style != style {
                        self.flush_font_run(style, &mut run, &mut ids);
                        style = next_style;
                    }
                    rest = after;
                    continue;
                }
                let previous_arrays = self.arrays_built;
                let element_input = rest;
                let (after, id) = self.parse_element(rest)?;
                self.record_element_range(element_input, after, id);
                if previous_arrays != self.arrays_built {
                    self.flush_font_run(style, &mut run, &mut ids);
                    ids.push(self.font_argument_with_table(style, id));
                } else if self.is_infix_marker_id(id) {
                    // The fraction belongs to the enclosing list; the font
                    // remains in force for the denominator after the marker.
                    self.flush_font_run(style, &mut run, &mut ids);
                    ids.push(id);
                } else {
                    self.push_element(&mut run, id);
                }
                rest = after;
            }
            self.flush_font_run(style, &mut run, &mut ids);
            Ok((rest, ids))
        })();
        self.depth -= 1;
        result
    }

    fn font_argument_with_table(&mut self, style: TextStyle, id: NodeId) -> NodeId {
        // This transformation walks the newly parsed argument before the
        // public reader performs its final tree validation.
        if let Err(error) =
            crate::ast::check_compact_depth(&self.arena, id, 0, crate::ast::MAX_AST_DEPTH)
        {
            self.abort = Some(error);
            return id;
        }
        self.font_node_outside_tables(style, id)
    }

    /// Called only for an argument in which the parser actually built an
    /// alignment. Most font runs can be wrapped without walking their AST.
    fn contains_table(&self, id: NodeId) -> bool {
        let node = self.arena.node(id);
        matches!(node, CompactNode::Array { .. })
            || crate::ast::compact_children(&self.arena, node)
                .into_iter()
                .any(|child| self.contains_table(child))
    }

    fn flush_font_run(
        &mut self,
        style: TextStyle,
        run: &mut SmallVec<[NodeId; 8]>,
        out: &mut SmallVec<[NodeId; 8]>,
    ) {
        if !run.is_empty() {
            let span = self.arena.push_children_deferred(run);
            out.push(self.arena.push_node(CompactNode::Styled(style, span)));
            run.clear();
        }
    }

    fn font_row_outside_tables(&mut self, style: TextStyle, span: NodeSpan) -> NodeSpan {
        let children: SmallVec<[NodeId; 8]> = self.arena.children(span).into();
        let mut output = SmallVec::new();
        let mut run = SmallVec::new();
        for child in children {
            if self.contains_table(child)
                || matches!(self.arena.node(child), CompactNode::Middle(_))
            {
                self.flush_font_run(style, &mut run, &mut output);
                output.push(self.font_node_outside_tables(style, child));
            } else if matches!(
                self.arena.node(child),
                CompactNode::SizeScale(_) | CompactNode::StyleSwitch(_)
            ) {
                // It applies to the tables and the later runs too.
                self.flush_font_run(style, &mut run, &mut output);
                output.push(child);
            } else {
                run.push(child);
            }
        }
        self.flush_font_run(style, &mut run, &mut output);
        self.arena.push_children_deferred(&output)
    }

    /// Arrays establish new math lists. Preserve the enclosing font in each
    /// other positional child, keeping consecutive styled siblings together.
    fn font_node_outside_tables(&mut self, style: TextStyle, id: NodeId) -> NodeId {
        if !id.is_some() {
            return id;
        }
        let mut node = *self.arena.node(id);
        if matches!(node, CompactNode::Array { .. } | CompactNode::Middle(_)) {
            return id;
        }
        if !self.contains_table(id) {
            let span = self.arena.push_children_deferred(&[id]);
            return self.arena.push_node(CompactNode::Styled(style, span));
        }
        let children: &mut [&mut NodeId] = match &mut node {
            CompactNode::Row(span) | CompactNode::Fenced { content: span, .. } => {
                *span = self.font_row_outside_tables(style, *span);
                &mut []
            },
            CompactNode::Styled(local, span) => {
                let span = self.font_row_outside_tables(*local, *span);
                return self.arena.push_node(CompactNode::Row(span));
            },
            CompactNode::Fraction { num, den, .. } => &mut [num, den],
            CompactNode::Subscript { base, sub }
            | CompactNode::Superscript { base, sup: sub }
            | CompactNode::Underscript {
                base, under: sub, ..
            }
            | CompactNode::Overscript {
                base, over: sub, ..
            } => &mut [base, sub],
            CompactNode::SubSup { base, sub, sup }
            | CompactNode::PreScripts {
                base,
                pre_sub: sub,
                pre_sup: sup,
            }
            | CompactNode::UnderOver {
                base,
                under: sub,
                over: sup,
                ..
            } => &mut [base, sub, sup],
            CompactNode::Root { radicand, index } => &mut [radicand, index],
            CompactNode::Nary { sub, sup, body, .. } => &mut [sub, sup, body],
            CompactNode::MathChoice {
                display,
                text,
                script,
                script_script,
            } => &mut [display, text, script, script_script],
            CompactNode::Sqrt(content)
            | CompactNode::Phantom(content, _)
            | CompactNode::Accent { base: content, .. }
            | CompactNode::Boxed { content, .. }
            | CompactNode::Actuarial { content, .. }
            | CompactNode::Reflect { content, .. }
            | CompactNode::Cancel { content, .. }
            | CompactNode::Scaled { content, .. }
            | CompactNode::RaiseBox { content, .. }
            | CompactNode::Color { content, .. }
            | CompactNode::MathAtom { content, .. } => &mut [content],
            _ => return id,
        };
        for child in children {
            **child = self.font_node_outside_tables(style, **child);
        }
        self.arena.push_node(node)
    }

    /// Parse \\DeclareMathOperator and similar declaration commands — consume all arguments.
    fn parse_declaration<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        // Optional *
        let input = input.strip_prefix('*').unwrap_or(input);
        // Consume braced arguments until we stop finding them
        let mut rest = input;
        for _ in 0..4 {
            let (r, _) = ws(rest)?;
            if r.starts_with('{') {
                if let Ok((after, _)) = self.parse_braced_group(r) {
                    rest = after;
                } else {
                    break;
                }
            } else if r.starts_with('[') {
                if let Some(end) = r.find(']') {
                    rest = &r[end + 1..];
                } else {
                    break;
                }
            } else {
                break;
            }
        }
        Ok((
            rest,
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
        ))
    }

    // -----------------------------------------------------------------------
    // Environments
    // -----------------------------------------------------------------------

    fn parse_environment<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, env_name) =
            take_while1(|c: char| c.is_ascii_alphanumeric() || c == '*')(input)?;
        let (input, _) = char('}')(input)?;
        // These build no table of their own.
        if matches!(
            env_name,
            "equation" | "equation*" | "displaymath" | "math" | "CD"
        ) {
            return self.parse_environment_body(input, env_name);
        }
        // A table and its cell are two levels of the expression, whose depth
        // is limited too; do not parse (in large frames) what it will refuse.
        if self.command_depth >= MAX_PARSE_DEPTH {
            return Err(self.structural_limit(input));
        }
        self.command_depth += 1;
        let result = self.parse_environment_body(input, env_name);
        self.command_depth -= 1;
        result
    }

    fn parse_environment_body<'a>(
        &mut self,
        input: &'a str,
        env_name: &str,
    ) -> IResult<&'a str, NodeId> {
        match env_name {
            "array" | "darray" | "subarray" => self.parse_array_env(input, env_name),
            "eqnarray" | "eqnarray*" => self.parse_eqnarray_env(input, env_name),
            "matrix" | "pmatrix" | "bmatrix" | "vmatrix" | "Bmatrix" | "Vmatrix" | "matrix*"
            | "pmatrix*" | "bmatrix*" | "vmatrix*" | "Bmatrix*" | "Vmatrix*" => {
                self.parse_matrix_env(input, env_name, MatrixKind::Matrix)
            },
            "smallmatrix" | "smallmatrix*" => {
                self.parse_matrix_env(input, env_name, MatrixKind::SmallMatrix)
            },
            "CD" => self.parse_cd_env(input, env_name),
            "prooftree" => self.parse_prooftree_env(input, env_name),
            "xy" => self.parse_xy_env(input, env_name),
            // The compact table model has no separate starred-case style, so
            // retain the cases geometry and let the surrounding style carry
            // the representable information.
            "cases" | "dcases" | "dcases*" => self.parse_cases_env(input, env_name),
            "rcases" | "drcases" | "rcases*" => self.parse_rcases_env(input, env_name),
            "numcases" | "subnumcases" => self.parse_numcases_env(input, env_name),
            "empheq" => self.parse_empheq_env(input),
            // `flalign` adds host-level fill glue that the AST cannot encode;
            // its aligned grid remains the closest faithful representation.
            "aligned" | "align" | "align*" | "flalign" | "flalign*" => {
                self.parse_align_env(input, env_name)
            },
            "alignedat" | "alignat" | "alignat*" | "xalignat" | "xalignat*" | "xxalignat" => {
                self.parse_alignedat_env(input, env_name)
            },
            "gathered" => self.parse_gather_env(input, env_name),
            "gather" | "gather*" => self.parse_gather_env(input, env_name),
            "equation" | "equation*" | "displaymath" | "math" => {
                self.parse_equation_env(input, env_name)
            },
            "multline" | "multline*" => self.parse_multline_env(input, env_name),
            // mathtools `multlined`: paragraph-style multline. Skip optional
            // `[pos]` / `[width]` brackets, then lay out like `multline`.
            "multlined" | "multlined*" => {
                let mut inp = input;
                for _ in 0..2 {
                    let (i, _) = ws(inp)?;
                    match i
                        .strip_prefix('[')
                        .and_then(|r| r.find(']').map(|e| &r[e + 1..]))
                    {
                        Some(after) => inp = after,
                        None => break,
                    }
                }
                self.parse_multline_env(inp, env_name)
            },
            "split" => self.parse_align_env(input, env_name),
            _ => {
                if self.lenient {
                    self.warn_with_code(
                        format!(
                            "unknown LaTeX environment `{env_name}`; parsed as a generic array"
                        ),
                        DiagnosticCode::ReaderInterpretation,
                    );
                    self.parse_unknown_environment_env(input, env_name)
                } else {
                    self.abort = Some(Error::LatexParse {
                        message: format!("unknown LaTeX environment `{env_name}`"),
                        span: None,
                    });
                    Err(nom::Err::Failure(nom::error::Error::new(
                        input,
                        nom::error::ErrorKind::Verify,
                    )))
                }
            },
        }
    }

    fn parse_array_env<'a>(&mut self, input: &'a str, env_name: &str) -> IResult<&'a str, NodeId> {
        let (input, _) = ws(input)?;
        let (input, columns, col_bg) = 'col: {
            if let Some(inner) = input.strip_prefix('{') {
                // Scan with brace-depth to handle nested {} in column specs
                // e.g., {l*{2}{rc}} has nested braces
                let mut depth = 0u32;
                let mut end = None;
                for (i, c) in inner.char_indices() {
                    match c {
                        '{' => depth += 1,
                        '}' if depth > 0 => depth -= 1,
                        '}' => {
                            end = Some(i);
                            break;
                        },
                        _ => {},
                    }
                }
                if let Some(end) = end {
                    let spec = &inner[..end];
                    let rest = &inner[end + 1..];
                    if spec.is_empty() {
                        // No columns. The group is the preamble all the same, so
                        // a rule after it is at the top edge.
                        break 'col (rest, (SmallVec::new(), 0, true, 0), Vec::new());
                    } else {
                        // Extract `>{\columncolor{..}}` column backgrounds and
                        // strip them so the alignment spec parses cleanly.
                        let (cleaned, col_bg) = self.extract_column_colors(spec);
                        let (aligns, col_seps, dashed_cols) = match parse_column_spec(&cleaned) {
                            Ok(parsed) => parsed,
                            Err(error) => {
                                self.abort = Some(error);
                                return Err(nom::Err::Failure(nom::error::Error::new(
                                    input,
                                    nom::error::ErrorKind::TooLarge,
                                )));
                            },
                        };
                        // LaTeX `array` adds `\arraycolsep` on both outer edges
                        // unless the preamble suppresses it with a leading `@{}`
                        // (as in `@{}cc@{}`).
                        let array_style = !cleaned.trim_start().starts_with('@');
                        break 'col (rest, (aligns, col_seps, array_style, dashed_cols), col_bg);
                    }
                }
            }
            (input, (SmallVec::new(), 0u32, true, 0u32), Vec::new())
        };

        let (input, (mut rows, row_seps, dashed_rows)) =
            self.parse_table_body_with_seps(input, columns.0.len(), true)?;
        let (input, _) = ws(input)?;
        let (input, _) = tag("\\end")(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, _) = tag(env_name)(input)?;
        let (input, _) = char('}')(input)?;

        // Apply `\rowcolors` alternating rows and `\columncolor` backgrounds.
        self.apply_table_colors(&mut rows, &col_bg);

        match env_name {
            // Cells in script style and close rows, as `\substack` has.
            "subarray" => {
                self.apply_table_cell_style(&mut rows, 2);
                let id = self.build_array_with_spacing(&columns.0, rows, 50, false, 0, 0, false);
                return Ok((input, id));
            },
            "darray" => self.apply_table_cell_style(&mut rows, 0),
            _ => {},
        }

        Ok((
            input,
            self.build_array_with_seps_rows(
                &columns.0,
                columns.1,
                row_seps,
                RuleDashes {
                    cols: columns.3,
                    rows: dashed_rows,
                },
                columns.2,
                rows,
            ),
        ))
    }

    /// Recover an unknown environment as a generic array without interpreting
    /// its first braced body as an `array` column preamble. A real `array`
    /// environment has a declared column specification, but for an unknown
    /// environment `{...}` is ordinary content and must remain visible.
    fn parse_unknown_environment_env<'a>(
        &mut self,
        input: &'a str,
        env_name: &str,
    ) -> IResult<&'a str, NodeId> {
        let (input, (rows, row_seps, dashed_rows)) =
            self.parse_table_body_with_seps(input, 0, false)?;
        let (input, _) = ws(input)?;
        let (input, _) = tag("\\end")(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, _) = tag(env_name)(input)?;
        let (input, _) = char('}')(input)?;

        Ok((
            input,
            self.build_array_with_seps_rows(
                &[],
                0,
                row_seps,
                RuleDashes {
                    cols: 0,
                    rows: dashed_rows,
                },
                true,
                rows,
            ),
        ))
    }

    fn parse_matrix_env<'a>(
        &mut self,
        input: &'a str,
        env_name: &str,
        environment: MatrixKind,
    ) -> IResult<&'a str, NodeId> {
        let (input, align) = if env_name.ends_with('*') {
            let (input, _) = ws(input)?;
            if let Some(option) = input.strip_prefix('[') {
                let (input, spec) = nom::bytes::complete::take_until("]")(option)?;
                let (input, _) = char(']')(input)?;
                let align = match spec.trim().as_bytes().first() {
                    Some(b'l') => ColumnAlign::Left,
                    Some(b'r') => ColumnAlign::Right,
                    _ => ColumnAlign::Center,
                };
                (input, align)
            } else {
                (input, ColumnAlign::Center)
            }
        } else {
            (input, ColumnAlign::Center)
        };

        let (input, rows) = self.parse_table_body(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = tag("\\end")(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, _) = tag(env_name)(input)?;
        let (input, _) = char('}')(input)?;

        Ok((
            input,
            self.finish_matrix(rows, env_name, align, environment),
        ))
    }

    /// Build a matrix of `rows` with the fences of its environment.
    fn finish_matrix(
        &mut self,
        mut rows: Vec<Vec<SmallVec<[NodeId; 8]>>>,
        env_name: &str,
        align: ColumnAlign,
        environment: MatrixKind,
    ) -> NodeId {
        let base = env_name.strip_suffix('*').unwrap_or(env_name);
        let (open_s, close_s) = match base {
            "pmatrix" => ("(", ")"),
            "bmatrix" => ("[", "]"),
            "vmatrix" => ("|", "|"),
            "Bmatrix" => ("{", "}"),
            "Vmatrix" => ("\u{2016}", "\u{2016}"),
            _ => ("", ""),
        };

        // mathtools repeats the optional alignment for every matrix column.
        let Some(width) = self.table_stride(&rows, 0) else {
            return self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
        };
        let columns: SmallVec<[ColumnAlign; 4]> = smallvec::smallvec![align; usize::from(width)];
        let array_id = match environment {
            MatrixKind::Matrix => self.build_array(&columns, rows),
            MatrixKind::SmallMatrix => {
                self.apply_table_cell_style(&mut rows, 2);
                self.build_array_with_spacing(&columns, rows, 50, false, 0, 0, false)
            },
        };
        self.arena.mark_array_environment(array_id, environment);

        if open_s.is_empty() {
            array_id
        } else {
            let open = self.arena.push_str(open_s);
            let close = self.arena.push_str(close_s);
            let content = self.arena.push_children_deferred(&[array_id]);
            self.arena.push_node(CompactNode::Fenced {
                open,
                close,
                content,
            })
        }
    }

    /// Parse the amscd `\begin{CD} ... \end{CD}` environment for simple
    /// commutative diagrams (horizontal and vertical arrows; no diagonals).
    ///
    /// The body is laid out as a centered [`CompactNode::Array`] grid in which
    /// object columns (even, 0-indexed) alternate with connector columns (odd).
    /// Objects and vertical connectors occupy object columns; horizontal arrows
    /// occupy connector columns. Malformed bodies recover leniently.
    fn parse_cd_env<'a>(&mut self, input: &'a str, env_name: &str) -> IResult<&'a str, NodeId> {
        let body_len = cd_body_len(input);
        let body = &input[..body_len];
        let rest = &input[body_len..];
        let (rest, _) = ws(rest)?;
        let (rest, _) = tag("\\end")(rest)?;
        let (rest, _) = ws(rest)?;
        let (rest, _) = char('{')(rest)?;
        let (rest, _) = tag(env_name)(rest)?;
        let (rest, _) = char('}')(rest)?;

        let mut rows: Vec<Vec<SmallVec<[NodeId; 8]>>> = Vec::new();
        let mut num_cols = 0usize;
        for row_str in cd_split_rows(body) {
            self.ensure_node_budget(rest)?;
            let tokens = cd_tokenize_row(row_str);
            if tokens.is_empty() {
                continue;
            }
            // Place tokens into alternating object/connector columns.
            let mut placed: Vec<(usize, SmallVec<[NodeId; 8]>)> = Vec::with_capacity(tokens.len());
            let mut col = 0usize;
            for tok in &tokens {
                self.ensure_node_budget(rest)?;
                if tok.is_object {
                    if !col.is_multiple_of(2) {
                        col += 1; // skip an empty connector slot
                    }
                } else if col.is_multiple_of(2) {
                    col += 1; // skip an empty object slot
                }
                let cell = self.parse_cd_cell(tok);
                placed.push((col, cell));
                col += 1;
            }
            let width = placed.iter().map(|(c, _)| c + 1).max().unwrap_or(0);
            let mut row: Vec<SmallVec<[NodeId; 8]>> = (0..width).map(|_| SmallVec::new()).collect();
            for (c, cell) in placed {
                row[c] = cell;
            }
            num_cols = num_cols.max(width);
            rows.push(row);
        }

        let columns: SmallVec<[ColumnAlign; 4]> =
            smallvec::smallvec![ColumnAlign::Center; num_cols];
        let array = self.build_array_with_spacing(&columns, rows, 150, false, 0, 0, false);
        Ok((rest, array))
    }

    /// Parse one `CD` token (object text or `@`-connector) into a cell.
    fn parse_cd_cell(&mut self, tok: &CdToken<'_>) -> SmallVec<[NodeId; 8]> {
        if let Some(conn) = tok.text.strip_prefix('@') {
            self.parse_cd_connector(conn)
        } else {
            match self.parse_math_list(tok.text) {
                Ok((_, ids)) => ids,
                Err(_) => {
                    self.check_node_limit();
                    SmallVec::new()
                },
            }
        }
    }

    /// Parse the part of a connector following `@` into cell contents.
    fn parse_cd_connector(&mut self, conn: &str) -> SmallVec<[NodeId; 8]> {
        let mut out: SmallVec<[NodeId; 8]> = SmallVec::new();
        match conn.as_bytes().first() {
            // `@.` placeholder / empty cell (also empty `@`).
            None | Some(b'.') => {},
            // `@=` long equals (approximated by a plain `=`).
            Some(b'=') => {
                let sid = self.arena.push_str("=");
                out.push(
                    self.arena
                        .push_node(CompactNode::Symbol(SymbolKind::Relation, sid)),
                );
            },
            // `@|` / `@\vert` / `@\Vert` vertical line. `\vert` is a *single*
            // bar `|`; bare `@|`, `@\|` and `@\Vert` are the double bar `‖`.
            Some(b'|') | Some(b'\\') => {
                let glyph = if conn.trim() == "\\vert" {
                    '\u{007C}' // single bar |
                } else {
                    '\u{2016}' // double bar ‖
                };
                let sid = self.push_char_str(glyph);
                out.push(
                    self.arena
                        .push_node(CompactNode::Symbol(SymbolKind::Relation, sid)),
                );
            },
            // Horizontal arrows `@>top>bot>` / `@<top<bot<`.
            Some(d @ (b'>' | b'<')) => {
                let arrow = if *d == b'>' { '\u{2192}' } else { '\u{2190}' };
                let parts = cd_split_delim(conn, *d);
                let above = self.parse_cd_label(parts.get(1).copied().unwrap_or(""));
                let below = self.parse_cd_label(parts.get(2).copied().unwrap_or(""));
                out.push(self.cd_horizontal_arrow(arrow, above, below));
            },
            // Vertical arrows `@VleftVrightV` / `@AleftArightA`.
            Some(d @ (b'V' | b'A')) => {
                let arrow = if *d == b'V' { '\u{2193}' } else { '\u{2191}' };
                let parts = cd_split_delim(conn, *d);
                let left = self.parse_cd_label(parts.get(1).copied().unwrap_or(""));
                let right = self.parse_cd_label(parts.get(2).copied().unwrap_or(""));
                let sid = self.push_char_str(arrow);
                let glyph = self
                    .arena
                    .push_node(CompactNode::Symbol(SymbolKind::Relation, sid));
                if let Some(l) = left {
                    out.push(l);
                }
                out.push(glyph);
                if let Some(r) = right {
                    out.push(r);
                }
            },
            // Unknown connector: recover as an empty cell.
            _ => {},
        }
        out
    }

    /// Parse a horizontal-arrow label segment into a single node, or `None`
    /// when empty.
    fn parse_cd_label(&mut self, seg: &str) -> Option<NodeId> {
        let seg = seg.trim();
        if seg.is_empty() {
            return None;
        }
        match self.parse_math_list(seg) {
            Ok((_, ids)) if !ids.is_empty() => Some(self.flatten_single(&ids)),
            Err(_) => {
                self.check_node_limit();
                None
            },
            Ok((_, _)) => None,
        }
    }

    /// Build a stretchy horizontal arrow with optional over/under labels,
    /// reusing the extensible-arrow mechanism.
    fn cd_horizontal_arrow(
        &mut self,
        arrow: char,
        above: Option<NodeId>,
        below: Option<NodeId>,
    ) -> NodeId {
        let sid = self.push_char_str(arrow);
        let base = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Relation, sid));
        match (above, below) {
            (Some(over), Some(under)) => self.arena.push_node(CompactNode::UnderOver {
                base,
                under,
                over,
                movable_limits: false,
            }),
            (Some(over), None) => self.arena.push_node(CompactNode::Overscript {
                base,
                over,
                movable_limits: false,
            }),
            (None, Some(under)) => self.arena.push_node(CompactNode::Underscript {
                base,
                under,
                movable_limits: false,
            }),
            (None, None) => base,
        }
    }

    // ── bussproofs (proof trees) ───────────────────────────────────────

    /// Parse a `\begin{prooftree} ... \end{prooftree}` environment into a
    /// vertically-stacked proof tree built from [`CompactNode::Array`]
    /// (centered single column) and [`CompactNode::Rule`] inference lines.
    /// Missing premises are padded, but resource limits are fatal in both modes.
    fn parse_prooftree_env<'a>(
        &mut self,
        input: &'a str,
        env_name: &str,
    ) -> IResult<&'a str, NodeId> {
        let body_len = cd_body_len(input);
        let body = &input[..body_len];
        let rest = &input[body_len..];
        let (rest, _) = ws(rest)?;
        let (rest, _) = tag("\\end")(rest)?;
        let (rest, _) = ws(rest)?;
        let (rest, _) = char('{')(rest)?;
        let (rest, _) = tag(env_name)(rest)?;
        let (rest, _) = char('}')(rest)?;
        let node = match self.build_bussproofs(body) {
            Ok(node) => node,
            Err(error) => {
                self.abort = Some(error);
                return Err(nom::Err::Failure(nom::error::Error::new(
                    rest,
                    nom::error::ErrorKind::TooLarge,
                )));
            },
        };
        Ok((rest, node))
    }

    /// Best-effort bare bussproofs form: `\AxiomC{...} ... \DisplayProof`.
    /// `input` is positioned just after the leading command name `name`.
    fn parse_bussproofs_inline<'a>(
        &mut self,
        input: &'a str,
        name: &str,
    ) -> IResult<&'a str, NodeId> {
        let end = bussproofs_inline_end(input);
        let mut body = String::with_capacity(end + name.len() + 1);
        body.push('\\');
        body.push_str(name);
        body.push_str(&input[..end]);
        self.open_buffer(input, &body);
        let built = self.build_bussproofs(&body);
        self.close_buffer();
        let node = match built {
            Ok(node) => node,
            Err(error) => {
                self.abort = Some(error);
                return Err(nom::Err::Failure(nom::error::Error::new(
                    &input[end..],
                    nom::error::ErrorKind::TooLarge,
                )));
            },
        };
        Ok((&input[end..], node))
    }

    /// Tokenize a bussproofs body into commands and run the proof-construction
    /// stack. Stack underflow and leftover entries never panic: missing
    /// premises are padded with empty rows and leftover stack entries are
    /// wrapped in a `Row`.
    fn build_bussproofs(&mut self, body: &str) -> Result<NodeId> {
        let mut stack: Vec<NodeId> = Vec::new();
        let mut right_label: Option<NodeId> = None;
        let mut left_label: Option<NodeId> = None;
        let mut line_style = BussLine::Single;
        let mut rest = body;

        while let Some(bs) = rest.find('\\') {
            if let Some(error) = self.take_resource_error() {
                return Err(error);
            }
            rest = &rest[bs + 1..];
            let nlen = rest
                .as_bytes()
                .iter()
                .take_while(|b| b.is_ascii_alphabetic())
                .count();
            let name = &rest[..nlen];
            rest = &rest[nlen..];

            let arity = match name {
                "UnaryInfC" | "UIC" => 1,
                "BinaryInfC" | "BIC" => 2,
                "TrinaryInfC" | "TIC" => 3,
                "QuaternaryInfC" => 4,
                "QuinaryInfC" => 5,
                _ => 0,
            };
            if arity != 0 {
                let (after, arg) = bussproofs_take_arg(rest);
                let premises = self.buss_premises(&mut stack, arity)?;
                let concl = self.buss_content(arg.unwrap_or(""))?;
                let node = self.buss_make_node(
                    &premises,
                    concl,
                    left_label.take(),
                    right_label.take(),
                    line_style,
                )?;
                line_style = BussLine::Single;
                stack.push(node);
                rest = after;
                continue;
            }

            match name {
                "AxiomC" | "AXC" => {
                    let (after, arg) = bussproofs_take_arg(rest);
                    let leaf = self.buss_content(arg.unwrap_or(""))?;
                    stack.push(leaf);
                    rest = after;
                },
                "RightLabel" | "RL" => {
                    let (after, arg) = bussproofs_take_arg(rest);
                    right_label = Some(self.buss_content(arg.unwrap_or(""))?);
                    rest = after;
                },
                "LeftLabel" | "LL" => {
                    let (after, arg) = bussproofs_take_arg(rest);
                    left_label = Some(self.buss_content(arg.unwrap_or(""))?);
                    rest = after;
                },
                // Inference line styles (apply to the next inference).
                "noLine" => line_style = BussLine::None,
                "doubleLine" => line_style = BussLine::Double,
                "singleLine" | "solidLine" | "dottedLine" => line_style = BussLine::Single,
                // \DisplayProof / \DP take no argument; everything else is
                // skipped along with any braced argument it might carry.
                "DisplayProof" | "DP" => {},
                _ => {
                    let (after, _) = bussproofs_take_arg(rest);
                    rest = after;
                },
            }
        }

        if let Some(error) = self.take_resource_error() {
            return Err(error);
        }
        let node = match stack.len() {
            1 => stack[0],
            0 => self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
            _ => {
                let span = self.arena.push_children_deferred(&stack);
                self.arena.push_node(CompactNode::Row(span))
            },
        };
        if let Some(error) = self.take_resource_error() {
            return Err(error);
        }
        Ok(node)
    }

    /// Pop the premises for one inference, padding any missing ones.
    fn buss_premises(
        &mut self,
        stack: &mut Vec<NodeId>,
        arity: usize,
    ) -> Result<SmallVec<[NodeId; 4]>> {
        let avail = stack.len().min(arity);
        let split = stack.len() - avail;
        let mut premises: SmallVec<[NodeId; 4]> = stack.drain(split..).collect();
        while premises.len() < arity {
            if let Some(error) = self.take_resource_error() {
                return Err(error);
            }
            let empty = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
            premises.insert(0, empty);
        }
        Ok(premises)
    }

    /// Assemble a single proof node: premises stacked horizontally above a
    /// [`CompactNode::Rule`] inference line (optionally flanked by labels),
    /// above the centered conclusion.
    fn buss_make_node(
        &mut self,
        premises: &[NodeId],
        concl: NodeId,
        left: Option<NodeId>,
        right: Option<NodeId>,
        line: BussLine,
    ) -> Result<NodeId> {
        let prem_row = self.buss_hstack(premises);
        let width = self
            .buss_width(prem_row, 0)?
            .max(self.buss_width(concl, 0)?)
            .max(0.6)
            + 0.3;
        // Build the inference line according to the requested style.
        let make_rule = |me: &mut Self| {
            me.arena.push_node(CompactNode::Rule {
                width: rat_em(width),
                height: Rational::new(4, 100),
                lift: Rational::new(6, 100),
            })
        };
        let rule: NodeId = match line {
            // No rule: a thin vertical gap so premises sit above the conclusion.
            BussLine::None => self
                .arena
                .push_node(CompactNode::Space(Rational::new(1, 10))),
            // Double rule: two stacked thin lines.
            BussLine::Double => {
                let r1 = make_rule(self);
                let gap = self
                    .arena
                    .push_node(CompactNode::Space(Rational::new(1, 20)));
                let r2 = make_rule(self);
                let cols = [ColumnAlign::Center];
                let rows = vec![
                    vec![smallvec::smallvec![r1]],
                    vec![smallvec::smallvec![gap]],
                    vec![smallvec::smallvec![r2]],
                ];
                self.build_array(&cols, rows)
            },
            BussLine::Single => make_rule(self),
        };
        let rule_row = if left.is_some() || right.is_some() {
            let mut items: SmallVec<[NodeId; 4]> = SmallVec::new();
            if let Some(l) = left {
                items.push(l);
                items.push(self.buss_space());
            }
            items.push(rule);
            if let Some(r) = right {
                items.push(self.buss_space());
                items.push(r);
            }
            self.flatten_single(&items)
        } else {
            rule
        };

        let columns = [ColumnAlign::Center];
        let rows = vec![
            vec![smallvec::smallvec![prem_row]],
            vec![smallvec::smallvec![rule_row]],
            vec![smallvec::smallvec![concl]],
        ];
        Ok(self.build_array(&columns, rows))
    }

    /// Lay premises out horizontally, separated by gaps.
    fn buss_hstack(&mut self, premises: &[NodeId]) -> NodeId {
        if premises.len() == 1 {
            return premises[0];
        }
        let mut items: SmallVec<[NodeId; 8]> = SmallVec::new();
        for (i, &p) in premises.iter().enumerate() {
            if i > 0 {
                items.push(self.buss_space());
            }
            items.push(p);
        }
        self.flatten_single(&items)
    }

    /// A horizontal gap used between premises and around inference lines.
    fn buss_space(&mut self) -> NodeId {
        self.arena
            .push_node(CompactNode::Space(Rational::new(3, 2)))
    }

    /// Parse the content of an axiom/conclusion/label, stripping surrounding
    /// inline-math delimiters (`$...$` or `\(...\)`).
    fn buss_content(&mut self, src: &str) -> Result<NodeId> {
        let mut s = src.trim();
        if let Some(inner) = s.strip_prefix('$').and_then(|x| x.strip_suffix('$')) {
            s = inner.trim();
        } else if let Some(inner) = s.strip_prefix("\\(").and_then(|x| x.strip_suffix("\\)")) {
            s = inner.trim();
        }
        if s.is_empty() {
            let node = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
            if let Some(error) = self.take_resource_error() {
                return Err(error);
            }
            return Ok(node);
        }
        match self.parse_math_list(s) {
            Ok((_, ids)) => {
                if !ids.is_empty() {
                    let node = self.flatten_single(&ids);
                    if let Some(error) = self.take_resource_error() {
                        return Err(error);
                    }
                    Ok(node)
                } else {
                    let node = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
                    if let Some(error) = self.take_resource_error() {
                        return Err(error);
                    }
                    Ok(node)
                }
            },
            Err(_) => {
                if let Some(error) = self.take_resource_error() {
                    return Err(error);
                }
                let node = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
                if let Some(error) = self.take_resource_error() {
                    return Err(error);
                }
                Ok(node)
            },
        }
    }

    /// Estimate the rendered em-width of a node (used to size inference lines).
    /// Flat source can stack arbitrarily many inferences before the reader
    /// checks the finished tree. Bound the walk through earlier proofs here.
    fn buss_width(&self, id: NodeId, depth: usize) -> Result<f64> {
        if depth > self.max_depth {
            return Err(Error::limit_exceeded(
                crate::error::LimitKind::Depth,
                self.max_depth,
            ));
        }
        let row_width = |ids: &[NodeId]| -> Result<f64> {
            let mut width = 0.0;
            for &child in ids {
                width += self.buss_width(child, depth + 1)?;
            }
            Ok(width)
        };
        Ok(match *self.arena.node(id) {
            CompactNode::Number(s)
            | CompactNode::Identifier(s)
            | CompactNode::Text(_, s)
            | CompactNode::Symbol(_, s)
            | CompactNode::Middle(s) => self.arena.str_val(s).chars().count() as f64 * 0.55,
            CompactNode::Operator { name, .. } => {
                self.arena.str_val(name).chars().count() as f64 * 0.6
            },
            CompactNode::Space(r) => r.as_f64(),
            CompactNode::Rule { width, .. } => width.as_f64(),
            CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                row_width(self.arena.children(span))?
            },
            CompactNode::Array {
                cells, num_cols, ..
            } => {
                let nc = (num_cols as usize).max(1);
                let ids = self.arena.children(cells);
                let mut max_w = 0.0_f64;
                for chunk in ids.chunks(nc) {
                    max_w = max_w.max(row_width(chunk)?);
                }
                max_w
            },
            _ => 0.8,
        })
    }

    // ── xypic (xymatrix) ───────────────────────────────────────────────

    /// Parse the `\xymatrix{...}` command into an arrow-glyph approximation
    /// grid. Inline options (e.g. `@C=1pc`) before the body are skipped.
    fn parse_xymatrix_cmd<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let start = input.find('{').unwrap_or(input.len());
        let Some((rest, body)) = super::capture_braced(&input[start..]) else {
            return Ok((
                input,
                self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
            ));
        };
        // A table and its cell, as in `parse_environment`.
        if self.command_depth >= MAX_PARSE_DEPTH {
            return Err(self.structural_limit(rest));
        }
        self.command_depth += 1;
        let built = self.build_xymatrix(body);
        self.command_depth -= 1;
        let node = match built {
            Ok(node) => node,
            Err(error) => {
                self.abort = Some(error);
                return Err(nom::Err::Failure(nom::error::Error::new(
                    rest,
                    nom::error::ErrorKind::TooLarge,
                )));
            },
        };
        Ok((rest, node))
    }

    /// Parse `\begin{xy} ... \end{xy}`. Only an embedded `\xymatrix{...}` is
    /// rendered (arrow-glyph approximation); the full XY coordinate/path
    /// language is deferred and recovered as an empty node.
    fn parse_xy_env<'a>(&mut self, input: &'a str, env_name: &str) -> IResult<&'a str, NodeId> {
        let body_len = cd_body_len(input);
        let body = &input[..body_len];
        let rest = &input[body_len..];
        let (rest, _) = ws(rest)?;
        let (rest, _) = tag("\\end")(rest)?;
        let (rest, _) = ws(rest)?;
        let (rest, _) = char('{')(rest)?;
        let (rest, _) = tag(env_name)(rest)?;
        let (rest, _) = char('}')(rest)?;

        let node = if let Some(pos) = body.find("\\xymatrix") {
            let after = &body[pos + "\\xymatrix".len()..];
            let start = after.find('{').unwrap_or(after.len());
            match super::capture_braced(&after[start..]) {
                Some((_, inner)) => match self.build_xymatrix(inner) {
                    Ok(node) => node,
                    Err(error) => {
                        self.abort = Some(error);
                        return Err(nom::Err::Failure(nom::error::Error::new(
                            rest,
                            nom::error::ErrorKind::TooLarge,
                        )));
                    },
                },
                None => self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY)),
            }
        } else {
            self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY))
        };
        Ok((rest, node))
    }

    /// Build a centered [`CompactNode::Array`] grid from an xymatrix body,
    /// rendering `\ar[dir]` commands as directional arrow glyphs.
    fn build_xymatrix(&mut self, body: &str) -> Result<NodeId> {
        let mut rows: Vec<Vec<SmallVec<[NodeId; 8]>>> = Vec::new();
        let mut num_cols = 0usize;
        for row_src in xy_split_rows(body) {
            if let Some(error) = self.take_resource_error() {
                return Err(error);
            }
            let cells_src = xy_split_cells(row_src);
            let mut row: Vec<SmallVec<[NodeId; 8]>> = Vec::with_capacity(cells_src.len());
            for cell_src in &cells_src {
                row.push(self.parse_xy_cell(cell_src)?);
            }
            num_cols = num_cols.max(row.len());
            rows.push(row);
        }
        // Drop a trailing all-empty row produced by a dangling `\\`.
        if rows.len() > 1
            && rows
                .last()
                .is_some_and(|r| r.iter().all(SmallVec::is_empty))
        {
            rows.pop();
        }
        let columns: SmallVec<[ColumnAlign; 4]> =
            smallvec::smallvec![ColumnAlign::Center; num_cols];
        let node = self.build_array_with_spacing(&columns, rows, 130, false, 0, 0, false);
        if let Some(error) = self.take_resource_error() {
            return Err(error);
        }
        Ok(node)
    }

    /// Parse one xymatrix cell: leading object content followed by any
    /// `\ar[dir]^{..}_{..}` arrows rendered as glyphs.
    fn parse_xy_cell(&mut self, cell: &str) -> Result<SmallVec<[NodeId; 8]>> {
        let mut out: SmallVec<[NodeId; 8]> = SmallVec::new();
        let head_end = xy_find_ar(cell);
        let head = cell[..head_end].trim();
        if !head.is_empty() {
            match self.parse_node_list(head) {
                Ok((_, ids)) => out.extend(ids),
                Err(nom::Err::Failure(error)) if error.code == nom::error::ErrorKind::TooLarge => {
                    return Err(self.abort.take().unwrap_or(Error::LimitExceeded {
                        kind: crate::error::LimitKind::Depth,
                        limit: MAX_PARSE_DEPTH as usize,
                    }));
                },
                Err(_) => {
                    if let Some(error) = self.take_resource_error() {
                        return Err(error);
                    }
                },
            }
        }
        let mut rest = &cell[head_end..];
        while rest.starts_with("\\ar") {
            if let Some(error) = self.take_resource_error() {
                return Err(error);
            }
            rest = &rest[3..];
            // Skip optional `\ar` shaft/curve/offset modifiers (`@{->}`,
            // `@/^/`, `@(u,d)`, `@<1ex>`, `@2`, …) — the arrow direction is
            // still taken from the following `[dir]`.
            rest = xy_skip_ar_modifiers(rest);
            let (after_dir, dir) = xy_take_bracket(rest);
            rest = after_dir;
            let mut over = None;
            let mut under = None;
            loop {
                let t = rest.trim_start();
                if let Some(r) = t.strip_prefix('^') {
                    let (after, lab) = xy_take_script(r);
                    over = self.xy_label(lab)?;
                    rest = after;
                } else if let Some(r) = t.strip_prefix('_') {
                    let (after, lab) = xy_take_script(r);
                    under = self.xy_label(lab)?;
                    rest = after;
                } else {
                    rest = t;
                    break;
                }
            }
            out.push(self.xy_arrow(dir, over, under));
            if let Some(error) = self.take_resource_error() {
                return Err(error);
            }
            let next = xy_find_ar(rest);
            let between = rest[..next].trim();
            if !between.is_empty() {
                match self.parse_node_list(between) {
                    Ok((_, ids)) => out.extend(ids),
                    Err(_) => {
                        if let Some(error) = self.take_resource_error() {
                            return Err(error);
                        }
                    },
                }
            }
            rest = &rest[next..];
        }
        if let Some(error) = self.take_resource_error() {
            return Err(error);
        }
        Ok(self.resolve_infix_fraction(out))
    }

    /// Parse an arrow label into a single node, or `None` when empty.
    fn xy_label(&mut self, src: &str) -> Result<Option<NodeId>> {
        let s = src.trim();
        if s.is_empty() {
            return Ok(None);
        }
        match self.parse_math_list(s) {
            Ok((_, ids)) => {
                if ids.is_empty() {
                    Ok(None)
                } else {
                    let node = self.flatten_single(&ids);
                    if let Some(error) = self.take_resource_error() {
                        return Err(error);
                    }
                    Ok(Some(node))
                }
            },
            Err(_) => {
                if let Some(error) = self.take_resource_error() {
                    return Err(error);
                }
                Ok(None)
            },
        }
    }

    /// Build an arrow glyph for `dir` with optional over/under labels.
    fn xy_arrow(&mut self, dir: &str, over: Option<NodeId>, under: Option<NodeId>) -> NodeId {
        let sid = self.push_char_str(xy_arrow_glyph(dir));
        let base = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Relation, sid));
        match (over, under) {
            (Some(over), Some(under)) => self.arena.push_node(CompactNode::UnderOver {
                base,
                under,
                over,
                movable_limits: false,
            }),
            (Some(over), None) => self.arena.push_node(CompactNode::Overscript {
                base,
                over,
                movable_limits: false,
            }),
            (None, Some(under)) => self.arena.push_node(CompactNode::Underscript {
                base,
                under,
                movable_limits: false,
            }),
            (None, None) => base,
        }
    }

    fn parse_cases_env<'a>(&mut self, input: &'a str, env_name: &str) -> IResult<&'a str, NodeId> {
        let (input, rows) = self.parse_table_body(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = tag("\\end")(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, _) = tag(env_name)(input)?;
        let (input, _) = char('}')(input)?;

        Ok((input, self.finish_cases(rows, env_name)))
    }

    /// Build the rows of `cases` or `dcases` after their brace.
    fn finish_cases(&mut self, rows: Vec<Vec<SmallVec<[NodeId; 8]>>>, env_name: &str) -> NodeId {
        let array_id = self.build_array_with_spacing(
            &[ColumnAlign::Left, ColumnAlign::Left],
            rows,
            120,
            false,
            0,
            0,
            false,
        );
        self.arena.mark_cases_environment(
            array_id,
            false,
            matches!(env_name, "dcases" | "dcases*"),
            env_name.ends_with('*'),
        );
        let open = self.arena.push_str("{");
        let close = self.arena.push_str("");
        let content = self.arena.push_children_deferred(&[array_id]);
        self.arena.push_node(CompactNode::Fenced {
            open,
            close,
            content,
        })
    }

    fn parse_rcases_env<'a>(&mut self, input: &'a str, env_name: &str) -> IResult<&'a str, NodeId> {
        let (input, rows) = self.parse_table_body(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = tag("\\end")(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, _) = tag(env_name)(input)?;
        let (input, _) = char('}')(input)?;

        let array_id = self.build_array_with_spacing(
            &[ColumnAlign::Left, ColumnAlign::Left],
            rows,
            120,
            false,
            0,
            0,
            false,
        );
        self.arena.mark_cases_environment(
            array_id,
            true,
            matches!(env_name, "drcases" | "rcases*"),
            env_name.ends_with('*'),
        );
        let open = self.arena.push_str("");
        let close = self.arena.push_str("}");
        let content = self.arena.push_children_deferred(&[array_id]);
        Ok((
            input,
            self.arena.push_node(CompactNode::Fenced {
                open,
                close,
                content,
            }),
        ))
    }

    /// `cases` package: `numcases`/`subnumcases`.
    ///
    /// Syntax: `\begin{numcases}{<left-expr>} <val> & <cond> \\ ... \end{...}`.
    /// Builds `<left-expr> = { <cases-rows> }` and appends a right-aligned
    /// equation-number column. Since this is a single-formula converter with no
    /// document-wide counter, the master number starts at `1`:
    ///
    /// * `numcases` numbers each row `(1)`, `(2)`, `(3)`, … (one master number
    ///   per case row).
    /// * `subnumcases` shares a single master number `1` and increments the
    ///   sub-letter per row: `(1a)`, `(1b)`, `(1c)`, ….
    fn parse_numcases_env<'a>(
        &mut self,
        input: &'a str,
        env_name: &str,
    ) -> IResult<&'a str, NodeId> {
        // Mandatory first argument: the shared left-hand expression.
        let (input, left_id) = self.parse_required_group(input)?;
        let (input, rows) = self.parse_table_body(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = tag("\\end")(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, _) = tag(env_name)(input)?;
        let (input, _) = char('}')(input)?;

        let sub = env_name == "subnumcases";

        // Append an upright parenthesized equation-number cell to each row.
        let mut numbered_rows: Vec<Vec<SmallVec<[NodeId; 8]>>> = Vec::with_capacity(rows.len());
        for (i, mut row) in rows.into_iter().enumerate() {
            self.ensure_node_budget(input)?;
            let label = if sub {
                // Shared master number 1, incrementing sub-letter per row.
                let letter = char::from(b'a' + (i % 26) as u8);
                format!("(1{letter})")
            } else {
                // One master number per row: (1), (2), (3), …
                format!("({})", i + 1)
            };
            let sid = self.arena.push_str(&label);
            let num_id = self
                .arena
                .push_node(CompactNode::Text(TextStyle::Normal, sid));
            let mut cell: SmallVec<[NodeId; 8]> = SmallVec::new();
            cell.push(num_id);
            row.push(cell);
            numbered_rows.push(row);
        }

        // value | condition | (number) — number right-aligned far from cases.
        let array_id = self.build_array_with_spacing(
            &[ColumnAlign::Left, ColumnAlign::Left, ColumnAlign::Right],
            numbered_rows,
            120,
            false,
            0,
            0,
            false,
        );
        self.ensure_node_budget(input)?;
        // Big left brace, no right delimiter (cases style).
        let open = self.arena.push_str("{");
        let close = self.arena.push_str("");
        let content = self.arena.push_children_deferred(&[array_id]);
        let fenced = self.arena.push_node(CompactNode::Fenced {
            open,
            close,
            content,
        });

        // <left-expr> = { cases }
        let eq_sid = self.arena.push_str("=");
        let eq_id = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Relation, eq_sid));
        let row_span = self.arena.push_children_deferred(&[left_id, eq_id, fenced]);
        Ok((input, self.arena.push_node(CompactNode::Row(row_span))))
    }

    /// `empheq` package: boxed/delimited equation displays.
    ///
    /// Syntax: `\begin{empheq}[<options>]{<inner-env>} <body> \end{empheq}`.
    /// The body is parsed *as* the inner environment (`align`, `gather`, …) by
    /// dispatching to the matching parser with `\end{empheq}` as terminator.
    /// Recognized options (best-effort): `box=…` wraps in `Boxed`; `left=…` and
    /// `right=…` wrap in a `Fenced` with the given delimiters. Unknown options
    /// are ignored gracefully.
    fn parse_empheq_env<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // Optional `[options]`.
        let (input, _) = ws(input)?;
        let (input, opts) = if let Some(after) = input.strip_prefix('[') {
            // Scan to the top-level closing `]` (brace-depth aware, skipping
            // backslash-escaped braces such as `\{` in `left=\{`).
            let mut depth = 0i32;
            let mut end = None;
            let mut escaped = false;
            for (i, c) in after.char_indices() {
                if escaped {
                    escaped = false;
                    continue;
                }
                match c {
                    '\\' => escaped = true,
                    '{' => depth += 1,
                    '}' if depth > 0 => depth -= 1,
                    ']' if depth == 0 => {
                        end = Some(i);
                        break;
                    },
                    _ => {},
                }
            }
            match end {
                Some(e) => (&after[e + 1..], &after[..e]),
                None => (after, after),
            }
        } else {
            (input, "")
        };

        // Mandatory `{inner-env-name}`.
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, inner) = take_while1(|c: char| c.is_ascii_alphanumeric() || c == '*')(input)?;
        let (input, _) = char('}')(input)?;

        // Parse the body as the inner environment, terminated by `\end{empheq}`.
        let (input, inner_id) = match inner {
            "gather" | "gather*" | "gathered" => self.parse_gather_env(input, "empheq")?,
            "equation" | "equation*" => self.parse_equation_env(input, "empheq")?,
            "multline" | "multline*" => self.parse_multline_env(input, "empheq")?,
            "alignat" | "alignat*" | "alignedat" => self.parse_alignedat_env(input, "empheq")?,
            // align / align* / aligned / split / flalign / unknown → aligned grid.
            _ => self.parse_align_env(input, "empheq")?,
        };

        // Apply recognized options.
        let [box_spec, left_spec, right_spec] = parse_empheq_options(opts);
        let mut node = inner_id;
        if let Some(spec) = box_spec {
            node = self.apply_empheq_box(node, spec);
        }
        if left_spec.is_some() || right_spec.is_some() {
            let (_, (before, open, inner)) = self.parse_empheq_side(left_spec, true)?;
            let (_, (after, close, inner_after)) = self.parse_empheq_side(right_spec, false)?;
            let mut content: SmallVec<[NodeId; 3]> = SmallVec::new();
            content.extend(inner);
            content.push(node);
            content.extend(inner_after);
            let content = self.arena.push_children_deferred(&content);
            node = self.arena.push_node(CompactNode::Fenced {
                open,
                close,
                content,
            });
            if before.is_some() || after.is_some() {
                let mut ids: SmallVec<[NodeId; 3]> = SmallVec::new();
                ids.extend(before);
                ids.push(node);
                ids.extend(after);
                let span = self.arena.push_children_deferred(&ids);
                node = self.arena.push_node(CompactNode::Row(span));
            }
        }
        Ok((input, node))
    }

    /// Wrap a node in `Boxed` according to an empheq `box=` spec.
    /// `\fbox`/`\boxed` → plain border; `\colorbox{c}` → background; and
    /// `\fcolorbox{frame}{bg}` → both. Unknown specs fall back to a plain box.
    fn apply_empheq_box(&mut self, content: NodeId, spec: &str) -> NodeId {
        let spec = spec.trim();
        let (bg, border) = if let Some(rest) = spec.strip_prefix("\\colorbox") {
            (self.resolve_color(empheq_brace_arg(rest, 0)), String::new())
        } else if let Some(rest) = spec.strip_prefix("\\fcolorbox") {
            (
                self.resolve_color(empheq_brace_arg(rest, 1)),
                self.resolve_color(empheq_brace_arg(rest, 0)),
            )
        } else {
            // \fbox, \boxed, \widefbox, or unknown → plain box.
            (String::new(), String::new())
        };
        // A box of only a background pads without a frame, as `\colorbox`.
        let shape = if border.is_empty() && !bg.is_empty() {
            BoxShape::Padded
        } else {
            BoxShape::Framed
        };
        let bg_color = self.arena.push_str(&bg);
        let border_color = self.arena.push_str(&border);
        self.arena.push_node(CompactNode::Boxed {
            content,
            bg_color,
            border_color,
            shape,
        })
    }

    /// What empheq's `left=` or `right=` sets beside the display: math, in which
    /// only empheq's commands are delimiters as tall as it (`f(x)=\empheqlbrace`).
    /// Returns the math outside of the delimiter, it, and the math inside.
    fn parse_empheq_side<'a>(
        &mut self,
        spec: Option<&'a str>,
        left: bool,
    ) -> IResult<&'a str, (Option<NodeId>, StrId, Option<NodeId>)> {
        let spec = spec.unwrap_or("").trim();
        let null = self.arena.push_str("");
        if spec.is_empty() {
            return Ok(("", (None, null, None)));
        }
        let Some((first, delimiter, last)) = split_empheq_delimiter(spec, left) else {
            let (rest, math) = self.parse_empheq_math(spec)?;
            return Ok((rest, (math, null, None)));
        };
        let delimiter = self.push_char_str(delimiter);
        let (_, first) = self.parse_empheq_math(first)?;
        let (_, last) = self.parse_empheq_math(last)?;
        Ok(if left {
            ("", (first, delimiter, last))
        } else {
            ("", (last, delimiter, first))
        })
    }

    /// Math in a box of its own.
    fn parse_empheq_math<'a>(&mut self, math: &'a str) -> IResult<&'a str, Option<NodeId>> {
        let fence = std::mem::replace(&mut self.in_left_right, false);
        let parsed = self.with_generated_context(|parser| parser.parse_node_list(math));
        self.in_left_right = fence;
        let (rest, ids) = match parsed {
            Ok(parsed) => parsed,
            Err(nom::Err::Error(error)) => (error.input, SmallVec::new()),
            Err(error) => return Err(error),
        };
        if !rest.trim().is_empty() {
            if !self.lenient {
                return Err(nom::Err::Failure(nom::error::Error::new(
                    rest,
                    nom::error::ErrorKind::Verify,
                )));
            }
            self.warn_with_code(
                format!("empheq: `{rest}` was dropped"),
                DiagnosticCode::ReaderInterpretation,
            );
        }
        let ids = self.resolve_infix_fraction(ids);
        match ids[..] {
            [] => return Ok(("", None)),
            // (A declaration stays in its group.)
            [only]
                if !matches!(
                    *self.arena.node(only),
                    CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_)
                ) =>
            {
                return Ok(("", Some(only)));
            },
            _ => {},
        }
        let span = self.arena.push_children_deferred(&ids);
        Ok(("", Some(self.arena.push_node(CompactNode::Row(span)))))
    }

    fn parse_align_env<'a>(&mut self, input: &'a str, env_name: &str) -> IResult<&'a str, NodeId> {
        let (input, rows) = self.parse_table_body(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = tag("\\end")(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, _) = tag(env_name)(input)?;
        let (input, _) = char('}')(input)?;

        Ok((input, self.finish_align(rows)))
    }

    fn finish_align(&mut self, mut rows: Vec<Vec<SmallVec<[NodeId; 8]>>>) -> NodeId {
        // Aligned environments use repeating rl alignment pairs.
        // Compute the actual column count and repeat the pattern.
        let Some(width) = self.table_stride(&rows, 2) else {
            return self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
        };
        let max_row_len = usize::from(width);
        let base_pattern = [ColumnAlign::Right, ColumnAlign::Left];
        let columns: SmallVec<[ColumnAlign; 8]> = base_pattern
            .iter()
            .copied()
            .cycle()
            .take(max_row_len.max(base_pattern.len()))
            .collect();

        self.apply_table_cell_style(&mut rows, 0);
        self.build_array_with_spacing(&columns, rows, 100, true, 0, 0, false)
    }

    /// LaTeX's `eqnarray`: an `rcl` array of display formulas, with the space
    /// of an array beside the middle column.
    fn parse_eqnarray_env<'a>(
        &mut self,
        input: &'a str,
        env_name: &str,
    ) -> IResult<&'a str, NodeId> {
        let (input, mut rows) = self.parse_table_body(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = tag("\\end")(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, _) = tag(env_name)(input)?;
        let (input, _) = char('}')(input)?;
        self.apply_table_cell_style(&mut rows, 0);
        let columns = [ColumnAlign::Right, ColumnAlign::Center, ColumnAlign::Left];
        Ok((
            input,
            self.build_array_with_spacing(&columns, rows, 100, true, 0, 0, false),
        ))
    }

    fn parse_alignedat_env<'a>(
        &mut self,
        input: &'a str,
        env_name: &str,
    ) -> IResult<&'a str, NodeId> {
        // \begin{alignedat}{n} — n is the number of rl pairs.
        // We consume the mandatory argument but derive the actual column
        // count from the rows, same as parse_align_env.
        let (input, _) = ws(input)?;
        let input = if input.starts_with('{') {
            braced_text(input)?.0
        } else {
            input
        };

        self.parse_align_env(input, env_name)
    }

    fn parse_gather_env<'a>(&mut self, input: &'a str, env_name: &str) -> IResult<&'a str, NodeId> {
        let (input, mut rows) = self.parse_table_body(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = tag("\\end")(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, _) = tag(env_name)(input)?;
        let (input, _) = char('}')(input)?;

        self.apply_table_cell_style(&mut rows, 0);
        Ok((
            input,
            self.build_array_with_spacing(&[ColumnAlign::Center], rows, 100, true, 0, 0, false),
        ))
    }

    fn parse_equation_env<'a>(
        &mut self,
        input: &'a str,
        env_name: &str,
    ) -> IResult<&'a str, NodeId> {
        let mut ids = SmallVec::<[NodeId; 8]>::new();
        let mut rest = input;
        loop {
            let (r, _) = ws(rest)?;
            rest = r;
            match self.parse_cell_element(rest) {
                Ok((r, id)) => {
                    ids.push(id);
                    rest = r;
                },
                Err(nom::Err::Failure(e)) => return Err(nom::Err::Failure(e)),
                Err(_) => break,
            }
        }
        let (input, _) = ws(rest)?;
        let (input, _) = tag("\\end")(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, _) = tag(env_name)(input)?;
        let (input, _) = char('}')(input)?;

        let ids = self.resolve_infix_fraction(ids);
        Ok((input, self.flatten_single(&ids)))
    }

    fn parse_multline_env<'a>(
        &mut self,
        input: &'a str,
        env_name: &str,
    ) -> IResult<&'a str, NodeId> {
        let (input, mut rows) = self.parse_table_body(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = tag("\\end")(input)?;
        let (input, _) = ws(input)?;
        let (input, _) = char('{')(input)?;
        let (input, _) = tag(env_name)(input)?;
        let (input, _) = char('}')(input)?;
        self.apply_table_cell_style(&mut rows, 0);

        let num_rows = rows.len();
        let columns: SmallVec<[ColumnAlign; 4]> = if num_rows <= 1 {
            smallvec::smallvec![ColumnAlign::Center]
        } else {
            smallvec::smallvec![ColumnAlign::Left]
        };
        Ok((input, self.build_array(&columns, rows)))
    }

    // -----------------------------------------------------------------------
    // Table parsing helpers
    // -----------------------------------------------------------------------

    fn table_length_error<'a>(&mut self, input: &'a str) -> nom::Err<nom::error::Error<&'a str>> {
        self.abort = Some(Error::LimitExceeded {
            kind: crate::error::LimitKind::ListLength,
            limit: AstArena::MAX_CHILDREN,
        });
        nom::Err::Failure(nom::error::Error::new(
            input,
            nom::error::ErrorKind::TooLarge,
        ))
    }

    fn parse_table_body<'a>(
        &mut self,
        input: &'a str,
    ) -> IResult<&'a str, Vec<Vec<SmallVec<[NodeId; 8]>>>> {
        let (rest, (rows, _row_seps, _dashed)) =
            self.parse_table_body_with_seps(input, 0, false)?;
        Ok((rest, rows))
    }

    /// Like [`Self::parse_table_body`], but also returns the horizontal-rule bitmask
    /// and its dashed (`\hdashline`) subset: bit `i` set means a rule
    /// precedes row `i` (bit `num_rows` means a rule at the bottom edge).
    /// `spaced` is as for [`parse_row_separator`].
    #[allow(clippy::type_complexity)]
    fn parse_table_body_with_seps<'a>(
        &mut self,
        input: &'a str,
        declared: usize,
        spaced: bool,
    ) -> IResult<&'a str, (Vec<Vec<SmallVec<[NodeId; 8]>>>, u32, u32)> {
        let mut rows = Vec::with_capacity(4);
        let mut row_seps: u32 = 0;
        let mut dashed_rows: u32 = 0;
        // `\cline` rules by boundary, resolved once the width is known.
        let mut clines: SmallVec<[(usize, RowRules); 2]> = SmallVec::new();
        // A solid `\hline` wins over an `\hdashline` at the same boundary.
        let mut record = |boundary: usize, rules: RowRules| {
            if boundary < 32 && (rules.hline || rules.hdashline) {
                row_seps |= 1 << boundary;
                if !rules.hline {
                    dashed_rows |= 1 << boundary;
                }
            }
            if rules.has_cline() {
                clines.push((boundary, rules));
            }
        };
        // Rules before the first row are on the top edge (bit 0).
        let (mut rest, top_rules) = take_table_directives(input);
        record(0, top_rules);
        let mut widest = declared;
        let (r, first) = self.parse_table_row(rest, AstArena::MAX_CHILDREN, &mut widest)?;
        rows.push(first);
        rest = r;
        loop {
            self.ensure_node_budget(rest)?;
            let saved = rest;
            match parse_row_separator(rest, spaced) {
                Ok((after_sep, (extra, rules))) => {
                    // Apply \\[dim] extra inter-row space by adding an invisible
                    // depth strut to the row just completed.
                    if let Some(dim_str) = extra
                        && let Some(row) = rows.last_mut()
                        && let Some(cell) = row.last_mut()
                        && let Ok((_, d)) = dimension::width(dim_str)
                        && d.num > 0
                    {
                        let strut = self.arena.push_node(CompactNode::Rule {
                            width: Rational::zero(),
                            height: d,
                            lift: Rational::new(-d.num, d.den),
                        });
                        self.edit_table_cell(cell, |_, nodes| nodes.push(strut));
                    }
                    // A rule after this separator precedes the next row.
                    record(rows.len(), rules);
                    // A separator immediately before `\end` terminates the
                    // preceding row. Do not materialize a parser-only empty
                    // row. Besides avoiding a phantom row, this keeps the
                    // final real row within the per-row child budget.
                    // So does one at the end of a plain TeX table's group.
                    let after = after_sep.trim_start();
                    if after.is_empty() || strip_control_word(after, "end").is_some() {
                        rest = after_sep;
                        break;
                    }
                    // A wider later row also grows the padded earlier rows.
                    let limit = AstArena::MAX_CHILDREN / (rows.len() + 1);
                    if widest > limit {
                        return Err(self.table_length_error(after_sep));
                    }
                    let (r, row) = self.parse_table_row(after_sep, limit, &mut widest)?;
                    rows.push(row);
                    rest = r;
                },
                Err(nom::Err::Failure(e)) => return Err(nom::Err::Failure(e)),
                Err(_) => {
                    rest = saved;
                    break;
                },
            }
        }
        // `\cline` rules that together underline every column are one
        // full-width rule. A partial rule has no AST form.
        let mut partial_cline = false;
        let mut unreadable_cline = false;
        for (boundary, rules) in clines {
            if rules.hline {
                // An `\hline` at this boundary already covers every column.
            } else if rules.cline_spans(widest) {
                if boundary < 32 {
                    row_seps |= 1 << boundary;
                    dashed_rows &= !(1 << boundary);
                }
            } else if rules.cline_unreadable {
                unreadable_cline = true;
            } else {
                partial_cline = true;
            }
        }
        if partial_cline {
            self.warn_with_code(
                "\\cline over only some columns was dropped; only full-width horizontal rules are representable",
                DiagnosticCode::ReaderInterpretation,
            );
        }
        if unreadable_cline {
            self.warn_with_code(
                "\\cline without a readable column range was dropped",
                DiagnosticCode::ReaderInterpretation,
            );
        }
        Ok((rest, (rows, row_seps, dashed_rows)))
    }

    fn parse_table_row<'a>(
        &mut self,
        input: &'a str,
        limit: usize,
        widest: &mut usize,
    ) -> IResult<&'a str, Vec<SmallVec<[NodeId; 8]>>> {
        let mut raw: Vec<(SmallVec<[NodeId; 8]>, ColortblCell)> = Vec::with_capacity(4);
        let mut rest = input;
        let (r, first) = self.parse_table_cell_colortbl(rest, limit)?;
        let mut occupied = self
            .arena
            .table_cell_wrapper(&first.0)
            .map_or(1, |(_, span)| span);
        raw.push(first);
        rest = r;
        loop {
            self.ensure_node_budget(rest)?;
            let saved = rest;
            match parse_cell_separator(rest) {
                Ok((after_sep, ())) => {
                    if occupied >= limit {
                        return Err(self.table_length_error(after_sep));
                    }
                    let (r, cell) = self.parse_table_cell_colortbl(after_sep, limit - occupied)?;
                    occupied += self
                        .arena
                        .table_cell_wrapper(&cell.0)
                        .map_or(1, |(_, span)| span);
                    raw.push(cell);
                    rest = r;
                },
                Err(nom::Err::Failure(e)) => return Err(nom::Err::Failure(e)),
                Err(_) => {
                    rest = saved;
                    break;
                },
            }
        }
        *widest = (*widest).max(occupied);
        // A `\rowcolor` on any cell (conventionally the first) colors the row.
        let row_bg = raw.iter().find_map(|(_, cc)| cc.row_bg.clone());
        let mut cells = Vec::with_capacity(raw.len());
        for (ids, cc) in raw {
            if self.check_node_limit() {
                break;
            }
            // Cell precedence: `\cellcolor` overrides the row background.
            match cc.cell_bg.or_else(|| row_bg.clone()) {
                Some(color) if !color.is_empty() => cells.push(self.wrap_cell_bg(ids, &color)),
                _ => cells.push(ids),
            }
        }
        Ok((rest, cells))
    }

    /// Wrap a cell's content nodes in a [`CompactNode::Boxed`] with the given
    /// background color (no border), producing a single-element cell.
    fn wrap_cell_bg(
        &mut self,
        mut ids: SmallVec<[NodeId; 8]>,
        color: &str,
    ) -> SmallVec<[NodeId; 8]> {
        self.edit_table_cell(&mut ids, |parser, nodes| {
            let span = parser.arena.push_children_deferred(nodes);
            let content = parser.arena.push_node(CompactNode::Row(span));
            let bg_color = parser.arena.push_str(color);
            let border_color = parser.arena.push_str("");
            let boxed = parser.arena.push_node(CompactNode::Boxed {
                content,
                bg_color,
                border_color,
                shape: BoxShape::CellBackground,
            });
            nodes.clear();
            nodes.push(boxed);
        });
        ids
    }

    /// Parse one table cell, first consuming any leading colortbl directives
    /// (`\cellcolor`, `\rowcolor`, `\columncolor`, `\arrayrulecolor`) and
    /// returning their resolved backgrounds alongside the cell body.
    fn parse_table_cell_colortbl<'a>(
        &mut self,
        input: &'a str,
        remaining_columns: usize,
    ) -> IResult<&'a str, (SmallVec<[NodeId; 8]>, ColortblCell)> {
        let mut rest = input;
        let mut cc = ColortblCell::default();
        loop {
            let (r, _) = ws(rest)?;
            rest = r;
            if let Some(after) = strip_control_word(rest, "cellcolor")
                && let Ok((r2, color)) = self.parse_colortbl_color(after)
            {
                cc.cell_bg = Some(color);
                rest = r2;
                continue;
            }
            // Inline `\columncolor` (best-effort): color the cell it appears in.
            // Full `>{\columncolor{..}}` column-spec support is deferred.
            if let Some(after) = strip_control_word(rest, "columncolor")
                && let Ok((r2, color)) = self.parse_colortbl_color(after)
            {
                if cc.cell_bg.is_none() {
                    cc.cell_bg = Some(color);
                }
                rest = r2;
                continue;
            }
            if let Some(after) = strip_control_word(rest, "rowcolor")
                && let Ok((r2, color)) = self.parse_colortbl_color(after)
            {
                cc.row_bg = Some(color);
                rest = r2;
                continue;
            }
            // `\arrayrulecolor` is deferred: rule colors are not representable
            // on the Array node, so accept and ignore the argument gracefully.
            if let Some(after) = strip_control_word(rest, "arrayrulecolor")
                && let Ok((r2, _)) = self.parse_colortbl_color(after)
            {
                rest = r2;
                continue;
            }
            break;
        }
        if let Some(after) = strip_control_word(rest, "multicolumn") {
            // An alignment override belongs to a cell template. Recognizing
            // it here keeps it out of unrelated math lists and nested groups.
            self.ensure_node_budget(rest)?;
            let (after, (span, alignment, left_boundaries, right_boundaries, content, cell_bg)) =
                self.parse_multicolumn(after, remaining_columns)?;
            if cell_bg.is_some() {
                cc.cell_bg = cell_bg;
            }
            let (rest, mut trailing) = self.parse_table_cell(after)?;
            if trailing.is_empty() {
                let has_boundaries = !left_boundaries.is_empty() || !right_boundaries.is_empty();
                let left_boundaries = self.arena.push_span_boundaries(&left_boundaries);
                let right_boundaries = self.arena.push_span_boundaries(&right_boundaries);
                trailing.push(self.arena.push_node(if span == 1 && !has_boundaries {
                    CompactNode::AlignedCell { alignment, content }
                } else {
                    CompactNode::SpannedCell {
                        alignment,
                        span,
                        left_boundaries,
                        right_boundaries,
                        content,
                    }
                }));
            } else {
                trailing.insert(0, content);
            }
            return Ok((rest, (trailing, cc)));
        }
        let (rest, ids) = self.parse_table_cell(rest)?;
        Ok((rest, (ids, cc)))
    }

    fn parse_table_cell<'a>(&mut self, input: &'a str) -> IResult<&'a str, SmallVec<[NodeId; 8]>> {
        self.table_cells += 1;
        let result = self.parse_table_cell_inner(input);
        self.table_cells -= 1;
        result
    }

    fn parse_table_cell_inner<'a>(
        &mut self,
        input: &'a str,
    ) -> IResult<&'a str, SmallVec<[NodeId; 8]>> {
        let mut ids = SmallVec::new();
        let mut rest = input;
        loop {
            self.ensure_node_budget(rest)?;
            let (r, _) = ws(rest)?;
            rest = r;
            match self.parse_cell_element(rest) {
                Ok((r, id)) => {
                    ids.push(id);
                    rest = r;
                },
                Err(nom::Err::Failure(e)) => return Err(nom::Err::Failure(e)),
                Err(_) => break,
            }
        }
        Ok((rest, self.resolve_infix_fraction(ids)))
    }

    fn parse_cell_element<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        // Stop at &, \\, \cr, or \end
        if input.starts_with('&')
            || input.starts_with("\\\\")
            || strip_control_word(input, "end").is_some()
            || is_cr_row_separator(input)
            || input.is_empty()
        {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Eof,
            )));
        }
        // Handle leading ^/_ /' with implicit empty base in table cells
        if input.starts_with('^')
            || input.starts_with('_')
            || (!self.in_operator_name && input.starts_with('\''))
        {
            self.ensure_node_budget(input)?;
            let base = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
            return self.parse_scripts(input, base);
        }
        let result = self.parse_element(input);
        if let Ok((rest, id)) = result {
            self.record_element_range(input, rest, id);
        }
        result
    }

    // -----------------------------------------------------------------------
    // Lenient recovery
    // -----------------------------------------------------------------------

    pub(crate) fn parse_lenient_remainder(
        &mut self,
        mut input: &str,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> SmallVec<[NodeId; 8]> {
        let mut ids = SmallVec::new();
        while !input.is_empty() {
            if self.check_node_limit() {
                break;
            }
            if !self.charge_recovery_work(input) {
                let sid = self.arena.push_str(input);
                ids.push(
                    self.arena
                        .push_node(CompactNode::Text(TextStyle::Normal, sid)),
                );
                diagnostics.push(Diagnostic {
                    kind: DiagnosticKind::Warning,
                    message:
                        "recovery work limit reached; treated the remaining input as literal text"
                            .into(),
                    span: None,
                });
                self.check_node_limit();
                break;
            }
            match self.parse_node_list(input) {
                Ok(("", parsed)) => {
                    ids.extend(parsed);
                    break;
                },
                Ok((rest, parsed)) => {
                    ids.extend(parsed);
                    if let Some(ch) = rest.chars().next() {
                        diagnostics.push(Diagnostic {
                            kind: DiagnosticKind::Warning,
                            message: format!("skipped unexpected character: {ch:?}"),
                            span: None,
                        });
                        input = &rest[ch.len_utf8()..];
                    } else {
                        break;
                    }
                },
                Err(error) => {
                    // Structural and arena limits are fatal in both modes.
                    // In particular, do not turn a depth failure into another
                    // recovery attempt from a shorter suffix.
                    self.check_node_limit();
                    if self.abort.is_some() {
                        break;
                    }
                    // A scoped declaration can fail after consuming a large
                    // prefix (for example, a deeply nested legacy-font
                    // reproducer). Resume at the parser's error cursor when
                    // it is a strict suffix of the current input; retrying
                    // from the first byte would repeatedly rebuild the same
                    // discarded prefix until the node budget is exhausted.
                    let error_input = match error {
                        nom::Err::Error(inner) | nom::Err::Failure(inner) => inner.input,
                        nom::Err::Incomplete(_) => input,
                    };
                    if let Some(consumed) = input.strip_suffix(error_input)
                        && !consumed.is_empty()
                    {
                        let sid = self.arena.push_str(consumed);
                        ids.push(
                            self.arena
                                .push_node(CompactNode::Text(TextStyle::Normal, sid)),
                        );
                        diagnostics.push(Diagnostic {
                            kind: DiagnosticKind::Warning,
                            message: "treated malformed scoped input as literal text".into(),
                            span: None,
                        });
                        input = error_input;
                        continue;
                    }
                    if let Some(ch) = input.chars().next() {
                        let sid = self.push_char_str(ch);
                        ids.push(
                            self.arena
                                .push_node(CompactNode::Text(TextStyle::Normal, sid)),
                        );
                        diagnostics.push(Diagnostic {
                            kind: DiagnosticKind::Warning,
                            message: format!("treated as text: {ch:?}"),
                            span: None,
                        });
                        input = &input[ch.len_utf8()..];
                        if self.check_node_limit() {
                            break;
                        }
                    } else {
                        break;
                    }
                },
            }
        }
        ids
    }
}

#[cfg(test)]
mod tests {
    use super::{LatexCompactParser, consume_limit_modifiers};
    use crate::ast::LimitStyle;
    use crate::error::Error;

    /// The control sequences `is_genfrac_delimiter` takes: exactly these, on
    /// both sides but `\lparen` (left) and `\rparen` (right).
    #[test]
    fn genfrac_delimiter_names_are_exactly_tex_and_katex_ones() {
        const BOTH: [&str; 39] = [
            "{",
            "}",
            "|",
            "lbrace",
            "rbrace",
            "lbrack",
            "rbrack",
            "langle",
            "rangle",
            "lfloor",
            "rfloor",
            "lceil",
            "rceil",
            "vert",
            "Vert",
            "lvert",
            "rvert",
            "lVert",
            "rVert",
            "backslash",
            "uparrow",
            "downarrow",
            "updownarrow",
            "Uparrow",
            "Downarrow",
            "Updownarrow",
            "lgroup",
            "rgroup",
            "lmoustache",
            "rmoustache",
            "arrowvert",
            "Arrowvert",
            "bracevert",
            "ulcorner",
            "urcorner",
            "llcorner",
            "lrcorner",
            "llbracket",
            "rrbracket",
        ];
        let takes = |name: &str, left| super::is_genfrac_delimiter(&format!("\\{name}"), left);
        for name in BOTH {
            assert!(takes(name, true) && takes(name, false), "{name}");
        }
        assert!(takes("lparen", true) && !takes("lparen", false));
        assert!(takes("rparen", false) && !takes("rparen", true));
        let mut others: Vec<String> = Vec::new();
        for name in BOTH.iter().chain(&["lparen", "rparen"]) {
            for cut in 0..name.len() {
                others.push(name[..cut].to_string());
                others.push(format!("{}x{}", &name[..cut], &name[cut..]));
                others.push(format!("{}\u{e9}{}", &name[..cut], &name[cut + 1..]));
            }
            others.push(format!("{name}x"));
            others.push(name.to_uppercase());
        }
        others.extend(
            [
                "rlcorner",
                "rrcorner",
                "lrbracket",
                "rlbracket",
                "Lvert",
                "dparen",
                "mid",
                "lbag",
            ]
            .map(String::from),
        );
        for name in others {
            if BOTH.contains(&name.as_str()) || name == "lparen" || name == "rparen" {
                continue;
            }
            assert!(!takes(&name, true) && !takes(&name, false), "{name}");
        }
    }

    #[test]
    fn no_builtin_macro_reads_as_an_undefined_command() {
        // The shortcut in `reads_as_undefined_command` agrees with parsing.
        for (name, _, _) in crate::latex::packages::builtin_macros() {
            let spelling = format!("\\{name}");
            if !crate::ast::undefined::is_control_word(&spelling) {
                continue;
            }
            let Ok(parsed) = super::parse_compact(&spelling, &crate::Config::default()) else {
                continue;
            };
            let arena = &parsed.expr.arena;
            let itself = matches!(arena.children(parsed.expr.roots), [only]
                if arena.undefined_command(*only) == Some(spelling.as_str()));
            assert_eq!(
                super::reads_as_undefined_command(&spelling),
                itself,
                "{spelling}"
            );
        }
    }

    #[test]
    fn limit_modifier_scan_preserves_unmatched_newline() {
        let (rest, style) = consume_limit_modifiers("\\limits\nx");
        assert_eq!(style, Some(LimitStyle::AboveBelow));
        assert_eq!(rest, "\nx");
    }

    /// `outer` around itself `levels` times, around 300 `\rm`: text TeX
    /// adds no node for, so only the rewrite budget can stop the reading.
    fn nest(outer: &str, levels: usize) -> String {
        let mut text = "\\rm".repeat(300);
        for _ in 0..levels {
            text = outer.replace('@', &text);
        }
        text
    }

    /// Parse `input` alone, returning whether it read and the rewritten
    /// bytes read and allowed.
    fn rewrite_bytes(input: &str) -> (bool, usize, usize, Option<Error>) {
        let mut parser = LatexCompactParser::with_capacity(
            input.len(),
            Some(crate::error::DEFAULT_MAX_NODES),
            false,
        );
        parser.open_text(input);
        let ok = parser.parse_node_list(input).is_ok();
        let (read, limit) = parser.rewrite_bytes;
        (ok, read, limit, parser.abort)
    }

    #[test]
    fn nested_unit_fractions_read_linear_text() {
        // Each level writes the `//` fraction holding the next `\pu` four
        // times, but only the first copy is read (the others are copies of
        // its tree), so each level's rewrite is at most five times the
        // source, not four times the level below. The copies are nodes,
        // fourfold a level, until the node limit stops them.
        for outer in [r"\pu{a//@}", r"\pu{@//a}", r"\ce{A->[\pu{a//@}]B}"] {
            for levels in 1..=12 {
                let input = nest(outer, levels);
                let (ok, read, limit, abort) = rewrite_bytes(&input);
                let nodes = matches!(
                    abort,
                    Some(Error::LimitExceeded {
                        kind: crate::error::LimitKind::Nodes,
                        ..
                    })
                );
                assert!(
                    ok && abort.is_none() || nodes,
                    "{outer} {levels}: {abort:?}"
                );
                assert!(levels > 6 || !nodes, "{outer} {levels}");
                assert!(
                    read <= (5 * levels + 4) * input.len(),
                    "{outer} {levels}: {read}"
                );
                assert!(read < limit);
            }
        }
    }

    #[test]
    fn package_rewrites_read_at_most_the_rewrite_cap() {
        // siunitx writes a list's unit once per item: eightfold a level.
        let mut capped = 0;
        for levels in 1..=8 {
            let input = nest("\\SIlist{1;2;3;4;5;6;7;8}{@}", levels);
            let (ok, read, limit, abort) = rewrite_bytes(&input);
            assert_eq!(limit, super::rewrite_cap(input.len()));
            // The rewrite that crossed the cap is counted but not read; one
            // is at most eight times the text it copies.
            assert!(
                read <= limit + 16 * input.len(),
                "{levels} levels: read {read}"
            );
            if read > limit {
                capped += 1;
                assert!(!ok);
                assert!(
                    matches!(&abort, Some(Error::LatexParse { message, .. })
                        if message.contains("package rewrites")),
                    "{levels} levels: {abort:?}"
                );
            } else {
                assert!(ok && abort.is_none(), "{levels} levels");
            }
        }
        assert!(capped >= 3, "{capped}");
    }

    #[test]
    fn the_rewrite_cap_follows_the_source() {
        // Macros make 49 KB of `\rm` of a source of 600 bytes, and the lists
        // read that 32 times: under 64 times the text the macros make, over
        // 64 times the source (256 KiB at least).
        let mut source = String::from("\\def\\ya{\\rm\\rm}");
        for level in b'b'..=b'n' {
            let (name, previous) = (level as char, (level - 1) as char);
            source.push_str(&format!("\\def\\y{name}{{\\y{previous}\\y{previous}}}"));
        }
        source.push_str("\\SIlist{1;2;3;4;5;6;7;8}{\\SIlist{1;2;3;4}{\\yn}}");
        let error = super::parse_compact(&source, &crate::Config::default())
            .err()
            .map(|e| e.to_string());
        assert!(
            error
                .as_deref()
                .is_some_and(|e| e.contains("package rewrites")),
            "{error:?}"
        );
    }

    #[test]
    fn a_style_choice_read_once_is_the_tree_read_four_times() {
        // Read in the source, the rewrite's `\mathchoice` is read branch by
        // branch; read in the rewrite, its fraction is read once and copied.
        let lenient = crate::Config::default().with_strictness(crate::Strictness::Lenient);
        for body in [
            "kJ//mol",
            r"1 kJ//\pu{2 mol//s}",
            r"\pu{1 m//s}//\pu{2 mol//s}",
            r"a//\ce{H2O}",
            r"x_a2//\SI{1}{\kilo}",
            r"{m//s}//{\pu{a//b}2}",
            r"a//\pu{\frac12//\color{red}{b}\boxed{c}}",
            r"a//\pu{\begin{matrix}a&b\\c&d\end{matrix}//\text{x}}",
        ] {
            let rewritten = crate::latex::mhchem::pu_to_latex(body);
            for config in [crate::Config::default(), lenient] {
                let read = |input: &str| {
                    crate::convert::from_latex_with(input, &config).map(|parsed| {
                        (
                            parsed.to_latex().unwrap(),
                            parsed.to_mathml().unwrap(),
                            format!("{:?}", parsed.expr()),
                        )
                    })
                };
                let once = read(&format!("\\pu{{{body}}}"));
                let branches = read(&rewritten);
                match (once, branches) {
                    (Ok(once), Ok(branches)) => assert_eq!(once, branches, "{body}"),
                    (once, branches) => {
                        assert_eq!(once.is_ok(), branches.is_ok(), "{body}");
                    },
                }
            }
        }
    }

    #[test]
    fn nested_and_many_unit_fractions_stay_within_the_rewrite_cap() {
        let config = crate::Config::default();
        let nested = [
            (r"\pu{1 kJ//\pu{2 mol//\pu{3 m//s}}}\quad ", 1000),
            (r"\pu{1 kJ//\pu{2 mol//\pu{3 m//\pu{4 K//s}}}}\quad ", 100),
            (
                r"\pu{1 kJ//\pu{2 mol//\pu{3 m//\pu{4 K//\pu{5 g//s}}}}}\quad ",
                30,
            ),
            // Each is rewritten once, at about 16 times its length.
            (r"\pu{a//b}\ce{A->B}\SI{1}{\metre}", 20_000),
        ];
        for (one, copies) in nested {
            let input = one.repeat(copies);
            let parsed = super::parse_compact(&input, &config);
            assert!(parsed.is_ok(), "{one} ×{copies}: {:?}", parsed.err());
        }
    }

    #[test]
    fn node_limit_stops_array_materialization_at_the_next_node() {
        let input = r"\begin{matrix}a&b\\c&d\end{matrix}";
        let mut parser = LatexCompactParser::with_capacity(input.len(), Some(2), false);
        let result = parser.parse_node_list(input);

        assert!(matches!(result, Err(nom::Err::Failure(_))));
        assert_eq!(parser.arena.node_count(), 3);
        assert!(matches!(
            parser.abort,
            Some(Error::LimitExceeded {
                kind: crate::error::LimitKind::Nodes,
                limit: 2
            })
        ));
    }

    #[test]
    fn specialized_builders_stop_at_small_node_limits() {
        let cases = [
            (
                r"\begin{prooftree}\AxiomC{$A$}\AxiomC{$B$}\BinaryInfC{$C$}\end{prooftree}",
                7,
            ),
            (r"\xymatrix{A\ar[r]^B & C\\D & E}", 5),
            (r"\begin{numcases}{f(x)=}x&x>0\\-x&x\le0\end{numcases}", 5),
        ];
        for (input, expected_nodes) in cases {
            let mut parser = LatexCompactParser::with_capacity(input.len(), Some(4), false);
            let result = parser.parse_node_list(input);
            assert!(matches!(result, Err(nom::Err::Failure(_))));
            assert!(matches!(
                parser.abort,
                Some(Error::LimitExceeded {
                    kind: crate::error::LimitKind::Nodes,
                    limit: 4
                })
            ));
            assert_eq!(parser.arena.node_count(), expected_nodes);
        }
    }

    #[test]
    fn native_spans_check_grid_capacity_before_reading_the_body() {
        let too_large = r"\multicolumn{999999999999999999999}{c}{unused}";
        let past_column = r"a&\multicolumn{2}{r}{unused}";
        for (src, expected_strings) in [(too_large, 0), (past_column, 1)] {
            let mut parser = LatexCompactParser::with_capacity(src.len(), None, false);
            assert!(matches!(
                parser.parse_table_row(src, 2, &mut 0),
                Err(nom::Err::Failure(_))
            ));
            assert!(matches!(
                parser.abort,
                Some(Error::LimitExceeded {
                    kind: crate::error::LimitKind::ListLength,
                    ..
                })
            ));
            assert_eq!(parser.arena.string_count(), expected_strings);
        }
        let mut parser = LatexCompactParser::with_capacity(32, None, false);
        let mut width = 0;
        assert!(
            parser
                .parse_table_row(r"\multicolumn{2}{c}{x}", 2, &mut width)
                .is_ok()
        );
        assert_eq!(width, 2);
        // The first row fixes the stride. Reject an extra row before parsing
        // its content or materializing any of the rectangle's empty slots.
        let mut parser = LatexCompactParser::with_capacity(96, None, false);
        assert!(matches!(
            parser.parse_table_body(r"\multicolumn{65535}{c}{x}\\unused"),
            Err(nom::Err::Failure(_))
        ));
        assert!(matches!(
            parser.abort,
            Some(Error::LimitExceeded {
                kind: crate::error::LimitKind::ListLength,
                ..
            })
        ));
        assert!(parser.arena.node_count() < 8);
    }

    #[test]
    fn whole_cell_wrappers_survive_style_struts_and_colortbl() {
        for source in [
            r"\begin{smallmatrix}\multicolumn{2}{r}{ab}&c\end{smallmatrix}",
            r"\begin{array}{ccc}\rowcolor{red}\multicolumn{2}{r}{ab}&c\end{array}",
            r"\begin{array}{ccc}a&\multicolumn{2}{r}{bc}\\[4pt]x&y&z\end{array}",
        ] {
            let parsed = crate::from_latex(source).unwrap();
            let latex = parsed.to_latex().unwrap();
            assert!(latex.contains(r"\multicolumn{2}"), "{source}: {latex}");
            let reparsed = crate::from_latex(&latex).unwrap();
            assert_eq!(latex, reparsed.to_latex().unwrap(), "{source}");
            assert!(
                reparsed.to_mathml().unwrap().contains("columnspan=\"2\""),
                "{latex}"
            );
            #[cfg(feature = "render")]
            assert_eq!(
                crate::test_svg::drawing(parsed.to_svg().unwrap()),
                crate::test_svg::drawing(reparsed.to_svg().unwrap()),
                "{source}: {latex}"
            );
        }
    }

    /// Reading a run of numbers parted by white space, or of commands adding
    /// nothing to the list, looks at each of its parts a few times, not once
    /// for each part before it: 5,000 numbers once took 12.5 million steps.
    #[test]
    fn runs_are_looked_ahead_over_in_linear_steps() {
        use super::{LOOK_AHEAD_BUDGET, LOOK_AHEAD_STEPS};
        const PARTS: usize = 5_000;
        let f = '\u{2061}';
        let runs = [
            "1 ".repeat(PARTS),
            "1\t".repeat(PARTS),
            "1\r\n".repeat(PARTS),
            "1.5 ".repeat(PARTS),
            "1 2.5 ".repeat(PARTS / 2),
            format!("{}2^n", "1 ".repeat(PARTS)),
            format!("{}2'", "1 ".repeat(PARTS)),
            format!("{}{f}x", "1 ".repeat(PARTS)),
            format!("{}{f}x", "1.5 ".repeat(PARTS)),
            format!("{f}{}", "1 ".repeat(PARTS)),
            format!("{}{f}{}", "1 ".repeat(PARTS / 2), "1 ".repeat(PARTS / 2)),
            format!("{}2{{{f}x}}", "1 ".repeat(PARTS)),
            format!("\\mathrm{{{}}}", "1 ".repeat(PARTS)),
            "\\relax".repeat(PARTS),
            "\\nonumber ".repeat(PARTS),
            "\\notag\\relax ".repeat(PARTS / 2),
            format!("x{}^2", "\\relax ".repeat(PARTS)),
        ];
        let run = move || {
            for input in &runs {
                LOOK_AHEAD_STEPS.with(|steps| steps.set(0));
                LOOK_AHEAD_BUDGET.with(|budget| budget.set(4 * PARTS));
                let parsed = std::panic::catch_unwind(|| {
                    super::parse_compact(input, &crate::error::Config::default())
                });
                LOOK_AHEAD_BUDGET.with(|budget| budget.set(usize::MAX));
                let steps = LOOK_AHEAD_STEPS.with(std::cell::Cell::get);
                let head: String = input.chars().take(24).collect();
                match parsed {
                    Ok(parsed) => drop(parsed.unwrap_or_else(|e| panic!("{head:?}: {e}"))),
                    Err(_) => panic!("{head:?}…: over {} steps ({steps})", 4 * PARTS),
                }
            }
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(run)
            .unwrap()
            .join()
            .unwrap();
    }
}
