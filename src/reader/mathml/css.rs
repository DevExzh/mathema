//! Inline `style` declarations as CSS reads them: tokens (CSS Syntax 3 §4),
//! the list of declarations (§5.4.5, §5.4.6), and the value each property
//! the reader keeps has after the cascade (CSS Cascade 5 §6.1, §6.4).
//!
//! The text is lexed in place, one declaration at a time, keeping at most
//! [`MAX_COMPONENTS`] component values of it: the memory is bounded by the
//! longest name, whatever the style's length. A style longer than
//! [`MAX_STYLE_BYTES`] is not read at all.

use std::borrow::Cow;

use crate::ast::Rational;

/// The longest `style` read; a longer one is not represented.
pub(super) const MAX_STYLE_BYTES: usize = 64 * 1024;

/// The most component values of a declaration that are kept; the
/// properties read take at most a few, and a longer value is valid CSS
/// the reader does not represent.
const MAX_COMPONENTS: usize = 16;

/// A CSS token, as a span of the style. A name keeps its escapes decoded.
#[derive(Clone, Debug, PartialEq)]
enum Kind<'a> {
    Ident(Cow<'a, str>),
    /// A function's name; its arguments follow, up to the matching `)`.
    Function(Cow<'a, str>),
    AtKeyword,
    Hash(Cow<'a, str>),
    Str,
    BadStr,
    Url,
    BadUrl,
    Delim(u8),
    /// A number as written.
    Number(&'a str),
    Percentage(&'a str),
    /// A number as written and its unit.
    Dimension(&'a str, Cow<'a, str>),
    Whitespace,
    Colon,
    Semicolon,
    Comma,
    /// `(`, `[` or `{`.
    Open(u8),
    /// `)`, `]` or `}`.
    Close(u8),
}

fn is_whitespace(byte: Option<u8>) -> bool {
    matches!(byte, Some(b' ' | b'\t' | b'\n' | b'\r' | b'\x0c'))
}

fn is_newline(byte: Option<u8>) -> bool {
    matches!(byte, Some(b'\n' | b'\r' | b'\x0c'))
}

/// A letter, `_`, a non-ASCII character (any byte of one) or NUL, which
/// CSS reads as U+FFFD.
fn is_name_start(byte: Option<u8>) -> bool {
    byte.is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80 || byte == 0)
}

fn is_name(byte: Option<u8>) -> bool {
    is_name_start(byte) || byte.is_some_and(|byte| byte.is_ascii_digit() || byte == b'-')
}

fn is_digit(byte: Option<u8>) -> bool {
    byte.is_some_and(|byte| byte.is_ascii_digit())
}

/// §4.3.8.
fn is_escape(first: Option<u8>, second: Option<u8>) -> bool {
    first == Some(b'\\') && second.is_some() && !is_newline(second)
}

/// The tokens of a style, in place (§4.3.1). A comment is no token.
struct Lexer<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Lexer<'a> {
    fn peek(&self, offset: usize) -> Option<u8> {
        self.text.as_bytes().get(self.at + offset).copied()
    }

    /// §4.3.9, at `offset`.
    fn starts_ident(&self, offset: usize) -> bool {
        let (a, b, c) = (
            self.peek(offset),
            self.peek(offset + 1),
            self.peek(offset + 2),
        );
        match a {
            Some(b'-') => is_name_start(b) || b == Some(b'-') || is_escape(b, c),
            Some(b'\\') => is_escape(a, b),
            _ => is_name_start(a),
        }
    }

    /// §4.3.10.
    fn starts_number(&self) -> bool {
        let (a, b, c) = (self.peek(0), self.peek(1), self.peek(2));
        match a {
            Some(b'+' | b'-') => is_digit(b) || (b == Some(b'.') && is_digit(c)),
            Some(b'.') => is_digit(b),
            _ => is_digit(a),
        }
    }

    /// Skip an escape after its backslash (§4.3.7).
    fn skip_escape(&mut self) {
        let Some(byte) = self.peek(0) else { return };
        if byte.is_ascii_hexdigit() {
            let mut digits = 0;
            while digits < 6 && self.peek(0).is_some_and(|byte| byte.is_ascii_hexdigit()) {
                self.at += 1;
                digits += 1;
            }
            if self.peek(0) == Some(b'\r') && self.peek(1) == Some(b'\n') {
                self.at += 2;
            } else if is_whitespace(self.peek(0)) {
                self.at += 1;
            }
        } else {
            // One character, whatever its length.
            self.at += self.text[self.at..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
        }
    }

    /// The span of a name (§4.3.11).
    fn name(&mut self) -> &'a str {
        let start = self.at;
        loop {
            let byte = self.peek(0);
            if is_name(byte) {
                self.at += 1;
            } else if is_escape(byte, self.peek(1)) {
                self.at += 1;
                self.skip_escape();
            } else {
                return &self.text[start..self.at];
            }
        }
    }

    /// §4.3.12, as written.
    fn number(&mut self) -> &'a str {
        let start = self.at;
        if matches!(self.peek(0), Some(b'+' | b'-')) {
            self.at += 1;
        }
        while is_digit(self.peek(0)) {
            self.at += 1;
        }
        if self.peek(0) == Some(b'.') && is_digit(self.peek(1)) {
            self.at += 1;
            while is_digit(self.peek(0)) {
                self.at += 1;
            }
        }
        if matches!(self.peek(0), Some(b'e' | b'E'))
            && (is_digit(self.peek(1))
                || (matches!(self.peek(1), Some(b'+' | b'-')) && is_digit(self.peek(2))))
        {
            self.at += 2;
            while is_digit(self.peek(0)) {
                self.at += 1;
            }
        }
        &self.text[start..self.at]
    }

    /// §4.3.3.
    fn numeric(&mut self) -> Kind<'a> {
        let number = self.number();
        if self.starts_ident(0) {
            Kind::Dimension(number, decode(self.name()))
        } else if self.peek(0) == Some(b'%') {
            self.at += 1;
            Kind::Percentage(number)
        } else {
            Kind::Number(number)
        }
    }

    /// §4.3.4.
    fn ident_like(&mut self) -> Kind<'a> {
        let name = decode(self.name());
        if self.peek(0) != Some(b'(') {
            return Kind::Ident(name);
        }
        self.at += 1;
        if name.eq_ignore_ascii_case("url") {
            while is_whitespace(self.peek(0)) && is_whitespace(self.peek(1)) {
                self.at += 1;
            }
            let next = if is_whitespace(self.peek(0)) {
                self.peek(1)
            } else {
                self.peek(0)
            };
            if !matches!(next, Some(b'"' | b'\'')) {
                return self.url();
            }
        }
        Kind::Function(name)
    }

    /// §4.3.5, after the opening quote.
    fn string(&mut self, end: u8) -> Kind<'a> {
        loop {
            match self.peek(0) {
                None => return Kind::Str,
                Some(byte) if byte == end => {
                    self.at += 1;
                    return Kind::Str;
                },
                byte if is_newline(byte) => return Kind::BadStr,
                Some(b'\\') => {
                    self.at += 1;
                    if self.peek(0) == Some(b'\r') && self.peek(1) == Some(b'\n') {
                        self.at += 2;
                    } else if is_newline(self.peek(0)) {
                        self.at += 1;
                    } else {
                        self.skip_escape();
                    }
                },
                Some(_) => self.at += 1,
            }
        }
    }

    /// §4.3.6, after `url(`.
    fn url(&mut self) -> Kind<'a> {
        while is_whitespace(self.peek(0)) {
            self.at += 1;
        }
        loop {
            let byte = self.peek(0);
            self.at += usize::from(byte.is_some());
            match byte {
                None | Some(b')') => return Kind::Url,
                byte if is_whitespace(byte) => {
                    while is_whitespace(self.peek(0)) {
                        self.at += 1;
                    }
                    return match self.peek(0) {
                        None => Kind::Url,
                        Some(b')') => {
                            self.at += 1;
                            Kind::Url
                        },
                        Some(_) => self.bad_url(),
                    };
                },
                Some(b'"' | b'\'' | b'(') => return self.bad_url(),
                Some(byte) if byte < 0x20 || byte == 0x7f => return self.bad_url(),
                Some(b'\\') => {
                    if is_escape(Some(b'\\'), self.peek(0)) {
                        self.skip_escape();
                    } else {
                        return self.bad_url();
                    }
                },
                Some(_) => {},
            }
        }
    }

    /// §4.3.14.
    fn bad_url(&mut self) -> Kind<'a> {
        loop {
            let byte = self.peek(0);
            self.at += usize::from(byte.is_some());
            match byte {
                None | Some(b')') => return Kind::BadUrl,
                Some(b'\\') if is_escape(Some(b'\\'), self.peek(0)) => self.skip_escape(),
                Some(_) => {},
            }
        }
    }
}

