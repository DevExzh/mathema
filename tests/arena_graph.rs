//! Regression tests for graphs constructed entirely via the public API.
use mathema::ast::normalize::{normalize_compact_expr, normalize_expr};
use mathema::ast::visit::{self, CompactMutVisitor, CompactVisitor, MutVisitor, Visitor};
use mathema::ast::{DisplayStyle, NodeAttrs, validate_compact_depth};
use mathema::error::CompactParseResult;
use mathema::writer::{
    Writer, latex::LatexWriter, mathml::MathmlWriter, mtef::MtefWriter, omml::OmmlWriter,
    unicode_math::UnicodeMathWriter,
};
use mathema::{
    AstArena, CompactExpr, CompactNode, Config, Error, Format, LimitKind, MathExpr, MathNode,
    NodeId, NodeSpan, RequestControl, Result,
};

fn single(arena: &mut AstArena, root: NodeId) -> NodeSpan {
    arena.push_children(&[root]).unwrap()
}

fn cycle() -> CompactExpr {
    let mut arena = AstArena::new();
    let id = arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
    let roots = single(&mut arena, id);
    *arena.node_mut(id) = CompactNode::Row(roots);
    CompactExpr::new(arena, roots, DisplayStyle::Inline)
}

fn invalid() -> CompactExpr {
    let mut arena = AstArena::new();
    let id = arena.push_node(CompactNode::Sqrt(NodeId::NONE));
    let roots = single(&mut arena, id);
    CompactExpr::new(arena, roots, DisplayStyle::Inline)
}

fn doubled(depth: usize) -> CompactExpr {
    let mut arena = AstArena::new();
    let text = arena.push_str("x");
    let mut id = arena.push_node(CompactNode::Identifier(text));
    for _ in 0..depth {
        let children = arena.push_children(&[id, id]).unwrap();
        id = arena.push_node(CompactNode::Row(children));
    }
    let roots = single(&mut arena, id);
    CompactExpr::new(arena, roots, DisplayStyle::Inline)
}

#[test]
fn self_row() {
    let mut expr = cycle();
    let id = expr.arena.children(expr.roots)[0];
    assert!(expr.arena.add_attrs(id, &NodeAttrs::stretched()).is_err());
}

#[test]
fn missing_child() {
    assert!(invalid().to_math_expr().is_err());
}

#[test]
fn exponential() {
    let expr = doubled(64);
    assert!(validate_compact_depth(&expr.arena, expr.roots).is_err());
}

