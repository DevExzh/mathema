//! OpenType MATH table glyph variant lookup.
//!
//! Extracts vertical and horizontal glyph variants from the embedded Latin Modern Math
//! font's MATH table. This allows the renderer to select properly designed larger glyph
//! variants for delimiters and large operators instead of simply scaling the base glyph.
//!
//! The MATH table provides two kinds of size variants:
//! 1. **Pre-designed variants**: Complete glyphs at specific larger sizes
//! 2. **Glyph assembly**: Recipes for constructing arbitrarily tall glyphs from parts
//!
#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
mod parsed;
#[cfg(not(all(mathema_font_tables, feature = "mathema-fonts")))]
use parsed as source;
#[cfg(all(mathema_font_tables, feature = "mathema-fonts"))]
mod generated;
#[cfg(all(mathema_font_tables, feature = "mathema-fonts"))]
use generated as source;
pub use source::display_operator_min_height;

#[derive(Clone, Copy)]
pub(super) enum Axis {
    Vertical,
    Horizontal,
}

/// A single part in an OpenType MATH vertical glyph assembly (e.g. the bottom
/// hook, stretchy extender, or top of a radical/brace).
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
struct AssemblyPart {
    glyph_id: u16,
    /// Full advance of the part along the assembly axis, in em.
    full_adv_em: f64,
    /// Connector overlap length on the start (lower) side, in em.
    start_conn_em: f64,
    /// Connector overlap length on the end (upper) side, in em.
    end_conn_em: f64,
    /// Whether this part may be repeated to stretch the assembly.
    is_extender: bool,
    /// Glyph bbox bottom relative to its own baseline, in em (≤ 0 when below).
    y_min_em: f64,
    /// Glyph bbox top relative to its own baseline, in em.
    y_max_em: f64,
}

/// A parsed vertical assembly recipe (parts ordered bottom → top).
#[derive(Debug, Clone)]
#[allow(dead_code)]
struct AssemblyRecipe {
    parts: Vec<AssemblyPart>,
    /// Horizontal advance (width) of the assembly, in em.
    width_em: f64,
}

/// One positioned part instance in a stretched assembly, ready to render.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct AssemblyPlacement {
    /// Glyph ID to draw.
    pub glyph_id: u16,
    /// Baseline shift (em) of this part above the assembly's bottom origin.
    pub shift_em: f64,
}

/// A fully laid-out stretchy assembly at a requested target height.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct StretchyAssembly {
    /// Part instances, bottom → top, each with its baseline shift in em.
    pub placements: Vec<AssemblyPlacement>,
    /// Assembly width (advance), in em.
    pub width_em: f64,
    /// Highest ink above the assembly bottom origin, in em.
    pub ink_top_em: f64,
    /// Lowest ink relative to the assembly bottom origin, in em (≤ 0).
    pub ink_bottom_em: f64,
}

/// A pre-designed glyph variant from the MATH table.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)] // fields used only when `raster` feature is enabled
pub struct VariantGlyph {
    /// The glyph ID in the font (for use with fontdue's `rasterize_indexed`).
    pub glyph_id: u16,
    /// The advance measurement in em units (height for vertical, width for horizontal).
    pub advance_em: f64,
    /// Glyph bounding-box top (y-max) above the baseline, in em units (nominal scale).
    pub y_max_em: f64,
    /// Glyph bounding-box bottom (y-min) relative to the baseline, in em units
    /// (negative when the glyph descends below the baseline).
    pub y_min_em: f64,
    /// Horizontal advance of the glyph, in em units (nominal scale).
    pub h_adv_em: f64,
}

/// Select the best vertical glyph variant for a character at the given target height.
///
/// Returns the smallest variant whose advance is >= `target_height_em`, or the largest
/// available variant if none is large enough.
///
/// Returns `None` if no variants exist for this character.
#[allow(dead_code)] // called from raster.rs (feature-gated)
pub fn select_vertical_variant(ch: char, target_height_em: f64) -> Option<VariantGlyph> {
    select_variant(ch, target_height_em, Axis::Vertical)
}

fn select_variant(ch: char, target: f64, axis: Axis) -> Option<VariantGlyph> {
    let mut variants = source::variants(ch, axis)?;
    let mut all = variants.clone();
    variants
        .find(|v| v.advance_em >= target)
        .or_else(|| all.next_back())
}

