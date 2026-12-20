use crate::ast::style::MathStyle;
use quick_xml::Writer;
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use std::borrow::Cow;
mod xml_bytes;
use xml_bytes::{XmlBytes, to_err};

use super::buffer::OutputBuffer;
use super::limits::OutputLimits;
use super::xml_chars;
use crate::ast::arena::{AstArena, RuleDashes};
use crate::ast::compact::{CompactExpr, CompactNode, NodeId, NodeSpan, StrId};
use crate::ast::*;
use crate::error::{Config, Diagnostic, DiagnosticKind, Result};
use crate::reader::mathml::SCRIPT_MARK;
use crate::reader::mathml::has_math_italic;
use crate::unicode::fonts::is_lone_greek_capital;
use crate::unicode::operators::{
    is_identifier_symbol, is_stretchy_bracket, is_stretchy_vertical_arrow,
};
use crate::writer::Writer as MathWriter;

fn boundary_attr(boundaries: &[SpanBoundary]) -> Option<String> {
    if boundaries.is_empty() {
        return None;
    }
    let mut value = String::new();
    for (index, boundary) in boundaries.iter().enumerate() {
        if index > 0 {
            value.push('|');
        }
        value.push_str(match boundary {
            SpanBoundary::SuppressGlue => "padding",
            SpanBoundary::Rule => "rule",
        });
    }
    Some(value)
}

fn packed_boundary_attr(boundaries: &str) -> Option<String> {
    if boundaries.is_empty() {
        return None;
    }
    let mut rest = boundaries;
    let mut value = String::new();
    loop {
        let (name, next) = if let Some(next) = rest.strip_prefix("@{}") {
            ("padding", next)
        } else if let Some(next) = rest.strip_prefix('|') {
            ("rule", next)
        } else {
            break;
        };
        if !value.is_empty() {
            value.push('|');
        }
        value.push_str(name);
        rest = next;
    }
    (!value.is_empty()).then_some(value)
}

/// Classifies a compact node that the MathML writer cannot fully represent.
/// MathML preserves `Color`/`Boxed`/`Phantom`/`Cancel`, so only the genuinely
/// lossy kinds are reported.
fn mathml_loss(arena: &AstArena, node: &CompactNode) -> Option<String> {
    match *node {
        CompactNode::Color { color, .. } if !crate::css_colors::paint::is_css_color(arena.str_val(color)) => {
            Some(format!("unsupported mathcolor {:?} was dropped", arena.str_val(color)))
        },
        CompactNode::Boxed { bg_color, border_color, .. } if [bg_color, border_color].iter().any(|&id| {
            let value = arena.str_val(id);
            !value.is_empty() && !crate::css_colors::paint::is_css_color(value)
        }) => Some("MathML dropped an unsupported box color".into()),

        // `\big`-family delimiters keep their size and class, as MathJax writes them.
        CompactNode::Scaled { factor, content } if big_delim_fast(arena, factor, content).is_some() => {
            None
        },
        // `\bigl`/`\bigr`/`\bigm` round-trip through MathJax's texclass.
        CompactNode::MathAtom { atom_type, content }
            if big_delim_class(atom_type).is_some()
                && matches!(
                    *arena.node(content),
                    CompactNode::Scaled { factor, content }
                        if big_delim_fast(arena, factor, content).is_some()
                ) =>
        {
            None
        },
        CompactNode::MathChoice { .. } => {
            Some("MathML output keeps only the applicable branch of \\mathchoice".into())
        },
        CompactNode::MathAtom { atom_type: MathAtomType::Op, .. } => {
            Some("MathML records the compound operator class as an annotation. Native operator spacing can differ.".into())
        },
        CompactNode::MathAtom { atom_type: MathAtomType::Open | MathAtomType::Close, .. } => {
            Some("MathML annotates the TeX fence spacing class. Native operator spacing can differ.".into())
        },
        CompactNode::MathAtom { atom_type, content }
            if matches!(*arena.node(content), CompactNode::Operator { name, limits }
                if is_bmod(atom_type, arena.str_val(name), limits)
                    || atom_type == MathAtomType::Ord) =>
        {
            None
        },
        // An ordinary atom around another node (TeX's empty `{}`, a group
        // `{\sum x}`) is annotated as MathJax writes it.
        CompactNode::MathAtom { atom_type: MathAtomType::Ord, content }
            if ord_group_c(arena, content)
                || ord_prescripts_group_c(arena, content)
                || matches!(*arena.node(content), CompactNode::Symbol(kind, _) if ord_symbol_in_row(kind)) =>
        {
            None
        },
        CompactNode::MathAtom { .. } => {
            Some("MathML output does not preserve the math atom spacing class".into())
        },
        CompactNode::Scaled { .. } => {
            Some("MathML output does not preserve the \\scalebox factor".into())
        },
        CompactNode::RaiseBox { .. } => {
            Some("MathML output does not preserve the \\raisebox shift".into())
        },
        _ => None,
    }
}

/// The consumer a MathML document is written for.
///
/// Successful MathML output is not necessarily lossless: both profiles report
/// what they cannot keep as diagnostics (see the
/// [fidelity matrix](https://github.com/DevExzh/mathema/blob/main/docs/fidelity.md)).
///
/// # Which profile to use
///
/// - [`RoundTrip`](Self::RoundTrip), the **default**, is *not* the
///   strict-interoperability profile. It adds private `data-mathema-*`
///   attributes and MathJax `data-*` metadata (TeX spacing classes, sizes,
///   table provenance, operator names) so that Mathema, or MathJax, can read
///   the document back as the same tree. Browsers and most MathML consumers
///   ignore these attributes, but a MathML 3 schema rejects them. With
///   [`Config::function_intent`](crate::Config::function_intent) it also
///   writes MathML 4 `intent`/`arg` attributes.
/// - [`Standard`](Self::Standard) is for schema-oriented MathML 3 consumers
///   (validators, XSLT pipelines, document stores that check the MathML 3
///   schema). It removes the private metadata, canonicalizes colors outside
///   the MathML 3 color grammar (and drops unrecognized ones), and moves
///   `scriptlevel` where MathML 3 allows it. It never writes MathML 4
///   `intent`: `Config::function_intent` is ignored under this profile and a
///   informational diagnostic says so. Each removal is reported as a diagnostic by
///   [`MathmlWriter::write_with_options`] and
///   [`ConvertResult::to_mathml_with_options_and_diagnostics`](crate::ConvertResult::to_mathml_with_options_and_diagnostics).
///   Standard output read back by Mathema can lose details (spacing classes,
///   table provenance) that round-trip output keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum MathmlProfile {
    /// Keep Mathema's and MathJax's private round-trip metadata (the
    /// default). Not intended for strict MathML 3 schema validation.
    #[default]
    RoundTrip,
    /// Emit MathML 3 Presentation markup without private attributes or
    /// MathML 4 `intent`.
    Standard,
}

/// Options for [`MathmlWriter`] and
/// [`crate::convert::ConvertResult::to_mathml_with_options`].
///
/// The default retains the historical round-trip output. Use
/// [`MathmlOptions::standard`] for a schema-oriented document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct MathmlOptions {
    /// Output profile selected for the document.
    pub profile: MathmlProfile,
}

impl MathmlOptions {
    /// Return options for standard MathML 3 Presentation output.
    #[must_use]
    pub const fn standard() -> Self {
        Self {
            profile: MathmlProfile::Standard,
        }
    }

    /// Select an output profile.
    #[must_use]
    pub const fn with_profile(mut self, profile: MathmlProfile) -> Self {
        self.profile = profile;
        self
    }
}

pub struct MathmlWriter;

impl MathWriter for MathmlWriter {
    fn write(expr: &MathExpr, config: &Config) -> Result<String> {
        super::validate_heap_for_write(expr, config)?;
        let needs_compact = !expr.meta.is_empty()
            || crate::ast::normalize::math_expr_needs_compact_write(expr, false);
        if needs_compact {
            let mut compact = CompactExpr::from_math_expr_after_validation(expr)?;
            super::normalize_leading_scripts_for_write(&mut compact, config)?;
            return write_compact_limited_validated(
                &compact,
                config.function_intent,
                &config.output_limits(),
            );
        }
        let mut writer = MathOutput::new(Writer::new(XmlBytes::new(512, &config.output_limits())?));
        writer.function_intent = config.function_intent;

        let mut math = BytesStart::new("math");
        math.push_attribute(("xmlns", "http://www.w3.org/1998/Math/MathML"));
        math.push_attribute((
            "display",
            if expr.display == DisplayStyle::Block {
                "block"
            } else {
                "inline"
            },
        ));
        writer.write_event(Event::Start(math)).map_err(to_err)?;

        write_nodes(&mut writer, &expr.nodes, expr.display.into(), false)?;
        if writer.met_attributes {
            let compact = CompactExpr::from_math_expr_after_validation(expr)?;
            return write_compact_limited_validated(
                &compact,
                config.function_intent,
                &config.output_limits(),
            );
        }

        writer
            .write_event(Event::End(BytesEnd::new("math")))
            .map_err(to_err)?;

        let buf = writer.target.into_inner().finish()?;
        let mut raw = String::from_utf8(buf)
            .map_err(|error| crate::Error::Unsupported(format!("invalid MathML UTF-8: {error}")))?;
        if config.function_intent {
            raw = fit_applications(raw);
        }
        if xml_chars::has_non_xml_char(&raw) {
            let limits = config.output_limits();
            limits.check_bytes(repaired_xml_len(&raw, &limits)?)?;
            Ok(xml_chars::replace_non_xml_chars(raw))
        } else {
            Ok(raw)
        }
    }

    fn write_compact_with_diagnostics(
        expr: &CompactExpr,
        config: &Config,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        write_limited_with_diagnostics(&prepared, config.function_intent, &config.output_limits())
    }

    fn write_compact(expr: &CompactExpr, config: &Config) -> Result<String> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        write_compact_limited_validated(&prepared, config.function_intent, &config.output_limits())
    }
}

impl MathmlWriter {
    /// Write compact MathML while enforcing a byte budget and cancellation.
    pub fn write_compact_with_limits(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<String> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        write_compact_limited_validated(&prepared, config.function_intent, limits)
    }

    /// Write compact MathML with diagnostics and output controls.
    pub fn write_compact_with_diagnostics_and_limits(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        write_limited_with_diagnostics(&prepared, config.function_intent, limits)
    }

    pub(crate) fn write_compact_with_limits_trusted(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<String> {
        let prepared = super::prepare_leading_scripts_trusted(expr, config)?;
        write_compact_limited_validated(&prepared, config.function_intent, limits)
    }

    pub(crate) fn write_compact_with_diagnostics_and_limits_trusted(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let prepared = super::prepare_leading_scripts_trusted(expr, config)?;
        write_limited_with_diagnostics(&prepared, config.function_intent, limits)
    }
    /// Fast internal bridge for expressions returned by a parser or checked
    /// conversion result. Public trait calls retain strict arena validation.
    pub(crate) fn write_compact_trusted(expr: &CompactExpr, config: &Config) -> Result<String> {
        super::validate_compact_trusted(expr, config)?;
        write_compact_limited_validated(expr, config.function_intent, &config.output_limits())
    }

    /// Write a compact expression with an explicit MathML output profile.
    ///
    /// The returned diagnostics include both ordinary AST-to-MathML loss and
    /// details removed by the standard profile.
    pub fn write_with_options(
        expr: &CompactExpr,
        config: &Config,
        options: &MathmlOptions,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        write_with_options_validated(
            &prepared,
            options,
            config.function_intent,
            &config.output_limits(),
        )
    }

    /// Trusted counterpart of [`Writer::write_compact_with_diagnostics`].
    pub(crate) fn write_compact_with_diagnostics_trusted(
        expr: &CompactExpr,
        config: &Config,
    ) -> Result<(String, Vec<Diagnostic>)> {
        super::validate_compact_trusted(expr, config)?;
        write_limited_with_diagnostics(expr, config.function_intent, &config.output_limits())
    }
}

/// Reported when [`Config::function_intent`] meets [`MathmlProfile::Standard`].
const STANDARD_IGNORES_INTENT: &str = "standard MathML profile writes MathML 3, which has no intent attribute; Config::function_intent was ignored";

pub(crate) fn write_with_options_validated(
    expr: &CompactExpr,
    options: &MathmlOptions,
    function_intent: bool,
    limits: &OutputLimits,
) -> Result<(String, Vec<Diagnostic>)> {
    if options.profile == MathmlProfile::Standard {
        // MathML 3 has no `intent` or `arg`: the standard profile promises
        // output its schema accepts, so it writes no function applications.
        let (output, mut diagnostics) = write_limited_with_diagnostics(expr, false, limits)?;
        if function_intent {
            // Metadata, like the private attributes the profile removes.
            diagnostics.push(Diagnostic {
                kind: DiagnosticKind::Info,
                message: STANDARD_IGNORES_INTENT.into(),
                span: None,
            });
        }
        let standardized = standardize_mathml(&output, limits)?;
        diagnostics.extend(standardized.diagnostics);
        return Ok((standardized.output, diagnostics));
    }
    write_limited_with_diagnostics(expr, function_intent, limits)
}

pub(crate) fn write_limited_with_diagnostics(
    prepared: &CompactExpr,
    function_intent: bool,
    limits: &OutputLimits,
) -> Result<(String, Vec<Diagnostic>)> {
    let (output, replaced) =
        write_compact_limited_validated_with_replacement(prepared, function_intent, limits)?;
    let mut diagnostics = super::collect_loss_diagnostics(prepared, mathml_loss)?;
    if replaced {
        diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Warning,
            message: xml_chars::REPLACED.into(),
            span: None,
        });
    }
    Ok((output, diagnostics))
}

pub(crate) fn write_compact_limited_validated(
    expr: &CompactExpr,
    function_intent: bool,
    limits: &OutputLimits,
) -> Result<String> {
    write_compact_limited_validated_with_replacement(expr, function_intent, limits)
        .map(|(output, _)| output)
}

fn write_compact_limited_validated_with_replacement(
    expr: &CompactExpr,
    function_intent: bool,
    limits: &OutputLimits,
) -> Result<(String, bool)> {
    let vertical = super::arrowvert_as_double_bar(expr);
    let expr = &*vertical;
    let mut buf = write_math_fast(expr, expr.arena.has_size_scale(), function_intent, limits);
    if buf.missed_size && !buf.stopped() {
        buf = write_math_fast(expr, true, function_intent, limits);
    }
    let invalid_glyph = buf.invalid_glyph;
    let mut raw = buf.target.finish()?;
    if function_intent {
        raw = fit_applications(raw);
    }
    let suspect = invalid_glyph || xml_chars::has_non_xml_char(expr.arena.string_storage());
    if suspect && xml_chars::has_non_xml_char(&raw) {
        let repaired_len = repaired_xml_len(&raw, limits)?;
        limits.check_bytes(repaired_len)?;
        let output = xml_chars::replace_non_xml_chars(raw);
        Ok((output, true))
    } else {
        Ok((raw, false))
    }
}

fn repaired_xml_len(raw: &str, limits: &OutputLimits) -> Result<usize> {
    let mut length = 0usize;
    for (index, ch) in raw.chars().enumerate() {
        if index & 4095 == 0 {
            limits.check_cancelled()?;
        }
        length = length.saturating_add(if xml_chars::is_xml_char(ch) {
            ch.len_utf8()
        } else {
            '\u{FFFD}'.len_utf8()
        });
    }
    Ok(length)
}

struct StandardizedMathml {
    output: String,
    diagnostics: Vec<Diagnostic>,
}

/// Remove private attributes and repair values outside MathML 3's color type.
/// Parsing the writer's own output through quick-xml keeps this cleanup tied
/// to XML syntax rather than to fragile string matching.
fn standardize_mathml(input: &str, limits: &OutputLimits) -> Result<StandardizedMathml> {
    let mut reader = quick_xml::Reader::from_str(input);
    reader.config_mut().trim_text(false);
    let mut writer = Writer::new(XmlBytes::new(input.len(), limits)?);
    let mut private = 0usize;
    let mut scriptlevel = 0usize;
    let mut colors = 0usize;
    let mut lost_alpha = false;
    let mut omitted_transparent = false;
    let mut wrapped_scriptlevel = Vec::new();
    loop {
        match reader.read_event().map_err(crate::error::Error::from)? {
            Event::Start(start) => {
                let (start, counts, wrapper) = standardize_start(&start)?;
                private += counts.private;
                scriptlevel += counts.scriptlevel;
                colors += counts.colors;
                lost_alpha |= counts.lost_alpha;
                omitted_transparent |= counts.omitted_transparent;
                if let Some(level) = wrapper.as_deref() {
                    let mut style = BytesStart::new("mstyle");
                    style.push_attribute(("scriptlevel", level));
                    writer.write_event(Event::Start(style)).map_err(to_err)?;
                }
                writer.write_event(Event::Start(start)).map_err(to_err)?;
                wrapped_scriptlevel.push(wrapper.is_some());
            },
            Event::Empty(start) => {
                let (start, counts, wrapper) = standardize_start(&start)?;
                private += counts.private;
                scriptlevel += counts.scriptlevel;
                colors += counts.colors;
                lost_alpha |= counts.lost_alpha;
                omitted_transparent |= counts.omitted_transparent;
                if let Some(level) = wrapper.as_deref() {
                    let mut style = BytesStart::new("mstyle");
                    style.push_attribute(("scriptlevel", level));
                    writer.write_event(Event::Start(style)).map_err(to_err)?;
                }
                writer.write_event(Event::Empty(start)).map_err(to_err)?;
                if wrapper.is_some() {
                    writer
                        .write_event(Event::End(BytesEnd::new("mstyle")))
                        .map_err(to_err)?;
                }
            },
            Event::Eof => break,
            Event::End(end) => {
                writer.write_event(Event::End(end)).map_err(to_err)?;
                if wrapped_scriptlevel.pop().unwrap_or(false) {
                    writer
                        .write_event(Event::End(BytesEnd::new("mstyle")))
                        .map_err(to_err)?;
                }
            },
            event => writer.write_event(event).map_err(to_err)?,
        }
    }
    let output = String::from_utf8(writer.into_inner().finish()?).map_err(|error| {
        crate::error::Error::Unsupported(format!("MathML output contained invalid UTF-8: {error}"))
    })?;
    let mut diagnostics = Vec::new();
    if private != 0 {
        diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Info,
            message: format!(
                "standard MathML profile removed {private} private round-trip attribute{}",
                if private == 1 { "" } else { "s" }
            ),
            span: None,
        });
    }
    if scriptlevel != 0 {
        diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Warning,
            message: format!(
                "standard MathML profile removed {scriptlevel} scriptlevel attribute{} from non-mstyle elements",
                if scriptlevel == 1 { "" } else { "s" }
            ),
            span: None,
        });
    }
    if lost_alpha {
        diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Warning,
            message:
                "MathML 3 color attributes cannot represent partial alpha; the RGB color was written as opaque"
                    .into(),
            span: None,
        });
    }
    if omitted_transparent {
        diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Warning,
            message: "MathML 3 foreground color cannot represent zero alpha; the transparent paint was omitted".into(),
            span: None,
        });
    }
    if colors != 0 {
        diagnostics.push(Diagnostic {
            kind: DiagnosticKind::Warning,
            message: format!(
                "standard MathML profile dropped {colors} unsupported color value{}",
                if colors == 1 { "" } else { "s" }
            ),
            span: None,
        });
    }
    Ok(StandardizedMathml {
        output,
        diagnostics,
    })
}

#[derive(Default)]
struct StandardizeCounts {
    private: usize,
    scriptlevel: usize,
    colors: usize,
    lost_alpha: bool,
    omitted_transparent: bool,
}

fn standardize_start(
    start: &quick_xml::events::BytesStart<'_>,
) -> Result<(
    quick_xml::events::BytesStart<'static>,
    StandardizeCounts,
    Option<String>,
)> {
    let name = start.local_name().into_inner();
    let mut output = quick_xml::events::BytesStart::new(name).into_owned();
    let mut counts = StandardizeCounts::default();
    let mut wrapper = None;
    for attr in start.attributes().with_checks(false) {
        let attr = attr.map_err(|error| crate::error::Error::Xml {
            message: error.to_string(),
        })?;
        let key = attr.key.into_inner();
        if key.starts_with("data-") {
            counts.private += 1;
            continue;
        }
        let value = attr
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|error| crate::error::Error::Xml {
                message: error.to_string(),
            })?;
        if key == "scriptlevel" {
            if name == "mtable" {
                if value.trim().parse::<i64>().is_ok() {
                    wrapper = Some(value.into_owned());
                } else {
                    counts.scriptlevel += 1;
                }
                continue;
            }
            if name != "mstyle" {
                counts.scriptlevel += 1;
                continue;
            }
        }
        if matches!(key, "mathcolor" | "mathbackground")
            && !is_mathml_color(&value)
            && !(key == "mathbackground"
                && (value.eq_ignore_ascii_case("transparent")
                    || value.eq_ignore_ascii_case("currentcolor")))
        {
            if let Some(color) = crate::css_colors::paint::concrete(&value) {
                if color.alpha == 0 {
                    if key == "mathbackground" {
                        output.push_attribute((key, "transparent"));
                    } else {
                        counts.omitted_transparent = true;
                    }
                    continue;
                }
                counts.lost_alpha |= color.alpha != 255;
                let canonical = crate::css_colors::rgb_to_hex(color.rgb());
                output.push_attribute((key, canonical.as_str()));
            } else {
                counts.colors += 1;
            }
            continue;
        }
        output.push_attribute((key, value.as_ref()));
    }
    Ok((output, counts, wrapper))
}

fn is_mathml_color(value: &str) -> bool {
    let value = value.trim_matches(|character| matches!(character, ' ' | '\t' | '\n' | '\r'));
    let hex = value.strip_prefix('#');
    if let Some(hex) = hex {
        return matches!(hex.len(), 3 | 6) && hex.bytes().all(|byte| byte.is_ascii_hexdigit());
    }
    matches!(
        value.to_ascii_lowercase().as_str(),
        "aqua"
            | "black"
            | "blue"
            | "fuchsia"
            | "gray"
            | "green"
            | "lime"
            | "maroon"
            | "navy"
            | "olive"
            | "purple"
            | "red"
            | "silver"
            | "teal"
            | "white"
            | "yellow"
    )
}

/// Sizes in points are seen against the size of ordinary text: say that on
/// the `<math>` tag, just written, when it is known.
#[cold]
fn write_base_size(buf: &mut XmlBuffer, expr: &CompactExpr) {
    buf.base_pt = crate::ast::attrs::base_size_pt(expr.meta.as_deref());
    if let Some(base) = expr.meta.as_deref().and_then(crate::ast::ExprMeta::base) {
        let tag = buf.len() - 1;
        buf.truncate(tag);
        buf.push_str(" mathsize=\"");
        buf.push_decimal(base, 1);
        buf.push_str("pt\">");
    }
}

/// The attributes that give an element a font size: where it is one of
/// MathType's logical sizes, with the size itself for the reader.
pub(crate) fn size_attributes(size: FontSize, base_pt: f64) -> String {
    let mut out = String::new();
    let points = |out: &mut String, points: f64| {
        use std::fmt::Write as _;
        // Thousandths of a point.
        let _ = write!(
            out,
            " mathsize=\"{}pt\"",
            (points * 1000.0).round() / 1000.0
        );
    };
    match size {
        FontSize::Points(size) => {
            out.push_str(" mathsize=\"");
            size.write_scaled_decimal(&mut out, 1);
            out.push_str("pt\"");
        },
        FontSize::Logical { level, delta_pt } => {
            let script_level = match level {
                TypeSize::Full => Some('0'),
                TypeSize::Sub => Some('1'),
                TypeSize::Sub2 => Some('2'),
                _ => None,
            };
            match script_level {
                Some(level) if delta_pt.num == 0 => {
                    out.push_str(" scriptlevel=\"");
                    out.push(level);
                    out.push('"');
                },
                _ => points(&mut out, size.scale(base_pt) * base_pt),
            }
            out.push(' ');
            out.push_str(SIZE_ATTRIBUTE);
            out.push_str("=\"");
            out.push_str(logical_size_name(level));
            if delta_pt.num != 0 {
                if delta_pt.num > 0 {
                    out.push('+');
                }
                delta_pt.write_scaled_decimal(&mut out, 1);
            }
            out.push('"');
        },
    }
    out
}

/// A MathType logical size, with the points added to it (`sub+2`).
pub(crate) const SIZE_ATTRIBUTE: &str = "data-mathema-size";

/// Space on each side of a fill-only TeX box, in the local math font.
pub(crate) const COLORBOX_PADDING: &str = "padding: 0.3em";

pub(crate) const LOGICAL_SIZES: [(TypeSize, &str); 7] = [
    (TypeSize::Full, "full"),
    (TypeSize::Sub, "sub"),
    (TypeSize::Sub2, "sub2"),
    (TypeSize::Sym, "sym"),
    (TypeSize::SubSym, "subsym"),
    (TypeSize::User1, "user1"),
    (TypeSize::User2, "user2"),
];

fn logical_size_name(level: TypeSize) -> &'static str {
    LOGICAL_SIZES
        .iter()
        .find(|(size, _)| *size == level)
        .map_or("full", |(_, name)| name)
}

/// Write a node with a font size: on its own tag when it is one token that
/// may have it, else on an `mstyle` around it.
#[cold]
#[inline(never)]
fn write_attributed_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    id: NodeId,
    single_argument: bool,
    display_style: MathStyle,
) {
    let start = buf.len();
    write_sized(buf, arena, id, display_style, |buf| {
        write_bare_node_fast(buf, arena, id, single_argument, display_style);
    });
    if arena.attrs(id).is_some_and(|attrs| attrs.stretchy) {
        stretch_sign(buf, start);
    }
}

/// Make the first token written from byte `start` an `<mo>` that stretches,
/// as its author had it: a sign written as an `<mi>` (a bar, an ordinary
/// slash) becomes an `<mo>` again, which reads back as the same sign.
#[cold]
#[inline(never)]
fn stretch_sign(buf: &mut XmlBuffer, start: usize) {
    let written = &buf.bytes()[start..];
    let Some(tag) = written
        .windows(4)
        .position(|window| matches!(window, [b'<', b'm', b'i' | b'o', b' ' | b'>']))
    else {
        return;
    };
    if written[tag + 2] == b'i' {
        let Some(close) = written[tag..]
            .windows(5)
            .position(|window| window == b"</mi>")
        else {
            return;
        };
        let close = start + tag + close;
        let _ = buf.replace(close..close + 5, "</mo>");
        let open = start + tag;
        let _ = buf.replace(open..open + 3, "<mo stretchy=\"true\"");
        return;
    }
    let end = written[tag..]
        .iter()
        .position(|&byte| byte == b'>')
        .map_or(written.len(), |end| tag + end);
    let open = &written[tag..end];
    const FIXED: &[u8] = b" stretchy=\"false\"";
    if let Some(at) = open.windows(FIXED.len()).position(|window| window == FIXED) {
        let at = start + tag + at;
        let _ = buf.replace(at..at + FIXED.len(), " stretchy=\"true\"");
    } else if !open.windows(9).any(|window| window == b"stretchy=") {
        let _ = buf.insert(start + tag + "<mo".len(), " stretchy=\"true\"");
    }
}

/// Give the `<mo>` that `write` writes for a node's sign the sign's size.
#[inline(always)]
fn write_sign(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    id: NodeId,
    write: impl FnOnce(&mut XmlBuffer),
) {
    let start = buf.len();
    write(buf);
    if arena.has_attrs() {
        size_sign(buf, arena, id, start);
    }
}

#[cold]
#[inline(never)]
fn size_sign(buf: &mut XmlBuffer, arena: &AstArena, id: NodeId, start: usize) {
    if let Some(size) = arena.attrs(id).and_then(|attrs| attrs.glyph_size) {
        let points = (size.scale(buf.base_pt) * buf.base_pt * 1000.0).round() / 1000.0;
        buf.insert_str(start + "<mo".len(), &format!(" mathsize=\"{points}pt\""));
    }
}

/// Give what `write` writes for a node the node's size.
fn write_sized(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    id: NodeId,
    display_style: MathStyle,
    write: impl FnOnce(&mut XmlBuffer),
) {
    let Some(size) = arena.attrs(id).and_then(|attrs| attrs.size) else {
        return write(buf);
    };
    let start = buf.len();
    let outer = buf.size_per_mille;
    let level = [1.0, 0.7, 0.5][display_style.size_class().min(2)];
    let scale = size.scale(buf.base_pt) / level * 1000.0;
    buf.size_per_mille = scale.round().clamp(1.0, f64::from(u16::MAX)) as u16;
    write(buf);
    buf.size_per_mille = outer;
    if buf.len() == start {
        return;
    }
    let attributes = size_attributes(size, buf.base_pt);
    // A delimiter keeps its tag plain: the reader tells fences by theirs.
    let is_token = match *arena.node(id) {
        CompactNode::Symbol(kind, _) => !matches!(
            kind,
            SymbolKind::Open | SymbolKind::Close | SymbolKind::Fence
        ),
        CompactNode::Number(_)
        | CompactNode::Identifier(_)
        | CompactNode::Operator { .. }
        | CompactNode::Text(..)
        | CompactNode::Space(_) => true,
        _ => false,
    };
    let tag_len = is_token
        .then(|| token_tag_len(&buf[start..]))
        .flatten()
        .filter(|_| !attributes.starts_with(" scriptlevel"));
    match tag_len {
        Some(len) => buf.insert_str(start + len, &attributes),
        None => {
            buf.insert_str(start, &format!("<mstyle{attributes}>"));
            buf.push_str("</mstyle>");
        },
    }
}

/// The length of the opening tag's name when `element` is one token element.
fn token_tag_len(element: &str) -> Option<usize> {
    let name = element
        .strip_prefix('<')?
        .split(|c: char| !c.is_ascii_alphanumeric())
        .next()?;
    if !matches!(name, "mi" | "mn" | "mo" | "mtext" | "mspace") {
        return None;
    }
    // Its own two tags: no more of a longer one is gone through.
    let one = element.match_indices('<').nth(2).is_none() && !element.contains(" mathsize=");
    one.then_some(name.len() + 1)
}

fn write_math_fast(
    expr: &CompactExpr,
    has_sizes: bool,
    function_intent: bool,
    limits: &OutputLimits,
) -> XmlBuffer {
    let arena = &expr.arena;
    let mut buf = MathOutput::new(OutputBuffer::new(512, limits.clone()));
    buf.has_sizes = has_sizes;
    buf.function_intent = function_intent;

    if expr.display == DisplayStyle::Block {
        buf.push_str("<math xmlns=\"http://www.w3.org/1998/Math/MathML\" display=\"block\">");
    } else {
        buf.push_str("<math xmlns=\"http://www.w3.org/1998/Math/MathML\" display=\"inline\">");
    }
    if !buf.stopped() && (arena.has_attrs() || expr.meta.is_some()) {
        write_base_size(&mut buf, expr);
    }

    write_nodes_fast(
        &mut buf,
        arena,
        arena.children(expr.roots),
        expr.display.into(),
        false,
    );

    buf.push_str("</math>");
    buf
}

/// MathML Core needs the upright variant on individual identifiers. Keep
/// the operator-name font in scope through fractions, accents and scripts.
struct MathOutput<T> {
    target: T,
    operator_font: Option<TextStyle>,
    /// Where the last function name, or its scripts, starts.
    function_at: usize,
    /// The style of the `mstyle` around, which a letter spells itself where
    /// that of the `mstyle` is not enough.
    letter_style: Option<TextStyle>,
    /// The size of ordinary text in points.
    base_pt: f64,
    /// Text size in force from enclosing `mathsize`, in thousandths of the
    /// normal size. MathML sizes are relative to it, TeX's are not.
    size_per_mille: u16,
    /// Whether the expression holds any size declaration, so that the rows
    /// of one that does not skip the size handling. Set by the arena writer
    /// only; the heap writer looks at each row.
    has_sizes: bool,
    /// Whether a function and its argument are marked with `intent`
    /// ([`Config::function_intent`](crate::Config::function_intent)).
    function_intent: bool,
    /// Whether the heap writer met a node with attributes: the expression is
    /// then written from the compact representation, whose writer looks at
    /// nodes rather than at what carries their attributes.
    met_attributes: bool,
    /// Whether a size declaration was met with `has_sizes` unset.
    missed_size: bool,
    /// An emitted glyph stored directly on a compact node is invalid in XML.
    invalid_glyph: bool,
}

impl<T> MathOutput<T> {
    fn new(target: T) -> Self {
        Self {
            target,
            operator_font: None,
            function_at: 0,
            letter_style: None,
            base_pt: f64::from(crate::ast::attrs::DEFAULT_BASE_SIZE_PT),
            size_per_mille: 1000,
            has_sizes: false,
            function_intent: false,
            missed_size: false,
            invalid_glyph: false,
            met_attributes: false,
        }
    }
    /// A space's width in ems of the current font. Only a physical length is
    /// unaffected by the text size in force.
    fn space_width(
        &self,
        width: Rational,
        basis: Option<SpaceBasis>,
        style: MathStyle,
    ) -> Rational {
        let width = crate::ast::style::local_space_width(width, basis, style);
        if basis == Some(SpaceBasis::Physical) && self.size_per_mille != 1000 {
            width.scaled_by(1000, u32::from(self.size_per_mille))
        } else {
            width
        }
    }

    /// Whether no font is in force.
    fn plain_font(&self) -> bool {
        self.letter_style.is_none() && self.operator_font.is_none()
    }

    fn with_operator_font<R>(
        &mut self,
        font: Option<TextStyle>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let previous = std::mem::replace(&mut self.operator_font, font);
        let result = f(self);
        self.operator_font = previous;
        result
    }

    /// Write what is in a style.
    fn with_letter_style<R>(&mut self, style: TextStyle, write: impl FnOnce(&mut Self) -> R) -> R {
        let previous = self.letter_style.replace(style);
        let result = write(self);
        self.letter_style = previous;
        result
    }
}

impl MathOutput<OutputBuffer> {
    fn push_decimal(&mut self, value: Rational, multiplier: u32) {
        if !self.stopped() {
            let mut decimal = String::new();
            value.write_scaled_decimal(&mut decimal, multiplier);
            self.push_str(&decimal);
        }
    }
}

impl std::fmt::Write for MathOutput<OutputBuffer> {
    fn write_str(&mut self, value: &str) -> std::fmt::Result {
        self.push_str(value);
        if self.stopped() {
            Err(std::fmt::Error)
        } else {
            Ok(())
        }
    }
}

impl<T> std::ops::Deref for MathOutput<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.target
    }
}

impl<T> std::ops::DerefMut for MathOutput<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.target
    }
}

type XmlWriter = MathOutput<Writer<XmlBytes>>;
type XmlBuffer = MathOutput<OutputBuffer>;

fn math_style_attrs(style: MathStyle) -> (&'static str, &'static str) {
    let depth = match style.size_class() {
        0 => "0",
        1 => "1",
        _ => "2",
    };
    (if style.is_display() { "true" } else { "false" }, depth)
}

fn start_math_style(w: &mut XmlWriter, style: MathStyle) -> Result<()> {
    open_math_style(w, math_style_attrs(style))
}

fn open_math_style(w: &mut XmlWriter, (display, depth): (&str, &str)) -> Result<()> {
    let mut tag = BytesStart::new("mstyle");
    tag.push_attribute(("displaystyle", display));
    tag.push_attribute(("scriptlevel", depth));
    w.write_event(Event::Start(tag)).map_err(to_err)?;
    Ok(())
}

