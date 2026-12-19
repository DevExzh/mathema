//! Top-level conversion entry points: the one-shot [`convert`] function and the
//! parse-once [`from_latex`]/[`from_mathml`]/… builders returning [`ConvertResult`].

use crate::ast::MathExpr;
use crate::ast::compact::CompactExpr;
#[cfg(feature = "render")]
use crate::ast::normalize::normalize_compact_expr_leading_scripts;
use crate::ast::normalize::{
    normalize_compact_expr_for_markup, normalize_compact_expr_keeping_identifiers,
    normalize_compact_expr_opening_arguments,
};
use crate::error::{
    CompactParseResult, Config, Diagnostic, DiagnosticCode, DiagnosticRecord, Format, LocatedError,
    RequestControl, Result,
};
use crate::reader::Reader;
use crate::reader::latex::LatexReader;
use crate::reader::mathml::MathmlReader;
use crate::reader::mtef::{MtefInfo, MtefReader};
use crate::reader::omml::OmmlReader;
use crate::reader::unicode_math::UnicodeMathReader;
use crate::writer::Writer;
use crate::writer::latex::LatexWriter;
use crate::writer::limits::OutputLimits;
use crate::writer::mathml::MathmlWriter;
use crate::writer::mtef::{MtefWriteOptions, MtefWriter};
use crate::writer::omml::OmmlWriter;
use crate::writer::unicode_math::UnicodeMathWriter;
use std::fmt;
use std::sync::{Arc, OnceLock};

#[cfg(feature = "render")]
use crate::render::{SvgMode, SvgOptions, SvgSource};

#[cfg(feature = "render")]
fn svg_input_options(options: &SvgOptions, from: Format, input: &str) -> SvgOptions {
    let mut options = options.clone();
    if from == Format::LaTeX {
        options.source = Some(SvgSource::latex(input));
    }
    options
}

/// One-liner conversion between any two supported formats.
///
/// ```
/// use mathema::{convert, Format};
/// let mathml = convert("x^2", Format::LaTeX, Format::MathML).unwrap();
/// ```
pub fn convert(input: &str, from: Format, to: Format) -> Result<String> {
    let config = Config::default();
    convert_with(input, from, to, &config)
}

/// Conversion with custom configuration.
pub fn convert_with(input: &str, from: Format, to: Format, config: &Config) -> Result<String> {
    #[cfg(feature = "render")]
    if to == Format::Svg {
        return convert_with_config_and_svg_options(
            input,
            from,
            to,
            config,
            &SvgOptions::default(),
        );
    }
    let config = &config.for_input(input.len());
    let mut compact = parse_checked(input, from, config)?;
    normalize_for(&mut compact.expr, from, to)?;
    write_compact(&compact.expr, to, config)
}

/// Write a caller-constructed heap expression to a supported output format.
///
/// This checked entry point validates the complete tree before a writer
/// traverses it. Use [`write_compact_expr`] when the compact arena is already
/// available and [`write_expr_with_diagnostics`] when target losses should be
/// reported alongside the output.
pub fn write_expr(expr: &MathExpr, to: Format, config: &Config) -> Result<String> {
    validate_heap_output(expr, config)?;
    match to {
        Format::LaTeX => LatexWriter::write(expr, config),
        Format::MathML => MathmlWriter::write(expr, config),
        Format::Omml => OmmlWriter::write(expr, config),
        Format::Mtef => MtefWriter::write(expr, config),
        Format::UnicodeMath => UnicodeMathWriter::write(expr, config),
        #[cfg(feature = "render")]
        Format::Svg => crate::render::render_to_svg_standalone_with_limits(
            expr,
            &crate::render::RenderOptions::default(),
            &config.svg_limits(),
        ),
        #[cfg(feature = "raster")]
        Format::Png | Format::Jpeg => Err(crate::error::Error::Unsupported(
            "raster formats produce binary output; use render_to_image() instead".into(),
        )),
    }
}

/// Write a caller-constructed compact expression to a supported text format.
/// The writer validates arena references and limits before following them.
pub fn write_compact_expr(expr: &CompactExpr, to: Format, config: &Config) -> Result<String> {
    match to {
        Format::LaTeX => LatexWriter::write_compact(expr, config),
        Format::MathML => MathmlWriter::write_compact(expr, config),
        Format::Omml => OmmlWriter::write_compact(expr, config),
        Format::Mtef => MtefWriter::write_compact(expr, config),
        Format::UnicodeMath => UnicodeMathWriter::write_compact(expr, config),
        #[cfg(feature = "render")]
        Format::Svg => {
            validate_compact_output(expr, config)?;
            crate::render::render_to_svg_standalone_compact_with_limits(
                expr,
                &crate::render::RenderOptions::default(),
                &config.svg_limits(),
            )
        },
        #[cfg(feature = "raster")]
        Format::Png | Format::Jpeg => Err(crate::error::Error::Unsupported(
            "raster formats produce binary output; use render_to_image() instead".into(),
        )),
    }
}

/// Write a heap expression and return target-loss diagnostics when supported.
pub fn write_expr_with_diagnostics(
    expr: &MathExpr,
    to: Format,
    config: &Config,
) -> Result<(String, Vec<Diagnostic>)> {
    validate_heap_output(expr, config)?;
    let compact = CompactExpr::from_math_expr_after_validation(expr)?;
    match to {
        Format::LaTeX => LatexWriter::write_compact_with_diagnostics(&compact, config),
        Format::MathML => MathmlWriter::write_compact_with_diagnostics(&compact, config),
        Format::Omml => OmmlWriter::write_compact_with_diagnostics(&compact, config),
        Format::Mtef => MtefWriter::write_compact_with_diagnostics(&compact, config),
        Format::UnicodeMath => UnicodeMathWriter::write_compact_with_diagnostics(&compact, config),
        #[cfg(feature = "render")]
        Format::Svg => {
            crate::render::render_to_svg_compact_with_options_and_limits_and_diagnostics(
                &compact,
                &crate::SvgOptions::default(),
                &config.svg_limits(),
            )
        },
        #[cfg(feature = "raster")]
        Format::Png | Format::Jpeg => Err(crate::error::Error::Unsupported(
            "raster formats produce binary output; use render_to_image_with_diagnostics() instead"
                .into(),
        )),
    }
}

/// Write a compact expression and return target-loss diagnostics when supported.
pub fn write_compact_expr_with_diagnostics(
    expr: &CompactExpr,
    to: Format,
    config: &Config,
) -> Result<(String, Vec<Diagnostic>)> {
    match to {
        Format::LaTeX => LatexWriter::write_compact_with_diagnostics(expr, config),
        Format::MathML => MathmlWriter::write_compact_with_diagnostics(expr, config),
        Format::Omml => OmmlWriter::write_compact_with_diagnostics(expr, config),
        Format::Mtef => MtefWriter::write_compact_with_diagnostics(expr, config),
        Format::UnicodeMath => UnicodeMathWriter::write_compact_with_diagnostics(expr, config),
        #[cfg(feature = "render")]
        Format::Svg => {
            crate::render::render_to_svg_compact_with_options_and_limits_and_diagnostics(
                {
                    validate_compact_output(expr, config)?;
                    expr
                },
                &crate::SvgOptions::default(),
                &config.svg_limits(),
            )
        },
        #[cfg(feature = "raster")]
        Format::Png | Format::Jpeg => Err(crate::error::Error::Unsupported(
            "raster formats produce binary output; use render_to_image_with_diagnostics() instead"
                .into(),
        )),
    }
}

fn validate_heap_output(expr: &MathExpr, config: &Config) -> Result<()> {
    crate::ast::validate_ast_depth_with(expr, config.effective_max_depth())
}

#[cfg(feature = "render")]
fn validate_compact_output(expr: &CompactExpr, config: &Config) -> Result<()> {
    crate::ast::validate_compact_graph(
        &expr.arena,
        expr.roots,
        config.effective_max_depth(),
        config.max_nodes,
    )
    .map(|_| ())
}
/// Convert with an explicit SVG backend and document profile.
///
/// The options are used when the output is SVG. Other output formats return
/// an unsupported-target error.
#[cfg(feature = "render")]
pub fn convert_with_svg_options(
    input: &str,
    from: Format,
    to: Format,
    options: &crate::render::SvgOptions,
) -> Result<String> {
    convert_with_config_and_svg_options(input, from, to, &Config::default(), options)
}

/// Convert with an explicit SVG backend, metadata profile, and configuration.
#[cfg(feature = "render")]
pub fn convert_with_config_and_svg_options(
    input: &str,
    from: Format,
    to: Format,
    config: &Config,
    options: &crate::render::SvgOptions,
) -> Result<String> {
    let config = &config.for_input(input.len());
    if to != Format::Svg {
        return Err(crate::error::Error::Unsupported(
            "SVG options require Format::Svg as the output".into(),
        ));
    }
    let mut compact = parse_checked(input, from, config)?;
    normalize_for(&mut compact.expr, from, to)?;
    crate::render::render_to_svg_compact_with_options_and_limits(
        &compact.expr,
        &svg_input_options(options, from, input),
        &config.svg_limits(),
    )
}

/// Convert with an explicit SVG backend and return reader and render diagnostics.
#[cfg(feature = "render")]
pub fn convert_with_svg_options_and_diagnostics(
    input: &str,
    from: Format,
    to: Format,
    options: &crate::render::SvgOptions,
) -> Result<(String, Vec<Diagnostic>)> {
    convert_with_config_and_svg_options_and_diagnostics(
        input,
        from,
        to,
        &Config::default(),
        options,
    )
}

/// Configured SVG conversion with reader and render diagnostics.
#[cfg(feature = "render")]
pub fn convert_with_config_and_svg_options_and_diagnostics(
    input: &str,
    from: Format,
    to: Format,
    config: &Config,
    options: &crate::render::SvgOptions,
) -> Result<(String, Vec<Diagnostic>)> {
    let config = &config.for_input(input.len());
    if to != Format::Svg {
        return Err(crate::error::Error::Unsupported(
            "SVG options require Format::Svg as the output".into(),
        ));
    }
    let mut compact = parse_checked(input, from, config)?;
    let mut diagnostics = std::mem::take(&mut compact.diagnostics);
    normalize_for(&mut compact.expr, from, to)?;
    let (output, render_diagnostics) =
        crate::render::render_to_svg_compact_with_options_and_limits_and_diagnostics(
            &compact.expr,
            &svg_input_options(options, from, input),
            &config.svg_limits(),
        )?;
    diagnostics.extend(render_diagnostics);
    Ok((output, diagnostics))
}

/// Conversion with an additive source-location view of failures.
pub fn convert_with_location(
    input: &str,
    from: Format,
    to: Format,
) -> std::result::Result<String, LocatedError> {
    convert_with_config_and_location(input, from, to, &Config::default())
}

/// Configured conversion with an additive source-location view of failures.
pub fn convert_with_config_and_location(
    input: &str,
    from: Format,
    to: Format,
    config: &Config,
) -> std::result::Result<String, LocatedError> {
    let config = &config.for_input(input.len());
    let mut compact = match from {
        Format::LaTeX => LatexReader::parse_compact(input, config)
            .map_err(|error| LocatedError::new(error, Some(from))),
        Format::MathML => MathmlReader::parse_compact_located(input, config),
        Format::Omml => OmmlReader::parse_compact_located(input, config),
        Format::Mtef => {
            MtefReader::parse_hex_with_info_located(input, config).map(|(result, _)| result)
        },
        Format::UnicodeMath => UnicodeMathReader::parse_compact_located(input, config),
        #[cfg(feature = "render")]
        Format::Svg => Err(LocatedError::new(
            crate::error::Error::Unsupported("SVG is an output-only format".into()),
            Some(from),
        )),
        #[cfg(feature = "raster")]
        Format::Png | Format::Jpeg => Err(LocatedError::new(
            crate::error::Error::Unsupported("raster formats are output-only".into()),
            Some(from),
        )),
    }
    .map_err(|error| error.in_format(from))?;
    check_depth(&mut compact, config).map_err(|error| LocatedError::new(error, Some(from)))?;
    normalize_for(&mut compact.expr, from, to)
        .map_err(|error| LocatedError::with_span(error, None, None))?;
    #[cfg(feature = "render")]
    if to == Format::Svg {
        return crate::render::render_to_svg_compact_with_options_and_limits(
            &compact.expr,
            &svg_input_options(&SvgOptions::default(), from, input),
            &config.svg_limits(),
        )
        .map_err(|e| LocatedError::with_span(e, None, None));
    }
    write_compact(&compact.expr, to, config)
        .map_err(|error| LocatedError::with_span(error, None, None))
}

/// Conversion with a caller-controlled cooperative work budget or cancellation
/// signal. The control is scoped to this request and is safe to share with a
/// worker that calls [`RequestControl::cancel`].
pub fn convert_with_control(
    input: &str,
    from: Format,
    to: Format,
    config: &Config,
    control: &RequestControl,
) -> Result<String> {
    convert_with_control_and_limits(
        input,
        from,
        to,
        config,
        control,
        &config.for_input(input.len()).output_limits(),
    )
}

/// One-shot conversion with cooperative request control and bounded text
/// output. The ceiling counts UTF-8 bytes, including the hex representation
/// of MTEF. Raster images have a separate binary output API.
pub fn convert_with_control_and_limits(
    input: &str,
    from: Format,
    to: Format,
    config: &Config,
    control: &RequestControl,
    limits: &OutputLimits,
) -> Result<String> {
    convert_bounded(input, from, to, config, control, limits, false).map(|(output, _)| output)
}

/// Controlled one-shot conversion with bounded output and writer diagnostics.
/// Parsing, normalization, and emission run under one request control, so a
/// caller can cancel the complete operation without a second writer call.
pub fn convert_with_config_and_control_and_limits(
    input: &str,
    from: Format,
    to: Format,
    config: &Config,
    control: &RequestControl,
    limits: &OutputLimits,
) -> Result<(String, Vec<Diagnostic>)> {
    convert_bounded(input, from, to, config, control, limits, true)
}

