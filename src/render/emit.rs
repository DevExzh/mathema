//! Emit SVG from a laid-out expression.
//!
//! # Trust precondition
//!
//! These emitters are a low-level, unstable interface, not a validation
//! boundary. They trust the layout they are given: they recurse once per
//! level of the box tree, follow arena ids and child spans without checking
//! them, and do not detect cycles. Pass only layouts that
//! [`layout`](super::layout) produced from a checked expression. To render
//! an application-built expression, use the checked entry points
//! ([`prepare_render`](crate::prepare_render), the `render_to_svg_*` and
//! `render_to_image_*` functions), which validate it first (see
//! [Limits and resources](https://github.com/DevExzh/mathema/blob/main/docs/limits.md#application-built-asts)).

use super::RenderOptions;
use super::SvgMetadata;
use super::fonts_registry::FontId;
use super::layout::{BoxKind, LayoutBox};
use super::{SvgLayout, SvgLimits};
use crate::error::Result;
use crate::writer::xml_chars;

/// Small output sink abstraction shared by the unbounded and bounded SVG
/// emitters. Bounded sinks stop accepting chunks before their output grows past
/// the request budget.
pub(crate) trait SvgSink {
    fn push_str(&mut self, value: &str);
    fn push(&mut self, value: char);
    fn stopped(&self) -> bool;

    /// Prefix the next generated SVG ID or reference.
    #[inline]
    fn push_id_prefix(&mut self) {}
}

impl SvgSink for String {
    #[inline]
    fn push_str(&mut self, value: &str) {
        String::push_str(self, value);
    }

    #[inline]
    fn push(&mut self, value: char) {
        String::push(self, value);
    }

    #[inline]
    fn stopped(&self) -> bool {
        false
    }
}

/// Finish an SVG root opening tag, streaming profile attributes and child
/// metadata at the root boundary.
pub(crate) fn push_svg_root_end(svg: &mut impl SvgSink, metadata: Option<&SvgMetadata>) {
    if let Some(metadata) = metadata {
        svg.push_str(metadata.attrs());
    }
    svg.push('>');
    if let Some(metadata) = metadata {
        svg.push_str(metadata.body());
    }
}

use crate::writer::buffer::OutputBuffer;

impl SvgSink for OutputBuffer {
    #[inline]
    fn push_str(&mut self, value: &str) {
        self.push_str(value);
    }

    #[inline]
    fn push(&mut self, value: char) {
        self.push(value);
    }

    #[inline]
    fn stopped(&self) -> bool {
        self.stopped()
    }
}

/// Largest finite value that [`push_f3`] can serialize without entering its
/// saturation path. Keep a little headroom for the multiplication and
/// rounding performed by the formatter.
const SVG_F3_MAX: f64 = (u64::MAX as f64 / 1000.0) * 0.999;

/// Validate the finite geometry shared by all high-level SVG entry points.
///
/// SVG dimensions are formatted to three decimal places by [`push_f3`]. A
/// value that rounds to zero would produce a zero-sized output, while a value
/// beyond `SVG_F3_MAX` would be silently saturated by the formatter. Reject
/// both cases before emission so prepared geometry and direct rendering agree.
pub(crate) fn validate_svg_geometry(
    view_box_x_px: f64,
    width_px: f64,
    height_px: f64,
    baseline_px: f64,
    depth_px: f64,
) -> Result<()> {
    for value in [view_box_x_px, width_px, height_px, baseline_px, depth_px] {
        if !value.is_finite() || value.abs() > SVG_F3_MAX {
            return Err(crate::error::Error::Render {
                message: "SVG geometry is outside the representable finite range".into(),
            });
        }
    }

    if width_px <= 0.0
        || height_px <= 0.0
        || (width_px.abs() * 1000.0).round() < 1.0
        || (height_px.abs() * 1000.0).round() < 1.0
    {
        return Err(crate::error::Error::Render {
            message: "SVG geometry would produce a zero-sized output".into(),
        });
    }
    Ok(())
}

