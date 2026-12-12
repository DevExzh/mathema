//! Colors in LaTeX output. Text that is no color (see [`super::color_spec`])
//! is not written, and the node it colors gives way to its content.
//!
//! An expression that was just read is rewritten by [`to_groups`]: the node
//! becomes the group its content makes, which is what LaTeX without the color
//! reads as. That is done before the expression is normalized, if it is.
//! Nothing is known about an expression handed to the writer directly: a
//! group in a normalized one would be flattened on the next read, and joining
//! its content to the neighbours could leave it unnormalized. So
//! [`with_ordinary_atoms`] writes an explicit ordinary atom, the atom a color's
//! group is in TeX.

use super::LossReport;
use super::color_spec::{is_color, is_text_color};
use crate::ast::MathAtomType;
use crate::ast::arena::AstArena;
use crate::ast::compact::{CompactExpr, CompactNode, NodeId, NodeSpan};
use crate::error::LatexProfile;
use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ColorArgument {
    Text,
    Box,
}

/// KaTeX accepts CSS names and hex directly. pdfLaTeX needs xcolor's HTML
/// model for CSS RGB and cannot paint an alpha channel.
pub(super) fn argument<'a>(
    spec: &'a str,
    kind: ColorArgument,
    profile: LatexProfile,
    css: bool,
    report: &mut LossReport,
) -> Option<(&'static str, Cow<'a, str>)> {
    if spec.is_empty() {
        return None;
    }
    let katex = profile == LatexProfile::KaTeX;
    if spec.eq_ignore_ascii_case("currentcolor") {
        return Some(("", Cow::Borrowed(if katex { spec } else { "." })));
    }
    if !spec.eq_ignore_ascii_case("transparent")
        && native_expression(spec, kind == ColorArgument::Text)
        && (katex
            || !css
            || matches!(
                spec,
                "black" | "white" | "red" | "blue" | "cyan" | "magenta" | "yellow"
            ))
    {
        return Some(("", Cow::Borrowed(spec)));
    }
    if spec == spec.trim()
        && let Some(color) = crate::css_colors::paint::concrete(spec)
    {
        if katex {
            if spec.starts_with('#') || is_named(spec) {
                return Some(("", Cow::Borrowed(spec)));
            }
            let mut hex = crate::css_colors::rgb_to_hex(color.rgb());
            if color.alpha != 255 {
                use std::fmt::Write;
                let _ = write!(hex, "{:02x}", color.alpha);
            }
            return Some(("", Cow::Owned(hex)));
        }
        if color.alpha == 0 {
            report.add(|| {
                "pdfLaTeX cannot represent zero alpha; the transparent paint was omitted".into()
            });
            return None;
        }
        if color.alpha != 255 {
            report.add(|| {
                "pdfLaTeX cannot represent partial alpha; the RGB color was written as opaque"
                    .into()
            });
        }
        if let Some(hex) = spec.strip_prefix('#').filter(|h| h.len() == 6) {
            return Some(("[HTML]", Cow::Borrowed(hex)));
        }
        let mut hex = crate::css_colors::rgb_to_hex(color.rgb());
        hex.remove(0);
        return Some(("[HTML]", Cow::Owned(hex)));
    }
    report.color(spec);
    None
}

fn native_expression(spec: &str, text: bool) -> bool {
    if spec.starts_with('#') || spec.contains('(') {
        return false;
    }
    if text {
        is_text_color(spec)
    } else {
        is_color(spec)
    }
}

fn writable(spec: &str, text: bool) -> bool {
    native_expression(spec, text)
        || spec.eq_ignore_ascii_case("currentcolor")
        || spec == spec.trim() && crate::css_colors::paint::concrete(spec).is_some()
}

