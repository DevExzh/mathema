//! Parsed font access for the shipping renderer.
use super::*;
use crate::render::font_cache::FontCache;
use std::sync::{Arc, LazyLock, OnceLock};
pub(crate) use ttf_parser::{GlyphId, OutlineBuilder};

/// Raw embedded OpenType bytes for a font identity.
///
/// `Math` aliases the shared `crate::render::FONT_DATA` so the existing fast paths that
/// compare against it (and the MATH-table extractors) keep working unchanged.
#[inline]
pub fn font_bytes(id: FontId) -> &'static [u8] {
    match id {
        FontId::Math | FontId::MathScript | FontId::MathScriptScript | FontId::MathDisplay => {
            crate::render::FONT_DATA
        },
        FontId::RomanRegular => include_bytes!("../fonts/lmroman10-regular.otf"),
        FontId::RomanBold => include_bytes!("../fonts/lmroman10-bold.otf"),
        FontId::RomanItalic => include_bytes!("../fonts/lmroman10-italic.otf"),
        FontId::RomanBoldItalic => include_bytes!("../fonts/lmroman10-bolditalic.otf"),
        FontId::SansRegular => include_bytes!("../fonts/lmsans10-regular.otf"),
        FontId::SansBold => include_bytes!("../fonts/lmsans10-bold.otf"),
        FontId::SansItalic => include_bytes!("../fonts/lmsans10-oblique.otf"),
        FontId::SansBoldItalic => include_bytes!("../fonts/lmsans10-boldoblique.otf"),
        FontId::MonoRegular => include_bytes!("../fonts/lmmono10-regular.otf"),
        FontId::MonoItalic => include_bytes!("../fonts/lmmono10-italic.otf"),
        FontId::MonoBold => include_bytes!("../fonts/lmmonolt10-bold.otf"),
        FontId::MonoBoldItalic => include_bytes!("../fonts/lmmonolt10-boldoblique.otf"),
    }
}