/// Select the display-mode variant for a large operator character.
///
/// Uses the MATH table's `display_operator_min_height` to find a variant
/// that meets the minimum height for display-mode operators.
///
/// Returns `None` if no display variant exists.
#[allow(dead_code)] // called from raster.rs (feature-gated)
pub fn display_operator_variant(ch: char) -> Option<VariantGlyph> {
    let minimum = display_operator_min_height();
    if minimum <= 0.0 {
        return None;
    }
    select_vertical_variant(ch, minimum)
}

/// Select the best horizontal glyph variant for a character at the given target width.
///
/// Returns the smallest variant whose advance is >= `target_width_em`, or the largest
/// available variant if none is wide enough.
///
/// Returns `None` if no horizontal variants exist for this character.
#[allow(dead_code)]
pub fn select_horizontal_variant(ch: char, target_width_em: f64) -> Option<VariantGlyph> {
    select_variant(ch, target_width_em, Axis::Horizontal)
}

/// Select a vertical variant for a stretchy **delimiter** at `target_height_em`,
/// but only when the variant fits without significant stretching.
///
/// `select_vertical_variant` always returns *some* variant (the largest when
/// none is tall enough), which the emitters then scale to the exact target —
/// stretching the largest discrete glyph by 1.5–2× looks badly distorted. For
/// delimiters we instead return `None` once the target exceeds the largest
/// variant by more than ~5%, so the caller falls back to the synthetic
/// delimiter path, which scales cleanly to any height. Layout and every emitter
/// call this so the reserved width and the drawn glyph always agree.
#[allow(dead_code)]
pub fn delimiter_variant(ch: char, target_height_em: f64) -> Option<VariantGlyph> {
    let v = select_vertical_variant(ch, target_height_em)?;
    if v.advance_em > 0.01 && target_height_em <= v.advance_em * 1.05 {
        Some(v)
    } else {
        None
    }
}

/// The shortest size variant, as a fraction of its target, a `\big`-family
/// delimiter may be drawn with.
pub const BIG_DELIM_MIN_FRACTION: f64 = 0.9;

/// The glyph construction a `\big`-family delimiter is drawn with.
#[derive(Debug, Clone, Copy)]
pub enum BigDelimiterGlyph {
    /// A pre-designed size variant, drawn at its natural size.
    Variant(VariantGlyph),
    /// No variant is tall enough: an extensible assembly at the target height.
    Assembly,
}

/// Choose the glyph for a `\big`-family delimiter `ch` of `target_height_em`
/// (in em of the delimiter's font size).
///
/// The targets are TeX's sizes: 1.2, 1.8, 2.4 and 3.0 em, the heights of the
/// cmex `size1`–`size4` glyphs that TeX, KaTeX and MathJax draw. Latin Modern
/// Math has more variants than cmex, in steps that differ per glyph (`(`:
/// 1.095, 1.195, 1.445, 1.793, …; `|`: 1.203, 1.445, 1.735, 2.085, 2.503, …;
/// `⟮`: 1.127, 1.229, …). The pick is the variant closest to the target by
/// ratio among those at least [`BIG_DELIM_MIN_FRACTION`] as tall, which is
/// the cmex-equivalent glyph wherever the font has one, and otherwise the
/// nearest designed size (`\Big|` 1.735, `\bigg/` 2.249). When no variant is
/// tall enough the font's extensible assembly is built at the exact target;
/// a glyph with neither gets its largest variant.
///
/// Returns `None` when the font has no vertical variants for `ch`.
pub fn big_delimiter_glyph(ch: char, target_height_em: f64) -> Option<BigDelimiterGlyph> {
    let variants = source::variants(ch, Axis::Vertical)?;
    let min_height = target_height_em * BIG_DELIM_MIN_FRACTION;
    let distance = |v: &VariantGlyph| (v.advance_em / target_height_em).ln().abs();
    if let Some(v) = variants
        .clone()
        .filter(|v| v.advance_em >= min_height)
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
    {
        return Some(BigDelimiterGlyph::Variant(v));
    }
    if source::has_assembly(ch) {
        Some(BigDelimiterGlyph::Assembly)
    } else {
        variants.clone().next_back().map(BigDelimiterGlyph::Variant)
    }
}

