//! OMML (Office Math Markup Language) reader.
//!
//! Parses the math markup of ECMA-376 Part 1, §22.1 (`m:oMathPara` /
//! `m:oMath` and the math objects they contain) into the shared AST. Element
//! and property names, defaults and child order follow the schema in
//! ECMA-376 Part 1, Annex A (`shared-math.xsd`).
//!
//! In [`Strictness::Strict`] mode the reader refuses malformed XML, unknown
//! math elements, invalid property values and duplicated arguments. In
//! [`Strictness::Lenient`] mode it skips what it cannot use and reports a
//! [`Diagnostic`] for each recovery. Properties that are valid OMML but have
//! no home in the AST (for example `m:grow` or `m:eqArrPr` spacing) are
//! dropped in both modes with an [`DiagnosticKind::Info`] diagnostic.

use std::borrow::Cow;
use std::collections::HashSet;

use quick_xml::NsReader;
use quick_xml::XmlVersion;
use quick_xml::escape::{EscapeError, ParseCharRefError};
use quick_xml::events::attributes::Attribute;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;
use smallvec::SmallVec;

use crate::ast::arena::AstArena;
use crate::ast::compact::{CompactExpr, CompactNode, NodeId, NodeSpan};
use crate::ast::style::MathStyle;
use crate::ast::*;
use crate::error::{
    CompactParseResult, Config, Diagnostic, DiagnosticKind, Error, Format, LocatedError,
    ParseResult, Result, Strictness,
};
use crate::reader::Reader as MathReader;
use crate::unicode::fonts::{is_lone_greek_capital, italic_greek_capitals};
use crate::writer::omml::arrows::{shortened, unstretched};
use crate::writer::omml::is_slanted_by_office;

/// Transitional and Strict (ISO/IEC 29500) namespace URIs of the math markup.
const MATH_NAMESPACES: [&str; 2] = [
    "http://schemas.openxmlformats.org/officeDocument/2006/math",
    "http://purl.oclc.org/ooxml/officeDocument/math",
];
/// Namespace URIs of WordprocessingML, the host markup of Word documents.
const WML_NAMESPACES: [&str; 2] = [
    "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    "http://purl.oclc.org/ooxml/wordprocessingml/main",
];
/// Namespace URIs of DrawingML, the host markup of PowerPoint text.
const DML_NAMESPACES: [&str; 2] = [
    "http://schemas.openxmlformats.org/drawingml/2006/main",
    "http://purl.oclc.org/ooxml/drawingml/main",
];

/// Maximum element nesting accepted by the reader. Every math object uses two
/// XML levels (the object and its argument), so this admits roughly
/// [`MAX_AST_DEPTH`] nested objects while bounding recursion.
const MAX_XML_DEPTH: u32 = 2 * MAX_AST_DEPTH as u32 + 16;

/// Padding cells always allowed, however small the input; above this the
/// budget is a quarter of the input length, so padding cannot outgrow the
/// cells actually read by more than a constant factor.
const MIN_PADDING_BUDGET: usize = 65_536;

/// U+2061 FUNCTION APPLICATION. `m:func` is represented as
/// `Row[name, U+2061, argument]`, the same invisible operator MathML uses.
pub(crate) const FUNCTION_APPLICATION: &str = "\u{2061}";

/// Horizontal justification of a display-math paragraph (`m:jc`, the
/// `ST_Jc` simple type of ECMA-376 Part 1, §22.1.3.4).
///
/// ```
/// use mathema::OmmlJustification;
/// assert_eq!(OmmlJustification::from_omml("centerGroup"), Some(OmmlJustification::CenterGroup));
/// assert_eq!(OmmlJustification::Left.as_omml(), "left");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OmmlJustification {
    /// Every equation is left-aligned.
    Left,
    /// Every equation is right-aligned.
    Right,
    /// Every equation is centred on its own.
    Center,
    /// The equations are left-aligned to each other and centred as a group
    /// (the default when `m:jc` is absent).
    CenterGroup,
}

impl OmmlJustification {
    /// Parse an `ST_Jc` attribute value.
    #[must_use]
    pub fn from_omml(value: &str) -> Option<Self> {
        match value {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "center" => Some(Self::Center),
            "centerGroup" => Some(Self::CenterGroup),
            _ => None,
        }
    }

    /// The `ST_Jc` attribute value for this justification.
    #[must_use]
    pub fn as_omml(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Center => "center",
            Self::CenterGroup => "centerGroup",
        }
    }
}

/// A display-math paragraph (`m:oMathPara`) read equation by equation.
///
/// A math paragraph may hold several `m:oMath` equations that share one
/// justification. [`OmmlReader::parse`] can only return one expression and
/// stacks such equations into a single-column array; this type keeps each
/// equation separate so a document can be read, edited and written back with
/// [`OmmlWriter::write_paragraph`](crate::writer::omml::OmmlWriter::write_paragraph).
///
/// ```
/// use mathema::{Config, OmmlJustification};
/// use mathema::reader::omml::OmmlReader;
///
/// let omml = r#"<m:oMathPara xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
///   <m:oMathParaPr><m:jc m:val="left"/></m:oMathParaPr>
///   <m:oMath><m:r><m:t>a</m:t></m:r></m:oMath>
///   <m:oMath><m:r><m:t>b</m:t></m:r></m:oMath>
/// </m:oMathPara>"#;
/// let para = OmmlReader::parse_paragraph(omml, &Config::default()).unwrap();
/// assert_eq!(para.equations.len(), 2);
/// assert_eq!(para.justification, Some(OmmlJustification::Left));
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct OmmlParagraph {
    /// The paragraph justification from `m:oMathParaPr/m:jc`, if present.
    pub justification: Option<OmmlJustification>,
    /// The equations of the paragraph, in document order.
    pub equations: Vec<CompactExpr>,
    /// Non-fatal diagnostics collected while reading.
    pub diagnostics: Vec<Diagnostic>,
}

impl OmmlParagraph {
    /// Create a paragraph holding `equations` with no justification.
    #[must_use]
    pub fn new(equations: Vec<CompactExpr>) -> Self {
        Self {
            justification: None,
            equations,
            diagnostics: Vec::new(),
        }
    }

    /// Builder: set the paragraph justification.
    #[must_use]
    pub fn with_justification(mut self, justification: Option<OmmlJustification>) -> Self {
        self.justification = justification;
        self
    }
}

/// Reader for OMML input.
pub struct OmmlReader;

impl MathReader for OmmlReader {
    fn parse(input: &str, config: &Config) -> Result<ParseResult> {
        Self::parse_compact(input, config).map(|r| r.to_parse_result_trusted())
    }

    fn parse_compact(input: &str, config: &Config) -> Result<CompactParseResult> {
        Self::parse_compact_located(input, config).map_err(LocatedError::into_error)
    }
}

impl OmmlReader {
    /// Internal location-aware parser for the additive detailed error API.
    pub(crate) fn parse_compact_located(
        input: &str,
        config: &Config,
    ) -> std::result::Result<CompactParseResult, LocatedError> {
        let mut result = Self::parse_compact_located_colored(input, config)?;
        crate::ast::apply_ignore_color(&mut result.expr, config)?;
        Ok(result)
    }

    /// [`Self::parse_compact_located`] before
    /// [`Config::ignore_color`](crate::Config::ignore_color) applies.
    fn parse_compact_located_colored(
        input: &str,
        config: &Config,
    ) -> std::result::Result<CompactParseResult, LocatedError> {
        config.check_input_size(input)?;
        let stripped = strip_bom(input);
        let source_lead = input.len() - stripped.len();
        let mut parser = Parser::new(stripped, config, false, source_lead);
        match parser.parse_document() {
            Ok(doc) => {
                let display = if doc.paragraph {
                    DisplayStyle::Block
                } else {
                    config.display
                };
                let roots = parser.single_expression(doc)?;
                let Parser {
                    mut arena,
                    diags,
                    sizes,
                    ..
                } = parser;
                arena.check_limits()?;
                arena.clear_node_limit();
                let base = sizes.apply(&mut arena);
                let mut expr = CompactExpr::new(arena, roots, display);
                expr.drop_unreachable_attrs();
                expr.set_base_size(base);
                Ok(CompactParseResult::with_diagnostics(expr, diags))
            },
            // Resource limits apply in every mode.
            Err(e) if config.strictness == Strictness::Lenient && !is_limit(&e) => {
                let mut diagnostic = warning(format!("OMML parse error (recovered): {e}"));
                diagnostic.span = parser.error_span();
                let mut diags = parser.diags;
                diags.push(diagnostic);
                Ok(CompactParseResult::with_diagnostics(
                    CompactExpr::new(AstArena::new(), NodeSpan::EMPTY, config.display),
                    diags,
                ))
            },
            Err(e) => Err(LocatedError::with_span(
                parser.globalize_limit(e),
                Some(Format::Omml),
                parser.error_span(),
            )),
        }
    }
}

impl OmmlReader {
    /// Parse OMML into a paragraph of separate equations, keeping the
    /// `m:oMathPara` justification. A bare `m:oMath` (or an OMML fragment)
    /// yields a paragraph with one equation and no justification.
    ///
    /// # Errors
    ///
    /// Same as [`OmmlReader::parse`]: in Strict mode malformed XML, unknown
    /// math elements and invalid values are errors. In Lenient mode a fatal
    /// XML error yields an empty paragraph with a warning.
    pub fn parse_paragraph(input: &str, config: &Config) -> Result<OmmlParagraph> {
        config.check_input_size(input)?;
        let stripped = strip_bom(input);
        let source_lead = input.len() - stripped.len();
        let mut parser = Parser::new(stripped, config, true, source_lead);
        match parser.parse_document() {
            Ok(doc) => {
                let display = if doc.paragraph {
                    DisplayStyle::Block
                } else {
                    config.display
                };
                let mut equations = Vec::with_capacity(doc.equations.len());
                for eq in doc.equations {
                    let mut arena = eq.arena.unwrap_or_default();
                    let roots = checked_span(&mut arena, &eq.ids)?;
                    arena
                        .check_limits()
                        .map_err(|e| parser.globalize_limit(e))?;
                    arena.clear_node_limit();
                    let base = eq.sizes.apply(&mut arena);
                    let mut expr = CompactExpr::new(arena, roots, display);
                    expr.drop_unreachable_attrs();
                    expr.set_base_size(base);
                    crate::ast::apply_ignore_color(&mut expr, config)?;
                    equations.push(expr);
                }
                Ok(OmmlParagraph {
                    justification: doc.justification,
                    equations,
                    diagnostics: parser.diags,
                })
            },
            // Resource limits apply in every mode.
            Err(e) if config.strictness == Strictness::Lenient && !is_limit(&e) => {
                let mut diagnostics = parser.diags;
                diagnostics.push(warning(format!("OMML parse error (recovered): {e}")));
                Ok(OmmlParagraph {
                    justification: None,
                    equations: Vec::new(),
                    diagnostics,
                })
            },
            Err(e) => Err(parser.globalize_limit(e)),
        }
    }
}

// ── Parser state ────────────────────────────────────────────────────────

/// Namespace class of an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ns {
    Math,
    Wml,
    Dml,
    Other,
}

/// A start tag together with its namespace class.
struct Elem<'i> {
    ns: Ns,
    start: BytesStart<'i>,
    /// Byte offset of the local name within the qualified name, found once
    /// when the start tag is read.
    local_start: usize,
    /// Byte offset of the opening event in the caller's original input.
    source_start: usize,
}

impl Elem<'_> {
    fn local(&self) -> &str {
        self.qname().get(self.local_start..).unwrap_or_default()
    }

    fn qname(&self) -> &str {
        self.start.name().into_inner()
    }

    fn is_math(&self, local: &str) -> bool {
        self.ns == Ns::Math && self.local() == local
    }
}

/// One step of the XML event stream, after comments and processing
/// instructions are dropped and entity references are resolved.
enum Item<'i> {
    Start(Elem<'i>),
    End,
    Text(Cow<'i, str>),
    Eof,
}

/// One equation being collected. In paragraph mode every equation owns its
/// arena; otherwise all equations share the parser's arena.
struct Equation {
    sizes: RunSizes,
    arena: Option<AstArena>,
    ids: SmallVec<[NodeId; 8]>,
    fragment: bool,
}

#[derive(Default)]
struct Document {
    equations: Vec<Equation>,
    justification: Option<OmmlJustification>,
    paragraph: bool,
}

/// Math run properties (`m:rPr`, `CT_RPR`).
#[derive(Default)]
struct MathRunProps {
    lit: bool,
    nor: bool,
    scr: Option<&'static str>,
    sty: Option<&'static str>,
}

impl MathRunProps {
    /// The explicit style of the run, or `None` when neither `m:sty` nor a
    /// non-roman `m:scr` is given (the math-italic default then applies).
    fn style(&self) -> Option<TextStyle> {
        let scr = self.scr.filter(|&s| s != "roman");
        if self.sty.is_none() && scr.is_none() {
            return None;
        }
        Some(combine_omml_style(
            self.sty.unwrap_or("p"),
            scr.unwrap_or("roman"),
        ))
    }
}

/// Host run properties (`w:rPr` or `a:rPr`) that the AST can hold.
#[derive(Default)]
struct HostRunProps {
    /// `None` means that the host did not override the math run's style.
    /// Keeping absence distinct from `false` matters for `w:b`/`w:i`, whose
    /// explicit off value can override the math default.
    bold: Option<bool>,
    italic: Option<bool>,
    color: Option<[u8; 3]>,
    /// A host run size in hundredths of a point. Word's `w:sz` is converted
    /// from half points and DrawingML's `a:rPr@sz` is already in this unit.
    size: Option<u32>,
    /// The name of the property that sets the font to [`MATH_FONT`].
    math_font: Option<String>,
    /// The name of the property that sets the font to one of a typewriter.
    monospace: Option<String>,
}

/// The font that Office sets mathematics in.
pub(crate) const MATH_FONT: &str = "Cambria Math";

/// The font the writer sets `\texttt` in.
pub(crate) const MONOSPACE_FONT: &str = "Consolas";

/// Whether a font of normal text is one of a typewriter that Office has.
fn is_monospace_font(name: &str) -> bool {
    matches!(name, MONOSPACE_FONT | "Courier New")
}

impl HostRunProps {
    fn text_style(&self) -> TextStyle {
        match (self.bold.unwrap_or(false), self.italic.unwrap_or(false)) {
            (true, true) => TextStyle::BoldItalic,
            (true, false) => TextStyle::Bold,
            (false, true) => TextStyle::Italic,
            (false, false) => TextStyle::Normal,
        }
    }

    /// Apply host bold/italic overrides to a math run. A math identifier is
    /// italic by default, so a host `w:b` on a run without `m:rPr` means bold
    /// italic. Explicit `w:i w:val="0"` clears that default.
    fn math_style(&self, base: Option<TextStyle>) -> Option<TextStyle> {
        if self.bold.is_none() && self.italic.is_none() {
            return base;
        }
        let style = base.unwrap_or(TextStyle::Italic);
        let (family, default_bold, default_italic) = style_family(style);
        let bold = self.bold.unwrap_or(default_bold);
        let italic = self.italic.unwrap_or(default_italic);
        Some(style_from_family(family, bold, italic))
    }

    /// Numeric tokens are upright by default, unlike identifier tokens. A
    /// host bold override still applies to them, while a host italic flag
    /// alone does not turn ordinary digits into italic math. Explicit `m:sty`
    /// remains the base style and can be combined with host bold/italic.
    fn number_style(&self, base: Option<TextStyle>) -> Option<TextStyle> {
        if base.is_none() && !self.bold.is_some_and(|bold| bold) {
            return None;
        }
        let style = base.unwrap_or(TextStyle::Normal);
        let (family, default_bold, default_italic) = style_family(style);
        let bold = self.bold.unwrap_or(default_bold);
        let italic = if base.is_some() {
            self.italic.unwrap_or(default_italic)
        } else {
            default_italic
        };
        Some(style_from_family(family, bold, italic))
    }
}

#[derive(Clone, Copy)]
enum StyleFamily {
    Normal,
    SansSerif,
    Script,
    Fraktur,
    DoubleStruck,
    Monospace,
}

fn style_family(style: TextStyle) -> (StyleFamily, bool, bool) {
    match style {
        TextStyle::Normal => (StyleFamily::Normal, false, false),
        TextStyle::Bold => (StyleFamily::Normal, true, false),
        TextStyle::Italic => (StyleFamily::Normal, false, true),
        TextStyle::BoldItalic => (StyleFamily::Normal, true, true),
        TextStyle::SansSerif => (StyleFamily::SansSerif, false, false),
        TextStyle::SansSerifBold => (StyleFamily::SansSerif, true, false),
        TextStyle::SansSerifItalic => (StyleFamily::SansSerif, false, true),
        TextStyle::SansSerifBoldItalic => (StyleFamily::SansSerif, true, true),
        TextStyle::Script => (StyleFamily::Script, false, false),
        TextStyle::BoldScript => (StyleFamily::Script, true, false),
        TextStyle::Fraktur => (StyleFamily::Fraktur, false, false),
        TextStyle::BoldFraktur => (StyleFamily::Fraktur, true, false),
        TextStyle::DoubleStruck => (StyleFamily::DoubleStruck, false, false),
        TextStyle::Monospace => (StyleFamily::Monospace, false, false),
    }
}

fn style_from_family(family: StyleFamily, bold: bool, italic: bool) -> TextStyle {
    match family {
        StyleFamily::Normal => match (bold, italic) {
            (true, true) => TextStyle::BoldItalic,
            (true, false) => TextStyle::Bold,
            (false, true) => TextStyle::Italic,
            (false, false) => TextStyle::Normal,
        },
        StyleFamily::SansSerif => match (bold, italic) {
            (true, true) => TextStyle::SansSerifBoldItalic,
            (true, false) => TextStyle::SansSerifBold,
            (false, true) => TextStyle::SansSerifItalic,
            (false, false) => TextStyle::SansSerif,
        },
        StyleFamily::Script => {
            if bold {
                TextStyle::BoldScript
            } else {
                TextStyle::Script
            }
        },
        StyleFamily::Fraktur => {
            if bold {
                TextStyle::BoldFraktur
            } else {
                TextStyle::Fraktur
            }
        },
        StyleFamily::DoubleStruck => TextStyle::DoubleStruck,
        StyleFamily::Monospace => TextStyle::Monospace,
    }
}

type Ids = SmallVec<[NodeId; 8]>;

/// The text runs read and their sizes.
#[derive(Default)]
struct RunSizes {
    /// Most equations have none.
    runs: Option<Box<SizedRuns>>,
    /// A run has the size that the document gives it.
    unsized_runs: bool,
}

#[derive(Default)]
struct SizedRuns {
    sized: Vec<(NodeId, MathStyle, u32)>,
    /// Nodes that took the place of others, by those.
    replaced: Vec<(NodeId, NodeId)>,
    /// The signs of n-ary objects and accents.
    signs: Vec<(NodeId, MathStyle, u32)>,
}

impl RunSizes {
    /// A node took the place of a run.
    fn replaced(&mut self, old: NodeId, new: NodeId) {
        // Only of runs with sizes is it of interest.
        if let Some(runs) = &mut self.runs
            && !runs.sized.is_empty()
        {
            runs.replaced.push((old, new));
        }
    }

    /// Give the runs their sizes, and return the size of ordinary text.
    ///
    /// The application scales the runs of scripts: a host run size gives the
    /// size that a run would have outside of them.
    #[inline]
    fn apply(self, arena: &mut AstArena) -> Option<Rational> {
        self.runs?.apply(self.unsized_runs, arena)
    }
}

impl SizedRuns {
    #[cold]
    #[inline(never)]
    fn apply(self, unsized_runs: bool, arena: &mut AstArena) -> Option<Rational> {
        let mut counts = std::collections::BTreeMap::<u32, usize>::new();
        for &(_, _, size) in &self.sized {
            *counts.entry(size).or_default() += 1;
        }
        // Unsized runs have a size that only the document knows.
        let base = (!unsized_runs)
            .then(|| {
                counts
                    .into_iter()
                    .max_by_key(|&(size, count)| (count, size))
            })
            .flatten()
            .map(|(size, _)| size);
        let points = |style: MathStyle, size: u32| {
            // Keep the reduced numerator within Rational's i32 field. The
            // unreduced product would overflow for Word's valid maximum
            // `w:sz=65535` (3,276,750 hundredths of a point).
            let (multiplier, denominator) = match style.size_class().min(2) {
                0 => (1, 100),  // 1000 / 1000
                1 => (7, 1000), // 700 / 1000
                _ => (1, 200),  // 500 / 1000
            };
            let common = gcd(size, denominator);
            let numerator = (size / common) * multiplier;
            FontSize::Points(Rational::new(numerator as i32, denominator / common))
        };
        for (id, style, size) in self.signs {
            if Some(size) != base {
                arena.add_attrs_trusted(id, &NodeAttrs::with_glyph_size(points(style, size)));
            }
        }
        // Most equations have none, and a map costs something.
        let replaced = (!self.replaced.is_empty()).then(|| {
            self.replaced
                .iter()
                .copied()
                .collect::<std::collections::HashMap<_, _>>()
        });
        for (mut id, style, size) in self.sized {
            if Some(size) == base {
                continue;
            }
            // Newer nodes take the place of older ones, so this ends.
            while let Some(&new) = replaced.as_ref().and_then(|map| map.get(&id)) {
                id = new;
            }
            arena.add_attrs_trusted(id, &NodeAttrs::with_size(points(style, size)));
        }
        base.map(|size| Rational::new(size.min(i32::MAX as u32) as i32, 100))
    }
}

struct Parser<'i> {
    sizes: RunSizes,
    /// The color of what is being read, which an object's `m:ctrlPr` gives its
    /// sign: it is the color of the object, and what is inside it and has
    /// another, or none, has its own.
    color: Option<[u8; 3]>,
    /// The nodes of runs with no color in an object that has one, which are
    /// black: those of the arguments being read, in order.
    uncolored: Vec<NodeId>,
    /// The `w:sz` of the `m:ctrlPr` read last.
    sign_size: Option<u32>,
    /// Whether the name of a function is being read.
    in_name: bool,
    /// Whether the last argument read held only U+200B, the empty argument
    /// that keeps Office from drawing a placeholder.
    placeholder: bool,
    /// The math style of what is being read.
    style: MathStyle,
    reader: NsReader<&'i [u8]>,
    source: &'i str,
    arena: AstArena,
    source_lead: usize,
    source_ranges: bool,
    event_start: usize,
    strict: bool,
    /// Whether a run of the equation has a background (`w:shd`).
    shaded: bool,
    /// Whether the run being read is bold as the host has it, too (`w:b`),
    /// as signs in `\boldsymbol` are.
    bold_run: bool,
    /// The spaces between equations that the writer added.
    gaps: std::collections::HashSet<NodeId>,
    split_arenas: bool,
    /// Maximum nodes for the complete parse, including all paragraph
    /// equations when arenas are split.
    max_nodes: Option<usize>,
    /// Nodes committed to completed split arenas.
    nodes_created: usize,
    depth: u32,
    /// Remaining number of padding cells that short matrix rows may add,
    /// summed over the whole input (see `build_array`).
    padding_budget: usize,
    diags: Vec<Diagnostic>,
    seen: HashSet<String>,
    last_error_offset: Option<usize>,
    /// Whether a request control was installed when parsing began. Without
    /// one every checkpoint is a no-op, so `next_item` skips the call. A
    /// control is installed for a whole call, never in the middle of a parse.
    controlled: bool,
}

