//! Internal layout and font traces for the original renderer.
mod cases;
use super::*;
use arena::{ArenaBoxKind, LayoutArena, LayoutBoxId};
use cases::TraceLayout;
use layout::{BoxKind, LayoutBox};
use std::{fmt::Write, fs, path::Path};

fn bits(v: f64) -> u64 {
    v.to_bits()
}

// Both layout representations use the same record format. Children appear in draw order.
macro_rules! trace_node {
    ($kind:ident, $node:expr, $out:ident, $children:expr, $child:expr) => {{
        use $kind::*;
        let node = $node;
        write!(
            $out,
            "{:x?} ",
            [node.width, node.height, node.depth].map(bits)
        )
        .unwrap();
        match &node.kind {
            HBox { children } | VBox { children } => {
                writeln!(
                    $out,
                    "{}",
                    if matches!(node.kind, HBox { .. }) {
                        "H"
                    } else {
                        "V"
                    }
                )
                .unwrap();
                ($children)($out, children);
            },
            Boxed {
                child,
                padding,
                bg_color,
                border_color,
                ..
            } => {
                writeln!(
                    $out,
                    "box {:x} {bg_color:?} {border_color:?}",
                    bits(*padding)
                )
                .unwrap();
                ($child)($out, child);
            },
            Color { color, child } => {
                writeln!($out, "color {color:?}").unwrap();
                ($child)($out, child);
            },
            Reflected { child } => {
                writeln!($out, "reflect").unwrap();
                ($child)($out, child);
            },
            Glyph {
                ch,
                size,
                italic,
                font,
            } => writeln!($out, "glyph {ch:?} {:x} {italic} {font:?}", bits(*size)).unwrap(),
            Rule { thickness } => writeln!($out, "rule {:x}", bits(*thickness)).unwrap(),
            Kern => writeln!($out, "kern").unwrap(),
            Phantom => writeln!($out, "phantom").unwrap(),
            Delimiter {
                ch,
                target_height,
                scale,
            } => writeln!(
                $out,
                "delimiter {ch:?} {:x?}",
                [*target_height, *scale].map(bits)
            )
            .unwrap(),
            SvgPath(path) => writeln!($out, "path {path}").unwrap(),
            TextRun {
                text,
                size,
                italic,
                text_style,
            } => writeln!(
                $out,
                "text {text:?} {:x} {italic} {text_style:?}",
                bits(*size)
            )
            .unwrap(),
        }
    }};
}

fn heap_trace(out: &mut String, node: &LayoutBox) {
    let child = |out: &mut String, p: &layout::PositionedBox| {
        write!(out, "offset {:x?} ", [p.dx, p.dy].map(bits)).unwrap();
        heap_trace(out, &p.layout);
    };
    trace_node!(
        BoxKind,
        node,
        out,
        |out: &mut String, children: &Vec<_>| {
            for p in children {
                child(out, p);
            }
        },
        child
    );
}
fn arena_trace(out: &mut String, arena: &LayoutArena, id: LayoutBoxId) {
    let child = |out: &mut String, id: &LayoutBoxId| arena_trace(out, arena, *id);
    trace_node!(
        ArenaBoxKind,
        arena.get(id),
        out,
        |out: &mut String, span: &arena::LayoutSpan| {
            for p in arena.children(*span) {
                write!(out, "offset {:x?} ", [p.dx, p.dy].map(bits)).unwrap();
                child(out, &p.id);
            }
        },
        child
    );
}

