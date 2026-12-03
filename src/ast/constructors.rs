//! Constructors of the struct-like AST variants, which are
//! `#[non_exhaustive]` so that a later release can add a field without
//! breaking code outside the crate: build them with these, and match
//! them with `..`.

use super::compact::{CompactNode, NodeId, NodeSpan, StrId};
use super::*;

impl MathNode {
    /// A [`MathNode::ExplicitSpace`] with these fields.
    #[must_use]
    pub fn explicit_space(width: Rational, basis: SpaceBasis) -> Self {
        Self::ExplicitSpace { width, basis }
    }

    /// A [`MathNode::Fenced`] with these fields.
    #[must_use]
    pub fn fenced(open: String, close: String, content: Vec<FencedItem>) -> Self {
        Self::Fenced {
            open,
            close,
            content,
        }
    }

    /// A [`MathNode::Subscript`] with these fields.
    #[must_use]
    pub fn subscript(base: MathNode, sub: MathNode) -> Self {
        Self::Subscript {
            base: Box::new(base),
            sub: Box::new(sub),
        }
    }

    /// A [`MathNode::Superscript`] with these fields.
    #[must_use]
    pub fn superscript(base: MathNode, sup: MathNode) -> Self {
        Self::Superscript {
            base: Box::new(base),
            sup: Box::new(sup),
        }
    }

    /// A [`MathNode::SubSup`] with these fields.
    #[must_use]
    pub fn sub_sup(base: MathNode, sub: MathNode, sup: MathNode) -> Self {
        Self::SubSup {
            base: Box::new(base),
            sub: Box::new(sub),
            sup: Box::new(sup),
        }
    }

    /// A [`MathNode::PreScripts`] with these fields.
    #[must_use]
    pub fn pre_scripts(
        base: MathNode,
        pre_sub: Option<MathNode>,
        pre_sup: Option<MathNode>,
    ) -> Self {
        Self::PreScripts {
            base: Box::new(base),
            pre_sub: pre_sub.map(Box::new),
            pre_sup: pre_sup.map(Box::new),
        }
    }

    /// A [`MathNode::Overscript`] with these fields.
    #[must_use]
    pub fn overscript(base: MathNode, over: MathNode, movable_limits: bool) -> Self {
        Self::Overscript {
            base: Box::new(base),
            over: Box::new(over),
            movable_limits,
        }
    }

    /// A [`MathNode::Underscript`] with these fields.
    #[must_use]
    pub fn underscript(base: MathNode, under: MathNode, movable_limits: bool) -> Self {
        Self::Underscript {
            base: Box::new(base),
            under: Box::new(under),
            movable_limits,
        }
    }

    /// A [`MathNode::UnderOver`] with these fields.
    #[must_use]
    pub fn under_over(
        base: MathNode,
        under: MathNode,
        over: MathNode,
        movable_limits: bool,
    ) -> Self {
        Self::UnderOver {
            base: Box::new(base),
            under: Box::new(under),
            over: Box::new(over),
            movable_limits,
        }
    }

    /// A [`MathNode::Root`] with these fields.
    #[must_use]
    pub fn root(index: MathNode, radicand: MathNode) -> Self {
        Self::Root {
            index: Box::new(index),
            radicand: Box::new(radicand),
        }
    }

    /// A [`MathNode::Nary`] with these fields.
    #[must_use]
    pub fn nary(
        op: char,
        sub: Option<MathNode>,
        sup: Option<MathNode>,
        body: MathNode,
        limits: LimitStyle,
    ) -> Self {
        Self::Nary {
            op,
            sub: sub.map(Box::new),
            sup: sup.map(Box::new),
            body: Box::new(body),
            limits,
        }
    }

    /// A [`MathNode::Accent`] with these fields.
    #[must_use]
    pub fn accent(base: MathNode, accent: char, position: AccentPosition, wide: bool) -> Self {
        Self::Accent {
            base: Box::new(base),
            accent,
            position,
            wide,
        }
    }

