//! Walkers over the heap and compact trees.
//!
//! Each trait has a `visit_*` hook per node, whose default walks the node's
//! children with the matching `walk_*` function, which calls the hook again
//! for each child. Override a hook to inspect or edit nodes, and call the
//! `walk_*` function from the override to go on below the node:
//!
//! ```
//! use mathema::ast::visit::{self, Visitor, Walk};
//! use mathema::ast::MathNode;
//!
//! struct Count(usize);
//! impl Visitor for Count {
//!     fn visit_node(&mut self, node: &MathNode, walk: Walk) {
//!         self.0 += 1;
//!         visit::walk_node(self, node, walk);
//!     }
//! }
//!
//! let expr = mathema::from_latex(r"\frac{a+b}{c}").unwrap().expr();
//! let mut count = Count(0);
//! count.visit_expr(&expr).unwrap();
//! assert_eq!(count.0, 6);
//! ```
//!
//! A walk starts at a checked entry point: `visit_expr`, `visit_root` and
//! their `_mut` forms (and `walk_expr`, `walk_compact_expr` and
//! `walk_compact_expr_mut`). It validates the tree once, as
//! [`validate_ast_depth`](crate::ast::validate_ast_depth) or
//! [`validate_compact_depth`](crate::ast::validate_compact_depth) do, and returns
//! their error before any hook runs. The hooks are then infallible. The
//! [`Walk`](crate::ast::visit::Walk) each hook receives can only come from an entry point; it also
//! bounds the recursion. A mutable walk whose edits deepen the tree past
//! [`Walk::MAX_DEPTH`](crate::ast::visit::Walk::MAX_DEPTH) levels does not descend further, so it cannot
//! overflow the stack, and its entry point returns
//! [`Error::LimitExceeded`](crate::Error::LimitExceeded) with
//! [`LimitKind::Depth`](crate::LimitKind::Depth) once the rest of the tree
//! is visited. A compact edit that leaves a handle naming no node or list
//! likewise returns [`Error::Unsupported`](crate::Error::Unsupported). Edits
//! made before the error are kept. A walk over a tree the entry point
//! validated never fails this way.

use super::arena::AstArena;
use super::compact::{CompactExpr, CompactNode, NodeId};
use super::{FencedItem, MAX_AST_DEPTH, MathExpr, MathNode};

pub(crate) mod trusted;

/// A position in a checked walk: proof that the walk began at a checked entry
/// point, and how many more levels it may descend.
///
/// Pass the value a hook receives on to the matching `walk_*` function.
#[derive(Clone, Copy, Debug)]
pub struct Walk {
    remaining: u16,
    /// Whether a fault ends the walk with an error (see [`run`]). Internal
    /// walks of checked trees have none to report.
    checked: bool,
}

/// What made a checked walk stop short of part of its tree.
#[derive(Clone, Copy, Debug)]
enum Fault {
    /// A node lies more than [`Walk::MAX_DEPTH`] levels below the root.
    Depth,
    /// A handle an edit made during the walk names no node or list.
    Handle,
}

std::thread_local! {
    /// The first fault of the innermost checked walk on this thread.
    static FAULT: std::cell::Cell<Option<Fault>> = const { std::cell::Cell::new(None) };
}

/// Run a checked walk and report the first part of the tree it could not
/// visit: a level past [`Walk::MAX_DEPTH`], which only edits made during a
/// mutable walk can create, or a handle such an edit left dangling. The walk
/// visits everything else first, and keeps its edits. Walks nested in a
/// hook report their own faults.
fn run(walk: impl FnOnce()) -> crate::Result<()> {
    struct Restore(Option<Fault>);
    impl Drop for Restore {
        fn drop(&mut self) {
            FAULT.with(|fault| fault.set(self.0));
        }
    }
    let _outer = Restore(FAULT.with(std::cell::Cell::take));
    walk();
    match FAULT.with(std::cell::Cell::take) {
        None => Ok(()),
        Some(Fault::Depth) => Err(crate::Error::LimitExceeded {
            kind: crate::LimitKind::Depth,
            limit: Walk::MAX_DEPTH,
        }),
        Some(Fault::Handle) => Err(super::invalid_compact(
            "an edit during the walk left a handle that names nothing",
        )),
    }
}

