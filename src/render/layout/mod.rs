//! Layout engine: converts an expression into positioned layout boxes,
//! applying TeX's typesetting rules.
//!
//! # Trust precondition
//!
//! [`layout_expr`] and [`LayoutBuilder::layout`] check the expression's depth
//! (and a compact expression's handles) before laying it out. The boxes they
//! return, and the [`LayoutArena`](super::arena::LayoutArena) that holds
//! them, are trusted by the emitters: see [`super::arena`] and
//! [`super::emit`]. This module is a low-level, unstable interface; prefer
//! [`prepare_render`](crate::prepare_render) and the `render_to_*`
//! functions (see [Limits and resources](https://github.com/DevExzh/mathema/blob/main/docs/limits.md#application-built-asts)).

use super::RenderOptions;
use super::fonts_registry::{self, FontId};
use super::glyph_fallback;
use super::glyph_variants;
use super::math_table;
use super::metrics::{self, GlyphMetrics};
use super::params::TexParams;
use super::spacing::{self, AtomType};
use super::style::MathStyle;
use crate::ast::arena::{AstArena, RuleDashes};
use crate::ast::compact::{CompactExpr, CompactNode, NodeId, NodeSpan, StrId};
/// Layout engine: converts MathExpr → LayoutBox tree.
/// Applies TeX typesetting rules for positioning.
use crate::ast::*;
use smallvec::SmallVec;

mod accent;
mod array;
mod fraction;
mod limits;
mod operator;
mod radical;
mod scripts;
mod stretchy;
mod styled;
#[cfg(test)]
mod tests;

use accent::*;
use array::*;
use fraction::*;
use limits::*;
use operator::*;
use radical::*;
use scripts::*;
use stretchy::*;
pub(super) use styled::BOX_RULE_EM;
use styled::*;

/// A positioned layout box in the rendering tree.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct LayoutBox {
    pub width: f64,
    pub height: f64, // above baseline
    pub depth: f64,  // below baseline
    pub kind: BoxKind,
}

/// The content of a layout box.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum BoxKind {
    /// A single glyph character. `font` selects the embedded face it is drawn
    /// from (`FontId::Math` for ordinary math; a Latin Modern text face for
    /// `\mathrm`/`\mathbf`/`\mathsf`/`\mathtt` style glyphs).
    #[non_exhaustive]
    Glyph {
        ch: char,
        size: f64,
        italic: bool,
        font: FontId,
    },
    /// Horizontal box: children laid out left to right.
    #[non_exhaustive]
    HBox { children: Vec<PositionedBox> },
    /// Vertical box: children stacked top to bottom.
    #[non_exhaustive]
    VBox { children: Vec<PositionedBox> },
    /// A horizontal rule (fraction bar, vinculum).
    #[non_exhaustive]
    Rule { thickness: f64 },
    /// Invisible spacing.
    Kern,
    /// A stretchy delimiter `target_height` tall.
    ///
    /// `scale` is the font-size multiplier its MATH-table glyph is chosen at:
    /// the outline emitters pick the size variant (or assembly) for
    /// `target_height / scale` em and draw it `scale` times larger. It is 1
    /// for `\left`/`\right` delimiters and radicals; a `\big` delimiter at
    /// `\Huge` keeps the variant it has at normal size.
    #[non_exhaustive]
    Delimiter {
        ch: char,
        target_height: f64,
        scale: f64,
    },
    /// SVG path data (radical signs, cancel lines).
    SvgPath(String),
    /// Color wrapper.
    #[non_exhaustive]
    Color {
        color: String,
        child: Box<PositionedBox>,
    },
    /// Invisible placeholder (takes space but doesn't render).
    Phantom,
    /// Box with border.
    #[non_exhaustive]
    Boxed {
        child: Box<PositionedBox>,
        padding: f64,
        bg_color: Option<String>,
        border_color: Option<String>,
        /// Whether a frame is drawn inside the box's edge.
        framed: bool,
    },
    /// Child reflected horizontally around its centerline.
    #[non_exhaustive]
    Reflected { child: Box<PositionedBox> },
    /// A run of text characters rendered as a single `<text>` element.
    #[non_exhaustive]
    TextRun {
        text: String,
        size: f64,
        italic: bool,
        text_style: Option<TextStyle>,
    },
}

impl BoxKind {
    /// A [`BoxKind::Glyph`] with these fields.
    #[must_use]
    pub fn glyph(ch: char, size: f64, italic: bool, font: FontId) -> Self {
        Self::Glyph {
            ch,
            size,
            italic,
            font,
        }
    }

    /// A [`BoxKind::HBox`] with these fields.
    #[must_use]
    pub fn h_box(children: Vec<PositionedBox>) -> Self {
        Self::HBox { children }
    }

    /// A [`BoxKind::VBox`] with these fields.
    #[must_use]
    pub fn v_box(children: Vec<PositionedBox>) -> Self {
        Self::VBox { children }
    }

    /// A [`BoxKind::Rule`] with these fields.
    #[must_use]
    pub fn rule(thickness: f64) -> Self {
        Self::Rule { thickness }
    }

    /// A [`BoxKind::Delimiter`] with these fields.
    #[must_use]
    pub fn delimiter(ch: char, target_height: f64, scale: f64) -> Self {
        Self::Delimiter {
            ch,
            target_height,
            scale,
        }
    }

    /// A [`BoxKind::Color`] with these fields.
    #[must_use]
    pub fn color(color: String, child: Box<PositionedBox>) -> Self {
        Self::Color { color, child }
    }

    /// A [`BoxKind::Boxed`] with these fields.
    #[must_use]
    pub fn boxed(
        child: Box<PositionedBox>,
        padding: f64,
        bg_color: Option<String>,
        border_color: Option<String>,
        framed: bool,
    ) -> Self {
        Self::Boxed {
            child,
            padding,
            bg_color,
            border_color,
            framed,
        }
    }

    /// A [`BoxKind::Reflected`] with these fields.
    #[must_use]
    pub fn reflected(child: Box<PositionedBox>) -> Self {
        Self::Reflected { child }
    }

    /// A [`BoxKind::TextRun`] with these fields.
    #[must_use]
    pub fn text_run(text: String, size: f64, italic: bool, text_style: Option<TextStyle>) -> Self {
        Self::TextRun {
            text,
            size,
            italic,
            text_style,
        }
    }
}

/// A box with an offset from its parent's reference point.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct PositionedBox {
    pub dx: f64,
    pub dy: f64, // positive = up from baseline
    pub layout: LayoutBox,
}

impl PositionedBox {
    #[inline]
    pub fn new(dx: f64, dy: f64, layout: LayoutBox) -> Self {
        Self { dx, dy, layout }
    }

    #[inline]
    pub fn at_origin(layout: LayoutBox) -> Self {
        Self {
            dx: 0.0,
            dy: 0.0,
            layout,
        }
    }
}

impl LayoutBox {
    fn with_color(self, color: &str) -> Self {
        Self {
            width: self.width,
            height: self.height,
            depth: self.depth,
            kind: BoxKind::Color {
                color: color.to_owned(),
                child: Box::new(PositionedBox::at_origin(self)),
            },
        }
    }

    #[inline]
    pub fn kern(width: f64) -> Self {
        Self {
            width,
            height: 0.0,
            depth: 0.0,
            kind: BoxKind::Kern,
        }
    }

    #[inline]
    pub fn rule(width: f64, thickness: f64) -> Self {
        Self {
            width,
            height: thickness / 2.0,
            depth: thickness / 2.0,
            kind: BoxKind::Rule { thickness },
        }
    }

    #[inline]
    fn glyph(ch: char, size: f64, italic: bool) -> Self {
        Self::glyph_font(ch, size, italic, FontId::Math)
    }

    /// Build a glyph box drawn from a specific embedded face.
    ///
    /// For `FontId::Math` this matches [`LayoutBox::glyph`]; for a Latin Modern
    /// text face the advance/bbox metrics come from that face so layout
    /// positions line up with the drawn outlines.
    #[inline]
    fn glyph_font(ch: char, size: f64, italic: bool, font: FontId) -> Self {
        if is_invisible_char(ch) {
            return Self {
                width: 0.0,
                height: 0.0,
                depth: 0.0,
                kind: BoxKind::Kern,
            };
        }
        if glyph_fallback::needs_fallback(ch, font)
            && let Some(b) = Self::fallback_glyph(ch, size, italic)
        {
            return b;
        }
        let m = if font.is_math() {
            if italic {
                metrics::glyph_metrics(ch)
            } else {
                metrics::glyph_metrics_upright(ch)
            }
        } else {
            fonts_registry::text_metrics(ch, italic, font)
        };
        Self {
            width: m.advance() * size,
            height: m.height * size,
            depth: m.depth * size,
            kind: BoxKind::Glyph {
                ch,
                size,
                italic,
                font,
            },
        }
    }

    #[inline]
    fn glyph_with_metrics(ch: char, m: GlyphMetrics, size: f64, font: FontId) -> Self {
        if glyph_fallback::needs_fallback(ch, FontId::Math)
            && let Some(b) = Self::fallback_glyph(ch, size, false)
        {
            return b;
        }
        Self {
            width: m.advance() * size,
            height: m.height * size,
            depth: m.depth * size,
            kind: BoxKind::Glyph {
                ch,
                size,
                italic: false,
                font,
            },
        }
    }

    /// Box for a character no embedded face can draw (see
    /// [`glyph_fallback::resolve`]): a substitute glyph, the glyph from a
    /// Latin Modern text face, or a recipe outline (`SvgPath`, drawn
    /// identically by every backend). `None` = notdef: keep the plain glyph box
    /// so SVG emits `<text>` and raster draws a hollow box.
    #[cold]
    fn fallback_glyph(ch: char, size: f64, italic: bool) -> Option<Self> {
        Some(match glyph_fallback::resolve(ch, italic) {
            glyph_fallback::Resolution::Substitute(sub) => {
                Self::glyph_font(sub, size, italic, FontId::Math)
            },
            glyph_fallback::Resolution::TextFace(font) => Self::glyph_font(ch, size, italic, font),
            glyph_fallback::Resolution::Recipe => {
                let s = glyph_fallback::glyph_shape(ch, size);
                Self {
                    width: s.width,
                    height: s.height,
                    depth: s.depth,
                    kind: BoxKind::SvgPath(s.path),
                }
            },
            glyph_fallback::Resolution::Notdef => return None,
        })
    }
}

/// Returns true for math "invisible" operators and zero-width formatting
/// characters. These must occupy no space and draw no glyph (otherwise they
/// render as missing-glyph "tofu" boxes). Covers ApplyFunction, InvisibleTimes,
/// InvisibleComma/Separator, InvisiblePlus, and the common zero-width controls.
#[inline]
fn is_invisible_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{2061}' | '\u{2062}' | '\u{2063}' | '\u{2064}' // function application / invisible ops
            | '\u{200B}' | '\u{200C}' | '\u{200D}'        // ZWSP, ZWNJ, ZWJ
            | '\u{2060}' | '\u{FEFF}' // word joiner, ZWNBSP
    )
}

/// Returns true for characters that should be vertically centered on the math axis
/// (e.g. \cdots, \ddots) rather than placed at the baseline.
#[inline]
fn is_axis_centered_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{22EF}' | '\u{22F1}' |  // ⋯ (cdots), ⋱ (ddots)
        '\u{22EE}' |                // ⋮ (vdots)
        '\u{22F0}' // ⋰ (iddots / reverse ddots)
    )
}

/// Determine whether a single character should be rendered italic in math mode.
/// Per TeX convention:
/// - Latin letters (a-z, A-Z) used as identifiers → italic
/// - Greek lowercase (α-ω and variants like ϵ, ϑ, ϰ, ϕ, ϱ, ϖ) → italic
/// - Greek uppercase (Γ, Δ, ..., Ω) → upright
/// - Digits, operators, symbols → upright
#[inline]
fn is_math_italic_char(ch: char) -> bool {
    match ch {
        'a'..='z' | 'A'..='Z' => true,
        // Greek lowercase: U+03B1 (α) to U+03C9 (ω)
        '\u{03B1}'..='\u{03C9}' => true,
        // Greek lowercase variants: ϵ ϑ ϰ ϕ ϱ ϖ
        '\u{03F5}' | '\u{03D1}' | '\u{03F0}' | '\u{03D5}' | '\u{03F1}' | '\u{03D6}' => true,
        _ => false,
    }
}

