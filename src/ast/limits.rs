//! Operators whose scripts are limits and horizontal decorations that take labels.

use super::arena::AstArena;
use super::compact::{CompactNode, NodeId};
use super::{AccentPosition, MAX_AST_DEPTH, MathAtomType, MathNode, SymbolKind};

/// A movable script on an operator is its limit. MathML can also set the
/// movable flag on a plain stack (`<munder>` without `accentunder`), where
/// a brace glyph still denotes a decoration.
pub(crate) fn is_limit_operator(node: &CompactNode) -> bool {
    matches!(
        node,
        CompactNode::Symbol(SymbolKind::LargeOp, _)
            | CompactNode::Operator { .. }
            | CompactNode::StructuredOperator { .. }
            | CompactNode::MathAtom {
                atom_type: MathAtomType::Op,
                ..
            }
    )
}

pub(crate) fn is_limit_operator_math(node: &MathNode) -> bool {
    matches!(
        node,
        MathNode::Symbol(SymbolKind::LargeOp, _)
            | MathNode::Operator(_)
            | MathNode::StructuredOperator { .. }
            | MathNode::MathAtom {
                atom_type: MathAtomType::Op,
                ..
            }
    )
}

/// Decorations which displace a label on the same side of a stack.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decoration {
    Brace(AccentPosition),
    Line,
}

impl Decoration {
    fn side(self) -> Option<AccentPosition> {
        match self {
            Self::Brace(side) => Some(side),
            Self::Line => None,
        }
    }
}

/// Only the matching glyph on the indicated side makes a brace.
pub(crate) fn decoration(mark: &str, side: AccentPosition) -> Option<Decoration> {
    match crate::unicode::symbols::fixed_script_decoration(mark, side)? {
        "overbrace" | "underbrace" => Some(Decoration::Brace(side)),
        _ => Some(Decoration::Line),
    }
}

fn brace_accent(glyph: char, side: AccentPosition, wide: bool) -> Option<Decoration> {
    match (glyph, side, wide) {
        ('⏞', AccentPosition::Above, _)
        | ('⏟', AccentPosition::Below, _)
        | ('⎴', AccentPosition::Above, true)
        | ('⎵', AccentPosition::Below, true) => Some(Decoration::Brace(side)),
        _ => None,
    }
}

/// The label on the brace side is set first. A decoration opposite it
/// forms the outside of the stack (`\overbrace{x}^a_⏟` is an underbrace).
/// An ordinary outer label keeps the class of a line but cannot take
/// another label as a brace.
fn paired_decoration(
    side: impl FnOnce() -> Option<AccentPosition>,
    lower: Option<Decoration>,
    upper: Option<Decoration>,
) -> Option<Decoration> {
    if lower.is_none() && upper.is_none() {
        return None;
    }
    let (own, other) = match side()? {
        AccentPosition::Above => (upper, lower),
        AccentPosition::Below => (lower, upper),
    };
    other.or(own.filter(|&d| d == Decoration::Line))
}

/// A horizontal brace or bracket takes labels as limits. A movable
/// script is already a limit, even when its glyph is ⏞ (`\intop^⏞`).
pub(crate) fn brace_side(arena: &AstArena, id: NodeId) -> Option<AccentPosition> {
    stack_decoration(arena, id).and_then(Decoration::side)
}

pub(crate) fn stack_decoration(arena: &AstArena, id: NodeId) -> Option<Decoration> {
    use AccentPosition::{Above, Below};
    let mark = |id, position| match *arena.node(id) {
        CompactNode::Symbol(_, sid) => decoration(arena.str_val(sid), position),
        _ => None,
    };
    match *arena.node(id) {
        CompactNode::Overscript {
            base,
            over,
            movable_limits,
        } if !movable_limits || !is_limit_operator(arena.node(arena.operator_core(base))) => {
            mark(over, Above)
        },
        CompactNode::Underscript {
            base,
            under,
            movable_limits,
        } if !movable_limits || !is_limit_operator(arena.node(arena.operator_core(base))) => {
            mark(under, Below)
        },
        CompactNode::UnderOver {
            base, under, over, ..
        } => paired_decoration(
            || brace_side(arena, base),
            mark(under, Below),
            mark(over, Above),
        ),
        CompactNode::Accent {
            accent,
            position,
            wide,
            ..
        } => brace_accent(accent, position, wide),
        _ => None,
    }
}

/// As in [`AstArena::operator_core`].
fn operator_core(mut base: &MathNode) -> &MathNode {
    loop {
        match base {
            MathNode::Row(nodes) if nodes.len() == 1 => base = &nodes[0],
            MathNode::Color { content, .. } => base = content,
            _ => return base,
        }
    }
}

/// Heap counterpart of [`brace_side`].
pub(crate) fn brace_side_math(node: &MathNode) -> Option<AccentPosition> {
    stack_decoration_math(node).and_then(Decoration::side)
}

pub(crate) fn stack_decoration_math(node: &MathNode) -> Option<Decoration> {
    stack_decoration_math_depth(node, 0)
}

fn stack_decoration_math_depth(node: &MathNode, depth: usize) -> Option<Decoration> {
    use AccentPosition::{Above, Below};
    let mark = |node: &MathNode, position| match node {
        MathNode::Symbol(_, text) => decoration(text, position),
        _ => None,
    };
    match node {
        MathNode::Overscript {
            base,
            over,
            movable_limits,
        } if !movable_limits || !is_limit_operator_math(operator_core(base)) => mark(over, Above),
        MathNode::Underscript {
            base,
            under,
            movable_limits,
        } if !movable_limits || !is_limit_operator_math(operator_core(base)) => mark(under, Below),
        MathNode::UnderOver {
            base, under, over, ..
        } => paired_decoration(
            || {
                // The public heap spacing classifier can see an unvalidated tree.
                if depth >= MAX_AST_DEPTH {
                    return None;
                }
                stack_decoration_math_depth(base, depth + 1)?.side()
            },
            mark(under, Below),
            mark(over, Above),
        ),
        MathNode::Accent {
            accent,
            position,
            wide,
            ..
        } => brace_accent(*accent, *position, *wide),
        _ => None,
    }
}