impl Walk {
    /// The most levels a walk descends below a root. Validated trees are at
    /// most [`MAX_AST_DEPTH`] deep, which this exceeds: a heap
    /// [`MathNode::Attributed`] wrapper is no level of its own there.
    pub const MAX_DEPTH: usize = 2 * MAX_AST_DEPTH + 4;

    const ROOT: Self = Self {
        remaining: Self::MAX_DEPTH as u16,
        checked: true,
    };

    /// Internal walks of trees a reader built, whose depth is checked
    /// elsewhere: each level starts afresh (see [`trusted`]).
    const TRUSTED: Self = Self {
        remaining: u16::MAX,
        checked: false,
    };

    /// How many more levels this walk may descend.
    #[must_use]
    pub fn remaining(self) -> usize {
        usize::from(self.remaining)
    }

    /// The walk one level down, or `None` (a fault) past the last level.
    #[inline]
    fn child(self) -> Option<Self> {
        match self.remaining.checked_sub(1) {
            Some(remaining) => Some(Self { remaining, ..self }),
            None => {
                self.fault(Fault::Depth);
                None
            },
        }
    }

    #[cold]
    fn fault(self, fault: Fault) {
        if self.checked {
            FAULT.with(|first| {
                if first.get().is_none() {
                    first.set(Some(fault));
                }
            });
        }
    }

    /// The node at `id`, or `None` (a fault) for a handle that names none.
    #[inline]
    fn node(self, arena: &AstArena, id: NodeId) -> Option<CompactNode> {
        let node = arena.try_node(id).copied();
        if node.is_none() {
            self.fault(Fault::Handle);
        }
        node
    }

    /// The handles of `span`, or none (a fault) for a span outside `arena`.
    #[inline]
    fn list(self, arena: &AstArena, span: super::compact::NodeSpan) -> &[NodeId] {
        arena.try_children(span).unwrap_or_else(|| {
            self.fault(Fault::Handle);
            &[]
        })
    }
}

/// Read a heap tree in document order.
pub trait Visitor {
    /// Validate `expr` with [`validate_ast_depth`](super::validate_ast_depth),
    /// then visit each root. By default calls [`walk_expr`].
    fn visit_expr(&mut self, expr: &MathExpr) -> crate::Result<()> {
        walk_expr(self, expr)
    }

    /// Validate the subtree at `node` (as a root), then visit it.
    fn visit_root(&mut self, node: &MathNode) -> crate::Result<()> {
        super::check_node_depth(node, 0, MAX_AST_DEPTH)?;
        run(|| self.visit_node(node, Walk::ROOT))
    }

    /// Visit one node. By default walks its children with [`walk_node`].
    fn visit_node(&mut self, node: &MathNode, walk: Walk) {
        walk_node(self, node, walk);
    }

    /// Visit a `\middle` separator in a fenced node.
    ///
    /// Separators are metadata of the fence rather than mathematical child
    /// nodes, so the default walker does not send them to
    /// [`visit_node`](Self::visit_node). Override this hook when a traversal
    /// needs to inspect them.
    fn visit_fenced_separator(&mut self, _separator: &str) {}
}

/// Validate `expr`, then call [`Visitor::visit_node`] for each root.
pub fn walk_expr<V: Visitor + ?Sized>(v: &mut V, expr: &MathExpr) -> crate::Result<()> {
    super::validate_ast_depth(expr)?;
    run(|| {
        for node in &expr.nodes {
            v.visit_node(node, Walk::ROOT);
        }
    })
}

/// Edit a heap tree in document order.
pub trait MutVisitor {
    /// Validate `expr` with [`validate_ast_depth`](super::validate_ast_depth),
    /// then visit each root. By default calls [`walk_expr_mut`].
    fn visit_expr_mut(&mut self, expr: &mut MathExpr) -> crate::Result<()> {
        walk_expr_mut(self, expr)
    }

    /// Validate the subtree at `node` (as a root), then visit it.
    fn visit_root_mut(&mut self, node: &mut MathNode) -> crate::Result<()> {
        super::check_node_depth(node, 0, MAX_AST_DEPTH)?;
        run(|| self.visit_node_mut(node, Walk::ROOT))
    }

    /// Visit one node. By default walks its children with [`walk_node_mut`],
    /// which reads them after any edit the override made first.
    fn visit_node_mut(&mut self, node: &mut MathNode, walk: Walk) {
        walk_node_mut(self, node, walk);
    }

