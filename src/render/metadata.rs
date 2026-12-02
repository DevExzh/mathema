//! Accessible SVG metadata shared by direct and prepared renders.
use super::{SvgLimits, SvgOptions, emit, reject_if_cancelled};
use crate::ast::compact::CompactExpr;
use crate::error::{CompactParseResult, Result};
use crate::writer::xml_chars;
use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

#[derive(Debug)]
enum Input {
    Latex(Box<str>),
    Parsed(Arc<CompactParseResult>),
    Compact(Arc<CompactExpr>),
}

/// Keep the inputs until an SVG actually requests source metadata. A prepared
/// render can outlive its converter, including when its first output is a PNG.
#[derive(Debug)]
pub(crate) struct SvgSource {
    input: Input,
    tex: OnceLock<Box<str>>,
    default: OnceLock<Arc<SvgMetadata>>,
}

impl SvgSource {
    fn new(input: Input) -> Arc<Self> {
        Arc::new(Self {
            input,
            tex: OnceLock::new(),
            default: OnceLock::new(),
        })
    }

    pub(crate) fn latex(input: &str) -> Arc<Self> {
        Self::new(Input::Latex(input.into()))
    }

    pub(crate) fn compact(expr: Arc<CompactExpr>) -> Arc<Self> {
        Self::new(Input::Compact(expr))
    }

    pub(crate) fn parsed(parsed: Arc<CompactParseResult>) -> Arc<Self> {
        Self::new(Input::Parsed(parsed))
    }

    fn tex(&self, limits: &SvgLimits) -> Result<&str> {
        if let Some(tex) = self.tex.get() {
            return Ok(tex);
        }
        let written = match &self.input {
            Input::Latex(input) => match crate::latex::preprocess::source_without_comments(input) {
                Cow::Borrowed(text) => return Ok(text),
                Cow::Owned(text) => text,
            },
            Input::Parsed(parsed) => canonical_tex_validated(&parsed.expr, limits)?,
            Input::Compact(expr) => canonical_tex_validated(expr, limits)?,
        };
        // Failed or cancelled writes leave the cache available for a retry.
        Ok(self.tex.get_or_init(|| written.into_boxed_str()))
    }
}

/// Escaped metadata split at the SVG root boundary.
///
/// Attributes belong inside the opening `<svg>` tag, while the title element
/// belongs immediately after that tag. Keeping the two pieces separate lets
/// emitters stream metadata at the root instead of copying an already-built
/// document to insert it afterward.
#[derive(Debug)]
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
    pub(super) fn metadata_for(
        &self,
        expr: &CompactExpr,
        limits: &SvgLimits,
    ) -> Result<Arc<SvgMetadata>> {
        self.render.validate()?;
        reject_if_cancelled(limits)?;
        crate::ast::validate_compact_for_write(&expr.arena, expr.roots, crate::ast::MAX_AST_DEPTH)?;
        self.metadata_for_validated(expr, limits)
    }

    pub(super) fn metadata_for_validated(
        &self,
        expr: &CompactExpr,
        limits: &SvgLimits,
    ) -> Result<Arc<SvgMetadata>> {
        if let Some(source) = self.source.as_ref() {
            return self.metadata_from(source, limits);
        }
        let tex = (!self.omit_source)
            .then(|| canonical_tex_validated(expr, limits))
            .transpose()?;
        self.metadata_markup(tex.as_deref(), limits).map(Arc::new)
    }

    pub(super) fn metadata_from(
        &self,
        source: &SvgSource,
        limits: &SvgLimits,
    ) -> Result<Arc<SvgMetadata>> {
        if self.omit_source {
            return self.metadata_markup(None, limits).map(Arc::new);
        }
        let default = self.title.is_none() && self.aria_label.is_none();
        if default && let Some(markup) = source.default.get() {
            check_len(markup.len(), limits)?;
            return Ok(Arc::clone(markup));
        }
        let tex = source.tex(limits)?;
        let markup = Arc::new(self.metadata_markup(Some(tex), limits)?);
        if default {
            return Ok(Arc::clone(source.default.get_or_init(|| markup)));
        }
        Ok(markup)
    }

    fn metadata_markup(&self, tex: Option<&str>, limits: &SvgLimits) -> Result<SvgMetadata> {
        const DESCRIPTION: &str = "<desc>Mathematical expression in TeX notation.</desc>";
        const ANNOTATION: &str = r#"<metadata><math xmlns="http://www.w3.org/1998/Math/MathML"><semantics><mrow/><annotation encoding="application/x-tex">"#;
        const END: &str = "</annotation></semantics></math></metadata>";
        let label = self.aria_label.as_deref();
        let role = if label.is_some() {
            r#" role="img" aria-label=""#
        } else if self.title.is_some() || tex.is_some() {
            r#" role="img""#
        } else {
            ""
        };
        let tex = tex.map(|s| escape(s, limits)).transpose()?;
        let label = label.map(|s| escape(s, limits)).transpose()?;
        let title = if let Some(title) = self.title.as_deref() {
            Some(escape(title, limits)?)
        } else {
            tex.as_deref().map(|source| {
                Cow::Borrowed(if source.trim_start().is_empty() {
                    "Empty mathematical expression"
                } else {
                    source
                })
            })
        };
        let attrs_len = role.len() + label.as_deref().map_or(0, |s| s.len() + 1);
        let body_len = title
            .as_deref()
            .map_or(0, |s| s.len() + "<title></title>".len())
            + tex.as_deref().map_or(0, |s| {
                s.len() + DESCRIPTION.len() + ANNOTATION.len() + END.len()
            });
        check_len(attrs_len + body_len, limits)?;
        let mut attrs = String::with_capacity(attrs_len);
        attrs.push_str(role);
        if let Some(label) = label {
            attrs.push_str(&label);
            attrs.push('"');
        }
        let mut body = String::with_capacity(body_len);
        if let Some(title) = title {
            body.push_str("<title>");
            body.push_str(&title);
            body.push_str("</title>");
        }
        if let Some(tex) = tex {
            body.push_str(DESCRIPTION);
            body.push_str(ANNOTATION);
            body.push_str(&tex);
            body.push_str(END);
        }
        Ok(SvgMetadata { attrs, body })
    }
}

