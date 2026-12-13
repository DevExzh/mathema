//! Direct raster rendering: converts a LayoutBox tree into PNG or JPEG image bytes.
//!
//! Pipeline: MathExpr → LayoutBox tree → tiny_skia::Pixmap → PNG/JPEG bytes.
//! Ordinary glyphs use bounded supersampled masks. Variants use direct vector fills.
mod color;

use color::{parse_color, parse_color_checked, resolve_color};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::sync::LazyLock;

use tiny_skia::{Color, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};

use super::RenderOptions;
use super::arena::{ArenaBoxKind, LayoutArena, LayoutBoxId};
use super::fonts_registry::{self, FontId};
use super::layout::{BoxKind, LayoutBox};
use super::style::MathStyle;
use crate::ast::MathExpr;
use crate::ast::compact::CompactExpr;
use crate::error::{Diagnostic, DiagnosticCode, DiagnosticKind, DiagnosticRecord, Result};
use crate::writer::limits::OutputLimits;

pub(super) mod grid;
use grid::rasterize;

/// Integer-grid mask in y-up font coordinates, before destination placement.
#[derive(Clone, Copy, Default)]
pub(super) struct Placement {
    pub(super) xmin: i32,
    pub(super) ymin: i32,
    pub(super) width: usize,
    pub(super) height: usize,
}

type RasterGlyphKey = (FontId, char, u32);

struct RasterizedGlyph {
    metrics: Placement,
    bitmap: Vec<u8>,
}

impl RasterizedGlyph {
    fn has_ink(&self) -> bool {
        self.metrics.width != 0 && self.metrics.height != 0
    }
}

type RasterGlyphs = HashMap<RasterGlyphKey, RasterizedGlyph>;

#[derive(Default)]
struct RasterGlyphCache {
    entries: RasterGlyphs,
    bytes: usize,
}

impl RasterGlyphCache {
    fn get_or_rasterize<'a>(
        &'a mut self,
        local: &'a mut RasterGlyphs,
        key: RasterGlyphKey,
        rasterize: impl FnOnce() -> (Placement, Vec<u8>),
    ) -> &'a RasterizedGlyph {
        use std::collections::hash_map::Entry;
        let has_room = self.entries.len() < MAX_RASTER_GLYPH_CACHE_ENTRIES;
        let vacant = match self.entries.entry(key) {
            Entry::Occupied(entry) => return entry.into_mut(),
            Entry::Vacant(entry) => entry,
        };
        if local.contains_key(&key) {
            return &local[&key];
        }

        let (metrics, bitmap) = rasterize();
        let bytes = bitmap.capacity();
        let glyph = RasterizedGlyph { metrics, bitmap };
        if has_room
            && bytes <= MAX_RASTER_GLYPH_BYTES
            && bytes <= MAX_RASTER_GLYPH_CACHE_BYTES - self.bytes
        {
            self.bytes += bytes;
            vacant.insert(glyph)
        } else {
            // Keep the original per-image reuse for large glyphs and for
            // keys that do not fit the worker cache. This map dies before encoding.
            local.entry(key).or_insert(glyph)
        }
    }

    fn release(&mut self) {
        // Replacing the map releases both its entries and its backing table.
        *self = Self::default();
    }
}

// Glyph bitmaps are reusable between renders on the same worker. Keeping this
// cache thread-local avoids a lock on every glyph while avoiding the repeated
// rasterization cost of the old per-image cache. Font sizes are part of
// the key because coverage depends on the exact pixel size. Entry and
// byte caps prevent an application that renders many arbitrary sizes from
// retaining an unbounded amount of bitmap data.
const MAX_RASTER_GLYPH_CACHE_ENTRIES: usize = 4096;
const MAX_RASTER_GLYPH_CACHE_BYTES: usize = 8 * 1024 * 1024;
const MAX_RASTER_GLYPH_BYTES: usize = 256 * 1024;
thread_local! {
    static RASTER_GLYPH_CACHE: RefCell<RasterGlyphCache> = RefCell::new(RasterGlyphCache::default());
}

fn with_raster_glyph_cache<T>(f: impl FnOnce(&mut RasterGlyphCache) -> T) -> T {
    RASTER_GLYPH_CACHE.with(|cell| match cell.try_borrow_mut() {
        Ok(mut cache) => f(&mut cache),
        Err(_) => {
            // A callback or custom renderer can re-enter rasterization while
            // the worker cache is borrowed. Keep that path correct without
            // panicking or trying to share mutable cache state.
            let mut cache = RasterGlyphCache::default();
            f(&mut cache)
        },
    })
}

fn prepare_raster_glyph_cache(cache: &mut RasterGlyphCache) {
    if cache.entries.len() >= MAX_RASTER_GLYPH_CACHE_ENTRIES
        || cache.bytes >= MAX_RASTER_GLYPH_CACHE_BYTES
    {
        cache.release();
    }
}

pub(crate) fn release_thread_raster_cache() -> bool {
    RASTER_GLYPH_CACHE.with(|cell| match cell.try_borrow_mut() {
        Ok(mut cache) => {
            cache.release();
            true
        },
        Err(_) => false,
    })
}

// The PNG encoder needs straight-alpha channels while tiny-skia stores
// premultiplied RGBA. Computing the same f64 division for every channel of
// every partially transparent pixel is expensive on large images. There are
// only 255 possible non-zero, non-opaque alpha values and 256 channel values,
// so retain the exact conversion result in a small lookup table. Building the
// table with the original expression preserves byte-for-byte output, including
// the few half-way values affected by the intermediate floating-point divide.
static DEMULTIPLY_TABLE: LazyLock<[[u8; 256]; 256]> = LazyLock::new(|| {
    let mut table = [[0; 256]; 256];
    for (channel, output) in table[0].iter_mut().enumerate() {
        *output = channel as u8;
    }
    for (channel, output) in table[255].iter_mut().enumerate() {
        *output = channel as u8;
    }
    for (alpha, row) in table.iter_mut().enumerate().skip(1).take(254) {
        let factor = f64::from(alpha as u8) / 255.0;
        for (channel, output) in row.iter_mut().enumerate() {
            *output = (f64::from(channel as u8) / factor + 0.5) as u8;
        }
    }
    table
});

// JPEG output composites transparent pixels onto white after undoing
// premultiplication. Keep the original f32 arithmetic in the initializer, but
// perform the per-pixel conversion as three table reads in the hot loop.
static JPEG_CHANNEL_TABLE: LazyLock<[[u8; 256]; 256]> = LazyLock::new(|| {
    let mut table = [[0; 256]; 256];
    for (alpha, row) in table.iter_mut().enumerate() {
        if alpha == 0 {
            row.fill(255);
            continue;
        }
        if alpha == 255 {
            for (channel, output) in row.iter_mut().enumerate() {
                *output = channel as u8;
            }
            continue;
        }
        let af = alpha as f32 / 255.0;
        let inv = 1.0 - af;
        for (channel, output) in row.iter_mut().enumerate() {
            let straight = (channel as f32 / af).min(255.0);
            *output = (straight * af + 255.0 * inv) as u8;
        }
    }
    table
});

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// Supported raster image formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageFormat {
    /// PNG (lossless, supports transparency).
    Png,
    /// JPEG (lossy, no transparency).
    Jpeg,
}

/// Default raster area budget (25,165,824 pixels, at most 96 MiB of RGBA pixels).
pub const DEFAULT_MAX_PIXELS: usize = 24 * 1024 * 1024;

const MAX_DIMENSION: u32 = 8192;
const MIN_FIT_RATIO: f64 = 0.25;

/// Limits applied before allocating a raster canvas. When the requested width
/// exceeds `max_width`, fit both dimensions proportionally to the width, the
/// 8,192-pixel side ceiling and the pixel budget, down to 25% of the requested
/// scale. Images already within the width limit retain their requested scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct RasterLimits {
    /// Maximum number of pixels allocated for one image.
    pub max_pixels: usize,
    /// Maximum fitted width in pixels (1–8192, default 8192).
    pub max_width: u32,
}

impl Default for RasterLimits {
    fn default() -> Self {
        Self::with_max_pixels(DEFAULT_MAX_PIXELS)
    }
}

impl RasterLimits {
    const fn encoded_limits(self) -> OutputLimits {
        if self.max_pixels == usize::MAX {
            return OutputLimits::unlimited();
        }
        // RGBA PNG needs four bytes per pixel, one filter byte per row,
        // and framing. Leave headroom for DEFLATE blocks, chunks and JPEG.
        OutputLimits::with_max_bytes(self.max_pixels.saturating_mul(8).saturating_add(64 * 1024))
    }

    /// Permit any encoded length and any area within the hard per-side ceiling.
    pub const fn unlimited() -> Self {
        Self::with_max_pixels(usize::MAX)
    }

    /// Choose the maximum output width. Rendering rejects values outside 1–8192.
    #[must_use]
    pub const fn with_max_width(mut self, max_width: u32) -> Self {
        self.max_width = max_width;
        self
    }

    /// Return limits with a caller-selected pixel allocation ceiling.
    #[must_use]
    pub const fn with_max_pixels(max_pixels: usize) -> Self {
        Self {
            max_pixels,
            max_width: MAX_DIMENSION,
        }
    }
}

/// Pixel, output-byte, and cancellation controls for a raster request.
///
/// [`RasterLimits`] remains a small copyable value for callers that only need
/// a pixel ceiling. This type carries the optional request state required by
/// service hosts and is accepted by the `*_with_request_limits` entry points.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct RasterRequestLimits {
    pixels: RasterLimits,
    output: OutputLimits,
}

impl Default for RasterRequestLimits {
    fn default() -> Self {
        Self::from(RasterLimits::default())
    }
}

impl From<RasterLimits> for RasterRequestLimits {
    fn from(pixels: RasterLimits) -> Self {
        Self {
            pixels,
            output: pixels.encoded_limits(),
        }
    }
}

impl RasterRequestLimits {
    /// Start a request with the default pixel ceiling.
    #[must_use]
    pub const fn new() -> Self {
        Self::with_max_pixels(DEFAULT_MAX_PIXELS)
    }

    /// Start a request with a caller-selected pixel ceiling.
    #[must_use]
    pub const fn with_max_pixels(max_pixels: usize) -> Self {
        let pixels = RasterLimits::with_max_pixels(max_pixels);
        Self {
            pixels,
            output: pixels.encoded_limits(),
        }
    }

    /// Apply a shared output byte budget and cancellation policy.
    #[must_use]
    pub fn with_output_limits(mut self, output: OutputLimits) -> Self {
        self.output = output;
        self
    }

    /// Share cancellation with a request control while retaining this pixel budget.
    /// To charge work, run the render inside [`crate::RequestControl::scope`].
    #[must_use]
    pub fn with_request_control(self, control: &crate::RequestControl) -> Self {
        Self {
            output: self.output.with_request_control(control),
            ..self
        }
    }

    /// Return the pixel allocation limits carried by this request.
    #[must_use]
    pub const fn pixels(&self) -> RasterLimits {
        self.pixels
    }

    pub(crate) fn check_cancelled(&self) -> Result<()> {
        self.output.check_cancelled()?;
        crate::error::request_checkpoint(0)
    }
}

/// Options for rasterized image output.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct RasterOptions {
    /// SVG/layout rendering options (font size, display mode, colors).
    pub render: RenderOptions,
    /// Output image format.
    pub format: ImageFormat,
    /// Finite, positive DPI scale factor. 1.0 = 96 DPI, 2.0 = Retina/192 DPI.
    pub scale: f64,
    /// Background color as RGBA. `None` = transparent (PNG) or white (JPEG).
    pub background: Option<[u8; 4]>,
    /// JPEG quality (1–100). Ignored for PNG.
    pub quality: u8,
    /// PNG compression (default [`PngCompression::Balanced`], level 6
    /// without a row filter). Ignored, and not validated, for JPEG.
    pub png_compression: PngCompression,
}

/// How a PNG is compressed: the DEFLATE level and the row filter, which
/// trade encoding time for file size. The pixels are the same at every
/// setting.
///
/// Measured on 1,582 rendered formulas (the repository's test formulas and a
/// sample of the fuzz corpora) at 16px, transparent background, with the
/// `png` 0.18 encoder. Bytes and encode instructions (callgrind `Ir`, encoder
/// only) are totals relative to level 6 with adaptive filtering, the `png`
/// crate's own default, which wrote 1,237,024 B in 5.59 G`Ir` at scale 1 and
/// 2,748,740 B in 11.55 G`Ir` at scale 2:
///
/// | setting | bytes, scale 1 | `Ir`, scale 1 | bytes, scale 2 | `Ir`, scale 2 |
/// |---|---|---|---|---|
/// | [`None`](Self::None) | 9.15 | 0.008 | 16.1 | 0.016 |
/// | [`Fastest`](Self::Fastest) | 1.33 | 0.018 | 1.35 | 0.022 |
/// | [`Fast`](Self::Fast) | 1.16 | 0.037 | 1.16 | 0.051 |
/// | level 6, adaptive filtering | 1 | 1 | 1 | 1 |
/// | [`Balanced`](Self::Balanced): level 6, no filter | 0.811 | 0.939 | 0.813 | 0.928 |
/// | level 9, adaptive filtering | 0.966 | 1.67 | 0.979 | 1.80 |
/// | [`High`](Self::High): level 9, no filter | 0.785 | 1.50 | 0.799 | 1.60 |
/// | level 6, minimum-entropy filtering | 0.967 | 1.19 | 0.980 | 1.18 |
///
/// On a white background the unfiltered level 6 wrote 0.854 (scale 1) and
/// 0.884 (scale 2) of the bytes in 0.965 and 0.960 of the instructions, and
/// [`Fast`](Self::Fast) 1.55 and 1.67 of the bytes. A second sample of 400
/// formulas gave level 6 unfiltered 12–21% fewer bytes and 4–9% fewer
/// encoder instructions than level 6 adaptive, smaller on every image.
/// Rendered math is mostly flat runs that DEFLATE matches well unfiltered,
/// so the default is [`Balanced`](Self::Balanced), level 6 without a filter.
/// `PngCompression::custom(6, PngFilter::Adaptive)` is the `png` crate's
/// default.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PngCompression {
    /// Stored, uncompressed DEFLATE blocks without filtering: the fastest
    /// and by far the largest.
    None,
    /// The `fdeflate` ultra-fast compressor with the `Up` filter.
    Fastest,
    /// The `fdeflate` ultra-fast compressor with adaptive filtering.
    Fast,
    /// DEFLATE level 6 without a row filter: the default.
    #[default]
    Balanced,
    /// DEFLATE level 9 without a row filter.
    High,
    /// A DEFLATE level from 1 (fastest) to 9 (smallest) with the given row
    /// filter, or level 0, stored blocks, whose rows are never filtered.
    /// Build it with [`PngCompression::custom`].
    #[non_exhaustive]
    Custom {
        /// The DEFLATE level, 0 to 9.
        level: u8,
        /// The row filter, unused at level 0.
        filter: PngFilter,
    },
}

/// The PNG row filter, which predicts each byte from its neighbours before
/// DEFLATE compresses the difference.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PngFilter {
    /// No prediction.
    None,
    /// Predict from the pixel to the left.
    Sub,
    /// Predict from the pixel above.
    Up,
    /// Predict from the mean of the pixels to the left and above.
    Average,
    /// Predict with the Paeth predictor.
    Paeth,
    /// Choose a filter for each row by the sum of absolute differences.
    #[default]
    Adaptive,
    /// Choose a filter for each row by the entropy of the filtered bytes.
    MinEntropy,
}

impl PngCompression {
    /// A DEFLATE level from 0 to 9 with a row filter. A level above 9 is an
    /// error when a PNG is encoded; level 0 stores the rows unfiltered.
    #[must_use]
    pub const fn custom(level: u8, filter: PngFilter) -> Self {
        Self::Custom { level, filter }
    }