fn warning(message: String) -> Diagnostic {
    Diagnostic {
        kind: DiagnosticKind::Warning,
        message,
        span: None,
    }
}

fn omml_err(message: impl Into<String>) -> Error {
    Error::OmmlParse {
        message: message.into(),
    }
}

/// Whether `e` reports a resource limit, which Lenient mode must not hide.
fn is_limit(e: &Error) -> bool {
    matches!(
        e,
        Error::LimitExceeded { .. } | Error::InputTooLarge { .. } | Error::RequestCancelled
    )
}

/// Push `ids` as a child span, refusing spans the arena cannot index.
fn checked_span(arena: &mut AstArena, ids: &[NodeId]) -> Result<NodeSpan> {
    arena.push_children(ids)
}

fn is_xml_whitespace(s: &str) -> bool {
    s.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
}

/// XML 1.0 `Char` production (XML 1.0 §2.2).
fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}')
        || c >= '\u{10000}'
}

/// `raw` with the references to U+FFFE and U+FFFF as those characters.
fn literal_noncharacters(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("&#") {
        let (before, reference) = rest.split_at(start);
        out.push_str(before);
        let Some(end) = reference.find(';') else {
            rest = reference;
            break;
        };
        let number = &reference[2..end];
        let code = match number.strip_prefix('x') {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        };
        match code {
            Ok(0xFFFE) => out.push('\u{FFFE}'),
            Ok(0xFFFF) => out.push('\u{FFFF}'),
            _ => out.push_str(&reference[..=end]),
        }
        rest = &reference[end + 1..];
    }
    out.push_str(rest);
    out
}

fn classify_ns(res: &ResolveResult<'_>, prefix: Option<&str>) -> Ns {
    let by_uri = |uri: &str| {
        if MATH_NAMESPACES.contains(&uri) {
            Ns::Math
        } else if WML_NAMESPACES.contains(&uri) {
            Ns::Wml
        } else if DML_NAMESPACES.contains(&uri) {
            Ns::Dml
        } else {
            Ns::Other
        }
    };
    match res {
        ResolveResult::Bound(ns) => by_uri(ns.into_inner()),
        // Fragments copied out of a document often lose their namespace
        // declarations; fall back to the conventional prefixes.
        ResolveResult::Unknown(_) => match prefix {
            Some("m") => Ns::Math,
            Some("w") => Ns::Wml,
            Some("a") => Ns::Dml,
            _ => Ns::Other,
        },
        ResolveResult::Unbound => Ns::Math,
    }
}

impl<'i> Parser<'i> {
    fn new(input: &'i str, config: &Config, split_arenas: bool, source_lead: usize) -> Self {
        let mut reader = NsReader::from_str(input);
        let cfg = reader.config_mut();
        cfg.trim_text(false);
        cfg.expand_empty_elements = true;
        cfg.check_end_names = true;
        cfg.check_comments = true;
        Self {
            sizes: RunSizes::default(),
            color: None,
            uncolored: Vec::new(),
            sign_size: None,
            in_name: false,
            placeholder: false,
            style: config.display.into(),
            reader,
            source: input,
            arena: AstArena::with_node_limit(config.max_nodes),
            source_lead,
            source_ranges: config.source_ranges,
            event_start: 0,
            strict: config.strictness == Strictness::Strict,
            shaded: false,
            bold_run: false,
            gaps: std::collections::HashSet::new(),
            split_arenas,
            max_nodes: config.max_nodes,
            nodes_created: 0,
            depth: 0,
            padding_budget: (input.len() / 4).max(MIN_PADDING_BUDGET),
            diags: Vec::new(),
            seen: HashSet::new(),
            last_error_offset: None,
            controlled: crate::error::request_control_active(),
        }
    }

    // ── Diagnostics ─────────────────────────────────────────────────────

    fn note(&mut self, kind: DiagnosticKind, message: String) {
        if self.seen.insert(message.clone()) {
            self.diags.push(Diagnostic {
                kind,
                message,
                span: None,
            });
        }
    }

    fn info(&mut self, message: String) {
        self.note(DiagnosticKind::Info, message);
    }

    /// Strict: fail with `message`. Lenient: record it as a warning.
    fn recover(&mut self, message: String) -> Result<()> {
        if self.strict {
            Err(omml_err(message))
        } else {
            self.note(DiagnosticKind::Warning, format!("{message} (recovered)"));
            Ok(())
        }
    }

    fn new_arena(&self) -> AstArena {
        AstArena::with_node_limit(
            self.max_nodes
                .map(|limit| limit.saturating_sub(self.nodes_created)),
        )
    }

    fn globalize_limit(&self, error: Error) -> Error {
        match (self.max_nodes, error) {
            (
                Some(limit),
                Error::LimitExceeded {
                    kind: crate::error::LimitKind::Nodes,
                    ..
                },
            ) => Error::LimitExceeded {
                kind: crate::error::LimitKind::Nodes,
                limit,
            },
            (_, error) => error,
        }
    }

    // ── Event stream ────────────────────────────────────────────────────

    fn xml_err(&self, e: impl std::error::Error) -> Error {
        omml_err(format!(
            "malformed XML near byte {}: {}",
            self.reader.buffer_position(),
            crate::error::with_causes(&e)
        ))
    }

    /// The value of `attr`. A reference to U+FFFE or U+FFFF, which `quick_xml`
    /// rejects, gives that character: `next_item` reports it, as it does every
    /// other one that XML does not allow.
    fn attr_value<'v>(&self, attr: &'v Attribute<'_>) -> Result<Cow<'v, str>> {
        match attr.normalized_value(XmlVersion::Implicit1_0) {
            Err(quick_xml::Error::Escape(EscapeError::InvalidCharRef(
                ParseCharRefError::IllegalCharacter(0xFFFE | 0xFFFF),
            ))) => {
                let literal = Attribute {
                    key: attr.key,
                    value: Cow::Owned(literal_noncharacters(&attr.value)),
                };
                literal
                    .normalized_value(XmlVersion::Implicit1_0)
                    .map(|value| Cow::Owned(value.into_owned()))
                    .map_err(|e| self.xml_err(e))
            },
            value => value.map_err(|e| self.xml_err(e)),
        }
    }

