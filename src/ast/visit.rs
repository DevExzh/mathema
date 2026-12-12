//! Checked AST walkers. Each entry point validates before invoking any hooks.
//! Override the hooks to customize a visit. The walker handles recursion.

use super::arena::AstArena;
use super::compact::{CompactExpr, NodeId};
use super::{
    MAX_AST_DEPTH, MathExpr, MathNode, check_node_depth, validate_ast_depth,
    validate_compact_depth, validate_compact_node,
};

pub(crate) mod trusted;

/// Read a heap tree in document order.
pub trait Visitor {
    /// Validate and visit all roots.
    fn visit_expr(&mut self, expr: &MathExpr) -> crate::Result<()> {
        walk_expr(self, expr)
    }

    /// Validate and visit a subtree, including its root.
    fn visit_node(&mut self, node: &MathNode) -> crate::Result<()> {
        check_node_depth(node, 0, MAX_AST_DEPTH)?;
        trusted::Visitor::visit_node(&mut Read(self), node);
        Ok(())
    }

    /// Called before the children. Return false to skip them.
    fn enter_node(&mut self, _node: &MathNode) -> bool {
        true
    }

    /// Called after the children, including when they were skipped.
    fn leave_node(&mut self, _node: &MathNode) {}

    /// Called once per fence separator, in place of a node.
    fn visit_fenced_separator(&mut self, _separator: &str) {}
}

struct Read<'a, V: ?Sized>(&'a mut V);
impl<V: Visitor + ?Sized> trusted::Visitor for Read<'_, V> {
    fn visit_node(&mut self, node: &MathNode) {
        if self.0.enter_node(node) {
            trusted::walk_node(self, node);
        }
        self.0.leave_node(node);
    }

    fn visit_fenced_separator(&mut self, separator: &str) {
        self.0.visit_fenced_separator(separator);
    }
}

/// Validate and walk the roots of a heap expression.
pub fn walk_expr<V: Visitor + ?Sized>(v: &mut V, expr: &MathExpr) -> crate::Result<()> {
    validate_ast_depth(expr)?;
    trusted::walk_expr(&mut Read(v), expr);
    Ok(())
}

/// Validate a heap subtree and walk its children.
pub fn walk_node<V: Visitor + ?Sized>(v: &mut V, node: &MathNode) -> crate::Result<()> {
    check_node_depth(node, 0, MAX_AST_DEPTH)?;
    trusted::walk_node(&mut Read(v), node);
    Ok(())
}

/// Edit a heap tree in postorder. Newly inserted children are not visited.
pub trait MutVisitor {
    /// Validate and edit all roots.
    fn visit_expr_mut(&mut self, expr: &mut MathExpr) -> crate::Result<()> {
        walk_expr_mut(self, expr)
    }

    /// Validate and edit a subtree, including its root.
    fn visit_node_mut(&mut self, node: &mut MathNode) -> crate::Result<()> {
        check_node_depth(node, 0, MAX_AST_DEPTH)?;
        trusted::MutVisitor::visit_node_mut(&mut Edit(self), node);
        Ok(())
    }

    /// Called after editing the children.
    fn edit_node(&mut self, _node: &mut MathNode) {}

    /// Called once per fence separator, in place of a node.
    fn visit_fenced_separator_mut(&mut self, _separator: &mut String) {}
}

struct Edit<'a, V: ?Sized>(&'a mut V);
impl<V: MutVisitor + ?Sized> trusted::MutVisitor for Edit<'_, V> {
    fn visit_node_mut(&mut self, node: &mut MathNode) {
        trusted::walk_node_mut(self, node);
        self.0.edit_node(node);
    }

    fn visit_fenced_separator_mut(&mut self, separator: &mut String) {
        self.0.visit_fenced_separator_mut(separator);
    }
}

/// Validate and edit the roots of a heap expression.
pub fn walk_expr_mut<V: MutVisitor + ?Sized>(v: &mut V, expr: &mut MathExpr) -> crate::Result<()> {
    validate_ast_depth(expr)?;
    trusted::MutVisitor::visit_expr_mut(&mut Edit(v), expr);
    Ok(())
}