/// AST-only render calls use the TeX writer, which also enforces its byte
/// budget while constructing the annotation.
fn canonical_tex_validated(expr: &CompactExpr, limits: &SvgLimits) -> Result<String> {
    let mut output = limits
        .output_limits
        .clone()
        .unwrap_or_default()
        .with_byte_ceiling(limits.max_bytes);
    if let Some(flag) = &limits.cancellation {
        output = output.with_cancellation(flag.clone());
    }
    crate::writer::latex::LatexWriter::write_validated_with_limits(
        expr,
        &crate::Config::default(),
        &output,
    )
}

fn escape<'a>(value: &'a str, limits: &SvgLimits) -> Result<Cow<'a, str>> {
    check_len(value.len(), limits)?;
    if !xml_chars::needs_xml_sanitization(value) {
        return Ok(Cow::Borrowed(value));
    }
    if limits.max_bytes.is_some() {
        let mut output = crate::writer::buffer::OutputBuffer::new(value.len(), limits.emission_limits());
        emit::push_xml_escaped_repaired(&mut output, value);
        Ok(Cow::Owned(output.finish()?))
    } else {
        let mut output = String::with_capacity(value.len());
        emit::push_xml_escaped_repaired(&mut output, value);
        Ok(Cow::Owned(output))
    }
}

fn check_len(len: usize, limits: &SvgLimits) -> Result<()> {
    if let Some(limit) = limits.max_bytes
        && len > limit
    {
        return Err(crate::Error::OutputLimit { limit });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_accepts_its_exact_escaped_byte_limit() {
        let options = SvgOptions::default()
            .with_title("<&")
            .with_aria_label("x&y");
        let markup = options
            .metadata_markup(Some("a<b"), &SvgLimits::default())
            .unwrap();
        assert!(
            options
                .metadata_markup(Some("a<b"), &SvgLimits::with_max_bytes(markup.len()))
                .is_ok()
        );
        assert!(matches!(
            options.metadata_markup(Some("a<b"), &SvgLimits::with_max_bytes(markup.len() - 1)),
            Err(crate::Error::OutputLimit { .. })
        ));
    }

    #[test]
    fn prepared_raster_and_geometry_leave_mathml_tex_generation_lazy() {
        let parsed = crate::from_mathml("<math><mi>x</mi></math>").unwrap();
        let render = super::super::RenderOptions::default();
        let prepared = parsed.prepare_render(&render).unwrap();
        prepared.geometry(&render).unwrap();
        #[cfg(feature = "raster")]
        prepared.to_png(&Default::default()).unwrap();
        prepared
            .to_svg_with_svg_options(&SvgOptions::default().with_source_metadata(false))
            .unwrap();
        assert!(prepared.source.tex.get().is_none());
        prepared.to_svg_text(&render).unwrap();
        let markup = prepared.source.default.get().unwrap();
        parsed.to_svg_text().unwrap();
        let again = parsed.prepare_render(&render).unwrap();
        assert!(Arc::ptr_eq(markup, again.source.default.get().unwrap()));
        assert_eq!(prepared.source.tex.get().unwrap().as_ref(), "x");
    }
}
