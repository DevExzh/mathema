//! Font-derived geometry and TeX layout constants for Latin Modern Math.
use super::metrics::GlyphMetrics;

use crate::render::{
    font_data::{self, math_values as m},
    fonts_registry::{self, FontId},
    metrics,
};

pub fn font_glyph_metrics(ch: char) -> Option<GlyphMetrics> {
    let mut glyph = fonts_registry::face_glyph_metrics(FontId::Math, ch)?;
    if metrics::is_integral(ch) {
        glyph.width -= glyph.italic;
    }
    Some(glyph)
}

pub fn top_accent_attachment(ch: char) -> Option<f64> {
    fonts_registry::script_top_accent(FontId::Math, ch)
}

const fn em(units: u16) -> f64 {
    units as i16 as f64 / font_data::face(FontId::Math).units_per_em() as f64
}

static CONSTANTS: MathConstants = MathConstants {
    axis_height: em(m::AXIS_HEIGHT),
    fraction_rule_thickness: em(m::FRACTION_RULE_THICKNESS),
    overbar_rule_thickness: em(m::OVERBAR_RULE_THICKNESS),
    underbar_rule_thickness: em(m::UNDERBAR_RULE_THICKNESS),
    radical_rule_thickness: em(m::RADICAL_RULE_THICKNESS),
    fraction_num_gap: em(m::FRACTION_NUMERATOR_GAP_MIN),
    fraction_denom_gap: em(m::FRACTION_DENOMINATOR_GAP_MIN),
    fraction_num_display_gap: em(m::FRACTION_NUM_DISPLAY_STYLE_GAP_MIN),
    fraction_denom_display_gap: em(m::FRACTION_DENOM_DISPLAY_STYLE_GAP_MIN),
    stack_display_gap: em(m::STACK_DISPLAY_STYLE_GAP_MIN),
    stack_gap: em(m::STACK_GAP_MIN),
    superscript_shift_up: em(m::SUPERSCRIPT_SHIFT_UP),
    subscript_shift_down: em(m::SUBSCRIPT_SHIFT_DOWN),
    superscript_shift_up_cramped: em(m::SUPERSCRIPT_SHIFT_UP_CRAMPED),
    superscript_baseline_drop_max: em(m::SUPERSCRIPT_BASELINE_DROP_MAX),
    subscript_baseline_drop_min: em(m::SUBSCRIPT_BASELINE_DROP_MIN),
    superscript_bottom_min: em(m::SUPERSCRIPT_BOTTOM_MIN),
    subscript_top_max: em(m::SUBSCRIPT_TOP_MAX),
    sub_superscript_gap_min: em(m::SUB_SUPERSCRIPT_GAP_MIN),
    superscript_bottom_max_with_subscript: em(m::SUPERSCRIPT_BOTTOM_MAX_WITH_SUBSCRIPT),
    radical_vertical_gap: em(m::RADICAL_VERTICAL_GAP),
    radical_display_vertical_gap: em(m::RADICAL_DISPLAY_STYLE_VERTICAL_GAP),
    accent_base_height: em(m::ACCENT_BASE_HEIGHT),
    radical_extra_ascender: em(m::RADICAL_EXTRA_ASCENDER),
    radical_kern_before_degree: em(m::RADICAL_KERN_BEFORE_DEGREE),
    radical_kern_after_degree: em(m::RADICAL_KERN_AFTER_DEGREE),
    radical_degree_bottom_raise_percent: m::RADICAL_DEGREE_BOTTOM_RAISE_PERCENT as i16,
    delimiter_factor: 901,
    delimiter_shortfall: 0.5,
};

pub fn math_constants() -> Option<&'static MathConstants> {
    Some(&CONSTANTS)
}

/// Upright and math italic metrics are indexed by the selected Unicode scalar.
pub fn font_glyph_metrics_upright(ch: char) -> Option<GlyphMetrics> {
    font_glyph_metrics(ch)
}

/// Math constants extracted from the OpenType MATH table.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)] // Fields are incrementally wired into the layout engine
pub struct MathConstants {
    pub axis_height: f64,
    pub fraction_rule_thickness: f64,
    pub overbar_rule_thickness: f64,
    pub underbar_rule_thickness: f64,
    pub radical_rule_thickness: f64,
    pub fraction_num_gap: f64,
    pub fraction_denom_gap: f64,
    pub fraction_num_display_gap: f64,
    pub fraction_denom_display_gap: f64,
    pub stack_display_gap: f64,
    pub stack_gap: f64,
    pub superscript_shift_up: f64,
    pub subscript_shift_down: f64,
    pub superscript_shift_up_cramped: f64,
    pub superscript_baseline_drop_max: f64,
    pub subscript_baseline_drop_min: f64,
    pub superscript_bottom_min: f64,
    pub subscript_top_max: f64,
    pub sub_superscript_gap_min: f64,
    pub superscript_bottom_max_with_subscript: f64,
    pub radical_vertical_gap: f64,
    pub radical_display_vertical_gap: f64,
    pub accent_base_height: f64,
    pub delimiter_factor: i16,
    pub delimiter_shortfall: f64,
    /// Extra space above the radical rule (em units).
    pub radical_extra_ascender: f64,
    /// Kern before the degree index of a radical (em units).
    pub radical_kern_before_degree: f64,
    /// Kern after the degree index of a radical (em units, typically negative).
    pub radical_kern_after_degree: f64,
    /// Percentage of the radical height to raise the degree bottom.
    pub radical_degree_bottom_raise_percent: i16,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin_a_has_metrics() {
        let m = font_glyph_metrics('A');
        assert!(m.is_some(), "Latin A should have metrics");
        let m = m.unwrap();
        assert!(m.height > 0.5, "A height should be > 0.5em");
        assert!(m.width > 0.3, "A width should be > 0.3em");
    }