fn start_math_style_fast(buf: &mut XmlBuffer, style: MathStyle) {
    open_math_style_fast(buf, math_style_attrs(style));
}

fn open_math_style_fast(buf: &mut XmlBuffer, (display, depth): (&str, &str)) {
    buf.push_str("<mstyle displaystyle=\"");
    buf.push_str(display);
    buf.push_str("\" scriptlevel=\"");
    buf.push_str(depth);
    buf.push_str("\">");
}

fn marker_attrs(marker: u8) -> (&'static str, &'static str) {
    let (display, level) = math_style_attrs(MathStyle::from_switch(marker));
    (
        if MathStyle::marker_is_display(marker) {
            "true"
        } else {
            display
        },
        level,
    )
}

fn start_math_style_marker(w: &mut XmlWriter, marker: u8) -> Result<MathStyle> {
    open_math_style(w, marker_attrs(marker))?;
    Ok(MathStyle::branch_from_switch(marker))
}

fn start_math_style_marker_fast(buf: &mut XmlBuffer, marker: u8) -> MathStyle {
    open_math_style_fast(buf, marker_attrs(marker));
    MathStyle::branch_from_switch(marker)
}

/// The round-trip marker of a table that adds `\jot` between its rows
/// (`aligned`, `gathered`, `cases` and the like), so that it reads back with
/// the same row spacing. The standard profile removes it with the other
/// private attributes.
pub(crate) const JOT_ATTR: &str = "data-mathema-jot";

/// If every cell starts in the same style, a nested table can keep its
/// inherited size. Aligned environments retain display layout at that size.
fn inherited_table_marker(
    style: MathStyle,
    add_jot: bool,
    all_start_with: impl Fn(u8) -> bool,
) -> Option<u8> {
    let depth = style.size_class();
    if depth == 0 {
        return None;
    }
    if add_jot && all_start_with(0) {
        return Some(0);
    }
    let display_marker = if depth == 1 {
        MathStyle::DISPLAY_AT_SCRIPT
    } else {
        MathStyle::DISPLAY_AT_SCRIPTSCRIPT
    };
    if all_start_with(display_marker) {
        return Some(display_marker);
    }
    let marker = (depth + 1) as u8;
    all_start_with(marker).then_some(marker)
}

/// What one node of a row means to the declarations around it.
#[derive(Clone, Copy)]
enum RowItem {
    /// A math-style switch (`\scriptstyle`), in force to the end of its row.
    Style(u8),
    /// A text-size switch (`\large`), likewise.
    Size(u8),
    /// A line break.
    Break,
    /// A binary operator or relation, whose spacing depends on what precedes
    /// and follows it.
    Infix,
    Other,
}

fn row_item(node: &MathNode) -> RowItem {
    match node {
        MathNode::StyleSwitch(value) => RowItem::Style(*value),
        MathNode::SizeSwitch(value) => RowItem::Size(*value),
        MathNode::LineBreak => RowItem::Break,
        MathNode::Symbol(SymbolKind::BinaryOp | SymbolKind::Relation, _) => RowItem::Infix,
        _ => RowItem::Other,
    }
}

fn row_item_fast(arena: &AstArena, id: NodeId) -> RowItem {
    match *arena.node(id) {
        CompactNode::StyleSwitch(value) => RowItem::Style(value),
        CompactNode::SizeScale(value) => RowItem::Size(value),
        CompactNode::Newline => RowItem::Break,
        CompactNode::Symbol(SymbolKind::BinaryOp | SymbolKind::Relation, _) => RowItem::Infix,
        _ => RowItem::Other,
    }
}

/// The size of a `\tiny` … `\Huge` declaration. Like the LaTeX writer, read
/// an index past the last one as `\Huge`.
fn size_per_mille(scale: u8) -> u16 {
    let sizes = crate::ast::SIZE_SCALE_PER_MILLE;
    sizes[usize::from(scale).min(sizes.len() - 1)]
}

/// The `mathsize` percentage that takes the size `from` to the size `to`:
/// `120%` for `\large` at the normal size.
fn mathsize_percent(from: u16, to: u16) -> String {
    use std::fmt::Write as _;
    // Thousandths of a percent, rounded.
    let (to, from) = (u32::from(to), u32::from(from));
    let thousandths = (to * 100_000 + from / 2) / from;
    let mut value = String::new();
    let _ = write!(value, "{}.{:03}", thousandths / 1000, thousandths % 1000);
    let trimmed = value.trim_end_matches('0').trim_end_matches('.').len();
    value.truncate(trimmed);
    value.push('%');
    value
}

/// The writer operations a sized row needs of either output.
trait RowOutput {
    fn open_mstyle(&mut self, style: Option<u8>, size: Option<&str>) -> Result<()>;
    fn open_mrow(&mut self) -> Result<()>;
    fn close(&mut self, tag: &str) -> Result<()>;
    fn written(&self) -> usize;
    /// Where the last function name, or its scripts, starts.
    fn function_at(&self) -> usize;
    fn bytes(&self) -> &[u8];
    fn replace(&mut self, range: std::ops::Range<usize>, text: &str) -> Result<()>;
    fn insert(&mut self, at: usize, text: &str) -> Result<()> {
        self.replace(at..at, text)
    }
    /// Give the `<mo>` starting at byte `at` the infix form, which an
    /// operator at the edge of an `mstyle` otherwise does not have.
    fn force_infix(&mut self, at: usize) -> Result<()> {
        if let Some(offset) = infix_insertion(&self.bytes()[at..]) {
            self.insert(at + offset, INFIX_FORM)?;
        }
        Ok(())
    }
    /// Remove a space, `lspace` or `rspace`, of the `<mo>` written from
    /// byte `at`.
    fn remove_space(&mut self, at: usize, name: SpaceSide) -> Result<()> {
        let written = &self.bytes()[at..];
        let Some(tag) = written
            .starts_with(b"<mo")
            .then(|| written.iter().position(|&byte| byte == b'>'))
            .flatten()
        else {
            return Ok(());
        };
        let (spaced, zero) = match name {
            SpaceSide::Left => (" lspace=\"0.2778em\"", " lspace=\"0em\""),
            SpaceSide::Right => (" rspace=\"0.2778em\"", " rspace=\"0em\""),
        };
        let found = written[..tag]
            .windows(spaced.len())
            .position(|window| window == spaced.as_bytes());
        if let Some(found) = found {
            let value = at + found + spaced.len() - THICK_SPACE.len() - 1;
            self.replace(value..value + THICK_SPACE.len(), "0em")
        } else {
            self.insert(at + "<mo".len(), zero)
        }
    }
    /// Put thin spaces beside the element written from byte `at`.
    fn space_around(&mut self, at: usize, before: bool, after: bool) -> Result<()> {
        let style = match (before, after) {
            (true, true) => " style=\"margin-inline:0.1667em\"",
            (true, false) => " style=\"margin-inline-start:0.1667em\"",
            (false, true) => " style=\"margin-inline-end:0.1667em\"",
            (false, false) => return Ok(()),
        };
        // Nothing is written once the output stops at its limit.
        let Some(tag) = self.bytes().get(at + 1..) else {
            return Ok(());
        };
        let name = tag
            .iter()
            .take_while(|byte| byte.is_ascii_alphabetic())
            .count();
        self.insert(at + 1 + name, style)
    }
}

/// Which space of an operator.
#[derive(Clone, Copy)]
enum SpaceSide {
    Left,
    Right,
}

/// Where to insert ` form="infix"` in output starting with an `<mo>` that
/// has no form of its own.
fn infix_insertion(element: &[u8]) -> Option<usize> {
    let tag = element.strip_prefix(b"<mo")?;
    let end = tag.iter().position(|&byte| byte == b'>')?;
    let attributes = &tag[..end];
    let plain = attributes.is_empty()
        || attributes.starts_with(b" ") && !attributes.windows(6).any(|window| window == b" form=");
    plain.then_some(b"<mo".len())
}

const INFIX_FORM: &str = " form=\"infix\"";

impl RowOutput for XmlBuffer {
    fn open_mstyle(&mut self, style: Option<u8>, size: Option<&str>) -> Result<()> {
        self.push_str("<mstyle");
        if let Some(marker) = style {
            let (display, depth) = marker_attrs(marker);
            self.push_str(" displaystyle=\"");
            self.push_str(display);
            self.push_str("\" scriptlevel=\"");
            self.push_str(depth);
            self.push('"');
        }
        if let Some(size) = size {
            self.push_str(" mathsize=\"");
            self.push_str(size);
            self.push('"');
        }
        self.push('>');
        Ok(())
    }
    fn open_mrow(&mut self) -> Result<()> {
        self.push_str("<mrow>");
        Ok(())
    }
    fn close(&mut self, tag: &str) -> Result<()> {
        close_tag(self, tag);
        Ok(())
    }
    fn written(&self) -> usize {
        self.len()
    }
    fn function_at(&self) -> usize {
        self.function_at
    }
    fn bytes(&self) -> &[u8] {
        self.as_bytes()
    }
    fn replace(&mut self, range: std::ops::Range<usize>, text: &str) -> Result<()> {
        self.target.replace_range(range, text);
        Ok(())
    }
}

impl RowOutput for XmlWriter {
    fn open_mstyle(&mut self, style: Option<u8>, size: Option<&str>) -> Result<()> {
        let mut tag = BytesStart::new("mstyle");
        if let Some(marker) = style {
            let (display, depth) = marker_attrs(marker);
            tag.push_attribute(("displaystyle", display));
            tag.push_attribute(("scriptlevel", depth));
        }
        if let Some(size) = size {
            tag.push_attribute(("mathsize", size));
        }
        self.write_event(Event::Start(tag)).map_err(to_err)
    }
    fn open_mrow(&mut self) -> Result<()> {
        self.write_event(Event::Start(BytesStart::new("mrow")))
            .map_err(to_err)
    }
    fn close(&mut self, tag: &str) -> Result<()> {
        self.write_event(Event::End(BytesEnd::new(tag)))
            .map_err(to_err)
    }
    fn written(&self) -> usize {
        self.get_ref().bytes.len()
    }
    fn function_at(&self) -> usize {
        self.function_at
    }
    fn bytes(&self) -> &[u8] {
        &self.get_ref().bytes
    }
    fn replace(&mut self, range: std::ops::Range<usize>, text: &str) -> Result<()> {
        self.get_mut().replace_bytes(range, text.as_bytes())
    }
}

fn item_size(item: RowItem) -> Option<u8> {
    match item {
        RowItem::Size(value) => Some(value),
        _ => None,
    }
}

/// A part of a sized row: nodes under the same declarations, or a line break
/// between them.
struct SizedRun<'a, T> {
    /// Where in the row it starts.
    start: usize,
    /// The style switch in force, and which switch of the row it is.
    style: Option<(usize, u8)>,
    size: Option<u8>,
    nodes: &'a [T],
    is_break: bool,
}

/// Write a row holding size declarations. The nodes under one style are an
/// `mstyle`, as in any row, with an `mstyle` in it for each run of one size;
/// a line break under a size is written between those. `carried` is the size
/// in force where the row starts, and is set to the one in force at its end:
/// a size, unlike a style, lasts across a `\middle`.
///
/// The reader takes an `mstyle` that only has a size for a run of the row
/// around it, so that operators beside it keep their spacing; a row of its
/// own has an `mrow` unless it is all under one style.
#[cold]
#[allow(clippy::too_many_arguments)]
fn write_sized_sequence<T, W>(
    w: &mut MathOutput<W>,
    nodes: &[T],
    inherited: MathStyle,
    explicit_row: bool,
    carried: &mut Option<u8>,
    classify: impl Fn(&T) -> RowItem,
    spaced: impl Fn(&T) -> bool,
    beside: impl Fn(&T) -> Beside,
    applies: impl Fn(&[T], usize, (bool, bool)) -> bool,
    transparent: impl Fn(&T) -> bool,
    emit: impl Fn(&mut MathOutput<W>, &T, MathStyle) -> Result<()>,
) -> Result<()>
where
    MathOutput<W>: RowOutput,
{
    let mut runs: Vec<SizedRun<'_, T>> = Vec::new();
    let (mut style, mut size) = (None, *carried);
    let mut start = 0;
    for (index, node) in nodes.iter().enumerate() {
        let item = classify(node);
        // A repeated size does not end a run.
        if start < index && size.is_some() && item_size(item) == size {
            continue;
        }
        let is_break = size.is_some() && matches!(item, RowItem::Break);
        if !is_break && !matches!(item, RowItem::Style(_) | RowItem::Size(_)) {
            continue;
        }
        if start < index {
            runs.push(SizedRun {
                start,
                style,
                size,
                nodes: &nodes[start..index],
                is_break: false,
            });
        }
        match item {
            RowItem::Style(value) => style = Some((index, value)),
            RowItem::Size(value) => size = Some(value),
            _ => runs.push(SizedRun {
                start: index,
                style,
                size,
                nodes: &nodes[index..=index],
                is_break: true,
            }),
        }
        start = index + 1;
    }
    if start < nodes.len() {
        runs.push(SizedRun {
            start,
            style,
            size,
            nodes: &nodes[start..],
            is_break: false,
        });
    }
    *carried = size;

    let one_style = match runs.as_slice() {
        [first, rest @ ..] => {
            first.style.is_some() && rest.iter().all(|run| run.style == first.style)
        },
        [] => false,
    };
    let grouped = explicit_row && !one_style;
    if grouped {
        w.open_mrow()?;
    }
    let outer = w.size_per_mille;
    let mut open_style = None;
    for (index, run) in runs.iter().enumerate() {
        if run.style != open_style {
            if open_style.is_some() {
                w.close("mstyle")?;
            }
            if let Some((_, marker)) = run.style {
                w.open_mstyle(Some(marker), None)?;
            }
            open_style = run.style;
        }
        let active = run.style.map_or(inherited, |(_, marker)| {
            MathStyle::branch_from_switch(marker)
        });
        // A size the context already has needs no `mstyle`.
        let size = run.size.map_or(outer, size_per_mille);
        let sized = !run.is_break && size != outer;
        if sized {
            w.open_mstyle(None, Some(&mathsize_percent(outer, size)))?;
        }
        w.size_per_mille = size;
        // Whether the run meets another node of its line at that edge.
        let adjoins = |other: Option<&SizedRun<'_, T>>, node: fn(&[T]) -> Option<&T>| {
            other.is_some_and(|other| {
                // A style after it is an element beside it.
                (run.style.is_none() || other.style == run.style)
                    && node(other.nodes)
                        .is_some_and(|node| !matches!(classify(node), RowItem::Break))
            })
        };
        let leads = sized && adjoins(index.checked_sub(1).map(|index| &runs[index]), <[T]>::last);
        let trails = sized && adjoins(runs.get(index + 1), <[T]>::first);
        // As the MathML reader sees the row: a run in a style is in an
        // `mstyle` of its own with the runs beside it in that style (a size
        // `mstyle` is read back into its row), while the runs before any
        // style are in the row with all that follows.
        let edges = (
            index > 0 && runs[index - 1].style == run.style,
            runs.get(index + 1)
                .is_some_and(|next| next.style == run.style || run.style.is_none()),
        );
        let mut applied = None;
        for (position, node) in run.nodes.iter().enumerate() {
            let at = w.written();
            emit(w, node, active)?;
            if spaced(node) {
                space_function(w, at, nodes, run.start + position, &beside)?;
            }
            let edge = position == 0 && leads || position + 1 == run.nodes.len() && trails;
            if edge && matches!(classify(node), RowItem::Infix) {
                w.force_infix(at)?;
            }
            if matches!(classify(node), RowItem::Size(_) | RowItem::Style(_)) || transparent(node) {
                // Nothing is written for it: the argument is still to come.
            } else if let Some(head) = applied.take() {
                mark_application(w, head, at)?;
            } else if applies(run.nodes, position, edges) {
                applied = Some(at);
            }
        }
        w.size_per_mille = outer;
        if sized {
            w.close("mstyle")?;
        }
    }
    if open_style.is_some() {
        w.close("mstyle")?;
    }
    if grouped {
        w.close("mrow")?;
    }
    Ok(())
}

/// Consecutive declarations replace one another and a trailing declaration
/// contributes no content. Keep the runs borrowed from their original row.
fn style_runs<T>(
    mut nodes: &[T],
    switch: impl Fn(&T) -> Option<u8>,
) -> impl Iterator<Item = (Option<u8>, &[T])> {
    let mut style = None;
    std::iter::from_fn(move || {
        while let Some((node, rest)) = nodes.split_first()
            && let Some(value) = switch(node)
        {
            style = Some(value);
            nodes = rest;
        }
        let (_, tail) = nodes.split_first()?;
        let n = 1 + tail
            .iter()
            .position(|node| switch(node).is_some())
            .unwrap_or(tail.len());
        let (run, rest) = nodes.split_at(n);
        nodes = rest;
        Some((style, run))
    })
}

/// A single styled run supplies its own grouping via mstyle. All other
/// explicit rows still need mrow, especially in fixed-arity elements.
fn needs_mrow<T>(nodes: &[T], switch: impl Fn(&T) -> Option<u8>) -> bool {
    let mut iter = nodes.iter();
    if !iter.next().is_some_and(|node| switch(node).is_some()) {
        return true;
    }
    if !iter.any(|node| switch(node).is_none()) {
        return true;
    }
    iter.any(|node| switch(node).is_some())
}

#[allow(clippy::too_many_arguments)]
fn write_sequence<T>(
    w: &mut XmlWriter,
    nodes: &[T],
    inherited: MathStyle,
    explicit_row: bool,
    carried: &mut Option<u8>,
    classify: impl Fn(&T) -> RowItem,
    spaced: impl Fn(&T) -> bool,
    beside: impl Fn(&T) -> Beside,
    applied: impl Fn(&T) -> Applied,
    emit: impl Fn(&mut XmlWriter, &T, MathStyle) -> Result<()>,
) -> Result<()> {
    let function_intent = w.function_intent;
    if carried.is_some()
        || nodes
            .iter()
            .any(|node| matches!(classify(node), RowItem::Size(_)))
    {
        write_sized_sequence(
            w,
            nodes,
            inherited,
            explicit_row,
            carried,
            classify,
            spaced,
            beside,
            |run, index, edges| function_intent && is_applied_function(run, index, edges, &applied),
            |node| function_intent && applied(node) == Applied::Switch,
            |w, node, style| emit(w, node, style),
        )?;
        return Ok(());
    }
    let switch = |node: &T| match classify(node) {
        RowItem::Style(value) => Some(value),
        _ => None,
    };
    let grouped = explicit_row && needs_mrow(nodes, switch);
    if grouped {
        w.write_event(Event::Start(BytesStart::new("mrow")))
            .map_err(to_err)?;
    }
    for (style, run) in style_runs(nodes, switch) {
        let active_style = if let Some(marker) = style {
            start_math_style_marker(w, marker)?
        } else {
            inherited
        };
        // The function whose argument is being written, and where it starts.
        let mut application = None;
        let edges = if function_intent {
            run_edges(nodes, run, style.is_some(), switch)
        } else {
            (false, false)
        };
        for (index, node) in run.iter().enumerate() {
            let at = w.written();
            emit(w, node, active_style)?;
            if spaced(node) {
                space_function(w, at, run, index, &beside)?;
            }
            if function_intent && applied(node) != Applied::Switch {
                if let Some(head) = application.take() {
                    mark_application(w, head, at)?;
                } else if is_applied_function(run, index, edges, &applied) {
                    application = Some(at);
                }
            }
        }
        if style.is_some() {
            w.write_event(Event::End(BytesEnd::new("mstyle")))
                .map_err(to_err)?;
        }
    }
    if grouped {
        w.write_event(Event::End(BytesEnd::new("mrow")))
            .map_err(to_err)?;
    }
    Ok(())
}

fn write_nodes(
    w: &mut XmlWriter,
    nodes: &[MathNode],
    inherited: MathStyle,
    explicit_row: bool,
) -> Result<()> {
    write_sequence(
        w,
        nodes,
        inherited,
        explicit_row,
        &mut None,
        row_item,
        may_be_spaced,
        beside,
        applied_heap,
        write_node,
    )
}

#[inline(always)]
fn write_nodes_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    nodes: &[NodeId],
    inherited: MathStyle,
    explicit_row: bool,
) {
    if buf.stopped() {
        return;
    }
    if buf.has_sizes {
        return write_sized_nodes_fast(buf, arena, nodes, inherited, explicit_row);
    }
    write_style_sequence_fast(buf, arena, nodes, inherited, explicit_row, write_node_fast);
}

#[cold]
#[inline(never)]
fn write_sized_nodes_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    nodes: &[NodeId],
    inherited: MathStyle,
    explicit_row: bool,
) {
    write_sized_fast(
        buf,
        arena,
        nodes,
        inherited,
        explicit_row,
        &mut None,
        write_node_fast,
    );
}

#[cold]
fn write_sized_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    nodes: &[NodeId],
    inherited: MathStyle,
    explicit_row: bool,
    carried: &mut Option<u8>,
    emit: impl Fn(&mut XmlBuffer, &AstArena, NodeId, MathStyle),
) {
    let function_intent = buf.function_intent;
    let written = write_sized_sequence(
        buf,
        nodes,
        inherited,
        explicit_row,
        carried,
        |&id| row_item_fast(arena, id),
        |&id| may_be_spaced_fast(arena, id),
        |&id| beside_fast(arena, id),
        |run, index, edges| {
            function_intent && is_applied_function(run, index, edges, |&id| applied_fast(arena, id))
        },
        |&id| function_intent && applied_fast(arena, id) == Applied::Switch,
        |buf, &id, style| {
            emit(buf, arena, id, style);
            Ok(())
        },
    );
    debug_assert!(written.is_ok(), "writing to a string cannot fail");
}

#[inline(always)]
fn write_style_sequence_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    nodes: &[NodeId],
    inherited: MathStyle,
    explicit_row: bool,
    emit: impl Fn(&mut XmlBuffer, &AstArena, NodeId, MathStyle),
) {
    let switch = |&id: &NodeId| {
        if let CompactNode::StyleSwitch(value) = *arena.node(id) {
            Some(value)
        } else {
            None
        }
    };
    let grouped = explicit_row && needs_mrow(nodes, switch);
    if grouped {
        open_tag(buf, "mrow");
    }
    // Read once: `emit` may change the buffer, but never this.
    let function_intent = buf.function_intent;
    for (style, run) in style_runs(nodes, switch) {
        let active_style = if let Some(marker) = style {
            start_math_style_marker_fast(buf, marker)
        } else {
            inherited
        };
        // The function whose argument is being written, and where it starts.
        let mut applied = None;
        let edges = if function_intent {
            run_edges(nodes, run, style.is_some(), switch)
        } else {
            (false, false)
        };
        for (index, &id) in run.iter().enumerate() {
            if buf.stopped() {
                return;
            }
            let at = buf.len();
            emit(buf, arena, id, active_style);
            if run.len() > 1 && is_spaced_by_neighbors(arena, run, index) {
                // The buffer records its own failure.
                let _ = space_function(buf, at, run, index, |&id| beside_fast(arena, id));
            }
            if function_intent {
                note_application_fast(buf, arena, run, index, edges, at, &mut applied);
            }
        }
        if style.is_some() {
            close_tag(buf, "mstyle");
        }
    }
    if grouped {
        close_tag(buf, "mrow");
    }
}

/// After the node at `index` of `run` is written from `at`: mark the
/// application it is the argument of, or note that it is a function whose
/// argument comes next. Out of line, so that a row loop without the option
/// stays as it was.
#[inline(never)]
fn note_application_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    run: &[NodeId],
    index: usize,
    edges: (bool, bool),
    at: usize,
    applied: &mut Option<usize>,
) {
    if applied_fast(arena, run[index]) == Applied::Switch {
        // The argument is still to come.
    } else if let Some(head) = applied.take() {
        let _ = mark_application(buf, head, at);
    } else if is_applied_function(run, index, edges, |&id| applied_fast(arena, id)) {
        *applied = Some(at);
    }
}

fn write_node(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    write_node_in(w, node, false, display_style)
}

/// An n-ary operator with its limits, without its n-aryand.
fn write_nary_head(
    w: &mut XmlWriter,
    op: char,
    sub: Option<&MathNode>,
    sup: Option<&MathNode>,
    limits: LimitStyle,
    display_style: MathStyle,
) -> Result<()> {
    let Some((tag, movable)) = nary_script_tag(op, limits, sub.is_some(), sup.is_some()) else {
        return write_mo_char(w, op, None, None);
    };
    w.write_event(Event::Start(BytesStart::new(tag)))
        .map_err(to_err)?;
    write_mo_char(w, op, Some(movable), None)?;
    if let Some(lower) = sub {
        write_argument(w, lower, display_style.sub())?;
    }
    if let Some(upper) = sup {
        write_argument(w, upper, display_style.sup())?;
    }
    w.write_event(Event::End(BytesEnd::new(tag)))
        .map_err(to_err)?;
    Ok(())
}

/// Compact counterpart of [`write_nary_head`].
fn write_nary_head_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    id: NodeId,
    display_style: MathStyle,
) {
    let CompactNode::Nary {
        op,
        sub,
        sup,
        limits,
        ..
    } = *arena.node(id)
    else {
        return;
    };
    let Some((tag, movable)) = nary_script_tag(op, limits, sub.is_some(), sup.is_some()) else {
        write_sign(buf, arena, id, |buf| {
            write_mo_char_fast(buf, op, None, None)
        });
        return;
    };
    open_tag(buf, tag);
    write_sign(buf, arena, id, |buf| {
        write_mo_char_fast(buf, op, Some(movable), None);
    });
    if sub.is_some() {
        write_argument_fast(buf, arena, sub, display_style.sub());
    }
    if sup.is_some() {
        write_argument_fast(buf, arena, sup, display_style.sup());
    }
    close_tag(buf, tag);
}

/// A positional MathML child must occupy exactly one element, even when it
/// contains an operator followed by its operand.
fn write_argument(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    write_node_in(w, node, true, display_style)
}

fn write_node_in(
    w: &mut XmlWriter,
    node: &MathNode,
    single_argument: bool,
    display_style: MathStyle,
) -> Result<()> {
    match node {
        MathNode::Number(s) => write_simple_element(w, "mn", s),
        MathNode::Identifier(s) => write_mi(w, s),
        MathNode::Operator(attr) => write_function(w, &attr.name, attr.limit_style),
        MathNode::Symbol(kind, s) => write_symbol_node(w, *kind, s),
        MathNode::Text(style, s) => write_text(w, *style, s),
        MathNode::Space(r) => write_mspace(w, *r, None),
        MathNode::ExplicitSpace { width, basis } => write_mspace(
            w,
            w.space_width(*width, Some(*basis), display_style),
            (*basis == SpaceBasis::Physical).then_some(*width),
        ),
        MathNode::Rule {
            width,
            height,
            lift,
        } => {
            let rule = rule_element(*width, *height, *lift);
            // A raw copy: the attribute values hold numbers only.
            w.write_event(Event::Text(BytesText::from_escaped(rule)))
                .map_err(to_err)
        },

        MathNode::Row(children) => write_nodes(w, children, display_style, true),

        MathNode::Fenced { .. } => write_fenced_node(w, node, display_style),

        MathNode::Subscript { base, sub } => {
            write_scripts(w, base, Some(sub), None, None, display_style)
        },
        MathNode::Superscript { base, sup } => {
            write_scripts(w, base, None, Some(sup), None, display_style)
        },
        MathNode::SubSup { base, sub, sup } => {
            write_scripts(w, base, Some(sub), Some(sup), None, display_style)
        },

        MathNode::PreScripts { .. } => {
            write_prescripts_node(w, node, single_argument, display_style)
        },

        MathNode::Overscript {
            base,
            over,
            movable_limits,
        } => write_scripts(
            w,
            base,
            None,
            Some(over),
            Some(*movable_limits),
            display_style,
        ),
        MathNode::Underscript {
            base,
            under,
            movable_limits,
        } => write_scripts(
            w,
            base,
            Some(under),
            None,
            Some(*movable_limits),
            display_style,
        ),
        MathNode::UnderOver {
            base,
            under,
            over,
            movable_limits,
        } => write_scripts(
            w,
            base,
            Some(under),
            Some(over),
            Some(*movable_limits),
            display_style,
        ),

        MathNode::Fraction { .. } => write_fraction_node(w, node, display_style),

        MathNode::Sqrt(..) => write_sqrt_node(w, node, display_style),

        MathNode::Root { .. } => write_root_node(w, node, display_style),

        MathNode::Nary { .. } => write_nary_node(w, node, single_argument, display_style),

        MathNode::Accent { .. } => write_accent_node(w, node, display_style),

        MathNode::Array { .. } | MathNode::Matrix { .. } | MathNode::NativeArray { .. } => {
            write_array_node(w, node, display_style)
        },

        MathNode::AlignedCell { content, .. } | MathNode::SpannedCell { content, .. } => {
            write_node_in(w, content, single_argument, display_style)
        },
        MathNode::Phantom(..) => write_phantom_node(w, node, display_style),

        MathNode::Boxed { .. } => write_boxed_node(w, node, display_style),
        MathNode::Actuarial { .. } => write_actuarial_node(w, node, display_style),

        MathNode::Reflect { .. } => write_reflect_node(w, node, display_style),

        MathNode::Cancel { .. } => write_cancel_node(w, node, display_style),

        MathNode::Scaled { factor, content } => {
            if let Some(delim) = big_delim(*factor, content) {
                write_big_delim(w, "ORD", delim)
            } else {
                write_node_in(w, content, single_argument, display_style)
            }
        },
        MathNode::RaiseBox { content, .. } => {
            write_node_in(w, content, single_argument, display_style)
        },

        MathNode::Styled(style, children)
            if w.plain_font()
                && matches!(&children[..], [MathNode::Identifier(s)] if is_upright_identifier(*style, s)) =>
        {
            let [MathNode::Identifier(letter)] = &children[..] else {
                return Ok(());
            };
            write_raw(w, UPRIGHT)?;
            w.write_event(Event::Text(BytesText::new(letter)))
                .map_err(to_err)?;
            w.close("mi")
        },
        MathNode::Styled(..) => write_styled_node(w, node, display_style),
        MathNode::Color { .. } => write_color_node(w, node, single_argument, display_style),
        MathNode::MathChoice { .. } => {
            write_math_choice_node(w, node, single_argument, display_style)
        },
        MathNode::StyleSwitch(_) | MathNode::SizeSwitch(_) => {
            if single_argument {
                w.write_event(Event::Empty(BytesStart::new("mrow")))
                    .map_err(to_err)?;
            }
            Ok(())
        },
        MathNode::Attributed { .. } => {
            w.met_attributes = true;
            Ok(())
        },
        MathNode::LineBreak => {
            let mut tag = BytesStart::new("mspace");
            tag.push_attribute(("linebreak", "newline"));
            w.write_event(Event::Empty(tag)).map_err(to_err)
        },
        MathNode::MathAtom { .. } => write_math_atom_node(w, node, single_argument, display_style),
        MathNode::StructuredOperator { content, form } => {
            write_structured_operator_group(w, content, *form, false, display_style)
        },
        MathNode::UndefinedCommand { .. } => write_undefined_command_node(w, node, display_style),
    }
}

/// A fenced row: `<mrow>` with its delimiters as `<mo>`.
fn write_fenced_node(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    let MathNode::Fenced {
        open,
        close,
        content,
    } = node
    else {
        unreachable!("write_fenced_node takes MathNode::Fenced");
    };
    let elem = BytesStart::new("mrow");
    w.write_event(Event::Start(elem)).map_err(to_err)?;

    // Keep the endpoint role explicit when the glyph pair is
    // ambiguous or one side is null. Ordinary matching delimiters
    // retain their compact historical MathML spelling.
    let endpoint_roles = needs_explicit_endpoint_roles(open, close);
    let stretch_endpoints = endpoint_roles
        || needs_stretchy_endpoints(open, close)
        || fenced_content_needs_stretch(content);
    write_mo_fence(
        w,
        open,
        endpoint_roles.then_some("prefix"),
        stretch_endpoints,
    )?;

    // Content. A size declaration lasts across a `\middle`.
    let mut carried = None;
    for segment in content.split_inclusive(|item| matches!(item, FencedItem::Middle(_))) {
        let (elements, middle) = match segment.split_last() {
            Some((FencedItem::Middle(delim), prefix)) => (prefix, Some(delim)),
            _ => (segment, None),
        };
        let classify = |item: &FencedItem| match item {
            FencedItem::Element(node) => row_item(node),
            FencedItem::Middle(_) => RowItem::Other,
        };
        let item_beside = |item: &FencedItem| match item {
            FencedItem::Element(node) => beside(node),
            FencedItem::Middle(_) => Beside::Other,
        };
        let emit = |w: &mut XmlWriter, item: &FencedItem, style| match item {
            FencedItem::Element(MathNode::Symbol(SymbolKind::Fence, text))
                if is_literal_fence_glyph(text) =>
            {
                write_literal_fence(w, text)
            },
            FencedItem::Element(MathNode::Symbol(
                kind @ (SymbolKind::Open | SymbolKind::Close),
                text,
            )) => write_literal_delimiter(w, *kind, text),
            FencedItem::Element(MathNode::Symbol(SymbolKind::Punctuation, text)) => {
                write_mo_separator(w, text)
            },
            FencedItem::Element(node) => write_node(w, node, style),
            FencedItem::Middle(_) => Ok(()),
        };
        write_sequence(
            w,
            elements,
            display_style,
            false,
            &mut carried,
            classify,
            |item: &FencedItem| matches!(item, FencedItem::Element(node) if may_be_spaced(node)),
            item_beside,
            |item: &FencedItem| match item {
                FencedItem::Element(node) => applied_heap(node),
                FencedItem::Middle(_) => Applied::Other,
            },
            emit,
        )?;
        if let Some(delim) = middle {
            write_mo_middle(w, delim)?;
        }
    }

    // Closing delimiter
    write_mo_fence(
        w,
        close,
        endpoint_roles.then_some("postfix"),
        stretch_endpoints,
    )?;

    w.write_event(Event::End(BytesEnd::new("mrow")))
        .map_err(to_err)?;
    Ok(())
}

/// Leading scripts: `<mmultiscripts>`.
fn write_prescripts_node(
    w: &mut XmlWriter,
    node: &MathNode,
    single_argument: bool,
    display_style: MathStyle,
) -> Result<()> {
    let MathNode::PreScripts {
        base,
        pre_sub,
        pre_sup,
    } = node
    else {
        unreachable!("write_prescripts_node takes MathNode::PreScripts");
    };
    // The scripts are the n-ary operator's, not its n-aryand's.
    let nary = match &**base {
        MathNode::Nary {
            op,
            sub,
            sup,
            body,
            limits,
        } if !is_empty_math_node(body) => Some((*op, sub, sup, body, *limits)),
        _ => None,
    };
    let group = single_argument && nary.is_some();
    if group {
        w.write_event(Event::Start(BytesStart::new("mrow")))
            .map_err(to_err)?;
    }
    w.write_event(Event::Start(BytesStart::new("mmultiscripts")))
        .map_err(to_err)?;
    match nary {
        Some((op, sub, sup, _, limits)) => {
            write_nary_head(w, op, sub.as_deref(), sup.as_deref(), limits, display_style)?;
        },
        None => write_argument(w, base, display_style)?,
    }
    w.write_event(Event::Empty(BytesStart::new("mprescripts")))
        .map_err(to_err)?;
    match pre_sub {
        Some(s) => write_argument(w, s, display_style.sup())?,
        None => {
            w.write_event(Event::Empty(BytesStart::new("none")))
                .map_err(to_err)?;
        },
    }
    match pre_sup {
        Some(s) => write_argument(w, s, display_style.sup())?,
        None => {
            w.write_event(Event::Empty(BytesStart::new("none")))
                .map_err(to_err)?;
        },
    }
    w.write_event(Event::End(BytesEnd::new("mmultiscripts")))
        .map_err(to_err)?;
    if let Some((_, _, _, body, _)) = nary {
        write_node(w, body, display_style)?;
    }
    if group {
        w.write_event(Event::End(BytesEnd::new("mrow")))
            .map_err(to_err)?;
    }
    Ok(())
}

