//! TeX-style layout and rendering: turns the AST into positioned boxes and emits
//! SVG (and, with the `raster` feature, PNG/JPEG) output.

#[doc(hidden)]
pub mod arena;
// `#[allow(dead_code)]`: these modules were previously `pub` and reachable as
// API; now `pub(crate)` some helpers are unused internally but kept for the
// render engine's completeness.
#[allow(dead_code)]
pub(crate) mod delimiter_paths;
#[doc(hidden)]
pub mod emit;
mod font_cache;
#[cfg(feature = "render")]
#[allow(dead_code)]
pub(crate) mod font_embed;
#[cfg(feature = "render")]
#[allow(dead_code)]
pub(crate) mod fonts_registry;
#[cfg(feature = "render")]
pub(crate) mod glyph_fallback;
pub(crate) mod glyph_variants;
#[doc(hidden)]
pub mod layout;
pub(crate) mod math_table;
#[allow(dead_code)]
pub(crate) mod metrics;
pub(crate) mod paint;
#[allow(dead_code)]
pub(crate) mod params;
pub(crate) mod path_writer;
#[cfg(feature = "raster")]
pub mod raster;
pub mod spacing;
pub use crate::ast::style;
#[cfg(feature = "render")]
pub(crate) mod subset;
#[cfg(feature = "render")]
pub(crate) mod svg_writer;

/// Embedded Latin Modern Math font data, shared between font-embed and raster features.
pub(crate) static FONT_DATA: &[u8] = include_bytes!("fonts/LatinModernMath-Regular.otf");

use std::cell::RefCell;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use crate::ast::compact::CompactExpr;
use crate::ast::{DisplayStyle, MathExpr};
use crate::error::{Diagnostic, DiagnosticCode, DiagnosticKind, DiagnosticRecord, Result};
use crate::writer::xml_chars;
use std::collections::HashSet;

thread_local! {
    /// Per-thread reusable layout arena for the cold-by-default compact SVG
    /// entry points. Reusing it lets the *default* public API capture the
    /// warm-arena allocation-reuse benefit (the layout pass clears the arena on
    /// entry, so reuse is always correct and output is byte-identical — guarded
    /// by `render_to_svg_compact_arena_matches_heap`). A `try_borrow_mut`
    /// fallback keeps the API correct even under (currently impossible)
    /// re-entrant calls.
    static LAYOUT_ARENA_POOL: RefCell<arena::LayoutArena> =
        RefCell::new(arena::LayoutArena::new());
}

/// Run `f` with the pooled per-thread layout arena, falling back to a fresh
/// arena if the pool is already borrowed (re-entrancy guard). Generic over the
/// result type so both the SVG (`String`) and raster (`Vec<u8>`) entry points
/// can share one pool.
pub(crate) fn with_pooled_arena<T, F>(f: F) -> Result<T>
where
    F: FnOnce(&mut arena::LayoutArena) -> Result<T>,
{
    LAYOUT_ARENA_POOL.with(|cell| match cell.try_borrow_mut() {
        Ok(mut arena) => f(&mut arena),
        Err(_) => {
            let mut arena = arena::LayoutArena::new();
            f(&mut arena)
        },
    })
}

/// Release the pooled layout scratch arena for the current worker thread.
///
/// Returns true when the pool was available and replaced with a fresh arena.
/// A false result means a nested render currently holds the pool, so callers
/// can retry after that request returns. Prepared renders own their arena and
/// are unaffected by this operation. Embedded font caches remain process
/// resident, while raster glyph bitmaps are released with the same call when
/// the `raster` feature is enabled.
pub fn release_thread_render_cache() -> bool {
    let arena_released = LAYOUT_ARENA_POOL.with(|cell| match cell.try_borrow_mut() {
        Ok(mut arena) => {
            *arena = arena::LayoutArena::new();
            true
        },
        Err(_) => false,
    });
    #[cfg(feature = "raster")]
    let raster_released = raster::release_thread_raster_cache();
    #[cfg(not(feature = "raster"))]
    let raster_released = true;
    arena_released && raster_released
}

/// Release the process-wide outline, text metric and assembled fallback caches.
/// Each of the two outline maps holds at most 4,096 entries and 4 MiB of path
/// string capacity. The text metrics map holds at most 4,096 entries. Fallback
/// outlines are limited to the embedded recipe table. Fixed font tables are
/// initialized once per process. In-flight renders can retain their own
/// references and later renders can refill the caches.
pub fn clear_font_caches() {
    font_embed::clear_caches();
    fonts_registry::clear_cache();
    glyph_fallback::clear_cache();
}

/// Options controlling SVG rendering output.
#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// Base font size in pixels. Must be finite and positive (default: 16.0).
    pub font_size_px: f64,
    /// Whether to render in display mode. If None, uses MathExpr.display.
    pub display_mode: Option<bool>,
    /// Foreground color for text and rules (default: "currentColor").
    pub fg_color: String,
    /// CSS font-family for text elements (default: "serif").
    pub font_family: String,
}

/// Options for standalone SVG output and document metadata.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct SvgOptions {
    /// Rendering and geometry options.
    pub render: RenderOptions,
    /// SVG backend.
    pub mode: SvgMode,
    title: Option<String>,
    aria_label: Option<String>,
    id_prefix: Option<String>,
}

/// SVG rendering backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SvgMode {
    /// Embed covered glyph outlines in the document.
    #[default]
    Standalone,
    /// Emit client-font text elements.
    Text,
}

/// Escaped metadata split at the SVG root boundary.
///
/// Attributes belong inside the opening `<svg>` tag, while the title element
/// belongs immediately after that tag. Keeping the two pieces separate lets
/// emitters stream metadata at the root instead of copying an already-built
/// document to insert it afterward.
pub(crate) struct SvgMetadata {
    attrs: String,
    body: String,
}

impl SvgMetadata {
    pub(crate) fn attrs(&self) -> &str {
        &self.attrs
    }

    pub(crate) fn body(&self) -> &str {
        &self.body
    }

    pub(crate) fn len(&self) -> usize {
        self.attrs.len() + self.body.len()
    }
}

impl SvgOptions {
    /// Create SVG options from ordinary rendering options.
    #[must_use]
    pub fn new(render: RenderOptions) -> Self {
        Self {
            render,
            mode: SvgMode::Standalone,
            ..Self::default()
        }
    }

    /// Select the SVG backend.
    #[must_use]
    pub fn with_mode(mut self, mode: SvgMode) -> Self {
        self.mode = mode;
        self
    }

    /// Add a document title element.
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Add an accessible ARIA label and mark the SVG as an image.
    #[must_use]
    pub fn with_aria_label(mut self, label: impl Into<String>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Prefix generated glyph IDs so several inline SVG documents can coexist.
    pub fn with_id_prefix(mut self, prefix: impl Into<String>) -> Result<Self> {
        let prefix = prefix.into();
        if !prefix.is_empty()
            && !prefix.bytes().enumerate().all(|(index, byte)| {
                byte.is_ascii_alphanumeric()
                    || matches!(byte, b'_' | b'-' | b'.')
                    || (index == 0 && byte == b':')
            })
        {
            return Err(crate::error::Error::Render {
                message: "SVG id_prefix must contain only ASCII XML name characters".into(),
            });
        }
        if !prefix.is_empty()
            && !prefix
                .as_bytes()
                .first()
                .is_some_and(|byte| byte.is_ascii_alphabetic() || matches!(byte, b'_' | b':'))
        {
            return Err(crate::error::Error::Render {
                message: "SVG id_prefix must start with an ASCII letter, '_' or ':'".into(),
            });
        }
        self.id_prefix = Some(prefix);
        Ok(self)
    }

    pub(crate) fn id_prefix(&self) -> Option<&str> {
        self.id_prefix
            .as_deref()
            .filter(|prefix| !prefix.is_empty())
    }

    fn metadata_markup(&self) -> Result<SvgMetadata> {
        self.render.validate()?;
        let mut attrs = String::new();
        if self.aria_label.is_some() {
            attrs.push_str(r#" role="img" aria-label=""#);
            if let Some(label) = self.aria_label.as_deref() {
                emit::push_xml_escaped(&mut attrs, label);
            }
            attrs.push('"');
        } else if self.title.is_some() {
            attrs.push_str(r#" role="img"#);
        }
        let mut body = String::new();
        if let Some(title) = self.title.as_deref() {
            body.push_str("<title>");
            emit::push_xml_escaped(&mut body, title);
            body.push_str("</title>");
        }
        Ok(SvgMetadata { attrs, body })
    }

    pub(crate) fn limits_for_metadata(
        &self,
        limits: &SvgLimits,
    ) -> Result<(SvgMetadata, SvgLimits)> {
        reject_if_cancelled(limits)?;
        let metadata_len = self.metadata_len();
        if let Some(max) = limits.max_bytes
            && metadata_len > max
        {
            return Err(crate::error::Error::OutputLimit { limit: max });
        }
        let metadata = self.metadata_markup()?;
        // Metadata is streamed into the root opening tag by each emitter, so
        // the sink's ordinary byte counter accounts for it exactly once.
        Ok((metadata, limits.clone()))
    }

    fn metadata_len(&self) -> usize {
        let label_len = self.aria_label.as_deref().map_or(0, xml_escaped_len);
        let title_len = self.title.as_deref().map_or(0, xml_escaped_len);
        let role_len = if self.aria_label.is_some() {
            r#" role="img" aria-label=""#.len() + 1
        } else if self.title.is_some() {
            r#" role="img"#.len()
        } else {
            0
        };
        role_len
            + label_len
            + title_len
            + if self.title.is_some() {
                "<title></title>".len()
            } else {
                0
            }
    }
}

fn xml_escaped_len(value: &str) -> usize {
    value.chars().fold(0usize, |length, ch| {
        let add = if !xml_chars::is_xml_char(ch) {
            3
        } else {
            match ch {
                '<' | '>' => 4,
                '&' => 5,
                '"' | '\'' => 6,
                _ => ch.len_utf8(),
            }
        };
        length.saturating_add(add)
    })
}

/// Limits for bounded SVG rendering requests.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct SvgLimits {
    /// Maximum number of bytes retained in the SVG output. `None` is unbounded.
    pub max_bytes: Option<usize>,
    /// Optional cancellation flag checked while output is emitted.
    pub cancellation: Option<Arc<AtomicBool>>,
    output_limits: Option<crate::OutputLimits>,
    request_cancellation: Option<Arc<AtomicBool>>,
}

impl SvgLimits {
    /// Return an output limit measured in UTF-8 bytes.
    #[must_use]
    pub const fn with_max_bytes(max_bytes: usize) -> Self {
        Self {
            max_bytes: Some(max_bytes),
            cancellation: None,
            output_limits: None,
            request_cancellation: None,
        }
    }

    /// Add a cancellation flag to this request. Set it from another thread to
    /// stop emission at the next output boundary.
    #[must_use]
    pub fn with_cancellation(mut self, cancellation: Arc<AtomicBool>) -> Self {
        self.cancellation = Some(cancellation);
        self
    }

    /// Apply a shared text-output budget and cancellation policy.
    #[must_use]
    pub fn with_output_limits(mut self, output: &crate::writer::limits::OutputLimits) -> Self {
        self.max_bytes = match (self.max_bytes, output.max_bytes) {
            (Some(current), Some(shared)) => Some(current.min(shared)),
            (None, shared) => shared,
            (current, None) => current,
        };
        self.output_limits = Some(output.clone());
        self
    }

    /// Share cancellation with a request control.
    #[must_use]
    pub fn with_request_control(mut self, control: &crate::RequestControl) -> Self {
        self.request_cancellation = Some(control.cancellation_handle());
        self
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancellation
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
            || self
                .output_limits
                .as_ref()
                .is_some_and(crate::OutputLimits::is_cancelled)
            || self
                .request_cancellation
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }
}

fn reject_if_cancelled(limits: &SvgLimits) -> Result<()> {
    if limits.is_cancelled() {
        return Err(crate::error::Error::RequestCancelled);
    }
    Ok(())
}

/// Geometry of a prepared render in pixels.
///
/// The dimensions include the small padding used by SVG output. `baseline_px`
/// is measured from the top of that output, and `depth_px` is the distance
/// from the baseline to the bottom padding. `view_box_x_px` is the left edge of
/// the padded SVG view box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderGeometry {
    /// Output width in pixels at the requested font size.
    pub width_px: f64,
    /// Output height in pixels at the requested font size.
    pub height_px: f64,
    /// Baseline position measured from the top of the output.
    pub baseline_px: f64,
    /// Distance from the baseline to the bottom of the output.
    pub depth_px: f64,
    /// Left edge of the padded SVG view box.
    pub view_box_x_px: f64,
}

/// A laid-out expression that can be emitted in several formats.
///
/// Preparing an expression performs validation and layout once. The resulting
/// value can then produce text SVG, standalone SVG, and raster images without
/// traversing the AST and running the layout engine again. Rendering options
/// may change font size, colors, font family, raster scale, background, and
/// image format. If `display_mode` is set, it must agree with the mode used
/// when the layout was prepared.
pub struct PreparedRender {
    layout_arena: arena::LayoutArena,
    root: arena::LayoutBoxId,
    display_mode: bool,
}

/// Charge the work needed to traverse and lay out a compact expression. The
/// AST node and child-reference counts provide a stable lower bound for the
/// secondary layout tree. Layout helpers currently return a box ID rather than
/// a fallible result, so this preflight charge is the indivisible layout step.
/// SVG emission then checks the request at every bounded output chunk.
fn charge_compact_render_work(expr: &CompactExpr) -> Result<()> {
    let units = expr
        .arena
        .node_count()
        .saturating_add(expr.arena.children_count())
        .max(1);
    crate::error::request_checkpoint(units)
}

fn charge_heap_render_work(expr: &MathExpr) -> Result<()> {
    if !crate::error::request_control_active() {
        return Ok(());
    }

    struct Counter {
        error: Option<crate::error::Error>,
    }

    impl crate::ast::visit::Visitor for Counter {
        fn visit_node(&mut self, node: &crate::ast::MathNode) {
            if self.error.is_some() {
                return;
            }
            if let Err(error) = crate::error::request_checkpoint(1) {
                self.error = Some(error);
                return;
            }
            crate::ast::visit::walk_node(self, node);
        }

        fn visit_fenced_separator(&mut self, _separator: &str) {
            if self.error.is_none()
                && let Err(error) = crate::error::request_checkpoint(1)
            {
                self.error = Some(error);
            }
        }
    }

    let mut counter = Counter { error: None };
    crate::ast::visit::Visitor::visit_expr(&mut counter, expr);
    counter.error.map_or(Ok(()), Err)
}

fn charge_prepared_render_work(arena: &arena::LayoutArena) -> Result<()> {
    crate::error::request_checkpoint(arena.work_units())
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            font_size_px: 16.0,
            display_mode: None,
            fg_color: "currentColor".into(),
            font_family: "KaTeX_Main, Latin Modern Math, STIX Two Math, Cambria Math, serif".into(),
        }
    }
}