fn convert_bounded(
    input: &str,
    from: Format,
    to: Format,
    config: &Config,
    control: &RequestControl,
    limits: &OutputLimits,
    report: bool,
) -> Result<(String, Vec<Diagnostic>)> {
    let limits = limits.clone().with_request_control(control);
    control.scope(|| {
        limits.check_cancelled()?;
        let mut parsed = parse_checked(input, from, config)?;
        let before = if report {
            match target_losses(&parsed.expr, to, config, &limits)? {
                TargetLosses::Lowered => {
                    let (output, writer) = LatexWriter::write_after_normalization(
                        &mut parsed.expr,
                        config,
                        Some(&limits),
                        |expr| normalize_for(expr, from, to),
                    )?;
                    parsed.diagnostics.extend(writer);
                    return Ok((output, parsed.diagnostics));
                },
                TargetLosses::Before(losses) => Some(losses),
                TargetLosses::Written => None,
            }
        } else {
            None
        };
        normalize_for(&mut parsed.expr, from, to)?;
        let (output, writer) = write_bounded_target(
            &parsed.expr,
            to,
            config,
            control,
            &limits,
            report && before.is_none(),
            (from == Format::LaTeX).then_some(input),
        )?;
        if report {
            parsed.diagnostics.extend(before.unwrap_or(writer));
        }
        Ok((output, parsed.diagnostics))
    })
}

fn write_bounded_target(
    expr: &CompactExpr,
    to: Format,
    config: &Config,
    _control: &RequestControl,
    limits: &OutputLimits,
    report: bool,
    _latex_source: Option<&str>,
) -> Result<(String, Vec<Diagnostic>)> {
    crate::writer::validate_compact_trusted(expr, config)?;
    let plain = |output| (output, Vec::new());
    match (to, report) {
        (Format::LaTeX, true) => {
            LatexWriter::write_compact_with_diagnostics_and_limits_trusted(expr, config, limits)
        },
        (Format::LaTeX, false) => {
            LatexWriter::write_compact_with_limits_trusted(expr, config, limits).map(plain)
        },
        (Format::MathML, true) => {
            MathmlWriter::write_compact_with_diagnostics_and_limits_trusted(expr, config, limits)
        },
        (Format::MathML, false) => {
            MathmlWriter::write_compact_with_limits_trusted(expr, config, limits).map(plain)
        },
        (Format::Omml, true) => {
            OmmlWriter::write_compact_with_diagnostics_and_limits_trusted(expr, config, limits)
        },
        (Format::Omml, false) => {
            OmmlWriter::write_compact_with_limits_trusted(expr, config, limits).map(plain)
        },
        (Format::UnicodeMath, true) => {
            UnicodeMathWriter::write_compact_with_diagnostics_and_limits_trusted(
                expr, config, limits,
            )
        },
        (Format::UnicodeMath, false) => {
            UnicodeMathWriter::write_compact_with_limits_trusted(expr, config, limits).map(plain)
        },
        (Format::Mtef, true) => MtefWriter::write_compact_with_diagnostics_and_limits(
            expr,
            config,
            &MtefWriteOptions::default(),
            limits,
        ),
        (Format::Mtef, false) => MtefWriter::write_compact_with_limits(
            expr,
            config,
            &MtefWriteOptions::default(),
            limits,
        )
        .map(plain),
        #[cfg(feature = "render")]
        (Format::Svg, _) => {
            let mut options = SvgOptions::default();
            options.source = _latex_source.map(SvgSource::latex);
            let svg_limits = crate::render::SvgLimits::unlimited()
                .with_output_limits(limits)
                .with_request_control(_control);
            if report {
                crate::render::render_to_svg_compact_with_options_and_limits_and_diagnostics(
                    expr,
                    &options,
                    &svg_limits,
                )
            } else {
                crate::render::render_to_svg_compact_with_options_and_limits(
                    expr,
                    &options,
                    &svg_limits,
                )
                .map(plain)
            }
        },
        #[cfg(feature = "raster")]
        (Format::Png | Format::Jpeg, _) => Err(crate::Error::Unsupported(
            "use raster limits for bounded image output".into(),
        )),
    }
}

/// One-liner conversion that also returns diagnostics from both phases of the
/// conversion: reader diagnostics collected while parsing `input`, followed by
/// diagnostics for information the target format cannot represent.
///
/// The returned text is the same text as [`convert`] produces for the same
/// input and formats. Diagnostics are additive: a successful conversion can
/// still report warnings or informational notes.
///
/// For a non-default [`Config`], use
/// [`convert_with_config_and_diagnostics`].
pub fn convert_with_diagnostics(
    input: &str,
    from: Format,
    to: Format,
) -> Result<(String, Vec<Diagnostic>)> {
    convert_with_config_and_diagnostics(input, from, to, &Config::default())
}

/// One-shot conversion with stable diagnostic codes and explicit phases.
pub fn convert_with_diagnostic_records(
    input: &str,
    from: Format,
    to: Format,
) -> Result<(String, Vec<DiagnosticRecord>)> {
    convert_with_config_and_diagnostic_records(input, from, to, &Config::default())
}

/// Conversion with custom configuration that also returns diagnostics from
/// both parsing and writing.
///
/// The first phase parses and validates the input, and the second phase emits
/// the target format. The output uses exactly the same target normalization as
/// [`convert_with`]. Reader diagnostics come first in the returned vector;
/// writer diagnostics follow them.
pub fn convert_with_config_and_diagnostics(
    input: &str,
    from: Format,
    to: Format,
    config: &Config,
) -> Result<(String, Vec<Diagnostic>)> {
    #[cfg(feature = "render")]
    if to == Format::Svg {
        return convert_with_config_and_svg_options_and_diagnostics(
            input,
            from,
            to,
            config,
            &SvgOptions::default(),
        );
    }
    let config = &config.for_input(input.len());
    let mut parsed = parse_checked(input, from, config)?;
    let (output, writer) = write_converted_with_diagnostics(&mut parsed.expr, from, to, config)?;
    parsed.diagnostics.extend(writer);
    Ok((output, parsed.diagnostics))
}

/// Conversion with stable diagnostic codes and explicit read/write phases.
///
/// This additive API preserves [`convert_with_config_and_diagnostics`] and its
/// human-readable messages. Reader records precede writer records, and each
/// record retains the source byte span when one is available.
pub fn convert_with_config_and_diagnostic_records(
    input: &str,
    from: Format,
    to: Format,
    config: &Config,
) -> Result<(String, Vec<DiagnosticRecord>)> {
    let config = &config.for_input(input.len());
    let mut parsed = parse_checked(input, from, config)?;
    let mut records = parsed.diagnostic_records();
    #[cfg(feature = "render")]
    if to == Format::Svg {
        normalize_for(&mut parsed.expr, from, to)?;
        let options = crate::render::RenderOptions::default();
        let prepared = crate::render::prepare_render_with_source(
            &parsed.expr,
            &options,
            (from == Format::LaTeX).then(|| SvgSource::latex(input)),
        )?;
        records.extend(prepared.svg_diagnostic_records(&options)?);
        return Ok((
            prepared.to_svg_with_limits(&options, &config.svg_limits())?,
            records,
        ));
    }
    let (output, writer) = write_converted_with_diagnostics(&mut parsed.expr, from, to, config)?;
    records.extend(writer.into_iter().map(target_loss_record));
    Ok((output, records))
}

fn target_loss_record(diagnostic: Diagnostic) -> DiagnosticRecord {
    DiagnosticRecord::from_owned_write(diagnostic, DiagnosticCode::TargetLoss)
}

fn parse_checked(input: &str, from: Format, config: &Config) -> Result<CompactParseResult> {
    let mut parsed = parse_compact(input, from, config)?;
    check_read_depth(&mut parsed, from, config)?;
    Ok(parsed)
}

fn write_converted_with_diagnostics(
    expr: &mut CompactExpr,
    from: Format,
    to: Format,
    config: &Config,
) -> Result<(String, Vec<Diagnostic>)> {
    match target_losses(expr, to, config, &OutputLimits::unlimited())? {
        TargetLosses::Lowered => {
            LatexWriter::write_after_normalization(expr, config, None, |expr| {
                normalize_for(expr, from, to)
            })
        },
        TargetLosses::Before(losses) => {
            normalize_for(expr, from, to)?;
            Ok((write_compact(expr, to, config)?, losses))
        },
        TargetLosses::Written => {
            normalize_for(expr, from, to)?;
            write_compact_with_diagnostics(expr, to, config)
        },
    }
}

/// Where the losses of a target are reported from. Both conversion routes ask
/// this of the tree as read, before [`normalize_for`] changes it.
enum TargetLosses {
    /// LaTeX drops colors or lowers sizes: the writer reports them while it
    /// lowers the tree as read, then normalizes it.
    Lowered,
    /// Reported from the tree as read, which still holds what target
    /// normalization removes.
    Before(Vec<Diagnostic>),
    /// The writer reports them from the normalized tree it writes.
    Written,
}

fn target_losses(
    expr: &CompactExpr,
    to: Format,
    config: &Config,
    limits: &OutputLimits,
) -> Result<TargetLosses> {
    if to == Format::LaTeX && has_loss_dropped_by_target_normalization(expr, to) {
        return Ok(TargetLosses::Lowered);
    }
    Ok(
        match pre_normalization_diagnostics(expr, to, config, limits)? {
            Some(losses) => TargetLosses::Before(losses),
            None => TargetLosses::Written,
        },
    )
}

// The source tree still holds any formatting that target normalization will
// remove. A complete report collected here also covers losses on surviving nodes.
fn pre_normalization_diagnostics(
    expr: &CompactExpr,
    to: Format,
    config: &Config,
    limits: &OutputLimits,
) -> Result<Option<Vec<Diagnostic>>> {
    match to {
        Format::UnicodeMath => {
            UnicodeMathWriter::compact_diagnostics_only(expr, config, limits).map(Some)
        },
        Format::Omml if has_loss_dropped_by_target_normalization(expr, to) => {
            OmmlWriter::compact_diagnostics_only(expr, config, limits).map(Some)
        },
        _ => Ok(None),
    }
}

/// Controlled counterpart of [`convert_with_config_and_diagnostics`].
pub fn convert_with_config_and_diagnostics_control(
    input: &str,
    from: Format,
    to: Format,
    config: &Config,
    control: &RequestControl,
) -> Result<(String, Vec<Diagnostic>)> {
    convert_with_config_and_control_and_limits(
        input,
        from,
        to,
        config,
        control,
        &config.for_input(input.len()).output_limits(),
    )
}

/// Normalize a freshly read expression. The letters of an operator's name are
/// merged neither on the way from MTEF, whose characters are atoms of their own,
/// nor on the way to it.
///
/// What the target does not write goes first: it must not keep apart what
/// normalization joins.
fn normalize_for(expr: &mut CompactExpr, from: Format, to: Format) -> Result<()> {
    #[cfg(feature = "render")]
    if to == Format::Svg {
        return normalize_for_render(expr, from);
    }
    let normalize = if from == Format::Mtef || to == Format::Mtef {
        normalize_compact_expr_keeping_identifiers
    } else if to == Format::LaTeX {
        normalize_compact_expr_opening_arguments
    } else {
        normalize_compact_expr_for_markup
    };
    if from == Format::Mtef && to == Format::LaTeX && expr.arena.has_sizes() {
        // As it is normalized when it is read for a `ConvertResult`: sizes are
        // declared for the nodes of a list, not of groups in it.
        // (The colors of MTEF can all be written.)
        normalize(expr)?;
    }
    drop_unwritten(expr, to)?;
    normalize(expr)
}

/// Normalize a freshly read expression for the renderer, as
/// [`ConvertResult`] renders it. The renderer sets atoms as TeX does, so a
/// group stays one atom (`x={}` keeps the space after `=`, `{a,}b` has none
/// after the comma): only scripts on an empty base are attached to what they
/// lead, after MTEF is normalized as it is when it is read.
#[cfg(feature = "render")]
fn normalize_for_render(expr: &mut CompactExpr, from: Format) -> Result<()> {
    crate::ast::normalize::settle_blank_limits(&mut expr.arena, expr.roots);
    if from == Format::Mtef {
        normalize_compact_expr_keeping_identifiers(expr)?;
    }
    if crate::ast::normalize::compact_has_empty_base_script(expr) {
        normalize_compact_expr_leading_scripts(expr)?;
    }
    Ok(())
}

/// Drop what `target` does not write, before normalization: the font sizes and
/// colors of pure OMML, the sizes of UnicodeMath, and in LaTeX those that no
/// declaration draws and the colors it cannot hold.
pub(crate) fn drop_unwritten(expr: &mut CompactExpr, target: Format) -> Result<()> {
    match target {
        Format::LaTeX => {
            crate::writer::latex::colors::to_groups(expr);
            if expr.arena.has_sizes() {
                *expr = crate::writer::latex::lower_sizes(expr)?;
            }
        },
        Format::Omml => {
            crate::writer::omml::drop_colors(expr);
            expr.arena.clear_attrs();
        },
        Format::UnicodeMath => expr.arena.clear_attrs(),
        _ => {},
    }
    Ok(())
}

/// Whether target normalization removes information before the target writer
/// can report it. When it does not, the diagnostic writer can emit the final
/// output directly, avoiding a second serialization on the common path.
fn has_loss_dropped_by_target_normalization(expr: &CompactExpr, target: Format) -> bool {
    match target {
        Format::LaTeX => {
            expr.arena.has_sizes()
                || expr.arena.nodes().iter().any(|node| {
                    matches!(
                        node,
                        crate::ast::compact::CompactNode::Color { .. }
                            | crate::ast::compact::CompactNode::Boxed { .. }
                    )
                })
        },
        Format::Omml => {
            expr.arena.has_sizes()
                || expr
                    .arena
                    .nodes()
                    .iter()
                    .any(|node| matches!(node, crate::ast::compact::CompactNode::Color { .. }))
        },
        Format::UnicodeMath => expr.arena.has_sizes(),
        _ => false,
    }
}

fn parse_compact(input: &str, format: Format, config: &Config) -> Result<CompactParseResult> {
    match format {
        Format::LaTeX => LatexReader::parse_compact(input, config),
        Format::MathML => MathmlReader::parse_compact(input, config),
        Format::Omml => OmmlReader::parse_compact(input, config),
        Format::Mtef => MtefReader::parse_compact(input, config),
        Format::UnicodeMath => UnicodeMathReader::parse_compact(input, config),
        #[cfg(feature = "render")]
        Format::Svg => Err(crate::error::Error::Unsupported(
            "SVG is an output-only format and cannot be parsed".into(),
        )),
        #[cfg(feature = "raster")]
        Format::Png | Format::Jpeg => Err(crate::error::Error::Unsupported(
            "raster formats (PNG/JPEG) are output-only and cannot be parsed".into(),
        )),
    }
}

