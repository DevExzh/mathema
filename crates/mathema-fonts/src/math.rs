use crate::{checked_gid, pack::words, short};
use read_fonts::{
    FontRef, TableProvider,
    tables::{
        gsub::{AlternateSubst, SubstitutionSubtables},
        layout::CoverageTable,
        math::MathValueRecord,
    },
    types::Tag,
};
use std::collections::BTreeMap;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Default)]
pub struct Math {
    constants: Vec<u8>,
    italics: Vec<u8>,
    accents: Vec<u8>,
    scripts: Vec<u8>,
    vertical: Vec<u8>,
    horizontal: Vec<u8>,
    variants: Vec<u8>,
    parts: Vec<u8>,
    pub coverage: Vec<u8>,
}

fn coverage(table: CoverageTable<'_>, expected: usize, count: u16) -> Result<Vec<u16>> {
    match &table {
        CoverageTable::Format1(t) if usize::from(t.glyph_count()) == t.glyph_array().len() => (),
        CoverageTable::Format2(t) if usize::from(t.range_count()) == t.range_records().len() => {
            if t.range_records()
                .iter()
                .any(|r| r.start_glyph_id() > r.end_glyph_id())
            {
                return Err("reversed coverage range".into());
            }
        },
        _ => return Err("invalid coverage format or length".into()),
    }
    let mut out = Vec::new();
    for gid in table.iter() {
        let id = checked_gid(gid.to_u32(), count)?;
        if out.last().is_some_and(|&p| p >= id) || table.get(gid) != Some(out.len() as u32) {
            return Err(format!("invalid coverage index {} for GID {id}", out.len()).into());
        }
        out.push(id);
    }
    if out.len() != expected {
        return Err(format!(
            "coverage count {} differs from record count {expected}",
            out.len()
        )
        .into());
    }
    Ok(out)
}

fn design_value(record: &MathValueRecord) -> Result<i16> {
    if !record.device_offset().is_null() {
        return Err("device-adjusted MathValue outside static design-unit profile".into());
    }
    Ok(record.value().to_i16())
}

fn values(
    table: CoverageTable<'_>,
    records: &[MathValueRecord],
    declared: u16,
    count: u16,
) -> Result<Vec<u8>> {
    if records.len() != usize::from(declared) {
        return Err("truncated MathValue records".into());
    }
    let gids = coverage(table, records.len(), count)?;
    let mut out = Vec::new();
    for (gid, value) in gids.into_iter().zip(records) {
        words(&mut out, &[gid, design_value(value)? as u16]);
    }
    Ok(out)
}

fn scripts(font: &FontRef<'_>, count: u16) -> Result<Vec<u8>> {
    let gsub = font.gsub()?;
    let features = gsub.feature_list()?;
    let lookups = gsub.lookup_list()?;
    if features.feature_records().len() != usize::from(features.feature_count())
        || lookups.lookups().len() != usize::from(lookups.lookup_count())
    {
        return Err("truncated feature or lookup directory".into());
    }
    let mut pairs = BTreeMap::new();
    for rec in features
        .feature_records()
        .iter()
        .filter(|f| f.feature_tag() == Tag::new(b"ssty"))
    {
        let feature = rec.feature(features.offset_data())?;
        if feature.lookup_list_indices().len() != usize::from(feature.lookup_index_count()) {
            return Err("truncated feature lookup indices".into());
        }
        for index in feature.lookup_list_indices() {
            let index = index.get();
            let lookup = lookups
                .lookups()
                .get(usize::from(index))
                .map_err(|e| format!("lookup {index}: {e}"))?;
            let SubstitutionSubtables::Alternate(tables) = lookup.subtables()? else {
                continue;
            };
            for table in tables.iter() {
                let AlternateSubst::Format1(table) = table? else {
                    return Err("unsupported alternate format".into());
                };
                let gids = coverage(
                    table.coverage()?,
                    usize::from(table.alternate_set_count()),
                    count,
                )?;
                let sets = table.alternate_sets();
                for (i, gid) in gids.into_iter().enumerate() {
                    let set = sets
                        .get(i)
                        .map_err(|e| format!("lookup {index} alternate set {i}: {e}"))?;
                    let alts = set.alternate_glyph_ids();
                    if alts.len() != usize::from(set.glyph_count()) {
                        return Err(format!("truncated alternate set {i}").into());
                    }
                    for g in alts {
                        checked_gid(g.get().to_u32(), count)
                            .map_err(|e| format!("lookup {index} alternate set {i}: {e}"))?;
                    }
                    if let [a, b, ..] = alts {
                        pairs
                            .entry(gid)
                            .or_insert([a.get().to_u16(), b.get().to_u16()]);
                    }
                }
            }
        }
    }
    if pairs.is_empty() {
        return Err("missing ssty alternate pairs".into());
    }
    let mut out = Vec::new();
    for (gid, [a, b]) in pairs {
        words(&mut out, &[gid, a, b]);
    }
    Ok(out)
}