impl RenderOptions {
    /// Validate the numeric options used to turn layout units into pixels.
    ///
    /// Layout itself works in em units, so an invalid font size would only be
    /// discovered while emitting output. Rejecting it at the public rendering
    /// boundary keeps all SVG entry points from producing malformed dimensions
    /// (and gives raster rendering the same behavior).
    pub(crate) fn validate(&self) -> Result<()> {
        if !self.font_size_px.is_finite() || self.font_size_px <= 0.0 {
            return Err(crate::error::Error::Render {
                message: "font_size_px must be finite and greater than zero".into(),
            });
        }
        Ok(())
    }

    /// Resolve whether display mode is active, considering expr metadata.
    #[must_use]
    pub fn is_display(&self, expr: &MathExpr) -> bool {
        self.display_mode
            .unwrap_or(expr.display == DisplayStyle::Block)
    }
}

/// Prepare a heap expression for repeated rendering.
pub fn prepare_render(expr: &MathExpr, options: &RenderOptions) -> Result<PreparedRender> {
    options.validate()?;
    let compact = CompactExpr::from_math_expr(expr)?;
    prepare_render_compact(&compact, options)
}

/// Prepare a compact expression for repeated rendering.
pub fn prepare_render_compact(
    expr: &CompactExpr,
    options: &RenderOptions,
) -> Result<PreparedRender> {
    options.validate()?;
    crate::ast::validate_compact_for_write(&expr.arena, expr.roots, crate::ast::MAX_AST_DEPTH)?;
    charge_compact_render_work(expr)?;
    let display_mode = options
        .display_mode
        .unwrap_or(expr.display == DisplayStyle::Block);
    let style = if display_mode {
        style::MathStyle::Display
    } else {
        style::MathStyle::Text
    };
    let mut layout_arena = arena::LayoutArena::new();
    let root = layout::LayoutBuilder::new(style, options).layout(&mut layout_arena, expr);
    Ok(PreparedRender {
        layout_arena,
        root,
        display_mode,
    })
}

impl PreparedRender {
    fn validate_options(&self, options: &RenderOptions) -> Result<()> {
        options.validate()?;
        if let Some(display_mode) = options.display_mode
            && display_mode != self.display_mode
        {
            return Err(crate::error::Error::Render {
                message: "display_mode does not match the prepared layout".into(),
            });
        }
        Ok(())
    }

    fn charge_output_work(&self) -> Result<()> {
        charge_prepared_render_work(&self.layout_arena)
    }

    fn svg_geometry(&self, options: &RenderOptions) -> Result<RenderGeometry> {
        self.validate_options(options)?;
        let root = self.layout_arena.get(self.root);
        let em = options.font_size_px;
        let (view_x_px, width_px) = emit::svg_x_bounds_px_arena(&self.layout_arena, self.root, em);
        let height_px = (root.height + root.depth) * em;
        let depth_px = root.depth * em;
        let pad = 0.08 * em;
        emit::validate_svg_geometry(
            view_x_px - pad,
            width_px + 2.0 * pad,
            height_px + 2.0 * pad,
            root.height * em + pad,
            depth_px + pad,
        )?;
        Ok(RenderGeometry {
            width_px: width_px + 2.0 * pad,
            height_px: height_px + 2.0 * pad,
            baseline_px: root.height * em + pad,
            depth_px: depth_px + pad,
            view_box_x_px: view_x_px - pad,
        })
    }

    /// Return output geometry at the font size in `options`.
    pub fn geometry(&self, options: &RenderOptions) -> Result<RenderGeometry> {
        self.svg_geometry(options)
    }

    /// Emit a text-based SVG using client-installed fonts.
    pub fn to_svg_text(&self, options: &RenderOptions) -> Result<String> {
        self.charge_output_work()?;
        self.svg_geometry(options)?;
        if crate::error::request_control_active() {
            return emit::emit_svg_arena_with_limits(
                &self.layout_arena,
                self.root,
                options,
                &SvgLimits::default(),
            );
        }
        Ok(emit::emit_svg_arena(&self.layout_arena, self.root, options))
    }

    /// Emit a text SVG with a caller-selected output byte budget and
    /// cancellation flag.
    pub fn to_svg_text_with_limits(
        &self,
        options: &RenderOptions,
        limits: &SvgLimits,
    ) -> Result<String> {
        reject_if_cancelled(limits)?;
        self.charge_output_work()?;
        self.svg_geometry(options)?;
        emit::emit_svg_arena_with_limits(&self.layout_arena, self.root, options, limits)
    }

    /// Emit a text-based SVG and report glyph fallbacks.
    pub fn to_svg_text_with_diagnostics(
        &self,
        options: &RenderOptions,
    ) -> Result<(String, Vec<Diagnostic>)> {
        self.charge_output_work()?;
        self.svg_geometry(options)?;
        let diagnostics = svg_diagnostics_arena(&self.layout_arena, self.root, &options.fg_color);
        let output = if crate::error::request_control_active() {
            emit::emit_svg_arena_with_limits(
                &self.layout_arena,
                self.root,
                options,
                &SvgLimits::default(),
            )?
        } else {
            emit::emit_svg_arena(&self.layout_arena, self.root, options)
        };
        Ok((output, diagnostics))
    }

    /// Return structured SVG fallback records without emitting an SVG.
    pub fn svg_diagnostic_records(&self, options: &RenderOptions) -> Result<Vec<DiagnosticRecord>> {
        self.charge_output_work()?;
        self.svg_geometry(options)?;
        Ok(svg_diagnostic_records_arena(
            &self.layout_arena,
            self.root,
            &options.fg_color,
        ))
    }

    /// Emit a standalone SVG with embedded glyph outlines.
    #[cfg(feature = "render")]
    pub fn to_svg(&self, options: &RenderOptions) -> Result<String> {
        self.charge_output_work()?;
        self.svg_geometry(options)?;
        if crate::error::request_control_active() {
            return emit_standalone_compact_with_limits(
                &self.layout_arena,
                self.root,
                options,
                &SvgLimits::default(),
                None,
                None,
            );
        }
        Ok(emit_standalone_svg(&self.layout_arena, self.root, options))
    }

    /// Emit a prepared SVG using the selected backend and metadata profile.
    pub fn to_svg_with_svg_options(&self, options: &SvgOptions) -> Result<String> {
        if crate::error::request_control_active() {
            return self.to_svg_with_svg_options_and_limits(options, &SvgLimits::default());
        }
        self.charge_output_work()?;
        self.svg_geometry(&options.render)?;
        let metadata = options.metadata_markup()?;
        let output = match options.mode {
            SvgMode::Text => emit::emit_svg_arena_with_metadata(
                &self.layout_arena,
                self.root,
                &options.render,
                &metadata,
            ),
            SvgMode::Standalone => emit_prepared_standalone(
                &self.layout_arena,
                self.root,
                &options.render,
                options.id_prefix(),
                Some(&metadata),
            ),
        };
        Ok(output)
    }

    /// Emit a prepared SVG with metadata, a byte budget, and cancellation.
    pub fn to_svg_with_svg_options_and_limits(
        &self,
        options: &SvgOptions,
        limits: &SvgLimits,
    ) -> Result<String> {
        reject_if_cancelled(limits)?;
        self.charge_output_work()?;
        self.svg_geometry(&options.render)?;
        let (metadata, limits) = options.limits_for_metadata(limits)?;
        let output = match options.mode {
            SvgMode::Text => emit::emit_svg_arena_with_metadata_and_limits(
                &self.layout_arena,
                self.root,
                &options.render,
                &metadata,
                &limits,
            )?,
            SvgMode::Standalone => emit_prepared_standalone_with_limits(
                &self.layout_arena,
                self.root,
                &options.render,
                &limits,
                options.id_prefix(),
                Some(&metadata),
            )?,
        };
        Ok(output)
    }

    /// Emit a prepared SVG with metadata and fallback diagnostics.
    pub fn to_svg_with_svg_options_and_diagnostics(
        &self,
        options: &SvgOptions,
    ) -> Result<(String, Vec<Diagnostic>)> {
        if crate::error::request_control_active() {
            let output = self.to_svg_with_svg_options_and_limits(options, &SvgLimits::default())?;
            self.charge_output_work()?;
            let diagnostics =
                svg_diagnostics_arena(&self.layout_arena, self.root, &options.render.fg_color);
            return Ok((output, diagnostics));
        }
        self.charge_output_work()?;
        self.svg_geometry(&options.render)?;
        let diagnostics =
            svg_diagnostics_arena(&self.layout_arena, self.root, &options.render.fg_color);
        Ok((self.to_svg_with_svg_options(options)?, diagnostics))
    }

    /// Emit a prepared SVG with metadata, fallback diagnostics, a byte budget,
    /// and cancellation.
    pub fn to_svg_with_svg_options_and_limits_and_diagnostics(
        &self,
        options: &SvgOptions,
        limits: &SvgLimits,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let output = self.to_svg_with_svg_options_and_limits(options, limits)?;
        self.charge_output_work()?;
        let diagnostics =
            svg_diagnostics_arena(&self.layout_arena, self.root, &options.render.fg_color);
        Ok((output, diagnostics))
    }

    /// Emit an embedded-outline SVG with a caller-selected output byte budget
    /// and cancellation flag.
    #[cfg(feature = "render")]
    pub fn to_svg_with_limits(
        &self,
        options: &RenderOptions,
        limits: &SvgLimits,
    ) -> Result<String> {
        reject_if_cancelled(limits)?;
        self.charge_output_work()?;
        self.svg_geometry(options)?;
        let chars = subset::collect_chars_arena(&self.layout_arena, self.root);
        let mut glyphs = subset::build_glyph_set(&chars);
        let variants = subset::collect_variants_arena(&self.layout_arena, self.root);
        subset::add_variants(&mut glyphs, &variants);
        svg_writer::emit_svg_with_fonts_arena_limits(
            &self.layout_arena,
            self.root,
            options,
            &glyphs,
            limits,
        )
    }