impl<'a> Iterator for Lexer<'a> {
    /// The token and where it starts.
    type Item = (Kind<'a>, usize);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let byte = self.peek(0)?;
            if byte == b'/' && self.peek(1) == Some(b'*') {
                // A comment, to its end or the style's.
                self.at = self.text[self.at + 2..]
                    .find("*/")
                    .map_or(self.text.len(), |end| self.at + 2 + end + 2);
                continue;
            }
            let start = self.at;
            if is_whitespace(Some(byte)) {
                while is_whitespace(self.peek(0)) {
                    self.at += 1;
                }
                return Some((Kind::Whitespace, start));
            }
            let simple = |kind| (kind, 1);
            let (kind, length) = match byte {
                b'"' | b'\'' => {
                    self.at += 1;
                    return Some((self.string(byte), start));
                },
                b'#' if is_name(self.peek(1)) || is_escape(self.peek(1), self.peek(2)) => {
                    self.at += 1;
                    return Some((Kind::Hash(decode(self.name())), start));
                },
                b'(' | b'[' | b'{' => simple(Kind::Open(byte)),
                b')' | b']' | b'}' => simple(Kind::Close(byte)),
                b',' => simple(Kind::Comma),
                b':' => simple(Kind::Colon),
                b';' => simple(Kind::Semicolon),
                b'@' if self.starts_ident(1) => {
                    self.at += 1;
                    self.name();
                    return Some((Kind::AtKeyword, start));
                },
                _ if self.starts_number() => return Some((self.numeric(), start)),
                _ if self.starts_ident(0) => return Some((self.ident_like(), start)),
                _ => {
                    // One character.
                    let length = self.text[self.at..]
                        .chars()
                        .next()
                        .map_or(1, char::len_utf8);
                    (Kind::Delim(if length == 1 { byte } else { 0 }), length)
                },
            };
            self.at += length;
            return Some((kind, start));
        }
    }
}

