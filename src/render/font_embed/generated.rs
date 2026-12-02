use super::{FontId, GlyphOutline, OutlineHandle, SvgPathBuilder, fonts_registry};
use crate::render::{
    font_cache::FontCache,
    font_data::{GlyphId, face, replay},
};
use std::sync::{Arc, LazyLock};

// Unicode aliases, script designs and explicit variants of the same physical
// glyph share one path. FontCache caps both entries and retained string capacity.
static OUTLINES: LazyLock<FontCache<OutlineHandle>> = LazyLock::new(FontCache::new);

pub(crate) fn extract_glyph(font: FontId, ch: char) -> Option<OutlineHandle> {
    extract_glyph_by_id(font, fonts_registry::glyph_index(font, ch)?.0)
}

pub(crate) fn extract_glyph_by_id(font: FontId, id: u16) -> Option<OutlineHandle> {
    let font = font.physical();
    OUTLINES.lookup(
        font,
        u32::from(id),
        || {
            let row = face(font).row(GlyphId(id)).filter(|row| row.path != 0)?;
            let mut builder = SvgPathBuilder::new();
            replay(row.path, &mut builder);
            Some(Arc::new(GlyphOutline {
                path_data: builder.finish(),
                advance_width: f64::from(row.advance),
            }))
        },
        |outline| outline.path_data.capacity(),
    )
}

pub(crate) fn clear_caches() {
    OUTLINES.clear();
}
