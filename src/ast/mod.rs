//! Core math AST: the [`MathNode`] tree and its supporting types.
//!
//! This module defines the format-independent abstract syntax tree that all
//! readers parse into and all writers render from, plus the [`compact`] arena
//! representation, normalization passes, and traversal helpers.
#![deny(missing_docs)]

/// Arena-backed storage for the compact AST representation.
pub mod arena;
pub(crate) mod atoms;
/// Typesetting attributes of nodes and expressions.
pub mod attrs;
/// Compact, `Copy`-able arena-indexed AST node representation.
pub mod compact;
mod constructors;
mod dangerous;
mod decimal;
/// Explicit lengths: the rule thickness of a fraction.
pub mod length;
mod limits;
pub(crate) use limits::{
    Decoration, brace_side, brace_side_math, decoration, is_limit_operator, is_limit_operator_math,
    stack_decoration, stack_decoration_math,
};
/// Structural normalization passes over the AST.
pub mod normalize;
#[cfg(feature = "serde")]
mod serde_limits;
/// TeX math styles and their transitions inside expressions.
pub mod style;
mod uncolor;
pub(crate) use uncolor::apply as apply_ignore_color;
/// Undefined LaTeX control sequences kept in the AST.
pub mod undefined;
/// Traversal helpers for walking the AST.
pub mod visit;

use std::fmt;

pub use attrs::{ExprMeta, FontSize, NodeAttrs, TypeSize};
pub use length::{LengthUnit, RuleThickness};

/// A complete math expression with display mode.
///
/// # Depth (trust precondition)
///
/// A `MathExpr` drops its nodes with bounded recursion at any depth. Its
/// derived `Clone`, `Debug` and `PartialEq` recurse into the nodes once per
/// level, like [`MathNode`]'s, so an application-built tree deeper than the
/// readers produce should be checked with [`validate_ast_depth`] before
/// using them (see [Limits and resources](https://github.com/DevExzh/mathema/blob/main/docs/limits.md#heap-trees)). Writers and renderers
/// check depth themselves.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[non_exhaustive]
pub struct MathExpr {
    /// Top-level sequence of nodes making up the expression, in reading order.
    pub nodes: Vec<MathNode>,
    /// Whether the expression renders as block (display) or inline math.
    pub display: DisplayStyle,
    /// Facts about the expression as a whole.
    #[cfg_attr(
        feature = "serde",
        serde(default, skip_serializing_if = "ExprMeta::is_empty")
    )]
    pub meta: ExprMeta,
}

/// Render mode of a math expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum DisplayStyle {
    /// Displayed (block) math, centered on its own line with full-size operators.
    Block,
    /// Inline math, flowed within surrounding text with compact operators.
    #[default]
    Inline,
}

/// Unit basis for an explicitly sized horizontal math space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum SpaceBasis {
    /// An em of the text font at the current text size, including inside scripts.
    TextEm,
    /// The current math symbol font's quad (18mu).
    MathMu,
    /// A physical TeX dimension expressed in nominal ten-point ems.
    Physical,
}

/// Source environment for a matrix-like heap node.
///
/// This metadata is separate from [`MathNode::Array`] so existing array
/// constructors and serialized records retain their historical meaning. The
/// compact arena can recover this value for LaTeX matrix environments while
/// generic arrays continue to materialize as `Array`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MatrixKind {
    /// A full-size `matrix` environment.
    Matrix,
    /// A script-sized `smallmatrix` environment.
    SmallMatrix,
}

/// One ordered directive on the edge of a spanning table cell.
///
/// The sequence stored on each side is significant. Repeated directives stay
/// distinct so native LaTeX forms such as `@{}|r`, `|@{}r`, and `||r` retain
/// their source geometry through compact and heap conversions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum SpanBoundary {
    /// Suppress the ordinary intercolumn glue at this boundary (`@{}`).
    SuppressGlue,
    /// Draw one native vertical rule at this boundary (`|`).
    Rule,
}

impl SpanBoundary {
    pub(crate) fn latex(self) -> &'static str {
        match self {
            Self::SuppressGlue => "@{}",
            Self::Rule => "|",
        }
    }
}

pub(crate) fn span_boundaries(mut spelling: &str) -> impl Iterator<Item = SpanBoundary> + '_ {
    std::iter::from_fn(move || {
        if let Some(rest) = spelling.strip_prefix("@{}") {
            spelling = rest;
            Some(SpanBoundary::SuppressGlue)
        } else if let Some(rest) = spelling.strip_prefix('|') {
            spelling = rest;
            Some(SpanBoundary::Rule)
        } else {
            None
        }
    })
}

pub(crate) fn parse_span_boundary_spelling(spelling: &str) -> Vec<SpanBoundary> {
    span_boundaries(spelling).collect()
}

pub(crate) fn span_boundary_has(spelling: &str, boundary: SpanBoundary) -> bool {
    span_boundaries(spelling).any(|value| value == boundary)
}

/// A span belongs to a whole cell. Wrappers among sibling nodes contribute
/// their content without changing the number of occupied columns.
pub(crate) fn table_cell_span(cell: &[MathNode]) -> usize {
    match cell {
        [MathNode::SpannedCell { span, .. }] => usize::from((*span).max(1)),
        _ => 1,
    }
}

pub(crate) fn table_row_width(row: &[Vec<MathNode>]) -> usize {
    row.iter().fold(0usize, |width, cell| {
        width.saturating_add(table_cell_span(cell))
    })
}

/// Preserve the existing heap representation for ordinary tables. When a
/// span expands the logical grid, apply the same size limit as the readers
/// before allocating column widths or emitting rectangular padding.
pub(crate) fn table_width(rows: &[Vec<Vec<MathNode>>], declared: usize) -> crate::Result<usize> {
    let mut width = declared;
    let mut expanded = false;
    for row in rows {
        let occupied = table_row_width(row);
        expanded |= occupied > row.len();
        width = width.max(occupied);
    }
    if expanded && width.saturating_mul(rows.len()) > arena::AstArena::MAX_CHILDREN {
        return Err(crate::Error::LimitExceeded {
            kind: crate::error::LimitKind::ListLength,
            limit: arena::AstArena::MAX_CHILDREN,
        });
    }
    Ok(width)
}

/// Only a wrapper occupying the whole cell supplies its alignment.
pub(crate) fn table_cell_parts(cell: &[MathNode]) -> (Option<ColumnAlign>, &[MathNode]) {
    match cell {
        [MathNode::AlignedCell { alignment, content }]
        | [
            MathNode::SpannedCell {
                alignment, content, ..
            },
        ] => {
            let nodes = match content.as_ref() {
                MathNode::Row(nodes) => nodes.as_slice(),
                node => std::slice::from_ref(node),
            };
            (Some(*alignment), nodes)
        },
        _ => (None, cell),
    }
}

