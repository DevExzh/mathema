//! Internal dispatch for validated trees, reader construction and draining owned children.
use crate::ast::arena::AstArena;
use crate::ast::compact::{CompactExpr, CompactNode, NodeId};
use crate::ast::*;

/// Immutable visitor for AST traversal.
///
/// Default implementations recurse into child nodes. Override specific
/// methods to inspect nodes of interest.
pub trait Visitor {
    /// Visit an expression; by default walks its child nodes.
    fn visit_expr(&mut self, expr: &MathExpr) {
        walk_expr(self, expr);
    }

    /// Visit a single node; by default walks its children.
    fn visit_node(&mut self, node: &MathNode) {
        walk_node(self, node);
    }

    /// Visit a `\\middle` separator in a fenced node.
    ///
    /// Separators are metadata of the fence rather than mathematical child
    /// nodes, so the default walker does not send them to [`visit_node`](Self::visit_node).
    /// Override this hook when a traversal needs to inspect them.
    fn visit_fenced_separator(&mut self, _separator: &str) {}
}

/// Walk the children of a `MathExpr`.
pub fn walk_expr<V: Visitor + ?Sized>(v: &mut V, expr: &MathExpr) {
    for node in &expr.nodes {
        v.visit_node(node);
    }
}

/// Walk the children of a `MathNode`.
pub fn walk_node<V: Visitor + ?Sized>(v: &mut V, node: &MathNode) {
    match node {
        MathNode::Number(_)
        | MathNode::Identifier(_)
        | MathNode::Operator(_)
        | MathNode::Symbol(_, _)
        | MathNode::Text(_, _)
        | MathNode::Space(_)
        | MathNode::ExplicitSpace { .. }
        | MathNode::Rule { .. }
        | MathNode::StyleSwitch(_)
        | MathNode::SizeSwitch(_)
        | MathNode::LineBreak => {},

        MathNode::Attributed { content, .. } => v.visit_node(content),
        MathNode::Row(children) => {
            for child in children {
                v.visit_node(child);
            }
        },
        MathNode::UndefinedCommand { arguments, .. } => {
            for child in arguments.iter().flatten() {
                v.visit_node(child);
            }
        },
        MathNode::Fenced { content, .. } => {
            for item in content {
                match item {
                    FencedItem::Element(node) => v.visit_node(node),
                    FencedItem::Middle(separator) => v.visit_fenced_separator(separator),
                }
            }
        },

        MathNode::Subscript { base, sub } => {
            v.visit_node(base);
            v.visit_node(sub);
        },
        MathNode::Superscript { base, sup } => {
            v.visit_node(base);
            v.visit_node(sup);
        },
        MathNode::SubSup { base, sub, sup } => {
            v.visit_node(base);
            v.visit_node(sub);
            v.visit_node(sup);
        },
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            v.visit_node(base);
            if let Some(s) = pre_sub {
                v.visit_node(s);
            }
            if let Some(s) = pre_sup {
                v.visit_node(s);
            }
        },

        MathNode::Overscript { base, over, .. } => {
            v.visit_node(base);
            v.visit_node(over);
        },
        MathNode::Underscript { base, under, .. } => {
            v.visit_node(base);
            v.visit_node(under);
        },
        MathNode::UnderOver {
            base, under, over, ..
        } => {
            v.visit_node(base);
            v.visit_node(under);
            v.visit_node(over);
        },

        MathNode::Fraction { num, den, .. } => {
            v.visit_node(num);
            v.visit_node(den);
        },
        MathNode::Sqrt(inner) => {
            v.visit_node(inner);
        },
        MathNode::Root { index, radicand } => {
            v.visit_node(index);
            v.visit_node(radicand);
        },

        MathNode::Nary { sub, sup, body, .. } => {
            if let Some(s) = sub {
                v.visit_node(s);
            }
            if let Some(s) = sup {
                v.visit_node(s);
            }
            v.visit_node(body);
        },

        MathNode::Accent { base, .. } => {
            v.visit_node(base);
        },

        MathNode::Array { rows, .. }
        | MathNode::Matrix { rows, .. }
        | MathNode::NativeArray { rows, .. } => {
            for row in rows {
                for cell in row {
                    for node in cell {
                        v.visit_node(node);
                    }
                }
            }
        },
        MathNode::AlignedCell { content, .. } | MathNode::SpannedCell { content, .. } => {
            v.visit_node(content)
        },

        MathNode::Phantom(inner, _)
        | MathNode::Boxed { content: inner, .. }
        | MathNode::Actuarial { content: inner, .. } => {
            v.visit_node(inner);
        },
        MathNode::Reflect { content: inner, .. } => v.visit_node(inner),
        MathNode::Cancel { content, .. } => {
            v.visit_node(content);
        },
        MathNode::Scaled { content, .. } | MathNode::RaiseBox { content, .. } => {
            v.visit_node(content);
        },
        MathNode::Styled(_, children) => {
            for child in children {
                v.visit_node(child);
            }
        },
        MathNode::Color { content, .. } => v.visit_node(content),
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            v.visit_node(display);
            v.visit_node(text);
            v.visit_node(script);
            v.visit_node(script_script);
        },
        MathNode::MathAtom { content, .. } => {
            v.visit_node(content);
        },
        MathNode::StructuredOperator { content, .. } => {
            v.visit_node(content);
        },
    }
}

