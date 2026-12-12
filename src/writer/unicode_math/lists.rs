//! Count each list at the level where the reader will see it.
//! A row or a font change has no delimiters, so all its letters contribute
//! to the enclosing list. A closed operand and quoted text cost one slot
//! there, however long their contents. Matrices also have a rectangular
//! list of cells, including cells the reader supplies.

use super::{
    OutputBuffer, UnicodeOutput, UnicodeSink, marks_previous, write_node_c, write_nodes_c_tracking,
};
use crate::ast::{SymbolKind, style::MathStyle};
use crate::error::{Error, LimitKind, Result, Strictness};
use crate::reader::unicode_math::{self, is_math_digit, is_run_char, scan_quoted_text};
use crate::unicode::symbols::unicode_math_operator_prefix;
use crate::{AstArena, CompactExpr, CompactNode, MathExpr, NodeId, NodeSpan};

const MAX: usize = AstArena::MAX_CHILDREN;

/// Lists that close before the output reaches this many bytes are not
/// recorded: none can pass the limit, and most outputs stay below it.
/// An enclosing list then counts their bytes in full, at most this many
/// more, so the slow check can only fire needlessly for a list already
/// within this distance of the limit.
const UNTRACKED: usize = 4096;

pub(super) enum Source<'a> {
    Heap(&'a MathExpr),
    Compact(&'a CompactExpr),
}

fn too_long() -> Error {
    Error::LimitExceeded {
        kind: LimitKind::ListLength,
        limit: MAX,
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum OperandKind {
    Text,
    Parentheses,
    Invisible,
    Box,
    Root,
    Table,
    // One cell, or one side of the & in an indexed radical.
    Part,
}

impl OperandKind {
    fn short(self) -> &'static str {
        match self {
            Self::Text => r#""x""#,
            Self::Parentheses => "(x)",
            Self::Invisible => "〖xx〗",
            Self::Box => "▭(x)",
            Self::Root => "√(x)",
            Self::Table => "■(x)",
            Self::Part => "x",
        }
    }
}

/// A completed operand in the current list. The short spelling stands
/// for it if the reader has to resolve binding in the parent list.
struct Operand {
    start: usize,
    end: usize,
    kind: OperandKind,
}

pub(super) struct Lists {
    operands: smallvec::SmallVec<[Operand; 4]>,
    overflow: bool,
    pub(super) verbatim_syntax: bool,
    strictness: Strictness,
}

impl Lists {
    pub(super) fn new(strictness: Strictness) -> Self {
        Self {
            operands: smallvec::SmallVec::new(),
            overflow: false,
            verbatim_syntax: false,
            strictness,
        }
    }

    /// An insertion or replacement invalidates offsets after it. Count
    /// those bytes in full again. No edit can undo an overflowing list:
    /// the only speculative write is a simple (unbracketed) script.
    pub(super) fn edited(&mut self, at: usize) {
        while self.operands.last().is_some_and(|op| op.end > at) {
            self.operands.pop();
        }
    }

    /// Close a list. Only immediate children are still on the stack.
    /// A verbatim name with syntax can cross an apparent delimiter.
    /// Charge the remaining spelling in full in that case.
    #[inline]
    pub(super) fn close(&mut self, out: &str, start: usize, kind: OperandKind) {
        if out.len() > UNTRACKED {
            self.close_tracked(out, start, kind);
        }
    }

    #[inline(never)]
    fn close_tracked(&mut self, out: &str, start: usize, kind: OperandKind) {
        if self.overflow || self.verbatim_syntax || out.len() <= start {
            return;
        }
        let mut first = self.operands.len();
        while first > 0 && self.operands[first - 1].start >= start {
            first -= 1;
        }
        if kind != OperandKind::Text && self.exceeds(out, start, first) {
            self.overflow = true;
        }
        self.operands.truncate(first);
        self.operands.push(Operand {
            start,
            end: out.len(),
            kind,
        });
    }

    pub(super) fn table(&mut self, out: &str, start: usize, rows: usize, widest: usize) {
        if self.verbatim_syntax || self.overflow {
            return;
        }
        if rows.saturating_mul(widest) > MAX {
            self.overflow = true;
        }
        self.edited(start);
        self.operands.push(Operand {
            start,
            end: out.len(),
            kind: OperandKind::Table,
        });
    }

    /// An unaccounted byte can contribute at most one operand,
    /// including in a run of letters, spaces or fixed delimiters. Most
    /// lists are shorter than the limit in bytes alone.
    #[inline]
    fn exceeds(&self, out: &str, start: usize, first: usize) -> bool {
        (self.verbatim_syntax || out.len() - start > MAX) && self.exceeds_slow(out, start, first)
    }

    #[cold]
    #[inline(never)]
    fn exceeds_slow(&self, out: &str, start: usize, first: usize) -> bool {
        let mut bound = out.len() - start;
        // A verbatim name can introduce a matrix even without an
        // Array node. Every row needs an @ except the last, every
        // column an & except the first. Include quoted separators in
        // this upper bound; the targeted check recognises quoting.
        let list = &out[start..];
        if self.verbatim_syntax
            && list.contains(['■', '█', 'Ⓒ'])
            && (list.matches('@').count() + 1).saturating_mul(list.matches('&').count() + 1) > MAX
        {
            return self.check_list(out, start, &self.operands[first..], true);
        }
        if bound <= MAX {
            return false;
        }
        let children = &self.operands[first..];
        for op in children {
            bound -= op.end - op.start - 1;
        }
        bound > MAX && self.check_list(out, start, children, false)
    }

    #[cold]
    fn check_list(&self, out: &str, start: usize, children: &[Operand], padding: bool) -> bool {
        // Refine the byte bound to Unicode scalars, without visiting the
        // contents of any of the counted operands.
        let mut at = start;
        let mut chars = children.len();
        for op in children {
            chars += out[at..op.start].chars().count();
            at = op.end;
        }
        if !padding && chars + out[at..].chars().count() <= MAX {
            return false;
        }
        let mut list = String::new();
        let list = if children.is_empty() {
            &out[start..]
        } else {
            let mut at = start;
            for op in children {
                list.push_str(&out[at..op.start]);
                list.push_str(op.kind.short());
                at = op.end;
            }
            list.push_str(&out[at..]);
            &list
        };
        let contents = list
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .or_else(|| list.strip_prefix('〖').and_then(|s| s.strip_suffix('〗')))
            .unwrap_or(list);
        if let Some(count) = flat_count(contents) {
            return count.items > MAX;
        }
        // Script chains, fractions, fixed fences and n-ary operands
        // depend on their neighbours. Resolve only this list.
        unicode_math::list_overflows(list, self.strictness)
    }

    pub(super) fn finish(&self, out: &mut OutputBuffer, source: Source<'_>) -> Result<()> {
        if out.stopped() {
            return Ok(()); // OutputBuffer reports the writer's error.
        }
        if self.overflow {
            return Err(too_long());
        }
        if self.exceeds(out, 0, 0) {
            regroup(out, source, self.strictness)?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Count {
    items: usize,
    function: bool,
}

/// An upper bound on the reader's items for the alphabet of lists we can
/// regroup. Letters are separate operands, except at a function name.
/// Consecutive digits make one number, ordinary blanks none, typographic
/// spaces one each. The reader may join more (digits across a blank,
/// adjacent quoted texts), never fewer, so an overflow is never missed;
/// near the limit a list can be regrouped or refused that would fit.
fn flat_count(mut text: &str) -> Option<Count> {
    let mut count = Count::default();
    while let Some(c) = text.chars().next() {
        let rest = &text[c.len_utf8()..];
        text = match c {
            ' ' => {
                text = rest;
                continue;
            },
            '"' => &rest[scan_quoted_text(rest, |_| {})? + 1..],
            '0'..='9' => rest.trim_start_matches(|c: char| c.is_ascii_digit()),
            '+' | '=' | '-' | '−' => rest,
            _ if unicode_math::space_width(c).is_some() => rest,
            _ if is_math_digit(c) => rest.trim_start_matches(is_math_digit),
            _ if c.is_ascii_alphabetic() => {
                if let Some((op, _)) = unicode_math_operator_prefix(text) {
                    count.function = true;
                    &text[op.len()..]
                } else {
                    rest
                }
            },
            _ if is_run_char(c) && !marks_previous(c) => rest,
            _ => return None,
        };
        count.items += 1;
    }
    Some(count)
}

#[cold]
fn regroup(out: &mut OutputBuffer, source: Source<'_>, strictness: Strictness) -> Result<()> {
    let Some(before) = flat_count(out).filter(|count| !count.function) else {
        return Err(too_long());
    };
    let compact;
    let expr = match source {
        Source::Compact(expr) => expr,
        // The output already overflows. Report that, whatever the
        // conversion's own limits say.
        Source::Heap(expr) => {
            compact = CompactExpr::from_math_expr_after_validation(expr).map_err(|_| too_long())?;
            &compact
        },
    };
    if write_grouped(out, expr, before.items, strictness) || out.stopped() {
        Ok(())
    } else {
        Err(too_long())
    }
}

/// A row in a list is already an ordinary atom. A font run, however,
/// inherits the class of its first atom. Keep only runs of ordinary
/// letters, numbers, text and glue. Exclude scripts, primes, fences and
/// operators that could take an adjacent group as their operand.
fn plain(arena: &AstArena, id: NodeId, styled: bool) -> bool {
    match *arena.node(id) {
        CompactNode::Identifier(s) | CompactNode::Number(s) => {
            let text = arena.str_val(s);
            !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric())
        },
        CompactNode::Text(_, s) => !arena.str_val(s).is_empty() && arena.str_val(s).is_ascii(),
        CompactNode::Space(_) => true,
        CompactNode::Symbol(SymbolKind::BinaryOp, s) => {
            !styled && matches!(arena.str_val(s), "+" | "-" | "−")
        },
        CompactNode::Symbol(SymbolKind::Relation, s) => !styled && arena.str_val(s) == "=",
        CompactNode::Row(span) => {
            !span.is_empty()
                && arena
                    .children(span)
                    .iter()
                    .all(|&child| plain(arena, child, styled))
        },
        CompactNode::Styled(_, span) => {
            let children = arena.children(span);
            // A run of glue alone would become an atom.
            children
                .iter()
                .any(|&child| !matches!(arena.node(child), CompactNode::Space(_)))
                && children.iter().all(|&child| plain(arena, child, true))
        },
        _ => false,
    }
}

/// Skip singleton groups that cannot shorten a list. One identifier
/// can itself be a whole list of letters.
fn multiple(arena: &AstArena, mut span: NodeSpan) -> bool {
    while let [only] = *arena.children(span) {
        match *arena.node(only) {
            CompactNode::Row(inner) | CompactNode::Styled(_, inner) => span = inner,
            CompactNode::Identifier(s) => return arena.str_val(s).chars().nth(1).is_some(),
            _ => return false,
        }
    }
    !span.is_empty()
}

/// Retain only existing boundaries. We accept a small source alphabet
/// (ASCII letters and digits before styling, so no combining marks of
/// any category). Check the *written* pieces too: a styled "log" or
/// "1sin" at a new end of word could now be a function. Splitting a
/// number at a boundary would increase the sum of the counts.
fn write_grouped(
    out: &mut OutputBuffer,
    expr: &CompactExpr,
    before: usize,
    strictness: Strictness,
) -> bool {
    let arena = &expr.arena;
    let mut roots = arena.children(expr.roots);
    while let [only] = *roots
        && let CompactNode::Row(span) = *arena.node(only)
    {
        roots = arena.children(span);
    }
    let group = |id| match *arena.node(id) {
        CompactNode::Row(span) | CompactNode::Styled(_, span) => multiple(arena, span),
        _ => false,
    };
    if roots.len() < 2
        || !roots.iter().any(|&id| group(id))
        || !roots.iter().all(|&id| plain(arena, id, false))
    {
        return false;
    }

    out.truncate(0);
    let buffer = out;
    let mut lists = Lists::new(strictness);
    // No `WrittenExpression`: the plain alphabet has no scripts whose
    // depth or leading base it would track, and the whole expression
    // already passed those checks in the first write.
    let mut out = UnicodeOutput::new(&mut *buffer, None, &mut lists);
    let style = MathStyle::from(expr.display);
    let mut sum = 0;
    let mut parent = 0;
    let mut add = |part: &str, grouped: bool| {
        let Some(count) = flat_count(part) else {
            return false;
        };
        sum += count.items;
        parent += if grouped { 1 } else { count.items };
        !count.function && count.items <= MAX && parent <= MAX
    };
    let mut start = 0;
    for (i, &id) in roots.iter().enumerate() {
        if group(id) {
            let from = out.len();
            write_nodes_c_tracking(&mut out, arena, &roots[start..i], style, None);
            if !add(&out[from..], false) {
                return false;
            }
            out.push('〖');
            let from = out.len();
            write_node_c(&mut out, arena, id, style);
            if !add(&out[from..], true) {
                return false;
            }
            out.push('〗');
            start = i + 1;
        }
    }
    let from = out.len();
    write_nodes_c_tracking(&mut out, arena, &roots[start..], style, None);
    let fits = add(&out[from..], false) && sum == before;
    // The counts above are of the spelling as written. Refuse it if a
    // final pass would still change it.
    let written = out.len();
    out.settle();
    fits && buffer.len() == written
}
