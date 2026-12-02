#[derive(Default)]
struct Events(String);

impl Events {
    fn push(&mut self, tag: char, coords: &[f32]) {
        self.0.push(tag);
        for &v in coords {
            assert_eq!(v, f32::from(v as i16));
            write!(self.0, " {}", v as i16).unwrap();
        }
    }
}

impl OutlineBuilder for Events {
    fn move_to(&mut self, x: f32, y: f32) {
        self.push('M', &[x, y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push('L', &[x, y]);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.push('Q', &[a, b, x, y]);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.push('C', &[a, b, c, d, x, y]);
    }
    fn close(&mut self) {
        self.push('Z', &[]);
    }
}

fn glyph_masks(dir: &Path, id: FontId, raster: &RasterFont) {
    use tiny_skia::{Pixmap, PixmapPaint, Transform};
    let mut cases: Vec<_> = "Agj0fé"
        .chars()
        .map(|c| (c.to_string(), raster.lookup_glyph_index(c)))
        .collect();
    if id == FontId::Math {
        cases.extend(
            "x∂∑∫α𝑥"
                .chars()
                .map(|c| (c.to_string(), raster.lookup_glyph_index(c))),
        );
        for alias in [FontId::MathScript, FontId::MathScriptScript] {
            cases.push((
                format!("x{alias:?}"),
                fonts::glyph_index(alias, 'x').unwrap().0,
            ));
        }
    }
    for (label, gid) in cases {
        let mut frames = Vec::new();
        for px in [8.0, 12.5, 16.0, 32.0, 64.0] {
            let (m, coverage) = raster.rasterize_indexed(gid, px);
            let mut mask = Pixmap::new(m.width as u32, m.height as u32).unwrap();
            for (pixel, alpha) in mask.data_mut().chunks_exact_mut(4).zip(coverage) {
                pixel[3] = alpha;
            }
            for phase in [0.0, 0.375, 0.625] {
                let mut image = Pixmap::new(192, 224).unwrap();
                image.draw_pixmap(
                    0,
                    0,
                    mask.as_ref(),
                    &PixmapPaint::default(),
                    Transform::from_translate(
                        64. + phase + m.xmin as f32,
                        128. + phase - m.ymin as f32 - m.height as f32,
                    ),
                    None,
                );
                frames.extend(image.pixels().iter().map(|p| p.alpha()));
            }
        }
        fs::write(dir.join(format!("glyphs/{id:?}-{label}.alpha")), frames).unwrap();
    }
}

#[test]
fn capture_font_records() {
    let dir = std::env::var_os("MATHEMA_BASELINE_DIR").unwrap();
    let dir = Path::new(&dir);
    for sub in ["faces", "glyphs", "lookups"] {
        fs::create_dir_all(dir.join(sub)).unwrap();
    }
    for &id in &ALL_FONTS[..13] {
        let face = fonts::face(id);
        let raster = raster_font(id);
        let mut out = format!(
            "upem {} gids {}\n",
            face.units_per_em(),
            face.number_of_glyphs()
        );
        for ch in (0..=0x10ffff).filter_map(char::from_u32) {
            let cp = ch as u32;
            let layout = face.glyph_index(ch);
            let bitmap = raster.lookup_glyph_index(ch);
            if let Some(gid) = layout {
                writeln!(out, "u {cp} {}", gid.0).unwrap();
            }
            if layout.map_or(0, |g| g.0) != bitmap {
                writeln!(out, "r {cp} {bitmap}").unwrap();
            }
        }
        for n in 0..face.number_of_glyphs() {
            let gid = GlyphId(n);
            let mut events = Events::default();
            let bbox = face
                .outline_glyph(gid, &mut events)
                .map(|r| [r.x_min, r.y_min, r.x_max, r.y_max]);
            let svg = extract_glyph_by_id(id, n);
            writeln!(
                out,
                "g {n} {} {bbox:?} {}|{}",
                face.glyph_hor_advance(gid).unwrap(),
                events.0,
                svg.as_ref().map(|s| s.svg_path_data()).unwrap_or_default()
            )
            .unwrap();
        }
        fs::write(dir.join(format!("faces/{id:?}.txt")), out).unwrap();
        glyph_masks(dir, id, &raster);
    }
    fs::write(dir.join("faces/math-tables.txt"), math_dump()).unwrap();
    fs::write(dir.join("faces/math-coverage.bin"), coverage()).unwrap();
    // Sparse output. All other scalars miss the alias or require fallback, respectively.
    for &id in &ALL_FONTS {
        let mut out = String::new();
        for ch in (0..=0x10ffff).filter_map(char::from_u32) {
            if !super::glyph_fallback::needs_fallback(ch, id) {
                writeln!(out, "covered {}", ch as u32).unwrap();
            }
            if id.index() >= 13
                && let Some(g) = fonts::glyph_index(id, ch)
            {
                writeln!(out, "alias {} {}", ch as u32, g.0).unwrap();
            }
        }
        fs::write(dir.join(format!("lookups/{id:?}.txt")), out).unwrap();
    }
}