/// Per-id lazily-parsed faces. Parsing is deferred until a face is first used,
/// so a math-only render never pays to parse the 12 text faces.
static FACE_CELLS: [OnceLock<ttf_parser::Face<'static>>; 13] = [const { OnceLock::new() }; 13];

/// Parsed `ttf_parser::Face` for a font identity.
///
/// The embedded font data is static and validated, so a parse failure is a
/// build-time defect: we `expect` rather than thread `Result` through the
/// glyph-extraction hot paths.
#[inline]
pub fn face(id: FontId) -> &'static ttf_parser::Face<'static> {
    let id = match id {
        FontId::MathScript | FontId::MathScriptScript | FontId::MathDisplay => FontId::Math,
        id => id,
    };
    FACE_CELLS[id.index()].get_or_init(|| {
        ttf_parser::Face::parse(font_bytes(id), 0).expect("embedded font data must be valid")
    })
}

/// A character of the Math font with designs for scripts and for scripts of
/// scripts (OpenType `ssty`), and their metrics once read.
struct ScriptGlyph {
    glyphs: [u16; 2],
    metrics: [OnceLock<Option<GlyphMetrics>>; 2],
}

/// The alternates of the Math font's `ssty` feature.
static SCRIPT_ALTERNATES: LazyLock<Vec<ttf_parser::gsub::AlternateSubstitution<'static>>> =
    LazyLock::new(|| {
        let Some(gsub) = face(FontId::Math).tables().gsub else {
            return Vec::new();
        };
        gsub.features
            .into_iter()
            .filter(|feature| feature.tag == ttf_parser::Tag::from_bytes(b"ssty"))
            .flat_map(|feature| feature.lookup_indices)
            .filter_map(|index| gsub.lookups.get(index))
            .flat_map(|lookup| {
                lookup
                    .subtables
                    .into_iter::<ttf_parser::gsub::SubstitutionSubtable<'static>>()
            })
            .filter_map(|table| match table {
                ttf_parser::gsub::SubstitutionSubtable::Alternate(table) => Some(table),
                _ => None,
            })
            .collect()
    });

/// The designs of `ch` for scripts, read from the font.
fn read_script_glyph(ch: char) -> Option<ScriptGlyph> {
    let gid = face(FontId::Math).glyph_index(ch)?;
    let glyphs = SCRIPT_ALTERNATES.iter().find_map(|table| {
        let set = table.alternate_sets.get(table.coverage.get(gid)?)?;
        Some([set.alternates.get(0)?.0, set.alternates.get(1)?.0])
    })?;
    let metrics = [const { OnceLock::new() }; 2];
    Some(ScriptGlyph { glyphs, metrics })
}

/// The first code point of the Mathematical Alphanumeric Symbols.
const MATH_ALPHANUMERICS: u32 = 0x1D400;

/// The designs for scripts, read as characters are first drawn: ASCII and the
/// math alphanumerics in fixed tables.
static ASCII_SCRIPT_GLYPHS: [OnceLock<Option<ScriptGlyph>>; 128] = [const { OnceLock::new() }; 128];
static ALPHANUMERIC_SCRIPT_GLYPHS: [OnceLock<Option<ScriptGlyph>>; 1024] =
    [const { OnceLock::new() }; 1024];

static OTHER_SCRIPT_GLYPHS: LazyLock<FontCache<Arc<ScriptGlyph>>> = LazyLock::new(FontCache::new);

#[inline]
fn with_script_glyph<T>(ch: char, use_glyph: impl FnOnce(&ScriptGlyph) -> T) -> Option<T> {
    let code = ch as u32;
    if let Some(cell) = ASCII_SCRIPT_GLYPHS.get(code as usize) {
        return cell
            .get_or_init(|| read_script_glyph(ch))
            .as_ref()
            .map(use_glyph);
    }
    if let Some(cell) = code
        .checked_sub(MATH_ALPHANUMERICS)
        .and_then(|index| ALPHANUMERIC_SCRIPT_GLYPHS.get(index as usize))
    {
        return cell
            .get_or_init(|| read_script_glyph(ch))
            .as_ref()
            .map(use_glyph);
    }
    OTHER_SCRIPT_GLYPHS
        .lookup(
            FontId::Math,
            ch as u32,
            || read_script_glyph(ch).map(Arc::new),
            |_| std::mem::size_of::<ScriptGlyph>(),
        )
        .as_deref()
        .map(use_glyph)
}

/// Per-id cached font-level info (units per em).
static FONT_INFO_CELLS: [OnceLock<FontInfo>; 16] = [const { OnceLock::new() }; 16];

/// Font-level metrics (units per em) for a font identity.
#[inline]
pub fn font_info(id: FontId) -> FontInfo {
    *FONT_INFO_CELLS[id.index()].get_or_init(|| FontInfo {
        units_per_em: f64::from(face(id).units_per_em()),
    })
}

/// Cache of font-derived metrics keyed by `(FontId, char)` for the text faces.
/// Metric extraction parses CFF/glyf tables, so caching avoids redoing the work
/// for repeated glyphs across the layout and the emitters.
static TEXT_METRICS_CACHE: LazyLock<FontCache<GlyphMetrics>> = LazyLock::new(FontCache::new);

pub(crate) fn clear_cache() {
    TEXT_METRICS_CACHE.clear();
    OTHER_SCRIPT_GLYPHS.clear();
}

pub(super) fn script_pair(ch: char) -> Option<[GlyphId; 2]> {
    with_script_glyph(ch, |glyph| glyph.glyphs.map(GlyphId))
}

pub(super) fn cached_metrics(font: FontId, ch: char) -> GlyphMetrics {
    if let Some(level) = script_level(font)
        && let Some(metrics) = with_script_glyph(ch, |glyph| {
            *glyph.metrics[level].get_or_init(|| face_glyph_metrics(font, ch))
        })
    {
        return metrics.unwrap_or_else(|| glyph_metrics_upright(ch));
    }
    TEXT_METRICS_CACHE
        .lookup(font, ch as u32, || face_glyph_metrics(font, ch), |_| 0)
        .unwrap_or_else(|| glyph_metrics_upright(ch))
}
pub(super) fn italic(font: FontId, gid: GlyphId) -> Option<i16> {
    Some(
        face(font)
            .tables()
            .math?
            .glyph_info?
            .italic_corrections?
            .get(gid)?
            .value,
    )
}

pub(super) fn accent(font: FontId, gid: GlyphId) -> Option<i16> {
    Some(
        face(font)
            .tables()
            .math?
            .glyph_info?
            .top_accent_attachments?
            .get(gid)?
            .value,
    )
}