// Keep the enum and its externally tagged wire form in one declaration.
// Only the private wire helper derives serde traits. Every recursive child
// therefore enters the public guard before serde processes its fields.
macro_rules! math_node {
    ($(#[$attr:meta])* pub enum MathNode {
        $(
            $(#[$variant_attr:meta])* $variant:ident
            $( ( $( $(@serde($($item_attr:tt)*))? $item:ty ),* ) )?
            $( { $( $(#[$doc:meta])* $(@serde($($field_attr:tt)*))? $field:ident: $ty:ty, )* } )?,
        )*
    }) => {
        $(#[$attr])*
        pub enum MathNode {
            $(
                $(#[$variant_attr])* $variant
                $( ( $( $item ),* ) )?
                $( { $( $(#[$doc])* $field: $ty, )* } )?,
            )*
        }

        #[cfg(feature = "serde")]
        #[derive(serde::Serialize, serde::Deserialize)]
        #[serde(remote = "MathNode", rename = "MathNode")]
        enum WireNode {
            $(
                $variant
                $( ( $( $(#[serde($($item_attr)*)])? $item ),* ) )?
                $( { $( $(#[serde($($field_attr)*)])? $field: $ty, )* } )?,
            )*
        }
    };
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for MathNode {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        serde_limits::node(|| WireNode::deserialize(d))
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for MathNode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serde_limits::serialize_node(self, serializer)
    }
}

math_node! {
/// A node in the shared mathematical expression tree.
///
/// # Depth (trust precondition)
///
/// The derived `Clone`, `Debug` and `PartialEq`, and `Drop`, are not checked
/// entry points: they trust the tree to be shallow enough for the current
/// thread's stack, and recurse once per level of nesting. The readers,
/// writers, renderers and serde validate depth before they recurse; these
/// trait implementations cannot (see
/// [Limits and resources](https://github.com/DevExzh/mathema/blob/main/docs/limits.md#heap-trees)). Every reader and serde deserialization produce trees at most
/// [`MAX_AST_DEPTH`] deep, which is safe for all of them on any thread with
/// at least 64 KiB of stack. An application that builds a deeper tree must
/// keep it within the depths measured below, or check it with
/// [`validate_ast_depth`] first. A [`MathExpr`] drops its nodes with bounded
/// recursion at any depth, as does [`MathNode::drop_iteratively`]; dropping
/// a lone deep `MathNode` does not.
///
/// Approximate depth at which each operation overflowed a `Sqrt`/`Row`
/// chain (x86-64, Rust 1.98):
///
/// | Operation | Release, 2 MiB | Release, 8 MiB | Debug, 2 MiB | Debug, 8 MiB |
/// | --- | ---: | ---: | ---: | ---: |
/// | `Clone` | 5,400 | 21,700 | 650 | 2,600 |
/// | `Debug` | 7,000 | 28,300 | 1,150 | 4,750 |
/// | `PartialEq` | 64,000 | 260,000 | 1,000 | 4,000 |
/// | `Drop` of a lone node | 21,500 | 87,000 | 13,500 | 54,500 |
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum MathNode {
    // === Leaf nodes ===
    /// Numeric literal: "3.14", "42"
    Number(@serde(deserialize_with = "serde_limits::string") String),
    /// Variable or identifier: "x", "alpha"
    Identifier(@serde(deserialize_with = "serde_limits::string") String),
    /// Named math operator: "sin", "lim", "det"
    Operator(OperatorAttr),
    /// Classified symbol: +, =, (, ), etc.
    Symbol(SymbolKind, @serde(deserialize_with = "serde_limits::string") String),
    /// Normal text within math mode
    Text(TextStyle, @serde(deserialize_with = "serde_limits::string") String),
    /// Explicit space (width in em as rational number)
    Space(Rational),
    /// Explicit space with its TeX unit basis preserved.
    ///
    /// This additive variant is used for parsed `\kern`, `\hskip`, `\mkern`,
    /// and `\mskip` nodes. Existing callers constructing [`MathNode::Space`]
    /// retain their historical current-em behavior.
    #[non_exhaustive]
    ExplicitSpace {
        /// Width expressed in the selected basis.
        width: Rational,
        /// Unit basis used to lay out and serialize this space.
        basis: SpaceBasis,
    },

    // === Grouping / delimiters ===
    /// Group acting as a unit (`{...}` in TeX, `<mrow>` in MathML)
    Row(@serde(deserialize_with = "serde_limits::sequence") Vec<MathNode>),
    /// Delimited group with open/close and optional mid-separators
    #[non_exhaustive]
    Fenced {
        /// Opening delimiter (e.g. `(`, `[`, `\{`); empty string for none.
        @serde(deserialize_with = "serde_limits::string")
        open: String,
        /// Closing delimiter (e.g. `)`, `]`, `\}`); empty string for none.
        @serde(deserialize_with = "serde_limits::string")
        close: String,
        /// Inner content, interleaving elements with `\middle` separators.
        @serde(deserialize_with = "serde_limits::sequence")
        content: Vec<FencedItem>,
    },

    // === Scripts ===
    /// Subscript: base_sub
    #[non_exhaustive]
    Subscript {
        /// Expression the subscript attaches to.
        base: Box<MathNode>,
        /// Subscript content.
        sub: Box<MathNode>,
    },
    /// Superscript: base^sup
    #[non_exhaustive]
    Superscript {
        /// Expression the superscript attaches to.
        base: Box<MathNode>,
        /// Superscript content.
        sup: Box<MathNode>,
    },
    /// Combined sub+superscript: base_sub^sup
    #[non_exhaustive]
    SubSup {
        /// Expression the scripts attach to.
        base: Box<MathNode>,
        /// Subscript content.
        sub: Box<MathNode>,
        /// Superscript content.
        sup: Box<MathNode>,
    },
    /// Pre-scripts (isotope notation): _{pre_sub}^{pre_sup}base
    #[non_exhaustive]
    PreScripts {
        /// Expression the pre-scripts attach to.
        base: Box<MathNode>,
        /// Pre-subscript content, if present.
        pre_sub: Option<Box<MathNode>>,
        /// Pre-superscript content, if present.
        pre_sup: Option<Box<MathNode>>,
    },

    // === Over/Under ===
    /// Content placed over base
    #[non_exhaustive]
    Overscript {
        /// Expression the overscript sits above.
        base: Box<MathNode>,
        /// Content drawn above the base.
        over: Box<MathNode>,
        /// Whether the overscript moves to a superscript position in inline style.
        movable_limits: bool,
    },
    /// Content placed under base
    #[non_exhaustive]
    Underscript {
        /// Expression the underscript sits below.
        base: Box<MathNode>,
        /// Content drawn below the base.
        under: Box<MathNode>,
        /// Whether the underscript moves to a subscript position in inline style.
        movable_limits: bool,
    },
    /// Content placed both over and under base
    #[non_exhaustive]
    UnderOver {
        /// Expression the scripts sit above and below.
        base: Box<MathNode>,
        /// Content drawn below the base.
        under: Box<MathNode>,
        /// Content drawn above the base.
        over: Box<MathNode>,
        /// Whether the scripts move to sub/superscript positions in inline style.
        movable_limits: bool,
    },

    // === Fractions and roots ===
    /// Fraction: num/den with configurable style
    #[non_exhaustive]
    Fraction {
        /// Fraction style (bar visibility and sizing).
        kind: FractionKind,
        /// Numerator expression.
        num: Box<MathNode>,
        /// Denominator expression.
        den: Box<MathNode>,
        /// Explicit rule thickness; `None` draws the default rule. See
        /// [`RuleThickness`] for how it relates to [`FractionKind::NoBar`].
        @serde(default)
        thickness: Option<RuleThickness>,
    },
    /// Square root
    Sqrt(Box<MathNode>),
    /// Nth root with explicit index
    #[non_exhaustive]
    Root {
        /// Root index (the small number in the radical's notch).
        index: Box<MathNode>,
        /// Expression under the radical sign.
        radicand: Box<MathNode>,
    },

    // === N-ary operations ===
    /// N-ary operator: summation, integral, product, etc.
    #[non_exhaustive]
    Nary {
        /// Operator character (e.g. `∑`, `∫`, `∏`).
        op: char,
        /// Lower limit, if present.
        sub: Option<Box<MathNode>>,
        /// Upper limit, if present.
        sup: Option<Box<MathNode>>,
        /// Operand the operator applies to.
        body: Box<MathNode>,
        /// Whether limits render above/below or as sub/superscripts.
        limits: LimitStyle,
    },

    // === Accent ===
    /// Accent mark above or below base
    #[non_exhaustive]
    Accent {
        /// Expression the accent decorates.
        base: Box<MathNode>,
        /// Accent character (e.g. `̂` for hat, `̃` for tilde).
        accent: char,
        /// Whether the accent is drawn above or below the base.
        position: AccentPosition,
        /// `true` for wide/stretchy accents like `\widehat`, `\widetilde`, `\widecheck`.
        /// `false` for fixed-size accents like `\hat`, `\tilde`, `\check`.
        @serde(default)
        wide: bool,
    },

    // === Tables/Arrays ===
    /// Matrix, equation array, cases, etc.
    #[non_exhaustive]
    Array {
        /// Per-column horizontal alignments.
        @serde(deserialize_with = "serde_limits::sequence")
        columns: Vec<ColumnAlign>,
        /// Rows of cells, where each cell is a sequence of nodes.
        @serde(deserialize_with = "serde_limits::rows")
        rows: Vec<Vec<Vec<MathNode>>>,
        /// Optional `\arraystretch` row-height multiplier.
        arraystretch: Option<f64>,
        /// Whether to add `\jot` extra vertical spacing between rows.
        add_jot: bool,
    },
    // === Decorators ===
    /// Invisible but occupies space (kind controls which dimensions to keep)
    Phantom(Box<MathNode>, PhantomKind),
    /// Content reflected horizontally around its vertical centerline.
    #[non_exhaustive]
    Reflect {
        /// Reflected content.
        content: Box<MathNode>,
        /// Whether the wrapper uses LaTeX's text/hbox mode.
        text_mode: bool,
    },
    /// Visible filled rectangle: `\rule[lift]{width}{height}`.
    #[non_exhaustive]
    Rule {
        /// Rectangle width.
        width: Rational,
        /// Rectangle height.
        height: Rational,
        /// Vertical offset above the baseline.
        lift: Rational,
    },
    /// Bordered box around content (with optional background/border colors for \colorbox/\fcolorbox)
    #[non_exhaustive]
    Boxed {
        /// Boxed expression.
        content: Box<MathNode>,
        /// Optional background fill color (`\colorbox`/`\fcolorbox`).
        @serde(default, deserialize_with = "serde_limits::optional_string")
        bg_color: Option<String>,
        /// Optional border color (`\fcolorbox`).
        @serde(default, deserialize_with = "serde_limits::optional_string")
        border_color: Option<String>,
        /// Whether the box is framed, padded or a table cell's background;
        /// [`BoxShape::Auto`] (the default) infers it from the colors.
        @serde(default)
        shape: BoxShape,
    },
    /// Actuarial angle enclosure with a top and right rule.
    #[non_exhaustive]
    Actuarial {
        /// Enclosed content.
        content: Box<MathNode>,
        /// Whether the enclosure came from a LaTeX hbox and forces text sizing.
        text_mode: bool,
    },
    /// Strikethrough/cancellation
    #[non_exhaustive]
    Cancel {
        /// Direction/shape of the cancellation stroke.
        stroke: StrokeKind,
        /// Expression being struck through.
        content: Box<MathNode>,
    },
    /// Scaled to a factor of normal size
    #[non_exhaustive]
    Scaled {
        /// Scale factor relative to normal size.
        factor: Rational,
        /// Expression being scaled.
        content: Box<MathNode>,
    },
    /// Vertically shifted box: `\raisebox{shift}[height][depth]{content}`.
    #[non_exhaustive]
    RaiseBox {
        /// Vertical shift (positive raises, negative lowers).
        shift: Rational,
        /// Optional overridden box height.
        height: Option<Rational>,
        /// Optional overridden box depth.
        depth: Option<Rational>,
        /// Expression placed in the raised box.
        content: Box<MathNode>,
    },
    /// Applies a text/font style to children
    Styled(TextStyle, @serde(deserialize_with = "serde_limits::sequence") Vec<MathNode>),
    /// Style-dependent content: \mathchoice{D}{T}{S}{SS}
    #[non_exhaustive]
    MathChoice {
        /// Variant used in display style.
        display: Box<MathNode>,
        /// Variant used in text (inline) style.
        text: Box<MathNode>,
        /// Variant used in script style.
        script: Box<MathNode>,
        /// Variant used in script-script style.
        script_script: Box<MathNode>,
    },
    /// Explicit TeX math-style declaration (`\displaystyle`, `\textstyle`,
    /// `\scriptstyle`, or `\scriptscriptstyle`). The compact representation
    /// stores the same value in [`compact::CompactNode::StyleSwitch`]. Values
    /// 4 and 5 are reserved for MathML's display style at script optical sizes.
    StyleSwitch(u8),
    /// Explicit atom-type override: \mathop, \mathrel, \mathbin, etc.
    #[non_exhaustive]
    MathAtom {
        /// TeX atom type controlling spacing.
        atom_type: MathAtomType,
        /// Expression reclassified with this atom type.
        content: Box<MathNode>,
    },
    /// Applies a foreground color to its content.
    ///
    /// This is additive to the compact arena's color wrapper and preserves
    /// foreground color when callers materialize the heap AST.
    #[non_exhaustive]
    Color {
        /// CSS/TeX color name or value.
        @serde(deserialize_with = "serde_limits::string")
        color: String,
        /// Colored content.
        content: Box<MathNode>,
    },
    /// Matrix-like table retaining its source environment and full heap
    /// representation. This variant is appended after all historical variants
    /// so ordinal serializers retain every released discriminant. Existing
    /// `Array` values remain the representation for generic arrays and legacy
    /// callers.
    #[non_exhaustive]
    Matrix {
        /// Matrix source environment.
        kind: MatrixKind,
        /// Uniform alignment applied to every matrix column.
        alignment: ColumnAlign,
        /// Rows of cells, where each cell is a sequence of nodes.
        @serde(deserialize_with = "serde_limits::rows")
        rows: Vec<Vec<Vec<MathNode>>>,
    },
    /// A structured operatorname/operatorname-star whose content remains an
    /// expression, preserving decorations, spaces, and limit placement.
    #[non_exhaustive]
    StructuredOperator {
        /// Parsed operator content.
        content: Box<MathNode>,
        /// Effective placement for scripts attached to this operator.
        /// Source form and effective limit placement.
        form: OperatorNameForm,
    },
    /// Horizontal alignment of a whole array or matrix cell. Place this
    /// wrapper as the cell’s sole node. In other positions, its content is
    /// typeset with the surrounding expression.
    #[non_exhaustive]
    AlignedCell {
        /// Authored cell alignment.
        alignment: ColumnAlign,
        /// Cell content.
        content: Box<MathNode>,
    },
    /// A native LaTeX array retaining layout metadata that the historical
    /// [`MathNode::Array`] shape cannot represent.
    ///
    /// Readers use this variant for native TeX arrays with their padded or
    /// trimmed outer edges, and for MathML tables carrying rule geometry. Existing
    /// user-constructed [`MathNode::Array`] values keep their original shape
    /// and default layout semantics.
    #[non_exhaustive]
    NativeArray {
        /// Per-column horizontal alignments.
        @serde(deserialize_with = "serde_limits::sequence")
        columns: Vec<ColumnAlign>,
        /// Rows of cells, where each cell is a sequence of nodes.
        @serde(deserialize_with = "serde_limits::rows")
        rows: Vec<Vec<Vec<MathNode>>>,
        /// Optional `\arraystretch` row-height multiplier.
        arraystretch: Option<f64>,
        /// Whether to add `\jot` extra vertical spacing between rows.
        add_jot: bool,
        /// Whether native array edge padding and intercolumn glue apply.
        array_style: bool,
        /// Vertical rule positions from the native column preamble.
        col_seps: u32,
        /// Horizontal rule positions from native `\hline` commands.
        row_seps: u32,
        /// The rules of `col_seps` drawn dashed (`:` in the preamble, MathML
        /// `dashed`). Bits without a rule in `col_seps` are ignored.
        @serde(default)
        dashed_col_seps: u32,
        /// The rules of `row_seps` drawn dashed (`\hdashline`, MathML
        /// `dashed`). Bits without a rule in `row_seps` are ignored.
        @serde(default)
        dashed_row_seps: u32,
    },
    /// A native table cell occupying multiple logical columns.
    #[non_exhaustive]
    SpannedCell {
        /// Authored alignment of the complete span.
        alignment: ColumnAlign,
        /// Number of logical columns occupied by this cell.
        span: u16,
        /// Ordered native preamble directives on the left edge.
        @serde(deserialize_with = "serde_limits::sequence")
        left_boundaries: Vec<SpanBoundary>,
        /// Ordered native preamble directives on the right edge.
        @serde(deserialize_with = "serde_limits::sequence")
        right_boundaries: Vec<SpanBoundary>,
        /// Cell content.
        content: Box<MathNode>,
    },
    /// A LaTeX control sequence that no table, package or macro defines,
    /// kept as written (KaTeX's `throwOnError: false` rendering) instead of
    /// being turned into identifier letters. See [`undefined`].
    #[non_exhaustive]
    UndefinedCommand {
        /// The command as written, backslash included (`\foo`).
        @serde(deserialize_with = "serde_limits::string")
        name: String,
        /// The brace groups written directly after it, which may be its
        /// arguments; its arity is unknown. Each is one group's content.
        @serde(deserialize_with = "serde_limits::groups")
        arguments: Vec<Vec<MathNode>>,
    },
    /// Text-size declaration (`\tiny` … `\Huge`, MathML `mathsize="120%"`)
    /// that scales the nodes after it in the same row. The compact
    /// representation stores the same value in
    /// [`compact::CompactNode::SizeScale`]: 0 = `\tiny`, 1 = `\scriptsize`,
    /// 2 = `\footnotesize`, 3 = `\small`, 4 = `\normalsize`, 5 = `\large`,
    /// 6 = `\Large`, 7 = `\LARGE`, 8 = `\huge`, 9 = `\Huge`.
    SizeSwitch(u8),
    /// A line break (`\\` in an environment or at the top level, MathML
    /// `<mspace linebreak="newline"/>`). The compact representation is
    /// [`compact::CompactNode::Newline`].
    LineBreak,
    /// A node with typesetting attributes, which the compact representation
    /// keeps beside its nodes ([`AstArena::attrs`](crate::AstArena::attrs)). Attributes of a
    /// `Row` are those of its children there, so converting to the compact
    /// representation and back moves them to each child.
    #[non_exhaustive]
    Attributed {
        /// The attributes.
        attrs: NodeAttrs,
        /// The node they apply to.
        content: Box<MathNode>,
    },
}
}

/// TeX math class of a symbol, controlling spacing and stretchiness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum SymbolKind {
    /// Ordinary symbol with no special spacing (e.g. `\partial`, `\infty`).
    Ordinary,
    /// Large operator that may carry limits (e.g. `\sum`, `\int`).
    LargeOp,
    /// Binary operator with surrounding medium space (e.g. `+`, `\times`).
    BinaryOp,
    /// Relation with surrounding thick space (e.g. `=`, `\leq`).
    Relation,
    /// Opening delimiter (e.g. `(`, `[`).
    Open,
    /// Closing delimiter (e.g. `)`, `]`).
    Close,
    /// Punctuation with trailing space (e.g. `,`, `;`).
    Punctuation,
    /// Stretchable fence delimiter (e.g. `|`, `\|`).
    Fence,
    /// Alphabetic symbol treated as a letter (e.g. a Greek letter).
    Alphabetic,
}

/// Font variant (math alphabet) applied to text or symbols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TextStyle {
    /// Upright (roman) normal weight, e.g. `\mathrm`.
    Normal,
    /// Bold weight, e.g. `\mathbf`.
    Bold,
    /// Italic, e.g. `\mathit` (the default for variables).
    Italic,
    /// Bold italic.
    BoldItalic,
    /// Monospace (typewriter), e.g. `\mathtt`.
    Monospace,
    /// Sans-serif, e.g. `\mathsf`.
    SansSerif,
    /// Bold sans-serif.
    SansSerifBold,
    /// Italic sans-serif.
    SansSerifItalic,
    /// Bold italic sans-serif.
    SansSerifBoldItalic,
    /// Double-struck (blackboard bold), e.g. `\mathbb`.
    DoubleStruck,
    /// Script (calligraphic), e.g. `\mathcal`/`\mathscr`.
    Script,
    /// Bold script.
    BoldScript,
    /// Fraktur (blackletter), e.g. `\mathfrak`.
    Fraktur,
    /// Bold fraktur.
    BoldFraktur,
}

/// Style of a fraction, controlling bar visibility and sizing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum FractionKind {
    /// Standard `\frac`: bar shown, size follows current style.
    Normal,
    /// `\dfrac`: forced display-style sizing.
    Display,
    /// `\cfrac`: display-style fraction with TeX's continued-fraction strut
    /// and null-delimiter correction.
    Continued,
    /// `\tfrac`: forced text (inline) sizing.
    Inline,
    /// A fraction on one line, `1/2` (OMML's `lin`). Formats without one, LaTeX
    /// among them, take it for [`Inline`](Self::Inline).
    Linear,
    /// `\binom`-style fraction with no fraction bar.
    NoBar,
    /// `\sfrac`-style skewed (diagonal) fraction.
    Skewed,
    /// Ruled `\genfrac` whose surrounding fences use the fraction delimiter size.
    Delimited,
}

/// Horizontal alignment of an array/matrix column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ColumnAlign {
    /// Left-aligned (`l`).
    Left,
    /// Centered (`c`).
    Center,
    /// Right-aligned (`r`).
    Right,
}

impl MathNode {
    /// A fraction of `kind` with the font's default rule.
    #[must_use]
    pub fn fraction(kind: FractionKind, num: MathNode, den: MathNode) -> Self {
        Self::Fraction {
            kind,
            num: Box::new(num),
            den: Box::new(den),
            thickness: None,
        }
    }

    /// A fraction of `kind` with an explicit rule thickness.
    #[must_use]
    pub fn fraction_with_thickness(
        kind: FractionKind,
        num: MathNode,
        den: MathNode,
        thickness: RuleThickness,
    ) -> Self {
        Self::Fraction {
            kind,
            num: Box::new(num),
            den: Box::new(den),
            thickness: Some(thickness),
        }
    }

    /// A box around `content`: `\boxed` with [`BoxShape::Framed`] and no
    /// colors, `\colorbox` with [`BoxShape::Padded`] and a background, and
    /// so on.
    #[must_use]
    pub fn boxed(
        content: MathNode,
        bg_color: Option<String>,
        border_color: Option<String>,
        shape: BoxShape,
    ) -> Self {
        Self::Boxed {
            content: Box::new(content),
            bg_color,
            border_color,
            shape,
        }
    }
}

/// What a [`MathNode::Boxed`] is: how much space it takes and whether it has
/// a frame. Its colors only paint it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum BoxShape {
    /// What the colors imply, as documents without a shape mean: a frame
    /// padded by `\fboxsep` (`\boxed`, `\fcolorbox`) unless the box has
    /// only a background, which pads it without a frame (`\colorbox`); a
    /// box of only a background that is all of a table cell is the cell's
    /// background.
    #[default]
    Auto,
    /// A frame padded by `\fboxsep`, drawn in the border color or the text's
    /// (`\boxed`, `\fbox`, `\fcolorbox`, MathML `menclose notation="box"`).
    Framed,
    /// Padded by `\fboxsep` on every side without a frame (`\colorbox`, also
    /// when its background is not drawn).
    Padded,
    /// The background of a table cell (colortbl's `\cellcolor`,
    /// `\rowcolor`, `\columncolor`), which takes no space of its own.
    /// Anywhere but as all of a cell it is [`Padded`](Self::Padded).
    CellBackground,
}

impl BoxShape {
    /// Whether a box of this shape with these colors has a frame.
    #[must_use]
    pub fn is_framed(self, background: bool, border: bool) -> bool {
        match self {
            Self::Framed => true,
            Self::Padded | Self::CellBackground => false,
            Self::Auto => border || !background,
        }
    }

    /// Whether a box of this shape with these colors, as all of a table
    /// cell, is the cell's background.
    pub(crate) fn is_cell_background(self, background: bool, border: bool) -> bool {
        match self {
            Self::CellBackground => true,
            Self::Auto => background && !border,
            Self::Framed | Self::Padded => false,
        }
    }
}

/// Placement of an accent relative to its base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum AccentPosition {
    /// Accent drawn above the base (e.g. `\hat`, `\bar`).
    Above,
    /// Accent drawn below the base (e.g. `\underbar`).
    Below,
}

/// Direction/shape of a cancellation stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum StrokeKind {
    /// Diagonal line from bottom-left to top-right (`\cancel`).
    Forward,
    /// Diagonal line from top-left to bottom-right (`\bcancel`).
    Backward,
    /// Both diagonals forming an X (`\xcancel`).
    Cross,
    /// Horizontal strike-through line.
    Horizontal,
    /// Vertical strike-through line.
    Vertical,
}

/// Distinguishes `\phantom` from `\vphantom`, `\hphantom`, and `\smash`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum PhantomKind {
    /// `\phantom`: keep all dimensions (width, height, depth).
    #[default]
    Full,
    /// `\vphantom`: zero width, keep height and depth.
    Vertical,
    /// `\hphantom`: zero height and depth, keep width.
    Horizontal,
    /// `\smash` or `\smash[bt]`: render content, zero height AND depth.
    SmashBoth,
    /// `\smash[b]`: render content, zero depth only.
    SmashBottom,
    /// `\smash[t]`: render content, zero height only.
    SmashTop,
}

/// One size of the `\big` family as stored in a `Scaled` node.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BigDelimSize {
    /// Scale factor of the `Scaled` node.
    pub scale: Rational,
    /// LaTeX command name without the class suffix.
    pub command: &'static str,
    /// The `minsize`/`maxsize` MathJax writes (TeX's 8.5pt, 11.5pt, 14.5pt
    /// and 17.5pt boxes, relative to `\big`).
    pub mathjax: &'static str,
    /// `mathjax` as a number of em.
    pub mathjax_em: f64,
}

/// `\big`, `\Big`, `\bigg` and `\Bigg`.
pub(crate) const BIG_DELIM_SIZES: [BigDelimSize; 4] = [
    BigDelimSize {
        scale: Rational { num: 6, den: 5 },
        command: "big",
        mathjax: "1.2em",
        mathjax_em: 1.2,
    },
    BigDelimSize {
        scale: Rational { num: 9, den: 5 },
        command: "Big",
        mathjax: "1.623em",
        mathjax_em: 1.623,
    },
    BigDelimSize {
        scale: Rational { num: 12, den: 5 },
        command: "bigg",
        mathjax: "2.047em",
        mathjax_em: 2.047,
    },
    BigDelimSize {
        scale: Rational { num: 3, den: 1 },
        command: "Bigg",
        mathjax: "2.470em",
        mathjax_em: 2.47,
    },
];

/// TeX atom type for spacing classification (\mathord, \mathop, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum MathAtomType {
    /// Ordinary atom (`\mathord`): no extra spacing.
    Ord,
    /// Large operator atom (`\mathop`): may take limits.
    Op,
    /// Binary operator atom (`\mathbin`): medium space on both sides.
    Bin,
    /// Relation atom (`\mathrel`): thick space on both sides.
    Rel,
    /// Opening atom (`\mathopen`): delimiter-like opening spacing.
    Open,
    /// Closing atom (`\mathclose`): delimiter-like closing spacing.
    Close,
    /// Punctuation atom (`\mathpunct`): trailing space.
    Punct,
    /// Inner atom (`\mathinner`): treated as a self-contained subformula.
    Inner,
}

/// Whether operator limits sit above/below or as sub/superscripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum LimitStyle {
    /// Context-dependent (display vs inline)
    Default,
    /// Always above/below the operator
    AboveBelow,
    /// Always as sub/superscripts
    SubSup,
}

/// One element inside a [`MathNode::Fenced`] group's content list.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum FencedItem {
    /// A normal content node.
    Element(MathNode),
    /// A `\middle` separator with the given delimiter string.
    Middle(#[cfg_attr(feature = "serde", serde(deserialize_with = "serde_limits::string"))] String),
}

/// A named math operator together with its limit-placement behavior.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct OperatorAttr {
    /// Operator name as it appears in the formula (e.g. `"sin"`, `"lim"`).
    #[cfg_attr(feature = "serde", serde(deserialize_with = "serde_limits::string"))]
    pub name: String,
    /// How limits attach to this operator.
    pub limit_style: LimitStyle,
}

impl OperatorAttr {
    /// Construct an operator name with its limit placement.
    #[must_use]
    pub fn new(name: impl Into<String>, limit_style: LimitStyle) -> Self {
        Self {
            name: name.into(),
            limit_style,
        }
    }
}

/// Source form of a structured operator-name expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum OperatorNameForm {
    /// An unstarred operator name. Its scripts stay at the side.
    Unstarred,
    /// A starred operator name with its effective placement.
    Starred(LimitStyle),
}

impl OperatorNameForm {
    /// Return the effective placement used by renderers and writers.
    #[inline]
    pub const fn limit_style(self) -> LimitStyle {
        match self {
            Self::Unstarred => LimitStyle::SubSup,
            Self::Starred(style) => style,
        }
    }

    /// Return whether this form came from a starred operator name.
    #[inline]
    pub const fn is_starred(self) -> bool {
        matches!(self, Self::Starred(_))
    }
}

/// Exact rational number for spacing (avoids floating-point imprecision).
/// Stored in lowest terms with a positive denominator: build it with
/// [`Rational::new`] or [`Rational::checked_new`], and read it with
/// [`Rational::num`] and [`Rational::den`]. Deserialization rejects a zero
/// denominator and reduces the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "RationalWire"))]
pub struct Rational {
    /// Signed numerator.
    pub(crate) num: i32,
    /// Strictly positive denominator.
    pub(crate) den: u32,
}

/// The serialized fields of a [`Rational`], checked before they become one.
#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct RationalWire {
    num: i32,
    den: u32,
}

#[cfg(feature = "serde")]
impl TryFrom<RationalWire> for Rational {
    type Error = &'static str;

    fn try_from(wire: RationalWire) -> Result<Self, Self::Error> {
        Self::checked_new(wire.num, wire.den).ok_or("rational denominator must be positive")
    }
}

/// Greatest common divisor (Euclidean algorithm).
const fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a
}

impl Rational {
    /// Creates a rational reduced to lowest terms.
    ///
    /// # Panics
    /// Panics if `den` is zero.
    #[must_use]
    pub fn new(num: i32, den: u32) -> Self {
        assert!(den > 0, "Rational denominator must be non-zero");
        if num == 0 {
            return Self { num: 0, den: 1 };
        }
        let g = gcd(num.unsigned_abs(), den);
        let reduced_abs = num.unsigned_abs() / g;
        // Negate via i64 to handle the i32::MIN edge case safely.
        let reduced_num = if num >= 0 {
            reduced_abs as i32
        } else {
            (-(reduced_abs as i64)) as i32
        };
        Self {
            num: reduced_num,
            den: den / g,
        }
    }

    /// Creates a rational reduced to lowest terms, or `None` if `den` is
    /// zero.
    #[must_use]
    pub fn checked_new(num: i32, den: u32) -> Option<Self> {
        (den > 0).then(|| Self::new(num, den))
    }

    /// The signed numerator, in lowest terms.
    #[must_use]
    pub const fn num(self) -> i32 {
        self.num
    }

    /// The positive denominator, in lowest terms.
    #[must_use]
    pub const fn den(self) -> u32 {
        self.den
    }

    /// The rational `0/1`.
    #[must_use]
    pub fn zero() -> Self {
        Self { num: 0, den: 1 }
    }

    /// The rational `1/1`.
    #[must_use]
    pub fn one() -> Self {
        Self { num: 1, den: 1 }
    }

    /// Converts to an `f64` (`num / den`).
    #[must_use]
    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

impl MathExpr {
    /// Creates an expression from nodes with the given display mode.
    #[must_use]
    pub fn new(nodes: Vec<MathNode>, display: DisplayStyle) -> Self {
        Self {
            nodes,
            display,
            meta: ExprMeta::default(),
        }
    }

    /// Creates an inline expression from the given nodes.
    #[must_use]
    pub fn inline(nodes: Vec<MathNode>) -> Self {
        Self {
            nodes,
            display: DisplayStyle::Inline,
            meta: ExprMeta::default(),
        }
    }

    /// Creates a block (display) expression from the given nodes.
    #[must_use]
    pub fn block(nodes: Vec<MathNode>) -> Self {
        Self {
            nodes,
            display: DisplayStyle::Block,
            meta: ExprMeta::default(),
        }
    }

    /// Take the top-level nodes. `MathExpr` implements `Drop` (it drops
    /// deep trees without deep recursion), so a field cannot be moved out
    /// of it by a pattern or a field access.
    #[must_use]
    pub fn into_nodes(mut self) -> Vec<MathNode> {
        std::mem::take(&mut self.nodes)
    }
}

/// Scale factors, in thousandths of the normal size, of the text-size
/// declarations stored in [`MathNode::SizeSwitch`] /
/// [`compact::CompactNode::SizeScale`], indexed `\tiny` (0) … `\Huge` (9).
pub(crate) const SIZE_SCALE_PER_MILLE: [u16; 10] =
    [500, 700, 800, 900, 1000, 1200, 1440, 1728, 2074, 2488];

/// The size declaration closest to `scale` (a multiple of the normal size)
/// and whether it matches within 1%. `None` for a non-positive or non-finite
/// scale.
pub(crate) fn nearest_size_scale(scale: f64) -> Option<(u8, bool)> {
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let log = scale.ln();
    let (index, per_mille) = SIZE_SCALE_PER_MILLE
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = (f64::from(**a) / 1000.0).ln() - log;
            let db = (f64::from(**b) / 1000.0).ln() - log;
            da.abs().total_cmp(&db.abs())
        })?;
    let exact = (f64::from(*per_mille) / 1000.0 / scale - 1.0).abs() <= 0.01;
    Some((index as u8, exact))
}

/// Whether any node of a heap tree has attributes, as deep as trees are
/// written. (No deeper one is.)
#[cfg(feature = "render")]
pub(crate) fn has_attributes(expr: &MathExpr) -> bool {
    struct Finder {
        found: bool,
        depth: usize,
    }
    impl visit::trusted::Visitor for Finder {
        fn visit_node(&mut self, node: &MathNode) {
            if matches!(node, MathNode::Attributed { .. }) {
                self.found = true;
            }
            if !self.found && self.depth <= MAX_AST_DEPTH {
                self.depth += 1;
                visit::trusted::walk_node(self, node);
                self.depth -= 1;
            }
        }
    }
    let mut finder = Finder {
        found: false,
        depth: 0,
    };
    visit::trusted::Visitor::visit_expr(&mut finder, expr);
    finder.found
}

impl Drop for MathExpr {
    /// Drops a tree of any depth with bounded recursion (see
    /// [`MathNode::drop_iteratively`]).
    fn drop(&mut self) {
        if !self.nodes.is_empty() {
            detach_deep_subtrees(&mut self.nodes);
        }
    }
}

impl MathNode {
    /// Drop a tree of any depth with bounded recursion. A `MathNode` dropped
    /// the ordinary way recurses once per level and can overflow the stack
    /// for a tree deeper than a few thousand levels (see the type's
    /// documentation); a [`MathExpr`] drops its nodes this way.
    pub fn drop_iteratively(mut self) {
        detach_deep_subtrees(std::slice::from_mut(&mut self));
    }
}

/// Levels a node's own drop glue may recurse through: below a [`MathExpr`]
/// or a node dropped with [`MathNode::drop_iteratively`], subtrees deeper
/// than this are detached and dropped from an explicit stack.
const DROP_DEPTH: u32 = 24;

/// Bound the depth of `nodes` to [`DROP_DEPTH`] by moving every deeper
/// subtree out, and drop the subtrees moved out the same way. Shallow trees
/// (all that readers build) are only walked, then dropped as usual.
fn detach_deep_subtrees(nodes: &mut [MathNode]) {
    let mut deep = Vec::new();
    for node in nodes.iter_mut() {
        detach_below(node, 0, &mut deep);
    }
    while let Some(mut node) = deep.pop() {
        detach_below(&mut node, 0, &mut deep);
    }
}

/// Move the subtrees of `node` that start [`DROP_DEPTH`] levels below the
/// node at `depth` onto `deep`. Recurses at most [`DROP_DEPTH`] levels.
fn detach_below(node: &mut MathNode, depth: u32, deep: &mut Vec<MathNode>) {
    let mut each = |child: &mut MathNode| {
        if child.is_leaf() {
        } else if depth + 1 >= DROP_DEPTH {
            deep.push(std::mem::replace(child, MathNode::LineBreak));
        } else {
            detach_below(child, depth + 1, deep);
        }
    };
    match node {
        MathNode::Number(_)
        | MathNode::Identifier(_)
        | MathNode::Operator(_)
        | MathNode::Symbol(..)
        | MathNode::Text(..)
        | MathNode::Space(_)
        | MathNode::ExplicitSpace { .. }
        | MathNode::Rule { .. }
        | MathNode::StyleSwitch(_)
        | MathNode::SizeSwitch(_)
        | MathNode::LineBreak => {},
        MathNode::Row(nodes) | MathNode::Styled(_, nodes) => nodes.iter_mut().for_each(each),
        MathNode::UndefinedCommand { arguments, .. } => {
            arguments.iter_mut().flatten().for_each(each)
        },
        MathNode::Fenced { content, .. } => {
            for item in content {
                if let FencedItem::Element(node) = item {
                    each(node);
                }
            }
        },
        MathNode::Array { rows, .. }
        | MathNode::Matrix { rows, .. }
        | MathNode::NativeArray { rows, .. } => rows.iter_mut().flatten().flatten().for_each(each),
        MathNode::Subscript { base, sub: other }
        | MathNode::Superscript { base, sup: other }
        | MathNode::Overscript {
            base, over: other, ..
        }
        | MathNode::Underscript {
            base, under: other, ..
        }
        | MathNode::Fraction {
            num: base,
            den: other,
            ..
        }
        | MathNode::Root {
            index: base,
            radicand: other,
        } => {
            each(base);
            each(other);
        },
        MathNode::SubSup { base, sub, sup }
        | MathNode::UnderOver {
            base,
            under: sub,
            over: sup,
            ..
        } => {
            each(base);
            each(sub);
            each(sup);
        },
        MathNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            each(base);
            if let Some(node) = pre_sub.as_deref_mut() {
                each(node);
            }
            if let Some(node) = pre_sup.as_deref_mut() {
                each(node);
            }
        },
        MathNode::Nary { sub, sup, body, .. } => {
            if let Some(node) = sub.as_deref_mut() {
                each(node);
            }
            if let Some(node) = sup.as_deref_mut() {
                each(node);
            }
            each(body);
        },
        MathNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            each(display);
            each(text);
            each(script);
            each(script_script);
        },
        MathNode::Attributed { content, .. }
        | MathNode::Sqrt(content)
        | MathNode::Accent { base: content, .. }
        | MathNode::AlignedCell { content, .. }
        | MathNode::SpannedCell { content, .. }
        | MathNode::Phantom(content, _)
        | MathNode::Boxed { content, .. }
        | MathNode::Actuarial { content, .. }
        | MathNode::Reflect { content, .. }
        | MathNode::Cancel { content, .. }
        | MathNode::Scaled { content, .. }
        | MathNode::RaiseBox { content, .. }
        | MathNode::Color { content, .. }
        | MathNode::StructuredOperator { content, .. }
        | MathNode::MathAtom { content, .. } => each(content),
    }
}

impl MathNode {
    /// Whether the node holds no other node.
    #[inline]
    fn is_leaf(&self) -> bool {
        matches!(
            self,
            MathNode::Number(_)
                | MathNode::Identifier(_)
                | MathNode::Operator(_)
                | MathNode::Symbol(..)
                | MathNode::Text(..)
                | MathNode::Space(_)
                | MathNode::ExplicitSpace { .. }
                | MathNode::Rule { .. }
                | MathNode::StyleSwitch(_)
                | MathNode::SizeSwitch(_)
                | MathNode::LineBreak
        )
    }
}

/// Maximum allowed AST nesting depth for safe recursive traversal.
pub const MAX_AST_DEPTH: usize = 128;

/// Validate the nesting depth and the logical grid size of spanning tables.
/// Call before any recursive AST traversal (writing, rendering, normalization)
/// to prevent stack overflow on maliciously deep or programmatically-constructed trees.
pub fn validate_ast_depth(expr: &MathExpr) -> crate::error::Result<()> {
    validate_ast_depth_with(expr, MAX_AST_DEPTH)
}

/// Validate a heap AST against a caller's depth limit.
///
/// The effective limit is clamped to [`MAX_AST_DEPTH`], which keeps every
/// recursive writer traversal bounded even when a caller uses
/// a larger configuration value. A root node is at depth zero.
pub fn validate_ast_depth_with(expr: &MathExpr, limit: usize) -> crate::error::Result<()> {
    let limit = limit.min(MAX_AST_DEPTH);
    for node in &expr.nodes {
        check_node_depth(node, 0, limit)?;
    }
    Ok(())
}

/// Validate an application-built arena, including nesting and expanded work.
/// See [`validate_compact_depth_with`] for the graph contract.
pub fn validate_compact_depth(
    arena: &arena::AstArena,
    roots: compact::NodeSpan,
) -> crate::error::Result<()> {
    validate_compact_depth_with(arena, roots, MAX_AST_DEPTH)
}

/// Validate a compact expression before following caller-supplied handles.
///
/// All stored nodes, including obsolete nodes left by edits, must have valid
/// node, string and list handles and be acyclic. An in-range index denotes
/// the local entry even if obtained from another arena. Malformed references
/// and cycles return [`crate::Error::Unsupported`].
///
/// Roots have depth zero. Only reachable nodes count towards `limit` (at
/// most [`MAX_AST_DEPTH`]). Shared subtrees are allowed. Every occurrence,
/// including duplicate roots, counts towards [`crate::error::DEFAULT_MAX_NODES`]
/// and any active [`crate::RequestControl`]. The expanded text budget is the
/// larger of [`crate::error::DEFAULT_MAX_INPUT_BYTES`] and the stored text.
/// These bounds apply before recursive traversal or materialization.
pub fn validate_compact_depth_with(
    arena: &arena::AstArena,
    roots: compact::NodeSpan,
    limit: usize,
) -> crate::Result<()> {
    validate_compact_graph(arena, roots, limit, None).map(|_| ())
}

/// A reader or an internal transformation already established handle validity
/// and bounded expansion. Retain the cheap depth-only pass for these trees.
pub(crate) fn validate_trusted_depth(
    arena: &arena::AstArena,
    roots: compact::NodeSpan,
    limit: usize,
) -> crate::Result<()> {
    arena.check_limits()?;
    let limit = limit.min(MAX_AST_DEPTH);
    let roots = arena
        .try_children(roots)
        .ok_or_else(|| invalid_compact("root span is outside its arena"))?;
    if crate::error::request_controlled() {
        // A controlled request charges each node it visits.
        for &id in roots {
            check_compact_depth_checked(arena, id, 0, limit)?;
        }
        return Ok(());
    }
    for &id in roots {
        uncharged_depth::node(arena, id, 0, limit).map_err(|fault| fault.into_error(limit))?;
    }
    Ok(())
}

/// [`validate_trusted_depth`] for a tree a reader has just built,
/// without charging a controlled request for the walk (the conversion that
/// reads it charges its own depth check). A reader that nests nodes without
/// recursing (`a/b/c`, stacked accents) checks its tree with this, so the
/// tree it returns is no deeper than `limit` and can be walked recursively.
pub(crate) fn validate_read_depth(
    arena: &arena::AstArena,
    roots: compact::NodeSpan,
    limit: usize,
) -> crate::error::Result<()> {
    let limit = limit.min(MAX_AST_DEPTH);
    let roots = arena
        .try_children(roots)
        .ok_or_else(|| invalid_compact("root span is outside its arena"))?;
    for &id in roots {
        uncharged_depth::node(arena, id, 0, limit).map_err(|fault| fault.into_error(limit))?;
    }
    Ok(())
}

/// The depth walk of [`validate_trusted_depth`] where no request control
/// charges its nodes: the same checks in the same order, which fail with a
/// one-byte [`Fault`](uncharged_depth::Fault) that becomes the error only at
/// the top. Each conversion walks its tree twice (as read and as written), and
/// a small error keeps each step of the recursion cheap.
mod uncharged_depth {
    use super::{arena::AstArena, compact::CompactNode, compact::NodeId, compact::NodeSpan};

    /// Why a tree failed, in the order [`super::check_compact_depth_checked`]
    /// finds it.
    #[derive(Clone, Copy)]
    pub(super) enum Fault {
        Deep,
        Missing,
        Foreign,
        Outside,
    }

    impl Fault {
        pub(super) fn into_error(self, limit: usize) -> crate::error::Error {
            match self {
                Fault::Deep => super::depth_error(limit),
                Fault::Missing => super::invalid_compact("missing node reference"),
                Fault::Foreign => super::invalid_compact("node reference belongs to another arena"),
                Fault::Outside => super::invalid_compact("child span is outside its arena"),
            }
        }
    }

    type Walk = Result<(), Fault>;

    /// [`super::check_compact_id`].
    #[inline]
    fn reference(arena: &AstArena, id: NodeId, required: bool) -> Walk {
        if id.is_none() {
            return if required {
                Err(Fault::Missing)
            } else {
                Ok(())
            };
        }
        match arena.try_node(id) {
            Some(_) => Ok(()),
            None => Err(Fault::Foreign),
        }
    }

    /// [`super::check_compact_span_depth`], and with `middles` false
    /// [`super::check_compact_fenced_depth`].
    fn span(arena: &AstArena, span: NodeSpan, depth: usize, limit: usize, middles: bool) -> Walk {
        let children = arena.try_children(span).ok_or(Fault::Outside)?;
        for &id in children {
            reference(arena, id, true)?;
        }
        for &id in children {
            if middles || !matches!(arena.node(id), CompactNode::Middle(_)) {
                node(arena, id, depth, limit)?;
            }
        }
        Ok(())
    }

    /// [`super::check_compact_fixed_depth`].
    #[inline]
    fn fixed(arena: &AstArena, children: &[(NodeId, bool)], depth: usize, limit: usize) -> Walk {
        for &(id, required) in children {
            reference(arena, id, required)?;
        }
        for &(id, _) in children {
            if id.is_some() {
                node(arena, id, depth, limit)?;
            }
        }
        Ok(())
    }

    /// [`super::check_compact_depth_checked`] outside a controlled request.
    pub(super) fn node(arena: &AstArena, id: NodeId, depth: usize, limit: usize) -> Walk {
        if depth > limit {
            return Err(Fault::Deep);
        }
        let node = arena.try_node(id).ok_or(Fault::Foreign)?;
        let child = depth + 1;
        match *node {
            CompactNode::Number(_)
            | CompactNode::Identifier(_)
            | CompactNode::Operator { .. }
            | CompactNode::Symbol(_, _)
            | CompactNode::Text(_, _)
            | CompactNode::Space(_)
            | CompactNode::Newline
            | CompactNode::Middle(_)
            | CompactNode::ColAlign(_)
            | CompactNode::Rule { .. }
            | CompactNode::StyleSwitch(_)
            | CompactNode::SizeScale(_) => Ok(()),
            CompactNode::Row(list)
            | CompactNode::Styled(_, list)
            | CompactNode::UndefinedCommand {
                arguments: list, ..
            }
            | CompactNode::Array { cells: list, .. } => span(arena, list, child, limit, true),
            CompactNode::Fenced { content, .. } => span(arena, content, child, limit, false),
            CompactNode::Subscript { base, sub }
            | CompactNode::Superscript { base, sup: sub }
            | CompactNode::Fraction {
                num: base,
                den: sub,
                ..
            } => fixed(arena, &[(base, true), (sub, true)], child, limit),
            CompactNode::SubSup { base, sub, sup }
            | CompactNode::UnderOver {
                base,
                under: sub,
                over: sup,
                ..
            } => fixed(
                arena,
                &[(base, true), (sub, true), (sup, true)],
                child,
                limit,
            ),
            CompactNode::PreScripts {
                base,
                pre_sub,
                pre_sup,
            } => fixed(
                arena,
                &[(base, true), (pre_sub, false), (pre_sup, false)],
                child,
                limit,
            ),
            CompactNode::Overscript { base, over, .. }
            | CompactNode::Underscript {
                base, under: over, ..
            } => fixed(arena, &[(base, true), (over, true)], child, limit),
            CompactNode::Accent { base, .. }
            | CompactNode::Sqrt(base)
            | CompactNode::Phantom(base, _)
            | CompactNode::Reflect { content: base, .. }
            | CompactNode::Boxed { content: base, .. }
            | CompactNode::Actuarial { content: base, .. }
            | CompactNode::Cancel { content: base, .. }
            | CompactNode::Scaled { content: base, .. }
            | CompactNode::RaiseBox { content: base, .. }
            | CompactNode::Color { content: base, .. }
            | CompactNode::MathAtom { content: base, .. }
            | CompactNode::StructuredOperator { content: base, .. }
            | CompactNode::AlignedCell { content: base, .. }
            | CompactNode::SpannedCell { content: base, .. } => {
                fixed(arena, &[(base, true)], child, limit)
            },
            CompactNode::Root { index, radicand } => {
                fixed(arena, &[(index, true), (radicand, true)], child, limit)
            },
            CompactNode::Nary { sub, sup, body, .. } => fixed(
                arena,
                &[(sub, false), (sup, false), (body, true)],
                child,
                limit,
            ),
            CompactNode::MathChoice {
                display,
                text,
                script,
                script_script,
            } => fixed(
                arena,
                &[
                    (display, true),
                    (text, true),
                    (script, true),
                    (script_script, true),
                ],
                child,
                limit,
            ),
        }
    }
}

fn depth_error(limit: usize) -> crate::error::Error {
    crate::error::Error::LimitExceeded {
        kind: crate::error::LimitKind::Depth,
        limit,
    }
}

/// The direct children of a compact node, in the order the depth validator
/// visits them (fence `Middle` separators and absent optional slots are
/// skipped; array column alignments are not children).
pub(crate) fn compact_children(
    arena: &arena::AstArena,
    node: &compact::CompactNode,
) -> smallvec::SmallVec<[compact::NodeId; 4]> {
    let mut out = smallvec::SmallVec::new();
    for_each_compact_child(arena, node, |id| out.push(id));
    out
}

/// [`compact_children`] without collecting them. The node's lists must be
/// within the arena.
#[inline]
pub(crate) fn for_each_compact_child(
    arena: &arena::AstArena,
    node: &compact::CompactNode,
    mut f: impl FnMut(compact::NodeId),
) {
    use compact::CompactNode;
    let mut push = |id: compact::NodeId| {
        if id.is_some() {
            f(id);
        }
    };
    match *node {
        CompactNode::Number(_)
        | CompactNode::Identifier(_)
        | CompactNode::Operator { .. }
        | CompactNode::Symbol(_, _)
        | CompactNode::Text(_, _)
        | CompactNode::Space(_)
        | CompactNode::Newline
        | CompactNode::Middle(_)
        | CompactNode::ColAlign(_)
        | CompactNode::Rule { .. }
        | CompactNode::StyleSwitch(_)
        | CompactNode::SizeScale(_) => {},
        CompactNode::Row(span)
        | CompactNode::Styled(_, span)
        | CompactNode::UndefinedCommand {
            arguments: span, ..
        } => {
            arena.children(span).iter().for_each(|&id| push(id));
        },
        CompactNode::Fenced { content, .. } => {
            for &id in arena.children(content) {
                if !matches!(*arena.node(id), CompactNode::Middle(_)) {
                    push(id);
                }
            }
        },
        CompactNode::Array { cells, .. } => {
            arena.children(cells).iter().for_each(|&id| push(id));
        },
        CompactNode::Subscript { base, sub } => [base, sub].into_iter().for_each(push),
        CompactNode::Superscript { base, sup } => [base, sup].into_iter().for_each(push),
        CompactNode::SubSup { base, sub, sup } => [base, sub, sup].into_iter().for_each(push),
        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => [base, pre_sub, pre_sup].into_iter().for_each(push),
        CompactNode::Overscript { base, over, .. } => [base, over].into_iter().for_each(push),
        CompactNode::Underscript { base, under, .. } => [base, under].into_iter().for_each(push),
        CompactNode::UnderOver {
            base, under, over, ..
        } => [base, under, over].into_iter().for_each(push),
        CompactNode::Fraction { num, den, .. } => [num, den].into_iter().for_each(push),
        CompactNode::Sqrt(inner) => push(inner),
        CompactNode::Root { index, radicand } => [index, radicand].into_iter().for_each(push),
        CompactNode::Nary { sub, sup, body, .. } => [sub, sup, body].into_iter().for_each(push),
        CompactNode::Accent { base, .. } => push(base),
        CompactNode::Phantom(inner, _)
        | CompactNode::Boxed { content: inner, .. }
        | CompactNode::Actuarial { content: inner, .. } => push(inner),
        CompactNode::Reflect { content: inner, .. } => push(inner),
        CompactNode::Cancel { content, .. }
        | CompactNode::Scaled { content, .. }
        | CompactNode::RaiseBox { content, .. }
        | CompactNode::Color { content, .. }
        | CompactNode::MathAtom { content, .. }
        | CompactNode::StructuredOperator { content, .. }
        | CompactNode::AlignedCell { content, .. }
        | CompactNode::SpannedCell { content, .. } => push(content),
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => [display, text, script, script_script]
            .into_iter()
            .for_each(push),
    }
}

// The expansion of one occurrence. Saturation is enough even for a DAG
// representing more nodes than fit in a machine word.
#[derive(Clone, Copy, Debug, Default)]
struct Expansion {
    height: u32,
    nodes: u32,
    bytes: u64,
}

impl Expansion {
    #[inline]
    fn add(&mut self, other: Self, edge: u32) {
        self.height = self.height.max(other.height.saturating_add(edge));
        self.nodes = self.nodes.saturating_add(other.nodes);
        self.bytes = self.bytes.saturating_add(other.bytes);
    }
}

/// What one pass over every stored node of an arena found.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ArenaFacts {
    /// `node_count()` when checked: an append adds nodes the pass did not see.
    stored: usize,
    /// The stored size: one unit per node, per fence separator and alignment
    /// descriptor in a list, and per child handle; the stored text bytes
    /// (each node's own text once); the height of the deepest stored node.
    capacity: Expansion,
    /// Whether some stored node, live or dead, has two parent handles.
    multi_parent: bool,
}

