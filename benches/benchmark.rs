use criterion::{Criterion, criterion_group, criterion_main};
use mathema::ast::compact::CompactExpr;
use mathema::ast::normalize::{normalize_compact_expr, normalize_expr};
use mathema::error::Config;
use mathema::reader::Reader;
use mathema::reader::latex::LatexReader;
use mathema::reader::mathml::MathmlReader;
use mathema::writer::Writer;
use mathema::writer::latex::LatexWriter;
use mathema::writer::mathml::MathmlWriter;
use mathema::writer::mtef::MtefWriter;
use mathema::writer::omml::OmmlWriter;
use mathema::writer::unicode_math::UnicodeMathWriter;

const SIMPLE: &str = "x^2 + 1";
const QUADRATIC: &str = "x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}";
const NESTED: &str = "\\frac{\\frac{a}{b}}{\\frac{c}{d}}";
const SUM: &str = "\\sum_{i=0}^{n} \\frac{1}{i^2}";

fn flat_row(terms: usize) -> String {
    let mut formula = String::with_capacity(terms * 3);
    for index in 0..terms {
        if index != 0 {
            formula.push('+');
        }
        formula.push('x');
    }
    formula
}

fn matrix_latex(size: usize) -> String {
    let mut formula = String::from("\\begin{matrix}");
    for row in 0..size {
        if row != 0 {
            formula.push_str("\\\\");
        }
        for column in 0..size {
            if column != 0 {
                formula.push('&');
            }
            formula.push('x');
        }
    }
    formula.push_str("\\end{matrix}");
    formula
}

const MACRO_HEAVY: &str = r"\def\dup#1{#1+#1}\dup{\dup{\dup{\dup{x}}}}";

fn bench_latex_parse(c: &mut Criterion) {
    let config = Config::default();
    let mut group = c.benchmark_group("latex_parse");
    group.bench_function("simple", |b| {
        b.iter(|| LatexReader::parse(std::hint::black_box(SIMPLE), &config))
    });
    group.bench_function("quadratic", |b| {
        b.iter(|| LatexReader::parse(std::hint::black_box(QUADRATIC), &config))
    });
    group.bench_function("nested_frac", |b| {
        b.iter(|| LatexReader::parse(std::hint::black_box(NESTED), &config))
    });
    group.bench_function("sum", |b| {
        b.iter(|| LatexReader::parse(std::hint::black_box(SUM), &config))
    });
    group.finish();
}

fn bench_latex_write(c: &mut Criterion) {
    let config = Config::default();
    let simple_ast = LatexReader::parse(SIMPLE, &config).unwrap().expr;
    let quad_ast = LatexReader::parse(QUADRATIC, &config).unwrap().expr;

    let mut group = c.benchmark_group("latex_write");
    group.bench_function("simple", |b| {
        b.iter(|| LatexWriter::write(std::hint::black_box(&simple_ast), &config))
    });
    group.bench_function("quadratic", |b| {
        b.iter(|| LatexWriter::write(std::hint::black_box(&quad_ast), &config))
    });
    group.finish();
}

fn bench_mathml_write(c: &mut Criterion) {
    let config = Config::default();
    let simple_ast = LatexReader::parse(SIMPLE, &config).unwrap().expr;
    let quad_ast = LatexReader::parse(QUADRATIC, &config).unwrap().expr;

    let mut group = c.benchmark_group("mathml_write");
    group.bench_function("simple", |b| {
        b.iter(|| MathmlWriter::write(std::hint::black_box(&simple_ast), &config))
    });
    group.bench_function("quadratic", |b| {
        b.iter(|| MathmlWriter::write(std::hint::black_box(&quad_ast), &config))
    });
    group.finish();
}

fn bench_mathml_parse(c: &mut Criterion) {
    let config = Config::default();
    let simple_mathml =
        MathmlWriter::write(&LatexReader::parse(SIMPLE, &config).unwrap().expr, &config).unwrap();
    let quad_mathml = MathmlWriter::write(
        &LatexReader::parse(QUADRATIC, &config).unwrap().expr,
        &config,
    )
    .unwrap();

    let mut group = c.benchmark_group("mathml_parse");
    group.bench_function("simple", |b| {
        b.iter(|| MathmlReader::parse(std::hint::black_box(&simple_mathml), &config))
    });
    group.bench_function("quadratic", |b| {
        b.iter(|| MathmlReader::parse(std::hint::black_box(&quad_mathml), &config))
    });
    group.finish();
}

