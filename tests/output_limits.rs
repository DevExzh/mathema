use std::sync::{Arc, atomic::AtomicBool};

use mathema::ast::DisplayStyle;
use mathema::ast::arena::AstArena;
use mathema::writer::{
    Writer, latex::LatexWriter, mathml::MathmlWriter, omml::OmmlWriter,
    unicode_math::UnicodeMathWriter,
};
use mathema::{CompactExpr, CompactNode, NodeId, StrId};
use mathema::{Config, Format, OutputLimits, RequestControl, from_latex};

#[test]
fn bounded_writer_output_matches_unlimited_for_each_text_target() {
    let parsed = from_latex(r"\frac{a_{i+1}}{b^{2n+1}}").unwrap();
    let config = Config::default();
    let limits_for = |output: &str| OutputLimits::with_max_bytes(output.len());

    let latex = LatexWriter::write_compact(parsed.compact_expr(), &config).unwrap();
    assert_eq!(
        LatexWriter::write_compact_with_limits(parsed.compact_expr(), &config, &limits_for(&latex))
            .unwrap(),
        latex
    );
    let mathml = MathmlWriter::write_compact(parsed.compact_expr(), &config).unwrap();
    assert_eq!(
        MathmlWriter::write_compact_with_limits(
            parsed.compact_expr(),
            &config,
            &limits_for(&mathml)
        )
        .unwrap(),
        mathml
    );
    let omml = OmmlWriter::write_compact(parsed.compact_expr(), &config).unwrap();
    assert_eq!(
        OmmlWriter::write_compact_with_limits(parsed.compact_expr(), &config, &limits_for(&omml))
            .unwrap(),
        omml
    );
    let unicode = UnicodeMathWriter::write_compact(parsed.compact_expr(), &config).unwrap();
    assert_eq!(
        UnicodeMathWriter::write_compact_with_limits(
            parsed.compact_expr(),
            &config,
            &limits_for(&unicode)
        )
        .unwrap(),
        unicode
    );
}

#[test]
fn bounded_writer_stops_at_a_small_limit_and_cancellation() {
    let parsed = from_latex(&"x+".repeat(1000)).unwrap();
    let config = Config::default();
    for result in [
        LatexWriter::write_compact_with_limits(
            parsed.compact_expr(),
            &config,
            &OutputLimits::with_max_bytes(64),
        ),
        MathmlWriter::write_compact_with_limits(
            parsed.compact_expr(),
            &config,
            &OutputLimits::with_max_bytes(64),
        ),
        OmmlWriter::write_compact_with_limits(
            parsed.compact_expr(),
            &config,
            &OutputLimits::with_max_bytes(64),
        ),
        UnicodeMathWriter::write_compact_with_limits(
            parsed.compact_expr(),
            &config,
            &OutputLimits::with_max_bytes(64),
        ),
    ] {
        assert!(
            result.is_err(),
            "small output budget unexpectedly succeeded"
        );
    }

    let control = RequestControl::new();
    control.cancel();
    let limits = OutputLimits::unlimited().with_request_control(&control);
    assert!(
        MathmlWriter::write_compact_with_limits(parsed.compact_expr(), &config, &limits).is_err()
    );
    let external = Arc::new(AtomicBool::new(true));
    assert!(
        UnicodeMathWriter::write_compact_with_limits(
            parsed.compact_expr(),
            &config,
            &OutputLimits::unlimited().with_cancellation(external),
        )
        .is_err()
    );
}

