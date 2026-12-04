//! Inline `style` declarations as CSS reads them: tokens (CSS Syntax 3 §4),
//! the list of declarations (§5.4.5, §5.4.6), and the value each property
//! the reader keeps has after the cascade (CSS Cascade 5 §6.1, §6.4).

use crate::ast::Rational;

/// A CSS token. A comment reads as whitespace, which is what it separates.
#[derive(Clone, Debug, PartialEq)]
enum Token {
    Ident(String),
    /// A function's name; its arguments follow, up to the matching `)`.
    Function(String),
    AtKeyword(String),
    Hash(String),
    Str(String),
    BadStr,
    Url(String),
    BadUrl,
    Delim(char),
    /// A number as written.
    Number(String),
    Percentage(String),
    /// A number as written and its unit.
    Dimension(String, String),
    Whitespace,
    Colon,
    Semicolon,
    Comma,
    /// `(`, `[` or `{`.
    Open(char),
    /// `)`, `]` or `}`.
    Close(char),
}

/// The tokens of `input` (CSS Syntax 3 §4.3.1).
fn tokens(input: &str) -> Vec<Token> {
    // §3.3: newlines are LF, NUL is U+FFFD.
    let chars: Vec<char> = input
        .replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\r' | '\u{c}' => '\n',
            '\0' => '\u{fffd}',
            c => c,
        })
        .collect();
    let mut lexer = Lexer { chars, at: 0 };
    let mut out = Vec::new();
    while let Some(token) = lexer.next_token() {
        // Comments and whitespace are one separator.
        if token == Token::Whitespace && out.last() == Some(&Token::Whitespace) {
            continue;
        }
        out.push(token);
    }
    out
}

struct Lexer {
    chars: Vec<char>,
    at: usize,
}

fn is_whitespace(c: Option<char>) -> bool {
    matches!(c, Some(' ' | '\t' | '\n'))
}

fn is_name_start(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || !c.is_ascii())
}

fn is_name(c: Option<char>) -> bool {
    is_name_start(c) || c.is_some_and(|c| c.is_ascii_digit() || c == '-')
}

fn is_digit(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_digit())
}

/// §4.3.8.
fn is_escape(first: Option<char>, second: Option<char>) -> bool {
    first == Some('\\') && second.is_some_and(|c| c != '\n')
}

