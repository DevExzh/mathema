//! SVG↔PNG parity regression test.
//!
//! Renders each corpus formula to (a) a standalone embedded-font SVG rasterized
//! with `resvg`, and (b) a PNG via the raster backend, then measures the pixel
//! difference under a small alignment search. Both paths share the layout pass
//! and the embedded Latin Modern Math outlines, so they must look nearly
//! identical; this test guards against regressions in that parity.

#![cfg(feature = "raster")]

use mathema::render::RenderOptions;
use mathema::render::raster::{ImageFormat, RasterOptions};

fn rasterize_svg(svg: &str, scale: f32) -> Option<(u32, u32, Vec<u8>)> {
    use resvg::usvg;
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let w = (size.width() * scale).ceil() as u32;
    let h = (size.height() * scale).ceil() as u32;
    let mut pixmap = tiny_skia::Pixmap::new(w.max(1), h.max(1))?;
    pixmap.fill(tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some((w, h, pixmap.data().to_vec()))
}

fn decode_png(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .chunks(3)
            .flat_map(|c| [c[0], c[1], c[2], 255])
            .collect(),
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

fn luma(p: &[u8]) -> f64 {
    let a = p[3] as f64 / 255.0;
    let r = p[0] as f64 * a + 255.0 * (1.0 - a);
    let g = p[1] as f64 * a + 255.0 * (1.0 - a);
    let b = p[2] as f64 * a + 255.0 * (1.0 - a);
    0.299 * r + 0.587 * g + 0.114 * b
}

#[allow(clippy::too_many_arguments)]
fn diff_at(aw: u32, ah: u32, a: &[u8], bw: u32, bh: u32, b: &[u8], dx: i32, dy: i32) -> f64 {
    let w = aw.min(bw) as i32;
    let h = ah.min(bh) as i32;
    let mut total = 0.0;
    let mut count = 0u64;
    for y in 0..h {
        let by = y + dy;
        if by < 0 || by >= bh as i32 {
            continue;
        }
        for x in 0..w {
            let bx = x + dx;
            if bx < 0 || bx >= bw as i32 {
                continue;
            }
            let ai = ((y as u32 * aw + x as u32) * 4) as usize;
            let bi = ((by as u32 * bw + bx as u32) * 4) as usize;
            total += (luma(&a[ai..ai + 4]) - luma(&b[bi..bi + 4])).abs();
            count += 1;
        }
    }
    total / count.max(1) as f64 / 255.0
}

/// Best alignment within a small window, removing sub-pixel/canvas offsets.
fn compare(a: &(u32, u32, Vec<u8>), b: &(u32, u32, Vec<u8>)) -> f64 {
    let mut best = f64::INFINITY;
    for dy in -4i32..=4 {
        for dx in -4i32..=4 {
            let d = diff_at(a.0, a.1, &a.2, b.0, b.1, &b.2, dx, dy);
            if d < best {
                best = d;
            }
        }
    }
    best * 100.0
}

#[test]
fn svg_matches_png_on_corpus() {
    // Inline corpus so the test does not depend on gitignored test data.
    // (name, tex, display)
    let formulas: &[(&str, &str, bool)] = &[
        ("ident_ops", "x + y = z - w", false),
        (
            "script_designs",
            r"x^{y^{z_{ab}}} e^{\hat x^{\mathrm{ab}}}",
            true,
        ),
        ("frac_nested", r"\frac{a + \frac{b}{c}}{d - e}", true),
        (
            "sqrt_index",
            r"\sqrt{x} + \sqrt[3]{y} + \sqrt[n]{1+x^2}",
            true,
        ),
        ("supersub", "x^{2} + y_{i}^{2} + z_{i+1}^{2k}", false),
        ("double_integral", r"a\iint{\int}_11b", false),
        ("double_integral_display", r"a\iint b", true),
        ("quadruple_integral", r"\iiiint\limits_a^b x", true),
        ("dotted_integral", r"\idotsint\nolimits_a^b x", false),
        ("dotted_integral_display", r"\idotsint\limits_a^b x", true),
        ("same_side_brace", r"a\overset{o}{\overbrace{x}}b", false),
        ("empty_brace", r"a\sum{\bf\overbrace{}}'\bullet", false),
        ("labelled_brace", r"a\underset{o}{\overbrace{x}}b", false),
        (
            "sum_int_display",
            r"\sum_{i=1}^{n} i^2 + \int_{0}^{\infty} e^{-x} dx",
            true,
        ),
        (
            "matrix_p",
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
            true,
        ),
        (
            "matrix_b",
            r"\begin{bmatrix} 1 & 0 & 0 \\ 0 & 1 & 0 \\ 0 & 0 & 1 \end{bmatrix}",
            true,
        ),
        (
            "dashed_rules",
            r"\begin{array}{|c:c|} \hdashline a & b \\ \hline c & d \\ \hdashline e & f \end{array}",
            true,
        ),
        (
            "cases",
            r"f(x) = \begin{cases} x^2 & \text{if } x > 0 \\ 0 & \text{otherwise} \end{cases}",
            true,
        ),
        (
            "accents",
            r"\hat{x} + \widehat{xyz} + \vec{v} + \tilde{a} + \widetilde{abc} + \bar{y}",
            false,
        ),
        (
            "braces",
            r"\overbrace{a+b+c}^{n} + \underbrace{x+y}_{m}",
            true,
        ),
        (
            "delims_big",
            r"\left( \frac{1}{1 + \frac{1}{1 + x}} \right) \left[ \sum_k a_k \right]",
            true,
        ),
        // `\big`-family delimiters: MATH-table size variants, plus the
        // extensible assembly `\Big\uparrow` needs.
        (
            "big_family",
            r"\bigl( \Bigl[ \biggl\{ \Biggl\langle x \Biggr\rangle \biggr\} \Bigr] \bigr)",
            false,
        ),
        (
            "big_family_bars",
            r"\big| \Big\| \bigg/ \Bigg\backslash \big\uparrow \Bigg\uparrow \big.",
            false,
        ),
        (
            "big_family_sizes",
            r"x_{\big( a \Big]} \bigl\lgroup y \bigr\rgroup \Huge \Bigg\langle \Bigg/ \Big\uparrow",
            false,
        ),
        ("actuarial", r"A_{\angl n}+B_{\angl g}", true),
        ("mirrored", r"\mathreflectbox{b+\frac{x}{y}}", true),
        ("middle", r"\left\langle x \middle| y \right\rangle", true),
        ("quadratic", r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}", true),
        ("binom", r"\binom{n}{k} = \frac{n!}{k!(n-k)!}", true),
        ("nested_supersub", "e^{e^{e^{x}}} + a_{b_{c_{d}}}", false),
        ("color_boxed", r"\boxed{\color{red}{E = mc^2}}", false),
        (
            "integral_triple",
            r"\iiint_V f \, dV + \oint_C \vec{F} \cdot d\vec{r}",
            true,
        ),
        (
            "tall_frac_paren",
            r"\left( \frac{\frac{a}{b}}{\frac{c}{d}} \right)",
            true,
        ),
        // Glyphs missing from Latin Modern Math: recipe fallbacks (inline, in
        // text runs and as stretched delimiters) must match across backends.
        // Characters with no recipe (e.g. CJK) are deliberately excluded: the
        // SVG emitters keep them as `<text>` for the viewer's system fonts
        // while the PNG draws a hollow notdef box, so they intentionally differ.
        (
            "missing_glyph_fallbacks",
            r"a \Coloneqq b \bigstar \pitchfork \subseteqq \Game ⪵ \text{★⩴} \left⦃ \frac{x}{y} \right⦄",
            true,
        ),
    ];

    let scale = 2.0f32;
    let mut diffs = Vec::new();
    let mut worst = ("".to_string(), 0.0f64);

    for &(name, tex, display) in formulas {
        let render = RenderOptions::default().with_display_mode(Some(display));
        let parsed = mathema::from_latex(tex).unwrap_or_else(|e| panic!("{name}: parse: {e}"));

        let svg = mathema::render::render_to_svg_standalone_compact(parsed.compact_expr(), &render)
            .unwrap();
        let svg_img = rasterize_svg(&svg, scale).expect("resvg should rasterize");

        let ropts = RasterOptions::default()
            .with_render(render.clone())
            .with_format(ImageFormat::Png)
            .with_scale(scale as f64)
            .with_background(Some([255, 255, 255, 255]))
            .with_quality(90);
        let png_img = decode_png(&parsed.to_png_with(&ropts).unwrap()).expect("decode png");

        assert_eq!(
            (svg_img.0, svg_img.1),
            (png_img.0, png_img.1),
            "{name} canvas"
        );
        let diff = compare(&svg_img, &png_img);
        if diff > worst.1 {
            worst = (name.to_string(), diff);
        }
        diffs.push(diff);

        // Per-formula ceiling: embedded SVG and PNG share layout + outlines,
        // so any divergence beyond this means a real rendering bug (not AA noise).
        assert!(
            diff < 12.0,
            "{name}: SVG vs PNG differ by {diff:.2}% (>12%) — likely a real divergence"
        );
    }

    let avg = diffs.iter().sum::<f64>() / diffs.len() as f64;
    println!(
        "SVG/PNG parity: avg {avg:.2}%, worst {} {:.2}%",
        worst.0, worst.1
    );
    assert!(
        avg < 5.0,
        "average SVG/PNG diff {avg:.2}% exceeds 5% — parity regression"
    );
}

#[test]
fn reflections_and_enclosures_are_valid_in_all_svg_outputs() {
    use mathema::reader::{Reader, latex::LatexReader};
    use mathema::render::{
        render_to_svg_standalone, render_to_svg_standalone_compact, render_to_svg_text,
        render_to_svg_text_compact,
    };
    let src = r"\mathreflectbox{b}+\angl n";
    let compact = LatexReader::parse_compact(src, &Default::default())
        .unwrap()
        .expr;
    let heap = compact.to_math_expr().unwrap();
    let opts = RenderOptions::default();
    for (svg, arena_svg) in [
        (
            render_to_svg_text(&heap, &opts).unwrap(),
            render_to_svg_text_compact(&compact, &opts).unwrap(),
        ),
        (
            render_to_svg_standalone(&heap, &opts).unwrap(),
            render_to_svg_standalone_compact(&compact, &opts).unwrap(),
        ),
    ] {
        for output in [&svg, &arena_svg] {
            resvg::usvg::Tree::from_str(output, &resvg::usvg::Options::default()).unwrap();
        }
        assert_eq!(
            svg, arena_svg,
            "heap and compact transforms and rule positions"
        );
    }
}

/// Scripts and scripts of scripts are drawn with their own designs by both
/// backends: at a large scale the outlines must agree closely.
#[test]
fn script_designs_match_at_a_large_scale() {
    use mathema::render::layout::{BoxKind, LayoutBox, layout_expr};
    use mathema::render::style::MathStyle;
    // (The base glyph drawn instead differs by 2.1, 3.1 and 3.6%.)
    for (tex, limit) in [
        (r"x^{y^{z}}", 1.6),
        (r"\text{T}_{\text{T}_{\text{T}}}", 2.2),
        (r"a_{\Gamma_{\Gamma}}", 2.6),
    ] {
        let render = RenderOptions::default();
        let parsed = mathema::from_latex(tex).unwrap();
        let svg = mathema::render::render_to_svg_standalone_compact(parsed.compact_expr(), &render)
            .unwrap();
        let svg_img = rasterize_svg(&svg, 4.0).expect("resvg should rasterize");
        let ropts = RasterOptions::default()
            .with_render(render.clone())
            .with_format(ImageFormat::Png)
            .with_scale(4.0)
            .with_background(Some([255, 255, 255, 255]))
            .with_quality(90);
        let png_img = decode_png(&parsed.to_png_with(&ropts).unwrap()).expect("decode png");
        let diff = compare(&svg_img, &png_img);
        assert!(diff < limit, "{tex}: SVG vs PNG differ by {diff:.3}%");
        // The innermost script is in the designs for scripts of scripts.
        fn fonts(b: &LayoutBox, out: &mut Vec<String>) {
            match &b.kind {
                BoxKind::Glyph { font, .. } => out.push(format!("{font:?}")),
                BoxKind::HBox { children, .. } | BoxKind::VBox { children, .. } => {
                    for child in children {
                        fonts(&child.layout, out);
                    }
                },
                _ => {},
            }
        }
        let mut found = Vec::new();
        fonts(
            &layout_expr(&parsed.expr(), MathStyle::Text, &render).unwrap(),
            &mut found,
        );
        assert_eq!(
            found.last().map(String::as_str),
            Some("MathScriptScript"),
            "{tex}"
        );
    }
}

#[test]
fn translucent_rule_has_the_same_composite_color_in_svg_and_png() {
    let equation = mathema::from_latex(r"\rule{2em}{1em}").unwrap();
    for css in ["rgba(255,0,0,0.5)", "#ff000080", "hsla(0,100%,50%,0.5)"] {
        let render = RenderOptions::default()
            .with_font_size_px(40.0)
            .with_fg_color(css);
        let svg = equation.to_svg_with(&render).unwrap();
        let png = equation
            .to_png_with(
                &RasterOptions::default()
                    .with_render(render)
                    .with_background(Some([255; 4])),
            )
            .unwrap();
        for (w, h, pixels) in [rasterize_svg(&svg, 1.0).unwrap(), decode_png(&png).unwrap()] {
            let center = ((h / 2 * w + w / 2) * 4) as usize;
            let px = &pixels[center..center + 4];
            assert_eq!(px[0], 255, "{css}: {px:?}");
            assert!(
                px[1].abs_diff(127) <= 1 && px[2].abs_diff(127) <= 1,
                "{css}: {px:?}"
            );
            assert_eq!(px[3], 255);
        }
    }
}

#[test]
fn wide_accent_ink_spans_the_base_without_clipping() {
    use mathema::render::{layout::layout_expr, style::MathStyle};

    let render = RenderOptions::default().with_font_size_px(64.0);
    for (accent, base) in [
        ("widehat", "abc"),
        ("widecheck", "abc"),
        ("widetilde", "abc"),
    ] {
        // The phantom keeps the advance and removes the base ink, so both the
        // vector bounds and the raster columns measure just the accent.
        let parsed = mathema::from_latex(&format!(r"\{accent}{{\phantom{{{base}}}}}")).unwrap();
        let width = layout_expr(&parsed.expr(), MathStyle::Text, &render)
            .unwrap()
            .width
            * render.font_size_px;
        let svg = parsed.to_svg_with(&render).unwrap();
        let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).unwrap();
        let bounds = tree.root().abs_bounding_box().unwrap();
        let left = (f64::from(tree.size().width()) - width) / 2.0;
        assert!(
            f64::from(bounds.left()) >= left - 0.02,
            "{accent}: {bounds:?}"
        );
        assert!(
            f64::from(bounds.right()) <= left + width + 0.02,
            "{accent}: {bounds:?}"
        );
        assert!((f64::from(bounds.width()) - width).abs() < 1.0);

        let png = parsed
            .to_png_with(&RasterOptions::default().with_render(render.clone()))
            .unwrap();
        let (w, _, pixels) = decode_png(&png).unwrap();
        let mut columns = (0..w as usize).filter(|&x| {
            pixels
                .chunks_exact(4 * w as usize)
                .any(|row| row[4 * x + 3] > 16)
        });
        let first = columns.next().unwrap();
        let last = columns.next_back().unwrap();
        assert!(
            first > 0 && last + 1 < w as usize,
            "{accent} touches canvas"
        );
        assert!(
            ((last - first + 1) as f64 - width).abs() <= 1.0,
            "{accent}: {} vs {width}",
            last - first + 1
        );
    }
}

#[test]
fn large_font_keeps_a_margin_on_each_canvas() {
    let parsed = mathema::from_latex("x").unwrap();
    for size in [96.0, 200.0] {
        let render = RenderOptions::default().with_font_size_px(size);
        let svg = rasterize_svg(&parsed.to_svg_with(&render).unwrap(), 1.0).unwrap();
        let png = decode_png(
            &parsed
                .to_png_with(&RasterOptions::default().with_render(render))
                .unwrap(),
        )
        .unwrap();
        assert_eq!((svg.0, svg.1), (png.0, png.1));
        for (w, h, pixels) in [svg, png] {
            for (i, px) in pixels.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (i as u32 % w, i as u32 / w);
                if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
                    assert!(px[3] == 0 || px[..3] == [255; 3], "{size}px at {x},{y}");
                }
            }
        }
    }
}