/// The expansion of one root list.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RootFacts {
    roots: compact::NodeSpan,
    expanded: Expansion,
    /// Whether the roots' expansion reaches a stored node twice.
    shared: bool,
}

/// Per-arena memo of the last successful graph check. Every edit that can
/// change an existing handle clears it, and an append changes
/// `node_count()`, so a stale entry is never used.
#[derive(Clone, Debug, Default)]
pub(crate) struct GraphCache(std::sync::OnceLock<Memo>);

#[derive(Clone, Debug)]
struct Memo {
    arena: ArenaFacts,
    /// Set with the arena facts by a graph check, or later after a check of
    /// one node's subtree filled them.
    roots: std::sync::OnceLock<RootFacts>,
}

impl GraphCache {
    #[inline]
    pub(crate) fn clear(&mut self) {
        if self.0.get().is_some() {
            *self = Self::default();
        }
    }

    /// The memo, if it describes the arena as it is.
    fn get(&self, arena: &arena::AstArena) -> Option<&Memo> {
        self.0
            .get()
            .filter(|memo| memo.arena.stored == arena.node_count())
    }

    fn set(&self, arena: ArenaFacts, roots: Option<RootFacts>) {
        if let Err(memo) = self.0.set(Memo {
            arena,
            roots: roots.map(std::sync::OnceLock::from).unwrap_or_default(),
        }) && let (Some(old), Some(roots)) = (self.0.get(), memo.roots.into_inner())
            && old.arena.stored == arena.stored
        {
            let _ = old.roots.set(roots);
        }
    }
}