/// A name with its escapes decoded (§4.3.7), borrowed where it has none.
fn decode(raw: &str) -> Cow<'_, str> {
    if !raw.bytes().any(|byte| byte == b'\\' || byte == 0) {
        return Cow::Borrowed(raw);
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\0' => out.push('\u{fffd}'),
            '\\' => {
                let Some(&next) = chars.peek() else {
                    out.push('\u{fffd}');
                    break;
                };
                if next.is_ascii_hexdigit() {
                    let mut value = 0_u32;
                    for _ in 0..6 {
                        match chars.peek().and_then(|c| c.to_digit(16)) {
                            Some(digit) => {
                                value = value * 16 + digit;
                                chars.next();
                            },
                            None => break,
                        }
                    }
                    if chars.peek() == Some(&'\r') {
                        chars.next();
                        if chars.peek() == Some(&'\n') {
                            chars.next();
                        }
                    } else if chars
                        .peek()
                        .is_some_and(|c| matches!(c, ' ' | '\t' | '\n' | '\x0c'))
                    {
                        chars.next();
                    }
                    out.push(match char::from_u32(value) {
                        Some(c) if value != 0 => c,
                        _ => '\u{fffd}',
                    });
                } else {
                    out.push(next);
                    chars.next();
                }
            },
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

/// A component value of a declaration's value that is not whitespace: its
/// first token, and its text, a function or block with all it holds.
#[derive(Clone, Debug)]
struct Component<'a> {
    kind: Kind<'a>,
    text: &'a str,
    /// The blocks the style's end closes in it (`rgb(0,0,255` at the end).
    unclosed: usize,
}

/// One declaration: its name, its first component values without
/// `!important`, whether it had that, and whether it has more components
/// than are kept.
struct Declaration<'a> {
    name: Cow<'a, str>,
    value: smallvec::SmallVec<[Component<'a>; 4]>,
    /// The value as written, for a warning.
    text: &'a str,
    important: bool,
    overflow: bool,
}

/// The declarations of a style (§5.3.11 and §5.4.5, "consume a list of
/// declarations"), one at a time: split at semicolons outside blocks and
/// functions; one that does not start with a name and a colon is dropped,
/// as is an at-rule.
struct Declarations<'a> {
    lexer: Lexer<'a>,
}

impl<'a> Declarations<'a> {
    /// Skip to the end of the declaration, at a semicolon outside blocks,
    /// after `kind`.
    fn skip(&mut self, kind: &Kind<'a>) {
        let mut depth = usize::from(matches!(kind, Kind::Function(_) | Kind::Open(_)));
        if depth == 0 && *kind == Kind::Semicolon {
            return;
        }
        for (kind, _) in self.lexer.by_ref() {
            match kind {
                Kind::Semicolon if depth == 0 => return,
                Kind::Function(_) | Kind::Open(_) => depth += 1,
                Kind::Close(_) => depth = depth.saturating_sub(1),
                _ => {},
            }
        }
    }
}

impl<'a> Iterator for Declarations<'a> {
    type Item = Declaration<'a>;

