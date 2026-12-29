//! OMML (Office Math Markup Language) writer.
//!
//! Serializes the shared AST as the math markup of ECMA-376 Part 1, §22.1.
//! Output follows the element order and required children of the schema in
//! ECMA-376 Part 1, Annex A (`shared-math.xsd`), declares every namespace
//! prefix it uses, and writes default-valued properties only where the
//! reader needs them to tell constructs apart.
//!
//! Formatting that OMML keeps outside the math properties (color, and bold
//! or italic on normal text) belongs to the host document's run properties.
//! [`OmmlOptions::run_properties`] selects the host dialect: none (the
//! default; such formatting is dropped with a diagnostic), WordprocessingML
//! (`w:rPr`) or DrawingML (`a:rPr`).

use super::xml_chars::is_xml_char;
use std::borrow::Cow;
use std::collections::HashSet;

use crate::ast::arena::AstArena;
use crate::ast::atoms::AtomType;
use crate::ast::compact::{CompactExpr, CompactNode, NodeId, NodeSpan, StrId};
use crate::ast::style::MathStyle;
use crate::ast::*;
use crate::error::{Config, Diagnostic, DiagnosticKind, Result};
use crate::reader::omml::{
    BMOD, EMPTY_ARGUMENT, EQUATION_GAP, FUNCTION_APPLICATION, MATH_FONT, MATH_SPACES,
    MONOSPACE_FONT, OmmlJustification, OmmlParagraph, argument_style, cell_style,
    is_empty_argument, is_point_number, lone_operator_kind,
};
use crate::unicode::fonts::is_lone_greek_capital;
use crate::writer::Writer as MathWriter;
use crate::writer::buffer::OutputBuffer;
use crate::writer::limits::OutputLimits;

pub(crate) mod arrows;

const MATH_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
const WML_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const DML_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const DML_SIZE_MIN: u32 = 100;
const DML_SIZE_MAX: u32 = 400_000;

/// The host document's run-property dialect, used for formatting that OMML
/// stores outside `m:rPr` (ECMA-376 Part 1, §22.1.2.91: a math run may carry
/// the host's run properties after `m:rPr`).
///
/// ```
/// use mathema::{OmmlOptions, OmmlRunProperties};
/// let options = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
/// assert_eq!(options.run_properties, OmmlRunProperties::WordprocessingMl);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum OmmlRunProperties {
    /// Pure OMML: no host run properties. Color and bold or italic normal
    /// text are dropped with a diagnostic.
    #[default]
    None,
    /// WordprocessingML (Word): `w:rPr` after `m:rPr`, `w` namespace
    /// declared on the root element.
    WordprocessingMl,
    /// DrawingML (PowerPoint): `a:rPr` after `m:rPr`, `a` namespace declared
    /// on the root element.
    DrawingMl,
}

/// How TeX atom classes are written: as boxes that let OMML be read back as the
/// same formula, or as the objects that Word spaces as TeX does.
///
/// An `m:box` keeps the class of `{}`, `{+}`, `\mathord{…}` and `\mathop{…}`,
/// but Word shows an empty box as a dotted placeholder, and sets no operator
/// spacing around the content of another. It also sets no space around the
/// name in `2\sin x` unless the name is in an `m:func`.
/// Without the boxes, the output is written for how Word shows it, and reading
/// it back gives each atom the class it has there.
///
/// ```
/// use mathema::{OmmlAtomBoxes, OmmlOptions, OmmlRunProperties};
/// let result = mathema::from_latex("{}+x").unwrap();
/// assert!(result.to_omml().unwrap().contains("<m:box>"));
///
/// let word = OmmlOptions::default().with_run_properties(OmmlRunProperties::WordprocessingMl);
/// assert!(!result.to_omml_with_options(&word).unwrap().0.contains("<m:box>"));
///
/// let plain = OmmlOptions::default().with_atom_boxes(OmmlAtomBoxes::Omit);
/// assert!(!result.to_omml_with_options(&plain).unwrap().0.contains("<m:box>"));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum OmmlAtomBoxes {
    /// [`Keep`](Self::Keep) in pure OMML, [`Omit`](Self::Omit) in the
    /// WordprocessingML and DrawingML dialects, which are written for Office
    /// to show.
    #[default]
    Auto,
    /// Write the boxes, so that the OMML reads back with the same classes.
    Keep,
    /// Leave the boxes out, and write nothing for an empty `{}`, for output
    /// that looks right in Word:
    ///
    /// - an operator (`\sin x`, `\lim_{n} a`, `\mathop{…}`) is an `m:func`,
    ///   which Word spaces as TeX spaces an operator;
    /// - the argument of a function, and the body of a sum or an integral, are
    ///   all the atoms up to the next relation, binary operator, punctuation or
    ///   operator (`\int f(x)\,dx`), as Word sets a space after them;
    /// - `\mathbin{…}`, `\mathrel{…}` and the relation `:` are in an `m:box`
    ///   with `m:opEmu`, Word's own way to space its content as an operator.
    ///   `m:noBreak` is off in it, by which the reader tells it from the box
    ///   of a `\mathop` in pure OMML; it reads back as `\mathbin`.
    ///
    /// An argument that would hold nothing
    /// (`\sum_i` with no body, `\frac{}{2}`) holds a zero-width space
    /// (U+200B), as Word draws a dotted box in an empty one; the reader takes
    /// it for an empty argument. A function whose name or argument is empty
    /// still holds a box, which OMML needs to keep its parts apart.
    Omit,
}

/// Options for [`OmmlWriter::write_with_options`].
///
/// ```
/// use mathema::{OmmlJustification, OmmlOptions, OmmlRunProperties};
/// use mathema::writer::omml::OmmlWriter;
///
/// let result = mathema::from_latex(r"\textcolor{red}{x}").unwrap();
/// let options = OmmlOptions::default()
///     .with_run_properties(OmmlRunProperties::WordprocessingMl)
///     .with_display_block(Some(OmmlJustification::Left));
/// let (omml, _diagnostics) = result.to_omml_with_options(&options).unwrap();
/// assert!(omml.starts_with("<m:oMathPara"));
/// assert!(omml.contains(r#"<m:jc m:val="left"/>"#));
/// assert!(omml.contains(r#"<w:color w:val="FF0000"/>"#));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct OmmlOptions {
    /// Host run-property dialect (default: [`OmmlRunProperties::None`]).
    pub run_properties: OmmlRunProperties,
    /// Wrap the equation in a display-math paragraph (`m:oMathPara`)
    /// instead of writing a bare `m:oMath` (default: `false`).
    pub display_block: bool,
    /// Justification written as `m:oMathParaPr/m:jc` when
    /// [`display_block`](Self::display_block) is set.
    pub justification: Option<OmmlJustification>,
    /// Whether boxes keep TeX atom classes (default:
    /// [`OmmlAtomBoxes::Auto`], which leaves them out for a host dialect).
    pub atom_boxes: OmmlAtomBoxes,
}

impl OmmlOptions {
    /// Builder: choose whether boxes keep TeX atom classes.
    #[must_use]
    pub fn with_atom_boxes(mut self, atom_boxes: OmmlAtomBoxes) -> Self {
        self.atom_boxes = atom_boxes;
        self
    }

    fn keeps_atom_boxes(&self) -> bool {
        match self.atom_boxes {
            OmmlAtomBoxes::Auto => self.run_properties == OmmlRunProperties::None,
            OmmlAtomBoxes::Keep => true,
            OmmlAtomBoxes::Omit => false,
        }
    }

    /// Builder: set the host run-property dialect.
    #[must_use]
    pub fn with_run_properties(mut self, run_properties: OmmlRunProperties) -> Self {
        self.run_properties = run_properties;
        self
    }

    /// Builder: write a display block (`m:oMathPara`) with an optional
    /// justification.
    #[must_use]
    pub fn with_display_block(mut self, justification: Option<OmmlJustification>) -> Self {
        self.display_block = true;
        self.justification = justification;
        self
    }
}

/// Writer for OMML output.
pub struct OmmlWriter;

impl MathWriter for OmmlWriter {
    fn write(expr: &MathExpr, config: &Config) -> Result<String> {
        super::validate_heap_for_write(expr, config)?;
        let mut compact = CompactExpr::from_math_expr_after_validation(expr)?;
        if crate::ast::normalize::compact_has_empty_base_script(&compact) {
            super::normalize_leading_scripts_for_write(&mut compact, config)?;
        }
        Self::write_with_options_limited(&compact, &OmmlOptions::default(), &config.output_limits())
            .map(|(s, _)| s)
    }

    fn write_compact(expr: &CompactExpr, config: &Config) -> Result<String> {
        Self::write_with_options(expr, config, &OmmlOptions::default()).map(|(s, _)| s)
    }

    fn write_compact_with_diagnostics(
        expr: &CompactExpr,
        config: &Config,
    ) -> Result<(String, Vec<Diagnostic>)> {
        Self::write_with_options(expr, config, &OmmlOptions::default())
    }
}

impl OmmlWriter {
    /// Write compact OMML while enforcing output limits and cancellation.
    pub fn write_compact_with_limits(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<String> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        Self::write_with_options_limited(&prepared, &OmmlOptions::default(), limits)
            .map(|(output, _)| output)
    }

    /// Write compact OMML with diagnostics and output controls.
    pub fn write_compact_with_diagnostics_and_limits(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        Self::write_with_options_limited(&prepared, &OmmlOptions::default(), limits)
    }

    pub(crate) fn write_compact_with_limits_trusted(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<String> {
        let prepared = super::prepare_leading_scripts_trusted(expr, config)?;
        Self::write_with_options_limited(&prepared, &OmmlOptions::default(), limits)
            .map(|(output, _)| output)
    }

    pub(crate) fn write_compact_with_diagnostics_and_limits_trusted(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let prepared = super::prepare_leading_scripts_trusted(expr, config)?;
        Self::write_with_options_limited(&prepared, &OmmlOptions::default(), limits)
    }

    /// Collect OMML loss diagnostics without retaining the pre-normalization
    /// document. This is used by bounded one-shot conversion so a discarded
    /// pure-OMML pass cannot consume the final output byte budget.
    pub(crate) fn compact_diagnostics_only(
        expr: &CompactExpr,
        config: &Config,
        limits: &OutputLimits,
    ) -> Result<Vec<Diagnostic>> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        let mut e = Emitter::diagnostics(
            &prepared.arena,
            &OmmlOptions::default(),
            MathStyle::from(prepared.display),
            limits,
        );
        e.open_root("m:oMath");
        e.start(&prepared);
        e.roots(&prepared);
        e.buf.push_str("</m:oMath>");
        let diagnostics = e.diags;
        e.buf.finish()?;
        Ok(diagnostics)
    }

    /// Fast internal bridge for an expression returned by a parser or checked
    /// conversion result. Public option calls retain strict arena validation.
    pub(crate) fn write_with_options_trusted(
        expr: &CompactExpr,
        config: &Config,
        options: &OmmlOptions,
    ) -> Result<(String, Vec<Diagnostic>)> {
        super::validate_compact_trusted(expr, config)?;
        Self::write_with_options_limited(expr, options, &config.output_limits())
    }

    /// Trusted compact writer used by the parse-once conversion result.
    pub(crate) fn write_compact_trusted(expr: &CompactExpr, config: &Config) -> Result<String> {
        Self::write_with_options_trusted(expr, config, &OmmlOptions::default()).map(|(s, _)| s)
    }

    /// Trusted diagnostic compact writer used by the parse-once conversion
    /// result.
    #[allow(dead_code)]
    pub(crate) fn write_compact_with_diagnostics_trusted(
        expr: &CompactExpr,
        config: &Config,
    ) -> Result<(String, Vec<Diagnostic>)> {
        Self::write_with_options_trusted(expr, config, &OmmlOptions::default())
    }

    /// Write `expr` as OMML with the given options, returning the markup and
    /// a diagnostic for every piece of information OMML cannot hold.
    ///
    /// # Errors
    ///
    /// Fails when the expression nests deeper than `config.max_depth` (subject
    /// to the crate-wide safe depth ceiling), or when its arena references are
    /// structurally invalid.
    pub fn write_with_options(
        expr: &CompactExpr,
        config: &Config,
        options: &OmmlOptions,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let prepared = super::prepare_leading_scripts(expr, config)?;
        Self::write_with_options_limited(&prepared, options, &config.output_limits())
    }

    fn write_with_options_limited(
        expr: &CompactExpr,
        options: &OmmlOptions,
        limits: &OutputLimits,
    ) -> Result<(String, Vec<Diagnostic>)> {
        let vertical = super::arrowvert_as_double_bar(expr);
        let expr = &*vertical;
        let mut e = Emitter::new(
            &expr.arena,
            options,
            MathStyle::from(expr.display),
            limits.clone(),
        );
        if options.display_block {
            e.host_style = MathStyle::Display;
            e.open_root("m:oMathPara");
            e.paragraph_props(options.justification);
            e.buf.push_str("<m:oMath>");
        } else {
            e.open_root("m:oMath");
        }
        e.start(expr);
        e.roots(expr);
        e.buf.push_str("</m:oMath>");
        if options.display_block {
            e.buf.push_str("</m:oMathPara>");
        }
        Ok((e.buf.finish()?, e.diags))
    }

    /// Write a display-math paragraph (`m:oMathPara`) holding one `m:oMath`
    /// per equation. The paragraph's justification wins over
    /// `options.justification`; `options.display_block` is ignored.
    ///
    /// ```
    /// use mathema::{Config, OmmlOptions};
    /// use mathema::reader::omml::OmmlReader;
    /// use mathema::writer::omml::OmmlWriter;
    ///
    /// let omml = r#"<m:oMathPara xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:oMathParaPr><m:jc m:val="right"/></m:oMathParaPr><m:oMath><m:r><m:t>a</m:t></m:r></m:oMath><m:oMath><m:r><m:t>b</m:t></m:r></m:oMath></m:oMathPara>"#;
    /// let config = Config::default();
    /// let para = OmmlReader::parse_paragraph(omml, &config).unwrap();
    /// let (out, _) = OmmlWriter::write_paragraph(&para, &config, &OmmlOptions::default()).unwrap();
    /// assert_eq!(out, omml);
    /// ```
    ///
    /// # Errors
    ///
    /// Fails when an equation nests deeper than `config.max_depth` (subject to
    /// the crate-wide safe depth ceiling), or when its arena references are
    /// structurally invalid.
    pub fn write_paragraph(
        paragraph: &OmmlParagraph,
        config: &Config,
        options: &OmmlOptions,
    ) -> Result<(String, Vec<Diagnostic>)> {
        for eq in &paragraph.equations {
            super::validate_compact_for_write(eq, config)?;
        }
        let equations: Vec<_> = paragraph
            .equations
            .iter()
            .map(super::arrowvert_as_double_bar)
            .collect();
        let empty = AstArena::new();
        let mut e = Emitter::new(&empty, options, MathStyle::Text, config.output_limits());
        e.open_root("m:oMathPara");
        e.paragraph_props(paragraph.justification.or(options.justification));
        for eq in &equations {
            e.arena = &eq.arena;
            e.style = MathStyle::from(eq.display);
            // A paragraph is display math.
            e.host_style = MathStyle::Display;
            e.buf.push_str("<m:oMath>");
            e.start(eq);
            e.roots(eq);
            e.buf.push_str("</m:oMath>");
        }
        if equations.is_empty() {
            // CT_OMathPara requires at least one m:oMath.
            e.buf.push_str("<m:oMath></m:oMath>");
        }
        e.buf.push_str("</m:oMathPara>");
        Ok((e.buf.finish()?, e.diags))
    }
}

/// Whether an OMML element is an argument of the object it is in, which
/// holds a list of its own (CT_OMathArg): what is beside the object is not
/// beside what the element holds.
fn is_argument_element(tag: &str) -> bool {
    matches!(
        tag,
        "m:e" | "m:num" | "m:den" | "m:sub" | "m:sup" | "m:deg" | "m:lim" | "m:fName"
    )
}

fn dropped_size_message(host: OmmlRunProperties) -> &'static str {
    match host {
        OmmlRunProperties::None => {
            "font sizes need host run properties (OmmlRunProperties::WordprocessingMl or DrawingMl) and were dropped"
        },
        OmmlRunProperties::WordprocessingMl => {
            "font sizes were dropped from an OMML construct that has no size property"
        },
        OmmlRunProperties::DrawingMl => {
            "DrawingML has no host property for this OMML control glyph size and it was dropped"
        },
    }
}

/// Whether the expression holds a color, which pure OMML drops.
pub(crate) fn has_colors(expr: &CompactExpr) -> bool {
    expr.arena
        .nodes()
        .iter()
        .any(|node| matches!(node, CompactNode::Color { .. }))
}

/// Drop every color, so that normalization joins what a color kept apart as
/// it joins it in the OMML read back. (Nesting is bounded: a chain of colors
/// is at most as long as the tree is deep.)
pub(crate) fn drop_colors(expr: &mut CompactExpr) {
    for raw in 0..expr.arena.nodes().len() as u32 {
        let id = NodeId::new(raw);
        let mut content = id;
        while let CompactNode::Color { content: inner, .. } = *expr.arena.node(content) {
            content = inner;
        }
        expr.arena.replace_from(id, content);
    }
}

/// Map a [`PhantomKind`] to OMML `phantPr` flags
/// `(show, zero_wid, zero_asc, zero_desc)`, where `show` is whether the
/// content is visible (`\smash` family) versus invisible (`\phantom` family).
pub(crate) fn phantom_pr_flags(kind: PhantomKind) -> (bool, bool, bool, bool) {
    match kind {
        // Invisible, all dimensions kept.
        PhantomKind::Full => (false, false, false, false),
        // \vphantom: invisible, zero width, keep height/depth.
        PhantomKind::Vertical => (false, true, false, false),
        // \hphantom: invisible, keep width, zero height/depth.
        PhantomKind::Horizontal => (false, false, true, true),
        // \smash: visible, zero height and depth.
        PhantomKind::SmashBoth => (true, false, true, true),
        // \smash[t]: visible, zero height (ascent) only.
        PhantomKind::SmashTop => (true, false, true, false),
        // \smash[b]: visible, zero depth (descent) only.
        PhantomKind::SmashBottom => (true, false, false, true),
    }
}

/// Decompose a [`TextStyle`] into OMML `(sty, scr)` values.
fn decompose_style(style: TextStyle) -> (&'static str, Option<&'static str>) {
    match style {
        TextStyle::Normal => ("p", None),
        TextStyle::Bold => ("b", None),
        TextStyle::Italic => ("i", None),
        TextStyle::BoldItalic => ("bi", None),
        TextStyle::Script => ("p", Some("script")),
        TextStyle::BoldScript => ("b", Some("script")),
        TextStyle::Fraktur => ("p", Some("fraktur")),
        TextStyle::BoldFraktur => ("b", Some("fraktur")),
        TextStyle::DoubleStruck => ("p", Some("double-struck")),
        TextStyle::SansSerif => ("p", Some("sans-serif")),
        TextStyle::SansSerifBold => ("b", Some("sans-serif")),
        TextStyle::SansSerifItalic => ("i", Some("sans-serif")),
        TextStyle::SansSerifBoldItalic => ("bi", Some("sans-serif")),
        TextStyle::Monospace => ("p", Some("monospace")),
    }
}

fn column_align_val(align: ColumnAlign) -> &'static str {
    match align {
        ColumnAlign::Left => "left",
        ColumnAlign::Center => "center",
        ColumnAlign::Right => "right",
    }
}

/// Formatting inherited from enclosing `Styled` and `Color` nodes.
#[derive(Clone, Copy, Default)]
struct Fmt {
    style: Option<TextStyle>,
    color: Option<[u8; 3]>,
}

/// Leaf kinds written as math runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Leaf {
    Number,
    Identifier,
    Operator,
    Symbol,
}