    fn next_item(&mut self) -> Result<Item<'i>> {
        if self.controlled {
            crate::error::request_checkpoint(1)?;
        }
        self.arena.check_limits()?;
        loop {
            self.event_start = self.reader.buffer_position() as usize;
            self.last_error_offset = Some(self.event_start);
            // Only start tags need their namespace: resolving end tags too
            // (as `read_resolved_event` does) would be wasted work.
            let read = self.reader.read_event();
            let (ns, local_start, event) = match read {
                Ok(event) => {
                    let (ns, local_start) = match &event {
                        Event::Start(s) => {
                            let name = s.name();
                            let (local, prefix) = name.decompose();
                            let local_start = name
                                .into_inner()
                                .len()
                                .saturating_sub(local.into_inner().len());
                            let res = self.reader.resolver().resolve_prefix(prefix, true);
                            (
                                classify_ns(&res, prefix.map(|p| p.into_inner())),
                                local_start,
                            )
                        },
                        _ => (Ns::Other, 0),
                    };
                    (ns, local_start, event)
                },
                Err(e) => {
                    self.last_error_offset = Some(self.reader.error_position() as usize);
                    return Err(self.xml_err(e));
                },
            };
            match event {
                Event::Start(start) => {
                    self.depth += 1;
                    if self.depth > MAX_XML_DEPTH {
                        return Err(omml_err(format!(
                            "maximum nesting depth ({MAX_XML_DEPTH}) exceeded"
                        )));
                    }
                    // Validate every attribute (syntax, duplicates, entity
                    // references) so malformed tags are not silently accepted.
                    let mut bad_char = false;
                    for attr in start.attributes() {
                        let attr = attr.map_err(|e| self.xml_err(e))?;
                        let value = self.attr_value(&attr)?;
                        bad_char |= !value.chars().all(is_xml_char);
                    }
                    if bad_char {
                        self.recover(format!(
                            "an attribute of <{}> holds a character that XML does not allow",
                            start.name().into_inner()
                        ))?;
                    }
                    return Ok(Item::Start(Elem {
                        ns,
                        start,
                        local_start,
                        source_start: self.event_start + self.source_lead,
                    }));
                },
                Event::End(_) => {
                    self.depth = self.depth.saturating_sub(1);
                    return Ok(Item::End);
                },
                Event::Empty(_) => {
                    // `expand_empty_elements` reports `<a/>` as start + end.
                    return Err(omml_err("internal error: unexpanded empty element"));
                },
                Event::Text(t) => return self.checked_text(t.xml10_content()),
                Event::CData(c) => return self.checked_text(c.xml10_content()),
                Event::GeneralRef(r) => {
                    let name = r.into_inner();
                    let text = self.resolve_reference(&name)?;
                    return Ok(Item::Text(Cow::Owned(text)));
                },
                Event::Comment(_) | Event::PI(_) | Event::Decl(_) => continue,
                Event::DocType(_) => {
                    self.recover("a document type declaration is not allowed in OMML".into())?;
                    continue;
                },
                Event::Eof => {
                    if self.depth != 0 {
                        return Err(omml_err("unexpected end of input inside an element"));
                    }
                    return Ok(Item::Eof);
                },
            }
        }
    }

    fn error_span(&self) -> Option<crate::error::Span> {
        self.last_error_offset.map(|offset| {
            let local = crate::error::safe_byte_span(self.source, offset);
            crate::error::Span::new(local.start + self.source_lead, local.end + self.source_lead)
        })
    }

    /// Refuse characters outside the XML 1.0 `Char` production (such as
    /// NUL); Lenient mode drops them.
    fn checked_text(&mut self, text: Cow<'i, str>) -> Result<Item<'i>> {
        if text.chars().all(is_xml_char) {
            return Ok(Item::Text(text));
        }
        self.recover("text holds a character that XML does not allow; it was dropped".into())?;
        Ok(Item::Text(Cow::Owned(
            text.chars().filter(|&c| is_xml_char(c)).collect(),
        )))
    }

    /// Resolve `&name;`: the five predefined XML entities and character
    /// references (XML 1.0 §4.1, §4.6). Other names are undeclared entities.
    fn resolve_reference(&mut self, name: &str) -> Result<String> {
        if let Some(num) = name.strip_prefix('#') {
            let cp = match num.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => num.parse::<u32>().ok(),
            };
            return match cp.and_then(char::from_u32).filter(|&c| is_xml_char(c)) {
                Some(c) => Ok(c.to_string()),
                None => Err(omml_err(format!(
                    "character reference &{name}; is not a valid XML character"
                ))),
            };
        }
        let predefined = match name {
            "lt" => Some("<"),
            "gt" => Some(">"),
            "amp" => Some("&"),
            "apos" => Some("'"),
            "quot" => Some("\""),
            _ => None,
        };
        if let Some(s) = predefined {
            return Ok(s.to_owned());
        }
        if !self.strict
            && let Some(s) = crate::unicode::resolve_entity(name)
        {
            self.note(
                DiagnosticKind::Warning,
                format!("undeclared entity &{name}; resolved as a MathML entity (recovered)"),
            );
            return Ok(s.into_owned());
        }
        Err(omml_err(format!("undeclared entity reference &{name};")))
    }

    /// The next child element of the element named `parent`, or `None` at
    /// its end tag. Text between elements must be whitespace.
    fn next_child(&mut self, parent: &str) -> Result<Option<Elem<'i>>> {
        loop {
            match self.next_item()? {
                Item::Start(e) => return Ok(Some(e)),
                Item::End => return Ok(None),
                Item::Text(t) => {
                    if !is_xml_whitespace(&t) {
                        self.recover(format!("unexpected text {:?} in <{parent}>", truncate(&t)))?;
                    }
                },
                Item::Eof => {
                    return Err(omml_err(format!("unexpected end of input in <{parent}>")));
                },
            }
        }
    }

    /// Consume the rest of an element that was just opened.
    fn skip(&mut self) -> Result<()> {
        let mut depth = 1u32;
        while depth > 0 {
            match self.next_item()? {
                Item::Start(_) => depth += 1,
                Item::End => depth -= 1,
                Item::Text(_) => {},
                Item::Eof => return Err(omml_err("unexpected end of input")),
            }
        }
        Ok(())
    }

    /// Handle an element that is not allowed where it occurs.
    fn unknown(&mut self, el: &Elem<'_>, parent: &str) -> Result<()> {
        let message = format!("unsupported element <{}> in <{parent}>", el.qname());
        if self.strict {
            return Err(omml_err(message));
        }
        self.skip()?;
        self.note(DiagnosticKind::Warning, format!("skipped {message}"));
        Ok(())
    }

    /// Skip a valid property that the AST cannot hold, noting the loss.
    fn drop_property(&mut self, el: &Elem<'_>, parent: &str) -> Result<()> {
        let message = format!(
            "<{}> in <{parent}> has no equivalent in the AST and was dropped",
            el.qname()
        );
        self.skip()?;
        self.info(message);
        Ok(())
    }

    // ── Attribute and property helpers ──────────────────────────────────

    /// The value of the attribute whose local name is `local` (any prefix).
    fn attr(&self, el: &Elem<'_>, local: &str) -> Result<Option<String>> {
        for attr in el.start.attributes() {
            let attr = attr.map_err(|e| self.xml_err(e))?;
            let key = attr.key;
            if key.local_name().into_inner() == local
                && key.prefix().is_none_or(|p| p.into_inner() != "xmlns")
            {
                return Ok(Some(self.attr_value(&attr)?.into_owned()));
            }
        }
        Ok(None)
    }

    /// Read a property element that carries only `val` and no content.
    fn leaf(&mut self, el: &Elem<'_>) -> Result<Option<String>> {
        let val = self.attr(el, "val")?;
        let name = el.qname();
        while let Some(child) = self.next_child(name)? {
            self.unknown(&child, name)?;
        }
        Ok(val)
    }

    /// Report an invalid attribute value; Lenient mode uses `fallback`.
    fn bad_value<T>(&mut self, el: &Elem<'_>, value: &str, fallback: T) -> Result<T> {
        self.recover(format!("invalid value {value:?} for <{}>", el.qname()))?;
        Ok(fallback)
    }

    /// `ST_OnOff`: absent `val` means on.
    fn on_off(&mut self, el: &Elem<'_>) -> Result<bool> {
        match self.leaf(el)?.as_deref() {
            None | Some("1" | "on" | "true") => Ok(true),
            Some("0" | "off" | "false") => Ok(false),
            Some(other) => self.bad_value(el, other, true),
        }
    }

    /// `CT_Char`: at most one character; the empty string means "none".
    fn char_val(&mut self, el: &Elem<'_>) -> Result<Option<String>> {
        let Some(val) = self.leaf(el)? else {
            return self
                .recover(format!("<{}> requires a val attribute", el.qname()))
                .map(|()| None);
        };
        let mut chars = val.chars();
        match (chars.next(), chars.next()) {
            (_, None) => Ok(Some(val)),
            (Some(first), Some(_)) => self.bad_value(el, &val, Some(first.to_string())),
            (None, Some(_)) => unreachable!("a second char implies a first"),
        }
    }

    /// Parse a property element (`m:fPr`, `m:naryPr`, ...). `handle` returns
    /// `true` for the children it consumed; `m:ctrlPr` (formatting of the
    /// control character) is skipped, names in `dropped` are valid but
    /// unrepresentable, and anything else is unknown.
    fn props(
        &mut self,
        name: &'static str,
        dropped: &[&str],
        mut handle: impl FnMut(&mut Self, &Elem<'i>) -> Result<bool>,
    ) -> Result<()> {
        while let Some(child) = self.next_child(name)? {
            if child.ns == Ns::Math {
                if handle(self, &child)? {
                    continue;
                }
                if child.local() == "ctrlPr" {
                    let (size, color) = self.control()?;
                    self.sign_size = size;
                    if color.is_some() && has_sign(name) {
                        self.color = color;
                    }
                    continue;
                }
                if dropped.contains(&child.local()) {
                    self.drop_property(&child, name)?;
                    continue;
                }
            }
            self.unknown(&child, name)?;
        }
        Ok(())
    }

    /// The size and the color of an `m:ctrlPr`, the formatting of an object's
    /// own sign. Word writes one into every object; what else it says is not
    /// kept.
    fn control(&mut self) -> Result<(Option<u32>, Option<[u8; 3]>)> {
        let (mut size, mut color) = (None, None);
        while let Some(child) = self.next_child("m:ctrlPr")? {
            match (child.ns, child.local()) {
                (Ns::Wml, "rPr") => {
                    while let Some(child) = self.next_child("w:rPr")? {
                        if child.ns == Ns::Wml && child.local() == "sz" {
                            size = self
                                .attr(&child, "val")?
                                .as_deref()
                                .and_then(half_points)
                                .map(|size| u32::from(size) * 50);
                        } else if child.ns == Ns::Wml && child.local() == "color" {
                            color = self
                                .attr(&child, "val")?
                                .as_deref()
                                .and_then(parse_hex_color);
                        }
                        self.skip()?;
                    }
                },
                (Ns::Dml, "rPr") => {
                    while let Some(child) = self.next_child("a:rPr")? {
                        if child.ns != Ns::Dml || child.local() != "solidFill" {
                            self.skip()?;
                            continue;
                        }
                        while let Some(child) = self.next_child("a:solidFill")? {
                            let key = match (child.ns, child.local()) {
                                (Ns::Dml, "srgbClr") => "val",
                                (Ns::Dml, "sysClr") => "lastClr",
                                _ => {
                                    self.skip()?;
                                    continue;
                                },
                            };
                            color = self.attr(&child, key)?.as_deref().and_then(parse_hex_color);
                            self.skip()?;
                        }
                    }
                },
                _ => self.skip()?,
            }
        }
        Ok((size, color))
    }

    /// Read an object that has a sign of its own, in the color of its
    /// `m:ctrlPr`. The properties come before the arguments, so that what is
    /// in those knows the color. A sign without a color in an object with one
    /// is black, as Word's automatic color is on a page.
    fn signed(&mut self, object: impl FnOnce(&mut Self) -> Result<NodeId>) -> Result<NodeId> {
        let outer = self.color;
        self.color = outer.map(|_| BLACK);
        self.sign_size = None;
        let id = object(self);
        let own = std::mem::replace(&mut self.color, outer);
        let id = id?;
        Ok(match own {
            Some(color) if own != outer => self.colored(color, id),
            _ => id,
        })
    }

    fn colored(&mut self, [r, g, b]: [u8; 3], content: NodeId) -> NodeId {
        let color = self.arena.push_str(&format!("#{r:02X}{g:02X}{b:02X}"));
        self.arena.push_node(CompactNode::Color { color, content })
    }

    /// Store `id` into an argument slot, refusing duplicates.
    fn set_once(
        &mut self,
        slot: &mut Option<NodeId>,
        id: NodeId,
        child: &str,
        parent: &str,
    ) -> Result<()> {
        if slot.is_some() {
            return self.recover(format!(
                "duplicate <m:{child}> in <{parent}>; the later one was ignored"
            ));
        }
        *slot = Some(id);
        Ok(())
    }

    fn once_props(&mut self, seen: &mut bool, child: &str, parent: &str) -> Result<bool> {
        if *seen {
            self.recover(format!("duplicate <m:{child}> in <{parent}>"))?;
            self.skip()?;
            return Ok(false);
        }
        *seen = true;
        Ok(true)
    }

    // ── Arena helpers ───────────────────────────────────────────────────

    fn empty_row(&mut self) -> NodeId {
        self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY))
    }

    fn group(&mut self, ids: &[NodeId]) -> Result<NodeId> {
        if ids.len() == 1 {
            Ok(ids[0])
        } else {
            let span = checked_span(&mut self.arena, ids)?;
            Ok(self.arena.push_node(CompactNode::Row(span)))
        }
    }

    fn or_empty(&mut self, id: Option<NodeId>) -> NodeId {
        match id {
            Some(id) => id,
            None => self.empty_row(),
        }
    }

    fn is_empty_row(&self, id: NodeId) -> bool {
        matches!(*self.arena.node(id), CompactNode::Row(span) if span.is_empty())
    }

    /// Whether `id` holds nothing: an empty row, or rows of empty rows only.
    fn is_blank(&self, id: NodeId) -> bool {
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            let CompactNode::Row(span) = *self.arena.node(id) else {
                return false;
            };
            stack.extend_from_slice(self.arena.children(span));
        }
        true
    }

    fn symbol(&mut self, kind: SymbolKind, s: &str) -> NodeId {
        let sid = self.arena.push_str(s);
        self.arena.push_node(CompactNode::Symbol(kind, sid))
    }

    // ── Document level ──────────────────────────────────────────────────

    fn begin_equation(&mut self, fragment: bool, doc: &mut Document) {
        let arena = if self.split_arenas {
            let fresh = self.new_arena();
            Some(std::mem::replace(&mut self.arena, fresh))
        } else {
            if doc.equations.is_empty() {
                self.reserve_for_equations();
            }
            None
        };
        // The previous arena (if any) is stashed in the new equation slot and
        // swapped back in `end_equation`.
        doc.equations.push(Equation {
            sizes: RunSizes::default(),
            arena,
            ids: SmallVec::new(),
            fragment,
        });
    }

    /// Reserve the shared arena for the equations in the input still to read,
    /// once the first begins. OMML takes about 25 bytes for each node and 16
    /// for each child list entry, and much less for the text of its runs. The
    /// reserve stops at a fixed ceiling, since the unread input may be
    /// padding or an element that is refused before any math is read; a
    /// larger document grows the arena from there.
    #[cold]
    fn reserve_for_equations(&mut self) {
        let unread = self
            .source
            .len()
            .saturating_sub(self.reader.buffer_position() as usize);
        let eager = AstArena::EAGER_RESERVE_NODES;
        self.arena.reserve_within_node_limit(
            (unread / 24 + 8).min(eager),
            (unread / 16 + 8).min(eager * 2),
            (unread / 16 + 16).min(eager * 2),
        );
    }

    fn end_equation(&mut self, doc: &mut Document) {
        self.gaps.clear();
        // The writer's empty run before a shaded box.
        if std::mem::take(&mut self.shaded)
            && let Some(eq) = doc.equations.last_mut()
            && eq.ids.len() > 1
            && is_empty_argument(&self.arena, eq.ids[0])
        {
            eq.ids.remove(0);
        }
        if self.split_arenas
            && let Some(eq) = doc.equations.last_mut()
            && let Some(outer) = eq.arena.take()
        {
            let equation = std::mem::replace(&mut self.arena, outer);
            self.nodes_created = self.nodes_created.saturating_add(equation.node_count());
            eq.arena = Some(equation);
            eq.sizes = std::mem::take(&mut self.sizes);
        }
    }

    /// Accept one of the host document's transparent content-control
    /// children, refusing duplicates in Strict mode and skipping later ones
    /// in Lenient mode.
    fn once_host_child(&mut self, seen: &mut bool, child: &Elem<'_>, parent: &str) -> Result<bool> {
        if *seen {
            let message = format!("duplicate <{}> in <{parent}>", child.qname());
            self.recover(message)?;
            self.skip()?;
            return Ok(false);
        }
        *seen = true;
        Ok(true)
    }

    /// Drop content-control metadata while making the loss explicit. The
    /// shared AST has no document-host metadata, but the `sdtContent` child is
    /// still parsed below. This deliberately consumes the whole properties
    /// element so math-looking material in a placeholder or tag cannot be
    /// mistaken for equation content.
    fn sdt_metadata(&mut self, el: &Elem<'_>) -> Result<()> {
        let name = el.qname().to_owned();
        self.skip()?;
        self.info(format!(
            "content-control metadata <{name}> has no equivalent in the AST and was dropped"
        ));
        Ok(())
    }

    /// Read the common children of a `w:sdt`. Only its `w:sdtContent` is
    /// passed to the caller; `w:sdtPr` and `w:sdtEndPr` are host metadata, not
    /// equation content. The content callback is the only difference between
    /// a control at document level and one nested in an OMML object.
    fn sdt_container(&mut self, mut content: impl FnMut(&mut Self) -> Result<()>) -> Result<()> {
        let mut seen_pr = false;
        let mut seen_end_pr = false;
        let mut seen_content = false;
        while let Some(child) = self.next_child("w:sdt")? {
            match (child.ns, child.local()) {
                (Ns::Wml, "sdtPr") => {
                    if self.once_host_child(&mut seen_pr, &child, "w:sdt")? {
                        self.sdt_metadata(&child)?;
                    }
                },
                (Ns::Wml, "sdtEndPr") => {
                    if self.once_host_child(&mut seen_end_pr, &child, "w:sdt")? {
                        self.sdt_metadata(&child)?;
                    }
                },
                (Ns::Wml, "sdtContent") => {
                    if self.once_host_child(&mut seen_content, &child, "w:sdt")? {
                        content(self)?;
                    }
                },
                _ => self.unknown(&child, "w:sdt")?,
            }
        }
        Ok(())
    }

    /// Read a `w:sdt` content control at document level.
    fn sdt_top(&mut self, doc: &mut Document, open_fragment: &mut bool) -> Result<()> {
        self.sdt_container(|parser| parser.sdt_top_content(doc, open_fragment))
    }

    /// Read the equation-bearing children of a document-level
    /// `w:sdtContent`. Host runs and paragraphs remain outside this reader's
    /// scope; an OMML container or nested content control is dispatched as
    /// usual so nested controls do not hide equations.
    fn sdt_top_content(&mut self, doc: &mut Document, open_fragment: &mut bool) -> Result<()> {
        while let Some(child) = self.next_child("w:sdtContent")? {
            match (child.ns, child.local()) {
                (Ns::Wml, "p") => self.sdt_top_host_children(&child, doc, open_fragment)?,
                (Ns::Wml, "sdt") => self.top_element(child, doc, open_fragment)?,
                (Ns::Math, "oMath" | "oMathPara") => {
                    self.top_element(child, doc, open_fragment)?;
                },
                (Ns::Math, _) => self.top_element(child, doc, open_fragment)?,
                (Ns::Wml, _) => self.sdt_top_host_children(&child, doc, open_fragment)?,
                _ => self.unknown(&child, "w:sdtContent")?,
            }
        }
        Ok(())
    }

    /// The host paragraph form of a block content control can contain prose,
    /// run properties and equation objects side by side. Traverse only host
    /// containers and OMML equation containers so prose never becomes a math
    /// run and paragraph metadata is never harvested as formula content.
    fn sdt_top_host_children(
        &mut self,
        parent: &Elem<'_>,
        doc: &mut Document,
        open_fragment: &mut bool,
    ) -> Result<()> {
        let name = parent.qname().to_owned();
        while let Some(child) = self.next_host_child(&name)? {
            match (child.ns, child.local()) {
                (Ns::Math, "oMath" | "oMathPara") => {
                    self.top_element(child, doc, open_fragment)?;
                },
                (Ns::Wml, "sdt") => self.top_element(child, doc, open_fragment)?,
                (Ns::Wml, "sdtPr" | "sdtEndPr") => self.sdt_metadata(&child)?,
                (Ns::Wml, "pPr" | "rPr") => self.skip()?,
                (Ns::Wml, "del" | "moveFrom") => {
                    self.skip()?;
                    self.info(
                        "deleted tracked-change content in a content control was skipped".into(),
                    );
                },
                (Ns::Math, _) => self.skip()?,
                _ => self.sdt_top_host_children(&child, doc, open_fragment)?,
            }
        }
        Ok(())
    }

    /// Read a `w:sdt` nested inside an OMML container. Its metadata is
    /// intentionally dropped with an Info diagnostic, while descendants of
    /// `w:sdtContent` continue through the same math-element dispatcher.
    fn sdt_math(&mut self, out: &mut Ids) -> Result<()> {
        self.sdt_container(|parser| parser.sdt_math_content(out))
    }

    /// Read only the content of a `w:sdtContent` nested in math. A direct
    /// `w:sdtContent` is accepted as a transparent fragment as well; the
    /// enclosing `w:sdt` remains responsible for filtering metadata.
    fn sdt_math_content(&mut self, out: &mut Ids) -> Result<()> {
        while let Some(child) = self.next_child("w:sdtContent")? {
            self.math_element(child, "w:sdtContent", out)?;
        }
        Ok(())
    }

    /// The host paragraph walker deliberately ignores ordinary text. Its
    /// caller is interested only in descendant OMML containers, not in the
    /// visible prose around them.
    fn next_host_child(&mut self, parent: &str) -> Result<Option<Elem<'i>>> {
        loop {
            match self.next_item()? {
                Item::Start(e) => return Ok(Some(e)),
                Item::End => return Ok(None),
                Item::Text(_) => {},
                Item::Eof => {
                    return Err(omml_err(format!("unexpected end of input in <{parent}>")));
                },
            }
        }
    }

    fn parse_document(&mut self) -> Result<Document> {
        let mut doc = Document::default();
        let mut open_fragment = false;
        loop {
            match self.next_item()? {
                Item::Eof => break,
                Item::Text(t) => {
                    if !is_xml_whitespace(&t) {
                        self.recover(format!(
                            "unexpected text {:?} outside an equation",
                            truncate(&t)
                        ))?;
                    }
                },
                Item::End => return Err(omml_err("unexpected end tag at top level")),
                Item::Start(el) => self.top_element(el, &mut doc, &mut open_fragment)?,
            }
        }
        if open_fragment {
            self.end_equation(&mut doc);
        }
        Ok(doc)
    }

    fn top_element(
        &mut self,
        el: Elem<'i>,
        doc: &mut Document,
        open_fragment: &mut bool,
    ) -> Result<()> {
        let is_container = el.is_math("oMathPara") || el.is_math("oMath");
        if *open_fragment && (is_container || el.ns != Ns::Math) {
            self.end_equation(doc);
            *open_fragment = false;
        }
        if el.is_math("oMathPara") {
            if doc.paragraph {
                self.recover("more than one <m:oMathPara> in the input".into())?;
            }
            doc.paragraph = true;
            self.style = MathStyle::Display;
            return self.math_paragraph(doc);
        }
        if el.is_math("oMath") {
            self.begin_equation(false, doc);
            let mut ids = Ids::new();
            self.math_content("m:oMath", &mut ids)?;
            if let Some(eq) = doc.equations.last_mut() {
                eq.ids = ids;
            }
            self.end_equation(doc);
            return Ok(());
        }
        if el.is_math("mathPr") {
            // Document-wide math settings (`m:mathPr`, §22.1.2.62).
            return self.drop_property(&el, "the input");
        }
        if el.ns == Ns::Wml && el.local() == "sdt" {
            return self.sdt_top(doc, open_fragment);
        }
        if el.ns == Ns::Wml && el.local() == "sdtContent" {
            return self.sdt_top_content(doc, open_fragment);
        }
        if el.ns == Ns::Math {
            // A bare math object: read it as part of an equation fragment.
            if !*open_fragment {
                self.begin_equation(true, doc);
                *open_fragment = true;
            }
            let mut ids = Ids::new();
            self.math_element(el, "the input", &mut ids)?;
            if let Some(eq) = doc.equations.last_mut() {
                debug_assert!(eq.fragment);
                eq.ids.extend(ids);
            }
            return Ok(());
        }
        let message = format!(
            "unsupported root element <{}>; expected <m:oMathPara> or <m:oMath>",
            el.qname()
        );
        if self.strict {
            return Err(omml_err(message));
        }
        // Lenient: look through foreign wrappers (for example `a14:m`).
        self.note(
            DiagnosticKind::Warning,
            format!("{message} (descended into it)"),
        );
        let name = el.qname().to_owned();
        while let Some(child) = self.next_child(&name)? {
            self.top_element(child, doc, open_fragment)?;
        }
        if *open_fragment {
            self.end_equation(doc);
            *open_fragment = false;
        }
        Ok(())
    }

    fn math_paragraph(&mut self, doc: &mut Document) -> Result<()> {
        let mut seen_pr = false;
        while let Some(child) = self.next_child("m:oMathPara")? {
            if child.is_math("oMathParaPr") {
                if !self.once_props(&mut seen_pr, "oMathParaPr", "m:oMathPara")? {
                    continue;
                }
                let mut jc = None;
                self.props("m:oMathParaPr", &[], |p, c| {
                    if c.local() != "jc" {
                        return Ok(false);
                    }
                    jc = match p.leaf(c)? {
                        None => None,
                        Some(v) => match OmmlJustification::from_omml(&v) {
                            Some(j) => Some(j),
                            None => p.bad_value(c, &v, None)?,
                        },
                    };
                    Ok(true)
                })?;
                doc.justification = jc;
            } else if child.is_math("oMath") {
                self.begin_equation(false, doc);
                let mut ids = Ids::new();
                self.math_content("m:oMath", &mut ids)?;
                if let Some(eq) = doc.equations.last_mut() {
                    eq.ids = ids;
                }
                self.end_equation(doc);
            } else if child.ns == Ns::Wml && child.local() == "sdt" {
                // Word may place a content control directly around an
                // equation inside an `m:oMathPara`. Preserve each descendant
                // equation as its own arena while traversing the wrapper.
                let mut fragment = false;
                self.sdt_top(doc, &mut fragment)?;
            } else {
                self.unknown(&child, "m:oMathPara")?;
            }
        }
        Ok(())
    }

    /// Combine the equations of a non-paragraph parse into one root span.
    fn single_expression(&mut self, doc: Document) -> Result<NodeSpan> {
        if let Some(jc) = doc.justification
            && jc != OmmlJustification::CenterGroup
        {
            self.info(format!(
                "math paragraph justification {:?} is not represented in a single expression; \
                 use OmmlReader::parse_paragraph to keep it",
                jc.as_omml()
            ));
        }
        match doc.equations.len() {
            0 => Ok(NodeSpan::EMPTY),
            1 => {
                let ids = &doc.equations[0].ids;
                checked_span(&mut self.arena, ids)
            },
            n => {
                self.info(format!(
                    "{n} equations of a math paragraph were stacked into one array; \
                     use OmmlReader::parse_paragraph to keep them separate"
                ));
                self.arena.ensure_node_budget(n)?;
                let mut rows = Vec::with_capacity(n);
                for eq in &doc.equations {
                    let span = checked_span(&mut self.arena, &eq.ids)?;
                    rows.push(smallvec::smallvec![
                        self.arena.push_node(CompactNode::Row(span))
                    ]);
                }
                let array = self.build_array(rows, Vec::new(), true)?;
                checked_span(&mut self.arena, &[array])
            },
        }
    }

    // ── Math content ────────────────────────────────────────────────────

    /// Parse the math elements (`EG_OMathElements`) of `parent` up to its
    /// end tag.
    fn math_content(&mut self, parent: &'static str, out: &mut Ids) -> Result<()> {
        while let Some(child) = self.next_child(parent)? {
            self.math_element(child, parent, out)?;
        }
        Ok(())
    }

    /// Parse one element of `EG_OMathElements` (the math objects and the
    /// WordprocessingML paragraph content allowed among them).
    fn math_element(&mut self, el: Elem<'i>, parent: &'static str, out: &mut Ids) -> Result<()> {
        let source_start = el.source_start;
        let before = out.len();
        let result = self.math_element_inner(el, parent, out);
        if self.source_ranges && result.is_ok() && before < out.len() {
            let source_end = self.reader.buffer_position() as usize + self.source_lead;
            for &id in &out[before..] {
                self.arena
                    .set_source_range(id, crate::error::Span::new(source_start, source_end));
            }
        }
        result
    }

    fn math_element_inner(
        &mut self,
        el: Elem<'i>,
        parent: &'static str,
        out: &mut Ids,
    ) -> Result<()> {
        match el.ns {
            Ns::Math => {
                let id = match el.local() {
                    "r" => return self.run(out),
                    "acc" => self.signed(Self::accent)?,
                    "bar" => self.signed(Self::bar)?,
                    "box" => self.boxed()?,
                    "borderBox" => self.signed(Self::border_box)?,
                    "d" => self.signed(Self::delimiter)?,
                    "eqArr" => self.eq_array()?,
                    "f" => self.signed(Self::fraction)?,
                    "func" => self.func()?,
                    "groupChr" => self.signed(Self::group_chr)?,
                    "limLow" => self.limit(false)?,
                    "limUpp" => self.limit(true)?,
                    "m" => self.matrix()?,
                    "nary" => self.signed(Self::nary)?,
                    "phant" => self.phantom()?,
                    "rad" => self.signed(Self::radical)?,
                    "sPre" => self.pre_scripts()?,
                    "sSub" => self.scripts("m:sSub", "sSubPr", false, true)?,
                    "sSup" => self.scripts("m:sSup", "sSupPr", true, false)?,
                    "sSubSup" => self.scripts("m:sSubSup", "sSubSupPr", true, true)?,
                    _ => return self.unknown(&el, parent),
                };
                out.push(id);
                Ok(())
            },
            Ns::Wml => match el.local() {
                // Annotation anchors carry no content (ECMA-376 §17.13).
                "bookmarkStart" | "bookmarkEnd" | "proofErr" | "permStart" | "permEnd"
                | "commentRangeStart" | "commentRangeEnd" | "moveFromRangeStart"
                | "moveFromRangeEnd" | "moveToRangeStart" | "moveToRangeEnd" => self.skip(),
                // Inserted or moved-here content stays (§17.13.5).
                "ins" | "moveTo" => self.math_content("w:ins", out),
                "del" | "moveFrom" => {
                    self.skip()?;
                    self.info("deleted tracked-change content in an equation was skipped".into());
                    Ok(())
                },
                "sdt" => self.sdt_math(out),
                "sdtContent" => self.sdt_math_content(out),
                "r" => self.wml_run(out),
                _ => self.unknown(&el, parent),
            },
            _ => self.unknown(&el, parent),
        }
    }

    /// Parse an argument (`CT_OMathArg`) and return its nodes.
    fn arg(&mut self, name: &'static str) -> Result<Ids> {
        let outer = self.style;
        self.style = argument_style(outer, name);
        // What a name has above, below or beside it is no part of it.
        let in_name = match name {
            "m:fName" => true,
            "m:e" => self.in_name,
            _ => false,
        };
        let outer_name = std::mem::replace(&mut self.in_name, in_name);
        let result = self.arg_content(name);
        self.in_name = outer_name;
        self.style = outer;
        result
    }

    /// Parse a cell of a matrix or a row of an equation array.
    fn cell(&mut self) -> Result<Ids> {
        let outer = self.style;
        self.style = cell_style(outer);
        let outer_name = std::mem::replace(&mut self.in_name, false);
        let result = self.arg_content("m:e");
        self.in_name = outer_name;
        self.style = outer;
        result
    }

    #[inline]
    fn arg_content(&mut self, name: &'static str) -> Result<Ids> {
        let mut out = Ids::new();
        let mut seen_pr = false;
        let uncolored = self.uncolored.len();
        while let Some(child) = self.next_child(name)? {
            if child.is_math("argPr") {
                if self.once_props(&mut seen_pr, "argPr", name)? {
                    self.props("m:argPr", &["argSz"], |_, _| Ok(false))?;
                }
            } else if child.is_math("ctrlPr") {
                self.skip()?;
            } else {
                self.math_element(child, name, &mut out)?;
            }
        }
        self.placeholder =
            matches!(out.as_slice(), &[only] if is_empty_argument(&self.arena, only));
        if self.placeholder {
            out.clear();
        }
        if self.uncolored.len() > uncolored {
            self.blacken(&mut out, uncolored)?;
        }
        Ok(out)
    }

    /// Make the nodes of `out` that are in `uncolored` from `start` on black,
    /// those beside each other as one.
    fn blacken(&mut self, out: &mut Ids, start: usize) -> Result<()> {
        let uncolored = self.uncolored.split_off(start);
        let mut next = uncolored.iter().copied().peekable();
        let mut colored = Ids::new();
        let mut black = Ids::new();
        for id in std::mem::take(out) {
            let uncolored = next.next_if_eq(&id).is_some();
            // `&` is a place in an equation array, and splits its row.
            let mark = uncolored && self.is_alignment_mark(id);
            if uncolored && !mark {
                black.push(id);
                continue;
            }
            if !black.is_empty() {
                let content = self.group(&std::mem::take(&mut black))?;
                colored.push(self.colored(BLACK, content));
            }
            colored.push(if mark { self.colored(BLACK, id) } else { id });
        }
        if !black.is_empty() {
            let content = self.group(&black)?;
            colored.push(self.colored(BLACK, content));
        }
        *out = colored;
        Ok(())
    }

    fn arg_id(&mut self, name: &'static str) -> Result<NodeId> {
        let ids = self.arg(name)?;
        self.group(&ids)
    }

    // ── Runs ────────────────────────────────────────────────────────────

    fn run(&mut self, out: &mut Ids) -> Result<()> {
        let mut props = MathRunProps::default();
        let mut host = HostRunProps::default();
        let mut text = String::new();
        let (mut seen_mpr, mut seen_hpr) = (false, false);
        while let Some(child) = self.next_child("m:r")? {
            match (child.ns, child.local()) {
                (Ns::Math, "rPr") => {
                    if self.once_props(&mut seen_mpr, "rPr", "m:r")? {
                        self.math_run_props(&mut props)?;
                    }
                },
                (Ns::Math, "t") => self.text_content(&child, &mut text)?,
                (Ns::Wml, "rPr") => {
                    if self.once_props(&mut seen_hpr, "rPr", "m:r")? {
                        self.wml_run_props(&mut host)?;
                    }
                },
                (Ns::Dml, "rPr") => {
                    if self.once_props(&mut seen_hpr, "rPr", "m:r")? {
                        self.dml_run_props(&child, &mut host)?;
                    }
                },
                _ => self.unknown(&child, "m:r")?,
            }
        }
        if props.lit {
            self.info("<m:lit> (literal operator text) has no equivalent in the AST".into());
        }
        self.emit_run(&text, &props, &host, out)
    }

    /// A WordprocessingML run inside an equation: plain (non-math) text.
    fn wml_run(&mut self, out: &mut Ids) -> Result<()> {
        let mut host = HostRunProps::default();
        let mut text = String::new();
        let mut seen_pr = false;
        while let Some(child) = self.next_child("w:r")? {
            match (child.ns, child.local()) {
                (Ns::Wml, "rPr") => {
                    if self.once_props(&mut seen_pr, "rPr", "w:r")? {
                        self.wml_run_props(&mut host)?;
                    }
                },
                (Ns::Wml, "t") => self.text_content(&child, &mut text)?,
                _ => self.unknown(&child, "w:r")?,
            }
        }
        let props = MathRunProps {
            nor: true,
            ..MathRunProps::default()
        };
        self.emit_run(&text, &props, &host, out)
    }

    fn text_content(&mut self, el: &Elem<'_>, text: &mut String) -> Result<()> {
        let name = el.qname();
        loop {
            match self.next_item()? {
                Item::Text(t) => text.push_str(&t),
                Item::Start(child) => self.unknown(&child, name)?,
                Item::End => return Ok(()),
                Item::Eof => return Err(omml_err(format!("unexpected end of input in <{name}>"))),
            }
        }
    }

    fn math_run_props(&mut self, props: &mut MathRunProps) -> Result<()> {
        self.props("m:rPr", &["brk"], |p, c| {
            match c.local() {
                "lit" => props.lit = p.on_off(c)?,
                "nor" => props.nor = p.on_off(c)?,
                "aln" => {
                    if p.on_off(c)? {
                        p.info("<m:aln> (alignment point) has no equivalent in the AST".into());
                    }
                },
                "sty" => {
                    props.sty = match p.leaf(c)?.as_deref() {
                        None => None,
                        Some("p") => Some("p"),
                        Some("b") => Some("b"),
                        Some("i") => Some("i"),
                        Some("bi") => Some("bi"),
                        Some(other) => p.bad_value(c, other, None)?,
                    }
                },
                "scr" => {
                    props.scr = match p.leaf(c)?.as_deref() {
                        None => None,
                        Some("roman") => Some("roman"),
                        Some("script") => Some("script"),
                        Some("fraktur") => Some("fraktur"),
                        Some("double-struck") => Some("double-struck"),
                        Some("sans-serif") => Some("sans-serif"),
                        Some("monospace") => Some("monospace"),
                        Some(other) => p.bad_value(c, other, None)?,
                    }
                },
                _ => return Ok(false),
            }
            Ok(true)
        })
    }

    /// Note a host run property the AST cannot hold.
    fn drop_host_property(&mut self, name: &str) {
        self.info(format!(
            "host run property {name} has no equivalent in the AST and was dropped"
        ));
    }

    /// `w:rPr`: keep bold, italic, color and size; other host formatting
    /// (fonts, highlighting, ...) is dropped with a note per property.
    fn wml_run_props(&mut self, host: &mut HostRunProps) -> Result<()> {
        while let Some(child) = self.next_child("w:rPr")? {
            if child.ns != Ns::Wml {
                let name = child.qname().to_owned();
                self.skip()?;
                self.drop_host_property(&format!("<{name}>"));
                continue;
            }
            match child.local() {
                "b" => host.bold = Some(self.on_off(&child)?),
                "i" => host.italic = Some(self.on_off(&child)?),
                "sz" => {
                    let val = self.attr(&child, "val")?;
                    self.skip()?;
                    // ST_HpsMeasure: half points, or a length.
                    host.size = match val.as_deref() {
                        None => None,
                        Some(val) => match half_points(val) {
                            Some(size) => Some(u32::from(size) * 50),
                            // A valid number that is no size.
                            None if val.bytes().all(|b| b.is_ascii_digit()) => {
                                self.info(format!("the run size {val:?} was dropped"));
                                None
                            },
                            None => self.bad_value(&child, val, None)?,
                        },
                    };
                },
                "color" => {
                    let val = self.attr(&child, "val")?;
                    self.skip()?;
                    host.color = match val.as_deref() {
                        None | Some("auto") => None,
                        Some(hex) => match parse_hex_color(hex) {
                            Some(rgb) => Some(rgb),
                            None => self.bad_value(&child, hex, None)?,
                        },
                    };
                },
                local => {
                    self.shaded |= local == "shd";
                    let font = if local == "rFonts" {
                        self.attr(&child, "ascii")?
                    } else {
                        None
                    };
                    let math_font = font.as_deref() == Some(MATH_FONT);
                    let monospace = font.as_deref().is_some_and(is_monospace_font);
                    let name = child.qname().to_owned();
                    self.skip()?;
                    if math_font {
                        host.math_font = Some(name);
                    } else if monospace {
                        host.monospace = Some(name);
                    } else {
                        self.drop_host_property(&format!("<{name}>"));
                    }
                },
            }
        }
        Ok(())
    }

    /// `a:rPr` (DrawingML text run properties, ECMA-376 §21.1.2.3.9).
    fn dml_run_props(&mut self, el: &Elem<'_>, host: &mut HostRunProps) -> Result<()> {
        let xsd_bool = |v: Option<String>| matches!(v.as_deref(), Some("1" | "true"));
        host.bold = self.attr(el, "b")?.map(|v| xsd_bool(Some(v)));
        host.italic = self.attr(el, "i")?.map(|v| xsd_bool(Some(v)));
        host.size = match self.attr(el, "sz")?.as_deref() {
            None => None,
            Some(value) => match drawing_points(value) {
                Some(size) => Some(size),
                None => self.bad_value(el, value, None)?,
            },
        };
        let mut dropped: SmallVec<[String; 4]> = SmallVec::new();
        for attr in el.start.attributes() {
            let attr = attr.map_err(|e| self.xml_err(e))?;
            let key = attr.key.into_inner();
            if !matches!(key, "b" | "i" | "sz") && !key.starts_with("xmlns") {
                dropped.push(key.to_owned());
            }
        }
        for key in dropped {
            self.drop_host_property(&format!("a:rPr@{key}"));
        }
        while let Some(child) = self.next_child("a:rPr")? {
            if child.ns == Ns::Dml && child.local() == "solidFill" {
                while let Some(color) = self.next_child("a:solidFill")? {
                    let value = match (color.ns, color.local()) {
                        (Ns::Dml, "srgbClr") => self.attr(&color, "val")?,
                        (Ns::Dml, "sysClr") => self.attr(&color, "lastClr")?,
                        _ => None,
                    };
                    self.skip()?;
                    match value.as_deref().map(|v| (v, parse_hex_color(v))) {
                        Some((_, Some(rgb))) => host.color = Some(rgb),
                        Some((v, None)) => host.color = self.bad_value(&color, v, None)?,
                        None => self.info(format!(
                            "run color <{}> cannot be resolved to RGB and was dropped",
                            color.qname()
                        )),
                    }
                }
            } else {
                let font = if child.ns == Ns::Dml && child.local() == "latin" {
                    self.attr(&child, "typeface")?
                } else {
                    None
                };
                let math_font = font.as_deref() == Some(MATH_FONT);
                let monospace = font.as_deref().is_some_and(is_monospace_font);
                let name = child.qname().to_owned();
                self.skip()?;
                if math_font {
                    host.math_font = Some(name);
                } else if monospace {
                    host.monospace = Some(name);
                } else {
                    self.drop_host_property(&format!("<{name}>"));
                }
            }
        }
        Ok(())
    }

    fn emit_run(
        &mut self,
        text: &str,
        props: &MathRunProps,
        host: &HostRunProps,
        out: &mut Ids,
    ) -> Result<()> {
        // Normal text in the font of mathematics is the writer's comma that is
        // no punctuation mark (`{,}`), its number that starts with its point or
        // its operator that is an ordinary atom, which Word would space in a
        // math run, or an arrow as long as its label.
        let arrow = unstretched(text);
        let in_math_font = props.nor && host.math_font.is_some();
        let star = in_math_font && text == "\u{2605}";
        let gap = in_math_font && is_equation_gap(text);
        let math = in_math_font
            && host.text_style() == TextStyle::Normal
            && (text == ","
                || is_point_number(text)
                || arrow.is_some()
                || lone_operator_kind(text).is_some());
        if let Some(name) = &host.math_font
            && !(math || star || gap)
        {
            self.drop_host_property(&format!("<{name}>"));
        }
        let monospace = props.nor && host.text_style() == TextStyle::Normal;
        if let Some(name) = &host.monospace
            && !monospace
        {
            self.drop_host_property(&format!("<{name}>"));
        }
        if text.is_empty() {
            return Ok(());
        }
        // The color that the run does not have from what it is in.
        let color = host.color.filter(|_| host.color != self.color);
        // A run without a color is black, and is made so with those beside it
        // at the end of the argument: they may be parts of one name or number.
        let uncolored = host.color.is_none()
            && self.color.is_some_and(|outer| outer != BLACK)
            && !gap
            && !text.chars().all(is_invisible_char);
        self.arena.ensure_node_budget(1)?;
        let mut ids = Ids::new();
        let last = out.last().copied();
        // The color of the run before is interned once, and before its
        // letters: `join_name` needs them to be the last string.
        let color = color.map(|[r, g, b]| {
            let color = format!("#{r:02X}{g:02X}{b:02X}");
            match last.map(|last| *self.arena.node(last)) {
                Some(CompactNode::Color {
                    color: before,
                    content,
                }) if self.arena.str_val(before) == color => (before, Some(content)),
                _ => (self.arena.push_str(&color), None),
            }
        });
        let strings = self.arena.string_count();
        if props.nor {
            let sid = self.arena.push_str(text);
            let node = match text {
                // The star is in normal text because Word has none in math.
                "\u{2605}" if star => CompactNode::Symbol(SymbolKind::Ordinary, sid),
                _ if !math && monospace && host.monospace.is_some() => {
                    CompactNode::Text(TextStyle::Monospace, sid)
                },
                _ if !math => CompactNode::Text(host.text_style(), sid),
                "," => CompactNode::MathAtom {
                    atom_type: MathAtomType::Ord,
                    content: self
                        .arena
                        .push_node(CompactNode::Symbol(SymbolKind::Punctuation, sid)),
                },
                _ => match (arrow, lone_operator_kind(text)) {
                    (Some(arrow), _) => {
                        let sid = self.arena.push_str(arrow.encode_utf8(&mut [0; 4]));
                        CompactNode::Symbol(SymbolKind::Relation, sid)
                    },
                    (None, Some(kind)) => CompactNode::MathAtom {
                        atom_type: MathAtomType::Ord,
                        content: self.arena.push_node(CompactNode::Symbol(kind, sid)),
                    },
                    (None, None) => CompactNode::Number(sid),
                },
            };
            let mut id = self.arena.push_node(node);
            if star && host.bold == Some(true) {
                id = self.styled(TextStyle::BoldItalic, id)?;
            }
            if gap {
                self.gaps.insert(id);
            }
            ids.push(id);
        } else {
            let style = props.style();
            self.bold_run = host.bold == Some(true);
            self.tokenize(
                text,
                host.number_style(style),
                host.math_style(style),
                &mut ids,
            )?;
        }
        // After a comma or a colon, the writer's U+200B only makes Word set the
        // space of a punctuation mark.
        let mut before = last;
        ids.retain(|id| {
            let mark = is_empty_argument(&self.arena, *id)
                && before.is_some_and(|before| is_comma_or_colon(&self.arena, before));
            if !mark {
                before = Some(*id);
            }
            !mark
        });
        if ids.is_empty() {
            return Ok(());
        }
        let last_uncolored = last.is_some() && self.uncolored.last().copied() == last;
        if self.in_name && color.is_none() && uncolored == last_uncolored {
            self.join_name(host.size, strings, &mut ids, out)?;
            if uncolored && out.last().copied() != last {
                self.uncolored.pop();
            }
        }
        if let Some((_, Some(content))) = color
            && self.in_name
        {
            // A part of a name in the color of the part before it.
            let mut before = Ids::new();
            before.push(content);
            self.join_name(host.size, strings, &mut ids, &mut before)?;
            if before.is_empty() {
                out.pop();
            }
        }
        if uncolored {
            self.uncolored.extend_from_slice(&ids);
        }
        match host.size {
            Some(size) => {
                let style = self.style;
                self.sizes
                    .runs
                    .get_or_insert_default()
                    .sized
                    .extend(ids.iter().map(|&id| (id, style, size)));
            },
            None => self.sizes.unsized_runs = true,
        }
        match color {
            // One wrapper per token, matching the writer's one run per token.
            Some((color, _)) => {
                for content in ids {
                    self.arena.check_limits()?;
                    out.push(self.arena.push_node(CompactNode::Color { color, content }));
                }
            },
            None => out.extend(ids),
        }
        Ok(())
    }

    /// Split the text of a math run into numbers, letter runs, symbols and
    /// spaces. Mathematical alphanumeric characters (U+1D400 block, as
    /// written by PowerPoint) are decoded into a base letter plus a style.
    fn tokenize(
        &mut self,
        text: &str,
        number_style: Option<TextStyle>,
        text_style: Option<TextStyle>,
        out: &mut Ids,
    ) -> Result<()> {
        // The OMML writer keeps compound limit names such as `lim\u{2009}sup`
        // in one math run.  The thin space is otherwise tokenized as an
        // ordinary `Space`, which splits the operator on reimport and loses
        // its movable-limit metadata.  Recognize only the canonical named
        // limit spellings here so an authored arbitrary identifier remains a
        // normal run.
        if matches!(text_style, None | Some(TextStyle::Normal))
            && text.contains('\u{2009}')
            && crate::unicode::symbols::operator_has_limits(text)
        {
            let sid = self.arena.push_str(text);
            out.push(self.arena.push_node(CompactNode::Operator {
                name: sid,
                limits: LimitStyle::Default,
            }));
            return Ok(());
        }
        // The writer's `\bmod`: the name between its two 5mu spaces, in one
        // run of the style it is in.
        if text == BMOD
            && let Some(style) = text_style
        {
            let name = self.arena.push_str("mod");
            let content = self.arena.push_node(CompactNode::Operator {
                name,
                limits: LimitStyle::SubSup,
            });
            let mut id = self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Bin,
                content,
            });
            if style != TextStyle::Normal {
                let span = self.arena.push_children(&[id])?;
                id = self.arena.push_node(CompactNode::Styled(style, span));
            }
            out.push(id);
            return Ok(());
        }
        let chars: Vec<(char, char, Option<TextStyle>)> = text
            .chars()
            .map(
                |c| match crate::unicode::unstyled_char(c).or_else(|| unstyled_greek(c)) {
                    Some((base, st)) => (c, base, Some(st)),
                    None => (c, c, None),
                },
            )
            .collect();
        let mut i = 0;
        let mut buf = String::new();
        while i < chars.len() {
            self.arena.check_limits()?;
            let (orig, base, cstyle) = chars[i];
            if let Some(width) = space_width(orig) {
                out.push(self.arena.push_node(CompactNode::Space(width)));
                i += 1;
            } else if orig.is_whitespace() {
                buf.clear();
                while i < chars.len()
                    && chars[i].0.is_whitespace()
                    && space_width(chars[i].0).is_none()
                {
                    buf.push(chars[i].0);
                    i += 1;
                }
                let sid = self.arena.push_str(&buf);
                out.push(
                    self.arena
                        .push_node(CompactNode::Text(TextStyle::Normal, sid)),
                );
            } else if base.is_ascii_digit()
                || base == '.'
                    && chars
                        .get(i + 1)
                        .is_some_and(|&(_, next, st)| next.is_ascii_digit() && st == cstyle)
            {
                // A number may start with its point (`.5`), as in TeX.
                buf.clear();
                while i < chars.len() {
                    let (_, b, st) = chars[i];
                    let digit = b.is_ascii_digit() && st == cstyle;
                    let sep = matches!(b, '.' | ',')
                        && chars
                            .get(i + 1)
                            .is_some_and(|&(_, nb, nst)| nb.is_ascii_digit() && nst == cstyle);
                    if !(digit || sep) {
                        break;
                    }
                    buf.push(b);
                    i += 1;
                }
                let sid = self.arena.push_str(&buf);
                let number = self.arena.push_node(CompactNode::Number(sid));
                // Host math-run italics/bold apply to identifiers, while a
                // numeric literal remains upright unless m:rPr explicitly
                // styles the number.
                let id = match cstyle.or(number_style) {
                    None | Some(TextStyle::Normal) => number,
                    Some(st) => self.styled(st, number)?,
                };
                out.push(id);
            } else if base.is_alphabetic() {
                buf.clear();
                while i < chars.len() && chars[i].1.is_alphabetic() && chars[i].2 == cstyle {
                    buf.push(chars[i].1);
                    i += 1;
                }
                self.letters(&buf, cstyle.or(text_style), out)?;
            } else {
                let mut tmp = [0u8; 4];
                // Word's sign as large as TeX's `\bullet`.
                let orig = if orig == '\u{2022}' { '\u{2219}' } else { orig };
                let sym = self.symbol(classify_op_char(orig), orig.encode_utf8(&mut tmp));
                let id = match text_style {
                    None | Some(TextStyle::Normal | TextStyle::Italic) => sym,
                    // `\mathbf` has no effect on it in TeX, and `\boldsymbol`
                    // has. The writer tells them apart by the run's `w:b`.
                    Some(TextStyle::Bold)
                        if self.bold_run && is_slanted_by_office(orig.encode_utf8(&mut tmp)) =>
                    {
                        self.styled(TextStyle::BoldItalic, sym)?
                    },
                    Some(st) => self.styled(st, sym)?,
                };
                out.push(id);
                i += 1;
            }
        }
        Ok(())
    }

    fn styled(&mut self, style: TextStyle, id: NodeId) -> Result<NodeId> {
        let span = checked_span(&mut self.arena, &[id])?;
        Ok(self.arena.push_node(CompactNode::Styled(style, span)))
    }

    /// Join the letters that start the run read into `ids`, in size `size`, to
    /// those that end `out`: the name of a function may be in several runs
    /// (`er` and `f`). The run was read after the first `strings` interned
    /// strings.
    fn join_name(
        &mut self,
        size: Option<u32>,
        strings: usize,
        ids: &mut Ids,
        out: &mut Ids,
    ) -> Result<()> {
        let (Some(&last), Some(&first)) = (out.last(), ids.first()) else {
            return Ok(());
        };
        let sized = |&(id, _, size)| (id == last).then_some(size);
        let runs = self.sizes.runs.as_deref();
        let last_size = runs.and_then(|runs| runs.sized.last()).and_then(sized);
        let (Some((before, style)), Some((after, same))) = (self.word(last), self.word(first))
        else {
            return Ok(());
        };
        if style != same || last_size != size {
            return Ok(());
        }
        // A name in many runs grows by a run at a time. Where the letters
        // before are the last string interned before the run, and the run
        // interns only its letters, the two strings are joined in place
        // instead of copying the whole name again for each run. `letters`
        // would intern the same text: it changes letters only of a word in
        // italic, and two nonempty strings never make a lone Greek capital.
        if style != Some(TextStyle::Italic)
            && after.index() == strings
            && self.arena.string_count() == strings + 1
            && !self.arena.str_val(before).is_empty()
            && !self.arena.str_val(after).is_empty()
            && let Some(sid) = self.arena.join_last_strings(before)
        {
            self.arena.ensure_node_budget(1)?;
            let is_operator = crate::unicode::symbols::is_operator_command(self.arena.str_val(sid));
            let joined = self.letter_node(sid, style, is_operator)?;
            out.pop();
            ids[0] = joined;
            return Ok(());
        }
        let text = format!(
            "{}{}",
            self.arena.str_val(before),
            self.arena.str_val(after)
        );
        let mut joined = Ids::new();
        self.letters(&text, style, &mut joined)?;
        out.pop();
        ids.remove(0);
        ids.insert_many(0, joined);
        Ok(())
    }

    /// The letters of a word and their style.
    fn word(&self, id: NodeId) -> Option<(crate::ast::compact::StrId, Option<TextStyle>)> {
        let (id, style) = match *self.arena.node(id) {
            CompactNode::Styled(style, span) if span.len() == 1 => {
                (self.arena.children(span)[0], Some(style))
            },
            _ => (id, None),
        };
        match *self.arena.node(id) {
            CompactNode::Identifier(sid) => Some((sid, style)),
            _ => None,
        }
    }

    /// Classify a run of letters. Without an explicit style (math italic)
    /// or with upright style, a known function name becomes an operator. The
    /// letters of an italic run are identifiers of their own; those of a run in
    /// another style (upright, bold, bold italic or a script) are one in it.
    fn letters(&mut self, text: &str, style: Option<TextStyle>, out: &mut Ids) -> Result<()> {
        self.arena.ensure_node_budget(1)?;
        // Word draws Greek capitals upright unless the run says italic, as
        // TeX does (`\Gamma`, not `\varGamma`).
        let (text, style) = match style {
            Some(TextStyle::Italic) => (italic_greek_capitals(text), style),
            Some(TextStyle::Normal) if is_lone_greek_capital(text) => (text.into(), None),
            _ => (text.into(), style),
        };
        let text = &*text;
        let sid = self.arena.push_str(text);
        let is_operator =
            text.chars().count() > 1 && crate::unicode::symbols::is_operator_command(text);
        // Italic, which is Word's default ([MS-OI29500] 2.1.1705): a run
        // has no word to keep together, each letter is a variable. The name
        // of a function is one, whatever its style.
        let split = match style {
            None => !is_operator,
            Some(TextStyle::Italic) => true,
            _ => false,
        };
        if split && !self.in_name {
            let mut letter = [0u8; 4];
            for c in text.chars() {
                self.arena.check_limits()?;
                let sid = self.arena.push_str(c.encode_utf8(&mut letter));
                out.push(self.arena.push_node(CompactNode::Identifier(sid)));
            }
            return Ok(());
        }
        let id = self.letter_node(sid, style, is_operator)?;
        out.push(id);
        Ok(())
    }

    /// The node of letters interned as `sid` that are one word in `style`.
    fn letter_node(
        &mut self,
        sid: crate::ast::compact::StrId,
        style: Option<TextStyle>,
        is_operator: bool,
    ) -> Result<NodeId> {
        Ok(match style {
            None | Some(TextStyle::Normal) if is_operator => {
                let limits =
                    if crate::unicode::symbols::operator_has_limits(self.arena.str_val(sid)) {
                        LimitStyle::Default
                    } else {
                        LimitStyle::SubSup
                    };
                self.arena
                    .push_node(CompactNode::Operator { name: sid, limits })
            },
            None | Some(TextStyle::Italic) => self.arena.push_node(CompactNode::Identifier(sid)),
            Some(st) => {
                let ident = self.arena.push_node(CompactNode::Identifier(sid));
                self.styled(st, ident)?
            },
        })
    }

    // ── Math objects ────────────────────────────────────────────────────

    /// `m:acc` (§22.1.2.1): `accPr{chr}`, `e`.
    fn accent(&mut self) -> Result<NodeId> {
        let mut chr = Some("\u{0302}".to_owned());
        let mut mark = None;
        let mut base = None;
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:acc")? {
            match (c.ns, c.local()) {
                (Ns::Math, "accPr") => {
                    if self.once_props(&mut seen_pr, "accPr", "m:acc")? {
                        self.props("m:accPr", &[], |p, c| {
                            if c.local() != "chr" {
                                return Ok(false);
                            }
                            chr = p.char_val(c)?;
                            Ok(true)
                        })?;
                        mark = self.sign_size.take();
                    }
                },
                (Ns::Math, "e") => {
                    let id = self.arg_id("m:e")?;
                    self.set_once(&mut base, id, "e", "m:acc")?;
                },
                _ => self.unknown(&c, "m:acc")?,
            }
        }
        let base = self.or_empty(base);
        match chr.and_then(|s| s.chars().next()) {
            Some(accent) => {
                let id = self.arena.push_node(CompactNode::Accent {
                    base,
                    accent,
                    // Word draws these three below the base.
                    position: if matches!(accent, '\u{23B5}' | '\u{23DD}' | '\u{23DF}') {
                        AccentPosition::Below
                    } else {
                        AccentPosition::Above
                    },
                    wide: false,
                });
                if let Some(size) = mark {
                    self.sizes
                        .runs
                        .get_or_insert_default()
                        .signs
                        .push((id, self.style, size));
                }
                Ok(id)
            },
            None => Ok(base),
        }
    }

    /// `m:bar` (§22.1.2.7): `barPr{pos}` (default `bot`), `e`.
    fn bar(&mut self) -> Result<NodeId> {
        let mut top = false;
        let mut base = None;
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:bar")? {
            match (c.ns, c.local()) {
                (Ns::Math, "barPr") => {
                    if self.once_props(&mut seen_pr, "barPr", "m:bar")? {
                        self.props("m:barPr", &[], |p, c| {
                            if c.local() != "pos" {
                                return Ok(false);
                            }
                            top = p.top_bot(c, false)?;
                            Ok(true)
                        })?;
                    }
                },
                (Ns::Math, "e") => {
                    let id = self.arg_id("m:e")?;
                    self.set_once(&mut base, id, "e", "m:bar")?;
                },
                _ => self.unknown(&c, "m:bar")?,
            }
        }
        let base = self.or_empty(base);
        let line = self.symbol(SymbolKind::Ordinary, "\u{203E}");
        Ok(self.arena.push_node(if top {
            CompactNode::Overscript {
                base,
                over: line,
                movable_limits: false,
            }
        } else {
            CompactNode::Underscript {
                base,
                under: line,
                movable_limits: false,
            }
        }))
    }

    /// `ST_TopBot`; returns `true` for `top`.
    fn top_bot(&mut self, el: &Elem<'_>, default_top: bool) -> Result<bool> {
        match self.leaf(el)?.as_deref() {
            Some("top") => Ok(true),
            Some("bot") => Ok(false),
            None => self
                .recover(format!("<{}> requires a val attribute", el.qname()))
                .map(|()| default_top),
            Some(other) => self.bad_value(el, other, default_top),
        }
    }

    /// `m:box` (§22.1.2.13): a grouped object, read as an ordinary atom, or
    /// as an operator atom when `m:opEmu` is on. One at which a line can break
    /// is a binary operator, or the sign that the writer has in it.
    fn boxed(&mut self) -> Result<NodeId> {
        let (mut op_emu, mut breaks) = (false, false);
        let mut content = None;
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:box")? {
            match (c.ns, c.local()) {
                (Ns::Math, "boxPr") => {
                    if self.once_props(&mut seen_pr, "boxPr", "m:box")? {
                        self.props("m:boxPr", &["brk"], |p, c| {
                            match c.local() {
                                "opEmu" => op_emu = p.on_off(c)?,
                                // On by default; turning it off cannot be kept.
                                "noBreak" => breaks = !p.on_off(c)?,
                                "diff" | "aln" => {
                                    if p.on_off(c)? {
                                        p.info(format!(
                                            "<m:{}> in <m:boxPr> has no equivalent in the AST",
                                            c.local()
                                        ));
                                    }
                                },
                                _ => return Ok(false),
                            }
                            Ok(true)
                        })?;
                    }
                },
                (Ns::Math, "e") => {
                    let id = self.arg_id("m:e")?;
                    self.set_once(&mut content, id, "e", "m:box")?;
                },
                _ => self.unknown(&c, "m:box")?,
            }
        }
        let content = self.or_empty(content);
        if breaks && !op_emu {
            self.info("<m:noBreak m:val=\"off\"> in <m:boxPr> has no equivalent in the AST".into());
        }
        if breaks && op_emu {
            if let Some(sign) = self.boxed_sign(content) {
                return Ok(sign);
            }
            return Ok(self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Bin,
                content,
            }));
        }
        // The writer boxes an ordinary operator glyph (`\dag`, `\mathord{\lneqq}`)
        // so it does not read back with its symbol-table class.
        if !op_emu && let Some(symbol) = self.boxed_operator_glyph(content) {
            return Ok(symbol);
        }
        let atom_type = if op_emu {
            MathAtomType::Op
        } else {
            MathAtomType::Ord
        };
        Ok(self
            .arena
            .push_node(CompactNode::MathAtom { atom_type, content }))
    }

    /// The relation or binary operator that Word only spaces as one in a box.
    fn boxed_sign(&mut self, content: NodeId) -> Option<NodeId> {
        let mut id = content;
        if let CompactNode::Row(span) = *self.arena.node(id) {
            let &[only] = self.arena.children(span) else {
                return None;
            };
            id = only;
        }
        let (CompactNode::Symbol(_, sid) | CompactNode::Identifier(sid)) = *self.arena.node(id)
        else {
            return None;
        };
        let kind = match self.arena.str_val(sid) {
            ":" => SymbolKind::Relation,
            "\u{29B5}" | "\u{25EF}" => SymbolKind::BinaryOp,
            _ => return None,
        };
        Some(self.arena.push_node(CompactNode::Symbol(kind, sid)))
    }

    /// The ordinary symbol a box holding only one table-classed operator glyph
    /// stands for, if `content` is such a glyph (directly or in a one-item row).
    fn boxed_operator_glyph(&mut self, content: NodeId) -> Option<NodeId> {
        let mut id = content;
        if let CompactNode::Row(span) = *self.arena.node(id) {
            let &[only] = self.arena.children(span) else {
                return None;
            };
            id = only;
        }
        let CompactNode::Symbol(_, sid) = *self.arena.node(id) else {
            return None;
        };
        let mut chars = self.arena.str_val(sid).chars();
        let ch = chars.next()?;
        (chars.as_str().is_empty()
            && ch != '\u{2016}'
            && crate::unicode::symbols::operator_glyph_kind(ch).is_some())
        .then(|| {
            self.arena
                .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid))
        })
    }

    /// `m:borderBox` (§22.1.2.11). Strikes over a box whose four sides are
    /// hidden are a cancellation; strikes over a visible box are a
    /// cancellation inside a box.
    fn border_box(&mut self) -> Result<NodeId> {
        let mut hide = [false; 4];
        let mut strikes = [false; 4]; // H, V, BLTR, TLBR
        let mut content = None;
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:borderBox")? {
            match (c.ns, c.local()) {
                (Ns::Math, "borderBoxPr") => {
                    if self.once_props(&mut seen_pr, "borderBoxPr", "m:borderBox")? {
                        self.props("m:borderBoxPr", &[], |p, c| {
                            let slot = match c.local() {
                                "hideTop" => &mut hide[0],
                                "hideBot" => &mut hide[1],
                                "hideLeft" => &mut hide[2],
                                "hideRight" => &mut hide[3],
                                "strikeH" => &mut strikes[0],
                                "strikeV" => &mut strikes[1],
                                "strikeBLTR" => &mut strikes[2],
                                "strikeTLBR" => &mut strikes[3],
                                _ => return Ok(false),
                            };
                            *slot = p.on_off(c)?;
                            Ok(true)
                        })?;
                    }
                },
                (Ns::Math, "e") => {
                    let id = self.arg_id("m:e")?;
                    self.set_once(&mut content, id, "e", "m:borderBox")?;
                },
                _ => self.unknown(&c, "m:borderBox")?,
            }
        }
        let mut node = self.or_empty(content);
        let mut kinds: SmallVec<[StrokeKind; 3]> = SmallVec::new();
        if strikes[2] && strikes[3] {
            kinds.push(StrokeKind::Cross);
        } else if strikes[2] {
            kinds.push(StrokeKind::Forward);
        } else if strikes[3] {
            kinds.push(StrokeKind::Backward);
        }
        if strikes[0] {
            kinds.push(StrokeKind::Horizontal);
        }
        if strikes[1] {
            kinds.push(StrokeKind::Vertical);
        }
        for stroke in kinds {
            node = self.arena.push_node(CompactNode::Cancel {
                stroke,
                content: node,
            });
        }
        let all_hidden = hide.iter().all(|&h| h);
        let actuarial = hide == [false, true, true, false] && strikes == [false; 4];
        if actuarial {
            node = self.arena.push_node(CompactNode::Actuarial {
                content: node,
                text_mode: false,
            });
        } else if !all_hidden {
            if hide.iter().any(|&h| h) {
                self.info(
                    "partially hidden <m:borderBox> sides are not represented; read as a full box"
                        .into(),
                );
            }
            let empty = self.arena.push_str("");
            node = self.arena.push_node(CompactNode::Boxed {
                content: node,
                bg_color: empty,
                border_color: empty,
                shape: crate::ast::BoxShape::Framed,
            });
        }
        Ok(node)
    }

    /// `m:d` (§22.1.2.24): `dPr{begChr, sepChr, endChr, grow, shp}`, `e+`.
    /// Defaults: `(`, `|`, `)`; an empty value means no character.
    fn delimiter(&mut self) -> Result<NodeId> {
        let mut open = "(".to_owned();
        let mut close = ")".to_owned();
        let mut sep = "|".to_owned();
        let mut elements: SmallVec<[NodeId; 4]> = SmallVec::new();
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:d")? {
            match (c.ns, c.local()) {
                (Ns::Math, "dPr") => {
                    if self.once_props(&mut seen_pr, "dPr", "m:d")? {
                        self.props("m:dPr", &["shp"], |p, c| {
                            let slot = match c.local() {
                                "begChr" => &mut open,
                                "endChr" => &mut close,
                                "sepChr" => &mut sep,
                                "grow" => {
                                    if !p.on_off(c)? {
                                        p.info("non-growing delimiters (<m:grow m:val=\"off\">) are not represented".into());
                                    }
                                    return Ok(true);
                                },
                                _ => return Ok(false),
                            };
                            *slot = p.char_val(c)?.unwrap_or_default();
                            Ok(true)
                        })?;
                    }
                },
                (Ns::Math, "e") => {
                    let id = self.arg_id("m:e")?;
                    elements.push(id);
                },
                _ => self.unknown(&c, "m:d")?,
            }
        }
        let mut content: Ids = SmallVec::new();
        let sep_sid = self.arena.push_str(&sep);
        for (idx, &id) in elements.iter().enumerate() {
            if idx > 0 {
                content.push(self.arena.push_node(CompactNode::Middle(sep_sid)));
            }
            // An element is a list of the fence, not a group in it.
            match *self.arena.node(id) {
                CompactNode::Row(span) => content.extend_from_slice(self.arena.children(span)),
                _ => content.push(id),
            }
        }
        let content = checked_span(&mut self.arena, &content)?;
        let open = self.arena.push_str(&open);
        let close = self.arena.push_str(&close);
        Ok(self.arena.push_node(CompactNode::Fenced {
            open,
            close,
            content,
        }))
    }

    /// `m:eqArr` (§22.1.2.34): a single-column, centred stack of equations,
    /// read as an array with equation-array row spacing (`add_jot`).
    fn eq_array(&mut self) -> Result<NodeId> {
        let mut rows = Vec::new();
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:eqArr")? {
            match (c.ns, c.local()) {
                (Ns::Math, "eqArrPr") => {
                    if self.once_props(&mut seen_pr, "eqArrPr", "m:eqArr")? {
                        self.props(
                            "m:eqArrPr",
                            &["baseJc", "maxDist", "objDist", "rSpRule", "rSp"],
                            |_, _| Ok(false),
                        )?;
                    }
                },
                (Ns::Math, "e") => {
                    let ids = self.cell()?;
                    // `&` in a row's text marks an alignment point (the
                    // convention Word uses for equation arrays): split the
                    // row into cells at each one.
                    let mut cells: SmallVec<[NodeId; 4]> = SmallVec::new();
                    let mut start = 0;
                    for end in 0..=ids.len() {
                        if end == ids.len() || self.is_alignment_mark(ids[end]) {
                            // The space between two equations, which TeX sets
                            // itself.
                            let mut last = end;
                            if end < ids.len()
                                && cells.len() % 2 == 1
                                && end > start
                                && self.gaps.contains(&ids[end - 1])
                            {
                                last -= 1;
                            }
                            let span = checked_span(&mut self.arena, &ids[start..last])?;
                            cells.push(self.arena.push_node(CompactNode::Row(span)));
                            start = end + 1;
                        }
                    }
                    rows.push(cells);
                },
                _ => self.unknown(&c, "m:eqArr")?,
            }
        }
        // Aligned columns alternate right- and left-aligned, as in amsmath's
        // `aligned`; without alignment points the rows are centred.
        let widest = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let columns = if widest > 1 {
            (0..widest)
                .map(|i| {
                    if i % 2 == 0 {
                        ColumnAlign::Right
                    } else {
                        ColumnAlign::Left
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        self.build_array(rows, columns, true)
    }

    /// A top-level `&` symbol (possibly colored) in an equation-array row.
    fn is_alignment_mark(&self, id: NodeId) -> bool {
        let id = match *self.arena.node(id) {
            CompactNode::Color { content, .. } => content,
            _ => id,
        };
        matches!(*self.arena.node(id), CompactNode::Symbol(_, sid) if self.arena.str_val(sid) == "&")
    }

    /// `m:f` (§22.1.2.36): `fPr{type}`, `num`, `den`.
    fn fraction(&mut self) -> Result<NodeId> {
        let mut kind = FractionKind::Normal;
        let (mut num, mut den) = (None, None);
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:f")? {
            match (c.ns, c.local()) {
                (Ns::Math, "fPr") => {
                    if self.once_props(&mut seen_pr, "fPr", "m:f")? {
                        self.props("m:fPr", &[], |p, c| {
                            if c.local() != "type" {
                                return Ok(false);
                            }
                            kind = match p.leaf(c)?.as_deref() {
                                Some("bar") => FractionKind::Normal,
                                Some("noBar") => FractionKind::NoBar,
                                Some("skw") => FractionKind::Skewed,
                                Some("lin") => FractionKind::Linear,
                                Some(other) => p.bad_value(c, other, FractionKind::Normal)?,
                                None => p
                                    .recover("<m:type> requires a val attribute".into())
                                    .map(|()| FractionKind::Normal)?,
                            };
                            Ok(true)
                        })?;
                    }
                },
                (Ns::Math, "num") => {
                    let outer = self.style;
                    self.style = kind.forced_style().unwrap_or(outer);
                    let id = self.arg_id("m:num");
                    self.style = outer;
                    let id = id?;
                    self.set_once(&mut num, id, "num", "m:f")?;
                },
                (Ns::Math, "den") => {
                    let outer = self.style;
                    self.style = kind.forced_style().unwrap_or(outer);
                    let id = self.arg_id("m:den");
                    self.style = outer;
                    let id = id?;
                    self.set_once(&mut den, id, "den", "m:f")?;
                },
                _ => self.unknown(&c, "m:f")?,
            }
        }
        let num = self.or_empty(num);
        let den = self.or_empty(den);
        Ok(self.arena.push_node(CompactNode::Fraction {
            kind,
            num,
            den,
            thickness: None,
        }))
    }

    /// `m:func` (§22.1.2.39): `fName`, `e`, read as
    /// `Row[name, U+2061, argument]`.
    fn func(&mut self) -> Result<NodeId> {
        let (mut name, mut arg) = (None, None);
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:func")? {
            match (c.ns, c.local()) {
                (Ns::Math, "funcPr") => {
                    if self.once_props(&mut seen_pr, "funcPr", "m:func")? {
                        self.props("m:funcPr", &[], |_, _| Ok(false))?;
                    }
                },
                (Ns::Math, "fName") => {
                    let id = self.arg_id("m:fName")?;
                    self.set_once(&mut name, id, "fName", "m:func")?;
                },
                (Ns::Math, "e") => {
                    let outer = std::mem::replace(&mut self.in_name, false);
                    let id = self.arg_id("m:e")?;
                    self.in_name = outer;
                    self.set_once(&mut arg, id, "e", "m:func")?;
                },
                _ => self.unknown(&c, "m:func")?,
            }
        }
        // An empty name (Word shows a placeholder for it) is still the
        // function's own: read it as `{}`, the form of an empty `m:box`, as
        // an empty row would be dropped and leave what is before the
        // function as its name.
        let name = match name {
            Some(id) if !self.is_blank(id) => id,
            _ => {
                let content = self.empty_row();
                self.arena.push_node(CompactNode::MathAtom {
                    atom_type: MathAtomType::Ord,
                    content,
                })
            },
        };
        let arg = self.or_empty(arg);
        if self.is_empty_row(arg) {
            return Ok(self.arena.push_node(CompactNode::StructuredOperator {
                content: name,
                form: OperatorNameForm::Starred(LimitStyle::Default),
            }));
        }
        self.close_trailing_operator(name);
        let apply = self.symbol(SymbolKind::Ordinary, FUNCTION_APPLICATION);
        let span = checked_span(&mut self.arena, &[name, apply, arg])?;
        Ok(self.arena.push_node(CompactNode::Row(span)))
    }

    /// Give the n-ary operator a function's name ends with, when its `m:e`
    /// is missing or empty (Word shows a placeholder there), the empty atom
    /// `{}` that our writer writes as `<m:e><m:box><m:e/></m:box></m:e>`,
    /// so the U+2061 after the name is never taken as its body. Nested
    /// operators (`∑∫` as the name) are followed to the innermost body. A
    /// name of several nodes is a row: an operator in it takes the next node
    /// of that row as its body, and the row ends before the U+2061.
    fn close_trailing_operator(&mut self, mut name: NodeId) {
        loop {
            match *self.arena.node(name) {
                CompactNode::PreScripts { base, .. } => name = base,
                CompactNode::Nary { body, .. } if self.is_empty_row(body) => {
                    let content = self.empty_row();
                    *self.arena.node_mut_in_place(body) = CompactNode::MathAtom {
                        atom_type: MathAtomType::Ord,
                        content,
                    };
                    return;
                },
                CompactNode::Nary { body, .. } => name = body,
                _ => return,
            }
        }
    }

    /// `m:groupChr` (§22.1.2.41): `groupChrPr{chr, pos, vertJc}`, `e`.
    /// Defaults: U+23DF BOTTOM CURLY BRACKET, below the base.
    fn group_chr(&mut self) -> Result<NodeId> {
        let mut chr = "\u{23DF}".to_owned();
        let mut top = false;
        let mut base = None;
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:groupChr")? {
            match (c.ns, c.local()) {
                (Ns::Math, "groupChrPr") => {
                    if self.once_props(&mut seen_pr, "groupChrPr", "m:groupChr")? {
                        let mut above = None;
                        self.props("m:groupChrPr", &[], |p, c| {
                            match c.local() {
                                "vertJc" => above = Some(p.top_bot(c, true)?),
                                "chr" => chr = p.char_val(c)?.unwrap_or_default(),
                                "pos" => top = p.top_bot(c, false)?,
                                _ => return Ok(false),
                            }
                            Ok(true)
                        })?;
                        // The base is on the line, where the tree has it.
                        if above.is_some_and(|above| above == top) {
                            self.info(
                                "a group character on the line (<m:vertJc>) is not represented"
                                    .into(),
                            );
                        }
                    }
                },
                (Ns::Math, "e") => {
                    let id = self.arg_id("m:e")?;
                    self.set_once(&mut base, id, "e", "m:groupChr")?;
                },
                _ => self.unknown(&c, "m:groupChr")?,
            }
        }
        let base = self.or_empty(base);
        // The writer's form of a combining mark below (`m:acc` is above).
        let mark = !top
            && chr.chars().count() == 1
            && chr.starts_with(crate::unicode::symbols::is_mark_below);
        // A group bracket stretches over its base, unlike a line segment.
        let bracket = matches!((chr.as_str(), top), ("⎴", true) | ("⎵", false));
        // The arrows that LaTeX has an accent command for.
        let arrow = match chr.as_str() {
            "→" | "←" | "↔" => true,
            "⇒" | "⇀" | "↼" => top,
            _ => false,
        };
        if bracket || mark || arrow {
            return Ok(self.arena.push_node(CompactNode::Accent {
                base,
                accent: chr.chars().next().unwrap_or('→'),
                position: if top {
                    AccentPosition::Above
                } else {
                    AccentPosition::Below
                },
                wide: bracket,
            }));
        }
        let sym = self.symbol(SymbolKind::Ordinary, &chr);
        Ok(self.arena.push_node(if top {
            CompactNode::Overscript {
                base,
                over: sym,
                movable_limits: false,
            }
        } else {
            CompactNode::Underscript {
                base,
                under: sym,
                movable_limits: false,
            }
        }))
    }

    /// Make the long arrow that is the base of a label the one it stands for.
    fn shorten_arrow(&mut self, mut base: NodeId) {
        while let CompactNode::Color { content, .. } = *self.arena.node(base) {
            base = content;
        }
        if let CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        } = *self.arena.node(base)
            && let CompactNode::Symbol(SymbolKind::Relation, sid) = *self.arena.node(content)
            && let Some(arrow) = shortened(self.arena.str_val(sid))
        {
            let sid = self.arena.push_str(arrow.encode_utf8(&mut [0; 4]));
            *self.arena.node_mut(base) = CompactNode::Symbol(SymbolKind::Relation, sid);
        }
    }

    /// `m:limLow` / `m:limUpp` (§22.1.2.54, §22.1.2.56): `e`, `lim`.
    fn limit(&mut self, upper: bool) -> Result<NodeId> {
        let (name, pr) = if upper {
            ("m:limUpp", "limUppPr")
        } else {
            ("m:limLow", "limLowPr")
        };
        let (mut base, mut lim) = (None, None);
        let mut seen_pr = false;
        while let Some(c) = self.next_child(name)? {
            match (c.ns, c.local()) {
                (Ns::Math, l) if l == pr => {
                    if self.once_props(&mut seen_pr, pr, name)? {
                        self.props(
                            if upper { "m:limUppPr" } else { "m:limLowPr" },
                            &[],
                            |_, _| Ok(false),
                        )?;
                    }
                },
                (Ns::Math, "e") => {
                    let id = self.arg_id("m:e")?;
                    self.set_once(&mut base, id, "e", name)?;
                },
                (Ns::Math, "lim") => {
                    let id = self.arg_id("m:lim")?;
                    self.set_once(&mut lim, id, "lim", name)?;
                },
                _ => self.unknown(&c, name)?,
            }
        }
        let base = self.or_empty(base);
        self.shorten_arrow(base);
        let lim = self.or_empty(lim);
        // The native limit object fixes this bound above or below its
        // base. A function name carries that placement directly; combine
        // nested complementary limit objects into its two script fields.
        let named = |node: &CompactNode| {
            matches!(
                node,
                CompactNode::Operator {
                    limits: LimitStyle::AboveBelow,
                    ..
                } | CompactNode::StructuredOperator {
                    form: OperatorNameForm::Starred(LimitStyle::AboveBelow),
                    ..
                }
            )
        };
        match *self.arena.node(base) {
            CompactNode::Operator { name, .. } => {
                let run = base;
                let base = self.arena.push_node(CompactNode::Operator {
                    name,
                    limits: LimitStyle::AboveBelow,
                });
                self.sizes.replaced(run, base);
                return Ok(self.arena.push_node(if upper {
                    CompactNode::Superscript { base, sup: lim }
                } else {
                    CompactNode::Subscript { base, sub: lim }
                }));
            },
            CompactNode::StructuredOperator { content, .. } => {
                let base = self.arena.push_node(CompactNode::StructuredOperator {
                    content,
                    form: OperatorNameForm::Starred(LimitStyle::AboveBelow),
                });
                return Ok(self.arena.push_node(if upper {
                    CompactNode::Superscript { base, sup: lim }
                } else {
                    CompactNode::Subscript { base, sub: lim }
                }));
            },
            CompactNode::Subscript { base, sub } if upper && named(self.arena.node(base)) => {
                return Ok(self.arena.push_node(CompactNode::SubSup {
                    base,
                    sub,
                    sup: lim,
                }));
            },
            CompactNode::Superscript { base, sup } if !upper && named(self.arena.node(base)) => {
                return Ok(self.arena.push_node(CompactNode::SubSup {
                    base,
                    sub: lim,
                    sup,
                }));
            },
            _ => {},
        }
        Ok(self.arena.push_node(if upper {
            CompactNode::Overscript {
                base,
                over: lim,
                // `m:limUpp` is a native fixed-position limit object. Keep
                // that placement when it is represented through the shared
                // AST, even though a generic overscript has no exact OMML
                // counterpart on write.
                movable_limits: false,
            }
        } else {
            CompactNode::Underscript {
                base,
                under: lim,
                // See the upper-limit case above. A subsequent writer emits
                // another native `m:limLow` and reports the generic-content
                // limitation when that distinction cannot be recovered.
                movable_limits: false,
            }
        }))
    }

    /// `m:m` (§22.1.2.60): `mPr{..., mcs}`, `mr+` of `e+`.
    fn matrix(&mut self) -> Result<NodeId> {
        let mut rows: Vec<SmallVec<[NodeId; 4]>> = Vec::new();
        let mut columns: Vec<ColumnAlign> = Vec::new();
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:m")? {
            match (c.ns, c.local()) {
                (Ns::Math, "mPr") => {
                    if self.once_props(&mut seen_pr, "mPr", "m:m")? {
                        self.props(
                            "m:mPr",
                            &[
                                "baseJc", "plcHide", "rSpRule", "cGpRule", "rSp", "cSp", "cGp",
                            ],
                            |p, c| {
                                if c.local() != "mcs" {
                                    return Ok(false);
                                }
                                columns = p.matrix_columns()?;
                                Ok(true)
                            },
                        )?;
                    }
                },
                (Ns::Math, "mr") => {
                    let mut cells = SmallVec::new();
                    while let Some(e) = self.next_child("m:mr")? {
                        if e.is_math("e") {
                            let ids = self.cell()?;
                            let span = checked_span(&mut self.arena, &ids)?;
                            cells.push(self.arena.push_node(CompactNode::Row(span)));
                        } else {
                            self.unknown(&e, "m:mr")?;
                        }
                    }
                    rows.push(cells);
                },
                _ => self.unknown(&c, "m:m")?,
            }
        }
        self.build_array(rows, columns, false)
    }

    /// `m:mcs` (§22.1.2.66): column groups `mc{mcPr{count, mcJc}}`.
    fn matrix_columns(&mut self) -> Result<Vec<ColumnAlign>> {
        let mut columns = Vec::new();
        while let Some(mc) = self.next_child("m:mcs")? {
            if !mc.is_math("mc") {
                self.unknown(&mc, "m:mcs")?;
                continue;
            }
            let mut count = 1usize;
            let mut align = ColumnAlign::Center;
            while let Some(pr) = self.next_child("m:mc")? {
                if !pr.is_math("mcPr") {
                    self.unknown(&pr, "m:mc")?;
                    continue;
                }
                self.props("m:mcPr", &[], |p, c| {
                    match c.local() {
                        "count" => {
                            // ST_Integer255: 1..=255.
                            let v = p.leaf(c)?.unwrap_or_default();
                            count = match v.parse::<usize>() {
                                Ok(n @ 1..=255) => n,
                                _ => p.bad_value(c, &v, 1)?,
                            };
                        },
                        "mcJc" => {
                            let v = p.leaf(c)?.unwrap_or_default();
                            align = match v.as_str() {
                                "left" | "inside" => ColumnAlign::Left,
                                "right" | "outside" => ColumnAlign::Right,
                                "center" => ColumnAlign::Center,
                                other => p.bad_value(c, other, ColumnAlign::Center)?,
                            };
                        },
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
            }
            if columns.len() + count > u16::MAX as usize {
                return Err(omml_err("matrix declares too many columns"));
            }
            // Each declared column becomes a compact alignment node in
            // `build_array`; reject before growing the temporary declaration
            // vector when the configured node budget is already too small.
            self.arena
                .ensure_node_budget(columns.len().saturating_add(count))?;
            columns.extend(std::iter::repeat_n(align, count));
        }
        Ok(columns)
    }

    /// Build an `Array` from row-major cell `Row` ids. Short rows are padded;
    /// the cell count is bounded by the arena's span limit.
    fn build_array(
        &mut self,
        rows: Vec<SmallVec<[NodeId; 4]>>,
        columns: Vec<ColumnAlign>,
        eq_array: bool,
    ) -> Result<NodeId> {
        let widest = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let ncols = widest.max(columns.len()).max(1);
        if rows.len().saturating_mul(ncols) > u16::MAX as usize {
            return Err(omml_err(format!(
                "matrix of {} rows and {ncols} columns exceeds the supported {} cells",
                rows.len(),
                u16::MAX
            )));
        }
        let mut align_ids: SmallVec<[NodeId; 4]> = SmallVec::new();
        for idx in 0..ncols {
            let align = columns.get(idx).copied().unwrap_or(ColumnAlign::Center);
            align_ids.push(self.arena.push_node(CompactNode::ColAlign(align)));
        }
        let col_aligns = checked_span(&mut self.arena, &align_ids)?;
        // Nodes not backed by input: padding cells of short rows and
        // declared column alignments beyond the widest row. Both draw on one
        // budget for the whole input.
        let read: usize = rows.iter().map(|r| r.len()).sum();
        let padding = rows.len() * ncols - read;
        let extra = padding + ncols.saturating_sub(widest.max(1));
        if extra > self.padding_budget {
            return Err(omml_err(format!(
                "a matrix needs {extra} padding cells and column alignments, more than \
                 the {} the input size allows",
                self.padding_budget
            )));
        }
        self.padding_budget -= extra;
        // Every alignment entry, generated padding cell, and the array
        // wrapper is an AST node. Check all of them before reserving the
        // rectangular cell buffer.
        self.arena
            .ensure_node_budget(ncols.saturating_add(padding).saturating_add(1))?;
        // Each padding cell is its own node, so editing one in place cannot
        // change the others.
        let mut cells: Vec<NodeId> = Vec::with_capacity(rows.len() * ncols);
        for row in &rows {
            cells.extend_from_slice(row);
            for _ in row.len()..ncols {
                cells.push(self.empty_row());
            }
        }
        let cells = checked_span(&mut self.arena, &cells)?;
        Ok(self.arena.push_node(CompactNode::Array {
            col_aligns,
            cells,
            num_cols: ncols as u16,
            arraystretch_pct: 100,
            add_jot: eq_array,
            array_style: false,
            col_seps: 0,
            row_seps: 0,
        }))
    }

    /// `m:nary` (§22.1.2.70): `naryPr{chr, limLoc, grow, subHide, supHide}`,
    /// `sub`, `sup`, `e`. Default operator: U+222B INTEGRAL.
    fn nary(&mut self) -> Result<NodeId> {
        let mut op = Some('\u{222B}');
        let mut sign = None;
        let mut limits = LimitStyle::Default;
        let (mut sub_hide, mut sup_hide) = (false, false);
        let (mut sub_blank, mut sup_blank) = (false, false);
        let (mut sub, mut sup, mut body) = (None, None, None);
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:nary")? {
            match (c.ns, c.local()) {
                (Ns::Math, "naryPr") => {
                    if self.once_props(&mut seen_pr, "naryPr", "m:nary")? {
                        self.props("m:naryPr", &[], |p, c| {
                            match c.local() {
                                // An empty value means no operator character.
                                "chr" => op = p.char_val(c)?.and_then(|s| s.chars().next()),
                                "limLoc" => {
                                    limits = match p.leaf(c)?.as_deref() {
                                        Some("undOvr") => LimitStyle::AboveBelow,
                                        Some("subSup") => LimitStyle::SubSup,
                                        Some(other) => p.bad_value(c, other, LimitStyle::Default)?,
                                        None => p
                                            .recover("<m:limLoc> requires a val attribute".into())
                                            .map(|()| LimitStyle::Default)?,
                                    };
                                },
                                "grow" => {
                                    if p.on_off(c)? {
                                        p.info("growing n-ary operators (<m:grow>) are not represented".into());
                                    }
                                },
                                "subHide" => sub_hide = p.on_off(c)?,
                                "supHide" => sup_hide = p.on_off(c)?,
                                _ => return Ok(false),
                            }
                            Ok(true)
                        })?;
                        sign = self.sign_size.take();
                    }
                },
                // A limit that holds only U+200B is none: Word for Windows
                // 2019 sets a hidden one apart from the body.
                (Ns::Math, "sub") => {
                    let id = self.arg_id("m:sub")?;
                    sub_blank = self.placeholder;
                    self.set_once(&mut sub, id, "sub", "m:nary")?;
                },
                (Ns::Math, "sup") => {
                    let id = self.arg_id("m:sup")?;
                    sup_blank = self.placeholder;
                    self.set_once(&mut sup, id, "sup", "m:nary")?;
                },
                (Ns::Math, "e") => {
                    let id = self.arg_id("m:e")?;
                    self.set_once(&mut body, id, "e", "m:nary")?;
                },
                _ => self.unknown(&c, "m:nary")?,
            }
        }
        let body = self.or_empty(body);
        let sub = self.nary_limit_slot(sub, sub_hide || sub_blank, "lower");
        let sup = self.nary_limit_slot(sup, sup_hide || sup_blank, "upper");
        let Some(op) = op else {
            // The AST's n-ary node needs an operator character. Lenient mode
            // keeps the limits as scripts on an empty base before the body.
            self.recover(
                "an n-ary object without an operator character cannot be represented".into(),
            )?;
            let base = self.empty_row();
            // Without the operator an empty limit is an empty script.
            let [sub, sup] = [sub, sup].map(|id| {
                if id.is_some() && self.is_empty_row(id) {
                    NodeId::NONE
                } else {
                    id
                }
            });
            let scripts = match (sub.is_some(), sup.is_some()) {
                (true, true) => Some(CompactNode::SubSup { base, sub, sup }),
                (true, false) => Some(CompactNode::Subscript { base, sub }),
                (false, true) => Some(CompactNode::Superscript { base, sup }),
                (false, false) => None,
            };
            let mut ids = Ids::new();
            if let Some(node) = scripts {
                ids.push(self.arena.push_node(node));
            }
            ids.push(body);
            return self.group(&ids);
        };
        let id = self.arena.push_node(CompactNode::Nary {
            op,
            sub,
            sup,
            body,
            limits,
        });
        if let Some(size) = sign {
            self.sizes
                .runs
                .get_or_insert_default()
                .signs
                .push((id, self.style, size));
        }
        Ok(id)
    }

    /// A limit or degree slot: hidden or empty slots become `NONE`.
    fn limit_slot(&mut self, id: Option<NodeId>, hidden: bool, what: &str) -> NodeId {
        match id {
            Some(id) if !self.is_empty_row(id) => {
                if hidden {
                    self.info(format!("hidden {what} limit content was dropped"));
                    NodeId::NONE
                } else {
                    id
                }
            },
            _ => NodeId::NONE,
        }
    }

    /// A limit slot of `m:nary`: a hidden one (`m:subHide`, `m:supHide`) or
    /// a missing one is `NONE`. One that is shown is a limit Word sets, an
    /// empty one too, as TeX sets an empty limit (`\sum_{}`), so it is kept.
    fn nary_limit_slot(&mut self, id: Option<NodeId>, hidden: bool, what: &str) -> NodeId {
        match id {
            Some(id) if !hidden => id,
            _ => self.limit_slot(id, hidden, what),
        }
    }

    /// `m:phant` (§22.1.2.81): `phantPr{show, zeroWid, zeroAsc, zeroDesc,
    /// transp}`, `e`.
    fn phantom(&mut self) -> Result<NodeId> {
        // show, zeroWid, zeroAsc, zeroDesc. Content is shown unless m:show is
        // turned off: Word writes \smash as zeroAsc + zeroDesc without m:show.
        let mut flags = [true, false, false, false];
        let mut content = None;
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:phant")? {
            match (c.ns, c.local()) {
                (Ns::Math, "phantPr") => {
                    if self.once_props(&mut seen_pr, "phantPr", "m:phant")? {
                        self.props("m:phantPr", &[], |p, c| {
                            if c.local() == "transp" {
                                let name = c.qname().to_owned();
                                // Off is the default.
                                if p.on_off(c)? {
                                    p.info(format!("<{name}> in <m:phantPr> has no equivalent in the AST and was dropped"));
                                }
                                return Ok(true);
                            }
                            let slot = match c.local() {
                                "show" => &mut flags[0],
                                "zeroWid" => &mut flags[1],
                                "zeroAsc" => &mut flags[2],
                                "zeroDesc" => &mut flags[3],
                                _ => return Ok(false),
                            };
                            *slot = p.on_off(c)?;
                            Ok(true)
                        })?;
                    }
                },
                (Ns::Math, "e") => {
                    let id = self.arg_id("m:e")?;
                    self.set_once(&mut content, id, "e", "m:phant")?;
                },
                _ => self.unknown(&c, "m:phant")?,
            }
        }
        let content = self.or_empty(content);
        let [show, zero_wid, zero_asc, zero_desc] = flags;
        if show && !zero_asc && !zero_desc {
            // Visible content with its height and depth kept: only a zero
            // width could make this differ from the plain content.
            if zero_wid {
                self.info("a visible zero-width phantom was read as its plain content".into());
            }
            return Ok(content);
        }
        let kind = phantom_kind_from_flags(show, zero_wid, zero_asc, zero_desc);
        if crate::writer::omml::phantom_pr_flags(kind) != (show, zero_wid, zero_asc, zero_desc) {
            self.info(format!(
                "phantom flags (show={show}, zeroWid={zero_wid}, zeroAsc={zero_asc}, \
                 zeroDesc={zero_desc}) were read as the closest phantom kind {kind:?}"
            ));
        }
        Ok(self.arena.push_node(CompactNode::Phantom(content, kind)))
    }

    /// `m:rad` (§22.1.2.88): `radPr{degHide}`, `deg`, `e`.
    fn radical(&mut self) -> Result<NodeId> {
        let mut deg_hide = false;
        let (mut deg, mut radicand) = (None, None);
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:rad")? {
            match (c.ns, c.local()) {
                (Ns::Math, "radPr") => {
                    if self.once_props(&mut seen_pr, "radPr", "m:rad")? {
                        self.props("m:radPr", &[], |p, c| {
                            if c.local() != "degHide" {
                                return Ok(false);
                            }
                            deg_hide = p.on_off(c)?;
                            Ok(true)
                        })?;
                    }
                },
                (Ns::Math, "deg") => {
                    let id = self.arg_id("m:deg")?;
                    self.set_once(&mut deg, id, "deg", "m:rad")?;
                },
                (Ns::Math, "e") => {
                    let id = self.arg_id("m:e")?;
                    self.set_once(&mut radicand, id, "e", "m:rad")?;
                },
                _ => self.unknown(&c, "m:rad")?,
            }
        }
        let radicand = self.or_empty(radicand);
        let index = self.limit_slot(deg, deg_hide, "radical degree");
        Ok(self.arena.push_node(if index.is_none() {
            CompactNode::Sqrt(radicand)
        } else {
            CompactNode::Root { index, radicand }
        }))
    }

    /// `m:sPre` (§22.1.2.99): `sub`, `sup`, `e`.
    fn pre_scripts(&mut self) -> Result<NodeId> {
        let (mut sub, mut sup, mut base) = (None, None, None);
        let mut seen_pr = false;
        while let Some(c) = self.next_child("m:sPre")? {
            match (c.ns, c.local()) {
                (Ns::Math, "sPrePr") => {
                    if self.once_props(&mut seen_pr, "sPrePr", "m:sPre")? {
                        self.props("m:sPrePr", &[], |_, _| Ok(false))?;
                    }
                },
                (Ns::Math, "sub") => {
                    let id = self.arg_id("m:sub")?;
                    self.set_once(&mut sub, id, "sub", "m:sPre")?;
                },
                (Ns::Math, "sup") => {
                    let id = self.arg_id("m:sup")?;
                    self.set_once(&mut sup, id, "sup", "m:sPre")?;
                },
                (Ns::Math, "e") => {
                    let id = self.arg_id("m:e")?;
                    self.set_once(&mut base, id, "e", "m:sPre")?;
                },
                _ => self.unknown(&c, "m:sPre")?,
            }
        }
        let base = self.or_empty(base);
        let pre_sub = self.limit_slot(sub, false, "");
        let pre_sup = self.limit_slot(sup, false, "");
        Ok(self.arena.push_node(CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        }))
    }

    /// `m:sSub`, `m:sSup`, `m:sSubSup` (§22.1.2.101–105).
    fn scripts(
        &mut self,
        name: &'static str,
        pr: &'static str,
        has_sup: bool,
        has_sub: bool,
    ) -> Result<NodeId> {
        let (mut base, mut sub, mut sup) = (None, None, None);
        let mut seen_pr = false;
        while let Some(c) = self.next_child(name)? {
            match (c.ns, c.local()) {
                (Ns::Math, l) if l == pr => {
                    if self.once_props(&mut seen_pr, pr, name)? {
                        let pr_name = match pr {
                            "sSubPr" => "m:sSubPr",
                            "sSupPr" => "m:sSupPr",
                            _ => "m:sSubSupPr",
                        };
                        self.props(pr_name, &["alnScr"], |_, _| Ok(false))?;
                    }
                },
                (Ns::Math, "e") => {
                    let id = self.arg_id("m:e")?;
                    self.set_once(&mut base, id, "e", name)?;
                },
                (Ns::Math, "sub") if has_sub => {
                    let id = self.arg_id("m:sub")?;
                    self.set_once(&mut sub, id, "sub", name)?;
                },
                (Ns::Math, "sup") if has_sup => {
                    let id = self.arg_id("m:sup")?;
                    self.set_once(&mut sup, id, "sup", name)?;
                },
                _ => self.unknown(&c, name)?,
            }
        }
        let base = self.or_empty(base);
        // `m:sSub`/`m:sSup` explicitly request side scripts. Preserve that
        // effective placement when the base is a naturally movable named
        // operator. Stacked limits arrive through `m:limLow`/`m:limUpp` and
        // are decoded separately below.
        let base = match *self.arena.node(base) {
            CompactNode::Operator { name, .. } => {
                let operator = self.arena.push_node(CompactNode::Operator {
                    name,
                    limits: LimitStyle::SubSup,
                });
                self.sizes.replaced(base, operator);
                operator
            },
            CompactNode::StructuredOperator { content, form } => {
                let form = match form {
                    OperatorNameForm::Unstarred => OperatorNameForm::Unstarred,
                    OperatorNameForm::Starred(_) => OperatorNameForm::Starred(LimitStyle::SubSup),
                };
                self.arena
                    .push_node(CompactNode::StructuredOperator { content, form })
            },
            _ => base,
        };
        let sub = self.or_empty(sub);
        let sup = self.or_empty(sup);
        Ok(self.arena.push_node(match (has_sub, has_sup) {
            (true, true) => CompactNode::SubSup { base, sub, sup },
            (true, false) => CompactNode::Subscript { base, sub },
            _ => CompactNode::Superscript { base, sup },
        }))
    }
}