#[test]
fn output_limits_retain_all_composed_request_controls() {
    let parsed = from_latex("x+y").unwrap();
    let first = RequestControl::new();
    let second = RequestControl::new();
    let limits = OutputLimits::unlimited()
        .with_request_control(&first)
        .with_request_control(&second);

    first.cancel();
    assert!(matches!(
        MathmlWriter::write_compact_with_limits(parsed.compact_expr(), &Config::default(), &limits),
        Err(mathema::Error::RequestCancelled)
    ));

    let first = RequestControl::new();
    let second = RequestControl::new();
    let limits = OutputLimits::unlimited()
        .with_request_control(&first)
        .with_request_control(&second);
    second.cancel();
    assert!(matches!(
        MathmlWriter::write_compact_with_limits(parsed.compact_expr(), &Config::default(), &limits),
        Err(mathema::Error::RequestCancelled)
    ));
}

#[test]
fn public_bounded_writers_validate_caller_compact_arenas() {
    let mut arena = AstArena::new();
    let root = arena.push_node(CompactNode::Identifier(StrId::EMPTY));
    let roots = arena.push_children(&[root]).unwrap();
    let _invalid = arena.push_node(CompactNode::superscript(NodeId::NONE, root));
    let expr = CompactExpr::new(arena, roots, DisplayStyle::Inline);
    let config = Config::default();
    let limits = OutputLimits::with_max_bytes(10_000);
    assert!(MathmlWriter::write_compact_with_limits(&expr, &config, &limits).is_err());
    assert!(OmmlWriter::write_compact_with_limits(&expr, &config, &limits).is_err());
    assert!(UnicodeMathWriter::write_compact_with_limits(&expr, &config, &limits).is_err());
    assert!(LatexWriter::write_compact_with_limits(&expr, &config, &limits).is_err());
    assert!(
        MathmlWriter::write_compact_with_diagnostics_and_limits(&expr, &config, &limits).is_err()
    );
    assert!(
        OmmlWriter::write_compact_with_diagnostics_and_limits(&expr, &config, &limits).is_err()
    );
    assert!(
        UnicodeMathWriter::write_compact_with_diagnostics_and_limits(&expr, &config, &limits)
            .is_err()
    );
    assert!(
        LatexWriter::write_compact_with_diagnostics_and_limits(&expr, &config, &limits).is_err()
    );
}

#[test]
fn source_scaled_budget_has_a_floor_a_ceiling_and_an_explicit_override() {
    assert_eq!(OutputLimits::for_input_bytes(0).max_bytes, Some(256 * 1024));
    assert_eq!(
        OutputLimits::for_input_bytes(16_384).max_bytes,
        Some(4_194_304)
    );
    assert_eq!(
        OutputLimits::for_input_bytes(usize::MAX).max_bytes,
        Some(8 << 20)
    );
    assert_eq!(OutputLimits::default().max_bytes, Some(8 << 20));
    assert_eq!(OutputLimits::unlimited().max_bytes, None);

    use mathema::Format;
    for target in [
        Format::LaTeX,
        Format::MathML,
        Format::Omml,
        Format::UnicodeMath,
        Format::Mtef,
    ] {
        let limited = Config::default().with_max_output_bytes(Some(0));
        let unlimited = limited.with_max_output_bytes(None);
        assert!(
            matches!(
                mathema::convert_with("x", Format::LaTeX, target, &limited),
                Err(mathema::Error::OutputLimit { limit: 0, .. })
            ),
            "{target}"
        );
        assert!(mathema::convert_with("x", Format::LaTeX, target, &unlimited).is_ok());
    }
}

// `large_byte_buffer` is used by the rendering tests only.
#[cfg_attr(not(feature = "render"), allow(dead_code))]
#[path = "support/allocations.rs"]
mod allocations;

