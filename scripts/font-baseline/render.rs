//! Public renderer goldens, compiled as an external consumer of the selected revision.
use mathema::render::{
    RenderOptions, SvgLimits, SvgMode, SvgOptions, prepare_render_compact, raster, render_to_svg,
    render_to_svg_compact_with_options, render_to_svg_standalone, render_to_svg_with_options,
};
use std::{fmt::Write, fs, path::Path};

mod cases;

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
fn font_baseline_public_renderer() {
    let dir = std::env::var_os("MATHEMA_BASELINE_DIR").unwrap();
    let dir = Path::new(&dir);
    for sub in ["traces", "svg", "images"] {
        fs::create_dir_all(dir.join(sub)).unwrap();
    }
    for (name, tex, opts) in cases::formulas() {
        let parsed = mathema::from_latex(tex).unwrap();
        let heap = parsed.expr();
        let compact = parsed.compact_expr();
        // Field assignment builds the options both at revisions before
        // `RenderOptions` became non-exhaustive and after.
        let mut web = RenderOptions::default();
        web.display_mode = opts.display_mode;
        web.font_size_px = opts.font_size_px;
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
        let mut trace = String::new();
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
            .map(f64::to_bits)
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
                let mut raster = raster::RasterOptions::default();
                raster.render = opts.clone();
                raster.scale = scale;
                raster.background = (bg == "white").then_some([255; 4]);
                let image = parsed.to_png_with(&raster).unwrap();
                assert_eq!(image, prepared.to_png(&raster).unwrap());
                fs::write(dir.join(format!("images/{name}.{scale}.{bg}.png")), image).unwrap();
                if name == "fixed" || name == "metadata" {
                    let mut jpeg_opts = raster.clone();
                    jpeg_opts.format = raster::ImageFormat::Jpeg;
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
