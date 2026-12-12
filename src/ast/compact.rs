use smallvec::SmallVec;

use super::arena::{AstArena, RuleDashes};
use super::{
    AccentPosition, ColumnAlign, DisplayStyle, FencedItem, FractionKind, LimitStyle, MathAtomType,
    MathExpr, MathNode, MatrixKind, OperatorAttr, OperatorNameForm, PhantomKind, Rational,
    RuleThickness, StrokeKind, SymbolKind, TextStyle,
};

// ── Index types ────────────────────────────────────────────────────────

/// Index into `AstArena::nodes`. 4 bytes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeId(u32);

/// Hashes node ids for the maps and sets keyed by them. Ids are dense numbers
/// the arena hands out, never chosen by the input, so one multiplication
/// spreads them well enough, and costs less than SipHash.
pub(crate) type NodeIdBuildHasher = std::hash::BuildHasherDefault<NodeIdHasher>;

#[derive(Default)]
pub(crate) struct NodeIdHasher(u64);

impl std::hash::Hasher for NodeIdHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0.rotate_left(8) ^ u64::from(byte)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
    }

    fn write_u32(&mut self, value: u32) {
        self.0 = (self.0 ^ u64::from(value)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

impl NodeId {
    /// Sentinel value representing "no node" (replaces `Option<Box<MathNode>>`).
    pub const NONE: Self = Self(u32::MAX);

    #[inline]
    pub(crate) fn new(raw: u32) -> Self {
        debug_assert!(
            raw < u32::MAX,
            "NodeId::new called with u32::MAX (reserved for NONE)"
        );
        Self(raw)
    }

    /// Returns `true` if this is the `NONE` sentinel (no node).
    #[inline]
    pub fn is_none(self) -> bool {
        self.0 == u32::MAX
    }

    /// Returns `true` if this refers to an actual node (not the `NONE` sentinel).
    #[inline]
    pub fn is_some(self) -> bool {
        self.0 != u32::MAX
    }

    /// Returns the raw `u32` index into `AstArena::nodes`.
    #[inline]
    pub fn raw(self) -> u32 {
        self.0
    }

    #[inline]
    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

/// Contiguous range of children in `AstArena::children`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NodeSpan {
    start: u32,
    len: u16,
}

impl NodeSpan {
    /// Empty span: zero children starting at index 0.
    pub const EMPTY: Self = Self { start: 0, len: 0 };

    #[inline]
    pub(crate) fn new(start: u32, len: u16) -> Self {
        Self { start, len }
    }

    /// Returns the start offset into `AstArena::children`.
    #[inline]
    pub fn start(self) -> u32 {
        self.start
    }

    /// Returns the number of children in this span.
    #[inline]
    pub fn len(self) -> u16 {
        self.len
    }

    /// Returns `true` if the span contains no children.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.len == 0
    }
}

/// Index into `AstArena`'s string pool. 4 bytes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct StrId(u32);

impl StrId {
    /// Sentinel for an empty interned string without allocating a pool entry.
    pub const EMPTY: Self = Self(u32::MAX);

    #[inline]
    pub(crate) fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the raw `u32` index into `AstArena`'s string pool.
    #[inline]
    pub fn raw(self) -> u32 {
        self.0
    }

    #[inline]
    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

// ── CompactNode ────────────────────────────────────────────────────────

/// Arena-backed AST node. Its variants encode the shared mathematical nodes
/// plus compact-only helpers such as table alignment and fenced separators.
/// All indexed data lives in the owning `AstArena`.
///
/// This type is `Copy` — no heap allocations, no destructors. Nodes reference
/// each other via `NodeId` and store strings via `StrId`, both indexing into
/// the parent `AstArena`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum CompactNode {
    // ── Leaf nodes ─────────────────────────────────────────────────
    /// A numeric literal; the string is interned in the arena's string pool.
    Number(StrId),
    /// An identifier (variable/function name); the string is interned.
    Identifier(StrId),
    /// An operator such as `+`, `=`, or `\sin`.
    #[non_exhaustive]
    Operator {
        /// Interned operator name/glyph.
        name: StrId,
        /// Whether sub/superscripts render as limits above/below the operator.
        limits: LimitStyle,
    },
    /// A named symbol of a given category, with its interned glyph string.
    Symbol(SymbolKind, StrId),
    /// Literal text rendered in the given text style; the string is interned.
    Text(TextStyle, StrId),
    /// Explicit horizontal space of the given width.
    Space(Rational),
    /// A line break (e.g. `\\` inside an environment). The heap form is
    /// [`MathNode::LineBreak`].
    Newline,

    // ── Grouping ───────────────────────────────────────────────────
    /// A horizontal sequence of child nodes (a group/row).
    Row(NodeSpan),
    /// Delimited content wrapped by opening and closing fences.
    #[non_exhaustive]
    Fenced {
        /// Interned opening delimiter glyph (empty string for none).
        open: StrId,
        /// Interned closing delimiter glyph (empty string for none).
        close: StrId,
        /// The fenced children, possibly including `Middle` separator nodes.
        content: NodeSpan,
    },

    // ── Scripts ────────────────────────────────────────────────────
    /// Subscript: `base_sub`.
    #[non_exhaustive]
    Subscript {
        /// The base expression.
        base: NodeId,
        /// The subscript expression.
        sub: NodeId,
    },
    /// Superscript: `base^sup`.
    #[non_exhaustive]
    Superscript {
        /// The base expression.
        base: NodeId,
        /// The superscript expression.
        sup: NodeId,
    },
    /// Combined sub- and superscript: `base_sub^sup`.
    #[non_exhaustive]
    SubSup {
        /// The base expression.
        base: NodeId,
        /// The subscript expression.
        sub: NodeId,
        /// The superscript expression.
        sup: NodeId,
    },
    /// Prescripts attached before the base (`\sideset`/`{}_sub^sup base`).
    #[non_exhaustive]
    PreScripts {
        /// The base expression.
        base: NodeId,
        /// The pre-subscript, or `NodeId::NONE` if absent.
        pre_sub: NodeId,
        /// The pre-superscript, or `NodeId::NONE` if absent.
        pre_sup: NodeId,
    },

    // ── Over/Under ─────────────────────────────────────────────────
    /// An expression with content placed above it.
    #[non_exhaustive]
    Overscript {
        /// The base expression.
        base: NodeId,
        /// The over-script expression.
        over: NodeId,
        /// Whether the script moves to a superscript position in inline style.
        movable_limits: bool,
    },
    /// An expression with content placed below it.
    #[non_exhaustive]
    Underscript {
        /// The base expression.
        base: NodeId,
        /// The under-script expression.
        under: NodeId,
        /// Whether the script moves to a subscript position in inline style.
        movable_limits: bool,
    },
    /// An expression with content both above and below it.
    #[non_exhaustive]
    UnderOver {
        /// The base expression.
        base: NodeId,
        /// The under-script expression.
        under: NodeId,
        /// The over-script expression.
        over: NodeId,
        /// Whether scripts move to sub/superscript positions in inline style.
        movable_limits: bool,
    },

    // ── Fractions/roots ────────────────────────────────────────────
    /// A fraction with numerator and denominator.
    #[non_exhaustive]
    Fraction {
        /// The fraction's visual kind (normal, binomial, line thickness, etc.).
        kind: FractionKind,
        /// The numerator expression.
        num: NodeId,
        /// The denominator expression.
        den: NodeId,
        /// Explicit rule thickness; `None` draws the default rule.
        thickness: Option<RuleThickness>,
    },
    /// A square root of its single child expression.
    Sqrt(NodeId),
    /// An nth root with an explicit index.
    #[non_exhaustive]
    Root {
        /// The root index (the small superscript degree).
        index: NodeId,
        /// The expression under the radical.
        radicand: NodeId,
    },

    // ── N-ary ──────────────────────────────────────────────────────
    /// A large n-ary operator (sum, integral, product, …) with optional bounds.
    #[non_exhaustive]
    Nary {
        /// The operator character (e.g. `∑`, `∫`, `∏`).
        op: char,
        /// The lower bound/subscript, or `NodeId::NONE` if absent.
        sub: NodeId,
        /// The upper bound/superscript, or `NodeId::NONE` if absent.
        sup: NodeId,
        /// The operand the operator applies to.
        body: NodeId,
        /// Whether bounds render as limits above/below the operator.
        limits: LimitStyle,
    },

    // ── Accent ─────────────────────────────────────────────────────
    /// An accent (hat, bar, tilde, arrow, …) placed over or under the base.
    #[non_exhaustive]
    Accent {
        /// The accented base expression.
        base: NodeId,
        /// The accent character to draw.
        accent: char,
        /// Whether the accent sits above or below the base.
        position: AccentPosition,
        /// Whether the accent stretches to the base's width.
        wide: bool,
    },

    // ── Array ──────────────────────────────────────────────────────
    /// Cells stored flat: `cells[row * num_cols + col]` gives the Row node for each cell.
    /// Column alignments stored as `ColAlign` nodes in the `col_aligns` span.
    #[non_exhaustive]
    Array {
        /// Span of `ColAlign` nodes giving each column's alignment.
        col_aligns: NodeSpan,
        /// Span of cell `Row` nodes stored row-major (`row * num_cols + col`).
        cells: NodeSpan,
        /// Number of columns per row.
        num_cols: u16,
        /// Row-height scale as a percentage (`\arraystretch` × 100; 100 = default).
        arraystretch_pct: u8,
        /// Whether `\jot` extra inter-row spacing is added.
        add_jot: bool,
        /// `true` for LaTeX `array`/`cases`-style tables that add `\arraycolsep`
        /// padding on both sides of every column (including the outer edges);
        /// `false` for `matrix`-style tables with no outer padding.
        array_style: bool,
        /// Bitmask of vertical separator positions.
        /// Bit i means "draw a vertical rule before column i" (i=0 is left edge).
        /// Bit num_cols means "draw a vertical rule at the right edge".
        col_seps: u32,
        /// Bitmask of horizontal rule (`\hline`) positions.
        /// Bit i means "draw a horizontal rule before row i" (i=0 is top edge).
        /// Bit num_rows means "draw a horizontal rule at the bottom edge".
        row_seps: u32,
    },
    /// A table cell with an authored alignment override.
    #[non_exhaustive]
    AlignedCell {
        /// Authored cell alignment.
        alignment: ColumnAlign,
        /// Cell content node.
        content: NodeId,
    },
    /// A native table cell occupying multiple logical columns.
    #[non_exhaustive]
    SpannedCell {
        /// Authored alignment of the complete span.
        alignment: ColumnAlign,
        /// Number of logical columns occupied by this cell.
        span: u16,
        /// Interned ordered native preamble directives on the left edge.
        left_boundaries: StrId,
        /// Interned ordered native preamble directives on the right edge.
        right_boundaries: StrId,
        /// Cell content node.
        content: NodeId,
    },

    // ── Decorators ─────────────────────────────────────────────────
    /// Invisible (phantom) content occupying space per the given `PhantomKind`.
    Phantom(NodeId, PhantomKind),
    /// Content reflected horizontally around its vertical centerline.
    #[non_exhaustive]
    Reflect {
        /// Reflected content.
        content: NodeId,
        /// Whether the wrapper uses LaTeX's text/hbox mode.
        text_mode: bool,
    },
    /// Boxed content, optionally with background and border colors.
    #[non_exhaustive]
    Boxed {
        /// The boxed inner expression.
        content: NodeId,
        /// Interned background color (empty string for none).
        bg_color: StrId,
        /// Interned border color (empty string for none).
        border_color: StrId,
        /// Whether the box is framed, padded or a table cell's background.
        shape: super::BoxShape,
    },
    /// Actuarial angle enclosure with a top and right rule.
    #[non_exhaustive]
    Actuarial {
        /// Enclosed content.
        content: NodeId,
        /// Whether the enclosure came from a LaTeX hbox and forces text sizing.
        text_mode: bool,
    },
    /// Content struck through with a cancellation line.
    #[non_exhaustive]
    Cancel {
        /// The cancellation stroke direction/style.
        stroke: StrokeKind,
        /// The content being cancelled.
        content: NodeId,
    },
    /// Content scaled by a rational factor.
    #[non_exhaustive]
    Scaled {
        /// The scale factor applied to the content.
        factor: Rational,
        /// The scaled content.
        content: NodeId,
    },
    /// Content raised/lowered with optional overridden height and depth.
    #[non_exhaustive]
    RaiseBox {
        /// Vertical shift (positive raises, negative lowers).
        shift: Rational,
        /// Overridden height when bit 0 of `extents` is set.
        height: Rational,
        /// Overridden depth when bit 1 of `extents` is set.
        depth: Rational,
        /// Bitflags: bit 0 = height set, bit 1 = depth set.
        extents: u8,
        /// The shifted content.
        content: NodeId,
    },
    /// Children rendered in the given text/math style.
    Styled(TextStyle, NodeSpan),

    // ── MathChoice ─────────────────────────────────────────────────
    /// Style-dependent content: \mathchoice{D}{T}{S}{SS}
    #[non_exhaustive]
    MathChoice {
        /// Variant used in display style.
        display: NodeId,
        /// Variant used in text (inline) style.
        text: NodeId,
        /// Variant used in script style.
        script: NodeId,
        /// Variant used in scriptscript style.
        script_script: NodeId,
    },

    // ── Color ───────────────────────────────────────────────────────
    /// Color wrapper: applies a named color to its content.
    #[non_exhaustive]
    Color {
        /// Interned color name/value.
        color: StrId,
        /// The colored content.
        content: NodeId,
    },

    /// Explicit atom-type override: \mathop, \mathrel, \mathbin, etc.
    #[non_exhaustive]
    MathAtom {
        /// The math atom class to apply (op, rel, bin, …).
        atom_type: MathAtomType,
        /// The content reclassified by `atom_type`.
        content: NodeId,
    },

    // ── Helpers (not in original MathNode) ──────────────────────────
    /// `FencedItem::Middle` replacement. Fenced content spans mix regular nodes and middles.
    Middle(StrId),
    /// Array column alignment storage node.
    ColAlign(ColumnAlign),

    /// `\rule[lift]{width}{height}` — visible filled rectangle.
    #[non_exhaustive]
    Rule {
        /// Rectangle width.
        width: Rational,
        /// Rectangle height.
        height: Rational,
        /// Vertical lift of the rectangle above the baseline.
        lift: Rational,
    },

    /// Math style switch: 0=Display, 1=Text, 2=Script, 3=ScriptScript.
    /// Values 4 and 5 preserve MathML's `displaystyle=true` at script and
    /// scriptscript optical sizes respectively.
    StyleSwitch(u8),

    /// Font size scale: 0=tiny..9=Huge; the factors are `SIZE_SCALE_PER_MILLE`
    /// in `ast/mod.rs`. The heap form is [`MathNode::SizeSwitch`].
    SizeScale(u8),

    /// A structured operatorname/operatorname-star whose content remains an
    /// expression instead of being flattened into a string.
    #[non_exhaustive]
    StructuredOperator {
        /// Parsed operator content, including accents and explicit spaces.
        content: NodeId,
        /// Effective placement for scripts attached to this operator.
        /// Source form and effective limit placement.
        form: OperatorNameForm,
    },

    /// An undefined LaTeX control sequence kept as written; see
    /// [`MathNode::UndefinedCommand`].
    #[non_exhaustive]
    UndefinedCommand {
        /// Interned spelling, backslash included (`\foo`).
        name: StrId,
        /// The brace groups written directly after it, each a `Row` node.
        arguments: NodeSpan,
    },
}

impl CompactNode {
    /// A fraction of `kind`, with the font's default rule when `thickness`
    /// is `None`.
    #[must_use]
    pub const fn fraction(
        kind: FractionKind,
        num: NodeId,
        den: NodeId,
        thickness: Option<RuleThickness>,
    ) -> Self {
        Self::Fraction {
            kind,
            num,
            den,
            thickness,
        }
    }

    /// A box around `content`; [`StrId::EMPTY`] is no color.
    #[must_use]
    pub const fn boxed(
        content: NodeId,
        bg_color: StrId,
        border_color: StrId,
        shape: super::BoxShape,
    ) -> Self {
        Self::Boxed {
            content,
            bg_color,
            border_color,
            shape,
        }
    }
}

// Compile-time size check: CompactNode must fit in 32 bytes.
const _: () = assert!(
    size_of::<CompactNode>() <= 32,
    "CompactNode exceeds 32-byte limit"
);

// ── CompactExpr ────────────────────────────────────────────────────────

/// A complete math expression stored in a compact arena.
///
/// Applications can assemble nodes in any order. Consumers validate the
/// graph before traversal. Shared acyclic subtrees (including the padding
/// of spanning table cells) count once per occurrence. See
/// [`super::validate_compact_depth_with`] for limits and errors.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct CompactExpr {
    /// The arena owning all node, child, and string data.
    pub arena: AstArena,
    /// Span of the top-level root nodes within the arena.
    pub roots: NodeSpan,
    /// Display style (display vs. inline) of the whole expression.
    pub display: DisplayStyle,
    /// Facts about the expression as a whole, if any are known.
    pub meta: Option<Box<super::ExprMeta>>,
}