fn thresholds() -> String {
    use glyph_variants::*;
    let mut out = String::new();
    for ch in (0..=0x10ffff).filter_map(char::from_u32) {
        for (axis, variants) in [('v', vertical_variants(ch)), ('h', horizontal_variants(ch))] {
            let Some(variants) = variants else { continue };
            for v in variants {
                for boundary in [
                    v.advance_em,
                    v.advance_em * 1.05,
                    v.advance_em / BIG_DELIM_MIN_FRACTION,
                ] {
                    for target in [boundary.next_down(), boundary, boundary.next_up()] {
                        let gid = |v: Option<VariantGlyph>| v.map(|v| v.glyph_id);
                        write!(out, "{axis} {} {:x} ", ch as u32, bits(target)).unwrap();
                        if axis == 'h' {
                            writeln!(out, "{:?}", gid(select_horizontal_variant(ch, target)))
                                .unwrap();
                            continue;
                        }
                        let big = big_delimiter_glyph(ch, target).map(|v| match v {
                            BigDelimiterGlyph::Variant(v) => i32::from(v.glyph_id),
                            BigDelimiterGlyph::Assembly => -1,
                        });
                        write!(
                            out,
                            "{:?} {:?} {big:?}",
                            gid(select_vertical_variant(ch, target)),
                            gid(delimiter_variant(ch, target))
                        )
                        .unwrap();
                        if let Some(a) = vertical_assembly(ch, target) {
                            write!(
                                out,
                                " {:x?}",
                                [a.width_em, a.ink_top_em, a.ink_bottom_em].map(bits)
                            )
                            .unwrap();
                            for p in a.placements {
                                write!(out, " {}@{:x}", p.glyph_id, bits(p.shift_em)).unwrap();
                            }
                        }
                        out.push('\n');
                    }
                }
            }
        }
    }
    out
}

fn font_layout_trace() -> String {
    use fonts_registry::FontId;
    let mut out = String::new();
    for ch in (0..=0x10ffff).filter_map(char::from_u32) {
        let cp = ch as u32;
        for (kind, m) in [
            ('m', math_table::font_glyph_metrics(ch)),
            ('u', math_table::font_glyph_metrics_upright(ch)),
        ] {
            if let Some(m) = m {
                writeln!(
                    out,
                    "{kind} {cp} {:x?}",
                    [m.width, m.height, m.depth, m.italic].map(bits)
                )
                .unwrap();
            }
        }
        if let Some(attachment) = math_table::top_accent_attachment(ch) {
            writeln!(out, "a {cp} {:x}", bits(attachment)).unwrap();
        }
        for alias in [FontId::MathScript, FontId::MathScriptScript] {
            if let Some(x) = fonts_registry::script_top_accent(alias, ch) {
                writeln!(out, "{alias:?} {cp} {:x}", bits(x)).unwrap();
            }
        }
        if glyph_fallback::needs_fallback(ch, FontId::Math) {
            for italic in [false, true] {
                let resolution = glyph_fallback::resolve(ch, italic);
                if resolution != glyph_fallback::Resolution::Notdef {
                    writeln!(out, "fallback {cp} {italic} {resolution:?}").unwrap();
                }
            }
        }
        if glyph_fallback::has_recipe(ch) {
            for shape in [
                glyph_fallback::glyph_shape(ch, 0.7),
                glyph_fallback::delimiter_shape(ch, 1.2, 2.5, 1.25),
            ] {
                writeln!(
                    out,
                    "recipe {cp} {:x?} {}",
                    [shape.width, shape.height, shape.depth].map(bits),
                    shape.path
                )
                .unwrap();
            }
        }
    }
    out
}

#[test]
fn baseline_internal_traces() {
    let dir = std::env::var_os("MATHEMA_INTERNAL_TRACE_DIR").unwrap();
    let dir = Path::new(&dir);
    fs::write(dir.join("thresholds.txt"), thresholds()).unwrap();
    fs::write(dir.join("font-layout.txt"), font_layout_trace()).unwrap();
    for (name, tex, opts) in cases::formulas() {
        let parsed = crate::from_latex(tex).unwrap();
        let heap = parsed.expr();
        let compact = parsed.compact_expr();
        let style = if opts.display_mode.unwrap() {
            style::MathStyle::Display
        } else {
            style::MathStyle::Text
        };
        let mut trace = String::new();
        heap_trace(
            &mut trace,
            &layout::layout_expr(&heap, style, &opts).for_trace(),
        );
        let mut arena = LayoutArena::new();
        let root = layout::LayoutBuilder::new(style, &opts)
            .layout(&mut arena, compact)
            .for_trace();
        trace.push_str("arena\n");
        arena_trace(&mut trace, &arena, root);
        fs::write(dir.join(format!("{name}.txt")), trace).unwrap();
    }
}
