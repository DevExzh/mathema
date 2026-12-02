//! Immutable views into the chunked Mathema v2 payload. The generator validates
//! record ranges, GIDs, offsets and contour commands before emitting the data.

use super::{fonts_registry::FontId, glyph_variants::Axis};

mod outline;
pub(crate) use outline::{OutlineBuilder, replay};

mathema_fonts::include_fonts! {
    Math => math("src/render/fonts/LatinModernMath-Regular.otf"),
    RomanRegular => text("src/render/fonts/lmroman10-regular.otf"),
    RomanBold => text("src/render/fonts/lmroman10-bold.otf"),
    RomanItalic => text("src/render/fonts/lmroman10-italic.otf"),
    RomanBoldItalic => text("src/render/fonts/lmroman10-bolditalic.otf"),
    SansRegular => text("src/render/fonts/lmsans10-regular.otf"),
    SansBold => text("src/render/fonts/lmsans10-bold.otf"),
    SansItalic => text("src/render/fonts/lmsans10-oblique.otf"),
    SansBoldItalic => text("src/render/fonts/lmsans10-boldoblique.otf"),
    MonoRegular => text("src/render/fonts/lmmono10-regular.otf"),
    MonoItalic => text("src/render/fonts/lmmono10-italic.otf"),
    MonoBold => text("src/render/fonts/lmmonolt10-bold.otf"),
    MonoBoldItalic => text("src/render/fonts/lmmonolt10-boldoblique.otf"),
}

const CHUNK: usize = 1 << 16;
const fn byte(at: usize) -> u8 {
    MATHEMA_FONT_DATA[at / CHUNK][at % CHUNK]
}

const fn word(at: usize) -> u16 {
    u16::from_le_bytes([byte(at), byte(at + 1)])
}

const fn offset(at: usize) -> usize {
    u32::from_le_bytes([byte(at), byte(at + 1), byte(at + 2), byte(at + 3)]) as usize
}

const _: () = assert!(byte(7) == 2, "expected Mathema v2");

const fn section(index: usize) -> usize {
    offset(8 + 4 * index)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct GlyphId(pub u16);

#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    pub x_min: i16,
    pub y_min: i16,
    pub x_max: i16,
    pub y_max: i16,
}

#[derive(Clone, Copy)]
pub(super) struct GlyphRow {
    pub advance: u16,
    pub bounds: Bounds,
    pub path: u16,
}

#[derive(Clone, Copy)]
struct Records {
    start: usize,
    count: usize,
    stride: usize,
}

impl Records {
    fn section(index: usize, stride: usize) -> Self {
        let start = section(index);
        Self {
            start,
            count: (section(index + 1) - start) / stride,
            stride,
        }
    }