/// Mutable visitor for AST transformation.
///
/// Each method receives a mutable reference and can modify nodes in place.
pub trait MutVisitor {
    /// Visit an expression mutably; by default walks its child nodes.
    fn visit_expr_mut(&mut self, expr: &mut MathExpr) {
        walk_expr_mut(self, expr);
    }

    /// Visit a single node mutably; by default walks its children.
    fn visit_node_mut(&mut self, node: &mut MathNode) {
        walk_node_mut(self, node);
    }

    /// Visit a `\\middle` separator in a fenced node mutably.
    ///
    /// The default walker keeps separators out of [`visit_node_mut`](Self::visit_node_mut)
    /// and calls this hook exactly once for each separator.
    fn visit_fenced_separator_mut(&mut self, _separator: &mut String) {}
}

/// Walk and mutably visit children of a `MathExpr`.
pub fn walk_expr_mut<V: MutVisitor + ?Sized>(v: &mut V, expr: &mut MathExpr) {
    for node in &mut expr.nodes {
        v.visit_node_mut(node);
    }
}

/// Walk and mutably visit children of a `MathNode`.
pub fn walk_node_mut<V: MutVisitor + ?Sized>(v: &mut V, node: &mut MathNode) {
    match node {
        MathNode::Number(_)
        | MathNode::Identifier(_)
        | MathNode::Operator(_)
        | MathNode::Symbol(_, _)
        | MathNode::Text(_, _)
        | MathNode::Space(_)
        | MathNode::ExplicitSpace { .. }
        | MathNode::Rule { .. }
        | MathNode::StyleSwitch(_)
        | MathNode::SizeSwitch(_)
        | MathNode::LineBreak => {},

        MathNode::Attributed { content, .. } => v.visit_node_mut(content),
        MathNode::Row(children) => {
            for child in children {
                v.visit_node_mut(child);
            }
        },
        MathNode::UndefinedCommand { arguments, .. } => {
            for child in arguments.iter_mut().flatten() {
                v.visit_node_mut(child);
            }
        },
        MathNode::Fenced { content, .. } => {
            for item in content {
                match item {
                    FencedItem::Element(node) => v.visit_node_mut(node),
                    FencedItem::Middle(separator) => v.visit_fenced_separator_mut(separator),
                }
            }
        },

        MathNode::Subscript { base, sub } => {
            v.visit_node_mut(base);
            v.visit_node_mut(sub);
        },
        MathNode::Superscript { base, sup } => {
            v.visit_node_mut(base);
            v.visit_node_mut(sup);
        },
        MathNode::SubSup { base, sub, sup } => {
            v.visit_node_mut(base);
            v.visit_node_mut(sub);
            v.visit_node_mut(sup);
        },
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            v.visit_node_mut(base);
            if let Some(s) = pre_sub {
                v.visit_node_mut(s);
            }
            if let Some(s) = pre_sup {
                v.visit_node_mut(s);
            }
        },

        MathNode::Overscript { base, over, .. } => {
            v.visit_node_mut(base);
            v.visit_node_mut(over);
        },
        MathNode::Underscript { base, under, .. } => {
            v.visit_node_mut(base);
            v.visit_node_mut(under);
        },
        MathNode::UnderOver {
            base, under, over, ..
        } => {
            v.visit_node_mut(base);
            v.visit_node_mut(under);
            v.visit_node_mut(over);
        },

        MathNode::Fraction { num, den, .. } => {
            v.visit_node_mut(num);
            v.visit_node_mut(den);
        },
        MathNode::Sqrt(inner) => {
            v.visit_node_mut(inner);
        },
        MathNode::Root { index, radicand } => {
            v.visit_node_mut(index);
            v.visit_node_mut(radicand);
        },

        MathNode::Nary { sub, sup, body, .. } => {
            if let Some(s) = sub {
                v.visit_node_mut(s);
            }
            if let Some(s) = sup {
                v.visit_node_mut(s);
            }
            v.visit_node_mut(body);
        },

        MathNode::Accent { base, .. } => {
            v.visit_node_mut(base);
        },

        MathNode::Array { rows, .. }
        | MathNode::Matrix { rows, .. }
        | MathNode::NativeArray { rows, .. } => {
            for row in rows {
                for cell in row {
                    for node in cell {
                        v.visit_node_mut(node);
                    }
                }
            }
        },
        MathNode::AlignedCell { content, .. } | MathNode::SpannedCell { content, .. } => {
            v.visit_node_mut(content)
        },

        MathNode::Phantom(inner, _)
        | MathNode::Boxed { content: inner, .. }
        | MathNode::Actuarial { content: inner, .. } => {
            v.visit_node_mut(inner);
        },
        MathNode::Reflect { content: inner, .. } => v.visit_node_mut(inner),
        MathNode::Cancel { content, .. } => {
            v.visit_node_mut(content);
        },
        MathNode::Scaled { content, .. } | MathNode::RaiseBox { content, .. } => {
            v.visit_node_mut(content);
        },
        MathNode::Styled(_, children) => {
            for child in children {
                v.visit_node_mut(child);
            }
        },
        MathNode::Color { content, .. } => v.visit_node_mut(content),
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            v.visit_node_mut(display);
            v.visit_node_mut(text);
            v.visit_node_mut(script);
            v.visit_node_mut(script_script);
        },
        MathNode::MathAtom { content, .. } => {
            v.visit_node_mut(content);
        },
        MathNode::StructuredOperator { content, .. } => {
            v.visit_node_mut(content);
        },
    }
}

