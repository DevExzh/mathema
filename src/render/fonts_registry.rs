//! Logical font identities, style selection and per-glyph metrics.
//!
//! The renderer uses the Latin Modern *Math* font for all mathematical
//! content (it carries the OpenType MATH table that drives stretchy
//! delimiters, large operators and math constants). For *text-style* glyphs
//! (`\mathrm`, `\mathbf`, `\mathsf`, `\mathtt`, …) we instead draw from the
//! matching Latin Modern *text* face, which yields better fidelity than
//! remapping to the Unicode Math-Alphanumeric block.
//!
//! Styles with no Latin Modern text-face equivalent (double-struck, script,
//! fraktur) keep using the Math font via the Unicode-remap path; for those
//! [`text_font_for_style`] returns `None`.

#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
mod bytes;
#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
pub(crate) use bytes::font_bytes;
#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
mod parsed;
#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
use parsed as backend;
#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
pub(crate) use parsed::{GlyphId, OutlineBuilder, clear_cache, face, font_info};

#[cfg(all(mathema_font_tables, feature = "mathema-fonts"))]
use crate::render::font_data as backend;
#[cfg(all(mathema_font_tables, feature = "mathema-fonts"))]
pub(crate) use backend::{GlyphId, OutlineBuilder, face};

use crate::ast::TextStyle;

use super::font_embed::FontInfo;
use super::metrics::{GlyphMetrics, glyph_metrics, glyph_metrics_upright};

/// Logical font identity used by glyph boxes and the emitters.
///
/// `Math` is the default for ordinary mathematics and is the only face that
/// carries an OpenType MATH table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontId {
    /// Latin Modern Math (primary math font, carries the MATH table).
    Math,
    /// Latin Modern Roman, upright (`\mathrm`, `\text`, operator names, digits).
    RomanRegular,
    /// Latin Modern Roman, bold (`\mathbf`).
    RomanBold,
    /// Latin Modern Roman, italic.
    RomanItalic,
    /// Latin Modern Roman, bold italic (`\mathbfit`).
    RomanBoldItalic,
    /// Latin Modern Sans, regular (`\mathsf`).
    SansRegular,
    /// Latin Modern Sans, bold (`\mathsfbf`).
    SansBold,
    /// Latin Modern Sans, oblique (`\mathsfit`).
    SansItalic,
    /// Latin Modern Sans, bold oblique.
    SansBoldItalic,
    /// Latin Modern Mono, regular (`\mathtt`).
    MonoRegular,
    /// Latin Modern Mono, italic.
    MonoItalic,
    /// Latin Modern Mono (light), bold.
    MonoBold,
    /// Latin Modern Mono (light), bold oblique.
    MonoBoldItalic,
    /// The designs of Latin Modern Math for scripts (OpenType `ssty`).
    MathScript,
    /// Its designs for scripts of scripts.
    MathScriptScript,
    /// Its variants of the large operators for displays (MATH table).
    MathDisplay,
}

impl Default for FontId {
    #[inline]
    fn default() -> Self {
        FontId::Math
    }
}

/// All non-default font identities, used for eager registry population in tests.
pub const ALL_FONTS: [FontId; 16] = [
    FontId::Math,
    FontId::RomanRegular,
    FontId::RomanBold,
    FontId::RomanItalic,
    FontId::RomanBoldItalic,
    FontId::SansRegular,
    FontId::SansBold,
    FontId::SansItalic,
    FontId::SansBoldItalic,
    FontId::MonoRegular,
    FontId::MonoItalic,
    FontId::MonoBold,
    FontId::MonoBoldItalic,
    FontId::MathScript,
    FontId::MathScriptScript,
    FontId::MathDisplay,
];

impl FontId {
    /// Dense index into the lazily-parsed face / font-info tables. Also used to
    /// namespace embedded `<symbol>` ids per font in the standalone SVG writer.
    #[inline]
    pub const fn index(self) -> usize {
        match self {
            FontId::Math => 0,
            FontId::RomanRegular => 1,
            FontId::RomanBold => 2,
            FontId::RomanItalic => 3,
            FontId::RomanBoldItalic => 4,
            FontId::SansRegular => 5,
            FontId::SansBold => 6,
            FontId::SansItalic => 7,
            FontId::SansBoldItalic => 8,
            FontId::MonoRegular => 9,
            FontId::MonoItalic => 10,
            FontId::MonoBold => 11,
            FontId::MonoBoldItalic => 12,
            FontId::MathScript => 13,
            FontId::MathScriptScript => 14,
            FontId::MathDisplay => 15,
        }
    }

    #[cfg(all(mathema_font_tables, feature = "mathema-fonts"))]
    pub(super) const fn physical(self) -> Self {
        match self {
            Self::MathScript | Self::MathScriptScript | Self::MathDisplay => Self::Math,
            id => id,
        }
    }