/// Total darkness of an image: smashed and plain content paint the same ink.
fn ink(pixels: &[u8]) -> f64 {
    pixels.chunks(4).map(|p| 255.0 - luma(p)).sum()
}

#[test]
fn smashed_content_keeps_its_ink_on_the_canvas() {
    let render = RenderOptions::default().with_font_size_px(40.0);
    let raster = RasterOptions::default()
        .with_render(render.clone())
        .with_background(Some([255; 4]));
    let paint = |tex: &str| -> [f64; 2] {
        let parsed = mathema::from_latex(tex).unwrap_or_else(|e| panic!("{tex}: {e}"));
        let svg = parsed.to_svg_with(&render).unwrap();
        let png = parsed.to_png_with(&raster).unwrap();
        [
            ink(&rasterize_svg(&svg, 1.0).unwrap().2),
            ink(&decode_png(&png).unwrap().2),
        ]
    };
    for style in [
        r"\displaystyle",
        r"\textstyle",
        r"\scriptstyle",
        r"\scriptscriptstyle",
    ] {
        for body in ["-", "x", r"\sum", "g"] {
            let plain = paint(&format!("{style}{{{body}}}"));
            for smash in [r"\smash", r"\smash[t]", r"\smash[b]"] {
                let tex = format!("{style}{smash}{{{body}}}");
                let smashed = paint(&tex);
                // Reread from MathML too: the canvas comes from the same layout.
                let mathml =
                    mathema::convert(&tex, mathema::Format::LaTeX, mathema::Format::MathML)
                        .unwrap();
                let reread = mathema::from_mathml(&mathml).unwrap();
                let reread_ink = ink(&decode_png(&reread.to_png_with(&raster).unwrap()).unwrap().2);
                for (got, want) in smashed
                    .into_iter()
                    .chain([reread_ink])
                    .zip(plain.into_iter().chain([plain[1]]))
                {
                    assert!(
                        want > 0.0 && (got - want).abs() <= want * 0.1,
                        "{tex}: ink {got} vs unsmashed {want}"
                    );
                }
            }
        }
    }
}

#[test]
fn zero_advance_accents_and_wide_cancellations_keep_their_painted_margins() {
    for source in [
        r"\widehat{{}}",
        r"\widetilde{{}}",
        r"\xcancel{x^2+y^2}",
        r"\bcancel{\boxed{x^2+y^2}}",
    ] {
        let parsed = mathema::from_latex(source).unwrap();
        let render = mathema::RenderOptions::default().with_font_size_px(64.0);
        let png = parsed
            .to_png_with(
                &mathema::RasterOptions::default()
                    .with_render(render)
                    .with_background(None),
            )
            .unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        let mut ink = 0;
        for (i, px) in pixels.as_chunks::<4>().0.iter().enumerate() {
            if px[3] == 0 {
                continue;
            }
            ink += 1;
            let (x, y) = (i as u32 % info.width, i as u32 / info.width);
            assert!(
                x > 0 && y > 0 && x + 1 < info.width && y + 1 < info.height,
                "{source} at {x},{y}"
            );
        }
        assert!(ink > 0, "{source}");
    }
}
