use quick_xml::Reader;
use quick_xml::events::Event;
use quick_xml::name::{
    Namespace, NamespaceError, NamespaceResolver, PrefixDeclaration, ResolveResult,
};
use smallvec::SmallVec;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use crate::ast::arena::{AstArena, RuleDashes};
use crate::ast::compact::{CompactExpr, CompactNode, NodeId, NodeSpan, StrId};
use crate::ast::*;
use crate::error::{
    CompactParseResult, Config, Diagnostic, DiagnosticCode, DiagnosticKind, DiagnosticMetadata,
    Error, Format, LocatedError, ParseResult, Result, Strictness,
};
use crate::reader::Reader as MathReader;
use crate::unicode::fonts::{is_lone_greek_capital, italic_greek_capitals};
use crate::unicode::operators::is_ordinary_symbol;
use crate::writer::mathml::{
    Applied, COLORBOX_PADDING, FUNCTION_INTENT, KERN_ATTRIBUTE, LOGICAL_SIZES, SIZE_ATTRIBUTE,
    applied_fast, size_attributes,
};

/// Nodes the parser marks while it reads.
type NodeHashSet = HashSet<NodeId, crate::ast::compact::NodeIdBuildHasher>;

const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

mod content;
mod css;

pub struct MathmlReader;

impl MathReader for MathmlReader {
    fn parse(input: &str, config: &Config) -> Result<ParseResult> {
        Self::parse_compact(input, config).map(|r| r.to_parse_result_trusted())
    }

    fn parse_compact(input: &str, config: &Config) -> Result<CompactParseResult> {
        Self::parse_compact_located(input, config).map_err(LocatedError::into_error)
    }
}

impl MathmlReader {
    /// Internal location-aware parser used by the additive detailed API.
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
        let trimmed = input.trim();
        let source_lead = input.len() - input.trim_start().len();
        if trimmed.is_empty() {
            return Ok(CompactParseResult::new(CompactExpr::new(
                AstArena::new(),
                NodeSpan::EMPTY,
                config.display,
            )));
        }
        let parser_result = MathmlCompactParser::new_with_node_limit(
            trimmed,
            config.display,
            config.max_nodes,
            config.source_ranges,
            source_lead,
        );
        let mut parser = match parser_result {
            Ok(mut p) => {
                p.lenient = config.strictness == Strictness::Lenient;
                p.ignore_color = config.ignore_color;
                p
            },
            Err(e) => {
                if config.strictness == Strictness::Lenient && !is_limit(&e) {
                    return Ok(CompactParseResult::with_diagnostics(
                        CompactExpr::new(AstArena::new(), NodeSpan::EMPTY, config.display),
                        vec![Diagnostic {
                            kind: DiagnosticKind::Warning,
                            message: format!("MathML initialization failed (recovered): {e}"),
                            span: None,
                        }],
                    ));
                }
                return Err(e.into());
            },
        };
        let parsed = parser.parse_root();
        if let Ok(ids) = &parsed {
            parser.stretch_unpaired_brackets();
            if !parser.stretched.is_empty() {
                parser.report_stretches(ids);
            }
        }
        parser.report_suppressed_warnings();
        match parsed {
            Ok(ids) => {
                let display = parser.display.unwrap_or(config.display);
                parser.arena.check_limits()?;
                let roots = parser.arena.push_children(&ids)?;
                parser.arena.clear_node_limit();
                let base_size = parser.base_size.take();
                let mut expr = CompactExpr::new(parser.arena, roots, display);
                expr.drop_unreachable_attrs();
                expr.set_base_size(base_size);
                Ok(CompactParseResult::with_diagnostic_metadata(
                    expr,
                    parser.diagnostics,
                    parser.diagnostic_metadata,
                ))
            },
            Err(e) => {
                // A node/list/arena limit is a resource failure, not a
                // recoverable MathML syntax error. `push_node` records node
                // budget exhaustion while keeping temporary IDs valid, so
                // check it before considering lenient recovery.
                parser.arena.check_limits()?;
                if config.strictness == Strictness::Lenient && !is_limit(&e) {
                    let display = parser.display.unwrap_or(config.display);
                    let span = parser.error_span();
                    let mut diagnostics = parser.diagnostics;
                    diagnostics.push(Diagnostic {
                        kind: DiagnosticKind::Warning,
                        message: format!("MathML parse error (recovered): {e}"),
                        span,
                    });
                    let diagnostic_metadata = parser.diagnostic_metadata;
                    parser.arena.clear_node_limit();
                    let mut expr = CompactExpr::new(parser.arena, NodeSpan::EMPTY, display);
                    expr.drop_unreachable_attrs();
                    Ok(CompactParseResult::with_diagnostic_metadata(
                        expr,
                        diagnostics,
                        diagnostic_metadata,
                    ))
                } else {
                    Err(LocatedError::with_span(
                        e,
                        Some(Format::MathML),
                        parser.error_span(),
                    ))
                }
            },
        }
    }
}

pub(crate) const MAX_PARSE_DEPTH: u32 = 128;

fn is_limit(error: &Error) -> bool {
    matches!(
        error,
        Error::LimitExceeded { .. } | Error::InputTooLarge { .. } | Error::RequestCancelled
    )
}

fn event_error(parent_tag: &str, error: Error) -> Error {
    match error {
        control @ (Error::RequestCancelled
        | Error::LimitExceeded { .. }
        | Error::InputTooLarge { .. }) => control,
        error => Error::MathmlParse {
            message: format!("XML error in <{parent_tag}>: {error}"),
        },
    }
}

/// Cells already have their final compact representation. Row lengths are
/// retained until the widest row determines the amount of rectangular padding.
#[derive(Default)]
struct MathmlTable {
    cells: Vec<NodeId>,
    row_lengths: SmallVec<[usize; 4]>,
    columns: Vec<ColumnAlign>,
    span_padding: Option<NodeId>,
}

#[derive(Clone, Copy)]
enum ScriptChildMode {
    Script,
    Accent,
}

struct MathmlCompactParser<'a> {
    reader: Reader<&'a [u8]>,
    control: Option<crate::RequestControl>,
    namespaces: Option<NamespaceResolver>,
    /// A document rooted at `<math>` with a mistyped namespace is recovered
    /// consistently for elements bound to that same URI.
    assumed_math_namespace: Option<String>,
    /// XML depth of each element that declared a namespace. The resolver
    /// only needs a scope for those elements.
    namespace_scopes: Vec<usize>,
    xml_depth: usize,
    empty_namespace_scope: bool,
    scoped_events: bool,
    source: &'a str,
    arena: AstArena,
    /// Byte offset of the XML event most recently read from the source.
    event_start: usize,
    /// Bytes removed before the trimmed XML fragment.
    source_lead: usize,
    /// Whether to retain source byte ranges for element-backed nodes.
    source_ranges: bool,
    display: Option<DisplayStyle>,
    depth: u32,
    movable_limit_operators: HashMap<NodeId, bool>,
    /// Content rows whose prefix operator can take following operands into its scope.
    prefix_rows: NodeHashSet,
    /// Standard MathML `stretchy` state for operator tokens used as accent scripts.
    wide_accents: NodeHashSet,
    /// Operators given an author's stretch, reported once the formula is read.
    stretched: Vec<NodeId>,
    /// Opening and closing `<mo>` an author made stretchy outside a marked
    /// fence: a pair in one row becomes a fence that grows with its content.
    stretchy_brackets: NodeHashSet,
    /// Non-fatal losses while lowering MathML features that have no compact
    /// AST representation (for example dashed table rules or rule boundaries
    /// beyond the AST's 32-bit masks).
    diagnostics: Vec<Diagnostic>,
    /// Stable records for diagnostics emitted by the presentation reader.
    diagnostic_metadata: Vec<DiagnosticMetadata>,
    style_display: bool,
    /// The authored MathML scriptlevel can exceed TeX's three finite size
    /// levels. Keep the full non-negative level while reading nested
    /// `mstyle` attributes and clamp only when lowering to a StyleSwitch.
    style_level: i64,
    /// The active font variant inherited from an `mstyle`, when one is
    /// present. A multi-letter normal identifier is already upright under
    /// MathML's default rules, so it needs an AST style wrapper only when it
    /// overrides a different inherited variant.
    mathvariant_style: Option<TextStyle>,
    /// The `linethickness` an `mstyle` around sets for its fractions
    /// (MathML 3).
    inherited_linethickness: Option<String>,
    /// Only direct, explicitly fenced operators of a potential fenced row
    /// need to survive until its closing tag. Nested rows use their own slice.
    fence_depth: Option<u32>,
    fence_marks: SmallVec<[(NodeId, FenceRole); 4]>,
    /// The U+2061 just read.
    application: Option<NodeId>,
    /// The row just read from an `mrow` that only marks a function
    /// application (see [`FUNCTION_INTENT`]), whose children a list it is
    /// in takes for its own.
    function_application: Option<NodeId>,
    /// The `arg` names of the first two children of such an `mrow`, while
    /// they are read.
    argument_names: Option<ArgumentNames>,
    /// The function names read from `<mi>`, which has no `movablelimits`.
    named_identifiers: NodeSet,
    /// Text size in force from enclosing `mathsize`, as a multiple of the
    /// normal size: MathML sizes are relative, `SizeScale` is not.
    text_size: f64,
    /// The text size in points inside an element with an absolute `mathsize`,
    /// where every relative one is absolute too.
    text_points: Option<Rational>,
    /// The size of ordinary text, from the `mathsize` of `math`.
    base_size: Option<Rational>,
    /// Set when an operator has a `mathsize`.
    sized_operator: bool,
    /// The spaces an author gave the colon just read, which no class has.
    colon_spaces: Option<(MathLength, MathLength)>,
    /// Set for an element whose `mathsize` is already read.
    size_checked: bool,
    /// Lists whose items all have sizes.
    sized_rows: NodeHashSet,
    /// Whether to recover lengths that are not valid MathML.
    lenient: bool,
    /// Colors are discarded, so what they would lose is not reported.
    ignore_color: bool,
    /// Rows read from an `mstyle` that only sets a size, to be spliced into
    /// the row around them (see [`Self::splice_size_runs`]).
    size_runs: SmallVec<[NodeId; 2]>,
    /// Messages [`Self::style_warning`] reported.
    style_warnings: SmallVec<[usize; 4]>,
    /// Interpretations past [`Self::style_warning`]'s cap, counted by kind.
    suppressed_warnings: Vec<(String, usize)>,
    /// The first element whose body reached EOF without its matching end tag.
    unclosed_element: Option<String>,
    /// Non-whitespace content encountered before a complete `<math>` root.
    leading_document_issue: Option<String>,
    /// Byte position reported by quick-xml for the latest malformed event.
    last_error_position: Option<usize>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum FenceRole {
    #[default]
    Inferred,
    Prefix,
    Infix,
    Postfix,
    LiteralContent,
    Constrained,
}

impl<'a> MathmlCompactParser<'a> {
    #[cfg(test)]
    fn new(input: &'a str, display: DisplayStyle) -> Result<Self> {
        Self::new_with_node_limit(input, display, None, false, 0)
    }

    fn new_with_node_limit(
        input: &'a str,
        display: DisplayStyle,
        max_nodes: Option<usize>,
        source_ranges: bool,
        source_lead: usize,
    ) -> Result<Self> {
        let mut reader = Reader::from_str(input);
        // Keep token text bytes intact so token-level MathML whitespace can be
        // normalized by `read_text_content`. Formatting whitespace between
        // token elements is still ignored by `parse_children` and
        // `collect_remaining`.
        reader.config_mut().trim_text(false);
        // About one node per 12 input bytes, and one child list entry per 8,
        // which also holds the lists normalization writes. Across the MathML
        // corpora neither then grows, but for a few child lists. Past a fixed
        // ceiling, a long input reserves one node and one child entry per 15
        // bytes, as much as it always did.
        let eager = AstArena::EAGER_RESERVE_NODES;
        let est_nodes = (input.len() / 12 + 8).min(eager).max(input.len() / 15 + 4);
        let est_children = (input.len() / 8 + 8)
            .min(eager * 2)
            .max(input.len() / 15 + 4);
        Ok(Self {
            reader,
            control: crate::error::active_request_control(),
            namespaces: None,
            assumed_math_namespace: None,
            namespace_scopes: Vec::new(),
            xml_depth: 0,
            empty_namespace_scope: false,
            scoped_events: false,
            source: input,
            arena: AstArena::with_capacity_and_node_limit(
                est_nodes,
                est_children,
                input.len() / 4,
                max_nodes,
            ),
            event_start: 0,
            source_lead,
            source_ranges,
            display: None,
            depth: 0,
            movable_limit_operators: HashMap::new(),
            prefix_rows: NodeHashSet::default(),
            wide_accents: NodeHashSet::default(),
            stretched: Vec::new(),
            stretchy_brackets: NodeHashSet::default(),
            diagnostics: Vec::new(),
            diagnostic_metadata: Vec::new(),
            style_display: display == DisplayStyle::Block,
            style_level: 0,
            mathvariant_style: None,
            inherited_linethickness: None,
            fence_depth: None,
            fence_marks: SmallVec::new(),
            application: None,
            function_application: None,
            argument_names: None,
            named_identifiers: NodeSet::default(),
            text_size: 1.0,
            text_points: None,
            base_size: None,
            sized_operator: false,
            colon_spaces: None,
            size_checked: false,
            sized_rows: NodeHashSet::default(),
            lenient: false,
            ignore_color: false,
            size_runs: SmallVec::new(),
            style_warnings: SmallVec::new(),
            suppressed_warnings: Vec::new(),
            unclosed_element: None,
            leading_document_issue: None,
            last_error_position: None,
        })
    }

    fn parse_root(&mut self) -> Result<SmallVec<[NodeId; 8]>> {
        let (element, empty) = loop {
            self.checkpoint()?;
            match self.reader_read_event() {
                Ok(Event::Start(e)) => break (e, false),
                Ok(Event::Empty(e)) => break (e, true),
                Ok(Event::Eof) => {
                    if self.leading_document_issue.is_some() {
                        self.finish_document("math")?;
                    }
                    return Ok(SmallVec::new());
                },
                Ok(Event::CData(_)) => {
                    self.leading_document_issue.get_or_insert_with(|| {
                        "MathML CDATA appeared outside the root element".into()
                    });
                },
                Ok(Event::Text(text)) if !text.as_ref().trim().is_empty() => {
                    self.leading_document_issue.get_or_insert_with(|| {
                        "MathML character data appeared before the root element".into()
                    });
                },
                Ok(Event::GeneralRef(reference))
                    if !crate::unicode::resolve_entity(reference.as_ref())
                        .is_some_and(|text| text.trim().is_empty()) =>
                {
                    self.leading_document_issue.get_or_insert_with(|| {
                        "MathML character data appeared before the root element".into()
                    });
                },
                Ok(_) => continue,
                Err(e) => return Err(event_error("math", e)),
            }
        };
        // Most documents declare just the MathML namespace on the root.
        // Only pay for tracking XML scopes when the rest of the fragment
        // can actually contain another declaration or a qualified name.
        // The slice reader has just consumed a complete tag. Its remaining
        // input is a UTF-8 suffix, even when it stripped a leading BOM.
        let consumed = self.source.len() - self.reader.get_ref().len();
        use nom::FindSubstring;
        let rest = &self.source[consumed..];
        self.scoped_events = element.name().prefix().is_some()
            || rest.as_bytes().find_substring("xmlns").is_some()
            || has_prefixed_element(rest);
        // An unprefixed fragment with only the ordinary MathML default needs
        // no resolver. Check every binding so invalid declarations still go
        // through the usual validation and recovery.
        if self.scoped_events
            || (element.attributes_raw().contains("xmlns")
                && element
                    .attributes()
                    .with_checks(false)
                    .flatten()
                    .any(|attr| match attr.key.as_namespace_binding() {
                        Some(PrefixDeclaration::Default) => attr.value != MATHML_NS,
                        Some(PrefixDeclaration::Named(_)) => true,
                        None => false,
                    }))
        {
            self.enter_xml_element(&element, empty)?;
        }
        if !self.scoped_events
            && let Some(resolver) = &self.namespaces
        {
            self.scoped_events = matches!(resolver.resolve_prefix(None, true),
                ResolveResult::Bound(Namespace(uri)) if uri != MATHML_NS);
        }
        let name = element.local_name().into_inner();
        if self.scoped_events
            && let Some(mut nodes) = self.foreign_fragment(&element, empty, true)?
        {
            nodes.extend(self.collect_remaining()?);
            self.finish_document(name)?;
            return Ok(nodes);
        }
        if name == "math" {
            let mut size = None;
            for attr in element.attributes().flatten() {
                if attr.key.as_ref() == "display" {
                    self.display = Some(if attr.value.as_ref() == "block" {
                        DisplayStyle::Block
                    } else {
                        DisplayStyle::Inline
                    });
                } else if attr.key.as_ref() == "cdgroup" {
                    self.style_warning(format!(
                        "MathML cdgroup {:?} is not resolved; standard Content dictionaries were assumed",
                        attr_text(attr.value)
                    ));
                } else if attr.key.as_ref() == "mathsize" {
                    let value = attr_text(attr.value);
                    if let Some(points) = length_points(&value).filter(|points| points.num > 0) {
                        self.base_size = Some(points);
                    } else {
                        size = self.mathsize_scale(&value);
                    }
                }
            }
            if let Some(display) = self.display {
                self.style_display = display == DisplayStyle::Block;
            }
            let nodes = if empty {
                SmallVec::new()
            } else {
                if let Some((_, text_size)) = size {
                    self.text_size = text_size;
                }
                let mut nodes = self.parse_children("math")?;
                if let Some((Some(scale), _)) = size {
                    nodes.insert(0, self.arena.push_node(CompactNode::SizeScale(scale)));
                }
                nodes
            };
            self.finish_document("math")?;
            if nodes.is_empty() && self.assumed_math_namespace.is_some() && !self.lenient {
                return Err(Error::MathmlParse {
                    message: "empty <math> in an unrecognized namespace".into(),
                });
            }
            return Ok(nodes);
        }
        let id = if empty {
            self.parse_empty_element(name, &element)?
        } else {
            self.parse_element_by_name(name, &element)?
        };
        let mut nodes = smallvec::smallvec![id];
        if !self.scoped_events {
            self.namespaces = None;
        }
        nodes.extend(self.collect_remaining()?);
        self.finish_document(name)?;
        Ok(nodes)
    }

    /// Enforce complete `<math>` documents while retaining the existing
    /// fragment behavior for inputs whose first root is a presentation token.
    fn finish_document(&mut self, root_tag: &str) -> Result<()> {
        if root_tag == "math"
            && let Some(message) = self.leading_document_issue.take()
        {
            if !self.lenient {
                return Err(Error::MathmlParse { message });
            }
            self.push_diagnostic(
                Diagnostic {
                    kind: DiagnosticKind::Warning,
                    message: format!("{message}; recovered as a MathML fragment"),
                    span: None,
                },
                DiagnosticCode::ReaderRecovery,
            );
        }
        if let Some(tag) = self.unclosed_element.take() {
            let message = format!("MathML element <{tag}> is not closed");
            if !self.lenient {
                return Err(Error::MathmlParse { message });
            }
            self.push_diagnostic(
                Diagnostic {
                    kind: DiagnosticKind::Warning,
                    message: format!("{message}; recovered at end of input"),
                    span: None,
                },
                DiagnosticCode::ReaderRecovery,
            );
        }
        if root_tag != "math" {
            return Ok(());
        }
        loop {
            let event = self.fragment_event()?;
            let trailing = match event {
                Event::Eof => return Ok(()),
                Event::Start(element) => Some(format!(
                    "MathML document has a second root element <{}>",
                    element.local_name().into_inner()
                )),
                Event::Empty(element) => Some(format!(
                    "MathML document has a second root element <{} />",
                    element.local_name().into_inner()
                )),
                Event::End(element) => Some(format!(
                    "MathML document has an unexpected closing element </{}>",
                    element.local_name().into_inner()
                )),
                Event::CData(_) => Some("MathML CDATA appeared outside the root element".into()),
                Event::Decl(_) => Some("XML declaration appeared after the MathML root".into()),
                Event::DocType(_) => Some("DOCTYPE appeared after the MathML root".into()),
                Event::Comment(_) | Event::PI(_) => None,
                event => character_data(event)
                    .filter(|text| !text.trim().is_empty())
                    .map(|_| "MathML document has trailing character data".to_owned()),
            };
            let Some(message) = trailing else { continue };
            if !self.lenient {
                return Err(Error::MathmlParse { message });
            }
            self.push_diagnostic(
                Diagnostic {
                    kind: DiagnosticKind::Warning,
                    message: format!("{message}; trailing input was ignored"),
                    span: None,
                },
                DiagnosticCode::ReaderRecovery,
            );
            return Ok(());
        }
    }

    fn note_unclosed(&mut self, tag: &str) {
        if self.unclosed_element.is_none() {
            self.unclosed_element = Some(tag.to_owned());
        }
    }

    fn fenced_content(&mut self, children: &[NodeId], separators: &str) -> Result<NodeSpan> {
        // MathML 3 §3.3.8.2 ignores XML whitespace and repeats the last
        // separator. Only the gaps between actual arguments need decoding.
        if children.len() < 2 {
            return self.arena.push_children(children);
        }
        let mut separators = separators
            .chars()
            .filter(|c| !matches!(c, ' ' | '\t' | '\n' | '\r'));
        let Some(first) = separators.next() else {
            return self.arena.push_children(children);
        };
        if children.len() > AstArena::MAX_CHILDREN.div_ceil(2) {
            return Err(table_length_error());
        }
        let mut expanded = SmallVec::<[NodeId; 8]>::with_capacity(2 * children.len() - 1);
        let mut separator = first;
        expanded.push(children[0]);
        for (index, &child) in children[1..].iter().enumerate() {
            if index > 0 {
                separator = separators.next().unwrap_or(separator);
            }
            let text = self.arena.push_str(separator.encode_utf8(&mut [0; 4]));
            let punctuation = self
                .arena
                .push_node(CompactNode::Symbol(SymbolKind::Punctuation, text));
            self.arena.check_limits()?;
            expanded.extend([punctuation, child]);
        }
        self.arena.push_children(&expanded)
    }

    fn fragment_event(&mut self) -> Result<Event<'a>> {
        if self.scoped_events {
            self.read_scoped_xml_event()
        } else {
            self.read_xml_event()
        }
    }

    fn foreign_fragment(
        &mut self,
        element: &quick_xml::events::BytesStart<'_>,
        empty: bool,
        root: bool,
    ) -> Result<Option<SmallVec<[NodeId; 8]>>> {
        let name = element.local_name().into_inner();
        let binding = self
            .namespaces
            .as_ref()
            .map(|ns| ns.resolve_element(element.name()).0);
        match binding {
            Some(ResolveResult::Bound(Namespace(uri))) if uri != MATHML_NS => {
                if root && name == "math" {
                    self.assumed_math_namespace = Some(uri.to_owned());
                    self.style_warning(format!(
                        "root <math> uses namespace {uri:?}; it was interpreted as MathML"
                    ));
                } else {
                    return self.read_host_content(name, empty, false).map(Some);
                }
            },
            Some(ResolveResult::Unbound) | None
                if self.scoped_events
                    && matches!(name, "html" | "svg")
                    && element.name().prefix().is_none() =>
            {
                return self.read_host_content(name, empty, true).map(Some);
            },
            _ => {
                if !self.is_mathml_element(element, false)? {
                    if !empty {
                        self.skip_foreign_element(name)?;
                    }
                    return Ok(Some(SmallVec::new()));
                }
            },
        }
        Ok(None)
    }

    fn collect_remaining(&mut self) -> Result<SmallVec<[NodeId; 8]>> {
        let mut nodes: SmallVec<[NodeId; 8]> = SmallVec::new();
        loop {
            let event = self.fragment_event()?;
            let empty = matches!(event, Event::Empty(_));
            match event {
                Event::Start(e) | Event::Empty(e) => {
                    let name = e.local_name().into_inner();
                    if self.scoped_events
                        && let Some(embedded) = self.foreign_fragment(&e, empty, false)?
                    {
                        nodes.extend(embedded);
                    } else if empty {
                        nodes.push(self.parse_empty_element(name, &e)?);
                    } else {
                        nodes.push(self.parse_element_by_name(name, &e)?);
                    }
                },
                Event::Eof | Event::End(_) => break,
                event => {
                    let Some(text) = character_data(event) else {
                        continue;
                    };
                    if !text.trim().is_empty() {
                        nodes.push(self.classify_text_compact(&text));
                    }
                },
            }
        }
        Ok(nodes)
    }

    /// Read host markup iteratively. A MathML island must declare its
    /// namespace in a foreign host. Keep surrounding character data in order,
    /// as for a fragment inside an unqualified wrapper.
    fn read_host_content(
        &mut self,
        root: &str,
        empty: bool,
        unqualified: bool,
    ) -> Result<SmallVec<[NodeId; 8]>> {
        let mut nodes = SmallVec::new();
        if empty {
            return Ok(nodes);
        }
        let depth = self.xml_depth;
        loop {
            let event = self.read_scoped_xml_event()?;
            let empty = matches!(event, Event::Empty(_));
            match event {
                Event::Start(e) | Event::Empty(e) => {
                    let (ns, name) = self
                        .namespaces
                        .get_or_insert_with(Default::default)
                        .resolve_element(e.name());
                    match ns {
                        ResolveResult::Bound(Namespace(MATHML_NS)) | ResolveResult::Unbound
                            if name.into_inner() == "math"
                                && !empty
                                && (unqualified || matches!(ns, ResolveResult::Bound(_))) =>
                        {
                            nodes.push(self.parse_element_by_name("math", &e)?);
                        },
                        ResolveResult::Unknown(_) => {
                            self.is_mathml_element(&e, true)?;
                            if !empty {
                                self.skip_foreign_element(name.into_inner())?;
                            }
                        },
                        _ => {},
                    }
                },
                Event::End(_) if self.xml_depth < depth => break,
                Event::Eof => {
                    self.note_unclosed(root);
                    break;
                },
                event => {
                    if let Some(text) = character_data(event)
                        && !text.trim().is_empty()
                    {
                        nodes.push(self.classify_text_compact(&text));
                    }
                },
            }
        }
        Ok(nodes)
    }

    fn parse_children(&mut self, parent_tag: &str) -> Result<SmallVec<[NodeId; 8]>> {
        self.read_children(parent_tag, false)
            .map(|(children, _)| children)
    }

    /// Recover explicitly marked delimiters of a single MathML row. Interior
    /// brackets may belong to separate pairs; a prefix or postfix vertical
    /// bar inside parentheses is an ordinary child rather than a middle.
    fn recover_fenced_row(
        &mut self,
        children: &mut [NodeId],
        start: usize,
        runs_start: usize,
    ) -> Option<NodeId> {
        let [(first, open_role), interior @ .., (last, close_role)] = &self.fence_marks[start..]
        else {
            return None;
        };
        if children.first() != Some(first)
            || children.last() != Some(last)
            || !matches!(open_role, FenceRole::Inferred | FenceRole::Prefix)
            || !matches!(close_role, FenceRole::Inferred | FenceRole::Postfix)
        {
            return None;
        }
        let open = self.fence_delimiter(*first)?;
        let close = self.fence_delimiter(*last)?;
        let pair = (self.arena.str_val(open), self.arena.str_val(close));
        let explicit = matches!(
            (open_role, close_role),
            (FenceRole::Prefix, FenceRole::Postfix)
        );
        let bars = matches!(pair, ("|", "|") | ("‖", "‖"));
        let natural_close = crate::unicode::operators::closing_fence(pair.0);
        if !bars
            && natural_close != Some(pair.1)
            && !(explicit && known_fence_endpoint(pair.0) && known_fence_endpoint(pair.1))
        {
            return None;
        }

        let mut marks = interior.iter().copied().peekable();
        let mut middles = SmallVec::<[(usize, StrId); 2]>::new();
        let mut inner_pairs = SmallVec::<[&'static str; 2]>::new();
        let end = children.len() - 1;
        let content = &mut children[1..end];
        for (i, &id) in content.iter().enumerate() {
            let Some((_, role)) = marks.next_if(|(mark, _)| *mark == id) else {
                // A literal closing delimiter can finish the first of two
                // adjacent pairs even when only the outermost operators have
                // attributes. Do not join those pairs into one fence.
                let run = match *self.arena.node(id) {
                    CompactNode::Row(span) if self.size_runs[runs_start..].contains(&id) => {
                        self.arena.children(span)
                    },
                    _ => std::slice::from_ref(&id),
                };
                for &id in run {
                    if marks
                        .next_if(|&(mark, role)| mark == id && role == FenceRole::LiteralContent)
                        .is_some()
                    {
                        continue;
                    }
                    let Some(sid) = self.fence_delimiter(id) else {
                        continue;
                    };
                    let glyph = self.arena.str_val(sid);
                    if let Some(partner) = crate::unicode::operators::closing_fence(glyph) {
                        inner_pairs.push(partner);
                    } else if inner_pairs.last() == Some(&glyph) {
                        inner_pairs.pop();
                    } else if (!glyph.is_empty() && glyph == pair.1) || natural_close == Some(glyph)
                    {
                        return None;
                    }
                }
                continue;
            };
            // This marked operator is part of the content, even when its
            // glyph is identical to the enclosing closing delimiter.
            if role == FenceRole::LiteralContent {
                continue;
            }
            let sid = self.fence_delimiter(id)?;
            let glyph = self.arena.str_val(sid);
            if (role == FenceRole::Infix && writable_middle(glyph))
                || (role == FenceRole::Inferred
                    && matches!(glyph, "" | "|" | "‖" | "∣" | "∥" | "/"))
            {
                middles.push((i, sid));
            } else if bars
                || !matches!(role, FenceRole::Prefix | FenceRole::Postfix)
                || !matches!(glyph, "|" | "‖" | "∣" | "∥")
            {
                return None;
            }
        }
        if !inner_pairs.is_empty() {
            return None;
        }
        if bars && middles.is_empty() && !explicit {
            return None;
        }
        for (i, sid) in middles {
            content[i] = self.arena.push_node(CompactNode::Middle(sid));
        }
        let content = if self.size_runs.len() > runs_start {
            let mut content = SmallVec::from_slice(content);
            self.splice_size_runs(&mut content, runs_start);
            self.arena.push_children_deferred(&content)
        } else {
            self.arena.push_children_deferred(content)
        };
        Some(self.arena.push_node(CompactNode::Fenced {
            open,
            close,
            content,
        }))
    }

    /// Make each pair of brackets an author marked `stretchy="true"` in a
    /// row a fence around what is between them, as `\left(…\right)` is: a
    /// bare TeX bracket keeps its size. One without a partner is reported.
    #[cold]
    /// What a child read in a list of children means to the function before
    /// it: a row that makes a name and its U+2061 one argument, or the
    /// U+2061 that applies it. Out of line, as the loop that reads children
    /// is on the stack once for every level of nesting.
    #[inline(never)]
    fn applied_child(&mut self, parent_tag: &str, nodes: &[NodeId], id: NodeId) -> NodeId {
        let id = if self.named_identifiers.is_empty() || is_list(parent_tag) {
            id
        } else {
            self.function_argument(id)
        };
        if self.application.take() == Some(id)
            && is_list(parent_tag)
            && let Some(&function) = nodes.last()
        {
            self.mark_applied_function(function, true);
        }
        id
    }

    /// Pair the stretchy brackets of a finished list into fences, and drop a
    /// trailing U+2061 that nothing is applied to (KaTeX's `\sin^2` has it
    /// within the base): it only says that its name is a function's.
    #[inline(never)]
    fn finish_list(&mut self, nodes: &mut SmallVec<[NodeId; 8]>) {
        if !self.stretchy_brackets.is_empty() {
            self.fence_stretchy_brackets(nodes);
        }
        if let [.., function, sign] = nodes[..]
            && matches!(*self.arena.node(sign), CompactNode::Symbol(_, sid)
                if self.arena.str_val(sid) == "\u{2061}")
            && self.is_function(function)
        {
            nodes.pop();
        }
    }

    fn fence_stretchy_brackets(&mut self, nodes: &mut SmallVec<[NodeId; 8]>) {
        if !nodes.iter().any(|id| self.stretchy_brackets.contains(id)) {
            return;
        }
        let mut out: SmallVec<[NodeId; 8]> = SmallVec::with_capacity(nodes.len());
        // Open brackets and where their content starts in `out`.
        let mut opens: SmallVec<[(NodeId, usize); 2]> = SmallVec::new();
        for &id in nodes.iter() {
            if !self.stretchy_brackets.remove(&id) {
                out.push(id);
                continue;
            }
            let kind = match *self.arena.node(id) {
                CompactNode::Symbol(kind, _) => kind,
                _ => SymbolKind::Ordinary,
            };
            if kind == SymbolKind::Open {
                opens.push((id, out.len() + 1));
                out.push(id);
            } else if let Some((open, from)) = opens.pop() {
                let (Some(open_sid), Some(close_sid)) =
                    (self.fence_delimiter(open), self.fence_delimiter(id))
                else {
                    out.push(id);
                    continue;
                };
                let content = self.arena.push_children_deferred(&out[from..]);
                out.truncate(from - 1);
                out.push(self.arena.push_node(CompactNode::Fenced {
                    open: open_sid,
                    close: close_sid,
                    content,
                }));
            } else {
                self.stretch(id);
                out.push(id);
            }
        }
        for (open, _) in opens {
            self.stretch(open);
        }
        *nodes = out;
    }

    /// An operator an author made stretchy that no fence draws: it keeps
    /// the stretch as an attribute, which MathML writes back; elsewhere it
    /// has its natural size, which is reported once the formula is read, if
    /// it is still a part of it (a wide accent is not: its node draws it).
    #[cold]
    fn stretch(&mut self, id: NodeId) {
        if matches!(
            *self.arena.node(id),
            CompactNode::Symbol(..) | CompactNode::Identifier(_)
        ) {
            self.arena.add_attrs_trusted(id, &NodeAttrs::stretched());
            self.stretched.push(id);
        }
    }

    /// Report the stretched operators that the formula holds.
    #[cold]
    #[inline(never)]
    fn report_stretches(&mut self, roots: &[NodeId]) {
        use crate::ast::visit::trusted::{CompactVisitor, walk_compact_node};
        struct Reach {
            stretched: NodeSet,
            left: usize,
            found: Vec<NodeId>,
            depth: usize,
        }
        impl CompactVisitor for Reach {
            fn visit_node(&mut self, arena: &AstArena, id: NodeId) {
                // All found: the rest of the formula need not be walked.
                if self.left == 0 {
                    return;
                }
                if self.stretched.remove(id) {
                    self.found.push(id);
                    self.left -= 1;
                }
                // Past the depth any writer takes, a node is not written.
                if self.depth < crate::ast::MAX_AST_DEPTH {
                    self.depth += 1;
                    walk_compact_node(self, arena, id);
                    self.depth -= 1;
                }
            }
        }
        let mut stretched = NodeSet::default();
        let mut left = 0;
        for id in std::mem::take(&mut self.stretched) {
            if !stretched.contains(id) {
                stretched.insert(id);
                left += 1;
            }
        }
        let mut reach = Reach {
            stretched,
            left,
            found: Vec::new(),
            depth: 0,
        };
        for &root in roots {
            reach.visit_node(&self.arena, root);
        }
        let mut found = reach.found;
        found.sort_unstable_by_key(|id| id.index());
        for id in found {
            let mut buf = [0; 4];
            let glyph = match *self.arena.node(id) {
                CompactNode::Symbol(_, sid) | CompactNode::Identifier(sid) => {
                    self.arena.str_val(sid)
                },
                CompactNode::Nary { op, .. } => op.encode_utf8(&mut buf),
                _ => continue,
            };
            let mut message = String::with_capacity(96);
            message.push_str("mo stretchy=\"true\" on \"");
            message.push_str(glyph);
            message.push_str("\" is kept only in MathML; elsewhere it keeps its natural size");
            self.style_warning(message);
        }
    }

    /// Brackets made stretchy that were not in a list, as the base of a
    /// script: no fence pairs them.
    fn stretch_unpaired_brackets(&mut self) {
        let mut left: Vec<NodeId> = self.stretchy_brackets.drain().collect();
        left.sort_unstable_by_key(|id| id.index());
        for id in left {
            self.stretch(id);
        }
    }

    fn fence_delimiter(&self, id: NodeId) -> Option<StrId> {
        match *self.arena.node(id) {
            CompactNode::Symbol(_, sid) => Some(sid),
            _ => None,
        }
    }

    /// A sole mstyle child can set an enclosure's body to text size. Record its
    /// actual presentation attributes independently of the child's font variant.
    fn read_children(
        &mut self,
        parent_tag: &str,
        inspect_style: bool,
    ) -> Result<(SmallVec<[NodeId; 8]>, bool)> {
        self.read_children_bounded(parent_tag, inspect_style, AstArena::MAX_CHILDREN)
    }

    fn read_children_bounded(
        &mut self,
        parent_tag: &str,
        inspect_style: bool,
        max_children: usize,
    ) -> Result<(SmallVec<[NodeId; 8]>, bool)> {
        self.read_children_with_script_modes_bounded(parent_tag, inspect_style, None, max_children)
    }

    /// Read children while optionally suppressing the automatic script-style
    /// transition for selected positional children. Accents are laid out in
    /// the base style, while ordinary under/over scripts use one smaller
    /// style. Keeping this policy at the child reader boundary also preserves
    /// nested `mstyle` relative levels.
    fn read_children_with_script_modes(
        &mut self,
        parent_tag: &str,
        inspect_style: bool,
        script_modes: Option<&[ScriptChildMode]>,
    ) -> Result<(SmallVec<[NodeId; 8]>, bool)> {
        self.read_children_with_script_modes_bounded(
            parent_tag,
            inspect_style,
            script_modes,
            AstArena::MAX_CHILDREN,
        )
    }

    /// Note the `arg` of a child of an `mrow` that may mark a function
    /// application, if the child is one of its own.
    #[cold]
    #[inline(never)]
    fn see_argument_name(&mut self, index: usize, start: &quick_xml::events::BytesStart<'_>) {
        if let Some(names) = &mut self.argument_names
            && names.depth == self.depth
        {
            names.see(index, start);
        }
    }

    fn read_children_with_script_modes_bounded(
        &mut self,
        parent_tag: &str,
        inspect_style: bool,
        script_modes: Option<&[ScriptChildMode]>,
        max_children: usize,
    ) -> Result<(SmallVec<[NodeId; 8]>, bool)> {
        let max_children = max_children.min(AstArena::MAX_CHILDREN);
        let in_semantics = parent_tag == "semantics";
        let mut body_in_text_style = false;
        let runs_start = self.size_runs.len();
        self.bump_depth(parent_tag)?;
        let mut nodes: SmallVec<[NodeId; 8]> = SmallVec::new();
        loop {
            self.checkpoint()?;
            let event = self
                .child_event(parent_tag)
                .map_err(|e| event_error(parent_tag, e))?;
            if nodes.len() >= max_children {
                if self.at_child_list_end(parent_tag, event)? {
                    break;
                }
                continue;
            }
            let empty = matches!(event, Event::Empty(_));
            match event {
                Event::Start(e) | Event::Empty(e) => {
                    if self.argument_names.is_some() {
                        self.see_argument_name(nodes.len(), &e);
                    }
                    let name = self.local_name(e.name());
                    let child_style = script_modes
                        .and_then(|modes| modes.get(nodes.len()).copied())
                        .unwrap_or(ScriptChildMode::Script);
                    let previous = match child_style {
                        ScriptChildMode::Script => {
                            self.enter_script_child_style(parent_tag, nodes.len())
                        },
                        ScriptChildMode::Accent => {
                            self.enter_accent_child_style(parent_tag, nodes.len())
                        },
                    };
                    let text_sized = inspect_style
                        && nodes.is_empty()
                        && name == "mstyle"
                        && has_explicit_text_size(&e);
                    body_in_text_style |= text_sized;
                    // One `?` for the four: each is a copy of the result in
                    // this frame, which every nested element keeps.
                    let id = if text_sized && !empty {
                        self.parse_mstyle(&e, true)
                    } else if in_semantics {
                        self.content_child(name, &e, empty)
                    } else if empty {
                        self.parse_empty_element(name, &e)
                    } else {
                        self.parse_element_by_name(name, &e)
                    }?;
                    self.restore_style(previous);
                    let id = if empty
                        || self.named_identifiers.is_empty() && self.application.is_none()
                    {
                        id
                    } else {
                        self.applied_child(parent_tag, &nodes, id)
                    };
                    if self.function_application.is_some()
                        && self.function_application.take() == Some(id)
                        && is_list(parent_tag)
                        && nodes.len() + 2 <= max_children
                        && let CompactNode::Row(span) = *self.arena.node(id)
                    {
                        nodes.extend_from_slice(self.arena.children(span));
                        continue;
                    }
                    nodes.push(id);
                },
                Event::End(e) => {
                    if self.local_name(e.name()) == parent_tag {
                        break;
                    }
                },
                Event::Eof => {
                    self.note_unclosed(parent_tag);
                    break;
                },
                event => {
                    let Some(text) = character_data(event) else {
                        continue;
                    };
                    if !text.trim().is_empty() {
                        nodes.push(self.classify_text_compact(&text));
                    }
                },
            }
        }
        self.depth -= 1;
        if is_list(parent_tag) && nodes.len() > 1 {
            self.finish_list(&mut nodes);
        }
        // The runs of an `mrow` are opened once its fences are known.
        if self.size_runs.len() > runs_start && parent_tag != "mrow" {
            if is_list(parent_tag) {
                self.splice_size_runs(&mut nodes, runs_start);
            }
            self.size_runs.truncate(runs_start);
        }
        let sized = body_in_text_style && nodes.len() == 1;
        // A sole text-sized body is represented by the enclosure itself. With
        // siblings the style belongs only to the first child.
        if body_in_text_style && !sized && !self.is_empty_style_subtree(nodes[0]) {
            let marker = self.arena.push_node(CompactNode::StyleSwitch(1));
            nodes[0] = self.flatten_ids(&[marker, nodes[0]]);
        }
        Ok((nodes, sized))
    }

    /// After the child limit, skip ignorable events until the parent ends.
    #[cold]
    fn at_child_list_end(&mut self, parent_tag: &str, event: Event<'_>) -> Result<bool> {
        match event {
            Event::Start(_) | Event::Empty(_) => Err(table_length_error()),
            Event::Text(text) if !text.as_ref().trim().is_empty() => Err(table_length_error()),
            Event::CData(text) if !text.as_ref().trim().is_empty() => Err(table_length_error()),
            Event::GeneralRef(reference)
                if !crate::unicode::resolve_entity(reference.as_ref())
                    .is_some_and(|text| text.trim().is_empty()) =>
            {
                Err(table_length_error())
            },
            Event::End(e) => Ok(e.local_name().into_inner() == parent_tag),
            Event::Eof => {
                self.note_unclosed(parent_tag);
                Ok(true)
            },
            _ => Ok(false),
        }
    }

    fn parse_child_id(&mut self, parent_tag: &str) -> Result<NodeId> {
        let children = self.parse_children(parent_tag)?;
        Ok(self.flatten_ids(&children))
    }

    fn enter_script_child_style(
        &mut self,
        parent_tag: &str,
        child_index: usize,
    ) -> Option<(bool, i64)> {
        let level_delta = match parent_tag {
            // MathML's fraction rule sets displaystyle to false. It only
            // increments scriptlevel when the incoming style is already
            // compact, so display fractions use text size and compact ones
            // move one level deeper.
            "mfrac" if child_index < 2 => Some(if self.style_display { 0 } else { 1 }),
            // A root index is two script levels below its base.
            "mroot" if child_index == 1 => Some(2),
            // Script and limit schemata compact every child after the base.
            "msub" | "msup" | "msubsup" | "munder" | "mover" | "munderover" if child_index > 0 => {
                Some(1)
            },
            // Each post- or pre-script pair in `mmultiscripts` is rendered at
            // the compact script level. The parser applies this transition
            // around every child after the base, including both sides of the
            // `mprescripts` marker.
            "mmultiscripts" if child_index > 0 => Some(1),
            _ => None,
        }?;
        let previous = (self.style_display, self.style_level);
        self.style_display = false;
        self.style_level = self.style_level.saturating_add(level_delta);
        Some(previous)
    }

    /// Accents switch to compact displaystyle but keep the inherited
    /// scriptlevel. MathML Core applies this displaystyle change even when an
    /// accent attribute suppresses the size reduction.
    fn enter_accent_child_style(
        &mut self,
        parent_tag: &str,
        child_index: usize,
    ) -> Option<(bool, i64)> {
        if !matches!(parent_tag, "munder" | "mover" | "munderover") || child_index == 0 {
            return None;
        }
        let previous = (self.style_display, self.style_level);
        self.style_display = false;
        Some(previous)
    }

    fn restore_style(&mut self, previous: Option<(bool, i64)>) {
        if let Some((display, level)) = previous {
            self.style_display = display;
            self.style_level = level;
        }
    }

    /// Read the next XML event, mapping reader errors to our error type.
    /// Shared by the Content MathML lowering in the `content` submodule.
    fn reader_read_event(&mut self) -> Result<Event<'a>> {
        self.child_event("")
    }

    fn child_event(&mut self, parent_tag: &str) -> Result<Event<'a>> {
        if self.scoped_events {
            self.read_scoped_event(parent_tag)
        } else {
            self.read_xml_event()
        }
    }

    fn local_name<'n>(&self, name: quick_xml::name::QName<'n>) -> &'n str {
        if self.scoped_events {
            name.local_name().into_inner()
        } else {
            name.into_inner()
        }
    }

    #[inline]
    fn checkpoint(&self) -> Result<()> {
        if let Some(control) = &self.control {
            control.checkpoint(1)?;
        }
        self.arena.check_limits()
    }

    fn read_xml_event(&mut self) -> Result<Event<'a>> {
        self.checkpoint()?;
        self.event_start = self.reader.buffer_position() as usize;
        self.last_error_position = Some(self.event_start);
        self.reader.read_event().map_err(|e| {
            self.last_error_position = Some(self.reader.error_position() as usize);
            Error::MathmlParse {
                message: format!("XML error: {}", crate::error::with_causes(&e)),
            }
        })
    }

    #[inline(never)]
    fn read_scoped_event(&mut self, parent_tag: &str) -> Result<Event<'a>> {
        loop {
            let event = self.read_scoped_xml_event()?;
            match &event {
                Event::Start(e) if !self.is_mathml_element(e, false)? => {
                    let start = self.event_start;
                    self.skip_foreign_element(e.local_name().into_inner())?;
                    self.event_start = start;
                },
                Event::Empty(e) if !self.is_mathml_element(e, false)? => {},
                _ => return Ok(event),
            }
            // These elements address children by index. A foreign element
            // consumes exactly one position, regardless of its subtree.
            if matches!(
                parent_tag,
                "mfrac"
                    | "mroot"
                    | "msub"
                    | "msup"
                    | "msubsup"
                    | "munder"
                    | "mover"
                    | "munderover"
                    | "mmultiscripts"
                    | "mfenced"
                    | "maction"
                    | "semantics"
                    | "apply"
                    | "bind"
                    | "interval"
                    | "piece"
            ) {
                return Ok(Event::Empty(quick_xml::events::BytesStart::new("mrow")));
            }
        }
    }

    /// Consume a foreign subtree without interpreting its contents.
    fn skip_foreign_element(&mut self, name: &str) -> Result<()> {
        let depth = self.xml_depth;
        loop {
            match self.read_scoped_xml_event()? {
                Event::End(_) if self.xml_depth < depth => return Ok(()),
                Event::Start(e) | Event::Empty(e) if e.name().prefix().is_some() => {
                    self.is_mathml_element(&e, true)?;
                },
                Event::Eof => {
                    self.note_unclosed(name);
                    return Ok(());
                },
                _ => {},
            }
        }
    }

    fn is_mathml_element(
        &mut self,
        element: &quick_xml::events::BytesStart<'_>,
        inside_foreign: bool,
    ) -> Result<bool> {
        let name = element.name();
        if self.namespaces.is_none() && name.prefix().is_none() {
            return Ok(true);
        }
        let resolver = self.namespaces.get_or_insert_with(Default::default);
        let message = match resolver.resolve_element(name).0 {
            ResolveResult::Unbound | ResolveResult::Bound(Namespace(MATHML_NS)) => {
                return Ok(true);
            },
            ResolveResult::Bound(Namespace(uri))
                if self.assumed_math_namespace.as_deref() == Some(uri) =>
            {
                return Ok(true);
            },
            ResolveResult::Bound(_) if inside_foreign => return Ok(false),
            ResolveResult::Bound(Namespace(uri)) => format!(
                "element <{}> belongs to namespace {uri:?}",
                name.into_inner()
            ),
            ResolveResult::Unknown(prefix) => {
                let message = format!(
                    "element <{}> has undeclared prefix {prefix:?}",
                    name.into_inner()
                );
                if !self.lenient {
                    return Err(Error::MathmlParse { message });
                }
                message
            },
        };
        self.style_warning(format!("{message}; its subtree was skipped"));
        Ok(false)
    }

    fn read_scoped_xml_event(&mut self) -> Result<Event<'a>> {
        let event = self.read_xml_event()?;
        if std::mem::take(&mut self.empty_namespace_scope) {
            self.pop_namespace_scope();
        }
        match &event {
            Event::Start(start) => self.enter_xml_element(start, false)?,
            Event::Empty(start) => self.enter_xml_element(start, true)?,
            Event::End(_) => {
                if self.namespace_scopes.last() == Some(&self.xml_depth) {
                    self.pop_namespace_scope();
                }
                self.xml_depth = self.xml_depth.saturating_sub(1);
            },
            _ => {},
        }
        Ok(event)
    }

    fn enter_xml_element(
        &mut self,
        start: &quick_xml::events::BytesStart<'_>,
        empty: bool,
    ) -> Result<()> {
        let depth = self.xml_depth + 1;
        if !empty {
            self.xml_depth = depth;
        }
        let attrs = start.attributes_raw();
        if attrs.len() >= 6 && attrs.contains("xmlns") {
            self.declare_namespaces(start)?;
            self.namespace_scopes.push(depth);
            self.empty_namespace_scope = empty;
        }
        Ok(())
    }

    fn declare_namespaces(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<()> {
        let resolver = self.namespaces.get_or_insert_with(Default::default);
        let level = resolver
            .level()
            .checked_add(1)
            .ok_or_else(|| Error::MathmlParse {
                message: "XML namespace nesting limit exceeded".into(),
            })?;
        resolver.set_level(level);
        for attr in start
            .attributes()
            .with_checks(false)
            .map_while(std::result::Result::ok)
        {
            let Some(prefix) = attr.key.as_namespace_binding() else {
                continue;
            };
            let uri = attr_text(attr.value);
            let resolver = self.namespaces.as_mut().unwrap();
            let error = match (prefix, uri.as_ref()) {
                (
                    PrefixDeclaration::Default,
                    "http://www.w3.org/XML/1998/namespace" | "http://www.w3.org/2000/xmlns/",
                ) => {
                    Some("the default namespace cannot be bound to a reserved XML namespace".into())
                },
                (PrefixDeclaration::Named(name), "") => {
                    Some(format!("namespace prefix {name:?} has an empty binding"))
                },
                _ => resolver
                    .add(prefix, Namespace(&uri))
                    .err()
                    .map(|e| match e {
                        NamespaceError::TooManyBindings(limit) => {
                            format!("more than {limit} namespace bindings in scope")
                        },
                        _ => e.to_string(),
                    }),
            };
            if let Some(message) = error {
                if !self.lenient {
                    return Err(Error::MathmlParse { message });
                }
                self.style_warning(format!("XML namespace binding ignored: {message}"));
            }
        }
        Ok(())
    }

    fn pop_namespace_scope(&mut self) {
        self.namespace_scopes.pop();
        if let Some(resolver) = &mut self.namespaces {
            resolver.pop();
        }
    }

    fn error_span(&self) -> Option<crate::error::Span> {
        self.last_error_position.map(|offset| {
            let local = crate::error::safe_byte_span(self.source, offset);
            crate::error::Span::new(local.start + self.source_lead, local.end + self.source_lead)
        })
    }

    /// Increment the nesting-depth guard, erroring if it is exceeded.
    fn bump_depth(&mut self, tag: &str) -> Result<()> {
        self.depth += 1;
        if self.depth > MAX_PARSE_DEPTH {
            return Err(Error::MathmlParse {
                message: format!("maximum nesting depth ({MAX_PARSE_DEPTH}) exceeded in <{tag}>"),
            });
        }
        Ok(())
    }

    fn unbump_depth(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    /// Consume events until the matching end tag of `tag` (for elements whose
    /// content we don't need, e.g. operator tokens that unexpectedly have a body).
    fn skip_element(&mut self, tag: &str) -> Result<()> {
        let mut depth = 1usize;
        loop {
            match self.reader_read_event()? {
                Event::Start(e) if e.local_name().into_inner() == tag => depth += 1,
                Event::End(e) if e.local_name().into_inner() == tag => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                },
                Event::Eof => {
                    self.note_unclosed(tag);
                    break;
                },
                _ => {},
            }
        }
        Ok(())
    }

    fn flatten_ids(&mut self, ids: &[NodeId]) -> NodeId {
        if ids.len() == 1 {
            ids[0]
        } else {
            let span = self.arena.push_children_deferred(ids);
            self.arena.push_node(CompactNode::Row(span))
        }
    }

    fn empty_row(&mut self) -> NodeId {
        self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY))
    }

    fn mspace(&mut self, start: &quick_xml::events::BytesStart<'_>) -> NodeId {
        let mut attrs = MspaceAttributes::default();
        // The loop keeps the first of a repeated name itself.
        for attr in start.attributes().with_checks(false).flatten() {
            let slot = match attr.key.as_ref() {
                "width" => &mut attrs.width,
                "style" => &mut attrs.style,
                "linebreak" => &mut attrs.linebreak,
                KERN_ATTRIBUTE => &mut attrs.kern,
                "mathcolor" => &mut attrs.color,
                "height" => &mut attrs.height,
                "depth" => &mut attrs.depth,
                "mathbackground" => &mut attrs.background,
                _ => continue,
            };
            // The first of a repeated attribute counts.
            if slot.is_none() {
                *slot = Some(attr_text(attr.value));
            }
        }
        if attrs.is_newline() {
            return self.arena.push_node(CompactNode::Newline);
        }
        if let Some(rule) = self.rule(&attrs) {
            return if attrs
                .background
                .as_deref()
                .is_some_and(|bg| bg.trim().eq_ignore_ascii_case("currentcolor"))
            {
                self.apply_mathcolor(rule, attrs.color.as_deref())
            } else {
                rule
            };
        }
        let Some(width) = attrs.width.as_deref() else {
            return self.arena.push_node(CompactNode::Space(Rational::zero()));
        };
        let length = attrs.space_width(|value| self.length(value));
        // The width counts where it was edited and is not the kern's.
        if let Some(kern) = attrs.kern.as_deref().and_then(kern_length)
            && let Some(MathLength::FontRelative(written)) = length
            && self.is_physical_width(kern, written)
        {
            return self.arena.push_space(kern, SpaceBasis::Physical);
        }
        if length.is_some() && parse_length(width).is_none() {
            self.style_warning(format!(
                "mspace width=\"{width}\" is not a valid length; it was recovered"
            ));
        }
        match length {
            Some(MathLength::Absolute(width)) => self.arena.push_space(width, SpaceBasis::Physical),
            Some(MathLength::FontRelative(width)) => {
                self.arena.push_node(CompactNode::Space(width))
            },
            // A percentage or unitless multiple of the default width, 0em.
            Some(MathLength::Percent(_) | MathLength::Multiple(_)) => {
                self.arena.push_node(CompactNode::Space(Rational::zero()))
            },
            None => {
                self.style_warning(format!(
                    "mspace width=\"{width}\" is not a valid length; it was read as 0"
                ));
                self.arena.push_node(CompactNode::Space(Rational::zero()))
            },
        }
    }

    /// A rule, an `mspace` with a background, or a strut, one of zero width.
    /// MathJax's struts have no `width`, KaTeX's a background: these stand
    /// for nothing in the source.
    fn rule(&mut self, attrs: &MspaceAttributes<'_>) -> Option<NodeId> {
        if attrs.height.is_none() && attrs.depth.is_none() {
            return None;
        }
        let ems = |value: &Option<Cow<'_, str>>| match value.as_deref().map(|v| self.length(v)) {
            Some(Some(MathLength::FontRelative(r) | MathLength::Absolute(r))) => r,
            _ => Rational::zero(),
        };
        let (width, above, below) = (ems(&attrs.width), ems(&attrs.height), ems(&attrs.depth));
        let height = above.plus(below)?;
        let color = self
            .mathml_paint("mathbackground", attrs.background.as_deref())
            .unwrap_or("");
        let filled = !color.is_empty();
        let strut = !filled && attrs.width.is_some();
        if height.num <= 0 || width.num > 0 && !filled || width.num <= 0 && !strut {
            return None;
        }
        let rule = self.arena.push_node(CompactNode::Rule {
            width,
            height,
            lift: below.negated()?,
        });
        if crate::css_colors::paint::concrete(color).is_some_and(|paint| paint.alpha == 0) {
            // An invisible rule still contributes its width, height and depth.
            return Some(
                self.arena
                    .push_node(CompactNode::Phantom(rule, PhantomKind::Full)),
            );
        }
        // Black is what KaTeX and MathJax give a rule without a colour.
        let inherited = !filled
            || ["currentcolor", "black", "#000", "#000000"]
                .iter()
                .any(|name| color.eq_ignore_ascii_case(name));
        Some(if inherited {
            rule
        } else {
            let color = self.arena.push_str(color);
            self.arena.push_css_paint(CompactNode::Color {
                color,
                content: rule,
            })
        })
    }

    /// `\smash`, `\hphantom` and `\vphantom` as their zeroed dimensions, and
    /// a rule raised by `voffset`, and the symmetric padding of a color box.
    fn padded(&mut self, start: &quick_xml::events::BytesStart<'_>, content: NodeId) -> NodeId {
        // `\colorbox`: a padded background, or the padding alone when its
        // color was not written.
        let style = if start.attributes_raw().contains("style") {
            borrowed_attr(start, "style")
        } else {
            None
        };
        if let Some(style) = style.as_deref()
            && let Some(paint) = colorbox_style(style)
            && ["width", "height", "depth", "lspace", "voffset"]
                .iter()
                .all(|key| borrowed_attr(start, key).is_none())
        {
            // Inline CSS wins over the presentation attributes, which are
            // only hints (MathML Core); a declaration that is no color is
            // dropped (with a warning), as CSS drops it, and the padding kept.
            for (property, value) in [
                ("background-color", paint.invalid_background),
                ("color", paint.invalid_color),
            ] {
                if let Some(value) = value
                    && !self.ignore_color
                {
                    self.style_warning(format!("unsupported {property} {value:?} was ignored"));
                }
            }
            // A paint the style resets (`background: none`) is none, whatever
            // the attribute says.
            let background = match paint.background {
                Some(css) => css,
                None => borrowed_attr(start, "mathbackground"),
            };
            let bg = self.mathml_paint("mathbackground", background.as_deref());
            {
                let color = match paint.color {
                    Some(css) => css,
                    None => borrowed_attr(start, "mathcolor"),
                };
                let content = self.apply_mathcolor(content, color.as_deref());
                let marked = borrowed_attr(start, "data-mathema-box");
                let boxed = CompactNode::Boxed {
                    content,
                    bg_color: bg.map_or(StrId::EMPTY, |bg| self.arena.push_str(bg)),
                    border_color: StrId::EMPTY,
                    // The padding is what it says unless this crate's writer
                    // marked a background as a cell's or a frame's; a marker
                    // only refines the box, so without a background (none
                    // to stand for the padding) it is ignored.
                    shape: match marked.as_deref() {
                        Some("cell") if bg.is_some() => BoxShape::CellBackground,
                        Some("auto") if bg.is_some() => BoxShape::Auto,
                        _ => BoxShape::Padded,
                    },
                };
                return if bg.is_some() {
                    self.arena.push_css_paint(boxed)
                } else {
                    self.arena.push_node(boxed)
                };
            }
        }
        if let CompactNode::Rule {
            width,
            height,
            lift,
        } = *self.arena.node(content)
            && let Some(lift) = self.raised_rule(start, height, lift)
        {
            *self.arena.node_mut_in_place(content) = CompactNode::Rule {
                width,
                height,
                lift,
            };
            let lost: Vec<_> = paint_attributes(start, self.ignore_color).collect();
            self.report_lost_padding(&lost);
            return content;
        }
        // Only an unsigned zero sets a dimension to zero: a signed value is
        // an increment to the content's own (MathML 3 §3.3.6.2).
        let zero = |key| get_attr(start, key).is_some_and(|value| padding_is_zero(&value));
        let hidden = match *self.arena.node(content) {
            CompactNode::Phantom(inner, PhantomKind::Full) => Some(inner),
            _ => None,
        };
        let kind = match (hidden, zero("width"), zero("height"), zero("depth")) {
            (Some(_), true, false, false) => Some(PhantomKind::Vertical),
            (Some(_), false, true, true) => Some(PhantomKind::Horizontal),
            (None, false, true, true) => Some(PhantomKind::SmashBoth),
            (None, false, true, false) => Some(PhantomKind::SmashTop),
            (None, false, false, true) => Some(PhantomKind::SmashBottom),
            _ => None,
        };
        // The zero dimensions of a phantom or smash are its kind; any other
        // dimension has no AST form.
        let set = |attribute: &&str| {
            get_attr(start, attribute).is_some_and(|value| !mpadded_attribute_is_noop(&value))
        };
        let mut lost: Vec<&str> = ["height", "depth", "voffset"]
            .into_iter()
            .filter(|attribute| kind.is_none() || !zero(attribute))
            .filter(set)
            .collect();
        lost.extend(paint_attributes(start, self.ignore_color));
        // Space beside the content is kept as kerns, unless the padding
        // loses something else anyway (MathJax's `\xrightarrow` label).
        let sides = if kind == Some(PhantomKind::Vertical) || !lost.is_empty() {
            None
        } else {
            self.side_padding(start, content)
        };
        if sides.is_none() {
            let horizontal = ["width", "lspace"]
                .into_iter()
                .filter(|attribute| kind != Some(PhantomKind::Vertical) || !zero(attribute))
                .filter(set);
            lost.splice(0..0, horizontal);
        }
        self.report_lost_padding(&lost);
        let id = match kind {
            Some(kind) => self
                .arena
                .push_node(CompactNode::Phantom(hidden.unwrap_or(content), kind)),
            None => content,
        };
        let Some((left, right)) = sides else {
            return id;
        };
        self.report_negative_width(start);
        let mut row: SmallVec<[NodeId; 4]> = SmallVec::new();
        if let Some(left) = left {
            row.push(self.padding_space(left));
        }
        row.push(id);
        for right in right {
            row.push(self.padding_space(right));
        }
        let span = self.arena.push_children_deferred(&row);
        self.arena.push_node(CompactNode::Row(span))
    }

    /// Report the `mpadded` attributes that were not kept.
    fn report_lost_padding(&mut self, lost: &[&str]) {
        let (names, verb, them) = match lost {
            [] => return,
            [one] => ((*one).to_owned(), "is", "it"),
            _ => (lost.join(", "), "are", "them"),
        };
        self.style_warning(format!(
            "mpadded {names} {verb} not represented; its content was kept without {them}"
        ));
    }

    /// The lift of a rule raised (or lowered) by `voffset` in an `mpadded`
    /// whose height and depth, set or changed, are the moved rule's: the
    /// writer's form and KaTeX's and MathJax's (`height="+0.2em"`). `None`
    /// for any other padding.
    fn raised_rule(
        &self,
        start: &quick_xml::events::BytesStart<'_>,
        height: Rational,
        lift: Rational,
    ) -> Option<Rational> {
        let ems = |value: &str| match self.length(value)? {
            MathLength::FontRelative(r) | MathLength::Absolute(r) => Some(r.as_f64()),
            _ => None,
        };
        // The dimension the mpadded gives its content of `own`.
        let resulting = |key, own: f64| match get_attr(start, key) {
            None => Some(own),
            Some(value) if is_signed(&value) => Some(own + ems(&value)?),
            Some(value) => ems(&value),
        };
        if ["width", "lspace"]
            .into_iter()
            .any(|key| get_attr(start, key).is_some_and(|value| !mpadded_attribute_is_noop(&value)))
        {
            return None;
        }
        let shift = match self.length(&get_attr(start, "voffset")?)? {
            MathLength::FontRelative(r) | MathLength::Absolute(r) => r,
            _ => return None,
        };
        let moved = lift.plus(shift)?;
        let top = |lift: Rational| Some(lift.plus(height)?.as_f64().max(0.0));
        let bottom = |lift: Rational| (-lift.as_f64()).max(0.0);
        let same = |got: Option<f64>, want: f64| got.is_some_and(|got| (got - want).abs() <= 1e-9);
        (same(resulting("height", top(lift)?), top(moved)?)
            && same(resulting("depth", bottom(lift)), bottom(moved)))
        .then_some(moved)
    }

    /// The kerns before and after `content` that `lspace` and `width` add:
    /// `lspace` moves the content right inside its width, a signed `width`
    /// grows or shrinks it, and an unsigned one sets it, which needs the
    /// width of a rule. Each kern keeps its own unit, so lengths in ems and
    /// in points are never added: the kerns after the content take back the
    /// `lspace` and then change the width. A width shrunk below zero is zero
    /// (MathML 3 §3.3.6.2), which is known only for a rule shrunk in ems.
    /// `None` when neither is set, or the padding has no such kerns.
    fn side_padding(
        &self,
        start: &quick_xml::events::BytesStart<'_>,
        content: NodeId,
    ) -> Option<(Option<MathLength>, SmallVec<[MathLength; 2]>)> {
        let lspace = get_attr(start, "lspace").filter(|value| !mpadded_attribute_is_noop(value));
        let width = get_attr(start, "width").filter(|value| !mpadded_attribute_is_noop(value));
        if lspace.is_none() && width.is_none() {
            return None;
        }
        let kern = |value: &str| match self.length(value.trim()) {
            Some(length @ (MathLength::FontRelative(_) | MathLength::Absolute(_))) => Some(length),
            _ => None,
        };
        let own = || match *self.arena.node(content) {
            CompactNode::Rule { width, .. } => Some(width),
            _ => None,
        };
        // A signed lspace adds to its default, 0.
        let left = match lspace.as_deref() {
            Some(value) => Some(kern(value)?),
            None => None,
        };
        let change = match width.as_deref() {
            None => None,
            Some(value) if is_signed(value) => match kern(value)? {
                MathLength::FontRelative(d) | MathLength::Absolute(d) if d.as_f64() >= 0.0 => {
                    kern(value)
                },
                // Shrunk in ems: the rule's width bounds the change.
                MathLength::FontRelative(d) => {
                    let own = own()?;
                    let floor = own.negated()?;
                    Some(MathLength::FontRelative(if own.plus(d)?.as_f64() < 0.0 {
                        floor
                    } else {
                        d
                    }))
                },
                // Shrunk in points: whether it passes zero depends on the
                // size the rule is set at.
                _ => return None,
            },
            Some(value) => {
                let own = own()?;
                match kern(value)? {
                    // A width is never negative (MathJax takes the larger of
                    // it and zero): a negative one is zero, reported.
                    MathLength::FontRelative(set) | MathLength::Absolute(set)
                        if set.as_f64() <= 0.0 =>
                    {
                        Some(MathLength::FontRelative(own.negated()?))
                    },
                    MathLength::FontRelative(set) => {
                        Some(MathLength::FontRelative(set.plus(own.negated()?)?))
                    },
                    _ => return None,
                }
            },
        };
        let mut right = SmallVec::new();
        if let Some(left) = left {
            right.push(match left {
                MathLength::FontRelative(r) => MathLength::FontRelative(r.negated()?),
                MathLength::Absolute(r) => MathLength::Absolute(r.negated()?),
                _ => return None,
            });
        }
        match (right.first().copied(), change) {
            // Two kerns in one unit are one.
            (Some(MathLength::FontRelative(a)), Some(MathLength::FontRelative(b))) => {
                right[0] = MathLength::FontRelative(a.plus(b)?);
            },
            (Some(MathLength::Absolute(a)), Some(MathLength::Absolute(b))) => {
                right[0] = MathLength::Absolute(a.plus(b)?);
            },
            _ => right.extend(change),
        }
        Some((left, right))
    }

    /// Report an unsigned `width` below zero, which is read as zero.
    #[inline(never)]
    fn report_negative_width(&mut self, start: &quick_xml::events::BytesStart<'_>) {
        let Some(width) = get_attr(start, "width") else {
            return;
        };
        let negative = !is_signed(&width)
            && matches!(
                self.length(width.trim()),
                Some(MathLength::FontRelative(set) | MathLength::Absolute(set)) if set.as_f64() < 0.0
            );
        if negative {
            self.style_warning(format!(
                "mpadded width {:?} is negative; the width is zero",
                width.trim()
            ));
        }
    }

    fn padding_space(&mut self, length: MathLength) -> NodeId {
        match length {
            MathLength::Absolute(r) => self.arena.push_space(r, SpaceBasis::Physical),
            MathLength::FontRelative(r) | MathLength::Percent(r) | MathLength::Multiple(r) => {
                self.arena.push_node(CompactNode::Space(r))
            },
        }
    }

    /// An `<menclose>` as the nodes that draw its notations: strikes as
    /// cancels, `top` and `bottom` as `\overline` and `\underline`, `left`
    /// and `right` as bars that grow with the content, `radical` as a square
    /// root, `actuarial` (or `top` with `right`) as itself and `box` (or the
    /// four sides) as a box. A notation without such a node keeps only the
    /// content, with a diagnostic that names it: none is taken for a box.
    /// Out of line: its notations and reports would otherwise widen the frame
    /// of `parse_menclose`, which every nested enclosure keeps on the stack.
    #[inline(never)]
    fn menclose(
        &mut self,
        start: &quick_xml::events::BytesStart<'_>,
        content: NodeId,
        text_mode: bool,
    ) -> NodeId {
        let notation = get_attr(start, "notation");
        // MathML 3's default (§3.3.9.2).
        let notation = notation.as_deref().unwrap_or("longdiv");
        let has = |mark: &str| notation.split_ascii_whitespace().any(|n| n == mark);
        let mut id = content;
        let diagonal = match (has("updiagonalstrike"), has("downdiagonalstrike")) {
            (true, true) => Some(StrokeKind::Cross),
            (true, false) => Some(StrokeKind::Forward),
            (false, true) => Some(StrokeKind::Backward),
            (false, false) => None,
        };
        let strokes = [
            diagonal,
            has("horizontalstrike").then_some(StrokeKind::Horizontal),
            has("verticalstrike").then_some(StrokeKind::Vertical),
        ];
        for stroke in strokes.into_iter().flatten() {
            id = self.arena.push_node(CompactNode::Cancel {
                stroke,
                content: id,
            });
        }
        let rounded_box = has("roundedbox");
        let circle = has("circle");
        let (top, bottom, left, right) = (has("top"), has("bottom"), has("left"), has("right"));
        let full_box = has("box") || rounded_box || circle || top && bottom && left && right;
        let actuarial = !full_box && (has("actuarial") || top && right);
        if !full_box {
            // The sides that neither a box nor the actuarial sign draws.
            if left || right && !actuarial {
                let bar = self.arena.push_str("|");
                let none = self.arena.push_str("");
                let content = match *self.arena.node(id) {
                    CompactNode::Row(span) => span,
                    _ => self.arena.push_children_deferred(&[id]),
                };
                id = self.arena.push_node(CompactNode::Fenced {
                    open: if left { bar } else { none },
                    close: if right && !actuarial { bar } else { none },
                    content,
                });
                let sides = match (left, right && !actuarial) {
                    (true, true) => "left right",
                    (true, false) => "left",
                    _ => "right",
                };
                self.style_warning(format!(
                    "menclose notation=\"{sides}\" was read as a bar that grows with its content"
                ));
            }
            if bottom {
                id = self.overline(id, false);
            }
            if top && !actuarial {
                id = self.overline(id, true);
            }
        }
        if has("radical") {
            id = self.arena.push_node(CompactNode::Sqrt(id));
        }
        if actuarial {
            id = self.arena.push_node(CompactNode::Actuarial {
                content: id,
                text_mode,
            });
        }
        for (approximated, notation) in [(rounded_box, "roundedbox"), (circle, "circle")] {
            if approximated {
                self.style_warning(format!(
                    "menclose notation=\"{notation}\" was approximated as a rectangular box"
                ));
            }
        }
        if full_box {
            let style = borrowed_attr(start, "style").unwrap_or_default();
            if style.len() > css::MAX_STYLE_BYTES && !self.ignore_color {
                self.style_warning(format!(
                    "menclose style of {} bytes is not represented; it was ignored",
                    style.len()
                ));
            }
            let cascaded = css::cascade(&style);
            for (property, value) in [
                ("background-color", &cascaded.invalid_background),
                ("border-color", &cascaded.invalid_border),
            ] {
                if let Some(value) = value
                    && !self.ignore_color
                {
                    self.style_warning(format!("unsupported {property} {value:?} was ignored"));
                }
            }
            // A valid paint the box cannot draw (`var(--c)`) is none.
            for (property, paint) in [
                ("background-color", &cascaded.background),
                ("border-color", &cascaded.border_color),
            ] {
                if let Some(css::Paint::Other(value)) = paint
                    && !self.ignore_color
                {
                    self.style_warning(format!(
                        "menclose {property} {value:?} is not represented; no color was used"
                    ));
                }
            }
            let background = match cascaded.background {
                Some(css::Paint::Color(css)) => Some(css),
                Some(_) => None,
                None => borrowed_attr(start, "mathbackground"),
            };
            let border = match cascaded.border_color {
                Some(css::Paint::Color(css)) => Some(css),
                _ => None,
            };
            let bg = self.mathml_paint("background-color", background.as_deref());
            let border = self.mathml_paint("border-color", border.as_deref());
            // `notation="box"` is a frame. This crate's writer marks a box
            // whose frame follows from its colors (`\fcolorbox`); a marker
            // only refines the frame, so one that would remove it is ignored.
            let shape = match borrowed_attr(start, "data-mathema-box").as_deref() {
                Some("auto") if BoxShape::Auto.is_framed(bg.is_some(), border.is_some()) => {
                    BoxShape::Auto
                },
                _ => BoxShape::Framed,
            };
            let boxed = CompactNode::Boxed {
                content: id,
                bg_color: bg.map_or(StrId::EMPTY, |color| self.arena.push_str(color)),
                border_color: border.map_or(StrId::EMPTY, |color| self.arena.push_str(color)),
                shape,
            };
            id = if bg.is_some() || border.is_some() {
                self.arena.push_css_paint(boxed)
            } else {
                self.arena.push_node(boxed)
            };
        }
        for mark in notation.split_ascii_whitespace() {
            if !matches!(
                mark,
                "box"
                    | "roundedbox"
                    | "circle"
                    | "top"
                    | "bottom"
                    | "left"
                    | "right"
                    | "actuarial"
                    | "radical"
                    | "updiagonalstrike"
                    | "downdiagonalstrike"
                    | "horizontalstrike"
                    | "verticalstrike"
            ) {
                self.style_warning(format!(
                    "menclose notation=\"{mark}\" is not represented; only its content was kept"
                ));
            }
        }
        id
    }

    /// `\overline` (`over`) or `\underline` of a node, as the LaTeX reader
    /// builds them.
    fn overline(&mut self, base: NodeId, over: bool) -> NodeId {
        let line = self.arena.push_str("\u{203E}");
        let line = self
            .arena
            .push_node(CompactNode::Symbol(SymbolKind::Ordinary, line));
        self.arena.push_node(if over {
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
        })
    }

    /// The text size a `mathsize` selects: its `SizeScale` index, `None` when
    /// that is the inherited one, and its multiple of the normal size. The value is
    /// a percentage, unitless multiple or `em`/`ex` length of the inherited
    /// size, or `small`/`normal`/`big` (read as 90%/100%/120%). An absolute
    /// size has no AST form yet and is dropped with a warning; a size between
    /// two declarations takes the nearer one with a warning.
    #[cold]
    fn mathsize_scale(&mut self, value: &str) -> Option<(Option<u8>, f64)> {
        match self.mathsize(value)? {
            MathSize::Scale(index, size) => Some((index, size)),
            MathSize::Points(_) => None,
        }
    }

    #[cold]
    fn mathsize(&mut self, value: &str) -> Option<MathSize> {
        let value = value.trim();
        if let Some(points) = self.absolute_size(value) {
            if points.num > 0 {
                return Some(MathSize::Points(points));
            }
            self.style_warning(format!(
                "mathsize=\"{value}\" is not a positive size; it was ignored"
            ));
            return None;
        }
        let factor = match value {
            "small" => 0.9,
            "normal" => return None,
            "big" => 1.2,
            _ => match self.length(value) {
                Some(
                    MathLength::Percent(factor)
                    | MathLength::Multiple(factor)
                    | MathLength::FontRelative(factor),
                ) => factor.as_f64(),
                // Read above.
                Some(MathLength::Absolute(_)) => return None,
                None => {
                    self.style_warning(format!(
                        "mathsize=\"{value}\" is not a valid size; it was ignored"
                    ));
                    return None;
                },
            },
        };
        if factor == 1.0 {
            return None;
        }
        let size = self.text_size * factor;
        let inherited = crate::ast::nearest_size_scale(self.text_size).map(|(index, _)| index);
        let Some((index, exact)) = crate::ast::nearest_size_scale(size) else {
            self.style_warning(format!(
                "mathsize=\"{value}\" is not a positive size; it was ignored"
            ));
            return None;
        };
        let nearest = f64::from(crate::ast::SIZE_SCALE_PER_MILLE[usize::from(index)]) / 1000.0;
        if !exact {
            self.style_warning(format!(
                "mathsize=\"{value}\" was approximated by the nearest size, {:.1}% of the normal size",
                nearest * 100.0
            ));
        }
        // Dropping the rounding of the percentages of an exact size keeps it
        // from adding up in nested elements.
        Some(MathSize::Scale(
            (inherited != Some(index)).then_some(index),
            if exact { nearest } else { size },
        ))
    }

    /// The size in points that a `mathsize` selects: an absolute length, or
    /// any size inside an element with one. `None` for a relative size
    /// elsewhere, and for one that changes nothing or is not a size.
    fn absolute_size(&self, value: &str) -> Option<Rational> {
        if let Some(points) = length_points(value) {
            return Some(points);
        }
        let factor = match value {
            "small" => Rational::new(9, 10),
            "big" => Rational::new(6, 5),
            _ => match self.length(value)? {
                MathLength::Percent(factor)
                | MathLength::Multiple(factor)
                | MathLength::FontRelative(factor) => factor,
                MathLength::Absolute(_) => return None,
            },
        };
        let points = self.text_points?.as_f64() * factor.as_f64();
        Rational::from_scaled_decimal(&format!("{points:.4}"), Rational::one())
    }

    /// The font size of an element from its attributes: one of MathType's
    /// logical sizes, if its `mathsize` or `scriptlevel` still is the
    /// writer's, or points.
    #[cold]
    fn font_size(
        &mut self,
        mathsize: Option<&str>,
        scriptlevel: Option<&str>,
        logical: Option<&str>,
    ) -> Option<FontSize> {
        if let Some(size) = logical.and_then(logical_size) {
            let spelled = match (mathsize, scriptlevel) {
                (Some(size), None) => format!(" mathsize=\"{size}\""),
                (None, Some(level)) => format!(" scriptlevel=\"{level}\""),
                _ => String::new(),
            };
            let written = size_attributes(size, self.base_pt());
            if !spelled.is_empty() && written.starts_with(&spelled) {
                return Some(size);
            }
        }
        match self.mathsize(mathsize?)? {
            MathSize::Points(points) => Some(FontSize::Points(points)),
            MathSize::Scale(..) => None,
        }
    }

    fn base_pt(&self) -> f64 {
        self.base_size.map_or(
            f64::from(crate::ast::attrs::DEFAULT_BASE_SIZE_PT),
            Rational::as_f64,
        )
    }

    /// Read the content of an element with a font size: sizes inside are seen
    /// against it.
    fn enter_font_size(&mut self, size: FontSize) -> (f64, Option<Rational>) {
        let previous = (self.text_size, self.text_points);
        let level = match self.style_level {
            ..=0 => 1.0,
            1 => 0.7,
            _ => 0.5,
        };
        let scale = size.scale(self.base_pt());
        self.text_size = scale / level;
        let points = match size {
            FontSize::Points(points) => Some(points),
            _ => Rational::from_scaled_decimal(
                &format!("{:.4}", scale * self.base_pt()),
                Rational::one(),
            ),
        };
        self.text_points = points;
        previous
    }

    fn leave_font_size(&mut self, previous: (f64, Option<Rational>)) {
        (self.text_size, self.text_points) = previous;
    }

    /// Parse a length. Lenient reading also takes a space before the unit.
    fn length(&self, value: &str) -> Option<MathLength> {
        parse_length(value).or_else(|| {
            if !self.lenient {
                return None;
            }
            let value = value.trim();
            let (number, unit) = value.split_at(number_len(value));
            let unit = unit.trim_start();
            parse_length(&format!("{number}{unit}"))
        })
    }

    /// Whether `written`, in ems of the current font, is the width the writer
    /// gives a physical space of `kern`.
    fn is_physical_width(&self, kern: Rational, written: Rational) -> bool {
        use crate::ast::style::MathStyle;
        // Tables in a script set their cells at a larger size in the writer
        // than by MathML's rules, so a larger size counts too.
        [MathStyle::Text, MathStyle::Script, MathStyle::ScriptScript]
            .into_iter()
            .take_while(|style| style.size_class() as i64 <= self.style_level.max(0))
            .any(|style| {
                let physical = Some(SpaceBasis::Physical);
                let expected = crate::ast::style::local_space_width(kern, physical, style).as_f64()
                    / self.text_size;
                (written.as_f64() - expected).abs() <= 1e-6 * expected.abs()
            })
    }

    /// Give what an element holds its size, where it has none. A list whose
    /// items all have one is not gone through again for each element around
    /// it.
    #[cold]
    fn give_size(&mut self, id: NodeId, size: FontSize) {
        let attrs = NodeAttrs::with_size(size);
        let mut pending = vec![id];
        while let Some(id) = pending.pop() {
            match *self.arena.node(id) {
                CompactNode::Row(span) => {
                    if self.sized_rows.insert(id) {
                        pending.extend_from_slice(self.arena.children(span));
                    }
                },
                _ => self.arena.add_attrs_trusted(id, &attrs),
            }
        }
    }

    #[cold]
    fn unsupported_size(&mut self, name: &str) {
        self.style_warning(format!(
            "mathsize on <{name}> is not supported; the size was dropped"
        ));
    }

    /// Report a presentation loss, once per message. A document can repeat
    /// one on every token, so at most 100 different ones are kept.
    #[cold]
    fn style_warning(&mut self, message: String) {
        if self.has_style_warning(&message) {
            return;
        }
        if self.style_warnings.len() >= Self::STYLE_WARNINGS {
            self.suppress_warning(&message);
            return;
        }
        self.push_style_warning(message, None);
    }

    fn has_style_warning(&self, message: &str) -> bool {
        self.style_warnings
            .iter()
            .any(|&i| self.diagnostics[i].message == message)
    }

    fn push_style_warning(&mut self, message: String, span: Option<crate::error::Span>) {
        // The bounded list indexes messages the caller already receives.
        self.style_warnings.push(self.diagnostics.len());
        self.push_diagnostic(
            Diagnostic {
                kind: DiagnosticKind::Warning,
                message,
                span,
            },
            DiagnosticCode::ReaderInterpretation,
        );
    }

    /// How many distinct interpretations are reported one by one.
    const STYLE_WARNINGS: usize = 100;
    /// How many kinds of the rest are counted apart.
    const SUPPRESSED_KINDS: usize = 16;

    /// Count an interpretation past the cap under its kind: the message
    /// with its quoted values elided, so the summary still says that boxes
    /// went on being approximated.
    #[cold]
    fn suppress_warning(&mut self, message: &str) {
        let mut kind = String::with_capacity(message.len());
        let mut quoted = false;
        for ch in message.chars() {
            if ch == '"' {
                kind.push_str(if quoted { "\"" } else { "\"…" });
                quoted = !quoted;
            } else if !quoted {
                kind.push(ch);
            }
        }
        if let Some(entry) = self
            .suppressed_warnings
            .iter_mut()
            .find(|(k, _)| *k == kind)
        {
            entry.1 += 1;
        } else if self.suppressed_warnings.len() < Self::SUPPRESSED_KINDS {
            self.suppressed_warnings.push((kind, 1));
        } else if let Some(entry) = self
            .suppressed_warnings
            .iter_mut()
            .find(|(k, _)| k.is_empty())
        {
            entry.1 += 1;
        } else {
            self.suppressed_warnings.push((String::new(), 1));
        }
    }

    /// One diagnostic per kind of interpretation past the cap.
    fn report_suppressed_warnings(&mut self) {
        for (kind, count) in std::mem::take(&mut self.suppressed_warnings) {
            let (more, were) = if count == 1 {
                ("interpretation", "was")
            } else {
                ("interpretations", "were")
            };
            let message = if kind.is_empty() {
                format!("{count} more reader {more} of other kinds {were} not listed")
            } else {
                format!("{count} more reader {more} {were} not listed: {kind}")
            };
            self.push_diagnostic(
                Diagnostic {
                    kind: DiagnosticKind::Warning,
                    message,
                    span: None,
                },
                DiagnosticCode::ReaderInterpretation,
            );
        }
    }

    fn push_diagnostic(&mut self, diagnostic: Diagnostic, code: DiagnosticCode) {
        self.diagnostic_metadata.push(DiagnosticMetadata::new(
            self.diagnostics.len(),
            &diagnostic,
            code,
        ));
        self.diagnostics.push(diagnostic);
    }

    /// Read an element other than `mstyle` and `math` that has a `mathsize`.
    /// MathML 3 (§3.2.2) gives it to tokens. An operator cannot take it: a
    /// group around it would hide its class, its fence role or the accent it
    /// is; nor can a layout element or a function name, whose own node the
    /// scripts around it look for.
    #[cold]
    fn parse_sized_element(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
        mathsize: &str,
    ) -> Result<NodeId> {
        self.size_checked = true;
        let logical = get_attr(start, SIZE_ATTRIBUTE);
        if logical.is_some() || self.absolute_size(mathsize.trim()).is_some() {
            let Some(size) = self.font_size(Some(mathsize), None, logical.as_deref()) else {
                return self.parse_element_by_name(name, start);
            };
            let previous = self.enter_font_size(size);
            let id = self.parse_element_by_name(name, start);
            self.leave_font_size(previous);
            let id = id?;
            self.give_size(id, size);
            return Ok(id);
        }
        let id = self.parse_element_by_name(name, start)?;
        let takes_size = match *self.arena.node(id) {
            CompactNode::Identifier(sid) => {
                !crate::ast::normalize::is_function_name(self.arena.str_val(sid))
            },
            CompactNode::Number(_) | CompactNode::Text(..) | CompactNode::Styled(..) => true,
            _ => false,
        };
        if !takes_size || !matches!(name, "mi" | "mn" | "mtext" | "ms") {
            self.unsupported_size(name);
            return Ok(id);
        }
        let Some((Some(size), _)) = self.mathsize_scale(mathsize) else {
            return Ok(id);
        };
        let size = self.arena.push_node(CompactNode::SizeScale(size));
        Ok(self.flatten_ids(&[size, id]))
    }

    /// Resolve the supported absolute and relative `mstyle` attributes.
    /// The AST has four TeX-style levels, so larger absolute levels clamp to
    /// scriptscript and mixed `displaystyle`/nonzero `scriptlevel` values use
    /// the script-level representation as the closest available style.
    fn scoped_style(
        &self,
        display_attr: Option<&str>,
        level_attr: Option<&str>,
    ) -> Option<(bool, i64)> {
        if display_attr.is_none() && level_attr.is_none() {
            return None;
        }
        let mut display = self.style_display;
        let mut changed = false;
        if let Some(value) = display_attr {
            let value = value.trim();
            if value.eq_ignore_ascii_case("true") {
                display = true;
                changed = true;
            } else if value.eq_ignore_ascii_case("false") {
                display = false;
                changed = true;
            }
        }
        let mut level = self.style_level;
        if let Some(value) = level_attr
            && let Some(parsed) = parse_scriptlevel(value, self.style_level)
        {
            level = parsed;
            changed = true;
        }
        changed.then_some((display, level))
    }

    fn parse_mstyle(
        &mut self,
        start: &quick_xml::events::BytesStart<'_>,
        omit_text_marker: bool,
    ) -> Result<NodeId> {
        let previous = (self.style_display, self.style_level);
        let previous_variant = self.mathvariant_style;
        let previous_thickness = match get_attr(start, "linethickness") {
            Some(value) => self.inherited_linethickness.replace(value),
            None => self.inherited_linethickness.clone(),
        };
        let attrs = MstyleAttributes::read(start);
        let variant = attrs.variant.as_deref().and_then(mathvariant_to_style);
        if variant.is_some() {
            self.mathvariant_style = variant;
        }
        let font_size = if attrs.logical.is_some()
            || attrs
                .size
                .as_deref()
                .is_some_and(|size| self.absolute_size(size.trim()).is_some())
        {
            self.font_size(
                attrs.size.as_deref(),
                attrs.level.as_deref(),
                attrs.logical.as_deref(),
            )
        } else {
            None
        };
        let logical = matches!(font_size, Some(FontSize::Logical { .. }));
        // The level of a logical size is the size, not a style.
        let scoped = self
            .scoped_style(attrs.display.as_deref(), attrs.level.as_deref())
            .filter(|_| !logical);
        if let Some((display, level)) = scoped {
            self.style_display = display;
            self.style_level = level;
        }
        let size = match font_size {
            Some(_) => None,
            None => attrs
                .size
                .as_deref()
                .and_then(|size| self.mathsize_scale(size)),
        };
        let previous_size = (self.text_size, self.text_points);
        if let Some(size) = font_size {
            self.enter_font_size(size);
        } else if let Some((_, text_size)) = size {
            self.text_size = text_size;
        }
        let mut children = self.parse_children("mstyle")?;
        self.leave_font_size(previous_size);
        // A size that its whole content replaces has nothing to apply to, and
        // neither has one that takes the content back to the size outside.
        let replaced = children.first().and_then(|&id| match *self.arena.node(id) {
            CompactNode::SizeScale(size) => Some(size),
            _ => None,
        });
        if replaced.is_some()
            && replaced == crate::ast::nearest_size_scale(self.text_size).map(|(index, _)| index)
        {
            children.remove(0);
        }
        self.style_display = previous.0;
        self.style_level = previous.1;
        self.mathvariant_style = previous_variant;
        self.inherited_linethickness = previous_thickness;

        // An empty style element has no descendant to which its attributes
        // can apply. Emitting a leading StyleSwitch here would incorrectly
        // style the next sibling when the compact AST is serialized.
        // A size is restored after the element, so an empty group keeps it.
        if children.is_empty()
            || (scoped.is_some() || size.is_none())
                && children.iter().all(|&id| self.is_empty_style_subtree(id))
        {
            return Ok(self.flatten_ids(&children));
        }
        // The writer puts a `\cfrac` in the display style it forces; the
        // fraction already carries that style.
        if let [only] = children[..]
            && matches!(
                *self.arena.node(only),
                CompactNode::Fraction {
                    kind: FractionKind::Continued,
                    ..
                }
            )
            && start.attributes().count() == 2
            && get_attr(start, "displaystyle").is_some_and(|value| value.trim() == "true")
            && get_attr(start, "scriptlevel").is_some_and(|value| value.trim() == "0")
        {
            return Ok(only);
        }

        let mut scoped_children: SmallVec<[NodeId; 8]> = SmallVec::new();
        if let Some(scoped) = scoped
            && !omit_text_marker
        {
            let marker = self
                .arena
                .push_node(CompactNode::StyleSwitch(self.style_marker_for(scoped)));
            scoped_children.push(marker);
        }
        let size = size
            .and_then(|(size, _)| size)
            .filter(|_| replaced.is_none());
        if let Some(size) = size {
            scoped_children.push(self.arena.push_node(CompactNode::SizeScale(size)));
        }
        scoped_children.extend(children);
        let content = self.flatten_ids(&scoped_children);
        if let Some(size) = font_size {
            self.give_size(content, size);
        }
        let content = self.apply_style_paint("mstyle", content, &attrs);
        if let Some(style) = variant {
            // The style's own group scopes a size, as `\mathbf{\large x}`.
            let span = match *self.arena.node(content) {
                CompactNode::Row(span)
                    if scoped_children.len() > 1 && self.has_only_size_declarations(span) =>
                {
                    span
                },
                _ => self.arena.push_children_deferred(&[content]),
            };
            return Ok(self.arena.push_node(CompactNode::Styled(style, span)));
        }
        if scoped.is_none()
            && attrs.size.is_some()
            && let CompactNode::Row(span) = *self.arena.node(content)
            && self.has_only_size_declarations(span)
        {
            self.size_runs.push(content);
        }
        Ok(content)
    }

    /// Whether a row directly holds a size declaration and no style switch.
    fn has_only_size_declarations(&self, span: NodeSpan) -> bool {
        let mut found = false;
        for &id in self.arena.children(span) {
            match self.arena.node(id) {
                CompactNode::SizeScale(_) => found = true,
                CompactNode::StyleSwitch(_) => return false,
                _ => {},
            }
        }
        found
    }

    /// Open the rows of the `mstyle` children of a row that only set a size:
    /// `mstyle` is no group to the operators in and beside it. The size in
    /// force before one is restored after it. `runs_start` is where the runs
    /// of this row start in [`Self::size_runs`].
    fn splice_size_runs(&mut self, nodes: &mut SmallVec<[NodeId; 8]>, runs_start: usize) {
        if self.size_runs.len() > runs_start {
            self.splice_size_runs_slow(nodes, runs_start);
        }
    }

    #[cold]
    fn splice_size_runs_slow(&mut self, nodes: &mut SmallVec<[NodeId; 8]>, runs_start: usize) {
        let inherited =
            crate::ast::nearest_size_scale(self.text_size).map_or(4, |(index, _)| index);
        let mut runs = self.size_runs[runs_start..].iter().peekable();
        let mut spliced: SmallVec<[NodeId; 8]> = SmallVec::new();
        let mut current = inherited;
        for &id in nodes.iter() {
            if let CompactNode::Row(span) = *self.arena.node(id)
                && runs.next_if_eq(&&id).is_some()
            {
                let first = self.arena.children(span).first().copied();
                let has_size = first
                    .is_some_and(|id| matches!(self.arena.node(id), CompactNode::SizeScale(_)));
                // A run at the inherited size, after one of another size.
                if !has_size && current != inherited {
                    spliced.push(self.arena.push_node(CompactNode::SizeScale(inherited)));
                    current = inherited;
                }
                let mut run = self.arena.children(span);
                if let [first, rest @ ..] = run
                    && let CompactNode::SizeScale(size) = *self.arena.node(*first)
                {
                    if size == current {
                        run = rest;
                    }
                    current = size;
                }
                // Including one a nested run ends with.
                for &id in run {
                    if let CompactNode::SizeScale(size) = *self.arena.node(id) {
                        current = size;
                    }
                }
                spliced.extend_from_slice(run);
                continue;
            }
            // Neither a break nor a delimiter takes the size, and a
            // declaration lasts across both.
            if current != inherited
                && !matches!(
                    self.arena.node(id),
                    CompactNode::Newline | CompactNode::Middle(_)
                )
            {
                spliced.push(self.arena.push_node(CompactNode::SizeScale(inherited)));
                current = inherited;
            }
            spliced.push(id);
        }
        *nodes = spliced;
    }

    fn is_empty_style_subtree(&self, id: NodeId) -> bool {
        match *self.arena.node(id) {
            CompactNode::Row(span) | CompactNode::Styled(_, span) => self
                .arena
                .children(span)
                .iter()
                .all(|&child| self.is_empty_style_subtree(child)),
            _ => false,
        }
    }

    /// The style the content read next is in, at TeX's three sizes.
    fn own_style(&self) -> crate::ast::style::MathStyle {
        use crate::ast::style::MathStyle;
        match (self.style_display, self.style_level) {
            (true, ..=0) => MathStyle::Display,
            (false, ..=0) => MathStyle::Text,
            (_, 1) => MathStyle::Script,
            _ => MathStyle::ScriptScript,
        }
    }

    fn style_marker_for(&self, style: (bool, i64)) -> u8 {
        match (style.0, style.1) {
            (true, 1) => crate::ast::style::MathStyle::DISPLAY_AT_SCRIPT,
            (true, 2..) => crate::ast::style::MathStyle::DISPLAY_AT_SCRIPTSCRIPT,
            (_, 1) => 2,
            (_, 2..) => 3,
            _ if style.0 => 0,
            _ => 1,
        }
    }

    fn two_child_ids(&mut self, mut children: SmallVec<[NodeId; 8]>) -> (NodeId, NodeId) {
        while children.len() < 2 {
            children.push(self.empty_row());
        }
        (children[0], children[1])
    }

    fn three_child_ids(&mut self, mut children: SmallVec<[NodeId; 8]>) -> (NodeId, NodeId, NodeId) {
        while children.len() < 3 {
            children.push(self.empty_row());
        }
        (children[0], children[1], children[2])
    }

    fn classify_text_compact(&mut self, text: &str) -> NodeId {
        let trimmed = text.trim();
        let sid = self.arena.push_str(trimmed);
        if trimmed.chars().all(|c| c.is_ascii_digit() || c == '.') && !trimmed.is_empty() {
            self.arena.push_node(CompactNode::Number(sid))
        } else if trimmed.len() == 1 && trimmed.starts_with(|c: char| c.is_alphabetic()) {
            self.arena.push_node(CompactNode::Identifier(sid))
        } else {
            self.arena
                .push_node(CompactNode::Text(TextStyle::Normal, sid))
        }
    }

    /// Read the name an U+2061 follows, or that of its scripts, as a function.
    fn mark_applied_function(&mut self, id: NodeId, alone: bool) {
        // An upright identifier followed by ApplyFunction names the function.
        if let CompactNode::Styled(TextStyle::Normal, span) = *self.arena.node(id)
            && let &[letter] = self.arena.children(span)
            && let CompactNode::Identifier(name) = *self.arena.node(letter)
            && !self.arena.str_val(name).is_empty()
            && single_accent_char(self.arena.str_val(name)).is_none_or(char::is_alphabetic)
        {
            if let Some(attrs) = self.arena.attrs(letter).cloned() {
                self.arena.add_attrs_trusted(id, &attrs);
            }
            return self.name_function(id, name, alone);
        }
        match *self.arena.node(id) {
            CompactNode::Identifier(name) if self.arena.str_val(name).chars().nth(1).is_some() => {
                self.name_function(id, name, alone);
            },
            CompactNode::Subscript { base, .. }
            | CompactNode::Superscript { base, .. }
            | CompactNode::SubSup { base, .. } => self.mark_applied_function(base, false),
            _ => {},
        }
    }

    /// Whether a node is a function name read from `<mi>`, with any scripts.
    fn is_function(&self, id: NodeId) -> bool {
        match *self.arena.node(id) {
            CompactNode::Subscript { base, .. }
            | CompactNode::Superscript { base, .. }
            | CompactNode::SubSup { base, .. } => self.is_function(base),
            _ => self.named_identifiers.contains(id),
        }
    }

    /// An argument: the function alone, where a row holds just that.
    fn function_argument(&self, id: NodeId) -> NodeId {
        match *self.arena.node(id) {
            CompactNode::Row(span) => match self.arena.children(span) {
                &[only] if self.is_function(only) => only,
                _ => id,
            },
            _ => id,
        }
    }

    /// Make a node the function `name`, as `<mi>` writes it.
    fn name_function(&mut self, id: NodeId, name: StrId, alone: bool) {
        let movable =
            alone && crate::unicode::symbols::operator_has_limits(self.arena.str_val(name));
        let limits = if movable {
            LimitStyle::Default
        } else {
            LimitStyle::SubSup
        };
        *self.arena.node_mut_in_place(id) = CompactNode::Operator { name, limits };
        self.named_identifiers.insert(id);
    }

    fn operator_token(&mut self, text: &str, start: &quick_xml::events::BytesStart<'_>) -> NodeId {
        let id = self.bare_operator_token(text, start);
        if std::mem::take(&mut self.sized_operator) {
            self.size_operator(id, start);
        }
        match self.colon_spaces.take() {
            Some(spaces) => self.spaced_colon(id, spaces),
            None => id,
        }
    }

    /// A colon between the spaces its author gave it, which are kept as
    /// spaces: TeX's colons have other ones.
    #[cold]
    #[inline(never)]
    fn spaced_colon(&mut self, colon: NodeId, (left, right): (MathLength, MathLength)) -> NodeId {
        let mut row: SmallVec<[NodeId; 3]> = SmallVec::new();
        if !left.is_zero() {
            row.push(self.padding_space(left));
        }
        row.push(colon);
        if !right.is_zero() {
            row.push(self.padding_space(right));
        }
        let span = self.arena.push_children_deferred(&row);
        self.arena.push_node(CompactNode::Row(span))
    }

    /// The spaces an author gave a colon, if one is neither none nor a
    /// relation's: a side not given has a relation's.
    fn authored_colon_spaces(
        &self,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Option<(MathLength, MathLength)> {
        let relation = MathLength::FontRelative(Rational::new(5, 18));
        let side = |key| match get_attr(start, key) {
            None => Some(relation),
            Some(value) => match self.length(value.trim())? {
                length @ (MathLength::FontRelative(_) | MathLength::Absolute(_)) => Some(length),
                _ => None,
            },
        };
        let (left, right) = (side("lspace")?, side("rspace")?);
        let usual = |length: MathLength| {
            length.is_zero()
                || matches!(length, MathLength::FontRelative(r) if (r.as_f64() - 5.0 / 18.0).abs() < 1e-3)
        };
        (!usual(left) || !usual(right)).then_some((left, right))
    }

    #[cold]
    fn size_operator(&mut self, id: NodeId, start: &quick_xml::events::BytesStart<'_>) {
        let Some(mathsize) = get_attr(start, "mathsize") else {
            return;
        };
        let logical = get_attr(start, SIZE_ATTRIBUTE);
        if logical.is_none() && self.absolute_size(mathsize.trim()).is_none() {
            return self.unsupported_size("mo");
        }
        if let Some(size) = self.font_size(Some(&mathsize), None, logical.as_deref()) {
            self.give_size(id, size);
        }
    }

    fn bare_operator_token(
        &mut self,
        text: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> NodeId {
        let class = crate::unicode::operators::mo_class(text);
        let mut kind = class.kind;
        let name = crate::unicode::operators::trim_operator(text);
        // Multi-letter operator tokens and explicitly named operators
        // are distinct from ordinary identifiers in <mi>.
        let mark_fences = self.fence_depth == Some(self.depth);
        let vertical_line = matches!(name, "|" | "‖");
        let attrs = operator_attributes(start, mark_fences || vertical_line);
        // The writer marks a large operator the table does not list.
        if attrs.largeop && class.listed.is_none() && name.chars().count() == 1 {
            kind = SymbolKind::LargeOp;
        }
        self.sized_operator |= attrs.has_size;
        // `\smallint`: the writer's is in the group of its class.
        if attrs.smallop && name == "∫" {
            let sid = self.arena.push_str(name);
            let sign = self
                .arena
                .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid));
            return if attrs.symbol_kind == Some(SymbolKind::Ordinary) {
                sign
            } else {
                self.arena.push_node(CompactNode::MathAtom {
                    atom_type: MathAtomType::Op,
                    content: sign,
                })
            };
        }
        if attrs.separator {
            let sid = self.arena.push_str(name);
            let id = self
                .arena
                .push_node(CompactNode::Symbol(SymbolKind::Punctuation, sid));
            // A separator is content, even a `|` in a fence of bars.
            if mark_fences {
                self.fence_marks.push((id, FenceRole::LiteralContent));
            }
            return id;
        }
        // MathJax writes `\big(` as an `<mo>` fixed at one of the TeX sizes.
        if let Some(factor) = attrs.big_delim_factor()
            && big_delim_glyph(name)
        {
            let kind = match kind {
                SymbolKind::Open | SymbolKind::Close => kind,
                _ => SymbolKind::Fence,
            };
            let sid = self.arena.push_str(name);
            let content = self.arena.push_node(CompactNode::Symbol(kind, sid));
            return self
                .arena
                .push_node(CompactNode::Scaled { factor, content });
        }
        // Listed fences use their delimiter class. A bar marked as non-fence
        // content may carry an explicit opening or closing spacing class.
        let marked_bar = vertical_line && attrs.non_fence;
        if let Some(marked_kind) = attrs.symbol_kind.filter(|&kind| {
            crate::unicode::operators::mo_texclass_overrides(name, class, kind)
                || marked_bar && matches!(kind, SymbolKind::Open | SymbolKind::Close)
        }) {
            kind = marked_kind;
        } else if attrs.zero_lspace
            && attrs.zero_rspace
            && crate::unicode::operators::mo_zero_spacing_is_ordinary(name, class)
            || marked_bar && attrs.fixed_literal && attrs.form == FenceRole::Inferred
        {
            kind = SymbolKind::Ordinary;
        } else if name == ":"
            && !(attrs.named_operator
                && crate::unicode::operators::has_operator_name_spaces(
                    get_attr(start, "lspace").as_deref(),
                    get_attr(start, "rspace").as_deref(),
                ))
            && let Some(spaces) = self.authored_colon_spaces(start)
        {
            // Unspaced, between its own spaces.
            kind = SymbolKind::Ordinary;
            self.colon_spaces = Some(spaces);
        }
        if vertical_line && attrs.fixed_literal && !attrs.fenced {
            match attrs.form {
                FenceRole::Prefix => kind = SymbolKind::Open,
                FenceRole::Postfix => kind = SymbolKind::Close,
                _ => {},
            }
        }
        let movable = attrs.movable_limits;
        let mut chars = name.chars();
        let named = attrs.named_operator
            || kind == SymbolKind::Ordinary
                && chars.next().is_some_and(|first| {
                    first.is_alphabetic()
                        && (movable.is_some()
                            || !chars.as_str().is_empty() && chars.all(char::is_alphabetic))
                        || attrs.texclass_op
                });
        let sid = self.arena.push_str(if named { name } else { text });
        if class.kind == SymbolKind::Punctuation && attrs.symbol_kind == Some(SymbolKind::Ordinary)
        {
            let content = self
                .arena
                .push_node(CompactNode::Symbol(SymbolKind::Punctuation, sid));
            return self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Ord,
                content,
            });
        }
        let id = if named && name == "mod" && attrs.thick {
            let operator = self.arena.push_node(CompactNode::Operator {
                name: sid,
                limits: LimitStyle::SubSup,
            });
            return self.arena.push_node(CompactNode::MathAtom {
                atom_type: MathAtomType::Bin,
                content: operator,
            });
        } else if named {
            let limits = match movable {
                Some(true) => LimitStyle::Default,
                Some(false) => LimitStyle::AboveBelow,
                None if !attrs.named_operator
                    && crate::unicode::symbols::operator_has_limits(name) =>
                {
                    LimitStyle::Default
                },
                None => LimitStyle::SubSup,
            };
            self.arena
                .push_node(CompactNode::Operator { name: sid, limits })
        } else if kind == SymbolKind::Ordinary
            && let Some(letter) = lone_letter(name)
        {
            // `<mo>ℜ</mo>` is the letter, as `<mi>ℜ</mi>` and `\Re` are.
            let mut buf = [0u8; 4];
            let sid = self.arena.push_str(letter.encode_utf8(&mut buf));
            self.arena.push_node(CompactNode::Identifier(sid))
        } else if kind != SymbolKind::Relation
            && let Some(atom_type) = compound_atom_type(kind)
            && crate::unicode::operators::is_compound_relation(name)
        {
            // A relation a package composes of glyphs, in another class
            // (`\mathord{\colonapprox}`): its command spells only the
            // relation, so it is the relation in a class atom.
            let content = self
                .arena
                .push_node(CompactNode::Symbol(SymbolKind::Relation, sid));
            self.arena
                .push_node(CompactNode::MathAtom { atom_type, content })
        } else {
            self.arena.push_node(CompactNode::Symbol(kind, sid))
        };
        if attrs.stretchy && !named {
            self.wide_accents.insert(id);
            // A bracket pairs into a fence; any other operator keeps its
            // author's stretch, which MathML writes back, whether or not the
            // operator dictionary makes it stretch by itself.
            if attrs.fenced {
            } else if matches!(kind, SymbolKind::Open | SymbolKind::Close) {
                self.stretchy_brackets.insert(id);
            } else {
                self.stretch(id);
            }
        }
        if name == "\u{2061}" {
            self.application = Some(id);
        }

        if mark_fences && attrs.fenced {
            self.fence_marks.push((id, attrs.fence_role()));
        } else if mark_fences
            && (attrs.non_fence && matches!(kind, SymbolKind::Open | SymbolKind::Close)
                || attrs.fixed_literal
                    && !attrs.constrained
                    && attrs.form == FenceRole::Inferred
                    && is_vertical_bar(name))
        {
            self.fence_marks.push((id, FenceRole::LiteralContent));
        }
        if kind == SymbolKind::LargeOp {
            if let Some(value) = movable {
                self.movable_limit_operators.insert(id, value);
            }
        } else if named && movable == Some(true) {
            self.movable_limit_operators.insert(id, true);
        }
        id
    }

    fn parse_element_by_name(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Result<NodeId> {
        let source_start = self.event_start + self.source_lead;
        let result = self.parse_element_by_name_inner(name, start);
        if self.source_ranges
            && let Ok(id) = &result
        {
            let source_end = self.reader.buffer_position() as usize + self.source_lead;
            if source_start < source_end {
                self.arena
                    .set_source_range(*id, crate::error::Span::new(source_start, source_end));
            }
            return Ok(*id);
        }
        result
    }

    /// An `<mi>`: a letter, a function name, an ordinary symbol or a bar.
    /// Kept out of `parse_element_by_name_inner`, whose frame each nested
    /// element pays for.
    #[inline(never)]
    fn parse_mi(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Result<NodeId> {
        let attributed = start.len() != name.len();
        let mathvariant = attributed.then(|| get_attr(start, "mathvariant")).flatten();
        let text = self.read_text_content(name)?;
        // A plain variable.
        if let [byte] = text.as_bytes()
            && byte.is_ascii_alphabetic()
            && mathvariant.is_none()
        {
            let sid = self.arena.push_str(&text);
            return Ok(self.arena.push_node(CompactNode::Identifier(sid)));
        }
        if self.mathvariant_style.is_none() && is_lone_greek_capital(&text) {
            let style = mathvariant.as_deref().and_then(mathvariant_to_style);
            // TeX's own capitals are upright (`\Gamma`, not `\varGamma`).
            let text = match style {
                None | Some(TextStyle::Italic) => italic_greek_capitals(&text),
                _ => text,
            };
            let sid = self.arena.push_str(&text);
            let letter = self.arena.push_node(CompactNode::Identifier(sid));
            return Ok(match style {
                None | Some(TextStyle::Italic | TextStyle::Normal) => letter,
                Some(style) => {
                    let span = self.arena.push_children_deferred(&[letter]);
                    self.arena.push_node(CompactNode::Styled(style, span))
                },
            });
        }
        let sid = self.arena.push_str(&text);
        // Bars as identifiers are ordinary symbols, as TeX takes them. An
        // authored U+2223 or U+2225 keeps its code point, upright or not
        // (KaTeX writes `|` and `\|` as those).
        let style = mathvariant.as_deref().and_then(mathvariant_to_style);
        if let "|" | "∣" | "‖" | "∥" = &*text
            && matches!(style, None | Some(TextStyle::Normal | TextStyle::Italic))
        {
            let (glyph, kind) = match &*text {
                "∣" | "∥" => (&*text, SymbolKind::Ordinary),
                "|" => ("|", SymbolKind::Fence),
                _ => ("‖", SymbolKind::Fence),
            };
            let sid = self.arena.push_str(glyph);
            let id = self.arena.push_node(CompactNode::Symbol(kind, sid));
            if self.fence_depth == Some(self.depth) {
                self.fence_marks.push((id, FenceRole::LiteralContent));
            }
            return Ok(id);
        }
        // `\operatorname`, which the writer marks.
        if attributed
            && start.attributes_raw().contains("data-mathema-operator")
            && get_attr(start, "data-mathema-operator").as_deref() == Some("name")
        {
            let sid = self.arena.push_str(&text);
            let id = self.arena.push_node(CompactNode::Identifier(sid));
            self.name_function(id, sid, true);
            return Ok(id);
        }
        // The writer marks a word that is no function `normal`.
        if mathvariant.is_none()
            && self.mathvariant_style.is_none()
            && text.len() > 1
            && crate::unicode::symbols::is_operator_command(&text)
        {
            let id = self.arena.push_node(CompactNode::Identifier(sid));
            self.name_function(id, sid, true);
            return Ok(id);
        }
        // An authored `<mi>�</mi>` stays an identifier: the writer spells a
        // U+FFFD symbol, a character XML cannot hold, as `<mo>`.
        if is_ordinary_symbol(&text) && &*text != "\u{FFFD}" {
            let symbol = self
                .arena
                .push_node(CompactNode::Symbol(SymbolKind::Ordinary, sid));
            let style = mathvariant.as_deref().and_then(mathvariant_to_style);
            return Ok(match style {
                None | Some(TextStyle::Normal | TextStyle::Italic) => symbol,
                Some(style) => {
                    let span = self.arena.push_children_deferred(&[symbol]);
                    self.arena.push_node(CompactNode::Styled(style, span))
                },
            });
        }
        if let Some(variant) = mathvariant
            && let Some(style) = mathvariant_to_style(&variant)
            && self.mathvariant_style != Some(style)
            // Preserve the explicit upright font on a word as well as a variable.
            && (style != TextStyle::Normal
                || self.mathvariant_style.is_some()
                || !text.is_empty() && single_accent_char(&text).is_none_or(has_math_italic))
            && (style != TextStyle::Italic
                || self.mathvariant_style.is_some()
                || text.chars().count() > 1)
        {
            let inner = self.arena.push_node(CompactNode::Identifier(sid));
            let span = self.arena.push_children_deferred(&[inner]);
            return Ok(self.arena.push_node(CompactNode::Styled(style, span)));
        }
        Ok(self.arena.push_node(CompactNode::Identifier(sid)))
    }

    fn parse_element_by_name_inner(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Result<NodeId> {
        match name {
            "mstack" | "mlongdiv" | "msgroup" | "msrow" | "mscarries" | "mscarry" | "msline" => {
                self.style_warning(format!(
                    "MathML <{name}> elementary layout is not represented; child content was kept"
                ))
            },
            "annotation" | "annotation-xml" => self.style_warning(
                "MathML annotation metadata is not represented; the annotation was dropped".into(),
            ),
            _ => {},
        }
        if start.len() == name.len() || (name != "mo" && std::mem::take(&mut self.size_checked)) {
            return self.parse_element_body(name, start);
        }
        let id = if name != "mo"
            && start.attributes_raw().contains('z')
            && let Some(mathsize) = element_mathsize(name, start)
        {
            self.parse_sized_element(name, start, &mathsize)?
        } else {
            self.parse_element_body(name, start)?
        };
        Ok(self.token_or_row_paint(name, start, id))
    }

    fn token_or_row_paint(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
        content: NodeId,
    ) -> NodeId {
        let raw = start.attributes_raw();
        if matches!(
            name,
            "mi" | "mn" | "mo" | "ms" | "mtext" | "mglyph" | "mrow"
        ) && (raw.contains("mathcolor") || raw.contains("mathbackground"))
            && !self.is_empty_style_subtree(content)
        {
            let attrs = MstyleAttributes::read(start);
            return self.apply_style_paint(name, content, &attrs);
        }
        content
    }

    fn apply_style_paint(
        &mut self,
        name: &str,
        content: NodeId,
        attrs: &MstyleAttributes<'_>,
    ) -> NodeId {
        // A background on a style, row or token paints its existing bounds.
        // The AST's color box adds space around the content.
        if !self.ignore_color
            && self
                .mathml_paint("mathbackground", attrs.background.as_deref())
                .is_some()
        {
            self.style_warning(format!(
                "mathbackground on <{name}> was omitted to preserve its layout"
            ));
        }
        self.apply_mathcolor(content, attrs.color.as_deref())
    }

    fn apply_mathcolor(&mut self, content: NodeId, color: Option<&str>) -> NodeId {
        if let Some(color) = self.mathml_paint("mathcolor", color) {
            let color = self.arena.push_str(color);
            return self
                .arena
                .push_css_paint(CompactNode::Color { color, content });
        }
        content
    }

    fn mathml_paint<'v>(&mut self, attribute: &str, value: Option<&'v str>) -> Option<&'v str> {
        let value = value.map(str::trim).filter(|v| !v.is_empty())?;
        if crate::css_colors::paint::is_css_color(value) {
            return Some(value);
        }
        if !self.ignore_color {
            self.style_warning(format!("unsupported {attribute} {value:?} was ignored"));
        }
        None
    }

    // Sized elements can re-enter the dispatcher. Keep its preamble and the
    // larger per-element handlers out of the shared dispatch frame.
    #[inline(never)]
    fn parse_element_body(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Result<NodeId> {
        match name {
            "mn" => self.parse_mn(name),
            "mi" => self.parse_mi(name, start),
            "mo" => self.parse_mo(name, start),
            "mtext" => self.parse_mtext(name, start),
            "ms" => self.parse_ms(start),
            "mglyph" => self.parse_mglyph(name, start),
            "mspace" => Ok(self.mspace(start)),
            "mrow" => self.parse_mrow(start),
            "mfrac" => self.parse_mfrac(start),
            "msqrt" => self.parse_msqrt(name),
            "mroot" => self.parse_mroot(name),
            "msub" => self.parse_msub(name),
            "msup" => self.parse_msup(name),
            "msubsup" => self.parse_msubsup(name),
            "mover" => self.parse_mover(start),
            "munder" => self.parse_munder(start),
            "munderover" => self.parse_munderover(start),
            "mfenced" => self.parse_mfenced(start),
            "mtable" => self.parse_mtable(start),
            "mphantom" => self.parse_mphantom(name),
            "menclose" => self.parse_menclose(start),
            "mstyle" => self.parse_mstyle(start, false),
            "merror" => self.parse_merror(),
            "mpadded" => self.parse_mpadded(name, start),
            "mmultiscripts" => self.parse_multiscripts_element(name),
            "maction" => self.parse_maction(start),
            "semantics" => self.parse_semantics(name),
            "annotation" | "annotation-xml" => self.parse_annotation(name),
            _ => self.parse_other_element(name, start),
        }
    }

    /// `<mn>`: a number.
    fn parse_mn(&mut self, name: &str) -> Result<NodeId> {
        let text = self.read_text_content(name)?;
        let sid = self.arena.push_str(&text);
        Ok(self.arena.push_node(CompactNode::Number(sid)))
    }

    /// `<mo>`: an operator.
    fn parse_mo(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Result<NodeId> {
        let text = self.read_text_content(name)?;
        Ok(self.operator_token(&text, start))
    }

    /// `<mtext>`: text in its `mathvariant`.
    fn parse_mtext(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Result<NodeId> {
        let mathvariant = get_attr(start, "mathvariant")
            .and_then(|variant| mathvariant_to_style(&variant))
            .unwrap_or(TextStyle::Normal);
        let text = self.read_text_content(name)?;
        let sid = self.arena.push_str(&text);
        Ok(self.arena.push_node(CompactNode::Text(mathvariant, sid)))
    }

    /// `<mglyph>`: its `alt` text, as no font can be loaded.
    fn parse_mglyph(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Result<NodeId> {
        // Glyph by font reference; we cannot load arbitrary fonts, so
        // fall back to the `alt` text (or the referenced character).
        let alt = get_attr(start, "alt").unwrap_or_default();
        self.skip_element(name)?;
        let sid = self.arena.push_str(&alt);
        Ok(self
            .arena
            .push_node(CompactNode::Text(TextStyle::Normal, sid)))
    }

    /// `<msqrt>`.
    fn parse_msqrt(&mut self, name: &str) -> Result<NodeId> {
        let id = self.parse_child_id(name)?;
        Ok(self.arena.push_node(CompactNode::Sqrt(id)))
    }

    /// `<mroot>`: its radicand, then its index.
    fn parse_mroot(&mut self, name: &str) -> Result<NodeId> {
        let children = self.parse_children(name)?;
        let (radicand, index) = self.two_child_ids(children);
        Ok(self.arena.push_node(CompactNode::Root { index, radicand }))
    }

    /// `<msub>`.
    fn parse_msub(&mut self, name: &str) -> Result<NodeId> {
        let children = self.parse_children(name)?;
        let (base, sub) = self.two_child_ids(children);
        if let Some(node) = self.scripted_operator(base, sub, NodeId::NONE, false) {
            return Ok(node);
        }
        Ok(self.arena.push_node(CompactNode::Subscript { base, sub }))
    }

    /// `<msup>`.
    fn parse_msup(&mut self, name: &str) -> Result<NodeId> {
        let children = self.parse_children(name)?;
        let (base, sup) = self.two_child_ids(children);
        if let Some(node) = self.scripted_operator(base, NodeId::NONE, sup, false) {
            return Ok(node);
        }
        Ok(self.arena.push_node(CompactNode::Superscript { base, sup }))
    }

    /// `<msubsup>`.
    fn parse_msubsup(&mut self, name: &str) -> Result<NodeId> {
        let children = self.parse_children(name)?;
        let (base, sub, sup) = self.three_child_ids(children);
        if let Some(node) = self.scripted_operator(base, sub, sup, false) {
            return Ok(node);
        }
        Ok(self.arena.push_node(CompactNode::SubSup { base, sub, sup }))
    }

    /// `<mphantom>`.
    fn parse_mphantom(&mut self, name: &str) -> Result<NodeId> {
        let id = self.parse_child_id(name)?;
        Ok(self
            .arena
            .push_node(CompactNode::Phantom(id, PhantomKind::Full)))
    }

    /// `<mpadded>`.
    fn parse_mpadded(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Result<NodeId> {
        let content = self.parse_child_id(name)?;
        Ok(self.padded(start, content))
    }

    /// `<semantics>`: its first child.
    fn parse_semantics(&mut self, name: &str) -> Result<NodeId> {
        let children = self.parse_children(name)?;
        if let Some(&first) = children.first() {
            Ok(first)
        } else {
            Ok(self.empty_row())
        }
    }

    /// `<annotation>` and `<annotation-xml>` outside `<semantics>`: nothing.
    fn parse_annotation(&mut self, name: &str) -> Result<NodeId> {
        let _text = self.read_text_content(name)?;
        Ok(self.empty_row())
    }

    /// Any other element: Content MathML, or the row of its children.
    fn parse_other_element(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Result<NodeId> {
        if content::is_content_element(name) {
            return self.parse_content_element(name, start, false);
        }
        let children = self.parse_children(name)?;
        Ok(self.flatten_ids(&children))
    }

    #[inline(never)]
    fn parse_ms(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        // String literal: render content wrapped in quotes.
        let lquote = get_attr(start, "lquote").unwrap_or_else(|| "\"".into());
        let rquote = get_attr(start, "rquote").unwrap_or_else(|| "\"".into());
        let text = self.read_text_content("ms")?;
        let quoted = format!("{lquote}{text}{rquote}");
        let sid = self.arena.push_str(&quoted);
        Ok(self
            .arena
            .push_node(CompactNode::Text(TextStyle::Normal, sid)))
    }

    #[inline(never)]
    fn parse_mfenced(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        let open = get_attr(start, "open").unwrap_or_else(|| "(".into());
        let close = get_attr(start, "close").unwrap_or_else(|| ")".into());
        let children = self.parse_children("mfenced")?;
        let separators = get_attr(start, "separators");
        let content = self.fenced_content(&children, separators.as_deref().unwrap_or(","))?;
        let open_sid = self.arena.push_str(&open);
        let close_sid = self.arena.push_str(&close);
        Ok(self.arena.push_node(CompactNode::Fenced {
            open: open_sid,
            close: close_sid,
            content,
        }))
    }

    #[inline(never)]
    fn parse_merror(&mut self) -> Result<NodeId> {
        // The writer's form for an undefined LaTeX control sequence:
        // the command's spelling, then one `<mrow>` per possible
        // argument. Only a name the LaTeX reader itself keeps as
        // undefined is read so, never a command it knows or a
        // dangerous primitive; any other error is read as its
        // content.
        let children = self.parse_children("merror")?;
        if let [first, arguments @ ..] = &children[..]
            && let CompactNode::Text(TextStyle::Normal, text) = *self.arena.node(*first)
            && crate::ast::undefined::writes_as_command(self.arena.str_val(text))
        {
            let groups: SmallVec<[NodeId; 4]> = arguments
                .iter()
                .map(|&group| {
                    if matches!(*self.arena.node(group), CompactNode::Row(_)) {
                        group
                    } else {
                        let span = self.arena.push_children_deferred(&[group]);
                        self.arena.push_node(CompactNode::Row(span))
                    }
                })
                .collect();
            let arguments = self.arena.push_children_deferred(&groups);
            return Ok(self.arena.push_node(CompactNode::UndefinedCommand {
                name: text,
                arguments,
            }));
        }
        Ok(self.flatten_ids(&children))
    }

    #[inline(never)]
    fn parse_mrow(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        let attrs = mrow_attributes(start);
        let reflected = match attrs.style.as_deref() {
            Some(style) => has_horizontal_reflection(style),
            None => matches!(attrs.reflect.as_deref(), Some("text" | "math")),
        };
        let mark_start = self.fence_marks.len();
        let runs_start = self.size_runs.len();
        let enclosing = self.fence_depth;
        self.fence_depth = start
            .attributes()
            .all(|attribute| {
                attribute.is_ok_and(|a| {
                    // `arg` names an argument of an `intent`, and nothing else.
                    matches!(a.key.as_ref(), "mathcolor" | "mathbackground" | "arg")
                })
            })
            .then_some(self.depth + 1);
        let previous_variant = self.mathvariant_style;
        if attrs.atom_type == Some(MathAtomType::Op) && attrs.structured_operator.is_some() {
            self.mathvariant_style = Some(TextStyle::Normal);
        }
        let enclosing_names = std::mem::replace(
            &mut self.argument_names,
            attrs.function_application.then_some(ArgumentNames {
                depth: self.depth + 1,
                function: false,
                argument: false,
            }),
        );
        let result = self.read_children("mrow", reflected);
        let names = std::mem::replace(&mut self.argument_names, enclosing_names);
        self.mathvariant_style = previous_variant;
        let (mut children, sized) = result?;
        self.fence_depth = enclosing;
        let fenced = self.recover_fenced_row(&mut children, mark_start, runs_start);
        self.fence_marks.truncate(mark_start);
        if let Some(fenced) = fenced {
            self.size_runs.truncate(runs_start);
            return Ok(fenced);
        }
        self.splice_size_runs(&mut children, runs_start);
        self.size_runs.truncate(runs_start);
        // Exactly what the writer marks: a name it marks, and an argument.
        if let [head, argument] = children[..]
            && names.is_some_and(|names| names.function && names.argument)
            && applied_fast(&self.arena, head) == Applied::Head
            && matches!(
                applied_fast(&self.arena, argument),
                Applied::Operand | Applied::Fence
            )
        {
            // Mathema's mark of a function and its argument, which TeX does
            // not group: the list around takes the two back. Any other row
            // stays one, as grouping can decide what its operators are
            // (`<mrow><mo>-</mo><mi>x</mi></mrow>` is a negation).
            let span = self.arena.push_children_deferred(&children);
            let row = self.arena.push_node(CompactNode::Row(span));
            self.function_application = Some(row);
            Ok(row)
        } else if reflected {
            let content = self.flatten_ids(&children);
            let text_mode =
                attrs.reflect.as_deref() == Some("text") || sized || attrs.explicit_text_size;
            Ok(self
                .arena
                .push_node(CompactNode::Reflect { content, text_mode }))
        } else if let Some(atom_type) = attrs.atom_type
            // MathJax's REL row is a `\bigm` atom only around a sized
            // delimiter; otherwise it classes the operator it wraps.
            && (atom_type != MathAtomType::Rel || self.is_single_scaled(&children))
        {
            let content = self.flatten_ids(&children);
            Ok(self.marked_atom(atom_type, content, &attrs))
        } else if attrs.operator_class == Some(SymbolKind::Ordinary)
            && let [only] = children[..]
            && matches!(
                *self.arena.node(only),
                CompactNode::Overscript { .. }
                    | CompactNode::Underscript { .. }
                    | CompactNode::UnderOver { .. }
            )
            && let Some(atom) = self.ordinary_group(&children)
        {
            // MathJax's ORD row around a stack of another class
            // (`{\overset{a}{=}}`): TeX's ordinary atom.
            Ok(atom)
        } else if let Some(class) = attrs.operator_class
            && let Some(atom) = self.classed_operator(&children, class)
        {
            Ok(atom)
        } else if children.is_empty() && attrs.operator_class == Some(SymbolKind::Ordinary) {
            let empty = self.empty_row();
            Ok(self.empty_ordinary(empty))
        } else if attrs.operator_class == Some(SymbolKind::Ordinary)
            && let Some(atom) = self.ordinary_group(&children)
        {
            // MathJax's ORD row around a group of another atom (`{\sum x}`):
            // TeX's ordinary atom.
            Ok(atom)
        } else {
            let span = self.arena.push_children_deferred(&children);
            let row = self.arena.push_node(CompactNode::Row(span));
            if attrs.movable_limits
                && crate::ast::normalize::is_idotsint_ids(&self.arena, &children)
            {
                self.movable_limit_operators.insert(row, true);
            }
            Ok(row)
        }
    }

    /// The ordinary atom around `children` of an ORD row, unless they are an
    /// ordinary atom already or a stack whose operator the row classes.
    fn ordinary_group(&mut self, children: &[NodeId]) -> Option<NodeId> {
        let content = match children {
            [] => return None,
            [only] => *only,
            _ => self.flatten_ids(children),
        };
        if !crate::ast::atoms::braces_make_ordinary(&self.arena, content)
            && !matches!(
                *self.arena.node(content),
                CompactNode::Space(_) | CompactNode::Row(_)
            )
        {
            return None;
        }
        Some(self.arena.push_node(CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content,
        }))
    }

    /// MathJax's `<mrow data-mjx-texclass="ORD"></mrow>`: TeX's empty ordinary
    /// atom `{}`, around the empty row `empty`. An empty row alone is nothing.
    fn empty_ordinary(&mut self, empty: NodeId) -> NodeId {
        self.arena.push_node(CompactNode::MathAtom {
            atom_type: MathAtomType::Ord,
            content: empty,
        })
    }

    #[inline(never)]
    fn parse_mfrac(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        let children = self.parse_children("mfrac")?;
        let attrs = fraction_attributes(start);
        let bevelled = attrs
            .bevelled
            .is_some_and(|value| is_true_mathml_boolean(&value));
        let thickness = attrs
            .linethickness
            .or_else(|| self.inherited_linethickness.clone().map(Cow::Owned));
        for (attribute, value) in [
            ("numalign", attrs.numalign),
            ("denomalign", attrs.denomalign),
        ] {
            if value.is_some_and(|value| !value.trim().eq_ignore_ascii_case("center")) {
                self.style_warning(format!(
                    "mfrac {attribute} is not represented; the fraction alignment was approximated"
                ));
            }
        }
        let mut rule = None;
        let kind = if bevelled {
            // The shared AST already has a skewed fraction variant,
            // which is the MathML bevelled presentation.
            FractionKind::Skewed
        } else {
            match thickness.as_deref() {
                Some(value) if !value.trim().eq_ignore_ascii_case("medium") => {
                    let size = crate::ast::length::TextSize::declared(
                        crate::ast::nearest_size_scale(self.text_size)
                            .map_or(4, |(index, _)| index),
                    );
                    match rule_thickness(attrs.tex.as_deref(), value, self.own_style(), size) {
                        // No rule: zero (to the scaled point) or, natively,
                        // negative. A TeX dimension keeps its sign.
                        Some(given) if given.is_zero() => FractionKind::NoBar,
                        Some(given) if given.is_negative() && !given.clears_by_multiples() => {
                            FractionKind::NoBar
                        },
                        Some(given) => {
                            rule = Some(given);
                            FractionKind::Normal
                        },
                        None if is_zero_length(value) => FractionKind::NoBar,
                        None => {
                            self.style_warning(format!(
                                "mfrac linethickness=\"{value}\" is not represented; the default fraction rule was used"
                            ));
                            FractionKind::Normal
                        },
                    }
                },
                _ => FractionKind::Normal,
            }
        };
        // A ruled `\genfrac` between delimiters this crate's writer marked.
        let kind = match attrs.fraction.as_deref() {
            Some("delimited") if kind == FractionKind::Normal => FractionKind::Delimited,
            // `\cfrac`, written with its forced display style around it.
            Some("continued") if kind == FractionKind::Normal && rule.is_none() => {
                FractionKind::Continued
            },
            _ => kind,
        };
        let (num, den) = self.two_child_ids(children);
        Ok(self.arena.push_node(CompactNode::Fraction {
            kind,
            num,
            den,
            thickness: rule,
        }))
    }

    #[inline(never)]
    fn parse_mover(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        let accent = get_attr(start, "accent");
        let is_accent = accent.as_deref().is_some_and(is_true_mathml_boolean);
        let movable = !is_accent;
        let child_styles = [
            ScriptChildMode::Script,
            if is_accent {
                ScriptChildMode::Accent
            } else {
                ScriptChildMode::Script
            },
        ];
        let children = self
            .read_children_with_script_modes("mover", false, Some(&child_styles))
            .map(|(children, _)| children)?;
        let (base, over) = self.two_child_ids(children);
        if let Some(node) = self.mathml_accent(
            base,
            over,
            AccentPosition::Above,
            is_accent,
            get_attr(start, "data-mathema-accent-decoration").as_deref(),
        ) {
            return Ok(node);
        }
        if movable && let Some(node) = self.scripted_operator(base, NodeId::NONE, over, true) {
            return Ok(node);
        }
        Ok(self.arena.push_node(CompactNode::Overscript {
            base,
            over,
            movable_limits: movable,
        }))
    }

    #[inline(never)]
    fn parse_munder(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        let accent = get_attr(start, "accentunder");
        let is_accent = accent.as_deref().is_some_and(is_true_mathml_boolean);
        let child_styles = [
            ScriptChildMode::Script,
            if is_accent {
                ScriptChildMode::Accent
            } else {
                ScriptChildMode::Script
            },
        ];
        let children = self
            .read_children_with_script_modes("munder", false, Some(&child_styles))
            .map(|(children, _)| children)?;
        let (base, under) = self.two_child_ids(children);
        if let Some(node) = self.mathml_accent(
            base,
            under,
            AccentPosition::Below,
            is_accent,
            get_attr(start, "data-mathema-accent-decoration").as_deref(),
        ) {
            return Ok(node);
        }
        if !is_accent && let Some(node) = self.scripted_operator(base, under, NodeId::NONE, true) {
            return Ok(node);
        }
        Ok(self.arena.push_node(CompactNode::Underscript {
            base,
            under,
            movable_limits: !is_accent,
        }))
    }

    #[inline(never)]
    fn parse_munderover(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        let accent = get_attr(start, "accent")
            .as_deref()
            .is_some_and(is_true_mathml_boolean);
        let accent_under = get_attr(start, "accentunder")
            .as_deref()
            .is_some_and(is_true_mathml_boolean);
        let child_styles = [
            ScriptChildMode::Script,
            if accent_under {
                ScriptChildMode::Accent
            } else {
                ScriptChildMode::Script
            },
            if accent {
                ScriptChildMode::Accent
            } else {
                ScriptChildMode::Script
            },
        ];
        let children = self
            .read_children_with_script_modes("munderover", false, Some(&child_styles))
            .map(|(children, _)| children)?;
        let (base, under, over) = self.three_child_ids(children);
        // `munderover` has independent `accent` and `accentunder`
        // flags. The public AST stores one accent flag per wrapper,
        // so preserve both flags as nested wrappers when either is
        // present. This also prevents an explicitly movable integral
        // from being collapsed into a default TeX n-ary node.
        if accent || accent_under {
            let inner = self.arena.push_node(CompactNode::Underscript {
                base,
                under,
                movable_limits: !accent_under,
            });
            return Ok(self.arena.push_node(CompactNode::Overscript {
                base: inner,
                over,
                movable_limits: !accent,
            }));
        }
        if let Some(node) = self.scripted_operator(base, under, over, true) {
            return Ok(node);
        }
        Ok(self.arena.push_node(CompactNode::UnderOver {
            base,
            under,
            over,
            movable_limits: true,
        }))
    }

    #[inline(never)]
    fn parse_mtable(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        self.warn_unrepresented_table_attributes(start);
        let table_columns = parse_column_aligns(get_attr(start, "columnalign"));
        let table =
            self.with_table_style(start, true, |p| p.parse_table("mtable", &table_columns))?;
        self.finish_table(start, table)
    }

    /// Warn of the attributes of an `<mtable>` that are not represented.
    /// (Out of [`Self::parse_mtable`], whose frame every nested table keeps
    /// on the stack.)
    fn warn_unrepresented_table_attributes(&mut self, start: &quick_xml::events::BytesStart<'_>) {
        for attribute in [
            "rowalign",
            "columnwidth",
            "equalrows",
            "equalcolumns",
            "side",
            "minlabelspacing",
        ] {
            if get_attr(start, attribute)
                .is_some_and(|value| !table_attribute_is_noop(attribute, &value))
            {
                self.style_warning(format!(
                    "MathML mtable {attribute} is not represented; the table layout was approximated"
                ));
            }
        }
    }

    #[inline(never)]
    fn parse_menclose(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        let (children, sized) = self.read_children("menclose", true)?;
        let content = self.flatten_ids(&children);
        let text_mode = sized || has_explicit_text_size(start);
        Ok(self.menclose(start, content, text_mode))
    }

    #[inline(never)]
    fn parse_maction(&mut self, start: &quick_xml::events::BytesStart<'_>) -> Result<NodeId> {
        let action = get_attr(start, "actiontype").unwrap_or_else(|| "toggle".into());
        let selection_text = get_attr(start, "selection");
        let selection = selection_text
            .as_deref()
            .and_then(|value| value.trim().parse::<usize>().ok())
            .filter(|&value| value > 0)
            .unwrap_or(1);
        let children = self.parse_children("maction")?;
        if !matches!(
            action.trim(),
            "toggle" | "tooltip" | "statusline" | "highlight"
        ) {
            self.style_warning(format!(
                "MathML maction actiontype=\"{action}\" is not interactive here; the selected child was kept"
            ));
        }
        if selection_text.is_some() && selection == 1 && selection_text.as_deref() != Some("1") {
            self.style_warning(
                "MathML maction selection was invalid; the first child was kept".into(),
            );
        }
        if selection > children.len() && !children.is_empty() {
            self.style_warning(format!(
                "MathML maction selection {selection} exceeded the available children; the first child was kept"
            ));
        }
        let index = selection
            .saturating_sub(1)
            .min(children.len().saturating_sub(1));
        if children.len() > 1 || selection != 1 {
            self.style_warning(format!(
                "MathML maction alternate content and interactivity were dropped; child {} was kept",
                index + 1
            ));
        }
        Ok(children
            .get(index)
            .copied()
            .or_else(|| children.first().copied())
            .unwrap_or_else(|| self.empty_row()))
    }

    /// Whether `children`, ignoring empty style rows, is one sized delimiter.
    fn is_single_scaled(&self, children: &[NodeId]) -> bool {
        let mut operands = children
            .iter()
            .copied()
            .filter(|&child| !self.is_empty_style_subtree(child));
        matches!(
            (operands.next(), operands.next()),
            (Some(only), None) if matches!(self.arena.node(only), CompactNode::Scaled { .. })
        )
    }

    /// Apply an mrow's operator class to the single operator it wraps. A bare
    /// `<mo>` of another class becomes a class atom (`\mathord{\lneqq}`); an
    /// operator under `mover`/`munder` (MathJax's extensible arrows) takes the
    /// class itself, so the wrapper keeps writing as `\overset{f}{\to}`.
    /// Returns the atom to use in place of the row, if any.
    fn classed_operator(&mut self, children: &[NodeId], class: SymbolKind) -> Option<NodeId> {
        let mut operands = children
            .iter()
            .copied()
            .filter(|&child| !self.is_empty_style_subtree(child));
        let only = operands.next()?;
        if operands.next().is_some() {
            return None;
        }
        let atom_type = match class {
            SymbolKind::Ordinary => MathAtomType::Ord,
            SymbolKind::BinaryOp => MathAtomType::Bin,
            SymbolKind::Relation => MathAtomType::Rel,
            SymbolKind::Punctuation => MathAtomType::Punct,
            _ => return None,
        };
        match *self.arena.node(only) {
            // A name that is an ordinary atom (amsmath's `\mod`).
            CompactNode::Operator { .. } if class == SymbolKind::Ordinary => {
                Some(self.arena.push_node(CompactNode::MathAtom {
                    atom_type,
                    content: only,
                }))
            },
            // `|`/`‖` already write as ordinary TeX glyphs.
            CompactNode::Symbol(kind, _) if kind != class && kind != SymbolKind::Fence => {
                Some(self.arena.push_node(CompactNode::MathAtom {
                    atom_type,
                    content: only,
                }))
            },
            CompactNode::Overscript { base, .. }
            | CompactNode::Underscript { base, .. }
            | CompactNode::UnderOver { base, .. } => {
                let mut base = base;
                loop {
                    match *self.arena.node(base) {
                        CompactNode::Overscript { base: inner, .. }
                        | CompactNode::Underscript { base: inner, .. }
                        | CompactNode::UnderOver { base: inner, .. } => base = inner,
                        CompactNode::Symbol(_, sid) => {
                            *self.arena.node_mut_in_place(base) = CompactNode::Symbol(class, sid);
                            return None;
                        },
                        _ => return None,
                    }
                }
            },
            _ => None,
        }
    }

    fn marked_atom(
        &mut self,
        atom_type: MathAtomType,
        content: NodeId,
        attrs: &MrowAttributes,
    ) -> NodeId {
        // MathJax's REL class is kept only for `\bigm`, a sized delimiter.
        if atom_type == MathAtomType::Rel
            && !matches!(self.arena.node(content), CompactNode::Scaled { .. })
        {
            return content;
        }
        if atom_type == MathAtomType::Op
            && let Some(form) = attrs.structured_operator
        {
            return self
                .arena
                .push_node(CompactNode::StructuredOperator { content, form });
        }
        let id = self
            .arena
            .push_node(CompactNode::MathAtom { atom_type, content });
        if attrs.movable_limits && atom_type == MathAtomType::Op {
            self.movable_limit_operators.insert(id, true);
        }
        id
    }

    fn parse_empty_element(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Result<NodeId> {
        let source_start = self.event_start + self.source_lead;
        let result = self.parse_empty_element_inner(name, start);
        if self.source_ranges
            && let Ok(id) = &result
        {
            let source_end = self.reader.buffer_position() as usize + self.source_lead;
            if source_start < source_end {
                self.arena
                    .set_source_range(*id, crate::error::Span::new(source_start, source_end));
            }
            return Ok(*id);
        }
        result
    }

    fn parse_empty_element_inner(
        &mut self,
        name: &str,
        start: &quick_xml::events::BytesStart<'_>,
    ) -> Result<NodeId> {
        if name != "mo"
            && start.attributes_raw().contains('z')
            && let Some(mathsize) = element_mathsize(name, start)
            && !std::mem::take(&mut self.size_checked)
        {
            let logical = get_attr(start, SIZE_ATTRIBUTE);
            if logical.is_none() && self.absolute_size(mathsize.trim()).is_none() {
                self.unsupported_size(name);
            } else if let Some(size) = self.font_size(Some(&mathsize), None, logical.as_deref()) {
                let previous = self.enter_font_size(size);
                self.size_checked = true;
                let id = self.parse_empty_element(name, start);
                self.leave_font_size(previous);
                let id = id?;
                self.give_size(id, size);
                return Ok(id);
            }
        }
        match name {
            "mtable" => self.finish_table(start, MathmlTable::default()),
            "mrow" => {
                let attrs = mrow_attributes(start);
                let empty = self.empty_row();
                Ok(if let Some(atom_type) = attrs.atom_type {
                    self.marked_atom(atom_type, empty, &attrs)
                } else if attrs.operator_class == Some(SymbolKind::Ordinary) {
                    self.empty_ordinary(empty)
                } else {
                    empty
                })
            },
            "mo" => {
                let id = self.operator_token("", start);
                Ok(self.token_or_row_paint(name, start, id))
            },
            "mspace" => Ok(self.mspace(start)),
            "mprescripts" => Ok(self.empty_row()),
            "none" => Ok(self.empty_row()),
            "mstyle" => Ok(self.empty_row()),
            "mglyph" => {
                let alt = get_attr(start, "alt").unwrap_or_default();
                let sid = self.arena.push_str(&alt);
                let id = self
                    .arena
                    .push_node(CompactNode::Text(TextStyle::Normal, sid));
                Ok(self.token_or_row_paint(name, start, id))
            },
            _ => {
                if content::is_content_element(name) {
                    return self.parse_content_element(name, start, true);
                }
                Ok(self.empty_row())
            },
        }
    }

    fn read_text_content(&mut self, tag_name: &str) -> Result<Cow<'a, str>> {
        let mut text = Cow::Borrowed("");
        loop {
            let part = match self.reader_read_event()? {
                Event::End(e) if e.local_name().into_inner() == tag_name => break,
                Event::Eof => {
                    self.note_unclosed(tag_name);
                    break;
                },
                Event::Empty(e) if e.local_name().into_inner() == "mglyph" => {
                    get_attr(&e, "alt").map(Cow::Owned)
                },
                Event::Start(e) => {
                    let name = e.local_name().into_inner();
                    let alt = if name == "mglyph" {
                        get_attr(&e, "alt")
                    } else {
                        None
                    };
                    self.skip_element(name)?;
                    alt.map(Cow::Owned)
                },
                event => character_data(event),
            };
            if let Some(part) = part {
                if text.is_empty() {
                    text = part;
                } else if !part.is_empty() {
                    text.to_mut().push_str(&part);
                }
            }
        }
        Ok(collapse_mathml_token_text(text))
    }

    /// Tables start in compact display style and inherit the surrounding
    /// script level. Rows and cells can override either presentation hint.
    fn with_table_style<T>(
        &mut self,
        start: &quick_xml::events::BytesStart<'_>,
        table_root: bool,
        parse: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let previous = self.enter_table_style(start, table_root);
        let result = parse(self);
        (self.style_display, self.style_level) = previous;
        result
    }

    /// Set the style of the table part that `start` opens, and return the
    /// style around it. (Out of [`Self::with_table_style`], whose frame every
    /// nested table keeps on the stack.)
    fn enter_table_style(
        &mut self,
        start: &quick_xml::events::BytesStart<'_>,
        table_root: bool,
    ) -> (bool, i64) {
        let previous = (self.style_display, self.style_level);
        if table_root {
            self.style_display = false;
        }
        if let Some((display, level)) = {
            let attrs = MstyleAttributes::read(start);
            self.scoped_style(attrs.display.as_deref(), attrs.level.as_deref())
        } {
            self.style_display = display;
            self.style_level = level;
        }
        previous
    }

    fn parse_table_cell(&mut self) -> Result<SmallVec<[NodeId; 8]>> {
        let nodes = self.parse_children("mtd")?;
        self.settle_table_cell(nodes)
    }

    /// The children of a table cell as its cell list. (Out of
    /// [`Self::parse_table_cell`], whose frame every nested table keeps on the
    /// stack.)
    fn settle_table_cell(
        &mut self,
        mut nodes: SmallVec<[NodeId; 8]>,
    ) -> Result<SmallVec<[NodeId; 8]>> {
        // The MathML writer represents a cell's inherited TeX style as a
        // leading mstyle. Parsing that mstyle naturally creates one wrapper
        // Row, while LaTeX table cells store the marker directly in their
        // cell Row. Flatten only this marker-bearing wrapper so compact
        // reimport can recognize and remove the environment-provided style.
        if nodes.len() == 1
            && let CompactNode::Row(span) = *self.arena.node(nodes[0])
            && let Some(&CompactNode::StyleSwitch(_)) = self
                .arena
                .children(span)
                .first()
                .map(|&id| self.arena.node(id))
        {
            nodes = self.arena.children(span).iter().copied().collect();
        }
        // A line break directly in a cell list would be a row separator in
        // LaTeX (normalization turns it into a space). A group keeps it a
        // break within the cell, as `{a\\b}` is in a LaTeX cell.
        // A leading style marker stays outside the group.
        let content = usize::from(
            nodes
                .first()
                .is_some_and(|&id| matches!(self.arena.node(id), CompactNode::StyleSwitch(_))),
        );
        if nodes[content..]
            .iter()
            .any(|&id| matches!(self.arena.node(id), CompactNode::Newline))
        {
            let span = self.arena.push_children(&nodes[content..])?;
            let group = self.arena.push_node(CompactNode::Row(span));
            nodes.truncate(content);
            nodes.push(group);
        }
        let marker = self.style_marker_for((self.style_display, self.style_level));
        if marker != 1
            && nodes
                .first()
                .is_some_and(|&id| !matches!(self.arena.node(id), CompactNode::StyleSwitch(_)))
        {
            nodes.insert(0, self.arena.push_node(CompactNode::StyleSwitch(marker)));
        }
        Ok(nodes)
    }

    fn table_warning(&mut self, message: impl Into<String>) {
        self.push_diagnostic(
            Diagnostic {
                kind: DiagnosticKind::Warning,
                message: message.into(),
                span: None,
            },
            DiagnosticCode::ReaderInterpretation,
        );
    }

    /// Lower the standard MathML table rule attributes into the compact
    /// native-array bitmasks. MathML's rowlines/columnlines lists describe
    /// interior boundaries only; a short list repeats its final style.
    fn table_rule_masks(
        &mut self,
        start: &quick_xml::events::BytesStart<'_>,
        rows: usize,
        columns: usize,
    ) -> (u32, u32, RuleDashes, Option<bool>) {
        let mut col_lines = None;
        let mut row_lines = None;
        let mut frame = None;
        let mut col_extension = None;
        let mut row_extension = None;
        let mut dashed_col_extension = None;
        let mut dashed_row_extension = None;
        let mut array_style = None;
        for attr in start.attributes().flatten() {
            let slot = match attr.key.as_ref() {
                "columnlines" => &mut col_lines,
                "rowlines" => &mut row_lines,
                "frame" => &mut frame,
                "data-mathema-col-seps" => &mut col_extension,
                "data-mathema-row-seps" => &mut row_extension,
                "data-mathema-dashed-col-seps" => &mut dashed_col_extension,
                "data-mathema-dashed-row-seps" => &mut dashed_row_extension,
                "data-mathema-array-style" => {
                    let value = unescape_attr(&attr.value);
                    if value.trim().eq_ignore_ascii_case("true") {
                        array_style = Some(true);
                    } else if value.trim().eq_ignore_ascii_case("false") {
                        array_style = Some(false);
                    }
                    continue;
                },
                _ => continue,
            };
            slot.get_or_insert_with(|| unescape_attr(&attr.value).into_owned());
        }
        let frame_style = parse_mathml_rule_style(frame.as_deref().unwrap_or_default());
        if frame_style == MathmlRuleStyle::Invalid {
            self.table_warning("MathML mtable frame has an unrecognized style and was dropped");
        }
        let mut axis_rules =
            |count: usize,
             axis: &str,
             (name, dashed_name),
             list: Option<String>,
             (extension, dashed_extension): (Option<String>, Option<String>)| {
                let mut warn = |message| self.table_warning(message);
                let (mut mask, mut dashed) =
                    parse_mathml_rule_list(list.as_deref(), count, axis, &mut warn);
                let end_bit = if count < 32 { 1u32 << count } else { 0 };
                let exterior = 1 | end_bit;
                if let Some(value) = extension
                    && let Some(extra) =
                        parse_mathml_mask(&value, name, count.saturating_add(1), axis, &mut warn)
                {
                    // Legacy masks can include interior bits. Standard attributes
                    // independently control the interiors and the four frame edges.
                    if list.is_none() {
                        mask |= extra & !exterior;
                    }
                    if frame.is_none() {
                        mask |= extra & exterior;
                    }
                }
                // The extension's dashed edges refine the edges read above.
                if frame.is_none()
                    && let Some(value) = dashed_extension
                    && let Some(extra) = parse_mathml_mask(
                        &value,
                        dashed_name,
                        count.saturating_add(1),
                        axis,
                        &mut warn,
                    )
                {
                    dashed |= extra & exterior & mask;
                }
                if matches!(
                    frame_style,
                    MathmlRuleStyle::Solid | MathmlRuleStyle::Dashed
                ) {
                    mask |= exterior;
                    if frame_style == MathmlRuleStyle::Dashed {
                        dashed |= exterior;
                    }
                    if end_bit == 0 {
                        warn(format!(
                            "MathML {axis} frame boundary {count} exceeds the native 32-boundary mask and was dropped"
                        ));
                    }
                }
                (mask, dashed & mask)
            };
        let (col_seps, dashed_cols) = axis_rules(
            columns,
            "column",
            ("data-mathema-col-seps", "data-mathema-dashed-col-seps"),
            col_lines,
            (col_extension, dashed_col_extension),
        );
        let (row_seps, dashed_rows) = axis_rules(
            rows,
            "row",
            ("data-mathema-row-seps", "data-mathema-dashed-row-seps"),
            row_lines,
            (row_extension, dashed_row_extension),
        );
        let dashes = RuleDashes {
            cols: dashed_cols,
            rows: dashed_rows,
        };
        (col_seps, row_seps, dashes, array_style)
    }

    fn finish_table(
        &mut self,
        start: &quick_xml::events::BytesStart<'_>,
        table: MathmlTable,
    ) -> Result<NodeId> {
        let MathmlTable {
            cells: table_cells,
            row_lengths,
            columns,
            ..
        } = table;
        let stride = columns.len().max(1);
        let total = row_lengths.len() * stride;
        let num_cols = stride as u16;
        let (col_seps, row_seps, dashes, array_style) =
            self.table_rule_masks(start, row_lengths.len(), stride);

        // Alignment entries, generated empty cells, and the array wrapper are
        // all AST nodes. Check the complete generated count before reserving
        // the rectangular cell buffer, so a small node budget cannot be
        // bypassed by a wide ragged table.
        let padding = total.saturating_sub(table_cells.len());
        self.arena
            .ensure_node_budget(columns.len().saturating_add(padding).saturating_add(1))?;

        let mut align_ids: SmallVec<[NodeId; 4]> = SmallVec::new();
        for align in columns {
            align_ids.push(self.arena.push_node(CompactNode::ColAlign(align)));
        }
        let col_aligns = self.arena.push_children_deferred(&align_ids);

        let cells = if table_cells.len() == total {
            self.arena.push_children(&table_cells)?
        } else {
            let mut rectangular = Vec::with_capacity(total);
            let mut offset = 0;
            for &len in &row_lengths {
                rectangular.extend_from_slice(&table_cells[offset..offset + len]);
                rectangular.extend((len..stride).map(|_| self.empty_row()));
                offset += len;
            }
            self.arena.push_children(&rectangular)?
        };
        let authored_stretch = arraystretch_value(start);
        let metadata_row_lengths = if authored_stretch.is_some()
            || row_lengths
                .iter()
                .any(|&length| length != usize::from(num_cols))
        {
            row_lengths.clone()
        } else {
            SmallVec::new()
        };
        let arraystretch_pct = authored_stretch
            .map(|value| (value * 100.0).round().clamp(0.0, 255.0) as u8)
            .unwrap_or(100);
        let array = self.arena.push_node(CompactNode::Array {
            col_aligns,
            cells,
            num_cols,
            arraystretch_pct,
            add_jot: get_attr(start, crate::writer::mathml::JOT_ATTR)
                .is_some_and(|value| value.trim() == "true"),
            array_style: array_style.unwrap_or(false),
            col_seps,
            row_seps,
        });
        self.arena.mark_table_metadata(
            array,
            &metadata_row_lengths,
            authored_stretch,
            usize::from(num_cols),
        );
        if array_style.is_some() || dashes != RuleDashes::default() {
            self.arena.mark_native_array(array, dashes);
        } else if let Some(environment) = array_environment(start, arraystretch_pct) {
            self.arena.mark_array_environment(array, environment);
        }
        Ok(array)
    }

    fn parse_table(
        &mut self,
        parent_tag: &str,
        table_columns: &[ColumnAlign],
    ) -> Result<MathmlTable> {
        let mut table = MathmlTable::default();
        loop {
            self.arena.check_limits()?;
            let event = self.reader_read_event();
            let empty = matches!(event, Ok(Event::Empty(_)));
            match event {
                Ok(Event::Start(e) | Event::Empty(e)) => {
                    let name = e.local_name().into_inner();
                    if name != "mtr" && name != "mlabeledtr" {
                        continue;
                    }
                    if name == "mlabeledtr" {
                        self.style_warning(
                            "MathML mlabeledtr labels are not represented; the row content was kept"
                                .into(),
                        );
                    }
                    if has_mathsize(&e) {
                        self.unsupported_size(name);
                    }
                    let row_count = table.row_lengths.len() + 1;
                    let max_columns = AstArena::MAX_CHILDREN / row_count;
                    if table.columns.len().max(1) > max_columns {
                        return Err(table_length_error());
                    }
                    let length = if empty {
                        0
                    } else {
                        let row_alignments = parse_column_aligns(get_attr(&e, "columnalign"));
                        let inherited = if row_alignments.is_empty() {
                            table_columns
                        } else {
                            &row_alignments
                        };
                        self.with_table_style(&e, false, |p| {
                            p.parse_table_row(name, inherited, max_columns, &mut table)
                        })?
                    };
                    table.row_lengths.push(length);
                },
                Ok(Event::End(e)) if e.local_name().into_inner() == parent_tag => break,
                Ok(Event::Eof) => {
                    self.note_unclosed(parent_tag);
                    break;
                },
                Err(error) => return Err(event_error(parent_tag, error)),
                _ => {},
            }
        }
        Ok(table)
    }

    fn parse_table_row(
        &mut self,
        parent_tag: &str,
        inherited: &[ColumnAlign],
        max_columns: usize,
        table: &mut MathmlTable,
    ) -> Result<usize> {
        let start = table.cells.len();
        let mut label_consumed = parent_tag != "mlabeledtr";
        loop {
            self.checkpoint()?;
            let index = table.cells.len() - start;
            let event = self.reader_read_event();
            if index >= max_columns && past_row_limit(&event)? {
                continue;
            }
            let empty = matches!(event, Ok(Event::Empty(_)));
            let (children, own_alignment, cell_span, boundaries) = match event {
                Ok(Event::Start(e) | Event::Empty(e)) => {
                    let name = e.local_name().into_inner();
                    if name == "mtd" {
                        if get_attr(&e, "rowspan").is_some_and(|value| value.trim() != "1") {
                            self.style_warning(
                                    "MathML mtd rowspan is not represented; the cell was treated as one row"
                                        .into(),
                                );
                        }
                        let mut attributes = table_cell_attributes(&e);
                        if has_mathsize(&e) {
                            self.unsupported_size(name);
                        }
                        let span =
                            parse_column_span(attributes.columnspan.take(), max_columns - index)?;
                        let children = if empty {
                            SmallVec::new()
                        } else {
                            self.with_table_style(&e, false, Self::parse_table_cell)?
                        };
                        let boundaries = cell_boundaries(&mut attributes)?;
                        (children, attributes.columnalign, span, boundaries)
                    } else {
                        let child = if empty {
                            self.parse_empty_element(name, &e)
                        } else {
                            self.parse_element_by_name(name, &e)
                        }?;
                        single_cell(child)
                    }
                },
                Ok(Event::End(e)) if e.local_name().into_inner() == parent_tag => break,
                Ok(Event::Eof) => {
                    self.note_unclosed(parent_tag);
                    break;
                },
                Err(error) => return Err(row_read_error(error)),
                Ok(event) => {
                    let Some(child) = self.row_text(event) else {
                        continue;
                    };
                    single_cell(child)
                },
            };
            // The first cell of `mlabeledtr` is a row label, not a data cell.
            // The shared array model has no label slot, so consume it while
            // retaining the remaining cells in their authored columns.
            if !label_consumed {
                label_consumed = true;
                continue;
            }
            self.push_table_cell(
                table,
                inherited,
                index,
                (children, own_alignment, cell_span, boundaries),
            )?;
        }
        Ok(table.cells.len() - start)
    }

    /// The text between the cells of a table row as a cell, unless it is
    /// whitespace or no character data.
    fn row_text(&mut self, event: Event<'_>) -> Option<NodeId> {
        let text = character_data(event)?;
        if text.trim().is_empty() {
            return None;
        }
        Some(self.classify_text_compact(&text))
    }

    /// Put the cell read at column `index` of a row in `table`, with the
    /// columns it adds. (Out of [`Self::parse_table_row`], whose frame every
    /// nested table keeps on the stack.)
    fn push_table_cell(
        &mut self,
        table: &mut MathmlTable,
        inherited: &[ColumnAlign],
        index: usize,
        item: RowItem,
    ) -> Result<()> {
        let (children, own_alignment, cell_span, (left_boundaries, right_boundaries)) = item;
        let alignment = cell_alignment(inherited, index, own_alignment);
        let new_columns = index + cell_span;
        if new_columns > table.columns.len() {
            self.arena
                .ensure_node_budget(new_columns - table.columns.len())?;
        }
        while table.columns.len() < index + cell_span {
            table.columns.push(alignment);
        }
        let id = if cell_span == 1
            && left_boundaries.is_empty()
            && right_boundaries.is_empty()
            && table.columns[index] == alignment
        {
            let span = self.arena.push_children(&children)?;
            self.arena.push_node(CompactNode::Row(span))
        } else if cell_span == 1 && left_boundaries.is_empty() && right_boundaries.is_empty() {
            let content = self.flatten_ids(&children);
            self.arena
                .push_node(CompactNode::AlignedCell { alignment, content })
        } else {
            let content = self.flatten_ids(&children);
            let left_boundaries = self.arena.push_span_boundaries(&left_boundaries);
            let right_boundaries = self.arena.push_span_boundaries(&right_boundaries);
            self.arena.push_node(CompactNode::SpannedCell {
                alignment,
                span: cell_span as u16,
                left_boundaries,
                right_boundaries,
                content,
            })
        };
        table.cells.push(id);
        if cell_span > 1 {
            if table.span_padding.is_none() {
                self.arena.ensure_node_budget(1)?;
            }
            let padding = *table.span_padding.get_or_insert_with(|| self.empty_row());
            table
                .cells
                .resize(table.cells.len() + cell_span - 1, padding);
        }
        Ok(())
    }

    fn is_empty_row_id(&self, id: NodeId) -> bool {
        matches!(*self.arena.node(id), CompactNode::Row(span) if span.is_empty())
    }

    fn mathml_accent(
        &mut self,
        base: NodeId,
        script: NodeId,
        position: AccentPosition,
        is_accent: bool,
        decoration: Option<&str>,
    ) -> Option<NodeId> {
        // A marker only disambiguates a matching accent; it cannot replace
        // either of the authored operands or change its base's limit policy.
        if !is_accent {
            return None;
        }
        let CompactNode::Symbol(_, sid) = *self.arena.node(script) else {
            return None;
        };
        let glyph = self.arena.str_val(sid);
        let mut ch = single_accent_char(glyph)?;
        let fixed = crate::unicode::symbols::fixed_script_decoration(glyph, position);
        if decoration.is_some_and(|name| name == SCRIPT_MARK || fixed == Some(name)) {
            return Some(self.arena.push_node(match position {
                AccentPosition::Above => CompactNode::Overscript {
                    base,
                    over: script,
                    movable_limits: false,
                },
                AccentPosition::Below => CompactNode::Underscript {
                    base,
                    under: script,
                    movable_limits: false,
                },
            }));
        }
        if ch == '‾' && decoration == Some("combining-macron") {
            ch = '\u{0304}';
        }
        let mut core = base;
        while let CompactNode::Row(span) = *self.arena.node(core) {
            let &[only] = self.arena.children(span) else {
                break;
            };
            core = only;
        }
        if self.movable_limit_operators.get(&core) != Some(&true)
            && !self.named_identifiers.contains(core)
            && let CompactNode::Operator { limits, .. } = self.arena.node_mut_in_place(core)
            && *limits == LimitStyle::Default
        {
            *limits = LimitStyle::AboveBelow;
        }
        let mark = self.arena.attrs(script).and_then(|attrs| attrs.size);
        let id = self.arena.push_node(CompactNode::Accent {
            base,
            accent: ch,
            position,
            // Arrow commands already stretch. Only other marks need the wide variant.
            wide: self.wide_accents.contains(&script)
                && !crate::unicode::symbols::is_arrow_accent(ch),
        });
        if let Some(size) = mark {
            self.arena
                .add_attrs_trusted(id, &NodeAttrs::with_glyph_size(size));
        }
        Some(id)
    }

    /// Script elements place their bounds at the side. Under/over elements
    /// use the core <mo>'s movablelimits value, including through a singleton
    /// row. Named <mo> tokens default to fixed stacking in native MathML.
    fn scripted_operator(
        &mut self,
        mut base: NodeId,
        sub: NodeId,
        sup: NodeId,
        stacked: bool,
    ) -> Option<NodeId> {
        while let CompactNode::Row(span) = *self.arena.node(base) {
            // The three signs of \idotsint have no single core <mo>.
            // An unmarked stack stays fixed, even in inline math.
            if crate::ast::normalize::is_idotsint_ids(&self.arena, self.arena.children(span)) {
                let movable = self.movable_limit_operators.get(&base) == Some(&true);
                return (stacked || movable).then(|| self.stacked_scripts(base, sub, sup, movable));
            }
            let &[core] = self.arena.children(span) else {
                return None;
            };
            base = core;
        }
        // A colour belongs to the core sign alone. Folding it into an n-ary
        // node would also colour the bounds, so retain the embellished base.
        if stacked && matches!(self.arena.node(base), CompactNode::Color { .. }) {
            let core = self.arena.operator_core(base);
            let default = match *self.arena.node(core) {
                CompactNode::Symbol(SymbolKind::LargeOp, sid) => {
                    !crate::unicode::symbols::is_integral_operator(single_accent_char(
                        self.arena.str_val(sid),
                    )?)
                },
                CompactNode::Operator { .. } => false,
                _ => return None,
            };
            let movable = self
                .movable_limit_operators
                .get(&core)
                .copied()
                .unwrap_or(default);
            return Some(self.stacked_scripts(base, sub, sup, movable));
        }
        match *self.arena.node(base) {
            CompactNode::Operator { name, .. } => {
                let identifier = self.named_identifiers.contains(base);
                let movable =
                    || crate::unicode::symbols::operator_has_limits(self.arena.str_val(name));
                // KaTeX chooses the element of `\lim_x` by the style.
                let limits = if identifier && stacked && self.style_display
                    || identifier && !stacked && !self.style_display && movable()
                {
                    LimitStyle::Default
                } else if !stacked {
                    LimitStyle::SubSup
                } else if self.movable_limit_operators.get(&base) == Some(&true) {
                    LimitStyle::Default
                } else {
                    LimitStyle::AboveBelow
                };
                *self.arena.node_mut_in_place(base) = CompactNode::Operator { name, limits };
                Some(self.make_script_pair(base, sub, sup))
            },
            CompactNode::MathAtom {
                atom_type: MathAtomType::Op,
                ..
            } => {
                let movable = self.movable_limit_operators.get(&base) == Some(&true);
                if !stacked && !movable {
                    return Some(self.make_script_pair(base, sub, sup));
                }
                // Native MathML needs separate tags in compact and display
                // styles when a compound base has no core <mo>.
                Some(self.stacked_scripts(base, sub, sup, movable))
            },
            CompactNode::StructuredOperator { content, form } => {
                let expected_stacked = match form.limit_style() {
                    LimitStyle::AboveBelow => true,
                    LimitStyle::Default => self.style_display,
                    LimitStyle::SubSup => false,
                };
                // A movable operator legitimately uses msub in inline MathML.
                // Keep its original form when the visible placement agrees.
                if expected_stacked != stacked {
                    let effective = if stacked {
                        LimitStyle::AboveBelow
                    } else {
                        LimitStyle::SubSup
                    };
                    *self.arena.node_mut_in_place(base) = CompactNode::StructuredOperator {
                        content,
                        form: OperatorNameForm::Starred(effective),
                    };
                }
                Some(self.make_script_pair(base, sub, sup))
            },
            CompactNode::Symbol(SymbolKind::LargeOp, sid) => {
                let text = crate::unicode::operators::trim_operator(self.arena.str_val(sid));
                let op = text.chars().next()?;
                if text.len() != op.len_utf8() {
                    return None;
                }
                let integral = crate::unicode::symbols::is_integral_operator(op);
                let movable = self
                    .movable_limit_operators
                    .get(&base)
                    .copied()
                    .unwrap_or(!integral);
                let limits = if !stacked {
                    LimitStyle::SubSup
                } else if !movable {
                    LimitStyle::AboveBelow
                } else if integral && (sub.is_some() || sup.is_some()) {
                    // The generic MathML under/over node can express an
                    // explicitly movable integral, unlike a default TeX n-ary.
                    // A present limit is set, even an empty one, and the
                    // LaTeX reader reads `\intop_{}` so too.
                    return None;
                } else {
                    LimitStyle::Default
                };
                let sign = self
                    .arena
                    .attrs(base)
                    .map(|attrs| (attrs.size, attrs.stretchy));
                let id = self.make_nary(op, sub, sup, limits);
                if let Some((size, stretchy)) = sign {
                    if let Some(size) = size {
                        self.arena
                            .add_attrs_trusted(id, &NodeAttrs::with_glyph_size(size));
                    }
                    // The n-ary's sign keeps its author's stretch.
                    if stretchy {
                        self.arena.add_attrs_trusted(id, &NodeAttrs::stretched());
                        self.stretched.push(id);
                    }
                }
                Some(id)
            },
            _ => None,
        }
    }

    fn stacked_scripts(&mut self, base: NodeId, sub: NodeId, sup: NodeId, movable: bool) -> NodeId {
        let node = match (sub.is_some(), sup.is_some()) {
            (true, true) => CompactNode::UnderOver {
                base,
                under: sub,
                over: sup,
                movable_limits: movable,
            },
            (true, false) => CompactNode::Underscript {
                base,
                under: sub,
                movable_limits: movable,
            },
            (false, true) => CompactNode::Overscript {
                base,
                over: sup,
                movable_limits: movable,
            },
            (false, false) => return base,
        };
        self.arena.push_node(node)
    }

    fn make_nary(&mut self, op: char, sub: NodeId, sup: NodeId, limits: LimitStyle) -> NodeId {
        let body = self.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
        self.arena.push_node(CompactNode::Nary {
            op,
            sub,
            sup,
            body,
            limits,
        })
    }

    fn optional_script_id(&self, id: Option<&NodeId>) -> NodeId {
        id.copied()
            .filter(|&id| !self.is_empty_row_id(id))
            .unwrap_or(NodeId::NONE)
    }

    fn apply_script_pair(&mut self, base: NodeId, pair: &[NodeId]) -> NodeId {
        let sub = self.optional_script_id(pair.first());
        let sup = self.optional_script_id(pair.get(1));
        self.make_script_pair(base, sub, sup)
    }

    fn make_script_pair(&mut self, base: NodeId, sub: NodeId, sup: NodeId) -> NodeId {
        match (sub == NodeId::NONE, sup == NodeId::NONE) {
            (false, false) => self.arena.push_node(CompactNode::SubSup { base, sub, sup }),
            (false, true) => self.arena.push_node(CompactNode::Subscript { base, sub }),
            (true, false) => self.arena.push_node(CompactNode::Superscript { base, sup }),
            (true, true) => base,
        }
    }

    fn finish_multiscripts(
        &mut self,
        base: NodeId,
        post: &[NodeId],
        has_pre: bool,
        pre: &[NodeId],
    ) -> NodeId {
        let base = self.function_argument(base);
        let no_pre = !has_pre || pre.iter().all(|&id| self.is_empty_row_id(id));
        // One pair of scripts and no prescripts is an `msubsup`: a large
        // operator takes them as its limits, as there.
        if no_pre && (1..=2).contains(&post.len()) {
            let sub = self.optional_script_id(post.first());
            let sup = self.optional_script_id(post.get(1));
            if (sub != NodeId::NONE || sup != NodeId::NONE)
                && let Some(node) = self.scripted_operator(base, sub, sup, false)
            {
                return node;
            }
        }
        let base = self.apply_script_pair(base, post);
        if has_pre {
            let pre_sub = self.optional_script_id(pre.first());
            let pre_sup = self.optional_script_id(pre.get(1));
            if pre_sub != NodeId::NONE || pre_sup != NodeId::NONE {
                return self.arena.push_node(CompactNode::PreScripts {
                    base,
                    pre_sub,
                    pre_sup,
                });
            }
        }
        base
    }

    fn skip_element_body(&mut self, tag_name: &str) -> Result<()> {
        let mut nested = 0usize;
        loop {
            self.checkpoint()?;
            match self.reader_read_event() {
                Ok(Event::Start(e)) => {
                    if e.local_name().into_inner() == tag_name {
                        nested += 1;
                    }
                },
                Ok(Event::End(e)) => {
                    if e.local_name().into_inner() == tag_name {
                        if nested == 0 {
                            break;
                        }
                        nested -= 1;
                    }
                },
                Ok(Event::Eof) => {
                    self.note_unclosed(tag_name);
                    break;
                },
                Err(e) => return Err(event_error(tag_name, e)),
                _ => continue,
            }
        }
        Ok(())
    }

    fn parse_multiscripts_element(&mut self, parent_tag: &str) -> Result<NodeId> {
        self.depth += 1;
        if self.depth > MAX_PARSE_DEPTH {
            return Err(Error::MathmlParse {
                message: format!(
                    "maximum nesting depth ({MAX_PARSE_DEPTH}) exceeded in <{parent_tag}>"
                ),
            });
        }

        let mut base = NodeId::NONE;
        let mut seen_base = false;
        let mut post: SmallVec<[NodeId; 4]> = SmallVec::new();
        let mut pre: SmallVec<[NodeId; 4]> = SmallVec::new();
        let mut in_pre = false;

        loop {
            self.checkpoint()?;
            match self.child_event(parent_tag) {
                Ok(Event::Start(e)) => {
                    let name = e.local_name().into_inner();
                    if name == "mprescripts" {
                        in_pre = true;
                        self.skip_element_body("mprescripts")?;
                    } else {
                        let previous = seen_base
                            .then(|| self.enter_script_child_style(parent_tag, 1))
                            .flatten();
                        let id = self.parse_element_by_name(name, &e)?;
                        let id = self.function_argument(id);
                        self.restore_style(previous);
                        if !seen_base {
                            base = id;
                            seen_base = true;
                        } else if in_pre {
                            pre.push(id);
                        } else {
                            post.push(id);
                        }
                    }
                },
                Ok(Event::Empty(e)) => {
                    let name = e.local_name().into_inner();
                    if name == "mprescripts" {
                        in_pre = true;
                    } else {
                        let previous = seen_base
                            .then(|| self.enter_script_child_style(parent_tag, 1))
                            .flatten();
                        let id = self.parse_empty_element(name, &e)?;
                        self.restore_style(previous);
                        if !seen_base {
                            base = id;
                            seen_base = true;
                        } else if in_pre {
                            pre.push(id);
                        } else {
                            post.push(id);
                        }
                    }
                },
                Ok(Event::End(e)) => {
                    if e.local_name().into_inner() == parent_tag {
                        break;
                    }
                },
                Ok(Event::Eof) => {
                    self.note_unclosed(parent_tag);
                    break;
                },
                Err(e) => return Err(event_error(parent_tag, e)),
                Ok(event) => {
                    let Some(text) = character_data(event) else {
                        continue;
                    };
                    if !text.trim().is_empty() {
                        let previous = seen_base
                            .then(|| self.enter_script_child_style(parent_tag, 1))
                            .flatten();
                        let id = self.classify_text_compact(&text);
                        self.restore_style(previous);
                        if !seen_base {
                            base = id;
                            seen_base = true;
                        } else if in_pre {
                            pre.push(id);
                        } else {
                            post.push(id);
                        }
                    }
                },
            }
        }

        self.depth -= 1;
        if !seen_base {
            base = self.empty_row();
        }
        Ok(self.finish_multiscripts(base, &post, in_pre, &pre))
    }
}

// ---------------------------------------------------------------------------
// Helpers (no arena access needed)
// ---------------------------------------------------------------------------

/// A set of nodes, one bit each.
#[derive(Default)]
struct NodeSet(Vec<u64>);

impl NodeSet {
    fn insert(&mut self, id: NodeId) {
        let at = id.index();
        if self.0.len() <= at / 64 {
            self.0.resize(at / 64 + 1, 0);
        }
        self.0[at / 64] |= 1 << (at % 64);
    }

    fn contains(&self, id: NodeId) -> bool {
        let at = id.index();
        self.0
            .get(at / 64)
            .is_some_and(|word| word & (1 << (at % 64)) != 0)
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Remove `id`, saying whether it was in the set.
    fn remove(&mut self, id: NodeId) -> bool {
        let at = id.index();
        let Some(word) = self.0.get_mut(at / 64) else {
            return false;
        };
        let bit = 1 << (at % 64);
        let had = *word & bit != 0;
        *word &= !bit;
        had
    }
}

#[inline]
/// Whether an element's children are a list, rather than arguments.
/// A colon in character data or an attribute does not qualify an element
/// name. Look back only over the potential prefix, even for repeated colons.
fn has_prefixed_element(xml: &str) -> bool {
    use nom::FindSubstring;
    let mut bytes = xml.as_bytes();
    while let Some(at) = bytes.find_substring(":") {
        let delimiter = bytes[..at].iter().rev().find(|&&b| {
            b.is_ascii_whitespace() || matches!(b, b'<' | b'>' | b'/' | b':' | b'=' | b'\'' | b'"')
        });
        if delimiter == Some(&b'<') {
            return true;
        }
        bytes = &bytes[at + 1..];
    }
    false
}

fn is_list(tag: &str) -> bool {
    matches!(
        tag,
        "math"
            | "mrow"
            | "mstyle"
            | "msqrt"
            | "mtd"
            | "mpadded"
            | "mphantom"
            | "menclose"
            | "merror"
    )
}

/// Whether a lone letter is italic in `<mi>` (MathML Core, appendix C.1).
pub(crate) fn has_math_italic(ch: char) -> bool {
    matches!(ch, '\u{131}' | '\u{237}')
        || crate::unicode::fonts::styled_char(ch, TextStyle::Italic).is_some()
}

fn is_true_mathml_boolean(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case("true")
}

/// Parse MathML's absolute or relative scriptlevel syntax. Invalid values are
/// ignored by the caller, just as an unsupported presentation hint would be.
/// The parser keeps levels above scriptscript until the final TeX-style marker
/// is selected, so a later relative decrement still has its authored meaning.
fn parse_scriptlevel(value: &str, current: i64) -> Option<i64> {
    let value = value.trim();
    let (sign, digits) = match value.as_bytes().first().copied() {
        Some(b'+') => (1i8, &value[1..]),
        Some(b'-') => (-1i8, &value[1..]),
        _ => (0i8, value),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let amount = digits.parse::<i64>().ok()?;
    Some(match sign {
        1 => current.saturating_add(amount),
        -1 => current.saturating_sub(amount).max(0),
        _ => amount,
    })
}

/// Read the writer's narrowly scoped table multiplier marker. The value is
/// expressed as a percentage so it remains independent of the current MathML
/// font size and can be reconstructed without guessing from `scriptlevel`.
fn arraystretch_value(start: &quick_xml::events::BytesStart<'_>) -> Option<f64> {
    let value = get_attr(start, "data-mathema-arraystretch")?;
    let value = value.trim().strip_suffix('%')?.trim();
    let value = value.parse::<f64>().ok()?;
    value.is_finite().then_some(value / 100.0)
}

fn array_environment(
    start: &quick_xml::events::BytesStart<'_>,
    arraystretch_pct: u8,
) -> Option<MatrixKind> {
    match get_attr(start, "data-mathema-array-environment")?.trim() {
        "matrix" if arraystretch_pct == 100 => Some(MatrixKind::Matrix),
        "smallmatrix" if arraystretch_pct == 50 => Some(MatrixKind::SmallMatrix),
        _ => None,
    }
}

fn has_explicit_text_size(start: &quick_xml::events::BytesStart<'_>) -> bool {
    get_attr(start, "displaystyle").is_some_and(|v| v.trim().eq_ignore_ascii_case("false"))
        && get_attr(start, "scriptlevel").is_some_and(|v| {
            let n = v.trim();
            !n.is_empty() && n.bytes().all(|b| b == b'0')
        })
}

/// Read the supported, single horizontal CSS transform. Other declarations
/// (such as CSS variables) are not transforms on this element.
fn has_horizontal_reflection(style: &str) -> bool {
    let mut reflected = false;
    let mut important = false;
    for declaration in style.split(';') {
        let Some((property, value)) = declaration.split_once(':') else {
            continue;
        };
        if !property.trim().eq_ignore_ascii_case("transform") {
            continue;
        }
        let (value, priority) = match value.rsplit_once('!') {
            Some((value, priority)) if priority.trim().eq_ignore_ascii_case("important") => {
                (value, true)
            },
            _ => (value, false),
        };
        if important && !priority {
            continue;
        }
        important = priority;
        reflected = value
            .trim()
            .strip_suffix(')')
            .and_then(|v| v.split_once('('))
            .is_some_and(|(name, arg)| {
                name.eq_ignore_ascii_case("scaleX") && arg.trim().parse::<f64>() == Ok(-1.0)
            });
    }
    reflected
}

#[derive(Default)]
struct OperatorAttributes {
    movable_limits: Option<bool>,
    /// `largeop="true"`, which makes an unlisted glyph a large operator.
    largeop: bool,
    /// `largeop="false"`, the size of `\smallint`.
    smallop: bool,
    has_size: bool,
    symbol_kind: Option<SymbolKind>,
    named_operator: bool,
    texclass_op: bool,
    fenced: bool,
    form: FenceRole,
    constrained: bool,
    fixed_literal: bool,
    stretchy: bool,
    non_fence: bool,
    minsize: Option<f64>,
    maxsize: Option<f64>,
    zero_lspace: bool,
    zero_rspace: bool,
    separator: bool,
    thick: bool,
}

impl OperatorAttributes {
    /// The `\big`-family scale factor of an operator whose `minsize` and
    /// `maxsize` fix it at one of the four TeX sizes. MathJax's sizes and the
    /// plain scale factors (`1.8em` for `\Big`, …) are both recognized.
    fn big_delim_factor(&self) -> Option<Rational> {
        let (Some(min), Some(max)) = (self.minsize, self.maxsize) else {
            return None;
        };
        if (min - max).abs() > 1e-6 {
            return None;
        }
        crate::ast::BIG_DELIM_SIZES
            .iter()
            .find(|size| {
                (min - size.mathjax_em).abs() < 5e-3 || (min - size.scale.as_f64()).abs() < 5e-3
            })
            .map(|size| size.scale)
    }

    fn fence_role(&self) -> FenceRole {
        if self.constrained || self.fixed_literal {
            FenceRole::Constrained
        } else {
            self.form
        }
    }
}

/// The LaTeX delimiter scanner accepts a single glyph or a null delimiter.
fn writable_middle(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_none_or(|c| {
        chars.as_str().is_empty()
            && !c.is_ascii_alphanumeric()
            && !c.is_whitespace()
            && !c.is_control()
            && !matches!(c, '%' | '#' | '$' | '&' | '~' | '^' | '_' | '.')
    })
}

fn table_attribute_is_noop(name: &str, value: &str) -> bool {
    let value = value.trim();
    match name {
        "equalrows" | "equalcolumns" => value.eq_ignore_ascii_case("false"),
        "columnwidth" => value
            .split_ascii_whitespace()
            .all(|item| item.eq_ignore_ascii_case("auto")),
        _ => false,
    }
}

/// A plus-zero `mpadded` adjustment leaves the corresponding inherited
/// dimension unchanged. Other values affect layout and are reported.
fn mpadded_attribute_is_noop(value: &str) -> bool {
    let value = value.trim();
    is_signed(value) && is_zero_length(&value[1..])
}

/// The attributes of an `mpadded` that paint, which no padding node keeps.
fn paint_attributes<'a>(
    start: &'a quick_xml::events::BytesStart<'_>,
    ignore_color: bool,
) -> impl Iterator<Item = &'static str> + 'a {
    // Colors that are ignored lose nothing.
    let colors: &[&'static str] = if ignore_color {
        &["style"]
    } else {
        &["mathcolor", "mathbackground", "style"]
    };
    colors.iter().copied().filter(move |attribute| {
        get_attr(start, attribute).is_some_and(|value| {
            !value.trim().is_empty()
                && !(ignore_color && *attribute == "style" && only_colors(&value))
        })
    })
}

/// Whether a `style` sets nothing but colors.
fn only_colors(style: &str) -> bool {
    !css::cascade(style).unpainted
}

/// The paint of an `mpadded` style that is a color box's padding: the
/// padding Mathema's writer spells (`padding: 0.3em`) on every side, with
/// colors at most, each as CSS selects it ([`css::cascade`]). A paint of
/// `None` is not set; `Some(None)` is reset to none.
struct ColorboxStyle<'a> {
    color: Option<Option<Cow<'a, str>>>,
    background: Option<Option<Cow<'a, str>>>,
    /// Declarations dropped as no color, for a warning.
    invalid_color: Option<&'a str>,
    invalid_background: Option<&'a str>,
}

/// A paint the cascade selects: `None` for one it does not set,
/// `Some(None)` for none, and an `Err` for a valid value no color box
/// represents (`var(--c)`).
#[allow(clippy::option_option)]
fn selected_paint(
    paint: Option<css::Paint<'_>>,
) -> std::result::Result<Option<Option<Cow<'_, str>>>, ()> {
    Ok(match paint {
        None => None,
        Some(css::Paint::None) => Some(None),
        Some(css::Paint::Color(color)) => Some(Some(color)),
        Some(css::Paint::Other(_)) => return Err(()),
    })
}

fn colorbox_style(style: &str) -> Option<ColorboxStyle<'_>> {
    let cascaded = css::cascade(style);
    let expected = COLORBOX_PADDING
        .split_once(':')
        .map(|(_, value)| css::cascade(&format!("padding:{value}")).padding);
    if cascaded.other || Some(cascaded.padding) != expected {
        return None;
    }
    Some(ColorboxStyle {
        color: selected_paint(cascaded.color).ok()?,
        background: selected_paint(cascaded.background).ok()?,
        invalid_color: cascaded.invalid_color,
        invalid_background: cascaded.invalid_background,
    })
}

/// An `mpadded` value that changes its dimension relatively (`+0.1em`).
fn is_signed(value: &str) -> bool {
    matches!(value.trim_start().as_bytes().first(), Some(b'+' | b'-'))
}

/// An `mpadded` value that sets its dimension to zero.
fn padding_is_zero(value: &str) -> bool {
    !is_signed(value) && is_zero_length(value)
}

/// A null delimiter or one glyph that TeX accepts after `\big`, the same set
/// the LaTeX reader accepts. Any other sized operator stays an operator.
fn big_delim_glyph(text: &str) -> bool {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (None, _) => true,
        (Some(ch), None) => crate::unicode::symbols::is_tex_delimiter(ch),
        _ => false,
    }
}

fn known_fence_endpoint(text: &str) -> bool {
    if matches!(text, "" | "/" | "\\" | "|" | "‖" | "∣" | "∥") {
        return true;
    }
    let mut chars = text.chars();
    chars.next().is_some_and(|ch| {
        chars.as_str().is_empty()
            && (crate::unicode::operators::is_stretchy(ch)
                || matches!(
                    classify_mo(text),
                    SymbolKind::Open | SymbolKind::Close | SymbolKind::Fence
                ))
    })
}

#[inline]
fn is_vertical_bar(text: &str) -> bool {
    matches!(text, "|" | "‖" | "∣" | "∥")
}

fn fence_attr_value(raw: &str) -> std::borrow::Cow<'_, str> {
    if raw.contains('&') {
        unescape_attr(raw)
    } else {
        raw.into()
    }
}

/// The class atom that gives a symbol of `kind` its class.
fn compound_atom_type(kind: SymbolKind) -> Option<MathAtomType> {
    Some(match kind {
        SymbolKind::Ordinary => MathAtomType::Ord,
        SymbolKind::BinaryOp => MathAtomType::Bin,
        SymbolKind::Punctuation => MathAtomType::Punct,
        SymbolKind::Open => MathAtomType::Open,
        SymbolKind::Close => MathAtomType::Close,
        _ => return None,
    })
}

/// Read the small attribute subset used by an operator in one pass. Attribute
/// values still use the same entity resolver as the general path.
fn operator_attributes(
    start: &quick_xml::events::BytesStart<'_>,
    inspect_fences: bool,
) -> OperatorAttributes {
    let mut result = OperatorAttributes::default();
    for attr in start.attributes().flatten() {
        match attr.key.as_ref() {
            "fence" if inspect_fences => {
                let value = fence_attr_value(&attr.value);
                let value = value.trim();
                result.non_fence = value.eq_ignore_ascii_case("false");
                result.fenced = value.eq_ignore_ascii_case("true");
            },
            "stretchy" => {
                let value = fence_attr_value(&attr.value);
                let value = value.trim();
                result.stretchy = value.eq_ignore_ascii_case("true");
                if inspect_fences {
                    result.fixed_literal = value.eq_ignore_ascii_case("false");
                    result.constrained |= !result.fixed_literal && !result.stretchy;
                }
            },
            "symmetric" if inspect_fences => {
                result.constrained |= !fence_attr_value(&attr.value)
                    .trim()
                    .eq_ignore_ascii_case("true");
            },
            "form" if inspect_fences => {
                let value = fence_attr_value(&attr.value);
                result.form = match value.trim() {
                    s if s.eq_ignore_ascii_case("prefix") => FenceRole::Prefix,
                    s if s.eq_ignore_ascii_case("infix") => FenceRole::Infix,
                    s if s.eq_ignore_ascii_case("postfix") => FenceRole::Postfix,
                    _ => FenceRole::Constrained,
                };
            },
            key @ ("minsize" | "maxsize") => {
                let value = fence_attr_value(&attr.value);
                let em = value
                    .trim()
                    .strip_suffix("em")
                    .and_then(|number| number.trim().parse::<f64>().ok())
                    .filter(|em| em.is_finite());
                if key == "minsize" {
                    result.minsize = em;
                } else {
                    result.maxsize = em;
                }
                result.constrained |= inspect_fences;
            },
            "lspace" | "rspace" => {
                let value = fence_attr_value(&attr.value);
                let zero = is_zero_length(&value);
                if attr.key.as_ref() == "lspace" {
                    result.zero_lspace = zero;
                } else {
                    result.zero_rspace = zero;
                    // MathJax's `\bmod`.
                    result.thick = matches!(value.trim(), "thickmathspace" | "0.2778em");
                }
                result.constrained |= inspect_fences;
            },
            "mathsize" => {
                result.has_size = true;
                result.constrained |= inspect_fences;
            },
            "style" | "mathvariant" | "mathcolor" | "mathbackground" | "class" | "displaystyle"
            | "scriptlevel"
                if inspect_fences =>
            {
                result.constrained = true;
            },
            "largeop" => {
                let value = fence_attr_value(&attr.value);
                result.largeop = value.trim().eq_ignore_ascii_case("true");
                result.smallop = value.trim().eq_ignore_ascii_case("false");
            },
            "movablelimits" => {
                if result.movable_limits.is_none() {
                    result.movable_limits = match unescape_attr(&attr.value).as_ref() {
                        "true" => Some(true),
                        "false" => Some(false),
                        _ => None,
                    };
                }
            },
            "separator" => {
                result.separator = unescape_attr(&attr.value)
                    .trim()
                    .eq_ignore_ascii_case("true");
            },
            "data-mathema-operator" => {
                result.named_operator = unescape_attr(&attr.value) == "name";
            },
            "data-mjx-texclass" => {
                let class = unescape_attr(&attr.value);
                result.texclass_op = class == "OP";
                result.symbol_kind = crate::unicode::operators::texclass_kind(&class);
            },
            _ => {},
        }
    }
    result
}

/// The thickness of an `mfrac` rule in `style`, the fraction's own. Mathema's
/// writer keeps a TeX length MathML lacks in
/// [`LINETHICKNESS_ATTRIBUTE`](crate::writer::mathml::LINETHICKNESS_ATTRIBUTE)
/// beside the `linethickness` it writes for it in that style; the TeX length
/// counts only while the visible value still equals that spelling as a
/// number (`1.0em` for `1em`), so an edited `linethickness` wins over a
/// stale marker.
/// The attributes `<mfrac>` reads, decoded in one pass; each keeps the
/// first of a repeated name, as `get_attr` does.
#[derive(Default)]
struct FractionAttributes<'a> {
    bevelled: Option<Cow<'a, str>>,
    linethickness: Option<Cow<'a, str>>,
    numalign: Option<Cow<'a, str>>,
    denomalign: Option<Cow<'a, str>>,
    /// The TeX dimension this crate's writer keeps beside `linethickness`.
    tex: Option<Cow<'a, str>>,
    /// The fraction kind this crate's writer marked.
    fraction: Option<Cow<'a, str>>,
}

fn fraction_attributes<'a>(start: &'a quick_xml::events::BytesStart<'_>) -> FractionAttributes<'a> {
    let mut result = FractionAttributes::default();
    if start.attributes_raw().is_empty() {
        return result;
    }
    for attr in start.attributes().with_checks(false).flatten() {
        let slot = match attr.key.as_ref() {
            "bevelled" => &mut result.bevelled,
            "linethickness" => &mut result.linethickness,
            "numalign" => &mut result.numalign,
            "denomalign" => &mut result.denomalign,
            crate::writer::mathml::LINETHICKNESS_ATTRIBUTE => &mut result.tex,
            crate::writer::mathml::FRACTION_ATTRIBUTE => &mut result.fraction,
            _ => continue,
        };
        if slot.is_none() {
            *slot = Some(attr_text(attr.value));
        }
    }
    result
}

/// The rule thickness of `<mfrac linethickness="value">`, or the TeX
/// dimension in `marker` where it is what `value` shows.
fn rule_thickness(
    marker: Option<&str>,
    value: &str,
    style: crate::ast::style::MathStyle,
    size: crate::ast::length::TextSize,
) -> Option<crate::ast::RuleThickness> {
    use crate::ast::RuleThickness;
    let visible = RuleThickness::parse_mathml(value);
    // The marker as TeX scans it, held at this size, and only refining
    // what is visible.
    if let Some(tex) = marker.and_then(RuleThickness::parse_tex_length)
        && tex.fits_tex(size)
        && visible.is_some_and(|visible| tex.refines(visible, style, size))
    {
        return Some(tex);
    }
    visible
}

/// Whether a MathML length (`0`, `0em`, `0.0pt`, …) is zero.
fn is_zero_length(value: &str) -> bool {
    parse_length(value).is_some_and(|length| match length {
        MathLength::FontRelative(r)
        | MathLength::Absolute(r)
        | MathLength::Percent(r)
        | MathLength::Multiple(r) => r.num == 0,
    })
}

#[derive(Default)]
struct MrowAttributes {
    reflect: Option<String>,
    /// `data-mjx-texclass` naming an operator class (ORD/BIN/REL/PUNCT), as
    /// MathJax writes around a single classed operator (`\mathord{\lneqq}`,
    /// `\xrightarrow{f}`).
    operator_class: Option<SymbolKind>,
    style: Option<String>,
    atom_type: Option<MathAtomType>,
    structured_operator: Option<OperatorNameForm>,
    movable_limits: bool,
    explicit_text_size: bool,
    /// The only attribute is the `intent` of a function application.
    function_application: bool,
}

/// Read presentation attributes needed by an mrow in one pass. Unknown
/// attributes remain ignored as before, while known values retain entity
/// decoding and the existing case-sensitive comparisons.
fn mrow_attributes(start: &quick_xml::events::BytesStart<'_>) -> MrowAttributes {
    let mut result = MrowAttributes::default();
    let mut display = None;
    let mut scriptlevel = None;
    let mut count = 0usize;
    // Malformed and repeated attributes, otherwise skipped, count.
    for attr in start.attributes() {
        count += 1;
        let Ok(attr) = attr else {
            continue;
        };
        match attr.key.as_ref() {
            "intent" => {
                let value: &str = attr.value.as_ref();
                result.function_application = value == FUNCTION_INTENT
                    || value.contains('&') && unescape_attr(value) == FUNCTION_INTENT;
            },
            "data-mathema-reflect" if result.reflect.is_none() => {
                result.reflect = Some(unescape_attr(&attr.value).into_owned());
            },
            "style" if result.style.is_none() => {
                result.style = Some(unescape_attr(&attr.value).into_owned());
            },
            "data-mjx-texclass" => {
                let class = unescape_attr(&attr.value);
                result.atom_type = match class.as_ref() {
                    "OPEN" => Some(MathAtomType::Open),
                    "CLOSE" => Some(MathAtomType::Close),
                    "OP" => Some(MathAtomType::Op),
                    "REL" => Some(MathAtomType::Rel),
                    _ => None,
                };
                result.operator_class = match class.as_ref() {
                    "ORD" => Some(SymbolKind::Ordinary),
                    "BIN" => Some(SymbolKind::BinaryOp),
                    "REL" => Some(SymbolKind::Relation),
                    "PUNCT" => Some(SymbolKind::Punctuation),
                    _ => None,
                };
            },
            "data-mathema-limits" => {
                result.movable_limits = unescape_attr(&attr.value) == "movable";
            },
            "data-mathema-structured-operator" => {
                result.structured_operator = match unescape_attr(&attr.value).as_ref() {
                    "starred-default" => Some(OperatorNameForm::Starred(LimitStyle::Default)),
                    "starred-limits" => Some(OperatorNameForm::Starred(LimitStyle::AboveBelow)),
                    "starred-nolimits" => Some(OperatorNameForm::Starred(LimitStyle::SubSup)),
                    "unstarred" => Some(OperatorNameForm::Unstarred),
                    _ => None,
                };
            },
            "displaystyle" if display.is_none() => {
                display = Some(unescape_attr(&attr.value).into_owned());
            },
            "scriptlevel" if scriptlevel.is_none() => {
                scriptlevel = Some(unescape_attr(&attr.value).into_owned());
            },
            _ => {},
        }
    }
    result.explicit_text_size = display
        .as_deref()
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("false"))
        && scriptlevel.as_deref().is_some_and(|value| {
            let value = value.trim();
            !value.is_empty() && value.bytes().all(|byte| byte == b'0')
        });
    result.function_application &= count == 1;
    result
}

/// What the children of an `mrow` that may mark a function application are
/// named: the writer names the function `f` and its argument `x`.
#[derive(Clone, Copy)]
struct ArgumentNames {
    /// The reader's depth inside the `mrow`.
    depth: u32,
    /// Whether the first child is named `f`.
    function: bool,
    /// Whether the second child is named `x`.
    argument: bool,
}

impl ArgumentNames {
    fn see(&mut self, index: usize, start: &quick_xml::events::BytesStart<'_>) {
        // As the writer writes it: `arg` first, no `intent` of its own, and
        // never on an operator, text or a space.
        let named = |name: &str| {
            if matches!(start.local_name().as_ref(), "mo" | "mtext" | "mspace") {
                return false;
            }
            let raw = start.attributes_raw();
            raw.strip_prefix(" arg=\"")
                .and_then(|rest| rest.strip_prefix(name))
                .is_some_and(|rest| rest.starts_with('"'))
                && !raw.contains("intent")
        };
        match index {
            0 => self.function = named("f"),
            1 => self.argument = named("x"),
            _ => {},
        }
    }
}

fn has_mathsize(start: &quick_xml::events::BytesStart<'_>) -> bool {
    // A single character is found much faster than the attributes are read,
    // and few others have this one.
    start.attributes_raw().contains('z') && get_attr(start, "mathsize").is_some()
}

fn get_attr(start: &quick_xml::events::BytesStart<'_>, key: &str) -> Option<String> {
    borrowed_attr(start, key).map(Cow::into_owned)
}

fn borrowed_attr<'a>(
    start: &'a quick_xml::events::BytesStart<'_>,
    key: &str,
) -> Option<Cow<'a, str>> {
    if start.attributes_raw().is_empty() {
        return None;
    }
    // The first of a repeated name is found before the repeat, so quick-xml's
    // check for repeats, which keeps a list of the names it met, adds nothing.
    start
        .attributes()
        .with_checks(false)
        .flatten()
        .find(|a| a.key.as_ref() == key)
        .map(|a| attr_text(a.value))
}

#[derive(Default)]
struct TableCellAttributes {
    columnspan: Option<String>,
    columnalign: Option<String>,
    left_boundaries: Option<String>,
    left_rule: Option<String>,
    left_padding: Option<String>,
    right_boundaries: Option<String>,
    right_rule: Option<String>,
    right_padding: Option<String>,
}

/// Decode the attributes used by one `<mtd>` in a single pass. `get_attr`
/// deliberately returns the first occurrence of a name, so each field keeps
/// the same first-wins behavior while avoiding eight independent scans.
fn table_cell_attributes(start: &quick_xml::events::BytesStart<'_>) -> TableCellAttributes {
    let mut result = TableCellAttributes::default();
    // Each field keeps the first of a repeated name itself.
    for attr in start.attributes().with_checks(false).flatten() {
        let key = attr.key.as_ref();
        match key {
            "columnspan" if result.columnspan.is_none() => {
                result.columnspan = Some(unescape_attr(&attr.value).into_owned());
            },
            "columnalign" if result.columnalign.is_none() => {
                result.columnalign = Some(unescape_attr(&attr.value).into_owned());
            },
            "data-mathema-left-boundaries" if result.left_boundaries.is_none() => {
                result.left_boundaries = Some(unescape_attr(&attr.value).into_owned());
            },
            "data-mathema-left-rule" if result.left_rule.is_none() => {
                result.left_rule = Some(unescape_attr(&attr.value).into_owned());
            },
            "data-mathema-left-padding" if result.left_padding.is_none() => {
                result.left_padding = Some(unescape_attr(&attr.value).into_owned());
            },
            "data-mathema-right-boundaries" if result.right_boundaries.is_none() => {
                result.right_boundaries = Some(unescape_attr(&attr.value).into_owned());
            },
            "data-mathema-right-rule" if result.right_rule.is_none() => {
                result.right_rule = Some(unescape_attr(&attr.value).into_owned());
            },
            "data-mathema-right-padding" if result.right_padding.is_none() => {
                result.right_padding = Some(unescape_attr(&attr.value).into_owned());
            },
            _ => {},
        }
    }
    result
}

/// An item of a table row: its children, its own `columnalign`, the columns
/// it spans and its left and right boundaries.
type RowItem = (SmallVec<[NodeId; 8]>, Option<String>, usize, CellBoundaries);

/// The left and right boundaries of a table cell.
type CellBoundaries = (SmallVec<[SpanBoundary; 2]>, SmallVec<[SpanBoundary; 2]>);

/// The left and right boundaries of a cell, taken from its attributes.
fn cell_boundaries(attributes: &mut TableCellAttributes) -> Result<CellBoundaries> {
    Ok((
        parse_boundary_attr(
            attributes.left_boundaries.take(),
            attributes.left_rule.take(),
            attributes.left_padding.take(),
        )?,
        parse_boundary_attr(
            attributes.right_boundaries.take(),
            attributes.right_rule.take(),
            attributes.right_padding.take(),
        )?,
    ))
}

/// A row item that is one cell of one column holding `child`.
fn single_cell(child: NodeId) -> RowItem {
    (
        smallvec::smallvec![child],
        None,
        1,
        (SmallVec::new(), SmallVec::new()),
    )
}

/// The error of a table row that could not be read.
#[cold]
fn row_read_error(error: Error) -> Error {
    Error::MathmlParse {
        message: format!("XML error: {error}"),
    }
}

/// Whether a table row at its rectangular limit skips `event`: only
/// whitespace or the end of the row can follow. The borrowed token is checked
/// before it is interned. (Out of `parse_table_row`, whose frame every nested
/// table keeps on the stack.)
#[cold]
fn past_row_limit(event: &Result<Event<'_>>) -> Result<bool> {
    match event {
        Ok(Event::Text(text)) if text.as_ref().trim().is_empty() => Ok(true),
        Ok(Event::CData(text)) if text.as_ref().trim().is_empty() => Ok(true),
        Ok(Event::GeneralRef(reference))
            if crate::unicode::resolve_entity(reference.as_ref())
                .is_some_and(|text| text.trim().is_empty()) =>
        {
            Ok(true)
        },
        Ok(
            Event::Start(_)
            | Event::Empty(_)
            | Event::Text(_)
            | Event::CData(_)
            | Event::GeneralRef(_),
        ) => Err(table_length_error()),
        _ => Ok(false),
    }
}

fn parse_boundary_attr(
    ordered: Option<String>,
    legacy_rule: Option<String>,
    legacy_padding: Option<String>,
) -> Result<SmallVec<[SpanBoundary; 2]>> {
    if let Some(value) = ordered {
        let mut boundaries = SmallVec::new();
        for token in value.split('|').filter(|token| !token.is_empty()) {
            let boundary = match token.trim() {
                "rule" | "|" => SpanBoundary::Rule,
                "padding" | "@{}" => SpanBoundary::SuppressGlue,
                _ => continue,
            };
            boundaries.push(boundary);
        }
        return Ok(boundaries);
    }
    let mut boundaries = SmallVec::new();
    if legacy_padding.as_deref() == Some("true") {
        boundaries.push(SpanBoundary::SuppressGlue);
    }
    if legacy_rule.as_deref() == Some("true") {
        boundaries.push(SpanBoundary::Rule);
    }
    Ok(boundaries)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MathmlRuleStyle {
    None,
    Solid,
    Dashed,
    Invalid,
}

fn parse_mathml_rule_style(value: &str) -> MathmlRuleStyle {
    match value.trim() {
        "" | "none" => MathmlRuleStyle::None,
        "solid" => MathmlRuleStyle::Solid,
        "dashed" => MathmlRuleStyle::Dashed,
        _ => MathmlRuleStyle::Invalid,
    }
}

/// Read a `rowlines`/`columnlines` list into a rule mask and its dashed
/// subset.
fn parse_mathml_rule_list(
    value: Option<&str>,
    cells: usize,
    axis: &str,
    warn: &mut impl FnMut(String),
) -> (u32, u32) {
    let Some(value) = value else { return (0, 0) };
    let mut styles = value.split_ascii_whitespace();
    let mut last = MathmlRuleStyle::None;
    let mut mask = 0;
    let mut dashed = 0;
    let mut invalid = false;
    let mut first_high = None;
    for boundary in 1..cells {
        if let Some(style) = styles.next() {
            last = parse_mathml_rule_style(style);
        }
        match last {
            MathmlRuleStyle::None => {},
            MathmlRuleStyle::Solid | MathmlRuleStyle::Dashed if boundary < 32 => {
                mask |= 1u32 << boundary;
                if last == MathmlRuleStyle::Dashed {
                    dashed |= 1u32 << boundary;
                }
            },
            MathmlRuleStyle::Solid | MathmlRuleStyle::Dashed => {
                first_high.get_or_insert(boundary);
            },
            MathmlRuleStyle::Invalid => invalid = true,
        }
    }
    if invalid {
        warn(format!(
            "MathML {axis}lines contains unrecognized rule styles that were dropped"
        ));
    }
    if let Some(boundary) = first_high {
        warn(format!(
            "MathML {axis}lines at boundary {boundary} and beyond exceeds the native 32-boundary mask"
        ));
    }
    (mask, dashed)
}

fn parse_mathml_mask(
    value: &str,
    name: &str,
    boundary_count: usize,
    axis: &str,
    warn: &mut impl FnMut(String),
) -> Option<u32> {
    let trimmed = value.trim();
    let (digits, radix) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .map_or((trimmed, 10), |digits| (digits, 16));
    let mask = match u32::from_str_radix(digits, radix) {
        Ok(mask) => mask,
        Err(_) => {
            warn(format!(
                "MathML {name} value {value:?} is not a valid native rule mask; standard {axis} rules were retained"
            ));
            return None;
        },
    };
    if boundary_count < u32::BITS as usize {
        let valid = if boundary_count == 0 {
            0
        } else {
            (1u32 << boundary_count) - 1
        };
        let dropped = mask & !valid;
        if dropped != 0 {
            warn(format!(
                "MathML {name} contains native {axis} rule bits outside the table boundary count; they were dropped"
            ));
            return Some(mask & valid);
        }
    }
    Some(mask)
}

fn column_alignment(value: &str) -> ColumnAlign {
    if value.eq_ignore_ascii_case("left") {
        ColumnAlign::Left
    } else if value.eq_ignore_ascii_case("right") {
        ColumnAlign::Right
    } else {
        ColumnAlign::Center
    }
}

fn parse_column_aligns(value: Option<String>) -> SmallVec<[ColumnAlign; 4]> {
    value
        .as_deref()
        .unwrap_or_default()
        .split_ascii_whitespace()
        .take(AstArena::MAX_CHILDREN)
        .map(column_alignment)
        .collect()
}

fn parse_column_span(value: Option<String>, remaining: usize) -> Result<usize> {
    let Some(value) = value else { return Ok(1) };
    match value.trim().parse::<usize>() {
        Ok(span) if span > remaining => Err(table_length_error()),
        Ok(span) => Ok(span.max(1)),
        Err(e) if *e.kind() == std::num::IntErrorKind::PosOverflow => Err(table_length_error()),
        Err(_) => Ok(1),
    }
}

fn table_length_error() -> Error {
    Error::LimitExceeded {
        kind: crate::error::LimitKind::ListLength,
        limit: AstArena::MAX_CHILDREN,
    }
}

fn cell_alignment(inherited: &[ColumnAlign], index: usize, cell: Option<String>) -> ColumnAlign {
    if let Some(value) = cell
        .as_deref()
        .and_then(|v| v.split_ascii_whitespace().next())
    {
        return column_alignment(value);
    }
    inherited
        .get(index)
        .or_else(|| inherited.last())
        .copied()
        .unwrap_or(ColumnAlign::Center)
}

/// The slice reader delivers entity references separately from literal
/// text. CDATA is literal even when it contains an ampersand or a tag.
fn character_data(event: Event<'_>) -> Option<Cow<'_, str>> {
    match event {
        Event::Text(text) => Some(text.into_inner()),
        Event::CData(text) => Some(text.into_inner()),
        Event::GeneralRef(reference) => Some(resolve_general_ref(&reference)),
        _ => None,
    }
}

/// Decode character and entity references in an XML attribute value.
fn unescape_attr(raw: &str) -> Cow<'_, str> {
    resolve_entities_lossy(raw)
}

/// Resolve a `&name;` or `&#...;` general entity reference into its replacement.
fn resolve_general_ref(r: &quick_xml::events::BytesRef<'_>) -> Cow<'static, str> {
    let name = r.as_ref();
    crate::unicode::resolve_entity(name).unwrap_or_else(|| Cow::Owned(format!("&{name};")))
}

/// Manual entity resolver used as a robust fallback: replaces every
/// `&name;` / `&#nnn;` / `&#xhhh;` it recognizes and leaves the rest intact.
fn resolve_entities_lossy(s: &str) -> Cow<'_, str> {
    if !s.contains('&') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let name = &after[..semi];
            if let Some(rep) = crate::unicode::resolve_entity(name) {
                out.push_str(&rep);
            } else {
                out.push('&');
                out.push_str(name);
                out.push(';');
            }
            rest = &after[semi + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn classify_mo(text: &str) -> SymbolKind {
    crate::unicode::operators::mo_class(text).kind
}

/// The `data-mathema-accent-decoration` of a script that is a mark alone, which
/// would be read as an accent without it.
pub(crate) const SCRIPT_MARK: &str = "script";

fn single_accent_char(s: &str) -> Option<char> {
    let mut chars = s.chars();
    let ch = chars.next()?;
    chars.next().is_none().then_some(ch)
}

/// The attributes of an `mspace` that matter here.
#[derive(Default)]
struct MspaceAttributes<'a> {
    width: Option<Cow<'a, str>>,
    style: Option<Cow<'a, str>>,
    linebreak: Option<Cow<'a, str>>,
    kern: Option<Cow<'a, str>>,
    color: Option<Cow<'a, str>>,
    height: Option<Cow<'a, str>>,
    depth: Option<Cow<'a, str>>,
    background: Option<Cow<'a, str>>,
}

impl MspaceAttributes<'_> {
    /// A forced MathML line break: `linebreak="newline"` (or
    /// `"indentingnewline"`, whose indentation has no AST form) on an
    /// `mspace` without dimensions. MathML 3 ignores the line-breaking
    /// attribute when a dimension is also given.
    fn is_newline(&self) -> bool {
        matches!(
            self.linebreak.as_deref().map(str::trim),
            Some("newline" | "indentingnewline")
        ) && self.width.is_none()
            && self.height.is_none()
            && self.depth.is_none()
    }

    /// The width; `None` when it is not a length. A zero width with a
    /// negative CSS `margin-inline-start` is the writer's spelling of a
    /// negative space.
    fn space_width(&self, length: impl Fn(&str) -> Option<MathLength>) -> Option<MathLength> {
        let width = length(self.width.as_deref()?)?;
        if width.is_zero()
            && let Some(style) = self.style.as_deref()
            && let Some((key, value)) = style.trim().trim_end_matches(';').split_once(':')
            && key.trim().eq_ignore_ascii_case("margin-inline-start")
            && let Some(margin @ (MathLength::FontRelative(shift) | MathLength::Absolute(shift))) =
                length(value)
            && shift.num < 0
        {
            return Some(margin);
        }
        Some(width)
    }
}

/// The length of a [`KERN_ATTRIBUTE`], in nominal ten-point ems.
fn kern_length(value: &str) -> Option<Rational> {
    let number = value.strip_suffix("pt")?;
    (number_len(number) == number.len())
        .then(|| Rational::from_scaled_decimal(number, Rational::new(1, 10)))
        .flatten()
}

/// The attributes of an `mstyle` that matter here.
#[derive(Default)]
struct MstyleAttributes<'a> {
    display: Option<Cow<'a, str>>,
    level: Option<Cow<'a, str>>,
    variant: Option<Cow<'a, str>>,
    color: Option<Cow<'a, str>>,
    background: Option<Cow<'a, str>>,
    size: Option<Cow<'a, str>>,
    logical: Option<Cow<'a, str>>,
}

impl<'a> MstyleAttributes<'a> {
    fn read(start: &'a quick_xml::events::BytesStart<'_>) -> Self {
        let mut attrs = Self::default();
        // The loop keeps the first of a repeated name itself.
        for attr in start.attributes().with_checks(false).flatten() {
            let slot = match attr.key.as_ref() {
                "displaystyle" => &mut attrs.display,
                "scriptlevel" => &mut attrs.level,
                "mathvariant" => &mut attrs.variant,
                "mathcolor" => &mut attrs.color,
                "mathbackground" => &mut attrs.background,
                "mathsize" => &mut attrs.size,
                SIZE_ATTRIBUTE => &mut attrs.logical,
                _ => continue,
            };
            if slot.is_none() {
                *slot = Some(attr_text(attr.value));
            }
        }
        attrs
    }
}

/// An attribute value with its character references resolved.
fn attr_text(value: Cow<'_, str>) -> Cow<'_, str> {
    if value.contains('&') {
        Cow::Owned(unescape_attr(&value).into_owned())
    } else {
        value
    }
}

/// The `mathsize` of an element other than `mstyle`, which reads its own.
#[cold]
fn element_mathsize(name: &str, start: &quick_xml::events::BytesStart<'_>) -> Option<String> {
    (name != "mstyle")
        .then(|| get_attr(start, "mathsize"))
        .flatten()
}

/// The length of the number a MathML length starts with: that of MathML 3
/// (§2.1.5.1), or a CSS number (MathML Core), which may have a `+` and an
/// exponent. 0 when there is none.
fn number_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    let digits_from = |start: usize| {
        start
            + bytes[start..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count()
    };
    let start = usize::from(matches!(bytes.first(), Some(b'-' | b'+')));
    let mut end = digits_from(start);
    let mut digits = end - start;
    if bytes.get(end) == Some(&b'.') {
        let fraction = digits_from(end + 1);
        digits += fraction - (end + 1);
        end = fraction;
    }
    if digits == 0 {
        return 0;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'-' | b'+')));
        let exponent = digits_from((end + 1 + sign).min(bytes.len()));
        if exponent > end + 1 + sign {
            end = exponent;
        }
    }
    end
}

/// What a `mathsize` selects.
enum MathSize {
    /// The `SizeScale` index, `None` when that is the inherited one, and the
    /// multiple of the normal size it stands for.
    Scale(Option<u8>, f64),
    /// A size in points.
    Points(Rational),
}

/// An absolute length in points, exactly.
fn length_points(value: &str) -> Option<Rational> {
    let value = value.trim();
    let (number, unit) = value.split_at(number_len(value));
    if number.is_empty() {
        return None;
    }
    let (num, den) = match unit.to_ascii_lowercase().as_str() {
        "pt" => (1, 1),
        "px" => (3, 4),
        "pc" => (12, 1),
        "in" => (72, 1),
        "cm" => (3600, 127),
        "mm" => (360, 127),
        _ => return None,
    };
    Rational::from_scaled_decimal(number, Rational::new(num, den))
}

/// A MathType logical size as the writer spells it: `sub`, `full+2`.
fn logical_size(value: &str) -> Option<FontSize> {
    let split = value.find(['+', '-']).unwrap_or(value.len());
    let (name, delta) = value.split_at(split);
    let (level, _) = LOGICAL_SIZES.iter().find(|(_, spelled)| *spelled == name)?;
    let delta_pt = if delta.is_empty() {
        Rational::zero()
    } else {
        (number_len(delta) == delta.len())
            .then(|| Rational::from_scaled_decimal(delta, Rational::one()))
            .flatten()?
    };
    Some(FontSize::Logical {
        level: *level,
        delta_pt,
    })
}

/// A MathML 3 length (§2.1.5.2), resolved at the converter's nominal
/// ten-point text size.
#[derive(Clone, Copy, Debug, PartialEq)]
enum MathLength {
    /// A length relative to the current font (`em`, `ex`, `mu`, a named
    /// space), in ems of that font.
    FontRelative(Rational),
    /// An absolute length (`pt`, `px`, `pc`, `in`, `cm`, `mm`), in ems of the
    /// nominal ten-point font. CSS units: `1in` = `72pt` = `96px`.
    Absolute(Rational),
    /// A percentage of the attribute's reference value, as a factor.
    Percent(Rational),
    /// A deprecated unitless multiple of the attribute's reference value.
    Multiple(Rational),
}

impl MathLength {
    fn is_zero(self) -> bool {
        match self {
            Self::FontRelative(r) | Self::Absolute(r) | Self::Percent(r) | Self::Multiple(r) => {
                r.num == 0
            },
        }
    }
}

use crate::ast::length::named_space;

/// Parse a MathML length: a number with an optional unit, or a named space.
/// The non-standard TeX unit `mu` (1/18 em) is accepted as well.
fn parse_length(value: &str) -> Option<MathLength> {
    let value = value.trim();
    if let Some(number) = value.strip_suffix("em")
        && number_len(number) == number.len()
        && !number.is_empty()
    {
        return Rational::from_scaled_decimal(number, Rational::one())
            .map(MathLength::FontRelative);
    }
    if let Some(eighteenths) = named_space(value) {
        return Some(MathLength::FontRelative(Rational::new(eighteenths, 18)));
    }
    let (number, unit) = value.split_at(number_len(value));
    if number.is_empty() {
        return None;
    }
    let scaled =
        |num: i32, den: u32| Rational::from_scaled_decimal(number, Rational::new(num, den));
    Some(match unit.to_ascii_lowercase().as_str() {
        "em" => MathLength::FontRelative(scaled(1, 1)?),
        // KaTeX's x-height, as the LaTeX reader uses.
        "ex" => MathLength::FontRelative(scaled(431, 1000)?),
        "mu" => MathLength::FontRelative(scaled(1, 18)?),
        // 1pt = 1/72in = 803/800 TeX points; 1em = 10 TeX points.
        "pt" => MathLength::Absolute(scaled(803, 8000)?),
        "px" => MathLength::Absolute(scaled(2409, 32000)?),
        "pc" => MathLength::Absolute(scaled(2409, 2000)?),
        "in" => MathLength::Absolute(scaled(7227, 1000)?),
        "cm" => MathLength::Absolute(scaled(7227, 2540)?),
        "mm" => MathLength::Absolute(scaled(7227, 25400)?),
        "%" => MathLength::Percent(scaled(1, 100)?),
        "" => MathLength::Multiple(scaled(1, 1)?),
        _ => return None,
    })
}

/// Apply MathML token whitespace rules to the four XML whitespace characters.
/// Non-ASCII spaces such as NBSP remain rendered characters.
fn collapse_mathml_token_text(text: Cow<'_, str>) -> Cow<'_, str> {
    if !text
        .bytes()
        .any(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
    {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    let mut has_content = false;
    for ch in text.chars() {
        if matches!(ch, ' ' | '\t' | '\n' | '\r') {
            pending_space = true;
            continue;
        }
        if pending_space && has_content {
            out.push(' ');
        }
        out.push(ch);
        has_content = true;
        pending_space = false;
    }
    Cow::Owned(out)
}

fn mathvariant_to_style(variant: &str) -> Option<TextStyle> {
    match variant {
        "normal" => Some(TextStyle::Normal),
        "bold" => Some(TextStyle::Bold),
        "italic" => Some(TextStyle::Italic),
        "bold-italic" => Some(TextStyle::BoldItalic),
        "double-struck" => Some(TextStyle::DoubleStruck),
        "script" => Some(TextStyle::Script),
        "bold-script" => Some(TextStyle::BoldScript),
        "fraktur" => Some(TextStyle::Fraktur),
        "bold-fraktur" => Some(TextStyle::BoldFraktur),
        "sans-serif" => Some(TextStyle::SansSerif),
        "bold-sans-serif" => Some(TextStyle::SansSerifBold),
        "sans-serif-italic" => Some(TextStyle::SansSerifItalic),
        "sans-serif-bold-italic" => Some(TextStyle::SansSerifBoldItalic),
        "monospace" => Some(TextStyle::Monospace),
        _ => None,
    }
}

/// The letter-like symbol (`ℜ`, `ℏ`, `ℵ`) that `text` consists of.
fn lone_letter(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let ch = chars.next()?;
    (chars.next().is_none()
        && matches!(
            ch,
            '\u{00F0}'
                | '\u{0131}'
                | '\u{0237}'
                | '\u{210F}'
                | '\u{2111}'
                | '\u{2113}'
                | '\u{211C}'
                | '\u{2135}'..='\u{2138}'
        ))
    .then_some(ch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::normalize::normalize_compact_expr;
    use crate::error::{Config, Error, LimitKind, Strictness};
    use crate::writer::Writer;

    fn parse(input: &str) -> Vec<MathNode> {
        let config = Config::default();
        MathmlReader::parse(input, &config)
            .unwrap()
            .expr
            .into_nodes()
    }

    fn parse_one(input: &str) -> MathNode {
        let nodes = parse(input);
        if nodes.len() == 1 {
            nodes.into_iter().next().unwrap()
        } else {
            MathNode::Row(nodes)
        }
    }

    fn warnings(input: &str) -> Vec<String> {
        MathmlReader::parse(input, &Config::default())
            .unwrap()
            .diagnostics
            .into_iter()
            .map(|d| d.message)
            .collect()
    }

    #[test]
    fn mspace_widths_resolve_every_mathml_unit_and_named_space() {
        let em = |num, den| MathNode::Space(Rational::new(num, den));
        let physical = |num, den| MathNode::ExplicitSpace {
            width: Rational::new(num, den),
            basis: SpaceBasis::Physical,
        };
        for (width, expected) in [
            ("2em", em(2, 1)),
            ("1ex", em(431, 1000)),
            ("9mu", em(1, 2)),
            ("10pt", physical(803, 800)),
            ("4px", physical(2409, 8000)),
            ("1pc", physical(2409, 2000)),
            ("1in", physical(7227, 1000)),
            ("1cm", physical(7227, 2540)),
            ("10mm", physical(7227, 2540)),
            ("veryverythinmathspace", em(1, 18)),
            ("verythinmathspace", em(2, 18)),
            ("thinmathspace", em(3, 18)),
            ("mediummathspace", em(4, 18)),
            ("thickmathspace", em(5, 18)),
            ("verythickmathspace", em(6, 18)),
            ("veryverythickmathspace", em(7, 18)),
            ("negativeveryverythinmathspace", em(-1, 18)),
            ("negativethinmathspace", em(-3, 18)),
            ("negativeveryverythickmathspace", em(-7, 18)),
            // A percentage or unitless multiple of the default width, 0em.
            ("50%", em(0, 1)),
            ("2", em(0, 1)),
            // Not a length.
            ("wide", em(0, 1)),
            ("+1em", em(1, 1)),
            ("1e1em", em(10, 1)),
            ("+2.5E-1em", em(1, 4)),
            ("1e0pt", physical(803, 8000)),
            ("1 em", em(0, 1)),
            ("1eem", em(0, 1)),
            ("+em", em(0, 1)),
        ] {
            let input = format!(r#"<math><mspace width="{width}"/></math>"#);
            assert_eq!(parse_one(&input), expected, "{width}");
            let malformed = ["wide", "1 em", "1eem", "+em"].contains(&width);
            assert_eq!(warnings(&input).len(), usize::from(malformed), "{width}");
        }
        // The writer's negative-space spelling accepts any unit too.
        assert_eq!(
            parse_one(r#"<math><mspace width="0pt" style="margin-inline-start:-1ex"/></math>"#),
            em(-431, 1000)
        );
    }

    #[test]
    fn mstyle_mathsize_reads_as_a_size_declaration() {
        for (size, scale) in [
            ("120%", 5),
            ("50%", 0),
            ("248.8%", 9),
            ("1.44", 6),
            ("0.8em", 2),
            ("small", 3),
            ("big", 5),
        ] {
            let input =
                format!(r#"<math><mstyle mathsize="{size}"><mi>x</mi></mstyle><mi>y</mi></math>"#);
            assert_eq!(
                parse(&input),
                vec![
                    MathNode::SizeSwitch(scale),
                    MathNode::Identifier("x".into()),
                    // The size in force before the element.
                    MathNode::SizeSwitch(4),
                    MathNode::Identifier("y".into()),
                ],
                "{size}"
            );
            assert!(warnings(&input).is_empty(), "{size}");
        }
    }

    #[test]
    fn mstyle_mathsize_combines_with_the_math_style() {
        assert_eq!(
            parse_one(
                r#"<math><mstyle displaystyle="false" scriptlevel="1" mathsize="144%"><mi>x</mi></mstyle></math>"#
            ),
            MathNode::Row(vec![
                MathNode::StyleSwitch(2),
                MathNode::SizeSwitch(6),
                MathNode::Identifier("x".into()),
            ])
        );
    }

    #[test]
    fn nested_mathsize_is_relative_to_the_inherited_size() {
        // TeX sizes are absolute, so \small inside \large is 90/120 = 75%.
        for (latex, inner) in [
            (r"{\large a{\small b}}", r#"mathsize="75%""#),
            (r"{\large a{\normalsize b}}", r#"mathsize="83.333%""#),
            (
                r"{\Huge a\frac{\tiny b}{{\large c}d}}",
                r#"mathsize="20.096%""#,
            ),
        ] {
            let parsed = crate::from_latex(latex).unwrap();
            let mathml = parsed.to_mathml().unwrap();
            assert!(mathml.contains(inner), "{mathml}");
            let config = Config::default();
            assert_eq!(
                crate::writer::mathml::MathmlWriter::write(&parsed.expr(), &config).unwrap(),
                mathml
            );
            let reread = crate::from_mathml(&mathml).unwrap();
            assert!(reread.diagnostics().is_empty());
            assert_eq!(reread.to_mathml().unwrap(), mathml);
            assert_eq!(reread.to_latex().unwrap(), parsed.to_latex().unwrap());
        }
        // Compounded foreign sizes.
        assert_eq!(
            crate::from_mathml(r#"<math><mstyle mathsize="1.2em"><mi>a</mi><mstyle mathsize="120%"><mi>b</mi></mstyle></mstyle></math>"#)
                .unwrap().to_latex().unwrap(),
            r"\large a\Large b"
        );
    }

    #[test]
    fn sizes_stay_in_their_group_through_normalization() {
        use crate::Format::{LaTeX, MathML};
        for latex in [
            r"{\large x}y",
            r"\frac{{\large x}y}{z}",
            r"\mathbf{{\large x}y}",
        ] {
            assert_eq!(crate::convert(latex, LaTeX, LaTeX).unwrap(), latex);
            let mathml = crate::convert(latex, LaTeX, MathML).unwrap();
            assert_eq!(crate::convert(&mathml, MathML, LaTeX).unwrap(), latex);
            let mut heap = crate::from_latex(latex).unwrap().expr();
            crate::ast::normalize::normalize_expr(&mut heap).unwrap();
            assert_eq!(
                crate::writer::latex::LatexWriter::write(&heap, &Config::default()).unwrap(),
                latex
            );
        }
    }

    #[test]
    fn physical_spaces_keep_their_width_under_mathsize() {
        // 10pt is one em of the normal size, 1/1.2 em of \large.
        let parsed = crate::from_latex(r"\large a\kern10pt b\kern1em c").unwrap();
        let mathml = parsed.to_mathml().unwrap();
        assert!(
            mathml.contains(r#"width="0.833"#) && mathml.contains(r#"width="1em""#),
            "{mathml}"
        );
        assert_eq!(
            crate::writer::mathml::MathmlWriter::write(&parsed.expr(), &Config::default()).unwrap(),
            mathml
        );
    }

    /// LaTeX and drawing survive MathML, and MathML a second pass.
    fn assert_mathml_round_trip(latex: &str) {
        let parsed = crate::from_latex(latex).unwrap();
        let mathml = parsed.to_mathml().unwrap();
        let heap = crate::writer::mathml::MathmlWriter::write(&parsed.expr(), &Config::default());
        assert_eq!(heap.unwrap(), mathml, "{latex}");
        let reread = crate::from_mathml(&mathml).unwrap();
        assert!(reread.diagnostics().is_empty(), "{latex}");
        assert_eq!(reread.to_mathml().unwrap(), mathml, "{latex}");
        assert_eq!(
            reread.to_latex().unwrap(),
            parsed.to_latex().unwrap(),
            "{mathml}"
        );
    }

    #[test]
    fn sized_rows_round_trip_exactly() {
        for latex in [
            r"a\Huge b",
            r"a\Huge +b",
            r"a+\Huge b+\tiny c",
            r"{\large x}y",
            r"a{\large +}b",
            r"x=\tiny a\\ b",
            r"\left(\large x\middle|y\right)",
            r"\left(\large x\middle|\tiny y\right)z",
            r"{\scriptstyle a\large b}",
            r"\mathbf{\large x}y",
            r"\mathbf{{\large x}}y",
            r"\textcolor{red}{\large x}",
            r"\frac{\large a}{{\small b}c}",
            r"\sqrt{\large a{\small b}}",
            r"\begin{matrix}\large a & b\end{matrix}",
            r"a\kern3pt b\large\kern-2.5pt c",
        ] {
            assert_mathml_round_trip(latex);
        }
        // A break stays between the lines' own sizes.
        let mathml = crate::from_latex(r"x=\tiny a\\ b")
            .unwrap()
            .to_mathml()
            .unwrap();
        assert!(
            mathml.contains(r#"<mi>a</mi></mstyle><mspace linebreak="newline"/><mstyle mathsize="50%"><mi>b</mi>"#),
            "{mathml}"
        );
        // The size lasts across \middle.
        let mathml = crate::from_latex(r"\left(\large x\middle|y\right)")
            .unwrap()
            .to_mathml()
            .unwrap();
        assert_eq!(mathml.matches(r#"mathsize="120%""#).count(), 2, "{mathml}");
        // Operators at the edge of a run stay infix; those of a group do not.
        let mathml = crate::from_latex(r"a\Huge +b")
            .unwrap()
            .to_mathml()
            .unwrap();
        assert!(mathml.contains(r#"<mo form="infix">+</mo>"#), "{mathml}");
        let mathml = crate::from_latex(r"a{\Huge +}b")
            .unwrap()
            .to_mathml()
            .unwrap();
        assert!(!mathml.contains("infix"), "{mathml}");
        // The size in force needs no element.
        for latex in [r"\normalsize x", r"\large x\large y"] {
            let mathml = crate::from_latex(latex).unwrap().to_mathml().unwrap();
            assert_eq!(
                mathml.matches("mathsize").count(),
                usize::from(latex.contains("large x")),
                "{mathml}"
            );
        }
    }

    #[test]
    fn size_stored_through_node_mut_is_written() {
        let parsed = crate::from_latex(r"\scriptstyle x").unwrap();
        let mut expr = parsed.compact_expr().clone();
        let id = expr.arena.children(expr.roots)[0];
        *expr.arena.node_mut_in_place(id) = CompactNode::SizeScale(5);
        let mathml =
            crate::writer::mathml::MathmlWriter::write_compact(&expr, &Config::default()).unwrap();
        assert!(
            mathml.contains(r#"<mstyle mathsize="120%"><mi>x</mi>"#),
            "{mathml}"
        );
    }

    #[test]
    fn mathsize_on_other_elements() {
        let sized = |token| vec![MathNode::Row(vec![MathNode::SizeSwitch(5), token])];
        for (input, token) in [
            (
                r#"<mi mathsize="120%">x</mi>"#,
                MathNode::Identifier("x".into()),
            ),
            (r#"<mn mathsize="big">2</mn>"#, MathNode::Number("2".into())),
            (
                r#"<mtext mathsize="1.2em">t</mtext>"#,
                MathNode::Text(TextStyle::Normal, "t".into()),
            ),
        ] {
            let input = format!("<math>{input}</math>");
            assert_eq!(parse(&input), sized(token), "{input}");
            assert!(warnings(&input).is_empty(), "{input}");
        }
        assert_eq!(
            parse(r#"<math mathsize="120%"><mi>x</mi></math>"#),
            vec![MathNode::SizeSwitch(5), MathNode::Identifier("x".into())]
        );
        for input in [
            r#"<mo mathsize="120%">+</mo>"#,
            r#"<mo mathsize="120%"/>"#,
            r#"<mrow mathsize="120%"><mi>x</mi></mrow>"#,
            r#"<mi mathsize="120%">sin</mi>"#,
            r#"<mspace width="1em" mathsize="120%"/>"#,
        ] {
            let input = format!("<math>{input}{input}</math>");
            assert_eq!(warnings(&input).len(), 1, "{input}");
            assert!(warnings(&input)[0].contains("not supported"), "{input}");
        }
        // No change of size adds nothing.
        for input in [
            r#"<math><mstyle mathsize="normal"><mi>x</mi></mstyle></math>"#,
            r#"<math><mstyle mathsize="100%"><mi>x</mi></mstyle></math>"#,
            r#"<math><mi mathsize="1em">x</mi></math>"#,
        ] {
            assert_eq!(
                parse(input),
                vec![MathNode::Identifier("x".into())],
                "{input}"
            );
        }
    }

    #[test]
    fn a_run_at_the_inherited_size_follows_one_of_another_size() {
        let latex = |input: &str| crate::from_mathml(input).unwrap().to_latex().unwrap();
        assert_eq!(
            latex(
                r#"<math><mstyle mathsize="120%"><mi>x</mi></mstyle><mstyle mathsize="102%"><mi>y</mi><mstyle mathsize="50%"><mi>w</mi></mstyle></mstyle><mi>z</mi></math>"#
            ),
            r"\large x\normalsize y\tiny w\normalsize z"
        );
        assert_eq!(
            latex(
                r#"<math><mstyle mathsize="120%"><mi>x</mi></mstyle><mstyle mathsize="normal"><mi>y</mi><mstyle mathsize="50%"><mi>w</mi></mstyle></mstyle></math>"#
            ),
            r"\large x\normalsize y\tiny w"
        );
    }

    #[test]
    fn an_edited_width_replaces_the_kern() {
        let kern = |width: &str| {
            parse_one(&format!(
                r#"<math><mspace width="{width}" data-mathema-kern="3pt"/></math>"#
            ))
        };
        assert_eq!(
            kern("0.3em"),
            MathNode::ExplicitSpace {
                width: Rational::new(3, 10),
                basis: SpaceBasis::Physical,
            }
        );
        assert_eq!(kern("5em"), MathNode::Space(Rational::new(5, 1)));
        assert_eq!(kern("0.6em"), MathNode::Space(Rational::new(3, 5)));
        for latex in [
            r"a\kern3pt b",
            r"a_{b\kern3pt c_{d\kern3pt e}}",
            r"\large a\kern-3pt b",
            r"\scriptstyle \begin{aligned} x & \kern3pt \end{aligned}",
        ] {
            let mathml = crate::from_latex(latex).unwrap().to_mathml().unwrap();
            let reread = crate::from_mathml(&mathml).unwrap();
            assert_eq!(
                reread.to_latex().unwrap().matches("3pt").count(),
                latex.matches("3pt").count(),
                "{mathml}"
            );
        }
    }

    #[test]
    fn lenient_reading_recovers_lengths() {
        let lenient = Config::default().with_strictness(Strictness::Lenient);
        let read = |input: &str| MathmlReader::parse(input, &lenient).unwrap();
        for (width, expected) in [("1 em", Rational::new(1, 1)), ("9 mu", Rational::new(1, 2))] {
            let result = read(&format!(r#"<math><mspace width="{width}"/></math>"#));
            assert_eq!(result.expr.nodes, [MathNode::Space(expected)], "{width}");
            assert!(
                result.diagnostics[0].message.contains("recovered"),
                "{width}"
            );
        }
        let result = read(r#"<math><mspace width="wide"/></math>"#);
        assert_eq!(result.expr.nodes, [MathNode::Space(Rational::zero())]);
        let result = read(r#"<math><mstyle mathsize="+1.2 em"><mi>x</mi></mstyle></math>"#);
        assert_eq!(result.expr.nodes[0], MathNode::SizeSwitch(5));
    }

    #[test]
    fn unsupported_mathsize_values_warn() {
        let between = r#"<math><mstyle mathsize="300%"><mi>x</mi></mstyle></math>"#;
        assert_eq!(
            parse_one(between),
            MathNode::Row(vec![
                MathNode::SizeSwitch(9),
                MathNode::Identifier("x".into())
            ])
        );
        assert!(warnings(between)[0].contains("nearest size, 248.8% of the normal size"));

        for invalid in ["huge", "0%", "-120%", "1 em"] {
            let input = format!(r#"<math><mstyle mathsize="{invalid}"><mi>x</mi></mstyle></math>"#);
            assert_eq!(
                parse_one(&input),
                MathNode::Identifier("x".into()),
                "{invalid}"
            );
            assert_eq!(warnings(&input).len(), 1, "{invalid}");
        }
    }

    #[test]
    fn latex_size_declarations_round_trip_through_mathml() {
        for latex in [
            r"{\large x}y",
            r"a\Huge b",
            r"\scriptstyle a\tiny b",
            r"\frac{\small a}{b}",
            r"x^{\footnotesize 2}",
        ] {
            let first = crate::from_latex(latex).unwrap();
            let mathml = first.to_mathml().unwrap();
            assert!(mathml.contains("mathsize="), "{latex}: {mathml}");
            let second = crate::from_mathml(&mathml).unwrap();
            assert_eq!(second.to_mathml().unwrap(), mathml, "{latex}");
            // The mstyle scopes a trailing declaration as a group.
            let third = crate::from_latex(&second.to_latex().unwrap()).unwrap();
            assert_eq!(third.to_mathml().unwrap(), mathml, "{latex}");
        }
        let grouped = crate::from_latex(r"{\large x}y").unwrap();
        let reread = crate::from_mathml(&grouped.to_mathml().unwrap()).unwrap();
        assert_eq!(reread.expr(), grouped.expr());
        assert_eq!(reread.to_latex().unwrap(), r"{\large x}y");
    }

    #[test]
    fn letterlike_operator_tokens_are_letters() {
        for (token, command) in [("ℜ", r"\Re"), ("ℑ", r"\Im"), ("ℏ", r"\hbar"), ("℘", r"\wp")]
        {
            let first = crate::from_mathml(&format!("<math><mo>{token}</mo></math>")).unwrap();
            assert_eq!(first.to_latex().unwrap(), command);
            let back = crate::from_latex(command).unwrap();
            assert_eq!(back.expr().nodes, first.expr().nodes);
        }
    }

    #[test]
    fn accent_markers_require_matching_glyph_and_accent_direction() {
        let invalid_bracket = r#"<math><munder data-mathema-accent-decoration="underbracket" accentunder="true"><mi>x</mi><mo>‾</mo></munder></math>"#;
        let result = crate::from_mathml(invalid_bracket).unwrap();
        assert!(result.to_latex().unwrap().contains(r"\underset"));
        assert!(!result.to_latex().unwrap().contains(r"\underbracket"));

        let contradictory = r#"<math><mover data-mathema-accent-decoration="overline" accent="false"><mi>x</mi><mo>‾</mo></mover></math>"#;
        let result = crate::from_mathml(contradictory).unwrap();
        assert!(matches!(
            result.expr().nodes.first(),
            Some(MathNode::Overscript {
                movable_limits: true,
                ..
            })
        ));
        assert!(result.to_latex().unwrap().contains('x'));

        let marked_limit = r#"<math><mover data-mathema-accent-decoration="overline" accent="true"><mo movablelimits="false">lim</mo><mo>‾</mo></mover></math>"#;
        let result = crate::from_mathml(marked_limit).unwrap();
        assert!(result.to_latex().unwrap().contains(r"\limits"));
    }

    #[test]
    fn standard_stretchy_accent_glyph_restores_wide_shape() {
        let source = r#"<math><munder accentunder="true"><mi>x</mi><mo stretchy="true">⎵</mo></munder></math>"#;
        let result = crate::from_mathml(source).unwrap();
        let output = result.to_mathml().unwrap();
        assert!(output.contains(r#"stretchy="true""#));
        assert_eq!(result.to_latex().unwrap(), r"\underbracket{x}");
    }

    #[test]
    fn simple_number() {
        let node = parse_one("<math><mn>42</mn></math>");
        assert_eq!(node, MathNode::Number("42".into()));
    }

    #[test]
    fn simple_identifier() {
        let node = parse_one("<math><mi>x</mi></math>");
        assert_eq!(node, MathNode::Identifier("x".into()));
    }

    #[test]
    fn normal_multiletter_identifiers_do_not_gain_nested_style_wrappers() {
        let ordinary = r#"<math><mi mathvariant="normal">xy</mi></math>"#;
        let ordinary_output = crate::from_mathml(ordinary).unwrap().to_mathml().unwrap();
        assert!(
            !ordinary_output.contains("<mstyle mathvariant=\"normal\">"),
            "{ordinary_output}"
        );
        assert_eq!(
            crate::from_mathml(&ordinary_output)
                .unwrap()
                .to_mathml()
                .unwrap(),
            ordinary_output
        );

        let single = r#"<math><mi mathvariant="normal">x</mi></math>"#;
        let single_output = crate::from_mathml(single).unwrap().to_mathml().unwrap();
        assert!(
            single_output.contains("mathvariant=\"normal\""),
            "{single_output}"
        );
        assert_eq!(
            crate::from_mathml(&single_output)
                .unwrap()
                .to_mathml()
                .unwrap(),
            single_output
        );

        for variant in ["bold", "italic", "bold-italic"] {
            let input = format!(
                r#"<math><mstyle mathvariant="{variant}"><mi mathvariant="normal">xy</mi><mi>z</mi></mstyle></math>"#
            );
            let output = crate::from_mathml(&input).unwrap().to_mathml().unwrap();
            assert!(
                output.contains(
                    r#"<mstyle mathvariant="normal"><mi mathvariant="normal">xy</mi></mstyle>"#
                ),
                "{output}"
            );
            assert!(output.contains("<mi>z</mi>"), "{output}");
            assert_eq!(
                crate::from_mathml(&output).unwrap().to_mathml().unwrap(),
                output
            );
        }
    }

    #[test]
    fn simple_operator() {
        let node = parse_one("<math><mo>+</mo></math>");
        assert_eq!(node, MathNode::Symbol(SymbolKind::BinaryOp, "+".into()));
    }

    #[test]
    fn fraction() {
        let node = parse_one("<math><mfrac><mi>a</mi><mi>b</mi></mfrac></math>");
        assert!(matches!(node, MathNode::Fraction { .. }));
    }

    #[test]
    fn sqrt() {
        let node = parse_one("<math><msqrt><mi>x</mi></msqrt></math>");
        assert!(matches!(node, MathNode::Sqrt(_)));
    }

    #[test]
    fn subscript() {
        let node = parse_one("<math><msub><mi>x</mi><mn>2</mn></msub></math>");
        assert!(matches!(node, MathNode::Subscript { .. }));
    }

    #[test]
    fn superscript() {
        let node = parse_one("<math><msup><mi>x</mi><mn>2</mn></msup></math>");
        assert!(matches!(node, MathNode::Superscript { .. }));
    }

    #[test]
    fn subsup() {
        let node = parse_one("<math><msubsup><mi>x</mi><mi>i</mi><mn>2</mn></msubsup></math>");
        assert!(matches!(node, MathNode::SubSup { .. }));
    }

    #[test]
    fn named_operator_scripts_preserve_authored_placement_and_both_labels() {
        for (tag, token, expected) in [
            (
                "msubsup",
                r#"<mo movablelimits="true">lim</mo>"#,
                LimitStyle::SubSup,
            ),
            ("munderover", "<mo>lim</mo>", LimitStyle::AboveBelow),
            (
                "munderover",
                r#"<mo movablelimits="false">lim</mo>"#,
                LimitStyle::AboveBelow,
            ),
            (
                "munderover",
                r#"<mrow><mo movablelimits="true"> lim </mo></mrow>"#,
                LimitStyle::Default,
            ),
        ] {
            let xml = format!("<math><{tag}>{token}<mi>a</mi><mi>b</mi></{tag}></math>");
            let node = parse_one(&xml);
            let MathNode::SubSup { base, sub, sup } = node else {
                panic!("{xml}: {node:?}")
            };
            assert_eq!(
                *base,
                MathNode::Operator(OperatorAttr {
                    name: "lim".into(),
                    limit_style: expected
                })
            );
            assert_eq!(*sub, MathNode::Identifier("a".into()));
            assert_eq!(*sup, MathNode::Identifier("b".into()));
        }
        // KaTeX, MathJax and the writer spell a function as `<mi>`.
        for (xml, node) in [
            (
                "<math><mi>lim</mi></math>",
                MathNode::Operator(OperatorAttr {
                    name: "lim".into(),
                    limit_style: LimitStyle::Default,
                }),
            ),
            (
                r#"<math><mi mathvariant="normal">lim</mi></math>"#,
                MathNode::Styled(TextStyle::Normal, vec![MathNode::Identifier("lim".into())]),
            ),
        ] {
            assert_eq!(parse_one(xml), node);
        }
    }

    #[test]
    fn mathjax_operator_rows_preserve_compound_bases() {
        let node = parse_one(
            r#"<math><mrow data-mjx-texclass="OP"><mi>a</mi><mo>+</mo><mi>b</mi></mrow></math>"#,
        );
        let MathNode::MathAtom {
            atom_type: MathAtomType::Op,
            content,
        } = node
        else {
            panic!("{node:?}")
        };
        assert_eq!(
            *content,
            MathNode::Row(vec![
                MathNode::Identifier("a".into()),
                MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
                MathNode::Identifier("b".into())
            ])
        );
    }

    #[test]
    fn movable_under_over_large_operator_round_trips_as_default_nary() {
        let node = parse_one(
            "<math><munderover><mo movablelimits=\"true\">∑</mo><mi>i</mi><mi>n</mi></munderover><mi>x</mi></math>",
        );
        let MathNode::Row(nodes) = node else {
            panic!("expected operator and body row");
        };
        let MathNode::Nary {
            op,
            sub,
            sup,
            limits,
            ..
        } = &nodes[0]
        else {
            panic!("expected default n-ary operator");
        };
        assert_eq!(*op, '∑');
        assert!(sub.is_some() && sup.is_some());
        assert_eq!(*limits, LimitStyle::Default);
    }

    #[test]
    fn explicitly_movable_integral_keeps_under_over_structure() {
        for (tag, expected) in [
            (
                "munder",
                MathNode::Underscript {
                    base: Box::new(MathNode::Symbol(SymbolKind::LargeOp, "∫".into())),
                    under: Box::new(MathNode::Identifier("a".into())),
                    movable_limits: true,
                },
            ),
            (
                "mover",
                MathNode::Overscript {
                    base: Box::new(MathNode::Symbol(SymbolKind::LargeOp, "∫".into())),
                    over: Box::new(MathNode::Identifier("b".into())),
                    movable_limits: true,
                },
            ),
        ] {
            let input = format!(
                "<math><{tag}><mo movablelimits=\"true\">∫</mo><mi>{}</mi></{tag}></math>",
                if tag == "munder" { "a" } else { "b" }
            );
            assert_eq!(parse_one(&input), expected);
            let output =
                crate::convert(&input, crate::Format::MathML, crate::Format::MathML).unwrap();
            assert!(output.contains(&format!("<{tag}><mo movablelimits=\"true\">∫</mo>")));
        }

        let input = "<math><munderover><mo movablelimits=\"true\">∫</mo><mi>a</mi><mi>b</mi></munderover></math>";
        assert!(matches!(
            parse_one(input),
            MathNode::UnderOver {
                movable_limits: true,
                ..
            }
        ));
        let output = crate::convert(input, crate::Format::MathML, crate::Format::MathML).unwrap();
        assert!(output.contains("<munderover><mo movablelimits=\"true\">∫</mo>"));
    }

    #[test]
    fn operator_scripts_and_multi_character_tokens_keep_all_operands() {
        for (tag, bounds) in [
            ("msub", "<mi>a</mi>"),
            ("msup", "<mi>b</mi>"),
            ("msubsup", "<mi>a</mi><mi>b</mi>"),
        ] {
            let input =
                format!(r#"<math><{tag}><mo movablelimits="true">∫</mo>{bounds}</{tag}></math>"#);
            let output = crate::from_mathml(&input).unwrap().to_mathml().unwrap();
            assert!(
                output.contains(&format!(
                    r#"<{tag}><mo movablelimits="false">∫</mo>{bounds}</{tag}>"#
                )),
                "{output}"
            );
        }

        let multi = r#"<math><munder><mo movablelimits="true">∑x</mo><mi>a</mi></munder></math>"#;
        let output = crate::from_mathml(multi).unwrap().to_mathml().unwrap();
        assert!(output.contains(">∑x</mo><mi>a</mi></munder>"), "{output}");
    }

    #[test]
    fn munderover_preserves_both_accent_attributes() {
        let input = "<math><munderover accent=\"true\" accentunder=\"true\"><mo>∫</mo><mo>_</mo><mo>¯</mo></munderover></math>";
        let output = crate::convert(input, crate::Format::MathML, crate::Format::MathML).unwrap();
        // Both marks stay the scripts that they are in a `munderover`.
        assert!(
            output.contains(concat!(
                r#"<mover data-mathema-accent-decoration="script" accent="true">"#,
                r#"<munder data-mathema-accent-decoration="script" accentunder="true">"#,
                "<mo>∫</mo><mo>_</mo></munder><mo>¯</mo></mover>"
            )),
            "{output}"
        );
    }

    #[test]
    fn large_operator_bounds_follow_the_element_and_dictionary_defaults() {
        for (tag, token, bounds, canonical_operator) in [
            (
                "msub",
                "<mo> ∑ </mo>",
                "<mi>i</mi>",
                r#"<mo movablelimits="false">∑</mo>"#,
            ),
            (
                "msup",
                r#"<mo movablelimits="true">∏</mo>"#,
                "<mi>n</mi>",
                r#"<mo movablelimits="false">∏</mo>"#,
            ),
            (
                "munder",
                "<mo> ∑ </mo>",
                "<mi>i</mi>",
                r#"<mo movablelimits="true">∑</mo>"#,
            ),
            (
                "mover",
                "<mrow><mo>⨆</mo></mrow>",
                "<mi>n</mi>",
                r#"<mo movablelimits="true">⨆</mo>"#,
            ),
            (
                "munderover",
                "<mo>∲</mo>",
                "<mi>a</mi><mi>b</mi>",
                r#"<mo movablelimits="false">∲</mo>"#,
            ),
            (
                "msubsup",
                "<mo>⨌</mo>",
                "<mi>a</mi><mi>b</mi>",
                r#"<mo movablelimits="false">⨌</mo>"#,
            ),
        ] {
            let authored = format!("<math><{tag}>{token}{bounds}</{tag}><mi>x</mi></math>");
            let first = crate::from_mathml(&authored).unwrap().to_mathml().unwrap();
            assert!(
                first.contains(&format!(
                    "<{tag}>{canonical_operator}{bounds}</{tag}><mi>x</mi>"
                )),
                "{first}"
            );
            assert_eq!(
                crate::from_mathml(&first).unwrap().to_mathml().unwrap(),
                first
            );
        }
    }

    #[test]
    fn fixed_under_over_large_operator_round_trips_as_forced_limits() {
        let node = parse_one(
            "<math><munderover><mo movablelimits=\"false\">∑</mo><mi>i</mi><mi>n</mi></munderover></math>",
        );
        let MathNode::Nary { limits, .. } = node else {
            panic!("expected forced n-ary operator");
        };
        assert_eq!(limits, LimitStyle::AboveBelow);
    }

    #[test]
    fn mrow() {
        let node = parse_one("<math><mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow></math>");
        assert!(matches!(node, MathNode::Row(_)));
    }

    #[test]
    fn mtext() {
        let node = parse_one("<math><mtext>hello</mtext></math>");
        assert_eq!(node, MathNode::Text(TextStyle::Normal, "hello".into()));
    }

    #[test]
    fn mstyle_preserves_scoped_display_and_script_levels() {
        assert_eq!(
            parse_one(
                r#"<math><mstyle displaystyle="false" scriptlevel="0"><mi>x</mi></mstyle></math>"#
            ),
            MathNode::Row(vec![
                MathNode::StyleSwitch(1),
                MathNode::Identifier("x".into()),
            ])
        );
        assert_eq!(
            parse_one(
                r#"<math display="inline"><mstyle scriptlevel="+1"><mi>x</mi></mstyle></math>"#
            ),
            MathNode::Row(vec![
                MathNode::StyleSwitch(2),
                MathNode::Identifier("x".into()),
            ])
        );
        assert_eq!(
            parse_one(
                r#"<math><mstyle scriptlevel="1"><mstyle scriptlevel="0"><mi>x</mi></mstyle></mstyle></math>"#
            ),
            MathNode::Row(vec![
                MathNode::StyleSwitch(4),
                MathNode::Row(vec![
                    MathNode::StyleSwitch(0),
                    MathNode::Identifier("x".into()),
                ]),
            ])
        );
        let nested = parse_one(
            r#"<math><msup><mi>x</mi><mstyle scriptlevel="+1"><mi>y</mi></mstyle></msup></math>"#,
        );
        assert!(matches!(
            nested,
            MathNode::Superscript {
                sup,
                ..
            } if *sup == MathNode::Row(vec![MathNode::StyleSwitch(3), MathNode::Identifier("y".into())])
        ));
    }

    #[test]
    fn mstyle_mathvariant_and_positional_arity_keep_their_scopes() {
        let styled = parse_one(
            r#"<math><mstyle mathvariant="bold" displaystyle="false" scriptlevel="0"><mi>x</mi></mstyle></math>"#,
        );
        assert_eq!(
            styled,
            MathNode::Styled(
                TextStyle::Bold,
                vec![MathNode::Row(vec![
                    MathNode::StyleSwitch(1),
                    MathNode::Identifier("x".into()),
                ])]
            )
        );

        let fraction = parse_one(
            r#"<math><mfrac><mstyle displaystyle="true"><mn>1</mn></mstyle><mn>2</mn></mfrac></math>"#,
        );
        assert!(matches!(fraction, MathNode::Fraction { .. }));
        let MathNode::Fraction { num, den, .. } = fraction else {
            unreachable!();
        };
        assert!(matches!(*num, MathNode::Row(_)));
        assert_eq!(*den, MathNode::Number("2".into()));
    }

    #[test]
    fn mstyle_mathcolor_materializes_in_the_heap_ast() {
        let node = parse_one(r#"<math><mstyle mathcolor="red"><mi>x</mi></mstyle></math>"#);
        assert_eq!(
            node,
            MathNode::Color {
                color: "red".into(),
                content: Box::new(MathNode::Identifier("x".into())),
            }
        );

        let input = r#"<math><mstyle mathcolor="red"><mi>x</mi><mstyle mathcolor="blue"><mi>y</mi></mstyle><mi>z</mi></mstyle><mi>w</mi></math>"#;
        let result = crate::from_mathml(input).unwrap();
        let heap = result.expr();
        let latex = crate::writer::latex::LatexWriter::write(&heap, &Config::default()).unwrap();
        assert!(latex.contains(r#"\textcolor{red}"#), "{latex}");
        assert!(latex.contains(r#"\textcolor{blue}"#), "{latex}");
        assert_eq!(latex, result.to_latex().unwrap());

        let reparsed = crate::from_latex(&latex).unwrap();
        assert_eq!(reparsed.to_latex().unwrap(), latex);
    }

    #[test]
    fn colored_empty_script_bases_match_heap_and_compact_normalization() {
        for input in [
            r#"<math><msup><mstyle mathcolor="red"><mrow/></mstyle><mn>2</mn></msup></math>"#,
            r#"<math><msup><mstyle mathcolor="red"><mi>x</mi></mstyle><mrow/></msup></math>"#,
        ] {
            let config = Config::default();
            let mut compact = MathmlReader::parse_compact(input, &config).unwrap().expr;
            crate::ast::normalize::normalize_compact_expr(&mut compact).unwrap();
            let compact_latex =
                crate::writer::latex::LatexWriter::write_compact(&compact, &config).unwrap();

            let mut heap = MathmlReader::parse(input, &config).unwrap().expr;
            crate::ast::normalize::normalize_expr(&mut heap).unwrap();
            let heap_latex = crate::writer::latex::LatexWriter::write(&heap, &config).unwrap();
            assert_eq!(compact_latex, heap_latex, "{input}");
            assert_eq!(
                crate::from_latex(&compact_latex)
                    .unwrap()
                    .to_latex()
                    .unwrap(),
                compact_latex
            );
        }
    }

    #[cfg(feature = "render")]
    #[test]
    fn mstyle_mathcolor_renders_through_heap_and_compact_paths() {
        let input = r#"<math><mstyle mathcolor="red"><mi>x</mi><mstyle mathcolor="blue"><mi>y</mi></mstyle><mi>z</mi></mstyle><mi>w</mi></math>"#;
        let result = crate::from_mathml(input).unwrap();
        let options = crate::render::RenderOptions::default();
        let compact_svg = result.to_svg_text().unwrap();
        let heap_svg = crate::render::render_to_svg_text(&result.expr(), &options).unwrap();
        for svg in [compact_svg, heap_svg] {
            assert!(svg.contains(r#"fill="red""#), "{svg}");
            assert!(svg.contains(r#"fill="blue""#), "{svg}");
        }
    }

    #[test]
    fn normalized_heap_and_compact_rows_agree_on_unwritable_color() {
        let xml = r#"<math><mstyle mathcolor="red&amp;blue"><mrow><mi>x</mi><mo>+</mo><mi>y</mi></mrow></mstyle><mi>z</mi></math>"#;
        let cfg = Config::default();
        let mut heap = MathmlReader::parse(xml, &cfg).unwrap().expr;
        let mut compact = MathmlReader::parse_compact(xml, &cfg).unwrap().expr;
        crate::ast::normalize::normalize_expr(&mut heap).unwrap();
        crate::ast::normalize::normalize_compact_expr(&mut compact).unwrap();
        assert_eq!(heap, compact.to_math_expr().unwrap());
    }

    #[test]
    fn mstyle_mathcolor_survives_compact_reimport_and_stays_scoped() {
        let input = r#"<math><mstyle mathcolor="red"><mi>x</mi><mstyle mathcolor="blue"><mi>y</mi></mstyle><mi>z</mi></mstyle><mi>w</mi></math>"#;
        let result = crate::from_mathml(input).unwrap();
        let mathml = result.to_mathml().unwrap();
        assert!(mathml.contains(r#"<mstyle mathcolor="red">"#), "{mathml}");
        assert!(mathml.contains(r#"<mstyle mathcolor="blue">"#), "{mathml}");
        assert!(mathml.ends_with("<mi>w</mi></math>"), "{mathml}");

        let reparsed = crate::from_mathml(&mathml).unwrap();
        assert_eq!(reparsed.to_mathml().unwrap(), mathml);
        assert_eq!(reparsed.to_latex().unwrap(), result.to_latex().unwrap());

        #[cfg(feature = "render")]
        {
            let svg = result.to_svg_text().unwrap();
            assert!(svg.contains(r#"fill="red""#), "{svg}");
            assert!(svg.contains(r#"fill="blue""#), "{svg}");
        }
    }

    #[test]
    fn mstyle_mathcolor_combines_with_mathvariant_without_leaking() {
        let input = r##"<math><mstyle mathcolor="#6495ed" mathvariant="bold"><mi>x</mi></mstyle><mi>y</mi></math>"##;
        let result = crate::from_mathml(input).unwrap();
        let mathml = result.to_mathml().unwrap();
        assert!(mathml.contains(r##"mathcolor="#6495ed""##), "{mathml}");
        assert!(mathml.contains(r#"mathvariant="bold""#), "{mathml}");
        assert!(mathml.ends_with("<mi>y</mi></math>"), "{mathml}");
        assert_eq!(
            crate::from_mathml(&mathml).unwrap().to_mathml().unwrap(),
            mathml
        );
    }

    #[test]
    fn mmultiscripts_apply_script_style_to_post_and_pre_pairs() {
        let node = parse_one(
            r#"<math display="inline"><mmultiscripts>
                <mi>x</mi>
                <mstyle scriptlevel="+1"><mi>i</mi></mstyle>
                <mstyle scriptlevel="+1"><mn>2</mn></mstyle>
                <mprescripts/>
                <mstyle scriptlevel="+1"><mi>j</mi></mstyle>
                <mstyle scriptlevel="+1"><mn>3</mn></mstyle>
            </mmultiscripts></math>"#,
        );
        let expected_script = |node| MathNode::Row(vec![MathNode::StyleSwitch(3), node]);
        assert_eq!(
            node,
            MathNode::PreScripts {
                base: Box::new(MathNode::SubSup {
                    base: Box::new(MathNode::Identifier("x".into())),
                    sub: Box::new(expected_script(MathNode::Identifier("i".into()))),
                    sup: Box::new(expected_script(MathNode::Number("2".into()))),
                }),
                pre_sub: Some(Box::new(expected_script(MathNode::Identifier("j".into())))),
                pre_sup: Some(Box::new(expected_script(MathNode::Number("3".into())))),
            }
        );
    }

    #[test]
    fn accent_under_over_children_keep_base_style() {
        let accent_over = parse_one(
            r#"<math display="inline"><mover accent="true"><mi>x</mi><mstyle scriptlevel="+0"><mo>^</mo></mstyle></mover></math>"#,
        );
        let ordinary_over = parse_one(
            r#"<math display="inline"><mover accent="false"><mi>x</mi><mstyle scriptlevel="+0"><mo>^</mo></mstyle></mover></math>"#,
        );
        assert!(matches!(
            accent_over,
            MathNode::Overscript { over, movable_limits: false, .. }
                if *over == MathNode::Row(vec![MathNode::StyleSwitch(1), MathNode::Symbol(SymbolKind::Ordinary, "^".into())])
        ));
        assert!(matches!(
            ordinary_over,
            MathNode::Overscript { over, movable_limits: true, .. }
                if *over == MathNode::Row(vec![MathNode::StyleSwitch(2), MathNode::Symbol(SymbolKind::Ordinary, "^".into())])
        ));

        let accent_under_over = parse_one(
            r#"<math display="inline"><munderover accent="true" accentunder="true"><mi>x</mi><mstyle scriptlevel="+0"><mo>_</mo></mstyle><mstyle scriptlevel="+0"><mo>^</mo></mstyle></munderover></math>"#,
        );
        assert!(matches!(
            accent_under_over,
            MathNode::Overscript { base, over, movable_limits: false }
                if *over == MathNode::Row(vec![MathNode::StyleSwitch(1), MathNode::Symbol(SymbolKind::Ordinary, "^".into())])
                    && matches!(&*base, MathNode::Underscript { under, movable_limits: false, .. }
                        if **under == MathNode::Row(vec![MathNode::StyleSwitch(1), MathNode::Symbol(SymbolKind::Ordinary, "_".into())]))
        ));

        let display_accent = parse_one(
            r#"<math display="block"><mover accent="true"><mi>x</mi><mstyle scriptlevel="+0"><mo>^</mo></mstyle></mover></math>"#,
        );
        assert!(matches!(
            display_accent,
            MathNode::Overscript { over, movable_limits: false, .. }
                if *over == MathNode::Row(vec![MathNode::StyleSwitch(1), MathNode::Symbol(SymbolKind::Ordinary, "^".into())])
        ));
    }

    #[test]
    fn absent_or_invalid_accent_attributes_use_script_style() {
        for attr in [
            "",
            "accent=\"false\"",
            "accent=\"maybe\"",
            "accent=\"TRUE\"",
        ] {
            let attr = if attr.is_empty() {
                String::new()
            } else {
                format!(" {attr}")
            };
            let xml = format!(
                r#"<math display="inline"><mover{attr}><mi>x</mi><mstyle scriptlevel="+0"><mo>^</mo></mstyle></mover></math>"#
            );
            let node = parse_one(&xml);
            let expected_style = if attr.eq_ignore_ascii_case(" accent=\"TRUE\"") {
                1
            } else {
                2
            };
            assert!(
                matches!(
                    node,
                MathNode::Overscript { ref over, movable_limits: movable, .. }
                        if movable == (expected_style == 2)
                        && **over == MathNode::Row(vec![
                                MathNode::StyleSwitch(expected_style),
                                MathNode::Symbol(SymbolKind::Ordinary, "^".into()),
                            ])
                ),
                "{xml}: {node:?}"
            );
        }
    }

    #[test]
    fn empty_mstyle_does_not_style_following_siblings() {
        for input in [
            r#"<math><mstyle scriptlevel="1"/><mi>x</mi></math>"#,
            r#"<math><mstyle scriptlevel="1"></mstyle><mi>x</mi></math>"#,
            r#"<math><mstyle scriptlevel="1"><mrow/></mstyle><mi>x</mi></math>"#,
        ] {
            assert_eq!(
                parse_one(input),
                MathNode::Row(vec![
                    MathNode::Row(vec![]),
                    MathNode::Identifier("x".into())
                ]),
                "empty style leaked into a sibling for {input}"
            );
        }
        assert_eq!(
            parse_one(
                r#"<math><mstyle scriptlevel="1"><mrow/><mi>x</mi></mstyle><mi>y</mi></math>"#,
            ),
            MathNode::Row(vec![
                MathNode::Row(vec![
                    MathNode::StyleSwitch(4),
                    MathNode::Row(vec![]),
                    MathNode::Identifier("x".into()),
                ]),
                MathNode::Identifier("y".into()),
            ])
        );
    }

    #[test]
    fn mfrac_children_and_mroot_index_use_their_mathml_styles() {
        let fraction = parse_one(
            r#"<math display="block"><mfrac><mstyle scriptlevel="0"><mi>a</mi></mstyle><mstyle scriptlevel="0"><mi>b</mi></mstyle></mfrac></math>"#,
        );
        let MathNode::Fraction { num, den, .. } = fraction else {
            panic!("expected fraction")
        };
        let expected = |name: &str| {
            MathNode::Row(vec![
                MathNode::StyleSwitch(1),
                MathNode::Identifier(name.into()),
            ])
        };
        assert_eq!(*num, expected("a"));
        assert_eq!(*den, expected("b"));

        let root = parse_one(
            r#"<math display="block"><mroot><mi>x</mi><mstyle scriptlevel="-1"><mi>i</mi></mstyle></mroot></math>"#,
        );
        let MathNode::Root { index, .. } = root else {
            panic!("expected root")
        };
        assert_eq!(
            *index,
            MathNode::Row(vec![
                MathNode::StyleSwitch(2),
                MathNode::Identifier("i".into()),
            ])
        );
    }

    #[test]
    fn mstyle_relative_levels_are_applied_before_tex_clamping() {
        let node = parse_one(
            r#"<math><mstyle scriptlevel="4"><mstyle scriptlevel="-3"><mi>x</mi></mstyle></mstyle></math>"#,
        );
        assert_eq!(
            node,
            MathNode::Row(vec![
                MathNode::StyleSwitch(5),
                MathNode::Row(vec![
                    MathNode::StyleSwitch(4),
                    MathNode::Identifier("x".into()),
                ]),
            ])
        );
    }

    #[test]
    fn invalid_mstyle_hints_are_ignored_without_creating_markers() {
        assert_eq!(
            parse_one(
                r#"<math><mstyle displaystyle="perhaps" scriptlevel="+"><mi>x</mi></mstyle><mi>y</mi></math>"#,
            ),
            MathNode::Row(vec![
                MathNode::Identifier("x".into()),
                MathNode::Identifier("y".into()),
            ])
        );
        assert_eq!(
            parse_one(
                r#"<math><mstyle displaystyle="perhaps" scriptlevel="+1"><mi>x</mi></mstyle></math>"#,
            ),
            MathNode::Row(vec![
                MathNode::StyleSwitch(4),
                MathNode::Identifier("x".into()),
            ])
        );
    }

    #[test]
    fn mstyle_inside_text_sized_enclosures_keeps_existing_heuristic() {
        let node = parse_one(
            r#"<math><menclose notation="actuarial"><mstyle displaystyle="false" scriptlevel="0"><mi>x</mi></mstyle></menclose></math>"#,
        );
        assert!(matches!(
            node,
            MathNode::Actuarial {
                text_mode: true,
                ..
            }
        ));
    }

    #[test]
    fn enclosure_keeps_the_text_style_of_one_child_among_siblings() {
        let xml = r#"<math><menclose notation="actuarial"><mstyle displaystyle="false" scriptlevel="0" mathvariant="bold"><mi>x</mi></mstyle><mi>y</mi></menclose></math>"#;
        let MathNode::Actuarial { content, text_mode } = parse_one(xml) else {
            panic!("expected actuarial enclosure")
        };
        assert!(!text_mode);
        let MathNode::Row(children) = *content else {
            panic!("expected two children")
        };
        assert!(
            matches!(&children[..], [MathNode::Row(group), MathNode::Identifier(y)]
            if y == "y" && matches!(&group[..], [MathNode::StyleSwitch(1), MathNode::Styled(TextStyle::Bold, _)]))
        );
    }

    #[test]
    fn mtext_collapses_xml_whitespace_and_preserves_rendered_spaces() {
        let variants = [
            ("bold", TextStyle::Bold),
            ("italic", TextStyle::Italic),
            ("bold-italic", TextStyle::BoldItalic),
            ("monospace", TextStyle::Monospace),
            ("sans-serif", TextStyle::SansSerif),
            ("bold-sans-serif", TextStyle::SansSerifBold),
            ("sans-serif-italic", TextStyle::SansSerifItalic),
            ("sans-serif-bold-italic", TextStyle::SansSerifBoldItalic),
            ("double-struck", TextStyle::DoubleStruck),
            ("script", TextStyle::Script),
            ("bold-script", TextStyle::BoldScript),
            ("fraktur", TextStyle::Fraktur),
            ("bold-fraktur", TextStyle::BoldFraktur),
        ];
        for (variant, style) in variants {
            let input = format!(
                "<math><mtext mathvariant=\"{variant}\" xml:space=\"preserve\"> \t a \n &lt; b \r </mtext></math>"
            );
            let expected = MathNode::Text(style, "a < b".into());
            assert_eq!(parse_one(&input), expected, "variant: {variant}");

            let compact = MathmlReader::parse_compact(&input, &Config::default())
                .unwrap()
                .to_parse_result()
                .unwrap();
            assert_eq!(compact.expr.nodes, vec![expected], "variant: {variant}");
        }

        let node = parse_one("<math><mtext>\u{00a0} a  b \u{00a0}</mtext></math>");
        assert_eq!(
            node,
            MathNode::Text(TextStyle::Normal, "\u{00a0} a b \u{00a0}".into())
        );
    }

    #[test]
    fn mfenced() {
        let node = parse_one("<math><mfenced open=\"(\" close=\")\"><mi>x</mi></mfenced></math>");
        assert!(matches!(node, MathNode::Fenced { .. }));
    }

    #[test]
    fn mfenced_unescapes_attribute_entities() {
        let node =
            parse_one(r#"<math><mfenced open="&lt;" close="&gt;"><mi>x</mi></mfenced></math>"#);
        assert_eq!(
            node,
            MathNode::Fenced {
                open: "<".into(),
                close: ">".into(),
                content: vec![FencedItem::Element(MathNode::Identifier("x".into()))],
            }
        );
    }

    #[test]
    fn mfenced_preserves_default_and_authored_separators() {
        let default_input = "<math><mfenced><mi>a</mi><mi>b</mi><mi>c</mi></mfenced></math>";
        let default = parse_one(default_input);
        assert!(matches!(
            default,
            MathNode::Fenced { content, .. }
                if matches!(&content[..], [
                    FencedItem::Element(_),
                    FencedItem::Element(MathNode::Symbol(SymbolKind::Punctuation, separator)),
                    FencedItem::Element(_),
                    FencedItem::Element(MathNode::Symbol(SymbolKind::Punctuation, separator2)),
                    FencedItem::Element(_),
                ] if separator == "," && separator2 == ",")
        ));
        let default_output = crate::from_mathml(default_input)
            .unwrap()
            .to_mathml()
            .unwrap();
        assert!(default_output.contains(r#"<mo separator="true">,</mo>"#));
        assert!(
            !default_output.contains(
                r#"<mo fence="true" form="infix" stretchy="true" symmetric="true">,</mo>"#
            )
        );
        let default_latex = crate::from_mathml(default_input)
            .unwrap()
            .to_latex()
            .unwrap();
        assert!(default_latex.contains(','), "{default_latex}");
        assert!(!default_latex.contains(r#"\middle,"#), "{default_latex}");

        let repeated = parse_one(
            r#"<math><mfenced separators=";" open="[" close="]"><mi>a</mi><mi>b</mi><mi>c</mi></mfenced></math>"#,
        );
        assert!(matches!(
            repeated,
            MathNode::Fenced { content, open, close }
                if open == "["
                    && close == "]"
                    && content.iter().filter_map(|item| match item {
                        FencedItem::Element(MathNode::Symbol(SymbolKind::Punctuation, separator)) => {
                            Some(separator.as_str())
                        },
                        FencedItem::Element(_) | FencedItem::Middle(_) => None,
                    }).eq([";", ";"])
        ));

        let listed = parse_one(
            r#"<math><mfenced separators="  ,   ;  " open="{" close="}"><mi>a</mi><mi>b</mi><mi>c</mi><mi>d</mi></mfenced></math>"#,
        );
        assert!(matches!(
            listed,
            MathNode::Fenced { content, .. }
                if content.iter().filter_map(|item| match item {
                    FencedItem::Element(MathNode::Symbol(SymbolKind::Punctuation, separator)) => {
                        Some(separator.as_str())
                    },
                    FencedItem::Element(_) | FencedItem::Middle(_) => None,
                }).eq([",", ";", ";"])
        ));

        let suppressed = parse_one(
            r#"<math><mfenced separators="" open="(" close=")"><mi>a</mi><mi>b</mi></mfenced></math>"#,
        );
        assert!(matches!(
            suppressed,
            MathNode::Fenced { content, .. }
                if content.iter().all(|item| matches!(item, FencedItem::Element(_)))
        ));
    }

    #[test]
    fn mfenced_vertical_separator_stays_punctuation_but_true_middle_stays_stretchy() {
        let fenced = crate::from_mathml(
            r#"<math><mfenced separators="|"><mi>a</mi><mi>b</mi></mfenced></math>"#,
        )
        .unwrap();
        let fenced_output = fenced.to_mathml().unwrap();
        assert!(fenced_output.contains(r#"<mo separator="true">|</mo>"#));
        assert!(
            !fenced_output.contains(
                r#"<mo fence="true" form="infix" stretchy="true" symmetric="true">|</mo>"#
            )
        );
        assert_eq!(
            crate::from_mathml(&fenced_output).unwrap().expr(),
            fenced.expr()
        );

        let middle = crate::from_latex(r#"\left( a \middle\langle b \right)"#).unwrap();
        let middle_output = middle.to_mathml().unwrap();
        assert!(middle_output.contains("<mo fence=\"true\""));
        assert!(middle_output.contains("⟨"));
        assert!(
            !middle_output.contains(r#"<mo separator="true">⟨</mo>"#),
            "{middle_output}"
        );
    }

    #[test]
    fn mfenced_keeps_one_sided_classed_delimiters_in_content() {
        let config = Config::default();
        for source in [
            r#"<math><mfenced open="(" close=")"><mo data-mjx-texclass="OPEN">(</mo></mfenced></math>"#,
            r#"<math><mfenced open="(" close=")"><mo data-mjx-texclass="CLOSE">)</mo></mfenced></math>"#,
            r#"<math><mfenced open="(" close=")"><mo data-mjx-texclass="OPEN">(</mo><mo data-mjx-texclass="CLOSE">)</mo></mfenced></math>"#,
            r#"<math><mfenced open="(" close=")"><mo data-mjx-texclass="CLOSE">(</mo></mfenced><mfenced open="[" close="]"><mo data-mjx-texclass="OPEN">]</mo></mfenced></math>"#,
        ] {
            let original = crate::from_mathml(source).unwrap();
            let compact = original.to_mathml().unwrap();
            let heap =
                crate::writer::mathml::MathmlWriter::write(&original.expr(), &config).unwrap();
            assert_eq!(heap, compact, "heap and compact writers diverged: {source}");
            assert!(compact.contains(r#"fence="false""#), "{compact}");
            let reparsed = crate::from_mathml(&compact).unwrap();
            assert_eq!(reparsed.expr(), original.expr(), "{source}: {compact}");
            assert_eq!(reparsed.to_mathml().unwrap(), compact, "{source}");
        }
        let marked = crate::from_mathml(
            r#"<math><mfenced open="(" close=")"><mo data-mjx-texclass="OPEN">(</mo></mfenced></math>"#,
        )
        .unwrap()
        .to_mathml()
        .unwrap();
        assert!(
            marked.contains(r#"fence="false""#) && marked.contains(r#"form="prefix""#),
            "{marked}"
        );
        assert!(!marked.contains("data-mjx-texclass"), "{marked}");
        let sized = crate::from_mathml(
            r#"<math><mfenced open="(" close=")"><mo mathsize="20pt" data-mjx-texclass="OPEN">(</mo></mfenced><mi>x</mi></math>"#,
        )
        .unwrap();
        let sized_compact = sized.to_mathml().unwrap();
        let sized_heap =
            crate::writer::mathml::MathmlWriter::write(&sized.expr(), &config).unwrap();
        assert_eq!(sized_heap, sized_compact);
        assert!(sized_compact.contains(r#"mathsize="20pt" fence="false""#));
        let sized_reparsed = crate::from_mathml(&sized_compact).unwrap();
        assert_eq!(sized_reparsed.expr(), sized.expr());
        assert_eq!(sized_reparsed.to_mathml().unwrap(), sized_compact);
    }

    #[test]
    fn directional_bars_keep_their_class_inside_and_outside_fences() {
        let config = Config::default();
        for (command, glyph, class) in [
            (r"\lvert", "|", "OPEN"),
            (r"\rvert", "|", "CLOSE"),
            (r"\lVert", "‖", "OPEN"),
            (r"\rVert", "‖", "CLOSE"),
        ] {
            let sized = format!(
                r#"<math><mfenced><mo fence="false" mathsize="20pt" data-mjx-texclass="{class}">{glyph}</mo></mfenced></math>"#
            );
            for original in [
                crate::from_latex(command).unwrap(),
                crate::from_latex(&format!(r"\left({command}\right)")).unwrap(),
                crate::from_latex(&format!(r"\left({command} x\right)")).unwrap(),
                crate::from_mathml(&sized).unwrap(),
            ] {
                let xml = original.to_mathml().unwrap();
                assert!(
                    xml.contains(&format!(r#"data-mjx-texclass="{class}""#)),
                    "{xml}"
                );
                assert_eq!(
                    crate::writer::mathml::MathmlWriter::write(&original.expr(), &config).unwrap(),
                    xml
                );
                let reread = crate::from_mathml(&xml).unwrap();
                assert_eq!(reread.expr().nodes, original.expr().nodes, "{xml}");
                assert_eq!(reread.to_mathml().unwrap(), xml);
            }
        }
    }

    #[test]
    fn angle_delimiters_omit_redundant_fence_content_class_markers() {
        let config = Config::default();
        for (glyph, class, form) in [("⟨", "OPEN", "prefix"), ("⟩", "CLOSE", "postfix")] {
            let source = format!(
                r#"<math><mfenced open="(" close=")"><mo data-mjx-texclass="{class}">{glyph}</mo></mfenced></math>"#
            );
            let original = crate::from_mathml(&source).unwrap();
            let compact = original.to_mathml().unwrap();
            let heap =
                crate::writer::mathml::MathmlWriter::write(&original.expr(), &config).unwrap();
            assert_eq!(heap, compact, "{source}");
            assert!(compact.contains(&format!(r#"fence="false" stretchy="false" form="{form}""#)));
            assert!(!compact.contains("data-mjx-texclass"), "{compact}");
            let reread = crate::from_mathml(&compact).unwrap();
            assert_eq!(reread.expr(), original.expr(), "{source}: {compact}");
            assert_eq!(reread.to_mathml().unwrap(), compact);
        }

        let unicode = crate::from_latex(r#"\left(\langle\right)"#)
            .unwrap()
            .to_unicode_math()
            .unwrap();
        let from_unicode = crate::from_unicode_math(&unicode).unwrap();
        let unicode_mathml = from_unicode.to_mathml().unwrap();
        assert!(unicode_mathml.contains(r#"fence="false" stretchy="false" form="prefix">⟨"#));
        assert!(
            !unicode_mathml.contains("data-mjx-texclass"),
            "{unicode_mathml}"
        );
        assert_eq!(
            crate::from_mathml(&unicode_mathml)
                .unwrap()
                .to_mathml()
                .unwrap(),
            unicode_mathml
        );
    }

    #[test]
    fn writer_fences_reimport_with_middle_delimiters() {
        for source in [
            r"\left( x \middle| y \right)",
            r"\left| x \middle| y \right|",
        ] {
            let first = crate::from_latex(source).unwrap();
            let mathml = first.to_mathml().unwrap();
            let reparsed = crate::from_mathml(&mathml).unwrap();
            assert_eq!(reparsed.to_latex().unwrap(), first.to_latex().unwrap());
            assert!(matches!(
                reparsed.expr().nodes.as_slice(),
                [MathNode::Fenced { content, .. }]
                    if content.iter().any(|item| matches!(item, FencedItem::Middle(_)))
            ));
        }
    }

    #[test]
    fn literal_and_invisible_middle_delimiters_round_trip_in_their_outer_fence() {
        for source in [
            r"\left(x|y\right)",
            r"\left[x\middle. y\right]",
            r"\left(\left[x|y\right]\middle|z\right)",
        ] {
            let original = crate::from_latex(source).unwrap();
            let mathml = original.to_mathml().unwrap();
            let imported = crate::from_mathml(&mathml).unwrap();
            assert_eq!(imported.expr(), original.expr(), "{mathml}");
            assert_eq!(imported.to_mathml().unwrap(), mathml);
            assert_eq!(imported.to_latex().unwrap(), original.to_latex().unwrap());
            #[cfg(feature = "render")]
            assert_eq!(
                crate::test_svg::drawing(imported.to_svg_text().unwrap()),
                crate::test_svg::drawing(original.to_svg_text().unwrap())
            );
        }
        let empty = r#"<math><mrow><mo fence="true">(</mo><mo fence="true"/><mi>x</mi><mo fence="true">)</mo></mrow></math>"#;
        assert!(matches!(parse_one(empty), MathNode::Fenced { content, .. }
            if matches!(&content[..], [FencedItem::Middle(s), FencedItem::Element(_)] if s.is_empty())));
    }

    #[test]
    fn operator_attributes_are_local_to_each_direct_child() {
        let plus = r#"<math><mrow><mo fence="true">(</mo><mi>a</mi><mo form="infix">+</mo><mi>b</mi><mo fence="true">)</mo></mrow></math>"#;
        assert!(
            matches!(parse_one(plus), MathNode::Fenced { content, .. } if matches!(&content[1], FencedItem::Element(MathNode::Symbol(_, s)) if s == "+"))
        );
        let bars = r#"<math><mrow><mo fence="true" form="prefix">|</mo><mi>x</mi><mo fence="true" form="postfix">|</mo></mrow></math>"#;
        assert!(matches!(parse_one(bars), MathNode::Fenced { content, .. } if content.len() == 1));
        for constraint in [
            r#"maxsize="1em""#,
            r#"minsize="3em""#,
            r#"lspace="0.4em""#,
            r#"symmetric="false""#,
            r#"style="font-size: 10px""#,
        ] {
            let xml = format!(
                r#"<math><mrow><mo fence="true" {constraint}>(</mo><mi>x</mi><mo fence="true">)</mo></mrow></math>"#
            );
            assert!(matches!(parse_one(&xml), MathNode::Row(_)), "{xml}");
        }
    }

    #[test]
    fn infix_form_without_a_fence_does_not_create_a_middle() {
        for attributes in [
            r#"form="infix""#,
            r#"fence="false" form="infix""#,
            r#"stretchy="true" symmetric="true""#,
        ] {
            let xml = format!(
                r#"<math><mrow><mo fence="true">(</mo><mi>x</mi><mo {attributes}>|</mo><mi>y</mi><mo fence="true">)</mo></mrow></math>"#
            );
            assert!(
                matches!(parse_one(&xml), MathNode::Fenced {content,..}
                if content.iter().all(|v|matches!(v,FencedItem::Element(_)))),
                "{xml}"
            );
        }
        let original = crate::from_latex(r"\left(1\middle] 2\right)").unwrap();
        let reimport = crate::from_mathml(&original.to_mathml().unwrap()).unwrap();
        assert_eq!(original.to_latex().unwrap(), reimport.to_latex().unwrap());
    }

    #[test]
    fn adjacent_fence_pairs_and_explicit_endpoint_roles_are_preserved() {
        for inputs in [
            r#"<mo fence="true">(</mo><mi>a</mi><mo>)</mo><mo>(</mo><mi>b</mi><mo fence="true">)</mo>"#,
            r#"<mo fence="true" form="prefix">|</mo><mi>a</mi><mo>|</mo><mo>|</mo><mi>b</mi><mo fence="true" form="postfix">|</mo>"#,
            r#"<mo fence="true">(</mo><mi>a</mi><mo fence="true">)</mo><mo fence="true">(</mo><mi>b</mi><mo fence="true">)</mo>"#,
            r#"<mo fence="true" form="postfix">(</mo><mi>a</mi><mo fence="true">)</mo>"#,
            r#"<mo fence="true">(</mo><mi>a</mi><mo fence="true" form="infix">)</mo>"#,
        ] {
            let xml = format!("<math><mrow>{inputs}</mrow></math>");
            assert!(matches!(parse_one(&xml), MathNode::Row(_)), "{xml}");
        }
    }

    #[test]
    fn ambiguous_or_one_sided_fence_rows_stay_rows() {
        let one_sided = r#"<math><mrow><mo fence="true">|</mo><mi>x</mi></mrow></math>"#;
        assert!(matches!(
            parse_one(one_sided),
            MathNode::Row(children)
                if matches!(children.first(), Some(MathNode::Symbol(SymbolKind::Fence, _)))
        ));

        let literal = r#"<math><mrow><mo fence="true">(</mo><mi>x</mi><mo fence="true" stretchy="true" form="prefix">|</mo><mi>y</mi><mo fence="true">)</mo></mrow></math>"#;
        assert!(
            matches!(parse_one(literal), MathNode::Fenced { content, .. }
            if content.iter().all(|item| matches!(item, FencedItem::Element(_))))
        );

        let fixed = r#"<math><mrow><mo fence="true" stretchy="false">(</mo><mi>x</mi><mo fence="true" stretchy="false">)</mo></mrow></math>"#;
        assert!(matches!(parse_one(fixed), MathNode::Row(_)));
    }

    #[test]
    #[cfg(feature = "render")]
    fn smallmatrix_arraystretch_survives_mathml_reimport() {
        for source in [
            r"\begin{smallmatrix}a\end{smallmatrix}",
            r"\begin{smallmatrix}a&b\\c&d\end{smallmatrix}",
            r"x^{\begin{smallmatrix}a&b\\c&d\end{smallmatrix}}",
        ] {
            let original = crate::from_latex(source).unwrap();
            let mathml = original.to_mathml().unwrap();
            assert!(
                mathml.contains("data-mathema-arraystretch=\"50%\""),
                "{mathml}"
            );
            assert!(
                mathml.contains("data-mathema-array-environment=\"smallmatrix\""),
                "{mathml}"
            );
            assert!(mathml.contains("rowspacing=\"0.1em\""), "{mathml}");
            assert!(mathml.contains("columnspacing=\"0.2778em\""), "{mathml}");
            let reimported = crate::from_mathml(&mathml).unwrap();
            assert_eq!(
                crate::test_svg::drawing(original.to_svg().unwrap()),
                crate::test_svg::drawing(reimported.to_svg().unwrap())
            );
            assert_eq!(mathml, reimported.to_mathml().unwrap());
            assert!(
                reimported
                    .to_latex()
                    .unwrap()
                    .contains(r"\begin{smallmatrix}")
            );
            assert!(!reimported.to_latex().unwrap().contains(r"\scriptstyle"));
        }

        let authored = crate::from_mathml(
            r#"<math><mtable rowspacing="0em"><mtr><mtd><mi>a</mi></mtd></mtr></mtable></math>"#,
        )
        .unwrap();
        assert!(
            !authored
                .to_mathml()
                .unwrap()
                .contains("data-mathema-arraystretch")
        );

        let contradictory = crate::from_mathml(
            r#"<math><mtable data-mathema-array-environment="smallmatrix" data-mathema-arraystretch="100%"><mtr><mtd><mi>a</mi></mtd></mtr></mtable></math>"#,
        )
        .unwrap();
        assert!(
            !contradictory
                .to_latex()
                .unwrap()
                .contains(r"\begin{smallmatrix}")
        );
    }

    #[test]
    fn mathml_preserves_an_operator_names_form_across_display_modes() {
        for (src, expected) in [
            (r"\operatorname{\overline{x}}", OperatorNameForm::Unstarred),
            (
                r"\operatorname*{\overline{x}}",
                OperatorNameForm::Starred(LimitStyle::Default),
            ),
            (
                r"\operatorname*{\overline{x}}\limits",
                OperatorNameForm::Starred(LimitStyle::AboveBelow),
            ),
            (
                r"\operatorname*{\overline{x}}\nolimits",
                OperatorNameForm::Starred(LimitStyle::SubSup),
            ),
        ] {
            for mode in [DisplayStyle::Inline, DisplayStyle::Block] {
                let cfg = Config::default().with_display(mode);
                let parsed = crate::from_latex_with(&format!("{src}_i^j"), &cfg).unwrap();
                let xml = parsed.to_mathml().unwrap();
                let imported = crate::from_mathml(&xml).unwrap();
                assert!(
                    matches!(&imported.expr().nodes[..], [MathNode::SubSup { base, .. }]
                    if matches!(base.as_ref(), MathNode::StructuredOperator { form, .. } if *form == expected)),
                    "{src}: {xml}"
                );
                assert_eq!(
                    parsed.to_latex().unwrap(),
                    imported.to_latex().unwrap(),
                    "{src}"
                );
            }
        }
        let xml = r#"<math><mrow data-mjx-texclass="OP" data-mathema-structured-operator="starred-default"/></math>"#;
        assert!(matches!(
            &crate::from_mathml(xml).unwrap().expr().nodes[..],
            [MathNode::StructuredOperator {
                form: OperatorNameForm::Starred(LimitStyle::Default),
                ..
            }]
        ));
    }

    #[test]
    fn ragged_mtable_uses_columns_first_occupied_in_later_rows() {
        let xml = r#"<math><mtable><mtr/><mtr><mtd columnalign="left"><mi>a</mi></mtd></mtr><mtr><mtd><mi>b</mi></mtd><mtd columnalign="right"/></mtr><mtr><mtd/><mtd><mi>c</mi></mtd></mtr></mtable></math>"#;
        let result = crate::from_mathml(xml).unwrap();
        let MathNode::Array { columns, rows, .. } = &result.expr().nodes[0] else {
            panic!("expected an authored array");
        };
        assert_eq!(columns, &[ColumnAlign::Left, ColumnAlign::Right]);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows.iter().map(Vec::len).collect::<Vec<_>>(), [0, 1, 2, 2]);
        assert!(
            matches!(&rows[3][1][..], [MathNode::AlignedCell { content, .. }] if matches!(content.as_ref(), MathNode::Identifier(s) if s == "c"))
        );
        let round_trip = crate::from_mathml(&result.to_mathml().unwrap()).unwrap();
        let MathNode::Array { rows, .. } = &round_trip.expr().nodes[0] else {
            panic!("expected round-tripped array");
        };
        assert_eq!(rows.iter().map(Vec::len).collect::<Vec<_>>(), [0, 1, 2, 2]);
        let wide = format!(
            "<math><mtable>{}<mtr>{}</mtr></mtable></math>",
            "<mtr/>".repeat(256),
            "<mtd/>".repeat(256)
        );
        assert!(matches!(
            crate::from_mathml(&wide),
            Err(Error::LimitExceeded {
                kind: crate::error::LimitKind::ListLength,
                ..
            })
        ));
    }

    #[test]
    fn columnspan_checks_the_remaining_width_before_reading_the_cell() {
        for span in ["2", "65536", "99999999999999999999999999999999999999"] {
            let xml = format!(r#"<mtr><mtd columnspan="{span}"><mi>unused</mi></mtd></mtr>"#);
            let mut parser = MathmlCompactParser::new(&xml, DisplayStyle::Inline).unwrap();
            assert!(matches!(parser.reader.read_event(), Ok(Event::Start(_))));
            let mut table = MathmlTable::default();
            assert!(matches!(
                parser.parse_table_row("mtr", &[], 1, &mut table),
                Err(crate::Error::LimitExceeded {
                    kind: crate::error::LimitKind::ListLength,
                    ..
                })
            ));
            assert_eq!(parser.arena.string_count(), 0);
        }
        assert_eq!(
            parse_column_span(Some("65535".into()), AstArena::MAX_CHILDREN).unwrap(),
            65535
        );
    }

    #[test]
    fn rectangular_limit_is_checked_before_parsing_an_excess_cell() {
        let source = format!(
            "<math><mtable>{}<mtr>{}<mtd>{}x{}</mtd></mtr></mtable></math>",
            "<mtr/>".repeat(256),
            "<mtd/>".repeat(255),
            "<msqrt>".repeat(150),
            "</msqrt>".repeat(150)
        );
        assert!(matches!(
            crate::from_mathml(&source),
            Err(Error::LimitExceeded {
                kind: crate::error::LimitKind::ListLength,
                ..
            })
        ));
    }

    #[test]
    fn full_row_accepts_whitespace_and_does_not_intern_excess_text() {
        for (suffix, accepted) in [
            ("  &#x2009;&nbsp;", true),
            ("x", false),
            ("&alpha;", false),
            ("&unknown;", false),
        ] {
            let xml = format!("<mtr><mtd/>{suffix}</mtr>");
            let mut parser = MathmlCompactParser::new(&xml, DisplayStyle::Inline).unwrap();
            assert!(matches!(parser.reader.read_event(), Ok(Event::Start(_))));
            let mut table = MathmlTable::default();
            let result = parser.parse_table_row("mtr", &[], 1, &mut table);
            assert_eq!(result.is_ok(), accepted, "{suffix}");
            assert_eq!(table.cells.len(), 1);
            assert_eq!(parser.arena.string_count(), 0);
        }
    }

    #[test]
    fn authored_table_row_and_cell_alignment_follow_mathml_precedence() {
        let inherited = r#"<math><mtable columnalign="left"><mtr><mtd><mi>a</mi></mtd><mtd><mi>b</mi></mtd></mtr></mtable></math>"#;
        let inherited = crate::from_mathml(inherited).unwrap();
        let MathNode::Array { columns, .. } = &inherited.expr().nodes[0] else {
            panic!("expected an inherited table")
        };
        assert_eq!(columns, &[ColumnAlign::Left, ColumnAlign::Left]);

        let table = r#"<math><mtable columnalign="left right"><mtr><mtd><mi>a</mi></mtd><mtd columnalign="center"><mi>b</mi></mtd><mtd><mi>c</mi></mtd></mtr><mtr columnalign="right left"><mtd><mi>d</mi></mtd><mtd><mi>e</mi></mtd><mtd columnalign="left"><mi>f</mi></mtd></mtr></mtable></math>"#;
        let result = crate::from_mathml(table).unwrap();
        let MathNode::Array { columns, rows, .. } = &result.expr().nodes[0] else {
            panic!("expected an authored table")
        };
        // The table list supplies the first row, the row list overrides the
        // second row, and an mtd value wins over both. Each column takes its
        // initial alignment from the first row occupying it.
        assert_eq!(
            columns,
            &[ColumnAlign::Left, ColumnAlign::Center, ColumnAlign::Right]
        );
        assert_eq!(rows.len(), 2);
        let canonical = result.to_latex().unwrap();
        assert!(
            canonical.contains(r"\begin{array}{@{}lcr@{}}"),
            "{canonical}"
        );
    }

    #[test]
    #[cfg(feature = "render")]
    fn conflicting_authored_cell_alignment_survives_heap_and_compact_routes() {
        let source = r#"<math><mtable columnalign="left left"><mtr><mtd><mi>a</mi></mtd><mtd><mi>b</mi></mtd></mtr><mtr columnalign="right right"><mtd><mi>LONG</mi></mtd><mtd columnalign="center"><mi>c</mi></mtd></mtr></mtable></math>"#;
        let parsed = crate::from_mathml(source).unwrap();
        let compact_xml = parsed.to_mathml().unwrap();
        let reparsed = crate::from_mathml(&compact_xml).unwrap();
        assert_eq!(compact_xml, reparsed.to_mathml().unwrap());
        assert_eq!(parsed.to_svg().unwrap(), reparsed.to_svg().unwrap());
        let latex = parsed.to_latex().unwrap();
        assert!(latex.contains(r"\multicolumn{1}{@{}r"));
        let latex_reparsed = crate::from_latex(&latex).unwrap();
        let with_tex = crate::SvgOptions::default().with_source_metadata(true);
        assert_eq!(
            parsed.to_svg_with_svg_options(&with_tex).unwrap(),
            latex_reparsed.to_svg().unwrap()
        );
        let MathNode::Array { rows, .. } = &parsed.expr().nodes[0] else {
            panic!("expected table array");
        };
        assert!(
            rows.iter()
                .flatten()
                .any(|cell| matches!(cell.as_slice(), [MathNode::AlignedCell { .. }]))
        );
        let compact = MathmlReader::parse_compact(source, &Config::default()).unwrap();
        assert_eq!(compact.expr.to_math_expr().unwrap(), parsed.expr());
        let converted =
            crate::convert(source, crate::Format::MathML, crate::Format::MathML).unwrap();
        assert!(
            converted.contains(r#"<mtd columnalign="right"><mi mathvariant="normal">LONG</mi>"#)
        );
    }

    #[test]
    fn canonical_latex_preserves_both_sides_of_table_column_defaults() {
        use crate::reader::latex::LatexReader;
        use crate::writer::{Writer, latex::LatexWriter};

        let config = Config::default();
        let native = r"\begin{array}{lll}\multicolumn{1}{r}{LONG}&\multicolumn{1}{c}{c}&\multicolumn{1}{r}{x}\end{array}";
        let compact = LatexReader::parse_compact(native, &config).unwrap().expr;
        let latex = LatexWriter::write_compact(&compact, &config).unwrap();
        assert!(!latex.contains("@{}"), "{latex}");
        assert_eq!(latex.matches(r"\multicolumn{1}{r}").count(), 2);
        assert!(latex.contains(r"\multicolumn{1}{c}"));

        let xml = r#"<math><mtable columnalign="left"><mtr><mi>a</mi><mi>b</mi><mi>c</mi></mtr><mtr columnalign="right"><mi>x</mi><mi>y</mi><mi>z</mi></mtr></mtable></math>"#;
        let latex = crate::from_mathml(xml).unwrap().to_latex().unwrap();
        assert!(latex.contains(r"\begin{array}{@{}lll@{}}"), "{latex}");
        for arg in ["@{}r", "r", "r@{}"] {
            assert!(
                latex.contains(&format!(r"\multicolumn{{1}}{{{arg}}}")),
                "{latex}"
            );
        }
    }

    #[test]
    fn aligned_text_uses_the_normal_text_escapes() {
        let xml = r#"<math><mtable><mtr><mi>x</mi></mtr><mtr><mtd columnalign="right"><mtext>A#--B\c</mtext></mtd></mtr></mtable></math>"#;
        let parsed = crate::from_mathml(xml).unwrap();
        let latex = parsed.to_latex().unwrap();
        assert!(latex.contains(r"\text{A\#-{}-B$\backslash$c}"), "{latex}");
        let recovered = crate::from_latex(&latex).unwrap().to_mathml().unwrap();
        assert!(recovered.contains(r"<mtext>A#--B\c</mtext>"), "{recovered}");
    }

    #[test]
    fn empty_table_retains_its_type_in_both_xml_forms() {
        let short = crate::from_mathml("<math><mtable/></math>").unwrap();
        let long = crate::from_mathml("<math><mtable></mtable></math>").unwrap();
        assert!(
            matches!(&short.expr().nodes[..], [MathNode::Array { rows, .. }] if rows.is_empty())
        );
        assert_eq!(short.expr(), long.expr());
        assert_eq!(short.to_mathml().unwrap(), long.to_mathml().unwrap());
    }

    #[test]
    fn bare_empty_table_forms_are_equivalent() {
        let short = crate::from_mathml("<mtable/>").unwrap();
        let long = crate::from_mathml("<mtable></mtable>").unwrap();
        assert!(matches!(
            &short.expr().nodes[..],
            [MathNode::Array { rows, .. }] if rows.is_empty()
        ));
        assert_eq!(short.expr(), long.expr());
        assert_eq!(short.to_mathml().unwrap(), long.to_mathml().unwrap());
    }

    #[test]
    fn bare_table_does_not_discard_following_fragment_elements() {
        for table in ["<mtable/>", "<mtable></mtable>"] {
            let fragment = crate::from_mathml(&format!("{table}<mi>x</mi>")).unwrap();
            assert!(
                matches!(&fragment.expr().nodes[..], [MathNode::Array { .. }, MathNode::Identifier(x)] if x == "x")
            );
        }
        let short = crate::from_mathml(r#"<math display="block"/>"#).unwrap();
        let long = crate::from_mathml(r#"<math display="block"></math>"#).unwrap();
        assert_eq!(short.expr(), long.expr());
    }

    #[test]
    fn alignment_lists_do_not_create_columns_or_hide_later_overrides() {
        for (xml, expected) in [
            (
                r#"<mtable columnalign="left right center"><mtr><mtd/></mtr></mtable>"#,
                vec![ColumnAlign::Left],
            ),
            (
                r#"<mtable columnalign="right left"><mtr/><mtr columnalign="left"><mtd/></mtr><mtr><mtd/><mtd columnalign="right"/></mtr></mtable>"#,
                vec![ColumnAlign::Left, ColumnAlign::Right],
            ),
            (
                r#"<mtable columnalign="left right"><mtr/></mtable>"#,
                vec![],
            ),
            (
                r#"<mtable columnalign="right"><mtr columnalign="left right"><mtd/><mi>b</mi><mtd columnalign="  ">c</mtd></mtr></mtable>"#,
                vec![ColumnAlign::Left, ColumnAlign::Right, ColumnAlign::Right],
            ),
        ] {
            let parsed = crate::from_mathml(&format!("<math>{xml}</math>")).unwrap();
            let MathNode::Array { columns, .. } = &parsed.expr().nodes[0] else {
                panic!("missing authored array for {xml}");
            };
            assert_eq!(columns, &expected, "{xml}");
        }
    }

    #[test]
    fn heap_arraystretch_uses_the_same_mathml_marker_without_environment_provenance() {
        let heap = MathExpr::inline(vec![MathNode::Array {
            columns: vec![ColumnAlign::Center],
            rows: vec![vec![vec![MathNode::Identifier("a".into())]]],
            arraystretch: Some(0.5),
            add_jot: false,
        }]);
        let mathml = crate::writer::mathml::MathmlWriter::write(&heap, &Config::default()).unwrap();
        assert!(mathml.contains("data-mathema-arraystretch=\"50%\""));
        assert!(!mathml.contains("data-mathema-array-environment"));
        assert_eq!(
            mathml,
            crate::from_mathml(&mathml).unwrap().to_mathml().unwrap()
        );
    }

    #[test]
    fn writer_fence_roles_roundtrip_bars_mismatches_and_null_endpoints() {
        use crate::writer::Writer;

        for source in [
            r"\left\backslash x \right/",
            r"\left. x \right.",
            r"\left|x\right|",
            r"\left[x\right)",
            r"\left(x\right]",
            r"\left[ a(b) \right)",
            r"\left. f\right|",
            r"\left|f\right.",
            r"\left(x|y\right)",
            r"\left(x\middle. y\right)",
        ] {
            let first = crate::from_latex(source).unwrap();
            let mathml = first.to_mathml().unwrap();
            let heap =
                crate::writer::mathml::MathmlWriter::write(&first.expr(), &Config::default())
                    .unwrap();
            assert_eq!(heap, mathml, "heap/compact mismatch for {source}");
            let requires_endpoint_roles = source.contains(r"\left|")
                || source.contains(r"\right.")
                || source == r"\left[x\right)"
                || source == r"\left(x\right]";
            if requires_endpoint_roles {
                assert!(
                    mathml.contains("form=\"prefix\"") && mathml.contains("form=\"postfix\""),
                    "endpoint roles missing for {source}: {mathml}"
                );
            }
            let reparsed = crate::from_mathml(&mathml).unwrap();
            assert_eq!(reparsed.to_latex().unwrap(), first.to_latex().unwrap());
            assert_eq!(reparsed.to_mathml().unwrap(), mathml);
            assert!(matches!(
                reparsed.expr().nodes.as_slice(),
                [MathNode::Fenced { .. }]
            ));
        }
    }

    #[test]
    fn single_glyph_mo_takes_symbol_table_class() {
        for (glyph, kind, latex) in [
            ("≨", SymbolKind::Relation, r"a\lneqq b"),
            ("⪯", SymbolKind::Relation, r"a\preceq b"),
            ("⋒", SymbolKind::BinaryOp, r"a\Cap b"),
            ("↑", SymbolKind::Relation, r"a\uparrow b"),
            ("⟦", SymbolKind::Open, r"a\llbracket b"),
            // Named only by a command that is not canonical for the glyph.
            ("⊛", SymbolKind::BinaryOp, r"a\circledast b"),
        ] {
            let xml = format!("<math><mi>a</mi><mo>{glyph}</mo><mi>b</mi></math>");
            assert_eq!(
                parse(&xml)[1],
                MathNode::Symbol(kind, glyph.into()),
                "{xml}"
            );
            assert_eq!(crate::from_mathml(&xml).unwrap().to_latex().unwrap(), latex);
        }
        // A sign that is an identifier is ordinary, also through LaTeX.
        assert_eq!(
            crate::from_mathml("<math><mi>a</mi><mi>≲</mi><mi>b</mi></math>")
                .unwrap()
                .to_latex()
                .unwrap(),
            r"a\mathord{\lesssim}b"
        );
        // Alphabetic table entries and unmapped glyphs stay ordinary.
        for glyph in ["α", "⌘⌘", "@"] {
            let xml = format!("<math><mo>{glyph}</mo></math>");
            assert!(
                matches!(parse_one(&xml), MathNode::Symbol(SymbolKind::Ordinary, _)),
                "{xml}"
            );
        }
    }

    #[test]
    fn explicit_mo_class_signals_override_symbol_table_class() {
        for attrs in [
            r#" data-mjx-texclass="ORD""#,
            r#" lspace="0em" rspace="0em""#,
            r#" lspace="0" rspace="0.0pt""#,
        ] {
            let xml = format!("<math><mi>a</mi><mo{attrs}>≨</mo><mi>b</mi></math>");
            assert_eq!(
                parse(&xml)[1],
                MathNode::Symbol(SymbolKind::Ordinary, "≨".into()),
                "{xml}"
            );
        }
        let ordinary_le = r#"<math><mi>a</mi><mo data-mjx-texclass="ORD">≤</mo><mi>b</mi></math>"#;
        assert_eq!(
            parse(ordinary_le)[1],
            MathNode::Symbol(SymbolKind::Ordinary, "≤".into())
        );
        let binary = r#"<math><mi>a</mi><mo data-mjx-texclass="BIN">≨</mo><mi>b</mi></math>"#;
        assert_eq!(
            parse(binary)[1],
            MathNode::Symbol(SymbolKind::BinaryOp, "≨".into())
        );
        // One-sided or nonzero spacing does not make the operator ordinary.
        let spaced = r#"<math><mi>a</mi><mo lspace="0em" rspace="0.2em">≨</mo><mi>b</mi></math>"#;
        assert_eq!(
            parse(spaced)[1],
            MathNode::Symbol(SymbolKind::Relation, "≨".into())
        );
        // Listed glyphs keep their reading under explicit zero spacing.
        let listed = r#"<math><mi>a</mi><mo lspace="0" rspace="0">=</mo><mi>b</mi></math>"#;
        assert_eq!(
            parse(listed)[1],
            MathNode::Symbol(SymbolKind::Relation, "=".into())
        );
    }

    #[test]
    fn mathjax_class_rows_set_the_operator_class() {
        // MathJax 4 output for `\xrightarrow{f}`, `\xleftarrow[g]{f}`,
        // `\xlongequal{f}`: the outer REL row carries the class, the inner
        // ORD only stops the arrow stretching as an operator. The empty NONE
        // row writes nothing, so amsmath's `\overset` (a relation over a
        // relation) is not braced into an ordinary atom.
        for (source, latex) in [
            (
                r#"<math><mi>a</mi><mrow data-mjx-texclass="REL"><mrow data-mjx-texclass="NONE"></mrow><mover><mo data-mjx-texclass="ORD">&#x2192;</mo><mpadded width="+0.833em" lspace="0.278em" voffset="-.2em" height="-.2em"><mi>f</mi><mspace depth=".2em"></mspace></mpadded></mover></mrow><mi>b</mi></math>"#,
                r"a\overset{f}{\rightarrow}b",
            ),
            (
                r#"<math><mi>a</mi><mrow data-mjx-texclass="REL"><mrow data-mjx-texclass="NONE"></mrow><munderover><mo data-mjx-texclass="ORD">&#x2190;</mo><mpadded width="+0.833em" lspace="0.278em" voffset=".15em" depth="-.15em"><mi>g</mi></mpadded><mpadded width="+0.833em" lspace="0.278em" voffset="-.2em" height="-.2em"><mi>f</mi><mspace depth=".2em"></mspace></mpadded></munderover></mrow><mi>b</mi></math>"#,
                r"a\underset{g}{\overset{f}{\leftarrow}}b",
            ),
            (
                r#"<math><mi>a</mi><mrow data-mjx-texclass="REL"><mrow data-mjx-texclass="NONE"></mrow><mover><mo data-mjx-texclass="ORD">=</mo><mpadded width="+0.833em" lspace="0.278em" voffset="-.2em" height="-.2em"><mi>f</mi><mspace depth=".2em"></mspace></mpadded></mover></mrow><mi>b</mi></math>"#,
                r"a\overset{f}{=}b",
            ),
        ] {
            let latex_out = crate::from_mathml(source).unwrap().to_latex().unwrap();
            assert_eq!(latex_out, latex, "{source}");
        }
        // MathJax `\mathord{\lneqq}` and `\mathord{\uparrow}`.
        for (glyph, latex) in [
            ("&#x2268;", r"a\mathord{\lneqq}b"),
            ("&#x2191;", r"a\mathord{\uparrow}b"),
        ] {
            let source = format!(
                r#"<math><mi>a</mi><mrow data-mjx-texclass="ORD"><mo>{glyph}</mo></mrow><mi>b</mi></math>"#
            );
            assert_eq!(
                crate::from_mathml(&source).unwrap().to_latex().unwrap(),
                latex
            );
        }
        // A row whose operator already has the class is left as before.
        let same =
            r#"<math><mi>a</mi><mrow data-mjx-texclass="REL"><mo>≨</mo></mrow><mi>b</mi></math>"#;
        assert_eq!(
            crate::from_mathml(same).unwrap().to_latex().unwrap(),
            r"a\lneqq b"
        );
    }

    #[test]
    fn mo_texclass_names_every_operator_class() {
        for (class, kind) in [
            ("REL", SymbolKind::Relation),
            ("BIN", SymbolKind::BinaryOp),
            ("PUNCT", SymbolKind::Punctuation),
            ("OPEN", SymbolKind::Open),
            ("CLOSE", SymbolKind::Close),
            ("ORD", SymbolKind::Ordinary),
        ] {
            let xml = format!(
                r#"<math><mi>a</mi><mo data-mjx-texclass="{class}">⋆</mo><mi>b</mi></math>"#
            );
            assert_eq!(parse(&xml)[1], MathNode::Symbol(kind, "⋆".into()), "{xml}");
        }
        // Listed fences keep their own reading.
        let bar = r#"<math><mo data-mjx-texclass="OPEN">(</mo><mi>a</mi></math>"#;
        assert_eq!(
            parse(bar)[0],
            MathNode::Symbol(SymbolKind::Open, "(".into())
        );
    }

    #[test]
    fn class_atoms_around_operator_glyphs_round_trip_through_mathml() {
        for (source, marker) in [
            (r"a\mathrel{\star}b", Some("REL")),
            (r"a\mathbin{\lneqq}b", Some("BIN")),
            (r"a\mathrel{\dag}b", Some("REL")),
            (r"a\mathbin{\dag}b", None),
        ] {
            let parsed = crate::from_latex(source).unwrap();
            let mathml = parsed.to_mathml().unwrap();
            match marker {
                Some(class) => assert!(
                    mathml.contains(&format!(r#"data-mjx-texclass="{class}""#)),
                    "{source}: {mathml}"
                ),
                None => assert!(!mathml.contains("data-mjx-texclass"), "{source}: {mathml}"),
            }
            let reparsed = crate::from_mathml(&mathml).unwrap();
            assert_eq!(reparsed.to_mathml().unwrap(), mathml, "{source}");
        }
    }

    #[test]
    fn ordinary_operator_glyphs_round_trip_through_mathml() {
        for source in [
            r"a\mathord{\lneqq}b",
            r"a\mathord{\llbracket}b",
            r"a\dag b",
            r"a\triangledown b",
        ] {
            let parsed = crate::from_latex(source).unwrap();
            let mathml = parsed.to_mathml().unwrap();
            assert!(
                mathml.contains(r#"data-mjx-texclass="ORD" lspace="0em" rspace="0em""#),
                "{source}: {mathml}"
            );
            let reparsed = crate::from_mathml(&mathml).unwrap();
            assert_eq!(reparsed.to_latex().unwrap(), parsed.to_latex().unwrap());
            assert_eq!(reparsed.to_mathml().unwrap(), mathml);
        }
        for source in [r"a\lneqq b", r"a\mathbin{\dag}b"] {
            let mathml = crate::from_latex(source).unwrap().to_mathml().unwrap();
            assert!(!mathml.contains("data-mjx-texclass"), "{source}: {mathml}");
        }
    }

    #[test]
    fn non_fence_attributes_preserve_divides_and_parallel_relations() {
        for glyph in ["∣", "∥"] {
            for attrs in [
                "",
                r#" fence="false""#,
                r#" fence="false" stretchy="false""#,
            ] {
                let xml = format!("<math><mo{attrs}>{glyph}</mo></math>");
                assert!(
                    matches!(parse_one(&xml), MathNode::Symbol(SymbolKind::Relation, _)),
                    "{xml}"
                );
            }
        }
        assert!(matches!(
            parse_one(r#"<math><mo fence="false" stretchy="false">|</mo></math>"#),
            MathNode::Symbol(SymbolKind::Ordinary, _)
        ));
    }

    #[test]
    fn explicit_bra_with_literal_bar_reimports_as_one_fence() {
        for source in [
            r"\bra{\phi|\psi}",
            r"\bra{\phi\|\psi}",
            r"\bra{a||b}",
            r"\left\langle\phi|x\right|",
        ] {
            let first = crate::from_latex(source).unwrap();
            let mathml = first.to_mathml().unwrap();
            let reparsed = crate::from_mathml(&mathml).unwrap();
            assert_eq!(reparsed.to_mathml().unwrap(), mathml, "{source}: {mathml}");
            assert!(matches!(
                reparsed.expr().nodes.as_slice(),
                [MathNode::Fenced { .. }]
            ));
        }

        let authored_fixed = r#"<math><mrow><mo fence="true" form="prefix">⟨</mo><mi>a</mi><mo stretchy="false">|</mo><mo stretchy="false">|</mo><mi>b</mi><mo fence="true" form="postfix" stretchy="true">|</mo></mrow></math>"#;
        assert!(matches!(parse_one(authored_fixed), MathNode::Fenced { .. }));
        for value in ["true", "unknown"] {
            let ordinary =
                authored_fixed.replace(r#"stretchy="false""#, &format!(r#"stretchy="{value}""#));
            assert!(
                matches!(parse_one(&ordinary), MathNode::Row(_)),
                "{ordinary}"
            );
        }

        let constrained_endpoint = r#"<math><mrow><mo fence="true" form="prefix" stretchy="false">⟨</mo><mi>a</mi><mo stretchy="false">|</mo><mo fence="true" form="postfix" stretchy="false">|</mo></mrow></math>"#;
        assert!(matches!(parse_one(constrained_endpoint), MathNode::Row(_)));
    }

    #[test]
    fn display_block() {
        let config = Config::default();
        let result =
            MathmlReader::parse("<math display=\"block\"><mn>1</mn></math>", &config).unwrap();
        assert_eq!(result.expr.display, DisplayStyle::Block);
    }

    #[test]
    fn empty_input() {
        let config = Config::default();
        let result = MathmlReader::parse("", &config).unwrap();
        assert!(result.expr.nodes.is_empty());
    }

    #[test]
    fn node_limit_covers_mathml_nodes_and_generated_table_padding() {
        let input = r#"<math><mtable><mtr><mtd><mi>a</mi></mtd></mtr><mtr><mtd><mi>b</mi></mtd><mtd><mi>c</mi></mtd><mtd><mi>d</mi></mtd></mtr></mtable></math>"#;
        let unlimited = Config::default().with_max_nodes(None);
        let count = MathmlReader::parse_compact(input, &unlimited)
            .unwrap()
            .expr
            .arena
            .node_count();
        assert!(count > 0);

        for strictness in [Strictness::Strict, Strictness::Lenient] {
            let exact = Config::default()
                .with_strictness(strictness)
                .with_max_nodes(Some(count));
            let parsed = MathmlReader::parse_compact(input, &exact).unwrap();
            assert_eq!(parsed.expr.arena.node_count(), count);

            let below = exact.with_max_nodes(Some(count - 1));
            assert!(matches!(
                MathmlReader::parse_compact(input, &below),
                Err(Error::LimitExceeded {
                    kind: LimitKind::Nodes,
                    limit
                }) if limit == count - 1
            ));
        }

        assert!(matches!(
            MathmlReader::parse_compact(
                "<math><mi>x</mi></math>",
                &Config::default().with_max_nodes(Some(0))
            ),
            Err(Error::LimitExceeded {
                kind: LimitKind::Nodes,
                limit: 0
            })
        ));
    }

    #[test]
    fn exact_node_limit_is_removed_before_editing_and_normalization() {
        let input = "<math><mi>x</mi></math>";
        let unlimited = Config::default().with_max_nodes(None);
        let count = MathmlReader::parse_compact(input, &unlimited)
            .unwrap()
            .expr
            .arena
            .node_count();
        let exact = Config::default().with_max_nodes(Some(count));
        let mut expr = MathmlReader::parse_compact(input, &exact).unwrap().expr;
        let added = expr.arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
        expr.roots = expr.arena.push_children(&[added]).unwrap();
        normalize_compact_expr(&mut expr).unwrap();
        assert_eq!(expr.arena.node_count(), count + 1);
    }

    #[test]
    fn node_limit_is_reported_before_later_malformed_xml() {
        let input = "<math><mspace/><mspace/><";
        assert!(matches!(
            MathmlReader::parse_compact(input, &Config::default().with_max_nodes(Some(1))),
            Err(Error::LimitExceeded {
                kind: LimitKind::Nodes,
                limit: 1
            })
        ));
    }

    #[test]
    fn table() {
        let input = "<math><mtable><mtr><mtd><mn>1</mn></mtd><mtd><mn>2</mn></mtd></mtr><mtr><mtd><mn>3</mn></mtd><mtd><mn>4</mn></mtd></mtr></mtable></math>";
        let node = parse_one(input);
        if let MathNode::Array { rows, .. } = &node {
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0].len(), 2);
        } else {
            panic!("expected Array");
        }
    }

    #[test]
    fn phantom() {
        let node = parse_one("<math><mphantom><mi>x</mi></mphantom></math>");
        assert!(matches!(node, MathNode::Phantom(_, _)));
    }

    #[test]
    fn mover_accent() {
        let node =
            parse_one("<math><mover accent=\"true\"><mi>x</mi><mo>\u{0302}</mo></mover></math>");
        assert!(matches!(node, MathNode::Accent { .. }));
    }

    #[test]
    fn namespaced_presentation_mathml_uses_local_names() {
        let node = parse_one(
            r#"<m:math xmlns:m="http://www.w3.org/1998/Math/MathML"><m:mrow><m:mi>x</m:mi><m:mo>+</m:mo><m:mn>1</m:mn></m:mrow></m:math>"#,
        );
        assert_eq!(
            node,
            MathNode::Row(vec![
                MathNode::Identifier("x".into()),
                MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
                MathNode::Number("1".into()),
            ])
        );
    }

    #[test]
    fn namespace_lookahead_uses_unread_xml_and_skips_plain_tokens() {
        for root_attrs in ["", " xmlns='http://www.w3.org/1998/Math/MathML'"] {
            let xml = format!("\u{feff}<math{root_attrs} alttext='数'><mi>数</mi></math>");
            let mut parser = MathmlCompactParser::new(&xml, DisplayStyle::Block).unwrap();
            parser.parse_root().unwrap();
            assert!(!parser.scoped_events);
            assert!(parser.namespaces.is_none());
        }
        let xml = "\u{feff}<math alttext='数'><apply><p:plus xmlns:p='urn:local'/><ci>数</ci><cn>1</cn></apply></math>";
        let mut parser = MathmlCompactParser::new(xml, DisplayStyle::Block).unwrap();
        parser.parse_root().unwrap();
        assert!(parser.scoped_events);
        assert!(
            parser
                .diagnostics
                .iter()
                .any(|d| d.message.contains("urn:local"))
        );
    }

    #[test]
    fn munder_accentunder_parses_as_below_accent() {
        let node =
            parse_one(r#"<math><munder accentunder="true"><mi>x</mi><mo>_</mo></munder></math>"#);
        assert_eq!(
            node,
            MathNode::Accent {
                base: Box::new(MathNode::Identifier("x".into())),
                accent: '_',
                position: AccentPosition::Below,
                wide: false,
            }
        );
    }

    #[test]
    fn munder_accentunder_preserves_multi_character_symbol_as_underscript() {
        let node =
            parse_one(r#"<math><munder accentunder="true"><mi>x</mi><mo>__</mo></munder></math>"#);
        assert_eq!(
            node,
            MathNode::Underscript {
                base: Box::new(MathNode::Identifier("x".into())),
                under: Box::new(MathNode::Symbol(SymbolKind::Ordinary, "__".into())),
                movable_limits: false,
            }
        );
    }

    #[test]
    fn mmultiscripts_post_only_preserves_post_scripts() {
        let node =
            parse_one("<math><mmultiscripts><mi>x</mi><mi>i</mi><mn>2</mn></mmultiscripts></math>");
        assert_eq!(
            node,
            MathNode::SubSup {
                base: Box::new(MathNode::Identifier("x".into())),
                sub: Box::new(MathNode::Identifier("i".into())),
                sup: Box::new(MathNode::Number("2".into())),
            }
        );
    }

    #[test]
    fn mmultiscripts_mixed_preserves_post_and_pre_scripts() {
        let node = parse_one(
            "<math><mmultiscripts><mi>x</mi><mi>i</mi><mn>2</mn><mprescripts/><mi>j</mi><mn>3</mn></mmultiscripts></math>",
        );
        assert_eq!(
            node,
            MathNode::PreScripts {
                base: Box::new(MathNode::SubSup {
                    base: Box::new(MathNode::Identifier("x".into())),
                    sub: Box::new(MathNode::Identifier("i".into())),
                    sup: Box::new(MathNode::Number("2".into())),
                }),
                pre_sub: Some(Box::new(MathNode::Identifier("j".into()))),
                pre_sup: Some(Box::new(MathNode::Number("3".into()))),
            }
        );
    }

    #[test]
    fn mmultiscripts_zero_width_mspace_does_not_act_as_mprescripts_marker() {
        let node = parse_one(
            r#"<math><mmultiscripts><mi>x</mi><mspace width="0em"/><mn>2</mn><mprescripts/><mi>j</mi><mn>3</mn></mmultiscripts></math>"#,
        );
        assert_eq!(
            node,
            MathNode::PreScripts {
                base: Box::new(MathNode::SubSup {
                    base: Box::new(MathNode::Identifier("x".into())),
                    sub: Box::new(MathNode::Space(Rational::zero())),
                    sup: Box::new(MathNode::Number("2".into())),
                }),
                pre_sub: Some(Box::new(MathNode::Identifier("j".into()))),
                pre_sup: Some(Box::new(MathNode::Number("3".into()))),
            }
        );
    }

    #[test]
    fn mmultiscripts_expanded_mprescripts_preserves_pre_scripts() {
        let node = parse_one(
            "<math><mmultiscripts><mi>x</mi><mi>i</mi><mn>2</mn><mprescripts></mprescripts><mi>j</mi><mn>3</mn></mmultiscripts></math>",
        );
        assert_eq!(
            node,
            MathNode::PreScripts {
                base: Box::new(MathNode::SubSup {
                    base: Box::new(MathNode::Identifier("x".into())),
                    sub: Box::new(MathNode::Identifier("i".into())),
                    sup: Box::new(MathNode::Number("2".into())),
                }),
                pre_sub: Some(Box::new(MathNode::Identifier("j".into()))),
                pre_sup: Some(Box::new(MathNode::Number("3".into()))),
            }
        );
    }

    #[test]
    fn menclose_diagonal_pair_parses_as_cross_cancel() {
        let node = parse_one(
            r#"<math><menclose notation="updiagonalstrike downdiagonalstrike"><mi>x</mi></menclose></math>"#,
        );
        assert_eq!(
            node,
            MathNode::Cancel {
                stroke: StrokeKind::Cross,
                content: Box::new(MathNode::Identifier("x".into())),
            }
        );
    }

    #[test]
    fn menclose_verticalstrike_parses_as_vertical_cancel() {
        let node =
            parse_one(r#"<math><menclose notation="verticalstrike"><mi>x</mi></menclose></math>"#);
        assert_eq!(
            node,
            MathNode::Cancel {
                stroke: StrokeKind::Vertical,
                content: Box::new(MathNode::Identifier("x".into())),
            }
        );
    }

    #[test]
    fn presentation_approximations_report_their_loss() {
        let config = Config::default();
        for (input, message) in [
            (
                r#"<math><menclose notation="circle"><mi>x</mi></menclose></math>"#,
                "circle",
            ),
            (
                r#"<math><mfrac linethickness="2furlongs"><mi>a</mi><mi>b</mi></mfrac></math>"#,
                "linethickness",
            ),
            (
                r#"<math><mfrac numalign="left" denomalign="right"><mi>a</mi><mi>b</mi></mfrac></math>"#,
                "numalign",
            ),
            (
                r#"<math><mpadded width="2em" lspace="1em"><mi>x</mi></mpadded></math>"#,
                "mpadded",
            ),
            (
                r#"<math><mtable><mlabeledtr><mtd><mi>n</mi></mtd><mtd rowspan="2"><mi>x</mi></mtd></mlabeledtr></mtable></math>"#,
                "mlabeledtr",
            ),
            (
                r#"<math><mstack><msrow><mi>x</mi></msrow></mstack><maction actiontype="toggle"><mi>a</mi><mi>b</mi></maction></math>"#,
                "elementary layout",
            ),
            (
                r#"<math><mtable equalrows="true" columnwidth="1em"><mtr><mtd><mi>x</mi></mtd></mtr></mtable></math>"#,
                "equalrows",
            ),
        ] {
            let parsed = MathmlReader::parse(input, &config).unwrap();
            assert!(
                parsed
                    .diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.message.contains(message)),
                "{input}: {:?}",
                parsed.diagnostics
            );
        }
        assert!(matches!(
            parse_one(r#"<math><mfrac bevelled="true"><mi>a</mi><mi>b</mi></mfrac></math>"#),
            MathNode::Fraction {
                kind: FractionKind::Skewed,
                ..
            }
        ));
        let bevelled = crate::from_mathml(
            r#"<math><mfrac bevelled="true"><mi>a</mi><mi>b</mi></mfrac></math>"#,
        )
        .unwrap()
        .to_mathml()
        .unwrap();
        assert!(
            bevelled.contains(r#"<mfrac bevelled="true">"#),
            "{bevelled}"
        );
        let standard = crate::from_mathml(
            r#"<math><mfrac bevelled="true"><mi>a</mi><mi>b</mi></mfrac></math>"#,
        )
        .unwrap()
        .to_mathml_with_options(&crate::writer::mathml::MathmlOptions::standard())
        .unwrap();
        assert!(
            standard.contains(r#"<mfrac bevelled="true">"#),
            "{standard}"
        );
    }

    #[test]
    fn maction_keeps_the_selected_math_child() {
        let selected = MathmlReader::parse(
            r#"<math><maction actiontype="toggle" selection="2"><mi>a</mi><mi>b</mi></maction></math>"#,
            &Config::default(),
        )
        .unwrap();
        assert_eq!(selected.expr.nodes, vec![MathNode::Identifier("b".into())]);
        assert!(
            selected
                .diagnostics
                .iter()
                .any(|diagnostic| { diagnostic.message.contains("alternate content") })
        );

        let default = MathmlReader::parse(
            r#"<math><maction actiontype="toggle"><mi>a</mi><mi>b</mi></maction></math>"#,
            &Config::default(),
        )
        .unwrap();
        assert_eq!(default.expr.nodes, vec![MathNode::Identifier("a".into())]);
        assert!(
            default
                .diagnostics
                .iter()
                .any(|diagnostic| { diagnostic.message.contains("alternate content") })
        );
    }

    #[test]
    fn no_op_presentation_attributes_do_not_warn() {
        let input = r#"<math><mfrac numalign="center" denomalign="center"><mi>a</mi><mi>b</mi></mfrac><mpadded width="+0em" height="+0em" depth="+0em" lspace="+0em" voffset="+0em"><mi>x</mi></mpadded><mtable equalrows="false" equalcolumns="false" columnwidth="auto"><mtr><mtd rowspan="1"><mi>y</mi></mtd></mtr></mtable></math>"#;
        let parsed = MathmlReader::parse(input, &Config::default()).unwrap();
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    }

    #[test]
    fn mlabeledtr_label_is_not_counted_as_a_data_cell() {
        let parsed = parse_one(
            r#"<math><mtable><mlabeledtr><mtd><mtext>(1)</mtext></mtd><mtd><mi>x</mi></mtd></mlabeledtr></mtable></math>"#,
        );
        assert!(matches!(
            parsed,
            MathNode::Array { rows, .. }
                if rows.len() == 1
                    && rows[0].len() == 1
                    && matches!(rows[0][0].as_slice(), [MathNode::Identifier(name)] if name == "x")
        ));
    }

    #[test]
    fn menclose_box_colors_survive_mathml_round_trip() {
        let input = r#"<math><menclose notation="box" style="border-color: #0000ff; background-color: #ff0000"><mi>x</mi></menclose></math>"#;
        let node = parse_one(input);
        assert_eq!(
            node,
            MathNode::Boxed {
                content: Box::new(MathNode::Identifier("x".into())),
                bg_color: Some("#ff0000".into()),
                border_color: Some("#0000ff".into()),
                shape: crate::ast::BoxShape::Framed,
            }
        );
        let output = crate::from_mathml(input).unwrap().to_mathml().unwrap();
        assert!(output.contains("border-color: #0000ff"), "{output}");
        assert!(output.contains("background-color: #ff0000"), "{output}");
        assert_eq!(
            crate::from_mathml(&output).unwrap().to_mathml().unwrap(),
            output
        );
    }

    #[test]
    fn menclose_inline_style_wins_and_last_declaration_wins() {
        let input = r#"<math><menclose notation="box" mathbackground="green" style="background-color: blue; background-color: red; border-color: black; border-color: white"><mi>x</mi></menclose></math>"#;
        assert_eq!(
            parse_one(input),
            MathNode::Boxed {
                content: Box::new(MathNode::Identifier("x".into())),
                bg_color: Some("red".into()),
                border_color: Some("white".into()),
                shape: crate::ast::BoxShape::Framed,
            }
        );
    }

    #[test]
    fn strict_mathml_requires_a_closed_root_and_single_document() {
        let strict = Config::default().with_strictness(Strictness::Strict);
        for input in [
            "<math><mi>x</mi>",
            "<math><mi>x</mi></math><math><mi>y</mi></math>",
        ] {
            let error = MathmlReader::parse(input, &strict).unwrap_err();
            assert!(
                matches!(error, Error::MathmlParse { .. }),
                "unexpected error for {input}: {error:?}"
            );
        }
    }

    #[test]
    fn lenient_mathml_reports_document_recovery_and_fragments_remain_supported() {
        let lenient = Config::default().with_strictness(Strictness::Lenient);
        let recovered = MathmlReader::parse("<math><mi>x</mi>", &lenient).unwrap();
        assert_eq!(recovered.expr.nodes, vec![MathNode::Identifier("x".into())]);
        assert!(
            recovered
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("not closed"))
        );

        let recovered =
            MathmlReader::parse("<math><mi>x</mi></math><math><mi>y</mi></math>", &lenient)
                .unwrap();
        assert_eq!(recovered.expr.nodes, vec![MathNode::Identifier("x".into())]);
        assert!(
            recovered
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains("second root"))
        );

        let fragment = MathmlReader::parse("<mi>x</mi><mi>y</mi>", &Config::default()).unwrap();
        assert_eq!(
            fragment.expr.nodes,
            vec![
                MathNode::Identifier("x".into()),
                MathNode::Identifier("y".into())
            ]
        );
    }

    #[test]
    fn strict_mathml_allows_xml_epilog_comments_pi_and_whitespace_only() {
        let strict = Config::default().with_strictness(Strictness::Strict);
        let valid =
            "<?xml version=\"1.0\"?><math><mi>x</mi></math><!-- comment --><?pi test?> \n\t";
        assert!(MathmlReader::parse(valid, &strict).is_ok());

        for input in [
            "<math><mi>x</mi></math><![CDATA[tail]]>",
            "<math><mi>x</mi></math>tail",
            "<math><mi>x</mi></math><?xml version=\"1.0\"?>",
            "<math><mi>x</mi></math><!DOCTYPE math>",
            "prefix<math><mi>x</mi></math>",
        ] {
            assert!(
                MathmlReader::parse(input, &strict).is_err(),
                "accepted forbidden document boundary: {input}"
            );
        }
    }

    // ── Named-entity resolution ────────────────────────────────────────
    fn to_latex(input: &str) -> String {
        let cfg = Config::default();
        crate::from_mathml_with(input, &cfg)
            .unwrap()
            .to_latex()
            .unwrap()
    }

    #[test]
    fn named_entities_resolve_in_text() {
        let node = parse_one("<math><mi>&alpha;</mi></math>");
        assert_eq!(node, MathNode::Identifier("\u{03B1}".into()));
    }

    #[test]
    fn w3c_named_entities_match_numeric_references() {
        let named = "<math><mtext>a&Tab;b&NewLine;c</mtext><mi>&epsilon;</mi><mi>&varepsilon;</mi><mo>&nvlt;</mo></math>";
        let numeric = "<math><mtext>a&#9;b&#10;c</mtext><mi>&#x3B5;</mi><mi>&#x3F5;</mi><mo>&#60;&#x20D2;</mo></math>";
        assert_eq!(parse(named), parse(numeric));
    }

    #[test]
    fn named_entities_resolve_in_operators_and_attrs() {
        // &InvisibleTimes; and a numeric reference both resolve.
        let nodes = parse("<math><mo>&InvisibleTimes;</mo><mn>&#x32;</mn></math>");
        assert!(matches!(&nodes[0], MathNode::Symbol(_, s) if s == "\u{2062}"));
        assert!(matches!(&nodes[1], MathNode::Number(s) if s == "2"));
    }

    #[test]
    fn unknown_entity_is_preserved_not_dropped() {
        // A bogus entity must not wipe out the surrounding text.
        let node = parse_one("<math><mtext>a&notreal;b</mtext></math>");
        assert!(matches!(&node, MathNode::Text(_, t) if t.contains('a') && t.contains('b')));
    }

    // ── Content MathML ─────────────────────────────────────────────────
    #[test]
    fn content_apply_factorial() {
        assert_eq!(
            to_latex("<math><apply><factorial/><cn>3</cn></apply></math>"),
            "3!"
        );
    }

    #[test]
    fn content_apply_plus_and_times() {
        let l = to_latex("<math><apply><plus/><ci>a</ci><ci>b</ci></apply></math>");
        assert!(l.contains('a') && l.contains('+') && l.contains('b'), "{l}");
    }

    #[test]
    fn content_empty_qualifiers_do_not_consume_following_operands() {
        let empty =
            r#"<math><apply><plus/><lowlimit/><ci>a</ci><ci>b</ci></apply><mi>tail</mi></math>"#;
        let paired = r#"<math><apply><plus/><lowlimit></lowlimit><ci>a</ci><ci>b</ci></apply><mi>tail</mi></math>"#;
        assert_eq!(to_latex(empty), to_latex(paired));
        let output = to_latex(empty);
        assert!(
            output.contains('a') && output.contains('b') && output.contains("tail"),
            "{output}"
        );

        let empty_bvar = r#"<math><apply><sum/><bvar/><ci>i</ci></apply><mi>tail</mi></math>"#;
        let paired_bvar =
            r#"<math><apply><sum/><bvar></bvar><ci>i</ci></apply><mi>tail</mi></math>"#;
        assert_eq!(to_latex(empty_bvar), to_latex(paired_bvar));
        assert!(to_latex(empty_bvar).contains("tail"));

        let prefixed = r#"<c:math xmlns:c="http://www.w3.org/1998/Math/MathML"><c:apply><c:plus/><c:lowlimit/><c:ci>a</c:ci><c:ci>b</c:ci></c:apply><c:mi>tail</c:mi></c:math>"#;
        let prefixed_without_tail = r#"<c:math xmlns:c="http://www.w3.org/1998/Math/MathML"><c:apply><c:plus/><c:lowlimit/><c:ci>a</c:ci><c:ci>b</c:ci></c:apply></c:math>"#;
        assert!(to_latex(prefixed_without_tail).contains('a'));
        assert!(
            matches!(parse(prefixed).last(), Some(MathNode::Identifier(value)) if value == "tail")
        );
    }

    #[test]
    fn content_empty_containers_match_paired_empty_containers() {
        for name in [
            "apply",
            "reln",
            "fn",
            "ci",
            "cn",
            "csymbol",
            "set",
            "list",
            "interval",
            "vector",
            "matrix",
            "matrixrow",
            "piecewise",
            "lambda",
            "declare",
            "piece",
            "otherwise",
        ] {
            let empty = format!("<math><{name}/></math>");
            let paired = format!("<math><{name}></{name}></math>");
            assert_eq!(to_latex(&empty), to_latex(&paired), "{name}");
        }
    }

    #[test]
    fn content_identifiers_and_numbers_keep_entities_and_cdata() {
        let nodes = parse(
            "<math><ci>&alpha;</ci><ci><![CDATA[beta]]></ci><cn>&#x32;</cn><cn><![CDATA[42]]></cn></math>",
        );
        assert_eq!(
            nodes,
            vec![
                MathNode::Identifier("α".into()),
                MathNode::Identifier("beta".into()),
                MathNode::Number("2".into()),
                MathNode::Number("42".into()),
            ]
        );
    }

    #[test]
    fn content_matrix_piecewise_and_lambda_empty_forms_keep_following_siblings() {
        for (name, expected) in [("matrix", "x"), ("piecewise", "x"), ("lambda", "x")] {
            let source = format!("<math><{name}/><mi>x</mi></math>");
            let paired = format!("<math><{name}></{name}><mi>x</mi></math>");
            assert_eq!(to_latex(&source), to_latex(&paired), "{name}");
            assert!(to_latex(&source).contains(expected), "{name}");
        }
    }

    #[test]
    fn content_matrix_rows_are_bounded() {
        let row = "<matrixrow><ci>x</ci></matrixrow>";
        let source = format!("<math><matrix>{}</matrix></math>", row.repeat(65_536));
        assert!(matches!(
            crate::from_mathml(&source),
            Err(crate::Error::LimitExceeded {
                kind: crate::error::LimitKind::ListLength,
                ..
            })
        ));
    }

    #[test]
    fn content_matrix_columns_are_bounded_before_width_narrowing() {
        let cell = "<ci>x</ci>";
        let source = format!(
            "<math><matrix><matrixrow>{}</matrixrow></matrix></math>",
            cell.repeat(AstArena::MAX_CHILDREN + 1)
        );
        assert!(matches!(
            crate::from_mathml(&source),
            Err(crate::Error::LimitExceeded {
                kind: crate::error::LimitKind::ListLength,
                limit: AstArena::MAX_CHILDREN,
            })
        ));
    }

    #[test]
    fn content_matrix_empty_rows_are_bounded_before_rectangular_padding() {
        let source = format!(
            "<math><matrix>{}</matrix></math>",
            "<matrixrow/>".repeat(AstArena::MAX_CHILDREN + 1)
        );
        assert!(matches!(
            crate::from_mathml(&source),
            Err(crate::Error::LimitExceeded {
                kind: crate::error::LimitKind::ListLength,
                limit: AstArena::MAX_CHILDREN,
            })
        ));
    }

    #[test]
    fn content_matrix_maximum_width_and_row_count_remain_representable() {
        let width = format!(
            "<math><matrix><matrixrow>{}</matrixrow></matrix></math>",
            "<ci>x</ci>".repeat(AstArena::MAX_CHILDREN)
        );
        assert!(crate::from_mathml(&width).is_ok());

        let rows = format!(
            "<math><matrix>{}</matrix></math>",
            "<matrixrow/>".repeat(AstArena::MAX_CHILDREN)
        );
        assert!(crate::from_mathml(&rows).is_ok());
    }

    #[test]
    fn content_function_ln() {
        let l = to_latex("<math><apply><ln/><ci>a</ci></apply></math>");
        assert!(l.contains("\\ln"), "{l}");
    }

    #[test]
    fn content_power_is_superscript() {
        let node = parse_one("<math><apply><power/><ci>x</ci><cn>2</cn></apply></math>");
        assert!(matches!(node, MathNode::Superscript { .. }));
    }

    #[test]
    fn content_divide_is_fraction() {
        let node = parse_one("<math><apply><divide/><ci>a</ci><ci>b</ci></apply></math>");
        assert!(matches!(node, MathNode::Fraction { .. }));
    }

    #[test]
    fn content_root_with_degree_is_root() {
        let node =
            parse_one("<math><apply><root/><degree><cn>3</cn></degree><ci>x</ci></apply></math>");
        assert!(matches!(node, MathNode::Root { .. }));
    }

    #[test]
    fn content_sum_builds_nary() {
        let node = parse_one(
            "<math><apply><sum/><bvar><ci>i</ci></bvar><lowlimit><cn>1</cn></lowlimit>\
             <uplimit><ci>n</ci></uplimit><ci>i</ci></apply></math>",
        );
        assert!(matches!(node, MathNode::Nary { .. }));
    }

    #[test]
    fn content_constant_pi() {
        let l = to_latex("<math><pi/></math>");
        assert!(l.contains('\u{03C0}') || l.contains("\\pi"), "{l}");
    }

    #[test]
    fn content_ci_with_embedded_presentation() {
        // <ci> wrapping <msub> must preserve the subscript structure.
        let node = parse_one("<math><ci><msub><mi>x</mi><mi>a</mi></msub></ci></math>");
        assert!(matches!(node, MathNode::Subscript { .. }));
    }

    // ── Token elements ────────────────────────────────────────────────
    #[test]
    fn ms_wraps_in_quotes() {
        let node = parse_one("<math><ms>hi</ms></math>");
        assert!(matches!(&node, MathNode::Text(_, t) if t == "\"hi\""));
    }

    #[test]
    fn mglyph_uses_alt_text() {
        // <mglyph> inside <mi> contributes its alt text to the identifier.
        let node =
            parse_one(r#"<math><mi><mglyph fontfamily="f" index="2" alt="braid"/></mi></math>"#);
        assert!(matches!(&node, MathNode::Identifier(t) if t == "braid"));
    }

    #[test]
    fn mtr_infers_cells_without_mtd() {
        // <mtr> children that are not <mtd> are each an inferred table cell.
        let node = parse_one(
            "<math><mtable><mtr><mn>1</mn><mn>2</mn></mtr>\
             <mtr><mn>3</mn><mn>4</mn></mtr></mtable></math>",
        );
        match node {
            MathNode::Array { rows, .. } => {
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[0].len(), 2, "expected 2 inferred cells per row");
            },
            other => panic!("expected Array, got {other:?}"),
        }
    }
    #[test]
    fn presentation_character_data_keeps_literal_markup_and_fragment_boundaries() {
        for (cdata, escaped) in [
            ("<mi><![CDATA[x]]></mi>", "<mi>x</mi>"),
            (
                "<mtext>a<![CDATA[ &alpha; <x> ]]>&amp;b</mtext>",
                "<mtext>a &amp;alpha; &lt;x&gt; &amp;b</mtext>",
            ),
            (
                "<mtext>A<![CDATA[ \t]]><!-- split --><![CDATA[\n B]]>&#160;C</mtext>",
                "<mtext>A B&#160;C</mtext>",
            ),
            (
                "<mtext><![CDATA[A]]><mglyph alt='B'/><![CDATA[C]]></mtext>",
                "<mtext>ABC</mtext>",
            ),
            (
                "<m:mn xmlns:m='http://www.w3.org/1998/Math/MathML'><![CDATA[2]]></m:mn>",
                "<mn>2</mn>",
            ),
            (
                "<mmultiscripts><![CDATA[x]]><mn>1</mn><none/></mmultiscripts>",
                "<mmultiscripts>x<mn>1</mn><none/></mmultiscripts>",
            ),
            (
                "<mtable><mtr><![CDATA[x]]><mtd><mi>y</mi></mtd></mtr></mtable>",
                "<mtable><mtr>x<mtd><mi>y</mi></mtd></mtr></mtable>",
            ),
        ] {
            let parse =
                |expr| crate::from_mathml(&format!("<math>{expr}<mn>9</mn></math>")).unwrap();
            let (actual, expected) = (parse(cdata), parse(escaped));
            assert_eq!(actual.expr(), expected.expr(), "{cdata}");
            assert_eq!(actual.to_mathml().unwrap(), expected.to_mathml().unwrap());
        }
    }

    #[test]
    fn unterminated_cdata_reports_an_xml_error_in_strict_mode() {
        let config = crate::Config::default().with_strictness(crate::Strictness::Strict);
        assert!(crate::from_mathml_with("<math><mi><![CDATA[x</mi></math>", &config).is_err());
    }

    #[test]
    fn mathjax_sized_delimiters_keep_their_size_and_class() {
        // MathJax 4 output for `a\bigl( b \bigr) \bigm| \big( \Biggl\langle`.
        let mathjax = r#"<math><mi>a</mi><mrow data-mjx-texclass="OPEN"><mo minsize="1.2em" maxsize="1.2em">(</mo></mrow><mi>b</mi><mrow data-mjx-texclass="CLOSE"><mo minsize="1.2em" maxsize="1.2em">)</mo></mrow><mrow data-mjx-texclass="REL"><mo minsize="1.2em" maxsize="1.2em" fence="true" stretchy="true" symmetric="true">|</mo></mrow><mrow data-mjx-texclass="ORD"><mo minsize="1.2em" maxsize="1.2em">(</mo></mrow><mrow data-mjx-texclass="OPEN"><mo minsize="2.470em" maxsize="2.470em">&#x27E8;</mo></mrow></math>"#;
        let latex = crate::convert(mathjax, crate::Format::MathML, crate::Format::LaTeX).unwrap();
        assert_eq!(latex, r"a\bigl(b\bigr)\bigm| \big(\Biggl\langle");
        // The plain scale factor as an em size is read too.
        let plain = r#"<math><mo minsize="1.8em" maxsize="1.8em">[</mo></math>"#;
        assert_eq!(
            crate::convert(plain, crate::Format::MathML, crate::Format::LaTeX).unwrap(),
            r"\Big["
        );
    }

    #[test]
    fn unsized_or_unequal_operator_sizes_stay_plain_operators() {
        for source in [
            r#"<math><mo minsize="1.2em">(</mo></math>"#,
            r#"<math><mo minsize="1.2em" maxsize="2em">(</mo></math>"#,
            r#"<math><mo minsize="1.5em" maxsize="1.5em">(</mo></math>"#,
            r#"<math><mo minsize="1.2em" maxsize="1.2em">ab</mo></math>"#,
            r#"<math><mo minsize="1.2em" maxsize="1.2em">.</mo></math>"#,
            r#"<math><mo minsize="1.2em" maxsize="1.2em">=</mo></math>"#,
            r#"<math><mo minsize="1.2em" maxsize="1.2em">+</mo></math>"#,
            r#"<math><mo minsize="1.2em" maxsize="1.2em">&amp;</mo></math>"#,
            r#"<math><mo minsize="1.2em" maxsize="1.2em">~</mo></math>"#,
            r#"<math><mo minsize="1.2em" maxsize="1.2em">∑</mo><mi>x</mi></math>"#,
            r#"<math><mo minsize="2.047em" maxsize="2.047em">∫</mo><msup><mo>|</mo><mn>2</mn></msup></math>"#,
        ] {
            let latex =
                crate::convert(source, crate::Format::MathML, crate::Format::LaTeX).unwrap();
            assert!(!latex.contains(r"\big"), "{source} -> {latex}");
            let again = crate::convert(&latex, crate::Format::LaTeX, crate::Format::LaTeX).unwrap();
            assert_eq!(again, latex, "{source} is not stable");
        }
        // REL without a sized delimiter adds no class wrapper.
        let rel = r#"<math><mrow data-mjx-texclass="REL"><mi>x</mi></mrow></math>"#;
        assert_eq!(
            crate::convert(rel, crate::Format::MathML, crate::Format::LaTeX).unwrap(),
            "x"
        );
    }
}

#[cfg(test)]
mod function_intent_tests {
    use crate::ast::{MathNode, SymbolKind};

    fn nodes(mathml: &str) -> Vec<MathNode> {
        crate::from_mathml(mathml).unwrap().expr().into_nodes()
    }

    const HEAD: &str = r#"<mi arg="f" data-mathema-operator="name">foo</mi>"#;

    #[test]
    fn reads_an_application_as_its_two_children() {
        let marked = format!(
            r#"<math><mi>a</mi><mo>=</mo><mrow intent="$f:function($x)">{HEAD}<mi arg="x">x</mi></mrow></math>"#
        );
        let plain = r#"<math><mi>a</mi><mo>=</mo><mi data-mathema-operator="name">foo</mi><mi>x</mi></math>"#;
        assert_eq!(nodes(&marked), nodes(plain));
        assert!(matches!(nodes(plain)[2], MathNode::Operator(_)));
    }

    #[test]
    fn adds_no_function_application() {
        let marked = format!(
            r#"<math><mrow intent="$f:function($x)">{HEAD}<mi arg="x">x</mi></mrow></math>"#
        );
        let found = nodes(&marked)
            .iter()
            .any(|node| matches!(node, MathNode::Symbol(SymbolKind::Ordinary, text) if text == "\u{2061}"));
        assert!(!found);
    }

    #[test]
    fn an_argument_name_keeps_a_fenced_row() {
        let marked = format!(
            r#"<math><mrow intent="$f:function($x)">{HEAD}<mrow arg="x"><mo fence="true">(</mo><mi>x</mi><mo fence="true">)</mo></mrow></mrow></math>"#
        );
        assert!(
            matches!(nodes(&marked)[1], MathNode::Fenced { .. }),
            "{:?}",
            nodes(&marked)
        );
    }

    #[test]
    fn a_fixed_argument_slot_keeps_the_row() {
        let marked = format!(
            r#"<math><mfrac><mrow intent="$f:function($x)">{HEAD}<mi arg="x">x</mi></mrow><mn>2</mn></mfrac></math>"#
        );
        let MathNode::Fraction { num, .. } = &nodes(&marked)[0] else {
            panic!("{:?}", nodes(&marked));
        };
        assert!(matches!(**num, MathNode::Row(ref row) if row.len() == 2));
    }

    #[test]
    fn other_rows_stay_rows() {
        for mrow in [
            r#"<mrow intent="$f($x)">"#,
            r#"<mrow intent="$f:function($x)" class="c">"#,
            r#"<mrow intent=" $f:function($x)">"#,
        ] {
            let mathml = format!(r#"<math>{mrow}<mi>f</mi><mi>x</mi></mrow></math>"#);
            assert!(matches!(nodes(&mathml)[..], [MathNode::Row(_)]), "{mrow}");
        }
        let three =
            r#"<math><mrow intent="$f:function($x)"><mi>f</mi><mi>x</mi><mi>y</mi></mrow></math>"#;
        assert!(matches!(nodes(three)[..], [MathNode::Row(_)]));
    }

    fn spliced(mrow_and_children: &str) -> bool {
        let mathml = format!("<math><mi>a</mi>{mrow_and_children}</mrow></math>");
        nodes(&mathml).len() == 3
    }

    #[test]
    fn only_the_mark_mathema_writes_is_taken_apart() {
        let open = r#"<mrow intent="$f:function($x)">"#;
        assert!(spliced(&format!(r#"{open}{HEAD}<mi arg="x">x</mi>"#)));
        assert!(spliced(&format!(
            r#"{open}<msup arg="f"><mi data-mathema-operator="name">foo</mi><mn>2</mn></msup><mi arg="x">x</mi>"#
        )));
        // A row may decide what its operators are: this is a negation.
        let negation =
            r#"<math><mi>a</mi><mrow intent="$f:function($x)"><mo>-</mo><mi>x</mi></mrow></math>"#;
        assert!(
            matches!(nodes(negation)[..], [_, MathNode::Row(_)]),
            "{:?}",
            nodes(negation)
        );
        assert_eq!(
            crate::from_mathml(negation).unwrap().to_latex().unwrap(),
            crate::from_mathml("<math><mi>a</mi><mrow><mo>-</mo><mi>x</mi></mrow></math>")
                .unwrap()
                .to_latex()
                .unwrap()
        );
        for row in [
            // Unnamed children.
            format!(r#"{open}<mi data-mathema-operator="name">foo</mi><mi>x</mi>"#),
            format!(r#"{open}{HEAD}<mi>x</mi>"#),
            format!(r#"{open}<mi data-mathema-operator="name">foo</mi><mi arg="x">x</mi>"#),
            // Other names, or the names swapped.
            format!(r#"{open}<mi arg="g" data-mathema-operator="name">foo</mi><mi arg="x">x</mi>"#),
            format!(r#"{open}<mi arg="x" data-mathema-operator="name">foo</mi><mi arg="f">x</mi>"#),
            // No function first.
            format!(r#"{open}<mo arg="f">-</mo><mi arg="x">x</mi>"#),
            format!(r#"{open}<mi arg="f">g</mi><mi arg="x">x</mi>"#),
            // Text between the two.
            format!(r#"{open}{HEAD}y<mi arg="x">x</mi>"#),
            // Another attribute, malformed or repeated ones among them.
            r#"<mrow intent="$f:function($x)" bogus>"#.to_owned() + HEAD + r#"<mi arg="x">x</mi>"#,
            r#"<mrow intent="$f:function($x)" intent="$f:function($x)">"#.to_owned()
                + HEAD
                + r#"<mi arg="x">x</mi>"#,
            r#"<mrow arg="xf" intent="$f:function($x)">"#.to_owned()
                + HEAD
                + r#"<mi arg="x">x</mi>"#,
        ] {
            assert!(!spliced(&row), "{row}");
        }
    }
}
