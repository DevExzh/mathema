//! One output list can contain several source lists. Each operand needs
//! at least one byte, so only large spellings need the reader to count
//! them. Count after all quoting and operand separators have settled.

use super::{OutputBuffer, UnicodeOutput, UnicodeSink, write_node_c, write_nodes_c_tracking};
use crate::ast::{MathAtomType, SymbolKind, style::MathStyle};
use crate::error::{Config, Error, LimitKind, Result};
use crate::reader::{
    Reader,
    unicode_math::{UnicodeMathReader, is_run_char},
};
use crate::{AstArena, CompactExpr, CompactNode, MathExpr, NodeId, NodeSpan};

pub(super) enum Source<'a> {
    Heap(&'a MathExpr),
    Compact(&'a CompactExpr),
}

/// Digits may join, letters may spell functions, and a single space
/// node may write several operands. Use the actual reader, including its
/// checks on inner lists, under the request's work and depth limits. The
/// output already has a byte budget independent of the input budget.
#[cold]
pub(super) fn check(out: &mut OutputBuffer, config: &Config, source: Source<'_>) -> Result<()> {
    if out.chars().count() <= AstArena::MAX_CHILDREN {
        return Ok(());
    }
    let config = config
        .with_max_input_bytes(None)
        .with_source_ranges(out.contains('"'));
    let read = match UnicodeMathReader::parse_compact(out, &config) {
        Err(error)
            if matches!(
                error,
                Error::LimitExceeded {
                    kind: LimitKind::ListLength,
                    ..
                }
            ) =>
        {
            // Retry once, at existing boundaries only. The heap writer
            // needs a compact tree only when the flat spelling failed.
            let compact;
            let expr = match source {
                Source::Compact(expr) => expr,
                Source::Heap(expr) => {
                    compact = CompactExpr::from_math_expr_after_validation(expr)?;
                    &compact
                },
            };
            if !write_grouped(out, expr) {
                return Err(error);
            }
            if out.stopped() {
                return Ok(()); // finish reports the sink's error
            }
            UnicodeMathReader::parse_compact(out, &config)?
        },
        result => result?,
    };
    if config.source_ranges && read.diagnostics.is_empty() {
        separate_text(out, &read.expr);
    }
    Ok(())
}

/// A row in a list is already an ordinary atom. A font run, however,
/// inherits the class of its first atom. Keep only runs of ordinary
/// letters, numbers, text and glue. Exclude scripts, primes, fences and
/// operators that could take an adjacent group as their operand.
fn plain(arena: &AstArena, id: NodeId, styled: bool) -> bool {
    match *arena.node(id) {
        CompactNode::Identifier(s) | CompactNode::Number(s) => {
            let text = arena.str_val(s);
            !text.is_empty() && text.chars().all(is_run_char)
        },
        CompactNode::Text(_, s) => !arena.str_val(s).is_empty() && arena.str_val(s).is_ascii(),
        CompactNode::Space(_) => true,
        CompactNode::Symbol(SymbolKind::BinaryOp | SymbolKind::Relation, s) => {
            !styled && matches!(arena.str_val(s), "+" | "-" | "−" | "=")
        },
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

/// Retain the outermost row and font boundaries in a plain list. Each
/// group costs one parent slot. If its contents still overflow, the
/// second read refuses the write. Never split a run at an arbitrary byte.
fn write_grouped(out: &mut OutputBuffer, expr: &CompactExpr) -> bool {
    let arena = &expr.arena;
    // Direct writers can receive the outer row that normalization opens
    // when it is the entire expression.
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
    let mut out = UnicodeOutput::new(out, None);
    let style = MathStyle::from(expr.display);
    let mut start = 0;
    for (i, &id) in roots.iter().enumerate() {
        if out.stopped() {
            return true;
        }
        if group(id) {
            write_nodes_c_tracking(&mut out, arena, &roots[start..i], style, None);
            out.push('〖');
            write_node_c(&mut out, arena, id, style);
            out.push('〗');
            start = i + 1;
        }
    }
    write_nodes_c_tracking(&mut out, arena, &roots[start..], style, None);
    out.settle();
    true
}

/// Flattening a styled run puts its quoted separators in an ordinary
/// list on reread. Match the ignored blank the ordinary writer puts
/// before such text, including after a group retained above. Work from
/// the reader's sibling boundaries so a quote inside text is untouched.
fn separate_text(out: &mut OutputBuffer, expr: &CompactExpr) {
    fn gaps(out: &str, arena: &AstArena, list: NodeSpan, result: &mut Vec<usize>) {
        let mut after_atom = false;
        for &id in arena.children(list) {
            after_atom = match *arena.node(id) {
                CompactNode::Identifier(_) | CompactNode::Number(_) => true,
                CompactNode::MathAtom {
                    atom_type: MathAtomType::Ord,
                    content,
                } => {
                    if let CompactNode::Row(inner) = *arena.node(content) {
                        gaps(out, arena, inner, result);
                    }
                    true
                },
                CompactNode::Text(..) if after_atom => {
                    if let Some(range) = arena.source_range(id)
                        && out[range.start..].starts_with('"')
                        && !out[..range.start].ends_with(' ')
                    {
                        result.push(range.start);
                    }
                    false
                },
                _ => false,
            };
        }
    }

    let mut blanks = Vec::new();
    gaps(out, &expr.arena, expr.roots, &mut blanks);
    if !blanks.is_empty() && out.fits(blanks.len()) {
        let written = out.split_off(0);
        let mut from = 0;
        for at in blanks {
            out.push_str(&written[from..at]);
            out.push(' ');
            from = at;
        }
        out.push_str(&written[from..]);
    }
}