/// A shared graph may expand to `DEFAULT_MAX_NODES` (or a smaller
/// `Config::max_nodes`) or to its stored size, whichever is larger. A tree
/// never expands past its stored size, so this only limits sharing.
fn check_expansion(
    expanded: Expansion,
    capacity: Expansion,
    depth: usize,
    nodes: Option<usize>,
) -> crate::Result<()> {
    let depth = depth.min(MAX_AST_DEPTH);
    if expanded.height as usize > depth {
        return Err(depth_error(depth));
    }
    let limit = nodes
        .unwrap_or(usize::MAX)
        .min(crate::error::DEFAULT_MAX_NODES)
        .max(capacity.nodes as usize);
    if expanded.nodes as usize > limit || expanded.nodes == u32::MAX {
        return Err(crate::Error::LimitExceeded {
            kind: crate::LimitKind::Nodes,
            limit,
        });
    }
    let limit = (crate::error::DEFAULT_MAX_INPUT_BYTES as u64).max(capacity.bytes);
    if expanded.bytes > limit {
        return Err(crate::Error::InputTooLarge {
            size: usize::try_from(expanded.bytes).unwrap_or(usize::MAX),
            limit: usize::try_from(limit).unwrap_or(usize::MAX),
        });
    }
    Ok(())
}

