//! Injected only into the pinned reference checkout by capture.py.
use super::font_embed::extract_glyph_by_id;
use super::fonts_registry::{self as fonts, ALL_FONTS, FontId};
use std::{fmt::Write as _, fs, path::Path};
use ttf_parser::{GlyphId, OutlineBuilder};

type RasterFont = fontdue::Font;

fn raster_font(id: FontId) -> RasterFont {
    RasterFont::from_bytes(fonts::font_bytes(id), Default::default()).unwrap()
}

fn math_dump() -> String {
    let face = fonts::face(FontId::Math);
    let math = face.tables().math.unwrap();
    let c = math.constants.unwrap();
    let v = math.variants.unwrap();
    let info = math.glyph_info.unwrap();
    let constants = [
        c.axis_height().value,
        c.fraction_rule_thickness().value,
        c.overbar_rule_thickness().value,
        c.underbar_rule_thickness().value,
        c.radical_rule_thickness().value,
        c.fraction_num_display_style_gap_min().value,
        c.fraction_denom_display_style_gap_min().value,
        c.stack_display_style_gap_min().value,
        c.stack_gap_min().value,
        c.superscript_shift_up().value,
        c.subscript_shift_down().value,
        c.radical_vertical_gap().value,
        c.radical_display_style_vertical_gap().value,
        c.accent_base_height().value,
        c.radical_extra_ascender().value,
        c.radical_kern_before_degree().value,
        c.radical_kern_after_degree().value,
        c.radical_degree_bottom_raise_percent(),
    ];
    let mut out = format!(
        "constants {constants:?} {} {}\n",
        c.display_operator_min_height(),
        v.min_connector_overlap
    );
    let gsub = face.tables().gsub.unwrap();
    let mut alternates = Vec::new();
    for feature in gsub
        .features
        .into_iter()
        .filter(|f| f.tag == ttf_parser::Tag::from_bytes(b"ssty"))
    {
        for index in feature.lookup_indices {
            let lookup = gsub.lookups.get(index).unwrap();
            for table in lookup
                .subtables
                .into_iter::<ttf_parser::gsub::SubstitutionSubtable>()
            {
                if let ttf_parser::gsub::SubstitutionSubtable::Alternate(a) = table {
                    alternates.push(a);
                }
            }
        }
    }
    for n in 0..face.number_of_glyphs() {
        let gid = GlyphId(n);
        for (tag, values) in [
            ('i', info.italic_corrections),
            ('a', info.top_accent_attachments),
        ] {
            if let Some(value) = values.unwrap().get(gid) {
                writeln!(out, "{tag} {n} {}", value.value).unwrap();
            }
        }
        if let Some((a, b)) = alternates.iter().find_map(|table| {
            let set = table
                .alternate_sets
                .get(table.coverage.get(gid)?)?
                .alternates;
            Some((set.get(0)?.0, set.get(1)?.0))
        }) {
            writeln!(out, "s {n} {a} {b}").unwrap();
        }
        for (tag, list) in [
            ('v', v.vertical_constructions),
            ('h', v.horizontal_constructions),
        ] {
            if let Some(cons) = list.get(gid) {
                let mut vars: Vec<_> = cons.variants.into_iter().collect();
                vars.sort_by_key(|v| v.advance_measurement);
                for v in vars {
                    writeln!(
                        out,
                        "{tag} {n} {} {}",
                        v.variant_glyph.0, v.advance_measurement
                    )
                    .unwrap();
                }
                if tag == 'v'
                    && let Some(assembly) = cons.assembly
                {
                    for p in assembly.parts {
                        writeln!(
                            out,
                            "p {n} {} {} {} {} {}",
                            p.glyph_id.0,
                            p.start_connector_length,
                            p.end_connector_length,
                            p.full_advance,
                            u8::from(p.part_flags.extender())
                        )
                        .unwrap();
                    }
                }
            }
        }
    }
    out
}

fn coverage() -> Vec<u8> {
    let mut coverage = vec![0u8; 16384];
    for sub in fonts::face(FontId::Math).tables().cmap.unwrap().subtables {
        if sub.is_unicode() {
            sub.codepoints(|cp| {
                if cp < 0x20000 && sub.glyph_index(cp).is_some_and(|g| g.0 != 0) {
                    coverage[cp as usize / 8] |= 1 << (cp % 8);
                }
            });
        }
    }
    coverage
}

include!("font-records.rs");
