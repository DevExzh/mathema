//! Capture the running renderer's generated lookup, outline and raster consumers.
use super::{
    font_data::{self, Construction, Face, GlyphId, OutlineBuilder},
    font_embed::extract_glyph_by_id,
    fonts_registry::{self as fonts, ALL_FONTS, FontId},
    glyph_variants::Axis,
    raster::{Placement, grid},
};
use std::{fmt::Write as _, fs, path::Path};

struct RasterFont(Face);

fn raster_font(id: FontId) -> RasterFont {
    RasterFont(fonts::face(id))
}

impl RasterFont {
    fn lookup_glyph_index(&self, ch: char) -> u16 {
        self.0.raster_gid(ch).0
    }
    fn rasterize_indexed(&self, gid: u16, px: f32) -> (Placement, Vec<u8>) {
        grid::rasterize_indexed(self.0, GlyphId(gid), px)
    }
}

fn coverage() -> Vec<u8> {
    (0..0x4000)
        .map(|i| {
            (0..8).fold(0, |bits, n| {
                bits | (u8::from(font_data::covered(8 * i + n)) << n)
            })
        })
        .collect()
}

fn math_dump() -> String {
    let constants = [
        5, 38, 44, 47, 51, 37, 40, 27, 26, 11, 8, 49, 50, 6, 52, 53, 54, 55,
    ]
    .map(|i| font_data::math_word(i) as i16);
    let mut out = format!(
        "constants {constants:?} {} {}\n",
        font_data::math_word(3),
        font_data::math_word(56)
    );
    for n in 0..fonts::face(FontId::Math).number_of_glyphs() {
        let gid = GlyphId(n);
        for (tag, value) in [
            ('i', font_data::italic(FontId::Math, gid)),
            ('a', font_data::accent(FontId::Math, gid)),
        ] {
            if let Some(v) = value {
                writeln!(out, "{tag} {n} {v}").unwrap();
            }
        }
        if let Some([a, b]) = font_data::script_gids(gid) {
            writeln!(out, "s {n} {} {}", a.0, b.0).unwrap();
        }
        for (tag, axis) in [('v', Axis::Vertical), ('h', Axis::Horizontal)] {
            if let Some(c) = Construction::by_gid(gid, axis) {
                for (g, advance) in c.variants() {
                    writeln!(out, "{tag} {n} {} {advance}", g.0).unwrap();
                }
                if tag == 'v' {
                    for p in c.parts() {
                        writeln!(
                            out,
                            "p {n} {} {} {} {} {}",
                            p.gid.0,
                            p.start,
                            p.end,
                            p.advance,
                            u8::from(p.extender)
                        )
                        .unwrap();
                    }
                }
            }
        }
    }
    out
}

include!("font-records.rs");