/// What a pass over `stored` nodes costs a request: a quarter unit per node.
/// The pass does little per node, so a tree costs a consumer that checks it
/// about what the recursive depth walk before it used to.
fn scan_charge(stored: usize) -> usize {
    stored / 4
}

/// What a whole pass charges before [`charge_expansion`]: the larger of the
/// scan of the stored nodes and a consumer's walk of a tree.
fn check_charge(stored: usize, expanded: Expansion, capacity: Expansion) -> usize {
    scan_charge(stored).max(scan_charge(expanded.nodes.min(capacity.nodes) as usize))
}

/// Charge the occurrences a consumer will visit beyond the stored size: zero
/// for a tree, and for a node shared only as a leaf (table padding).
fn charge_expansion(expanded: Expansion, capacity: Expansion) -> crate::Result<()> {
    crate::error::request_checkpoint(
        (expanded.nodes as usize).saturating_sub(capacity.nodes as usize),
    )
}

/// Keep the original capacity for mutable walks. Appending copies or
/// changing links during a walk must not increase its expansion limits.
pub(crate) struct CheckedGraph {
    pub(crate) shared: bool,
    capacity: Expansion,
}

/// The boundary for an application-built expression (see
/// [`validate_compact_depth_with`]). Every stored node, live or dead, must
/// have valid handles and the graph must be acyclic. The roots' expansion
/// must lie within `depth` and the limits of [`check_expansion`]. Returns
/// whether the roots share a stored node, which a rewrite must copy first
/// (see [`normalize::tree_for_rewrite`]).
///
/// A check is one pass over the stored nodes. It charges an active
/// [`crate::RequestControl`] a quarter unit per stored node or per
/// occurrence the roots expand to, whichever are more, plus one unit per
/// occurrence beyond the stored size (only sharing makes those). Checking an
/// unchanged arena and root list again charges only the latter.
pub(crate) fn validate_compact_graph(
    arena: &arena::AstArena,
    roots: compact::NodeSpan,
    depth: usize,
    nodes: Option<usize>,
) -> crate::Result<CheckedGraph> {
    arena.check_limits()?;
    let ids = arena
        .try_children(roots)
        .ok_or_else(|| invalid_compact("root span is outside its arena"))?;
    if let Some(memo) = arena.checked.get(arena)
        && let Some(root) = memo.roots.get()
        && root.roots == roots
    {
        check_expansion(root.expanded, memo.arena.capacity, depth, nodes)?;
        // The pass is free now, but a request is charged as if it ran: the
        // same tree costs the same on every route, cached or not.
        crate::error::request_checkpoint(check_charge(
            memo.arena.stored,
            root.expanded,
            memo.arena.capacity,
        ))?;
        charge_expansion(root.expanded, memo.arena.capacity)?;
        return Ok(CheckedGraph {
            shared: root.shared,
            capacity: memo.arena.capacity,
        });
    }
    let (facts, root) = check_compact_graph(arena, roots, ids, depth, nodes)?;
    arena.checked.set(facts, Some(root));
    Ok(CheckedGraph {
        shared: root.shared,
        capacity: facts.capacity,
    })
}