/// A fraction: `<mfrac>`.
fn write_fraction_node(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    let MathNode::Fraction {
        kind,
        num,
        den,
        thickness,
    } = node
    else {
        unreachable!("write_fraction_node takes MathNode::Fraction");
    };
    let forced = kind.forced_style();
    if let Some(style) = forced {
        start_math_style(w, style)?;
    }
    let style = forced.unwrap_or(display_style);
    let mut elem = BytesStart::new("mfrac");
    if *kind == FractionKind::NoBar {
        elem.push_attribute(("linethickness", "0"));
    } else if *kind == FractionKind::Skewed {
        elem.push_attribute(("bevelled", "true"));
    } else if let Some(thickness) = thickness {
        let thickness = linethickness(*thickness, style, w.size_per_mille);
        elem.push_attribute(("linethickness", thickness.value()));
        if let Some(tex) = thickness.tex() {
            elem.push_attribute((LINETHICKNESS_ATTRIBUTE, tex));
        }
    }
    if *kind == FractionKind::Delimited {
        elem.push_attribute((FRACTION_ATTRIBUTE, "delimited"));
    } else if *kind == FractionKind::Continued && thickness.is_none() {
        elem.push_attribute((FRACTION_ATTRIBUTE, "continued"));
    }
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    write_argument(w, num, style.fracnum())?;
    write_argument(w, den, style.fracden())?;
    w.write_event(Event::End(BytesEnd::new("mfrac")))
        .map_err(to_err)?;
    if forced.is_some() {
        w.write_event(Event::End(BytesEnd::new("mstyle")))
            .map_err(to_err)?;
    }
    Ok(())
}

/// A square root: `<msqrt>`.
fn write_sqrt_node(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    let MathNode::Sqrt(inner) = node else {
        unreachable!("write_sqrt_node takes MathNode::Sqrt");
    };
    w.write_event(Event::Start(BytesStart::new("msqrt")))
        .map_err(to_err)?;
    write_node(w, inner, display_style)?;
    w.write_event(Event::End(BytesEnd::new("msqrt")))
        .map_err(to_err)?;
    Ok(())
}

/// A root with an index: `<mroot>`.
fn write_root_node(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    let MathNode::Root { index, radicand } = node else {
        unreachable!("write_root_node takes MathNode::Root");
    };
    w.write_event(Event::Start(BytesStart::new("mroot")))
        .map_err(to_err)?;
    write_argument(w, radicand, display_style)?;
    write_argument(w, index, MathStyle::ScriptScript)?;
    w.write_event(Event::End(BytesEnd::new("mroot")))
        .map_err(to_err)?;
    Ok(())
}

/// A large operator with its limits and body.
fn write_nary_node(
    w: &mut XmlWriter,
    node: &MathNode,
    single_argument: bool,
    display_style: MathStyle,
) -> Result<()> {
    let MathNode::Nary {
        op,
        sub,
        sup,
        body,
        limits,
    } = node
    else {
        unreachable!("write_nary_node takes MathNode::Nary");
    };
    let has_body = !is_empty_math_node(body);
    let group = single_argument && has_body;
    if group {
        w.write_event(Event::Start(BytesStart::new("mrow")))
            .map_err(to_err)?;
    }
    write_nary_head(
        w,
        *op,
        sub.as_deref(),
        sup.as_deref(),
        *limits,
        display_style,
    )?;
    if has_body {
        write_node(w, body, display_style)?;
    }
    if group {
        w.write_event(Event::End(BytesEnd::new("mrow")))
            .map_err(to_err)?;
    }
    Ok(())
}

/// An accent: `<mover>` or `<munder>`.
fn write_accent_node(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    let MathNode::Accent {
        base,
        accent,
        position,
        wide,
    } = node
    else {
        unreachable!("write_accent_node takes MathNode::Accent");
    };
    let tag = match position {
        AccentPosition::Above => "mover",
        AccentPosition::Below => "munder",
    };
    let mut elem = BytesStart::new(tag);
    match position {
        AccentPosition::Above => elem.push_attribute(("accent", "true")),
        AccentPosition::Below => elem.push_attribute(("accentunder", "true")),
    }
    if *accent == '\u{0304}' {
        elem.push_attribute(("data-mathema-accent-decoration", "combining-macron"));
    }
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    write_argument(w, base, display_style)?;
    write_accent_char(w, mathml_accent_glyph(*accent), *wide)?;
    w.write_event(Event::End(BytesEnd::new(tag)))
        .map_err(to_err)?;
    Ok(())
}

/// A table: `<mtable>`, with its fences for a matrix.
fn write_array_node(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    let (columns, rows, arraystretch, add_jot, array_style, col_seps, row_seps, kind) = match node {
        MathNode::Array {
            columns,
            rows,
            arraystretch,
            add_jot,
        } => (
            Cow::Borrowed(columns.as_slice()),
            rows,
            *arraystretch,
            *add_jot,
            false,
            0,
            0,
            None,
        ),
        MathNode::Matrix {
            kind,
            alignment,
            rows,
        } => (
            Cow::Owned(vec![*alignment; table_width(rows, 1)?]),
            rows,
            None,
            false,
            false,
            0,
            0,
            Some(*kind),
        ),
        MathNode::NativeArray {
            columns,
            rows,
            arraystretch,
            add_jot,
            array_style,
            col_seps,
            row_seps,
            ..
        } => (
            Cow::Borrowed(columns.as_slice()),
            rows,
            *arraystretch,
            *add_jot,
            *array_style,
            *col_seps,
            *row_seps,
            None,
        ),
        _ => unreachable!(),
    };
    let promoted = inherited_table_marker(display_style, add_jot, |marker| {
        rows.iter().flatten().all(|cell| {
            table_cell_parts(cell)
                .1
                .first()
                .is_none_or(|node| matches!(node, MathNode::StyleSwitch(value) if *value == marker))
        })
    });
    let reset_to_text = display_style.size_class() > 0 && promoted.is_none();
    let cell_style = promoted.map_or(MathStyle::Text, MathStyle::branch_from_switch);
    if reset_to_text {
        start_math_style(w, MathStyle::Text)?;
    }
    let mut table = BytesStart::new("mtable");
    for &(name, value) in matrix_attributes(kind) {
        table.push_attribute((name, value));
    }
    let pct = arraystretch
        .map(|value| (value * 100.0).round() as u8)
        .unwrap_or(if kind == Some(MatrixKind::SmallMatrix) {
            50
        } else {
            100
        });
    if pct != 100 {
        table.push_attribute(("data-mathema-arraystretch", format!("{pct}%").as_str()));
    }
    if add_jot {
        table.push_attribute((JOT_ATTR, "true"));
    }
    if promoted.is_some_and(|marker| MathStyle::branch_from_switch(marker).is_display()) {
        table.push_attribute(("displaystyle", "true"));
    }
    let num_cols = if kind.is_some() {
        columns.len()
    } else {
        table_width(rows, columns.len())?
    };
    let dashes = match node {
        MathNode::NativeArray {
            dashed_col_seps,
            dashed_row_seps,
            ..
        } => RuleDashes {
            cols: dashed_col_seps & col_seps,
            rows: dashed_row_seps & row_seps,
        },
        _ => RuleDashes::default(),
    };
    table_rule_attributes(
        col_seps,
        row_seps,
        dashes,
        num_cols,
        rows.len(),
        (array_style
            || (matches!(node, MathNode::NativeArray { .. }) && col_seps == 0 && row_seps == 0))
            .then_some(array_style),
        |key, value| {
            table.push_attribute((key, value));
        },
    );
    w.write_event(Event::Start(table)).map_err(to_err)?;
    for row in rows {
        w.write_event(Event::Start(BytesStart::new("mtr")))
            .map_err(to_err)?;
        let mut authored = row.iter();
        let mut i = 0;
        while i < num_cols {
            let cell = authored.next().map(Vec::as_slice).unwrap_or_default();
            let cell_span = table_cell_span(cell);
            let (left_boundaries, right_boundaries) = match cell {
                [
                    MathNode::SpannedCell {
                        left_boundaries,
                        right_boundaries,
                        ..
                    },
                ] => (left_boundaries.as_slice(), right_boundaries.as_slice()),
                _ => (&[][..], &[][..]),
            };
            let (cell_override, cell) = table_cell_parts(cell);
            let mut td = BytesStart::new("mtd");
            if let Some(align) = cell_override.or_else(|| columns.get(i).copied()) {
                let val = match align {
                    ColumnAlign::Left => "left",
                    ColumnAlign::Center => "center",
                    ColumnAlign::Right => "right",
                };
                td.push_attribute(("columnalign", val));
            }
            if cell_span > 1 {
                td.push_attribute(("columnspan", cell_span.to_string().as_str()));
            }
            if let Some(value) = boundary_attr(left_boundaries) {
                td.push_attribute(("data-mathema-left-boundaries", value.as_str()));
            }
            if let Some(value) = boundary_attr(right_boundaries) {
                td.push_attribute(("data-mathema-right-boundaries", value.as_str()));
            }
            if left_boundaries.contains(&SpanBoundary::Rule) {
                td.push_attribute(("data-mathema-left-rule", "true"));
            }
            if right_boundaries.contains(&SpanBoundary::Rule) {
                td.push_attribute(("data-mathema-right-rule", "true"));
            }
            if left_boundaries.contains(&SpanBoundary::SuppressGlue) {
                td.push_attribute(("data-mathema-left-padding", "true"));
            }
            if right_boundaries.contains(&SpanBoundary::SuppressGlue) {
                td.push_attribute(("data-mathema-right-padding", "true"));
            }
            w.write_event(Event::Start(td)).map_err(to_err)?;
            let cell = if promoted.is_some() && !cell.is_empty() {
                &cell[1..]
            } else {
                cell
            };
            let small = promoted.is_none()
                && kind == Some(MatrixKind::SmallMatrix)
                && cell
                    .first()
                    .is_some_and(|n| !matches!(n, MathNode::StyleSwitch(_)));
            if small {
                start_math_style(w, MathStyle::Script)?;
                write_nodes(w, cell, MathStyle::Script, false)?;
                w.write_event(Event::End(BytesEnd::new("mstyle")))
                    .map_err(to_err)?;
            } else {
                write_nodes(w, cell, cell_style, false)?;
            }
            w.write_event(Event::End(BytesEnd::new("mtd")))
                .map_err(to_err)?;
            i = i.saturating_add(cell_span);
        }
        w.write_event(Event::End(BytesEnd::new("mtr")))
            .map_err(to_err)?;
    }
    w.write_event(Event::End(BytesEnd::new("mtable")))
        .map_err(to_err)?;
    if reset_to_text {
        w.write_event(Event::End(BytesEnd::new("mstyle")))
            .map_err(to_err)?;
    }
    Ok(())
}

/// A phantom: `<mphantom>`, or `<mpadded>` for a partial one.
fn write_phantom_node(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    let MathNode::Phantom(inner, kind) = node else {
        unreachable!("write_phantom_node takes MathNode::Phantom");
    };
    let (padding, hidden) = phantom_elements(*kind);
    w.write_event(Event::Text(BytesText::from_escaped(padding)))
        .map_err(to_err)?;
    if hidden {
        w.write_event(Event::Start(BytesStart::new("mphantom")))
            .map_err(to_err)?;
    }
    write_node(w, inner, display_style)?;
    if hidden {
        w.write_event(Event::End(BytesEnd::new("mphantom")))
            .map_err(to_err)?;
    }
    if !padding.is_empty() {
        w.write_event(Event::End(BytesEnd::new("mpadded")))
            .map_err(to_err)?;
    }
    Ok(())
}

/// A box: `<menclose>`, with its colors.
fn write_boxed_node(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    let MathNode::Boxed {
        content: inner,
        bg_color,
        border_color,
        shape,
    } = node
    else {
        unreachable!("write_boxed_node takes MathNode::Boxed");
    };
    let written_bg = bg_color
        .as_deref()
        .filter(|v| crate::css_colors::paint::is_css_color(v));
    let written_border = border_color
        .as_deref()
        .filter(|v| crate::css_colors::paint::is_css_color(v));
    let shape = &written_box_shape(
        *shape,
        [
            bg_color.as_deref().unwrap_or(""),
            border_color.as_deref().unwrap_or(""),
        ],
        [written_bg.unwrap_or(""), written_border.unwrap_or("")],
    );
    let (bg_color, border_color) = (written_bg, written_border);
    // A box without a frame is padding with its background, if any;
    // it draws no border color.
    if !shape.is_framed(bg_color.is_some(), border_color.is_some()) {
        let mut padded = BytesStart::new("mpadded");
        if let Some(shape) = padded_shape_attr(*shape, bg_color.is_some()) {
            padded.push_attribute(("data-mathema-box", shape));
        }
        padded.push_attribute(("style", COLORBOX_PADDING));
        if let Some(bg) = bg_color {
            padded.push_attribute(("mathbackground", bg));
        }
        w.write_event(Event::Start(padded)).map_err(to_err)?;
        write_node(w, inner, display_style)?;
        return w.close("mpadded");
    }
    let mut elem = BytesStart::new("menclose");
    elem.push_attribute(("notation", "box"));
    if let Some(shape) = box_shape_attr(*shape) {
        elem.push_attribute(("data-mathema-box", shape));
    }
    if let Some(bg) = bg_color {
        let mut style = String::new();
        if let Some(bc) = border_color {
            style.push_str("border-color: ");
            style.push_str(bc);
            style.push_str("; ");
        }
        style.push_str("background-color: ");
        style.push_str(bg);
        elem.push_attribute(("style", style.as_str()));
    } else if let Some(bc) = border_color {
        let style = format!("border-color: {bc}");
        elem.push_attribute(("style", style.as_str()));
    }
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    write_node(w, inner, display_style)?;
    w.write_event(Event::End(BytesEnd::new("menclose")))
        .map_err(to_err)?;
    Ok(())
}

/// The actuarial angle: `<menclose notation="actuarial">`.
fn write_actuarial_node(
    w: &mut XmlWriter,
    node: &MathNode,
    display_style: MathStyle,
) -> Result<()> {
    let MathNode::Actuarial {
        content: inner,
        text_mode,
    } = node
    else {
        unreachable!("write_actuarial_node takes MathNode::Actuarial");
    };
    let mut elem = BytesStart::new("menclose");
    elem.push_attribute(("notation", "actuarial"));
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    write_box_child(w, inner, *text_mode, display_style)?;
    w.write_event(Event::End(BytesEnd::new("menclose")))
        .map_err(to_err)?;
    Ok(())
}

/// Reflected content.
fn write_reflect_node(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    let MathNode::Reflect { content, text_mode } = node else {
        unreachable!("write_reflect_node takes MathNode::Reflect");
    };
    let mut elem = BytesStart::new("mrow");
    elem.push_attribute((
        "data-mathema-reflect",
        if *text_mode { "text" } else { "math" },
    ));
    elem.push_attribute(("style", "display:inline-block; transform:scaleX(-1)"));
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    write_box_child(w, content, *text_mode, display_style)?;
    w.write_event(Event::End(BytesEnd::new("mrow")))
        .map_err(to_err)?;
    Ok(())
}

/// A cancellation stroke: `<menclose>`.
fn write_cancel_node(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    let MathNode::Cancel { stroke, content } = node else {
        unreachable!("write_cancel_node takes MathNode::Cancel");
    };
    let mut elem = BytesStart::new("menclose");
    let notation = match stroke {
        StrokeKind::Forward => "updiagonalstrike",
        StrokeKind::Backward => "downdiagonalstrike",
        StrokeKind::Cross => "updiagonalstrike downdiagonalstrike",
        StrokeKind::Horizontal => "horizontalstrike",
        StrokeKind::Vertical => "verticalstrike",
    };
    elem.push_attribute(("notation", notation));
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    write_node(w, content, display_style)?;
    w.write_event(Event::End(BytesEnd::new("menclose")))
        .map_err(to_err)?;
    Ok(())
}

/// A font style: `<mstyle mathvariant>`.
fn write_styled_node(w: &mut XmlWriter, node: &MathNode, display_style: MathStyle) -> Result<()> {
    let MathNode::Styled(style, children) = node else {
        unreachable!("write_styled_node takes MathNode::Styled");
    };
    let variant = style_to_mathvariant(*style);
    let mut elem = BytesStart::new("mstyle");
    elem.push_attribute(("mathvariant", variant));
    if w.operator_font.is_some()
        && let Some(css) = scoped_font_css(*style)
    {
        elem.push_attribute(("style", css));
    }
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    let font = w.operator_font.map(|_| *style);
    w.with_operator_font(font, |w| {
        w.with_letter_style(*style, |w| write_nodes(w, children, display_style, false))
    })?;
    w.write_event(Event::End(BytesEnd::new("mstyle")))
        .map_err(to_err)?;
    Ok(())
}

/// Colored content: `<mstyle mathcolor>`.
fn write_color_node(
    w: &mut XmlWriter,
    node: &MathNode,
    single_argument: bool,
    display_style: MathStyle,
) -> Result<()> {
    let MathNode::Color { color, content } = node else {
        unreachable!("write_color_node takes MathNode::Color");
    };
    if !crate::css_colors::paint::is_css_color(color) {
        return write_node_in(w, content, single_argument, display_style);
    }
    let mut elem = BytesStart::new("mstyle");
    elem.push_attribute(("mathcolor", color.as_str()));
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    write_node_in(w, content, single_argument, display_style)?;
    w.write_event(Event::End(BytesEnd::new("mstyle")))
        .map_err(to_err)?;
    Ok(())
}

/// `\mathchoice`: the branch of the style.
fn write_math_choice_node(
    w: &mut XmlWriter,
    node: &MathNode,
    single_argument: bool,
    display_style: MathStyle,
) -> Result<()> {
    let MathNode::MathChoice {
        display,
        text,
        script,
        script_script,
    } = node
    else {
        unreachable!("write_math_choice_node takes MathNode::MathChoice");
    };
    let branch = display_style.choose(display, text, script, script_script);
    write_node_in(w, branch, single_argument, display_style)
}

/// A math class atom.
fn write_math_atom_node(
    w: &mut XmlWriter,
    node: &MathNode,
    single_argument: bool,
    display_style: MathStyle,
) -> Result<()> {
    let MathNode::MathAtom { atom_type, content } = node else {
        unreachable!("write_math_atom_node takes MathNode::MathAtom");
    };
    if let Some(class) = big_delim_class(*atom_type)
        && let MathNode::Scaled {
            factor,
            content: inner,
        } = content.as_ref()
        && let Some(delim) = big_delim(*factor, inner)
    {
        write_big_delim(w, class, delim)
    } else if let Some(class) = annotated_atom_class(*atom_type) {
        write_atom_group(w, content, class, false, display_style)
    } else if let MathNode::Operator(attr) = &**content
        && is_bmod(*atom_type, &attr.name, attr.limit_style)
    {
        write_raw(w, BMOD)
    } else if *atom_type == MathAtomType::Ord && ord_group(content) {
        write_atom_group(w, content, "ORD", false, display_style)
    } else if let Some(kind) = atom_symbol_kind(*atom_type)
        && let MathNode::Symbol(_, s) = content.as_ref()
        && let Some(marker) = atom_marker(kind, s)
    {
        write_symbol_marked(w, kind, s, marker, false)
    } else if *atom_type == MathAtomType::Ord
        && matches!(content.as_ref(), MathNode::Symbol(kind, _) if ord_symbol_in_row(*kind))
    {
        write_atom_group(w, content, "ORD", false, display_style)
    } else {
        write_node_in(w, content, single_argument, display_style)
    }
}

/// An undefined command: `<merror>` with its name and argument groups.
fn write_undefined_command_node(
    w: &mut XmlWriter,
    node: &MathNode,
    display_style: MathStyle,
) -> Result<()> {
    let MathNode::UndefinedCommand { name, arguments } = node else {
        unreachable!("write_undefined_command_node takes MathNode::UndefinedCommand");
    };
    // MathJax's error element, holding the command and, as one
    // `<mrow>` each, the groups that may be its arguments. A name
    // that may not be a live command is plain text.
    let error = crate::ast::undefined::writes_as_command(name);
    if error {
        w.write_event(Event::Start(BytesStart::new("merror")))
            .map_err(to_err)?;
    }
    write_simple_element(w, "mtext", name)?;
    for argument in arguments {
        w.write_event(Event::Start(BytesStart::new("mrow")))
            .map_err(to_err)?;
        write_nodes(w, argument, display_style, false)?;
        w.write_event(Event::End(BytesEnd::new("mrow")))
            .map_err(to_err)?;
    }
    if error {
        w.write_event(Event::End(BytesEnd::new("merror")))
            .map_err(to_err)?;
    }
    Ok(())
}

fn is_directional_bar(kind: SymbolKind, text: &str) -> bool {
    matches!(kind, SymbolKind::Open | SymbolKind::Close) && matches!(text, "|" | "‖")
}

/// The `<mpadded>` that zeroes the dimensions a phantom or smash does not
/// have, as MathJax and KaTeX write them, and whether the content is hidden.
fn phantom_elements(kind: PhantomKind) -> (&'static str, bool) {
    match kind {
        PhantomKind::Full => ("", true),
        PhantomKind::Vertical => (r#"<mpadded width="0em">"#, true),
        PhantomKind::Horizontal => (r#"<mpadded height="0em" depth="0em">"#, true),
        PhantomKind::SmashBoth => (r#"<mpadded height="0em" depth="0em">"#, false),
        PhantomKind::SmashTop => (r#"<mpadded height="0em">"#, false),
        PhantomKind::SmashBottom => (r#"<mpadded depth="0em">"#, false),
    }
}

/// A rule: an `<mspace>` filled with the text colour. One that does not touch
/// the baseline is a rule on it, moved by `<mpadded>`.
fn rule_element(width: Rational, height: Rational, lift: Rational) -> String {
    let zero = Rational::zero();
    let top = lift.plus(height).unwrap_or(height);
    let depth = lift.negated().unwrap_or(zero);
    let positive = |length: Rational| if length.num > 0 { length } else { zero };
    let has_ink = width.num > 0 && height.num > 0;
    let moved = has_ink && (lift.num > 0 || top.num < 0);
    let mut out = String::new();
    let mut attribute = |name: &str, length: Rational| {
        out.push_str(name);
        out.push_str("=\"");
        length.write_scaled_decimal(&mut out, 1);
        out.push_str("em\"");
    };
    let (above, below) = (positive(top), positive(depth));
    if moved {
        attribute("<mpadded height", above);
        attribute(" depth", below);
        attribute(" voffset", lift);
        attribute("><mspace width", width);
        attribute(" height", height);
        attribute(" depth", zero);
    } else {
        attribute("<mspace width", width);
        attribute(" height", above);
        attribute(" depth", below);
    }
    if has_ink {
        out.push_str(r#" mathbackground="currentcolor""#);
    }
    out.push_str("/>");
    if moved {
        out.push_str("</mpadded>");
    }
    out
}

/// The `data-mjx-texclass` a symbol's `<mo>` needs so the reader does not
/// give it the glyph's default class: an ordinary use of an operator glyph
/// (`\mathord{-}`, `\mathord{\lneqq}`, `\dag`), or a non-ASCII glyph used
/// with another operator class. ASCII glyphs whose default class already
/// matches remain unmarked (`:` and `!` keep their natural spellings).
pub(crate) fn symbol_marker(kind: SymbolKind, text: &str) -> Option<&'static str> {
    if is_small_integral(kind, text) {
        return Some("ORD");
    }
    if is_directional_bar(kind, text) {
        return crate::unicode::operators::texclass_name(kind);
    }
    if kind == SymbolKind::Ordinary && text == "'" {
        return Some("ORD");
    }
    crate::unicode::operators::mo_texclass_marker(text, kind)
}

/// `\smallint`'s sign, which MathML's operator dictionary would enlarge.
fn is_small_integral(kind: SymbolKind, text: &str) -> bool {
    kind == SymbolKind::Ordinary && text == "∫"
}

/// The symbol class a `\mathord`/`\mathbin`/`\mathrel`/`\mathpunct` atom
/// gives the single operator it wraps.
fn atom_symbol_kind(atom: MathAtomType) -> Option<SymbolKind> {
    match atom {
        MathAtomType::Ord => Some(SymbolKind::Ordinary),
        MathAtomType::Bin => Some(SymbolKind::BinaryOp),
        MathAtomType::Rel => Some(SymbolKind::Relation),
        MathAtomType::Punct => Some(SymbolKind::Punctuation),
        _ => None,
    }
}

/// How a class atom around a single `<mo>` is written: `Some(None)` when the
/// glyph reads back with `kind` unmarked (`\mathbin{\dag}`), `Some(Some(_))`
/// with an explicit class marker (`\mathrel{\star}`, `\mathord{\lneqq}`),
/// and `None` when no marker can carry the class (listed fences), so the
/// caller keeps writing the content as before.
fn atom_marker(kind: SymbolKind, text: &str) -> Option<Option<&'static str>> {
    // `\mathord{\int}` has the large sign.
    if is_small_integral(kind, text) {
        return None;
    }
    match symbol_marker(kind, text) {
        Some(marker) => Some(Some(marker)),
        None if crate::unicode::operators::mo_class(text).kind == kind => Some(None),
        None => None,
    }
}

fn write_symbol_node(w: &mut XmlWriter, kind: SymbolKind, text: &str) -> Result<()> {
    write_symbol_marked(w, kind, text, symbol_marker(kind, text), false)
}

/// The attributes of a symbol's `<mo>`: where MathML's operator dictionary
/// says otherwise than TeX.
#[inline]
fn symbol_attributes(
    kind: SymbolKind,
    text: &str,
    marker: Option<&'static str>,
    non_fence: bool,
    mut attribute: impl FnMut(&'static str, &'static str),
) {
    let bar = matches!(text, "|" | "‖");
    if non_fence || is_directional_bar(kind, text) {
        attribute("fence", "false");
    } else {
        match kind {
            SymbolKind::LargeOp if !is_large_operator(text) => attribute("largeop", "true"),
            SymbolKind::Fence => attribute("fence", "true"),
            SymbolKind::Ordinary if bar => attribute("fence", "false"),
            SymbolKind::Ordinary if is_small_integral(kind, text) => attribute("largeop", "false"),
            _ => {},
        }
    }
    if let Some(ch) = text.chars().next() {
        let fixed = match kind {
            SymbolKind::Relation | SymbolKind::BinaryOp => {
                bar || is_stretchy_vertical_arrow(ch) || is_listed_bracket(text)
            },
            // A large operator's size is its own, as `\mathop` gives it.
            SymbolKind::LargeOp => false,
            _ => is_stretchy_bracket(ch) || is_stretchy_vertical_arrow(ch),
        };
        if fixed && text.len() == ch.len_utf8() {
            attribute("stretchy", "false");
        }
    }
    match kind {
        // A delimiter inside a fence is content, which says its side.
        SymbolKind::Open if bar || non_fence => attribute("form", "prefix"),
        SymbolKind::Close if bar || non_fence => attribute("form", "postfix"),
        // Infix bars have space.
        SymbolKind::Ordinary if bar => {
            attribute("lspace", "0em");
            attribute("rspace", "0em");
        },
        _ => {},
    }
    if let Some(marker) = marker {
        attribute("data-mjx-texclass", marker);
        // Only an ordinary marker carries its spacing: MathJax adds an
        // explicit `lspace`/`rspace` to the class's own spacing.
        if marker == "ORD" {
            attribute("lspace", "0em");
            attribute("rspace", "0em");
        }
    }
    // MathML spaces a colon as punctuation.
    match (kind, text) {
        (SymbolKind::Relation, ":") => {
            attribute("lspace", THICK_SPACE);
            attribute("rspace", THICK_SPACE);
        },
        // amsmath's `\colon`: 2mu and 6mu.
        (SymbolKind::Punctuation, ":") => {
            attribute("lspace", "0.1111em");
            attribute("rspace", "0.3333em");
        },
        _ => {},
    }
}

/// An arrow that stretches over its base as an accent.
fn is_stretchy_accent(text: &str) -> bool {
    matches!(
        text,
        "←" | "→" | "↔" | "↦" | "⇐" | "⇒" | "⇔" | "⟵" | "⟶" | "⟸" | "⟹"
    )
}

/// Whether the dictionary lists a glyph as a large operator.
/// A large operator the reader takes as one without `largeop="true"`.
fn is_listed_large_operator(ch: char) -> bool {
    crate::unicode::symbols::nary_op_to_latex(ch).is_some()
}

fn is_large_operator(text: &str) -> bool {
    single_operator_char(text)
        .is_some_and(|ch| crate::unicode::symbols::nary_op_to_latex(ch).is_some())
}

/// A bar written alone is an ordinary symbol in TeX, without sides.
fn is_ordinary_bar(kind: SymbolKind, text: &str) -> bool {
    kind == SymbolKind::Fence && matches!(text, "|" | "‖")
}

/// TeX's space around a relation.
const THICK_SPACE: &str = "0.2778em";

fn write_symbol_marked(
    w: &mut XmlWriter,
    kind: SymbolKind,
    text: &str,
    marker: Option<&'static str>,
    non_fence: bool,
) -> Result<()> {
    if !non_fence
        && (kind == SymbolKind::Ordinary && marker.is_none() && is_identifier_symbol(text)
            || is_ordinary_bar(kind, text))
    {
        return write_simple_element(w, "mi", text);
    }
    let mut elem = BytesStart::new("mo");
    symbol_attributes(kind, text, marker, non_fence, |key, value| {
        elem.push_attribute((key, value));
    });
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    w.write_event(Event::Text(BytesText::new(text)))
        .map_err(to_err)?;
    w.write_event(Event::End(BytesEnd::new("mo")))
        .map_err(to_err)
}

fn write_box_child(
    w: &mut XmlWriter,
    child: &MathNode,
    text_size: bool,
    display_style: MathStyle,
) -> Result<()> {
    if text_size {
        let mut style = BytesStart::new("mstyle");
        style.push_attribute(("displaystyle", "false"));
        style.push_attribute(("scriptlevel", "0"));
        w.write_event(Event::Start(style)).map_err(to_err)?;
    }
    write_node(
        w,
        child,
        if text_size {
            MathStyle::Text
        } else {
            display_style
        },
    )?;
    if text_size {
        w.write_event(Event::End(BytesEnd::new("mstyle")))
            .map_err(to_err)?;
    }
    Ok(())
}

fn write_simple_element(w: &mut XmlWriter, tag: &str, text: &str) -> Result<()> {
    w.write_event(Event::Start(BytesStart::new(tag)))
        .map_err(to_err)?;
    w.write_event(Event::Text(BytesText::new(text)))
        .map_err(to_err)?;
    w.write_event(Event::End(BytesEnd::new(tag)))
        .map_err(to_err)?;
    Ok(())
}

fn write_text(w: &mut XmlWriter, style: TextStyle, text: &str) -> Result<()> {
    let text = canonical_mathml_text(text);
    let mut elem = BytesStart::new("mtext");
    if style != TextStyle::Normal {
        elem.push_attribute(("mathvariant", style_to_mathvariant(style)));
    }
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    w.write_event(Event::Text(BytesText::new(text.as_ref())))
        .map_err(to_err)?;
    w.write_event(Event::End(BytesEnd::new("mtext")))
        .map_err(to_err)?;
    Ok(())
}

/// CSS width is nonnegative. A logical start margin gives a negative TeX
/// space its signed advance in a MathML layout.
/// `physical` is the full width of a space that is a TeX length, kept for the
/// reader in [`KERN_ATTRIBUTE`]: `width` is relative to the current font, the
/// only unit that follows the size a formula is shown at.
fn write_mspace(w: &mut XmlWriter, width: Rational, physical: Option<Rational>) -> Result<()> {
    let mut tag = BytesStart::new("mspace");
    let mut value = String::new();
    if width.num < 0 {
        tag.push_attribute(("width", "0em"));
        value.push_str("margin-inline-start:");
    }
    width.write_scaled_decimal(&mut value, 1);
    value.push_str("em");
    tag.push_attribute((
        if width.num < 0 { "style" } else { "width" },
        value.as_str(),
    ));
    if let Some(physical) = physical {
        let mut kern = String::new();
        physical.write_scaled_decimal(&mut kern, 10);
        kern.push_str("pt");
        tag.push_attribute((KERN_ATTRIBUTE, kern.as_str()));
    }
    w.write_event(Event::Empty(tag)).map_err(to_err)
}

/// The TeX length of a physical space on its `mspace`, in TeX points.
pub(crate) const KERN_ATTRIBUTE: &str = "data-mathema-kern";

/// The TeX length of an `mfrac` rule whose unit MathML lacks, beside the
/// `linethickness` in ems written for it.
pub(crate) const LINETHICKNESS_ATTRIBUTE: &str = "data-mathema-linethickness";

/// Marks a `\genfrac` fraction between delimiters, whose delimiters TeX
/// sizes as a fraction's (`\genfrac(){1em}{}ab`), apart from one in
/// `\left`…`\right`.
pub(crate) const FRACTION_ATTRIBUTE: &str = "data-mathema-fraction";

/// The `linethickness` of a rule in a fraction in `style` at the text size
/// `size_per_mille`, and the TeX length to keep beside it.
fn linethickness(
    thickness: crate::ast::RuleThickness,
    style: MathStyle,
    size_per_mille: u16,
) -> LineThickness {
    if thickness.is_zero() || (thickness.is_negative() && !thickness.clears_by_multiples()) {
        return LineThickness {
            text: String::from("0"),
            split: 1,
        };
    }
    // Both values in one buffer: the `linethickness`, then the TeX length.
    let mut text = String::with_capacity(24);
    let size = crate::ast::length::TextSize::per_mille(size_per_mille);
    let tex = thickness.write_mathml(&mut text, style, size);
    let split = text.len();
    if let Some((length, unit)) = tex {
        crate::ast::RuleThickness::write_tex_length(&mut text, length, unit);
    }
    LineThickness { text, split }
}

/// [`linethickness`] written in place: the value, then the TeX length's
/// attribute, up to its closing quote.
fn write_linethickness_fast(
    buf: &mut XmlBuffer,
    thickness: crate::ast::RuleThickness,
    style: MathStyle,
) {
    // Room for any length's decimals.
    const ROOM: usize = 64;
    if thickness.is_zero() || (thickness.is_negative() && !thickness.clears_by_multiples()) {
        buf.push('0');
        return;
    }
    let size = crate::ast::length::TextSize::per_mille(buf.size_per_mille);
    let tex = buf
        .target
        .push_with(ROOM, |text| thickness.write_mathml(text, style, size));
    if let Some((length, unit)) = tex {
        buf.push_str("\" ");
        buf.push_str(LINETHICKNESS_ATTRIBUTE);
        buf.push_str("=\"");
        buf.target.push_with(ROOM, |text| {
            crate::ast::RuleThickness::write_tex_length(text, length, unit);
        });
    }
}

/// A fraction's `linethickness` and the TeX length kept beside it.
struct LineThickness {
    text: String,
    split: usize,
}

impl LineThickness {
    fn value(&self) -> &str {
        &self.text[..self.split]
    }

    fn tex(&self) -> Option<&str> {
        (self.split < self.text.len()).then(|| &self.text[self.split..])
    }
}

/// The `mathvariant` of an `mi`. One of several letters is upright by itself,
/// one of a single letter italic, whatever style an `mstyle` around has
/// (MathML Core 3.2.2, where `mstyle` has no `mathvariant`).
fn identifier_variant(
    s: &str,
    font: Option<TextStyle>,
    around: Option<TextStyle>,
) -> Option<&'static str> {
    if let Some(font) = font {
        return Some(style_to_mathvariant(font));
    }
    if s.len() > 1 && s.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Some(style_to_mathvariant(around.unwrap_or(TextStyle::Normal)));
    }
    // MathML makes a lone Greek capital italic, TeX does not.
    (around == Some(TextStyle::Normal) && is_lone_letter(s)
        || around.is_none() && is_lone_greek_capital(s))
    .then_some("normal")
}

/// Whether `<mi>` makes the text italic: one letter that has an italic.
fn is_lone_letter(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(has_math_italic) && chars.next().is_none()
}

/// Whether `\mathrm` of one letter is an upright `<mi>`. A Greek capital is
/// upright without.
fn is_upright_identifier(style: TextStyle, text: &str) -> bool {
    style == TextStyle::Normal
        && !text.is_empty()
        && !is_lone_greek_capital(text)
        && single_operator_char(text).is_none_or(has_math_italic)
}

fn write_mi(w: &mut XmlWriter, s: &str) -> Result<()> {
    let mut elem = BytesStart::new("mi");
    if let Some(variant) = identifier_variant(s, w.operator_font, w.letter_style) {
        elem.push_attribute(("mathvariant", variant));
    }
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    w.write_event(Event::Text(BytesText::new(s)))
        .map_err(to_err)?;
    w.write_event(Event::End(BytesEnd::new("mi")))
        .map_err(to_err)?;
    Ok(())
}

/// Write an endpoint of a `Fenced` node with its standard MathML operator
/// form. Empty endpoints are null delimiters, represented by an empty fenced
/// operator so one-sided `\left.` / `\right.` structures survive reimport.
fn write_mo_fence(w: &mut XmlWriter, text: &str, form: Option<&str>, stretchy: bool) -> Result<()> {
    let mut elem = BytesStart::new("mo");
    elem.push_attribute(("fence", "true"));
    if let Some(form) = form {
        elem.push_attribute(("form", form));
    }
    if stretchy {
        elem.push_attribute(("stretchy", "true"));
        elem.push_attribute(("symmetric", "true"));
    }
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    w.write_event(Event::Text(BytesText::new(text)))
        .map_err(to_err)?;
    w.write_event(Event::End(BytesEnd::new("mo")))
        .map_err(to_err)?;
    Ok(())
}

/// Neutral delimiters already have a middle position here. Other glyphs,
/// including bracket-shaped middles, need their infix role to survive import.
fn middle_form(text: &str) -> Option<&'static str> {
    (!matches!(text, "" | "|" | "‖" | "∣" | "∥" | "/")).then_some("infix")
}

fn write_mo_middle(w: &mut XmlWriter, text: &str) -> Result<()> {
    write_mo_fence(w, text, middle_form(text), true)
}

fn write_mo_separator(w: &mut XmlWriter, text: &str) -> Result<()> {
    let mut elem = BytesStart::new("mo");
    elem.push_attribute(("separator", "true"));
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    w.write_event(Event::Text(BytesText::new(text)))
        .map_err(to_err)?;
    w.write_event(Event::End(BytesEnd::new("mo")))
        .map_err(to_err)?;
    Ok(())
}

fn write_literal_fence(w: &mut XmlWriter, text: &str) -> Result<()> {
    let mut elem = BytesStart::new("mo");
    elem.push_attribute(("stretchy", "false"));
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    w.write_event(Event::Text(BytesText::new(text)))
        .map_err(to_err)?;
    w.write_event(Event::End(BytesEnd::new("mo")))
        .map_err(to_err)?;
    Ok(())
}

/// A bracket-shaped symbol inside a fence is content, even when its own
/// symbol class is Open or Close. Mark it as a non-fence so a MathML reader
/// does not mistake it for another endpoint of the enclosing row.
fn write_literal_delimiter(w: &mut XmlWriter, kind: SymbolKind, text: &str) -> Result<()> {
    let marker = symbol_marker(kind, text);
    write_symbol_marked(w, kind, text, marker, true)
}

fn needs_stretchy_endpoints(open: &str, close: &str) -> bool {
    matches!((open, close), ("\\", "/") | ("/", "\\"))
}

fn fenced_content_needs_stretch(content: &[FencedItem]) -> bool {
    content.iter().any(|item| {
        matches!(
            item,
            FencedItem::Element(MathNode::Symbol(SymbolKind::Fence, text))
                if is_literal_fence_glyph(text)
        )
    })
}

fn write_mo_char(
    w: &mut XmlWriter,
    ch: char,
    movable: Option<bool>,
    color: Option<&str>,
) -> Result<()> {
    let mut elem = BytesStart::new("mo");
    if !is_listed_large_operator(ch) {
        elem.push_attribute(("largeop", "true"));
    }
    if let Some(color) = color {
        elem.push_attribute(("mathcolor", color));
    }
    if let Some(movable) = movable {
        elem.push_attribute(("movablelimits", if movable { "true" } else { "false" }));
    }
    let mut glyph = [0; 4];
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    w.write_event(Event::Text(BytesText::new(ch.encode_utf8(&mut glyph))))
        .map_err(to_err)?;
    w.write_event(Event::End(BytesEnd::new("mo")))
        .map_err(to_err)?;
    Ok(())
}

fn accent_stretchy(ch: char, wide: bool) -> &'static str {
    if wide || crate::unicode::symbols::is_arrow_accent(ch) {
        "true"
    } else {
        "false"
    }
}

