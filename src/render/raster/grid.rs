//! Character coverage on the original integer grid. Fractional placement,
//! reflection, baseline shear and paint are applied by the common bitmap blit.
use super::{FontId, GlyphBlit, GlyphPathBuilder, Placement, fonts_registry};
use crate::render::font_data::{Face, GlyphId, face};
use tiny_skia::{FillRule, Mask, Rect, Transform};

fn glyph_id(font: FontId, ch: char) -> GlyphId {
    match font {
        FontId::MathScript | FontId::MathScriptScript => {
            fonts_registry::glyph_index(font, ch).unwrap_or(GlyphId(0))
        },
        _ => face(font).raster_gid(ch),
    }
}

pub(super) fn rasterize(font: FontId, ch: char, px: f32) -> (Placement, Vec<u8>) {
    rasterize_indexed(face(font), glyph_id(font, ch), px)
}

// Larger glyphs keep only their placement in the cache. Their source window
// depends on the current canvas, so materialize it immediately before blitting.
const MAX_FULL_MASK_PIXELS: usize = 1024 * 1024;

pub(in crate::render) fn rasterize_indexed(
    face: Face,
    gid: GlyphId,
    px: f32,
) -> (Placement, Vec<u8>) {
    let Some(bounds) = face.glyph_bounding_box(gid) else {
        return Default::default();
    };
    let scale = px / f32::from(face.units_per_em());
    let left = (f32::from(bounds.x_min) * scale).floor() as i32;
    let bottom = (f32::from(bounds.y_min) * scale).floor() as i32;
    let right = (f32::from(bounds.x_max) * scale).ceil() as i32;
    let top = (f32::from(bounds.y_max) * scale).ceil() as i32;
    let (Some(w), Some(h)) = (right.checked_sub(left), top.checked_sub(bottom)) else {
        return Default::default();
    };
    let placement = Placement {
        xmin: left,
        ymin: bottom,
        width: w as usize,
        height: h as usize,
    };
    let bitmap = if w > 0
        && h > 0
        && placement.width.saturating_mul(placement.height) <= MAX_FULL_MASK_PIXELS
    {
        coverage(face, gid, scale, left, top, w as u32, h as u32)
    } else {
        Vec::new()
    };
    (placement, bitmap)
}

fn coverage(face: Face, gid: GlyphId, scale: f32, left: i32, top: i32, w: u32, h: u32) -> Vec<u8> {
    let mut builder = GlyphPathBuilder::new();
    face.outline_glyph(gid, &mut builder);
    let Some(path) = builder.finish() else {
        return Vec::new();
    };
    let mut mask = Mask::new(w, h).expect("nonempty bounded glyph window");
    let transform = Transform::from_row(scale, 0.0, 0.0, -scale, -(left as f32), top as f32);
    mask.fill_path(&path, FillRule::Winding, true, transform);
    mask.take()
}

pub(super) fn draw_clipped(
    blit: &mut GlyphBlit<'_>,
    font: FontId,
    ch: char,
    px: f32,
    p: Placement,
) {
    let Some(inverse) = blit.transform.invert() else {
        return;
    };
    let canvas = Rect::from_xywh(
        0.0,
        0.0,
        blit.pixmap.width() as f32,
        blit.pixmap.height() as f32,
    )
    .unwrap();
    let Some(window) = canvas.transform(inverse) else {
        return;
    };
    // Round outwards, with a one-pixel guard for the destination sampler.
    let axis = |min: f32, max: f32, size: usize| {
        let end = size as i32;
        (
            (min.floor() as i32).saturating_sub(1).clamp(0, end),
            (max.ceil() as i32).saturating_add(1).clamp(0, end),
        )
    };
    let (x0, x1) = axis(window.left(), window.right(), p.width);
    let (y0, y1) = axis(window.top(), window.bottom(), p.height);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let source_x = if blit.mirrored {
        p.width as i32 - x1
    } else {
        x0
    };
    let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
    // This window spans at most the fitted canvas plus its baseline shear.
    let face = face(font);
    let scale = px / f32::from(face.units_per_em());
    let bitmap = coverage(
        face,
        glyph_id(font, ch),
        scale,
        p.xmin + source_x,
        p.ymin + p.height as i32 - y0,
        w,
        h,
    );
    blit.draw(&bitmap, w, h, x0, y0);
}