/// [`validate_compact_graph`] without the memo.
fn check_compact_graph(
    arena: &arena::AstArena,
    roots: compact::NodeSpan,
    ids: &[compact::NodeId],
    depth: usize,
    nodes: Option<usize>,
) -> crate::Result<(ArenaFacts, RootFacts)> {
    let mut scan = scan_compact_graph(arena)?;
    let mut expanded = Expansion::default();
    let mut repeats = scan.facts.multi_parent;
    for &id in ids {
        check_compact_id(arena, id, true)?;
        expanded.add(scan.slots[id.index()].size, 0);
        // A root listed twice, or also some node's child.
        repeats |= std::mem::replace(&mut scan.slots[id.index()].parent, true);
    }
    check_expansion(expanded, scan.facts.capacity, depth, nodes)?;
    // The pass and a consumer's walk of a tree: the larger of the two, of
    // which the scan has charged its part already. Then real sharing.
    let capacity = scan.facts.capacity;
    let tree = scan_charge(expanded.nodes.min(capacity.nodes) as usize);
    crate::error::request_checkpoint(tree.saturating_sub(scan_charge(scan.facts.stored)))?;
    charge_expansion(expanded, capacity)?;
    let shared = repeats && reachable_shared(arena, ids);
    Ok((
        scan.facts,
        RootFacts {
            roots,
            expanded,
            shared,
        },
    ))
}

/// Every tree a reader returns must pass the check for application-built
/// trees, so that writing it through a public compact API never fails where
/// the conversion route succeeds. Debug builds (tests and fuzzing) check this
/// for every parse; it neither charges a request nor fills the memo.
#[cfg(debug_assertions)]
pub(crate) fn debug_assert_public_check_accepts(
    arena: &arena::AstArena,
    roots: compact::NodeSpan,
    depth: usize,
) {
    let result = crate::error::unmetered(|| {
        let ids = arena
            .try_children(roots)
            .ok_or_else(|| invalid_compact("root span is outside its arena"))?;
        check_compact_graph(arena, roots, ids, depth, None)
    });
    debug_assert!(
        result.is_ok(),
        "the public check rejects reader output: {:?}",
        result.err()
    );
}

/// Whether the expansion of checked `roots` reaches a stored node twice.
/// Only called when the pass found a node with two parents, perhaps dead.
fn reachable_shared(arena: &arena::AstArena, roots: &[compact::NodeId]) -> bool {
    let mut seen = vec![false; arena.node_count()];
    let mut pending: Vec<compact::NodeId> = roots.to_vec();
    while let Some(id) = pending.pop() {
        if std::mem::replace(&mut seen[id.index()], true) {
            return true;
        }
        for_each_compact_child(arena, arena.node(id), |child| pending.push(child));
    }
    false
}

/// The boundary for an operation on one node of an application-built arena:
/// the same arena check as [`validate_compact_graph`], with the subtree at
/// `id` as the root. Returns whether the subtree reaches a stored node twice.
pub(crate) fn validate_compact_node(
    arena: &arena::AstArena,
    id: compact::NodeId,
) -> crate::Result<CheckedGraph> {
    arena.check_limits()?;
    check_compact_id(arena, id, true)?;
    let facts = match arena.checked.get(arena) {
        Some(memo) => memo.arena,
        None => {
            let scan = scan_compact_graph(arena)?;
            arena.checked.set(scan.facts, None);
            scan.facts
        },
    };
    // Without a node of two parents every subtree is a tree, so its size is
    // within the stored size and its height within the deepest node's.
    if !facts.multi_parent && facts.capacity.height as usize <= MAX_AST_DEPTH {
        return Ok(CheckedGraph {
            shared: false,
            capacity: facts.capacity,
        });
    }
    let (expanded, shared) = subtree_expansion(arena, id);
    check_expansion(expanded, facts.capacity, MAX_AST_DEPTH, None)?;
    charge_expansion(expanded, facts.capacity)?;
    Ok(CheckedGraph {
        shared,
        capacity: facts.capacity,
    })
}

/// The expansion of a subtree of a checked arena, and whether it reaches a
/// stored node twice. Postorder over the stored subgraph.
fn subtree_expansion(arena: &arena::AstArena, id: compact::NodeId) -> (Expansion, bool) {
    let mut sizes = std::collections::HashMap::<compact::NodeId, Expansion>::new();
    let mut shared = false;
    let mut pending = vec![(id, false)];
    while let Some((next, done)) = pending.pop() {
        let node = arena.node(next);
        if done {
            let mut budget = usize::MAX;
            let mut size =
                check_compact_node_data(arena, node, &mut budget, |_| {}).unwrap_or_default();
            for_each_compact_child(arena, node, |child| size.add(sizes[&child], 1));
            sizes.insert(next, size);
        } else if sizes.contains_key(&next) {
            shared = true;
        } else {
            // A node reached twice before it is finished is shared too.
            pending.push((next, true));
            for_each_compact_child(arena, node, |child| pending.push((child, false)));
        }
    }
    (sizes[&id], shared)
}

/// The arena facts and each stored node's expansion.
struct Scan {
    facts: ArenaFacts,
    slots: Vec<Slot>,
}

/// What the pass knows of one stored node.
#[derive(Clone, Copy, Default)]
struct Slot {
    /// Its expansion.
    size: Expansion,
    /// Whether some node has a handle to it.
    parent: bool,
}

/// One pass over every stored node: valid handles, no cycle, and each
/// node's expansion. Arenas built bottom-up (every reader, and most
/// application code) store each child before its parent, which a single
/// forward pass checks. Others fall back to a depth-first search.
fn scan_compact_graph(arena: &arena::AstArena) -> crate::Result<Scan> {
    let count = arena.node_count();
    crate::error::request_checkpoint(scan_charge(count))?;
    // Overlapping spans can describe quadratically many edges in little
    // storage. Bound even the work to validate unreachable nodes.
    let mut edges = arena
        .children_count()
        .saturating_add(crate::error::DEFAULT_MAX_NODES);
    let mut scan = Scan {
        facts: ArenaFacts {
            stored: count,
            capacity: Expansion::default(),
            multi_parent: false,
        },
        slots: Vec::with_capacity(count),
    };
    for raw in 0..count {
        if raw % 4096 == 4095 {
            crate::error::request_checkpoint(0)?;
        }
        let node = arena.node(compact::NodeId::new(raw as u32));
        // Separate scalars, not an `Expansion`: the closure keeps them in
        // memory, and one wide load of narrow stores would stall.
        let (mut height, mut nodes, mut bytes) = (0_u32, 0_u32, 0_u64);
        let mut handles = 0_u32;
        let mut ordered = true;
        let (slots, facts) = (&mut scan.slots, &mut scan.facts);
        let own = check_compact_node_data(arena, node, &mut edges, |child| {
            let index = child.index();
            if index >= raw {
                ordered = false;
            } else {
                let child = slots[index].size;
                height = height.max(child.height.saturating_add(1));
                nodes = nodes.saturating_add(child.nodes);
                bytes = bytes.saturating_add(child.bytes);
                handles = handles.saturating_add(1);
                facts.multi_parent |= std::mem::replace(&mut slots[index].parent, true);
            }
        })?;
        let size = Expansion {
            height,
            nodes: nodes.saturating_add(own.nodes),
            bytes: bytes.saturating_add(own.bytes),
        };
        let handles = handles.saturating_add(own.nodes);
        if !ordered {
            return scan_unordered(arena, edges);
        }
        let capacity = &mut scan.facts.capacity;
        capacity.nodes = capacity.nodes.saturating_add(handles);
        capacity.bytes = capacity.bytes.saturating_add(own.bytes);
        capacity.height = capacity.height.max(size.height);
        scan.slots.push(Slot {
            size,
            parent: false,
        });
    }
    Ok(scan)
}

/// [`scan_compact_graph`] for an arena that stores some parent before its
/// child: an iterative depth-first search from every stored node.
fn scan_unordered(arena: &arena::AstArena, mut edges: usize) -> crate::Result<Scan> {
    struct Frame {
        id: compact::NodeId,
        children: smallvec::SmallVec<[compact::NodeId; 4]>,
        next: usize,
        size: Expansion,
    }

    let count = arena.node_count();
    let mut scan = Scan {
        facts: ArenaFacts {
            stored: count,
            capacity: Expansion::default(),
            multi_parent: false,
        },
        slots: vec![Slot::default(); count],
    };
    let mut entered = 0_usize;
    let mut enter = |id: compact::NodeId, scan: &mut Scan| -> crate::Result<Frame> {
        entered += 1;
        if entered.is_multiple_of(4096) {
            crate::error::request_checkpoint(0)?;
        }
        let node = arena.node(id);
        let mut children = smallvec::SmallVec::<[compact::NodeId; 4]>::new();
        let own = check_compact_node_data(arena, node, &mut edges, |id| children.push(id))?;
        let capacity = &mut scan.facts.capacity;
        capacity.nodes = capacity
            .nodes
            .saturating_add(own.nodes)
            .saturating_add(children.len() as u32);
        capacity.bytes = capacity.bytes.saturating_add(own.bytes);
        for child in &children {
            scan.facts.multi_parent |=
                std::mem::replace(&mut scan.slots[child.index()].parent, true);
        }
        Ok(Frame {
            id,
            children,
            next: 0,
            size: own,
        })
    };
    // 0: not entered, 1: on the stack, 2: finished.
    let mut state = vec![0_u8; count];
    let mut stack: Vec<Frame> = Vec::new();
    for raw in 0..count {
        let start = compact::NodeId::new(raw as u32);
        if state[raw] != 0 {
            continue;
        }
        state[raw] = 1;
        stack.push(enter(start, &mut scan)?);
        while let Some(frame) = stack.last_mut() {
            if let Some(&child) = frame.children.get(frame.next) {
                frame.next += 1;
                match state[child.index()] {
                    0 => {
                        state[child.index()] = 1;
                        stack.push(enter(child, &mut scan)?);
                    },
                    1 => return Err(invalid_compact("cyclic node reference")),
                    _ => {},
                }
            } else if let Some(frame) = stack.pop() {
                let mut size = frame.size;
                for child in &frame.children {
                    size.add(scan.slots[child.index()].size, 1);
                }
                let capacity = &mut scan.facts.capacity;
                capacity.height = capacity.height.max(size.height);
                scan.slots[frame.id.index()].size = size;
                state[frame.id.index()] = 2;
            }
        }
    }
    Ok(scan)
}

fn invalid_compact(message: &str) -> crate::error::Error {
    crate::error::Error::Unsupported(format!("invalid compact AST: {message}"))
}