impl Lexer {
    fn peek(&self, offset: usize) -> Option<char> {
        self.chars.get(self.at + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek(0);
        if c.is_some() {
            self.at += 1;
        }
        c
    }

    /// §4.3.9, at `offset`.
    fn starts_ident(&self, offset: usize) -> bool {
        let (a, b, c) = (
            self.peek(offset),
            self.peek(offset + 1),
            self.peek(offset + 2),
        );
        match a {
            Some('-') => is_name_start(b) || b == Some('-') || is_escape(b, c),
            Some('\\') => is_escape(a, b),
            _ => is_name_start(a),
        }
    }

    /// §4.3.10.
    fn starts_number(&self) -> bool {
        let (a, b, c) = (self.peek(0), self.peek(1), self.peek(2));
        match a {
            Some('+' | '-') => is_digit(b) || (b == Some('.') && is_digit(c)),
            Some('.') => is_digit(b),
            _ => is_digit(a),
        }
    }

    fn next_token(&mut self) -> Option<Token> {
        let c = self.peek(0)?;
        if c == '/' && self.peek(1) == Some('*') {
            self.at += 2;
            while self.peek(0).is_some()
                && !(self.peek(0) == Some('*') && self.peek(1) == Some('/'))
            {
                self.at += 1;
            }
            self.at = (self.at + 2).min(self.chars.len());
            return Some(Token::Whitespace);
        }
        if is_whitespace(Some(c)) {
            while is_whitespace(self.peek(0)) {
                self.at += 1;
            }
            return Some(Token::Whitespace);
        }
        Some(match c {
            '"' | '\'' => {
                self.at += 1;
                self.string(c)
            },
            '#' if is_name(self.peek(1)) || is_escape(self.peek(1), self.peek(2)) => {
                self.at += 1;
                Token::Hash(self.name())
            },
            '(' | '[' | '{' => {
                self.at += 1;
                Token::Open(c)
            },
            ')' | ']' | '}' => {
                self.at += 1;
                Token::Close(c)
            },
            ',' => {
                self.at += 1;
                Token::Comma
            },
            ':' => {
                self.at += 1;
                Token::Colon
            },
            ';' => {
                self.at += 1;
                Token::Semicolon
            },
            '@' if self.starts_ident(1) => {
                self.at += 1;
                Token::AtKeyword(self.name())
            },
            _ if self.starts_number() => self.numeric(),
            _ if self.starts_ident(0) => self.ident_like(),
            _ => {
                self.at += 1;
                Token::Delim(c)
            },
        })
    }

    /// §4.3.7, after the backslash.
    fn escape(&mut self) -> char {
        let Some(c) = self.bump() else {
            return '\u{fffd}';
        };
        if !c.is_ascii_hexdigit() {
            return c;
        }
        let mut value = c.to_digit(16).unwrap_or(0);
        for _ in 0..5 {
            match self.peek(0).and_then(|c| c.to_digit(16)) {
                Some(digit) => {
                    value = value * 16 + digit;
                    self.at += 1;
                },
                None => break,
            }
        }
        if is_whitespace(self.peek(0)) {
            self.at += 1;
        }
        match char::from_u32(value) {
            Some(c) if value != 0 => c,
            _ => '\u{fffd}',
        }
    }

    /// §4.3.11.
    fn name(&mut self) -> String {
        let mut name = String::new();
        loop {
            let c = self.peek(0);
            if is_name(c) {
                name.extend(c);
                self.at += 1;
            } else if is_escape(c, self.peek(1)) {
                self.at += 1;
                name.push(self.escape());
            } else {
                return name;
            }
        }
    }

    /// §4.3.12, as written.
    fn number(&mut self) -> String {
        let start = self.at;
        if matches!(self.peek(0), Some('+' | '-')) {
            self.at += 1;
        }
        while is_digit(self.peek(0)) {
            self.at += 1;
        }
        if self.peek(0) == Some('.') && is_digit(self.peek(1)) {
            self.at += 1;
            while is_digit(self.peek(0)) {
                self.at += 1;
            }
        }
        if matches!(self.peek(0), Some('e' | 'E'))
            && (is_digit(self.peek(1))
                || (matches!(self.peek(1), Some('+' | '-')) && is_digit(self.peek(2))))
        {
            self.at += 2;
            while is_digit(self.peek(0)) {
                self.at += 1;
            }
        }
        self.chars[start..self.at].iter().collect()
    }

    /// §4.3.3.
    fn numeric(&mut self) -> Token {
        let number = self.number();
        if self.starts_ident(0) {
            Token::Dimension(number, self.name())
        } else if self.peek(0) == Some('%') {
            self.at += 1;
            Token::Percentage(number)
        } else {
            Token::Number(number)
        }
    }

    /// §4.3.4.
    fn ident_like(&mut self) -> Token {
        let name = self.name();
        if self.peek(0) != Some('(') {
            return Token::Ident(name);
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
            if !matches!(next, Some('"' | '\'')) {
                return self.url();
            }
        }
        Token::Function(name)
    }

    /// §4.3.5.
    fn string(&mut self, end: char) -> Token {
        let mut text = String::new();
        loop {
            match self.peek(0) {
                None => return Token::Str(text),
                Some(c) if c == end => {
                    self.at += 1;
                    return Token::Str(text);
                },
                Some('\n') => return Token::BadStr,
                Some('\\') => match self.peek(1) {
                    None => self.at += 1,
                    Some('\n') => self.at += 2,
                    Some(_) => {
                        self.at += 1;
                        text.push(self.escape());
                    },
                },
                Some(c) => {
                    text.push(c);
                    self.at += 1;
                },
            }
        }
    }

    /// §4.3.6, after `url(`.
    fn url(&mut self) -> Token {
        let mut text = String::new();
        while is_whitespace(self.peek(0)) {
            self.at += 1;
        }
        loop {
            match self.bump() {
                None | Some(')') => return Token::Url(text),
                Some(c) if is_whitespace(Some(c)) => {
                    while is_whitespace(self.peek(0)) {
                        self.at += 1;
                    }
                    if matches!(self.peek(0), None | Some(')')) {
                        self.at = (self.at + 1).min(self.chars.len());
                        return Token::Url(text);
                    }
                    return self.bad_url();
                },
                Some('"' | '\'' | '(') => return self.bad_url(),
                Some(c) if c.is_control() => return self.bad_url(),
                Some('\\') => {
                    if is_escape(Some('\\'), self.peek(0)) {
                        text.push(self.escape());
                    } else {
                        return self.bad_url();
                    }
                },
                Some(c) => text.push(c),
            }
        }
    }

    /// §4.3.14.
    fn bad_url(&mut self) -> Token {
        loop {
            match self.bump() {
                None | Some(')') => return Token::BadUrl,
                Some('\\') if is_escape(Some('\\'), self.peek(0)) => {
                    self.escape();
                },
                Some(_) => {},
            }
        }
    }
}

/// One declaration: its name (ASCII lowercase), its value without
/// surrounding whitespace or `!important`, and whether it had that.
struct Declaration {
    name: String,
    value: Vec<Token>,
    important: bool,
}

/// The declarations of a `style` attribute (CSS Syntax 3 §5.3.11 and
/// §5.4.5, "consume a list of declarations"): split at semicolons outside
/// blocks and functions; one that does not start with a name and a colon is
/// dropped, as is an at-rule.
fn declarations(style: &str) -> Vec<Declaration> {
    let tokens = tokens(style);
    let mut out = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        // A run to the next semicolon outside any block, with the depth of
        // each token.
        let start = at;
        let mut depths = Vec::new();
        let mut open: Vec<char> = Vec::new();
        while at < tokens.len() {
            let token = &tokens[at];
            if open.is_empty() && *token == Token::Semicolon {
                break;
            }
            depths.push(open.len());
            match token {
                Token::Function(_) => open.push(')'),
                Token::Open('(') => open.push(')'),
                Token::Open('[') => open.push(']'),
                Token::Open(_) => open.push('}'),
                Token::Close(c) if open.last() == Some(c) => {
                    open.pop();
                },
                _ => {},
            }
            at += 1;
        }
        let run = &tokens[start..at];
        at += 1;
        let first = run.iter().position(|token| *token != Token::Whitespace);
        let Some(first) = first else { continue };
        let Token::Ident(name) = &run[first] else {
            // An at-rule or a stray token: dropped.
            continue;
        };
        let mut rest = run[first + 1..]
            .iter()
            .zip(&depths[first + 1..])
            .skip_while(|(token, _)| **token == Token::Whitespace);
        if rest.next().is_none_or(|(token, _)| *token != Token::Colon) {
            continue;
        }
        let mut value: Vec<(&Token, usize)> = rest
            .skip_while(|(token, _)| **token == Token::Whitespace)
            .map(|(token, depth)| (token, *depth))
            .collect();
        // The last two component values that are not whitespace: `!` and
        // `important`.
        let significant: Vec<usize> = (0..value.len())
            .filter(|&index| value[index].1 == 0 && *value[index].0 != Token::Whitespace)
            .collect();
        let important = match significant.as_slice() {
            [.., bang, word] => {
                *value[*bang].0 == Token::Delim('!')
                    && matches!(value[*word].0, Token::Ident(word) if word.eq_ignore_ascii_case("important"))
            },
            _ => false,
        };
        if important {
            value.truncate(significant[significant.len() - 2]);
        }
        while value
            .last()
            .is_some_and(|(token, _)| **token == Token::Whitespace)
        {
            value.pop();
        }
        out.push(Declaration {
            name: name.to_ascii_lowercase(),
            value: value.into_iter().map(|(token, _)| token.clone()).collect(),
            important,
        });
    }
    out
}