/// Whether a color can be passed to xcolor's `named` model. Mixes and model
/// expressions need their own model or a temporary definition.
pub(super) fn is_named(spec: &str) -> bool {
    !spec.is_empty()
        && spec
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// The content of a node that is written as its content alone: a color, or a
/// box that is only that background.
fn uncolored_content(arena: &AstArena, node: &CompactNode) -> Option<NodeId> {
    match *node {
        CompactNode::Color { color, content } => {
            (!writable(arena.str_val(color), true)).then_some(content)
        },
        CompactNode::Boxed {
            content,
            bg_color,
            border_color,
            shape,
        } => {
            let background = arena.str_val(bg_color);
            (!background.is_empty()
                && !writable(background, false)
                && arena.str_val(border_color).is_empty()
                && !shape.is_framed(true, false))
            .then_some(content)
        },
        _ => None,
    }
}

/// Whether the expression has a node whose color is not written.
pub(crate) fn has_uncolored(expr: &CompactExpr) -> bool {
    // Most expressions have no color at all.
    expr.arena.nodes().iter().any(|node| {
        matches!(node, CompactNode::Color { .. } | CompactNode::Boxed { .. })
            && uncolored_content(&expr.arena, node).is_some()
    })
}

/// Rewrite the nodes whose color is not written as the groups of their
/// contents, as the reader makes them.
pub(crate) fn to_groups(expr: &mut CompactExpr) {
    if !has_uncolored(expr) {
        return;
    }
    let arena = &mut expr.arena;
    settle_attrs(arena, |_| true);
    let nodes = arena.node_count() as u32;
    for index in 0..nodes {
        match *arena.node(NodeId::new(index)) {
            // A cell is a list of its own: a line break in a group that is the
            // whole cell would end the row.
            CompactNode::Array { cells, .. } => {
                for position in 0..arena.children(cells).len() {
                    let cell = arena.children(cells)[position];
                    let cell = match *arena.node(cell) {
                        CompactNode::AlignedCell { content, .. }
                        | CompactNode::SpannedCell { content, .. } => content,
                        _ => cell,
                    };
                    if let Some(content) = uncolored_content(arena, arena.node(cell)) {
                        *arena.node_mut_in_place(cell) = ordinary(content);
                    }
                }
            },
            // Under a script, the group of an operator is an ordinary atom.
            CompactNode::Subscript { base, .. }
            | CompactNode::Superscript { base, .. }
            | CompactNode::SubSup { base, .. } => {
                if let Some(content) = uncolored_content(arena, arena.node(base))
                    && matches!(
                        *arena.node(content),
                        CompactNode::Operator { .. }
                            | CompactNode::StructuredOperator { .. }
                            | CompactNode::MathAtom {
                                atom_type: MathAtomType::Op,
                                ..
                            }
                    )
                {
                    *arena.node_mut_in_place(base) = ordinary(content);
                }
            },
            _ => {},
        }
    }
    for index in 0..nodes {
        group(arena, NodeId::new(index));
    }
}

/// Give what uncolored nodes hold their typesetting attributes, which the
/// nodes lose with their place. The inner attributes win.
fn settle_attrs(arena: &mut AstArena, live: impl Fn(NodeId) -> bool) {
    // A color in a row in a color takes as many passes as they nest.
    while arena.has_attrs() {
        let mut held: Vec<(usize, NodeId)> = (0..arena.node_count() as u32)
            .map(NodeId::new)
            .filter(|&id| {
                live(id)
                    && arena.attrs(id).is_some()
                    && uncolored_content(arena, arena.node(id)).is_some()
            })
            .map(|id| {
                let mut layers = 0;
                let mut inner = id;
                while let Some(content) = uncolored_content(arena, arena.node(inner)) {
                    inner = content;
                    layers += 1;
                }
                (layers, id)
            })
            .collect();
        if held.is_empty() {
            return;
        }
        held.sort_by_key(|&(layers, _)| layers);
        for (_, id) in held {
            if let (Some(content), Some(attrs)) = (innermost(arena, id), arena.attrs(id).cloned()) {
                arena.remove_attrs(id, &attrs);
                arena.add_attrs_trusted(content, &attrs);
            }
        }
    }
}

/// The content under every uncolored node that starts at `id`.
fn innermost(arena: &AstArena, id: NodeId) -> Option<NodeId> {
    let mut content = uncolored_content(arena, arena.node(id))?;
    while let Some(inner) = uncolored_content(arena, arena.node(content)) {
        content = inner;
    }
    Some(content)
}

/// Make the node at `id`, if its color is not written, the group of its
/// content.
fn group(arena: &mut AstArena, id: NodeId) {
    let Some(mut content) = innermost(arena, id) else {
        return;
    };
    if let CompactNode::Row(span) = *arena.node(content) {
        let mut children = arena
            .children(span)
            .iter()
            .filter(|&&child| !super::is_empty_row(arena, child));
        if let (Some(&only), None) = (children.next(), children.next()) {
            content = innermost(arena, only).unwrap_or(only);
        }
    }
    match *arena.node(content) {
        // Alone, it would apply to what follows.
        CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_) | CompactNode::Newline => {
            *arena.node_mut_in_place(id) = ordinary(content);
        },
        _ => arena.replace_from(id, content),
    }
}