fn check_compact_id(
    arena: &arena::AstArena,
    id: compact::NodeId,
    required: bool,
) -> crate::error::Result<()> {
    if id.is_none() {
        return if required {
            Err(invalid_compact("missing node reference"))
        } else {
            Ok(())
        };
    }
    arena
        .try_node(id)
        .map(|_| ())
        .ok_or_else(|| invalid_compact("node reference belongs to another arena"))
}

/// Text owned by one node. A fence's separators are counted separately.
#[inline]
fn compact_text_bytes(arena: &arena::AstArena, node: &compact::CompactNode) -> crate::Result<u64> {
    use compact::CompactNode;
    let mut bytes = 0_u64;
    let mut string = |id| -> crate::Result<()> {
        let text = arena
            .try_str_val(id)
            .ok_or_else(|| invalid_compact("string reference belongs to another arena"))?;
        bytes = bytes.saturating_add(text.len() as u64);
        Ok(())
    };
    match *node {
        CompactNode::Number(text) | CompactNode::Identifier(text) | CompactNode::Middle(text) => {
            string(text)?
        },
        CompactNode::Operator { name, .. }
        | CompactNode::Symbol(_, name)
        | CompactNode::Text(_, name) => string(name)?,
        CompactNode::Fenced { open, close, .. } => {
            string(open)?;
            string(close)?;
        },
        CompactNode::UndefinedCommand { name, .. } => string(name)?,
        CompactNode::SpannedCell {
            left_boundaries,
            right_boundaries,
            ..
        } => {
            string(left_boundaries)?;
            string(right_boundaries)?;
        },
        CompactNode::Boxed {
            bg_color,
            border_color,
            ..
        } => {
            string(bg_color)?;
            string(border_color)?;
        },
        CompactNode::Color { color, .. } => string(color)?,
        _ => {},
    }
    Ok(bytes)
}

fn check_compact_node_data(
    arena: &arena::AstArena,
    node: &compact::CompactNode,
    edges: &mut usize,
    mut child: impl FnMut(compact::NodeId),
) -> crate::Result<Expansion> {
    use compact::CompactNode;
    let mut size = Expansion {
        nodes: 1,
        bytes: compact_text_bytes(arena, node)?,
        ..Expansion::default()
    };
    let mut list = |span| -> crate::Result<&[compact::NodeId]> {
        let ids = arena
            .try_children(span)
            .ok_or_else(|| invalid_compact("child span is outside its arena"))?;
        *edges = edges
            .checked_sub(ids.len())
            .ok_or(crate::Error::LimitExceeded {
                kind: crate::LimitKind::Nodes,
                limit: crate::error::DEFAULT_MAX_NODES,
            })?;
        for &id in ids {
            check_compact_id(arena, id, true)?;
        }
        Ok(ids)
    };
    match *node {
        CompactNode::Fenced { content, .. } => {
            for &id in list(content)? {
                let separator = arena.node(id);
                if matches!(separator, CompactNode::Middle(_)) {
                    size.bytes = size
                        .bytes
                        .saturating_add(compact_text_bytes(arena, separator)?);
                    size.nodes = size.nodes.saturating_add(1);
                } else {
                    child(id);
                }
            }
        },
        CompactNode::Row(span)
        | CompactNode::Styled(_, span)
        | CompactNode::UndefinedCommand {
            arguments: span, ..
        } => {
            list(span)?.iter().for_each(|&id| child(id));
        },
        CompactNode::Array {
            col_aligns, cells, ..
        } => {
            for &id in list(col_aligns)? {
                if !matches!(arena.node(id), CompactNode::ColAlign(_)) {
                    return Err(invalid_compact(
                        "array alignment is not a column descriptor",
                    ));
                }
                size.nodes = size.nodes.saturating_add(1);
            }
            // Missing rectangular slots are no nodes: a reader stores a
            // ragged or spanning row as it is, and every consumer pads it.
            list(cells)?.iter().for_each(|&id| child(id));
        },
        _ => {},
    }

    let mut handle = |id: compact::NodeId, required: bool| -> crate::Result<()> {
        check_compact_id(arena, id, required)?;
        if id.is_some() {
            child(id);
        }
        Ok(())
    };
    match *node {
        CompactNode::Subscript { base, sub }
        | CompactNode::Superscript { base, sup: sub }
        | CompactNode::Fraction {
            num: base,
            den: sub,
            ..
        } => {
            handle(base, true)?;
            handle(sub, true)?;
        },
        CompactNode::SubSup { base, sub, sup }
        | CompactNode::UnderOver {
            base,
            under: sub,
            over: sup,
            ..
        } => {
            handle(base, true)?;
            handle(sub, true)?;
            handle(sup, true)?;
        },
        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => {
            handle(base, true)?;
            handle(pre_sub, false)?;
            handle(pre_sup, false)?;
        },
        CompactNode::Overscript { base, over, .. }
        | CompactNode::Underscript {
            base, under: over, ..
        } => {
            handle(base, true)?;
            handle(over, true)?;
        },
        CompactNode::Accent { base, .. } => handle(base, true)?,
        CompactNode::Sqrt(inner)
        | CompactNode::Phantom(inner, _)
        | CompactNode::Reflect { content: inner, .. }
        | CompactNode::Actuarial { content: inner, .. }
        | CompactNode::Cancel { content: inner, .. }
        | CompactNode::Scaled { content: inner, .. }
        | CompactNode::RaiseBox { content: inner, .. }
        | CompactNode::Color { content: inner, .. }
        | CompactNode::MathAtom { content: inner, .. }
        | CompactNode::StructuredOperator { content: inner, .. }
        | CompactNode::AlignedCell { content: inner, .. } => handle(inner, true)?,
        CompactNode::Root { index, radicand } => {
            handle(index, true)?;
            handle(radicand, true)?;
        },
        CompactNode::Nary { sub, sup, body, .. } => {
            handle(sub, false)?;
            handle(sup, false)?;
            handle(body, true)?;
        },
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => {
            handle(display, true)?;
            handle(text, true)?;
            handle(script, true)?;
            handle(script_script, true)?;
        },
        CompactNode::Boxed { content, .. } => handle(content, true)?,
        CompactNode::SpannedCell { content, .. } => handle(content, true)?,
        _ => {},
    }
    Ok(size)
}

/// The depth validator checks every immediate reference before descending into
/// a child. It walks arena slices directly so flat rows do not allocate a
/// temporary child list.
fn check_compact_span_depth(
    arena: &arena::AstArena,
    span: compact::NodeSpan,
    depth: usize,
    limit: usize,
) -> crate::error::Result<()> {
    let children = arena
        .try_children(span)
        .ok_or_else(|| invalid_compact("child span is outside its arena"))?;
    for &id in children {
        check_compact_id(arena, id, true)?;
    }
    for &id in children {
        check_compact_depth_checked(arena, id, depth, limit)?;
    }
    Ok(())
}

fn check_compact_fixed_depth(
    arena: &arena::AstArena,
    children: &[(compact::NodeId, bool)],
    depth: usize,
    limit: usize,
) -> crate::error::Result<()> {
    for &(id, required) in children {
        check_compact_id(arena, id, required)?;
    }
    for &(id, _) in children {
        if id.is_some() {
            check_compact_depth_checked(arena, id, depth, limit)?;
        }
    }
    Ok(())
}

fn check_compact_fenced_depth(
    arena: &arena::AstArena,
    span: compact::NodeSpan,
    depth: usize,
    limit: usize,
) -> crate::error::Result<()> {
    let children = arena
        .try_children(span)
        .ok_or_else(|| invalid_compact("child span is outside its arena"))?;
    for &id in children {
        check_compact_id(arena, id, true)?;
    }
    for &id in children {
        if !matches!(arena.node(id), compact::CompactNode::Middle(_)) {
            check_compact_depth_checked(arena, id, depth, limit)?;
        }
    }
    Ok(())
}

fn check_compact_depth_checked(
    arena: &arena::AstArena,
    id: compact::NodeId,
    depth: usize,
    limit: usize,
) -> crate::error::Result<()> {
    crate::error::request_checkpoint(1)?;
    if depth > limit {
        return Err(depth_error(limit));
    }
    let node = arena
        .try_node(id)
        .ok_or_else(|| invalid_compact("node reference belongs to another arena"))?;
    let child_depth = depth + 1;
    use compact::CompactNode;
    match *node {
        CompactNode::Number(_)
        | CompactNode::Identifier(_)
        | CompactNode::Operator { .. }
        | CompactNode::Symbol(_, _)
        | CompactNode::Text(_, _)
        | CompactNode::Space(_)
        | CompactNode::Newline
        | CompactNode::Middle(_)
        | CompactNode::ColAlign(_)
        | CompactNode::Rule { .. }
        | CompactNode::StyleSwitch(_)
        | CompactNode::SizeScale(_) => Ok(()),
        CompactNode::Row(span)
        | CompactNode::Styled(_, span)
        | CompactNode::UndefinedCommand {
            arguments: span, ..
        }
        | CompactNode::Array { cells: span, .. } => {
            check_compact_span_depth(arena, span, child_depth, limit)
        },
        CompactNode::Fenced { content, .. } => {
            check_compact_fenced_depth(arena, content, child_depth, limit)
        },
        CompactNode::Subscript { base, sub }
        | CompactNode::Superscript { base, sup: sub }
        | CompactNode::Fraction {
            num: base,
            den: sub,
            ..
        } => check_compact_fixed_depth(arena, &[(base, true), (sub, true)], child_depth, limit),
        CompactNode::SubSup { base, sub, sup }
        | CompactNode::UnderOver {
            base,
            under: sub,
            over: sup,
            ..
        } => check_compact_fixed_depth(
            arena,
            &[(base, true), (sub, true), (sup, true)],
            child_depth,
            limit,
        ),
        CompactNode::PreScripts {
            base,
            pre_sub,
            pre_sup,
        } => check_compact_fixed_depth(
            arena,
            &[(base, true), (pre_sub, false), (pre_sup, false)],
            child_depth,
            limit,
        ),
        CompactNode::Overscript { base, over, .. }
        | CompactNode::Underscript {
            base, under: over, ..
        } => check_compact_fixed_depth(arena, &[(base, true), (over, true)], child_depth, limit),
        CompactNode::Accent { base, .. }
        | CompactNode::Sqrt(base)
        | CompactNode::Phantom(base, _)
        | CompactNode::Reflect { content: base, .. }
        | CompactNode::Boxed { content: base, .. }
        | CompactNode::Actuarial { content: base, .. }
        | CompactNode::Cancel { content: base, .. }
        | CompactNode::Scaled { content: base, .. }
        | CompactNode::RaiseBox { content: base, .. }
        | CompactNode::Color { content: base, .. }
        | CompactNode::MathAtom { content: base, .. }
        | CompactNode::StructuredOperator { content: base, .. }
        | CompactNode::AlignedCell { content: base, .. }
        | CompactNode::SpannedCell { content: base, .. } => {
            check_compact_fixed_depth(arena, &[(base, true)], child_depth, limit)
        },
        CompactNode::Root { index, radicand } => check_compact_fixed_depth(
            arena,
            &[(index, true), (radicand, true)],
            child_depth,
            limit,
        ),
        CompactNode::Nary { sub, sup, body, .. } => check_compact_fixed_depth(
            arena,
            &[(sub, false), (sup, false), (body, true)],
            child_depth,
            limit,
        ),
        CompactNode::MathChoice {
            display,
            text,
            script,
            script_script,
        } => check_compact_fixed_depth(
            arena,
            &[
                (display, true),
                (text, true),
                (script, true),
                (script_script, true),
            ],
            child_depth,
            limit,
        ),
    }
}