    /// The settings of the `png` encoder.
    fn encoder_settings(self) -> Result<(png::DeflateCompression, png::Filter)> {
        Ok(match self {
            Self::None => (
                png::DeflateCompression::NoCompression,
                png::Filter::NoFilter,
            ),
            Self::Fastest => (png::DeflateCompression::FdeflateUltraFast, png::Filter::Up),
            Self::Fast => (
                png::DeflateCompression::FdeflateUltraFast,
                png::Filter::Adaptive,
            ),
            Self::Balanced => (png::DeflateCompression::Level(6), png::Filter::NoFilter),
            Self::High => (png::DeflateCompression::Level(9), png::Filter::NoFilter),
            Self::Custom { level, filter } => {
                let deflate = match level {
                    0 => png::DeflateCompression::NoCompression,
                    1..=9 => png::DeflateCompression::Level(level),
                    _ => {
                        return Err(crate::error::Error::Render {
                            message: format!("PNG compression level {level} is not 0 to 9"),
                        });
                    },
                };
                let filter = match filter {
                    PngFilter::None => png::Filter::NoFilter,
                    PngFilter::Sub => png::Filter::Sub,
                    PngFilter::Up => png::Filter::Up,
                    PngFilter::Average => png::Filter::Avg,
                    PngFilter::Paeth => png::Filter::Paeth,
                    PngFilter::Adaptive => png::Filter::Adaptive,
                    PngFilter::MinEntropy => png::Filter::MinEntropy,
                };
                (deflate, filter)
            },
        })
    }
}

impl Default for RasterOptions {
    fn default() -> Self {
        Self {
            render: RenderOptions::default(),
            format: ImageFormat::Png,
            scale: 1.0,
            background: None,
            quality: 90,
            png_compression: PngCompression::Balanced,
        }
    }
}

impl RasterOptions {
    /// Builder: set the layout rendering options.
    #[must_use]
    pub fn with_render(mut self, render: RenderOptions) -> Self {
        self.render = render;
        self
    }

    /// Builder: set the output image format.
    #[must_use]
    pub fn with_format(mut self, format: ImageFormat) -> Self {
        self.format = format;
        self
    }

    /// Builder: set the DPI scale factor (1.0 = 96 DPI).
    #[must_use]
    pub fn with_scale(mut self, scale: f64) -> Self {
        self.scale = scale;
        self
    }

    /// Builder: set the RGBA background, or `None` for the format's default
    /// (transparent PNG, white JPEG).
    #[must_use]
    pub fn with_background(mut self, background: impl Into<Option<[u8; 4]>>) -> Self {
        self.background = background.into();
        self
    }

    /// Builder: set the JPEG quality (1–100).
    #[must_use]
    pub fn with_quality(mut self, quality: u8) -> Self {
        self.quality = quality;
        self
    }

    /// Builder: set how a PNG is compressed.
    #[must_use]
    pub fn with_png_compression(mut self, png_compression: PngCompression) -> Self {
        self.png_compression = png_compression;
        self
    }

    /// Validate the numeric options used to size the output image.
    pub(crate) fn validate(&self) -> Result<()> {
        self.render.validate()?;
        if !self.scale.is_finite() || self.scale <= 0.0 {
            return Err(crate::error::Error::Render {
                message: "scale must be finite and greater than zero".into(),
            });
        }
        if self.format == ImageFormat::Png {
            self.png_compression.encoder_settings()?;
        }
        let effective_scale = self.render.font_size_px * self.scale;
        if !effective_scale.is_finite() || effective_scale <= 0.0 {
            return Err(crate::error::Error::Render {
                message: "font_size_px multiplied by scale must be finite and greater than zero"
                    .into(),
            });
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Render a math expression directly to raster image bytes (PNG or JPEG).
pub fn render_to_image(expr: &MathExpr, options: &RasterOptions) -> Result<Vec<u8>> {
    render_to_image_with_limits(expr, options, &RasterLimits::default())
}

/// Render a math expression while enforcing a caller-selected pixel budget.
pub fn render_to_image_with_limits(
    expr: &MathExpr,
    options: &RasterOptions,
    limits: &RasterLimits,
) -> Result<Vec<u8>> {
    render_to_image_with_request_limits(expr, options, &(*limits).into())
}

/// Render a math expression with pixel, output-byte, and cancellation limits.
pub fn render_to_image_with_request_limits(
    expr: &MathExpr,
    options: &RasterOptions,
    limits: &RasterRequestLimits,
) -> Result<Vec<u8>> {
    render_heap_image(expr, options, limits, false).map(|(image, _)| image)
}

/// Render a compact math expression directly to raster image bytes (PNG or JPEG).
pub fn render_to_image_compact(expr: &CompactExpr, options: &RasterOptions) -> Result<Vec<u8>> {
    render_to_image_compact_with_limits(expr, options, &RasterLimits::default())
}

/// Render a compact expression while enforcing a caller-selected pixel budget.
pub fn render_to_image_compact_with_limits(
    expr: &CompactExpr,
    options: &RasterOptions,
    limits: &RasterLimits,
) -> Result<Vec<u8>> {
    render_to_image_compact_with_request_limits(expr, options, &(*limits).into())
}

/// Render a compact expression with pixel, output-byte, and cancellation limits.
pub fn render_to_image_compact_with_request_limits(
    expr: &CompactExpr,
    options: &RasterOptions,
    limits: &RasterRequestLimits,
) -> Result<Vec<u8>> {
    render_compact_image(expr, options, limits, false, super::AstCheck::Graph)
        .map(|(image, _)| image)
}

/// Render a math expression to raster bytes and report missing glyphs and
/// unsupported raster colors.
///
/// The image bytes are identical to [`render_to_image`]. The diagnostic route
/// keeps the historical black fallback for an invalid CSS color while making
/// that fallback visible to callers. SVG accepts arbitrary CSS color strings
/// and therefore reports only missing embedded glyphs.
pub fn render_to_image_with_diagnostics(
    expr: &MathExpr,
    options: &RasterOptions,
) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
    render_to_image_with_diagnostics_and_limits(expr, options, &RasterLimits::default())
}

/// Render a math expression with diagnostics and a caller-selected pixel budget.
pub fn render_to_image_with_diagnostics_and_limits(
    expr: &MathExpr,
    options: &RasterOptions,
    limits: &RasterLimits,
) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
    render_to_image_with_diagnostics_and_request_limits(expr, options, &(*limits).into())
}

/// Render a math expression with diagnostics and request limits.
pub fn render_to_image_with_diagnostics_and_request_limits(
    expr: &MathExpr,
    options: &RasterOptions,
    limits: &RasterRequestLimits,
) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
    render_heap_image(expr, options, limits, true)
}

/// Render a compact math expression to raster bytes and report missing glyphs
/// and unsupported raster colors.
///
/// The image bytes are identical to [`render_to_image_compact`].
pub fn render_to_image_compact_with_diagnostics(
    expr: &CompactExpr,
    options: &RasterOptions,
) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
    render_to_image_compact_with_diagnostics_and_limits(expr, options, &RasterLimits::default())
}

/// Render a compact expression with diagnostics and a caller-selected pixel budget.
pub fn render_to_image_compact_with_diagnostics_and_limits(
    expr: &CompactExpr,
    options: &RasterOptions,
    limits: &RasterLimits,
) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
    render_to_image_compact_with_diagnostics_and_request_limits(expr, options, &(*limits).into())
}

/// Render a compact expression with diagnostics and request limits.
pub fn render_to_image_compact_with_diagnostics_and_request_limits(
    expr: &CompactExpr,
    options: &RasterOptions,
    limits: &RasterRequestLimits,
) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
    render_compact_image(expr, options, limits, true, super::AstCheck::Graph)
}

fn render_heap_image(
    expr: &MathExpr,
    options: &RasterOptions,
    limits: &RasterRequestLimits,
    diagnostics: bool,
) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
    options.validate()?;
    limits.check_cancelled()?;
    crate::ast::validate_ast_depth(expr)?;
    // Controlled requests need the same work charges as heap preparation.
    // Keep direct heap layout and painting for unattributed trees outside a
    // control scope. Compaction adds a Row per ordinary table cell, so it
    // would reject some valid heap trees (see deepest_multiline_cells_fit_box_walks).
    if crate::error::request_controlled() || crate::ast::has_attributes(expr) {
        return render_compact_image(
            &CompactExpr::from_math_expr_after_validation(expr)?,
            options,
            limits,
            diagnostics,
            super::AstCheck::Compacted,
        );
    }
    let style = if options.render.is_display(expr) {
        MathStyle::Display
    } else {
        MathStyle::Text
    };
    limits.check_cancelled()?;
    // `validate_ast_depth` above checked the whole tree before any layout.
    let root = super::layout::layout_expr_validated(expr, style, &options.render);
    limits.check_cancelled()?;
    let mut records = if diagnostics {
        raster_diagnostics(&root, &options.render.fg_color)
    } else {
        Vec::new()
    };
    let (image, warning) =
        rasterize_layout_with_output(&root, options, &limits.pixels, &limits.output)?;
    if diagnostics {
        records.extend(warning);
    }
    Ok((image, records))
}

fn render_compact_image(
    expr: &CompactExpr,
    options: &RasterOptions,
    limits: &RasterRequestLimits,
    diagnostics: bool,
    check: super::AstCheck,
) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
    options.validate()?;
    limits.check_cancelled()?;
    super::with_pooled_arena(|arena| {
        let (root, _) =
            super::layout_for_render(expr, &options.render, arena, Some(&limits.output), check)?;
        render_layout(arena, root, options, limits, diagnostics)
    })
}

/// Charge the expanded layout before either diagnostics or rasterization.
/// A prepared image starts here, without paying for the AST a second time.
pub(super) fn render_layout(
    arena: &LayoutArena,
    root: LayoutBoxId,
    options: &RasterOptions,
    limits: &RasterRequestLimits,
    diagnostics: bool,
) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
    limits.output.check_cancelled()?;
    super::charge_prepared_render_work(arena)?;
    let mut records = if diagnostics {
        raster_diagnostics_arena(arena, root, &options.render.fg_color)
    } else {
        Vec::new()
    };
    let (image, warning) =
        rasterize_layout_arena_with_output(arena, root, options, &limits.pixels, &limits.output)?;
    if diagnostics {
        records.extend(warning);
    }
    Ok((image, records))
}

fn invalid_color_diagnostic(role: &str, color: &str) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Warning,
        message: format!(
            "unsupported raster {role} color {color:?}; raster output falls back to black"
        ),
        span: None,
    }
}

fn record_color(
    role: &str,
    color: &str,
    seen: &mut HashSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if parse_color_checked(color).is_none() {
        let key = format!("{role}\0{color}");
        if seen.insert(key) {
            diagnostics.push(invalid_color_diagnostic(role, color));
        }
    }
}

fn raster_diagnostics(root: &LayoutBox, foreground: &str) -> Vec<Diagnostic> {
    let mut diagnostics = super::missing_glyph_diagnostics(root);
    let mut seen = HashSet::new();
    record_color("foreground", foreground, &mut seen, &mut diagnostics);
    collect_raster_colors(root, &mut seen, &mut diagnostics);
    diagnostics
}

fn collect_raster_colors(
    layout: &LayoutBox,
    seen: &mut HashSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    match &layout.kind {
        BoxKind::Color { color, child } => {
            record_color("expression", color, seen, diagnostics);
            collect_raster_colors(&child.layout, seen, diagnostics);
        },
        BoxKind::Boxed {
            bg_color,
            border_color,
            child,
            ..
        } => {
            if let Some(color) = bg_color {
                record_color("box background", color, seen, diagnostics);
            }
            if let Some(color) = border_color {
                record_color("box border", color, seen, diagnostics);
            }
            collect_raster_colors(&child.layout, seen, diagnostics);
        },
        BoxKind::HBox { children } | BoxKind::VBox { children } => {
            for child in children {
                collect_raster_colors(&child.layout, seen, diagnostics);
            }
        },
        BoxKind::Reflected { child } => collect_raster_colors(&child.layout, seen, diagnostics),
        BoxKind::Glyph { .. }
        | BoxKind::Rule { .. }
        | BoxKind::Kern
        | BoxKind::Delimiter { .. }
        | BoxKind::SvgPath(_)
        | BoxKind::Phantom
        | BoxKind::TextRun { .. } => {},
    }
}

fn raster_diagnostics_arena(
    arena: &LayoutArena,
    root: LayoutBoxId,
    foreground: &str,
) -> Vec<Diagnostic> {
    raster_diagnostic_records_arena(arena, root, foreground)
        .into_iter()
        .map(|record| Diagnostic {
            kind: record.kind,
            message: record.message,
            span: record.span,
        })
        .collect()
}

pub(crate) fn raster_records_for_output(
    arena: &LayoutArena,
    root: LayoutBoxId,
    options: &RasterOptions,
    limits: &RasterLimits,
) -> Result<Vec<DiagnosticRecord>> {
    let mut records = raster_diagnostic_records_arena(arena, root, &options.render.fg_color);
    // Diagnostics also describe formulas too tall or wide to allocate.
    if let Ok(canvas) = RasterCanvas::for_arena(arena, root, options, limits)
        && let Some(warning) = canvas.warning()
    {
        records.push(DiagnosticRecord::from_owned_write(
            warning,
            DiagnosticCode::RenderDownscaled,
        ));
    }
    Ok(records)
}

pub(crate) fn raster_diagnostic_records_arena(
    arena: &LayoutArena,
    root: LayoutBoxId,
    foreground: &str,
) -> Vec<DiagnosticRecord> {
    let mut records = super::missing_glyph_diagnostics_arena(arena, root)
        .into_iter()
        .map(|diagnostic| {
            DiagnosticRecord::from_owned_write(diagnostic, DiagnosticCode::RenderMissingGlyph)
        })
        .collect::<Vec<_>>();
    let mut seen = HashSet::new();
    if parse_color_checked(foreground).is_none() {
        seen.insert(format!("foreground\0{foreground}"));
        records.push(DiagnosticRecord::from_owned_write(
            invalid_color_diagnostic("foreground", foreground),
            DiagnosticCode::RenderColorFallback,
        ));
    }
    collect_raster_color_records(arena, root, &mut seen, &mut records);
    records
}

fn collect_raster_color_records(
    arena: &LayoutArena,
    id: LayoutBoxId,
    seen: &mut HashSet<String>,
    records: &mut Vec<DiagnosticRecord>,
) {
    let mut record = |role: &str, value: &str| {
        if parse_color_checked(value).is_none() {
            let key = format!("{role}\0{value}");
            if seen.insert(key) {
                records.push(DiagnosticRecord::from_owned_write(
                    invalid_color_diagnostic(role, value),
                    DiagnosticCode::RenderColorFallback,
                ));
            }
        }
    };
    match &arena.get(id).kind {
        ArenaBoxKind::Color { color, child } => {
            record("expression", color);
            collect_raster_color_records(arena, *child, seen, records);
        },
        ArenaBoxKind::Boxed {
            bg_color,
            border_color,
            child,
            ..
        } => {
            if let Some(color) = bg_color {
                record("box background", color);
            }
            if let Some(color) = border_color {
                record("box border", color);
            }
            collect_raster_color_records(arena, *child, seen, records);
        },
        ArenaBoxKind::HBox { children } | ArenaBoxKind::VBox { children } => {
            for child in arena.children(*children) {
                collect_raster_color_records(arena, child.id, seen, records);
            }
        },
        ArenaBoxKind::Reflected { child } => {
            collect_raster_color_records(arena, *child, seen, records);
        },
        _ => {},
    }
}