/// The component values of a declaration's value that are not whitespace:
/// a token, or a function or block with all it holds.
fn components(value: &[Token]) -> Vec<&[Token]> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < value.len() {
        let start = at;
        let mut open: Vec<char> = Vec::new();
        loop {
            match &value[at] {
                Token::Function(_) | Token::Open('(') => open.push(')'),
                Token::Open('[') => open.push(']'),
                Token::Open(_) => open.push('}'),
                Token::Close(c) if open.last() == Some(c) => {
                    open.pop();
                },
                _ => {},
            }
            at += 1;
            if open.is_empty() || at == value.len() {
                break;
            }
        }
        if value[start] != Token::Whitespace {
            out.push(&value[start..at]);
        }
    }
    out
}

/// A component value as text, for the color parser.
fn serialize(component: &[Token]) -> String {
    let mut text = String::new();
    for token in component {
        match token {
            Token::Ident(name) => text.push_str(name),
            Token::Function(name) => {
                text.push_str(name);
                text.push('(');
            },
            Token::AtKeyword(name) => {
                text.push('@');
                text.push_str(name);
            },
            Token::Hash(name) => {
                text.push('#');
                text.push_str(name);
            },
            Token::Str(value) => {
                text.push('"');
                text.push_str(value);
                text.push('"');
            },
            Token::Url(value) => {
                text.push_str("url(");
                text.push_str(value);
                text.push(')');
            },
            Token::BadStr | Token::BadUrl => text.push('\u{fffd}'),
            Token::Delim(c) | Token::Open(c) | Token::Close(c) => text.push(*c),
            Token::Number(number) => text.push_str(number),
            Token::Percentage(number) => {
                text.push_str(number);
                text.push('%');
            },
            Token::Dimension(number, unit) => {
                text.push_str(number);
                text.push_str(unit);
            },
            Token::Whitespace => text.push(' '),
            Token::Colon => text.push(':'),
            Token::Semicolon => text.push(';'),
            Token::Comma => text.push(','),
        }
    }
    text
}

