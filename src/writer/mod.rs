pub(crate) mod buffer;
pub mod latex;
pub mod limits;
pub mod mathml;
pub mod mtef;
pub mod omml;
mod sizes;
pub mod unicode_math;
pub(crate) mod xml_chars;

use crate::ast::MathExpr;
use crate::ast::SymbolKind;
use crate::ast::arena::AstArena;
use crate::ast::compact::{CompactExpr, CompactNode, NodeId};
use crate::ast::visit::{CompactVisitor, walk_compact_node};
use crate::error::{Config, Diagnostic, DiagnosticKind, Result};
use std::borrow::Cow;

/// Validate a caller-supplied heap tree before a concrete writer recursively
/// compacts or emits it. The configured limit is clamped by the AST validator
/// to the crate-wide safe ceiling.
pub(crate) fn validate_heap_for_write(expr: &MathExpr, config: &Config) -> Result<()> {
    crate::ast::validate_ast_depth_with(expr, config.effective_max_depth())
}

/// Validate a caller-supplied compact tree before a concrete writer or loss
/// diagnostic traversal follows arena references.
pub(crate) fn validate_compact_for_write(expr: &CompactExpr, config: &Config) -> Result<()> {
    crate::ast::validate_compact_for_write(&expr.arena, expr.roots, config.effective_max_depth())
}

/// Validate a compact tree known to come from a parser or an already checked
/// conversion result. This follows only reachable nodes; public direct writer
/// calls use [`validate_compact_for_write`] because their arena may have been
/// edited or assembled from foreign handles.
pub(crate) fn validate_compact_trusted(expr: &CompactExpr, config: &Config) -> Result<()> {
    crate::ast::validate_compact_depth_with(&expr.arena, expr.roots, config.effective_max_depth())
}

/// Validate a caller-owned tree before preparing its leading scripts. The
/// common leaf path borrows the caller's arena, while public edited trees with
/// an implicit empty-base script receive one owned normalized copy.
pub(crate) fn prepare_leading_scripts<'a>(
    expr: &'a CompactExpr,
    config: &Config,
) -> Result<Cow<'a, CompactExpr>> {
    validate_compact_for_write(expr, config)?;
    prepare_leading_scripts_trusted(expr, config)
}

/// Prepare a compact tree that was already validated by a parser or by the
/// containing conversion operation. This avoids a second full arena graph
/// walk on bounded writer hot paths while retaining the transformed-depth
/// check after a rare leading-script rewrite.
pub(crate) fn prepare_leading_scripts_trusted<'a>(
    expr: &'a CompactExpr,
    config: &Config,
) -> Result<Cow<'a, CompactExpr>> {
    if !crate::ast::normalize::compact_has_empty_base_script(expr) {
        return Ok(Cow::Borrowed(expr));
    }
    let mut normalized = expr.clone();
    normalize_leading_scripts_for_write(&mut normalized, config)?;
    Ok(Cow::Owned(normalized))
}

/// The tree with the `\Arrowvert` delimiter (U+2225, see
/// `latex::parse::ARROWVERT_DOUBLE`) as the double bar U+2016 that it is in
/// every format but LaTeX. Those formats have no way to tell the two apart
/// (TeX's larger `\Arrowvert` is only wider), and read U+2225 as the
/// relation `\parallel`. A U+2225 that is no delimiter stays.
pub(crate) fn arrowvert_as_double_bar(expr: &CompactExpr) -> Cow<'_, CompactExpr> {
    if !expr.arena.strings_contain('\u{2225}') {
        return Cow::Borrowed(expr);
    }
    let arena = &expr.arena;
    let is_arrowvert = |sid| is_arrowvert_in(arena, sid);
    let delimiter = |node: &CompactNode| match *node {
        CompactNode::Fenced { open, close, .. } => is_arrowvert(open) || is_arrowvert(close),
        CompactNode::Middle(sid)
        | CompactNode::Symbol(SymbolKind::Fence | SymbolKind::Open | SymbolKind::Close, sid) => {
            is_arrowvert(sid)
        },
        _ => false,
    };
    if !arena.nodes().iter().any(delimiter) {
        return Cow::Borrowed(expr);
    }
    let mut expr = expr.clone();
    let double_bar = expr.arena.push_str("\u{2016}");
    for index in 0..expr.arena.nodes().len() {
        let arena = &expr.arena;
        let swap = |sid| {
            if is_arrowvert_in(arena, sid) {
                double_bar
            } else {
                sid
            }
        };
        let node = match arena.nodes()[index] {
            CompactNode::Fenced {
                open,
                close,
                content,
            } => CompactNode::Fenced {
                open: swap(open),
                close: swap(close),
                content,
            },
            CompactNode::Middle(sid) => CompactNode::Middle(swap(sid)),
            CompactNode::Symbol(
                kind @ (SymbolKind::Fence | SymbolKind::Open | SymbolKind::Close),
                sid,
            ) => CompactNode::Symbol(kind, swap(sid)),
            _ => continue,
        };
        expr.arena.nodes_mut()[index] = node;
    }
    Cow::Owned(expr)
}