    fn next(&mut self) -> Option<Declaration<'a>> {
        loop {
            let (kind, _) = self.lexer.next()?;
            let name = match kind {
                Kind::Whitespace | Kind::Semicolon => continue,
                Kind::Ident(name) => name,
                kind => {
                    // An at-rule or a stray token: dropped.
                    self.skip(&kind);
                    continue;
                },
            };
            let colon = loop {
                match self.lexer.next() {
                    Some((Kind::Whitespace, _)) => continue,
                    Some((Kind::Colon, _)) => break true,
                    Some((Kind::Semicolon, _)) | None => break false,
                    Some((kind, _)) => {
                        self.skip(&kind);
                        break false;
                    },
                }
            };
            if !colon {
                continue;
            }
            let mut value = smallvec::SmallVec::new();
            let mut overflow = false;
            let mut count = 0_usize;
            // The last two components, for `!important`.
            let mut last: [Option<Component<'a>>; 2] = [None, None];
            let mut first_at = None;
            // Where the last three components end.
            let mut ends = [self.lexer.at; 3];
            // Blocks open in the current component, and where it started.
            let mut depth = 0_usize;
            let mut current: Option<(Kind<'a>, usize)> = None;
            let text = self.lexer.text;
            let mut finish = |kind: Kind<'a>, start: usize, stop: usize, unclosed: usize| {
                let component = Component {
                    kind,
                    text: &text[start..stop],
                    unclosed,
                };
                count += 1;
                if value.len() < MAX_COMPONENTS {
                    value.push(component.clone());
                } else {
                    overflow = true;
                }
                last = [last[1].take(), Some(component)];
            };
            loop {
                let Some((kind, start)) = self.lexer.next() else {
                    if let Some((kind, start)) = current.take() {
                        finish(kind, start, self.lexer.at, depth);
                        ends = [ends[1], ends[2], self.lexer.at];
                    }
                    break;
                };
                if depth == 0 && kind == Kind::Semicolon {
                    break;
                }
                let opens = matches!(kind, Kind::Function(_) | Kind::Open(_));
                if depth > 0 {
                    if opens {
                        depth += 1;
                    } else if matches!(kind, Kind::Close(_)) {
                        depth -= 1;
                        if depth == 0
                            && let Some((kind, start)) = current.take()
                        {
                            finish(kind, start, self.lexer.at, 0);
                            ends = [ends[1], ends[2], self.lexer.at];
                        }
                    }
                    continue;
                }
                if kind == Kind::Whitespace {
                    continue;
                }
                first_at.get_or_insert(start);
                if opens {
                    depth = 1;
                    current = Some((kind, start));
                } else {
                    finish(kind, start, self.lexer.at, 0);
                    ends = [ends[1], ends[2], self.lexer.at];
                }
            }
            let important = matches!(
                &last,
                [Some(Component { kind: Kind::Delim(b'!'), .. }), Some(Component { kind: Kind::Ident(word), .. })]
                    if word.eq_ignore_ascii_case("important")
            );
            if important {
                let count = count - 2;
                overflow = count > MAX_COMPONENTS;
                value.truncate(count.min(MAX_COMPONENTS));
            }
            let end = if important { ends[0] } else { ends[2] };
            let start = first_at.unwrap_or(end);
            return Some(Declaration {
                name,
                value,
                text: &text[start..end.max(start)],
                important,
                overflow,
            });
        }
    }
}

/// A side of a padding: a length in ems (zero in any unit is one), or
/// another valid one the reader keeps no box for (`2px`, `calc(…)`,
/// `inherit`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    Em(Rational),
    Other,
}

/// A color property: none (`background: none`, an inherited color), a
/// color (`transparent` is one), or a valid value the reader does not represent
/// (`var(--c)`, `inherit`), as written.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Paint<'a> {
    None,
    Color(Cow<'a, str>),
    Other(&'a str),
}

/// What the properties the reader keeps are after the cascade. `None` is
/// a property no valid declaration sets.
#[derive(Debug, Default)]
pub(super) struct Cascaded<'a> {
    /// Top, right, bottom, left.
    pub(super) padding: [Option<Side>; 4],
    pub(super) color: Option<Paint<'a>>,
    pub(super) background: Option<Paint<'a>>,
    pub(super) border_color: Option<Paint<'a>>,
    /// The last declaration of each paint dropped as invalid, for a warning.
    pub(super) invalid_color: Option<&'a str>,
    pub(super) invalid_background: Option<&'a str>,
    pub(super) invalid_border: Option<&'a str>,
    /// Whether a property other than these is declared, or the style is too
    /// long to read.
    pub(super) other: bool,
    /// Whether a property other than the paints is declared, or the style
    /// is too long to read.
    pub(super) unpainted: bool,
}