    /// A [`MathNode::Array`] with these fields.
    #[must_use]
    pub fn array(
        columns: Vec<ColumnAlign>,
        rows: Vec<Vec<Vec<MathNode>>>,
        arraystretch: Option<f64>,
        add_jot: bool,
    ) -> Self {
        Self::Array {
            columns,
            rows,
            arraystretch,
            add_jot,
        }
    }

    /// A [`MathNode::Reflect`] with these fields.
    #[must_use]
    pub fn reflect(content: MathNode, text_mode: bool) -> Self {
        Self::Reflect {
            content: Box::new(content),
            text_mode,
        }
    }

    /// A [`MathNode::Rule`] with these fields.
    #[must_use]
    pub fn rule(width: Rational, height: Rational, lift: Rational) -> Self {
        Self::Rule {
            width,
            height,
            lift,
        }
    }

    /// A [`MathNode::Actuarial`] with these fields.
    #[must_use]
    pub fn actuarial(content: MathNode, text_mode: bool) -> Self {
        Self::Actuarial {
            content: Box::new(content),
            text_mode,
        }
    }

    /// A [`MathNode::Cancel`] with these fields.
    #[must_use]
    pub fn cancel(stroke: StrokeKind, content: MathNode) -> Self {
        Self::Cancel {
            stroke,
            content: Box::new(content),
        }
    }

    /// A [`MathNode::Scaled`] with these fields.
    #[must_use]
    pub fn scaled(factor: Rational, content: MathNode) -> Self {
        Self::Scaled {
            factor,
            content: Box::new(content),
        }
    }

    /// A [`MathNode::RaiseBox`] with these fields.
    #[must_use]
    pub fn raise_box(
        shift: Rational,
        height: Option<Rational>,
        depth: Option<Rational>,
        content: MathNode,
    ) -> Self {
        Self::RaiseBox {
            shift,
            height,
            depth,
            content: Box::new(content),
        }
    }

    /// A [`MathNode::MathChoice`] with these fields.
    #[must_use]
    pub fn math_choice(
        display: MathNode,
        text: MathNode,
        script: MathNode,
        script_script: MathNode,
    ) -> Self {
        Self::MathChoice {
            display: Box::new(display),
            text: Box::new(text),
            script: Box::new(script),
            script_script: Box::new(script_script),
        }
    }

    /// A [`MathNode::MathAtom`] with these fields.
    #[must_use]
    pub fn math_atom(atom_type: MathAtomType, content: MathNode) -> Self {
        Self::MathAtom {
            atom_type,
            content: Box::new(content),
        }
    }

    /// A [`MathNode::Color`] with these fields.
    #[must_use]
    pub fn color(color: String, content: MathNode) -> Self {
        Self::Color {
            color,
            content: Box::new(content),
        }
    }

    /// A [`MathNode::Matrix`] with these fields.
    #[must_use]
    pub fn matrix(kind: MatrixKind, alignment: ColumnAlign, rows: Vec<Vec<Vec<MathNode>>>) -> Self {
        Self::Matrix {
            kind,
            alignment,
            rows,
        }
    }

    /// A [`MathNode::StructuredOperator`] with these fields.
    #[must_use]
    pub fn structured_operator(content: MathNode, form: OperatorNameForm) -> Self {
        Self::StructuredOperator {
            content: Box::new(content),
            form,
        }
    }

    /// A [`MathNode::AlignedCell`] with these fields.
    #[must_use]
    pub fn aligned_cell(alignment: ColumnAlign, content: MathNode) -> Self {
        Self::AlignedCell {
            alignment,
            content: Box::new(content),
        }
    }