    /// Emit a standalone SVG and report glyph fallbacks.
    #[cfg(feature = "render")]
    pub fn to_svg_with_diagnostics(
        &self,
        options: &RenderOptions,
    ) -> Result<(String, Vec<Diagnostic>)> {
        self.charge_output_work()?;
        self.svg_geometry(options)?;
        let diagnostics = svg_diagnostics_arena(&self.layout_arena, self.root, &options.fg_color);
        let output = if crate::error::request_control_active() {
            emit_standalone_compact_with_limits(
                &self.layout_arena,
                self.root,
                options,
                &SvgLimits::default(),
                None,
                None,
            )?
        } else {
            emit_standalone_svg(&self.layout_arena, self.root, options)
        };
        Ok((output, diagnostics))
    }

    /// Emit a raster image using the format and raster settings in `options`.
    #[cfg(feature = "raster")]
    pub fn to_image(&self, options: &raster::RasterOptions) -> Result<Vec<u8>> {
        self.to_image_with_limits(options, &raster::RasterLimits::default())
    }

    /// Emit a raster image while enforcing a caller-selected pixel budget.
    #[cfg(feature = "raster")]
    pub fn to_image_with_limits(
        &self,
        options: &raster::RasterOptions,
        limits: &raster::RasterLimits,
    ) -> Result<Vec<u8>> {
        options.validate()?;
        self.charge_output_work()?;
        self.validate_options(&options.render)?;
        raster::rasterize_layout_arena(&self.layout_arena, self.root, options, limits)
    }

    /// Emit a raster image with pixel, output-byte, and cancellation limits.
    #[cfg(feature = "raster")]
    pub fn to_image_with_request_limits(
        &self,
        options: &raster::RasterOptions,
        limits: &raster::RasterRequestLimits,
    ) -> Result<Vec<u8>> {
        options.validate()?;
        self.validate_options(&options.render)?;
        raster::rasterize_layout_arena_with_output(
            &self.layout_arena,
            self.root,
            options,
            &limits.pixels(),
            limits.output(),
        )
    }

    /// Emit a raster image and report missing glyphs and unsupported colors.
    #[cfg(feature = "raster")]
    pub fn to_image_with_diagnostics(
        &self,
        options: &raster::RasterOptions,
    ) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
        self.to_image_with_diagnostics_and_limits(options, &raster::RasterLimits::default())
    }

    /// Return structured raster fallback records without encoding an image.
    #[cfg(feature = "raster")]
    pub fn raster_diagnostic_records(
        &self,
        options: &raster::RasterOptions,
    ) -> Result<Vec<DiagnosticRecord>> {
        options.validate()?;
        self.charge_output_work()?;
        self.validate_options(&options.render)?;
        Ok(raster::raster_diagnostic_records_arena(
            &self.layout_arena,
            self.root,
            &options.render.fg_color,
        ))
    }

    /// Emit a raster image with diagnostics and a caller-selected pixel budget.
    #[cfg(feature = "raster")]
    pub fn to_image_with_diagnostics_and_limits(
        &self,
        options: &raster::RasterOptions,
        limits: &raster::RasterLimits,
    ) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
        options.validate()?;
        self.charge_output_work()?;
        self.validate_options(&options.render)?;
        let diagnostics = raster::raster_diagnostics_arena(
            &self.layout_arena,
            self.root,
            &options.render.fg_color,
        );
        let image = raster::rasterize_layout_arena(&self.layout_arena, self.root, options, limits)?;
        Ok((image, diagnostics))
    }

    /// Emit a raster image with diagnostics and request limits.
    #[cfg(feature = "raster")]
    pub fn to_image_with_diagnostics_and_request_limits(
        &self,
        options: &raster::RasterOptions,
        limits: &raster::RasterRequestLimits,
    ) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
        options.validate()?;
        self.validate_options(&options.render)?;
        let diagnostics = raster::raster_diagnostics_arena(
            &self.layout_arena,
            self.root,
            &options.render.fg_color,
        );
        let image = raster::rasterize_layout_arena_with_output(
            &self.layout_arena,
            self.root,
            options,
            &limits.pixels(),
            limits.output(),
        )?;
        Ok((image, diagnostics))
    }

    /// Emit PNG bytes using the supplied raster settings.
    #[cfg(feature = "raster")]
    pub fn to_png(&self, options: &raster::RasterOptions) -> Result<Vec<u8>> {
        let options = raster::RasterOptions {
            format: raster::ImageFormat::Png,
            ..options.clone()
        };
        self.to_image(&options)
    }

    /// Emit PNG bytes with a caller-selected raster pixel budget.
    #[cfg(feature = "raster")]
    pub fn to_png_with_limits(
        &self,
        options: &raster::RasterOptions,
        limits: &raster::RasterLimits,
    ) -> Result<Vec<u8>> {
        let options = raster::RasterOptions {
            format: raster::ImageFormat::Png,
            ..options.clone()
        };
        self.to_image_with_limits(&options, limits)
    }

    /// Emit PNG bytes and report missing glyphs and unsupported colors.
    #[cfg(feature = "raster")]
    pub fn to_png_with_diagnostics(
        &self,
        options: &raster::RasterOptions,
    ) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
        let options = raster::RasterOptions {
            format: raster::ImageFormat::Png,
            ..options.clone()
        };
        self.to_image_with_diagnostics(&options)
    }

    /// Emit PNG bytes with diagnostics and a caller-selected raster pixel budget.
    #[cfg(feature = "raster")]
    pub fn to_png_with_limits_and_diagnostics(
        &self,
        options: &raster::RasterOptions,
        limits: &raster::RasterLimits,
    ) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
        let options = raster::RasterOptions {
            format: raster::ImageFormat::Png,
            ..options.clone()
        };
        self.to_image_with_diagnostics_and_limits(&options, limits)
    }

    /// Emit JPEG bytes using the supplied raster settings.
    #[cfg(feature = "raster")]
    pub fn to_jpeg(&self, options: &raster::RasterOptions) -> Result<Vec<u8>> {
        let options = raster::RasterOptions {
            format: raster::ImageFormat::Jpeg,
            ..options.clone()
        };
        self.to_image(&options)
    }

    /// Emit JPEG bytes with a caller-selected raster pixel budget.
    #[cfg(feature = "raster")]
    pub fn to_jpeg_with_limits(
        &self,
        options: &raster::RasterOptions,
        limits: &raster::RasterLimits,
    ) -> Result<Vec<u8>> {
        let options = raster::RasterOptions {
            format: raster::ImageFormat::Jpeg,
            ..options.clone()
        };
        self.to_image_with_limits(&options, limits)
    }

    /// Emit JPEG bytes and report missing glyphs and unsupported colors.
    #[cfg(feature = "raster")]
    pub fn to_jpeg_with_diagnostics(
        &self,
        options: &raster::RasterOptions,
    ) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
        let options = raster::RasterOptions {
            format: raster::ImageFormat::Jpeg,
            ..options.clone()
        };
        self.to_image_with_diagnostics(&options)
    }

    /// Emit JPEG bytes with diagnostics and a caller-selected raster pixel budget.
    #[cfg(feature = "raster")]
    pub fn to_jpeg_with_limits_and_diagnostics(
        &self,
        options: &raster::RasterOptions,
        limits: &raster::RasterLimits,
    ) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
        let options = raster::RasterOptions {
            format: raster::ImageFormat::Jpeg,
            ..options.clone()
        };
        self.to_image_with_diagnostics_and_limits(&options, limits)
    }
}

/// Render a math expression to an SVG string.
pub fn render_to_svg(expr: &MathExpr, options: &RenderOptions) -> Result<String> {
    options.validate()?;
    crate::ast::validate_ast_depth(expr)?;
    // The arena layout looks at nodes, not at what carries their attributes.
    if crate::ast::has_attributes(expr) {
        return render_to_svg_compact(&CompactExpr::from_math_expr(expr)?, options);
    }
    if crate::error::request_control_active() {
        return render_to_svg_with_limits(expr, options, &SvgLimits::default());
    }
    charge_heap_render_work(expr)?;
    let style = if options.is_display(expr) {
        style::MathStyle::Display
    } else {
        style::MathStyle::Text
    };
    let root = layout::layout_expr(expr, style, options);
    let em = options.font_size_px;
    let (view_x_px, width_px) = emit::svg_x_bounds_px(&root, em);
    let height_px = (root.height + root.depth) * em;
    let depth_px = root.depth * em;
    let pad = 0.08 * em;
    emit::validate_svg_geometry(
        view_x_px - pad,
        width_px + 2.0 * pad,
        height_px + 2.0 * pad,
        root.height * em + pad,
        depth_px + pad,
    )?;
    Ok(emit::emit_svg(&root, options))
}

/// Render a standalone SVG with metadata and compositing options.
pub fn render_to_svg_with_options(expr: &MathExpr, options: &SvgOptions) -> Result<String> {
    let compact = CompactExpr::from_math_expr(expr)?;
    render_to_svg_compact_with_options(&compact, options)
}

/// Render a compact expression to SVG with metadata and compositing options.
pub fn render_to_svg_compact_with_options(
    expr: &CompactExpr,
    options: &SvgOptions,
) -> Result<String> {
    if crate::error::request_control_active() {
        return render_to_svg_compact_with_options_and_limits(expr, options, &SvgLimits::default());
    }
    let metadata = options.metadata_markup()?;
    let output = match options.mode {
        SvgMode::Standalone => render_compact_svg(
            expr,
            &options.render,
            None,
            |arena, root, render_options| {
                emit_standalone_svg_with_metadata(
                    arena,
                    root,
                    render_options,
                    options.id_prefix(),
                    &metadata,
                )
            },
        )?,
        SvgMode::Text => render_compact_svg(
            expr,
            &options.render,
            None,
            |arena, root, render_options| {
                emit::emit_svg_arena_with_metadata(arena, root, render_options, &metadata)
            },
        )?,
    };
    Ok(output)
}

/// Render a heap expression with metadata, an output-byte budget, and
/// cancellation.
pub fn render_to_svg_with_options_and_limits(
    expr: &MathExpr,
    options: &SvgOptions,
    limits: &SvgLimits,
) -> Result<String> {
    reject_if_cancelled(limits)?;
    let compact = CompactExpr::from_math_expr(expr)?;
    render_to_svg_compact_with_options_and_limits(&compact, options, limits)
}

/// Render a compact SVG with profile options and fallback diagnostics.
pub(crate) fn render_to_svg_compact_with_options_and_diagnostics(
    expr: &CompactExpr,
    options: &SvgOptions,
) -> Result<(String, Vec<Diagnostic>)> {
    if crate::error::request_control_active() {
        return render_to_svg_compact_with_options_and_limits_and_diagnostics(
            expr,
            options,
            &SvgLimits::default(),
        );
    }
    let metadata = options.metadata_markup()?;
    let result = match options.mode {
        SvgMode::Standalone => render_compact_svg_with_diagnostics(
            expr,
            &options.render,
            None,
            |arena, root, render_options| {
                emit_standalone_svg_with_metadata(
                    arena,
                    root,
                    render_options,
                    options.id_prefix(),
                    &metadata,
                )
            },
        )?,
        SvgMode::Text => render_compact_svg_with_diagnostics(
            expr,
            &options.render,
            None,
            |arena, root, render_options| {
                emit::emit_svg_arena_with_metadata(arena, root, render_options, &metadata)
            },
        )?,
    };
    Ok(result)
}

/// Render SVG with metadata and a byte/cancellation budget.
pub fn render_to_svg_compact_with_options_and_limits(
    expr: &CompactExpr,
    options: &SvgOptions,
    limits: &SvgLimits,
) -> Result<String> {
    let (metadata, limits) = options.limits_for_metadata(limits)?;
    let output = match options.mode {
        SvgMode::Standalone => {
            render_to_svg_standalone_compact_with_prefix_and_limits_and_metadata(
                expr,
                &options.render,
                &limits,
                options.id_prefix(),
                Some(&metadata),
            )?
        },
        SvgMode::Text => render_to_svg_compact_with_metadata_and_limits(
            expr,
            &options.render,
            &metadata,
            &limits,
        )?,
    };
    Ok(output)
}

/// Render SVG with metadata, a byte/cancellation budget, and fallback
/// diagnostics.
pub(crate) fn render_to_svg_compact_with_options_and_limits_and_diagnostics(
    expr: &CompactExpr,
    options: &SvgOptions,
    limits: &SvgLimits,
) -> Result<(String, Vec<Diagnostic>)> {
    let (metadata, limits) = options.limits_for_metadata(limits)?;
    let result = match options.mode {
        SvgMode::Standalone => {
            render_to_svg_standalone_compact_with_prefix_and_limits_and_diagnostics_and_metadata(
                expr,
                &options.render,
                &limits,
                options.id_prefix(),
                Some(&metadata),
            )?
        },
        SvgMode::Text => render_to_svg_compact_with_limits_and_diagnostics(
            expr,
            &options.render,
            &limits,
            Some(&metadata),
        )?,
    };
    Ok(result)
}