struct Emitter<'a> {
    buf: OutputBuffer,
    arena: &'a AstArena,
    host: OmmlRunProperties,
    /// The size of ordinary text in points.
    base_pt: f64,
    /// A host run size in hundredths of a point. Word's `w:sz` is emitted in
    /// half points from this canonical unit.
    run_size: Option<u32>,
    style: MathStyle,
    /// Whether a box keeps an atom class ([`OmmlAtomBoxes`]). Without, the
    /// output is written for how Office shows it.
    atom_boxes: bool,
    /// How many operators may still be nested, each the operand of the one
    /// before (`\log\sin x`): none where their objects could make the output
    /// too deep to read.
    operands: u8,
    /// Whether a large sign that is a symbol alone is an `m:nary`, which is
    /// what makes it large in Office. All of an expression are, or none: they
    /// stay runs, which can have a size and a weight, where one of them may
    /// have either, and in a deep expression.
    large_signs: bool,
    /// Whether so many signs are in one another that the expression is written
    /// without the objects that Office needs and the colors of their signs:
    /// each is a level more for a reader.
    crowded: bool,
    /// Whether an operator that Office does not space has a box that makes it.
    /// It is a level more, too, also in the signs that LaTeX has.
    operator_boxes: bool,
    /// Whether the equation has sizes.
    sized: bool,
    /// Set when `node` is called for the node itself, its size applied.
    entered: bool,
    /// The style that the reader of the output knows, for the sizes of runs.
    host_style: MathStyle,
    diags: Vec<Diagnostic>,
    seen: HashSet<Cow<'static, str>>,
    /// Whether the name of a function is written, whose letters are one run.
    in_name: bool,
    /// The last run of such letters.
    name_run: Option<NameRun>,
    /// The group a box being written holds, which the box already makes one
    /// atom: a second box around it would be read back as another atom.
    box_group: NodeId,
    /// The operand occupying all of an applied m:fName, which groups its
    /// contents already; a bare operator there is written as an m:nary.
    application_head: NodeId,
    /// A sign that is all of an operator that Office spaces already: it needs
    /// no box of its own.
    sole_sign: NodeId,
    /// The sign of an operator that nothing follows, which Office must not
    /// take for a relation or a binary operator.
    text_sign: NodeId,
    /// The class of an operator Office does not space that the node written
    /// last ends with, which the row writes the space after.
    trailing: Option<AtomType>,
    /// A binary operator after a bar that opens, which TeX takes for a sign.
    /// Office takes the bar for no bracket and spaces what follows it.
    tight_sign: NodeId,
    /// The label of an arrow on the other side, when the labels are nested.
    outer_label: NodeId,
    /// The background of the box being written, which Word shades its runs in.
    shade: Option<[u8; 3]>,
    /// The colon of a relation, written as U+2236 RATIO.
    ratio_sign: NodeId,
    /// The atoms after an n-ary operator that Office needs in its body.
    operand: smallvec::SmallVec<[NodeId; 8]>,
    /// Whether something is before what is being written in its OMML
    /// container: U+2061 that starts a sequence would apply it.
    preceded: bool,
    /// Whether something follows what is being written in its OMML
    /// container: U+2061 that ends a sequence would apply to it.
    followed: bool,
    /// The two above of each argument element being written: one starts
    /// alone in its container, and they come back when it is closed.
    beside: Vec<(bool, bool, usize)>,
    /// Whether the next argument element opened keeps `followed`: the
    /// reader looks through a leading-script base and an n-ary body for an
    /// operator whose body is empty.
    through: bool,
    /// The comma or colon that was the last run written.
    mark: Option<Mark>,
    /// Where the last letter, normal text or object written ends.
    word_end: usize,
}

/// A run of a comma or a colon.
struct Mark {
    end: usize,
    /// Whether Word can take it for a decimal comma: no letter and no object
    /// is before it.
    decimal: bool,
    /// Whether TeX sets a space after it, and Word should.
    punctuation: bool,
}

/// Letters of a name of a function, as written in one run.
struct NameRun {
    start: usize,
    end: usize,
    text: String,
    /// Whether a style is not given, but that of words or variables.
    plain: bool,
    sty: Option<&'static str>,
    scr: Option<&'static str>,
    size: Option<u32>,
    host: Host,
}

impl<'a> Emitter<'a> {
    fn new(
        arena: &'a AstArena,
        options: &OmmlOptions,
        style: MathStyle,
        limits: OutputLimits,
    ) -> Self {
        // Allow about one run per arena node. Bound the initial reservation
        // since a caller's arena can also contain unreachable nodes.
        let capacity = 32 * arena.node_count().clamp(16, 256);
        Self {
            buf: OutputBuffer::new(capacity, limits),
            arena,
            host: options.run_properties,
            atom_boxes: options.keeps_atom_boxes(),
            operands: 0,
            large_signs: false,
            crowded: false,
            operator_boxes: false,
            base_pt: f64::from(crate::ast::attrs::DEFAULT_BASE_SIZE_PT),
            run_size: None,
            style,
            host_style: style,
            sized: false,
            entered: false,
            diags: Vec::new(),
            seen: HashSet::new(),
            in_name: false,
            name_run: None,
            box_group: NodeId::NONE,
            application_head: NodeId::NONE,
            sole_sign: NodeId::NONE,
            text_sign: NodeId::NONE,
            tight_sign: NodeId::NONE,
            outer_label: NodeId::NONE,
            shade: None,
            trailing: None,
            ratio_sign: NodeId::NONE,
            operand: smallvec::SmallVec::new(),
            preceded: false,
            followed: false,
            beside: Vec::new(),
            through: false,
            mark: None,
            word_end: usize::MAX,
        }
    }

    fn diagnostics(
        arena: &'a AstArena,
        options: &OmmlOptions,
        style: MathStyle,
        limits: &OutputLimits,
    ) -> Self {
        Self {
            buf: OutputBuffer::counting(limits),
            arena,
            host: options.run_properties,
            atom_boxes: options.keeps_atom_boxes(),
            operands: 0,
            large_signs: false,
            crowded: false,
            operator_boxes: false,
            base_pt: f64::from(crate::ast::attrs::DEFAULT_BASE_SIZE_PT),
            run_size: None,
            style,
            host_style: style,
            sized: false,
            entered: false,
            diags: Vec::new(),
            seen: HashSet::new(),
            in_name: false,
            name_run: None,
            box_group: NodeId::NONE,
            application_head: NodeId::NONE,
            sole_sign: NodeId::NONE,
            text_sign: NodeId::NONE,
            tight_sign: NodeId::NONE,
            outer_label: NodeId::NONE,
            shade: None,
            trailing: None,
            ratio_sign: NodeId::NONE,
            operand: smallvec::SmallVec::new(),
            preceded: false,
            followed: false,
            beside: Vec::new(),
            through: false,
            mark: None,
            word_end: usize::MAX,
        }
    }

    fn loss(&mut self, message: impl Into<Cow<'static, str>>) {
        self.report_once(DiagnosticKind::Warning, message.into());
    }

    fn report_once(&mut self, kind: DiagnosticKind, message: Cow<'static, str>) {
        if !self.seen.contains(message.as_ref()) {
            self.diags.push(Diagnostic {
                kind,
                message: message.to_string(),
                span: None,
            });
            self.seen.insert(message);
        }
    }

    // ── XML primitives ──────────────────────────────────────────────────

    fn open_root(&mut self, tag: &str) {
        self.buf.push('<');
        self.buf.push_str(tag);
        self.buf.push_str(" xmlns:m=\"");
        self.buf.push_str(MATH_NS);
        self.buf.push('"');
        match self.host {
            OmmlRunProperties::None => {},
            OmmlRunProperties::WordprocessingMl => {
                self.buf.push_str(" xmlns:w=\"");
                self.buf.push_str(WML_NS);
                self.buf.push('"');
            },
            OmmlRunProperties::DrawingMl => {
                self.buf.push_str(" xmlns:a=\"");
                self.buf.push_str(DML_NS);
                self.buf.push('"');
            },
        }
        self.buf.push('>');
    }

    fn paragraph_props(&mut self, jc: Option<OmmlJustification>) {
        if let Some(jc) = jc {
            self.buf.push_str("<m:oMathParaPr>");
            self.val("m:jc", jc.as_omml());
            self.buf.push_str("</m:oMathParaPr>");
        }
    }

    fn open(&mut self, tag: &str) {
        self.buf.push('<');
        self.buf.push_str(tag);
        self.buf.push('>');
        if is_argument_element(tag) {
            let start = self.buf.logical_len();
            self.beside.push((self.preceded, self.followed, start));
            self.preceded = false;
            self.followed &= std::mem::take(&mut self.through);
        }
    }

    fn close(&mut self, tag: &str) {
        if is_argument_element(tag)
            && let Some((preceded, followed, start)) = self.beside.pop()
        {
            (self.preceded, self.followed) = (preceded, followed);
            // A relation after an n-ary operator ends the argument, which the
            // row does not space after.
            self.trailing = None;
            // Office draws a dotted box in an argument that holds nothing.
            if !self.atom_boxes && self.buf.logical_len() == start {
                self.run(EMPTY_ARGUMENT, None, None, false, Host::default());
            }
        }
        self.close_empty(tag);
        if tag != "m:r" {
            self.word_end = self.buf.logical_len();
        }
    }

    /// The end tag alone: of an argument that may hold nothing.
    fn close_empty(&mut self, tag: &str) {
        self.buf.push_str("</");
        self.buf.push_str(tag);
        self.buf.push('>');
    }

    /// Hide the limits an n-ary operator does not have. Word for Windows 2019
    /// sets the body of one with a hidden limit apart from the sign, so the
    /// Word dialects write U+200B in the limit instead, which the reader
    /// reads as none.
    fn hide_limits(&mut self, sub: NodeId, sup: NodeId) {
        if !self.atom_boxes {
            return;
        }
        if sub.is_none() {
            self.on("m:subHide");
        }
        if sup.is_none() {
            self.on("m:supHide");
        }
    }

    /// The scripts of an n-ary operator. One it does not have is hidden and
    /// stays empty, or holds U+200B in the Word dialects.
    fn nary_scripts(&mut self, sub: NodeId, sup: NodeId, fmt: Fmt) {
        let style = self.style;
        for (tag, id, style) in [("m:sub", sub, style.sub()), ("m:sup", sup, style.sup())] {
            if id.is_some() {
                self.with_style(style, |e| e.arg(tag, id, fmt));
            } else if !self.atom_boxes {
                self.open(tag);
                self.close(tag);
            } else {
                self.buf.push('<');
                self.buf.push_str(tag);
                self.buf.push('>');
                self.close_empty(tag);
            }
        }
    }

    /// Run a child writer under a temporary TeX math style.
    fn with_style<T>(&mut self, style: MathStyle, f: impl FnOnce(&mut Self) -> T) -> T {
        let previous = self.style;
        self.style = style;
        let result = f(self);
        self.style = previous;
        result
    }

    /// `<tag m:val="val"/>`.
    fn val(&mut self, tag: &str, val: &str) {
        self.buf.push('<');
        self.buf.push_str(tag);
        self.buf.push_str(" m:val=\"");
        self.attr_text(val);
        self.buf.push_str("\"/>");
    }

    fn on(&mut self, tag: &str) {
        self.val(tag, "1");
    }

    /// A switch that is off by default. Word for Windows 2019 can take one that
    /// is not written for one that is on, so the Word dialects write each.
    fn switch(&mut self, tag: &str, on: bool) {
        if on || !self.atom_boxes {
            self.val(tag, if on { "1" } else { "0" });
        }
    }

    /// Escape the run text after `run` has removed illegal XML characters.
    fn text(&mut self, s: &str) {
        fn entity(c: char) -> Option<&'static str> {
            match c {
                '<' => Some("&lt;"),
                '>' => Some("&gt;"),
                '&' => Some("&amp;"),
                // A literal CR would be normalized to LF by the reader.
                '\r' => Some("&#13;"),
                _ => None,
            }
        }