fn write_compact(
    expr: &crate::ast::compact::CompactExpr,
    format: Format,
    config: &Config,
) -> Result<String> {
    match format {
        Format::LaTeX => LatexWriter::write_compact_trusted(expr, config),
        Format::MathML => MathmlWriter::write_compact_trusted(expr, config),
        Format::Omml => OmmlWriter::write_compact_trusted(expr, config),
        Format::Mtef => MtefWriter::write_compact_trusted(expr, config),
        Format::UnicodeMath => UnicodeMathWriter::write_compact_trusted(expr, config),
        #[cfg(feature = "render")]
        Format::Svg => {
            let options = crate::render::RenderOptions::default();
            crate::render::render_to_svg_standalone_compact_with_limits(
                expr,
                &options,
                &config.svg_limits(),
            )
        },
        #[cfg(feature = "raster")]
        Format::Png | Format::Jpeg => Err(crate::error::Error::Unsupported(
            "raster formats produce binary output; use render_to_image() instead".into(),
        )),
    }
}

fn write_compact_with_diagnostics(
    expr: &crate::ast::compact::CompactExpr,
    format: Format,
    config: &Config,
) -> Result<(String, Vec<Diagnostic>)> {
    match format {
        Format::LaTeX => LatexWriter::write_compact_with_diagnostics_trusted(expr, config),
        Format::MathML => MathmlWriter::write_compact_with_diagnostics_trusted(expr, config),
        Format::Omml => OmmlWriter::write_compact_with_diagnostics_trusted(expr, config),
        Format::Mtef => MtefWriter::write_compact_with_diagnostics_trusted(expr, config),
        Format::UnicodeMath => {
            UnicodeMathWriter::write_compact_with_diagnostics_trusted(expr, config)
        },
        #[cfg(feature = "render")]
        Format::Svg => {
            crate::render::render_to_svg_compact_with_options_and_limits_and_diagnostics(
                expr,
                &crate::SvgOptions::default(),
                &config.svg_limits(),
            )
        },
        #[cfg(feature = "raster")]
        Format::Png | Format::Jpeg => Err(crate::error::Error::Unsupported(
            "raster formats produce binary output; use render_to_image() instead".into(),
        )),
    }
}

/// Builder-style conversion result. Parse once, write to multiple formats.
pub struct ConvertResult {
    #[cfg(feature = "render")]
    svg_source: OnceLock<Arc<SvgSource>>,
    /// The tree the renderer sets, as [`normalize_for_render`] leaves it.
    #[cfg(feature = "render")]
    with_leading_scripts: OnceLock<Option<Arc<CompactExpr>>>,
    /// The tree each text format is written from: the parsed tree normalized
    /// for that target by [`normalize_for`], as [`convert`] normalizes it, so
    /// both routes write the same text. Built on the first write of a target.
    targets: [OnceLock<TargetTree>; TEXT_TARGETS.len()],
    compact: Arc<CompactParseResult>,
    config: Config,
    from: Format,
    mtef: Option<MtefInfo>,
    input_bytes: usize,
}

/// A tree normalized for one text target.
struct TargetTree {
    expr: CompactExpr,
    /// For MathML's tree, whether it is within the depth limit it was read
    /// under, so a write allowing as deep a tree need not walk it again.
    within_read_depth: bool,
}

/// The text formats a [`ConvertResult`] caches a normalized tree for.
const TEXT_TARGETS: [Format; 5] = [
    Format::LaTeX,
    Format::MathML,
    Format::Omml,
    Format::UnicodeMath,
    Format::Mtef,
];

impl fmt::Debug for ConvertResult {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let expr = &self.compact.expr;
        output
            .debug_struct("ConvertResult")
            .field("display", &expr.display)
            .field("node_count", &expr.arena.node_count())
            .field("diagnostic_count", &self.compact.diagnostics.len())
            .field("has_mtef_info", &self.mtef.is_some())
            .finish()
    }
}

impl ConvertResult {
    /// The tree the renderer sets: the parsed tree with only its empty-base
    /// scripts attached to what they lead, as [`normalize_for_render`] leaves
    /// it (MTEF was normalized when it was read). Ordinary inputs reuse the
    /// original arena.
    #[cfg(feature = "render")]
    fn output_expr(&self) -> Result<&CompactExpr> {
        let raw = &self.compact.expr;
        let cached = if let Some(cached) = self.with_leading_scripts.get() {
            cached
        } else {
            let normalized = if crate::ast::normalize::compact_has_empty_base_script(raw) {
                let mut expr = raw.clone();
                normalize_compact_expr_leading_scripts(&mut expr)?;
                crate::ast::validate_trusted_depth(
                    &expr.arena,
                    expr.roots,
                    self.config.effective_max_depth(),
                )?;
                Some(Arc::new(expr))
            } else {
                None
            };
            self.with_leading_scripts.get_or_init(|| normalized)
        };
        Ok(cached.as_deref().unwrap_or(raw))
    }

    /// The tree `to`, a text format, is written from: the parsed tree
    /// normalized as [`convert`] normalizes it for that target.
    fn target_expr(&self, to: Format) -> Result<&CompactExpr> {
        Ok(&self.target(to)?.expr)
    }

    /// The target whose tree `to` is written from: MathML's wherever
    /// [`normalize_for`] would give `to` the same tree. OMML drops colors and
    /// attributes, UnicodeMath attributes, and LaTeX turns colors into groups
    /// and lowers sizes; without these, OMML and UnicodeMath are normalized
    /// as MathML. From MTEF every target is normalized alike (LaTeX opening
    /// no arguments of its own), so all but a colored or sized LaTeX share.
    fn shared_target(&self, to: Format) -> Format {
        let expr = &self.compact.expr;
        let from_mtef = self.from == Format::Mtef;
        let shares = match to {
            Format::Omml => !expr.arena.has_attrs() && !crate::writer::omml::has_colors(expr),
            Format::UnicodeMath => !expr.arena.has_attrs(),
            Format::Mtef => from_mtef,
            Format::LaTeX => {
                from_mtef
                    && !expr.arena.has_sizes()
                    && !crate::writer::latex::colors::has_uncolored(expr)
            },
            _ => false,
        };
        if shares { Format::MathML } else { to }
    }

    fn target(&self, to: Format) -> Result<&TargetTree> {
        let to = self.shared_target(to);
        let slot = TEXT_TARGETS
            .iter()
            .position(|&target| target == to)
            .expect("a text target");
        if let Some(target) = self.targets[slot].get() {
            return Ok(target);
        }
        let mut expr = self.compact.expr.clone();
        normalize_for(&mut expr, self.from, to)?;
        // Only a MathML write skips the depth walk (`mathml_within_depth`).
        let within_read_depth = to == Format::MathML
            && crate::ast::validate_trusted_depth(
                &expr.arena,
                expr.roots,
                self.config.effective_max_depth(),
            )
            .is_ok();
        Ok(self.targets[slot].get_or_init(|| TargetTree {
            expr,
            within_read_depth,
        }))
    }

    /// The MathML tree, when `config` allows a tree as deep as the read did
    /// and the tree is within that, so writing it needs no depth walk.
    fn mathml_within_depth(&self, config: &Config) -> Result<Option<&CompactExpr>> {
        let target = self.target(Format::MathML)?;
        Ok((target.within_read_depth
            && config.effective_max_depth() >= self.config.effective_max_depth())
        .then_some(&target.expr))
    }

    /// Write a text target from its normalized tree.
    fn write_target(&self, to: Format, config: &Config) -> Result<String> {
        if to == Format::MathML
            && let Some(expr) = self.mathml_within_depth(config)?
        {
            return crate::writer::mathml::write_compact_limited_validated(
                expr,
                config.function_intent,
                &config.output_limits(),
            );
        }
        write_compact(self.target_expr(to)?, to, config)
    }

    /// Write a text target and report what it loses, as
    /// [`convert_with_config_and_diagnostics`] does after the reader's
    /// diagnostics.
    fn write_with_diagnostics(
        &self,
        to: Format,
        config: &Config,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let read = &self.compact.expr;
        match target_losses(read, to, config, &OutputLimits::unlimited())? {
            TargetLosses::Lowered => {
                let mut expr = read.clone();
                LatexWriter::write_after_normalization(&mut expr, config, None, |expr| {
                    normalize_for(expr, self.from, to)
                })
            },
            TargetLosses::Before(losses) => Ok((self.write_target(to, config)?, losses)),
            TargetLosses::Written => {
                if to == Format::MathML
                    && let Some(expr) = self.mathml_within_depth(config)?
                {
                    return crate::writer::mathml::write_limited_with_diagnostics(
                        expr,
                        config.function_intent,
                        &config.output_limits(),
                    );
                }
                write_compact_with_diagnostics(self.target_expr(to)?, to, config)
            },
        }
    }

    fn write_omml(
        &self,
        config: &Config,
        options: &crate::writer::omml::OmmlOptions,
    ) -> Result<(String, Vec<crate::error::Diagnostic>)> {
        if options.run_properties != crate::writer::omml::OmmlRunProperties::None {
            // Host run properties carry the colors and sizes pure OMML drops:
            // write the tree normalized for a format that keeps them.
            return OmmlWriter::write_with_options_trusted(
                self.target_expr(Format::MathML)?,
                config,
                options,
            );
        }
        let losses = target_losses(
            &self.compact.expr,
            Format::Omml,
            config,
            &OutputLimits::unlimited(),
        )?;
        let written = OmmlWriter::write_with_options_trusted(
            self.target_expr(Format::Omml)?,
            config,
            options,
        )?;
        Ok(match losses {
            TargetLosses::Before(mut losses) => {
                // The losses are those of the default options; these may add
                // the note of an atom box left out.
                if options.atom_boxes != crate::writer::omml::OmmlAtomBoxes::Auto {
                    losses.extend(
                        written
                            .1
                            .into_iter()
                            .filter(|note| note.kind == crate::error::DiagnosticKind::Info),
                    );
                }
                (written.0, losses)
            },
            TargetLosses::Lowered | TargetLosses::Written => written,
        })
    }

    /// Serialize the parsed expression to LaTeX.
    pub fn to_latex(&self) -> Result<String> {
        self.write_target(Format::LaTeX, &self.config)
    }

    /// Serialize the parsed expression to Presentation MathML.
    pub fn to_mathml(&self) -> Result<String> {
        self.write_target(Format::MathML, &self.config)
    }

    /// Serialize to Presentation MathML using an explicit output profile.
    ///
    /// [`MathmlOptions::default`](crate::writer::mathml::MathmlOptions::default)
    /// keeps Mathema's private round-trip attributes. Use
    /// [`MathmlOptions::standard`](crate::writer::mathml::MathmlOptions::standard)
    /// for schema-oriented MathML 3 output.
    pub fn to_mathml_with_options(
        &self,
        options: &crate::writer::mathml::MathmlOptions,
    ) -> Result<String> {
        self.to_mathml_with_options_and_diagnostics(options)
            .map(|(output, _)| output)
    }

    /// Serialize to Presentation MathML with an explicit output profile and
    /// return diagnostics for information the profile cannot preserve.
    pub fn to_mathml_with_options_and_diagnostics(
        &self,
        options: &crate::writer::mathml::MathmlOptions,
    ) -> Result<(String, Vec<crate::error::Diagnostic>)> {
        crate::writer::mathml::write_with_options_validated(
            self.target_expr(Format::MathML)?,
            options,
            self.config.function_intent,
            &self.config.output_limits(),
        )
    }

    /// Serialize to LaTeX, also returning writer-side loss diagnostics: text
    /// that is no color in a color, control characters in text, font sizes.
    /// See [`to_mathml_with_diagnostics`](Self::to_mathml_with_diagnostics).
    pub fn to_latex_with_diagnostics(&self) -> Result<(String, Vec<crate::error::Diagnostic>)> {
        self.write_with_diagnostics(Format::LaTeX, &self.config)
    }

    /// Serialize to LaTeX using the given configuration.
    pub fn to_latex_with(&self, config: &Config) -> Result<String> {
        let config = &config.for_input(self.input_bytes);
        self.write_target(Format::LaTeX, config)
    }

    /// Serialize to Presentation MathML using the given configuration.
    pub fn to_mathml_with(&self, config: &Config) -> Result<String> {
        let config = &config.for_input(self.input_bytes);
        self.write_target(Format::MathML, config)
    }

    /// Serialize the parsed expression to OMML (Office MathML) in the **pure**
    /// dialect ([`OmmlRunProperties::None`](crate::OmmlRunProperties::None)).
    ///
    /// Pure OMML carries no host run properties, so colour, font size and
    /// bold or italic normal text are dropped (with a writer diagnostic, see
    /// [`to_omml_with_diagnostics`](Self::to_omml_with_diagnostics)). To keep
    /// them for Word or PowerPoint, write the `word` or `drawing` dialect with
    /// [`to_omml_with_options`](Self::to_omml_with_options) and
    /// [`OmmlRunProperties::WordprocessingMl`](crate::OmmlRunProperties::WordprocessingMl)
    /// or [`DrawingMl`](crate::OmmlRunProperties::DrawingMl).
    ///
    /// ```
    /// use mathema::{OmmlOptions, OmmlRunProperties};
    ///
    /// let result = mathema::from_latex(r"\textcolor{red}{x}").unwrap();
    /// assert!(!result.to_omml().unwrap().contains("FF0000")); // pure: colour dropped
    ///
    /// let word = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
    /// let (omml, _) = result.to_omml_with_options(&word).unwrap();
    /// assert!(omml.contains(r#"<w:color w:val="FF0000"/>"#));
    /// ```
    pub fn to_omml(&self) -> Result<String> {
        self.to_omml_with(&self.config)
    }

    /// Serialize to pure OMML (see [`to_omml`](Self::to_omml)) using the given
    /// configuration.
    pub fn to_omml_with(&self, config: &Config) -> Result<String> {
        let config = &config.for_input(self.input_bytes);
        self.write_target(Format::Omml, config)
    }

    /// Serialize to OMML with writer options (host run-property dialect,
    /// display block and justification), also returning writer-side loss
    /// diagnostics.
    ///
    /// ```
    /// use mathema::{OmmlOptions, OmmlRunProperties};
    /// let result = mathema::from_latex(r"\textcolor{blue}{y}").unwrap();
    /// let options = OmmlOptions::default().with_run_properties(OmmlRunProperties::DrawingMl);
    /// let (omml, _) = result.to_omml_with_options(&options).unwrap();
    /// assert!(omml.contains(r#"<a:srgbClr val="0000FF"/>"#));
    /// ```
    pub fn to_omml_with_options(
        &self,
        options: &crate::writer::omml::OmmlOptions,
    ) -> Result<(String, Vec<crate::error::Diagnostic>)> {
        self.write_omml(&self.config, options)
    }

    /// Serialize the parsed expression to MTEF 5, hex-encoded: the bytes
    /// [`to_mtef_bytes`](Self::to_mtef_bytes) returns with the default
    /// [`MtefWriteOptions`].
    pub fn to_mtef(&self) -> Result<String> {
        self.write_target(Format::Mtef, &self.config)
    }

