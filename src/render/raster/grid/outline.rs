//! The original character rasterizer flattened at a nominal 40 ppem before
//! scaling a glyph to its requested size. Preserve that polygon and its ink
//! bounds for character masks. Explicit vector glyphs use the original curves.
use crate::render::font_data::{Face, GlyphId, OutlineBuilder};
use tiny_skia::{Path, PathBuilder, Point};

pub(super) fn glyph_path(face: Face, gid: GlyphId) -> Option<Path> {
    let mut builder = Polygon {
        path: PathBuilder::new(),
        // Twice the permitted midpoint/chord triangle area, in design units.
        max_area: 6.0 * (f32::from(face.units_per_em()) / 40.0),
    };
    face.outline_glyph(gid, &mut builder)?;
    builder.path.finish()
}

struct Polygon {
    path: PathBuilder,
    max_area: f32,
}

impl Polygon {
    fn flatten(&mut self, a: Point, b: Point, t0: f32, t1: f32, point: &impl Fn(f32) -> Point) {
        let t = (t0 + t1) * 0.5;
        let mid = point(t);
        if (mid - a).cross(b - a).abs() > self.max_area {
            self.flatten(a, mid, t0, t, point);
            self.flatten(mid, b, t, t1, point);
        } else {
            self.path.line_to(b.x, b.y);
        }
    }
}

impl OutlineBuilder for Polygon {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let a = self.path.last_point().expect("validated contour start");
        self.flatten(a, Point::from_xy(x, y), 0.0, 1.0, &|t| {
            let u = 1.0 - t;
            let (wa, wb, wc) = (u * u, 2.0 * u * t, t * t);
            Point::from_xy(wa * a.x + wb * x1 + wc * x, wa * a.y + wb * y1 + wc * y)
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let a = self.path.last_point().expect("validated contour start");
        self.flatten(a, Point::from_xy(x, y), 0.0, 1.0, &|t| {
            let u = 1.0 - t;
            let (wa, wb, wc, wd) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            Point::from_xy(
                wa * a.x + wb * x1 + wc * x2 + wd * x,
                wa * a.y + wb * y1 + wc * y2 + wd * y,
            )
        });
    }

    fn close(&mut self) {
        self.path.close();
    }
}