fn write_accent_char(w: &mut XmlWriter, ch: char, wide: bool) -> Result<()> {
    let mut elem = BytesStart::new("mo");
    elem.push_attribute(("stretchy", accent_stretchy(ch, wide)));
    let mut glyph = [0; 4];
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    w.write_event(Event::Text(BytesText::new(ch.encode_utf8(&mut glyph))))
        .map_err(to_err)?;
    w.write_event(Event::End(BytesEnd::new("mo")))
        .map_err(to_err)
}

#[inline]
fn mathml_accent_glyph(ch: char) -> char {
    match ch {
        '\u{0304}' => '\u{203E}',
        _ => ch,
    }
}

/// An explicitly movable integral cannot be represented by the default TeX
/// n-ary placement. Its generic under/over node carries the MathML attribute.
fn write_limit_base(
    w: &mut XmlWriter,
    node: &MathNode,
    movable: bool,
    display_style: MathStyle,
) -> Result<()> {
    match node {
        MathNode::Color { color, content } if crate::css_colors::paint::is_css_color(color) => {
            if let MathNode::Symbol(SymbolKind::LargeOp, text) = &**content
                && let Some(ch) = single_operator_char(text)
            {
                return write_mo_char(w, ch, Some(movable), Some(color));
            }
            let mut style = BytesStart::new("mstyle");
            style.push_attribute(("mathcolor", color.as_str()));
            w.write_event(Event::Start(style)).map_err(to_err)?;
            write_limit_base(w, content, movable, display_style)?;
            w.write_event(Event::End(BytesEnd::new("mstyle")))
                .map_err(to_err)
        },
        MathNode::Operator(attr) => write_named_operator(
            w,
            &attr.name,
            if movable {
                LimitStyle::Default
            } else {
                LimitStyle::AboveBelow
            },
            true,
        ),
        MathNode::MathAtom {
            atom_type: MathAtomType::Op,
            content,
        } => write_atom_group(w, content, "OP", movable, display_style),
        MathNode::StructuredOperator { content, form } => {
            write_structured_operator_group(w, content, *form, movable, display_style)
        },
        MathNode::Symbol(SymbolKind::LargeOp, text) if movable => {
            if let Some(ch) = single_operator_char(text) {
                write_mo_char(w, ch, Some(true), None)
            } else {
                write_argument(w, node, display_style)
            }
        },
        MathNode::Row(children) if movable && is_idotsint(children) => {
            let mut group = BytesStart::new("mrow");
            group.push_attribute(("data-mathema-limits", "movable"));
            w.write_event(Event::Start(group)).map_err(to_err)?;
            write_nodes(w, children, display_style, false)?;
            w.write_event(Event::End(BytesEnd::new("mrow")))
                .map_err(to_err)
        },
        MathNode::Row(children) if children.len() == 1 => {
            w.write_event(Event::Start(BytesStart::new("mrow")))
                .map_err(to_err)?;
            write_limit_base(w, &children[0], movable, display_style)?;
            w.write_event(Event::End(BytesEnd::new("mrow")))
                .map_err(to_err)
        },
        _ => write_argument(w, node, display_style),
    }
}

/// A `\big`-family delimiter: its MathJax size and its glyph.
struct BigDelim<'a> {
    size: &'static str,
    glyph: &'a str,
}

/// The `minsize`/`maxsize` MathJax writes for a `\big`-family scale factor.
fn big_delim_size(factor: Rational) -> Option<&'static str> {
    BIG_DELIM_SIZES
        .iter()
        .find(|big| big.scale == factor)
        .map(|big| big.mathjax)
}

fn big_delim(factor: Rational, content: &MathNode) -> Option<BigDelim<'_>> {
    let MathNode::Symbol(SymbolKind::Open | SymbolKind::Close | SymbolKind::Fence, glyph) = content
    else {
        return None;
    };
    Some(BigDelim {
        size: big_delim_size(factor)?,
        glyph,
    })
}

fn big_delim_fast(arena: &AstArena, factor: Rational, content: NodeId) -> Option<BigDelim<'_>> {
    let CompactNode::Symbol(SymbolKind::Open | SymbolKind::Close | SymbolKind::Fence, sid) =
        *arena.node(content)
    else {
        return None;
    };
    Some(BigDelim {
        size: big_delim_size(factor)?,
        glyph: arena.str_val(sid),
    })
}

/// MathJax's TeX class for `\bigl`, `\bigr` and `\bigm`.
fn big_delim_class(atom: MathAtomType) -> Option<&'static str> {
    match atom {
        MathAtomType::Open => Some("OPEN"),
        MathAtomType::Close => Some("CLOSE"),
        MathAtomType::Rel => Some("REL"),
        _ => None,
    }
}

/// Write a sized delimiter as MathJax does: a fixed-size stretchy `<mo>` in
/// an `<mrow>` that records the TeX class of `\big`/`\bigl`/`\bigr`/`\bigm`.
fn write_big_delim(w: &mut XmlWriter, class: &str, delim: BigDelim<'_>) -> Result<()> {
    let mut group = BytesStart::new("mrow");
    group.push_attribute(("data-mjx-texclass", class));
    w.write_event(Event::Start(group)).map_err(to_err)?;
    let mut elem = BytesStart::new("mo");
    elem.push_attribute(("minsize", delim.size));
    elem.push_attribute(("maxsize", delim.size));
    elem.push_attribute(("fence", "true"));
    elem.push_attribute(("stretchy", "true"));
    elem.push_attribute(("symmetric", "true"));
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    w.write_event(Event::Text(BytesText::new(delim.glyph)))
        .map_err(to_err)?;
    w.write_event(Event::End(BytesEnd::new("mo")))
        .map_err(to_err)?;
    w.write_event(Event::End(BytesEnd::new("mrow")))
        .map_err(to_err)
}

fn write_big_delim_fast(buf: &mut XmlBuffer, class: &str, delim: BigDelim<'_>) {
    buf.push_str(r#"<mrow data-mjx-texclass=""#);
    buf.push_str(class);
    buf.push_str(r#""><mo minsize=""#);
    buf.push_str(delim.size);
    buf.push_str(r#"" maxsize=""#);
    buf.push_str(delim.size);
    buf.push_str(r#"" fence="true" stretchy="true" symmetric="true">"#);
    xml_escape_into(buf, delim.glyph);
    buf.push_str("</mo>");
    close_tag(buf, "mrow");
}

/// Whether an ordinary atom around `content` is written as MathJax's ORD
/// row: TeX's empty `{}`, a name (`\mathord{\operatorname{…}}`) or a group
/// of another atom (`{\sum x}`). A letter, number or symbol is written as
/// itself (a delimiter too, unless its marker cannot class it, see
/// [`ord_delimiter`]), and a list (`\mathord{Vc}`), leading scripts or
/// another atom as before. A list that holds the ORD row of an operator with
/// its body (`\mathord{{\sum x}1}`) is one too: the reader would open the
/// plain row of ordinary atoms, which LaTeX writes as a group of them.
/// So is an operator that U+2061 ends (`{\sum⁡}`), a group of one atom.
fn ord_group(content: &MathNode) -> bool {
    match content {
        MathNode::Row(children) => {
            children.is_empty()
                || is_idotsint(children)
                || matches!(children.as_slice(), [
                    MathNode::Nary { .. }
                        | MathNode::PreScripts { .. }
                        | MathNode::Symbol(SymbolKind::LargeOp, _),
                    MathNode::Symbol(_, apply),
                ] if apply == "\u{2061}")
                || children.iter().any(|child| {
                    matches!(child, MathNode::MathAtom {
                        atom_type: MathAtomType::Ord,
                        content,
                    } if matches!(**content, MathNode::Nary { .. }))
                })
        },
        MathNode::Symbol(..)
        | MathNode::Identifier(_)
        | MathNode::Number(_)
        | MathNode::PreScripts { .. }
        | MathNode::MathAtom { .. } => false,
        _ => true,
    }
}

/// Whether `children` are the `∫⋯∫` of `\idotsint`.
fn is_idotsint(children: &[MathNode]) -> bool {
    matches!(
        children,
        [
            MathNode::Symbol(SymbolKind::LargeOp, a),
            MathNode::Symbol(SymbolKind::Ordinary, dots),
            MathNode::Symbol(SymbolKind::LargeOp, b),
        ]
            if a == "\u{222B}" && b == "\u{222B}" && dots == "\u{22EF}"
    )
}

/// [`ord_group`] for compact trees.
fn ord_group_c(arena: &AstArena, content: NodeId) -> bool {
    match *arena.node(content) {
        CompactNode::Row(span) => {
            span.is_empty()
                // `\idotsint`, an operator, is an ordinary atom in a group.
                || crate::ast::normalize::is_idotsint_ids(arena, arena.children(span))
                || matches!(*arena.children(span), [operator, apply]
                    if matches!(*arena.node(operator), CompactNode::Nary { .. }
                        | CompactNode::PreScripts { .. }
                        | CompactNode::Symbol(SymbolKind::LargeOp, _))
                        && matches!(*arena.node(apply), CompactNode::Symbol(_, sid)
                            if arena.str_val(sid) == "\u{2061}"))
                || arena.children(span).iter().any(|&child| {
                    matches!(*arena.node(child), CompactNode::MathAtom {
                        atom_type: MathAtomType::Ord,
                        content,
                    } if matches!(*arena.node(content), CompactNode::Nary { .. }))
                })
        },
        CompactNode::Symbol(..)
        | CompactNode::Identifier(_)
        | CompactNode::Number(_)
        | CompactNode::PreScripts { .. }
        | CompactNode::MathAtom { .. } => false,
        _ => true,
    }
}

/// Whether `kind` is a delimiter's, which written alone as an `<mo>` the
/// reader pairs as a fence (`\left[0,1{[}\right.`): an ordinary one is
/// written in an ORD row.
fn ord_delimiter(kind: SymbolKind) -> bool {
    matches!(
        kind,
        SymbolKind::Open | SymbolKind::Close | SymbolKind::Fence
    )
}

/// Whether an ordinary atom holds leading scripts on an atom of another class
/// in their group, as normalization settles `\mathord{{}_{2}\lneq}`: it is
/// MathJax's ORD row, where a plain `<mrow>` would be read back as the group
/// alone, without the atom.
fn ord_prescripts_group_c(arena: &AstArena, content: NodeId) -> bool {
    matches!(*arena.node(content), CompactNode::Row(span)
        if matches!(*arena.children(span), [only]
            if crate::ast::normalize::is_classed_prescripts(arena, only)))
}

/// Whether an ordinary atom of one symbol of `kind` is written in an ORD row:
/// a delimiter ([`ord_delimiter`]), and a large operator, whose `<mo>` alone
/// the reader takes for the operator (`{}_{1}{\sum}`, MathJax's
/// `<mrow data-mjx-texclass="ORD"><mo>∑</mo></mrow>`).
fn ord_symbol_in_row(kind: SymbolKind) -> bool {
    ord_delimiter(kind) || kind == SymbolKind::LargeOp
}

fn annotated_atom_class(atom: MathAtomType) -> Option<&'static str> {
    match atom {
        MathAtomType::Op => Some("OP"),
        MathAtomType::Open => Some("OPEN"),
        MathAtomType::Close => Some("CLOSE"),
        _ => None,
    }
}

fn write_atom_group(
    w: &mut XmlWriter,
    content: &MathNode,
    class: &str,
    movable: bool,
    display_style: MathStyle,
) -> Result<()> {
    let mut group = BytesStart::new("mrow");
    group.push_attribute(("data-mjx-texclass", class));
    if movable {
        group.push_attribute(("data-mathema-limits", "movable"));
    }
    w.write_event(Event::Start(group)).map_err(to_err)?;
    if let MathNode::Row(children) = content {
        write_nodes(w, children, display_style, false)?;
    } else {
        write_node(w, content, display_style)?;
    }
    w.write_event(Event::End(BytesEnd::new("mrow")))
        .map_err(to_err)
}

fn structured_operator_marker(form: OperatorNameForm) -> &'static str {
    match form {
        OperatorNameForm::Unstarred => "unstarred",
        OperatorNameForm::Starred(LimitStyle::Default) => "starred-default",
        OperatorNameForm::Starred(LimitStyle::AboveBelow) => "starred-limits",
        OperatorNameForm::Starred(LimitStyle::SubSup) => "starred-nolimits",
    }
}

fn write_structured_operator_group(
    w: &mut XmlWriter,
    content: &MathNode,
    form: OperatorNameForm,
    movable: bool,
    display_style: MathStyle,
) -> Result<()> {
    let mut group = BytesStart::new("mrow");
    group.push_attribute(("data-mjx-texclass", "OP"));
    group.push_attribute((
        "data-mathema-structured-operator",
        structured_operator_marker(form),
    ));
    if movable {
        group.push_attribute(("data-mathema-limits", "movable"));
    }
    w.write_event(Event::Start(group)).map_err(to_err)?;
    w.with_operator_font(Some(TextStyle::Normal), |w| match content {
        MathNode::Row(children) => write_nodes(w, children, display_style, false),
        _ => write_node(w, content, display_style),
    })?;
    w.write_event(Event::End(BytesEnd::new("mrow")))
        .map_err(to_err)
}

fn write_named_operator(
    w: &mut XmlWriter,
    name: &str,
    limits: LimitStyle,
    scripted: bool,
) -> Result<()> {
    let mut token = BytesStart::new("mo");
    operator_attributes(name, limits, scripted, |key, value| {
        token.push_attribute((key, value));
    });
    w.write_event(Event::Start(token)).map_err(to_err)?;
    w.write_event(Event::Text(BytesText::new(name)))
        .map_err(to_err)?;
    w.write_event(Event::End(BytesEnd::new("mo")))
        .map_err(to_err)
}

/// The attributes of a function name's `<mo>`, which MathML's dictionary
/// would space as a relation.
fn operator_attributes(
    name: &str,
    limits: LimitStyle,
    scripted: bool,
    mut attribute: impl FnMut(&'static str, &'static str),
) {
    if let Some(value) = named_movable_attr(limits) {
        attribute("movablelimits", value);
    }
    if needs_operator_marker(name, limits, scripted) {
        attribute("data-mathema-operator", "name");
    }
    attribute("lspace", crate::unicode::operators::OPERATOR_NAME_SPACE);
    attribute("rspace", crate::unicode::operators::OPERATOR_NAME_SPACE);
}

/// Whether a function is `<mi>name</mi>`, with U+2061 after it and its
/// scripts, and reads back as it is. `<mi>` has no limits.
fn is_identifier_function(name: &str, limits: LimitStyle, scripted: bool, plain: bool) -> bool {
    let movable = crate::unicode::symbols::operator_has_limits(name);
    let limits = match limits {
        LimitStyle::SubSup => !movable,
        LimitStyle::Default => movable && !scripted,
        LimitStyle::AboveBelow => false,
    };
    let mut chars = name.chars();
    let readable = match (chars.next(), chars.next()) {
        (Some(first), None) => plain && has_math_italic(first) && !is_lone_greek_capital(name),
        (Some(_), Some(_)) => crate::unicode::operators::trim_operator(name) == name,
        (None, _) => false,
    };
    limits && readable
}

const UPRIGHT: &str = r#"<mi mathvariant="normal">"#;

/// The opening tag of a function's `<mi>`: one letter needs a variant to be
/// upright, and a name that LaTeX has no command for is marked.
fn function_tag(name: &str, plain: bool) -> &'static str {
    if name.chars().nth(1).is_none() {
        r#"<mi mathvariant="normal" data-mathema-operator="name">"#
    } else if plain && crate::unicode::symbols::is_operator_command(name) {
        "<mi>"
    } else {
        r#"<mi data-mathema-operator="name">"#
    }
}

/// Write an unscripted function name.
fn write_function(w: &mut XmlWriter, name: &str, limits: LimitStyle) -> Result<()> {
    if !is_identifier_function(name, limits, false, w.plain_font()) {
        return write_named_operator(w, name, limits, false);
    }
    w.function_at = w.written();
    write_function_identifier(w, name)
}

fn write_function_identifier(w: &mut XmlWriter, name: &str) -> Result<()> {
    write_raw(w, function_tag(name, w.plain_font()))?;
    w.write_event(Event::Text(BytesText::new(name)))
        .map_err(to_err)?;
    w.close("mi")
}

/// Write text that is XML already.
fn write_raw(w: &mut XmlWriter, xml: &str) -> Result<()> {
    w.write_event(Event::Text(BytesText::from_escaped(xml)))
        .map_err(to_err)
}

/// `\bmod`, as MathJax writes it.
const BMOD: &str = r#"<mo lspace="0.2778em" rspace="0.2778em">mod</mo>"#;

fn is_bmod(atom: MathAtomType, name: &str, limits: LimitStyle) -> bool {
    atom == MathAtomType::Bin && name == "mod" && limits == LimitStyle::SubSup
}

/// What a node means to the space of a function beside it.
#[derive(Clone, Copy, PartialEq)]
enum Beside {
    /// A space, which TeX looks through.
    Space,
    /// Written as `<mi>` and U+2061.
    Function,
    /// An operator whose body ends in one, or in an operand.
    TailFunction,
    TailOperand,
    Operand,
    Close,
    Relation,
    /// Spaced by its own element, or not at all.
    Other,
}

fn beside_symbol(kind: SymbolKind, text: &str) -> Beside {
    let kind = if xml_chars::has_non_xml_char(text) {
        read_back_kind(kind, text)
    } else {
        kind
    };
    match kind {
        SymbolKind::Ordinary | SymbolKind::Alphabetic | SymbolKind::Fence => Beside::Operand,
        SymbolKind::Close => Beside::Close,
        // A bracket in a relation's class reads back as the bracket, which
        // MathML does not space: its spaces are not the writer's to change.
        SymbolKind::Relation if is_listed_bracket(text) => Beside::Other,
        SymbolKind::Relation => Beside::Relation,
        _ => Beside::Other,
    }
}

/// A glyph whose `<mo>` the reader always takes as an opening or closing
/// bracket, whatever class it is marked with.
fn is_listed_bracket(text: &str) -> bool {
    crate::unicode::operators::is_listed_bracket(text)
}

fn beside_atom(atom: MathAtomType, symbol: bool) -> Beside {
    match atom {
        MathAtomType::Rel if symbol => Beside::Relation,
        MathAtomType::Ord | MathAtomType::Inner => Beside::Operand,
        MathAtomType::Close => Beside::Close,
        _ => Beside::Other,
    }
}

/// A base with scripts, whose own element the scripts are around.
fn beside_scripted(base: Beside) -> Beside {
    match base {
        Beside::Function | Beside::Relation => Beside::Other,
        // Scripts make an atom of a space.
        Beside::Space => Beside::Operand,
        // Written as a row.
        Beside::TailFunction | Beside::TailOperand => Beside::Operand,
        base => base,
    }
}

/// An operator with this body, which is its end.
fn beside_body(body: Beside) -> Beside {
    match body {
        Beside::Function | Beside::TailFunction => Beside::TailFunction,
        Beside::Operand | Beside::Close | Beside::TailOperand => Beside::TailOperand,
        _ => Beside::Other,
    }
}

fn beside_operator(name: &str, limits: LimitStyle, scripted: bool) -> Beside {
    if is_identifier_function(name, limits, scripted, true) {
        Beside::Function
    } else {
        Beside::Other
    }
}

fn beside(node: &MathNode) -> Beside {
    match node {
        MathNode::Operator(attr) => beside_operator(&attr.name, attr.limit_style, false),
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. } => match &**base {
            MathNode::Operator(attr) => beside_operator(&attr.name, attr.limit_style, true),
            base => match beside(base) {
                Beside::Function => Beside::Function,
                base => beside_scripted(base),
            },
        },
        MathNode::Overscript { base, .. }
        | MathNode::Underscript { base, .. }
        | MathNode::UnderOver { base, .. }
        | MathNode::PreScripts { base, .. } => beside_scripted(beside(base)),
        MathNode::Symbol(_, text) if text == "\u{2061}" => Beside::Space,
        MathNode::Symbol(kind, text) => beside_symbol(*kind, text),
        MathNode::MathAtom { atom_type, content } => match &**content {
            MathNode::Space(_) | MathNode::ExplicitSpace { .. } => Beside::Space,
            // Written as an empty row, which reads back as nothing.
            content if is_blank(content) => Beside::Other,
            // The inner atom is the one written.
            inner @ MathNode::MathAtom { .. } => beside(inner),
            // A bracket is written as one, which reads back without the class.
            content => beside_atom(
                *atom_type,
                matches!(content, MathNode::Symbol(_, text) if !is_listed_bracket(text)),
            ),
        },
        // A size ends no list, and U+2061 has no width.
        MathNode::Space(_) | MathNode::ExplicitSpace { .. } | MathNode::SizeSwitch(_) => {
            Beside::Space
        },
        MathNode::Nary { body, .. } => beside_body(beside(body)),
        MathNode::StructuredOperator { .. } | MathNode::StyleSwitch(_) | MathNode::LineBreak => {
            Beside::Other
        },
        MathNode::Row(_) if is_blank(node) => Beside::Other,
        _ => Beside::Operand,
    }
}

/// Compact counterpart of [`beside`].
fn beside_fast(arena: &AstArena, id: NodeId) -> Beside {
    match *arena.node(id) {
        CompactNode::Operator { name, limits } => {
            beside_operator(arena.str_val(name), limits, false)
        },
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => match *arena.node(base) {
            CompactNode::Operator { name, limits } => {
                beside_operator(arena.str_val(name), limits, true)
            },
            _ => match beside_fast(arena, base) {
                Beside::Function => Beside::Function,
                base => beside_scripted(base),
            },
        },
        CompactNode::Overscript { base, .. }
        | CompactNode::Underscript { base, .. }
        | CompactNode::UnderOver { base, .. }
        | CompactNode::PreScripts { base, .. } => beside_scripted(beside_fast(arena, base)),
        CompactNode::Symbol(_, sid) if arena.str_val(sid) == "\u{2061}" => Beside::Space,
        CompactNode::Symbol(kind, sid) => beside_symbol(kind, arena.str_val(sid)),
        CompactNode::MathAtom { atom_type, content } => match arena.node(content) {
            CompactNode::Space(_) => Beside::Space,
            _ if is_blank_fast(arena, content) => Beside::Other,
            // The inner atom is the one written.
            CompactNode::MathAtom { .. } => beside_fast(arena, content),
            // A bracket is written as one, which reads back without the class.
            content => beside_atom(
                atom_type,
                matches!(*content, CompactNode::Symbol(_, sid) if !is_listed_bracket(arena.str_val(sid))),
            ),
        },
        CompactNode::Space(_) | CompactNode::SizeScale(_) => Beside::Space,
        CompactNode::Nary { body, .. } if body.is_some() => beside_body(beside_fast(arena, body)),
        CompactNode::Nary { .. } => Beside::Other,
        CompactNode::StructuredOperator { .. }
        | CompactNode::StyleSwitch(_)
        | CompactNode::Newline => Beside::Other,
        CompactNode::Row(_) if is_blank_fast(arena, id) => Beside::Other,
        _ => Beside::Operand,
    }
}

/// Whether [`space_function`] may space a node: a function or a relation.
/// Rows without one skip finding what is beside each node.
fn may_be_spaced(node: &MathNode) -> bool {
    match node {
        MathNode::Operator(_) | MathNode::Nary { .. } => true,
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. } => matches!(
            **base,
            MathNode::Operator(_)
                | MathNode::Subscript { .. }
                | MathNode::Superscript { .. }
                | MathNode::SubSup { .. }
        ),
        MathNode::Symbol(SymbolKind::Relation, _) | MathNode::MathAtom { .. } => true,
        _ => false,
    }
}

/// Arena form of [`may_be_spaced`].
fn may_be_spaced_fast(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Operator { .. } | CompactNode::Nary { .. } => true,
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => matches!(
            arena.node(base),
            CompactNode::Operator { .. }
                | CompactNode::Subscript { .. }
                | CompactNode::Superscript { .. }
                | CompactNode::SubSup { .. }
        ),
        CompactNode::Symbol(SymbolKind::Relation, _) | CompactNode::MathAtom { .. } => true,
        _ => false,
    }
}

/// Whether [`space_function`] may space the node at `index`: most nodes are no
/// function, and most relations have none beside them.
#[inline]
fn is_spaced_by_neighbors(arena: &AstArena, row: &[NodeId], index: usize) -> bool {
    let scripted = |id: NodeId| {
        matches!(
            arena.node(id),
            CompactNode::Operator { .. }
                | CompactNode::Subscript { .. }
                | CompactNode::Superscript { .. }
                | CompactNode::SubSup { .. }
        )
    };
    let relation = |id: &NodeId| {
        matches!(
            arena.node(*id),
            CompactNode::Symbol(SymbolKind::Relation, _)
                | CompactNode::MathAtom { .. }
                | CompactNode::Space(_)
                | CompactNode::SizeScale(_)
        )
    };
    match *arena.node(row[index]) {
        CompactNode::Operator { .. } | CompactNode::Nary { .. } => true,
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => scripted(base),
        CompactNode::Symbol(SymbolKind::Relation, _) | CompactNode::MathAtom { .. } => {
            row.get(index + 1).is_some_and(relation) || index > 0 && relation(&row[index - 1])
        },
        _ => false,
    }
}

/// Whether a node is a row of nothing.
fn is_blank(node: &MathNode) -> bool {
    matches!(node, MathNode::Row(children) if children.iter().all(is_blank))
}

fn is_blank_fast(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Row(span) => arena
            .children(span)
            .iter()
            .all(|&child| is_blank_fast(arena, child)),
        _ => false,
    }
}

/// What is beside a node, looking through the first few spaces.
fn nearest<'a, T: 'a>(
    nodes: impl Iterator<Item = &'a T>,
    beside: impl Fn(&T) -> Beside,
) -> Option<Beside> {
    nodes
        .take(8)
        .map(beside)
        .find(|&other| other != Beside::Space)
}

/// Give the function at `index` of a row, written from byte `at`, TeX's thin
/// space beside operands: margins, as `<mi>` has no space attributes. Between
/// two relations (`:=`) there is no space.
#[inline]
fn space_function<T, W>(
    w: &mut MathOutput<W>,
    at: usize,
    row: &[T],
    index: usize,
    beside: impl Fn(&T) -> Beside,
) -> Result<()>
where
    MathOutput<W>: RowOutput,
{
    // Spaces are given beside neighbours, which a lone node has none of.
    if row.len() < 2 {
        return Ok(());
    }
    let this = beside(&row[index]);
    match this {
        Beside::Function | Beside::TailFunction => {},
        Beside::Relation => {
            let follows = nearest(row[..index].iter().rev(), &beside) == Some(Beside::Relation);
            if follows {
                w.remove_space(at, SpaceSide::Left)?;
            // One space of each operator stays, or the reader takes it for
            // an ordinary symbol.
            } else if nearest(row[index + 1..].iter(), &beside) == Some(Beside::Relation) {
                w.remove_space(at, SpaceSide::Right)?;
            }
            return Ok(());
        },
        _ => return Ok(()),
    }
    let next = nearest(row[index + 1..].iter(), &beside);
    let after = matches!(next, Some(Beside::Operand | Beside::Function));
    if this == Beside::TailFunction {
        return w.space_around(w.function_at(), false, after);
    }
    let before = nearest(row[..index].iter().rev(), &beside);
    let before = matches!(
        before,
        Some(Beside::Operand | Beside::Close | Beside::TailOperand)
    );
    w.space_around(at, before, after)
}

// ── Function application intent ──────────────────────────────────────
//
// Mathema keeps U+2061 FUNCTION APPLICATION where the input has it and
// never invents it: TeX's `\sin x` has none. With
// [`Config::function_intent`](crate::Config::function_intent) a named
// function and its argument are written as a MathML 4 application instead,
// which assistive technology that implements `intent` reads as one:
//
//     <mrow intent="$f:function($x)"><mi arg="f">Var</mi><mi arg="x">X</mi></mrow>
//
// `:function` is defined only for the head of an application (MathML 4
// §5.3, "Applicability: intent function head"); on the name alone it means
// nothing, so the `mrow` that holds both is what carries it. The reader
// reads such an `mrow` back as its two children. The standard profile is
// MathML 3 and writes none (`write_with_options_validated`).

/// The `intent` of the `mrow` around a function and its argument.
pub(crate) const FUNCTION_INTENT: &str = "$f:function($x)";
const FUNCTION_INTENT_OPEN: &str = "<mrow intent=\"$f:function($x)\">";
const FUNCTION_ARG: &str = " arg=\"f\"";
const ARGUMENT_ARG: &str = " arg=\"x\"";

