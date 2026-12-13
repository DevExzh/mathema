//! Copy-on-write for compact visitor hooks.

use super::{
    AstArena, CompactExpr, CompactNode, Fault, Level, MAX_AST_DEPTH, NodeId, Target, Walk, run,
};
use crate::ast::compact::NodeSpan;
use crate::ast::{CheckedGraph, Expansion, check_expansion, compact_text_bytes};

/// A hook can attach a previously unreachable DAG. Count each occurrence
/// before handing it to the hook, using the capacity from the initial check.
/// No second graph scan is needed, even when the arena grows.
struct Budget {
    graph: CheckedGraph,
    visited: Expansion,
    error: Option<crate::Error>,
}

impl Budget {
    fn new(graph: CheckedGraph) -> Self {
        Self {
            graph,
            visited: Expansion::default(),
            error: None,
        }
    }

    fn enter(&mut self, arena: &AstArena, node: &CompactNode) -> bool {
        if self.error.is_some() {
            return false;
        }
        let bytes = match compact_text_bytes(arena, node) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.error = Some(error);
                return false;
            },
        };
        // Separators get their own hook. Column descriptors do not.
        let nodes = match node {
            CompactNode::Array { col_aligns, .. } => 1 + u32::from(col_aligns.len()),
            _ => 1,
        };
        self.visited.nodes = self.visited.nodes.saturating_add(nodes);
        self.visited.bytes = self.visited.bytes.saturating_add(bytes);
        self.error = check_expansion(self.visited, self.graph.capacity, MAX_AST_DEPTH, None).err();
        self.error.is_none()
    }

    fn finish(self, arena: &AstArena) -> crate::Result<()> {
        if let Some(error) = self.error {
            return Err(error);
        }
        arena.check_limits()
    }
}

/// One occurrence of a compact node in a mutable walk.
///
/// Inspect it with [`node`](Self::node), [`id`](Self::id) and
/// [`arena`](Self::arena). Request mutable access with
/// [`with_mut`](Self::with_mut) only when editing this occurrence.
///
/// ```
/// use mathema::ast::visit::{CompactEdit, CompactMutVisitor, Walk, walk_compact_node_mut};
/// use mathema::CompactNode;
///
/// struct Rename;
/// impl CompactMutVisitor for Rename {
///     fn visit_node_mut(&mut self, edit: &mut CompactEdit<'_>, walk: Walk<'_>) {
///         if let CompactNode::Identifier(name) = *edit.node()
///             && edit.arena().str_val(name) == "x"
///         {
///             edit.with_mut(|arena, id| {
///                 let y = arena.push_str("y");
///                 *arena.node_mut(id) = CompactNode::Identifier(y);
///             });
///         }
///         walk_compact_node_mut(self, edit, walk);
///     }
/// }
///
/// let mut expr = mathema::from_latex("x").unwrap().compact_expr().clone();
/// Rename.visit_expr_mut(&mut expr).unwrap();
/// assert_eq!(expr.to_math_expr().unwrap(), mathema::from_latex("y").unwrap().expr());
/// ```
pub struct CompactEdit<'a> {
    arena: &'a mut AstArena,
    id: NodeId,
    budget: &'a mut Budget,
    /// False for an in-place root, a tree, or an already detached node.
    detach: bool,
}

impl CompactEdit<'_> {
    /// The current node.
    pub fn node(&self) -> &CompactNode {
        self.arena.node(self.id)
    }

    /// The current arena.
    pub fn arena(&self) -> &AstArena {
        self.arena
    }

    /// The current handle. This can change after a write or a descent.
    pub fn id(&self) -> NodeId {
        self.id
    }

    /// Edit this occurrence, making a shallow copy first if necessary. Use
    /// the handle supplied to the closure. Other handles can still be shared,
    /// so edit children through their own hooks. If the arena cannot grow,
    /// the closure is skipped and the checked entry point reports the error.
    pub fn with_mut(&mut self, edit: impl FnOnce(&mut AstArena, NodeId)) {
        if self.detach {
            let copy = self.arena.copy_node(self.id, *self.node());
            if self.arena.check_limits().is_err() {
                return;
            }
            self.id = copy;
            self.detach = false;
        }
        edit(self.arena, self.id);
    }

    fn visit<V: CompactMutVisitor + ?Sized>(&mut self, level: Level<'_>, v: &mut V) {
        let walk = level.token(self.target());
        v.visit_node_mut(self, walk);
    }

    // The handle may change inside the hook. The edit itself stays put.
    fn target(&self) -> Target {
        Target::Edit(std::ptr::from_ref(self).cast())
    }
}