        let mut start = 0;
        for (at, b) in s.bytes().enumerate() {
            if let Some(escaped) = entity(char::from(b)) {
                // Each entity begins at a single-byte ASCII character.
                self.buf.push_str(&s[start..at]);
                self.buf.push_str(escaped);
                start = at + 1;
            }
        }
        self.buf.push_str(&s[start..]);
    }

    fn attr_text(&mut self, s: &str) {
        for ch in s.chars() {
            match ch {
                '<' => self.buf.push_str("&lt;"),
                '>' => self.buf.push_str("&gt;"),
                '&' => self.buf.push_str("&amp;"),
                '"' => self.buf.push_str("&quot;"),
                // Attribute-value normalization would turn these into spaces.
                '\t' => self.buf.push_str("&#9;"),
                '\n' => self.buf.push_str("&#10;"),
                '\r' => self.buf.push_str("&#13;"),
                c if is_xml_char(c) => self.buf.push(c),
                _ => self.loss("a character that XML cannot represent was dropped"),
            }
        }
    }

    /// A `CT_Char` value: at most one character.
    fn char_val(&mut self, tag: &str, s: &str, what: &str) {
        let mut chars = s.chars();
        if let (Some(first), Some(_)) = (chars.next(), chars.next()) {
            self.loss(format!(
                "OMML {what} holds one character; only {first:?} of {s:?} was written"
            ));
            let mut tmp = [0u8; 4];
            self.val(tag, first.encode_utf8(&mut tmp));
        } else {
            self.val(tag, s);
        }
    }

    // ── Runs ────────────────────────────────────────────────────────────

    /// `<m:r>` with math properties `(scr, sty)` or `nor`, host properties
    /// and text.
    fn run(&mut self, text: &str, sty: Option<&str>, scr: Option<&str>, nor: bool, host: Host) {
        let start = self.buf.logical_len();
        // Word leaves out the space after a comma or a colon before normal
        // text, and after a comma before a digit that no letter or object is
        // on the other side of, where it takes the comma for a decimal one.
        // U+200B after the mark brings the space back; U+2009 would come on
        // top of it.
        if let Some(mark) = self.mark.take()
            && mark.punctuation
            && mark.end == start
            && if nor {
                text.chars().any(is_xml_char)
            } else {
                mark.decimal
                    && scr.is_none()
                    && matches!(sty, None | Some("p"))
                    && text.starts_with(char::is_numeric)
            }
        {
            self.write_run(EMPTY_ARGUMENT, None, None, false, Host::default());
        }
        self.write_run(text, sty, scr, nor, host);
        let end = self.buf.logical_len();
        if !nor && matches!(text, "," | ":") {
            self.mark = Some(Mark {
                end,
                decimal: text == "," && self.word_end != start,
                punctuation: false,
            });
        }
        if nor || text.ends_with(char::is_alphabetic) {
            self.word_end = end;
        }
    }

    fn write_run(
        &mut self,
        text: &str,
        sty: Option<&str>,
        scr: Option<&str>,
        nor: bool,
        host: Host,
    ) {
        // Most unstyled runs are a single identifier, numeral or operator.
        if !nor
            && sty.is_none()
            && scr.is_none()
            && self.run_size.is_none()
            && !host.bold
            && !host.italic
            && host.color.is_none()
            && self.shade.is_none()
            && text
                .chars()
                .all(|c| c > ' ' && !matches!(c, '<' | '>' | '&' | '\u{FFFE}' | '\u{FFFF}'))
        {
            self.buf.push_str("<m:r><m:t>");
            self.buf.push_str(text);
            self.buf.push_str("</m:t></m:r>");
            return;
        }

        let sanitized: String;
        let plain = text.bytes().all(|b| matches!(b, b' '..=b'~'));
        let text = if plain || text.chars().all(is_xml_char) {
            text
        } else {
            self.loss("a character that XML cannot represent was dropped");
            sanitized = text.chars().filter(|&c| is_xml_char(c)).collect();
            if sanitized.is_empty() {
                return;
            }
            &sanitized
        };
        self.open("m:r");
        if nor || sty.is_some() || scr.is_some() {
            // CT_RPR: lit?, (nor | (scr?, sty?)), brk?, aln?
            self.open("m:rPr");
            if nor {
                self.buf.push_str("<m:nor/>");
            } else {
                if let Some(scr) = scr {
                    self.val("m:scr", scr);
                }
                if let Some(sty) = sty {
                    self.val("m:sty", sty);
                }
            }
            self.close("m:rPr");
        }
        self.host_props(host);
        if text
            .bytes()
            .any(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.buf.push_str("<m:t xml:space=\"preserve\">");
        } else {
            self.open("m:t");
        }
        self.text(text);
        self.close("m:t");
        self.close("m:r");
    }

    /// Start an equation. The size of ordinary text
    /// is written too, if it is known and the host has one.
    fn start(&mut self, expr: &CompactExpr) {
        // The plain dialect has neither operands nor colors.
        let plain = self.atom_boxes && self.host == OmmlRunProperties::None;
        let deep = plain
            || crate::ast::validate_read_depth(&expr.arena, expr.roots, MAX_OPERAND_DEPTH).is_err();
        let mut signs = Signs::default();
        if !deep {
            signs.after(&expr.arena, expr.arena.children(expr.roots), false, 0, 0);
        }
        self.crowded = deep || signs.typed && signs.crowded;
        self.operator_boxes = !deep && !signs.crowded;
        let shallow = !self.atom_boxes && !deep;
        self.operands = if shallow && !self.crowded {
            MAX_OPERANDS
        } else {
            0
        };
        self.large_signs = false;
        if expr.meta.is_none() && !expr.arena.has_sizes() {
            self.large_signs = shallow
                && signs.typed
                && !signs.crowded
                && !signs.weighted
                && crate::ast::validate_read_depth(&expr.arena, expr.roots, MAX_SIGN_DEPTH).is_ok();
            self.sized = false;
            self.run_size = None;
            return;
        }
        self.base_pt = crate::ast::attrs::base_size_pt(expr.meta.as_deref());
        self.sized = expr.arena.has_sizes()
            && matches!(
                self.host,
                OmmlRunProperties::WordprocessingMl | OmmlRunProperties::DrawingMl
            );
        if expr.arena.has_sizes() && !self.sized {
            self.drop_size();
        }
        self.entered = false;
        let known = expr
            .meta
            .as_deref()
            .is_some_and(|meta| meta.base().is_some());
        self.run_size = (known
            && matches!(
                self.host,
                OmmlRunProperties::WordprocessingMl | OmmlRunProperties::DrawingMl
            ))
        .then(|| {
            let size = (self.base_pt * 100.0).round();
            match self.host {
                OmmlRunProperties::DrawingMl => {
                    size.clamp(f64::from(DML_SIZE_MIN), f64::from(DML_SIZE_MAX)) as u32
                },
                _ => size.clamp(1.0, f64::from(u32::MAX)) as u32,
            }
        });
    }

    /// The background Word shades the content of a box in, for an opaque color.
    fn shade_of(&self, bg_color: StrId) -> Option<[u8; 3]> {
        if self.atom_boxes || self.host != OmmlRunProperties::WordprocessingMl {
            return None;
        }
        crate::css_colors::paint::concrete(self.arena.str_val(bg_color))
            .filter(|c| c.alpha == 255)
            .map(|c| c.rgb())
    }

    /// The nodes of a formula. Word gives all of a formula the background of
    /// its first run, so one that starts with a shaded box and goes on after it
    /// starts with an empty run.
    fn roots(&mut self, expr: &'a CompactExpr) {
        let arena = &expr.arena;
        let roots = arena.children(expr.roots);
        let mut at = roots.first().copied();
        let mut alone = roots.len() == 1;
        let mut shaded = false;
        while let Some(id) = at {
            at = match *arena.node(id) {
                CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                    alone &= span.len() == 1;
                    arena.children(span).first().copied()
                },
                CompactNode::Color { content, .. } | CompactNode::MathAtom { content, .. } => {
                    Some(content)
                },
                CompactNode::Subscript { base, .. }
                | CompactNode::Superscript { base, .. }
                | CompactNode::SubSup { base, .. } => {
                    alone = false;
                    Some(base)
                },
                CompactNode::Boxed {
                    content, bg_color, ..
                } if !shaded
                    && self.shade_of(bg_color).is_some()
                    && !writes_nothing(arena, content, false) =>
                {
                    shaded = true;
                    if alone {
                        break;
                    }
                    Some(content)
                },
                // The empty run would make a sign that has no operand before
                // it a binary operator.
                CompactNode::Symbol(SymbolKind::BinaryOp, _) if shaded => {
                    if self.writes_signs_as_text()
                        && let CompactNode::Symbol(_, sid) = *arena.node(id)
                        && lone_operator_kind(arena.str_val(sid)).is_some()
                    {
                        self.tight_sign = id;
                    }
                    None
                },
                _ => None,
            };
        }
        if shaded && !alone {
            self.buf
                .push_str(&format!("<m:r><m:t>{EMPTY_ARGUMENT}</m:t></m:r>"));
        }
        self.seq(roots, Fmt::default());
    }

    /// Whether an object's own sign has a color or is on a background.
    fn paints(&self, color: Option<[u8; 3]>) -> bool {
        color.is_some() || self.shade.is_some()
    }

    /// The properties of an object's own sign: its color, and its size.
    fn control(&mut self, id: NodeId, color: Option<[u8; 3]>) {
        if self.paints(color) || self.run_size.is_some() || self.sized {
            self.control_props(id, color);
        }
    }

    #[cold]
    fn control_props(&mut self, id: NodeId, color: Option<[u8; 3]>) {
        let own = self.arena.attrs(id).and_then(|attrs| attrs.glyph_size);
        let mut size = own.map(|size| self.hundredths(size)).or(self.run_size);
        if size.is_some() && self.host != OmmlRunProperties::WordprocessingMl {
            self.drop_size();
            size = None;
        }
        self.sign_props(color, size);
    }

    /// The properties of an object that only its color is written of.
    fn sign_color(&mut self, color: Option<[u8; 3]>) {
        if self.paints(color) {
            self.sign_props(color, None);
        }
    }

    /// `<tag>` with the color of the object's sign alone, if it has one.
    fn sign_color_in(&mut self, tag: &str, color: Option<[u8; 3]>) {
        if self.paints(color) && self.host != OmmlRunProperties::None && !self.crowded {
            self.open(tag);
            self.sign_color(color);
            self.close(tag);
        }
    }

    /// `m:ctrlPr`, the last of an object's properties. Word and PowerPoint
    /// paint the object's sign with it: the operator, the bar, the fences.
    fn sign_props(&mut self, color: Option<[u8; 3]>, size: Option<u32>) {
        let color = color.filter(|_| !self.crowded);
        let shade = self.shade.filter(|_| !self.crowded);
        if color.is_none() && size.is_none() && shade.is_none() {
            return;
        }
        match self.host {
            OmmlRunProperties::None => {},
            OmmlRunProperties::WordprocessingMl => {
                self.buf.push_str("<m:ctrlPr><w:rPr>");
                if let Some([r, g, b]) = color {
                    self.buf
                        .push_str(&format!("<w:color w:val=\"{r:02X}{g:02X}{b:02X}\"/>"));
                }
                if let Some(size) = size {
                    self.buf.push_str(&format!(
                        "<w:sz w:val=\"{}\"/>",
                        Self::word_half_points(size).min(u32::from(u16::MAX))
                    ));
                }
                self.shading(shade);
                self.buf.push_str("</w:rPr></m:ctrlPr>");
            },
            OmmlRunProperties::DrawingMl => {
                if let Some([r, g, b]) = color {
                    self.buf.push_str(&format!(
                        "<m:ctrlPr><a:rPr><a:solidFill><a:srgbClr val=\"{r:02X}{g:02X}{b:02X}\"/></a:solidFill></a:rPr></m:ctrlPr>"
                    ));
                }
            },
        }
    }

    /// `w:shd`, the background of a run or an object's sign.
    fn shading(&mut self, shade: Option<[u8; 3]>) {
        if let Some([r, g, b]) = shade {
            self.buf.push_str(&format!(
                "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{r:02X}{g:02X}{b:02X}\"/>"
            ));
        }
    }

    fn drop_size(&mut self) {
        self.report_once(
            DiagnosticKind::Info,
            Cow::Borrowed(dropped_size_message(self.host)),
        );
    }

    /// Whether a node or its own sign has a font size.
    fn has_size(&self, id: NodeId) -> bool {
        self.sized && self.arena.attrs(id).is_some()
    }

    /// The run size that gives the node its font size where it is.
    #[cold]
    fn size_of(&self, id: NodeId) -> Option<u32> {
        Some(self.hundredths(self.arena.attrs(id)?.size?))
    }

    /// The run size in hundredths of a point where it is written.
    fn hundredths(&self, size: FontSize) -> u32 {
        let level = [1.0, 0.7, 0.5][self.host_style.size_class().min(2)];
        let points = size.scale(self.base_pt) * self.base_pt / level;
        let size = (points * 100.0).round();
        match self.host {
            OmmlRunProperties::DrawingMl => {
                size.clamp(f64::from(DML_SIZE_MIN), f64::from(DML_SIZE_MAX)) as u32
            },
            _ => size.clamp(1.0, f64::from(u32::MAX)) as u32,
        }
    }

    fn word_half_points(size: u32) -> u32 {
        (size.saturating_add(25) / 50).max(1)
    }

    fn host_props(&mut self, host: Host) {
        if host == Host::default() && self.run_size.is_none() && self.shade.is_none() {
            return;
        }
        match self.host {
            OmmlRunProperties::None => {
                if host.color.is_some() {
                    self.loss(
                        "run color needs host run properties (OmmlRunProperties::WordprocessingMl \
                         or DrawingMl) and was dropped",
                    );
                }
                if self.run_size.is_some() {
                    self.drop_size();
                }
                if host.bold || host.italic {
                    self.loss(
                        "bold or italic normal text needs host run properties \
                         (OmmlRunProperties::WordprocessingMl or DrawingMl) and was dropped",
                    );
                }
            },
            OmmlRunProperties::WordprocessingMl => {
                // CT_RPr child order: rFonts, b, i, ..., color, sz, ..., shd
                // (ECMA-376 §17.3.2.28).
                self.open("w:rPr");
                if host.math_font {
                    self.buf.push_str(&format!(
                        "<w:rFonts w:ascii=\"{MATH_FONT}\" w:hAnsi=\"{MATH_FONT}\"/>"
                    ));
                } else if host.monospace {
                    self.buf.push_str(&format!(
                        "<w:rFonts w:ascii=\"{MONOSPACE_FONT}\" w:hAnsi=\"{MONOSPACE_FONT}\"/>"
                    ));
                }
                if host.bold {
                    self.buf.push_str("<w:b/>");
                }
                if host.italic {
                    self.buf.push_str("<w:i/>");
                }
                if let Some([r, g, b]) = host.color {
                    self.buf
                        .push_str(&format!("<w:color w:val=\"{r:02X}{g:02X}{b:02X}\"/>"));
                }
                if let Some(size) = self.run_size {
                    self.buf.push_str(&format!(
                        "<w:sz w:val=\"{}\"/>",
                        Self::word_half_points(size).min(u32::from(u16::MAX))
                    ));
                }
                self.shading(self.shade);
                self.close("w:rPr");
            },
            OmmlRunProperties::DrawingMl => {
                self.buf.push_str("<a:rPr");
                if host.bold {
                    self.buf.push_str(" b=\"1\"");
                }
                if host.italic {
                    self.buf.push_str(" i=\"1\"");
                }
                if let Some(size) = self.run_size {
                    self.buf.push_str(&format!(" sz=\"{size}\""));
                }
                if host.color.is_none() && !host.math_font && !host.monospace {
                    self.buf.push_str("/>");
                    return;
                }
                self.buf.push('>');
                // The fill is before the font (ECMA-376 §21.1.2.3.9).
                if let Some([r, g, b]) = host.color {
                    self.buf.push_str(&format!(
                        "<a:solidFill><a:srgbClr val=\"{r:02X}{g:02X}{b:02X}\"/></a:solidFill>"
                    ));
                }
                if host.math_font {
                    self.buf
                        .push_str(&format!("<a:latin typeface=\"{MATH_FONT}\"/>"));
                } else if host.monospace {
                    self.buf
                        .push_str(&format!("<a:latin typeface=\"{MONOSPACE_FONT}\"/>"));
                }
                self.buf.push_str("</a:rPr>");
            },
        }
    }

    fn leaf(&mut self, sid: StrId, kind: Leaf, fmt: Fmt) {
        self.leaf_text(self.arena.str_val(sid), kind, fmt);
    }

    fn leaf_text(&mut self, text: &str, kind: Leaf, fmt: Fmt) {
        let style = match fmt.style {
            Some(TextStyle::Italic) if kind != Leaf::Operator => None,
            other => other,
        };
        let (sty, scr) = match (kind, style) {
            // TeX's Greek capitals are upright. Word's default is italic for
            // every letter ([MS-OI29500] 2.1.1705), while our reader takes an
            // unstyled capital as upright, so both styles are written.
            (Leaf::Identifier, None) if is_lone_greek_capital(text) => {
                (Some(if fmt.style.is_none() { "p" } else { "i" }), None)
            },
            (Leaf::Identifier, None) => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    // A single letter is math italic by default.
                    (Some(c), None) if c.is_alphabetic() => (None, None),
                    // One of several letters is upright (see the MathML writer)
                    // unless it is in an italic style.
                    (Some(_), Some(_))
                        if fmt.style.is_none() && text.chars().all(char::is_alphabetic) =>
                    {
                        (Some("p"), None)
                    },
                    _ => (Some("i"), None),
                }
            },
            (Leaf::Operator, None) => (Some("p"), None),
            (Leaf::Symbol, None | Some(TextStyle::Normal))
                if !self.atom_boxes && is_slanted_by_office(text) =>
            {
                (Some("p"), None)
            },
            // TeX's bold signs are upright.
            (Leaf::Symbol, Some(TextStyle::BoldItalic))
                if !self.atom_boxes && is_slanted_by_office(text) =>
            {
                (Some("b"), None)
            },
            (Leaf::Number | Leaf::Symbol, None | Some(TextStyle::Normal)) => (None, None),
            (_, Some(st)) => {
                let (sty, scr) = decompose_style(st);
                (Some(sty), scr)
            },
        };
        let host = Host {
            color: fmt.color,
            // Word writes both, and it tells `\boldsymbol` from `\mathbf`.
            bold: sty == Some("b")
                && style == Some(TextStyle::BoldItalic)
                && self.host != OmmlRunProperties::None,
            ..Host::default()
        };
        if kind == Leaf::Symbol && !self.atom_boxes {
            // Word has no glyph for a star in a math run, only in normal text.
            if text == "\u{2605}" {
                let host = Host {
                    math_font: self.host != OmmlRunProperties::None,
                    bold: matches!(style, Some(TextStyle::Bold | TextStyle::BoldItalic))
                        && self.host != OmmlRunProperties::None,
                    ..host
                };
                return self.run(text, None, None, true, host);
            }
            // TeX's bullet is as large as U+2022; Word draws U+2219 as a dot.
            if text == "\u{2219}" {
                return self.run("\u{2022}", sty, scr, false, host);
            }
        }
        if self.in_name
            && kind == Leaf::Identifier
            && fmt.color.is_none()
            && !text.is_empty()
            && text.chars().all(char::is_alphabetic)
        {
            return self.name_letters(text, style.is_none(), (sty, scr), host);
        }
        self.run(text, sty, scr, false, host);
    }

    fn text_node(&mut self, own: TextStyle, sid: StrId, fmt: Fmt) {
        let arena = self.arena;
        let text = arena.str_val(sid);
        if text.is_empty() {
            return;
        }
        let style = if own == TextStyle::Normal {
            fmt.style.unwrap_or(TextStyle::Normal)
        } else {
            own
        };
        if text.chars().all(char::is_whitespace) {
            // Whitespace reads back the same from a math run.
            let host = Host {
                color: fmt.color,
                ..Host::default()
            };
            self.run(text, None, None, false, host);
            return;
        }
        let monospace = style == TextStyle::Monospace && self.host != OmmlRunProperties::None;
        let (bold, italic) = match style {
            _ if monospace => (false, false),
            TextStyle::Normal => (false, false),
            TextStyle::Bold => (true, false),
            TextStyle::Italic => (false, true),
            TextStyle::BoldItalic => (true, true),
            other => {
                // The weight and the slant of `\textsf{\textbf{…}}` stay.
                let (bold, italic) = match decompose_style(other).0 {
                    "b" => (true, false),
                    "i" => (false, true),
                    "bi" => (true, true),
                    _ => (false, false),
                };
                let kept = if bold || italic {
                    "with its weight and slant only"
                } else {
                    "as plain text"
                };
                self.loss(format!(
                    "normal text cannot carry the {other:?} math style; written {kept}"
                ));
                (bold, italic)
            },
        };
        self.run(
            text,
            None,
            None,
            true,
            Host {
                bold,
                italic,
                color: fmt.color,
                monospace,
                math_font: false,
            },
        );
    }

    fn space(&mut self, width: Rational) {
        if width.num == 0 {
            return;
        }
        if width.num < 0 {
            self.loss("OMML cannot represent negative space; it was dropped");
            return;
        }
        let exact = MATH_SPACES
            .iter()
            .find(|&&(_, n, d)| Rational::new(n, d) == width)
            .map(|&(c, _, _)| c);
        let text: String = match exact {
            Some(c) => c.to_string(),
            None if width.den == 1 => "\u{2003}".repeat(width.num.min(64) as usize),
            None => {
                let target = width.as_f64();
                let (c, _, _) = MATH_SPACES
                    .iter()
                    .copied()
                    .min_by(|a, b| {
                        let da = (f64::from(a.1) / f64::from(a.2) - target).abs();
                        let db = (f64::from(b.1) / f64::from(b.2) - target).abs();
                        da.total_cmp(&db)
                    })
                    .expect("table is not empty");
                self.loss(format!(
                    "space of {width} em has no exact Unicode space; written as the nearest one"
                ));
                c.to_string()
            },
        };
        self.run(&text, None, None, false, Host::default());
    }

    // ── Structure ───────────────────────────────────────────────────────

    /// Write a sequence of siblings; `[name, U+2061, argument]` becomes
    /// `m:func`. A style switch is no atom and is passed over, as in MathML:
    /// the node before it is the name, the node after it the argument. An
    /// application followed by U+2061 is the name of the next (`f⁡x⁡y` is
    /// `func(func(f, x), y)`), as the reader reads an `m:func` before a
    /// U+2061 run. OMML has U+2061 only in `m:func`, and a run of it applies
    /// the nodes beside it in its container, whatever group of ours they are
    /// in. So U+2061 is written
    ///
    /// | name | argument | written as |
    /// |---|---|---|
    /// | a node | a node | `m:func`; an operand that writes nothing is an empty box |
    /// | a node | none, nothing follows in the container | the name, then a U+2061 run |
    /// | a node | none, something follows | `m:func`, an empty box for the argument |
    /// | none, first in the container | any | a U+2061 run |
    /// | none, after something in the container | none, nothing follows | a U+2061 run |
    /// | none, after something in the container | other | `m:func`, an empty box for the name |
    ///
    /// as an empty `m:fName` would leave the node before for the name, and
    /// an `m:func` with an empty `m:e` is a name alone (`\operatorname*{…}`).
    fn seq(&mut self, ids: &[NodeId], fmt: Fmt) {
        let previous_style = self.style;
        let (preceded, followed) = (self.preceded, self.followed);
        let arena = self.arena;
        let past_switches = |mut at: usize| {
            while at < ids.len() && matches!(*arena.node(ids[at]), CompactNode::StyleSwitch(_)) {
                at += 1;
            }
            at
        };
        // Whether a node is what fills an empty argument, which the reader
        // takes for none: it is written as none, or would be only later.
        let atom_boxes = self.atom_boxes;
        let fills_empty = |id: NodeId| atom_boxes && is_empty_argument(arena, id);
        // Whether a node other than a switch is written before `i`.
        let mut written = false;
        // Whether Office sets an operator's space after what is before `i`.
        let mut spaced = true;
        // The atom before `i`, for the space of an operator Office does not
        // space.
        let mut before: Option<Before> = None;
        let mut i = 0;
        while i < ids.len() {
            if let CompactNode::StyleSwitch(value) = *arena.node(ids[i]) {
                self.style = MathStyle::branch_from_switch(value);
                self.loss("OMML output does not preserve math style or size switches");
                i += 1;
                continue;
            }
            // The name, none for U+2061 that something in the container
            // but not here is before, unless it ends the container; then each
            // application: where its U+2061 and its argument are, the
            // argument the name of the next.
            let nameless = !written
                && preceded
                && self.is_apply(ids[i])
                && (followed || past_switches(i + 1) < ids.len());
            let name = (!nameless).then_some(i);
            let mut chain: smallvec::SmallVec<[(usize, Option<usize>); 4]> =
                smallvec::SmallVec::new();
            let mut apply = if nameless { i } else { past_switches(i + 1) };
            // MathML writes an explicit empty body as an ordinary atom
            // between the operator symbol and U+2061. It belongs to the
            // operator, just as it does for a sum with limits.
            if apply + 1 < ids.len()
                && self.is_apply(ids[apply + 1])
                && (crate::ast::normalize::is_empty_ordinary(arena, ids[apply])
                    || fills_empty(ids[apply]))
                && crate::writer::latex::is_bare_large_op(arena, ids[i])
                && (followed || past_switches(apply + 2) < ids.len())
            {
                apply += 1;
            }
            while apply < ids.len() && self.is_apply(ids[apply]) {
                let arg = past_switches(apply + 1);
                let arg = (arg < ids.len()).then_some(arg);
                chain.push((apply, arg));
                let Some(arg) = arg else { break };
                apply = past_switches(arg + 1);
            }
            let Some(&(last_apply, last_arg)) = chain.last() else {
                self.preceded = preceded || written;
                let end = if self.atom_boxes {
                    i + 1
                } else {
                    self.operand_end(ids, i)
                };
                self.followed = followed || end < ids.len();
                let emulated = self.emulated_class(ids[i]);
                if end > i + 1 {
                    self.applied(ids[i], &ids[i + 1..end], fmt);
                    let last = ids[end - 1];
                    before = Some(Before {
                        atom: crate::ast::atoms::classify_node_c_in(arena, last, self.style),
                        gap: THIN_MU,
                        spaced: false,
                    });
                    self.trailing = None;
                } else if let Some(class) = emulated {
                    let next = self.next_atom(ids, end);
                    let demoted = self.is_demoted(class, before, next);
                    let (mut left, mut right) = self.emulated_spaces(class, before, next);
                    // A space the source has beside the operator stands for
                    // as much of its own: it reads back as that space, so
                    // writing all of the operator's too would add it again
                    // each time.
                    left = left.saturating_sub(self.spaces_in_mu(ids[..i].iter().rev()));
                    right = right.saturating_sub(self.spaces_in_mu(ids[i + 1..].iter()));
                    // Beside a large operator, whose own space is almost all
                    // of it, a long arrow has none added: the reader gives the
                    // rest to the operator, as its body, and it would be added
                    // again each time.
                    if left.max(right) > 0 && self.long_arrow(ids[i]).is_some() {
                        left = if left <= 2 { 0 } else { left };
                        right = if right <= 2 { 0 } else { right };
                    }
                    self.math_space(left);
                    self.node(ids[i], fmt);
                    self.math_space(right);
                    // TeX takes a binary operator it does not space for an
                    // ordinary atom.
                    before = Some(Before {
                        atom: if demoted { AtomType::Ord } else { class },
                        gap: 0,
                        spaced: !demoted,
                    });
                } else {
                    let lone = !self.atom_boxes && self.is_lone_operator(ids[i]);
                    if lone && !spaced {
                        self.run("\u{2009}", None, None, false, Host::default());
                    }
                    if lone {
                        self.text_sign = self.sign_in(ids[i]);
                    }
                    if i > 0 && self.follows_open_bar(ids[i - 1], ids[i]) {
                        self.tight_sign = ids[i];
                    }
                    self.node(ids[i], fmt);
                    // A relation that was the body of an n-ary operator,
                    // written after it.
                    if let Some(class) = self.trailing.take() {
                        let next = self.next_atom(ids, end);
                        let (_, right) = self.emulated_spaces(class, before, next);
                        // Less the source's own, as above.
                        let mut right = right.saturating_sub(self.spaces_in_mu(ids[end..].iter()));
                        if right <= 2 && self.ends_with_long_arrow(ids[i]) {
                            right = 0;
                        }
                        self.math_space(right);
                        before = Some(Before {
                            atom: class,
                            gap: 0,
                            spaced: true,
                        });
                    } else if !self.atom_boxes && !self.is_glue(ids[i]) {
                        let atom = crate::ast::atoms::classify_node_c_in(arena, ids[i], self.style);
                        let gap = if atom == AtomType::Punct
                            || self.operator_head(ids[i]) == Some(Head::Nary)
                        {
                            THIN_MU
                        } else {
                            0
                        };
                        before = Some(Before {
                            atom,
                            gap,
                            spaced: self.office_spaced(ids[i]),
                        });
                    }
                }
                if end == i + 1
                    && !self.atom_boxes
                    && !self.is_script()
                    && self.is_punctuation(ids[i])
                    && let Some(mark) = &mut self.mark
                {
                    mark.punctuation = mark.end == self.buf.logical_len();
                }
                spaced = end > i + 1 || self.spaces_what_follows(ids[i]);
                written = true;
                i = end;
                continue;
            };
            spaced = true;
            before = Some(Before {
                atom: AtomType::Ord,
                gap: THIN_MU,
                spaced: false,
            });
            // A last U+2061 that applies nothing and ends the container.
            let trailing = last_arg.is_none() && !followed;
            let funcs = chain.len() - usize::from(trailing);
            (self.preceded, self.followed) = (preceded || written, true);
            for _ in 0..funcs {
                self.open("m:func");
                // An n-ary name keeps an explicit empty body, just as the
                // reader gives it for a missing or empty m:e.
                self.through = true;
                self.open("m:fName");
            }
            let in_name = self.in_name;
            self.in_name |= funcs > 0;
            let head = name
                .map(|name| ids[name])
                .filter(|&head| funcs == 0 || !fills_empty(head))
                .unwrap_or(NodeId::NONE);
            let outer = self.application_head;
            if funcs > 0 {
                self.application_head = head;
            }
            self.operand(head, fmt);
            self.application_head = outer;
            self.in_name = in_name;
            let mut at = name.unwrap_or(i);
            for &(apply, arg) in &chain[..funcs] {
                self.close("m:fName");
                if name.is_some() || apply > i {
                    self.switches(&ids[at + 1..apply]);
                }
                self.open("m:e");
                let in_name = std::mem::replace(&mut self.in_name, false);
                if let Some(arg) = arg {
                    self.switches(&ids[apply + 1..arg]);
                    let empty = fills_empty(ids[arg]);
                    self.operand(if empty { NodeId::NONE } else { ids[arg] }, fmt);
                    at = arg;
                } else {
                    self.operand(NodeId::NONE, fmt);
                }
                self.in_name = in_name;
                self.close("m:e");
                self.close("m:func");
            }
            written = true;
            if trailing {
                self.switches(&ids[at + 1..last_apply]);
                self.followed = false;
                self.node(ids[last_apply], fmt);
                i = last_apply + 1;
            } else {
                i = last_arg.unwrap_or(last_apply) + 1;
            }
        }
        (self.preceded, self.followed) = (preceded, followed);
        self.style = previous_style;
    }

    /// Whether `id` is a binary operator after `|` or `‖` that opens
    /// (`\lvert -x\rvert`).
    fn follows_open_bar(&self, before: NodeId, id: NodeId) -> bool {
        self.writes_signs_as_text()
            && matches!(*self.arena.node(before), CompactNode::Symbol(SymbolKind::Open, sid)
                if matches!(self.arena.str_val(sid), "|" | "\u{2016}"))
            && matches!(
                *self.arena.node(id),
                CompactNode::Symbol(SymbolKind::BinaryOp, sid)
                    if lone_operator_kind(self.arena.str_val(sid)).is_some()
            )
    }

    /// Whether an operator without space can be normal text in the font of
    /// mathematics, which Office does not space. It spaces none in a script.
    fn writes_signs_as_text(&self) -> bool {
        !self.atom_boxes
            && self.host != OmmlRunProperties::None
            && !self.is_script()
            && !self.in_name
    }

    /// The operator that is all of an ordinary atom (`\mathord{=}`, and a
    /// bond of `\ce`), if Office would space it.
    fn ordinary_sign(&self, id: NodeId) -> Option<&'a str> {
        let CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        } = *self.arena.node(id)
        else {
            return None;
        };
        match *self.arena.node(content) {
            CompactNode::Symbol(kind @ (SymbolKind::BinaryOp | SymbolKind::Relation), sid) => {
                Some(self.arena.str_val(sid)).filter(|text| {
                    is_office_operator(kind, text) && lone_operator_kind(text) == Some(kind)
                })
            },
            _ => None,
        }
    }

    /// `text` in the font of mathematics, but not as mathematics.
    fn math_font_text(&mut self, text: &str, fmt: Fmt) {
        let host = Host {
            color: fmt.color,
            math_font: true,
            ..Host::default()
        };
        self.run(text, None, None, true, host);
    }

    /// Whether the style is that of a script, where TeX and Word set no space
    /// beside a relation, a binary operator or a punctuation mark.
    fn is_script(&self) -> bool {
        matches!(
            self.style,
            MathStyle::Script
                | MathStyle::ScriptCramped
                | MathStyle::ScriptScript
                | MathStyle::ScriptScriptCramped
        )
    }

    /// Whether `id` is a comma that TeX takes for an ordinary atom (`{,}`).
    fn is_ordinary_comma(&self, mut id: NodeId) -> bool {
        let mut grouped = false;
        loop {
            id = match *self.arena.node(id) {
                CompactNode::Symbol(kind, sid) => {
                    return (grouped || kind == SymbolKind::Ordinary)
                        && self.arena.str_val(sid) == ",";
                },
                CompactNode::MathAtom {
                    atom_type: MathAtomType::Ord,
                    content,
                } => {
                    grouped = true;
                    content
                },
                CompactNode::Row(span) => match *self.arena.children(span) {
                    [only] => {
                        grouped = true;
                        only
                    },
                    _ => return false,
                },
                _ => return false,
            };
        }
    }

    /// Whether `id` is a comma or a colon that TeX sets a space after.
    fn is_punctuation(&self, id: NodeId) -> bool {
        let sign = self.sign_in(id);
        sign.is_some()
            && matches!(*self.arena.node(sign), CompactNode::Symbol(kind, sid)
            if match self.arena.str_val(sid) {
                "," => crate::ast::atoms::classify_node_c_in(self.arena, id, self.style)
                    == AtomType::Punct,
                ":" => kind == SymbolKind::Punctuation,
                _ => false,
            })
    }

    /// What kind of operator a node is that takes the atoms after it, as
    /// Office sets them. Scripts and limits on a name are part of it.
    fn operator_head(&self, id: NodeId) -> Option<Head> {
        let arena = self.arena;
        if matches!(*arena.node(id), CompactNode::Nary { .. })
            || movable_integral(arena, id).is_some()
            || self.large_sign(id).is_some()
            || self.large_signs_of(id).is_some()
        {
            return Some(Head::Nary);
        }
        if crate::ast::atoms::classify_node_c_in(arena, id, self.style) != AtomType::Op {
            return None;
        }
        let mut at = id;
        loop {
            at = match *arena.node(at) {
                // A large sign is an `m:nary`, which has its space already, or a
                // run that an `m:func` would enlarge.
                CompactNode::Symbol(SymbolKind::LargeOp, sid)
                    if crate::ast::normalize::large_operator_char(arena.str_val(sid)).is_some() =>
                {
                    return None;
                },
                CompactNode::Operator { .. }
                | CompactNode::StructuredOperator { .. }
                | CompactNode::Symbol(..)
                | CompactNode::MathAtom { .. } => {
                    return (!writes_nothing(arena, at, false)).then_some(Head::Name);
                },
                CompactNode::Color { content, .. } => content,
                CompactNode::Styled(_, span) => match *arena.children(span) {
                    [only] => only,
                    _ => return None,
                },
                CompactNode::Subscript { base, .. }
                | CompactNode::Superscript { base, .. }
                | CompactNode::SubSup { base, .. }
                | CompactNode::Overscript { base, .. }
                | CompactNode::Underscript { base, .. }
                | CompactNode::UnderOver { base, .. } => base,
                // A brace over or under its content, which Office spaces.
                _ => return None,
            };
        }
    }

    /// The n-ary operator, without a body, that Office gets for a large sign
    /// which is a symbol, and for its scripts: readers of other formats than
    /// LaTeX have such signs, and those of a run are small.
    fn large_sign(&self, id: NodeId) -> Option<CompactNode> {
        if !self.large_signs {
            return None;
        }
        let none = NodeId::NONE;
        let (base, sub, sup, limits) = match *self.arena.node(id) {
            CompactNode::Symbol(..) => (id, none, none, LimitStyle::Default),
            CompactNode::Subscript { base, sub } => (base, sub, none, LimitStyle::SubSup),
            CompactNode::Superscript { base, sup } => (base, none, sup, LimitStyle::SubSup),
            CompactNode::SubSup { base, sub, sup } => (base, sub, sup, LimitStyle::SubSup),
            _ => return None,
        };
        let CompactNode::Symbol(SymbolKind::LargeOp, sid) = *self.arena.node(base) else {
            return None;
        };
        // The size of a sign with scripts is not that of the scripts.
        if base != id && self.arena.attrs(base).is_some() {
            return None;
        }
        Some(CompactNode::Nary {
            op: crate::ast::normalize::large_operator_char(self.arena.str_val(sid))?,
            sub,
            sup,
            body: none,
            limits,
        })
    }

    /// The signs and the scripts of a group of large signs, as `\idotsint` and
    /// the `∫∫` that MathML has in a row, with dots between them or not.
    fn large_signs_of(&self, id: NodeId) -> Option<(&'a [NodeId], NodeId, NodeId)> {
        if !self.large_signs {
            return None;
        }
        let (base, sub, sup) = match *self.arena.node(id) {
            CompactNode::Row(_) => (id, NodeId::NONE, NodeId::NONE),
            CompactNode::Subscript { base, sub } => (base, sub, NodeId::NONE),
            CompactNode::Superscript { base, sup } => (base, NodeId::NONE, sup),
            CompactNode::SubSup { base, sub, sup } => (base, sub, sup),
            _ => return None,
        };
        let CompactNode::Row(span) = *self.arena.node(base) else {
            return None;
        };
        let signs = self.arena.children(span);
        let large = |id| {
            matches!(*self.arena.node(id), CompactNode::Symbol(..))
                && self.large_sign(id).is_some()
                && self.arena.attrs(id).is_none()
        };
        let dots = |id| {
            matches!(*self.arena.node(id), CompactNode::Symbol(_, sid)
                if matches!(self.arena.str_val(sid), "\u{22EF}" | "\u{2026}"))
        };
        let (&last, before) = signs.split_last()?;
        (large(last)
            && before.first().is_some_and(|&first| large(first))
            && before.iter().all(|&id| large(id) || dots(id)))
        .then_some((signs, sub, sup))
    }

    /// Write a group of large signs with its scripts on the last one, which
    /// they are beside, and `operand` in the body of that one.
    fn group_of_signs(
        &mut self,
        signs: &[NodeId],
        (sub, sup): (NodeId, NodeId),
        operand: &[NodeId],
        fmt: Fmt,
    ) {
        let Some((&last, before)) = signs.split_last() else {
            return;
        };
        let style = self.style;
        let followed = std::mem::replace(&mut self.followed, true);
        self.seq(before, fmt);
        self.followed = followed;
        let Some(CompactNode::Nary { op, .. }) = self.large_sign(last) else {
            return;
        };
        self.open("m:nary");
        self.open("m:naryPr");
        self.val("m:chr", op.encode_utf8(&mut [0; 4]));
        if sub.is_some() || sup.is_some() {
            self.val("m:limLoc", "subSup");
        }
        self.hide_limits(sub, sup);
        self.control(last, fmt.color);
        self.close("m:naryPr");
        self.nary_scripts(sub, sup, fmt);
        self.with_style(style, |e| e.body(NodeId::NONE, operand, fmt));
        self.close("m:nary");
    }

    /// Where the operand of the operator `ids[at]` ends, as Office needs it:
    /// `at + 1` for a node that takes none. Word sets a thin space after an
    /// `m:func` and an `m:nary`, so that all the atoms TeX sets without one
    /// belong in them: those up to a relation, a binary operator, punctuation
    /// or another operator, outside parentheses. An operator takes the operand
    /// of the one after it (`\log\sin x`).
    fn operand_end(&self, ids: &[NodeId], at: usize) -> usize {
        /// How far the end is looked for, which keeps the work linear.
        const REACH: usize = 512;
        let arena = self.arena;
        let none = at + 1;
        if self.operands == 0 {
            return none;
        }
        let Some(head) = self.operator_head(ids[at]) else {
            return none;
        };
        // The body of an n-ary operator has its size.
        if head == Head::Nary && self.sized && arena.attrs(ids[at]).is_some() {
            return none;
        }
        // Whether the next atom is the first of the operand, and how many
        // parentheses are open.
        let (mut first, mut open) = (true, 0usize);
        if head == Head::Nary {
            let mut body = ids[at];
            while let CompactNode::Nary { body: next, .. } = *arena.node(body) {
                body = next;
                if body.is_none() {
                    break;
                }
            }
            if body.is_some()
                && movable_integral(arena, body).is_none()
                && !writes_nothing(arena, body, false)
            {
                if self.is_boxed_relation(body) || self.is_ratio(body) {
                    return none;
                }
                first = self.operator_head(body).is_some();
                open = usize::from(self.atom(body) == AtomType::Open);
            } else if body.is_some() && crate::ast::normalize::is_empty_ordinary(arena, body) {
                first = false;
            }
        }
        let mut end = none;
        for (j, &id) in ids.iter().enumerate().skip(none).take(REACH) {
            // The name or the sign of an application is none of ours.
            if self.starts_with_apply(id)
                || ids
                    .get(j + 1)
                    .is_some_and(|&next| self.starts_with_apply(next))
            {
                break;
            }
            match *arena.node(id) {
                CompactNode::StyleSwitch(_)
                | CompactNode::SizeScale(_)
                | CompactNode::ColAlign(_)
                | CompactNode::Newline
                | CompactNode::Middle(_) => break,
                CompactNode::Symbol(_, sid) if arena.str_val(sid) == "&" => break,
                // A space is in the operand if an atom of it follows, but a
                // quad or words end it.
                CompactNode::Space(width) if open == 0 && width.num >= width.den as i32 => break,
                CompactNode::Space(_) => continue,
                CompactNode::Row(span) if span.is_empty() => continue,
                CompactNode::Text(_, sid)
                    if open == 0 && arena.str_val(sid).starts_with(char::is_whitespace) =>
                {
                    break;
                },
                _ => {},
            }
            let atom = self.atom(id);
            match atom {
                AtomType::Open => {
                    open += 1;
                    first = false;
                    continue;
                },
                AtomType::Close if open > 1 => {
                    open -= 1;
                    continue;
                },
                AtomType::Close if open == 1 => open = 0,
                _ if open > 0 => continue,
                AtomType::Op | AtomType::Bin if !first => break,
                AtomType::Rel | AtomType::Punct | AtomType::Close => break,
                _ => {},
            }
            first =
                first && atom == AtomType::Op && !crate::ast::atoms::is_nary_with_body(arena, id);
            end = j + 1;
        }
        end
    }

    /// The class of an atom for the end of an operand. What Office spaces on
    /// its own is an inner atom, as `\overbrace{x}`.
    fn atom(&self, id: NodeId) -> AtomType {
        use crate::ast::SymbolKind::{Ordinary, Punctuation};
        match *self.arena.node(id) {
            CompactNode::Symbol(Punctuation, _) => return AtomType::Punct,
            // `!` and `?` close nothing.
            CompactNode::Symbol(Ordinary, _) => return AtomType::Ord,
            _ => {},
        }
        match crate::ast::atoms::classify_node_c_in(self.arena, id, self.style) {
            AtomType::Op if self.operator_head(id).is_none() => AtomType::Inner,
            atom => atom,
        }
    }

    /// Whether `id` is a relation that has its space written beside it,
    /// which it has only in a row.
    fn is_boxed_relation(&self, id: NodeId) -> bool {
        self.emulated_class(id) == Some(AtomType::Rel)
    }

    /// The class of a binary operator or a relation that Office does not
    /// space, whose space TeX sets beside it is written as space characters.
    /// Word for Windows 2019 draws the content of an `m:box` with `m:opEmu`,
    /// which would space it, smaller. Scripts on it change nothing.
    fn emulated_class(&self, id: NodeId) -> Option<AtomType> {
        if self.atom_boxes || !self.operator_boxes {
            return None;
        }
        let arena = self.arena;
        let mut at = id;
        loop {
            at = match *arena.node(at) {
                CompactNode::Color { content, .. } => content,
                CompactNode::Subscript { base, .. }
                | CompactNode::Superscript { base, .. }
                | CompactNode::SubSup { base, .. } => base,
                CompactNode::MathAtom { atom_type, content }
                    if matches!(atom_type, MathAtomType::Bin | MathAtomType::Rel)
                        && !writes_nothing(arena, content, false)
                        && self.needs_spacing(content)
                        && !(atom_type == MathAtomType::Rel && self.is_colon(content))
                        && !(atom_type == MathAtomType::Bin && self.is_mod(content)) =>
                {
                    return Some(if atom_type == MathAtomType::Bin {
                        AtomType::Bin
                    } else {
                        AtomType::Rel
                    });
                },
                CompactNode::Symbol(kind @ (SymbolKind::BinaryOp | SymbolKind::Relation), sid)
                    if at != self.sole_sign
                        && UNSPACED_BY_OFFICE.contains(&arena.str_val(sid))
                        && !(kind == SymbolKind::Relation && self.is_colon(at)) =>
                {
                    return Some(if kind == SymbolKind::BinaryOp {
                        AtomType::Bin
                    } else {
                        AtomType::Rel
                    });
                },
                // A long arrow is normal text.
                _ if self.long_arrow(at).is_some() => return Some(AtomType::Rel),
                _ => return None,
            };
        }
    }

    /// Whether `id` is a relation that is a colon, written as U+2236 RATIO.
    fn is_ratio(&self, id: NodeId) -> bool {
        if self.atom_boxes || !self.operator_boxes {
            return false;
        }
        match *self.arena.node(id) {
            CompactNode::Symbol(SymbolKind::Relation, _) => {
                id != self.sole_sign && self.is_colon(id)
            },
            CompactNode::MathAtom {
                atom_type: MathAtomType::Rel,
                content,
            } => {
                !writes_nothing(self.arena, content, false)
                    && self.needs_spacing(content)
                    && self.is_colon(content)
            },
            _ => false,
        }
    }

    /// Whether the content of a class atom needs the space of its class
    /// written: Office does not space it by its sign, or the sign is one
    /// Office spaces as no operator (`\mathrel{\bigcirc}`, `\mathbin{:}`).
    fn needs_spacing(&self, content: NodeId) -> bool {
        if !self.spaced_by_office(content) {
            return true;
        }
        let sign = self.sign_in(content);
        sign.is_some()
            && matches!(*self.arena.node(sign), CompactNode::Symbol(_, sid)
                if UNSPACED_BY_OFFICE.contains(&self.arena.str_val(sid)))
    }

    /// Whether `id` holds a colon alone, which a relation writes as U+2236
    /// RATIO: Word spaces a colon as punctuation, and U+2236 as a relation.
    fn is_colon(&self, id: NodeId) -> bool {
        let sign = self.sign_in(id);
        sign.is_some()
            && matches!(*self.arena.node(sign), CompactNode::Symbol(_, sid) if self.arena.str_val(sid) == ":")
    }

    /// Whether `id` takes no part in TeX's spacing of the atoms beside it.
    fn is_glue(&self, id: NodeId) -> bool {
        matches!(
            *self.arena.node(id),
            CompactNode::Space(_)
                | CompactNode::StyleSwitch(_)
                | CompactNode::SizeScale(_)
                | CompactNode::ColAlign(_)
        )
    }

    /// Whether Office sets the space of an operator beside `id` on its own.
    fn office_spaced(&self, id: NodeId) -> bool {
        self.emulated_class(id).is_none() && (self.spaced_by_office(id) || self.writes_ratio(id))
    }

    /// Whether `id` is a colon written as U+2236 RATIO, in groups, colors and
    /// scripts.
    fn writes_ratio(&self, mut id: NodeId) -> bool {
        loop {
            if self.is_ratio(id) {
                return true;
            }
            id = match *self.arena.node(id) {
                CompactNode::Color { content, .. } => content,
                CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                    match *self.arena.children(span) {
                        [only] => only,
                        _ => return false,
                    }
                },
                CompactNode::Subscript { base, .. }
                | CompactNode::Superscript { base, .. }
                | CompactNode::SubSup { base, .. } => base,
                _ => return false,
            };
        }
    }

    /// The space in mu TeX sets before and after an operator of `class` that
    /// Office does not space, less what Office sets beside it. A binary
    /// operator that TeX takes for an ordinary atom has none.
    fn emulated_spaces(
        &self,
        class: AtomType,
        before: Option<Before>,
        next: Option<(NodeId, u32)>,
    ) -> (u32, u32) {
        use AtomType::{Bin, Ord};
        let style = self.style;
        let next_atom =
            next.map(|(id, _)| crate::ast::atoms::classify_node_c_in(self.arena, id, style));
        if self.is_demoted(class, before, next) {
            return (0, 0);
        }
        let script = matches!(
            style,
            MathStyle::Script
                | MathStyle::ScriptCramped
                | MathStyle::ScriptScript
                | MathStyle::ScriptScriptCramped
        );
        let mu = |left: AtomType, right: AtomType| -> u32 {
            let entry = crate::ast::atoms::SPACING_TABLE[left as usize][right as usize];
            if entry < 0 && script {
                return 0;
            }
            match entry.unsigned_abs() {
                1 => THIN_MU,
                2 => 4,
                3 => 5,
                _ => 0,
            }
        };
        let left = match before {
            Some(b) if !b.spaced => {
                let atom = if b.atom == Bin { Ord } else { b.atom };
                mu(atom, class).saturating_sub(b.gap)
            },
            _ => 0,
        };
        let right = match (next, next_atom) {
            (Some((id, gap)), Some(atom)) if !self.office_spaced(id) => {
                mu(class, if atom == Bin { Ord } else { atom }).saturating_sub(gap)
            },
            _ => 0,
        };
        (left, right)
    }

    /// The width in mu of the spaces at the start of `ids`, none counted
    /// below zero.
    fn spaces_in_mu<'n>(&self, ids: impl Iterator<Item = &'n NodeId>) -> u32 {
        let mut em = 0.0;
        for &id in ids {
            match *self.arena.node(id) {
                CompactNode::Space(width) => em += width.as_f64(),
                _ => break,
            }
        }
        (em * 18.0).round().max(0.0) as u32
    }

    /// Whether TeX takes a binary operator for an ordinary atom between the
    /// atoms beside it.
    fn is_demoted(
        &self,
        class: AtomType,
        before: Option<Before>,
        next: Option<(NodeId, u32)>,
    ) -> bool {
        use AtomType::{Bin, Close, Op, Open, Punct, Rel};
        let next_atom =
            next.map(|(id, _)| crate::ast::atoms::classify_node_c_in(self.arena, id, self.style));
        class == Bin
            && (matches!(
                before.map(|b| b.atom),
                None | Some(Bin | Op | Rel | Open | Punct)
            ) || matches!(next_atom, None | Some(Rel | Close | Punct)))
    }

    /// The first atom of `ids` from `at` on, with the space Word sets before
    /// it: a thin one before an `m:func` or an `m:nary`.
    fn next_atom(&self, ids: &[NodeId], at: usize) -> Option<(NodeId, u32)> {
        let at = at + ids.get(at..)?.iter().position(|&id| !self.is_glue(id))?;
        let id = ids[at];
        let gap = match self.operator_head(id) {
            Some(Head::Nary) => THIN_MU,
            Some(_) if self.operand_end(ids, at) > at + 1 => THIN_MU,
            _ => 0,
        };
        Some((id, gap))
    }

    /// A space of `mu` mu as the nearest Unicode space: one TeX sets beside
    /// an operator, less what Office sets, which may be none exactly.
    fn math_space(&mut self, mu: u32) {
        if mu == 0 {
            return;
        }
        let (c, _, _) = MATH_SPACES
            .iter()
            .copied()
            .min_by_key(|&(_, n, d)| (i64::from(n) * 18 / i64::from(d) - i64::from(mu)).abs())
            .expect("table is not empty");
        self.run(
            c.encode_utf8(&mut [0; 4]),
            None,
            None,
            false,
            Host::default(),
        );
    }

    /// Whether a name stands alone after an atom, where TeX sets a thin space
    /// and Office none (`2\sin`).
    fn is_lone_operator(&self, id: NodeId) -> bool {
        !self.crowded
            && !matches!(self.style, MathStyle::Script | MathStyle::ScriptScript)
            && self.operator_head(id) == Some(Head::Name)
    }

    /// Whether no space is missing between `id` and an operator after it.
    fn spaces_what_follows(&self, id: NodeId) -> bool {
        match *self.arena.node(id) {
            CompactNode::Space(_)
            | CompactNode::StyleSwitch(_)
            | CompactNode::SizeScale(_)
            | CompactNode::Newline
            | CompactNode::ColAlign(_) => true,
            CompactNode::Row(span) if span.is_empty() => true,
            _ => {
                !matches!(
                    self.atom(id),
                    AtomType::Ord | AtomType::Close | AtomType::Op
                ) || self.operator_head(id) == Some(Head::Nary)
            },
        }
    }

    /// Write an operator with its operand: the body of an n-ary one, which
    /// has the first atoms of it, or the argument of an `m:func`.
    fn applied(&mut self, id: NodeId, operand: &[NodeId], fmt: Fmt) {
        self.operands -= 1;
        if self.operator_head(id) == Some(Head::Nary) {
            let outer = std::mem::replace(&mut self.operand, operand.into());
            self.node(id, fmt);
            self.operand = outer;
        } else {
            if self.has_class(id) {
                self.keeps_class();
            }
            self.open("m:func");
            let outer = std::mem::replace(&mut self.application_head, id);
            self.sole_sign = self.sign_in(id);
            self.name(id, fmt);
            self.application_head = outer;
            self.open("m:e");
            let in_name = std::mem::replace(&mut self.in_name, false);
            self.seq(operand, fmt);
            self.in_name = in_name;
            self.close("m:e");
            self.close("m:func");
        }
        self.operands += 1;
    }

    /// Whether an operator is one only by its class (`\mathop{x}`).
    fn has_class(&self, mut id: NodeId) -> bool {
        loop {
            id = match *self.arena.node(id) {
                CompactNode::MathAtom { .. } => return true,
                CompactNode::Color { content, .. } => content,
                CompactNode::Subscript { base, .. }
                | CompactNode::Superscript { base, .. }
                | CompactNode::SubSup { base, .. }
                | CompactNode::Overscript { base, .. }
                | CompactNode::Underscript { base, .. }
                | CompactNode::UnderOver { base, .. } => base,
                _ => return false,
            };
        }
    }

    /// The sign that is all `id` holds in groups and class atoms, if one is.
    fn sign_in(&self, mut id: NodeId) -> NodeId {
        loop {
            id = match *self.arena.node(id) {
                CompactNode::Symbol(..) => return id,
                CompactNode::MathAtom { content, .. } | CompactNode::Color { content, .. } => {
                    content
                },
                CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                    match *self.arena.children(span) {
                        [only] => only,
                        _ => return NodeId::NONE,
                    }
                },
                _ => return NodeId::NONE,
            };
        }
    }

    /// Write an operator Office does not space, without the `m:box` that
    /// would space it: the row it is in writes its space beside it. A colon
    /// that is a relation is U+2236 RATIO, which Office spaces.
    fn operator_box(&mut self, id: NodeId, relation: bool, content: impl FnOnce(&mut Self)) {
        self.sole_sign = self.sign_in(id);
        self.keeps_class();
        if relation && self.is_colon(id) {
            self.report_once(
                DiagnosticKind::Info,
                "a colon that is a relation was written as U+2236 RATIO, which Word spaces as one (OmmlAtomBoxes)".into(),
            );
            let sign = self.sign_in(id);
            let outer = std::mem::replace(&mut self.ratio_sign, sign);
            content(self);
            self.ratio_sign = outer;
        } else {
            content(self);
        }
    }

    /// Whether Office spaces `id` as a relation or a binary operator by the
    /// sign in it. Scripts and limits on the sign change nothing.
    fn spaced_by_office(&self, mut id: NodeId) -> bool {
        let arena = self.arena;
        loop {
            id = match *arena.node(id) {
                CompactNode::Symbol(kind, sid) => {
                    return is_office_operator(kind, arena.str_val(sid));
                },
                // Written in a box of its own, if it needs one.
                CompactNode::MathAtom {
                    atom_type: MathAtomType::Bin | MathAtomType::Rel,
                    ..
                } => return true,
                CompactNode::Color { content, .. } => content,
                CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                    match *arena.children(span) {
                        [only] => only,
                        _ => return false,
                    }
                },
                CompactNode::Subscript { base, .. }
                | CompactNode::Superscript { base, .. }
                | CompactNode::SubSup { base, .. }
                | CompactNode::UnderOver { base, .. } => base,
                // A mark is written as a bar or a group character.
                CompactNode::Overscript {
                    base, over: mark, ..
                }
                | CompactNode::Underscript {
                    base, under: mark, ..
                } if !matches!(*arena.node(mark), CompactNode::Symbol(..)) => base,
                _ => return false,
            };
        }
    }

    /// Whether a group is one function application, `[name, U+2061,
    /// argument]`, which `m:func` writes as a group of its own and the reader
    /// reads back as that group: its argument is in `m:e`, where nothing after
    /// the group can become its body.
    fn is_application(&self, span: NodeSpan) -> bool {
        matches!(self.arena.children(span), &[name, apply, _]
            if self.is_apply(apply)
                && !matches!(*self.arena.node(name), CompactNode::StyleSwitch(_)))
    }

    /// Apply the style switches passed over between a name and U+2061.
    fn switches(&mut self, ids: &[NodeId]) {
        for &id in ids {
            if let CompactNode::StyleSwitch(value) = *self.arena.node(id) {
                self.style = MathStyle::branch_from_switch(value);
                self.loss("OMML output does not preserve math style or size switches");
            }
        }
    }

    fn name(&mut self, id: NodeId, fmt: Fmt) {
        self.open("m:fName");
        let in_name = std::mem::replace(&mut self.in_name, true);
        self.operand(id, fmt);
        self.in_name = in_name;
        self.close("m:fName");
    }

    /// Write the name or the argument of U+2061. One that writes nothing
    /// (`\\`, `\text{}`, `\!`) is written as an empty box, the form of `{}`:
    /// an empty `m:fName` holds no node, so that the node before the function
    /// would be taken for its name, and an empty `m:e` makes the function a
    /// name alone.
    fn operand(&mut self, id: NodeId, fmt: Fmt) {
        let start = self.buf.logical_len();
        if id.is_some() {
            self.node(id, fmt);
        }
        if self.buf.logical_len() == start {
            self.open("m:box");
            self.open("m:e");
            self.close("m:e");
            self.close("m:box");
        }
    }

    /// Write letters of a name of a function, in one run with those before
    /// them as the reader joins them. A run of letters ends in its text and
    /// `</m:t></m:r>`, where more letters can be added without writing the
    /// run again.
    fn name_letters(
        &mut self,
        text: &str,
        plain: bool,
        (mut sty, scr): (Option<&'static str>, Option<&'static str>),
        host: Host,
    ) {
        const END: &str = "</m:t></m:r>";
        debug_assert!(!text.is_empty() && text.chars().all(char::is_alphabetic));
        let start = self.buf.logical_len();
        let size = self.run_size;
        if let Some(mut last) = self.name_run.take()
            && last.end == start
            && last.size == size
            && (plain && last.plain || (last.sty, last.scr) == (sty, scr))
        {
            if plain && last.plain {
                sty = Some("p");
            }
            last.text.push_str(text);
            if (last.sty, last.scr, last.host) == (sty, scr, host) {
                // The run starts as it did: the letters go at the end of its
                // text, which is all that changes. Letters need no escape.
                // A pass that only reports has no text.
                debug_assert!(
                    self.buf
                        .get(..last.end)
                        .is_none_or(|text| text.ends_with(END))
                );
                self.buf.truncate(last.end.saturating_sub(END.len()));
                self.buf.push_str(text);
                self.buf.push_str(END);
            } else {
                self.buf.truncate(last.start);
                self.run(&last.text, sty, scr, false, host);
            }
            last.end = self.buf.logical_len();
            last.plain = plain;
            last.sty = sty;
            last.scr = scr;
            last.host = host;
            self.name_run = Some(last);
            return;
        }
        self.run(text, sty, scr, false, host);
        self.name_run = Some(NameRun {
            start,
            end: self.buf.logical_len(),
            text: text.to_owned(),
            plain,
            sty,
            scr,
            size,
            host,
        });
    }

    /// Whether a box is written for an atom's class. One left out is
    /// reported, as a note: it was asked for, and the content is all there.
    fn keeps_class(&mut self) -> bool {
        if !self.atom_boxes {
            self.report_once(
                DiagnosticKind::Info,
                "atom classes were written without m:box or as operators, for Word's own spacing (OmmlAtomBoxes)"
                    .into(),
            );
        }
        self.atom_boxes
    }

    /// Whether a group is an ordinary atom only as a group: what it holds, or
    /// has at an end, would have another class beside it, or another body.
    fn is_class_group(&self, id: NodeId, span: NodeSpan) -> bool {
        let children = self.arena.children(span);
        id != self.box_group
            && !self.is_application(span)
            && (matches!(children, &[only]
                if !crate::ast::normalize::is_ordinary(self.arena, only, 0))
                || crate::ast::normalize::group_edges_keep_class(self.arena, children)
                || id != self.application_head && ends_with_operator_without_body(self.arena, span))
    }

    /// Whether the content of a binary atom is the name of `\bmod`.
    fn is_mod(&self, id: NodeId) -> bool {
        matches!(*self.arena.node(id), CompactNode::Operator { name, limits: LimitStyle::SubSup }
            if self.arena.str_val(name) == "mod")
    }

    /// Whether U+2061 is the first in `id`, which applies what is before it.
    fn starts_with_apply(&self, mut id: NodeId) -> bool {
        loop {
            id = match *self.arena.node(id) {
                CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                    match self.arena.children(span).first() {
                        Some(&first) => first,
                        None => return false,
                    }
                },
                CompactNode::Color { content, .. } => content,
                _ => return self.is_apply(id),
            };
        }
    }

    fn is_apply(&self, id: NodeId) -> bool {
        matches!(*self.arena.node(id), CompactNode::Symbol(_, sid)
            if self.arena.str_val(sid) == FUNCTION_APPLICATION)
    }

    /// Write `<tag>` + node + `</tag>`; `NONE` gives an empty argument.
    #[cold]
    #[inline(never)]
    fn sized_arg(&mut self, tag: &str, id: NodeId, fmt: Fmt) {
        let outer = self.host_style;
        self.host_style = argument_style(outer, tag);
        self.node(id, fmt);
        self.host_style = outer;
        self.close(tag);
    }

    fn arg(&mut self, tag: &str, id: NodeId, fmt: Fmt) {
        // As in the reader, what a name has beside it is no part of it.
        let in_name = self.in_name;
        self.in_name &= tag == "m:e";
        self.open(tag);
        if id.is_some() && self.sized {
            self.sized_arg(tag, id, fmt);
        } else {
            if id.is_some() {
                self.node(id, fmt);
            }
            self.close(tag);
        }
        self.in_name = in_name;
    }

    /// The body of an n-ary operator. One that writes nothing (none, `\\`,
    /// `\mbox{}`) is an empty box where something follows the operator: the
    /// reader takes the node after an operator with an empty `m:e` for its
    /// body, as it does in a list. At the end of its list it stays empty.
    ///
    /// `operand` is what Office needs in the body beside it.
    fn body(&mut self, body: NodeId, operand: &[NodeId], fmt: Fmt) {
        if !operand.is_empty() {
            let mut ids = smallvec::SmallVec::<[NodeId; 16]>::new();
            if body.is_some() {
                ids.push(body);
            }
            ids.extend_from_slice(operand);
            let in_name = std::mem::replace(&mut self.in_name, false);
            self.open("m:e");
            self.seq(&ids, fmt);
            self.close("m:e");
            self.in_name = in_name;
            return;
        }
        let start = self.buf.logical_len();
        let followed = self.followed;
        self.through = true;
        self.arg("m:e", body, fmt);
        if followed && !self.atom_boxes && body.is_some() && writes_nothing(self.arena, body, false)
        {
            // The reader gives the operator what follows.
            self.keeps_class();
        }
        if followed && self.atom_boxes && self.buf.logical_len() - start == "<m:e></m:e>".len() {
            self.buf.truncate(start);
            self.open("m:e");
            self.open("m:box");
            self.open("m:e");
            self.close("m:e");
            self.close("m:box");
            self.close("m:e");
        }
    }

    /// The content of a box (`m:e`), a group of which is the box's own.
    fn box_arg(&mut self, content: NodeId, fmt: Fmt) {
        let content = crate::ast::atoms::ungroup_brace_label(self.arena, content);
        let outer = std::mem::replace(&mut self.box_group, content);
        self.arg("m:e", content, fmt);
        self.box_group = outer;
    }

    fn children(&mut self, span: NodeSpan, fmt: Fmt) {
        let arena = self.arena;
        self.seq(arena.children(span), fmt);
    }

    /// Write an array cell (a `Row` of the cell's nodes).
    fn cell(&mut self, id: NodeId, fmt: Fmt) {
        self.open("m:e");
        self.cell_content(id, fmt);
        self.close("m:e");
    }

    fn cell_content(&mut self, id: NodeId, fmt: Fmt) {
        let outer = self.host_style;
        if self.sized {
            self.host_style = cell_style(outer);
        }
        self.cell_nodes(id, fmt);
        self.host_style = outer;
    }

    fn cell_nodes(&mut self, id: NodeId, fmt: Fmt) {
        let in_name = std::mem::replace(&mut self.in_name, false);
        match *self.arena.node(id) {
            CompactNode::Row(span) => self.children(span, fmt),
            CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
                self.node(content, fmt)
            },
            _ => self.node(id, fmt),
        }
        self.in_name = in_name;
    }

    /// A script node: limits of a named operator that stacks them
    /// (`m:limLow`, `m:limUpp`), else `m:sSub`, `m:sSup` or `m:sSubSup`.
    /// A present limit of a large operator is written even when it is empty
    /// (`\max\nolimits_{}`: an empty `m:sub`), as TeX sets it, and read back
    /// so. Beside another base an empty script is no script (the reader and
    /// every writer drop `x_{}`), so one that writes nothing here
    /// (`x_{\text{}}`, `x_{\\}`) is dropped with a diagnostic: written, it
    /// would be read back as no script.
    fn scripts(&mut self, base: NodeId, mut sub: NodeId, mut sup: NodeId, fmt: Fmt) {
        let style = self.style;
        if self.named_operator_stacks(base) {
            match (sub.is_some(), sup.is_some()) {
                (true, false) => {
                    self.open("m:limLow");
                    self.with_style(style, |e| e.arg("m:e", base, fmt));
                    self.with_style(style.sub(), |e| e.arg("m:lim", sub, fmt));
                    self.close("m:limLow");
                },
                (false, true) => {
                    self.open("m:limUpp");
                    self.with_style(style, |e| e.arg("m:e", base, fmt));
                    self.with_style(style.sup(), |e| e.arg("m:lim", sup, fmt));
                    self.close("m:limUpp");
                },
                _ => {
                    self.open("m:limUpp");
                    self.open("m:e");
                    self.open("m:limLow");
                    self.with_style(style, |e| e.arg("m:e", base, fmt));
                    self.with_style(style.sub(), |e| e.arg("m:lim", sub, fmt));
                    self.close("m:limLow");
                    self.close("m:e");
                    self.with_style(style.sup(), |e| e.arg("m:lim", sup, fmt));
                    self.close("m:limUpp");
                },
            }
            return;
        }
        if !crate::ast::normalize::is_limit_base(self.arena, base) {
            for script in [&mut sub, &mut sup] {
                if script.is_some() && writes_nothing(self.arena, *script, self.atom_boxes) {
                    *script = NodeId::NONE;
                    self.loss("an empty script beside an ordinary base was dropped");
                }
            }
        }
        match (sub.is_some(), sup.is_some()) {
            (false, false) => self.node(base, fmt),
            (true, false) => {
                self.open("m:sSub");
                self.with_style(style, |e| e.arg("m:e", base, fmt));
                self.with_style(style.sub(), |e| e.arg("m:sub", sub, fmt));
                self.close("m:sSub");
            },
            (false, true) => {
                self.open("m:sSup");
                self.with_style(style, |e| e.arg("m:e", base, fmt));
                self.with_style(style.sup(), |e| e.arg("m:sup", sup, fmt));
                self.close("m:sSup");
            },
            (true, true) => {
                self.open("m:sSubSup");
                self.with_style(style, |e| e.arg("m:e", base, fmt));
                self.with_style(style.sub(), |e| e.arg("m:sub", sub, fmt));
                self.with_style(style.sup(), |e| e.arg("m:sup", sup, fmt));
                self.close("m:sSubSup");
            },
        }
    }

    /// Resolve the effective placement of a named operator in the current
    /// OMML math style. `Default` limits stack in display style and sit at the
    /// side in text or script styles. Explicit `\limits` always stack, while
    /// `\nolimits` always stays a side script.
    fn named_operator_stacks(&self, id: NodeId) -> bool {
        let limits = match *self.arena.node(id) {
            CompactNode::Operator { limits, .. } => limits,
            CompactNode::StructuredOperator { form, .. } => form.limit_style(),
            _ => return false,
        };
        match limits {
            LimitStyle::AboveBelow => true,
            LimitStyle::Default => self.style.is_display(),
            LimitStyle::SubSup => false,
        }
    }

    /// Whether a cell has a top-level `&` symbol.
    fn has_ampersand(&self, id: NodeId) -> bool {
        let arena = self.arena;
        let is_amp = |id: NodeId| matches!(*arena.node(id), CompactNode::Symbol(_, sid) if arena.str_val(sid) == "&");
        match *arena.node(id) {
            CompactNode::Row(span) => arena.children(span).iter().any(|&c| is_amp(c)),
            _ => is_amp(id),
        }
    }

    /// Write a node of an equation with sizes: its runs have its size.
    #[cold]
    #[inline(never)]
    fn sized_node(&mut self, id: NodeId, fmt: Fmt) {
        let outer = self.run_size;
        if let Some(size) = self.size_of(id) {
            self.run_size = Some(size);
        }
        self.entered = true;
        self.node(id, fmt);
        self.run_size = outer;
    }

    fn node(&mut self, id: NodeId, fmt: Fmt) {
        if self.buf.stopped() {
            return;
        }
        if self.sized && !std::mem::take(&mut self.entered) {
            return self.sized_node(id, fmt);
        }
        // MathML reads a scriptless sum as a symbol. As an application
        // head it has the same empty body as the LaTeX reader's sum.
        let mut node = *self.arena.node(id);
        if let Some(sign) = self.large_sign(id) {
            node = sign;
        } else if id == self.application_head
            && let CompactNode::Symbol(SymbolKind::LargeOp, sid) = node
            && let Some(op) = crate::ast::normalize::large_operator_char(self.arena.str_val(sid))
        {
            node = CompactNode::Nary {
                op,
                sub: NodeId::NONE,
                sup: NodeId::NONE,
                body: NodeId::NONE,
                limits: LimitStyle::Default,
            };
        }
        if fmt.color.is_some()
            && (self.host == OmmlRunProperties::None || self.crowded)
            && matches!(
                node,
                CompactNode::Fenced { .. }
                    | CompactNode::Nary { .. }
                    | CompactNode::Fraction { .. }
                    | CompactNode::Sqrt(_)
                    | CompactNode::Root { .. }
                    | CompactNode::Accent { .. }
                    | CompactNode::Overscript { .. }
                    | CompactNode::Underscript { .. }
                    | CompactNode::UnderOver { .. }
                    | CompactNode::Boxed { .. }
                    | CompactNode::Cancel { .. }
            )
        {
            self.loss(
                "OMML output colors text runs only; the color of delimiters, large operators, \
                 rules, radicals and accents was dropped",
            );
        }
        if let Some((op, sub, sup)) = movable_integral(self.arena, id) {
            return self.movable_integral_nary(op, sub, sup, fmt);
        }
        if let Some((signs, sub, sup)) = self.large_signs_of(id) {
            let operand = std::mem::take(&mut self.operand);
            return self.group_of_signs(signs, (sub, sup), &operand, fmt);
        }
        if let CompactNode::Operator { name, .. } = node
            && !crate::unicode::symbols::is_operator_command(self.arena.str_val(name))
        {
            // The reader knows TeX's own names in an upright run; any other
            // name reads back as upright letters, without the operator's
            // spacing.
            self.loss(
                "OMML has no operator-name object; a name TeX does not define (\\operatorname) was written as upright text and is read back without the operator's spacing",
            );
        }
        match node {
            CompactNode::Number(sid) => {
                let text = self.arena.str_val(sid);
                if !self.atom_boxes
                    && self.host != OmmlRunProperties::None
                    && !self.is_script()
                    && matches!(fmt.style, None | Some(TextStyle::Normal))
                    && is_point_number(text)
                {
                    // Word takes a point that starts a formula, or that is
                    // after a letter, for a punctuation mark, except in
                    // normal text.
                    let host = Host {
                        color: fmt.color,
                        math_font: true,
                        ..Host::default()
                    };
                    self.run(text, None, None, true, host);
                } else {
                    self.leaf(sid, Leaf::Number, fmt);
                }
            },
            CompactNode::Identifier(sid) => self.leaf(sid, Leaf::Identifier, fmt),
            // An empty name of an `m:func` holds U+200B, as an empty argument
            // does: Word draws a placeholder for an empty run.
            CompactNode::Operator { name, .. }
                if !self.atom_boxes && self.in_name && self.arena.str_val(name).is_empty() =>
            {
                let host = Host {
                    color: fmt.color,
                    ..Host::default()
                };
                self.run(EMPTY_ARGUMENT, Some("p"), None, false, host);
            },
            CompactNode::Operator { name, .. } => self.leaf(name, Leaf::Operator, fmt),
            // It is in the m:func that has its argument.
            CompactNode::StructuredOperator { content, .. }
                if !self.atom_boxes && self.application_head.is_some() && self.in_name =>
            {
                self.node(content, fmt);
            },
            CompactNode::StructuredOperator { content, .. } => {
                // OMML's standard function container accepts rich math in
                // fName. An empty e makes the container a name-only function,
                // which keeps decorated names grouped without a private
                // attribute.
                self.open("m:func");
                self.name(content, fmt);
                self.open("m:e");
                self.close("m:e");
                self.close("m:func");
            },
            CompactNode::Symbol(..) if id == self.ratio_sign => {
                self.leaf_text("\u{2236}", Leaf::Symbol, fmt);
            },
            CompactNode::Symbol(SymbolKind::Ordinary, sid)
                if ordinary_operator_glyph(self.arena.str_val(sid)) =>
            {
                // A plain run would read back with the glyph's operator class
                // (`\dag` as `\dagger`); a box keeps it ordinary.
                if self.keeps_class() {
                    self.open("m:box");
                    self.open("m:e");
                    self.leaf(sid, Leaf::Symbol, fmt);
                    self.close("m:e");
                    self.close("m:box");
                } else {
                    self.leaf(sid, Leaf::Symbol, fmt);
                }
            },
            CompactNode::Symbol(SymbolKind::BinaryOp | SymbolKind::Relation, sid)
                if !self.atom_boxes
                    && self.operator_boxes
                    && id != self.sole_sign
                    && UNSPACED_BY_OFFICE.contains(&self.arena.str_val(sid)) =>
            {
                let relation = matches!(
                    *self.arena.node(id),
                    CompactNode::Symbol(SymbolKind::Relation, _)
                );
                self.operator_box(id, relation, |e| {
                    if e.ratio_sign == id {
                        e.leaf_text("\u{2236}", Leaf::Symbol, fmt);
                    } else {
                        e.leaf(sid, Leaf::Symbol, fmt);
                    }
                });
            },
            CompactNode::Symbol(_, sid) if id == self.tight_sign => {
                self.math_font_text(self.arena.str_val(sid), fmt);
            },
            CompactNode::Symbol(kind, sid)
                if id == self.text_sign && {
                    let text = self.arena.str_val(sid);
                    is_office_operator(kind, text) || UNSPACED_BY_OFFICE.contains(&text)
                } =>
            {
                let host = Host {
                    color: fmt.color,
                    ..Host::default()
                };
                self.run(self.arena.str_val(sid), None, None, true, host);
            },
            CompactNode::Symbol(_, sid) => self.leaf(sid, Leaf::Symbol, fmt),
            CompactNode::Text(style, sid) => self.text_node(style, sid, fmt),
            // OMML has no error element: the command is plain text, followed
            // by its possible arguments.
            CompactNode::UndefinedCommand { name, arguments } => {
                self.text_node(TextStyle::Normal, name, fmt);
                for &group in self.arena.children(arguments) {
                    self.node(group, fmt);
                }
            },
            CompactNode::Space(width) => {
                let basis = self.arena.space_basis(id);
                let width = crate::ast::style::local_space_width(width, basis, self.style);
                self.space(width);
            },
            // A group around one atom of another class (`{{}^{2}+}`) is an
            // ordinary atom, which a box keeps. One application is a group
            // as `m:func` already.
            CompactNode::Row(span) if self.is_class_group(id, span) && self.keeps_class() => {
                self.open("m:box");
                self.open("m:e");
                self.children(span, fmt);
                self.close("m:e");
                self.close("m:box");
            },
            // A name of several nodes is a row in m:fName, where the reader
            // gives an operator ending it no body: its m:e stays empty.
            CompactNode::Row(span) if id == self.application_head && span.len() > 1 => {
                let followed = std::mem::replace(&mut self.followed, false);
                self.children(span, fmt);
                self.followed = followed;
            },
            CompactNode::Row(span) => self.children(span, fmt),
            CompactNode::AlignedCell { content, .. } | CompactNode::SpannedCell { content, .. } => {
                self.node(content, fmt)
            },
            CompactNode::Fenced {
                open,
                close,
                content,
            } => self.fenced(open, close, content, fmt),
            CompactNode::Subscript { base, sub } => self.scripts(base, sub, NodeId::NONE, fmt),
            CompactNode::Superscript { base, sup } => self.scripts(base, NodeId::NONE, sup, fmt),
            CompactNode::SubSup { base, sub, sup } => self.scripts(base, sub, sup, fmt),
            CompactNode::PreScripts {
                base,
                pre_sub,
                pre_sup,
            } => {
                let style = self.style;
                self.open("m:sPre");
                self.with_style(style.sub(), |e| e.arg("m:sub", pre_sub, fmt));
                self.with_style(style.sup(), |e| e.arg("m:sup", pre_sup, fmt));
                self.through = true;
                self.with_style(style, |e| e.arg("m:e", base, fmt));
                self.close("m:sPre");
            },
            CompactNode::Overscript {
                base,
                over,
                movable_limits,
            } => self.over_under(base, over, movable_limits, true, fmt),
            CompactNode::Underscript {
                base,
                under,
                movable_limits,
            } => self.over_under(base, under, movable_limits, false, fmt),
            CompactNode::UnderOver {
                base,
                under,
                over,
                movable_limits,
            } => {
                let style = self.style;
                self.open("m:limUpp");
                self.open("m:e");
                self.open("m:limLow");
                if !movable_limits && let Some(arrow) = self.stretched_arrow(base, &[under, over]) {
                    self.open("m:e");
                    self.math_font_text(&arrow, self.arrow_fmt(base, fmt));
                    self.close("m:e");
                } else {
                    self.with_style(style, |e| e.arg("m:e", base, fmt));
                }
                self.with_style(style.sub(), |e| e.arg("m:lim", under, fmt));
                self.close("m:limLow");
                self.close("m:e");
                self.with_style(style.sup(), |e| e.arg("m:lim", over, fmt));
                self.close("m:limUpp");
            },
            CompactNode::Fraction {
                kind,
                num,
                den,
                thickness,
            } => {
                // The Word dialects write a `\tfrac` as any other fraction.
                let forced = match kind {
                    FractionKind::Inline if !self.atom_boxes => None,
                    _ => kind.forced_style(),
                };
                let style = forced.unwrap_or(self.style);
                let (kind, loss) = crate::ast::length::without_thickness(kind, thickness);
                if let Some(loss) = loss {
                    self.loss(format!("OMML {loss}"));
                }
                self.open("m:f");
                let ty = match kind {
                    FractionKind::Normal | FractionKind::Delimited => None,
                    FractionKind::Display | FractionKind::Continued => {
                        self.loss("OMML has no display-style fraction; written as a bar fraction");
                        None
                    },
                    FractionKind::NoBar => Some("noBar"),
                    FractionKind::Skewed => Some("skw"),
                    // Office draws `lin` as `1/2` on the line, where TeX sets
                    // a small stacked fraction.
                    FractionKind::Inline if !self.atom_boxes => {
                        self.loss("Office has no text-style fraction (\\tfrac); written as a bar fraction in the style around it");
                        None
                    },
                    FractionKind::Inline | FractionKind::Linear => Some("lin"),
                };
                if let Some(ty) = ty {
                    self.open("m:fPr");
                    self.val("m:type", ty);
                    self.sign_color(fmt.color);
                    self.close("m:fPr");
                } else {
                    self.sign_color_in("m:fPr", fmt.color);
                }
                let host = self.host_style;
                if !matches!(kind, FractionKind::Display | FractionKind::Continued)
                    && let Some(style) = forced
                {
                    self.host_style = style;
                }
                self.with_style(style.fracnum(), |e| e.arg("m:num", num, fmt));
                self.with_style(style.fracden(), |e| e.arg("m:den", den, fmt));
                self.host_style = host;
                self.close("m:f");
            },
            CompactNode::Sqrt(radicand) => {
                self.open("m:rad");
                self.open("m:radPr");
                self.on("m:degHide");
                self.sign_color(fmt.color);
                self.close("m:radPr");
                self.buf.push_str("<m:deg/>");
                self.with_style(self.style.cramped(), |e| e.arg("m:e", radicand, fmt));
                self.close("m:rad");
            },
            CompactNode::Root { index, radicand } => {
                self.open("m:rad");
                if self.atom_boxes {
                    self.sign_color_in("m:radPr", fmt.color);
                } else {
                    self.open("m:radPr");
                    self.switch("m:degHide", false);
                    self.sign_color(fmt.color);
                    self.close("m:radPr");
                }
                self.with_style(MathStyle::ScriptScript, |e| e.arg("m:deg", index, fmt));
                self.with_style(self.style.cramped(), |e| e.arg("m:e", radicand, fmt));
                self.close("m:rad");
            },
            CompactNode::Nary {
                op,
                sub,
                sup,
                body,
                limits,
            } => {
                let style = self.style;
                let operand = std::mem::take(&mut self.operand);
                // CT_NaryPr: chr, limLoc, grow, subHide, supHide, ctrlPr.
                self.open("m:nary");
                self.open("m:naryPr");
                let mut tmp = [0u8; 4];
                self.val("m:chr", op.encode_utf8(&mut tmp));
                match limits {
                    LimitStyle::AboveBelow => self.val("m:limLoc", "undOvr"),
                    LimitStyle::SubSup => self.val("m:limLoc", "subSup"),
                    LimitStyle::Default => {},
                }
                self.hide_limits(sub, sup);
                self.control(id, fmt.color);
                self.close("m:naryPr");
                self.nary_scripts(sub, sup, fmt);
                // Word sets no space between the sign and a box, so a relation
                // that needs one goes after the operator.
                let ratio = body.is_some() && self.is_ratio(body);
                let after =
                    !self.atom_boxes && body.is_some() && (ratio || self.is_boxed_relation(body));
                let (body, after) = if after {
                    (NodeId::NONE, body)
                } else {
                    (body, NodeId::NONE)
                };
                self.with_style(style, |e| e.body(body, &operand, fmt));
                self.close("m:nary");
                if ratio {
                    // Word spaces it.
                    self.with_style(style, |e| e.node(after, fmt));
                } else if after.is_some() {
                    // TeX's space after the operator, less Word's after an
                    // `m:nary`; the row writes the space after it.
                    self.with_style(style, |e| {
                        let mu = if matches!(
                            e.style,
                            MathStyle::Script
                                | MathStyle::ScriptCramped
                                | MathStyle::ScriptScript
                                | MathStyle::ScriptScriptCramped
                        ) || e.long_arrow(after).is_some()
                        {
                            // (The row adds none beside a long arrow, either.)
                            0
                        } else {
                            5 - THIN_MU
                        };
                        e.math_space(mu);
                        e.node(after, fmt);
                    });
                    self.trailing = Some(AtomType::Rel);
                }
            },
            CompactNode::Accent {
                base,
                accent,
                position,
                wide,
            } => {
                let mut tmp = [0u8; 4];
                let chr = accent.encode_utf8(&mut tmp);
                // A group character preserves both the side and the stretch
                // of a bracket. An m:acc would read back as a line segment.
                // Word for Windows 2019 draws the base of a group character
                // smaller, so the Word dialects write a bracket over it as an
                // accent.
                if !self.atom_boxes && wide && accent == '⎴' && position == AccentPosition::Above
                {
                    self.loss("Word draws the base of a group character smaller; a bracket over it was written as an accent, which reads back as a line segment");
                }
                // Word draws a brace, a bracket or a parenthesis that belongs
                // below in an m:acc below the base, at full size. Word for
                // Windows 2019 draws it above a smaller base in an m:groupChr.
                if !self.atom_boxes
                    && position == AccentPosition::Below
                    && is_accent_below(accent)
                    && self.is_flat(base, id)
                {
                    if wide {
                        self.loss(if accent == '⎵' {
                            "Word 2019 draws a group character below its base over it; a bracket was written as an accent, which reads back as a line segment"
                        } else {
                            "OMML accents stretch on their own; the wide-accent flag is not kept"
                        });
                    }
                    return self.accent(id, chr, base, fmt);
                }
                let bracket_pos = match (wide, accent, position) {
                    (true, '⎴', AccentPosition::Above) if self.atom_boxes => Some("top"),
                    (true, '⎵', AccentPosition::Below) => Some("bot"),
                    _ => None,
                };
                if let Some(pos) = bracket_pos {
                    if self.has_size(id) {
                        self.loss("OMML group characters have no font size; that of a bracket was dropped");
                    }
                    return self.group_chr(chr, pos, base, fmt);
                }
                if wide {
                    self.loss(
                        "OMML accents stretch on their own; the wide-accent flag is not kept",
                    );
                }
                if !self.atom_boxes && position == AccentPosition::Below && accent == '\u{23B5}' {
                    self.loss("Word has no line segment below a base; it was written as a bracket, which is as wide as the base");
                    if self.has_size(id) {
                        self.loss("OMML group characters have no font size; that of a below accent was dropped");
                    }
                    self.group_chr(chr, "bot", base, fmt);
                } else if position == AccentPosition::Below && accent == '\u{23B5}' {
                    // A group character ⎵ below is a bracket.
                    self.loss(
                        "OMML accents sit above the base; a below accent was written as a limit",
                    );
                    self.char_limit(chr, base, false, fmt);
                } else if position == AccentPosition::Below {
                    self.loss("OMML accents sit above the base; a below accent was written as a group character");
                    if self.has_size(id) {
                        self.loss("OMML group characters have no font size; that of a below accent was dropped");
                    }
                    self.group_chr(chr, "bot", base, fmt);
                } else {
                    let mark = if self.atom_boxes {
                        accent
                    } else {
                        office_accent(accent)
                    };
                    if !self.atom_boxes && (is_group_character(mark) || is_accent_below(mark)) {
                        if self.has_size(id) {
                            self.loss("OMML group characters have no font size; that of an accent was dropped");
                        }
                        return self.group_chr(chr, "top", base, fmt);
                    }
                    let mut tmp = [0u8; 4];
                    let chr = mark.encode_utf8(&mut tmp);
                    if mark != accent {
                        self.report_once(
                            DiagnosticKind::Info,
                            "an arrow over its base was written as Word's own accent, which reads back as one (OmmlAtomBoxes)".into(),
                        );
                    }
                    self.accent(id, chr, base, fmt);
                }
            },
            CompactNode::Array {
                col_aligns,
                cells,
                num_cols,
                arraystretch_pct,
                add_jot,
                col_seps,
                row_seps,
                array_style,
            } => {
                if array_style {
                    self.loss("OMML output omits TeX outer padding.");
                }
                // A `cases` of one column has a second one, without cells.
                let columns = usize::from(num_cols.max(1));
                let shown = if !self.atom_boxes && self.arena.cases_environment(id).is_some() {
                    self.arena
                        .table_metadata(id)
                        .and_then(|table| table.row_lengths.iter().copied().max())
                        .map_or(columns, |widest| usize::from(widest).clamp(1, columns))
                } else {
                    columns
                };
                self.array(
                    col_aligns,
                    cells,
                    (columns, shown),
                    add_jot,
                    arraystretch_pct != 100 || col_seps != 0 || row_seps != 0,
                    fmt,
                );
            },
            CompactNode::Phantom(content, kind) => {
                let (show, zero_wid, zero_asc, zero_desc) = phantom_pr_flags(kind);
                // m:show defaults to on; write it only to hide the content.
                self.open("m:phant");
                self.open("m:phantPr");
                if !show || !self.atom_boxes {
                    self.val("m:show", if show { "1" } else { "0" });
                }
                for (tag, on) in [
                    ("m:zeroWid", zero_wid),
                    ("m:zeroAsc", zero_asc),
                    ("m:zeroDesc", zero_desc),
                ] {
                    self.switch(tag, on);
                }
                if !self.atom_boxes {
                    self.val("m:transp", "0");
                }
                self.close("m:phantPr");
                self.arg("m:e", content, fmt);
                self.close("m:phant");
            },
            CompactNode::Boxed {
                content,
                bg_color,
                border_color,
                shape,
            } => {
                if crate::css_colors::paint::omit_transparent_box(
                    self.arena.str_val(bg_color),
                    self.arena.str_val(border_color),
                    shape,
                ) {
                    self.loss("OMML cannot paint this box without adding a visible frame; only the content was written");
                    return self.node(content, fmt);
                }
                let background = !self.arena.str_val(bg_color).is_empty();
                let border = !self.arena.str_val(border_color).is_empty();
                let shade = self.shade_of(bg_color);
                if shade.is_some() {
                    self.loss("OMML boxes have no background color; the text in it was shaded, which reads back without the color");
                    if !shape.is_framed(background, border) {
                        let outer = std::mem::replace(&mut self.shade, shade);
                        self.node(content, fmt);
                        self.shade = outer;
                        return;
                    }
                }
                let paint = crate::css_colors::paint::concrete(self.arena.str_val(border_color))
                    .filter(|c| {
                        c.alpha == 255 && self.host != OmmlRunProperties::None && !self.crowded
                    })
                    .map(|c| c.rgb());
                if background && shade.is_none() || border && paint.is_none() {
                    self.loss(if paint.is_some() {
                        "OMML boxes have no background color; it was dropped"
                    } else {
                        "OMML boxes have no background or border color; colors dropped"
                    });
                }
                if !shape.is_framed(background, border) {
                    self.loss("OMML has no padded box without a frame; it was written framed");
                }
                // A visible box around a cancellation is one m:borderBox.
                let (strikes, inner) = self.strike_chain(content);
                self.open("m:borderBox");
                let outer = self.shade;
                self.shade = shade.or(outer);
                self.box_props([false; 4], strikes, paint.or(fmt.color));
                self.arg("m:e", inner, fmt);
                self.shade = outer;
                self.close("m:borderBox");
            },
            CompactNode::Actuarial { content, .. } => {
                self.open("m:borderBox");
                self.box_props([false, true, true, false], [false; 4], fmt.color);
                self.arg("m:e", content, fmt);
                self.close("m:borderBox");
            },
            CompactNode::Cancel { .. } => {
                let (strikes, inner) = self.strike_chain(id);
                self.open("m:borderBox");
                self.box_props([true; 4], strikes, fmt.color);
                self.arg("m:e", inner, fmt);
                self.close("m:borderBox");
            },
            CompactNode::Scaled { content, .. } => {
                self.loss("OMML output does not preserve the \\scalebox factor");
                self.node(content, fmt);
            },
            CompactNode::RaiseBox { content, .. } => {
                self.loss("OMML output does not preserve the \\raisebox shift");
                self.node(content, fmt);
            },
            CompactNode::Styled(style, span) => {
                self.children(
                    span,
                    Fmt {
                        style: Some(style),
                        ..fmt
                    },
                );
            },
            CompactNode::Color { color, content } => {
                let paint = crate::css_colors::paint::concrete(self.arena.str_val(color));
                if paint.is_some_and(|c| c.alpha == 0) {
                    self.loss(
                        "OMML cannot represent zero alpha; the transparent paint was omitted",
                    );
                } else if paint.is_some_and(|c| c.alpha != 255) {
                    self.loss("OMML run color does not preserve alpha; only the RGB channels are available");
                } else if paint.is_none() {
                    self.loss(
                        "OMML output could not resolve the color value; only the content is written",
                    );
                }
                self.node(
                    content,
                    Fmt {
                        color: paint
                            .filter(|c| c.alpha != 0)
                            .map(|c| c.rgb())
                            .or(fmt.color),
                        ..fmt
                    },
                );
            },
            CompactNode::MathChoice {
                display,
                text,
                script,
                script_script,
            } => {
                self.loss("OMML output keeps only the applicable style branch of \\mathchoice");
                let branch = self.style.choose(display, text, script, script_script);
                self.node(branch, fmt);
            },
            CompactNode::MathAtom {
                atom_type: MathAtomType::Bin,
                content,
            } if self.is_mod(content) => {
                // Word gives a name no spacing of a binary operator: write
                // TeX's own.
                let (sty, scr) = decompose_style(fmt.style.unwrap_or(TextStyle::Normal));
                let host = Host {
                    color: fmt.color,
                    ..Host::default()
                };
                self.run(BMOD, Some(sty), scr, false, host);
            },
            // Word takes a comma in a math run for punctuation, but not in
            // normal text. The reader takes one alone in such a run for an
            // ordinary comma.
            CompactNode::MathAtom {
                atom_type: MathAtomType::Ord,
                ..
            } if !self.atom_boxes
                && self.host != OmmlRunProperties::None
                && !self.is_script()
                && !self.in_name
                && matches!(fmt.style, None | Some(TextStyle::Normal))
                && self.is_ordinary_comma(id) =>
            {
                let host = Host {
                    color: fmt.color,
                    math_font: true,
                    ..Host::default()
                };
                self.run(",", None, None, true, host);
            },
            CompactNode::MathAtom {
                atom_type: MathAtomType::Ord,
                ..
            } if self.writes_signs_as_text()
                && matches!(fmt.style, None | Some(TextStyle::Normal))
                && self.ordinary_sign(id).is_some() =>
            {
                let sign = self.ordinary_sign(id).unwrap_or_default();
                self.math_font_text(sign, fmt);
            },
            CompactNode::MathAtom {
                atom_type: MathAtomType::Ord | MathAtomType::Op,
                content,
            } if !self.atom_boxes => {
                if !crate::ast::normalize::is_empty_ordinary(self.arena, id) {
                    self.keeps_class();
                }
                self.sole_sign = self.sign_in(content);
                let content = crate::ast::atoms::ungroup_brace_label(self.arena, content);
                self.node(content, fmt);
            },
            CompactNode::MathAtom {
                atom_type: atom_type @ (MathAtomType::Bin | MathAtomType::Rel),
                content,
            } if !self.atom_boxes && !writes_nothing(self.arena, content, false) => {
                if !self.needs_spacing(content) || !self.operator_boxes {
                    self.keeps_class();
                    self.node(content, fmt);
                } else {
                    let relation = atom_type == MathAtomType::Rel;
                    self.operator_box(content, relation, |e| e.node(content, fmt));
                }
            },
            CompactNode::MathAtom { atom_type, content } => match atom_type {
                MathAtomType::Ord => {
                    self.open("m:box");
                    self.box_arg(content, fmt);
                    self.close("m:box");
                },
                MathAtomType::Op => {
                    self.open("m:box");
                    self.open("m:boxPr");
                    self.on("m:opEmu");
                    self.close("m:boxPr");
                    self.box_arg(content, fmt);
                    self.close("m:box");
                },
                _ => {
                    self.loss("OMML output does not preserve the math atom spacing class");
                    self.node(content, fmt);
                },
            },
            // Word for Windows 2019 draws the parenthesis of the form below.
            CompactNode::Rule { .. } if !self.atom_boxes && is_strut(self.arena, id) => {
                self.loss("OMML cannot represent a rule (\\rule/\\hline); one of no width (\\strut) was dropped, with the height it sets");
            },
            // A rule of no width (`\\strut`) only makes room above and below:
            // an invisible parenthesis of no width makes about that of a line.
            CompactNode::Rule { .. } if is_strut(self.arena, id) => {
                self.loss("OMML cannot represent a rule (\\rule/\\hline); one of no width (\\strut) was written as an invisible parenthesis of no width");
                self.open("m:phant");
                self.open("m:phantPr");
                self.val("m:show", "0");
                self.on("m:zeroWid");
                self.close("m:phantPr");
                self.open("m:e");
                self.run("(", None, None, false, Host::default());
                self.close("m:e");
                self.close("m:phant");
            },
            CompactNode::Rule { .. } => {
                self.loss("OMML cannot represent a rule (\\rule/\\hline); written as a space");
                self.run("\u{00A0}", None, None, false, Host::default());
            },
            CompactNode::Middle(sid) => {
                self.loss("a stray middle delimiter was written as a plain symbol");
                self.leaf(sid, Leaf::Symbol, fmt);
            },
            CompactNode::Newline => {
                self.loss("OMML output does not preserve line breaks inside an equation")
            },
            CompactNode::StyleSwitch(value) => {
                self.style = MathStyle::branch_from_switch(value);
                self.loss("OMML output does not preserve math style or size switches");
            },
            CompactNode::SizeScale(_) => {
                self.loss("OMML output does not preserve math style or size switches")
            },
            CompactNode::ColAlign(_) => {},
            CompactNode::Reflect { content, .. } => {
                self.loss("OMML cannot represent horizontal reflection; the content was written");
                self.node(content, fmt);
            },
        }
    }

    fn fenced(&mut self, open: StrId, close: StrId, content: NodeSpan, fmt: Fmt) {
        let arena = self.arena;
        let mut segments: Vec<Vec<NodeId>> = vec![Vec::new()];
        let mut separator: Option<&str> = None;
        for &child in arena.children(content) {
            if let CompactNode::Middle(sid) = *arena.node(child) {
                let sep = arena.str_val(sid);
                match separator {
                    None => separator = Some(sep),
                    Some(first) if first != sep => self.loss(
                        "OMML delimiters have one separator character; later separators were \
                         written as the first one",
                    ),
                    Some(_) => {},
                }
                segments.push(Vec::new());
            } else if let Some(last) = segments.last_mut() {
                last.push(child);
            }
        }
        let (open, close) = (arena.str_val(open), arena.str_val(close));
        self.open("m:d");
        // CT_DPr: begChr, sepChr, endChr. Defaults: "(", "|", ")".
        let sep = separator.filter(|&s| s != "|");
        let color = fmt
            .color
            .filter(|_| self.host != OmmlRunProperties::None && !self.crowded);
        if open != "(" || close != ")" || sep.is_some() || self.paints(color) {
            self.open("m:dPr");
            if open != "(" {
                self.char_val("m:begChr", open, "delimiter");
            }
            if let Some(sep) = sep {
                self.char_val("m:sepChr", sep, "delimiter");
            }
            if close != ")" {
                self.char_val("m:endChr", close, "delimiter");
            }
            self.sign_color(color);
            self.close("m:dPr");
        }
        for segment in &segments {
            self.open("m:e");
            self.seq(segment, fmt);
            self.close("m:e");
        }
        self.close("m:d");
    }

    /// OMML n-ary limits do not move with the style, so those of a movable
    /// integral are placed as the current style places them.
    fn movable_integral_nary(&mut self, op: char, sub: NodeId, sup: NodeId, fmt: Fmt) {
        let style = self.style;
        let operand = std::mem::take(&mut self.operand);
        self.loss(
            "OMML n-ary limits do not move with the style; those of an integral were placed as this style places them",
        );
        self.open("m:nary");
        self.open("m:naryPr");
        let mut tmp = [0u8; 4];
        self.val("m:chr", op.encode_utf8(&mut tmp));
        self.val(
            "m:limLoc",
            if style.is_display() {
                "undOvr"
            } else {
                "subSup"
            },
        );
        self.hide_limits(sub, sup);
        self.sign_color(fmt.color);
        self.close("m:naryPr");
        self.nary_scripts(sub, sup, fmt);
        self.with_style(style, |e| e.body(NodeId::NONE, &operand, fmt));
        self.close("m:nary");
    }

    /// Whether Word draws a `mark` below `base` clear of it in an `m:acc`: it
    /// sets the mark higher the taller the base is, through a fraction or a
    /// script, and takes the dots of `i` and `j` away.
    fn is_flat(&self, base: NodeId, mark: NodeId) -> bool {
        let arena = self.arena;
        // Rows nest as deep as the source's groups: walk them without recursion.
        let mut pending = vec![base];
        while let Some(id) = pending.pop() {
            if self.has_size(id) && self.size_of(id) != self.size_of(mark) {
                return false;
            }
            let flat = match *arena.node(id) {
                CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                    pending.extend_from_slice(arena.children(span));
                    true
                },
                CompactNode::Color { content, .. } | CompactNode::MathAtom { content, .. } => {
                    pending.push(content);
                    true
                },
                CompactNode::Number(text)
                | CompactNode::Identifier(text)
                | CompactNode::Symbol(_, text)
                | CompactNode::Operator { name: text, .. } => {
                    arena.str_val(text).chars().all(is_flat_char)
                },
                // Word keeps the dots of normal text.
                CompactNode::Text(_, text) => arena
                    .str_val(text)
                    .chars()
                    .all(|ch| matches!(ch, 'i' | 'j') || is_flat_char(ch)),
                CompactNode::Space(_) | CompactNode::StyleSwitch(_) => true,
                _ => false,
            };
            if !flat {
                return false;
            }
        }
        true
    }

    /// `chr`, the mark of the node `id`, over `base`.
    fn accent(&mut self, id: NodeId, chr: &str, base: NodeId, fmt: Fmt) {
        self.open("m:acc");
        self.open("m:accPr");
        self.val("m:chr", chr);
        self.control(id, fmt.color);
        self.close("m:accPr");
        self.arg("m:e", base, fmt);
        self.close("m:acc");
    }

    fn group_chr(&mut self, chr: &str, pos: &str, base: NodeId, fmt: Fmt) {
        // CT_GroupChrPr: chr, pos, vertJc.
        self.open("m:groupChr");
        self.open("m:groupChrPr");
        self.val("m:chr", chr);
        self.val("m:pos", pos);
        if pos == "top" {
            // Keep the base on the baseline, not the character over it.
            self.val("m:vertJc", "bot");
        } else if !self.atom_boxes {
            // The default, which Word for Windows 2019 may not know.
            self.val("m:vertJc", "top");
        }
        self.sign_color(fmt.color);
        self.close("m:groupChrPr");
        self.arg("m:e", base, fmt);
        self.close("m:groupChr");
    }

    /// `chr` as a fixed limit of `base` (`m:limUpp`/`m:limLow`).
    fn char_limit(&mut self, chr: &str, base: NodeId, top: bool, fmt: Fmt) {
        let style = self.style;
        let tag = if top { "m:limUpp" } else { "m:limLow" };
        self.open(tag);
        self.arg("m:e", base, fmt);
        self.open("m:lim");
        let host = Host {
            color: fmt.color,
            ..Host::default()
        };
        self.with_style(if top { style.sup() } else { style.sub() }, |e| {
            e.run(chr, None, None, false, host)
        });
        self.close("m:lim");
        self.close(tag);
    }

    /// The long arrow with labels that `id` is written as, if it is one. Labels
    /// on both sides can be nested: OMML and `\overset` have them so.
    fn long_arrow(&self, id: NodeId) -> Option<String> {
        let label = |id| match *self.arena.node(self.uncolored(id)) {
            CompactNode::Overscript {
                base,
                over: label,
                movable_limits: false,
            }
            | CompactNode::Underscript {
                base,
                under: label,
                movable_limits: false,
            } if !self.is_mark(label) => Some((base, label)),
            _ => None,
        };
        if let CompactNode::UnderOver {
            base,
            under,
            over,
            movable_limits: false,
        } = *self.arena.node(id)
        {
            return self.stretched_arrow(base, &[under, over]);
        }
        let (base, outer) = label(id)?;
        match label(base) {
            Some((base, inner)) => self.stretched_arrow(base, &[inner, outer]),
            None => self.stretched_arrow(base, &[outer]),
        }
    }

    /// Whether the body of the n-ary operator `id` is a long arrow, which is
    /// written after it.
    fn ends_with_long_arrow(&self, id: NodeId) -> bool {
        match *self.arena.node(self.uncolored(id)) {
            CompactNode::Nary { body, .. } if body.is_some() => {
                self.long_arrow(self.uncolored(body)).is_some()
            },
            _ => false,
        }
    }

    fn over_under(&mut self, base: NodeId, script: NodeId, movable: bool, top: bool, fmt: Fmt) {
        let style = self.style;
        let outer_label = std::mem::replace(&mut self.outer_label, NodeId::NONE);
        let mark = self.is_mark(script);
        if !movable
            && !mark
            && matches!(
                *self.arena.node(self.uncolored(base)),
                CompactNode::Overscript {
                    movable_limits: false,
                    ..
                } | CompactNode::Underscript {
                    movable_limits: false,
                    ..
                }
            )
        {
            self.outer_label = script;
        }
        let labels = [script, outer_label];
        let labels = &labels[..1 + usize::from(outer_label.is_some())];
        if !movable
            && !mark
            && let Some(arrow) = self.stretched_arrow(base, labels)
        {
            let (tag, inner) = if top {
                ("m:limUpp", style.sup())
            } else {
                ("m:limLow", style.sub())
            };
            self.open(tag);
            self.open("m:e");
            self.math_font_text(&arrow, self.arrow_fmt(base, fmt));
            self.close("m:e");
            self.with_style(inner, |e| e.arg("m:lim", script, fmt));
            self.close(tag);
            return;
        }
        let (limit_tag, pos) = if top {
            ("m:limUpp", "top")
        } else {
            ("m:limLow", "bot")
        };
        let arena = self.arena;
        let symbol = match *arena.node(script) {
            CompactNode::Symbol(_, sid) => Some(arena.str_val(sid)),
            _ => None,
        };
        // A group character ⎴ above or ⎵ below is read as a bracket; as a
        // limit, the mark keeps its place and size.
        let bracket = matches!(
            (symbol, top),
            (Some("\u{23B4}"), true) | (Some("\u{23B5}"), false)
        );
        match symbol {
            Some("\u{203E}") if !movable => {
                self.open("m:bar");
                self.open("m:barPr");
                self.val("m:pos", pos);
                self.sign_color(fmt.color);
                self.close("m:barPr");
                self.with_style(style, |e| e.arg("m:e", base, fmt));
                self.close("m:bar");
            },
            // A group character has no size: a mark that has one is a limit.
            Some(chr)
                if !movable
                    && !bracket
                    && chr.chars().count() <= 1
                    && !self.has_size(script)
                    && chr
                        .chars()
                        .next()
                        .is_some_and(crate::unicode::symbols::is_accent_glyph) =>
            {
                self.with_style(style, |e| {
                    // The base of a group character is smaller in Word for
                    // Windows 2019, and that of an accent is not.
                    let accent = |mark| {
                        top != is_accent_below(mark)
                            && !is_group_character(mark)
                            && (top || e.is_flat(base, script))
                    };
                    if !e.atom_boxes && chr.chars().next().is_some_and(accent) {
                        e.accent(script, chr, base, fmt);
                    } else {
                        e.group_chr(chr, pos, base, fmt);
                    }
                });
            },
            _ => {
                if !movable && !bracket {
                    self.loss(
                        "OMML has no fixed over/under script for general content; written as a limit",
                    );
                }
                self.open(limit_tag);
                self.with_style(style, |e| e.arg("m:e", base, fmt));
                let script_style = if top { style.sup() } else { style.sub() };
                self.with_style(script_style, |e| e.arg("m:lim", script, fmt));
                self.close(limit_tag);
            },
        }
    }

    /// What is in the opaque colors around `id`.
    fn uncolored(&self, mut id: NodeId) -> NodeId {
        while let CompactNode::Color { color, content } = *self.arena.node(id)
            && self.opaque(color).is_some()
        {
            id = content;
        }
        id
    }

    fn opaque(&self, color: StrId) -> Option<[u8; 3]> {
        crate::css_colors::paint::concrete(self.arena.str_val(color))
            .filter(|c| c.alpha == 255)
            .map(|c| c.rgb())
    }

    /// The format of an arrow in its own color (see [`Self::uncolored`]).
    fn arrow_fmt(&self, mut base: NodeId, mut fmt: Fmt) -> Fmt {
        while let CompactNode::Color { color, content } = *self.arena.node(base) {
            fmt.color = self.opaque(color).or(fmt.color);
            base = content;
        }
        fmt
    }

    /// Whether a script is a bar or another mark over its base, and no label.
    fn is_mark(&self, script: NodeId) -> bool {
        let CompactNode::Symbol(_, sid) = *self.arena.node(script) else {
            return false;
        };
        let mut chars = self.arena.str_val(sid).chars();
        !self.has_size(script)
            && chars.next().is_some_and(|ch| {
                chars.as_str().is_empty()
                    && (matches!(ch, '\u{203E}' | '\u{23B4}' | '\u{23B5}')
                        || crate::unicode::symbols::is_accent_glyph(ch))
            })
    }

    /// The arrow `base` made as long as the longest of its labels, as TeX makes
    /// `\xrightarrow`: `⎯⎯→` in the font of mathematics is one arrow. The
    /// object Word has for it (`m:groupChr`) is drawn upside down by Word for
    /// Windows 2019.
    fn stretched_arrow(&self, base: NodeId, labels: &[NodeId]) -> Option<String> {
        if !self.writes_signs_as_text() {
            return None;
        }
        let base = self.uncolored(base);
        if self.has_size(base) {
            return None;
        }
        let CompactNode::Symbol(_, sid) = *self.arena.node(base) else {
            return None;
        };
        let mut chars = self.arena.str_val(sid).chars();
        let arrow = chars.next().filter(|_| chars.as_str().is_empty())?;
        let label = labels
            .iter()
            .map(|&label| self.label_width(label))
            .max()
            .unwrap_or_default();
        arrows::stretched(arrow, label)
    }

    /// About how wide a label is, in hundredths of the size of the text it is
    /// beside.
    fn label_width(&self, label: NodeId) -> u32 {
        let arena = self.arena;
        let mut width = 0u32;
        // Rows nest as deep as the source's groups: walk them without recursion.
        let mut pending = vec![label];
        while let Some(id) = pending.pop() {
            match *arena.node(id) {
                CompactNode::Number(sid)
                | CompactNode::Identifier(sid)
                | CompactNode::Symbol(_, sid)
                | CompactNode::Text(_, sid)
                | CompactNode::Operator { name: sid, .. } => {
                    width = arena
                        .str_val(sid)
                        .chars()
                        .map(arrows::letter_width)
                        .fold(width, u32::saturating_add);
                },
                CompactNode::Space(space) if space.num > 0 => {
                    width = width.saturating_add((space.as_f64() * 70.0) as u32);
                },
                CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                    pending.extend_from_slice(arena.children(span));
                },
                CompactNode::Fenced { content, .. } => {
                    width = width.saturating_add(50);
                    pending.extend_from_slice(arena.children(content));
                },
                CompactNode::Color { content, .. }
                | CompactNode::MathAtom { content, .. }
                | CompactNode::StructuredOperator { content, .. }
                | CompactNode::Accent { base: content, .. }
                | CompactNode::Sqrt(content) => pending.push(content),
                CompactNode::Subscript { base, sub: script }
                | CompactNode::Superscript { base, sup: script } => {
                    pending.extend([base, script]);
                },
                // The scripts are over each other, and so are the parts of a
                // fraction: the wider of the two is about as wide as one.
                CompactNode::SubSup { base, sup, .. } => pending.extend([base, sup]),
                CompactNode::Fraction { den, .. } => pending.push(den),
                _ => {},
            }
            if width >= arrows::LONGEST_LABEL {
                break;
            }
        }
        width
    }

    /// The `&` before cell `i` of an equation array. Office sets nothing
    /// between two equations beside each other, and TeX a space, which is
    /// normal text to tell it from the source's own.
    fn alignment_mark(&mut self, i: usize) {
        if i > 0 && i.is_multiple_of(2) && !self.atom_boxes && self.host != OmmlRunProperties::None
        {
            self.math_font_text(&EQUATION_GAP.to_string(), Fmt::default());
        }
        if self.shade.is_some() {
            self.run("&", None, None, false, Host::default());
        } else {
            self.buf.push_str("<m:r><m:t>&amp;</m:t></m:r>");
        }
    }

    /// Collect the strike flags of a chain of nested `Cancel` nodes
    /// (`[H, V, BLTR, TLBR]`) and return the innermost content.
    fn strike_chain(&self, mut id: NodeId) -> ([bool; 4], NodeId) {
        let mut strikes = [false; 4];
        while let CompactNode::Cancel { stroke, content } = *self.arena.node(id) {
            match stroke {
                StrokeKind::Horizontal => strikes[0] = true,
                StrokeKind::Vertical => strikes[1] = true,
                StrokeKind::Forward => strikes[2] = true,
                StrokeKind::Backward => strikes[3] = true,
                StrokeKind::Cross => {
                    strikes[2] = true;
                    strikes[3] = true;
                },
            }
            id = content;
        }
        (strikes, id)
    }

    /// The properties of an `m:borderBox`: the sides it hides (top, bottom,
    /// left, right) and its strikes. Word for Windows 2019 takes a switch that
    /// is not written for one that is on, so the Word dialects write them all.
    fn box_props(&mut self, hidden: [bool; 4], strikes: [bool; 4], paint: Option<[u8; 3]>) {
        // CT_BorderBoxPr: hideTop, hideBot, hideLeft, hideRight, strikeH,
        // strikeV, strikeBLTR, strikeTLBR, ctrlPr.
        const TAGS: [&str; 8] = [
            "m:hideTop",
            "m:hideBot",
            "m:hideLeft",
            "m:hideRight",
            "m:strikeH",
            "m:strikeV",
            "m:strikeBLTR",
            "m:strikeTLBR",
        ];
        if self.atom_boxes && hidden == [false; 4] && strikes == [false; 4] {
            return self.sign_color_in("m:borderBoxPr", paint);
        }
        self.open("m:borderBoxPr");
        for (tag, on) in TAGS.into_iter().zip(hidden.into_iter().chain(strikes)) {
            self.switch(tag, on);
        }
        self.sign_color(paint);
        self.close("m:borderBoxPr");
    }

    fn array(
        &mut self,
        col_aligns: NodeSpan,
        cells: NodeSpan,
        (ncols, shown): (usize, usize),
        add_jot: bool,
        spacing_lost: bool,
        fmt: Fmt,
    ) {
        let arena = self.arena;
        if spacing_lost {
            self.loss("OMML output does not preserve array row stretch or rules");
        }
        let cell_ids = arena.children(cells);
        let aligns = matrix_column_alignments(arena, arena.children(col_aligns), cell_ids, ncols);
        let shown_aligns = &aligns[..shown.min(aligns.len())];
        let centred = aligns.iter().all(|&a| a == ColumnAlign::Center);
        // Right/left alternating columns are an aligned equation array.
        let aligned = ncols >= 2
            && aligns.len() == ncols
            && aligns.iter().enumerate().all(|(i, &a)| {
                a == if i % 2 == 0 {
                    ColumnAlign::Right
                } else {
                    ColumnAlign::Left
                }
            });
        if add_jot && ((ncols == 1 && centred) || aligned) {
            // m:eqArr: one m:e per row, cells joined by `&` alignment points.
            self.open("m:eqArr");
            if cell_ids.is_empty() {
                self.open("m:e");
                self.close("m:e");
            }
            for row in cell_ids.chunks(ncols) {
                // Every cell is written, empty ones too, so a trailing `&`
                // survives the round trip.
                self.open("m:e");
                for (i, &cell) in row.iter().enumerate() {
                    if i > 0 {
                        // Office sets nothing between two equations beside
                        // each other, and TeX a space.
                        self.alignment_mark(i);
                    }
                    if self.has_ampersand(cell) {
                        self.loss(
                            "a literal & in an equation array reads back as an alignment point",
                        );
                    }
                    let column = aligns.get(i).copied().unwrap_or(ColumnAlign::Center);
                    self.note_cell_alignment(row, i, column);
                    self.with_style(MathStyle::Text, |e| e.cell_content(cell, fmt));
                }
                for i in row.len()..ncols {
                    self.alignment_mark(i);
                }
                self.close("m:e");
            }
            self.close("m:eqArr");
            return;
        }
        self.open("m:m");
        if !aligns.is_empty() {
            // CT_MPr: ..., mcs. Equal neighbouring columns share one m:mc
            // (count is ST_Integer255).
            self.open("m:mPr");
            self.open("m:mcs");
            let aligns = shown_aligns;
            let mut i = 0;
            while i < aligns.len() {
                let mut count = 1;
                while i + count < aligns.len() && aligns[i + count] == aligns[i] && count < 255 {
                    count += 1;
                }
                self.open("m:mc");
                self.open("m:mcPr");
                self.val("m:count", &count.to_string());
                if self.host == OmmlRunProperties::DrawingMl {
                    // DrawingML reuses the OMML matrix model but forbids
                    // `mcJc` in `mcPr` (MS-ODRAWXML §2.2.5).  Center is the
                    // default, so it needs no replacement.  PowerPoint and
                    // Excel do not support non-centred array columns.
                    if aligns[i] != ColumnAlign::Center {
                        self.loss(
                            "DrawingML does not support non-centred matrix columns; column alignment was dropped",
                        );
                    }
                } else {
                    self.val("m:mcJc", column_align_val(aligns[i]));
                }
                self.close("m:mcPr");
                self.close("m:mc");
                i += count;
            }
            self.close("m:mcs");
            self.close("m:mPr");
        }
        if cell_ids.is_empty() {
            // CT_M needs one m:mr, and CT_MR one m:e.
            self.open("m:mr");
            self.open("m:e");
            self.close("m:e");
            self.close("m:mr");
        }
        for row in cell_ids.chunks(ncols) {
            self.open("m:mr");
            for (column_index, &cell) in row.iter().take(shown).enumerate() {
                let column = aligns
                    .get(column_index)
                    .copied()
                    .unwrap_or(ColumnAlign::Center);
                self.note_cell_alignment(row, column_index, column);
                self.with_style(MathStyle::Text, |e| e.cell(cell, fmt));
            }
            for _ in row.len()..shown {
                self.open("m:e");
                self.close("m:e");
            }
            self.close("m:mr");
        }
        self.close("m:m");
    }

    fn note_cell_alignment(&mut self, row: &[NodeId], index: usize, column: ColumnAlign) {
        let cell = row[index];
        let alignment = match *self.arena.node(cell) {
            CompactNode::AlignedCell { alignment, .. } => alignment,
            CompactNode::SpannedCell {
                alignment,
                span,
                left_boundaries,
                right_boundaries,
                ..
            } => {
                if self.arena.effective_cell_span_in_row(row, index, span) > 1 {
                    self.loss("OMML writes a cell-span construct as separate matrix entries.");
                }
                if !self.arena.str_val(left_boundaries).is_empty()
                    || !self.arena.str_val(right_boundaries).is_empty()
                {
                    self.loss("OMML omits per-cell boundary material.");
                }
                alignment
            },
            _ => return,
        };
        if alignment != column {
            self.loss(format!("OMML uses the {column:?} column alignment for a cell that requested {alignment:?} cell alignment"));
        }
    }
}