/// Map a character to its Mathematical Italic Unicode codepoint.
/// Returns `None` for non-mappable characters (digits, symbols, Greek uppercase).
#[inline]
pub(crate) fn math_italic_codepoint(ch: char) -> Option<char> {
    match ch {
        'A'..='Z' => char::from_u32(0x1D434 + (ch as u32 - b'A' as u32)),
        'h' => Some('\u{210E}'),
        'a'..='z' => char::from_u32(0x1D44E + (ch as u32 - b'a' as u32)),
        // Greek lowercase α-ρ → U+1D6FC-U+1D70C
        '\u{03B1}'..='\u{03C1}' => char::from_u32(0x1D6FC + (ch as u32 - 0x03B1)),
        // Greek ς (final sigma) → U+1D70D
        '\u{03C2}' => char::from_u32(0x1D70D),
        // Greek σ-ω → U+1D70E-U+1D714
        '\u{03C3}'..='\u{03C9}' => char::from_u32(0x1D70E + (ch as u32 - 0x03C3)),
        // Greek variants: ϵ ϑ ϰ ϕ ϱ ϖ
        '\u{03F5}' => char::from_u32(0x1D716), // ϵ → italic epsilon
        '\u{03D1}' => char::from_u32(0x1D717), // ϑ → italic theta
        '\u{03F0}' => char::from_u32(0x1D718), // ϰ → italic kappa
        '\u{03D5}' => char::from_u32(0x1D719), // ϕ → italic phi
        '\u{03F1}' => char::from_u32(0x1D71A), // ϱ → italic rho
        '\u{03D6}' => char::from_u32(0x1D71B), // ϖ → italic pi
        _ => None,
    }
}

/// The character, slant and font a math character is drawn with in a style of
/// the given size class. The designs for scripts are those of the character
/// that is drawn.
#[inline]
fn math_glyph(
    ch: char,
    italic: bool,
    size_class: usize,
    font_math_box: bool,
) -> (char, bool, FontId) {
    if size_class == 0 {
        if font_math_box
            && italic
            && let Some(drawn) = math_italic_codepoint(ch)
        {
            return (drawn, false, FontId::Math);
        }
        return (ch, italic, FontId::Math);
    }
    let drawn = match ch {
        // Slanted by the emitters in the text size.
        '\u{2202}' => '\u{1D715}',
        _ if italic => math_italic_codepoint(ch).unwrap_or(ch),
        _ => ch,
    };
    match fonts_registry::script_font(drawn, size_class) {
        Some(font) => (drawn, false, font),
        None => (ch, italic, FontId::Math),
    }
}

/// A roman run in a script, when the Math font has its characters in the designs
/// for scripts, which the text faces have not.
fn script_run(text: &str, italic: bool, font: FontId, style: MathStyle) -> Option<ScriptRun> {
    let class = style.size_class();
    if class == 0 || italic || !matches!(font, FontId::RomanRegular | FontId::RomanBold) {
        return None;
    }
    let mut run = None;
    let mut glyphs = SmallVec::new();
    for ch in text.chars() {
        if ch == ' ' {
            glyphs.push(None);
            continue;
        }
        let drawn = match font {
            FontId::RomanBold => crate::unicode::fonts::styled_char(ch, TextStyle::Bold)?,
            _ => ch,
        };
        run = Some(fonts_registry::script_font(drawn, class).filter(|_| ch.is_ascii_graphic())?);
        glyphs.push(Some(drawn));
    }
    Some(ScriptRun { font: run?, glyphs })
}

/// The characters of a run in a design for scripts, `None` for a space.
struct ScriptRun {
    font: FontId,
    glyphs: SmallVec<[Option<char>; 8]>,
}

/// The word space of Latin Modern Roman 7 and 5.
fn script_word_space(font: FontId) -> f64 {
    match font {
        FontId::MathScript => 0.385,
        _ => 0.472,
    }
}

fn is_prime(node: &MathNode) -> bool {
    matches!(node, MathNode::Symbol(SymbolKind::Ordinary, s) if s == "\u{2032}")
}

fn is_prime_c(ast: &AstArena, id: NodeId) -> bool {
    matches!(*ast.node(id), CompactNode::Symbol(SymbolKind::Ordinary, s) if ast.str_val(s) == "\u{2032}")
}

/// How much closer primes are in scripts: like those of the font's double prime.
fn prime_kern(style: MathStyle) -> f64 {
    match style.size_class() {
        0 => 0.0,
        1 => 0.167,
        _ => 0.189,
    }
}

/// The font of a large operator in a display, with its own glyph for most.
#[inline]
fn display_font(ch: char) -> FontId {
    if super::glyph_variants::is_large_op_char(ch) {
        FontId::MathDisplay
    } else {
        FontId::Math
    }
}

/// The space amsmath's `\colon` has on each side, in every style.
fn colon_space(size: f64) -> (f64, f64) {
    (2.0 / 18.0 * size, 6.0 / 18.0 * size)
}

/// Wrap a glyph LayoutBox so it is centered on the math axis.
/// The shift moves the glyph's vertical center to `axis_height * size`.
fn center_glyph_on_axis(glyph: LayoutBox, ctx: &LayoutCtx) -> LayoutBox {
    let size = ctx.size();
    let axis = ctx.params.axis_height * size;
    let glyph_center = (glyph.height - glyph.depth) / 2.0;
    let shift = axis - glyph_center;
    let glyph_w = glyph.width;
    let new_height = (glyph.height + shift).max(0.0);
    let new_depth = (glyph.depth - shift).max(0.0);
    LayoutBox {
        width: glyph_w,
        height: new_height,
        depth: new_depth,
        kind: BoxKind::HBox {
            children: vec![PositionedBox::new(0.0, shift, glyph)],
        },
    }
}

// BIG_OP_DISPLAY_SCALE removed: display-mode operators now use per-operator
// scale factors from metrics::display_op_scale() matching KaTeX Size2/Size1 ratios.

/// Matrix inter-column gap: LaTeX's `2 * \arraycolsep`, 10pt.
const MATRIX_COL_GAP_EM: f64 = 1.0;

/// LaTeX `\arraycolsep` (≈ 5pt at a 10pt size). Added on both sides of every
/// column in `array`-style tables, and used as half the inter-column gap.
const ARRAY_COLSEP_EM: f64 = 0.5;

/// Column gap within an rl-pair at alignment points in aligned environments.
/// KaTeX uses 0 for this gap (R→L boundary); we use a tiny value so content
/// doesn't collide.
const ALIGN_INTERNAL_GAP_EM: f64 = 0.0;

/// Column gap between rl-pairs in aligned environments (L→R boundary).
/// KaTeX uses 2 * arraycolsep = 10pt ≈ 1.0em; we use the same.
const ALIGN_PAIR_GAP_EM: f64 = 1.0;

/// TeX \scriptspace: 0.5pt at 10pt = 0.05em.
/// Added after super/subscripts per TeXBook Rule 18.
const SCRIPT_SPACE: f64 = 0.05;

/// Slant angle (degrees) applied to the Latin Modern Math `∂` (U+2202) glyph via
/// `skewX`. The bare LMMath outline is nearly upright, whereas MathJax renders
/// `∂` with the slight *forward* italic lean standard in math typography (top
/// leans right). A negative angle (same sign convention as the synthetic italic
/// shear) produces that forward lean. Centralized here so every raster/SVG
/// backend agrees (important for SVG↔PNG parity).
pub(crate) const PARTIAL_DESLANT_DEG: f32 = -8.0;

/// Italic correction (in absolute units) that the `width` of a glyph box
/// includes. A large operator in display style has that of its variant.
fn glyph_italic(ch: char, size: f64, italic: bool, font: FontId, width: f64) -> f64 {
    let m = fonts_registry::text_metrics(ch, italic, font);
    if (m.advance() * size - width).abs() > 1e-9 {
        return metrics::glyph_metrics_display(ch).italic * size;
    }
    m.italic * size
}

/// Extract the italic correction (in absolute units) for a base LayoutBox.
/// Returns a non-zero value only when the base is a single glyph.
#[inline]
fn italic_correction(base: &LayoutBox) -> f64 {
    match &base.kind {
        BoxKind::Glyph {
            ch,
            size,
            italic,
            font,
        } => glyph_italic(*ch, *size, *italic, *font, base.width),
        _ => 0.0,
    }
}

/// Scale factor of a `\tiny` … `\Huge` declaration (`SizeScale` index).
/// Like the writers, reads an index past the last one as `\Huge`.
fn size_scale_factor(idx: u8) -> f64 {
    let sizes = crate::ast::SIZE_SCALE_PER_MILLE;
    f64::from(sizes[usize::from(idx).min(sizes.len() - 1)]) / 1000.0
}

#[derive(Clone)]
struct LayoutCtx<'a> {
    style: MathStyle,
    params: TexParams,
    options: &'a RenderOptions,
    size_scale: f64,
    /// The size of ordinary text in points, for sizes in points.
    base_pt: f32,
    /// MathML can request the display branch while retaining script optical size.
    display_choice: bool,
    /// Use the OpenType glyph extents and script parameters of a TeX math box.
    font_math_box: bool,
    /// Inherited typography for a structured operator body. Explicit
    /// `Styled` descendants replace this face while composite descendants
    /// continue to pass it to their leaves.
    styled_face: Option<TextStyle>,
}

impl<'a> LayoutCtx<'a> {
    /// The size of the text a script is of, which TeX's `\scriptspace` and
    /// `\nulldelimiterspace` keep in scripts.
    fn text_size(&self) -> f64 {
        self.size() / self.style.size_multiplier()
    }

    fn size(&self) -> f64 {
        self.style.size_multiplier() * self.size_scale
    }

    fn with_style(&self, style: MathStyle) -> LayoutCtx<'a> {
        LayoutCtx {
            style,
            params: TexParams::for_size_class(style.size_class()),
            options: self.options,
            size_scale: self.size_scale,
            base_pt: self.base_pt,
            display_choice: false,
            font_math_box: self.font_math_box,
            styled_face: self.styled_face,
        }
    }

    fn with_math_box(&self) -> Self {
        let mut next = self.clone();
        next.font_math_box = true;
        next
    }

    fn with_styled_face(&self, style: TextStyle) -> LayoutCtx<'a> {
        let mut next = self.clone();
        next.styled_face = Some(style);
        next
    }

    /// For letters that are in their face already.
    fn without_styled_face(&self) -> LayoutCtx<'a> {
        let mut next = self.clone();
        next.styled_face = None;
        next
    }

    fn branch_style(&self) -> MathStyle {
        if self.display_choice {
            MathStyle::Display
        } else {
            self.style
        }
    }

    fn cramped(&self) -> Self {
        let mut next = self.with_style(self.style.cramped());
        next.display_choice = self.display_choice;
        next
    }

    fn with_switch(&self, marker: u8) -> LayoutCtx<'a> {
        let mut next = self.with_style(MathStyle::from_switch(marker));
        next.display_choice = MathStyle::marker_is_display(marker);
        next
    }
}

/// Lay out a heap expression, rejecting over-depth input before recursion.
pub fn layout_expr(
    expr: &MathExpr,
    style: MathStyle,
    options: &RenderOptions,
) -> crate::Result<LayoutBox> {
    validate_ast_depth(expr)?;
    Ok(layout_expr_validated(expr, style, options))
}

