//! Text-mode box arguments, including inline math delimited by `$` or `\(`.
use super::*;
use crate::latex::{split_token, text_style};

type Parsed<'a, T> = std::result::Result<T, nom::Err<nom::error::Error<&'a str>>>;

fn invalid(input: &str) -> nom::Err<nom::error::Error<&str>> {
    nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
}

/// TeX consumes source whitespace following a control word.  Control symbols
/// (`\ `, `\,`, escaped punctuation, and so on) do not have this lexical
/// behavior.  Keep this local to text-box scanning so an explicitly escaped or
/// group-separated space remains visible to the text decoder.
fn skip_control_word_space<'a>(token: &str, input: &'a str) -> &'a str {
    let bytes = token.as_bytes();
    let is_control_word = bytes.len() > 2
        && bytes.first() == Some(&b'\\')
        && (bytes[1].is_ascii_alphabetic() || bytes[1] == b'@');
    if is_control_word {
        input.trim_start_matches(|ch: char| ch.is_ascii_whitespace())
    } else {
        input
    }
}

/// Whether a text accent control word (`\v`, `\c`) is followed by a base its
/// text decoder can apply to within the same run, rather than ending the box
/// or meeting inline math.
fn accent_has_argument(after: &str) -> bool {
    let next = after.trim_start_matches(|ch: char| ch.is_ascii_whitespace());
    !next.is_empty() && !next.starts_with(['}', '$']) && !next.starts_with(r"\(")
}

/// An escaped dollar is a control symbol. Dollars in nested math groups
/// (including a nested text argument) don't end the surrounding math run.
fn math_end<'a>(input: &'a str, close: &str) -> Parsed<'a, (&'a str, &'a str)> {
    let mut rest = input;
    let mut depth = 0usize;
    while !rest.is_empty() {
        if let Some(end) = crate::latex::preprocess::find_verb_end(rest, 0) {
            rest = &rest[end..];
            continue;
        }
        let (after, token) = split_token(rest).ok_or_else(|| invalid(rest))?;
        if token == close && depth == 0 {
            return Ok((after, &input[..input.len() - rest.len()]));
        }
        match token {
            "{" => depth += 1,
            "}" => depth = depth.checked_sub(1).ok_or_else(|| invalid(rest))?,
            _ => {},
        }
        rest = after;
    }
    Err(invalid(input))
}

/// Read a required text argument without expanding or interpreting its contents.
pub(super) fn argument(input: &str) -> IResult<&str, &str> {
    let (input, _) = ws(input)?;
    if input.starts_with('{') {
        crate::latex::capture_braced(input)
    } else {
        split_token(input).filter(|(_, token)| !token.starts_with(['}', '&', '#', '^', '_']))
    }
    .ok_or_else(|| invalid(input))
}

fn nested_text_style(outer: TextStyle, name: &str, requested: TextStyle) -> TextStyle {
    use TextStyle::*;
    if matches!(name, "text" | "mbox" | "hbox") {
        return outer;
    }
    if requested == Monospace || name == "textnormal" {
        return requested;
    }
    let bold = name != "textmd"
        && (matches!(
            outer,
            Bold | BoldItalic | SansSerifBold | SansSerifBoldItalic
        ) || requested == Bold);
    let was_italic = matches!(
        outer,
        Italic | BoldItalic | SansSerifItalic | SansSerifBoldItalic
    );
    let italic = match name {
        "emph" => !was_italic,
        "textup" => false,
        _ => was_italic || requested == Italic,
    };
    let sans = name != "textrm"
        && (matches!(
            outer,
            SansSerif | SansSerifBold | SansSerifItalic | SansSerifBoldItalic
        ) || requested == SansSerif);
    match (sans, bold, italic) {
        (false, false, false) => Normal,
        (false, true, false) => Bold,
        (false, false, true) => Italic,
        (false, true, true) => BoldItalic,
        (true, false, false) => SansSerif,
        (true, true, false) => SansSerifBold,
        (true, false, true) => SansSerifItalic,
        (true, true, true) => SansSerifBoldItalic,
    }
}