/// OMML can encode an override as a column property whenever all actual
/// cells in that column agree. A slot covered by another cell is empty in
/// the projected matrix and contributes no alignment requirement.
fn matrix_column_alignments(
    arena: &AstArena,
    columns: &[NodeId],
    cells: &[NodeId],
    stride: usize,
) -> Vec<ColumnAlign> {
    let mut result: Vec<_> = columns
        .iter()
        .map(|&id| match *arena.node(id) {
            CompactNode::ColAlign(align) => align,
            _ => ColumnAlign::Center,
        })
        .collect();
    for col in 0..stride.min(cells.len()) {
        let declared = result.get(col).copied().unwrap_or(ColumnAlign::Center);
        let mut requirements = cells[col..]
            .iter()
            .step_by(stride)
            .filter_map(|&id| super::effective_cell_alignment(arena, id, declared));
        if let Some(requested) = requirements.next()
            && requested != declared
            && requirements.all(|alignment| alignment == requested)
        {
            if col >= result.len() {
                result.resize(col + 1, ColumnAlign::Center);
            }
            result[col] = requested;
        }
    }
    result
}

/// Host-side run formatting for one run.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Host {
    bold: bool,
    italic: bool,
    color: Option<[u8; 3]>,
    /// The font of mathematics, for normal text that stands for a part of it.
    /// Without it Word takes the font of the paragraph.
    math_font: bool,
    /// A font of one width, for `\\texttt`.
    monospace: bool,
}

