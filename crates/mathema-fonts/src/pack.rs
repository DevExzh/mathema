//! Mathema format v1. The directory contains absolute LE u32 offsets, including
//! the end sentinel. All offsets inside a section are relative to that section.
use crate::{Result, math::Math, offset, outline::Pool};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Family {
    faces: [[u8; 24]; 13],
    glyphs: Vec<u8>,
    cmaps: Vec<u8>,
    cmap_ids: BTreeMap<Vec<u8>, u32>,
    pub outlines: Pool,
    pub math: Math,
}

pub fn words(out: &mut Vec<u8>, values: &[u16]) {
    out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}

impl Family {
    // Repeated character maps (notably the twelve text faces) share records.
    fn cmap(&mut self, runs: Vec<u8>) -> Result<[u32; 2]> {
        let count = offset(runs.len() / 8)?;
        if let Some(&pos) = self.cmap_ids.get(&runs) {
            return Ok([pos, count]);
        }
        let pos = offset(self.cmaps.len())?;
        self.cmaps.extend_from_slice(&runs);
        self.cmap_ids.insert(runs, pos);
        Ok([pos, count])
    }

    pub fn add(
        &mut self,
        id: usize,
        upem: u16,
        count: u16,
        rows: &[u8],
        unicode: Vec<u8>,
        raster: Vec<u8>,
    ) -> Result<()> {
        let start = offset(self.glyphs.len())?;
        let [u, nu] = self.cmap(unicode)?;
        let [r, nr] = self.cmap(raster)?;
        let mut desc = Vec::new();
        words(&mut desc, &[upem, count]);
        desc.extend([start, u, nu, r, nr].into_iter().flat_map(u32::to_le_bytes));
        self.faces[id].copy_from_slice(&desc);
        self.glyphs.extend_from_slice(rows);
        Ok(())
    }

    pub fn finish(self) -> Result<Vec<u8>> {
        let [paths, refs, contours, commands] = self.outlines.finish()?;
        let mut sections = vec![
            self.faces.concat(),
            self.glyphs,
            self.cmaps,
            paths,
            refs,
            contours,
            commands,
        ];
        sections.extend(self.math.sections());
        let mut data = b"Mathema\x01".to_vec();
        let mut end = offset(data.len() + (sections.len() + 1) * 4)?;
        data.extend(end.to_le_bytes());
        for section in &sections {
            end = end
                .checked_add(offset(section.len())?)
                .ok_or("Mathema data exceeds u32")?;
            data.extend(end.to_le_bytes());
        }
        for section in sections {
            data.extend(section);
        }
        Ok(data)
    }
}
