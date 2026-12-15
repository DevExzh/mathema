//! MathemaConverter builder class for WASM.
//!
//! Usage from JavaScript. The default export of the generated glue fetches and
//! instantiates the WebAssembly module; `init()` then installs the panic hook.
//! ```js
//! import wasmInit, { init, MathemaConverter } from '@devexzh/mathema';
//!
//! await wasmInit();
//! init();
//! const conv = new MathemaConverter('latex');
//! const result = conv.parse('x^2');
//! console.log(result.toMathml());
//! console.log(result.toMathml({ profile: 'standard' }));
//! console.log(result.toOmml());
//! result.free(); // release WASM memory
//! conv.free();
//! ```

use std::fmt::Write as _;

use wasm_bindgen::prelude::*;

#[wasm_bindgen]
unsafe extern "C" {
    /// Native JavaScript representation of the serialized heap expression.
    #[wasm_bindgen(typescript_type = "MathExpr")]
    pub type MathExprJs;
    /// Native JavaScript representation of parsed diagnostics.
    #[wasm_bindgen(typescript_type = "Diagnostic[]")]
    pub type DiagnosticArray;
    /// Reader budgets supplied by the JavaScript caller.
    #[wasm_bindgen(typescript_type = "ReaderLimits | null")]
    pub type ReaderLimitsJs;
    /// Per-call SVG output options supplied by the JavaScript caller.
    #[cfg(feature = "render")]
    #[wasm_bindgen(typescript_type = "SvgOutputLimits")]
    pub type SvgOutputLimitsJs;
    /// MathML output options supplied by the JavaScript caller.
    #[wasm_bindgen(typescript_type = "MathmlOptions")]
    pub type MathmlOptionsJs;
}

#[wasm_bindgen(typescript_custom_section)]
const TYPESCRIPT_TYPES: &str =
    include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/wasm/mathema.d.ts"));

use crate::error::{Config, DiagnosticKind, DiagnosticRecord, Format, Strictness};

use super::to_js_err;

#[derive(::serde::Deserialize, PartialEq, Eq, PartialOrd, Ord)]
enum ReaderLimit {
    #[serde(rename = "maxInputBytes")]
    InputBytes,
    #[serde(rename = "maxNodes")]
    Nodes,
    #[serde(rename = "maxDepth")]
    Depth,
}

// Deserializing a map enumerates the object's own keys in serde-wasm-bindgen.
// Its struct deserializer only asks JS for fields it already knows.
type ReaderLimits = std::collections::BTreeMap<ReaderLimit, Option<u32>>;

fn configure_reader(config: &mut Config, patch: Option<ReaderLimits>) -> Result<(), String> {
    let defaults = Config::default();
    let Some(patch) = patch else {
        config.max_input_bytes = defaults.max_input_bytes;
        config.max_nodes = defaults.max_nodes;
        config.max_depth = defaults.max_depth;
        return Ok(());
    };
    let mut updated = *config;
    for (key, value) in patch {
        let value = value.map(|v| v as usize);
        match key {
            ReaderLimit::InputBytes => updated.max_input_bytes = value.or(defaults.max_input_bytes),
            ReaderLimit::Nodes => updated.max_nodes = value.or(defaults.max_nodes),
            ReaderLimit::Depth => {
                let depth = value.unwrap_or(defaults.max_depth);
                if depth > defaults.max_depth {
                    return Err(format!(
                        "maxDepth must be between 0 and {}",
                        defaults.max_depth
                    ));
                }
                updated.max_depth = depth;
            },
        }
    }
    *config = updated;
    Ok(())
}

#[cfg(feature = "render")]
#[derive(::serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SvgOutputLimits {
    max_bytes: usize,
    font_size_px: Option<f64>,
    display: Option<bool>,
}

#[cfg(feature = "render")]
fn render_options(font_size_px: Option<f64>, display: Option<bool>) -> crate::RenderOptions {
    let mut options = crate::RenderOptions::default();
    if let Some(px) = font_size_px.filter(|px| *px > 0.0) {
        options.font_size_px = px;
    }
    options.display_mode = display;
    options
}