fn bench_cross_format(c: &mut Criterion) {
    let config = Config::default();
    let quad_ast = LatexReader::parse(QUADRATIC, &config).unwrap().expr;

    let mut group = c.benchmark_group("cross_format_write");
    group.bench_function("to_omml", |b| {
        b.iter(|| OmmlWriter::write(std::hint::black_box(&quad_ast), &config))
    });
    group.bench_function("to_mtef", |b| {
        b.iter(|| MtefWriter::write(std::hint::black_box(&quad_ast), &config))
    });
    group.bench_function("to_unicode_math", |b| {
        b.iter(|| UnicodeMathWriter::write(std::hint::black_box(&quad_ast), &config))
    });
    group.finish();
}

fn bench_end_to_end(c: &mut Criterion) {
    let mut group = c.benchmark_group("end_to_end");
    group.bench_function("latex_to_mathml", |b| {
        b.iter(|| {
            mathema::convert(
                std::hint::black_box(QUADRATIC),
                mathema::Format::LaTeX,
                mathema::Format::MathML,
            )
        })
    });
    group.bench_function("latex_to_omml", |b| {
        b.iter(|| {
            mathema::convert(
                std::hint::black_box(QUADRATIC),
                mathema::Format::LaTeX,
                mathema::Format::Omml,
            )
        })
    });
    group.bench_function("latex_to_unicode_math", |b| {
        b.iter(|| {
            mathema::convert(
                std::hint::black_box(QUADRATIC),
                mathema::Format::LaTeX,
                mathema::Format::UnicodeMath,
            )
        })
    });
    group.finish();
}

fn bench_convert_result_routes(c: &mut Criterion) {
    let parsed = mathema::from_latex(QUADRATIC).unwrap();
    let mut group = c.benchmark_group("convert_result_routes");
    group.bench_function("builder_mathml", |b| {
        b.iter(|| std::hint::black_box(&parsed).to_mathml())
    });
    group.bench_function("builder_mathml_diagnostics", |b| {
        b.iter(|| std::hint::black_box(&parsed).to_mathml_with_diagnostics())
    });
    group.bench_function("builder_omml", |b| {
        b.iter(|| std::hint::black_box(&parsed).to_omml())
    });
    group.bench_function("builder_unicode_math", |b| {
        b.iter(|| std::hint::black_box(&parsed).to_unicode_math())
    });
    group.bench_function("one_shot_mathml_diagnostics", |b| {
        b.iter(|| {
            mathema::convert_with_diagnostics(
                std::hint::black_box(QUADRATIC),
                mathema::Format::LaTeX,
                mathema::Format::MathML,
            )
        })
    });
    group.finish();
}

fn bench_reader_shapes(c: &mut Criterion) {
    let config = Config::default();
    let flat = flat_row(2_000);
    let matrix = matrix_latex(10);
    let matrix_mathml = MathmlWriter::write_compact(
        &LatexReader::parse_compact(&matrix, &config).unwrap().expr,
        &config,
    )
    .unwrap();
    let mut group = c.benchmark_group("reader_shapes");
    group.bench_function("latex_flat_2000", |b| {
        b.iter(|| LatexReader::parse_compact(std::hint::black_box(&flat), &config))
    });
    group.bench_function("latex_macro_heavy", |b| {
        b.iter(|| LatexReader::parse_compact(std::hint::black_box(MACRO_HEAVY), &config))
    });
    group.bench_function("mathml_matrix10", |b| {
        b.iter(|| MathmlReader::parse_compact(std::hint::black_box(&matrix_mathml), &config))
    });
    group.finish();
}

// === Compact arena benchmarks ===

fn bench_parse_compact_vs_legacy(c: &mut Criterion) {
    let config = Config::default();
    let mut group = c.benchmark_group("parse_compact_vs_legacy");
    group.bench_function("parse_legacy/quadratic", |b| {
        b.iter(|| LatexReader::parse(std::hint::black_box(QUADRATIC), &config))
    });
    group.bench_function("parse_compact/quadratic", |b| {
        b.iter(|| LatexReader::parse_compact(std::hint::black_box(QUADRATIC), &config))
    });
    group.bench_function("parse_legacy/sum", |b| {
        b.iter(|| LatexReader::parse(std::hint::black_box(SUM), &config))
    });
    group.bench_function("parse_compact/sum", |b| {
        b.iter(|| LatexReader::parse_compact(std::hint::black_box(SUM), &config))
    });
    group.finish();
}

