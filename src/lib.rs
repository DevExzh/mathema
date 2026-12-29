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
//! ```
//!
//! ## Fidelity: a successful conversion is not necessarily lossless
//!
//! Mathema converts a broad subset of each format. A destination that cannot
//! express a construct approximates or drops it and reports a diagnostic;
//! `Ok` alone does not mean nothing was lost. Production code should use a
//! diagnostics-returning route ([`convert_with_diagnostic_records`],
//! [`ConvertResult::diagnostics_for`], or the `to_*_with_diagnostics`
//! methods) and decide what each loss means for it:
//!
//! ```
//! use mathema::{DiagnosticCode, DiagnosticKind, DiagnosticPhase, Format};
//!
//! let (unicode_math, records) = mathema::convert_with_diagnostic_records(
//!     r"\colorbox{yellow}{$x$}",
//!     Format::LaTeX,
//!     Format::UnicodeMath,
//! ).unwrap();
//! for record in &records {
//!     // Stable, machine-readable codes and phases for logs and policies.
//!     let _ = (record.code.as_str(), record.phase.as_str(), &record.message);
//! }
//! // For example: quarantine output when a writer dropped or approximated
//! // something visible. Some real losses (a dropped font size) are
//! // `Info`, so a caller that needs every construct checks those too.
//! let lossy = records.iter().any(|record| {
//!     record.phase == DiagnosticPhase::Write
//!         && record.code == DiagnosticCode::TargetLoss
//!         && record.kind == DiagnosticKind::Warning
//! });
//! assert!(lossy, "UnicodeMath dropped the box colour: {unicode_math}");
//! ```
//!
//! The [fidelity matrix] lists, for representative constructs and each
//! destination, what is kept, approximated, dropped or rejected, and is
//! checked by the test suite.
//!
//! **MathML profiles.** The default [`MathmlProfile::RoundTrip`] output keeps
//! private metadata for Mathema and MathJax round trips. It is not the
//! profile for strict MathML 3 consumers. Use [`MathmlOptions::standard`]
//! for those; it never writes MathML 4 `intent` (see [`MathmlProfile`]).
//!
//! [fidelity matrix]: https://github.com/DevExzh/mathema/blob/main/docs/fidelity.md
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
//! These guarantees cover the checked entry points: the readers, writers,
//! converters and renderers, which validate caller-built trees first. Some
//! low-level APIs instead trust their arguments and can panic or recurse
//! deeply on arbitrary values: [`AstArena`]'s indexing methods
//! ([`node`](AstArena::node), [`node_mut`](AstArena::node_mut),
//! [`children`](AstArena::children), [`str_val`](AstArena::str_val); use
//! the `try_*` forms for unverified handles); the derived `Clone`, `Debug`
//! and `PartialEq` of a [`MathNode`] or [`MathExpr`], and the `Drop` of a
//! lone `MathNode`, which recurse once per level (check an
//! application-built tree with [`ast::validate_ast_depth`] first; a
//! `MathExpr` drops iteratively); and the layout and emit internals under
//! `render`. See
//! [Limits and resources](https://github.com/DevExzh/mathema/blob/main/docs/limits.md#application-built-asts).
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

// The Rust examples of the README and the fidelity document compile as doc tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
mod readme_doctests {}
#[cfg(doctest)]
#[doc = include_str!("../docs/fidelity.md")]
mod fidelity_doctests {}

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
pub use writer::omml::{OmmlAtomBoxes, OmmlOptions, OmmlRunProperties};

#[cfg(all(test, feature = "render"))]
#[path = "../tests/common/svg.rs"]
mod test_svg;