/// Whether a heap tree holds the `\Arrowvert` delimiter, which only the
/// compact route rewrites (see [`arrowvert_as_double_bar`]): the heap
/// writers take that route for it.
pub(crate) fn math_expr_has_arrowvert(expr: &MathExpr) -> bool {
    use crate::ast::MathNode;
    struct Finder(bool);
    impl crate::ast::visit::Visitor for Finder {
        fn visit_node(&mut self, node: &MathNode) {
            if self.0 {
                return;
            }
            self.0 = match node {
                MathNode::Fenced { open, close, .. } => open == "\u{2225}" || close == "\u{2225}",
                MathNode::Symbol(
                    SymbolKind::Fence | SymbolKind::Open | SymbolKind::Close,
                    text,
                ) => text == "\u{2225}",
                _ => false,
            };
            crate::ast::visit::walk_node(self, node);
        }

        fn visit_fenced_separator(&mut self, separator: &str) {
            self.0 |= separator == "\u{2225}";
        }
    }
    let mut finder = Finder(false);
    crate::ast::visit::Visitor::visit_expr(&mut finder, expr);
    finder.0
}

/// Checked: the scan covers every node, reachable or not, and a caller's
/// arena may hold an unreachable node with another arena's string handle.
fn is_arrowvert_in(arena: &AstArena, sid: crate::ast::compact::StrId) -> bool {
    arena.try_str_val(sid) == Some("\u{2225}")
}

/// Attaching a script can wrap a previously independent subtree. Check the
/// transformed depth against the caller's configured limit.
fn normalize_leading_scripts_for_write(expr: &mut CompactExpr, config: &Config) -> Result<()> {
    crate::ast::normalize::normalize_compact_expr_leading_scripts(expr)?;
    validate_compact_trusted(expr, config)
}

/// The contents of a table cell after an environment-provided style marker.
fn cell_after_style<'a>(arena: &'a AstArena, cell: &'a NodeId, marker: u8) -> Option<&'a [NodeId]> {
    let (_, nodes) = arena.table_cell_parts(cell);
    match nodes.split_first() {
        None => Some(nodes),
        Some((&first, rest)) if matches!(*arena.node(first), CompactNode::StyleSwitch(value) if value == marker) => {
            Some(rest)
        },
        _ => None,
    }
}

/// The alignment of an occupied logical slot when projecting to a format
/// with a single alignment per matrix or per column.
fn effective_cell_alignment(
    arena: &AstArena,
    id: NodeId,
    declared: crate::ast::ColumnAlign,
) -> Option<crate::ast::ColumnAlign> {
    match *arena.node(id) {
        CompactNode::AlignedCell { alignment, .. } | CompactNode::SpannedCell { alignment, .. } => {
            Some(alignment)
        },
        // A bare empty slot has no aligned content. A whole-cell wrapper
        // above still contributes an explicit alignment even if it is empty.
        CompactNode::Row(span) if span.is_empty() => None,
        _ => Some(declared),
    }
}

/// Walk a compact expression and collect a `Warning` for every node the target
/// writer cannot represent, using a per-format `classify` closure that returns
/// the warning message for a lossy node (or `None`). Shared by the format
/// writers so AST→format data loss is reported consistently (see
/// `write_compact_with_diagnostics`).
pub(crate) fn collect_loss_diagnostics<F>(
    expr: &CompactExpr,
    classify: F,
) -> Result<Vec<Diagnostic>>
where
    F: Fn(&AstArena, &CompactNode) -> Option<String>,
{
    struct LossVisitor<F> {
        diagnostics: Vec<Diagnostic>,
        classify: F,
        error: Option<crate::error::Error>,
    }
    impl<F: Fn(&AstArena, &CompactNode) -> Option<String>> CompactVisitor for LossVisitor<F> {
        fn visit_node(&mut self, arena: &AstArena, id: NodeId) {
            if self.error.is_some() {
                return;
            }
            if let Err(error) = crate::error::request_checkpoint(1) {
                self.error = Some(error);
                return;
            }
            if let Some(message) = (self.classify)(arena, arena.node(id)) {
                self.diagnostics.push(Diagnostic {
                    kind: DiagnosticKind::Warning,
                    message,
                    span: None,
                });
            }
            walk_compact_node(self, arena, id);
        }
    }
    let mut visitor = LossVisitor {
        diagnostics: Vec::new(),
        classify,
        error: None,
    };
    visitor.visit_expr(expr);
    match visitor.error {
        Some(error) => Err(error),
        None => Ok(visitor.diagnostics),
    }
}

/// Trait for serializing the shared AST into a math format.
pub trait Writer {
    fn write(expr: &MathExpr, config: &Config) -> Result<String>;

    /// Write from compact arena representation. The default validates the
    /// arena before bridging via `to_math_expr()`; migrated writers override
    /// this to read directly from the arena.
    fn write_compact(expr: &CompactExpr, config: &Config) -> Result<String> {
        validate_compact_for_write(expr, config)?;
        let math_expr = expr.to_math_expr();
        Self::write(&math_expr, config)
    }

    /// Write from compact representation, also returning any diagnostics for
    /// information lost in the conversion (e.g. a lossy target format dropping
    /// decoration). The default reports no loss; formats with silent drops
    /// (notably MTEF) override this so callers can detect data loss.
    fn write_compact_with_diagnostics(
        expr: &CompactExpr,
        config: &Config,
    ) -> Result<(String, Vec<Diagnostic>)> {
        Ok((Self::write_compact(expr, config)?, Vec::new()))
    }
}