    /// True for the primary math font (the only one with a MATH table).
    #[inline]
    pub const fn is_math(self) -> bool {
        matches!(self, FontId::Math)
    }
}

/// The font for `ch`, a character of the Math font, in a style of the given size
/// class: the Math font has designs for scripts of most letters and digits.
#[inline]
pub fn script_font(ch: char, size_class: usize) -> Option<FontId> {
    let font = match size_class {
        0 => return None,
        1 => FontId::MathScript,
        _ => FontId::MathScriptScript,
    };
    backend::script_pair(ch).map(|_| font)
}

/// The level of a font of designs for scripts.
#[inline]
fn script_level(id: FontId) -> Option<usize> {
    match id {
        FontId::MathScript => Some(0),
        FontId::MathScriptScript => Some(1),
        _ => None,
    }
}

/// The glyph of `ch` in a font.
#[inline]
pub fn glyph_index(id: FontId, ch: char) -> Option<GlyphId> {
    if id == FontId::MathDisplay {
        return super::glyph_variants::display_operator_variant(ch).map(|v| GlyphId(v.glyph_id));
    }
    let Some(level) = script_level(id) else {
        return face(id).glyph_index(ch).filter(|gid| gid.0 != 0);
    };
    Some(backend::script_pair(ch)?[level])
}

/// The point of `ch` in a design for scripts that an accent is centred on, em.
pub fn script_top_accent(id: FontId, ch: char) -> Option<f64> {
    let at = backend::accent(id, glyph_index(id, ch)?)?;
    Some(f64::from(at) / font_info(id).units_per_em)
}

#[cfg(all(mathema_font_tables, feature = "mathema-fonts"))]
pub(crate) fn font_info(id: FontId) -> FontInfo {
    FontInfo {
        units_per_em: f64::from(face(id).units_per_em()),
    }
}

/// Map a styled-text [`TextStyle`] to the Latin Modern text face that best
/// renders it, or `None` when the style must keep the Math-font remap path.
///
/// Italic-letter styles (`\mathit`, `\mathnormal`) return `None` so they keep
/// using the Math-font math-italic glyphs (which match the existing tests and
/// look better than the upright Roman italics for math variables). Likewise the
/// double-struck / script / fraktur styles have no Latin Modern text equivalent.
#[inline]
pub fn text_font_for_style(style: TextStyle) -> Option<FontId> {
    Some(match style {
        TextStyle::Normal => FontId::RomanRegular,
        TextStyle::Bold => FontId::RomanBold,
        TextStyle::BoldItalic => FontId::RomanBoldItalic,
        TextStyle::SansSerif => FontId::SansRegular,
        TextStyle::SansSerifBold => FontId::SansBold,
        TextStyle::SansSerifItalic => FontId::SansItalic,
        TextStyle::SansSerifBoldItalic => FontId::SansBoldItalic,
        TextStyle::Monospace => FontId::MonoRegular,
        // Italic letters keep the Math-font math-italic path.
        TextStyle::Italic => return None,
        // No Latin Modern text equivalent → Math-font Unicode remap.
        TextStyle::DoubleStruck
        | TextStyle::Script
        | TextStyle::BoldScript
        | TextStyle::Fraktur
        | TextStyle::BoldFraktur => return None,
    })
}

/// Resolve the font identity for a [`BoxKind::TextRun`](super::layout::BoxKind)
/// from its `text_style`.
///
/// `None` (plain `\text`, operator names, digits) resolves to upright Roman;
/// styles with no Latin Modern equivalent resolve to `Math` (and the emitters
/// fall back to the Math-font glyph there).
#[inline]
pub fn font_for_text_run(text_style: Option<TextStyle>) -> FontId {
    match text_style {
        Some(style) => text_font_for_style(style).unwrap_or(FontId::Math),
        None => FontId::RomanRegular,
    }
}

/// Font-derived glyph metrics (em units) for a glyph drawn from `font`.
///
/// For [`FontId::Math`] this defers to the hand-tuned tables in
/// [`super::metrics`] (italic vs upright). For text faces it reads the advance
/// width and bounding box straight from the face so layout positions line up
/// with the drawn outlines. Glyphs absent from the chosen text face fall back
/// to the Math-font metric tables (the emitters fall back to the Math glyph).
#[inline]
pub fn text_metrics(ch: char, italic: bool, font: FontId) -> GlyphMetrics {
    if font.is_math() {
        return if italic {
            glyph_metrics(ch)
        } else {
            glyph_metrics_upright(ch)
        };
    }
    #[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
    return backend::cached_metrics(font, ch);
    #[cfg(all(mathema_font_tables, feature = "mathema-fonts"))]
    face_glyph_metrics(font, ch).unwrap_or_else(|| glyph_metrics_upright(ch))
}

