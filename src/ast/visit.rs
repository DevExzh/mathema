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
//!     fn visit_node(&mut self, node: &MathNode, walk: Walk<'_>) {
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
//! [`Walk`](crate::ast::visit::Walk) token borrows the state of that call.
//! Pass it once, with the node and arena the hook received. A mismatch
//! skips the descent and returns [`Error::Unsupported`](crate::Error::Unsupported)
//! from the entry point. To visit another tree, start another checked walk.
//!
//! A mutable walk whose edits deepen the tree past
//! [`Walk::MAX_DEPTH`](crate::ast::visit::Walk::MAX_DEPTH) levels does not descend further, so it cannot
//! overflow the stack, and its entry point returns
//! [`Error::LimitExceeded`](crate::Error::LimitExceeded) with
//! [`LimitKind::Depth`](crate::LimitKind::Depth) once the rest of the tree
//! is visited. A compact edit that leaves a handle naming no node or list
//! likewise returns [`Error::Unsupported`](crate::Error::Unsupported). Edits
//! made before the error are kept.

use super::arena::AstArena;
use super::compact::{CompactExpr, CompactNode, NodeId};
use super::{FencedItem, MAX_AST_DEPTH, MathExpr, MathNode};

pub(crate) mod trusted;

/// Permission to walk the children of the node passed to this hook.
///
/// Pass it once to the matching `walk_*` function with the same node (and
/// arena for a compact walk). Start a separate checked walk for another
/// tree. Each token borrows the current call's state, so a visitor cannot
/// keep it for later.
///
/// ```compile_fail
/// use mathema::ast::visit::{CompactVisitor, Walk};
/// use mathema::{AstArena, NodeId};
///
/// struct Keep<'a>(Option<Walk<'a>>);
/// impl CompactVisitor for Keep<'_> {
///     fn visit_node(&mut self, _: &AstArena, _: NodeId, walk: Walk<'_>) {
///         self.0 = Some(walk);
///     }
/// }
/// ```
#[derive(Debug)]
pub struct Walk<'w> {
    level: Level<'w>,
    target: Target,
}

// A lifetime prevents saving a token, but two arenas can be borrowed for
// the same lifetime. Compare addresses (never dereference them) to reject
// substitution inside a hook, including a different root in the same arena.
#[derive(Debug, PartialEq)]
enum Target {
    Heap(*const MathNode),
    Compact(*const AstArena, NodeId),
    Trusted,
}

/// The state shared by siblings. Only the walkers can issue a token for
/// each child, and only a checked entry point owns the fault slot.
#[derive(Clone, Copy, Debug)]
struct Level<'w> {
    remaining: u16,
    fault: Option<&'w std::cell::Cell<Option<Fault>>>,
}

#[derive(Clone, Copy, Debug)]
enum Fault {
    Depth,
    Handle,
    WrongNode,
}

/// Report the first fault after visiting the rest of the tree. A walk
/// nested inside a hook has its own slot.
fn run(walk: impl FnOnce(Level<'_>)) -> crate::Result<()> {
    let fault = std::cell::Cell::new(None);
    walk(Level {
        remaining: Walk::MAX_DEPTH as u16,
        fault: Some(&fault),
    });
    match fault.get() {
        None => Ok(()),
        Some(Fault::Depth) => Err(crate::Error::LimitExceeded {
            kind: crate::LimitKind::Depth,
            limit: Walk::MAX_DEPTH,
        }),
        Some(Fault::Handle) => Err(super::invalid_compact(
            "an edit during the walk left a handle that names nothing",
        )),
        Some(Fault::WrongNode) => Err(crate::Error::Unsupported(
            "walk token used with a different node or arena".into(),
        )),
    }
}

impl<'w> Walk<'w> {
    /// The most levels a walk descends below a root. Validated trees are at
    /// most [`MAX_AST_DEPTH`] deep, which this exceeds: a heap
    /// [`MathNode::Attributed`] wrapper is no level of its own there.
    pub const MAX_DEPTH: usize = 2 * MAX_AST_DEPTH + 4;

    /// Internal walks restart at each level (see [`trusted`]).
    const TRUSTED: Self = Self {
        level: Level {
            remaining: u16::MAX,
            fault: None,
        },
        target: Target::Trusted,
    };

    /// How many more levels this walk may descend.
    #[must_use]
    pub fn remaining(&self) -> usize {
        usize::from(self.level.remaining)
    }

    #[inline]
    fn children(self, target: Target) -> Option<Level<'w>> {
        if self.target != Target::Trusted && self.target != target {
            self.level.fault(Fault::WrongNode);
            return None;
        }
        match self.level.remaining.checked_sub(1) {
            Some(remaining) => Some(Level {
                remaining,
                ..self.level
            }),
            None => {
                self.level.fault(Fault::Depth);
                None
            },
        }
    }
}

