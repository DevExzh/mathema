use mathema::ast::{ExprMeta, FontSize, NodeAttrs, Rational, TypeSize};
use mathema::writer::Writer;
use mathema::writer::mathml::MathmlWriter;
use mathema::{
    CompactExpr, Config, MathNode, MtefVersion, MtefWriteOptions, OmmlOptions, OmmlRunProperties,
};

pub(crate) fn points(num: i32, den: u32) -> NodeAttrs {
    NodeAttrs::with_size(FontSize::Points(Rational::new(num, den)))
}

pub(crate) fn logical(level: TypeSize) -> NodeAttrs {
    NodeAttrs::with_size(FontSize::logical(level, Rational::zero()))
}

pub(crate) fn sized(attrs: NodeAttrs, content: MathNode) -> MathNode {
    MathNode::attributed(attrs, content)
}

pub(crate) fn id(name: &str) -> MathNode {
    MathNode::Identifier(name.into())
}

pub(crate) fn wml() -> OmmlOptions {
    OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl)
}

#[cfg(feature = "render")]
pub(crate) mod drawn {
    use mathema::ConvertResult;
    use mathema::render::{RenderOptions, render_to_svg_text, render_to_svg_text_compact};

    /// The sizes of the glyphs of an equation, as multiples of the base size.
    pub(crate) fn sizes(read: &ConvertResult, wanted: char) -> Vec<f64> {
        let options = RenderOptions::default();
        let of = |svg: String| -> Vec<f64> {
            svg.split("<text ")
                .skip(1)
                .filter(|text| {
                    let content = text.split('>').nth(1).unwrap().split('<').next().unwrap();
                    content.contains(wanted)
                })
                .map(|text| {
                    let size = text.split("font-size=\"").nth(1).unwrap();
                    size.split('"').next().unwrap().parse::<f64>().unwrap() / 16.0
                })
                .collect()
        };
        let compact = of(render_to_svg_text_compact(read.compact_expr(), &options).unwrap());
        assert_eq!(
            compact,
            of(render_to_svg_text(&read.expr(), &options).unwrap())
        );
        assert!(!compact.is_empty(), "{wanted} is not drawn");
        compact
    }

    pub(crate) fn near(found: &[f64], expected: &[f64]) {
        assert_eq!(found.len(), expected.len(), "{found:?}");
        for (found, expected) in found.iter().zip(expected) {
            assert!((found - expected).abs() < 0.01, "{found} for {expected}");
        }
    }
}

/// The expression without its sizes.
pub(crate) fn strip(expr: &CompactExpr) -> CompactExpr {
    use mathema::ast::visit::{MutVisitor, Walk, walk_node_mut};
    struct Strip;
    impl MutVisitor for Strip {
        fn visit_node_mut(&mut self, node: &mut MathNode, walk: Walk<'_>) {
            while let MathNode::Attributed { content, .. } = node {
                *node = (**content).clone();
            }
            walk_node_mut(self, node, walk);
        }
    }
    let mut heap = expr.to_math_expr().unwrap();
    Strip.visit_expr_mut(&mut heap).unwrap();
    heap.meta = ExprMeta::default();
    let plain = CompactExpr::from_math_expr(&heap).unwrap();
    assert!(!plain.arena.has_attrs());
    plain
}

/// For a format that writes no sizes: the output is that of the expression
/// without them, stripped before it is normalized.
#[track_caller]
pub(crate) fn written_as_if_unsized(sized: &CompactExpr) {
    use mathema::writer::{omml::OmmlWriter, unicode_math::UnicodeMathWriter};
    let config = Config::default();
    let plain = strip(sized);
    for (with, without) in [
        (
            <OmmlWriter as Writer>::write_compact(sized, &config).unwrap(),
            <OmmlWriter as Writer>::write_compact(&plain, &config).unwrap(),
        ),
        (
            <UnicodeMathWriter as Writer>::write_compact(sized, &config).unwrap(),
            <UnicodeMathWriter as Writer>::write_compact(&plain, &config).unwrap(),
        ),
    ] {
        assert_eq!(with, without);
    }
}

/// Everything an expression is written as: with and without sizes.
pub(crate) fn written(expr: &CompactExpr) -> Vec<String> {
    use mathema::writer::{
        latex::LatexWriter, mtef::MtefWriter, omml::OmmlWriter, unicode_math::UnicodeMathWriter,
    };
    let config = Config::default();
    let show = |written: mathema::Result<String>| written.unwrap_or_else(|e| e.to_string());
    let mut out = vec![
        show(<LatexWriter as Writer>::write_compact(expr, &config)),
        show(<MathmlWriter as Writer>::write_compact(expr, &config)),
        show(<OmmlWriter as Writer>::write_compact(expr, &config)),
        show(<UnicodeMathWriter as Writer>::write_compact(expr, &config)),
        show(OmmlWriter::write_with_options(expr, &config, &wml()).map(|(omml, _)| omml)),
    ];
    for version in [MtefVersion::V3, MtefVersion::V5] {
        let bytes = MtefWriter::write_bytes(expr, &config, &MtefWriteOptions::new(version));
        out.push(show(bytes.map(|bytes| format!("{bytes:x?}"))));
    }
    out
}

pub(crate) fn written_from_heap(expr: &mathema::MathExpr) -> Vec<String> {
    use mathema::writer::{latex::LatexWriter, omml::OmmlWriter, unicode_math::UnicodeMathWriter};
    let config = Config::default();
    let show = |written: mathema::Result<String>| written.unwrap_or_else(|e| e.to_string());
    let mut out = vec![
        show(LatexWriter::write(expr, &config)),
        show(MathmlWriter::write(expr, &config)),
        show(OmmlWriter::write(expr, &config)),
        show(UnicodeMathWriter::write(expr, &config)),
    ];
    out.extend(written(&CompactExpr::from_math_expr(expr).unwrap()).split_off(4));
    out
}

/// What is written depends on the tree, not on how it came to be.
#[track_caller]
pub(crate) fn every_route_agrees(expr: &CompactExpr) {
    use mathema::ast::normalize::{normalize_compact_expr, normalize_expr};
    let compact = written(expr);
    assert_eq!(written_from_heap(&expr.to_math_expr().unwrap()), compact);
    let rebuilt = CompactExpr::from_math_expr(&expr.to_math_expr().unwrap()).unwrap();
    assert_eq!(written(&rebuilt), compact);
    let mut normalized = expr.clone();
    normalize_compact_expr(&mut normalized).unwrap();
    let mut heap = expr.to_math_expr().unwrap();
    normalize_expr(&mut heap).unwrap();
    assert_eq!(heap, normalized.to_math_expr().unwrap());
    assert_eq!(written_from_heap(&heap), written(&normalized));
    // Normalizing what is normalized changes nothing.
    let once = written(&normalized);
    normalize_compact_expr(&mut normalized).unwrap();
    assert_eq!(written(&normalized), once);
}