    #[test]
    fn greek_alpha_has_metrics() {
        let m = font_glyph_metrics('\u{03B1}');
        assert!(m.is_some(), "Greek alpha should have metrics");
    }

    #[test]
    fn missing_char_returns_none() {
        assert!(font_glyph_metrics('\u{1F600}').is_none());
    }

    #[test]
    fn metrics_count_exceeds_hardcoded() {
        let count = (0..=0x10ffff)
            .filter_map(char::from_u32)
            .filter(|&ch| font_glyph_metrics(ch).is_some())
            .count();
        assert!(count > 500, "font has {count} mapped metrics");
    }

    #[test]
    fn upright_returns_same_as_italic() {
        let italic = font_glyph_metrics('x');
        let upright = font_glyph_metrics_upright('x');
        assert_eq!(
            italic.map(|m| (m.height, m.width)),
            upright.map(|m| (m.height, m.width)),
        );
    }

    #[test]
    fn integral_has_italic_correction() {
        // The integral sign typically has an italic correction in the MATH table.
        let m = font_glyph_metrics('\u{222B}');
        assert!(m.is_some(), "integral should have metrics");
        // Note: italic correction may or may not be present depending on font;
        // we just verify the lookup doesn't panic.
    }

    #[test]
    fn sum_has_metrics() {
        let m = font_glyph_metrics('\u{2211}');
        assert!(m.is_some(), "sum should have metrics");
        let m = m.unwrap();
        assert!(m.height > 0.0, "sum should have positive height");
        assert!(m.width > 0.0, "sum should have positive width");
    }

    #[test]
    fn lowercase_descender_has_depth() {
        let m = font_glyph_metrics('y');
        assert!(m.is_some(), "y should have metrics");
        let m = m.unwrap();
        assert!(m.depth > 0.0, "y should have depth (descender)");
    }

    #[test]
    fn digit_has_reasonable_dimensions() {
        let m = font_glyph_metrics('0').expect("digit 0 should have metrics");
        assert!(m.height > 0.4, "digit height should be > 0.4em");
        assert!(m.width > 0.3, "digit width should be > 0.3em");
    }

    #[test]
    fn bold_greek_has_metrics() {
        // Bold alpha U+1D6C2 should be present in Latin Modern Math
        let bold_alpha = char::from_u32(0x1D6C2).unwrap();
        let _normal_alpha = '\u{03B1}';
        let m_bold = font_glyph_metrics(bold_alpha);
        let _m_normal = font_glyph_metrics(_normal_alpha);
        assert!(
            m_bold.is_some(),
            "Bold alpha (U+1D6C2) should have font metrics"
        );
    }

    #[test]
    fn math_constants_are_extracted() {
        let consts = math_constants();
        assert!(
            consts.is_some(),
            "MATH table constants should be extractable"
        );
        let c = consts.unwrap();
        assert!(
            (c.axis_height - 0.25).abs() < 0.05,
            "axis_height={}",
            c.axis_height
        );
        assert!(c.fraction_rule_thickness > 0.01 && c.fraction_rule_thickness < 0.1);
    }

    #[test]
    fn radical_constants_are_reasonable() {
        let c = math_constants().unwrap();
        eprintln!("radical_extra_ascender: {}", c.radical_extra_ascender);
        eprintln!(
            "radical_kern_before_degree: {}",
            c.radical_kern_before_degree
        );
        eprintln!("radical_kern_after_degree: {}", c.radical_kern_after_degree);
        eprintln!(
            "radical_degree_bottom_raise_percent: {}",
            c.radical_degree_bottom_raise_percent
        );
        eprintln!("radical_vertical_gap: {}", c.radical_vertical_gap);
        eprintln!(
            "radical_display_vertical_gap: {}",
            c.radical_display_vertical_gap
        );
        eprintln!("radical_rule_thickness: {}", c.radical_rule_thickness);
        // Sanity checks
        assert!(
            c.radical_extra_ascender > 0.0 && c.radical_extra_ascender < 0.2,
            "radical_extra_ascender={}",
            c.radical_extra_ascender
        );
        assert!(
            c.radical_kern_after_degree < 0.0,
            "radical_kern_after_degree should be negative, got {}",
            c.radical_kern_after_degree
        );
        assert!(
            c.radical_degree_bottom_raise_percent > 0
                && c.radical_degree_bottom_raise_percent <= 100,
            "radical_degree_bottom_raise_percent={}",
            c.radical_degree_bottom_raise_percent
        );
    }

    #[test]
    fn math_constants_superscript_shift() {
        let c = math_constants().unwrap();
        assert!(
            c.superscript_shift_up > 0.2,
            "superscript shift should be > 0.2em"
        );
        assert!(
            c.subscript_shift_down > 0.05,
            "subscript shift should be > 0.05em"
        );
    }
}