    /// Serialize hexadecimal MTEF under a retained-byte budget. The budget
    /// counts the UTF-8 hex text, so it is twice the binary byte count.
    pub fn to_mtef_with_limits(&self, limits: &OutputLimits) -> Result<String> {
        MtefWriter::write_compact_with_limits(
            self.target_expr(Format::Mtef)?,
            &self.config,
            &MtefWriteOptions::default(),
            limits,
        )
    }

    /// Serialize hexadecimal MTEF under cooperative request control.
    pub fn to_mtef_with_control(
        &self,
        limits: &OutputLimits,
        control: &RequestControl,
    ) -> Result<String> {
        MtefWriter::write_compact_with_control(
            self.target_expr(Format::Mtef)?,
            &self.config,
            &MtefWriteOptions::default(),
            limits,
            control,
        )
    }

    /// Serialize the parsed expression to binary MTEF.
    ///
    /// `options` selects MTEF 5 (MathType, the default) or MTEF 3 (Equation
    /// Editor 3.x) and whether to add the OLE `Equation Native` header. To
    /// write an equation read from MTEF back as the same kind of object, use
    /// [`MtefWriteOptions::from_info`] with [`mtef_info`](Self::mtef_info).
    ///
    /// ```
    /// use mathema::MtefWriteOptions;
    ///
    /// let result = mathema::from_latex(r"\sqrt{x}").unwrap();
    /// let bytes = result.to_mtef_bytes(&MtefWriteOptions::default()).unwrap();
    /// let back = mathema::from_mtef_bytes(&bytes).unwrap();
    /// assert_eq!(back.to_latex().unwrap(), r"\sqrt{x}");
    ///
    /// // Keep the version and product of an equation read from MTEF.
    /// let options = back.mtef_info().map(MtefWriteOptions::from_info).unwrap_or_default();
    /// assert_eq!(back.to_mtef_bytes(&options).unwrap(), bytes);
    /// ```
    ///
    /// # Errors
    ///
    /// See [`MtefWriter::write_bytes`].
    pub fn to_mtef_bytes(&self, options: &MtefWriteOptions) -> Result<Vec<u8>> {
        let expr = self.target_expr(Format::Mtef)?;
        MtefWriter::write_bytes_with_diagnostics_trusted(expr, &self.config, options)
            .map(|(bytes, _)| bytes)
    }

    /// Serialize to binary MTEF under a caller-selected retained-byte budget.
    /// The budget includes an optional Equation Native header.
    pub fn to_mtef_bytes_with_limits(
        &self,
        options: &MtefWriteOptions,
        limits: &OutputLimits,
    ) -> Result<Vec<u8>> {
        MtefWriter::write_bytes_with_limits(
            self.target_expr(Format::Mtef)?,
            &self.config,
            options,
            limits,
        )
    }

    /// Serialize to binary MTEF with cooperative cancellation and work
    /// checkpoints supplied by a shared request control.
    pub fn to_mtef_bytes_with_control(
        &self,
        options: &MtefWriteOptions,
        limits: &OutputLimits,
        control: &RequestControl,
    ) -> Result<Vec<u8>> {
        MtefWriter::write_bytes_with_control(
            self.target_expr(Format::Mtef)?,
            &self.config,
            options,
            limits,
            control,
        )
    }

    /// Serialize to binary MTEF, also returning writer-side loss
    /// diagnostics. See [`to_mtef_bytes`](Self::to_mtef_bytes) and
    /// [`to_mathml_with_diagnostics`](Self::to_mathml_with_diagnostics).
    pub fn to_mtef_bytes_with_diagnostics(
        &self,
        options: &MtefWriteOptions,
    ) -> Result<(Vec<u8>, Vec<crate::error::Diagnostic>)> {
        let expr = self.target_expr(Format::Mtef)?;
        MtefWriter::write_bytes_with_diagnostics_trusted(expr, &self.config, options)
    }

    /// Serialize to MTEF using the given configuration.
    pub fn to_mtef_with(&self, config: &Config) -> Result<String> {
        let config = &config.for_input(self.input_bytes);
        self.write_target(Format::Mtef, config)
    }

    /// Serialize the parsed expression to UnicodeMath linear notation.
    pub fn to_unicode_math(&self) -> Result<String> {
        self.to_unicode_math_with(&self.config)
    }

    /// Serialize to UnicodeMath using the given configuration.
    pub fn to_unicode_math_with(&self, config: &Config) -> Result<String> {
        let config = &config.for_input(self.input_bytes);
        self.write_target(Format::UnicodeMath, config)
    }

    /// Serialize to Presentation MathML, also returning diagnostics for any
    /// information that the target format cannot represent (writer-side loss).
    ///
    /// Unlike [`diagnostics`](Self::diagnostics) — which reports *reader-side*
    /// warnings from parsing — this surfaces *writer-side* loss (e.g. a node
    /// kind the target cannot express). Use it when round-trip fidelity matters.
    pub fn to_mathml_with_diagnostics(&self) -> Result<(String, Vec<crate::error::Diagnostic>)> {
        self.write_with_diagnostics(Format::MathML, &self.config)
    }

    /// Serialize to pure OMML (see [`to_omml`](Self::to_omml)), also returning
    /// writer-side loss diagnostics, such as dropped colour or font size.
    /// See [`to_mathml_with_diagnostics`](Self::to_mathml_with_diagnostics).
    pub fn to_omml_with_diagnostics(&self) -> Result<(String, Vec<crate::error::Diagnostic>)> {
        self.write_with_diagnostics(Format::Omml, &self.config)
    }

    /// Serialize to MTEF, also returning writer-side loss diagnostics. MTEF
    /// silently drops several decorations (rules, colors, scale, phantoms), so
    /// this is the recommended entry point when targeting MathType.
    /// See [`to_mathml_with_diagnostics`](Self::to_mathml_with_diagnostics).
    pub fn to_mtef_with_diagnostics(&self) -> Result<(String, Vec<crate::error::Diagnostic>)> {
        self.write_with_diagnostics(Format::Mtef, &self.config)
    }

    /// Serialize to UnicodeMath, also returning writer-side loss diagnostics.
    /// UnicodeMath is an intentionally lossy linear notation; this reports the
    /// node kinds that could not be represented faithfully.
    /// See [`to_mathml_with_diagnostics`](Self::to_mathml_with_diagnostics).
    pub fn to_unicode_math_with_diagnostics(
        &self,
    ) -> Result<(String, Vec<crate::error::Diagnostic>)> {
        self.write_with_diagnostics(Format::UnicodeMath, &self.config)
    }

    // output_expr initializes the normalization cache before either SVG route.
    #[cfg(feature = "render")]
    fn svg_source(&self) -> Arc<SvgSource> {
        Arc::clone(self.svg_source.get_or_init(|| {
            match self.with_leading_scripts.get().and_then(Option::as_ref) {
                Some(expr) => SvgSource::compact(Arc::clone(expr)),
                None => SvgSource::parsed(Arc::clone(&self.compact)),
            }
        }))
    }

    #[cfg(feature = "render")]
    fn svg_options(&self, options: &SvgOptions) -> SvgOptions {
        let mut options = options.clone();
        options.source = Some(self.svg_source());
        options
    }

    /// Render to a standalone SVG with embedded glyph outlines.
    ///
    /// This is the default for [`to_svg`](Self::to_svg): covered characters
    /// use Latin Modern Math glyph outlines as `<path>`/`<use>` elements.
    /// Characters without embedded coverage remain `<text>` fallbacks and may
    /// depend on a client font. Use [`to_svg_with_diagnostics`](Self::to_svg_with_diagnostics)
    /// to report those fallbacks.
    #[cfg(feature = "render")]
    pub fn to_svg(&self) -> Result<String> {
        self.default_svg(SvgMode::Standalone)
    }

    #[cfg(feature = "render")]
    fn default_svg(&self, mode: SvgMode) -> Result<String> {
        let expr = self.output_expr()?;
        let mut options = SvgOptions::default().with_mode(mode);
        // LaTeX retains its source at parse time. Other formats can render
        // their generic metadata directly from the expression.
        options.source = self.svg_source.get().cloned();
        crate::render::render_validated_svg(expr, &options, &self.config.svg_limits())
    }

    /// Render to a standalone SVG and report missing embedded glyphs.
    #[cfg(feature = "render")]
    pub fn to_svg_with_diagnostics(&self) -> Result<(String, Vec<crate::error::Diagnostic>)> {
        self.to_svg_with_svg_options_and_diagnostics(&SvgOptions::default())
    }

    /// Render a standalone SVG using custom [`RenderOptions`](crate::render::RenderOptions).
    #[cfg(feature = "render")]
    pub fn to_svg_with(&self, options: &crate::render::RenderOptions) -> Result<String> {
        self.to_svg_with_svg_options(&SvgOptions::new(options.clone()))
    }

    /// Render a standalone SVG with metadata and compositing options.
    #[cfg(feature = "render")]
    pub fn to_svg_with_svg_options(&self, options: &crate::render::SvgOptions) -> Result<String> {
        crate::render::render_validated_svg(
            self.output_expr()?,
            &self.svg_options(options),
            &self.config.svg_limits(),
        )
    }

    /// Render a profiled SVG with an output-byte budget and cancellation flag.
    #[cfg(feature = "render")]
    pub fn to_svg_with_svg_options_and_limits(
        &self,
        options: &crate::render::SvgOptions,
        limits: &crate::render::SvgLimits,
    ) -> Result<String> {
        crate::render::render_to_svg_compact_with_options_and_limits(
            self.output_expr()?,
            &self.svg_options(options),
            limits,
        )
    }

    /// Render a standalone SVG with custom options and report glyph fallbacks.
    #[cfg(feature = "render")]
    pub fn to_svg_with_options_and_diagnostics(
        &self,
        options: &crate::render::RenderOptions,
    ) -> Result<(String, Vec<crate::error::Diagnostic>)> {
        self.to_svg_with_svg_options_and_diagnostics(&SvgOptions::new(options.clone()))
    }

    /// Render a standalone SVG with metadata and report glyph fallbacks.
    #[cfg(feature = "render")]
    pub fn to_svg_with_svg_options_and_diagnostics(
        &self,
        options: &crate::render::SvgOptions,
    ) -> Result<(String, Vec<Diagnostic>)> {
        self.to_svg_with_svg_options_and_limits_and_diagnostics(options, &self.config.svg_limits())
    }

    /// Render a profiled SVG with a budget and fallback diagnostics.
    #[cfg(feature = "render")]
    pub fn to_svg_with_svg_options_and_limits_and_diagnostics(
        &self,
        options: &crate::render::SvgOptions,
        limits: &crate::render::SvgLimits,
    ) -> Result<(String, Vec<Diagnostic>)> {
        crate::render::render_to_svg_compact_with_options_and_limits_and_diagnostics(
            self.output_expr()?,
            &self.svg_options(options),
            limits,
        )
    }

    /// Prepare this parsed expression for repeated SVG or raster rendering.
    ///
    /// Layout is performed once and retained by the returned value. Use its
    /// rendering methods when an application needs more than one output for
    /// the same expression, such as both SVG and PNG.
    #[cfg(feature = "render")]
    pub fn prepare_render(
        &self,
        options: &crate::render::RenderOptions,
    ) -> Result<crate::render::PreparedRender> {
        crate::render::prepare_render_with_source(
            self.output_expr()?,
            options,
            Some(self.svg_source()),
        )
        .map(|render| render.with_config(self.config))
    }

    /// Render to a text-based SVG that relies on client-side fonts (`<text>`
    /// elements). Smaller output, but appearance depends on the fonts the
    /// viewer has installed and will not match the raster output.
    #[cfg(feature = "render")]
    pub fn to_svg_text(&self) -> Result<String> {
        self.default_svg(SvgMode::Text)
    }

    /// Render a text-based SVG and report glyphs absent from the embedded fonts.
    #[cfg(feature = "render")]
    pub fn to_svg_text_with_diagnostics(&self) -> Result<(String, Vec<Diagnostic>)> {
        self.to_svg_text_with_svg_options_and_diagnostics(&SvgOptions::default())
    }

    /// Render text-based SVG with metadata and report glyph fallbacks.
    #[cfg(feature = "render")]
    pub fn to_svg_text_with_svg_options_and_diagnostics(
        &self,
        options: &crate::render::SvgOptions,
    ) -> Result<(String, Vec<Diagnostic>)> {
        self.to_svg_with_svg_options_and_diagnostics(&options.clone().with_mode(SvgMode::Text))
    }

    /// Render a text-based (client-font) SVG using custom [`RenderOptions`](crate::render::RenderOptions).
    #[cfg(feature = "render")]
    pub fn to_svg_text_with(&self, options: &crate::render::RenderOptions) -> Result<String> {
        self.to_svg_text_with_svg_options(&SvgOptions::new(options.clone()))
    }

    /// Render text-based SVG with metadata and compositing options.
    #[cfg(feature = "render")]
    pub fn to_svg_text_with_svg_options(
        &self,
        options: &crate::render::SvgOptions,
    ) -> Result<String> {
        self.to_svg_with_svg_options(&options.clone().with_mode(SvgMode::Text))
    }

    /// Render text-based SVG with metadata, a byte budget, and cancellation.
    #[cfg(feature = "render")]
    pub fn to_svg_text_with_svg_options_and_limits(
        &self,
        options: &crate::render::SvgOptions,
        limits: &crate::render::SvgLimits,
    ) -> Result<String> {
        self.to_svg_with_svg_options_and_limits(&options.clone().with_mode(SvgMode::Text), limits)
    }

    /// Render text-based SVG with metadata, a budget, and fallback diagnostics.
    #[cfg(feature = "render")]
    pub fn to_svg_text_with_svg_options_and_limits_and_diagnostics(
        &self,
        options: &crate::render::SvgOptions,
        limits: &crate::render::SvgLimits,
    ) -> Result<(String, Vec<Diagnostic>)> {
        self.to_svg_with_svg_options_and_limits_and_diagnostics(
            &options.clone().with_mode(SvgMode::Text),
            limits,
        )
    }

    /// Render PNG or JPEG, checking the requested pixel budget before allocation.
    #[cfg(feature = "raster")]
    pub fn to_image_with_limits(
        &self,
        options: &crate::render::raster::RasterOptions,
        limits: &crate::render::raster::RasterLimits,
    ) -> Result<Vec<u8>> {
        self.to_image_with_request_limits(
            options,
            &self.config.raster_request_limits(Some(*limits)),
        )
    }

