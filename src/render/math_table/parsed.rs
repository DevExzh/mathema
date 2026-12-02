//! Lazy extraction of Math metrics and constants for the shipping renderer.
use super::{GlyphMetrics, MathConstants};
use std::collections::HashMap;
use std::sync::LazyLock;

/// Parsed font data with glyph metrics for every codepoint in the font.
struct FontMetrics {
    /// Map from Unicode character to its glyph metrics (in em units).
    metrics: HashMap<char, GlyphMetrics>,
    /// Top accent attachment points (em units).
    top_accents: HashMap<char, f64>,
}

/// Lazily-parsed font metrics, initialized on first access.
static PARSED_METRICS: LazyLock<FontMetrics> = LazyLock::new(|| {
    let font_bytes = crate::render::FONT_DATA;
    let face = ttf_parser::Face::parse(font_bytes, 0).expect("embedded font data must be valid");
    let upem = face.units_per_em() as f64;

    // Access the MATH table for italic corrections.
    let italic_corrections = face
        .tables()
        .math
        .as_ref()
        .and_then(|math| math.glyph_info.as_ref())
        .and_then(|info| info.italic_corrections.as_ref());

    let top_accent_attachments = face
        .tables()
        .math
        .as_ref()
        .and_then(|math| math.glyph_info.as_ref())
        .and_then(|info| info.top_accent_attachments.as_ref());

    let mut metrics = HashMap::new();
    let mut top_accents = HashMap::new();

    // Iterate all cmap subtables to discover every codepoint in the font.
    if let Some(cmap) = face.tables().cmap.as_ref() {
        for subtable in cmap.subtables.into_iter() {
            if !subtable.is_unicode() {
                continue;
            }
            subtable.codepoints(|cp| {
                let Some(ch) = char::from_u32(cp) else {
                    return;
                };
                // Skip if we already have metrics for this character (from another subtable).
                if metrics.contains_key(&ch) {
                    return;
                }
                let Some(gid) = subtable.glyph_index(cp).filter(|gid| gid.0 != 0) else {
                    return;
                };

                // Width: horizontal advance in em units.
                let width = face.glyph_hor_advance(gid).unwrap_or(0) as f64 / upem;

                // Height and depth from bounding box.
                let (height, depth) = if let Some(bbox) = face.glyph_bounding_box(gid) {
                    // y_max is the top of the glyph (height above baseline).
                    // y_min is the bottom (negative means below baseline).
                    let h = (bbox.y_max as f64 / upem).max(0.0);
                    let d = (-(bbox.y_min as f64) / upem).max(0.0);
                    (h, d)
                } else {
                    (0.0, 0.0)
                };

                // Italic correction from the MATH table.
                let italic = italic_corrections
                    .and_then(|ic| ic.get(gid))
                    .map(|mv| mv.value as f64 / upem)
                    .unwrap_or(0.0);

                if let Some(at) = top_accent_attachments.and_then(|at| at.get(gid)) {
                    top_accents.insert(ch, f64::from(at.value) / upem);
                }

                // The advance of an integral includes its italic correction.
                let width = if crate::render::metrics::is_integral(ch) {
                    width - italic
                } else {
                    width
                };

                metrics.insert(ch, GlyphMetrics::new(height, depth, width, italic));
            });
        }
    }

    FontMetrics {
        metrics,
        top_accents,
    }
});

/// Look up font-derived glyph metrics for a character (math italic variant).
///
/// Returns `None` if the character is not present in the embedded font.
#[inline]
pub fn font_glyph_metrics(ch: char) -> Option<GlyphMetrics> {
    PARSED_METRICS.metrics.get(&ch).copied()
}

/// Horizontal point of a character's glyph that an accent is centred on.
pub fn top_accent_attachment(ch: char) -> Option<f64> {
    PARSED_METRICS.top_accents.get(&ch).copied()
}

static MATH_CONSTANTS: LazyLock<Option<MathConstants>> = LazyLock::new(|| {
    let face = ttf_parser::Face::parse(crate::render::FONT_DATA, 0).ok()?;
    extract_math_constants(&face)
});

/// Get the MATH table constants from the embedded font.
pub fn math_constants() -> Option<&'static MathConstants> {
    MATH_CONSTANTS.as_ref()
}

fn extract_math_constants(face: &ttf_parser::Face) -> Option<MathConstants> {
    let math = face.tables().math.as_ref()?;
    let consts = math.constants.as_ref()?;
    let upem = face.units_per_em() as f64;

    Some(MathConstants {
        axis_height: consts.axis_height().value as f64 / upem,
        fraction_rule_thickness: consts.fraction_rule_thickness().value as f64 / upem,
        overbar_rule_thickness: consts.overbar_rule_thickness().value as f64 / upem,
        underbar_rule_thickness: consts.underbar_rule_thickness().value as f64 / upem,
        radical_rule_thickness: consts.radical_rule_thickness().value as f64 / upem,
        fraction_num_display_gap: consts.fraction_num_display_style_gap_min().value as f64 / upem,
        fraction_denom_display_gap: consts.fraction_denom_display_style_gap_min().value as f64
            / upem,
        stack_display_gap: consts.stack_display_style_gap_min().value as f64 / upem,
        stack_gap: consts.stack_gap_min().value as f64 / upem,
        superscript_shift_up: consts.superscript_shift_up().value as f64 / upem,
        subscript_shift_down: consts.subscript_shift_down().value as f64 / upem,
        superscript_shift_up_cramped: f64::from(consts.superscript_shift_up_cramped().value) / upem,
        superscript_baseline_drop_max: f64::from(consts.superscript_baseline_drop_max().value)
            / upem,
        subscript_baseline_drop_min: f64::from(consts.subscript_baseline_drop_min().value) / upem,
        superscript_bottom_min: f64::from(consts.superscript_bottom_min().value) / upem,
        subscript_top_max: f64::from(consts.subscript_top_max().value) / upem,
        sub_superscript_gap_min: f64::from(consts.sub_superscript_gap_min().value) / upem,
        superscript_bottom_max_with_subscript: f64::from(
            consts.superscript_bottom_max_with_subscript().value,
        ) / upem,
        radical_vertical_gap: consts.radical_vertical_gap().value as f64 / upem,
        radical_display_vertical_gap: consts.radical_display_style_vertical_gap().value as f64
            / upem,
        accent_base_height: consts.accent_base_height().value as f64 / upem,
        delimiter_factor: 901,    // Not in MATH table, kept from TeX tradition
        delimiter_shortfall: 0.5, // Not in MATH table; TeX default of 5pt ≈ 0.5em
        radical_extra_ascender: consts.radical_extra_ascender().value as f64 / upem,
        radical_kern_before_degree: consts.radical_kern_before_degree().value as f64 / upem,
        radical_kern_after_degree: consts.radical_kern_after_degree().value as f64 / upem,
        radical_degree_bottom_raise_percent: consts.radical_degree_bottom_raise_percent(),
    })
}
