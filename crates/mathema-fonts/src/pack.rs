//! Mathema format v2. The directory contains absolute LE u32 offsets, including
//! the end sentinel. All offsets inside a section are relative to that section.
use crate::{
    Result,
    math::Math,
    offset,
    outline::Pool,
    records::{CmapRun, FaceDesc},
};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Family {
    faces: [[u8; FaceDesc::SIZE]; 13],
    glyphs: Vec<u8>,
    cmaps: Vec<u8>,
    cmap_ids: BTreeMap<Vec<u8>, u32>,
    pub outlines: Pool,
    pub math: Math,
}

impl Family {
    // Repeated character maps (notably the twelve text faces) share records.
    fn cmap(&mut self, runs: Vec<u8>) -> Result<[u32; 2]> {
        let count = offset(runs.len() / CmapRun::SIZE)?;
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
        FaceDesc {
            upem,
            glyph_count: count,
            glyphs: start,
            unicode: u,
            unicode_count: nu,
            raster: r,
            raster_count: nr,
        }
        .write(&mut desc);
        self.faces[id].copy_from_slice(&desc);
        self.glyphs.extend_from_slice(rows);
        Ok(())
    }

    pub fn finish(self) -> Result<(Vec<u8>, TokenStream)> {
        let [paths, refs, contours, commands] = self.outlines.finish()?;
        let mut sections = vec![
            ("faces", self.faces.concat()),
            ("glyphs", self.glyphs),
            ("cmaps", self.cmaps),
            ("paths", paths),
            ("refs", refs),
            ("contours", contours),
            ("commands", commands),
        ];
        let math_values: TokenStream = self
            .math
            .constants
            .iter()
            .map(|(name, value)| {
                let name = format_ident!("{}", name.to_ascii_uppercase());
                quote! { pub const #name: u16 = #value; }
            })
            .collect();
        sections.extend(self.math.sections());
        let mut data = b"Mathema\x02".to_vec();
        let mut end = offset(data.len() + (sections.len() + 1) * 4)?;
        data.extend(end.to_le_bytes());
        let mut ranges = TokenStream::new();
        for (name, section) in &sections {
            let start = end as usize;
            end = end
                .checked_add(offset(section.len())?)
                .ok_or("Mathema data exceeds u32")?;
            data.extend(end.to_le_bytes());
            let stop = end as usize;
            let name = format_ident!("{}", name.to_ascii_uppercase());
            ranges.extend(quote! { pub const #name: ::core::ops::Range<usize> = #start..#stop; });
        }
        for (_, section) in sections {
            data.extend(section);
        }
        let layout = quote! {
            #[allow(dead_code)]
            mod sections { #ranges }
            #[allow(dead_code)]
            pub(crate) mod math_values { #math_values }
        };
        Ok((data, layout))
    }
}