/// Whether a group ends with an n-ary operator without a body
/// (`{\lim\iint}`): written bare, the reader would give it the next node as
/// its body, so a box keeps the group.
fn ends_with_operator_without_body(arena: &AstArena, span: NodeSpan) -> bool {
    arena.children(span).len() >= 2
        && arena.children(span).last().is_some_and(|&last| {
            crate::writer::latex::trailing_operator(arena, last).is_some()
                || movable_integral(arena, last).is_some()
        })
}

/// An integral whose limits move with the style (`\intop_a^b`), which is
/// written as an n-ary without a body: its sign, lower and upper limit.
fn movable_integral(arena: &AstArena, id: NodeId) -> Option<(char, NodeId, NodeId)> {
    let (base, sub, sup) = match *arena.node(id) {
        CompactNode::UnderOver {
            base,
            under,
            over,
            movable_limits: true,
        } => (base, under, over),
        CompactNode::Underscript {
            base,
            under,
            movable_limits: true,
        } => (base, under, NodeId::NONE),
        CompactNode::Overscript {
            base,
            over,
            movable_limits: true,
        } => (base, NodeId::NONE, over),
        _ => return None,
    };
    let CompactNode::Symbol(SymbolKind::LargeOp, sid) = *arena.node(base) else {
        return None;
    };
    let text = arena.str_val(sid);
    let op = text.chars().next()?;
    (text.len() == op.len_utf8()
        && arena.attrs(base).is_none()
        && crate::unicode::symbols::is_integral_operator(op))
    .then_some((op, sub, sup))
}