/// Validate a heap subtree and edit its children.
pub fn walk_node_mut<V: MutVisitor + ?Sized>(v: &mut V, node: &mut MathNode) -> crate::Result<()> {
    check_node_depth(node, 0, MAX_AST_DEPTH)?;
    trusted::walk_node_mut(&mut Edit(v), node);
    Ok(())
}

/// Read a compact graph in document order, once per expanded occurrence.
pub trait CompactVisitor {
    /// Validate and visit all roots.
    fn visit_expr(&mut self, expr: &CompactExpr) -> crate::Result<()> {
        walk_compact_expr(self, expr)
    }

    /// Validate and visit a subtree, including its root.
    fn visit_node(&mut self, arena: &AstArena, id: NodeId) -> crate::Result<()> {
        validate_compact_node(arena, id)?;
        trusted::CompactVisitor::visit_node(&mut Read(self), arena, id);
        Ok(())
    }

    /// Called before the children. Return false to skip them.
    fn enter_node(&mut self, _arena: &AstArena, _id: NodeId) -> bool {
        true
    }

    /// Called after the children, including when they were skipped.
    fn leave_node(&mut self, _arena: &AstArena, _id: NodeId) {}

    /// Called once per fence separator, in place of a node.
    fn visit_fenced_separator(&mut self, _arena: &AstArena, _id: NodeId) {}
}

impl<V: CompactVisitor + ?Sized> trusted::CompactVisitor for Read<'_, V> {
    fn visit_node(&mut self, arena: &AstArena, id: NodeId) {
        if self.0.enter_node(arena, id) {
            trusted::walk_compact_node(self, arena, id);
        }
        self.0.leave_node(arena, id);
    }

    fn visit_fenced_separator(&mut self, arena: &AstArena, id: NodeId) {
        self.0.visit_fenced_separator(arena, id);
    }
}

/// Validate and walk the roots of a compact expression.
pub fn walk_compact_expr<V: CompactVisitor + ?Sized>(
    v: &mut V,
    expr: &CompactExpr,
) -> crate::Result<()> {
    validate_compact_depth(&expr.arena, expr.roots)?;
    trusted::walk_compact_expr(&mut Read(v), expr);
    Ok(())
}

/// Validate a compact subtree and walk its children.
pub fn walk_compact_node<V: CompactVisitor + ?Sized>(
    v: &mut V,
    arena: &AstArena,
    id: NodeId,
) -> crate::Result<()> {
    validate_compact_node(arena, id)?;
    trusted::walk_compact_node(&mut Read(v), arena, id);
    Ok(())
}

/// Edit a compact subtree in postorder, once per expanded occurrence.
/// The checked walk snapshots the visit order before any edit. Changing an
/// edge cannot redirect traversal. Edits remain visible if final validation fails.
pub trait CompactMutVisitor {
    /// Validate and edit a subtree, including its root.
    fn visit_node_mut(&mut self, arena: &mut AstArena, id: NodeId) -> crate::Result<()> {
        edit_compact(self, arena, id, true)
    }

    /// Called after editing the children.
    fn edit_node(&mut self, _arena: &mut AstArena, _id: NodeId) {}

    /// Called once per fence separator, in place of a node.
    fn visit_fenced_separator_mut(&mut self, _arena: &mut AstArena, _id: NodeId) {}
}

/// Validate a compact subtree and edit its children.
pub fn walk_compact_node_mut<V: CompactMutVisitor + ?Sized>(
    v: &mut V,
    arena: &mut AstArena,
    id: NodeId,
) -> crate::Result<()> {
    edit_compact(v, arena, id, false)
}

