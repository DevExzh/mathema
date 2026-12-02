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
const TILE: usize = 512;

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
        glyph_path(face, gid).map_or_else(Vec::new, |path| {
            coverage(&path, scale, left, top, w as u32, h as u32)
        })
    } else {
        Vec::new()
    };
    (placement, bitmap)
}

fn glyph_path(face: Face, gid: GlyphId) -> Option<tiny_skia::Path> {
    let mut builder = GlyphPathBuilder::new();
    face.outline_glyph(gid, &mut builder)?;
    builder.finish()
}

fn coverage(path: &tiny_skia::Path, scale: f32, left: i32, top: i32, w: u32, h: u32) -> Vec<u8> {
    // Mask and the subsequent premultiplied blit must both fit on wasm32.
    if (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4))
        .is_none()
    {
        return Vec::new();
    }
    let mut mask = Mask::new(w, h).expect("nonempty bounded glyph window");
    let transform = Transform::from_row(scale, 0.0, 0.0, -scale, -(left as f32), top as f32);
    mask.fill_path(path, FillRule::Winding, true, transform);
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
    let (sx0, sx1) = if blit.mirrored {
        (p.width - x1 as usize, p.width - x0 as usize)
    } else {
        (x0 as usize, x1 as usize)
    };
    let face = face(font);
    let Some(path) = glyph_path(face, glyph_id(font, ch)) else {
        return;
    };
    let scale = px / f32::from(face.units_per_em());
    // tiny-skia clips curves against the mask edges. Anchor tiles to the full
    // glyph so each source pixel has identical coverage through every viewport.
    for y in ((y0 as usize / TILE) * TILE..y1 as usize).step_by(TILE) {
        let h = TILE.min(p.height - y);
        for x in ((sx0 / TILE) * TILE..sx1).step_by(TILE) {
            let w = TILE.min(p.width - x);
            let alpha = coverage(
                &path,
                scale,
                p.xmin + x as i32,
                p.ymin + (p.height - y) as i32,
                w as u32,
                h as u32,
            );
            let dx = if blit.mirrored { p.width - x - w } else { x };
            blit.draw(&alpha, w as u32, h as u32, dx as i32, y as i32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::{Color, Pixmap};

    #[test]
    fn raster_overrides_and_indexed_scripts_choose_the_original_gids() {
        assert_eq!(glyph_id(FontId::Math, '\u{80}'), GlyphId(256));
        assert_eq!(glyph_id(FontId::RomanRegular, '\u{80}'), GlyphId(159));
        let [script, scriptscript] = crate::render::font_data::script_pair('x').unwrap();
        assert_eq!(glyph_id(FontId::MathScript, 'x'), script);
        assert_eq!(glyph_id(FontId::MathScriptScript, 'x'), scriptscript);
        assert_eq!(glyph_id(FontId::MathScript, '+'), GlyphId(0));
        assert_eq!(glyph_id(FontId::Math, '漢'), GlyphId(0));
        assert_eq!(glyph_id(FontId::RomanRegular, '\u{ffff}'), GlyphId(0));
    }

    #[test]
    fn oversized_mask_uses_the_visible_integer_grid() {
        let font = FontId::RomanItalic;
        let ch = 'A';
        let px = 2400.5;
        let (p, cached) = rasterize(font, ch, px);
        assert!(p.width * p.height > MAX_FULL_MASK_PIXELS);
        assert!(cached.is_empty());
        // Build the full integer coverage grid independently of clipping,
        // reflection, sample phase and foreground color.
        let mut atlas = Pixmap::new(p.width as u32, p.height as u32).unwrap();
        let mut buf = Vec::new();
        draw_clipped(
            &mut GlyphBlit {
                pixmap: &mut atlas,
                buf: &mut buf,
                fg: Color::BLACK,
                mirrored: false,
                transform: Transform::identity(),
            },
            font,
            ch,
            px,
            p,
        );
        let full: Vec<_> = atlas.pixels().iter().map(|pixel| pixel.alpha()).collect();
        let y = p.height / 2;
        let edge = full[y * p.width..(y + 1) * p.width]
            .iter()
            .position(|&a| a > 0)
            .unwrap();
        for mirrored in [false, true] {
            let x = if mirrored { p.width - 1 - edge } else { edge };
            let transform = Transform::from_row(
                1.0,
                0.0,
                -0.21,
                1.0,
                47.375 - x as f32 + 0.21 * y as f32,
                41.625 - y as f32,
            );
            let render = |clipped| {
                let mut pixmap = Pixmap::new(96, 80).unwrap();
                let mut buf = Vec::new();
                let mut blit = GlyphBlit {
                    pixmap: &mut pixmap,
                    buf: &mut buf,
                    fg: Color::from_rgba8(35, 87, 160, 179),
                    mirrored,
                    transform,
                };
                if clipped {
                    draw_clipped(&mut blit, font, ch, px, p);
                    assert!(buf.len() <= TILE * TILE * 4);
                } else {
                    blit.draw(&full, p.width as u32, p.height as u32, 0, 0);
                }
                pixmap
            };
            let expected = render(false);
            let actual = render(true);
            assert!(expected.pixels().iter().any(|p| p.alpha() != 0));
            assert!(
                actual.data() == expected.data(),
                "visible grid differs, mirrored={mirrored}"
            );
        }
    }
}