    /// Render a bounded raster image with pixel, output-byte, and cancellation
    /// limits.
    #[cfg(feature = "raster")]
    pub fn to_image_with_request_limits(
        &self,
        options: &crate::render::raster::RasterOptions,
        limits: &crate::render::raster::RasterRequestLimits,
    ) -> Result<Vec<u8>> {
        limits.check_cancelled()?;
        crate::render::raster::render_to_image_compact_with_request_limits(
            self.output_expr()?,
            options,
            limits,
        )
    }

    /// Render a bounded raster image and report glyph or paint substitutions.
    #[cfg(feature = "raster")]
    pub fn to_image_with_diagnostics_and_limits(
        &self,
        options: &crate::render::raster::RasterOptions,
        limits: &crate::render::raster::RasterLimits,
    ) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
        self.to_image_with_diagnostics_and_request_limits(
            options,
            &self.config.raster_request_limits(Some(*limits)),
        )
    }

    /// Render a bounded raster image with diagnostics and request limits.
    #[cfg(feature = "raster")]
    pub fn to_image_with_diagnostics_and_request_limits(
        &self,
        options: &crate::render::raster::RasterOptions,
        limits: &crate::render::raster::RasterRequestLimits,
    ) -> Result<(Vec<u8>, Vec<Diagnostic>)> {
        limits.check_cancelled()?;
        crate::render::raster::render_to_image_compact_with_diagnostics_and_request_limits(
            self.output_expr()?,
            options,
            limits,
        )
    }

    /// Render the expression to PNG image bytes.
    #[cfg(feature = "raster")]
    pub fn to_png(&self) -> Result<Vec<u8>> {
        self.to_png_with(&crate::RasterOptions::default())
    }

    /// Render to PNG and report missing glyphs and unsupported raster colors.
    #[cfg(feature = "raster")]
    pub fn to_png_with_diagnostics(&self) -> Result<(Vec<u8>, Vec<crate::error::Diagnostic>)> {
        self.to_png_with_options_and_diagnostics(&crate::RasterOptions::default())
    }

    /// Render to PNG image bytes using custom [`RasterOptions`](crate::render::raster::RasterOptions).
    /// It writes PNG whatever `options.format` says; `to_image_with_*` follows it.
    #[cfg(feature = "raster")]
    pub fn to_png_with(&self, options: &crate::render::raster::RasterOptions) -> Result<Vec<u8>> {
        let options = with_format(options, crate::ImageFormat::Png);
        self.to_image_with_request_limits(&options, &self.config.raster_request_limits(None))
    }

    /// Render PNG bytes with custom options and report glyph and color diagnostics.
    #[cfg(feature = "raster")]
    pub fn to_png_with_options_and_diagnostics(
        &self,
        options: &crate::render::raster::RasterOptions,
    ) -> Result<(Vec<u8>, Vec<crate::error::Diagnostic>)> {
        self.to_image_with_diagnostics_and_request_limits(
            &with_format(options, crate::ImageFormat::Png),
            &self.config.raster_request_limits(None),
        )
    }

    /// Render the expression to JPEG image bytes.
    #[cfg(feature = "raster")]
    pub fn to_jpeg(&self) -> Result<Vec<u8>> {
        self.to_jpeg_with(&crate::RasterOptions {
            format: crate::ImageFormat::Jpeg,
            ..crate::RasterOptions::default()
        })
    }

    /// Render to JPEG and report missing glyphs and unsupported raster colors.
    #[cfg(feature = "raster")]
    pub fn to_jpeg_with_diagnostics(&self) -> Result<(Vec<u8>, Vec<crate::error::Diagnostic>)> {
        self.to_jpeg_with_options_and_diagnostics(&crate::RasterOptions {
            format: crate::ImageFormat::Jpeg,
            ..crate::RasterOptions::default()
        })
    }

    /// Render to JPEG image bytes using custom [`RasterOptions`](crate::render::raster::RasterOptions).
    /// It writes JPEG whatever `options.format` says; `to_image_with_*` follows it.
    #[cfg(feature = "raster")]
    pub fn to_jpeg_with(&self, options: &crate::render::raster::RasterOptions) -> Result<Vec<u8>> {
        let options = with_format(options, crate::ImageFormat::Jpeg);
        self.to_image_with_request_limits(&options, &self.config.raster_request_limits(None))
    }

    /// Render JPEG bytes with custom options and report glyph and color diagnostics.
    #[cfg(feature = "raster")]
    pub fn to_jpeg_with_options_and_diagnostics(
        &self,
        options: &crate::render::raster::RasterOptions,
    ) -> Result<(Vec<u8>, Vec<crate::error::Diagnostic>)> {
        self.to_image_with_diagnostics_and_request_limits(
            &with_format(options, crate::ImageFormat::Jpeg),
            &self.config.raster_request_limits(None),
        )
    }

    /// Access the parsed AST as a legacy [`MathExpr`].
    ///
    /// Each call materializes a full heap `Box`/`Vec`/`String` tree. Its cost
    /// depends on the expression's size and shape. Throughput-sensitive callers
    /// should prefer [`compact_expr`](Self::compact_expr) together with the
    /// `*_compact` writers/renderers (e.g. [`to_mathml`](Self::to_mathml), or
    /// `to_svg` with the `render` feature), which operate on the compact tree
    /// with no legacy materialization.
    #[must_use]
    pub fn expr(&self) -> MathExpr {
        self.compact.expr.to_math_expr_trusted()
    }

    /// Take ownership of the parsed AST as a legacy [`MathExpr`].
    ///
    /// Like [`expr`](Self::expr), this materializes a full heap tree; see that
    /// method's cost note and prefer [`compact_expr`](Self::compact_expr) on hot
    /// paths.
    #[must_use]
    pub fn into_expr(self) -> MathExpr {
        self.compact.expr.to_math_expr_trusted()
    }

    /// Access the compact arena-based expression directly (zero-copy).
    ///
    /// This is the fast path: it borrows the already-parsed compact tree with no
    /// allocation. Pair it with the `*_compact` writers/renderers for the lowest
    /// per-conversion cost.
    #[must_use]
    pub fn compact_expr(&self) -> &CompactExpr {
        &self.compact.expr
    }

    /// Header information of MTEF input: its format version, generating
    /// product and platform, and the OLE header of an `Equation Native`
    /// stream. `None` for other input formats.
    #[must_use]
    pub fn mtef_info(&self) -> Option<&MtefInfo> {
        self.mtef.as_ref()
    }

    /// Diagnostics collected while *parsing* the input (e.g. lenient-mode
    /// recovery warnings, and metadata-dropping macros such as `\href` /
    /// `\includegraphics`).
    ///
    /// Note: these are **reader-side** diagnostics. Writer-side loss (e.g. a
    /// format that cannot represent color) is reported separately by
    /// [`crate::writer::Writer::write_compact_with_diagnostics`].
    #[must_use]
    pub fn diagnostics(&self) -> &[crate::error::Diagnostic] {
        &self.compact.diagnostics
    }

    /// Return source-reader diagnostics with stable machine-readable codes.
    #[must_use]
    pub fn diagnostic_records(&self) -> Vec<DiagnosticRecord> {
        self.compact.diagnostic_records()
    }

    /// Return reader and target diagnostics for one output format.
    ///
    /// The returned records preserve phase order. The output itself is not
    /// produced by this method, so use the corresponding `to_*` method when
    /// both bytes/text and diagnostics are needed.
    pub fn diagnostics_for(&self, target: Format) -> Result<Vec<DiagnosticRecord>> {
        let mut records = self.diagnostic_records();
        let diagnostics = match target {
            Format::LaTeX => self.to_latex_with_diagnostics()?.1,
            Format::MathML => self.to_mathml_with_diagnostics()?.1,
            Format::Omml => self.to_omml_with_diagnostics()?.1,
            Format::Mtef => self.to_mtef_with_diagnostics()?.1,
            Format::UnicodeMath => self.to_unicode_math_with_diagnostics()?.1,
            #[cfg(feature = "render")]
            Format::Svg => {
                let options = crate::render::RenderOptions::default();
                records.extend(
                    self.prepare_render(&options)?
                        .svg_diagnostic_records(&options)?,
                );
                return Ok(records);
            },
            #[cfg(feature = "raster")]
            Format::Png | Format::Jpeg => {
                let options = crate::render::raster::RasterOptions {
                    format: if target == Format::Png {
                        crate::render::raster::ImageFormat::Png
                    } else {
                        crate::render::raster::ImageFormat::Jpeg
                    },
                    ..Default::default()
                };
                records.extend(
                    self.prepare_render(&options.render)?
                        .raster_diagnostic_records(&options)?,
                );
                return Ok(records);
            },
        };
        records.extend(diagnostics.into_iter().map(target_loss_record));
        Ok(records)
    }
}

/// Parse LaTeX input into a reusable conversion result.
pub fn from_latex(input: &str) -> Result<ConvertResult> {
    from_latex_with(input, &Config::default())
}

/// Parse LaTeX with custom configuration.
pub fn from_latex_with(input: &str, config: &Config) -> Result<ConvertResult> {
    let mut compact = LatexReader::parse_compact(input, config)?;
    check_read_depth(&mut compact, Format::LaTeX, config)?;
    Ok(ConvertResult {
        #[cfg(feature = "render")]
        svg_source: OnceLock::from(SvgSource::latex(input)),
        #[cfg(feature = "render")]
        with_leading_scripts: OnceLock::new(),
        targets: Default::default(),
        compact: Arc::new(compact),
        config: config.for_input(input.len()),
        input_bytes: input.len(),
        mtef: None,
        from: Format::LaTeX,
    })
}

/// Parse LaTeX under a cooperative request control.
pub fn from_latex_with_control(
    input: &str,
    config: &Config,
    control: &RequestControl,
) -> Result<ConvertResult> {
    control.run(|| from_latex_with(input, config))
}

/// Parse MathML input into a reusable conversion result.
pub fn from_mathml(input: &str) -> Result<ConvertResult> {
    from_mathml_with(input, &Config::default())
}

/// Parse MathML with custom configuration.
pub fn from_mathml_with(input: &str, config: &Config) -> Result<ConvertResult> {
    from_mathml_with_location(input, config).map_err(LocatedError::into_error)
}

/// Parse MathML with an additive source-location view of failures.
pub fn from_mathml_with_location(
    input: &str,
    config: &Config,
) -> std::result::Result<ConvertResult, LocatedError> {
    let mut compact = MathmlReader::parse_compact_located(input, config)
        .map_err(|error| error.in_format(Format::MathML))?;
    check_depth(&mut compact, config)
        .map_err(|error| LocatedError::new(error, Some(Format::MathML)))?;
    settle_read_limits(&mut compact);
    Ok(ConvertResult {
        #[cfg(feature = "render")]
        svg_source: OnceLock::new(),
        #[cfg(feature = "render")]
        with_leading_scripts: OnceLock::new(),
        targets: Default::default(),
        compact: Arc::new(compact),
        config: config.for_input(input.len()),
        input_bytes: input.len(),
        mtef: None,
        from: Format::MathML,
    })
}

/// Parse UnicodeMath with a best-effort source byte location on malformed input.
pub fn from_unicode_math_with_location(
    input: &str,
    config: &Config,
) -> std::result::Result<ConvertResult, LocatedError> {
    let mut compact = UnicodeMathReader::parse_compact_located(input, config)
        .map_err(|error| error.in_format(Format::UnicodeMath))?;
    check_depth(&mut compact, config)
        .map_err(|error| LocatedError::new(error, Some(Format::UnicodeMath)))?;
    settle_read_limits(&mut compact);
    Ok(ConvertResult {
        #[cfg(feature = "render")]
        svg_source: OnceLock::new(),
        #[cfg(feature = "render")]
        with_leading_scripts: OnceLock::new(),
        targets: Default::default(),
        compact: Arc::new(compact),
        config: config.for_input(input.len()),
        input_bytes: input.len(),
        mtef: None,
        from: Format::UnicodeMath,
    })
}

/// Parse MathML under a cooperative request control.
pub fn from_mathml_with_control(
    input: &str,
    config: &Config,
    control: &RequestControl,
) -> Result<ConvertResult> {
    control.run(|| from_mathml_with(input, config))
}

/// Parse OMML input into a reusable conversion result.
pub fn from_omml(input: &str) -> Result<ConvertResult> {
    from_omml_with(input, &Config::default())
}

/// Parse OMML with custom configuration.
pub fn from_omml_with(input: &str, config: &Config) -> Result<ConvertResult> {
    from_omml_with_location(input, config).map_err(LocatedError::into_error)
}

/// Parse OMML with a best-effort XML event location on malformed input.
pub fn from_omml_with_location(
    input: &str,
    config: &Config,
) -> std::result::Result<ConvertResult, LocatedError> {
    let mut compact = OmmlReader::parse_compact_located(input, config)
        .map_err(|error| error.in_format(Format::Omml))?;
    check_depth(&mut compact, config)
        .map_err(|error| LocatedError::new(error, Some(Format::Omml)))?;
    settle_read_limits(&mut compact);
    Ok(ConvertResult {
        #[cfg(feature = "render")]
        svg_source: OnceLock::new(),
        #[cfg(feature = "render")]
        with_leading_scripts: OnceLock::new(),
        targets: Default::default(),
        compact: Arc::new(compact),
        config: config.for_input(input.len()),
        input_bytes: input.len(),
        mtef: None,
        from: Format::Omml,
    })
}

/// Parse OMML under a cooperative request control.
pub fn from_omml_with_control(
    input: &str,
    config: &Config,
    control: &RequestControl,
) -> Result<ConvertResult> {
    control.run(|| from_omml_with(input, config))
}

/// Parse MTEF input (hex-encoded binary) into a reusable conversion result.
///
/// The bytes the hex string encodes are read like [`from_mtef_bytes`] reads
/// them, including an `Equation Native` stream's OLE header.
pub fn from_mtef(input: &str) -> Result<ConvertResult> {
    from_mtef_with(input, &Config::default())
}

/// Parse hex-encoded MTEF with custom configuration. See [`from_mtef`].
/// When source ranges are enabled, ranges use decoded MTEF byte offsets. They
/// do not index the hexadecimal spelling or its whitespace; use
/// [`from_mtef_bytes_with`] when edit clients need
/// coordinates in the original binary buffer.
pub fn from_mtef_with(input: &str, config: &Config) -> Result<ConvertResult> {
    let (compact, info) = MtefReader::parse_hex_with_info(input, config)?;
    finish_mtef(compact, info, config, input.len())
}

/// Parse hexadecimal MTEF under a cooperative request control.
pub fn from_mtef_with_control(
    input: &str,
    config: &Config,
    control: &RequestControl,
) -> Result<ConvertResult> {
    control.run(|| from_mtef_with(input, config))
}