/// Render entry points have already checked the AST. A root is at depth
/// zero. Each descent to a child follows an edge counted by validation.
pub(super) fn layout_expr_validated(
    expr: &MathExpr,
    style: MathStyle,
    options: &RenderOptions,
) -> LayoutBox {
    let ctx = LayoutCtx {
        style,
        params: TexParams::for_size_class(style.size_class()),
        options,
        size_scale: 1.0,
        base_pt: crate::ast::attrs::base_size_pt(Some(&expr.meta)) as f32,
        display_choice: false,
        font_math_box: false,
        styled_face: None,
    };
    layout_row(&expr.nodes, &ctx)
}

fn layout_row(nodes: &[MathNode], ctx: &LayoutCtx) -> LayoutBox {
    layout_row_after(None, nodes, ctx)
}

/// A row that the atom `before` is before, in the same list but not drawn.
fn layout_row_after(before: Option<AtomType>, nodes: &[MathNode], ctx: &LayoutCtx) -> LayoutBox {
    if nodes.contains(&MathNode::LineBreak) {
        return layout_lines(nodes, ctx);
    }
    layout_row_segment(before, nodes, ctx)
}

/// A line is part of its row, so laying out a segment must not re-enter
/// the row dispatcher with another full row frame on the stack.
fn layout_row_segment(before: Option<AtomType>, nodes: &[MathNode], ctx: &LayoutCtx) -> LayoutBox {
    if nodes.is_empty() {
        return LayoutBox::kern(0.0);
    }

    let mut children = Vec::with_capacity(nodes.len() * 2);
    let mut cursor_x = 0.0;
    let mut prev_atom = before;
    let mut prev_multiple = false;
    let mut max_height: f64 = 0.0;
    let mut max_depth: f64 = 0.0;
    let mut current_ctx = ctx.clone();

    for (index, node) in nodes.iter().enumerate() {
        if let MathNode::StyleSwitch(style) = node {
            current_ctx = current_ctx.with_switch(*style);
            continue;
        }
        if let MathNode::SizeSwitch(idx) = node {
            current_ctx.size_scale = size_scale_factor(*idx);
            continue;
        }

        if let Some((before, gap, atom)) = spacing::leading_scripts_spacing_heap(
            &nodes[index..],
            prev_atom,
            current_ctx.branch_style(),
        ) {
            cursor_x += before * current_ctx.size();
            prev_multiple = false;
            prev_atom = Some(spacing::right_atom(node, atom, current_ctx.branch_style()));
            let MathNode::PreScripts {
                base,
                pre_sub,
                pre_sup,
            } = node
            else {
                unreachable!("leading scripts")
            };
            let layout = layout_prescripts(
                base,
                pre_sub,
                pre_sup,
                gap * current_ctx.size(),
                &current_ctx,
            );
            max_height = max_height.max(layout.height);
            max_depth = max_depth.max(layout.depth);
            let w = layout.width;
            children.push(PositionedBox::new(cursor_x, 0.0, layout));
            cursor_x += w;
            continue;
        }

        // Inter-atom spacing with TeXBook Ch.26 Bin reclassification
        if !spacing::is_space(node) {
            let raw_atom = spacing::first_atom(&nodes[index..], current_ctx.branch_style());
            let (adj_prev, adj_cur) = spacing::adjust_bin_context(prev_atom, Some(raw_atom));
            let cur_atom = adj_cur.unwrap(); // safe: we passed Some
            let multiple = current_ctx.params.quad != 1.0
                && cur_atom == AtomType::Op
                && multiple_integral(node);
            if let Some(prev) = adj_prev {
                let space = spacing::inter_atom_space(prev, cur_atom, current_ctx.branch_style());
                if space > 0.0 {
                    let quad = if multiple || prev_multiple {
                        current_ctx.params.quad
                    } else {
                        1.0
                    };
                    cursor_x += space * current_ctx.size() * quad;
                }
            }
            let style = current_ctx.branch_style();
            prev_atom = Some(spacing::right_atom(node, cur_atom, style));
            prev_multiple = multiple && prev_atom == Some(AtomType::Op);
        }

        if index > 0 && is_prime(node) && is_prime(&nodes[index - 1]) {
            cursor_x -= prime_kern(current_ctx.style) * current_ctx.size();
        }
        let layout = layout_node(node, &current_ctx);
        max_height = max_height.max(layout.height);
        max_depth = max_depth.max(layout.depth);

        // Capture width before moving layout into children vec
        let layout_width = layout.width;
        children.push(PositionedBox::new(cursor_x, 0.0, layout));
        cursor_x += layout_width;
    }

    LayoutBox {
        width: cursor_x,
        height: max_height,
        depth: max_depth,
        kind: BoxKind::HBox { children },
    }
}

/// Stack the lines of a row holding line breaks, as the arena layout does.
fn layout_lines(nodes: &[MathNode], ctx: &LayoutCtx) -> LayoutBox {
    let size = ctx.size();
    let baselineskip = 1.2 * size;
    let mut width: f64 = 0.0;
    let mut cursor_y = 0.0;
    let mut children = Vec::new();
    // A size declaration lasts past the break.
    let mut line_ctx = ctx.clone();
    for nodes in nodes.split(|node| matches!(node, MathNode::LineBreak)) {
        let line = layout_row_segment(None, nodes, &line_ctx);
        for node in nodes {
            if let MathNode::SizeSwitch(idx) = node {
                line_ctx.size_scale = size_scale_factor(*idx);
            }
        }
        width = width.max(line.width);
        cursor_y += line.height.max(0.7 * baselineskip);
        let baseline = cursor_y;
        cursor_y += line.depth.max(0.3 * baselineskip);
        children.push(PositionedBox::new(0.0, baseline, line));
    }
    let half = cursor_y / 2.0;
    let axis = ctx.params.axis_height * size;
    let height = half + axis;
    for child in &mut children {
        child.dy = height - child.dy;
    }
    LayoutBox {
        width,
        height,
        depth: half - axis,
        kind: BoxKind::VBox { children },
    }
}

/// One frame of this function (and of [`layout_node_arena`]) is spent per
/// nesting level. The arm helpers that recurse back into it are
/// `#[inline(never)]`: inlined, their locals tripled this frame in release
/// builds (`tests/stack_budget.rs`).
fn layout_node(mut node: &MathNode, ctx: &LayoutCtx) -> LayoutBox {
    // Attributes are stored beside compact nodes. Consume the heap wrappers
    // in this frame too, with the innermost explicit size taking precedence.
    let mut size = None;
    while let MathNode::Attributed { attrs, content } = node {
        size = attrs.size.or(size);
        node = content;
    }
    let mut local;
    let ctx = if let Some(size) = size {
        local = ctx.clone();
        local.size_scale = size.scale(f64::from(ctx.base_pt)) / ctx.style.size_multiplier();
        &local
    } else {
        ctx
    };
    match node {
        MathNode::Number(_)
        | MathNode::Identifier(_)
        | MathNode::Operator(_)
        | MathNode::Symbol(..)
        | MathNode::Text(..)
        | MathNode::Space(_)
        | MathNode::ExplicitSpace { .. }
        | MathNode::Rule { .. }
        | MathNode::UndefinedCommand { .. } => layout_leaf(node, ctx),
        MathNode::Row(_) if dotted_integral(node) => layout_idotsint(None, None, ctx),
        MathNode::Row(children) => layout_row(children, ctx),
        MathNode::Fenced {
            open,
            close,
            content,
        } => layout_fenced(open, close, content, ctx),
        MathNode::Subscript { base, sub } if dotted_integral(base) => {
            layout_idotsint(Some(sub), None, ctx)
        },
        MathNode::Subscript { base, sub } => layout_subscript(base, sub, ctx),
        MathNode::Superscript { base, sup } if dotted_integral(base) => {
            layout_idotsint(None, Some(sup), ctx)
        },
        MathNode::Superscript { base, sup } => layout_superscript(base, sup, ctx),
        MathNode::SubSup { base, sub, sup } if dotted_integral(base) => {
            layout_idotsint(Some(sub), Some(sup), ctx)
        },
        MathNode::SubSup { base, sub, sup } => layout_subsup(base, sub, sup, ctx),
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => layout_prescripts(base, pre_sub, pre_sup, 0.0, ctx),
        MathNode::Overscript { .. } | MathNode::Underscript { .. } | MathNode::UnderOver { .. } => {
            layout_limits_node(node, ctx)
        },
        MathNode::Fraction {
            kind,
            num,
            den,
            thickness,
        } => layout_fraction(*kind, num, den, *thickness, ctx),
        MathNode::Sqrt(radicand) => layout_sqrt(radicand, None, ctx),
        MathNode::Root { index, radicand } => layout_sqrt(radicand, Some(index), ctx),
        MathNode::Nary {
            op,
            sub,
            sup,
            body,
            limits,
        } => layout_nary(
            (*op).into(),
            None,
            sub.as_deref(),
            sup.as_deref(),
            body,
            *limits,
            ctx,
        ),
        MathNode::Accent {
            base,
            accent,
            position,
            wide,
        } => layout_accent(base, *accent, *position, *wide, ctx),
        MathNode::Array { .. } | MathNode::NativeArray { .. } | MathNode::Matrix { .. } => {
            layout_array_node(node, ctx)
        },
        MathNode::AlignedCell { content, .. } | MathNode::SpannedCell { content, .. } => {
            layout_node(content, ctx)
        },
        MathNode::Phantom(content, kind) => layout_phantom(content, *kind, ctx),
        MathNode::Reflect { content, text_mode } => layout_reflect(content, *text_mode, ctx),
        MathNode::Boxed {
            content,
            bg_color,
            border_color,
            shape,
        } => layout_boxed(
            content,
            bg_color.as_deref(),
            border_color.as_deref(),
            *shape,
            ctx,
        ),
        MathNode::Actuarial { content, text_mode } => layout_actuarial(content, *text_mode, ctx),
        MathNode::Cancel { stroke, content } => layout_cancel(*stroke, content, ctx),
        MathNode::Scaled { factor, content } => layout_scaled(*factor, content, ctx),
        MathNode::RaiseBox { .. } | MathNode::MathChoice { .. } => layout_other_node(node, ctx),
        MathNode::Styled(style, children) => layout_styled(*style, children, ctx),
        MathNode::Color { color, content } => layout_node(content, ctx).with_color(color),
        // MathML can represent {\int}_1 as an ordinary atom around a
        // large-op symbol. TeX puts the sign in a box before attaching
        // the group's scripts, just as the LaTeX n-ary node does.
        MathNode::MathAtom { atom_type, content } => {
            let inner = layout_node(content, ctx);
            if *atom_type == MathAtomType::Ord
                && large_op_char(content).is_some_and(crate::unicode::symbols::is_integral_operator)
            {
                center_glyph_on_axis(inner, ctx)
            } else {
                inner
            }
        },
        MathNode::StructuredOperator { content, .. } => {
            layout_node(content, &ctx.with_styled_face(TextStyle::Normal))
        },
        // A declaration controls its enclosing math list and has no box of its own.
        MathNode::StyleSwitch(_) | MathNode::SizeSwitch(_) | MathNode::LineBreak => {
            LayoutBox::kern(0.0)
        },
        MathNode::Attributed { .. } => unreachable!("attributes already applied"),
    }
}