/// The bytes requested while reading a MathML document, leniently.
fn mathml_read_allocations(source: &str) -> usize {
    thread_local! {
        static TOTAL: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    TOTAL.set(0);
    let config = mathema::Config::default().with_strictness(mathema::Strictness::Lenient);
    let parsed = allocations::observe(
        |_, size| TOTAL.set(TOTAL.get() + size),
        || mathema::from_mathml_with(source, &config),
    );
    if let Err(error) = parsed {
        panic!("{error}");
    }
    TOTAL.get()
}

/// An inline `style` is read in place: a long one costs about what the
/// same bytes in another attribute cost, whether one attribute holds them
/// or many do.
#[test]
fn reading_inline_styles_allocates_as_other_attributes_do() {
    const SIZE: usize = 4 * 1024 * 1024 - 4096;
    let check = |source: String| {
        let total = mathml_read_allocations(&source);
        let baseline = mathml_read_allocations(&source.replace(" style=", " class="));
        assert!(
            total <= 2 * baseline,
            "{}…: {total} bytes, {baseline} as a class",
            &source[..60]
        );
    };
    for (prefix, unit) in [
        ("color:", "("),
        ("padding:.3em;background:", "red "),
        ("", "a;"),
        ("padding:.3em;color:", "rgb( "),
        ("padding:.3em;color:", "var(--c) "),
    ] {
        for length in [60 * 1024, SIZE] {
            let style = format!("{prefix}{}", unit.repeat(length / unit.len()));
            let element = format!("<mpadded style=\"{style}\"><mi>x</mi></mpadded>");
            let count = (SIZE / element.len()).max(1);
            check(format!("<math>{}</math>", element.repeat(count)));
        }
    }
    check(format!(
        "<math><menclose notation=\"box\" style=\"{}\"><mi>x</mi></menclose></math>",
        "a;".repeat(SIZE / 2)
    ));
}

#[cfg(feature = "render")]
#[test]
fn default_svg_budget_rejects_983_kb_of_brace_groups() {
    let group = format!("{{{}}}", "x".repeat(3838));
    let source = group.repeat(256);
    assert_eq!(source.len(), 983_040);
    let parsed = from_latex(&source).unwrap();
    thread_local! {
        static LARGEST: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    let result = allocations::observe(
        |layout, size| {
            if allocations::large_byte_buffer(layout, size) {
                LARGEST.set(LARGEST.get().max(size));
            }
        },
        || parsed.to_svg(),
    );
    assert!(matches!(
        result,
        Err(mathema::Error::OutputLimit {
            limit: 8_388_608,
            ..
        })
    ));
    // Check the actual allocation requests, including String growth.
    let largest = LARGEST.get();
    assert!(
        (4096..=8_388_608).contains(&largest),
        "largest byte buffer: {largest}"
    );
    eprintln!("largest byte buffer during SVG rendering: {largest} bytes");
}

#[cfg(feature = "render")]
#[test]
fn parsed_and_prepared_svg_apply_the_source_budget_and_honor_overrides() {
    use mathema::{RenderOptions, SvgLimits, SvgOptions};
    let parsed = from_latex("x").unwrap();
    let options = SvgOptions::default().with_title("a".repeat(256 * 1024));
    let prepared = parsed.prepare_render(&RenderOptions::default()).unwrap();
    for output in [
        parsed.to_svg_with_svg_options(&options),
        parsed.to_svg_text_with_svg_options(&options),
        prepared.to_svg_with_svg_options(&options),
    ] {
        assert!(matches!(
            output,
            Err(mathema::Error::OutputLimit { limit: 262_144, .. })
        ));
    }
    assert!(
        parsed
            .to_svg_with_svg_options_and_limits(&options, &SvgLimits::unlimited())
            .unwrap()
            .len()
            > 262_144
    );
}

#[cfg(feature = "raster")]
#[test]
fn raster_encoding_reuses_the_canvas() {
    use mathema::{ImageFormat, RasterLimits, RasterOptions, RenderOptions};

    // Including the two 0.08 em margins this is a 512 × 512 canvas. The
    // flat fill compresses well, so only the canvas needs a full image buffer.
    let parsed = from_latex(r"\rule{0.84em}{0.84em}").unwrap();
    thread_local! {
        static LARGE_BUFFERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    for format in [ImageFormat::Png, ImageFormat::Jpeg] {
        let options = RasterOptions::default()
            .with_format(format)
            .with_render(RenderOptions::default().with_font_size_px(512.0))
            .with_background([17, 80, 120, 128]);
        LARGE_BUFFERS.set(0);
        let image = allocations::observe(
            |layout, size| {
                if layout.align() == 1 && size >= 512 * 512 * 3 {
                    LARGE_BUFFERS.set(LARGE_BUFFERS.get() + 1);
                }
            },
            || parsed.to_image_with_limits(&options, &RasterLimits::default()),
        )
        .unwrap();
        assert!(image.len() < 64 * 1024);
        assert_eq!(LARGE_BUFFERS.get(), 1, "{format:?}");
    }
}

#[cfg(feature = "raster")]
#[test]
fn raster_default_rejects_large_areas_before_encoding() {
    let options = mathema::RasterOptions::default()
        .with_render(mathema::RenderOptions::default().with_font_size_px(1200.0));
    let parsed = from_latex(r"\begin{matrix}xxxx&xxxx\\xxxx&xxxx\\xxxx&xxxx\end{matrix}").unwrap();
    let error = parsed
        .to_png_with(&options)
        .map(|image| image.len())
        .expect_err("area exceeds the default");
    assert!(
        matches!(
            error,
            mathema::Error::PixelLimit {
                limit: 25_165_824,
                ..
            }
        ),
        "{error}"
    );
    assert!(error.to_string().contains("Config::with_max_pixels"));
    assert_eq!(
        mathema::RasterRequestLimits::new().pixels(),
        mathema::RasterLimits::default()
    );
}

#[cfg(feature = "raster")]
#[test]
fn ordinary_large_renders_fit_the_defaults() {
    let text = format!(r"\text{{{}}}", "数".repeat(2000));
    let parsed = from_latex(&text).unwrap();
    assert!(parsed.to_svg().unwrap().len() > 256 * 1024);

    let rows = (0..30)
        .map(|n| format!(r"x^{{{n}}}+\sqrt{{{n}}} & x<{n}"))
        .collect::<Vec<_>>()
        .join(r"\\");
    let input = format!(r"f(x)=\begin{{cases}}{rows}\end{{cases}}");
    let parsed = from_latex(&input).unwrap();
    // Keep the encoded PNG above the text budget with either glyph rasterizer.
    let options = mathema::RasterOptions::default()
        .with_render(mathema::RenderOptions::default().with_font_size_px(125.0));
    let png = parsed.to_png_with(&options).unwrap();
    assert!(
        png.len()
            > OutputLimits::for_input_bytes(input.len())
                .max_bytes
                .unwrap()
    );
    let prepared = parsed.prepare_render(&options.render).unwrap();
    assert_eq!(prepared.to_image(&options).unwrap(), png);
}

#[cfg(feature = "raster")]
#[test]
fn pixel_only_overrides_preserve_explicit_encoded_byte_limits() {
    use mathema::{RasterLimits, RasterOptions};
    let config = Config::default().with_max_output_bytes(Some(1));
    let parsed = mathema::from_latex_with("x", &config).unwrap();
    let options = RasterOptions::default();
    let prepared = parsed.prepare_render(&options.render).unwrap();
    let pixels = RasterLimits::with_max_pixels(1024);
    for result in [
        parsed.to_image_with_limits(&options, &pixels),
        prepared.to_image_with_limits(&options, &pixels),
    ] {
        assert!(matches!(
            result,
            Err(mathema::Error::OutputLimit { limit: 1, .. })
        ));
    }
    let unlimited = RasterLimits::unlimited();
    assert_eq!(
        parsed.to_image_with_limits(&options, &unlimited).unwrap(),
        prepared.to_image_with_limits(&options, &unlimited).unwrap()
    );
}

/// Spaces given to an element after it is written (function names,
/// adjacent relations), and separators taken back when nothing follows,
/// stop with the output at every byte limit.
#[test]
fn spaced_functions_and_relations_stop_at_every_limit() {
    type Limited = fn(&CompactExpr, &Config, &OutputLimits) -> mathema::Result<String>;
    let config = Config::default();
    let writers: [(Limited, Limited); 4] = [
        (
            |e, c, _| MathmlWriter::write_compact(e, c),
            MathmlWriter::write_compact_with_limits,
        ),
        (
            |e, c, _| LatexWriter::write_compact(e, c),
            LatexWriter::write_compact_with_limits,
        ),
        (
            |e, c, _| OmmlWriter::write_compact(e, c),
            OmmlWriter::write_compact_with_limits,
        ),
        (
            |e, c, _| UnicodeMathWriter::write_compact(e, c),
            UnicodeMathWriter::write_compact_with_limits,
        ),
    ];
    for source in [
        r"a\sin x\cos^2 y\lim_{n} b",
        r"a:=b\le c\operatorname{foo}x\bmod y\pmod{n}",
        r"\left(\sin x\right)\mathrm{d}x\Gamma\infty\smash{y}\,\!\iff",
    ] {
        let parsed = from_latex(source).unwrap();
        let expr = parsed.compact_expr();
        for (unlimited, limited) in writers {
            let full = unlimited(expr, &config, &OutputLimits::unlimited()).unwrap();
            for max in 0..full.len() {
                let result = limited(expr, &config, &OutputLimits::with_max_bytes(max));
                assert!(result.is_err(), "{source} at {max}: {result:?}");
            }
            let result = limited(expr, &config, &OutputLimits::with_max_bytes(full.len()));
            assert_eq!(result.unwrap(), full);
        }
    }
}

/// A quoted name after letters, whose function names are broken once the
/// list is written, stops at every byte limit (the sink keeps less than was
/// written to it).
#[test]
fn quoted_names_after_letters_stop_at_every_limit() {
    let config = Config::default();
    for source in [
        "<math><mi>a</mi><mi>ln^</mi></math>",
        "<math><mi>ab</mi><mi>sin\"</mi><mi>f</mi></math>",
        // Letters that break into a name: the sink stops before their end.
        "plim",
    ] {
        let parsed = if source.starts_with('<') {
            mathema::from_mathml(source)
        } else {
            mathema::from_latex(source)
        }
        .unwrap();
        let expr = parsed.compact_expr();
        let full = UnicodeMathWriter::write_compact(expr, &config).unwrap();
        for max in 0..full.len() {
            let result = UnicodeMathWriter::write_compact_with_limits(
                expr,
                &config,
                &OutputLimits::with_max_bytes(max),
            );
            assert!(result.is_err(), "{source} at {max}: {result:?}");
        }
        let result = UnicodeMathWriter::write_compact_with_limits(
            expr,
            &config,
            &OutputLimits::with_max_bytes(full.len()),
        );
        assert_eq!(result.unwrap(), full);
    }
}

#[test]
fn broken_names_stop_at_every_limit_of_a_request() {
    for source in [
        "plim",
        "xsinh",
        // Found by fuzzing: names broken after a stopped sink.
        "C\\\\\t'\tu\t\\br{a:\t'\t\\b\t\\\\\\\\\\\\\\:}\\b\t\tch",
        "C\t\\verbehalg\\olive\t=\t\\braehalg\\olive\t/rn\\poi\\olimitscesg\\A\t1L\t\tch",
    ] {
        let full = mathema::convert(source, Format::LaTeX, Format::UnicodeMath).unwrap();
        for max in 0..full.len() {
            let result = mathema::convert_with_control_and_limits(
                source,
                Format::LaTeX,
                Format::UnicodeMath,
                &Config::default(),
                &mathema::RequestControl::new(),
                &OutputLimits::with_max_bytes(max),
            );
            assert!(
                matches!(result, Err(mathema::Error::OutputLimit { limit, .. }) if limit == max),
                "{source} at {max}: {result:?}"
            );
        }
    }
}