/// Recursively compute the horizontal extent of all visible content in a layout
/// tree.  Returns `(min_x, max_x)` in **em units** relative to the tree root's
/// origin.  Invisible nodes (`Kern`, `Phantom`) are skipped.
#[cfg(test)]
fn compute_x_bounds(layout: &LayoutBox, x: f64) -> (f64, f64) {
    match &layout.kind {
        // Visible leaf nodes: occupy [x, x + width].
        BoxKind::Glyph { .. }
        | BoxKind::TextRun { .. }
        | BoxKind::Rule { .. }
        | BoxKind::Delimiter { .. }
        | BoxKind::SvgPath(_) => (x, x + layout.width),

        // Container nodes: recurse into children.
        BoxKind::HBox { children } | BoxKind::VBox { children } => {
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            for child in children {
                let (cmin, cmax) = compute_x_bounds(&child.layout, x + child.dx);
                if cmin < lo {
                    lo = cmin;
                }
                if cmax > hi {
                    hi = cmax;
                }
            }
            // If there are no children, fall back to the box's own extent.
            if lo > hi {
                (x, x + layout.width)
            } else {
                (lo, hi)
            }
        },

        // Color wrapper: recurse into the single child.
        BoxKind::Color { child, .. } => compute_x_bounds(&child.layout, x + child.dx),

        // Boxed wrapper: recurse into the single child but also account for the
        // box border itself.
        BoxKind::Boxed { child, .. } => {
            let (cmin, cmax) = compute_x_bounds(&child.layout, x + child.dx);
            (cmin.min(x), cmax.max(x + layout.width))
        },
        BoxKind::Reflected { child } => {
            let (cmin, cmax) = compute_x_bounds(&child.layout, x + child.dx);
            let left = x + layout.width - (cmax - x);
            let right = x + layout.width - (cmin - x);
            (left, right)
        },

        // Invisible nodes contribute no visible content.
        BoxKind::Kern | BoxKind::Phantom => (f64::INFINITY, f64::NEG_INFINITY),
    }
}

fn svg_dimension(pixels: f64) -> f64 {
    (pixels * 1000.0).round() / 1000.0
}

struct RasterCanvas {
    width: u32,
    height: u32,
    em: f64,
    origin_x: f64,
    baseline: f64,
    requested_width: f64,
}