/// `expr` with an ordinary atom in the place of each node whose color is not
/// written, or `None` when it has none. One that is all of its list or
/// argument needs no atom.
pub(super) fn with_ordinary_atoms(expr: &CompactExpr) -> Option<CompactExpr> {
    if !expr
        .arena
        .nodes()
        .iter()
        .any(|node| matches!(node, CompactNode::Color { .. } | CompactNode::Boxed { .. }))
    {
        return None;
    }
    // The rewrite inspects entire subtrees and propagates attributes. Only
    // the roots' descendants are within the depth and expansion budgets.
    let mut live = vec![false; expr.arena.node_count()];
    let mut pending = expr.arena.children(expr.roots).to_vec();
    let mut dropped = false;
    while let Some(id) = pending.pop() {
        if std::mem::replace(&mut live[id.index()], true) {
            continue;
        }
        let node = expr.arena.node(id);
        dropped |= uncolored_content(&expr.arena, node).is_some();
        pending.extend(crate::ast::compact_children(&expr.arena, node));
    }
    if !dropped {
        return None;
    }
    let mut expr = expr.clone();
    let roots = expr.roots;
    let arena = &mut expr.arena;
    settle_attrs(arena, |id| live[id.index()]);
    let nodes = arena.node_count() as u32;
    let indices = || (0..nodes).filter(|&i| live[i as usize]);
    // Whether a node has neighbours its content could meet.
    let mut beside = vec![false; nodes as usize];
    let mut mark = |ids: &[NodeId], list: bool| {
        // A single node can stand for all of a list, a row of nodes cannot.
        let alone = list
            && matches!(*ids, [only] if innermost(arena, only)
                .is_none_or(|content| !matches!(*arena.node(content), CompactNode::Row(_))));
        if !alone {
            ids.iter().for_each(|id| beside[id.index()] = true);
        }
    };
    mark(arena.children(roots), true);
    for index in indices() {
        let node = arena.node(NodeId::new(index));
        // A script or limit that is a box around nothing is still one.
        let scripts = match *node {
            CompactNode::Subscript { sub, .. } => [sub, NodeId::NONE],
            CompactNode::Superscript { sup, .. } => [NodeId::NONE, sup],
            CompactNode::SubSup { sub, sup, .. } | CompactNode::Nary { sub, sup, .. } => [sub, sup],
            CompactNode::PreScripts {
                pre_sub, pre_sup, ..
            } => [pre_sub, pre_sup],
            CompactNode::Underscript { under, .. } => [under, NodeId::NONE],
            CompactNode::Overscript { over, .. } => [NodeId::NONE, over],
            CompactNode::UnderOver { under, over, .. } => [under, over],
            _ => [NodeId::NONE; 2],
        };
        for script in scripts {
            if !script.is_some() {
                continue;
            }
            let mut inner = script;
            while let CompactNode::Row(span) | CompactNode::Styled(_, span) = *arena.node(inner)
                && let Some(&first) = arena
                    .children(span)
                    .iter()
                    .find(|&&child| !super::is_empty_row(arena, child))
            {
                inner = first;
            }
            // (A color around nothing is no script.)
            let mut boxed = inner;
            while let CompactNode::Color { content, .. } = *arena.node(boxed)
                && uncolored_content(arena, arena.node(boxed)).is_some()
            {
                boxed = content;
            }
            if matches!(*arena.node(boxed), CompactNode::Boxed { .. })
                && let Some(content) = innermost(arena, inner)
                && crate::ast::normalize::is_effectively_empty_node(arena, content)
            {
                mark(&[inner], false);
            }
        }
        match *node {
            CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                mark(arena.children(span), true)
            },
            CompactNode::Fenced { content, .. } => mark(arena.children(content), true),
            // A script makes its base one atom; a cell is a list of its own.
            CompactNode::Subscript { base, .. }
            | CompactNode::Superscript { base, .. }
            | CompactNode::SubSup { base, .. }
            | CompactNode::PreScripts { base, .. }
            | CompactNode::Nary { body: base, .. } => mark(&[base], false),
            CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
                mark(&[content], false);
            },
            CompactNode::Array { cells, .. } => {
                mark(arena.children(cells), false);
            },
            _ => {},
        }
    }
    // All of a list: its content is the list.
    expr.roots = own_list(arena, roots);
    for index in indices() {
        let id = NodeId::new(index);
        match *arena.node(id) {
            CompactNode::Row(span) => {
                *arena.node_mut_in_place(id) = CompactNode::Row(own_list(arena, span))
            },
            CompactNode::Styled(style, span) => {
                *arena.node_mut_in_place(id) = CompactNode::Styled(style, own_list(arena, span));
            },
            CompactNode::Fenced {
                open,
                close,
                content,
            } => {
                *arena.node_mut_in_place(id) = CompactNode::Fenced {
                    open,
                    close,
                    content: own_list(arena, content),
                };
            },
            _ => {},
        }
    }
    for index in indices() {
        let id = NodeId::new(index);
        if !beside[id.index()] {
            group(arena, id);
        } else if let Some(content) = innermost(arena, id) {
            *arena.node_mut_in_place(id) = ordinary(content);
        }
    }
    // A class atom without its colors is read back as the reader reads its
    // spelling: settle each one so. (One the arena has no room for stays.)
    for index in indices().chain(nodes..arena.node_count() as u32) {
        let _ = crate::ast::normalize::settle_class_atom(arena, NodeId::new(index));
    }
    Some(expr)
}

