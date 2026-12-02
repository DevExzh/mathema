//! Immutable views into the contiguous Mathema v2 payload. The generator validates
//! record ranges, GIDs, offsets and contour commands before emitting the data.

use super::{fonts_registry::FontId, glyph_variants::Axis};
use std::ops::Range;

mod index;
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

#[inline]
const fn byte(at: usize) -> u8 {
    MATHEMA_FONT_DATA[at]
}

#[inline]
const fn offset(at: usize) -> usize {
    u32::from_le_bytes(records::bytes(at)) as usize
}

const _: () = assert!(byte(7) == 2, "expected Mathema v2");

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

/// Search records with a leading GID. Sparse tables distinguish an absent
/// value from a stored zero. Section ranges and strides come from the encoder.
#[inline]
fn by_gid<const N: usize>(range: Range<usize>, gid: GlyphId) -> Option<usize> {
    let start = range.start;
    let rows = MATHEMA_FONT_DATA[range].as_chunks::<N>().0;
    let index = rows
        .binary_search_by_key(&gid.0, |r| u16::from_le_bytes([r[0], r[1]]))
        .ok()?;
    Some(start + N * index)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Face(usize);

#[inline]
pub(crate) const fn face(id: FontId) -> Face {
    Face(id.physical().index())
}

impl Face {
    #[inline]
    const fn descriptor(self) -> records::FaceDesc {
        records::FaceDesc(sections::FACES.start + records::FaceDesc::SIZE * self.0)
    }

    #[inline]
    pub(crate) const fn units_per_em(self) -> u16 {
        self.descriptor().upem()
    }
    #[inline]
    pub(super) const fn number_of_glyphs(self) -> u16 {
        self.descriptor().glyph_count()
    }

    #[inline]
    fn cmap(start: u32, count: u32, ch: char) -> Option<GlyphId> {
        let start = sections::CMAPS.start + start as usize;
        let stride = records::CmapRun::SIZE;
        let rows = &MATHEMA_FONT_DATA[start..start + count as usize * stride];
        let cp = ch as u32;
        let index = rows
            .as_chunks::<{ records::CmapRun::SIZE }>()
            .0
            .partition_point(|r| u32::from_le_bytes(*r.first_chunk().unwrap()) <= cp)
            .checked_sub(1)?;
        let run = records::CmapRun(start + index * stride);
        let delta = cp - run.first();
        (delta <= u32::from(run.len_minus_one())).then(|| GlyphId(run.gid() + delta as u16))
    }

    #[inline]
    pub(crate) fn glyph_index(self, ch: char) -> Option<GlyphId> {
        let cp = ch as usize;
        let gid = if ch.is_ascii() {
            index::ASCII[self.0][cp]
        } else if self.0 == FontId::Math.index() && index::MATH_ALPHANUMERICS.contains(&cp) {
            index::ALPHANUMERIC[cp - index::MATH_ALPHANUMERICS.start]
        } else {
            return Self::cmap(
                self.descriptor().unicode(),
                self.descriptor().unicode_count(),
                ch,
            );
        };
        (gid != u16::MAX).then_some(GlyphId(gid))
    }

    #[cfg(feature = "raster")]
    pub(super) fn raster_gid(self, ch: char) -> GlyphId {
        Self::cmap(
            self.descriptor().raster(),
            self.descriptor().raster_count(),
            ch,
        )
        .or_else(|| self.glyph_index(ch))
        .unwrap_or(GlyphId(0))
    }

    #[inline]
    pub(super) fn row(self, gid: GlyphId) -> Option<GlyphRow> {
        if gid.0 >= self.number_of_glyphs() {
            return None;
        }
        let record = records::Glyph(
            sections::GLYPHS.start
                + self.descriptor().glyphs() as usize
                + records::Glyph::SIZE * usize::from(gid.0),
        );
        Some(GlyphRow {
            advance: record.advance(),
            bounds: Bounds {
                x_min: record.x_min(),
                y_min: record.y_min(),
                x_max: record.x_max(),
                y_max: record.y_max(),
            },
            path: record.path(),
        })
    }

    #[inline]
    pub(crate) fn glyph_bounding_box(self, gid: GlyphId) -> Option<Bounds> {
        self.row(gid)
            .filter(|row| row.path != 0)
            .map(|row| row.bounds)
    }
    #[cfg(test)]
    #[inline]
    pub(crate) fn glyph_hor_advance(self, gid: GlyphId) -> Option<u16> {
        self.row(gid).map(|row| row.advance)
    }
}

#[inline]
fn math_value(
    id: FontId,
    gid: GlyphId,
    index: &index::GidIndex,
    range: Range<usize>,
) -> Option<i16> {
    if !id.physical().is_math() {
        return None;
    }
    let n = index.row(gid)?;
    Some(records::MathValue(range.start + n * records::MathValue::SIZE).value())
}

#[inline]
pub(super) fn italic(id: FontId, gid: GlyphId) -> Option<i16> {
    math_value(id, gid, &index::ITALICS, sections::ITALICS)
}

#[inline]
pub(super) fn accent(id: FontId, gid: GlyphId) -> Option<i16> {
    math_value(id, gid, &index::ACCENTS, sections::ACCENTS)
}

#[inline]
pub(super) fn script_pair(ch: char) -> Option<[GlyphId; 2]> {
    script_gids(face(FontId::Math).glyph_index(ch)?)
}

#[inline]
pub(super) fn script_gids(gid: GlyphId) -> Option<[GlyphId; 2]> {
    let rec =
        records::Script(sections::SCRIPTS.start + index::SCRIPTS.row(gid)? * records::Script::SIZE);
    Some([GlyphId(rec.script()), GlyphId(rec.scriptscript())])
}

pub(super) fn covered(cp: u32) -> bool {
    byte(sections::COVERAGE.start + cp as usize / 8) & (1 << (cp % 8)) != 0
}

pub(super) struct Construction(records::Construction);

impl Construction {
    pub(super) fn get(ch: char, axis: Axis) -> Option<Self> {
        Self::by_gid(face(FontId::Math).glyph_index(ch)?, axis)
    }

    pub(super) fn by_gid(gid: GlyphId, axis: Axis) -> Option<Self> {
        let range = match axis {
            Axis::Vertical => sections::VERTICAL,
            Axis::Horizontal => sections::HORIZONTAL,
        };
        let at = by_gid::<{ records::Construction::SIZE }>(range, gid)?;
        Some(Self(records::Construction(at)))
    }

    pub(super) fn variants(
        &self,
    ) -> impl DoubleEndedIterator<Item = (GlyphId, u16)> + Clone + use<> {
        let first = usize::from(self.0.variants());
        (first..first + usize::from(self.0.variant_count())).map(|i| {
            let v = records::Variant(sections::VARIANTS.start + i * records::Variant::SIZE);
            (GlyphId(v.gid()), v.advance())
        })
    }

    pub(super) fn has_parts(&self) -> bool {
        self.0.part_count() != 0
    }

    pub(super) fn parts(&self) -> impl Iterator<Item = Part> + use<> {
        let first = usize::from(self.0.parts());
        (first..first + usize::from(self.0.part_count())).map(|i| {
            let p = records::Part(sections::PARTS.start + i * records::Part::SIZE);
            Part {
                gid: GlyphId(p.gid()),
                start: p.start(),
                end: p.end(),
                advance: p.advance(),
                extender: p.flags() & 1 != 0,
            }
        })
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