// ── Compact AST visitors ───────────────────────────────────────────────

/// Immutable visitor for compact arena-based AST traversal.
pub trait CompactVisitor {
    /// Visit a compact expression; by default walks its root nodes.
    fn visit_expr(&mut self, expr: &CompactExpr) {
        walk_compact_expr(self, expr);
    }

    /// Visit a compact node by id; by default walks its children in the arena.
    fn visit_node(&mut self, arena: &AstArena, id: NodeId) {
        walk_compact_node(self, arena, id);
    }

    /// Visit a compact `\\middle` separator in a fenced node.
    ///
    /// The separator is passed as its arena node id so callers can inspect its
    /// interned text with [`AstArena::node`](AstArena::node) and
    /// [`AstArena::str_val`](AstArena::str_val). It is not sent to
    /// [`visit_node`](Self::visit_node), and the default walker calls this hook
    /// exactly once for each separator.
    fn visit_fenced_separator(&mut self, _arena: &AstArena, _id: NodeId) {}
}

/// Walk the root nodes of a `CompactExpr`.
pub fn walk_compact_expr<V: CompactVisitor + ?Sized>(v: &mut V, expr: &CompactExpr) {
    for &id in expr.arena.children(expr.roots) {
        v.visit_node(&expr.arena, id);
    }
}