/// How deep an expression may be for its operators to take their operands, and
/// how many may be nested then: each adds an object to the output, which has to
/// stay readable.
const MAX_OPERAND_DEPTH: usize = 64;
const MAX_OPERANDS: u8 = 24;

/// How deep an expression may be for its large signs to be objects. Those of
/// `\idotsint\sqrt{…}` are three levels of the output for each of its own.
const MAX_SIGN_DEPTH: usize = 32;

/// How many large signs may be in one another, in the output or as it is read:
/// a sign without an operand reads back with the next atom as its body.
const MAX_SIGNS: usize = 24;

/// What the large signs of an expression are like, which is at most
/// [`MAX_OPERAND_DEPTH`] deep.
#[derive(Default)]
struct Signs {
    /// Whether one is a symbol, as readers of other formats than LaTeX have.
    typed: bool,
    /// Whether such a one is in a font that shows on it.
    weighted: bool,
    /// Whether more than [`MAX_SIGNS`] are in one another.
    crowded: bool,
}

impl Signs {
    /// Go through a list that is in `outer` signs, with `signs` around what is
    /// first in it. Returns how many are around what follows it.
    fn after(
        &mut self,
        arena: &AstArena,
        ids: &[NodeId],
        weighted: bool,
        outer: usize,
        signs: usize,
    ) -> usize {
        ids.iter().fold(signs, |signs, &id| {
            self.after_node(arena, id, weighted, outer, signs)
        })
    }