/// The keys of the `MathmlOptions` object declared in `wasm/mathema.d.ts`.
/// As for [`ReaderLimits`], a map rejects a key it does not know.
#[derive(::serde::Deserialize, PartialEq, Eq, PartialOrd, Ord)]
enum MathmlOption {
    #[serde(rename = "profile")]
    Profile,
}

/// The JavaScript spelling of [`crate::MathmlProfile`], declared as
/// `MathmlProfile` in `wasm/mathema.d.ts`.
#[derive(::serde::Deserialize, Clone, Copy)]
#[serde(rename_all = "kebab-case")]
enum MathmlOutputProfile {
    RoundTrip,
    Standard,
}

/// A [`MathmlOption`] read from an object key, whose error names the key as
/// an option rather than a serde variant.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct MathmlOptionKey(MathmlOption);

impl<'de> ::serde::Deserialize<'de> for MathmlOptionKey {
    fn deserialize<D: ::serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use ::serde::de::{Error as _, IntoDeserializer as _};
        let key = String::deserialize(deserializer)?;
        let key: ::serde::de::value::StrDeserializer<'_, ::serde::de::value::Error> =
            key.as_str().into_deserializer();
        <MathmlOption as ::serde::Deserialize>::deserialize(key)
            .map(Self)
            .map_err(|error| {
                D::Error::custom(
                    error
                        .to_string()
                        .replacen("unknown variant", "unknown option", 1),
                )
            })
    }
}

type MathmlOutputOptions = std::collections::BTreeMap<MathmlOptionKey, Option<MathmlOutputProfile>>;

fn native_mathml_options(options: &MathmlOutputOptions) -> crate::MathmlOptions {
    let profile = match options
        .get(&MathmlOptionKey(MathmlOption::Profile))
        .copied()
        .flatten()
    {
        None | Some(MathmlOutputProfile::RoundTrip) => crate::MathmlProfile::RoundTrip,
        Some(MathmlOutputProfile::Standard) => crate::MathmlProfile::Standard,
    };
    crate::MathmlOptions::default().with_profile(profile)
}

fn mathml_options(
    options: Option<MathmlOptionsJs>,
) -> Result<Option<crate::MathmlOptions>, JsValue> {
    options
        .map(|options| {
            let options: JsValue = options.into();
            if !options.is_object() || js_sys::Array::is_array(&options) {
                return Err(super::js_string("MathML options must be an object"));
            }
            super::serde::from_js_value::<MathmlOutputOptions>(options)
                .map(|options| native_mathml_options(&options))
        })
        .transpose()
}

/// A configured converter that parses input and produces multi-format output.
#[wasm_bindgen]
pub struct MathemaConverter {
    format: Format,
    config: Config,
}

#[wasm_bindgen]
impl MathemaConverter {
    /// Create a new converter for the given input format.
    ///
    /// Formats: "latex", "mathml", "omml", "mtef", "unicodemath"
    #[wasm_bindgen(constructor)]
    pub fn new(format: &str) -> Result<MathemaConverter, JsValue> {
        let format = super::parse_input_format(format)?;
        Ok(MathemaConverter {
            format,
            config: Config::default(),
        })
    }

    /// Create a converter with explicit options.
    ///
    /// - `format`: input format string
    /// - `strict`: if true, reject malformed input; if false, recover where possible
    /// - `display`: if true, use block/display style; if false, use inline style
    #[wasm_bindgen(js_name = "withOptions")]
    pub fn with_options(
        format: &str,
        strict: bool,
        display: bool,
    ) -> Result<MathemaConverter, JsValue> {
        let format = super::parse_input_format(format)?;
        let strictness = if strict {
            Strictness::Strict
        } else {
            Strictness::Lenient
        };
        let display_style = if display {
            crate::ast::DisplayStyle::Block
        } else {
            crate::ast::DisplayStyle::Inline
        };
        Ok(MathemaConverter {
            format,
            config: Config {
                strictness,
                display: display_style,
                ..Config::default()
            },
        })
    }