/// Parse binary MTEF data into a reusable conversion result.
///
/// Accepts bare MTEF 2 (Equation Editor 1.x and 2.x, MathType 3.0), MTEF 3
/// (Equation Editor 3.x), MTEF 4 (MathType 3.5) or MTEF 5 (MathType 4 and
/// later) data, the contents of an OLE `Equation Native` stream, whose 28-byte
/// `EQNOLEFILEHDR` is detected and validated, or a whole OLE compound file
/// (the `oleObject1.bin` a `.docx` embeds, signature `D0 CF 11 E0`) holding
/// one equation; see [`MtefReader::ole_equations`](crate::reader::mtef::MtefReader::ole_equations)
/// for a container holding several. The result is normalized and
/// depth-checked exactly as [`convert`] does, and
/// [`ConvertResult::mtef_info`] reports the version and product the input
/// declared.
///
/// ```
/// // MTEF 5 written by MathType 6: the equation `x`.
/// let mut mtef = vec![5, 1, 0, 6, 0];
/// mtef.extend_from_slice(b"DSMT6\0");
/// mtef.extend_from_slice(&[0x01, 0x0A, 0x01, 0x00, 0x02, 0x00, 0x83, b'x', 0x00, 0x00, 0x00]);
/// let result = mathema::from_mtef_bytes(&mtef).unwrap();
/// assert_eq!(result.to_latex().unwrap(), "x");
/// assert_eq!(result.mtef_info().unwrap().application_key.as_deref(), Some("DSMT6"));
/// ```
pub fn from_mtef_bytes(bytes: &[u8]) -> Result<ConvertResult> {
    from_mtef_bytes_with(bytes, &Config::default())
}

/// Parse binary MTEF with a best-effort wire-byte location on malformed input.
pub fn from_mtef_bytes_with_location(
    bytes: &[u8],
    config: &Config,
) -> std::result::Result<ConvertResult, LocatedError> {
    let (compact, info) = MtefReader::parse_bytes_with_info_located(bytes, config)
        .map_err(|error| error.in_format(Format::Mtef))?;
    finish_mtef(compact, info, config, bytes.len())
        .map_err(|error| LocatedError::new(error, Some(Format::Mtef)))
}

/// Parse binary MTEF data with custom configuration. See [`from_mtef_bytes`].
pub fn from_mtef_bytes_with(bytes: &[u8], config: &Config) -> Result<ConvertResult> {
    let (compact, info) = MtefReader::parse_bytes_with_info(bytes, config)?;
    finish_mtef(compact, info, config, bytes.len())
}

impl crate::reader::mtef::OleEquation {
    /// Read this equation, found by
    /// [`MtefReader::ole_equations`](crate::reader::mtef::MtefReader::ole_equations),
    /// as [`from_mtef_bytes_with`] reads a container holding only it: an
    /// OLE 1 object's buffer may end in leftovers, and
    /// [`MtefInfo::ole_stream`](crate::MtefInfo::ole_stream) names the
    /// stream.
    ///
    /// # Errors
    ///
    /// As [`from_mtef_bytes_with`].
    pub fn read(&self, config: &Config) -> Result<ConvertResult> {
        config.check_input_len(self.data.len())?;
        let (compact, info) = MtefReader::decode_ole_equation(self, config)
            .map_err(crate::error::LocatedError::into_error)?;
        finish_mtef(compact, info, config, self.data.len())
    }
}

/// Parse binary MTEF under a cooperative request control.
pub fn from_mtef_bytes_with_control(
    bytes: &[u8],
    config: &Config,
    control: &RequestControl,
) -> Result<ConvertResult> {
    control.run(|| from_mtef_bytes_with(bytes, config))
}

/// [`check_depth`] for a tree as `from`'s reader returned it under `config`.
/// The LaTeX reader checks the depth of the tree it parsed against the same
/// limit, and with colors kept returns that tree, so it is not walked again.
/// A controlled request charges each walk, and still walks it.
fn check_read_depth(compact: &mut CompactParseResult, from: Format, config: &Config) -> Result<()> {
    if from == Format::LaTeX && !config.ignore_color && !crate::error::request_controlled() {
        debug_assert!(check_depth(compact, config).is_ok());
        return Ok(());
    }
    check_depth(compact, config)
}

/// Settle the limits of a tree another reader than LaTeX's has read, as the
/// LaTeX reader settles them (see
/// [`settle_blank_limits`](crate::ast::normalize::settle_blank_limits)), so
/// the tree that is set draws what its writes draw.
fn settle_read_limits(compact: &mut CompactParseResult) {
    crate::ast::normalize::settle_blank_limits(&mut compact.expr.arena, compact.expr.roots);
}

/// Refuse trees deeper than [`Config::max_depth`] before handing them out.
/// (Every reader has applied [`Config::ignore_color`].)
fn check_depth(compact: &mut CompactParseResult, config: &Config) -> Result<()> {
    crate::ast::validate_trusted_depth(
        &compact.expr.arena,
        compact.expr.roots,
        config.effective_max_depth(),
    )?;
    #[cfg(debug_assertions)]
    crate::ast::debug_assert_public_check_accepts(
        &compact.expr.arena,
        compact.expr.roots,
        config.effective_max_depth(),
    );
    Ok(())
}

/// Apply the checks and normalization [`convert_with`] applies.
fn finish_mtef(
    mut compact: CompactParseResult,
    mtef: Option<MtefInfo>,
    config: &Config,
    input_bytes: usize,
) -> Result<ConvertResult> {
    check_depth(&mut compact, config)?;
    normalize_for(&mut compact.expr, Format::Mtef, Format::Mtef)?;
    // Builder writes reuse this check on the normalized expression held by the result.
    check_depth(&mut compact, config)?;
    Ok(ConvertResult {
        #[cfg(feature = "render")]
        svg_source: OnceLock::new(),
        #[cfg(feature = "render")]
        with_leading_scripts: OnceLock::new(),
        targets: Default::default(),
        compact: Arc::new(compact),
        config: config.for_input(input_bytes),
        input_bytes,
        mtef,
        from: Format::Mtef,
    })
}

/// Parse UnicodeMath input into a reusable conversion result.
pub fn from_unicode_math(input: &str) -> Result<ConvertResult> {
    from_unicode_math_with(input, &Config::default())
}

/// Parse UnicodeMath with custom configuration.
pub fn from_unicode_math_with(input: &str, config: &Config) -> Result<ConvertResult> {
    from_unicode_math_with_location(input, config).map_err(LocatedError::into_error)
}

/// Parse UnicodeMath under a cooperative request control.
pub fn from_unicode_math_with_control(
    input: &str,
    config: &Config,
    control: &RequestControl,
) -> Result<ConvertResult> {
    control.run(|| from_unicode_math_with(input, config))
}

