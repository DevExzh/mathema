//! [`Config::ignore_color`](crate::Config::ignore_color): the pass that
//! removes every color from an expression that was just read, so that every
//! writer and renderer obeys it without a reader knowing.
//!
//! What stays is what LaTeX keeps when it draws no color (the `monochrome`
//! option of the `color` package): a colored node is its content, a
//! `\fcolorbox` or a framed MathML box its uncolored frame, a `\colorbox` an
//! uncolored box as large, padded by `\fboxsep` on every side, and a
//! background that is all of a table cell (colortbl, which takes no space)
//! nothing.

use super::BoxShape;
use super::arena::AstArena;
use super::compact::{CompactExpr, CompactNode, NodeId, StrId};
use crate::error::Result;

/// Remove every color of `expr` if `config` ignores color: what every reader
/// does to what it read.
pub(crate) fn apply(expr: &mut CompactExpr, config: &crate::Config) -> Result<()> {
    if config.ignore_color {
        strip_colors(expr)?;
    }
    Ok(())
}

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
                // The test the renderer makes.
                if let CompactNode::Boxed {
                    content,
                    bg_color,
                    border_color,
                    shape,
                } = *arena.node(cell)
                    && shape.is_cell_background(
                        !arena.str_val(bg_color).is_empty(),
                        !arena.str_val(border_color).is_empty(),
                    )
                    && arena.attrs(cell).is_none()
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
            shape,
        } = *arena.node(id)
        else {
            continue;
        };
        // A frame stays, in the text's color; a box without one keeps its
        // padding.
        let framed = shape.is_framed(
            !arena.str_val(bg_color).is_empty(),
            !arena.str_val(border_color).is_empty(),
        );
        *arena.node_mut_in_place(id) = CompactNode::Boxed {
            content,
            bg_color: StrId::EMPTY,
            border_color: StrId::EMPTY,
            shape: if framed {
                BoxShape::Framed
            } else {
                BoxShape::Padded
            },
        };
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