/// The list inside the one uncolored node of `span`, if it holds no line
/// break (which would end the row of a table cell).
fn own_list(arena: &AstArena, span: NodeSpan) -> NodeSpan {
    if let [only] = *arena.children(span)
        && let Some(content) = innermost(arena, only)
        && let CompactNode::Row(list) = *arena.node(content)
        && !list.is_empty()
        && !arena
            .children(list)
            .iter()
            .any(|&id| matches!(*arena.node(id), CompactNode::Newline))
    {
        list
    } else {
        span
    }
}

fn ordinary(content: NodeId) -> CompactNode {
    CompactNode::MathAtom {
        atom_type: MathAtomType::Ord,
        content,
    }
}

/// Report the colors dropped from the expression (the arena may also hold
/// nodes that are not part of it).
pub(super) fn report_dropped(
    expr: &CompactExpr,
    report: &mut LossReport,
) -> crate::error::Result<()> {
    if !report.is_collecting() {
        return Ok(());
    }
    let arena = &expr.arena;
    let mut stack = arena.children(expr.roots).to_vec();
    while let Some(id) = stack.pop() {
        crate::error::request_checkpoint(1)?;
        let node = arena.node(id);
        if let CompactNode::Color { color, .. }
        | CompactNode::Boxed {
            bg_color: color, ..
        } = *node
            && uncolored_content(arena, node).is_some()
        {
            report.color(arena.str_val(color));
        }
        stack.extend(crate::ast::compact_children(arena, node));
    }
    Ok(())
}
