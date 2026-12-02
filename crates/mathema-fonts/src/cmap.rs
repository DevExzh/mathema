use crate::{Result, checked_gid, records::CmapRun};
use read_fonts::{
    FontRead,
    tables::cmap::{Cmap, CmapSubtable, PlatformId},
};
use std::collections::BTreeMap;

type Map = BTreeMap<u32, u16>;

#[derive(Default)]
pub struct Maps {
    unicode: Map,
    raster: Map,
    pub coverage: Vec<u8>,
}

impl Maps {
    pub fn read(cmap: Cmap<'_>, count: u16, math: bool) -> Result<Self> {
        let mut result = Self {
            coverage: if math { vec![0; 16384] } else { Vec::new() },
            ..Default::default()
        };
        if cmap.encoding_records().is_empty()
            || cmap.encoding_records().len() != usize::from(cmap.num_tables())
        {
            return Err("empty or truncated encoding directory".into());
        }
        for (i, record) in cmap.encoding_records().iter().enumerate() {
            let sub = record
                .subtable(cmap.offset_data())
                .map_err(|e| format!("record {i}: {e}"))?;
            let (len, full) = match &sub {
                CmapSubtable::Format4(v) => (u32::from(v.length()), false),
                CmapSubtable::Format6(v) => (u32::from(v.length()), false),
                CmapSubtable::Format12(v) => (v.length(), true),
                _ => return Err(format!("record {i}: unsupported format {}", sub.format())),
            };
            let start = record.subtable_offset().to_u32();
            let end = start.checked_add(len).ok_or("subtable length overflow")?;
            let raw = cmap
                .offset_data()
                .as_bytes()
                .get(start as usize..end as usize)
                .ok_or("subtable outside cmap")?;
            // Restrict reads to the declared subtable, including format 4's indirect glyph array.
            let sub = CmapSubtable::read(raw.into()).map_err(|e| format!("record {i}: {e}"))?;
            let unicode = record.platform_id() == PlatformId::Unicode
                || (record.platform_id() == PlatformId::Windows
                    && (record.encoding_id() == 1 || (record.encoding_id() == 10 && full)));
            walk(&sub, |cp, enumerated| {
                if let Some(g) = sub.map_codepoint(cp) {
                    let gid = checked_gid(g.to_u32(), count)?;
                    if char::from_u32(cp).is_some() {
                        if unicode {
                            result.unicode.entry(cp).or_insert(gid);
                        }
                        if gid != 0 && enumerated {
                            result.raster.insert(cp, gid);
                            if unicode && let Some(b) = result.coverage.get_mut(cp as usize / 8) {
                                *b |= 1 << (cp % 8);
                            }
                        }
                    }
                }
                Ok(())
            })
            .map_err(|e| format!("record {i}: {e}"))?;
        }
        if result.unicode.is_empty() {
            return Err("no Unicode mappings".into());
        }
        Ok(result)
    }

    pub fn runs(self) -> (Vec<u8>, Vec<u8>) {
        let mut overrides = self.raster;
        for (&cp, &gid) in &self.unicode {
            if overrides.get(&cp).copied().unwrap_or(0) == gid {
                overrides.remove(&cp);
            } else {
                overrides.entry(cp).or_insert(0);
            }
        }
        (runs(self.unicode), runs(overrides))
    }
}

fn walk(sub: &CmapSubtable<'_>, mut add: impl FnMut(u32, bool) -> Result<()>) -> Result<()> {
    match sub {
        CmapSubtable::Format4(v) => {
            let n = v.start_code().len();
            if n == 0
                || n * 2 != usize::from(v.seg_count_x2())
                || v.end_code().len() != n
                || v.id_range_offsets().len() != n
                || v.id_delta().len() != n
                || usize::from(v.length()) != 16 + 8 * n + 2 * v.glyph_id_array().len()
            {
                return Err("invalid format 4 arrays".into());
            }
            let mut previous = None;
            for i in 0..n {
                let (start, end) = (v.start_code()[i].get(), v.end_code()[i].get());
                if start > end || previous.is_some_and(|p| p >= start) {
                    return Err(format!("invalid segment {i} range"));
                }
                previous = Some(end);
                let off = usize::from(v.id_range_offsets()[i].get());
                if off != 0 {
                    let first = (off / 2)
                        .checked_sub(n - i)
                        .ok_or("glyph offset precedes glyph array")?;
                    if off % 2 != 0 || first + usize::from(end - start) >= v.glyph_id_array().len()
                    {
                        return Err(format!("segment {i} glyph offset outside array"));
                    }
                }
                // The legacy direct lookup includes U+FFFF. Its codepoints visitor omits the sentinel.
                let enumerated = start != u16::MAX;
                for cp in u32::from(start)..=u32::from(end) {
                    add(cp, enumerated)?;
                }
            }
            if previous != Some(u16::MAX) {
                return Err("missing format 4 sentinel".into());
            }
        },
        CmapSubtable::Format6(v) => {
            let first = u32::from(v.first_code());
            let count = u32::from(v.entry_count());
            if v.glyph_id_array().len() != count as usize
                || first + count > 65536
                || u32::from(v.length()) != 10 + count * 2
            {
                return Err("invalid format 6 glyph range".into());
            }
            for cp in first..first + count {
                add(cp, true)?;
            }
        },
        CmapSubtable::Format12(v) => {
            let mut previous = None;
            if v.groups().len() != v.num_groups() as usize
                || u64::from(v.length()) != 16 + 12 * u64::from(v.num_groups())
            {
                return Err("invalid format 12 group count".into());
            }
            for (i, g) in v.groups().iter().enumerate() {
                let (lo, hi) = (g.start_char_code(), g.end_char_code());
                if lo > hi
                    || hi > 0x10ffff
                    || previous.is_some_and(|p| p >= lo)
                    || g.start_glyph_id().checked_add(hi - lo).is_none()
                {
                    return Err(format!("invalid group {i} range"));
                }
                previous = Some(hi);
                for cp in lo..=hi {
                    add(cp, true)?;
                }
            }
        },
        _ => return Err("unsupported subtable".into()),
    }
    Ok(())
}

fn runs(map: Map) -> Vec<u8> {
    let mut packed = Vec::new();
    let mut entries = map.into_iter().peekable();
    while let Some((first, gid)) = entries.next() {
        let mut len = 0u16;
        while let Some(&(cp, g)) = entries.peek() {
            let next = u32::from(len) + 1;
            if next > u32::from(u16::MAX)
                || cp != first + next
                || u32::from(g) != u32::from(gid) + next
            {
                break;
            }
            len += 1;
            entries.next();
        }
        CmapRun {
            first,
            len_minus_one: len,
            gid,
        }
        .write(&mut packed);
    }
    packed
}