// ── Helpers ─────────────────────────────────────────────────────────────

/// Drop a leading U+FEFF byte-order mark, which XML 1.0 §4.3.3 allows
/// before the document.
fn strip_bom(input: &str) -> &str {
    input.strip_prefix('\u{FEFF}').unwrap_or(input)
}

fn truncate(s: &str) -> String {
    s.chars().take(32).collect()
}

/// `ST_HpsMeasure`: a number of half points, or a length with its unit
/// (ECMA-376 §17.18.42 and §22.9.2.15).
fn half_points(value: &str) -> Option<u16> {
    let unit = value.len().saturating_sub(2);
    let per_unit = match value.get(unit..)? {
        "pt" => 2.0,
        "pc" | "pi" => 24.0,
        "in" => 144.0,
        "cm" => 144.0 / 2.54,
        "mm" => 14.4 / 2.54,
        _ if value.bytes().all(|b| b.is_ascii_digit()) => {
            return value.parse().ok().filter(|&size| size > 0);
        },
        _ => return None,
    };
    let digits = &value[..unit];
    if digits.bytes().any(|b| !b.is_ascii_digit() && b != b'.') {
        return None;
    }
    let number: f64 = digits.parse().ok()?;
    let size = (number * per_unit).round();
    (size >= 1.0 && size <= f64::from(u16::MAX)).then_some(size as u16)
}