/// A leaf of the tree, or an undefined command with its arguments. (Out of [`layout_node`], whose frame every level of nesting
/// keeps on the stack.)
fn layout_leaf(node: &MathNode, ctx: &LayoutCtx) -> LayoutBox {
    match node {
        MathNode::Number(s) => ctx.styled_face.map_or_else(
            || layout_text_run(s, ctx, false, None),
            |style| layout_styled_node(style, node, ctx),
        ),
        MathNode::Identifier(s) => {
            if let Some(style) = ctx.styled_face {
                return layout_styled_node(style, node, ctx);
            }
            if s.chars().count() == 1 {
                // Single-char identifiers are italic; chars().next() is safe
                // because chars().count() == 1 guarantees at least one char
                let ch = s.chars().next().expect("non-empty checked");
                let class = ctx.style.size_class();
                let (ch, italic, font) =
                    math_glyph(ch, is_math_italic_char(ch), class, ctx.font_math_box);
                LayoutBox::glyph_font(ch, ctx.size(), italic, font)
            } else {
                layout_text_run(s, ctx, false, None)
            }
        },
        MathNode::Operator(op) => layout_operator(op, ctx),
        MathNode::Symbol(SymbolKind::Ordinary, s)
            if ctx.styled_face.is_some() && matches!(s.as_str(), "'" | "*" | "-") =>
        {
            layout_text_run(s, ctx, false, ctx.styled_face)
        },
        MathNode::Symbol(kind, s) if glyph_run_kern(*kind, s, ctx.size()).is_some() => {
            let kern = glyph_run_kern(*kind, s, ctx.size()).unwrap_or_default();
            let mut children = Vec::new();
            let (mut width, mut height, mut depth) = (0.0f64, 0.0f64, 0.0f64);
            for ch in run_glyphs(s) {
                if !children.is_empty() {
                    width += kern;
                }
                let glyph =
                    layout_node(&MathNode::Symbol(SymbolKind::Ordinary, ch.to_string()), ctx);
                let (w, h, d) = (glyph.width, glyph.height, glyph.depth);
                children.push(PositionedBox::new(width, 0.0, glyph));
                width += w;
                height = height.max(h);
                depth = depth.max(d);
            }
            LayoutBox {
                width,
                height,
                depth,
                kind: BoxKind::HBox { children },
            }
        },
        MathNode::Symbol(kind, s) => {
            if let Some(ch) = s.chars().next() {
                if *kind == SymbolKind::LargeOp
                    && (ctx.branch_style().is_display() || LargeOp::from(ch).is_multiple())
                {
                    OperatorSign::new(ch.into(), ctx.branch_style(), ctx.size(), 1.0).layout()
                } else {
                    let (ch, _, font) =
                        math_glyph(ch, false, ctx.style.size_class(), ctx.font_math_box);
                    let glyph = LayoutBox::glyph_font(ch, ctx.size(), false, font);
                    if *kind == SymbolKind::Punctuation && ch == ':' {
                        let (before, after) = colon_space(ctx.size());
                        LayoutBox {
                            width: before + glyph.width + after,
                            height: glyph.height,
                            depth: glyph.depth,
                            kind: BoxKind::HBox {
                                children: vec![PositionedBox::new(before, 0.0, glyph)],
                            },
                        }
                    } else if is_axis_centered_char(ch) {
                        center_glyph_on_axis(glyph, ctx)
                    } else {
                        glyph
                    }
                }
            } else {
                LayoutBox::kern(0.0)
            }
        },
        MathNode::Text(style, s) => {
            let italic = matches!(
                style,
                TextStyle::Italic
                    | TextStyle::BoldItalic
                    | TextStyle::SansSerifItalic
                    | TextStyle::SansSerifBoldItalic
            );
            let ts = if matches!(style, TextStyle::Normal) {
                None
            } else {
                Some(*style)
            };
            layout_text_run(s, ctx, italic, ts)
        },
        MathNode::Space(r) => LayoutBox::kern(r.as_f64() * ctx.size()),
        MathNode::ExplicitSpace { width, basis } => LayoutBox::kern(
            crate::ast::style::space_width_in_em(*width, Some(*basis), ctx.style, ctx.size_scale),
        ),
        MathNode::Rule {
            width,
            height,
            lift,
        } => layout_rule(*width, *height, *lift, ctx),
        // KaTeX's undefined-command rendering: the name upright in its error
        // colour, followed by its possible arguments.
        MathNode::UndefinedCommand { name, arguments } => {
            let mut boxes = vec![
                layout_text_run(name, ctx, false, None)
                    .with_color(crate::ast::undefined::UNDEFINED_COMMAND_COLOR),
            ];
            boxes.extend(arguments.iter().map(|argument| layout_row(argument, ctx)));
            let mut children = Vec::with_capacity(boxes.len());
            let (mut width, mut height, mut depth) = (0.0_f64, 0.0_f64, 0.0_f64);
            for layout in boxes {
                height = height.max(layout.height);
                depth = depth.max(layout.depth);
                let next = width + layout.width;
                children.push(PositionedBox::new(width, 0.0, layout));
                width = next;
            }
            LayoutBox {
                width,
                height,
                depth,
                kind: BoxKind::HBox { children },
            }
        },
        _ => unreachable!("layout_leaf takes no {node:?}"),
    }
}

/// A node with limits above or below its base. (Out of [`layout_node`], whose frame every level of nesting
/// keeps on the stack.)
fn layout_limits_node(node: &MathNode, ctx: &LayoutCtx) -> LayoutBox {
    match node {
        MathNode::Overscript {
            base,
            over,
            movable_limits,
        } => {
            if let Some((op, color, limits)) = painted_nary(base, *movable_limits, ctx.style) {
                return layout_nary(
                    op,
                    color,
                    None,
                    Some(over.as_ref()),
                    &MathNode::Row(Vec::new()),
                    limits,
                    ctx,
                );
            }
            if let Some(base) = inline_limit_base(base, *movable_limits, ctx.style) {
                layout_superscript(base, over, ctx)
            } else {
                layout_overscript(base, over, ctx)
            }
        },
        MathNode::Underscript {
            base,
            under,
            movable_limits,
        } => {
            if let Some((op, color, limits)) = painted_nary(base, *movable_limits, ctx.style) {
                return layout_nary(
                    op,
                    color,
                    Some(under.as_ref()),
                    None,
                    &MathNode::Row(Vec::new()),
                    limits,
                    ctx,
                );
            }
            if let Some(base) = inline_limit_base(base, *movable_limits, ctx.style) {
                layout_subscript(base, under, ctx)
            } else {
                layout_underscript(base, under, ctx)
            }
        },
        MathNode::UnderOver {
            base,
            under,
            over,
            movable_limits,
        } => {
            if let Some((op, color, limits)) = painted_nary(base, *movable_limits, ctx.style) {
                return layout_nary(
                    op,
                    color,
                    Some(under.as_ref()),
                    Some(over.as_ref()),
                    &MathNode::Row(Vec::new()),
                    limits,
                    ctx,
                );
            }
            if let Some(base) = inline_limit_base(base, *movable_limits, ctx.style) {
                layout_subsup(base, under, over, ctx)
            } else {
                layout_underover(base, under, over, ctx)
            }
        },
        _ => unreachable!("layout_limits_node takes no {node:?}"),
    }
}

/// An array or a matrix. (Out of [`layout_node`], whose frame every level of nesting
/// keeps on the stack.)
fn layout_array_node(node: &MathNode, ctx: &LayoutCtx) -> LayoutBox {
    match node {
        MathNode::Array {
            columns,
            rows,
            arraystretch,
            add_jot,
        } => layout_array(
            false,
            columns,
            rows,
            *arraystretch,
            *add_jot,
            false,
            0,
            0,
            RuleDashes::default(),
            ctx,
        ),
        MathNode::NativeArray {
            columns,
            rows,
            arraystretch,
            add_jot,
            array_style,
            col_seps,
            row_seps,
            dashed_col_seps,
            dashed_row_seps,
        } => layout_array(
            false,
            columns,
            rows,
            *arraystretch,
            *add_jot,
            *array_style,
            *col_seps,
            *row_seps,
            RuleDashes {
                cols: dashed_col_seps & col_seps,
                rows: dashed_row_seps & row_seps,
            },
            ctx,
        ),
        MathNode::Matrix {
            kind,
            alignment,
            rows,
        } => {
            let Ok(width) = crate::ast::table_width(rows, 1) else {
                return LayoutBox::kern(0.0);
            };
            layout_array(
                matches!(kind, crate::ast::MatrixKind::SmallMatrix),
                &vec![*alignment; width],
                rows,
                Some(if matches!(kind, crate::ast::MatrixKind::SmallMatrix) {
                    0.5
                } else {
                    1.0
                }),
                false,
                false,
                0,
                0,
                RuleDashes::default(),
                ctx,
            )
        },
        _ => unreachable!("layout_array_node takes no {node:?}"),
    }
}

/// A raised box or a choice between styles. (Out of [`layout_node`], whose frame every level of nesting
/// keeps on the stack.)
fn layout_other_node(node: &MathNode, ctx: &LayoutCtx) -> LayoutBox {
    match node {
        MathNode::RaiseBox {
            shift,
            height,
            depth,
            content,
        } => {
            let child = layout_node(content, ctx);
            let shift = shift.as_f64() * ctx.size();
            let height = height
                .map(|h| h.as_f64() * ctx.size())
                .unwrap_or_else(|| (shift + child.height).max(0.0));
            let depth = depth
                .map(|d| d.as_f64() * ctx.size())
                .unwrap_or_else(|| (child.depth - shift).max(0.0));
            LayoutBox {
                width: child.width,
                height,
                depth,
                kind: BoxKind::HBox {
                    children: vec![PositionedBox::new(0.0, shift, child)],
                },
            }
        },
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            let chosen = ctx
                .branch_style()
                .choose(display, text, script, script_script);
            layout_node(chosen, ctx)
        },
        _ => unreachable!("layout_other_node takes no {node:?}"),
    }
}

// === Leaf node layouts ===

fn layout_text_run(
    text: &str,
    ctx: &LayoutCtx,
    italic: bool,
    text_style: Option<TextStyle>,
) -> LayoutBox {
    let size = ctx.size();
    let font = fonts_registry::font_for_text_run(text_style);
    if let Some(script) = script_run(text, italic, font, ctx.style) {
        let mut run = LayoutBox {
            width: 0.0,
            height: 0.0,
            depth: 0.0,
            kind: BoxKind::Kern,
        };
        let mut children = Vec::with_capacity(text.len());
        for ch in script.glyphs {
            let Some(ch) = ch else {
                run.width += script_word_space(script.font) * size;
                continue;
            };
            let glyph = LayoutBox::glyph_font(ch, size, false, script.font);
            // Text has no italic corrections.
            let advance = fonts_registry::text_metrics(ch, false, script.font).width * size;
            run.height = run.height.max(glyph.height);
            run.depth = run.depth.max(glyph.depth);
            children.push(PositionedBox::new(run.width, 0.0, glyph));
            run.width += advance;
        }
        run.kind = BoxKind::HBox { children };
        return run;
    }
    if text
        .chars()
        .any(|c| glyph_fallback::text_run_needs_rewrite(c, font))
    {
        return layout_text_run_fallback(text, ctx, italic, text_style, font);
    }
    let mut total_width = 0.0;
    let mut max_height: f64 = 0.0;
    let mut max_depth: f64 = 0.0;

    for ch in text.chars() {
        if let Some(width) = crate::unicode::math_space_width(ch) {
            total_width += width.as_f64() * size;
            continue;
        }
        // Use upright metrics for non-italic text (operator names, numbers, \text{}).
        // Italic and upright fonts have significantly different character widths
        // (e.g. 'i' is 0.278em upright vs 0.345em italic — 24% wider in italic).
        // For text faces the advance is read straight from the selected face so
        // layout positions line up with the drawn outlines.
        let m = fonts_registry::text_metrics(ch, italic, font);
        let h = m.height * size;
        let d = m.depth * size;
        max_height = max_height.max(h);
        max_depth = max_depth.max(d);
        total_width += m.run_advance(ch) * size;
    }

    LayoutBox {
        width: total_width,
        height: max_height,
        depth: max_depth,
        kind: BoxKind::TextRun {
            text: text.to_string(),
            size,
            italic,
            text_style,
        },
    }
}