    // Last record whose key is <= the query. Cmap runs also cover the
    // succeeding scalars, while sparse GID tables require an exact match.
    fn predecessor(self, key: usize, read: impl Fn(usize) -> usize) -> Option<usize> {
        let mut low = 0;
        let mut high = self.count;
        while low < high {
            let mid = low + (high - low) / 2;
            if read(self.start + mid * self.stride) <= key {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        Some(self.start + low.checked_sub(1)? * self.stride)
    }

    fn gid(self, gid: GlyphId) -> Option<usize> {
        let at = self.predecessor(usize::from(gid.0), |p| usize::from(word(p)))?;
        (word(at) == gid.0).then_some(at)
    }
}

/// Byte offset of one physical descriptor. Logical Math aliases share it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Face(usize);

pub(crate) const fn face(id: FontId) -> Face {
    let index = match id {
        FontId::MathScript | FontId::MathScriptScript | FontId::MathDisplay => 0,
        id => id.index(),
    };
    Face(section(0) + 24 * index)
}

impl Face {
    pub(crate) const fn units_per_em(self) -> u16 {
        word(self.0)
    }

    pub(super) const fn number_of_glyphs(self) -> u16 {
        word(self.0 + 2)
    }

    fn cmap(self, field: usize, ch: char) -> Option<GlyphId> {
        let records = Records {
            start: section(2) + offset(self.0 + field),
            count: offset(self.0 + field + 4),
            stride: 8,
        };
        let cp = ch as usize;
        let run = records.predecessor(cp, offset)?;
        let delta = cp - offset(run);
        (delta <= usize::from(word(run + 4))).then(|| GlyphId(word(run + 6) + delta as u16))
    }

    pub(crate) fn glyph_index(self, ch: char) -> Option<GlyphId> {
        self.cmap(8, ch)
    }

    #[cfg(feature = "raster")]
    pub(super) fn raster_gid(self, ch: char) -> GlyphId {
        self.cmap(16, ch)
            .or_else(|| self.glyph_index(ch))
            .unwrap_or(GlyphId(0))
    }

    pub(super) fn row(self, gid: GlyphId) -> Option<GlyphRow> {
        if gid.0 >= self.number_of_glyphs() {
            return None;
        }
        let at = section(1) + offset(self.0 + 4) + 12 * usize::from(gid.0);
        Some(GlyphRow {
            advance: word(at),
            bounds: Bounds {
                x_min: word(at + 2) as i16,
                y_min: word(at + 4) as i16,
                x_max: word(at + 6) as i16,
                y_max: word(at + 8) as i16,
            },
            path: word(at + 10),
        })
    }

    pub(crate) fn glyph_bounding_box(self, gid: GlyphId) -> Option<Bounds> {
        self.row(gid)
            .filter(|row| row.path != 0)
            .map(|row| row.bounds)
    }

    pub(crate) fn glyph_hor_advance(self, gid: GlyphId) -> Option<u16> {
        self.row(gid).map(|row| row.advance)
    }
}

pub(super) fn italic(id: FontId, gid: GlyphId) -> Option<i16> {
    if face(id).0 != face(FontId::Math).0 {
        return None;
    }
    Records::section(8, 4)
        .gid(gid)
        .map(|at| word(at + 2) as i16)
}

pub(super) fn accent(id: FontId, gid: GlyphId) -> Option<i16> {
    if face(id).0 != face(FontId::Math).0 {
        return None;
    }
    Records::section(9, 4)
        .gid(gid)
        .map(|at| word(at + 2) as i16)
}

pub(super) fn script_pair(ch: char) -> Option<[GlyphId; 2]> {
    script_gids(face(FontId::Math).glyph_index(ch)?)
}

pub(super) fn script_gids(gid: GlyphId) -> Option<[GlyphId; 2]> {
    let at = Records::section(10, 6).gid(gid)?;
    Some([GlyphId(word(at + 2)), GlyphId(word(at + 4))])
}

pub(super) fn covered(cp: u32) -> bool {
    byte(section(15) + cp as usize / 8) & (1 << (cp % 8)) != 0
}

pub(super) const fn math_word(index: usize) -> u16 {
    word(section(7) + 2 * index)
}

pub(super) struct Construction(usize);

impl Construction {
    pub(super) fn get(ch: char, axis: Axis) -> Option<Self> {
        Self::by_gid(face(FontId::Math).glyph_index(ch)?, axis)
    }

    pub(super) fn by_gid(gid: GlyphId, axis: Axis) -> Option<Self> {
        let section = match axis {
            Axis::Vertical => 11,
            Axis::Horizontal => 12,
        };
        Records::section(section, 14).gid(gid).map(Self)
    }

    pub(super) fn variants(
        &self,
    ) -> impl DoubleEndedIterator<Item = (GlyphId, u16)> + Clone + use<> {
        self.records(2, 13, 4)
            .map(|p| (GlyphId(word(p)), word(p + 2)))
    }

    pub(super) fn has_parts(&self) -> bool {
        word(self.0 + 8) != 0
    }

    pub(super) fn parts(&self) -> impl Iterator<Item = Part> + use<> {
        self.records(6, 14, 10).map(|p| Part {
            gid: GlyphId(word(p)),
            start: word(p + 2),
            end: word(p + 4),
            advance: word(p + 6),
            extender: word(p + 8) & 1 != 0,
        })
    }

    fn records(
        &self,
        field: usize,
        table: usize,
        stride: usize,
    ) -> impl DoubleEndedIterator<Item = usize> + Clone + use<> {
        let first = usize::from(word(self.0 + field));
        let count = usize::from(word(self.0 + field + 2));
        let start = section(table) + first * stride;
        (0..count).map(move |i| start + i * stride)
    }
}

pub(super) struct Part {
    pub gid: GlyphId,
    pub start: u16,
    pub end: u16,
    pub advance: u16,
    pub extender: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmap_preserves_mapped_zero_and_empty_outlines() {
        let roman = face(FontId::RomanRegular);
        assert_eq!(roman.glyph_index('\u{ffff}'), Some(GlyphId(0)));
        assert_eq!(roman.glyph_index('漢'), None);
        let space = roman.row(roman.glyph_index(' ').unwrap()).unwrap();
        assert!(space.advance > 0);
        assert_eq!(space.path, 0);
        assert!(roman.row(GlyphId(roman.number_of_glyphs())).is_none());
    }
}
