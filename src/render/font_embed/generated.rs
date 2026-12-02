use super::{FontId, SvgPathBuilder, fonts_registry};
use crate::render::font_data::{GlyphId, face, replay};

/// Document-local handle to a shared, nonempty path.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GlyphOutline {
    path: u16,
    pub advance_width: f64,
}

pub(crate) type OutlineHandle = GlyphOutline;
pub(crate) type DefBuffer = SvgPathBuilder;

impl Default for DefBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl GlyphOutline {
    pub(crate) fn size_hint(&self) -> usize {
        256
    }

    pub(crate) fn format_path<'a>(&self, buffer: &'a mut DefBuffer) -> &'a str {
        buffer.pw.reset();
        replay(self.path, buffer);
        buffer.pw.as_str()
    }

    #[cfg(test)]
    pub(crate) fn svg_path_data(&self) -> String {
        self.format_path(&mut DefBuffer::default()).to_owned()
    }
}

pub(crate) fn extract_glyph(font: FontId, ch: char) -> Option<GlyphOutline> {
    extract_glyph_by_id(font, fonts_registry::glyph_index(font, ch)?.0)
}

pub(crate) fn extract_glyph_by_id(font: FontId, id: u16) -> Option<GlyphOutline> {
    let row = face(font).row(GlyphId(id)).filter(|row| row.path != 0)?;
    Some(GlyphOutline {
        path: row.path,
        advance_width: f64::from(row.advance),
    })
}