/// A longhand the cascade keeps.
#[derive(Clone, Copy)]
enum Longhand {
    Padding(usize),
    Color,
    Background,
    Border,
}

/// The value of one longhand a declaration sets.
enum Value<'a> {
    Side(Side),
    Paint(Paint<'a>),
}

/// The properties of an inline `style` after the cascade: a declaration
/// that is not valid is dropped, an `!important` one wins over the others
/// and the last of the rest wins, for each longhand a shorthand sets
/// (CSS Cascade 5 §6.4). A valid value the reader cannot represent wins as
/// any other, as `Other`.
pub(super) fn cascade<'a>(style: &'a str) -> Cascaded<'a> {
    let mut cascaded = Cascaded::default();
    if style.len() > MAX_STYLE_BYTES {
        cascaded.other = true;
        cascaded.unpainted = true;
        return cascaded;
    }
    // The winning declaration's importance, for each longhand.
    let mut important = [false; 7];
    let declarations = Declarations {
        lexer: Lexer { text: style, at: 0 },
    };
    for declaration in declarations {
        let name = declaration.name.to_ascii_lowercase();
        let parts: &[Component<'a>] = &declaration.value;
        let unknown = declaration.overflow || parts.iter().any(is_substitution);
        let sides = |sides: Option<[Side; 4]>| {
            sides.map(|sides| {
                (0..4)
                    .map(|side| (Longhand::Padding(side), Value::Side(sides[side])))
                    .collect::<smallvec::SmallVec<[_; 4]>>()
            })
        };
        let one = |longhand: Longhand, value: Option<Value<'a>>| {
            value.map(|value| smallvec::smallvec![(longhand, value)])
        };
        let set: Option<smallvec::SmallVec<[(Longhand, Value<'a>); 4]>> = match name.as_str() {
            "padding" => sides(if unknown {
                Some([Side::Other; 4])
            } else {
                padding(parts)
            }),
            "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
                let side = match name.as_str() {
                    "padding-top" => 0,
                    "padding-right" => 1,
                    "padding-bottom" => 2,
                    _ => 3,
                };
                let value = if unknown {
                    Some(Side::Other)
                } else {
                    one_side(parts)
                };
                one(Longhand::Padding(side), value.map(Value::Side))
            },
            "color" | "background-color" | "background" | "border-color" => {
                let value = if unknown {
                    Some(Paint::Other(""))
                } else {
                    match name.as_str() {
                        "color" => paint(parts, true),
                        "background-color" => paint(parts, false),
                        "background" => background(parts),
                        _ => border_color(parts),
                    }
                };
                let longhand = match name.as_str() {
                    "color" => Longhand::Color,
                    "border-color" => Longhand::Border,
                    _ => Longhand::Background,
                };
                let value = value.map(|value| match value {
                    Paint::Other(_) => Paint::Other(declaration.text),
                    value => value,
                });
                one(longhand, value.map(Value::Paint))
            },
            _ => {
                cascaded.other = true;
                cascaded.unpainted = true;
                continue;
            },
        };
        if name.starts_with("padding") {
            cascaded.unpainted = true;
        }
        let Some(set) = set else {
            let text = declaration.text;
            match name.as_str() {
                "color" => cascaded.invalid_color = Some(text),
                "background" | "background-color" => cascaded.invalid_background = Some(text),
                "border-color" => cascaded.invalid_border = Some(text),
                _ => {},
            }
            continue;
        };
        for (longhand, value) in set {
            let index = match longhand {
                Longhand::Padding(side) => side,
                Longhand::Color => 4,
                Longhand::Background => 5,
                Longhand::Border => 6,
            };
            let taken = match longhand {
                Longhand::Padding(side) => cascaded.padding[side].is_some(),
                Longhand::Color => cascaded.color.is_some(),
                Longhand::Background => cascaded.background.is_some(),
                Longhand::Border => cascaded.border_color.is_some(),
            };
            if taken && important[index] && !declaration.important {
                continue;
            }
            important[index] = declaration.important;
            match (longhand, value) {
                (Longhand::Padding(side), Value::Side(value)) => {
                    cascaded.padding[side] = Some(value);
                },
                (Longhand::Color, Value::Paint(value)) => cascaded.color = Some(value),
                (Longhand::Background, Value::Paint(value)) => cascaded.background = Some(value),
                (Longhand::Border, Value::Paint(value)) => cascaded.border_color = Some(value),
                _ => {},
            }
        }
    }
    cascaded
}

