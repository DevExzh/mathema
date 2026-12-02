//! Standalone SVG paths in font units with the y axis negated.
use super::fonts_registry::{self, FontId};
#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
use std::fmt::Write;

#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
mod parsed;
#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
pub(crate) use parsed::*;

#[cfg(all(mathema_font_tables, feature = "mathema-fonts"))]
mod generated;
#[cfg(all(mathema_font_tables, feature = "mathema-fonts"))]
pub(crate) use generated::*;

/// Embedded glyph paths are shared between documents while a bounded outline
/// cache holds them. In-flight renders keep their own reference when it clears.
pub(crate) type OutlineHandle = std::sync::Arc<GlyphOutline>;

#[derive(Debug, Clone)]
pub struct GlyphOutline {
    path_data: String,
    /// Horizontal advance width in font units.
    pub advance_width: f64,
}

impl GlyphOutline {
    /// The outline writer emits only ASCII path commands, numbers and separators.
    #[inline]
    pub(crate) fn svg_path_data(&self) -> &str {
        &self.path_data
    }
}

/// Font-level metrics needed for coordinate transforms.
#[derive(Debug, Clone, Copy)]
pub struct FontInfo {
    /// Font design units per em-square (typically 1000 or 2048).
    pub units_per_em: f64,
}

/// Font-level metrics (units per em) for a font identity.
#[inline]
pub fn font_info(font: FontId) -> FontInfo {
    fonts_registry::font_info(font)
}

/// Builds one SVG path attribute from a glyph’s ordered outline callbacks.
/// Y-coordinates are negated to convert from font coordinates (y-up) to SVG (y-down).
pub(crate) struct SvgPathBuilder {
    pw: super::path_writer::PathWriter,
    #[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
    scratch: String,
}

impl SvgPathBuilder {
    fn new() -> Self {
        Self {
            pw: super::path_writer::PathWriter::with_capacity(256),
            #[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
            scratch: String::with_capacity(16),
        }
    }

    /// Format a font-unit coordinate compactly (integer when exact, else one
    /// decimal) into `scratch`, then push it through the minimal writer.
    #[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
    fn coord(&mut self, v: f32) {
        self.scratch.clear();
        let _ = write!(self.scratch, "{}", fmt_coord(v));
        self.pw.number(&self.scratch);
    }

    // The v2 generator checks every control point is an exact signed integer.
    #[cfg(all(mathema_font_tables, feature = "mathema-fonts"))]
    fn coord(&mut self, v: f32) {
        self.pw.push_i32(v as i32);
    }

    fn finish(self) -> String {
        self.pw.finish()
    }
}

/// Format a font-unit coordinate compactly: integer when exact, 1 decimal otherwise.
#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
fn fmt_coord(v: f32) -> CompactCoord {
    CompactCoord(v)
}

#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
struct CompactCoord(f32);

#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
impl std::fmt::Display for CompactCoord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let v = self.0;
        let rounded = (v * 10.0).round() / 10.0;
        if (rounded - rounded.round()).abs() < 0.01 {
            write!(f, "{}", rounded as i32)
        } else {
            write!(f, "{rounded:.1}")
        }
    }
}