    /// Set reader budgets. Omitted fields keep their values. Null resets a field
    /// to its default, and passing null resets all three reader budgets.
    pub fn configure(&mut self, limits: ReaderLimitsJs) -> Result<(), JsValue> {
        configure_reader(
            &mut self.config,
            super::serde::from_js_value(limits.into())?,
        )
        .map_err(|error| JsValue::from_str(&error))
    }

    /// Parse input and return a reusable result for multi-format output.
    pub fn parse(&self, input: &str) -> Result<ParsedMath, JsValue> {
        let result = self.parse_native(input)?;
        Ok(ParsedMath { result })
    }

    /// Parse input asynchronously, returning a `Promise<ParsedMath>`.
    ///
    /// Parsing still runs on the WebAssembly thread. The asynchronous wrapper
    /// lets a caller compose this operation with other Promise-based work, but
    /// it does not move parsing to a worker. Applications that must keep the
    /// main thread responsive should call this method from a dedicated Worker.
    #[wasm_bindgen(js_name = "parseAsync")]
    pub async fn parse_async(&self, input: String) -> Result<ParsedMath, JsValue> {
        self.parse(&input)
    }
}

impl MathemaConverter {
    fn parse_native(&self, input: &str) -> Result<crate::convert::ConvertResult, JsValue> {
        match self.format {
            Format::LaTeX => crate::from_latex_with(input, &self.config),
            Format::MathML => crate::from_mathml_with(input, &self.config),
            Format::Omml => crate::from_omml_with(input, &self.config),
            Format::Mtef => crate::from_mtef_with(input, &self.config),
            Format::UnicodeMath => crate::from_unicode_math_with(input, &self.config),
            #[cfg(feature = "render")]
            Format::Svg => Err(crate::Error::Unsupported("SVG is output-only".into())),
            #[cfg(feature = "raster")]
            Format::Png | Format::Jpeg => Err(crate::Error::Unsupported(
                "raster formats are output-only".into(),
            )),
        }
        .map_err(to_js_err)
    }
}

/// The result of parsing a math expression. Holds the parsed AST and can
/// produce output in any supported format without re-parsing.
#[wasm_bindgen]
pub struct ParsedMath {
    result: crate::convert::ConvertResult,
}

// Rust callers of these bindings retain the original arity. JavaScript can
// omit the new trailing argument to get the same defaults.
#[cfg(feature = "render")]
impl ParsedMath {
    /// Render standalone SVG with default source metadata.
    pub fn to_svg(
        &self,
        font_size_px: Option<f64>,
        display: Option<bool>,
    ) -> Result<String, JsValue> {
        self.to_svg_with_metadata(font_size_px, display, None)
    }

    /// Render labelled standalone SVG with default source metadata.
    pub fn to_svg_with_options(
        &self,
        font_size_px: Option<f64>,
        display: Option<bool>,
        title: Option<String>,
        aria_label: Option<String>,
        id_prefix: Option<String>,
    ) -> Result<String, JsValue> {
        self.to_svg_with_profile(font_size_px, display, title, aria_label, id_prefix, None)
    }

    /// Render text SVG with default source metadata.
    pub fn to_svg_text(
        &self,
        font_size_px: Option<f64>,
        display: Option<bool>,
    ) -> Result<String, JsValue> {
        self.to_svg_text_with_metadata(font_size_px, display, None)
    }
}

#[wasm_bindgen]
impl ParsedMath {
    /// Write as LaTeX.
    #[wasm_bindgen(js_name = "toLatex")]
    pub fn to_latex(&self) -> Result<String, JsValue> {
        self.result.to_latex().map_err(to_js_err)
    }