/// Walk the children of a compact node identified by `id` within `arena`.
pub fn walk_compact_node<V: CompactVisitor + ?Sized>(v: &mut V, arena: &AstArena, id: NodeId) {
    match *arena.node(id) {
        CompactNode::Number(_)
        | CompactNode::Identifier(_)
        | CompactNode::Operator { .. }
        | CompactNode::Symbol(_, _)
        | CompactNode::Text(_, _)
        | CompactNode::Space(_)
        | CompactNode::Newline
        | CompactNode::Middle(_)
        | CompactNode::ColAlign(_)
        | CompactNode::Rule { .. }
        | CompactNode::StyleSwitch(_)
        | CompactNode::SizeScale(_) => {},

        CompactNode::Row(span)
        | CompactNode::Styled(_, span)
        | CompactNode::UndefinedCommand {
            arguments: span, ..
        } => {
            for &child in arena.children(span) {
                v.visit_node(arena, child);
            }
        },
        CompactNode::Fenced { content, .. } => {
            for &child in arena.children(content) {
                if matches!(*arena.node(child), CompactNode::Middle(_)) {
                    v.visit_fenced_separator(arena, child);
                } else {
                    v.visit_node(arena, child);
                }
            }
        },

        CompactNode::Subscript { base, sub } => {
            v.visit_node(arena, base);
            v.visit_node(arena, sub);
        },
        CompactNode::Superscript { base, sup } => {
            v.visit_node(arena, base);
            v.visit_node(arena, sup);
        },
        CompactNode::SubSup { base, sub, sup } => {
            v.visit_node(arena, base);
            v.visit_node(arena, sub);
            v.visit_node(arena, sup);
        },
        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            v.visit_node(arena, base);
            if pre_sub.is_some() {
                v.visit_node(arena, pre_sub);
            }
            if pre_sup.is_some() {
                v.visit_node(arena, pre_sup);
            }
        },

        CompactNode::Overscript { base, over, .. } => {
            v.visit_node(arena, base);
            v.visit_node(arena, over);
        },
        CompactNode::Underscript { base, under, .. } => {
            v.visit_node(arena, base);
            v.visit_node(arena, under);
        },
        CompactNode::UnderOver {
            base, under, over, ..
        } => {
            v.visit_node(arena, base);
            v.visit_node(arena, under);
            v.visit_node(arena, over);
        },

        CompactNode::Fraction { num, den, .. } => {
            v.visit_node(arena, num);
            v.visit_node(arena, den);
        },
        CompactNode::Sqrt(inner) => {
            v.visit_node(arena, inner);
        },
        CompactNode::Root { index, radicand } => {
            v.visit_node(arena, index);
            v.visit_node(arena, radicand);
        },

        CompactNode::Nary { sub, sup, body, .. } => {
            if sub.is_some() {
                v.visit_node(arena, sub);
            }
            if sup.is_some() {
                v.visit_node(arena, sup);
            }
            v.visit_node(arena, body);
        },

        CompactNode::Accent { base, .. } => {
            v.visit_node(arena, base);
        },

        CompactNode::Array { cells, .. } => {
            for &cell_id in arena.children(cells) {
                v.visit_node(arena, cell_id);
            }
        },
        CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
            v.visit_node(arena, content)
        },

        CompactNode::Phantom(inner, _)
        | CompactNode::Boxed { content: inner, .. }
        | CompactNode::Actuarial { content: inner, .. } => {
            v.visit_node(arena, inner);
        },
        CompactNode::Reflect { content: inner, .. } => v.visit_node(arena, inner),
        CompactNode::Cancel { content, .. }
        | CompactNode::Scaled { content, .. }
        | CompactNode::RaiseBox { content, .. } => {
            v.visit_node(arena, content);
        },
        CompactNode::Color { content, .. } => {
            v.visit_node(arena, content);
        },
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            v.visit_node(arena, display);
            v.visit_node(arena, text);
            v.visit_node(arena, script);
            v.visit_node(arena, script_script);
        },
        CompactNode::MathAtom { content, .. } => {
            v.visit_node(arena, content);
        },
        CompactNode::StructuredOperator { content, .. } => {
            v.visit_node(arena, content);
        },
    }
}