/// A text run containing characters no face can draw but that have a
/// substitute (swapped in place) or a recipe (split out as an `SvgPath` box);
/// see [`glyph_fallback`].
#[cold]
fn layout_text_run_fallback(
    text: &str,
    ctx: &LayoutCtx,
    italic: bool,
    text_style: Option<TextStyle>,
    font: FontId,
) -> LayoutBox {
    let size = ctx.size();
    let mut out = LayoutBox {
        width: 0.0,
        height: 0.0,
        depth: 0.0,
        kind: BoxKind::HBox {
            children: Vec::new(),
        },
    };
    let push = |out: &mut LayoutBox, b: LayoutBox| {
        out.height = out.height.max(b.height);
        out.depth = out.depth.max(b.depth);
        let dx = out.width;
        out.width += b.width;
        if let BoxKind::HBox { children } = &mut out.kind {
            children.push(PositionedBox::new(dx, 0.0, b));
        }
    };
    let mut seg = String::new();
    for c in text.chars() {
        if glyph_fallback::needs_fallback(c, font) {
            if let Some(sub) = glyph_fallback::substitute(c) {
                seg.push(sub);
                continue;
            }
            if let Some(glyph) = LayoutBox::fallback_glyph(c, size, italic) {
                if !seg.is_empty() {
                    push(&mut out, layout_text_run(&seg, ctx, italic, text_style));
                    seg.clear();
                }
                push(&mut out, glyph);
                continue;
            }
        }
        seg.push(c);
    }
    if !seg.is_empty() {
        push(&mut out, layout_text_run(&seg, ctx, italic, text_style));
    }
    out
}

fn layout_operator(op: &OperatorAttr, ctx: &LayoutCtx) -> LayoutBox {
    layout_text_run(&op.name, ctx, false, None)
}

// === Structure node layouts ===

/// Build the synthetic radical `<path>` for a `√` `Delimiter` box of the given
/// width and total height (em units). Used by the text-based SVG emitter, which
/// cannot embed font glyph outlines and would otherwise scale a `√` character.
pub(crate) fn radical_delim_path(width: f64, total_height: f64) -> String {
    let t = math_table::math_constants()
        .map(|c| c.radical_rule_thickness.max(0.06))
        .unwrap_or(0.06);
    radical_path(width, total_height, t)
}

/// Scale numeric coordinate values in an SVG path data string by `f`.
///
/// Handles our "F:" fill-prefix and all standard SVG path commands.
/// For arc commands (`A`/`a`), parameters 3-5 (x-rotation, large-arc-flag,
/// sweep-flag) are preserved unscaled since they are angles/flags, not coordinates.
pub(crate) fn scale_svg_path_data(path: &str, f: f64) -> String {
    // Preserve the "F:" prefix if present
    let (prefix, data) = if let Some(rest) = path.strip_prefix("F:") {
        ("F:", rest)
    } else {
        ("", path)
    };

    let mut pw = crate::render::path_writer::PathWriter::with_prefix(prefix);

    let bytes = data.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    // Track current command and parameter index for arc handling
    let mut cmd = b'M'; // default command
    let mut param_idx: usize = 0;

    /// Number of parameters per SVG path command.
    fn param_count(c: u8) -> usize {
        match c.to_ascii_uppercase() {
            b'M' | b'L' | b'T' => 2,
            b'H' | b'V' => 1,
            b'C' => 6,
            b'S' | b'Q' => 4,
            b'A' => 7,
            _ => 0, // Z and unknown
        }
    }

    /// Whether this parameter index should NOT be scaled for arc commands.
    /// Arc: rx(0) ry(1) x-rot(2) large-arc(3) sweep(4) x(5) y(6)
    /// Indices 2,3,4 are angle/flag values that must not be scaled.
    fn is_arc_noscale(c: u8, idx: usize) -> bool {
        c.eq_ignore_ascii_case(&b'A') && (2..=4).contains(&(idx % 7))
    }

    while i < len {
        let b = bytes[i];
        if b.is_ascii_alphabetic() && b != b'e' && b != b'E' {
            // SVG path command letter
            cmd = b;
            param_idx = 0;
            pw.cmd(b);
            i += 1;
        } else if b == b'-' || b == b'+' || b == b'.' || b.is_ascii_digit() {
            // Start of a number — collect it, parse, optionally scale, and re-emit
            let start = i;
            if b == b'-' || b == b'+' {
                i += 1;
            }
            while i < len && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            // Handle scientific notation (e.g., 1.5e-3)
            if i < len && (bytes[i] == b'e' || bytes[i] == b'E') {
                i += 1;
                if i < len && (bytes[i] == b'-' || bytes[i] == b'+') {
                    i += 1;
                }
                while i < len && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let num_str = &data[start..i];
            if let Ok(val) = num_str.parse::<f64>() {
                if is_arc_noscale(cmd, param_idx) {
                    // Preserve arc rotation/flags unscaled
                    pw.push_f64(val);
                } else {
                    pw.push_f64(val * f);
                }
            } else {
                pw.number(num_str);
            }
            param_idx += 1;
            // Handle implicit command repeats (wrap around param count)
            let pc = param_count(cmd);
            if pc > 0 && param_idx >= pc {
                param_idx = 0;
                // After M, implicit repeats become L
                if cmd == b'M' {
                    cmd = b'L';
                } else if cmd == b'm' {
                    cmd = b'l';
                }
            }
        } else {
            // Whitespace, comma, or other separator — drop it (PathWriter inserts
            // minimal separators itself)
            i += 1;
        }
    }
    pw.finish()
}

/// Recursively scale all child positions (dx/dy) and dimensions in a BoxKind
/// so that `\scalebox` and friends produce correctly positioned content.
fn scale_box_kind(kind: BoxKind, f: f64) -> BoxKind {
    match kind {
        BoxKind::HBox { children } => BoxKind::HBox {
            children: children
                .into_iter()
                .map(|c| {
                    PositionedBox::new(
                        c.dx * f,
                        c.dy * f,
                        LayoutBox {
                            width: c.layout.width * f,
                            height: c.layout.height * f,
                            depth: c.layout.depth * f,
                            kind: scale_box_kind(c.layout.kind, f),
                        },
                    )
                })
                .collect(),
        },
        BoxKind::VBox { children } => BoxKind::VBox {
            children: children
                .into_iter()
                .map(|c| {
                    PositionedBox::new(
                        c.dx * f,
                        c.dy * f,
                        LayoutBox {
                            width: c.layout.width * f,
                            height: c.layout.height * f,
                            depth: c.layout.depth * f,
                            kind: scale_box_kind(c.layout.kind, f),
                        },
                    )
                })
                .collect(),
        },
        BoxKind::Color { color, child } => BoxKind::Color {
            color,
            child: Box::new(PositionedBox::new(
                child.dx * f,
                child.dy * f,
                LayoutBox {
                    width: child.layout.width * f,
                    height: child.layout.height * f,
                    depth: child.layout.depth * f,
                    kind: scale_box_kind(child.layout.kind, f),
                },
            )),
        },
        BoxKind::Boxed {
            child,
            padding,
            bg_color,
            border_color,
            framed,
        } => BoxKind::Boxed {
            child: Box::new(PositionedBox::new(
                child.dx * f,
                child.dy * f,
                LayoutBox {
                    width: child.layout.width * f,
                    height: child.layout.height * f,
                    depth: child.layout.depth * f,
                    kind: scale_box_kind(child.layout.kind, f),
                },
            )),
            padding: padding * f,
            bg_color,
            border_color,
            framed,
        },
        BoxKind::Glyph {
            ch,
            size,
            italic,
            font,
        } => BoxKind::Glyph {
            ch,
            size: size * f,
            italic,
            font,
        },
        BoxKind::TextRun {
            text,
            size,
            italic,
            text_style,
        } => BoxKind::TextRun {
            text,
            size: size * f,
            italic,
            text_style,
        },
        BoxKind::Rule { thickness } => BoxKind::Rule {
            thickness: thickness * f,
        },
        BoxKind::Delimiter {
            ch,
            target_height,
            scale,
        } => BoxKind::Delimiter {
            ch,
            target_height: target_height * f,
            scale: scale * f,
        },
        // Kern, Phantom don't need child scaling.
        // SvgPath: scale all numeric coordinates in the path data.
        BoxKind::SvgPath(path) => BoxKind::SvgPath(scale_svg_path_data(&path, f)),
        other => other,
    }
}

use crate::render::arena::{
    ArenaBoxKind, ArenaLayoutBox, ArenaPositionedBox, LayoutArena, LayoutBoxId,
};

/// Extract the italic correction for a base box in the arena layout path.
#[inline]
fn italic_correction_arena(base_id: LayoutBoxId, arena: &LayoutArena) -> f64 {
    let base = arena.get(base_id);
    match &base.kind {
        ArenaBoxKind::Glyph {
            ch,
            size,
            italic,
            font,
        } => glyph_italic(*ch, *size, *italic, *font, base.width),
        _ => 0.0,
    }
}

/// Builder for arena-based layout.
pub struct LayoutBuilder<'a> {
    style: MathStyle,
    options: &'a RenderOptions,
}

impl<'a> LayoutBuilder<'a> {
    pub fn new(style: MathStyle, options: &'a RenderOptions) -> Self {
        Self { style, options }
    }

    /// Lay out a compact expression, checking depth before allocating any boxes.
    pub fn layout(
        &self,
        arena: &mut LayoutArena,
        expr: &CompactExpr,
    ) -> crate::Result<LayoutBoxId> {
        validate_compact_depth(&expr.arena, expr.roots)?;
        Ok(self.layout_validated(arena, expr))
    }

    /// As in [`layout_expr_validated`], renderers already validated this tree.
    pub(super) fn layout_validated(
        &self,
        arena: &mut LayoutArena,
        expr: &CompactExpr,
    ) -> LayoutBoxId {
        let ctx = ArenaLayoutCtx {
            style: self.style,
            params: TexParams::for_size_class(self.style.size_class()),
            options: self.options,
            size_scale: 1.0,
            base_pt: crate::ast::attrs::base_size_pt(expr.meta.as_deref()) as f32,
            glyph_scale: 1.0,
            display_choice: false,
            font_math_box: false,
            styled_face: None,
        };
        layout_row_arena(&expr.arena, expr.roots, arena, &ctx)
    }
}

#[derive(Clone)]
struct ArenaLayoutCtx<'a> {
    style: MathStyle,
    params: TexParams,
    options: &'a RenderOptions,
    size_scale: f64,
    /// The size of ordinary text in points, for sizes in points.
    base_pt: f32,
    /// The size of the node's own sign, as a multiple of its text.
    glyph_scale: f64,
    display_choice: bool,
    /// Use the OpenType glyph extents and script parameters of a TeX math box.
    font_math_box: bool,
    styled_face: Option<TextStyle>,
}

impl<'a> ArenaLayoutCtx<'a> {
    /// The size of the text a script is of, which TeX's `\scriptspace` and
    /// `\nulldelimiterspace` keep in scripts.
    fn text_size(&self) -> f64 {
        self.size() / self.style.size_multiplier()
    }

    fn size(&self) -> f64 {
        self.style.size_multiplier() * self.size_scale
    }

    fn with_style(&self, style: MathStyle) -> ArenaLayoutCtx<'a> {
        ArenaLayoutCtx {
            style,
            params: TexParams::for_size_class(style.size_class()),
            options: self.options,
            size_scale: self.size_scale,
            base_pt: self.base_pt,
            glyph_scale: 1.0,
            display_choice: false,
            font_math_box: self.font_math_box,
            styled_face: self.styled_face,
        }
    }

    fn with_math_box(&self) -> Self {
        let mut next = self.clone();
        next.font_math_box = true;
        next
    }

    fn with_styled_face(&self, style: TextStyle) -> ArenaLayoutCtx<'a> {
        let mut next = self.clone();
        next.styled_face = Some(style);
        next
    }

    fn branch_style(&self) -> MathStyle {
        if self.display_choice {
            MathStyle::Display
        } else {
            self.style
        }
    }

    fn cramped(&self) -> Self {
        let mut next = self.with_style(self.style.cramped());
        next.display_choice = self.display_choice;
        next
    }

    /// The context of a node with attributes. A size is that of its text
    /// whatever the style.
    fn with_attrs(
        &self,
        attrs: &crate::ast::NodeAttrs,
        style: Option<MathStyle>,
    ) -> ArenaLayoutCtx<'a> {
        let mut next = self.clone();
        if let Some(size) = attrs.size {
            next.size_scale =
                size.scale(f64::from(self.base_pt)) / style.unwrap_or(self.style).size_multiplier();
        }
        next.glyph_scale = attrs.glyph_size.map_or(1.0, |size| {
            size.scale(f64::from(self.base_pt)) / next.size()
        });
        next
    }

    fn with_switch(&self, marker: u8) -> ArenaLayoutCtx<'a> {
        let mut next = self.with_style(MathStyle::from_switch(marker));
        next.display_choice = MathStyle::marker_is_display(marker);
        next
    }
}