impl RasterCanvas {
    fn fit(
        (left, width): (f64, f64),
        height: f64,
        depth: f64,
        options: &RasterOptions,
        limits: &RasterLimits,
    ) -> Result<Self> {
        if !(1..=MAX_DIMENSION).contains(&limits.max_width) {
            return Err(crate::Error::Render {
                message: format!("max_width must be in 1..={MAX_DIMENSION}"),
            });
        }
        let width_em = width + 2.0 * super::CANVAS_PADDING_EM;
        let requested_em = options.render.font_size_px * options.scale;
        // Match the SVG viewport, including its three decimal places, before
        // rounding up to whole raster pixels.
        let width_at = |em| svg_dimension(width * em + 2.0 * (super::CANVAS_PADDING_EM * em));
        let requested_width = width_at(requested_em);
        let mut em = requested_em.min(f64::from(limits.max_width) / width_em);
        let height_at =
            |em| svg_dimension(height * em + depth * em + 2.0 * (super::CANVAS_PADDING_EM * em));
        if !requested_width.is_finite() || !height_at(em).is_finite() {
            return Err(crate::Error::Render {
                message: "non-finite raster canvas dimensions".into(),
            });
        }
        let minimum_em = requested_em * MIN_FIT_RATIO;
        if em < minimum_em {
            return Err(crate::Error::Render {
                message: format!(
                    "fitting {:.0} px into {} px would shrink the formula below 25% of its requested scale. For readable output, split the expression or use SVG.",
                    requested_width.ceil(),
                    limits.max_width
                ),
            });
        }
        let dimensions_at = |em| {
            (
                width_at(em).ceil().clamp(1.0, f64::from(limits.max_width)) as u32,
                height_at(em).ceil().max(1.0) as u32,
            )
        };
        let fits =
            |(w, h): (u32, u32)| h <= MAX_DIMENSION && w as usize * h as usize <= limits.max_pixels;
        if requested_width > f64::from(limits.max_width) && !fits(dimensions_at(em)) {
            let (w, h) = dimensions_at(minimum_em);
            check_pixmap_limits(w, h, MAX_DIMENSION, limits)?;
            // Rounding each side up can put a continuous area fit over budget.
            // Find the largest scale whose actual allocation fits, including
            // the exact readability boundary.
            let (mut low, mut high) = (minimum_em, em);
            loop {
                let mid = low.midpoint(high);
                if mid == low || mid == high {
                    break;
                }
                if fits(dimensions_at(mid)) {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            em = low;
        }
        let (width, height_px) = dimensions_at(em);
        check_pixmap_limits(width, height_px, MAX_DIMENSION, limits)?;
        Ok(Self {
            width,
            height: height_px,
            em,
            // Split the final fractional pixel equally between the side margins.
            origin_x: (super::CANVAS_PADDING_EM - left) * em
                + (f64::from(width) - width_em * em) / 2.0,
            baseline: (height + super::CANVAS_PADDING_EM) * em,
            requested_width,
        })
    }

    fn for_arena(
        arena: &LayoutArena,
        root: LayoutBoxId,
        options: &RasterOptions,
        limits: &RasterLimits,
    ) -> Result<Self> {
        let (left, width, height, depth) = super::emit::canvas_bounds_px_arena(arena, root, 1.0);
        Self::fit((left, width), height, depth, options, limits)
    }

    fn warning(&self) -> Option<Diagnostic> {
        (self.requested_width > f64::from(self.width)).then(|| Diagnostic {
            kind: DiagnosticKind::Warning,
            message: format!(
                "downscaled raster from {:.0} px wide to {} px",
                self.requested_width.ceil(),
                self.width
            ),
            span: None,
        })
    }
}

#[cfg(test)]
fn rasterize_layout(
    root: &LayoutBox,
    options: &RasterOptions,
    limits: &RasterLimits,
) -> Result<Vec<u8>> {
    rasterize_layout_with_output(root, options, limits, &limits.encoded_limits())
        .map(|(image, _)| image)
}

fn rasterize_layout_with_output(
    root: &LayoutBox,
    options: &RasterOptions,
    limits: &RasterLimits,
    output: &OutputLimits,
) -> Result<(Vec<u8>, Option<Diagnostic>)> {
    output.check_bytes(0)?;
    let (left, width, height, depth) = super::emit::canvas_bounds_px(root, 1.0);
    let canvas = RasterCanvas::fit((left, width), height, depth, options, limits)?;
    paint_canvas(canvas, options, output, |pixmap, ctx, x, y| {
        emit_raster_box(pixmap, ctx, root, x, y, HorizontalTransform::identity());
    })
}

fn rasterize_layout_arena_with_output(
    arena: &LayoutArena,
    root: LayoutBoxId,
    options: &RasterOptions,
    limits: &RasterLimits,
    output: &OutputLimits,
) -> Result<(Vec<u8>, Option<Diagnostic>)> {
    output.check_bytes(0)?;
    let canvas = RasterCanvas::for_arena(arena, root, options, limits)?;
    paint_canvas(canvas, options, output, |pixmap, ctx, x, y| {
        emit_raster_box_arena(
            pixmap,
            ctx,
            arena,
            root,
            x,
            y,
            HorizontalTransform::identity(),
        );
    })
}

fn paint_canvas(
    canvas: RasterCanvas,
    options: &RasterOptions,
    output: &OutputLimits,
    draw: impl FnOnce(&mut Pixmap, &mut RasterCtx<'_>, f64, f64),
) -> Result<(Vec<u8>, Option<Diagnostic>)> {
    let (width, height, em) = (canvas.width, canvas.height, canvas.em);
    let mut pixmap = Pixmap::new(width, height).ok_or_else(|| crate::error::Error::Render {
        message: format!("failed to create {width}x{height} pixmap"),
    })?;

    // Fill background
    let bg = match options.background {
        Some(rgba) => Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]),
        None => match options.format {
            ImageFormat::Png => Color::from_rgba8(0, 0, 0, 0), // transparent
            ImageFormat::Jpeg => Color::from_rgba8(255, 255, 255, 255), // white
        },
    };
    pixmap.fill(bg);

    let fg = parse_color(&options.render.fg_color);

    with_raster_glyph_cache(|cache| {
        prepare_raster_glyph_cache(cache);
        let mut ctx = RasterCtx {
            em,
            fg,
            cache,
            local_glyphs: RasterGlyphs::default(),
            glyph_rgba_buf: Vec::new(),
            output,
            work: 0,
            failure: None,
        };

        draw(&mut pixmap, &mut ctx, canvas.origin_x, canvas.baseline);
        if let Some(error) = ctx.failure {
            return Err(error);
        }

        Ok(())
    })?;
    Ok((encode_image(pixmap, options, output)?, canvas.warning()))
}

fn check_pixmap_limits(
    width: u32,
    height: u32,
    max_dimension: u32,
    limits: &RasterLimits,
) -> Result<()> {
    if width > max_dimension || height > max_dimension {
        return Err(crate::error::Error::Render {
            message: format!(
                "image dimensions {width}x{height} exceed maximum of {max_dimension}x{max_dimension}"
            ),
        });
    }
    let pixels = usize::try_from(width)
        .ok()
        .and_then(|width| {
            usize::try_from(height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .ok_or_else(|| crate::error::Error::Render {
            message: "image pixel count overflowed the platform size limit".into(),
        })?;
    if pixels > limits.max_pixels {
        return Err(crate::Error::PixelLimit {
            pixels,
            limit: limits.max_pixels,
        });
    }
    Ok(())
}

struct RasterCtx<'a> {
    em: f64,
    fg: Color,
    cache: &'a mut RasterGlyphCache,
    local_glyphs: RasterGlyphs,
    /// Reusable RGBA buffer for glyph compositing (avoids per-glyph Pixmap allocation).
    glyph_rgba_buf: Vec<u8>,
    output: &'a OutputLimits,
    work: usize,
    failure: Option<crate::Error>,
}

impl RasterCtx<'_> {
    fn checkpoint(&mut self) -> bool {
        if self.failure.is_some() {
            return false;
        }
        self.work = self.work.saturating_add(1);
        if self.work.is_multiple_of(256) {
            if let Err(error) = self.output.check_bytes(0) {
                self.failure = Some(error);
                return false;
            }
            if let Err(error) = crate::error::request_checkpoint(1) {
                self.failure = Some(error);
                return false;
            }
        }
        true
    }
}

/// Paint-time horizontal transform used by reflected boxes.
///
/// Coordinates passed through the layout tree stay in their original space;
/// this affine map is applied only when a primitive is painted. Keeping the
/// transform in the existing bounded target pixmap avoids allocating a second
/// pixmap for every reflection (and preserves ink outside an arbitrary margin).
#[derive(Clone, Copy)]
struct HorizontalTransform {
    sign: f64,
    offset: f64,
}

impl HorizontalTransform {
    const fn identity() -> Self {
        Self {
            sign: 1.0,
            offset: 0.0,
        }
    }

    #[inline]
    fn map(self, x: f64) -> f64 {
        self.sign * x + self.offset
    }

    /// Compose a reflection around the box `[origin, origin + width]`.
    #[inline]
    fn reflect(self, origin: f64, width: f64) -> Self {
        Self {
            sign: -self.sign,
            offset: self.sign * (2.0 * origin + width) + self.offset,
        }
    }
}

fn emit_raster_box(
    pixmap: &mut Pixmap,
    ctx: &mut RasterCtx<'_>,
    layout: &LayoutBox,
    x: f64,
    y: f64, // baseline position (y-down)
    xform: HorizontalTransform,
) {
    if !ctx.checkpoint() {
        return;
    }
    let em = ctx.em;
    let fg = ctx.fg;
    match &layout.kind {
        BoxKind::Glyph {
            ch,
            size,
            italic,
            font,
        } => {
            // For large operators at display size, use MATH table variant glyphs
            // for better quality (properly designed display glyphs vs scaled base).
            let used_variant = if *font == FontId::MathDisplay {
                if let Some(variant) = super::glyph_variants::display_operator_variant(*ch) {
                    let font_size_px = em * size / super::metrics::display_op_scale(*ch);
                    draw_glyph_variant(pixmap, fg, variant.glyph_id, font_size_px, x, y, xform);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if !used_variant {
                let font_size_px = (em * size).max(1.0) as f32;
                draw_glyph(pixmap, ctx, *ch, font_size_px, x, y, *italic, *font, xform);
            }
        },

        BoxKind::TextRun {
            text,
            size,
            italic,
            text_style,
        } => {
            let font = fonts_registry::font_for_text_run(*text_style);
            let font_size_px = (em * size).max(1.0) as f32;
            let mut cx = x;
            for ch in text.chars() {
                // Use the same metric lookup as layout_text_run to keep
                // glyph positions consistent with the layout pass.
                if let Some(width) = crate::unicode::math_space_width(ch) {
                    cx += width.as_f64() * size * em;
                    continue;
                }
                let m = fonts_registry::text_metrics(ch, *italic, font);
                draw_glyph(pixmap, ctx, ch, font_size_px, cx, y, *italic, font, xform);
                cx += m.run_advance(ch) * size * em;
            }
        },

        BoxKind::HBox { children } | BoxKind::VBox { children } => {
            for child in children {
                let cx = x + child.dx * em;
                let cy = y - child.dy * em; // dy positive = up in TeX, subtract for y-down
                emit_raster_box(pixmap, ctx, &child.layout, cx, cy, xform);
            }
        },

        BoxKind::Rule { thickness } => {
            let th_px = (thickness * em) as f32;
            let w_px = (layout.width * em) as f32;
            let ry = (y - layout.height * em) as f32;
            // Guard against degenerate rects.
            let rw = w_px.max(0.5);
            let rh = th_px.max(0.5);
            if rw.is_finite()
                && rh.is_finite()
                && ry.is_finite()
                && (x as f32).is_finite()
                && rw > 0.0
                && rh > 0.0
            {
                // Use fill_path instead of fill_rect to get proper anti-aliasing
                // without triggering tiny-skia's hairline_aa assertion on thin rects.
                let mut pb = PathBuilder::new();
                let rx = x as f32;
                pb.move_to(rx, ry);
                pb.line_to(rx + rw, ry);
                pb.line_to(rx + rw, ry + rh);
                pb.line_to(rx, ry + rh);
                pb.close();
                if let Some(path) = pb.finish() {
                    let mut paint = Paint::default();
                    paint.set_color(fg);
                    paint.anti_alias = true;
                    pixmap.fill_path(
                        &path,
                        &paint,
                        tiny_skia::FillRule::Winding,
                        Transform::from_row(
                            xform.sign as f32,
                            0.0,
                            0.0,
                            1.0,
                            xform.offset as f32,
                            0.0,
                        ),
                        None,
                    );
                }
            }
        },

        BoxKind::Kern | BoxKind::Phantom => {
            // Invisible — no output
        },

        BoxKind::Delimiter {
            ch,
            target_height,
            scale,
        } => {
            // Try MATH table glyph variant first for better quality.
            let variant_rendered = if let Some(variant) =
                super::glyph_variants::delimiter_variant(*ch, *target_height / *scale)
            {
                // Render the variant glyph scaled to match the layout's target height.
                // font_size_px = target_height_pixels / advance_em
                let target_px = target_height * em;
                let font_size_px = if variant.advance_em > 0.01 {
                    target_px / variant.advance_em
                } else {
                    em
                };
                draw_glyph_variant(pixmap, fg, variant.glyph_id, font_size_px, x, y, xform);
                true
            } else {
                false
            };

            if !variant_rendered {
                // Too tall for a discrete variant: try the font's stretchy
                // assembly (real parts: hooks + extenders) before the synthetic
                // path, so tall surds/braces stay proportional like MathJax.
                let box_top = y - layout.height * em;
                let fill_h = layout.height + layout.depth;
                let assembled =
                    draw_vertical_assembly(pixmap, fg, *ch, fill_h, *scale, box_top, x, em, xform);
                if assembled {
                    // rendered from assembly parts
                } else if let Some(dp) =
                    super::delimiter_paths::delimiter_path(*ch, *target_height, 1.0)
                {
                    if let Some((path, is_fill)) = parse_svg_path_ex(&dp.path_data) {
                        let tx = xform.map(x) as f32;
                        let ty = (y - layout.height * em) as f32;
                        let scale = em as f32;

                        let mut paint = Paint::default();
                        paint.set_color(fg);
                        paint.anti_alias = true;

                        let transform =
                            Transform::from_row(xform.sign as f32 * scale, 0.0, 0.0, scale, tx, ty);
                        if is_fill {
                            pixmap.fill_path(
                                &path,
                                &paint,
                                tiny_skia::FillRule::Winding,
                                transform,
                                None,
                            );
                        } else if dp.stroke_width > 0.0 {
                            let stroke = Stroke {
                                width: dp.stroke_width as f32,
                                line_cap: tiny_skia::LineCap::Round,
                                line_join: tiny_skia::LineJoin::Round,
                                ..Stroke::default()
                            };
                            pixmap.stroke_path(&path, &paint, &stroke, transform, None);
                        }
                    }
                } else {
                    // Final fallback: render as text glyph
                    let font_size_px = (target_height * em).max(1.0) as f32;
                    draw_glyph(
                        pixmap,
                        ctx,
                        *ch,
                        font_size_px,
                        x,
                        y,
                        false,
                        FontId::Math,
                        xform,
                    );
                }
            }
        },

        BoxKind::SvgPath(path_data) => {
            if let Some((path, is_fill)) = parse_svg_path_ex(path_data) {
                let tx = xform.map(x) as f32;
                let ty = (y - layout.height * em) as f32;
                let scale = em as f32;

                let mut paint = Paint::default();
                paint.set_color(fg);
                paint.anti_alias = true;

                let transform =
                    Transform::from_row(xform.sign as f32 * scale, 0.0, 0.0, scale, tx, ty);
                if is_fill {
                    pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, transform, None);
                } else {
                    let stroke = Stroke {
                        width: 0.04,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&path, &paint, &stroke, transform, None);
                }
            }
        },

        BoxKind::Color { color, child } => {
            let new_fg = resolve_color(color, fg);
            let old_fg = ctx.fg;
            ctx.fg = new_fg;
            let cx = x + child.dx * em;
            let cy = y - child.dy * em;
            emit_raster_box(pixmap, ctx, &child.layout, cx, cy, xform);
            ctx.fg = old_fg;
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
            draw_box(pixmap, (x, y), extent, em, colors, fg, xform);

            // Content
            let cx = x + child.dx * em;
            let cy = y - child.dy * em;
            emit_raster_box(pixmap, ctx, &child.layout, cx, cy, xform);
        },
        BoxKind::Reflected { child } => {
            let reflected = xform.reflect(x, layout.width * em);
            let cx = x + child.dx * em;
            let cy = y - child.dy * em;
            emit_raster_box(pixmap, ctx, &child.layout, cx, cy, reflected);
        },
    }
}

/// The background and frame of a `Boxed` node, as `emit::push_box` writes it.
fn draw_box(
    pixmap: &mut Pixmap,
    (x, y): (f64, f64),
    (width, height, depth): (f64, f64, f64),
    em: f64,
    (background, border, framed): (Option<&str>, Option<&str>, bool),
    fg: Color,
    xform: HorizontalTransform,
) {
    if !framed && background.is_none() {
        return;
    }
    let stroke = super::layout::BOX_RULE_EM * em;
    let inset = if framed { stroke / 2.0 } else { 0.0 };
    let Some(rect) = Rect::from_xywh(
        (x + inset) as f32,
        (y - height * em + inset) as f32,
        (width * em - 2.0 * inset) as f32,
        ((height + depth) * em - 2.0 * inset) as f32,
    ) else {
        return;
    };
    let transform = Transform::from_row(xform.sign as f32, 0.0, 0.0, 1.0, xform.offset as f32, 0.0);
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    if let Some(background) = background {
        paint.set_color(resolve_color(background, fg));
        pixmap.fill_rect(rect, &paint, transform, None);
    }
    if framed {
        paint.set_color(border.map_or(fg, |value| resolve_color(value, fg)));
        let stroke = Stroke {
            width: stroke as f32,
            ..Stroke::default()
        };
        pixmap.stroke_path(
            &PathBuilder::from_rect(rect),
            &paint,
            &stroke,
            transform,
            None,
        );
    }
}

/// Arena-based counterpart of [`emit_raster_box`]. Traverses the arena instead
/// of the heap `LayoutBox` tree, drawing byte-identical output for the same
/// layout geometry.
fn emit_raster_box_arena(
    pixmap: &mut Pixmap,
    ctx: &mut RasterCtx<'_>,
    arena: &LayoutArena,
    id: LayoutBoxId,
    x: f64,
    y: f64, // baseline position (y-down)
    xform: HorizontalTransform,
) {
    if !ctx.checkpoint() {
        return;
    }
    let em = ctx.em;
    let fg = ctx.fg;
    let layout = arena.get(id);
    match &layout.kind {
        ArenaBoxKind::Glyph {
            ch,
            size,
            italic,
            font,
        } => {
            // For large operators at display size, use MATH table variant glyphs
            // for better quality (properly designed display glyphs vs scaled base).
            let used_variant = if *font == FontId::MathDisplay {
                if let Some(variant) = super::glyph_variants::display_operator_variant(*ch) {
                    let font_size_px = em * size / super::metrics::display_op_scale(*ch);
                    draw_glyph_variant(pixmap, fg, variant.glyph_id, font_size_px, x, y, xform);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if !used_variant {
                let font_size_px = (em * size).max(1.0) as f32;
                draw_glyph(pixmap, ctx, *ch, font_size_px, x, y, *italic, *font, xform);
            }
        },

        ArenaBoxKind::TextRun {
            text,
            size,
            italic,
            text_style,
        } => {
            let font = fonts_registry::font_for_text_run(*text_style);
            let font_size_px = (em * size).max(1.0) as f32;
            let mut cx = x;
            for ch in text.chars() {
                // Use the same metric lookup as layout_text_run to keep
                // glyph positions consistent with the layout pass.
                if let Some(width) = crate::unicode::math_space_width(ch) {
                    cx += width.as_f64() * size * em;
                    continue;
                }
                let m = fonts_registry::text_metrics(ch, *italic, font);
                draw_glyph(pixmap, ctx, ch, font_size_px, cx, y, *italic, font, xform);
                cx += m.run_advance(ch) * size * em;
            }
        },

        ArenaBoxKind::HBox { children } | ArenaBoxKind::VBox { children } => {
            for child in arena.children(*children) {
                let cx = x + child.dx * em;
                let cy = y - child.dy * em; // dy positive = up in TeX, subtract for y-down
                emit_raster_box_arena(pixmap, ctx, arena, child.id, cx, cy, xform);
            }
        },

        ArenaBoxKind::Rule { thickness } => {
            let th_px = (thickness * em) as f32;
            let w_px = (layout.width * em) as f32;
            let ry = (y - layout.height * em) as f32;
            // Guard against degenerate rects.
            let rw = w_px.max(0.5);
            let rh = th_px.max(0.5);
            if rw.is_finite()
                && rh.is_finite()
                && ry.is_finite()
                && (x as f32).is_finite()
                && rw > 0.0
                && rh > 0.0
            {
                // Use fill_path instead of fill_rect to get proper anti-aliasing
                // without triggering tiny-skia's hairline_aa assertion on thin rects.
                let mut pb = PathBuilder::new();
                let rx = x as f32;
                pb.move_to(rx, ry);
                pb.line_to(rx + rw, ry);
                pb.line_to(rx + rw, ry + rh);
                pb.line_to(rx, ry + rh);
                pb.close();
                if let Some(path) = pb.finish() {
                    let mut paint = Paint::default();
                    paint.set_color(fg);
                    paint.anti_alias = true;
                    pixmap.fill_path(
                        &path,
                        &paint,
                        tiny_skia::FillRule::Winding,
                        Transform::from_row(
                            xform.sign as f32,
                            0.0,
                            0.0,
                            1.0,
                            xform.offset as f32,
                            0.0,
                        ),
                        None,
                    );
                }
            }
        },

        ArenaBoxKind::Kern | ArenaBoxKind::Phantom => {
            // Invisible — no output
        },

        ArenaBoxKind::Delimiter {
            ch,
            target_height,
            scale,
        } => {
            // Try MATH table glyph variant first for better quality.
            let variant_rendered = if let Some(variant) =
                super::glyph_variants::delimiter_variant(*ch, *target_height / *scale)
            {
                // Render the variant glyph scaled to match the layout's target height.
                // font_size_px = target_height_pixels / advance_em
                let target_px = target_height * em;
                let font_size_px = if variant.advance_em > 0.01 {
                    target_px / variant.advance_em
                } else {
                    em
                };
                draw_glyph_variant(pixmap, fg, variant.glyph_id, font_size_px, x, y, xform);
                true
            } else {
                false
            };

            if !variant_rendered {
                // Too tall for a discrete variant: try the font's stretchy
                // assembly (real parts: hooks + extenders) before the synthetic
                // path, so tall surds/braces stay proportional like MathJax.
                let box_top = y - layout.height * em;
                let fill_h = layout.height + layout.depth;
                let assembled =
                    draw_vertical_assembly(pixmap, fg, *ch, fill_h, *scale, box_top, x, em, xform);
                if assembled {
                    // rendered from assembly parts
                } else if let Some(dp) =
                    super::delimiter_paths::delimiter_path(*ch, *target_height, 1.0)
                {
                    if let Some((path, is_fill)) = parse_svg_path_ex(&dp.path_data) {
                        let tx = xform.map(x) as f32;
                        let ty = (y - layout.height * em) as f32;
                        let scale = em as f32;

                        let mut paint = Paint::default();
                        paint.set_color(fg);
                        paint.anti_alias = true;

                        let transform =
                            Transform::from_row(xform.sign as f32 * scale, 0.0, 0.0, scale, tx, ty);
                        if is_fill {
                            pixmap.fill_path(
                                &path,
                                &paint,
                                tiny_skia::FillRule::Winding,
                                transform,
                                None,
                            );
                        } else if dp.stroke_width > 0.0 {
                            let stroke = Stroke {
                                width: dp.stroke_width as f32,
                                line_cap: tiny_skia::LineCap::Round,
                                line_join: tiny_skia::LineJoin::Round,
                                ..Stroke::default()
                            };
                            pixmap.stroke_path(&path, &paint, &stroke, transform, None);
                        }
                    }
                } else {
                    // Final fallback: render as text glyph
                    let font_size_px = (target_height * em).max(1.0) as f32;
                    draw_glyph(
                        pixmap,
                        ctx,
                        *ch,
                        font_size_px,
                        x,
                        y,
                        false,
                        FontId::Math,
                        xform,
                    );
                }
            }
        },

        ArenaBoxKind::SvgPath(path_data) => {
            if let Some((path, is_fill)) = parse_svg_path_ex(path_data) {
                let tx = xform.map(x) as f32;
                let ty = (y - layout.height * em) as f32;
                let scale = em as f32;

                let mut paint = Paint::default();
                paint.set_color(fg);
                paint.anti_alias = true;

                let transform =
                    Transform::from_row(xform.sign as f32 * scale, 0.0, 0.0, scale, tx, ty);
                if is_fill {
                    pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, transform, None);
                } else {
                    let stroke = Stroke {
                        width: 0.04,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(&path, &paint, &stroke, transform, None);
                }
            }
        },

        ArenaBoxKind::Color { color, child } => {
            let new_fg = resolve_color(color, fg);
            let old_fg = ctx.fg;
            ctx.fg = new_fg;
            // Color child is rendered at same position (no dx/dy offset)
            emit_raster_box_arena(pixmap, ctx, arena, *child, x, y, xform);
            ctx.fg = old_fg;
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
            draw_box(pixmap, (x, y), extent, em, colors, fg, xform);

            // Content — arena stores the child without a position offset, so we
            // apply the box padding here (heap version stored dx=padding).
            emit_raster_box_arena(pixmap, ctx, arena, *child, x + padding * em, y, xform);
        },
        ArenaBoxKind::Reflected { child } => {
            let reflected = xform.reflect(x, layout.width * em);
            emit_raster_box_arena(pixmap, ctx, arena, *child, x, y, reflected);
        },
    }
}

// ---------------------------------------------------------------------------
// Glyph rasterization
// ---------------------------------------------------------------------------

/// Forward italic shear (tangent) applied to `∂` to match MathJax's slant.
#[inline]
fn partial_deslant_skew() -> f32 {
    super::layout::PARTIAL_DESLANT_DEG.to_radians().tan()
}

#[allow(clippy::too_many_arguments)]
fn draw_glyph(
    pixmap: &mut Pixmap,
    ctx: &mut RasterCtx<'_>,
    ch: char,
    font_size_px: f32,
    x: f64,
    baseline_y: f64,
    italic: bool,
    font: FontId,
    xform: HorizontalTransform,
) {
    if font_size_px < 0.5 {
        return;
    }

    let bits = font_size_px.to_bits();

    // Resolve which face + codepoint to actually rasterize, and whether to apply
    // a synthetic italic shear. Text faces carry their slant in the outline, so
    // they draw the base codepoint with no shear; a glyph missing from the text
    // face falls back to the Math font (mirroring the embedded-SVG fallback).
    let (used_font, render_ch, use_shear) = if font.is_math() {
        if italic {
            if let Some(italic_ch) = super::layout::math_italic_codepoint(ch) {
                let key = (FontId::Math, italic_ch, bits);
                let glyph = ctx.cache.get_or_rasterize(&mut ctx.local_glyphs, key, || {
                    rasterize(FontId::Math, italic_ch, font_size_px)
                });
                if glyph.has_ink() {
                    (FontId::Math, italic_ch, false)
                } else {
                    (FontId::Math, ch, true)
                }
            } else {
                (FontId::Math, ch, true)
            }
        } else {
            (FontId::Math, ch, false)
        }
    } else {
        let key = (font, ch, bits);
        let glyph = ctx.cache.get_or_rasterize(&mut ctx.local_glyphs, key, || {
            rasterize(font, ch, font_size_px)
        });
        if glyph.has_ink() {
            (font, ch, false)
        } else {
            (FontId::Math, ch, false)
        }
    };

    let key = (used_font, render_ch, bits);
    let fg = ctx.fg;
    let glyph = ctx.cache.get_or_rasterize(&mut ctx.local_glyphs, key, || {
        rasterize(used_font, render_ch, font_size_px)
    });
    if !glyph.has_ink() {
        // No face can draw it (and it is not a space/control): draw a hollow
        // notdef box instead of a silent gap. The SVG emitters keep `<text>`.
        if super::glyph_fallback::needs_fallback(ch, font) {
            let m = fonts_registry::text_metrics(ch, italic, font);
            draw_notdef(pixmap, fg, x, baseline_y, f64::from(font_size_px), m, xform);
        }
        return;
    }

    // Position the glyph bitmap using sub-pixel coordinates for spacing accuracy.
    // ymin is y-up from baseline to bottom of glyph bounding box.
    // Keep fractional positions; tiny-skia's transform handles sub-pixel placement.
    let gx = x + glyph.metrics.xmin as f64;
    let gy = (baseline_y as f32) - glyph.metrics.ymin as f32 - glyph.metrics.height as f32;

    let mirrored = xform.sign < 0.0;
    // Apply synthetic italic shear (≈12° slant) only when real italic glyph unavailable.
    // Pivot the shear about the baseline (not the glyph-bitmap top) so it matches the
    // embedded-SVG emitter, which applies `skewX(-12)` about the baseline. Without this
    // the two paths slant identically but offset horizontally, diverging in PNG vs SVG.
    //
    // Separately, the Latin Modern Math `∂` (U+2202) outline is nearly
    // upright; MathJax gives `∂` the slight forward italic lean standard in
    // math typography. Apply that forward shear (negative angle).
    let skew = if use_shear {
        -0.21_f32
    } else if used_font == FontId::Math && render_ch == '\u{2202}' {
        partial_deslant_skew()
    } else {
        0.0
    };
    let effective_skew = if mirrored { -skew } else { skew };
    let base_x = if mirrored {
        xform.map(gx + glyph.metrics.width as f64) as f32
    } else {
        xform.map(gx) as f32
    };
    let tx = base_x - effective_skew * (baseline_y as f32 - gy);
    let transform = Transform::from_row(1.0, 0.0, effective_skew, 1.0, tx, gy);
    let mut blit = GlyphBlit {
        pixmap,
        buf: &mut ctx.glyph_rgba_buf,
        fg,
        mirrored,
        transform,
    };
    if glyph.bitmap.is_empty() {
        grid::draw_clipped(&mut blit, used_font, render_ch, font_size_px, glyph.metrics);
        return;
    }
    blit.draw(
        &glyph.bitmap,
        glyph.metrics.width as u32,
        glyph.metrics.height as u32,
        0,
        0,
    );
}

struct GlyphBlit<'a> {
    pixmap: &'a mut Pixmap,
    buf: &'a mut Vec<u8>,
    fg: Color,
    mirrored: bool,
    transform: Transform,
}

impl GlyphBlit<'_> {
    fn draw(&mut self, bitmap: &[u8], gw: u32, gh: u32, x: i32, y: i32) {
        let buf = &mut self.buf;
        let Some(needed) = bitmap.len().checked_mul(4) else {
            return;
        };
        buf.resize(needed, 0);
        let gw_usize = gw as usize;
        let ink = self.fg.to_color_u8();
        // Walk one bitmap row at a time so rasterization avoids a modulo and
        // division for every pixel. The old flat-index loop made these integer
        // operations a visible part of the cost for large text runs and matrices.
        for (row, source_row) in bitmap.chunks_exact(gw_usize).enumerate() {
            let row_start = row * gw_usize;
            for (src_x, &coverage) in source_row.iter().enumerate() {
                let dst_x = if self.mirrored {
                    gw_usize - 1 - src_x
                } else {
                    src_x
                };
                let idx = (row_start + dst_x) * 4;
                if idx + 3 < buf.len() {
                    // Glyph coverage and paint opacity both contribute to pixel alpha.
                    let alpha = (u16::from(coverage) * u16::from(ink.alpha()) + 127) / 255;
                    buf[idx] = (u16::from(ink.red()) * alpha / 255) as u8;
                    buf[idx + 1] = (u16::from(ink.green()) * alpha / 255) as u8;
                    buf[idx + 2] = (u16::from(ink.blue()) * alpha / 255) as u8;
                    buf[idx + 3] = alpha as u8;
                }
            }
        }
        if let Some(glyph_ref) = tiny_skia::PixmapRef::from_bytes(buf, gw, gh) {
            self.pixmap.draw_pixmap(
                x,
                y,
                glyph_ref,
                &PixmapPaint::default(),
                self.transform,
                None,
            );
        }
    }
}

/// Draw the hollow notdef box ([`super::glyph_fallback::notdef_frame`]) for a
/// glyph with layout metrics `m` (em) at `size_px` pixels per em.
fn draw_notdef(
    pixmap: &mut Pixmap,
    fg: Color,
    x: f64,
    baseline_y: f64,
    size_px: f64,
    m: super::metrics::GlyphMetrics,
    xform: HorizontalTransform,
) {
    let (x0, x1, top, bottom, t) = super::glyph_fallback::notdef_frame(m.width, m.height, m.depth);
    let px = |ex: f64| xform.map(x + ex * size_px) as f32;
    let py = |ey: f64| (baseline_y - ey * size_px) as f32;
    let (l, r) = (px(x0), px(x1));
    let (l, r) = (l.min(r), l.max(r));
    let (tp, bt) = (py(top), py(bottom));
    let st = (t * size_px) as f32;
    if !(l.is_finite() && r.is_finite() && tp.is_finite() && bt.is_finite()) || r - l <= 2.0 * st {
        return;
    }
    let mut pb = PathBuilder::new();
    if let Some(outer) = Rect::from_ltrb(l, tp, r, bt) {
        pb.push_rect(outer);
    }
    if let Some(inner) = Rect::from_ltrb(l + st, tp + st, r - st, bt - st) {
        pb.push_rect(inner);
    }
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(fg);
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            tiny_skia::FillRule::EvenOdd,
            Transform::identity(),
            None,
        );
    }
}

/// Render a glyph by its font glyph index (for MATH table variants).
///
/// Fill the outline directly into the destination for variants and assembly parts.
fn draw_glyph_variant(
    pixmap: &mut Pixmap,
    fg: Color,
    glyph_id: u16,
    font_size_px: f64,
    x: f64,
    baseline_y: f64,
    xform: HorizontalTransform,
) {
    if font_size_px < 0.5 {
        return;
    }
    let face = fonts_registry::face(FontId::Math);
    let upem = face.units_per_em() as f64;
    let scale = font_size_px / upem;

    let gid = fonts_registry::GlyphId(glyph_id);

    // Extract the outline as a tiny-skia path.
    let mut builder = GlyphPathBuilder::new();
    if face.outline_glyph(gid, &mut builder).is_none() {
        return;
    }
    let Some(path) = builder.finish() else {
        return;
    };

    // Transform: scale from design units to pixels, flip y-axis, position at (x, baseline_y).
    // Font coordinates: y-up from baseline.
    // Screen coordinates: y-down from top-left.
    // Transform: x' = x + du_x * scale, y' = baseline_y - du_y * scale
    let transform = Transform::from_row(
        xform.sign as f32 * scale as f32,
        0.0,
        0.0,
        -(scale as f32),
        xform.map(x) as f32,
        baseline_y as f32,
    );

    let mut paint = Paint::default();
    paint.set_color(fg);
    paint.anti_alias = true;

    pixmap.fill_path(&path, &paint, tiny_skia::FillRule::Winding, transform, None);
}

/// Render a stretchy vertical delimiter/radical from its OpenType MATH glyph
/// assembly parts. Fills the vertical span `[box_top, box_top + fill_height*em]`
/// at horizontal position `x`. Returns `false` (drawing nothing) when the glyph
/// has no assembly recipe, so the caller can fall back to a synthetic path.
#[allow(clippy::too_many_arguments)]
fn draw_vertical_assembly(
    pixmap: &mut Pixmap,
    fg: Color,
    ch: char,
    fill_height_em: f64,
    scale: f64,
    box_top: f64,
    x: f64,
    em: f64,
    xform: HorizontalTransform,
) -> bool {
    // Parts are chosen at the delimiter's own font size (see
    // `BoxKind::Delimiter::scale`), then fitted to the fill height.
    let Some(asm) = super::glyph_variants::vertical_assembly(ch, fill_height_em / scale) else {
        return false;
    };
    let h_nat = asm.ink_top_em - asm.ink_bottom_em;
    if h_nat <= 0.001 {
        return false;
    }
    // Uniform fine-scale to land exactly on the requested fill height (the
    // assembly already gets within one extender of it, so `k` stays ≈ 1).
    let k = fill_height_em / h_nat;
    let fs = em * k;
    if fs < 0.5 {
        return false;
    }
    for p in &asm.placements {
        // Each part's baseline sits so its top ink aligns within the box.
        let baseline_y = box_top + (asm.ink_top_em - p.shift_em) * fs;
        draw_glyph_variant(pixmap, fg, p.glyph_id, fs, x, baseline_y, xform);
    }
    true
}

/// Replays compiled glyph outlines into tiny-skia paths.
struct GlyphPathBuilder {
    pb: PathBuilder,
}

impl GlyphPathBuilder {
    fn new() -> Self {
        Self {
            pb: PathBuilder::new(),
        }
    }