    /// Write as Presentation MathML.
    ///
    /// Without options, or with `{ profile: "round-trip" }`, the output keeps
    /// Mathema's private round-trip metadata. `{ profile: "standard" }`
    /// removes it for schema-oriented MathML 3 consumers, at the cost of
    /// formatting details only the round-trip profile preserves.
    #[wasm_bindgen(js_name = "toMathml")]
    pub fn to_mathml_with_options(
        &self,
        options: Option<MathmlOptionsJs>,
    ) -> Result<String, JsValue> {
        self.write_mathml(mathml_options(options)?.as_ref())
            .map_err(to_js_err)
    }

    /// Write as Office Math Markup Language (OMML).
    #[wasm_bindgen(js_name = "toOmml")]
    pub fn to_omml(&self) -> Result<String, JsValue> {
        self.result.to_omml().map_err(to_js_err)
    }

    /// Write as MTEF (hex-encoded binary).
    #[wasm_bindgen(js_name = "toMtef")]
    pub fn to_mtef(&self) -> Result<String, JsValue> {
        self.result.to_mtef().map_err(to_js_err)
    }

    /// Write as UnicodeMath.
    #[wasm_bindgen(js_name = "toUnicodeMath")]
    pub fn to_unicode_math(&self) -> Result<String, JsValue> {
        self.result.to_unicode_math().map_err(to_js_err)
    }

    /// Render as a standalone SVG with embedded Latin Modern Math glyph
    /// outlines (no client-side fonts required — renders identically
    /// everywhere). `font_size_px` defaults to 16 when `<= 0`; `display`
    /// overrides display/inline style (pass `None`/undefined to use the
    /// parsed expression's own style).
    #[cfg(feature = "render")]
    #[wasm_bindgen(js_name = "toSvg")]
    pub fn to_svg_with_metadata(
        &self,
        font_size_px: Option<f64>,
        display: Option<bool>,
        source_metadata: Option<bool>,
    ) -> Result<String, JsValue> {
        let opts = render_options(font_size_px, display);
        let options = crate::render::SvgOptions::new(opts).with_source_metadata(source_metadata);
        self.result
            .to_svg_with_svg_options(&options)
            .map_err(to_js_err)
    }

    /// Render standalone SVG with accessibility metadata and an ID prefix.
    #[cfg(feature = "render")]
    #[wasm_bindgen(js_name = "toSvgWithOptions")]
    pub fn to_svg_with_profile(
        &self,
        font_size_px: Option<f64>,
        display: Option<bool>,
        title: Option<String>,
        aria_label: Option<String>,
        id_prefix: Option<String>,
        source_metadata: Option<bool>,
    ) -> Result<String, JsValue> {
        let render = render_options(font_size_px, display);
        let mut options =
            crate::render::SvgOptions::new(render).with_source_metadata(source_metadata);
        if let Some(title) = title {
            options = options.with_title(title);
        }
        if let Some(label) = aria_label {
            options = options.with_aria_label(label);
        }
        if let Some(prefix) = id_prefix {
            options = options.with_id_prefix(prefix).map_err(to_js_err)?;
        }
        self.result
            .to_svg_with_svg_options(&options)
            .map_err(to_js_err)
    }

    /// Render as a `<text>`-based SVG that relies on client-side math fonts.
    /// Smaller output, but appearance depends on installed fonts.
    #[cfg(feature = "render")]
    #[wasm_bindgen(js_name = "toSvgText")]
    pub fn to_svg_text_with_metadata(
        &self,
        font_size_px: Option<f64>,
        display: Option<bool>,
        source_metadata: Option<bool>,
    ) -> Result<String, JsValue> {
        let opts = render_options(font_size_px, display);
        let options = crate::render::SvgOptions::new(opts)
            .with_mode(crate::render::SvgMode::Text)
            .with_source_metadata(source_metadata);
        self.result
            .to_svg_with_svg_options(&options)
            .map_err(to_js_err)
    }