// ── Leaf helpers ──────────────────────────────────────────────────────

fn alloc_glyph(arena: &mut LayoutArena, ch: char, size: f64, italic: bool) -> LayoutBoxId {
    alloc_glyph_font(arena, ch, size, italic, FontId::Math)
}

/// Allocate a glyph box drawn from a specific embedded face (arena variant).
fn alloc_glyph_font(
    arena: &mut LayoutArena,
    ch: char,
    size: f64,
    italic: bool,
    font: FontId,
) -> LayoutBoxId {
    if is_invisible_char(ch) {
        return arena.alloc(ArenaLayoutBox {
            width: 0.0,
            height: 0.0,
            depth: 0.0,
            kind: ArenaBoxKind::Kern,
        });
    }
    if glyph_fallback::needs_fallback(ch, font)
        && let Some(id) = alloc_fallback_glyph(arena, ch, size, italic)
    {
        return id;
    }
    let m = if font.is_math() {
        if italic {
            metrics::glyph_metrics(ch)
        } else {
            metrics::glyph_metrics_upright(ch)
        }
    } else {
        fonts_registry::text_metrics(ch, italic, font)
    };
    arena.alloc(ArenaLayoutBox {
        width: m.advance() * size,
        height: m.height * size,
        depth: m.depth * size,
        kind: ArenaBoxKind::Glyph {
            ch,
            size,
            italic,
            font,
        },
    })
}

/// Arena counterpart of [`LayoutBox::fallback_glyph`].
#[cold]
fn alloc_fallback_glyph(
    arena: &mut LayoutArena,
    ch: char,
    size: f64,
    italic: bool,
) -> Option<LayoutBoxId> {
    Some(match glyph_fallback::resolve(ch, italic) {
        glyph_fallback::Resolution::Substitute(sub) => {
            alloc_glyph_font(arena, sub, size, italic, FontId::Math)
        },
        glyph_fallback::Resolution::TextFace(font) => {
            alloc_glyph_font(arena, ch, size, italic, font)
        },
        glyph_fallback::Resolution::Recipe => {
            let s = glyph_fallback::glyph_shape(ch, size);
            arena.alloc(ArenaLayoutBox {
                width: s.width,
                height: s.height,
                depth: s.depth,
                kind: ArenaBoxKind::SvgPath(s.path),
            })
        },
        glyph_fallback::Resolution::Notdef => return None,
    })
}

fn alloc_glyph_with_metrics(
    arena: &mut LayoutArena,
    ch: char,
    m: metrics::GlyphMetrics,
    size: f64,
    font: FontId,
) -> LayoutBoxId {
    if is_invisible_char(ch) {
        return arena.alloc(ArenaLayoutBox {
            width: 0.0,
            height: 0.0,
            depth: 0.0,
            kind: ArenaBoxKind::Kern,
        });
    }
    if glyph_fallback::needs_fallback(ch, FontId::Math)
        && let Some(id) = alloc_fallback_glyph(arena, ch, size, false)
    {
        return id;
    }
    arena.alloc(ArenaLayoutBox {
        width: m.advance() * size,
        height: m.height * size,
        depth: m.depth * size,
        kind: ArenaBoxKind::Glyph {
            ch,
            size,
            italic: false,
            font,
        },
    })
}

/// Wrap a glyph so it is centered on the math axis (arena variant).
fn center_glyph_on_axis_arena(
    glyph_id: LayoutBoxId,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    let size = ctx.size();
    let axis = ctx.params.axis_height * size;
    let b = arena.get(glyph_id);
    let glyph_h = b.height;
    let glyph_d = b.depth;
    let glyph_w = b.width;
    let glyph_center = (glyph_h - glyph_d) / 2.0;
    let shift = axis - glyph_center;
    let new_height = (glyph_h + shift).max(0.0);
    let new_depth = (glyph_d - shift).max(0.0);

    let children_start = arena.begin_children();
    arena.push_child(ArenaPositionedBox {
        dx: 0.0,
        dy: shift,
        id: glyph_id,
    });
    let children = arena.finish_children(children_start);

    arena.alloc(ArenaLayoutBox {
        width: glyph_w,
        height: new_height,
        depth: new_depth,
        kind: ArenaBoxKind::HBox { children },
    })
}

/// Arena counterpart of [`layout_text_run_fallback`].
#[cold]
fn layout_text_run_fallback_arena(
    text: &str,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
    italic: bool,
    text_style: Option<TextStyle>,
    font: FontId,
) -> LayoutBoxId {
    let size = ctx.size();
    // Lay out every piece first, then record them as children in one go.
    let mut parts: SmallVec<[LayoutBoxId; 4]> = SmallVec::new();
    let mut seg = String::new();
    for c in text.chars() {
        if glyph_fallback::needs_fallback(c, font) {
            if let Some(sub) = glyph_fallback::substitute(c) {
                seg.push(sub);
                continue;
            }
            if let Some(glyph) = alloc_fallback_glyph(arena, c, size, italic) {
                if !seg.is_empty() {
                    parts.push(layout_text_run_arena(&seg, arena, ctx, italic, text_style));
                    seg.clear();
                }
                parts.push(glyph);
                continue;
            }
        }
        seg.push(c);
    }
    if !seg.is_empty() {
        parts.push(layout_text_run_arena(&seg, arena, ctx, italic, text_style));
    }
    let (mut width, mut height, mut depth) = (0.0_f64, 0.0_f64, 0.0_f64);
    let start = arena.begin_children();
    for id in parts {
        let b = arena.get(id);
        let (w, h, d) = (b.width, b.height, b.depth);
        arena.push_child(ArenaPositionedBox {
            dx: width,
            dy: 0.0,
            id,
        });
        width += w;
        height = height.max(h);
        depth = depth.max(d);
    }
    let children = arena.finish_children(start);
    arena.alloc(ArenaLayoutBox {
        width,
        height,
        depth,
        kind: ArenaBoxKind::HBox { children },
    })
}

fn layout_text_run_arena(
    text: &str,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
    italic: bool,
    text_style: Option<TextStyle>,
) -> LayoutBoxId {
    let size = ctx.size();
    let font = fonts_registry::font_for_text_run(text_style);
    if let Some(script) = script_run(text, italic, font, ctx.style) {
        let (mut width, mut height, mut depth) = (0.0, 0.0_f64, 0.0_f64);
        let mut glyphs: SmallVec<[ArenaPositionedBox; 8]> = SmallVec::new();
        for ch in script.glyphs {
            let Some(ch) = ch else {
                width += script_word_space(script.font) * size;
                continue;
            };
            let id = alloc_glyph_font(arena, ch, size, false, script.font);
            let glyph = arena.get(id);
            height = height.max(glyph.height);
            depth = depth.max(glyph.depth);
            glyphs.push(ArenaPositionedBox {
                dx: width,
                dy: 0.0,
                id,
            });
            width += fonts_registry::text_metrics(ch, false, script.font).width * size;
        }
        let start = arena.begin_children();
        for glyph in glyphs {
            arena.push_child(glyph);
        }
        let children = arena.finish_children(start);
        return arena.alloc(ArenaLayoutBox {
            width,
            height,
            depth,
            kind: ArenaBoxKind::HBox { children },
        });
    }
    if text
        .chars()
        .any(|c| glyph_fallback::text_run_needs_rewrite(c, font))
    {
        return layout_text_run_fallback_arena(text, arena, ctx, italic, text_style, font);
    }
    let mut total_width = 0.0;
    let mut max_height: f64 = 0.0;
    let mut max_depth: f64 = 0.0;

    for ch in text.chars() {
        if let Some(width) = crate::unicode::math_space_width(ch) {
            total_width += width.as_f64() * size;
            continue;
        }
        let m = fonts_registry::text_metrics(ch, italic, font);
        let h = m.height * size;
        let d = m.depth * size;
        max_height = max_height.max(h);
        max_depth = max_depth.max(d);
        total_width += m.run_advance(ch) * size;
    }

    arena.alloc(ArenaLayoutBox {
        width: total_width,
        height: max_height,
        depth: max_depth,
        kind: ArenaBoxKind::TextRun {
            text: text.to_string(),
            size,
            italic,
            text_style,
        },
    })
}

fn layout_row_arena(
    ast: &AstArena,
    span: NodeSpan,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    layout_row_after_arena(None, ast, span, arena, ctx)
}

/// Arena counterpart of `layout_row_after`.
fn layout_row_after_arena(
    before: Option<AtomType>,
    ast: &AstArena,
    span: NodeSpan,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    let ids = ast.children(span);
    if ids.is_empty() {
        return arena.alloc(ArenaLayoutBox::kern(0.0));
    }

    // Fast path: no newlines => single-line layout (unchanged behaviour)
    let has_newlines = ids
        .iter()
        .any(|&id| matches!(*ast.node(id), CompactNode::Newline));
    if !has_newlines {
        return layout_row_segment_arena(before, ast, ids, arena, ctx);
    }

    // Multi-line: split at Newline boundaries and layout each line
    let size = ctx.size();
    let baselineskip = 1.2 * size;
    let mut line_ids: Vec<LayoutBoxId> = Vec::new();
    let mut line_start = 0;
    // A size declaration lasts past the break.
    let mut line_ctx = ctx.clone();

    for i in 0..ids.len() {
        if matches!(*ast.node(ids[i]), CompactNode::Newline) {
            let line = layout_row_segment_arena(None, ast, &ids[line_start..i], arena, &line_ctx);
            for &id in &ids[line_start..i] {
                if let CompactNode::SizeScale(idx) = *ast.node(id) {
                    line_ctx.size_scale = size_scale_factor(idx);
                }
            }
            line_ids.push(line);
            line_start = i + 1;
        }
    }
    // Last segment after final newline
    let line = layout_row_segment_arena(None, ast, &ids[line_start..], arena, &line_ctx);
    line_ids.push(line);

    if line_ids.len() == 1 {
        return line_ids[0];
    }

    // Compute row heights/depths with strut minimums, then position
    let mut row_heights = Vec::with_capacity(line_ids.len());
    let mut row_depths = Vec::with_capacity(line_ids.len());
    let mut total_width: f64 = 0.0;
    for &lid in &line_ids {
        let b = arena.get(lid);
        total_width = total_width.max(b.width);
        row_heights.push(b.height.max(0.7 * baselineskip));
        row_depths.push(b.depth.max(0.3 * baselineskip));
    }

    // Phase 1: compute positions top-down
    let mut positions: SmallVec<[(LayoutBoxId, f64); 8]> = SmallVec::new();
    let mut cursor_y: f64 = 0.0;
    for (i, &lid) in line_ids.iter().enumerate() {
        cursor_y += row_heights[i];
        positions.push((lid, cursor_y));
        cursor_y += row_depths[i];
    }

    let total_extent = cursor_y;
    let axis = ctx.params.axis_height * size;
    let half = total_extent / 2.0;
    let box_height = half + axis;

    // Phase 2: push children with converted dy
    let children_start = arena.begin_children();
    for &(lid, cy) in &positions {
        arena.push_child(ArenaPositionedBox {
            dx: 0.0,
            dy: box_height - cy,
            id: lid,
        });
    }
    let children = arena.finish_children(children_start);

    arena.alloc(ArenaLayoutBox {
        width: total_width,
        height: box_height,
        depth: half - axis,
        kind: ArenaBoxKind::VBox { children },
    })
}