/// Edit a compact tree in document order, once per occurrence of a shared
/// node. Each hook can inspect its [`CompactEdit`] without copying. On a
/// shared graph, requesting mutable access copies that occurrence and the
/// path back to it. Unedited siblings keep their handles, including each
/// empty row used for table padding.
///
/// Children are read when the hook calls [`walk_compact_node_mut`], after
/// any edits it has made. The next checked call validates the result.
/// The walk still bounds the nodes and text it visits by the limits at
/// entry, even if an edit links in a previously unreachable subtree.
/// Exceeding those limits, leaving a dangling child handle or descending
/// past [`Walk::MAX_DEPTH`] returns an error. Earlier edits are kept.
pub trait CompactMutVisitor {
    /// Validate `expr`, then visit each root with [`walk_compact_expr_mut`].
    fn visit_expr_mut(&mut self, expr: &mut CompactExpr) -> crate::Result<()> {
        walk_compact_expr_mut(self, expr)
    }

    /// Validate the arena and the subtree at `id`, then visit the root in
    /// place. Sharing is determined within this subtree. If it is a tree,
    /// edits are visible to any other references to those nodes.
    fn visit_root_mut(&mut self, arena: &mut AstArena, id: NodeId) -> crate::Result<()> {
        let mut budget = Budget::new(crate::ast::validate_compact_node(arena, id)?);
        if budget.enter(arena, arena.node(id)) {
            let mut root = CompactEdit {
                arena,
                id,
                budget: &mut budget,
                detach: false,
            };
            run(|level| root.visit(level, self))?;
        }
        budget.finish(arena)
    }

    /// Visit one occurrence. By default walks its children.
    fn visit_node_mut(&mut self, edit: &mut CompactEdit<'_>, walk: Walk<'_>) {
        walk_compact_node_mut(self, edit, walk);
    }

    /// Visit a compact `\middle` separator. The default walker calls this
    /// hook once per separator and skips it in [`Self::visit_node_mut`].
    fn visit_fenced_separator_mut(&mut self, _edit: &mut CompactEdit<'_>) {}
}

/// Validate `expr`, then call [`CompactMutVisitor::visit_node_mut`] for each root.
pub fn walk_compact_expr_mut<V: CompactMutVisitor + ?Sized>(
    v: &mut V,
    expr: &mut CompactExpr,
) -> crate::Result<()> {
    let graph = crate::ast::validate_compact_graph(&expr.arena, expr.roots, MAX_AST_DEPTH, None)?;
    let mut budget = Budget::new(graph);
    run(|level| {
        level.edit_list(v, &mut expr.arena, &mut expr.roots, &mut budget, false);
    })?;
    budget.finish(&expr.arena)
}

impl Level<'_> {
    /// Return whether the caller needs to write back a new handle.
    fn edit_child<V: CompactMutVisitor + ?Sized>(
        self,
        v: &mut V,
        arena: &mut AstArena,
        id: &mut NodeId,
        budget: &mut Budget,
        fenced: bool,
    ) -> bool {
        let Some(node) = arena.try_node(*id) else {
            self.fault(Fault::Handle);
            return false;
        };
        if !budget.enter(arena, node) {
            return false;
        }
        let separator = fenced && matches!(node, CompactNode::Middle(_));
        let mut edit = CompactEdit {
            arena,
            id: *id,
            // Fence separators count towards the expansion as metadata,
            // so the graph's child-sharing flag does not cover them.
            detach: budget.graph.shared || separator,
            budget,
        };
        if separator {
            v.visit_fenced_separator_mut(&mut edit);
        } else {
            edit.visit(self, v);
        }
        let changed = *id != edit.id;
        *id = edit.id;
        changed
    }