fn bench_write_compact_vs_legacy(c: &mut Criterion) {
    let config = Config::default();
    let quad_ast = LatexReader::parse(QUADRATIC, &config).unwrap().expr;
    let quad_compact = LatexReader::parse_compact(QUADRATIC, &config).unwrap().expr;

    let mut group = c.benchmark_group("write_compact_vs_legacy");
    group.bench_function("latex_legacy", |b| {
        b.iter(|| LatexWriter::write(std::hint::black_box(&quad_ast), &config))
    });
    group.bench_function("latex_compact", |b| {
        b.iter(|| LatexWriter::write_compact(std::hint::black_box(&quad_compact), &config))
    });
    group.bench_function("mathml_legacy", |b| {
        b.iter(|| MathmlWriter::write(std::hint::black_box(&quad_ast), &config))
    });
    group.bench_function("mathml_compact", |b| {
        b.iter(|| MathmlWriter::write_compact(std::hint::black_box(&quad_compact), &config))
    });
    group.bench_function("unicode_legacy", |b| {
        b.iter(|| UnicodeMathWriter::write(std::hint::black_box(&quad_ast), &config))
    });
    group.bench_function("unicode_compact", |b| {
        b.iter(|| UnicodeMathWriter::write_compact(std::hint::black_box(&quad_compact), &config))
    });
    group.bench_function("omml_legacy", |b| {
        b.iter(|| OmmlWriter::write(std::hint::black_box(&quad_ast), &config))
    });
    group.bench_function("omml_compact", |b| {
        b.iter(|| OmmlWriter::write_compact(std::hint::black_box(&quad_compact), &config))
    });
    group.bench_function("mtef_legacy", |b| {
        b.iter(|| MtefWriter::write(std::hint::black_box(&quad_ast), &config))
    });
    group.bench_function("mtef_compact", |b| {
        b.iter(|| MtefWriter::write_compact(std::hint::black_box(&quad_compact), &config))
    });
    group.finish();
}

fn bench_ast_traversal(c: &mut Criterion) {
    let config = Config::default();

    let mut group = c.benchmark_group("ast_traversal");

    // Normalization: MathExpr vs CompactExpr
    group.bench_function("normalize_legacy/quadratic", |b| {
        let base = LatexReader::parse(QUADRATIC, &config).unwrap().expr;
        b.iter(|| {
            let mut expr = base.clone();
            normalize_expr(std::hint::black_box(&mut expr)).unwrap();
        })
    });
    group.bench_function("normalize_compact/quadratic", |b| {
        let base = LatexReader::parse_compact(QUADRATIC, &config).unwrap().expr;
        b.iter(|| {
            let mut expr = base.clone();
            normalize_compact_expr(std::hint::black_box(&mut expr)).unwrap();
        })
    });

    // Depth validation: MathExpr vs CompactExpr
    group.bench_function("validate_depth_legacy/quadratic", |b| {
        let expr = LatexReader::parse(QUADRATIC, &config).unwrap().expr;
        b.iter(|| mathema::ast::validate_ast_depth(std::hint::black_box(&expr)))
    });
    group.bench_function("validate_depth_compact/quadratic", |b| {
        let compact = LatexReader::parse_compact(QUADRATIC, &config).unwrap().expr;
        b.iter(|| {
            mathema::ast::validate_compact_depth(
                std::hint::black_box(&compact.arena),
                std::hint::black_box(compact.roots),
            )
        })
    });

    // Hand-written traversal, for comparison with the checked visitor.
    group.bench_function("visitor_count_nodes/quadratic", |b| {
        let compact = LatexReader::parse_compact(QUADRATIC, &config).unwrap().expr;
        b.iter(|| count_arena_nodes(std::hint::black_box(&compact)))
    });
    group.bench_function("checked_visitor/quadratic", |b| {
        use mathema::ast::visit::{CompactVisitor, Walk, walk_compact_node};
        struct Count(usize);
        impl CompactVisitor for Count {
            fn visit_node(
                &mut self,
                arena: &mathema::AstArena,
                id: mathema::NodeId,
                walk: Walk<'_>,
            ) {
                self.0 += 1;
                walk_compact_node(self, arena, id, walk);
            }
        }
        let compact = LatexReader::parse_compact(QUADRATIC, &config).unwrap().expr;
        b.iter(|| {
            let mut count = Count(0);
            count.visit_expr(std::hint::black_box(&compact)).unwrap();
            count.0
        })
    });
    group.bench_function("mutable_visitor/shared_padding", |b| {
        use mathema::ast::visit::CompactMutVisitor;
        struct NoEdit;
        impl CompactMutVisitor for NoEdit {}
        let latex = r"\begin{array}{c}\multicolumn{65000}{c}{x}\end{array}".repeat(16);
        let compact = LatexReader::parse_compact(&latex, &config).unwrap().expr;
        b.iter_batched_ref(
            || compact.clone(),
            |expr| NoEdit.visit_expr_mut(std::hint::black_box(expr)).unwrap(),
            criterion::BatchSize::PerIteration,
        )
    });

    group.finish();
}

