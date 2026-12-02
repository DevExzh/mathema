//! Small, compile-time indexes for frequently repeated layout lookups.
use super::{Face, FontId, GlyphId, face, records, sections};
use std::ops::Range;

const FACE_COUNT: usize = (sections::FACES.end - sections::FACES.start) / records::FaceDesc::SIZE;
const MATH_GLYPHS: usize = face(FontId::Math).number_of_glyphs() as usize;
pub(super) const MATH_ALPHANUMERICS: Range<usize> = 0x1d400..0x1d800;

// All valid GIDs are strictly below maxp.numGlyphs (itself a u16).
// Preserve an explicit mapping to glyph zero separately from an absent mapping.
const fn cmap_window<const N: usize>(face: Face, start: usize) -> [u16; N] {
    let desc = face.descriptor();
    let mut at = sections::CMAPS.start + desc.unicode() as usize;
    let end = at + desc.unicode_count() as usize * records::CmapRun::SIZE;
    let mut window = [u16::MAX; N];
    while at < end {
        let run = records::CmapRun(at);
        let first = run.first() as usize;
        if first >= start + N {
            break;
        }
        let mut cp = if first < start { start } else { first };
        while cp < start + N && cp <= first + run.len_minus_one() as usize {
            window[cp - start] = run.gid() + (cp - first) as u16;
            cp += 1;
        }
        at += records::CmapRun::SIZE;
    }
    window
}

pub(super) static ASCII: [[u16; 128]; FACE_COUNT] = {
    let mut maps = [[0; 128]; FACE_COUNT];
    let mut i = 0;
    while i < FACE_COUNT {
        maps[i] = cmap_window(Face(i), 0);
        i += 1;
    }
    maps
};
pub(super) static ALPHANUMERIC: [u16; MATH_ALPHANUMERICS.end - MATH_ALPHANUMERICS.start] =
    cmap_window(face(FontId::Math), MATH_ALPHANUMERICS.start);

pub(super) struct GidIndex([u16; MATH_GLYPHS]);

impl GidIndex {
    // A nonzero entry is one plus the sparse row index. Each sorted table
    // has at most one row for each original GID.
    const fn build(range: Range<usize>, stride: usize) -> Self {
        let mut rows = [0; MATH_GLYPHS];
        let mut at = range.start;
        let mut n = 0;
        while at < range.end {
            n += 1;
            let gid = u16::from_le_bytes(records::bytes(at));
            rows[gid as usize] = n;
            at += stride;
        }
        Self(rows)
    }

    #[inline]
    pub(super) fn row(&self, gid: GlyphId) -> Option<usize> {
        usize::from(*self.0.get(usize::from(gid.0))?).checked_sub(1)
    }
}

pub(super) static ITALICS: GidIndex = GidIndex::build(sections::ITALICS, records::MathValue::SIZE);
pub(super) static ACCENTS: GidIndex = GidIndex::build(sections::ACCENTS, records::MathValue::SIZE);
pub(super) static SCRIPTS: GidIndex = GidIndex::build(sections::SCRIPTS, records::Script::SIZE);