impl CompactExpr {
    /// Creates a `CompactExpr` from an existing arena, root span, and display style.
    #[must_use]
    pub fn new(arena: AstArena, roots: NodeSpan, display: DisplayStyle) -> Self {
        Self {
            arena,
            roots,
            display,
            meta: None,
        }
    }

    /// Return the original source byte range for a compact node when the
    /// reader was configured with [`Config::with_source_ranges`](crate::Config::with_source_ranges).
    /// LaTeX and UnicodeMath retain ranges for nodes made directly from
    /// caller-owned source slices. MathML ranges cover the raw XML event,
    /// including namespace prefixes and attributes. MTEF ranges cover the
    /// decoded record bytes, including an Equation Native header when present.
    /// Macro-expanded LaTeX text and synthesized normalization nodes return
    /// `None` because no stable authored slice exists.
    #[must_use]
    pub fn source_range(&self, id: NodeId) -> Option<crate::error::Span> {
        self.arena.source_range(id)
    }

    /// Record the size of ordinary text in points, if it is known.
    pub(crate) fn set_base_size(&mut self, points: Option<Rational>) {
        if points.is_some_and(|points| points.den > 0 && points.num > 0) {
            self.meta.get_or_insert_default().base_size_pt = points;
        }
    }

    /// Build a `CompactExpr` from a `MathExpr`, interning all data into an arena.
    ///
    /// # Errors
    ///
    /// [`Error::LimitExceeded`](crate::Error::LimitExceeded) with
    /// [`LimitKind::Depth`](crate::LimitKind::Depth) when the heap tree is
    /// deeper than [`crate::ast::MAX_AST_DEPTH`], or
    /// [`LimitKind::ListLength`](crate::LimitKind::ListLength) when a node has
    /// more children than the arena can store.
    pub fn from_math_expr(expr: &MathExpr) -> crate::error::Result<Self> {
        super::validate_ast_depth(expr)?;
        Self::from_math_expr_after_validation(expr)
    }

