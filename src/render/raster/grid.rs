//! Character coverage on the original integer grid. Fractional placement,
//! reflection, baseline shear and paint are applied by the common bitmap blit.
use super::{FontId, GlyphBlit, Placement, fonts_registry};
use crate::render::font_data::{Face, GlyphId, face};
use tiny_skia::{FillRule, Mask, Point, Rect, Transform};

mod outline;
use outline::glyph_path;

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
// Both a cached glyph and one clipped tile use at most 1 MiB of transient
// supersampled coverage and 64 KiB of downsampled coverage.
const SUPERSAMPLE: usize = 4;
const TILE: usize = 256;
const MAX_FULL_MASK_PIXELS: usize = TILE * TILE;

pub(in crate::render) fn rasterize_indexed(
    face: Face,
    gid: GlyphId,
    px: f32,
) -> (Placement, Vec<u8>) {
    let Some(path) = glyph_path(face, gid) else {
        return Default::default();
    };
    let scale = px / f32::from(face.units_per_em());
    let (p, origin) = grid(path.bounds(), scale);
    let bitmap = if p.width > 0
        && p.height > 0
        && p.width.saturating_mul(p.height) <= MAX_FULL_MASK_PIXELS
    {
        coverage(&path, scale, origin, p.width as u32, p.height as u32)
    } else {
        Vec::new()
    };
    (p, bitmap)
}

// The bitmap domain is observable when the blit samples near its boundary.
// Keep the original order of f32 operations for heights near an integer.
fn grid(bounds: Rect, scale: f32) -> (Placement, Point) {
    let xmin = bounds.left() * scale;
    let ymin = bounds.top() * scale; // Rect holds unflipped font units.
    let width = bounds.width() * scale;
    let height = bounds.height() * scale;
    let phase_x = xmin.rem_euclid(1.0);
    let phase_y = (1.0 - height.fract() - ymin.fract()).rem_euclid(1.0);
    let placement = Placement {
        xmin: xmin.floor() as i32,
        ymin: ymin.floor() as i32,
        width: (width + phase_x).ceil() as i32 as usize,
        height: (height + phase_y).ceil() as i32 as usize,
    };
    (
        placement,
        Point::from_xy(phase_x - xmin, bounds.bottom() * scale + phase_y),
    )
}

fn coverage(path: &tiny_skia::Path, scale: f32, origin: Point, w: u32, h: u32) -> Vec<u8> {
    // Both callers bound the destination area before multiplying dimensions.
    // This also bounds a long, one-pixel-wide glyph on 32-bit targets.
    debug_assert!(w > 0 && h > 0 && u64::from(w) * u64::from(h) <= MAX_FULL_MASK_PIXELS as u64);
    let (sw, sh) = (w * SUPERSAMPLE as u32, h * SUPERSAMPLE as u32);
    let mut mask = Mask::new(sw, sh).expect("nonempty bounded glyph window");
    let k = SUPERSAMPLE as f32;
    let transform =
        Transform::from_row(scale * k, 0.0, 0.0, -scale * k, origin.x * k, origin.y * k);
    mask.fill_path(path, FillRule::Winding, true, transform);

    // Box-filter straight coverage before paint, mirroring or fractional blit.
    let mut result = Vec::with_capacity(w as usize * h as usize);
    let stride = sw as usize;
    for band in mask.data().chunks_exact(stride * SUPERSAMPLE) {
        for x in (0..stride).step_by(SUPERSAMPLE) {
            let mut sum = 0u16;
            for row in band.chunks_exact(stride) {
                for &sample in &row[x..x + SUPERSAMPLE] {
                    sum += u16::from(sample);
                }
            }
            const AREA: u16 = (SUPERSAMPLE * SUPERSAMPLE) as u16;
            result.push(((sum + AREA / 2) / AREA) as u8);
        }
    }
    result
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
    let (_, origin) = grid(path.bounds(), scale);
    // tiny-skia clips contours against the mask edges. Anchor tiles to the full
    // glyph so each source pixel has identical coverage through every viewport.
    for y in ((y0 as usize / TILE) * TILE..y1 as usize).step_by(TILE) {
        let h = TILE.min(p.height - y);
        for x in ((sx0 / TILE) * TILE..sx1).step_by(TILE) {
            let w = TILE.min(p.width - x);
            let alpha = coverage(
                &path,
                scale,
                origin - Point::from_xy(x as f32, y as f32),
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
    fn subpixel_rule_preserves_fractional_coverage() {
        let path = tiny_skia::PathBuilder::from_rect(Rect::from_xywh(0.0, 0.0, 4.0, 0.64).unwrap());
        let alpha = coverage(&path, 1.0, Point::from_xy(0.0, 1.0), 4, 1);
        assert_eq!(alpha.len(), 4);
        for value in alpha {
            assert!(value.abs_diff(163) <= 8, "coverage {value}");
        }
    }

    #[test]
    fn caret_mask_uses_the_flattened_ink_bounds() {
        // Fontdue 0.9.5, LM Mono Regular '^' at 16 ppem. The CFF control
        // bounds add a column and change the destination blit's edge samples.
        let (p, bitmap) = rasterize(FontId::MonoRegular, '^', 16.0);
        assert_eq!((p.xmin, p.ymin, p.width, p.height), (1, 7, 7, 3));
        let expected = [
            0, 55, 179, 220, 105, 7, 0, 159, 219, 111, 72, 178, 227, 32, 27, 1, 0, 0, 0, 27, 3,
        ];
        assert_eq!(bitmap.len(), expected.len());
        for (sample, reference) in bitmap.into_iter().zip(expected) {
            assert!(sample.abs_diff(reference) <= 16, "{sample} vs {reference}");
        }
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
