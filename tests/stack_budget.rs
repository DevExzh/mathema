//! The default depth limit leaves room on a small stack.
//!
//! Every reader, at the deepest nesting it accepts and far past it, and every
//! writer and renderer of what it read, runs here on a thread with three
//! quarters of a small stack: 2 MiB (a spawned thread's default) in an
//! unoptimized build, 1 MiB (the WebAssembly default) in an optimized one.
//! The quarter left over is the margin. A change that makes a recursive
//! frame larger than the budget allows overflows one of these threads, and
//! the abort names it: `thread '<input> → <stage> on 1536 KiB' has
//! overflowed its stack`. Make the frame smaller (move code that does not
//! recurse out of the recursive function) rather than the budget larger.
//!
//! `cargo test --test stack_budget` checks the unoptimized budget;
//! `cargo test --release --features raster --test stack_budget` the optimized
//! one, with every renderer (CI runs both).

use mathema::ast::MAX_AST_DEPTH;
use mathema::error::{Config, Error, LimitKind};
use mathema::reader::Reader;
use mathema::{ConvertResult, Format, MathExpr};

/// Three quarters of 2 MiB in an unoptimized build, of 1 MiB otherwise.
const BUDGET: usize = if cfg!(debug_assertions) {
    3 << 19
} else {
    3 << 18
};

#[derive(Clone, Copy, Debug)]
enum Source {
    Latex,
    UnicodeMath,
    Mathml,
    Omml,
    /// Binary MTEF.
    Mtef,
}

fn nested(open: &str, core: &str, close: &str, depth: usize) -> String {
    format!("{}{core}{}", open.repeat(depth), close.repeat(depth))
}

