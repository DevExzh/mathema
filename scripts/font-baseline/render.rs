//! Compiled as a test module in the selected renderer revision.
use super::*;
use arena::{ArenaBoxKind, LayoutArena, LayoutBoxId};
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

// JPEG uses white for the default background. Its only permitted input change
// during the AA cutover is the coverage already checked in the white PNG.
fn jpeg_from_white_png(path: &Path) -> Vec<u8> {
    let mut png = png::Decoder::new(std::io::BufReader::new(fs::File::open(path).unwrap()))
        .read_info()
        .unwrap();
    let mut rgba = vec![0; png.output_buffer_size().unwrap()];
    let info = png.next_frame(&mut rgba).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    let mut rgb = Vec::new();
    for &[r, g, b, a] in rgba[..info.buffer_size()].as_chunks::<4>().0 {
        assert_eq!(a, 255);
        rgb.extend([r, g, b]);
    }
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 90)
        .encode(
            &rgb,
            info.width.try_into().unwrap(),
            info.height.try_into().unwrap(),
            jpeg_encoder::ColorType::Rgb,
        )
        .unwrap();
    jpeg
}

#[test]
fn capture_renderer() {
    let dir = std::env::var_os("MATHEMA_BASELINE_DIR").unwrap();
    let dir = Path::new(&dir);
    for sub in ["traces", "svg", "images"] {
        fs::create_dir_all(dir.join(sub)).unwrap();
    }
    fs::write(dir.join("traces/thresholds.txt"), thresholds()).unwrap();
    fs::write(dir.join("traces/font-layout.txt"), font_layout_trace()).unwrap();
    for line in include_str!("formulas.tsv").lines() {
        let mut columns = line.splitn(3, '\t');
        let name = columns.next().unwrap();
        let display = columns.next().unwrap().parse::<bool>().unwrap();
        let parsed = crate::from_latex(columns.next().unwrap()).unwrap();
        let heap = parsed.expr();
        let compact = parsed.compact_expr();
        let mut opts = RenderOptions {
            display_mode: Some(display),
            ..Default::default()
        };
        if name == "metadata" {
            opts.font_size_px = 12.5;
            opts.fg_color = "#74419e80".into();
        }
        let web = RenderOptions {
            display_mode: Some(display),
            font_size_px: opts.font_size_px,
            ..Default::default()
        };
        fs::write(
            dir.join(format!("svg/{name}.web.standalone.svg")),
            parsed.to_svg_with(&web).unwrap(),
        )
        .unwrap();
        fs::write(
            dir.join(format!("svg/{name}.web.text.svg")),
            parsed.to_svg_text_with(&web).unwrap(),
        )
        .unwrap();
        let style = if display {
            style::MathStyle::Display
        } else {
            style::MathStyle::Text
        };
        let mut trace = String::new();
        heap_trace(&mut trace, &layout::layout_expr(&heap, style, &opts));
        let mut arena = LayoutArena::new();
        let root = layout::LayoutBuilder::new(style, &opts).layout(&mut arena, compact);
        trace.push_str("arena\n");
        arena_trace(&mut trace, &arena, root);
        let prepared = prepare_render_compact(compact, &opts).unwrap();
        let geo = prepared.geometry(&opts).unwrap();
        writeln!(
            trace,
            "geometry {:x?}",
            [
                geo.width_px,
                geo.height_px,
                geo.baseline_px,
                geo.depth_px,
                geo.view_box_x_px
            ]
            .map(bits)
        )
        .unwrap();
        writeln!(
            trace,
            "diagnostics {:?}",
            prepared.svg_diagnostic_records(&opts).unwrap()
        )
        .unwrap();
        for (backend, mode) in [("standalone", SvgMode::Standalone), ("text", SvgMode::Text)] {
            let svg = SvgOptions::new(opts.clone())
                .with_mode(mode)
                .with_id_prefix("ref")
                .unwrap()
                .with_title("a < b & c")
                .with_aria_label("equation");
            let output = render_to_svg_compact_with_options(compact, &svg).unwrap();
            assert_eq!(
                output,
                prepared.to_svg_with_svg_options(&svg).unwrap(),
                "{name} prepared"
            );
            assert_eq!(
                output,
                render_to_svg_with_options(&heap, &svg).unwrap(),
                "{name} heap API"
            );
            fs::write(dir.join(format!("svg/{name}.{backend}.svg")), &output).unwrap();
            writeln!(
                trace,
                "limit {backend} {:?}",
                prepared
                    .to_svg_with_svg_options_and_limits(
                        &svg,
                        &SvgLimits::with_max_bytes(output.len() - 1)
                    )
                    .unwrap_err()
            )
            .unwrap();
            let heap_svg = if mode == SvgMode::Standalone {
                render_to_svg_standalone(&heap, &opts)
            } else {
                render_to_svg(&heap, &opts)
            }
            .unwrap();
            fs::write(dir.join(format!("svg/{name}.heap.{backend}.svg")), heap_svg).unwrap();
        }
        fs::write(dir.join(format!("traces/{name}.txt")), trace).unwrap();
        for scale in [1., 2.] {
            for bg in ["transparent", "white"] {
                let raster = raster::RasterOptions {
                    render: opts.clone(),
                    scale,
                    background: (bg == "white").then_some([255; 4]),
                    ..Default::default()
                };
                let image = parsed.to_png_with(&raster).unwrap();
                assert_eq!(image, prepared.to_png(&raster).unwrap());
                fs::write(dir.join(format!("images/{name}.{scale}.{bg}.png")), image).unwrap();
                if name == "fixed" || name == "metadata" {
                    let jpeg_opts = raster::RasterOptions {
                        format: raster::ImageFormat::Jpeg,
                        ..raster
                    };
                    let jpeg = parsed.to_jpeg_with(&jpeg_opts).unwrap();
                    assert_eq!(jpeg, prepared.to_jpeg(&jpeg_opts).unwrap());
                    fs::write(dir.join(format!("images/{name}.{scale}.{bg}.jpg")), jpeg).unwrap();
                }
            }
            if name == "fixed" || name == "metadata" {
                let expected =
                    jpeg_from_white_png(&dir.join(format!("images/{name}.{scale}.white.png")));
                for bg in ["transparent", "white"] {
                    assert_eq!(
                        fs::read(dir.join(format!("images/{name}.{scale}.{bg}.jpg"))).unwrap(),
                        expected
                    );
                }
            }
        }
    }
}