/// DrawingML `ST_TextFontSize`: hundredths of a point, from 1 through 4000
/// points (`a:rPr/@sz`).
fn drawing_points(value: &str) -> Option<u32> {
    let size = value.parse::<u32>().ok()?;
    (100..=400_000).contains(&size).then_some(size)
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    a.max(1)
}

/// The style of the argument `name` of an object set in `style`, as far as
/// the sizes of its runs go: a host run size is the size outside of scripts.
/// The writer uses the same function, so that a size is read as it is written
/// whatever the styles of the AST are.
pub(crate) fn argument_style(style: MathStyle, name: &str) -> MathStyle {
    match name {
        "m:sub" | "m:lim" => style.sub(),
        "m:sup" => style.sup(),
        "m:deg" => MathStyle::ScriptScript,
        "m:num" => style.fracnum(),
        "m:den" => style.fracden(),
        _ => style,
    }
}

/// The style of a cell: not display, and in a script as small as that.
pub(crate) fn cell_style(style: MathStyle) -> MathStyle {
    match style {
        MathStyle::Display => MathStyle::Text,
        MathStyle::DisplayCramped => MathStyle::TextCramped,
        _ => style,
    }
}

/// Word's automatic color on a page.
const BLACK: [u8; 3] = [0; 3];

/// Whether an object with these properties paints a sign of its own with its
/// `m:ctrlPr`.
fn has_sign(props: &str) -> bool {
    matches!(
        props,
        "m:accPr"
            | "m:barPr"
            | "m:borderBoxPr"
            | "m:dPr"
            | "m:fPr"
            | "m:groupChrPr"
            | "m:naryPr"
            | "m:radPr"
    )
}