impl fonts_registry::OutlineBuilder for SvgPathBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pw.cmd(b'M');
        self.coord(x);
        self.coord(-y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.pw.cmd(b'L');
        self.coord(x);
        self.coord(-y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.pw.cmd(b'Q');
        self.coord(x1);
        self.coord(-y1);
        self.coord(x);
        self.coord(-y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pw.cmd(b'C');
        self.coord(x1);
        self.coord(-y1);
        self.coord(x2);
        self.coord(-y2);
        self.coord(x);
        self.coord(-y);
    }

    fn close(&mut self) {
        self.pw.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
    static FONT_DATA: &[u8] = include_bytes!("fonts/LatinModernMath-Regular.otf");

    #[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
    #[test]
    fn parse_font_info_returns_valid_metrics() {
        let info = parse_font_info(FONT_DATA).expect("valid font");
        assert!((info.units_per_em - 1000.0).abs() < 1.0);
    }

    #[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
    #[test]
    fn parse_font_info_rejects_garbage() {
        assert!(parse_font_info(b"not a font").is_none());
    }

    #[test]
    fn extract_glyph_for_letter_x() {
        let outline = extract_glyph(FontId::Math, 'x').expect("x should have outline");
        assert!(
            !outline.svg_path_data().is_empty(),
            "path data should not be empty"
        );
        assert!(
            outline.svg_path_data().starts_with('M'),
            "path should start with M command"
        );
        assert!(
            outline.svg_path_data().contains('Z'),
            "path should be closed"
        );
        assert!(
            outline.advance_width > 0.0,
            "advance width should be positive"
        );
    }

    #[test]
    fn extract_glyph_for_digit_2() {
        let outline = extract_glyph(FontId::Math, '2').expect("2 should have outline");
        assert!(outline.svg_path_data().starts_with('M'));
        assert!(outline.advance_width > 0.0);
    }

    #[test]
    fn extract_glyph_for_plus() {
        let outline = extract_glyph(FontId::Math, '+').expect("+ should have outline");
        assert!(outline.svg_path_data().starts_with('M'));
    }

    #[test]
    fn extract_glyph_for_space_returns_none() {
        assert!(extract_glyph(FontId::Math, ' ').is_none());
    }

    #[test]
    fn extract_glyph_for_nonexistent_char_returns_none() {
        assert!(extract_glyph(FontId::Math, '\u{F8FF}').is_none());
    }

    #[test]
    fn path_data_has_negated_y() {
        let outline = extract_glyph(FontId::Math, 'A').expect("A should have outline");
        let d = &outline.svg_path_data();
        assert!(d.starts_with('M'), "path must start with a moveto: {d}");
        // 'A' extends above baseline, so after negation (font y-up → SVG y-down)
        // some y-coordinates are negative. Scan numeric tokens for a value < -1.
        // The minimized encoding fuses commands with numbers (e.g. `M717-123`),
        // so split on the number grammar rather than whitespace.
        let bytes = d.as_bytes();
        let mut has_negative_y = false;
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if b == b'-' || b == b'.' || b.is_ascii_digit() {
                let start = i;
                if bytes[i] == b'-' {
                    i += 1;
                }
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                    i += 1;
                }
                if let Ok(v) = d[start..i].parse::<f64>()
                    && v < -1.0
                {
                    has_negative_y = true;
                    break;
                }
            } else {
                i += 1;
            }
        }
        assert!(
            has_negative_y,
            "path should contain negated y values for glyph above baseline: {d}"
        );
    }

    #[test]
    fn path_data_coordinates_are_compact() {
        let outline = extract_glyph(FontId::Math, 'x').expect("x should have outline");
        assert!(
            !outline.svg_path_data().contains(".0 "),
            "integer coords should not have .0 suffix"
        );
        assert!(
            !outline.svg_path_data().contains(".00"),
            "no excessive decimal places"
        );
    }

    #[test]
    fn extract_glyph_for_greek_alpha() {
        let outline = extract_glyph(FontId::Math, 'α');
        assert!(outline.is_some(), "α should have outline in LM Math");
    }

    #[test]
    fn extract_glyph_for_integral() {
        let outline = extract_glyph(FontId::Math, '∫');
        assert!(outline.is_some(), "∫ should have outline in LM Math");
    }

    #[test]
    fn extracted_paths_are_safe_for_direct_svg_embedding() {
        for ch in ['x', '2', 'α', '∫', '('] {
            let Some(outline) = extract_glyph(FontId::Math, ch) else {
                continue;
            };
            let path = outline.svg_path_data();
            assert!(
                !crate::writer::xml_chars::needs_xml_sanitization(path),
                "generated path for {ch:?} contains XML-sensitive bytes: {}",
                path
            );
            assert!(
                path.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric()
                        || matches!(byte, b' ' | b'.' | b'-' | b'+' | b'\n' | b'\r' | b'\t')
                }),
                "generated path for {ch:?} contains an unexpected byte"
            );
        }
    }
}
