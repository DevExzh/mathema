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
            Input::Latex(input) => match without_comments(input) {
                Cow::Borrowed(text) => return Ok(text),
                Cow::Owned(text) => text,
            },
            Input::Parsed(parsed) => canonical_tex(&parsed.expr, limits)?,
            Input::Compact(expr) => canonical_tex(expr, limits)?,
        };
        // Failed or cancelled writes leave the cache available for a retry.
        Ok(self.tex.get_or_init(|| written.into_boxed_str()))
    }
}

/// Backslash quotes the next TeX control symbol. Preserve line breaks so a
/// stripped comment cannot join a control word to the following letters.
fn without_comments(input: &str) -> Cow<'_, str> {
    let mut kept = 0;
    let mut clean = String::new();
    let mut pos = 0;
    while let Some(offset) = input[pos..].find('%') {
        let percent = pos + offset;
        pos = percent + 1;
        if input.as_bytes()[..percent]
            .iter()
            .rev()
            .take_while(|&&b| b == b'\\')
            .count()
            % 2
            == 1
        {
            continue;
        }
        clean.push_str(&input[kept..percent]);
        pos += input[pos..].find(['\n', '\r']).unwrap_or(input.len() - pos);
        kept = pos;
    }
    if kept == 0 {
        Cow::Borrowed(input)
    } else {
        clean.push_str(&input[kept..]);
        Cow::Owned(clean)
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
        if let Some(source) = self.source.as_ref() {
            return self.metadata_from(source, limits);
        }
        let tex = (!self.omit_source)
            .then(|| canonical_tex(expr, limits))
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
        let title = self.title.as_deref().or_else(|| {
            tex.map(|s| {
                if s.trim_start().is_empty() {
                    "Empty mathematical expression"
                } else {
                    s
                }
            })
        });
        let label = self.aria_label.as_deref();
        let role = if label.is_some() {
            r#" role="img" aria-label=""#
        } else if title.is_some() {
            r#" role="img""#
        } else {
            ""
        };
        if limits.max_bytes.is_some() {
            let len = role.len()
                + label.map_or(0, |s| xml_escaped_len(s) + 1)
                + title.map_or(0, |s| xml_escaped_len(s) + "<title></title>".len())
                + tex.map_or(0, |s| {
                    xml_escaped_len(s) + DESCRIPTION.len() + ANNOTATION.len() + END.len()
                });
            check_len(len, limits)?;
        }
        let mut attrs = role.to_owned();
        if let Some(label) = label {
            emit::push_xml_escaped(&mut attrs, label);
            attrs.push('"');
        }
        let mut body = String::with_capacity(
            title.map_or(0, str::len)
                + tex.map_or(0, str::len)
                + DESCRIPTION.len()
                + ANNOTATION.len()
                + END.len()
                + 15,
        );
        let mut escaped_title = 0..0;
        if let Some(title) = title {
            body.push_str("<title>");
            let start = body.len();
            emit::push_xml_escaped(&mut body, title);
            escaped_title = start..body.len();
            body.push_str("</title>");
        }
        if let Some(tex) = tex {
            body.push_str(DESCRIPTION);
            body.push_str(ANNOTATION);
            if title.is_some_and(|title| std::ptr::eq(title, tex)) {
                body.extend_from_within(escaped_title);
            } else {
                emit::push_xml_escaped(&mut body, tex);
            }
            body.push_str(END);
        }
        Ok(SvgMetadata { attrs, body })
    }
}

/// AST-only render calls use the TeX writer, which also enforces its byte
/// budget while constructing the annotation.
fn canonical_tex(expr: &CompactExpr, limits: &SvgLimits) -> Result<String> {
    let mut output = limits
        .output_limits
        .clone()
        .unwrap_or_default()
        .with_byte_ceiling(limits.max_bytes);
    if let Some(flag) = &limits.cancellation {
        output = output.with_cancellation(flag.clone());
    }
    crate::writer::latex::LatexWriter::write_compact_with_limits(
        expr,
        &crate::Config::default(),
        &output,
    )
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
        assert!(Arc::ptr_eq(markup, prepared.source.default.get().unwrap()));
        assert_eq!(prepared.source.tex.get().unwrap().as_ref(), "x");
    }
}
