//! [`Config::ignore_color`](crate::Config::ignore_color): the pass that
//! removes every color from an expression that was just read, so that every
//! writer and renderer obeys it without a reader knowing.
//!
//! What stays is what LaTeX keeps when it draws no color (the `monochrome`
//! option of the `color` package): a colored node is its content, a
//! `\fcolorbox` its uncolored frame, a `\colorbox` the `\fboxsep` kerns
//! beside its content, and a background that is all of a table cell
//! (colortbl, which takes no space) nothing.

use super::Rational;
use super::arena::AstArena;
use super::compact::{CompactExpr, CompactNode, NodeId, StrId};
use crate::error::Result;

/// The `\fboxsep` a `\colorbox` keeps on each side of its content, in ems of
/// the current size, as the renderer pads it.
const BOX_SEP: Rational = Rational { num: 3, den: 10 };

/// Remove every color of `expr`.
pub(crate) fn strip_colors(expr: &mut CompactExpr) -> Result<()> {
    let arena = &mut expr.arena;
    if !arena
        .nodes()
        .iter()
        .any(|node| matches!(node, CompactNode::Color { .. } | CompactNode::Boxed { .. }))
    {
        return Ok(());
    }
    let count = arena.node_count() as u32;
    // A cell that is all a background loses it, and the space it took.
    for index in 0..count {
        if let CompactNode::Array { cells, .. } = *arena.node(NodeId::new(index)) {
            for position in 0..arena.children(cells).len() {
                let mut cell = arena.children(cells)[position];
                if let CompactNode::AlignedCell { content, .. }
                | CompactNode::SpannedCell { content, .. } = *arena.node(cell)
                {
                    cell = content;
                }
                if let CompactNode::Row(span) = *arena.node(cell)
                    && let [only] = *arena.children(span)
                {
                    cell = only;
                }
                if let CompactNode::Boxed {
                    content,
                    bg_color,
                    border_color,
                } = *arena.node(cell)
                    && !arena.str_val(bg_color).is_empty()
                    && arena.str_val(border_color).is_empty()
                {
                    unwrap(arena, cell, content);
                }
            }
        }
    }
    // Boxes before colors: a color that holds a box takes its place as it is
    // then.
    for index in 0..count {
        let id = NodeId::new(index);
        let CompactNode::Boxed {
            content,
            bg_color,
            border_color,
        } = *arena.node(id)
        else {
            continue;
        };
        if !arena.str_val(border_color).is_empty() {
            // `\fcolorbox`: the frame stays, in the text's color.
            *arena.node_mut_in_place(id) = CompactNode::Boxed {
                content,
                bg_color: StrId::EMPTY,
                border_color: StrId::EMPTY,
            };
        } else if !arena.str_val(bg_color).is_empty() {
            // `\colorbox`: the kerns of `\fboxsep` stay beside the content.
            let before = arena.push_node(CompactNode::Space(BOX_SEP));
            let after = arena.push_node(CompactNode::Space(BOX_SEP));
            let row = arena.push_children(&[before, content, after])?;
            *arena.node_mut_in_place(id) = CompactNode::Row(row);
        }
    }
    for index in 0..count {
        let id = NodeId::new(index);
        if !matches!(*arena.node(id), CompactNode::Color { .. }) {
            continue;
        }
        let mut content = id;
        while let CompactNode::Color { content: inner, .. } = *arena.node(content) {
            content = inner;
        }
        unwrap(arena, id, content);
    }
    Ok(())
}

/// Put `content` in the place of the node at `id`. A declaration alone would
/// apply to what follows it there, so it stays in an ordinary atom.
fn unwrap(arena: &mut AstArena, id: NodeId, content: NodeId) {
    match *arena.node(content) {
        CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_) | CompactNode::Newline => {
            *arena.node_mut_in_place(id) = CompactNode::MathAtom {
                atom_type: super::MathAtomType::Ord,
                content,
            };
        },
        _ => arena.replace_from(id, content),
    }
}