    /// Visit a `\middle` separator in a fenced node mutably.
    ///
    /// The default walker keeps separators out of
    /// [`visit_node_mut`](Self::visit_node_mut) and calls this hook exactly
    /// once for each separator.
    fn visit_fenced_separator_mut(&mut self, _separator: &mut String) {}
}

/// Validate `expr`, then call [`MutVisitor::visit_node_mut`] for each root.
pub fn walk_expr_mut<V: MutVisitor + ?Sized>(v: &mut V, expr: &mut MathExpr) -> crate::Result<()> {
    super::validate_ast_depth(expr)?;
    run(|| {
        for node in &mut expr.nodes {
            v.visit_node_mut(node, Walk::ROOT);
        }
    })
}

/// Read a compact graph in document order, once per expanded occurrence of
/// a shared node.
pub trait CompactVisitor {
    /// Validate `expr` with
    /// [`validate_compact_depth`](super::validate_compact_depth), then visit
    /// each root. By default calls [`walk_compact_expr`].
    fn visit_expr(&mut self, expr: &CompactExpr) -> crate::Result<()> {
        walk_compact_expr(self, expr)
    }

    /// Validate the arena and the subtree at `id` (as a root), then visit it.
    fn visit_root(&mut self, arena: &AstArena, id: NodeId) -> crate::Result<()> {
        super::validate_compact_node(arena, id)?;
        run(|| self.visit_node(arena, id, Walk::ROOT))
    }

    /// Visit one node. By default walks its children with
    /// [`walk_compact_node`].
    fn visit_node(&mut self, arena: &AstArena, id: NodeId, walk: Walk) {
        walk_compact_node(self, arena, id, walk);
    }

    /// Visit a compact `\middle` separator in a fenced node.
    ///
    /// The separator is passed as its arena node id so callers can inspect its
    /// interned text with [`AstArena::node`](AstArena::node) and
    /// [`AstArena::str_val`](AstArena::str_val). It is not sent to
    /// [`visit_node`](Self::visit_node), and the default walker calls this hook
    /// exactly once for each separator.
    fn visit_fenced_separator(&mut self, _arena: &AstArena, _id: NodeId) {}
}

/// Validate `expr`, then call [`CompactVisitor::visit_node`] for each root.
pub fn walk_compact_expr<V: CompactVisitor + ?Sized>(
    v: &mut V,
    expr: &CompactExpr,
) -> crate::Result<()> {
    super::validate_compact_depth(&expr.arena, expr.roots)?;
    run(|| {
        for &id in expr.arena.children(expr.roots) {
            v.visit_node(&expr.arena, id, Walk::ROOT);
        }
    })
}

/// Edit a compact tree in document order.
///
/// A node an arena shares (two parent handles to one node) is edited once per
/// occurrence, as in the heap tree it expands to: before walking, the
/// checked entry points copy what is shared. [`visit_expr_mut`] copies the
/// expression's shared subtrees, so each occurrence becomes a node of its own.
/// [`visit_root_mut`] edits the node at `id` in place and copies the subtree
/// below it if that subtree reaches a node twice; a node below `id` that a
/// node outside the subtree also refers to is otherwise edited in place, and
/// that reference sees the edit.
///
/// The children of a node are read when it is walked, after the edits its
/// [`visit_node_mut`] override made first, as on a heap tree. Edits are not
/// validated during the walk (the next checked call validates the result),
/// but a handle an edit leaves dangling, or a level past
/// [`Walk::MAX_DEPTH`], makes the entry point return an error.
///
/// [`visit_expr_mut`]: Self::visit_expr_mut
/// [`visit_root_mut`]: Self::visit_root_mut
/// [`visit_node_mut`]: Self::visit_node_mut
pub trait CompactMutVisitor {
    /// Validate `expr`, copy its shared subtrees, then visit each root. By
    /// default calls [`walk_compact_expr_mut`].
    fn visit_expr_mut(&mut self, expr: &mut CompactExpr) -> crate::Result<()> {
        walk_compact_expr_mut(self, expr)
    }