/// Layout a contiguous segment of nodes as a single horizontal line (arena path).
fn layout_row_segment_arena(
    before: Option<AtomType>,
    ast: &AstArena,
    ids: &[NodeId],
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    if ids.is_empty() {
        return arena.alloc(ArenaLayoutBox::kern(0.0));
    }

    // Phase 1: layout all children and collect (box_id, dx) pairs.
    let mut laid_out: SmallVec<[(LayoutBoxId, f64); 16]> = SmallVec::new();
    let mut cursor_x = 0.0;
    let mut prev_atom = before;
    let mut prev_multiple = false;
    let mut max_height: f64 = 0.0;
    let mut max_depth: f64 = 0.0;
    let mut current_ctx = ctx.clone();

    for (index, &id) in ids.iter().enumerate() {
        // Handle style switches — update context for subsequent children
        if let CompactNode::StyleSwitch(s) = *ast.node(id) {
            current_ctx = current_ctx.with_switch(s);
            continue;
        }

        // Handle size scale switches — update scale for subsequent children
        if let CompactNode::SizeScale(idx) = *ast.node(id) {
            current_ctx.size_scale = size_scale_factor(idx);
            continue;
        }

        if let Some((before, gap, atom)) = spacing::leading_scripts_spacing(
            ast,
            &ids[index..],
            prev_atom,
            current_ctx.branch_style(),
        ) {
            cursor_x += before * current_ctx.size();
            prev_multiple = false;
            prev_atom = Some(spacing::right_atom_c(
                ast,
                id,
                atom,
                current_ctx.branch_style(),
            ));
            let CompactNode::PreScripts {
                base,
                pre_sub,
                pre_sup,
            } = *ast.node(id)
            else {
                unreachable!("leading scripts")
            };
            let gap = gap * current_ctx.size();
            let box_id =
                layout_prescripts_arena(ast, base, pre_sub, pre_sup, gap, arena, &current_ctx);
            let b = arena.get(box_id);
            max_height = max_height.max(b.height);
            max_depth = max_depth.max(b.depth);
            let w = b.width;
            laid_out.push((box_id, cursor_x));
            cursor_x += w;
            continue;
        }

        // Inter-atom spacing with TeXBook Ch.26 Bin reclassification
        if !spacing::is_space_c(ast, id) {
            let raw_atom = spacing::first_atom_c(ast, &ids[index..], current_ctx.branch_style());
            let (adj_prev, adj_cur) = spacing::adjust_bin_context(prev_atom, Some(raw_atom));
            let cur_atom = adj_cur.unwrap(); // safe: we passed Some
            let multiple = current_ctx.params.quad != 1.0
                && cur_atom == AtomType::Op
                && multiple_integral_c(ast, id);
            if let Some(prev) = adj_prev {
                let space = spacing::inter_atom_space(prev, cur_atom, current_ctx.branch_style());
                if space > 0.0 {
                    let quad = if multiple || prev_multiple {
                        current_ctx.params.quad
                    } else {
                        1.0
                    };
                    cursor_x += space * current_ctx.size() * quad;
                }
            }
            let style = current_ctx.branch_style();
            prev_atom = Some(spacing::right_atom_c(ast, id, cur_atom, style));
            prev_multiple = multiple && prev_atom == Some(AtomType::Op);
        }

        if index > 0 && is_prime_c(ast, id) && is_prime_c(ast, ids[index - 1]) {
            cursor_x -= prime_kern(current_ctx.style) * current_ctx.size();
        }
        let box_id = layout_node_arena(ast, id, arena, &current_ctx);
        let b = arena.get(box_id);
        max_height = max_height.max(b.height);
        max_depth = max_depth.max(b.depth);
        let w = b.width;

        laid_out.push((box_id, cursor_x));
        cursor_x += w;
    }

    // Phase 2: now push all children into the arena's children array.
    let children_start = arena.begin_children();
    for &(box_id, dx) in &laid_out {
        arena.push_child(ArenaPositionedBox {
            dx,
            dy: 0.0,
            id: box_id,
        });
    }
    let children = arena.finish_children(children_start);

    arena.alloc(ArenaLayoutBox {
        width: cursor_x,
        height: max_height,
        depth: max_depth,
        kind: ArenaBoxKind::HBox { children },
    })
}

/// The kern between the glyphs of a symbol of several (`<mo>≈≈</mo>`,
/// `\mathrel{\approx\approx}`), which TeX sets side by side in their class
/// atom, or `None` for a symbol of one glyph. mathtools sets the two glyphs
/// of a relation it composes (`\colonapprox`) 1.2mu closer.
/// A variation selector or other default-ignorable character (`≨︀`) draws
/// nothing and takes no advance: a symbol of one glyph besides such
/// characters is that glyph, as the first glyph of the symbol is drawn.
fn glyph_run_kern(kind: SymbolKind, s: &str, size: f64) -> Option<f64> {
    let mut chars = run_glyphs(s);
    if kind == SymbolKind::LargeOp || chars.next().is_none() || chars.next().is_none() {
        return None;
    }
    Some(if crate::unicode::operators::is_compound_relation(s) {
        -1.2 / 18.0 * size
    } else {
        0.0
    })
}

/// The glyphs of a symbol of several that are drawn: all but
/// default-ignorable characters.
fn run_glyphs(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars()
        .filter(|&ch| !crate::unicode::is_default_ignorable(ch))
}

/// A symbol of several glyphs: each as the symbol of one glyph it is, side
/// by side.
#[cold]
fn layout_glyph_run_arena(
    s: &str,
    kern: f64,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    let glyphs: SmallVec<[LayoutBoxId; 4]> = run_glyphs(s)
        .map(|ch| {
            layout_symbol_arena(
                SymbolKind::Ordinary,
                ch.encode_utf8(&mut [0; 4]),
                arena,
                ctx,
            )
        })
        .collect();
    let (mut width, mut height, mut depth) = (0.0f64, 0.0f64, 0.0f64);
    let start = arena.begin_children();
    for (i, &id) in glyphs.iter().enumerate() {
        if i > 0 {
            width += kern;
        }
        let glyph = arena.get(id);
        let (w, h, d) = (glyph.width, glyph.height, glyph.depth);
        arena.push_child(ArenaPositionedBox {
            dx: width,
            dy: 0.0,
            id,
        });
        width += w;
        height = height.max(h);
        depth = depth.max(d);
    }
    let children = arena.finish_children(start);
    arena.alloc(ArenaLayoutBox {
        width,
        height,
        depth,
        kind: ArenaBoxKind::HBox { children },
    })
}

fn layout_symbol_arena(
    kind: SymbolKind,
    s: &str,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    if let Some(kern) = glyph_run_kern(kind, s, ctx.size()) {
        return layout_glyph_run_arena(s, kern, arena, ctx);
    }
    if let Some(ch) = s.chars().next() {
        if kind == SymbolKind::LargeOp
            && (ctx.branch_style().is_display() || LargeOp::from(ch).is_multiple())
        {
            OperatorSign::new(ch.into(), ctx.branch_style(), ctx.size(), 1.0).layout_arena(arena)
        } else {
            let (ch, _, font) = math_glyph(ch, false, ctx.style.size_class(), ctx.font_math_box);
            let glyph_id = alloc_glyph_font(arena, ch, ctx.size(), false, font);
            if kind == SymbolKind::Punctuation && ch == ':' {
                let (before, after) = colon_space(ctx.size());
                let (width, height, depth) = {
                    let glyph = arena.get(glyph_id);
                    (glyph.width, glyph.height, glyph.depth)
                };
                let start = arena.begin_children();
                arena.push_child(ArenaPositionedBox {
                    dx: before,
                    dy: 0.0,
                    id: glyph_id,
                });
                let children = arena.finish_children(start);
                arena.alloc(ArenaLayoutBox {
                    width: before + width + after,
                    height,
                    depth,
                    kind: ArenaBoxKind::HBox { children },
                })
            } else if is_axis_centered_char(ch) {
                center_glyph_on_axis_arena(glyph_id, arena, ctx)
            } else {
                glyph_id
            }
        }
    } else {
        arena.alloc(ArenaLayoutBox::kern(0.0))
    }
}