    /// Render standalone SVG with a per-call output byte limit.
    #[cfg(feature = "render")]
    #[wasm_bindgen(js_name = "toSvgWithLimits")]
    pub fn to_svg_with_limits(&self, options: SvgOutputLimitsJs) -> Result<String, JsValue> {
        let limits = super::serde::from_js_value(options.into())?;
        self.render_limited(limits, crate::SvgMode::Standalone)
            .map_err(to_js_err)
    }

    /// Render client-font SVG with a per-call output byte limit.
    #[cfg(feature = "render")]
    #[wasm_bindgen(js_name = "toSvgTextWithLimits")]
    pub fn to_svg_text_with_limits(&self, options: SvgOutputLimitsJs) -> Result<String, JsValue> {
        let limits = super::serde::from_js_value(options.into())?;
        self.render_limited(limits, crate::SvgMode::Text)
            .map_err(to_js_err)
    }

    /// Get the AST as a JavaScript object (via serde-wasm-bindgen).
    #[wasm_bindgen(js_name = "toAst")]
    pub fn to_ast(&self) -> Result<MathExprJs, JsValue> {
        let expr = self.result.expr();
        crate::wasm::serde::to_js_value(&expr).map(JsCast::unchecked_into)
    }

    /// Get the number of AST nodes (compact arena size).
    #[wasm_bindgen(js_name = "nodeCount")]
    pub fn node_count(&self) -> usize {
        self.result.compact_expr().arena.node_count()
    }

    /// Get any parse diagnostics as a JSON string.
    /// Returns "[]" if no diagnostics. Each entry includes `kind`, `message`,
    /// and, when known, a byte-offset `span` object with `start` and `end`.
    /// Use [`diagnosticsStructured`](Self::diagnostics_structured) when a
    /// native JavaScript object is preferable to parsing JSON.
    #[wasm_bindgen(js_name = "diagnostics")]
    pub fn diagnostics(&self) -> String {
        let source = self.result.diagnostics();
        if source.is_empty() {
            return "[]".to_string();
        }
        let diags: Vec<String> = source
            .iter()
            .map(|d| {
                let kind = match d.kind {
                    DiagnosticKind::Warning => "Warning",
                    DiagnosticKind::Info => "Info",
                };
                let span = d.span.map_or_else(
                    || "null".to_string(),
                    |span| format!("{{\"start\":{},\"end\":{}}}", span.start, span.end),
                );
                format!(
                    "{{\"kind\":{},\"message\":{},\"span\":{span}}}",
                    json_quote(kind),
                    json_quote(&d.message),
                )
            })
            .collect();
        format!("[{}]", diags.join(","))
    }

    /// Get parse diagnostics as native JavaScript objects.
    ///
    /// The returned array preserves source byte spans when the reader knows
    /// them. Its shape is the generated `Diagnostic[]` declaration.
    #[wasm_bindgen(js_name = "diagnosticsStructured")]
    pub fn diagnostics_structured(&self) -> Result<DiagnosticArray, JsValue> {
        let diagnostics = self
            .result
            .diagnostic_records()
            .into_iter()
            .map(WasmDiagnostic::from_record)
            .collect::<Vec<_>>();
        crate::wasm::serde::to_js_value(&diagnostics).map(JsCast::unchecked_into)
    }

    /// Get reader and writer diagnostics for an output format as native
    /// JavaScript objects. Reader records precede writer records.
    ///
    /// `mathml` selects the MathML profile whose losses are reported, as for
    /// `toMathml`. It is accepted only with the `"mathml"` target.
    #[wasm_bindgen(js_name = "diagnosticsFor")]
    pub fn diagnostics_for_with_options(
        &self,
        target: &str,
        mathml: Option<MathmlOptionsJs>,
    ) -> Result<DiagnosticArray, JsValue> {
        let target = super::parse_format(target)?;
        let mathml = mathml_options(mathml)?;
        let diagnostics = self
            .records_for(target, mathml.as_ref())
            .map_err(to_js_err)?
            .into_iter()
            .map(WasmDiagnostic::from_record)
            .collect::<Vec<_>>();
        crate::wasm::serde::to_js_value(&diagnostics).map(JsCast::unchecked_into)
    }
}