    /// A [`MathNode::NativeArray`] with these fields.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn native_array(
        columns: Vec<ColumnAlign>,
        rows: Vec<Vec<Vec<MathNode>>>,
        arraystretch: Option<f64>,
        add_jot: bool,
        array_style: bool,
        col_seps: u32,
        row_seps: u32,
        dashed_col_seps: u32,
        dashed_row_seps: u32,
    ) -> Self {
        Self::NativeArray {
            columns,
            rows,
            arraystretch,
            add_jot,
            array_style,
            col_seps,
            row_seps,
            dashed_col_seps,
            dashed_row_seps,
        }
    }

    /// A [`MathNode::SpannedCell`] with these fields.
    #[must_use]
    pub fn spanned_cell(
        alignment: ColumnAlign,
        span: u16,
        left_boundaries: Vec<SpanBoundary>,
        right_boundaries: Vec<SpanBoundary>,
        content: MathNode,
    ) -> Self {
        Self::SpannedCell {
            alignment,
            span,
            left_boundaries,
            right_boundaries,
            content: Box::new(content),
        }
    }

    /// A [`MathNode::UndefinedCommand`] with these fields.
    #[must_use]
    pub fn undefined_command(name: String, arguments: Vec<Vec<MathNode>>) -> Self {
        Self::UndefinedCommand { name, arguments }
    }

    /// A [`MathNode::Attributed`] with these fields.
    #[must_use]
    pub fn attributed(attrs: NodeAttrs, content: MathNode) -> Self {
        Self::Attributed {
            attrs,
            content: Box::new(content),
        }
    }
}

impl CompactNode {
    /// A [`CompactNode::Operator`] with these fields.
    #[must_use]
    pub const fn operator(name: StrId, limits: LimitStyle) -> Self {
        Self::Operator { name, limits }
    }

    /// A [`CompactNode::Fenced`] with these fields.
    #[must_use]
    pub const fn fenced(open: StrId, close: StrId, content: NodeSpan) -> Self {
        Self::Fenced {
            open,
            close,
            content,
        }
    }

    /// A [`CompactNode::Subscript`] with these fields.
    #[must_use]
    pub const fn subscript(base: NodeId, sub: NodeId) -> Self {
        Self::Subscript { base, sub }
    }

    /// A [`CompactNode::Superscript`] with these fields.
    #[must_use]
    pub const fn superscript(base: NodeId, sup: NodeId) -> Self {
        Self::Superscript { base, sup }
    }

    /// A [`CompactNode::SubSup`] with these fields.
    #[must_use]
    pub const fn sub_sup(base: NodeId, sub: NodeId, sup: NodeId) -> Self {
        Self::SubSup { base, sub, sup }
    }

    /// A [`CompactNode::PreScripts`] with these fields.
    #[must_use]
    pub const fn pre_scripts(base: NodeId, pre_sub: NodeId, pre_sup: NodeId) -> Self {
        Self::PreScripts {
            base,
            pre_sub,
            pre_sup,
        }
    }

    /// A [`CompactNode::Overscript`] with these fields.
    #[must_use]
    pub const fn overscript(base: NodeId, over: NodeId, movable_limits: bool) -> Self {
        Self::Overscript {
            base,
            over,
            movable_limits,
        }
    }

    /// A [`CompactNode::Underscript`] with these fields.
    #[must_use]
    pub const fn underscript(base: NodeId, under: NodeId, movable_limits: bool) -> Self {
        Self::Underscript {
            base,
            under,
            movable_limits,
        }
    }

    /// A [`CompactNode::UnderOver`] with these fields.
    #[must_use]
    pub const fn under_over(
        base: NodeId,
        under: NodeId,
        over: NodeId,
        movable_limits: bool,
    ) -> Self {
        Self::UnderOver {
            base,
            under,
            over,
            movable_limits,
        }
    }

    /// A [`CompactNode::Root`] with these fields.
    #[must_use]
    pub const fn root(index: NodeId, radicand: NodeId) -> Self {
        Self::Root { index, radicand }
    }

    /// A [`CompactNode::Nary`] with these fields.
    #[must_use]
    pub const fn nary(
        op: char,
        sub: NodeId,
        sup: NodeId,
        body: NodeId,
        limits: LimitStyle,
    ) -> Self {
        Self::Nary {
            op,
            sub,
            sup,
            body,
            limits,
        }
    }