#[test]
fn a_live_walk_cannot_be_redirected_to_an_unchecked_subtree() {
    struct Redirect<'a>(&'a AstArena, NodeId);
    impl CompactVisitor for Redirect<'_> {
        fn visit_node(&mut self, _: &AstArena, _: NodeId, walk: visit::Walk<'_>) {
            struct NoChildren;
            impl CompactVisitor for NoChildren {
                fn visit_node(&mut self, _: &AstArena, _: NodeId, _: visit::Walk<'_>) {
                    panic!("walk descended into an unchecked subtree");
                }
            }
            visit::walk_compact_node(&mut NoChildren, self.0, self.1, walk);
        }
    }

    let mut dag = doubled(24);
    let root = dag.arena.children(dag.roots)[0];
    let mut safe = dag.clone();
    *safe.arena.node_mut(root) = CompactNode::Newline;
    // Same handle in another arena.
    assert!(matches!(
        Redirect(&dag.arena, root).visit_expr(&safe),
        Err(Error::Unsupported(_))
    ));
    // The checked root is a leaf. The same arena contains an unrelated DAG.
    let leaf = dag.arena.push_node(CompactNode::Newline);
    assert!(matches!(
        Redirect(&dag.arena, root).visit_root(&dag.arena, leaf),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn small_stack_drop() {
    std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(|| {
            // A lone `MathNode` drops recursively; its owner does not.
            let deep = || {
                let mut node = MathNode::LineBreak;
                for i in 0..100_000 {
                    node = if i % 2 == 0 {
                        MathNode::Sqrt(Box::new(node))
                    } else {
                        MathNode::Row(vec![MathNode::Number("1".into()), node])
                    };
                }
                node
            };
            drop(MathExpr::inline(vec![deep(), deep()]));
            deep().drop_iteratively();
        })
        .unwrap()
        .join()
        .unwrap();
}

struct Walk;
impl Visitor for Walk {}
impl MutVisitor for Walk {}
impl CompactVisitor for Walk {}
impl CompactMutVisitor for Walk {}

// Bound each call independently. An incremental per-reference walk would
// hit Work on the doubled graph instead of detecting expansion arithmetically.
fn rejected<T>(call: impl FnOnce() -> Result<T>) {
    let result = RequestControl::with_max_work(1024).scope(call);
    match result {
        Err(Error::Unsupported(message)) if message.contains("invalid compact AST") => (),
        Err(Error::LimitExceeded {
            kind: LimitKind::Nodes | LimitKind::Depth,
            ..
        }) => (),
        Err(e) => panic!("unexpected error {e}"),
        Ok(_) => panic!("accepted an invalid graph"),
    }
}

const FORMATS: [Format; 5] = [
    Format::LaTeX,
    Format::MathML,
    Format::Omml,
    Format::Mtef,
    Format::UnicodeMath,
];

fn bad_graphs() -> Vec<CompactExpr> {
    let mut foreign = AstArena::new();
    foreign.push_node(CompactNode::Newline);
    let bad = foreign.push_node(CompactNode::Newline);
    let text = foreign.push_str("x");
    let outside = foreign.push_children(&[bad, bad]).unwrap();
    let mut cases = vec![cycle(), invalid(), doubled(64)];
    for node in [
        CompactNode::Sqrt(bad),
        CompactNode::Identifier(text),
        CompactNode::Row(outside),
        CompactNode::undefined_command(text, NodeSpan::EMPTY),
    ] {
        let mut expr = invalid();
        let id = expr.arena.children(expr.roots)[0];
        *expr.arena.node_mut(id) = node;
        cases.push(expr);
    }
    cases
}

#[test]
fn every_traversal_rejects_before_expansion() {
    for expr in bad_graphs() {
        let id = expr.arena.children(expr.roots)[0];
        rejected(|| validate_compact_depth(&expr.arena, expr.roots));
        rejected(|| expr.to_math_expr());
        rejected(|| CompactParseResult::new(expr.clone()).to_parse_result());
        let mut copy = expr.clone();
        // `add_attrs` follows only lists and cells. On a bad one it changes
        // nothing; elsewhere it ends after visiting each node once.
        if copy.arena.add_attrs(id, &NodeAttrs::stretched()).is_err() {
            assert!(!copy.arena.has_attrs());
        }
        let mut copy = expr.clone();
        rejected(|| normalize_compact_expr(&mut copy));
        assert_eq!(copy.roots, expr.roots);
        rejected(|| CompactVisitor::visit_expr(&mut Walk, &expr));
        rejected(|| CompactVisitor::visit_root(&mut Walk, &expr.arena, id));
        rejected(|| CompactMutVisitor::visit_root_mut(&mut Walk, &mut copy.arena, id));
        rejected(|| CompactMutVisitor::visit_expr_mut(&mut Walk, &mut copy));
        rejected(|| visit::walk_compact_expr(&mut Walk, &expr));
        rejected(|| visit::walk_compact_expr_mut(&mut Walk, &mut copy));
    }
}

#[test]
fn direct_writers_check_before_lowering_and_diagnostics() {
    let cfg = &Config::default();
    let limits = &mathema::OutputLimits::default();
    for bad in bad_graphs() {
        let expr = &bad;
        for format in FORMATS {
            rejected(|| mathema::write_compact_expr(expr, format, cfg));
            rejected(|| mathema::write_compact_expr_with_diagnostics(expr, format, cfg));
        }
        macro_rules! writers {
            ($($writer:ty),*) => {$(
                rejected(|| <$writer>::write_compact(expr, cfg));
                rejected(|| <$writer>::write_compact_with_diagnostics(expr, cfg));
                rejected(|| <$writer>::write_compact_with_limits(expr, cfg, limits));
                rejected(|| <$writer>::write_compact_with_diagnostics_and_limits(expr, cfg, limits));
            )*};
        }
        writers!(LatexWriter, MathmlWriter, OmmlWriter, UnicodeMathWriter);
        rejected(|| MathmlWriter::write_with_options(expr, cfg, &Default::default()));
        rejected(|| OmmlWriter::write_with_options(expr, cfg, &Default::default()));
        rejected(|| {
            OmmlWriter::write_paragraph(
                &mathema::OmmlParagraph::new(vec![expr.clone()]),
                cfg,
                &Default::default(),
            )
        });
        let opts = &mathema::MtefWriteOptions::default();
        rejected(|| MtefWriter::write_bytes(expr, cfg, opts));
        rejected(|| MtefWriter::write_bytes_with_diagnostics(expr, cfg, opts));
        rejected(|| MtefWriter::write_bytes_with_limits(expr, cfg, opts, limits));
        rejected(|| MtefWriter::write_bytes_with_diagnostics_and_limits(expr, cfg, opts, limits));
        rejected(|| MtefWriter::write_compact_with_limits(expr, cfg, opts, limits));
        rejected(|| MtefWriter::write_compact_with_diagnostics_and_limits(expr, cfg, opts, limits));
        let control = &RequestControl::with_max_work(1024);
        rejected(|| MtefWriter::write_compact_with_control(expr, cfg, opts, limits, control));
        rejected(|| MtefWriter::write_bytes_with_control(expr, cfg, opts, limits, control));
    }
}

#[cfg(feature = "render")]
#[test]
#[allow(deprecated)]
fn layout_and_render_check_before_following_handles() {
    use mathema::render::{arena::LayoutArena, layout::LayoutBuilder, style::MathStyle, *};
    let options = &RenderOptions::default();
    let svg = &SvgOptions::default();
    let limits = &SvgLimits::default();
    let arena = &mut LayoutArena::new();
    for bad in bad_graphs() {
        let expr = &bad;
        let id = expr.arena.children(expr.roots)[0];
        rejected(|| spacing::classify_node_c(&expr.arena, id));
        rejected(|| LayoutBuilder::new(MathStyle::Text, options).layout(arena, expr));
        rejected(|| prepare_render_compact(expr, options));
        rejected(|| render_to_svg_compact_with_options(expr, svg));
        rejected(|| render_to_svg_compact_with_options_and_limits(expr, svg, limits));
        rejected(|| render_to_svg_text_compact_with_options(expr, svg));
        rejected(|| render_to_svg_compact(expr, options));
        rejected(|| render_to_svg_compact_with_limits(expr, options, limits));
        rejected(|| render_to_svg_compact_with_diagnostics(expr, options));
        rejected(|| render_to_svg_compact_arena(expr, options, arena));
        rejected(|| render_to_svg_text_compact(expr, options));
        rejected(|| render_to_svg_text_compact_with_limits(expr, options, limits));
        rejected(|| render_to_svg_text_compact_with_diagnostics(expr, options));
        rejected(|| render_to_svg_text_compact_arena(expr, options, arena));
        rejected(|| render_to_svg_standalone_compact(expr, options));
        rejected(|| render_to_svg_standalone_compact_with_limits(expr, options, limits));
        rejected(|| render_to_svg_standalone_compact_with_diagnostics(expr, options));
        rejected(|| render_to_svg_standalone_compact_arena(expr, options, arena));
        rejected(|| mathema::write_compact_expr(expr, Format::Svg, &Config::default()));
        rejected(|| {
            mathema::write_compact_expr_with_diagnostics(expr, Format::Svg, &Config::default())
        });
        #[cfg(feature = "raster")]
        {
            use raster::*;
            let options = &RasterOptions::default();
            let limits = &RasterLimits::default();
            let request = &RasterRequestLimits::default();
            rejected(|| render_to_image_compact(expr, options));
            rejected(|| render_to_image_compact_with_limits(expr, options, limits));
            rejected(|| render_to_image_compact_with_request_limits(expr, options, request));
            rejected(|| render_to_image_compact_with_diagnostics(expr, options));
            rejected(|| render_to_image_compact_with_diagnostics_and_limits(expr, options, limits));
            rejected(|| {
                render_to_image_compact_with_diagnostics_and_request_limits(expr, options, request)
            });
        }
    }
}

#[test]
fn cached_checks_respect_per_call_limits_roots_and_edits() {
    let mut expr = doubled(4); // 31 occurrences in 5 stored nodes.
    let cfg = Config::default();
    let write =
        |expr: &CompactExpr, n| MathmlWriter::write_compact(expr, &cfg.with_max_nodes(Some(n)));
    assert!(write(&expr, 31).is_ok());
    assert!(matches!(
        write(&expr, 30),
        Err(Error::LimitExceeded {
            kind: LimitKind::Nodes,
            limit: 30,
            ..
        })
    ));
    // 5 stored nodes, 8 handles: 18 occurrences beyond the stored size.
    assert!(matches!(
        RequestControl::with_max_work(17).scope(|| expr.to_math_expr()),
        Err(Error::LimitExceeded {
            kind: LimitKind::Work,
            ..
        })
    ));
    let id = expr.arena.children(expr.roots)[0];
    expr.roots = expr.arena.push_children(&[id, id]).unwrap();
    assert!(write(&expr, 62).is_ok());
    assert!(write(&expr, 61).is_err());
    expr.roots = single(&mut expr.arena, id);
    assert!(expr.to_math_expr().is_ok());

    let mut edited = expr.clone();
    *edited.arena.try_node_mut_in_place(id).unwrap() = CompactNode::Sqrt(id);
    rejected(|| edited.to_math_expr());
    let mut appended = expr.clone();
    appended.arena.push_node(CompactNode::Sqrt(NodeId::NONE));
    rejected(|| appended.to_math_expr());
    *expr.arena.node_mut(id) = CompactNode::Row(expr.roots);
    rejected(|| expr.to_math_expr());
}

#[test]
fn invalid_root_spans_and_direct_handles() {
    let mut expr = doubled(1);
    expr.roots = doubled(10).roots;
    rejected(|| expr.to_math_expr());
    rejected(|| normalize_compact_expr(&mut expr));
    rejected(|| expr.arena.add_attrs(NodeId::NONE, &NodeAttrs::default()));
    assert!(expr.arena.undefined_command(NodeId::NONE).is_none());
    assert!(expr.arena.try_node_mut(NodeId::NONE).is_none());
    let mut a = AstArena::new();
    let id = a.push_node(CompactNode::Sqrt(NodeId::NONE));
    let roots = a.push_children(&[NodeId::NONE, id]).unwrap();
    rejected(|| validate_compact_depth(&a, roots));
}

#[test]
fn a_mutable_walk_that_makes_a_cycle_ends() {
    // Each edit points the node at the root, so the walk follows a cycle it
    // made itself. It stops after `Walk::MAX_DEPTH` levels with a depth
    // error, and the next checked call rejects the cycle.
    struct MakeCycle(NodeId, usize);
    impl CompactMutVisitor for MakeCycle {
        fn visit_node_mut(&mut self, edit: &mut visit::CompactEdit<'_>, walk: visit::Walk<'_>) {
            self.1 += 1;
            edit.with_mut(|arena, id| *arena.node_mut(id) = CompactNode::Sqrt(self.0));
            visit::walk_compact_node_mut(self, edit, walk);
        }
    }
    let mut expr = doubled(3);
    let id = expr.arena.children(expr.roots)[0];
    let mut cycle = MakeCycle(id, 0);
    walk_too_deep(cycle.visit_root_mut(&mut expr.arena, id));
    assert_eq!(cycle.1, visit::Walk::MAX_DEPTH + 1);
    rejected(|| validate_compact_depth(&expr.arena, expr.roots));
}

#[test]
fn an_edit_cannot_expand_a_previously_unreachable_graph_without_limit() {
    struct Attach(NodeId, usize);
    impl CompactMutVisitor for Attach {
        fn visit_node_mut(&mut self, edit: &mut visit::CompactEdit<'_>, walk: visit::Walk<'_>) {
            if self.1 == 0 {
                edit.with_mut(|arena, id| *arena.node_mut(id) = CompactNode::Sqrt(self.0));
            }
            self.1 += 1;
            visit::walk_compact_node_mut(self, edit, walk);
        }
    }
    let mut expr = doubled(20);
    let mut attach = Attach(expr.arena.children(expr.roots)[0], 0);
    let leaf = expr.arena.push_node(CompactNode::Newline);
    assert!(matches!(
        attach.visit_root_mut(&mut expr.arena, leaf),
        Err(Error::LimitExceeded {
            kind: LimitKind::Nodes,
            limit: 1_000_000,
            ..
        })
    ));
    assert_eq!(attach.1, 1_000_000);

    let mut arena = AstArena::new();
    let text = arena.push_str(&"x".repeat(1 << 16));
    let word = arena.push_node(CompactNode::Identifier(text));
    let list = arena.push_children(&[word; 65]).unwrap();
    let row = arena.push_node(CompactNode::Row(list));
    let leaf = arena.push_node(CompactNode::Newline);
    let roots = single(&mut arena, leaf);
    let mut expr = CompactExpr::new(arena, roots, DisplayStyle::Inline);
    let mut attach = Attach(row, 0);
    assert!(matches!(
        attach.visit_expr_mut(&mut expr),
        Err(Error::InputTooLarge { .. })
    ));
    assert_eq!(attach.1, 2 + 64); // leaf, row and 4 MiB of text
}

#[track_caller]
fn walk_too_deep(result: Result<()>) {
    match result {
        Err(Error::LimitExceeded {
            kind: LimitKind::Depth,
            limit,
            ..
        }) => assert_eq!(limit, visit::Walk::MAX_DEPTH),
        other => panic!("expected a depth error, got {other:?}"),
    }
}

/// A heap edit that wraps each node it visits in one more `Sqrt`, so the
/// walk always finds a deeper child: it must end with a depth error, after
/// visiting the rest of the tree.
#[test]
fn every_mutable_walk_that_deepens_the_tree_reports_it() {
    struct Deepen(usize);
    impl MutVisitor for Deepen {
        fn visit_node_mut(&mut self, node: &mut MathNode, walk: visit::Walk<'_>) {
            self.0 += 1;
            let inner = std::mem::replace(node, MathNode::LineBreak);
            *node = MathNode::Sqrt(Box::new(MathNode::Sqrt(Box::new(inner))));
            visit::walk_node_mut(self, node, walk);
        }
    }
    let one = || MathNode::Number("1".into());
    let mut expr = MathExpr::inline(vec![one(), one()]);
    let mut deepen = Deepen(0);
    walk_too_deep(deepen.visit_expr_mut(&mut expr));
    // Both roots were walked to the limit.
    assert_eq!(deepen.0, 2 * (visit::Walk::MAX_DEPTH + 1));
    let mut node = one();
    walk_too_deep(Deepen(0).visit_root_mut(&mut node));

    // The compact walk: each visited node gets a fresh child.
    struct DeepenCompact;
    impl CompactMutVisitor for DeepenCompact {
        fn visit_node_mut(&mut self, edit: &mut visit::CompactEdit<'_>, walk: visit::Walk<'_>) {
            edit.with_mut(|arena, id| {
                let text = arena.push_str("1");
                let child = arena.push_node(CompactNode::Number(text));
                *arena.node_mut(id) = CompactNode::Sqrt(child);
            });
            visit::walk_compact_node_mut(self, edit, walk);
        }
    }
    let mut expr = doubled(2);
    walk_too_deep(DeepenCompact.visit_expr_mut(&mut expr));
    let mut expr = doubled(2);
    let id = expr.arena.children(expr.roots)[0];
    walk_too_deep(DeepenCompact.visit_root_mut(&mut expr.arena, id));

    // A read-only walk cannot deepen a tree, but a nested walk that does
    // reports through its own entry point, and the outer one is unaffected.
    struct Outer(usize);
    impl Visitor for Outer {
        fn visit_node(&mut self, node: &MathNode, walk: visit::Walk<'_>) {
            self.0 += 1;
            walk_too_deep(Deepen(0).visit_root_mut(&mut node.clone()));
            visit::walk_node(self, node, walk);
        }
    }
    impl CompactVisitor for Outer {
        fn visit_node(&mut self, arena: &AstArena, id: NodeId, walk: visit::Walk<'_>) {
            self.0 += 1;
            let mut copy = arena.clone();
            walk_too_deep(DeepenCompact.visit_root_mut(&mut copy, id));
            visit::walk_compact_node(self, arena, id, walk);
        }
    }
    let parsed = mathema::from_latex(r"\frac{a}{b}").unwrap();
    let mut outer = Outer(0);
    Visitor::visit_expr(&mut outer, &parsed.expr()).unwrap();
    assert_eq!(outer.0, 3);
    let mut outer = Outer(0);
    CompactVisitor::visit_expr(&mut outer, parsed.compact_expr()).unwrap();
    assert_eq!(outer.0, 3);
}

#[test]
fn a_mutable_walk_that_leaves_a_dangling_handle_reports_it() {
    struct Dangle;
    impl CompactMutVisitor for Dangle {
        fn visit_node_mut(&mut self, edit: &mut visit::CompactEdit<'_>, walk: visit::Walk<'_>) {
            if let CompactNode::Row(span) = *edit.node() {
                // The first child now names a node past the end of the arena.
                let mut ids = edit.arena().children(span).to_vec();
                let far = doubled(12);
                ids[0] = far.arena.children(far.roots)[0];
                edit.with_mut(|arena, id| {
                    let span = arena.push_children(&ids).unwrap();
                    *arena.node_mut(id) = CompactNode::Row(span);
                });
            }
            visit::walk_compact_node_mut(self, edit, walk);
        }
    }
    let mut expr = doubled(1);
    let id = expr.arena.children(expr.roots)[0];
    match Dangle.visit_root_mut(&mut expr.arena, id) {
        Err(Error::Unsupported(message)) => assert!(message.contains("invalid compact AST")),
        other => panic!("expected an invalid-handle error, got {other:?}"),
    }
}

#[test]
fn sharing_keeps_each_occurrence_independent_during_rewrites() {
    let mut arena = AstArena::new();
    let a = arena.push_str("1");
    let b = arena.push_str("2");
    let a = arena.push_node(CompactNode::Number(a));
    let b = arena.push_node(CompactNode::Number(b));
    let roots = arena.push_children(&[a, b, a]).unwrap();
    let mut expr = CompactExpr::new(arena, roots, DisplayStyle::Inline);
    let mut heap = expr.to_math_expr().unwrap();
    normalize_expr(&mut heap).unwrap();
    normalize_compact_expr(&mut expr).unwrap();
    assert_eq!(expr.to_math_expr().unwrap(), heap);
}

#[test]
fn unreachable_script_base_is_never_expanded() {
    let mut expr = doubled(64);
    let root = expr.arena.children(expr.roots)[0];
    let mut leaf = root;
    while let CompactNode::Row(span) = expr.arena.node(leaf) {
        leaf = expr.arena.children(*span)[0];
    }
    *expr.arena.node_mut(leaf) = CompactNode::Row(NodeSpan::EMPTY);
    expr.arena.push_node(CompactNode::subscript(root, leaf));
    expr.roots = single(&mut expr.arena, leaf);
    RequestControl::with_max_work(1024)
        .scope(|| MathmlWriter::write_compact(&expr, &Config::default()))
        .unwrap();
}

#[test]
fn interned_payloads_are_bounded_too() {
    let mut arena = AstArena::new();
    let sid = arena.push_str(&"x".repeat(1 << 16));
    let id = arena.push_node(CompactNode::Identifier(sid));
    let roots = arena.push_children(&[id; 1000]).unwrap();
    let mut expr = CompactExpr::new(arena, roots, DisplayStyle::Inline);
    assert!(matches!(
        expr.to_math_expr(),
        Err(Error::InputTooLarge { .. })
    ));
    assert!(matches!(
        CompactMutVisitor::visit_expr_mut(&mut Walk, &mut expr),
        Err(Error::InputTooLarge { .. })
    ));
    assert_eq!(expr.arena.node_count(), 1);
    let row = expr.arena.push_node(CompactNode::Row(roots));
    assert!(matches!(
        CompactMutVisitor::visit_root_mut(&mut Walk, &mut expr.arena, row),
        Err(Error::InputTooLarge { .. })
    ));
    assert_eq!(expr.arena.node_count(), 2);
}

#[test]
fn unit_fractions_and_macros_make_fresh_nodes_for_each_occurrence() {
    #[derive(Default)]
    struct Unique(std::collections::HashSet<NodeId>);
    impl CompactVisitor for Unique {
        fn visit_node(&mut self, arena: &AstArena, id: NodeId, walk: visit::Walk<'_>) {
            assert!(self.0.insert(id), "reused {id:?}");
            visit::walk_compact_node(self, arena, id, walk);
        }
    }
    for input in [
        r"\pu{1 kJ//\pu{2 mol//s}}",
        r"\newcommand{\twice}[1]{#1+#1}\twice{\sqrt{x}}",
        r"\frac{{{1}2}}{x}",
    ] {
        let mut expr = mathema::from_latex(input).unwrap().compact_expr().clone();
        Unique::default().visit_expr(&expr).unwrap();
        normalize_compact_expr(&mut expr).unwrap();
        Unique::default().visit_expr(&expr).unwrap();
    }
}

#[test]
fn deep_heap_rejected_and_dropped_on_a_small_stack() {
    std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(|| {
            use mathema::ast::{ColumnAlign, FencedItem};
            let mut node = MathNode::LineBreak;
            for i in 0..50_000 {
                node = match i % 5 {
                    0 => MathNode::Row(vec![node]),
                    1 => MathNode::Sqrt(Box::new(node)),
                    2 => MathNode::fenced("(".into(), ")".into(), vec![FencedItem::Element(node)]),
                    3 => MathNode::array(
                        vec![ColumnAlign::Center],
                        vec![vec![vec![node]]],
                        None,
                        false,
                    ),
                    _ => MathNode::undefined_command("\\foo".into(), vec![vec![node]]),
                };
            }
            let mut expr = MathExpr::inline(vec![node]);
            rejected(|| mathema::ast::validate_ast_depth(&expr));
            rejected(|| CompactExpr::from_math_expr(&expr));
            rejected(|| Visitor::visit_expr(&mut Walk, &expr));
            rejected(|| MutVisitor::visit_expr_mut(&mut Walk, &mut expr));
            rejected(|| normalize_expr(&mut expr));
            for format in FORMATS {
                rejected(|| mathema::write_expr(&expr, format, &Config::default()));
                rejected(|| {
                    mathema::write_expr_with_diagnostics(&expr, format, &Config::default())
                });
            }
            #[cfg(feature = "render")]
            {
                use mathema::render::{self, style::MathStyle};
                let opts = &render::RenderOptions::default();
                rejected(|| render::spacing::classify_node(&expr.nodes[0]));
                rejected(|| render::layout::layout_expr(&expr, MathStyle::Display, opts));
                rejected(|| render::prepare_render(&expr, opts));
                rejected(|| render::render_to_svg_text(&expr, opts));
                rejected(|| render::render_to_svg_standalone(&expr, opts));
            }
            #[cfg(feature = "raster")]
            rejected(|| mathema::render_to_image(&expr, &Default::default()));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[cfg(feature = "render")]
#[test]
fn stacked_relation_scripts_classify_in_bounded_work() {
    use mathema::render::spacing::{AtomType, classify_node, classify_node_c};
    let mut base = MathNode::Symbol(mathema::ast::SymbolKind::Relation, "=".into());
    for _ in 0..48 {
        base = MathNode::overscript(base, MathNode::Number("1".into()), false);
        base = MathNode::subscript(base, MathNode::Number("2".into()));
    }
    assert_eq!(classify_node(&base).unwrap(), AtomType::Rel);
    let expr = CompactExpr::from_math_expr(&MathExpr::inline(vec![base])).unwrap();
    assert_eq!(
        classify_node_c(&expr.arena, expr.arena.children(expr.roots)[0]).unwrap(),
        AtomType::Rel
    );
}

#[cfg(feature = "serde")]
#[test]
fn serde_checks_raw_nodes_and_wrapped_expressions() {
    use mathema::ast::ColumnAlign;
    let mut node = MathNode::LineBreak;
    for _ in 0..50_000 {
        node = MathNode::Sqrt(Box::new(node));
    }
    assert!(serde_json::to_vec(&node).is_err());
    assert!(serde_json::to_vec(&MathExpr::inline(vec![node])).is_err());

    let cell = MathNode::spanned_cell(
        ColumnAlign::Left,
        u16::MAX,
        vec![],
        vec![],
        MathNode::LineBreak,
    );
    let json = serde_json::json!({"Array": {"columns": [], "rows": [[[cell]], [[]]], "arraystretch": null, "add_jot": false}});
    assert!(serde_json::from_value::<MathNode>(json.clone()).is_err());
    let doc = serde_json::json!({"display":"Inline", "nodes":[json]}).to_string();
    assert!(serde_json::from_str::<MathExpr>(&doc).is_err());
    assert!(
        Config::default()
            .deserialize_ast_slice(doc.as_bytes(), serde_json::from_slice::<MathExpr>)
            .is_err()
    );
}

#[test]
fn reader_span_padding_is_intentionally_shared() {
    let latex = mathema::from_latex(r"\begin{array}{ccc}\multicolumn{3}{l}{x}\end{array}").unwrap();
    let xml = mathema::from_mathml(
        r#"<math><mtable><mtr><mtd columnspan="3"><mi>x</mi></mtd></mtr></mtable></math>"#,
    )
    .unwrap();
    for parsed in [latex, xml] {
        let mut expr = parsed.compact_expr().clone();
        let root = expr.arena.children(expr.roots)[0];
        let CompactNode::Array { cells, .. } = *expr.arena.node(root) else {
            panic!("expected a table")
        };
        let ids = expr.arena.children(cells);
        assert_eq!(ids[1], ids[2]);
        assert_eq!(expr.to_math_expr().unwrap(), parsed.expr());
        normalize_compact_expr(&mut expr).unwrap();
        let written = MathmlWriter::write_compact(&expr, &Config::default()).unwrap();
        assert!(written.contains(r#"columnspan="3""#));
    }
}

#[test]
fn latex_never_propagates_attributes_into_unused_colors() {
    let mut expr = doubled(64);
    let arena = &mut expr.arena;
    let dag = arena.children(expr.roots)[0];
    let text = arena.push_str("x");
    let x = arena.push_node(CompactNode::Identifier(text));
    let bad_color = mathema::StrId::EMPTY;
    let dead = arena.push_node(CompactNode::color(bad_color, x));
    arena.add_attrs(dead, &NodeAttrs::stretched()).unwrap();
    *arena.try_node_mut_in_place(dead).unwrap() = CompactNode::color(bad_color, dag);
    let live = arena.push_node(CompactNode::color(bad_color, x));
    expr.roots = single(arena, live);
    let latex = RequestControl::with_max_work(1024)
        .scope(|| LatexWriter::write_compact(&expr, &Config::default()))
        .unwrap();
    assert_eq!(latex, "x");
}

#[test]
fn visitor_overrides_recurse_with_walk() {
    // The documented pattern: override the hook, recurse with the walker.
    struct Count(usize);
    impl Visitor for Count {
        fn visit_node(&mut self, node: &MathNode, walk: visit::Walk<'_>) {
            self.0 += 1;
            visit::walk_node(self, node, walk);
        }
    }
    impl MutVisitor for Count {
        fn visit_node_mut(&mut self, node: &mut MathNode, walk: visit::Walk<'_>) {
            self.0 += 1;
            visit::walk_node_mut(self, node, walk);
        }
    }
    impl CompactVisitor for Count {
        fn visit_node(&mut self, arena: &AstArena, id: NodeId, walk: visit::Walk<'_>) {
            self.0 += 1;
            visit::walk_compact_node(self, arena, id, walk);
        }
    }
    impl CompactMutVisitor for Count {
        fn visit_node_mut(&mut self, edit: &mut visit::CompactEdit<'_>, walk: visit::Walk<'_>) {
            self.0 += 1;
            visit::walk_compact_node_mut(self, edit, walk);
        }
    }
    let parsed = mathema::from_latex(r"\frac{a+b}{c}").unwrap();
    let mut expr = parsed.expr();
    let mut c = Count(0);
    Visitor::visit_expr(&mut c, &expr).unwrap();
    assert_eq!(c.0, 6);
    let mut c = Count(0);
    MutVisitor::visit_expr_mut(&mut c, &mut expr).unwrap();
    assert_eq!(c.0, 6);
    let mut c = Count(0);
    Visitor::visit_root(&mut c, &expr.nodes[0]).unwrap();
    assert_eq!(c.0, 6);
    let mut compact = parsed.compact_expr().clone();
    let mut c = Count(0);
    CompactVisitor::visit_expr(&mut c, &compact).unwrap();
    assert_eq!(c.0, 6);
    let mut c = Count(0);
    CompactMutVisitor::visit_expr_mut(&mut c, &mut compact).unwrap();
    assert_eq!(c.0, 6);
    let root = compact.arena.children(compact.roots)[0];
    let mut c = Count(0);
    CompactVisitor::visit_root(&mut c, &compact.arena, root).unwrap();
    assert_eq!(c.0, 6);
}

fn number(arena: &mut AstArena, text: &str) -> NodeId {
    let text = arena.push_str(text);
    arena.push_node(CompactNode::Number(text))
}

struct Double;
impl CompactMutVisitor for Double {
    fn visit_node_mut(&mut self, edit: &mut visit::CompactEdit<'_>, walk: visit::Walk<'_>) {
        visit::walk_compact_node_mut(self, edit, walk);
        if let CompactNode::Number(text) = *edit.node() {
            edit.with_mut(|arena, id| {
                let doubled = (arena.str_val(text).parse::<u32>().unwrap() * 2).to_string();
                let text = arena.push_str(&doubled);
                *arena.node_mut(id) = CompactNode::Number(text);
            });
        }
    }
}

fn numbers(expr: &CompactExpr) -> Vec<String> {
    let heap = expr.to_math_expr().unwrap();
    let mut out = Vec::new();
    let mut pending: Vec<&MathNode> = heap.nodes.iter().rev().collect();
    while let Some(node) = pending.pop() {
        match node {
            MathNode::Number(text) => out.push(text.clone()),
            MathNode::Row(nodes) => pending.extend(nodes.iter().rev()),
            _ => {},
        }
    }
    out
}

#[test]
fn a_mutable_walk_edits_each_occurrence_of_a_shared_node_once() {
    // `[a, b, a]` with a shared `a`: the heap tree it expands to has three
    // nodes, and so does what the walk edits.
    let mut arena = AstArena::new();
    let a = number(&mut arena, "1");
    let b = number(&mut arena, "1");
    let roots = arena.push_children(&[a, b, a]).unwrap();
    let mut expr = CompactExpr::new(arena, roots, DisplayStyle::Inline);
    let mut heap = expr.to_math_expr().unwrap();
    struct HeapDouble;
    impl MutVisitor for HeapDouble {
        fn visit_node_mut(&mut self, node: &mut MathNode, _: visit::Walk<'_>) {
            if let MathNode::Number(text) = node {
                *text = (text.parse::<u32>().unwrap() * 2).to_string();
            }
        }
    }
    HeapDouble.visit_expr_mut(&mut heap).unwrap();
    Double.visit_expr_mut(&mut expr).unwrap();
    assert_eq!(numbers(&expr), ["2", "2", "2"]);
    assert_eq!(expr.to_math_expr().unwrap(), heap);

    // The root stays in place while each child gets its own edit.
    let mut arena = AstArena::new();
    let a = number(&mut arena, "1");
    let list = arena.push_children(&[a, a]).unwrap();
    let row = arena.push_node(CompactNode::Row(list));
    let roots = arena.push_children(&[row]).unwrap();
    let mut expr = CompactExpr::new(arena, roots, DisplayStyle::Inline);
    Double.visit_root_mut(&mut expr.arena, row).unwrap();
    assert_eq!(numbers(&expr), ["2", "2"]);
}

#[test]
fn a_single_edit_detaches_only_its_path() {
    struct First(bool);
    impl CompactMutVisitor for First {
        fn visit_node_mut(&mut self, edit: &mut visit::CompactEdit<'_>, walk: visit::Walk<'_>) {
            if !self.0 && matches!(edit.node(), CompactNode::Number(_)) {
                self.0 = true;
                edit.with_mut(|arena, id| *arena.node_mut(id) = CompactNode::Newline);
            }
            visit::walk_compact_node_mut(self, edit, walk);
        }
    }
    let mut arena = AstArena::new();
    let leaf = number(&mut arena, "1");
    let pair = arena.push_node(CompactNode::subscript(leaf, leaf));
    arena.add_attrs(pair, &NodeAttrs::stretched()).unwrap();
    let roots = arena.push_children(&[pair, pair]).unwrap();
    let mut expr = CompactExpr::new(arena, roots, DisplayStyle::Inline);

    First(false).visit_expr_mut(&mut expr).unwrap();
    assert_eq!(expr.arena.node_count(), 4);
    let new = expr.arena.children(expr.roots);
    assert_eq!(new[1], pair);
    assert_eq!(expr.arena.attrs(new[0]), Some(&NodeAttrs::stretched()));
    assert_eq!(*expr.arena.node(pair), CompactNode::subscript(leaf, leaf));
    let CompactNode::Subscript { base, sub, .. } = *expr.arena.node(new[0]) else {
        unreachable!()
    };
    assert_eq!(sub, leaf);
    assert_eq!(*expr.arena.node(base), CompactNode::Newline);
    validate_compact_depth(&expr.arena, expr.roots).unwrap();
}

#[test]
fn a_repeated_fence_separator_can_be_edited_independently() {
    struct First(bool);
    impl CompactMutVisitor for First {
        fn visit_fenced_separator_mut(&mut self, edit: &mut visit::CompactEdit<'_>) {
            if !self.0 {
                self.0 = true;
                edit.with_mut(|arena, id| {
                    let text = arena.push_str(":");
                    *arena.node_mut(id) = CompactNode::Middle(text);
                });
            }
        }
    }
    let mut arena = AstArena::new();
    let text = arena.push_str("|");
    let sep = arena.push_node(CompactNode::Middle(text));
    let list = arena.push_children(&[sep, sep]).unwrap();
    let fence = arena.push_node(CompactNode::fenced(text, text, list));
    First(false).visit_root_mut(&mut arena, fence).unwrap();
    let CompactNode::Fenced { content, .. } = *arena.node(fence) else {
        unreachable!()
    };
    let ids = arena.children(content);
    assert_ne!(ids[0], sep);
    assert_eq!(ids[1], sep);
    assert_eq!(*arena.node(sep), CompactNode::Middle(text));
}

/// 16 tables of a spanning cell 65,000 columns wide: about 800 bytes of
/// LaTeX, 1,040,000 padding slots shared by handle.
fn wide_spans() -> String {
    r"\begin{array}{c}\multicolumn{65000}{l}{x}\end{array}".repeat(16)
}

#[test]
fn a_mutable_walk_keeps_unedited_padding_shared() {
    struct Padding {
        seen: usize,
        change: Option<usize>,
    }
    impl CompactMutVisitor for Padding {
        fn visit_node_mut(&mut self, edit: &mut visit::CompactEdit<'_>, walk: visit::Walk<'_>) {
            if matches!(edit.node(), CompactNode::Row(span) if span.is_empty()) {
                self.seen += 1;
                if self.change == Some(self.seen) {
                    edit.with_mut(|arena, id| *arena.node_mut(id) = CompactNode::Newline);
                }
            }
            visit::walk_compact_node_mut(self, edit, walk);
        }
    }

    let mut expr = mathema::from_latex(&wide_spans())
        .unwrap()
        .compact_expr()
        .clone();
    let stored = expr.arena.node_count();
    let handles = expr.arena.children_count();
    let roots = expr.roots;
    let mut inspect = Padding {
        seen: 0,
        change: None,
    };
    inspect.visit_expr_mut(&mut expr).unwrap();
    assert_eq!(inspect.seen, 16 * 64_999);
    assert_eq!(expr.arena.node_count(), stored);
    assert_eq!(expr.arena.children_count(), handles);
    assert_eq!(expr.roots, roots);

    // Only the second padding slot changes. Its two neighbours still share
    // the original empty row. The table root is edited in place.
    let table = expr.arena.children(roots)[0];
    let mut change = Padding {
        seen: 0,
        change: Some(2),
    };
    change.visit_root_mut(&mut expr.arena, table).unwrap();
    assert_eq!(change.seen, 64_999);
    assert_eq!(expr.arena.node_count(), stored + 1);
    let CompactNode::Array { cells, .. } = *expr.arena.node(table) else {
        unreachable!()
    };
    let cells = expr.arena.children(cells);
    assert_eq!(cells[1], cells[3]);
    assert!(matches!(expr.arena.node(cells[1]), CompactNode::Row(span) if span.is_empty()));
    assert_eq!(*expr.arena.node(cells[2]), CompactNode::Newline);
    validate_compact_depth(&expr.arena, expr.roots).unwrap();
}

#[test]
fn reader_padding_passes_on_every_route() {
    let cfg = Config::default();
    // (MathML's reader itself refuses 16 such tables, as on main.)
    let mathml_span = format!(
        "<math>{}</math>",
        r#"<mtable><mtr><mtd columnspan="65000"><mi>x</mi></mtd></mtr></mtable>"#.repeat(15)
    );
    for parsed in [
        mathema::from_latex(&wide_spans()).unwrap(),
        mathema::from_mathml(&mathml_span).unwrap(),
    ] {
        // The conversion route.
        parsed.to_mathml().unwrap();
        // Every public compact route, on a fresh arena and a checked one.
        for expr in [parsed.compact_expr().clone(), parsed.compact_expr().clone()] {
            validate_compact_depth(&expr.arena, expr.roots).unwrap();
            MathmlWriter::write_compact(&expr, &cfg).unwrap();
            LatexWriter::write_compact(&expr, &cfg).unwrap();
            expr.to_math_expr().unwrap();
            let mut normalized = expr.clone();
            normalize_compact_expr(&mut normalized).unwrap();
            CompactVisitor::visit_expr(&mut Walk, &expr).unwrap();
        }
    }
}

#[cfg(feature = "render")]
#[test]
fn reader_padding_renders_on_every_route() {
    let parsed = mathema::from_latex(&wide_spans()).unwrap();
    parsed.to_svg().unwrap();
    let expr = parsed.compact_expr();
    let options = mathema::render::RenderOptions::default();
    mathema::render::render_to_svg_standalone_compact(expr, &options).unwrap();
    let mut arena = mathema::render::arena::LayoutArena::new();
    mathema::render::layout::LayoutBuilder::new(
        mathema::render::style::MathStyle::Display,
        &options,
    )
    .layout(&mut arena, expr)
    .unwrap();
}

/// Trees charge the public compact routes no more than main (2b39a7f4)
/// needed at least: the reviewer's minimum budgets for a 300-term sum and a
/// 60-by-30 matrix. Each call gets a fresh, unchecked arena.
#[test]
fn trees_fit_the_work_budgets_main_needed() {
    let sum = r"\sum_{i=1}^{n} \frac{a_i^2 + b_i}{\sqrt{c_i}} ".repeat(300);
    let row = (0..30)
        .map(|j| format!("x_{j}"))
        .collect::<Vec<_>>()
        .join("&");
    let table = format!(
        r"\begin{{pmatrix}}{}\end{{pmatrix}}",
        vec![row; 60].join(r"\\")
    );
    let fresh = |src: &str| mathema::from_latex(src).unwrap().compact_expr().clone();
    let within = |budget: usize, call: &dyn Fn() -> Result<()>| {
        RequestControl::with_max_work(budget).scope(call).unwrap();
    };
    let cfg = Config::default();
    for (src, write, normalize, _render) in
        [(&sum, 2722, 9301, 11230), (&table, 4896, 13267, 18289)]
    {
        let expr = fresh(src);
        within(write, &|| {
            MathmlWriter::write_compact(&expr, &cfg).map(drop)
        });
        let expr = fresh(src);
        within(normalize, &|| normalize_compact_expr(&mut expr.clone()));
        #[cfg(feature = "render")]
        {
            let expr = fresh(src);
            within(_render, &|| {
                mathema::render::render_to_svg_standalone_compact(&expr, &Default::default())
                    .map(drop)
            });
        }
    }
}

#[test]
fn normalize_expr_keeps_wide_heap_rows() {
    let row: Vec<MathNode> = (0..70_000)
        .map(|i| MathNode::Number((i % 10).to_string()))
        .collect();
    let mut expr = MathExpr::inline(vec![MathNode::Row(row)]);
    normalize_expr(&mut expr).unwrap();
    // Adjacent digits merge into one number, as on the compact route.
    assert!(matches!(expr.nodes.as_slice(), [MathNode::Number(n)] if n.len() == 70_000));
}