impl Math {
    pub fn read(font: &FontRef<'_>, count: u16) -> Result<Self> {
        let table = font.math()?;
        if table.math_constants_offset().is_null()
            || table.math_glyph_info_offset().is_null()
            || table.math_variants_offset().is_null()
        {
            return Err("missing required constants, glyph info or variants offset".into());
        }
        let c = table
            .math_constants()
            .map_err(|e| format!("constants: {e}"))?;
        let info = table
            .math_glyph_info()
            .map_err(|e| format!("glyph info: {e}"))?;
        let variants = table
            .math_variants()
            .map_err(|e| format!("variants: {e}"))?;
        let mut constants = Vec::new();
        words(
            &mut constants,
            &[
                c.script_percent_scale_down() as u16,
                c.script_script_percent_scale_down() as u16,
                c.delimited_sub_formula_min_height().to_u16(),
                c.display_operator_min_height().to_u16(),
            ],
        );
        // The OpenType MathConstants table has 51 consecutive MathValueRecords
        // between the four scalar header fields and the final percentage.
        let range = c.math_leading_byte_range().start
            ..c.radical_degree_bottom_raise_percent_byte_range().start;
        for record in c.offset_data().read_array::<MathValueRecord>(range)? {
            constants.extend(design_value(record)?.to_le_bytes());
        }
        words(
            &mut constants,
            &[
                c.radical_degree_bottom_raise_percent() as u16,
                variants.min_connector_overlap().to_u16(),
            ],
        );
        let i = info
            .math_italics_correction_info()
            .transpose()?
            .ok_or("missing italics correction info")?;
        let a = info
            .math_top_accent_attachment()
            .transpose()?
            .ok_or("missing accent attachment info")?;
        let mut out = Self {
            constants,
            italics: values(
                i.coverage()?,
                i.italics_correction(),
                i.italics_correction_count(),
                count,
            )?,
            accents: values(
                a.top_accent_coverage()?,
                a.top_accent_attachment(),
                a.top_accent_attachment_count(),
                count,
            )?,
            scripts: scripts(font, count).map_err(|e| format!("GSUB ssty: {e}"))?,
            ..Default::default()
        };
        for (vertical, declared, cov, list) in [
            (
                true,
                variants.vert_glyph_count(),
                variants.vert_glyph_coverage(),
                variants.vert_glyph_constructions(),
            ),
            (
                false,
                variants.horiz_glyph_count(),
                variants.horiz_glyph_coverage(),
                variants.horiz_glyph_constructions(),
            ),
        ] {
            let Some(cov) = cov.transpose()? else {
                if declared != 0 {
                    return Err("construction coverage missing".into());
                }
                continue;
            };
            let gids = coverage(cov, usize::from(declared), count)?;
            for (i, base) in gids.into_iter().enumerate() {
                let c = list
                    .get(i)
                    .map_err(|e| format!("construction {i} (GID {base}): {e}"))?;
                let mut sizes = Vec::new();
                for v in c.math_glyph_variant_records() {
                    sizes.push([
                        checked_gid(v.variant_glyph().to_u32(), count)
                            .map_err(|e| format!("variant of GID {base}: {e}"))?,
                        v.advance_measurement().to_u16(),
                    ]);
                }
                if sizes.len() != usize::from(c.variant_count()) {
                    return Err(format!("truncated variants for GID {base}").into());
                }
                sizes.sort_by_key(|v| v[1]);
                let start = short(out.variants.len() / 4, "variant span")?;
                for v in &sizes {
                    words(&mut out.variants, v);
                }
                let pstart = short(out.parts.len() / 10, "part span")?;
                let assembly = c.glyph_assembly().transpose()?;
                let (part_count, correction) = if let Some(a) = &assembly {
                    if usize::from(a.part_count()) != a.part_records().len() {
                        return Err(format!("truncated assembly for GID {base}").into());
                    }
                    for p in a.part_records() {
                        let gid = checked_gid(p.glyph_id().to_u32(), count)
                            .map_err(|e| format!("assembly of GID {base}: {e}"))?;
                        words(
                            &mut out.parts,
                            &[
                                gid,
                                p.start_connector_length().to_u16(),
                                p.end_connector_length().to_u16(),
                                p.full_advance().to_u16(),
                                p.part_flags().bits(),
                            ],
                        );
                    }
                    (a.part_count(), design_value(a.italics_correction())?)
                } else {
                    (0, 0)
                };
                let dir = if vertical {
                    &mut out.vertical
                } else {
                    &mut out.horizontal
                };
                words(
                    dir,
                    &[
                        base,
                        start,
                        c.variant_count(),
                        pstart,
                        part_count,
                        u16::from(assembly.is_some()),
                        correction as u16,
                    ],
                );
            }
        }
        short(out.variants.len() / 4, "variant span end")?;
        short(out.parts.len() / 10, "part span end")?;
        Ok(out)
    }

    pub fn sections(self) -> [Vec<u8>; 9] {
        [
            self.constants,
            self.italics,
            self.accents,
            self.scripts,
            self.vertical,
            self.horizontal,
            self.variants,
            self.parts,
            self.coverage,
        ]
    }
}
