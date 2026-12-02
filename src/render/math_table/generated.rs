use super::{GlyphMetrics, MathConstants};
use crate::render::{
    font_data,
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

// Field indices are the OpenType MathConstants order in Mathema v2.
const fn em(index: usize) -> f64 {
    font_data::math_word(index) as i16 as f64 / font_data::face(FontId::Math).units_per_em() as f64
}

static CONSTANTS: MathConstants = MathConstants {
    axis_height: em(5),
    fraction_rule_thickness: em(38),
    overbar_rule_thickness: em(44),
    underbar_rule_thickness: em(47),
    radical_rule_thickness: em(51),
    fraction_num_display_gap: em(37),
    fraction_denom_display_gap: em(40),
    stack_display_gap: em(27),
    stack_gap: em(26),
    superscript_shift_up: em(11),
    subscript_shift_down: em(8),
    superscript_shift_up_cramped: em(12),
    superscript_baseline_drop_max: em(14),
    subscript_baseline_drop_min: em(10),
    superscript_bottom_min: em(13),
    subscript_top_max: em(9),
    sub_superscript_gap_min: em(15),
    superscript_bottom_max_with_subscript: em(16),
    radical_vertical_gap: em(49),
    radical_display_vertical_gap: em(50),
    accent_base_height: em(6),
    radical_extra_ascender: em(52),
    radical_kern_before_degree: em(53),
    radical_kern_after_degree: em(54),
    radical_degree_bottom_raise_percent: font_data::math_word(55) as i16,
    delimiter_factor: 901,
    delimiter_shortfall: 0.5,
};

pub fn math_constants() -> Option<&'static MathConstants> {
    Some(&CONSTANTS)
}
