//! Copy-on-write for compact visitor hooks.

use super::{
    AstArena, CompactExpr, CompactNode, Fault, Level, MAX_AST_DEPTH, NodeId, Target, Walk, run,
};
use crate::ast::compact::NodeSpan;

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
    /// Whether the checked graph shares nodes. Descendants may still be
    /// shared even after we have copied the current node.
    shared: bool,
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
/// A dangling child handle or descent past [`Walk::MAX_DEPTH`] makes this
/// walk return an error. Earlier edits are kept.
pub trait CompactMutVisitor {
    /// Validate `expr`, then visit each root with [`walk_compact_expr_mut`].
    fn visit_expr_mut(&mut self, expr: &mut CompactExpr) -> crate::Result<()> {
        walk_compact_expr_mut(self, expr)
    }

    /// Validate the arena and the subtree at `id`, then visit the root in
    /// place. Sharing is determined within this subtree. If it is a tree,
    /// edits are visible to any other references to those nodes.
    fn visit_root_mut(&mut self, arena: &mut AstArena, id: NodeId) -> crate::Result<()> {
        let shared = crate::ast::validate_compact_node(arena, id)?;
        let mut root = CompactEdit {
            arena,
            id,
            shared,
            detach: false,
        };
        run(|level| root.visit(level, self))?;
        arena.check_limits()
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
    let shared = crate::ast::validate_compact_graph(&expr.arena, expr.roots, MAX_AST_DEPTH, None)?;
    run(|level| {
        level.edit_list(v, &mut expr.arena, &mut expr.roots, shared, false);
    })?;
    expr.arena.check_limits()
}

impl Level<'_> {
    /// Return whether the caller needs to write back a new handle.
    fn edit_child<V: CompactMutVisitor + ?Sized>(
        self,
        v: &mut V,
        arena: &mut AstArena,
        id: &mut NodeId,
        shared: bool,
        fenced: bool,
    ) -> bool {
        let Some(node) = arena.try_node(*id) else {
            self.fault(Fault::Handle);
            return false;
        };
        let separator = fenced && matches!(node, CompactNode::Middle(_));
        let mut edit = CompactEdit {
            arena,
            id: *id,
            shared,
            // Fence separators count towards the expansion as metadata,
            // so the graph's child-sharing flag does not cover them.
            detach: shared || separator,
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
        shared: bool,
        fenced: bool,
    ) -> bool {
        if span.is_empty() {
            return false;
        }
        // Snapshot the handles before hooks can append to the arena. Store
        // a new list only if at least one occurrence has been detached.
        let mut ids: smallvec::SmallVec<[NodeId; 8]> = self.list(arena, *span).into();
        let mut changed = false;
        for id in &mut ids {
            changed |= self.edit_child(v, arena, id, shared, fenced);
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
        changed |= level.edit_child(v, edit.arena, id, edit.shared, false);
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
            changed = level.edit_list(v, edit.arena, span, edit.shared, false);
        },
        CompactNode::Fenced { content, .. } => {
            changed = level.edit_list(v, edit.arena, content, edit.shared, true);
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
