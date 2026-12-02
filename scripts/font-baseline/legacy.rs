//! Injected only into the pinned reference checkout by capture.py.
use super::font_embed::extract_glyph_by_id;
use super::fonts_registry::{self as fonts, ALL_FONTS, FontId};
use std::{fmt::Write as _, fs, path::Path};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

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

fn math_dump(face: &Face) -> String {
    let math = face.tables().math.unwrap();
    let c = math.constants.unwrap();
    let v = math.variants.unwrap();
    let info = math.glyph_info.unwrap();
    let constants = [
        c.axis_height().value,
        c.fraction_rule_thickness().value,
        c.overbar_rule_thickness().value,
        c.underbar_rule_thickness().value,
        c.radical_rule_thickness().value,
        c.fraction_num_display_style_gap_min().value,
        c.fraction_denom_display_style_gap_min().value,
        c.stack_display_style_gap_min().value,
        c.stack_gap_min().value,
        c.superscript_shift_up().value,
        c.subscript_shift_down().value,
        c.radical_vertical_gap().value,
        c.radical_display_style_vertical_gap().value,
        c.accent_base_height().value,
        c.radical_extra_ascender().value,
        c.radical_kern_before_degree().value,
        c.radical_kern_after_degree().value,
        c.radical_degree_bottom_raise_percent(),
    ];
    let mut out = format!(
        "constants {constants:?} {} {}\n",
        c.display_operator_min_height(),
        v.min_connector_overlap
    );
    let gsub = face.tables().gsub.unwrap();
    let mut alternates = Vec::new();
    for feature in gsub
        .features
        .into_iter()
        .filter(|f| f.tag == ttf_parser::Tag::from_bytes(b"ssty"))
    {
        for index in feature.lookup_indices {
            let lookup = gsub.lookups.get(index).unwrap();
            for table in lookup
                .subtables
                .into_iter::<ttf_parser::gsub::SubstitutionSubtable>()
            {
                if let ttf_parser::gsub::SubstitutionSubtable::Alternate(a) = table {
                    alternates.push(a);
                }
            }
        }
    }
    for n in 0..face.number_of_glyphs() {
        let gid = GlyphId(n);
        for (tag, values) in [
            ('i', info.italic_corrections),
            ('a', info.top_accent_attachments),
        ] {
            if let Some(value) = values.unwrap().get(gid) {
                writeln!(out, "{tag} {n} {}", value.value).unwrap();
            }
        }
        if let Some((a, b)) = alternates.iter().find_map(|table| {
            let set = table
                .alternate_sets
                .get(table.coverage.get(gid)?)?
                .alternates;
            Some((set.get(0)?.0, set.get(1)?.0))
        }) {
            writeln!(out, "s {n} {a} {b}").unwrap();
        }
        for (tag, list) in [
            ('v', v.vertical_constructions),
            ('h', v.horizontal_constructions),
        ] {
            if let Some(cons) = list.get(gid) {
                let mut vars: Vec<_> = cons.variants.into_iter().collect();
                vars.sort_by_key(|v| v.advance_measurement);
                for v in vars {
                    writeln!(
                        out,
                        "{tag} {n} {} {}",
                        v.variant_glyph.0, v.advance_measurement
                    )
                    .unwrap();
                }
                if tag == 'v'
                    && let Some(assembly) = cons.assembly
                {
                    for p in assembly.parts {
                        writeln!(
                            out,
                            "p {n} {} {} {} {} {}",
                            p.glyph_id.0,
                            p.start_connector_length,
                            p.end_connector_length,
                            p.full_advance,
                            u8::from(p.part_flags.extender())
                        )
                        .unwrap();
                    }
                }
            }
        }
    }
    out
}

fn glyph_masks(dir: &Path, id: FontId, raster: &fontdue::Font) {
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
fn capture_legacy_fonts() {
    let dir = std::env::var_os("MATHEMA_BASELINE_DIR").unwrap();
    let dir = Path::new(&dir);
    for sub in ["faces", "glyphs", "lookups"] {
        fs::create_dir_all(dir.join(sub)).unwrap();
    }
    for &id in &ALL_FONTS[..13] {
        let face = fonts::face(id);
        let raster = fontdue::Font::from_bytes(fonts::font_bytes(id), Default::default()).unwrap();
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
                svg.as_ref().map_or("", |s| s.svg_path_data())
            )
            .unwrap();
        }
        fs::write(dir.join(format!("faces/{id:?}.txt")), out).unwrap();
        glyph_masks(dir, id, &raster);
    }
    fs::write(
        dir.join("faces/math-tables.txt"),
        math_dump(fonts::face(FontId::Math)),
    )
    .unwrap();
    let mut coverage = vec![0u8; 16384];
    for sub in fonts::face(FontId::Math).tables().cmap.unwrap().subtables {
        if sub.is_unicode() {
            sub.codepoints(|cp| {
                if cp < 0x20000 && sub.glyph_index(cp).is_some_and(|g| g.0 != 0) {
                    coverage[cp as usize / 8] |= 1 << (cp % 8);
                }
            });
        }
    }
    fs::write(dir.join("faces/math-coverage.bin"), coverage).unwrap();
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