    fn finish(self) -> Option<tiny_skia::Path> {
        self.pb.finish()
    }
}

impl fonts_registry::OutlineBuilder for GlyphPathBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.pb.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.pb.quad_to(x1, y1, x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pb.cubic_to(x1, y1, x2, y2, x, y);
    }

    fn close(&mut self) {
        self.pb.close();
    }
}

// ---------------------------------------------------------------------------
// SVG path parser (M/L/H/V/C/S/Q/T/A/Z, both absolute and relative)
// ---------------------------------------------------------------------------

/// Parse an SVG path string, detecting the `F:` fill prefix.
///
/// Returns `(path, is_fill)` where `is_fill` is `true` when the path data
/// started with `"F:"`, indicating the path should be filled rather than
/// stroked.
fn parse_svg_path_ex(d: &str) -> Option<(tiny_skia::Path, bool)> {
    let (path_str, is_fill) = match d.strip_prefix("F:") {
        Some(rest) => (rest, true),
        None => (d, false),
    };
    parse_svg_path(path_str).map(|p| (p, is_fill))
}

/// Parse an SVG arc flag (0 or 1) as a single character.
///
/// Arc flags are always a single digit and may appear without separators
/// between them or before the next coordinate value.
fn parse_flag(chars: &mut std::iter::Peekable<std::str::Chars>) -> Option<bool> {
    skip_separators(chars);
    match chars.peek().copied() {
        Some('0') => {
            chars.next();
            Some(false)
        },
        Some('1') => {
            chars.next();
            Some(true)
        },
        _ => None,
    }
}

/// Compute the angle (in radians) of vector (vx, vy) relative to (ux, uy).
fn arc_angle(ux: f32, uy: f32, vx: f32, vy: f32) -> f32 {
    let n = (ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt();
    if n < 1e-10 {
        return 0.0;
    }
    let c = (ux * vx + uy * vy) / n;
    let c = c.clamp(-1.0, 1.0);
    let angle = c.acos();
    if ux * vy - uy * vx < 0.0 {
        -angle
    } else {
        angle
    }
}

/// Approximate an arc segment (from theta1 to theta2 on an ellipse) as a
/// single cubic bezier and append it to the path builder.
#[allow(clippy::too_many_arguments)]
fn arc_segment_to_cubic(
    pb: &mut PathBuilder,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    sin_phi: f32,
    cos_phi: f32,
    theta1: f32,
    theta2: f32,
) {
    let alpha = (theta2 - theta1).sin()
        * ((4.0 + 3.0 * ((theta2 - theta1) / 2.0).tan().powi(2)).sqrt() - 1.0)
        / 3.0;

    let cos1 = theta1.cos();
    let sin1 = theta1.sin();
    let cos2 = theta2.cos();
    let sin2 = theta2.sin();

    // Endpoint 1 (on the ellipse at theta1)
    let ex1 = rx * cos1;
    let ey1 = ry * sin1;
    // Endpoint 2 (on the ellipse at theta2)
    let ex2 = rx * cos2;
    let ey2 = ry * sin2;

    // Control point 1: P1 + alpha * P1'
    let dx1 = -rx * sin1;
    let dy1 = ry * cos1;
    let qx1 = ex1 + alpha * dx1;
    let qy1 = ey1 + alpha * dy1;

    // Control point 2: P2 - alpha * P2'
    let dx2 = -rx * sin2;
    let dy2 = ry * cos2;
    let qx2 = ex2 - alpha * dx2;
    let qy2 = ey2 - alpha * dy2;

    // Transform back from unit circle coordinates
    let cp1x = cos_phi * qx1 - sin_phi * qy1 + cx;
    let cp1y = sin_phi * qx1 + cos_phi * qy1 + cy;
    let cp2x = cos_phi * qx2 - sin_phi * qy2 + cx;
    let cp2y = sin_phi * qx2 + cos_phi * qy2 + cy;
    let ep_x = cos_phi * ex2 - sin_phi * ey2 + cx;
    let ep_y = sin_phi * ex2 + cos_phi * ey2 + cy;

    pb.cubic_to(cp1x, cp1y, cp2x, cp2y, ep_x, ep_y);
}

/// Convert an SVG arc (endpoint parameterization) to cubic bezier curves.
///
/// Implements the SVG spec F.6.5-F.6.6 conversion from endpoint to center
/// parameterization, then splits into segments of at most pi/2 radians and
/// approximates each with a cubic bezier.
#[allow(clippy::too_many_arguments)]
fn arc_to_cubics(
    pb: &mut PathBuilder,
    cur_x: f32,
    cur_y: f32,
    mut rx: f32,
    mut ry: f32,
    x_rotation: f32,
    large_arc: bool,
    sweep: bool,
    end_x: f32,
    end_y: f32,
) {
    // Degenerate cases
    if (cur_x - end_x).abs() < 1e-7 && (cur_y - end_y).abs() < 1e-7 {
        return;
    }
    if rx.abs() < 1e-7 || ry.abs() < 1e-7 {
        pb.line_to(end_x, end_y);
        return;
    }
    rx = rx.abs();
    ry = ry.abs();

    let phi = x_rotation.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();

    // Step 1: Compute (x1', y1') -- rotated midpoint
    let dx2 = (cur_x - end_x) / 2.0;
    let dy2 = (cur_y - end_y) / 2.0;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;

    // Step 2: Ensure radii are large enough
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let mut rx2 = rx * rx;
    let mut ry2 = ry * ry;
    let lambda = x1p2 / rx2 + y1p2 / ry2;
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
        rx2 = rx * rx;
        ry2 = ry * ry;
    }

    // Step 3: Compute center point (cx', cy')
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let den = rx2 * y1p2 + ry2 * x1p2;
    let sq = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let cxp = sign * sq * (rx * y1p / ry);
    let cyp = sign * sq * -(ry * x1p / rx);

    // Step 4: Compute center (cx, cy) in original coordinates
    let cx = cos_phi * cxp - sin_phi * cyp + (cur_x + end_x) / 2.0;
    let cy = sin_phi * cxp + cos_phi * cyp + (cur_y + end_y) / 2.0;

    // Step 5: Compute start and sweep angles
    let theta1 = arc_angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dtheta = arc_angle(
        (x1p - cxp) / rx,
        (y1p - cyp) / ry,
        (-x1p - cxp) / rx,
        (-y1p - cyp) / ry,
    );

    if !sweep && dtheta > 0.0 {
        dtheta -= std::f32::consts::TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += std::f32::consts::TAU;
    }

    // Step 6: Split into segments and emit cubics
    let n_segs = (dtheta.abs() / (std::f32::consts::FRAC_PI_2 + 0.001)).ceil() as usize;
    let n_segs = n_segs.max(1);
    let seg_angle = dtheta / n_segs as f32;

    for i in 0..n_segs {
        let t1 = theta1 + seg_angle * i as f32;
        let t2 = theta1 + seg_angle * (i + 1) as f32;
        arc_segment_to_cubic(pb, cx, cy, rx, ry, sin_phi, cos_phi, t1, t2);
    }
}

