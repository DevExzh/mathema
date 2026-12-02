use super::{FontInfo, SvgPathBuilder};
use crate::render::{
    font_cache::FontCache,
    fonts_registry::{self, FontId},
};
use std::sync::{Arc, LazyLock};

pub(crate) type OutlineHandle = Arc<GlyphOutline>;
#[derive(Default)]
pub(crate) struct DefBuffer {}

/// Extracted glyph outline ready for SVG embedding.
#[derive(Debug, Clone)]
pub struct GlyphOutline {
    /// SVG path `d` attribute string in font units (y-negated).
    path_data: String,
    /// Horizontal advance width in font units.
    pub advance_width: f64,
}

impl GlyphOutline {
    pub(crate) fn size_hint(&self) -> usize {
        self.path_data.len()
    }
    pub(crate) fn format_path(&self, _: &mut DefBuffer) -> &str {
        &self.path_data
    }

    /// Return generated path data for direct SVG embedding.
    ///
    /// The only constructor is the OpenType outline converter below. It emits
    /// command letters, digits, signs, decimal points, and whitespace through
    /// [`crate::render::path_writer::PathWriter`], so the result is safe XML attribute content and does not
    /// need another escaping scan when it is embedded in `<defs>`.
    #[inline]
    pub(crate) fn svg_path_data(&self) -> &str {
        &self.path_data
    }
}

/// Cache of extracted outlines keyed by `(font, char)`.
///
/// Outline extraction (CFF charstring interpretation + path-string building)
/// dominates the embedded-SVG render path (~7 µs/glyph) and the embedded fonts
/// are static, so caching turns repeated renders into cheap clones. Outlines are
/// stored behind an [`Arc`] so a cache hit is a refcount bump rather than a deep
/// clone of the (potentially large) `path_data: String`.
type OutlineCache = FontCache<Arc<GlyphOutline>>;

static GLYPH_CACHE: LazyLock<OutlineCache> = LazyLock::new(FontCache::new);

/// Cache of extracted outlines keyed by `(font, glyph id)` for MATH-table size
/// variants (delimiters / large operators) that are not reachable via cmap.
static VARIANT_CACHE: LazyLock<OutlineCache> = LazyLock::new(FontCache::new);

/// Parse font-level metrics from raw font data.
///
/// Returns `None` if the font data is malformed. Retained for callers that have
/// raw bytes rather than a [`FontId`].
pub fn parse_font_info(font_data: &[u8]) -> Option<FontInfo> {
    let face = ttf_parser::Face::parse(font_data, 0).ok()?;
    Some(FontInfo {
        units_per_em: f64::from(face.units_per_em()),
    })
}

/// Extract a single glyph's outline from a registered font.
///
/// Returns `None` if the character has no glyph or no outline (e.g., space).
/// The result is shared via [`Arc`], so repeated calls (and the per-render
/// [`crate::render::subset::build_glyph_set`]) only pay a refcount bump on a
/// cache hit rather than cloning the outline's `path_data`.
pub fn extract_glyph(font: FontId, ch: char) -> Option<Arc<GlyphOutline>> {
    GLYPH_CACHE.lookup(
        font,
        ch as u32,
        || {
            let gid = fonts_registry::glyph_index(font, ch)?;
            extract_glyph_by_id_from_face(fonts_registry::face(font), gid.0).map(Arc::new)
        },
        |outline| outline.path_data.capacity(),
    )
}

/// Extract a glyph outline directly by its font glyph index.
///
/// Used for OpenType MATH-table size variants (large operators, stretchy
/// delimiters) whose glyph IDs are not reachable through the cmap. The path
/// data uses the same y-negated font-unit coordinate space as [`extract_glyph`],
/// so it can be placed with the same positive-scale transform.
///
/// Returns `None` if the glyph has no outline.
pub fn extract_glyph_by_id(font: FontId, glyph_id: u16) -> Option<Arc<GlyphOutline>> {
    VARIANT_CACHE.lookup(
        font,
        u32::from(glyph_id),
        || extract_glyph_by_id_from_face(fonts_registry::face(font), glyph_id).map(Arc::new),
        |outline| outline.path_data.capacity(),
    )
}

pub(crate) fn clear_caches() {
    GLYPH_CACHE.clear();
    VARIANT_CACHE.clear();
}

fn extract_glyph_by_id_from_face(
    face: &ttf_parser::Face<'_>,
    glyph_id: u16,
) -> Option<GlyphOutline> {
    let gid = ttf_parser::GlyphId(glyph_id);
    let advance = face.glyph_hor_advance(gid).unwrap_or(0);

    let mut builder = SvgPathBuilder::new();
    face.outline_glyph(gid, &mut builder)?;

    let path_data = builder.finish();
    if path_data.is_empty() {
        return None;
    }

    Some(GlyphOutline {
        path_data,
        advance_width: f64::from(advance),
    })
}