impl LatexCompactParser {
    /// The color-box writer encloses a math body in inline math delimiters.
    /// Keep the enclosed list as the box's content, including nested boxes.
    pub(super) fn parse_colorbox_body<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        if let Some(math) = input.trim_start().strip_prefix("{$")
            && let Ok((after, body)) = math_end(math, "$")
            && let Some(rest) = after.strip_prefix('}')
        {
            let (left, nodes) = self.parse_math_list(body)?;
            if !left.trim().is_empty() {
                return Err(invalid(left));
            }
            return Ok((rest, self.flatten_single(&nodes)));
        }
        self.parse_required_group(input)
    }

    pub(super) fn parse_hbox_argument<'a>(&mut self, input: &'a str) -> IResult<&'a str, NodeId> {
        let (rest, raw) = argument(input)?;
        let mut nodes = SmallVec::new();
        self.hbox_runs(raw, TextStyle::Normal, true, &mut nodes)?;
        self.merge_hbox_text(&mut nodes);
        let content = self.flatten_single(&nodes);
        self.ensure_node_budget(rest)?;
        Ok((rest, content))
    }

    pub(super) fn hbox_runs<'a>(
        &mut self,
        raw: &'a str,
        style: TextStyle,
        box_syntax: bool,
        nodes: &mut SmallVec<[NodeId; 8]>,
    ) -> Parsed<'a, ()> {
        if self.depth >= MAX_PARSE_DEPTH {
            return Err(self.structural_limit(raw));
        }
        self.depth += 1;
        let result = self.hbox_runs_inner(raw, style, box_syntax, nodes);
        self.depth -= 1;
        result
    }

    fn hbox_runs_inner<'a>(
        &mut self,
        raw: &'a str,
        style: TextStyle,
        box_syntax: bool,
        nodes: &mut SmallVec<[NodeId; 8]>,
    ) -> Parsed<'a, ()> {
        let mut rest = raw;
        let mut literal = raw;
        while !rest.is_empty() {
            let (after, token) = split_token(rest).ok_or_else(|| invalid(rest))?;
            if token == r"\char"
                && let Some((remaining, _)) = super::text_character_code(after)
            {
                // The entire escape is one literal character in the current
                // face. Keep it with this text run, even if its code names a
                // delimiter which otherwise switches between text and math.
                rest = remaining;
                continue;
            }
            let close = match token {
                "$" => Some("$"),
                r"\(" => Some(r"\)"),
                _ => None,
            };
            let name = token.strip_prefix('\\');
            let nested_style =
                name.and_then(|name| text_style(name).map(|s| nested_text_style(style, name, s)));
            let nested_box = matches!(
                token,
                r"\reflectbox" | r"\verb" | r"\LaTeX" | r"\TeX" | r"\KaTeX" | r"\textellipsis"
            );
            if close.is_none() && nested_style.is_none() && !nested_box {
                if box_syntax
                    && (matches!(token, "^" | "_" | "&" | "#" | r"\)")
                        || name.is_some_and(|name| {
                            name != "relax"
                                && !name.is_empty()
                                && name.bytes().all(|b| b.is_ascii_alphabetic())
                                && (super::text_accent::accent_mark(name).is_none()
                                    || !accent_has_argument(after))
                                && super::text_accent::special_letter(name).is_none()
                                && crate::unicode::symbols::latex_to_unicode(name).is_none()
                                && crate::latex::packages::lookup_package_symbol(name).is_none()
                        }))
                {
                    return Err(invalid(rest));
                }
                if let Some(name) = name
                    && let Some(node) = self.undefined_in_text(name)
                {
                    // Kept as the command it is, as in math mode, between
                    // the text runs around it.
                    self.push_hbox_text(&literal[..literal.len() - rest.len()], style, nodes);
                    nodes.push(node);
                    rest = skip_control_word_space(token, after);
                    literal = rest;
                    self.ensure_node_budget(rest)?;
                    continue;
                }
                rest = skip_control_word_space(token, after);
                continue;
            }
            self.push_hbox_text(&literal[..literal.len() - rest.len()], style, nodes);
            self.ensure_node_budget(rest)?;
            if let Some(close) = close {
                let (remaining, math) = math_end(after, close)?;
                let pending_script = self.implicit_base_script.take();
                let parsed = self.parse_node_list(math);
                self.implicit_base_script = pending_script;
                let (left, math_nodes) = parsed?;
                if !left.is_empty() {
                    return Err(invalid(left));
                }
                let math_nodes = self.resolve_infix_fraction(math_nodes);
                nodes.push(self.flatten_single(&math_nodes));
                rest = remaining;
            } else if let Some(inner_style) = nested_style {
                let (remaining, inner) = argument(after)?;
                self.hbox_runs(inner, inner_style, box_syntax, nodes)?;
                rest = remaining;
            } else {
                let (remaining, inner) = self.parse_command(rest)?;
                nodes.push(inner);
                // Space after an argument is not space after a control word.
                rest = if matches!(token, r"\reflectbox" | r"\verb") {
                    remaining
                } else {
                    skip_control_word_space(token, remaining)
                };
            }
            self.ensure_node_budget(rest)?;
            literal = rest;
        }
        self.push_hbox_text(literal, style, nodes);
        self.ensure_node_budget(rest)
    }

    /// A control word the text decoder would drop that math mode keeps as an
    /// undefined command (`\text{a\foo b}`): reported once by name and kept
    /// as that command, without arguments, since a group after it is text.
    /// `None` for any command text or math mode knows.
    fn undefined_in_text(&mut self, name: &str) -> Option<NodeId> {
        if name.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphabetic())
            || !super::text_drops_control_word(name)
        {
            return None;
        }
        let spelling = format!("\\{name}");
        let dangerous = crate::ast::undefined::is_dangerous_command(&spelling)
            && !crate::ast::undefined::is_context_command(&spelling);
        if !dangerous && !super::reads_as_undefined_command(&spelling) {
            return None;
        }
        self.classify_undefined(name, &spelling);
        let name = self.arena.push_str(&spelling);
        Some(self.arena.push_node(CompactNode::UndefinedCommand {
            name,
            arguments: NodeSpan::EMPTY,
        }))
    }

    fn push_hbox_text(&mut self, raw: &str, style: TextStyle, nodes: &mut SmallVec<[NodeId; 8]>) {
        if raw.contains("\\textcircled") {
            self.report_lost_circles(raw);
        }
        if !raw.is_empty() {
            let text = clean_text_content(raw);
            if !text.is_empty() {
                let sid = self.arena.push_str(&text);
                let node = self.arena.push_node(CompactNode::Text(style, sid));
                nodes.push(node);
            }
        }
    }

    /// A `\textcircled` the text decoder draws no circle for: one around
    /// more than one character, or whose argument is not in this run (it
    /// holds inline math). Its argument is kept without the circle.
    #[cold]
    #[inline(never)]
    fn report_lost_circles(&mut self, raw: &str) {
        let pairs = text_brace_pairs(raw);
        let bytes = raw.as_bytes();
        for (at, word) in raw.match_indices("\\textcircled") {
            let escaped = bytes[..at]
                .iter()
                .rev()
                .take_while(|&&b| b == b'\\')
                .count()
                % 2
                == 1;
            let after = &raw[at + word.len()..];
            if escaped || after.starts_with(|ch: char| ch.is_ascii_alphabetic()) {
                continue;
            }
            let i = raw.len() - after.trim_start().len();
            let kept = match bytes.get(i) {
                Some(b'{') => pairs
                    .binary_search_by_key(&i, |&(open, _)| open)
                    .ok()
                    .is_some_and(|index| {
                        let mut base = String::new();
                        push_text_content(&mut base, &raw[i + 1..pairs[index].1], 1);
                        base.is_empty() || text_accent::circles_one_character(&base)
                    }),
                Some(b'}') | None => false,
                Some(_) => true,
            };
            if !kept {
                self.warn_with_code(
                    "\\textcircled draws its circle around one character only here; the circle is dropped",
                    DiagnosticCode::ReaderInterpretation,
                );
            }
        }
    }

    /// Merge adjacent text of the same style: a logo/control word such as
    /// `\KaTeX` is still text in the surrounding hbox, and a source text group
    /// stays one canonical text node instead of gaining a structural brace row.
    pub(super) fn merge_hbox_text(&mut self, nodes: &mut SmallVec<[NodeId; 8]>) {
        let text = |this: &Self, id: NodeId| match *this.arena.node(id) {
            CompactNode::Text(style, sid) => Some((style, sid)),
            _ => None,
        };
        let (mut read, mut kept) = (0, 0);
        while read < nodes.len() {
            let first = nodes[read];
            let mut end = read + 1;
            if let Some((style, _)) = text(self, first) {
                while end < nodes.len()
                    && text(self, nodes[end]).is_some_and(|(next, _)| next == style)
                {
                    end += 1;
                }
                if end - read > 1 {
                    let joined: String = nodes[read..end]
                        .iter()
                        .filter_map(|&id| text(self, id))
                        .map(|(_, sid)| self.arena.str_val(sid))
                        .collect();
                    let sid = self.arena.push_str(&joined);
                    nodes[kept] = self.arena.push_node(CompactNode::Text(style, sid));
                } else {
                    nodes[kept] = first;
                }
            } else {
                nodes[kept] = first;
            }
            kept += 1;
            read = end;
        }
        nodes.truncate(kept);
    }
}