/// Render a text SVG with metadata and compositing options.
pub fn render_to_svg_text_with_options(expr: &MathExpr, options: &SvgOptions) -> Result<String> {
    let compact = CompactExpr::from_math_expr(expr)?;
    let options = options.clone().with_mode(SvgMode::Text);
    render_to_svg_compact_with_options(&compact, &options)
}

/// Render a compact text SVG with metadata and compositing options.
pub fn render_to_svg_text_compact_with_options(
    expr: &CompactExpr,
    options: &SvgOptions,
) -> Result<String> {
    let options = options.clone().with_mode(SvgMode::Text);
    render_to_svg_compact_with_options(expr, &options)
}

/// Render a heap expression to text SVG with output and cancellation limits.
pub fn render_to_svg_with_limits(
    expr: &MathExpr,
    options: &RenderOptions,
    limits: &SvgLimits,
) -> Result<String> {
    options.validate()?;
    reject_if_cancelled(limits)?;
    crate::ast::validate_ast_depth(expr)?;
    if crate::ast::has_attributes(expr) {
        return render_to_svg_compact_with_limits(
            &CompactExpr::from_math_expr(expr)?,
            options,
            limits,
        );
    }
    charge_heap_render_work(expr)?;
    let style = if options.is_display(expr) {
        style::MathStyle::Display
    } else {
        style::MathStyle::Text
    };
    let root = layout::layout_expr(expr, style, options);
    let em = options.font_size_px;
    let (view_x_px, width_px) = emit::svg_x_bounds_px(&root, em);
    let height_px = (root.height + root.depth) * em;
    let depth_px = root.depth * em;
    let pad = 0.08 * em;
    emit::validate_svg_geometry(
        view_x_px - pad,
        width_px + 2.0 * pad,
        height_px + 2.0 * pad,
        root.height * em + pad,
        depth_px + pad,
    )?;
    emit::emit_svg_with_limits(&root, options, limits)
}

/// Render a math expression to an SVG string and report glyph fallbacks.
///
/// The SVG output is identical to [`render_to_svg`]. The diagnostics identify
/// characters that have no embedded glyph, text-face glyph, or vector recipe.
/// Such characters remain visible through a client-font `<text>` fallback in
/// SVG. Raster output represents the same characters with a missing-glyph box.
pub fn render_to_svg_with_diagnostics(
    expr: &MathExpr,
    options: &RenderOptions,
) -> Result<(String, Vec<Diagnostic>)> {
    options.validate()?;
    crate::ast::validate_ast_depth(expr)?;
    if crate::ast::has_attributes(expr) {
        return render_to_svg_compact_with_diagnostics(
            &CompactExpr::from_math_expr(expr)?,
            options,
        );
    }
    if crate::error::request_control_active() {
        let output = render_to_svg_with_limits(expr, options, &SvgLimits::default())?;
        charge_heap_render_work(expr)?;
        let style = if options.is_display(expr) {
            style::MathStyle::Display
        } else {
            style::MathStyle::Text
        };
        let root = layout::layout_expr(expr, style, options);
        return Ok((output, svg_diagnostics(&root, &options.fg_color)));
    }
    charge_heap_render_work(expr)?;
    let style = if options.is_display(expr) {
        style::MathStyle::Display
    } else {
        style::MathStyle::Text
    };
    let root = layout::layout_expr(expr, style, options);
    validate_svg_layout(&root, options)?;
    let diagnostics = svg_diagnostics(&root, &options.fg_color);
    Ok((emit::emit_svg(&root, options), diagnostics))
}

/// Render a compact math expression to an SVG string.
///
/// Uses the arena-based layout engine, reusing a per-thread pooled
/// [`arena::LayoutArena`] across calls so the default path captures the
/// allocation-reuse benefit (rather than allocating a fresh cold arena each
/// call). Output is identical to the heap path, guarded by
/// `render_to_svg_compact_arena_matches_heap`. Callers that want full control
/// over arena lifetime (e.g. cross-thread batching) can manage their own arena
/// via [`render_to_svg_compact_arena`].
pub fn render_to_svg_compact(expr: &CompactExpr, options: &RenderOptions) -> Result<String> {
    if crate::error::request_control_active() {
        return render_to_svg_compact_with_limits(expr, options, &SvgLimits::default());
    }
    render_compact_svg(expr, options, None, emit::emit_svg_arena)
}

/// Render a compact expression to text SVG with output and cancellation limits.
pub fn render_to_svg_compact_with_limits(
    expr: &CompactExpr,
    options: &RenderOptions,
    limits: &SvgLimits,
) -> Result<String> {
    render_compact_svg_with_limits(expr, options, limits, |arena, root, options, limits| {
        emit::emit_svg_arena_with_limits(arena, root, options, limits)
    })
}

fn render_compact_svg_with_limits<T>(
    expr: &CompactExpr,
    options: &RenderOptions,
    limits: &SvgLimits,
    emit: impl FnOnce(&arena::LayoutArena, arena::LayoutBoxId, &RenderOptions, &SvgLimits) -> Result<T>,
) -> Result<T> {
    options.validate()?;
    reject_if_cancelled(limits)?;
    crate::ast::validate_compact_for_write(&expr.arena, expr.roots, crate::ast::MAX_AST_DEPTH)?;
    charge_compact_render_work(expr)?;
    let style = if options
        .display_mode
        .unwrap_or(expr.display == DisplayStyle::Block)
    {
        style::MathStyle::Display
    } else {
        style::MathStyle::Text
    };
    with_pooled_arena(|arena| {
        arena.clear();
        let root = layout::LayoutBuilder::new(style, options).layout(arena, expr);
        let root_box = arena.get(root);
        let em = options.font_size_px;
        let (view_x_px, width_px) = emit::svg_x_bounds_px_arena(arena, root, em);
        let height_px = (root_box.height + root_box.depth) * em;
        let depth_px = root_box.depth * em;
        let pad = 0.08 * em;
        emit::validate_svg_geometry(
            view_x_px - pad,
            width_px + 2.0 * pad,
            height_px + 2.0 * pad,
            root_box.height * em + pad,
            depth_px + pad,
        )?;
        emit(arena, root, options, limits)
    })
}

/// Render a compact text SVG with profile metadata and output limits.
fn render_to_svg_compact_with_metadata_and_limits(
    expr: &CompactExpr,
    options: &RenderOptions,
    metadata: &SvgMetadata,
    limits: &SvgLimits,
) -> Result<String> {
    render_compact_svg_with_limits(expr, options, limits, |arena, root, options, limits| {
        emit::emit_svg_arena_with_metadata_and_limits(arena, root, options, metadata, limits)
    })
}

/// Render a compact text SVG with one bounded layout/emission pass and report
/// glyph fallbacks from that same layout. Keeping diagnostics on the bounded
/// path is important for callers that use both an output cap and diagnostics:
/// a second unbounded render would defeat the cap and duplicate layout work.
fn render_to_svg_compact_with_limits_and_diagnostics(
    expr: &CompactExpr,
    options: &RenderOptions,
    limits: &SvgLimits,
    metadata: Option<&SvgMetadata>,
) -> Result<(String, Vec<Diagnostic>)> {
    render_compact_svg_with_limits(expr, options, limits, |arena, root, options, limits| {
        let output = match metadata {
            None => emit::emit_svg_arena_with_limits(arena, root, options, limits)?,
            Some(metadata) => emit::emit_svg_arena_with_metadata_and_limits(
                arena, root, options, metadata, limits,
            )?,
        };
        let diagnostics = svg_diagnostics_arena(arena, root, &options.fg_color);
        Ok((output, diagnostics))
    })
}

/// Render a compact math expression to SVG and report glyph fallbacks.
///
/// The SVG output is identical to [`render_to_svg_compact`].
pub fn render_to_svg_compact_with_diagnostics(
    expr: &CompactExpr,
    options: &RenderOptions,
) -> Result<(String, Vec<Diagnostic>)> {
    if crate::error::request_control_active() {
        return render_to_svg_compact_with_limits_and_diagnostics(
            expr,
            options,
            &SvgLimits::default(),
            None,
        );
    }
    render_compact_svg_with_diagnostics(expr, options, None, emit::emit_svg_arena)
}

/// Render a compact expression to SVG using arena-based layout (zero heap alloc in layout pass).
pub fn render_to_svg_compact_arena(
    expr: &CompactExpr,
    options: &RenderOptions,
    layout_arena: &mut arena::LayoutArena,
) -> Result<String> {
    render_compact_svg(expr, options, Some(layout_arena), emit::emit_svg_arena)
}

fn render_compact_svg(
    expr: &CompactExpr,
    options: &RenderOptions,
    arena: Option<&mut arena::LayoutArena>,
    emit: impl FnOnce(&arena::LayoutArena, arena::LayoutBoxId, &RenderOptions) -> String,
) -> Result<String> {
    let (output, _) =
        render_compact_svg_with(expr, options, arena, emit, |_arena, _root| Vec::new())?;
    Ok(output)
}

fn render_compact_svg_with_diagnostics(
    expr: &CompactExpr,
    options: &RenderOptions,
    arena: Option<&mut arena::LayoutArena>,
    emit: impl FnOnce(&arena::LayoutArena, arena::LayoutBoxId, &RenderOptions) -> String,
) -> Result<(String, Vec<Diagnostic>)> {
    render_compact_svg_with(expr, options, arena, emit, |arena, root| {
        svg_diagnostics_arena(arena, root, &options.fg_color)
    })
}

fn render_compact_svg_with<T>(
    expr: &CompactExpr,
    options: &RenderOptions,
    arena: Option<&mut arena::LayoutArena>,
    emit: impl FnOnce(&arena::LayoutArena, arena::LayoutBoxId, &RenderOptions) -> T,
    diagnostics: impl FnOnce(&arena::LayoutArena, arena::LayoutBoxId) -> Vec<Diagnostic>,
) -> Result<(T, Vec<Diagnostic>)> {
    options.validate()?;
    // Rendering follows auxiliary compact references (strings, column spans,
    // boundary metadata) in addition to the reachable node graph. Validate
    // the complete caller-owned arena before the layout traversal so malformed
    // public inputs return an error instead of panicking in an accessor.
    crate::ast::validate_compact_for_write(&expr.arena, expr.roots, crate::ast::MAX_AST_DEPTH)?;
    charge_compact_render_work(expr)?;
    let style = if options
        .display_mode
        .unwrap_or(expr.display == crate::ast::DisplayStyle::Block)
    {
        style::MathStyle::Display
    } else {
        style::MathStyle::Text
    };
    let render = |arena: &mut arena::LayoutArena| {
        arena.clear();
        let root = layout::LayoutBuilder::new(style, options).layout(arena, expr);
        let root_box = arena.get(root);
        validate_svg_layout_arena(arena, root, root_box, options)?;
        let diagnostics = diagnostics(arena, root);
        let output = emit(arena, root, options);
        Ok((output, diagnostics))
    };
    match arena {
        Some(arena) => render(arena),
        None => with_pooled_arena(render),
    }
}

/// Render a math expression to a standalone SVG with embedded font glyph paths.
///
/// Unlike `render_to_svg`, the output does not require client-side fonts —
/// glyph outlines from Latin Modern Math are embedded as `<path>` elements.
#[cfg(feature = "render")]
pub fn render_to_svg_standalone(expr: &MathExpr, options: &RenderOptions) -> Result<String> {
    render_to_svg_standalone_with_prefix(expr, options, None)
}

