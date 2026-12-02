//! Fontdue coverage for the shipping renderer.
use super::{FontId, Placement, fonts_registry};
use fontdue::{Font, FontSettings};
use std::sync::LazyLock;

static MATH_FONT: LazyLock<Font> = LazyLock::new(|| {
    Font::from_bytes(crate::render::FONT_DATA, FontSettings::default())
        .expect("embedded font must be valid")
});

/// Per-id lazily-initialized `fontdue` fonts for the registered text faces.
/// `FontId::Math` is served by [`MATH_FONT`]; text faces are parsed on first use.
static FONTDUE_CELLS: [std::sync::OnceLock<Font>; 13] = [const { std::sync::OnceLock::new() }; 13];

/// `fontdue` font for a font identity (used to rasterize text-face glyphs).
fn fontdue_font(id: FontId) -> &'static Font {
    if matches!(
        id,
        FontId::Math | FontId::MathScript | FontId::MathScriptScript | FontId::MathDisplay
    ) {
        return &MATH_FONT;
    }
    FONTDUE_CELLS[id.index()].get_or_init(|| {
        Font::from_bytes(fonts_registry::font_bytes(id), FontSettings::default())
            .expect("embedded font must be valid")
    })
}

/// Rasterize the glyph of `ch` in a font.
pub(super) fn rasterize(id: FontId, ch: char, px: f32) -> (Placement, Vec<u8>) {
    let font = fontdue_font(id);
    let (m, bitmap) = match id {
        FontId::MathScript | FontId::MathScriptScript => {
            let gid = fonts_registry::glyph_index(id, ch).map_or(0, |gid| gid.0);
            font.rasterize_indexed(gid, px)
        },
        _ => font.rasterize(ch, px),
    };
    (
        Placement {
            xmin: m.xmin,
            ymin: m.ymin,
            width: m.width,
            height: m.height,
        },
        bitmap,
    )
}