/// Build a stretchy vertical assembly for `ch` tall enough to reach
/// `target_height_em`, using the font's OpenType MATH `GlyphAssembly` parts
/// (e.g. radical checkmark + stretchy extender + top, or the 5-part brace).
///
/// Returns `None` when the glyph has no assembly recipe. The returned
/// placements are ordered bottom → top; each `shift_em` is the baseline offset
/// of that part above the assembly's bottom origin. This is the same mechanism
/// MathJax/HarfBuzz use, so tall delimiters stay proportional instead of being
/// uniformly scaled or approximated by a synthetic path.
#[allow(dead_code)]
pub fn vertical_assembly(ch: char, target_height_em: f64) -> Option<StretchyAssembly> {
    let recipe = source::recipe(ch)?;
    let parts = &recipe.parts;
    if parts.is_empty() {
        return None;
    }

    let min_overlap = source::min_overlap();
    // Maximum overlap any connection allows = min over adjacent connector pairs.
    let mut max_overlap = f64::INFINITY;
    for w in parts.windows(2) {
        max_overlap = max_overlap.min(w[0].end_conn_em.min(w[1].start_conn_em));
    }
    if !max_overlap.is_finite() {
        max_overlap = min_overlap;
    }
    let max_overlap = max_overlap.max(min_overlap);

    let fixed_count = parts.iter().filter(|p| !p.is_extender).count();
    let ext_count = parts.iter().filter(|p| p.is_extender).count();
    let fixed_sum: f64 = parts
        .iter()
        .filter(|p| !p.is_extender)
        .map(|p| p.full_adv_em)
        .sum();
    let ext_sum: f64 = parts
        .iter()
        .filter(|p| p.is_extender)
        .map(|p| p.full_adv_em)
        .sum();

    // Smallest repetition count whose maximum achievable size reaches the target.
    let mut rep = 1usize;
    if ext_count > 0 {
        loop {
            let num_parts = fixed_count + ext_count * rep;
            let conns = num_parts.saturating_sub(1) as f64;
            let full = fixed_sum + ext_sum * rep as f64;
            let max_size = full - conns * min_overlap;
            if max_size >= target_height_em || rep > 256 {
                break;
            }
            rep += 1;
        }
    }

    // Expand the part sequence with extenders repeated `rep` times.
    let mut seq: Vec<&AssemblyPart> = Vec::with_capacity(fixed_count + ext_count * rep);
    for p in parts {
        let n = if p.is_extender { rep } else { 1 };
        for _ in 0..n {
            seq.push(p);
        }
    }
    let num_parts = seq.len();
    let conns = num_parts.saturating_sub(1) as f64;
    let full: f64 = seq.iter().map(|p| p.full_adv_em).sum();

    // Choose a single overlap to hit the target as closely as possible.
    let overlap = if conns > 0.0 {
        ((full - target_height_em) / conns).clamp(min_overlap, max_overlap)
    } else {
        0.0
    };

    // Stack bottom → top, accumulating advance minus overlap.
    let mut placements = Vec::with_capacity(num_parts);
    let mut ink_top = f64::NEG_INFINITY;
    let mut ink_bottom = f64::INFINITY;
    let mut shift = 0.0_f64;
    for (i, p) in seq.iter().enumerate() {
        placements.push(AssemblyPlacement {
            glyph_id: p.glyph_id,
            shift_em: shift,
        });
        ink_top = ink_top.max(shift + p.y_max_em);
        ink_bottom = ink_bottom.min(shift + p.y_min_em);
        shift += p.full_adv_em;
        if i < num_parts - 1 {
            shift -= overlap;
        }
    }

    Some(StretchyAssembly {
        placements,
        width_em: recipe.width_em,
        ink_top_em: ink_top,
        ink_bottom_em: ink_bottom,
    })
}

/// Whether a character is a large (n-ary) operator that may have display-size
/// MATH-table variants (∑, ∫, ∏, …). Shared by the raster and SVG emitters so
/// both pick the same variant glyph for display-mode operators.
#[inline]
#[allow(dead_code)]
pub fn is_large_op_char(ch: char) -> bool {
    matches!(
        ch,
        '∑' | '∏'
            | '∐'
            | '∫'
            | '∬'
            | '∭'
            | '⨌'
            | '∮'
            | '∯'
            | '∰'
            | '⋂'
            | '⋃'
            | '⋁'
            | '⋀'
            | '⨀'
            | '⨁'
            | '⨂'
            | '⨄'
            | '⨆'
    )
}