fn render_to_svg_standalone_with_prefix(
    expr: &MathExpr,
    options: &RenderOptions,
    id_prefix: Option<&str>,
) -> Result<String> {
    options.validate()?;
    crate::ast::validate_ast_depth(expr)?;
    if crate::ast::has_attributes(expr) {
        return render_to_svg_standalone_compact_with_prefix(
            &CompactExpr::from_math_expr(expr)?,
            options,
            id_prefix,
        );
    }
    if crate::error::request_control_active() {
        return render_to_svg_standalone_with_prefix_and_limits(
            expr,
            options,
            &SvgLimits::default(),
            id_prefix,
        );
    }
    charge_heap_render_work(expr)?;
    let style = if options.is_display(expr) {
        style::MathStyle::Display
    } else {
        style::MathStyle::Text
    };
    let root = layout::layout_expr(expr, style, options);
    let em = options.font_size_px;
    let (view_x_px, width_px) = emit::svg_x_bounds_px(&root, em);
    let height_px = (root.height + root.depth) * em;
    let depth_px = root.depth * em;
    let pad = 0.08 * em;
    emit::validate_svg_geometry(
        view_x_px - pad,
        width_px + 2.0 * pad,
        height_px + 2.0 * pad,
        root.height * em + pad,
        depth_px + pad,
    )?;
    let chars = subset::collect_chars(&root);
    let mut glyphs = subset::build_glyph_set(&chars);
    let variant_ids = subset::collect_variants(&root);
    subset::add_variants(&mut glyphs, &variant_ids);
    match id_prefix {
        None => Ok(svg_writer::emit_svg_with_fonts(&root, options, &glyphs)),
        Some(prefix) => Ok(svg_writer::emit_svg_with_fonts_prefixed(
            &root, options, &glyphs, prefix,
        )),
    }
}

/// Render a heap expression to embedded-outline SVG with output and
/// cancellation limits.
#[cfg(feature = "render")]
pub fn render_to_svg_standalone_with_limits(
    expr: &MathExpr,
    options: &RenderOptions,
    limits: &SvgLimits,
) -> Result<String> {
    render_to_svg_standalone_with_prefix_and_limits(expr, options, limits, None)
}

fn render_to_svg_standalone_with_prefix_and_limits(
    expr: &MathExpr,
    options: &RenderOptions,
    limits: &SvgLimits,
    id_prefix: Option<&str>,
) -> Result<String> {
    options.validate()?;
    reject_if_cancelled(limits)?;
    crate::ast::validate_ast_depth(expr)?;
    if crate::ast::has_attributes(expr) {
        return render_to_svg_standalone_compact_with_prefix_and_limits(
            &CompactExpr::from_math_expr(expr)?,
            options,
            limits,
            id_prefix,
        );
    }
    charge_heap_render_work(expr)?;
    let style = if options.is_display(expr) {
        style::MathStyle::Display
    } else {
        style::MathStyle::Text
    };
    let root = layout::layout_expr(expr, style, options);
    let em = options.font_size_px;
    let (view_x_px, width_px) = emit::svg_x_bounds_px(&root, em);
    let height_px = (root.height + root.depth) * em;
    let depth_px = root.depth * em;
    let pad = 0.08 * em;
    emit::validate_svg_geometry(
        view_x_px - pad,
        width_px + 2.0 * pad,
        height_px + 2.0 * pad,
        root.height * em + pad,
        depth_px + pad,
    )?;
    reject_if_cancelled(limits)?;
    crate::error::request_checkpoint(0)?;
    let chars = subset::collect_chars(&root);
    crate::error::request_checkpoint(chars.len().max(1))?;
    let mut glyphs = subset::build_glyph_set(&chars);
    let variants = subset::collect_variants(&root);
    crate::error::request_checkpoint(variants.len().max(1))?;
    subset::add_variants(&mut glyphs, &variants);
    match id_prefix {
        None => Ok(svg_writer::emit_svg_with_fonts_limits(
            &root, options, &glyphs, limits,
        )?),
        Some(prefix) => Ok(svg_writer::emit_svg_with_fonts_limits_prefixed(
            &root, options, &glyphs, limits, prefix,
        )?),
    }
}

/// Render a math expression to a standalone SVG and report glyph fallbacks.
///
/// The SVG output is identical to [`render_to_svg_standalone`]. Characters
/// without embedded coverage remain `<text>` elements so a viewer may supply a
/// suitable client font. The diagnostic makes that dependency explicit.
#[cfg(feature = "render")]
pub fn render_to_svg_standalone_with_diagnostics(
    expr: &MathExpr,
    options: &RenderOptions,
) -> Result<(String, Vec<Diagnostic>)> {
    options.validate()?;
    crate::ast::validate_ast_depth(expr)?;
    if crate::ast::has_attributes(expr) {
        return render_to_svg_standalone_compact_with_diagnostics(
            &CompactExpr::from_math_expr(expr)?,
            options,
        );
    }
    if crate::error::request_control_active() {
        let output = render_to_svg_standalone_with_limits(expr, options, &SvgLimits::default())?;
        charge_heap_render_work(expr)?;
        let style = if options.is_display(expr) {
            style::MathStyle::Display
        } else {
            style::MathStyle::Text
        };
        let root = layout::layout_expr(expr, style, options);
        validate_svg_layout(&root, options)?;
        return Ok((output, svg_diagnostics(&root, &options.fg_color)));
    }
    charge_heap_render_work(expr)?;
    let style = if options.is_display(expr) {
        style::MathStyle::Display
    } else {
        style::MathStyle::Text
    };
    let root = layout::layout_expr(expr, style, options);
    validate_svg_layout(&root, options)?;
    let diagnostics = svg_diagnostics(&root, &options.fg_color);
    let chars = subset::collect_chars(&root);
    let mut glyphs = subset::build_glyph_set(&chars);
    let variant_ids = subset::collect_variants(&root);
    subset::add_variants(&mut glyphs, &variant_ids);
    let output = svg_writer::emit_svg_with_fonts(&root, options, &glyphs);
    Ok((output, diagnostics))
}

/// Render a compact expression to a standalone SVG with embedded font glyph paths.
///
/// Uses the arena-based layout engine (faster than the heap path, identical
/// output), reusing a per-thread pooled [`arena::LayoutArena`] across calls.
/// Callers that want explicit arena control can use
/// [`render_to_svg_standalone_compact_arena`].
#[cfg(feature = "render")]
pub fn render_to_svg_standalone_compact(
    expr: &CompactExpr,
    options: &RenderOptions,
) -> Result<String> {
    if crate::error::request_control_active() {
        return render_to_svg_standalone_compact_with_limits(expr, options, &SvgLimits::default());
    }
    render_compact_svg(expr, options, None, emit_standalone_svg)
}

pub(crate) fn render_to_svg_standalone_compact_with_prefix(
    expr: &CompactExpr,
    options: &RenderOptions,
    id_prefix: Option<&str>,
) -> Result<String> {
    if crate::error::request_control_active() {
        return render_to_svg_standalone_compact_with_prefix_and_limits(
            expr,
            options,
            &SvgLimits::default(),
            id_prefix,
        );
    }
    render_compact_svg(expr, options, None, |arena, root, options| {
        emit_standalone_svg_prefixed(arena, root, options, id_prefix)
    })
}

/// Render a compact expression to embedded-outline SVG with output and
/// cancellation limits.
#[cfg(feature = "render")]
pub fn render_to_svg_standalone_compact_with_limits(
    expr: &CompactExpr,
    options: &RenderOptions,
    limits: &SvgLimits,
) -> Result<String> {
    render_to_svg_standalone_compact_with_prefix_and_limits(expr, options, limits, None)
}

pub(crate) fn render_to_svg_standalone_compact_with_prefix_and_limits(
    expr: &CompactExpr,
    options: &RenderOptions,
    limits: &SvgLimits,
    id_prefix: Option<&str>,
) -> Result<String> {
    render_to_svg_standalone_compact_with_prefix_and_limits_and_metadata(
        expr, options, limits, id_prefix, None,
    )
}

fn render_to_svg_standalone_compact_with_prefix_and_limits_and_metadata(
    expr: &CompactExpr,
    options: &RenderOptions,
    limits: &SvgLimits,
    id_prefix: Option<&str>,
    metadata: Option<&SvgMetadata>,
) -> Result<String> {
    render_standalone_compact_svg_with_limits(
        expr,
        options,
        limits,
        |arena, root, options, limits| {
            emit_standalone_compact_with_limits(arena, root, options, limits, id_prefix, metadata)
        },
    )
}

fn render_standalone_compact_svg_with_limits<T>(
    expr: &CompactExpr,
    options: &RenderOptions,
    limits: &SvgLimits,
    emit: impl FnOnce(&arena::LayoutArena, arena::LayoutBoxId, &RenderOptions, &SvgLimits) -> Result<T>,
) -> Result<T> {
    options.validate()?;
    reject_if_cancelled(limits)?;
    crate::ast::validate_compact_for_write(&expr.arena, expr.roots, crate::ast::MAX_AST_DEPTH)?;
    charge_compact_render_work(expr)?;
    let style = if options
        .display_mode
        .unwrap_or(expr.display == DisplayStyle::Block)
    {
        style::MathStyle::Display
    } else {
        style::MathStyle::Text
    };
    with_pooled_arena(|arena| {
        arena.clear();
        let root = layout::LayoutBuilder::new(style, options).layout(arena, expr);
        let root_box = arena.get(root);
        let em = options.font_size_px;
        let (view_x_px, width_px) = emit::svg_x_bounds_px_arena(arena, root, em);
        let height_px = (root_box.height + root_box.depth) * em;
        let depth_px = root_box.depth * em;
        let pad = 0.08 * em;
        emit::validate_svg_geometry(
            view_x_px - pad,
            width_px + 2.0 * pad,
            height_px + 2.0 * pad,
            root_box.height * em + pad,
            depth_px + pad,
        )?;
        emit(arena, root, options, limits)
    })
}

fn emit_standalone_compact_with_limits(
    arena: &arena::LayoutArena,
    root: arena::LayoutBoxId,
    options: &RenderOptions,
    limits: &SvgLimits,
    id_prefix: Option<&str>,
    metadata: Option<&SvgMetadata>,
) -> Result<String> {
    reject_if_cancelled(limits)?;
    crate::error::request_checkpoint(0)?;
    let chars = subset::collect_chars_arena(arena, root);
    crate::error::request_checkpoint(chars.len().max(1))?;
    let mut glyphs = subset::build_glyph_set(&chars);
    let variants = subset::collect_variants_arena(arena, root);
    crate::error::request_checkpoint(variants.len().max(1))?;
    subset::add_variants(&mut glyphs, &variants);
    match id_prefix {
        None => match metadata {
            None => {
                svg_writer::emit_svg_with_fonts_arena_limits(arena, root, options, &glyphs, limits)
            },
            Some(metadata) => svg_writer::emit_svg_with_fonts_arena_metadata_limits(
                arena, root, options, &glyphs, metadata, limits,
            ),
        },
        Some(prefix) => match metadata {
            None => svg_writer::emit_svg_with_fonts_arena_limits_prefixed(
                arena, root, options, &glyphs, limits, prefix,
            ),
            Some(metadata) => svg_writer::emit_svg_with_fonts_arena_metadata_limits_prefixed(
                arena, root, options, &glyphs, metadata, limits, prefix,
            ),
        },
    }
}

fn render_to_svg_standalone_compact_with_prefix_and_limits_and_diagnostics_and_metadata(
    expr: &CompactExpr,
    options: &RenderOptions,
    limits: &SvgLimits,
    id_prefix: Option<&str>,
    metadata: Option<&SvgMetadata>,
) -> Result<(String, Vec<Diagnostic>)> {
    render_standalone_compact_svg_with_limits(
        expr,
        options,
        limits,
        |arena, root, options, limits| {
            let output = emit_standalone_compact_with_limits(
                arena, root, options, limits, id_prefix, metadata,
            )?;
            let diagnostics = svg_diagnostics_arena(arena, root, &options.fg_color);
            Ok((output, diagnostics))
        },
    )
}

/// Render a compact expression to a standalone SVG and report glyph fallbacks.
///
/// The SVG output is identical to [`render_to_svg_standalone_compact`].
#[cfg(feature = "render")]
pub fn render_to_svg_standalone_compact_with_diagnostics(
    expr: &CompactExpr,
    options: &RenderOptions,
) -> Result<(String, Vec<Diagnostic>)> {
    if crate::error::request_control_active() {
        return render_to_svg_standalone_compact_with_prefix_and_limits_and_diagnostics_and_metadata(
            expr,
            options,
            &SvgLimits::default(),
            None,
            None,
        );
    }
    render_compact_svg_with_diagnostics(expr, options, None, emit_standalone_svg)
}

/// Render a compact expression to standalone SVG using arena-based layout.
#[cfg(feature = "render")]
pub fn render_to_svg_standalone_compact_arena(
    expr: &CompactExpr,
    options: &RenderOptions,
    layout_arena: &mut arena::LayoutArena,
) -> Result<String> {
    render_compact_svg(expr, options, Some(layout_arena), emit_standalone_svg)
}