    /// Build a compact expression after the caller has validated the heap
    /// tree's depth. Concrete writers use this after applying their configured
    /// depth limit, avoiding a second fixed-ceiling walk before compaction.
    pub(crate) fn from_math_expr_after_validation(expr: &MathExpr) -> crate::error::Result<Self> {
        let mut arena = AstArena::new();
        let mut root_ids: SmallVec<[NodeId; 4]> = SmallVec::new();
        for node in &expr.nodes {
            root_ids.push(push_math_node(&mut arena, node));
        }
        let roots = arena.push_children(&root_ids)?;
        arena.check_limits()?;
        Ok(Self {
            arena,
            roots,
            display: expr.display,
            meta: (!expr.meta.is_empty()).then(|| Box::new(expr.meta.clone())),
        })
    }

    /// Remove the attributes of nodes that are no part of the expression: what
    /// a reader or normalization dropped has no sizes to write or report.
    #[inline]
    pub(crate) fn drop_unreachable_attrs(&mut self) {
        // An author's stretch out of reach is never written: only sizes are.
        if self.arena.has_sizes() {
            self.drop_attrs_out_of_reach();
        }
    }

    #[cold]
    #[inline(never)]
    fn drop_attrs_out_of_reach(&mut self) {
        use super::visit::trusted::{CompactVisitor, walk_compact_node};
        struct Reach {
            attrs: Vec<(NodeId, super::NodeAttrs)>,
            depth: usize,
            too_deep: bool,
        }
        impl CompactVisitor for Reach {
            fn visit_node(&mut self, arena: &AstArena, id: NodeId) {
                if self.depth > super::MAX_AST_DEPTH {
                    self.too_deep = true;
                    return;
                }
                if let Some(attrs) = arena.attrs(id) {
                    self.attrs.push((id, attrs.clone()));
                }
                self.depth += 1;
                walk_compact_node(self, arena, id);
                self.depth -= 1;
            }
        }
        let mut reach = Reach {
            attrs: Vec::new(),
            depth: 0,
            too_deep: false,
        };
        reach.visit_expr(self);
        // What is deeper is not written: no need to know what is in reach.
        if !reach.too_deep {
            self.arena.set_attrs(reach.attrs);
        }
    }

    /// Materialize each occurrence of a shared subtree independently.
    /// Validates the graph before allocating the heap tree. See
    /// [`super::validate_compact_depth_with`] for limits and errors.
    pub fn to_math_expr(&self) -> crate::Result<MathExpr> {
        super::validate_compact_depth(&self.arena, self.roots)?;
        Ok(self.to_math_expr_trusted())
    }

    pub(crate) fn to_math_expr_trusted(&self) -> MathExpr {
        let mut nodes = Vec::with_capacity(self.roots.len() as usize);
        for &id in self.arena.children(self.roots) {
            nodes.push(reconstruct_node(&self.arena, id));
        }
        MathExpr {
            nodes,
            display: self.display,
            meta: self.meta.as_deref().cloned().unwrap_or_default(),
        }
    }
}

// ── MathNode → CompactNode (arena builder) ─────────────────────────────