/// Count all reachable nodes in a CompactExpr arena.
fn count_arena_nodes(expr: &CompactExpr) -> usize {
    use mathema::ast::compact::{CompactNode, NodeId, NodeSpan};

    fn count_span(arena: &mathema::AstArena, span: NodeSpan) -> usize {
        let mut n = 0;
        for &id in arena.children(span) {
            n += count_node(arena, id);
        }
        n
    }

    fn count_node(arena: &mathema::AstArena, id: NodeId) -> usize {
        if id.is_none() {
            return 0;
        }
        let mut n = 1;
        match *arena.node(id) {
            CompactNode::Row(span) | CompactNode::Styled(_, span) => n += count_span(arena, span),
            CompactNode::Fenced { content, .. } => n += count_span(arena, content),
            CompactNode::Subscript { base, sub, .. } => {
                n += count_node(arena, base) + count_node(arena, sub);
            },
            CompactNode::Superscript { base, sup, .. } => {
                n += count_node(arena, base) + count_node(arena, sup);
            },
            CompactNode::SubSup { base, sub, sup, .. } => {
                n += count_node(arena, base) + count_node(arena, sub) + count_node(arena, sup);
            },
            CompactNode::Fraction { num, den, .. } => {
                n += count_node(arena, num) + count_node(arena, den);
            },
            CompactNode::Sqrt(inner) => n += count_node(arena, inner),
            CompactNode::Root {
                index, radicand, ..
            } => {
                n += count_node(arena, index) + count_node(arena, radicand);
            },
            CompactNode::Nary { sub, sup, body, .. } => {
                n += count_node(arena, sub) + count_node(arena, sup) + count_node(arena, body);
            },
            CompactNode::Overscript { base, over, .. } => {
                n += count_node(arena, base) + count_node(arena, over);
            },
            CompactNode::Underscript { base, under, .. } => {
                n += count_node(arena, base) + count_node(arena, under);
            },
            CompactNode::UnderOver {
                base, under, over, ..
            } => {
                n += count_node(arena, base) + count_node(arena, under) + count_node(arena, over);
            },
            CompactNode::Accent { base, .. } => n += count_node(arena, base),
            CompactNode::PreScripts {
                base,
                pre_sub,
                pre_sup,
                ..
            } => {
                n += count_node(arena, base)
                    + count_node(arena, pre_sub)
                    + count_node(arena, pre_sup);
            },
            CompactNode::Array {
                col_aligns, cells, ..
            } => {
                n += count_span(arena, col_aligns) + count_span(arena, cells);
            },
            CompactNode::Phantom(inner, _) | CompactNode::Boxed { content: inner, .. } => {
                n += count_node(arena, inner);
            },
            CompactNode::Cancel { content, .. } | CompactNode::Scaled { content, .. } => {
                n += count_node(arena, content);
            },
            _ => {}, // leaf nodes
        }
        n
    }

    count_span(&expr.arena, expr.roots)
}

fn bench_arena_memory(c: &mut Criterion) {
    let config = Config::default();

    let mut group = c.benchmark_group("arena_memory");

    // Measure memory: CompactExpr construction (includes allocation)
    group.bench_function("compact_alloc/quadratic", |b| {
        b.iter(|| LatexReader::parse_compact(std::hint::black_box(QUADRATIC), &config))
    });

    // Measure round-trip: CompactExpr → MathExpr materialization cost
    group.bench_function("to_math_expr/quadratic", |b| {
        let compact = LatexReader::parse_compact(QUADRATIC, &config).unwrap().expr;
        b.iter(|| std::hint::black_box(&compact).to_math_expr().unwrap())
    });

    group.finish();
}