/// Function names that assistive technology reads as functions without
/// help: the one-word names of MathCAT's `TrigFunctionNames` and
/// `AdditionalFunctionNames` (Rules/definitions.yaml), which hold all of
/// TeX's operator names. MathCAT, the reader that implements `intent`,
/// compares them in lower case; spaces (`lim sup`) are ignored here. For
/// these an application says less than the name alone: MathCAT reads
/// `<mi>sin</mi><mi>x</mi>` as "sine x" but the application as "sin of x",
/// and `tr A` as "trace of A" but "tr of A".
fn is_known_function_name(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "amp",
        "amplitude",
        "antilog",
        "antilogarithm",
        "arc",
        "arccos",
        "arccosec",
        "arccosech",
        "arccosh",
        "arccot",
        "arccotan",
        "arccotanh",
        "arccoth",
        "arccsc",
        "arccsch",
        "arcsec",
        "arcsech",
        "arcsin",
        "arcsinh",
        "arctan",
        "arctang",
        "arctanh",
        "arg",
        "argument",
        "cis",
        "colog",
        "cologarithm",
        "cos",
        "cosec",
        "cosech",
        "cosecant",
        "cosh",
        "cosine",
        "cot",
        "cotan",
        "cotangent",
        "cotanh",
        "coth",
        "covers",
        "coversine",
        "csc",
        "csch",
        "ctn",
        "ctnh",
        "deg",
        "det",
        "determinant",
        "dim",
        "div",
        "erf",
        "exp",
        "exponential",
        "expt",
        "exsec",
        "exsecant",
        "gcd",
        "grad",
        "gradient",
        "hav",
        "haversine",
        "hom",
        "im",
        "inf",
        "injlim",
        "ker",
        "lcm",
        "lg",
        "lim",
        "liminf",
        "limit",
        "limsup",
        "ln",
        "log",
        "logarithm",
        "max",
        "maximum",
        "min",
        "minimum",
        "pr",
        "projlim",
        "rank",
        "re",
        "rg",
        "rot",
        "sec",
        "secant",
        "sech",
        "sgn",
        "sin",
        "sine",
        "sinh",
        "sup",
        "supremum",
        "tan",
        "tang",
        "tangent",
        "tanh",
        "tg",
        "tr",
        "vers",
        "versine",
        "\u{2111}",
        "\u{211C}",
        // An operator, not a function (`\pmod{n}`).
        "mod",
    ];
    // The longest name has 13 letters.
    let mut key = [0u8; 16];
    let mut len = 0;
    let is_part = |ch: &char| !crate::unicode::operators::is_written_space(*ch);
    for ch in name.chars().filter(is_part) {
        if !ch.is_ascii() {
            let letters = || {
                name.chars()
                    .filter(is_part)
                    .map(|ch| ch.to_ascii_lowercase())
            };
            return NAMES.iter().any(|known| letters().eq(known.chars()));
        }
        let Some(slot) = key.get_mut(len) else {
            return false;
        };
        *slot = ch.to_ascii_lowercase() as u8;
        len += 1;
    }
    NAMES.iter().any(|known| known.as_bytes() == &key[..len])
}

/// What a node is to a function application.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Applied {
    /// A named function (perhaps with scripts) that is not
    /// [known](is_known_function_name): what an application is written for.
    Head,
    /// Any other named function.
    Function,
    /// A fence, `\left(…\right)`: an argument by itself.
    Fence,
    /// One operand: an identifier, a number, a fraction, a root, or one of
    /// these (or a fence) with scripts or an accent.
    Operand,
    /// A closing bracket.
    Close,
    /// A style or size switch, or an empty row: nothing between the nodes
    /// around it.
    Switch,
    /// A fence that may read back as a plain row: no argument, and what a
    /// function after it may be infix to.
    Bracketed,
    /// A binary operator, a relation, punctuation or a line break, which
    /// ends an operand before it.
    Ends,
    /// A large operator whose body ends with a function or with what ends an
    /// operand: a function after it starts plainly, as after that body, but
    /// what comes first, the operator, ends no argument before it.
    Opens,
    Other,
}

fn applied_name(name: &str) -> Applied {
    // A name with no letter or digit (an invisible operator, a symbol) is
    // written as an operator, which reads back as none.
    if !name.chars().any(char::is_alphanumeric) {
        Applied::Other
    } else if !is_known_function_name(name) {
        Applied::Head
    } else {
        Applied::Function
    }
}

/// A fence is an argument when the MathML reader reads it back as one
/// whatever it holds: its delimiters are a pair (`(` and `)`), or the same
/// bar twice. Others (`\left*x\right|`) may read back as a plain row, so
/// they are no argument, but still nothing a function follows.
fn applied_fence(open: &str, close: &str) -> Applied {
    let pair = crate::unicode::operators::closing_fence(open) == Some(close)
        || matches!((open, close), ("|", "|") | ("\u{2016}", "\u{2016}"));
    if pair {
        Applied::Fence
    } else {
        Applied::Bracketed
    }
}

/// What a large operator is beside what follows, given what its body,
/// written after it, ends with: never an argument, but an operand or a
/// bracket there keeps a function after it from being marked, as it would
/// once the MathML is read back with the body beside it, and a function or
/// an operator there lets one be marked (`\int\operatorname{supp}
/// \operatorname{supp} Y`), as it would then too.
fn applied_nary_body(last: Applied) -> Applied {
    match last {
        Applied::Operand | Applied::Fence | Applied::Close | Applied::Bracketed => {
            Applied::Bracketed
        },
        Applied::Head | Applied::Function | Applied::Ends | Applied::Opens => Applied::Opens,
        _ => Applied::Other,
    }
}

/// An identifier is an operand, unless the MathML reader reads it back as a
/// bracket (`<mi>|</mi>` is a fence, as in TeX).
fn applied_identifier(text: &str) -> Applied {
    match text.trim() {
        "|" | "\u{2223}" | "\u{2016}" | "\u{2225}" => Applied::Other,
        _ => Applied::Operand,
    }
}

/// The class the `<mo>` of a symbol reads back with. A binary operator,
/// relation or punctuation whose text no marker can give that class
/// (`<mo separator="true">(</mo>`) has the class of its text.
fn read_back_kind(kind: SymbolKind, text: &str) -> SymbolKind {
    match kind {
        SymbolKind::BinaryOp | SymbolKind::Relation | SymbolKind::Punctuation
            if symbol_marker(kind, text).is_none() =>
        {
            crate::unicode::operators::mo_class(text).kind
        },
        _ => kind,
    }
}

fn applied_symbol(kind: SymbolKind, text: &str) -> Applied {
    match read_back_kind(kind, text) {
        SymbolKind::Alphabetic => Applied::Operand,
        SymbolKind::Close => Applied::Close,
        SymbolKind::BinaryOp | SymbolKind::Relation | SymbolKind::Punctuation => Applied::Ends,
        // An ordinary symbol, U+2061 among them, is no argument.
        _ => Applied::Other,
    }
}

fn applied_atom(atom: MathAtomType) -> Applied {
    match atom {
        MathAtomType::Close => Applied::Close,
        MathAtomType::Bin | MathAtomType::Rel | MathAtomType::Punct => Applied::Ends,
        _ => Applied::Other,
    }
}

/// A class atom whose class MathML has no way to write (`\mathbin{x}`,
/// `\mathord{x}`, `\mathinner{x}`) is written as its content, which is then
/// what is read back (`<mi>x</mi>`, an operand): the content's class, not
/// the atom's. An inner atom is always written so.
fn applied_atom_content(atom: MathAtomType, written_as_content: bool, content: Applied) -> Applied {
    if atom == MathAtomType::Inner || written_as_content && atom_symbol_kind(atom).is_some() {
        content
    } else {
        applied_atom(atom)
    }
}

/// A node with scripts: a function with them is one, and an operand with
/// them is one if its base is a plain one.
fn applied_scripted(base: Applied) -> Applied {
    match base {
        Applied::Head
        | Applied::Function
        | Applied::Operand
        | Applied::Fence
        | Applied::Bracketed => base,
        _ => Applied::Other,
    }
}

pub(crate) fn applied_fast(arena: &AstArena, id: NodeId) -> Applied {
    match *arena.node(id) {
        CompactNode::Operator { name, .. } => applied_name(arena.str_val(name)),
        CompactNode::Identifier(text) => applied_identifier(arena.str_val(text)),
        CompactNode::Number(_) => Applied::Operand,
        CompactNode::Fraction { .. } | CompactNode::Sqrt(_) | CompactNode::Root { .. } => {
            Applied::Operand
        },
        CompactNode::Fenced { open, close, .. } => {
            applied_fence(arena.str_val(open), arena.str_val(close))
        },
        CompactNode::Symbol(kind, text) => applied_symbol(kind, arena.str_val(text)),
        CompactNode::MathAtom { atom_type, content } => {
            let written_as_content = match *arena.node(content) {
                CompactNode::Operator { name, limits } => {
                    atom_type != MathAtomType::Ord
                        && !is_bmod(atom_type, arena.str_val(name), limits)
                },
                CompactNode::Symbol(_, text) => atom_symbol_kind(atom_type)
                    .is_none_or(|kind| atom_marker(kind, arena.str_val(text)).is_none()),
                CompactNode::Scaled { factor, content } => {
                    big_delim_class(atom_type).is_none()
                        || big_delim_fast(arena, factor, content).is_none()
                },
                // `{}`, an atom of its own.
                CompactNode::Row(span) => !span.is_empty(),
                _ => true,
            };
            applied_atom_content(atom_type, written_as_content, applied_fast(arena, content))
        },
        CompactNode::Newline => Applied::Ends,
        CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_) => Applied::Switch,
        CompactNode::Row(span) if arena.children(span).is_empty() => Applied::Switch,
        CompactNode::Subscript { base, .. }
        | CompactNode::Superscript { base, .. }
        | CompactNode::SubSup { base, .. } => match applied_fast(arena, base) {
            // A scripted fence is an operand, which what follows may continue.
            Applied::Fence => Applied::Operand,
            base => applied_scripted(base),
        },
        CompactNode::Underscript { base, .. }
        | CompactNode::Overscript { base, .. }
        | CompactNode::UnderOver { base, .. } => match applied_fast(arena, base) {
            base @ (Applied::Head | Applied::Function) => base,
            _ => Applied::Other,
        },
        CompactNode::Accent { base, .. } => match applied_fast(arena, base) {
            Applied::Operand => Applied::Operand,
            _ => Applied::Other,
        },
        // Written as the operator and then its body, beside it: what is
        // before a function is then what the body ends with.
        CompactNode::Nary { body, .. } => {
            let mut last = body;
            while !last.is_none()
                && let CompactNode::Row(span) = *arena.node(last)
            {
                last = arena.children(span).last().copied().unwrap_or(NodeId::NONE);
            }
            if last.is_none() {
                Applied::Other
            } else {
                applied_nary_body(applied_fast(arena, last))
            }
        },
        // A style around one operand, which may be how the reader reads
        // what the writer wrote for the operand itself (`<mi
        // mathvariant="normal">cfro</mi>`). Written as an `mstyle`, it is
        // still not marked.
        CompactNode::Styled(_, span) => match arena.children(span) {
            &[only] => match applied_fast(arena, only) {
                Applied::Operand => Applied::Operand,
                _ => Applied::Other,
            },
            _ => Applied::Other,
        },
        _ => Applied::Other,
    }
}

/// Heap counterpart of [`applied_fast`].
fn applied_heap(node: &MathNode) -> Applied {
    match node {
        MathNode::Operator(attr) => applied_name(&attr.name),
        MathNode::Identifier(text) => applied_identifier(text),
        MathNode::Number(_) => Applied::Operand,
        MathNode::Fraction { .. } | MathNode::Sqrt(_) | MathNode::Root { .. } => Applied::Operand,
        MathNode::StyleSwitch(_) | MathNode::SizeSwitch(_) => Applied::Switch,
        MathNode::Row(children) if children.is_empty() => Applied::Switch,
        MathNode::Fenced { open, close, .. } => applied_fence(open, close),
        MathNode::Symbol(kind, text) => applied_symbol(*kind, text),
        MathNode::MathAtom { atom_type, content } => {
            let written_as_content = match &**content {
                MathNode::Operator(attr) => {
                    *atom_type != MathAtomType::Ord
                        && !is_bmod(*atom_type, &attr.name, attr.limit_style)
                },
                MathNode::Symbol(_, text) => atom_symbol_kind(*atom_type)
                    .is_none_or(|kind| atom_marker(kind, text).is_none()),
                MathNode::Scaled { factor, content } => {
                    big_delim_class(*atom_type).is_none() || big_delim(*factor, content).is_none()
                },
                // `{}`, an atom of its own.
                MathNode::Row(children) => !children.is_empty(),
                _ => true,
            };
            applied_atom_content(*atom_type, written_as_content, applied_heap(content))
        },
        MathNode::LineBreak => Applied::Ends,
        MathNode::Subscript { base, .. }
        | MathNode::Superscript { base, .. }
        | MathNode::SubSup { base, .. } => match applied_heap(base) {
            Applied::Fence => Applied::Operand,
            base => applied_scripted(base),
        },
        MathNode::Underscript { base, .. }
        | MathNode::Overscript { base, .. }
        | MathNode::UnderOver { base, .. } => match applied_heap(base) {
            base @ (Applied::Head | Applied::Function) => base,
            _ => Applied::Other,
        },
        MathNode::Accent { base, .. } => match applied_heap(base) {
            Applied::Operand => Applied::Operand,
            _ => Applied::Other,
        },
        MathNode::Nary { body, .. } => {
            let mut last: &MathNode = body;
            while let MathNode::Row(children) = last {
                match children.last() {
                    Some(child) => last = child,
                    None => return Applied::Other,
                }
            }
            applied_nary_body(applied_heap(last))
        },
        MathNode::Styled(_, children) => match children.as_slice() {
            [only] => match applied_heap(only) {
                Applied::Operand => Applied::Operand,
                _ => Applied::Other,
            },
            _ => Applied::Other,
        },
        _ => Applied::Other,
    }
}

/// Whether the node at `index` of `row` is a function applied to the node
/// after it, with no U+2061 between them:
/// - nothing it could be an infix operator after is before it (`a \bmod b`,
///   `x \operatorname{xor} y`): an operand, a fence or a closing bracket;
/// - the next node is a fence, or an operand that what follows it ends.
///
/// `before` and `after` say whether the line goes on past `row` (into
/// another style) at either end, where it then decides nothing.
#[inline(never)]
fn is_applied_function<T>(
    row: &[T],
    index: usize,
    (before, after): (bool, bool),
    applied: impl Fn(&T) -> Applied,
) -> bool {
    if row.get(index).map(&applied) != Some(Applied::Head) {
        return false;
    }
    // A style or size switch writes nothing here, and is not read back
    // between the nodes around it.
    let class = |node: &T| Some(applied(node)).filter(|&class| class != Applied::Switch);
    let previous = row[..index].iter().rev().find_map(class);
    if previous.is_none() && before {
        return false;
    }
    // Only what a function plainly starts after: the start of the row, an
    // operator, a relation, punctuation, another function or a large
    // operator whose body ends with one of these. After anything
    // else (an operand, a bracket, text, an ordinary symbol, which may read
    // back as another of these) it may be infix.
    if !matches!(
        previous,
        None | Some(Applied::Ends | Applied::Opens | Applied::Function | Applied::Head)
    ) {
        return false;
    }
    // What follows the argument must end it: an operand or a fence after it
    // is multiplied by it (`\operatorname{foo}(x) y`), which an application
    // would hide.
    let mut following = row[index + 1..].iter().filter_map(class);
    match following.next() {
        Some(Applied::Fence | Applied::Operand) => match following.next() {
            Some(Applied::Head | Applied::Function | Applied::Close | Applied::Ends) => true,
            Some(_) => false,
            None => !after,
        },
        _ => false,
    }
}

/// Whether the row of `nodes` has anything before `run`, and after it, as
/// the MathML reader sees the row. A run in a style is written in its own
/// `mstyle`, a row of its own, which nothing in it is beside; the run before
/// any style starts the row, which goes on if anything but a style switch
/// follows.
fn run_edges<T>(
    nodes: &[T],
    run: &[T],
    styled: bool,
    switch: impl Fn(&T) -> Option<u8>,
) -> (bool, bool) {
    if styled {
        return (false, false);
    }
    let rest = nodes.get(run.len()..).unwrap_or_default();
    (false, rest.iter().any(|node| switch(node).is_none()))
}

/// The tags of MathML this writer wrote, in order: where each starts and
/// ends, and whether it opens (`Some(true)`), closes (`Some(false)`) or is
/// empty (`None`). Text has no `<`, and a quoted attribute value may hold
/// `>`.
fn tags(bytes: &[u8]) -> impl Iterator<Item = (usize, usize, Option<bool>)> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at + bytes.get(at..)?.iter().position(|&byte| byte == b'<')?;
        let mut quote = None;
        let mut end = start + 1;
        while let Some(&byte) = bytes.get(end) {
            end += 1;
            match (quote, byte) {
                (None, b'"' | b'\'') => quote = Some(byte),
                (Some(open), _) if open == byte => quote = None,
                (None, b'>') => break,
                _ => {},
            }
        }
        at = end;
        let kind = match bytes.get(start + 1) {
            Some(b'/') => Some(false),
            Some(b'?' | b'!') => None,
            _ if bytes[..end].ends_with(b"/>") => None,
            _ => Some(true),
        };
        Some((start, end, kind))
    })
}

/// Remove the function applications that would nest `xml` deeper than the
/// MathML reader reads, with the `arg` attributes of their children: an
/// application is kept only if all it holds, with the elements around it,
/// is at most [`MAX_PARSE_DEPTH`](crate::reader::mathml::MAX_PARSE_DEPTH)
/// elements deep. Every element outside the applications kept is then as
/// deep as without any, so the MathML reads back whenever unmarked MathML
/// does. The reader nests no deeper than the elements do (it does not count
/// a token like `<mi>`, so this errs by one level).
fn fit_applications(xml: String) -> String {
    const LIMIT: usize = crate::reader::mathml::MAX_PARSE_DEPTH as usize;
    // Elements nested deeper than the limit take at least `<mi>` and
    // `</mi>` each.
    if xml.len() <= LIMIT * 9 || !xml.contains(FUNCTION_INTENT_OPEN) {
        return xml;
    }
    let bytes = xml.as_bytes();
    let is_application =
        |start: usize, end: usize| &bytes[start..end] == FUNCTION_INTENT_OPEN.as_bytes();
    let Some(heights) = application_heights(bytes, LIMIT) else {
        return xml;
    };
    // Each open element: whether it is an application removed, and how many
    // elements it holds so far.
    let mut open: Vec<(bool, usize)> = Vec::new();
    let mut depth = 0;
    let mut applications = heights.into_iter();
    let mut out = String::with_capacity(xml.len());
    let mut copied = 0;
    for (start, end, kind) in tags(bytes) {
        if kind == Some(false) {
            if open.pop().is_some_and(|(removed, _)| removed) {
                out.push_str(&xml[copied..start]);
                copied = end;
            } else {
                depth -= 1;
            }
            continue;
        }
        if let Some((true, children)) = open.last_mut() {
            let arg = match *children {
                0 => FUNCTION_ARG,
                1 => ARGUMENT_ARG,
                _ => "",
            };
            *children += 1;
            let name = start
                + 1
                + bytes[start + 1..]
                    .iter()
                    .take_while(|byte| byte.is_ascii_alphanumeric())
                    .count();
            if !arg.is_empty() && bytes[name..].starts_with(arg.as_bytes()) {
                out.push_str(&xml[copied..name]);
                copied = name + arg.len();
            }
        }
        if kind == Some(true) {
            if is_application(start, end)
                && applications
                    .next()
                    .is_some_and(|height| depth + height > LIMIT)
            {
                out.push_str(&xml[copied..start]);
                copied = end;
                open.push((true, 0));
            } else {
                depth += 1;
                open.push((false, 0));
            }
        }
    }
    out.push_str(&xml[copied..]);
    out
}

/// How many elements deep each function application in `bytes` is within,
/// itself included, in order; `None` if no element is deeper than `limit`
/// or the tags do not nest.
fn application_heights(bytes: &[u8], limit: usize) -> Option<Vec<usize>> {
    let mut heights = Vec::new();
    let mut open: Vec<(Option<usize>, usize)> = Vec::new();
    let mut deepest = 0;
    for (start, end, kind) in tags(bytes) {
        match kind {
            Some(true) => {
                let application =
                    (&bytes[start..end] == FUNCTION_INTENT_OPEN.as_bytes()).then(|| {
                        heights.push(0);
                        heights.len() - 1
                    });
                open.push((application, 0));
                deepest = deepest.max(open.len());
            },
            None => {
                if let Some(parent) = open.last_mut() {
                    parent.1 = parent.1.max(1);
                }
                deepest = deepest.max(open.len() + 1);
            },
            Some(false) => {
                let (application, below) = open.pop()?;
                if let Some(application) = application {
                    heights[application] = below + 1;
                }
                if let Some(parent) = open.last_mut() {
                    parent.1 = parent.1.max(below + 1);
                }
            },
        }
    }
    (deepest > limit && open.is_empty()).then_some(heights)
}

/// Whether `bytes` are one element, start tag to end tag.
fn is_one_element(bytes: &[u8]) -> bool {
    if !bytes.first().is_some_and(|&byte| byte == b'<')
        || !bytes.get(1).is_some_and(u8::is_ascii_alphabetic)
    {
        return false;
    }
    let mut depth = 0usize;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'<' {
            index += 1;
            continue;
        }
        let closing = bytes.get(index + 1) == Some(&b'/');
        // The end of the tag, past any quoted attribute value.
        let mut quote = None;
        let mut end = index + 1;
        while end < bytes.len() {
            match (quote, bytes[end]) {
                (None, b'"' | b'\'') => quote = Some(bytes[end]),
                (Some(open), byte) if byte == open => quote = None,
                (None, b'>') => break,
                _ => {},
            }
            end += 1;
        }
        if end == bytes.len() {
            return false;
        }
        if closing {
            depth = depth.saturating_sub(1);
        } else if bytes[end - 1] != b'/' {
            depth += 1;
        }
        // The first element closes at the end, and only there.
        if depth == 0 {
            return end + 1 == bytes.len();
        }
        index = end + 1;
    }
    false
}

/// Group the function written from byte `head` and its argument, written
/// from byte `argument` to the end, in an application; output that is not
/// one element each is left as it is.
#[cold]
#[inline(never)]
fn mark_application<W>(w: &mut MathOutput<W>, head: usize, argument: usize) -> Result<()>
where
    MathOutput<W>: RowOutput,
{
    let bytes = w.bytes();
    let end = bytes.len();
    // An `mstyle` (`\tfrac`, a style switch) reads back as a style around
    // its content, which is no argument, so a second write would drop the
    // mark: the marks stay the same from one write to the next without it.
    if head >= argument
        || !is_one_element(&bytes[head..argument])
        || !is_one_element(&bytes[argument..end])
        || [&bytes[head..], &bytes[argument..]].iter().any(|element| {
            // Nor an operator, text or a space, which the reader never
            // reads as a function or its argument.
            [&b"<mstyle"[..], b"<mo ", b"<mo>", b"<mtext", b"<mspace"]
                .iter()
                .any(|tag| element.starts_with(tag))
        })
    {
        return Ok(());
    }
    let tag_end = |at: usize| {
        at + 1
            + bytes[at + 1..]
                .iter()
                .take_while(|byte| byte.is_ascii_alphanumeric())
                .count()
    };
    let (head_name, argument_name) = (tag_end(head), tag_end(argument));
    w.insert(end, "</mrow>")?;
    w.insert(argument_name, ARGUMENT_ARG)?;
    w.insert(head_name, FUNCTION_ARG)?;
    w.insert(head, FUNCTION_INTENT_OPEN)?;
    if w.function_at == head {
        w.function_at += FUNCTION_INTENT_OPEN.len();
    }
    Ok(())
}

fn single_operator_char(text: &str) -> Option<char> {
    let text = crate::unicode::operators::trim_operator(text);
    let ch = text.chars().next()?;
    (text.len() == ch.len_utf8()).then_some(ch)
}

fn style_to_mathvariant(style: TextStyle) -> &'static str {
    match style {
        TextStyle::Normal => "normal",
        TextStyle::Bold => "bold",
        TextStyle::Italic => "italic",
        TextStyle::BoldItalic => "bold-italic",
        TextStyle::Monospace => "monospace",
        TextStyle::SansSerif => "sans-serif",
        TextStyle::SansSerifBold => "bold-sans-serif",
        TextStyle::SansSerifItalic => "sans-serif-italic",
        TextStyle::SansSerifBoldItalic => "sans-serif-bold-italic",
        TextStyle::DoubleStruck => "double-struck",
        TextStyle::Script => "script",
        TextStyle::BoldScript => "bold-script",
        TextStyle::Fraktur => "fraktur",
        TextStyle::BoldFraktur => "bold-fraktur",
    }
}

// ── Fast direct-string compact writer (bypasses quick_xml) ───────────

/// Escape XML special characters in text content.
/// Math content rarely contains these, so we fast-path the common case.
#[inline]
fn xml_escape_into(buf: &mut XmlBuffer, s: &str) {
    // Fast path: if no special chars, push the whole string at once
    if !s
        .bytes()
        .any(|b| matches!(b, b'<' | b'>' | b'&' | b'"' | b'\''))
    {
        buf.push_str(s);
        return;
    }
    for ch in s.chars() {
        if buf.stopped() {
            return;
        }
        match ch {
            '<' => buf.push_str("&lt;"),
            '>' => buf.push_str("&gt;"),
            '&' => buf.push_str("&amp;"),
            '"' => buf.push_str("&quot;"),
            '\'' => buf.push_str("&apos;"),
            _ => buf.push(ch),
        }
    }
}

#[inline]
fn open_tag(buf: &mut XmlBuffer, tag: &str) {
    buf.push('<');
    buf.push_str(tag);
    buf.push('>');
}

#[inline]
fn close_tag(buf: &mut XmlBuffer, tag: &str) {
    buf.push_str("</");
    buf.push_str(tag);
    buf.push('>');
}

#[inline]
fn simple_element(buf: &mut XmlBuffer, open: &str, text: &str, close: &str) {
    buf.push_str(open);
    xml_escape_into(buf, text);
    buf.push_str(close);
}

#[inline]
fn write_text_fast(buf: &mut XmlBuffer, style: TextStyle, text: &str) {
    let text = canonical_mathml_text(text);
    buf.push_str("<mtext");
    if style != TextStyle::Normal {
        buf.push_str(" mathvariant=\"");
        buf.push_str(style_to_mathvariant(style));
        buf.push('"');
    }
    buf.push('>');
    xml_escape_into(buf, text.as_ref());
    buf.push_str("</mtext>");
}

/// Encode AST text in MathML's token whitespace model. XML whitespace is
/// collapsed and trimmed in token content, so leading/trailing spaces and
/// repeated interior spaces use NBSP after the first rendered space. A single
/// ordinary interior space remains ordinary text.
fn canonical_mathml_text(text: &str) -> Cow<'_, str> {
    let trailing = text.trim_end_matches([' ', '\t', '\n', '\r']).len();
    let mut previous_space_end = 0;
    let mut copied = 0;
    let mut output = String::new();
    for (index, byte) in text.bytes().enumerate() {
        if !matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
            continue;
        }
        let nonbreaking = index == previous_space_end || index >= trailing;
        previous_space_end = index + 1;
        if nonbreaking || byte != b' ' {
            output.push_str(&text[copied..index]);
            output.push(if nonbreaking { '\u{00A0}' } else { ' ' });
            copied = index + 1;
        }
    }
    if copied == 0 {
        Cow::Borrowed(text)
    } else {
        output.push_str(&text[copied..]);
        Cow::Owned(output)
    }
}

#[inline]
fn write_node_fast(buf: &mut XmlBuffer, arena: &AstArena, id: NodeId, display_style: MathStyle) {
    write_node_fast_in(buf, arena, id, false, display_style);
}

fn write_argument_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    id: NodeId,
    display_style: MathStyle,
) {
    write_node_fast_in(buf, arena, id, true, display_style);
}

fn write_node_fast_in(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    id: NodeId,
    single_argument: bool,
    display_style: MathStyle,
) {
    if buf.stopped() {
        return;
    }
    if arena.has_attrs() {
        return write_attributed_fast(buf, arena, id, single_argument, display_style);
    }
    write_bare_node_fast(buf, arena, id, single_argument, display_style);
}