    fn edit_list<V: CompactMutVisitor + ?Sized>(
        self,
        v: &mut V,
        arena: &mut AstArena,
        span: &mut NodeSpan,
        budget: &mut Budget,
        fenced: bool,
    ) -> bool {
        if *span == NodeSpan::EMPTY {
            return false;
        }
        // Snapshot the handles before hooks can append to the arena. Store
        // a new list only if at least one occurrence has been detached.
        let mut ids: smallvec::SmallVec<[NodeId; 8]> = self.list(arena, *span).into();
        let mut changed = false;
        for id in &mut ids {
            changed |= self.edit_child(v, arena, id, budget, fenced);
            if budget.error.is_some() {
                break;
            }
        }
        if changed {
            let new = arena.push_children_deferred(&ids);
            if new.is_empty() {
                return false;
            }
            *span = new;
        }
        changed
    }
}

/// Visit the children of the current occurrence after any edits to it.
/// A child that was copied gets a new handle in this occurrence only.
pub fn walk_compact_node_mut<V: CompactMutVisitor + ?Sized>(
    v: &mut V,
    edit: &mut CompactEdit<'_>,
    walk: Walk<'_>,
) {
    let Some(level) = walk.children(edit.target()) else {
        return;
    };
    let Some(mut node) = level.node(edit.arena, edit.id) else {
        return;
    };
    let mut changed = false;
    let mut child = |id: &mut NodeId| {
        changed |= level.edit_child(v, edit.arena, id, edit.budget, false);
    };
    match &mut node {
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
        }
        | CompactNode::Array { cells: span, .. } => {
            changed = level.edit_list(v, edit.arena, span, edit.budget, false);
        },
        CompactNode::Fenced { content, .. } => {
            changed = level.edit_list(v, edit.arena, content, edit.budget, true);
        },
        CompactNode::Subscript { base, sub: other }
        | CompactNode::Superscript { base, sup: other }
        | CompactNode::Overscript {
            base, over: other, ..
        }
        | CompactNode::Underscript {
            base, under: other, ..
        }
        | CompactNode::Fraction {
            num: base,
            den: other,
            ..
        }
        | CompactNode::Root {
            index: base,
            radicand: other,
        } => {
            child(base);
            child(other);
        },
        CompactNode::SubSup { base, sub, sup }
        | CompactNode::UnderOver {
            base,
            under: sub,
            over: sup,
            ..
        } => {
            child(base);
            child(sub);
            child(sup);
        },
        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            child(base);
            if pre_sub.is_some() {
                child(pre_sub);
            }
            if pre_sup.is_some() {
                child(pre_sup);
            }
        },
        CompactNode::Nary { sub, sup, body, .. } => {
            if sub.is_some() {
                child(sub);
            }
            if sup.is_some() {
                child(sup);
            }
            child(body);
        },
        CompactNode::Sqrt(content)
        | CompactNode::Accent { base: content, .. }
        | CompactNode::AlignedCell { content, .. }
        | CompactNode::SpannedCell { content, .. }
        | CompactNode::Phantom(content, _)
        | CompactNode::Boxed { content, .. }
        | CompactNode::Actuarial { content, .. }
        | CompactNode::Reflect { content, .. }
        | CompactNode::Cancel { content, .. }
        | CompactNode::Scaled { content, .. }
        | CompactNode::RaiseBox { content, .. }
        | CompactNode::Color { content, .. }
        | CompactNode::MathAtom { content, .. }
        | CompactNode::StructuredOperator { content, .. } => child(content),
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            for id in [display, text, script, script_script] {
                child(id);
            }
        },
    }
    if changed {
        edit.with_mut(|arena, id| *arena.node_mut_in_place(id) = node);
    }
}