#[cfg(feature = "render")]
fn emit_standalone_svg(
    layout_arena: &arena::LayoutArena,
    root: arena::LayoutBoxId,
    options: &RenderOptions,
) -> String {
    let chars = subset::collect_chars_arena(layout_arena, root);
    let mut glyphs = subset::build_glyph_set(&chars);
    let variant_ids = subset::collect_variants_arena(layout_arena, root);
    subset::add_variants(&mut glyphs, &variant_ids);
    svg_writer::emit_svg_with_fonts_arena(layout_arena, root, options, &glyphs)
}

fn emit_standalone_svg_prefixed(
    layout_arena: &arena::LayoutArena,
    root: arena::LayoutBoxId,
    options: &RenderOptions,
    id_prefix: Option<&str>,
) -> String {
    let chars = subset::collect_chars_arena(layout_arena, root);
    let mut glyphs = subset::build_glyph_set(&chars);
    let variant_ids = subset::collect_variants_arena(layout_arena, root);
    subset::add_variants(&mut glyphs, &variant_ids);
    match id_prefix {
        None => svg_writer::emit_svg_with_fonts_arena(layout_arena, root, options, &glyphs),
        Some(prefix) => svg_writer::emit_svg_with_fonts_arena_prefixed(
            layout_arena,
            root,
            options,
            &glyphs,
            prefix,
        ),
    }
}

fn emit_standalone_svg_with_metadata(
    layout_arena: &arena::LayoutArena,
    root: arena::LayoutBoxId,
    options: &RenderOptions,
    id_prefix: Option<&str>,
    metadata: &SvgMetadata,
) -> String {
    let chars = subset::collect_chars_arena(layout_arena, root);
    let mut glyphs = subset::build_glyph_set(&chars);
    let variants = subset::collect_variants_arena(layout_arena, root);
    subset::add_variants(&mut glyphs, &variants);
    match id_prefix {
        None => svg_writer::emit_svg_with_fonts_arena_metadata(
            layout_arena,
            root,
            options,
            &glyphs,
            metadata,
        ),
        Some(prefix) => svg_writer::emit_svg_with_fonts_arena_metadata_prefixed(
            layout_arena,
            root,
            options,
            &glyphs,
            metadata,
            prefix,
        ),
    }
}

fn emit_prepared_standalone(
    arena: &arena::LayoutArena,
    root: arena::LayoutBoxId,
    options: &RenderOptions,
    id_prefix: Option<&str>,
    metadata: Option<&SvgMetadata>,
) -> String {
    let chars = subset::collect_chars_arena(arena, root);
    let mut glyphs = subset::build_glyph_set(&chars);
    let variants = subset::collect_variants_arena(arena, root);
    subset::add_variants(&mut glyphs, &variants);
    match id_prefix {
        None => match metadata {
            None => svg_writer::emit_svg_with_fonts_arena(arena, root, options, &glyphs),
            Some(metadata) => svg_writer::emit_svg_with_fonts_arena_metadata(
                arena, root, options, &glyphs, metadata,
            ),
        },
        Some(prefix) => match metadata {
            None => svg_writer::emit_svg_with_fonts_arena_prefixed(
                arena, root, options, &glyphs, prefix,
            ),
            Some(metadata) => svg_writer::emit_svg_with_fonts_arena_metadata_prefixed(
                arena, root, options, &glyphs, metadata, prefix,
            ),
        },
    }
}

fn emit_prepared_standalone_with_limits(
    arena: &arena::LayoutArena,
    root: arena::LayoutBoxId,
    options: &RenderOptions,
    limits: &SvgLimits,
    id_prefix: Option<&str>,
    metadata: Option<&SvgMetadata>,
) -> Result<String> {
    reject_if_cancelled(limits)?;
    crate::error::request_checkpoint(0)?;
    let chars = subset::collect_chars_arena(arena, root);
    crate::error::request_checkpoint(chars.len().max(1))?;
    let mut glyphs = subset::build_glyph_set(&chars);
    let variants = subset::collect_variants_arena(arena, root);
    crate::error::request_checkpoint(variants.len().max(1))?;
    subset::add_variants(&mut glyphs, &variants);
    match id_prefix {
        None => match metadata {
            None => {
                svg_writer::emit_svg_with_fonts_arena_limits(arena, root, options, &glyphs, limits)
            },
            Some(metadata) => svg_writer::emit_svg_with_fonts_arena_metadata_limits(
                arena, root, options, &glyphs, metadata, limits,
            ),
        },
        Some(prefix) => match metadata {
            None => svg_writer::emit_svg_with_fonts_arena_limits_prefixed(
                arena, root, options, &glyphs, limits, prefix,
            ),
            Some(metadata) => svg_writer::emit_svg_with_fonts_arena_metadata_limits_prefixed(
                arena, root, options, &glyphs, metadata, limits, prefix,
            ),
        },
    }
}

fn validate_svg_layout(root: &layout::LayoutBox, options: &RenderOptions) -> Result<()> {
    let em = options.font_size_px;
    let (view_x_px, width_px) = emit::svg_x_bounds_px(root, em);
    let height_px = (root.height + root.depth) * em;
    let depth_px = root.depth * em;
    let pad = 0.08 * em;
    emit::validate_svg_geometry(
        view_x_px - pad,
        width_px + 2.0 * pad,
        height_px + 2.0 * pad,
        root.height * em + pad,
        depth_px + pad,
    )
}

fn validate_svg_layout_arena(
    arena: &arena::LayoutArena,
    root: arena::LayoutBoxId,
    root_box: &arena::ArenaLayoutBox,
    options: &RenderOptions,
) -> Result<()> {
    let em = options.font_size_px;
    let (view_x_px, width_px) = emit::svg_x_bounds_px_arena(arena, root, em);
    let height_px = (root_box.height + root_box.depth) * em;
    let depth_px = root_box.depth * em;
    let pad = 0.08 * em;
    emit::validate_svg_geometry(
        view_x_px - pad,
        width_px + 2.0 * pad,
        height_px + 2.0 * pad,
        root_box.height * em + pad,
        depth_px + pad,
    )
}

fn missing_glyph_diagnostic(ch: char) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Warning,
        message: format!(
            "character U+{:04X} has no embedded glyph or vector fallback; SVG uses a client-font <text> fallback and raster output draws a missing-glyph box",
            ch as u32
        ),
        span: None,
    }
}

fn record_missing_glyph(
    ch: char,
    font: fonts_registry::FontId,
    italic: bool,
    seen: &mut HashSet<char>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if glyph_fallback::is_notdef(ch, font, italic) && seen.insert(ch) {
        diagnostics.push(missing_glyph_diagnostic(ch));
    }
}

fn missing_glyph_diagnostics(root: &layout::LayoutBox) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut seen = HashSet::new();
    collect_missing_glyphs(root, &mut seen, &mut diagnostics);
    diagnostics
}

fn paint_diagnostic(role: &str, value: &str) -> Option<Diagnostic> {
    paint_diagnostic_with_code(role, value).map(|(diagnostic, _)| diagnostic)
}

fn svg_diagnostics(root: &layout::LayoutBox, foreground: &str) -> Vec<Diagnostic> {
    let mut diagnostics = missing_glyph_diagnostics(root);
    let mut seen = HashSet::new();
    if let Some(diagnostic) = paint_diagnostic("foreground", foreground)
        && seen.insert(diagnostic.message.clone())
    {
        diagnostics.push(diagnostic);
    }
    collect_svg_paints(root, &mut seen, &mut diagnostics);
    diagnostics
}

fn collect_svg_paints(
    layout: &layout::LayoutBox,
    seen: &mut HashSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    use layout::BoxKind;
    match &layout.kind {
        BoxKind::Color { color, child } => {
            if let Some(diagnostic) = paint_diagnostic("expression", color)
                && seen.insert(diagnostic.message.clone())
            {
                diagnostics.push(diagnostic);
            }
            collect_svg_paints(&child.layout, seen, diagnostics);
        },
        BoxKind::Boxed {
            bg_color,
            border_color,
            child,
            ..
        } => {
            for (role, value) in [
                ("box background", bg_color.as_deref()),
                ("box border", border_color.as_deref()),
            ] {
                if let Some(value) = value
                    && let Some(diagnostic) = paint_diagnostic(role, value)
                    && seen.insert(diagnostic.message.clone())
                {
                    diagnostics.push(diagnostic);
                }
            }
            collect_svg_paints(&child.layout, seen, diagnostics);
        },
        BoxKind::HBox { children } | BoxKind::VBox { children } => {
            for child in children {
                collect_svg_paints(&child.layout, seen, diagnostics);
            }
        },
        BoxKind::Reflected { child } => collect_svg_paints(&child.layout, seen, diagnostics),
        BoxKind::Glyph { .. }
        | BoxKind::TextRun { .. }
        | BoxKind::Rule { .. }
        | BoxKind::Delimiter { .. }
        | BoxKind::Kern
        | BoxKind::SvgPath(_)
        | BoxKind::Phantom => {},
    }
}

fn collect_missing_glyphs(
    layout: &layout::LayoutBox,
    seen: &mut HashSet<char>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    use layout::BoxKind;
    match &layout.kind {
        BoxKind::Glyph {
            ch, italic, font, ..
        } => record_missing_glyph(*ch, *font, *italic, seen, diagnostics),
        BoxKind::TextRun {
            text,
            italic,
            text_style,
            ..
        } => {
            let font = fonts_registry::font_for_text_run(*text_style);
            for ch in text.chars() {
                record_missing_glyph(ch, font, *italic, seen, diagnostics);
            }
        },
        BoxKind::Delimiter {
            ch,
            target_height,
            scale,
        } => {
            if glyph_fallback::delimiter_is_notdef(*ch, *target_height, *scale) {
                record_missing_glyph(*ch, fonts_registry::FontId::Math, false, seen, diagnostics);
            }
        },
        BoxKind::HBox { children } | BoxKind::VBox { children } => {
            for child in children {
                collect_missing_glyphs(&child.layout, seen, diagnostics);
            }
        },
        BoxKind::Color { child, .. }
        | BoxKind::Boxed { child, .. }
        | BoxKind::Reflected { child } => {
            collect_missing_glyphs(&child.layout, seen, diagnostics);
        },
        BoxKind::Rule { .. } | BoxKind::Kern | BoxKind::SvgPath(_) | BoxKind::Phantom => {},
    }
}

fn missing_glyph_diagnostics_arena(
    arena: &arena::LayoutArena,
    root: arena::LayoutBoxId,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let mut seen = HashSet::new();
    collect_missing_glyphs_arena(arena, root, &mut seen, &mut diagnostics);
    diagnostics
}

fn svg_diagnostics_arena(
    arena: &arena::LayoutArena,
    root: arena::LayoutBoxId,
    foreground: &str,
) -> Vec<Diagnostic> {
    svg_diagnostic_records_arena(arena, root, foreground)
        .into_iter()
        .map(|record| Diagnostic {
            kind: record.kind,
            message: record.message,
            span: record.span,
        })
        .collect()
}

fn paint_diagnostic_with_code(role: &str, value: &str) -> Option<(Diagnostic, DiagnosticCode)> {
    let (kind, explanation, code) = match paint::classify(value) {
        paint::PaintClass::Concrete(_) | paint::PaintClass::CurrentColor => return None,
        paint::PaintClass::HostDependent => (
            DiagnosticKind::Info,
            "depends on the host CSS environment",
            DiagnosticCode::RenderHostPaint,
        ),
        paint::PaintClass::Invalid => (
            DiagnosticKind::Warning,
            "is unrecognized by Mathema; the SVG viewer receives it verbatim",
            DiagnosticCode::RenderUnrecognizedPaint,
        ),
    };
    let mut chars = value.chars();
    let mut sample: String = chars.by_ref().take(64).collect();
    if chars.next().is_some() {
        sample.push('…');
    }
    Some((
        Diagnostic {
            kind,
            message: format!("SVG {role} paint {sample:?} {explanation}"),
            span: None,
        },
        code,
    ))
}

fn svg_diagnostic_records_arena(
    arena: &arena::LayoutArena,
    root: arena::LayoutBoxId,
    foreground: &str,
) -> Vec<DiagnosticRecord> {
    let mut records = missing_glyph_diagnostics_arena(arena, root)
        .into_iter()
        .map(|diagnostic| {
            DiagnosticRecord::from_owned_write(diagnostic, DiagnosticCode::RenderMissingGlyph)
        })
        .collect::<Vec<_>>();
    let mut seen = HashSet::new();
    if let Some((diagnostic, code)) = paint_diagnostic_with_code("foreground", foreground) {
        seen.insert(diagnostic.message.clone());
        records.push(DiagnosticRecord::from_owned_write(diagnostic, code));
    }
    collect_svg_paint_records_arena(arena, root, &mut seen, &mut records);
    records
}

