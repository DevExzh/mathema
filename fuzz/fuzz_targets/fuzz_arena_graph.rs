#![no_main]
//! Exercise graph boundaries without relying on any reader to build the AST.
use libfuzzer_sys::fuzz_target;
use mathema::ast::normalize::{normalize_compact_expr, normalize_expr};
use mathema::ast::visit::{CompactMutVisitor, CompactVisitor, MutVisitor, Visitor};
use mathema::ast::{
    self, ColumnAlign, DisplayStyle, FractionKind, LimitStyle, NodeAttrs, SymbolKind, TextStyle,
};
use mathema::render::{self, arena::LayoutArena, layout, spacing, style::MathStyle};
use mathema::writer::{mathml::MathmlWriter, mtef::MtefWriter, omml::OmmlWriter};
use mathema::{
    AstArena, CompactExpr, CompactNode as N, Config, Format, NodeId, NodeSpan, RequestControl,
    StrId,
};

struct Walk;
impl Visitor for Walk {}
impl MutVisitor for Walk {}
impl CompactVisitor for Walk {}
impl CompactMutVisitor for Walk {}

fn graph(bytes: &[u8]) -> (CompactExpr, NodeId) {
    let mut arena = AstArena::new();
    // Exercise the depth and expansion boundaries even on short inputs.
    if let [opcode @ (0xf0 | 0xf1), count, ..] = *bytes {
        let mut id = arena.push_node(N::Identifier(StrId::EMPTY));
        for _ in 0..count {
            let wrapper = if opcode == 0xf0 {
                N::Sqrt(id)
            } else {
                N::Row(arena.push_children(&[id, id]).unwrap())
            };
            id = arena.push_node(wrapper);
        }
        let roots = arena.push_children(&[id]).unwrap();
        return (CompactExpr::new(arena, roots, DisplayStyle::Inline), id);
    }
    let mut foreign = AstArena::new();
    let mut bad = NodeId::NONE;
    let mut text = StrId::EMPTY;
    for _ in 0..40 {
        bad = foreign.push_node(N::Newline);
        text = foreign.push_str("foreign");
    }
    let outside = foreign.push_children(&[bad; 128]).unwrap();
    let len = bytes.len().div_ceil(4).clamp(1, 32);
    // Reserve real handles first, so any edge can point forward, back or to itself.
    let ids: Vec<_> = (0..len).map(|_| arena.push_node(N::Newline)).collect();
    let get = |x: u8| match x {
        255 => bad,
        254 => NodeId::NONE,
        _ => ids[x as usize % len],
    };
    let strings = [
        "", "x", "2", "=", "|", "∑", "(", "\\foo", "red", "α", "\u{2061}",
    ];
    for (i, chunk) in bytes.chunks(4).take(len).enumerate() {
        let mut fields = [0; 4];
        fields[..chunk.len()].copy_from_slice(chunk);
        let [op, x, y, z] = fields;
        let (a, b, c) = (get(x), get(y), get(z));
        let s = if x == 255 {
            text
        } else {
            arena.push_str(strings[x as usize % strings.len()])
        };
        let list = if z == 255 {
            outside
        } else {
            arena.push_children(&[a, b, c][..(z % 4) as usize]).unwrap()
        };
        let node = match op % 32 {
            0 => N::Identifier(s),
            1 => N::Row(list),
            2 => N::Sqrt(a),
            3 => N::subscript(a, b),
            4 => N::fraction(FractionKind::Normal, a, b, None),
            5 => N::Number(s),
            6 => N::fenced(s, s, list),
            7 => N::Middle(s),
            8 => N::math_choice(a, b, c, a),
            9 => N::color(s, b),
            10 => N::Styled(TextStyle::Normal, list),
            11 => N::undefined_command(s, list),
            12 => N::array(NodeSpan::EMPTY, list, (x % 16).into(), y, false, true, 1, 1),
            13 => N::aligned_cell(ColumnAlign::Left, a),
            14 => N::spanned_cell(ColumnAlign::Center, x.into(), s, s, b),
            15 => N::Symbol(SymbolKind::LargeOp, s),
            16 => N::pre_scripts(a, b, c),
            17 => N::nary('∑', b, c, a, LimitStyle::Default),
            18 => N::Text(TextStyle::Normal, s),
            19 => N::StyleSwitch(x),
            20 => N::SizeScale(x),
            21 => N::superscript(a, b),
            22 => N::overscript(a, b, false),
            23 => N::structured_operator(a, ast::OperatorNameForm::Unstarred),
            24 => N::operator(s, LimitStyle::Default),
            25 => N::root(a, b),
            26 => N::ColAlign(ColumnAlign::Center),
            27 => N::Symbol(SymbolKind::Relation, s),
            28 => N::sub_sup(a, b, c),
            29 => N::array(list, list, 1, 100, false, false, 0, 0),
            30 => N::reflect(a, false),
            _ => N::Newline,
        };
        *arena.node_mut(ids[i]) = node;
    }
    let id = ids[0];
    let roots = match bytes.first().copied().unwrap_or(0) >> 6 {
        0 => arena.push_children(&[id]).unwrap(),
        1 => arena.push_children(&ids).unwrap(),
        2 => arena.push_children(&[id, id]).unwrap(),
        _ => outside,
    };
    (CompactExpr::new(arena, roots, DisplayStyle::Inline), id)
}