/// Spaces, invisible operators and alignment points: nothing a color shows on.
fn is_invisible_char(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{200B}' | '\u{2061}'..='\u{2064}')
}

/// `ST_HexColor` RGB value (`RRGGBB`).
fn parse_hex_color(hex: &str) -> Option<[u8; 3]> {
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// Decode a Greek letter from the Mathematical Alphanumeric Symbols block
/// (Unicode 15, §22.2: five styled runs of 58 code points each, ordered
/// capitals Α–Ω with ϴ in the gap after Ρ, ∇, small α–ω, then ∂ ϵ ϑ ϰ ϕ ϱ ϖ).
fn unstyled_greek(c: char) -> Option<(char, TextStyle)> {
    const BLOCKS: [(u32, TextStyle); 5] = [
        (0x1D6A8, TextStyle::Bold),
        (0x1D6E2, TextStyle::Italic),
        (0x1D71C, TextStyle::BoldItalic),
        (0x1D756, TextStyle::SansSerifBold),
        (0x1D790, TextStyle::SansSerifBoldItalic),
    ];
    const TAIL: [char; 7] = [
        '\u{2202}', '\u{03F5}', '\u{03D1}', '\u{03F0}', '\u{03D5}', '\u{03F1}', '\u{03D6}',
    ];
    let cp = c as u32;
    let &(start, style) = BLOCKS
        .iter()
        .find(|&&(start, _)| (start..start + 58).contains(&cp))?;
    let i = cp - start;
    let base = match i {
        17 => '\u{03F4}',
        0..=24 => char::from_u32(0x0391 + i)?,
        25 => '\u{2207}',
        26..=50 => char::from_u32(0x03B1 + i - 26)?,
        _ => TAIL[(i - 51) as usize],
    };
    base.is_alphabetic().then_some((base, style))
}

/// What the writer puts in an argument that holds nothing where Office would
/// draw a dotted box in it: a zero-width space.
pub(crate) const EMPTY_ARGUMENT: &str = "\u{200B}";

/// The space the writer sets between two equations of a row of `m:eqArr`, in
/// normal text of the font of mathematics.
pub(crate) const EQUATION_GAP: char = '\u{2003}';

fn is_equation_gap(text: &str) -> bool {
    text.strip_prefix(EQUATION_GAP).is_some_and(str::is_empty)
}

/// The class of the sign that is all of `text`, if it is an operator's.
pub(crate) fn lone_operator_kind(text: &str) -> Option<SymbolKind> {
    let mut chars = text.chars();
    let ch = chars.next().filter(|_| chars.as_str().is_empty())?;
    Some(classify_op_char(ch))
        .filter(|kind| matches!(kind, SymbolKind::BinaryOp | SymbolKind::Relation))
}

/// Whether a run is the one that fills an empty argument, in whatever color or
/// style the host has given it since.
pub(crate) fn is_empty_argument(arena: &AstArena, mut id: NodeId) -> bool {
    loop {
        match *arena.node(id) {
            CompactNode::Color { content, .. } => id = content,
            CompactNode::Styled(_, span) => match *arena.children(span) {
                [only] => id = only,
                _ => return false,
            },
            CompactNode::Symbol(_, text) | CompactNode::Text(_, text) => {
                return arena.str_val(text) == EMPTY_ARGUMENT;
            },
            _ => return false,
        }
    }
}

/// Whether a number starts with its decimal point (`.5`).
pub(crate) fn is_point_number(text: &str) -> bool {
    text.strip_prefix('.')
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether a node is a comma or a colon, in whatever color.
fn is_comma_or_colon(arena: &AstArena, mut id: NodeId) -> bool {
    while let CompactNode::Color { content, .. } = *arena.node(id) {
        id = content;
    }
    matches!(*arena.node(id), CompactNode::Symbol(_, text) if matches!(arena.str_val(text), "," | ":"))
}

/// `\bmod` in one run: TeX sets 5mu on each side of the name.
pub(crate) const BMOD: &str = "\u{2005}mod\u{2005}";

/// Widths, in em, of the Unicode spaces used for math spacing; the same
/// table drives the writer, so explicit spaces round-trip.
pub(crate) const MATH_SPACES: [(char, i32, u32); 7] = [
    ('\u{200A}', 1, 18),  // hair space
    ('\u{2009}', 3, 18),  // thin space
    ('\u{205F}', 4, 18),  // medium mathematical space
    ('\u{2005}', 5, 18),  // four-per-em space (thick math space)
    ('\u{2004}', 6, 18),  // three-per-em space
    ('\u{2002}', 9, 18),  // en space
    ('\u{2003}', 18, 18), // em space
];

fn space_width(c: char) -> Option<Rational> {
    MATH_SPACES
        .iter()
        .find(|&&(ch, _, _)| ch == c)
        .map(|&(_, num, den)| Rational::new(num, den))
}

/// Map OMML `phantPr` flags to a [`PhantomKind`]. Inverse of the writer's
/// `phantom_pr_flags` for the six representable combinations.
fn phantom_kind_from_flags(
    show: bool,
    zero_wid: bool,
    zero_asc: bool,
    zero_desc: bool,
) -> PhantomKind {
    if show {
        // Content visible → \smash family.
        match (zero_asc, zero_desc) {
            (true, false) => PhantomKind::SmashTop,
            (false, true) => PhantomKind::SmashBottom,
            _ => PhantomKind::SmashBoth,
        }
    } else if zero_wid && !zero_asc && !zero_desc {
        PhantomKind::Vertical
    } else if !zero_wid && zero_asc && zero_desc {
        PhantomKind::Horizontal
    } else {
        PhantomKind::Full
    }
}

fn classify_op_char(ch: char) -> SymbolKind {
    match ch {
        '+' | '-' | '*' | '\u{00D7}' | '\u{00F7}' | '\u{22C5}' | '\u{2212}' | '\u{00B1}' => {
            SymbolKind::BinaryOp
        },
        '=' | '<' | '>' | '\u{2264}' | '\u{2265}' | '\u{2260}' => SymbolKind::Relation,
        '(' | '[' | '{' | '\u{27E8}' => SymbolKind::Open,
        ')' | ']' | '}' | '\u{27E9}' => SymbolKind::Close,
        ',' | ';' => SymbolKind::Punctuation,
        '|' | '\u{2016}' => SymbolKind::Fence,
        '\u{2211}' | '\u{220F}' | '\u{222B}' => SymbolKind::LargeOp,
        _ => crate::unicode::symbols::operator_glyph_kind(ch).unwrap_or(SymbolKind::Ordinary),
    }
}

/// Combine `m:sty` and `m:scr` into a [`TextStyle`] (§22.1.2.90, §22.1.2.112).
pub(crate) fn combine_omml_style(sty: &str, scr: &str) -> TextStyle {
    match scr {
        "script" => match sty {
            "b" | "bi" => TextStyle::BoldScript,
            _ => TextStyle::Script,
        },
        "fraktur" => match sty {
            "b" | "bi" => TextStyle::BoldFraktur,
            _ => TextStyle::Fraktur,
        },
        "double-struck" => TextStyle::DoubleStruck,
        "sans-serif" => match sty {
            "b" => TextStyle::SansSerifBold,
            "i" => TextStyle::SansSerifItalic,
            "bi" => TextStyle::SansSerifBoldItalic,
            _ => TextStyle::SansSerif,
        },
        "monospace" => TextStyle::Monospace,
        _ => match sty {
            "i" => TextStyle::Italic,
            "b" => TextStyle::Bold,
            "bi" => TextStyle::BoldItalic,
            _ => TextStyle::Normal,
        },
    }
}

#[cfg(test)]
mod tests;