    /// A [`CompactNode::Accent`] with these fields.
    #[must_use]
    pub const fn accent(base: NodeId, accent: char, position: AccentPosition, wide: bool) -> Self {
        Self::Accent {
            base,
            accent,
            position,
            wide,
        }
    }

    /// A [`CompactNode::Array`] with these fields.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub const fn array(
        col_aligns: NodeSpan,
        cells: NodeSpan,
        num_cols: u16,
        arraystretch_pct: u8,
        add_jot: bool,
        array_style: bool,
        col_seps: u32,
        row_seps: u32,
    ) -> Self {
        Self::Array {
            col_aligns,
            cells,
            num_cols,
            arraystretch_pct,
            add_jot,
            array_style,
            col_seps,
            row_seps,
        }
    }

    /// A [`CompactNode::AlignedCell`] with these fields.
    #[must_use]
    pub const fn aligned_cell(alignment: ColumnAlign, content: NodeId) -> Self {
        Self::AlignedCell { alignment, content }
    }

    /// A [`CompactNode::SpannedCell`] with these fields.
    #[must_use]
    pub const fn spanned_cell(
        alignment: ColumnAlign,
        span: u16,
        left_boundaries: StrId,
        right_boundaries: StrId,
        content: NodeId,
    ) -> Self {
        Self::SpannedCell {
            alignment,
            span,
            left_boundaries,
            right_boundaries,
            content,
        }
    }

    /// A [`CompactNode::Reflect`] with these fields.
    #[must_use]
    pub const fn reflect(content: NodeId, text_mode: bool) -> Self {
        Self::Reflect { content, text_mode }
    }

    /// A [`CompactNode::Actuarial`] with these fields.
    #[must_use]
    pub const fn actuarial(content: NodeId, text_mode: bool) -> Self {
        Self::Actuarial { content, text_mode }
    }

    /// A [`CompactNode::Cancel`] with these fields.
    #[must_use]
    pub const fn cancel(stroke: StrokeKind, content: NodeId) -> Self {
        Self::Cancel { stroke, content }
    }

    /// A [`CompactNode::Scaled`] with these fields.
    #[must_use]
    pub const fn scaled(factor: Rational, content: NodeId) -> Self {
        Self::Scaled { factor, content }
    }

    /// A [`CompactNode::RaiseBox`] with these fields.
    #[must_use]
    pub const fn raise_box(
        shift: Rational,
        height: Rational,
        depth: Rational,
        extents: u8,
        content: NodeId,
    ) -> Self {
        Self::RaiseBox {
            shift,
            height,
            depth,
            extents,
            content,
        }
    }

    /// A [`CompactNode::MathChoice`] with these fields.
    #[must_use]
    pub const fn math_choice(
        display: NodeId,
        text: NodeId,
        script: NodeId,
        script_script: NodeId,
    ) -> Self {
        Self::MathChoice {
            display,
            text,
            script,
            script_script,
        }
    }

    /// A [`CompactNode::Color`] with these fields.
    #[must_use]
    pub const fn color(color: StrId, content: NodeId) -> Self {
        Self::Color { color, content }
    }

    /// A [`CompactNode::MathAtom`] with these fields.
    #[must_use]
    pub const fn math_atom(atom_type: MathAtomType, content: NodeId) -> Self {
        Self::MathAtom { atom_type, content }
    }

    /// A [`CompactNode::Rule`] with these fields.
    #[must_use]
    pub const fn rule(width: Rational, height: Rational, lift: Rational) -> Self {
        Self::Rule {
            width,
            height,
            lift,
        }
    }

    /// A [`CompactNode::StructuredOperator`] with these fields.
    #[must_use]
    pub const fn structured_operator(content: NodeId, form: OperatorNameForm) -> Self {
        Self::StructuredOperator { content, form }
    }

    /// A [`CompactNode::UndefinedCommand`] with these fields.
    #[must_use]
    pub const fn undefined_command(name: StrId, arguments: NodeSpan) -> Self {
        Self::UndefinedCommand { name, arguments }
    }
}