impl<'w> Level<'w> {
    #[inline]
    fn token(self, target: Target) -> Walk<'w> {
        Walk {
            level: self,
            target,
        }
    }

    #[inline]
    fn visit<V: Visitor + ?Sized>(self, v: &mut V, node: &MathNode) {
        v.visit_node(node, self.token(Target::Heap(node)));
    }

    #[inline]
    fn visit_mut<V: MutVisitor + ?Sized>(self, v: &mut V, node: &mut MathNode) {
        let walk = self.token(Target::Heap(node));
        v.visit_node_mut(node, walk);
    }

    #[inline]
    fn compact<V: CompactVisitor + ?Sized>(self, v: &mut V, arena: &AstArena, id: NodeId) {
        v.visit_node(arena, id, self.token(Target::Compact(arena, id)));
    }

    #[inline]
    fn compact_mut<V: CompactMutVisitor + ?Sized>(
        self,
        v: &mut V,
        arena: &mut AstArena,
        id: NodeId,
    ) {
        let walk = self.token(Target::Compact(arena, id));
        v.visit_node_mut(arena, id, walk);
    }

    #[cold]
    fn fault(self, fault: Fault) {
        if let Some(first) = self.fault
            && first.get().is_none()
        {
            first.set(Some(fault));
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
        run(|level| level.visit(self, node))
    }

    /// Visit one node. By default walks its children with [`walk_node`].
    fn visit_node(&mut self, node: &MathNode, walk: Walk<'_>) {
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
    run(|level| {
        for node in &expr.nodes {
            level.visit(v, node);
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
        run(|level| level.visit_mut(self, node))
    }

    /// Visit one node. By default walks its children with [`walk_node_mut`],
    /// which reads them after any edit the override made first.
    fn visit_node_mut(&mut self, node: &mut MathNode, walk: Walk<'_>) {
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
    run(|level| {
        for node in &mut expr.nodes {
            level.visit_mut(v, node);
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
        run(|level| level.compact(self, arena, id))
    }

    /// Visit one node. By default walks its children with
    /// [`walk_compact_node`].
    fn visit_node(&mut self, arena: &AstArena, id: NodeId, walk: Walk<'_>) {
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
    run(|level| {
        for &id in expr.arena.children(expr.roots) {
            level.compact(v, &expr.arena, id);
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
        run(|level| level.compact_mut(self, arena, id))
    }

    /// Visit one node. By default walks its children with
    /// [`walk_compact_node_mut`].
    fn visit_node_mut(&mut self, arena: &mut AstArena, id: NodeId, walk: Walk<'_>) {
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
    run(|level| {
        for id in roots {
            level.compact_mut(v, &mut expr.arena, id);
        }
    })
}

/// Call [`Visitor::visit_node`] for each child of `node`. If `walk` has no
/// level left it visits none, and the walk's entry point returns an error.
pub fn walk_node<V: Visitor + ?Sized>(v: &mut V, node: &MathNode, walk: Walk<'_>) {
    let Some(walk) = walk.children(Target::Heap(node)) else {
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

        MathNode::Attributed { content, .. } => walk.visit(v, content),
        MathNode::Row(children) => {
            for child in children {
                walk.visit(v, child);
            }
        },
        MathNode::UndefinedCommand { arguments, .. } => {
            for child in arguments.iter().flatten() {
                walk.visit(v, child);
            }
        },
        MathNode::Fenced { content, .. } => {
            for item in content {
                match item {
                    FencedItem::Element(node) => walk.visit(v, node),
                    FencedItem::Middle(separator) => v.visit_fenced_separator(separator),
                }
            }
        },

        MathNode::Subscript { base, sub } => {
            walk.visit(v, base);
            walk.visit(v, sub);
        },
        MathNode::Superscript { base, sup } => {
            walk.visit(v, base);
            walk.visit(v, sup);
        },
        MathNode::SubSup { base, sub, sup } => {
            walk.visit(v, base);
            walk.visit(v, sub);
            walk.visit(v, sup);
        },
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            walk.visit(v, base);
            if let Some(s) = pre_sub {
                walk.visit(v, s);
            }
            if let Some(s) = pre_sup {
                walk.visit(v, s);
            }
        },

        MathNode::Overscript { base, over, .. } => {
            walk.visit(v, base);
            walk.visit(v, over);
        },
        MathNode::Underscript { base, under, .. } => {
            walk.visit(v, base);
            walk.visit(v, under);
        },
        MathNode::UnderOver {
            base, under, over, ..
        } => {
            walk.visit(v, base);
            walk.visit(v, under);
            walk.visit(v, over);
        },

        MathNode::Fraction { num, den, .. } => {
            walk.visit(v, num);
            walk.visit(v, den);
        },
        MathNode::Sqrt(inner) => {
            walk.visit(v, inner);
        },
        MathNode::Root { index, radicand } => {
            walk.visit(v, index);
            walk.visit(v, radicand);
        },

        MathNode::Nary { sub, sup, body, .. } => {
            if let Some(s) = sub {
                walk.visit(v, s);
            }
            if let Some(s) = sup {
                walk.visit(v, s);
            }
            walk.visit(v, body);
        },

        MathNode::Accent { base, .. } => {
            walk.visit(v, base);
        },

        MathNode::Array { rows, .. }
        | MathNode::Matrix { rows, .. }
        | MathNode::NativeArray { rows, .. } => {
            for row in rows {
                for cell in row {
                    for node in cell {
                        walk.visit(v, node);
                    }
                }
            }
        },
        MathNode::AlignedCell { content, .. } | MathNode::SpannedCell { content, .. } => {
            walk.visit(v, content)
        },

        MathNode::Phantom(inner, _)
        | MathNode::Boxed { content: inner, .. }
        | MathNode::Actuarial { content: inner, .. } => {
            walk.visit(v, inner);
        },
        MathNode::Reflect { content: inner, .. } => walk.visit(v, inner),
        MathNode::Cancel { content, .. } => {
            walk.visit(v, content);
        },
        MathNode::Scaled { content, .. } | MathNode::RaiseBox { content, .. } => {
            walk.visit(v, content);
        },
        MathNode::Styled(_, children) => {
            for child in children {
                walk.visit(v, child);
            }
        },
        MathNode::Color { content, .. } => walk.visit(v, content),
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            walk.visit(v, display);
            walk.visit(v, text);
            walk.visit(v, script);
            walk.visit(v, script_script);
        },
        MathNode::MathAtom { content, .. } => {
            walk.visit(v, content);
        },
        MathNode::StructuredOperator { content, .. } => {
            walk.visit(v, content);
        },
    }
}

/// Call [`MutVisitor::visit_node_mut`] for each child of `node`. If `walk`
/// has no level left it visits none, and the walk's entry point returns an
/// error.
pub fn walk_node_mut<V: MutVisitor + ?Sized>(v: &mut V, node: &mut MathNode, walk: Walk<'_>) {
    let Some(walk) = walk.children(Target::Heap(node)) else {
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

        MathNode::Attributed { content, .. } => walk.visit_mut(v, content),
        MathNode::Row(children) => {
            for child in children {
                walk.visit_mut(v, child);
            }
        },
        MathNode::UndefinedCommand { arguments, .. } => {
            for child in arguments.iter_mut().flatten() {
                walk.visit_mut(v, child);
            }
        },
        MathNode::Fenced { content, .. } => {
            for item in content {
                match item {
                    FencedItem::Element(node) => walk.visit_mut(v, node),
                    FencedItem::Middle(separator) => v.visit_fenced_separator_mut(separator),
                }
            }
        },

        MathNode::Subscript { base, sub } => {
            walk.visit_mut(v, base);
            walk.visit_mut(v, sub);
        },
        MathNode::Superscript { base, sup } => {
            walk.visit_mut(v, base);
            walk.visit_mut(v, sup);
        },
        MathNode::SubSup { base, sub, sup } => {
            walk.visit_mut(v, base);
            walk.visit_mut(v, sub);
            walk.visit_mut(v, sup);
        },
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            walk.visit_mut(v, base);
            if let Some(s) = pre_sub {
                walk.visit_mut(v, s);
            }
            if let Some(s) = pre_sup {
                walk.visit_mut(v, s);
            }
        },

        MathNode::Overscript { base, over, .. } => {
            walk.visit_mut(v, base);
            walk.visit_mut(v, over);
        },
        MathNode::Underscript { base, under, .. } => {
            walk.visit_mut(v, base);
            walk.visit_mut(v, under);
        },
        MathNode::UnderOver {
            base, under, over, ..
        } => {
            walk.visit_mut(v, base);
            walk.visit_mut(v, under);
            walk.visit_mut(v, over);
        },

        MathNode::Fraction { num, den, .. } => {
            walk.visit_mut(v, num);
            walk.visit_mut(v, den);
        },
        MathNode::Sqrt(inner) => {
            walk.visit_mut(v, inner);
        },
        MathNode::Root { index, radicand } => {
            walk.visit_mut(v, index);
            walk.visit_mut(v, radicand);
        },

        MathNode::Nary { sub, sup, body, .. } => {
            if let Some(s) = sub {
                walk.visit_mut(v, s);
            }
            if let Some(s) = sup {
                walk.visit_mut(v, s);
            }
            walk.visit_mut(v, body);
        },

        MathNode::Accent { base, .. } => {
            walk.visit_mut(v, base);
        },

        MathNode::Array { rows, .. }
        | MathNode::Matrix { rows, .. }
        | MathNode::NativeArray { rows, .. } => {
            for row in rows {
                for cell in row {
                    for node in cell {
                        walk.visit_mut(v, node);
                    }
                }
            }
        },
        MathNode::AlignedCell { content, .. } | MathNode::SpannedCell { content, .. } => {
            walk.visit_mut(v, content)
        },

        MathNode::Phantom(inner, _)
        | MathNode::Boxed { content: inner, .. }
        | MathNode::Actuarial { content: inner, .. } => {
            walk.visit_mut(v, inner);
        },
        MathNode::Reflect { content: inner, .. } => walk.visit_mut(v, inner),
        MathNode::Cancel { content, .. } => {
            walk.visit_mut(v, content);
        },
        MathNode::Scaled { content, .. } | MathNode::RaiseBox { content, .. } => {
            walk.visit_mut(v, content);
        },
        MathNode::Styled(_, children) => {
            for child in children {
                walk.visit_mut(v, child);
            }
        },
        MathNode::Color { content, .. } => walk.visit_mut(v, content),
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            walk.visit_mut(v, display);
            walk.visit_mut(v, text);
            walk.visit_mut(v, script);
            walk.visit_mut(v, script_script);
        },
        MathNode::MathAtom { content, .. } => {
            walk.visit_mut(v, content);
        },
        MathNode::StructuredOperator { content, .. } => {
            walk.visit_mut(v, content);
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
    walk: Walk<'_>,
) {
    let Some(walk) = walk.children(Target::Compact(arena, id)) else {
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
                walk.compact(v, arena, child);
            }
        },
        CompactNode::Fenced { content, .. } => {
            for &child in walk.list(arena, content) {
                if matches!(arena.try_node(child), Some(CompactNode::Middle(_))) {
                    v.visit_fenced_separator(arena, child);
                } else {
                    walk.compact(v, arena, child);
                }
            }
        },

        CompactNode::Subscript { base, sub } => {
            walk.compact(v, arena, base);
            walk.compact(v, arena, sub);
        },
        CompactNode::Superscript { base, sup } => {
            walk.compact(v, arena, base);
            walk.compact(v, arena, sup);
        },
        CompactNode::SubSup { base, sub, sup } => {
            walk.compact(v, arena, base);
            walk.compact(v, arena, sub);
            walk.compact(v, arena, sup);
        },
        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            walk.compact(v, arena, base);
            if pre_sub.is_some() {
                walk.compact(v, arena, pre_sub);
            }
            if pre_sup.is_some() {
                walk.compact(v, arena, pre_sup);
            }
        },

        CompactNode::Overscript { base, over, .. } => {
            walk.compact(v, arena, base);
            walk.compact(v, arena, over);
        },
        CompactNode::Underscript { base, under, .. } => {
            walk.compact(v, arena, base);
            walk.compact(v, arena, under);
        },
        CompactNode::UnderOver {
            base, under, over, ..
        } => {
            walk.compact(v, arena, base);
            walk.compact(v, arena, under);
            walk.compact(v, arena, over);
        },

        CompactNode::Fraction { num, den, .. } => {
            walk.compact(v, arena, num);
            walk.compact(v, arena, den);
        },
        CompactNode::Sqrt(inner) => {
            walk.compact(v, arena, inner);
        },
        CompactNode::Root { index, radicand } => {
            walk.compact(v, arena, index);
            walk.compact(v, arena, radicand);
        },

        CompactNode::Nary { sub, sup, body, .. } => {
            if sub.is_some() {
                walk.compact(v, arena, sub);
            }
            if sup.is_some() {
                walk.compact(v, arena, sup);
            }
            walk.compact(v, arena, body);
        },

        CompactNode::Accent { base, .. } => {
            walk.compact(v, arena, base);
        },

        CompactNode::Array { cells, .. } => {
            for &cell_id in walk.list(arena, cells) {
                walk.compact(v, arena, cell_id);
            }
        },
        CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
            walk.compact(v, arena, content)
        },

        CompactNode::Phantom(inner, _)
        | CompactNode::Boxed { content: inner, .. }
        | CompactNode::Actuarial { content: inner, .. } => {
            walk.compact(v, arena, inner);
        },
        CompactNode::Reflect { content: inner, .. } => walk.compact(v, arena, inner),
        CompactNode::Cancel { content, .. }
        | CompactNode::Scaled { content, .. }
        | CompactNode::RaiseBox { content, .. } => {
            walk.compact(v, arena, content);
        },
        CompactNode::Color { content, .. } => {
            walk.compact(v, arena, content);
        },
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            walk.compact(v, arena, display);
            walk.compact(v, arena, text);
            walk.compact(v, arena, script);
            walk.compact(v, arena, script_script);
        },
        CompactNode::MathAtom { content, .. } => {
            walk.compact(v, arena, content);
        },
        CompactNode::StructuredOperator { content, .. } => {
            walk.compact(v, arena, content);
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
    walk: Walk<'_>,
) {
    // A copy: the visitor may replace the node while its children are walked.
    let Some(walk) = walk.children(Target::Compact(arena, id)) else {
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
                walk.compact_mut(v, arena, child);
            }
        },
        CompactNode::Fenced { content, .. } => {
            let ids: smallvec::SmallVec<[NodeId; 8]> = walk.list(arena, content).into();
            for &child in &ids {
                if matches!(arena.try_node(child), Some(CompactNode::Middle(_))) {
                    v.visit_fenced_separator_mut(arena, child);
                } else {
                    walk.compact_mut(v, arena, child);
                }
            }
        },

        CompactNode::Subscript { base, sub } => {
            walk.compact_mut(v, arena, base);
            walk.compact_mut(v, arena, sub);
        },
        CompactNode::Superscript { base, sup } => {
            walk.compact_mut(v, arena, base);
            walk.compact_mut(v, arena, sup);
        },
        CompactNode::SubSup { base, sub, sup } => {
            walk.compact_mut(v, arena, base);
            walk.compact_mut(v, arena, sub);
            walk.compact_mut(v, arena, sup);
        },
        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            walk.compact_mut(v, arena, base);
            if pre_sub.is_some() {
                walk.compact_mut(v, arena, pre_sub);
            }
            if pre_sup.is_some() {
                walk.compact_mut(v, arena, pre_sup);
            }
        },

        CompactNode::Overscript { base, over, .. } => {
            walk.compact_mut(v, arena, base);
            walk.compact_mut(v, arena, over);
        },
        CompactNode::Underscript { base, under, .. } => {
            walk.compact_mut(v, arena, base);
            walk.compact_mut(v, arena, under);
        },
        CompactNode::UnderOver {
            base, under, over, ..
        } => {
            walk.compact_mut(v, arena, base);
            walk.compact_mut(v, arena, under);
            walk.compact_mut(v, arena, over);
        },

        CompactNode::Fraction { num, den, .. } => {
            walk.compact_mut(v, arena, num);
            walk.compact_mut(v, arena, den);
        },
        CompactNode::Sqrt(inner) => {
            walk.compact_mut(v, arena, inner);
        },
        CompactNode::Root { index, radicand } => {
            walk.compact_mut(v, arena, index);
            walk.compact_mut(v, arena, radicand);
        },

        CompactNode::Nary { sub, sup, body, .. } => {
            if sub.is_some() {
                walk.compact_mut(v, arena, sub);
            }
            if sup.is_some() {
                walk.compact_mut(v, arena, sup);
            }
            walk.compact_mut(v, arena, body);
        },

        CompactNode::Accent { base, .. } => {
            walk.compact_mut(v, arena, base);
        },

        CompactNode::Array { cells, .. } => {
            let ids: smallvec::SmallVec<[NodeId; 8]> = walk.list(arena, cells).into();
            for &cell_id in &ids {
                walk.compact_mut(v, arena, cell_id);
            }
        },
        CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
            walk.compact_mut(v, arena, content)
        },

        CompactNode::Phantom(inner, _)
        | CompactNode::Boxed { content: inner, .. }
        | CompactNode::Actuarial { content: inner, .. } => {
            walk.compact_mut(v, arena, inner);
        },
        CompactNode::Reflect { content: inner, .. } => walk.compact_mut(v, arena, inner),
        CompactNode::Cancel { content, .. }
        | CompactNode::Scaled { content, .. }
        | CompactNode::RaiseBox { content, .. } => {
            walk.compact_mut(v, arena, content);
        },
        CompactNode::Color { content, .. } => {
            walk.compact_mut(v, arena, content);
        },
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            walk.compact_mut(v, arena, display);
            walk.compact_mut(v, arena, text);
            walk.compact_mut(v, arena, script);
            walk.compact_mut(v, arena, script_script);
        },
        CompactNode::MathAtom { content, .. } => {
            walk.compact_mut(v, arena, content);
        },
        CompactNode::StructuredOperator { content, .. } => {
            walk.compact_mut(v, arena, content);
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
        fn visit_node(&mut self, node: &MathNode, walk: Walk<'_>) {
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
            fn visit_node_mut(&mut self, node: &mut MathNode, walk: Walk<'_>) {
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
            fn visit_node(&mut self, node: &MathNode, walk: Walk<'_>) {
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
        fn visit_node(&mut self, arena: &AstArena, id: NodeId, walk: Walk<'_>) {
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
            fn visit_node_mut(&mut self, arena: &mut AstArena, id: NodeId, walk: Walk<'_>) {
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
            fn visit_node(&mut self, arena: &AstArena, id: NodeId, walk: Walk<'_>) {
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