// Rust callers keep the original arity; JavaScript may omit the options.
impl ParsedMath {
    /// Write round-trip MathML.
    pub fn to_mathml(&self) -> Result<String, JsValue> {
        self.write_mathml(None).map_err(to_js_err)
    }

    /// Get reader and writer diagnostics for an output format.
    pub fn diagnostics_for(&self, target: &str) -> Result<DiagnosticArray, JsValue> {
        self.diagnostics_for_with_options(target, None)
    }

    fn write_mathml(&self, options: Option<&crate::MathmlOptions>) -> crate::Result<String> {
        match options {
            None => self.result.to_mathml(),
            Some(options) => self.result.to_mathml_with_options(options),
        }
    }

    fn records_for(
        &self,
        target: Format,
        mathml: Option<&crate::MathmlOptions>,
    ) -> crate::Result<Vec<DiagnosticRecord>> {
        let Some(options) = mathml else {
            return self.result.diagnostics_for(target);
        };
        if target != Format::MathML {
            return Err(crate::Error::Unsupported(format!(
                "MathML options apply only to the mathml target, not {target}"
            )));
        }
        let mut records = self.result.diagnostic_records();
        let (_, written) = self
            .result
            .to_mathml_with_options_and_diagnostics(options)?;
        records.extend(written.into_iter().map(|diagnostic| {
            DiagnosticRecord::from_owned_write(diagnostic, crate::error::DiagnosticCode::TargetLoss)
        }));
        Ok(records)
    }
}

#[cfg(feature = "render")]
impl ParsedMath {
    fn render_limited(
        &self,
        limits: SvgOutputLimits,
        mode: crate::SvgMode,
    ) -> crate::Result<String> {
        let render = render_options(limits.font_size_px, limits.display);
        self.result.to_svg_with_svg_options_and_limits(
            &crate::SvgOptions::new(render).with_mode(mode),
            &crate::SvgLimits::with_max_bytes(limits.max_bytes),
        )
    }
}