/// Read advance/bbox metrics for `ch` from `font`'s face, or `None` if absent.
pub(super) fn face_glyph_metrics(font: FontId, ch: char) -> Option<GlyphMetrics> {
    let f = face(font);
    let upem = f64::from(f.units_per_em());
    let gid = glyph_index(font, ch)?;
    #[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
    let (advance, bounds) = (
        f.glyph_hor_advance(gid).unwrap_or(0),
        f.glyph_bounding_box(gid),
    );
    #[cfg(all(mathema_font_tables, feature = "mathema-fonts"))]
    let (advance, bounds) = {
        let row = f.row(gid)?;
        (row.advance, (row.path != 0).then_some(row.bounds))
    };
    let width = f64::from(advance) / upem;
    let (height, depth) = match bounds {
        Some(bbox) => (
            (f64::from(bbox.y_max) / upem).max(0.0),
            (-f64::from(bbox.y_min) / upem).max(0.0),
        ),
        None => (0.0, 0.0),
    };
    // Only the Math font has a MATH table.
    let italic = backend::italic(font, gid).map_or(0.0, |value| f64::from(value) / upem);
    Some(GlyphMetrics::new(height, depth, width, italic))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scripts and scripts of scripts each have a glyph of their own (`ssty`),
    /// and a character without such designs has none.
    #[test]
    fn script_designs_have_their_own_glyphs() {
        for ch in ['\u{1D467}', 'A', '2', '\u{1D6FC}', '\u{2032}'] {
            let text = glyph_index(FontId::Math, ch).unwrap();
            let script = glyph_index(FontId::MathScript, ch).unwrap();
            let script_script = glyph_index(FontId::MathScriptScript, ch).unwrap();
            assert!(
                text != script && script != script_script && text != script_script,
                "{ch}"
            );
            assert_eq!(script_font(ch, 1), Some(FontId::MathScript));
            assert_eq!(script_font(ch, 2), Some(FontId::MathScriptScript));
            assert_eq!(script_font(ch, 0), None);
        }
        for ch in ['+', '=', '(', '\u{2211}'] {
            assert_eq!(glyph_index(FontId::MathScript, ch), None, "{ch}");
            assert_eq!(script_font(ch, 1), None, "{ch}");
        }
        // Their metrics are those of their glyphs.
        let width = |id| text_metrics('2', false, id).width;
        assert!(width(FontId::MathScriptScript) > width(FontId::MathScript));
        assert!(width(FontId::MathScript) > width(FontId::Math));
    }

    #[test]
    fn every_font_parses() {
        for id in ALL_FONTS {
            let f = face(id);
            assert!(f.units_per_em() > 0, "{id:?} should parse");
            assert!(font_info(id).units_per_em > 0.0, "{id:?} info");
        }
    }

    #[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
    #[test]
    fn math_aliases_shared_font_data() {
        assert!(std::ptr::eq(
            font_bytes(FontId::Math),
            super::super::FONT_DATA
        ));
    }

    #[test]
    fn roman_regular_has_basic_latin() {
        let m = text_metrics('A', false, FontId::RomanRegular);
        assert!(m.width > 0.0 && m.height > 0.0);
    }

    #[test]
    fn mono_is_monospaced() {
        let i = text_metrics('i', false, FontId::MonoRegular);
        let w = text_metrics('w', false, FontId::MonoRegular);
        assert!(
            (i.width - w.width).abs() < 1e-6,
            "mono advances should be equal: i={} w={}",
            i.width,
            w.width
        );
    }

    #[test]
    fn notdef_cmap_entry_has_no_embedded_glyph() {
        let ch = '\u{ffff}';
        assert_eq!(face(FontId::RomanRegular).glyph_index(ch), Some(GlyphId(0)));
        assert_eq!(glyph_index(FontId::RomanRegular, ch), None);
    }

    #[test]
    fn missing_glyph_falls_back() {
        // A codepoint absent from lmroman falls back to a positive-width metric.
        let m = text_metrics('\u{1D538}', false, FontId::RomanRegular);
        assert!(m.width > 0.0);
    }

    #[test]
    fn style_mapping_keeps_specials_on_math() {
        assert_eq!(
            text_font_for_style(TextStyle::Bold),
            Some(FontId::RomanBold)
        );
        assert_eq!(
            text_font_for_style(TextStyle::Monospace),
            Some(FontId::MonoRegular)
        );
        assert_eq!(text_font_for_style(TextStyle::Italic), None);
        assert_eq!(text_font_for_style(TextStyle::DoubleStruck), None);
        assert_eq!(text_font_for_style(TextStyle::Fraktur), None);
        assert_eq!(font_for_text_run(None), FontId::RomanRegular);
        assert_eq!(
            font_for_text_run(Some(TextStyle::DoubleStruck)),
            FontId::Math
        );
    }
}