pub(crate) fn check_node_depth(
    node: &MathNode,
    depth: usize,
    limit: usize,
) -> crate::error::Result<()> {
    // Bound call-stack use even when rejecting a deep tree on a small thread.
    let mut pending = smallvec::SmallVec::<[(&MathNode, usize); 8]>::new();
    // A request is charged one unit per node, in batches.
    let mut visited = 0usize;
    // Leaves are checked where they are found rather than stacked.
    macro_rules! push {
        ($node:expr, $depth:expr) => {{
            let (node, depth): (&MathNode, usize) = ($node, $depth);
            if node.is_leaf() {
                if depth > limit {
                    return Err(depth_error(limit));
                }
                visited += 1;
            } else {
                pending.push((node, depth));
            }
        }};
    }
    pending.push((node, depth));
    while let Some((node, depth)) = pending.pop() {
        visited += 1;
        if visited >= 256 {
            crate::error::request_checkpoint(std::mem::take(&mut visited))?;
        }
        if depth > limit {
            return Err(depth_error(limit));
        }
        let d = depth + 1;
        match node {
            MathNode::Number(_)
            | MathNode::Identifier(_)
            | MathNode::Operator(_)
            | MathNode::Symbol(_, _)
            | MathNode::Text(_, _)
            | MathNode::Space(_)
            | MathNode::ExplicitSpace { .. }
            | MathNode::Rule { .. }
            | MathNode::StyleSwitch(_)
            | MathNode::SizeSwitch(_)
            | MathNode::LineBreak => (),
            // Not a level of its own, as in the arena; only attributes nested
            // directly, which no reader builds, count.
            MathNode::Attributed { content, .. } => {
                let nested = matches!(**content, MathNode::Attributed { .. });
                push!(content, if nested { d } else { depth })
            },

            MathNode::Row(children) | MathNode::Styled(_, children) => {
                for child in children {
                    push!(child, d);
                }
            },
            MathNode::UndefinedCommand { arguments, .. } => {
                // Each argument is a group, one level down as in the arena.
                for child in arguments.iter().flatten() {
                    push!(child, d + 1);
                }
            },
            MathNode::Fenced { content, .. } => {
                for item in content {
                    if let FencedItem::Element(n) = item {
                        push!(n, d);
                    }
                }
            },
            MathNode::Subscript { base, sub } => {
                push!(base, d);
                push!(sub, d);
            },
            MathNode::Superscript { base, sup } => {
                push!(base, d);
                push!(sup, d);
            },
            MathNode::SubSup { base, sub, sup } => {
                push!(base, d);
                push!(sub, d);
                push!(sup, d);
            },
            MathNode::PreScripts {
                base,
                pre_sub,
                pre_sup,
            } => {
                push!(base, d);
                if let Some(s) = pre_sub {
                    push!(s, d);
                }
                if let Some(s) = pre_sup {
                    push!(s, d);
                }
            },
            MathNode::Overscript { base, over, .. } => {
                push!(base, d);
                push!(over, d);
            },
            MathNode::Underscript { base, under, .. } => {
                push!(base, d);
                push!(under, d);
            },
            MathNode::UnderOver {
                base, under, over, ..
            } => {
                push!(base, d);
                push!(under, d);
                push!(over, d);
            },
            MathNode::Fraction { num, den, .. } => {
                push!(num, d);
                push!(den, d);
            },
            MathNode::Sqrt(inner) => push!(inner, d),
            MathNode::Root { index, radicand } => {
                push!(index, d);
                push!(radicand, d);
            },
            MathNode::Nary { sub, sup, body, .. } => {
                if let Some(s) = sub {
                    push!(s, d);
                }
                if let Some(s) = sup {
                    push!(s, d);
                }
                push!(body, d);
            },
            MathNode::Accent { base, .. } => push!(base, d),
            MathNode::Array { rows, .. }
            | MathNode::Matrix { rows, .. }
            | MathNode::NativeArray { rows, .. } => {
                let declared = match node {
                    MathNode::Array { columns, .. } | MathNode::NativeArray { columns, .. } => {
                        columns.len()
                    },
                    _ => 1,
                };
                table_width(rows, declared)?;
                for row in rows {
                    for cell in row {
                        for n in cell {
                            push!(n, d);
                        }
                    }
                }
            },
            MathNode::AlignedCell { content, .. } | MathNode::SpannedCell { content, .. } => {
                push!(content, d);
            },
            MathNode::Phantom(inner, _)
            | MathNode::Boxed { content: inner, .. }
            | MathNode::Actuarial { content: inner, .. } => push!(inner, d),
            MathNode::Reflect { content: inner, .. } => push!(inner, d),
            MathNode::Cancel { content, .. }
            | MathNode::Scaled { content, .. }
            | MathNode::RaiseBox { content, .. }
            | MathNode::Color { content, .. }
            | MathNode::StructuredOperator { content, .. } => push!(content, d),
            MathNode::MathChoice {
                display,
                text,
                script,
                script_script,
            } => {
                push!(display, d);
                push!(text, d);
                push!(script, d);
                push!(script_script, d);
            },
            MathNode::MathAtom { content, .. } => push!(content, d),
        }
    }
    crate::error::request_checkpoint(visited)
}

/// Fast depth check for parser-owned compact nodes. Public boundaries use the
/// checked variants above; parser construction has already established arena
/// handle validity and uses this hot path while closing nested groups.
pub(crate) fn check_compact_depth(
    arena: &arena::AstArena,
    id: compact::NodeId,
    depth: usize,
    limit: usize,
) -> crate::error::Result<()> {
    if depth > limit {
        return Err(depth_error(limit));
    }
    for child in compact_children(arena, arena.node(id)) {
        check_compact_depth(arena, child, depth + 1, limit)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rational_basics() {
        let r = Rational::new(3, 4);
        assert_eq!(r.num, 3);
        assert_eq!(r.den, 4);
        assert!((r.as_f64() - 0.75).abs() < f64::EPSILON);
        assert_eq!(format!("{r}"), "3/4");
    }

    #[test]
    fn rational_whole() {
        let r = Rational::new(5, 1);
        assert_eq!(format!("{r}"), "5");
    }

    #[test]
    #[should_panic(expected = "non-zero")]
    fn rational_zero_den() {
        let _ = Rational::new(1, 0);
    }

    #[test]
    fn math_expr_constructors() {
        let expr = MathExpr::inline(vec![MathNode::Number("42".into())]);
        assert_eq!(expr.display, DisplayStyle::Inline);
        assert_eq!(expr.nodes.len(), 1);

        let expr = MathExpr::block(vec![]);
        assert_eq!(expr.display, DisplayStyle::Block);
    }

    #[test]
    fn math_node_variants_are_constructible() {
        // Verify every variant can be constructed without panic
        let nodes: Vec<MathNode> = vec![
            MathNode::Number("1".into()),
            MathNode::Identifier("x".into()),
            MathNode::Operator(OperatorAttr {
                name: "sin".into(),
                limit_style: LimitStyle::Default,
            }),
            MathNode::Symbol(SymbolKind::BinaryOp, "+".into()),
            MathNode::Text(TextStyle::Normal, "hello".into()),
            MathNode::Space(Rational::new(1, 6)),
            MathNode::ExplicitSpace {
                width: Rational::one(),
                basis: SpaceBasis::MathMu,
            },
            MathNode::Reflect {
                content: Box::new(MathNode::Identifier("x".into())),
                text_mode: false,
            },
            MathNode::Actuarial {
                content: Box::new(MathNode::Identifier("x".into())),
                text_mode: false,
            },
            MathNode::StyleSwitch(1),
            MathNode::Row(vec![]),
            MathNode::Fenced {
                open: "(".into(),
                close: ")".into(),
                content: vec![],
            },
            MathNode::Subscript {
                base: Box::new(MathNode::Identifier("x".into())),
                sub: Box::new(MathNode::Number("2".into())),
            },
            MathNode::Superscript {
                base: Box::new(MathNode::Identifier("x".into())),
                sup: Box::new(MathNode::Number("2".into())),
            },
            MathNode::SubSup {
                base: Box::new(MathNode::Identifier("x".into())),
                sub: Box::new(MathNode::Number("1".into())),
                sup: Box::new(MathNode::Number("2".into())),
            },
            MathNode::PreScripts {
                base: Box::new(MathNode::Identifier("C".into())),
                pre_sub: Some(Box::new(MathNode::Number("6".into()))),
                pre_sup: Some(Box::new(MathNode::Number("14".into()))),
            },
            MathNode::Overscript {
                base: Box::new(MathNode::Identifier("x".into())),
                over: Box::new(MathNode::Symbol(SymbolKind::Ordinary, "\u{0302}".into())),
                movable_limits: false,
            },
            MathNode::Underscript {
                base: Box::new(MathNode::Identifier("x".into())),
                under: Box::new(MathNode::Symbol(SymbolKind::Ordinary, "_".into())),
                movable_limits: false,
            },
            MathNode::UnderOver {
                base: Box::new(MathNode::Identifier("x".into())),
                under: Box::new(MathNode::Number("0".into())),
                over: Box::new(MathNode::Number("1".into())),
                movable_limits: true,
            },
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
            MathNode::Nary {
                op: '\u{2211}',
                sub: Some(Box::new(MathNode::Number("0".into()))),
                sup: Some(Box::new(MathNode::Identifier("n".into()))),
                body: Box::new(MathNode::Identifier("i".into())),
                limits: LimitStyle::AboveBelow,
            },
            MathNode::Accent {
                base: Box::new(MathNode::Identifier("x".into())),
                accent: '\u{0302}',
                position: AccentPosition::Above,
                wide: false,
            },
            MathNode::Array {
                columns: vec![ColumnAlign::Center],
                rows: vec![vec![vec![MathNode::Number("1".into())]]],
                arraystretch: None,
                add_jot: false,
            },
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
            MathNode::Styled(TextStyle::Bold, vec![MathNode::Identifier("x".into())]),
            MathNode::Color {
                color: "red".into(),
                content: Box::new(MathNode::Identifier("x".into())),
            },
            MathNode::MathChoice {
                display: Box::new(MathNode::Identifier("D".into())),
                text: Box::new(MathNode::Identifier("T".into())),
                script: Box::new(MathNode::Identifier("S".into())),
                script_script: Box::new(MathNode::Identifier("SS".into())),
            },
            MathNode::Rule {
                width: Rational::new(1, 2),
                height: Rational::new(2, 1),
                lift: Rational::new(0, 1),
            },
            MathNode::RaiseBox {
                shift: Rational::new(1, 4),
                height: None,
                depth: None,
                content: Box::new(MathNode::Identifier("x".into())),
            },
            MathNode::MathAtom {
                atom_type: MathAtomType::Op,
                content: Box::new(MathNode::Identifier("f".into())),
            },
            MathNode::NativeArray {
                columns: vec![ColumnAlign::Left],
                rows: vec![vec![vec![MathNode::Identifier("x".into())]]],
                arraystretch: None,
                add_jot: false,
                array_style: true,
                col_seps: 0,
                row_seps: 0,
                dashed_col_seps: 0,
                dashed_row_seps: 0,
            },
            MathNode::StructuredOperator {
                content: Box::new(MathNode::Identifier("f".into())),
                form: OperatorNameForm::Starred(LimitStyle::Default),
            },
        ];
        assert_eq!(nodes.len(), 37);
        #[cfg(feature = "serde")]
        for node in nodes {
            let json = serde_json::to_vec(&node).unwrap();
            assert_eq!(
                node,
                crate::Config::default()
                    .deserialize_ast_slice::<MathNode, _>(&json, serde_json::from_slice)
                    .unwrap()
            );
        }
    }

    #[test]
    fn compact_depth_validation_keeps_checked_reference_and_depth_errors() {
        let mut arena = arena::AstArena::new();
        let leaf = arena.push_node(compact::CompactNode::Identifier(compact::StrId::EMPTY));
        let nested = arena.push_node(compact::CompactNode::Sqrt(leaf));
        let roots = arena.push_children(&[nested]).unwrap();
        assert!(matches!(
            validate_compact_depth_with(&arena, roots, 0),
            Err(crate::error::Error::LimitExceeded {
                kind: crate::error::LimitKind::Depth,
                limit: 0,
            })
        ));

        let mut foreign = arena::AstArena::new();
        foreign.push_node(compact::CompactNode::Newline);
        foreign.push_node(compact::CompactNode::Newline);
        let foreign_id = foreign.push_node(compact::CompactNode::Newline);
        let foreign_roots = arena.push_children(&[foreign_id]).unwrap();
        assert!(matches!(
            validate_compact_depth_with(&arena, foreign_roots, MAX_AST_DEPTH),
            Err(crate::error::Error::Unsupported(message))
                if message.contains("belongs to another arena")
        ));
    }

    /// The depth walk outside a controlled request finds what the charged
    /// walk does, in the same order.
    #[test]
    fn compact_depth_validation_agrees_with_and_without_request_control() {
        use compact::{CompactNode, NodeId, NodeSpan, StrId};
        let mut arena = arena::AstArena::new();
        let leaf = arena.push_node(CompactNode::Identifier(StrId::EMPTY));
        let middle = arena.push_node(CompactNode::Middle(StrId::EMPTY));
        let missing = arena.push_node(CompactNode::Subscript {
            base: leaf,
            sub: NodeId::NONE,
        });
        let deep = arena.push_node(CompactNode::Sqrt(leaf));
        let deeper = arena.push_node(CompactNode::Sqrt(deep));
        let prescripts = arena.push_node(CompactNode::PreScripts {
            base: deeper,
            pre_sub: NodeId::NONE,
            pre_sup: leaf,
        });
        let fenced_children = arena.push_children(&[leaf, middle, deeper]).unwrap();
        let fenced = arena.push_node(CompactNode::Fenced {
            open: StrId::EMPTY,
            close: StrId::EMPTY,
            content: fenced_children,
        });
        let outside = arena.push_node(CompactNode::Row(NodeSpan::new(1 << 20, 3)));
        let foreign = NodeId::new(1 << 20);
        let lists: [&[NodeId]; 9] = [
            &[leaf, middle],
            &[missing],
            &[deeper, missing],
            &[missing, deeper],
            &[prescripts],
            &[fenced],
            &[outside],
            &[foreign],
            &[deeper, foreign],
        ];
        for list in lists {
            let roots = arena.push_children(list).unwrap();
            for limit in [0, 1, 2, MAX_AST_DEPTH] {
                let plain = format!("{:?}", validate_trusted_depth(&arena, roots, limit));
                let control = crate::error::RequestControl::new();
                let charged = format!(
                    "{:?}",
                    control.scope(|| Ok(validate_trusted_depth(&arena, roots, limit)))
                );
                assert_eq!(format!("Ok({plain})"), charged, "{list:?} at {limit}");
            }
        }
    }
}