fn edit_compact<V: CompactMutVisitor + ?Sized>(
    v: &mut V,
    arena: &mut AstArena,
    id: NodeId,
    include_root: bool,
) -> crate::Result<()> {
    struct Order(Vec<(NodeId, bool)>);
    impl trusted::CompactVisitor for Order {
        fn visit_node(&mut self, arena: &AstArena, id: NodeId) {
            trusted::walk_compact_node(self, arena, id);
            self.0.push((id, false));
        }

        fn visit_fenced_separator(&mut self, _: &AstArena, id: NodeId) {
            self.0.push((id, true));
        }
    }
    validate_compact_node(arena, id)?;
    let mut order = Order(Vec::new());
    trusted::walk_compact_node(&mut order, arena, id);
    if include_root {
        order.0.push((id, false));
    }
    for (node, separator) in order.0 {
        super::check_compact_id(arena, node, true)?;
        if separator {
            v.visit_fenced_separator_mut(arena, node);
        } else {
            v.edit_node(arena, node);
        }
    }
    validate_compact_node(arena, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CompactNode;
    use crate::ast::*;

    struct NodeCounter {
        count: usize,
    }

    impl Visitor for NodeCounter {
        fn enter_node(&mut self, _node: &MathNode) -> bool {
            self.count += 1;
            true
        }
    }

    #[test]
    fn count_nodes_simple() {
        let expr = MathExpr::inline(vec![
            MathNode::Number("1".into()),
            MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
            MathNode::Number("2".into()),
        ]);
        let mut counter = NodeCounter { count: 0 };
        counter.visit_expr(&expr).unwrap();
        assert_eq!(counter.count, 3);
    }

    #[test]
    fn count_nodes_nested() {
        let expr = MathExpr::inline(vec![MathNode::Fraction {
            kind: FractionKind::Normal,
            num: Box::new(MathNode::Identifier("a".into())),
            den: Box::new(MathNode::Row(vec![
                MathNode::Identifier("b".into()),
                MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
                MathNode::Identifier("c".into()),
            ])),
            thickness: None,
        }]);
        let mut counter = NodeCounter { count: 0 };
        counter.visit_expr(&expr).unwrap();
        // fraction(1) + a(1) + row(1) + b(1) + +(1) + c(1) = 6
        assert_eq!(counter.count, 6);
    }

    #[test]
    fn mut_visitor_transforms() {
        struct DoubleNumbers;
        impl MutVisitor for DoubleNumbers {
            fn edit_node(&mut self, node: &mut MathNode) {
                if let MathNode::Number(s) = node
                    && let Ok(n) = s.parse::<i64>()
                {
                    *s = (n * 2).to_string();
                }
            }
        }

        let mut expr = MathExpr::inline(vec![
            MathNode::Number("3".into()),
            MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
            MathNode::Number("5".into()),
        ]);
        DoubleNumbers.visit_expr_mut(&mut expr).unwrap();
        assert_eq!(expr.nodes[0], MathNode::Number("6".into()));
        assert_eq!(expr.nodes[2], MathNode::Number("10".into()));
    }

    #[test]
    fn heap_visitors_expose_fenced_separators_once() {
        struct FenceVisitor {
            nodes: usize,
            separators: Vec<String>,
        }

        impl Visitor for FenceVisitor {
            fn enter_node(&mut self, _node: &MathNode) -> bool {
                self.nodes += 1;
                true
            }

            fn visit_fenced_separator(&mut self, separator: &str) {
                self.separators.push(separator.to_owned());
            }
        }

        let expr = MathExpr::inline(vec![MathNode::Fenced {
            open: "(".into(),
            close: ")".into(),
            content: vec![
                FencedItem::Element(MathNode::Identifier("a".into())),
                FencedItem::Middle("|".into()),
                FencedItem::Element(MathNode::Identifier("b".into())),
            ],
        }]);
        let mut visitor = FenceVisitor {
            nodes: 0,
            separators: Vec::new(),
        };
        visitor.visit_expr(&expr).unwrap();
        assert_eq!(visitor.nodes, 3);
        assert_eq!(visitor.separators, ["|"]);

        struct FenceEditor;
        impl MutVisitor for FenceEditor {
            fn visit_fenced_separator_mut(&mut self, separator: &mut String) {
                *separator = ":".into();
            }
        }
        let mut edited = expr;
        FenceEditor.visit_expr_mut(&mut edited).unwrap();
        let MathNode::Fenced { content, .. } = &edited.nodes[0] else {
            panic!("expected a fence");
        };
        assert!(matches!(&content[1], FencedItem::Middle(separator) if separator == ":"));
    }

    // ── Compact visitor tests ──────────────────────────────────────────

    struct CompactNodeCounter {
        count: usize,
    }

    impl CompactVisitor for CompactNodeCounter {
        fn enter_node(&mut self, _arena: &AstArena, _id: NodeId) -> bool {
            self.count += 1;
            true
        }
    }

    #[test]
    fn compact_count_nodes_simple() {
        let expr = MathExpr::inline(vec![
            MathNode::Number("1".into()),
            MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
            MathNode::Number("2".into()),
        ]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let mut counter = CompactNodeCounter { count: 0 };
        counter.visit_expr(&compact).unwrap();
        assert_eq!(counter.count, 3);
    }

    #[test]
    fn compact_count_nodes_nested() {
        let expr = MathExpr::inline(vec![MathNode::Fraction {
            kind: FractionKind::Normal,
            num: Box::new(MathNode::Identifier("a".into())),
            den: Box::new(MathNode::Row(vec![
                MathNode::Identifier("b".into()),
                MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
                MathNode::Identifier("c".into()),
            ])),
            thickness: None,
        }]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let mut counter = CompactNodeCounter { count: 0 };
        counter.visit_expr(&compact).unwrap();
        // fraction(1) + a(1) + row(1) + b(1) + +(1) + c(1) = 6
        assert_eq!(counter.count, 6);
    }

    #[test]
    fn compact_mut_visitor_transforms() {
        struct DoubleCompactNumbers;
        impl CompactMutVisitor for DoubleCompactNumbers {
            fn edit_node(&mut self, arena: &mut AstArena, id: NodeId) {
                if let CompactNode::Number(sid) = *arena.node(id) {
                    let s = arena.str_val(sid).to_owned();
                    if let Ok(n) = s.parse::<i64>() {
                        let doubled = (n * 2).to_string();
                        let new_sid = arena.push_str(&doubled);
                        *arena.node_mut_in_place(id) = CompactNode::Number(new_sid);
                    }
                }
            }
        }

        let expr = MathExpr::inline(vec![
            MathNode::Number("3".into()),
            MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
            MathNode::Number("5".into()),
        ]);
        let mut compact = CompactExpr::from_math_expr(&expr).unwrap();
        let root_ids: smallvec::SmallVec<[NodeId; 8]> =
            compact.arena.children(compact.roots).into();
        for &id in &root_ids {
            DoubleCompactNumbers
                .visit_node_mut(&mut compact.arena, id)
                .unwrap();
        }
        let restored = compact.to_math_expr().unwrap();
        assert_eq!(restored.nodes[0], MathNode::Number("6".into()));
        assert_eq!(restored.nodes[2], MathNode::Number("10".into()));
    }

    #[test]
    fn compact_visitors_expose_fenced_separators_once() {
        struct FenceVisitor {
            nodes: usize,
            separators: Vec<String>,
        }

        impl CompactVisitor for FenceVisitor {
            fn enter_node(&mut self, _arena: &AstArena, _id: NodeId) -> bool {
                self.nodes += 1;
                true
            }

            fn visit_fenced_separator(&mut self, arena: &AstArena, id: NodeId) {
                let CompactNode::Middle(separator) = *arena.node(id) else {
                    panic!("expected a compact separator");
                };
                self.separators.push(arena.str_val(separator).to_owned());
            }
        }

        let expr = MathExpr::inline(vec![MathNode::Fenced {
            open: "(".into(),
            close: ")".into(),
            content: vec![
                FencedItem::Element(MathNode::Identifier("a".into())),
                FencedItem::Middle("|".into()),
                FencedItem::Element(MathNode::Identifier("b".into())),
            ],
        }]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let mut visitor = FenceVisitor {
            nodes: 0,
            separators: Vec::new(),
        };
        visitor.visit_expr(&compact).unwrap();
        assert_eq!(visitor.nodes, 3);
        assert_eq!(visitor.separators, ["|"]);

        struct FenceEditor;
        impl CompactMutVisitor for FenceEditor {
            fn visit_fenced_separator_mut(&mut self, arena: &mut AstArena, id: NodeId) {
                let separator = arena.push_str(":");
                *arena
                    .try_node_mut_in_place(id)
                    .expect("separator belongs to arena") = CompactNode::Middle(separator);
            }
        }
        let mut edited = compact;
        let roots: smallvec::SmallVec<[NodeId; 8]> = edited.arena.children(edited.roots).into();
        for id in roots {
            FenceEditor.visit_node_mut(&mut edited.arena, id).unwrap();
        }
        let restored = edited.to_math_expr().unwrap();
        let MathNode::Fenced { content, .. } = &restored.nodes[0] else {
            panic!("expected a fence");
        };
        assert!(matches!(&content[1], FencedItem::Middle(separator) if separator == ":"));
    }
}