/// Quote one Rust string using JSON's complete string-escape grammar. The
/// legacy `diagnostics()` API is kept as a string for compatibility, so it
/// must remain valid JSON even when a reader includes a control character in a
/// message.
fn json_quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for character in value.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\u{08}' => quoted.push_str("\\b"),
            '\u{0C}' => quoted.push_str("\\f"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            character if character <= '\u{1F}' => {
                write!(quoted, "\\u{:04x}", character as u32).expect("String write cannot fail");
            },
            character => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

#[derive(::serde::Serialize)]
struct WasmDiagnostic {
    kind: &'static str,
    message: String,
    span: Option<WasmSpan>,
    code: &'static str,
    phase: &'static str,
}

#[derive(::serde::Serialize)]
struct WasmSpan {
    start: usize,
    end: usize,
}

impl WasmDiagnostic {
    fn from_record(diagnostic: DiagnosticRecord) -> Self {
        Self {
            kind: match diagnostic.kind {
                DiagnosticKind::Warning => "Warning",
                DiagnosticKind::Info => "Info",
            },
            message: diagnostic.message,
            span: diagnostic.span.map(|span| WasmSpan {
                start: span.start,
                end: span.end,
            }),
            code: diagnostic.code.as_str(),
            phase: diagnostic.phase.as_str(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_reader_rejects_each_limit() {
        for (options, input) in [
            (r#"{"maxInputBytes":1}"#, "é"),
            (r#"{"maxNodes":1}"#, "x+y"),
            (r#"{"maxDepth":0}"#, "x^2"),
        ] {
            let mut converter = MathemaConverter::new("latex").unwrap();
            assert!(converter.parse(input).is_ok());
            configure_reader(
                &mut converter.config,
                serde_json::from_str(options).unwrap(),
            )
            .unwrap();
            assert!(converter.parse(input).is_err(), "{options}");
        }
    }

    #[cfg(feature = "render")]
    #[test]
    fn svg_limit_counts_both_backends_in_bytes() {
        let parsed = MathemaConverter::new("latex").unwrap().parse("x").unwrap();
        for mode in [crate::SvgMode::Text, crate::SvgMode::Standalone] {
            let output = match mode {
                crate::SvgMode::Text => parsed.to_svg_text(None, None),
                crate::SvgMode::Standalone => parsed.to_svg(None, None),
            }
            .unwrap();
            let options = |max_bytes| SvgOutputLimits {
                max_bytes,
                font_size_px: None,
                display: None,
            };
            assert_eq!(
                parsed.render_limited(options(output.len()), mode).unwrap(),
                output
            );
            assert!(matches!(
                parsed.render_limited(options(output.len() - 1), mode),
                Err(crate::Error::OutputLimit { .. })
            ));
        }
    }

    #[test]
    fn converter_parse_latex_to_mathml() {
        let converter = MathemaConverter::new("latex").expect("should create converter");
        let result = converter.parse("x^2").expect("should parse");
        let mathml = result.to_mathml().expect("should write mathml");
        assert!(mathml.contains("<math"));
    }

    #[test]
    fn converter_parse_with_strict() {
        let converter =
            MathemaConverter::with_options("latex", true, false).expect("should create converter");
        let result = converter.parse("x^2").expect("should parse");
        let latex = result.to_latex().expect("should write latex");
        assert!(latex.contains("x"));
    }

    #[test]
    fn converter_multi_output() {
        let converter = MathemaConverter::new("latex").expect("should create converter");
        let result = converter.parse("\\frac{1}{2}").expect("should parse");
        let mathml = result.to_mathml().expect("mathml");
        let omml = result.to_omml().expect("omml");
        let um = result.to_unicode_math().expect("unicode_math");
        assert!(mathml.contains("<mfrac"));
        assert!(omml.contains("<m:f>"));
        assert!(!um.is_empty());
    }

    #[test]
    fn mathml_options_select_each_profile() {
        let parsed = MathemaConverter::new("latex")
            .unwrap()
            .parse(r"\begin{matrix}a&b\\c&d\end{matrix}")
            .unwrap();
        let options = |json: &str| {
            native_mathml_options(&serde_json::from_str::<MathmlOutputOptions>(json).unwrap())
        };
        let round_trip = parsed.to_mathml().unwrap();
        assert!(round_trip.contains("data-"), "{round_trip}");
        for json in ["{}", r#"{"profile":null}"#, r#"{"profile":"round-trip"}"#] {
            assert_eq!(
                parsed.write_mathml(Some(&options(json))).unwrap(),
                round_trip
            );
        }
        let standard = options(r#"{"profile":"standard"}"#);
        let written = parsed.write_mathml(Some(&standard)).unwrap();
        assert_eq!(
            written,
            parsed
                .result
                .to_mathml_with_options(&crate::MathmlOptions::standard())
                .unwrap()
        );
        assert!(!written.contains("data-"), "{written}");
        let unknown = serde_json::from_str::<MathmlOutputOptions>(r#"{"profle":"standard"}"#)
            .err()
            .unwrap()
            .to_string();
        assert!(unknown.starts_with("unknown option `profle`"), "{unknown}");
        for json in [r#"{"profile":"Standard"}"#, r#"{"profle":"standard"}"#] {
            assert!(
                serde_json::from_str::<MathmlOutputOptions>(json).is_err(),
                "{json}"
            );
        }
    }

    #[test]
    fn mathml_options_report_the_selected_profile_and_only_for_mathml() {
        let parsed = MathemaConverter::new("latex")
            .unwrap()
            .parse(r"\begin{matrix}a&b\\c&d\end{matrix}")
            .unwrap();
        let standard = crate::MathmlOptions::standard();
        let records = parsed.records_for(Format::MathML, Some(&standard)).unwrap();
        let (_, expected) = parsed
            .result
            .to_mathml_with_options_and_diagnostics(&standard)
            .unwrap();
        assert_eq!(records.len(), expected.len());
        assert!(
            records
                .iter()
                .any(|record| record.message.contains("private round-trip"))
        );
        assert!(records.iter().all(
            |record| record.phase.as_str() == "write" && record.code.as_str() == "target_loss"
        ));
        assert_eq!(
            parsed.records_for(Format::MathML, None).unwrap(),
            parsed.result.diagnostics_for(Format::MathML).unwrap()
        );
        assert!(parsed.records_for(Format::Omml, Some(&standard)).is_err());
    }

    #[test]
    fn converter_unknown_format_errors() {
        let result = MathemaConverter::new("pdf");
        assert!(result.is_err());
    }

    #[test]
    fn converter_all_input_formats() {
        for fmt in &["latex", "mathml", "omml", "mtef", "unicodemath"] {
            let converter = MathemaConverter::new(fmt);
            assert!(converter.is_ok(), "failed to create converter for {fmt}");
        }
    }

    #[test]
    fn converter_node_count() {
        let converter = MathemaConverter::new("latex").expect("create");
        let result = converter.parse("x^2").expect("parse");
        assert!(result.node_count() > 0);
    }

    #[test]
    fn converter_diagnostics_empty() {
        let converter = MathemaConverter::new("latex").expect("create");
        let result = converter.parse("x").expect("parse");
        assert_eq!(result.diagnostics(), "[]");
    }

    #[test]
    fn converter_uses_native_result_diagnostic_codes_and_phases() {
        let converter = MathemaConverter::with_options("latex", false, false).expect("create");
        let result = converter.parse(r"\foo{x}").expect("parse");
        let records = result.result.diagnostics_for(Format::UnicodeMath).unwrap();
        assert!(records.iter().any(|record| record.phase.as_str() == "read"));
        assert!(records.iter().any(|record| {
            record.phase.as_str() == "write" && record.code.as_str() == "target_loss"
        }));
    }

    #[test]
    fn converter_diagnostics_json_preserves_source_span() {
        let converter =
            MathemaConverter::with_options("latex", false, false).expect("create converter");
        let result = converter.parse(r"\foo{x}").expect("lenient parse");
        let diagnostics = result.diagnostics();
        assert!(diagnostics.contains(r#""kind":"Warning""#));
        assert!(diagnostics.contains(r#""span":{"start":0,"end":4}"#));
    }

    #[test]
    fn diagnostics_json_escapes_every_control_character() {
        let value: String = (0..=0x1f).filter_map(char::from_u32).collect();
        let encoded = json_quote(&value);
        let decoded: String = serde_json::from_str(&encoded).expect("valid JSON string");
        assert_eq!(decoded, value);
    }

    #[cfg(feature = "render")]
    #[test]
    fn converter_renders_svg() {
        let converter = MathemaConverter::new("latex").expect("create");
        let result = converter.parse("\\frac{1}{2}").expect("parse");
        let svg = result.to_svg(Some(28.0), Some(true)).expect("svg");
        assert!(svg.contains("<svg"), "expected an <svg> root: {svg}");
        // Embedded-outline SVG contains drawn glyph geometry.
        assert!(svg.contains("<path") || svg.contains("<use"));
    }

    #[cfg(feature = "render")]
    #[test]
    fn converter_renders_content_mathml_svg() {
        let converter = MathemaConverter::new("mathml").expect("create");
        let result = converter
            .parse("<math><apply><ln/><ci>a</ci></apply></math>")
            .expect("parse");
        let svg = result.to_svg(None, None).expect("svg");
        assert!(svg.contains("<path") || svg.contains("<use"));
    }

    #[test]
    fn parse_async_compiles() {
        // Verify sync parse works (async wraps it in a Promise;
        // actual async behavior requires a JS runtime).
        let converter = MathemaConverter::new("latex").expect("create");
        let result = converter.parse("x^2").expect("parse");
        assert!(result.to_mathml().is_ok());
    }
}