    fn after_node(
        &mut self,
        arena: &AstArena,
        id: NodeId,
        weighted: bool,
        outer: usize,
        signs: usize,
    ) -> usize {
        let node = arena.node(id);
        match *node {
            CompactNode::Symbol(SymbolKind::LargeOp, _) => {
                self.typed = true;
                self.weighted |= weighted;
                self.crowded |= signs >= MAX_SIGNS;
                signs + 1
            },
            // It ends the operand, but not those that the list is in.
            CompactNode::Symbol(
                SymbolKind::BinaryOp | SymbolKind::Relation | SymbolKind::Punctuation,
                _,
            ) => outer,
            // A character that is no large sign here (`\char`∑`) is read as one.
            CompactNode::Symbol(_, text)
            | CompactNode::Identifier(text)
            | CompactNode::Text(_, text)
                if crate::ast::normalize::large_operator_char(arena.str_val(text)).is_some() =>
            {
                self.typed = true;
                self.crowded |= signs >= MAX_SIGNS;
                signs + 1
            },
            // A group is an atom of the operand: what ends one in it does not
            // end those that the group is in.
            CompactNode::Row(span) => self
                .after(arena, arena.children(span), weighted, signs, signs)
                .max(signs),
            CompactNode::Styled(style, span) => {
                let weighted = !matches!(style, TextStyle::Normal | TextStyle::Italic);
                self.after(arena, arena.children(span), weighted, signs, signs)
                    .max(signs)
            },
            CompactNode::Color { content, .. } => self
                .after_node(arena, content, weighted, signs, signs)
                .max(signs),
            CompactNode::Number(_)
            | CompactNode::Identifier(_)
            | CompactNode::Operator { .. }
            | CompactNode::Symbol(..)
            | CompactNode::Text(..)
            | CompactNode::Space(_)
            | CompactNode::Newline
            | CompactNode::ColAlign(_)
            | CompactNode::Rule { .. }
            | CompactNode::StyleSwitch(_)
            | CompactNode::SizeScale(_) => signs,
            CompactNode::Middle(_) => outer,
            // Lists: what follows the object is not in the signs of its list.
            CompactNode::Fenced { content, .. } => {
                self.after(arena, arena.children(content), weighted, signs, signs);
                signs
            },
            // The cells of an aligned row are one list in the output.
            CompactNode::Array {
                cells, num_cols, ..
            } => {
                for row in arena.children(cells).chunks(usize::from(num_cols).max(1)) {
                    self.after(arena, row, weighted, signs, signs);
                }
                signs
            },
            // It is written as its name and its arguments, without an object.
            CompactNode::UndefinedCommand { arguments, .. } => {
                self.after(arena, arena.children(arguments), weighted, signs, signs)
            },
            // Objects with arguments of their own.
            CompactNode::Fraction { .. }
            | CompactNode::Sqrt(_)
            | CompactNode::Root { .. }
            | CompactNode::Accent { .. } => {
                self.within(arena, node, weighted, signs);
                signs
            },
            CompactNode::Nary { .. } => {
                // What follows is in its body, too.
                self.crowded |= signs >= MAX_SIGNS;
                self.within(arena, node, weighted, signs + 1)
            },
            // The signs of a base, or of content that may be written without
            // an object, are around what follows. Those of a script are not,
            // but counting them does no harm.
            CompactNode::Subscript { .. }
            | CompactNode::Superscript { .. }
            | CompactNode::SubSup { .. }
            | CompactNode::PreScripts { .. }
            | CompactNode::Overscript { .. }
            | CompactNode::Underscript { .. }
            | CompactNode::UnderOver { .. }
            | CompactNode::AlignedCell { .. }
            | CompactNode::SpannedCell { .. }
            | CompactNode::StructuredOperator { .. }
            | CompactNode::MathAtom { .. }
            | CompactNode::MathChoice { .. }
            | CompactNode::Phantom(..)
            | CompactNode::Reflect { .. }
            | CompactNode::Boxed { .. }
            | CompactNode::Actuarial { .. }
            | CompactNode::Cancel { .. }
            | CompactNode::Scaled { .. }
            | CompactNode::RaiseBox { .. } => self.within(arena, node, weighted, signs),
        }
    }