/// A substitution (`var()`, `env()`, `attr()`), which makes any value
/// valid until it is computed.
fn is_substitution(part: &Component<'_>) -> bool {
    matches!(&part.kind, Kind::Function(name)
        if ["var", "env", "attr"].iter().any(|known| name.eq_ignore_ascii_case(known)))
}

/// The CSS-wide keyword a value is alone, if it is one.
fn wide_keyword<'b>(parts: &'b [Component<'_>]) -> Option<&'b str> {
    match parts {
        [
            Component {
                kind: Kind::Ident(word),
                ..
            },
        ] => ["inherit", "initial", "unset", "revert", "revert-layer"]
            .into_iter()
            .find(|keyword| word.eq_ignore_ascii_case(keyword)),
        _ => None,
    }
}

/// A `padding` of one to four sides, each as the top, right, bottom and
/// left sides take them (CSS Box 4 §3.2).
fn padding(parts: &[Component<'_>]) -> Option<[Side; 4]> {
    if wide_keyword(parts).is_some() {
        return one_side(parts).map(|side| [side; 4]);
    }
    let mut sides = [Side::Other; 4];
    for (index, part) in parts.iter().enumerate() {
        *sides.get_mut(index)? = side(part)?;
    }
    let [top, right, bottom, left] = sides;
    Some(match parts.len() {
        1 => [top; 4],
        2 => [top, right, top, right],
        3 => [top, right, bottom, right],
        4 => [top, right, bottom, left],
        _ => return None,
    })
}

fn one_side(parts: &[Component<'_>]) -> Option<Side> {
    match wide_keyword(parts) {
        // No padding initially; padding is not inherited.
        Some("initial" | "unset") => return Some(Side::Em(Rational::zero())),
        Some(_) => return Some(Side::Other),
        None => {},
    }
    match parts {
        [part] => side(part),
        _ => None,
    }
}

/// The units of a CSS length (CSS Values 4 §6).
const LENGTH_UNITS: [&str; 41] = [
    "em", "rem", "ex", "rex", "cap", "rcap", "ch", "rch", "ic", "ric", "lh", "rlh", "vw", "vh",
    "vi", "vb", "vmin", "vmax", "svw", "svh", "lvw", "lvh", "dvw", "dvh", "cqw", "cqh", "cqi",
    "cqb", "cqmin", "cqmax", "px", "cm", "mm", "q", "in", "pt", "pc", "svi", "svb", "lvi", "dvi",
];

fn is_length_unit(unit: &str) -> bool {
    LENGTH_UNITS
        .iter()
        .any(|known| unit.eq_ignore_ascii_case(known))
}

/// One side of a padding: a length or percentage that is not negative, a
/// unitless zero, or a function (`calc(0em)`), which the reader does not
/// evaluate.
fn side(part: &Component<'_>) -> Option<Side> {
    let (number, unit) = match &part.kind {
        Kind::Number(number) => (*number, None),
        Kind::Percentage(number) => (*number, Some("%")),
        Kind::Dimension(number, unit) => (*number, Some(unit.as_ref())),
        Kind::Function(_) => return Some(Side::Other),
        _ => return None,
    };
    let value = number_value(number)?;
    let zero = match value {
        Some(value) if value.num() < 0 => return None,
        Some(value) => value.num() == 0,
        // Too precise for a fraction: only its sign matters.
        None => {
            if number.starts_with('-') {
                return None;
            }
            false
        },
    };
    match unit {
        None => zero.then_some(Side::Em(Rational::zero())),
        Some(unit) => {
            if unit != "%" && !is_length_unit(unit) {
                return None;
            }
            Some(if zero {
                Side::Em(Rational::zero())
            } else if unit.eq_ignore_ascii_case("em") {
                value.map_or(Side::Other, Side::Em)
            } else {
                Side::Other
            })
        },
    }
}

/// The value of a CSS number as written: `Some(None)` for one no bounded
/// fraction holds, `None` for no number.
#[allow(clippy::option_option)]
fn number_value(number: &str) -> Option<Option<Rational>> {
    let (mantissa, exponent) = match number.find(['e', 'E']) {
        Some(at) => (&number[..at], number[at + 1..].parse::<i32>().ok()?),
        None => (number, 0),
    };
    let zero = mantissa.bytes().all(|byte| !matches!(byte, b'1'..=b'9'));
    if zero {
        return Some(Some(Rational::zero()));
    }
    let scale = match exponent {
        0..=9 => Rational::new(10_i32.pow(exponent.unsigned_abs()), 1),
        -9..=-1 => Rational::new(1, 10_u32.pow(exponent.unsigned_abs())),
        _ => return Some(None),
    };
    Some(Rational::from_scaled_decimal(mantissa, scale))
}

/// A color property's value (`inherited` for `color`, which inherits):
/// `None` for no color.
fn paint<'a>(parts: &[Component<'a>], inherited: bool) -> Option<Paint<'a>> {
    match wide_keyword(parts) {
        Some("inherit" | "unset") if inherited => return Some(Paint::None),
        Some("initial" | "unset") if !inherited => return Some(Paint::None),
        Some(_) => return Some(Paint::Other("")),
        None => {},
    }
    match parts {
        [part] => color(part),
        _ => None,
    }
}

