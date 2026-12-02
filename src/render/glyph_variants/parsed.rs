use super::{AssemblyPart, AssemblyRecipe, Axis, VariantGlyph};
use std::sync::LazyLock;

/// Parsed vertical and horizontal glyph variants for all covered glyphs.
#[allow(dead_code)] // used only when `raster` feature is enabled
struct VariantTable {
    /// Map from base character to its sorted list of vertical variants
    /// (sorted by ascending advance_em).
    vertical: Vec<(char, Vec<VariantGlyph>)>,
    /// Map from base character to its sorted list of horizontal variants
    /// (sorted by ascending advance_em).
    horizontal: Vec<(char, Vec<VariantGlyph>)>,
    /// Map from base character to its vertical assembly recipe (parts).
    vertical_assemblies: Vec<(char, AssemblyRecipe)>,
    /// Minimum connector overlap between adjacent assembly parts, in em.
    min_connector_overlap: f64,
    /// The display_operator_min_height from the MATH constants, in em units.
    display_op_min_height: f64,
}

#[allow(dead_code)] // used by pub functions that are feature-gated consumers
static VARIANT_TABLE: LazyLock<VariantTable> = LazyLock::new(|| {
    let font_bytes = crate::render::FONT_DATA;
    let face = ttf_parser::Face::parse(font_bytes, 0).expect("embedded font data must be valid");
    let upem = face.units_per_em() as f64;

    let math = match face.tables().math.as_ref() {
        Some(m) => m,
        None => {
            return VariantTable {
                vertical: Vec::new(),
                horizontal: Vec::new(),
                vertical_assemblies: Vec::new(),
                min_connector_overlap: 0.0,
                display_op_min_height: 0.0,
            };
        },
    };

    let display_op_min_height = math
        .constants
        .as_ref()
        .map(|c| c.display_operator_min_height() as f64 / upem)
        .unwrap_or(0.0);

    let mut vertical = Vec::new();
    let mut horizontal = Vec::new();
    let mut vertical_assemblies: Vec<(char, AssemblyRecipe)> = Vec::new();
    let min_connector_overlap = math
        .variants
        .as_ref()
        .map(|v| v.min_connector_overlap as f64 / upem)
        .unwrap_or(0.0);

    // Build a `VariantGlyph`, looking up the variant glyph's bounding box and
    // horizontal advance (needed so the layout can position e.g. a radical
    // surd precisely relative to its vinculum).
    let mk_variant = |gid: ttf_parser::GlyphId, advance_em: f64| -> VariantGlyph {
        let (y_max_em, y_min_em) = face
            .glyph_bounding_box(gid)
            .map(|b| (b.y_max as f64 / upem, b.y_min as f64 / upem))
            .unwrap_or((0.0, 0.0));
        let h_adv_em = face.glyph_hor_advance(gid).unwrap_or(0) as f64 / upem;
        VariantGlyph {
            glyph_id: gid.0,
            advance_em,
            y_max_em,
            y_min_em,
            h_adv_em,
        }
    };

    if let Some(ref variants) = math.variants {
        // Iterate all cmap entries to find characters with vertical/horizontal variants.
        if let Some(cmap) = face.tables().cmap.as_ref() {
            for subtable in cmap.subtables.into_iter() {
                if !subtable.is_unicode() {
                    continue;
                }
                subtable.codepoints(|cp| {
                    let Some(ch) = char::from_u32(cp) else {
                        return;
                    };
                    let Some(gid) = face.glyph_index(ch) else {
                        return;
                    };
                    // Check if this glyph has vertical variants.
                    if let Some(construction) = variants.vertical_constructions.get(gid) {
                        let mut glyph_variants = Vec::new();
                        for i in 0..construction.variants.len() {
                            let Some(v) = construction.variants.get(i) else {
                                continue;
                            };
                            glyph_variants.push(mk_variant(
                                v.variant_glyph,
                                v.advance_measurement as f64 / upem,
                            ));
                        }
                        if !glyph_variants.is_empty() {
                            // Sort by advance (should already be sorted per spec, but be safe).
                            glyph_variants.sort_by(|a, b| a.advance_em.total_cmp(&b.advance_em));
                            vertical.push((ch, glyph_variants));
                        }
                        // Extract the stretchy assembly recipe, if present.
                        if let Some(asm) = construction.assembly {
                            let mut parts = Vec::new();
                            let mut width_em = 0.0_f64;
                            for i in 0..asm.parts.len() {
                                let Some(p) = asm.parts.get(i) else { continue };
                                let (y_min_em, y_max_em) = face
                                    .glyph_bounding_box(p.glyph_id)
                                    .map(|b| (b.y_min as f64 / upem, b.y_max as f64 / upem))
                                    .unwrap_or((0.0, 0.0));
                                let h_adv =
                                    face.glyph_hor_advance(p.glyph_id).unwrap_or(0) as f64 / upem;
                                width_em = width_em.max(h_adv);
                                parts.push(AssemblyPart {
                                    glyph_id: p.glyph_id.0,
                                    full_adv_em: p.full_advance as f64 / upem,
                                    start_conn_em: p.start_connector_length as f64 / upem,
                                    end_conn_em: p.end_connector_length as f64 / upem,
                                    is_extender: p.part_flags.extender(),
                                    y_min_em,
                                    y_max_em,
                                });
                            }
                            if !parts.is_empty() {
                                vertical_assemblies.push((ch, AssemblyRecipe { parts, width_em }));
                            }
                        }
                    }
                    // Check if this glyph has horizontal variants.
                    if let Some(construction) = variants.horizontal_constructions.get(gid) {
                        let mut glyph_variants = Vec::new();
                        for i in 0..construction.variants.len() {
                            let Some(v) = construction.variants.get(i) else {
                                continue;
                            };
                            glyph_variants.push(mk_variant(
                                v.variant_glyph,
                                v.advance_measurement as f64 / upem,
                            ));
                        }
                        if !glyph_variants.is_empty() {
                            glyph_variants.sort_by(|a, b| a.advance_em.total_cmp(&b.advance_em));
                            horizontal.push((ch, glyph_variants));
                        }
                    }
                });
            }
        }
    }

    // Sort by character for binary search.
    vertical.sort_by_key(|(ch, _)| *ch);
    // Deduplicate (multiple cmap subtables may list the same character).
    vertical.dedup_by_key(|(ch, _)| *ch);

    horizontal.sort_by_key(|(ch, _)| *ch);
    horizontal.dedup_by_key(|(ch, _)| *ch);

    vertical_assemblies.sort_by_key(|(ch, _)| *ch);
    vertical_assemblies.dedup_by_key(|(ch, _)| *ch);

    VariantTable {
        vertical,
        horizontal,
        vertical_assemblies,
        min_connector_overlap,
        display_op_min_height,
    }
});

pub(super) fn variants(
    ch: char,
    axis: Axis,
) -> Option<impl DoubleEndedIterator<Item = VariantGlyph> + Clone> {
    let list = match axis {
        Axis::Vertical => &VARIANT_TABLE.vertical,
        Axis::Horizontal => &VARIANT_TABLE.horizontal,
    };
    let idx = list.binary_search_by_key(&ch, |(c, _)| *c).ok()?;
    Some(list[idx].1.iter().copied())
}

pub(super) fn recipe(ch: char) -> Option<&'static AssemblyRecipe> {
    let table = &VARIANT_TABLE.vertical_assemblies;
    Some(&table[table.binary_search_by_key(&ch, |(c, _)| *c).ok()?].1)
}

pub(super) fn has_assembly(ch: char) -> bool {
    recipe(ch).is_some()
}
pub(super) fn min_overlap() -> f64 {
    VARIANT_TABLE.min_connector_overlap
}
pub fn display_operator_min_height() -> f64 {
    VARIANT_TABLE.display_op_min_height
}