#[inline(always)]
fn write_bare_node_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    id: NodeId,
    single_argument: bool,
    display_style: MathStyle,
) {
    match *arena.node(id) {
        CompactNode::Number(sid) => simple_element(buf, "<mn>", arena.str_val(sid), "</mn>"),
        CompactNode::Identifier(sid) => write_mi_fast(buf, arena.str_val(sid)),
        CompactNode::Operator { name, limits } => {
            write_function_fast(buf, arena.str_val(name), limits)
        },
        CompactNode::Symbol(kind, sid) => {
            let s = arena.str_val(sid);
            write_mo_symbol_fast(buf, kind, s);
        },
        CompactNode::Text(style, sid) => write_text_fast(buf, style, arena.str_val(sid)),
        CompactNode::Space(r) => {
            let basis = arena.space_basis(id);
            let width = buf.space_width(r, basis, display_style);
            if width.num < 0 {
                buf.push_str("<mspace width=\"0em\" style=\"margin-inline-start:");
            } else {
                buf.push_str("<mspace width=\"");
            }
            buf.push_decimal(width, 1);
            buf.push_str("em\"");
            if basis == Some(SpaceBasis::Physical) {
                buf.push(' ');
                buf.push_str(KERN_ATTRIBUTE);
                buf.push_str("=\"");
                buf.push_decimal(r, 10);
                buf.push_str("pt\"");
            }
            buf.push_str("/>");
        },

        CompactNode::Row(span) => {
            write_nodes_fast(buf, arena, arena.children(span), display_style, true)
        },

        CompactNode::Fenced {
            open,
            close,
            content,
        } => {
            buf.push_str("<mrow>");

            let open_s = arena.str_val(open);
            let close_s = arena.str_val(close);
            let endpoint_roles = needs_explicit_endpoint_roles(open_s, close_s);
            let stretch_endpoints = endpoint_roles
                || needs_stretchy_endpoints(open_s, close_s)
                || compact_fenced_content_needs_stretch(arena, content);
            write_mo_fence_fast(
                buf,
                open_s,
                endpoint_roles.then_some("prefix"),
                stretch_endpoints,
            );

            // A size declaration lasts across a `\middle`.
            let mut carried = None;
            for segment in arena
                .children(content)
                .split_inclusive(|&id| matches!(arena.node(id), CompactNode::Middle(_)))
            {
                if let Some((&last, prefix)) = segment.split_last()
                    && let CompactNode::Middle(sid) = *arena.node(last)
                {
                    write_nodes_fenced_fast(buf, arena, prefix, display_style, &mut carried);
                    write_mo_middle_fast(buf, arena.str_val(sid));
                } else {
                    write_nodes_fenced_fast(buf, arena, segment, display_style, &mut carried);
                }
            }

            write_mo_fence_fast(
                buf,
                close_s,
                endpoint_roles.then_some("postfix"),
                stretch_endpoints,
            );

            buf.push_str("</mrow>");
        },

        CompactNode::Subscript { base, sub } => {
            write_scripts_fast(buf, arena, base, sub, NodeId::NONE, None, display_style)
        },
        CompactNode::Superscript { base, sup } => {
            write_scripts_fast(buf, arena, base, NodeId::NONE, sup, None, display_style)
        },
        CompactNode::SubSup { base, sub, sup } => {
            write_scripts_fast(buf, arena, base, sub, sup, None, display_style)
        },

        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            // The scripts are the n-ary operator's, not its n-aryand's.
            let nary = match *arena.node(base) {
                // One with a size has it as a whole.
                CompactNode::Nary { body, .. }
                    if !is_empty_compact_node(arena, body)
                        && arena.attrs(base).is_none_or(|attrs| attrs.size.is_none()) =>
                {
                    Some(body)
                },
                _ => None,
            };
            let group = single_argument && nary.is_some();
            if group {
                open_tag(buf, "mrow");
            }
            buf.push_str("<mmultiscripts>");
            match nary {
                Some(_) => write_nary_head_fast(buf, arena, base, display_style),
                None => write_argument_fast(buf, arena, base, display_style),
            }
            buf.push_str("<mprescripts/>");
            if pre_sub.is_some() {
                write_argument_fast(buf, arena, pre_sub, display_style.sub());
            } else {
                buf.push_str("<none/>");
            }
            if pre_sup.is_some() {
                write_argument_fast(buf, arena, pre_sup, display_style.sup());
            } else {
                buf.push_str("<none/>");
            }
            buf.push_str("</mmultiscripts>");
            if let Some(body) = nary {
                write_node_fast(buf, arena, body, display_style);
            }
            if group {
                close_tag(buf, "mrow");
            }
        },

        CompactNode::Overscript {
            base,
            over,
            movable_limits,
        } => write_scripts_fast(
            buf,
            arena,
            base,
            NodeId::NONE,
            over,
            Some(movable_limits),
            display_style,
        ),
        CompactNode::Underscript {
            base,
            under,
            movable_limits,
        } => write_scripts_fast(
            buf,
            arena,
            base,
            under,
            NodeId::NONE,
            Some(movable_limits),
            display_style,
        ),
        CompactNode::UnderOver {
            base,
            under,
            over,
            movable_limits,
        } => write_scripts_fast(
            buf,
            arena,
            base,
            under,
            over,
            Some(movable_limits),
            display_style,
        ),

        CompactNode::Fraction {
            kind,
            num,
            den,
            thickness,
        } => {
            let forced = kind.forced_style();
            if let Some(style) = forced {
                start_math_style_fast(buf, style);
            }
            let style = forced.unwrap_or(display_style);
            // `FRACTION_ATTRIBUTE` on a ruled fraction between delimiters.
            let delimited = kind == FractionKind::Delimited;
            if kind == FractionKind::NoBar {
                buf.push_str("<mfrac linethickness=\"0\">");
            } else if kind == FractionKind::Skewed {
                buf.push_str("<mfrac bevelled=\"true\">");
            } else if let Some(thickness) = thickness {
                buf.push_str("<mfrac linethickness=\"");
                write_linethickness_fast(buf, thickness, style);
                buf.push_str(if delimited {
                    "\" data-mathema-fraction=\"delimited\">"
                } else {
                    "\">"
                });
            } else {
                buf.push_str(match kind {
                    FractionKind::Delimited => "<mfrac data-mathema-fraction=\"delimited\">",
                    // `\cfrac`'s struts: the reader restores the kind.
                    FractionKind::Continued => "<mfrac data-mathema-fraction=\"continued\">",
                    _ => "<mfrac>",
                });
            }
            write_argument_fast(buf, arena, num, style.fracnum());
            write_argument_fast(buf, arena, den, style.fracden());
            buf.push_str("</mfrac>");
            if forced.is_some() {
                close_tag(buf, "mstyle");
            }
        },

        CompactNode::Sqrt(inner) => {
            buf.push_str("<msqrt>");
            write_node_fast(buf, arena, inner, display_style);
            buf.push_str("</msqrt>");
        },

        CompactNode::Root { index, radicand } => {
            buf.push_str("<mroot>");
            write_argument_fast(buf, arena, radicand, display_style);
            write_argument_fast(buf, arena, index, MathStyle::ScriptScript);
            buf.push_str("</mroot>");
        },

        CompactNode::Nary { body, .. } => {
            let has_body = !is_empty_compact_node(arena, body);
            let group = single_argument && has_body;
            if group {
                open_tag(buf, "mrow");
            }
            write_nary_head_fast(buf, arena, id, display_style);
            if has_body {
                write_node_fast(buf, arena, body, display_style);
            }
            if group {
                close_tag(buf, "mrow");
            }
        },

        CompactNode::Accent {
            base,
            accent,
            position,
            wide,
        } => {
            let tag = match position {
                AccentPosition::Above => "mover",
                AccentPosition::Below => "munder",
            };
            buf.push('<');
            buf.push_str(tag);
            match position {
                AccentPosition::Above => buf.push_str(" accent=\"true\""),
                AccentPosition::Below => buf.push_str(" accentunder=\"true\""),
            }
            if accent == '\u{0304}' {
                buf.push_str(r#" data-mathema-accent-decoration="combining-macron""#);
            }
            buf.push('>');
            write_argument_fast(buf, arena, base, display_style);
            let glyph = mathml_accent_glyph(accent);
            write_sign(buf, arena, id, |buf| {
                buf.push_str("<mo stretchy=\"");
                buf.push_str(accent_stretchy(glyph, wide));
                buf.push_str("\">");
                write_inline_glyph(buf, glyph);
                buf.push_str("</mo>");
            });
            close_tag(buf, tag);
        },

        CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
            write_node_fast(buf, arena, content, display_style)
        },
        CompactNode::Array {
            col_aligns,
            cells,
            num_cols,
            arraystretch_pct,
            add_jot,
            array_style,
            col_seps,
            row_seps,
        } => {
            let nc = usize::from(num_cols.max(1));
            let arraystretch = arena.arraystretch_value(id, arraystretch_pct);
            let environment = arena
                .valid_matrix_environment(
                    id,
                    col_aligns,
                    cells,
                    num_cols,
                    arraystretch_pct,
                    add_jot,
                    array_style,
                    col_seps,
                    row_seps,
                )
                .map(|(kind, _)| kind);
            let cell_ids = arena.children(cells);
            let promoted = inherited_table_marker(display_style, add_jot, |marker| {
                cell_ids
                    .iter()
                    .all(|cell| super::cell_after_style(arena, cell, marker).is_some())
            });
            let reset_to_text = display_style.size_class() > 0 && promoted.is_none();
            let cell_style = promoted.map_or(MathStyle::Text, MathStyle::branch_from_switch);

            if reset_to_text {
                start_math_style_fast(buf, MathStyle::Text);
            }

            buf.push_str("<mtable");
            for &(name, value) in matrix_attributes(environment) {
                buf.push(' ');
                buf.push_str(name);
                buf.push_str("=\"");
                buf.push_str(value);
                buf.push('"');
            }
            if (arraystretch - 1.0).abs() > f64::EPSILON {
                buf.push_str(" data-mathema-arraystretch=\"");
                buf.push_str(&(arraystretch * 100.0).to_string());
                buf.push_str("%\"");
            }
            if add_jot {
                buf.push(' ');
                buf.push_str(JOT_ATTR);
                buf.push_str("=\"true\"");
            }
            if promoted.is_some_and(|marker| MathStyle::branch_from_switch(marker).is_display()) {
                buf.push_str(" displaystyle=\"true\"");
            }
            table_rule_attributes(
                col_seps,
                row_seps,
                arena.rule_dashes(id),
                nc,
                cell_ids.len().div_ceil(nc.max(1)),
                (array_style || (arena.is_native_array(id) && col_seps == 0 && row_seps == 0))
                    .then_some(array_style),
                |key, value| {
                    buf.push(' ');
                    buf.push_str(key);
                    buf.push_str("=\"");
                    buf.push_str(value);
                    buf.push('"');
                },
            );
            buf.push('>');
            let authored_rows = arena
                .array_environment(id)
                .is_none()
                .then(|| {
                    arena.table_metadata(id).and_then(|metadata| {
                        (!metadata.row_lengths.is_empty()).then_some(metadata.row_lengths.as_ref())
                    })
                })
                .flatten();
            for (row_index, row_chunk) in cell_ids.chunks(nc.max(1)).enumerate() {
                buf.push_str("<mtr>");
                let mut i = 0;
                let authored_target = authored_rows
                    .and_then(|rows| rows.get(row_index))
                    .copied()
                    .map_or(usize::MAX, usize::from);
                let mut authored_count = 0usize;
                while i < nc && authored_count < authored_target {
                    let slot = row_chunk.get(i);
                    let align_nodes = arena.children(col_aligns);
                    let (cell_override, mut nodes) = slot
                        .map(|id| arena.table_cell_parts(id))
                        .unwrap_or((None, &[]));
                    let (cell_span, left_boundaries, right_boundaries) =
                        match slot.map(|&id| *arena.node(id)) {
                            Some(CompactNode::SpannedCell {
                                span,
                                left_boundaries,
                                right_boundaries,
                                ..
                            }) => (
                                arena.effective_cell_span_in_row(row_chunk, i, span),
                                left_boundaries,
                                right_boundaries,
                            ),
                            _ => (1, StrId::EMPTY, StrId::EMPTY),
                        };
                    buf.push_str("<mtd");
                    if let Some(a) = cell_override.or_else(|| {
                        align_nodes
                            .get(i)
                            .and_then(|&align_id| match *arena.node(align_id) {
                                CompactNode::ColAlign(a) => Some(a),
                                _ => None,
                            })
                    }) {
                        let val = match a {
                            ColumnAlign::Left => "left",
                            ColumnAlign::Center => "center",
                            ColumnAlign::Right => "right",
                        };
                        buf.push_str(" columnalign=\"");
                        buf.push_str(val);
                        buf.push('"');
                    }
                    if cell_span > 1 {
                        buf.push_str(" columnspan=\"");
                        buf.push_str(&cell_span.to_string());
                        buf.push('"');
                    }
                    if let Some(value) = packed_boundary_attr(arena.str_val(left_boundaries)) {
                        buf.push_str(" data-mathema-left-boundaries=\"");
                        buf.push_str(&value);
                        buf.push('"');
                    }
                    if let Some(value) = packed_boundary_attr(arena.str_val(right_boundaries)) {
                        buf.push_str(" data-mathema-right-boundaries=\"");
                        buf.push_str(&value);
                        buf.push('"');
                    }
                    if span_boundary_has(arena.str_val(left_boundaries), SpanBoundary::Rule) {
                        buf.push_str(" data-mathema-left-rule=\"true\"");
                    }
                    if span_boundary_has(arena.str_val(right_boundaries), SpanBoundary::Rule) {
                        buf.push_str(" data-mathema-right-rule=\"true\"");
                    }
                    if span_boundary_has(arena.str_val(left_boundaries), SpanBoundary::SuppressGlue)
                    {
                        buf.push_str(" data-mathema-left-padding=\"true\"");
                    }
                    if span_boundary_has(
                        arena.str_val(right_boundaries),
                        SpanBoundary::SuppressGlue,
                    ) {
                        buf.push_str(" data-mathema-right-padding=\"true\"");
                    }
                    buf.push('>');
                    if promoted.is_some() && !nodes.is_empty() {
                        nodes = &nodes[1..];
                    }
                    if promoted.is_none()
                        && environment == Some(MatrixKind::SmallMatrix)
                        && nodes
                            .first()
                            .is_some_and(|&n| !matches!(arena.node(n), CompactNode::StyleSwitch(_)))
                    {
                        start_math_style_fast(buf, MathStyle::Script);
                        write_nodes_fast(buf, arena, nodes, MathStyle::Script, false);
                        close_tag(buf, "mstyle");
                    } else {
                        write_nodes_fast(buf, arena, nodes, cell_style, false);
                    }
                    buf.push_str("</mtd>");
                    authored_count += 1;
                    i = i.saturating_add(cell_span);
                }
                buf.push_str("</mtr>");
            }
            buf.push_str("</mtable>");
            if reset_to_text {
                close_tag(buf, "mstyle");
            }
        },

        CompactNode::Phantom(inner, kind) => {
            let (padding, hidden) = phantom_elements(kind);
            buf.push_str(padding);
            if hidden {
                buf.push_str("<mphantom>");
            }
            write_node_fast(buf, arena, inner, display_style);
            if hidden {
                buf.push_str("</mphantom>");
            }
            if !padding.is_empty() {
                close_tag(buf, "mpadded");
            }
        },

        CompactNode::Boxed {
            content: inner,
            bg_color,
            border_color,
            shape,
        } => {
            let [bg, border] = [bg_color, border_color].map(|id| {
                let value = arena.str_val(id);
                if !value.is_empty() && crate::css_colors::paint::is_css_color(value) {
                    value
                } else {
                    ""
                }
            });
            let shape = written_box_shape(
                shape,
                [arena.str_val(bg_color), arena.str_val(border_color)],
                [bg, border],
            );
            // A box without a frame is padding with its background, if any;
            // it draws no border color.
            if !shape.is_framed(!bg.is_empty(), !border.is_empty()) {
                buf.push_str("<mpadded");
                if let Some(shape) = padded_shape_attr(shape, !bg.is_empty()) {
                    buf.push_str(" data-mathema-box=\"");
                    buf.push_str(shape);
                    buf.push('"');
                }
                buf.push_str(" style=\"");
                buf.push_str(COLORBOX_PADDING);
                if !bg.is_empty() {
                    buf.push_str("\" mathbackground=\"");
                    xml_escape_into(buf, bg);
                }
                buf.push_str("\">");
                write_node_fast(buf, arena, inner, display_style);
                return close_tag(buf, "mpadded");
            }
            buf.push_str("<menclose notation=\"box\"");
            if let Some(shape) = box_shape_attr(shape) {
                buf.push_str(" data-mathema-box=\"");
                buf.push_str(shape);
                buf.push('"');
            }
            if !bg.is_empty() || !border.is_empty() {
                buf.push_str(" style=\"");
                if !border.is_empty() {
                    buf.push_str("border-color: ");
                    xml_escape_into(buf, border);
                    if !bg.is_empty() {
                        buf.push_str("; ");
                    }
                }
                if !bg.is_empty() {
                    buf.push_str("background-color: ");
                    xml_escape_into(buf, bg);
                }
                buf.push('"');
            }
            buf.push('>');
            write_node_fast(buf, arena, inner, display_style);
            buf.push_str("</menclose>");
        },
        CompactNode::Actuarial {
            content: inner,
            text_mode,
        } => {
            buf.push_str("<menclose notation=\"actuarial\">");
            write_box_child_fast(buf, arena, inner, text_mode, display_style);
            buf.push_str("</menclose>");
        },

        CompactNode::Reflect { content, text_mode } => {
            buf.push_str("<mrow data-mathema-reflect=\"");
            buf.push_str(if text_mode { "text" } else { "math" });
            buf.push_str("\" style=\"display:inline-block; transform:scaleX(-1)\">");
            write_box_child_fast(buf, arena, content, text_mode, display_style);
            buf.push_str("</mrow>");
        },

        CompactNode::Cancel { stroke, content } => {
            let notation = match stroke {
                StrokeKind::Forward => "updiagonalstrike",
                StrokeKind::Backward => "downdiagonalstrike",
                StrokeKind::Cross => "updiagonalstrike downdiagonalstrike",
                StrokeKind::Horizontal => "horizontalstrike",
                StrokeKind::Vertical => "verticalstrike",
            };
            buf.push_str("<menclose notation=\"");
            buf.push_str(notation);
            buf.push_str("\">");
            write_node_fast(buf, arena, content, display_style);
            buf.push_str("</menclose>");
        },

        CompactNode::Scaled { factor, content } => {
            if let Some(delim) = big_delim_fast(arena, factor, content) {
                write_big_delim_fast(buf, "ORD", delim);
            } else {
                write_node_fast_in(buf, arena, content, single_argument, display_style)
            }
        },
        CompactNode::RaiseBox { content, .. } => {
            write_node_fast_in(buf, arena, content, single_argument, display_style)
        },

        CompactNode::Styled(style, span) => {
            if buf.plain_font()
                && let &[only] = arena.children(span)
                && let CompactNode::Identifier(sid) = *arena.node(only)
                && is_upright_identifier(style, arena.str_val(sid))
                && arena.attrs(only).is_none()
            {
                buf.push_str(UPRIGHT);
                xml_escape_into(buf, arena.str_val(sid));
                return close_tag(buf, "mi");
            }
            let variant = style_to_mathvariant(style);
            buf.push_str("<mstyle mathvariant=\"");
            buf.push_str(variant);
            if buf.operator_font.is_some()
                && let Some(css) = scoped_font_css(style)
            {
                buf.push_str("\" style=\"");
                buf.push_str(css);
            }
            buf.push_str("\">");
            let font = buf.operator_font.map(|_| style);
            buf.with_operator_font(font, |buf| {
                buf.with_letter_style(style, |buf| {
                    write_nodes_fast(buf, arena, arena.children(span), display_style, false)
                })
            });
            buf.push_str("</mstyle>");
        },

        CompactNode::Color { color, content } => {
            if !crate::css_colors::paint::is_css_color(arena.str_val(color)) {
                return write_node_fast_in(buf, arena, content, single_argument, display_style);
            }
            buf.push_str("<mstyle mathcolor=\"");
            xml_escape_into(buf, arena.str_val(color));
            buf.push_str("\">");
            write_node_fast(buf, arena, content, display_style);
            buf.push_str("</mstyle>");
        },

        // Helper nodes
        CompactNode::Middle(sid) => write_mo_middle_fast(buf, arena.str_val(sid)),
        CompactNode::ColAlign(_) => {},
        CompactNode::Rule {
            width,
            height,
            lift,
        } => buf.push_str(&rule_element(width, height, lift)),
        CompactNode::StyleSwitch(_) | CompactNode::SizeScale(_) => {
            if !buf.has_sizes && matches!(*arena.node(id), CompactNode::SizeScale(_)) {
                buf.missed_size = true;
            }
            if single_argument {
                buf.push_str("<mrow/>");
            }
        },
        CompactNode::Newline => buf.push_str(r#"<mspace linebreak="newline"/>"#),
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            let branch = display_style.choose(display, text, script, script_script);
            write_node_fast_in(buf, arena, branch, single_argument, display_style);
        },
        CompactNode::MathAtom { atom_type, content } => {
            if let Some(class) = big_delim_class(atom_type)
                && let CompactNode::Scaled {
                    factor,
                    content: inner,
                } = *arena.node(content)
                && let Some(delim) = big_delim_fast(arena, factor, inner)
            {
                write_big_delim_fast(buf, class, delim);
            } else if let Some(class) = annotated_atom_class(atom_type) {
                write_atom_group_fast(buf, arena, content, class, false, display_style);
            } else if let CompactNode::Operator { name, limits } = *arena.node(content)
                && is_bmod(atom_type, arena.str_val(name), limits)
            {
                buf.push_str(BMOD);
            } else if atom_type == MathAtomType::Ord
                && (ord_group_c(arena, content) || ord_prescripts_group_c(arena, content))
            {
                // amsmath's `\mod`, `\mathord{\operatorname{…}}`, TeX's empty
                // ordinary atom `{}` and a group around another atom
                // (`{\sum x}`), as MathJax writes them.
                write_atom_group_fast(buf, arena, content, "ORD", false, display_style);
            } else if let Some(kind) = atom_symbol_kind(atom_type)
                && let CompactNode::Symbol(_, sid) = *arena.node(content)
                && let Some(marker) = atom_marker(kind, arena.str_val(sid))
            {
                write_mo_symbol_marked_fast(buf, kind, arena.str_val(sid), marker, false);
            } else if atom_type == MathAtomType::Ord
                && matches!(*arena.node(content), CompactNode::Symbol(kind, _) if ord_symbol_in_row(kind))
            {
                write_atom_group_fast(buf, arena, content, "ORD", false, display_style);
            } else {
                write_node_fast_in(buf, arena, content, single_argument, display_style);
            }
        },
        CompactNode::StructuredOperator { content, form } => {
            write_structured_operator_group_fast(buf, arena, content, form, false, display_style)
        },
        CompactNode::UndefinedCommand { name, arguments } => {
            // MathJax's error element, holding the command and, as one
            // `<mrow>` each, the groups that may be its arguments.
            let name = arena.str_val(name);
            let error = crate::ast::undefined::writes_as_command(name);
            if error {
                buf.push_str("<merror>");
            }
            buf.push_str("<mtext>");
            xml_escape_into(buf, name);
            buf.push_str("</mtext>");
            for &group in arena.children(arguments) {
                open_tag(buf, "mrow");
                match *arena.node(group) {
                    CompactNode::Row(span) => {
                        write_nodes_fast(buf, arena, arena.children(span), display_style, false)
                    },
                    _ => write_node_fast(buf, arena, group, display_style),
                }
                close_tag(buf, "mrow");
            }
            if error {
                buf.push_str("</merror>");
            }
        },
    }
}

/// Chromium treats MathML's `mathvariant` as a glyph-selection hint and may
/// report it as a normal computed CSS weight. The structured operator scope
/// also carries the equivalent standard CSS declaration, which makes the
/// browser's computed style and its selected glyph agree. Ordinary math
/// output does not use this helper.
fn scoped_font_css(style: TextStyle) -> Option<&'static str> {
    match style {
        TextStyle::Normal => Some("font-style:normal;font-weight:400"),
        TextStyle::Bold => Some("font-weight:700"),
        TextStyle::Italic => Some("font-style:italic"),
        TextStyle::BoldItalic => Some("font-style:italic;font-weight:700"),
        TextStyle::SansSerif => Some("font-family:sans-serif"),
        TextStyle::SansSerifBold => Some("font-family:sans-serif;font-weight:700"),
        TextStyle::SansSerifItalic => Some("font-family:sans-serif;font-style:italic"),
        TextStyle::SansSerifBoldItalic => {
            Some("font-family:sans-serif;font-style:italic;font-weight:700")
        },
        TextStyle::Monospace => Some("font-family:monospace"),
        _ => None,
    }
}

/// MathML has cell spacing but no element for a TeX matrix environment.
fn matrix_attributes(kind: Option<MatrixKind>) -> &'static [(&'static str, &'static str)] {
    match kind {
        Some(MatrixKind::SmallMatrix) => &[
            ("data-mathema-array-environment", "smallmatrix"),
            ("scriptlevel", "1"),
            ("rowspacing", "0.1em"),
            ("columnspacing", "0.2778em"),
        ],
        Some(MatrixKind::Matrix) => &[("data-mathema-array-environment", "matrix")],
        None => &[],
    }
}

#[inline]
fn table_rule_bit(mask: u32, boundary: usize) -> bool {
    boundary < u32::BITS as usize && mask & (1u32 << boundary) != 0
}

/// The MathML line style of a native rule boundary.
fn table_rule_style(mask: u32, dashed: u32, boundary: usize) -> &'static str {
    if !table_rule_bit(mask, boundary) {
        "none"
    } else if table_rule_bit(dashed, boundary) {
        "dashed"
    } else {
        "solid"
    }
}

/// Encode an interior rule mask using MathML's repeat-last line-list rule.
/// Trailing `none` is retained when it is needed to prevent a preceding
/// `solid` from repeating across the rest of the table.
fn table_line_attr(mask: u32, dashed: u32, cells: usize) -> Option<String> {
    let limit = cells.saturating_sub(1).min(u32::BITS as usize);
    if mask & !1 == 0 || !(1..=limit).any(|i| table_rule_bit(mask, i)) {
        return None;
    }
    let style = |i| table_rule_style(mask, dashed, i);
    // Boundary 32 can contribute the final "none" after a solid bit 31.
    let end = (2..=limit)
        .rev()
        .find(|&i| style(i) != style(i - 1))
        .unwrap_or(1);
    let mut value = String::new();
    for i in 1..=end {
        if i > 1 {
            value.push(' ');
        }
        value.push_str(style(i));
    }
    Some(value)
}

fn table_rule_attributes(
    col_seps: u32,
    row_seps: u32,
    dashes: RuleDashes,
    columns: usize,
    rows: usize,
    array_style: Option<bool>,
    mut attr: impl FnMut(&'static str, &str),
) {
    if let Some(value) = table_line_attr(col_seps, dashes.cols, columns) {
        attr("columnlines", &value);
    }
    if let Some(value) = table_line_attr(row_seps, dashes.rows, rows) {
        attr("rowlines", &value);
    }
    let edges = [
        (col_seps, dashes.cols, columns),
        (row_seps, dashes.rows, rows),
    ]
    .map(|(mask, dashed, size)| [0, size].map(|boundary| table_rule_style(mask, dashed, boundary)));
    let frame = match edges.as_flattened() {
        [first, rest @ ..] if *first != "none" && rest.iter().all(|style| style == first) => {
            Some(*first)
        },
        _ => None,
    };
    if let Some(frame) = frame {
        attr("frame", frame);
    } else {
        // A MathML frame covers all four sides in one style. The extension
        // encodes just the partial or mixed exterior edges so standard
        // interior lists remain editable.
        for (key, dashed_key, mask, dashed, size) in [
            (
                "data-mathema-col-seps",
                "data-mathema-dashed-col-seps",
                col_seps,
                dashes.cols,
                columns,
            ),
            (
                "data-mathema-row-seps",
                "data-mathema-dashed-row-seps",
                row_seps,
                dashes.rows,
                rows,
            ),
        ] {
            let exterior = 1 | u32::try_from(size)
                .ok()
                .and_then(|n| 1u32.checked_shl(n))
                .unwrap_or(0);
            let edges = mask & exterior;
            if edges != 0 {
                attr(key, &format!("0x{edges:x}"));
            }
            let dashed_edges = edges & dashed;
            if dashed_edges != 0 {
                attr(dashed_key, &format!("0x{dashed_edges:x}"));
            }
        }
    }
    if let Some(padded) = array_style {
        attr(
            "data-mathema-array-style",
            if padded { "true" } else { "false" },
        );
    }
}

// A named <mo> is a MathML core operator and can carry movablelimits.
// A TeX operator made of multiple elements is not a core <mo>, so its
// enclosing script element must reflect the current math style.
enum ScriptBase {
    Named(LimitStyle),
    Structured(LimitStyle),
    OperatorGroup,
    Other,
}

struct ScriptPlacement {
    stacked: bool,
    base_movable: Option<bool>,
}

impl ScriptBase {
    fn for_node(mut node: &MathNode) -> Self {
        while let MathNode::Row(nodes) = node {
            let [only] = nodes.as_slice() else { break };
            node = only;
        }
        match node {
            MathNode::Row(nodes) if is_idotsint(nodes) => Self::OperatorGroup,
            MathNode::Operator(attr) => Self::Named(attr.limit_style),
            MathNode::StructuredOperator { form, .. } => Self::Structured(form.limit_style()),
            MathNode::MathAtom {
                atom_type: MathAtomType::Op,
                ..
            } => Self::OperatorGroup,
            _ => Self::Other,
        }
    }

    fn for_compact(arena: &AstArena, mut id: NodeId) -> Self {
        while let CompactNode::Row(span) = *arena.node(id) {
            let &[only] = arena.children(span) else { break };
            id = only;
        }
        match *arena.node(id) {
            CompactNode::Row(span)
                if crate::ast::normalize::is_idotsint_ids(arena, arena.children(span)) =>
            {
                Self::OperatorGroup
            },
            CompactNode::Operator { limits, .. } => Self::Named(limits),
            CompactNode::StructuredOperator { form, .. } => Self::Structured(form.limit_style()),
            CompactNode::MathAtom {
                atom_type: MathAtomType::Op,
                ..
            } => Self::OperatorGroup,
            _ => Self::Other,
        }
    }

    fn placement(&self, under_over: Option<bool>, display: MathStyle) -> ScriptPlacement {
        match self {
            Self::Named(style) => {
                let movable = under_over.or(match style {
                    LimitStyle::Default => Some(true),
                    LimitStyle::AboveBelow => Some(false),
                    LimitStyle::SubSup => None,
                });
                ScriptPlacement {
                    stacked: movable.is_some(),
                    base_movable: movable,
                }
            },
            Self::Structured(style) => {
                let movable = under_over.or(match style {
                    LimitStyle::Default => Some(true),
                    LimitStyle::AboveBelow => Some(false),
                    LimitStyle::SubSup => None,
                });
                ScriptPlacement {
                    stacked: movable.is_some_and(|moves| !moves || display.is_display()),
                    base_movable: movable,
                }
            },
            Self::OperatorGroup => ScriptPlacement {
                stacked: under_over.is_some_and(|movable| !movable || display.is_display()),
                base_movable: under_over,
            },
            Self::Other => ScriptPlacement {
                stacked: under_over.is_some(),
                base_movable: under_over,
            },
        }
    }

    fn allows_glyph_accent(&self) -> bool {
        match self {
            Self::Named(style) => *style != LimitStyle::AboveBelow,
            Self::Structured(style) => *style != LimitStyle::AboveBelow,
            Self::Other => true,
            // An explicit `\limits` on a compound operator has no style field
            // in MathAtom. Keep its fixed under/over wrapper unaccented.
            Self::OperatorGroup => false,
        }
    }
}

/// Whether a decoration is a brace or line over an operator group, which no
/// limit of it is.
fn stretches_over_operator(decoration: &str) -> bool {
    matches!(
        decoration,
        "overbrace" | "underbrace" | "overline" | "underline"
    )
}

fn named_movable_attr(style: LimitStyle) -> Option<&'static str> {
    match style {
        LimitStyle::Default => Some("true"),
        LimitStyle::AboveBelow => Some("false"),
        LimitStyle::SubSup => None,
    }
}

/// A single letter or punctuation might otherwise be read as a symbol.
fn needs_operator_marker(name: &str, limits: LimitStyle, scripted: bool) -> bool {
    // Without a marker, a bare built-in name such as lim defaults to movable
    // limits on import. Retain an explicit side-script choice as well.
    if !scripted
        && limits == LimitStyle::SubSup
        && crate::unicode::symbols::operator_has_limits(name)
    {
        return true;
    }
    let mut chars = name.chars();
    !chars.next().is_some_and(|first| {
        first.is_alphabetic() && !chars.as_str().is_empty() && chars.all(char::is_alphabetic)
    })
}

#[inline]
fn is_mathml_accent_glyph(node: &MathNode) -> bool {
    match node {
        MathNode::Symbol(_, text) => {
            let mut chars = text.chars();
            let Some(ch) = chars.next() else {
                return false;
            };
            chars.next().is_none() && crate::unicode::symbols::is_accent_glyph(ch)
        },
        MathNode::Row(nodes) if nodes.len() == 1 => is_mathml_accent_glyph(&nodes[0]),
        _ => false,
    }
}

#[inline]
fn is_mathml_accent_glyph_fast(arena: &AstArena, id: NodeId) -> bool {
    match *arena.node(id) {
        CompactNode::Symbol(_, sid) => {
            let mut chars = arena.str_val(sid).chars();
            let Some(ch) = chars.next() else {
                return false;
            };
            chars.next().is_none() && crate::unicode::symbols::is_accent_glyph(ch)
        },
        CompactNode::Row(span) if arena.children(span).len() == 1 => {
            is_mathml_accent_glyph_fast(arena, arena.children(span)[0])
        },
        _ => false,
    }
}

fn mathml_script_decoration(node: &MathNode, position: AccentPosition) -> Option<&'static str> {
    let MathNode::Symbol(_, text) = node else {
        return None;
    };
    crate::unicode::symbols::fixed_script_decoration(text, position)
}

fn mathml_script_decoration_fast(
    arena: &AstArena,
    id: NodeId,
    position: AccentPosition,
) -> Option<&'static str> {
    let CompactNode::Symbol(_, sid) = *arena.node(id) else {
        return None;
    };
    crate::unicode::symbols::fixed_script_decoration(arena.str_val(sid), position)
}

fn write_scripts(
    w: &mut XmlWriter,
    base: &MathNode,
    lower: Option<&MathNode>,
    upper: Option<&MathNode>,
    under_over: Option<bool>,
    display: MathStyle,
) -> Result<()> {
    let script_base = ScriptBase::for_node(base);
    let place = script_base.placement(under_over, display);
    let stretches = || {
        upper
            .and_then(|node| mathml_script_decoration(node, AccentPosition::Above))
            .or_else(|| {
                lower.and_then(|node| mathml_script_decoration(node, AccentPosition::Below))
            })
            .is_some_and(stretches_over_operator)
    };
    let accent_value =
        if under_over == Some(false) && (script_base.allows_glyph_accent() || stretches()) {
            "true"
        } else {
            "false"
        };
    let Some(tag) = script_tag(place.stacked, lower.is_some(), upper.is_some()) else {
        return write_argument(w, base, display);
    };
    let function = match base {
        MathNode::Operator(attr) if place.base_movable.is_none() => Some(&*attr.name)
            .filter(|name| is_identifier_function(name, attr.limit_style, true, w.plain_font())),
        _ => None,
    };
    let start = w.written();
    if function.is_some() {
        w.function_at = start;
    }
    let mut elem = BytesStart::new(tag);
    if under_over == Some(false) && accent_value == "true" && tag != "munderover" {
        if let Some(name) =
            upper.and_then(|node| mathml_script_decoration(node, AccentPosition::Above))
        {
            elem.push_attribute(("data-mathema-accent-decoration", name));
        } else if let Some(name) =
            lower.and_then(|node| mathml_script_decoration(node, AccentPosition::Below))
        {
            elem.push_attribute(("data-mathema-accent-decoration", name));
        } else if upper.or(lower).is_some_and(is_mathml_accent_glyph) {
            elem.push_attribute(("data-mathema-accent-decoration", SCRIPT_MARK));
        }
    }
    if place.stacked {
        if lower.is_some_and(is_mathml_accent_glyph) {
            elem.push_attribute(("accentunder", accent_value));
        }
        if upper.is_some_and(is_mathml_accent_glyph) {
            elem.push_attribute(("accent", accent_value));
        }
    }
    w.write_event(Event::Start(elem)).map_err(to_err)?;
    if let Some(movable) = place.base_movable {
        write_limit_base(w, base, movable, display)?;
    } else if let Some(name) = function {
        write_function_identifier(w, name)?;
    } else if let MathNode::Operator(attr) = base {
        write_named_operator(w, &attr.name, attr.limit_style, true)?;
    } else {
        write_argument(w, base, display)?;
    }
    let stretches = place.stacked && accent_value == "true";
    for (script, style) in [(lower, display.sub()), (upper, display.sup())] {
        match script {
            Some(node @ MathNode::Symbol(_, text))
                if stretches && is_stretchy_accent(text) && is_mathml_accent_glyph(node) =>
            {
                write_raw(w, r#"<mo stretchy="true">"#)?;
                w.write_event(Event::Text(BytesText::new(text)))
                    .map_err(to_err)?;
                w.close("mo")?;
            },
            Some(script) => write_argument(w, script, style)?,
            None => {},
        }
    }
    w.write_event(Event::End(BytesEnd::new(tag)))
        .map_err(to_err)?;
    // Not a function in its scripts.
    if function.is_some() {
        w.function_at = start;
    }
    Ok(())
}

fn write_scripts_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    base: NodeId,
    lower: NodeId,
    upper: NodeId,
    under_over: Option<bool>,
    display: MathStyle,
) {
    let script_base = ScriptBase::for_compact(arena, base);
    let place = script_base.placement(under_over, display);
    let decoration = |id: NodeId, position| {
        id.is_some()
            .then(|| mathml_script_decoration_fast(arena, id, position))
            .flatten()
    };
    let stretches = || {
        decoration(upper, AccentPosition::Above)
            .or_else(|| decoration(lower, AccentPosition::Below))
            .is_some_and(stretches_over_operator)
    };
    let accent_value =
        if under_over == Some(false) && (script_base.allows_glyph_accent() || stretches()) {
            "true"
        } else {
            "false"
        };
    let Some(tag) = script_tag(place.stacked, lower.is_some(), upper.is_some()) else {
        return write_argument_fast(buf, arena, base, display);
    };
    let function = match *arena.node(base) {
        CompactNode::Operator { name, limits } if place.base_movable.is_none() => {
            let name = arena.str_val(name);
            is_identifier_function(name, limits, true, buf.plain_font()).then_some(name)
        },
        _ => None,
    };
    let start = buf.len();
    if function.is_some() {
        buf.function_at = start;
    }
    buf.push('<');
    buf.push_str(tag);
    if under_over == Some(false) && accent_value == "true" && tag != "munderover" {
        if let Some(name) = decoration(upper, AccentPosition::Above) {
            buf.push_str(" data-mathema-accent-decoration=\"");
            buf.push_str(name);
            buf.push('"');
        } else if let Some(name) = decoration(lower, AccentPosition::Below) {
            buf.push_str(" data-mathema-accent-decoration=\"");
            buf.push_str(name);
            buf.push('"');
        } else if [upper, lower]
            .iter()
            .any(|&id| id.is_some() && is_mathml_accent_glyph_fast(arena, id))
        {
            buf.push_str(" data-mathema-accent-decoration=\"");
            buf.push_str(SCRIPT_MARK);
            buf.push('"');
        }
    }
    if place.stacked {
        for (attr, id) in [("accentunder", lower), ("accent", upper)] {
            if id.is_some() && is_mathml_accent_glyph_fast(arena, id) {
                buf.push(' ');
                buf.push_str(attr);
                buf.push_str("=\"");
                buf.push_str(accent_value);
                buf.push('"');
            }
        }
    }
    buf.push('>');
    if let Some(movable) = place.base_movable {
        write_limit_base_fast(buf, arena, base, movable, display);
    } else if let Some(name) = function {
        write_sized(buf, arena, base, display, |buf| {
            write_function_name(buf, name)
        });
    } else if let CompactNode::Operator { name, limits } = *arena.node(base) {
        write_sized(buf, arena, base, display, |buf| {
            write_named_operator_fast(buf, arena.str_val(name), limits, true);
        });
    } else {
        write_argument_fast(buf, arena, base, display);
    }
    let stretches = place.stacked && accent_value == "true";
    for (script, style) in [(lower, display.sub()), (upper, display.sup())] {
        if !script.is_some() {
            continue;
        }
        match *arena.node(script) {
            CompactNode::Symbol(_, sid)
                if stretches
                    && is_stretchy_accent(arena.str_val(sid))
                    && is_mathml_accent_glyph_fast(arena, script) =>
            {
                write_sized(buf, arena, script, style, |buf| {
                    buf.push_str(r#"<mo stretchy="true">"#);
                    xml_escape_into(buf, arena.str_val(sid));
                    close_tag(buf, "mo");
                });
            },
            _ => write_argument_fast(buf, arena, script, style),
        }
    }
    close_tag(buf, tag);
    // Not a function in its scripts.
    if function.is_some() {
        buf.function_at = start;
    }
}

/// Select the MathML script element and whether its limits move to the side
/// in compact math style. Fixed side scripts use the sub/sup family directly.
fn nary_script_tag(
    op: char,
    limits: LimitStyle,
    sub: bool,
    sup: bool,
) -> Option<(&'static str, bool)> {
    let movable =
        limits == LimitStyle::Default && !crate::unicode::symbols::is_integral_operator(op);
    let stacked = movable || limits == LimitStyle::AboveBelow;
    script_tag(stacked, sub, sup).map(|tag| (tag, movable))
}

fn script_tag(stacked: bool, sub: bool, sup: bool) -> Option<&'static str> {
    Some(match (stacked, sub, sup) {
        (_, false, false) => return None,
        (true, true, true) => "munderover",
        (true, true, false) => "munder",
        (true, false, true) => "mover",
        (false, true, true) => "msubsup",
        (false, true, false) => "msub",
        (false, false, true) => "msup",
    })
}

#[inline]
fn is_empty_math_node(node: &MathNode) -> bool {
    matches!(node, MathNode::Row(children) if children.is_empty())
}

#[inline]
fn is_empty_compact_node(arena: &AstArena, id: NodeId) -> bool {
    id == NodeId::NONE
        || matches!(*arena.node(id), CompactNode::Row(span) if arena.children(span).is_empty())
}

