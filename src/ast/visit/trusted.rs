//! Walkers for trees whose depth and handles a reader or an internal pass
//! has already checked. They take no [`Walk`](super::Walk) and return
//! nothing; each delegates to the checked walker of [`super`] through an
//! adapter, so both visit the same children in the same order.
use crate::ast::arena::AstArena;
use crate::ast::compact::{CompactExpr, NodeId};
use crate::ast::{MathExpr, MathNode};

use super::Walk;

/// [`super::Visitor`] for a checked tree.
pub trait Visitor {
    /// Visit an expression; by default walks its child nodes.
    fn visit_expr(&mut self, expr: &MathExpr) {
        walk_expr(self, expr);
    }

    /// Visit a single node; by default walks its children.
    fn visit_node(&mut self, node: &MathNode) {
        walk_node(self, node);
    }

    /// Visit a `\middle` separator in a fenced node.
    fn visit_fenced_separator(&mut self, _separator: &str) {}
}

/// Walk the children of a `MathExpr`.
pub fn walk_expr<V: Visitor + ?Sized>(v: &mut V, expr: &MathExpr) {
    for node in &expr.nodes {
        v.visit_node(node);
    }
}

/// Walk the children of a `MathNode`.
#[inline]
pub fn walk_node<V: Visitor + ?Sized>(v: &mut V, node: &MathNode) {
    super::walk_node(&mut Adapter(v), node, Walk::TRUSTED);
}

/// [`super::MutVisitor`] for a checked tree.
pub trait MutVisitor {
    /// Visit a single node mutably; by default walks its children.
    fn visit_node_mut(&mut self, node: &mut MathNode) {
        walk_node_mut(self, node);
    }

    /// Visit a `\middle` separator in a fenced node mutably.
    fn visit_fenced_separator_mut(&mut self, _separator: &mut String) {}
}

/// Walk and mutably visit children of a `MathNode`.
#[inline]
pub fn walk_node_mut<V: MutVisitor + ?Sized>(v: &mut V, node: &mut MathNode) {
    super::walk_node_mut(&mut Adapter(v), node, Walk::TRUSTED);
}

/// [`super::CompactVisitor`] for a checked arena.
pub trait CompactVisitor {
    /// Visit a compact expression; by default walks its root nodes.
    fn visit_expr(&mut self, expr: &CompactExpr) {
        walk_compact_expr(self, expr);
    }

    /// Visit a compact node by id; by default walks its children in the arena.
    fn visit_node(&mut self, arena: &AstArena, id: NodeId) {
        walk_compact_node(self, arena, id);
    }

    /// Visit a compact `\middle` separator in a fenced node.
    fn visit_fenced_separator(&mut self, _arena: &AstArena, _id: NodeId) {}
}

/// Walk the root nodes of a `CompactExpr`.
pub fn walk_compact_expr<V: CompactVisitor + ?Sized>(v: &mut V, expr: &CompactExpr) {
    for &id in expr.arena.children(expr.roots) {
        v.visit_node(&expr.arena, id);
    }
}

/// Walk the children of a compact node identified by `id` within `arena`.
#[inline]
pub fn walk_compact_node<V: CompactVisitor + ?Sized>(v: &mut V, arena: &AstArena, id: NodeId) {
    super::walk_compact_node(&mut Adapter(v), arena, id, Walk::TRUSTED);
}

/// Each level of a trusted walk restarts the checked walker, which therefore
/// never runs out of [`Walk::TRUSTED`] levels.
struct Adapter<'a, V: ?Sized>(&'a mut V);

impl<V: Visitor + ?Sized> super::Visitor for Adapter<'_, V> {
    #[inline]
    fn visit_node(&mut self, node: &MathNode, _: Walk<'_>) {
        self.0.visit_node(node);
    }

    fn visit_fenced_separator(&mut self, separator: &str) {
        self.0.visit_fenced_separator(separator);
    }
}

impl<V: MutVisitor + ?Sized> super::MutVisitor for Adapter<'_, V> {
    #[inline]
    fn visit_node_mut(&mut self, node: &mut MathNode, _: Walk<'_>) {
        self.0.visit_node_mut(node);
    }

    fn visit_fenced_separator_mut(&mut self, separator: &mut String) {
        self.0.visit_fenced_separator_mut(separator);
    }
}

impl<V: CompactVisitor + ?Sized> super::CompactVisitor for Adapter<'_, V> {
    #[inline]
    fn visit_node(&mut self, arena: &AstArena, id: NodeId, _: Walk<'_>) {
        self.0.visit_node(arena, id);
    }

    fn visit_fenced_separator(&mut self, arena: &AstArena, id: NodeId) {
        self.0.visit_fenced_separator(arena, id);
    }
}
