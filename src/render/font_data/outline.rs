//! Replay the contour order and all original control points in y-up font units.
use super::{Bounds, Face, GlyphId, byte, offset, sections};
use std::ops::Range;

pub(crate) trait OutlineBuilder {
    fn move_to(&mut self, x: f32, y: f32);
    fn line_to(&mut self, x: f32, y: f32);
    // The shared sinks accept quadratics. The pinned CFF1 sources emit cubics.
    #[allow(dead_code)]
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32);
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32);
    fn close(&mut self);
}

struct Stream(Range<usize>);

impl Stream {
    fn indexed(index: usize, offsets: usize, data: usize) -> Self {
        let at = offsets + 4 * index;
        Self(data + offset(at)..data + offset(at + 4))
    }

    fn unsigned(&mut self) -> u32 {
        let mut value = 0;
        let mut shift = 0;
        loop {
            let b = byte(self.0.next().expect("validated contour operand"));
            value |= u32::from(b & 0x7f) << shift;
            if b < 0x80 {
                return value;
            }
            shift += 7;
        }
    }

    fn signed(&mut self) -> i32 {
        let n = self.unsigned();
        (n >> 1) as i32 ^ -((n & 1) as i32)
    }
}

/// A nonzero path ID names a list of translated contours shared by all faces.
pub(crate) fn replay(path: u16, sink: &mut impl OutlineBuilder) {
    let mut refs = Stream::indexed(
        usize::from(path) - 1,
        sections::PATHS.start,
        sections::REFS.start,
    );
    while !refs.0.is_empty() {
        let id = refs.unsigned() as usize;
        let (mut x, mut y) = (refs.signed(), refs.signed());
        sink.move_to(x as f32, y as f32);
        let mut body = Stream::indexed(id, sections::CONTOURS.start, sections::COMMANDS.start);
        while let Some(op) = body.0.next() {
            let mut point = || {
                x += body.signed();
                y += body.signed();
                (x as f32, y as f32)
            };
            let (a, b) = point();
            match byte(op) {
                b'L' => sink.line_to(a, b),
                b'C' => {
                    let (c, d) = point();
                    let (e, f) = point();
                    sink.curve_to(a, b, c, d, e, f);
                },
                _ => unreachable!("validated CFF1 contour verb"),
            }
        }
        sink.close();
    }
}

impl Face {
    pub(crate) fn outline_glyph(
        self,
        gid: GlyphId,
        sink: &mut impl OutlineBuilder,
    ) -> Option<Bounds> {
        let row = self.row(gid).filter(|row| row.path != 0)?;
        replay(row.path, sink);
        Some(row.bounds)
    }
}