    /// Validate the arena and the subtree at `id`, copy the subtree below
    /// `id` if it reaches a node twice, then visit `id`.
    fn visit_root_mut(&mut self, arena: &mut AstArena, id: NodeId) -> crate::Result<()> {
        if super::validate_compact_node(arena, id)? {
            arena.copy_below(id)?;
        }
        run(|| self.visit_node_mut(arena, id, Walk::ROOT))
    }

    /// Visit one node. By default walks its children with
    /// [`walk_compact_node_mut`].
    fn visit_node_mut(&mut self, arena: &mut AstArena, id: NodeId, walk: Walk) {
        walk_compact_node_mut(self, arena, id, walk);
    }

    /// Visit a compact `\middle` separator in a fenced node mutably.
    ///
    /// The separator is passed as its arena node id. It is not sent to
    /// [`visit_node_mut`](Self::visit_node_mut), and the default walker calls
    /// this hook exactly once for each separator.
    fn visit_fenced_separator_mut(&mut self, _arena: &mut AstArena, _id: NodeId) {}
}

/// Validate `expr`, copy its shared subtrees, then call
/// [`CompactMutVisitor::visit_node_mut`] for each root.
pub fn walk_compact_expr_mut<V: CompactMutVisitor + ?Sized>(
    v: &mut V,
    expr: &mut CompactExpr,
) -> crate::Result<()> {
    if super::validate_compact_graph(&expr.arena, expr.roots, MAX_AST_DEPTH, None)? {
        expr.roots = expr.arena.copy_roots(expr.roots)?;
    }
    let roots: Vec<NodeId> = expr.arena.children(expr.roots).to_vec();
    run(|| {
        for id in roots {
            v.visit_node_mut(&mut expr.arena, id, Walk::ROOT);
        }
    })
}

/// Call [`Visitor::visit_node`] for each child of `node`. If `walk` has no
/// level left it visits none, and the walk's entry point returns an error.
pub fn walk_node<V: Visitor + ?Sized>(v: &mut V, node: &MathNode, walk: Walk) {
    let Some(walk) = walk.child() else {
        return;
    };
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

        MathNode::Attributed { content, .. } => v.visit_node(content, walk),
        MathNode::Row(children) => {
            for child in children {
                v.visit_node(child, walk);
            }
        },
        MathNode::UndefinedCommand { arguments, .. } => {
            for child in arguments.iter().flatten() {
                v.visit_node(child, walk);
            }
        },
        MathNode::Fenced { content, .. } => {
            for item in content {
                match item {
                    FencedItem::Element(node) => v.visit_node(node, walk),
                    FencedItem::Middle(separator) => v.visit_fenced_separator(separator),
                }
            }
        },

        MathNode::Subscript { base, sub } => {
            v.visit_node(base, walk);
            v.visit_node(sub, walk);
        },
        MathNode::Superscript { base, sup } => {
            v.visit_node(base, walk);
            v.visit_node(sup, walk);
        },
        MathNode::SubSup { base, sub, sup } => {
            v.visit_node(base, walk);
            v.visit_node(sub, walk);
            v.visit_node(sup, walk);
        },
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            v.visit_node(base, walk);
            if let Some(s) = pre_sub {
                v.visit_node(s, walk);
            }
            if let Some(s) = pre_sup {
                v.visit_node(s, walk);
            }
        },

        MathNode::Overscript { base, over, .. } => {
            v.visit_node(base, walk);
            v.visit_node(over, walk);
        },
        MathNode::Underscript { base, under, .. } => {
            v.visit_node(base, walk);
            v.visit_node(under, walk);
        },
        MathNode::UnderOver {
            base, under, over, ..
        } => {
            v.visit_node(base, walk);
            v.visit_node(under, walk);
            v.visit_node(over, walk);
        },

        MathNode::Fraction { num, den, .. } => {
            v.visit_node(num, walk);
            v.visit_node(den, walk);
        },
        MathNode::Sqrt(inner) => {
            v.visit_node(inner, walk);
        },
        MathNode::Root { index, radicand } => {
            v.visit_node(index, walk);
            v.visit_node(radicand, walk);
        },

        MathNode::Nary { sub, sup, body, .. } => {
            if let Some(s) = sub {
                v.visit_node(s, walk);
            }
            if let Some(s) = sup {
                v.visit_node(s, walk);
            }
            v.visit_node(body, walk);
        },

        MathNode::Accent { base, .. } => {
            v.visit_node(base, walk);
        },

        MathNode::Array { rows, .. }
        | MathNode::Matrix { rows, .. }
        | MathNode::NativeArray { rows, .. } => {
            for row in rows {
                for cell in row {
                    for node in cell {
                        v.visit_node(node, walk);
                    }
                }
            }
        },
        MathNode::AlignedCell { content, .. } | MathNode::SpannedCell { content, .. } => {
            v.visit_node(content, walk)
        },

        MathNode::Phantom(inner, _)
        | MathNode::Boxed { content: inner, .. }
        | MathNode::Actuarial { content: inner, .. } => {
            v.visit_node(inner, walk);
        },
        MathNode::Reflect { content: inner, .. } => v.visit_node(inner, walk),
        MathNode::Cancel { content, .. } => {
            v.visit_node(content, walk);
        },
        MathNode::Scaled { content, .. } | MathNode::RaiseBox { content, .. } => {
            v.visit_node(content, walk);
        },
        MathNode::Styled(_, children) => {
            for child in children {
                v.visit_node(child, walk);
            }
        },
        MathNode::Color { content, .. } => v.visit_node(content, walk),
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            v.visit_node(display, walk);
            v.visit_node(text, walk);
            v.visit_node(script, walk);
            v.visit_node(script_script, walk);
        },
        MathNode::MathAtom { content, .. } => {
            v.visit_node(content, walk);
        },
        MathNode::StructuredOperator { content, .. } => {
            v.visit_node(content, walk);
        },
    }
}