fn collect_svg_paint_records_arena(
    arena: &arena::LayoutArena,
    id: arena::LayoutBoxId,
    seen: &mut HashSet<String>,
    records: &mut Vec<DiagnosticRecord>,
) {
    let mut record = |role: &str, value: &str| {
        let Some((diagnostic, code)) = paint_diagnostic_with_code(role, value) else {
            return;
        };
        if !seen.insert(diagnostic.message.clone()) {
            return;
        }
        records.push(DiagnosticRecord::from_owned_write(diagnostic, code));
    };
    use arena::ArenaBoxKind;
    match &arena.get(id).kind {
        ArenaBoxKind::Color { color, child } => {
            record("expression", color);
            collect_svg_paint_records_arena(arena, *child, seen, records);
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
            collect_svg_paint_records_arena(arena, *child, seen, records);
        },
        ArenaBoxKind::HBox { children } | ArenaBoxKind::VBox { children } => {
            for child in arena.children(*children) {
                collect_svg_paint_records_arena(arena, child.id, seen, records);
            }
        },
        ArenaBoxKind::Reflected { child } => {
            collect_svg_paint_records_arena(arena, *child, seen, records)
        },
        _ => {},
    }
}

fn collect_missing_glyphs_arena(
    arena: &arena::LayoutArena,
    id: arena::LayoutBoxId,
    seen: &mut HashSet<char>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    use arena::ArenaBoxKind;
    match &arena.get(id).kind {
        ArenaBoxKind::Glyph {
            ch, italic, font, ..
        } => record_missing_glyph(*ch, *font, *italic, seen, diagnostics),
        ArenaBoxKind::TextRun {
            text,
            italic,
            text_style,
            ..
        } => {
            let font = fonts_registry::font_for_text_run(*text_style);
            for ch in text.chars() {
                record_missing_glyph(ch, font, *italic, seen, diagnostics);
            }
        },
        ArenaBoxKind::Delimiter {
            ch,
            target_height,
            scale,
        } => {
            if glyph_fallback::delimiter_is_notdef(*ch, *target_height, *scale) {
                record_missing_glyph(*ch, fonts_registry::FontId::Math, false, seen, diagnostics);
            }
        },
        ArenaBoxKind::HBox { children } | ArenaBoxKind::VBox { children } => {
            for child in arena.children(*children) {
                collect_missing_glyphs_arena(arena, child.id, seen, diagnostics);
            }
        },
        ArenaBoxKind::Color { child, .. }
        | ArenaBoxKind::Boxed { child, .. }
        | ArenaBoxKind::Reflected { child } => {
            collect_missing_glyphs_arena(arena, *child, seen, diagnostics);
        },
        ArenaBoxKind::Rule { .. }
        | ArenaBoxKind::Kern
        | ArenaBoxKind::SvgPath(_)
        | ArenaBoxKind::Phantom => {},
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;

    #[test]
    fn render_to_svg_compact_arena_matches_heap() {
        use crate::reader::Reader;
        let config = crate::error::Config::default();
        let result = crate::reader::latex::LatexReader::parse_compact(
            "x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}",
            &config,
        )
        .unwrap();
        let options = RenderOptions::default();

        let heap_svg = render_to_svg_compact(&result.expr, &options).unwrap();

        let mut layout_arena = arena::LayoutArena::new();
        let arena_svg =
            render_to_svg_compact_arena(&result.expr, &options, &mut layout_arena).unwrap();

        assert_eq!(heap_svg, arena_svg);
    }

    #[test]
    fn bounded_standalone_output_reports_work_after_layout_and_glyph_collection() {
        use crate::error::{Error, RequestControl};
        use crate::reader::Reader;

        let config = crate::error::Config::default();
        let expr = crate::reader::latex::LatexReader::parse_compact(
            r#"\frac{a+b}{\sqrt{c^2+d^2}}"#,
            &config,
        )
        .unwrap()
        .expr;
        let options = RenderOptions::default();
        let prepared = prepare_render_compact(&expr, &options).unwrap();
        let layout_work = prepared.layout_arena.work_units();
        let chars = subset::collect_chars_arena(&prepared.layout_arena, prepared.root);
        let variants = subset::collect_variants_arena(&prepared.layout_arena, prepared.root);
        let glyph_work = chars.len().max(1) + variants.len().max(1);
        let emit_budget = layout_work + glyph_work;
        let control = RequestControl::with_max_work(emit_budget);
        let result = control.scope(|| prepared.to_svg(&options));

        assert!(matches!(
            result,
            Err(Error::LimitExceeded {
                kind: crate::error::LimitKind::Work,
                limit
            }) if limit == emit_budget
        ));
        assert_eq!(control.work(), emit_budget);
    }

    #[test]
    fn release_thread_render_cache_drops_high_water_capacity() {
        use crate::reader::Reader;

        let config = crate::error::Config::default();
        let expr = crate::reader::latex::LatexReader::parse_compact("x^2 + y^2", &config)
            .unwrap()
            .expr;
        let before = render_to_svg_compact(&expr, &RenderOptions::default()).unwrap();
        let default_capacity = with_pooled_arena(|arena| Ok(arena.capacity_bytes())).unwrap();
        with_pooled_arena(|arena| {
            for _ in 0..2048 {
                arena.alloc(arena::ArenaLayoutBox::kern(1.0));
            }
            Ok(())
        })
        .unwrap();
        let grown_capacity = with_pooled_arena(|arena| Ok(arena.capacity_bytes())).unwrap();
        assert!(grown_capacity > default_capacity);
        assert!(release_thread_render_cache());
        let reset_capacity = with_pooled_arena(|arena| Ok(arena.capacity_bytes())).unwrap();
        assert!(reset_capacity < grown_capacity);
        let after = render_to_svg_compact(&expr, &RenderOptions::default()).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn release_thread_render_cache_defers_while_pool_is_borrowed() {
        let result = with_pooled_arena(|_| {
            assert!(!release_thread_render_cache());
            Ok(())
        });
        assert!(result.is_ok());
        assert!(release_thread_render_cache());
    }

    #[test]
    fn prepared_render_reuses_layout_for_both_svg_modes() {
        use crate::reader::Reader;

        let config = crate::error::Config::default();
        let result = crate::reader::latex::LatexReader::parse_compact("x^2", &config).unwrap();
        let options = RenderOptions::default();
        let prepared = prepare_render_compact(&result.expr, &options).unwrap();

        assert_eq!(
            prepared.to_svg_text(&options).unwrap(),
            render_to_svg_compact(&result.expr, &options).unwrap()
        );
        assert_eq!(
            prepared.to_svg(&options).unwrap(),
            render_to_svg_standalone_compact(&result.expr, &options).unwrap()
        );
        let geometry = prepared.geometry(&options).unwrap();
        assert!(geometry.width_px > 0.0);
        assert!(geometry.height_px > 0.0);
        assert!(geometry.baseline_px > 0.0);
        assert!(geometry.baseline_px < geometry.height_px);
    }

    #[test]
    fn prepared_render_rejects_a_different_display_mode() {
        use crate::reader::Reader;

        let config = crate::error::Config::default();
        let result = crate::reader::latex::LatexReader::parse_compact("x", &config).unwrap();
        let options = RenderOptions {
            display_mode: Some(false),
            ..RenderOptions::default()
        };
        let prepared = prepare_render_compact(&result.expr, &options).unwrap();
        let display = RenderOptions {
            display_mode: Some(true),
            ..options
        };
        assert!(prepared.to_svg_text(&display).is_err());
    }

    #[test]
    fn prepared_render_diagnostics_match_direct_rendering() {
        let expr = MathExpr::inline(vec![crate::ast::MathNode::Text(
            crate::ast::TextStyle::Normal,
            "中".into(),
        )]);
        let options = RenderOptions::default();
        let prepared = prepare_render(&expr, &options).unwrap();
        let (prepared_svg, prepared_diagnostics) =
            prepared.to_svg_with_diagnostics(&options).unwrap();
        let (direct_svg, direct_diagnostics) =
            render_to_svg_standalone_with_diagnostics(&expr, &options).unwrap();
        assert_eq!(prepared_svg, direct_svg);
        assert_eq!(prepared_diagnostics.len(), direct_diagnostics.len());
        assert!(
            prepared_diagnostics
                .iter()
                .any(|d| d.message.contains("U+4E2D"))
        );
    }

    #[test]
    fn svg_paint_diagnostics_distinguish_host_css_from_invalid_values() {
        let expr = MathExpr::inline(vec![crate::ast::MathNode::Color {
            color: "var(--equation-ink)".into(),
            content: Box::new(crate::ast::MathNode::Identifier("x".into())),
        }]);
        let options = RenderOptions::default();
        let (_, host_diagnostics) = render_to_svg_with_diagnostics(&expr, &options).unwrap();
        assert!(
            host_diagnostics
                .iter()
                .any(|diagnostic| { diagnostic.message.contains("host CSS environment") })
        );

        let invalid = MathExpr::inline(vec![crate::ast::MathNode::Color {
            color: "not-a-css-paint".into(),
            content: Box::new(crate::ast::MathNode::Identifier("x".into())),
        }]);
        let (_, invalid_diagnostics) = render_to_svg_with_diagnostics(&invalid, &options).unwrap();
        assert!(
            invalid_diagnostics
                .iter()
                .any(|diagnostic| { diagnostic.message.contains("unrecognized by Mathema") })
        );

        let prepared = prepare_render(&expr, &options).unwrap();
        let (_, prepared_diagnostics) = prepared.to_svg_text_with_diagnostics(&options).unwrap();
        let expected_messages: Vec<_> = host_diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .collect();
        let actual_messages: Vec<_> = prepared_diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message.as_str())
            .collect();
        assert_eq!(actual_messages, expected_messages);
    }

    #[test]
    fn prepared_structured_paint_records_match_legacy_collection() {
        let expr = MathExpr::inline(vec![crate::ast::MathNode::Color {
            color: "var(--ink)".into(),
            content: Box::new(crate::ast::MathNode::Text(
                crate::ast::TextStyle::Normal,
                "中".into(),
            )),
        }]);
        let options = RenderOptions::default();
        let prepared = prepare_render(&expr, &options).unwrap();
        let records = prepared.svg_diagnostic_records(&options).unwrap();
        assert!(
            records
                .iter()
                .any(|record| { record.code == DiagnosticCode::RenderMissingGlyph })
        );
        assert!(
            records
                .iter()
                .any(|record| { record.code == DiagnosticCode::RenderHostPaint })
        );
        let (_, legacy) = prepared.to_svg_text_with_diagnostics(&options).unwrap();
        let legacy_view: Vec<_> = legacy
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic.kind,
                    diagnostic.message.as_str(),
                    diagnostic.span,
                )
            })
            .collect();
        let structured_view: Vec<_> = records
            .iter()
            .map(|record| (record.kind, record.message.as_str(), record.span))
            .collect();
        assert_eq!(structured_view, legacy_view);
    }

    #[cfg(feature = "raster")]
    #[test]
    fn prepared_raster_records_classify_invalid_paints_without_encoding() {
        let expr = MathExpr::inline(vec![crate::ast::MathNode::Color {
            color: "var(--ink)".into(),
            content: Box::new(crate::ast::MathNode::Identifier("x".into())),
        }]);
        let options = crate::render::raster::RasterOptions::default();
        let prepared = prepare_render(&expr, &options.render).unwrap();
        let records = prepared.raster_diagnostic_records(&options).unwrap();
        assert!(
            records
                .iter()
                .any(|record| { record.code == DiagnosticCode::RenderColorFallback })
        );
        let (_, legacy) = prepared.to_png_with_diagnostics(&options).unwrap();
        let legacy_view: Vec<_> = legacy
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic.kind,
                    diagnostic.message.as_str(),
                    diagnostic.span,
                )
            })
            .collect();
        let structured_view: Vec<_> = records
            .iter()
            .map(|record| (record.kind, record.message.as_str(), record.span))
            .collect();
        assert_eq!(structured_view, legacy_view);
    }

    #[test]
    fn prepared_geometry_rejects_unrepresentable_font_sizes() {
        use crate::reader::Reader;

        let config = crate::error::Config::default();
        let result = crate::reader::latex::LatexReader::parse_compact("x", &config).unwrap();
        for font_size_px in [1e-100, 1e100] {
            let options = RenderOptions {
                font_size_px,
                ..RenderOptions::default()
            };
            let prepared = prepare_render_compact(&result.expr, &options).unwrap();
            assert!(prepared.geometry(&options).is_err());
            assert!(prepared.to_svg_text(&options).is_err());
            assert!(prepared.to_svg(&options).is_err());
            assert!(render_to_svg_compact(&result.expr, &options).is_err());
        }
    }

    #[cfg(feature = "raster")]
    #[test]
    fn prepared_render_reuses_layout_for_raster_output() {
        use crate::reader::Reader;

        let config = crate::error::Config::default();
        let result = crate::reader::latex::LatexReader::parse_compact("x^2", &config).unwrap();
        let render = crate::render::raster::RasterOptions::default();
        let prepared = prepare_render_compact(&result.expr, &render.render).unwrap();

        assert_eq!(
            prepared.to_png(&render).unwrap(),
            crate::render::raster::render_to_image_compact(&result.expr, &render).unwrap()
        );

        let jpeg = crate::render::raster::RasterOptions {
            format: crate::render::raster::ImageFormat::Jpeg,
            ..render.clone()
        };
        assert_eq!(
            prepared.to_jpeg(&render).unwrap(),
            crate::render::raster::render_to_image_compact(&result.expr, &jpeg).unwrap()
        );

        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let invalid = crate::render::raster::RasterOptions {
                scale,
                ..render.clone()
            };
            assert!(prepared.to_image(&invalid).is_err());
        }
    }

    #[cfg(feature = "raster")]
    #[test]
    fn prepared_raster_diagnostics_use_the_retained_layout() {
        let expr = MathExpr::inline(vec![crate::ast::MathNode::Color {
            color: "var(--formula-ink)".into(),
            content: Box::new(crate::ast::MathNode::Text(
                crate::ast::TextStyle::Normal,
                "中".into(),
            )),
        }]);
        let options = crate::render::raster::RasterOptions::default();
        let prepared = prepare_render(&expr, &options.render).unwrap();
        let (prepared_png, prepared_diagnostics) =
            prepared.to_png_with_diagnostics(&options).unwrap();
        let (direct_png, direct_diagnostics) =
            crate::render::raster::render_to_image_with_diagnostics(&expr, &options).unwrap();
        assert_eq!(prepared_png, direct_png);
        assert_eq!(prepared_diagnostics.len(), direct_diagnostics.len());
        assert!(
            prepared_diagnostics
                .iter()
                .any(|d| d.message.contains("unsupported raster expression color"))
        );
    }

    #[test]
    fn actuarial_angle_renders_top_and_right_rules_on_both_layout_paths() {
        use crate::reader::Reader;
        let config = crate::error::Config::default();
        let result =
            crate::reader::latex::LatexReader::parse_compact(r"\angl{x}", &config).unwrap();
        let options = RenderOptions::default();
        let heap = render_to_svg_compact(&result.expr, &options).unwrap();
        let mut arena = arena::LayoutArena::new();
        let compact = render_to_svg_compact_arena(&result.expr, &options, &mut arena).unwrap();
        assert_eq!(heap, compact);
        assert!(
            heap.matches("<rect").count() >= 2,
            "missing connected top/right rules: {heap}"
        );
    }

    #[test]
    fn actuarial_subscript_geometry_matches_heap_and_arena_paths() {
        use crate::reader::Reader;
        let config = crate::error::Config::default();
        let latex =
            crate::reader::latex::LatexReader::parse_compact(r"\angl{$x_i$}", &config).unwrap();
        let mathml = crate::reader::mathml::MathmlReader::parse_compact(
            r#"<math><msub><mi>x</mi><menclose notation="actuarial"><mi>i</mi></menclose></msub></math>"#,
            &config,
        )
        .unwrap();
        for expression in [&latex.expr, &mathml.expr] {
            let options = RenderOptions::default();
            let heap = render_to_svg_compact(expression, &options).unwrap();
            let mut arena = arena::LayoutArena::new();
            let compact = render_to_svg_compact_arena(expression, &options, &mut arena).unwrap();
            assert_eq!(heap, compact);
            assert!(heap.contains("<rect"), "actuarial rules missing: {heap}");
        }
    }

    #[test]
    fn svg_entry_points_reject_invalid_font_sizes() {
        use crate::reader::Reader;

        let config = crate::error::Config::default();
        let compact = crate::reader::latex::LatexReader::parse_compact("x", &config).unwrap();
        let expr = compact.expr.to_math_expr();

        for font_size_px in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let options = RenderOptions {
                font_size_px,
                ..RenderOptions::default()
            };
            let outputs = [
                render_to_svg(&expr, &options),
                render_to_svg_compact(&compact.expr, &options),
                render_to_svg_standalone(&expr, &options),
                render_to_svg_standalone_compact(&compact.expr, &options),
            ];
            for output in outputs {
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
    }

    #[test]
    fn invalid_svg_options_preserve_the_callers_layout() {
        use crate::reader::Reader;
        let expr = crate::reader::latex::LatexReader::parse_compact("x", &Default::default())
            .unwrap()
            .expr;
        let mut arena = arena::LayoutArena::new();
        let previous = arena.alloc(arena::ArenaLayoutBox::kern(7.0));
        let options = RenderOptions {
            font_size_px: 0.0,
            ..Default::default()
        };

        assert!(render_to_svg_compact_arena(&expr, &options, &mut arena).is_err());
        assert!(render_to_svg_standalone_compact_arena(&expr, &options, &mut arena).is_err());
        assert_eq!(arena.get(previous).width, 7.0);
    }

    #[test]
    fn compact_svg_entry_points_reject_foreign_references() {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        fn malformed() -> CompactExpr {
            let mut foreign = crate::ast::arena::AstArena::new();
            let text = foreign.push_str("x");
            let mut arena = crate::ast::arena::AstArena::new();
            let root = arena.push_node(crate::ast::compact::CompactNode::Identifier(text));
            let roots = arena.push_children(&[root]).unwrap();
            CompactExpr::new(arena, roots, crate::ast::DisplayStyle::Inline)
        }

        fn malformed_array() -> CompactExpr {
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
        }

        fn assert_rejected(call: impl FnOnce() -> crate::error::Result<String>) {
            let result = catch_unwind(AssertUnwindSafe(call));
            assert!(result.is_ok(), "rendering malformed compact input panicked");
            assert!(
                result.unwrap().is_err(),
                "malformed compact input was accepted"
            );
        }

        let options = RenderOptions::default();
        for compact in [malformed(), malformed_array()] {
            assert_rejected(|| render_to_svg_compact(&compact, &options));
            assert_rejected(|| render_to_svg_standalone_compact(&compact, &options));

            let mut arena = arena::LayoutArena::new();
            assert_rejected(|| render_to_svg_compact_arena(&compact, &options, &mut arena));
            let mut arena = arena::LayoutArena::new();
            assert_rejected(|| {
                render_to_svg_standalone_compact_arena(&compact, &options, &mut arena)
            });
        }
    }

    #[test]
    fn reflected_svg_uses_horizontal_transform_and_preserves_width() {
        use crate::reader::Reader;
        let parsed = crate::reader::latex::LatexReader::parse_compact(
            r"\mathreflectbox{xy^2}",
            &Default::default(),
        )
        .unwrap();
        let svg = render_to_svg_compact(&parsed.expr, &RenderOptions::default()).unwrap();
        assert!(svg.contains("scale(-1,1)"));
        assert!(svg.contains("translate("));
        let plain =
            crate::reader::latex::LatexReader::parse_compact("xy^2", &Default::default()).unwrap();
        let plain_svg = render_to_svg_compact(&plain.expr, &RenderOptions::default()).unwrap();
        let width = |s: &str| -> String {
            s.split("width=\"")
                .nth(1)
                .and_then(|v| v.split('"').next())
                .unwrap()
                .to_owned()
        };
        assert_eq!(width(&svg), width(&plain_svg));
    }

    #[test]
    fn nested_reflections_emit_nested_transforms() {
        use crate::reader::Reader;
        let parsed = crate::reader::latex::LatexReader::parse_compact(
            r"\mathreflectbox{\reflectbox{xy}}",
            &Default::default(),
        )
        .unwrap();
        let svg = render_to_svg_compact(&parsed.expr, &RenderOptions::default()).unwrap();
        assert_eq!(svg.matches("scale(-1,1)").count(), 2);
    }
}