fn layout_node_arena(
    ast: &AstArena,
    id: NodeId,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    let local;
    let ctx = if let Some(attrs) = ast.attrs(id) {
        // The size of a node that sets its content in a style of its own
        // is in that style.
        let style = match *ast.node(id) {
            CompactNode::Fraction { kind, .. } => kind.forced_style(),
            CompactNode::Array {
                col_aligns,
                cells,
                num_cols,
                arraystretch_pct,
                add_jot,
                array_style,
                col_seps,
                row_seps,
            } => Some(
                match ast.valid_matrix_environment(
                    id,
                    col_aligns,
                    cells,
                    num_cols,
                    arraystretch_pct,
                    add_jot,
                    array_style,
                    col_seps,
                    row_seps,
                ) {
                    Some((crate::ast::MatrixKind::SmallMatrix, _)) => MathStyle::Script,
                    _ => MathStyle::Text,
                },
            ),
            _ => None,
        };
        local = ctx.with_attrs(attrs, style);
        &local
    } else if ctx.glyph_scale != 1.0 {
        // A parent's glyph size applies only to its own sign.
        local = ArenaLayoutCtx {
            glyph_scale: 1.0,
            ..*ctx
        };
        &local
    } else {
        ctx
    };
    match *ast.node(id) {
        CompactNode::Number(sid) => match ctx.styled_face {
            Some(style) => layout_styled_node_arena(style, ast, id, arena, ctx),
            None => layout_text_run_arena(ast.str_val(sid), arena, ctx, false, None),
        },
        CompactNode::Identifier(sid) => {
            if let Some(style) = ctx.styled_face {
                return layout_styled_node_arena(style, ast, id, arena, ctx);
            }
            let s = ast.str_val(sid);
            if s.chars().count() == 1 {
                let ch = s.chars().next().expect("non-empty checked");
                let class = ctx.style.size_class();
                let (ch, italic, font) =
                    math_glyph(ch, is_math_italic_char(ch), class, ctx.font_math_box);
                alloc_glyph_font(arena, ch, ctx.size(), italic, font)
            } else {
                layout_text_run_arena(s, arena, ctx, false, None)
            }
        },
        CompactNode::Operator { name, .. } => {
            layout_text_run_arena(ast.str_val(name), arena, ctx, false, None)
        },
        CompactNode::Symbol(SymbolKind::Ordinary, sid)
            if ctx.styled_face.is_some() && matches!(ast.str_val(sid), "'" | "*" | "-") =>
        {
            layout_text_run_arena(ast.str_val(sid), arena, ctx, false, ctx.styled_face)
        },
        CompactNode::Symbol(kind, sid) => layout_symbol_arena(kind, ast.str_val(sid), arena, ctx),
        CompactNode::Middle(sid) => {
            let s = ast.str_val(sid);
            layout_symbol_arena(crate::ast::compact::middle_symbol_kind(s), s, arena, ctx)
        },
        CompactNode::Text(style, sid) => {
            let italic = matches!(
                style,
                TextStyle::Italic
                    | TextStyle::BoldItalic
                    | TextStyle::SansSerifItalic
                    | TextStyle::SansSerifBoldItalic
            );
            let ts = if matches!(style, TextStyle::Normal) {
                None
            } else {
                Some(style)
            };
            layout_text_run_arena(ast.str_val(sid), arena, ctx, italic, ts)
        },
        CompactNode::Space(r) => {
            let basis = ast.space_basis(id);
            arena.alloc(ArenaLayoutBox::kern(crate::ast::style::space_width_in_em(
                r,
                basis,
                ctx.style,
                ctx.size_scale,
            )))
        },
        CompactNode::Row(_) if dotted_integral_c(ast, id) => {
            layout_idotsint_arena(ast, NodeId::NONE, NodeId::NONE, arena, ctx)
        },
        CompactNode::Row(span) => layout_row_arena(ast, span, arena, ctx),
        // KaTeX's undefined-command rendering: the name upright in its error
        // colour, followed by its possible arguments.
        CompactNode::UndefinedCommand { name, arguments } => {
            let text = layout_text_run_arena(ast.str_val(name), arena, ctx, false, None);
            let label =
                layout_color_arena(crate::ast::undefined::UNDEFINED_COMMAND_COLOR, text, arena);
            layout_arguments_arena(label, ast, arguments, arena, ctx)
        },
        CompactNode::Fenced {
            open,
            close,
            content,
        } => layout_fenced_arena(ast, open, close, content, arena, ctx),
        CompactNode::Subscript { base, sub }
            if dotted_integral_c(ast, base) && ast.attrs(base).is_none() =>
        {
            layout_idotsint_arena(ast, sub, NodeId::NONE, arena, ctx)
        },
        CompactNode::Subscript { base, sub } => layout_subscript_arena(ast, base, sub, arena, ctx),
        CompactNode::Superscript { base, sup }
            if dotted_integral_c(ast, base) && ast.attrs(base).is_none() =>
        {
            layout_idotsint_arena(ast, NodeId::NONE, sup, arena, ctx)
        },
        CompactNode::Superscript { base, sup } => {
            layout_superscript_arena(ast, base, sup, arena, ctx)
        },
        CompactNode::SubSup { base, sub, sup }
            if dotted_integral_c(ast, base) && ast.attrs(base).is_none() =>
        {
            layout_idotsint_arena(ast, sub, sup, arena, ctx)
        },
        CompactNode::SubSup { base, sub, sup } => {
            layout_subsup_arena(ast, base, sub, sup, arena, ctx)
        },
        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => layout_prescripts_arena(ast, base, pre_sub, pre_sup, 0.0, arena, ctx),
        CompactNode::Overscript {
            base,
            over,
            movable_limits,
        } => {
            if let Some((op, color, limits)) = painted_nary_c(ast, base, movable_limits, ctx.style)
            {
                return layout_nary_arena(
                    ast,
                    op,
                    color,
                    NodeId::NONE,
                    over,
                    NodeId::NONE,
                    limits,
                    arena,
                    ctx,
                );
            }
            if let Some(base) = inline_limit_base_c(ast, base, movable_limits, ctx.style) {
                layout_superscript_arena(ast, base, over, arena, ctx)
            } else {
                layout_overscript_arena(ast, base, over, arena, ctx)
            }
        },
        CompactNode::Underscript {
            base,
            under,
            movable_limits,
        } => {
            if let Some((op, color, limits)) = painted_nary_c(ast, base, movable_limits, ctx.style)
            {
                return layout_nary_arena(
                    ast,
                    op,
                    color,
                    under,
                    NodeId::NONE,
                    NodeId::NONE,
                    limits,
                    arena,
                    ctx,
                );
            }
            if let Some(base) = inline_limit_base_c(ast, base, movable_limits, ctx.style) {
                layout_subscript_arena(ast, base, under, arena, ctx)
            } else {
                layout_underscript_arena(ast, base, under, arena, ctx)
            }
        },
        CompactNode::UnderOver {
            base,
            under,
            over,
            movable_limits,
        } => {
            if let Some((op, color, limits)) = painted_nary_c(ast, base, movable_limits, ctx.style)
            {
                return layout_nary_arena(
                    ast,
                    op,
                    color,
                    under,
                    over,
                    NodeId::NONE,
                    limits,
                    arena,
                    ctx,
                );
            }
            if let Some(base) = inline_limit_base_c(ast, base, movable_limits, ctx.style) {
                layout_subsup_arena(ast, base, under, over, arena, ctx)
            } else {
                layout_underover_arena(ast, base, under, over, arena, ctx)
            }
        },
        CompactNode::Fraction {
            kind,
            num,
            den,
            thickness,
        } => layout_fraction_arena(ast, kind, num, den, thickness, arena, ctx),
        CompactNode::Sqrt(inner) => layout_sqrt_arena(ast, inner, None, arena, ctx),
        CompactNode::Root { index, radicand } => {
            layout_sqrt_arena(ast, radicand, Some(index), arena, ctx)
        },
        CompactNode::Nary {
            op,
            sub,
            sup,
            body,
            limits,
        } => layout_nary_arena(ast, op.into(), None, sub, sup, body, limits, arena, ctx),
        CompactNode::Accent {
            base,
            accent,
            position,
            wide,
        } => layout_accent_arena(ast, base, accent, position, wide, arena, ctx),
        CompactNode::Array {
            col_aligns,
            cells,
            num_cols,
            arraystretch_pct,
            add_jot,
            col_seps,
            row_seps,
            array_style,
        } => layout_array_arena(
            ast,
            matches!(
                ast.valid_matrix_environment(
                    id,
                    col_aligns,
                    cells,
                    num_cols,
                    arraystretch_pct,
                    add_jot,
                    array_style,
                    col_seps,
                    row_seps,
                ),
                Some((crate::ast::MatrixKind::SmallMatrix, _))
            ),
            col_aligns,
            cells,
            num_cols,
            ast.arraystretch_value(id, arraystretch_pct),
            add_jot,
            col_seps,
            row_seps,
            ast.rule_dashes(id),
            array_style,
            arena,
            ctx,
        ),
        CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
            layout_node_arena(ast, content, arena, ctx)
        },
        CompactNode::Phantom(inner, kind) => layout_phantom_arena(ast, inner, kind, arena, ctx),
        CompactNode::Reflect {
            content: inner,
            text_mode,
        } => layout_reflect_arena(ast, inner, text_mode, arena, ctx),
        CompactNode::Boxed {
            content: inner,
            bg_color,
            border_color,
            shape,
        } => {
            let bg = {
                let s = ast.str_val(bg_color);
                if s.is_empty() {
                    None
                } else {
                    Some(s.to_owned())
                }
            };
            let border = {
                let s = ast.str_val(border_color);
                if s.is_empty() {
                    None
                } else {
                    Some(s.to_owned())
                }
            };
            layout_boxed_arena(ast, inner, bg, border, shape, arena, ctx)
        },
        CompactNode::Actuarial {
            content: inner,
            text_mode,
        } => layout_actuarial_arena(ast, inner, text_mode, arena, ctx),
        CompactNode::Cancel { stroke, content } => {
            layout_cancel_arena(ast, stroke, content, arena, ctx)
        },
        CompactNode::Scaled { factor, content } => {
            layout_scaled_arena(ast, factor, content, arena, ctx)
        },
        CompactNode::RaiseBox {
            shift,
            height,
            depth,
            extents,
            content,
        } => {
            let child_id = layout_node_arena(ast, content, arena, ctx);
            let child = arena.get(child_id);
            let shift = shift.as_f64() * ctx.size();
            let width = child.width;
            let height = if extents & 1 != 0 {
                height.as_f64() * ctx.size()
            } else {
                (shift + child.height).max(0.0)
            };
            let depth = if extents & 2 != 0 {
                depth.as_f64() * ctx.size()
            } else {
                (child.depth - shift).max(0.0)
            };
            let start = arena.begin_children();
            arena.push_child(ArenaPositionedBox {
                dx: 0.0,
                dy: shift,
                id: child_id,
            });
            let children = arena.finish_children(start);
            arena.alloc(ArenaLayoutBox {
                width,
                height,
                depth,
                kind: ArenaBoxKind::HBox { children },
            })
        },
        CompactNode::Styled(style, span) => layout_styled_arena(ast, style, span, arena, ctx),
        CompactNode::Color { color, content } => {
            let child = layout_node_arena(ast, content, arena, ctx);
            layout_color_arena(ast.str_val(color), child, arena)
        },
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            let chosen = ctx
                .branch_style()
                .choose(display, text, script, script_script);
            layout_node_arena(ast, chosen, arena, ctx)
        },
        CompactNode::MathAtom { atom_type, content } => {
            let inner = layout_node_arena(ast, content, arena, ctx);
            if atom_type == MathAtomType::Ord
                && ast.attrs(content).is_none()
                && large_op_char_c(ast, content)
                    .is_some_and(crate::unicode::symbols::is_integral_operator)
            {
                center_glyph_on_axis_arena(inner, arena, ctx)
            } else {
                inner
            }
        },
        CompactNode::StructuredOperator { content, .. } => layout_node_arena(
            ast,
            content,
            arena,
            &ctx.with_styled_face(TextStyle::Normal),
        ),
        CompactNode::ColAlign(_) => arena.alloc(ArenaLayoutBox::kern(0.0)),
        CompactNode::StyleSwitch(_) => arena.alloc(ArenaLayoutBox::kern(0.0)),
        CompactNode::SizeScale(_) => arena.alloc(ArenaLayoutBox::kern(0.0)),
        CompactNode::Newline => arena.alloc(ArenaLayoutBox::kern(0.0)),
        CompactNode::Rule {
            width,
            height,
            lift,
        } => {
            let w = width.as_f64() * ctx.size();
            let h = height.as_f64() * ctx.size();
            let lift = lift.as_f64() * ctx.size();
            let rule_id = arena.alloc(ArenaLayoutBox {
                width: w,
                height: h,
                depth: 0.0,
                kind: if w > 0.0 && h > 0.0 {
                    ArenaBoxKind::Rule { thickness: h }
                } else {
                    ArenaBoxKind::Kern
                },
            });
            let start = arena.begin_children();
            arena.push_child(ArenaPositionedBox {
                dx: 0.0,
                dy: lift,
                id: rule_id,
            });
            let children = arena.finish_children(start);
            arena.alloc(ArenaLayoutBox {
                width: w,
                height: (lift + h).max(0.0),
                depth: (-lift).max(0.0),
                kind: ArenaBoxKind::HBox { children },
            })
        },
    }
}

/// The emitters recurse through boxes. Keep sibling arguments at one depth
/// regardless of their number, just as for an ordinary row. Lay them all out
/// before opening the child span so it excludes their own children.
#[inline(never)]
fn layout_arguments_arena(
    label: LayoutBoxId,
    ast: &AstArena,
    arguments: NodeSpan,
    arena: &mut LayoutArena,
    ctx: &ArenaLayoutCtx,
) -> LayoutBoxId {
    if arguments.is_empty() {
        return label;
    }
    let mut boxes = SmallVec::<[LayoutBoxId; 4]>::new();
    boxes.push(label);
    for &group in ast.children(arguments) {
        boxes.push(layout_node_arena(ast, group, arena, ctx));
    }
    let start = arena.begin_children();
    let (mut width, mut height, mut depth) = (0.0_f64, 0.0_f64, 0.0_f64);
    for id in boxes {
        arena.push_child(ArenaPositionedBox::new(width, 0.0, id));
        let child = arena.get(id);
        width += child.width;
        height = height.max(child.height);
        depth = depth.max(child.depth);
    }
    let children = arena.finish_children(start);
    arena.alloc(ArenaLayoutBox {
        width,
        height,
        depth,
        kind: ArenaBoxKind::HBox { children },
    })
}

// ── Script and fraction arena layout ─────────────────────────────────

/// Build a horizontal pair with the given space between its boxes.
fn build_hbox_arena(
    result_id: LayoutBoxId,
    body_id: LayoutBoxId,
    thin_space: f64,
    arena: &mut LayoutArena,
) -> LayoutBoxId {
    let rw = arena.get(result_id).width;
    let rh = arena.get(result_id).height;
    let rd = arena.get(result_id).depth;
    let bw = arena.get(body_id).width;
    let bh = arena.get(body_id).height;
    let bd = arena.get(body_id).depth;

    let children_start = arena.begin_children();
    arena.push_child(ArenaPositionedBox {
        dx: 0.0,
        dy: 0.0,
        id: result_id,
    });
    arena.push_child(ArenaPositionedBox {
        dx: rw + thin_space,
        dy: 0.0,
        id: body_id,
    });
    let children = arena.finish_children(children_start);

    arena.alloc(ArenaLayoutBox {
        width: rw + thin_space + bw,
        height: rh.max(bh),
        depth: rd.max(bd),
        kind: ArenaBoxKind::HBox { children },
    })
}