/// Call [`MutVisitor::visit_node_mut`] for each child of `node`. If `walk`
/// has no level left it visits none, and the walk's entry point returns an
/// error.
pub fn walk_node_mut<V: MutVisitor + ?Sized>(v: &mut V, node: &mut MathNode, walk: Walk) {
    let Some(walk) = walk.child() else {
        return;
    };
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

        MathNode::Attributed { content, .. } => v.visit_node_mut(content, walk),
        MathNode::Row(children) => {
            for child in children {
                v.visit_node_mut(child, walk);
            }
        },
        MathNode::UndefinedCommand { arguments, .. } => {
            for child in arguments.iter_mut().flatten() {
                v.visit_node_mut(child, walk);
            }
        },
        MathNode::Fenced { content, .. } => {
            for item in content {
                match item {
                    FencedItem::Element(node) => v.visit_node_mut(node, walk),
                    FencedItem::Middle(separator) => v.visit_fenced_separator_mut(separator),
                }
            }
        },

        MathNode::Subscript { base, sub } => {
            v.visit_node_mut(base, walk);
            v.visit_node_mut(sub, walk);
        },
        MathNode::Superscript { base, sup } => {
            v.visit_node_mut(base, walk);
            v.visit_node_mut(sup, walk);
        },
        MathNode::SubSup { base, sub, sup } => {
            v.visit_node_mut(base, walk);
            v.visit_node_mut(sub, walk);
            v.visit_node_mut(sup, walk);
        },
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            v.visit_node_mut(base, walk);
            if let Some(s) = pre_sub {
                v.visit_node_mut(s, walk);
            }
            if let Some(s) = pre_sup {
                v.visit_node_mut(s, walk);
            }
        },

        MathNode::Overscript { base, over, .. } => {
            v.visit_node_mut(base, walk);
            v.visit_node_mut(over, walk);
        },
        MathNode::Underscript { base, under, .. } => {
            v.visit_node_mut(base, walk);
            v.visit_node_mut(under, walk);
        },
        MathNode::UnderOver {
            base, under, over, ..
        } => {
            v.visit_node_mut(base, walk);
            v.visit_node_mut(under, walk);
            v.visit_node_mut(over, walk);
        },

        MathNode::Fraction { num, den, .. } => {
            v.visit_node_mut(num, walk);
            v.visit_node_mut(den, walk);
        },
        MathNode::Sqrt(inner) => {
            v.visit_node_mut(inner, walk);
        },
        MathNode::Root { index, radicand } => {
            v.visit_node_mut(index, walk);
            v.visit_node_mut(radicand, walk);
        },

        MathNode::Nary { sub, sup, body, .. } => {
            if let Some(s) = sub {
                v.visit_node_mut(s, walk);
            }
            if let Some(s) = sup {
                v.visit_node_mut(s, walk);
            }
            v.visit_node_mut(body, walk);
        },

        MathNode::Accent { base, .. } => {
            v.visit_node_mut(base, walk);
        },

        MathNode::Array { rows, .. }
        | MathNode::Matrix { rows, .. }
        | MathNode::NativeArray { rows, .. } => {
            for row in rows {
                for cell in row {
                    for node in cell {
                        v.visit_node_mut(node, walk);
                    }
                }
            }
        },
        MathNode::AlignedCell { content, .. } | MathNode::SpannedCell { content, .. } => {
            v.visit_node_mut(content, walk)
        },

        MathNode::Phantom(inner, _)
        | MathNode::Boxed { content: inner, .. }
        | MathNode::Actuarial { content: inner, .. } => {
            v.visit_node_mut(inner, walk);
        },
        MathNode::Reflect { content: inner, .. } => v.visit_node_mut(inner, walk),
        MathNode::Cancel { content, .. } => {
            v.visit_node_mut(content, walk);
        },
        MathNode::Scaled { content, .. } | MathNode::RaiseBox { content, .. } => {
            v.visit_node_mut(content, walk);
        },
        MathNode::Styled(_, children) => {
            for child in children {
                v.visit_node_mut(child, walk);
            }
        },
        MathNode::Color { content, .. } => v.visit_node_mut(content, walk),
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            v.visit_node_mut(display, walk);
            v.visit_node_mut(text, walk);
            v.visit_node_mut(script, walk);
            v.visit_node_mut(script_script, walk);
        },
        MathNode::MathAtom { content, .. } => {
            v.visit_node_mut(content, walk);
        },
        MathNode::StructuredOperator { content, .. } => {
            v.visit_node_mut(content, walk);
        },
    }
}