/// Get all vertical variants for a character (for debugging/testing).
#[cfg(test)]
pub fn vertical_variants(ch: char) -> Option<Vec<VariantGlyph>> {
    Some(source::variants(ch, Axis::Vertical)?.collect())
}

/// Get all horizontal variants for a character (for debugging/testing).
#[cfg(test)]
pub fn horizontal_variants(ch: char) -> Option<Vec<VariantGlyph>> {
    Some(source::variants(ch, Axis::Horizontal)?.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_table_is_non_empty() {
        assert!(
            vertical_variants('|').is_some(),
            "MATH table should have vertical variants"
        );
    }

    #[test]
    fn display_op_min_height_is_reasonable() {
        let h = display_operator_min_height();
        assert!(
            h > 0.5 && h < 3.0,
            "display_operator_min_height should be between 0.5 and 3.0 em, got {h}"
        );
    }

    #[test]
    fn left_paren_has_variants() {
        let variants = vertical_variants('(');
        assert!(
            variants.is_some(),
            "left paren should have vertical variants"
        );
        let variants = variants.unwrap();
        assert!(
            variants.len() >= 2,
            "left paren should have at least 2 variants, got {}",
            variants.len()
        );
        // Variants should be sorted by ascending advance.
        for w in variants.windows(2) {
            assert!(
                w[0].advance_em <= w[1].advance_em,
                "variants should be sorted by advance"
            );
        }
    }

    #[test]
    fn right_paren_has_variants() {
        assert!(vertical_variants(')').is_some());
    }

    #[test]
    fn left_bracket_has_variants() {
        assert!(vertical_variants('[').is_some());
    }

    #[test]
    fn left_brace_has_variants() {
        assert!(vertical_variants('{').is_some());
    }

    #[test]
    fn sum_has_display_variant() {
        let v = display_operator_variant('\u{2211}');
        assert!(v.is_some(), "∑ should have a display variant");
        let v = v.unwrap();
        assert!(
            v.advance_em > 0.5,
            "display variant advance should be > 0.5 em"
        );
    }

    #[test]
    fn integral_has_display_variant() {
        let v = display_operator_variant('\u{222B}');
        assert!(v.is_some(), "∫ should have a display variant");
    }

    #[test]
    fn product_has_display_variant() {
        let v = display_operator_variant('\u{220F}');
        assert!(v.is_some(), "∏ should have a display variant");
    }

    #[test]
    fn select_variant_returns_smallest_fitting() {
        let variants = vertical_variants('(').unwrap();
        if variants.len() >= 2 {
            // Request a height between the first and second variant advances.
            let mid = (variants[0].advance_em + variants[1].advance_em) / 2.0;
            let selected = select_vertical_variant('(', mid).unwrap();
            assert_eq!(
                selected.glyph_id, variants[1].glyph_id,
                "should select the second (larger) variant"
            );
        }
    }

    #[test]
    fn select_variant_returns_largest_when_too_tall() {
        let variants = vertical_variants('(').unwrap();
        let huge_target = 100.0; // way larger than any variant
        let selected = select_vertical_variant('(', huge_target).unwrap();
        assert_eq!(
            selected.glyph_id,
            variants.last().unwrap().glyph_id,
            "should return the largest variant"
        );
    }

    #[test]
    fn no_variants_for_regular_letter() {
        assert!(
            vertical_variants('x').is_none(),
            "regular letters should not have vertical variants"
        );
    }

    #[test]
    fn horizontal_variants_sorted() {
        let mut count = 0;
        for ch in (0..=0x10ffff).filter_map(char::from_u32) {
            if let Some(variants) = horizontal_variants(ch) {
                assert!(
                    variants.is_sorted_by(|a, b| a.advance_em <= b.advance_em),
                    "{ch}"
                );
                count += 1;
            }
        }
        assert!(count > 0);
    }

    #[test]
    fn select_horizontal_variant_returns_none_for_missing() {
        assert!(
            select_horizontal_variant('x', 1.0).is_none(),
            "regular letter x should have no horizontal variants"
        );
    }
}