/// A side of a padding: a length in ems (zero in any unit is one), or
/// another CSS length the reader keeps no box for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    Em(Rational),
    Other,
}

/// What the properties the reader keeps are after the cascade. `None` is
/// a property no valid declaration sets; a paint of `Some(None)` is reset
/// to none (`background: none`, `inherit`, …).
#[derive(Debug, Default)]
pub(super) struct Cascaded {
    /// Top, right, bottom, left.
    pub(super) padding: [Option<Side>; 4],
    pub(super) color: Option<Option<String>>,
    pub(super) background: Option<Option<String>>,
    pub(super) border_color: Option<Option<String>>,
    /// The last declaration of each paint dropped as invalid, for a warning.
    pub(super) invalid_color: Option<String>,
    pub(super) invalid_background: Option<String>,
    pub(super) invalid_border: Option<String>,
    /// Whether a property other than these is declared.
    pub(super) other: bool,
    /// Whether a property other than the paints is declared.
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
enum Value {
    Side(Side),
    Paint(Option<String>),
}

/// The properties of an inline `style` after the cascade: a declaration
/// that is not valid is dropped, an `!important` one wins over the others
/// and the last of the rest wins, for each longhand a shorthand sets
/// (CSS Cascade 5 §6.4).
pub(super) fn cascade(style: &str) -> Cascaded {
    let mut cascaded = Cascaded::default();
    // The winning declaration's importance, for each longhand.
    let mut important = [false; 7];
    let slot = |longhand: Longhand| match longhand {
        Longhand::Padding(side) => side,
        Longhand::Color => 4,
        Longhand::Background => 5,
        Longhand::Border => 6,
    };
    for declaration in declarations(style) {
        let parts = components(&declaration.value);
        let set: Option<Vec<(Longhand, Value)>> = match declaration.name.as_str() {
            "padding" => padding(&parts).map(|[top, right, bottom, left]| {
                vec![
                    (Longhand::Padding(0), Value::Side(top)),
                    (Longhand::Padding(1), Value::Side(right)),
                    (Longhand::Padding(2), Value::Side(bottom)),
                    (Longhand::Padding(3), Value::Side(left)),
                ]
            }),
            name @ ("padding-top" | "padding-right" | "padding-bottom" | "padding-left") => {
                let side = [
                    "padding-top",
                    "padding-right",
                    "padding-bottom",
                    "padding-left",
                ]
                .iter()
                .position(|known| *known == name)
                .unwrap_or(0);
                one_side(&parts).map(|value| vec![(Longhand::Padding(side), Value::Side(value))])
            },
            "color" => paint(&parts).map(|value| vec![(Longhand::Color, Value::Paint(value))]),
            "background-color" => {
                paint(&parts).map(|value| vec![(Longhand::Background, Value::Paint(value))])
            },
            "background" => {
                background(&parts).map(|value| vec![(Longhand::Background, Value::Paint(value))])
            },
            "border-color" => {
                border_color(&parts).map(|value| vec![(Longhand::Border, Value::Paint(value))])
            },
            _ => {
                cascaded.other = true;
                cascaded.unpainted = true;
                continue;
            },
        };
        if declaration.name.starts_with("padding") {
            cascaded.unpainted = true;
        }
        let Some(set) = set else {
            let text = serialize(&declaration.value);
            match declaration.name.as_str() {
                "color" => cascaded.invalid_color = Some(text),
                "background" | "background-color" => cascaded.invalid_background = Some(text),
                "border-color" => cascaded.invalid_border = Some(text),
                _ => {},
            }
            continue;
        };
        for (longhand, value) in set {
            let index = slot(longhand);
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

/// Whether `component` is one of the CSS-wide keywords, which every
/// property takes alone.
fn is_wide_keyword(parts: &[&[Token]]) -> bool {
    matches!(parts, [[Token::Ident(word)]] if ["inherit", "initial", "unset", "revert", "revert-layer"]
        .iter()
        .any(|keyword| word.eq_ignore_ascii_case(keyword)))
}

/// A `padding` of one to four sides, each as the top, right, bottom and
/// left sides take them (CSS Box 4 §3.2).
fn padding(parts: &[&[Token]]) -> Option<[Side; 4]> {
    if is_wide_keyword(parts) {
        // No padding initially, nor in the elements around.
        return Some([Side::Em(Rational::zero()); 4]);
    }
    let sides: Vec<Side> = parts.iter().map(|part| side(part)).collect::<Option<_>>()?;
    Some(match sides.as_slice() {
        [all] => [*all; 4],
        [vertical, horizontal] => [*vertical, *horizontal, *vertical, *horizontal],
        [top, horizontal, bottom] => [*top, *horizontal, *bottom, *horizontal],
        [top, right, bottom, left] => [*top, *right, *bottom, *left],
        _ => return None,
    })
}

fn one_side(parts: &[&[Token]]) -> Option<Side> {
    if is_wide_keyword(parts) {
        return Some(Side::Em(Rational::zero()));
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

/// One side of a padding: a length or percentage that is not negative, or
/// a unitless zero.
fn side(part: &[Token]) -> Option<Side> {
    let (number, unit) = match part {
        [Token::Number(number)] => (number, None),
        [Token::Percentage(number)] => (number, Some("%")),
        [Token::Dimension(number, unit)] => (number, Some(unit.as_str())),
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
            let length = unit == "%"
                || LENGTH_UNITS
                    .iter()
                    .any(|known| unit.eq_ignore_ascii_case(known));
            if !length {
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

/// A color: `Some(None)` for a CSS-wide keyword, `None` for no color.
#[allow(clippy::option_option)]
fn paint(parts: &[&[Token]]) -> Option<Option<String>> {
    if is_wide_keyword(parts) {
        return Some(None);
    }
    match parts {
        [part] => color(part).map(Some),
        _ => None,
    }
}

fn color(part: &[Token]) -> Option<String> {
    let text = serialize(part);
    crate::css_colors::paint::is_css_color(&text).then_some(text)
}

/// `border-color`: one color for every side, as the writer spells it; sides
/// of different colors are kept as no color.
#[allow(clippy::option_option)]
fn border_color(parts: &[&[Token]]) -> Option<Option<String>> {
    if is_wide_keyword(parts) {
        return Some(None);
    }
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let colors: Vec<String> = parts
        .iter()
        .map(|part| color(part))
        .collect::<Option<_>>()?;
    colors
        .iter()
        .all(|color| color.eq_ignore_ascii_case(&colors[0]))
        .then(|| Some(colors[0].clone()))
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
#[allow(clippy::option_option)]
fn background(parts: &[&[Token]]) -> Option<Option<String>> {
    if is_wide_keyword(parts) {
        return Some(None);
    }
    if parts.is_empty() {
        return None;
    }
    let mut found = None;
    let mut layer_colors = 0;
    let last_layer = parts
        .iter()
        .rposition(|part| *part == [Token::Comma])
        .map_or(0, |at| at + 1);
    for (index, part) in parts.iter().enumerate() {
        match part {
            [Token::Comma] => {
                if layer_colors > 0 {
                    return None;
                }
                continue;
            },
            [Token::Delim('/')] => continue,
            [Token::Ident(word)]
                if BACKGROUND_KEYWORDS
                    .iter()
                    .any(|keyword| word.eq_ignore_ascii_case(keyword)) =>
            {
                continue;
            },
            [Token::Url(_)] | [Token::Number(_)] | [Token::Percentage(_)] => continue,
            [Token::Dimension(_, unit)]
                if LENGTH_UNITS
                    .iter()
                    .any(|known| unit.eq_ignore_ascii_case(known)) =>
            {
                continue;
            },
            [Token::Function(name), ..] if is_image_function(name) => continue,
            _ => {},
        }
        let color = color(part)?;
        layer_colors += 1;
        if index < last_layer || layer_colors > 1 {
            return None;
        }
        found = Some(color);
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

    #[test]
    fn declarations_follow_css_tokens() {
        // A comment, a string or a function holds no declaration's end.
        let cascaded = cascade(
            "background-color:blue;/*;background-color:red;*/ color: rgb(0 0 255 / 50%); x: \"a;b\"",
        );
        assert_eq!(cascaded.background, Some(Some("blue".into())));
        assert_eq!(cascaded.color, Some(Some("rgb(0 0 255 / 50%)".into())));
        assert!(cascaded.other);
        // An escape in a name, `!important` after a comment or a space.
        let cascaded = cascade(
            r"backgrou\6e d-color:blue; background-color: red ! IMPORTANT; background:green",
        );
        assert_eq!(cascaded.background, Some(Some("red".into())));
        let cascaded = cascade("background:red;background:blue/**/!important;background:green");
        assert_eq!(cascaded.background, Some(Some("blue".into())));
        // Not a declaration: dropped, the next one kept.
        let cascaded = cascade("@media x { color: red; } ; 3: red; color:blue; color");
        assert_eq!(cascaded.color, Some(Some("blue".into())));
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
        assert_eq!(cascaded.background, Some(None));
        let cascaded = cascade("background-color:blue;background:url(x.png) no-repeat red");
        assert_eq!(cascaded.background, Some(Some("red".into())));
        // Invalid declarations are dropped, and reported.
        let cascaded = cascade("padding:.3em;padding:5.4mu;padding:-1em;color:blue;color:bogus");
        assert_eq!(cascaded.padding, [em(3, 10); 4]);
        assert_eq!(cascaded.color, Some(Some("blue".into())));
        assert_eq!(cascaded.invalid_color.as_deref(), Some("bogus"));
        let cascaded = cascade("padding:3e-1em .3EM 0.30em 300e-3em");
        assert_eq!(cascaded.padding, [em(3, 10); 4]);
        assert_eq!(cascade("padding:1 em").padding, [None; 4]);
        assert_eq!(cascade("padding:1em 1em 1em 1em 1em").padding, [None; 4]);
    }
}