fn mathml(body: String) -> String {
    format!(r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{body}</math>"#)
}

fn omml(body: String) -> String {
    format!(
        r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{body}</m:oMath>"#
    )
}

/// The deepest accepted shapes and, with `extra = 1`, the next level.
/// Only the innermost operand varies, so a script base or denominator
/// cannot be mistaken for it in the rendered output.
fn boundary(extra: usize, operand: char) -> Vec<(&'static str, Source, Vec<u8>)> {
    use Source::*;
    let text = |s: String| s.into_bytes();
    let nested =
        |open: &str, core: &str, close: &str, depth| nested(open, core, close, depth + extra);
    let id = operand.to_string();
    let mi = format!("<mi>{operand}</mi>");
    let ci = format!("<ci>{operand}</ci>");
    let run = format!("<m:r><m:t>{operand}</m:t></m:r>");
    vec![
        (
            "LaTeX \\frac",
            Latex,
            text(nested(r"\frac{", &id, "}{y}", 127)),
        ),
        (
            "LaTeX \\left(",
            Latex,
            text(nested(r"\left(", &id, r"\right)", 127)),
        ),
        ("LaTeX y^{", Latex, text(nested("y^{", &id, "}", 127))),
        ("LaTeX \\hat{", Latex, text(nested(r"\hat{", &id, "}", 127))),
        (
            "LaTeX \\overbrace{",
            Latex,
            text(nested(r"\overbrace{", &id, "}", 127)),
        ),
        (
            "LaTeX matrix",
            Latex,
            text(nested(r"\begin{matrix}", &id, r"\end{matrix}", 64)),
        ),
        // Each inference nests the preceding proof under an array and a cell.
        (
            "LaTeX prooftree",
            Latex,
            text(format!(
                r"\begin{{prooftree}}\AxiomC{{{operand}}}{}\end{{prooftree}}",
                r"\UnaryInfC{y}".repeat(MAX_AST_DEPTH / 2 + extra)
            )),
        ),
        (
            "UnicodeMath (",
            UnicodeMath,
            text(nested("(", &id, ")", 128)),
        ),
        (
            "UnicodeMath √(",
            UnicodeMath,
            text(nested("\u{221A}(", &id, ")", 128)),
        ),
        (
            "UnicodeMath y^(",
            UnicodeMath,
            text(nested("y^(", &id, ")", 128)),
        ),
        (
            "UnicodeMath 1/(",
            UnicodeMath,
            text(nested("1/(", &id, ")", 128)),
        ),
        (
            "UnicodeMath (x)̂",
            UnicodeMath,
            text(nested("(", &id, ")\u{0302}", 128)),
        ),
        (
            "UnicodeMath ∑▒(",
            UnicodeMath,
            text(nested("\u{2211}\u{2592}(", &id, ")", 64)),
        ),
        // Parenthesized denominators and invisible groups are levels of
        // recursion but only the fractions are levels of the tree.
        (
            "UnicodeMath 1/(〖",
            UnicodeMath,
            text(nested("1/(\u{3016}", &id, "\u{3017})", 128)),
        ),
        (
            "UnicodeMath 1/(▭(",
            UnicodeMath,
            text(nested("1/(\u{25AD}(", &id, "))", 64)),
        ),
        (
            "MathML mfrac",
            Mathml,
            text(mathml(nested("<mfrac><mn>1</mn>", &mi, "</mfrac>", 127))),
        ),
        (
            "MathML apply",
            Mathml,
            text(mathml(nested(
                "<apply><plus/><cn>1</cn>",
                &ci,
                "</apply>",
                127,
            ))),
        ),
        (
            "MathML mstyle",
            Mathml,
            text(mathml(nested(
                r#"<mstyle mathcolor="red">"#,
                &mi,
                "</mstyle>",
                127,
            ))),
        ),
        (
            "MathML mtable",
            Mathml,
            text(mathml(nested(
                "<mtable><mtr><mtd>",
                &mi,
                "</mtd></mtr></mtable>",
                64,
            ))),
        ),
        (
            "OMML d",
            Omml,
            text(omml(nested("<m:d><m:e>", &run, "</m:e></m:d>", 128))),
        ),
        (
            "OMML f",
            Omml,
            text(omml(nested(
                "<m:f><m:num>",
                &run,
                "</m:num><m:den><m:r><m:t>y</m:t></m:r></m:den></m:f>",
                128,
            ))),
        ),
        (
            "OMML nary",
            Omml,
            text(omml(nested(
                "<m:nary><m:sub/><m:sup/><m:e>",
                &run,
                "</m:e></m:nary>",
                128,
            ))),
        ),
        // Equation and first line use two object lists, then two per fraction.
        ("MTEF fraction", Mtef, mtef_fractions(63 + extra, operand)),
        // A chain of scripts grows the AST without nesting object lists.
        ("MTEF superscript", Mtef, mtef_scripts(126 + extra, operand)),
    ]
}

/// Nesting far past every limit, which each reader must refuse within the
/// budget.
fn refused() -> Vec<(&'static str, Source, Vec<u8>)> {
    use Source::*;
    let text = |s: String| s.into_bytes();
    const DEEP: usize = 20_000;
    vec![
        (
            "LaTeX \\frac",
            Latex,
            text(nested(r"\frac{", "x", "}{y}", DEEP)),
        ),
        (
            "LaTeX \\left(",
            Latex,
            text(nested(r"\left(", "x", r"\right)", DEEP)),
        ),
        (
            "LaTeX matrix",
            Latex,
            text(nested(r"\begin{matrix}", "x", r"\end{matrix}", DEEP)),
        ),
        (
            "UnicodeMath √(",
            UnicodeMath,
            text(nested("\u{221A}(", "x", ")", DEEP)),
        ),
        (
            "UnicodeMath 1/(",
            UnicodeMath,
            text(nested("1/(", "x", ")", DEEP)),
        ),
        // Built in a loop, not by recursion.
        (
            "UnicodeMath ∑▒(",
            UnicodeMath,
            text(nested("\u{2211}\u{2592}(", "x", ")", DEEP)),
        ),
        (
            "UnicodeMath 1/(∑▒(",
            UnicodeMath,
            text(nested("1/(\u{2211}\u{2592}(", "x", "))", DEEP)),
        ),
        (
            "UnicodeMath 1/(〖",
            UnicodeMath,
            text(nested("1/(\u{3016}", "x", "\u{3017})", DEEP)),
        ),
        (
            "UnicodeMath 1/1/…",
            UnicodeMath,
            text(format!("{}x", "1/".repeat(DEEP))),
        ),
        (
            "UnicodeMath x̂̂…",
            UnicodeMath,
            text(format!("x{}", "\u{0302}".repeat(DEEP))),
        ),
        (
            "MathML mtable",
            Mathml,
            text(mathml(nested(
                "<mtable><mtr><mtd>",
                "<mi>x</mi>",
                "</mtd></mtr></mtable>",
                DEEP,
            ))),
        ),
        (
            "MathML mfrac",
            Mathml,
            text(mathml(nested(
                "<mfrac><mn>1</mn>",
                "<mi>x</mi>",
                "</mfrac>",
                DEEP,
            ))),
        ),
        (
            "OMML nary",
            Omml,
            text(omml(nested(
                "<m:nary><m:sub/><m:sup/><m:e>",
                "<m:r><m:t>x</m:t></m:r>",
                "</m:e></m:nary>",
                DEEP,
            ))),
        ),
        ("MTEF fraction", Mtef, mtef_fractions(DEEP, 'x')),
    ]
}

/// MTEF 5 header, FULL and the opening LINE. Construct complete records
/// directly so the reader's boundary is independent of the writer's.
const MTEF_LINE: &[u8] = b"\x05\x01\x00\x06\x00DSMT6\0\0\x0a\x01\0";

fn mtef_fractions(depth: usize, operand: char) -> Vec<u8> {
    let mut bytes = MTEF_LINE.to_vec();
    // Fraction template and numerator LINE.
    bytes.extend([3, 0, 11, 0, 0, 1, 0].repeat(depth));
    bytes.extend([2, 0, 131, operand as u8, 0]);
    // Close numerator, denominator LINE with digit 2, close template.
    bytes.extend([0, 1, 0, 2, 0, 136, b'2', 0, 0, 0].repeat(depth));
    bytes.extend([0, 0]);
    bytes
}

fn mtef_scripts(depth: usize, operand: char) -> Vec<u8> {
    let mut bytes = MTEF_LINE.to_vec();
    bytes.extend([2, 0, 131, operand as u8, 0]);
    // Superscript template with an empty subscript and the digit 2.
    bytes.extend([3, 0, 28, 0, 0, 1, 1, 1, 0, 2, 0, 136, b'2', 0, 0, 0].repeat(depth));
    bytes.extend([0, 0]);
    bytes
}

fn parse(source: Source, input: &[u8]) -> mathema::Result<ConvertResult> {
    let config = Config::default();
    let text = || std::str::from_utf8(input).unwrap();
    match source {
        Source::Latex => mathema::from_latex_with(text(), &config),
        Source::UnicodeMath => mathema::from_unicode_math_with(text(), &config),
        Source::Mathml => mathema::from_mathml_with(text(), &config),
        Source::Omml => mathema::from_omml_with(text(), &config),
        Source::Mtef => mathema::from_mtef_bytes_with(input, &config),
    }
}

/// The heap tree the reader of `source` builds (the [`Reader`] interface).
fn read_heap(source: Source, input: &[u8]) -> mathema::Result<MathExpr> {
    use mathema::reader::{
        latex::LatexReader, mathml::MathmlReader, mtef::MtefReader, omml::OmmlReader,
        unicode_math::UnicodeMathReader,
    };
    let config = Config::default();
    let text = || std::str::from_utf8(input).unwrap();
    match source {
        Source::Latex => LatexReader::parse(text(), &config),
        Source::UnicodeMath => UnicodeMathReader::parse(text(), &config),
        Source::Mathml => MathmlReader::parse(text(), &config),
        Source::Omml => OmmlReader::parse(text(), &config),
        Source::Mtef => MtefReader::parse_bytes(input, &config),
    }
    .map(|parsed| parsed.expr)
}

type Stage = Box<dyn Fn(Source, &[u8]) + Sync>;

/// Parse with the builder, then write with `write`.
fn convert(write: fn(&ConvertResult)) -> Stage {
    Box::new(move |source, input| write(&parse(source, input).unwrap()))
}

/// Read the heap tree, then write it as `format`.
fn heap(format: Format) -> Stage {
    Box::new(move |source, input| {
        let expr = read_heap(source, input).unwrap();
        let _ = mathema::write_expr(&expr, format, &Config::default());
    })
}

/// Check the actual output on the same stack budget as the readers.
#[cfg(feature = "render")]
mod render {
    use super::*;
    use mathema::ast::compact::CompactExpr;
    use mathema::ast::{DisplayStyle, MathNode};
    use mathema::render::arena::LayoutArena;
    use mathema::render::emit::{emit_svg, emit_svg_arena};
    use mathema::render::layout::{LayoutBuilder, layout_expr};
    use mathema::render::style::MathStyle;
    use mathema::render::*;
    use mathema::{AstArena, CompactNode};

    fn assert_text(svg: &str) {
        assert!(svg.contains(">𝑥</text>"), "missing x in text SVG");
    }

    fn outline_x_count(svg: &str) -> usize {
        // The mathematical italic x is U+1D465. Check the drawn reference,
        // not a glyph definition or the original input in the metadata.
        svg.split("<use href=\"#")
            .skip(1)
            .filter(|tail| {
                let id = tail.split('"').next().unwrap();
                id == "g119909" || id.ends_with("_119909")
            })
            .count()
    }

    fn assert_outline(svg: &str) {
        assert!(outline_x_count(svg) > 0, "missing x in standalone SVG");
    }

    #[test]
    fn wide_undefined_command_keeps_arguments_as_siblings() {
        use mathema::render::arena::ArenaBoxKind;

        let count = if cfg!(debug_assertions) { 2048 } else { 12_288 };
        let parsed = mathema::from_latex(&format!(r"\foo{}", "{x}".repeat(count))).unwrap();
        let expr = parsed.compact_expr();
        mathema::ast::validate_compact_depth_with(&expr.arena, expr.roots, 2).unwrap();
        let mut arena = LayoutArena::new();
        let root = LayoutBuilder::new(MathStyle::Text, &RenderOptions::default())
            .layout(&mut arena, expr)
            .unwrap();
        let children = |id| {
            let ArenaBoxKind::HBox { children, .. } = arena.get(id).kind else {
                panic!("expected a horizontal box");
            };
            arena.children(children)
        };
        let command = children(root)[0].id;
        assert_eq!(children(command).len(), count + 1);

        // Width must not determine the call depth of any emitter.
        on_stack("wide command → SVG".into(), 2 << 20, move || {
            assert_eq!(outline_x_count(&parsed.to_svg().unwrap()), count);
            assert_eq!(
                parsed.to_svg_text().unwrap().matches(">𝑥</text>").count(),
                count
            );
        });
    }

    #[cfg(feature = "raster")]
    #[test]
    fn wide_undefined_command_draws_the_last_png_argument() {
        // Stay within the raster canvas limit even with the default font size.
        let parsed = mathema::from_latex(&format!(r"\foo{}", "{x}".repeat(2048))).unwrap();
        on_stack("wide command → PNG".into(), 2 << 20, move || {
            let image = tiny_skia::Pixmap::decode_png(&parsed.to_png().unwrap()).unwrap();
            // The name alone, at the left, would leave this end blank.
            assert!(image.width() > 2048);
            assert!(
                image
                    .pixels()
                    .chunks_exact(image.width() as usize)
                    .any(|row| row[row.len() - 16..].iter().any(|pixel| pixel.alpha() > 0))
            );
        });
    }

    fn check_heap(expr: &MathExpr) {
        let options = RenderOptions::default();
        let root = layout_expr(expr, MathStyle::Text, &options).unwrap();
        assert_text(&emit_svg(&root, &options).unwrap());
        assert_text(&render_to_svg_text(expr, &options).unwrap());
        assert_outline(&mathema::write_expr(expr, Format::Svg, &Config::default()).unwrap());
    }

    fn check_compact(expr: &CompactExpr) {
        let options = RenderOptions::default();
        let mut arena = LayoutArena::new();
        let root = LayoutBuilder::new(MathStyle::Text, &options)
            .layout(&mut arena, expr)
            .unwrap();
        assert_text(&emit_svg_arena(&arena, root, &options).unwrap());
    }

    #[test]
    fn deepest_operands_are_drawn() {
        for (shape, source, input) in boundary(0, 'x') {
            on_budget(format!("{shape} → heap layout and SVG"), || {
                check_heap(&read_heap(source, &input).unwrap());
            });
            on_budget(format!("{shape} → compact layout and SVG"), || {
                let parsed = parse(source, &input).unwrap();
                check_compact(parsed.compact_expr());
                assert_outline(&parsed.to_svg().unwrap());
                assert_text(&parsed.to_svg_text().unwrap());
            });
        }
    }

    #[cfg(feature = "raster")]
    fn assert_different_ink(two: &[u8], three: &[u8]) {
        let two = tiny_skia::Pixmap::decode_png(two).unwrap();
        let three = tiny_skia::Pixmap::decode_png(three).unwrap();
        // These digits have the same advance. Changing the operand must
        // affect the drawn pixels on the same canvas.
        assert_eq!(two.width(), three.width());
        assert_eq!(two.height(), three.height());
        assert!(
            two.pixels() != three.pixels(),
            "changing the operand had no effect"
        );
    }

    #[cfg(feature = "raster")]
    #[test]
    fn deepest_operands_change_the_png() {
        use raster::{RasterOptions, render_to_image};

        for ((shape, source, input), (_, _, other)) in
            boundary(0, '2').into_iter().zip(boundary(0, '3'))
        {
            on_budget(format!("{shape} → compact PNG"), || {
                let png = |bytes| parse(source, bytes).unwrap().to_png().unwrap();
                assert_different_ink(&png(&input), &png(&other));
            });
            on_budget(format!("{shape} → heap PNG"), || {
                let png = |bytes| {
                    let expr = read_heap(source, bytes).unwrap();
                    render_to_image(&expr, &RasterOptions::default()).unwrap()
                };
                assert_different_ink(&png(&input), &png(&other));
            });
        }
    }

    fn attributed(node: MathNode) -> MathNode {
        use mathema::ast::{FontSize, NodeAttrs, Rational};
        let size = NodeAttrs::with_size(FontSize::Points(Rational::new(12, 1)));
        MathNode::attributed(size, node)
    }

    fn multiline_array(node: MathNode) -> MathNode {
        let cell = vec![node, MathNode::LineBreak, MathNode::Identifier("y".into())];
        MathNode::array(
            vec![mathema::ast::ColumnAlign::Center],
            vec![vec![cell]],
            None,
            false,
        )
    }

    #[test]
    fn deepest_multiline_cells_fit_box_walks() {
        use mathema::ast::Rational;

        // Each array adds a grid, a stack of lines, and a horizontal box.
        // Exercise the full chain both during layout (scaling) and afterwards.
        let cells = |operand: &str| {
            (1..MAX_AST_DEPTH).fold(MathNode::Identifier(operand.into()), |node, _| {
                multiline_array(node)
            })
        };
        on_budget("scaled multiline array → SVG".into(), || {
            let scaled = MathNode::scaled(Rational::new(1, 2), cells("x"));
            // Use the heap path directly. Converting the cells to compact
            // Rows would push this particular tree past the compact limit.
            let heap = MathExpr::inline(vec![scaled]);
            let options = RenderOptions::default();
            let root = layout_expr(&heap, MathStyle::Text, &options).unwrap();
            assert_text(&emit_svg(&root, &options).unwrap());
        });
        #[cfg(feature = "raster")]
        on_budget("multiline array → PNG with diagnostics".into(), || {
            let png = |operand| {
                let expr = MathExpr::inline(vec![multiline_array(cells(operand))]);
                raster::render_to_image_with_diagnostics(&expr, &raster::RasterOptions::default())
                    .unwrap()
                    .0
            };
            assert_different_ink(&png("2"), &png("3"));
        });
    }

    #[test]
    fn compact_arrays_can_contain_cells_without_rows() {
        use mathema::ast::{ColumnAlign, FontSize, NodeAttrs, Rational};

        on_budget("compact arrays with direct cells → SVG".into(), || {
            let mut arena = AstArena::new();
            let name = arena.push_str("x");
            let mut node = arena.push_node(CompactNode::Identifier(name));
            let center = arena.push_node(CompactNode::ColAlign(ColumnAlign::Center));
            let columns = arena.push_children(&[center]).unwrap();
            let size = NodeAttrs::with_size(FontSize::Points(Rational::new(12, 1)));
            for _ in 0..MAX_AST_DEPTH {
                let cells = arena.push_children(&[node]).unwrap();
                node = arena.push_node(CompactNode::array(
                    columns, cells, 1, 100, false, false, 0, 0,
                ));
                arena.add_attrs(node, &size).unwrap();
            }
            let roots = arena.push_children(&[node]).unwrap();
            check_compact(&CompactExpr::new(arena, roots, DisplayStyle::Inline));
        });
    }

    #[test]
    fn wrappers_and_containers_at_max_depth() {
        use MathNode as M;
        use mathema::ast::{
            AccentPosition, BoxShape, ColumnAlign::Center, FencedItem, FractionKind, LimitStyle,
            MathAtomType, MatrixKind, OperatorNameForm, PhantomKind, Rational, StrokeKind,
            TextStyle, validate_ast_depth_with, validate_compact_depth_with,
        };

        fn y() -> M {
            M::Identifier("y".into())
        }

        /// The branches of a choice that the text style does not draw.
        fn z() -> M {
            M::Identifier("z".into())
        }

        /// Every `y` the tree holds, so a dropped sibling is noticed.
        fn count_y(expr: &MathExpr) -> usize {
            use mathema::ast::visit::{Visitor, Walk, walk_node};
            struct Count(usize);
            impl Visitor for Count {
                fn visit_node(&mut self, node: &M, walk: Walk<'_>) {
                    self.0 += usize::from(matches!(node, M::Identifier(name) if name == "y"));
                    walk_node(self, node, walk);
                }
            }
            let mut count = Count(0);
            count.visit_expr(expr).unwrap();
            count.0
        }

        fn one_cell(n: M) -> Vec<Vec<Vec<M>>> {
            // A lone alignment override replaces the compact cell's Row.
            // Keep the ordinary Row for a consistent two-edge compact path.
            let cell = if matches!(n, M::AlignedCell { .. } | M::SpannedCell { .. }) {
                vec![n, y()]
            } else {
                vec![n]
            };
            vec![vec![cell]]
        }

        // Each cost is the number of AST edges down to the previous node.
        // In particular a size on each of 128 arrays still fits at depth 128.
        // A heap attribute directly inside another is a level. Compaction
        // merges the two, so only the heap half runs for that wrapper: its
        // compact tree is that of "attributed".
        type Wrap = fn(M) -> M;
        let wrappers: &[(&str, usize, Wrap)] = &[
            ("bare", 0, |n| n),
            ("attributed", 0, attributed),
            ("doubly attributed", 1, |n| attributed(attributed(n))),
            ("row", 1, |n| M::Row(vec![n])),
            ("style and size", 1, |n| {
                M::Row(vec![M::StyleSwitch(1), M::SizeSwitch(3), n])
            }),
            ("styled", 1, |n| M::Styled(TextStyle::Normal, vec![n])),
            ("color", 1, |n| M::color("red".into(), n)),
            ("atom", 1, |n| M::math_atom(MathAtomType::Ord, n)),
            ("operator", 1, |n| {
                M::structured_operator(n, OperatorNameForm::Unstarred)
            }),
            ("aligned cell", 1, |n| M::aligned_cell(Center, n)),
            ("spanned cell", 1, |n| {
                M::spanned_cell(Center, 1, vec![], vec![], n)
            }),
            ("phantom", 1, |n| {
                M::Phantom(Box::new(n), PhantomKind::SmashBoth)
            }),
            ("reflect", 1, |n| M::reflect(n, false)),
            ("box", 1, |n| M::boxed(n, None, None, BoxShape::Framed)),
            ("actuarial", 1, |n| M::actuarial(n, false)),
            ("cancel", 1, |n| M::cancel(StrokeKind::Cross, n)),
            ("scaled", 1, |n| M::scaled(Rational::new(1, 1), n)),
            ("raise", 1, |n| {
                M::raise_box(Rational::new(0, 1), None, None, n)
            }),
            ("accent", 1, |n| {
                M::accent(n, '\u{302}', AccentPosition::Above, true)
            }),
            ("sqrt", 1, |n| M::Sqrt(Box::new(n))),
        ];
        // Compaction adds a Row to each ordinary table cell. An undefined
        // command's argument counts as a group in both representations.
        let containers: &[(&str, usize, usize, Wrap)] = &[
            ("array", 1, 2, |n| {
                M::array(vec![Center], one_cell(n), None, false)
            }),
            ("multiline array", 1, 2, multiline_array),
            ("native array", 1, 2, |n| {
                M::native_array(vec![Center], one_cell(n), None, false, true, 1, 1, 0, 0)
            }),
            ("matrix", 1, 2, |n| {
                M::matrix(MatrixKind::Matrix, Center, one_cell(n))
            }),
            ("row", 1, 1, |n| M::Row(vec![n])),
            ("multiline row", 1, 1, |n| {
                M::Row(vec![n, M::LineBreak, y()])
            }),
            ("styled row", 1, 1, |n| {
                M::Styled(TextStyle::Normal, vec![n, y()])
            }),
            ("arguments", 2, 2, |n| {
                M::undefined_command(r"\foo".into(), vec![vec![n]])
            }),
            ("fence", 1, 1, |n| {
                M::fenced("(".into(), ")".into(), vec![FencedItem::Element(n)])
            }),
            ("middle fence", 1, 1, |n| {
                let items = vec![
                    FencedItem::Element(y()),
                    FencedItem::Middle("|".into()),
                    FencedItem::Element(n),
                ];
                M::fenced("(".into(), ")".into(), items)
            }),
            ("subscript", 1, 1, |n| M::subscript(y(), n)),
            ("superscript", 1, 1, |n| M::superscript(y(), n)),
            ("subsup", 1, 1, |n| M::sub_sup(n, y(), y())),
            ("prescripts", 1, 1, |n| {
                M::pre_scripts(n, Some(y()), Some(y()))
            }),
            ("overscript", 1, 1, |n| M::overscript(y(), n, false)),
            ("underscript", 1, 1, |n| M::underscript(y(), n, false)),
            ("under over", 1, 1, |n| M::under_over(n, y(), y(), false)),
            ("fraction", 1, 1, |n| {
                M::fraction(FractionKind::Normal, n, y())
            }),
            ("sqrt", 1, 1, |n| M::Sqrt(Box::new(n))),
            ("root", 1, 1, |n| M::root(y(), n)),
            ("nary", 1, 1, |n| {
                M::nary('∑', Some(y()), Some(y()), n, LimitStyle::AboveBelow)
            }),
            ("accent", 1, 1, |n| {
                M::accent(n, '\u{302}', AccentPosition::Above, true)
            }),
            ("choice", 1, 1, |n| M::math_choice(z(), n, z(), z())),
            // A table inside a script inside a fraction.
            ("fraction of a scripted array", 3, 4, |n| {
                let array = M::array(vec![Center], one_cell(n), None, false);
                M::fraction(FractionKind::Normal, M::superscript(y(), array), y())
            }),
        ];
        for &(wrapper, extra, wrap) in wrappers {
            for &(container, heap_cost, compact_cost, enclose) in containers {
                let tree = |cost: usize, extra: usize| {
                    let mut node = M::Identifier("x".into());
                    let step = cost + extra;
                    for _ in 0..MAX_AST_DEPTH / step {
                        node = wrap(enclose(node));
                    }
                    for _ in 0..MAX_AST_DEPTH % step {
                        node = M::Row(vec![node]);
                    }
                    MathExpr::inline(vec![node])
                };
                let heap = tree(heap_cost, extra);
                let compact_tree = tree(compact_cost, extra);
                let (heap_y, compact_y) = (count_y(&heap), count_y(&compact_tree));
                on_budget(format!("{wrapper} × {container}"), || {
                    let options = RenderOptions::default();
                    assert!(validate_ast_depth_with(&heap, MAX_AST_DEPTH - 1).is_err());
                    // An explicit face or a structured operator sets x upright.
                    // The undrawn branches of a choice hold `z`.
                    let check = |output: &str, [x, y, z]: [usize; 3], expected_y| {
                        let case = format!("{wrapper} × {container} → {output}");
                        assert_eq!(x, 1, "{case} lost x");
                        assert_eq!(y, expected_y, "{case} lost y");
                        assert_eq!(z, 0, "{case} drew an undrawn branch");
                    };
                    let glyphs = ['𝑥', 'x', '𝑦', 'y', '𝑧', 'z'];
                    let text = |output, svg: String, y| {
                        let count = |i: usize| text_count(&svg, &glyphs[i..i + 2]);
                        check(output, [count(0), count(2), count(4)], y);
                    };
                    let outline = |output, svg: String, y| {
                        let count = |i: usize| outline_count(&svg, &glyphs[i..i + 2]);
                        check(output, [count(0), count(2), count(4)], y);
                    };
                    let root = layout_expr(&heap, MathStyle::Text, &options).unwrap();
                    text("heap text SVG", emit_svg(&root, &options).unwrap(), heap_y);
                    // Compaction adds a Row to each table cell (see
                    // `compact_cost`), so a heap route that compacts first
                    // rejects such a tree with the typed depth error.
                    let deeper = CompactExpr::from_math_expr(&heap).is_ok_and(|compact| {
                        validate_compact_depth_with(&compact.arena, compact.roots, MAX_AST_DEPTH)
                            .is_err()
                    });
                    // Standalone SVG always lays out the compact tree.
                    let config = Config::default();
                    let svg = mathema::write_expr(&heap, Format::Svg, &config);
                    if let Some(svg) = unless_too_deep(deeper, svg) {
                        outline("heap standalone SVG", svg, heap_y);
                    }
                    // Heap raster compacts only an attributed tree.
                    #[cfg(feature = "raster")]
                    if let Some(png) = unless_too_deep(
                        deeper && wrapper.ends_with("attributed"),
                        raster::render_to_image(&heap, &Default::default()),
                    ) {
                        assert_ink(&png);
                    }

                    if wrapper == "doubly attributed" {
                        return;
                    }
                    let compact = CompactExpr::from_math_expr(&compact_tree).unwrap();
                    assert!(
                        validate_compact_depth_with(
                            &compact.arena,
                            compact.roots,
                            MAX_AST_DEPTH - 1
                        )
                        .is_err()
                    );
                    let mut arena = LayoutArena::new();
                    let root = LayoutBuilder::new(MathStyle::Text, &options)
                        .layout(&mut arena, &compact)
                        .unwrap();
                    text(
                        "compact text SVG",
                        emit_svg_arena(&arena, root, &options).unwrap(),
                        compact_y,
                    );
                    let prepared = prepare_render_compact(&compact, &options).unwrap();
                    outline(
                        "compact standalone SVG",
                        prepared.to_svg(&options).unwrap(),
                        compact_y,
                    );
                    #[cfg(feature = "raster")]
                    assert_ink(&prepared.to_image(&Default::default()).unwrap());
                });
            }
        }
    }

    /// The output, or `None` after checking that a tree known to be too deep
    /// was rejected with the typed depth error.
    fn unless_too_deep<T>(too_deep: bool, result: mathema::Result<T>) -> Option<T> {
        if too_deep {
            assert!(matches!(
                result,
                Err(Error::LimitExceeded {
                    kind: LimitKind::Depth,
                    ..
                })
            ));
            None
        } else {
            Some(result.unwrap())
        }
    }

    /// Count the drawn glyphs of `chars` in a `<text>` SVG.
    fn text_count(svg: &str, chars: &[char]) -> usize {
        let mut runs = svg.split("</text>").collect::<Vec<_>>();
        runs.pop();
        runs.iter()
            .map(|run| {
                let content = &run[run.rfind('>').unwrap() + 1..];
                content.chars().filter(|c| chars.contains(c)).count()
            })
            .sum()
    }

    /// Count the drawn outlines of `chars` in a standalone SVG, in any face.
    fn outline_count(svg: &str, chars: &[char]) -> usize {
        svg.split("<use href=\"#")
            .skip(1)
            .filter(|tail| {
                let id = tail.split('"').next().unwrap();
                chars.iter().any(|&c| {
                    let cp = u32::from(c);
                    id == format!("g{cp}") || id.ends_with(&format!("_{cp}"))
                })
            })
            .count()
    }

    #[cfg(feature = "raster")]
    fn assert_ink(png: &[u8]) {
        let image = tiny_skia::Pixmap::decode_png(png).unwrap();
        assert!(image.pixels().iter().any(|pixel| pixel.alpha() > 0));
    }

    fn heap_tree(depth: usize, operand: &str) -> MathExpr {
        let mut node = MathNode::Identifier(operand.into());
        for _ in 0..depth {
            // An attribute on a node is not another level of the AST.
            node = attributed(MathNode::Row(vec![node]));
        }
        MathExpr::inline(vec![node])
    }

    fn compact_tree(depth: usize, operand: &str) -> CompactExpr {
        let mut arena = AstArena::new();
        let name = arena.push_str(operand);
        let mut node = arena.push_node(CompactNode::Identifier(name));
        for _ in 0..depth {
            node = arena.push_node(CompactNode::Sqrt(node));
        }
        let roots = arena.push_children(&[node]).unwrap();
        CompactExpr::new(arena, roots, DisplayStyle::Inline)
    }

    #[test]
    fn deepest_caller_trees_are_drawn() {
        on_budget("caller trees → layout, SVG and PNG".into(), || {
            let options = RenderOptions::default();
            let heap = heap_tree(MAX_AST_DEPTH, "x");
            let compact = compact_tree(MAX_AST_DEPTH, "x");
            check_heap(&heap);
            check_compact(&compact);
            assert_outline(&render_to_svg_standalone_compact(&compact, &options).unwrap());
            assert_text(&render_to_svg_text_compact(&compact, &options).unwrap());
            for prepared in [
                prepare_render(&heap, &options).unwrap(),
                prepare_render_compact(&compact, &options).unwrap(),
            ] {
                assert_outline(&prepared.to_svg(&options).unwrap());
                assert_text(&prepared.to_svg_text(&options).unwrap());
            }

            #[cfg(feature = "raster")]
            {
                use raster::{RasterOptions, render_to_image, render_to_image_compact};
                let options = RasterOptions::default();
                let heap_png =
                    |digit| render_to_image(&heap_tree(MAX_AST_DEPTH, digit), &options).unwrap();
                let compact_png = |digit| {
                    render_to_image_compact(&compact_tree(MAX_AST_DEPTH, digit), &options).unwrap()
                };
                assert_different_ink(&heap_png("2"), &heap_png("3"));
                assert_different_ink(&compact_png("2"), &compact_png("3"));
            }
        });
    }

    fn assert_depth_error<T>(result: mathema::Result<T>) {
        assert!(matches!(
            result,
            Err(Error::LimitExceeded {
                kind: LimitKind::Depth,
                limit: MAX_AST_DEPTH,
                ..
            })
        ));
    }

    #[test]
    fn caller_trees_one_level_too_deep_are_rejected() {
        on_budget("caller trees → depth error".into(), || {
            let options = RenderOptions::default();
            let heap = heap_tree(MAX_AST_DEPTH + 1, "x");
            let compact = compact_tree(MAX_AST_DEPTH + 1, "x");
            assert_depth_error(layout_expr(&heap, MathStyle::Text, &options));
            let mut arena = LayoutArena::new();
            assert_depth_error(
                LayoutBuilder::new(MathStyle::Text, &options).layout(&mut arena, &compact),
            );
            assert!(arena.is_empty());
            assert_depth_error(prepare_render(&heap, &options));
            assert_depth_error(prepare_render_compact(&compact, &options));
            assert_depth_error(render_to_svg_standalone(&heap, &options));
            assert_depth_error(render_to_svg_text(&heap, &options));
            assert_depth_error(render_to_svg_standalone_compact(&compact, &options));
            assert_depth_error(render_to_svg_text_compact(&compact, &options));
            #[cfg(feature = "raster")]
            {
                let options = raster::RasterOptions::default();
                assert_depth_error(raster::render_to_image(&heap, &options));
                assert_depth_error(raster::render_to_image_compact(&compact, &options));
            }
        });
    }
}

#[test]
fn next_level_is_refused() {
    for (shape, source, input) in boundary(1, 'x') {
        on_budget(format!("{shape} → one deeper"), || {
            let check = |error: Error| {
                assert!(
                    matches!(
                        error,
                        Error::LimitExceeded {
                            kind: LimitKind::Depth,
                            limit: MAX_AST_DEPTH,
                            ..
                        }
                    ) || matches!(&error, Error::MathmlParse { message, .. }
                        if matches!(source, Source::Mathml) && message.contains("maximum nesting depth")),
                    "{shape}: {error:?}"
                );
            };
            check(parse(source, &input).unwrap_err());
            // OMML and MathML can fit inside the XML limit but lower to a
            // tree too deep for rendering. Check that boundary as well.
            match read_heap(source, &input) {
                Err(error) => check(error),
                #[cfg(feature = "render")]
                Ok(expr) => {
                    check(mathema::write_expr(&expr, Format::Svg, &Config::default()).unwrap_err())
                },
                #[cfg(not(feature = "render"))]
                Ok(_) => {},
            }
        });
    }
}

/// What a caller may do with a parsed formula; each runs on its own thread.
fn stages() -> Vec<(&'static str, Stage)> {
    vec![
        (
            "parse",
            Box::new(|source, input| {
                let parsed = parse(source, input);
                assert!(parsed.is_ok(), "the deepest accepted nesting is refused");
            }),
        ),
        ("LaTeX", convert(|parsed| drop(parsed.to_latex()))),
        ("MathML", convert(|parsed| drop(parsed.to_mathml()))),
        ("OMML", convert(|parsed| drop(parsed.to_omml()))),
        (
            "UnicodeMath",
            convert(|parsed| drop(parsed.to_unicode_math())),
        ),
        ("MTEF", convert(|parsed| drop(parsed.to_mtef()))),
        (
            "heap tree normalized",
            Box::new(|source, input| {
                let mut expr = read_heap(source, input).unwrap();
                mathema::ast::normalize::normalize_expr(&mut expr).unwrap();
            }),
        ),
        ("heap tree → LaTeX", heap(Format::LaTeX)),
        ("heap tree → MathML", heap(Format::MathML)),
        ("heap tree → OMML", heap(Format::Omml)),
        ("heap tree → UnicodeMath", heap(Format::UnicodeMath)),
        ("heap tree → MTEF", heap(Format::Mtef)),
    ]
}

/// Run `work` on a thread with [`BUDGET`] bytes of stack, named for the
/// overflow message.
fn on_budget(name: String, work: impl FnOnce() + Send) {
    on_stack(name, BUDGET, work);
}

fn on_stack(name: String, size: usize, work: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name(name)
            .stack_size(size)
            .spawn_scoped(scope, work)
            .unwrap()
            .join()
            .unwrap();
    });
}

#[test]
fn accepted_nesting_fits_the_budget() {
    let budget = BUDGET >> 10;
    for (shape, source, input) in boundary(0, 'x') {
        for (stage, run) in stages() {
            on_budget(format!("{shape} → {stage} on {budget} KiB"), || {
                run(source, &input)
            });
        }
    }
}

#[test]
fn refused_nesting_fits_the_budget() {
    let budget = BUDGET >> 10;
    for (shape, source, input) in refused() {
        on_budget(
            format!("{shape} 20000 deep → parse on {budget} KiB"),
            || {
                let error = parse(source, &input).unwrap_err();
                let heap = read_heap(source, &input).unwrap_err();
                // A reader stops at the limit with its own error; the depth
                // check of the tree stops what nests without recursion.
                for error in [error, heap] {
                    if matches!(source, Source::Latex | Source::UnicodeMath | Source::Mtef) {
                        assert!(
                            matches!(
                                error,
                                Error::LimitExceeded {
                                    kind: LimitKind::Depth,
                                    ..
                                }
                            ),
                            "{shape}: {error:?}"
                        );
                    }
                }
            },
        );
    }
}
