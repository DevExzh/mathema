//! # mathema
//!
//! Convert math formulas between **LaTeX**, **MathML**, **OMML**, **MTEF**, and
//! **UnicodeMath** through a shared abstract syntax tree, and optionally render
//! them to **SVG**, **PNG**, or **JPEG**.
//!
//! Every format is parsed by a *reader* into the shared [`MathExpr`] /
//! [`MathNode`] AST, then serialized by a *writer* back out to any other text
//! format. The optional render pipeline (feature `render`) applies TeXBook-grade
//! typesetting to produce positioned layout boxes and emits them as SVG; the
//! `raster` feature adds PNG/JPEG output.
//!
//! ## Quick start
//!
//! ```
//! use mathema::{convert, Format};
//!
//! // One-shot conversion between two text formats.
//! let mathml = convert("x^2 + y^2 = z^2", Format::LaTeX, Format::MathML).unwrap();
//! assert!(mathml.contains("<math"));
//!
//! // Parse once, write to several formats.
//! let result = mathema::from_latex(r"\frac{1}{2}").unwrap();
//! let _mathml = result.to_mathml().unwrap();
//! let _omml = result.to_omml().unwrap();
//!
//! // Ask a one-shot conversion to report both reader and writer diagnostics.
//! let (_unicode_math, diagnostics) = mathema::convert_with_diagnostics(
//!     r"\colorbox{red}{x}",
//!     Format::LaTeX,
//!     Format::UnicodeMath,
//! ).unwrap();
//! assert!(!diagnostics.is_empty());
//! ```
//!
//! ## Feature flags
//!
//! No feature is enabled by default; a plain dependency is the library alone.
//!
//! - `cli` — the `mathema` command-line binary
//!   (`cargo install mathema --features cli,raster`).
//! - `render` — SVG output via the built-in TeX-style layout engine.
//! - `raster` — PNG/JPEG output (implies `render`).
//! - `serde` — AST serialization and bounded deserialization. Use `Config::deserialize_ast_slice`
//!   for custom limits and an encoded-length check.
//! - `wasm` — WebAssembly bindings (implies `serde`).
//!
//! ## Hardening
//!
//! Readers enforce [`Config::max_input_bytes`] (default 4 MiB) and layered parse
//! limits, so adversarial input is rejected rather than exhausting memory.
//! Every reader enforces [`Config::max_nodes`] while constructing its AST,
//! including generated MathML and OMML table nodes. MTEF and UnicodeMath also
//! enforce [`Config::max_depth`] while constructing trees.
//! `convert_with` and the `from_*` functions validate the configured depth on
//! every parsed tree. Limit failures use [`Error::LimitExceeded`].
//! `Config::with_source_ranges` enables conservative source byte ranges on
//! compact nodes for editing clients.
//!
//! Rendering uses embedded-outline SVG by default when the `render` feature is
//! enabled.
// The render types exist only with `render`; link them only when they do, so
// `cargo doc` works for every feature set.
#![cfg_attr(
    feature = "render",
    doc = " Choose the client-font text backend with [`SvgMode::Text`] through [`SvgOptions`]."
)]
#![cfg_attr(
    not(feature = "render"),
    doc = " Its `SvgMode` and `SvgOptions` choose between outline and client-font text SVG."
)]
#![deny(missing_docs)]

pub mod ast;
pub mod convert;
#[path = "render/css_colors.rs"]
pub(crate) mod css_colors;
pub mod error;
pub(crate) mod latex;
#[doc(hidden)]
pub mod reader;
#[cfg(feature = "render")]
pub mod render;
#[doc(hidden)]
pub mod unicode;
#[cfg(feature = "wasm")]
pub mod wasm;
#[doc(hidden)]
pub mod writer;

// Re-export the public API
pub use ast::arena::AstArena;
pub use ast::compact::{CompactExpr, CompactNode, NodeId, NodeSpan, StrId};
pub use ast::{MathExpr, MathNode};
pub use convert::{
    ConvertResult, convert, convert_with, convert_with_config_and_control_and_limits,
    convert_with_config_and_diagnostic_records, convert_with_config_and_diagnostics,
    convert_with_config_and_diagnostics_control, convert_with_config_and_location,
    convert_with_control, convert_with_control_and_limits, convert_with_diagnostic_records,
    convert_with_diagnostics, convert_with_location, from_latex, from_latex_with,
    from_latex_with_control, from_mathml, from_mathml_with, from_mathml_with_control,
    from_mathml_with_location, from_mtef, from_mtef_bytes, from_mtef_bytes_with,
    from_mtef_bytes_with_control, from_mtef_bytes_with_location, from_mtef_with,
    from_mtef_with_control, from_omml, from_omml_with, from_omml_with_control,
    from_omml_with_location, from_unicode_math, from_unicode_math_with,
    from_unicode_math_with_control, from_unicode_math_with_location, write_compact_expr,
    write_compact_expr_with_diagnostics, write_expr, write_expr_with_diagnostics,
};
#[cfg(feature = "render")]
pub use convert::{
    convert_with_config_and_svg_options, convert_with_config_and_svg_options_and_diagnostics,
    convert_with_svg_options, convert_with_svg_options_and_diagnostics,
};
pub use error::{
    Config, Diagnostic, DiagnosticCode, DiagnosticKind, DiagnosticPhase, DiagnosticRecord, Error,
    Format, LatexProfile, LimitKind, LocatedError, ParseResult, RequestControl, Result, Strictness,
    TypesettingPolicy, UndefinedCommands,
};
pub use reader::mtef::{MtefInfo, MtefPlatform, MtefProduct, MtefVersion, OleHeader};
pub use reader::omml::{OmmlJustification, OmmlParagraph};
#[cfg(feature = "raster")]
pub use render::raster::{
    ImageFormat, PngCompression, PngFilter, RasterLimits, RasterOptions, RasterRequestLimits,
    render_to_image, render_to_image_compact_with_diagnostics_and_request_limits,
    render_to_image_compact_with_request_limits, render_to_image_with_diagnostics,
    render_to_image_with_diagnostics_and_limits,
    render_to_image_with_diagnostics_and_request_limits, render_to_image_with_limits,
    render_to_image_with_request_limits,
};
#[cfg(feature = "render")]
pub use render::{
    PreparedRender, RenderGeometry, RenderOptions, SvgLimits, SvgMode, SvgOptions,
    clear_font_caches, prepare_render, prepare_render_compact, release_thread_render_cache,
    render_to_svg_compact_with_options, render_to_svg_text,
    render_to_svg_text_compact_with_options, render_to_svg_text_with_diagnostics,
    render_to_svg_text_with_options, render_to_svg_with_options,
    render_to_svg_with_options_and_limits,
};
// Deprecated former names of the text backend, kept for compatibility.
#[cfg(feature = "render")]
#[allow(deprecated)]
pub use render::{render_to_svg, render_to_svg_with_diagnostics};
#[cfg(feature = "render")]
pub use render::{
    render_to_svg_standalone, render_to_svg_standalone_compact,
    render_to_svg_standalone_compact_arena, render_to_svg_standalone_with_diagnostics,
};
pub use writer::limits::OutputLimits;
pub use writer::mathml::{MathmlOptions, MathmlProfile};
pub use writer::mtef::MtefWriteOptions;
pub use writer::omml::{OmmlOptions, OmmlRunProperties};

#[cfg(all(test, feature = "render"))]
#[path = "../tests/common/svg.rs"]
mod test_svg;