/// A color component: a color, or a function the color parser does not
/// know (a newer one than it reads), which is not represented.
fn color<'a>(part: &Component<'a>) -> Option<Paint<'a>> {
    let text: Cow<'a, str> = match &part.kind {
        Kind::Ident(name) => name.clone(),
        // The name decoded (`#\30 0f` is `#00f`).
        Kind::Hash(Cow::Owned(name)) => Cow::Owned(format!("#{name}")),
        Kind::Hash(_) => Cow::Borrowed(part.text),
        // Closed where the style ends; a color nests a few functions at most.
        Kind::Function(_) if part.unclosed > 4 => return Some(Paint::Other("")),
        Kind::Function(_) if part.unclosed > 0 => Cow::Owned(format!(
            "{}{}",
            part.text.trim_end(),
            ")".repeat(part.unclosed)
        )),
        Kind::Function(_) => Cow::Borrowed(part.text),
        _ => return None,
    };
    if crate::css_colors::paint::is_css_color(&text) {
        Some(Paint::Color(text))
    } else if matches!(part.kind, Kind::Function(_)) {
        Some(Paint::Other(""))
    } else {
        None
    }
}

/// `border-color`: one color for every side, as the writer spells it;
/// sides of different colors are valid and not represented.
fn border_color<'a>(parts: &[Component<'a>]) -> Option<Paint<'a>> {
    if wide_keyword(parts).is_some() {
        return paint(parts, false);
    }
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let mut first: Option<Paint<'a>> = None;
    for part in parts {
        let paint = color(part)?;
        match &first {
            None => first = Some(paint),
            Some(earlier) if *earlier == paint => {},
            Some(_) => return Some(Paint::Other("")),
        }
    }
    first
}

/// The keywords of the `background` shorthand other than colors (CSS
/// Backgrounds 3 §3.10).
const BACKGROUND_KEYWORDS: [&str; 22] = [
    "none",
    "repeat",
    "repeat-x",
    "repeat-y",
    "no-repeat",
    "space",
    "round",
    "scroll",
    "fixed",
    "local",
    "border-box",
    "padding-box",
    "content-box",
    "text",
    "left",
    "right",
    "top",
    "bottom",
    "center",
    "auto",
    "cover",
    "contain",
];

/// The background color the `background` shorthand sets: the color of its
/// final layer, or none, its initial value. `None` for a value that is no
/// background.
fn background<'a>(parts: &[Component<'a>]) -> Option<Paint<'a>> {
    if wide_keyword(parts).is_some() {
        return paint(parts, false);
    }
    if parts.is_empty() {
        return None;
    }
    let last_layer = parts
        .iter()
        .rposition(|part| part.kind == Kind::Comma)
        .map_or(0, |at| at + 1);
    let mut found = Paint::None;
    let mut colors = 0;
    for (index, part) in parts.iter().enumerate() {
        match &part.kind {
            Kind::Comma | Kind::Delim(b'/') | Kind::Url | Kind::Number(_) | Kind::Percentage(_) => {
                continue;
            },
            Kind::Ident(word)
                if BACKGROUND_KEYWORDS
                    .iter()
                    .any(|keyword| word.eq_ignore_ascii_case(keyword)) =>
            {
                continue;
            },
            Kind::Dimension(_, unit) if is_length_unit(unit) => continue,
            Kind::Function(name) if is_image_function(name) => continue,
            _ => {},
        }
        let paint = color(part)?;
        colors += 1;
        if index < last_layer || colors > 1 {
            return None;
        }
        found = paint;
    }
    Some(found)
}