fn parse_svg_path(d: &str) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    let mut chars = d.chars().peekable();
    let mut has_content = false;

    // Current position tracking
    let mut cur_x: f32 = 0.0;
    let mut cur_y: f32 = 0.0;

    // Subpath start position (set by M/m, restored by Z/z per SVG spec)
    let mut subpath_x: f32 = 0.0;
    let mut subpath_y: f32 = 0.0;

    // Previous control point tracking for smooth curves
    let mut prev_cx: f32 = 0.0; // last cubic control point (2nd)
    let mut prev_cy: f32 = 0.0;
    let mut prev_qx: f32 = 0.0; // last quadratic control point
    let mut prev_qy: f32 = 0.0;

    // Last command for implicit repetition (SVG spec: subsequent coordinate
    // groups without a new command letter repeat the previous command).
    let mut last_cmd: Option<char> = None;

    while chars.peek().is_some() {
        // Skip whitespace
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }

        // Determine the current command: either an explicit letter, or an
        // implicit repeat when the next char is a coordinate (digit, sign, dot).
        let cmd = match chars.peek().copied() {
            Some(c) if c.is_ascii_alphabetic() => {
                chars.next();
                // Per SVG spec: after M, implicit repeat becomes L; after m, becomes l.
                last_cmd = Some(match c {
                    'M' => 'L',
                    'm' => 'l',
                    other => other,
                });
                c
            },
            Some(c) if c == '-' || c == '+' || c == '.' || c.is_ascii_digit() => {
                // Implicit repetition of last command
                match last_cmd {
                    Some(cmd) => cmd,
                    None => break, // no previous command — malformed
                }
            },
            None => break,
            _ => {
                chars.next(); // skip unknown character
                continue;
            },
        };

        match cmd {
            'M' => {
                if let Some((x, y)) = parse_coord_pair(&mut chars) {
                    pb.move_to(x, y);
                    has_content = true;
                    cur_x = x;
                    cur_y = y;
                    subpath_x = x;
                    subpath_y = y;
                    prev_cx = x;
                    prev_cy = y;
                    prev_qx = x;
                    prev_qy = y;
                }
            },
            'L' => {
                if let Some((x, y)) = parse_coord_pair(&mut chars) {
                    pb.line_to(x, y);
                    cur_x = x;
                    cur_y = y;
                    prev_cx = x;
                    prev_cy = y;
                    prev_qx = x;
                    prev_qy = y;
                }
            },
            'H' => {
                skip_separators(&mut chars);
                if let Some(x) = parse_number(&mut chars) {
                    pb.line_to(x, cur_y);
                    cur_x = x;
                    prev_cx = x;
                    prev_cy = cur_y;
                    prev_qx = x;
                    prev_qy = cur_y;
                }
            },
            'V' => {
                skip_separators(&mut chars);
                if let Some(y) = parse_number(&mut chars) {
                    pb.line_to(cur_x, y);
                    cur_y = y;
                    prev_cx = cur_x;
                    prev_cy = y;
                    prev_qx = cur_x;
                    prev_qy = y;
                }
            },
            'C' => {
                if let Some((x1, y1)) = parse_coord_pair(&mut chars)
                    && let Some((x2, y2)) = parse_coord_pair(&mut chars)
                    && let Some((x3, y3)) = parse_coord_pair(&mut chars)
                {
                    pb.cubic_to(x1, y1, x2, y2, x3, y3);
                    cur_x = x3;
                    cur_y = y3;
                    prev_cx = x2;
                    prev_cy = y2;
                    prev_qx = x3;
                    prev_qy = y3;
                }
            },
            'S' => {
                if let Some((x2, y2)) = parse_coord_pair(&mut chars)
                    && let Some((x3, y3)) = parse_coord_pair(&mut chars)
                {
                    let rx = 2.0 * cur_x - prev_cx;
                    let ry = 2.0 * cur_y - prev_cy;
                    pb.cubic_to(rx, ry, x2, y2, x3, y3);
                    cur_x = x3;
                    cur_y = y3;
                    prev_cx = x2;
                    prev_cy = y2;
                    prev_qx = x3;
                    prev_qy = y3;
                }
            },
            'Q' => {
                if let Some((x1, y1)) = parse_coord_pair(&mut chars)
                    && let Some((x2, y2)) = parse_coord_pair(&mut chars)
                {
                    pb.quad_to(x1, y1, x2, y2);
                    cur_x = x2;
                    cur_y = y2;
                    prev_cx = x2;
                    prev_cy = y2;
                    prev_qx = x1;
                    prev_qy = y1;
                }
            },
            'T' => {
                if let Some((x2, y2)) = parse_coord_pair(&mut chars) {
                    let rx = 2.0 * cur_x - prev_qx;
                    let ry = 2.0 * cur_y - prev_qy;
                    pb.quad_to(rx, ry, x2, y2);
                    cur_x = x2;
                    cur_y = y2;
                    prev_cx = x2;
                    prev_cy = y2;
                    prev_qx = rx;
                    prev_qy = ry;
                }
            },
            // -------------------------------------------------------
            // Relative (lowercase) commands
            // -------------------------------------------------------
            'm' => {
                if let Some((dx, dy)) = parse_coord_pair(&mut chars) {
                    let x = cur_x + dx;
                    let y = cur_y + dy;
                    pb.move_to(x, y);
                    has_content = true;
                    cur_x = x;
                    cur_y = y;
                    subpath_x = x;
                    subpath_y = y;
                    prev_cx = x;
                    prev_cy = y;
                    prev_qx = x;
                    prev_qy = y;
                }
            },
            'l' => {
                if let Some((dx, dy)) = parse_coord_pair(&mut chars) {
                    let x = cur_x + dx;
                    let y = cur_y + dy;
                    pb.line_to(x, y);
                    cur_x = x;
                    cur_y = y;
                    prev_cx = x;
                    prev_cy = y;
                    prev_qx = x;
                    prev_qy = y;
                }
            },
            'h' => {
                skip_separators(&mut chars);
                if let Some(dx) = parse_number(&mut chars) {
                    let x = cur_x + dx;
                    pb.line_to(x, cur_y);
                    cur_x = x;
                    prev_cx = x;
                    prev_cy = cur_y;
                    prev_qx = x;
                    prev_qy = cur_y;
                }
            },
            'v' => {
                skip_separators(&mut chars);
                if let Some(dy) = parse_number(&mut chars) {
                    let y = cur_y + dy;
                    pb.line_to(cur_x, y);
                    cur_y = y;
                    prev_cx = cur_x;
                    prev_cy = y;
                    prev_qx = cur_x;
                    prev_qy = y;
                }
            },
            'c' => {
                if let Some((dx1, dy1)) = parse_coord_pair(&mut chars)
                    && let Some((dx2, dy2)) = parse_coord_pair(&mut chars)
                    && let Some((dx3, dy3)) = parse_coord_pair(&mut chars)
                {
                    let x1 = cur_x + dx1;
                    let y1 = cur_y + dy1;
                    let x2 = cur_x + dx2;
                    let y2 = cur_y + dy2;
                    let x3 = cur_x + dx3;
                    let y3 = cur_y + dy3;
                    pb.cubic_to(x1, y1, x2, y2, x3, y3);
                    prev_cx = x2;
                    prev_cy = y2;
                    prev_qx = x3;
                    prev_qy = y3;
                    cur_x = x3;
                    cur_y = y3;
                }
            },
            's' => {
                if let Some((dx2, dy2)) = parse_coord_pair(&mut chars)
                    && let Some((dx3, dy3)) = parse_coord_pair(&mut chars)
                {
                    let rx = 2.0 * cur_x - prev_cx;
                    let ry = 2.0 * cur_y - prev_cy;
                    let x2 = cur_x + dx2;
                    let y2 = cur_y + dy2;
                    let x3 = cur_x + dx3;
                    let y3 = cur_y + dy3;
                    pb.cubic_to(rx, ry, x2, y2, x3, y3);
                    prev_cx = x2;
                    prev_cy = y2;
                    prev_qx = x3;
                    prev_qy = y3;
                    cur_x = x3;
                    cur_y = y3;
                }
            },
            'q' => {
                if let Some((dx1, dy1)) = parse_coord_pair(&mut chars)
                    && let Some((dx2, dy2)) = parse_coord_pair(&mut chars)
                {
                    let x1 = cur_x + dx1;
                    let y1 = cur_y + dy1;
                    let x2 = cur_x + dx2;
                    let y2 = cur_y + dy2;
                    pb.quad_to(x1, y1, x2, y2);
                    prev_cx = x2;
                    prev_cy = y2;
                    prev_qx = x1;
                    prev_qy = y1;
                    cur_x = x2;
                    cur_y = y2;
                }
            },
            't' => {
                if let Some((dx, dy)) = parse_coord_pair(&mut chars) {
                    let x2 = cur_x + dx;
                    let y2 = cur_y + dy;
                    let rx = 2.0 * cur_x - prev_qx;
                    let ry = 2.0 * cur_y - prev_qy;
                    pb.quad_to(rx, ry, x2, y2);
                    prev_cx = x2;
                    prev_cy = y2;
                    prev_qx = rx;
                    prev_qy = ry;
                    cur_x = x2;
                    cur_y = y2;
                }
            },
            // -------------------------------------------------------
            // Arc commands
            // -------------------------------------------------------
            'A' => {
                skip_separators(&mut chars);
                if let Some(rx) = parse_number(&mut chars)
                    && let Some(ry) = {
                        skip_separators(&mut chars);
                        parse_number(&mut chars)
                    }
                    && let Some(x_rot) = {
                        skip_separators(&mut chars);
                        parse_number(&mut chars)
                    }
                    && let Some(large_arc) = parse_flag(&mut chars)
                    && let Some(sweep) = parse_flag(&mut chars)
                    && let Some((ex, ey)) = parse_coord_pair(&mut chars)
                {
                    arc_to_cubics(
                        &mut pb, cur_x, cur_y, rx, ry, x_rot, large_arc, sweep, ex, ey,
                    );
                    cur_x = ex;
                    cur_y = ey;
                    prev_cx = ex;
                    prev_cy = ey;
                    prev_qx = ex;
                    prev_qy = ey;
                }
            },
            'a' => {
                skip_separators(&mut chars);
                if let Some(rx) = parse_number(&mut chars)
                    && let Some(ry) = {
                        skip_separators(&mut chars);
                        parse_number(&mut chars)
                    }
                    && let Some(x_rot) = {
                        skip_separators(&mut chars);
                        parse_number(&mut chars)
                    }
                    && let Some(large_arc) = parse_flag(&mut chars)
                    && let Some(sweep) = parse_flag(&mut chars)
                    && let Some((dx, dy)) = parse_coord_pair(&mut chars)
                {
                    let ex = cur_x + dx;
                    let ey = cur_y + dy;
                    arc_to_cubics(
                        &mut pb, cur_x, cur_y, rx, ry, x_rot, large_arc, sweep, ex, ey,
                    );
                    cur_x = ex;
                    cur_y = ey;
                    prev_cx = ex;
                    prev_cy = ey;
                    prev_qx = ex;
                    prev_qy = ey;
                }
            },
            'Z' | 'z' => {
                pb.close();
                cur_x = subpath_x;
                cur_y = subpath_y;
                prev_cx = cur_x;
                prev_cy = cur_y;
                prev_qx = cur_x;
                prev_qy = cur_y;
                last_cmd = None; // Z resets implicit repeat
            },
            _ => {
                // Unknown command — skip
            },
        }
    }

    if has_content { pb.finish() } else { None }
}

fn parse_coord_pair(chars: &mut std::iter::Peekable<std::str::Chars>) -> Option<(f32, f32)> {
    skip_separators(chars);
    let x = parse_number(chars)?;
    skip_separators(chars);
    let y = parse_number(chars)?;
    Some((x, y))
}

fn skip_separators(chars: &mut std::iter::Peekable<std::str::Chars>) {
    while chars.peek().is_some_and(|c| c.is_whitespace() || *c == ',') {
        chars.next();
    }
}

fn parse_number(chars: &mut std::iter::Peekable<std::str::Chars>) -> Option<f32> {
    // Stack-allocated buffer avoids heap allocation per number.
    let mut buf = [0u8; 32];
    let mut len = 0usize;
    // Optional sign
    if chars.peek().is_some_and(|c| *c == '-' || *c == '+') && len < buf.len() {
        buf[len] = chars.next().unwrap() as u8;
        len += 1;
    }
    // Digits and a single decimal point. A second '.' terminates the number:
    // in minimal SVG path data a number like `.067` directly follows another
    // dotted number (`.477.067`) with no separator, so we must stop at the
    // second dot rather than greedily consuming `.477.067` as one token.
    let mut has_digit = false;
    let mut seen_dot = false;
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            has_digit = true;
        } else if c == '.' && !seen_dot {
            seen_dot = true;
        } else {
            break;
        }
        if len < buf.len() {
            buf[len] = chars.next().unwrap() as u8;
            len += 1;
        } else {
            chars.next(); // consume but skip on overflow
        }
    }
    if has_digit {
        // SAFETY: buf contains only ASCII digits, '.', '+', '-'
        let s = unsafe { std::str::from_utf8_unchecked(&buf[..len]) };
        s.parse().ok()
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Image encoding
// ---------------------------------------------------------------------------

fn encode_image(pixmap: Pixmap, options: &RasterOptions, limits: &OutputLimits) -> Result<Vec<u8>> {
    match options.format {
        ImageFormat::Png => encode_png(pixmap, options.png_compression, limits),
        ImageFormat::Jpeg => encode_jpeg(pixmap, options.quality, limits),
    }
}

fn encode_png(
    pixmap: Pixmap,
    compression: PngCompression,
    limits: &OutputLimits,
) -> Result<Vec<u8>> {
    let (deflate, filter) = compression.encoder_settings()?;
    limits.check_bytes(0)?;
    let (width, height) = (pixmap.width(), pixmap.height());
    let demultiplied_data = demultiply_pixels(pixmap, limits)?;
    let mut output = LimitedImageWriter::new(limits, demultiplied_data.len().saturating_add(128));
    let encoding_error = {
        let mut encoder = png::Encoder::new(&mut output, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_deflate_compression(deflate);
        encoder.set_filter(filter);
        match encoder.write_header() {
            Ok(mut writer) => writer.write_image_data(&demultiplied_data).err(),
            Err(error) => Some(error),
        }
    };
    if let Some(error) = output.failure.take() {
        return Err(error);
    }
    if let Some(error) = encoding_error {
        return Err(crate::Error::Render {
            message: format!("PNG encoding failed: {error}"),
        });
    }
    Ok(output.output)
}

fn demultiply_pixels(pixmap: Pixmap, limits: &OutputLimits) -> Result<Vec<u8>> {
    let mut data = pixmap.take();
    for (index, pixel) in data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if index & 4095 == 0 {
            limits.check_bytes(0)?;
        }
        let alpha = pixel[3];
        if alpha == 0 || alpha == 255 {
            continue;
        }
        for channel in &mut pixel[..3] {
            *channel = DEMULTIPLY_TABLE[usize::from(alpha)][usize::from(*channel)];
        }
    }
    Ok(data)
}

fn encode_jpeg(pixmap: Pixmap, quality: u8, limits: &OutputLimits) -> Result<Vec<u8>> {
    let quality = quality.clamp(1, 100);
    let w = pixmap.width() as usize;
    let h = pixmap.height() as usize;
    // Pack RGB into the front of the canvas. Read each complete RGBA pixel
    // before writing its three bytes, so writes never reach the next pixel.
    let mut rgb = pixmap.take();
    for index in 0..w * h {
        if index & 4095 == 0 {
            limits.check_bytes(0)?;
        }
        let [r, g, b, alpha] = rgb.as_chunks::<4>().0[index];
        rgb.as_chunks_mut::<3>().0[index] = match alpha {
            255 => [r, g, b],
            0 => [255; 3],
            _ => {
                let row = &JPEG_CHANNEL_TABLE[usize::from(alpha)];
                [r, g, b].map(|channel| row[usize::from(channel)])
            },
        };
    }
    rgb.truncate(w * h * 3);

    let w_u16 = u16::try_from(w).map_err(|_| crate::error::Error::Render {
        message: format!("image width {w} exceeds JPEG maximum of 65535"),
    })?;
    let h_u16 = u16::try_from(h).map_err(|_| crate::error::Error::Render {
        message: format!("image height {h} exceeds JPEG maximum of 65535"),
    })?;
    let mut output = LimitedImageWriter::new(limits, w * h);
    let encoder = jpeg_encoder::Encoder::new(&mut output, quality);
    if let Err(error) = encoder.encode(&rgb, w_u16, h_u16, jpeg_encoder::ColorType::Rgb) {
        if let Some(error) = output.failure.take() {
            return Err(error);
        }
        return Err(crate::error::Error::Render {
            message: format!("JPEG encoding failed: {error}"),
        });
    }
    Ok(output.output)
}

struct LimitedImageWriter<'a> {
    output: Vec<u8>,
    limits: &'a OutputLimits,
    failure: Option<crate::Error>,
}

impl<'a> LimitedImageWriter<'a> {
    fn new(limits: &'a OutputLimits, capacity: usize) -> Self {
        // Large flat canvases often compress to a few KiB. Grow on demand.
        let capacity = capacity
            .min(64 * 1024)
            .min(limits.max_bytes.unwrap_or(usize::MAX));
        Self {
            output: Vec::with_capacity(capacity),
            limits,
            failure: None,
        }
    }
}