// Large output with short individual lists. Run one case at a time
// under /usr/bin/time -v to check the writer's peak RSS as well.
fn bench_unicode_math_large(c: &mut Criterion) {
    use mathema::ast::{MathExpr, MathNode, TextStyle};

    let config = Config::default();
    let mut group = c.benchmark_group("unicode_math_large");
    for n in [2, 15] {
        let root = MathNode::Sqrt(Box::new(MathNode::Identifier("x".repeat(60_000))));
        let expr = MathExpr::inline(vec![root; n]);
        group.bench_function(format!("sqrt_{n}"), |b| {
            b.iter(|| UnicodeMathWriter::write(std::hint::black_box(&expr), &config).unwrap())
        });
    }
    let text = MathNode::Text(TextStyle::Normal, "a".repeat(4_000_000));
    let expr = MathExpr::inline(vec![text]);
    group.bench_function("text_4m", |b| {
        b.iter(|| UnicodeMathWriter::write(std::hint::black_box(&expr), &config).unwrap())
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_unicode_math_large,
    bench_latex_parse,
    bench_latex_write,
    bench_mathml_write,
    bench_mathml_parse,
    bench_cross_format,
    bench_end_to_end,
    bench_convert_result_routes,
    bench_reader_shapes,
    bench_parse_compact_vs_legacy,
    bench_write_compact_vs_legacy,
    bench_ast_traversal,
    bench_arena_memory,
    bench_render_svg,
    bench_render_raster,
);
criterion_main!(benches);

#[cfg(feature = "raster")]
fn bench_render_raster(c: &mut Criterion) {
    use mathema::{ImageFormat, RasterOptions, from_latex, render_to_image};
    use std::hint::black_box;

    let parsed = from_latex(QUADRATIC).unwrap();
    let heap = parsed.expr();
    let limits = mathema::RasterLimits::default();
    let mut group = c.benchmark_group("render_raster");
    for (name, format) in [("png", ImageFormat::Png), ("jpeg", ImageFormat::Jpeg)] {
        let options = RasterOptions::default().with_format(format);
        group.bench_function(format!("heap/{name}"), |b| {
            b.iter(|| render_to_image(black_box(&heap), &options).unwrap())
        });
        group.bench_function(format!("compact/{name}"), |b| {
            b.iter(|| {
                black_box(&parsed)
                    .to_image_with_limits(&options, &limits)
                    .unwrap()
            })
        });
        group.bench_function(format!("diagnostics/{name}"), |b| {
            b.iter(|| {
                black_box(&parsed)
                    .to_image_with_diagnostics_and_limits(&options, &limits)
                    .unwrap()
            })
        });
    }
    group.finish();
}

#[cfg(not(feature = "raster"))]
fn bench_render_raster(_c: &mut Criterion) {}

#[cfg(feature = "render")]
fn bench_render_svg(c: &mut Criterion) {
    let config = Config::default();
    let options = mathema::render::RenderOptions::default();
    let simple_ast = LatexReader::parse(SIMPLE, &config).unwrap().expr;
    let quad_ast = LatexReader::parse(QUADRATIC, &config).unwrap().expr;
    let sum_ast = LatexReader::parse(SUM, &config).unwrap().expr;

    // Text path (`<text>` elements, client-side fonts).
    let mut group = c.benchmark_group("render_svg");
    group.bench_function("simple", |b| {
        b.iter(|| mathema::render::render_to_svg_text(std::hint::black_box(&simple_ast), &options))
    });
    group.bench_function("quadratic", |b| {
        b.iter(|| mathema::render::render_to_svg_text(std::hint::black_box(&quad_ast), &options))
    });
    group.bench_function("sum", |b| {
        b.iter(|| mathema::render::render_to_svg_text(std::hint::black_box(&sum_ast), &options))
    });
    group.finish();

    // Embedded path (default `to_svg()`: glyph outlines embedded as <path>/<use>).
    let mut embed = c.benchmark_group("render_svg_embedded");
    embed.bench_function("simple", |b| {
        b.iter(|| {
            mathema::render::render_to_svg_standalone(std::hint::black_box(&simple_ast), &options)
        })
    });
    embed.bench_function("quadratic", |b| {
        b.iter(|| {
            mathema::render::render_to_svg_standalone(std::hint::black_box(&quad_ast), &options)
        })
    });
    embed.bench_function("sum", |b| {
        b.iter(|| {
            mathema::render::render_to_svg_standalone(std::hint::black_box(&sum_ast), &options)
        })
    });
    embed.finish();
}

#[cfg(not(feature = "render"))]
fn bench_render_svg(_c: &mut Criterion) {
    // no-op without render feature
}