fn push_math_node(arena: &mut AstArena, node: &MathNode) -> NodeId {
    match node {
        MathNode::Number(s) => {
            let sid = arena.push_str(s);
            arena.push_node(CompactNode::Number(sid))
        },
        MathNode::Identifier(s) => {
            let sid = arena.push_str(s);
            arena.push_node(CompactNode::Identifier(sid))
        },
        MathNode::Operator(attr) => {
            let name = arena.push_str(&attr.name);
            arena.push_node(CompactNode::Operator {
                name,
                limits: attr.limit_style,
            })
        },
        MathNode::Symbol(kind, s) => {
            let sid = arena.push_str(s);
            arena.push_node(CompactNode::Symbol(*kind, sid))
        },
        MathNode::Text(style, s) => {
            let sid = arena.push_str(s);
            arena.push_node(CompactNode::Text(*style, sid))
        },
        MathNode::Space(r) => arena.push_node(CompactNode::Space(*r)),
        MathNode::ExplicitSpace { width, basis } => arena.push_space(*width, *basis),
        MathNode::Rule {
            width,
            height,
            lift,
        } => arena.push_node(CompactNode::Rule {
            width: *width,
            height: *height,
            lift: *lift,
        }),

        MathNode::Row(children) => {
            let span = push_children(arena, children);
            arena.push_node(CompactNode::Row(span))
        },
        MathNode::Fenced {
            open,
            close,
            content,
        } => {
            let open_id = arena.push_str(open);
            let close_id = arena.push_str(close);
            let mut ids: SmallVec<[NodeId; 4]> = SmallVec::new();
            for item in content {
                match item {
                    FencedItem::Element(n) => ids.push(push_math_node(arena, n)),
                    FencedItem::Middle(s) => {
                        let sid = arena.push_str(s);
                        ids.push(arena.push_node(CompactNode::Middle(sid)));
                    },
                }
            }
            let content_span = arena.push_children_deferred(&ids);
            arena.push_node(CompactNode::Fenced {
                open: open_id,
                close: close_id,
                content: content_span,
            })
        },

        MathNode::Subscript { base, sub } => {
            let base_id = push_math_node(arena, base);
            let sub_id = push_math_node(arena, sub);
            arena.push_node(CompactNode::Subscript {
                base: base_id,
                sub: sub_id,
            })
        },
        MathNode::Superscript { base, sup } => {
            let base_id = push_math_node(arena, base);
            let sup_id = push_math_node(arena, sup);
            arena.push_node(CompactNode::Superscript {
                base: base_id,
                sup: sup_id,
            })
        },
        MathNode::SubSup { base, sub, sup } => {
            let base_id = push_math_node(arena, base);
            let sub_id = push_math_node(arena, sub);
            let sup_id = push_math_node(arena, sup);
            arena.push_node(CompactNode::SubSup {
                base: base_id,
                sub: sub_id,
                sup: sup_id,
            })
        },
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            let base_id = push_math_node(arena, base);
            let pre_sub_id = push_opt(arena, pre_sub.as_deref());
            let pre_sup_id = push_opt(arena, pre_sup.as_deref());
            arena.push_node(CompactNode::PreScripts {
                base: base_id,
                pre_sub: pre_sub_id,
                pre_sup: pre_sup_id,
            })
        },

        MathNode::Overscript {
            base,
            over,
            movable_limits,
        } => {
            let base_id = push_math_node(arena, base);
            let over_id = push_math_node(arena, over);
            arena.push_node(CompactNode::Overscript {
                base: base_id,
                over: over_id,
                movable_limits: *movable_limits,
            })
        },
        MathNode::Underscript {
            base,
            under,
            movable_limits,
        } => {
            let base_id = push_math_node(arena, base);
            let under_id = push_math_node(arena, under);
            arena.push_node(CompactNode::Underscript {
                base: base_id,
                under: under_id,
                movable_limits: *movable_limits,
            })
        },
        MathNode::UnderOver {
            base,
            under,
            over,
            movable_limits,
        } => {
            let base_id = push_math_node(arena, base);
            let under_id = push_math_node(arena, under);
            let over_id = push_math_node(arena, over);
            arena.push_node(CompactNode::UnderOver {
                base: base_id,
                under: under_id,
                over: over_id,
                movable_limits: *movable_limits,
            })
        },

        MathNode::Fraction {
            kind,
            num,
            den,
            thickness,
        } => {
            let num_id = push_math_node(arena, num);
            let den_id = push_math_node(arena, den);
            arena.push_node(CompactNode::Fraction {
                kind: *kind,
                num: num_id,
                den: den_id,
                thickness: *thickness,
            })
        },
        MathNode::Sqrt(inner) => {
            let inner_id = push_math_node(arena, inner);
            arena.push_node(CompactNode::Sqrt(inner_id))
        },
        MathNode::Root { index, radicand } => {
            let index_id = push_math_node(arena, index);
            let radicand_id = push_math_node(arena, radicand);
            arena.push_node(CompactNode::Root {
                index: index_id,
                radicand: radicand_id,
            })
        },

        MathNode::Nary {
            op,
            sub,
            sup,
            body,
            limits,
        } => {
            let sub_id = push_opt(arena, sub.as_deref());
            let sup_id = push_opt(arena, sup.as_deref());
            let body_id = push_math_node(arena, body);
            arena.push_node(CompactNode::Nary {
                op: *op,
                sub: sub_id,
                sup: sup_id,
                body: body_id,
                limits: *limits,
            })
        },

        MathNode::Accent {
            base,
            accent,
            position,
            wide,
        } => {
            let base_id = push_math_node(arena, base);
            arena.push_node(CompactNode::Accent {
                base: base_id,
                accent: *accent,
                position: *position,
                wide: *wide,
            })
        },

        MathNode::Array {
            columns,
            rows,
            arraystretch,
            add_jot,
        } => push_array_node(arena, columns, rows, *arraystretch, *add_jot, None),
        MathNode::NativeArray {
            columns,
            rows,
            arraystretch,
            add_jot,
            array_style,
            col_seps,
            row_seps,
            dashed_col_seps,
            dashed_row_seps,
        } => push_array_node_with_geometry(
            arena,
            columns,
            rows,
            *arraystretch,
            *add_jot,
            *array_style,
            *col_seps,
            *row_seps,
            None,
            Some(RuleDashes {
                cols: *dashed_col_seps,
                rows: *dashed_row_seps,
            }),
        ),
        MathNode::Matrix {
            kind,
            alignment,
            rows,
        } => {
            let width = rows
                .iter()
                .map(|row| super::table_row_width(row))
                .max()
                .unwrap_or(0);
            let Some(stride) = arena.array_stride_deferred(rows.len(), width) else {
                return arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
            };
            let columns: SmallVec<[ColumnAlign; 4]> =
                smallvec::smallvec![*alignment; usize::from(stride)];
            push_array_node(arena, &columns, rows, None, false, Some(*kind))
        },
        MathNode::AlignedCell { alignment, content } => {
            let content = push_math_node(arena, content);
            arena.push_node(CompactNode::AlignedCell {
                alignment: *alignment,
                content,
            })
        },
        MathNode::SpannedCell {
            alignment,
            span,
            left_boundaries,
            right_boundaries,
            content,
        } => {
            let content = push_math_node(arena, content);
            let left_boundaries = arena.push_span_boundaries(left_boundaries);
            let right_boundaries = arena.push_span_boundaries(right_boundaries);
            arena.push_node(CompactNode::SpannedCell {
                alignment: *alignment,
                span: (*span).max(1),
                left_boundaries,
                right_boundaries,
                content,
            })
        },

        MathNode::Phantom(inner, kind) => {
            let inner_id = push_math_node(arena, inner);
            arena.push_node(CompactNode::Phantom(inner_id, *kind))
        },
        MathNode::Reflect { content, text_mode } => {
            let inner_id = push_math_node(arena, content);
            arena.push_node(CompactNode::Reflect {
                content: inner_id,
                text_mode: *text_mode,
            })
        },
        MathNode::Boxed {
            content,
            bg_color,
            border_color,
            shape,
        } => {
            let inner_id = push_math_node(arena, content);
            let bg_sid = arena.push_str(bg_color.as_deref().unwrap_or(""));
            let border_sid = arena.push_str(border_color.as_deref().unwrap_or(""));
            arena.push_node(CompactNode::Boxed {
                content: inner_id,
                bg_color: bg_sid,
                border_color: border_sid,
                shape: *shape,
            })
        },
        MathNode::Actuarial { content, text_mode } => {
            let content_id = push_math_node(arena, content);
            arena.push_node(CompactNode::Actuarial {
                content: content_id,
                text_mode: *text_mode,
            })
        },
        MathNode::Cancel { stroke, content } => {
            let content_id = push_math_node(arena, content);
            arena.push_node(CompactNode::Cancel {
                stroke: *stroke,
                content: content_id,
            })
        },
        MathNode::Scaled { factor, content } => {
            let content_id = push_math_node(arena, content);
            arena.push_node(CompactNode::Scaled {
                factor: *factor,
                content: content_id,
            })
        },
        MathNode::RaiseBox {
            shift,
            height,
            depth,
            content,
        } => {
            let content_id = push_math_node(arena, content);
            arena.push_node(CompactNode::RaiseBox {
                shift: *shift,
                height: height.unwrap_or_else(Rational::zero),
                depth: depth.unwrap_or_else(Rational::zero),
                extents: u8::from(height.is_some()) | (u8::from(depth.is_some()) << 1),
                content: content_id,
            })
        },
        MathNode::Styled(style, children) => {
            let span = push_children(arena, children);
            arena.push_node(CompactNode::Styled(*style, span))
        },
        MathNode::Color { color, content } => {
            let color = arena.push_str(color);
            let content = push_math_node(arena, content);
            arena.push_node(CompactNode::Color { color, content })
        },
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            let display_id = push_math_node(arena, display);
            let text_id = push_math_node(arena, text);
            let script_id = push_math_node(arena, script);
            let ss_id = push_math_node(arena, script_script);
            arena.push_node(CompactNode::MathChoice {
                display: display_id,
                text: text_id,
                script: script_id,
                script_script: ss_id,
            })
        },
        MathNode::StyleSwitch(style) => arena.push_node(CompactNode::StyleSwitch(*style)),
        MathNode::SizeSwitch(scale) => arena.push_node(CompactNode::SizeScale(*scale)),
        MathNode::LineBreak => arena.push_node(CompactNode::Newline),
        MathNode::Attributed { attrs, content } => {
            let id = push_math_node(arena, content);
            arena.add_attrs_trusted(id, attrs);
            id
        },
        MathNode::MathAtom { atom_type, content } => {
            let inner = push_math_node(arena, content);
            arena.push_node(CompactNode::MathAtom {
                atom_type: *atom_type,
                content: inner,
            })
        },
        MathNode::StructuredOperator { content, form } => {
            let content = push_math_node(arena, content);
            arena.push_node(CompactNode::StructuredOperator {
                content,
                form: *form,
            })
        },
        MathNode::UndefinedCommand { name, arguments } => {
            let mut groups: SmallVec<[NodeId; 2]> = SmallVec::new();
            for argument in arguments {
                let span = push_children(arena, argument);
                groups.push(arena.push_node(CompactNode::Row(span)));
            }
            let arguments = arena.push_children_deferred(&groups);
            let name = arena.push_str(name);
            arena.push_node(CompactNode::UndefinedCommand { name, arguments })
        },
    }
}

/// Push a slice of MathNodes as children, returning their NodeSpan.
fn push_children(arena: &mut AstArena, nodes: &[MathNode]) -> NodeSpan {
    let mut ids: SmallVec<[NodeId; 2]> = SmallVec::new();
    for node in nodes {
        ids.push(push_math_node(arena, node));
    }
    arena.push_children_deferred(&ids)
}