/// Mirror local x coordinates about the right edge of the layout box.
pub(super) fn open_reflected_group(svg: &mut impl SvgSink, right_edge: f64) {
    svg.push_str(r#"<g transform="translate("#);
    push_f3(svg, right_edge);
    svg.push_str(r#",0) scale(-1,1)">"#);
}

/// Write an XML-escaped version of `s` directly into a `String` buffer.
/// Maps `<`, `>`, `&`, `"`, `'` to their entities to prevent attribute
/// injection, while avoiding the `std::fmt` machinery entirely.
#[inline]
pub(crate) fn push_xml_escaped(out: &mut impl SvgSink, s: &str) {
    // Fast path: ordinary UTF-8 source strings need no XML work. The combined
    // predicate also catches XML 1.0 controls before they reach the output.
    if !xml_chars::needs_xml_sanitization(s) {
        out.push_str(s);
        return;
    }
    push_xml_escaped_repaired(out, s);
}

/// Escape a string already known to need XML repair or entity references.
pub(super) fn push_xml_escaped_repaired(out: &mut impl SvgSink, s: &str) {
    for ch in s.chars() {
        if out.stopped() {
            return;
        }
        let ch = if xml_chars::is_xml_char(ch) {
            ch
        } else {
            '\u{FFFD}'
        };
        match ch {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
}

/// Round a nonnegative scaled coordinate, saturating at `u64::MAX`.
#[inline]
pub(super) fn rounded_magnitude(value: f64) -> u64 {
    // Doubling is exact in binary. The low bit of the truncated double
    // tells us whether the fraction reached one half, even just below a tie.
    let twice = value * 2.0;
    if twice <= f64::from(u32::MAX) {
        u64::from((twice as u32).div_ceil(2))
    } else {
        value.round() as u64
    }
}

/// Write a float as a minimal SVG attribute value (up to 3 decimal places,
/// trailing zeros and a redundant leading zero trimmed), avoiding `std::fmt`.
/// E.g. `12.0` → `12`, `0.04` → `.04`, `16.5` → `16.5`, `-0.384` → `-.384`.
#[inline]
pub(crate) fn push_f3(out: &mut impl SvgSink, v: f64) {
    // Guard against NaN/Infinity producing corrupt SVG attribute values
    if !v.is_finite() {
        out.push('0');
        return;
    }

    let neg = v < 0.0;
    let scaled = rounded_magnitude(v.abs() * 1000.0);
    if scaled == 0 {
        out.push('0');
        return;
    }

    let mut integer = scaled / 1000;
    let fraction = (scaled % 1000) as u32;
    if fraction == 0 && integer < 10 && !neg {
        out.push(char::from(b'0' + integer as u8));
        return;
    }

    // Format one number into one fragment, including the sign and fraction.
    let mut bytes = [0; 25];
    let mut start = 21;
    while integer != 0 {
        start -= 1;
        bytes[start] = b'0' + (integer % 10) as u8;
        integer /= 10;
    }
    if neg {
        start -= 1;
        bytes[start] = b'-';
    }
    let mut end = 21;
    if fraction != 0 {
        bytes[21] = b'.';
        bytes[22] = b'0' + (fraction / 100) as u8;
        bytes[23] = b'0' + (fraction / 10 % 10) as u8;
        bytes[24] = b'0' + (fraction % 10) as u8;
        end = if bytes[24] != b'0' {
            25
        } else if bytes[23] != b'0' {
            24
        } else {
            23
        };
    }
    // SAFETY: every byte in this range is an ASCII digit, minus or decimal point.
    out.push_str(unsafe { std::str::from_utf8_unchecked(&bytes[start..end]) });
}

/// Write a u64 in decimal to a String buffer (manual, no fmt overhead).
#[inline]
pub(crate) fn push_u64(out: &mut impl SvgSink, mut n: u64) {
    if n == 0 {
        out.push('0');
        return;
    }
    // Max u64 is 20 digits
    let mut buf = [0u8; 20];
    let mut i = 20;
    while n > 0 {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    // SAFETY: buf[i..20] contains only ASCII digits
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf[i..20]) });
}

/// Pre-escaped SVG attribute strings cached from RenderOptions.
/// Avoids re-escaping on every element emission.
struct EscapedAttrs<'a> {
    font_family: &'a str,
    font_family_preescaped: bool,
    fg_color: &'a str,
    fg_color_preescaped: bool,
}

impl<'a> EscapedAttrs<'a> {
    fn new(font_family: &'a str, fg_color: &'a str) -> Self {
        Self {
            font_family,
            font_family_preescaped: !xml_chars::needs_xml_sanitization(font_family),
            fg_color,
            fg_color_preescaped: !xml_chars::needs_xml_sanitization(fg_color),
        }
    }

    #[inline]
    fn push_font_family(&self, svg: &mut impl SvgSink) {
        if self.font_family_preescaped {
            svg.push_str(self.font_family);
        } else {
            push_xml_escaped_repaired(svg, self.font_family);
        }
    }

    #[inline]
    fn push_fg_color(&self, svg: &mut impl SvgSink) {
        if self.fg_color_preescaped {
            svg.push_str(self.fg_color);
        } else {
            push_xml_escaped_repaired(svg, self.fg_color);
        }
    }
}

#[inline]
fn svg_italic_char(ch: char, italic: bool) -> (char, bool) {
    if !italic {
        return (ch, false);
    }
    if let Some(mapped) = super::layout::math_italic_codepoint(ch) {
        (mapped, false)
    } else {
        (ch, true)
    }
}

/// CSS hints for drawing a glyph from a Latin Modern text face in the
/// client-font (`<text>`) SVG path: `(font-family override, bold, italic)`.
///
/// Returns `None` for the Math font, which keeps the Unicode-remap rendering.
#[inline]
fn font_css(font: FontId) -> Option<(Option<&'static str>, bool, bool)> {
    Some(match font {
        FontId::Math | FontId::MathScript | FontId::MathScriptScript | FontId::MathDisplay => {
            return None;
        },
        FontId::RomanRegular => (None, false, false),
        FontId::RomanBold => (None, true, false),
        FontId::RomanItalic => (None, false, true),
        FontId::RomanBoldItalic => (None, true, true),
        FontId::SansRegular => (Some("sans-serif"), false, false),
        FontId::SansBold => (Some("sans-serif"), true, false),
        FontId::SansItalic => (Some("sans-serif"), false, true),
        FontId::SansBoldItalic => (Some("sans-serif"), true, true),
        FontId::MonoRegular => (Some("monospace"), false, false),
        FontId::MonoItalic => (Some("monospace"), false, true),
        FontId::MonoBold => (Some("monospace"), true, false),
        FontId::MonoBoldItalic => (Some("monospace"), true, true),
    })
}

#[inline]
fn svg_text_run_needs_synthetic_italic(text: &str, italic: bool) -> bool {
    italic
        && text
            .chars()
            .any(|ch| super::layout::math_italic_codepoint(ch).is_none())
}

#[inline]
fn push_svg_text_run(svg: &mut impl SvgSink, text: &str, italic: bool) {
    if !italic {
        push_xml_escaped(svg, text);
        return;
    }
    if text
        .chars()
        .any(|ch| super::layout::math_italic_codepoint(ch).is_none())
    {
        push_xml_escaped(svg, text);
        return;
    }
    for ch in text.chars() {
        let output = super::layout::math_italic_codepoint(ch).unwrap();
        write_escaped_char(svg, output);
    }
}

/// Left edge, width, height and depth in layout order.
pub(super) type CanvasBounds = (f64, f64, f64, f64);

/// Left edge, width, height and depth of the painted canvas. A cancellation
/// overlay can leave ink outside its logical TeX box on either side of the
/// baseline, and so can a smashed box (`\smash{-}`), whose TeX height and
/// depth are zero.
pub(crate) fn canvas_bounds_px(root: &LayoutBox, em: f64) -> CanvasBounds {
    let mut vertical = (root.height, root.depth);
    let (min_x, max_x) = compute_x_bounds(root, 0.0, 0.0, &mut vertical);
    let (left, width) = x_bounds_to_px(root.width, min_x, max_x, em);
    (left, width, vertical.0 * em, vertical.1 * em)
}

pub(crate) fn canvas_bounds_px_arena(
    arena: &LayoutArena,
    root: LayoutBoxId,
    em: f64,
) -> CanvasBounds {
    let layout = arena.get(root);
    let mut vertical = (layout.height, layout.depth);
    let (min_x, max_x) = compute_x_bounds_arena(arena, root, 0.0, 0.0, &mut vertical);
    let (left, width) = x_bounds_to_px(layout.width, min_x, max_x, em);
    (left, width, vertical.0 * em, vertical.1 * em)
}

fn x_bounds_to_px(declared_width: f64, min_x: f64, max_x: f64, em: f64) -> (f64, f64) {
    let left = if min_x.is_finite() {
        min_x.min(0.0)
    } else {
        0.0
    };
    let right = if max_x.is_finite() {
        declared_width.max(max_x)
    } else {
        declared_width
    };
    let width = (right - left).max(0.0);
    (left * em, width * em)
}

/// Combining accents can have zero advance while their outlines extend
/// left of the origin. Reserve their ink when the base is empty.
fn zero_advance_bounds(ch: char, font: FontId, size: f64, x: f64) -> (f64, f64) {
    let face = super::fonts_registry::face(font);
    let bounds =
        super::fonts_registry::glyph_index(font, ch).and_then(|gid| face.glyph_bounding_box(gid));
    bounds.map_or((x, x), |b| {
        let scale = size / f64::from(face.units_per_em());
        (
            x + f64::from(b.x_min) * scale,
            x + f64::from(b.x_max) * scale,
        )
    })
}

fn compute_x_bounds(layout: &LayoutBox, x: f64, y: f64, vertical: &mut (f64, f64)) -> (f64, f64) {
    match &layout.kind {
        BoxKind::Glyph { ch, font, size, .. } if layout.width == 0.0 => {
            vertical.0 = vertical.0.max(y + layout.height);
            vertical.1 = vertical.1.max(layout.depth - y);
            zero_advance_bounds(*ch, *font, *size, x)
        },
        BoxKind::Glyph { .. }
        | BoxKind::TextRun { .. }
        | BoxKind::Rule { .. }
        | BoxKind::Delimiter { .. } => {
            vertical.0 = vertical.0.max(y + layout.height);
            vertical.1 = vertical.1.max(layout.depth - y);
            (x, x + layout.width)
        },
        BoxKind::SvgPath(_) => {
            vertical.0 = vertical.0.max(y + layout.height);
            vertical.1 = vertical.1.max(layout.depth - y);
            (x, x + layout.width)
        },

        BoxKind::HBox { children } | BoxKind::VBox { children } => {
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for child in children {
                let (cmin, cmax) =
                    compute_x_bounds(&child.layout, x + child.dx, y + child.dy, vertical);
                lo = lo.min(cmin);
                hi = hi.max(cmax);
            }
            if lo > hi {
                (x, x + layout.width)
            } else {
                (lo, hi)
            }
        },

        BoxKind::Color { child, .. } => {
            compute_x_bounds(&child.layout, x + child.dx, y + child.dy, vertical)
        },

        BoxKind::Boxed { child, .. } => {
            vertical.0 = vertical.0.max(y + layout.height);
            vertical.1 = vertical.1.max(layout.depth - y);
            let (cmin, cmax) =
                compute_x_bounds(&child.layout, x + child.dx, y + child.dy, vertical);
            (cmin.min(x), cmax.max(x + layout.width))
        },
        BoxKind::Reflected { child } => {
            let (cmin, cmax) =
                compute_x_bounds(&child.layout, x + child.dx, y + child.dy, vertical);
            let left = x + layout.width - (cmax - x);
            let right = x + layout.width - (cmin - x);
            (left, right)
        },

        BoxKind::Kern | BoxKind::Phantom => (f64::INFINITY, f64::NEG_INFINITY),
    }
}

fn compute_x_bounds_arena(
    arena: &LayoutArena,
    id: LayoutBoxId,
    x: f64,
    y: f64,
    vertical: &mut (f64, f64),
) -> (f64, f64) {
    let layout = arena.get(id);
    match &layout.kind {
        ArenaBoxKind::Glyph { ch, font, size, .. } if layout.width == 0.0 => {
            vertical.0 = vertical.0.max(y + layout.height);
            vertical.1 = vertical.1.max(layout.depth - y);
            zero_advance_bounds(*ch, *font, *size, x)
        },
        ArenaBoxKind::Glyph { .. }
        | ArenaBoxKind::TextRun { .. }
        | ArenaBoxKind::Rule { .. }
        | ArenaBoxKind::Delimiter { .. } => {
            vertical.0 = vertical.0.max(y + layout.height);
            vertical.1 = vertical.1.max(layout.depth - y);
            (x, x + layout.width)
        },
        ArenaBoxKind::SvgPath(_) => {
            vertical.0 = vertical.0.max(y + layout.height);
            vertical.1 = vertical.1.max(layout.depth - y);
            (x, x + layout.width)
        },

        ArenaBoxKind::HBox { children } | ArenaBoxKind::VBox { children } => {
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for child in arena.children(*children) {
                let (cmin, cmax) =
                    compute_x_bounds_arena(arena, child.id, x + child.dx, y + child.dy, vertical);
                lo = lo.min(cmin);
                hi = hi.max(cmax);
            }
            if lo > hi {
                (x, x + layout.width)
            } else {
                (lo, hi)
            }
        },

        ArenaBoxKind::Color { child, .. } => compute_x_bounds_arena(arena, *child, x, y, vertical),

        ArenaBoxKind::Boxed { child, padding, .. } => {
            vertical.0 = vertical.0.max(y + layout.height);
            vertical.1 = vertical.1.max(layout.depth - y);
            let (cmin, cmax) = compute_x_bounds_arena(arena, *child, x + padding, y, vertical);
            (cmin.min(x), cmax.max(x + layout.width))
        },
        ArenaBoxKind::Reflected { child } => {
            let (cmin, cmax) = compute_x_bounds_arena(arena, *child, x, y, vertical);
            let left = x + layout.width - (cmax - x);
            let right = x + layout.width - (cmin - x);
            (left, right)
        },

        ArenaBoxKind::Kern | ArenaBoxKind::Phantom => (f64::INFINITY, f64::NEG_INFINITY),
    }
}

/// Emit a laid-out box tree with the default SVG byte ceiling.
///
/// `root` must come from the layout engine; see the
/// [module documentation](self) for the trust precondition.
pub fn emit_svg(root: &LayoutBox, options: &RenderOptions) -> Result<String> {
    emit_svg_with_limits(root, options, &SvgLimits::default())
}

pub(super) fn emit_svg_to(
    root: &LayoutBox,
    options: &RenderOptions,
    svg: &mut impl SvgSink,
    metadata: Option<&SvgMetadata>,
) {
    let em = options.font_size_px;
    let (view_x_px, width_px, ascent_px, depth_px) = canvas_bounds_px(root, em);
    let height_px = ascent_px + depth_px;

    // Small padding around the viewBox so that paths (radical signs, accent
    // strokes, delimiter curves) are not clipped at the exact bounding box edge.
    let pad = super::CANVAS_PADDING_EM * em;

    let attrs = EscapedAttrs::new(&options.font_family, &options.fg_color);

    // SVG header — use fast float formatter
    svg.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg" width=""#);
    push_f3(svg, width_px + 2.0 * pad);
    svg.push_str(r#"" height=""#);
    push_f3(svg, height_px + 2.0 * pad);
    svg.push_str(r#"" viewBox=""#);
    push_f3(svg, view_x_px - pad);
    svg.push(' ');
    push_f3(svg, -pad);
    svg.push(' ');
    push_f3(svg, width_px + 2.0 * pad);
    svg.push(' ');
    push_f3(svg, height_px + 2.0 * pad);
    svg.push_str(r#"" style="vertical-align: "#);
    push_f3(svg, -(depth_px + pad));
    svg.push_str("px\"");
    push_svg_root_end(svg, metadata);

    // Render content
    // Origin in SVG: (0, root.height * em) corresponds to the baseline at x=0
    let baseline_y = ascent_px;
    emit_box(svg, root, 0.0, baseline_y, em, &attrs);

    svg.push_str("</svg>");
}

/// Emit a text SVG while enforcing output and cancellation limits.
pub fn emit_svg_with_limits(
    root: &LayoutBox,
    options: &RenderOptions,
    limits: &SvgLimits,
) -> Result<String> {
    let mut svg = OutputBuffer::new(4096, limits.emission_limits());
    emit_svg_to(root, options, &mut svg, None);
    svg.finish()
}

/// The font size and baseline of a glyph drawn as text. A client font has no
/// variant of a displayed large operator: its glyph is scaled to the box of the
/// variant and moved into it.
#[inline]
fn text_glyph_size(ch: char, font: FontId, font_size: f64, y: f64) -> (f64, f64) {
    if font != FontId::MathDisplay {
        return (font_size, y);
    }
    let face = super::fonts_registry::face(FontId::Math);
    let Some(ink) = face
        .glyph_index(ch)
        .and_then(|gid| face.glyph_bounding_box(gid))
    else {
        return (font_size, y);
    };
    let upem = f64::from(face.units_per_em());
    let (top, bottom) = (f64::from(ink.y_max) / upem, f64::from(ink.y_min) / upem);
    let display = super::metrics::glyph_metrics_display(ch);
    if top <= bottom {
        return (font_size, y);
    }
    let scaled = font_size * (display.height + display.depth) / (top - bottom);
    (scaled, y - display.height * font_size + top * scaled)
}

fn emit_box(
    svg: &mut impl SvgSink,
    layout: &LayoutBox,
    x: f64,
    y: f64,
    em: f64,
    attrs: &EscapedAttrs<'_>,
) {
    if svg.stopped() {
        return;
    }
    match &layout.kind {
        BoxKind::Glyph {
            ch,
            size,
            italic,
            font,
        } => {
            let (font_size, y) = text_glyph_size(*ch, *font, em * size, y);
            if let Some((family, bold, ital_style)) = font_css(*font) {
                // Text-face glyph: draw the base codepoint with CSS style hints.
                svg.push_str(r#"<text x=""#);
                push_f3(svg, x);
                svg.push_str(r#"" y=""#);
                push_f3(svg, y);
                svg.push_str(r#"" font-size=""#);
                push_f3(svg, font_size);
                svg.push_str(r#"" font-family=""#);
                if let Some(family) = family {
                    svg.push_str(family);
                } else {
                    attrs.push_font_family(svg);
                }
                if ital_style {
                    svg.push_str(r#"" font-style="italic"#);
                }
                if bold {
                    svg.push_str(r#"" font-weight="bold"#);
                }
                svg.push_str(r#"" fill=""#);
                attrs.push_fg_color(svg);
                svg.push_str(r#"">"#);
                write_escaped_char(svg, *ch);
                svg.push_str("</text>");
            } else {
                let (render_ch, emit_italic_style) = svg_italic_char(*ch, *italic);
                // Build <text> element with fast formatting and pre-escaped attributes
                svg.push_str(r#"<text x=""#);
                push_f3(svg, x);
                svg.push_str(r#"" y=""#);
                push_f3(svg, y);
                svg.push_str(r#"" font-size=""#);
                push_f3(svg, font_size);
                svg.push_str(r#"" font-family=""#);
                attrs.push_font_family(svg);
                if emit_italic_style {
                    svg.push_str(r#"" font-style="italic"#);
                }
                svg.push_str(r#"" fill=""#);
                attrs.push_fg_color(svg);
                svg.push_str(r#"">"#);
                write_escaped_char(svg, render_ch);
                svg.push_str("</text>");
            }
        },

        BoxKind::TextRun {
            text,
            size,
            italic,
            text_style,
        } => {
            let emit_italic_style = svg_text_run_needs_synthetic_italic(text, *italic);
            let font_size = em * size;
            svg.push_str(r#"<text x=""#);
            push_f3(svg, x);
            svg.push_str(r#"" y=""#);
            push_f3(svg, y);
            svg.push_str(r#"" font-size=""#);
            push_f3(svg, font_size);
            svg.push_str(r#"" font-family=""#);
            match text_style {
                Some(
                    crate::ast::TextStyle::SansSerif
                    | crate::ast::TextStyle::SansSerifBold
                    | crate::ast::TextStyle::SansSerifItalic
                    | crate::ast::TextStyle::SansSerifBoldItalic,
                ) => {
                    svg.push_str("sans-serif");
                },
                Some(crate::ast::TextStyle::Monospace) => {
                    svg.push_str("monospace");
                },
                _ => {
                    attrs.push_font_family(svg);
                },
            }
            if emit_italic_style {
                svg.push_str(r#"" font-style="italic"#);
            }
            if matches!(
                text_style,
                Some(
                    crate::ast::TextStyle::Bold
                        | crate::ast::TextStyle::BoldItalic
                        | crate::ast::TextStyle::SansSerifBold
                        | crate::ast::TextStyle::SansSerifBoldItalic
                        | crate::ast::TextStyle::BoldScript
                        | crate::ast::TextStyle::BoldFraktur
                )
            ) {
                svg.push_str(r#"" font-weight="bold"#);
            }
            svg.push_str(r#"" fill=""#);
            attrs.push_fg_color(svg);
            svg.push_str(r#"">"#);
            push_svg_text_run(svg, text, *italic);
            svg.push_str("</text>");
        },

        BoxKind::HBox { children } => {
            for child in children {
                let cx = x + child.dx * em;
                // dy is positive = up in TeX, but SVG y-down, so subtract
                let cy = y - child.dy * em;
                emit_box(svg, &child.layout, cx, cy, em, attrs);
            }
        },

        BoxKind::VBox { children } => {
            for child in children {
                let cx = x + child.dx * em;
                let cy = y - child.dy * em;
                emit_box(svg, &child.layout, cx, cy, em, attrs);
            }
        },

        BoxKind::Rule { thickness } => {
            let th_px = thickness * em;
            let w_px = layout.width * em;
            // A zero-area rule (e.g. a zero-width `\\[Nem]` row strut) renders
            // nothing; skip it so output matches the arena engine, which adds
            // such gaps to positions directly rather than as a strut box.
            if w_px != 0.0 && th_px != 0.0 {
                let ry = y - layout.height * em;
                svg.push_str(r#"<rect x=""#);
                push_f3(svg, x);
                svg.push_str(r#"" y=""#);
                push_f3(svg, ry);
                svg.push_str(r#"" width=""#);
                push_f3(svg, w_px);
                svg.push_str(r#"" height=""#);
                push_f3(svg, th_px);
                svg.push_str(r#"" fill=""#);
                attrs.push_fg_color(svg);
                svg.push_str(r#""/>"#);
            }
        },

        BoxKind::Kern => {
            // Invisible — no output
        },

        BoxKind::Delimiter {
            ch,
            target_height,
            scale,
            ..
        } => {
            let glyph_scale = delimiter_glyph_scale(*scale);
            // The radical (√) renders from the synthetic path here (the text-based
            // SVG cannot embed font outlines); standalone SVG / raster use the
            // real MATH-table variant glyph.
            if *ch == '\u{221A}' {
                let tx = x;
                let ty = y - layout.height * em;
                let path = super::layout::radical_delim_path(layout.width, *target_height);
                svg.push_str(r#"<g transform="translate("#);
                push_f3(svg, tx);
                svg.push(',');
                push_f3(svg, ty);
                svg.push_str(r#") scale("#);
                push_f3(svg, em);
                let fill_path = path.strip_prefix("F:").unwrap_or(&path);
                svg.push_str(r#")"><path d=""#);
                push_xml_escaped(svg, fill_path);
                svg.push_str(r#"" fill=""#);
                attrs.push_fg_color(svg);
                svg.push_str(r#"" stroke="none"/></g>"#);
            } else if let Some(dp) =
                super::delimiter_paths::delimiter_path(*ch, *target_height / glyph_scale, 1.0)
            {
                let tx = x;
                let ty = y - layout.height * em;
                svg.push_str(r#"<g transform="translate("#);
                push_f3(svg, tx);
                svg.push(',');
                push_f3(svg, ty);
                svg.push_str(r#") scale("#);
                push_f3(svg, em * glyph_scale);
                // "F:" prefix indicates a filled path (parens, braces)
                if let Some(fill_path) = dp.path_data.strip_prefix("F:") {
                    svg.push_str(r#")"><path d=""#);
                    push_xml_escaped(svg, fill_path);
                    svg.push_str(r#"" fill=""#);
                    attrs.push_fg_color(svg);
                    svg.push_str(r#"" stroke="none"/></g>"#);
                } else {
                    svg.push_str(r#")"><path d=""#);
                    push_xml_escaped(svg, &dp.path_data);
                    svg.push_str(r#"" stroke=""#);
                    attrs.push_fg_color(svg);
                    svg.push_str(r#"" stroke-width=""#);
                    push_f3(svg, dp.stroke_width);
                    svg.push_str(
                        r#"" fill="none" stroke-linecap="round" stroke-linejoin="round"/></g>"#,
                    );
                }
            } else {
                // Fallback: the font glyph as `<text>` at the delimiter's height.
                push_delimiter_text(
                    svg,
                    *ch,
                    x,
                    y,
                    (layout.width, layout.height, layout.depth),
                    em,
                    target_height * em,
                    attrs,
                );
            }
        },

        BoxKind::SvgPath(path) => {
            // Transform path coordinates from em to px
            // The path is in local coordinates where (0,0) is top-left
            // We need to translate to the actual position
            let tx = x;
            let ty = y - layout.height * em;
            svg.push_str(r#"<g transform="translate("#);
            push_f3(svg, tx);
            svg.push(',');
            push_f3(svg, ty);
            svg.push_str(r#") scale("#);
            push_f3(svg, em);
            // "F:" prefix indicates a filled path (KaTeX-style accents)
            if let Some(fill_path) = path.strip_prefix("F:") {
                svg.push_str(r#")"><path d=""#);
                push_xml_escaped(svg, fill_path);
                svg.push_str(r#"" fill=""#);
                attrs.push_fg_color(svg);
                svg.push_str(r#"" stroke="none"/></g>"#);
            } else {
                svg.push_str(r#")"><path d=""#);
                push_xml_escaped(svg, path);
                svg.push_str(r#"" stroke=""#);
                attrs.push_fg_color(svg);
                svg.push_str(r#"" stroke-width="0.04" fill="none"/></g>"#);
            }
        },

        BoxKind::Color { color, child } => {
            // Propagate color to child elements via both a group wrapper (for
            // any SVG elements that don't explicitly set fill/stroke) and via
            // modified attrs (so elements that emit explicit fill= use the
            // correct color instead of "currentColor").
            let color_attrs = EscapedAttrs {
                font_family: attrs.font_family,
                font_family_preescaped: attrs.font_family_preescaped,
                fg_color: color,
                fg_color_preescaped: !xml_chars::needs_xml_sanitization(color),
            };
            svg.push_str(r#"<g fill=""#);
            push_xml_escaped(svg, color);
            svg.push_str(r#"" stroke=""#);
            push_xml_escaped(svg, color);
            svg.push_str(r#"">"#);
            let cx = x + child.dx * em;
            let cy = y - child.dy * em;
            emit_box(svg, &child.layout, cx, cy, em, &color_attrs);
            svg.push_str("</g>");
        },

        BoxKind::Phantom => {
            // Invisible — takes space but doesn't render
        },

        BoxKind::Boxed {
            child,
            padding: _,
            bg_color,
            border_color,
            framed,
        } => {
            let extent = (layout.width, layout.height, layout.depth);
            let colors = (bg_color.as_deref(), border_color.as_deref(), *framed);
            push_box(svg, (x, y), extent, em, colors, attrs.fg_color);

            // Content
            let cx = x + child.dx * em;
            let cy = y - child.dy * em;
            emit_box(svg, &child.layout, cx, cy, em, attrs);
        },
        BoxKind::Reflected { child } => {
            open_reflected_group(svg, x + layout.width * em);
            emit_box(
                svg,
                &child.layout,
                child.dx * em,
                y - child.dy * em,
                em,
                attrs,
            );
            svg.push_str("</g>");
        },
    }
}

// ── Arena-based SVG emission ─────────────────────────────────────────

use super::arena::{ArenaBoxKind, LayoutArena, LayoutBoxId};

/// Emit the final SVG string from an arena-based layout.
/// Produces byte-identical output to `emit_svg` for the same expression.
///
/// `arena` and `root` must come from the layout engine; see the
/// [module documentation](self) for the trust precondition.
pub fn emit_svg_arena(
    arena: &LayoutArena,
    root: LayoutBoxId,
    options: &RenderOptions,
) -> Result<String> {
    emit_svg_arena_with_limits(arena, root, options, &SvgLimits::default())
}

fn emit_svg_arena_to(
    layout: SvgLayout<'_>,
    svg: &mut impl SvgSink,
    metadata: Option<&SvgMetadata>,
) {
    let SvgLayout {
        arena,
        root,
        options,
        bounds: (view_x_px, width_px, ascent_px, depth_px),
    } = layout;
    let em = options.font_size_px;
    let height_px = ascent_px + depth_px;

    let attrs = EscapedAttrs::new(&options.font_family, &options.fg_color);

    // SVG header — identical format to emit_svg
    let pad = super::CANVAS_PADDING_EM * em;
    svg.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg" width=""#);
    push_f3(svg, width_px + 2.0 * pad);
    svg.push_str(r#"" height=""#);
    push_f3(svg, height_px + 2.0 * pad);
    svg.push_str(r#"" viewBox=""#);
    push_f3(svg, view_x_px - pad);
    svg.push(' ');
    push_f3(svg, -pad);
    svg.push(' ');
    push_f3(svg, width_px + 2.0 * pad);
    svg.push(' ');
    push_f3(svg, height_px + 2.0 * pad);
    svg.push_str(r#"" style="vertical-align: "#);
    push_f3(svg, -(depth_px + pad));
    svg.push_str("px\"");
    push_svg_root_end(svg, metadata);

    // Render content
    let baseline_y = ascent_px;
    emit_box_arena(svg, arena, root, 0.0, baseline_y, em, &attrs);

    svg.push_str("</svg>");
}

/// Emit an arena layout as a text SVG while enforcing output and cancellation limits.
pub fn emit_svg_arena_with_limits(
    arena: &LayoutArena,
    root: LayoutBoxId,
    options: &RenderOptions,
    limits: &SvgLimits,
) -> Result<String> {
    emit_text_svg(SvgLayout::new(arena, root, options), limits, None)
}

pub(super) fn emit_text_svg(
    layout: SvgLayout<'_>,
    limits: &SvgLimits,
    metadata: Option<&SvgMetadata>,
) -> Result<String> {
    let mut svg = OutputBuffer::new(4096, limits.emission_limits());
    emit_svg_arena_to(layout, &mut svg, metadata);
    svg.finish()
}

fn emit_box_arena(
    svg: &mut impl SvgSink,
    arena: &LayoutArena,
    id: LayoutBoxId,
    x: f64,
    y: f64,
    em: f64,
    attrs: &EscapedAttrs<'_>,
) {
    if svg.stopped() {
        return;
    }
    let layout = arena.get(id);
    match &layout.kind {
        ArenaBoxKind::Glyph {
            ch,
            size,
            italic,
            font,
        } => {
            let (font_size, y) = text_glyph_size(*ch, *font, em * size, y);
            if let Some((family, bold, ital_style)) = font_css(*font) {
                svg.push_str(r#"<text x=""#);
                push_f3(svg, x);
                svg.push_str(r#"" y=""#);
                push_f3(svg, y);
                svg.push_str(r#"" font-size=""#);
                push_f3(svg, font_size);
                svg.push_str(r#"" font-family=""#);
                if let Some(family) = family {
                    svg.push_str(family);
                } else {
                    attrs.push_font_family(svg);
                }
                if ital_style {
                    svg.push_str(r#"" font-style="italic"#);
                }
                if bold {
                    svg.push_str(r#"" font-weight="bold"#);
                }
                svg.push_str(r#"" fill=""#);
                attrs.push_fg_color(svg);
                svg.push_str(r#"">"#);
                write_escaped_char(svg, *ch);
                svg.push_str("</text>");
            } else {
                let (render_ch, emit_italic_style) = svg_italic_char(*ch, *italic);
                svg.push_str(r#"<text x=""#);
                push_f3(svg, x);
                svg.push_str(r#"" y=""#);
                push_f3(svg, y);
                svg.push_str(r#"" font-size=""#);
                push_f3(svg, font_size);
                svg.push_str(r#"" font-family=""#);
                attrs.push_font_family(svg);
                if emit_italic_style {
                    svg.push_str(r#"" font-style="italic"#);
                }
                svg.push_str(r#"" fill=""#);
                attrs.push_fg_color(svg);
                svg.push_str(r#"">"#);
                write_escaped_char(svg, render_ch);
                svg.push_str("</text>");
            }
        },

        ArenaBoxKind::TextRun {
            text,
            size,
            italic,
            text_style,
        } => {
            let emit_italic_style = svg_text_run_needs_synthetic_italic(text, *italic);
            let font_size = em * size;
            svg.push_str(r#"<text x=""#);
            push_f3(svg, x);
            svg.push_str(r#"" y=""#);
            push_f3(svg, y);
            svg.push_str(r#"" font-size=""#);
            push_f3(svg, font_size);
            svg.push_str(r#"" font-family=""#);
            match text_style {
                Some(
                    crate::ast::TextStyle::SansSerif
                    | crate::ast::TextStyle::SansSerifBold
                    | crate::ast::TextStyle::SansSerifItalic
                    | crate::ast::TextStyle::SansSerifBoldItalic,
                ) => {
                    svg.push_str("sans-serif");
                },
                Some(crate::ast::TextStyle::Monospace) => {
                    svg.push_str("monospace");
                },
                _ => {
                    attrs.push_font_family(svg);
                },
            }
            if emit_italic_style {
                svg.push_str(r#"" font-style="italic"#);
            }
            if matches!(
                text_style,
                Some(
                    crate::ast::TextStyle::Bold
                        | crate::ast::TextStyle::BoldItalic
                        | crate::ast::TextStyle::SansSerifBold
                        | crate::ast::TextStyle::SansSerifBoldItalic
                        | crate::ast::TextStyle::BoldScript
                        | crate::ast::TextStyle::BoldFraktur
                )
            ) {
                svg.push_str(r#"" font-weight="bold"#);
            }
            svg.push_str(r#"" fill=""#);
            attrs.push_fg_color(svg);
            svg.push_str(r#"">"#);
            push_svg_text_run(svg, text, *italic);
            svg.push_str("</text>");
        },

        ArenaBoxKind::HBox { children } => {
            for child in arena.children(*children) {
                let cx = x + child.dx * em;
                let cy = y - child.dy * em;
                emit_box_arena(svg, arena, child.id, cx, cy, em, attrs);
            }
        },

        ArenaBoxKind::VBox { children } => {
            for child in arena.children(*children) {
                let cx = x + child.dx * em;
                let cy = y - child.dy * em;
                emit_box_arena(svg, arena, child.id, cx, cy, em, attrs);
            }
        },

        ArenaBoxKind::Rule { thickness } => {
            let th_px = thickness * em;
            let w_px = layout.width * em;
            // A zero-area rule renders nothing; skip it (keeps parity with the
            // legacy emitter and avoids emitting invisible struts).
            if w_px != 0.0 && th_px != 0.0 {
                let ry = y - layout.height * em;
                svg.push_str(r#"<rect x=""#);
                push_f3(svg, x);
                svg.push_str(r#"" y=""#);
                push_f3(svg, ry);
                svg.push_str(r#"" width=""#);
                push_f3(svg, w_px);
                svg.push_str(r#"" height=""#);
                push_f3(svg, th_px);
                svg.push_str(r#"" fill=""#);
                attrs.push_fg_color(svg);
                svg.push_str(r#""/>"#);
            }
        },

        ArenaBoxKind::Kern => {
            // Invisible — no output
        },

        ArenaBoxKind::Delimiter {
            ch,
            target_height,
            scale,
            ..
        } => {
            let glyph_scale = delimiter_glyph_scale(*scale);
            // See the heap `BoxKind::Delimiter` arm: √ uses the synthetic path here.
            if *ch == '\u{221A}' {
                let tx = x;
                let ty = y - layout.height * em;
                let path = super::layout::radical_delim_path(layout.width, *target_height);
                svg.push_str(r#"<g transform="translate("#);
                push_f3(svg, tx);
                svg.push(',');
                push_f3(svg, ty);
                svg.push_str(r#") scale("#);
                push_f3(svg, em);
                let fill_path = path.strip_prefix("F:").unwrap_or(&path);
                svg.push_str(r#")"><path d=""#);
                push_xml_escaped(svg, fill_path);
                svg.push_str(r#"" fill=""#);
                attrs.push_fg_color(svg);
                svg.push_str(r#"" stroke="none"/></g>"#);
            } else if let Some(dp) =
                super::delimiter_paths::delimiter_path(*ch, *target_height / glyph_scale, 1.0)
            {
                let tx = x;
                let ty = y - layout.height * em;
                svg.push_str(r#"<g transform="translate("#);
                push_f3(svg, tx);
                svg.push(',');
                push_f3(svg, ty);
                svg.push_str(r#") scale("#);
                push_f3(svg, em * glyph_scale);
                // "F:" prefix indicates a filled path (parens, braces)
                if let Some(fill_path) = dp.path_data.strip_prefix("F:") {
                    svg.push_str(r#")"><path d=""#);
                    push_xml_escaped(svg, fill_path);
                    svg.push_str(r#"" fill=""#);
                    attrs.push_fg_color(svg);
                    svg.push_str(r#"" stroke="none"/></g>"#);
                } else {
                    svg.push_str(r#")"><path d=""#);
                    push_xml_escaped(svg, &dp.path_data);
                    svg.push_str(r#"" stroke=""#);
                    attrs.push_fg_color(svg);
                    svg.push_str(r#"" stroke-width=""#);
                    push_f3(svg, dp.stroke_width);
                    svg.push_str(
                        r#"" fill="none" stroke-linecap="round" stroke-linejoin="round"/></g>"#,
                    );
                }
            } else {
                // Fallback: the font glyph as `<text>` at the delimiter's height.
                push_delimiter_text(
                    svg,
                    *ch,
                    x,
                    y,
                    (layout.width, layout.height, layout.depth),
                    em,
                    target_height * em,
                    attrs,
                );
            }
        },

        ArenaBoxKind::SvgPath(path) => {
            let tx = x;
            let ty = y - layout.height * em;
            svg.push_str(r#"<g transform="translate("#);
            push_f3(svg, tx);
            svg.push(',');
            push_f3(svg, ty);
            svg.push_str(r#") scale("#);
            push_f3(svg, em);
            // "F:" prefix indicates a filled path (KaTeX-style accents)
            if let Some(fill_path) = path.strip_prefix("F:") {
                svg.push_str(r#")"><path d=""#);
                push_xml_escaped(svg, fill_path);
                svg.push_str(r#"" fill=""#);
                attrs.push_fg_color(svg);
                svg.push_str(r#"" stroke="none"/></g>"#);
            } else {
                svg.push_str(r#")"><path d=""#);
                push_xml_escaped(svg, path);
                svg.push_str(r#"" stroke=""#);
                attrs.push_fg_color(svg);
                svg.push_str(r#"" stroke-width="0.04" fill="none"/></g>"#);
            }
        },

        ArenaBoxKind::Color { color, child } => {
            let color_attrs = EscapedAttrs {
                font_family: attrs.font_family,
                font_family_preescaped: attrs.font_family_preescaped,
                fg_color: color,
                fg_color_preescaped: !xml_chars::needs_xml_sanitization(color),
            };
            svg.push_str(r#"<g fill=""#);
            push_xml_escaped(svg, color);
            svg.push_str(r#"" stroke=""#);
            push_xml_escaped(svg, color);
            svg.push_str(r#"">"#);
            // Color child is rendered at same position (no dx/dy offset)
            emit_box_arena(svg, arena, *child, x, y, em, &color_attrs);
            svg.push_str("</g>");
        },

        ArenaBoxKind::Phantom => {
            // Invisible — takes space but doesn't render
        },

        ArenaBoxKind::Boxed {
            child,
            padding,
            bg_color,
            border_color,
            framed,
        } => {
            let extent = (layout.width, layout.height, layout.depth);
            let colors = (bg_color.as_deref(), border_color.as_deref(), *framed);
            push_box(svg, (x, y), extent, em, colors, attrs.fg_color);

            // Content — arena version stores child without position offset,
            // so we must apply padding here (heap version stored dx=padding in PositionedBox)
            emit_box_arena(svg, arena, *child, x + padding * em, y, em, attrs);
        },
        ArenaBoxKind::Reflected { child } => {
            open_reflected_group(svg, x + layout.width * em);
            emit_box_arena(svg, arena, *child, 0.0, y, em, attrs);
            svg.push_str("</g>");
        },
    }
}

/// The background and frame of a `Boxed` node of the given width, height and
/// depth (em) at `(x, y)`. The frame is inside the box.
pub(super) fn push_box(
    svg: &mut impl SvgSink,
    (x, y): (f64, f64),
    (width, height, depth): (f64, f64, f64),
    em: f64,
    (background, border, framed): (Option<&str>, Option<&str>, bool),
    fg_color: &str,
) {
    if !framed && background.is_none() {
        return;
    }
    let stroke = super::layout::BOX_RULE_EM * em;
    let inset = if framed { stroke / 2.0 } else { 0.0 };
    svg.push_str(r#"<rect x=""#);
    push_f3(svg, x + inset);
    svg.push_str(r#"" y=""#);
    push_f3(svg, y - height * em + inset);
    svg.push_str(r#"" width=""#);
    push_f3(svg, width * em - 2.0 * inset);
    svg.push_str(r#"" height=""#);
    push_f3(svg, (height + depth) * em - 2.0 * inset);
    if framed {
        svg.push_str(r#"" stroke=""#);
        push_xml_escaped(svg, border.unwrap_or(fg_color));
    }
    svg.push_str(r#"" fill=""#);
    push_xml_escaped(svg, background.unwrap_or("none"));
    if framed {
        svg.push_str(r#"" stroke-width=""#);
        push_f3(svg, stroke);
    }
    svg.push_str(r#""/>"#);
}

/// Write an XML-escaped character directly to the buffer (zero allocation).
pub(crate) fn write_escaped_char(out: &mut impl SvgSink, ch: char) {
    let ch = if xml_chars::is_xml_char(ch) {
        ch
    } else {
        '\u{FFFD}'
    };
    match ch {
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '&' => out.push_str("&amp;"),
        '"' => out.push_str("&quot;"),
        '\'' => out.push_str("&apos;"),
        _ => out.push(ch),
    }
}

/// The font size a delimiter's glyph is chosen at, for the built-in paths:
/// drawn at `target_height / scale` and magnified, as the outline emitters
/// magnify the chosen variant. Non-finite or non-positive values mean 1.
fn delimiter_glyph_scale(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// A delimiter drawn as a `<text>` glyph at `font_size`, for characters with
/// no built-in path (the text SVG cannot embed MATH-table variants).
///
/// The glyph's ink is centered on the delimiter box, which the layout centers
/// on the math axis, and the glyph is squeezed horizontally into the box when
/// the scaled base glyph would be wider than the variant or assembly the
/// layout reserved room for (`\Bigg\uparrow` is a 0.5em-wide assembly, but
/// its base glyph at 3em is 1.5em wide).
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn push_delimiter_text(
    svg: &mut impl SvgSink,
    ch: char,
    x: f64,
    y: f64,
    (width, height, depth): (f64, f64, f64),
    em: f64,
    font_size: f64,
    attrs: &EscapedAttrs<'_>,
) {
    let m = super::metrics::glyph_metrics(ch);
    let box_center = (height - depth) / 2.0 * em;
    let glyph_center = (m.height - m.depth) / 2.0 * font_size;
    let y = y - (box_center - glyph_center);
    let natural_width = m.width * font_size;
    let squeeze = if natural_width > 0.0 {
        width * em / natural_width
    } else {
        1.0
    };
    if squeeze < 0.99 {
        svg.push_str(r#"<text transform="translate("#);
        push_f3(svg, x);
        svg.push(',');
        push_f3(svg, y);
        svg.push_str(") scale(");
        push_f3(svg, squeeze);
        svg.push_str(r#",1)""#);
    } else {
        svg.push_str(r#"<text x=""#);
        push_f3(svg, x);
        svg.push_str(r#"" y=""#);
        push_f3(svg, y);
        svg.push('"');
    }
    svg.push_str(r#" font-size=""#);
    push_f3(svg, font_size);
    svg.push_str(r#"" font-family=""#);
    attrs.push_font_family(svg);
    svg.push_str(r#"" fill=""#);
    attrs.push_fg_color(svg);
    svg.push_str(r#"">"#);
    write_escaped_char(svg, ch);
    svg.push_str("</text>");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_escape_repairs_xml_controls() {
        assert!(!xml_chars::is_xml_char('\u{13}'));
        assert!(!xml_chars::is_xml_char('\u{FFFF}'));
        assert!(xml_chars::needs_xml_sanitization("red\u{13}\u{FFFF}&"));
        let mut output = String::new();
        push_xml_escaped(&mut output, "red\u{13}\u{FFFF}&");
        assert_eq!(output, "red\u{FFFD}\u{FFFD}&amp;");
    }

    #[test]
    fn preescaped_attrs_borrow_clean_values_and_repair_sensitive_values() {
        let attrs = EscapedAttrs::new("serif", "A&B\u{13}");
        assert!(attrs.font_family_preescaped);
        let mut output = String::new();
        attrs.push_fg_color(&mut output);
        assert_eq!(output, "A&amp;B\u{FFFD}");
    }
    use crate::ast::*;
    use crate::render::layout::{PositionedBox, layout_expr};
    use crate::render::style::MathStyle;

    fn render(latex_nodes: Vec<MathNode>) -> String {
        let expr = MathExpr::inline(latex_nodes);
        let options = RenderOptions::default();
        let root = layout_expr(&expr, MathStyle::Text, &options).unwrap();
        emit_svg(&root, &options).unwrap()
    }

    #[test]
    fn simple_number_svg() {
        let svg = render(vec![MathNode::Number("42".into())]);
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains("<text"));
        assert!(svg.contains("4"));
        assert!(svg.contains("2"));
    }

    #[test]
    fn fraction_has_rect() {
        let svg = render(vec![MathNode::Fraction {
            kind: FractionKind::Normal,
            num: Box::new(MathNode::Number("1".into())),
            den: Box::new(MathNode::Number("2".into())),
            thickness: None,
        }]);
        assert!(svg.contains("<rect")); // fraction bar
    }

    #[test]
    fn xml_escaping() {
        let svg = render(vec![MathNode::Symbol(SymbolKind::Relation, "<".into())]);
        assert!(svg.contains("&lt;"));
    }

    #[test]
    fn svg_has_viewbox() {
        let svg = render(vec![MathNode::Number("1".into())]);
        assert!(svg.contains("viewBox"));
        assert!(svg.contains("xmlns"));
    }

    fn render_display(latex_nodes: Vec<MathNode>) -> String {
        let expr = MathExpr::block(latex_nodes);
        let options = RenderOptions::default();
        let root = layout_expr(&expr, MathStyle::Display, &options).unwrap();
        emit_svg(&root, &options).unwrap()
    }

    #[test]
    fn superscript_svg() {
        let svg = render(vec![MathNode::Superscript {
            base: Box::new(MathNode::Identifier("x".into())),
            sup: Box::new(MathNode::Number("2".into())),
        }]);
        assert!(svg.contains("<text"));
        assert!(svg.contains("x"));
        assert!(svg.contains("2"));
        // Superscript should have smaller font size (script size ≈ 11.2px,
        // minimized from "11.200").
        assert!(
            svg.contains("font-size=\"11.2\""),
            "superscript should use script-size font"
        );
    }

    #[test]
    fn subscript_svg() {
        let svg = render(vec![MathNode::Subscript {
            base: Box::new(MathNode::Identifier("x".into())),
            sub: Box::new(MathNode::Identifier("i".into())),
        }]);
        assert!(svg.contains("<text"));
        assert!(svg.contains("x"));
    }

    #[test]
    fn sqrt_svg_has_path_and_rule() {
        let svg = render(vec![MathNode::Sqrt(Box::new(MathNode::Identifier(
            "x".into(),
        )))]);
        assert!(
            svg.contains("<path") || svg.contains("<rect"),
            "sqrt should have path (radical) or rect (vinculum)"
        );
    }

    #[test]
    fn boxed_svg_has_border_rect() {
        let svg = render(vec![MathNode::Boxed {
            content: Box::new(MathNode::Identifier("x".into())),
            bg_color: None,
            border_color: None,
            shape: crate::ast::BoxShape::Auto,
        }]);
        assert!(
            svg.contains("stroke="),
            "boxed should have a stroked border rect"
        );
        assert!(svg.contains("<rect"), "boxed should contain rect element");
        // Plain boxed should have fill="none"
        assert!(
            svg.contains(r#"fill="none""#),
            "plain boxed should have fill=none"
        );
    }

    #[test]
    fn colorbox_svg_has_bg_fill() {
        let svg = render(vec![MathNode::Boxed {
            content: Box::new(MathNode::Identifier("B".into())),
            bg_color: Some("teal".into()),
            border_color: None,
            shape: crate::ast::BoxShape::Auto,
        }]);
        assert!(
            svg.contains("<rect"),
            "colorbox should contain rect element"
        );
        assert!(
            svg.contains(r#"fill="teal""#),
            "colorbox should have fill=teal, got: {svg}"
        );
    }

    #[test]
    fn fcolorbox_svg_has_bg_and_border() {
        let svg = render(vec![MathNode::Boxed {
            content: Box::new(MathNode::Identifier("C".into())),
            bg_color: Some("red".into()),
            border_color: Some("blue".into()),
            shape: crate::ast::BoxShape::Auto,
        }]);
        assert!(
            svg.contains("<rect"),
            "fcolorbox should contain rect element"
        );
        assert!(
            svg.contains(r#"fill="red""#),
            "fcolorbox should have fill=red, got: {svg}"
        );
        assert!(
            svg.contains(r#"stroke="blue""#),
            "fcolorbox should have stroke=blue, got: {svg}"
        );
    }

    #[test]
    fn phantom_svg_no_visible_content() {
        let svg = render(vec![MathNode::Phantom(
            Box::new(MathNode::Identifier("x".into())),
            PhantomKind::Full,
        )]);
        // Phantom should NOT contain any text elements for its content
        assert!(
            !svg.contains("<text"),
            "phantom should not render visible text"
        );
    }

    #[test]
    fn cancel_svg_has_path() {
        let svg = render(vec![MathNode::Cancel {
            stroke: crate::ast::StrokeKind::Forward,
            content: Box::new(MathNode::Identifier("x".into())),
        }]);
        assert!(
            svg.contains("<path"),
            "cancel should produce an SVG path for the strike line"
        );
    }

    #[test]
    fn color_group_svg() {
        // Build a Color node directly via layout
        let options = RenderOptions::default();
        let child_layout = layout_expr(
            &MathExpr::inline(vec![MathNode::Identifier("x".into())]),
            MathStyle::Text,
            &options,
        )
        .unwrap();
        // Manually construct a color box
        let color_box = LayoutBox {
            width: child_layout.width,
            height: child_layout.height,
            depth: child_layout.depth,
            kind: BoxKind::Color {
                color: "red".into(),
                child: Box::new(PositionedBox::new(0.0, 0.0, child_layout)),
            },
        };
        let svg = emit_svg(&color_box, &options).unwrap();
        assert!(svg.contains("fill=\"red\""), "color group should set fill");
        assert!(
            svg.contains("stroke=\"red\""),
            "color group should set stroke"
        );
    }

    #[test]
    fn kern_svg_no_output() {
        let options = RenderOptions::default();
        let kern_box = LayoutBox {
            width: 0.5,
            height: 0.0,
            depth: 0.0,
            kind: BoxKind::Kern,
        };
        let svg = emit_svg(&kern_box, &options).unwrap();
        // Kern should only produce the svg wrapper, no content elements
        assert!(!svg.contains("<text"), "kern should not produce text");
        assert!(!svg.contains("<rect"), "kern should not produce rect");
    }

    #[test]
    fn delimiter_svg() {
        let svg = render(vec![MathNode::Fenced {
            open: "(".into(),
            close: ")".into(),
            content: vec![crate::ast::FencedItem::Element(MathNode::Identifier(
                "x".into(),
            ))],
        }]);
        assert!(
            svg.contains("<text"),
            "fenced should produce text for delimiters"
        );
        assert!(
            svg.contains("(") || svg.contains("&#40;"),
            "should contain open paren"
        );
    }

    #[test]
    fn tall_delimiter_uses_path() {
        // A nested fraction creates tall content, forcing delimiters to use SVG paths
        let svg = render(vec![MathNode::Fenced {
            open: "(".into(),
            close: ")".into(),
            content: vec![crate::ast::FencedItem::Element(MathNode::Fraction {
                kind: FractionKind::Normal,
                num: Box::new(MathNode::Fraction {
                    kind: FractionKind::Normal,
                    num: Box::new(MathNode::Number("1".into())),
                    den: Box::new(MathNode::Number("2".into())),
                    thickness: None,
                }),
                den: Box::new(MathNode::Number("3".into())),
                thickness: None,
            })],
        }]);
        // Tall delimiters should use <path> instead of <text> for the parens
        assert!(
            svg.contains("<path"),
            "tall delimiters should use SVG path rendering: {svg}"
        );
        // Filled paths use fill="currentColor", stroked paths use stroke-linecap
        assert!(
            svg.contains("fill=\"currentColor\"") || svg.contains("stroke-linecap=\"round\""),
            "delimiter paths should be filled or have round linecap: {svg}"
        );
    }

    #[test]
    fn display_mode_fraction_svg() {
        let svg = render_display(vec![MathNode::Fraction {
            kind: FractionKind::Normal,
            num: Box::new(MathNode::Number("1".into())),
            den: Box::new(MathNode::Number("2".into())),
            thickness: None,
        }]);
        assert!(svg.contains("<rect"), "display fraction should have bar");
        assert!(svg.contains("1"));
        assert!(svg.contains("2"));
    }

    #[test]
    fn custom_options_color() {
        let expr = MathExpr::inline(vec![MathNode::Number("5".into())]);
        let options = RenderOptions {
            fg_color: "#ff0000".into(),
            ..RenderOptions::default()
        };
        let root = layout_expr(&expr, MathStyle::Text, &options).unwrap();
        let svg = emit_svg(&root, &options).unwrap();
        assert!(svg.contains("#ff0000"), "custom color should appear in SVG");
    }

    #[test]
    fn custom_options_font_family() {
        let expr = MathExpr::inline(vec![MathNode::Number("5".into())]);
        let options = RenderOptions {
            font_family: "monospace".into(),
            ..RenderOptions::default()
        };
        let root = layout_expr(&expr, MathStyle::Text, &options).unwrap();
        let svg = emit_svg(&root, &options).unwrap();
        assert!(
            svg.contains("monospace"),
            "custom font family should appear in SVG"
        );
    }

    #[test]
    fn multiple_xml_special_chars() {
        let svg = render(vec![MathNode::Symbol(SymbolKind::Relation, "&".into())]);
        assert!(svg.contains("&amp;"), "& should be escaped");
    }

    #[test]
    fn svg_vertical_align() {
        let svg = render(vec![MathNode::Subscript {
            base: Box::new(MathNode::Identifier("x".into())),
            sub: Box::new(MathNode::Number("2".into())),
        }]);
        assert!(
            svg.contains("vertical-align"),
            "SVG should have vertical-align for inline"
        );
    }

    #[test]
    fn text_node_svg() {
        let svg = render(vec![MathNode::Text(
            crate::ast::TextStyle::Normal,
            "hello".into(),
        )]);
        assert!(svg.contains("h"));
        assert!(svg.contains("e"));
        assert!(svg.contains("l"));
        assert!(svg.contains("o"));
    }

    #[test]
    fn nary_sum_svg() {
        let svg = render_display(vec![MathNode::Nary {
            op: '∑',
            sub: Some(Box::new(MathNode::Identifier("i".into()))),
            sup: Some(Box::new(MathNode::Identifier("n".into()))),
            body: Box::new(MathNode::Identifier("x".into())),
            limits: crate::ast::LimitStyle::Default,
        }]);
        assert!(svg.contains("<text"));
        // Should have multiple text elements (operator, limits, body)
        let text_count = svg.matches("<text").count();
        assert!(
            text_count >= 3,
            "nary should have at least 3 text elements, got {text_count}"
        );
    }

    #[test]
    fn arena_emit_matches_heap_simple() {
        use crate::reader::Reader;
        use crate::render::arena::LayoutArena;
        use crate::render::layout::LayoutBuilder;

        let config = crate::error::Config::default();
        let result = crate::reader::latex::LatexReader::parse_compact("x^2 + 1", &config).unwrap();
        let options = RenderOptions::default();

        // Heap path
        let heap_root = layout_expr(
            &result.expr.to_math_expr().unwrap(),
            MathStyle::Text,
            &options,
        )
        .unwrap();
        let heap_svg = emit_svg(&heap_root, &options).unwrap();

        // Arena path
        let mut arena = LayoutArena::new();
        let builder = LayoutBuilder::new(MathStyle::Text, &options);
        let arena_root = builder.layout(&mut arena, &result.expr).unwrap();
        let arena_svg = emit_svg_arena(&arena, arena_root, &options).unwrap();

        assert_eq!(heap_svg, arena_svg, "arena emit must match heap emit");
    }

    #[test]
    fn arena_emit_matches_heap_quadratic() {
        use crate::reader::Reader;
        use crate::render::arena::LayoutArena;
        use crate::render::layout::LayoutBuilder;

        let config = crate::error::Config::default();
        let result = crate::reader::latex::LatexReader::parse_compact(
            "x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}",
            &config,
        )
        .unwrap();
        let options = RenderOptions::default();

        let heap_root = layout_expr(
            &result.expr.to_math_expr().unwrap(),
            MathStyle::Display,
            &options,
        )
        .unwrap();
        let heap_svg = emit_svg(&heap_root, &options).unwrap();

        let mut arena = LayoutArena::new();
        let builder = LayoutBuilder::new(MathStyle::Display, &options);
        let arena_root = builder.layout(&mut arena, &result.expr).unwrap();
        let arena_svg = emit_svg_arena(&arena, arena_root, &options).unwrap();

        assert_eq!(heap_svg, arena_svg);
    }

    #[test]
    fn push_f3_handles_nan() {
        let mut buf = String::new();
        push_f3(&mut buf, f64::NAN);
        assert_eq!(buf, "0");
    }

    #[test]
    fn push_f3_handles_infinity() {
        let mut buf = String::new();
        push_f3(&mut buf, f64::INFINITY);
        assert_eq!(buf, "0");
    }

    #[test]
    fn push_f3_handles_neg_infinity() {
        let mut buf = String::new();
        push_f3(&mut buf, f64::NEG_INFINITY);
        assert_eq!(buf, "0");
    }

    #[test]
    fn push_f3_normal_values() {
        let mut buf = String::new();
        push_f3(&mut buf, 1.23456);
        assert_eq!(buf, "1.235");

        buf.clear();
        push_f3(&mut buf, -2.5);
        assert_eq!(buf, "-2.5");

        buf.clear();
        push_f3(&mut buf, 0.0);
        assert_eq!(buf, "0");
    }

    #[test]
    fn push_f3_minimizes_zeros() {
        // Trailing zeros trimmed, redundant leading zero stripped.
        let cases = [
            (16.0_f64, "16"),
            (16.5, "16.5"),
            (0.04, ".04"),
            (0.5, ".5"),
            (-0.384, "-.384"),
            (0.004, ".004"),
            (12.34, "12.34"),
        ];
        for (v, expected) in cases {
            let mut buf = String::new();
            push_f3(&mut buf, v);
            assert_eq!(buf, expected, "push_f3({v})");
        }
    }

    #[test]
    fn attribute_coordinate_edges() {
        for (value, expected) in [
            (-0.0, "0"),
            (-f64::MIN_POSITIVE, "0"),
            (0.0005_f64.next_down(), "0"),
            (0.0005, ".001"),
            (0.0625_f64.next_down(), ".062"),
            (-0.0625, "-.063"),
            (9.9995, "10"),
            (f64::MAX, "18446744073709551.615"),
            (f64::MIN, "-18446744073709551.615"),
        ] {
            let mut out = String::new();
            push_f3(&mut out, value);
            assert_eq!(out, expected, "{value:?}");
        }
    }

    #[test]
    fn scaled_rounding_matches_round_across_fast_path_boundary() {
        for boundary in [0.5, 1.5, 1023.5, f64::from(u32::MAX) / 2.0, u64::MAX as f64] {
            for value in [boundary.next_down(), boundary, boundary.next_up()] {
                assert_eq!(rounded_magnitude(value), value.round() as u64, "{value:?}");
            }
        }
    }

    #[test]
    fn push_f3_large_values_no_overflow() {
        // Values large enough to overflow u64 when multiplied by 1000
        let mut buf = String::new();
        push_f3(&mut buf, 1e16);
        // Should produce a valid number, not corrupt output
        let parsed: f64 = buf.parse().expect("should be a valid number");
        assert!(parsed > 0.0, "should be positive");

        buf.clear();
        push_f3(&mut buf, 1e18);
        let parsed: f64 = buf.parse().expect("should be a valid number");
        assert!(parsed > 0.0, "should be positive");
    }
}