#[inline]
fn write_mi_fast(buf: &mut XmlBuffer, s: &str) {
    // A plain variable.
    if let [byte] = s.as_bytes()
        && byte.is_ascii_alphabetic()
        && buf.plain_font()
    {
        buf.push_str("<mi>");
        buf.push(char::from(*byte));
        buf.push_str("</mi>");
        return;
    }
    if let Some(variant) = identifier_variant(s, buf.operator_font, buf.letter_style) {
        buf.push_str(r#"<mi mathvariant=""#);
        buf.push_str(variant);
        buf.push_str(r#"">"#);
    } else {
        buf.push_str("<mi>");
    }
    xml_escape_into(buf, s);
    buf.push_str("</mi>");
}

#[inline]
fn write_mo_char_fast(buf: &mut XmlBuffer, ch: char, movable: Option<bool>, color: Option<&str>) {
    if !is_listed_large_operator(ch) {
        buf.push_str("<mo largeop=\"true\"");
    } else {
        buf.push_str("<mo");
    }
    if let Some(color) = color {
        buf.push_str(" mathcolor=\"");
        xml_escape_into(buf, color);
        buf.push('"');
    }
    buf.push_str(match movable {
        Some(true) => " movablelimits=\"true\">",
        Some(false) => " movablelimits=\"false\">",
        None => ">",
    });
    write_inline_glyph(buf, ch);
    buf.push_str("</mo>");
}

#[inline]
fn write_inline_glyph(buf: &mut XmlBuffer, ch: char) {
    buf.invalid_glyph |= !xml_chars::is_xml_char(ch);
    let mut glyph = [0; 4];
    xml_escape_into(buf, ch.encode_utf8(&mut glyph));
}

/// Whether [`write_bare_limit_base`] writes the node's element itself, without
/// the code that adds the node's size.
fn writes_own_tag(arena: &AstArena, id: NodeId, movable: bool) -> bool {
    match *arena.node(id) {
        CompactNode::Operator { .. }
        | CompactNode::StructuredOperator { .. }
        | CompactNode::MathAtom {
            atom_type: MathAtomType::Op,
            ..
        } => true,
        CompactNode::Symbol(SymbolKind::LargeOp, sid) => {
            movable && single_operator_char(arena.str_val(sid)).is_some()
        },
        _ => false,
    }
}

fn write_limit_base_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    id: NodeId,
    movable: bool,
    display_style: MathStyle,
) {
    if arena.has_attrs() && writes_own_tag(arena, id, movable) {
        return write_sized(buf, arena, id, display_style, |buf| {
            write_bare_limit_base(buf, arena, id, movable, display_style);
        });
    }
    write_bare_limit_base(buf, arena, id, movable, display_style);
}

fn write_bare_limit_base(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    id: NodeId,
    movable: bool,
    display_style: MathStyle,
) {
    match *arena.node(id) {
        CompactNode::Color { color, content }
            if crate::css_colors::paint::is_css_color(arena.str_val(color)) =>
        {
            let color = arena.str_val(color);
            if let CompactNode::Symbol(SymbolKind::LargeOp, sid) = *arena.node(content)
                && arena.attrs(content).is_none()
                && let Some(ch) = single_operator_char(arena.str_val(sid))
            {
                return write_mo_char_fast(buf, ch, Some(movable), Some(color));
            }
            buf.push_str("<mstyle mathcolor=\"");
            xml_escape_into(buf, color);
            buf.push_str("\">");
            write_limit_base_fast(buf, arena, content, movable, display_style);
            close_tag(buf, "mstyle");
        },
        CompactNode::Operator { name, .. } => write_named_operator_fast(
            buf,
            arena.str_val(name),
            if movable {
                LimitStyle::Default
            } else {
                LimitStyle::AboveBelow
            },
            true,
        ),
        CompactNode::MathAtom {
            atom_type: MathAtomType::Op,
            content,
        } => write_atom_group_fast(buf, arena, content, "OP", movable, display_style),
        CompactNode::StructuredOperator { content, form } => {
            write_structured_operator_group_fast(buf, arena, content, form, movable, display_style)
        },
        CompactNode::Symbol(SymbolKind::LargeOp, sid) if movable => {
            if let Some(ch) = single_operator_char(arena.str_val(sid)) {
                write_mo_char_fast(buf, ch, Some(true), None);
            } else {
                write_argument_fast(buf, arena, id, display_style);
            }
        },
        CompactNode::Row(span)
            if movable && crate::ast::normalize::is_idotsint_ids(arena, arena.children(span)) =>
        {
            buf.push_str(r#"<mrow data-mathema-limits="movable">"#);
            write_nodes_fast(buf, arena, arena.children(span), display_style, false);
            close_tag(buf, "mrow");
        },
        CompactNode::Row(span) if arena.children(span).len() == 1 => {
            open_tag(buf, "mrow");
            write_limit_base_fast(buf, arena, arena.children(span)[0], movable, display_style);
            close_tag(buf, "mrow");
        },
        _ => write_argument_fast(buf, arena, id, display_style),
    }
}

fn write_atom_group_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    content: NodeId,
    class: &str,
    movable: bool,
    display_style: MathStyle,
) {
    buf.push_str(r#"<mrow data-mjx-texclass=""#);
    buf.push_str(class);
    if movable {
        buf.push_str(r#"" data-mathema-limits="movable">"#);
    } else {
        buf.push_str(r#"">"#);
    }
    if let CompactNode::Row(span) = *arena.node(content) {
        write_nodes_fast(buf, arena, arena.children(span), display_style, false);
    } else {
        write_node_fast(buf, arena, content, display_style);
    }
    close_tag(buf, "mrow");
}

fn write_structured_operator_group_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    content: NodeId,
    form: OperatorNameForm,
    movable: bool,
    display_style: MathStyle,
) {
    buf.push_str(r#"<mrow data-mjx-texclass="OP""#);
    buf.push_str(r#" data-mathema-structured-operator=""#);
    buf.push_str(structured_operator_marker(form));
    buf.push('"');
    if movable {
        buf.push_str(r#" data-mathema-limits="movable""#);
    }
    buf.push('>');
    buf.with_operator_font(Some(TextStyle::Normal), |buf| match *arena.node(content) {
        CompactNode::Row(span) => {
            write_nodes_fast(buf, arena, arena.children(span), display_style, false)
        },
        _ => write_node_fast(buf, arena, content, display_style),
    });
    close_tag(buf, "mrow");
}

fn write_named_operator_fast(buf: &mut XmlBuffer, name: &str, limits: LimitStyle, scripted: bool) {
    buf.push_str("<mo");
    operator_attributes(name, limits, scripted, |key, value| {
        buf.push(' ');
        buf.push_str(key);
        buf.push_str("=\"");
        buf.push_str(value);
        buf.push('"');
    });
    buf.push('>');
    xml_escape_into(buf, name);
    close_tag(buf, "mo");
}

/// Write an unscripted function name.
fn write_function_fast(buf: &mut XmlBuffer, name: &str, limits: LimitStyle) {
    if !is_identifier_function(name, limits, false, buf.plain_font()) {
        return write_named_operator_fast(buf, name, limits, false);
    }
    buf.function_at = buf.len();
    write_function_name(buf, name);
}

fn write_function_name(buf: &mut XmlBuffer, name: &str) {
    let tag = function_tag(name, buf.plain_font());
    buf.push_str(tag);
    xml_escape_into(buf, name);
    close_tag(buf, "mi");
}

#[inline]
fn write_box_child_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    child: NodeId,
    text_size: bool,
    display_style: MathStyle,
) {
    if text_size {
        buf.push_str(r#"<mstyle displaystyle="false" scriptlevel="0">"#);
    }
    write_node_fast(
        buf,
        arena,
        child,
        if text_size {
            MathStyle::Text
        } else {
            display_style
        },
    );
    if text_size {
        buf.push_str("</mstyle>");
    }
}

fn write_mo_fence_fast(buf: &mut XmlBuffer, text: &str, form: Option<&str>, stretchy: bool) {
    buf.push_str("<mo fence=\"true\"");
    if let Some(form) = form {
        buf.push_str(" form=\"");
        buf.push_str(form);
        buf.push('"');
    }
    if stretchy {
        buf.push_str(" stretchy=\"true\" symmetric=\"true\"");
    }
    buf.push('>');
    xml_escape_into(buf, text);
    buf.push_str("</mo>");
}

fn write_mo_middle_fast(buf: &mut XmlBuffer, text: &str) {
    write_mo_fence_fast(buf, text, middle_form(text), true);
}

fn write_mo_separator_fast(buf: &mut XmlBuffer, text: &str) {
    buf.push_str("<mo separator=\"true\">");
    xml_escape_into(buf, text);
    buf.push_str("</mo>");
}

fn write_literal_fence_fast(buf: &mut XmlBuffer, text: &str) {
    buf.push_str("<mo stretchy=\"false\">");
    xml_escape_into(buf, text);
    buf.push_str("</mo>");
}

fn write_literal_delimiter_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    id: NodeId,
    kind: SymbolKind,
    text: &str,
) {
    let start = buf.len();
    write_mo_symbol_marked_fast(buf, kind, text, symbol_marker(kind, text), true);
    if let Some(size) = arena.attrs(id).and_then(|attrs| attrs.size) {
        let attributes = size_attributes(size, buf.base_pt);
        buf.insert_str(start + "<mo".len(), &attributes);
    }
}

/// A fence glyph that a fence would take for its own.
fn is_literal_fence_glyph(text: &str) -> bool {
    matches!(text, "∣" | "∥")
}

fn write_nodes_fenced_fast(
    buf: &mut XmlBuffer,
    arena: &AstArena,
    nodes: &[NodeId],
    display_style: MathStyle,
    carried: &mut Option<u8>,
) {
    if buf.has_sizes {
        return write_sized_fast(
            buf,
            arena,
            nodes,
            display_style,
            false,
            carried,
            write_fenced_node_fast,
        );
    }
    write_style_sequence_fast(
        buf,
        arena,
        nodes,
        display_style,
        false,
        write_fenced_node_fast,
    );
}

#[inline]
fn write_fenced_node_fast(buf: &mut XmlBuffer, arena: &AstArena, id: NodeId, style: MathStyle) {
    if let CompactNode::Symbol(kind, sid) = *arena.node(id) {
        let text = arena.str_val(sid);
        if is_literal_fence_glyph(text) && kind == SymbolKind::Fence {
            write_literal_fence_fast(buf, text);
            return;
        }
        if matches!(kind, SymbolKind::Open | SymbolKind::Close) {
            write_literal_delimiter_fast(buf, arena, id, kind, text);
            return;
        }
        if kind == SymbolKind::Punctuation {
            write_mo_separator_fast(buf, text);
            return;
        }
    }
    write_node_fast(buf, arena, id, style);
}

fn compact_fenced_content_needs_stretch(arena: &AstArena, content: NodeSpan) -> bool {
    arena.children(content).iter().any(|&id| {
        matches!(
            *arena.node(id),
            CompactNode::Symbol(SymbolKind::Fence, sid)
                if is_literal_fence_glyph(arena.str_val(sid))
        )
    })
}

fn needs_explicit_endpoint_roles(open: &str, close: &str) -> bool {
    crate::unicode::operators::closing_fence(open) != Some(close)
}

fn write_mo_symbol_fast(buf: &mut XmlBuffer, kind: SymbolKind, s: &str) {
    // These ordinary dictionary entries carry their TeX class without any
    // attributes. Avoid looking the class up again for every occurrence.
    let element = match (kind, s) {
        (SymbolKind::BinaryOp, "+") => "<mo>+</mo>",
        (SymbolKind::BinaryOp, "−") => "<mo>−</mo>",
        (SymbolKind::Relation, "=") => "<mo>=</mo>",
        (SymbolKind::Punctuation, ",") => "<mo>,</mo>",
        _ => return write_mo_symbol_marked_fast(buf, kind, s, symbol_marker(kind, s), false),
    };
    buf.push_str(element);
}

fn write_mo_symbol_marked_fast(
    buf: &mut XmlBuffer,
    kind: SymbolKind,
    s: &str,
    marker: Option<&'static str>,
    non_fence: bool,
) {
    if !non_fence
        && (kind == SymbolKind::Ordinary && marker.is_none() && is_identifier_symbol(s)
            || is_ordinary_bar(kind, s))
    {
        return simple_element(buf, "<mi>", s, "</mi>");
    }
    buf.push_str("<mo");
    symbol_attributes(kind, s, marker, non_fence, |key, value| {
        buf.push(' ');
        buf.push_str(key);
        buf.push_str("=\"");
        buf.push_str(value);
        buf.push('"');
    });
    buf.push('>');
    xml_escape_into(buf, s);
    buf.push_str("</mo>");
}

/// The `data-mathema-box` value of a box that is not the framed box
/// `menclose notation="box"` means by itself.
/// The shape to write for a box whose colors MathML cannot carry are
/// dropped: what the colors implied, so the box keeps its geometry.
fn written_box_shape(shape: BoxShape, colors: [&str; 2], written: [&str; 2]) -> BoxShape {
    if shape != BoxShape::Auto || colors == written {
        return shape;
    }
    let [bg, border] = colors.map(|c| !c.is_empty());
    if shape.is_cell_background(bg, border) {
        BoxShape::CellBackground
    } else if shape.is_framed(bg, border) {
        BoxShape::Framed
    } else {
        BoxShape::Padded
    }
}

/// The shape of an unframed box written as a padded background, which
/// reads back as [`BoxShape::Padded`] unless marked. The marker says what
/// the written background is, so a box written without one is the padding
/// it shows.
fn padded_shape_attr(shape: BoxShape, background: bool) -> Option<&'static str> {
    match shape {
        BoxShape::CellBackground if background => Some("cell"),
        BoxShape::Auto if background => Some("auto"),
        _ => None,
    }
}

/// The `data-mathema-box` value of a framed box written as `menclose`: only
/// a frame that follows from its colors is marked.
fn box_shape_attr(shape: BoxShape) -> Option<&'static str> {
    match shape {
        BoxShape::Auto => Some("auto"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::normalize::{normalize_compact_expr, normalize_expr};
    use crate::reader::Reader;
    use crate::reader::latex::LatexReader;
    use crate::reader::mathml::MathmlReader;

    fn write(node: MathNode) -> String {
        let expr = MathExpr::inline(vec![node]);
        let config = Config::default();
        MathmlWriter::write(&expr, &config).unwrap()
    }

    #[test]
    fn number() {
        let output = write(MathNode::Number("42".into()));
        assert!(output.contains("<mn>42</mn>"));
    }

    #[test]
    fn identifier() {
        let output = write(MathNode::Identifier("x".into()));
        assert!(output.contains("<mi>x</mi>"));
    }

    #[test]
    fn a_spanning_cell_keeps_the_following_authored_cell() {
        let xml = r#"<math><mtable><mtr><mtd columnspan="2"><mn>8</mn></mtd><mtd columnalign="right"><mn>9</mn></mtd></mtr><mtr><mn>1</mn><mn>2</mn><mn>3</mn></mtr></mtable></math>"#;
        let parsed = crate::from_mathml(xml).unwrap();
        let heap = parsed.expr();
        let compact = CompactExpr::from_math_expr(&heap).unwrap();
        let cfg = Config::default();
        let result = MathmlWriter::write(&heap, &cfg).unwrap();
        assert!(
            result.contains(r#"<mtd columnalign="right"><mn>9</mn></mtd>"#),
            "{result}"
        );
        assert_eq!(result, MathmlWriter::write_compact(&compact, &cfg).unwrap());
        assert_eq!(result, parsed.to_mathml().unwrap());
    }

    #[test]
    fn mixed_span_wrappers_do_not_change_table_shape() {
        let span = MathNode::SpannedCell {
            span: 6,
            alignment: ColumnAlign::Right,
            left_boundaries: vec![SpanBoundary::SuppressGlue, SpanBoundary::Rule],
            right_boundaries: vec![SpanBoundary::Rule, SpanBoundary::SuppressGlue],
            content: Box::new(MathNode::Number("1".into())),
        };
        let expr = MathExpr::inline(vec![MathNode::Matrix {
            kind: MatrixKind::Matrix,
            alignment: ColumnAlign::Left,
            rows: vec![vec![
                vec![span, MathNode::Number("2".into())],
                vec![MathNode::Number("3".into())],
            ]],
        }]);
        let config = Config::default();
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let xml = MathmlWriter::write(&expr, &config).unwrap();
        assert_eq!(xml.matches("<mtd ").count(), 2);
        assert!(!xml.contains("columnspan"));
        assert!(!xml.contains("data-mathema-left-rule"));
        assert_eq!(xml, MathmlWriter::write_compact(&compact, &config).unwrap());
        #[cfg(feature = "render")]
        {
            let opts = crate::render::RenderOptions::default();
            assert_eq!(
                crate::render::render_to_svg_text(&expr, &opts).unwrap(),
                crate::render::render_to_svg_text_compact(&compact, &opts).unwrap()
            );
        }
    }

    #[test]
    fn ordered_span_boundaries_survive_mathml_roundtrip() {
        let cell = MathNode::SpannedCell {
            span: 1,
            alignment: ColumnAlign::Left,
            left_boundaries: vec![SpanBoundary::SuppressGlue, SpanBoundary::Rule],
            right_boundaries: vec![SpanBoundary::Rule, SpanBoundary::Rule],
            content: Box::new(MathNode::Identifier("x".into())),
        };
        let expr = MathExpr::inline(vec![MathNode::Array {
            columns: vec![ColumnAlign::Left],
            rows: vec![vec![vec![cell]]],
            arraystretch: None,
            add_jot: false,
        }]);
        let config = Config::default();
        let xml = MathmlWriter::write(&expr, &config).unwrap();
        assert!(
            xml.contains(r#"data-mathema-left-boundaries="padding|rule""#),
            "{xml}"
        );
        assert!(
            xml.contains(r#"data-mathema-right-boundaries="rule|rule""#),
            "{xml}"
        );
        let reparsed = crate::from_mathml(&xml).unwrap();
        assert_eq!(reparsed.expr(), expr);
    }

    #[test]
    fn expansive_heap_spans_respect_the_compact_grid_limit() {
        let cell = MathNode::SpannedCell {
            span: 32768,
            alignment: ColumnAlign::Left,
            left_boundaries: Vec::new(),
            right_boundaries: Vec::new(),
            content: Box::new(MathNode::Number("1".into())),
        };
        let rows = vec![vec![vec![cell]]; 2];
        let expr = MathExpr::inline(vec![MathNode::Matrix {
            kind: MatrixKind::Matrix,
            alignment: ColumnAlign::Left,
            rows,
        }]);
        let is_grid_error = |err: crate::Error| {
            matches!(
                err,
                crate::Error::LimitExceeded {
                    kind: crate::error::LimitKind::ListLength,
                    limit: AstArena::MAX_CHILDREN
                }
            )
        };
        assert!(is_grid_error(
            CompactExpr::from_math_expr(&expr).unwrap_err()
        ));
        assert!(is_grid_error(
            MathmlWriter::write(&expr, &Config::default()).unwrap_err()
        ));
        #[cfg(feature = "render")]
        assert!(is_grid_error(
            crate::render::render_to_svg_text(&expr, &crate::render::RenderOptions::default())
                .unwrap_err()
        ));
    }

    #[test]
    fn minus_symbol_class_survives_mathml_round_trip() {
        for (source, expected_class) in [
            (r"x-y", "binary"),
            (r"-x", "binary"),
            (r"\mathord{-}", "ordinary"),
            (r"\mathord{−}", "ordinary"),
        ] {
            let parsed = crate::from_latex(source).unwrap();
            let mathml = parsed.to_mathml().unwrap();
            assert!(
                mathml.contains(if expected_class == "ordinary" {
                    r#"data-mjx-texclass="ORD" lspace="0em" rspace="0em""#
                } else {
                    "<mo>−</mo>"
                }),
                "{source}: {mathml}"
            );
            let roundtrip = crate::from_mathml(&mathml).unwrap();
            assert_eq!(mathml, roundtrip.to_mathml().unwrap(), "{source}");
            #[cfg(feature = "render")]
            assert_eq!(
                crate::test_svg::drawing(parsed.to_svg().unwrap()),
                crate::test_svg::drawing(roundtrip.to_svg().unwrap()),
                "{source}"
            );
        }

        let unmarked =
            crate::from_mathml(r#"<math><mi>x</mi><mo>−</mo><mi>y</mi></math>"#).unwrap();
        let marked = unmarked.to_mathml().unwrap();
        assert!(marked.contains("<mo>−</mo>"));
        assert_eq!(
            marked,
            crate::from_latex("x-y").unwrap().to_mathml().unwrap()
        );
    }

    #[test]
    fn explicit_nondefault_ascii_classes_survive_heap_and_compact_mathml() {
        let config = Config::default();
        for input in [
            r#"<math><mo data-mjx-texclass="REL">@</mo></math>"#,
            r#"<math><mo data-mjx-texclass="REL">?</mo></math>"#,
            r#"<math><mfenced><mo data-mjx-texclass="REL">@</mo></mfenced></math>"#,
        ] {
            let heap = MathmlReader::parse(input, &config).unwrap().expr;
            let compact = MathmlReader::parse_compact(input, &config).unwrap().expr;
            let heap_xml = MathmlWriter::write(&heap, &config).unwrap();
            let compact_xml = MathmlWriter::write_compact(&compact, &config).unwrap();
            assert_eq!(heap_xml, compact_xml, "{input}");
            assert!(
                heap_xml.contains(r#"data-mjx-texclass="REL""#),
                "{heap_xml}"
            );

            let reread_heap = MathmlReader::parse(&heap_xml, &config).unwrap().expr;
            let reread_compact = MathmlReader::parse_compact(&heap_xml, &config)
                .unwrap()
                .expr;
            assert_eq!(
                MathmlWriter::write(&reread_heap, &config).unwrap(),
                heap_xml
            );
            assert_eq!(
                MathmlWriter::write_compact(&reread_compact, &config).unwrap(),
                heap_xml
            );
        }

        let natural = crate::from_latex(r"a:b! a?b").unwrap().to_mathml().unwrap();
        assert!(!natural.contains("data-mjx-texclass"), "{natural}");

        for source in [r"\mathrel{@}", r"\mathrel{?}"] {
            let mathml = crate::from_latex(source).unwrap().to_mathml().unwrap();
            assert!(
                mathml.contains(r#"data-mjx-texclass="REL""#),
                "{source}: {mathml}"
            );
            assert_eq!(
                crate::from_mathml(&mathml).unwrap().to_mathml().unwrap(),
                mathml,
                "{source}"
            );
        }
    }

    #[test]
    fn text_style_and_whitespace_round_trip_on_heap_and_compact_paths() {
        let styles = [
            TextStyle::Normal,
            TextStyle::Bold,
            TextStyle::Italic,
            TextStyle::BoldItalic,
            TextStyle::Monospace,
            TextStyle::SansSerif,
            TextStyle::SansSerifBold,
            TextStyle::SansSerifItalic,
            TextStyle::SansSerifBoldItalic,
            TextStyle::DoubleStruck,
            TextStyle::Script,
            TextStyle::BoldScript,
            TextStyle::Fraktur,
            TextStyle::BoldFraktur,
        ];
        let config = Config::default();
        let texts = [
            (
                "  a  < b  ",
                "\u{00a0}\u{00a0}a \u{00a0}< b\u{00a0}\u{00a0}",
            ),
            ("\ta\nb\r", "\u{00a0}a b\u{00a0}"),
            ("\u{00a0} a\u{00a0}", "\u{00a0} a\u{00a0}"),
        ];
        for style in styles {
            for &(source, canonical) in &texts {
                let expr = MathExpr::inline(vec![MathNode::Text(style, source.into())]);
                let heap = MathmlWriter::write(&expr, &config).unwrap();
                let compact_expr = CompactExpr::from_math_expr(&expr).unwrap();
                let compact = MathmlWriter::write_compact(&compact_expr, &config).unwrap();
                assert_eq!(heap, compact, "style: {style:?}, source: {source:?}");
                if style == TextStyle::Normal {
                    assert!(heap.contains("<mtext>"), "{heap}");
                } else {
                    assert!(
                        heap.contains(&format!("mathvariant=\"{}\"", style_to_mathvariant(style))),
                        "style: {style:?}, output: {heap}"
                    );
                }

                let parsed = crate::reader::mathml::MathmlReader::parse(
                    &heap,
                    &config.with_display(DisplayStyle::Inline),
                )
                .unwrap()
                .expr;
                assert_eq!(
                    parsed.nodes,
                    vec![MathNode::Text(style, canonical.into())],
                    "style: {style:?}, source: {source:?}"
                );
                let rewritten = MathmlWriter::write(&parsed, &config).unwrap();
                assert_eq!(rewritten, heap, "style: {style:?}, source: {source:?}");
            }
        }
    }

    #[test]
    fn ordinary_vertical_bars_keep_their_mathml_class() {
        let config = Config::default();
        for source in [
            r"\vert",
            r"\Vert",
            r"\left(\vert x\vert\right)",
            r"\Set{\vert x\vert|P}",
        ] {
            let original = crate::from_latex(source).unwrap();
            let mathml = original.to_mathml().unwrap();
            assert!(mathml.contains("fence=\"false\""), "{source}: {mathml}");
            assert!(mathml.contains("stretchy=\"false\""), "{source}: {mathml}");
            let imported = crate::from_mathml(&mathml).unwrap();
            assert_eq!(imported.to_mathml().unwrap(), mathml, "{source}");
            #[cfg(feature = "render")]
            assert_eq!(
                crate::test_svg::drawing(imported.to_svg_text().unwrap()),
                crate::test_svg::drawing(original.to_svg_text().unwrap())
            );

            let raw_heap = LatexReader::parse(source, &config).unwrap().expr;
            let raw_compact = LatexReader::parse_compact(source, &config).unwrap().expr;
            assert_eq!(
                MathmlWriter::write(&raw_heap, &config).unwrap(),
                MathmlWriter::write_compact(&raw_compact, &config).unwrap(),
                "raw heap/compact: {source}"
            );

            let mut normalized_heap = raw_heap.clone();
            normalize_expr(&mut normalized_heap).unwrap();
            let mut normalized_compact = raw_compact.clone();
            normalize_compact_expr(&mut normalized_compact).unwrap();
            assert_eq!(
                MathmlWriter::write(&normalized_heap, &config).unwrap(),
                MathmlWriter::write_compact(&normalized_compact, &config).unwrap(),
                "normalized heap/compact: {source}"
            );
        }
    }

    #[test]
    fn text_without_whitespace_keeps_style() {
        let expr = MathExpr::inline(vec![MathNode::Text(TextStyle::Bold, "hello".into())]);
        let output = MathmlWriter::write(&expr, &Config::default()).unwrap();
        assert!(output.contains("<mtext mathvariant=\"bold\">hello</mtext>"));
        assert!(!output.contains("xml:space"));
    }

    #[test]
    fn middle_and_slash_delimiters_request_symmetric_stretching() {
        for (source, operator) in [
            (
                r"\left(\frac{1}{x}\middle|y\right)",
                r#"stretchy="true" symmetric="true">|</mo>"#,
            ),
            (
                r"\left\backslash\frac{1}{x}\right/",
                r#"fence="true" stretchy="true" symmetric="true">\</mo>"#,
            ),
        ] {
            let result = crate::from_latex(source).unwrap();
            let xml = result.to_mathml().unwrap();
            assert_eq!(
                MathmlWriter::write(&result.expr(), &Config::default()).unwrap(),
                xml
            );
            assert!(xml.contains(operator), "{source}: {xml}");
            assert_eq!(crate::from_mathml(&xml).unwrap().to_mathml().unwrap(), xml);
        }
    }

    #[test]
    fn negative_mspace_has_a_signed_browser_advance_and_round_trips() {
        let formula = crate::from_latex(r"a\hskip-.25em b").unwrap();
        let xml = formula.to_mathml().unwrap();
        assert!(
            xml.contains(r#"<mspace width="0em" style="margin-inline-start:-0.25em"/>"#),
            "{xml}"
        );
        assert_eq!(
            xml,
            MathmlWriter::write(&formula.expr(), &Config::default()).unwrap()
        );
        let again = crate::from_mathml(&xml).unwrap();
        assert_eq!(again.to_mathml().unwrap(), xml);
        assert_eq!(
            crate::from_mathml(r#"<math><mspace width="-.25em"/></math>"#)
                .unwrap()
                .expr()
                .nodes,
            vec![MathNode::Space(Rational::new(-1, 4))]
        );
    }

    #[test]
    fn fraction() {
        let output = write(MathNode::Fraction {
            kind: FractionKind::Normal,
            num: Box::new(MathNode::Number("1".into())),
            den: Box::new(MathNode::Number("2".into())),
            thickness: None,
        });
        assert!(output.contains("<mfrac>"));
        assert!(output.contains("<mn>1</mn>"));
        assert!(output.contains("<mn>2</mn>"));
    }

    #[test]
    fn operator_accents_keep_true_accents_separate_from_limit_labels() {
        for (latex, accent) in [
            (r"\overset{¯}{\lim}", true),
            (r"\overset{¯}{\operatorname{rate}}", true),
            (r"\overset{¯}{\mathop{lim}}", true),
            (r"\overline{\lim}", true),
            (r"\overset{!}{\lim}", false),
            (r"\lim\limits^¯", false),
            (r"\overset{!}{=}", false),
        ] {
            let result = crate::from_latex(latex).unwrap();
            let heap = MathmlWriter::write(&result.expr(), &Config::default()).unwrap();
            let compact =
                MathmlWriter::write_compact(result.compact_expr(), &Config::default()).unwrap();
            assert_eq!(heap, compact, "heap/compact mismatch for {latex}");
            assert_eq!(heap.contains("accent=\"true\""), accent, "{latex}: {heap}");
        }

        let authored = r#"<math><mover accent="true"><mo>lim</mo><mo>¯</mo></mover></math>"#;
        let output =
            crate::convert(authored, crate::Format::MathML, crate::Format::MathML).unwrap();
        assert!(output.contains(r#"<mover accent="true"><mo movablelimits="false" lspace="0.1667em" rspace="0.1667em">lim</mo>"#));
        let movable = authored.replace("<mo>lim", r#"<mo movablelimits="true">lim"#);
        let output = crate::from_mathml(&movable).unwrap().to_mathml().unwrap();
        assert!(output.contains("<mover accent=\"true\"><mi>lim</mi>"));
        for source in [r"\lim\limits^¯", r"\mathop{x}\limits_¯"] {
            let xml = crate::from_latex(source).unwrap().to_mathml().unwrap();
            assert!(
                xml.contains(r#"accent="false""#) || xml.contains(r#"accentunder="false""#),
                "{xml}"
            );
            assert_eq!(crate::from_mathml(&xml).unwrap().to_mathml().unwrap(), xml);
        }
    }

    #[test]
    fn text_sizing_is_separate_from_an_upright_font() {
        let xml = r#"<math><menclose notation="actuarial"><mi mathvariant="normal">x</mi></menclose></math>"#;
        let parsed = crate::from_mathml(xml).unwrap();
        let normalized = parsed.to_mathml().unwrap();
        assert!(
            normalized.contains(r#"mathvariant="normal""#),
            "{normalized}"
        );
        assert!(!normalized.contains(r#"scriptlevel="0""#), "{normalized}");
        for mode in [true, false] {
            for node in [
                MathNode::Actuarial {
                    content: Box::new(MathNode::Identifier("x".into())),
                    text_mode: mode,
                },
                MathNode::Reflect {
                    content: Box::new(MathNode::Identifier("x".into())),
                    text_mode: mode,
                },
            ] {
                let expr = MathExpr::block(vec![node]);
                let compact = CompactExpr::from_math_expr(&expr).unwrap();
                for output in [
                    MathmlWriter::write(&expr, &Config::default()).unwrap(),
                    MathmlWriter::write_compact(&compact, &Config::default()).unwrap(),
                ] {
                    assert_eq!(output.matches("<mi>x</mi>").count(), 1, "{output}");
                    assert_eq!(output.contains(r#"scriptlevel="0""#), mode);
                    let round = crate::from_mathml(&output).unwrap().to_mathml().unwrap();
                    assert_eq!(round, output);
                }
            }
        }
    }

    #[test]
    fn actuarial_text_mode_emits_standard_size_hints() {
        let text = write(MathNode::Actuarial {
            content: Box::new(MathNode::Identifier("x".into())),
            text_mode: true,
        });
        assert!(text.contains("notation=\"actuarial\""));
        assert!(text.contains("displaystyle=\"false\""));
        assert!(text.contains("scriptlevel=\"0\""));

        let inherited = write(MathNode::Actuarial {
            content: Box::new(MathNode::Identifier("x".into())),
            text_mode: false,
        });
        assert!(inherited.contains("notation=\"actuarial\""));
        assert!(!inherited.contains("scriptlevel=\"0\""));
    }

    #[test]
    fn native_actuarial_mathml_keeps_inherited_style() {
        let config = Config::default();
        let parsed = crate::reader::mathml::MathmlReader::parse(
            r#"<math><msub><mi>x</mi><menclose notation="actuarial"><mi>y</mi></menclose></msub></math>"#,
            &config,
        )
        .unwrap()
        .expr;
        let MathNode::Subscript { sub, .. } = &parsed.nodes[0] else {
            panic!("expected subscript: {:?}", parsed.nodes);
        };
        assert!(matches!(
            &**sub,
            MathNode::Actuarial {
                text_mode: false,
                ..
            }
        ));
    }

    #[test]
    fn latex_hbox_actuarial_style_hints_survive_mathml_round_trip() {
        let mathml =
            crate::convert(r"\angl{$x_i$}", crate::Format::LaTeX, crate::Format::MathML).unwrap();
        assert!(mathml.contains("displaystyle=\"false\""));
        assert!(mathml.contains("scriptlevel=\"0\""));
        let latex = crate::convert(&mathml, crate::Format::MathML, crate::Format::LaTeX).unwrap();
        assert!(latex.starts_with(r"\angl{"), "{latex:?}");
    }

    #[test]
    fn subscript() {
        let output = write(MathNode::Subscript {
            base: Box::new(MathNode::Identifier("x".into())),
            sub: Box::new(MathNode::Number("2".into())),
        });
        assert!(output.contains("<msub>"));
    }

    #[test]
    fn sqrt() {
        let output = write(MathNode::Sqrt(Box::new(MathNode::Number("2".into()))));
        assert!(output.contains("<msqrt>"));
    }

    #[test]
    fn display_block() {
        let expr = MathExpr::block(vec![MathNode::Number("1".into())]);
        let config = Config::default();
        let output = MathmlWriter::write(&expr, &config).unwrap();
        assert!(output.contains("display=\"block\""));
    }

    #[test]
    fn phantom() {
        let output = write(MathNode::Phantom(
            Box::new(MathNode::Identifier("x".into())),
            PhantomKind::Full,
        ));
        assert!(output.contains("<mphantom>"));
    }

    #[test]
    fn boxed() {
        let output = write(MathNode::Boxed {
            content: Box::new(MathNode::Number("1".into())),
            bg_color: None,
            border_color: None,
            shape: crate::ast::BoxShape::Auto,
        });
        assert!(output.contains("<menclose"));
        assert!(output.contains("notation=\"box\""));
    }

    #[test]
    fn below_accent_uses_accentunder_attribute() {
        let node = MathNode::Accent {
            base: Box::new(MathNode::Identifier("x".into())),
            accent: '_',
            position: AccentPosition::Below,
            wide: false,
        };
        let output = write(node.clone());
        assert!(output.contains("<munder accentunder=\"true\">"));
        assert!(!output.contains("<munder accent=\"true\">"));

        let expr = MathExpr::inline(vec![node]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let config = Config::default();
        let output = MathmlWriter::write_compact(&compact, &config).unwrap();
        assert!(output.contains("<munder accentunder=\"true\">"));
        assert!(!output.contains("<munder accent=\"true\">"));
    }

    #[test]
    #[cfg(feature = "render")]
    fn builtin_accent_identity_survives_mathml_roundtrip_on_both_paths() {
        use crate::reader::Reader;
        use crate::reader::latex::LatexReader;
        use crate::render::{RenderOptions, render_to_svg_text_compact};

        let config = Config::default();
        for source in [
            r"\underline{x}",
            r"\overline{lim}",
            r"\underbracket{end}",
            r"\overbracket{rate}",
            r"\overbrace{rate}",
            r"\underbrace{rate}",
            r"\underleftarrow{lim}",
            r"\overlinesegment{ab}",
            r"\underlinesegment{ab}",
            r"\widehat{AB}",
            r"\widetilde{AB}",
            r"\hat{x}",
            r"\bar{x}",
        ] {
            let heap = LatexReader::parse(source, &config).unwrap().expr;
            let compact = LatexReader::parse_compact(source, &config).unwrap().expr;
            let heap_xml = MathmlWriter::write(&heap, &config).unwrap();
            let compact_xml = MathmlWriter::write_compact(&compact, &config).unwrap();
            assert_eq!(
                heap_xml, compact_xml,
                "heap/compact MathML mismatch: {source}"
            );
            let imported = crate::from_mathml(&heap_xml).unwrap();
            assert_eq!(
                heap_xml,
                imported.to_mathml().unwrap(),
                "MathML instability: {source}"
            );
            assert_eq!(
                svg_dimensions(
                    &render_to_svg_text_compact(&compact, &RenderOptions::default()).unwrap()
                ),
                svg_dimensions(&imported.to_svg().unwrap()),
                "compact geometry changed on reimport: {source}"
            );
        }
    }

    #[cfg(feature = "render")]
    fn svg_dimensions(svg: &str) -> (&str, &str, &str) {
        let root = svg.split('>').next().expect("SVG root");
        let attr = |name: &str| {
            root.split_once(&format!(" {name}=\""))
                .and_then(|(_, rest)| rest.split_once('"').map(|(value, _)| value))
                .unwrap_or("")
        };
        (attr("width"), attr("height"), attr("viewBox"))
    }

    fn assert_rule_outputs_match(
        width: Rational,
        height: Rational,
        lift: Rational,
        expected: &str,
    ) {
        let node = MathNode::Rule {
            width,
            height,
            lift,
        };
        let expr = MathExpr::inline(vec![node]);
        let config = Config::default();
        let output = MathmlWriter::write(&expr, &config).unwrap();
        assert!(output.contains(expected), "non-compact output: {output}");

        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let output = MathmlWriter::write_compact(&compact, &config).unwrap();
        assert!(output.contains(expected), "compact output: {output}");
    }

    #[test]
    fn rule_positive_lift_writes_height_and_depth_on_both_paths() {
        assert_rule_outputs_match(
            Rational::new(2, 1),
            Rational::new(3, 1),
            Rational::new(1, 1),
            r#"<mpadded height="4em" depth="0em" voffset="1em"><mspace width="2em" height="3em" depth="0em" mathbackground="currentcolor"/></mpadded>"#,
        );
    }

    #[test]
    fn rule_negative_lift_writes_height_and_depth_on_both_paths() {
        assert_rule_outputs_match(
            Rational::new(2, 1),
            Rational::new(3, 1),
            Rational::new(-1, 1),
            r#"<mspace width="2em" height="2em" depth="1em" mathbackground="currentcolor"/>"#,
        );
    }

    #[test]
    fn compact_accent_escapes_xml_special_operator_chars() {
        let expr = MathExpr::inline(vec![MathNode::Accent {
            base: Box::new(MathNode::Identifier("x".into())),
            accent: '<',
            position: AccentPosition::Below,
            wide: false,
        }]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let config = Config::default();
        let output = MathmlWriter::write_compact(&compact, &config).unwrap();
        assert!(
            output.contains(r#"<mo stretchy="false">&lt;</mo>"#),
            "compact output: {output}"
        );
        assert!(!output.contains("<mo><</mo>"), "compact output: {output}");
    }

    #[test]
    fn a_bracket_of_relation_class_is_not_spaced_as_a_relation() {
        // The bracket reads back as a bracket, which takes no relation space
        // from its neighbours.
        let expr = MathExpr::inline(vec![
            MathNode::Identifier("a".into()),
            MathNode::Symbol(SymbolKind::Relation, "]".into()),
            MathNode::Symbol(SymbolKind::Relation, "=".into()),
            MathNode::Identifier("b".into()),
        ]);
        let output = MathmlWriter::write(&expr, &Config::default()).unwrap();
        assert!(!output.contains("space=\"0em\""), "{output}");
        let again = crate::from_mathml(&output).unwrap().to_mathml().unwrap();
        assert_eq!(again, output);
    }

    #[test]
    fn compact_nary_escapes_xml_special_operator_chars() {
        let expr = MathExpr::inline(vec![MathNode::Nary {
            op: '<',
            sub: Some(Box::new(MathNode::Number("0".into()))),
            sup: None,
            body: Box::new(MathNode::Identifier("x".into())),
            limits: LimitStyle::SubSup,
        }]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let config = Config::default();
        let output = MathmlWriter::write_compact(&compact, &config).unwrap();
        assert!(
            output.contains("<mo largeop=\"true\" movablelimits=\"false\">&lt;</mo>"),
            "compact output: {output}"
        );
        assert!(!output.contains("><<"), "compact output: {output}");
    }

    #[test]
    fn bounded_nary_replacement_is_counted_and_reported() {
        let expr = MathExpr::inline(vec![MathNode::Nary {
            op: '\u{13}',
            sub: None,
            sup: None,
            body: Box::new(MathNode::Identifier("x".into())),
            limits: LimitStyle::Default,
        }]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let config = Config::default();
        let (unlimited, diagnostics) =
            MathmlWriter::write_compact_with_diagnostics(&compact, &config).unwrap();
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| { diagnostic.message == xml_chars::REPLACED })
        );
        let exact = MathmlWriter::write_compact_with_diagnostics_and_limits(
            &compact,
            &config,
            &OutputLimits::with_max_bytes(unlimited.len()),
        )
        .unwrap();
        assert_eq!(exact.0, unlimited);
        assert!(matches!(
            MathmlWriter::write_compact_with_diagnostics_and_limits(
                &compact,
                &config,
                &OutputLimits::with_max_bytes(unlimited.len() - 1),
            ),
            Err(crate::Error::OutputLimit { .. })
        ));
    }

    #[test]
    fn bounded_text_replacement_is_counted_and_reported() {
        let expr = MathExpr::inline(vec![MathNode::Text(TextStyle::Normal, "a\u{13}b".into())]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let config = Config::default();
        let (unlimited, diagnostics) =
            MathmlWriter::write_compact_with_diagnostics(&compact, &config).unwrap();
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| { diagnostic.message == xml_chars::REPLACED })
        );
        let exact = MathmlWriter::write_compact_with_diagnostics_and_limits(
            &compact,
            &config,
            &OutputLimits::with_max_bytes(unlimited.len()),
        )
        .unwrap();
        assert_eq!(exact.0, unlimited);
        assert!(matches!(
            MathmlWriter::write_compact_with_diagnostics_and_limits(
                &compact,
                &config,
                &OutputLimits::with_max_bytes(unlimited.len() - 1),
            ),
            Err(crate::Error::OutputLimit { .. })
        ));
    }

    #[test]
    fn mathchoice_uses_its_local_style_in_both_writers() {
        fn xml(latex: &str, display: DisplayStyle) -> String {
            let config = Config::default().with_display(display);
            let parsed = crate::from_latex_with(latex, &config).unwrap();
            let xml = parsed.to_mathml().unwrap();
            assert_eq!(
                xml,
                MathmlWriter::write(&parsed.expr(), &config).unwrap(),
                "{latex}"
            );
            xml
        }
        let choice = r"\mathchoice{D}{T}{S}{Q}";
        for (source, mode, expected) in [
            (choice, DisplayStyle::Block, "<mi>D</mi>"),
            (choice, DisplayStyle::Inline, "<mi>T</mi>"),
            (
                r"x^{\mathchoice{D}{T}{S}{Q}}",
                DisplayStyle::Block,
                "<msup><mi>x</mi><mi>S</mi></msup>",
            ),
            (
                r"x_{y^{\mathchoice{D}{T}{S}{Q}}}",
                DisplayStyle::Inline,
                "<msup><mi>y</mi><mi>Q</mi></msup>",
            ),
            (
                r"\frac{\mathchoice{D}{T}{S}{Q}}{y}",
                DisplayStyle::Block,
                "<mfrac><mi>T</mi><mi>y</mi>",
            ),
            (
                r"\sqrt[\mathchoice{D}{T}{S}{Q}]{z}",
                DisplayStyle::Block,
                "<mroot><mi>z</mi><mi>Q</mi></mroot>",
            ),
            (
                r"{\scriptstyle\mathchoice{D}{T}{S}{Q}}\mathchoice{D}{T}{S}{Q}",
                DisplayStyle::Block,
                r#"<mstyle displaystyle="false" scriptlevel="1"><mi>S</mi></mstyle><mi>D</mi>"#,
            ),
        ] {
            let written = xml(source, mode);
            assert!(written.contains(expected), "{source}: {written}");
        }
        let inline = xml(
            r"\mathchoice{D}{T}{S}{Q}\displaystyle\mathchoice{D}{T}{S}{Q}",
            DisplayStyle::Inline,
        );
        assert!(inline.contains(r#"display="inline"><mi>T</mi><mstyle displaystyle="true" scriptlevel="0"><mi>D</mi></mstyle>"#), "{inline}");
    }

    #[test]
    fn a_single_styled_cell_does_not_override_the_rest_of_a_table() {
        let parsed =
            crate::from_latex(r"x^{\begin{matrix}\scriptscriptstyle a & b\end{matrix}}").unwrap();
        let xml = parsed.to_mathml().unwrap();
        assert!(
            xml.contains(r#"<mstyle displaystyle="false" scriptlevel="0"><mtable data-mathema-array-environment="matrix">"#),
            "{xml}"
        );
        assert!(
            xml.contains(r#"<mstyle displaystyle="false" scriptlevel="2"><mi>a</mi></mstyle>"#),
            "{xml}"
        );
        assert_eq!(
            xml,
            MathmlWriter::write(&parsed.expr(), &Config::default()).unwrap()
        );

        let xml = r#"<math><mtable scriptlevel="2"><mtr scriptlevel="-1"><mtd scriptlevel="+1"><mi>a</mi></mtd><mtd><mi>b</mi></mtd></mtr></mtable><mi>z</mi></math>"#;
        let canonical = crate::from_mathml(xml).unwrap().to_mathml().unwrap();
        for (level, text) in [(2, 'a'), (1, 'b')] {
            assert!(
                canonical.contains(&format!(
                    r#"<mstyle displaystyle="false" scriptlevel="{level}"><mi>{text}</mi></mstyle>"#
                )),
                "{canonical}"
            );
        }
        assert!(
            canonical.ends_with("</mtable><mi>z</mi></math>"),
            "{canonical}"
        );
    }

    #[test]
    fn tables_reset_matrix_cells_to_text_size_inside_scripts() {
        let config = Config::default();
        for source in [
            r"x^{\begin{matrix}a&b\\c&d\end{matrix}}",
            r"x^{\begin{array}{c}a\end{array}}",
        ] {
            let result = crate::from_latex(source).unwrap();
            let heap = MathmlWriter::write(&result.expr(), &config).unwrap();
            let compact = MathmlWriter::write_compact(result.compact_expr(), &config).unwrap();
            assert_eq!(heap, compact, "heap/compact mismatch for {source}");
            assert!(
                heap.contains("<mstyle displaystyle=\"false\" scriptlevel=\"0\"><mtable"),
                "nested table did not reset to text size for {source}: {heap}"
            );
        }

        let aligned = crate::from_latex(
            r"x^{\begin{aligned}\mathchoice{D}{T}{S}{Q}&=\mathchoice{D}{T}{S}{Q}\end{aligned}}",
        )
        .unwrap()
        .to_mathml()
        .unwrap();
        assert!(
            aligned.contains("<mtable data-mathema-jot=\"true\" displaystyle=\"true\">")
                && aligned.contains("<mi>D</mi>")
                && !aligned.contains("scriptlevel=\"0\""),
            "aligned table did not retain inherited script size: {aligned}"
        );
        let aligned_fraction =
            crate::from_latex(r"x^{\begin{aligned}\frac{a}{b}\end{aligned}}").unwrap();
        let aligned_fraction_xml = aligned_fraction.to_mathml().unwrap();
        let aligned_fraction_again = crate::from_mathml(&aligned_fraction_xml)
            .unwrap()
            .to_mathml()
            .unwrap();
        assert_eq!(aligned_fraction_xml, aligned_fraction_again);

        let top = crate::from_latex(r"\begin{matrix}a&b\end{matrix}")
            .unwrap()
            .to_mathml()
            .unwrap();
        assert!(
            !top.contains("scriptlevel=\"0\""),
            "top-level matrix gained an unnecessary style wrapper: {top}"
        );

        let authored = crate::from_mathml(
            r#"<math><msup><mi>x</mi><mtable><mtr><mtd><mi>a</mi></mtd></mtr></mtable></msup></math>"#,
        )
        .unwrap()
        .to_mathml()
        .unwrap();
        assert!(
            authored.contains("<msup><mi>x</mi><mtable>")
                && !authored.contains("scriptlevel=\"0\""),
            "an unstyled MathML table inherits its surrounding script level: {authored}"
        );

        let explicit = crate::from_mathml(
            r#"<math><msup><mi>x</mi><mstyle scriptlevel="0"><mtable><mtr><mtd><mi>a</mi></mtd></mtr></mtable></mstyle></msup></math>"#,
        )
        .unwrap()
        .to_mathml()
        .unwrap();
        assert!(
            explicit.contains("<mstyle displaystyle=\"false\" scriptlevel=\"0\"><mtable>"),
            "explicit table scriptlevel was not preserved: {explicit}"
        );
    }

    #[test]
    fn forced_fraction_styles_match_explicit_switches_in_scripts() {
        for (command, declaration, child) in
            [("dfrac", "displaystyle", "T"), ("tfrac", "textstyle", "S")]
        {
            let choice = r"\mathchoice{D}{T}{S}{Q}";
            let fraction = format!(r"x_{{\{command}{{{choice}}}{{{choice}}}}}");
            let declared = format!(r"x_{{\{declaration}\frac{{{choice}}}{{{choice}}}}}");
            let expected = crate::from_latex(&fraction).unwrap().to_mathml().unwrap();
            let actual = crate::from_latex(&declared).unwrap().to_mathml().unwrap();
            assert_eq!(expected, actual);
            assert!(actual.contains(&format!("<mfrac><mi>{child}</mi><mi>{child}</mi></mfrac>")));
            assert_eq!(
                crate::from_mathml(&actual).unwrap().to_mathml().unwrap(),
                actual
            );
        }
    }

    #[test]
    fn named_operators_employ_the_requested_mathml_limit_style() {
        for (style, start) in [
            (
                LimitStyle::Default,
                r#"<munder><mo movablelimits="true" lspace="0.1667em" rspace="0.1667em">lim</mo>"#,
            ),
            (
                LimitStyle::AboveBelow,
                r#"<munder><mo movablelimits="false" lspace="0.1667em" rspace="0.1667em">lim</mo>"#,
            ),
            (
                LimitStyle::SubSup,
                r#"<msub><mo lspace="0.1667em" rspace="0.1667em">lim</mo>"#,
            ),
        ] {
            let expr = MathExpr::block(vec![MathNode::Subscript {
                base: Box::new(MathNode::Operator(OperatorAttr {
                    name: "lim".into(),
                    limit_style: style,
                })),
                sub: Box::new(MathNode::Identifier("i".into())),
            }]);
            let compact = CompactExpr::from_math_expr(&expr).unwrap();
            let xml = MathmlWriter::write(&expr, &Config::default()).unwrap();
            assert!(xml.contains(start), "{xml}");
            assert_eq!(
                MathmlWriter::write_compact(&compact, &Config::default()).unwrap(),
                xml
            );
            assert_eq!(crate::from_mathml(&xml).unwrap().to_mathml().unwrap(), xml);
        }
    }

    #[test]
    fn compound_operator_limits_follow_their_local_math_style() {
        let operator = || MathNode::Underscript {
            base: Box::new(MathNode::MathAtom {
                atom_type: MathAtomType::Op,
                content: Box::new(MathNode::Row(vec![
                    MathNode::Identifier("a".into()),
                    MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
                    MathNode::Identifier("b".into()),
                ])),
            }),
            under: Box::new(MathNode::Identifier("i".into())),
            movable_limits: true,
        };
        let nested = MathNode::Superscript {
            base: Box::new(MathNode::Identifier("z".into())),
            sup: Box::new(operator()),
        };
        for (expr, tag) in [
            (MathExpr::block(vec![operator()]), "munder"),
            (MathExpr::inline(vec![operator()]), "msub"),
            (MathExpr::block(vec![nested]), "msub"),
        ] {
            let config = Config::default();
            let xml = MathmlWriter::write(&expr, &config).unwrap();
            let fragment = format!(
                r#"<{tag}><mrow data-mjx-texclass="OP" data-mathema-limits="movable"><mi>a</mi><mo>+</mo><mi>b</mi></mrow><mi>i</mi></{tag}>"#
            );
            assert!(xml.contains(&fragment), "{xml}");
            let packed = CompactExpr::from_math_expr(&expr).unwrap();
            assert_eq!(MathmlWriter::write_compact(&packed, &config).unwrap(), xml);
            assert_eq!(crate::from_mathml(&xml).unwrap().to_mathml().unwrap(), xml);
        }
    }

    #[test]
    fn mathml_retains_open_and_close_spacing_classes_around_a_fence() {
        use crate::reader::{Reader, latex::LatexReader};

        let source = r"x+\mathopen{}\mathclose{\left(a+b\right)}_i y";
        let cfg = Config::default();
        let heap = LatexReader::parse(source, &cfg).unwrap().expr;
        let compact = LatexReader::parse_compact(source, &cfg).unwrap().expr;
        let xml = MathmlWriter::write_compact(&compact, &cfg).unwrap();
        assert_eq!(MathmlWriter::write(&heap, &cfg).unwrap(), xml);
        assert!(xml.contains(r#"<mrow data-mjx-texclass="OPEN"></mrow>"#));
        assert!(xml.contains(r#"<mrow data-mjx-texclass="CLOSE">"#));
        let short = xml.replace(
            r#"<mrow data-mjx-texclass="OPEN"></mrow>"#,
            r#"<mrow data-mjx-texclass="OPEN"/>"#,
        );
        for input in [&xml, &short] {
            let again = crate::from_mathml(input).unwrap();
            assert_eq!(again.to_mathml().unwrap(), xml);
            assert_eq!(
                again.to_latex().unwrap(),
                crate::from_latex(source).unwrap().to_latex().unwrap()
            );
            #[cfg(feature = "render")]
            assert_eq!(
                crate::test_svg::drawing(again.to_svg().unwrap()),
                crate::test_svg::drawing(crate::from_latex(source).unwrap().to_svg().unwrap())
            );
        }
    }

    #[test]
    fn constructed_smallmatrix_selects_scriptstyle_without_an_explicit_switch() {
        let leaf = |name: &str| Box::new(MathNode::Identifier(name.into()));
        let cell = MathNode::MathChoice {
            display: leaf("D"),
            text: leaf("T"),
            script: leaf("S"),
            script_script: leaf("Q"),
        };
        let expr = MathExpr::inline(vec![MathNode::Matrix {
            kind: MatrixKind::SmallMatrix,
            alignment: ColumnAlign::Right,
            rows: vec![vec![vec![cell]]],
        }]);
        let cfg = Config::default();
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let xml = MathmlWriter::write(&expr, &cfg).unwrap();
        assert!(
            xml.contains(r#"<mstyle displaystyle="false" scriptlevel="1"><mi>S</mi></mstyle>"#),
            "{xml}"
        );
        assert_eq!(MathmlWriter::write_compact(&compact, &cfg).unwrap(), xml);
        assert_eq!(crate::from_mathml(&xml).unwrap().to_mathml().unwrap(), xml);
    }

    #[test]
    fn nary_operands_stay_inside_fixed_arity_mathml_arguments() {
        for (source, before, after) in [
            (
                r"\frac{\sum_i^n x}{2}",
                "<mfrac><mrow><munderover>",
                "</munderover><mi>x</mi></mrow><mn>2</mn></mfrac>",
            ),
            (
                r"y^{\prod_k^n k}",
                "<msup><mi>y</mi><mrow><munderover>",
                "</munderover><mi>k</mi></mrow></msup>",
            ),
            (
                r"\sqrt[\sum_i i]{z}",
                "<mroot><mi>z</mi><mrow><munder>",
                "</munder><mi>i</mi></mrow></mroot>",
            ),
            (
                r"\overset{2}{\sum_i x}",
                "<mrow><munder>",
                "</munder><mi>x</mi></mrow><mn>2</mn></mover>",
            ),
            (
                r"\frac{a}{\int_0^1 x}",
                "<mfrac><mi>a</mi><mrow><msubsup>",
                "</msubsup><mi>x</mi></mrow></mfrac>",
            ),
        ] {
            let parsed = crate::from_latex(source).unwrap();
            for xml in [
                parsed.to_mathml().unwrap(),
                MathmlWriter::write(&parsed.expr(), &Config::default()).unwrap(),
            ] {
                assert!(
                    xml.contains(before) && xml.contains(after),
                    "{source}: {xml}"
                );
                assert_eq!(
                    crate::from_mathml(&xml).unwrap().to_mathml().unwrap(),
                    xml,
                    "{source}"
                );
            }
        }
    }

    #[test]
    fn default_nary_limits_use_movable_under_over_mathml() {
        let config = Config::default();
        let default_sum = MathExpr::block(vec![MathNode::Nary {
            op: '∑',
            sub: Some(Box::new(MathNode::Identifier("i".into()))),
            sup: Some(Box::new(MathNode::Identifier("n".into()))),
            body: Box::new(MathNode::Identifier("x".into())),
            limits: LimitStyle::Default,
        }]);
        let compact = CompactExpr::from_math_expr(&default_sum).unwrap();
        for output in [
            MathmlWriter::write(&default_sum, &config).unwrap(),
            MathmlWriter::write_compact(&compact, &config).unwrap(),
        ] {
            assert!(
                output.contains("<munderover><mo movablelimits=\"true\">∑</mo>"),
                "default sum limits were not encoded as movable under/over: {output}"
            );
            assert!(
                !output.contains("<msubsup>"),
                "default sum used fixed scripts: {output}"
            );
            assert_eq!(
                crate::convert(&output, crate::Format::MathML, crate::Format::MathML).unwrap(),
                output,
                "movable default limits lost on MathML import"
            );
        }

        let default_integral = MathExpr::block(vec![MathNode::Nary {
            op: '∫',
            sub: Some(Box::new(MathNode::Number("0".into()))),
            sup: Some(Box::new(MathNode::Number("1".into()))),
            body: Box::new(MathNode::Identifier("x".into())),
            limits: LimitStyle::Default,
        }]);
        let output = MathmlWriter::write(&default_integral, &config).unwrap();
        assert!(output.contains("<msubsup><mo movablelimits=\"false\">∫</mo>"));

        let forced = MathExpr::inline(vec![MathNode::Nary {
            op: '∑',
            sub: Some(Box::new(MathNode::Identifier("i".into()))),
            sup: Some(Box::new(MathNode::Identifier("n".into()))),
            body: Box::new(MathNode::Identifier("x".into())),
            limits: LimitStyle::SubSup,
        }]);
        let forced_output = MathmlWriter::write(&forced, &config).unwrap();
        assert!(forced_output.contains("<msubsup><mo movablelimits=\"false\">∑</mo>"));

        let above_below = MathExpr::block(vec![MathNode::Nary {
            op: '∑',
            sub: Some(Box::new(MathNode::Identifier("i".into()))),
            sup: Some(Box::new(MathNode::Identifier("n".into()))),
            body: Box::new(MathNode::Identifier("x".into())),
            limits: LimitStyle::AboveBelow,
        }]);
        let above_below_output = MathmlWriter::write(&above_below, &config).unwrap();
        assert!(above_below_output.contains("<munderover><mo movablelimits=\"false\">∑</mo>"));
        assert_eq!(
            crate::convert(
                &above_below_output,
                crate::Format::MathML,
                crate::Format::MathML
            )
            .unwrap(),
            above_below_output,
            "forced limits lost on MathML import"
        );
    }

    #[test]
    fn compact_writers_filter_invalid_paint_in_colors_and_boxes() {
        let expr = MathExpr::inline(vec![MathNode::Boxed {
            content: Box::new(MathNode::Color {
                color: "var(--ink, red) }extra{".into(),
                content: Box::new(MathNode::Identifier("x".into())),
            }),
            bg_color: Some("attr(fill)".into()),
            border_color: Some("var(--line, blue)".into()),
            shape: crate::ast::BoxShape::Auto,
        }]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let config = Config::default();
        for output in [
            MathmlWriter::write_compact(&compact, &config).unwrap(),
            MathmlWriter::write(&expr, &config).unwrap(),
        ] {
            assert!(
                output.contains("border-color: var(--line, blue)"),
                "{output}"
            );
            assert!(
                !output.contains("mathcolor") && !output.contains("attr(fill)"),
                "{output}"
            );
        }
    }

    #[test]
    fn big_delimiters_are_written_as_mathjax_sized_operators() {
        let mathml = crate::convert(
            r"a\bigl( b\bigr) \Bigm| \bigg\| \Biggl.",
            crate::Format::LaTeX,
            crate::Format::MathML,
        )
        .unwrap();
        for expected in [
            r#"<mrow data-mjx-texclass="OPEN"><mo minsize="1.2em" maxsize="1.2em" fence="true" stretchy="true" symmetric="true">(</mo></mrow>"#,
            r#"<mrow data-mjx-texclass="CLOSE"><mo minsize="1.2em" maxsize="1.2em" fence="true" stretchy="true" symmetric="true">)</mo></mrow>"#,
            r#"<mrow data-mjx-texclass="REL"><mo minsize="1.623em" maxsize="1.623em" fence="true" stretchy="true" symmetric="true">|</mo></mrow>"#,
            r#"<mrow data-mjx-texclass="ORD"><mo minsize="2.047em" maxsize="2.047em" fence="true" stretchy="true" symmetric="true">‖</mo></mrow>"#,
            r#"<mrow data-mjx-texclass="OPEN"><mo minsize="2.470em" maxsize="2.470em" fence="true" stretchy="true" symmetric="true"></mo></mrow>"#,
        ] {
            assert!(mathml.contains(expected), "missing {expected} in {mathml}");
        }
        // The heap writer agrees with the compact writer.
        let parsed = crate::from_latex(r"a\bigl( b\bigr) \Bigm| \bigg\| \Biggl.").unwrap();
        let heap = MathmlWriter::write(&parsed.expr(), &Config::default()).unwrap();
        assert_eq!(heap, mathml);
        // Sized delimiters and their classes round-trip without a loss diagnostic.
        let (_, diagnostics) = parsed.to_mathml_with_diagnostics().unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }
}

#[cfg(test)]
mod function_intent_tests {
    use super::*;

    fn intent() -> Config {
        Config::default().with_function_intent(true)
    }

    /// MathML of `latex` with the option, through both writers, which must
    /// agree.
    fn marked(latex: &str) -> String {
        let parsed = crate::from_latex(latex).unwrap();
        let compact = parsed.to_mathml_with(&intent()).unwrap();
        let heap = MathmlWriter::write(&parsed.expr(), &intent()).unwrap();
        assert_eq!(compact, heap, "{latex}");
        compact
    }

    fn plain(latex: &str) -> String {
        crate::from_latex(latex).unwrap().to_mathml().unwrap()
    }

    #[test]
    fn one_element() {
        assert!(is_one_element(b"<mi>x</mi>"));
        assert!(is_one_element(b"<mspace width=\"1em\"/>"));
        assert!(is_one_element(
            br#"<msup a="x>y"><mi>x</mi><mn>2</mn></msup>"#
        ));
        assert!(!is_one_element(b"<mi>x</mi><mi>y</mi>"));
        assert!(!is_one_element(b"<mi>x</mi> "));
        assert!(!is_one_element(b"x"));
        assert!(!is_one_element(b"<mi>x"));
        assert!(!is_one_element(b""));
    }

    #[test]
    fn known_names() {
        for name in [
            "sin",
            "Sin",
            "log",
            "lim",
            "lim\u{2009}sup",
            "inj lim",
            "tr",
            "Tr",
            "mod",
            "\u{2111}",
            " \u{211C} ",
        ] {
            assert!(is_known_function_name(name), "{name}");
        }
        for name in [
            "foo",
            "Var",
            "argmax",
            "sinx",
            "s",
            "\u{2111}m",
            "abcdefghijklmnopqrstuvwxyz",
        ] {
            assert!(!is_known_function_name(name), "{name}");
        }
    }

    #[test]
    fn off_by_default() {
        assert!(!Config::default().function_intent);
        assert!(!plain(r"\operatorname{foo} x").contains("intent"));
    }

    #[test]
    fn marks_a_named_function_and_its_argument() {
        assert_eq!(
            marked(r"\operatorname{foo} x"),
            concat!(
                r#"<math xmlns="http://www.w3.org/1998/Math/MathML" display="block">"#,
                r#"<mrow intent="$f:function($x)">"#,
                r#"<mi arg="f" style="margin-inline-end:0.1667em" data-mathema-operator="name">foo</mi>"#,
                r#"<mi arg="x">x</mi></mrow></math>"#
            )
        );
    }

    #[test]
    fn marks_scripted_heads_and_plain_arguments() {
        for latex in [
            r"\operatorname{foo}^2 x",
            r"\operatorname*{argmax}_x f",
            r"\operatorname{foo} x_1 + y",
            r"\operatorname{foo} \frac{a}{b} = 0",
            r"\operatorname{foo} \sqrt{x}, y",
            r"\operatorname{foo} \hat{x}",
            r"\operatorname{foo} \alpha \cos y",
            r"\operatorname{foo}\left(x+1\right) + y",
            r"\left(\operatorname{foo} x\right)",
            r"\frac{\operatorname{foo} x}{2}",
        ] {
            assert_eq!(marked(latex).matches("intent=").count(), 1, "{latex}");
        }
    }

    #[test]
    fn leaves_what_is_not_plainly_an_application() {
        for latex in [
            // Names a reader already knows.
            r"\sin x",
            r"\log x + 1",
            r"\lim_{n} a_n",
            r"\operatorname{tr} A",
            // No argument that can be read off.
            r"\operatorname{foo} 2x",
            r"\operatorname{foo} x y",
            r"\operatorname{foo}",
            r"\operatorname{foo}\,x",
            r"\operatorname{foo}(x)",
            r"\operatorname{foo} \operatorname{bar}",
            // A product follows: what the application holds is a factor.
            r"\operatorname{foo}\left(x+1\right) y",
            r"\operatorname{foo}\left(x\right)\left(y\right)",
            // Written as a style, which reads back as no argument.
            r"\operatorname{foo}\tfrac12",
            r"\operatorname{foo}\dfrac{a}{b}",
            // Perhaps infix.
            r"a \operatorname{xor} b",
            r"(a) \operatorname{xor} b",
            r"a \bmod b",
            r"\pmod{n}",
            // Not a named function.
            r"\mathop{f} x",
            r"f x",
        ] {
            assert_eq!(marked(latex), plain(latex), "{latex}");
        }
    }

    #[test]
    fn never_beside_an_explicit_function_application() {
        let mathml =
            r#"<math><mi data-mathema-operator="name">foo</mi><mo>&#x2061;</mo><mi>x</mi></math>"#;
        let parsed = crate::from_mathml(mathml).unwrap();
        let written = parsed.to_mathml_with(&intent()).unwrap();
        assert!(!written.contains("intent"), "{written}");
        assert_eq!(written.matches('\u{2061}').count(), 1);
    }

    #[test]
    fn both_writers_agree_on_sizes_in_a_style() {
        for latex in [
            r"{\textstyle \operatorname{f}\left({\large x}\right)}",
            r"{\textstyle \operatorname{f}\left({\large x}\right) + 1}",
            r"\textstyle \operatorname{f}\left({\large x}\right)",
            r"{\scriptstyle \operatorname{f}\left(x {\small y}\right)}",
        ] {
            assert_eq!(
                marked(latex).matches(FUNCTION_INTENT_OPEN).count(),
                1,
                "{latex}"
            );
        }
    }

    #[test]
    fn styles_and_sizes_bound_the_argument() {
        // The row goes on in a size or a style the argument is not in.
        for latex in [
            r"\operatorname{foo} x \large y",
            r"\operatorname{foo} x \textstyle y",
        ] {
            assert_eq!(marked(latex), plain(latex), "{latex}");
        }
        assert_eq!(
            marked(r"\large\operatorname{foo} x")
                .matches("intent=")
                .count(),
            1
        );
    }

    #[test]
    fn standard_profile_ignores_the_intent() {
        let parsed = crate::from_latex(r"\operatorname{foo} x").unwrap();
        let options = MathmlOptions::default().with_profile(MathmlProfile::Standard);
        let (written, diagnostics) = MathmlWriter::write_with_options(
            &crate::ast::compact::CompactExpr::from_math_expr(&parsed.expr()).unwrap(),
            &intent(),
            &options,
        )
        .unwrap();
        assert!(!written.contains("intent="), "{written}");
        assert!(!written.contains("arg="), "{written}");
        assert!(!written.contains("data-"), "{written}");
        assert!(
            diagnostics.iter().any(|diagnostic| {
                diagnostic.kind == DiagnosticKind::Info
                    && diagnostic.message == STANDARD_IGNORES_INTENT
            }),
            "{diagnostics:?}"
        );
    }

    #[test]
    fn applications_too_deep_to_read_back_are_left_out() {
        // Debug builds recurse deeper than the test threads' stacks allow.
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(too_deep)
            .unwrap()
            .join()
            .unwrap();
    }

    fn too_deep() {
        let limit = crate::reader::mathml::MAX_PARSE_DEPTH as usize;
        let nested = |depth: usize| {
            format!(
                "{}x{}",
                r"\operatorname{foo}\left(".repeat(depth),
                r"\right)".repeat(depth)
            )
        };
        // `<math>`, then two elements for each level: all fit up to 63.
        assert_eq!(
            marked(&nested(63)).matches(FUNCTION_INTENT_OPEN).count(),
            63
        );
        for depth in [64, 65, 80] {
            let written = marked(&nested(depth));
            let kept = written.matches(FUNCTION_INTENT_OPEN).count();
            assert!(kept > 0 && kept < depth, "{depth}: {kept}");
            // The outer ones go, with the names of their children.
            assert_eq!(written.matches(FUNCTION_ARG).count(), kept);
            assert_eq!(written.matches(ARGUMENT_ARG).count(), kept);
            // No deeper than the reader reads, and read back as without them.
            assert!(
                application_heights(written.as_bytes(), limit).is_none(),
                "{depth}"
            );
            let read = |mathml: &str| crate::from_mathml(mathml).unwrap().expr();
            assert_eq!(read(&written), read(&plain(&nested(depth))), "{depth}");
        }
    }

    #[test]
    fn fitting_keeps_what_is_not_an_application() {
        let deep = format!(
            "<math>{}<mi>x</mi>{}</math>",
            "<mrow>".repeat(200),
            "</mrow>".repeat(200)
        );
        assert_eq!(fit_applications(deep.clone()), deep);
        let quoted = format!(
            r#"<math><mi a="x>y">x</mi>{}{}<mi arg="f">f</mi><mi arg="x">x</mi></mrow>{}</math>"#,
            "<mrow>".repeat(130),
            FUNCTION_INTENT_OPEN,
            "</mrow>".repeat(130)
        );
        assert_eq!(
            fit_applications(quoted),
            format!(
                r#"<math><mi a="x>y">x</mi>{}<mi>f</mi><mi>x</mi>{}</math>"#,
                "<mrow>".repeat(130),
                "</mrow>".repeat(130)
            )
        );
    }
}