/// `options` with the format a format-named method writes, whatever
/// `options.format` says.
#[cfg(feature = "raster")]
fn with_format(
    options: &crate::render::raster::RasterOptions,
    format: crate::ImageFormat,
) -> std::borrow::Cow<'_, crate::render::raster::RasterOptions> {
    if options.format == format {
        std::borrow::Cow::Borrowed(options)
    } else {
        let mut options = options.clone();
        options.format = format;
        std::borrow::Cow::Owned(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writer::Writer;

    // === convert() one-liner API ===

    #[test]
    fn latex_to_mathml() {
        let result = convert("x^2", Format::LaTeX, Format::MathML).unwrap();
        assert!(result.contains("<math"));
        assert!(result.contains("</math>"));
    }

    #[test]
    fn latex_to_omml() {
        let result = convert("x^2", Format::LaTeX, Format::Omml).unwrap();
        assert!(result.contains("<m:oMath"));
    }

    #[test]
    fn latex_to_unicode_math() {
        let result = convert("x^2", Format::LaTeX, Format::UnicodeMath).unwrap();
        assert!(!result.is_empty());
    }

    #[test]
    fn latex_to_latex_identity() {
        let result = convert("x", Format::LaTeX, Format::LaTeX).unwrap();
        assert!(result.contains("x"));
    }

    #[test]
    fn one_shot_diagnostics_match_plain_output() {
        for to in [
            Format::LaTeX,
            Format::MathML,
            Format::Omml,
            Format::Mtef,
            Format::UnicodeMath,
        ] {
            let plain = convert(r"{}_1^2X", Format::LaTeX, to).unwrap();
            let (diagnostic, _) = convert_with_diagnostics(r"{}_1^2X", Format::LaTeX, to).unwrap();
            assert_eq!(diagnostic, plain, "target {to:?}");
        }
    }

    #[test]
    fn one_shot_diagnostics_combine_reader_and_writer_phases() {
        let config = Config::default().with_strictness(crate::error::Strictness::Lenient);
        let plain = convert_with(
            r"\unknowncommand\colorbox{red}{x}",
            Format::LaTeX,
            Format::UnicodeMath,
            &config,
        )
        .unwrap();
        let (diagnostic, diagnostics) = convert_with_config_and_diagnostics(
            r"\unknowncommand\colorbox{red}{x}",
            Format::LaTeX,
            Format::UnicodeMath,
            &config,
        )
        .unwrap();
        assert_eq!(diagnostic, plain);
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("undefined")),
            "reader diagnostics: {diagnostics:?}"
        );
        assert!(
            diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("color")),
            "writer diagnostics: {diagnostics:?}"
        );

        let (_, unicode_losses) =
            convert_with_diagnostics(r"\colorbox{red}{x}", Format::LaTeX, Format::UnicodeMath)
                .unwrap();
        assert_eq!(
            unicode_losses
                .iter()
                .filter(|diagnostic| diagnostic.message.contains("box"))
                .count(),
            1,
            "duplicate UnicodeMath loss: {unicode_losses:?}"
        );
    }

    #[test]
    fn one_shot_diagnostics_use_default_config() {
        let (default_output, default_diagnostics) =
            convert_with_diagnostics(r"\color{red}{x}", Format::LaTeX, Format::Omml).unwrap();
        let (configured_output, configured_diagnostics) = convert_with_config_and_diagnostics(
            r"\color{red}{x}",
            Format::LaTeX,
            Format::Omml,
            &Config::default(),
        )
        .unwrap();
        assert_eq!(default_output, configured_output);
        assert_eq!(default_diagnostics.len(), configured_diagnostics.len());
        assert!(
            default_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("host run properties"))
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn latex_to_svg() {
        let result = convert("x^2", Format::LaTeX, Format::Svg).unwrap();
        assert!(result.starts_with("<svg"));
        assert!(result.ends_with("</svg>"));
    }

    #[cfg(feature = "render")]
    #[test]
    fn svg_is_output_only() {
        let result = convert("<svg></svg>", Format::Svg, Format::LaTeX);
        assert!(result.is_err(), "SVG should not be parseable");
    }

    #[test]
    fn mathml_to_latex() {
        let mathml = "<math><mi>x</mi></math>";
        let result = convert(mathml, Format::MathML, Format::LaTeX).unwrap();
        assert!(result.contains("x"));
    }

    // === from_* builder API ===

    #[test]
    fn from_latex_builder() {
        let result = from_latex("x^2").unwrap();
        let mathml = result.to_mathml().unwrap();
        assert!(mathml.contains("<math"));
        let latex = result.to_latex().unwrap();
        assert!(!latex.is_empty());
    }

    #[test]
    fn from_latex_multiple_outputs() {
        let result = from_latex("\\frac{1}{2}").unwrap();
        let mathml = result.to_mathml().unwrap();
        let omml = result.to_omml().unwrap();
        let umath = result.to_unicode_math().unwrap();
        assert!(mathml.contains("<mfrac"));
        assert!(omml.contains("<m:f>"));
        assert!(!umath.is_empty());
    }

    #[test]
    fn from_mathml_builder() {
        let result = from_mathml("<math><mn>42</mn></math>").unwrap();
        let latex = result.to_latex().unwrap();
        assert!(latex.contains("42"));
    }

    #[cfg(feature = "render")]
    #[test]
    fn public_span_mutations_keep_physical_slots_across_all_routes() {
        use crate::ast::{ColumnAlign, MathExpr, MathNode};
        use crate::{CompactNode, StrId};

        fn assert_routes(compact: &CompactExpr, heap: &MathExpr, cells: usize) {
            let config = Config::default();
            let heap_compact = CompactExpr::from_math_expr(heap).unwrap();
            assert_eq!(
                LatexWriter::write_compact(compact, &config).unwrap(),
                LatexWriter::write(heap, &config).unwrap()
            );
            assert_eq!(
                MathmlWriter::write_compact(compact, &config).unwrap(),
                MathmlWriter::write(heap, &config).unwrap()
            );
            assert_eq!(
                UnicodeMathWriter::write_compact(compact, &config).unwrap(),
                UnicodeMathWriter::write(heap, &config).unwrap()
            );
            assert_eq!(
                OmmlWriter::write_compact(compact, &config).unwrap(),
                OmmlWriter::write(heap, &config).unwrap()
            );
            assert_eq!(
                crate::render::render_to_svg_text_compact(
                    compact,
                    &crate::render::RenderOptions::default()
                )
                .unwrap(),
                crate::render::render_to_svg_text(heap, &crate::render::RenderOptions::default())
                    .unwrap()
            );
            for version in [
                crate::reader::mtef::MtefVersion::V3,
                crate::reader::mtef::MtefVersion::V5,
            ] {
                let options = MtefWriteOptions::new(version);
                let compact_bytes = MtefWriter::write_bytes(compact, &config, &options).unwrap();
                let heap_bytes = MtefWriter::write_bytes(&heap_compact, &config, &options).unwrap();
                assert_eq!(compact_bytes, heap_bytes);
                let back = from_mtef_bytes(&compact_bytes).unwrap();
                assert_eq!(back.to_mathml().unwrap().matches("<mtd").count(), cells);
            }
        }

        let source = from_latex(r"\begin{array}{lll}\multicolumn{2}{r}{7}&9\end{array}").unwrap();
        let mut shrunk = source.compact_expr().clone();
        let root = shrunk.arena.children(shrunk.roots)[0];
        let cell = match *shrunk.arena.node(root) {
            CompactNode::Array { cells, .. } => shrunk.arena.children(cells)[0],
            _ => panic!("expected array"),
        };
        let CompactNode::SpannedCell {
            alignment, content, ..
        } = *shrunk.arena.node(cell)
        else {
            panic!("expected span")
        };
        *shrunk.arena.node_mut_in_place(cell) = CompactNode::SpannedCell {
            alignment,
            span: 1,
            left_boundaries: StrId::EMPTY,
            right_boundaries: StrId::EMPTY,
            content,
        };
        let shrunk_heap = shrunk.to_math_expr().unwrap();
        let rows = match &shrunk_heap.nodes[0] {
            MathNode::Array { rows, .. } | MathNode::NativeArray { rows, .. } => rows,
            _ => panic!("expected heap array"),
        };
        assert_eq!(rows[0].len(), 3);
        assert!(matches!(&rows[0][1][..], []));
        assert!(matches!(&rows[0][2][..], [MathNode::Number(value)] if value == "9"));
        assert_routes(&shrunk, &shrunk_heap, 3);

        let content_span = shrunk.arena.push_children(&[content]).unwrap();
        *shrunk.arena.node_mut_in_place(cell) = CompactNode::Row(content_span);
        let ordinary_heap = shrunk.to_math_expr().unwrap();
        assert_routes(&shrunk, &ordinary_heap, 3);
        assert!(
            LatexWriter::write_compact(&shrunk, &Config::default())
                .unwrap()
                .contains("7 &  & 9")
        );

        let partial = MathExpr::inline(vec![MathNode::Array {
            columns: vec![ColumnAlign::Left; 3],
            rows: vec![
                vec![
                    vec![MathNode::Identifier("a".into())],
                    vec![MathNode::Identifier("b".into())],
                    vec![MathNode::Identifier("c".into())],
                ],
                vec![vec![MathNode::SpannedCell {
                    alignment: ColumnAlign::Left,
                    span: 1,
                    left_boundaries: Vec::new(),
                    right_boundaries: Vec::new(),
                    content: Box::new(MathNode::Identifier("7".into())),
                }]],
            ],
            arraystretch: None,
            add_jot: false,
        }]);
        let mut partial_compact = CompactExpr::from_math_expr(&partial).unwrap();
        let root = partial_compact.arena.children(partial_compact.roots)[0];
        let cell = match *partial_compact.arena.node(root) {
            CompactNode::Array {
                cells, num_cols, ..
            } => partial_compact.arena.children(cells)[num_cols as usize],
            _ => panic!("expected array"),
        };
        let CompactNode::SpannedCell {
            alignment, content, ..
        } = *partial_compact.arena.node(cell)
        else {
            panic!("expected span")
        };
        *partial_compact.arena.node_mut_in_place(cell) = CompactNode::SpannedCell {
            alignment,
            span: 3,
            left_boundaries: StrId::EMPTY,
            right_boundaries: StrId::EMPTY,
            content,
        };
        let partial_heap = partial_compact.to_math_expr().unwrap();
        let rows = match &partial_heap.nodes[0] {
            MathNode::Array { rows, .. } | MathNode::NativeArray { rows, .. } => rows,
            _ => panic!("expected heap array"),
        };
        assert!(matches!(
            &rows[1][0][..],
            [MathNode::SpannedCell { span: 3, .. }]
        ));
        let partial_mathml =
            MathmlWriter::write_compact(&partial_compact, &Config::default()).unwrap();
        assert!(partial_mathml.contains(r#"columnspan="3""#));
        assert_routes(&partial_compact, &partial_heap, 6);

        let contradictory_source =
            from_latex(r"\begin{array}{ll}\multicolumn{1}{r}{7}&9\end{array}").unwrap();
        let mut contradictory = contradictory_source.compact_expr().clone();
        let root = contradictory.arena.children(contradictory.roots)[0];
        let cell = match *contradictory.arena.node(root) {
            CompactNode::Array { cells, .. } => contradictory.arena.children(cells)[0],
            _ => panic!("expected array"),
        };
        let (alignment, content) = match *contradictory.arena.node(cell) {
            CompactNode::AlignedCell { alignment, content }
            | CompactNode::SpannedCell {
                alignment, content, ..
            } => (alignment, content),
            _ => panic!("expected span wrapper"),
        };
        *contradictory.arena.node_mut_in_place(cell) = CompactNode::SpannedCell {
            alignment,
            span: 2,
            left_boundaries: StrId::EMPTY,
            right_boundaries: StrId::EMPTY,
            content,
        };
        let contradictory_heap = contradictory.to_math_expr().unwrap();
        let rows = match &contradictory_heap.nodes[0] {
            MathNode::Array { rows, .. } | MathNode::NativeArray { rows, .. } => rows,
            _ => panic!("expected heap array"),
        };
        assert!(
            matches!(&rows[0][0][..], [MathNode::SpannedCell { span: 1, .. }]),
            "{rows:?}"
        );
        let contradictory_latex =
            LatexWriter::write_compact(&contradictory, &Config::default()).unwrap();
        assert!(contradictory_latex.contains(r"\multicolumn{1}"));
        assert!(!contradictory_latex.contains(r"\multicolumn{2}"));
        assert_routes(&contradictory, &contradictory_heap, 2);

        // A public caller can construct a compact grid whose final row is
        // short. The layout path must retain that row and cap its span to the
        // actual available slots.
        let mut arena = crate::AstArena::new();
        let columns: Vec<_> = (0..3)
            .map(|_| arena.push_node(CompactNode::ColAlign(ColumnAlign::Left)))
            .collect();
        let col_aligns = arena.push_children(&columns).unwrap();
        let mut identifier = |value: &str| {
            let sid = arena.push_str(value);
            arena.push_node(CompactNode::Identifier(sid))
        };
        let a = identifier("a");
        let b = identifier("b");
        let c = identifier("c");
        let seven = identifier("7");
        let span = arena.push_node(CompactNode::SpannedCell {
            alignment: ColumnAlign::Left,
            span: 3,
            left_boundaries: StrId::EMPTY,
            right_boundaries: StrId::EMPTY,
            content: seven,
        });
        let cells = arena.push_children(&[a, b, c, span]).unwrap();
        let root = arena.push_node(CompactNode::Array {
            col_aligns,
            cells,
            num_cols: 3,
            arraystretch_pct: 100,
            add_jot: false,
            array_style: false,
            col_seps: 0,
            row_seps: 0,
        });
        let roots = arena.push_children(&[root]).unwrap();
        let partial_compact = CompactExpr::new(arena, roots, crate::ast::DisplayStyle::Inline);
        let partial_heap = partial_compact.to_math_expr().unwrap();
        let rows = match &partial_heap.nodes[0] {
            MathNode::Array { rows, .. } | MathNode::NativeArray { rows, .. } => rows,
            _ => panic!("expected heap array"),
        };
        assert!(matches!(
            &rows[1][0][..],
            [MathNode::SpannedCell { span: 1, .. }]
        ));
        assert_routes(&partial_compact, &partial_heap, 6);
    }

    #[test]
    fn unicode_math_projects_a_spanning_cell_to_its_logical_columns() {
        use crate::ast::{ColumnAlign, MathExpr, MathNode};
        let cell = MathNode::SpannedCell {
            alignment: ColumnAlign::Center,
            span: 2,
            left_boundaries: vec![],
            right_boundaries: vec![],
            content: Box::new(MathNode::Number("7".into())),
        };
        let expr = MathExpr::inline(vec![MathNode::Array {
            columns: vec![ColumnAlign::Center; 4],
            rows: vec![
                vec![
                    vec![MathNode::Number("1".into())],
                    vec![cell],
                    vec![MathNode::Number("9".into())],
                ],
                vec![vec![MathNode::Number("2".into())]],
                vec![],
            ],
            arraystretch: None,
            add_jot: false,
        }]);
        let cfg = Config::default();
        let heap = UnicodeMathWriter::write(&expr, &cfg).unwrap();
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        assert_eq!(heap, "■(1&7&&9@2&&&@&&&)");
        assert_eq!(
            heap,
            UnicodeMathWriter::write_compact(&compact, &cfg).unwrap()
        );
    }

    #[test]
    fn omml_column_properties_retain_unanimous_cell_overrides() {
        for (src, aligned_cells, loses_alignment) in [
            (
                r"\begin{array}{ll}\multicolumn{1}{r}{a}&1\\\multicolumn{1}{r}{bb}&2\end{array}",
                2,
                false,
            ),
            (
                r"\begin{array}{ll}\multicolumn{1}{r}{a}&1\\b&2\end{array}",
                0,
                true,
            ),
        ] {
            let (omml, diags) = from_latex(src).unwrap().to_omml_with_diagnostics().unwrap();
            let readback = from_omml(&omml).unwrap().to_mathml().unwrap();
            assert_eq!(
                readback.matches(r#"columnalign="right""#).count(),
                aligned_cells,
                "{readback}"
            );
            assert_eq!(
                diags.iter().any(|d| d.message.contains("cell alignment")),
                loses_alignment,
                "{diags:?}"
            );
        }
    }

    #[test]
    fn mtef_uses_an_effective_alignment_when_every_cell_agrees() {
        let source = r"\begin{array}{lc}\multicolumn{1}{r}{a}&\multicolumn{1}{r}{1}\\\multicolumn{1}{r}{bb}&\multicolumn{1}{r}{2}\end{array}";
        for v in [crate::MtefVersion::V3, crate::MtefVersion::V5] {
            let (bytes, diags) = from_latex(source)
                .unwrap()
                .to_mtef_bytes_with_diagnostics(&MtefWriteOptions::new(v))
                .unwrap();
            assert!(
                !diags.iter().any(|d| d.message.contains("alignment")),
                "{diags:?}"
            );
            let xml = from_mtef_bytes(&bytes).unwrap().to_mathml().unwrap();
            assert_eq!(xml.matches(r#"columnalign="right""#).count(), 4, "{xml}");
        }
    }

    #[test]
    fn spanned_cell_interchange_reports_only_unrepresentable_table_metadata() {
        use crate::ast::{ColumnAlign, MathExpr, MathNode, SpanBoundary};

        let expr = MathExpr::inline(vec![MathNode::Array {
            columns: vec![
                ColumnAlign::Left,
                ColumnAlign::Left,
                ColumnAlign::Left,
                ColumnAlign::Left,
            ],
            rows: vec![vec![
                vec![MathNode::Identifier("a".into())],
                vec![MathNode::SpannedCell {
                    alignment: ColumnAlign::Right,
                    span: 2,
                    left_boundaries: vec![SpanBoundary::SuppressGlue, SpanBoundary::Rule],
                    right_boundaries: vec![SpanBoundary::Rule, SpanBoundary::SuppressGlue],
                    content: Box::new(MathNode::Identifier("LONG".into())),
                }],
                vec![MathNode::Identifier("z".into())],
            ]],
            arraystretch: None,
            add_jot: false,
        }]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let config = Config::default();

        let (omml, omml_diagnostics) =
            OmmlWriter::write_compact_with_diagnostics(&compact, &config).unwrap();
        assert!(
            omml_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("cell-span construct"))
        );
        assert!(
            omml_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("boundary material"))
        );

        let (mtef5, mtef5_diagnostics) = MtefWriter::write_bytes_with_diagnostics(
            &compact,
            &config,
            &MtefWriteOptions::default(),
        )
        .unwrap();
        assert!(
            mtef5_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("cell-span construct"))
        );
        assert!(
            mtef5_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("boundary")
                    || diagnostic.message.contains("padding"))
        );

        let (mtef3, mtef3_diagnostics) = MtefWriter::write_bytes_with_diagnostics(
            &compact,
            &config,
            &MtefWriteOptions::new(crate::reader::mtef::MtefVersion::V3),
        )
        .unwrap();
        assert!(
            mtef3_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("cell-span construct"))
        );
        assert!(
            mtef3_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("boundary")
                    || diagnostic.message.contains("padding"))
        );

        let (unicode, unicode_diagnostics) =
            UnicodeMathWriter::write_compact_with_diagnostics(&compact, &config).unwrap();
        assert!(
            unicode_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("separate matrix entries"))
        );
        assert!(
            unicode_diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("boundary material"))
        );

        let omml_back = from_omml(&omml).unwrap().to_mathml().unwrap();
        let mtef5_back = from_mtef_bytes(&mtef5).unwrap().to_mathml().unwrap();
        let mtef3_back = from_mtef_bytes(&mtef3).unwrap().to_mathml().unwrap();
        let unicode_back = from_unicode_math(&unicode).unwrap().to_mathml().unwrap();
        for output in [omml_back, mtef5_back, mtef3_back, unicode_back] {
            let long = output.contains(">LONG</")
                || ["L", "O", "N", "G"]
                    .into_iter()
                    .all(|part| output.contains(&format!(">{part}</")));
            assert!(
                output.contains(">a</") && long && output.contains(">z</"),
                "{output}"
            );
            assert!(!output.contains("columnspan"));
        }

        let standalone = MathExpr::inline(vec![MathNode::SpannedCell {
            alignment: ColumnAlign::Right,
            span: 2,
            left_boundaries: vec![SpanBoundary::Rule],
            right_boundaries: vec![SpanBoundary::SuppressGlue],
            content: Box::new(MathNode::Identifier("x".into())),
        }]);
        let mixed = MathExpr::inline(vec![MathNode::Row(vec![
            MathNode::SpannedCell {
                alignment: ColumnAlign::Right,
                span: 2,
                left_boundaries: Vec::new(),
                right_boundaries: Vec::new(),
                content: Box::new(MathNode::Identifier("x".into())),
            },
            MathNode::Identifier("y".into()),
        ])]);
        for value in [standalone, mixed] {
            let compact = CompactExpr::from_math_expr(&value).unwrap();
            assert!(
                OmmlWriter::write_compact_with_diagnostics(&compact, &config)
                    .unwrap()
                    .1
                    .is_empty()
            );
            assert!(
                MtefWriter::write_compact_with_diagnostics(&compact, &config)
                    .unwrap()
                    .1
                    .is_empty()
            );
            assert!(
                UnicodeMathWriter::write_compact_with_diagnostics(&compact, &config)
                    .unwrap()
                    .1
                    .is_empty()
            );
        }

        let control = MathExpr::inline(vec![MathNode::Array {
            columns: vec![ColumnAlign::Left, ColumnAlign::Left],
            rows: vec![vec![
                vec![MathNode::Identifier("a".into())],
                vec![MathNode::Identifier("b".into())],
            ]],
            arraystretch: None,
            add_jot: false,
        }]);
        let compact = CompactExpr::from_math_expr(&control).unwrap();
        assert!(
            OmmlWriter::write_compact_with_diagnostics(&compact, &config)
                .unwrap()
                .1
                .is_empty()
        );
        assert!(
            MtefWriter::write_compact_with_diagnostics(&compact, &config)
                .unwrap()
                .1
                .is_empty()
        );
        assert!(
            UnicodeMathWriter::write_compact_with_diagnostics(&compact, &config)
                .unwrap()
                .1
                .iter()
                .any(|diagnostic| diagnostic.message.contains("centers table columns"))
        );
    }

    #[test]
    fn mtef_preserves_uniform_cell_rules_for_v3_and_v5() {
        let source =
            r"\begin{array}{ll}\multicolumn{1}{|l|}{a}&b\\\multicolumn{1}{|l|}{c}&d\end{array}";
        let result = from_latex(source).unwrap();
        for version in [
            crate::reader::mtef::MtefVersion::V5,
            crate::reader::mtef::MtefVersion::V3,
        ] {
            let (bytes, diagnostics) = result
                .to_mtef_bytes_with_diagnostics(&MtefWriteOptions::new(version))
                .unwrap();
            assert!(diagnostics.is_empty(), "{diagnostics:?}");
            let back = from_mtef_bytes(&bytes).unwrap();
            let latex = back.to_latex().unwrap();
            assert!(latex.contains("{|l|l}"), "{latex}");
            assert!(
                latex.contains("a")
                    && latex.contains("b")
                    && latex.contains("c")
                    && latex.contains("d")
            );
            assert!(back.diagnostics().is_empty(), "{:?}", back.diagnostics());
        }
    }

    #[test]
    fn mtef_reports_nonuniform_double_and_trimmed_cell_rules() {
        for (source, expected) in [
            (
                r"\begin{array}{ll}\multicolumn{1}{|l|}{a}&b\\c&d\end{array}",
                "row-varying cell rules",
            ),
            (
                r"\begin{array}{ll}\multicolumn{1}{||l||}{a}&b\\\multicolumn{1}{||l||}{c}&d\end{array}",
                "repeated cell rules",
            ),
            (
                r"\begin{array}{ll}\multicolumn{1}{@{}l@{}}{a}&b\\\multicolumn{1}{@{}l@{}}{c}&d\end{array}",
                "glue suppression",
            ),
        ] {
            let result = from_latex(source).unwrap();
            let (_, diagnostics) = result.to_mtef_with_diagnostics().unwrap();
            assert!(
                diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains(expected)),
                "{source}: {diagnostics:?}"
            );
        }

        let nested = from_latex(
            r"\begin{array}{l}\begin{array}{l}\multicolumn{1}{|l|}{a}\\\multicolumn{1}{|l|}{b}\end{array}\end{array}",
        ).unwrap();
        for version in [crate::MtefVersion::V3, crate::MtefVersion::V5] {
            let (bytes, diagnostics) = nested
                .to_mtef_bytes_with_diagnostics(&MtefWriteOptions::new(version))
                .unwrap();
            assert!(
                !diagnostics
                    .iter()
                    .any(|d| d.message.contains("boundary material")),
                "{diagnostics:?}"
            );
            let tex = from_mtef_bytes(&bytes).unwrap().to_latex().unwrap();
            assert!(tex.contains(r"\begin{array}{|l|}"), "{tex}");
        }
    }

    #[test]
    fn authored_cell_alignment_reports_loss_in_other_table_formats() {
        let source = r#"<math><mtable columnalign="left left"><mtr><mtd><mi>a</mi></mtd><mtd><mi>b</mi></mtd></mtr><mtr columnalign="right center"><mtd><mi>LONG</mi></mtd><mtd><mi>c</mi></mtd></mtr></mtable></math>"#;
        let result = from_mathml(source).unwrap();

        let (_, omml) = result.to_omml_with_diagnostics().unwrap();
        assert!(
            omml.iter()
                .any(|diagnostic| diagnostic.message.contains("cell alignment"))
        );

        let (_, mtef) = result.to_mtef_with_diagnostics().unwrap();
        assert!(mtef.iter().any(|diagnostic| {
            diagnostic
                .message
                .contains("MTEF exports one matrix alignment")
        }));

        let (_, unicode_math) = result.to_unicode_math_with_diagnostics().unwrap();
        assert!(
            unicode_math
                .iter()
                .any(|diagnostic| diagnostic.message.contains("table columns"))
        );

        let uniform = from_mathml(
            r#"<math><mtable columnalign="left"><mtr><mtd><mi>a</mi></mtd></mtr></mtable></math>"#,
        )
        .unwrap();
        assert!(uniform.to_omml_with_diagnostics().unwrap().1.is_empty());
        assert!(uniform.to_mtef_with_diagnostics().unwrap().1.is_empty());
        assert!(
            uniform
                .to_unicode_math_with_diagnostics()
                .unwrap()
                .1
                .iter()
                .any(|diagnostic| diagnostic.message.contains("centers table columns"))
        );
        let unicode_back = from_unicode_math(&uniform.to_unicode_math().unwrap())
            .unwrap()
            .to_mathml()
            .unwrap();
        assert!(unicode_back.contains(r#"columnalign="center""#));
    }

    #[test]
    fn alignment_diagnostics_require_a_whole_cell_and_actual_loss() {
        use crate::ast::{ColumnAlign, MathExpr, MathNode};

        let standalone = MathExpr::inline(vec![MathNode::AlignedCell {
            alignment: ColumnAlign::Right,
            content: Box::new(MathNode::Identifier("x".into())),
        }]);
        let mixed = MathExpr::inline(vec![MathNode::Row(vec![
            MathNode::AlignedCell {
                alignment: ColumnAlign::Right,
                content: Box::new(MathNode::Identifier("x".into())),
            },
            MathNode::Identifier("y".into()),
        ])]);
        for expr in [standalone, mixed] {
            let compact = CompactExpr::from_math_expr(&expr).unwrap();
            assert!(
                OmmlWriter::write_compact_with_diagnostics(&compact, &Config::default())
                    .unwrap()
                    .1
                    .is_empty()
            );
            assert!(
                MtefWriter::write_compact_with_diagnostics(&compact, &Config::default())
                    .unwrap()
                    .1
                    .is_empty()
            );
            assert!(
                UnicodeMathWriter::write_compact_with_diagnostics(&compact, &Config::default())
                    .unwrap()
                    .1
                    .is_empty()
            );
        }

        let omml_redundant = MathExpr::inline(vec![MathNode::Array {
            columns: vec![ColumnAlign::Right],
            rows: vec![vec![vec![MathNode::AlignedCell {
                alignment: ColumnAlign::Right,
                content: Box::new(MathNode::Identifier("x".into())),
            }]]],
            arraystretch: None,
            add_jot: false,
        }]);
        let unicode_redundant = MathExpr::inline(vec![MathNode::Array {
            columns: vec![ColumnAlign::Center],
            rows: vec![vec![vec![MathNode::AlignedCell {
                alignment: ColumnAlign::Center,
                content: Box::new(MathNode::Identifier("x".into())),
            }]]],
            arraystretch: None,
            add_jot: false,
        }]);
        let compact = CompactExpr::from_math_expr(&omml_redundant).unwrap();
        assert!(
            OmmlWriter::write_compact_with_diagnostics(&compact, &Config::default())
                .unwrap()
                .1
                .is_empty()
        );
        assert!(
            MtefWriter::write_compact_with_diagnostics(&compact, &Config::default())
                .unwrap()
                .1
                .is_empty()
        );
        let compact = CompactExpr::from_math_expr(&unicode_redundant).unwrap();
        assert!(
            UnicodeMathWriter::write_compact_with_diagnostics(&compact, &Config::default())
                .unwrap()
                .1
                .is_empty()
        );
    }

    #[test]
    fn nested_authored_cell_content_survives_lossy_table_formats() {
        let source = r#"<math><mtable columnalign="left"><mtr><mtd><mi>a</mi></mtd></mtr><mtr><mtd columnalign="right"><mtable><mtr><mtd><mi>x</mi></mtd><mtd><mi>y</mi></mtd></mtr></mtable></mtd></mtr></mtable></math>"#;
        let result = from_mathml(source).unwrap();

        let omml = result.to_omml().unwrap();
        let omml_back = from_omml(&omml).unwrap().to_mathml().unwrap();
        assert!(omml_back.contains(">x<") && omml_back.contains(">y<"));

        let mtef = result.to_mtef_bytes(&MtefWriteOptions::default()).unwrap();
        let mtef_back = from_mtef_bytes(&mtef).unwrap().to_mathml().unwrap();
        assert!(mtef_back.contains(">x<") && mtef_back.contains(">y<"));

        let unicode = result.to_unicode_math().unwrap();
        let unicode_back = from_unicode_math(&unicode).unwrap().to_mathml().unwrap();
        assert!(unicode_back.contains(">x<") && unicode_back.contains(">y<"));
    }

    #[test]
    fn from_latex_expr_access() {
        let result = from_latex("x").unwrap();
        let expr = result.expr();
        assert!(!expr.nodes.is_empty());
    }

    #[test]
    fn from_latex_into_expr() {
        let result = from_latex("x").unwrap();
        let expr = result.into_expr();
        assert!(!expr.nodes.is_empty());
    }

    #[cfg(feature = "render")]
    #[test]
    fn builder_to_svg() {
        let result = from_latex("x^2").unwrap();
        let svg = result.to_svg().unwrap();
        assert!(svg.starts_with("<svg"));
    }

    #[cfg(feature = "render")]
    #[test]
    fn builder_to_svg_with_diagnostics_reports_missing_glyphs() {
        let result = from_latex(r"\text{中}").unwrap();
        let (svg, diagnostics) = result.to_svg_with_diagnostics().unwrap();
        assert!(svg.starts_with("<svg"));
        assert!(
            diagnostics.iter().any(|d| d.message.contains("U+4E2D")),
            "{diagnostics:?}"
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn builder_to_svg_with_options() {
        let result = from_latex("x").unwrap();
        let options = crate::render::RenderOptions {
            font_size_px: 24.0,
            ..crate::render::RenderOptions::default()
        };
        let svg = result.to_svg_with(&options).unwrap();
        assert!(svg.starts_with("<svg"));
    }

    // === with_config variants ===

    #[test]
    fn convert_with_custom_config() {
        let config = Config::default();
        let result = convert_with("x", Format::LaTeX, Format::MathML, &config).unwrap();
        assert!(result.contains("<math"));
    }

    #[test]
    fn from_latex_with_config() {
        let config = Config::default();
        let result = from_latex_with("x", &config).unwrap();
        let latex = result.to_latex_with(&config).unwrap();
        assert!(latex.contains("x"));
    }

    // === Error cases ===

    #[test]
    fn invalid_latex_errors() {
        // Unmatched brace
        let result = convert("{", Format::LaTeX, Format::MathML);
        // This may or may not error depending on parser leniency,
        // but shouldn't panic
        let _ = result;
    }

    #[test]
    fn invalid_mathml_errors() {
        let result = convert("not xml at all<<<", Format::MathML, Format::LaTeX);
        assert!(result.is_err());
    }

    #[test]
    fn empty_input() {
        let result = convert("", Format::LaTeX, Format::MathML).unwrap();
        assert!(result.contains("<math"));
    }

    #[test]
    fn oversized_input_is_rejected() {
        let config = Config {
            max_input_bytes: Some(1024),
            ..Config::default()
        };
        let big = "x".repeat(2048);
        let result = convert_with(&big, Format::LaTeX, Format::MathML, &config);
        assert!(matches!(
            result,
            Err(crate::error::Error::InputTooLarge { .. })
        ));
    }

    #[test]
    fn input_limit_can_be_disabled() {
        // The same input that a small explicit limit rejects is accepted when
        // the limit is disabled (None).
        let input = "x + y + z".repeat(64); // ~576 bytes
        let rejected = convert_with(
            &input,
            Format::LaTeX,
            Format::MathML,
            &Config {
                max_input_bytes: Some(64),
                ..Config::default()
            },
        );
        assert!(matches!(
            rejected,
            Err(crate::error::Error::InputTooLarge { .. })
        ));
        let accepted = convert_with(
            &input,
            Format::LaTeX,
            Format::MathML,
            &Config {
                max_input_bytes: None,
                ..Config::default()
            },
        );
        assert!(accepted.is_ok(), "None limit should accept the same input");
    }

    #[test]
    fn from_latex_respects_input_limit() {
        let config = Config {
            max_input_bytes: Some(8),
            ..Config::default()
        };
        let result = from_latex_with("x + y + z + w", &config);
        assert!(matches!(
            result,
            Err(crate::error::Error::InputTooLarge { .. })
        ));
    }

    #[cfg(feature = "render")]
    #[test]
    fn colorbox_renders_with_fill() {
        let result = from_latex(r"\colorbox{teal}{B}").unwrap();
        let svg = result.to_svg().unwrap();
        assert!(
            svg.contains(r#"fill="teal""#),
            "colorbox SVG should contain fill=teal, got: {svg}"
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn fcolorbox_renders_with_fill_and_border() {
        let result = from_latex(r"\fcolorbox{blue}{red}{C}").unwrap();
        let svg = result.to_svg().unwrap();
        assert!(
            svg.contains(r#"fill="red""#),
            "fcolorbox SVG should contain fill=red, got: {svg}"
        );
        assert!(
            svg.contains(r#"stroke="blue""#),
            "fcolorbox SVG should contain stroke=blue, got: {svg}"
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn color_switch_colors_rest_of_group() {
        // \color is a switch: it should colorize the following content.
        let result = from_latex(r"\color{red} x + y").unwrap();
        let svg = result.to_svg().unwrap();
        assert!(
            svg.contains(r#"fill="red""#),
            "\\color should colorize following content, got: {svg}"
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn definecolor_resolves_to_hex() {
        let result = from_latex(r"\definecolor{myc}{rgb}{1,0,0}\color{myc}A").unwrap();
        let svg = result.to_svg().unwrap();
        assert!(
            svg.contains(r##"fill="#ff0000""##),
            "\\definecolor rgb 1,0,0 should resolve to #ff0000, got: {svg}"
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn color_model_html_arg() {
        let result = from_latex(r"\color[HTML]{00FF00}B").unwrap();
        let svg = result.to_svg().unwrap();
        assert!(
            svg.contains(r##"fill="#00ff00""##),
            "\\color[HTML]{{00FF00}} should resolve to #00ff00, got: {svg}"
        );
    }

    #[cfg(feature = "render")]
    #[test]
    fn xcolor_mixing_expression() {
        let result = from_latex(r"\textcolor{red!50!blue}{M}").unwrap();
        let svg = result.to_svg().unwrap();
        assert!(
            svg.contains(r##"fill="#800080""##),
            "red!50!blue should resolve to #800080, got: {svg}"
        );
        let mml = from_latex(r"\textcolor{red!50!blue}{M}")
            .unwrap()
            .to_mathml()
            .unwrap();
        assert!(
            mml.contains(r##"mathcolor="#800080""##),
            "MathML should carry resolved mathcolor, got: {mml}"
        );
    }
}