fn push_array_node(
    arena: &mut AstArena,
    columns: &[ColumnAlign],
    rows: &[Vec<Vec<MathNode>>],
    arraystretch: Option<f64>,
    add_jot: bool,
    environment: Option<MatrixKind>,
) -> NodeId {
    push_array_node_with_geometry(
        arena,
        columns,
        rows,
        arraystretch,
        add_jot,
        false,
        0,
        0,
        environment,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn push_array_node_with_geometry(
    arena: &mut AstArena,
    columns: &[ColumnAlign],
    rows: &[Vec<Vec<MathNode>>],
    arraystretch: Option<f64>,
    add_jot: bool,
    array_style: bool,
    col_seps: u32,
    row_seps: u32,
    environment: Option<MatrixKind>,
    native_array: Option<RuleDashes>,
) -> NodeId {
    let widest = rows
        .iter()
        .map(|row| super::table_row_width(row))
        .max()
        .unwrap_or(0);
    let Some(num_cols) = arena.array_stride_deferred(rows.len(), columns.len().max(widest)) else {
        return arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
    };
    let mut align_ids: SmallVec<[NodeId; 4]> = SmallVec::new();
    for col in columns {
        align_ids.push(arena.push_node(CompactNode::ColAlign(*col)));
    }
    let col_aligns = arena.push_children_deferred(&align_ids);
    let mut cell_ids: SmallVec<[NodeId; 8]> = SmallVec::new();
    let mut synthetic_padding = None;
    let mut span_padding = None;
    for row in rows {
        let mut used = 0usize;
        for cell in row {
            let width = super::table_cell_span(cell);
            let id = if let [node @ (MathNode::AlignedCell { .. } | MathNode::SpannedCell { .. })] =
                cell.as_slice()
            {
                push_math_node(arena, node)
            } else {
                let span = push_children(arena, cell);
                arena.push_node(CompactNode::Row(span))
            };
            cell_ids.push(id);
            used = used.saturating_add(width);
            for _ in 1..width {
                let padding = *span_padding
                    .get_or_insert_with(|| arena.push_node(CompactNode::Row(NodeSpan::EMPTY)));
                cell_ids.push(padding);
            }
        }
        for _ in used..(num_cols as usize) {
            let padding = if environment.is_some() {
                *synthetic_padding.get_or_insert_with(|| {
                    let id = arena.push_node(CompactNode::Row(NodeSpan::EMPTY));
                    arena.mark_matrix_padding(id);
                    id
                })
            } else {
                arena.push_node(CompactNode::Row(NodeSpan::EMPTY))
            };
            cell_ids.push(padding);
        }
    }
    let cells = arena.push_children_deferred(&cell_ids);
    let arraystretch_pct = arraystretch
        .map(|value| (value * 100.0).round() as u8)
        .unwrap_or(if environment == Some(MatrixKind::SmallMatrix) {
            50
        } else {
            100
        });
    let id = arena.push_node(CompactNode::Array {
        col_aligns,
        cells,
        num_cols,
        arraystretch_pct,
        add_jot,
        array_style,
        col_seps,
        row_seps,
    });
    let row_lengths = if rows.iter().any(|row| row.len() != usize::from(num_cols)) {
        rows.iter().map(Vec::len).collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    arena.mark_table_metadata(id, &row_lengths, arraystretch, usize::from(num_cols));
    if let Some(environment) = environment {
        arena.mark_array_environment(id, environment);
    }
    if let Some(dashes) = native_array {
        arena.mark_native_array(id, dashes);
    }
    id
}

/// Push an optional node, returning `NodeId::NONE` for `None`.
fn push_opt(arena: &mut AstArena, node: Option<&MathNode>) -> NodeId {
    match node {
        Some(n) => push_math_node(arena, n),
        None => NodeId::NONE,
    }
}

// ── CompactNode → MathNode (arena reader) ──────────────────────────────

/// A middle delimiter nested beneath the enclosing fence's immediate list
/// is an ordinary symbol of its delimiter's class.
pub(crate) fn middle_symbol_kind(delim: &str) -> SymbolKind {
    match delim
        .chars()
        .next()
        .map(crate::unicode::symbols::symbol_kind)
    {
        None | Some(SymbolKind::Open | SymbolKind::Close) => SymbolKind::Fence,
        Some(kind) => kind,
    }
}

fn reconstruct_node(arena: &AstArena, id: NodeId) -> MathNode {
    let node = reconstruct_bare_node(arena, id);
    match arena.attrs(id) {
        Some(attrs) => MathNode::Attributed {
            attrs: attrs.clone(),
            content: Box::new(node),
        },
        None => node,
    }
}

fn reconstruct_bare_node(arena: &AstArena, id: NodeId) -> MathNode {
    match *arena.node(id) {
        CompactNode::Number(sid) => MathNode::Number(arena.str_val(sid).to_owned()),
        CompactNode::Identifier(sid) => MathNode::Identifier(arena.str_val(sid).to_owned()),
        CompactNode::Operator { name, limits } => MathNode::Operator(OperatorAttr {
            name: arena.str_val(name).to_owned(),
            limit_style: limits,
        }),
        CompactNode::Symbol(kind, sid) => MathNode::Symbol(kind, arena.str_val(sid).to_owned()),
        CompactNode::Text(style, sid) => MathNode::Text(style, arena.str_val(sid).to_owned()),
        CompactNode::Space(r) => match arena.space_basis(id) {
            None => MathNode::Space(r),
            Some(basis) => MathNode::ExplicitSpace { width: r, basis },
        },

        CompactNode::Row(span) => MathNode::Row(reconstruct_children(arena, span)),
        CompactNode::Fenced {
            open,
            close,
            content,
        } => {
            let mut items = Vec::with_capacity(content.len() as usize);
            for &child_id in arena.children(content) {
                match *arena.node(child_id) {
                    CompactNode::Middle(sid) => {
                        items.push(FencedItem::Middle(arena.str_val(sid).to_owned()));
                    },
                    _ => {
                        items.push(FencedItem::Element(reconstruct_node(arena, child_id)));
                    },
                }
            }
            MathNode::Fenced {
                open: arena.str_val(open).to_owned(),
                close: arena.str_val(close).to_owned(),
                content: items,
            }
        },

        CompactNode::Subscript { base, sub } => MathNode::Subscript {
            base: Box::new(reconstruct_node(arena, base)),
            sub: Box::new(reconstruct_node(arena, sub)),
        },
        CompactNode::Superscript { base, sup } => MathNode::Superscript {
            base: Box::new(reconstruct_node(arena, base)),
            sup: Box::new(reconstruct_node(arena, sup)),
        },
        CompactNode::SubSup { base, sub, sup } => MathNode::SubSup {
            base: Box::new(reconstruct_node(arena, base)),
            sub: Box::new(reconstruct_node(arena, sub)),
            sup: Box::new(reconstruct_node(arena, sup)),
        },
        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => MathNode::PreScripts {
            base: Box::new(reconstruct_node(arena, base)),
            pre_sub: reconstruct_opt(arena, pre_sub),
            pre_sup: reconstruct_opt(arena, pre_sup),
        },

        CompactNode::Overscript {
            base,
            over,
            movable_limits,
        } => MathNode::Overscript {
            base: Box::new(reconstruct_node(arena, base)),
            over: Box::new(reconstruct_node(arena, over)),
            movable_limits,
        },
        CompactNode::Underscript {
            base,
            under,
            movable_limits,
        } => MathNode::Underscript {
            base: Box::new(reconstruct_node(arena, base)),
            under: Box::new(reconstruct_node(arena, under)),
            movable_limits,
        },
        CompactNode::UnderOver {
            base,
            under,
            over,
            movable_limits,
        } => MathNode::UnderOver {
            base: Box::new(reconstruct_node(arena, base)),
            under: Box::new(reconstruct_node(arena, under)),
            over: Box::new(reconstruct_node(arena, over)),
            movable_limits,
        },

        CompactNode::Fraction {
            kind,
            num,
            den,
            thickness,
        } => MathNode::Fraction {
            kind,
            num: Box::new(reconstruct_node(arena, num)),
            den: Box::new(reconstruct_node(arena, den)),
            thickness,
        },
        CompactNode::Sqrt(inner) => MathNode::Sqrt(Box::new(reconstruct_node(arena, inner))),
        CompactNode::Root { index, radicand } => MathNode::Root {
            index: Box::new(reconstruct_node(arena, index)),
            radicand: Box::new(reconstruct_node(arena, radicand)),
        },

        CompactNode::Nary {
            op,
            sub,
            sup,
            body,
            limits,
        } => MathNode::Nary {
            op,
            sub: reconstruct_opt(arena, sub),
            sup: reconstruct_opt(arena, sup),
            body: Box::new(reconstruct_node(arena, body)),
            limits,
        },

        CompactNode::Accent {
            base,
            accent,
            position,
            wide,
        } => MathNode::Accent {
            base: Box::new(reconstruct_node(arena, base)),
            accent,
            position,
            wide,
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
            // Reconstruct column alignments
            let columns: Vec<ColumnAlign> = arena
                .children(col_aligns)
                .iter()
                .map(|&id| match *arena.node(id) {
                    CompactNode::ColAlign(a) => a,
                    _ => ColumnAlign::Center, // fallback
                })
                .collect();

            // Reconstruct rows from flat cells
            let cell_ids = arena.children(cells);
            let nc = num_cols as usize;
            let mut rows = Vec::new();
            let metadata = arena.table_metadata(id);
            for (row_index, chunk) in cell_ids.chunks(nc.max(1)).enumerate() {
                let mut row = Vec::with_capacity(chunk.len());
                let mut column = 0;
                let authored_cells = metadata
                    .and_then(|metadata| metadata.row_lengths.get(row_index))
                    .copied()
                    .map_or(usize::MAX, usize::from);
                let mut authored_count = 0usize;
                while column < chunk.len() {
                    let cell_id = chunk[column];
                    // Each cell is a Row node wrapping the cell contents
                    if arena.is_matrix_padding(cell_id) {
                        column += 1;
                        continue;
                    }
                    if authored_count >= authored_cells {
                        break;
                    }
                    let width = match *arena.node(cell_id) {
                        CompactNode::SpannedCell { span, .. } => {
                            arena.effective_cell_span_in_row(chunk, column, span)
                        },
                        _ => 1,
                    };
                    let mut value = reconstruct_node(arena, cell_id);
                    if let MathNode::SpannedCell { span, .. } = &mut value {
                        *span = width as u16;
                    }
                    row.push(if let MathNode::Row(nodes) = &mut value {
                        std::mem::take(nodes)
                    } else {
                        vec![value]
                    });
                    authored_count += 1;
                    column += width;
                }
                // A public compact edit can leave the final row short. Keep
                // its declared slots when materializing the public rectangle.
                if metadata.is_none() {
                    row.resize_with(row.len() + nc.saturating_sub(chunk.len()), Vec::new);
                }
                rows.push(row);
            }

            let arraystretch = metadata
                .filter(|metadata| metadata.legacy_pct == arraystretch_pct)
                .and_then(|metadata| metadata.arraystretch_bits.map(f64::from_bits))
                .or_else(|| (arraystretch_pct != 100).then_some(arraystretch_pct as f64 / 100.0));

            match arena.valid_matrix_environment(
                id,
                col_aligns,
                cells,
                num_cols,
                arraystretch_pct,
                add_jot,
                array_style,
                col_seps,
                row_seps,
            ) {
                Some((kind, alignment)) => MathNode::Matrix {
                    kind,
                    alignment,
                    rows,
                },
                None if array_style
                    || col_seps != 0
                    || row_seps != 0
                    || arena.is_native_array(id) =>
                {
                    let dashes = arena.rule_dashes(id);
                    MathNode::NativeArray {
                        columns,
                        rows,
                        arraystretch,
                        add_jot,
                        array_style,
                        col_seps,
                        row_seps,
                        dashed_col_seps: dashes.cols,
                        dashed_row_seps: dashes.rows,
                    }
                },
                None => MathNode::Array {
                    columns,
                    rows,
                    arraystretch,
                    add_jot,
                },
            }
        },

        CompactNode::Phantom(inner, kind) => {
            MathNode::Phantom(Box::new(reconstruct_node(arena, inner)), kind)
        },
        CompactNode::Reflect { content, text_mode } => MathNode::Reflect {
            content: Box::new(reconstruct_node(arena, content)),
            text_mode,
        },
        CompactNode::Boxed {
            content,
            bg_color,
            border_color,
            shape,
        } => {
            let bg = {
                let s = arena.str_val(bg_color);
                if s.is_empty() {
                    None
                } else {
                    Some(s.to_owned())
                }
            };
            let border = {
                let s = arena.str_val(border_color);
                if s.is_empty() {
                    None
                } else {
                    Some(s.to_owned())
                }
            };
            MathNode::Boxed {
                content: Box::new(reconstruct_node(arena, content)),
                bg_color: bg,
                border_color: border,
                shape,
            }
        },
        CompactNode::Actuarial { content, text_mode } => MathNode::Actuarial {
            content: Box::new(reconstruct_node(arena, content)),
            text_mode,
        },
        CompactNode::Cancel { stroke, content } => MathNode::Cancel {
            stroke,
            content: Box::new(reconstruct_node(arena, content)),
        },
        CompactNode::Scaled { factor, content } => MathNode::Scaled {
            factor,
            content: Box::new(reconstruct_node(arena, content)),
        },
        CompactNode::RaiseBox {
            shift,
            height,
            depth,
            extents,
            content,
        } => MathNode::RaiseBox {
            shift,
            height: (extents & 1 != 0).then_some(height),
            depth: (extents & 2 != 0).then_some(depth),
            content: Box::new(reconstruct_node(arena, content)),
        },
        CompactNode::Styled(style, span) => {
            MathNode::Styled(style, reconstruct_children(arena, span))
        },

        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => MathNode::MathChoice {
            display: Box::new(reconstruct_node(arena, display)),
            text: Box::new(reconstruct_node(arena, text)),
            script: Box::new(reconstruct_node(arena, script)),
            script_script: Box::new(reconstruct_node(arena, script_script)),
        },

        CompactNode::Color { color, content } => MathNode::Color {
            color: arena.str_val(color).to_owned(),
            content: Box::new(reconstruct_node(arena, content)),
        },

        CompactNode::MathAtom { atom_type, content } => MathNode::MathAtom {
            atom_type,
            content: Box::new(reconstruct_node(arena, content)),
        },
        CompactNode::StructuredOperator { content, form } => MathNode::StructuredOperator {
            content: Box::new(reconstruct_node(arena, content)),
            form,
        },
        CompactNode::UndefinedCommand { name, arguments } => MathNode::UndefinedCommand {
            name: arena.str_val(name).to_owned(),
            arguments: arena
                .children(arguments)
                .iter()
                .map(|&group| match *arena.node(group) {
                    CompactNode::Row(span) => reconstruct_children(arena, span),
                    _ => vec![reconstruct_node(arena, group)],
                })
                .collect(),
        },
        CompactNode::AlignedCell { alignment, content } => MathNode::AlignedCell {
            alignment,
            content: Box::new(reconstruct_node(arena, content)),
        },
        CompactNode::SpannedCell {
            alignment,
            span,
            left_boundaries,
            right_boundaries,
            content,
        } => MathNode::SpannedCell {
            alignment,
            span,
            left_boundaries: super::parse_span_boundary_spelling(arena.str_val(left_boundaries)),
            right_boundaries: super::parse_span_boundary_spelling(arena.str_val(right_boundaries)),
            content: Box::new(reconstruct_node(arena, content)),
        },

        // Helper nodes — should not appear as standalone roots, but handle gracefully
        // A delimiter below the fence's own list is the symbol it would be
        // without `\middle`.
        CompactNode::Middle(sid) => {
            let delim = arena.str_val(sid);
            MathNode::Symbol(middle_symbol_kind(delim), delim.to_owned())
        },
        CompactNode::ColAlign(_) => MathNode::Space(Rational::zero()),
        CompactNode::Rule {
            width,
            height,
            lift,
        } => MathNode::Rule {
            width,
            height,
            lift,
        },
        CompactNode::StyleSwitch(style) => MathNode::StyleSwitch(style),
        CompactNode::SizeScale(scale) => MathNode::SizeSwitch(scale),
        CompactNode::Newline => MathNode::LineBreak,
    }
}

fn reconstruct_children(arena: &AstArena, span: NodeSpan) -> Vec<MathNode> {
    arena
        .children(span)
        .iter()
        .map(|&id| reconstruct_node(arena, id))
        .collect()
}

fn reconstruct_opt(arena: &AstArena, id: NodeId) -> Option<Box<MathNode>> {
    if id.is_none() {
        None
    } else {
        Some(Box::new(reconstruct_node(arena, id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{FencedItem, MathExpr, MathNode, OperatorAttr};
    use crate::writer::Writer;

    #[test]
    fn hand_built_matrix_shape_and_default_pitch_survive_compact_boundary() {
        for rows in [vec![], vec![vec![]]] {
            let empty = MathExpr::inline(vec![MathNode::Matrix {
                kind: MatrixKind::SmallMatrix,
                alignment: ColumnAlign::Left,
                rows,
            }]);
            assert_eq!(
                CompactExpr::from_math_expr(&empty)
                    .unwrap()
                    .to_math_expr()
                    .unwrap(),
                empty
            );
        }
        let expr = MathExpr::inline(vec![MathNode::Matrix {
            kind: MatrixKind::SmallMatrix,
            alignment: ColumnAlign::Right,
            rows: vec![
                vec![],
                vec![
                    vec![MathNode::Identifier("a".into())],
                    vec![MathNode::Row(Vec::new())],
                ],
            ],
        }]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        assert_eq!(compact.to_math_expr().unwrap(), expr);
        assert_eq!(
            compact
                .arena
                .array_environment(compact.arena.children(compact.roots)[0]),
            Some(MatrixKind::SmallMatrix)
        );
    }

    #[test]
    #[cfg(feature = "render")]
    fn authored_aligned_cell_survives_public_compact_boundary() {
        let expr = MathExpr::inline(vec![MathNode::Array {
            columns: vec![ColumnAlign::Left, ColumnAlign::Left],
            rows: vec![
                vec![
                    vec![MathNode::Identifier("a".into())],
                    vec![MathNode::Identifier("b".into())],
                ],
                vec![
                    vec![MathNode::AlignedCell {
                        alignment: ColumnAlign::Right,
                        content: Box::new(MathNode::Identifier("LONG".into())),
                    }],
                    vec![MathNode::Identifier("c".into())],
                ],
            ],
            arraystretch: None,
            add_jot: false,
        }]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        assert_eq!(compact.to_math_expr().unwrap(), expr);
        let mathml = crate::writer::mathml::MathmlWriter::write_compact(
            &compact,
            &crate::error::Config::default(),
        )
        .unwrap();
        assert!(mathml.contains(r#"<mtd columnalign="right"><mi mathvariant="normal">LONG</mi>"#));
        assert_eq!(
            crate::render::render_to_svg_text_compact(
                &compact,
                &crate::render::RenderOptions::default()
            )
            .unwrap(),
            crate::render::render_to_svg_text(&expr, &crate::render::RenderOptions::default())
                .unwrap()
        );
    }

    #[test]
    fn native_array_geometry_survives_public_compact_boundary() {
        let expr = MathExpr::inline(vec![MathNode::NativeArray {
            columns: vec![ColumnAlign::Left],
            rows: vec![vec![vec![MathNode::Identifier("x".into())]]],
            arraystretch: None,
            add_jot: false,
            array_style: true,
            col_seps: 0,
            row_seps: 0,
            dashed_col_seps: 0,
            dashed_row_seps: 0,
        }]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        assert_eq!(compact.to_math_expr().unwrap(), expr);
    }

    #[test]
    fn normalized_cell_keeps_alignment_and_content_metadata() {
        use crate::ast::normalize::{normalize_compact_expr, normalize_expr};
        use crate::reader::{Reader, latex::LatexReader};

        for body in [r"\hskip1pt", r"\begin{matrix}x\end{matrix}"] {
            let source =
                format!(r"\begin{{array}}{{l}}a\\\multicolumn{{1}}{{r}}{{{body}}}\end{{array}}");
            let config = crate::Config::default();
            let mut compact = LatexReader::parse_compact(&source, &config).unwrap().expr;
            let mut heap = compact.to_math_expr().unwrap();
            normalize_compact_expr(&mut compact).unwrap();
            normalize_expr(&mut heap).unwrap();
            assert_eq!(compact.to_math_expr().unwrap(), heap);
            let rows = match &heap.nodes[0] {
                MathNode::Array { rows, .. } | MathNode::NativeArray { rows, .. } => rows,
                _ => {
                    panic!("expected array")
                },
            };
            let [
                MathNode::AlignedCell {
                    alignment: ColumnAlign::Right,
                    content,
                },
            ] = rows[1][0].as_slice()
            else {
                panic!("expected aligned cell")
            };
            assert!(matches!(
                content.as_ref(),
                MathNode::ExplicitSpace {
                    basis: crate::ast::SpaceBasis::Physical,
                    ..
                } | MathNode::Matrix { .. }
            ));
        }
    }

    #[test]
    fn alignment_only_applies_to_a_whole_cell() {
        use crate::writer::{latex::LatexWriter, mathml::MathmlWriter};

        let aligned = MathNode::AlignedCell {
            alignment: ColumnAlign::Right,
            content: Box::new(MathNode::Identifier("a".into())),
        };
        let expr = MathExpr::inline(vec![MathNode::Array {
            columns: vec![ColumnAlign::Left],
            rows: vec![vec![vec![
                aligned.clone(),
                MathNode::Identifier("b".into()),
            ]]],
            arraystretch: None,
            add_jot: false,
        }]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let config = crate::Config::default();
        let xml = MathmlWriter::write(&expr, &config).unwrap();
        assert!(xml.contains(r#"<mtd columnalign="left">"#));
        assert_eq!(xml, MathmlWriter::write_compact(&compact, &config).unwrap());
        assert!(
            !LatexWriter::write_compact(&compact, &config)
                .unwrap()
                .contains(r"\multicolumn")
        );
        assert_eq!(compact.to_math_expr().unwrap(), expr);
        assert_eq!(
            LatexWriter::write(&MathExpr::inline(vec![aligned]), &config).unwrap(),
            "a"
        );
    }

    #[test]
    fn contradictory_matrix_metadata_falls_back_to_legacy_array() {
        let expr = MathExpr::inline(vec![MathNode::Matrix {
            kind: MatrixKind::Matrix,
            alignment: ColumnAlign::Right,
            rows: vec![vec![vec![MathNode::Identifier("x".into())]]],
        }]);
        let mut compact = CompactExpr::from_math_expr(&expr).unwrap();
        let root = compact.arena.children(compact.roots)[0];
        let CompactNode::Array {
            arraystretch_pct, ..
        } = compact.arena.node_mut_in_place(root)
        else {
            panic!("matrix did not compact to an array node")
        };
        *arraystretch_pct = 80;
        assert!(matches!(
            compact.to_math_expr().unwrap().nodes.as_slice(),
            [MathNode::Array { .. }]
        ));
    }

    #[test]
    fn generic_array_padding_rows_keep_distinct_node_ids() {
        let expr = MathExpr::inline(vec![MathNode::Array {
            columns: vec![ColumnAlign::Center],
            rows: vec![vec![vec![MathNode::Identifier("x".into())]], vec![]],
            arraystretch: None,
            add_jot: false,
        }]);
        let compact = CompactExpr::from_math_expr(&expr).unwrap();
        let root = compact.arena.children(compact.roots)[0];
        let CompactNode::Array { cells, .. } = *compact.arena.node(root) else {
            panic!("expected array node")
        };
        let ids = compact.arena.children(cells);
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        assert!(!compact.arena.is_matrix_padding(ids[0]));
        assert!(!compact.arena.is_matrix_padding(ids[1]));
    }

    #[test]
    fn compact_node_is_copy() {
        let s = StrId::new(0);
        let node = CompactNode::Number(s);
        let copy = node; // Copy
        assert_eq!(node, copy);
    }

    #[test]
    fn compact_node_size() {
        let size = size_of::<CompactNode>();
        // Should be well under 32 bytes. Print for visibility.
        eprintln!("CompactNode size: {size} bytes");
        assert!(size <= 32);
    }

    #[test]
    fn node_id_size() {
        assert_eq!(size_of::<NodeId>(), 4);
    }

    #[test]
    fn str_id_size() {
        assert_eq!(size_of::<StrId>(), 4);
    }

    #[test]
    fn node_span_size() {
        // u32 (4) + u16 (2) + padding (2) = 8 bytes
        assert!(size_of::<NodeSpan>() <= 8);
    }

    #[test]
    fn node_id_sentinel() {
        assert!(NodeId::NONE.is_none());
        assert!(!NodeId::NONE.is_some());
        assert_eq!(NodeId::NONE.raw(), u32::MAX);
    }

    #[test]
    fn node_span_empty() {
        let span = NodeSpan::EMPTY;
        assert!(span.is_empty());
        assert_eq!(span.len(), 0);
    }

    #[test]
    fn compact_expr_construction() {
        let mut arena = AstArena::new();
        let s = arena.push_str("42");
        let n = arena.push_node(CompactNode::Number(s));
        let roots = arena.push_children(&[n]).unwrap();
        let expr = CompactExpr::new(arena, roots, DisplayStyle::Inline);
        assert_eq!(expr.display, DisplayStyle::Inline);
        assert_eq!(expr.roots.len(), 1);
    }

    #[test]
    fn all_variants_constructible() {
        let mut arena = AstArena::new();
        let s = arena.push_str("x");
        let id = arena.push_node(CompactNode::Identifier(s));
        let span = arena.push_children(&[id]).unwrap();

        let variants: Vec<CompactNode> = vec![
            CompactNode::Number(s),
            CompactNode::Identifier(s),
            CompactNode::Operator {
                name: s,
                limits: LimitStyle::Default,
            },
            CompactNode::Symbol(SymbolKind::BinaryOp, s),
            CompactNode::Text(TextStyle::Normal, s),
            CompactNode::Space(Rational::new(1, 6)),
            CompactNode::Row(span),
            CompactNode::Fenced {
                open: s,
                close: s,
                content: span,
            },
            CompactNode::Subscript { base: id, sub: id },
            CompactNode::Superscript { base: id, sup: id },
            CompactNode::SubSup {
                base: id,
                sub: id,
                sup: id,
            },
            CompactNode::PreScripts {
                base: id,
                pre_sub: id,
                pre_sup: id,
            },
            CompactNode::Overscript {
                base: id,
                over: id,
                movable_limits: false,
            },
            CompactNode::Underscript {
                base: id,
                under: id,
                movable_limits: false,
            },
            CompactNode::UnderOver {
                base: id,
                under: id,
                over: id,
                movable_limits: true,
            },
            CompactNode::Fraction {
                kind: FractionKind::Normal,
                num: id,
                den: id,
                thickness: None,
            },
            CompactNode::Sqrt(id),
            CompactNode::Root {
                index: id,
                radicand: id,
            },
            CompactNode::Nary {
                op: '\u{2211}',
                sub: id,
                sup: id,
                body: id,
                limits: LimitStyle::AboveBelow,
            },
            CompactNode::Accent {
                base: id,
                accent: '\u{0302}',
                position: AccentPosition::Above,
                wide: false,
            },
            CompactNode::Array {
                col_aligns: span,
                cells: span,
                num_cols: 1,
                arraystretch_pct: 100,
                add_jot: false,
                array_style: false,
                col_seps: 0,
                row_seps: 0,
            },
            CompactNode::Phantom(id, PhantomKind::Full),
            CompactNode::Reflect {
                content: id,
                text_mode: false,
            },
            CompactNode::Boxed {
                content: id,
                bg_color: s,
                border_color: s,
                shape: crate::ast::BoxShape::Auto,
            },
            CompactNode::Cancel {
                stroke: StrokeKind::Forward,
                content: id,
            },
            CompactNode::Scaled {
                factor: Rational::new(2, 1),
                content: id,
            },
            CompactNode::Styled(TextStyle::Bold, span),
            CompactNode::Color {
                color: s,
                content: id,
            },
            CompactNode::Middle(s),
            CompactNode::ColAlign(ColumnAlign::Center),
        ];
        assert_eq!(variants.len(), 30);
    }

    /// Helper: round-trip a MathExpr through CompactExpr and assert equality.
    fn assert_roundtrip(expr: &MathExpr) {
        let compact = CompactExpr::from_math_expr(expr).unwrap();
        let restored = compact.to_math_expr().unwrap();
        assert_eq!(expr, &restored, "round-trip failed");
    }

    #[test]
    fn roundtrip_leaf_nodes() {
        assert_roundtrip(&MathExpr::inline(vec![
            MathNode::Number("42".into()),
            MathNode::Identifier("x".into()),
            MathNode::Operator(OperatorAttr {
                name: "sin".into(),
                limit_style: LimitStyle::Default,
            }),
            MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
            MathNode::Text(TextStyle::Normal, "hello".into()),
            MathNode::Space(Rational::new(1, 6)),
        ]));
    }

    #[test]
    fn roundtrip_row_and_styled() {
        assert_roundtrip(&MathExpr::inline(vec![
            MathNode::Row(vec![
                MathNode::Number("1".into()),
                MathNode::Number("2".into()),
            ]),
            MathNode::Styled(TextStyle::Bold, vec![MathNode::Identifier("x".into())]),
            MathNode::Color {
                color: "red".into(),
                content: Box::new(MathNode::Identifier("y".into())),
            },
        ]));
    }

    #[test]
    fn roundtrip_fenced_with_middles() {
        assert_roundtrip(&MathExpr::inline(vec![MathNode::Fenced {
            open: "(".into(),
            close: ")".into(),
            content: vec![
                FencedItem::Element(MathNode::Number("1".into())),
                FencedItem::Middle("|".into()),
                FencedItem::Element(MathNode::Number("2".into())),
            ],
        }]));
    }

    #[test]
    fn roundtrip_scripts() {
        assert_roundtrip(&MathExpr::inline(vec![
            MathNode::Subscript {
                base: Box::new(MathNode::Identifier("x".into())),
                sub: Box::new(MathNode::Number("2".into())),
            },
            MathNode::Superscript {
                base: Box::new(MathNode::Identifier("x".into())),
                sup: Box::new(MathNode::Number("3".into())),
            },
            MathNode::SubSup {
                base: Box::new(MathNode::Identifier("x".into())),
                sub: Box::new(MathNode::Number("1".into())),
                sup: Box::new(MathNode::Number("2".into())),
            },
        ]));
    }

    #[test]
    fn roundtrip_prescripts_with_none() {
        assert_roundtrip(&MathExpr::inline(vec![
            MathNode::PreScripts {
                base: Box::new(MathNode::Identifier("C".into())),
                pre_sub: Some(Box::new(MathNode::Number("6".into()))),
                pre_sup: None,
            },
            MathNode::PreScripts {
                base: Box::new(MathNode::Identifier("C".into())),
                pre_sub: None,
                pre_sup: Some(Box::new(MathNode::Number("14".into()))),
            },
        ]));
    }

    #[test]
    fn roundtrip_over_under() {
        assert_roundtrip(&MathExpr::inline(vec![
            MathNode::Overscript {
                base: Box::new(MathNode::Identifier("x".into())),
                over: Box::new(MathNode::Symbol(SymbolKind::Ordinary, "\u{0302}".into())),
                movable_limits: false,
            },
            MathNode::Underscript {
                base: Box::new(MathNode::Identifier("x".into())),
                under: Box::new(MathNode::Symbol(SymbolKind::Ordinary, "_".into())),
                movable_limits: true,
            },
            MathNode::UnderOver {
                base: Box::new(MathNode::Identifier("x".into())),
                under: Box::new(MathNode::Number("0".into())),
                over: Box::new(MathNode::Number("1".into())),
                movable_limits: true,
            },
        ]));
    }

    #[test]
    fn roundtrip_fraction_and_roots() {
        assert_roundtrip(&MathExpr::inline(vec![
            MathNode::Fraction {
                kind: FractionKind::Normal,
                num: Box::new(MathNode::Number("1".into())),
                den: Box::new(MathNode::Number("2".into())),
                thickness: None,
            },
            MathNode::Sqrt(Box::new(MathNode::Number("2".into()))),
            MathNode::Root {
                index: Box::new(MathNode::Number("3".into())),
                radicand: Box::new(MathNode::Number("8".into())),
            },
        ]));
    }

    #[test]
    fn roundtrip_nary_with_none() {
        assert_roundtrip(&MathExpr::inline(vec![
            MathNode::Nary {
                op: '\u{2211}',
                sub: Some(Box::new(MathNode::Number("0".into()))),
                sup: Some(Box::new(MathNode::Identifier("n".into()))),
                body: Box::new(MathNode::Identifier("i".into())),
                limits: LimitStyle::AboveBelow,
            },
            MathNode::Nary {
                op: '\u{222B}',
                sub: None,
                sup: None,
                body: Box::new(MathNode::Identifier("f".into())),
                limits: LimitStyle::SubSup,
            },
        ]));
    }

    #[test]
    fn roundtrip_accent() {
        assert_roundtrip(&MathExpr::inline(vec![MathNode::Accent {
            base: Box::new(MathNode::Identifier("x".into())),
            accent: '\u{0302}',
            position: AccentPosition::Above,
            wide: false,
        }]));
    }

    #[test]
    fn roundtrip_array() {
        assert_roundtrip(&MathExpr::inline(vec![MathNode::Array {
            columns: vec![ColumnAlign::Left, ColumnAlign::Right],
            rows: vec![
                vec![
                    vec![MathNode::Number("1".into())],
                    vec![MathNode::Number("2".into())],
                ],
                vec![
                    vec![MathNode::Number("3".into())],
                    vec![MathNode::Number("4".into())],
                ],
            ],
            arraystretch: None,
            add_jot: false,
        }]));
    }

    #[test]
    fn roundtrip_decorators() {
        assert_roundtrip(&MathExpr::inline(vec![
            MathNode::Phantom(Box::new(MathNode::Number("0".into())), PhantomKind::Full),
            MathNode::Boxed {
                content: Box::new(MathNode::Number("1".into())),
                bg_color: None,
                border_color: None,
                shape: crate::ast::BoxShape::Auto,
            },
            MathNode::Cancel {
                stroke: StrokeKind::Forward,
                content: Box::new(MathNode::Number("0".into())),
            },
            MathNode::Scaled {
                factor: Rational::new(2, 1),
                content: Box::new(MathNode::Number("1".into())),
            },
        ]));
    }

    #[test]
    fn roundtrip_nested_expression() {
        // x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}
        let expr = MathExpr::block(vec![
            MathNode::Identifier("x".into()),
            MathNode::Symbol(SymbolKind::Relation, "=".into()),
            MathNode::Fraction {
                kind: FractionKind::Normal,
                num: Box::new(MathNode::Row(vec![
                    MathNode::Symbol(SymbolKind::Ordinary, "\u{2212}".into()),
                    MathNode::Identifier("b".into()),
                    MathNode::Symbol(SymbolKind::BinaryOp, "\u{00B1}".into()),
                    MathNode::Sqrt(Box::new(MathNode::Row(vec![
                        MathNode::Superscript {
                            base: Box::new(MathNode::Identifier("b".into())),
                            sup: Box::new(MathNode::Number("2".into())),
                        },
                        MathNode::Symbol(SymbolKind::BinaryOp, "\u{2212}".into()),
                        MathNode::Number("4".into()),
                        MathNode::Identifier("a".into()),
                        MathNode::Identifier("c".into()),
                    ]))),
                ])),
                den: Box::new(MathNode::Row(vec![
                    MathNode::Number("2".into()),
                    MathNode::Identifier("a".into()),
                ])),
                thickness: None,
            },
        ]);
        assert_roundtrip(&expr);
    }

    #[test]
    fn roundtrip_display_style() {
        let block = MathExpr::block(vec![MathNode::Number("1".into())]);
        let inline = MathExpr::inline(vec![MathNode::Number("1".into())]);
        let compact_block = CompactExpr::from_math_expr(&block).unwrap();
        let compact_inline = CompactExpr::from_math_expr(&inline).unwrap();
        assert_eq!(
            compact_block.to_math_expr().unwrap().display,
            DisplayStyle::Block
        );
        assert_eq!(
            compact_inline.to_math_expr().unwrap().display,
            DisplayStyle::Inline
        );
    }

    #[test]
    fn roundtrip_empty_expr() {
        assert_roundtrip(&MathExpr::inline(vec![]));
    }

    #[test]
    fn structured_operator_form_roundtrips_without_contradictory_fields() {
        use crate::error::Config;
        use crate::writer::Writer;
        use crate::writer::latex::LatexWriter;

        for form in [
            OperatorNameForm::Unstarred,
            OperatorNameForm::Starred(LimitStyle::Default),
            OperatorNameForm::Starred(LimitStyle::AboveBelow),
            OperatorNameForm::Starred(LimitStyle::SubSup),
        ] {
            let expr = MathExpr::inline(vec![MathNode::StructuredOperator {
                content: Box::new(MathNode::Identifier("rate".into())),
                form,
            }]);
            let compact = CompactExpr::from_math_expr(&expr).unwrap();
            assert_eq!(compact.to_math_expr().unwrap(), expr);
            let latex = LatexWriter::write(&expr, &Config::default()).unwrap();
            let reparsed = crate::from_latex(&latex).unwrap();
            assert_eq!(reparsed.to_latex().unwrap(), latex);
            assert_eq!(
                form.is_starred(),
                matches!(form, OperatorNameForm::Starred(_))
            );
            assert_eq!(
                form.limit_style(),
                match form {
                    OperatorNameForm::Unstarred => LimitStyle::SubSup,
                    OperatorNameForm::Starred(style) => style,
                }
            );
        }
    }

    #[test]
    fn memory_report() {
        use crate::error::Config;
        use crate::reader::Reader;
        use crate::reader::latex::LatexReader;

        let compact_size = size_of::<CompactNode>();
        let legacy_size = size_of::<MathNode>();
        let ratio = legacy_size as f64 / compact_size as f64;

        eprintln!("=== Memory Report ===");
        eprintln!("MathNode  size: {legacy_size} bytes");
        eprintln!("CompactNode size: {compact_size} bytes");
        eprintln!("Ratio (legacy/compact): {ratio:.1}x");

        assert!(
            compact_size <= 32,
            "CompactNode should be <= 32 bytes, got {compact_size}"
        );

        let quadratic = r"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}";
        let config = Config::default();

        let compact_result = LatexReader::parse_compact(quadratic, &config).unwrap();
        let arena = &compact_result.expr.arena;

        let node_count = arena.node_count();
        let children_count = arena.children_count();
        let string_count = arena.string_count();
        let heap_bytes = arena.heap_bytes();

        eprintln!("--- Quadratic formula arena stats ---");
        eprintln!("Nodes:    {node_count}");
        eprintln!("Children: {children_count}");
        eprintln!("Strings:  {string_count}");
        eprintln!("Arena heap bytes: {heap_bytes}");
        eprintln!(
            "Bytes/node (arena): {:.1}",
            heap_bytes as f64 / node_count as f64
        );

        // Sanity checks
        assert!(node_count > 0, "quadratic formula should have nodes");
        assert!(heap_bytes > 0, "arena should use heap memory");
        assert!(
            (heap_bytes as f64 / node_count as f64) < 100.0,
            "bytes per node should be reasonable"
        );
    }
}
