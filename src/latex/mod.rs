pub mod error;
mod macro_args;
pub mod mhchem;
pub mod packages;
pub mod parse;
pub mod physics;
pub mod preprocess;
pub mod siunitx;

/// Capture a balanced `{ ... }` group at the start of `input` (after optional
/// leading whitespace).
///
/// Returns `(rest_after_close_brace, body_without_braces)` or `None` when the
/// input does not begin with a brace group. Backslash escapes (`\{`, `\}`) are
/// honored so escaped braces do not unbalance the scan.
#[must_use]
pub(crate) fn capture_braced(input: &str) -> Option<(&str, &str)> {
    let trimmed = input.trim_start();
    let rest = trimmed.strip_prefix('{')?;
    let mut depth = 1usize;
    let mut escaped = false;
    for (i, &b) in rest.as_bytes().iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match b {
            b'\\' => escaped = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&rest[i + 1..], &rest[..i]));
                }
            },
            _ => {},
        }
    }
    None
}

/// Both kinds are written as `{}`. Only the first can be collapsed on
/// input, since other formats (in particular MathML) keep authored symbols.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlankLimit {
    Empty,
    Invisible,
}

/// A present limit can be replaced by `{}` only if the whole box is empty.
/// Even glyphless atoms can put glue between them (`\int_{{}\mathop{}}`).
/// Check each math list separately, including those inside wrappers, using
/// the same all-styles spacing test as for a single run of glyphs.
pub(crate) fn blank_limit(
    arena: &crate::ast::arena::AstArena,
    limit: crate::ast::compact::NodeId,
) -> Option<BlankLimit> {
    use crate::ast::atoms::{
        AtomType, classify_node_c_in, is_invisible, is_space_c, is_unspaced_list,
    };
    use crate::ast::compact::CompactNode;
    use crate::ast::{SymbolKind, style::MathStyle};
    use smallvec::SmallVec;
    if limit.is_none() {
        return None;
    }
    let mut blank = BlankLimit::Empty;
    // Groups may be deeply nested. Walk them without recursion.
    let mut pending = SmallVec::<[_; 8]>::new();
    pending.push(limit);
    while let Some(id) = pending.pop() {
        match *arena.node(id) {
            CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                let children = arena.children(span);
                if children.len() > 1 {
                    let mut atoms = SmallVec::<[_; 8]>::new();
                    let mut grouped_class = false;
                    for &child in children {
                        if !is_space_c(arena, child)
                            && !matches!(
                                arena.node(child),
                                CompactNode::StyleSwitch(_) | CompactNode::Newline
                            )
                        {
                            let class = classify_node_c_in(arena, child, MathStyle::Text);
                            // Mathema can inherit the inner class of a font
                            // or color. TeX sees an ordinary group instead.
                            grouped_class |= class != AtomType::Ord
                                && matches!(
                                    arena.node(child),
                                    CompactNode::Color { .. } | CompactNode::Styled(..)
                                );
                            atoms.push(class);
                        }
                    }
                    if atoms.len() > 1 && (grouped_class || !is_unspaced_list(&atoms)) {
                        return None;
                    }
                }
                pending.extend_from_slice(children);
            },
            CompactNode::Color { content, .. }
            | CompactNode::Phantom(content, _)
            | CompactNode::MathAtom { content, .. } => pending.push(content),
            CompactNode::Space(width) if width.num == 0 => {},
            CompactNode::Text(_, text) if arena.str_val(text).is_empty() => {},
            CompactNode::StyleSwitch(_) | CompactNode::Newline => {},
            CompactNode::Symbol(kind, text)
                if is_invisible(arena.str_val(text))
                    || (kind == SymbolKind::Fence && arena.str_val(text).is_empty()) =>
            {
                blank = BlankLimit::Invisible;
            },
            _ => return None,
        }
    }
    Some(blank)
}

