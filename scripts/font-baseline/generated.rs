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
    use font_data::math_values as m;
    let constants = [
        m::AXIS_HEIGHT,
        m::FRACTION_RULE_THICKNESS,
        m::OVERBAR_RULE_THICKNESS,
        m::UNDERBAR_RULE_THICKNESS,
        m::RADICAL_RULE_THICKNESS,
        m::FRACTION_NUM_DISPLAY_STYLE_GAP_MIN,
        m::FRACTION_DENOM_DISPLAY_STYLE_GAP_MIN,
        m::STACK_DISPLAY_STYLE_GAP_MIN,
        m::STACK_GAP_MIN,
        m::SUPERSCRIPT_SHIFT_UP,
        m::SUBSCRIPT_SHIFT_DOWN,
        m::RADICAL_VERTICAL_GAP,
        m::RADICAL_DISPLAY_STYLE_VERTICAL_GAP,
        m::ACCENT_BASE_HEIGHT,
        m::RADICAL_EXTRA_ASCENDER,
        m::RADICAL_KERN_BEFORE_DEGREE,
        m::RADICAL_KERN_AFTER_DEGREE,
        m::RADICAL_DEGREE_BOTTOM_RAISE_PERCENT,
    ].map(|v| v as i16);
    let mut out = format!(
        "constants {constants:?} {} {}\n",
        m::DISPLAY_OPERATOR_MIN_HEIGHT,
        m::MIN_CONNECTOR_OVERLAP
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