    /// Go through each child of a node, which are all in `signs`. Returns the
    /// most signs that one of them leaves around what follows it.
    fn within(
        &mut self,
        arena: &AstArena,
        node: &CompactNode,
        weighted: bool,
        signs: usize,
    ) -> usize {
        let mut most = signs;
        crate::ast::for_each_compact_child(arena, node, |child| {
            most = most.max(self.after_node(arena, child, weighted, signs, signs));
        });
        most
    }
}

/// An operator that takes the atoms after it ([`Emitter::operator_head`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Head {
    /// Written as an `m:nary`, which has a body.
    Nary,
    /// A name or a sign, written in an `m:func`.
    Name,
}

/// A thin space in mu, which Word sets after punctuation, an `m:func` and an
/// `m:nary`.
const THIN_MU: u32 = 3;

/// The atom before an operator in a row, for the space TeX sets after it.
#[derive(Clone, Copy)]
struct Before {
    atom: AtomType,
    /// The space in mu that Word sets after it.
    gap: u32,
    /// Whether the space beside the operator is set already: Office sets
    /// it, or the atom is such an operator and wrote it.
    spaced: bool,
}

/// Relations and binary operators that Word sets like ordinary characters or
/// punctuation. Every other one of the symbol table was measured in Word 2024
/// to have the space of its class.
const UNSPACED_BY_OFFICE: [&str; 3] = [":", "\u{29B5}", "\u{25EF}"];

/// The mark with which Word puts an arrow over a base, as wide as it. Word
/// draws a character that is no combining mark through the base of an `m:acc`.
fn office_accent(accent: char) -> char {
    match accent {
        '\u{2190}' => '\u{20D6}',
        '\u{2192}' => '\u{20D7}',
        '\u{2194}' => '\u{20E1}',
        '\u{21BC}' => '\u{20D0}',
        '\u{21C0}' => '\u{20D1}',
        _ => accent,
    }
}

/// An arrow, which Word puts over a base only as an `m:groupChr`: it draws
/// one in an `m:acc` through the base. A bracket stays an `m:acc`, which Word
/// for Windows 2019 draws at full size, as it does not the base of an
/// `m:groupChr`.
fn is_group_character(ch: char) -> bool {
    matches!(ch, '\u{2190}'..='\u{21FF}' | '\u{27F0}'..='\u{27FF}')
}

/// A mark that Word draws below the base of an `m:acc`: `⎵`, `⏝` or `⏟`.
fn is_accent_below(ch: char) -> bool {
    matches!(ch, '\u{23B5}' | '\u{23DD}' | '\u{23DF}')
}

/// Whether a character in math is no taller than a letter and has no dot that
/// Word takes away under an accent. Brackets, bars and slashes are taller, and
/// so are large operators and letters with accents.
fn is_flat_char(ch: char) -> bool {
    match ch {
        'i' | 'j' => false,
        'a'..='z' | 'A'..='Z' | '0'..='9' => true,
        '+' | '-' | '=' | '<' | '>' | '*' | ',' | '.' | ':' | ';' | '!' | ' ' => true,
        '\u{A0}' | '¬' | '±' | '·' | '×' | '÷' | '…' => true,
        // Greek letters without accents, and their variants.
        'Α'..='Ω' | 'α'..='ω' | 'ϑ' | 'ϕ' | 'ϖ' | 'ϰ' | 'ϱ' | 'ϵ' => true,
        // Spaces of a width, and none.
        '\u{2000}'..='\u{200B}' | '\u{205F}'..='\u{2064}' => true,
        // Letterlike letters: ℂ ℋ ℎ ℏ ℐ ℑ ℒ ℓ ℕ ℘ ℙ ℚ ℛ ℜ ℝ ℤ ℬ ℭ ℯ ℰ ℱ ℳ ℴ.
        'ℂ' | 'ℊ'..='ℓ' | 'ℕ' | '℘'..='ℝ' | 'ℤ' | 'ℨ' | 'ℬ' | 'ℭ' | 'ℯ'..='ℱ' | 'ℳ' | 'ℴ' => {
            true
        },
        // Arrows on the line.
        '←' | '→' | '↔' | '⇐' | '⇒' | '⇔' | '↦' | '⟵'..='⟺' | '⟼' => true,
        // Large signs, slashes, roots, bars and dots that are not on a line
        // among the operators.
        '∏'..='∑' | '∕' | '∖' | '√'..='∜' | '∣'..='∦' | '∫'..='∳' | '⋀'..='⋃' | '⋮' | '⋰' | '⋱' => {
            false
        },
        '∀'..='⋿' => true,
        // The Latin alphabets of mathematics: 26 capitals, then 26 small letters.
        '\u{1D400}'..='\u{1D6A3}' => !matches!((ch as u32 - 0x1D400) % 52, 34 | 35),
        '\u{1D6A8}'..='\u{1D7FF}' => true,
        _ => false,
    }
}

/// Whether Word slants a sign that TeX sets upright, unless the run is upright.
/// These are all of the signs that LaTeX has commands for.
pub(crate) fn is_slanted_by_office(text: &str) -> bool {
    matches!(
        text,
        "\u{2207}" | "\u{24C8}" | "\u{2665}" | "\u{266D}" | "\u{266E}" | "\u{266F}" | "\u{2713}"
    )
}

/// Whether Office sets space around a sign as around an operator.
fn is_office_operator(kind: SymbolKind, text: &str) -> bool {
    let operator = |kind| matches!(kind, SymbolKind::BinaryOp | SymbolKind::Relation);
    let mut chars = text.chars();
    chars.next().is_some_and(|ch| {
        chars.as_str().is_empty()
            && (operator(kind)
                || crate::unicode::symbols::operator_glyph_kind(ch).is_some_and(operator))
            && (operator(kind) || !UNSPACED_BY_OFFICE.contains(&text))
    })
}

/// Whether a lone glyph reads back from a plain OMML run with an operator
/// class from the symbol table, so an ordinary use of it must be boxed. The
/// `‖` bar reads as a fence, which TeX output already writes as ordinary.
fn ordinary_operator_glyph(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|ch| {
        chars.as_str().is_empty()
            && ch != '\u{2016}'
            && crate::unicode::symbols::operator_glyph_kind(ch).is_some()
    })
}

/// Whether `id` writes nothing in OMML: rows of empty text, zero-width glue,
/// style switches and line breaks (which a script cannot hold), in colors.
/// A phantom writes an element (`m:phant`), and so does a group where
/// `boxes` are written.
fn writes_nothing(arena: &AstArena, id: NodeId, boxes: bool) -> bool {
    // Rows nest as deep as the source's groups: walk them without recursion.
    let mut pending = vec![id];
    while let Some(id) = pending.pop() {
        match *arena.node(id) {
            CompactNode::Row(span) | CompactNode::Styled(_, span) => {
                pending.extend_from_slice(arena.children(span));
            },
            CompactNode::Color { content, .. } => pending.push(content),
            CompactNode::MathAtom {
                atom_type: MathAtomType::Ord | MathAtomType::Op,
                content,
            } if !boxes => pending.push(content),
            CompactNode::Space(width) if width.num == 0 => {},
            CompactNode::Text(_, text) if arena.str_val(text).is_empty() => {},
            CompactNode::StyleSwitch(_) | CompactNode::Newline => {},
            CompactNode::Rule { .. } if !boxes && is_strut(arena, id) => {},
            _ => return false,
        }
    }
    true
}

/// Whether `id` is a rule of no width that has a height (`\\strut`).
fn is_strut(arena: &AstArena, id: NodeId) -> bool {
    matches!(*arena.node(id), CompactNode::Rule { width, height, lift }
        if width.num == 0 && (height.num > 0 || lift.num < 0))
}

#[cfg(test)]
mod tests;