#[cfg(all(test, feature = "render"))]
mod font_embed_integration {
    use super::*;
    use crate::reader::Reader;

    #[test]
    fn render_to_svg_standalone_produces_embedded_svg() {
        let config = crate::error::Config::default();
        let result = crate::reader::latex::LatexReader::parse("x^2 + 1", &config).unwrap();
        let options = RenderOptions::default();
        let svg = render_to_svg_standalone(&result.expr, &options).unwrap();
        assert!(svg.contains("<defs>"), "standalone SVG should have defs");
        assert!(svg.contains("<use"), "standalone SVG should use <use>");
        assert!(svg.contains("<path"), "standalone SVG should have paths");
        assert!(
            !svg.contains("<text"),
            "standalone SVG should not have <text>"
        );
    }

    #[test]
    fn render_to_svg_standalone_compact_matches_heap() {
        let config = crate::error::Config::default();
        let result =
            crate::reader::latex::LatexReader::parse_compact("\\frac{a}{b} + \\sqrt{c}", &config)
                .unwrap();
        let options = RenderOptions::default();

        // Heap path via MathExpr
        let expr = result.expr.to_math_expr();
        let heap_svg = render_to_svg_standalone(&expr, &options).unwrap();

        // Compact path
        let compact_svg = render_to_svg_standalone_compact(&result.expr, &options).unwrap();

        assert_eq!(heap_svg, compact_svg);
    }

    #[test]
    fn render_diagnostics_report_uncovered_characters() {
        let expr = MathExpr::inline(vec![crate::ast::MathNode::Text(
            crate::ast::TextStyle::Normal,
            "中".into(),
        )]);
        let options = RenderOptions::default();
        let (diagnostic_svg, diagnostics) =
            render_to_svg_standalone_with_diagnostics(&expr, &options).unwrap();
        assert!(diagnostic_svg.contains("<text"));
        assert!(
            diagnostics.iter().any(|d| d.message.contains("U+4E2D")),
            "{diagnostics:?}"
        );
        assert_eq!(
            diagnostic_svg,
            render_to_svg_standalone(&expr, &options).unwrap()
        );
    }

    #[test]
    fn render_diagnostics_report_uncovered_stretchy_delimiters() {
        let parsed =
            crate::reader::latex::LatexReader::parse(r"\left中 x \right中", &Default::default())
                .unwrap();
        let options = RenderOptions::default();
        let (svg, diagnostics) =
            render_to_svg_standalone_with_diagnostics(&parsed.expr, &options).unwrap();
        assert!(svg.matches("<text").count() >= 2, "{svg}");
        assert_eq!(
            diagnostics
                .iter()
                .filter(|d| d.message.contains("U+4E2D"))
                .count(),
            1,
            "{diagnostics:?}"
        );

        let compact = crate::reader::latex::LatexReader::parse_compact(
            r"\left中 x \right中",
            &Default::default(),
        )
        .unwrap();
        let (_, compact_diagnostics) =
            render_to_svg_standalone_compact_with_diagnostics(&compact.expr, &options).unwrap();
        assert_eq!(
            compact_diagnostics
                .iter()
                .filter(|d| d.message.contains("U+4E2D"))
                .count(),
            1,
            "{compact_diagnostics:?}"
        );

        let covered =
            crate::reader::latex::LatexReader::parse(r"\left( x \right)", &Default::default())
                .unwrap();
        let (_, covered_diagnostics) =
            render_to_svg_standalone_with_diagnostics(&covered.expr, &options).unwrap();
        assert!(covered_diagnostics.is_empty(), "{covered_diagnostics:?}");
    }

    #[test]
    fn heap_diagnostic_svg_routes_validate_geometry_like_plain_routes() {
        let expr = MathExpr::inline(vec![crate::ast::MathNode::Identifier("x".into())]);
        for font_size_px in [1e-100, 1e100] {
            let options = RenderOptions {
                font_size_px,
                ..RenderOptions::default()
            };
            assert!(render_to_svg(&expr, &options).is_err());
            assert!(render_to_svg_with_diagnostics(&expr, &options).is_err());
            assert!(render_to_svg_standalone(&expr, &options).is_err());
            assert!(render_to_svg_standalone_with_diagnostics(&expr, &options).is_err());
        }
    }
}
