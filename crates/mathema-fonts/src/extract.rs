use crate::{Result, cmap::Maps, math::Math, outline::Outline, pack::Family, records::Glyph};
use read_fonts::{
    FontRef, TableProvider,
    ps::cff::CffFontRef,
    types::{GlyphId, Matrix, Tag},
};

fn directory(bytes: &[u8]) -> Result<FontRef<'_>> {
    if !bytes.starts_with(b"OTTO") {
        return Err("expected a single OpenType CFF1 face (OTTO)".into());
    }
    let f = FontRef::new(bytes).map_err(|e| format!("sfnt directory: {e}"))?;
    let dir = f.table_directory();
    if dir.table_records().len() != usize::from(dir.num_tables()) {
        return Err("truncated sfnt directory".into());
    }
    let mut prev = None;
    for r in dir.table_records() {
        let tag = r.tag();
        if prev.is_some_and(|p| p >= tag) {
            return Err(format!("sfnt duplicate or unsorted tag {tag}"));
        }
        prev = Some(tag);
        if u64::from(r.offset()) + u64::from(r.length()) > bytes.len() as u64 {
            return Err(format!("{tag} range outside file"));
        }
        if [Tag::new(b"fvar"), Tag::new(b"CFF2"), Tag::new(b"glyf")].contains(&tag) {
            return Err(format!("{tag} outside static CFF1 profile"));
        }
    }
    Ok(f)
}

pub fn face(family: &mut Family, id: usize, bytes: &[u8]) -> Result<()> {
    let f = directory(bytes)?;
    let upem = f.head().map_err(|e| format!("head: {e}"))?.units_per_em();
    let count = f.maxp().map_err(|e| format!("maxp: {e}"))?.num_glyphs();
    if upem != 1000 || count == 0 {
        return Err(format!(
            "head/maxp: expected UPEM 1000 and glyphs, got {upem} and {count}"
        ));
    }
    let long = f
        .hhea()
        .map_err(|e| format!("hhea: {e}"))?
        .number_of_h_metrics();
    let metrics = f.hmtx().map_err(|e| format!("hmtx: {e}"))?;
    if long == 0
        || long > count
        || metrics.h_metrics().len() != usize::from(long)
        || metrics.left_side_bearings().len() < usize::from(count - long)
    {
        return Err("hmtx: invalid horizontal metrics count or truncated bearings".into());
    }
    let raw = f.cff().map_err(|e| format!("CFF: {e}"))?;
    if raw.header().major() != 1 || raw.names().count() != 1 || raw.top_dicts().count() != 1 {
        return Err("CFF: expected one CFF1 name and top dictionary".into());
    }
    let cff = CffFontRef::new_cff(raw.offset_data().as_bytes(), 0, Some(i32::from(upem)))
        .map_err(|e| format!("CFF: {e}"))?;
    if cff.num_glyphs() != u32::from(count)
        || cff.is_cid()
        || cff.num_subfonts() != 1
        || cff.var_store().is_some()
    {
        return Err("CFF: expected one static SID subfont matching maxp".into());
    }
    if cff
        .matrix()
        .is_some_and(|m| m.matrix != Matrix::IDENTITY || m.scale != i32::from(upem))
    {
        return Err(
            "CFF: unsupported FontMatrix, expected 0.001 scale and zero translation".into(),
        );
    }
    let sub = cff
        .subfont(0, &[])
        .map_err(|e| format!("CFF subfont: {e}"))?;
    let mut rows = Vec::with_capacity(usize::from(count) * Glyph::SIZE);
    for gid in 0..count {
        let context = |e| format!("CFF glyph {gid}: {e}");
        let mut outline = Outline::default();
        cff.evaluate_charstring(&sub, GlyphId::from(gid), &[], &mut outline)
            .map_err(|e| context(e.to_string()))?;
        let (bbox, path) = family.outlines.insert(outline).map_err(context)?;
        let advance = metrics
            .advance(gid.into())
            .ok_or_else(|| format!("hmtx: missing advance for {gid}"))?;
        let [x_min, y_min, x_max, y_max] = bbox;
        Glyph {
            advance,
            x_min,
            y_min,
            x_max,
            y_max,
            path,
        }
        .write(&mut rows);
    }
    let cmap = f.cmap().map_err(|e| format!("cmap: {e}"))?;
    let mut maps = Maps::read(cmap, count, id == 0).map_err(|e| format!("cmap: {e}"))?;
    if id == 0 {
        family.math = Math::read(&f, count).map_err(|e| format!("MATH: {e}"))?;
        family.math.coverage = std::mem::take(&mut maps.coverage);
    } else if f.table_data(Tag::new(b"MATH")).is_some() {
        return Err("MATH: unexpected table on a text face".into());
    }
    let (unicode, raster) = maps.runs();
    family.add(id, upem, count, &rows, unicode, raster)
}