fn is_image_function(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.strip_prefix("-webkit-").unwrap_or(&name);
    name.ends_with("gradient")
        || [
            "url",
            "image",
            "image-set",
            "cross-fade",
            "element",
            "paint",
            "src",
        ]
        .contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn em(num: i32, den: u32) -> Option<Side> {
        Some(Side::Em(Rational::new(num, den)))
    }

    fn color(name: &str) -> Option<Paint<'_>> {
        Some(Paint::Color(Cow::Borrowed(name)))
    }

    #[test]
    fn declarations_follow_css_tokens() {
        // A comment, a string or a function holds no declaration's end.
        let cascaded = cascade(
            "background-color:blue;/*;background-color:red;*/ color: rgb(0 0 255 / 50%); x: \"a;b\"",
        );
        assert_eq!(cascaded.background, color("blue"));
        assert_eq!(cascaded.color, color("rgb(0 0 255 / 50%)"));
        assert!(cascaded.other);
        // An escape in a name, `!important` after a comment or a space.
        let cascaded = cascade(
            r"backgrou\6e d-color:blue; background-color: red ! IMPORTANT; background:green",
        );
        assert_eq!(cascaded.background, color("red"));
        let cascaded = cascade("background:red;background:blue/**/!important;background:green");
        assert_eq!(cascaded.background, color("blue"));
        // Not a declaration: dropped, the next one kept.
        let cascaded = cascade("@media x { color: red; } ; 3: red; color:blue; color");
        assert_eq!(cascaded.color, color("blue"));
        let cascaded = cascade(r"background:#\30 0f");
        assert_eq!(
            cascaded.background,
            Some(Paint::Color(Cow::Owned("#00f".into())))
        );
        let cascaded = cascade("background:blue;background:rgb(0,0,255");
        assert_eq!(
            cascaded.background,
            Some(Paint::Color(Cow::Owned("rgb(0,0,255)".into())))
        );
        let cascaded = cascade(r"color: bl\75 e");
        assert_eq!(
            cascaded.color,
            Some(Paint::Color(Cow::Owned("blue".into())))
        );
    }

    #[test]
    fn longhands_cascade_from_their_shorthands() {
        let cascaded = cascade("padding:.3em;padding:0px");
        assert_eq!(cascaded.padding, [em(0, 1); 4]);
        let cascaded = cascade("padding:0 1em!important;padding:.3em");
        assert_eq!(cascaded.padding, [em(0, 1), em(1, 1), em(0, 1), em(1, 1)]);
        let cascaded = cascade("padding:.3em;padding-left:2px");
        assert_eq!(cascaded.padding[3], Some(Side::Other));
        let cascaded = cascade("padding:.3em;background:blue;background:none");
        assert_eq!(cascaded.background, Some(Paint::None));
        let cascaded = cascade("background-color:blue;background:url(x.png) no-repeat red");
        assert_eq!(cascaded.background, color("red"));
        // Invalid declarations are dropped, and reported.
        let cascaded = cascade("padding:.3em;padding:5.4mu;padding:-1em;color:blue;color:bogus");
        assert_eq!(cascaded.padding, [em(3, 10); 4]);
        assert_eq!(cascaded.color, color("blue"));
        assert_eq!(cascaded.invalid_color, Some("bogus"));
        let cascaded = cascade("padding:3e-1em .3EM 0.30em 300e-3em");
        assert_eq!(cascaded.padding, [em(3, 10); 4]);
        assert_eq!(cascade("padding:1 em").padding, [None; 4]);
        assert_eq!(cascade("padding:1em 1em 1em 1em 1em").padding, [None; 4]);
    }

    #[test]
    fn valid_values_not_represented_still_win() {
        for style in [
            "padding:.3em;padding:calc(0em)",
            "padding:.3em;padding:var(--p)",
            "padding:.3em;padding:inherit",
            "padding:.3em;padding:.3em var(--p)",
        ] {
            let cascaded = cascade(style);
            assert_eq!(cascaded.padding[0], Some(Side::Other), "{style}");
        }
        for style in [
            "background:red;background:var(--c)",
            "background:red;background-color:frob(red)",
            "background:red;background:inherit",
        ] {
            assert!(
                matches!(cascade(style).background, Some(Paint::Other(_))),
                "{style}"
            );
        }
        assert_eq!(
            cascade("color:red;color:var(--c)").color,
            Some(Paint::Other("var(--c)"))
        );
        assert_eq!(cascade("color:red;color:inherit").color, Some(Paint::None));
        assert_eq!(
            cascade("border-color:red;border-color:red blue").border_color,
            Some(Paint::Other("red blue"))
        );
        // Too many components for any property read.
        let long = format!("color:red;color:{}", "a ".repeat(40));
        assert!(matches!(cascade(&long).color, Some(Paint::Other(_))));
        // A style longer than is read is not represented.
        let style = format!("padding:.3em;{}", " ".repeat(MAX_STYLE_BYTES));
        let cascaded = cascade(&style);
        assert!(cascaded.other && cascaded.padding == [None; 4]);
    }
}