impl Write for LimitedImageWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Err(error) = self
            .limits
            .check_bytes(self.output.len().saturating_add(bytes.len()))
        {
            let message = error.to_string();
            self.failure = Some(error);
            return Err(io::Error::other(message));
        }
        self.output.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::*;

    fn render_png(nodes: Vec<MathNode>) -> Vec<u8> {
        let expr = MathExpr::inline(nodes);
        let options = RasterOptions::default();
        render_to_image(&expr, &options).unwrap()
    }

    fn render_jpeg(nodes: Vec<MathNode>) -> Vec<u8> {
        let expr = MathExpr::inline(nodes);
        let options = RasterOptions {
            format: ImageFormat::Jpeg,
            ..RasterOptions::default()
        };
        render_to_image(&expr, &options).unwrap()
    }

    #[test]
    fn raster_charges_the_ast_before_layout_and_boxes_before_diagnostics() {
        use crate::{Error, LimitKind, RequestControl, render};

        // One shared subexpression expands into many more boxes in the layout.
        let mut expr = crate::from_latex(r"\frac{x}{y}")
            .unwrap()
            .compact_expr()
            .clone();
        let id = expr.arena.children(expr.roots)[0];
        expr.roots = expr.arena.push_children(&[id; 32]).unwrap();
        let options = RasterOptions::default();
        let control = RequestControl::new();
        let prepared = control
            .scope(|| render::prepare_render_compact(&expr, &options.render))
            .unwrap();
        let preparation = control.work();
        let ast = expr.arena.node_count() + expr.arena.children_count();
        let expanded = prepared.layout_arena.work_units();
        assert!(expanded > ast);

        for (limit, charged, laid_out) in [
            (preparation - 1, preparation - ast, false),
            (preparation + expanded - 1, preparation, true),
        ] {
            assert!(render::release_thread_render_cache());
            let request = RequestControl::with_max_work(limit);
            let result =
                request.scope(|| render_to_image_compact_with_diagnostics(&expr, &options));
            assert!(matches!(
                result,
                Err(Error::LimitExceeded {
                    kind: LimitKind::Work,
                    ..
                })
            ));
            assert_eq!(request.work(), charged);
            render::with_pooled_arena(|arena| {
                assert_eq!(!arena.is_empty(), laid_out);
                Ok(())
            })
            .unwrap();
        }
    }

    #[test]
    fn raster_byte_budget_tracks_pixels_and_can_be_lifted() {
        assert_eq!(
            RasterRequestLimits::new().output.max_bytes,
            Some(DEFAULT_MAX_PIXELS * 8 + 65536)
        );
        assert_eq!(
            RasterRequestLimits::from(RasterLimits::unlimited())
                .output
                .max_bytes,
            None
        );
        assert_eq!(RasterLimits::unlimited().encoded_limits().max_bytes, None);
    }

    #[test]
    fn raster_glyph_cache_reuses_small_bitmaps_across_renders() {
        let key = (FontId::Math, 'x', 16.0_f32.to_bits());
        let mut cache = RasterGlyphCache::default();
        let mut local = RasterGlyphs::default();
        let first =
            cache.get_or_rasterize(&mut local, key, || (Placement::default(), vec![1, 2, 3, 4]));
        assert_eq!(first.bitmap, [1, 2, 3, 4]);
        assert!(local.is_empty());
        let mut next_render = RasterGlyphs::default();
        let hit = cache.get_or_rasterize(&mut next_render, key, || panic!("expected cache hit"));
        assert_eq!(hit.bitmap, [1, 2, 3, 4]);
        assert_eq!(cache.bytes, 4);

        cache.release();
        assert_eq!(cache.bytes, 0);
        assert_eq!(cache.entries.capacity(), 0);
    }

    #[test]
    fn large_bitmaps_are_reused_only_within_one_image() {
        let key = (FontId::Math, 'x', 1024.0_f32.to_bits());
        let mut cache = RasterGlyphCache::default();
        let mut local = RasterGlyphs::default();
        let bytes = MAX_RASTER_GLYPH_BYTES + 1;
        for _ in 0..2 {
            let glyph =
                cache.get_or_rasterize(&mut local, key, || (Placement::default(), vec![0; bytes]));
            assert_eq!(glyph.bitmap.len(), bytes);
            let hit = cache.get_or_rasterize(&mut local, key, || panic!("expected per-image hit"));
            assert_eq!(hit.bitmap.len(), bytes);
            assert!(cache.entries.is_empty());
            assert_eq!(cache.bytes, 0);
            assert_eq!(local.len(), 1);
            local.clear(); // the next image starts with a fresh local cache
        }
    }

    #[test]
    fn raster_glyph_cache_near_capacity_is_released_at_next_render() {
        let mut cache = RasterGlyphCache::default();
        let mut spill = RasterGlyphs::default();
        for index in 0..(MAX_RASTER_GLYPH_CACHE_ENTRIES - 1) {
            let key = (FontId::Math, 'x', index as u32);
            cache.get_or_rasterize(&mut spill, key, || (Placement::default(), vec![0; 1]));
        }
        assert_eq!(cache.entries.len(), MAX_RASTER_GLYPH_CACHE_ENTRIES - 1);
        prepare_raster_glyph_cache(&mut cache);
        assert_eq!(cache.entries.len(), MAX_RASTER_GLYPH_CACHE_ENTRIES - 1);
        let key = (
            FontId::Math,
            'x',
            (MAX_RASTER_GLYPH_CACHE_ENTRIES - 1) as u32,
        );
        cache.get_or_rasterize(&mut spill, key, || (Placement::default(), vec![0; 1]));
        prepare_raster_glyph_cache(&mut cache);
        assert!(cache.entries.is_empty());
        assert_eq!(cache.bytes, 0);
        assert_eq!(cache.entries.capacity(), 0);
    }

    #[test]
    fn raster_glyph_cache_reentrant_access_uses_a_temporary_cache() {
        with_raster_glyph_cache(|cache| {
            let key = (FontId::Math, 'x', 16.0_f32.to_bits());
            let mut spill = RasterGlyphs::default();
            cache.get_or_rasterize(&mut spill, key, || (Placement::default(), vec![0; 4]));
            with_raster_glyph_cache(|nested| {
                let mut nested_spill = RasterGlyphs::default();
                nested.get_or_rasterize(&mut nested_spill, key, || {
                    (Placement::default(), vec![0; 8])
                });
                assert_eq!(nested.bytes, 8);
            });
            assert_eq!(cache.bytes, 4);
        });
    }

    #[test]
    fn alpha_conversion_tables_match_the_original_float_formulas() {
        for alpha in 0..=255_usize {
            for channel in 0..=255_usize {
                let demultiplied = if alpha == 0 || alpha == 255 {
                    channel as u8
                } else {
                    let factor = alpha as f64 / 255.0;
                    (channel as f64 / factor + 0.5) as u8
                };
                assert_eq!(
                    DEMULTIPLY_TABLE[alpha][channel], demultiplied,
                    "demultiply alpha={alpha} channel={channel}"
                );

                let jpeg = if alpha == 0 {
                    255
                } else if alpha == 255 {
                    channel as u8
                } else {
                    let factor = alpha as f32 / 255.0;
                    let straight = (channel as f32 / factor).min(255.0);
                    (straight * factor + 255.0 * (1.0 - factor)) as u8
                };
                assert_eq!(
                    JPEG_CHANNEL_TABLE[alpha][channel], jpeg,
                    "JPEG alpha={alpha} channel={channel}"
                );
            }
        }
    }

    #[test]
    fn release_thread_render_cache_releases_raster_glyphs() {
        let expression = MathExpr::inline(vec![MathNode::Identifier("x".into())]);
        render_to_image(&expression, &RasterOptions::default()).unwrap();
        let retained = RASTER_GLYPH_CACHE.with(|cache| cache.borrow().bytes);
        assert!(retained > 0);
        assert!(crate::render::release_thread_render_cache());
        RASTER_GLYPH_CACHE.with(|cache| {
            let cache = cache.borrow();
            assert!(cache.entries.is_empty());
            assert_eq!(cache.bytes, 0);
            assert_eq!(cache.entries.capacity(), 0);
        });
    }

    #[test]
    fn large_font_render_does_not_retain_oversized_glyph_bitmaps() {
        let expression = MathExpr::inline(vec![MathNode::Identifier("x".into())]);
        let options = RasterOptions {
            render: RenderOptions {
                font_size_px: 512.0,
                ..RenderOptions::default()
            },
            ..RasterOptions::default()
        };
        render_to_image(&expression, &options).unwrap();
        RASTER_GLYPH_CACHE.with(|cache| {
            let cache = cache.borrow();
            assert!(cache.bytes <= MAX_RASTER_GLYPH_CACHE_BYTES);
            assert!(
                cache
                    .entries
                    .values()
                    .all(|glyph| glyph.bitmap.capacity() <= MAX_RASTER_GLYPH_BYTES)
            );
        });
    }

    #[test]
    fn reflected_asymmetric_glyph_matches_horizontal_pixel_flip() {
        let plain = render_png(vec![MathNode::Identifier("L".into())]);
        let reflected = render_png(vec![MathNode::Reflect {
            content: Box::new(MathNode::Identifier("L".into())),
            text_mode: false,
        }]);
        let plain = Pixmap::decode_png(&plain).unwrap();
        let reflected = Pixmap::decode_png(&reflected).unwrap();
        assert_eq!(
            (plain.width(), plain.height()),
            (reflected.width(), reflected.height())
        );
        for y in 0..plain.height() {
            for x in 0..plain.width() {
                let left = plain.pixel(x, y);
                let right = reflected.pixel(plain.width() - 1 - x, y);
                assert_eq!(left, right, "pixel mismatch at ({x}, {y})");
            }
        }
    }

    #[test]
    fn double_reflection_restores_the_original_pixels() {
        let plain = render_png(vec![MathNode::Identifier("b".into())]);
        let reflected = render_png(vec![MathNode::Reflect {
            content: Box::new(MathNode::Reflect {
                content: Box::new(MathNode::Identifier("b".into())),
                text_mode: false,
            }),
            text_mode: false,
        }]);
        assert_eq!(plain, reflected);
    }

    #[test]
    fn reflected_negative_kern_keeps_ink_inside_the_output() {
        let content = MathNode::Row(vec![
            MathNode::Space(Rational::new(-1, 2)),
            MathNode::Identifier("b".into()),
        ]);
        let reflected = render_png(vec![MathNode::Reflect {
            content: Box::new(content),
            text_mode: false,
        }]);
        let pixmap = Pixmap::decode_png(&reflected).unwrap();
        let mut ink = 0usize;
        for y in 0..pixmap.height() {
            for x in 0..pixmap.width() {
                if pixmap.pixel(x, y).is_some_and(|pixel| pixel.alpha() > 0) {
                    ink += 1;
                }
            }
        }
        assert!(ink > 0);
    }

    #[test]
    fn reflected_offset_overlap_keeps_ink_on_heap_and_arena() {
        let content = MathNode::Row(vec![
            MathNode::Space(Rational::new(-1, 2)),
            MathNode::Identifier("b".into()),
            MathNode::Space(Rational::new(-1, 4)),
            MathNode::Identifier("i".into()),
        ]);
        let plain_expr = MathExpr::inline(vec![content.clone()]);
        let reflected_expr = MathExpr::inline(vec![MathNode::Reflect {
            content: Box::new(content),
            text_mode: false,
        }]);
        let options = RasterOptions::default();
        let plain = Pixmap::decode_png(&render_to_image(&plain_expr, &options).unwrap()).unwrap();
        let reflected_bytes = render_to_image(&reflected_expr, &options).unwrap();
        let compact = CompactExpr::from_math_expr(&reflected_expr).unwrap();
        let arena_bytes = render_to_image_compact(&compact, &options).unwrap();
        assert_eq!(
            reflected_bytes, arena_bytes,
            "heap and arena reflection diverged"
        );
        let reflected = Pixmap::decode_png(&reflected_bytes).unwrap();
        let plain_ink: usize = (0..plain.width())
            .flat_map(|x| (0..plain.height()).map(move |y| (x, y)))
            .filter(|&(x, y)| plain.pixel(x, y).is_some_and(|p| p.alpha() > 0))
            .count();
        let reflected_ink: usize = (0..reflected.width())
            .flat_map(|x| (0..reflected.height()).map(move |y| (x, y)))
            .filter(|&(x, y)| reflected.pixel(x, y).is_some_and(|p| p.alpha() > 0))
            .count();
        assert_eq!(
            (plain.width(), plain.height()),
            (reflected.width(), reflected.height()),
            "reflection changed the bounded output geometry"
        );
        assert!(plain_ink > 0, "offset content should contain source ink");
        assert!(
            reflected_ink >= plain_ink.saturating_sub(2),
            "reflected offset/overlap content lost ink: source={plain_ink}, reflected={reflected_ink}"
        );
    }

    #[test]
    fn reflected_rules_and_paths_paint_on_the_root_pixmap() {
        let contents = [
            MathNode::Rule {
                width: Rational::new(1, 1),
                height: Rational::new(1, 10),
                lift: Rational::zero(),
            },
            MathNode::Cancel {
                stroke: StrokeKind::Forward,
                content: Box::new(MathNode::Identifier("x".into())),
            },
        ];
        let options = RasterOptions::default();
        for content in contents {
            let plain_expr = MathExpr::inline(vec![content.clone()]);
            let reflected_expr = MathExpr::inline(vec![MathNode::Reflect {
                content: Box::new(content),
                text_mode: false,
            }]);
            let plain = render_to_image(&plain_expr, &options).unwrap();
            let reflected = render_to_image(&reflected_expr, &options).unwrap();
            let compact = CompactExpr::from_math_expr(&reflected_expr).unwrap();
            assert_eq!(
                reflected,
                render_to_image_compact(&compact, &options).unwrap(),
                "heap and arena reflection diverged"
            );
            let plain = Pixmap::decode_png(&plain).unwrap();
            let reflected = Pixmap::decode_png(&reflected).unwrap();
            assert_eq!(plain.width(), reflected.width());
            assert_eq!(plain.height(), reflected.height());
            assert!(
                (0..reflected.width())
                    .flat_map(|x| (0..reflected.height()).map(move |y| (x, y)))
                    .any(|(x, y)| reflected.pixel(x, y).is_some_and(|p| p.alpha() > 0)),
                "reflected primitive lost all ink"
            );
        }
    }

    #[test]
    fn png_magic_bytes() {
        let png = render_png(vec![MathNode::Number("1".into())]);
        assert!(png.len() > 8);
        assert_eq!(&png[..4], b"\x89PNG", "should have PNG magic bytes");
    }

    #[test]
    fn jpeg_magic_bytes() {
        let jpg = render_jpeg(vec![MathNode::Number("1".into())]);
        assert!(jpg.len() > 3);
        assert_eq!(jpg[0], 0xFF);
        assert_eq!(jpg[1], 0xD8);
    }

    #[test]
    fn scale_factor_larger_image() {
        let expr = MathExpr::inline(vec![MathNode::Number("42".into())]);
        let opts_1x = RasterOptions {
            scale: 1.0,
            ..RasterOptions::default()
        };
        let opts_2x = RasterOptions {
            scale: 2.0,
            ..RasterOptions::default()
        };
        let png_1x = render_to_image(&expr, &opts_1x).unwrap();
        let png_2x = render_to_image(&expr, &opts_2x).unwrap();
        // 2x should produce significantly more bytes (larger image)
        assert!(
            png_2x.len() > png_1x.len(),
            "2x scale should produce larger PNG"
        );
    }

    #[test]
    fn rejects_invalid_font_size_and_scale() {
        use crate::reader::Reader;

        let expr = MathExpr::inline(vec![MathNode::Number("1".into())]);
        let config = crate::error::Config::default();
        let compact = crate::reader::latex::LatexReader::parse_compact("1", &config).unwrap();

        for font_size_px in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let options = RasterOptions {
                render: RenderOptions {
                    font_size_px,
                    ..RenderOptions::default()
                },
                ..RasterOptions::default()
            };
            for output in [
                render_to_image(&expr, &options),
                render_to_image_compact(&compact.expr, &options),
            ] {
                match output {
                    Err(crate::error::Error::Render { message }) => {
                        assert!(
                            message.contains("font_size_px"),
                            "unexpected validation error: {message}"
                        );
                    },
                    other => panic!("invalid font size should be rejected: {other:?}"),
                }
            }
        }

        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let options = RasterOptions {
                scale,
                ..RasterOptions::default()
            };
            for output in [
                render_to_image(&expr, &options),
                render_to_image_compact(&compact.expr, &options),
            ] {
                match output {
                    Err(crate::error::Error::Render { message }) => {
                        assert!(
                            message.contains("scale"),
                            "unexpected validation error: {message}"
                        );
                    },
                    other => panic!("invalid scale should be rejected: {other:?}"),
                }
            }
        }
    }

    #[test]
    fn compact_raster_rejects_foreign_references() {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let malformed_string = || {
            let mut foreign = crate::ast::arena::AstArena::new();
            let text = foreign.push_str("x");
            let mut arena = crate::ast::arena::AstArena::new();
            let root = arena.push_node(crate::ast::compact::CompactNode::Identifier(text));
            let roots = arena.push_children(&[root]).unwrap();
            CompactExpr::new(arena, roots, crate::ast::DisplayStyle::Inline)
        };
        let malformed_array = || {
            let mut foreign = crate::ast::arena::AstArena::new();
            let padding = foreign.push_node(crate::ast::compact::CompactNode::Row(
                crate::ast::compact::NodeSpan::EMPTY,
            ));
            let _ = foreign.push_children(&[padding]).unwrap();
            let column = foreign.push_node(crate::ast::compact::CompactNode::ColAlign(
                crate::ast::ColumnAlign::Center,
            ));
            let columns = foreign.push_children(&[column]).unwrap();
            let mut arena = crate::ast::arena::AstArena::new();
            let cells = arena.push_children(&[]).unwrap();
            let root = arena.push_node(crate::ast::compact::CompactNode::Array {
                col_aligns: columns,
                cells,
                num_cols: 0,
                arraystretch_pct: 100,
                add_jot: false,
                array_style: false,
                col_seps: 0,
                row_seps: 0,
            });
            let roots = arena.push_children(&[root]).unwrap();
            CompactExpr::new(arena, roots, crate::ast::DisplayStyle::Inline)
        };

        for compact in [malformed_string(), malformed_array()] {
            let result = catch_unwind(AssertUnwindSafe(|| {
                render_to_image_compact(&compact, &RasterOptions::default())
            }));
            assert!(
                result.is_ok(),
                "rasterizing malformed compact input panicked"
            );
            assert!(
                result.unwrap().is_err(),
                "malformed compact input was accepted"
            );
        }
    }

    #[test]
    fn custom_background() {
        let expr = MathExpr::inline(vec![MathNode::Number("1".into())]);
        let options = RasterOptions {
            background: Some([255, 0, 0, 255]), // red background
            ..RasterOptions::default()
        };
        let png = render_to_image(&expr, &options).unwrap();
        assert!(png.len() > 8);
        assert_eq!(&png[..4], b"\x89PNG");
    }

    #[test]
    fn raster_diagnostics_report_missing_glyphs_and_invalid_colors() {
        let expr = MathExpr::inline(vec![MathNode::Color {
            color: "var(--equation-color)".into(),
            content: Box::new(MathNode::Text(crate::ast::TextStyle::Normal, "中".into())),
        }]);
        let options = RasterOptions::default();
        let (png, diagnostics) = render_to_image_with_diagnostics(&expr, &options).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        assert_eq!(png, render_to_image(&expr, &options).unwrap());
        assert!(
            diagnostics.iter().any(|d| d.message.contains("U+4E2D")),
            "{diagnostics:?}"
        );
        assert!(
            diagnostics
                .iter()
                .any(|d| d.message.contains("unsupported raster expression color")),
            "{diagnostics:?}"
        );
    }

    #[test]
    fn default_options() {
        let opts = RasterOptions::default();
        assert_eq!(opts.format, ImageFormat::Png);
        assert_eq!(opts.scale, 1.0);
        assert_eq!(opts.quality, 90);
        assert!(opts.background.is_none());
    }

    #[test]
    fn arena_raster_matches_heap_quadratic() {
        use crate::reader::Reader;

        let config = crate::error::Config::default();
        let compact = crate::reader::latex::LatexReader::parse_compact(
            "x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}",
            &config,
        )
        .unwrap();
        let opts = RasterOptions::default();

        // OLD heap PNG. Compute the style exactly as `render_to_image_compact`
        // does so the comparison is apples-to-apples.
        let style = if opts
            .render
            .display_mode
            .unwrap_or(compact.expr.display == crate::ast::DisplayStyle::Block)
        {
            MathStyle::Display
        } else {
            MathStyle::Text
        };
        let heap_root = crate::render::layout::layout_expr(
            &compact.expr.to_math_expr().unwrap(),
            style,
            &opts.render,
        )
        .unwrap();
        let heap_png = rasterize_layout(&heap_root, &opts, &RasterLimits::default()).unwrap();

        // NEW arena PNG.
        let arena_png = render_to_image_compact(&compact.expr, &opts).unwrap();

        assert_eq!(heap_png, arena_png, "arena raster must match heap raster");
    }

    // --- SVG path parser ---

    #[test]
    fn path_parse_move_line() {
        let path = parse_svg_path("M0,0 L1,1").unwrap();
        let b = path.bounds();
        assert!(b.width() > 0.0 || b.height() > 0.0);
    }

    #[test]
    fn path_parse_empty() {
        assert!(parse_svg_path("").is_none());
    }

    #[test]
    fn path_parse_minified_separatorless_dots() {
        // Minimal SVG path data packs dotted numbers with no separator:
        // `.477.067` is two numbers (0.477, 0.067), not one. The parser must
        // terminate a number at its second '.'.
        let path = parse_svg_path("M.3174.0555L.477.067.017.159Z").expect("must parse");
        let b = path.bounds();
        assert!(b.width() > 0.0 && b.height() > 0.0, "non-degenerate bounds");
    }

    #[test]
    fn parse_number_stops_at_second_dot() {
        let mut it = ".477.067".chars().peekable();
        let a = parse_number(&mut it).unwrap();
        assert!((a - 0.477).abs() < 1e-6, "first number = .477, got {a}");
        let b = parse_number(&mut it).unwrap();
        assert!((b - 0.067).abs() < 1e-6, "second number = .067, got {b}");
    }

    // --- Rendering with various AST nodes ---

    #[test]
    fn fraction_renders() {
        let png = render_png(vec![MathNode::Fraction {
            kind: FractionKind::Normal,
            num: Box::new(MathNode::Number("1".into())),
            den: Box::new(MathNode::Number("2".into())),
            thickness: None,
        }]);
        assert!(png.len() > 100, "fraction should produce non-trivial image");
    }

    #[test]
    fn superscript_renders() {
        let png = render_png(vec![MathNode::Superscript {
            base: Box::new(MathNode::Identifier("x".into())),
            sup: Box::new(MathNode::Number("2".into())),
        }]);
        assert!(png.len() > 100);
    }

    #[test]
    fn sqrt_renders() {
        let png = render_png(vec![MathNode::Sqrt(Box::new(MathNode::Identifier(
            "x".into(),
        )))]);
        assert!(png.len() > 100);
    }

    #[test]
    fn empty_expr_renders() {
        let png = render_png(vec![]);
        assert!(!png.is_empty());
    }

    #[test]
    fn identifier_renders() {
        let png = render_png(vec![MathNode::Identifier("x".into())]);
        assert!(png.len() > 50);
    }

    #[test]
    fn parse_svg_path_handles_fill_prefix() {
        let (_, is_fill) = parse_svg_path_ex("F:M0,0 L1,0 L1,1 L0,1 Z").unwrap();
        assert!(is_fill, "F: prefix should indicate a filled path");
        let (_, is_fill) = parse_svg_path_ex("M0,0 L1,0 L1,1").unwrap();
        assert!(!is_fill, "no prefix should indicate a stroked path");
    }

    #[test]
    fn parse_svg_path_ex_returns_none_for_empty() {
        assert!(parse_svg_path_ex("").is_none());
        assert!(parse_svg_path_ex("F:").is_none());
    }

    #[test]
    fn parse_svg_path_horizontal_vertical() {
        let path = parse_svg_path("M0,0 H5 V3 Z");
        assert!(path.is_some(), "H and V commands should be supported");
    }

    #[test]
    fn parse_svg_path_smooth_cubic() {
        let path = parse_svg_path("M0,0 C1,1 2,0 3,0 S5,1 6,0");
        assert!(path.is_some(), "S command should be supported");
    }

    #[test]
    fn parse_svg_path_smooth_quad() {
        let path = parse_svg_path("M0,0 Q1,1 2,0 T4,0");
        assert!(path.is_some(), "T command should be supported");
    }

    // --- Relative (lowercase) command tests ---

    #[test]
    fn parse_svg_path_relative_line() {
        let path = parse_svg_path("M10,10 l5,5 l-5,0");
        assert!(path.is_some(), "relative l should work");
    }

    #[test]
    fn parse_svg_path_relative_h_v() {
        let path = parse_svg_path("M0,0 h10 v10 h-10 z");
        assert!(path.is_some(), "relative h/v should work");
    }

    #[test]
    fn parse_svg_path_relative_cubic() {
        // Mixed case commands as seen in widehat paths
        let path = parse_svg_path("M529 0h5l519 115c5 1 9 5 9 10 0 1-1 2-1 3l-4 22z");
        assert!(path.is_some(), "mixed case commands should work");
    }

    #[test]
    fn parse_svg_path_relative_move() {
        let path = parse_svg_path("M0,0 L5,5 m10,10 L20,20");
        assert!(path.is_some(), "relative m should work");
    }

    #[test]
    fn parse_svg_path_relative_smooth_cubic() {
        let path = parse_svg_path("M0,0 c1,1 2,0 3,0 s2,1 3,0");
        assert!(path.is_some(), "relative s (smooth cubic) should work");
    }

    #[test]
    fn parse_svg_path_relative_quad() {
        let path = parse_svg_path("M0,0 q1,1 2,0 t2,0");
        assert!(path.is_some(), "relative q and t should work");
    }

    // --- Arc command tests ---

    #[test]
    fn parse_svg_path_arc() {
        let path = parse_svg_path("M0.14,0.07 a0.07,0.07 0 1 1 -0.14,0 a0.07,0.07 0 1 1 0.14,0 Z");
        assert!(path.is_some(), "arc command should work");
    }

    #[test]
    fn parse_svg_path_arc_absolute() {
        let path = parse_svg_path("M10,80 A25,25 0 0 1 50,80");
        assert!(path.is_some(), "absolute arc command should work");
    }

    #[test]
    fn parse_svg_path_dot_circle_filled() {
        let result = parse_svg_path_ex(
            "F:M0.1400,0.0700 a0.0700,0.0700 0 1 1 -0.1400,0 a0.0700,0.0700 0 1 1 0.1400,0 Z",
        );
        assert!(result.is_some(), "dot circle should parse");
        let (_, is_fill) = result.unwrap();
        assert!(is_fill, "dot circle should be filled");
    }

    #[test]
    fn parse_svg_path_widehat() {
        let path = parse_svg_path(
            "M529 0h5l519 115c5 1 9 5 9 10 0 1-1 2-1 3l-4 22c-1 5-5 9-11 9h-2L532 67 19 159h-2c-5 0-9-4-11-9l-5-22c-1-6 2-12 8-13z",
        );
        assert!(path.is_some(), "widehat path should parse");
    }

    // --- Negative space / clipping tests ---

    #[test]
    fn negative_space_does_not_clip() {
        // Triple negative thin space (\!\!\!x) should produce a valid PNG,
        // not blank or clipped output.
        let nodes = vec![
            MathNode::Space(Rational::new(-3, 18)),
            MathNode::Space(Rational::new(-3, 18)),
            MathNode::Space(Rational::new(-3, 18)),
            MathNode::Identifier("x".into()),
        ];
        let png = render_png(nodes);
        assert!(
            png.len() > 100,
            "negative-space expression should produce a non-trivial image"
        );
        assert_eq!(&png[..4], b"\x89PNG");
    }

    #[test]
    fn compute_x_bounds_detects_negative_shift() {
        use crate::render::layout::PositionedBox;
        // Build a minimal HBox with a negative kern followed by a glyph
        let kern = PositionedBox::at_origin(LayoutBox {
            width: 0.0,
            height: 0.0,
            depth: 0.0,
            kind: BoxKind::Kern,
        });
        let glyph = PositionedBox::new(
            -0.5,
            0.0,
            LayoutBox {
                width: 0.6,
                height: 0.7,
                depth: 0.1,
                kind: BoxKind::Glyph {
                    ch: 'x',
                    size: 1.0,
                    italic: false,
                    font: FontId::Math,
                },
            },
        );
        let root = LayoutBox {
            width: 0.1, // artificially narrow
            height: 0.7,
            depth: 0.1,
            kind: BoxKind::HBox {
                children: vec![kern, glyph],
            },
        };
        let (min_x, max_x) = compute_x_bounds(&root, 0.0);
        assert!(min_x < 0.0, "min_x should be negative: got {min_x}");
        assert!(
            (max_x - 0.1).abs() < 1e-9,
            "max_x should be 0.1: got {max_x}"
        );
    }

    #[test]
    fn parse_svg_path_z_restores_subpath_start() {
        // After Z, the current position should be the subpath start (M coords).
        // Then a relative lineto should be relative to that start, not the last point before Z.
        let path = parse_svg_path("M10,10 L20,20 Z l5,0");
        assert!(
            path.is_some(),
            "path with Z followed by relative command should parse"
        );
    }

    #[test]
    fn parse_svg_path_multiple_subpaths() {
        // Two subpaths: first closes at M origin, second starts elsewhere
        let path = parse_svg_path("M0,0 L10,10 Z M20,20 L30,30 Z");
        assert!(path.is_some(), "multiple closed subpaths should parse");
    }

    #[test]
    fn parse_svg_path_filled_prefix() {
        // Test the F: prefix for filled paths
        let result = parse_svg_path_ex("F:M0,0 L10,0 L10,10 Z");
        assert!(result.is_some(), "filled path should parse");
        let (_, is_fill) = result.unwrap();
        assert!(is_fill, "F: prefix should set fill mode");
    }

    #[test]
    fn parse_svg_path_stroke_no_prefix() {
        let result = parse_svg_path_ex("M0,0 L10,0 L10,10 Z");
        assert!(result.is_some(), "stroke path should parse");
        let (_, is_fill) = result.unwrap();
        assert!(!is_fill, "no prefix should be stroke mode");
    }

    // --- Implicit command repetition tests ---

    #[test]
    fn parse_svg_path_implicit_lineto_after_moveto() {
        // After M, implicit coordinates are treated as L (lineto).
        // SVG spec: "If a moveto is followed by multiple pairs of coordinates,
        // the subsequent pairs are treated as implicit lineto commands."
        let path = parse_svg_path("M0,0 10,10 20,0 Z");
        assert!(path.is_some(), "implicit L after M should work");
    }

    #[test]
    fn parse_svg_path_implicit_cubic_repeat() {
        // After c, subsequent coordinate groups repeat the c command.
        // This is the pattern used in KaTeX widetilde paths.
        let path = parse_svg_path("M0,0 c1,2 3,4 5,6 7,8 9,10 11,12");
        assert!(path.is_some(), "implicit c repeat should work");
    }

    #[test]
    fn parse_svg_path_implicit_relative_lineto() {
        // After m, implicit coordinates become l (relative lineto).
        let path = parse_svg_path("m0,0 5,5 10,0 Z");
        assert!(path.is_some(), "implicit l after m should work");
    }

    #[test]
    fn parse_svg_path_widetilde_full() {
        // Full widetilde tier-0 path from KaTeX with implicit c repetitions.
        let path = parse_svg_path(
            "M200 55.538c-77 0-168 73.953-177 73.953-3 0-7-2.175-9-5.437L2 97c-1-2-2-4-2-6 0-4 2-7 5-9l20-12C116 12 171 0 207 0c86 0 114 68 191 68 78 0 168-68 177-68 4 0 7 2 9 5l12 19c1 2.175 2 4.35 2 6.525 0 4.35-2 7.613-5 9.788l-19 13.05c-92 63.077-116.937 75.308-183 76.128-68.267.847-113-73.952-191-73.952z",
        );
        assert!(
            path.is_some(),
            "full widetilde path with implicit repeats should parse"
        );
    }

    #[test]
    fn parse_svg_path_implicit_h_repeat() {
        // After H, implicit numbers repeat H.
        let path = parse_svg_path("M0,0 H10 20 30");
        assert!(path.is_some(), "implicit H repeat should work");
    }

    #[test]
    fn parse_svg_path_implicit_v_repeat() {
        // After V, implicit numbers repeat V.
        let path = parse_svg_path("M0,0 V10 20 30");
        assert!(path.is_some(), "implicit V repeat should work");
    }

    #[test]
    fn parse_svg_path_widehat_full() {
        // Full widehat path from KaTeX with implicit command repeats.
        let path = parse_svg_path(
            "M1181 0h2l1171 176c6 0 10 5 10 11l-2 23c-1 6-5 10-11 10h-1L1182 67 15 220h-1c-6 0-10-4-11-10l-2-23c-1-6 4-11 10-11z",
        );
        assert!(path.is_some(), "full widehat path should parse");
    }
}
