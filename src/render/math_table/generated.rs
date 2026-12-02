use super::{GlyphMetrics, MathConstants};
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