fuzz_target!(|bytes: &[u8]| {
    let (expr, id) = graph(bytes);
    let options = render::RenderOptions::default();
    let style = MathStyle::Display;
    let config = Config::default()
        .with_max_nodes(Some(512))
        .with_max_output_bytes(Some(4096));
    let pixels = mathema::RasterRequestLimits::with_max_pixels(1024);
    let formats = [
        Format::LaTeX,
        Format::MathML,
        Format::Omml,
        Format::UnicodeMath,
        Format::Mtef,
    ];
    // An independent budget prevents one failing operation masking the next.
    macro_rules! bounded {
        ($call:expr) => {{
            let _ = RequestControl::with_max_work(2048).scope(|| $call);
        }};
    }
    bounded!(ast::validate_compact_depth(&expr.arena, expr.roots));
    bounded!(expr.arena.clone().add_attrs(id, &NodeAttrs::stretched()));
    let mut edited = expr.clone();
    // Preserve attributes over a structural edit, including on a dead slot.
    let slot = edited.arena.push_node(N::Identifier(StrId::EMPTY));
    let attrs = NodeAttrs::with_size(ast::FontSize::Points(ast::Rational::new(12, 1)));
    bounded!(edited.arena.add_attrs(slot, &attrs));
    *edited.arena.try_node_mut_in_place(slot).unwrap() = N::color(StrId::EMPTY, id);
    if bytes.last().is_some_and(|b| b & 1 == 0) {
        edited.roots = edited.arena.push_children(&[slot]).unwrap();
    }
    bounded!(mathema::write_compact_expr(&edited, Format::LaTeX, &config));
    bounded!(normalize_compact_expr(&mut expr.clone()));
    bounded!(CompactVisitor::visit_expr(&mut Walk, &expr));
    bounded!(CompactVisitor::visit_root(&mut Walk, &expr.arena, id));
    bounded!(CompactMutVisitor::visit_root_mut(
        &mut Walk,
        &mut expr.arena.clone(),
        id
    ));
    bounded!(CompactMutVisitor::visit_expr_mut(
        &mut Walk,
        &mut expr.clone()
    ));
    bounded!(spacing::classify_node_c(&expr.arena, id));
    bounded!(layout::LayoutBuilder::new(style, &options).layout(&mut LayoutArena::new(), &expr));
    bounded!(render::prepare_render_compact(&expr, &options));
    bounded!(render::render_to_svg_text_compact_with_diagnostics(
        &expr, &options
    ));
    bounded!(render::render_to_svg_standalone_compact(&expr, &options));
    bounded!(
        mathema::render_to_image_compact_with_diagnostics_and_request_limits(
            &expr,
            &Default::default(),
            &pixels
        )
    );
    for format in formats {
        bounded!(mathema::write_compact_expr(&expr, format, &config));
        bounded!(mathema::write_compact_expr_with_diagnostics(
            &expr, format, &config
        ));
    }
    bounded!(MathmlWriter::write_with_options(
        &expr,
        &config,
        &Default::default()
    ));
    bounded!(OmmlWriter::write_with_options(
        &expr,
        &config,
        &Default::default()
    ));
    bounded!(OmmlWriter::write_paragraph(
        &mathema::OmmlParagraph::new(vec![expr.clone()]),
        &config,
        &Default::default()
    ));
    bounded!(MtefWriter::write_bytes(&expr, &config, &Default::default()));
    bounded!(mathema::error::CompactParseResult::new(expr.clone()).to_parse_result());
    if let Ok(mut heap) = RequestControl::with_max_work(2048).scope(|| expr.to_math_expr()) {
        if let Some(node) = heap.nodes.first() {
            bounded!(spacing::classify_node(node));
            bounded!(Visitor::visit_root(&mut Walk, node));
            bounded!(MutVisitor::visit_root_mut(&mut Walk, &mut node.clone()));
        }
        bounded!(Visitor::visit_expr(&mut Walk, &heap));
        bounded!(render::render_to_svg_text_with_diagnostics(&heap, &options));
        bounded!(render::render_to_svg_standalone(&heap, &options));
        bounded!({
            if let Ok(json) = serde_json::to_vec(&heap) {
                let _ = config
                    .deserialize_ast_slice(&json, serde_json::from_slice::<mathema::MathExpr>);
            }
            Ok(())
        });
        bounded!(MutVisitor::visit_expr_mut(&mut Walk, &mut heap));
        bounded!(CompactExpr::from_math_expr(&heap));
        bounded!(layout::layout_expr(&heap, style, &options));
        bounded!(render::prepare_render(&heap, &options));
        bounded!(mathema::render_to_image_with_request_limits(
            &heap,
            &Default::default(),
            &pixels
        ));
        for format in formats {
            bounded!(mathema::write_expr_with_diagnostics(&heap, format, &config));
            bounded!(mathema::write_expr(&heap, format, &config));
        }
        bounded!(normalize_expr(&mut heap));
    }
});