/// Remove the line breaks and style switches, which draw nothing there,
/// from every list of a limit that [`blank_limit`] found blank. Visit the
/// lists and wrappers it visits, without recursion, and keep everything
/// else (the invisible operators of a [`BlankLimit::Invisible`] limit).
pub(crate) fn drop_blank_controls(
    arena: &mut crate::ast::arena::AstArena,
    limit: crate::ast::compact::NodeId,
) {
    use crate::ast::compact::{CompactNode, NodeId};
    use smallvec::SmallVec;
    let is_control =
        |node: &CompactNode| matches!(node, CompactNode::Newline | CompactNode::StyleSwitch(_));
    let mut pending = SmallVec::<[NodeId; 8]>::new();
    let mut kept = SmallVec::<[NodeId; 8]>::new();
    pending.push(limit);
    while let Some(id) = pending.pop() {
        match *arena.node(id) {
            CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                let children = arena.children(span);
                pending.extend_from_slice(children);
                if !children.iter().any(|&child| is_control(arena.node(child))) {
                    continue;
                }
                kept.clear();
                kept.extend(
                    children
                        .iter()
                        .copied()
                        .filter(|&child| !is_control(arena.node(child))),
                );
                let new_span = arena.push_children_deferred(&kept);
                match arena.node_mut_in_place(id) {
                    CompactNode::Row(span) | CompactNode::Styled(_, span) => *span = new_span,
                    _ => unreachable!(),
                }
            },
            CompactNode::Color { content, .. }
            | CompactNode::Phantom(content, _)
            | CompactNode::MathAtom { content, .. } => pending.push(content),
            _ => {},
        }
    }
}

/// Find the first closing square bracket outside TeX groups. The caller
/// supplies the contents after the optional argument's opening bracket.
/// Literal control symbols and verbatim tokens do not change group depth.
pub(crate) fn optional_argument_end(input: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                if let Some(end) = preprocess::find_verb_end(input, i) {
                    i = end;
                } else {
                    i += 1;
                    if let Some(ch) = input[i..].chars().next() {
                        i += ch.len_utf8();
                    }
                }
                continue;
            },
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            b']' if depth == 0 => return Some(i),
            _ => {},
        }
        i += 1;
    }
    None
}

/// Length of a control word after the backslash. Recognize KaTeX's
/// leading-`@` internal names while keeping the ordinary math character in
/// expressions such as `\alpha@x` outside the control word.
#[inline]
fn control_word_len(name: &str) -> usize {
    let bytes = name.as_bytes();
    if bytes.first() == Some(&b'@') && bytes.get(1).is_some_and(u8::is_ascii_alphabetic) {
        bytes
            .iter()
            .take_while(|&&b| b.is_ascii_alphabetic() || b == b'@')
            .count()
    } else {
        bytes.iter().take_while(|b| b.is_ascii_alphabetic()).count()
    }
}

/// Split off one TeX character, control word, or control symbol before argument expansion.
/// A combining mark is part of the character before it, but not of a brace or
/// math shift, which the math reader takes as one either way (TeX reads
/// `{̸x}` as a group): where text finds the end of its math,
/// `\colorbox{red}{$a\mathbin{̸x}$}`, the braces must pair the same.
fn split_token(input: &str) -> Option<(&str, &str)> {
    let len = if let Some(name) = input.strip_prefix('\\') {
        let first = name.chars().next()?;
        1 + control_word_len(name).max(first.len_utf8())
    } else {
        // An ASCII character with no combining mark after it (the next
        // byte does not start U+0300-U+036F), or a brace or math shift.
        if let [first, rest @ ..] = input.as_bytes()
            && first.is_ascii()
            && (matches!(first, b'{' | b'}' | b'$') || !matches!(rest.first(), Some(0xCC | 0xCD)))
        {
            return Some((&input[1..], &input[..1]));
        }
        let mut chars = input.chars();
        let base = chars.next()?;
        base.len_utf8()
            + chars
                .take_while(|c| ('\u{0300}'..='\u{036f}').contains(c))
                .map(char::len_utf8)
                .sum::<usize>()
    };
    Some((&input[len..], &input[..len]))
}

fn text_style(name: &str) -> Option<crate::ast::TextStyle> {
    use crate::ast::TextStyle;
    Some(match name {
        "textbf" => TextStyle::Bold,
        "textit" | "emph" => TextStyle::Italic,
        "texttt" => TextStyle::Monospace,
        "textsf" => TextStyle::SansSerif,
        "text" | "textrm" | "textnormal" | "textup" | "textmd" | "mbox" | "hbox" => {
            TextStyle::Normal
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