/// Call [`CompactVisitor::visit_node`] for each child of the node at `id`.
/// If `walk` has no level left, or a handle names nothing in `arena`, it
/// skips what it cannot visit and the walk's entry point returns an error.
pub fn walk_compact_node<V: CompactVisitor + ?Sized>(
    v: &mut V,
    arena: &AstArena,
    id: NodeId,
    walk: Walk,
) {
    let Some(walk) = walk.child() else {
        return;
    };
    let Some(node) = walk.node(arena, id) else {
        return;
    };
    match node {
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
            for &child in walk.list(arena, span) {
                v.visit_node(arena, child, walk);
            }
        },
        CompactNode::Fenced { content, .. } => {
            for &child in walk.list(arena, content) {
                if matches!(arena.try_node(child), Some(CompactNode::Middle(_))) {
                    v.visit_fenced_separator(arena, child);
                } else {
                    v.visit_node(arena, child, walk);
                }
            }
        },

        CompactNode::Subscript { base, sub } => {
            v.visit_node(arena, base, walk);
            v.visit_node(arena, sub, walk);
        },
        CompactNode::Superscript { base, sup } => {
            v.visit_node(arena, base, walk);
            v.visit_node(arena, sup, walk);
        },
        CompactNode::SubSup { base, sub, sup } => {
            v.visit_node(arena, base, walk);
            v.visit_node(arena, sub, walk);
            v.visit_node(arena, sup, walk);
        },
        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            v.visit_node(arena, base, walk);
            if pre_sub.is_some() {
                v.visit_node(arena, pre_sub, walk);
            }
            if pre_sup.is_some() {
                v.visit_node(arena, pre_sup, walk);
            }
        },

        CompactNode::Overscript { base, over, .. } => {
            v.visit_node(arena, base, walk);
            v.visit_node(arena, over, walk);
        },
        CompactNode::Underscript { base, under, .. } => {
            v.visit_node(arena, base, walk);
            v.visit_node(arena, under, walk);
        },
        CompactNode::UnderOver {
            base, under, over, ..
        } => {
            v.visit_node(arena, base, walk);
            v.visit_node(arena, under, walk);
            v.visit_node(arena, over, walk);
        },

        CompactNode::Fraction { num, den, .. } => {
            v.visit_node(arena, num, walk);
            v.visit_node(arena, den, walk);
        },
        CompactNode::Sqrt(inner) => {
            v.visit_node(arena, inner, walk);
        },
        CompactNode::Root { index, radicand } => {
            v.visit_node(arena, index, walk);
            v.visit_node(arena, radicand, walk);
        },

        CompactNode::Nary { sub, sup, body, .. } => {
            if sub.is_some() {
                v.visit_node(arena, sub, walk);
            }
            if sup.is_some() {
                v.visit_node(arena, sup, walk);
            }
            v.visit_node(arena, body, walk);
        },

        CompactNode::Accent { base, .. } => {
            v.visit_node(arena, base, walk);
        },

        CompactNode::Array { cells, .. } => {
            for &cell_id in walk.list(arena, cells) {
                v.visit_node(arena, cell_id, walk);
            }
        },
        CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
            v.visit_node(arena, content, walk)
        },

        CompactNode::Phantom(inner, _)
        | CompactNode::Boxed { content: inner, .. }
        | CompactNode::Actuarial { content: inner, .. } => {
            v.visit_node(arena, inner, walk);
        },
        CompactNode::Reflect { content: inner, .. } => v.visit_node(arena, inner, walk),
        CompactNode::Cancel { content, .. }
        | CompactNode::Scaled { content, .. }
        | CompactNode::RaiseBox { content, .. } => {
            v.visit_node(arena, content, walk);
        },
        CompactNode::Color { content, .. } => {
            v.visit_node(arena, content, walk);
        },
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            v.visit_node(arena, display, walk);
            v.visit_node(arena, text, walk);
            v.visit_node(arena, script, walk);
            v.visit_node(arena, script_script, walk);
        },
        CompactNode::MathAtom { content, .. } => {
            v.visit_node(arena, content, walk);
        },
        CompactNode::StructuredOperator { content, .. } => {
            v.visit_node(arena, content, walk);
        },
    }
}

/// Call [`CompactMutVisitor::visit_node_mut`] for each child of the node at
/// `id` as it is now. If `walk` has no level left, or a handle names nothing
/// in `arena`, it skips what it cannot visit and the walk's entry point
/// returns an error.
pub fn walk_compact_node_mut<V: CompactMutVisitor + ?Sized>(
    v: &mut V,
    arena: &mut AstArena,
    id: NodeId,
    walk: Walk,
) {
    // A copy: the visitor may replace the node while its children are walked.
    let Some(walk) = walk.child() else {
        return;
    };
    let Some(node) = walk.node(arena, id) else {
        return;
    };
    match node {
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
            let ids: smallvec::SmallVec<[NodeId; 8]> = walk.list(arena, span).into();
            for &child in &ids {
                v.visit_node_mut(arena, child, walk);
            }
        },
        CompactNode::Fenced { content, .. } => {
            let ids: smallvec::SmallVec<[NodeId; 8]> = walk.list(arena, content).into();
            for &child in &ids {
                if matches!(arena.try_node(child), Some(CompactNode::Middle(_))) {
                    v.visit_fenced_separator_mut(arena, child);
                } else {
                    v.visit_node_mut(arena, child, walk);
                }
            }
        },

        CompactNode::Subscript { base, sub } => {
            v.visit_node_mut(arena, base, walk);
            v.visit_node_mut(arena, sub, walk);
        },
        CompactNode::Superscript { base, sup } => {
            v.visit_node_mut(arena, base, walk);
            v.visit_node_mut(arena, sup, walk);
        },
        CompactNode::SubSup { base, sub, sup } => {
            v.visit_node_mut(arena, base, walk);
            v.visit_node_mut(arena, sub, walk);
            v.visit_node_mut(arena, sup, walk);
        },
        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            v.visit_node_mut(arena, base, walk);
            if pre_sub.is_some() {
                v.visit_node_mut(arena, pre_sub, walk);
            }
            if pre_sup.is_some() {
                v.visit_node_mut(arena, pre_sup, walk);
            }
        },

        CompactNode::Overscript { base, over, .. } => {
            v.visit_node_mut(arena, base, walk);
            v.visit_node_mut(arena, over, walk);
        },
        CompactNode::Underscript { base, under, .. } => {
            v.visit_node_mut(arena, base, walk);
            v.visit_node_mut(arena, under, walk);
        },
        CompactNode::UnderOver {
            base, under, over, ..
        } => {
            v.visit_node_mut(arena, base, walk);
            v.visit_node_mut(arena, under, walk);
            v.visit_node_mut(arena, over, walk);
        },

        CompactNode::Fraction { num, den, .. } => {
            v.visit_node_mut(arena, num, walk);
            v.visit_node_mut(arena, den, walk);
        },
        CompactNode::Sqrt(inner) => {
            v.visit_node_mut(arena, inner, walk);
        },
        CompactNode::Root { index, radicand } => {
            v.visit_node_mut(arena, index, walk);
            v.visit_node_mut(arena, radicand, walk);
        },

        CompactNode::Nary { sub, sup, body, .. } => {
            if sub.is_some() {
                v.visit_node_mut(arena, sub, walk);
            }
            if sup.is_some() {
                v.visit_node_mut(arena, sup, walk);
            }
            v.visit_node_mut(arena, body, walk);
        },

        CompactNode::Accent { base, .. } => {
            v.visit_node_mut(arena, base, walk);
        },

        CompactNode::Array { cells, .. } => {
            let ids: smallvec::SmallVec<[NodeId; 8]> = walk.list(arena, cells).into();
            for &cell_id in &ids {
                v.visit_node_mut(arena, cell_id, walk);
            }
        },
        CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
            v.visit_node_mut(arena, content, walk)
        },

        CompactNode::Phantom(inner, _)
        | CompactNode::Boxed { content: inner, .. }
        | CompactNode::Actuarial { content: inner, .. } => {
            v.visit_node_mut(arena, inner, walk);
        },
        CompactNode::Reflect { content: inner, .. } => v.visit_node_mut(arena, inner, walk),
        CompactNode::Cancel { content, .. }
        | CompactNode::Scaled { content, .. }
        | CompactNode::RaiseBox { content, .. } => {
            v.visit_node_mut(arena, content, walk);
        },
        CompactNode::Color { content, .. } => {
            v.visit_node_mut(arena, content, walk);
        },
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            v.visit_node_mut(arena, display, walk);
            v.visit_node_mut(arena, text, walk);
            v.visit_node_mut(arena, script, walk);
            v.visit_node_mut(arena, script_script, walk);
        },
        CompactNode::MathAtom { content, .. } => {
            v.visit_node_mut(arena, content, walk);
        },
        CompactNode::StructuredOperator { content, .. } => {
            v.visit_node_mut(arena, content, walk);
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::*;

    struct NodeCounter {
        count: usize,
    }

    impl Visitor for NodeCounter {
        fn visit_node(&mut self, node: &MathNode, walk: Walk) {
            self.count += 1;
            walk_node(self, node, walk);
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
            fn visit_node_mut(&mut self, node: &mut MathNode, walk: Walk) {
                if let MathNode::Number(s) = node
                    && let Ok(n) = s.parse::<i64>()
                {
                    *s = (n * 2).to_string();
                }
                walk_node_mut(self, node, walk);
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
            fn visit_node(&mut self, node: &MathNode, walk: Walk) {
                self.nodes += 1;
                walk_node(self, node, walk);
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
        fn visit_node(&mut self, arena: &AstArena, id: NodeId, walk: Walk) {
            self.count += 1;
            walk_compact_node(self, arena, id, walk);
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
            fn visit_node_mut(&mut self, arena: &mut AstArena, id: NodeId, walk: Walk) {
                if let CompactNode::Number(sid) = *arena.node(id) {
                    let s = arena.str_val(sid).to_owned();
                    if let Ok(n) = s.parse::<i64>() {
                        let doubled = (n * 2).to_string();
                        let new_sid = arena.push_str(&doubled);
                        *arena.node_mut_in_place(id) = CompactNode::Number(new_sid);
                    }
                }
                walk_compact_node_mut(self, arena, id, walk);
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
                .visit_root_mut(&mut compact.arena, id)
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
            fn visit_node(&mut self, arena: &AstArena, id: NodeId, walk: Walk) {
                self.nodes += 1;
                walk_compact_node(self, arena, id, walk);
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
            FenceEditor.visit_root_mut(&mut edited.arena, id).unwrap();
        }
        let restored = edited.to_math_expr().unwrap();
        let MathNode::Fenced { content, .. } = &restored.nodes[0] else {
            panic!("expected a fence");
        };
        assert!(matches!(&content[1], FencedItem::Middle(separator) if separator == ":"));
    }
}
